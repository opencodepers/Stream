//! Component workbench: a live specimen of every Stream primitive and state.
//!
//! Open it from the pane menu or the `workbench` docs shot. It shows the
//! three-tier tokens in use: the twelve typography roles, colour swatches,
//! buttons, badges and pills, the form and selection controls, the colour
//! field and gradient editor, the property grid, the table, the overlay hosts
//! (drawer, flyout, dialog, confirm, toasts) and the empty, loading and status
//! states. The header switches theme and density; `--density comfortable`
//! starts the shot on the comfortable step.
//!
//! Spacing reads the Tier 3 `toolbar` token: one gap between items in every
//! toolbar and button row, one pad on all sides of the pane, and one list row
//! height that matches the table rows.

use egui::{
    Align, Color32, CornerRadius, Label, Layout, Margin, ScrollArea, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};
use opencodepers_ui::Button;

use crate::settings;
use crate::theme;
use crate::tokens::{self, TypeRole};
use crate::type_scale;
use crate::ui;

/// Everything the specimen keeps between frames, held in egui temp data so the
/// pane owns no app state.
#[derive(Clone)]
struct WorkbenchState {
    text: String,
    bad_text: String,
    code: String,
    prose: String,
    pick: usize,
    weight: f64,
    count: f64,
    slider: f64,
    check: bool,
    switch: bool,
    radio: usize,
    segment: usize,
    disabled_check: bool,
    colour: [f32; 3],
    gradient: ui::Gradient,
    table_selected: Option<usize>,
    prop_name: String,
    prop_mix: f64,
    prop_mode: usize,
    prop_loop: bool,
    drawer_open: bool,
    snap: bool,
    grid: f64,
    flyout_open: bool,
    flyout_anchor: Option<egui::Rect>,
    dialog_open: bool,
    dialog_name: String,
    dialog_samples: f64,
    confirm_open: bool,
    toasts: ui::Toasts,
}

impl Default for WorkbenchState {
    fn default() -> Self {
        Self::fresh("wb")
    }
}

impl WorkbenchState {
    fn fresh(salt: &'static str) -> Self {
        let mut toasts = ui::Toasts::new().with_salt(salt);
        if salt == "wb" {
            toasts.info("Workbench", "Every primitive and state in one pane.");
        }
        Self {
            text: "geo_sphere".to_string(),
            bad_text: "not a number".to_string(),
            code: "// VEX snippet\n@P.y += sin(@P.x * 4.0) * 0.25;".to_string(),
            prose: "A node note.\nSecond line.".to_string(),
            pick: 0,
            weight: 0.5,
            count: 24.0,
            slider: 0.35,
            check: true,
            switch: true,
            radio: 1,
            segment: 0,
            disabled_check: false,
            colour: [0.27, 0.31, 0.86],
            gradient: ui::Gradient::new(&[
                (0.0, [0.09, 0.16, 0.42]),
                (0.55, [0.25, 0.55, 0.88]),
                (1.0, [0.96, 0.72, 0.24]),
            ]),
            table_selected: Some(0),
            prop_name: "geo_sphere".to_string(),
            prop_mix: 0.5,
            prop_mode: 0,
            prop_loop: true,
            drawer_open: false,
            snap: true,
            grid: 10.0,
            flyout_open: false,
            flyout_anchor: None,
            dialog_open: false,
            dialog_name: "beauty".to_string(),
            dialog_samples: 64.0,
            confirm_open: false,
            toasts,
        }
    }
}

fn state_id() -> egui::Id {
    egui::Id::new((("stream-workbench"), "state"))
}

/// Which screen the shared workbench draws: the plain specimen pane, or the
/// Settings screen with the live settings band above the same specimen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Workbench,
    Settings,
}

impl View {
    fn salt(self) -> &'static str {
        match self {
            View::Workbench => "wb",
            View::Settings => "st",
        }
    }

    fn state_id(self) -> egui::Id {
        match self {
            View::Workbench => state_id(),
            View::Settings => egui::Id::new((("stream-settings"), "state")),
        }
    }
}

/// The six type roles the compact Settings preview shows; the Workbench
/// specimen shows all twelve.
const PREVIEW_ROLES: [TypeRole; 6] = [
    TypeRole::Display,
    TypeRole::Title,
    TypeRole::Heading,
    TypeRole::Body,
    TypeRole::Caption,
    TypeRole::Code,
];

fn preview_roles(compact: bool) -> &'static [TypeRole] {
    if compact {
        &PREVIEW_ROLES
    } else {
        &TypeRole::ALL
    }
}

/// The spacing tokens for the pane's active density.
fn spacing(ui: &Ui) -> tokens::ToolbarTokens {
    theme::tokens_for(ui).components.toolbar
}

/// One control row: every item keeps the same toolbar gap token.
fn row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let gap = spacing(ui).gap;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        ui.horizontal_wrapped(add);
    });
}

/// Hairline between the header, the settings band and the preview. The
/// separator carries its own pad, so one S1 space on each side keeps the rule
/// tight and gives the rows below the height they need.
fn rule(ui: &mut Ui) {
    ui.add_space(tokens::space::S1);
    ui::separator(ui);
    ui.add_space(tokens::space::S1);
}

/// Section header: the overline role, with one extra gap token above it so
/// every group of controls sits with the same padding on both sides.
fn section(ui: &mut Ui, title: &str, first: bool) {
    let t = theme::tokens_for(ui);
    let gap = t.components.toolbar.gap;
    if !first {
        ui.add_space(gap);
    }
    ui.label(type_scale::rich(TypeRole::Overline, title).color(t.semantic.ink_muted));
}

fn hex(color: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

fn chip(ui: &mut Ui, name: &str, color: Color32) -> egui::Response {
    let t = theme::tokens_for(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(22.0, 16.0), Sense::hover());
    let corner = CornerRadius::same(t.components.color.radius);
    ui.painter().rect_filled(rect, corner, color);
    ui.painter().rect_stroke(
        rect,
        corner,
        Stroke::new(tokens::stroke::HAIRLINE, t.semantic.border_strong),
        StrokeKind::Inside,
    );
    response.on_hover_text(format!("{name}  {}", hex(color)))
}

/// One labelled swatch: colour chip, token name, and the resolved hex. The
/// row uses the shared list row token so the swatch grid and the typography
/// list stack on the same pitch as the table rows.
fn swatch(ui: &mut Ui, name: &str, color: Color32, width: f32) {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let chip_w = 22.0;
    let text = hex(color);
    let hex_font = type_scale::font(TypeRole::Micro);
    let name_font = type_scale::font(TypeRole::Caption);
    let measure = |text: &str, font: &egui::FontId| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font.clone(), t.semantic.ink_secondary)
            .size()
            .x
    };
    let hex_w = measure(&text, &hex_font);
    let gaps = tb.gap * 3.0;
    let full = (width - chip_w - gaps).max(0.0);
    // Elide the name to the room left beside the hex value, so a larger font
    // scale shortens the name instead of printing it over the value.
    let elide = |budget: f32| {
        let limit = name.chars().count().min(11);
        for chars in (1..=limit).rev() {
            let shown = type_scale::elide_end(name, chars);
            if measure(&shown, &name_font) <= budget {
                return Some(shown);
            }
        }
        None
    };
    let (shown, show_hex) = match elide(full - hex_w) {
        Some(shown) => (shown, true),
        None => (
            elide(full).unwrap_or_else(|| type_scale::elide_end(name, 1)),
            false,
        ),
    };
    ui.allocate_ui_with_layout(
        Vec2::new(width, tb.row),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = tb.gap;
            chip(ui, name, color);
            ui.add(
                Label::new(
                    type_scale::rich(TypeRole::Caption, shown).color(t.semantic.ink_secondary),
                )
                .truncate(),
            );
            if show_hex {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(type_scale::rich(TypeRole::Micro, text).color(t.semantic.ink_muted));
                });
            }
        },
    );
}

fn swatch_grid(ui: &mut Ui, items: &[(&str, Color32)]) {
    let tb = spacing(ui);
    let width = ((ui.available_width() - tb.gap) / 2.0).floor();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(tb.gap, tokens::space::S0);
        // egui's `horizontal` starts rows at `interact_size.y`; the list row
        // token must win even when a custom control height is taller.
        ui.spacing_mut().interact_size.y = tb.row;
        for pair in items.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = tb.gap;
                for (name, color) in pair {
                    swatch(ui, name, *color, width);
                }
            });
        }
    });
}

fn column_type(ui: &mut Ui, state: &mut WorkbenchState, compact: bool) {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    ui.spacing_mut().item_spacing = Vec2::splat(tb.gap);
    let sem = t.semantic;
    section(ui, "Surfaces", true);
    row(ui, |ui| {
        for (name, color) in [
            ("canvas", sem.canvas),
            ("sunken", sem.sunken),
            ("surface", sem.surface),
            ("raised", sem.raised),
            ("overlay", sem.overlay),
            ("hover", sem.hover),
            ("pressed", sem.pressed),
            ("selection", sem.selection),
        ] {
            chip(ui, name, color);
        }
    });

    section(ui, "Typography", false);
    // A list: rows stack edge to edge like table rows on the shared row token.
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = tokens::space::S0;
        for &role in preview_roles(compact) {
            let rt = t.type_scale.role(role);
            let row_h = rt.line_height.max(tb.row);
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), row_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    let info = format!("{}  {:.1}/{:.0}", role.name(), rt.size, rt.line_height);
                    // The sample truncates to the room left beside the role
                    // readout, so a large font scale never prints over it.
                    let info_w = ui
                        .painter()
                        .layout_no_wrap(
                            info.clone(),
                            type_scale::font(TypeRole::Micro),
                            sem.ink_muted,
                        )
                        .size()
                        .x;
                    let gap = t.components.toolbar.gap;
                    let sample_w = (ui.available_width() - info_w - gap * 2.0).max(0.0);
                    ui.add_sized(
                        [sample_w, row_h],
                        Label::new(type_scale::rich(role, "Pack my box 0123").color(sem.ink))
                            .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(type_scale::rich(TypeRole::Micro, info).color(sem.ink_muted));
                    });
                },
            );
        }
    });

    section(ui, "States", false);
    if !compact {
        let action = ui::empty_state(
            ui,
            "No operator selected",
            "Pick a node to edit its parameters.",
            Some("Select node"),
        );
        if action {
            state.toasts.info("Empty state", "Action button clicked.");
        }
    }
    row(ui, |ui| {
        ui::loading_state(ui, "Cooking");
        ui.add_enabled_ui(false, |ui| {
            ui::check(ui, &mut state.disabled_check, "Disabled check");
        });
    });
}

fn column_colour(ui: &mut Ui, state: &mut WorkbenchState, salt: &str, compact: bool) {
    let t = theme::tokens_for(ui);
    let sem = t.semantic;
    ui.spacing_mut().item_spacing = Vec2::splat(t.components.toolbar.gap);
    section(ui, "Ink and accent", true);
    swatch_grid(
        ui,
        &[
            ("ink", sem.ink),
            ("ink_secondary", sem.ink_secondary),
            ("ink_muted", sem.ink_muted),
            ("ink_disabled", sem.ink_disabled),
            ("on_accent", sem.on_accent),
            ("accent", sem.accent),
            ("accent_hover", sem.accent_hover),
            ("accent_wash", sem.accent_wash),
        ],
    );

    section(ui, "Status", false);
    swatch_grid(
        ui,
        &[
            ("success", sem.success.ink),
            ("warning", sem.warning.ink),
            ("danger", sem.danger.ink),
            ("info", sem.info.ink),
            ("neutral", sem.neutral.ink),
            ("focus_ring", sem.focus_ring),
        ],
    );

    section(ui, "Spectrum", false);
    let spectrum: Vec<(&str, Color32)> = sem.spectrum.iter().map(|s| (s.name, s.ink)).collect();
    if compact {
        // One row of colour chips: the compact preview keeps the spectrum
        // hues visible without a second four-row swatch grid.
        row(ui, |ui| {
            for (name, color) in &spectrum {
                chip(ui, name, *color);
            }
        });
    } else {
        swatch_grid(ui, &spectrum);

        section(ui, "Gradient", false);
        ui.scope(|ui| {
            ui::gradient_editor(ui, &format!("{salt}-gradient"), &mut state.gradient);
        });
    }
}

fn column_controls(ui: &mut Ui, state: &mut WorkbenchState, salt: &str, compact: bool) {
    let tb = spacing(ui);
    ui.spacing_mut().item_spacing = Vec2::splat(tb.gap);
    section(ui, "Badges, pills and keys", true);
    row(ui, |ui| {
        ui::badge(ui, ui::Tone::Success, "Done");
        ui::badge(ui, ui::Tone::Warning, "Paused");
        ui::badge(ui, ui::Tone::Danger, "Failed");
        ui::badge(ui, ui::Tone::Info, "Info");
        if !compact {
            ui::badge(ui, ui::Tone::Accent, "Active");
        }
    });
    row(ui, |ui| {
        ui::pill(ui, ui::Tone::Success, "Running", true);
        if compact {
            // Two states and the key chips share one short row so the
            // compact preview stays inside the dense 125 % viewport.
            ui::pill(ui, ui::Tone::Danger, "Blocked", true);
            ui::kbd(ui, "Ctrl");
            ui::kbd(ui, "S");
        } else {
            ui::pill(ui, ui::Tone::Warning, "Queued", true);
            ui::pill(ui, ui::Tone::Danger, "Blocked", true);
            ui::pill(ui, ui::Tone::Neutral, "Idle", false);
            ui::kbd(ui, "Ctrl");
            ui::kbd(ui, "S");
        }
    });

    section(ui, "Text and code", false);
    let half = ((ui.available_width() - tb.gap) / 2.0).floor();
    row(ui, |ui| {
        ui::text_input_sized(ui, &mut state.text, "Node name", half, false);
        ui::text_input_sized(ui, &mut state.bad_text, "Frame range", half, true);
    });
    ui::property_note(ui, "Frame range must be numbers.", true);
    ui::code_editor(ui, &mut state.code, 2, "VEX");
    if compact {
        // The compact preview keeps the overlay buttons in this column; the
        // Workbench shows the full toast row, path and status line below the
        // table instead.
        section(ui, "Overlays and toasts", false);
        row(ui, |ui| {
            if ui.add(Button::new("Drawer")).clicked() {
                state.drawer_open = true;
            }
            if ui.add(Button::new("Dialog")).clicked() {
                state.dialog_open = true;
            }
            if ui.add(Button::new("Confirm")).clicked() {
                state.confirm_open = true;
            }
        });
        return;
    }
    ui::prose_editor(ui, &mut state.prose, 2, "Note");

    section(ui, "Selection", false);
    ui::property_grid(ui, |ui| {
        ui::property_row(ui, "Type", |ui| {
            ui::select(
                ui,
                &format!("{salt}-select"),
                &mut state.pick,
                &["Sphere", "Grid", "Tube"],
                120.0,
            );
        });
        ui::property_row(ui, "Weight", |ui| {
            ui::number_f64(ui, &mut state.weight, 2, 0.1, 72.0);
        });
        ui::property_row(ui, "Count", |ui| {
            ui::stepper(ui, &mut state.count, 1.0..=240.0, 1.0, 0, 72.0);
        });
        ui::property_row(ui, "Mix", |ui| {
            ui::slider_value(ui, "", &mut state.slider, 0.0..=1.0, 0.01, 2);
        });
        ui::property_row(ui, "Flags", |ui| {
            ui.horizontal(|ui| {
                ui::check(ui, &mut state.check, "Visible");
                ui::switch(ui, &mut state.switch, "Enabled");
            });
        });
        ui::property_row(ui, "Axis", |ui| {
            ui::radio_group(ui, &mut state.radio, &["X", "Y", "Z"], true);
        });
        ui::property_row(ui, "Step", |ui| {
            ui::segmented(ui, &mut state.segment, &["Dense", "Comfortable"]);
        });
    });
}

fn column_data(ui: &mut Ui, state: &mut WorkbenchState, salt: &str, compact: bool) {
    let tb = spacing(ui);
    ui.spacing_mut().item_spacing = Vec2::splat(tb.gap);
    section(ui, "Buttons", true);
    row(ui, |ui| {
        if ui.add(Button::primary("Apply")).clicked() {
            state.toasts.success("Apply", "Primary action fired.");
        }
        if ui.add(Button::subtle("Reset")).clicked() {
            state.toasts.info("Reset", "Subtle action fired.");
        }
        if ui.add(Button::destructive("Delete")).clicked() {
            state.toasts.danger("Delete", "Destructive action fired.");
        }
        ui.add_enabled(false, Button::subtle("Disabled"));
    });

    section(ui, "Property grid", false);
    ui::property_grid(ui, |ui| {
        ui::property_row(ui, "Name", |ui| {
            ui::text_input(ui, &mut state.prop_name, "Node name");
        });
        ui::property_row(ui, "Colour", |ui| {
            if ui::color_field(ui, &format!("{salt}-colour"), &mut state.colour) {
                state.toasts.info("Colour", &ui::rgb_hex(state.colour));
            }
        });
        ui::property_row(ui, "Mix", |ui| {
            ui::slider_value(ui, "", &mut state.prop_mix, 0.0..=1.0, 0.01, 2);
        });
        if !compact {
            ui::property_row(ui, "Mode", |ui| {
                ui::select(
                    ui,
                    &format!("{salt}-prop-mode"),
                    &mut state.prop_mode,
                    &["Average", "Add", "Max"],
                    110.0,
                );
            });
            ui::property_row(ui, "Loop", |ui| {
                ui::switch(ui, &mut state.prop_loop, "Repeat");
            });
            ui::property_note(ui, "Rows stack when the pane is narrow.", false);
        }
    });

    section(ui, "Table", false);
    let columns = [
        ui::Column::new("Node", 120.0),
        ui::Column::new("Type", 84.0),
        ui::Column::new("Cook", 68.0).right(),
    ];
    let mut rows = vec![
        vec![
            "geo1".to_string(),
            "Sphere".to_string(),
            "12 ms".to_string(),
        ],
        vec!["grid1".to_string(), "Grid".to_string(), "8 ms".to_string()],
        vec!["ramp1".to_string(), "Ramp".to_string(), "21 ms".to_string()],
    ];
    if compact {
        rows.pop();
    }
    let out = ui::table(
        ui,
        &format!("{salt}-table"),
        &columns,
        &rows,
        &mut state.table_selected,
        108.0,
    );
    if out.activated.is_some() {
        state
            .toasts
            .info("Table", "Row activated with the keyboard.");
    }

    if compact {
        return;
    }
    section(ui, "Overlays and toasts", false);
    row(ui, |ui| {
        if ui.add(Button::new("Drawer")).clicked() {
            state.drawer_open = true;
        }
        let flyout_button = ui.add(Button::new("Flyout"));
        if flyout_button.clicked() {
            state.flyout_open = true;
            state.flyout_anchor = Some(flyout_button.rect);
        }
        if ui.add(Button::new("Dialog")).clicked() {
            state.dialog_open = true;
        }
        if ui.add(Button::new("Confirm")).clicked() {
            state.confirm_open = true;
        }
    });
    row(ui, |ui| {
        if ui.add(Button::subtle("Info")).clicked() {
            state.toasts.info("Info", "Cook finished in 0.42 s.");
        }
        if ui.add(Button::subtle("Success")).clicked() {
            state.toasts.success("Saved", "Scene written to disk.");
        }
        if ui.add(Button::subtle("Warning")).clicked() {
            state.toasts.warning("Slow cook", "geo_sphere took 1.8 s.");
        }
        if ui.add(Button::subtle("Danger")).clicked() {
            state.toasts.danger("Cook failed", "Missing input file.");
        }
    });
    ui::path_label(ui, "/projects/shot_010/geo_cache/v003/sphere.bgeo.sc", 40);
    ui::status_line(
        ui,
        &[
            ("Points", "8,432".to_string()),
            ("Prims", "16,640".to_string()),
        ],
    );
}

/// Draw the workbench pane body. Returns true when its Settings button was
/// clicked, so the host can open the Settings pane.
pub fn show(ui: &mut Ui) -> bool {
    show_view(ui, View::Workbench)
}

/// Draw the Settings screen: the live settings band above the same component
/// workbench. Returns true when its Workbench button was clicked.
pub fn show_settings(ui: &mut Ui) -> bool {
    show_view(ui, View::Settings)
}

/// The Settings preview size measured on the last frame: content size and
/// viewport size. Content fits without a scroll when content.y <= viewport.y.
pub fn settings_fit(ctx: &egui::Context) -> Option<(egui::Vec2, egui::Vec2)> {
    ctx.data(|data| data.get_temp::<(egui::Vec2, egui::Vec2)>(egui::Id::new("stream-settings-fit")))
}

fn setting_label(ui: &mut Ui, text: &str, tip: &str) {
    let t = theme::tokens_for(ui);
    ui.label(type_scale::rich(TypeRole::Caption, text).color(t.semantic.ink_secondary))
        .on_hover_text(tip);
}

/// One settings row: the group name sits in the label column, then the row's
/// controls follow with one toolbar gap between them. Every row is as tall as
/// the header bar so labels, steppers and segmented bars share one line.
fn group_row(ui: &mut Ui, title: &str, label_w: f32, add: impl FnOnce(&mut Ui)) {
    let t = theme::tokens_for(ui);
    let gap = t.components.toolbar.gap;
    let row_h = theme::segmented_height(t.semantic.scale);
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), row_h),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap + gap;
            let (label_rect, _) = ui.allocate_exact_size(Vec2::new(label_w, row_h), Sense::hover());
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(label_rect)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.label(
                        type_scale::rich(TypeRole::Overline, title).color(t.semantic.ink_muted),
                    );
                },
            );
            add(ui);
        },
    );
}

fn notice_row(ui: &mut Ui, tone: ui::Tone, tag: &str, message: &str, ink: Color32) {
    let t = theme::tokens_for(ui);
    let row_h = theme::segmented_height(t.semantic.scale);
    let gap = t.components.toolbar.gap;
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), row_h),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap + gap;
            ui::badge(ui, tone, tag);
            ui.label(type_scale::rich(TypeRole::Caption, message).color(ink));
        },
    );
}

/// The live settings band: every setting the workbench specimens respond to.
/// Each control writes the settings store, saves it, and reinstalls the theme
/// on the context, so the whole app follows in the next frame.
fn settings_band(ui: &mut Ui, state: &mut WorkbenchState) {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let scale = t.semantic.scale;
    let mut current = settings::current();
    let mut changed = false;

    if let Some(message) = settings::load_message() {
        notice_row(
            ui,
            ui::Tone::Warning,
            "Defaults loaded",
            &message,
            t.semantic.warning.ink,
        );
    }
    if let Some(error) = settings::save_error() {
        notice_row(
            ui,
            ui::Tone::Danger,
            "Not saved",
            &error,
            t.semantic.danger.ink,
        );
    }

    group_row(ui, "Workspace", scale.label_col, |ui| {
        setting_label(
            ui,
            "Theme",
            "System follows the OS or browser colour scheme. Light and Dark force one.",
        );
        let mut theme_index = current.theme.index();
        if ui::segmented(ui, &mut theme_index, &["System", "Light", "Dark"]) {
            current.theme = settings::ThemeChoice::from_index(theme_index);
            changed = true;
        }

        setting_label(
            ui,
            "Density",
            "Dense for workstation chrome, Comfortable for larger controls and rows. Defaults follow the density; custom values stay on top.",
        );
        let mut density_index = match current.density {
            tokens::Density::Dense => 0,
            tokens::Density::Comfortable => 1,
        };
        if ui::segmented(ui, &mut density_index, &["Dense", "Comfortable"]) {
            current.density = if density_index == 1 {
                tokens::Density::Comfortable
            } else {
                tokens::Density::Dense
            };
            changed = true;
        }

        setting_label(
            ui,
            "Font scale",
            "Scales all twelve typography roles: display, titles, body, captions, data and code.",
        );
        let mut font = f64::from(current.font_scale.unwrap_or(1.0) * 100.0).round();
        if ui::stepper(
            ui,
            &mut font,
            f64::from(settings::FONT_RANGE.0 * 100.0)..=f64::from(settings::FONT_RANGE.1 * 100.0),
            5.0,
            0,
            scale.label_col,
        ) {
            current.font_scale = Some((font / 100.0) as f32);
            changed = true;
        }
        ui.label(type_scale::rich(TypeRole::Caption, "%").color(t.semantic.ink_muted));

        setting_label(
            ui,
            "Accent",
            "Accent colour for focus, selection, active mode and the primary action. Hover, pressed, wash and text shades are derived for WCAG AA.",
        );
        let mut rgb = settings::rgb_to_f32(
            current
                .accent_rgb()
                .unwrap_or_else(settings::default_accent_rgb),
        );
        if ui::color_field(ui, "st-accent", &mut rgb) {
            let bytes = settings::rgb_from_f32(rgb);
            current.accent = if bytes == settings::default_accent_rgb() {
                None
            } else {
                Some(settings::hex_rgb(bytes))
            };
            changed = true;
        }
        ui.label(
            type_scale::rich(
                TypeRole::Micro,
                settings::hex_rgb(settings::rgb_from_f32(rgb)),
            )
            .color(t.semantic.ink_muted),
        );
    });

    group_row(ui, "Components", scale.label_col, |ui| {
        setting_label(
            ui,
            "Gap",
            "Toolbar gap: space between controls in every toolbar and button row: buttons, badges, pills, keys, inputs and overlays.",
        );
        let mut gap = f64::from(t.components.toolbar.gap);
        if ui::stepper(
            ui,
            &mut gap,
            f64::from(settings::GAP_RANGE.0)..=f64::from(settings::GAP_RANGE.1),
            1.0,
            0,
            scale.label_col,
        ) {
            current.toolbar_gap = Some(gap as f32);
            changed = true;
        }

        setting_label(
            ui,
            "Pad",
            "Toolbar pad: equal inset on all four sides of panes, headers and control groups.",
        );
        let mut pad = f64::from(t.components.toolbar.pad);
        if ui::stepper(
            ui,
            &mut pad,
            f64::from(settings::PAD_RANGE.0)..=f64::from(settings::PAD_RANGE.1),
            1.0,
            0,
            scale.label_col,
        ) {
            current.toolbar_pad = Some(pad as f32);
            changed = true;
        }

        setting_label(
            ui,
            "Row",
            "Row height: the shared list and table row pitch: typography, swatch grid, table rows and property rows.",
        );
        let mut row = f64::from(t.components.toolbar.row);
        if ui::stepper(
            ui,
            &mut row,
            f64::from(settings::ROW_RANGE.0)..=f64::from(settings::ROW_RANGE.1),
            2.0,
            0,
            scale.label_col,
        ) {
            current.row_height = Some(row as f32);
            changed = true;
        }

        setting_label(
            ui,
            "Control",
            "Control height: height of buttons, inputs, selects, checks, radios, switches, sliders and colour swatches.",
        );
        let mut control = f64::from(t.semantic.scale.control);
        if ui::stepper(
            ui,
            &mut control,
            f64::from(settings::CONTROL_RANGE.0)..=f64::from(settings::CONTROL_RANGE.1),
            2.0,
            0,
            scale.label_col,
        ) {
            current.control_height = Some(control as f32);
            changed = true;
        }

        setting_label(
            ui,
            "Radius",
            "Corner radius: base radius for controls, tabs, colour fields, gradients and badges; overlays add 2 px, dialogs and drawers add 4 px.",
        );
        let mut radius = f64::from(t.components.button.radius);
        if ui::stepper(
            ui,
            &mut radius,
            f64::from(settings::RADIUS_RANGE.0)..=f64::from(settings::RADIUS_RANGE.1),
            1.0,
            0,
            scale.label_col,
        ) {
            current.corner_radius = Some(radius.round() as u8);
            changed = true;
        }
    });

    if changed {
        if let Err(error) = settings::update(ui.ctx(), current) {
            state.toasts.danger("Settings not saved", &error);
        }
        ui.ctx().request_repaint();
    }
    let _ = tb;
}

fn show_view(ui: &mut Ui, view: View) -> bool {
    let id = view.state_id();
    let salt = view.salt();
    let mut state = ui
        .ctx()
        .data(|data| data.get_temp::<WorkbenchState>(id))
        .unwrap_or_else(|| WorkbenchState::fresh(salt));

    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let dark = theme::dark_for(ui);
    let density = theme::density_for(ui);
    let mut request_open = false;
    let mut reset_clicked = false;
    // Equal padding on all four sides of the pane: the header, the four
    // columns and every list share the same inset from the pane edge.
    egui::Frame::new()
        .inner_margin(Margin::same(tb.pad.round() as i8))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(tb.gap);
            // One row height for the whole header: the segmented bar is the
            // tallest control, so the title, buttons and readout all centre
            // on the same line.
            let header_h = theme::segmented_height(t.semantic.scale);
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), header_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = tb.gap;
                    match view {
                        View::Workbench => {
                            ui.label(
                                type_scale::rich(TypeRole::Heading, "Workbench")
                                    .color(t.semantic.ink),
                            );
                            ui.add_space(tb.gap);
                            ui.label(
                                type_scale::rich(
                                    TypeRole::Body,
                                    "Live specimen of the primitive layer",
                                )
                                .color(t.semantic.ink_muted),
                            );
                        }
                        View::Settings => {
                            ui.label(
                                type_scale::rich(TypeRole::Heading, "Settings")
                                    .color(t.semantic.ink),
                            );
                            ui.add_space(tb.gap);
                            let saved = format!(
                                "Live component settings · saved to {}",
                                settings::storage_label()
                            );
                            ui.label(
                                type_scale::rich(TypeRole::Body, saved)
                                    .color(t.semantic.ink_muted),
                            );
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        match view {
                            View::Workbench => {
                                if ui
                                    .add(Button::new("Settings"))
                                    .on_hover_text("Open the Settings screen")
                                    .clicked()
                                {
                                    request_open = true;
                                }
                                let theme_label = if dark { "Dark" } else { "Light" };
                                if ui
                                    .add(Button::subtle(format!("Theme: {theme_label}").as_str()))
                                    .on_hover_text("Toggle light and dark")
                                    .clicked()
                                {
                                    let _ = settings::toggle_theme(ui.ctx());
                                }
                                let mut selected = if density == tokens::Density::Comfortable {
                                    1
                                } else {
                                    0
                                };
                                if ui::segmented(ui, &mut selected, &["Dense", "Comfortable"]) {
                                    let _ = settings::set_density(
                                        ui.ctx(),
                                        if selected == 1 {
                                            tokens::Density::Comfortable
                                        } else {
                                            tokens::Density::Dense
                                        },
                                    );
                                }
                                ui.label(
                                    type_scale::rich(
                                        TypeRole::Micro,
                                        format!("{:.0} px controls", t.semantic.scale.control),
                                    )
                                    .color(t.semantic.ink_muted),
                                );
                            }
                            View::Settings => {
                                if ui
                                    .add(Button::new("Reset to defaults"))
                                    .on_hover_text(
                                        "Clear every override and return to the default theme and density",
                                    )
                                    .clicked()
                                {
                                    reset_clicked = true;
                                }
                                if ui
                                    .add(Button::subtle("Workbench"))
                                    .on_hover_text("Open the Workbench specimen")
                                    .clicked()
                                {
                                    request_open = true;
                                }
                            }
                        }
                    });
                },
            );
            if reset_clicked {
                if let Err(error) = settings::reset(ui.ctx()) {
                    state.toasts.danger("Settings not saved", &error);
                } else {
                    state.toasts.info("Settings", "Reset to defaults.");
                }
                ui.ctx().request_repaint();
            }
            rule(ui);
            let compact = view == View::Settings;
            if compact {
                settings_band(ui, &mut state);
                rule(ui);
            }
            let scroll_out = ScrollArea::vertical()
                .id_salt(format!("{salt}-scroll"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Column gutters use the same token as section gaps so the
                    // four panes read as one even grid.
                    ui.spacing_mut().item_spacing.x = tb.gap + tb.gap;
                    ui.columns(4, |cols| {
                        column_type(&mut cols[0], &mut state, compact);
                        column_colour(&mut cols[1], &mut state, salt, compact);
                        column_controls(&mut cols[2], &mut state, salt, compact);
                        column_data(&mut cols[3], &mut state, salt, compact);
                    });
                });
            // The Settings test reads the last measured fit (content height
            // against viewport height) to prove the screen needs no scroll.
            ui.ctx().data_mut(|data| {
                data.insert_temp(
                    egui::Id::new("stream-settings-fit"),
                    (scroll_out.content_size, scroll_out.inner_rect.size()),
                );
            });
        });

    // Overlay hosts, drawn above the columns.
    let ctx = ui.ctx().clone();
    let mut drawer_open = state.drawer_open;
    let out = ui::drawer(
        &ctx,
        &format!("{salt}-drawer"),
        "Display options",
        &mut drawer_open,
        300.0,
        |ui| {
            ui::property_grid(ui, |ui| {
                ui::property_row(ui, "Name", |ui| {
                    ui::text_input(ui, &mut state.text, "Node name");
                });
                ui::property_row(ui, "Snap", |ui| {
                    ui::check(ui, &mut state.snap, "Snap to grid");
                });
                ui::property_row(ui, "Grid", |ui| {
                    ui::stepper(ui, &mut state.grid, 1.0..=100.0, 1.0, 0, 70.0);
                });
            });
            ui::property_note(ui, "Escape or a click outside closes the drawer.", false);
        },
    );
    if out.close_requested {
        drawer_open = false;
    }
    state.drawer_open = drawer_open;

    let mut flyout_open = state.flyout_open;
    if let Some(anchor) = state.flyout_anchor {
        let out = ui::flyout(
            &ctx,
            &format!("{salt}-flyout"),
            anchor,
            240.0,
            &mut flyout_open,
            |ui| {
                ui.label(
                    type_scale::rich(TypeRole::Label, "Snap options").color(theme::text_primary()),
                );
                ui::check(ui, &mut state.snap, "Snap to grid");
                ui::property_note(ui, "Anchored to the button that opened it.", false);
            },
        );
        if out.map(|out| out.closed).unwrap_or(false) {
            flyout_open = false;
        }
    }
    state.flyout_open = flyout_open;

    let mut dialog_open = state.dialog_open;
    let dialog = ui::dialog(
        &ctx,
        &format!("{salt}-dialog"),
        "Render settings",
        &mut dialog_open,
        420.0,
        |ui| {
            ui::property_grid(ui, |ui| {
                ui::property_row(ui, "Output", |ui| {
                    ui::text_input(ui, &mut state.dialog_name, "File name");
                });
                ui::property_row(ui, "Samples", |ui| {
                    ui::stepper(ui, &mut state.dialog_samples, 1.0..=1024.0, 8.0, 0, 80.0);
                });
            });
            ui::dialog_buttons(ui, "Render", false, "Cancel")
        },
    );
    if let Some(choice) = dialog {
        if choice == ui::DialogChoice::Confirm {
            state.toasts.success("Render", "Dialog confirmed.");
        }
    }
    state.dialog_open = dialog_open;

    let mut confirm_open = state.confirm_open;
    if let Some(confirmed) = ui::confirm_dialog(
        &ctx,
        &format!("{salt}-confirm"),
        "Delete node",
        "Delete geo_sphere and its children? This cannot be undone.",
        "Delete",
        true,
        &mut confirm_open,
    ) {
        if confirmed {
            state.toasts.danger("Delete", "geo_sphere deleted.");
        }
    }
    state.confirm_open = confirm_open;

    let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.1);
    state.toasts.show(&ctx, dt);

    ctx.data_mut(|data| data.insert_temp(id, state));
    request_open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{Density, Mode, TypeRole};

    /// True when the code line holds a number literal (identifiers such as
    /// `S0` do not count).
    fn has_number_literal(code: &str) -> bool {
        let bytes = code.as_bytes();
        (0..bytes.len()).any(|i| {
            bytes[i].is_ascii_digit()
                && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
        })
    }

    /// Guard: the workbench reads every gap, pad and row height from tokens.
    /// A one-off `add_space(4.0)` or `item_spacing.x = 3.0` fails here.
    #[test]
    fn workbench_spacing_has_no_one_off_numbers() {
        let source = include_str!("workbench.rs");
        let mut defects = Vec::new();
        for (index, line) in source.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let touches_spacing = code.contains("add_space(")
                || code.contains("item_spacing")
                || code.contains("Margin::same(")
                || code.contains("Margin::symmetric(");
            if touches_spacing && has_number_literal(code) {
                defects.push(format!("src/workbench.rs:{}: {}", index + 1, code.trim()));
            }
        }
        assert!(
            defects.is_empty(),
            "workbench spacing must use tokens, not one-off numbers:\n{}",
            defects.join("\n")
        );
    }

    fn render(mode: Mode, density: Density) -> Vec<egui::epaint::ClippedShape> {
        let ctx = egui::Context::default();
        theme::apply_for(&ctx, mode, density);
        ctx.set_pixels_per_point(1.0);
        let mut initial = WorkbenchState::default();
        initial.toasts.clear();
        ctx.data_mut(|data| data.insert_temp(state_id(), initial));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(1440.0, 1200.0),
            )),
            time: Some(0.25),
            ..Default::default()
        };
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(input.clone(), |ui| {
                let _ = show(ui);
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        shapes
    }

    fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
        shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    egui::Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect()
    }

    fn find<'a>(labels: &'a [(String, egui::Rect)], label: &str) -> &'a egui::Rect {
        labels
            .iter()
            .find(|(text, _)| text == label)
            .map(|(_, rect)| rect)
            .unwrap_or_else(|| panic!("the workbench did not draw {label:?}"))
    }

    fn assert_near(actual: f32, expected: f32, what: &str) {
        assert!(
            (actual - expected).abs() <= 1.0,
            "{what}: expected {expected:.1}, got {actual:.1}"
        );
    }

    /// The rendered pane: equal pad on every side, the four columns on one
    /// pitch, one gap token between chips and buttons, one centre line for the
    /// header controls, and one row pitch for the typography and swatch lists.
    #[test]
    fn workbench_padding_gaps_and_lists_are_even_in_every_theme_and_density() {
        const WIDTH: f32 = 1440.0;
        for mode in [Mode::Dark, Mode::Light] {
            for density in Density::ALL {
                let tag = format!("{mode:?} {density:?}");
                let t = tokens::tokens(mode, density);
                let tb = t.components.toolbar;
                let scale = density.scale();
                let shapes = render(mode, density);
                let labels = texts(&shapes);
                let rects: Vec<egui::Rect> = shapes
                    .iter()
                    .filter_map(|clipped| match &clipped.shape {
                        egui::Shape::Rect(rect) => Some(rect.rect),
                        _ => None,
                    })
                    .collect();

                // Equal padding on all sides: the title and first column start
                // at the pad token; the theme button ends at the right pad.
                let title = find(&labels, "Workbench");
                assert_near(title.left(), tb.pad, &format!("{tag}: title left"));
                let theme_label = if mode == Mode::Dark {
                    "Theme: Dark"
                } else {
                    "Theme: Light"
                };
                let settings_button = find(&labels, "Settings");
                assert_near(
                    settings_button.right() + scale.pad_x,
                    WIDTH - tb.pad,
                    &format!("{tag}: Settings button right"),
                );
                let theme_button = find(&labels, theme_label);
                assert_near(
                    (theme_button.right() + scale.pad_x) + tb.gap + scale.pad_x,
                    settings_button.left(),
                    &format!("{tag}: gap between Theme and Settings buttons"),
                );

                // Header controls share one centre line (segmented bar,
                // button and the control-size readout).
                let centres = [
                    find(&labels, "Dense").center().y,
                    find(&labels, "Comfortable").center().y,
                    theme_button.center().y,
                    settings_button.center().y,
                    find(&labels, &format!("{:.0} px controls", scale.control))
                        .center()
                        .y,
                ];
                let top = centres.iter().copied().fold(f32::INFINITY, f32::min);
                let bottom = centres.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                assert!(
                    bottom - top <= 1.0,
                    "{tag}: header controls are not on one centre line ({centres:?})"
                );

                // The four columns start on one top line and one pitch, with
                // the same gutter token, and the last column ends at the pad.
                let titles = [
                    "SURFACES",
                    "INK AND ACCENT",
                    "BADGES, PILLS AND KEYS",
                    "BUTTONS",
                ];
                let xs: Vec<f32> = titles
                    .iter()
                    .map(|name| find(&labels, name).left())
                    .collect();
                let ys: Vec<f32> = titles
                    .iter()
                    .map(|name| find(&labels, name).top())
                    .collect();
                assert_near(xs[0], tb.pad, &format!("{tag}: first column left"));
                let pitch = xs[1] - xs[0];
                assert_near(xs[2] - xs[1], pitch, &format!("{tag}: column 3 pitch"));
                assert_near(xs[3] - xs[2], pitch, &format!("{tag}: column 4 pitch"));
                for y in &ys[1..] {
                    assert_near(*y, ys[0], &format!("{tag}: column header top"));
                }
                let column_width = pitch - tb.gap * 2.0;
                assert_near(
                    xs[3] + column_width,
                    WIDTH - tb.pad,
                    &format!("{tag}: last column right"),
                );

                // The surface chips: eight chips, the same gap token between
                // each pair, starting at the pane pad.
                let surfaces_bottom = find(&labels, "SURFACES").bottom();
                let typography_top = find(&labels, "TYPOGRAPHY").top();
                let mut chips: Vec<egui::Rect> = rects
                    .iter()
                    .copied()
                    .filter(|r| (r.width() - 22.0).abs() < 0.01 && (r.height() - 16.0).abs() < 0.01)
                    .filter(|r| {
                        r.left() < xs[1]
                            && r.top() >= surfaces_bottom - 1.0
                            && r.bottom() <= typography_top + 1.0
                    })
                    .collect();
                chips.sort_by(|a, b| {
                    a.left()
                        .total_cmp(&b.left())
                        .then(a.top().total_cmp(&b.top()))
                });
                // Each chip paints a fill and a stroke around the same rect.
                chips.dedup_by(|a, b| {
                    (a.left() - b.left()).abs() < 0.5 && (a.top() - b.top()).abs() < 0.5
                });
                assert_eq!(chips.len(), 8, "{tag}: surface chip count");
                assert_near(chips[0].left(), tb.pad, &format!("{tag}: first chip left"));
                for pair in chips.windows(2) {
                    assert_near(
                        pair[1].left() - pair[0].right(),
                        tb.gap,
                        &format!("{tag}: surface chip gap"),
                    );
                }

                // The first swatch grid (Ink and accent): four rows on the
                // shared list row token.
                let mut rows: Vec<f32> = rects
                    .iter()
                    .filter(|r| (r.width() - 22.0).abs() < 0.01 && (r.height() - 16.0).abs() < 0.01)
                    .filter(|r| r.left() >= xs[1] - 1.0 && r.left() < xs[2] - 1.0)
                    .map(|r| r.top())
                    .collect();
                rows.sort_by(f32::total_cmp);
                rows.dedup_by(|a, b| (*a - *b).abs() < 0.5);
                assert!(rows.len() >= 4, "{tag}: swatch rows {}", rows.len());
                for pair in rows[..4].windows(2) {
                    assert_near(
                        pair[1] - pair[0],
                        tb.row,
                        &format!("{tag}: swatch row pitch"),
                    );
                }

                // The typography list: every row is centred in a list row
                // that is at least as tall as its role line box.
                let mut type_rows: Vec<egui::Rect> = labels
                    .iter()
                    // The overline role uppercases its sample text.
                    .filter(|(text, _)| text == "Pack my box 0123" || text == "PACK MY BOX 0123")
                    .map(|(_, rect)| *rect)
                    .collect();
                type_rows.sort_by(|a, b| a.top().total_cmp(&b.top()));
                assert_eq!(type_rows.len(), TypeRole::ALL.len(), "{tag}: type rows");
                let row_heights: Vec<f32> = TypeRole::ALL
                    .iter()
                    .map(|role| t.type_scale.role(*role).line_height.max(tb.row))
                    .collect();
                for (i, pair) in type_rows.windows(2).enumerate() {
                    let expected = (row_heights[i] + row_heights[i + 1]) * 0.5;
                    assert_near(
                        pair[1].center().y - pair[0].center().y,
                        expected,
                        &format!("{tag}: typography row pitch"),
                    );
                }

                // Every button row: the gap between button bodies is the
                // toolbar gap token (each kit button pads its label by pad_x).
                for anchor in ["Apply", "Drawer", "Success"] {
                    let row_y = find(&labels, anchor).center().y;
                    let mut buttons: Vec<egui::Rect> = labels
                        .iter()
                        // Only the fourth column holds these button rows.
                        .filter(|(_, rect)| rect.left() >= xs[3] - 1.0)
                        .filter(|(_, rect)| (rect.center().y - row_y).abs() <= 1.0)
                        .filter(|(text, _)| {
                            matches!(
                                text.as_str(),
                                "Apply"
                                    | "Reset"
                                    | "Delete"
                                    | "Disabled"
                                    | "Drawer"
                                    | "Flyout"
                                    | "Dialog"
                                    | "Confirm"
                                    | "Info"
                                    | "Success"
                                    | "Warning"
                                    | "Danger"
                            )
                        })
                        .map(|(_, rect)| *rect)
                        .collect();
                    buttons.sort_by(|a, b| a.left().total_cmp(&b.left()));
                    assert!(
                        buttons.len() >= 4,
                        "{tag}: button row {anchor:?} has {} labels",
                        buttons.len()
                    );
                    for pair in buttons.windows(2) {
                        let gap = (pair[1].left() - scale.pad_x) - (pair[0].right() + scale.pad_x);
                        assert_near(gap, tb.gap, &format!("{tag}: {anchor} row button gap"));
                    }
                }
                // The first button row starts at the fourth column's edge.
                assert_near(
                    find(&labels, "Apply").left(),
                    xs[3] + scale.pad_x,
                    &format!("{tag}: Apply text left"),
                );
            }
        }
    }
}
