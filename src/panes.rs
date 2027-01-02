//! Pane content for the Houdini-style workspace: Scene View, Animation
//! Editor, Composite View, Motion FX View, Geometry Spreadsheet, Parameters,
//! the `/obj` network, Tree View and Material Palette.

use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui;
use egui::{Align, Align2, Color32, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Vec2};
use egui_dock::{NodePath, TabViewer};
use opencodepers_ui::{Button, TextInput, Toggle};

use crate::anim::{self, Channel};
use crate::app::{Pane, PaneViewer, SpreadsheetMode, ViewportTool, create_sop};
use crate::chop;
use crate::cop;
use crate::dop;
use crate::fem;
use crate::geometry::Geometry;
use crate::graph::{Graph, NodeId};
use crate::hda::{HdaBinding, HdaInterface, HdaParam};
use crate::icons::{self, Icon};
use crate::lop;
use crate::matrender;
use crate::nodes::{self, NodeKind, Value};
use crate::pop;
use crate::pop_vop;
use crate::sculpt::{BlendMode, BrushKind, SculptDoc};
use crate::shader;
use crate::shelf;
use crate::theme;
use crate::top;
use crate::ui;
use crate::viewport::View;
use crate::vop;

/// Integer box backed by the kit number field (clamped to `range`).
fn number_i32(
    ui: &mut egui::Ui,
    value: &mut i32,
    range: std::ops::RangeInclusive<i32>,
    speed: f64,
    width: f32,
) -> bool {
    let mut shown = f64::from(*value);
    let response = ui::number_f64(ui, &mut shown, 0, speed * 4.0, width);
    if response.changed() {
        *value = (shown.round() as i32).clamp(*range.start(), *range.end());
        true
    } else {
        false
    }
}

/// Unsigned integer box backed by the kit number field (clamped to `range`).
fn number_u32(
    ui: &mut egui::Ui,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    speed: f64,
    width: f32,
) -> bool {
    let mut shown = f64::from(*value);
    let response = ui::number_f64(ui, &mut shown, 0, speed * 4.0, width);
    if response.changed() {
        *value = (shown.round().max(0.0) as u32).clamp(*range.start(), *range.end());
        true
    } else {
        false
    }
}

/// Float box backed by the kit number field (clamped to `range`).
fn number_f32_range(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f64,
    decimals: usize,
    width: f32,
) -> bool {
    let mut shown = f64::from(*value);
    let response = ui::number_f64(ui, &mut shown, decimals, speed * 4.0, width);
    if response.changed() {
        *value = (shown as f32).clamp(*range.start(), *range.end());
        true
    } else {
        false
    }
}

/// Node-source picker for a wire slot: "—" (no source) plus every candidate.
fn source_select(
    ui: &mut egui::Ui,
    id_salt: &str,
    candidates: &[(u32, String)],
    current: Option<u32>,
    width: f32,
) -> Option<Option<u32>> {
    let mut labels: Vec<String> = Vec::with_capacity(candidates.len() + 1);
    labels.push("—".to_string());
    for (id, label) in candidates {
        labels.push(format!("{id} {label}"));
    }
    let options: Vec<&str> = labels.iter().map(String::as_str).collect();
    let mut chosen = match current {
        Some(source) => candidates
            .iter()
            .position(|(id, _)| *id == source)
            .map(|index| index + 1)
            .unwrap_or(0),
        None => 0,
    };
    if ui::select(ui, id_salt, &mut chosen, &options, width) {
        Some(if chosen == 0 {
            None
        } else {
            Some(candidates[chosen - 1].0)
        })
    } else {
        None
    }
}

/// Choice picker for a numeric parameter that shows named options.
fn choice_select(
    ui: &mut egui::Ui,
    id_salt: &str,
    options: &[&str],
    current: usize,
    width: f32,
) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    let mut chosen = current.min(options.len() - 1);
    if ui::select(ui, id_salt, &mut chosen, options, width) {
        Some(chosen)
    } else {
        None
    }
}

/// The promoted parameter interface of a Subnet asset. Returns true when the
/// interface or one of its values changed. The child graph is a clone, because
/// the promotion menus only need to read it while the editor runs.
pub(crate) fn hda_editor(
    ui: &mut egui::Ui,
    hda: &mut Option<HdaInterface>,
    values: &mut nodes::Values,
    child: Option<&Graph>,
    anim: &mut crate::anim::Anim,
    frame: f32,
) -> bool {
    let Some(child) = child else {
        return false;
    };
    let mut changed = false;
    ui.horizontal(|ui| {
        theme::overline(ui, "HDA Interface");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if hda.is_some() && ui.add(Button::subtle("Remove")).clicked() {
                *hda = None;
                values.0.clear();
                changed = true;
            }
            if let Some(interface) = hda.as_mut()
                && ui.add(Button::subtle("Save defaults")).clicked()
            {
                interface.set_defaults(values);
                changed = true;
            }
        });
    });

    if hda.is_none() {
        ui.label(
            RichText::new("Promote child parameters to make this Subnet a digital asset.")
                .font(theme::body_small())
                .color(theme::text_muted()),
        );
        if ui.add(Button::subtle("Create HDA Interface")).clicked() {
            *hda = Some(HdaInterface {
                label: "Digital Asset".to_string(),
                description: String::new(),
                params: Vec::new(),
            });
            changed = true;
        }
        return changed;
    }

    let interface = hda.as_mut().expect("the interface exists");
    changed |= ui
        .add(TextInput::new(&mut interface.label).hint("Asset label"))
        .changed();
    changed |= ui
        .add(TextInput::new(&mut interface.description).hint("Description"))
        .changed();

    // Promote one parameter from any child node.
    let mut promote: Option<(String, usize)> = None;
    ui.menu_button("Promote parameter…", |ui| {
        for node_id in child.nodes() {
            let Some(node) = child.node(node_id) else {
                continue;
            };
            if node.kind == NodeKind::SubnetInput {
                continue;
            }
            ui.menu_button(node.title.clone(), |ui| {
                for (index, schema) in nodes::def(node.kind).params.iter().enumerate() {
                    let already = interface.params.iter().any(|param| {
                        param.binding.as_ref().is_some_and(|binding| {
                            binding.node == node.title && binding.parameter == index
                        })
                    });
                    if !already && ui.button(schema.label).clicked() {
                        promote = Some((node.title.clone(), index));
                        ui.close();
                    }
                }
            });
        }
    });
    if let Some((title, index)) = promote
        && let Some(id) = child
            .nodes()
            .into_iter()
            .find(|id| child.node(*id).is_some_and(|node| node.title == title))
        && let Some(parameter) = HdaParam::from_child(child, id, index)
    {
        values.0.push(parameter.default.clone());
        interface.params.push(parameter);
        changed = true;
    }

    // Edit promoted parameters: label, binding and membership.
    let mut remove: Option<usize> = None;
    for (index, parameter) in interface.params.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            changed |= ui::text_input_sized(ui, &mut parameter.label, "", 96.0, false).changed();
            ui.label(
                RichText::new(parameter.type_label())
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
            let mut rebind: Option<HdaBinding> = None;
            ui.menu_button(parameter.binding_label(child), |ui| {
                for node_id in child.nodes() {
                    let Some(node) = child.node(node_id) else {
                        continue;
                    };
                    if node.kind == NodeKind::SubnetInput {
                        continue;
                    }
                    ui.menu_button(node.title.clone(), |ui| {
                        for (slot, schema) in nodes::def(node.kind).params.iter().enumerate() {
                            if ui.button(schema.label).clicked() {
                                rebind = Some(HdaBinding {
                                    node: node.title.clone(),
                                    parameter: slot,
                                });
                                ui.close();
                            }
                        }
                    });
                }
            });
            if let Some(binding) = rebind
                && parameter.rebind(child, &binding)
            {
                if let Some(value) = values.0.get_mut(index) {
                    *value = parameter.default.clone();
                }
                changed = true;
            }
            if ui
                .small_button("×")
                .on_hover_text("Remove parameter")
                .clicked()
            {
                remove = Some(index);
            }
        });
    }
    if let Some(index) = remove {
        interface.remove(index, values);
        changed = true;
    }

    // Values the artist edits on every instance of the asset.
    ui.add_space(4.0);
    theme::overline(ui, "Asset Parameters");
    if interface.params.is_empty() {
        ui.label(
            RichText::new("No promoted parameters yet.")
                .font(theme::body_small())
                .color(theme::text_muted()),
        );
    }
    for (index, parameter) in interface.params.iter().enumerate() {
        while values.0.len() <= index {
            values.0.push(parameter.default.clone());
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&parameter.label)
                    .font(theme::body_small())
                    .color(theme::text_muted()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                changed |= hda_value_row(ui, parameter, &mut values.0[index], anim, frame, index);
            });
        });
    }
    changed
}

/// Edit one promoted value, including a key diamond on numeric parameters.
/// Subnet nodes have no static parameters, so channels 0.. map to promoted
/// values and the graph resolves them with the normal animation path.
fn hda_value_row(
    ui: &mut egui::Ui,
    parameter: &HdaParam,
    value: &mut Value,
    anim: &mut crate::anim::Anim,
    frame: f32,
    index: usize,
) -> bool {
    match value {
        Value::Float(number) => {
            let channel = crate::anim::channel(index, 0);
            let animated = anim.contains_key(&channel);
            let mut shown = anim
                .get(&channel)
                .and_then(|curve| curve.value(frame))
                .unwrap_or(*number);
            let edited = number_f32_range(
                ui,
                &mut shown,
                parameter.min..=parameter.max,
                f64::from(parameter.step.max(0.001)),
                3,
                62.0,
            );
            let keyed = nodes::key_editor(ui, anim, channel, frame, shown);
            if edited {
                *number = shown;
                if animated {
                    let _ = anim
                        .entry(channel)
                        .or_insert_with(Channel::default)
                        .set(frame, shown);
                }
            }
            if keyed && !animated {
                *number = shown;
            }
            edited || keyed
        }
        Value::Int(number) => {
            let channel = crate::anim::channel(index, 0);
            let animated = anim.contains_key(&channel);
            let mut shown = anim
                .get(&channel)
                .and_then(|curve| curve.value(frame))
                .map(|value| value.round() as i32)
                .unwrap_or(*number);
            let edited = number_i32(
                ui,
                &mut shown,
                parameter.min as i32..=parameter.max as i32,
                1.0,
                58.0,
            );
            let keyed = nodes::key_editor(ui, anim, channel, frame, shown as f32);
            if edited {
                *number = shown;
                if animated {
                    let _ = anim
                        .entry(channel)
                        .or_insert_with(Channel::default)
                        .set(frame, shown as f32);
                }
            }
            if keyed && !animated {
                *number = shown;
            }
            edited || keyed
        }
        Value::Vec3(vector) => {
            let mut changed = false;
            for (component, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                let channel = crate::anim::channel(index, component);
                let animated = anim.contains_key(&channel);
                let slot = match component {
                    0 => &mut vector.x,
                    1 => &mut vector.y,
                    _ => &mut vector.z,
                };
                let mut shown = anim
                    .get(&channel)
                    .and_then(|curve| curve.value(frame))
                    .unwrap_or(*slot);
                let edited = number_f32_range(
                    ui,
                    &mut shown,
                    f32::MIN..=f32::MAX,
                    f64::from(parameter.step.max(0.001)),
                    3,
                    54.0,
                );
                let keyed = nodes::key_editor(ui, anim, channel, frame, shown);
                if edited {
                    *slot = shown;
                    if animated {
                        let _ = anim
                            .entry(channel)
                            .or_insert_with(Channel::default)
                            .set(frame, shown);
                    }
                }
                if keyed && !animated {
                    *slot = shown;
                }
                changed |= edited || keyed;
                ui.label(
                    RichText::new(axis)
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                );
            }
            changed
        }
        _ => hda_value_ui(ui, parameter, value),
    }
}

/// Edit one promoted value with a control that matches its type.
fn hda_value_ui(ui: &mut egui::Ui, parameter: &HdaParam, value: &mut Value) -> bool {
    match value {
        Value::Float(number) => number_f32_range(
            ui,
            number,
            parameter.min..=parameter.max,
            f64::from(parameter.step.max(0.001)),
            3,
            62.0,
        ),
        Value::Int(number) => number_i32(
            ui,
            number,
            parameter.min as i32..=parameter.max as i32,
            1.0,
            58.0,
        ),
        Value::Bool(flag) => ui.add(Toggle::new(flag).label("")).changed(),
        Value::Vec3(vector) => {
            let mut changed = false;
            for (axis, component) in
                ["X", "Y", "Z"]
                    .into_iter()
                    .zip([&mut vector.x, &mut vector.y, &mut vector.z])
            {
                changed |= number_f32_range(
                    ui,
                    component,
                    f32::MIN..=f32::MAX,
                    f64::from(parameter.step.max(0.001)),
                    3,
                    54.0,
                );
                ui.label(
                    RichText::new(axis)
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                );
            }
            changed
        }
        Value::Color(color) => {
            let mut rgb = [color.x, color.y, color.z];
            let changed = ui::color_field(ui, "hda-colour", &mut rgb);
            *color = glam::Vec3::new(rgb[0], rgb[1], rgb[2]);
            changed
        }
        Value::Enum(selected) => {
            let options: Vec<&str> = parameter.options.iter().map(String::as_str).collect();
            let mut chosen = *selected;
            let width = (ui.available_width() - 6.0).clamp(80.0, 180.0);
            let changed = ui::select(
                ui,
                &format!("hda-enum-{}", parameter.name),
                &mut chosen,
                &options,
                width,
            );
            if changed {
                *selected = chosen;
            }
            changed
        }
        Value::Text(text) => ui::text_input_sized(ui, text, "", 150.0, false).changed(),
        Value::Ramp(_) => false,
    }
}

impl TabViewer for PaneViewer<'_> {
    type Tab = Pane;

    fn id(&mut self, tab: &mut Pane) -> egui::Id {
        egui::Id::unique(("workspace-pane", tab.clone()))
    }

    fn title(&mut self, tab: &mut Pane) -> egui::WidgetText {
        RichText::new(tab.title()).font(theme::medium(11.5)).into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Pane) {
        ui.painter()
            .rect_filled(ui.max_rect(), CornerRadius::same(0), theme::bg_surface());
        self.pane(ui, tab);
    }

    fn scroll_bars(&self, _tab: &Pane) -> [bool; 2] {
        [false, false]
    }

    fn clear_background(&self, _tab: &Pane) -> bool {
        false
    }

    fn add_popup(&mut self, ui: &mut egui::Ui, path: NodePath) {
        ui.set_width(220.0);
        ui.label(
            RichText::new("Panes")
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
        ui.add_space(2.0);
        for pane in Pane::ALL {
            let open = self.open_panes.contains(&pane);
            let label = if open {
                format!("•  {}", pane.title())
            } else {
                format!("    {}", pane.title())
            };
            if theme::menu_item(ui, &label) {
                self.pending_pane = Some((path.clone(), pane));
                ui.close();
            }
        }
        theme::divider(ui);
        ui.label(
            RichText::new("Python panels")
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
        ui.add_space(2.0);
        let panels = crate::panels::loaded_panels();
        if panels.is_empty() {
            ui.label(
                RichText::new("    No panels loaded")
                    .font(theme::body_small())
                    .color(theme::text_muted()),
            );
        }
        for meta in panels {
            let pane = Pane::PythonPanel(meta.name);
            let open = self.open_panes.contains(&pane);
            let label = if open {
                format!("•  {}", meta.title)
            } else {
                format!("    {}", meta.title)
            };
            if theme::menu_item(ui, &label) {
                self.pending_pane = Some((path.clone(), pane));
                ui.close();
            }
        }
    }
}

/// Encode a linear colour from the visualise ramps for egui's sRGB painter.
fn linear_color(value: glam::Vec3) -> Color32 {
    let c = value.clamp(glam::Vec3::ZERO, glam::Vec3::ONE);
    theme::srgb([c.x, c.y, c.z])
}

/// Distinct island tint: cycle the Full Spectrum hues and blend variants for
/// islands beyond the first eight.
/// True when `p` lies inside the screen-space triangle `a`, `b`, `c`.
fn point_in_screen_triangle(a: egui::Pos2, b: egui::Pos2, c: egui::Pos2, p: egui::Pos2) -> bool {
    let sign = |p1: egui::Pos2, p2: egui::Pos2, p3: egui::Pos2| {
        (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y)
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(negative && positive)
}

/// Progress line and result readout for a selected UV Bake node. Shows the
/// live row progress while a bake runs and the finished bake summary after.
fn bake_status_ui(ui: &mut egui::Ui, baked: Option<&crate::geometry::BakedTexture>) {
    let status = crate::uv_bake::bake_status();
    let (text, fraction, running) = match status {
        Some(status) if !status.text.is_empty() => (status.text, status.fraction, status.running),
        _ => match baked {
            Some(texture) => (
                format!(
                    "Baked {}×{} · {} tile{} · {} · {:.0} ms",
                    texture.resolution,
                    texture.resolution,
                    texture.tiles.len(),
                    if texture.tiles.len() == 1 { "" } else { "s" },
                    texture.source,
                    texture.elapsed_ms
                ),
                if texture.tiles.is_empty() { 0.0 } else { 1.0 },
                false,
            ),
            None => return,
        },
    };
    ui.add_space(6.0);
    theme::overline(ui, "Bake");
    let width = ui.available_width().max(80.0);
    let (bar, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let painter = ui.painter_at(bar);
    painter.rect_filled(bar, CornerRadius::same(3), theme::bg_raised());
    let fill = egui::Rect::from_min_size(
        bar.min,
        Vec2::new(bar.width() * fraction.clamp(0.0, 1.0), bar.height()),
    );
    painter.rect_filled(fill, CornerRadius::same(3), theme::accent());
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
        ui.painter().circle_filled(
            dot.center(),
            3.0,
            if running {
                theme::accent()
            } else {
                theme::up()
            },
        );
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .font(theme::micro())
                    .color(theme::text_primary()),
            )
            .truncate(),
        );
    });
}

/// UDIM tile strip in the Scene View: shows the tile grid of the displayed
/// geometry, marks used tiles, and lets the user pick the active tile. The
/// active tile is shared with the UV view through temp state.
fn scene_udim_badge(
    ui: &mut egui::Ui,
    viewport_rect: egui::Rect,
    geometry: &crate::geometry::Geometry,
) {
    let Some(layout) = crate::sop_uv::udim_layout(geometry) else {
        return;
    };
    let tiles_u = layout.tiles_u.max(1);
    let tiles_v = layout.tiles_v.max(1);
    let tile_id = egui::Id::new("stream-uv-selected-tile");
    let mut selected = ui
        .data(|data| data.get_temp::<u32>(tile_id))
        .unwrap_or(1001);
    let chip = 15.0;
    let gap = 3.0;
    let grid_w = tiles_u as f32 * chip + (tiles_u.saturating_sub(1)) as f32 * gap;
    let grid_h = tiles_v as f32 * chip + (tiles_v.saturating_sub(1)) as f32 * gap;
    let pad = 8.0;
    let badge_w = grid_w.max(126.0) + 2.0 * pad;
    let badge_h = grid_h + 2.0 * pad + 15.0;
    let badge = egui::Rect::from_min_size(
        egui::pos2(
            viewport_rect.right() - badge_w - 10.0,
            viewport_rect.bottom() - badge_h - 10.0,
        ),
        Vec2::new(badge_w, badge_h),
    );
    let painter = ui.painter_at(viewport_rect);
    painter.rect(
        badge,
        CornerRadius::same(theme::SHAPE_S),
        theme::alpha(theme::bg_overlay(), 232),
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    let grid_origin = egui::pos2(badge.left() + pad, badge.top() + pad + 15.0);
    for row in 0..tiles_v {
        for col in 0..tiles_u {
            let number = 1001 + col + 10 * row;
            let cell = egui::Rect::from_min_size(
                egui::pos2(
                    grid_origin.x + col as f32 * (chip + gap),
                    grid_origin.y + (tiles_v - 1 - row) as f32 * (chip + gap),
                ),
                Vec2::splat(chip),
            );
            let used = layout.tiles.contains(&number);
            let is_selected = number == selected;
            let response = ui.interact(
                cell,
                ui.id().with(("stream-udim-badge", number)),
                Sense::click(),
            );
            if response.clicked() {
                selected = number;
                ui.data_mut(|data| data.insert_temp(tile_id, selected));
            }
            let fill = if is_selected {
                theme::alpha(theme::accent(), 170)
            } else if used {
                theme::alpha(theme::accent(), 52)
            } else {
                theme::bg_raised()
            };
            painter.rect(
                cell,
                CornerRadius::same(2),
                fill,
                Stroke::new(
                    if is_selected { 1.5 } else { 1.0 },
                    if is_selected {
                        theme::accent()
                    } else {
                        theme::border_subtle()
                    },
                ),
                egui::StrokeKind::Inside,
            );
            painter.text(
                cell.center(),
                Align2::CENTER_CENTER,
                format!("{}", number % 100),
                theme::micro(),
                if is_selected {
                    theme::text_primary()
                } else {
                    theme::text_muted()
                },
            );
        }
    }
    painter.text(
        badge.left_top() + Vec2::new(pad, 5.0),
        Align2::LEFT_TOP,
        format!("UDIM {tiles_u}×{tiles_v} · tile {selected}"),
        theme::micro(),
        theme::text_primary(),
    );
}

/// Volume readout in the Scene View: the chosen field and display mode, the
/// grid resolution, solver cell counts and the render settings, so a pyro
/// cook is readable while scrubbing.
fn scene_volume_badge(
    ui: &mut egui::Ui,
    viewport_rect: egui::Rect,
    geometry: &crate::geometry::Geometry,
) {
    let Some(volume) = geometry.volumes.first() else {
        return;
    };
    let Some(settings) = crate::geometry_types::volume_settings(geometry) else {
        return;
    };
    let detail = |name: &str| {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|v| v.first())
            .copied()
    };
    let mut rows: Vec<(String, Color32)> = Vec::new();
    let warm = matches!(settings.field.as_str(), "Fire" | "Temperature");
    let heading_colour = if warm {
        theme::warning()
    } else {
        theme::info()
    };
    rows.push((
        format!("Volume  {}  |  {}", settings.field, settings.display),
        heading_colour,
    ));
    rows.push((
        format!(
            "Grid {} x {} x {}  cells",
            volume.resolution[0], volume.resolution[1], volume.resolution[2]
        ),
        theme::text_secondary(),
    ));
    let active = detail("pyro_active_cells");
    let dense = detail("pyro_dense_cells");
    if active.is_some() || dense.is_some() {
        rows.push((
            format!(
                "Sparse cells  {} active  {} dense",
                active.map(|v| v.round() as i64).unwrap_or(0),
                dense.map(|v| v.round() as i64).unwrap_or(0)
            ),
            theme::text_secondary(),
        ));
    }
    let density = detail("pyro_density");
    let temperature = detail("pyro_temperature");
    let fuel = detail("pyro_fuel");
    if density.is_some() || temperature.is_some() || fuel.is_some() {
        rows.push((
            format!(
                "Mass {:.2}  Temp {:.2}  Fuel {:.2}",
                density.unwrap_or(0.0),
                temperature.unwrap_or(0.0),
                fuel.unwrap_or(0.0)
            ),
            theme::text_secondary(),
        ));
    }
    rows.push((
        format!(
            "Opacity {:.2}  Density x{:.2}  Temp x{:.2}  Fire x{:.2}",
            settings.opacity,
            settings.density_scale,
            settings.temperature_scale,
            settings.fire_intensity
        ),
        theme::text_muted(),
    ));
    let line_height = 14.0;
    let width = 252.0;
    let height = rows.len() as f32 * line_height + 14.0;
    let origin = egui::pos2(
        (viewport_rect.left() + 12.0).max(viewport_rect.left() + 8.0),
        (viewport_rect.bottom() - height - 12.0).max(viewport_rect.top() + 8.0),
    );
    let panel = egui::Rect::from_min_size(origin, egui::vec2(width, height));
    let painter = ui.painter_at(viewport_rect);
    painter.rect_filled(
        panel,
        CornerRadius::same(theme::SHAPE_S),
        theme::alpha(theme::bg_overlay(), 220),
    );
    painter.rect_stroke(
        panel,
        CornerRadius::same(theme::SHAPE_S),
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    let mut y = origin.y + 7.0;
    for (text, colour) in rows {
        painter.text(
            egui::pos2(origin.x + 8.0, y),
            egui::Align2::LEFT_TOP,
            text,
            egui::FontId::proportional(10.5),
            colour,
        );
        y += line_height;
    }
}

/// Ocean readout in the Scene View: the sea preset and wind, the spectrum's
/// significant height and peak period, the FLIP tank numbers and how much of
/// the simulated surface carries fold foam.
fn scene_ocean_badge(
    ui: &mut egui::Ui,
    viewport_rect: egui::Rect,
    geometry: &crate::geometry::Geometry,
) {
    let detail = |name: &str| {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
    };
    let (Some(triangles), Some(particles)) = (detail("ocean_triangles"), detail("ocean_particles"))
    else {
        return;
    };
    let preset = geometry
        .detail_attributes
        .strings
        .get("ocean_preset_name")
        .and_then(|values| values.first())
        .cloned()
        .unwrap_or_else(|| "Custom".to_string());
    let value = |name: &str| detail(name).unwrap_or(0.0);
    let rows: Vec<(String, Color32)> = vec![
        (
            format!(
                "Ocean  {}  |  wind {:.1} m/s",
                preset,
                value("ocean_wind_speed")
            ),
            theme::info(),
        ),
        (
            format!(
                "Sea  H_s {:.2} m  peak {:.2} s  range {:.2} m",
                value("ocean_significant_height"),
                value("ocean_peak_period"),
                value("ocean_wave_range")
            ),
            theme::text_secondary(),
        ),
        (
            format!(
                "FLIP  {} particles  {} tris  frame {:.0}",
                particles.round() as i64,
                triangles.round() as i64,
                value("ocean_frame")
            ),
            theme::text_secondary(),
        ),
        (
            format!(
                "Foam  {:.0}%  mean {:.2}  threshold {:.2}",
                value("ocean_foam_coverage") * 100.0,
                value("ocean_foam_mean"),
                value("ocean_foam_threshold")
            ),
            theme::text_muted(),
        ),
    ];
    let line_height = 14.0;
    let width = 286.0;
    let height = rows.len() as f32 * line_height + 14.0;
    let origin = egui::pos2(
        (viewport_rect.left() + 12.0).max(viewport_rect.left() + 8.0),
        (viewport_rect.bottom() - height - 12.0).max(viewport_rect.top() + 8.0),
    );
    let panel = egui::Rect::from_min_size(origin, egui::vec2(width, height));
    let painter = ui.painter_at(viewport_rect);
    painter.rect_filled(
        panel,
        CornerRadius::same(theme::SHAPE_S),
        theme::alpha(theme::bg_overlay(), 220),
    );
    painter.rect_stroke(
        panel,
        CornerRadius::same(theme::SHAPE_S),
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    let mut y = origin.y + 7.0;
    for (text, colour) in rows {
        painter.text(
            egui::pos2(origin.x + 8.0, y),
            egui::Align2::LEFT_TOP,
            text,
            egui::FontId::proportional(10.5),
            colour,
        );
        y += line_height;
    }
}

fn uv_island_colour(index: usize) -> Color32 {
    let primary = theme::spectrum(index).ink;
    let secondary = theme::spectrum(index / 8 + 3).ink;
    let blend = ((index / 8) as f32 * 0.25).min(0.75);
    theme::alpha(theme::mix(primary, secondary, blend), 185)
}

impl PaneViewer<'_> {
    fn frame(&self) -> f32 {
        self.timeline.frame
    }

    fn set_feedback(&mut self, message: impl Into<String>) {
        self.feedback = Some(message.into());
    }

    pub fn pane(&mut self, ui: &mut egui::Ui, tab: &mut Pane) {
        match tab {
            Pane::SceneView => self.scene_view(ui),
            Pane::AnimationEditor => self.animation_editor(ui),
            Pane::CompositeView => self.composite_view(ui),
            Pane::MotionFxView => self.motion_fx_view(ui),
            Pane::DopNetwork => self.dop_network(ui),
            Pane::PopNetwork => self.pop_network(ui),
            Pane::FemNetwork => self.fem_network(ui),
            Pane::VopNetwork => self.vop_network(ui),
            Pane::ChopNetwork => self.chop_network(ui),
            Pane::ApexRig => self.apex_pane(ui),
            Pane::LopNetwork => self.lop_network(ui),
            Pane::CopNetwork => self.cop_network(ui),
            Pane::MatNetwork => self.mat_network(ui),
            Pane::TopNetwork => self.top_network(ui),
            Pane::GeometrySpreadsheet => self.geometry_spreadsheet(ui),
            Pane::Parameters => self.parameters(ui),
            Pane::Network => self.network_pane(ui),
            Pane::TreeView => self.tree_view(ui),
            Pane::MaterialPalette => self.material_palette(ui),
            Pane::DopeSheet => self.dope_sheet(ui),
            Pane::UvView => self.uv_view(ui),
            Pane::Console => self.console_pane(ui),
            Pane::Bundles => self.bundles_pane(ui),
            Pane::Render => self.render_pane(ui),
            Pane::Queue => self.queue_pane(ui),
            Pane::Workbench => {
                if crate::workbench::show(ui) {
                    self.pending_pane = Some((NodePath::MAIN_ROOT, Pane::Settings));
                }
            }
            Pane::Settings => {
                if crate::workbench::show_settings(ui) {
                    self.pending_pane = Some((NodePath::MAIN_ROOT, Pane::Workbench));
                }
            }
            Pane::Addons => self.addons_pane(ui),
            Pane::PythonPanel(name) => self.python_panel(ui, name),
        }
    }

    /// Farm Queue pane: server connection, submit form, job list with state,
    /// priority, chunks and dependencies, queue actions and the selected
    /// job's chunk table. Desktop talks to the HTTP JSON server; the browser
    /// build edits its in-browser local queue and says so.
    fn queue_pane(&mut self, ui: &mut egui::Ui) {
        let now = ui.input(|input| input.time);
        if !crate::uishot::docs_mode() {
            self.farm.poll_if_due(now);
        }
        let mut refresh = false;
        let mut submit = false;
        let mut action: Option<(u64, &'static str)> = None;
        {
            let farm = &mut *self.farm;
            let snapshot = farm.snapshot.clone();
            let summary = match &snapshot {
                Some(snapshot) => {
                    let count = |state: crate::farm::JobState| {
                        snapshot
                            .jobs
                            .iter()
                            .filter(|job| job.state == state)
                            .count()
                    };
                    format!(
                        "{} job(s) · {} running · {} done · {} failed · {} worker(s)",
                        snapshot.jobs.len(),
                        count(crate::farm::JobState::Running),
                        count(crate::farm::JobState::Done),
                        count(crate::farm::JobState::Failed),
                        snapshot.workers.len()
                    )
                }
                None => "not connected".to_string(),
            };
            pane_toolbar(ui, |ui| {
                ui.label(
                    RichText::new("Render Queue")
                        .font(theme::medium(12.0))
                        .color(theme::text_primary()),
                );
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Server")
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
                ui.add(
                    TextInput::new(&mut farm.server)
                        .hint("127.0.0.1:8765")
                        .width(150.0),
                );
                if ui.add(Button::subtle("Refresh")).clicked() {
                    refresh = true;
                }
                ui::check(ui, &mut farm.auto_refresh, "Auto");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(summary)
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                });
            });
            egui::ScrollArea::vertical()
                .id_salt("queue-pane-scroll")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            theme::overline(ui, "Submit Current Scene");
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Output")
                                        .font(theme::body_small())
                                        .color(theme::text_secondary()),
                                );
                                ui.add(
                                    TextInput::new(&mut farm.output)
                                        .hint("renders/farm.$F4.png")
                                        .width(220.0),
                                );
                                ui.label("Frames");
                                let mut start = f64::from(farm.start);
                                if ui::stepper(ui, &mut start, -100000.0..=100000.0, 1.0, 0, 54.0) {
                                    farm.start = start.round() as i32;
                                }
                                let mut end = f64::from(farm.end);
                                if ui::stepper(ui, &mut end, -100000.0..=100000.0, 1.0, 0, 54.0) {
                                    farm.end = end.round() as i32;
                                }
                                let mut step = f64::from(farm.step);
                                if ui::stepper(ui, &mut step, 1.0..=1000.0, 1.0, 0, 46.0) {
                                    farm.step = step.round() as i32;
                                }
                                ui.label("Chunk");
                                number_i32(ui, &mut farm.chunk_size, 1..=1000, 1.0, 52.0);
                                ui.label("Priority");
                                number_i32(ui, &mut farm.priority, -100..=100, 1.0, 52.0);
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Depends");
                                ui.add(
                                    TextInput::new(&mut farm.depends)
                                        .hint("job ids, e.g. 1, 2")
                                        .width(130.0),
                                );
                                ui.label("Size");
                                number_u32(ui, &mut farm.width, 16..=4096, 8.0, 58.0);
                                ui.label("×");
                                number_u32(ui, &mut farm.height, 16..=4096, 8.0, 58.0);
                                ui.label("Samples");
                                number_u32(ui, &mut farm.samples, 1..=64, 1.0, 46.0);
                                ui.add_space(8.0);
                                if ui.add(Button::primary("Submit Scene")).clicked() {
                                    submit = true;
                                }
                            });
                            if !farm.message.is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(&farm.message)
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                );
                            }
                        });
                    theme::divider(ui);
                    if let Some(snapshot) = snapshot.as_ref() {
                        egui::Frame::new()
                            .inner_margin(Margin::symmetric(12, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [38.0, 16.0],
                                        egui::Label::new(
                                            RichText::new("JOB")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        ),
                                    );
                                    ui.add_sized(
                                        [78.0, 16.0],
                                        egui::Label::new(
                                            RichText::new("STATE")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        ),
                                    );
                                    ui.add_sized(
                                        [62.0, 16.0],
                                        egui::Label::new(
                                            RichText::new("PRIORITY")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        ),
                                    );
                                    ui.add_sized(
                                        [94.0, 16.0],
                                        egui::Label::new(
                                            RichText::new("CHUNKS")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        ),
                                    );
                                    ui.label(
                                        RichText::new("NAME / DEPENDENCIES")
                                            .font(theme::label_small())
                                            .color(theme::text_muted()),
                                    );
                                });
                            });
                        for job in &snapshot.jobs {
                            let selected = farm.selected == Some(job.id);
                            let state_tone = job_tone(job.state);
                            let row = egui::Frame::new()
                                .fill(if selected {
                                    theme::accent_faint()
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .inner_margin(Margin::symmetric(12, 7))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.set_min_height(20.0);
                                        ui.add_sized(
                                            [38.0, 20.0],
                                            egui::Label::new(
                                                RichText::new(format!("#{}", job.id))
                                                    .font(theme::data())
                                                    .color(theme::text_primary()),
                                            ),
                                        );
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(78.0, 20.0),
                                            Layout::left_to_right(Align::Center),
                                            |ui| {
                                                ui::pill(ui, state_tone, job.state.label(), true);
                                            },
                                        );
                                        ui.add_sized(
                                            [62.0, 20.0],
                                            egui::Label::new(
                                                RichText::new(format!("prio {}", job.priority))
                                                    .font(theme::body_small())
                                                    .color(theme::text_secondary()),
                                            ),
                                        );
                                        ui.add_sized(
                                            [94.0, 20.0],
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "{}/{} done",
                                                    job.chunks_done, job.chunks_total
                                                ))
                                                .font(theme::body_small())
                                                .color(theme::text_secondary()),
                                            ),
                                        );
                                        ui.add_sized(
                                            [180.0, 20.0],
                                            egui::Label::new(
                                                RichText::new(&job.name)
                                                    .font(theme::medium(12.0))
                                                    .color(theme::text_primary()),
                                            ),
                                        );
                                        if !job.depends_on.is_empty() {
                                            let deps: Vec<String> = job
                                                .depends_on
                                                .iter()
                                                .map(|id| format!("#{id}"))
                                                .collect();
                                            ui.label(
                                                RichText::new(format!(
                                                    "after {}",
                                                    deps.join(", ")
                                                ))
                                                .font(theme::body_small())
                                                .color(theme::text_muted()),
                                            );
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}×{} · {} spp · {}",
                                                    job.width,
                                                    job.height,
                                                    job.samples,
                                                    job.format
                                                ))
                                                .font(theme::body_small())
                                                .color(theme::text_muted()),
                                            );
                                        });
                                    });
                                });
                            if row.response.interact(Sense::click()).clicked() {
                                farm.selected = Some(job.id);
                            }
                            ui::separator(ui);
                        }
                        if let Some(job) = snapshot
                            .jobs
                            .iter()
                            .find(|job| Some(job.id) == farm.selected)
                            .or_else(|| snapshot.jobs.first())
                        {
                            egui::Frame::new()
                                .inner_margin(Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        theme::overline(
                                            ui,
                                            &format!("Job #{} · {}", job.id, job.name),
                                        );
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if ui.add(Button::subtle("Retry")).clicked() {
                                                    action = Some((job.id, "retry"));
                                                }
                                                if ui.add(Button::subtle("Cancel")).clicked() {
                                                    action = Some((job.id, "cancel"));
                                                }
                                                if ui.add(Button::subtle("Resume")).clicked() {
                                                    action = Some((job.id, "resume"));
                                                }
                                                if ui.add(Button::subtle("Pause")).clicked() {
                                                    action = Some((job.id, "pause"));
                                                }
                                            },
                                        );
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "frames {}-{} step {} · chunk size {} · priority {}",
                                                job.start, job.end, job.step, job.chunk_size, job.priority
                                            ))
                                            .font(theme::body_small())
                                            .color(theme::text_secondary()),
                                        );
                                        ui.label(
                                            RichText::new(format!("output {}", job.output))
                                                .font(theme::mono(11.0))
                                                .color(theme::text_muted()),
                                        );
                                        if !job.depends_on.is_empty() {
                                            let deps: Vec<String> = job
                                                .depends_on
                                                .iter()
                                                .map(|id| format!("#{id}"))
                                                .collect();
                                            ui.label(
                                                RichText::new(format!(
                                                    "depends on {}",
                                                    deps.join(", ")
                                                ))
                                                .font(theme::body_small())
                                                .color(theme::text_muted()),
                                            );
                                        }
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        for (label, width) in [
                                            ("CHUNK", 52.0),
                                            ("FRAMES", 66.0),
                                            ("STATE", 74.0),
                                            ("WORKER", 92.0),
                                            ("TRIES", 44.0),
                                        ] {
                                            ui.add_sized(
                                                [width, 16.0],
                                                egui::Label::new(
                                                    RichText::new(label)
                                                        .font(theme::label_small())
                                                        .color(theme::text_muted()),
                                                ),
                                            );
                                        }
                                        ui.label(
                                            RichText::new("FILES / ERROR")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        );
                                    });
                                    for chunk in snapshot
                                        .chunks
                                        .iter()
                                        .filter(|chunk| chunk.job == job.id)
                                    {
                                        let chunk_tone = chunk_tone(chunk.state);
                                        let frames = if chunk.frame_start == chunk.frame_end {
                                            format!("{}", chunk.frame_start)
                                        } else {
                                            format!("{}-{}", chunk.frame_start, chunk.frame_end)
                                        };
                                        let detail = if let Some(error) = &chunk.error {
                                            error.clone()
                                        } else if !chunk.files.is_empty() {
                                            chunk.files.join(", ")
                                        } else {
                                            String::new()
                                        };
                                        ui.horizontal(|ui| {
                                            ui.add_sized(
                                                [52.0, 18.0],
                                                egui::Label::new(
                                                    RichText::new(format!("#{}", chunk.index))
                                                        .font(theme::data())
                                                        .color(theme::text_secondary()),
                                                ),
                                            );
                                            ui.add_sized(
                                                [66.0, 18.0],
                                                egui::Label::new(
                                                    RichText::new(frames.clone())
                                                        .font(theme::body_small())
                                                        .color(theme::text_secondary()),
                                                ),
                                            );
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(74.0, 18.0),
                                                Layout::left_to_right(Align::Center),
                                                |ui| {
                                                    ui::badge(ui, chunk_tone, chunk.state.label());
                                                },
                                            );
                                            ui.add_sized(
                                                [92.0, 18.0],
                                                egui::Label::new(
                                                    RichText::new(
                                                        chunk.worker.as_deref().unwrap_or("-"),
                                                    )
                                                    .font(theme::body_small())
                                                    .color(theme::text_secondary()),
                                                ),
                                            );
                                            ui.add_sized(
                                                [44.0, 18.0],
                                                egui::Label::new(
                                                    RichText::new(format!("{}", chunk.attempts))
                                                        .font(theme::body_small())
                                                        .color(theme::text_secondary()),
                                                ),
                                            );
                                            if !detail.is_empty() {
                                                ui.label(
                                                    RichText::new(detail)
                                                        .font(theme::mono(11.0))
                                                        .color(if chunk.error.is_some() {
                                                            theme::down()
                                                        } else {
                                                            theme::text_muted()
                                                        }),
                                                );
                                            }
                                        });
                                    }
                                });
                        }
                        if !snapshot.workers.is_empty() {
                            theme::divider(ui);
                            egui::Frame::new()
                                .inner_margin(Margin::symmetric(12, 7))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        theme::overline(ui, "Workers");
                                        for worker in &snapshot.workers {
                                            let busy = worker.current_job.map(|job| {
                                                format!(
                                                    "job #{} chunk {}",
                                                    job,
                                                    worker.current_chunk.unwrap_or(0)
                                                )
                                            });
                                            let text = match busy {
                                                Some(busy) => format!(
                                                    "{} · {} · {} done · {} failed",
                                                    worker.name, busy, worker.chunks_done, worker.chunks_failed
                                                ),
                                                None => format!(
                                                    "{} · idle · {} done · {} failed",
                                                    worker.name, worker.chunks_done, worker.chunks_failed
                                                ),
                                            };
                                            ui.label(
                                                RichText::new(text)
                                                    .font(theme::body_small())
                                                    .color(theme::text_secondary()),
                                            );
                                        }
                                    });
                                });
                        }
                    } else {
                        egui::Frame::new()
                            .inner_margin(Margin::symmetric(12, 16))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("No queue snapshot yet")
                                        .font(theme::medium(12.0))
                                        .color(theme::text_primary()),
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new("Start the local server with `stream farm serve --port 8765`, then Refresh or Submit Scene. Workers join with `stream worker --server 127.0.0.1:8765`.")
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                );
                            });
                    }
                });
        }
        if refresh {
            self.farm.last_poll = 0.0;
            self.farm.refresh();
        }
        if submit {
            let scene = self
                .graph
                .to_scene_json(self.timeline)
                .unwrap_or_else(|_| "{}".to_string());
            let name = std::path::Path::new(self.scene_path)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .filter(|stem| !stem.is_empty())
                .unwrap_or("scene")
                .to_string();
            self.farm.submit_current(&scene, &name);
        }
        if let Some((id, act)) = action {
            self.farm.action(id, act);
        }
    }

    /// Render pane: output pattern, frame range, format, precision, AOVs and
    /// the Render button. The same settings feed the Render ROP, CLI and MCP.
    fn render_pane(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("Render")
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
        });
        let mut clicked = false;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(10.0);
            theme::overline(ui, "Output");
            ui.horizontal(|ui| {
                ui.label("Output pattern");
                let width = (ui.available_width() - 6.0).max(120.0);
                ui::text_input_sized(
                    ui,
                    &mut self.render_pane.pattern,
                    "beauty.$F4.exr",
                    width,
                    false,
                );
            });
            ui.horizontal(|ui| {
                ui.label("Format");
                let formats = ["PNG", "EXR", "JPG"];
                let mut format = self.render_pane.format.min(2);
                if ui::select(ui, "render_pane_format", &mut format, &formats, 82.0) {
                    self.render_pane.format = format;
                }
                ui.add_space(10.0);
                ui.label("EXR precision");
                let precisions = ["16-bit half", "32-bit float"];
                let mut precision = self.render_pane.precision.min(1);
                if ui::select(
                    ui,
                    "render_pane_precision",
                    &mut precision,
                    &precisions,
                    116.0,
                ) {
                    self.render_pane.precision = precision;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Start");
                let mut start = f64::from(self.render_pane.start);
                if ui::stepper(ui, &mut start, 1.0..=100000.0, 1.0, 0, 52.0) {
                    self.render_pane.start = start.round() as i32;
                }
                ui.label("End");
                let mut end = f64::from(self.render_pane.end);
                if ui::stepper(ui, &mut end, 1.0..=100000.0, 1.0, 0, 52.0) {
                    self.render_pane.end = end.round() as i32;
                }
                ui.label("Step");
                let mut step = f64::from(self.render_pane.step);
                if ui::stepper(ui, &mut step, 1.0..=1000.0, 1.0, 0, 46.0) {
                    self.render_pane.step = step.round() as i32;
                }
                ui::check(
                    ui,
                    &mut self.render_pane.overwrite,
                    "Overwrite existing frames",
                );
            });
            ui.add_space(8.0);
            theme::overline(ui, "AOVs");
            ui.horizontal(|ui| {
                ui::check(ui, &mut self.render_pane.aov_normal, "Normal");
                ui::check(ui, &mut self.render_pane.aov_depth, "Depth (Z)");
                ui::check(ui, &mut self.render_pane.aov_position, "Position");
            });
            ui.horizontal(|ui| {
                ui::check(ui, &mut self.render_pane.aov_object_id, "Object ID");
                ui::check(ui, &mut self.render_pane.aov_albedo, "Albedo");
            });
            ui.horizontal(|ui| {
                ui.label("AOV output");
                let modes = ["Same EXR layers", "Own files"];
                let mut selected = if self.render_pane.aov_layers { 0 } else { 1 };
                if ui::segmented(ui, &mut selected, &modes) {
                    self.render_pane.aov_layers = selected == 0;
                }
                let selected = self.render_pane.aovs();
                ui.label(if selected.is_empty() {
                    "no extra AOVs".to_string()
                } else {
                    format!("layers: {}", selected.join(", "))
                });
            });
            ui.add_space(8.0);
            theme::overline(ui, "Image");
            ui.horizontal(|ui| {
                ui.label("Width");
                number_u32(ui, &mut self.render_pane.width, 64..=4096, 8.0, 58.0);
                ui.label("Height");
                number_u32(ui, &mut self.render_pane.height, 64..=4096, 8.0, 58.0);
                ui.label("Samples");
                number_u32(ui, &mut self.render_pane.samples, 1..=64, 1.0, 46.0);
            });
            ui.horizontal(|ui| {
                ui::check(ui, &mut self.render_pane.path_trace, "Path trace");
                ui.add_enabled_ui(self.render_pane.path_trace, |ui| {
                    ui.label("Bounces");
                    let mut bounces = f64::from(self.render_pane.bounces);
                    if ui::stepper(ui, &mut bounces, 1.0..=16.0, 1.0, 0, 42.0) {
                        self.render_pane.bounces = bounces.round() as u32;
                    }
                });
            });
            ui.add_space(8.0);
            theme::overline(ui, "Camera Effects");
            ui.horizontal(|ui| {
                ui.label("Focus distance");
                let mut focus = f64::from(self.render_pane.focus_distance);
                if ui::slider_value(ui, "", &mut focus, 0.0..=1000.0, 0.5, 2) {
                    self.render_pane.focus_distance = focus as f32;
                }
                ui.label("F-stop");
                number_f32_range(ui, &mut self.render_pane.f_stop, 0.0..=64.0, 0.05, 2, 56.0);
            });
            ui.horizontal(|ui| {
                ui.label("Shutter");
                number_f32_range(ui, &mut self.render_pane.shutter, 0.0..=4.0, 0.02, 2, 56.0);
                ui.label("Motion samples");
                let mut samples = f64::from(self.render_pane.motion_samples);
                if ui::stepper(ui, &mut samples, 1.0..=32.0, 1.0, 0, 42.0) {
                    self.render_pane.motion_samples = samples.round() as u32;
                }
            });
            ui.add_space(12.0);
            if ui.add(Button::primary("Render Sequence")).clicked() {
                clicked = true;
            }
            if !self.render_pane.message.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(&self.render_pane.message)
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            }
        });
        if clicked {
            self.run_render_pane();
        }
    }

    fn run_render_pane(&mut self) {
        let request = self.render_pane.request();
        let format = if request.format.is_empty() {
            "exr".to_string()
        } else {
            request.format.clone()
        };
        let frames: Vec<i32> = match request.frames {
            Some((start, end, step)) => {
                let step = step.abs().max(1);
                if start <= end {
                    (start..=end).step_by(step as usize).collect()
                } else {
                    let mut frames = Vec::new();
                    let mut frame = start;
                    while frame >= end {
                        frames.push(frame);
                        frame -= step;
                    }
                    frames
                }
            }
            None => vec![request.frame.round() as i32],
        };
        let total = frames.len();
        let mut lines = Vec::new();
        let mut written = 0usize;
        for (index, frame) in frames.iter().enumerate() {
            let output_path = crate::headless::frame_path(&request.path, *frame as f32);
            if !request.overwrite && output_path.is_file() {
                lines.push(format!(
                    "frame {}/{}: skipped {} (exists)",
                    index + 1,
                    total,
                    output_path.display()
                ));
                continue;
            }
            self.graph.set_frame(*frame as f32);
            let Some(geometry) = self.graph.evaluate() else {
                self.render_pane.message = format!("Render failed at frame {frame}: no geometry");
                return;
            };
            let width = request.width.clamp(64, 4096);
            let height = request.height.clamp(64, 4096);
            let camera = &self.viewport.camera;
            let render_camera = crate::render::RenderCamera {
                eye: camera.eye(),
                target: camera.target,
                up: glam::Vec3::Y,
                fov_y: camera.fov_y,
                ortho: camera.ortho,
            };
            let settings = crate::render::RenderSettings {
                width,
                height,
                samples: request.samples.clamp(1, 64),
                denoise: true,
                texture: None,
                path_trace: request.path_trace,
                bounces: request.bounces.clamp(1, 16),
                focus_distance: self.render_pane.focus_distance.max(0.0),
                f_stop: self.render_pane.f_stop.max(0.0),
                focal_mm: 50.0,
                sensor_mm: 36.0,
                shutter: self.render_pane.shutter.max(0.0),
                motion_samples: self.render_pane.motion_samples.clamp(1, 32),
            };
            let lights = self.viewport.lights.clone();
            let outputs = crate::render::render_motion_blur(
                &mut self.graph,
                &geometry,
                &render_camera,
                &lights,
                &settings,
                *frame as f32,
            );
            let files = match crate::headless::encode_outputs(
                &output_path,
                &format,
                width,
                height,
                &outputs,
                &request,
            ) {
                Ok(files) => files,
                Err(error) => {
                    self.render_pane.message = format!("Render failed: {error}");
                    return;
                }
            };
            #[cfg(not(target_arch = "wasm32"))]
            for (target, bytes) in &files {
                if let Some(parent) = target.parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(error) = std::fs::write(target, bytes) {
                    self.render_pane.message = format!(
                        "Render failed: could not write {}: {error}",
                        target.display()
                    );
                    return;
                }
            }
            #[cfg(target_arch = "wasm32")]
            for (target, bytes) in &files {
                let name = target
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("render")
                    .to_string();
                let mime = match format.as_str() {
                    "png" => "image/png",
                    "jpg" | "jpeg" => "image/jpeg",
                    _ => "image/x-exr",
                };
                crate::web::download(&name, mime, bytes);
            }
            written += 1;
            lines.push(format!(
                "frame {}/{}: rendered {} ({width}x{height}, {} samples{})",
                index + 1,
                total,
                output_path.display(),
                settings.samples,
                if settings.path_trace {
                    ", path traced"
                } else {
                    ""
                }
            ));
        }
        self.render_pane.message = format!(
            "Rendered {written} frame(s) to {}{}\n{}",
            request.path.display(),
            if request.aovs.is_empty() {
                String::new()
            } else {
                format!(" · AOVs: {}", request.aovs.join(", "))
            },
            lines.join("\n")
        );
    }

    /// HScript Console: a transcript over a one-line input. Commands run in
    /// the shared HScript engine; `opset` writes parameters and re-cooks.
    fn console_pane(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("HScript")
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
            let cwd = self.console.session.cwd.clone();
            ui.add_space(8.0);
            ui.label(
                RichText::new(cwd)
                    .font(theme::mono(11.5))
                    .color(theme::text_secondary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let frame = self.console.session.frame;
                ui.label(
                    RichText::new(format!(
                        "frame {}",
                        crate::hscript::format_number(frame as f64)
                    ))
                    .font(theme::data())
                    .color(theme::text_muted()),
                );
            });
        });

        let body = ui.available_rect_before_wrap();
        ui.allocate_rect(body, Sense::hover());
        let painter = ui.painter_at(body);
        painter.rect_filled(body, CornerRadius::same(0), theme::bg_canvas());

        let input_height = 34.0;
        let input_rect = egui::Rect::from_min_max(
            egui::pos2(body.left(), body.bottom() - input_height),
            body.max,
        );
        let transcript_rect =
            egui::Rect::from_min_max(body.min, egui::pos2(body.right(), input_rect.top()));
        ui.painter()
            .rect_filled(input_rect, CornerRadius::same(0), theme::bg_surface());
        ui.painter().hline(
            input_rect.x_range(),
            input_rect.top(),
            Stroke::new(1.0, theme::border_subtle()),
        );

        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(transcript_rect.shrink2(Vec2::new(10.0, 8.0)))
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("hscript-console-scroll")
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        for line in &self.console.lines {
                            let (prefix, color) = match line.kind {
                                crate::hscript::ConsoleLineKind::Input => ("> ", theme::accent()),
                                crate::hscript::ConsoleLineKind::Output => {
                                    ("", theme::text_primary())
                                }
                                crate::hscript::ConsoleLineKind::Error => ("", theme::down()),
                                crate::hscript::ConsoleLineKind::Info => ("", theme::text_muted()),
                            };
                            let text = format!("{prefix}{}", line.text);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text).font(theme::mono(11.5)).color(color),
                                )
                                .wrap(),
                            );
                        }
                    });
            },
        );

        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(input_rect.shrink2(Vec2::new(10.0, 4.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.label(
                    RichText::new(">")
                        .font(theme::mono(12.0))
                        .color(theme::accent()),
                );
                // A single-line input gives up focus on Enter, so remember
                // whether it was focused before this frame handled the key.
                let focus_id = egui::Id::unique("hscript-console-focus");
                let was_focused = ui.data(|data| data.get_temp::<bool>(focus_id).unwrap_or(false));
                let response = ui.add(
                    TextInput::new(&mut self.console.input)
                        .hint("HScript command…")
                        .width(ui.available_width()),
                );
                if self.console.focus_input {
                    response.request_focus();
                    self.console.focus_input = false;
                }
                let has_focus = response.has_focus();
                let focused = was_focused || has_focus;
                ui.data_mut(|data| data.insert_temp(focus_id, has_focus));
                let (up, down, enter) = ui.input(|input| {
                    (
                        input.key_pressed(egui::Key::ArrowUp),
                        input.key_pressed(egui::Key::ArrowDown),
                        input.key_pressed(egui::Key::Enter),
                    )
                });
                if (up || down) && focused {
                    let count = self.console.history.len();
                    if count > 0 {
                        let next = match (self.console.history_at, up, down) {
                            (None, true, _) => Some(count - 1),
                            (Some(index), true, _) => Some(index.saturating_sub(1)),
                            (Some(index), _, true) if index + 1 < count => Some(index + 1),
                            (Some(_), _, true) => None,
                            (index, _, _) => index,
                        };
                        self.console.history_at = next;
                        self.console.input = next
                            .map(|index| self.console.history[index].clone())
                            .unwrap_or_default();
                    }
                } else if enter && focused {
                    let text = std::mem::take(&mut self.console.input);
                    if !text.trim().is_empty() {
                        let report = self.console.submit(self.graph, self.timeline, &text);
                        if report.mutations > 0 {
                            self.mutated = true;
                        }
                        if let Some(error) = report.errors.first() {
                            self.set_feedback(format!("HScript: {error}"));
                        }
                    }
                    self.console.focus_input = true;
                }
            },
        );
    }

    /// Draw a user Python panel.  Python errors become an error pane; a Rust
    /// panic in the bridge is caught here so the rest of the app carries on.
    fn python_panel(&mut self, ui: &mut egui::Ui, name: &str) {
        let input = crate::panels::PanelContext {
            graph: self.graph,
            selected: *self.selected,
            scene_path: self.scene_path,
        };
        let outcome = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            crate::panels::show(ui, name, &input)
        })) {
            Ok(outcome) => outcome,
            Err(payload) => {
                let detail = if let Some(text) = payload.downcast_ref::<&str>() {
                    (*text).to_string()
                } else if let Some(text) = payload.downcast_ref::<String>() {
                    text.clone()
                } else {
                    "unknown panic".to_string()
                };
                let traceback = format!("Rust panic in Python panel {name:?}: {detail}");
                let _ = crate::panels::error_panel(ui, name, &traceback, false);
                crate::panels::PanelOutcome {
                    error: Some(traceback),
                    ..crate::panels::PanelOutcome::default()
                }
            }
        };
        for (path, parameter, value) in &outcome.params {
            if self.graph.panel_set_parameter(path, parameter, value) {
                self.mutated = true;
            }
        }
        if let Some(path) = outcome.selection.first()
            && let Some(id) = self.graph.node_id_by_hom_path(path)
        {
            *self.selected = Some(id);
            self.network.fit = true;
        }
        if let Some(message) = outcome.status {
            self.set_feedback(message);
        }
    }

    // ---- scene view --------------------------------------------------------

    fn scene_view(&mut self, ui: &mut egui::Ui) {
        let body = ui.max_rect();
        ui.painter()
            .rect_filled(body, CornerRadius::same(0), theme::bg_surface());
        ui.allocate_rect(body, Sense::hover());

        let toolbar_height = theme::tokens_for(ui).components.bars.toolbar;
        let toolbar_rect =
            egui::Rect::from_min_size(body.min, Vec2::new(body.width(), toolbar_height));
        ui.painter()
            .rect_filled(toolbar_rect, CornerRadius::same(0), theme::bg_surface());
        ui.painter().hline(
            toolbar_rect.x_range(),
            toolbar_rect.bottom(),
            Stroke::new(1.0, theme::border_subtle()),
        );
        self.scene_toolbar(ui, toolbar_rect);

        let content = egui::Rect::from_min_max(
            egui::pos2(body.left(), toolbar_rect.bottom() + 1.0),
            body.max,
        );
        let rail_width = 30.0;
        let left_rect =
            egui::Rect::from_min_size(content.min, Vec2::new(rail_width, content.height()));
        let right_rect = egui::Rect::from_min_size(
            egui::pos2(content.right() - rail_width, content.top()),
            Vec2::new(rail_width, content.height()),
        );
        let viewport_rect = egui::Rect::from_min_max(
            egui::pos2(left_rect.right(), content.top()),
            egui::pos2(right_rect.left(), content.bottom()),
        );

        self.scene_left_rail(ui, left_rect);
        self.scene_right_rail(ui, right_rect);

        if self
            .graph
            .active_camera
            .and_then(|id| self.graph.node(id))
            .is_none_or(|node| node.kind != NodeKind::Camera && node.kind != NodeKind::ObjCam)
        {
            self.graph.active_camera = None;
        }
        let frame = self.frame();
        self.viewport.camera_override = self.graph.active_camera.and_then(|id| {
            self.graph.node(id).map(|node| {
                if node.kind == NodeKind::ObjCam {
                    nodes::obj_camera_pose(&node.resolved(frame))
                } else {
                    nodes::camera_pose(&node.resolved(frame))
                }
            })
        });
        self.viewport.lights = self
            .graph
            .nodes()
            .into_iter()
            .filter_map(|id| {
                self.graph.node(id).and_then(|node| {
                    if node.kind == NodeKind::ObjLight {
                        Some(nodes::obj_light_data(&node.resolved(frame)))
                    } else if node.kind == NodeKind::Light {
                        Some(nodes::light_data(&node.resolved(frame)))
                    } else {
                        None
                    }
                })
            })
            .take(4)
            .collect();

        // App evaluated the display graph once for this frame. Reuse that
        // result and the composed gizmo geometry unless something changed.
        let display_geometry = self.geometry.clone();
        let scene_geometry = self
            .scene_cache
            .resolve(self.graph, display_geometry, frame);
        let scene_geometry = heightfield_preview(self.graph, *self.selected, scene_geometry);
        // A new display geometry drops the component selection, as in Houdini.
        let selection_stale = match (&self.viewport.picked_geometry, &scene_geometry) {
            (Some(picked), Some(geometry)) => !Arc::ptr_eq(picked, geometry),
            (None, None) => false,
            _ => true,
        };
        if selection_stale {
            self.viewport.clear_picked();
        }
        let preview_geometry = scene_geometry.clone();
        let inner = ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(viewport_rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| self.viewport.ui(ui, scene_geometry),
        );
        let response = inner.inner;

        // Subdivision cage display and `[` / `]` refinement keys.
        self.subdivision_cage(ui, viewport_rect, response.hovered());

        // An active VEX Surface material or VEX light paints the Scene View
        // with the same CPU renderer as the headless still, cached by material,
        // lights, geometry, camera and size.
        let vex_material = self.graph.active_material(frame);
        let baked_texture = preview_geometry
            .as_ref()
            .and_then(|geometry| geometry.baked.clone());
        let overlay_lights = self.graph.scene_lights(frame);
        let has_vex_lights = overlay_lights
            .iter()
            .any(|light| light.light_source.is_some() || light.shadow_source.is_some());
        if self.vex_overlay
            && !self.viewport.quad
            && (vex_material.is_some() || has_vex_lights || baked_texture.is_some())
            && let Some(geometry) = &preview_geometry
        {
            let (eye, target) = match &self.viewport.camera_override {
                Some(pose) => (pose.eye, pose.target),
                None => (self.viewport.camera.eye(), self.viewport.camera.target),
            };
            // The live preview covers the whole pane, so it renders at the
            // pane's physical pixel size: points x pixels_per_point. A fixed
            // 240 px wide target looked blocky on every larger pane, and
            // ignoring the scale factor made it blurry at 125 % and 150 %.
            let [full_width, full_height] = preview_render_size(
                viewport_rect.width(),
                viewport_rect.height(),
                ui.ctx().pixels_per_point(),
                PREVIEW_MAX_WIDTH,
            );
            let mut key_inputs = Vec::new();
            if let Some(node) = self
                .graph
                .nodes()
                .into_iter()
                .filter_map(|id| self.graph.node(id))
                .find(|node| node.kind == NodeKind::MatNetwork)
            {
                key_inputs
                    .extend_from_slice(&shader::material_key(&node.resolved(frame)).to_le_bytes());
            }
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            if let Some(texture) = &baked_texture {
                texture.key.hash(&mut hasher);
            }
            key_inputs.hash(&mut hasher);
            let scene_lights = overlay_lights;
            for light in &scene_lights {
                for value in [
                    light.kind as f32,
                    light.position.x,
                    light.position.y,
                    light.position.z,
                    light.direction.x,
                    light.direction.y,
                    light.direction.z,
                    light.color.x,
                    light.color.y,
                    light.color.z,
                    light.intensity,
                    light.cone,
                    light.width,
                    light.height,
                    light.units as f32,
                    light.shape as f32,
                    light.penumbra,
                    light.falloff,
                ] {
                    value.to_bits().hash(&mut hasher);
                }
                light.include.hash(&mut hasher);
                light.exclude.hash(&mut hasher);
                light.light_source.hash(&mut hasher);
                light.shadow_source.hash(&mut hasher);
            }
            for value in [
                eye.x,
                eye.y,
                eye.z,
                target.x,
                target.y,
                target.z,
                self.viewport.camera.fov_y,
                full_width as f32,
                full_height as f32,
            ] {
                value.to_bits().hash(&mut hasher);
            }
            for point in &geometry.positions {
                for value in [point.x, point.y, point.z] {
                    value.to_bits().hash(&mut hasher);
                }
            }
            geometry.indices.len().hash(&mut hasher);
            let key = hasher.finish();
            let now = ui.input(|input| input.time);
            if key != self.vex_preview.key {
                self.vex_preview.key = key;
                self.vex_preview.changed_at = now;
            }
            let since = (now - self.vex_preview.changed_at).max(0.0);
            // Draw a half-size draft while the camera or scene moves, then
            // refine to the full physical pixel size once it settles.
            let settled = self.docs_shot || since >= PREVIEW_SETTLE_SECONDS;
            let [render_width, render_height] = if settled {
                [full_width, full_height]
            } else {
                preview_draft_size([full_width, full_height])
            };
            if self.vex_preview.rendered != Some((key, render_width, render_height))
                || self.vex_preview.texture.is_none()
            {
                let colors = if let Some(texture) = &baked_texture {
                    let material = shader::SurfaceShader::baked(texture.clone());
                    let camera = matrender::Camera {
                        eye,
                        target,
                        up: glam::Vec3::Y,
                        fov_y: self.viewport.camera.fov_y,
                    };
                    let mesh = matrender::mesh_from_geometry(geometry, material);
                    let (rendered, _) = matrender::render(
                        &[mesh],
                        &camera,
                        &shader::preview_lights(),
                        glam::Vec3::splat(0.04),
                        render_width,
                        render_height,
                    );
                    egui::ColorImage::from_rgba_unmultiplied(
                        [rendered.width as usize, rendered.height as usize],
                        &rendered.to_rgba8(),
                    )
                } else if let Some(material) = vex_material {
                    let camera = matrender::Camera {
                        eye,
                        target,
                        up: glam::Vec3::Y,
                        fov_y: self.viewport.camera.fov_y,
                    };
                    let mesh = matrender::mesh_from_geometry(geometry, material);
                    let (rendered, _) = if scene_lights.is_empty() {
                        matrender::render(
                            &[mesh],
                            &camera,
                            &shader::preview_lights(),
                            glam::Vec3::splat(0.04),
                            render_width,
                            render_height,
                        )
                    } else {
                        matrender::render_lights(
                            &[mesh],
                            &camera,
                            &scene_lights,
                            glam::Vec3::ZERO,
                            render_width,
                            render_height,
                        )
                    };
                    egui::ColorImage::from_rgba_unmultiplied(
                        [rendered.width as usize, rendered.height as usize],
                        &rendered.to_rgba8(),
                    )
                } else {
                    let camera = crate::render::RenderCamera {
                        eye,
                        target,
                        up: glam::Vec3::Y,
                        fov_y: self.viewport.camera.fov_y,
                        ortho: false,
                    };
                    let settings = crate::render::RenderSettings {
                        width: render_width,
                        height: render_height,
                        samples: 1,
                        denoise: false,
                        texture: None,
                        path_trace: false,
                        bounces: 1,
                        ..crate::render::RenderSettings::default()
                    };
                    let output =
                        crate::render::render_outputs(geometry, &camera, &scene_lights, &settings);
                    egui::ColorImage::from_rgba_unmultiplied(
                        [render_width as usize, render_height as usize],
                        &output.beauty,
                    )
                };
                match &mut self.vex_preview.texture {
                    Some(handle) => {
                        handle.set(colors, egui::TextureOptions::LINEAR);
                    }
                    None => {
                        self.vex_preview.texture = Some(ui.ctx().load_texture(
                            "vex-view-preview",
                            colors,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
                self.vex_preview.rendered = Some((key, render_width, render_height));
            }
            if !settled {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(
                        (PREVIEW_SETTLE_SECONDS - since).max(0.01),
                    ));
            }
            if let Some(handle) = &self.vex_preview.texture {
                ui.painter().image(
                    handle.id(),
                    viewport_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    theme::tint(),
                );
            }
        }
        self.viewport_overlay(ui, viewport_rect);
        if let Some(geometry) = &preview_geometry {
            scene_udim_badge(ui, viewport_rect, geometry);
            scene_volume_badge(ui, viewport_rect, geometry);
            scene_ocean_badge(ui, viewport_rect, geometry);
        }
        // Picking works on the pane the live camera draws into; with the
        // quad layout open that is the top-left perspective pane.
        let pick_rect = self.viewport.perspective_rect(viewport_rect);

        // Selected points, edges, primitives or vertices ride on the shaded
        // image, coloured the way Houdini highlights a component selection.
        if let Some(geometry) = &self.viewport.picked_geometry {
            self.viewport
                .paint_selection(ui.painter(), pick_rect, geometry);
        }
        self.draw_handles(ui, pick_rect);
        let plane_active = self.poly_plane_gizmo(ui, pick_rect, &response);

        let pointer_in_view = ui.input(|input| {
            input
                .pointer
                .interact_pos()
                .is_some_and(|pos| pos.y > viewport_rect.top() + 38.0)
        });
        // Houdini's C opens a radial menu of the scene-view tools: hold C,
        // point at a wedge and release to switch, or press Esc to cancel.
        const RADIAL_TOOLS: [ViewportTool; 5] = [
            ViewportTool::Orbit,
            ViewportTool::Select,
            ViewportTool::Move,
            ViewportTool::Rotate,
            ViewportTool::Scale,
        ];
        let radial_held = ui.input(|input| {
            input.key_down(egui::Key::C)
                && !input.modifiers.alt
                && !input.modifiers.command
                && !input.modifiers.shift
        });
        if radial_held && pointer_in_view {
            let pointer = ui.input(|input| input.pointer.hover_pos());
            if self.viewport.radial.is_none() {
                self.viewport.radial = pointer.map(|center| crate::viewport::RadialMenu {
                    center,
                    highlighted: None,
                });
            }
            if let (Some(radial), Some(pointer)) = (self.viewport.radial.as_mut(), pointer) {
                let offset = pointer - radial.center;
                let angle = offset.y.atan2(offset.x) + std::f32::consts::FRAC_PI_2;
                let slot = (angle.rem_euclid(std::f32::consts::TAU)
                    / (std::f32::consts::TAU / RADIAL_TOOLS.len() as f32))
                    .floor() as usize;
                radial.highlighted =
                    (offset.length() > 30.0).then_some(slot.min(RADIAL_TOOLS.len() - 1));
                let painter = ui.painter();
                painter.circle_filled(
                    radial.center,
                    86.0,
                    theme::bg_overlay().gamma_multiply(0.96),
                );
                painter.circle_stroke(
                    radial.center,
                    86.0,
                    Stroke::new(1.0, theme::border_strong()),
                );
                for (index, tool) in RADIAL_TOOLS.iter().enumerate() {
                    let wedge = -std::f32::consts::FRAC_PI_2
                        + std::f32::consts::TAU * index as f32 / RADIAL_TOOLS.len() as f32;
                    let position = radial.center + Vec2::new(wedge.cos(), wedge.sin()) * 58.0;
                    let active = radial.highlighted == Some(index);
                    if active {
                        painter.circle_filled(position, 21.0, theme::accent().gamma_multiply(0.3));
                    }
                    icons::paint(
                        painter,
                        egui::Rect::from_center_size(position, Vec2::splat(18.0)),
                        tool.icon(),
                        if active {
                            theme::text_primary()
                        } else {
                            theme::text_muted()
                        },
                    );
                    painter.text(
                        position + Vec2::new(0.0, 13.0),
                        Align2::CENTER_TOP,
                        tool.label(),
                        theme::micro(),
                        if active {
                            theme::text_primary()
                        } else {
                            theme::text_muted()
                        },
                    );
                }
            }
        } else if let Some(radial) = self.viewport.radial.take() {
            if let Some(slot) = radial.highlighted {
                let tool = RADIAL_TOOLS[slot];
                *self.active_tool = tool;
                self.set_feedback(format!("{} tool", tool.label()));
            }
        }

        let (alt, shift) = ui.input(|input| (input.modifiers.alt, input.modifiers.shift));
        let transform_mode = matches!(
            self.active_tool,
            ViewportTool::Move | ViewportTool::Rotate | ViewportTool::Scale
        );
        if pointer_in_view && !alt && !shift && transform_mode && !plane_active {
            if response.drag_started_by(egui::PointerButton::Primary) {
                self.transform_drag_started = true;
                self.ensure_transform_target();
                *self.handle_axis = ui
                    .input(|input| input.pointer.interact_pos())
                    .and_then(|pos| self.handle_at(pick_rect, pos));
            }
            if response.dragged_by(egui::PointerButton::Primary) {
                // Houdini constrains a drag with X / V / C (X, Y, Z axes).
                let held = ui.input(|input| {
                    if input.key_down(egui::Key::X) {
                        Some(0)
                    } else if input.key_down(egui::Key::V) {
                        Some(1)
                    } else if input.key_down(egui::Key::C) {
                        Some(2)
                    } else {
                        None
                    }
                });
                if let Some(axis) = held {
                    *self.handle_axis = Some(axis);
                }
                let delta = ui.input(|input| input.pointer.delta());
                if delta != Vec2::ZERO {
                    let constraint = self.handle_axis.and_then(|axis| {
                        axis_constraint(self.geometry.as_deref(), &self.viewport, pick_rect, axis)
                    });
                    self.drag_transform(delta, constraint);
                }
            }
        } else if pointer_in_view
            && !alt
            && *self.active_tool == ViewportTool::Hand
            && response.dragged_by(egui::PointerButton::Primary)
        {
            self.free_camera();
            let delta = ui.input(|input| input.pointer.delta());
            self.viewport.camera.pan(delta.x, delta.y);
        } else if pointer_in_view
            && !alt
            && *self.active_tool == ViewportTool::Orbit
            && response.dragged_by(egui::PointerButton::Primary)
        {
            self.free_camera();
            let delta = ui.input(|input| input.pointer.delta());
            self.viewport.camera.orbit(delta.x, delta.y);
        } else if pointer_in_view
            && !alt
            && *self.active_tool == ViewportTool::Dolly
            && response.dragged_by(egui::PointerButton::Primary)
        {
            self.free_camera();
            let delta = ui.input(|input| input.pointer.delta());
            self.viewport.camera.dolly(delta.y);
        }

        // A drag that began on the viewport may end outside it or after a
        // modifier changed; clear the transform handle and tell App either way.
        if response.drag_stopped() {
            self.transform_drag_stopped = true;
            *self.handle_axis = None;
        }

        if pointer_in_view && *self.active_tool == ViewportTool::Curve {
            self.curve_edit(ui, pick_rect, &response, shift);
        }
        if pointer_in_view && *self.active_tool == ViewportTool::PolyDraw {
            self.poly_draw_edit(ui, pick_rect, &response, shift);
        }
        if pointer_in_view && *self.active_tool == ViewportTool::SplinePen {
            self.spline_pen_edit(ui, pick_rect, &response);
        }
        if *self.active_tool == ViewportTool::Sculpt {
            self.sculpt_edit(ui, pick_rect, viewport_rect, &response, pointer_in_view);
        }

        // Houdini's marquee selection: drag a box with the Select tool and
        // every point inside it is selected on release.
        if *self.active_tool == ViewportTool::Select
            && self.viewport.mode.is_component()
            && pointer_in_view
            && !alt
            && !plane_active
        {
            if response.drag_started_by(egui::PointerButton::Primary) {
                self.viewport.marquee = ui.input(|input| input.pointer.interact_pos());
            }
            let pointer = ui.input(|input| input.pointer.interact_pos());
            if let (Some(origin), Some(pointer)) = (self.viewport.marquee, pointer) {
                let area = egui::Rect::from_two_pos(origin, pointer);
                if response.dragged_by(egui::PointerButton::Primary) {
                    let painter = ui.painter();
                    painter.rect_filled(
                        area,
                        CornerRadius::same(0),
                        theme::accent().gamma_multiply(0.12),
                    );
                    painter.rect_stroke(
                        area,
                        CornerRadius::same(0),
                        Stroke::new(1.0, theme::accent()),
                        egui::StrokeKind::Inside,
                    );
                }
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    self.viewport.marquee = None;
                    let additive = ui.input(|input| input.modifiers.shift);
                    let picked = match &self.geometry {
                        Some(geometry) if area.width() > 2.0 && area.height() > 2.0 => {
                            self.viewport.components_in(pick_rect, geometry, area)
                        }
                        _ => Vec::new(),
                    };
                    if let (false, Some(geometry)) = (picked.is_empty(), &self.geometry) {
                        self.viewport.apply_components(&picked, additive);
                        self.viewport.picked_geometry = Some(Arc::clone(geometry));
                    } else if !additive {
                        self.viewport.clear_picked();
                    }
                    let count = self.viewport.selection_count();
                    let noun = self.viewport.mode.noun();
                    self.set_feedback(format!(
                        "{count} {noun}{} selected",
                        if count == 1 { "" } else { "s" }
                    ));
                }
            }
        }

        if response.clicked() && pointer_in_view && !alt {
            if let Some(kind) = self.active_tool.node_kind().filter(|_| !shift) {
                create_sop(self.graph, self.selected, kind, None);
                self.set_feedback(format!(
                    "Added {} from the viewport tool",
                    self.active_tool.label()
                ));
                *self.active_tool = ViewportTool::Select;
                self.mutated = true;
            } else if *self.active_tool == ViewportTool::Select {
                if let Some(display) = self.graph.display {
                    *self.selected = Some(display);
                }
                let pointer = ui.input(|input| input.pointer.interact_pos());
                let picked = match (&self.geometry, pointer) {
                    (Some(geometry), Some(pointer)) => self
                        .viewport
                        .pick_component(pick_rect, geometry, pointer, 12.0)
                        .map(|hit| (hit, Arc::clone(geometry))),
                    _ => None,
                };
                // A plain click replaces the selection; Shift adds to it, and
                // Shift-clicking a selected component again deselects it.
                if let Some((hit, geometry)) = picked {
                    let same_geometry = self
                        .viewport
                        .picked_geometry
                        .as_ref()
                        .is_some_and(|picked| Arc::ptr_eq(picked, &geometry));
                    if shift && same_geometry {
                        self.viewport.toggle_component(hit);
                    } else {
                        self.viewport.select_component(hit);
                    }
                    self.viewport.picked_geometry = Some(geometry);
                    let count = self.viewport.selection_count();
                    let noun = self.viewport.mode.noun();
                    self.set_feedback(format!(
                        "{count} {noun}{} selected",
                        if count == 1 { "" } else { "s" }
                    ));
                } else {
                    self.viewport.clear_picked();
                }
            }
        }
    }

    /// Find a Transform SOP feeding the displayed chain, or append one so the
    /// viewport Move/Rotate/Scale tools always have a real operator to edit.
    fn ensure_transform_target(&mut self) {
        if let Some(display) = self.graph.display {
            if let Some(target) = transform_in_chain(self.graph, display) {
                *self.selected = Some(target);
                return;
            }
            if let Some(selected) = *self.selected {
                if let Some(target) = transform_in_chain(self.graph, selected) {
                    *self.selected = Some(target);
                    return;
                }
            }
            *self.selected = Some(display);
            let id = create_sop(
                self.graph,
                self.selected,
                NodeKind::Transform,
                Some("Transform"),
            );
            self.graph.set_display(Some(id));
            self.set_feedback("Added a Transform SOP for the viewport tool");
            self.mutated = true;
        } else {
            self.set_feedback("Add geometry before using the viewport transform tools");
        }
    }

    /// The transform handle under `pointer`, if any.
    fn handle_at(&self, rect: egui::Rect, pointer: egui::Pos2) -> Option<usize> {
        let geometry = self.geometry.as_deref()?;
        let pivot = geometry.bounds().center();
        let length = handle_length(geometry);
        let mut best: Option<(usize, f32)> = None;
        for axis in 0..3 {
            let from = self.viewport.screen_position(rect, pivot)?;
            let tip = self
                .viewport
                .screen_position(rect, pivot + axis_vector(axis) * length)?;
            let distance = distance_to_segment(pointer, from, tip);
            if distance <= 9.0 && best.is_none_or(|(_, closest)| distance < closest) {
                best = Some((axis, distance));
            }
        }
        best.map(|(axis, _)| axis)
    }

    /// Draw the Move/Rotate/Scale handles at the geometry pivot.
    fn draw_handles(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let mode = *self.active_tool;
        if !matches!(
            mode,
            ViewportTool::Move | ViewportTool::Rotate | ViewportTool::Scale
        ) {
            return;
        }
        let Some(geometry) = self.geometry.clone() else {
            return;
        };
        let pivot = geometry.bounds().center();
        let length = handle_length(&geometry);
        let colors = [theme::down(), theme::up(), theme::info()];
        let painter = ui.painter();
        let Some(center) = self.viewport.screen_position(rect, pivot) else {
            return;
        };
        for axis in 0..3 {
            let active = *self.handle_axis == Some(axis);
            let color = if active {
                colors[axis]
            } else {
                colors[axis].gamma_multiply(0.75)
            };
            let stroke = Stroke::new(if active { 2.6 } else { 1.6 }, color);
            match mode {
                ViewportTool::Rotate => {
                    let (u, v) = ring_axes(axis);
                    let radius = length * 0.85;
                    let mut points = Vec::with_capacity(49);
                    for step in 0..=48 {
                        let angle = step as f32 / 48.0 * std::f32::consts::TAU;
                        let position = pivot + (u * angle.cos() + v * angle.sin()) * radius;
                        if let Some(screen) = self.viewport.screen_position(rect, position) {
                            points.push(screen);
                        }
                    }
                    if points.len() > 1 {
                        painter.add(egui::Shape::line(points, stroke));
                    }
                }
                _ => {
                    let Some(tip) = self
                        .viewport
                        .screen_position(rect, pivot + axis_vector(axis) * length)
                    else {
                        continue;
                    };
                    painter.line_segment([center, tip], stroke);
                    if mode == ViewportTool::Scale {
                        painter.rect_stroke(
                            egui::Rect::from_center_size(tip, Vec2::splat(7.0)),
                            CornerRadius::same(1),
                            stroke,
                            egui::StrokeKind::Middle,
                        );
                    } else {
                        let direction = (tip - center).normalized();
                        let normal = Vec2::new(-direction.y, direction.x);
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                tip,
                                tip - direction * 9.0 + normal * 4.0,
                                tip - direction * 9.0 - normal * 4.0,
                            ],
                            color,
                            Stroke::NONE,
                        ));
                    }
                }
            }
        }
        painter.rect_stroke(
            egui::Rect::from_center_size(center, Vec2::splat(7.0)),
            CornerRadius::same(1),
            Stroke::new(1.4, theme::text_muted()),
            egui::StrokeKind::Middle,
        );
    }

    /// Cutting-plane handle for the selected PolySplit or PolyCut operator.
    /// The plane follows the operator's Position and Axis parameters; drag the
    /// centre handle along the axis to move the cut. The drag uses the same
    /// `transform_drag_started` / `transform_drag_stopped` flags as the
    /// viewport transform handles, so one drag is one undo step.
    fn poly_plane_gizmo(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        response: &egui::Response,
    ) -> bool {
        let Some(id) = *self.selected else {
            return false;
        };
        let Some(node) = self.graph.node(id) else {
            return false;
        };
        let kind = node.kind;
        if !matches!(kind, NodeKind::PolySplit | NodeKind::PolyCut) {
            return false;
        }
        let resolved = node.resolved(self.frame());
        let mut axis = resolved.ev(1).min(2);
        let mut position = resolved.f(0);
        let Some(geometry) = self.geometry.clone() else {
            return false;
        };
        if geometry.point_count() == 0 {
            return false;
        }
        let bounds = geometry.bounds();
        let center = bounds.center();
        let size = bounds.size().max(glam::Vec3::splat(0.2));
        let mut plane_center = center;
        plane_center[axis] = position;
        let axis_vector = |index: usize| match index {
            0 => glam::Vec3::X,
            1 => glam::Vec3::Y,
            _ => glam::Vec3::Z,
        };
        let (ua, va) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let hu = (size[ua] * 0.62).max(0.3);
        let hv = (size[va] * 0.62).max(0.3);
        let u = axis_vector(ua);
        let v = axis_vector(va);
        let corners = [
            plane_center - u * hu - v * hv,
            plane_center + u * hu - v * hv,
            plane_center + u * hu + v * hv,
            plane_center - u * hu + v * hv,
        ];
        let projected: Option<Vec<egui::Pos2>> = corners
            .iter()
            .map(|corner| self.viewport.screen_position(rect, *corner))
            .collect();
        let Some(center_screen) = self.viewport.screen_position(rect, plane_center) else {
            return false;
        };
        let Some(tip_screen) = self
            .viewport
            .screen_position(rect, plane_center + axis_vector(axis))
        else {
            return false;
        };
        let axis_delta = tip_screen - center_screen;
        let px_per_unit = axis_delta.length();
        if px_per_unit < 1e-3 {
            return false;
        }
        let screen_dir = axis_delta / px_per_unit;
        let axis_colours = [theme::down(), theme::up(), theme::info()];
        let colour = axis_colours[axis];
        let painter = ui.painter();
        if let Some(corners) = projected
            && corners.len() == 4
        {
            painter.add(egui::Shape::convex_polygon(
                corners.clone(),
                theme::alpha(colour, 26),
                Stroke::new(1.2, theme::alpha(colour, 190)),
            ));
        }
        // Normal arrow from the plane centre along the cut axis.
        let arrow_len = (size.length() * 0.28).clamp(0.35, 2.0);
        if let Some(arrow_tip) = self
            .viewport
            .screen_position(rect, plane_center + axis_vector(axis) * arrow_len)
        {
            painter.line_segment([center_screen, arrow_tip], Stroke::new(2.0, colour));
            let direction = (arrow_tip - center_screen).normalized();
            let normal = Vec2::new(-direction.y, direction.x);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    arrow_tip,
                    arrow_tip - direction * 9.0 + normal * 4.0,
                    arrow_tip - direction * 9.0 - normal * 4.0,
                ],
                colour,
                Stroke::NONE,
            ));
        }
        // Centre handle: a diamond that reads as a draggable plane grip.
        let handle = 7.5;
        painter.add(egui::Shape::convex_polygon(
            vec![
                center_screen + Vec2::new(0.0, -handle),
                center_screen + Vec2::new(handle, 0.0),
                center_screen + Vec2::new(0.0, handle),
                center_screen + Vec2::new(-handle, 0.0),
            ],
            theme::accent(),
            Stroke::new(1.2, theme::on_accent()),
        ));
        let label = format!(
            "{} {} = {:.2}",
            kind.label(),
            ["X", "Y", "Z"][axis],
            position
        );
        let galley = painter.layout_no_wrap(label, theme::micro(), theme::text_primary());
        let label_rect = egui::Rect::from_center_size(
            center_screen + Vec2::new(0.0, -handle - 12.0),
            galley.size() + Vec2::new(10.0, 4.0),
        );
        painter.rect_filled(
            label_rect,
            CornerRadius::same(theme::SHAPE_S),
            theme::alpha(theme::bg_overlay(), 230),
        );
        painter.rect_stroke(
            label_rect,
            CornerRadius::same(theme::SHAPE_S),
            Stroke::new(1.0, theme::border_subtle()),
            egui::StrokeKind::Inside,
        );
        painter.galley(
            egui::pos2(
                label_rect.center().x - galley.size().x * 0.5,
                label_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            theme::text_primary(),
        );

        let drag_id = egui::Id::new("stream-poly-plane-drag");
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let pointer_in_view =
            pointer.is_some_and(|pos| rect.contains(pos) && pos.y > rect.top() + 38.0);
        let near_handle = pointer.is_some_and(|pos| {
            let to_center = pos - center_screen;
            let along = to_center.dot(screen_dir);
            let perpendicular = (to_center - screen_dir * along).length();
            to_center.length() <= 15.0 || (along >= 0.0 && along <= 82.0 && perpendicular <= 8.0)
        });
        let mut dragging = false;
        if response.drag_started_by(egui::PointerButton::Primary)
            && pointer_in_view
            && near_handle
            && let Some(pointer) = pointer
        {
            ui.data_mut(|data| {
                data.insert_temp(drag_id, (position, pointer, px_per_unit, screen_dir, axis));
            });
            self.transform_drag_started = true;
        }
        let active = ui.data(|data| data.get_temp::<(f32, egui::Pos2, f32, Vec2, usize)>(drag_id));
        if let Some((start_position, start_pointer, start_scale, start_dir, start_axis)) = active {
            if ui.input(|input| input.pointer.primary_down())
                && let Some(pointer) = pointer
            {
                dragging = true;
                let delta = (pointer - start_pointer).dot(start_dir) / start_scale.max(1e-3);
                let mut new_position = start_position + delta;
                if self.viewport.snap {
                    new_position = (new_position * 2.0).round() * 0.5;
                }
                if (new_position - position).abs() > 1e-5 {
                    axis = start_axis;
                    position = new_position;
                    if let Some(node) = self.graph.node_mut(id) {
                        if node.params.0.is_empty() {
                            node.params = nodes::defaults(kind);
                        }
                        if let Some(slot) = node.params.0.get_mut(0) {
                            *slot = Value::Float(new_position);
                        }
                    }
                    self.graph.touch(id);
                    self.mutated = true;
                    self.selection_plane_changed(id, axis, new_position);
                }
            } else {
                ui.data_mut(|data| data.remove::<(f32, egui::Pos2, f32, Vec2, usize)>(drag_id));
                self.transform_drag_stopped = true;
            }
        }
        dragging
    }

    /// Keep the node's selection/handle label in sync when the plane drag ends.
    fn selection_plane_changed(&mut self, _id: NodeId, _axis: usize, _position: f32) {}

    fn drag_transform(&mut self, delta: Vec2, constraint: Option<(usize, Vec2, f32)>) {
        let Some(target) = *self.selected else {
            return;
        };
        if self.graph.node(target).map(|node| node.kind) != Some(NodeKind::Transform) {
            return;
        }
        let mode = *self.active_tool;
        let snap = self.viewport.snap;
        let distance = self.viewport.camera.distance;
        let Some(node) = self.graph.node_mut(target) else {
            return;
        };
        match mode {
            ViewportTool::Move => {
                if let Some(Value::Vec3(value)) = node.params.0.get_mut(0) {
                    if let Some((axis, direction, world_per_pixel)) = constraint {
                        let amount = delta.dot(direction) * world_per_pixel;
                        let slot = match axis {
                            0 => &mut value.x,
                            1 => &mut value.y,
                            _ => &mut value.z,
                        };
                        *slot += amount;
                        if snap {
                            *slot = (*slot * 2.0).round() * 0.5;
                        }
                    } else {
                        let step = (distance * 0.0025).clamp(0.002, 0.18);
                        value.x += delta.x * step;
                        value.z += delta.y * step;
                        if snap {
                            value.x = (value.x * 2.0).round() * 0.5;
                            value.z = (value.z * 2.0).round() * 0.5;
                        }
                    }
                }
            }
            ViewportTool::Rotate => {
                if let Some(Value::Vec3(value)) = node.params.0.get_mut(1) {
                    if let Some((axis, direction, _)) = constraint {
                        let amount = delta.dot(direction) * 0.35;
                        let slot = match axis {
                            0 => &mut value.x,
                            1 => &mut value.y,
                            _ => &mut value.z,
                        };
                        *slot += amount;
                        if snap {
                            *slot = (*slot / 5.0).round() * 5.0;
                        }
                    } else {
                        value.y += delta.x * 0.35;
                        if snap {
                            value.y = (value.y / 5.0).round() * 5.0;
                        }
                    }
                }
            }
            ViewportTool::Scale => {
                if let Some((axis, direction, _)) = constraint {
                    if let Some(Value::Vec3(value)) = node.params.0.get_mut(2) {
                        let factor = (1.0 + delta.dot(direction) * 0.006).clamp(0.9, 1.1);
                        let slot = match axis {
                            0 => &mut value.x,
                            1 => &mut value.y,
                            _ => &mut value.z,
                        };
                        *slot = (*slot * factor).clamp(0.01, 10.0);
                        if snap {
                            *slot = (*slot * 10.0).round() * 0.1;
                        }
                    }
                } else if let Some(Value::Float(value)) = node.params.0.get_mut(3) {
                    *value *= (1.0 + delta.x * 0.006).clamp(0.9, 1.1);
                    *value = value.clamp(0.01, 10.0);
                    if snap {
                        *value = (*value * 10.0).round() * 0.1;
                    }
                }
            }
            _ => return,
        }
        self.graph.touch(target);
        self.mutated = true;
    }

    fn free_camera(&mut self) {
        self.graph.active_camera = None;
    }

    fn free_view(&mut self, view: View) {
        self.free_camera();
        self.viewport.camera.set_view(view);
    }

    fn free_home(&mut self) {
        self.free_camera();
        // Houdini's Home Grid resets the view; A frames all geometry.
        self.viewport.camera.home(None);
    }

    fn free_frame(&mut self) {
        self.free_camera();
        if let Some(geometry) = &self.geometry {
            self.viewport.camera.frame(geometry);
        }
    }

    fn free_frame_selected(&mut self) {
        self.free_camera();
        let target = (*self.selected).or(self.graph.display);
        if let Some(id) = target {
            if let Some(geometry) = self.graph.evaluate_node(id) {
                self.viewport.camera.frame(&geometry);
            }
        }
    }

    fn scene_toolbar(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(8.0, 3.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                disabled_icon(ui, Icon::ChevronLeft, "Previous context");
                disabled_icon(ui, Icon::ChevronRight, "Next context");
                ui.add_space(2.0);
                path_pill(ui, self.graph, self.selected, 136.0, "obj");
                ui.add_space(3.0);
                if icons::icon_button(ui, Icon::Frame, false, "Frame all (A)").clicked() {
                    self.free_frame();
                }
                if icons::icon_button(ui, Icon::Home, false, "Home view (H)").clicked() {
                    self.free_home();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icons::icon_button(ui, Icon::Globe, false, "Perspective view").clicked() {
                        self.free_view(View::Perspective);
                    }
                    if icons::icon_button(ui, Icon::Shaded, !self.viewport.wireframe, "Shaded")
                        .clicked()
                    {
                        self.viewport.wireframe = false;
                    }
                    if icons::icon_button(
                        ui,
                        Icon::Wireframe,
                        self.viewport.wireframe,
                        "Wireframe overlay",
                    )
                    .clicked()
                    {
                        self.viewport.wireframe = !self.viewport.wireframe;
                    }
                    if icons::icon_button(ui, Icon::Grid, self.viewport.grid, "Ground grid (G)")
                        .clicked()
                    {
                        self.viewport.grid = !self.viewport.grid;
                    }
                    if icons::icon_button(
                        ui,
                        Icon::Group,
                        self.viewport.show_groups,
                        "Group visualisation",
                    )
                    .clicked()
                    {
                        self.viewport.show_groups = !self.viewport.show_groups;
                    }
                });
            },
        );
    }

    /// The Curve tool edits a Path SOP's control points on the construction
    /// plane: click to append, drag to move, Shift-click to remove.
    fn curve_edit(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        response: &egui::Response,
        shift: bool,
    ) {
        let Some(id) = *self.selected else {
            return;
        };
        // A Spline Network (or the Spline Patches node over it) is edited the
        // same way: empty click places a lone point, drag moves a point,
        // Shift-click removes one. The Curve tool and the Pen tool share the
        // network; the Pen tool draws curves through the points.
        if self.spline_target().is_some() {
            self.spline_point_edit(ui, rect, response, shift);
            return;
        }
        let Some(list) = self
            .graph
            .node(id)
            .filter(|node| node.kind == NodeKind::Path)
            .map(|node| node.params.string(0).to_string())
        else {
            return;
        };
        let mut points = crate::geometry::control_points(&list);
        let pointer = ui.input(|input| input.pointer.interact_pos());

        fn nearest(
            viewport: &crate::viewport::Viewport,
            rect: egui::Rect,
            points: &[glam::Vec3],
            pos: egui::Pos2,
        ) -> Option<usize> {
            points
                .iter()
                .enumerate()
                .filter_map(|(index, point)| {
                    let screen = viewport.screen_position(rect, *point)?;
                    Some((index, screen.distance(pos)))
                })
                .filter(|(_, distance)| *distance <= 14.0)
                .min_by(|left, right| left.1.total_cmp(&right.1))
                .map(|(index, _)| index)
        }

        if response.drag_started_by(egui::PointerButton::Primary) {
            *self.curve_drag = pointer
                .and_then(|pos| nearest(&self.viewport, rect, &points, pos))
                .map(|index| (id, index));
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some((drag_id, index)) = *self.curve_drag
            && drag_id == id
            && index < points.len()
            && let Some(pos) = pointer
            && let Some(world) = self.viewport.plane_position(rect, pos, points[index].y)
        {
            points[index] = world;
            self.write_control_points(id, &points);
        }
        if response.drag_stopped() {
            *self.curve_drag = None;
        }

        if response.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = pointer
        {
            match nearest(&self.viewport, rect, &points, pos) {
                Some(index) if shift => {
                    points.remove(index);
                    self.write_control_points(id, &points);
                }
                Some(_) => {}
                None => {
                    if let Some(world) = self.viewport.plane_position(rect, pos, 0.0) {
                        points.push(world);
                        self.write_control_points(id, &points);
                    }
                }
            }
        }
    }

    fn write_control_points(&mut self, id: NodeId, points: &[glam::Vec3]) {
        let text = points
            .iter()
            .map(|point| format!("{:.3}, {:.3}, {:.3}", point.x, point.y, point.z))
            .collect::<Vec<_>>()
            .join("; ");
        if let Some(node) = self.graph.node_mut(id) {
            node.params.0[0] = Value::Text(text);
        }
        self.graph.touch(id);
        *self.selected = Some(id);
        self.set_feedback(format!("{} control points", points.len()));
    }

    /// PolyDraw tool: click to add points on the construction plane, drag to
    /// move a point, Shift-click to remove one. With no PolyDraw node selected
    /// the first click creates one and shows it.
    fn poly_draw_edit(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        response: &egui::Response,
        shift: bool,
    ) {
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let selected_draw = self
            .selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::PolyDraw);
        if !selected_draw {
            if !response.clicked_by(egui::PointerButton::Primary) {
                return;
            }
            let id = self.graph.add_node(NodeKind::PolyDraw, [40.0, 40.0]);
            self.graph.set_display(Some(id));
            *self.selected = Some(id);
        }
        let Some(id) = *self.selected else {
            return;
        };
        let Some(node) = self
            .graph
            .node(id)
            .filter(|node| node.kind == NodeKind::PolyDraw)
        else {
            return;
        };
        let plane = node.params.ev(0);
        let height = node.params.f(1);
        let text = node.params.string(2).to_string();
        let mut points = crate::sop_polyedit::draw_points(plane, height, &text);

        let nearest = |viewport: &crate::viewport::Viewport,
                       points: &[glam::Vec3],
                       pos: egui::Pos2|
         -> Option<usize> {
            points
                .iter()
                .enumerate()
                .filter_map(|(index, point)| {
                    let screen = viewport.screen_position(rect, *point)?;
                    Some((index, screen.distance(pos)))
                })
                .filter(|(_, distance)| *distance <= 14.0)
                .min_by(|left, right| left.1.total_cmp(&right.1))
                .map(|(index, _)| index)
        };

        if response.drag_started_by(egui::PointerButton::Primary) {
            *self.curve_drag = pointer
                .and_then(|pos| nearest(&self.viewport, &points, pos))
                .map(|index| (id, index));
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some((drag_id, index)) = *self.curve_drag
            && drag_id == id
            && index < points.len()
            && let Some(pos) = pointer
            && let Some(world) = self
                .viewport
                .construction_position(rect, pos, plane, height)
        {
            points[index] = world;
            self.write_poly_draw_points(id, plane, height, &points);
        }
        if response.drag_stopped() {
            *self.curve_drag = None;
        }

        if response.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = pointer
        {
            match nearest(&self.viewport, &points, pos) {
                Some(index) if shift => {
                    points.remove(index);
                    self.write_poly_draw_points(id, plane, height, &points);
                }
                Some(_) => {}
                None => {
                    if let Some(world) = self
                        .viewport
                        .construction_position(rect, pos, plane, height)
                    {
                        points.push(world);
                        self.write_poly_draw_points(id, plane, height, &points);
                    }
                }
            }
        }
    }

    fn write_poly_draw_points(
        &mut self,
        id: NodeId,
        plane: usize,
        height: f32,
        points: &[glam::Vec3],
    ) {
        let text = crate::sop_polyedit::draw_text(plane, height, points);
        if let Some(node) = self.graph.node_mut(id) {
            node.params.0[2] = Value::Text(text);
        }
        self.graph.touch(id);
        *self.selected = Some(id);
        self.set_feedback(format!("{} polygon points", points.len()));
    }

    /// The Spline Network node the Curve and Pen tools edit: the selected
    /// network, or the network wired into a selected Spline Patches node so
    /// patches update live while its curves are edited.
    fn spline_target(&mut self) -> Option<NodeId> {
        let selected = (*self.selected)?;
        let kind = self.graph.node(selected)?.kind;
        match kind {
            NodeKind::SplineNetwork => Some(selected),
            NodeKind::SplinePatches => {
                let upstream = self.graph.input(selected, 0)?;
                self.graph
                    .node(upstream)
                    .filter(|node| node.kind == NodeKind::SplineNetwork)
                    .map(|_| upstream)
            }
            _ => None,
        }
    }

    fn read_spline_network(&self, id: NodeId) -> Option<(Vec<glam::Vec3>, Vec<Vec<u32>>)> {
        let node = self
            .graph
            .node(id)
            .filter(|node| node.kind == NodeKind::SplineNetwork)?;
        Some((
            crate::sop_spline::parse_points(node.params.string(0)),
            crate::sop_spline::parse_curves(node.params.string(1)),
        ))
    }

    fn write_spline_network(
        &mut self,
        id: NodeId,
        points: &[glam::Vec3],
        curves: &[Vec<u32>],
        message: String,
    ) {
        if let Some(node) = self.graph.node_mut(id) {
            node.params.0[0] = Value::Text(crate::sop_spline::format_points(points));
            node.params.0[1] = Value::Text(crate::sop_spline::format_curves(curves));
        }
        self.graph.touch(id);
        *self.selected = Some(id);
        self.set_feedback(message);
        self.mutated = true;
    }

    /// Curve tool on a Spline Network: click empty space to place a lone
    /// point, drag a point to move it, Shift-click a point to remove it and
    /// every curve that used it.
    fn spline_point_edit(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        response: &egui::Response,
        shift: bool,
    ) {
        let Some(id) = self.spline_target() else {
            return;
        };
        let Some((mut points, mut curves)) = self.read_spline_network(id) else {
            return;
        };
        let pointer = ui.input(|input| input.pointer.interact_pos());

        if response.drag_started_by(egui::PointerButton::Primary) {
            *self.curve_drag = pointer
                .and_then(|pos| nearest_screen_point(&self.viewport, rect, &points, pos))
                .map(|index| (id, index));
            if self.curve_drag.is_some() {
                self.transform_drag_started = true;
            }
        }
        if response.dragged_by(egui::PointerButton::Primary)
            && let Some((drag_id, index)) = *self.curve_drag
            && drag_id == id
            && index < points.len()
            && let Some(pos) = pointer
            && let Some(world) = self.viewport.plane_position(rect, pos, 0.0)
        {
            points[index] = world;
            self.write_spline_network(
                id,
                &points,
                &curves,
                format!("{} control points", points.len()),
            );
        }
        if response.drag_stopped() {
            if self.curve_drag.take().is_some() {
                self.transform_drag_stopped = true;
            }
        }

        if response.clicked_by(egui::PointerButton::Primary)
            && let Some(pos) = pointer
        {
            match nearest_screen_point(&self.viewport, rect, &points, pos) {
                Some(index) if shift && index < points.len() => {
                    points.remove(index);
                    let mut kept = Vec::new();
                    for curve in &curves {
                        let closed = curve.len() >= 4 && curve.first() == curve.last();
                        let mut controls: Vec<u32> = if closed {
                            curve[..curve.len() - 1].to_vec()
                        } else {
                            curve.clone()
                        };
                        controls.retain(|&control| control as usize != index);
                        for control in &mut controls {
                            if *control as usize > index {
                                *control -= 1;
                            }
                        }
                        if controls.len() >= 2 {
                            if closed && controls.len() >= 3 {
                                let first = controls[0];
                                controls.push(first);
                            }
                            kept.push(controls);
                        }
                    }
                    curves = kept;
                    if self
                        .spline_pen
                        .as_ref()
                        .is_some_and(|(pen_id, _)| *pen_id == id)
                    {
                        *self.spline_pen = None;
                    }
                    self.write_spline_network(
                        id,
                        &points,
                        &curves,
                        format!(
                            "Removed point · {} points, {} curves",
                            points.len(),
                            curves.len()
                        ),
                    );
                }
                Some(_) => {}
                None => {
                    if let Some(world) = self.viewport.plane_position(rect, pos, 0.0) {
                        points.push(world);
                        self.write_spline_network(
                            id,
                            &points,
                            &curves,
                            format!(
                                "Placed point · {} points (Pen tool draws curves through them)",
                                points.len()
                            ),
                        );
                    }
                }
            }
        }
    }

    /// Spline Pen tool: click placed points (or empty ground to place one) to
    /// draw a smooth curve through them. Click the first point of the curve
    /// again or press Enter to finish it; Esc cancels the curve in progress.
    /// With no Spline Network selected the first click creates one.
    /// The node the sculpt tool edits: the selected Heightfield, or the
    /// display node when it is a Heightfield.
    fn sculpt_target(&self) -> Option<NodeId> {
        if let Some(id) = *self.selected
            && self
                .graph
                .node(id)
                .is_some_and(|node| node.kind == NodeKind::Heightfield)
        {
            return Some(id);
        }
        self.graph.display.filter(|&id| {
            self.graph
                .node(id)
                .is_some_and(|node| node.kind == NodeKind::Heightfield)
        })
    }

    /// Scene View sculpt tool: load the selected Heightfield node's layer
    /// stack, apply brush dabs while the pointer presses or drags over the
    /// terrain plane, write the layer blob back to the node, draw the brush
    /// cursor and show the sculpt layers window.
    fn sculpt_edit(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        viewport_rect: egui::Rect,
        response: &egui::Response,
        pointer_in_view: bool,
    ) {
        let Some(id) = self.sculpt_target() else {
            return;
        };
        let frame = self.frame();
        let Some(node) = self.graph.node(id) else {
            return;
        };
        let values = node.resolved(frame);
        let blob = values.string(crate::sculpt::P_SCULPT).to_string();
        // Reload when the session is missing, moved to another node, or the
        // node blob changed underneath it (undo, redo, parameter edits).
        let reload = match self.sculpt_session.as_ref() {
            Some(session) => session.node != id || session.last_blob != blob,
            None => true,
        };
        if reload {
            let doc = SculptDoc::from_values(&values);
            *self.sculpt_session = Some(crate::app::SculptSession {
                node: id,
                doc,
                last_blob: blob,
                cursor: None,
                last_dab: None,
            });
        }
        // Sync the brush settings from the node parameters.
        if let Some(session) = self.sculpt_session.as_mut() {
            let brush = &mut session.doc.brush;
            brush.kind = BrushKind::from_index(values.ev(crate::sculpt::P_BRUSH));
            brush.radius = values.f(crate::sculpt::P_RADIUS).clamp(0.01, 1_000.0);
            brush.strength = values.f(crate::sculpt::P_STRENGTH).clamp(0.0, 1.0);
            brush.falloff = values.f(crate::sculpt::P_FALLOFF).clamp(0.0, 1.0);
            brush.symmetry = values
                .ev(crate::sculpt::P_SYMMETRY)
                .min(crate::sculpt::SYMMETRY_NAMES.len() - 1);
            brush.terrace_steps = values.iv(crate::sculpt::P_TERRACE_STEPS).clamp(1, 64) as u32;
            brush.seed = values.iv(5).max(0) as u32 + 1;
        }

        let dragging = response.dragged_by(egui::PointerButton::Primary);
        let clicked = response.clicked_by(egui::PointerButton::Primary);
        if response.drag_started_by(egui::PointerButton::Primary) || clicked {
            self.sculpt_stroke_started = true;
            if clicked {
                self.sculpt_stroke_stopped = true;
            }
            if let Some(session) = self.sculpt_session.as_mut() {
                session.doc.begin_stroke();
                session.last_dab = None;
            }
        }
        let mut changed = false;
        let pointer = ui.input(|input| input.pointer.interact_pos());
        if let Some(pos) = pointer.filter(|_| pointer_in_view || dragging)
            && let Some(world) = self.viewport.plane_position(rect, pos, 0.0)
            && let Some(session) = self.sculpt_session.as_mut()
        {
            session.cursor = Some((world.x, world.z));
            let spacing = session.doc.size / session.doc.resolution as f32;
            let step = (session.doc.brush.radius * 0.3).max(spacing * 0.75);
            let far_enough = session.last_dab.is_none_or(|(lx, lz)| {
                ((lx - world.x).powi(2) + (lz - world.z).powi(2)).sqrt() >= step
            });
            if (dragging || clicked) && far_enough {
                session.doc.dab(world.x, world.z);
                session.last_dab = Some((world.x, world.z));
                changed = true;
            }
        }
        if response.drag_stopped()
            && let Some(session) = self.sculpt_session.as_mut()
        {
            session.doc.end_stroke();
            self.sculpt_stroke_stopped = true;
        }
        if changed {
            // Write the layer stack back into the node and cook it.
            let text = self
                .sculpt_session
                .as_ref()
                .map(|session| session.doc.encode())
                .unwrap_or_default();
            if let Some(session) = self.sculpt_session.as_mut() {
                session.last_blob = text.clone();
            }
            if let Some(node) = self.graph.node_mut(id) {
                node.params.0[crate::sculpt::P_SCULPT] = Value::Text(text);
            }
            self.graph.touch(id);
            *self.selected = Some(id);
            self.mutated = true;
            if let Some(session) = self.sculpt_session.as_ref() {
                self.set_feedback(format!("Sculpt | {} brush", session.doc.brush.kind.label()));
            }
        }
        self.sculpt_paint_cursor(ui, viewport_rect);
        self.sculpt_layers_hud(ui, viewport_rect);
        self.sculpt_layers_window(ui.ctx(), viewport_rect);
    }

    /// A small read-only stack in the Scene View: the layer order from top to
    /// bottom, the active layer, hidden layers and the mask coverage, so the
    /// layer stack and its mask are visible while sculpting.
    fn sculpt_layers_hud(&self, ui: &egui::Ui, rect: egui::Rect) {
        let Some(session) = self.sculpt_session.as_ref() else {
            return;
        };
        let doc = &session.doc;
        let painter = ui.painter_at(rect);
        let line_height = 14.0;
        let width = 208.0;
        let rows = doc.layers.len() + 2;
        let height = rows as f32 * line_height + 14.0;
        let origin = egui::pos2(
            (rect.right() - width - 12.0).max(rect.left() + 8.0),
            (rect.bottom() - height - 12.0).max(rect.top() + 8.0),
        );
        let panel = egui::Rect::from_min_size(origin, egui::vec2(width, height));
        painter.rect_filled(
            panel,
            CornerRadius::same(theme::SHAPE_S),
            theme::alpha(theme::bg_overlay(), 220),
        );
        painter.rect_stroke(
            panel,
            CornerRadius::same(theme::SHAPE_S),
            Stroke::new(1.0, theme::border_subtle()),
            egui::StrokeKind::Inside,
        );
        let mut y = origin.y + 7.0;
        let heading = format!(
            "Layers (top to bottom)  {}x{}",
            doc.samples(),
            doc.samples()
        );
        painter.text(
            egui::pos2(origin.x + 8.0, y),
            egui::Align2::LEFT_TOP,
            heading,
            egui::FontId::proportional(10.5),
            theme::text_secondary(),
        );
        y += line_height;
        for index in (0..doc.layers.len()).rev() {
            let layer = &doc.layers[index];
            let active = index == doc.active;
            let mut label = if layer.mask {
                format!("[mask] {}", layer.name)
            } else {
                format!("{}  {}", layer.name, layer.blend.label())
            };
            if layer.mask {
                let coverage: f32 = layer.heights.iter().cloned().fold(0.0, f32::max);
                label.push_str(&format!("  {:.0}%", coverage * 100.0));
            } else if index > 0 {
                label.push_str(&format!("  {:.2}", layer.opacity));
            }
            if layer.visible {
                label.push_str("  on");
            } else {
                label.push_str("  off");
            }
            if active {
                label.push_str("  *");
            }
            let color = if !layer.visible {
                theme::text_disabled()
            } else if active {
                theme::warning()
            } else if layer.mask {
                theme::accent_text()
            } else {
                theme::text_primary()
            };
            painter.text(
                egui::pos2(origin.x + 8.0, y),
                egui::Align2::LEFT_TOP,
                label,
                egui::FontId::monospace(10.5),
                color,
            );
            y += line_height;
        }
        let masked = doc.mask_index().is_some();
        let note = if masked {
            "Mask: violet tint on the surface"
        } else {
            "Mask: none painted"
        };
        painter.text(
            egui::pos2(origin.x + 8.0, y),
            egui::Align2::LEFT_TOP,
            note,
            egui::FontId::proportional(10.0),
            theme::text_secondary(),
        );
    }

    /// Brush cursor feedback: rings on the terrain under the pointer (or at
    /// the stored cursor) show the brush radius, the falloff edge and every
    /// mirrored copy, with a drop line to the ground plane.
    fn sculpt_paint_cursor(&self, ui: &egui::Ui, rect: egui::Rect) {
        let Some(session) = self.sculpt_session.as_ref() else {
            return;
        };
        let Some(&(cx, cz)) = session.cursor.as_ref() else {
            return;
        };
        let doc = &session.doc;
        let brush = &doc.brush;
        let accent = ui.visuals().selection.stroke.color;
        let painter = ui.painter_at(rect);
        let mut points = vec![(cx, cz)];
        if brush.symmetry & 1 != 0 {
            points.push((-cx, cz));
        }
        if brush.symmetry & 2 != 0 {
            points.push((cx, -cz));
        }
        if brush.symmetry & 3 == 3 {
            points.push((-cx, -cz));
        }
        let half = doc.size * 0.5;
        if cx.abs() > half + brush.radius || cz.abs() > half + brush.radius {
            return;
        }
        for &(px, pz) in &points {
            let h = doc.height_at(px, pz);
            let height = (h + 0.03).max(0.03);
            let Some(centre) = self
                .viewport
                .screen_position(rect, glam::Vec3::new(px, height, pz))
            else {
                continue;
            };
            let Some(edge) = self
                .viewport
                .screen_position(rect, glam::Vec3::new(px + brush.radius, height, pz))
            else {
                continue;
            };
            let radius = (edge - centre).length().clamp(5.0, rect.width());
            painter.circle_stroke(centre, radius, Stroke::new(1.8, accent));
            let inner = radius * (1.0 - brush.falloff * 0.55).max(0.35);
            painter.circle_stroke(centre, inner, Stroke::new(1.0, accent.gamma_multiply(0.55)));
            painter.circle_filled(centre, 2.4, accent);
            // Drop line from the cursor down to the ground plane.
            if let Some(ground) = self
                .viewport
                .screen_position(rect, glam::Vec3::new(px, 0.0, pz))
            {
                let mut line = egui::epaint::PathShape::line(
                    vec![centre, ground],
                    Stroke::new(1.0, accent.gamma_multiply(0.5)),
                );
                line.closed = false;
                painter.add(line);
            }
        }
    }

    /// The sculpt layers window: the layer stack with the active layer, each
    /// layer's opacity, the blend mode of height layers, the mask layer and
    /// the stroke undo and redo.
    fn sculpt_layers_window(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        let Some(id) = self.sculpt_target() else {
            return;
        };
        let Some(session) = self.sculpt_session.as_ref() else {
            return;
        };
        let mut doc = session.doc.clone();
        let mut changed = false;
        let mut select: Option<usize> = None;
        egui::Window::new("Sculpt Layers")
            .id(egui::Id::new("stream-sculpt-layers"))
            .fixed_pos(egui::pos2(
                (viewport.right() - 322.0).max(viewport.left() + 8.0),
                viewport.top() + 44.0,
            ))
            .default_width(300.0)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(RichText::new("Sculpt layers").strong());
                ui.horizontal(|ui| {
                    if ui.small_button("+ Layer").clicked() {
                        let name = format!("Layer {}", doc.layers.len());
                        doc.add_layer(&name, BlendMode::Add, 0.8);
                        changed = true;
                    }
                    if ui.small_button("+ Mask").clicked() {
                        let index = doc.ensure_mask();
                        doc.active = index;
                        changed = true;
                    }
                    if ui.small_button("Undo").clicked() && doc.undo() {
                        changed = true;
                    }
                    if ui.small_button("Redo").clicked() && doc.redo() {
                        changed = true;
                    }
                });
                ui.separator();
                let active = doc.active;
                // Top of the stack first, so the layer order reads top to
                // bottom. Base stays at the bottom; every other layer can be
                // moved up or down, hidden or shown.
                for index in (0..doc.layers.len()).rev() {
                    let is_active = index == active;
                    let mask = doc.layers[index].mask;
                    let name = doc.layers[index].name.clone();
                    let visible = doc.layers[index].visible;
                    ui.horizontal(|ui| {
                        if index > 0 {
                            let toggle = if visible { "on" } else { "off" };
                            if ui
                                .small_button(toggle)
                                .on_hover_text("Show or hide this layer")
                                .clicked()
                            {
                                doc.layers[index].visible = !visible;
                                changed = true;
                            }
                        }
                        let label = if mask {
                            format!("[mask] {name}")
                        } else {
                            name.clone()
                        };
                        if ui.selectable_label(is_active, label).clicked() {
                            select = Some(index);
                        }
                        if index > 0 {
                            let opacity = doc.layers[index].opacity;
                            if ui.small_button("-").clicked() {
                                doc.layers[index].opacity = (opacity - 0.1).clamp(0.0, 1.0);
                                changed = true;
                            }
                            ui.label(format!("{:.2}", doc.layers[index].opacity));
                            if ui.small_button("+").clicked() {
                                doc.layers[index].opacity = (opacity + 0.1).clamp(0.0, 1.0);
                                changed = true;
                            }
                            if !mask {
                                let blend = doc.layers[index].blend;
                                if ui
                                    .small_button(blend.label())
                                    .on_hover_text(
                                        "Blend mode: click to cycle Add, Multiply, Max, Mix",
                                    )
                                    .clicked()
                                {
                                    doc.layers[index].blend = BlendMode::from_index(
                                        (blend as usize + 1) % crate::sculpt::BLEND_NAMES.len(),
                                    );
                                    changed = true;
                                }
                            }
                        }
                        if index > 0
                            && ui
                                .small_button("up")
                                .on_hover_text("Move this layer up the stack")
                                .clicked()
                            && doc.move_layer(index, 1)
                        {
                            changed = true;
                        }
                        if index > 1
                            && ui
                                .small_button("dn")
                                .on_hover_text("Move this layer down the stack")
                                .clicked()
                            && doc.move_layer(index, -1)
                        {
                            changed = true;
                        }
                    });
                }
                if let Some(index) = select {
                    doc.active = index;
                    changed = true;
                }
                ui.separator();
                ui.label(
                    RichText::new(format!(
                        "{} brush | radius {:.2} | strength {:.2}",
                        doc.brush.kind.label(),
                        doc.brush.radius,
                        doc.brush.strength
                    ))
                    .small()
                    .weak(),
                );
            });
        if changed {
            let text = doc.encode();
            if let Some(session) = self.sculpt_session.as_mut() {
                session.last_blob = text.clone();
                session.doc = doc;
            }
            if let Some(node) = self.graph.node_mut(id) {
                node.params.0[crate::sculpt::P_SCULPT] = Value::Text(text);
            }
            self.graph.touch(id);
            self.mutated = true;
        }
    }

    fn spline_pen_edit(&mut self, ui: &mut egui::Ui, rect: egui::Rect, response: &egui::Response) {
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let Some(id) = self.spline_target().or_else(|| {
            if !response.clicked_by(egui::PointerButton::Primary) {
                return None;
            }
            let id = self.graph.add_node(NodeKind::SplineNetwork, [40.0, 40.0]);
            self.graph.set_display(Some(id));
            *self.selected = Some(id);
            Some(id)
        }) else {
            return;
        };
        let Some((mut points, mut curves)) = self.read_spline_network(id) else {
            return;
        };

        // Finish (Enter) or cancel (Esc) the curve in progress.
        if self
            .spline_pen
            .as_ref()
            .is_some_and(|(pen_id, _)| *pen_id == id)
            && let Some(key) = ui.input(|input| {
                if input.key_pressed(egui::Key::Escape) {
                    Some(egui::Key::Escape)
                } else if input.key_pressed(egui::Key::Enter) {
                    Some(egui::Key::Enter)
                } else {
                    None
                }
            })
        {
            if key == egui::Key::Enter {
                let count = self
                    .spline_pen
                    .as_ref()
                    .map(|(_, controls)| controls.len())
                    .unwrap_or(0);
                *self.spline_pen = None;
                self.set_feedback(format!("Curve finished · {count} control points"));
            } else {
                // Cancel: drop the curve in progress; its placed points stay.
                curves.pop();
                *self.spline_pen = None;
                self.write_spline_network(
                    id,
                    &points,
                    &curves,
                    format!("Curve cancelled · {} curves", curves.len()),
                );
            }
            return;
        }

        if !response.clicked_by(egui::PointerButton::Primary) {
            return;
        }
        let Some(pos) = pointer else {
            return;
        };
        // Snap to a placed point, or place a new point on the ground plane.
        let index = match nearest_screen_point(&self.viewport, rect, &points, pos) {
            Some(index) => index,
            None => {
                let Some(world) = self.viewport.plane_position(rect, pos, 0.0) else {
                    return;
                };
                points.push(world);
                points.len() - 1
            }
        };
        let index = index as u32;

        // The pen state tracks the control points of the curve in progress;
        // that curve is always the last entry of `curves`.
        let active = self
            .spline_pen
            .as_ref()
            .filter(|(pen_id, _)| *pen_id == id)
            .map(|(_, controls)| controls.clone());
        let message;
        match active {
            None => {
                curves.push(vec![index]);
                *self.spline_pen = Some((id, vec![index]));
                message = format!(
                    "Pen · click placed points to draw · {} points",
                    points.len()
                );
            }
            Some(mut controls) => {
                if controls.len() >= 2 && controls[0] == index {
                    // Back on the first point: close the loop.
                    let first = controls[0];
                    controls.push(first);
                    if let Some(curve) = curves.last_mut() {
                        *curve = controls.clone();
                    }
                    *self.spline_pen = None;
                    message = format!("Closed curve · {} control points", controls.len() - 1);
                } else if controls.last() == Some(&index) {
                    return;
                } else {
                    controls.push(index);
                    if let Some(curve) = curves.last_mut() {
                        *curve = controls.clone();
                    }
                    *self.spline_pen = Some((id, controls));
                    message = format!(
                        "Pen · {} points on this curve · click the first point or press Enter to finish",
                        curves.last().map_or(0, Vec::len)
                    );
                }
            }
        }
        self.write_spline_network(id, &points, &curves, message);
    }

    /// Cage overlay and interactive refinement for the display Subdivision
    /// node. "Smooth + Cage" draws the input cage edges over the smooth
    /// surface; `[` and `]` change the subdivision level live while the
    /// pointer is over the Scene View.
    fn subdivision_cage(&mut self, ui: &mut egui::Ui, rect: egui::Rect, hovered: bool) {
        let Some(id) = self.graph.display else {
            return;
        };
        let Some(node) = self.graph.node(id) else {
            return;
        };
        if node.kind != NodeKind::Subdivision {
            return;
        }
        let display_mode = node.params.ev(7);
        let current = node.params.iv(1).clamp(1, 6);
        let upstream = self.graph.input(id, 0);

        if hovered && display_mode != 1 {
            let delta = ui.input(|input| {
                i32::from(input.key_pressed(egui::Key::CloseBracket))
                    - i32::from(input.key_pressed(egui::Key::OpenBracket))
            });
            if delta != 0 {
                let next = (current + delta).clamp(1, 6);
                if next != current {
                    if let Some(node) = self.graph.node_mut(id) {
                        node.params.0[1] = Value::Int(next);
                    }
                    self.graph.touch(id);
                    self.set_feedback(format!("Subdivision iterations: {next}"));
                    self.mutated = true;
                }
            }
        }
        if display_mode != 2 {
            return;
        }
        let Some(upstream) = upstream else {
            return;
        };
        let Some(cage) = self.graph.evaluate_node(upstream) else {
            return;
        };
        let painter = ui.painter_at(rect);
        let stroke = Stroke::new(1.25, theme::accent());
        for (a, b) in cage.logical_edges() {
            let (Some(&from), Some(&to)) = (
                cage.positions.get(a as usize),
                cage.positions.get(b as usize),
            ) else {
                continue;
            };
            let (Some(from), Some(to)) = (
                self.viewport.screen_position(rect, from),
                self.viewport.screen_position(rect, to),
            ) else {
                continue;
            };
            painter.line_segment([from, to], stroke);
        }
    }

    fn scene_left_rail(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(0), theme::bg_surface());
        ui.painter().vline(
            rect.right(),
            rect.y_range(),
            Stroke::new(1.0, theme::border_subtle()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(3.0, 4.0)))
                .layout(Layout::top_down(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let compact = rect.height() < 540.0;
                let size = if compact { 22.0 } else { 24.0 };
                let tools = [
                    ViewportTool::Select,
                    ViewportTool::Move,
                    ViewportTool::Rotate,
                    ViewportTool::Scale,
                ];
                for tool in tools {
                    if icons::icon_button_sized(
                        ui,
                        tool.icon(),
                        size,
                        *self.active_tool == tool,
                        tool.label(),
                    )
                    .clicked()
                    {
                        *self.active_tool = tool;
                    }
                }
                rail_rule(ui);
                for tool in [
                    ViewportTool::Box,
                    ViewportTool::Sphere,
                    ViewportTool::Tube,
                    ViewportTool::Torus,
                    ViewportTool::Grid,
                    ViewportTool::Circle,
                    ViewportTool::Line,
                    ViewportTool::Curve,
                    ViewportTool::PolyDraw,
                    ViewportTool::SplinePen,
                    ViewportTool::Sculpt,
                    ViewportTool::Null,
                ] {
                    if icons::icon_button_sized(
                        ui,
                        tool.icon(),
                        size,
                        *self.active_tool == tool,
                        &format!("{} tool", tool.label()),
                    )
                    .clicked()
                    {
                        *self.active_tool = tool;
                    }
                }
                rail_rule(ui);
                if icons::icon_button_sized(
                    ui,
                    Icon::Magnet,
                    size,
                    self.viewport.snap,
                    "Snap transforms",
                )
                .clicked()
                {
                    self.viewport.snap = !self.viewport.snap;
                }
                let navigation: &[ViewportTool] = if compact {
                    &[ViewportTool::Hand]
                } else {
                    &[ViewportTool::Orbit, ViewportTool::Hand, ViewportTool::Dolly]
                };
                for &tool in navigation {
                    if icons::icon_button_sized(
                        ui,
                        tool.icon(),
                        size,
                        *self.active_tool == tool,
                        tool.label(),
                    )
                    .clicked()
                    {
                        *self.active_tool = tool;
                    }
                }
                if !compact {
                    rail_rule(ui);
                    if icons::icon_button_sized(
                        ui,
                        Icon::Grid,
                        size,
                        self.viewport.grid,
                        "Ground grid (G)",
                    )
                    .clicked()
                    {
                        self.viewport.grid = !self.viewport.grid;
                    }
                    if icons::icon_button_sized(
                        ui,
                        Icon::Wireframe,
                        size,
                        self.viewport.wireframe,
                        "Wireframe overlay (W)",
                    )
                    .clicked()
                    {
                        self.viewport.wireframe = !self.viewport.wireframe;
                    }
                    if icons::icon_button_sized(ui, Icon::Frame, size, false, "Frame all (A)")
                        .clicked()
                    {
                        self.free_frame();
                    }
                }
            },
        );
    }

    fn scene_right_rail(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(0), theme::bg_surface());
        ui.painter().vline(
            rect.left(),
            rect.y_range(),
            Stroke::new(1.0, theme::border_subtle()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(Vec2::new(3.0, 4.0)))
                .layout(Layout::top_down(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let compact = rect.height() < 540.0;
                let size = if compact { 22.0 } else { 24.0 };
                if icons::icon_button_sized(ui, Icon::Frame, size, false, "Frame geometry")
                    .clicked()
                {
                    self.free_frame();
                }
                if icons::icon_button_sized(ui, Icon::Home, size, false, "Home view").clicked() {
                    self.free_home();
                }
                if icons::icon_button_sized(
                    ui,
                    Icon::FrameSelected,
                    size,
                    false,
                    "Frame selected operator",
                )
                .clicked()
                {
                    self.free_camera();
                    if let Some(id) = *self.selected {
                        if let Some(geometry) = self.graph.evaluate_node(id) {
                            self.viewport.camera.frame(&geometry);
                        }
                    }
                }
                rail_rule(ui);
                if icons::icon_button_sized(
                    ui,
                    Icon::ViewTop,
                    size,
                    self.viewport.camera.view == View::Top,
                    "Top view",
                )
                .clicked()
                {
                    self.free_view(View::Top);
                }
                if icons::icon_button_sized(
                    ui,
                    Icon::ViewFront,
                    size,
                    self.viewport.camera.view == View::Front,
                    "Front view",
                )
                .clicked()
                {
                    self.free_view(View::Front);
                }
                if icons::icon_button_sized(
                    ui,
                    Icon::ViewRight,
                    size,
                    self.viewport.camera.view == View::Right,
                    "Right view",
                )
                .clicked()
                {
                    self.free_view(View::Right);
                }
                rail_rule(ui);
                if icons::icon_button_sized(ui, Icon::Grid, size, self.viewport.grid, "Show grid")
                    .clicked()
                {
                    self.viewport.grid = !self.viewport.grid;
                }
                if icons::icon_button_sized(
                    ui,
                    Icon::Wireframe,
                    size,
                    self.viewport.wireframe,
                    "Wireframe overlay",
                )
                .clicked()
                {
                    self.viewport.wireframe = !self.viewport.wireframe;
                }
                if icons::icon_button_sized(
                    ui,
                    Icon::Shaded,
                    size,
                    !self.viewport.wireframe,
                    "Shaded display",
                )
                .clicked()
                {
                    self.viewport.wireframe = false;
                }
                if icons::icon_button_sized(
                    ui,
                    Icon::Magnet,
                    size,
                    self.viewport.snap,
                    "Snap transforms",
                )
                .clicked()
                {
                    self.viewport.snap = !self.viewport.snap;
                }
                rail_rule(ui);
                if icons::icon_button_sized(ui, Icon::Compass, size, false, "Perspective view")
                    .clicked()
                {
                    self.free_view(View::Perspective);
                }
                if icons::icon_button_sized(ui, Icon::Globe, size, false, "Orthographic projection")
                    .clicked()
                {
                    self.free_camera();
                    self.viewport.camera.ortho = !self.viewport.camera.ortho;
                }
                if !compact {
                    ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
                        let help = icons::icon_button_sized(
                            ui,
                            Icon::Help,
                            size,
                            false,
                            "Viewport navigation help",
                        );
                        egui::Popup::menu(&help).show(|ui| {
                            ui.set_width(250.0);
                            ui.label(
                                RichText::new("Viewport navigation")
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                            for line in [
                                "Alt + LMB  tumble",
                                "Alt + MMB  track",
                                "Alt + RMB  dolly",
                                "H  home grid  ·  A  home all  ·  F  home selected",
                                "Alt + H / A / G / F / O / 1–4  Houdini chords",
                                "Shift+G  also frames the selection",
                                "W  wireframe  ·  G  grid  ·  O  ortho",
                                "S/T/R/E  tools  ·  Esc  view tool",
                                "D  display options  ·  Q  repeat tool",
                                "C  radial tool menu  ·  click to select components",
                                "1–5  objects / points / edges / primitives / vertices",
                                "F8  object <-> component  ·  Shift  add to selection",
                                "Space+1–4  perspective / top / front / right views",
                            ] {
                                ui.label(
                                    RichText::new(line)
                                        .font(theme::body_small())
                                        .color(theme::text_primary()),
                                );
                            }
                            ui.add_space(5.0);
                            ui.hyperlink_to(
                                "Houdini viewport docs",
                                "https://www.sidefx.com/docs/houdini/basics/view.html",
                            );
                        });
                    });
                }
            },
        );
    }

    fn viewport_overlay(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let top = egui::Rect::from_min_size(
            rect.left_top() + Vec2::new(8.0, 6.0),
            Vec2::new(rect.width() - 16.0, 22.0),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(top)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (view, view_response) =
                    ui.allocate_exact_size(Vec2::new(56.0, 22.0), Sense::click());
                paint_pill(ui, view, "View", false);
                egui::Popup::menu(&view_response).show(|ui| {
                    ui.set_width(224.0);
                    if theme::menu_item_shortcut(ui, "Home grid", "H") {
                        self.free_home();
                        ui.close();
                    }
                    if theme::menu_item_shortcut(ui, "Home all", "A") {
                        self.free_frame();
                        ui.close();
                    }
                    if theme::menu_item_shortcut(ui, "Home selected", "F") {
                        self.free_frame_selected();
                        ui.close();
                    }
                    theme::divider(ui);
                    if theme::menu_item_shortcut(
                        ui,
                        if self.viewport.grid {
                            "Hide grid"
                        } else {
                            "Show grid"
                        },
                        "G",
                    ) {
                        self.viewport.grid = !self.viewport.grid;
                        ui.close();
                    }
                    if theme::menu_item_shortcut(
                        ui,
                        if self.viewport.wireframe {
                            "Shaded only"
                        } else {
                            "Shaded + wireframe"
                        },
                        "W",
                    ) {
                        self.viewport.wireframe = !self.viewport.wireframe;
                        ui.close();
                    }
                    theme::divider(ui);
                    if theme::menu_item_shortcut(ui, "Perspective", "1") {
                        self.free_view(View::Perspective);
                        ui.close();
                    }
                    if theme::menu_item_shortcut(ui, "Top", "2") {
                        self.free_view(View::Top);
                        ui.close();
                    }
                    if theme::menu_item_shortcut(ui, "Front", "3") {
                        self.free_view(View::Front);
                        ui.close();
                    }
                    if theme::menu_item_shortcut(ui, "Right", "4") {
                        self.free_view(View::Right);
                        ui.close();
                    }
                    theme::divider(ui);
                    if theme::menu_item_shortcut(ui, "Quad view", "Space+B") {
                        self.viewport.quad = !self.viewport.quad;
                        ui.close();
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let help = icons::icon_button_sized(
                        ui,
                        Icon::Help,
                        22.0,
                        false,
                        "Viewport navigation help",
                    );
                    egui::Popup::menu(&help).show(|ui| {
                        ui.set_width(268.0);
                        ui.label(
                            RichText::new("Viewport navigation · Houdini keys")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                        for line in [
                            "Alt + LMB  tumble",
                            "Alt + MMB  track",
                            "Alt + RMB  dolly",
                                                            "H  home grid  ·  A  home all  ·  F  home selected",
                            "Alt + H / A / G / F / O / 1–4  Houdini chords",
                            "Shift+G  also frames the selection",
                            "W  wireframe  ·  G  grid  ·  O  ortho",
                            "S/T/R/E  tools  ·  Esc  view tool",
                            "D  display options  ·  Q  repeat tool",
                            "1–5  objects / points / edges / primitives / vertices",
                            "F8  object <-> component mode",
                            "Space+1–4  perspective / top / front / right views",
                            "Space+B  quad view (persp / top / front / right)",
                        ] {
                            ui.label(
                                RichText::new(line)
                                    .font(theme::body_small())
                                    .color(theme::text_primary()),
                            );
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(
                                "Houdini's view modifier is Space or Alt. Stream keeps Space for playback, so use Alt with the same view keys.",
                            )
                            .font(theme::micro())
                            .color(theme::text_muted()),
                        );
                        ui.hyperlink_to(
                            "SideFX hotkey reference",
                            "https://www.sidefx.com/docs/houdini/start/hotkeys.html",
                        );
                    });
                    ui.add_space(4.0);
                    let cameras: Vec<(NodeId, String)> = self
                        .graph
                        .nodes()
                        .into_iter()
                        .filter_map(|id| {
                            self.graph.node(id).and_then(|node| {
                                (node.kind == NodeKind::Camera || node.kind == NodeKind::ObjCam).then(|| (id, node.title.clone()))
                            })
                        })
                        .collect();
                    let camera_label = self
                        .graph
                        .active_camera
                        .and_then(|id| self.graph.node(id))
                        .map(|node| node.title.clone())
                        .unwrap_or_else(|| "No cam".to_string());
                    let (no_cam, no_cam_response) =
                        ui.allocate_exact_size(Vec2::new(68.0, 22.0), Sense::click());
                    paint_pill(
                        ui,
                        no_cam,
                        &camera_label,
                        self.graph.active_camera.is_some(),
                    );
                    egui::Popup::menu(&no_cam_response).show(|ui| {
                        ui.set_width(210.0);
                        ui.label(
                            RichText::new("Cameras")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                        if theme::menu_item(ui, "No cam") {
                            self.graph.active_camera = None;
                            ui.close();
                        }
                        if cameras.is_empty() {
                            ui.label(
                                RichText::new("No Camera SOPs in this network")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        for (id, title) in &cameras {
                            let active = self.graph.active_camera == Some(*id);
                            let label = if active {
                                format!("✓ {title}")
                            } else {
                                format!("   {title}")
                            };
                            if theme::menu_item(ui, &label) {
                                self.graph.active_camera = Some(*id);
                                ui.close();
                            }
                        }
                        theme::divider(ui);
                        if theme::menu_item(ui, "Default perspective") {
                            self.graph.active_camera = None;
                            self.viewport.camera.set_view(View::Perspective);
                            self.viewport.camera.home(self.geometry.as_deref());
                            ui.close();
                        }
                    });
                    ui.add_space(3.0);
                    let (persp, persp_response) =
                        ui.allocate_exact_size(Vec2::new(64.0, 22.0), Sense::click());
                    let label = match self.viewport.camera.view {
                        View::Perspective => "Persp",
                        View::Top => "Top",
                        View::Front => "Front",
                        View::Right => "Right",
                    };
                    paint_pill(ui, persp, label, true);
                    egui::Popup::menu(&persp_response).show(|ui| {
                        ui.set_width(170.0);
                        if theme::menu_item(ui, "Persp") {
                            self.free_view(View::Perspective);
                            ui.close();
                        }
                        if theme::menu_item(ui, "Top") {
                            self.free_view(View::Top);
                            ui.close();
                        }
                        if theme::menu_item(ui, "Front") {
                            self.free_view(View::Front);
                            ui.close();
                        }
                        if theme::menu_item(ui, "Right") {
                            self.free_view(View::Right);
                            ui.close();
                        }
                        theme::divider(ui);
                        let mut ortho = self.viewport.camera.ortho;
                        if ui.add(Toggle::new(&mut ortho).label("Orthographic")).changed() {
                            self.free_camera();
                            self.viewport.camera.ortho = ortho;
                        }
                    });
                });
            },
        );

        self.viewport_toolbar(ui, rect);
        axis_gizmo(ui, rect);
        self.visualise_legend(ui, rect);
        if self.viewport.show_groups
            && let Some(geometry) = self.geometry.clone()
        {
            let painter = ui.painter_at(rect);
            self.viewport.paint_groups(&painter, rect, &geometry);
            self.group_legend(ui, rect, &geometry);
        }
    }

    /// Legend for the group visualisation toggle: one coloured row for every
    /// point, primitive, vertex and edge group on the displayed geometry.
    fn group_legend(&self, ui: &mut egui::Ui, rect: egui::Rect, geometry: &Geometry) {
        let entries = crate::viewport::group_legend_entries(geometry);
        if entries.is_empty() {
            return;
        }
        let shown = entries.len().min(8);
        let height = 24.0 + shown as f32 * 16.0 + if entries.len() > shown { 14.0 } else { 0.0 };
        let legend = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 12.0, rect.bottom() - 56.0 - height),
            Vec2::new(216.0, height),
        );
        let painter = ui.painter_at(rect);
        painter.rect(
            legend,
            CornerRadius::same(theme::SHAPE_S),
            theme::alpha(theme::bg_overlay(), 235),
            Stroke::new(1.0, theme::border_subtle()),
            egui::StrokeKind::Inside,
        );
        painter.text(
            legend.left_top() + Vec2::new(8.0, 5.0),
            Align2::LEFT_TOP,
            format!("Groups · {}", entries.len()),
            theme::micro(),
            theme::text_muted(),
        );
        for (row, (name, class, colour)) in entries.iter().take(shown).enumerate() {
            let y = legend.top() + 22.0 + row as f32 * 16.0;
            let swatch = egui::Rect::from_min_size(
                egui::pos2(legend.left() + 8.0, y + 3.0),
                Vec2::splat(8.0),
            );
            painter.rect_filled(swatch, CornerRadius::same(2), *colour);
            let class_name = ["Point", "Prim", "Vertex", "Edge"][(*class).min(3)];
            painter.text(
                egui::pos2(legend.left() + 22.0, y),
                Align2::LEFT_TOP,
                format!("{} · {}", name.trim(), class_name),
                theme::micro(),
                theme::text_primary(),
            );
        }
        if entries.len() > shown {
            painter.text(
                egui::pos2(legend.left() + 8.0, legend.bottom() - 15.0),
                Align2::LEFT_TOP,
                format!("+{} more", entries.len() - shown),
                theme::micro(),
                theme::text_muted(),
            );
        }
    }

    /// Legend for the Attribute Visualise SOP: the displayed geometry's
    /// `visualise_name` / `visualise_min` / `visualise_max` / palette detail
    /// attributes drive a compact colour ramp in the bottom-left corner.
    fn visualise_legend(&self, ui: &mut egui::Ui, rect: egui::Rect) {
        let Some(geometry) = self.geometry.as_deref() else {
            return;
        };
        let name = geometry
            .detail_attributes
            .strings
            .get("visualise_name")
            .and_then(|values| values.first())
            .map(String::as_str)
            .unwrap_or("");
        if name.trim().is_empty() {
            return;
        }
        let has_range = geometry
            .detail_attributes
            .floats
            .get("visualise_has_range")
            .and_then(|values| values.first())
            .copied()
            .unwrap_or(0.0)
            > 0.5;
        if !has_range {
            return;
        }
        let low = geometry
            .detail_attributes
            .floats
            .get("visualise_min")
            .and_then(|values| values.first())
            .copied()
            .unwrap_or(0.0);
        let high = geometry
            .detail_attributes
            .floats
            .get("visualise_max")
            .and_then(|values| values.first())
            .copied()
            .unwrap_or(1.0);
        let palette = geometry
            .detail_attributes
            .floats
            .get("visualise_palette")
            .and_then(|values| values.first())
            .copied()
            .unwrap_or(0.0)
            .round()
            .clamp(0.0, 3.0) as usize;
        let palette_name = ["Heat", "Viridis", "Grayscale", "Hue"][palette];
        let legend = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 12.0, rect.bottom() - 56.0),
            Vec2::new(216.0, 44.0),
        );
        let painter = ui.painter_at(rect);
        painter.rect(
            legend,
            CornerRadius::same(theme::SHAPE_S),
            theme::alpha(theme::bg_overlay(), 235),
            Stroke::new(1.0, theme::border_subtle()),
            egui::StrokeKind::Inside,
        );
        painter.text(
            legend.left_top() + Vec2::new(8.0, 5.0),
            Align2::LEFT_TOP,
            format!("{} · {}", name.trim(), palette_name),
            theme::micro(),
            theme::text_muted(),
        );
        let bar = egui::Rect::from_min_size(
            egui::pos2(legend.left() + 8.0, legend.top() + 19.0),
            Vec2::new(200.0, 9.0),
        );
        let steps = 28;
        for step in 0..steps {
            let t = step as f32 / (steps - 1) as f32;
            let color = linear_color(crate::sop_attr::ramp(palette, t));
            let left = bar.left() + bar.width() * step as f32 / steps as f32;
            let right = bar.left() + bar.width() * (step + 1) as f32 / steps as f32;
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(left, bar.top()),
                    egui::pos2(right, bar.bottom()),
                ),
                CornerRadius::same(0),
                color,
            );
        }
        painter.text(
            egui::pos2(legend.left() + 8.0, bar.bottom() + 4.0),
            Align2::LEFT_TOP,
            format!("{low:.3}"),
            theme::micro(),
            theme::text_muted(),
        );
        painter.text(
            egui::pos2(legend.right() - 8.0, bar.bottom() + 4.0),
            Align2::RIGHT_TOP,
            format!("{high:.3}"),
            theme::micro(),
            theme::text_muted(),
        );
    }

    /// Houdini's floating viewport toolbar: transform tools, snapping and the
    /// three display controls that matter in a SOP preview.
    fn viewport_toolbar(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let strip = egui::Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 42.0),
            Vec2::new(200.0, 22.0),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(strip)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                for tool in [
                    ViewportTool::Select,
                    ViewportTool::Move,
                    ViewportTool::Rotate,
                    ViewportTool::Scale,
                ] {
                    if icons::icon_button_sized(
                        ui,
                        tool.icon(),
                        22.0,
                        *self.active_tool == tool,
                        tool.label(),
                    )
                    .clicked()
                    {
                        *self.active_tool = tool;
                    }
                }
                if icons::icon_button_sized(
                    ui,
                    Icon::Magnet,
                    22.0,
                    self.viewport.snap,
                    "Snap transforms",
                )
                .clicked()
                {
                    self.viewport.snap = !self.viewport.snap;
                }
                let (rule, _) = ui.allocate_exact_size(Vec2::new(7.0, 14.0), Sense::hover());
                let line = egui::Rect::from_center_size(rule.center(), Vec2::new(1.0, 14.0));
                ui.painter()
                    .rect_filled(line, CornerRadius::same(0), theme::border_subtle());
                if icons::icon_button_sized(
                    ui,
                    Icon::Grid,
                    22.0,
                    false,
                    if self.viewport.grid {
                        "Hide ground grid (G)"
                    } else {
                        "Show ground grid (G)"
                    },
                )
                .clicked()
                {
                    self.viewport.grid = !self.viewport.grid;
                }
                if icons::icon_button_sized(ui, Icon::Shaded, 22.0, false, "Shaded display")
                    .clicked()
                {
                    self.viewport.wireframe = false;
                }
                if icons::icon_button_sized(
                    ui,
                    Icon::Wireframe,
                    22.0,
                    false,
                    if self.viewport.wireframe {
                        "Hide wireframe overlay (W)"
                    } else {
                        "Show wireframe overlay (W)"
                    },
                )
                .clicked()
                {
                    self.viewport.wireframe = !self.viewport.wireframe;
                }
                if icons::icon_button_sized(ui, Icon::Frame, 22.0, false, "Frame all (A)").clicked()
                {
                    self.free_frame();
                }
            },
        );
    }

    // ---- parameters --------------------------------------------------------

    fn parameters(&mut self, ui: &mut egui::Ui) {
        /// The docs shots keep the short settings of a network operator and
        /// let the network pane show the graph instead.
        fn docs_param_keep(kind: NodeKind) -> Option<&'static [usize]> {
            match kind {
                NodeKind::DopNetwork => Some(&[1, 2, 6, 7]),
                NodeKind::PopNetwork => Some(&[3, 8, 11, 14]),
                NodeKind::FemNetwork => Some(&[3, 5, 13, 18]),
                NodeKind::VopNetwork => Some(&[0, 1, 2]),
                NodeKind::ChopNetwork => Some(&[0, 1, 2, 3]),
                NodeKind::LopNetwork => Some(&[0]),
                NodeKind::CopNetwork => Some(&[0, 1, 2]),
                NodeKind::MatNetwork => Some(&[0]),
                NodeKind::TopNetwork => Some(&[0, 2]),
                NodeKind::Light => Some(&[0, 1, 2, 18, 19, 20, 21]),
                NodeKind::ObjLight => Some(&[1, 6, 7, 8, 15, 16, 17, 18, 21, 22, 23, 24, 25]),
                // Docs shots of the Remesh node show the shared and Quad
                // controls so the SOP Info card stays in view.
                NodeKind::Remesh => Some(&[0, 4, 5, 7, 8, 9, 10, 11]),
                NodeKind::AttributeFade => Some(&[0, 1, 2, 3, 6, 7, 9, 10, 11]),
                _ => None,
            }
        }

        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Previous operator");
            disabled_icon(ui, Icon::ChevronRight, "Next operator");
            ui.add_space(2.0);
            path_pill(ui, self.graph, self.selected, 160.0, "obj");
            ui.add_space(3.0);
            let search = icons::icon_button(ui, Icon::Search, false, "Operators");
            egui::Popup::menu(&search)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| node_finder(ui, self.graph, self.selected));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if icons::icon_button(ui, Icon::Key, false, "Key all channels").clicked() {
                    self.key_all_requested = true;
                }
                if icons::icon_button(ui, Icon::Frame, false, "Frame selected geometry").clicked() {
                    self.free_camera();
                    if let Some(id) = *self.selected {
                        if let Some(geometry) = self.graph.evaluate_node(id) {
                            self.viewport.camera.frame(&geometry);
                        }
                    }
                }
            });
        });

        let Some(id) = *self.selected else {
            empty_state(ui, "No Operator Selected", "");
            return;
        };
        let Some(node) = self.graph.node(id) else {
            *self.selected = None;
            empty_state(ui, "No Operator Selected", "");
            return;
        };

        if let Some(addon) = node.addon.clone() {
            self.addon_parameters(ui, id, addon);
            return;
        }

        let mut title = node.title.clone();
        let kind = node.kind;
        let mut params = node.params.clone();
        let mut anim = node.anim.clone();
        let mut hda = node.hda.clone();
        let mut hda_values = node.hda_values.clone();
        let mut spare = node.spare.clone();
        let mut expr = node.expr.clone();
        let mut displayed = self.graph.display == Some(id);
        let frame = self.frame();
        let path = format!("/obj/{}", title.to_lowercase().replace(' ', "_"));
        let hda_child = if kind == NodeKind::Subnet {
            self.graph.subnet(id).cloned()
        } else {
            None
        };

        let mut changed = false;
        let mut hda_changed = false;
        let mut display_change = false;
        let mut extra_changed = false;
        let mut reset = false;

        let available = (ui.clip_rect().bottom() - ui.cursor().top()).max(120.0);
        let short_pane = available < 340.0;
        if short_pane {
            // Floating scrollbars start fully transparent in egui. Force a
            // persistent rail when the pane is too short to show every row.
            ui.spacing_mut().scroll.floating = false;
        }
        egui::ScrollArea::vertical()
            .id_salt("parameters-scroll")
            .max_height(available)
            .scroll_bar_visibility(if short_pane {
                egui::scroll_area::ScrollBarVisibility::AlwaysVisible
            } else {
                egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded
            })
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(8, 8))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        changed |= ui
                            .add(TextInput::new(&mut title).hint("Operator name"))
                            .changed();
                        ui.add(
                            egui::Label::new(
                                RichText::new(&path)
                                    .font(theme::mono(theme::FONT_MONO))
                                    .color(theme::text_muted().gamma_multiply(0.72)),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&path);

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            theme::overline(ui, "Parameters");
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(Button::subtle("Reset")).clicked() {
                                    reset = true;
                                }
                                if theme::chip(ui, "Display", displayed) {
                                    displayed = !displayed;
                                    display_change = true;
                                }
                            });
                        });
                        // Spare channels are read by parameter expressions and
                        // VEX snippets, so collect them before the controls.
                        let spare_values: Vec<(String, f32)> = spare
                            .iter()
                            .map(|param| (param.name.clone(), param.value))
                            .collect();
                        let docs_keep = if crate::uishot::docs_mode() || crate::uishot::attribute_scene() {
                            docs_param_keep(kind)
                        } else {
                            None
                        };
                        ui.style_mut().override_font_id = Some(theme::mono(theme::FONT_MONO));
                        let params_changed = nodes::params_ui_expr(
                            ui,
                            kind,
                            &mut params,
                            &mut anim,
                            frame,
                            &mut expr,
                            &spare_values,
                            docs_keep,
                        );
                        // A parameter expression edits `expr`, not `params`.
                        if params_changed {
                            changed = true;
                            extra_changed = true;
                        }

                        // A failed cook for this node is shown next to its
                        // parameters, not only in the status bar.
                        if let Some(error) = crate::cook::error_for(&title) {
                            ui.add_space(2.0);
                            egui::Frame::new()
                                .fill(theme::alpha(theme::down(), 22))
                                .corner_radius(CornerRadius::same(theme::SHAPE_S))
                                .inner_margin(Margin::symmetric(7, 5))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("⚠ {error}"))
                                                .font(theme::body_small())
                                                .color(theme::down()),
                                        )
                                        .wrap(),
                                    );
                                });
                        }

                        // Lossy type conversions and skipped transfers report
                        // warnings under the parameters as a readable card.
                        let warnings = crate::cook::warnings_for(&title);
                        if !warnings.is_empty() {
                            ui.add_space(2.0);
                            egui::Frame::new()
                                .fill(theme::alpha(theme::warning(), 20))
                                .corner_radius(CornerRadius::same(theme::SHAPE_S))
                                .inner_margin(Margin::symmetric(7, 5))
                                .show(ui, |ui| {
                                    for warning in &warnings {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("⚠ {warning}"))
                                                    .font(theme::body_small())
                                                    .color(theme::warning()),
                                            )
                                            .wrap(),
                                        );
                                    }
                                });
                        }

                        // SOP info: the Remesh operator reports its before and
                        // after counts in a card under its parameters.
                        if kind == NodeKind::Remesh {
                            let info = self.graph.evaluate_node(id).and_then(|geometry| {
                                geometry
                                    .detail_attributes
                                    .strings
                                    .get("remesh_info")
                                    .and_then(|column| column.first())
                                    .cloned()
                            });
                            if let Some(info) = info {
                                ui.add_space(2.0);
                                egui::Frame::new()
                                    .fill(theme::alpha(theme::accent(), 18))
                                    .corner_radius(CornerRadius::same(theme::SHAPE_S))
                                    .inner_margin(Margin::symmetric(7, 5))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("SOP Info  ·  {info}"))
                                                    .font(theme::body_small())
                                                    .color(theme::text_primary()),
                                            )
                                            .wrap(),
                                        );
                                    });
                            }
                        }

                        if kind == NodeKind::UvBake {
                            let baked = self
                                .graph
                                .evaluate_node(id)
                                .and_then(|geometry| geometry.baked.clone());
                            bake_status_ui(ui, baked.as_deref());
                        }

                        if matches!(kind, NodeKind::Light | NodeKind::ObjLight) {
                            use crate::nodes::Value;
                            let map_index = if kind == NodeKind::Light {
                                crate::nodes::LIGHT_P_ENV_MAP
                            } else {
                                crate::nodes::OBJ_LIGHT_P_ENV_MAP
                            };
                            let map_ref = match params.0.get(map_index) {
                                Some(Value::Text(text)) => text.clone(),
                                _ => String::new(),
                            };
                            ui.horizontal(|ui| {
                                if ui.add(Button::subtle("Load map…")).clicked() {
                                    #[cfg(target_arch = "wasm32")]
                                    {
                                        crate::web::pick_env_map_file();
                                        self.feedback =
                                            Some("Choose an .hdr or .exr environment map".to_string());
                                    }
                                    #[cfg(not(target_arch = "wasm32"))]
                                    {
                                        self.open_env_map_prompt = true;
                                    }
                                }
                                if !map_ref.trim().is_empty()
                                    && ui.add(Button::subtle("Clear")).clicked()
                                {
                                    params.0[map_index] = Value::Text(String::new());
                                    changed = true;
                                }
                            });
                            if map_ref.trim().is_empty() {
                                ui.label(
                                    RichText::new("No map: Color and Intensity stay the fallback fill.")
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                );
                            } else {
                                let values = crate::nodes::Values(params.0.clone());
                                let light = if kind == NodeKind::Light {
                                    crate::nodes::light_data(&values)
                                } else {
                                    crate::nodes::obj_light_data(&values)
                                };
                                match crate::envmap::resolve(&light) {
                                    Ok(env) => {
                                        let avg = (env.average.x + env.average.y + env.average.z) / 3.0;
                                        let peak = (env.map.brightest * env.scale).max_element();
                                        ui.label(
                                            RichText::new(format!(
                                                "{}×{} · average {:.2} · peak {:.2} · sun ({:.2}, {:.2}, {:.2})",
                                                env.map.width,
                                                env.map.height,
                                                avg,
                                                peak,
                                                env.sun_direction.x,
                                                env.sun_direction.y,
                                                env.sun_direction.z,
                                            ))
                                            .font(theme::micro())
                                            .color(theme::text_muted()),
                                        );
                                    }
                                    Err(error) => {
                                        ui.label(
                                            RichText::new(error)
                                                .font(theme::body_small())
                                                .color(theme::down()),
                                        );
                                    }
                                }
                            }
                        }

                        let exported: Vec<crate::chop::ExportTarget> =
                            crate::chop::export_targets()
                                .into_iter()
                                .filter(|target| target.node.eq_ignore_ascii_case(title.trim()))
                                .collect();
                        if !exported.is_empty() {
                            theme::divider(ui);
                            ui.horizontal(|ui| {
                                theme::overline(ui, "CHOP Exports");
                                ui.label(
                                    RichText::new("driven each frame")
                                        .font(theme::label_small())
                                        .color(theme::accent()),
                                );
                            });
                            for target in &exported {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("{}", target.target_text()))
                                            .font(theme::label_small())
                                            .color(theme::text_primary()),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "exported · {} = {:.3}",
                                            target.channel,
                                            target.at_frame(frame)
                                        ))
                                        .font(theme::label_small())
                                        .color(theme::accent()),
                                    );
                                });
                            }
                        }

                        if matches!(
                            kind,
                            NodeKind::AttributeWrangle
                                | NodeKind::Cvex
                                | NodeKind::CvexFur
                                | NodeKind::VopNetwork
                                | NodeKind::CopNetwork
                                | NodeKind::DopNetwork
                                | NodeKind::PopNetwork
                        ) {
                            theme::divider(ui);
                            ui.horizontal(|ui| {
                                theme::overline(ui, "VEX engine");
                                let (label, colour) = if crate::vex::bytecode_enabled() {
                                    ("Bytecode (VCC)", theme::accent())
                                } else {
                                    ("Interpreter (default)", theme::text_muted())
                                };
                                ui.label(
                                    RichText::new(label)
                                        .font(theme::label_small())
                                        .color(colour),
                                );
                            });
                        }

                        if kind == NodeKind::VopNetwork {
                            theme::divider(ui);
                            ui.horizontal(|ui| {
                                theme::overline(ui, "VOP Node");
                                ui.label(
                                    RichText::new("selected in the VOP network editor")
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                            });
                            let mut vop_graph = vop::graph_from_values(&params);
                            if vop_properties_ui(
                                ui,
                                &mut vop_graph,
                                self.vop_selected,
                                vop::last_error_node(),
                            ) {
                                vop::store_graph(&mut params, &vop_graph);
                                changed = true;
                            }
                        }

                        theme::divider(ui);
                        ui.horizontal(|ui| {
                            theme::overline(ui, "Spare Parameters");
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(Button::subtle("+ Add")).clicked() {
                                    let number = spare.len() + 1;
                                    spare.push(crate::graph::SpareParam::new(
                                        format!("spare{number}"),
                                        0.0,
                                    ));
                                    extra_changed = true;
                                }
                            });
                        });
                        let mut remove_spare = None;
                        for (index, param) in spare.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                if ui::text_input_sized(ui, &mut param.name, "", 72.0, false)
                                    .changed()
                                {
                                    extra_changed = true;
                                }
                                if ui::number_f32(ui, &mut param.value, 3, 0.04, 58.0) {
                                    extra_changed = true;
                                }
                                if ui.add(Button::subtle("x")).clicked() {
                                    remove_spare = Some(index);
                                }
                            });
                        }
                        if let Some(index) = remove_spare {
                            spare.remove(index);
                            extra_changed = true;
                        }
                        if spare.is_empty() {
                            ui.label(
                                RichText::new("Add a named scalar that expressions can read.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }

                        theme::divider(ui);
                        theme::overline(ui, "Parameter Expressions");
                        ui.horizontal(|ui| {
                            let id = egui::Id::unique("expr-add-channel");
                            let mut chosen = ui
                                .data(|data| data.get_temp::<usize>(id))
                                .unwrap_or(0)
                                .min(nodes::def(kind).params.len().saturating_sub(1));
                            let options: Vec<&str> = nodes::def(kind)
                                .params
                                .iter()
                                .map(|param| param.label)
                                .collect();
                            ui::select(ui, "expr-add-combo", &mut chosen, &options, 120.0);
                            ui.data_mut(|data| data.insert_temp(id, chosen));
                            if ui.add(Button::subtle("+ Add")).clicked() {
                                if let Some(entry) =
                                    expr.iter_mut().find(|(index, _)| *index as usize == chosen)
                                {
                                    entry.1 = "1".to_string();
                                } else {
                                    expr.push((chosen as u32, "1".to_string()));
                                }
                                extra_changed = true;
                            }
                        });
                        let mut remove_expr = None;
                        for (index, (channel, source)) in expr.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(param_label(kind, *channel))
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                );
                                if ui::text_input_sized(ui, source, "", 96.0, false).changed() {
                                    extra_changed = true;
                                }
                                if ui.add(Button::subtle("x")).clicked() {
                                    remove_expr = Some(index);
                                }
                            });
                            if let Err(error) = crate::expr::evaluate(source, frame, &spare_values)
                            {
                                ui.label(
                                    RichText::new(error)
                                        .font(theme::micro())
                                        .color(theme::down()),
                                );
                            }
                        }
                        if let Some(index) = remove_expr {
                            expr.remove(index);
                            extra_changed = true;
                        }
                        if expr.is_empty() {
                            ui.label(
                                RichText::new(
                                    "Use $F, $T and spare names, e.g. sin($F * 0.1) * 2.",
                                )
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                            );
                        }

                        if kind == NodeKind::Subnet {
                            theme::divider(ui);
                            hda_changed |= hda_editor(
                                ui,
                                &mut hda,
                                &mut hda_values,
                                hda_child.as_ref(),
                                &mut anim,
                                frame,
                            );
                        }

                        if !anim.is_empty() {
                            theme::divider(ui);
                            theme::overline(ui, "Animation");
                            let keys: usize = anim.values().map(|curve| curve.keys.len()).sum();
                            ui.label(
                                RichText::new(format!(
                                    "{} channels · {} keys · frame {:.0}",
                                    anim.len(),
                                    keys,
                                    frame
                                ))
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                            );
                        }

                        if docs_keep.is_none() {
                            // Reusable parameter presets for this node type.
                            theme::divider(ui);
                            ui.horizontal(|ui| {
                                theme::overline(ui, "Presets");
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add(Button::subtle("Save"))
                                        .on_hover_text("Save the current parameters as a preset for this node type")
                                        .clicked()
                                    {
                                        let name_id = egui::Id::new(("preset-name", id));
                                        let mut name = ui
                                            .data(|data| data.get_temp::<String>(name_id))
                                            .unwrap_or_default();
                                        let trimmed = name.trim().to_string();
                                        let chosen = if trimmed.is_empty() {
                                            format!("{} settings", title.to_lowercase())
                                        } else {
                                            trimmed
                                        };
                                        if let Some(preset) =
                                            crate::recipes::save_preset(&self.graph, id, &chosen)
                                            && crate::recipes::store_preset(&mut self.graph, preset)
                                        {
                                            name.clear();
                                            ui.data_mut(|data| data.insert_temp(name_id, name));
                                            self.feedback =
                                                Some(format!("Saved preset `{chosen}`"));
                                            self.mutated = true;
                                        }
                                    }
                                });
                            });
                            let mut preset_clicked: Option<crate::recipes::NodePreset> = None;
                            let mut preset_removed: Option<String> = None;
                            let presets = crate::recipes::all_presets(&self.graph, kind);
                            if presets.is_empty() {
                                ui.label(
                                    RichText::new("No presets for this operator yet.")
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                );
                            }
                            for preset in presets.iter().take(10) {
                                let mine = self
                                    .graph
                                    .presets
                                    .iter()
                                    .any(|saved| saved.kind == kind && saved.name == preset.name);
                                ui.horizontal(|ui| {
                                    if ui
                                        .add(Button::subtle(preset.name.as_str()))
                                        .on_hover_text(format!(
                                            "Apply `{}` to {title}",
                                            preset.name
                                        ))
                                        .clicked()
                                    {
                                        preset_clicked = Some(preset.clone());
                                    }
                                    if mine
                                        && ui
                                            .add(Button::subtle("x"))
                                            .on_hover_text("Delete this saved preset")
                                            .clicked()
                                    {
                                        preset_removed = Some(preset.name.clone());
                                    }
                                });
                            }
                            if let Some(preset) = preset_clicked
                                && crate::recipes::apply_preset(&mut self.graph, id, &preset)
                            {
                                if let Some(fresh) = self.graph.node(id) {
                                    params = fresh.params.clone();
                                    anim = fresh.anim.clone();
                                    expr = fresh.expr.clone();
                                    spare = fresh.spare.clone();
                                }
                                self.feedback = Some(format!("Applied preset `{}`", preset.name));
                                self.mutated = true;
                            }
                            if let Some(name) = preset_removed
                                && crate::recipes::remove_preset(&mut self.graph, kind, &name)
                            {
                                self.feedback = Some(format!("Deleted preset `{name}`"));
                                self.mutated = true;
                            }

                            // Operator help and searchable parameter docs.
                            theme::divider(ui);
                            ui.horizontal(|ui| {
                                theme::overline(ui, "Operator Help");
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "v{}",
                                            crate::help::operator_version(kind)
                                        ))
                                        .font(theme::micro())
                                        .color(theme::text_muted()),
                                    );
                                });
                            });
                            if let Some(text) = crate::help::operator_help(kind) {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(text)
                                            .font(theme::body_small())
                                            .color(theme::text_muted()),
                                    )
                                    .wrap(),
                                );
                            }
                            let search_id = egui::Id::new(("param-doc-search", id));
                            let mut query = ui
                                .data(|data| data.get_temp::<String>(search_id))
                                .unwrap_or_default();
                            if ui::text_input_sized(ui, &mut query, "Search parameters", 180.0, false)
                                .changed()
                            {
                                ui.data_mut(|data| data.insert_temp(search_id, query.clone()));
                            }
                            let needle = query.trim().to_lowercase();
                            let def = nodes::def(kind);
                            let mut shown = 0usize;
                            for (index, schema) in def.params.iter().enumerate() {
                                let Some(text) = crate::help::param_help(kind, index) else {
                                    continue;
                                };
                                if !needle.is_empty()
                                    && !schema.label.to_lowercase().contains(&needle)
                                    && !text.to_lowercase().contains(&needle)
                                {
                                    continue;
                                }
                                shown += 1;
                                if shown > 12 {
                                    break;
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("{} — {text}", schema.label))
                                            .font(theme::micro())
                                            .color(theme::text_muted()),
                                    )
                                    .wrap(),
                                );
                            }
                            if shown == 0 {
                                ui.label(
                                    RichText::new(format!("No parameter matches `{query}`."))
                                        .font(theme::micro())
                                        .color(theme::text_muted()),
                                );
                            }
                        }
                    });
            });

        if reset {
            params = nodes::defaults(kind);
            anim.clear();
            changed = true;
        }
        if changed {
            if let Some(node) = self.graph.node_mut(id) {
                node.title = title;
                node.params = params;
                node.anim = anim.clone();
            }
            self.graph.touch(id);
            self.mutated = true;
        }
        if hda_changed {
            if let Some(node) = self.graph.node_mut(id) {
                if let Some(interface) = &hda {
                    hda_values = interface.coerce(hda_values);
                }
                node.hda = hda;
                node.hda_values = hda_values;
                node.anim = anim;
            }
            self.graph.touch(id);
            self.mutated = true;
        }
        if extra_changed {
            if let Some(node) = self.graph.node_mut(id) {
                node.spare = spare;
                node.expr = expr;
            }
            self.graph.touch(id);
            self.mutated = true;
        }
        if display_change {
            self.graph
                .set_display(if displayed { Some(id) } else { None });
            self.mutated = true;
        }
    }

    // ---- dope sheet --------------------------------------------------------

    fn dope_sheet(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            path_pill(ui, self.graph, self.selected, 180.0, "obj");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "Frame {:.0}  ·  {:.0}–{:.0}",
                        self.timeline.frame, self.timeline.start, self.timeline.end
                    ))
                    .font(theme::mono(theme::FONT_MONO))
                    .color(theme::text_muted()),
                );
            });
        });

        let Some(id) = *self.selected else {
            empty_state(
                ui,
                "No Operator Selected",
                "Select an operator to see its keyed channels",
            );
            return;
        };
        let Some(node) = self.graph.node(id) else {
            empty_state(ui, "No Operator Selected", "");
            return;
        };
        let mut rows: Vec<(u32, Channel)> = node
            .anim
            .iter()
            .filter(|(_, curve)| !curve.is_empty())
            .map(|(channel, curve)| (*channel, curve.clone()))
            .collect();
        rows.sort_by_key(|(channel, _)| *channel);
        if rows.is_empty() {
            empty_state(
                ui,
                "No Animated Channels",
                "Key a parameter to see its keys here",
            );
            return;
        }

        let kind = node.kind;
        let range = *self.timeline;
        let frame = self.timeline.frame;
        let bounds = ui.max_rect().intersect(ui.clip_rect());
        let available = ui.available_rect_before_wrap().intersect(bounds);
        let (rect, response) = ui.allocate_exact_size(available.size(), Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(0), theme::bg_canvas());

        let label_w = 150.0_f32.min(rect.width() * 0.4);
        let header_h = 22.0;
        let row_h = 22.0;
        let chart = egui::Rect::from_min_max(
            egui::pos2(rect.left() + label_w, rect.top() + header_h),
            egui::pos2(rect.right() - 12.0, rect.bottom() - 8.0),
        );
        if chart.width() < 40.0 || chart.height() < row_h {
            return;
        }

        let span = (range.end - range.start).max(1.0);
        let x_of =
            |f: f32| chart.left() + chart.width() * ((f - range.start) / span).clamp(0.0, 1.0);
        let mut step = 24.0;
        while span / step > (chart.width() / 60.0).max(2.0) {
            step *= 2.0;
        }
        let mut tick = (range.start / step).ceil() * step;
        while tick <= range.end + 0.01 {
            let x = x_of(tick);
            painter.vline(x, chart.y_range(), Stroke::new(1.0, theme::border_subtle()));
            painter.text(
                egui::pos2(x, rect.top() + 4.0),
                Align2::CENTER_TOP,
                format!("{tick:.0}"),
                theme::micro(),
                theme::text_muted(),
            );
            tick += step;
        }

        for (index, (channel, curve)) in rows.iter().enumerate() {
            let y = chart.top() + row_h * index as f32 + row_h * 0.5;
            if y > chart.bottom() {
                break;
            }
            painter.text(
                egui::pos2(rect.left() + 8.0, y),
                Align2::LEFT_CENTER,
                channel_label(kind, *channel),
                theme::micro(),
                theme::text_primary(),
            );
            painter.hline(chart.x_range(), y, Stroke::new(1.0, theme::border_subtle()));
            for key in &curve.keys {
                let center = egui::pos2(x_of(key.frame), y);
                let radius = 4.0;
                let points = vec![
                    center + Vec2::new(0.0, -radius),
                    center + Vec2::new(radius, 0.0),
                    center + Vec2::new(0.0, radius),
                    center + Vec2::new(-radius, 0.0),
                ];
                painter.add(egui::Shape::convex_polygon(
                    points,
                    theme::accent(),
                    Stroke::NONE,
                ));
            }
        }

        let playhead = x_of(frame);
        painter.vline(playhead, chart.y_range(), Stroke::new(1.5, theme::down()));

        let pointer = response.interact_pointer_pos();
        if (response.clicked() || response.dragged())
            && let Some(pos) = pointer
        {
            if chart.contains(pos) {
                let t = ((pos.x - chart.left()) / chart.width()).clamp(0.0, 1.0);
                self.timeline.frame = range.start + span * t;
            }
        }

        // Double-clicking a key removes it.
        let mut remove: Option<(u32, f32)> = None;
        if response.double_clicked()
            && let Some(pos) = pointer
            && chart.contains(pos)
        {
            let row = ((pos.y - chart.top()) / row_h).floor();
            if row >= 0.0
                && let Some((channel, curve)) = rows.get(row as usize)
                && let Some(key) = curve.keys.iter().min_by(|a, b| {
                    (x_of(a.frame) - pos.x)
                        .abs()
                        .total_cmp(&(x_of(b.frame) - pos.x).abs())
                })
                && (x_of(key.frame) - pos.x).abs() <= 8.0
            {
                remove = Some((*channel, key.frame));
            }
        }
        if let Some((channel, at)) = remove {
            if let Some(node) = self.graph.node_mut(id)
                && let Some(curve) = node.anim.get_mut(&channel)
            {
                curve.remove(at);
            }
            self.graph.touch(id);
            self.mutated = true;
        }
    }

    // ---- uv view -----------------------------------------------------------

    fn uv_view(&mut self, ui: &mut egui::Ui) {
        let geometry = self.geometry.clone().or_else(|| {
            let display = self.graph.display;
            display.and_then(|id| self.graph.evaluate_node(id))
        });
        let sets = geometry
            .as_ref()
            .map(|geometry| crate::sop_uv::uv_set_names(geometry))
            .unwrap_or_default();
        let set_id = egui::Id::new("stream-uv-set");
        let mut selected_set = ui
            .data(|data| data.get_temp::<String>(set_id))
            .filter(|name| sets.contains(name))
            .or_else(|| sets.iter().find(|name| name.as_str() == "uv").cloned())
            .or_else(|| sets.first().cloned())
            .unwrap_or_default();
        let mode_id = egui::Id::new("stream-uv-view-mode");
        let mut mode = ui
            .data(|data| data.get_temp::<usize>(mode_id))
            .unwrap_or(1)
            .min(2);
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            path_pill(ui, self.graph, self.selected, 190.0, "obj");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Right-to-left layout: add the rightmost chip first.
                if theme::chip(ui, "Distortion", mode == 2) {
                    mode = 2;
                }
                if theme::chip(ui, "Islands", mode == 1) {
                    mode = 1;
                }
                if theme::chip(ui, "Shaded", mode == 0) {
                    mode = 0;
                }
                if sets.len() > 1 {
                    let mut chosen = sets
                        .iter()
                        .position(|name| *name == selected_set)
                        .unwrap_or(0);
                    let labels: Vec<&str> = sets.iter().map(String::as_str).collect();
                    ui.label(
                        RichText::new("UV Set")
                            .font(theme::micro())
                            .color(theme::text_muted()),
                    );
                    if ui::select(ui, "uv-view-set", &mut chosen, &labels, 68.0) {
                        selected_set = sets[chosen.min(sets.len() - 1)].clone();
                    }
                }
            });
        });
        ui.data_mut(|data| {
            data.insert_temp(mode_id, mode);
            data.insert_temp(set_id, selected_set.clone());
        });

        let Some(geometry) = geometry else {
            empty_state(ui, "No Geometry", "Set a display flag to see its UV layout");
            return;
        };
        let Some(uvs) = geometry.attributes.vectors.get(&selected_set).cloned() else {
            empty_state(ui, "No UV Attribute", "Add UVs with a UV or Texture node");
            return;
        };

        // UDIM atlas: a 1 x 1 grid for a plain layout, tiles_u x tiles_v for a
        // UDIM layout written by the UDIM Tiles node.
        let udim = crate::sop_uv::udim_layout(&geometry);
        let (tiles_u, tiles_v) = udim
            .as_ref()
            .map(|layout| (layout.tiles_u.max(1), layout.tiles_v.max(1)))
            .unwrap_or((1, 1));
        let used_tiles: Vec<u32> = udim
            .as_ref()
            .map(|layout| layout.tiles.clone())
            .unwrap_or_default();

        let bounds = ui.max_rect().intersect(ui.clip_rect());
        let available = ui.available_rect_before_wrap().intersect(bounds);
        let (rect, response) = ui.allocate_exact_size(available.size(), Sense::click());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(0), theme::bg_canvas());

        let margin = 26.0;
        let footer = 24.0;
        let usable = Vec2::new(
            (rect.width() - 2.0 * margin).max(32.0),
            (rect.height() - 2.0 * margin - footer).max(32.0),
        );
        let cell = (usable.x / tiles_u as f32)
            .min(usable.y / tiles_v as f32)
            .max(8.0);
        let atlas_size = Vec2::new(cell * tiles_u as f32, cell * tiles_v as f32);
        let center_y = rect.top() + margin + usable.y * 0.5;
        let atlas_rect =
            egui::Rect::from_center_size(egui::pos2(rect.center().x, center_y), atlas_size);
        let tile_rect = |col: u32, row: u32| {
            egui::Rect::from_min_size(
                egui::pos2(
                    atlas_rect.left() + col as f32 * cell,
                    atlas_rect.bottom() - (row + 1) as f32 * cell,
                ),
                Vec2::splat(cell),
            )
        };

        let selected_island_id = egui::Id::new("stream-uv-selected-island");
        let selected_tile_id = egui::Id::new("stream-uv-selected-tile");
        let mut selected_island =
            ui.data(|data| data.get_temp::<Option<usize>>(selected_island_id).flatten());
        let mut selected_tile = ui
            .data(|data| data.get_temp::<u32>(selected_tile_id))
            .unwrap_or(1001);

        // Tile cells with their 1001+ numbers; the selected tile carries the
        // accent frame, unused tiles stay muted.
        for row in 0..tiles_v {
            for col in 0..tiles_u {
                let cell_rect = tile_rect(col, row);
                let number = 1001 + col + 10 * row;
                let used = udim.is_none() || used_tiles.contains(&number);
                painter.rect_filled(
                    cell_rect,
                    CornerRadius::same(2),
                    if used {
                        theme::bg_raised()
                    } else {
                        theme::bg_surface().gamma_multiply(0.55)
                    },
                );
                painter.rect_stroke(
                    cell_rect,
                    CornerRadius::same(2),
                    Stroke::new(1.0, theme::border_subtle()),
                    egui::StrokeKind::Inside,
                );
                for index in 1..4 {
                    let t = index as f32 / 4.0;
                    let x = cell_rect.left() + cell_rect.width() * t;
                    let y = cell_rect.top() + cell_rect.height() * t;
                    painter.vline(
                        x,
                        cell_rect.y_range(),
                        Stroke::new(1.0, theme::border_subtle().gamma_multiply(0.55)),
                    );
                    painter.hline(
                        cell_rect.x_range(),
                        y,
                        Stroke::new(1.0, theme::border_subtle().gamma_multiply(0.55)),
                    );
                }
                if tiles_u > 1 || tiles_v > 1 {
                    let selected_cell = selected_tile == number;
                    if selected_cell {
                        painter.rect_stroke(
                            cell_rect.shrink(1.0),
                            CornerRadius::same(2),
                            Stroke::new(2.0, theme::accent()),
                            egui::StrokeKind::Inside,
                        );
                    }
                    painter.text(
                        cell_rect.left_top() + Vec2::new(6.0, 4.0),
                        Align2::LEFT_TOP,
                        number.to_string(),
                        theme::micro(),
                        if selected_cell {
                            theme::accent()
                        } else {
                            theme::text_muted()
                        },
                    );
                }
            }
        }

        let to_screen = |uv: Vec2| {
            egui::pos2(
                atlas_rect.left()
                    + uv.x.clamp(-0.1, tiles_u as f32 + 0.1) / tiles_u as f32 * atlas_rect.width(),
                atlas_rect.bottom()
                    - uv.y.clamp(-0.1, tiles_v as f32 + 0.1) / tiles_v as f32 * atlas_rect.height(),
            )
        };
        let plotted: Vec<egui::Pos2> = uvs
            .iter()
            .map(|uv| to_screen(Vec2::new(uv.x, uv.y)))
            .collect();

        // Seams stay in the persistent `seams` edge group; fall back to the
        // first edge group so any user-named seam group still draws.
        let seam_group = "seams";
        let seams: Vec<[u32; 2]> = geometry
            .edge_groups
            .edges
            .get(seam_group)
            .or_else(|| geometry.edge_groups.edges.values().next())
            .cloned()
            .unwrap_or_default();
        let islands = crate::sop_uv::uv_islands(&geometry, seam_group);
        if let Some(index) = selected_island
            && index >= islands.len()
        {
            selected_island = None;
        }
        let mut point_island = vec![usize::MAX; uvs.len()];
        for (island_index, island) in islands.iter().enumerate() {
            for &point in island {
                if let Some(slot) = point_island.get_mut(point as usize) {
                    *slot = island_index;
                }
            }
        }
        let island_of_triangle = |triangle: &[u32]| -> usize {
            triangle
                .iter()
                .map(|index| {
                    point_island
                        .get(*index as usize)
                        .copied()
                        .unwrap_or(usize::MAX)
                })
                .find(|value| *value != usize::MAX)
                .unwrap_or(usize::MAX)
        };

        // Click: pick the tile under the cursor and the island under it.
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let col = ((pos.x - atlas_rect.left()) / cell).floor();
            let row = ((atlas_rect.bottom() - pos.y) / cell).floor();
            if col >= 0.0 && row >= 0.0 && col < tiles_u as f32 && row < tiles_v as f32 {
                selected_tile = 1001 + col as u32 + 10 * row as u32;
            }
            let mut hit: Option<usize> = None;
            for triangle in geometry.indices.chunks_exact(3) {
                let (a, b, c) = (
                    triangle[0] as usize,
                    triangle[1] as usize,
                    triangle[2] as usize,
                );
                let (Some(&pa), Some(&pb), Some(&pc)) =
                    (plotted.get(a), plotted.get(b), plotted.get(c))
                else {
                    continue;
                };
                if point_in_screen_triangle(pa, pb, pc, pos) {
                    let island = island_of_triangle(triangle);
                    if island != usize::MAX {
                        hit = Some(island);
                    }
                    break;
                }
            }
            selected_island = hit;
        }
        ui.data_mut(|data| {
            data.insert_temp(selected_island_id, selected_island);
            data.insert_temp(selected_tile_id, selected_tile);
        });

        let distortion = if mode == 2 {
            crate::sop_uv::uv_distortion(&geometry, &selected_set, seam_group)
        } else {
            Vec::new()
        };
        let max_distortion = distortion
            .iter()
            .copied()
            .filter(|value| value.is_finite())
            .fold(0.0_f32, f32::max);
        let dist_scale = if max_distortion > 1e-6 {
            max_distortion
        } else {
            1.0
        };

        let mut island_triangles = vec![0usize; islands.len()];
        for triangle in geometry.indices.chunks_exact(3) {
            let island = island_of_triangle(triangle);
            if island != usize::MAX && island < island_triangles.len() {
                island_triangles[island] += 1;
            }
        }
        for triangle in geometry.indices.chunks_exact(3).take(60_000) {
            let (a, b, c) = (
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            );
            let (Some(&pa), Some(&pb), Some(&pc)) =
                (plotted.get(a), plotted.get(b), plotted.get(c))
            else {
                continue;
            };
            let island = island_of_triangle(triangle);
            let island_index = if island == usize::MAX { 0 } else { island };
            let selected = selected_island == Some(island_index) && island != usize::MAX;
            let dimmed = selected_island.is_some() && !selected;
            let (fill, stroke) = match mode {
                1 => {
                    let colour = uv_island_colour(island_index);
                    let dense = island_triangles.get(island_index).copied().unwrap_or(0) > 48;
                    (
                        if dimmed {
                            colour.gamma_multiply(0.55)
                        } else {
                            colour
                        },
                        if dense {
                            Stroke::NONE
                        } else {
                            Stroke::new(0.4, theme::border_strong().gamma_multiply(0.5))
                        },
                    )
                }
                2 => {
                    let mean = |index: usize| {
                        distortion
                            .get(index)
                            .copied()
                            .filter(|value| value.is_finite())
                            .unwrap_or(0.0)
                    };
                    let t = ((mean(a) + mean(b) + mean(c)) / 3.0 / dist_scale).clamp(0.0, 1.0);
                    (
                        linear_color(crate::sop_attr::ramp(0, t)).gamma_multiply(if dimmed {
                            0.6
                        } else {
                            1.0
                        }),
                        Stroke::new(0.3, theme::bg_canvas().gamma_multiply(0.8)),
                    )
                }
                _ => (
                    theme::alpha(theme::spectrum(1).ink, 10),
                    Stroke::new(0.5, theme::accent().gamma_multiply(0.35)),
                ),
            };
            painter.add(egui::Shape::convex_polygon(vec![pa, pb, pc], fill, stroke));
            if selected && island_triangles.get(island_index).copied().unwrap_or(0) <= 48 {
                painter.add(egui::Shape::convex_polygon(
                    vec![pa, pb, pc],
                    Color32::TRANSPARENT,
                    Stroke::new(1.6, theme::accent()),
                ));
            }
        }

        // A dense selected island (for example an unwrapped sphere) gets one
        // clean outline along its boundary edges instead of every triangle.
        if let Some(selected) = selected_island {
            let mut edge_counts: std::collections::HashMap<(u32, u32), u32> =
                std::collections::HashMap::new();
            for triangle in geometry.indices.chunks_exact(3) {
                if island_of_triangle(triangle) != selected {
                    continue;
                }
                for (a, b) in [
                    (triangle[0], triangle[1]),
                    (triangle[1], triangle[2]),
                    (triangle[2], triangle[0]),
                ] {
                    let key = if a < b { (a, b) } else { (b, a) };
                    *edge_counts.entry(key).or_insert(0) += 1;
                }
            }
            for ((a, b), count) in edge_counts {
                if count == 1
                    && let (Some(&pa), Some(&pb)) =
                        (plotted.get(a as usize), plotted.get(b as usize))
                {
                    painter.line_segment([pa, pb], Stroke::new(2.0, theme::accent()));
                }
            }
        }

        // Seams: draw over the fills in every mode so they stay visible.
        let seam_colour = theme::warning();
        for &[a, b] in &seams {
            if let (Some(&pa), Some(&pb)) = (plotted.get(a as usize), plotted.get(b as usize)) {
                painter.line_segment([pa, pb], Stroke::new(2.0, seam_colour));
            }
        }
        if mode != 1 && plotted.len() <= 5000 {
            for point in &plotted {
                painter.circle_filled(*point, 1.2, theme::accent());
            }
        }
        let mode_name = ["Shaded", "Islands", "Distortion"][mode.min(2)];
        let mut title = format!(
            "{} UVs · set {} · {} islands · {} seams · {}",
            uvs.len(),
            selected_set,
            islands.len(),
            seams.len(),
            mode_name
        );
        if let Some(layout) = &udim {
            title.push_str(&format!(
                " · UDIM {}×{} · tile {}",
                tiles_u, tiles_v, selected_tile
            ));
            let _ = layout;
        }
        painter.text(
            rect.left_top() + Vec2::new(12.0, 6.0),
            Align2::LEFT_TOP,
            title,
            theme::micro(),
            theme::text_muted(),
        );

        // Footer readout: selected island stats and the selected tile.
        let footer_y = rect.bottom() - 7.0;
        let footer_text = match selected_island {
            Some(index) => {
                let mut world_area = 0.0_f32;
                let mut uv_area = 0.0_f32;
                let mut tris = 0usize;
                for triangle in geometry.indices.chunks_exact(3) {
                    if island_of_triangle(triangle) != index {
                        continue;
                    }
                    tris += 1;
                    let (a, b, c) = (
                        triangle[0] as usize,
                        triangle[1] as usize,
                        triangle[2] as usize,
                    );
                    if let (Some(&pa), Some(&pb), Some(&pc)) = (
                        geometry.positions.get(a),
                        geometry.positions.get(b),
                        geometry.positions.get(c),
                    ) {
                        world_area += 0.5 * (pb - pa).cross(pc - pa).length();
                    }
                    if let (Some(&ua), Some(&ub), Some(&uc)) = (uvs.get(a), uvs.get(b), uvs.get(c))
                    {
                        uv_area += 0.5
                            * ((ub.x - ua.x) * (uc.y - ua.y) - (uc.x - ua.x) * (uc.y - ua.y)).abs();
                    }
                }
                let texel = if world_area > 1e-9 {
                    (uv_area / world_area).sqrt()
                } else {
                    0.0
                };
                let points = islands.get(index).map_or(0, Vec::len);
                format!(
                    "Island {}/{} · {} points · {} tris · texel density {:.2} UV/unit",
                    index + 1,
                    islands.len(),
                    points,
                    tris,
                    texel
                )
            }
            None => "Click an island to select it".to_string(),
        };
        painter.text(
            egui::pos2(rect.left() + 12.0, footer_y),
            Align2::LEFT_BOTTOM,
            footer_text,
            theme::micro(),
            theme::text_primary(),
        );
        if udim.is_some() {
            painter.text(
                egui::pos2(rect.right() - 12.0, footer_y),
                Align2::RIGHT_BOTTOM,
                format!(
                    "Tile {} selected · {} of {} tiles used",
                    selected_tile,
                    used_tiles.len(),
                    tiles_u * tiles_v
                ),
                theme::micro(),
                theme::accent(),
            );
        }

        // Distortion legend: heat ramp for the current 0..max range.
        if mode == 2 {
            let legend = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 12.0, rect.bottom() - 78.0),
                Vec2::new(196.0, 40.0),
            );
            painter.rect(
                legend,
                CornerRadius::same(theme::SHAPE_S),
                theme::alpha(theme::bg_overlay(), 235),
                Stroke::new(1.0, theme::border_subtle()),
                egui::StrokeKind::Inside,
            );
            painter.text(
                legend.left_top() + Vec2::new(8.0, 5.0),
                Align2::LEFT_TOP,
                "UV distortion",
                theme::micro(),
                theme::text_muted(),
            );
            let bar = egui::Rect::from_min_size(
                egui::pos2(legend.left() + 8.0, legend.top() + 19.0),
                Vec2::new(180.0, 8.0),
            );
            let steps = 24;
            for step in 0..steps {
                let t = step as f32 / (steps - 1) as f32;
                let color = linear_color(crate::sop_attr::ramp(0, t));
                let left = bar.left() + bar.width() * step as f32 / steps as f32;
                let right = bar.left() + bar.width() * (step + 1) as f32 / steps as f32;
                painter.rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(left, bar.top()),
                        egui::pos2(right, bar.bottom()),
                    ),
                    CornerRadius::same(0),
                    color,
                );
            }
            painter.text(
                egui::pos2(legend.left() + 8.0, bar.bottom() + 4.0),
                Align2::LEFT_TOP,
                "0",
                theme::micro(),
                theme::text_muted(),
            );
            painter.text(
                egui::pos2(legend.right() - 8.0, bar.bottom() + 4.0),
                Align2::RIGHT_TOP,
                format!("{:.3}", max_distortion),
                theme::micro(),
                theme::text_muted(),
            );
        }
    }

    // ---- digital assets ----------------------------------------------------

    fn network_pane(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            ui.add_space(2.0);
            if self.subnet_labels.is_empty() {
                path_pill(ui, self.graph, self.selected, 150.0, "obj");
            } else {
                if icons::icon_button(ui, Icon::ChevronLeft, false, "Leave the subnet").clicked() {
                    self.network.exit_subnet = true;
                }
                let path = format!("obj/{}", self.subnet_labels.join("/"));
                let (rect, _) = ui.allocate_exact_size(Vec2::new(170.0, 22.0), Sense::hover());
                paint_pill(ui, rect, &path, false);
            }
            ui.add_space(2.0);
            if icons::icon_button(ui, Icon::Home, false, "Frame network (Home)").clicked() {
                self.network.fit = true;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let search = icons::icon_button(ui, Icon::Search, false, "Find operator");
                egui::Popup::menu(&search)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        node_finder(ui, self.graph, self.selected);
                    });
                let settings = icons::icon_button(ui, Icon::Settings, false, "Network options");
                egui::Popup::menu(&settings).show(|ui| {
                    ui.set_width(200.0);
                    if theme::menu_item(ui, "Frame network") {
                        self.network.fit = true;
                        ui.close();
                    }
                    if theme::menu_item(ui, "Select display flag") {
                        *self.selected = self.graph.display;
                        ui.close();
                    }
                    if theme::menu_item(ui, "Arrange nodes") {
                        arrange_nodes(self.graph);
                        self.network.fit = true;
                        self.mutated = true;
                        ui.close();
                    }
                    if theme::menu_item(ui, "Add sticky note") {
                        self.network.note_requested = true;
                        ui.close();
                    }
                    if theme::menu_item(ui, "Box selected node") {
                        self.network.box_requested = true;
                        ui.close();
                    }
                    ui.menu_button("Recipes", |ui| {
                        ui.set_width(250.0);
                        let name_id = egui::Id::new("recipe-save-name");
                        let mut name = ui
                            .data(|data| data.get_temp::<String>(name_id))
                            .unwrap_or_default();
                        let selected_count = self.graph.selection().len();
                        ui.horizontal(|ui| {
                            if ui::text_input_sized(ui, &mut name, "Recipe name", 130.0, false)
                                .changed()
                            {
                                ui.data_mut(|data| data.insert_temp(name_id, name.clone()));
                            }
                            if ui.add(Button::subtle("Save")).clicked() {
                                let chosen = if name.trim().is_empty() {
                                    format!("My Recipe {}", self.graph.recipes.len() + 1)
                                } else {
                                    name.trim().to_string()
                                };
                                if let Some(recipe) = crate::recipes::save_selection_as_recipe(
                                    &self.graph,
                                    &chosen,
                                    "Saved from the network editor",
                                ) && crate::recipes::store_recipe(&mut self.graph, recipe)
                                {
                                    name.clear();
                                    ui.data_mut(|data| data.insert_temp(name_id, name.clone()));
                                    self.feedback = Some(format!("Saved recipe `{chosen}`"));
                                    self.mutated = true;
                                } else {
                                    self.feedback = Some(
                                        "Pick a new recipe name; built-in names are taken"
                                            .to_string(),
                                    );
                                }
                            }
                        });
                        ui.label(
                            RichText::new(if selected_count == 0 {
                                "Saves the whole network when nothing is selected."
                            } else {
                                "Saves the selected nodes and the edges between them."
                            })
                            .font(theme::micro())
                            .color(theme::text_muted()),
                        );
                        ui::separator(ui);
                        ui.label(
                            RichText::new("Recipes")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                        let anchor = self
                            .graph
                            .node(self.selected.unwrap_or_else(|| NodeId::default()))
                            .map(|node| [node.pos[0], node.pos[1] + 170.0])
                            .unwrap_or([40.0, 140.0]);
                        let mut apply: Option<crate::recipes::Recipe> = None;
                        let mut remove: Option<String> = None;
                        for recipe in crate::recipes::all_recipes(&self.graph) {
                            let mine = self
                                .graph
                                .recipes
                                .iter()
                                .any(|saved| saved.name == recipe.name);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(Button::subtle(recipe.name.as_str()))
                                    .on_hover_text(format!(
                                        "{}\n{}",
                                        recipe.description,
                                        recipe.summary()
                                    ))
                                    .clicked()
                                {
                                    apply = Some(recipe.clone());
                                }
                                if mine
                                    && ui
                                        .add(Button::subtle("x"))
                                        .on_hover_text("Delete this saved recipe")
                                        .clicked()
                                {
                                    remove = Some(recipe.name.clone());
                                }
                            });
                        }
                        if let Some(recipe) = apply {
                            let made =
                                crate::recipes::apply_recipe(&mut self.graph, &recipe, anchor);
                            if let Some(last) = made.last() {
                                *self.selected = Some(*last);
                            }
                            self.feedback = Some(format!("Added recipe `{}`", recipe.name));
                            self.mutated = true;
                            ui.close();
                        }
                        if let Some(name) = remove
                            && crate::recipes::remove_recipe(&mut self.graph, &name)
                        {
                            self.feedback = Some(format!("Deleted recipe `{name}`"));
                            self.mutated = true;
                        }
                    });
                    if theme::menu_item(ui, "Bookmark this view") {
                        let name = format!("View {}", self.graph.bookmarks.len() + 1);
                        self.graph.bookmarks.push(crate::graph::NetworkBookmark {
                            name,
                            pan: [self.network.pan.x, self.network.pan.y],
                            zoom: self.network.zoom,
                        });
                        self.mutated = true;
                        ui.close();
                    }
                    if !self.graph.bookmarks.is_empty() {
                        ui::separator(ui);
                        ui.label(
                            RichText::new("Bookmarks")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    }
                    let mut recall = None;
                    let mut remove = None;
                    for (index, bookmark) in self.graph.bookmarks.iter().enumerate() {
                        ui.horizontal(|ui| {
                            if theme::menu_item(ui, &bookmark.name) {
                                recall = Some(index);
                            }
                            if ui.add(Button::subtle("x")).clicked() {
                                remove = Some(index);
                            }
                        });
                    }
                    if let Some(index) = recall {
                        if let Some(bookmark) = self.graph.bookmarks.get(index) {
                            self.network.pan = Vec2::new(bookmark.pan[0], bookmark.pan[1]);
                            self.network.zoom = bookmark.zoom;
                        }
                        ui.close();
                    }
                    if let Some(index) = remove {
                        self.graph.bookmarks.remove(index);
                        self.mutated = true;
                    }
                });
            });
        });

        network_menu_row(ui, self);

        // A dock pane can report more available space than its clipped body.
        // Keep the graph inside the pane we actually paint, or fit_network
        // centres nodes below the visible edge.
        let bounds = ui.max_rect().intersect(ui.clip_rect());
        let area = ui.available_rect_before_wrap().intersect(bounds);
        let inner = ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(area)
                .layout(Layout::top_down(Align::Min)),
            |ui| self.network.ui(ui, self.graph, self.selected),
        );
        if inner.inner {
            self.mutated = true;
        }
        ui.painter().text(
            egui::pos2(area.right() - 10.0, area.top() + 8.0),
            Align2::RIGHT_TOP,
            "Objects",
            theme::semibold(12.0),
            theme::text_muted().gamma_multiply(0.32),
        );
    }

    // ---- animation editor --------------------------------------------------

    fn animation_editor(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            path_pill(ui, self.graph, self.selected, 180.0, "obj");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "Frame {:.0}  ·  {:.0}–{:.0}",
                        self.timeline.frame, self.timeline.start, self.timeline.end
                    ))
                    .font(theme::mono(theme::FONT_MONO))
                    .color(theme::text_muted()),
                );
            });
        });

        let Some(id) = *self.selected else {
            empty_state(
                ui,
                "No Operator Selected",
                "Select an operator to inspect its animation channels",
            );
            return;
        };
        let Some(node) = self.graph.node(id) else {
            empty_state(ui, "No Operator Selected", "");
            return;
        };
        let kind = node.kind;
        let title = node.title.clone();
        let mut anim = node.anim.clone();
        // The three component channels of a vector parameter form one vector
        // channel edited with shared vector keys; scalar channels stay single.
        let mut entries: Vec<AnimEntry> = Vec::new();
        let mut claimed: Vec<u32> = Vec::new();
        for (index, param) in nodes::def(kind).params.iter().enumerate() {
            if param.components <= 1 {
                continue;
            }
            let track = anim::VectorChannel::from_anim(&anim, index);
            if track.is_empty() {
                continue;
            }
            for axis in 0..3 {
                claimed.push(anim::channel(index, axis));
            }
            entries.push(AnimEntry::Vector { index, track });
        }
        for (channel, curve) in &anim {
            if !curve.is_empty() && !claimed.contains(channel) {
                entries.push(AnimEntry::Scalar {
                    id: *channel,
                    curve: curve.clone(),
                });
            }
        }
        entries.sort_by_key(|entry| entry.id());
        if entries.is_empty() {
            empty_state(
                ui,
                "No Animated Channels",
                "Click a parameter key diamond to add a key, or bake a CHOP channel",
            );
            return;
        }

        let range = *self.timeline;
        let mut anim_changed = false;
        let mut timeline_changed = false;
        let mut channel_id = ui
            .data_mut(|data| data.get_temp::<u32>(egui::Id::new(("stream-anim-channel", id))))
            .filter(|channel| entries.iter().any(|entry| entry.id() == *channel))
            .unwrap_or_else(|| entries[0].id());
        let frame = self.timeline.frame;
        // With no remembered key, start on the key nearest the playhead so the
        // selected-key editor and the tangent handles show a real key at once.
        let mut key_frame = ui
            .data_mut(|data| data.get_temp::<u32>(egui::Id::new(("stream-anim-key", id))))
            .map(f32::from_bits)
            .filter(|selected| {
                entries
                    .iter()
                    .find(|entry| entry.id() == channel_id)
                    .is_some_and(|entry| entry.has_key(*selected))
            })
            .or_else(|| {
                entries
                    .iter()
                    .find(|entry| entry.id() == channel_id)
                    .and_then(|entry| {
                        entry
                            .key_frames()
                            .into_iter()
                            .min_by(|a, b| (a - frame).abs().total_cmp(&(b - frame).abs()))
                    })
            });
        let mut vector_axis = ui
            .data_mut(|data| data.get_temp::<u32>(egui::Id::new(("stream-anim-axis", id))))
            .unwrap_or(1) as usize
            % 3;
        let bounds = ui.max_rect().intersect(ui.clip_rect());
        let available = ui.available_rect_before_wrap().intersect(bounds);
        let (rect, _) = ui.allocate_exact_size(available.size(), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(0), theme::bg_canvas());

        let sidebar_width = 236.0;
        let control_h = 30.0;
        let sidebar = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 8.0, rect.top() + 8.0),
            egui::pos2(
                (rect.left() + sidebar_width).min(rect.right()),
                rect.bottom() - 8.0,
            ),
        );
        let controls = egui::Rect::from_min_max(
            egui::pos2(sidebar.right() + 8.0, rect.top() + 6.0),
            egui::pos2(rect.right() - 8.0, rect.top() + 6.0 + control_h),
        );
        let chart = egui::Rect::from_min_max(
            egui::pos2(sidebar.right() + 54.0, rect.top() + 30.0 + control_h + 12.0),
            egui::pos2(rect.right() - 16.0, rect.bottom() - 22.0),
        );
        if chart.width() < 60.0 || chart.height() < 40.0 {
            return;
        }

        // ---- timeline range and key actions ----
        let keys_low = entries
            .iter()
            .flat_map(|entry| entry.key_frames())
            .fold(f32::INFINITY, f32::min);
        let keys_high = entries
            .iter()
            .flat_map(|entry| entry.key_frames())
            .fold(f32::NEG_INFINITY, f32::max);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(controls)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.label(
                    RichText::new("Start")
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                );
                let mut start = self.timeline.start;
                if ui::number_f32(ui, &mut start, 0, 1.0, 52.0) {
                    self.timeline.start = start.max(0.0);
                    if self.timeline.start > self.timeline.end - 1.0 {
                        self.timeline.end = self.timeline.start + 1.0;
                    }
                    timeline_changed = true;
                }
                ui.label(
                    RichText::new("End")
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                );
                let mut end = self.timeline.end;
                if ui::number_f32(ui, &mut end, 0, 1.0, 52.0) {
                    self.timeline.end = end.max(self.timeline.start + 1.0);
                    timeline_changed = true;
                }
                if keys_low.is_finite() && theme::chip(ui, "Fit", false) {
                    self.timeline.start = (keys_low - 2.0).floor().max(0.0);
                    self.timeline.end = (keys_high + 2.0).ceil().max(self.timeline.start + 1.0);
                    timeline_changed = true;
                }
                ui.add_space(8.0);
                let add_at = frame.round();
                if theme::chip(ui, "+ Key", false) {
                    if let Some(entry) = entries.iter_mut().find(|entry| entry.id() == channel_id) {
                        match entry {
                            AnimEntry::Scalar { curve, .. } => {
                                let value = curve.value(add_at).unwrap_or(0.0);
                                curve.set_with(add_at, value, crate::anim::Interpolation::Smooth);
                            }
                            AnimEntry::Vector { track, .. } => {
                                let value = track.value(add_at);
                                track.set_key(add_at, value, crate::anim::Interpolation::Smooth);
                            }
                        }
                        key_frame = Some(add_at);
                        anim_changed = true;
                    }
                }
                let remove_at = key_frame.unwrap_or(frame);
                if theme::chip(ui, "Delete key", false) && key_frame.is_some() {
                    if let Some(entry) = entries.iter_mut().find(|entry| entry.id() == channel_id) {
                        let removed = match entry {
                            AnimEntry::Scalar { curve, .. } => curve.remove(remove_at),
                            AnimEntry::Vector { track, .. } => track.remove_key(remove_at),
                        };
                        if removed {
                            key_frame = None;
                            anim_changed = true;
                        }
                    }
                }
                if theme::chip(ui, "◀ Key", false)
                    && let Some(entry) = entries.iter().find(|entry| entry.id() == channel_id)
                    && let Some(previous) = entry.previous_key_frame(key_frame.unwrap_or(frame))
                {
                    key_frame = Some(previous);
                }
                if theme::chip(ui, "Key ▶", false)
                    && let Some(entry) = entries.iter().find(|entry| entry.id() == channel_id)
                    && let Some(next) = entry.next_key_frame(key_frame.unwrap_or(frame))
                {
                    key_frame = Some(next);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("vector keys · tangents · range")
                            .font(theme::label_small())
                            .color(theme::text_muted().gamma_multiply(0.8)),
                    );
                });
            },
        );

        // ---- channel list and selected key editor ----
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(sidebar)
                .layout(Layout::top_down(Align::LEFT)),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("stream-anim-sidebar")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let palette = [
                            theme::accent(),
                            theme::warning(),
                            theme::up(),
                            theme::down(),
                            theme::text_muted(),
                        ];
                        theme::overline(ui, "Channels");
                        ui.add_space(2.0);
                        for (index, entry) in entries.iter().enumerate() {
                            let color = palette[index % palette.len()];
                            ui.horizontal(|ui| {
                                let (dot, _) =
                                    ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                                ui.painter().circle_filled(dot.center(), 3.5, color);
                                let label =
                                    format!("{} · {} keys", entry.label(kind), entry.key_count());
                                if ui.selectable_label(entry.id() == channel_id, label).clicked() {
                                    channel_id = entry.id();
                                    key_frame = None;
                                }
                            });
                        }
                        ui.add_space(8.0);
                        theme::overline(ui, "Keys");
                        ui.add_space(2.0);
                        let Some(selected_pos) =
                            entries.iter().position(|entry| entry.id() == channel_id)
                        else {
                            return;
                        };
                        let rows: Vec<(f32, String)> = match &entries[selected_pos] {
                            AnimEntry::Scalar { curve, .. } => curve
                                .keys
                                .iter()
                                .map(|key| (key.frame, format!("{:.3}", key.value)))
                                .collect(),
                            AnimEntry::Vector { track, .. } => track
                                .keys()
                                .into_iter()
                                .map(|key| {
                                    (
                                        key.frame,
                                        format!(
                                            "{:.2} {:.2} {:.2}",
                                            key.value.x, key.value.y, key.value.z
                                        ),
                                    )
                                })
                                .collect(),
                        };
                        if rows.is_empty() {
                            ui.label(
                                RichText::new("No keys on this channel")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        let is_vector = matches!(&entries[selected_pos], AnimEntry::Vector { .. });
                        for (key_at, value) in &rows {
                            let selected =
                                key_frame.is_some_and(|frame| (frame - *key_at).abs() < 0.01);
                            let text = if is_vector {
                                format!("{key_at:>4.0}  {value}")
                            } else {
                                format!("{key_at:>6.0}   {value}")
                            };
                            if ui.selectable_label(selected, text).clicked() {
                                key_frame = Some(*key_at);
                            }
                        }
                        ui.add_space(8.0);
                        theme::overline(ui, "Selected key");
                        ui.add_space(2.0);
                        let has_key = key_frame
                            .is_some_and(|selected| entries[selected_pos].has_key(selected));
                        if !has_key {
                            ui.label(
                                RichText::new("Select a key to edit its value and tangents")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                            return;
                        }
                        let selected = key_frame.unwrap_or(frame);
                        match &mut entries[selected_pos] {
                            AnimEntry::Scalar { curve, .. } => {
                                if let Some(index) = curve.key_index(selected) {
                                    let mut key = curve.keys[index];
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Frame")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        );
                                        let mut key_at = key.frame;
                                        if ui::number_f32(ui, &mut key_at, 0, 1.0, 64.0)
                                            && (key_at.round() - key.frame).abs() > 0.001
                                        {
                                            let target = key_at.round();
                                            if curve.move_key(key.frame, target) {
                                                key_frame = Some(target);
                                                anim_changed = true;
                                            }
                                        }
                                    });
                                    if let Some(new_frame) = key_frame
                                        && let Some(index) = curve.key_index(new_frame)
                                    {
                                        key = curve.keys[index];
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new("Value")
                                                    .font(theme::label_small())
                                                    .color(theme::text_muted()),
                                            );
                                            let mut value = key.value;
                                            if ui::number_f32(ui, &mut value, 3, 0.02, 64.0) {
                                                if curve.set_with(new_frame, value, key.interp) {
                                                    anim_changed = true;
                                                }
                                                key.value = value;
                                            }
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            for mode in crate::anim::Interpolation::ALL {
                                                if theme::chip(ui, mode.label(), key.interp == mode)
                                                    && key.interp != mode
                                                {
                                                    if curve.set_interp(new_frame, mode) {
                                                        anim_changed = true;
                                                    }
                                                    key.interp = mode;
                                                }
                                            }
                                        });
                                        ui.add_space(4.0);
                                        if key_tangent_controls(ui, curve, new_frame, &mut key) {
                                            anim_changed = true;
                                        }
                                        ui.label(
                                            RichText::new(
                                                "Tangents are value per frame and shape Bezier keys.",
                                            )
                                            .font(theme::label_small())
                                            .color(theme::text_muted().gamma_multiply(0.85)),
                                        );
                                    }
                                }
                            }
                            AnimEntry::Vector { track, .. } => {
                                let mut key_at = selected;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Frame")
                                            .font(theme::label_small())
                                            .color(theme::text_muted()),
                                    );
                                    if ui::number_f32(ui, &mut key_at, 0, 1.0, 64.0)
                                        && (key_at.round() - selected).abs() > 0.001
                                    {
                                        let target = key_at.round();
                                        if track.move_key(selected, target) {
                                            key_frame = Some(target);
                                            anim_changed = true;
                                        }
                                    }
                                });
                                let current = key_frame.unwrap_or(selected);
                                if track.has_key(current) {
                                    for (axis, name) in ["X", "Y", "Z"].iter().enumerate() {
                                        let mut value = track.components[axis]
                                            .keys
                                            .iter()
                                            .find(|key| (key.frame - current).abs() < 0.01)
                                            .map(|key| key.value)
                                            .unwrap_or_else(|| {
                                                track.components[axis]
                                                    .value(current)
                                                    .unwrap_or(0.0)
                                            });
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(*name)
                                                    .font(theme::label_small())
                                                    .color(theme::text_muted()),
                                            );
                                            if ui::number_f32(ui, &mut value, 3, 0.02, 64.0)
                                                && track.set_component(current, axis, value)
                                            {
                                                anim_changed = true;
                                            }
                                        });
                                    }
                                    let current_interp = (0..3)
                                        .find_map(|axis| {
                                            track.components[axis]
                                                .keys
                                                .iter()
                                                .find(|key| (key.frame - current).abs() < 0.01)
                                                .map(|key| key.interp)
                                        })
                                        .unwrap_or(crate::anim::Interpolation::Smooth);
                                    ui.horizontal_wrapped(|ui| {
                                        for mode in crate::anim::Interpolation::ALL {
                                            if theme::chip(ui, mode.label(), current_interp == mode)
                                                && current_interp != mode
                                            {
                                                if track.set_interp(current, mode) {
                                                    anim_changed = true;
                                                }
                                            }
                                        }
                                    });
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Axis")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        );
                                        for (axis, name) in ["X", "Y", "Z"].iter().enumerate() {
                                            if theme::chip(ui, name, vector_axis == axis)
                                                && vector_axis != axis
                                            {
                                                vector_axis = axis;
                                            }
                                        }
                                    });
                                    if let Some(index) =
                                        track.components[vector_axis].key_index(current)
                                    {
                                        let mut key = track.components[vector_axis].keys[index];
                                        if key_tangent_controls(
                                            ui,
                                            &mut track.components[vector_axis],
                                            current,
                                            &mut key,
                                        ) {
                                            anim_changed = true;
                                        }
                                        ui.label(
                                            RichText::new(
                                                "Tangents are value per frame and shape Bezier keys.",
                                            )
                                            .font(theme::label_small())
                                            .color(theme::text_muted().gamma_multiply(0.85)),
                                        );
                                    } else {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new("This axis has no key at this frame.")
                                                    .font(theme::body_small())
                                                    .color(theme::text_muted()),
                                            );
                                            if theme::chip(ui, "Key axis", false) {
                                                let value = track.components[vector_axis]
                                                    .value(current)
                                                    .unwrap_or(0.0);
                                                if track.set_component(
                                                    current,
                                                    vector_axis,
                                                    value,
                                                ) {
                                                    anim_changed = true;
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                        }
                    });
            },
        );

        // ---- curve canvas ----
        let time_span = (range.end - range.start).max(1.0);
        let mut min_value = f32::INFINITY;
        let mut max_value = f32::NEG_INFINITY;
        for entry in &entries {
            let curves: Vec<&Channel> = match entry {
                AnimEntry::Scalar { curve, .. } => vec![curve],
                AnimEntry::Vector { track, .. } => track.components.iter().collect(),
            };
            for curve in curves {
                for key in &curve.keys {
                    min_value = min_value.min(key.value);
                    max_value = max_value.max(key.value);
                }
            }
        }
        if !min_value.is_finite() {
            min_value = 0.0;
            max_value = 1.0;
        }
        let padding = ((max_value - min_value) * 0.15).max(0.1);
        min_value -= padding;
        max_value += padding;
        let value_span = (max_value - min_value).max(0.001);
        let to_x = |frame: f32| {
            chart.left() + chart.width() * ((frame - range.start) / time_span).clamp(0.0, 1.0)
        };
        let to_y = |value: f32| {
            chart.bottom() - ((value - min_value) / value_span).clamp(0.0, 1.0) * chart.height()
        };

        painter.rect_filled(
            chart,
            CornerRadius::same(theme::SHAPE_S),
            theme::bg_raised(),
        );
        let grid = 4;
        for index in 0..=grid {
            let t = index as f32 / grid as f32;
            let y = chart.bottom() - chart.height() * t;
            painter.hline(chart.x_range(), y, Stroke::new(1.0, theme::border_subtle()));
            painter.text(
                egui::pos2(chart.left() - 8.0, y),
                Align2::RIGHT_CENTER,
                format!("{:.2}", min_value + value_span * t),
                theme::micro(),
                theme::text_muted().gamma_multiply(0.8),
            );
        }
        let mut step = 24.0;
        while time_span / step > (chart.width() / 80.0).max(2.0) {
            step *= 2.0;
        }
        let mut tick = (range.start / step).ceil() * step;
        while tick <= range.end + 0.01 {
            let t = ((tick - range.start) / time_span).clamp(0.0, 1.0);
            let x = chart.left() + chart.width() * t;
            painter.vline(x, chart.y_range(), Stroke::new(1.0, theme::border_subtle()));
            painter.text(
                egui::pos2(x, chart.bottom() + 5.0),
                Align2::CENTER_TOP,
                format!("{tick:.0}"),
                theme::micro(),
                theme::text_muted().gamma_multiply(0.75),
            );
            tick += step;
        }

        let palette = [
            theme::accent(),
            theme::warning(),
            theme::up(),
            theme::down(),
            theme::text_muted(),
        ];
        let axis_colors = [theme::down(), theme::up(), theme::accent()];
        let selected_pos = entries
            .iter()
            .position(|entry| entry.id() == channel_id)
            .unwrap_or(0);
        let selected_color = match &entries[selected_pos] {
            AnimEntry::Scalar { .. } => palette[selected_pos % palette.len()],
            AnimEntry::Vector { .. } => axis_colors[vector_axis.min(2)],
        };
        let draw_curve = |curve: &Channel, color: Color32, marker: bool| {
            let samples = (chart.width() / 3.0).clamp(32.0, 700.0) as usize;
            let mut points = Vec::with_capacity(samples + 1);
            for sample in 0..=samples {
                let t = sample as f32 / samples as f32;
                let sample_frame = range.start + time_span * t;
                if let Some(value) = curve.value(sample_frame) {
                    points.push(egui::pos2(to_x(sample_frame), to_y(value)));
                }
            }
            if points.len() > 1 {
                painter.add(egui::Shape::line(
                    points,
                    Stroke::new(1.6, color.gamma_multiply(0.9)),
                ));
            }
            for key in &curve.keys {
                let x = to_x(key.frame);
                let y = to_y(key.value);
                let selected =
                    marker && key_frame.is_some_and(|frame| (frame - key.frame).abs() < 0.01);
                let r = if selected { 4.6 } else { 3.4 };
                painter.add(egui::Shape::convex_polygon(
                    vec![
                        egui::pos2(x, y - r),
                        egui::pos2(x + r, y),
                        egui::pos2(x, y + r),
                        egui::pos2(x - r, y),
                    ],
                    if selected {
                        color
                    } else if marker {
                        theme::bg_sunken()
                    } else {
                        theme::bg_raised()
                    },
                    Stroke::new(1.2, color),
                ));
            }
        };
        for (index, entry) in entries.iter().enumerate() {
            let base_color = palette[index % palette.len()];
            match entry {
                AnimEntry::Scalar { id, curve } => {
                    draw_curve(curve, base_color, *id == channel_id);
                }
                AnimEntry::Vector { index, track } => {
                    let selected = anim::channel(*index, 0) == channel_id;
                    for (axis, curve) in track.components.iter().enumerate() {
                        let color = if selected {
                            axis_colors[axis]
                        } else {
                            base_color
                        };
                        draw_curve(curve, color, selected);
                    }
                }
            }
        }

        // Tangent handles for the selected Bezier key (the chosen axis when
        // the selected channel is a vector).
        let mut handles: Option<(egui::Pos2, egui::Pos2)> = None;
        let handle_curve: &Channel = match &entries[selected_pos] {
            AnimEntry::Scalar { curve, .. } => curve,
            AnimEntry::Vector { track, .. } => &track.components[vector_axis.min(2)],
        };
        if let Some(selected) = key_frame
            && let Some(index) = handle_curve.key_index(selected)
            && handle_curve.keys[index].interp == crate::anim::Interpolation::Bezier
        {
            let key = handle_curve.keys[index];
            let dt = time_span * 0.12;
            let out_handle = egui::pos2(
                to_x(key.frame + dt),
                to_y(key.value + handle_curve.out_slope(index) * dt),
            );
            let in_handle = egui::pos2(
                to_x(key.frame - dt),
                to_y(key.value - handle_curve.in_slope(index) * dt),
            );
            let key_pos = egui::pos2(to_x(key.frame), to_y(key.value));
            let color = selected_color;
            painter.line_segment(
                [key_pos, out_handle],
                Stroke::new(1.0, color.gamma_multiply(0.8)),
            );
            painter.line_segment(
                [key_pos, in_handle],
                Stroke::new(1.0, color.gamma_multiply(0.8)),
            );
            for handle in [out_handle, in_handle] {
                painter.circle_filled(handle, 3.6, theme::bg_raised());
                painter.circle_stroke(handle, 3.6, Stroke::new(1.2, color));
            }
            handles = Some((in_handle, out_handle));
        }

        let playhead_x = to_x(frame);
        painter.vline(
            playhead_x,
            chart.y_range(),
            Stroke::new(1.0, theme::text_primary()),
        );

        let legend = format!("{}   ·   {}", title, nodes::def(kind).label);
        let legend_width = painter
            .layout_no_wrap(legend.clone(), theme::title_small(), theme::text_primary())
            .size()
            .x;
        painter.text(
            egui::pos2(chart.left(), chart.top() - 20.0),
            Align2::LEFT_BOTTOM,
            legend,
            theme::title_small(),
            theme::text_primary(),
        );
        let mut legend_x = chart.left() + legend_width + 18.0;
        let mut legend_item = |label: String, color: Color32| {
            let width = painter
                .layout_no_wrap(label.clone(), theme::micro(), theme::text_muted())
                .size()
                .x;
            if legend_x + width > rect.right() - 16.0 {
                return;
            }
            painter.circle_filled(egui::pos2(legend_x + 3.0, chart.top() - 25.0), 3.0, color);
            painter.text(
                egui::pos2(legend_x + 10.0, chart.top() - 30.0),
                Align2::LEFT_TOP,
                label,
                theme::micro(),
                theme::text_muted(),
            );
            legend_x += width + 24.0;
        };
        for (index, entry) in entries.iter().enumerate() {
            let color = palette[index % palette.len()];
            match entry {
                AnimEntry::Scalar { .. } => legend_item(entry.label(kind), color),
                AnimEntry::Vector { index: param, .. } => {
                    if entry.id() == channel_id {
                        let base = nodes::def(kind)
                            .params
                            .get(*param)
                            .map(|param| param.label.to_string())
                            .unwrap_or_else(|| "Vector".to_string());
                        for (axis, name) in ["X", "Y", "Z"].iter().enumerate() {
                            legend_item(format!("{base} {name}"), axis_colors[axis]);
                        }
                    } else {
                        legend_item(entry.label(kind), color);
                    }
                }
            }
        }

        // ---- canvas interaction: pick keys, drag keys, drag tangent handles ----
        let canvas = ui.interact(
            chart,
            egui::Id::new(("stream-anim-canvas", id)),
            Sense::click_and_drag(),
        );
        let drag_kind_id = egui::Id::new(("stream-anim-drag-kind", id));
        let drag_pos_id = egui::Id::new(("stream-anim-drag-pos", id));
        if let Some(position) = ui.input(|input| input.pointer.interact_pos()) {
            if canvas.drag_started() || canvas.clicked() {
                let mut grabbed = false;
                if let Some((in_handle, out_handle)) = handles {
                    if in_handle.distance(position) <= 9.0 {
                        ui.data_mut(|data| data.insert_temp(drag_kind_id, 2u8));
                        grabbed = true;
                    } else if out_handle.distance(position) <= 9.0 {
                        ui.data_mut(|data| data.insert_temp(drag_kind_id, 3u8));
                        grabbed = true;
                    }
                }
                if !grabbed {
                    let mut nearest: Option<(f32, u32, f32, Option<usize>)> = None;
                    for entry in &entries {
                        match entry {
                            AnimEntry::Scalar { id, curve } => {
                                for key in &curve.keys {
                                    let distance = egui::pos2(to_x(key.frame), to_y(key.value))
                                        .distance(position);
                                    if distance <= 9.0
                                        && nearest.is_none_or(|(best, _, _, _)| distance < best)
                                    {
                                        nearest = Some((distance, *id, key.frame, None));
                                    }
                                }
                            }
                            AnimEntry::Vector { index, track } => {
                                let id = anim::channel(*index, 0);
                                for (axis, curve) in track.components.iter().enumerate() {
                                    for key in &curve.keys {
                                        let distance = egui::pos2(to_x(key.frame), to_y(key.value))
                                            .distance(position);
                                        if distance <= 9.0
                                            && nearest.is_none_or(|(best, _, _, _)| distance < best)
                                        {
                                            nearest = Some((distance, id, key.frame, Some(axis)));
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some((_, channel, at, axis)) = nearest {
                        channel_id = channel;
                        key_frame = Some(at);
                        if let Some(axis) = axis {
                            vector_axis = axis;
                        }
                        ui.data_mut(|data| data.insert_temp(drag_kind_id, 1u8));
                    } else if canvas.clicked() {
                        let t = ((position.x - chart.left()) / chart.width()).clamp(0.0, 1.0);
                        self.timeline.frame = (range.start + (range.end - range.start) * t).round();
                    }
                }
                ui.data_mut(|data| data.insert_temp(drag_pos_id, position));
            }
            let drag_kind = ui
                .data_mut(|data| data.get_temp::<u8>(drag_kind_id))
                .unwrap_or(0);
            if drag_kind > 0 && canvas.dragged() {
                let last = ui
                    .data_mut(|data| data.get_temp::<egui::Pos2>(drag_pos_id))
                    .unwrap_or(position);
                let delta = position - last;
                if drag_kind == 1 {
                    if let Some(selected) = key_frame
                        && let Some(entry) =
                            entries.iter_mut().find(|entry| entry.id() == channel_id)
                    {
                        match entry {
                            AnimEntry::Scalar { curve, .. } => {
                                if let Some(index) = curve.key_index(selected) {
                                    let key = curve.keys[index];
                                    let new_frame =
                                        (key.frame + delta.x / chart.width() * time_span).round();
                                    let new_value =
                                        key.value - delta.y / chart.height() * value_span;
                                    let moved = if (new_frame - key.frame).abs() > 0.001 {
                                        curve.move_key(key.frame, new_frame)
                                    } else {
                                        true
                                    };
                                    if moved {
                                        key_frame = Some(new_frame);
                                        if curve.set_with(new_frame, new_value, key.interp) {
                                            anim_changed = true;
                                        }
                                    }
                                }
                            }
                            AnimEntry::Vector { track, .. } => {
                                let axis = vector_axis.min(2);
                                let key = track.components[axis]
                                    .keys
                                    .iter()
                                    .find(|key| (key.frame - selected).abs() < 0.01)
                                    .copied();
                                if let Some(key) = key {
                                    let new_frame =
                                        (key.frame + delta.x / chart.width() * time_span).round();
                                    let new_value =
                                        key.value - delta.y / chart.height() * value_span;
                                    let moved = if (new_frame - key.frame).abs() > 0.001 {
                                        track.move_key(key.frame, new_frame)
                                    } else {
                                        true
                                    };
                                    if moved {
                                        key_frame = Some(new_frame);
                                        if track.set_component(new_frame, axis, new_value) {
                                            anim_changed = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else if let Some(selected) = key_frame {
                    // Drag a tangent handle: slope = rise / run from the key.
                    let pointer_frame = range.start
                        + ((position.x - chart.left()) / chart.width()).clamp(0.0, 1.0) * time_span;
                    let pointer_value = min_value
                        + (1.0 - ((position.y - chart.top()) / chart.height()).clamp(0.0, 1.0))
                            * value_span;
                    let incoming = drag_kind == 2;
                    let edited = match entries.iter_mut().find(|entry| entry.id() == channel_id) {
                        Some(AnimEntry::Scalar { curve, .. }) => {
                            drag_tangent(curve, selected, incoming, pointer_frame, pointer_value)
                        }
                        Some(AnimEntry::Vector { track, .. }) => drag_tangent(
                            &mut track.components[vector_axis.min(2)],
                            selected,
                            incoming,
                            pointer_frame,
                            pointer_value,
                        ),
                        None => false,
                    };
                    if edited {
                        anim_changed = true;
                    }
                }
                ui.data_mut(|data| data.insert_temp(drag_pos_id, position));
            }
            if canvas.drag_stopped() {
                ui.data_mut(|data| data.remove::<u8>(drag_kind_id));
            }
        } else if canvas.drag_stopped() {
            ui.data_mut(|data| data.remove::<u8>(drag_kind_id));
        }

        // ---- write edits back ----
        if timeline_changed {
            self.timeline.clamp();
        }
        if anim_changed {
            for entry in &entries {
                match entry {
                    AnimEntry::Scalar { id: channel, curve } => {
                        if curve.is_empty() {
                            anim.remove(channel);
                        } else {
                            anim.insert(*channel, curve.clone());
                        }
                    }
                    AnimEntry::Vector { index, track } => track.write_to(&mut anim, *index),
                }
            }
            if let Some(node) = self.graph.node_mut(id) {
                node.anim = anim;
            }
            self.mutated = true;
        }
        ui.data_mut(|data| {
            data.insert_temp(egui::Id::new(("stream-anim-channel", id)), channel_id);
            match key_frame {
                Some(frame) => {
                    data.insert_temp(egui::Id::new(("stream-anim-key", id)), frame.to_bits());
                }
                None => {
                    data.remove::<u32>(egui::Id::new(("stream-anim-key", id)));
                }
            }
            data.insert_temp(egui::Id::new(("stream-anim-axis", id)), vector_axis as u32);
        });
    }

    // ---- geometry spreadsheet ---------------------------------------------

    fn geometry_spreadsheet(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            path_pill(ui, self.graph, self.selected, 180.0, "obj");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new("Detail view")
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            });
        });

        let mode_bar = egui::Rect::from_min_size(
            ui.available_rect_before_wrap().min,
            Vec2::new(ui.available_width(), 34.0),
        );
        ui.painter()
            .rect_filled(mode_bar, CornerRadius::same(0), theme::bg_surface());
        ui.painter().hline(
            mode_bar.x_range(),
            mode_bar.bottom(),
            Stroke::new(1.0, theme::border_subtle()),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(mode_bar.shrink2(Vec2::new(10.0, 4.0)))
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                for (mode, label) in [
                    (SpreadsheetMode::Points, "Points"),
                    (SpreadsheetMode::Vertices, "Vertices"),
                    (SpreadsheetMode::Edges, "Edges"),
                    (SpreadsheetMode::Primitives, "Primitives"),
                    (SpreadsheetMode::Detail, "Detail"),
                ] {
                    if theme::chip(ui, label, *self.spreadsheet_mode == mode) {
                        *self.spreadsheet_mode = mode;
                    }
                }
                ui.add_space(8.0);
                let selected_label = self
                    .selected
                    .and_then(|id| self.graph.node(id))
                    .map(|node| node.title.clone())
                    .unwrap_or_else(|| "Display geometry".to_string());
                ui.label(
                    RichText::new(selected_label)
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            },
        );
        ui.allocate_rect(mode_bar, Sense::hover());

        let geometry = self
            .selected
            .and_then(|id| self.graph.evaluate_node(id))
            .or_else(|| self.geometry.clone());
        let Some(geometry) = geometry else {
            empty_state(
                ui,
                "No Geometry",
                "Select an operator with display geometry",
            );
            return;
        };
        if geometry.is_empty() {
            empty_state(
                ui,
                "No Geometry",
                "The selected operator produced no points",
            );
            return;
        }

        match *self.spreadsheet_mode {
            SpreadsheetMode::Points => points_table(ui, &geometry),
            SpreadsheetMode::Vertices => vertices_table(ui, &geometry),
            SpreadsheetMode::Edges => edges_table(ui, &geometry),
            SpreadsheetMode::Primitives => primitives_table(ui, &geometry),
            SpreadsheetMode::Detail => detail_view(ui, &geometry),
        }
    }

    // ---- other views -------------------------------------------------------

    fn composite_view(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            path_pill(ui, self.graph, self.selected, 160.0, "img");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new("Composite")
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            });
        });
        empty_state(
            ui,
            "No Composite Selected",
            "Composite operators are not available in this SOP build",
        );
    }

    fn motion_fx_view(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            path_pill(ui, self.graph, self.selected, 160.0, "obj");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new("Motion FX")
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            });
        });
        empty_state(
            ui,
            "No Motion FX Selected",
            "Simulation operators are not available in this SOP build",
        );
    }

    // ---- tree view ---------------------------------------------------------

    fn tree_view(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            path_pill(ui, self.graph, self.selected, 190.0, "obj");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} objects", self.graph.nodes().len()))
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            });
        });

        let mut mutated = false;
        egui::ScrollArea::vertical()
            .id_salt("tree-view-scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        let (row, response) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 27.0),
                            Sense::click(),
                        );
                        if response.hovered() {
                            ui.painter().rect_filled(
                                row,
                                CornerRadius::same(theme::SHAPE_S),
                                theme::bg_hover(),
                            );
                        }
                        icons::paint(
                            ui.painter(),
                            egui::Rect::from_center_size(
                                row.left_center() + Vec2::new(12.0, 0.0),
                                Vec2::splat(15.0),
                            ),
                            Icon::Globe,
                            theme::accent(),
                        );
                        ui.painter().text(
                            egui::pos2(row.left() + 26.0, row.center().y),
                            Align2::LEFT_CENTER,
                            "/obj",
                            theme::medium(11.5),
                            theme::text_primary(),
                        );
                        ui.painter().text(
                            egui::pos2(row.right() - 10.0, row.center().y),
                            Align2::RIGHT_CENTER,
                            "SOP",
                            theme::micro(),
                            theme::text_muted(),
                        );
                        if response.clicked() {
                            *self.selected = None;
                        }
                        ui.add_space(4.0);
                        let nodes = self.graph.nodes();
                        for id in nodes {
                            let Some(node) = self.graph.node(id) else {
                                continue;
                            };
                            let title = node.title.clone();
                            let kind = node.kind;
                            let category = nodes::def(kind).category;
                            let is_selected = *self.selected == Some(id);
                            let is_display = self.graph.display == Some(id);
                            let (row, response) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), 26.0),
                                Sense::click(),
                            );
                            if is_selected {
                                ui.painter().rect_filled(
                                    row,
                                    CornerRadius::same(theme::SHAPE_S),
                                    theme::accent_faint(),
                                );
                            } else if response.hovered() {
                                ui.painter().rect_filled(
                                    row,
                                    CornerRadius::same(theme::SHAPE_S),
                                    theme::bg_hover(),
                                );
                            }
                            icons::paint(
                                ui.painter(),
                                egui::Rect::from_center_size(
                                    row.left_center() + Vec2::new(27.0, 0.0),
                                    Vec2::splat(14.0),
                                ),
                                shelf::node_icon(kind),
                                theme::category_accent(category),
                            );
                            ui.painter().text(
                                egui::pos2(row.left() + 40.0, row.center().y),
                                Align2::LEFT_CENTER,
                                &title,
                                theme::body_small(),
                                if is_selected {
                                    theme::text_primary()
                                } else {
                                    theme::text_muted()
                                },
                            );
                            if is_display {
                                let flag = egui::Rect::from_center_size(
                                    row.right_center() - Vec2::new(10.0, 0.0),
                                    Vec2::splat(7.0),
                                );
                                ui.painter().rect_filled(
                                    flag,
                                    CornerRadius::same(2),
                                    theme::accent(),
                                );
                            }
                            if response.clicked() {
                                *self.selected = Some(id);
                            }
                            if response.double_clicked() {
                                self.graph.set_display(Some(id));
                                mutated = true;
                            }
                        }
                        if self.graph.nodes().is_empty() {
                            ui.add_space(24.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("Empty Network")
                                        .font(theme::title_small())
                                        .color(theme::text_muted().gamma_multiply(0.7)),
                                );
                                ui.label(
                                    RichText::new("Press Tab to Add Nodes")
                                        .font(theme::body_small())
                                        .color(theme::text_muted().gamma_multiply(0.5)),
                                );
                            });
                        }
                    });
            });
        self.mutated |= mutated;
    }

    // ---- bundles -----------------------------------------------------------

    fn bundles_pane(&mut self, ui: &mut egui::Ui) {
        let state_key = egui::Id::new("bundles-panel-state");
        let mut state = ui
            .data(|data| data.get_temp::<BundlePanelState>(state_key))
            .unwrap_or_default();
        let selected_node = *self.selected;
        let selected_title = selected_node
            .and_then(|id| self.graph.node(id))
            .map(|node| node.title.clone());
        let bundles: Vec<(
            String,
            String,
            Vec<String>,
            Vec<(NodeId, String)>,
            Vec<String>,
        )> = self
            .graph
            .bundles
            .iter()
            .map(|bundle| {
                let members: Vec<(NodeId, String)> = self
                    .graph
                    .bundle_members(&bundle.name)
                    .into_iter()
                    .filter_map(|id| self.graph.node(id).map(|node| (id, node.title.clone())))
                    .collect();
                (
                    bundle.name.clone(),
                    bundle.pattern.clone(),
                    bundle.nodes.clone(),
                    members,
                    self.graph.bundle_member_titles(&bundle.name),
                )
            })
            .collect();
        if !state.selected.is_empty() && !bundles.iter().any(|(name, ..)| *name == state.selected) {
            state.selected.clear();
        }

        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("Bundles")
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{} bundle{}",
                        bundles.len(),
                        if bundles.len() == 1 { "" } else { "s" }
                    ))
                    .font(theme::body_small())
                    .color(theme::text_muted()),
                );
            });
        });

        let mut add_action: Option<(String, String, Vec<String>)> = None;
        let mut pattern_action: Option<(String, String)> = None;
        let mut remove_action: Option<String> = None;
        let mut select_node: Option<NodeId> = None;

        egui::ScrollArea::vertical()
            .id_salt("bundles-panel-scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("NEW BUNDLE")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Name")
                                    .font(theme::body_small())
                                    .color(theme::text_secondary()),
                            );
                            ui::text_input_sized(ui, &mut state.new_name, "lights", 150.0, false);
                        });
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Pattern")
                                    .font(theme::body_small())
                                    .color(theme::text_secondary()),
                            );
                            ui::text_input_sized(
                                ui,
                                &mut state.new_pattern,
                                "type:Grid, box*, !Box2",
                                190.0,
                                false,
                            );
                        });
                        ui.horizontal(|ui| {
                            let can_add = !state.new_name.trim().is_empty();
                            if ui
                                .add_enabled(can_add, egui::Button::new("Add bundle"))
                                .clicked()
                            {
                                add_action = Some((
                                    state.new_name.trim().to_string(),
                                    state.new_pattern.clone(),
                                    Vec::new(),
                                ));
                            }
                            if ui
                                .add_enabled(selected_node.is_some(), egui::Button::new("From selected"))
                                .clicked()
                                && let (Some(id), Some(title)) = (selected_node, selected_title.as_ref())
                            {
                                let name = if state.new_name.trim().is_empty() {
                                    title.clone()
                                } else {
                                    state.new_name.trim().to_string()
                                };
                                add_action = Some((name, String::new(), vec![title.clone()]));
                                let _ = id;
                            }
                        });
                        ui.label(
                            RichText::new("Patterns match node names and types: * and ? wildcards, ! to exclude, type: / name: prefixes. Separate tokens with commas or spaces.")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                        if !state.message.is_empty() {
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(&state.message)
                                    .font(theme::body_small())
                                    .color(theme::accent()),
                            );
                        }
                        if bundles.is_empty() {
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("No bundles yet. Create one from a pattern or the selected node.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                    });

                for (name, pattern, explicit, members, member_titles) in &bundles {
                    let is_selected = state.selected == *name;
                    egui::Frame::new()
                        .inner_margin(Margin::symmetric(12, 8))
                        .fill(if is_selected {
                            theme::accent_faint()
                        } else {
                            Color32::TRANSPARENT
                        })
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .selectable_label(
                                        is_selected,
                                        RichText::new(name).font(theme::medium(12.0)),
                                    )
                                    .clicked()
                                {
                                    state.selected = name.clone();
                                    state.edit_pattern = pattern.clone();
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "{} member{}",
                                        members.len(),
                                        if members.len() == 1 { "" } else { "s" }
                                    ))
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                                );
                            });
                            if pattern.is_empty() {
                                ui.label(
                                    RichText::new("explicit nodes only")
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                );
                            } else {
                                ui.label(
                                    RichText::new(format!("pattern: {pattern}"))
                                        .font(theme::mono(10.5))
                                        .color(theme::text_secondary()),
                                );
                            }
                            if is_selected {
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Pattern")
                                            .font(theme::body_small())
                                            .color(theme::text_secondary()),
                                    );
                                    ui::text_input_sized(
                                        ui,
                                        &mut state.edit_pattern,
                                        "",
                                        170.0,
                                        false,
                                    );
                                    if ui.button("Apply pattern").clicked() {
                                        pattern_action =
                                            Some((name.clone(), state.edit_pattern.clone()));
                                    }
                                });
                                ui.add_space(3.0);
                                if members.is_empty() {
                                    ui.label(
                                        RichText::new("No nodes match this bundle.")
                                            .font(theme::body_small())
                                            .color(theme::text_muted()),
                                    );
                                } else {
                                    ui.horizontal_wrapped(|ui| {
                                        for (id, title) in members {
                                            let is_primary = selected_node == Some(*id);
                                            if ui
                                                .selectable_label(
                                                    is_primary,
                                                    RichText::new(title).font(theme::body_small()),
                                                )
                                                .clicked()
                                            {
                                                select_node = Some(*id);
                                            }
                                        }
                                    });
                                }
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if ui.button("Select first member").clicked()
                                        && let Some((id, _)) = members.first()
                                    {
                                        select_node = Some(*id);
                                    }
                                    if ui.button("Delete bundle").clicked() {
                                        remove_action = Some(name.clone());
                                    }
                                });
                                let _ = explicit;
                                let _ = member_titles;
                            }
                        });
                    ui::separator(ui);
                }
            });

        if let Some((name, pattern, nodes)) = add_action {
            let count = self.graph.bundle_members(&name).len();
            let _ = count;
            if self.graph.set_bundle(&name, &pattern, nodes) {
                let members = self.graph.bundle_member_titles(&name);
                state.selected = name.clone();
                state.edit_pattern = pattern.clone();
                state.new_name.clear();
                state.new_pattern.clear();
                state.message = format!("Bundle {name}: {} member(s)", members.len());
                self.mutated = true;
            }
        }
        if let Some((name, pattern)) = pattern_action {
            let explicit = self
                .graph
                .bundle(&name)
                .map(|bundle| bundle.nodes.clone())
                .unwrap_or_default();
            if self.graph.set_bundle(&name, &pattern, explicit) {
                let members = self.graph.bundle_member_titles(&name);
                state.edit_pattern = pattern.clone();
                state.message = format!("Bundle {name}: {} member(s)", members.len());
                self.mutated = true;
            }
        }
        if let Some(name) = remove_action {
            if self.graph.remove_bundle(&name) {
                if state.selected == name {
                    state.selected.clear();
                }
                state.message = format!("Removed bundle {name}");
                self.mutated = true;
            }
        }
        if let Some(id) = select_node {
            *self.selected = Some(id);
        }
        ui.data_mut(|data| data.insert_temp(state_key, state));
    }

    // ---- material palette --------------------------------------------------

    fn material_palette(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            disabled_icon(ui, Icon::ChevronLeft, "Back");
            disabled_icon(ui, Icon::ChevronRight, "Forward");
            path_pill(ui, self.graph, self.selected, 190.0, "mat");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new("Materials")
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            });
        });

        let materials: [(&str, [f32; 3]); 8] = [
            ("Slate", [0.23, 0.25, 0.30]),
            ("Pearl", [0.80, 0.81, 0.83]),
            ("Steel", [0.40, 0.48, 0.58]),
            ("Clay", [0.62, 0.35, 0.26]),
            ("Jade", [0.19, 0.53, 0.42]),
            ("Amber", [0.84, 0.55, 0.18]),
            ("Coral", [0.86, 0.33, 0.35]),
            ("Blue", [0.18, 0.46, 0.91]),
        ];
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("material-scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Material Palette")
                                .font(theme::title_small())
                                .color(theme::text_primary()),
                        );
                        ui.label(
                            RichText::new("Click a material to add a Color SOP")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                            for (name, color) in materials {
                                let (rect, response) =
                                    ui.allocate_exact_size(Vec2::new(88.0, 98.0), Sense::click());
                                let hovered = response.hovered();
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(theme::SHAPE_M),
                                    if hovered {
                                        theme::bg_raised()
                                    } else {
                                        theme::bg_canvas()
                                    },
                                );
                                let swatch = egui::Rect::from_center_size(
                                    egui::pos2(rect.center().x, rect.top() + 37.0),
                                    Vec2::splat(44.0),
                                );
                                let color32 = color32(color);
                                ui.painter().circle_filled(swatch.center(), 21.0, color32);
                                ui.painter().circle_filled(
                                    swatch.center() - Vec2::new(6.0, 7.0),
                                    5.0,
                                    theme::alpha(theme::on_accent(), 35),
                                );
                                ui.painter().text(
                                    egui::pos2(rect.center().x, rect.bottom() - 23.0),
                                    Align2::CENTER_CENTER,
                                    name,
                                    theme::body_small(),
                                    theme::text_primary(),
                                );
                                ui.painter().text(
                                    egui::pos2(rect.center().x, rect.bottom() - 10.0),
                                    Align2::CENTER_CENTER,
                                    "Color SOP",
                                    theme::micro(),
                                    theme::text_muted(),
                                );
                                if response.clicked() {
                                    clicked = Some((name, color));
                                }
                            }
                        });
                    });
            });

        if let Some((name, color)) = clicked {
            let id = create_sop(self.graph, self.selected, NodeKind::Color, None);
            let title = self
                .graph
                .unique_title(&format!("mat_{}", name.to_lowercase()));
            if let Some(node) = self.graph.node_mut(id) {
                node.title = title;
                node.params = nodes::Values(vec![
                    Value::Color(glam::Vec3::new(color[0], color[1], color[2])),
                    Value::Color(glam::Vec3::new(color[0], color[1], color[2])),
                    Value::Enum(1),
                    Value::Enum(1),
                ]);
            }
            self.graph.set_display(Some(id));
            self.graph.touch(id);
            self.set_feedback(format!("Applied {name} material"));
            self.mutated = true;
        }
    }
}

/// A selected heightfield node previews its own grid with height-based
/// shading, even while another node is the display node.
fn heightfield_preview(
    graph: &mut Graph,
    selected: Option<crate::graph::NodeId>,
    current: Option<Arc<Geometry>>,
) -> Option<Arc<Geometry>> {
    let Some(id) = selected else {
        return current;
    };
    if graph.display == Some(id) {
        return current;
    }
    let Some(kind) = graph.node(id).map(|node| node.kind) else {
        return current;
    };
    if !kind.is_heightfield() {
        return current;
    }
    match graph.evaluate_node(id) {
        Some(geometry) if geometry.heightfield.is_some() && !geometry.is_empty() => Some(geometry),
        _ => current,
    }
}

/// Cameras and lights are guides, not display geometry. Compose their gizmos
/// alongside the displayed model so adding one never hides it, and omit the
/// active camera while looking through its own lens.
///
/// The composed geometry is cached: it is rebuilt only when the graph's
/// evaluation epoch, the displayed geometry, the active camera or the frame
/// changes. Idle and camera orbit frames get the same `Arc` back, so the
/// viewport reuses its mesh buffers.
#[derive(Default)]
pub(crate) struct SceneGeometryCache {
    key: Option<SceneGeometryKey>,
    geometry: Option<Arc<Geometry>>,
    /// Diagnostic counters: rebuilds and reuse.
    pub(crate) builds: u64,
    pub(crate) hits: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SceneGeometryKey {
    epoch: u64,
    display: Option<NodeId>,
    active_camera: Option<NodeId>,
    frame: u32,
    display_ptr: usize,
}

impl SceneGeometryCache {
    pub(crate) fn resolve(
        &mut self,
        graph: &Graph,
        display: Option<Arc<Geometry>>,
        frame: f32,
    ) -> Option<Arc<Geometry>> {
        let key = SceneGeometryKey {
            epoch: graph.epoch(),
            display: graph.display,
            active_camera: graph.active_camera,
            frame: frame.to_bits(),
            display_ptr: display
                .as_ref()
                .map_or(0, |geometry| Arc::as_ptr(geometry) as usize),
        };
        if self.key == Some(key) {
            self.hits += 1;
            return self.geometry.clone();
        }
        let mut has_gizmos = false;
        for id in graph.nodes() {
            if graph.display == Some(id) {
                continue;
            }
            let Some(node) = graph.node(id) else {
                continue;
            };
            if !node.kind.is_scene_object() {
                continue;
            }
            if (node.kind == NodeKind::Camera || node.kind == NodeKind::ObjCam)
                && graph.active_camera == Some(id)
            {
                continue;
            }
            has_gizmos = true;
            break;
        }
        let geometry = if !has_gizmos {
            // No gizmos: reuse the evaluated display geometry as-is, with no
            // copy of the mesh at all.
            display
        } else {
            let mut scene = display.as_deref().cloned().unwrap_or_default();
            for id in graph.nodes() {
                if graph.display == Some(id) {
                    continue;
                }
                let Some(node) = graph.node(id) else {
                    continue;
                };
                if !node.kind.is_scene_object() {
                    continue;
                }
                if (node.kind == NodeKind::Camera || node.kind == NodeKind::ObjCam)
                    && graph.active_camera == Some(id)
                {
                    continue;
                }
                scene.append(&nodes::evaluate(node.kind, &[], &node.resolved(frame)));
            }
            (!scene.is_empty()).then(|| Arc::new(scene))
        };
        self.builds += 1;
        self.key = Some(key);
        self.geometry = geometry.clone();
        geometry
    }
}

// ---- DOP network -----------------------------------------------------------

impl PaneViewer<'_> {
    /// The DOP pane: play, pause and step, the object list of the last cook,
    /// and each microsolver in chain order with only its own parameters.
    fn dop_network(&mut self, ui: &mut egui::Ui) {
        let frame = self.frame();
        let selected = *self.selected;
        let is_dop = selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::DopNetwork);
        let chain: Vec<(&'static str, &'static [usize])> = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::DopNetwork)
            .map(|node| {
                dop::Network::from_values(&node.params)
                    .solvers
                    .iter()
                    .map(|solver| (solver.name(), solver.params()))
                    .collect()
            })
            .unwrap_or_default();
        let setting = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::DopNetwork)
            .map(|node| {
                let network = dop::Network::from_values(&node.params);
                (
                    node.title.clone(),
                    network.kind.label(),
                    network.cache.clone(),
                    network.resume,
                )
            });

        let mut playing = *self.playing;
        let mut step = false;
        pane_toolbar(ui, |ui| {
            let icon = if playing {
                theme::TransportIcon::Pause
            } else {
                theme::TransportIcon::Play
            };
            if theme::transport(ui, icon, true).clicked() {
                playing = !playing;
            }
            if theme::transport(ui, theme::TransportIcon::StepForward, false).clicked() {
                step = true;
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("frame {frame:.0}"))
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some((title, kind, cache, resume)) = &setting {
                    let label = if *resume {
                        format!("{title} · {kind} · resuming from {cache}")
                    } else {
                        format!("{title} · {kind}")
                    };
                    ui.label(
                        RichText::new(label)
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                }
            });
        });
        *self.playing = playing;
        if step {
            self.timeline.step(1.0);
            self.graph.set_frame(self.timeline.frame);
            self.mutated = true;
        }

        let state = dop::last_state();
        let error = dop::last_error();
        let mut changed = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Objects");
                    let count = state.as_ref().map(|state| state.objects.len()).unwrap_or(0);
                    ui.label(
                        RichText::new(format!("{count}"))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if let Some(error) = &error {
                    ui.label(
                        RichText::new(error)
                            .font(theme::body_small())
                            .color(theme::down()),
                    );
                }
                match &state {
                    Some(state) if !state.objects.is_empty() => object_table(ui, state),
                    Some(_) => {
                        ui.label(
                            RichText::new("The network cooked with no objects.")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                    }
                    None => empty_state(
                        ui,
                        "DOP Network",
                        "Cook a DOP Network operator to list its objects.",
                    ),
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Microsolvers");
                    ui.label(
                        RichText::new("in order")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if !is_dop {
                    ui.label(
                        RichText::new("Select a DOP Network operator to edit its chain.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    return;
                }
                for (name, params) in &chain {
                    ui.add_space(6.0);
                    theme::overline(ui, name);
                    if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                        changed |= nodes::params_ui_subset(
                            ui,
                            NodeKind::DopNetwork,
                            &mut node.params,
                            &mut node.anim,
                            frame,
                            Some(params),
                        );
                    }
                    if *name == "VEX Microsolver" {
                        let (line, color) = match dop::last_vex_error() {
                            Some((step, message)) => {
                                (format!("step {step}: {message}"), theme::down())
                            }
                            None => ("No error".to_string(), theme::text_muted()),
                        };
                        ui.label(RichText::new(line).font(theme::body_small()).color(color));
                    }
                }
                if chain.is_empty() {
                    ui.label(
                        RichText::new(
                            "No microsolver is on. Turn on Gravity, Ripple, Wire or Rigid Body.",
                        )
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                    );
                }
            });
        if changed {
            self.mutated = true;
        }
    }
}

impl PaneViewer<'_> {
    /// The POP pane: play, pause and step, the particle count and table, and
    /// each POP node in chain order with only its own parameters.
    fn pop_network(&mut self, ui: &mut egui::Ui) {
        let frame = self.frame();
        let selected = *self.selected;
        let is_pop = selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::PopNetwork);
        let chain: Vec<(&'static str, &'static [usize])> = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::PopNetwork)
            .map(|node| {
                pop::Network::from_values(&node.params)
                    .nodes
                    .iter()
                    .map(|link| (link.name(), link.params()))
                    .collect()
            })
            .unwrap_or_default();
        let setting = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::PopNetwork)
            .map(|node| {
                let network = pop::Network::from_values(&node.params);
                (
                    node.title.clone(),
                    network.name.clone(),
                    network.cache.clone(),
                    network.resume,
                )
            });

        let mut playing = *self.playing;
        let mut step = false;
        pane_toolbar(ui, |ui| {
            let icon = if playing {
                theme::TransportIcon::Pause
            } else {
                theme::TransportIcon::Play
            };
            if theme::transport(ui, icon, true).clicked() {
                playing = !playing;
            }
            if theme::transport(ui, theme::TransportIcon::StepForward, false).clicked() {
                step = true;
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("frame {frame:.0}"))
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some((title, name, cache, resume)) = &setting {
                    let label = if *resume {
                        format!("{title} · resuming from {cache}")
                    } else if name != title {
                        format!("{title} · {name}")
                    } else {
                        title.clone()
                    };
                    ui.label(
                        RichText::new(label)
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                }
            });
        });
        *self.playing = playing;
        if step {
            self.timeline.step(1.0);
            self.graph.set_frame(self.timeline.frame);
            self.mutated = true;
        }

        let state = pop::last_state();
        let error = pop::last_error();
        let mut changed = false;
        let wide_vop =
            is_pop && chain.iter().any(|(name, _)| *name == "VOP") && ui.available_width() > 900.0;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                if wide_vop {
                    ui.columns(2, |cols| {
                        self.pop_left_ui(
                            &mut cols[0],
                            &state,
                            &error,
                            &chain,
                            selected,
                            is_pop,
                            frame,
                            &mut changed,
                            true,
                        );
                        self.pop_vop_section(&mut cols[1], selected, &mut changed);
                    });
                    return;
                }
                self.pop_left_ui(
                    ui,
                    &state,
                    &error,
                    &chain,
                    selected,
                    is_pop,
                    frame,
                    &mut changed,
                    false,
                );
            });
        if changed {
            self.mutated = true;
        }
    }

    /// The left part of the POP pane: the particle table and every chain node
    /// with its own parameters. On a wide POP pane with a VOP node, the VOP
    /// graph editor moves to the right column.
    #[allow(clippy::too_many_arguments)]
    fn pop_left_ui(
        &mut self,
        ui: &mut egui::Ui,
        state: &Option<pop::PopState>,
        error: &Option<String>,
        chain: &[(&'static str, &'static [usize])],
        selected: Option<NodeId>,
        is_pop: bool,
        frame: f32,
        changed: &mut bool,
        skip_vop_editor: bool,
    ) {
        if is_pop && let Some(node) = selected.and_then(|id| self.graph.node(id)) {
            let active: Vec<&str> = chain
                .iter()
                .filter(|(_, params)| {
                    params
                        .first()
                        .and_then(|index| node.params.0.get(*index))
                        .is_some_and(|value| matches!(value, Value::Bool(true)))
                })
                .map(|(name, _)| *name)
                .collect();
            if !active.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    theme::overline(ui, "Active");
                    ui.label(
                        RichText::new(active.join(" → "))
                            .font(theme::body_small())
                            .color(theme::text_primary()),
                    );
                });
            }
        }
        ui.horizontal(|ui| {
            theme::overline(ui, "Particles");
            let count = state
                .as_ref()
                .map(|state| state.particles.len())
                .unwrap_or(0);
            ui.label(
                RichText::new(format!("{count}"))
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
        });
        if let Some(error) = error {
            ui.label(
                RichText::new(error)
                    .font(theme::body_small())
                    .color(theme::down()),
            );
        }
        match state {
            Some(state) if !state.particles.is_empty() => particle_table(ui, state),
            Some(_) => {
                ui.label(
                    RichText::new("The network cooked with no particles.")
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            }
            None => empty_state(
                ui,
                "POP Network",
                "Cook a POP Network operator to list its particles.",
            ),
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            theme::overline(ui, "POP chain");
            ui.label(
                RichText::new("in order")
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
        });
        if !is_pop {
            ui.label(
                RichText::new("Select a POP Network operator to edit its chain.")
                    .font(theme::body_small())
                    .color(theme::text_muted()),
            );
            return;
        }
        let mut add_node: Option<usize> = None;
        ui.horizontal(|ui| {
            theme::overline(ui, "Add node");
            let options: Vec<&str> = pop::LIBRARY.iter().map(|(label, _)| *label).collect();
            let id = egui::Id::unique("pop-add-node-sel");
            let mut chosen = ui
                .data(|data| data.get_temp::<usize>(id))
                .unwrap_or(0)
                .min(options.len().saturating_sub(1));
            let width = (ui.available_width() - 6.0).clamp(120.0, 220.0);
            if ui::select(ui, "pop-add-node", &mut chosen, &options, width) {
                add_node = Some(pop::LIBRARY[chosen].1);
            }
        });
        if let Some(on_param) = add_node {
            if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                if let Some(slot) = node.params.0.get_mut(on_param) {
                    *slot = Value::Bool(true);
                    *changed = true;
                }
            }
        }
        for (name, params) in chain {
            ui.add_space(6.0);
            theme::overline(ui, name);
            let shown = if *name == "VOP" {
                &pop::VOP_UI_PARAMS[..]
            } else {
                *params
            };
            if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                *changed |= nodes::params_ui_subset(
                    ui,
                    NodeKind::PopNetwork,
                    &mut node.params,
                    &mut node.anim,
                    frame,
                    Some(shown),
                );
            }
        }
        if chain.is_empty() {
            ui.label(
                RichText::new("No POP node is on. Turn on Birth, Emit velocity, Force or Age.")
                    .font(theme::body_small())
                    .color(theme::text_muted()),
            );
        }
        if !skip_vop_editor && chain.iter().any(|(name, _)| *name == "VOP") {
            self.pop_vop_section(ui, selected, changed);
        }
    }

    /// The VOP network editor inside the POP chain.
    fn pop_vop_section(&mut self, ui: &mut egui::Ui, selected: Option<NodeId>, changed: &mut bool) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            theme::overline(ui, "VOP network");
            ui.label(
                RichText::new("graph inside the POP chain")
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
        });
        let text = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::PopNetwork)
            .map(|node| node.params.string(pop::P_VOP_GRAPH).to_string())
            .unwrap_or_default();
        let (mut graph, parse_error) = match pop_vop::Graph::parse(&text) {
            Ok(graph) => (graph, None),
            Err(error) => (pop_vop::Graph::default_graph(), Some(error)),
        };
        if let Some(error) = &parse_error {
            ui.label(
                RichText::new(error)
                    .font(theme::body_small())
                    .color(theme::down()),
            );
        }
        let before = graph.clone();
        let mut vop_selected = *self.vop_selected;
        pop_vop_editor(ui, &mut graph, &mut vop_selected);
        *self.vop_selected = vop_selected;
        if graph != before {
            if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                if let Some(nodes::Value::Text(text)) = node.params.0.get_mut(pop::P_VOP_GRAPH) {
                    *text = graph.to_text();
                    *changed = true;
                }
            }
        }
    }
}

impl PaneViewer<'_> {
    /// The FEM pane: play, pause and step, the tet and pin counts, the node
    /// table, and each FEM node in chain order with only its own parameters.
    fn fem_network(&mut self, ui: &mut egui::Ui) {
        let frame = self.frame();
        let selected = *self.selected;
        let is_fem = selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::FemNetwork);
        let chain: Vec<(&'static str, &'static [usize])> = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::FemNetwork)
            .map(|node| {
                fem::Network::from_values(&node.params)
                    .nodes
                    .iter()
                    .map(|link| (link.name(), link.params()))
                    .collect()
            })
            .unwrap_or_default();
        let setting = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::FemNetwork)
            .map(|node| {
                let network = fem::Network::from_values(&node.params);
                (node.title.clone(), network.cache.clone(), network.resume)
            });

        let mut playing = *self.playing;
        let mut step = false;
        pane_toolbar(ui, |ui| {
            let icon = if playing {
                theme::TransportIcon::Pause
            } else {
                theme::TransportIcon::Play
            };
            if theme::transport(ui, icon, true).clicked() {
                playing = !playing;
            }
            if theme::transport(ui, theme::TransportIcon::StepForward, false).clicked() {
                step = true;
            }
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("frame {frame:.0}"))
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some((title, cache, resume)) = &setting {
                    let label = if *resume {
                        format!("{title} · resuming from {cache}")
                    } else {
                        title.clone()
                    };
                    ui.label(
                        RichText::new(label)
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                }
            });
        });
        *self.playing = playing;
        if step {
            self.timeline.step(1.0);
            self.graph.set_frame(self.timeline.frame);
            self.mutated = true;
        }

        let state = fem::last_state();
        let error = fem::last_error();
        let mut changed = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Tetrahedra");
                    let tets = state.as_ref().map(fem::FemState::tet_count).unwrap_or(0);
                    let nodes = state.as_ref().map(fem::FemState::node_count).unwrap_or(0);
                    let pinned = state.as_ref().map(fem::FemState::pinned_count).unwrap_or(0);
                    let substeps = state.as_ref().map(|state| state.substeps).unwrap_or(0);
                    ui.label(
                        RichText::new(format!(
                            "{tets} tets · {nodes} nodes · {pinned} pinned · {substeps} substeps"
                        ))
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                    );
                });
                if let Some(error) = &error {
                    ui.label(
                        RichText::new(error)
                            .font(theme::body_small())
                            .color(theme::down()),
                    );
                }
                match &state {
                    Some(state) if !state.bodies.is_empty() => tet_table(ui, state),
                    Some(_) => {
                        ui.label(
                            RichText::new("The network cooked with no bodies.")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                    }
                    None => empty_state(
                        ui,
                        "FEM Network",
                        "Cook a FEM Network operator to list its bodies.",
                    ),
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "FEM chain");
                    ui.label(
                        RichText::new("in order")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if !is_fem {
                    ui.label(
                        RichText::new("Select a FEM Network operator to edit its chain.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    return;
                }
                for (name, params) in &chain {
                    ui.add_space(6.0);
                    theme::overline(ui, name);
                    if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                        changed |= nodes::params_ui_subset(
                            ui,
                            NodeKind::FemNetwork,
                            &mut node.params,
                            &mut node.anim,
                            frame,
                            Some(params),
                        );
                    }
                }
                if chain.is_empty() {
                    ui.label(
                        RichText::new(
                            "No FEM node is on. Turn on Tetrahedralize, Gravity, Elastic or Integrate.",
                        )
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                    );
                }
            });
        if changed {
            self.mutated = true;
        }
    }
}

const VOP_NODE_W: f32 = 150.0;
const VOP_NODE_HEAD: f32 = 34.0;
const VOP_NODE_ROW: f32 = 15.0;
/// Node moves snap to this graph-space step.
const VOP_SNAP_STEP: f32 = 10.0;
/// Alignment guides pull a moved node within this many screen pixels.
const VOP_ALIGN_PX: f32 = 6.0;
const VOP_HISTORY_LIMIT: usize = 64;

fn vop_node_height(inputs: usize) -> f32 {
    VOP_NODE_HEAD + inputs as f32 * VOP_NODE_ROW + 8.0
}

/// Drag state for one VOP canvas. `mode`: 0 pan, 1 move nodes, 2 box select.
#[derive(Clone)]
struct VopCanvasDrag {
    mode: u8,
    start: [f32; 2],
    pan: [f32; 2],
    positions: Vec<(u32, [f32; 2])>,
    box_start: [f32; 2],
    /// The node under the pointer when the drag started.
    anchor: u32,
}

/// Alignment lines for one node drag, in graph space.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct VopGuides {
    x: Option<f32>,
    y: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct VopMoveResult {
    positions: Vec<(u32, [f32; 2])>,
    guides: VopGuides,
}

#[derive(Clone)]
struct VopSnapshot {
    graph: vop::Graph,
    selected: u32,
    selected_many: Vec<u32>,
}

/// Undo and redo snapshots for one VOP canvas. The app keeps one map so a new
/// or loaded scene can clear every canvas history at once.
#[derive(Clone, Default)]
struct BundlePanelState {
    new_name: String,
    new_pattern: String,
    selected: String,
    edit_pattern: String,
    message: String,
}

#[derive(Clone, Default)]
pub(crate) struct VopHistory {
    undo: Vec<VopSnapshot>,
    redo: Vec<VopSnapshot>,
}

fn vop_record_undo(
    histories: &mut HashMap<String, VopHistory>,
    canvas: &str,
    snapshot: VopSnapshot,
) {
    let history = histories.entry(canvas.to_string()).or_default();
    history.undo.push(snapshot);
    if history.undo.len() > VOP_HISTORY_LIMIT {
        history.undo.remove(0);
    }
    history.redo.clear();
}

fn vop_push_undo(
    histories: &mut HashMap<String, VopHistory>,
    canvas: &str,
    graph: &vop::Graph,
    selected: u32,
    selected_many: &[u32],
) {
    vop_record_undo(
        histories,
        canvas,
        VopSnapshot {
            graph: graph.clone(),
            selected,
            selected_many: selected_many.to_vec(),
        },
    );
}

/// Move the dragged nodes by `raw_delta` in graph units: snap the anchor node
/// to the 10-unit grid, pull it to a nearby edge or centre of another node
/// (within `tolerance` graph units) and keep the other dragged nodes at the
/// same offset. Returns the new positions and the guide lines to draw.
fn vop_snapped_positions(
    graph: &vop::Graph,
    dragged: &[(u32, [f32; 2])],
    anchor: u32,
    raw_delta: [f32; 2],
    tolerance: f32,
) -> VopMoveResult {
    let Some(&(_anchor_id, start)) = dragged
        .iter()
        .find(|(id, _)| *id == anchor)
        .or_else(|| dragged.first())
    else {
        return VopMoveResult::default();
    };
    let mut target = [
        ((start[0] + raw_delta[0]).max(0.0) / VOP_SNAP_STEP).round() * VOP_SNAP_STEP,
        ((start[1] + raw_delta[1]).max(0.0) / VOP_SNAP_STEP).round() * VOP_SNAP_STEP,
    ];
    let dragged_ids: Vec<u32> = dragged.iter().map(|(id, _)| *id).collect();
    let mut x_edges: Vec<(f32, f32)> = Vec::new();
    let mut y_edges: Vec<(f32, f32)> = Vec::new();
    for node in &graph.nodes {
        if dragged_ids.contains(&node.id) {
            continue;
        }
        for offset in [0.0, VOP_NODE_W * 0.5, VOP_NODE_W] {
            x_edges.push((node.pos[0] + offset, offset));
        }
        let height = vop_node_height(node.inputs.len());
        for offset in [0.0, height * 0.5, height] {
            y_edges.push((node.pos[1] + offset, offset));
        }
    }
    let mut guides = VopGuides::default();
    let mut best_x: Option<(f32, f32)> = None;
    for &(other, offset) in &x_edges {
        let diff = other - (target[0] + offset);
        if diff.abs() <= tolerance && best_x.is_none_or(|(best, _)| diff.abs() < best) {
            best_x = Some((diff.abs(), diff));
            guides.x = Some(other);
        }
    }
    if let Some((_, diff)) = best_x {
        target[0] += diff;
    }
    let mut best_y: Option<(f32, f32)> = None;
    for &(other, offset) in &y_edges {
        let diff = other - (target[1] + offset);
        if diff.abs() <= tolerance && best_y.is_none_or(|(best, _)| diff.abs() < best) {
            best_y = Some((diff.abs(), diff));
            guides.y = Some(other);
        }
    }
    if let Some((_, diff)) = best_y {
        target[1] += diff;
    }
    let delta = [target[0] - start[0], target[1] - start[1]];
    let positions = dragged
        .iter()
        .map(|(id, pos)| {
            (
                *id,
                [(pos[0] + delta[0]).max(0.0), (pos[1] + delta[1]).max(0.0)],
            )
        })
        .collect();
    VopMoveResult { positions, guides }
}

fn vop_data_key(canvas: &str, part: &str) -> egui::Id {
    egui::Id::new(format!("vop-canvas-{canvas}-{part}"))
}

fn vop_set_fit(ui: &mut egui::Ui, canvas: &str) {
    ui.data_mut(|data| data.insert_temp(vop_data_key(canvas, "fit"), true));
}

/// Draw the VOP network as a node canvas: cards with typed ports, curved
/// wires, click-to-wire, pan, zoom, undo/redo, grid snap, alignment guides,
/// add-shift box select, multi-move, copy/paste, right-click add and per-node
/// errors. Returns true when the graph changed.
#[allow(clippy::too_many_arguments)]
fn vop_canvas(
    ui: &mut egui::Ui,
    graph: &mut vop::Graph,
    selected: &mut u32,
    selected_many: &mut Vec<u32>,
    link: &mut Option<(u32, usize)>,
    error: Option<&str>,
    error_node: Option<u32>,
    canvas: &str,
    nested: bool,
    histories: &mut HashMap<String, VopHistory>,
) -> bool {
    const W: f32 = VOP_NODE_W;
    let height = if nested { 180.0 } else { 260.0 };

    if *selected != 0 && graph.node(*selected).is_none() {
        *selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
    }
    selected_many.retain(|id| graph.node(*id).is_some());
    if *selected == 0 {
        *selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
    }
    if *selected != 0 && !selected_many.contains(selected) {
        selected_many.push(*selected);
    }

    let nodes: Vec<(
        u32,
        String,
        String,
        Vec<Option<u32>>,
        String,
        [f32; 2],
        vop::SocketKind,
    )> = graph
        .nodes
        .iter()
        .map(|node| {
            let kind = node.kind_of();
            let kind_name = kind
                .map(|kind| kind.name())
                .unwrap_or(node.kind.as_str())
                .to_string();
            let text = node.text_field(0).trim().to_string();
            let socket = node.output_kind();
            (
                node.id,
                node.display_name(),
                kind_name,
                node.inputs.clone(),
                text,
                node.pos,
                socket,
            )
        })
        .collect();
    let node_height = vop_node_height;

    let mut max_x: f32 = 1.0;
    let mut max_y: f32 = 1.0;
    for info in &nodes {
        max_x = max_x.max(info.5[0] + W + 24.0);
        max_y = max_y.max(info.5[1] + node_height(info.3.len()) + 24.0);
    }
    let canvas_size = Vec2::new(ui.available_width().max(280.0), height);
    let (_, rect) = ui.allocate_space(canvas_size);
    // A fixed interaction id keeps keyboard focus when widgets above the
    // canvas appear or disappear (for example a cook error line).
    let response = ui.interact(
        rect,
        egui::Id::new(("vop-canvas-surface", canvas)),
        Sense::click_and_drag(),
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(4), theme::bg_canvas());
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );

    let fit_key = vop_data_key(canvas, "fit");
    let pan_key = vop_data_key(canvas, "pan");
    let zoom_key = vop_data_key(canvas, "zoom");
    let drag_key = vop_data_key(canvas, "drag");
    let clip_key = vop_data_key(canvas, "clipboard");
    let guides_key = vop_data_key(canvas, "guides");
    let mut fit = ui
        .data(|data| data.get_temp::<bool>(fit_key))
        .unwrap_or(true);
    let mut pan = ui
        .data(|data| data.get_temp::<[f32; 2]>(pan_key))
        .unwrap_or([12.0, 12.0]);
    let mut zoom = ui
        .data(|data| data.get_temp::<f32>(zoom_key))
        .unwrap_or(1.0);

    let margin = 14.0;
    if fit {
        let fit_zoom = (((rect.width() - margin * 2.0) / max_x)
            .min((rect.height() - margin * 2.0) / max_y)
            .min(1.15))
        .clamp(0.25, 1.3);
        let fit_pan_x = ((rect.width() - max_x * fit_zoom) * 0.5).max(margin);
        zoom = fit_zoom;
        pan = [fit_pan_x, margin];
    }
    macro_rules! to_screen {
        ($p:expr) => {{
            let p = $p;
            rect.min + Vec2::new(pan[0] + p[0] * zoom, pan[1] + p[1] * zoom)
        }};
    }
    macro_rules! to_graph {
        ($p:expr) => {{
            let p = $p;
            [
                (p.x - rect.min.x - pan[0]) / zoom,
                (p.y - rect.min.y - pan[1]) / zoom,
            ]
        }};
    }
    macro_rules! output_pos {
        ($pos:expr, $inputs:expr) => {{ to_screen!($pos) + Vec2::new(W * zoom, (node_height($inputs) * 0.5) * zoom) }};
    }
    macro_rules! input_pos {
        ($pos:expr, $slot:expr) => {{
            to_screen!($pos)
                + Vec2::new(
                    0.0,
                    (VOP_NODE_HEAD + ($slot as f32 + 0.5) * VOP_NODE_ROW) * zoom,
                )
        }};
    }
    let pointer = ui.input(|input| input.pointer.interact_pos());
    let mut changed = false;
    let set_single = |selected: &mut u32, selected_many: &mut Vec<u32>, id: u32| {
        *selected = id;
        selected_many.clear();
        if id != 0 {
            selected_many.push(id);
        }
    };

    if response.clicked() || response.drag_started() || response.secondary_clicked() {
        response.request_focus();
    }
    if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        *link = None;
        if response.has_focus() {
            response.surrender_focus();
        }
    }

    macro_rules! hit_node {
        ($p:expr) => {{
            let p = $p;
            let mut found = None;
            for info in nodes.iter().rev() {
                let min = to_screen!(info.5);
                let size = Vec2::new(W * zoom, node_height(info.3.len()) * zoom);
                if egui::Rect::from_min_size(min, size).contains(p) {
                    found = Some(info.0);
                    break;
                }
            }
            found
        }};
    }
    macro_rules! hit_out {
        ($p:expr) => {{
            let p = $p;
            nodes
                .iter()
                .find(|info| p.distance(output_pos!(info.5, info.3.len())) <= 9.0)
                .map(|info| info.0)
        }};
    }
    macro_rules! hit_in {
        ($p:expr) => {{
            let p = $p;
            let mut found = None;
            for info in &nodes {
                for slot in 0..info.3.len() {
                    if p.distance(input_pos!(info.5, slot)) <= 9.0 {
                        found = Some((info.0, slot));
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            found
        }};
    }

    // Keyboard: undo/redo, select all, frame, fit, delete, copy, paste and
    // duplicate. A click or drag gives the canvas keyboard focus, so the
    // shortcuts keep working after the pointer leaves it. App::shortcuts
    // stands aside while the canvas holds focus.
    let hovered = response.hovered();
    let keyboard = response.has_focus() || (hovered && !ui.ctx().egui_wants_keyboard_input());
    if keyboard {
        // Read modifiers from the key event itself. The web backend can deliver
        // key-down and key-up in the same frame, which clears the global
        // modifier state before the UI runs.
        let mut undo = false;
        let mut redo = false;
        let mut command_a = false;
        let mut command_c = false;
        let mut command_v = false;
        let mut command_d = false;
        ui.input(|input| {
            for event in &input.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                {
                    let command = modifiers.command || modifiers.ctrl;
                    if !command {
                        continue;
                    }
                    match key {
                        egui::Key::Z if modifiers.shift => redo = true,
                        egui::Key::Z => undo = true,
                        egui::Key::Y => redo = true,
                        egui::Key::A => command_a = true,
                        egui::Key::C => command_c = true,
                        egui::Key::V => command_v = true,
                        egui::Key::D => command_d = true,
                        _ => {}
                    }
                }
            }
        });
        if undo || redo {
            let history = histories.entry(canvas.to_string()).or_default();
            let snapshot = if redo {
                history.redo.pop()
            } else {
                history.undo.pop()
            };
            if let Some(snapshot) = snapshot {
                let current = VopSnapshot {
                    graph: graph.clone(),
                    selected: *selected,
                    selected_many: selected_many.clone(),
                };
                if redo {
                    history.undo.push(current);
                } else {
                    history.redo.push(current);
                }
                *graph = snapshot.graph;
                *selected = snapshot.selected;
                *selected_many = snapshot.selected_many;
                *link = None;
                changed = true;
            }
        } else {
            if command_a {
                selected_many.clear();
                selected_many.extend(nodes.iter().map(|info| info.0));
                if selected_many.is_empty() {
                    *selected = 0;
                } else if *selected == 0 || !selected_many.contains(selected) {
                    *selected = selected_many[0];
                }
                *link = None;
            }
            if ui.input(|input| input.key_pressed(egui::Key::Home)) {
                fit = true;
            }
            if ui.input(|input| input.key_pressed(egui::Key::F)) {
                let chosen: Vec<_> = nodes
                    .iter()
                    .filter(|info| selected_many.contains(&info.0))
                    .collect();
                if chosen.is_empty() {
                    fit = true;
                } else {
                    let min_x = chosen
                        .iter()
                        .map(|info| info.5[0])
                        .fold(f32::INFINITY, f32::min);
                    let min_y = chosen
                        .iter()
                        .map(|info| info.5[1])
                        .fold(f32::INFINITY, f32::min);
                    let max_x = chosen
                        .iter()
                        .map(|info| info.5[0] + W)
                        .fold(f32::NEG_INFINITY, f32::max);
                    let max_y = chosen
                        .iter()
                        .map(|info| info.5[1] + node_height(info.3.len()))
                        .fold(f32::NEG_INFINITY, f32::max);
                    let width = (max_x - min_x).max(1.0);
                    let height_span = (max_y - min_y).max(1.0);
                    let pad = 28.0;
                    zoom = (((rect.width() - pad * 2.0) / width)
                        .min((rect.height() - pad * 2.0) / height_span))
                    .clamp(0.25, 1.3);
                    pan = [
                        (rect.width() - width * zoom) * 0.5 - min_x * zoom,
                        (rect.height() - height_span * zoom) * 0.5 - min_y * zoom,
                    ];
                    fit = false;
                }
            }
            if command_c {
                let ids: Vec<u32> = selected_many.clone();
                if !ids.is_empty() {
                    let copied = graph.extract(&ids);
                    ui.data_mut(|data| data.insert_temp(clip_key, copied));
                }
            }
            if command_v {
                let mut copied = ui.data(|data| data.get_temp::<vop::Graph>(clip_key));
                if let Some(copied) = copied.as_mut() {
                    vop_push_undo(histories, canvas, graph, *selected, selected_many);
                    let added = graph.paste(copied, [28.0, 28.0]);
                    for node in &mut copied.nodes {
                        node.pos[0] += 28.0;
                        node.pos[1] += 28.0;
                    }
                    if let Some(first) = added.first().copied() {
                        *selected = first;
                    }
                    *selected_many = added;
                    ui.data_mut(|data| data.insert_temp(clip_key, copied.clone()));
                    changed = true;
                }
            }
            if command_d {
                let ids: Vec<u32> = selected_many.clone();
                if !ids.is_empty() {
                    vop_push_undo(histories, canvas, graph, *selected, selected_many);
                    let copied = graph.extract(&ids);
                    let added = graph.paste(&copied, [32.0, 32.0]);
                    if let Some(first) = added.first().copied() {
                        *selected = first;
                    }
                    *selected_many = added;
                    changed = true;
                }
            }
            if ui.input(|input| {
                input.key_pressed(egui::Key::Delete) || input.key_pressed(egui::Key::Backspace)
            }) {
                let mut ids: Vec<u32> = selected_many.clone();
                if *selected != 0 && !ids.contains(selected) {
                    ids.push(*selected);
                }
                if !ids.is_empty() {
                    vop_push_undo(histories, canvas, graph, *selected, selected_many);
                    for id in ids {
                        graph.remove(id);
                    }
                    *selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
                    selected_many.clear();
                    if *selected != 0 {
                        selected_many.push(*selected);
                    }
                    *link = None;
                    changed = true;
                }
            }
        }
    }

    // Mouse wheel zooms around the pointer.
    if hovered {
        let scroll = ui.input(|input| input.smooth_scroll_delta.y);
        if scroll.abs() > 0.01
            && let Some(p) = pointer
        {
            let anchor = to_graph!(p);
            let factor = (scroll * 0.0015).exp();
            zoom = (zoom * factor).clamp(0.2, 2.5);
            pan = [
                p.x - rect.min.x - anchor[0] * zoom,
                p.y - rect.min.y - anchor[1] * zoom,
            ];
            fit = false;
            ui.ctx().input_mut(|input| {
                input.smooth_scroll_delta = Vec2::ZERO;
            });
        }
    }

    // Right-click opens the add-node menu.
    let mut pending_add: Option<vop::VopKind> = None;
    let mut add_at = pointer.map(|p| to_graph!(p)).unwrap_or([40.0, 40.0]);
    if response.secondary_clicked()
        && let Some(p) = pointer
    {
        add_at = to_graph!(p);
    }
    response.context_menu(|ui| {
        ui.set_min_width(168.0);
        ui.label(
            RichText::new("Add node")
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
        egui::ScrollArea::vertical()
            .max_height(300.0)
            .show(ui, |ui| {
                for kind in vop::VopKind::ALL {
                    if !nested && matches!(kind, vop::VopKind::SubInput | vop::VopKind::SubOutput) {
                        continue;
                    }
                    if ui.button(kind.name()).clicked() {
                        pending_add = Some(kind);
                        ui.close();
                    }
                }
            });
    });

    // Grid dots give the canvas a little depth while panning.
    let grid = 24.0 * zoom;
    if grid >= 8.0 {
        let step_x = grid.max(8.0);
        let step_y = grid.max(8.0);
        let ox = (rect.min.x + pan[0]).rem_euclid(step_x);
        let oy = (rect.min.y + pan[1]).rem_euclid(step_y);
        let mut x = rect.min.x + ox;
        while x < rect.max.x {
            let mut y = rect.min.y + oy;
            while y < rect.max.y {
                painter.circle_filled(egui::pos2(x, y), 0.8, theme::border_subtle());
                y += step_y;
            }
            x += step_x;
        }
    }

    // Wires behind the cards.
    for info in &nodes {
        let (_, _, _, inputs, _, pos, _) = info;
        for (slot, source) in inputs.iter().enumerate() {
            let Some(source) = source else { continue };
            let Some(src) = nodes.iter().find(|other| other.0 == *source) else {
                continue;
            };
            let start = output_pos!(src.5, src.3.len());
            let end = input_pos!(*pos, slot);
            let span = (end.x - start.x).abs().max(24.0) * 0.5;
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [
                    start,
                    start + Vec2::new(span, 0.0),
                    end - Vec2::new(span, 0.0),
                    end,
                ],
                false,
                Color32::TRANSPARENT,
                Stroke::new(1.4, theme::border_strong()),
            ));
        }
    }
    if let Some((source, _)) = *link
        && let Some(src) = nodes.iter().find(|info| info.0 == source)
        && let Some(end) = pointer
    {
        let start = output_pos!(src.5, src.3.len());
        let span = (end.x - start.x).abs().max(24.0) * 0.5;
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
            [
                start,
                start + Vec2::new(span, 0.0),
                end - Vec2::new(span, 0.0),
                end,
            ],
            false,
            Color32::TRANSPARENT,
            Stroke::new(1.8, theme::accent()),
        ));
    }

    // Cards, ports and labels.
    for info in &nodes {
        let (id, name, kind_name, inputs, text, pos, socket) = info;
        let min = to_screen!(*pos);
        let size = Vec2::new(W * zoom, node_height(inputs.len()) * zoom);
        let node_rect = egui::Rect::from_min_size(min, size);
        let selected_here = selected_many.contains(id) || *selected == *id;
        let errored = error_node == Some(*id);
        painter.rect_filled(node_rect, CornerRadius::same(5), theme::bg_raised());
        if selected_here {
            let accent = theme::accent();
            painter.rect_filled(node_rect, CornerRadius::same(5), theme::alpha(accent, 26));
        }
        let border = if errored {
            Stroke::new(2.0, theme::down())
        } else if selected_here {
            Stroke::new(1.8, theme::accent())
        } else {
            Stroke::new(1.0, theme::border_strong())
        };
        painter.rect_stroke(
            node_rect,
            CornerRadius::same(5),
            border,
            egui::StrokeKind::Inside,
        );
        let font_size = (11.0 * zoom).clamp(7.0, 12.0);
        painter.text(
            min + Vec2::new(7.0 * zoom.max(0.6), 4.0 * zoom),
            Align2::LEFT_TOP,
            name,
            theme::medium(font_size),
            if errored {
                theme::down()
            } else {
                theme::text_primary()
            },
        );
        let shown = if text.chars().count() > 16 {
            let base = text.rsplit('/').next().unwrap_or(&text);
            if base.chars().count() > 16 {
                format!("{}…", base.chars().take(15).collect::<String>())
            } else {
                base.to_string()
            }
        } else {
            text.clone()
        };
        let subtitle = if shown.is_empty() {
            format!("{kind_name} · {id}")
        } else {
            format!("{kind_name} · {shown}")
        };
        painter.text(
            min + Vec2::new(7.0 * zoom.max(0.6), 19.0 * zoom),
            Align2::LEFT_TOP,
            subtitle,
            theme::medium((8.5 * zoom).clamp(6.0, 9.0)),
            theme::text_muted(),
        );
        if kind_name == "Texture"
            && let Some(reference) = graph
                .node(*id)
                .map(|node| node.text_field(0).trim().to_string())
                .filter(|reference| !reference.is_empty())
        {
            let ctx = ui.ctx().clone();
            let key = egui::Id::new(("vop-tex-thumb", canvas, reference.clone()));
            let texture_id =
                if let Some(id) = ctx.data(|data| data.get_temp::<egui::TextureId>(key)) {
                    id
                } else {
                    let texture = crate::texture::Texture::load_reference(&reference)
                        .unwrap_or_else(|_| crate::texture::Texture::placeholder());
                    let mut pixels = Vec::with_capacity(texture.rgb.len() * 4);
                    for color in &texture.rgb {
                        pixels.extend_from_slice(&[
                            (color.x.clamp(0.0, 1.0) * 255.0) as u8,
                            (color.y.clamp(0.0, 1.0) * 255.0) as u8,
                            (color.z.clamp(0.0, 1.0) * 255.0) as u8,
                            255,
                        ]);
                    }
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [texture.width as usize, texture.height as usize],
                        &pixels,
                    );
                    let handle = ctx.load_texture(
                        format!("vop-tex-{canvas}-{id}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    );
                    let id = handle.id();
                    ctx.data_mut(|data| {
                        data.insert_temp(key, id);
                        data.insert_temp(
                            egui::Id::new(("vop-tex-handle", canvas, reference.clone())),
                            handle,
                        );
                    });
                    id
                };
            let thumb_min = min + Vec2::new(6.0 * zoom.max(0.6), 34.0 * zoom);
            let thumb_size = Vec2::new(
                (W - 12.0) * zoom.max(0.6),
                (node_height(inputs.len()) - 40.0).max(10.0) * zoom,
            );
            let thumb_rect = egui::Rect::from_center_size(
                egui::Rect::from_min_size(thumb_min, thumb_size).center(),
                Vec2::splat(thumb_size.x.min(thumb_size.y)),
            );
            painter.image(
                texture_id,
                thumb_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                theme::tint(),
            );
        }
        if errored {
            let marker = min + Vec2::new(size.x - 9.0, 9.0);
            painter.circle_filled(marker, 6.0, theme::down());
            painter.text(
                marker,
                Align2::CENTER_CENTER,
                "!",
                theme::label_small(),
                theme::on_accent(),
            );
            if let Some(message) = error {
                let tip = ui.interact(
                    node_rect,
                    egui::Id::new(("vop-err-tip", canvas, *id)),
                    Sense::hover(),
                );
                tip.on_hover_text(format!("Node {id}: {message}"));
            }
        }
        let port_color = match socket {
            vop::SocketKind::Float => theme::accent(),
            vop::SocketKind::Int => theme::spectrum(2).ink,
            vop::SocketKind::Vector => theme::spectrum(4).ink,
            vop::SocketKind::Colour => theme::spectrum(6).ink,
        };
        let out = output_pos!(*pos, inputs.len());
        let hovered_out = pointer.is_some_and(|p| p.distance(out) <= 8.0);
        painter.circle_filled(out, if hovered_out { 6.0 } else { 4.5 }, port_color);
        painter.circle_stroke(
            out,
            if hovered_out { 6.0 } else { 4.5 },
            Stroke::new(1.0, theme::bg_canvas()),
        );
        if *link == Some((*id, 0)) {
            painter.circle_stroke(out, 8.0, Stroke::new(1.5, theme::accent()));
        }
        let input_names = graph
            .node(*id)
            .and_then(|node| node.kind_of())
            .map(|kind| kind.input_names())
            .unwrap_or(&[]);
        for slot in 0..inputs.len() {
            let port = input_pos!(*pos, slot);
            let active = link.is_some() && pointer.is_some_and(|p| p.distance(port) <= 8.0);
            painter.circle_filled(port, if active { 6.0 } else { 4.5 }, port_color);
            painter.circle_stroke(
                port,
                if active { 6.0 } else { 4.5 },
                Stroke::new(1.0, theme::bg_canvas()),
            );
            let label = input_names.get(slot).copied().unwrap_or("");
            painter.text(
                port + Vec2::new(7.0 * zoom.max(0.6), 0.0),
                Align2::LEFT_CENTER,
                label,
                theme::medium((8.0 * zoom).clamp(6.0, 9.0)),
                theme::text_muted(),
            );
        }
    }

    // New node from the right-click menu lands where the menu was opened.
    if let Some(kind) = pending_add {
        vop_push_undo(histories, canvas, graph, *selected, selected_many);
        let id = graph.add(kind);
        if let Some(node) = graph.node_mut(id) {
            node.pos = [add_at[0].max(0.0), add_at[1].max(0.0)];
        }
        set_single(selected, selected_many, id);
        *link = None;
        changed = true;
    }

    // Drag: pan empty space, box select with Shift, or move the selection.
    if response.drag_started()
        && let Some(p) = pointer
    {
        // Decide what was grabbed from the press origin, not from the pointer
        // after it crossed the drag threshold.
        let origin = ui.input(|input| input.pointer.press_origin()).unwrap_or(p);
        let shift = ui.input(|input| input.modifiers.shift);
        let drag = if let Some(id) = hit_node!(origin) {
            if !selected_many.contains(&id) && *selected != id {
                set_single(selected, selected_many, id);
            }
            let positions: Vec<(u32, [f32; 2])> = selected_many
                .iter()
                .filter_map(|id| graph.node(*id).map(|node| (*id, node.pos)))
                .collect();
            if !positions.is_empty() {
                vop_push_undo(histories, canvas, graph, *selected, selected_many);
            }
            VopCanvasDrag {
                mode: 1,
                start: [origin.x, origin.y],
                pan,
                positions,
                box_start: to_graph!(origin),
                anchor: id,
            }
        } else if shift {
            VopCanvasDrag {
                mode: 2,
                start: [origin.x, origin.y],
                pan,
                positions: Vec::new(),
                box_start: to_graph!(origin),
                anchor: 0,
            }
        } else {
            VopCanvasDrag {
                mode: 0,
                start: [origin.x, origin.y],
                pan,
                positions: Vec::new(),
                box_start: to_graph!(origin),
                anchor: 0,
            }
        };
        ui.data_mut(|data| {
            data.remove::<VopGuides>(guides_key);
            data.insert_temp(drag_key, drag);
        });
    }
    if response.dragged()
        && let Some(p) = pointer
    {
        let drag = ui.data(|data| data.get_temp::<VopCanvasDrag>(drag_key));
        if let Some(drag) = drag {
            let delta = [p.x - drag.start[0], p.y - drag.start[1]];
            match drag.mode {
                0 => {
                    pan = [drag.pan[0] + delta[0], drag.pan[1] + delta[1]];
                    fit = false;
                }
                1 => {
                    let result = vop_snapped_positions(
                        graph,
                        &drag.positions,
                        drag.anchor,
                        [delta[0] / zoom, delta[1] / zoom],
                        VOP_ALIGN_PX / zoom,
                    );
                    for (id, pos) in &result.positions {
                        if let Some(node) = graph.node_mut(*id) {
                            node.pos = *pos;
                        }
                    }
                    let accent = theme::accent();
                    let guide_color = theme::alpha(accent, 190);
                    if let Some(x) = result.guides.x {
                        let sx = to_screen!([x, 0.0]).x;
                        painter.line_segment(
                            [egui::pos2(sx, rect.min.y), egui::pos2(sx, rect.max.y)],
                            Stroke::new(1.0, guide_color),
                        );
                    }
                    if let Some(y) = result.guides.y {
                        let sy = to_screen!([0.0, y]).y;
                        painter.line_segment(
                            [egui::pos2(rect.min.x, sy), egui::pos2(rect.max.x, sy)],
                            Stroke::new(1.0, guide_color),
                        );
                    }
                    ui.data_mut(|data| data.insert_temp(guides_key, result.guides));
                    changed = true;
                }
                2 => {
                    let start = to_screen!(drag.box_start);
                    let box_rect = egui::Rect::from_two_pos(start, p);
                    painter.rect_filled(
                        box_rect,
                        CornerRadius::ZERO,
                        theme::alpha(theme::spectrum(1).ink, 28),
                    );
                    painter.rect_stroke(
                        box_rect,
                        CornerRadius::ZERO,
                        Stroke::new(1.0, theme::accent()),
                        egui::StrokeKind::Inside,
                    );
                }
                _ => {}
            }
        }
    }
    if response.drag_stopped() {
        let drag = ui.data(|data| data.get_temp::<VopCanvasDrag>(drag_key));
        if let Some(drag) = drag
            && drag.mode == 2
            && let Some(p) = pointer
        {
            let end = to_graph!(p);
            let left = drag.box_start[0].min(end[0]);
            let right = drag.box_start[0].max(end[0]);
            let top = drag.box_start[1].min(end[1]);
            let bottom = drag.box_start[1].max(end[1]);
            let hits: Vec<u32> = nodes
                .iter()
                .filter(|info| {
                    let x0 = info.5[0];
                    let y0 = info.5[1];
                    let x1 = x0 + W;
                    let y1 = y0 + node_height(info.3.len());
                    x0 <= right && x1 >= left && y0 <= bottom && y1 >= top
                })
                .map(|info| info.0)
                .collect();
            if !hits.is_empty() {
                let previous_primary = *selected;
                for id in hits {
                    if !selected_many.contains(&id) {
                        selected_many.push(id);
                    }
                }
                if previous_primary == 0 || !selected_many.contains(&previous_primary) {
                    *selected = selected_many.first().copied().unwrap_or(0);
                }
                *link = None;
            }
        }
        ui.data_mut(|data| {
            data.remove::<VopCanvasDrag>(drag_key);
            data.remove::<VopGuides>(guides_key);
        });
    }

    // Clicks: wire ports, select nodes, toggle with Ctrl.
    if response.clicked()
        && let Some(p) = pointer
    {
        let ctrl = ui.input(|input| input.modifiers.ctrl || input.modifiers.command);
        if let Some(source) = hit_out!(p) {
            set_single(selected, selected_many, source);
            *link = Some((source, 0));
        } else if let Some((target, slot)) = hit_in!(p) {
            if !ctrl {
                set_single(selected, selected_many, target);
            }
            if let Some((source, _)) = *link {
                if source != target {
                    let before = graph.clone();
                    let before_input = graph
                        .node(target)
                        .and_then(|node| node.inputs.get(slot).copied().flatten());
                    graph.connect(target, slot, Some(source));
                    let after_input = graph
                        .node(target)
                        .and_then(|node| node.inputs.get(slot).copied().flatten());
                    if after_input != before_input {
                        vop_record_undo(
                            histories,
                            canvas,
                            VopSnapshot {
                                graph: before,
                                selected: *selected,
                                selected_many: selected_many.clone(),
                            },
                        );
                        changed = true;
                    }
                }
                *link = None;
            }
        } else if let Some(id) = hit_node!(p) {
            if ctrl {
                if let Some(index) = selected_many.iter().position(|other| *other == id) {
                    selected_many.remove(index);
                    if *selected == id {
                        *selected = selected_many.first().copied().unwrap_or(0);
                    }
                } else {
                    selected_many.push(id);
                    *selected = id;
                }
            } else {
                set_single(selected, selected_many, id);
            }
            *link = None;
        } else {
            *link = None;
        }
    }

    ui.data_mut(|data| {
        data.insert_temp(pan_key, pan);
        data.insert_temp(zoom_key, zoom);
        data.insert_temp(fit_key, fit);
    });
    changed
}

/// Store a VOP graph in a material's Material graph parameter.
fn store_vop_graph(values: &mut nodes::Values, graph: &vop::Graph) {
    if let Some(Value::Text(text)) = values.0.get_mut(shader::P_GRAPH) {
        *text = graph.to_text();
    }
}

/// The selected VOP node's parameters, shown in the Properties pane. Returns
/// true when the graph changed.
fn vop_properties_ui(
    ui: &mut egui::Ui,
    graph: &mut vop::Graph,
    selected: &mut u32,
    error_node: Option<u32>,
) -> bool {
    if *selected == 0 {
        *selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
    }
    let mut changed = false;
    let Some(node) = graph.node(*selected).cloned() else {
        ui.label(
            RichText::new("Select a VOP node in the network editor.")
                .font(theme::body_small())
                .color(theme::text_muted()),
        );
        return false;
    };
    let id = node.id;
    let Some(kind) = node.kind_of() else {
        ui.label(
            RichText::new(format!("{} is not a VOP node kind", node.kind))
                .font(theme::body_small())
                .color(theme::down()),
        );
        return false;
    };
    let output = node.output_kind();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{}  ·  {}", kind.name(), output.label()))
                .font(theme::medium(12.0))
                .color(if error_node == Some(id) {
                    theme::down()
                } else {
                    theme::text_primary()
                }),
        );
        ui.label(
            RichText::new(format!("node {id}"))
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
    });
    let current_name = node.name.clone();
    let mut edited_name = node.display_name();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Node name")
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
        ui::text_input_sized(ui, &mut edited_name, "", 150.0, false);
    });
    if edited_name != current_name && !edited_name.trim().is_empty() {
        if let Some(node) = graph.node_mut(id) {
            node.name = edited_name.trim().to_string();
        }
        changed = true;
    }
    let names = kind.input_names();
    let kinds = kind.input_kinds();
    for slot in 0..names.len() {
        let current = node.input(slot);
        let candidates: Vec<(u32, String)> = graph
            .candidates(id, slot)
            .into_iter()
            .map(|source| {
                let label = graph
                    .node(source)
                    .map(|candidate| candidate.kind.clone())
                    .unwrap_or_default();
                (source, label)
            })
            .collect();
        let socket = kinds.get(slot).copied().unwrap_or(vop::SocketKind::Float);
        let mut picked = current;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{} ({})", names[slot], socket.label()))
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
            let mut labels: Vec<String> = Vec::with_capacity(candidates.len() + 1);
            labels.push("—".to_string());
            for (source, label) in &candidates {
                labels.push(format!("{source} {label}"));
            }
            let options: Vec<&str> = labels.iter().map(String::as_str).collect();
            let mut chosen = match current {
                Some(source) => candidates
                    .iter()
                    .position(|(s, _)| *s == source)
                    .map(|index| index + 1)
                    .unwrap_or(0),
                None => 0,
            };
            let width = (ui.available_width() - 6.0).clamp(100.0, 220.0);
            if ui::select(
                ui,
                &format!("vop-prop-in-{id}-{slot}"),
                &mut chosen,
                &options,
                width,
            ) {
                picked = if chosen == 0 {
                    None
                } else {
                    Some(candidates[chosen - 1].0)
                };
            }
        });
        if picked != current {
            graph.connect(id, slot, picked);
            changed = true;
        }
    }
    let labels = kind.value_labels();
    for (index, label) in labels.iter().enumerate() {
        let current = node.values.get(index).copied().unwrap_or(0.0);
        let mut value = current;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(*label)
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
            match kind.value_choice(index) {
                Some(options) => {
                    let opts: Vec<&str> = options.iter().map(|option| *option).collect();
                    let mut choice = (current as usize).min(opts.len().saturating_sub(1));
                    let width = (ui.available_width() - 6.0).clamp(90.0, 200.0);
                    if ui::select(
                        ui,
                        &format!("vop-prop-value-{id}-{index}"),
                        &mut choice,
                        &opts,
                        width,
                    ) {
                        value = choice as f32;
                    }
                }
                None => {
                    ui::number_f32(ui, &mut value, 3, 0.04, 58.0);
                }
            }
        });
        if (value - current).abs() > f32::EPSILON {
            if let Some(node) = graph.node_mut(id) {
                if node.values.len() <= index {
                    node.values.resize(index + 1, 0.0);
                }
                node.values[index] = value;
            }
            changed = true;
        }
    }
    let text_labels = kind.text_labels();
    for (index, label) in text_labels.iter().enumerate() {
        let current = node.text_field(index).to_string();
        let mut text = if current.is_empty() {
            kind.default_text().get(index).cloned().unwrap_or_default()
        } else {
            current.clone()
        };
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(*label)
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
            match kind.text_choice(index) {
                Some(options) => {
                    let opts: Vec<&str> = options.iter().map(|option| *option).collect();
                    let mut chosen = opts
                        .iter()
                        .position(|option| option.eq_ignore_ascii_case(&text))
                        .unwrap_or(0);
                    let width = (ui.available_width() - 6.0).clamp(90.0, 200.0);
                    if ui::select(
                        ui,
                        &format!("vop-prop-text-{id}-{index}"),
                        &mut chosen,
                        &opts,
                        width,
                    ) {
                        text = opts[chosen].to_string();
                    }
                }
                None => {
                    ui::text_input_sized(ui, &mut text, "", 120.0, false);
                }
            }
        });
        if text != current {
            if let Some(node) = graph.node_mut(id) {
                node.ensure_text(index, "");
                node.text[index] = text;
            }
            changed = true;
        }
    }
    if ui.button("Delete VOP node").clicked() {
        graph.remove(id);
        *selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
        changed = true;
    }
    changed
}

/// A compile error as the VEX source panel prints it: the node id and kind
/// first, then the compiler message.
fn vop_vex_error_line(graph: &vop::Graph, error: &vop::CompileError) -> String {
    match error.node {
        Some(id) => {
            let node = graph.node(id);
            let kind = node
                .map(|node| node.kind.as_str())
                .unwrap_or("unknown node");
            let name = node.map(|node| node.name.trim()).unwrap_or("");
            if name.is_empty() {
                format!("Node {id} ({kind}): {}", error.message)
            } else {
                format!("Node {id} ({kind} \"{name}\"): {}", error.message)
            }
        }
        None => error.message.clone(),
    }
}

/// The "Compile to VEX" panel of the VOP Network pane: compiles the current
/// graph to readable VEX source, shows it in a read-only frame with a Copy
/// button, or names the node that cannot compile yet and why.
fn vop_vex_panel(ui: &mut egui::Ui, graph: &vop::Graph, bind: &str, copied_at: &mut f64) {
    let t = theme::tokens_for(ui);
    let bind = if bind.trim().is_empty() {
        "amount"
    } else {
        bind.trim()
    };
    let compiled = graph.compile_vex(vop::Target::Geometry, bind);
    ui.horizontal(|ui| {
        theme::overline(ui, "VEX source");
        if let Ok(program) = &compiled {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(Button::subtle("Copy"))
                    .on_hover_text("Copy the VEX source to the clipboard")
                    .clicked()
                {
                    ui.ctx().copy_text(program.source().to_string());
                    *copied_at = ui.input(|input| input.time);
                }
                let now = ui.input(|input| input.time);
                if *copied_at > 0.0 && now - *copied_at < 1.5 {
                    ui.label(
                        RichText::new("Copied")
                            .font(theme::label_small())
                            .color(t.semantic.success.ink),
                    );
                }
            });
        }
    });
    // The summary sits on its own line under the header row so it can elide
    // instead of colliding with the Copied note in a narrow dock.
    let meta = match &compiled {
        Ok(program) => format!(
            "{} nodes · outputs {} · bind {bind} · {} lines",
            graph.nodes.len(),
            program.output_names().join(", "),
            program.source().lines().count()
        ),
        Err(_) => "compile error".to_string(),
    };
    ui.add(
        egui::Label::new(
            RichText::new(&meta)
                .font(theme::label_small())
                .color(theme::text_muted()),
        )
        .truncate(),
    )
    .on_hover_text(&meta);
    match &compiled {
        Ok(program) => {
            let line = t.type_scale.role(crate::tokens::TypeRole::Code).line_height;
            let pad = t.components.toolbar.pad.round() as i8;
            let max_h = line * 14.0 + f32::from(pad) * 2.0;
            egui::Frame::new()
                .fill(t.semantic.sunken)
                .stroke(Stroke::new(
                    crate::tokens::stroke::HAIRLINE,
                    t.semantic.border_subtle,
                ))
                .corner_radius(CornerRadius::same(t.components.kit.control))
                .inner_margin(Margin::same(pad))
                .show(ui, |ui| {
                    egui::ScrollArea::both()
                        .id_salt("vop-vex-source")
                        .max_height(max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(program.source())
                                        .font(crate::type_scale::font(
                                            crate::tokens::TypeRole::Code,
                                        ))
                                        .color(t.semantic.ink),
                                )
                                .selectable(true)
                                .wrap_mode(egui::TextWrapMode::Extend),
                            );
                        });
                });
        }
        Err(error) => {
            let line = vop_vex_error_line(graph, error);
            let pad = t.components.toolbar.pad.round() as i8;
            egui::Frame::new()
                .fill(t.semantic.danger.wash)
                .stroke(Stroke::new(
                    crate::tokens::stroke::HAIRLINE,
                    t.semantic.danger.line,
                ))
                .corner_radius(CornerRadius::same(t.components.kit.control))
                .inner_margin(Margin::same(pad))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(line)
                                .font(theme::body_small())
                                .color(t.semantic.danger.ink),
                        )
                        .selectable(true),
                    );
                });
        }
    }
}

impl PaneViewer<'_> {
    /// The VOP pane: the printed result of the last cook, the graph's nodes,
    /// the selected node's type and parameters, the wires and the outputs.
    /// Evaluation is play-free, so there is no transport bar.
    fn vop_network(&mut self, ui: &mut egui::Ui) {
        let selected = *self.selected;
        let is_vop = selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::VopNetwork);
        let mut graph = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::VopNetwork)
            .map(|node| vop::graph_from_values(&node.params))
            .unwrap_or_default();
        let title = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::VopNetwork)
            .map(|node| node.title.clone());
        let report = vop::last_report();
        let error = vop::last_error();
        if *self.vop_selected == 0 {
            *self.vop_selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
        }
        let mut changed = false;
        let canvas_key = format!("main-{}", selected.map(|id| id.index()).unwrap_or(0));
        let vex_bind = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::VopNetwork)
            .map(|node| vop::Settings::from_values(&node.params))
            .map(|settings| settings.bind)
            .unwrap_or_default();
        // The compiled VEX panel belongs to one VOP node: selecting another
        // node (or leaving the VOP pane) closes it.
        if !is_vop || *self.vop_vex_node != selected {
            *self.vop_vex_open = false;
            *self.vop_vex_node = selected;
            *self.vop_vex_copied = 0.0;
        }

        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("VOP network")
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            let summary = match &report {
                Some(report) => format!(
                    "{} · {} nodes · {} steps · {} points · {} prims · {:.2} ms",
                    report.class.label(),
                    report.nodes,
                    report.steps,
                    report.points,
                    report.prims,
                    report.milliseconds
                ),
                None => "not cooked yet".to_string(),
            };
            let meta = title.as_ref().map(|title| {
                let bind = report
                    .as_ref()
                    .map(|report| report.bind.clone())
                    .unwrap_or_default();
                format!("{title} · bind {bind}")
            });
            toolbar_text(ui, &summary, meta.as_deref());
            if is_vop {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if *self.vop_vex_open {
                        "Hide VEX"
                    } else {
                        "Compile to VEX"
                    };
                    if ui
                        .add(Button::new(label))
                        .on_hover_text("Compile this VOP network to readable VEX source")
                        .clicked()
                    {
                        *self.vop_vex_open = !*self.vop_vex_open;
                        *self.vop_vex_copied = 0.0;
                    }
                });
            }
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                if *self.vop_vex_open {
                    vop_vex_panel(ui, &graph, &vex_bind, self.vop_vex_copied);
                    ui.add_space(10.0);
                }
                ui.horizontal(|ui| {
                    theme::overline(ui, "Result");
                    ui.label(
                        RichText::new("per point, from the last cook")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if let Some(error) = &error {
                    ui.label(
                        RichText::new(error)
                            .font(theme::body_small())
                            .color(theme::down()),
                    );
                }
                match &report {
                    Some(report) => {
                        for output in &report.outputs {
                            ui.label(
                                RichText::new(format!(
                                    "{} ({}): {} values · first {}",
                                    output.name,
                                    output.kind.label(),
                                    output.count,
                                    output.samples.join("  ")
                                ))
                                .font(theme::body_small())
                                .color(theme::text_primary()),
                            );
                        }
                        if report.outputs.is_empty() {
                            ui.label(
                                RichText::new("The graph writes no attribute yet.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                    }
                    None => empty_state(
                        ui,
                        "VOP Network",
                        "Cook a VOP Network operator to print its result.",
                    ),
                }

                ui.add_space(10.0);
                let mut add_kind: Option<vop::VopKind> = None;
                ui.horizontal(|ui| {
                    theme::overline(ui, "Graph");
                    let selected_count = self
                        .vop_selected_many
                        .iter()
                        .filter(|id| graph.node(**id).is_some())
                        .count();
                    ui.label(
                        RichText::new(format!(
                            "{} nodes · {} selected · snap {:.0}",
                            graph.nodes.len(),
                            selected_count,
                            VOP_SNAP_STEP
                        ))
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Fit").on_hover_text("Fit all nodes (Home)").clicked()
                        {
                            vop_set_fit(ui, &canvas_key);
                        }
                        let kinds: Vec<vop::VopKind> = vop::VopKind::ALL
                            .iter()
                            .copied()
                            .filter(|kind| {
                                !matches!(kind, vop::VopKind::SubInput | vop::VopKind::SubOutput)
                            })
                            .collect();
                        let options: Vec<&str> = kinds.iter().map(|kind| kind.name()).collect();
                        let mut chosen = 0usize;
                        if ui::select(ui, "vop-canvas-add", &mut chosen, &options, 116.0) {
                            add_kind = kinds.get(chosen).copied();
                        }
                    });
                });
                if !is_vop {
                    ui.label(
                        RichText::new("Select a VOP Network operator to edit its graph.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    return;
                }
                ui.label(
                    RichText::new(
                        "Drag: move (snap 10, alignment guides) · Drag empty: pan · Shift+drag empty: add to selection · Wheel: zoom",
                    )
                    .font(theme::label_small())
                    .color(theme::text_muted()),
                );
                ui.label(
                    RichText::new(
                        "F: frame selection · Home: fit all · Right-click: add · Ctrl+A all · Ctrl+C/V/D · Del · Ctrl+Z / Ctrl+Shift+Z: undo/redo",
                    )
                    .font(theme::label_small())
                    .color(theme::text_muted()),
                );
                if let Some(kind) = add_kind {
                    vop_push_undo(
                        self.vop_history,
                        &canvas_key,
                        &graph,
                        *self.vop_selected,
                        self.vop_selected_many,
                    );
                    let id = graph.add(kind);
                    *self.vop_selected = id;
                    self.vop_selected_many.clear();
                    self.vop_selected_many.push(id);
                    changed = true;
                }
                let error_node = vop::last_error_node();
                let error_text = vop::last_error();
                if vop_canvas(
                    ui,
                    &mut graph,
                    self.vop_selected,
                    self.vop_selected_many,
                    self.vop_link,
                    error_text.as_deref(),
                    error_node,
                    &canvas_key,
                    false,
                    self.vop_history,
                ) {
                    changed = true;
                }

                // Selected Subnetwork: edit its inner network beneath the canvas.
                if let Some(node) = graph.node_mut(*self.vop_selected)
                    && node.kind_of() == Some(vop::VopKind::Subnetwork)
                {
                    if node.subnet.is_none() {
                        node.subnet = Some(Box::new(vop::Graph::default()));
                    }
                    let sub_id = node.id;
                    let subnet = node.subnet.as_mut().expect("subnetwork graph exists");
                    let sub_sel_key = egui::Id::new(("vop-sub-selected", sub_id));
                    let sub_many_key = egui::Id::new(("vop-sub-many", sub_id));
                    let sub_link_key = egui::Id::new(("vop-sub-link", sub_id));
                    let sub_canvas_key = format!(
                        "sub-{}-{sub_id}",
                        selected.map(|id| id.index()).unwrap_or(0)
                    );
                    let mut sub_selected = ui
                        .data(|data| data.get_temp::<u32>(sub_sel_key))
                        .unwrap_or(0);
                    let mut sub_many = ui
                        .data(|data| data.get_temp::<Vec<u32>>(sub_many_key))
                        .unwrap_or_default();
                    let mut sub_link = ui
                        .data(|data| data.get_temp::<Option<(u32, usize)>>(sub_link_key))
                        .unwrap_or(None);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Subnetwork graph");
                        ui.label(
                            RichText::new(format!(
                                "{} inner nodes · in A / in B to Sub Output",
                                subnet.nodes.len()
                            ))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                        );
                        if ui.button("Fit").clicked() {
                            vop_set_fit(ui, &sub_canvas_key);
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("+ Sub Input").clicked() {
                            vop_push_undo(
                                self.vop_history,
                                &sub_canvas_key,
                                subnet,
                                sub_selected,
                                &sub_many,
                            );
                            let id = subnet.add(vop::VopKind::SubInput);
                            let count = subnet
                                .nodes
                                .iter()
                                .filter(|node| node.kind_of() == Some(vop::VopKind::SubInput))
                                .count();
                            if let Some(node) = subnet.node_mut(id) {
                                node.values = vec![if count > 1 { 1.0 } else { 0.0 }];
                            }
                            sub_selected = id;
                            sub_many = vec![id];
                            changed = true;
                        }
                        if ui.button("+ Sub Output").clicked() {
                            vop_push_undo(
                                self.vop_history,
                                &sub_canvas_key,
                                subnet,
                                sub_selected,
                                &sub_many,
                            );
                            let id = subnet.add(vop::VopKind::SubOutput);
                            sub_selected = id;
                            sub_many = vec![id];
                            changed = true;
                        }
                        ui.label(
                            RichText::new("Right-click the inner canvas to add more nodes")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    });
                    if vop_canvas(
                        ui,
                        subnet,
                        &mut sub_selected,
                        &mut sub_many,
                        &mut sub_link,
                        None,
                        None,
                        &sub_canvas_key,
                        true,
                        self.vop_history,
                    ) {
                        changed = true;
                    }
                    ui.data_mut(|data| {
                        data.insert_temp(sub_sel_key, sub_selected);
                        data.insert_temp(sub_many_key, sub_many.clone());
                        data.insert_temp(sub_link_key, sub_link);
                    });
                    egui::CollapsingHeader::new("Inner node parameters")
                        .id_salt(("vop-sub-props", sub_id))
                        .default_open(false)
                        .show(ui, |ui| {
                            let before_inner: vop::Graph = (**subnet).clone();
                            let mut inner_selected = sub_selected;
                            if vop_properties_ui(ui, subnet, &mut inner_selected, None) {
                                vop_record_undo(
                                    self.vop_history,
                                    &sub_canvas_key,
                                    VopSnapshot {
                                        graph: before_inner,
                                        selected: sub_selected,
                                        selected_many: sub_many.clone(),
                                    },
                                );
                                sub_selected = inner_selected;
                                ui.data_mut(|data| data.insert_temp(sub_sel_key, sub_selected));
                                changed = true;
                            }
                        });
                }
                ui.add_space(8.0);
                for node in &graph.nodes {
                    let input_list = if node.inputs.is_empty() {
                        "no input".to_string()
                    } else {
                        node.inputs
                            .iter()
                            .enumerate()
                            .map(|(slot, source)| match source {
                                Some(source) => format!("in{slot} ← {source}"),
                                None => format!("in{slot} ← –"),
                            })
                            .collect::<Vec<_>>()
                            .join("  ")
                    };
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                *self.vop_selected == node.id,
                                format!("{}  {} · {}", node.id, node.display_name(), node.kind),
                            )
                            .clicked()
                        {
                            *self.vop_selected = node.id;
                            self.vop_selected_many.clear();
                            self.vop_selected_many.push(node.id);
                        }
                        ui.label(
                            RichText::new(format!(
                                "{} · out {}",
                                input_list,
                                node.output_kind().label()
                            ))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                        );
                    });
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Selected node");
                    ui.label(
                        RichText::new("type and parameters")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let selected_id = *self.vop_selected;
                let mut remove: Option<u32> = None;
                let mut wires: Vec<(usize, Option<u32>)> = Vec::new();
                let mut values: Vec<(usize, f32)> = Vec::new();
                if let Some(node) = graph.node(selected_id).cloned() {
                    let output = node.output_kind();
                    ui.label(
                        RichText::new(format!("{}  ·  out {}", node.kind, output.label()))
                            .font(theme::medium(12.0))
                            .color(theme::text_primary()),
                    );
                    if let Some(kind) = node.kind_of() {
                        let names = kind.input_names();
                        let kinds = kind.input_kinds();
                        for slot in 0..names.len() {
                            let candidates: Vec<(u32, String)> = graph
                                .candidates(selected_id, slot)
                                .into_iter()
                                .map(|id| {
                                    let label = graph
                                        .node(id)
                                        .map(|candidate| candidate.kind.clone())
                                        .unwrap_or_default();
                                    (id, label)
                                })
                                .collect();
                            let current = node.input(slot);
                            let socket = kinds.get(slot).copied().unwrap_or(vop::SocketKind::Float);
                            let mut picked = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{} ({})", names[slot], socket.label()))
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut labels: Vec<String> =
                                    Vec::with_capacity(candidates.len() + 1);
                                labels.push("—".to_string());
                                for (id, label) in &candidates {
                                    labels.push(format!("{id} {label}"));
                                }
                                let options: Vec<&str> =
                                    labels.iter().map(String::as_str).collect();
                                let mut chosen = match current {
                                    Some(source) => candidates
                                        .iter()
                                        .position(|(id, _)| *id == source)
                                        .map(|index| index + 1)
                                        .unwrap_or(0),
                                    None => 0,
                                };
                                let width = (ui.available_width() - 6.0).clamp(100.0, 220.0);
                                if ui::select(
                                    ui,
                                    &format!("vop-in-{selected_id}-{slot}"),
                                    &mut chosen,
                                    &options,
                                    width,
                                ) {
                                    picked = if chosen == 0 {
                                        None
                                    } else {
                                        Some(candidates[chosen - 1].0)
                                    };
                                }
                            });
                            if picked != current {
                                wires.push((slot, picked));
                            }
                        }
                        let labels = kind.value_labels();
                        for (index, label) in labels.iter().enumerate() {
                            let current = node.values.get(index).copied().unwrap_or(0.0);
                            let mut value = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(*label)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                match kind.value_choice(index) {
                                    Some(options) => {
                                        let opts: Vec<&str> =
                                            options.iter().map(|option| *option).collect();
                                        let mut choice =
                                            (current as usize).min(opts.len().saturating_sub(1));
                                        let width =
                                            (ui.available_width() - 6.0).clamp(90.0, 200.0);
                                        if ui::select(
                                            ui,
                                            &format!("vop-value-{selected_id}-{index}"),
                                            &mut choice,
                                            &opts,
                                            width,
                                        ) {
                                            value = choice as f32;
                                        }
                                    }
                                    None => {
                                        ui::number_f32(ui, &mut value, 3, 0.04, 58.0);
                                    }
                                }
                            });
                            if (value - current).abs() > f32::EPSILON {
                                values.push((index, value));
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new(format!("{} is not a VOP node kind", node.kind))
                                .font(theme::body_small())
                                .color(theme::down()),
                        );
                    }
                    if ui.button("Delete node").clicked() {
                        remove = Some(selected_id);
                    }
                } else {
                    ui.label(
                        RichText::new("The graph is empty. Add a node below.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                }
                if !wires.is_empty() || !values.is_empty() || remove.is_some() {
                    vop_push_undo(
                        self.vop_history,
                        &canvas_key,
                        &graph,
                        *self.vop_selected,
                        self.vop_selected_many,
                    );
                }
                for (slot, source) in wires {
                    graph.connect(selected_id, slot, source);
                    changed = true;
                }
                if let Some(node) = graph.node_mut(selected_id) {
                    for (index, value) in values {
                        if node.values.len() <= index {
                            node.values.resize(index + 1, 0.0);
                        }
                        node.values[index] = value;
                    }
                }
                if let Some(id) = remove {
                    graph.remove(id);
                    *self.vop_selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
                    self.vop_selected_many.clear();
                    if *self.vop_selected != 0 {
                        self.vop_selected_many.push(*self.vop_selected);
                    }
                    changed = true;
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Add node");
                    let mut add: Option<vop::VopKind> = None;
                    let options: Vec<&str> =
                        vop::VopKind::ALL.iter().map(|kind| kind.name()).collect();
                    let mut chosen = 0usize;
                    if ui::select(ui, "vop-add", &mut chosen, &options, 116.0) {
                        add = vop::VopKind::ALL.get(chosen).copied();
                    }
                    if let Some(kind) = add {
                        vop_push_undo(
                            self.vop_history,
                            &canvas_key,
                            &graph,
                            *self.vop_selected,
                            self.vop_selected_many,
                        );
                        let id = graph.add(kind);
                        *self.vop_selected = id;
                        self.vop_selected_many.clear();
                        self.vop_selected_many.push(id);
                        changed = true;
                    }
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Outputs");
                    ui.label(
                        RichText::new("attribute names, f@ or v@ or c@ for a forced type")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let entries: Vec<(u32, String)> = graph
                    .nodes
                    .iter()
                    .map(|node| (node.id, node.kind.clone()))
                    .collect();
                let mut drop_output: Option<usize> = None;
                for index in 0..graph.outputs.len() {
                    let source = graph.outputs[index].from;
                    let mut name = graph.outputs[index].name.clone();
                    let mut picked = source;
                    let mut changed_name = false;
                    ui.horizontal(|ui| {
                        changed_name =
                            ui::text_input_sized(ui, &mut name, "", 110.0, false).changed();
                        if !entries.is_empty() {
                            let labels: Vec<String> = entries
                                .iter()
                                .map(|(id, label)| format!("{id} {label}"))
                                .collect();
                            let options: Vec<&str> = labels.iter().map(String::as_str).collect();
                            let mut chosen = entries
                                .iter()
                                .position(|(id, _)| *id == source)
                                .unwrap_or(0)
                                .min(options.len() - 1);
                            if ui::select(ui, &format!("vop-out-{index}"), &mut chosen, &options, 116.0)
                            {
                                picked = entries[chosen].0;
                            }
                        }
                        if ui.small_button("Remove").clicked() {
                            drop_output = Some(index);
                        }
                    });
                    if changed_name {
                        vop_push_undo(
                            self.vop_history,
                            &canvas_key,
                            &graph,
                            *self.vop_selected,
                            self.vop_selected_many,
                        );
                        graph.outputs[index].name = name;
                        changed = true;
                    }
                    if picked != source {
                        vop_push_undo(
                            self.vop_history,
                            &canvas_key,
                            &graph,
                            *self.vop_selected,
                            self.vop_selected_many,
                        );
                        graph.outputs[index].from = picked;
                        changed = true;
                    }
                }
                if let Some(index) = drop_output {
                    vop_push_undo(
                        self.vop_history,
                        &canvas_key,
                        &graph,
                        *self.vop_selected,
                        self.vop_selected_many,
                    );
                    graph.outputs.remove(index);
                    changed = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("Add output").clicked() {
                        if let Some(last) = graph.nodes.last() {
                            vop_push_undo(
                                self.vop_history,
                                &canvas_key,
                                &graph,
                                *self.vop_selected,
                                self.vop_selected_many,
                            );
                            graph.outputs.push(vop::VopOutput {
                                name: "f@value".to_string(),
                                from: last.id,
                            });
                            changed = true;
                        }
                    }
                });
            });

        if changed {
            if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                vop::store_graph(&mut node.params, &graph);
            }
            self.mutated = true;
            // Rebuild the report against the edited graph on the next cook.
            if let Some(node) = selected.and_then(|id| self.graph.node(id)) {
                if let Ok(graph) = vop::Graph::parse(node.params.string(vop::P_GRAPH)) {
                    let settings = vop::Settings::from_values(&node.params);
                    if let Some(geometry) = self.geometry.clone() {
                        let _ = vop::run(&graph, &geometry, &settings);
                    }
                }
            }
        }
    }
}

impl PaneViewer<'_> {
    /// The CHOP pane: the printed channels of the last cook, the graph's
    /// nodes, the selected node's parameters and the output node. A channel
    /// graph is play-free: it cooks over its whole sample range at once.
    fn chop_network(&mut self, ui: &mut egui::Ui) {
        let selected = *self.selected;
        let is_chop = selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::ChopNetwork);
        let mut graph = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::ChopNetwork)
            .map(|node| chop::graph_from_values(&node.params))
            .unwrap_or_default();
        let title = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::ChopNetwork)
            .map(|node| node.title.clone());
        let report = chop::last_report();
        let error = chop::last_error();
        let preview: Option<(chop::Settings, Vec<chop::Channel>)> = if is_chop {
            selected
                .and_then(|id| self.graph.node(id))
                .and_then(|node| {
                    let values = node.resolved(self.frame());
                    let settings = chop::Settings::from_values(&values);
                    let graph = chop::Graph::parse(values.string(chop::P_GRAPH)).ok()?;
                    let (channels, _) = chop::run(&graph, &settings, &|_| None).ok()?;
                    Some((settings, channels))
                })
        } else {
            None
        };
        if self.chop_selected == 0 {
            self.chop_selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
        }
        let mut changed = false;

        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("CHOP network")
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            let summary = match &report {
                Some(report) => format!(
                    "{} nodes · {} steps · {} channels · {} samples · {:.1}-{:.1} at {:.0} Hz, {:.0} fps · {:.2} ms",
                    report.nodes,
                    report.steps,
                    report.channels,
                    report.outputs.first().map_or(0, |output| output.count),
                    report.start,
                    report.end,
                    report.rate,
                    report.fps,
                    report.milliseconds
                ),
                None => "not cooked yet".to_string(),
            };
            toolbar_text(ui, &summary, title.as_deref());
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Channels");
                    if let Some((settings, channels)) = &preview {
                        ui.label(
                            RichText::new(format!(
                                "{} channel{} · {:.0}-{:.0} at {:.0} Hz, {:.0} fps · frame {:.0}",
                                channels.len(),
                                if channels.len() == 1 { "" } else { "s" },
                                settings.start,
                                settings.end_frame(),
                                settings.rate,
                                settings.fps,
                                self.frame()
                            ))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                        );
                    }
                });
                if let Some((settings, channels)) = &preview {
                    if channels.is_empty() {
                        ui.label(
                            RichText::new("The network has no output channel.")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                    } else {
                        let colors = [
                            theme::accent(),
                            theme::info(),
                            theme::up(),
                            theme::warning(),
                            theme::down(),
                            theme::text_secondary(),
                        ];
                        let width = ui.available_width().clamp(320.0, 920.0);
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(width, 176.0),
                            Sense::hover(),
                        );
                        let painter = ui.painter_at(rect);
                        painter.rect_filled(rect, CornerRadius::same(4), theme::bg_sunken());
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(4),
                            Stroke::new(1.0, theme::border_subtle()),
                            egui::StrokeKind::Inside,
                        );
                        for step in 0..=4 {
                            let fraction = step as f32 / 4.0;
                            let x = rect.left() + fraction * rect.width();
                            let y = rect.top() + fraction * rect.height();
                            painter.line_segment(
                                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                                Stroke::new(0.5, theme::border_subtle()),
                            );
                            painter.line_segment(
                                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                                Stroke::new(0.5, theme::border_subtle()),
                            );
                        }
                        let mut low = f32::MAX;
                        let mut high = f32::MIN;
                        for channel in channels {
                            for sample in &channel.samples {
                                low = low.min(*sample);
                                high = high.max(*sample);
                            }
                        }
                        if (high - low).abs() < 1e-4 {
                            low -= 1.0;
                            high += 1.0;
                        } else {
                            let pad = (high - low) * 0.08;
                            low -= pad;
                            high += pad;
                        }
                        let inner = rect.shrink(6.0);
                        let total = channels
                            .iter()
                            .map(|channel| channel.samples.len())
                            .max()
                            .unwrap_or(0)
                            .max(2);
                        for (index, channel) in channels.iter().enumerate() {
                            if channel.samples.is_empty() {
                                continue;
                            }
                            let stride = (channel.samples.len() / 600).max(1);
                            let mut points = Vec::new();
                            let mut sample_index = 0;
                            while sample_index < channel.samples.len() {
                                let x = inner.left()
                                    + inner.width()
                                        * sample_index as f32 / (total - 1) as f32;
                                let value = channel.samples[sample_index];
                                let y = inner.bottom()
                                    - inner.height() * (value - low) / (high - low);
                                points.push(egui::pos2(x, y));
                                sample_index += stride;
                            }
                            if let Some(last) = channel.samples.last() {
                                let x = inner.left()
                                    + inner.width()
                                        * (channel.samples.len() - 1) as f32
                                        / (total - 1) as f32;
                                let y = inner.bottom()
                                    - inner.height() * (*last - low) / (high - low);
                                points.push(egui::pos2(x, y));
                            }
                            let color = colors[index % colors.len()];
                            painter.add(egui::Shape::line(
                                points,
                                Stroke::new(1.4, color),
                            ));
                        }
                        let span = settings.end_frame() - settings.start;
                        if span > 0.0 {
                            let frame = self.frame().clamp(settings.start, settings.end_frame());
                            let x = inner.left()
                                + inner.width() * (frame - settings.start) / span;
                            painter.line_segment(
                                [egui::pos2(x, inner.top()), egui::pos2(x, inner.bottom())],
                                Stroke::new(1.0, theme::text_muted()),
                            );
                        }
                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            for (index, channel) in channels.iter().enumerate() {
                                let color = colors[index % colors.len()];
                                let value = channel.at_frame(
                                    self.frame(),
                                    settings.start,
                                    settings.fps,
                                );
                                ui.colored_label(
                                    color,
                                    format!(
                                        "\u{25a0} {} = {:.3}  ({} samples at {:.0} Hz)",
                                        channel.name,
                                        value,
                                        channel.samples.len(),
                                        channel.rate
                                    ),
                                );
                            }
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("range {:.3} .. {:.3}", low, high))
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    }
                } else if is_chop {
                    empty_state(
                        ui,
                        "Channel viewer",
                        "Cook a CHOP Network operator to graph its channels.",
                    );
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Result");
                    ui.label(
                        RichText::new("channels, from the last cook")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if let Some(error) = &error {
                    ui.label(
                        RichText::new(error)
                            .font(theme::body_small())
                            .color(theme::down()),
                    );
                }
                match &report {
                    Some(report) => {
                        for output in &report.outputs {
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} samples at {:.0} Hz · {} · first {}",
                                    output.name,
                                    output.count,
                                    output.rate,
                                    output.content,
                                    output.samples.join("  ")
                                ))
                                .font(theme::body_small())
                                .color(theme::text_primary()),
                            );
                        }
                        if report.outputs.is_empty() {
                            ui.label(
                                RichText::new("The graph has no output channel.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        // Every sample of the first channel, as numbers.
                        if let Some(first) = report.outputs.first() {
                            let samples = chop::channel_samples(&first.name);
                            let numbers: Vec<String> = samples
                                .iter()
                                .take(32)
                                .map(|sample| format!("{sample:.3}"))
                                .collect();
                            ui.label(
                                RichText::new(format!(
                                    "first {} samples: {}",
                                    numbers.len(),
                                    numbers.join(" ")
                                ))
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                            );
                        }
                    }
                    None => empty_state(
                        ui,
                        "CHOP Network",
                        "Cook a CHOP Network operator to print its channels.",
                    ),
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Graph");
                    let output = graph.output_node().unwrap_or(0);
                    ui.label(
                        RichText::new(format!("{} nodes · output {}", graph.nodes.len(), output))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if !is_chop {
                    ui.label(
                        RichText::new("Select a CHOP Network operator to edit its graph.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    return;
                }
                for node in &graph.nodes {
                    let wires = if node.inputs.is_empty() {
                        "no input".to_string()
                    } else {
                        node.inputs
                            .iter()
                            .enumerate()
                            .map(|(slot, source)| match source {
                                Some(source) => format!("in{slot} ← {source}"),
                                None => format!("in{slot} ← –"),
                            })
                            .collect::<Vec<_>>()
                            .join("  ")
                    };
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                self.chop_selected == node.id,
                                format!("{}  {}", node.id, node.kind),
                            )
                            .clicked()
                        {
                            self.chop_selected = node.id;
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{} · {}", wires, node.channel_name()))
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            )
                            .wrap(),
                        );
                    });
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Selected node");
                    ui.label(
                        RichText::new("type, name and values")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let selected_id = self.chop_selected;
                let mut remove: Option<u32> = None;
                let mut wires: Vec<(usize, Option<u32>)> = Vec::new();
                let mut values: Vec<(usize, f32)> = Vec::new();
                let mut rename: Option<String> = None;
                let mut keyed: Option<String> = None;
                let mut vex_edit: Option<String> = None;
                let mut channels_edit: Option<String> = None;
                if let Some(node) = graph.node(selected_id).cloned() {
                    ui.label(
                        RichText::new(format!("{}  ·  {}", node.kind, node.channel_name()))
                            .font(theme::medium(12.0))
                            .color(theme::text_primary()),
                    );
                    if let Some(kind) = node.kind_of() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Channel name")
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                            let mut name = node.name.clone();
                            if ui::text_input_sized(ui, &mut name, "", 120.0, false).changed() {
                                rename = Some(name);
                            }
                        });
                        if kind == chop::ChopKind::Animation {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Keyframes")
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut text = node.text.clone();
                                if ui::text_input_sized(ui, &mut text, "node.parameter", 160.0, false)
                                    .changed()
                                {
                                    keyed = Some(text);
                                }
                            });
                        }
                        if kind == chop::ChopKind::Export {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Export target")
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut text = node.text.clone();
                                if ui::text_input_sized(
                                    ui,
                                    &mut text,
                                    "node.parameter or /obj/object.parameter.x",
                                    260.0,
                                    false,
                                )
                                .changed()
                                {
                                    keyed = Some(text);
                                }
                            });
                            ui.label(
                                RichText::new("SOP node parameters and /obj/object parameters (for example /obj/box1.Translate.x) can be exported. Channel name selects which input channel to export; empty exports the first one.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        if kind == chop::ChopKind::Expression {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Channels")
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut text = node.channels.clone();
                                if ui::text_input_sized(
                                    ui,
                                    &mut text,
                                    "gain = wave * 2 + 1",
                                    600.0,
                                    false,
                                )
                                .changed()
                                {
                                    channels_edit = Some(text);
                                }
                            });
                            ui.label(
                                RichText::new("One `name = expression` line per output channel. Input channels are read by name or ch(\"name\"); $I, $C, $NC, $V, $FF and $T describe the sample.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        if kind == chop::ChopKind::Vex {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("VEXpression")
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut text = node.vex.clone();
                                if ui::text_input_sized(
                                    ui,
                                    &mut text,
                                    "wave = wave * 0.6; pulse = pulse * (0.5 + $C / $NC);",
                                    600.0,
                                    false,
                                )
                                .changed()
                                {
                                    vex_edit = Some(text);
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Channel declaration")
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut text = node.channels.clone();
                                if ui::text_input_sized(
                                    ui,
                                    &mut text,
                                    "float out1 = sin($T * 6.2832);",
                                    600.0,
                                    false,
                                )
                                .changed()
                                {
                                    channels_edit = Some(text);
                                }
                            });
                            let (line, color) = match chop::last_vex_error() {
                                Some(error) => (error, theme::down()),
                                None => ("No error".to_string(), theme::text_muted()),
                            };
                            ui.label(
                                RichText::new(line)
                                    .font(theme::body_small())
                                    .color(color),
                            );
                        }
                        let names = kind.input_names();
                        for slot in 0..names.len() {
                            let candidates: Vec<(u32, String)> = graph
                                .candidates(selected_id, slot)
                                .into_iter()
                                .map(|id| {
                                    let label = graph
                                        .node(id)
                                        .map(|candidate| candidate.kind.clone())
                                        .unwrap_or_default();
                                    (id, label)
                                })
                                .collect();
                            let current = node.input(slot);
                            let mut picked = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(names[slot])
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let width = (ui.available_width() - 6.0).clamp(100.0, 220.0);
                                if let Some(choice) = source_select(
                                    ui,
                                    &format!("chop-in-{selected_id}-{slot}"),
                                    &candidates,
                                    current,
                                    width,
                                ) {
                                    picked = choice;
                                }
                            });
                            if picked != current {
                                wires.push((slot, picked));
                            }
                        }
                        for (index, label) in kind.value_labels().iter().enumerate() {
                            let current = node.values.get(index).copied().unwrap_or(0.0);
                            let mut value = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(*label)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                match kind.value_choice(index) {
                                    Some(options) => {
                                        let opts: Vec<&str> =
                                            options.iter().map(|option| *option).collect();
                                        let width =
                                            (ui.available_width() - 6.0).clamp(90.0, 200.0);
                                        if let Some(choice) = choice_select(
                                            ui,
                                            &format!("chop-value-{selected_id}-{index}"),
                                            &opts,
                                            current as usize,
                                            width,
                                        ) {
                                            value = choice as f32;
                                        }
                                    }
                                    None => {
                                        ui::number_f32(ui, &mut value, 3, 0.04, 58.0);
                                    }
                                }
                            });
                            if (value - current).abs() > f32::EPSILON {
                                values.push((index, value));
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new(format!("{} is not a CHOP node kind", node.kind))
                                .font(theme::body_small())
                                .color(theme::down()),
                        );
                    }
                    if ui.button("Delete node").clicked() {
                        remove = Some(selected_id);
                    }
                } else {
                    ui.label(
                        RichText::new("The graph is empty. Add a node below.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                }
                for (slot, source) in wires {
                    graph.connect(selected_id, slot, source);
                    changed = true;
                }
                if let Some(node) = graph.node_mut(selected_id) {
                    if let Some(name) = rename {
                        node.name = name;
                        changed = true;
                    }
                    if let Some(text) = keyed {
                        node.text = text;
                        changed = true;
                    }
                    if let Some(text) = vex_edit {
                        node.vex = text;
                        changed = true;
                    }
                    if let Some(text) = channels_edit {
                        node.channels = text;
                        changed = true;
                    }
                    for (index, value) in values {
                        if node.values.len() <= index {
                            node.values.resize(index + 1, 0.0);
                        }
                        node.values[index] = value;
                    }
                }
                if let Some(id) = remove {
                    graph.remove(id);
                    self.chop_selected = graph.output_node().unwrap_or(0);
                    changed = true;
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Add node");
                    let mut add: Option<chop::ChopKind> = None;
                    let options: Vec<&str> =
                        chop::ChopKind::ALL.iter().map(|kind| kind.name()).collect();
                    let mut chosen = 0usize;
                    if ui::select(ui, "chop-add", &mut chosen, &options, 116.0) {
                        add = chop::ChopKind::ALL.get(chosen).copied();
                    }
                    if let Some(kind) = add {
                        let id = graph.add(kind);
                        self.chop_selected = id;
                        changed = true;
                    }
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Output");
                    ui.label(
                        RichText::new("the node whose channels leave the network")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let current = graph.output_node().unwrap_or(0);
                let entries: Vec<(u32, String)> = graph
                    .nodes
                    .iter()
                    .map(|node| (node.id, node.kind.clone()))
                    .collect();
                if let Some(Some(picked)) =
                    source_select(ui, "chop-output", &entries, Some(current), 150.0)
                {
                    graph.output = Some(picked);
                    changed = true;
                }

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    theme::overline(ui, "Exported channels");
                    ui.label(
                        RichText::new("read with ch(\"name\") in a parameter expression")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let exports = chop::exports();
                if exports.is_empty() {
                    ui.label(
                        RichText::new("No network has published a channel yet.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                }
                for entry in &exports {
                    for channel in &entry.channels {
                        ui.label(
                            RichText::new(format!(
                                "{} · {} samples at {:.0} Hz · from {}",
                                channel.name,
                                channel.samples.len(),
                                channel.rate,
                                entry.node
                            ))
                            .font(theme::body_small())
                            .color(theme::text_primary()),
                        );
                    }
                }
                let bindings = chop::export_targets();
                for target in &bindings {
                    ui.label(
                        RichText::new(format!(
                            "{} ← channel {} · {:.3} at frame {:.0}",
                            target.target_text(),
                            target.channel,
                            target.at_frame(self.frame()),
                            self.frame()
                        ))
                        .font(theme::body_small())
                        .color(theme::accent()),
                    );
                }

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    theme::overline(ui, "Bake to keys");
                    ui.label(
                        RichText::new("write a channel into keyframes on a SOP or /obj parameter")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let target_id = egui::Id::new("stream-chop-bake-target");
                let channel_id = egui::Id::new("stream-chop-bake-channel");
                let interp_id = egui::Id::new("stream-chop-bake-interp");
                let mut target = ui
                    .data_mut(|data| data.get_temp::<String>(target_id))
                    .unwrap_or_default();
                let mut channel_name = ui
                    .data_mut(|data| data.get_temp::<String>(channel_id))
                    .unwrap_or_default();
                let mut interp = ui
                    .data_mut(|data| data.get_temp::<u32>(interp_id))
                    .and_then(|index| crate::anim::Interpolation::ALL.get(index as usize).copied())
                    .unwrap_or(crate::anim::Interpolation::Linear);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Target")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                    ui::text_input_sized(
                        ui,
                        &mut target,
                        "ring.radius or /obj/box1.Translate.x",
                        240.0,
                        false,
                    );
                    ui.label(
                        RichText::new("Channel")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                    ui::text_input_sized(ui, &mut channel_name, "first output", 120.0, false);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Mode")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                    for mode in crate::anim::Interpolation::ALL {
                        if theme::chip(ui, mode.label(), interp == mode) {
                            interp = mode;
                        }
                    }
                    if theme::chip(ui, "Bake", false) {
                        let channel = if channel_name.trim().is_empty() {
                            None
                        } else {
                            Some(channel_name.trim())
                        };
                        match selected.map(|id| {
                            self.graph.set_frame(self.timeline.frame);
                            self.graph.bake_chop_channel(id, channel, target.trim(), interp)
                        }) {
                            Some(Ok((keys, components))) => {
                                self.mutated = true;
                                self.set_feedback(format!(
                                    "Baked {keys} {} into {} ({components} channel{}, {})",
                                    if keys == 1 { "key" } else { "keys" },
                                    target.trim(),
                                    if components == 1 { "" } else { "s" },
                                    interp.label()
                                ));
                            }
                            Some(Err(error)) => {
                                self.set_feedback(format!("Bake failed: {error}"));
                            }
                            None => {
                                self.set_feedback("Bake failed: select a CHOP Network");
                            }
                        }
                    }
                });
                ui.data_mut(|data| {
                    data.insert_temp(target_id, target);
                    data.insert_temp(channel_id, channel_name);
                    let index = crate::anim::Interpolation::ALL
                        .iter()
                        .position(|mode| *mode == interp)
                        .unwrap_or(1) as u32;
                    data.insert_temp(interp_id, index);
                });
                if let Some(message) = &self.feedback {
                    ui.label(
                        RichText::new(message)
                            .font(theme::body_small())
                            .color(theme::text_secondary()),
                    );
                }
            });

        if changed {
            if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                chop::store_graph(&mut node.params, &graph);
            }
            self.mutated = true;
        }
    }
}

impl PaneViewer<'_> {
    /// The Material pane: the shading nodes, the selected node's parameters and
    /// a small render of a sphere shaded with the material.
    fn mat_network(&mut self, ui: &mut egui::Ui) {
        let selected = *self.selected;
        let mat_canvas_key = format!("material-{}", selected.map(|id| id.index()).unwrap_or(0));
        let is_mat = selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::MatNetwork);
        let title = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::MatNetwork)
            .map(|node| node.title.clone());
        let mut material_values = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::MatNetwork)
            .map(|node| node.params.clone())
            .unwrap_or_else(|| nodes::defaults(NodeKind::MatNetwork));
        let full = nodes::defaults(NodeKind::MatNetwork);
        if material_values.len() < full.len() {
            for index in material_values.len()..full.len() {
                material_values.0.push(full.0[index].clone());
            }
        }
        let original_values = material_values.clone();
        let mut graph = shader::graph_from_values(&material_values);
        let mut vop_graph = vop::Graph::parse(material_values.string(shader::P_GRAPH))
            .unwrap_or_else(|_| vop::Graph::default_graph());
        if self.mat_selected == 0 {
            self.mat_selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
        }
        let mut changed = false;

        // The preview: a sphere shaded with the material, rebuilt only when
        // the type, snippet, displacement, scale or graph changes.
        let key = shader::material_key(&material_values);
        let mut preview = None;
        if key != self.mat_preview_key || self.mat_texture.is_none() {
            let (material, _) = shader::compile_material(&material_values);
            let mut layer = lop::Layer::new("preview");
            layer.set_prim(lop::Prim::new("/root/sphere", "Sphere"));
            let stage = lop::Stage::new(layer);
            let (meshes, _) = matrender::scene_from_stage(&stage, &material);
            let camera = shader::preview_camera();
            let lights = shader::preview_lights();
            let (frame, _) =
                matrender::render(&meshes, &camera, &lights, glam::Vec3::splat(0.04), 96, 96);
            preview = Some(frame);
            self.mat_preview_key = key;
        }
        let (material_summary, compile_error) = match shader::compile_material(&material_values) {
            (material, error) => (material, error.or_else(crate::vex::take_texture_error)),
        };
        let material_type = material_values.iv(shader::P_TYPE) as usize;

        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("Material network")
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            let summary = if material_type == 1 {
                let displacement = if material_values.iv(shader::P_DISPLACE) == 1 {
                    " + VEX displacement"
                } else {
                    ""
                };
                format!("VEX Surface{displacement} · 1 step")
            } else if material_type == 2 {
                format!(
                    "VOP Network · {} nodes · {} steps",
                    vop_graph.nodes.len(),
                    material_summary.steps()
                )
            } else {
                format!(
                    "{} nodes · {} steps",
                    graph.nodes.len(),
                    material_summary.steps()
                )
            };
            toolbar_text(ui, &summary, title.as_deref());
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Preview");
                    ui.label(
                        RichText::new("a sphere shaded with this material")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let preview_size = if material_type == 1 { 120.0 } else { 160.0 };
                if let Some(preview) = &preview {
                    let colors = egui::ColorImage::from_rgba_unmultiplied(
                        [preview.width as usize, preview.height as usize],
                        &preview.to_rgba8(),
                    );
                    let handle = match &mut self.mat_texture {
                        Some(handle) => {
                            handle.set(colors, egui::TextureOptions::LINEAR);
                            handle
                        }
                        None => self.mat_texture.insert(ui.ctx().load_texture(
                            "mat-preview",
                            colors,
                            egui::TextureOptions::LINEAR,
                        )),
                    };
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::splat(preview_size), Sense::hover());
                    ui.painter().image(
                        handle.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        theme::tint(),
                    );
                } else if let Some(handle) = &self.mat_texture {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::splat(preview_size), Sense::hover());
                    ui.painter().image(
                        handle.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        theme::tint(),
                    );
                }
                // The flat status line, like the CHOP and COP VEX panes.
                let (status, color) = match &compile_error {
                    Some(error) => (error.clone(), theme::down()),
                    None => ("No error".to_string(), theme::text_muted()),
                };
                ui.label(RichText::new(status).font(theme::body_small()).color(color));

                if !is_mat {
                    ui.label(
                        RichText::new("Select a Material Network operator to edit its graph.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    return;
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Material");
                    let names = ["Graph", "VEX Surface", "VOP Network"];
                    if let Some(picked) = choice_select(ui, "mat-type", &names, material_type, 116.0)
                    {
                        material_values.0[shader::P_TYPE] = Value::Enum(picked);
                    }
                });

                if material_type == 1 {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "VEX Surface");
                        ui.label(
                            RichText::new("@P @N @uv @I @L @Cd → @Cd @refl @rough @emit @alpha")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    });
                    if let Some(Value::Text(text)) =
                        material_values.0.get_mut(shader::P_VEXPRESSION)
                    {
                        let width = ui.available_width().max(160.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(width, 0.0),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.set_width(width);
                                ui::code_editor(ui, text, 6, "VEXpression");
                            },
                        );
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Displacement");
                        let displacement = material_values.iv(shader::P_DISPLACE) as usize;
                        let labels = ["None", "VEX"];
                        if let Some(picked) =
                            choice_select(ui, "mat-displace", &labels, displacement, 76.0)
                        {
                            material_values.0[shader::P_DISPLACE] = Value::Enum(picked);
                        }
                    });
                    if material_values.iv(shader::P_DISPLACE) == 1 {
                        if let Some(Value::Text(text)) =
                            material_values.0.get_mut(shader::P_DISPLACEMENT)
                        {
                            let width = ui.available_width().max(160.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(width, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(width);
                                    ui::code_editor(
                                        ui,
                                        text,
                                        4,
                                        "Displacement VEXpression: write @P along @N",
                                    );
                                },
                            );
                        }
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Displacement Scale")
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                            if let Some(Value::Float(scale)) =
                                material_values.0.get_mut(shader::P_DISPLACEMENT_SCALE)
                            {
                                theme::value_slider_sized(
                                    ui,
                                    scale,
                                    0.0..=shader::MAX_DISPLACEMENT_SCALE,
                                    150.0,
                                    false,
                                );
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{:.2} clamp",
                                    material_values.f(shader::P_DISPLACEMENT_SCALE)
                                ))
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                            );
                        });
                    }
                } else if material_type == 2 {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "VOP Network");
                        ui.label(
                            RichText::new("Output targets Cd and rough set the surface")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    });
                    if !is_mat {
                        ui.label(
                            RichText::new(
                                "Select a Material Network operator to edit its network.",
                            )
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                        );
                    } else {
                        let mat_many_key = egui::Id::new("mat-vop-many");
                        let mut mat_many = ui
                            .data(|data| data.get_temp::<Vec<u32>>(mat_many_key))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(
                                "Drag: move (snap 10, alignment guides) · Shift+drag empty: add to selection · F: frame · Ctrl+Z / Ctrl+Shift+Z: undo/redo",
                            )
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                        );
                        if vop_canvas(
                            ui,
                            &mut vop_graph,
                            &mut self.mat_selected,
                            &mut mat_many,
                            self.vop_link,
                            None,
                            None,
                            &mat_canvas_key,
                            false,
                            self.vop_history,
                        ) {
                            store_vop_graph(&mut material_values, &vop_graph);
                        }
                        ui.data_mut(|data| data.insert_temp(mat_many_key, mat_many));
                        ui.horizontal(|ui| {
                            let mut add: Option<vop::VopKind> = None;
                            let options: Vec<&str> =
                                vop::VopKind::ALL.iter().map(|kind| kind.name()).collect();
                            let mut chosen = 0usize;
                            if ui::select(ui, "mat-vop-add", &mut chosen, &options, 116.0) {
                                add = vop::VopKind::ALL.get(chosen).copied();
                            }
                            if let Some(kind) = add {
                                let id = vop_graph.add(kind);
                                self.mat_selected = id;
                                store_vop_graph(&mut material_values, &vop_graph);
                            }
                        });
                        ui.horizontal(|ui| {
                            theme::overline(ui, "Selected node");
                        });
                        let mut selected = self.mat_selected;
                        if vop_properties_ui(ui, &mut vop_graph, &mut selected, None) {
                            self.mat_selected = selected;
                            store_vop_graph(&mut material_values, &vop_graph);
                        }
                    }
                } else {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Graph");
                        let output = graph.output_node().unwrap_or(0);
                        ui.label(
                            RichText::new(format!(
                                "{} nodes · output {}",
                                graph.nodes.len(),
                                output
                            ))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                        );
                    });
                    if !is_mat {
                        ui.label(
                            RichText::new("Select a Material Network operator to edit its graph.")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                        return;
                    }
                    for node in &graph.nodes {
                        let wires = if node.inputs.is_empty() {
                            "no input".to_string()
                        } else {
                            node.inputs
                                .iter()
                                .enumerate()
                                .map(|(slot, source)| match source {
                                    Some(source) => format!("in{slot} ← {source}"),
                                    None => format!("in{slot} ← –"),
                                })
                                .collect::<Vec<_>>()
                                .join("  ")
                        };
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(
                                    self.mat_selected == node.id,
                                    format!("{}  {}", node.id, node.kind),
                                )
                                .clicked()
                            {
                                self.mat_selected = node.id;
                            }
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("{} · {}", wires, node.label()))
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                )
                                .wrap(),
                            );
                        });
                    }

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Selected node");
                        ui.label(
                            RichText::new("type, name, wires and values")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    });
                    let selected_id = self.mat_selected;
                    let mut remove: Option<u32> = None;
                    let mut wires: Vec<(usize, Option<u32>)> = Vec::new();
                    let mut values: Vec<(usize, f32)> = Vec::new();
                    let mut rename: Option<String> = None;
                    if let Some(node) = graph.node(selected_id).cloned() {
                        ui.label(
                            RichText::new(format!("{}  ·  {}", node.kind, node.label()))
                                .font(theme::medium(12.0))
                                .color(theme::text_primary()),
                        );
                        if let Some(kind) = node.kind_of() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Name")
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut name = node.name.clone();
                                if ui::text_input_sized(ui, &mut name, "", 120.0, false).changed() {
                                    rename = Some(name);
                                }
                            });
                            let names = kind.input_names();
                            for slot in 0..names.len() {
                                let candidates: Vec<(u32, String)> = graph
                                    .candidates(selected_id, slot)
                                    .into_iter()
                                    .map(|id| {
                                        let label = graph
                                            .node(id)
                                            .map(|candidate| candidate.kind.clone())
                                            .unwrap_or_default();
                                        (id, label)
                                    })
                                    .collect();
                                let current = node.input(slot);
                                let mut picked = current;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(names[slot])
                                            .font(theme::label_small())
                                            .color(theme::text_muted()),
                                    );
                                    let width = (ui.available_width() - 6.0).clamp(100.0, 220.0);
                                    if let Some(choice) = source_select(
                                        ui,
                                        &format!("mat-in-{selected_id}-{slot}"),
                                        &candidates,
                                        current,
                                        width,
                                    ) {
                                        picked = choice;
                                    }
                                });
                                if picked != current {
                                    wires.push((slot, picked));
                                }
                            }
                            for (index, label) in kind.value_labels().iter().enumerate() {
                                let current = node.values.get(index).copied().unwrap_or(0.0);
                                let mut value = current;
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(*label)
                                            .font(theme::label_small())
                                            .color(theme::text_muted()),
                                    );
                                    match kind.value_choice(index) {
                                        Some(options) => {
                                            let opts: Vec<&str> =
                                                options.iter().map(|option| *option).collect();
                                            let width =
                                                (ui.available_width() - 6.0).clamp(90.0, 200.0);
                                            if let Some(choice) = choice_select(
                                                ui,
                                                &format!("mat-value-{selected_id}-{index}"),
                                                &opts,
                                                current as usize,
                                                width,
                                            ) {
                                                value = choice as f32;
                                            }
                                        }
                                        None => {
                                            ui::number_f32(ui, &mut value, 3, 0.04, 58.0);
                                        }
                                    }
                                });
                                if (value - current).abs() > f32::EPSILON {
                                    values.push((index, value));
                                }
                            }

                            // The number this node gives at a point on the preview
                            // sphere, which is how a Mix or a Fresnel is read while
                            // it is being authored.
                            if let Ok(material) = shader::SurfaceShader::compile(&graph) {
                                let surface = shader::Surface::facing(
                                    glam::Vec3::new(0.0, 1.0, 0.0),
                                    glam::Vec3::Y,
                                    glam::Vec3::new(0.35, 0.9, 0.45).normalize(),
                                    glam::Vec2::new(0.35, 0.65),
                                );
                                if let Some(value) = material.value_at(selected_id, &surface) {
                                    let text = match value {
                                        shader::Value::Float(value) => format!("{value:.4}"),
                                        shader::Value::Vector(vector) => {
                                            format!(
                                                "{:.3}  {:.3}  {:.3}",
                                                vector.x, vector.y, vector.z
                                            )
                                        }
                                    };
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Value at the preview point")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        );
                                        ui.label(
                                            RichText::new(text)
                                                .font(theme::body_small())
                                                .color(theme::text_primary()),
                                        );
                                    });
                                }
                            }
                        } else {
                            ui.label(
                                RichText::new(format!("{} is not a shading node kind", node.kind))
                                    .font(theme::body_small())
                                    .color(theme::down()),
                            );
                        }
                        if ui.button("Delete node").clicked() {
                            remove = Some(selected_id);
                        }
                    } else {
                        ui.label(
                            RichText::new("The graph is empty. Add a node below.")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                    }
                    for (slot, source) in wires {
                        graph.connect(selected_id, slot, source);
                        changed = true;
                    }
                    if let Some(node) = graph.node_mut(selected_id) {
                        if let Some(name) = rename {
                            node.name = name;
                            changed = true;
                        }
                        for (index, value) in values {
                            if node.values.len() <= index {
                                node.values.resize(index + 1, 0.0);
                            }
                            node.values[index] = value;
                            changed = true;
                        }
                    }
                    if let Some(id) = remove {
                        graph.remove(id);
                        self.mat_selected = graph.output_node().unwrap_or(0);
                        changed = true;
                    }

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Add node");
                        let mut add: Option<shader::ShaderKind> = None;
                        let options: Vec<&str> =
                            shader::ShaderKind::ALL.iter().map(|kind| kind.name()).collect();
                        let mut chosen = 0usize;
                        if ui::select(ui, "mat-add", &mut chosen, &options, 116.0) {
                            add = shader::ShaderKind::ALL.get(chosen).copied();
                        }
                        if let Some(kind) = add {
                            let id = graph.add(kind);
                            self.mat_selected = id;
                            changed = true;
                        }
                    });

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Output");
                        ui.label(
                            RichText::new("the node that answers the surface")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    });
                    let current = graph.output_node().unwrap_or(0);
                    let entries: Vec<(u32, String)> = graph
                        .nodes
                        .iter()
                        .map(|node| (node.id, node.kind.clone()))
                        .collect();
                    if let Some(Some(picked)) =
                        source_select(ui, "mat-output", &entries, Some(current), 150.0)
                    {
                        graph.output = Some(picked);
                        changed = true;
                    }
                }
            });

        if changed && material_type != 2 {
            shader::store_graph(&mut material_values, &graph);
        }
        if material_values != original_values {
            if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                if node.kind == NodeKind::MatNetwork {
                    node.params = material_values;
                    self.mutated = true;
                }
            }
        }
    }

    fn top_network(&mut self, ui: &mut egui::Ui) {
        let selected = *self.selected;
        let node = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::TopNetwork);
        let is_top = node.is_some();
        let mut graph = node
            .map(|node| top::graph_from_values(&node.params))
            .unwrap_or_default();
        let cache = node
            .map(|node| node.params.string(top::P_CACHE).to_string())
            .filter(|cache| !cache.trim().is_empty())
            .unwrap_or_else(|| "cache/top".to_string());
        let title = node.map(|node| node.title.clone());
        if self.top_selected == 0 {
            self.top_selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
        }
        let mut changed = false;
        let cook = self.top_cook.clone();

        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("TOP network")
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            let summary = match &cook {
                Some(cook) => format!(
                    "{} work items · {} output · {} nodes · cook {:.1} ms · order {:.1} ms · {} failed",
                    cook.items.len(),
                    cook.output_items().len(),
                    cook.nodes,
                    cook.cook_ms,
                    cook.order_ms,
                    cook.count_of(top::State::Failed)
                ),
                None => "not cooked yet".to_string(),
            };
            toolbar_text(ui, &summary, title.as_deref());
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                if !is_top {
                    ui.label(
                        RichText::new("Select a TOP Network operator to see its work items.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                }
                ui.horizontal(|ui| {
                    theme::overline(ui, "Work items");
                    if let Some(cook) = &cook {
                        let counts = cook.counts();
                        for (index, state) in top::State::ALL.iter().enumerate() {
                            let color = match state {
                                top::State::Failed => theme::down(),
                                _ => theme::text_muted(),
                            };
                            ui.label(
                                RichText::new(format!("{} {}", state.name(), counts[index]))
                                    .font(theme::label_small())
                                    .color(color),
                            );
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("cache {cache}"))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                    ui.label(
                        RichText::new("Workers")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                    let mut workers_shown = f64::from(self.top_workers);
                    if ui::stepper(ui, &mut workers_shown, 1.0..=16.0, 1.0, 0, 42.0) {
                        self.top_workers = workers_shown.round() as u32;
                    }
                    let workers = self.top_workers.max(1) as usize;
                    if ui.button("Cook").clicked() && is_top {
                        match top::cook(&graph, &top::Options::run(&cache).workers(workers)) {
                            Ok(cooked) => {
                                self.top_message =
                                    format!("{} items, {} ran", cooked.items.len(), cooked.ran);
                                self.top_selected =
                                    cooked.items.first().map(|item| item.id).unwrap_or(0);
                                self.top_cook = Some(cooked);
                            }
                            Err(error) => {
                                self.top_message = error;
                                self.top_cook = None;
                            }
                        }
                    }
                    if ui.button("Plan").clicked() && is_top {
                        match top::cook(&graph, &top::Options::plan(&cache).workers(workers)) {
                            Ok(cooked) => {
                                self.top_message = format!("{} items planned", cooked.items.len());
                                self.top_cook = Some(cooked);
                            }
                            Err(error) => {
                                self.top_message = error;
                                self.top_cook = None;
                            }
                        }
                    }
                    if !self.top_message.is_empty() {
                        ui.label(
                            RichText::new(&self.top_message)
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    }
                    if let Some(cook) = &cook
                        && let Some(log) = &cook.log_path
                    {
                        ui.label(
                            RichText::new(format!("log {}", log.display()))
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    }
                });

                if let Some(cook) = &cook {
                    ui.add_space(6.0);
                    for item in &cook.items {
                        let attrs = item
                            .attributes
                            .iter()
                            .filter(|(name, _)| name.as_str() != "os" && name.as_str() != "frame")
                            .map(|(name, value)| format!("{name}={}", value.as_text()))
                            .collect::<Vec<_>>()
                            .join(" ");
                        let label = if attrs.is_empty() {
                            format!(
                                "{:3}  {:9}  frame {:>4}  partition {}  index {}",
                                item.id,
                                item.state.name(),
                                item.frame,
                                item.partition,
                                item.index
                            )
                        } else {
                            format!(
                                "{:3}  {:9}  frame {:>4}  partition {}  index {}  {}",
                                item.id,
                                item.state.name(),
                                item.frame,
                                item.partition,
                                item.index,
                                attrs
                            )
                        };
                        let color = match item.state {
                            top::State::Failed => theme::down(),
                            top::State::Cached => theme::text_muted(),
                            _ => theme::text_primary(),
                        };
                        if ui
                            .selectable_label(
                                self.top_selected == item.id,
                                RichText::new(label).color(color),
                            )
                            .clicked()
                        {
                            self.top_selected = item.id;
                        }
                    }

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Selected item");
                        ui.label(
                            RichText::new("state, frame, attributes and files")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    });
                    if let Some(item) = cook.item(self.top_selected) {
                        ui.label(
                            RichText::new(format!(
                                "{:3}  {}  frame {} to {}  partition {}  index {}",
                                item.id,
                                item.state.name(),
                                item.frame,
                                item.frame_end,
                                item.partition,
                                item.index
                            ))
                            .font(theme::medium(12.0))
                            .color(theme::text_primary()),
                        );
                        if let Some(exit) = item.exit {
                            ui.label(
                                RichText::new(format!("exit code {exit}"))
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        if !item.log.is_empty() {
                            ui.label(
                                RichText::new(&item.log)
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        ui.label(
                            RichText::new(format!(
                                "inputs: {}",
                                item.inputs
                                    .iter()
                                    .map(|id| id.to_string())
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            ))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                        );
                        for (name, value) in &item.attributes {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(name)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                ui.label(
                                    RichText::new(value.as_text())
                                        .font(theme::body_small())
                                        .color(theme::text_primary()),
                                );
                            });
                        }
                        for file in &item.files {
                            ui.label(
                                RichText::new(file)
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                        }
                    } else {
                        ui.label(
                            RichText::new("no item selected")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                    }
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Nodes");
                    let output = graph.output_node().unwrap_or(0);
                    ui.label(
                        RichText::new(format!("{} nodes · output {output}", graph.nodes.len()))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                for node in &graph.nodes {
                    let wires = if node.inputs.is_empty() {
                        "no input".to_string()
                    } else {
                        node.inputs
                            .iter()
                            .enumerate()
                            .map(|(slot, source)| match source {
                                Some(source) => format!("in{slot} ← {source}"),
                                None => format!("in{slot} ← –"),
                            })
                            .collect::<Vec<_>>()
                            .join("  ")
                    };
                    let tag = if graph.output == Some(node.id) {
                        "  ·  output"
                    } else {
                        ""
                    };
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                self.top_node == node.id,
                                RichText::new(format!("{}  {}", node.id, node.label()))
                                    .font(theme::body_small())
                                    .color(theme::text_primary()),
                            )
                            .clicked()
                        {
                            self.top_node = node.id;
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{wires}{tag}"))
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            )
                            .wrap(),
                        );
                    });
                }

                // The selected node: its type, name, text and values, the same
                // way the other network panes show a node.
                let mut remove: Option<u32> = None;
                let mut edit: Option<top::TopNode> = None;
                if let Some(node) = graph.node(self.top_node).cloned() {
                    if let Some(kind) = node.kind_of() {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            theme::overline(ui, "Selected node");
                            ui.label(
                                RichText::new(kind.name())
                                    .font(theme::medium(12.0))
                                    .color(theme::text_primary()),
                            );
                        });
                        let mut working = node.clone();
                        let mut touched = false;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Name")
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                            if ui::text_input_sized(ui, &mut working.name, "", 120.0, false)
                                .changed()
                            {
                                touched = true;
                            }
                        });
                        let mut texts: Vec<(top::TextRole, String)> = Vec::new();
                        for role in [
                            top::TextRole::Pattern,
                            top::TextRole::Attribute,
                            top::TextRole::Variable,
                        ] {
                            let label = kind.text_label(role);
                            if label.is_empty() {
                                continue;
                            }
                            let mut text = match role {
                                top::TextRole::Pattern => working.pattern.clone(),
                                top::TextRole::Attribute => working.attribute.clone(),
                                top::TextRole::Variable => working.variable.clone(),
                            };
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(label)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                if ui::text_input_sized(ui, &mut text, "", 200.0, false).changed() {
                                    texts.push((role, text.clone()));
                                }
                            });
                        }
                        let mut values: Vec<(usize, f32)> = Vec::new();
                        for (index, label) in kind.value_labels().iter().enumerate() {
                            let current = working.values.get(index).copied().unwrap_or(0.0);
                            let mut value = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(*label)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                match kind.value_choice(index) {
                                    Some(options) => {
                                        let opts: Vec<&str> =
                                            options.iter().map(|option| *option).collect();
                                        let width = (ui.available_width() - 6.0).clamp(90.0, 200.0);
                                        if let Some(choice) = choice_select(
                                            ui,
                                            &format!("top-value-{}-{index}", self.top_node),
                                            &opts,
                                            current as usize,
                                            width,
                                        ) {
                                            value = choice as f32;
                                        }
                                    }
                                    None => {
                                        ui::number_f32(ui, &mut value, 3, 0.04, 58.0);
                                    }
                                }
                            });
                            if (value - current).abs() > f32::EPSILON {
                                values.push((index, value));
                            }
                        }
                        if !texts.is_empty() || !values.is_empty() || touched {
                            for (role, text) in texts {
                                match role {
                                    top::TextRole::Pattern => working.pattern = text,
                                    top::TextRole::Attribute => working.attribute = text,
                                    top::TextRole::Variable => working.variable = text,
                                }
                            }
                            for (index, value) in values {
                                while working.values.len() <= index {
                                    working.values.push(0.0);
                                }
                                working.values[index] = value;
                            }
                            edit = Some(working);
                        }
                        if ui.button("Remove node").clicked() {
                            remove = Some(node.id);
                        }
                    }
                }
                if let Some(removed) = remove {
                    graph.remove(removed);
                    self.top_node = 0;
                    changed = true;
                }
                if let Some(working) = edit {
                    if let Some(node) = graph.nodes.iter_mut().find(|node| node.id == working.id) {
                        *node = working;
                        changed = true;
                    }
                }
                ui.horizontal(|ui| {
                    let options: Vec<&str> =
                        top::TopKind::ALL.iter().map(|kind| kind.name()).collect();
                    if !options.is_empty() {
                        let mut chosen = 0usize;
                        if ui::select(ui, "top-add-node", &mut chosen, &options, 116.0)
                            && let Some(kind) = top::TopKind::ALL.get(chosen).copied()
                        {
                            let id = graph.add_node(kind, [0.0, 0.0]);
                            if let Some(output) = graph.output {
                                let _ = graph.connect(output, id, 0);
                            }
                            graph.output = Some(id);
                            changed = true;
                        }
                    }
                });
            });

        if changed {
            if let Some(id) = selected {
                if let Some(node) = self.graph.node_mut(id) {
                    if let Some(slot) = node.params.0.get_mut(top::P_GRAPH) {
                        *slot = Value::Text(graph.to_text());
                    }
                }
                self.graph.touch(id);
                self.mutated = true;
            }
        }
    }

    /// The COP pane: the picture from the last cook with its resolution and
    /// planes, the value under the cursor, the node list and the selected
    /// node's parameters.
    fn cop_network(&mut self, ui: &mut egui::Ui) {
        let selected = *self.selected;
        let is_cop = selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::CopNetwork);
        let mut graph = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::CopNetwork)
            .map(|node| cop::graph_from_values(&node.params))
            .unwrap_or_default();
        let title = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::CopNetwork)
            .map(|node| node.title.clone());
        let report = cop::last_report();
        let error = cop::last_error();
        let image = cop::last_image();
        let previews = cop::previews();
        let settings = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::CopNetwork)
            .map(|node| cop::Settings::from_values(&node.params));
        if self.cop_selected == 0 {
            self.cop_selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
        }
        let mut changed = false;

        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("COP network")
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            let summary = match &report {
                Some(report) => format!(
                    "{}x{} · {} · {} nodes · {} planes · {:.2} ms",
                    report.width,
                    report.height,
                    report.depth.name(),
                    report.nodes,
                    report.planes.len(),
                    report.milliseconds
                ),
                None => "not cooked yet".to_string(),
            };
            toolbar_text(ui, &summary, title.as_deref());
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Preview");
                    if let Some(report) = &report {
                        let planes = image
                            .as_ref()
                            .map(|image| image.plane_names().join(" "))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!(
                                "{} x {} · {} · {}",
                                report.width,
                                report.height,
                                report.depth.name(),
                                planes
                            ))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                        );
                    }
                });
                if let Some(error) = &error {
                    ui.label(
                        RichText::new(error)
                            .font(theme::body_small())
                            .color(theme::down()),
                    );
                }
                match &image {
                    Some(image) => {
                        // Fit the picture into a square box, keeping its shape.
                        let aspect = image.width as f32 / image.height.max(1) as f32;
                        let side = 220.0;
                        let size = if aspect >= 1.0 {
                            Vec2::new(side, side / aspect)
                        } else {
                            Vec2::new(side * aspect, side)
                        };
                        let colors = egui::ColorImage::from_rgba_unmultiplied(
                            [image.width as usize, image.height as usize],
                            &image.to_rgba8(),
                        );
                        let handle = match &mut self.cop_texture {
                            Some(handle) => {
                                handle.set(colors, egui::TextureOptions::NEAREST);
                                handle
                            }
                            None => self.cop_texture.insert(ui.ctx().load_texture(
                                "cop-preview",
                                colors,
                                egui::TextureOptions::NEAREST,
                            )),
                        };
                        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
                        ui.painter().image(
                            handle.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            theme::tint(),
                        );
                        if let Some(position) = response.hover_pos().filter(|p| rect.contains(*p)) {
                            let u = (position.x - rect.min.x) / rect.width();
                            let v = (position.y - rect.min.y) / rect.height();
                            let x = ((u * image.width as f32) as u32).min(image.width - 1);
                            let y = ((v * image.height as f32) as u32).min(image.height - 1);
                            let color = image.color(x, y);
                            let extra: Vec<String> = image
                                .planes
                                .iter()
                                .filter(|plane| !matches!(plane.name, "R" | "G" | "B" | "A"))
                                .filter_map(|plane| {
                                    image
                                        .at(plane.name, x, y)
                                        .map(|value| format!("{} {value:.3}", plane.name))
                                })
                                .collect();
                            ui.label(
                                RichText::new(format!(
                                    "{x},{y}  R {:.3}  G {:.3}  B {:.3}  A {:.3}{}",
                                    color[0],
                                    color[1],
                                    color[2],
                                    color[3],
                                    if extra.is_empty() {
                                        String::new()
                                    } else {
                                        format!("  {}", extra.join("  "))
                                    }
                                ))
                                .font(theme::label_small())
                                .color(theme::text_primary()),
                            );
                        } else {
                            ui.label(
                                RichText::new("hover the picture to read a pixel")
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                        }
                    }
                    None => empty_state(
                        ui,
                        "COP Network",
                        "Cook a COP Network operator to show its picture.",
                    ),
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Output PNG");
                    ui::text_input_sized(ui, &mut self.cop_out_path, "", 150.0, false);
                    if ui.button("Write PNG").clicked() {
                        let out_path = self.cop_out_path.trim().to_string();
                        match &settings {
                            None => self.cop_message = "no COP Network selected".to_string(),
                            Some(settings) => match cop::run(&graph, settings) {
                                Ok((picture, _)) => {
                                    match cop::write_png(std::path::Path::new(&out_path), &picture)
                                    {
                                        Ok(()) => self.cop_message = format!("wrote {out_path}"),
                                        Err(error) => self.cop_message = error,
                                    }
                                }
                                Err(error) => self.cop_message = error,
                            },
                        }
                    }
                });
                if !self.cop_message.is_empty() {
                    ui.label(
                        RichText::new(&self.cop_message)
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                }

                if let Some(report) = &report {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Planes");
                        ui.label(
                            RichText::new("min, max and mean of every plane")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    });
                    for plane in &report.planes {
                        ui.label(
                            RichText::new(format!(
                                "{}  {:.3} - {:.3}  mean {:.3}",
                                plane.name, plane.min, plane.max, plane.mean
                            ))
                            .font(theme::body_small())
                            .color(theme::text_primary()),
                        );
                    }
                    for write in &report.writes {
                        ui.label(
                            RichText::new(format!("wrote {write}"))
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    }
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Graph");
                    let output = graph.output_node().unwrap_or(0);
                    ui.label(
                        RichText::new(format!("{} nodes · output {}", graph.nodes.len(), output))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if !is_cop {
                    ui.label(
                        RichText::new("Select a COP Network operator to edit its graph.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    return;
                }
                for node in &graph.nodes {
                    let wires = if node.inputs.is_empty() {
                        "no input".to_string()
                    } else {
                        node.inputs
                            .iter()
                            .enumerate()
                            .map(|(slot, source)| match source {
                                Some(source) => format!("in{slot} ← {source}"),
                                None => format!("in{slot} ← –"),
                            })
                            .collect::<Vec<_>>()
                            .join("  ")
                    };
                    ui.horizontal(|ui| {
                        if let Some((_, thumb)) = previews.iter().find(|(id, _)| *id == node.id) {
                            let colors = egui::ColorImage::from_rgba_unmultiplied(
                                [thumb.width as usize, thumb.height as usize],
                                &thumb.to_rgba8(),
                            );
                            if let Some(handle) = self.cop_thumbs.get_mut(&node.id) {
                                handle.set(colors, egui::TextureOptions::NEAREST);
                            } else {
                                let handle = ui.ctx().load_texture(
                                    format!("cop-thumb-{}", node.id),
                                    colors,
                                    egui::TextureOptions::NEAREST,
                                );
                                self.cop_thumbs.insert(node.id, handle);
                            }
                            if let Some(handle) = self.cop_thumbs.get(&node.id) {
                                let aspect = thumb.width as f32 / thumb.height.max(1) as f32;
                                let size = Vec2::new(44.0 * aspect.clamp(0.5, 1.6), 32.0);
                                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                                ui.painter().image(
                                    handle.id(),
                                    rect,
                                    egui::Rect::from_min_max(
                                        egui::pos2(0.0, 0.0),
                                        egui::pos2(1.0, 1.0),
                                    ),
                                    theme::tint(),
                                );
                            }
                        }
                        if ui
                            .selectable_label(
                                self.cop_selected == node.id,
                                format!("{}  {}", node.id, node.kind),
                            )
                            .clicked()
                        {
                            self.cop_selected = node.id;
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("{} · {}", wires, node.label()))
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            )
                            .wrap(),
                        );
                    });
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Selected node");
                    ui.label(
                        RichText::new("type, name, path and values")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let selected_id = self.cop_selected;
                let mut remove: Option<u32> = None;
                let mut wires: Vec<(usize, Option<u32>)> = Vec::new();
                let mut values: Vec<(usize, f32)> = Vec::new();
                let mut rename: Option<String> = None;
                let mut text: Option<String> = None;
                if let Some(node) = graph.node(selected_id).cloned() {
                    ui.label(
                        RichText::new(format!("{}  ·  {}", node.kind, node.label()))
                            .font(theme::medium(12.0))
                            .color(theme::text_primary()),
                    );
                    if let Some(kind) = node.kind_of() {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Name")
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                            let mut name = node.name.clone();
                            if ui::text_input_sized(ui, &mut name, "", 120.0, false).changed() {
                                rename = Some(name);
                            }
                        });
                        if let Some(label) = kind.text_label() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(label)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut current = node.text.clone();
                                let vex = matches!(
                                    kind,
                                    cop::CopKind::VexGenerator | cop::CopKind::VexFilter
                                );
                                let hint = if kind == cop::CopKind::Subnet {
                                    "a nested COP graph in JSON"
                                } else if vex {
                                    "a VEX snippet, for example @Cd = { $U, $V, 0.5 };"
                                } else if kind == cop::CopKind::Render {
                                    "a SOP node type, for example Torus"
                                } else {
                                    "a .png path"
                                };
                                let width = if vex { 660.0 } else { 200.0 };
                                if ui::text_input_sized(ui, &mut current, hint, width, false)
                                    .changed()
                                {
                                    text = Some(current);
                                }
                            });
                            if matches!(kind, cop::CopKind::VexGenerator | cop::CopKind::VexFilter)
                            {
                                let (line, color) = match cop::last_vex_error() {
                                    Some(error) => (error, theme::down()),
                                    None => ("No error".to_string(), theme::text_muted()),
                                };
                                ui.label(
                                    RichText::new(line).font(theme::body_small()).color(color),
                                );
                            }
                        }
                        let names = kind.input_names();
                        for slot in 0..names.len() {
                            let candidates: Vec<(u32, String)> = graph
                                .candidates(selected_id, slot)
                                .into_iter()
                                .map(|id| {
                                    let label = graph
                                        .node(id)
                                        .map(|candidate| candidate.kind.clone())
                                        .unwrap_or_default();
                                    (id, label)
                                })
                                .collect();
                            let current = node.input(slot);
                            let mut picked = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(names[slot])
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let width = (ui.available_width() - 6.0).clamp(100.0, 220.0);
                                if let Some(choice) = source_select(
                                    ui,
                                    &format!("cop-in-{selected_id}-{slot}"),
                                    &candidates,
                                    current,
                                    width,
                                ) {
                                    picked = choice;
                                }
                            });
                            if picked != current {
                                wires.push((slot, picked));
                            }
                        }
                        let mut ramp_gradient = if kind == cop::CopKind::Ramp {
                            let channel = |index: usize| {
                                node.values
                                    .get(index)
                                    .copied()
                                    .unwrap_or(0.0)
                                    .clamp(0.0, 1.0)
                            };
                            Some(ui::Gradient {
                                stops: vec![
                                    ui::GradientStop {
                                        position: 0.0,
                                        color: [channel(2), channel(3), channel(4)],
                                    },
                                    ui::GradientStop {
                                        position: 1.0,
                                        color: [channel(5), channel(6), channel(7)],
                                    },
                                ],
                            })
                        } else {
                            None
                        };
                        for (index, label) in kind.value_labels().iter().enumerate() {
                            if kind == cop::CopKind::Ramp && (2..=7).contains(&index) {
                                if index == 2 {
                                    if let Some(gradient) = &mut ramp_gradient {
                                        ui.label(
                                            RichText::new("Ramp colours")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        );
                                        if ui::gradient_editor(
                                            ui,
                                            &format!("cop-ramp-{selected_id}"),
                                            gradient,
                                        ) {
                                            let from = gradient.sample(0.0);
                                            let to = gradient.sample(1.0);
                                            values.push((2, from[0]));
                                            values.push((3, from[1]));
                                            values.push((4, from[2]));
                                            values.push((5, to[0]));
                                            values.push((6, to[1]));
                                            values.push((7, to[2]));
                                        }
                                    }
                                }
                                continue;
                            }
                            let current = node.values.get(index).copied().unwrap_or(0.0);
                            let mut value = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(*label)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                match kind.value_choice(index) {
                                    Some(options) => {
                                        let opts: Vec<&str> =
                                            options.iter().map(|option| *option).collect();
                                        let width = (ui.available_width() - 6.0).clamp(90.0, 200.0);
                                        if let Some(choice) = choice_select(
                                            ui,
                                            &format!("cop-value-{selected_id}-{index}"),
                                            &opts,
                                            current as usize,
                                            width,
                                        ) {
                                            value = choice as f32;
                                        }
                                    }
                                    None => {
                                        ui::number_f32(ui, &mut value, 3, 0.04, 58.0);
                                    }
                                }
                            });
                            if (value - current).abs() > f32::EPSILON {
                                values.push((index, value));
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new(format!("{} is not a COP node kind", node.kind))
                                .font(theme::body_small())
                                .color(theme::down()),
                        );
                    }
                    if ui.button("Delete node").clicked() {
                        remove = Some(selected_id);
                    }
                } else {
                    ui.label(
                        RichText::new("The graph is empty. Add a node below.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                }
                for (slot, source) in wires {
                    graph.connect(selected_id, slot, source);
                    changed = true;
                }
                if let Some(node) = graph.node_mut(selected_id) {
                    if let Some(name) = rename {
                        node.name = name;
                        changed = true;
                    }
                    if let Some(current) = text {
                        node.text = current;
                        changed = true;
                    }
                    for (index, value) in values {
                        if node.values.len() <= index {
                            node.values.resize(index + 1, 0.0);
                        }
                        node.values[index] = value;
                        changed = true;
                    }
                }
                if let Some(id) = remove {
                    graph.remove(id);
                    self.cop_selected = graph.output_node().unwrap_or(0);
                    changed = true;
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Add node");
                    let mut add: Option<cop::CopKind> = None;
                    let options: Vec<&str> =
                        cop::CopKind::ALL.iter().map(|kind| kind.name()).collect();
                    let mut chosen = 0usize;
                    if ui::select(ui, "cop-add", &mut chosen, &options, 116.0) {
                        add = cop::CopKind::ALL.get(chosen).copied();
                    }
                    if let Some(kind) = add {
                        let id = graph.add(kind);
                        self.cop_selected = id;
                        changed = true;
                    }
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Output");
                    ui.label(
                        RichText::new("the node whose picture leaves the network")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let current = graph.output_node().unwrap_or(0);
                let entries: Vec<(u32, String)> = graph
                    .nodes
                    .iter()
                    .map(|node| (node.id, node.kind.clone()))
                    .collect();
                if let Some(Some(picked)) =
                    source_select(ui, "cop-output", &entries, Some(current), 150.0)
                {
                    graph.output = Some(picked);
                    changed = true;
                }
            });

        if changed {
            if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                cop::store_graph(&mut node.params, &graph);
            }
            self.mutated = true;
        }
    }

    /// The LOP pane: the flattened prim list of the last cook, the layer list,
    /// the graph's nodes and the selected node's parameters. A stage description
    /// is play-free, so there is no transport bar.
    fn lop_network(&mut self, ui: &mut egui::Ui) {
        let selected = *self.selected;
        let is_lop = selected
            .and_then(|id| self.graph.node(id))
            .is_some_and(|node| node.kind == NodeKind::LopNetwork);
        let mut graph = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::LopNetwork)
            .map(|node| lop::graph_from_values(&node.params))
            .unwrap_or_default();
        let title = selected
            .and_then(|id| self.graph.node(id))
            .filter(|node| node.kind == NodeKind::LopNetwork)
            .map(|node| node.title.clone());
        let report = lop::last_report();
        let error = lop::last_error();
        if self.lop_selected == 0 {
            self.lop_selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
        }
        let mut changed = false;

        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("LOP network")
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            let summary = match &report {
                Some(report) => format!(
                    "{} nodes · {} layers · {} prims · cook {:.2} ms · flatten {:.2} ms",
                    report.nodes,
                    report.layers,
                    report.prims,
                    report.milliseconds,
                    report.flatten_milliseconds
                ),
                None => "not cooked yet".to_string(),
            };
            toolbar_text(ui, &summary, title.as_deref());
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    theme::overline(ui, "Flattened stage");
                    ui.label(
                        RichText::new("the composed prims, strongest opinion first")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if let Some(error) = &error {
                    ui.label(
                        RichText::new(error)
                            .font(theme::body_small())
                            .color(theme::down()),
                    );
                }
                match &report {
                    Some(report) => {
                        let count = report.summaries.len();
                        if count == 0 {
                            ui.label(
                                RichText::new("The stage has no prims yet.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        for (index, prim) in report.summaries.iter().enumerate() {
                            if ui
                                .selectable_label(
                                    self.lop_prim == index,
                                    format!("{:>2}  {}  ({})", index + 1, prim.path, prim.kind),
                                )
                                .clicked()
                            {
                                self.lop_prim = index;
                            }
                        }
                    }
                    None => empty_state(
                        ui,
                        "LOP Network",
                        "Cook a LOP Network operator to describe its stage.",
                    ),
                }

                if let Some(report) = &report {
                    if let Some(prim) = report.summaries.get(self.lop_prim) {
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            theme::overline(ui, "Prim attributes");
                            ui.label(
                                RichText::new(format!("{} ({})", prim.path, prim.kind))
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            );
                        });
                        if prim.attributes.is_empty() {
                            ui.label(
                                RichText::new("This prim carries no attributes.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        for (name, value) in &prim.attributes {
                            ui.label(
                                RichText::new(format!("{name} = {value}"))
                                    .font(theme::body_small())
                                    .color(theme::text_primary()),
                            );
                        }
                    }
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Graph");
                    let output = graph.output_node().unwrap_or(0);
                    ui.label(
                        RichText::new(format!("{} nodes · output {}", graph.nodes.len(), output))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                if !is_lop {
                    ui.label(
                        RichText::new("Select a LOP Network operator to edit its graph.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    return;
                }
                for node in &graph.nodes {
                    let wires = if node.inputs.is_empty() {
                        "no input".to_string()
                    } else {
                        node.inputs
                            .iter()
                            .enumerate()
                            .map(|(slot, source)| match source {
                                Some(source) => format!("in{slot} ← {source}"),
                                None => format!("in{slot} ← –"),
                            })
                            .collect::<Vec<_>>()
                            .join("  ")
                    };
                    let label = if node.name.trim().is_empty() {
                        node.kind.clone()
                    } else {
                        format!("{} {}", node.kind, node.name)
                    };
                    ui.horizontal(|ui| {
                        if ui
                            .selectable_label(
                                self.lop_selected == node.id,
                                format!("{}  {}", node.id, label),
                            )
                            .clicked()
                        {
                            self.lop_selected = node.id;
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(wires)
                                    .font(theme::label_small())
                                    .color(theme::text_muted()),
                            )
                            .wrap(),
                        );
                    });
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Selected node");
                    ui.label(
                        RichText::new("type and parameters")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let selected_id = self.lop_selected;
                let mut remove: Option<u32> = None;
                let mut wires: Vec<(usize, Option<u32>)> = Vec::new();
                let mut values: Vec<(usize, f32)> = Vec::new();
                let mut fields: Vec<(usize, String)> = Vec::new();
                if let Some(node) = graph.node(selected_id).cloned() {
                    ui.label(
                        RichText::new(node.kind.clone())
                            .font(theme::medium(12.0))
                            .color(theme::text_primary()),
                    );
                    if let Some(kind) = node.kind_of() {
                        let string_fields: [(usize, &str, String); 3] = [
                            (0, kind.name_label(), node.name.clone()),
                            (1, kind.path_label(), node.path.clone()),
                            (2, kind.attribute_label(), node.attribute.clone()),
                        ];
                        for (slot, label, current) in string_fields {
                            if label.is_empty() {
                                continue;
                            }
                            let has_choice = kind == lop::LopKind::Modify && slot == 2;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(label)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                if has_choice {
                                    let options = [
                                        "Xform", "Scope", "Mesh", "Cube", "Sphere", "Material",
                                        "Shader",
                                    ];
                                    let names = [
                                        "Xform", "Scope", "Mesh", "Cube", "Sphere", "Material",
                                        "Shader",
                                    ];
                                    let chosen = names
                                        .iter()
                                        .position(|name| *name == current.as_str())
                                        .unwrap_or(0);
                                    if let Some(choice) = choice_select(
                                        ui,
                                        &format!("lop-type-{selected_id}"),
                                        &names,
                                        chosen,
                                        104.0,
                                    ) {
                                        let picked = names[choice].to_string();
                                        if picked != current {
                                            fields.push((slot, picked));
                                        }
                                    }
                                } else if kind == lop::LopKind::Subnet && slot == 1 {
                                    ui.label(
                                        RichText::new(if current.is_empty() {
                                            "empty graph"
                                        } else {
                                            "nested graph"
                                        })
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                    );
                                } else {
                                    let mut text = current.clone();
                                    let width = if slot == 1 { 200.0 } else { 150.0 };
                                    if ui::text_input_sized(ui, &mut text, "", width, false)
                                        .changed()
                                    {
                                        fields.push((slot, text));
                                    }
                                }
                            });
                        }
                        if kind == lop::LopKind::Modify {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Token value")
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let mut text = node.value.clone();
                                if ui::text_input_sized(ui, &mut text, "", 150.0, false).changed() {
                                    fields.push((3, text));
                                }
                            });
                        }
                        let names = kind.input_names();
                        for slot in 0..names.len() {
                            let candidates: Vec<(u32, String)> = graph
                                .candidates(selected_id, slot)
                                .into_iter()
                                .map(|id| {
                                    let label = graph
                                        .node(id)
                                        .map(|candidate| candidate.kind.clone())
                                        .unwrap_or_default();
                                    (id, label)
                                })
                                .collect();
                            let current = node.input(slot);
                            let mut picked = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(names[slot])
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let width = (ui.available_width() - 6.0).clamp(100.0, 220.0);
                                if let Some(choice) = source_select(
                                    ui,
                                    &format!("lop-in-{selected_id}-{slot}"),
                                    &candidates,
                                    current,
                                    width,
                                ) {
                                    picked = choice;
                                }
                            });
                            if picked != current {
                                wires.push((slot, picked));
                            }
                        }
                        for (index, label) in kind.value_labels().iter().enumerate() {
                            let current = node.values.get(index).copied().unwrap_or(0.0);
                            let mut value = current;
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(*label)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                match kind.value_choice(index) {
                                    Some(options) => {
                                        let opts: Vec<&str> =
                                            options.iter().map(|option| *option).collect();
                                        let width = (ui.available_width() - 6.0).clamp(90.0, 200.0);
                                        if let Some(choice) = choice_select(
                                            ui,
                                            &format!("lop-value-{selected_id}-{index}"),
                                            &opts,
                                            current as usize,
                                            width,
                                        ) {
                                            value = choice as f32;
                                        }
                                    }
                                    None => {
                                        ui::number_f32(ui, &mut value, 3, 0.04, 58.0);
                                    }
                                }
                            });
                            if (value - current).abs() > f32::EPSILON {
                                values.push((index, value));
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new(format!("{} is not a LOP node kind", node.kind))
                                .font(theme::body_small())
                                .color(theme::down()),
                        );
                    }
                    if ui.button("Delete node").clicked() {
                        remove = Some(selected_id);
                    }
                } else {
                    ui.label(
                        RichText::new("The graph is empty. Add a node below.")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                }
                for (slot, source) in wires {
                    graph.connect(selected_id, slot, source);
                    changed = true;
                }
                if let Some(node) = graph.node_mut(selected_id) {
                    for (slot, text) in fields {
                        match slot {
                            0 => node.name = text,
                            1 => node.path = text,
                            2 => node.attribute = text,
                            _ => node.value = text,
                        }
                        changed = true;
                    }
                    for (index, value) in values {
                        if node.values.len() <= index {
                            node.values.resize(index + 1, 0.0);
                        }
                        node.values[index] = value;
                    }
                }
                if let Some(id) = remove {
                    graph.remove(id);
                    self.lop_selected = graph.output_node().unwrap_or(0);
                    changed = true;
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Add node");
                    let mut add: Option<lop::LopKind> = None;
                    let options: Vec<&str> =
                        lop::LopKind::ALL.iter().map(|kind| kind.name()).collect();
                    let mut chosen = 0usize;
                    if ui::select(ui, "lop-add", &mut chosen, &options, 116.0) {
                        add = lop::LopKind::ALL.get(chosen).copied();
                    }
                    if let Some(kind) = add {
                        let id = graph.add(kind);
                        self.lop_selected = id;
                        changed = true;
                    }
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    theme::overline(ui, "Output node");
                    ui.label(
                        RichText::new("the stage that leaves the network")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                });
                let current = graph.output_node().unwrap_or(0);
                let entries: Vec<(u32, String)> = graph
                    .nodes
                    .iter()
                    .map(|node| (node.id, node.kind.clone()))
                    .collect();
                if let Some(Some(picked)) =
                    source_select(ui, "lop-output", &entries, Some(current), 150.0)
                {
                    graph.output = Some(picked);
                    changed = true;
                }

                if let Some(report) = &report {
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        theme::overline(ui, "Flattened USD");
                        ui.label(
                            RichText::new("the text written to .usda")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    });
                    let head: Vec<&str> = report.flat_text.lines().take(40).collect();
                    ui.label(
                        RichText::new(head.join("\n"))
                            .font(theme::mono(11.0))
                            .color(theme::text_muted()),
                    );
                }
            });

        if changed {
            if let Some(node) = selected.and_then(|id| self.graph.node_mut(id)) {
                lop::store_graph(&mut node.params, &graph);
            }
            self.mutated = true;
        }
    }
}

fn tet_table(ui: &mut egui::Ui, state: &fem::FemState) {
    egui::Grid::new("fem-bodies")
        .num_columns(7)
        .striped(true)
        .spacing([14.0, 3.0])
        .show(ui, |ui| {
            for header in [
                "ID",
                "Body",
                "Tets",
                "Pinned",
                "Speed",
                "Displaced",
                "Lowest Y",
            ] {
                ui.label(
                    RichText::new(header)
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                );
            }
            ui.end_row();
            for body in state.bodies.iter().take(50) {
                let lowest = body
                    .positions
                    .iter()
                    .map(|position| position.y)
                    .fold(f32::MAX, f32::min);
                for cell in [
                    format!("{}", body.id),
                    body.name.clone(),
                    format!("{}", body.tet_count()),
                    format!("{}", body.pinned_count()),
                    format!("{:.2}", body.mean_speed()),
                    format!("{:.3}", body.max_displacement()),
                    format!("{lowest:.2}"),
                ] {
                    ui.label(
                        RichText::new(cell)
                            .font(theme::body_small())
                            .color(theme::text_primary()),
                    );
                }
                ui.end_row();
            }
        });
}

fn particle_table(ui: &mut egui::Ui, state: &pop::PopState) {
    let widths = ui::column_widths(
        ui.available_width().max(260.0),
        &[1.0, 1.0, 1.1, 1.1, 1.3, 3.2],
    );
    let columns = [
        ui::Column::new("ID", widths[0]).right(),
        ui::Column::new("Group", widths[1]).right(),
        ui::Column::new("Age", widths[2]).right(),
        ui::Column::new("Life", widths[3]).right(),
        ui::Column::new("Speed", widths[4]).right(),
        ui::Column::new("Position", widths[5]),
    ];
    let rows: Vec<Vec<String>> = state
        .particles
        .iter()
        .take(300)
        .map(|particle| {
            vec![
                format!("{}", particle.id),
                format!("{}", particle.group),
                format!("{:.2}", particle.age),
                format!("{:.2}", particle.life),
                format!("{:.2}", particle.velocity.length()),
                format!(
                    "{:.2}, {:.2}, {:.2}",
                    particle.position.x, particle.position.y, particle.position.z
                ),
            ]
        })
        .collect();
    let mut selected: Option<usize> = ui
        .ctx()
        .data(|d| d.get_temp(egui::Id::new(("pop-particles-selected", ui.id()))));
    ui::table(ui, "pop-particles", &columns, &rows, &mut selected, 210.0);
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::new(("pop-particles-selected", ui.id())), selected);
    });
}

/// The VOP network editor inside the POP pane: the node list with wires, the
/// selected node's inputs and values, an add node menu and the write-back
/// outputs. Edits change `graph`; the caller stores it in the node parameter.
fn pop_vop_editor(ui: &mut egui::Ui, graph: &mut pop_vop::Graph, selected: &mut u32) {
    use crate::pop_vop::Kind;
    if graph.node(*selected).is_none() {
        *selected = graph
            .nodes
            .iter()
            .find(|node| !node.values.is_empty())
            .or_else(|| graph.nodes.first())
            .map(|node| node.id)
            .unwrap_or(0);
    }
    let output_kind = |id: u32| match graph.output_kind(id) {
        Some(socket) => socket.label().to_string(),
        None => "write back".to_string(),
    };
    ui.horizontal(|ui| {
        theme::overline(ui, "VOP graph");
        ui.label(
            RichText::new(format!("{} nodes", graph.nodes.len()))
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
    });
    for node in &graph.nodes {
        let kind = node.kind_of();
        let label = kind.map(Kind::label).unwrap_or(node.kind.as_str());
        let input_list = if node.inputs.is_empty() {
            "no input".to_string()
        } else {
            node.inputs
                .iter()
                .enumerate()
                .map(|(slot, source)| {
                    let name = kind
                        .and_then(|kind| kind.input_names().get(slot).copied())
                        .unwrap_or("in");
                    match source {
                        Some(source) => format!("{name} ← {source}"),
                        None => format!("{name} ← –"),
                    }
                })
                .collect::<Vec<_>>()
                .join("  ")
        };
        ui.horizontal(|ui| {
            if ui
                .selectable_label(*selected == node.id, format!("{}  {label}", node.id))
                .clicked()
            {
                *selected = node.id;
            }
            let kind_text = if kind.is_some_and(Kind::is_output) {
                "write back".to_string()
            } else {
                format!("out {}", output_kind(node.id))
            };
            ui.label(
                RichText::new(format!("{input_list} · {kind_text}"))
                    .font(theme::label_small())
                    .color(theme::text_muted()),
            );
        });
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        theme::overline(ui, "Selected VOP node");
        ui.label(
            RichText::new("type, wires and values")
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
    });
    let selected_id = *selected;
    let mut remove: Option<u32> = None;
    let mut wires: Vec<(usize, Option<u32>)> = Vec::new();
    let mut values: Vec<(usize, f32)> = Vec::new();
    if let Some(node) = graph.node(selected_id).cloned() {
        let kind = node.kind_of();
        let label = kind.map(Kind::label).unwrap_or(node.kind.as_str());
        ui.label(
            RichText::new(if kind.is_some_and(Kind::is_output) {
                label.to_string()
            } else {
                format!("{label}  ·  out {}", output_kind(selected_id))
            })
            .font(theme::medium(12.0))
            .color(theme::text_primary()),
        );
        if let Some(kind) = kind {
            let names = kind.input_names();
            let wants = kind.input_kinds();
            for slot in 0..names.len() {
                let candidates: Vec<(u32, String)> = graph
                    .candidates(selected_id, slot)
                    .into_iter()
                    .map(|id| {
                        let label = graph
                            .node(id)
                            .and_then(|candidate| candidate.kind_of())
                            .map(Kind::label)
                            .unwrap_or("node")
                            .to_string();
                        (id, label)
                    })
                    .collect();
                let current = node.input(slot);
                let wanted = wants.get(slot).copied().map(|w| w.label()).unwrap_or("");
                let mut picked = current;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} ({wanted})", names[slot]))
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                    let width = (ui.available_width() - 6.0).clamp(100.0, 220.0);
                    if let Some(choice) = source_select(
                        ui,
                        &format!("pop-vop-in-{selected_id}-{slot}"),
                        &candidates,
                        current,
                        width,
                    ) {
                        picked = choice;
                    }
                });
                if picked != current {
                    wires.push((slot, picked));
                }
            }
            let labels = kind.value_labels();
            for (index, label) in labels.iter().enumerate() {
                let current = node.values.get(index).copied().unwrap_or(0.0);
                let mut value = current;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(*label)
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                    match kind.value_choice(index) {
                        Some(options) => {
                            let opts: Vec<&str> = options.iter().map(|option| *option).collect();
                            let width = (ui.available_width() - 6.0).clamp(90.0, 200.0);
                            if let Some(choice) = choice_select(
                                ui,
                                &format!("pop-vop-value-{selected_id}-{index}"),
                                &opts,
                                current as usize,
                                width,
                            ) {
                                value = choice as f32;
                            }
                        }
                        None => {
                            ui::number_f32(ui, &mut value, 3, 0.04, 58.0);
                        }
                    }
                });
                if (value - current).abs() > f32::EPSILON {
                    values.push((index, value));
                }
            }
        }
        if ui.button("Delete node").clicked() {
            remove = Some(selected_id);
        }
    } else {
        ui.label(
            RichText::new("The VOP graph is empty. Add a node below.")
                .font(theme::body_small())
                .color(theme::text_muted()),
        );
    }
    for (slot, source) in wires {
        graph.connect(selected_id, slot, source);
    }
    if let Some(node) = graph.node_mut(selected_id) {
        for (index, value) in values {
            if node.values.len() <= index {
                node.values.resize(index + 1, 0.0);
            }
            node.values[index] = value;
        }
    }
    if let Some(id) = remove {
        graph.remove(id);
        *selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        theme::overline(ui, "Add VOP node");
        let mut add: Option<Kind> = None;
        let options: Vec<&str> = Kind::ALL.iter().map(|kind| kind.label()).collect();
        let mut chosen = 0usize;
        if ui::select(ui, "pop-vop-add", &mut chosen, &options, 116.0) {
            add = Kind::ALL.get(chosen).copied();
        }
        if let Some(kind) = add {
            *selected = graph.add(kind);
        }
    });

    ui.add_space(6.0);
    ui.horizontal(|ui| {
        theme::overline(ui, "Write back");
        ui.label(
            RichText::new("P, v, N or Cd")
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
    });
    let mut any_output = false;
    for kind in [Kind::OutputP, Kind::OutputV, Kind::OutputN, Kind::OutputCd] {
        for node in graph
            .nodes
            .iter()
            .filter(|node| node.kind_of() == Some(kind))
        {
            any_output = true;
            let attribute = kind.label().trim_start_matches("Output ");
            let source = match node.input(0) {
                Some(source) => match graph.node(source).and_then(|n| n.kind_of()) {
                    Some(source_kind) => format!("{source} {}", source_kind.label()),
                    None => format!("{source}"),
                },
                None => "—".to_string(),
            };
            ui.label(
                RichText::new(format!("@{attribute} ← {source}"))
                    .font(theme::body_small())
                    .color(theme::text_primary()),
            );
        }
    }
    if !any_output {
        ui.label(
            RichText::new("No output node yet. Add Output P, Output v, Output N or Output Cd.")
                .font(theme::body_small())
                .color(theme::text_muted()),
        );
    }
}

fn object_table(ui: &mut egui::Ui, state: &dop::DopState) {
    let widths = ui::column_widths(
        ui.available_width().max(300.0),
        &[0.8, 1.6, 1.3, 1.0, 1.1, 0.9, 3.0],
    );
    let columns = [
        ui::Column::new("ID", widths[0]).right(),
        ui::Column::new("Object", widths[1]),
        ui::Column::new("Kind", widths[2]),
        ui::Column::new("Mass", widths[3]).right(),
        ui::Column::new("Speed", widths[4]).right(),
        ui::Column::new("Life", widths[5]).right(),
        ui::Column::new("Position", widths[6]),
    ];
    let rows: Vec<Vec<String>> = state
        .objects
        .iter()
        .take(500)
        .map(|object| {
            let life = match object.lifetime {
                Some(seconds) => format!("{seconds:.2}s"),
                None => "—".to_string(),
            };
            vec![
                format!("{}", object.id),
                object.name.clone(),
                object.kind.label().to_string(),
                format!("{:.2}", object.mass),
                format!("{:.2}", object.velocity.length()),
                life,
                format!(
                    "{:.2}, {:.2}, {:.2}",
                    object.position.x, object.position.y, object.position.z
                ),
            ]
        })
        .collect();
    let mut selected: Option<usize> = ui
        .ctx()
        .data(|d| d.get_temp(egui::Id::new(("dop-objects-selected", ui.id()))));
    ui::table(ui, "dop-objects", &columns, &rows, &mut selected, 320.0);
    ui.ctx().data_mut(|d| {
        d.insert_temp(egui::Id::new(("dop-objects-selected", ui.id())), selected);
    });
}

// ---- pane helpers ----------------------------------------------------------

/// Status tone for a farm job badge.
fn job_tone(state: crate::farm::JobState) -> ui::Tone {
    use crate::farm::JobState;
    match state {
        JobState::Done => ui::Tone::Success,
        JobState::Failed | JobState::Cancelled => ui::Tone::Danger,
        JobState::Running => ui::Tone::Info,
        JobState::Paused | JobState::Blocked => ui::Tone::Warning,
        JobState::Queued => ui::Tone::Neutral,
    }
}

/// Status tone for a farm chunk badge.
fn chunk_tone(state: crate::farm::ChunkState) -> ui::Tone {
    use crate::farm::ChunkState;
    match state {
        ChunkState::Done => ui::Tone::Success,
        ChunkState::Failed | ChunkState::Cancelled => ui::Tone::Danger,
        ChunkState::Running => ui::Tone::Info,
        ChunkState::Pending => ui::Tone::Neutral,
    }
}

fn pane_toolbar<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let width = ui.available_width();
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(width, t.components.bars.toolbar), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(0), theme::bg_surface());
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, theme::border_subtle()),
    );
    // The toolbar keeps the pane pad on both sides and centres the density
    // control height vertically.
    let inset_y = ((t.components.bars.toolbar - t.semantic.scale.control) * 0.5).max(0.0);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(tb.pad, inset_y)))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = tb.gap;
            add(ui)
        },
    )
    .inner
}

/// Summary and meta text of a pane toolbar. The summary truncates with an
/// ellipsis when the pane is narrow, and the meta text is drawn only when it
/// fits, so neither runs into the next pane.
fn toolbar_text(ui: &mut egui::Ui, summary: &str, meta: Option<&str>) {
    let font = theme::label_small();
    let meta_width = meta.map_or(0.0, |text| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), theme::text_muted())
            .size()
            .x
    });
    let available = ui.available_width().max(24.0);
    let show_meta = meta_width > 0.0 && available > meta_width + 150.0;
    let summary_width = if show_meta {
        available - meta_width - 10.0
    } else {
        available
    };
    ui.add_sized(
        [summary_width.max(24.0), 16.0],
        egui::Label::new(
            RichText::new(summary)
                .font(font.clone())
                .color(theme::text_muted()),
        )
        .truncate(),
    )
    .on_hover_text(summary);
    if show_meta {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(meta) = meta {
                ui.label(RichText::new(meta).font(font).color(theme::text_muted()));
            }
        });
    }
}

pub(crate) fn disabled_icon(ui: &mut egui::Ui, icon: Icon, tooltip: &str) {
    let scale = theme::tokens_for(ui).semantic.scale;
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(scale.control), Sense::hover());
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), Vec2::splat(scale.icon)),
        icon,
        theme::text_muted().gamma_multiply(0.34),
    );
    response.on_hover_text(tooltip);
}

fn rail_rule(ui: &mut egui::Ui) {
    ui.add_space(3.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 1.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(0), theme::border_subtle());
    ui.add_space(3.0);
}

fn paint_pill(ui: &egui::Ui, rect: egui::Rect, text: &str, interactive: bool) {
    ui.painter().rect(
        rect,
        CornerRadius::same(theme::SHAPE_M),
        if interactive {
            theme::bg_hover()
        } else {
            theme::bg_raised()
        },
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        egui::pos2(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme::body_small(),
        theme::text_primary(),
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.right_center() - Vec2::new(9.0, 0.0), Vec2::splat(11.0)),
        Icon::ChevronDown,
        theme::text_muted(),
    );
}

/// Path field used in every pane toolbar. It doubles as the operator picker.
fn path_pill(
    ui: &mut egui::Ui,
    graph: &mut Graph,
    selected: &mut Option<NodeId>,
    width: f32,
    root: &str,
) {
    let label = selected
        .and_then(|id| graph.node(id))
        .map(|node| format!("{}/{}", root, node.title.to_lowercase().replace(' ', "_")))
        .unwrap_or_else(|| root.to_string());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::click());
    let hovered = response.hovered();
    ui.painter().rect(
        rect,
        CornerRadius::same(theme::SHAPE_S),
        if hovered {
            theme::bg_hover()
        } else {
            theme::bg_sunken()
        },
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.left_center() + Vec2::new(10.0, 0.0), Vec2::splat(13.0)),
        Icon::Tree,
        theme::text_muted(),
    );
    let text = truncate_middle(&label, 30);
    ui.painter().text(
        egui::pos2(rect.left() + 20.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        theme::mono(theme::FONT_MONO),
        theme::text_primary(),
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.right_center() - Vec2::new(9.0, 0.0), Vec2::splat(11.0)),
        Icon::ChevronDown,
        theme::text_muted(),
    );
    let response = response.on_hover_text(label);
    egui::Popup::menu(&response)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(230.0);
            node_finder(ui, graph, selected);
        });
}

fn node_finder(ui: &mut egui::Ui, graph: &mut Graph, selected: &mut Option<NodeId>) {
    let query_id = egui::Id::unique("stream-node-finder-query");
    let mut query = ui
        .data(|data| data.get_temp::<String>(query_id))
        .unwrap_or_default();
    ui.label(
        RichText::new("Operators")
            .font(theme::label_small())
            .color(theme::text_muted()),
    );
    ui.add_space(2.0);
    ui::text_input(ui, &mut query, "Search operators");
    ui.data_mut(|data| data.insert_temp(query_id, query.clone()));
    ui.add_space(3.0);
    let needle = query.trim().to_lowercase();
    if needle.is_empty() && theme::menu_item(ui, "obj") {
        *selected = None;
        ui.close();
    }
    let mut matched = 0usize;
    egui::ScrollArea::vertical()
        .max_height(320.0)
        .show(ui, |ui| {
            for id in graph.nodes() {
                let Some(node) = graph.node(id) else {
                    continue;
                };
                let label = format!("{}  ·  {}", node.title, nodes::def(node.kind).label);
                if !needle.is_empty() && !label.to_lowercase().contains(&needle) {
                    continue;
                }
                matched += 1;
                if theme::menu_item(ui, &label) {
                    *selected = Some(id);
                    ui.close();
                }
            }
        });
    if matched == 0 {
        ui.label(
            RichText::new(if needle.is_empty() {
                "No operators in /obj yet"
            } else {
                "No matching operators"
            })
            .font(theme::body_small())
            .color(theme::text_muted()),
        );
    }
}

/// Add a node for an installed add-on operator after the selected node and
/// make it the selected and display node.
fn create_addon_node(
    graph: &mut Graph,
    selected: &mut Option<NodeId>,
    asset: &crate::addons::InstalledAsset,
    operator: &crate::addons::AddonOperator,
) -> NodeId {
    let pos = crate::app::next_sop_pos(graph, *selected);
    let id = graph.add_addon_node(&asset.id, &asset.file_name, operator, pos);
    if let Some(previous) = *selected
        && previous != id
        && graph.node(id).is_some_and(|node| node.max_inputs() > 0)
    {
        graph.connect(previous, id, 0);
    }
    graph.set_display(Some(id));
    *selected = Some(id);
    id
}

impl PaneViewer<'_> {
    /// Install the path typed in the Add-ons toolbar (desktop only).
    #[cfg(not(target_arch = "wasm32"))]
    fn install_addon_path(&mut self) {
        let path = self.addon_path.trim().to_string();
        if path.is_empty() {
            *self.addons_message = "Enter a path to a .hda or .otl file".to_string();
            return;
        }
        match crate::addons::store::install_file(std::path::Path::new(&path)) {
            Ok(asset) => {
                *self.addons = crate::addons::store::list();
                *self.addon_path = String::new();
                *self.addons_message = format!(
                    "Installed {} ({} operator(s))",
                    asset.file_name,
                    asset.operators.len()
                );
            }
            Err(error) => *self.addons_message = format!("Install failed: {error}"),
        }
    }

    /// Add-ons pane: installed assets, their operators, parameter templates,
    /// issues and what this build can and cannot do.
    fn addons_pane(&mut self, ui: &mut egui::Ui) {
        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("Add-ons")
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.add_space(8.0);
            if ui.add(Button::subtle("Refresh")).clicked() {
                *self.addons = crate::addons::store::list();
                *self.addons_message = "Refreshed from the add-on store".to_string();
            }
        });

        let mut remove: Option<String> = None;
        let mut create: Option<(crate::addons::InstalledAsset, crate::addons::AddonOperator)> =
            None;
        egui::ScrollArea::vertical()
            .id_salt("addons-pane-scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        if !self.addons_message.is_empty() {
                            ui.label(
                                RichText::new(self.addons_message.as_str())
                                    .font(theme::body_small())
                                    .color(theme::text_secondary()),
                            );
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let width = (ui.available_width() - 80.0).max(120.0);
                            ui.horizontal(|ui| {
                                ui.add(
                                    TextInput::new(self.addon_path)
                                        .hint("Path to .hda or .otl")
                                        .width(width),
                                );
                                if ui.add(Button::subtle("Install")).clicked() {
                                    self.install_addon_path();
                                }
                            });
                        }
                        #[cfg(target_arch = "wasm32")]
                        {
                            if ui.add(Button::primary("Choose .hda / .otl file...")).clicked() {
                                crate::web::pick_addon_file();
                                *self.addons_message =
                                    "Choose an add-on file to install into this browser session"
                                        .to_string();
                            }
                        }
                        theme::overline(ui, "Limits");
                        #[cfg(target_arch = "wasm32")]
                        let limits = "This browser build keeps installed assets in memory for this session only; a page reload clears them. Python sections in an asset do not run in the browser. The asset's Contents child network is not cooked: an add-on node passes its first input geometry through.";
                        #[cfg(not(target_arch = "wasm32"))]
                        let limits = "Stream reads the readable sections and keeps the original file in the store. The asset's Contents child network is not cooked: an add-on node passes its first input geometry through. Python sections run in the same embedded Python runner as the Python SOP; handler results are listed on the node's Parameters pane.";
                        ui.add(
                            egui::Label::new(
                                RichText::new(limits)
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            )
                            .wrap(),
                        );
                        ui.label(
                            RichText::new(format!(
                                "Store: {}",
                                crate::addons::store::dir_label()
                            ))
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                        );
                        ui.add_space(4.0);

                        if self.addons.is_empty() {
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new("No add-ons installed")
                                    .font(theme::medium(13.0))
                                    .color(theme::text_primary()),
                            );
                            #[cfg(not(target_arch = "wasm32"))]
                            ui.label(
                                RichText::new("Install a .hda or .otl file with 'stream addons install <file>' or the path field above, then create a node from the network Add menu.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                            #[cfg(target_arch = "wasm32")]
                            ui.label(
                                RichText::new("Choose a .hda or .otl file above, then create a node from the network Add menu.")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }

                        for (index, asset) in self.addons.iter().enumerate() {
                            if index > 0 {
                                theme::divider(ui);
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(&asset.file_name)
                                        .font(theme::medium(13.0))
                                        .color(theme::text_primary()),
                                );
                                ui.label(
                                    RichText::new(&asset.id)
                                        .font(theme::mono(theme::FONT_MONO))
                                        .color(theme::text_muted()),
                                );
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {} bytes · {} operator(s) · {} promoted",
                                        asset.format,
                                        asset.bytes,
                                        asset.operators.len(),
                                        asset.promoted_count()
                                    ))
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                                );
                                if ui.add(Button::subtle("Remove")).clicked() {
                                    remove = Some(asset.id.clone());
                                }
                            });
                            for issue in &asset.issues {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("not read: {issue}"))
                                            .font(theme::body_small())
                                            .color(theme::text_muted()),
                                    )
                                    .wrap(),
                                );
                            }
                            for operator in &asset.operators {
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(&operator.label)
                                            .font(theme::medium(12.5))
                                            .color(theme::text_primary()),
                                    );
                                    ui.label(
                                        RichText::new(&operator.type_name)
                                            .font(theme::mono(theme::FONT_MONO))
                                            .color(theme::text_muted()),
                                    );
                                    let _ = theme::chip(ui, &operator.category, false);
                                    ui.label(
                                        RichText::new(format!(
                                            "{} input(s) → {} output(s) · {} parameter(s)",
                                            operator.inputs.len(),
                                            operator.outputs.len(),
                                            operator.params.len()
                                        ))
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                    );
                                    if ui.add(Button::subtle("Create node")).clicked() {
                                        create = Some((asset.clone(), operator.clone()));
                                    }
                                });
                                let promoted: Vec<&str> = operator
                                    .params
                                    .iter()
                                    .filter(|param| param.promoted)
                                    .map(|param| param.name.as_str())
                                    .collect();
                                ui.label(
                                    RichText::new(if promoted.is_empty() {
                                        "Promoted parameters: none".to_string()
                                    } else {
                                        format!("Promoted parameters: {}", promoted.join(", "))
                                    })
                                    .font(theme::body_small())
                                    .color(theme::text_secondary()),
                                );
                                if operator.tabs.len() > 1 {
                                    let tabs: Vec<&str> = operator
                                        .tabs
                                        .iter()
                                        .map(|tab| {
                                            if tab.label.is_empty() {
                                                "Main"
                                            } else {
                                                tab.label.as_str()
                                            }
                                        })
                                        .collect();
                                    ui.label(
                                        RichText::new(format!("Tabs: {}", tabs.join(", ")))
                                            .font(theme::body_small())
                                            .color(theme::text_muted()),
                                    );
                                }
                                for param in &operator.params {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "  {}",
                                                crate::addons::describe_param(param)
                                            ))
                                            .font(theme::mono(theme::FONT_MONO))
                                            .color(if param.promoted {
                                                theme::text_secondary()
                                            } else {
                                                theme::text_muted()
                                            }),
                                        )
                                        .wrap(),
                                    );
                                }
                                let mut python: Vec<String> = Vec::new();
                                if operator.module.is_some() {
                                    python.push("PythonModule".to_string());
                                }
                                for handler in &operator.handlers {
                                    python.push(format!("{} ({})", handler.name, handler.language));
                                }
                                if !python.is_empty() {
                                    ui.label(
                                        RichText::new(format!(
                                            "Python sections: {}",
                                            python.join(", ")
                                        ))
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                    );
                                }
                                for issue in &operator.issues {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("not read: {issue}"))
                                                .font(theme::body_small())
                                                .color(theme::text_muted()),
                                        )
                                        .wrap(),
                                    );
                                }
                            }
                        }
                    });
            });

        if let Some(id) = remove {
            match crate::addons::store::remove(&id) {
                Ok(removed) => {
                    *self.addons = crate::addons::store::list();
                    *self.addons_message =
                        format!("Removed {} ({})", removed.id, removed.file_name);
                }
                Err(error) if error.starts_with("no installed add-on matches") => {
                    // Demo and docs assets live in memory only; drop them from the list.
                    let before = self.addons.len();
                    self.addons.retain(|asset| asset.id != id);
                    if self.addons.len() < before {
                        *self.addons_message = format!("Removed {id} from this session list");
                    } else {
                        *self.addons_message = format!("Remove failed: {error}");
                    }
                }
                Err(error) => *self.addons_message = format!("Remove failed: {error}"),
            }
        }
        if let Some((asset, operator)) = create {
            let id = create_addon_node(self.graph, self.selected, &asset, &operator);
            self.mutated = true;
            let title = self
                .graph
                .node(id)
                .map(|node| node.title.clone())
                .unwrap_or_else(|| operator.label.clone());
            *self.addons_message = format!("Added {title} from {}", asset.file_name);
        }
    }

    /// Parameters pane for an add-on node: the template-driven controls, the
    /// promoted parameter list, the operator identity and the read issues.
    fn addon_parameters(&mut self, ui: &mut egui::Ui, id: NodeId, addon: crate::addons::AddonNode) {
        let operator = addon.operator.clone();
        let Some(node) = self.graph.node(id) else {
            *self.selected = None;
            return;
        };
        let mut title = node.title.clone();
        let mut params = node.params.clone();
        let reports = node.addon_reports.clone();
        let mut displayed = self.graph.display == Some(id);
        let mut changed = false;
        let mut display_change = false;
        let mut reset = false;
        let mut edited_params: Vec<usize> = Vec::new();
        let available = (ui.clip_rect().bottom() - ui.cursor().top()).max(120.0);
        egui::ScrollArea::vertical()
            .id_salt("parameters-scroll")
            .max_height(available)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(8, 8))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        changed |= ui
                            .add(TextInput::new(&mut title).hint("Operator name"))
                            .changed();
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "/obj/{}",
                                    title.to_lowercase().replace(' ', "_")
                                ))
                                .font(theme::mono(theme::FONT_MONO))
                                .color(theme::text_muted().gamma_multiply(0.72)),
                            )
                            .truncate(),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            theme::overline(ui, "Parameters");
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.add(Button::subtle("Reset")).clicked() {
                                    reset = true;
                                }
                                if theme::chip(ui, "Display", displayed) {
                                    displayed = !displayed;
                                    display_change = true;
                                }
                            });
                        });
                        ui.horizontal_wrapped(|ui| {
                            let _ = theme::chip(ui, &operator.category, false);
                            ui.label(
                                RichText::new(&operator.type_name)
                                    .font(theme::mono(theme::FONT_MONO))
                                    .color(theme::text_muted()),
                            );
                            ui.label(
                                RichText::new(format!("from {}", addon.asset_name))
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        });
                        let promoted = addon.promoted();
                        ui.label(
                            RichText::new(if promoted.is_empty() {
                                "Promoted parameters: none".to_string()
                            } else {
                                format!("Promoted parameters: {}", promoted.join(", "))
                            })
                            .font(theme::body_small())
                            .color(theme::text_secondary()),
                        );
                        ui.add_space(2.0);
                        changed |= crate::addons::ui::params_ui_tracked(
                            ui,
                            &format!("addon-node-{id:?}"),
                            &operator.tabs,
                            &operator.params,
                            &mut params,
                            &mut edited_params,
                        );
                        theme::divider(ui);
                        ui.label(
                            RichText::new(
                                "Add-on node: passes its first input geometry through. The asset's Contents network is not cooked.",
                            )
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                        );
                        if !reports.is_empty() {
                            theme::overline(ui, "Python on this node");
                            for line in &reports {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(line)
                                            .font(theme::body_small())
                                            .color(if line.contains("not run")
                                                || line.contains("error:")
                                            {
                                                theme::text_muted()
                                            } else {
                                                theme::text_secondary()
                                            }),
                                    )
                                    .wrap(),
                                );
                            }
                        }
                        if !operator.issues.is_empty() {
                            theme::overline(ui, "Reported while reading");
                            for issue in &operator.issues {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("not read: {issue}"))
                                            .font(theme::body_small())
                                            .color(theme::text_muted()),
                                    )
                                    .wrap(),
                                );
                            }
                        }
                    });
            });
        if reset {
            params = crate::addons::defaults(&operator.params);
            changed = true;
        }
        if changed {
            if let Some(node) = self.graph.node_mut(id) {
                node.title = title;
                node.params = params;
            }
            self.graph.touch(id);
            self.mutated = true;
        }
        if display_change {
            self.graph
                .set_display(if displayed { Some(id) } else { None });
            self.mutated = true;
        }
        // Run the parameter's Python callback and OnParmChanged after the new
        // values are in the graph, so handlers see the edited value.
        if reset {
            self.graph.run_addon_param_changed(id, "");
        } else {
            for index in &edited_params {
                if let Some(param) = operator.params.get(*index) {
                    self.graph.run_addon_param_changed(id, &param.name);
                }
            }
        }
    }
}

fn network_menu_row(ui: &mut egui::Ui, viewer: &mut PaneViewer<'_>) {
    let row = egui::Rect::from_min_size(
        ui.available_rect_before_wrap().min,
        Vec2::new(ui.available_width(), 32.0),
    );
    ui.painter()
        .rect_filled(row, CornerRadius::same(0), theme::bg_surface());
    ui.painter().hline(
        row.x_range(),
        row.bottom(),
        Stroke::new(1.0, theme::border_subtle()),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(row.shrink2(Vec2::new(10.0, 4.0)))
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            pane_menu(ui, "Add", |ui| {
                ui.set_width(220.0);
                ui.label(
                    RichText::new("Add Operator")
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                );
                egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                    for kind in NodeKind::all() {
                        if theme::menu_item(ui, kind.label()) {
                            create_sop(viewer.graph, viewer.selected, *kind, None);
                            viewer.mutated = true;
                            viewer.set_feedback(format!("Added {}", kind.label()));
                            ui.close();
                        }
                    }
                    theme::divider(ui);
                    if viewer.addons.is_empty() {
                        ui.label(
                            RichText::new("No add-ons installed")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                    } else {
                        ui.label(
                            RichText::new("Add-ons")
                                .font(theme::label_small())
                                .color(theme::text_muted()),
                        );
                        for asset in viewer.addons.iter() {
                            for operator in asset.operators.iter() {
                                if theme::menu_item(ui, &operator.label) {
                                    create_addon_node(viewer.graph, viewer.selected, asset, operator);
                                    viewer.mutated = true;
                                    viewer.feedback = Some(format!(
                                        "Added {} from {}",
                                        operator.label, asset.file_name
                                    ));
                                    ui.close();
                                }
                            }
                        }
                    }
                });
            });
            pane_menu(ui, "Edit", |ui| {
                ui.set_width(200.0);
                let selected = *viewer.selected;
                if theme::menu_item_shortcut(ui, "Duplicate", "Ctrl+D") {
                    if let Some(id) = selected {
                        if let Some(duplicate) = viewer.graph.duplicate_node(id) {
                            *viewer.selected = Some(duplicate);
                            viewer.mutated = true;
                        }
                    }
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Delete", "Delete") {
                    if let Some(id) = selected {
                        viewer.graph.remove_node(id);
                        *viewer.selected = viewer.graph.display.or_else(|| viewer.graph.first_node());
                        viewer.mutated = true;
                    }
                    ui.close();
                }
            });
            pane_menu(ui, "Go", |ui| {
                ui.set_width(190.0);
                if theme::menu_item(ui, "Frame Network") {
                    viewer.network.fit = true;
                    ui.close();
                }
                if theme::menu_item(ui, "Display Operator") {
                    viewer.network.fit = true;
                    if let Some(id) = viewer.graph.display {
                        *viewer.selected = Some(id);
                    }
                    ui.close();
                }
                if theme::menu_item(ui, "Root /obj") {
                    *viewer.selected = None;
                    ui.close();
                }
            });
            pane_menu(ui, "View", |ui| {
                ui.set_width(200.0);
                if theme::menu_item(ui, "Frame Network") {
                    viewer.network.fit = true;
                    ui.close();
                }
                if theme::menu_item(ui, "Reset Zoom") {
                    viewer.network.zoom = 1.0;
                    ui.close();
                }
                if theme::menu_item(ui, "Fit on Home") {
                    viewer.network.fit = true;
                    ui.close();
                }
            });
            pane_menu(ui, "Tools", |ui| {
                ui.set_width(210.0);
                if theme::menu_item(ui, "Arrange Nodes") {
                    arrange_nodes(viewer.graph);
                    viewer.network.fit = true;
                    viewer.mutated = true;
                    ui.close();
                }
                if theme::menu_item(ui, "Set Display Flag") {
                    if let Some(id) = *viewer.selected {
                        viewer.graph.set_display(Some(id));
                        viewer.mutated = true;
                    }
                    ui.close();
                }
                if theme::menu_item(ui, "Recook Network") {
                    for id in viewer.graph.nodes() {
                        viewer.graph.touch(id);
                    }
                    viewer.mutated = true;
                    ui.close();
                }
            });
            pane_menu(ui, "Layout", |ui| {
                ui.set_width(200.0);
                if theme::menu_item(ui, "Arrange Nodes") {
                    arrange_nodes(viewer.graph);
                    viewer.network.fit = true;
                    viewer.mutated = true;
                    ui.close();
                }
                if theme::menu_item(ui, "Frame Network") {
                    viewer.network.fit = true;
                    ui.close();
                }
            });
            pane_menu(ui, "Help", |ui| {
                ui.set_width(260.0);
                ui.label(
                    RichText::new("Network")
                        .font(theme::label_medium())
                        .color(theme::text_primary()),
                );
                ui.label(
                    RichText::new("Tab or right-click adds an operator. Drag output ports into inputs to connect. Double-click sets display.")
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(3.0);
                if icons::icon_button(ui, Icon::Tree, false, "Tree pane").clicked() {
                    viewer.pending_pane = Some((NodePath::MAIN_ROOT, Pane::TreeView));
                }
                if icons::icon_button(ui, Icon::Layout, false, "Arrange nodes").clicked() {
                    arrange_nodes(viewer.graph);
                    viewer.network.fit = true;
                    viewer.mutated = true;
                }
            });
        },
    );
    ui.allocate_rect(row, Sense::hover());
}

fn pane_menu<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        widgets.inactive.bg_fill = Color32::TRANSPARENT;
        widgets.inactive.bg_stroke = Stroke::NONE;
        widgets.hovered.weak_bg_fill = theme::bg_hover();
        widgets.hovered.bg_fill = theme::bg_hover();
        widgets.hovered.bg_stroke = Stroke::NONE;
        widgets.active.weak_bg_fill = theme::bg_pressed();
        widgets.active.bg_fill = theme::bg_pressed();
        widgets.active.bg_stroke = Stroke::NONE;
        ui.spacing_mut().button_padding = Vec2::new(8.0, 3.0);
        ui.menu_button(
            RichText::new(label)
                .font(theme::body_small())
                .color(theme::text_muted()),
            |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                add(ui)
            },
        )
        .inner
    })
    .inner
}

fn arrange_nodes(graph: &mut Graph) {
    let ids = graph.nodes();
    for (index, id) in ids.into_iter().enumerate() {
        if let Some(node) = graph.node_mut(id) {
            node.pos = [
                24.0 + (index % 4) as f32 * 184.0,
                22.0 + (index / 4) as f32 * 98.0,
            ];
        }
    }
}

fn axis_vector(axis: usize) -> glam::Vec3 {
    match axis {
        0 => glam::Vec3::X,
        1 => glam::Vec3::Y,
        _ => glam::Vec3::Z,
    }
}

/// The two world axes spanning the rotation ring around `axis`.
fn ring_axes(axis: usize) -> (glam::Vec3, glam::Vec3) {
    match axis {
        0 => (glam::Vec3::Y, glam::Vec3::Z),
        1 => (glam::Vec3::X, glam::Vec3::Z),
        _ => (glam::Vec3::X, glam::Vec3::Y),
    }
}

fn handle_length(geometry: &Geometry) -> f32 {
    let bounds = geometry.bounds();
    (bounds.max - bounds.min).max_element().clamp(0.4, 25.0) * 0.5
}

fn distance_to_segment(point: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let segment = b - a;
    let length = segment.length_sq();
    if length <= f32::EPSILON {
        return point.distance(a);
    }
    let t = ((point - a).dot(segment) / length).clamp(0.0, 1.0);
    point.distance(a + segment * t)
}

/// Screen direction and world scale of one handle axis, for constrained drags.
fn axis_constraint(
    geometry: Option<&Geometry>,
    viewport: &crate::viewport::Viewport,
    rect: egui::Rect,
    axis: usize,
) -> Option<(usize, Vec2, f32)> {
    let geometry = geometry?;
    let pivot = geometry.bounds().center();
    let length = handle_length(geometry);
    let from = viewport.screen_position(rect, pivot)?;
    let tip = viewport.screen_position(rect, pivot + axis_vector(axis) * length)?;
    let screen = tip - from;
    let pixels = screen.length();
    if pixels < 2.0 {
        return None;
    }
    Some((axis, screen / pixels, length / pixels))
}

fn transform_in_chain(graph: &Graph, start: NodeId) -> Option<NodeId> {
    let mut current = Some(start);
    let mut visited = std::collections::HashSet::new();
    while let Some(id) = current {
        if !visited.insert(id) {
            break;
        }
        if graph.node(id).map(|node| node.kind) == Some(NodeKind::Transform) {
            return Some(id);
        }
        current = graph.input(id, 0);
    }
    None
}

fn empty_state(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    let painter = ui.painter_at(rect);
    let color = theme::text_muted().gamma_multiply(0.9);
    let glyph = if title.contains("Network") || title.contains("Operator") {
        Icon::Group
    } else if title.contains("Composite") || title.contains("Motion") {
        Icon::Layout
    } else {
        Icon::Box
    };
    icons::paint(
        &painter,
        egui::Rect::from_center_size(
            if subtitle.is_empty() {
                rect.center() - Vec2::new(0.0, 26.0)
            } else {
                rect.center() - Vec2::new(0.0, 42.0)
            },
            Vec2::splat(24.0),
        ),
        glyph,
        theme::text_muted().gamma_multiply(0.4),
    );
    if subtitle.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            title,
            theme::medium(12.5),
            color,
        );
    } else {
        painter.text(
            rect.center() - Vec2::new(0.0, 9.0),
            Align2::CENTER_CENTER,
            title,
            theme::semibold(13.0),
            color,
        );
        painter.text(
            rect.center() + Vec2::new(0.0, 12.0),
            Align2::CENTER_CENTER,
            subtitle,
            theme::body_small(),
            color.gamma_multiply(0.78),
        );
    }
}

fn spreadsheet_header(ui: &mut egui::Ui, title: &str) {
    ui.label(
        RichText::new(title)
            .font(theme::label_small())
            .color(theme::text_muted()),
    );
}

fn spreadsheet_value(ui: &mut egui::Ui, value: &str) {
    ui.label(
        RichText::new(value)
            .font(theme::data())
            .color(theme::text_muted()),
    );
}

/// Column header for a typed attribute: name, short type tag and a hover
/// description from the attribute metadata.
fn typed_header(
    ui: &mut egui::Ui,
    name: &str,
    kind: &str,
    meta: Option<&crate::attributes::AttrMeta>,
) {
    let hover = match meta.filter(|meta| !meta.description.is_empty()) {
        Some(meta) => format!("{kind} · {}", meta.description),
        None => kind.to_string(),
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.label(
            RichText::new(name)
                .font(theme::label_small())
                .color(theme::text_muted()),
        )
        .on_hover_text(&hover);
        ui.label(
            RichText::new(kind)
                .font(theme::micro())
                .color(theme::text_muted().gamma_multiply(0.6)),
        )
        .on_hover_text(&hover);
    });
}

fn attribute_headers(ui: &mut egui::Ui, attrs: &crate::attributes::Attributes) {
    let meta = |name: &str| attrs.meta.get(name);
    for name in attrs.floats.keys() {
        typed_header(ui, name, "f32", meta(name));
    }
    for name in attrs.ints.keys() {
        typed_header(ui, name, "int", meta(name));
    }
    for name in attrs.vectors.keys() {
        typed_header(ui, name, "vec3", meta(name));
    }
    for name in attrs.strings.keys() {
        typed_header(ui, name, "str", meta(name));
    }
    for name in attrs.arrays.keys() {
        typed_header(ui, name, "f32[]", meta(name));
    }
    for name in attrs.vector_arrays.keys() {
        typed_header(ui, name, "vec3[]", meta(name));
    }
    for name in attrs.string_arrays.keys() {
        typed_header(ui, name, "str[]", meta(name));
    }
    for name in attrs.dicts.keys() {
        typed_header(ui, name, "dict", meta(name));
    }
}

fn short_text(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let kept: String = text.chars().take(limit.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// One row of every typed attribute column, in the same order as
/// `attribute_headers`. Floats are read first, vectors take three cells.
fn attribute_cells(ui: &mut egui::Ui, attrs: &crate::attributes::Attributes, row: usize) {
    for values in attrs.floats.values() {
        let value = values.get(row).copied().unwrap_or(0.0);
        spreadsheet_value(ui, &format!("{value:.3}"));
    }
    for values in attrs.ints.values() {
        let value = values.get(row).copied().unwrap_or(0);
        spreadsheet_value(ui, &format!("{value}"));
    }
    for values in attrs.vectors.values() {
        let value = values.get(row).copied().unwrap_or(glam::Vec3::ZERO);
        spreadsheet_value(ui, &format!("{:.3}", value.x));
        spreadsheet_value(ui, &format!("{:.3}", value.y));
        spreadsheet_value(ui, &format!("{:.3}", value.z));
    }
    for values in attrs.strings.values() {
        let value = values.get(row).map(String::as_str).unwrap_or("");
        spreadsheet_value(ui, &short_text(value, 22));
    }
    for values in attrs.arrays.values() {
        let value = values
            .get(row)
            .map(|list| {
                let items: Vec<String> = list.iter().map(|v| format!("{v:.2}")).collect();
                format!("[{}]", items.join(", "))
            })
            .unwrap_or_default();
        spreadsheet_value(ui, &short_text(&value, 24));
    }
    for values in attrs.vector_arrays.values() {
        let value = values
            .get(row)
            .map(|list| {
                let items: Vec<String> = list
                    .iter()
                    .map(|v| format!("({:.2}, {:.2}, {:.2})", v.x, v.y, v.z))
                    .collect();
                format!("[{}]", items.join(", "))
            })
            .unwrap_or_default();
        spreadsheet_value(ui, &short_text(&value, 24));
    }
    for values in attrs.string_arrays.values() {
        let value = values
            .get(row)
            .map(|list| format!("[{}]", list.join(", ")))
            .unwrap_or_default();
        spreadsheet_value(ui, &short_text(&value, 24));
    }
    for values in attrs.dicts.values() {
        let value = values
            .get(row)
            .map(|dict| {
                let items: Vec<String> = dict
                    .iter()
                    .map(|(key, value)| format!("{key}: {value}"))
                    .collect();
                format!("{{{}}}", items.join(", "))
            })
            .unwrap_or_default();
        spreadsheet_value(ui, &short_text(&value, 26));
    }
}

/// Palette index of a group, in the same order as the viewport legend:
/// points, primitives, vertices, edges.
fn group_colour_index(geometry: &Geometry, class: usize, name: &str) -> Option<usize> {
    let points = geometry.groups.points.len();
    let prims = geometry.prim_groups.len();
    let verts = geometry.vertex_groups.corners.len();
    match class {
        0 => geometry.groups.points.keys().position(|key| key == name),
        1 => geometry
            .prim_groups
            .keys()
            .position(|key| key == name)
            .map(|index| points + index),
        2 => geometry
            .vertex_groups
            .corners
            .keys()
            .position(|key| key == name)
            .map(|index| points + prims + index),
        _ => geometry
            .edge_groups
            .edges
            .keys()
            .position(|key| key == name)
            .map(|index| points + prims + verts + index),
    }
}

fn group_colour(geometry: &Geometry, class: usize, name: &str) -> egui::Color32 {
    crate::viewport::group_colour(group_colour_index(geometry, class, name).unwrap_or(0))
}

/// Group column header: the same colour as the viewport overlay, the member
/// count, and a hover line naming the class.
fn group_header(ui: &mut egui::Ui, name: &str, colour: egui::Color32, members: usize, class: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 12.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.5, colour);
        ui.label(
            RichText::new(format!("{name} · {members}"))
                .font(theme::label_small())
                .color(theme::text_muted()),
        )
        .on_hover_text(format!("{class} group · {members} members"));
    });
}

/// Group membership cell: a coloured dot in the group's viewport colour when
/// the row is a member, and an empty cell when it is not.
fn group_cell(ui: &mut egui::Ui, colour: egui::Color32, member: bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(18.0, 14.0), Sense::hover());
    if member {
        ui.painter().circle_filled(rect.center(), 3.5, colour);
        response.on_hover_text("member");
    }
}

fn points_table(ui: &mut egui::Ui, geometry: &Geometry) {
    let shown = geometry.point_count().min(400);
    let groups: Vec<String> = geometry.groups.points.keys().cloned().collect();
    let area = egui::ScrollArea::both()
        .id_salt("points-spreadsheet")
        .auto_shrink([false, false]);
    // The attribute-tools scene scrolls past the built-in position, normal and
    // colour columns so the typed attribute columns are in view beside the
    // ramp editor.
    let area = if crate::uishot::attribute_scene() {
        area.horizontal_scroll_offset(885.0)
    } else {
        area
    };
    area.show(ui, |ui| {
        egui::Frame::new()
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                egui::Grid::new("points-grid")
                    .striped(true)
                    .min_col_width(66.0)
                    .spacing(Vec2::new(16.0, 3.0))
                    .show(ui, |ui| {
                        for title in [
                            "Point", "P.x", "P.y", "P.z", "N.x", "N.y", "N.z", "Cd.r", "Cd.g",
                            "Cd.b", "pscale",
                        ] {
                            spreadsheet_header(ui, title);
                        }
                        // Every typed attribute and point group gets its
                        // own column, so VEX strings, arrays, dictionaries
                        // and group expressions are visible here too.
                        attribute_headers(ui, &geometry.attributes);
                        for name in &groups {
                            let colour = group_colour(geometry, 0, name);
                            let members = geometry.groups.points.get(name).map_or(0, Vec::len);
                            group_header(ui, name, colour, members, "Point");
                        }
                        ui.end_row();
                        for index in 0..shown {
                            let p = geometry.positions[index];
                            let n = geometry.normals[index];
                            let c = geometry.colors[index];
                            for value in [
                                format!("{index}"),
                                format!("{:.3}", p.x),
                                format!("{:.3}", p.y),
                                format!("{:.3}", p.z),
                                format!("{:.3}", n.x),
                                format!("{:.3}", n.y),
                                format!("{:.3}", n.z),
                                format!("{:.3}", c.x),
                                format!("{:.3}", c.y),
                                format!("{:.3}", c.z),
                                format!("{:.3}", geometry.pscale[index]),
                            ] {
                                spreadsheet_value(ui, &value);
                            }
                            attribute_cells(ui, &geometry.attributes, index);
                            for name in &groups {
                                let colour = group_colour(geometry, 0, name);
                                group_cell(ui, colour, geometry.groups.is_member(name, index));
                            }
                            ui.end_row();
                        }
                    });
                if shown < geometry.point_count() {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Showing {shown} of {} points",
                            geometry.point_count()
                        ))
                        .font(theme::micro())
                        .color(theme::text_muted()),
                    );
                }
            });
    });
}

fn vertices_table(ui: &mut egui::Ui, geometry: &Geometry) {
    let vertex_count = geometry.logical_vertex_count();
    let shown = vertex_count.min(400);
    let groups: Vec<String> = geometry.vertex_groups.corners.keys().cloned().collect();
    egui::ScrollArea::both()
        .id_salt("vertices-spreadsheet")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    egui::Grid::new("vertices-grid")
                        .striped(true)
                        .min_col_width(66.0)
                        .spacing(Vec2::new(16.0, 3.0))
                        .show(ui, |ui| {
                            for title in ["Vertex", "Primitive", "Corner", "Point"] {
                                spreadsheet_header(ui, title);
                            }
                            attribute_headers(ui, &geometry.vertex_attributes);
                            for name in &groups {
                                let colour = group_colour(geometry, 2, name);
                                let members =
                                    geometry.vertex_groups.corners.get(name).map_or(0, Vec::len);
                                group_header(ui, name, colour, members, "Vertex");
                            }
                            ui.end_row();
                            for index in 0..shown {
                                let corner = geometry.logical_vertex_corner(index).unwrap_or(index);
                                let (prim, local) = geometry
                                    .logical_vertex_location(index)
                                    .unwrap_or((index / 3, index % 3));
                                let point = geometry.logical_vertex_point(index).unwrap_or(0);
                                for value in [
                                    format!("{index}"),
                                    format!("{prim}"),
                                    format!("{local}"),
                                    format!("{point}"),
                                ] {
                                    spreadsheet_value(ui, &value);
                                }
                                attribute_cells(ui, &geometry.vertex_attributes, corner);
                                for name in &groups {
                                    let colour = group_colour(geometry, 2, name);
                                    group_cell(
                                        ui,
                                        colour,
                                        geometry.vertex_groups.is_member(name, corner),
                                    );
                                }
                                ui.end_row();
                            }
                        });
                    if shown < vertex_count {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("Showing {shown} of {vertex_count} vertices",))
                                .font(theme::micro())
                                .color(theme::text_muted()),
                        );
                    }
                });
        });
}

fn edges_table(ui: &mut egui::Ui, geometry: &Geometry) {
    let edges = geometry.unique_edges();
    let shown = edges.len().min(400);
    let groups: Vec<String> = geometry.edge_groups.edges.keys().cloned().collect();
    egui::ScrollArea::both()
        .id_salt("edges-spreadsheet")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    egui::Grid::new("edges-grid")
                        .striped(true)
                        .min_col_width(66.0)
                        .spacing(Vec2::new(16.0, 3.0))
                        .show(ui, |ui| {
                            for title in ["Edge", "Point A", "Point B"] {
                                spreadsheet_header(ui, title);
                            }
                            for name in &groups {
                                let colour = group_colour(geometry, 3, name);
                                let members =
                                    geometry.edge_groups.edges.get(name).map_or(0, Vec::len);
                                group_header(ui, name, colour, members, "Edge");
                            }
                            ui.end_row();
                            for (index, edge) in edges.iter().take(shown).enumerate() {
                                for value in [
                                    format!("{index}"),
                                    format!("{}", edge[0]),
                                    format!("{}", edge[1]),
                                ] {
                                    spreadsheet_value(ui, &value);
                                }
                                for name in &groups {
                                    let colour = group_colour(geometry, 3, name);
                                    group_cell(
                                        ui,
                                        colour,
                                        geometry.edge_groups.is_member(name, *edge),
                                    );
                                }
                                ui.end_row();
                            }
                        });
                    if shown < edges.len() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("Showing {shown} of {} edges", edges.len()))
                                .font(theme::micro())
                                .color(theme::text_muted()),
                        );
                    }
                });
        });
}

fn primitives_table(ui: &mut egui::Ui, geometry: &Geometry) {
    let prim_count = geometry.logical_prim_count();
    let rows = prim_count.min(400);
    let groups: Vec<String> = geometry.prim_groups.keys().cloned().collect();
    egui::ScrollArea::both()
        .id_salt("primitives-spreadsheet")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    egui::Grid::new("primitives-grid")
                        .striped(true)
                        .min_col_width(74.0)
                        .spacing(Vec2::new(18.0, 3.0))
                        .show(ui, |ui| {
                            for title in ["Primitive", "Kind", "Points"] {
                                ui.label(
                                    RichText::new(title)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                            }
                            attribute_headers(ui, &geometry.prim_attributes);
                            for name in &groups {
                                let colour = group_colour(geometry, 1, name);
                                let members = geometry.prim_groups.get(name).map_or(0, Vec::len);
                                group_header(ui, name, colour, members, "Primitive");
                            }
                            ui.end_row();
                            for index in 0..rows {
                                let kind = geometry
                                    .active_topology()
                                    .and_then(|topology| topology.prims.get(index))
                                    .map(|record| record.kind.clone())
                                    .unwrap_or_else(|| "triangle".to_string());
                                let count = geometry
                                    .logical_prim_points(index)
                                    .map(|points| points.len())
                                    .unwrap_or(0);
                                for value in [format!("{index}"), kind, format!("{count}")] {
                                    spreadsheet_value(ui, &value);
                                }
                                attribute_cells(ui, &geometry.prim_attributes, index);
                                for name in &groups {
                                    let colour = group_colour(geometry, 1, name);
                                    let member = geometry
                                        .prim_groups
                                        .get(name)
                                        .is_some_and(|list| list.contains(&(index as u32)));
                                    group_cell(ui, colour, member);
                                }
                                ui.end_row();
                            }
                        });
                    if rows < prim_count {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("Showing {rows} of {prim_count} primitives",))
                                .font(theme::micro())
                                .color(theme::text_muted()),
                        );
                    }
                });
        });
}

fn detail_view(ui: &mut egui::Ui, geometry: &Geometry) {
    let bounds = geometry.bounds();
    let size = bounds.size();
    egui::Frame::new()
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new("Geometry Detail")
                    .font(theme::title_small())
                    .color(theme::text_primary()),
            );
            ui.add_space(8.0);
            let attribute_names = geometry.attributes.names();
            if !attribute_names.is_empty() {
                ui.label(
                    RichText::new(format!("Attributes  {}", attribute_names.join(", ")))
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            }
            for (name, members) in &geometry.groups.points {
                ui.label(
                    RichText::new(format!("Group  {name}  ·  {} points", members.len()))
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            }
            let vertex_attributes = geometry.vertex_attributes.names();
            if !vertex_attributes.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Vertex attributes  {}",
                        vertex_attributes.join(", ")
                    ))
                    .font(theme::body_small())
                    .color(theme::text_muted()),
                );
            }
            for (name, members) in &geometry.vertex_groups.corners {
                ui.label(
                    RichText::new(format!(
                        "Vertex group  {name}  ·  {} corners",
                        members.len()
                    ))
                    .font(theme::body_small())
                    .color(theme::text_muted()),
                );
            }
            for (name, members) in &geometry.edge_groups.edges {
                ui.label(
                    RichText::new(format!("Edge group  {name}  ·  {} edges", members.len()))
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            }
            for (name, members) in &geometry.prim_groups {
                let colour = group_colour(geometry, 1, name);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 3.5, colour);
                    ui.label(
                        RichText::new(format!(
                            "Primitive group  {name}  ·  {} prims",
                            members.len()
                        ))
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                    );
                });
            }
            for (name, meta) in &geometry.attributes.meta {
                if meta.description.is_empty() {
                    continue;
                }
                ui.label(
                    RichText::new(format!("Metadata  {name}  ·  {}", meta.description))
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            }
            let prim_attributes = geometry.prim_attributes.names();
            if !prim_attributes.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Primitive attributes  {}",
                        prim_attributes.join(", ")
                    ))
                    .font(theme::body_small())
                    .color(theme::text_muted()),
                );
            }
            let detail_attributes = geometry.detail_attributes.names();
            if !detail_attributes.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Detail attributes  {}",
                        detail_attributes.join(", ")
                    ))
                    .font(theme::body_small())
                    .color(theme::text_muted()),
                );
            }
            for (name, members) in &geometry.prim_groups {
                ui.label(
                    RichText::new(format!(
                        "Primitive group  {name}  ·  {} prims",
                        members.len()
                    ))
                    .font(theme::body_small())
                    .color(theme::text_muted()),
                );
            }
            for (name, value) in [
                ("Points", geometry.point_count().to_string()),
                ("Primitives", geometry.prim_count().to_string()),
                (
                    "Bounds min",
                    format!(
                        "{:.3}  {:.3}  {:.3}",
                        bounds.min.x, bounds.min.y, bounds.min.z
                    ),
                ),
                (
                    "Bounds max",
                    format!(
                        "{:.3}  {:.3}  {:.3}",
                        bounds.max.x, bounds.max.y, bounds.max.z
                    ),
                ),
                (
                    "Size",
                    format!("{:.3}  {:.3}  {:.3}", size.x, size.y, size.z),
                ),
                (
                    "Center",
                    format!(
                        "{:.3}  {:.3}  {:.3}",
                        bounds.center().x,
                        bounds.center().y,
                        bounds.center().z
                    ),
                ),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [130.0, 20.0],
                        egui::Label::new(
                            RichText::new(name)
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        ),
                    );
                    ui.label(
                        RichText::new(value)
                            .font(theme::data())
                            .color(theme::text_primary()),
                    );
                });
                ui.add_space(4.0);
            }
        });
}

fn param_label(kind: NodeKind, index: u32) -> String {
    nodes::def(kind)
        .params
        .get(index as usize)
        .map(|param| param.label.to_string())
        .unwrap_or_else(|| format!("Parameter {index}"))
}

/// One row of the Animation Editor channel list: a scalar channel or a vector
/// parameter's shared X, Y, Z channel.
enum AnimEntry {
    Scalar {
        id: u32,
        curve: Channel,
    },
    Vector {
        index: usize,
        track: anim::VectorChannel,
    },
}

impl AnimEntry {
    fn id(&self) -> u32 {
        match self {
            Self::Scalar { id, .. } => *id,
            Self::Vector { index, .. } => anim::channel(*index, 0),
        }
    }

    fn key_count(&self) -> usize {
        match self {
            Self::Scalar { curve, .. } => curve.keys.len(),
            Self::Vector { track, .. } => track.key_count(),
        }
    }

    fn has_key(&self, frame: f32) -> bool {
        match self {
            Self::Scalar { curve, .. } => curve.has_key(frame),
            Self::Vector { track, .. } => track.has_key(frame),
        }
    }

    fn key_frames(&self) -> Vec<f32> {
        match self {
            Self::Scalar { curve, .. } => curve.keys.iter().map(|key| key.frame).collect(),
            Self::Vector { track, .. } => track.key_frames(),
        }
    }

    fn next_key_frame(&self, frame: f32) -> Option<f32> {
        match self {
            Self::Scalar { curve, .. } => curve.next_key_frame(frame),
            Self::Vector { track, .. } => track.next_key_frame(frame),
        }
    }

    fn previous_key_frame(&self, frame: f32) -> Option<f32> {
        match self {
            Self::Scalar { curve, .. } => curve.previous_key_frame(frame),
            Self::Vector { track, .. } => track.previous_key_frame(frame),
        }
    }

    fn label(&self, kind: NodeKind) -> String {
        match self {
            Self::Scalar { id, .. } => channel_label(kind, *id),
            Self::Vector { index, .. } => {
                let label = nodes::def(kind)
                    .params
                    .get(*index)
                    .map(|param| param.label.to_string())
                    .unwrap_or_else(|| "Vector".to_string());
                format!("{label} (vector)")
            }
        }
    }
}

/// Outgoing and incoming tangent controls for one selected key. Returns true
/// when the curve changed.
fn key_tangent_controls(
    ui: &mut egui::Ui,
    curve: &mut Channel,
    frame: f32,
    key: &mut crate::anim::Key,
) -> bool {
    let Some(index) = curve.key_index(frame) else {
        return false;
    };
    let auto_slope = curve.auto_slope(index);
    let mut changed = false;
    let mut out_auto = key.out_tangent.is_none();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Out")
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
        if ui.checkbox(&mut out_auto, "Auto").changed() {
            if out_auto {
                curve.set_tangent(frame, false, None);
                key.out_tangent = None;
            } else {
                curve.set_tangent(frame, false, Some(auto_slope));
                key.out_tangent = Some(auto_slope);
            }
            changed = true;
        }
        let mut slope = key.out_tangent.unwrap_or(auto_slope);
        if !out_auto {
            if ui::number_f32(ui, &mut slope, 2, 0.05, 56.0) {
                curve.set_tangent(frame, false, Some(slope));
                key.out_tangent = Some(slope);
                changed = true;
            }
        } else {
            ui.label(
                RichText::new(format!("{auto_slope:.2}"))
                    .font(theme::mono(theme::FONT_MONO))
                    .color(theme::text_muted()),
            );
        }
    });
    let mut in_auto = key.in_tangent.is_none();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("In")
                .font(theme::label_small())
                .color(theme::text_muted()),
        );
        if ui.checkbox(&mut in_auto, "Auto").changed() {
            if in_auto {
                curve.set_tangent(frame, true, None);
                key.in_tangent = None;
            } else {
                curve.set_tangent(frame, true, Some(auto_slope));
                key.in_tangent = Some(auto_slope);
            }
            changed = true;
        }
        let mut slope = key.in_tangent.unwrap_or(auto_slope);
        if !in_auto {
            if ui::number_f32(ui, &mut slope, 2, 0.05, 56.0) {
                curve.set_tangent(frame, true, Some(slope));
                key.in_tangent = Some(slope);
                changed = true;
            }
        } else {
            ui.label(
                RichText::new(format!("{auto_slope:.2}"))
                    .font(theme::mono(theme::FONT_MONO))
                    .color(theme::text_muted()),
            );
        }
    });
    changed
}

/// Set the tangent of the key at `frame` toward the pointer position. Dragging
/// a handle of a non-Bezier key switches the key to Bezier.
fn drag_tangent(
    curve: &mut Channel,
    frame: f32,
    incoming: bool,
    pointer_frame: f32,
    pointer_value: f32,
) -> bool {
    let Some(index) = curve.key_index(frame) else {
        return false;
    };
    let key = curve.keys[index];
    let run = pointer_frame - key.frame;
    if run.abs() <= 0.05 {
        return false;
    }
    let slope = (pointer_value - key.value) / run;
    let mut changed = curve.set_tangent(key.frame, incoming, Some(slope));
    if changed && key.interp != crate::anim::Interpolation::Bezier {
        changed = curve.set_interp(key.frame, crate::anim::Interpolation::Bezier);
    }
    changed
}

fn channel_label(kind: NodeKind, channel: u32) -> String {
    let index = (channel / 4) as usize;
    let component = (channel % 4) as usize;
    let params = &nodes::def(kind).params;
    let Some(param) = params.get(index) else {
        return format!("Channel {channel}");
    };
    if param.components > 1 {
        let suffix = ["X", "Y", "Z"].get(component).copied().unwrap_or("?");
        format!("{}·{suffix}", param.label)
    } else {
        param.label.to_string()
    }
}

fn axis_gizmo(ui: &egui::Ui, rect: egui::Rect) {
    let center = rect.left_bottom() + Vec2::new(30.0, -32.0);
    let painter = ui.painter_at(rect);
    painter.circle_filled(center, 22.0, theme::bg_raised());
    painter.circle_stroke(center, 22.0, Stroke::new(1.0, theme::border_subtle()));
    let axes = [
        (Vec2::new(13.5, 5.5), theme::down(), "X"),
        (Vec2::new(0.0, -14.5), theme::up(), "Y"),
        (Vec2::new(-10.5, 8.5), theme::accent(), "Z"),
    ];
    for (vector, color, label) in axes {
        let end = center + vector;
        painter.line_segment([center, end], Stroke::new(1.5, color));
        painter.circle_filled(end, 2.4, color);
        painter.text(
            end + vector.normalized() * 7.0,
            Align2::CENTER_CENTER,
            label,
            theme::label_small(),
            color,
        );
    }
}

fn truncate_middle(value: &str, max: usize) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= max {
        return value.to_string();
    }
    let keep = max.saturating_sub(1);
    let start = keep / 2;
    let end = keep - start;
    format!(
        "{}…{}",
        chars[..start].iter().collect::<String>(),
        chars[chars.len() - end..].iter().collect::<String>()
    )
}

fn color32(color: [f32; 3]) -> Color32 {
    theme::srgb(color)
}

/// Index of the point nearest to `pos` within 14 screen pixels.
fn nearest_screen_point(
    viewport: &crate::viewport::Viewport,
    rect: egui::Rect,
    points: &[glam::Vec3],
    pos: egui::Pos2,
) -> Option<usize> {
    points
        .iter()
        .enumerate()
        .filter_map(|(index, point)| {
            let screen = viewport.screen_position(rect, *point)?;
            Some((index, screen.distance(pos)))
        })
        .filter(|(_, distance)| *distance <= 14.0)
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(index, _)| index)
}

/// Cap for the live preview texture width in physical pixels. Larger panes
/// keep their aspect ratio and are ordered down to this width.
pub(crate) const PREVIEW_MAX_WIDTH: u32 = 2048;
/// How long the view must hold still before the preview is redrawn at the
/// full physical pixel size instead of the half-size draft.
pub(crate) const PREVIEW_SETTLE_SECONDS: f64 = 0.18;
const PREVIEW_DRAFT_MIN: u32 = 240;
const PREVIEW_DRAFT_MAX: u32 = 512;

/// Texture the Scene View live preview keeps between frames.
#[derive(Default)]
pub(crate) struct PreviewCache {
    /// Hash of the scene state: geometry, camera, lights, material and bake.
    pub key: u64,
    /// Input time when `key` last changed.
    pub changed_at: f64,
    /// `(key, width, height)` of the image currently in `texture`.
    pub rendered: Option<(u64, u32, u32)>,
    pub texture: Option<egui::TextureHandle>,
}

/// Pixel size of the Scene View live CPU preview for a pane that is
/// `width_pt` x `height_pt` egui points at `pixels_per_point` physical pixels
/// per point. The preview fills the whole pane, so it renders at the pane's
/// physical pixel size. Width is capped at `cap`; height keeps the pane's
/// aspect ratio.
pub(crate) fn preview_render_size(
    width_pt: f32,
    height_pt: f32,
    pixels_per_point: f32,
    cap: u32,
) -> [u32; 2] {
    let width_pt = if width_pt.is_finite() {
        width_pt.max(1.0)
    } else {
        1.0
    };
    let height_pt = if height_pt.is_finite() {
        height_pt.max(1.0)
    } else {
        1.0
    };
    let scale = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    let width = ((width_pt * scale).round() as u32).clamp(1, cap.max(1));
    let height = (((height_pt / width_pt) * width as f32).round() as u32).max(1);
    [width, height]
}

/// Draft size while the camera or scene is moving: half the full width,
/// clamped so feedback stays quick on large panes and still beats a fixed
/// tiny target on small ones.
pub(crate) fn preview_draft_size(full: [u32; 2]) -> [u32; 2] {
    let full = [full[0].max(1), full[1].max(1)];
    let target = (full[0] / 2).max(PREVIEW_DRAFT_MIN).min(PREVIEW_DRAFT_MAX);
    let width = target.min(full[0]).max(1);
    let height = ((full[1] as f32) * (width as f32 / full[0] as f32))
        .round()
        .max(1.0) as u32;
    [width, height]
}
/// Drag state for the APEX canvas: mode 0 pans the view, mode 1 moves a node.
#[derive(Clone, Copy)]
struct ApexDrag {
    mode: u8,
    id: u32,
    start: [f32; 2],
    origin: [f32; 2],
}

/// The clip key fields the APEX pane edits before adding or removing a key.
#[derive(Clone, Copy)]
struct ApexClipEdit {
    joint: u32,
    frame: f32,
    rotation: [f32; 3],
    translation: [f32; 3],
}

impl Default for ApexClipEdit {
    fn default() -> Self {
        Self {
            joint: 0,
            frame: 1.0,
            rotation: [0.0; 3],
            translation: [0.0; 3],
        }
    }
}

fn apex_data_key(tag: &'static str, node: NodeId) -> egui::Id {
    egui::Id::new(("stream-apex", tag, node.index()))
}

/// A short one-line description of an APEX node's values.
fn apex_node_summary(node: &crate::apex::Node) -> String {
    let v = |index: usize| node.values.get(index).copied().unwrap_or(0.0);
    match node.kind.trim().to_ascii_lowercase().as_str() {
        "joint" => format!("joint {}", v(0).round() as i32),
        "wave" => format!(
            "{:.0} amp · {:.2} Hz · {}",
            v(0),
            v(1),
            ["X", "Y", "Z"][v(3).round().clamp(0.0, 2.0) as usize]
        ),
        "constant" => format!("{:.2}, {:.2}, {:.2}", v(0), v(1), v(2)),
        "add" => "a + b".to_string(),
        "multiply" => "a × b".to_string(),
        "scale" => format!("× {:.2}, {:.2}, {:.2}", v(0), v(1), v(2)),
        "rotate" => format!("rot {:.0}, {:.0}, {:.0}°", v(0), v(1), v(2)),
        "ik" => format!("aim {} → {}", v(0).round() as i32, v(1).round() as i32),
        "output" => format!("joint {}", v(0).round() as i32),
        _ => String::new(),
    }
}

impl PaneViewer<'_> {
    /// The APEX pane: a wire canvas for the selected APEX Rig node's graph, a
    /// side column with the selected node's values, Save and Load, and the
    /// scene clips with their keys. Edits write straight back into the node's
    /// Graph parameter or the scene's clip list.
    fn apex_pane(&mut self, ui: &mut egui::Ui) {
        use crate::apex;
        use crate::rigging::A_GRAPH;
        let node_id = self
            .selected
            .filter(|id| {
                self.graph
                    .node(*id)
                    .is_some_and(|node| node.kind == NodeKind::ApexRig)
            })
            .or_else(|| {
                self.graph.nodes().into_iter().find(|id| {
                    self.graph
                        .node(*id)
                        .is_some_and(|node| node.kind == NodeKind::ApexRig)
                })
            });
        let Some(node_id) = node_id else {
            empty_state(
                ui,
                "No APEX Rig Node",
                "Add an APEX Rig node to draw its graph and edit the scene clips",
            );
            return;
        };
        let title = self
            .graph
            .node(node_id)
            .map(|node| node.title.clone())
            .unwrap_or_default();
        let text = self
            .graph
            .node(node_id)
            .map(|node| node.params.string(A_GRAPH).to_string())
            .unwrap_or_default();
        let mut graph = match apex::Graph::parse(&text) {
            Ok(graph) => graph,
            Err(error) => {
                pane_toolbar(ui, |ui| {
                    ui.label(
                        RichText::new("APEX graph")
                            .font(theme::medium(12.0))
                            .color(theme::text_primary()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!("{title} · graph parameter is not valid JSON"))
                            .font(theme::label_small())
                            .color(theme::down()),
                    );
                });
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(error)
                                .font(theme::code())
                                .color(theme::down()),
                        );
                        ui.add_space(6.0);
                        if ui.add(Button::new("Reset to demo graph")).clicked() {
                            if let Some(node) = self.graph.node_mut(node_id) {
                                node.params.0[A_GRAPH] = Value::Text(apex::demo_graph().to_text());
                            }
                            self.mutated = true;
                        }
                    });
                return;
            }
        };
        let mut clips = self.graph.apex.clips.clone();
        let mut changed = false;
        let mut clips_changed = false;
        let report = apex::last_report();

        pane_toolbar(ui, |ui| {
            ui.label(
                RichText::new("APEX graph")
                    .font(theme::medium(12.0))
                    .color(theme::text_primary()),
            );
            ui.add_space(6.0);
            let wires: usize = graph
                .nodes
                .iter()
                .map(|node| node.inputs.iter().filter(|input| input.is_some()).count())
                .sum();
            ui.label(
                RichText::new(format!(
                    "{title} · {} nodes · {wires} wires",
                    graph.nodes.len()
                ))
                .font(theme::label_small())
                .color(theme::text_muted()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let status = match &report {
                    Some(report) => match &report.error {
                        Some(error) => format!("error: {error}"),
                        None => format!(
                            "evaluated · {} nodes · {} steps · {} outputs",
                            report.nodes, report.steps, report.outputs
                        ),
                    },
                    None => "not evaluated yet".to_string(),
                };
                ui.label(
                    RichText::new(status)
                        .font(theme::mono(theme::FONT_MONO))
                        .color(
                            if report.as_ref().is_some_and(|report| report.error.is_some()) {
                                theme::down()
                            } else {
                                theme::text_muted()
                            },
                        ),
                );
            });
        });

        // Right side: the selected node's values, Save/Load and scene clips.
        egui::Panel::right(egui::Id::new(("stream-apex-side", node_id.index())))
            .resizable(false)
            .exact_size(340.0)
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("apex-side-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Frame::new()
                            .inner_margin(Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                theme::overline(ui, "Node");
                                let mut selected = ui
                                    .data(|data| data.get_temp::<u32>(apex_data_key("sel", node_id)))
                                    .unwrap_or(0);
                                if graph.node(selected).is_none() {
                                    selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
                                }
                                let entries: Vec<(u32, String)> = graph
                                    .nodes
                                    .iter()
                                    .map(|node| (node.id, node.kind.clone()))
                                    .collect();
                                if entries.is_empty() {
                                    ui.label(
                                        RichText::new("The graph has no nodes. Add one below.")
                                            .font(theme::body_small())
                                            .color(theme::text_muted()),
                                    );
                                } else {
                                    let labels: Vec<String> = entries
                                        .iter()
                                        .map(|(id, kind)| format!("{id} {kind}"))
                                        .collect();
                                    let options: Vec<&str> =
                                        labels.iter().map(String::as_str).collect();
                                    let mut chosen = entries
                                        .iter()
                                        .position(|(id, _)| *id == selected)
                                        .unwrap_or(0);
                                    if ui::select(
                                        ui,
                                        &format!("apex-pick-{}", node_id.index()),
                                        &mut chosen,
                                        &options,
                                        180.0,
                                    ) {
                                        selected = entries[chosen].0;
                                    }
                                }
                                ui.data_mut(|data| {
                                    data.insert_temp(apex_data_key("sel", node_id), selected)
                                });
                                if let Some(index) = graph.nodes.iter().position(|node| node.id == selected) {
                                    let kind_now = graph.nodes[index].kind.clone();
                                    let options: Vec<&str> = apex::KINDS.to_vec();
                                    let mut chosen = apex::KINDS
                                        .iter()
                                        .position(|kind| kind.eq_ignore_ascii_case(kind_now.trim()))
                                        .unwrap_or(0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Kind")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        );
                                        if ui::select(
                                            ui,
                                            &format!("apex-kind-{}", node_id.index()),
                                            &mut chosen,
                                            &options,
                                            116.0,
                                        ) {
                                            let new_kind = apex::KINDS[chosen];
                                            if !new_kind.eq_ignore_ascii_case(&kind_now) {
                                                let pos = graph.nodes[index].pos;
                                                let id = graph.nodes[index].id;
                                                let name = graph.nodes[index].name.clone();
                                                let mut fresh = apex::default_node(id, new_kind, pos);
                                                fresh.name = name;
                                                graph.nodes[index] = fresh;
                                                changed = true;
                                            }
                                        }
                                    });
                                    let mut name = graph.nodes[index].name.clone();
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Name")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        );
                                        if ui::text_input_sized(ui, &mut name, "optional", 160.0, false)
                                            .changed()
                                        {
                                            graph.nodes[index].name = name;
                                            changed = true;
                                        }
                                    });
                                    let (labels, _) = apex::kind_fields(&graph.nodes[index].kind.clone());
                                    for (slot, label) in labels.iter().enumerate() {
                                        let current =
                                            graph.nodes[index].values.get(slot).copied().unwrap_or(0.0);
                                        let mut value = current;
                                        let integer = *label == "Joint" || *label == "End joint";
                                        let mut edited = false;
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(*label)
                                                    .font(theme::label_small())
                                                    .color(theme::text_muted()),
                                            );
                                            if *label == "Axis" {
                                                let mut axis =
                                                    current.round().clamp(0.0, 2.0) as usize;
                                                if ui::select(
                                                    ui,
                                                    &format!("apex-axis-{}-{slot}", node_id.index()),
                                                    &mut axis,
                                                    &["X", "Y", "Z"],
                                                    64.0,
                                                ) {
                                                    value = axis as f32;
                                                    edited = true;
                                                }
                                            } else {
                                                let mut drag = egui::DragValue::new(&mut value)
                                                    .speed(if integer { 1.0 } else { 0.05 });
                                                drag = if integer {
                                                    drag.range(0.0..=63.0)
                                                } else {
                                                    drag.range(-100000.0..=100000.0)
                                                };
                                                if ui.add(drag).changed() {
                                                    if integer {
                                                        value = value.round();
                                                    }
                                                    edited = true;
                                                }
                                            }
                                        });
                                        if edited {
                                            while graph.nodes[index].values.len() <= slot {
                                                graph.nodes[index].values.push(0.0);
                                            }
                                            graph.nodes[index].values[slot] = value;
                                            changed = true;
                                        }
                                    }
                                    let copy = apex_node_summary(&graph.nodes[index]);
                                    ui.label(
                                        RichText::new(copy)
                                            .font(theme::mono(theme::FONT_MONO))
                                            .color(theme::text_secondary()),
                                    );
                                    if ui.add(Button::new("Delete node")).clicked() {
                                        graph.remove_node(selected);
                                        selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
                                        ui.data_mut(|data| {
                                            data.insert_temp(apex_data_key("sel", node_id), selected)
                                        });
                                        changed = true;
                                    }
                                }

                                ui.add_space(8.0);
                                theme::overline(ui, "Add node");
                                let mut add_choice = ui
                                    .data(|data| data.get_temp::<usize>(apex_data_key("add", node_id)))
                                    .unwrap_or(0)
                                    .min(apex::KINDS.len() - 1);
                                let options: Vec<&str> = apex::KINDS.to_vec();
                                ui.horizontal(|ui| {
                                    ui::select(
                                        ui,
                                        &format!("apex-add-{}", node_id.index()),
                                        &mut add_choice,
                                        &options,
                                        116.0,
                                    );
                                    if ui.add(Button::new("Add")).clicked() {
                                        let max_x = graph
                                            .nodes
                                            .iter()
                                            .map(|node| node.pos[0])
                                            .fold(0.0f32, f32::max);
                                        match graph.add_node(apex::KINDS[add_choice], [max_x + 150.0, 24.0]) {
                                            Ok(id) => {
                                                selected = id;
                                                ui.data_mut(|data| {
                                                    data.insert_temp(
                                                        apex_data_key("sel", node_id),
                                                        selected,
                                                    )
                                                });
                                                changed = true;
                                            }
                                            Err(error) => {
                                                ui.data_mut(|data| {
                                                    data.insert_temp(
                                                        apex_data_key("msg", node_id),
                                                        error,
                                                    )
                                                });
                                            }
                                        }
                                    }
                                });
                                ui.data_mut(|data| {
                                    data.insert_temp(apex_data_key("add", node_id), add_choice)
                                });
                                if ui.add(Button::new("Demo graph")).clicked() {
                                    graph = apex::demo_graph();
                                    selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
                                    ui.data_mut(|data| {
                                        data.insert_temp(apex_data_key("sel", node_id), selected)
                                    });
                                    changed = true;
                                }

                                ui.add_space(8.0);
                                theme::overline(ui, "File");
                                let mut path = ui
                                    .data(|data| data.get_temp::<String>(apex_data_key("path", node_id)))
                                    .unwrap_or_else(|| "stream_rig.apex.json".to_string());
                                if ui::text_input_sized(ui, &mut path, "graph file", 200.0, false)
                                    .changed()
                                {
                                    ui.data_mut(|data| {
                                        data.insert_temp(apex_data_key("path", node_id), path.clone())
                                    });
                                }
                                ui.horizontal(|ui| {
                                    if ui.add(Button::new("Save")).clicked() {
                                        let message = match apex::save(&path, &graph) {
                                            Ok(()) => format!("Saved {} nodes to {path}", graph.nodes.len()),
                                            Err(error) => error,
                                        };
                                        ui.data_mut(|data| {
                                            data.insert_temp(apex_data_key("msg", node_id), message)
                                        });
                                    }
                                    if ui.add(Button::new("Load")).clicked() {
                                        match apex::load(&path) {
                                            Ok(loaded) => {
                                                graph = loaded;
                                                selected =
                                                    graph.nodes.first().map(|node| node.id).unwrap_or(0);
                                                ui.data_mut(|data| {
                                                    data.insert_temp(
                                                        apex_data_key("sel", node_id),
                                                        selected,
                                                    )
                                                });
                                                changed = true;
                                                let message = format!("Loaded {path}");
                                                ui.data_mut(|data| {
                                                    data.insert_temp(
                                                        apex_data_key("msg", node_id),
                                                        message,
                                                    )
                                                });
                                            }
                                            Err(error) => {
                                                ui.data_mut(|data| {
                                                    data.insert_temp(
                                                        apex_data_key("msg", node_id),
                                                        error,
                                                    )
                                                });
                                            }
                                        }
                                    }
                                });
                                if let Some(message) = ui
                                    .data(|data| data.get_temp::<String>(apex_data_key("msg", node_id)))
                                    && !message.is_empty()
                                {
                                    ui.label(
                                        RichText::new(message)
                                            .font(theme::label_small())
                                            .color(theme::text_secondary()),
                                    );
                                }

                                ui.add_space(10.0);
                                theme::overline(ui, "Scene clips");
                                let mut selected_clip = ui
                                    .data(|data| data.get_temp::<usize>(apex_data_key("clip", node_id)))
                                    .unwrap_or(0);
                                if selected_clip >= clips.len() {
                                    selected_clip = 0;
                                }
                                if !clips.is_empty() {
                                    let labels: Vec<String> = clips
                                        .iter()
                                        .enumerate()
                                        .map(|(index, clip)| format!("{} {}", index + 1, clip.name))
                                        .collect();
                                    let options: Vec<&str> = labels.iter().map(String::as_str).collect();
                                    let mut chosen = selected_clip.min(clips.len() - 1);
                                    if ui::select(
                                        ui,
                                        &format!("apex-clip-{}", node_id.index()),
                                        &mut chosen,
                                        &options,
                                        180.0,
                                    ) {
                                        selected_clip = chosen;
                                    }
                                }
                                ui.horizontal(|ui| {
                                    if ui.add(Button::new("New clip")).clicked() {
                                        clips.push(crate::graph::ApexClip {
                                            name: format!("clip{}", clips.len() + 1),
                                            tracks: Vec::new(),
                                            fps: 24.0,
                                            start: 1.0,
                                            end: 24.0,
                                            looped: false,
                                        });
                                        selected_clip = clips.len() - 1;
                                        clips_changed = true;
                                    }
                                    if !clips.is_empty() && ui.add(Button::new("Delete clip")).clicked() {
                                        let remove = selected_clip.min(clips.len() - 1);
                                        clips.remove(remove);
                                        selected_clip = 0;
                                        clips_changed = true;
                                    }
                                });
                                ui.data_mut(|data| {
                                    data.insert_temp(apex_data_key("clip", node_id), selected_clip)
                                });
                                if let Some(clip) = clips.get_mut(selected_clip) {
                                    let mut name = clip.name.clone();
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Name")
                                                .font(theme::label_small())
                                                .color(theme::text_muted()),
                                        );
                                        if ui::text_input_sized(ui, &mut name, "clip name", 150.0, false)
                                            .changed()
                                        {
                                            clip.name = name;
                                            clips_changed = true;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("FPS").font(theme::label_small()).color(theme::text_muted()));
                                        clips_changed |= ui
                                            .add(egui::DragValue::new(&mut clip.fps).speed(1.0).range(1.0..=240.0))
                                            .changed();
                                        ui.label(RichText::new("Start").font(theme::label_small()).color(theme::text_muted()));
                                        clips_changed |= ui
                                            .add(egui::DragValue::new(&mut clip.start).speed(0.5))
                                            .changed();
                                        ui.label(RichText::new("End").font(theme::label_small()).color(theme::text_muted()));
                                        clips_changed |= ui
                                            .add(egui::DragValue::new(&mut clip.end).speed(0.5))
                                            .changed();
                                    });
                                    clips_changed |= ui::check(ui, &mut clip.looped, "Loop");
                                    let (start, end) = clip.range();
                                    ui.label(
                                        RichText::new(format!(
                                            "frames {start:.0}–{end:.0} · {} joints keyed · keys at {:?}",
                                            clip.animated_joints().len(),
                                            clip.key_frames()
                                        ))
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                    );
                                    let mut edit = ui
                                        .data(|data| data.get_temp::<ApexClipEdit>(apex_data_key("cledit", node_id)))
                                        .unwrap_or_default();
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Joint").font(theme::label_small()).color(theme::text_muted()));
                                        let mut joint = edit.joint;
                                        if ui
                                            .add(egui::DragValue::new(&mut joint).speed(1.0).range(0..=63))
                                            .changed()
                                        {
                                            edit.joint = joint;
                                        }
                                        ui.label(RichText::new("Frame").font(theme::label_small()).color(theme::text_muted()));
                                        ui.add(egui::DragValue::new(&mut edit.frame).speed(0.5));
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Rotate").font(theme::label_small()).color(theme::text_muted()));
                                        for axis in 0..3 {
                                            ui.add(
                                                egui::DragValue::new(&mut edit.rotation[axis])
                                                    .speed(0.5)
                                                    .prefix(["X ", "Y ", "Z "][axis]),
                                            );
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("Move").font(theme::label_small()).color(theme::text_muted()));
                                        for axis in 0..3 {
                                            ui.add(
                                                egui::DragValue::new(&mut edit.translation[axis])
                                                    .speed(0.01)
                                                    .prefix(["X ", "Y ", "Z "][axis]),
                                            );
                                        }
                                    });
                                    ui.data_mut(|data| {
                                        data.insert_temp(apex_data_key("cledit", node_id), edit)
                                    });
                                    ui.horizontal(|ui| {
                                        if ui.add(Button::new("Set key")).clicked() {
                                            clip.set_key(
                                                edit.joint as usize,
                                                edit.frame,
                                                glam::Vec3::from_array(edit.rotation),
                                                glam::Vec3::from_array(edit.translation),
                                            );
                                            clips_changed = true;
                                        }
                                        if ui.add(Button::new("Delete key")).clicked() {
                                            clips_changed |= clip.remove_key(edit.joint as usize, edit.frame);
                                        }
                                    });
                                }
                            });
                    });
            });

        // Canvas fills the rest of the pane.
        const NODE_W: f32 = 124.0;
        const NODE_H: f32 = 46.0;
        let info: Vec<(u32, String, String, [f32; 2], Vec<Option<u32>>)> = graph
            .nodes
            .iter()
            .map(|node| {
                (
                    node.id,
                    node.kind.clone(),
                    apex_node_summary(node),
                    node.pos,
                    node.inputs.clone(),
                )
            })
            .collect();
        let mut max_x = 1.0f32;
        let mut max_y = 1.0f32;
        for entry in &info {
            max_x = max_x.max(entry.3[0] + NODE_W + 24.0);
            max_y = max_y.max(entry.3[1] + NODE_H + 24.0);
        }
        let canvas_size = Vec2::new(
            ui.available_width().max(200.0),
            ui.available_height().max(160.0),
        );
        let (_, rect) = ui.allocate_space(canvas_size);
        let response = ui.interact(
            rect,
            egui::Id::new(("apex-canvas-surface", node_id.index())),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(4), theme::bg_canvas());
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0, theme::border_subtle()),
            egui::StrokeKind::Inside,
        );
        let fit_key = apex_data_key("fit", node_id);
        let pan_key = apex_data_key("pan", node_id);
        let zoom_key = apex_data_key("zoom", node_id);
        let drag_key = apex_data_key("drag", node_id);
        let link_key = apex_data_key("link", node_id);
        let mut fit = ui
            .data(|data| data.get_temp::<bool>(fit_key))
            .unwrap_or(true);
        let mut pan = ui
            .data(|data| data.get_temp::<[f32; 2]>(pan_key))
            .unwrap_or([14.0, 14.0]);
        let mut zoom = ui
            .data(|data| data.get_temp::<f32>(zoom_key))
            .unwrap_or(1.0);
        let margin = 16.0f32;
        if fit {
            let fit_zoom = (((rect.width() - margin * 2.0) / max_x)
                .min((rect.height() - margin * 2.0) / max_y)
                .min(1.05))
            .clamp(0.3, 1.05);
            zoom = fit_zoom;
            pan = [
                ((rect.width() - max_x * fit_zoom) * 0.5).max(margin),
                margin,
            ];
        }
        let origin = rect.min;
        let view = [pan[0], pan[1], zoom];
        let to_screen = move |p: [f32; 2]| -> egui::Pos2 {
            origin + Vec2::new(view[0] + p[0] * view[2], view[1] + p[1] * view[2])
        };
        let output_pos = move |p: [f32; 2]| -> egui::Pos2 {
            to_screen(p) + Vec2::new(NODE_W * view[2], NODE_H * 0.5 * view[2])
        };
        let input_pos = move |p: [f32; 2], slot: usize, count: usize| -> egui::Pos2 {
            let rows = count.max(1) as f32;
            to_screen(p)
                + Vec2::new(
                    0.0,
                    (NODE_H * 0.5 + (slot as f32 - (rows - 1.0) * 0.5) * 15.0) * view[2],
                )
        };
        let pointer = ui.input(|input| input.pointer.interact_pos());
        let mut link = ui
            .data(|data| data.get_temp::<u32>(link_key))
            .filter(|source| graph.node(*source).is_some())
            .unwrap_or(0);
        let hit_node = |p: egui::Pos2| -> Option<u32> {
            for entry in info.iter().rev() {
                let min = to_screen(entry.3);
                let size = Vec2::new(NODE_W * zoom, NODE_H * zoom);
                if egui::Rect::from_min_size(min, size).contains(p) {
                    return Some(entry.0);
                }
            }
            None
        };
        let hit_out = |p: egui::Pos2| -> Option<u32> {
            info.iter()
                .find(|entry| p.distance(output_pos(entry.3)) <= 10.0)
                .map(|entry| entry.0)
        };
        let hit_in = |p: egui::Pos2| -> Option<(u32, usize)> {
            for entry in &info {
                for slot in 0..entry.4.len() {
                    if p.distance(input_pos(entry.3, slot, entry.4.len())) <= 10.0 {
                        return Some((entry.0, slot));
                    }
                }
            }
            None
        };
        let mut selected = ui
            .data(|data| data.get_temp::<u32>(apex_data_key("sel", node_id)))
            .unwrap_or(0);
        if link == 0 && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            ui.data_mut(|data| data.insert_temp(link_key, 0u32));
        }

        if response.drag_started()
            && let Some(p) = pointer
        {
            let start = ui.input(|input| input.pointer.press_origin()).unwrap_or(p);
            if let Some(source) = hit_out(start) {
                link = source;
            } else if let Some(id) = hit_node(start) {
                selected = id;
                let origin_pos = graph.node(id).map(|node| node.pos).unwrap_or([0.0, 0.0]);
                ui.data_mut(|data| {
                    data.insert_temp(
                        drag_key,
                        ApexDrag {
                            mode: 1,
                            id,
                            start: [p.x, p.y],
                            origin: origin_pos,
                        },
                    )
                });
            } else {
                ui.data_mut(|data| {
                    data.insert_temp(
                        drag_key,
                        ApexDrag {
                            mode: 0,
                            id: 0,
                            start: [p.x, p.y],
                            origin: pan,
                        },
                    )
                });
            }
        }
        if response.dragged()
            && let Some(p) = pointer
            && let Some(drag) = ui.data(|data| data.get_temp::<ApexDrag>(drag_key))
        {
            let delta = [p.x - drag.start[0], p.y - drag.start[1]];
            if drag.mode == 0 {
                pan = [drag.origin[0] + delta[0], drag.origin[1] + delta[1]];
                fit = false;
            } else if let Some(node) = graph.node_mut(drag.id) {
                node.pos = [
                    drag.origin[0] + delta[0] / zoom,
                    drag.origin[1] + delta[1] / zoom,
                ];
                changed = true;
            }
        }
        if response.drag_stopped() {
            let drag = ui.data(|data| data.get_temp::<ApexDrag>(drag_key));
            if let Some(drag) = drag
                && drag.mode == 1
            {
                // The node drag already wrote its final position.
                let _ = drag;
            }
            ui.data_mut(|data| data.remove::<ApexDrag>(drag_key));
            if link != 0
                && let Some(p) = pointer
            {
                let message = if let Some(target) = hit_node(p) {
                    connect_apex(&mut graph, link, target)
                } else {
                    None
                };
                if let Some(message) = message {
                    ui.data_mut(|data| data.insert_temp(apex_data_key("msg", node_id), message));
                }
                link = 0;
            }
        }
        if response.clicked()
            && let Some(p) = pointer
        {
            if let Some(source) = hit_out(p) {
                link = if link == source { 0 } else { source };
                selected = source;
            } else if let Some((target, slot)) = hit_in(p) {
                selected = target;
                if link != 0 && link != target {
                    let message = connect_apex(&mut graph, link, target);
                    if let Some(message) = message {
                        ui.data_mut(|data| {
                            data.insert_temp(apex_data_key("msg", node_id), message)
                        });
                    }
                    link = 0;
                } else if link == 0 && graph.disconnect(target, slot) {
                    changed = true;
                }
            } else if let Some(target) = hit_node(p) {
                selected = target;
                if link != 0 && link != target {
                    let message = connect_apex(&mut graph, link, target);
                    if let Some(message) = message {
                        ui.data_mut(|data| {
                            data.insert_temp(apex_data_key("msg", node_id), message)
                        });
                    }
                    link = 0;
                }
            }
        }
        ui.data_mut(|data| {
            data.insert_temp(link_key, link);
            data.insert_temp(pan_key, pan);
            data.insert_temp(zoom_key, zoom);
            data.insert_temp(fit_key, fit);
            data.insert_temp(apex_data_key("sel", node_id), selected);
        });

        // Wires behind the cards.
        for entry in &info {
            for (slot, source) in entry.4.iter().enumerate() {
                let Some(source) = *source else {
                    continue;
                };
                let Some(src) = info.iter().find(|other| other.0 == source) else {
                    continue;
                };
                let start = output_pos(src.3);
                let end = input_pos(entry.3, slot, entry.4.len());
                let span = (end.x - start.x).abs().max(24.0) * 0.5;
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [
                        start,
                        start + Vec2::new(span, 0.0),
                        end - Vec2::new(span, 0.0),
                        end,
                    ],
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(1.6, theme::alpha(theme::accent(), 200)),
                ));
            }
        }
        if link != 0
            && let Some(src) = info.iter().find(|entry| entry.0 == link)
            && let Some(end) = pointer
        {
            let start = output_pos(src.3);
            painter.line_segment([start, end], Stroke::new(1.8, theme::accent()));
        }

        // Cards, ports and labels.
        for entry in &info {
            let (id, kind, subtitle, pos, inputs) = entry;
            let min = to_screen(*pos);
            let size = Vec2::new(NODE_W * zoom, NODE_H * zoom);
            let card = egui::Rect::from_min_size(min, size);
            let selected_here = selected == *id;
            painter.rect_filled(card, CornerRadius::same(6), theme::bg_raised());
            if selected_here {
                painter.rect_filled(
                    card,
                    CornerRadius::same(6),
                    theme::alpha(theme::accent(), 26),
                );
            }
            let kind_index = apex::KINDS
                .iter()
                .position(|known| known.eq_ignore_ascii_case(kind.trim()))
                .unwrap_or(0);
            let accent_colour = theme::spectrum(kind_index + 1).ink;
            painter.rect_filled(
                egui::Rect::from_min_size(min, Vec2::new(4.0 * zoom, size.y)),
                CornerRadius::same(2),
                accent_colour,
            );
            painter.rect_stroke(
                card,
                CornerRadius::same(6),
                if selected_here {
                    Stroke::new(1.8, theme::accent())
                } else {
                    Stroke::new(1.0, theme::border_strong())
                },
                egui::StrokeKind::Inside,
            );
            let font_size = (11.0 * zoom).clamp(8.0, 12.0);
            painter.text(
                min + Vec2::new(10.0 * zoom.max(0.6), 6.0 * zoom),
                Align2::LEFT_TOP,
                kind,
                theme::medium(font_size),
                theme::text_primary(),
            );
            painter.text(
                min + Vec2::new(10.0 * zoom.max(0.6), 22.0 * zoom),
                Align2::LEFT_TOP,
                if subtitle.is_empty() {
                    format!("#{id}")
                } else {
                    format!("#{id} · {subtitle}")
                },
                theme::medium((8.5 * zoom).clamp(7.0, 9.0)),
                theme::text_muted(),
            );
            let out = output_pos(*pos);
            let hovered_out = pointer.is_some_and(|p| p.distance(out) <= 9.0);
            painter.circle_filled(
                out,
                if hovered_out || link == *id { 6.0 } else { 4.5 },
                accent_colour,
            );
            painter.circle_stroke(out, 6.5, Stroke::new(1.0, theme::bg_canvas()));
            for slot in 0..inputs.len() {
                let port = input_pos(*pos, slot, inputs.len());
                let hovered = pointer.is_some_and(|p| p.distance(port) <= 9.0);
                painter.circle_filled(
                    port,
                    if hovered { 6.0 } else { 4.5 },
                    if inputs[slot].is_some() {
                        accent_colour
                    } else {
                        theme::bg_sunken()
                    },
                );
                painter.circle_stroke(
                    port,
                    if hovered { 6.0 } else { 4.5 },
                    Stroke::new(1.0, theme::border_strong()),
                );
            }
        }
        if info.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "No nodes yet. Add one from the side column.",
                theme::body_small(),
                theme::text_muted(),
            );
        }

        if changed {
            if let Some(node) = self.graph.node_mut(node_id) {
                node.params.0[A_GRAPH] = Value::Text(graph.to_text());
            }
            self.mutated = true;
        }
        if clips_changed {
            self.graph.apex.clips = clips;
            self.mutated = true;
        }
    }
}

/// Connect `source` to the first free input of `target` (or input 1 when full)
/// and return a message to show in the pane when the wire was refused.
fn connect_apex(graph: &mut crate::apex::Graph, source: u32, target: u32) -> Option<String> {
    let slot = graph
        .node(target)
        .map(|node| {
            node.inputs
                .iter()
                .position(|input| input.is_none())
                .unwrap_or(0)
        })
        .unwrap_or(0);
    match graph.connect(source, target, slot) {
        Ok(()) => None,
        Err(error) => Some(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;

    #[test]
    fn preview_render_size_matches_the_pane_physical_pixels() {
        // A 960 x 400 point pane at 100 %, 125 % and 150 % display scaling.
        assert_eq!(preview_render_size(960.0, 400.0, 1.0, 2048), [960, 400]);
        assert_eq!(preview_render_size(960.0, 400.0, 1.25, 2048), [1200, 500]);
        assert_eq!(preview_render_size(960.0, 400.0, 1.5, 2048), [1440, 600]);
        assert_eq!(preview_render_size(640.0, 300.0, 2.0, 2048), [1280, 600]);
        // The old fixed 240 px wide preview fails all three scaled checks.
        for scale in [1.0f32, 1.25, 1.5] {
            let [width, height] = preview_render_size(960.0, 400.0, scale, 2048);
            assert!(width >= 950, "a 960 pt pane must not render at 240 px");
            let ratio = width as f32 / height as f32;
            assert!((ratio - 2.4).abs() < 0.02, "aspect {ratio}");
        }
    }

    #[test]
    fn preview_render_size_caps_huge_panes_and_survives_bad_input() {
        // 4K wide pane: width is capped, height keeps the aspect ratio.
        assert_eq!(preview_render_size(3000.0, 1000.0, 1.5, 2048), [2048, 683]);
        assert_eq!(preview_render_size(0.0, 0.0, 1.0, 2048), [1, 1]);
        assert_eq!(preview_render_size(-50.0, 20.0, 0.0, 0), [1, 20]);
        assert_eq!(preview_render_size(20.0, 0.0, 1.0, 2048), [20, 1]);
        let [width, height] = preview_render_size(f32::NAN, 200.0, f32::INFINITY, 2048);
        assert!(width >= 1 && height >= 1);
    }

    #[test]
    fn preview_draft_stays_between_240_and_512_pixels_while_moving() {
        assert_eq!(preview_draft_size([1000, 350]), [500, 175]);
        assert_eq!(preview_draft_size([960, 400]), [480, 200]);
        assert_eq!(preview_draft_size([1600, 500]), [512, 160]);
        assert_eq!(preview_draft_size([300, 100]), [240, 80]);
        // The settled preview is always sharper than the draft.
        for full in [[300u32, 100], [960, 400], [1440, 600], [2048, 700]] {
            let draft = preview_draft_size(full);
            assert!(draft[0] <= full[0], "{draft:?} vs {full:?}");
            assert!(draft[0] >= 240);
        }
    }

    fn resolve_scene(
        cache: &mut SceneGeometryCache,
        graph: &mut Graph,
        frame: f32,
    ) -> Option<Arc<Geometry>> {
        let display = graph.evaluate();
        cache.resolve(graph, display, frame)
    }

    #[test]
    fn vop_vex_panel_shows_source_copies_it_and_names_a_failing_node() {
        use egui_kittest::{Harness, kittest::Queryable};

        fn node(id: u32, kind: &str, inputs: Vec<Option<u32>>, text: Vec<&str>) -> vop::VopNode {
            vop::VopNode {
                id,
                kind: kind.to_string(),
                inputs,
                values: Vec::new(),
                text: text.into_iter().map(str::to_string).collect(),
                pos: [0.0, 0.0],
                name: String::new(),
                subnet: None,
            }
        }
        struct PanelState {
            graph: vop::Graph,
            bind: String,
            copied_at: f64,
        }
        let mut clock = node(1, "Global", vec![], vec!["Time"]);
        clock.values = vec![3.0];
        let mut probe = node(3, "Output", vec![Some(2)], vec!["probe"]);
        probe.values = vec![];
        let graph = vop::Graph {
            nodes: vec![clock, node(2, "Sin", vec![Some(1)], vec![]), probe],
            outputs: vec![],
        };
        let mut harness = Harness::new_ui_state(
            |ui, state: &mut PanelState| {
                if ui.ctx().cumulative_pass_nr() == 0 {
                    crate::theme::apply(ui.ctx());
                    return;
                }
                vop_vex_panel(ui, &state.graph, &state.bind, &mut state.copied_at);
            },
            PanelState {
                graph: graph.clone(),
                bind: "amount".to_string(),
                copied_at: 0.0,
            },
        );
        harness.run();
        assert!(harness.query_by_label("VEX SOURCE").is_some());
        assert!(harness.query_by_label("Copy").is_some());
        harness.get_by_label("Copy").click();
        // One frame only: the CopyText output command belongs to the frame
        // that handles the click, and later frames carry an empty command list.
        harness.step();
        let source = graph
            .compile_vex(vop::Target::Geometry, "amount")
            .expect("the network compiles")
            .source()
            .to_string();
        let copied = harness.output().platform_output.commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if *text == source),
        );
        assert!(
            copied,
            "Copy must put the compiled VEX source on the clipboard (copied_at {}, commands {:?})",
            harness.state().copied_at,
            harness.output().platform_output.commands
        );
        assert!(source.contains("float v1 = @Time;"), "{source}");

        // A graph whose Output node has no input: the panel names node 7 and
        // its compiler message and offers no Copy button.
        let bad = vop::Graph {
            nodes: vec![{
                let mut out = node(7, "Output", vec![None], vec![]);
                out.values = vec![];
                out
            }],
            outputs: vec![],
        };
        harness.state_mut().graph = bad.clone();
        harness.run();
        assert!(harness.query_by_label("Copy").is_none());
        let error = bad
            .compile_vex(vop::Target::Geometry, "amount")
            .expect_err("an unwired Output cannot compile");
        let line = vop_vex_error_line(&bad, &error);
        assert!(line.starts_with("Node 7 (Output): "), "{line}");
        assert!(line.contains("no input wired"), "{line}");
        assert!(
            harness.query_by_label(&line).is_some(),
            "the panel must print {line:?}"
        );
    }

    #[test]
    fn scene_gizmos_never_replace_the_displayed_geometry() {
        let mut graph = Graph::new();
        let mut cache = SceneGeometryCache::default();
        let torus = graph.add_node(NodeKind::Torus, [0.0, 0.0]);
        let torus_points = graph.evaluate().expect("torus display").point_count();

        let camera = graph.add_node(NodeKind::Camera, [180.0, 0.0]);
        assert_eq!(graph.display, Some(torus));
        let composed = resolve_scene(&mut cache, &mut graph, 1.0).expect("torus plus camera gizmo");
        assert!(composed.point_count() > torus_points);

        graph.active_camera = Some(camera);
        let through_camera =
            resolve_scene(&mut cache, &mut graph, 1.0).expect("torus through camera");
        assert_eq!(through_camera.point_count(), torus_points);

        let light = graph.add_node(NodeKind::Light, [360.0, 0.0]);
        assert_eq!(graph.display, Some(torus));
        let lit = resolve_scene(&mut cache, &mut graph, 1.0).expect("torus plus light gizmo");
        assert!(lit.point_count() > torus_points);
        assert_eq!(graph.active_camera, Some(camera));
        assert_eq!(light, graph.nodes()[2]);
    }

    #[test]
    fn a_selected_heightfield_previews_with_height_shading() {
        let mut graph = Graph::new();
        let noise = graph.add_node(NodeKind::HeightfieldNoise, [0.0, 0.0]);
        let mesh = graph.add_node(NodeKind::HeightfieldToMesh, [220.0, 0.0]);
        graph.connect(noise, mesh, 0);
        graph.set_display(Some(mesh));
        let mut cache = SceneGeometryCache::default();
        let display = resolve_scene(&mut cache, &mut graph, 1.0).expect("display mesh");
        let preview = heightfield_preview(&mut graph, Some(noise), Some(Arc::clone(&display)))
            .expect("heightfield preview");
        assert!(preview.heightfield.is_some());
        assert_eq!(preview.point_count(), 65 * 65);
        let lowest = preview
            .colors
            .iter()
            .min_by(|a, b| a.y.total_cmp(&b.y))
            .copied()
            .unwrap();
        let highest = preview
            .colors
            .iter()
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .copied()
            .unwrap();
        assert_ne!(lowest, highest, "height preview colours must vary");
        let unchanged = heightfield_preview(&mut graph, Some(mesh), Some(Arc::clone(&display)))
            .expect("mesh stays selected");
        assert!(Arc::ptr_eq(&unchanged, &display));
        assert!(
            heightfield_preview(&mut graph, None, Some(Arc::clone(&display)))
                .is_some_and(|geometry| Arc::ptr_eq(&geometry, &display))
        );
    }

    #[test]
    fn per_frame_prep_bench() {
        use crate::viewport::MeshPrep;
        use std::time::{Duration, Instant};

        const FRAMES: usize = 30;

        fn bench_graph() -> Graph {
            let mut graph = Graph::new();
            let grid = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
            if let Some(node) = graph.node_mut(grid) {
                node.params.0[1] = Value::Int(200);
            }
            graph.touch(grid);
            graph.add_node(NodeKind::Light, [180.0, 0.0]);
            graph
        }

        // The old scene_geometry composition: deep-clone the evaluated display
        // mesh and return a fresh Arc every frame.
        fn compose_legacy(
            graph: &Graph,
            evaluated: Option<Arc<Geometry>>,
            frame: f32,
        ) -> Option<Arc<Geometry>> {
            let mut scene = evaluated.as_deref().cloned().unwrap_or_default();
            for id in graph.nodes() {
                if graph.display == Some(id) {
                    continue;
                }
                let Some(node) = graph.node(id) else {
                    continue;
                };
                if !node.kind.is_scene_object() {
                    continue;
                }
                if (node.kind == NodeKind::Camera || node.kind == NodeKind::ObjCam)
                    && graph.active_camera == Some(id)
                {
                    continue;
                }
                scene.append(&nodes::evaluate(node.kind, &[], &node.resolved(frame)));
            }
            (!scene.is_empty()).then(|| Arc::new(scene))
        }

        let per_frame = |total: Duration| total.as_secs_f64() * 1e6 / (FRAMES * 2) as f64;

        // BEFORE: evaluate twice per frame, clone the mesh, new Arc, new mesh
        // build and buffer upload every frame.
        let mut graph = bench_graph();
        let root = graph.display.expect("grid display");
        let (mut eval, mut compose, mut mesh_time) =
            (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let mut rebuilds = 0usize;
        for phase in 0..2 {
            for i in 0..FRAMES {
                let _yaw = if phase == 1 { i as f32 * 0.05 } else { 0.0 };
                let start = Instant::now();
                // App::pane_viewer evaluated once...
                let _pane_geometry = graph.evaluate_node(root);
                // ...and scene_geometry evaluated a second time.
                let second = graph.evaluate_node(root);
                eval += start.elapsed();
                let start = Instant::now();
                let scene = compose_legacy(&graph, second, 1.0);
                compose += start.elapsed();
                let start = Instant::now();
                let mut mesh = MeshPrep::default();
                if let Some(geometry) = &scene {
                    mesh.prepare(geometry);
                }
                rebuilds += mesh.builds as usize;
                mesh_time += start.elapsed();
            }
        }
        eprintln!(
            "before (idle and orbit, same path): evaluate {:.1} us (2 traversals/frame), \
             scene clone+compose {:.1} us, mesh build {:.1} us, total {:.1} us per frame; \
             buffer rebuilds {:.1} per frame (idle and orbit), geometry clones 1 per frame",
            per_frame(eval),
            per_frame(compose),
            per_frame(mesh_time),
            per_frame(eval + compose + mesh_time),
            rebuilds as f64 / (FRAMES * 2) as f64,
        );

        // AFTER: one memoized evaluate, cached scene compose (Arc reused), mesh
        // data and GPU buffers reused while the scene is unchanged.
        let mut graph = bench_graph();
        let mut cache = SceneGeometryCache::default();
        let mut mesh = MeshPrep::default();
        let (mut eval, mut compose, mut mesh_time) =
            (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let mut idle_rebuilds = 0usize;
        let mut orbit_rebuilds = 0usize;
        let mut first_arc: Option<Arc<Geometry>> = None;
        for phase in 0..2 {
            for i in 0..FRAMES {
                let _yaw = if phase == 1 { i as f32 * 0.05 } else { 0.0 };
                let start = Instant::now();
                let display = graph.evaluate();
                eval += start.elapsed();
                let start = Instant::now();
                let scene = cache.resolve(&graph, display, 1.0);
                compose += start.elapsed();
                let start = Instant::now();
                match &scene {
                    Some(geometry) => {
                        let geometry = Arc::clone(geometry);
                        if mesh.prepare(&geometry) {
                            if phase == 0 {
                                idle_rebuilds += 1;
                            } else {
                                orbit_rebuilds += 1;
                            }
                        }
                        match &first_arc {
                            Some(first) => assert!(
                                Arc::ptr_eq(first, &geometry),
                                "the composed scene Arc must stay the same while nothing changes"
                            ),
                            None => first_arc = Some(geometry),
                        }
                    }
                    None => panic!("the bench scene always has a display mesh"),
                }
                mesh_time += start.elapsed();
            }
        }
        eprintln!(
            "after: evaluate {:.1} us, scene resolve {:.1} us, mesh prepare {:.1} us, \
             total {:.1} us per frame; over {} idle + {} orbit frames: evaluations {}, \
             memo hits {}, scene builds {}, mesh builds {} (idle {} / orbit {}), \
             mesh hits {}, geometry clones 0 per frame",
            per_frame(eval),
            per_frame(compose),
            per_frame(mesh_time),
            per_frame(eval + compose + mesh_time),
            FRAMES,
            FRAMES,
            graph.evaluate_runs,
            graph.evaluate_hits,
            cache.builds,
            mesh.builds,
            idle_rebuilds,
            orbit_rebuilds,
            mesh.hits,
        );
        assert_eq!(
            graph.evaluate_runs, 1,
            "graph is evaluated once, not every frame"
        );
        assert_eq!(graph.evaluate_hits, (FRAMES * 2 - 1) as u64);
        assert_eq!(cache.builds, 1, "scene geometry is built once");
        assert_eq!(cache.hits, (FRAMES * 2 - 1) as u64);
        assert_eq!(mesh.builds, 1, "mesh buffers are rebuilt once");
        assert_eq!(mesh.hits, (FRAMES * 2 - 1) as u64);
        assert_eq!(idle_rebuilds, 1, "no rebuild on idle frames");
        assert_eq!(orbit_rebuilds, 0, "no rebuild on orbit frames");
    }

    #[test]
    fn handle_hits_measure_distance_to_the_axis_line() {
        assert_eq!(
            distance_to_segment(
                egui::Pos2::new(5.0, 0.0),
                egui::Pos2::new(0.0, 0.0),
                egui::Pos2::new(10.0, 0.0)
            ),
            0.0
        );
        assert!(
            (distance_to_segment(
                egui::Pos2::new(5.0, 3.0),
                egui::Pos2::new(0.0, 0.0),
                egui::Pos2::new(10.0, 0.0)
            ) - 3.0)
                .abs()
                < 1e-4
        );
        // Past the end, the nearest point is the endpoint.
        assert!(
            (distance_to_segment(
                egui::Pos2::new(20.0, 0.0),
                egui::Pos2::new(0.0, 0.0),
                egui::Pos2::new(10.0, 0.0)
            ) - 10.0)
                .abs()
                < 1e-4
        );
    }

    #[test]
    fn an_axis_constraint_maps_screen_drag_to_world_units() {
        let viewport = crate::viewport::Viewport::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(800.0, 600.0));
        let grid = crate::geometry::grid_mesh(glam::Vec2::splat(2.0), 2);
        for axis in 0..3 {
            let (index, direction, world_per_pixel) =
                axis_constraint(Some(&grid), &viewport, rect, axis).expect("a visible axis");
            assert_eq!(index, axis);
            assert!((direction.length() - 1.0).abs() < 1e-4);
            assert!(world_per_pixel > 0.0);
        }
        assert!(axis_constraint(None, &viewport, rect, 0).is_none());
    }

    fn vop_test_node(id: u32, kind: vop::VopKind, pos: [f32; 2]) -> vop::VopNode {
        vop::VopNode {
            id,
            kind: kind.name().to_string(),
            inputs: vec![None; kind.input_names().len()],
            values: kind.defaults(),
            text: kind.default_text(),
            pos,
            name: String::new(),
            subnet: None,
        }
    }

    fn vop_test_graph(nodes: Vec<(u32, vop::VopKind, [f32; 2])>) -> vop::Graph {
        vop::Graph {
            nodes: nodes
                .into_iter()
                .map(|(id, kind, pos)| vop_test_node(id, kind, pos))
                .collect(),
            outputs: Vec::new(),
        }
    }

    struct VopCanvasHarness {
        ctx: egui::Context,
        graph: vop::Graph,
        selected: u32,
        selected_many: Vec<u32>,
        link: Option<(u32, usize)>,
        histories: HashMap<String, VopHistory>,
        canvas: &'static str,
        time: f64,
    }

    impl VopCanvasHarness {
        fn new(graph: vop::Graph) -> Self {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            ctx.set_pixels_per_point(1.0);
            let canvas = "test";
            ctx.data_mut(|data| {
                data.insert_temp(vop_data_key(canvas, "fit"), false);
                data.insert_temp(vop_data_key(canvas, "pan"), [0.0, 0.0]);
                data.insert_temp(vop_data_key(canvas, "zoom"), 1.0);
            });
            let selected = graph.nodes.first().map(|node| node.id).unwrap_or(0);
            Self {
                ctx,
                graph,
                selected,
                selected_many: vec![selected],
                link: None,
                histories: HashMap::new(),
                canvas,
                time: 0.0,
            }
        }

        fn run(&mut self, events: Vec<egui::Event>) -> bool {
            self.time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 600.0),
                )),
                time: Some(self.time),
                focused: true,
                events,
                ..Default::default()
            };
            let mut changed = false;
            let Self {
                ctx,
                graph,
                selected,
                selected_many,
                link,
                histories,
                canvas,
                ..
            } = self;
            let cook_error = graph.nodes.is_empty();
            let mut output = ctx.run_ui(input, |ui| {
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 260.0),
                    )),
                    |ui| {
                        // Like the real pane's error line above the canvas.
                        if cook_error {
                            ui.label("cook error");
                        }
                        changed = vop_canvas(
                            ui,
                            graph,
                            selected,
                            selected_many,
                            link,
                            None,
                            None,
                            canvas,
                            false,
                            histories,
                        );
                    },
                );
            });
            output.textures_delta.clear();
            changed
        }

        fn settle(&mut self) {
            for _ in 0..3 {
                self.run(Vec::new());
            }
        }

        fn click(&mut self, pos: egui::Pos2, modifiers: egui::Modifiers) {
            let mut events = Vec::new();
            if modifiers != egui::Modifiers::NONE {
                events.push(egui::Event::ModifiersChanged(modifiers));
            }
            events.push(egui::Event::PointerMoved(pos));
            self.run(events);
            for pressed in [true, false] {
                self.run(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                }]);
            }
            self.run(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
            self.settle();
        }

        fn drag(&mut self, from: egui::Pos2, to: egui::Pos2, modifiers: egui::Modifiers) {
            let mut events = Vec::new();
            if modifiers != egui::Modifiers::NONE {
                events.push(egui::Event::ModifiersChanged(modifiers));
            }
            events.push(egui::Event::PointerMoved(from));
            events.push(egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers,
            });
            self.run(events);
            let mid = egui::pos2((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
            self.run(vec![egui::Event::PointerMoved(mid)]);
            self.run(vec![egui::Event::PointerMoved(to)]);
            self.run(vec![egui::Event::PointerButton {
                pos: to,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers,
            }]);
            self.run(vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)]);
            self.settle();
        }

        fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
            // Real input sends ModifiersChanged before the key press.
            if modifiers != egui::Modifiers::NONE {
                self.run(vec![egui::Event::ModifiersChanged(modifiers)]);
            }
            self.run(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]);
            self.run(vec![
                egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                },
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            ]);
            self.settle();
        }

        fn guides(&self) -> Option<VopGuides> {
            self.ctx
                .data(|data| data.get_temp::<VopGuides>(vop_data_key(self.canvas, "guides")))
        }

        fn zoom(&self) -> f32 {
            self.ctx
                .data(|data| data.get_temp::<f32>(vop_data_key(self.canvas, "zoom")))
                .unwrap_or(1.0)
        }

        fn pan(&self) -> [f32; 2] {
            self.ctx
                .data(|data| data.get_temp::<[f32; 2]>(vop_data_key(self.canvas, "pan")))
                .unwrap_or([0.0, 0.0])
        }

        fn fit(&self) -> bool {
            self.ctx
                .data(|data| data.get_temp::<bool>(vop_data_key(self.canvas, "fit")))
                .unwrap_or(false)
        }
    }

    #[test]
    fn vop_move_snaps_to_grid_and_keeps_group_spacing() {
        let graph = vop_test_graph(vec![
            (1, vop::VopKind::FloatParameter, [3.0, 4.0]),
            (2, vop::VopKind::FloatParameter, [53.0, 24.0]),
            (3, vop::VopKind::FloatParameter, [500.0, 500.0]),
        ]);
        let dragged = vec![(1, [3.0, 4.0]), (2, [53.0, 24.0])];
        let result = vop_snapped_positions(&graph, &dragged, 1, [21.0, 18.0], 6.0);
        assert_eq!(result.guides, VopGuides::default());
        assert_eq!(result.positions, vec![(1, [20.0, 20.0]), (2, [70.0, 40.0])]);
    }

    #[test]
    fn vop_move_magnets_to_alignment_guides() {
        let graph = vop_test_graph(vec![
            (1, vop::VopKind::FloatParameter, [0.0, 0.0]),
            (2, vop::VopKind::FloatParameter, [236.0, 300.0]),
        ]);
        let dragged = vec![(1, [0.0, 0.0])];
        let result = vop_snapped_positions(&graph, &dragged, 1, [240.0, 0.0], 6.0);
        assert_eq!(
            result.positions[0].1,
            [236.0, 0.0],
            "the snapped left edge is pulled to node 2's left edge"
        );
        assert_eq!(result.guides.x, Some(236.0));
        assert_eq!(result.guides.y, None);

        let graph = vop_test_graph(vec![
            (1, vop::VopKind::FloatParameter, [0.0, 0.0]),
            (2, vop::VopKind::FloatParameter, [300.0, 106.0]),
        ]);
        let result = vop_snapped_positions(&graph, &dragged, 1, [0.0, 110.0], 6.0);
        assert_eq!(result.positions[0].1, [0.0, 106.0]);
        assert_eq!(result.guides.y, Some(106.0));
        assert_eq!(result.guides.x, None);
    }

    #[test]
    fn vop_canvas_shortcuts_act_live_when_focused() {
        let graph = vop_test_graph(vec![
            (1, vop::VopKind::FloatParameter, [40.0, 40.0]),
            (2, vop::VopKind::FloatParameter, [300.0, 40.0]),
            (3, vop::VopKind::FloatParameter, [500.0, 180.0]),
        ]);
        let mut h = VopCanvasHarness::new(graph);
        h.settle();
        h.click(egui::pos2(700.0, 230.0), egui::Modifiers::NONE);
        assert!(
            h.ctx.memory(|memory| memory.focused().is_some()),
            "clicking the canvas gives it keyboard focus"
        );

        h.key(egui::Key::A, egui::Modifiers::CTRL);
        assert_eq!(h.selected_many, vec![1, 2, 3]);

        h.key(egui::Key::Delete, egui::Modifiers::NONE);
        assert!(h.graph.nodes.is_empty(), "Delete removes the selection");
        h.key(egui::Key::Z, egui::Modifiers::CTRL);
        assert_eq!(h.graph.nodes.len(), 3, "Ctrl+Z restores the deleted nodes");
        assert_eq!(h.selected_many, vec![1, 2, 3]);
        let redo_mods = egui::Modifiers {
            shift: true,
            ..egui::Modifiers::CTRL
        };
        h.key(egui::Key::Z, redo_mods);
        assert!(h.graph.nodes.is_empty(), "Ctrl+Shift+Z redoes Delete");
        h.key(egui::Key::Z, egui::Modifiers::CTRL);
        assert_eq!(h.graph.nodes.len(), 3);
        h.key(egui::Key::Y, egui::Modifiers::CTRL);
        assert!(h.graph.nodes.is_empty(), "Ctrl+Y redoes Delete");
        h.key(egui::Key::Z, egui::Modifiers::CTRL);
        assert_eq!(h.graph.nodes.len(), 3);

        // Click node 1, copy, paste and duplicate it.
        h.click(egui::pos2(115.0, 61.0), egui::Modifiers::NONE);
        assert_eq!(h.selected_many, vec![1]);
        h.key(egui::Key::C, egui::Modifiers::CTRL);
        h.key(egui::Key::V, egui::Modifiers::CTRL);
        assert_eq!(h.graph.nodes.len(), 4, "Ctrl+V pastes a copy");
        assert_eq!(h.selected_many, vec![4]);
        assert_eq!(h.graph.node(4).expect("pasted node").pos, [68.0, 68.0]);
        h.key(egui::Key::Z, egui::Modifiers::CTRL);
        assert_eq!(h.graph.nodes.len(), 3, "Ctrl+Z removes the pasted copy");
        assert_eq!(h.selected_many, vec![1]);
        h.key(egui::Key::D, egui::Modifiers::CTRL);
        assert_eq!(h.graph.nodes.len(), 4, "Ctrl+D duplicates the selection");
        h.key(egui::Key::Z, egui::Modifiers::CTRL);
        assert_eq!(h.graph.nodes.len(), 3);

        // F frames the selected node; Home fits every node again.
        h.click(egui::pos2(575.0, 201.0), egui::Modifiers::NONE);
        assert_eq!(h.selected_many, vec![3]);
        h.key(egui::Key::F, egui::Modifiers::NONE);
        let zoom = h.zoom();
        let pan = h.pan();
        assert!(!h.fit());
        let center = [
            pan[0] + (500.0 + VOP_NODE_W * 0.5) * zoom,
            pan[1] + (180.0 + vop_node_height(0) * 0.5) * zoom,
        ];
        assert!(
            (center[0] - 400.0).abs() < 2.0 && (center[1] - 130.0).abs() < 2.0,
            "F centres the selected node, got {center:?}"
        );
        h.key(egui::Key::Home, egui::Modifiers::NONE);
        assert!(h.fit());
        let zoom = h.zoom();
        let pan = h.pan();
        for info in &h.graph.nodes {
            let left = pan[0] + info.pos[0] * zoom;
            let top = pan[1] + info.pos[1] * zoom;
            let right = left + VOP_NODE_W * zoom;
            let bottom = top + vop_node_height(info.inputs.len()) * zoom;
            assert!(
                left >= 0.0 && top >= 0.0 && right <= 800.0 && bottom <= 260.0,
                "Home fits node {} on the canvas",
                info.id
            );
        }
        h.key(egui::Key::Escape, egui::Modifiers::NONE);
        assert!(
            h.ctx.memory(|memory| memory.focused().is_none()),
            "Escape releases the canvas keyboard focus"
        );
    }

    #[test]
    fn vop_command_shortcuts_read_modifiers_from_the_key_event() {
        let graph = vop_test_graph(vec![
            (1, vop::VopKind::FloatParameter, [40.0, 40.0]),
            (2, vop::VopKind::FloatParameter, [300.0, 40.0]),
        ]);
        let mut h = VopCanvasHarness::new(graph);
        h.settle();
        h.click(egui::pos2(700.0, 230.0), egui::Modifiers::NONE);

        // The web backend can deliver key-down, key-up and the modifier
        // release in one frame. The global modifiers are already clear when
        // the canvas runs, so the shortcut must use the key event's own.
        let press = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let release = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        };
        h.run(vec![
            press(egui::Key::A, egui::Modifiers::CTRL),
            release(egui::Key::A, egui::Modifiers::CTRL),
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        ]);
        assert_eq!(h.selected_many, vec![1, 2], "Ctrl+A selects all");
        h.key(egui::Key::Delete, egui::Modifiers::NONE);
        assert!(h.graph.nodes.is_empty());

        h.run(vec![
            press(egui::Key::Z, egui::Modifiers::CTRL),
            release(egui::Key::Z, egui::Modifiers::CTRL),
            egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        ]);
        assert_eq!(
            h.graph.nodes.len(),
            2,
            "Ctrl+Z in a batched key frame restores the nodes"
        );
        assert_eq!(h.selected_many, vec![1, 2]);
    }

    #[test]
    fn vop_canvas_drag_snaps_shows_guides_and_shift_marquee_adds() {
        let graph = vop_test_graph(vec![
            (1, vop::VopKind::FloatParameter, [100.0, 100.0]),
            (2, vop::VopKind::FloatParameter, [116.0, 40.0]),
            (3, vop::VopKind::FloatParameter, [500.0, 150.0]),
        ]);
        let mut h = VopCanvasHarness::new(graph);
        h.settle();
        h.click(egui::pos2(700.0, 230.0), egui::Modifiers::NONE);
        let from = egui::pos2(175.0, 121.0);
        // egui starts the drag when the pointer first crosses the drag
        // threshold; the move is measured from the press origin.
        let first = egui::pos2(175.0, 130.0);
        let to = egui::pos2(198.0, 138.0);
        h.run(vec![
            egui::Event::PointerMoved(from),
            egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        h.run(vec![egui::Event::PointerMoved(first)]);
        h.run(vec![egui::Event::PointerMoved(to)]);
        assert_eq!(
            h.graph.node(1).expect("node 1").pos,
            [116.0, 120.0],
            "the move snaps to the 10 grid and node 2's left edge"
        );
        assert_eq!(
            h.guides(),
            Some(VopGuides {
                x: Some(116.0),
                y: None
            })
        );
        h.run(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        h.settle();
        assert_eq!(h.graph.node(1).expect("node 1").pos, [116.0, 120.0]);
        assert_eq!(h.guides(), None, "guides clear when the drag ends");
        assert_eq!(h.selected_many, vec![1]);

        h.drag(
            egui::pos2(450.0, 100.0),
            egui::pos2(720.0, 240.0),
            egui::Modifiers::SHIFT,
        );
        assert_eq!(h.selected, 1, "the existing primary stays primary");
        assert_eq!(
            h.selected_many,
            vec![1, 3],
            "Shift+drag adds the box hits to the selection"
        );

        h.key(egui::Key::Z, egui::Modifiers::CTRL);
        assert_eq!(
            h.graph.node(1).expect("node 1").pos,
            [100.0, 100.0],
            "Ctrl+Z undoes the drag"
        );
        assert_eq!(h.selected_many, vec![1]);
    }
}
