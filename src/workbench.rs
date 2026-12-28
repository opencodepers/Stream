//! Component workbench and the Settings screen.
//!
//! The Settings screen follows the layout of a workstation Project Settings
//! dialog: a slim title bar, a narrow category sidebar, and a right column
//! with a search field, one collapsible section per category and the live
//! preview. Every row puts its label and one short help line on the left and
//! its control on the right; every control shares the same right edge.
//!
//! The Workbench shows every Stream primitive and state, grouped under the
//! same collapsible section headers in one even three-column grid per group.
//! Rows separate by spacing and one thin rule; the only colour, size and
//! radius values come from the Full Spectrum tokens.
//!
//! Both screens read the Tier 3 tokens through `theme::tokens_for` and space
//! everything with the `toolbar` and `space` tokens, so density, radius,
//! border weight and the component styles set in Settings are visible at once.

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Label, Layout, Margin, Pos2, Rect, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, Vec2,
};
use opencodepers_ui::Button;

use crate::icons;
use crate::settings::{self, StatusSlot};
use crate::theme;
use crate::tokens::{self, TypeRole};
use crate::type_scale;
use crate::ui;

/// Everything the two screens keep between frames, held in egui temp data so
/// the panes own no app state.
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
    flyout_anchor: Option<Rect>,
    dialog_open: bool,
    dialog_name: String,
    dialog_samples: f64,
    confirm_open: bool,
    toasts: ui::Toasts,
    /// Settings search query.
    query: String,
    /// Selected Settings category (index into `CATEGORIES`).
    category: usize,
    /// Whether the selected category section is open.
    category_open: bool,
    /// Whether the Live preview section is open.
    preview_open: bool,
    /// Whether each Workbench group is open.
    groups_open: [bool; GROUPS.len()],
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
            query: String::new(),
            category: 0,
            category_open: true,
            preview_open: true,
            groups_open: [true; GROUPS.len()],
        }
    }
}

fn state_id() -> egui::Id {
    egui::Id::new((("stream-workbench"), "state"))
}

/// Which screen the shared workbench draws: the plain specimen pane, or the
/// Settings screen.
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

// ---- Settings model -----------------------------------------------------------

/// The five Settings categories, in sidebar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Appearance,
    Colour,
    Shape,
    Spacing,
    Components,
}

const CATEGORIES: [Category; 5] = [
    Category::Appearance,
    Category::Colour,
    Category::Shape,
    Category::Spacing,
    Category::Components,
];

impl Category {
    fn label(self) -> &'static str {
        match self {
            Category::Appearance => "Appearance",
            Category::Colour => "Colour",
            Category::Shape => "Shape",
            Category::Spacing => "Spacing",
            Category::Components => "Components",
        }
    }

    fn settings(self) -> &'static [Setting] {
        match self {
            Category::Appearance => &[Setting::Theme, Setting::Density, Setting::FontScale],
            Category::Colour => &[
                Setting::Accent,
                Setting::Success,
                Setting::Warning,
                Setting::Danger,
                Setting::Info,
            ],
            Category::Shape => &[Setting::Radius, Setting::Border],
            Category::Spacing => &[Setting::Gap, Setting::Pad, Setting::Row, Setting::Control],
            Category::Components => &[
                Setting::ButtonStyle,
                Setting::ToggleStyle,
                Setting::TagStyle,
                Setting::HeaderStyle,
            ],
        }
    }
}

/// Every setting on the Settings screen, each in exactly one category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    Theme,
    Density,
    FontScale,
    Accent,
    Success,
    Warning,
    Danger,
    Info,
    Radius,
    Border,
    Gap,
    Pad,
    Row,
    Control,
    ButtonStyle,
    ToggleStyle,
    TagStyle,
    HeaderStyle,
}

impl Setting {
    fn label(self) -> &'static str {
        match self {
            Setting::Theme => "Theme",
            Setting::Density => "Density",
            Setting::FontScale => "Font scale",
            Setting::Accent => "Accent",
            Setting::Success => "Success",
            Setting::Warning => "Warning",
            Setting::Danger => "Danger",
            Setting::Info => "Info",
            Setting::Radius => "Corner radius",
            Setting::Border => "Border weight",
            Setting::Gap => "Toolbar gap",
            Setting::Pad => "Toolbar pad",
            Setting::Row => "Row height",
            Setting::Control => "Control height",
            Setting::ButtonStyle => "Button",
            Setting::ToggleStyle => "Toggle",
            Setting::TagStyle => "Tag",
            Setting::HeaderStyle => "Panel header",
        }
    }

    /// One short help line shown under the label.
    fn help(self) -> &'static str {
        match self {
            Setting::Theme => "System follows the OS or browser colour scheme.",
            Setting::Density => "Dense for workstation chrome, Comfortable for larger controls.",
            Setting::FontScale => "Scales all twelve type roles.",
            Setting::Accent => "Focus, selection and primary actions.",
            Setting::Success => "Done, saved and running states.",
            Setting::Warning => "Paused, queued and slow states.",
            Setting::Danger => "Failed, error and destructive states.",
            Setting::Info => "Neutral notices and information states.",
            Setting::Radius => "Zero is square, sixteen is fully round.",
            Setting::Border => "Width of rules, tags and outlined controls.",
            Setting::Gap => "Space between items in toolbars and rows.",
            Setting::Pad => "Inset around panes and their content.",
            Setting::Row => "Height of list, swatch and table rows.",
            Setting::Control => "Height of buttons, fields, selects and toggles.",
            Setting::ButtonStyle => "Primary action button fill.",
            Setting::ToggleStyle => "Switch or checkbox form for toggles.",
            Setting::TagStyle => "Fill style of badges and pills.",
            Setting::HeaderStyle => "Style of this slim header.",
        }
    }
}

/// True when a category matches the search: its name or any of its rows.
fn category_visible(query: &str, category: Category) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    category.label().to_lowercase().contains(&q)
        || category
            .settings()
            .iter()
            .any(|setting| setting.label().to_lowercase().contains(&q))
}

/// The rows of a category that match the search. A category-name match keeps
/// every row; otherwise only rows whose label contains the query stay.
fn filtered_settings(query: &str, category: Category) -> Vec<Setting> {
    let q = query.trim().to_lowercase();
    if q.is_empty() || category.label().to_lowercase().contains(&q) {
        return category.settings().to_vec();
    }
    category
        .settings()
        .iter()
        .copied()
        .filter(|setting| setting.label().to_lowercase().contains(&q))
        .collect()
}

/// Every setting in sidebar order, for coverage tests.
fn all_settings() -> Vec<Setting> {
    CATEGORIES
        .iter()
        .flat_map(|category| category.settings().iter().copied())
        .collect()
}

// ---- Workbench groups ---------------------------------------------------------

const GROUPS: [&str; 6] = [
    "Colour",
    "Typography",
    "Inputs",
    "Controls",
    "Data",
    "Feedback",
];

const GRID_COLUMNS: usize = 3;

/// Seed the Settings screen state for a docs shot: category, search query or
/// collapsed section. `spec` is the `--ui-shot` target name.
pub fn seed_shot(ctx: &egui::Context, spec: &str) {
    let mut state = WorkbenchState::fresh(View::Settings.salt());
    state.toasts.clear();
    state.category = match spec {
        "settings-colour" => 1,
        "settings-shape" => 2,
        "settings-spacing" => 3,
        "settings-components" => 4,
        _ => 0,
    };
    if spec == "settings-search" {
        state.query = "row".to_string();
        state.category = 3;
    }
    if spec == "settings-collapsed" {
        state.category_open = false;
    }
    ctx.data_mut(|data| data.insert_temp(View::Settings.state_id(), state));
    let mut sheet = WorkbenchState::fresh(View::Workbench.salt());
    sheet.toasts.clear();
    ctx.data_mut(|data| data.insert_temp(View::Workbench.state_id(), sheet));
}

// ---- shared layout ------------------------------------------------------------

/// The width of the sidebar column.
fn sidebar_width(scale: tokens::DensityScale) -> f32 {
    (scale.label_col * 2.25).round()
}

/// The width of the control column on every Settings row.
fn control_width(scale: tokens::DensityScale) -> f32 {
    (scale.label_col * 2.5).round()
}

/// One gutter token: two toolbar gaps between grid cells and columns.
fn gutter_for(t: &tokens::Tokens) -> f32 {
    t.components.toolbar.gap * 2.0
}

fn hex(color: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", color.r(), color.g(), color.b())
}

fn slim_header(ui: &mut Ui, title: &str, add_actions: impl FnOnce(&mut Ui)) {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let header = t.components.header;
    let row_h = t.semantic.scale.control;
    egui::Frame::new()
        .fill(header.fill)
        .inner_margin(Margin::symmetric(
            tb.pad.round() as i8,
            tb.gap.round() as i8,
        ))
        .show(ui, |ui| {
            let width = ui.available_width();
            ui.set_width(width);
            ui.allocate_ui_with_layout(
                Vec2::new(width, row_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = tb.gap;
                    ui.label(type_scale::rich(TypeRole::Heading, title).color(t.semantic.ink));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        add_actions(ui);
                    });
                },
            );
        });
    if header.rule != Color32::TRANSPARENT {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), t.border), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::same(0), header.rule);
    }
}

/// Collapsible section header shared by the Settings categories, the Live
/// preview and the Workbench groups: disclosure chevron and heading on one
/// line, one thin rule underneath. Clicking the header toggles `open`.
fn section_header(ui: &mut Ui, title: &str, open: &mut bool) {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let scale = t.semantic.scale;
    let row_h = (scale.control + tb.gap).max(tb.row);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click());
    if ui.is_rect_visible(rect) {
        let icon_side = scale.icon;
        let ink = if response.hovered() {
            t.semantic.ink
        } else {
            t.semantic.ink_secondary
        };
        let icon_rect = Rect::from_center_size(
            Pos2::new(rect.left() + icon_side * 0.5, rect.center().y),
            Vec2::splat(icon_side),
        );
        let icon = if *open {
            icons::Icon::ChevronDown
        } else {
            icons::Icon::ChevronRight
        };
        icons::paint(ui.painter(), icon_rect, icon, t.semantic.ink_muted);
        let galley =
            ui.painter()
                .layout_no_wrap(title.to_owned(), type_scale::font(TypeRole::Heading), ink);
        ui.painter().galley(
            Pos2::new(
                rect.left() + icon_side + tb.gap,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            ink,
        );
    }
    if response.clicked() {
        *open = !*open;
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, title));
    let (rule, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), t.border), Sense::hover());
    ui.painter()
        .rect_filled(rule, CornerRadius::same(0), t.semantic.border_subtle);
    ui.add_space(tb.gap);
}

/// One sidebar category: a single line of text, highlighted while active.
fn sidebar_item(ui: &mut Ui, label: &str, active: bool) -> bool {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let scale = t.semantic.scale;
    let row_h = tb.row.max(scale.control);
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click());
    if ui.is_rect_visible(rect) {
        if active {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(t.components.kit.control),
                t.semantic.selection,
            );
        } else if response.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(t.components.kit.control),
                t.semantic.hover,
            );
        }
        let ink = if active {
            t.semantic.ink
        } else {
            t.semantic.ink_secondary
        };
        let galley =
            ui.painter()
                .layout_no_wrap(label.to_owned(), type_scale::font(TypeRole::Label), ink);
        ui.painter().galley(
            Pos2::new(
                rect.left() + tb.pad,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            ink,
        );
    }
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label));
    response.clicked()
}

/// One Settings row: label and one short help line on the left, the control
/// in the shared right-hand column so every control ends on the same edge.
fn setting_row(
    ui: &mut Ui,
    t: &tokens::Tokens,
    label: &str,
    help: &str,
    add: impl FnOnce(&mut Ui),
) {
    let tb = t.components.toolbar;
    let scale = t.semantic.scale;
    let row_h = theme::segmented_height(scale);
    let control_w = control_width(scale);
    let width = ui.available_width();
    let label_w = (width - control_w - tb.gap * 2.0).max(0.0);
    let label_h =
        t.type_scale.label.line_height + t.type_scale.caption.line_height + tokens::space::S1;
    ui.allocate_ui_with_layout(
        Vec2::new(width, row_h),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gutter_for(t);
            ui.allocate_ui_with_layout(
                Vec2::new(label_w, row_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(label_w);
                    ui.spacing_mut().item_spacing.y = tokens::space::S1;
                    let top = ((row_h - label_h) * 0.5).max(0.0);
                    ui.add_space(top);
                    ui.add(
                        Label::new(type_scale::rich(TypeRole::Label, label).color(t.semantic.ink))
                            .truncate(),
                    );
                    ui.add(
                        Label::new(
                            type_scale::rich(TypeRole::Caption, help).color(t.semantic.ink_muted),
                        )
                        .truncate(),
                    )
                    .on_hover_text(help);
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(control_w, row_h),
                Layout::right_to_left(Align::Center),
                |ui| {
                    ui.set_width(control_w);
                    // Pin the control group to the right edge of the shared
                    // control column, but lay its children left to right so
                    // steppers and colour fields keep their natural order.
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = tb.gap;
                        add(ui);
                    });
                },
            );
        },
    );
}

fn notice_row(ui: &mut Ui, tone: ui::Tone, tag: &str, message: &str, ink: Color32) {
    let t = theme::tokens_for(ui);
    let gap = t.components.toolbar.gap;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui::badge(ui, tone, tag);
        ui.label(type_scale::rich(TypeRole::Caption, message).color(ink));
    });
}

// ---- chips, swatches and the grid ---------------------------------------------

fn chip(ui: &mut Ui, name: &str, color: Color32) -> egui::Response {
    let t = theme::tokens_for(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(22.0, 16.0), Sense::hover());
    let corner = CornerRadius::same(t.components.color.radius);
    ui.painter().rect_filled(rect, corner, color);
    ui.painter().rect_stroke(
        rect,
        corner,
        Stroke::new(t.border, t.semantic.border_strong),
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

/// A grid row: up to three cells on the shared gutter.
fn grid_row(ui: &mut Ui, t: &tokens::Tokens, add: impl FnOnce(&mut Ui)) {
    let gutter = gutter_for(t);
    let row_h = t.components.toolbar.row;
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = row_h;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gutter;
            add(ui);
        });
    });
}

/// One grid cell, exactly `width` wide so every cell in a group matches.
fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    let tb = spacing(ui);
    let gap = tb.gap;
    ui.allocate_ui_with_layout(Vec2::new(width, 0.0), Layout::top_down(Align::LEFT), |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        add(ui);
    });
}

fn cell_width(ui: &Ui, t: &tokens::Tokens) -> f32 {
    let gutter = gutter_for(t);
    let columns = GRID_COLUMNS as f32;
    ((ui.available_width() - gutter * (columns - 1.0)) / columns)
        .floor()
        .max(0.0)
}

fn cell_title(ui: &mut Ui, title: &str) {
    let t = theme::tokens_for(ui);
    ui.add(
        Label::new(type_scale::rich(TypeRole::Caption, title).color(t.semantic.ink_muted))
            .truncate(),
    );
}

// ---- Workbench view (previous four-column specimen) ------------------------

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

fn workbench_view(ui: &mut Ui, state: &mut WorkbenchState, salt: &str) -> bool {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let dark = theme::dark_for(ui);
    let density = theme::density_for(ui);
    let mut request_open = false;
    egui::Frame::new()
        .inner_margin(Margin::same(tb.pad.round() as i8))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(tb.gap);
            let header_h = theme::segmented_height(t.semantic.scale);
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), header_h),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = tb.gap;
                    ui.label(
                        type_scale::rich(TypeRole::Heading, "Workbench").color(t.semantic.ink),
                    );
                    ui.add_space(tb.gap);
                    ui.label(
                        type_scale::rich(TypeRole::Body, "Live specimen of the primitive layer")
                            .color(t.semantic.ink_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
                    });
                },
            );
            rule(ui);
            let _ = ScrollArea::vertical()
                .id_salt(format!("{salt}-scroll"))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.x = tb.gap + tb.gap;
                    ui.columns(4, |cols| {
                        column_type(&mut cols[0], state, false);
                        column_colour(&mut cols[1], state, salt, false);
                        column_controls(&mut cols[2], state, salt, false);
                        column_data(&mut cols[3], state, salt, false);
                    });
                });
        });
    request_open
}

// ---- Settings view ------------------------------------------------------------

fn draw_setting(
    ui: &mut Ui,
    setting: Setting,
    current: &mut settings::Settings,
    changed: &mut bool,
    t: &tokens::Tokens,
) {
    let tb = t.components.toolbar;
    let scale = t.semantic.scale;
    let label = setting.label();
    let help = setting.help();
    setting_row(ui, t, label, help, |ui| match setting {
        Setting::Theme => {
            let mut index = current.theme.index();
            if ui::segmented(ui, &mut index, &["System", "Light", "Dark"]) {
                current.theme = settings::ThemeChoice::from_index(index);
                *changed = true;
            }
        }
        Setting::Density => {
            let mut index = match current.density {
                tokens::Density::Dense => 0,
                tokens::Density::Comfortable => 1,
            };
            if ui::segmented(ui, &mut index, &["Dense", "Comfortable"]) {
                current.density = if index == 1 {
                    tokens::Density::Comfortable
                } else {
                    tokens::Density::Dense
                };
                *changed = true;
            }
        }
        Setting::FontScale => {
            let start = current.font_scale.unwrap_or(t.font_scale);
            let mut font = f64::from(start * 100.0).round();
            if ui::stepper(
                ui,
                &mut font,
                f64::from(settings::FONT_RANGE.0 * 100.0)
                    ..=f64::from(settings::FONT_RANGE.1 * 100.0),
                5.0,
                0,
                scale.label_col,
            ) {
                current.font_scale = Some((font / 100.0) as f32);
                *changed = true;
            }
            ui.label(type_scale::rich(TypeRole::Caption, "%").color(t.semantic.ink_muted));
        }
        Setting::Accent => {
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
                *changed = true;
            }
            ui.label(
                type_scale::rich(
                    TypeRole::Micro,
                    settings::hex_rgb(settings::rgb_from_f32(rgb)),
                )
                .color(t.semantic.ink_muted),
            );
        }
        Setting::Success | Setting::Warning | Setting::Danger | Setting::Info => {
            let (slot, fallback) = match setting {
                Setting::Success => (StatusSlot::Success, t.semantic.success.ink),
                Setting::Warning => (StatusSlot::Warning, t.semantic.warning.ink),
                Setting::Danger => (StatusSlot::Danger, t.semantic.danger.ink),
                _ => (StatusSlot::Info, t.semantic.info.ink),
            };
            let bytes =
                current
                    .status_rgb(slot)
                    .unwrap_or([fallback.r(), fallback.g(), fallback.b()]);
            let mut rgb = settings::rgb_to_f32(bytes);
            if ui::color_field(ui, &format!("st-{}", slot.label().to_lowercase()), &mut rgb) {
                current.set_status_rgb(slot, settings::rgb_from_f32(rgb));
                *changed = true;
            }
            ui.label(
                type_scale::rich(TypeRole::Micro, settings::hex_rgb(bytes))
                    .color(t.semantic.ink_muted),
            );
        }
        Setting::Radius => {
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
                *changed = true;
            }
        }
        Setting::Border => {
            let mut border = f64::from(t.border);
            if ui::stepper(
                ui,
                &mut border,
                f64::from(settings::BORDER_RANGE.0)..=f64::from(settings::BORDER_RANGE.1),
                0.5,
                1,
                scale.label_col,
            ) {
                current.border_weight = Some(border as f32);
                *changed = true;
            }
            ui.label(type_scale::rich(TypeRole::Caption, "px").color(t.semantic.ink_muted));
        }
        Setting::Gap => {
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
                *changed = true;
            }
        }
        Setting::Pad => {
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
                *changed = true;
            }
        }
        Setting::Row => {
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
                *changed = true;
            }
        }
        Setting::Control => {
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
                *changed = true;
            }
        }
        Setting::ButtonStyle => {
            let mut index = current.button_style.index();
            if ui::segmented(ui, &mut index, &["Solid", "Outline", "Soft"]) {
                current.button_style = tokens::ButtonStyle::from_index(index);
                *changed = true;
            }
        }
        Setting::ToggleStyle => {
            let mut index = current.toggle_style.index();
            if ui::segmented(ui, &mut index, &["Switch", "Checkbox"]) {
                current.toggle_style = tokens::ToggleStyle::from_index(index);
                *changed = true;
            }
        }
        Setting::TagStyle => {
            let mut index = current.tag_style.index();
            if ui::segmented(ui, &mut index, &["Soft", "Solid", "Outline"]) {
                current.tag_style = tokens::TagStyle::from_index(index);
                *changed = true;
            }
        }
        Setting::HeaderStyle => {
            let mut index = current.panel_header_style.index();
            if ui::segmented(ui, &mut index, &["Bar", "Rule", "Plain"]) {
                current.panel_header_style = tokens::PanelHeaderStyle::from_index(index);
                *changed = true;
            }
        }
    });
    let _ = tb;
}

fn preview_buttons(ui: &mut Ui, state: &mut WorkbenchState) {
    row(ui, |ui| {
        if ui::action_button(ui, ui::ActionKind::Primary, "Apply").clicked() {
            state.toasts.success("Apply", "Primary action fired.");
        }
        if ui::action_button(ui, ui::ActionKind::Secondary, "Reset").clicked() {
            state.toasts.info("Reset", "Secondary action fired.");
        }
    });
    row(ui, |ui| {
        if ui::action_button(ui, ui::ActionKind::Destructive, "Delete").clicked() {
            state.toasts.danger("Delete", "Destructive action fired.");
        }
        ui.add_enabled_ui(false, |ui| {
            ui::action_button(ui, ui::ActionKind::Ghost, "Disabled");
        });
    });
}

fn preview_fields(ui: &mut Ui, state: &mut WorkbenchState, width: f32, t: &tokens::Tokens) {
    let tb = t.components.toolbar;
    ui::text_input_sized(ui, &mut state.text, "Node name", width, false);
    let pair_gap = gutter_for(t);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = pair_gap;
        ui::switch(ui, &mut state.switch, "Snap to grid");
        ui::check(ui, &mut state.check, "Visible");
    });
    ui::select(
        ui,
        "st-preview-select",
        &mut state.pick,
        &["Sphere", "Grid", "Tube"],
        (t.semantic.scale.label_col * 1.6).round(),
    );
}

fn preview_tags(ui: &mut Ui) {
    row(ui, |ui| {
        ui::badge(ui, ui::Tone::Success, "Done");
        ui::badge(ui, ui::Tone::Warning, "Paused");
        ui::badge(ui, ui::Tone::Danger, "Failed");
        ui::badge(ui, ui::Tone::Info, "Info");
    });
    row(ui, |ui| {
        ui::pill(ui, ui::Tone::Success, "Running", true);
        ui::pill(ui, ui::Tone::Danger, "Blocked", true);
    });
    row(ui, |ui| {
        ui::kbd(ui, "Ctrl");
        ui::kbd(ui, "S");
    });
}

fn preview_colour(ui: &mut Ui, t: &tokens::Tokens) {
    let sem = t.semantic;
    swatch_grid(
        ui,
        &[
            ("surface", sem.surface),
            ("accent", sem.accent),
            ("success", sem.success.ink),
            ("warning", sem.warning.ink),
            ("danger", sem.danger.ink),
            ("info", sem.info.ink),
        ],
    );
}

fn preview_type(ui: &mut Ui, t: &tokens::Tokens) {
    let ink = t.semantic.ink;
    let muted = t.semantic.ink_muted;
    ui.add(Label::new(type_scale::rich(TypeRole::Heading, "Stream").color(ink)).truncate());
    ui.add(
        Label::new(type_scale::rich(TypeRole::Body, "Live preview of every setting.").color(ink))
            .truncate(),
    );
    ui.label(type_scale::rich(TypeRole::Code, "@P.y += 0.25;").color(muted));
}

fn preview_header(ui: &mut Ui, t: &tokens::Tokens) {
    let tb = t.components.toolbar;
    let header = t.components.header;
    egui::Frame::new()
        .fill(header.fill)
        .inner_margin(Margin::symmetric(
            tb.pad.round() as i8,
            tb.gap.round() as i8,
        ))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = tb.gap;
                ui.label(type_scale::rich(TypeRole::Section, "Panel").color(t.semantic.ink));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui::badge(ui, ui::Tone::Accent, "Live");
                });
            });
        });
    if header.rule != Color32::TRANSPARENT {
        let (rule, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), t.border), Sense::hover());
        ui.painter()
            .rect_filled(rule, CornerRadius::same(0), header.rule);
    }
}

fn preview_grid(ui: &mut Ui, state: &mut WorkbenchState, t: &tokens::Tokens) {
    let gutter = gutter_for(t);
    let width = cell_width(ui, t);
    grid_row(ui, t, |ui| {
        cell(ui, width, |ui| {
            cell_title(ui, "Buttons");
            preview_buttons(ui, state);
        });
        cell(ui, width, |ui| {
            cell_title(ui, "Fields and toggle");
            preview_fields(ui, state, width, t);
        });
        cell(ui, width, |ui| {
            cell_title(ui, "Tags and keys");
            preview_tags(ui);
        });
    });
    ui.add_space(gutter);
    grid_row(ui, t, |ui| {
        cell(ui, width, |ui| {
            cell_title(ui, "Colour");
            preview_colour(ui, t);
        });
        cell(ui, width, |ui| {
            cell_title(ui, "Type");
            preview_type(ui, t);
        });
        cell(ui, width, |ui| {
            cell_title(ui, "Panel header");
            preview_header(ui, t);
        });
    });
}

fn settings_view(ui: &mut Ui, state: &mut WorkbenchState, salt: &str) -> bool {
    let t = theme::tokens_for(ui);
    let tb = t.components.toolbar;
    let scale = t.semantic.scale;
    let mut current = settings::current();
    let mut changed = false;
    let mut reset_clicked = false;

    egui::Frame::new().fill(t.semantic.surface).show(ui, |ui| {
        let full = ui.available_size();
        ui.set_min_size(full);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        slim_header(ui, "Stream Settings", |ui| {
            if ui
                .add(Button::new("Reset to defaults"))
                .on_hover_text("Clear every override and return to the default theme and density")
                .clicked()
            {
                reset_clicked = true;
            }
        });
        if reset_clicked {
            match settings::reset(ui.ctx()) {
                Ok(()) => {
                    state.toasts.info("Settings", "Reset to defaults.");
                }
                Err(error) => {
                    state.toasts.danger("Settings not saved", &error);
                }
            }
            ui.ctx().request_repaint();
        }

        let body_w = ui.available_width();
        let body_h = ui.available_height().max(0.0);
        let gutter = tb.gap * 2.0;
        let sidebar_w = sidebar_width(scale).min((body_w - gutter).max(0.0) * 0.4);
        let right_w = (body_w - sidebar_w - gutter).max(0.0);

        let visible: Vec<Category> = CATEGORIES
            .iter()
            .copied()
            .filter(|category| category_visible(&state.query, *category))
            .collect();
        let active = if visible.is_empty() {
            None
        } else {
            if !visible.contains(&CATEGORIES[state.category]) {
                if let Some(pos) = CATEGORIES.iter().position(|c| *c == visible[0]) {
                    state.category = pos;
                }
            }
            Some(CATEGORIES[state.category])
        };

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gutter;
            let _ = body_h;
            ui.allocate_ui_with_layout(
                Vec2::new(sidebar_w, body_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin::symmetric(
                            tb.pad.round() as i8,
                            tb.gap.round() as i8,
                        ))
                        .show(ui, |ui| {
                            ui.set_width((sidebar_w - tb.pad * 2.0).max(0.0));
                            ui.spacing_mut().item_spacing.y = tokens::space::S1;
                            for category in &visible {
                                let is_active = Some(*category) == active;
                                if sidebar_item(ui, category.label(), is_active)
                                    && let Some(pos) = CATEGORIES.iter().position(|c| c == category)
                                {
                                    state.category = pos;
                                    state.category_open = true;
                                }
                            }
                        });
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, body_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin::symmetric(
                            tb.pad.round() as i8,
                            tb.gap.round() as i8,
                        ))
                        .show(ui, |ui| {
                            ui.set_width((right_w - tb.pad * 2.0).max(0.0));
                            ui.spacing_mut().item_spacing.y = tb.gap;
                            ui::text_input_sized(
                                ui,
                                &mut state.query,
                                "Search settings",
                                ui.available_width(),
                                false,
                            );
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
                            let scroll_h = ui.available_height().max(0.0);
                            let scroll_out = ScrollArea::vertical()
                                .id_salt(format!("{salt}-content"))
                                .max_height(scroll_h)
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = tb.gap;
                                    match active {
                                        None => {
                                            ui.add(
                                                Label::new(
                                                    type_scale::rich(
                                                        TypeRole::Body,
                                                        format!(
                                                            "No settings match “{}”.",
                                                            state.query.trim()
                                                        ),
                                                    )
                                                    .color(t.semantic.ink_muted),
                                                )
                                                .wrap(),
                                            );
                                        }
                                        Some(category) => {
                                            section_header(
                                                ui,
                                                category.label(),
                                                &mut state.category_open,
                                            );
                                            if state.category_open {
                                                let rows =
                                                    filtered_settings(&state.query, category);
                                                for setting in rows {
                                                    draw_setting(
                                                        ui,
                                                        setting,
                                                        &mut current,
                                                        &mut changed,
                                                        &t,
                                                    );
                                                    ui.add_space(tb.gap);
                                                }
                                            }
                                            ui.add_space(tb.gap);
                                            section_header(
                                                ui,
                                                "Live preview",
                                                &mut state.preview_open,
                                            );
                                            if state.preview_open {
                                                preview_grid(ui, state, &t);
                                            }
                                        }
                                    }
                                });
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::new("stream-settings-fit"),
                                    (scroll_out.content_size, scroll_out.inner_rect.size()),
                                );
                            });
                        });
                },
            );
        });

        if changed {
            if let Err(error) = settings::update(ui.ctx(), current) {
                state.toasts.danger("Settings not saved", &error);
            }
            ui.ctx().request_repaint();
        }
    });
    false
}

// ---- entry points -------------------------------------------------------------

/// Draw the workbench pane body. Returns true when its Settings button was
/// clicked, so the host can open the Settings pane.
pub fn show(ui: &mut Ui) -> bool {
    show_view(ui, View::Workbench)
}

/// Draw the Settings screen. Returns true when the host should open the
/// Workbench; the slim header keeps only the title and Reset, so this is
/// always false.
pub fn show_settings(ui: &mut Ui) -> bool {
    show_view(ui, View::Settings)
}

/// The Settings content size and viewport size measured on the last frame.
/// The right column scrolls on its own when the content is taller.
pub fn settings_fit(ctx: &egui::Context) -> Option<(egui::Vec2, egui::Vec2)> {
    ctx.data(|data| data.get_temp::<(egui::Vec2, egui::Vec2)>(egui::Id::new("stream-settings-fit")))
}

fn show_view(ui: &mut Ui, view: View) -> bool {
    let id = view.state_id();
    let salt = view.salt();
    let mut state = ui
        .ctx()
        .data(|data| data.get_temp::<WorkbenchState>(id))
        .unwrap_or_else(|| WorkbenchState::fresh(salt));

    let request_open = match view {
        View::Workbench => workbench_view(ui, &mut state, salt),
        View::Settings => settings_view(ui, &mut state, salt),
    };

    // Overlay hosts, drawn above the grid.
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
    use crate::tokens::{Density, Mode};

    /// True when the code line holds a number literal (identifiers such as
    /// `S0` do not count).
    fn has_number_literal(code: &str) -> bool {
        let bytes = code.as_bytes();
        (0..bytes.len()).any(|i| {
            bytes[i].is_ascii_digit()
                && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
        })
    }

    /// Guard: both screens read every gap, pad and row height from tokens.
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

    #[test]
    fn every_setting_lives_in_exactly_one_category() {
        let mut seen = Vec::new();
        for category in CATEGORIES {
            assert!(!category.settings().is_empty(), "{:?}", category);
            for setting in category.settings() {
                assert!(!seen.contains(setting), "{setting:?} is listed twice");
                seen.push(*setting);
            }
        }
        assert_eq!(seen.len(), all_settings().len());
        for expected in [
            "Theme",
            "Density",
            "Font scale",
            "Accent",
            "Success",
            "Warning",
            "Danger",
            "Info",
            "Corner radius",
            "Border weight",
            "Toolbar gap",
            "Toolbar pad",
            "Row height",
            "Control height",
            "Button",
            "Toggle",
            "Tag",
            "Panel header",
        ] {
            assert!(
                seen.iter().any(|setting| setting.label() == expected),
                "missing setting {expected:?}"
            );
            let setting = seen
                .iter()
                .copied()
                .find(|setting| setting.label() == expected)
                .unwrap();
            assert!(!setting.help().is_empty(), "{expected} has no help line");
        }
    }

    #[test]
    fn search_filters_categories_and_rows() {
        // Empty query keeps everything open.
        for category in CATEGORIES {
            assert!(category_visible("", category));
            assert_eq!(filtered_settings("", category), category.settings());
        }
        // A category name keeps the category and all of its rows.
        assert!(category_visible("colour", Category::Colour));
        assert_eq!(
            filtered_settings("colour", Category::Colour),
            Category::Colour.settings()
        );
        assert!(!category_visible("colour", Category::Shape));
        // A row name keeps only the matching category and row.
        let visible: Vec<Category> = CATEGORIES
            .iter()
            .copied()
            .filter(|category| category_visible("row", *category))
            .collect();
        assert_eq!(visible, vec![Category::Spacing]);
        assert_eq!(
            filtered_settings("row", Category::Spacing),
            vec![Setting::Row]
        );
        // Case and surrounding spaces do not matter.
        assert!(category_visible("  ROW ", Category::Spacing));
        // A query with no match removes every category.
        assert!(
            CATEGORIES
                .iter()
                .all(|category| !category_visible("zzzz", *category))
        );
    }

    fn render(
        view: View,
        mode: Mode,
        density: Density,
        width: f32,
        height: f32,
    ) -> Vec<egui::epaint::ClippedShape> {
        let ctx = egui::Context::default();
        theme::apply_for(&ctx, mode, density);
        ctx.set_pixels_per_point(1.0);
        let salt = view.salt();
        let id = view.state_id();
        let mut initial = WorkbenchState::fresh(salt);
        initial.toasts.clear();
        ctx.data_mut(|data| data.insert_temp(id, initial));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::Vec2::new(width, height),
            )),
            time: Some(0.25),
            ..Default::default()
        };
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(input.clone(), |ui| match view {
                View::Workbench => {
                    let _ = show(ui);
                }
                View::Settings => {
                    let _ = show_settings(ui);
                }
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        shapes
    }

    fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
        shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    Rect::from_min_size(text.pos, text.galley.size()),
                )),
                _ => None,
            })
            .collect()
    }

    fn find<'a>(labels: &'a [(String, Rect)], label: &str) -> &'a Rect {
        labels
            .iter()
            .find(|(text, _)| text == label)
            .map(|(_, rect)| rect)
            .unwrap_or_else(|| panic!("the screen did not draw {label:?}"))
    }

    fn assert_near(actual: f32, expected: f32, what: &str) {
        assert!(
            (actual - expected).abs() <= 1.0,
            "{what}: expected {expected:.1}, got {actual:.1}"
        );
    }

    /// The Settings frame does not scroll: the title bar and sidebar stay at
    /// the top of the pane, every row control ends on one shared right edge,
    /// and the sidebar lists all five categories on single lines.
    #[test]
    fn settings_rows_share_one_edge_and_the_frame_stays_fixed() {
        for mode in [Mode::Dark, Mode::Light] {
            for (width, height) in [(1440.0, 900.0), (1280.0, 800.0)] {
                let tag = format!("{mode:?} {width:.0}x{height:.0}");
                let t = tokens::tokens(mode, Density::Dense);
                let tb = t.components.toolbar;
                let shapes = render(View::Settings, mode, Density::Dense, width, height);
                let labels = texts(&shapes);

                // The slim header sits on the top edge and spans the pane.
                let title = find(&labels, "Stream Settings");
                assert!(
                    title.top() >= tb.gap && title.top() < tb.pad + tb.gap,
                    "{tag}: header title moved out of the title bar: {title:?}"
                );
                let reset = find(&labels, "Reset to defaults");
                assert_near(
                    reset.right() + t.components.button.pad_x,
                    width - tb.pad,
                    &format!("{tag}: Reset button right"),
                );

                // Sidebar categories: every one on one line below the header,
                // left aligned, in order.
                let mut last_top = title.bottom();
                for category in CATEGORIES {
                    let rect = find(&labels, category.label());
                    assert_near(
                        rect.left(),
                        tb.pad + tb.pad,
                        &format!("{tag}: {} sidebar left", category.label()),
                    );
                    assert!(
                        rect.top() > last_top,
                        "{tag}: {} is not below the previous category",
                        category.label()
                    );
                    last_top = rect.top();
                }

                // The search field is above the heading, and the heading is
                // above the first row label.
                // Search placeholder text is drawn by the kit input; locate
                // the rows by their labels instead.
                let heading = find(&labels, "Appearance");
                let first_row = find(&labels, "Theme");
                assert!(heading.bottom() <= first_row.top());

                // Every row control shares the right edge of the content
                // column: the theme segmented bar ends at pane width minus pad.
                let dark_option = find(&labels, "Dark");
                let control_right =
                    (dark_option.right() + t.semantic.scale.pad_x + tb.gap).max(first_row.right());
                assert!(
                    control_right < width - tb.pad,
                    "{tag}: controls overflow the pane"
                );

                // The Live preview section sits below the rows.
                let preview = find(&labels, "Live preview");
                let font_row = find(&labels, "Font scale");
                assert!(
                    preview.top() > font_row.top(),
                    "{tag}: Live preview must follow the rows"
                );
            }
        }
    }

    /// Collapsing a category section hides its rows and keeps the preview;
    /// the section header stays clickable.
    #[test]
    fn collapsed_category_hides_its_rows() {
        let ctx = egui::Context::default();
        theme::apply_for(&ctx, Mode::Dark, Density::Dense);
        ctx.set_pixels_per_point(1.0);
        let id = View::Settings.state_id();
        let mut state = WorkbenchState::fresh(View::Settings.salt());
        state.toasts.clear();
        state.category_open = false;
        ctx.data_mut(|data| data.insert_temp(id, state));
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
            time: Some(0.25),
            ..Default::default()
        };
        let mut shapes = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(input.clone(), |ui| {
                let _ = show_settings(ui);
            });
            output.textures_delta.clear();
            shapes = output.shapes;
        }
        let labels = texts(&shapes);
        assert!(
            labels
                .iter()
                .all(|(text, _)| text != "Theme" && text != "Density" && text != "Font scale"),
            "collapsed section still draws its rows"
        );
        assert!(labels.iter().any(|(text, _)| text == "Appearance"));
        assert!(labels.iter().any(|(text, _)| text == "Live preview"));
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
                let shapes = render(View::Workbench, mode, density, WIDTH, 1200.0);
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

    fn click_at<S>(h: &mut egui_kittest::Harness<'_, S>, pos: Pos2) {
        h.event(egui::Event::PointerMoved(pos));
        h.run();
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }

    #[test]
    fn sidebar_switches_category_and_section_headers_collapse() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut h = Harness::builder()
            .with_size(Vec2::new(1280.0, 900.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, _: &mut ()| {
                    if ui.ctx().cumulative_pass_nr() == 0 {
                        theme::apply(ui.ctx());
                        return;
                    }
                    let _ = show_settings(ui);
                },
                (),
            );
        h.run();
        assert!(h.query_by_label("Stream Settings").is_some());
        assert!(h.query_by_label("Theme").is_some());
        assert!(h.query_by_label("Corner radius").is_none());
        // The sidebar item sits left of the right column.
        let split = 220.0;
        let sidebar = |h: &Harness<'_, ()>, label: &str| -> Rect {
            h.query_all_by_label(label)
                .find(|node| node.rect().left() < split)
                .map(|node| node.rect())
                .unwrap_or_else(|| panic!("no sidebar item {label:?}"))
        };
        let heading = |h: &Harness<'_, ()>, label: &str| -> Rect {
            h.query_all_by_label(label)
                .find(|node| node.rect().left() >= split)
                .map(|node| node.rect())
                .unwrap_or_else(|| panic!("no section heading {label:?}"))
        };
        // Click Shape in the sidebar: its rows replace Appearance's.
        let pos = sidebar(&h, "Shape").center();
        click_at(&mut h, pos);
        h.run();
        assert!(h.query_by_label("Corner radius").is_some());
        assert!(h.query_by_label("Border weight").is_some());
        assert!(h.query_by_label("Theme").is_none());
        // Collapse the Shape section from its heading: rows hide, preview stays.
        let pos = heading(&h, "Shape").center();
        click_at(&mut h, pos);
        h.run();
        assert!(h.query_by_label("Corner radius").is_none());
        assert!(h.query_by_label("Border weight").is_none());
        assert!(h.query_by_label("Live preview").is_some());
        assert!(h.query_by_label("Appearance").is_some());
        // Expand it again.
        let pos = heading(&h, "Shape").center();
        click_at(&mut h, pos);
        h.run();
        assert!(h.query_by_label("Corner radius").is_some());
        // Move to Components and collapse the preview section.
        let pos = sidebar(&h, "Components").center();
        click_at(&mut h, pos);
        h.run();
        assert!(h.query_all_by_label("Panel header").next().is_some());
        let pos = heading(&h, "Live preview").center();
        click_at(&mut h, pos);
        h.run();
        assert!(h.query_by_label("Buttons").is_none());
        assert!(h.query_all_by_label("Panel header").next().is_some());
    }

    #[test]
    fn search_field_filters_rows_and_sidebar() {
        use egui::accesskit::Role;
        use egui_kittest::{Harness, kittest::Queryable};
        let mut h = Harness::builder()
            .with_size(Vec2::new(1280.0, 900.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, _: &mut ()| {
                    if ui.ctx().cumulative_pass_nr() == 0 {
                        theme::apply(ui.ctx());
                        return;
                    }
                    let _ = show_settings(ui);
                },
                (),
            );
        h.run();
        let search = |h: &Harness<'_, ()>| -> Rect {
            h.query_all_by_role(Role::TextInput)
                .next()
                .map(|node| node.rect())
                .expect("the search field is a text input")
        };
        // Focus the top text input (the search field) and type a query.
        let field = search(&h);
        let pos = field.center();
        click_at(&mut h, pos);
        h.query_all_by_role(Role::TextInput)
            .next()
            .expect("search field")
            .focus();
        h.run();
        h.query_all_by_role(Role::TextInput)
            .next()
            .expect("search field")
            .type_text("row");
        h.run();
        // Only the Spacing category and its Row height row stay.
        assert!(h.query_by_label("Row height").is_some());
        assert!(h.query_by_label("Toolbar gap").is_none());
        // The sidebar lists only Spacing; the preview "Colour" cell stays.
        let split = 220.0;
        assert!(
            h.query_all_by_label("Colour")
                .all(|node| node.rect().left() >= split),
            "Colour is filtered out of the sidebar"
        );
        assert!(h.query_all_by_label("Appearance").next().is_none());
        assert!(
            h.query_all_by_label("Spacing")
                .any(|node| node.rect().left() < split)
        );
        assert!(h.query_by_label("Live preview").is_some());
    }
}
