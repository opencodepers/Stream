//! Python panels: a script registers a panel with `stream.panels.register` and
//! returns a small egui widget tree from its build function.
//!
//! The Python half (`panels_py.py`) owns the registry, per-panel widget state,
//! handles and callbacks. This half loads the scripts, turns the widget tree
//! into egui controls and writes widgets/context effects back to the scene.
//! A broken script stays isolated in its own error pane and never stops other
//! panels or the rest of the workspace.

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use eframe::egui;
use egui::{CornerRadius, Margin, RichText, Stroke};
use serde::{Deserialize, Serialize};

use crate::graph::{Graph, NodeId};
use crate::python::ParamValue;
use crate::theme;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PanelMeta {
    pub name: String,
    pub title: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub buildable: bool,
}

#[derive(Clone, Debug, Default)]
pub struct LoadReport {
    pub panels: Vec<PanelMeta>,
    pub error: Option<String>,
}

/// The scene values a panel build or callback can read.
pub struct PanelContext<'a> {
    pub graph: &'a Graph,
    pub selected: Option<NodeId>,
    pub scene_path: &'a str,
}

#[derive(Clone, Debug, Default)]
pub struct PanelOutcome {
    /// Parameter writes made by the panel context.
    pub params: Vec<(String, String, ParamValue)>,
    /// Last status-bar message written by the panel.
    pub status: Option<String>,
    /// Node paths the panel asked to select.
    pub selection: Vec<String>,
    /// An error shown in the pane this frame.
    pub error: Option<String>,
}

static PANELS: OnceLock<Mutex<Vec<PanelMeta>>> = OnceLock::new();

fn panels_cache() -> &'static Mutex<Vec<PanelMeta>> {
    PANELS.get_or_init(|| Mutex::new(Vec::new()))
}

fn set_panels_cache(metas: Vec<PanelMeta>) {
    if let Ok(mut guard) = panels_cache().lock() {
        *guard = metas;
    }
}

/// Every loaded Python panel, in load order.
pub fn loaded_panels() -> Vec<PanelMeta> {
    panels_cache()
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

/// The title of a loaded panel.  An unloaded layout entry falls back to its
/// stored type name so the tab still opens on an error pane.
pub fn title(name: &str) -> Option<String> {
    loaded_panels()
        .into_iter()
        .find(|meta| meta.name == name)
        .map(|meta| meta.title)
}

// ---- scene context -----------------------------------------------------------

fn param_to_json(value: &ParamValue) -> serde_json::Value {
    match value {
        ParamValue::Float(value) => serde_json::json!(value),
        ParamValue::Int(value) => serde_json::json!(value),
        ParamValue::Bool(value) => serde_json::json!(value),
        ParamValue::Text(value) => serde_json::json!(value),
        ParamValue::Vec3(value) => serde_json::json!(value),
    }
}

fn json_to_param(value: &serde_json::Value) -> Option<ParamValue> {
    if let Some(value) = value.as_bool() {
        return Some(ParamValue::Bool(value));
    }
    if let Some(value) = value.as_i64() {
        return Some(ParamValue::Int(value));
    }
    if let Some(value) = value.as_f64() {
        return Some(ParamValue::Float(value));
    }
    if let Some(value) = value.as_str() {
        return Some(ParamValue::Text(value.to_string()));
    }
    if let Some(values) = value.as_array()
        && (values.len() == 2 || values.len() == 3)
    {
        let mut numbers = Vec::new();
        for item in values {
            numbers.push(item.as_f64()? as f32);
        }
        if numbers.len() == 2 {
            numbers.insert(1, 0.0);
        }
        return Some(ParamValue::Vec3([numbers[0], numbers[1], numbers[2]]));
    }
    None
}

fn context_json(input: &PanelContext<'_>) -> String {
    let snapshot = input.graph.hom_context();
    let current_path = input.selected.and_then(|id| input.graph.hom_path_of(id));
    let selected_paths: Vec<String> = current_path.iter().cloned().collect();
    let nodes: Vec<serde_json::Value> = snapshot
        .nodes
        .iter()
        .map(|node| {
            let params: serde_json::Map<String, serde_json::Value> = node
                .params
                .iter()
                .map(|(name, value)| (name.clone(), param_to_json(value)))
                .collect();
            serde_json::json!({
                "path": node.path,
                "name": node.name,
                "kind": node.kind,
                "type": node.type_name,
                "type_name": node.type_name,
                "params": params,
                "display": node.display,
            })
        })
        .collect();
    serde_json::json!({
        "current_node": current_path,
        "selected_nodes": selected_paths,
        "scene_path": input.scene_path,
        "frame": snapshot.frame as f64,
        "nodes": nodes,
    })
    .to_string()
}

// ---- widget tree -------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize)]
struct WidgetSpec {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    value: serde_json::Value,
    #[serde(default)]
    min: Option<f64>,
    #[serde(default)]
    max: Option<f64>,
    #[serde(default)]
    step: Option<f64>,
    #[serde(default)]
    items: Vec<serde_json::Value>,
    #[serde(default)]
    children: Vec<WidgetSpec>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Effects {
    #[serde(default)]
    params: Vec<ParamEffect>,
    #[serde(default)]
    status: Vec<String>,
    #[serde(default)]
    select: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct ParamEffect {
    path: String,
    name: String,
    value: serde_json::Value,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Reply {
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    widgets: Vec<WidgetSpec>,
    #[serde(default)]
    effects: Effects,
}

fn collect_effects(outcome: &mut PanelOutcome, effects: Effects) {
    for effect in effects.params {
        if let Some(value) = json_to_param(&effect.value) {
            outcome.params.push((effect.path, effect.name, value));
        }
    }
    if let Some(message) = effects.status.last() {
        outcome.status = Some(message.clone());
    }
    if !effects.select.is_empty() {
        outcome.selection = effects.select;
    }
}

type PanelEvent = (String, serde_json::Value);

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.add_sized(
        [104.0, 22.0],
        egui::Label::new(
            RichText::new(text)
                .font(theme::body_small())
                .color(theme::text_muted()),
        ),
    );
}

fn number_bounds(
    minimum: Option<f64>,
    maximum: Option<f64>,
) -> Option<std::ops::RangeInclusive<f64>> {
    match (minimum, maximum) {
        (Some(min), Some(max)) => Some(min..=max),
        (Some(min), None) => Some(min..=f64::MAX),
        (None, Some(max)) => Some(f64::MIN..=max),
        (None, None) => None,
    }
}

fn int_bounds(minimum: Option<f64>, maximum: Option<f64>) -> Option<std::ops::RangeInclusive<i64>> {
    match (minimum, maximum) {
        (Some(min), Some(max)) => Some(min.round() as i64..=max.round() as i64),
        (Some(min), None) => Some(min.round() as i64..=i64::MAX),
        (None, Some(max)) => Some(i64::MIN..=max.round() as i64),
        (None, None) => None,
    }
}

fn draw_tree_items(
    ui: &mut egui::Ui,
    panel: &str,
    key: &str,
    items: &[serde_json::Value],
    selected: Option<&str>,
    depth: usize,
    events: &mut Vec<PanelEvent>,
) {
    for item in items {
        let label = item
            .get("label")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let value = item
            .get("value")
            .and_then(|value| value.as_str())
            .map(str::to_string);
        let children = item
            .get("children")
            .and_then(|value| value.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let is_selected = value
            .as_deref()
            .is_some_and(|value| Some(value) == selected);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(depth as f32 * 14.0);
            if children.is_empty() {
                ui.add_space(12.0);
            } else {
                ui.label(
                    RichText::new("v")
                        .font(theme::label_small())
                        .color(theme::text_muted()),
                );
            }
            let color = if is_selected {
                theme::accent_text()
            } else {
                theme::text_primary()
            };
            let font = if is_selected {
                theme::medium(11.5)
            } else {
                theme::body_small()
            };
            let response =
                ui.selectable_label(is_selected, RichText::new(label).font(font).color(color));
            if response.clicked()
                && let Some(value) = &value
            {
                events.push((key.to_string(), serde_json::json!(value.clone())));
            }
        });
        if !children.is_empty() {
            draw_tree_items(ui, panel, key, children, selected, depth + 1, events);
        }
    }
    let _ = panel;
}

fn draw_widgets(
    ui: &mut egui::Ui,
    panel: &str,
    widgets: &[WidgetSpec],
    events: &mut Vec<PanelEvent>,
) {
    for spec in widgets {
        match spec.kind.as_str() {
            "row" => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    draw_widgets(ui, panel, &spec.children, events);
                });
            }
            "column" => {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    draw_widgets(ui, panel, &spec.children, events);
                });
            }
            "label" => {
                ui.add(
                    egui::Label::new(
                        RichText::new(&spec.text)
                            .font(theme::body_small())
                            .color(theme::text_primary()),
                    )
                    .wrap(),
                );
            }
            "separator" => {
                ui.add_space(1.0);
                ui.separator();
            }
            "log" => {
                egui::Frame::new()
                    .fill(theme::bg_raised())
                    .corner_radius(CornerRadius::same(3))
                    .inner_margin(Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                RichText::new(&spec.text)
                                    .font(theme::mono(theme::FONT_MONO))
                                    .color(theme::text_primary()),
                            )
                            .wrap(),
                        );
                    });
            }
            "button" => {
                let count = spec.value.as_i64().unwrap_or(0);
                if theme::button(ui, &spec.text, theme::ButtonKind::Outlined).clicked() {
                    events.push((spec.key.clone(), serde_json::json!(count + 1)));
                }
            }
            "slider" => {
                let minimum = spec.min.unwrap_or(0.0);
                let maximum = spec.max.unwrap_or(1.0);
                let mut value = spec
                    .value
                    .as_f64()
                    .unwrap_or(minimum)
                    .clamp(minimum, maximum);
                ui.label(
                    RichText::new(&spec.label)
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
                let mut slider = egui::Slider::new(&mut value, minimum..=maximum)
                    .show_value(true)
                    .max_decimals(3);
                if let Some(step) = spec.step {
                    slider = slider.step_by(step.max(0.0001));
                }
                if ui.add(slider).changed() {
                    events.push((spec.key.clone(), serde_json::json!(value)));
                }
            }
            "float_field" => {
                let mut value = spec.value.as_f64().unwrap_or(0.0);
                let mut drag = egui::DragValue::new(&mut value)
                    .speed(spec.step.unwrap_or(0.01).max(0.0001))
                    .max_decimals(3);
                if let Some(bounds) = number_bounds(spec.min, spec.max) {
                    drag = drag.range(bounds);
                }
                let mut changed = false;
                ui.horizontal(|ui| {
                    field_label(ui, &spec.label);
                    changed = ui.add(drag).changed();
                });
                if changed {
                    events.push((spec.key.clone(), serde_json::json!(value)));
                }
            }
            "int_field" => {
                let mut value = spec.value.as_i64().unwrap_or(0);
                let mut drag = egui::DragValue::new(&mut value).speed(1.0);
                if let Some(bounds) = int_bounds(spec.min, spec.max) {
                    drag = drag.range(bounds);
                }
                let mut changed = false;
                ui.horizontal(|ui| {
                    field_label(ui, &spec.label);
                    changed = ui.add(drag).changed();
                });
                if changed {
                    events.push((spec.key.clone(), serde_json::json!(value)));
                }
            }
            "text_field" => {
                let mut value = spec.value.as_str().unwrap_or("").to_string();
                let mut changed = false;
                ui.horizontal(|ui| {
                    field_label(ui, &spec.label);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut value)
                            .desired_width(150.0)
                            .font(theme::body_small()),
                    );
                    changed = response.changed();
                });
                if changed {
                    events.push((spec.key.clone(), serde_json::json!(value)));
                }
            }
            "toggle" => {
                let mut value = spec.value.as_bool().unwrap_or(false);
                let response = ui.checkbox(
                    &mut value,
                    RichText::new(&spec.label)
                        .font(theme::body_small())
                        .color(theme::text_primary()),
                );
                if response.changed() {
                    events.push((spec.key.clone(), serde_json::json!(value)));
                }
            }
            "dropdown" => {
                let options: Vec<String> = spec
                    .items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_string))
                    .collect();
                let current = spec.value.as_str().unwrap_or("").to_string();
                let mut chosen = current.clone();
                let mut changed = false;
                ui.horizontal(|ui| {
                    field_label(ui, &spec.label);
                    egui::ComboBox::from_id_salt((
                        "python-panel-dropdown",
                        panel,
                        spec.key.as_str(),
                    ))
                    .selected_text(chosen.clone())
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for option in &options {
                            if ui.selectable_label(chosen == *option, option).clicked() {
                                chosen = option.clone();
                                changed = true;
                                ui.close();
                            }
                        }
                    });
                });
                if changed {
                    events.push((spec.key.clone(), serde_json::json!(chosen)));
                }
            }
            "tree" => {
                if !spec.label.is_empty() {
                    ui.label(
                        RichText::new(&spec.label)
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                }
                let selected = spec.value.as_str();
                draw_tree_items(ui, panel, &spec.key, &spec.items, selected, 0, events);
            }
            other => {
                ui.label(
                    RichText::new(format!("Unsupported panel widget: {other}"))
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                );
            }
        }
    }
}

/// Draw the traceback pane for a failed panel.  Returns true when Retry was
/// clicked.  This function has no Python dependency and never panics.
pub fn error_panel(ui: &mut egui::Ui, name: &str, traceback: &str, can_retry: bool) -> bool {
    let mut retry = false;
    ui.painter()
        .rect_filled(ui.max_rect(), CornerRadius::same(0), theme::bg_surface());
    egui::ScrollArea::vertical()
        .id_salt(("python-panel-error-scroll", name))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Python panel error")
                                .font(theme::medium(12.5))
                                .color(theme::warning()),
                        );
                        ui.label(
                            RichText::new(name)
                                .font(theme::mono(theme::FONT_MONO))
                                .color(theme::text_muted()),
                        );
                    });
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new(
                            "The script failed. Other panels keep working; fix the script and reload or retry.",
                        )
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                    );
                    if can_retry && theme::button(ui, "Retry", theme::ButtonKind::Outlined).clicked()
                    {
                        retry = true;
                    }
                    ui.add_space(6.0);
                    egui::Frame::new()
                        .fill(theme::bg_raised())
                        .stroke(Stroke::new(1.0, theme::border_subtle()))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(traceback)
                                        .font(theme::mono(theme::FONT_MONO))
                                        .color(theme::text_primary()),
                                )
                                .wrap(),
                            );
                        });
                });
        });
    retry
}

// ---- loading and Python bridge (desktop) -------------------------------------

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use super::*;
    use egui::Layout;
    use pyo3::prelude::*;
    use pyo3::types::{PyList, PyModule};
    use std::collections::HashSet;
    use std::ffi::CString;
    use std::path::Path;
    use std::sync::OnceLock;

    const PANELS_PY: &str = include_str!("panels_py.py");

    #[derive(Deserialize, Default)]
    struct SourceReply {
        #[serde(default)]
        error: String,
        #[serde(default)]
        entries: Vec<PanelMeta>,
    }

    static LOADED_FILES: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

    fn loaded_files() -> &'static Mutex<HashSet<PathBuf>> {
        LOADED_FILES.get_or_init(|| Mutex::new(HashSet::new()))
    }

    /// Install the `stream` package and `stream.panels` module in CPython.
    pub fn init_python(py: Python<'_>) -> PyResult<()> {
        let code = CString::new(PANELS_PY).map_err(|error| {
            pyo3::exceptions::PyValueError::new_err(format!("panels_py.py has a NUL byte: {error}"))
        })?;
        let file = CString::new("stream/panels.py").expect("static file name");
        let name = CString::new("stream.panels").expect("static module name");
        let package = PyModule::new(py, "stream")?;
        package.setattr("__path__", PyList::empty(py))?;
        let module = PyModule::from_code(py, &code, &file, &name)?;
        package.setattr("panels", &module)?;
        let sys = py.import("sys")?;
        let modules = sys.getattr("modules")?;
        modules.set_item("stream", &package)?;
        modules.set_item("stream.panels", &module)?;
        Ok(())
    }

    fn panels_module<'py>(py: Python<'py>) -> Result<Bound<'py, PyModule>, String> {
        py.import("stream.panels")
            .map_err(|error| format!("Python panels module is not available: {error}"))
    }

    fn read_panel_list(py: Python<'_>) -> Result<Vec<PanelMeta>, String> {
        let module = panels_module(py)?;
        let text: String = module
            .call_method0("_panel_list")
            .map_err(|error: pyo3::PyErr| error.to_string())?
            .extract::<String>()
            .map_err(|error: pyo3::PyErr| error.to_string())?;
        serde_json::from_str(&text).map_err(|error| format!("invalid panel list: {error}"))
    }

    pub fn refresh_cache() -> Result<Vec<PanelMeta>, String> {
        if !crate::python::available() {
            return Err(crate::python::status_text());
        }
        let metas = crate::python::with_python(read_panel_list)?;
        set_panels_cache(metas.clone());
        Ok(metas)
    }

    pub(super) fn load_file_inner(
        path: &Path,
        placeholder: bool,
        refresh: bool,
    ) -> Result<LoadReport, String> {
        let source = std::fs::read_to_string(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let filename = path.display().to_string();
        let source_path = std::fs::canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .display()
            .to_string();
        let (reply_text, list) =
            crate::python::with_python(|py| -> Result<(String, Option<Vec<PanelMeta>>), String> {
                let module = panels_module(py)?;
                let reply: String = module
                    .call_method1(
                        "_load_source",
                        (
                            source.as_str(),
                            filename.as_str(),
                            source_path.as_str(),
                            placeholder,
                        ),
                    )
                    .map_err(|error: pyo3::PyErr| error.to_string())?
                    .extract::<String>()
                    .map_err(|error: pyo3::PyErr| error.to_string())?;
                let list = if refresh {
                    Some(read_panel_list(py)?)
                } else {
                    None
                };
                Ok((reply, list))
            })?;
        if let Some(list) = list {
            set_panels_cache(list);
        }
        let reply: SourceReply = serde_json::from_str(&reply_text)
            .map_err(|error| format!("invalid panel load reply: {error}"))?;
        Ok(LoadReport {
            panels: reply.entries,
            error: if reply.error.trim().is_empty() {
                None
            } else {
                Some(reply.error)
            },
        })
    }

    /// Load one panel file for `stream panels check`.  The load result is
    /// reported without touching the running app or the loaded-panel list.
    pub fn check_panel_file(path: &Path) -> Result<LoadReport, String> {
        if !crate::python::available() {
            return Err(crate::python::status_text());
        }
        load_file_inner(path, false, false)
    }

    /// Load one panel file and add its panels to the app registry.
    #[cfg(test)]
    pub fn load_panel_file(path: &Path) -> Result<LoadReport, String> {
        if !crate::python::available() {
            return Err(crate::python::status_text());
        }
        load_file_inner(path, true, true)
    }

    fn home_dir() -> Option<PathBuf> {
        if let Some(home) = std::env::var_os("HOME")
            && !home.is_empty()
        {
            return Some(PathBuf::from(home));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE")
            && !profile.is_empty()
        {
            return Some(PathBuf::from(profile));
        }
        let drive = std::env::var_os("HOMEDRIVE")?;
        let path = std::env::var_os("HOMEPATH")?;
        Some(PathBuf::from(drive).join(path))
    }

    /// Read every `--python-panel-dir <dir>` from the command line.
    pub fn dirs_from_args(args: &[String]) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        let mut index = 0;
        while index < args.len() {
            let arg = &args[index];
            if arg == "--python-panel-dir" {
                if let Some(path) = args.get(index + 1) {
                    dirs.push(PathBuf::from(path));
                    index += 2;
                    continue;
                }
            } else if let Some(path) = arg.strip_prefix("--python-panel-dir=") {
                dirs.push(PathBuf::from(path));
                index += 1;
                continue;
            }
            index += 1;
        }
        dirs
    }

    fn default_panel_dirs() -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        if let Ok(exe) = std::env::current_exe()
            && let Some(folder) = exe.parent()
        {
            dirs.push(folder.join("panels"));
            dirs.push(folder.join("python_panels"));
            dirs.push(folder.join(".stream").join("panels"));
        }
        if let Ok(cwd) = std::env::current_dir() {
            dirs.push(cwd.join("panels"));
            dirs.push(cwd.join("python_panels"));
        }
        if let Some(home) = home_dir() {
            dirs.push(home.join(".stream").join("panels"));
        }
        dirs
    }

    fn panel_files(extra: &[PathBuf]) -> Vec<PathBuf> {
        let mut dirs = default_panel_dirs();
        dirs.extend(extra.iter().cloned());
        let mut seen_dirs = HashSet::new();
        let mut files = Vec::new();
        for dir in dirs {
            let key = std::fs::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
            if !seen_dirs.insert(key) {
                continue;
            }
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            let mut paths: Vec<PathBuf> = entries
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.is_file())
                .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("py"))
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| !name.starts_with('_') && !name.starts_with('.'))
                })
                .collect();
            paths.sort();
            for path in paths {
                let canonical = std::fs::canonicalize(&path).unwrap_or(path);
                files.push(canonical);
            }
        }
        files
    }

    /// Scan the built-in panel folder, the user scripts folder and every
    /// `--python-panel-dir` path.  Each `.py` file runs once, in name order.
    pub fn load_panel_dirs(extra: &[PathBuf]) -> Result<Vec<PanelMeta>, String> {
        if !crate::python::available() {
            return Err(crate::python::status_text());
        }
        let files = panel_files(extra);
        let mut changed = false;
        for file in files {
            {
                let mut loaded = loaded_files()
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                if !loaded.insert(file.clone()) {
                    continue;
                }
            }
            match load_file_inner(&file, true, false) {
                Ok(report) => {
                    changed = true;
                    if let Some(error) = report.error {
                        let summary = error
                            .lines()
                            .rev()
                            .find(|line| !line.trim().is_empty())
                            .unwrap_or("panel script failed")
                            .trim();
                        eprintln!("warning: Python panel {}: {summary}", file.display());
                    }
                }
                Err(error) => {
                    eprintln!("warning: Python panel {}: {error}", file.display());
                }
            }
        }
        if changed {
            refresh_cache()?;
        }
        Ok(loaded_panels())
    }

    pub(super) fn call_build(panel: &str, ctx: &str) -> Result<String, String> {
        if !crate::python::available() {
            return Err(crate::python::status_text());
        }
        crate::python::with_python(|py| {
            let module = panels_module(py)?;
            let result: String = module
                .call_method1("_build", (panel, ctx))
                .map_err(|error: pyo3::PyErr| error.to_string())?
                .extract::<String>()
                .map_err(|error: pyo3::PyErr| error.to_string())?;
            Ok(result)
        })
    }

    pub(super) fn call_event(
        panel: &str,
        key: &str,
        value: &str,
        ctx: &str,
    ) -> Result<String, String> {
        if !crate::python::available() {
            return Err(crate::python::status_text());
        }
        crate::python::with_python(|py| {
            let module = panels_module(py)?;
            let result: String = module
                .call_method1("_event", (panel, key, value, ctx))
                .map_err(|error: pyo3::PyErr| error.to_string())?
                .extract::<String>()
                .map_err(|error: pyo3::PyErr| error.to_string())?;
            Ok(result)
        })
    }

    pub fn retry_panel(panel: &str) -> bool {
        if !crate::python::available() {
            return false;
        }
        let ok = crate::python::with_python(|py| -> Result<bool, String> {
            let module = panels_module(py)?;
            let reply: String = module
                .call_method1("_retry", (panel,))
                .map_err(|error: pyo3::PyErr| error.to_string())?
                .extract::<String>()
                .map_err(|error: pyo3::PyErr| error.to_string())?;
            let value: serde_json::Value =
                serde_json::from_str(&reply).map_err(|error| error.to_string())?;
            Ok(value
                .get("ok")
                .and_then(|item| item.as_bool())
                .unwrap_or(false))
        })
        .unwrap_or(false);
        let _ = refresh_cache();
        ok
    }

    pub fn show(ui: &mut egui::Ui, panel: &str, input: &PanelContext<'_>) -> PanelOutcome {
        let mut outcome = PanelOutcome::default();
        let ctx = context_json(input);
        let meta = loaded_panels()
            .into_iter()
            .find(|meta| meta.name == panel)
            .unwrap_or(PanelMeta {
                name: panel.to_string(),
                title: panel.to_string(),
                ..PanelMeta::default()
            });
        let text = match call_build(panel, &ctx) {
            Ok(text) => text,
            Err(error) => {
                outcome.error = Some(error.clone());
                if error_panel(
                    ui,
                    &meta.title,
                    &format!("{error}\n\nNo panel widgets were built."),
                    false,
                ) {
                    let _ = retry_panel(panel);
                    ui.ctx().request_repaint();
                }
                return outcome;
            }
        };
        let reply: Reply = match serde_json::from_str(&text) {
            Ok(reply) => reply,
            Err(error) => {
                let message = format!("invalid widget tree from Python panel {panel:?}: {error}");
                outcome.error = Some(message.clone());
                let _ = error_panel(ui, &meta.title, &message, false);
                return outcome;
            }
        };
        if !reply.ok {
            let traceback = reply
                .error
                .unwrap_or_else(|| "the panel script failed without a traceback".to_string());
            outcome.error = Some(traceback.clone());
            let can_retry = meta.buildable;
            if error_panel(ui, &meta.title, &traceback, can_retry) {
                let _ = retry_panel(panel);
                ui.ctx().request_repaint();
            }
            return outcome;
        }
        collect_effects(&mut outcome, reply.effects.clone());
        let mut events = Vec::new();
        ui.painter()
            .rect_filled(ui.max_rect(), CornerRadius::same(0), theme::bg_surface());
        egui::ScrollArea::vertical()
            .id_salt(("python-panel-scroll", panel))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            theme::overline(ui, "Python Panel");
                            ui.with_layout(Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(&meta.title)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                            });
                        });
                        ui.add_space(4.0);
                        draw_widgets(ui, panel, &reply.widgets, &mut events);
                    });
            });
        for (key, value) in events {
            let value_text = value.to_string();
            match call_event(panel, &key, &value_text, &ctx) {
                Ok(event_text) => match serde_json::from_str::<Reply>(&event_text) {
                    Ok(event_reply) => {
                        if event_reply.ok {
                            collect_effects(&mut outcome, event_reply.effects);
                        } else {
                            outcome.error = event_reply.error;
                        }
                    }
                    Err(error) => {
                        outcome.error = Some(format!("invalid panel event reply: {error}"));
                    }
                },
                Err(error) => outcome.error = Some(error),
            }
            ui.ctx().request_repaint();
        }
        outcome
    }
}

// ---- public wrappers ---------------------------------------------------------

/// Install the Python panel module.  Called once after the `hou` module loads.
#[cfg(not(target_arch = "wasm32"))]
pub fn init_python(py: pyo3::Python<'_>) -> pyo3::PyResult<()> {
    native::init_python(py)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn dirs_from_args(args: &[String]) -> Vec<PathBuf> {
    native::dirs_from_args(args)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_panel_dirs(extra: &[PathBuf]) -> Result<Vec<PanelMeta>, String> {
    native::load_panel_dirs(extra)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
pub fn load_panel_file(path: &std::path::Path) -> Result<LoadReport, String> {
    native::load_panel_file(path)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn check_panel_file(path: &std::path::Path) -> Result<LoadReport, String> {
    native::check_panel_file(path)
}

/// Build and draw one panel.  Python failures become an error pane; a good
/// panel keeps working even when another panel is broken.
pub fn show(ui: &mut egui::Ui, panel: &str, input: &PanelContext<'_>) -> PanelOutcome {
    #[cfg(not(target_arch = "wasm32"))]
    {
        native::show(ui, panel, input)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = input;
        let traceback = "Python panels need the desktop build with embedded CPython.".to_string();
        let outcome = PanelOutcome {
            error: Some(traceback.clone()),
            ..PanelOutcome::default()
        };
        let _ = error_panel(ui, panel, &traceback, false);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_suffix() -> String {
        format!(
            "{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.subsec_nanos())
        )
    }

    fn test_source(name: &str, source: &str) -> String {
        let folder =
            std::env::temp_dir().join(format!("stream-panel-test-{name}-{}", unique_suffix()));
        std::fs::create_dir_all(&folder).expect("create temp panel folder");
        let path = folder.join(format!("{name}.py"));
        std::fs::write(&path, source).expect("write panel script");
        path.display().to_string()
    }

    fn load_test_file(name: &str, source: &str) -> LoadReport {
        crate::python::init();
        if !crate::python::available() {
            panic!("Python must be available: {}", crate::python::status_text());
        }
        let path = test_source(name, source);
        native::load_file_inner(std::path::Path::new(&path), true, true).expect("load panel file")
    }

    #[test]
    fn loads_and_registers_a_panel_and_rejects_a_bad_script() {
        let unique = unique_suffix();
        let good = r#"
from stream import panels as p

def build(ctx):
    p.label('Hello ' + (ctx.current_node.path if ctx.current_node else 'nobody'))

p.register('test_loaded___UNIQUE__', 'Test Loaded', build)
"#
        .replace("__UNIQUE__", &unique);
        let report = load_test_file("test_loaded", &good);
        assert!(
            report.error.is_none(),
            "good script error: {:?}",
            report.error
        );
        assert_eq!(report.panels.len(), 1);
        assert_eq!(report.panels[0].title, "Test Loaded");
        let name = report.panels[0].name.clone();
        assert!(loaded_panels().iter().any(|panel| panel.name == name));

        let bad = "from stream import panels as p\np.register('bad name', 'Bad', None)\n";
        let bad_report = load_test_file("test_rejected", bad);
        assert!(
            bad_report.error.is_some(),
            "bad script must report an error"
        );
        let traceback = bad_report.error.as_deref().unwrap_or("");
        assert!(
            traceback.contains("Traceback") && traceback.contains("ValueError"),
            "traceback was: {traceback}"
        );
        assert!(
            bad_report.panels.iter().any(|panel| panel.error.is_some()),
            "a bad script must produce an error panel entry"
        );
    }

    #[test]
    fn widget_values_round_trip_through_panel_state() {
        let unique = unique_suffix();
        let source = r#"
from stream import panels as p

def build(ctx):
    s = p.slider('Amount', 0.0, 10.0, 2.5)
    f = p.float_field('Scale', 1.0)
    i = p.int_field('Count', 4)
    t = p.text_field('Name', 'grid')
    d = p.dropdown('Mode', ['A', 'B', 'C'], 'A')
    b = p.toggle('Enabled', False)
    p.log('values=%s|%s|%s|%s|%s|%s' % (s.value, f.value, i.value, t.value, d.value, b.value))

p.register('test_widgets___UNIQUE__', 'Test Widgets', build)
"#
        .replace("__UNIQUE__", &unique);
        let report = load_test_file("test_widgets", &source);
        assert!(report.error.is_none(), "{:?}", report.error);
        let name = format!("test_widgets_{unique}");
        let ctx =
            r#"{"current_node":null,"selected_nodes":[],"scene_path":"","frame":1.0,"nodes":[]}"#;
        let first = native::call_build(&name, ctx).expect("build panel");
        let first_reply: Reply = serde_json::from_str(&first).expect("build reply");
        assert!(first_reply.ok, "{:?}", first_reply.error);
        assert!(first.contains("values=2.5|1.0|4|grid|A|False"), "{first}");

        let key = |kind: &str| {
            first_reply
                .widgets
                .iter()
                .find(|widget| widget.kind == kind)
                .map(|widget| widget.key.clone())
                .expect("widget of kind")
        };
        for (kind, value) in [
            ("slider", serde_json::json!(7.25)),
            ("float_field", serde_json::json!(3.5)),
            ("int_field", serde_json::json!(12)),
            ("text_field", serde_json::json!("box")),
            ("dropdown", serde_json::json!("C")),
            ("toggle", serde_json::json!(true)),
        ] {
            let event = native::call_event(&name, &key(kind), &value.to_string(), ctx)
                .expect("panel event");
            let reply: Reply = serde_json::from_str(&event).expect("event reply");
            assert!(reply.ok, "{:?}", reply.error);
        }
        let second = native::call_build(&name, ctx).expect("rebuild panel");
        let second_reply: Reply = serde_json::from_str(&second).expect("second reply");
        assert!(second_reply.ok, "{:?}", second_reply.error);
        assert!(
            second.contains("values=7.25|3.5|12|box|C|True"),
            "values must persist across rebuilds: {second}"
        );
        let widget_value = |kind: &str| {
            second_reply
                .widgets
                .iter()
                .find(|widget| widget.kind == kind)
                .map(|widget| widget.value.clone())
                .expect("widget of kind")
        };
        assert_eq!(widget_value("slider"), serde_json::json!(7.25));
        assert_eq!(widget_value("int_field"), serde_json::json!(12));
        assert_eq!(widget_value("text_field"), serde_json::json!("box"));
    }

    #[test]
    fn panel_context_sets_a_node_parameter_and_posts_status() {
        let unique = unique_suffix();
        let source = r#"
from stream import panels as p

def apply(ctx):
    assert ctx.current_node is not None
    ctx.set_parameter(ctx.current_node, 'Rows', 16)
    ctx.set_status('Rows set to 16')

def build(ctx):
    p.label('Selected: %s' % (ctx.current_node.path if ctx.current_node else 'none'))
    p.button('Set rows', apply)

p.register('test_param___UNIQUE__', 'Test Param', build)
"#
        .replace("__UNIQUE__", &unique);
        let report = load_test_file("test_param", &source);
        assert!(report.error.is_none(), "{:?}", report.error);
        let name = format!("test_param_{unique}");
        let mut graph = Graph::new();
        let grid = graph.add_node(crate::nodes::NodeKind::Grid, [0.0, 0.0]);
        graph.set_display(Some(grid));
        let input = PanelContext {
            graph: &graph,
            selected: Some(grid),
            scene_path: "example.stream.json",
        };
        let ctx = context_json(&input);
        assert!(ctx.contains("/obj/Grid"), "{ctx}");
        let built = native::call_build(&name, &ctx).expect("build");
        let reply: Reply = serde_json::from_str(&built).expect("reply");
        assert!(reply.ok, "{:?}", reply.error);
        let button = reply
            .widgets
            .iter()
            .find(|widget| widget.kind == "button")
            .expect("button widget");
        let event = native::call_event(&name, &button.key, "1", &ctx).expect("event");
        let event_reply: Reply = serde_json::from_str(&event).expect("event reply");
        assert!(event_reply.ok, "{:?}", event_reply.error);
        let mut outcome = PanelOutcome::default();
        collect_effects(&mut outcome, event_reply.effects);
        assert_eq!(outcome.status.as_deref(), Some("Rows set to 16"));
        assert_eq!(outcome.params.len(), 1);
        let (path, param, value) = &outcome.params[0];
        assert_eq!(path, "/obj/Grid");
        assert_eq!(param, "Rows");
        assert!(
            graph.panel_set_parameter(path, param, value),
            "parameter write must apply to the graph"
        );
        let mut changed = graph;
        let node = changed.node(grid).expect("grid node");
        let rows_index = crate::nodes::def(crate::nodes::NodeKind::Grid)
            .params
            .iter()
            .position(|parameter| parameter.label == "Rows")
            .expect("Rows parameter");
        assert_eq!(node.params.iv(rows_index), 16);
        // Setting the same value again is a no-op, so a build-time effect
        // cannot flood the undo stack.
        assert!(!changed.panel_set_parameter(path, param, value));
    }

    #[test]
    fn failing_build_shows_an_error_and_other_panels_keep_working() {
        crate::python::init();
        if !crate::python::available() {
            panic!("Python must be available: {}", crate::python::status_text());
        }
        let unique = unique_suffix();
        let bad = r#"
from stream import panels as p

def build(ctx):
    raise RuntimeError('deliberate panel failure')

p.register('test_fail___UNIQUE__', 'Test Fail', build)
"#
        .replace("__UNIQUE__", &unique);
        let good = r#"
from stream import panels as p

def build(ctx):
    p.label('Still alive')

p.register('test_alive___UNIQUE__', 'Test Alive', build)
"#
        .replace("__UNIQUE__", &unique);
        assert!(load_test_file("test_fail", &bad).error.is_none());
        assert!(load_test_file("test_alive", &good).error.is_none());
        let bad_name = format!("test_fail_{unique}");
        let good_name = format!("test_alive_{unique}");
        let ctx =
            r#"{"current_node":null,"selected_nodes":[],"scene_path":"","frame":1.0,"nodes":[]}"#;
        let reply = native::call_build(&bad_name, ctx).expect("failed build returns error reply");
        let parsed: Reply = serde_json::from_str(&reply).expect("error reply");
        assert!(!parsed.ok);
        let error = parsed.error.unwrap_or_default();
        assert!(error.contains("RuntimeError"), "{error}");
        assert!(error.contains("deliberate panel failure"), "{error}");
        assert!(error.contains("Traceback"), "{error}");
        // A second build returns the cached traceback instead of running the
        // failing builder again.
        let again = native::call_build(&bad_name, ctx).expect("cached error reply");
        assert!(!serde_json::from_str::<Reply>(&again).expect("reply").ok);
        // The other panel is untouched.
        let good_reply = native::call_build(&good_name, ctx).expect("good panel build");
        let parsed_good: Reply = serde_json::from_str(&good_reply).expect("good reply");
        assert!(parsed_good.ok, "{:?}", parsed_good.error);
        assert_eq!(parsed_good.widgets.len(), 1);
        assert_eq!(parsed_good.widgets[0].text, "Still alive");
    }
}
