//! Component workbench: a live specimen of every Stream primitive and state.
//!
//! Open it from the pane menu or the `workbench` docs shot. It shows the
//! three-tier tokens in use: the twelve typography roles, colour swatches,
//! buttons, badges and pills, the form and selection controls, the colour
//! field and gradient editor, the property grid, the table, the overlay hosts
//! (drawer, flyout, dialog, confirm, toasts) and the empty, loading and status
//! states. The header switches theme and density; `--density comfortable`
//! starts the shot on the comfortable step.

use egui::{
    Align, Color32, CornerRadius, Label, Layout, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2,
};
use opencodepers_ui::Button;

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
        let mut toasts = ui::Toasts::new().with_salt("wb-toast");
        toasts.info("Workbench", "Every primitive and state in one pane.");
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
    egui::Id::new(("stream-workbench", "state"))
}

fn hex(color: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

fn section(ui: &mut Ui, title: &str) {
    theme::overline(ui, title);
}

fn chip(ui: &mut Ui, name: &str, color: Color32) -> egui::Response {
    let t = theme::tokens_for(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(22.0, 16.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), color);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(tokens::stroke::HAIRLINE, t.semantic.border_strong),
        StrokeKind::Inside,
    );
    response.on_hover_text(format!("{name}  {}", hex(color)))
}

/// One labelled swatch: colour chip, token name, and the resolved hex.
fn swatch(ui: &mut Ui, name: &str, color: Color32, width: f32) {
    let t = theme::tokens_for(ui);
    let shown = type_scale::elide_end(name, 11);
    ui.allocate_ui_with_layout(
        Vec2::new(width, 18.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            chip(ui, name, color);
            ui.add_space(1.0);
            ui.add(
                Label::new(
                    type_scale::rich(TypeRole::Caption, shown).color(t.semantic.ink_secondary),
                )
                .truncate(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(type_scale::rich(TypeRole::Micro, hex(color)).color(t.semantic.ink_muted));
            });
        },
    );
}

fn swatch_grid(ui: &mut Ui, items: &[(&str, Color32)]) {
    let width = ((ui.available_width() - 8.0) / 2.0).floor();
    ui.spacing_mut().item_spacing.y = 1.0;
    for pair in items.chunks(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (name, color) in pair {
                swatch(ui, name, *color, width);
            }
        });
    }
}

fn column_type(ui: &mut Ui, state: &mut WorkbenchState) {
    let sem = theme::tokens_for(ui).semantic;
    section(ui, "Surfaces");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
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

    section(ui, "Typography");
    let t = theme::tokens_for(ui);
    ui.spacing_mut().item_spacing.y = 1.0;
    for role in TypeRole::ALL {
        let rt = t.type_scale.role(role);
        ui.horizontal(|ui| {
            ui.label(type_scale::rich(role, "Pack my box 0123").color(t.semantic.ink));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    type_scale::rich(
                        TypeRole::Micro,
                        format!("{}  {:.1}/{:.0}", role.name(), rt.size, rt.line_height),
                    )
                    .color(t.semantic.ink_muted),
                );
            });
        });
    }
    ui.spacing_mut().item_spacing.y = 3.0;

    section(ui, "States");
    let action = ui::empty_state(
        ui,
        "No operator selected",
        "Pick a node to edit its parameters.",
        Some("Select node"),
    );
    if action {
        state.toasts.info("Empty state", "Action button clicked.");
    }
    ui.horizontal(|ui| {
        ui::loading_state(ui, "Cooking");
        ui.add_enabled_ui(false, |ui| {
            ui::check(ui, &mut state.disabled_check, "Disabled check");
        });
    });
}

fn column_colour(ui: &mut Ui, state: &mut WorkbenchState) {
    let sem = theme::tokens_for(ui).semantic;
    section(ui, "Ink and accent");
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

    section(ui, "Status");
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

    section(ui, "Spectrum");
    let spectrum: Vec<(&str, Color32)> = sem.spectrum.iter().map(|s| (s.name, s.ink)).collect();
    swatch_grid(ui, &spectrum);

    section(ui, "Gradient");
    ui::gradient_editor(ui, "wb-gradient", &mut state.gradient);
}

fn column_controls(ui: &mut Ui, state: &mut WorkbenchState) {
    section(ui, "Badges, pills and keys");
    ui.horizontal_wrapped(|ui| {
        ui::badge(ui, ui::Tone::Success, "Done");
        ui::badge(ui, ui::Tone::Warning, "Paused");
        ui::badge(ui, ui::Tone::Danger, "Failed");
        ui::badge(ui, ui::Tone::Info, "Info");
        ui::badge(ui, ui::Tone::Accent, "Active");
    });
    ui.horizontal_wrapped(|ui| {
        ui::pill(ui, ui::Tone::Success, "Running", true);
        ui::pill(ui, ui::Tone::Warning, "Queued", true);
        ui::pill(ui, ui::Tone::Danger, "Blocked", true);
        ui::pill(ui, ui::Tone::Neutral, "Idle", false);
        ui::kbd(ui, "Ctrl");
        ui::kbd(ui, "S");
    });

    section(ui, "Text and code");
    let half = ((ui.available_width() - 6.0) / 2.0).floor();
    ui.horizontal(|ui| {
        ui::text_input_sized(ui, &mut state.text, "Node name", half, false);
        ui::text_input_sized(ui, &mut state.bad_text, "Frame range", half, true);
    });
    ui::property_note(ui, "Frame range must be numbers.", true);
    ui::code_editor(ui, &mut state.code, 2, "VEX");
    ui::prose_editor(ui, &mut state.prose, 2, "Note");

    section(ui, "Selection");
    ui::property_grid(ui, |ui| {
        ui::property_row(ui, "Type", |ui| {
            ui::select(
                ui,
                "wb-select",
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

fn column_data(ui: &mut Ui, state: &mut WorkbenchState) {
    section(ui, "Buttons");
    ui.horizontal_wrapped(|ui| {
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

    section(ui, "Property grid");
    ui::property_grid(ui, |ui| {
        ui::property_row(ui, "Name", |ui| {
            ui::text_input(ui, &mut state.prop_name, "Node name");
        });
        ui::property_row(ui, "Colour", |ui| {
            if ui::color_field(ui, "wb-colour", &mut state.colour) {
                state.toasts.info("Colour", &ui::rgb_hex(state.colour));
            }
        });
        ui::property_row(ui, "Mix", |ui| {
            ui::slider_value(ui, "", &mut state.prop_mix, 0.0..=1.0, 0.01, 2);
        });
        ui::property_row(ui, "Mode", |ui| {
            ui::select(
                ui,
                "wb-prop-mode",
                &mut state.prop_mode,
                &["Average", "Add", "Max"],
                110.0,
            );
        });
        ui::property_row(ui, "Loop", |ui| {
            ui::switch(ui, &mut state.prop_loop, "Repeat");
        });
        ui::property_note(ui, "Rows stack when the pane is narrow.", false);
    });

    section(ui, "Table");
    let columns = [
        ui::Column::new("Node", 120.0),
        ui::Column::new("Type", 84.0),
        ui::Column::new("Cook", 68.0).right(),
    ];
    let rows = vec![
        vec![
            "geo1".to_string(),
            "Sphere".to_string(),
            "12 ms".to_string(),
        ],
        vec!["grid1".to_string(), "Grid".to_string(), "8 ms".to_string()],
        vec!["ramp1".to_string(), "Ramp".to_string(), "21 ms".to_string()],
    ];
    let out = ui::table(
        ui,
        "wb-table",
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

    section(ui, "Overlays and toasts");
    ui.horizontal_wrapped(|ui| {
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
    ui.horizontal_wrapped(|ui| {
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

/// Draw the workbench pane body.
pub fn show(ui: &mut Ui) {
    let id = state_id();
    let mut state = ui
        .ctx()
        .data(|data| data.get_temp::<WorkbenchState>(id))
        .unwrap_or_default();

    let t = theme::tokens_for(ui);
    ui.horizontal(|ui| {
        ui.label(type_scale::rich(TypeRole::Heading, "Workbench").color(t.semantic.ink));
        ui.add_space(4.0);
        ui.label(
            type_scale::rich(TypeRole::Body, "Live specimen of the primitive layer")
                .color(t.semantic.ink_muted),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let theme_label = if theme::dark() { "Dark" } else { "Light" };
            if ui
                .add(Button::subtle(format!("Theme: {theme_label}").as_str()))
                .on_hover_text("Toggle light and dark")
                .clicked()
            {
                theme::toggle();
                theme::apply(ui.ctx());
            }
            let mut density = if theme::density() == tokens::Density::Comfortable {
                1
            } else {
                0
            };
            if ui::segmented(ui, &mut density, &["Dense", "Comfortable"]) {
                theme::set_density(if density == 1 {
                    tokens::Density::Comfortable
                } else {
                    tokens::Density::Dense
                });
                theme::apply(ui.ctx());
            }
            ui.label(
                type_scale::rich(
                    TypeRole::Micro,
                    format!("{:.0} px controls", t.semantic.scale.control),
                )
                .color(t.semantic.ink_muted),
            );
        });
    });
    ui::separator(ui);
    ui.add_space(4.0);

    ScrollArea::vertical()
        .id_salt("wb-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.columns(4, |cols| {
                column_type(&mut cols[0], &mut state);
                column_colour(&mut cols[1], &mut state);
                column_controls(&mut cols[2], &mut state);
                column_data(&mut cols[3], &mut state);
            });
        });

    // Overlay hosts, drawn above the columns.
    let ctx = ui.ctx().clone();
    let mut drawer_open = state.drawer_open;
    let out = ui::drawer(
        &ctx,
        "wb-drawer",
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
        let out = ui::flyout(&ctx, "wb-flyout", anchor, 240.0, &mut flyout_open, |ui| {
            ui.label(
                type_scale::rich(TypeRole::Label, "Snap options").color(theme::text_primary()),
            );
            ui::check(ui, &mut state.snap, "Snap to grid");
            ui::property_note(ui, "Anchored to the button that opened it.", false);
        });
        if out.map(|out| out.closed).unwrap_or(false) {
            flyout_open = false;
        }
    }
    state.flyout_open = flyout_open;

    let mut dialog_open = state.dialog_open;
    let dialog = ui::dialog(
        &ctx,
        "wb-dialog",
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
        "wb-confirm",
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
}
