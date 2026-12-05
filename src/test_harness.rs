//! Shared headless egui drivers for the shelf and network gesture tests.
//!
//! These run the real widgets without a GPU. Keep the UI shims in `app.rs`,
//! `shelf.rs` and `network.rs` thin so these helpers exercise the same code as
//! the running application.

#![cfg(test)]

use crate::app::ShelfRow;
use crate::graph::{Graph, NodeId};
use crate::network::NetworkEditor;
use crate::shelf::ShelfTool;

const SCREEN: [f32; 2] = [900.0, 600.0];
const DRAG_DISTANCE: f32 = 40.0;

pub fn context() -> egui::Context {
    let ctx = egui::Context::default();
    crate::theme::apply(&ctx);
    ctx
}

pub fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

pub(crate) fn raw_input(time: f64, events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(SCREEN[0], SCREEN[1]),
        )),
        time: Some(time),
        events,
        ..Default::default()
    }
}

fn shelf_row_frame_with_context(
    ctx: &egui::Context,
    tools: &[ShelfTool],
    context: Option<usize>,
    time: f64,
    events: Vec<egui::Event>,
) -> ShelfRow {
    let mut row = None;
    let mut output = ctx.run_ui(raw_input(time, events), |ui| {
        let available = ui.available_width();
        // Match the label-width choice in App::shelf_tools.
        let max_label_width = if available > 1480.0 { 80.0 } else { 54.0 };
        row = Some(crate::app::shelf_tool_row(
            ui,
            tools,
            context,
            available,
            max_label_width,
        ));
    });
    output.textures_delta.clear();
    row.expect("shelf row")
}

/// Drive the real primary shelf row, including its horizontal `ScrollArea`.
pub fn shelf_row_frame(
    ctx: &egui::Context,
    tools: &[ShelfTool],
    time: f64,
    events: Vec<egui::Event>,
) -> ShelfRow {
    shelf_row_frame_with_context(ctx, tools, None, time, events)
}

/// Drive the real context shelf row, including its context notice header.
pub fn context_shelf_row_frame(
    ctx: &egui::Context,
    tools: &[ShelfTool],
    context: usize,
    time: f64,
    events: Vec<egui::Event>,
) -> ShelfRow {
    shelf_row_frame_with_context(ctx, tools, Some(context), time, events)
}

pub fn cell_rect(row: &ShelfRow, tool: ShelfTool) -> egui::Rect {
    row.rects
        .iter()
        .find(|(candidate, _)| *candidate == tool)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("{} cell has no rectangle", tool.label))
}

/// Click one real shelf cell and return the release-frame row.
pub fn click_cell(
    ctx: &egui::Context,
    tools: &[ShelfTool],
    tool: ShelfTool,
    start: f64,
) -> ShelfRow {
    let row = shelf_row_frame(ctx, tools, start, Vec::new());
    let center = cell_rect(&row, tool).center();
    shelf_row_frame(
        ctx,
        tools,
        start + 0.1,
        vec![egui::Event::PointerMoved(center)],
    );
    shelf_row_frame(ctx, tools, start + 0.2, vec![pointer_button(center, true)]);
    shelf_row_frame(ctx, tools, start + 0.3, vec![pointer_button(center, false)])
}

fn drag_cell_in(
    ctx: &egui::Context,
    tools: &[ShelfTool],
    context: Option<usize>,
    tool: ShelfTool,
    start: f64,
) -> (ShelfRow, egui::Pos2) {
    let frame = |time, events| match context {
        Some(index) => context_shelf_row_frame(ctx, tools, index, time, events),
        None => shelf_row_frame(ctx, tools, time, events),
    };
    let row = frame(start, Vec::new());
    let center = cell_rect(&row, tool).center();
    frame(start + 0.1, vec![egui::Event::PointerMoved(center)]);
    frame(start + 0.2, vec![pointer_button(center, true)]);
    let drag_pos = center + egui::Vec2::new(DRAG_DISTANCE, 0.0);
    let row = frame(start + 0.3, vec![egui::Event::PointerMoved(drag_pos)]);
    (row, drag_pos)
}

/// Press one real shelf cell and drag past egui's drag threshold. The payload
/// stays held so the caller can drop it on the Network.
pub fn drag_cell(
    ctx: &egui::Context,
    tools: &[ShelfTool],
    tool: ShelfTool,
    start: f64,
) -> (ShelfRow, egui::Pos2) {
    drag_cell_in(ctx, tools, None, tool, start)
}

/// The same drag from a real context shelf row, including its notice header.
pub fn drag_context_cell(
    ctx: &egui::Context,
    tools: &[ShelfTool],
    context: usize,
    tool: ShelfTool,
    start: f64,
) -> (ShelfRow, egui::Pos2) {
    drag_cell_in(ctx, tools, Some(context), tool, start)
}

/// Drive the real network editor for one frame; returns its `mutated` flag.
pub fn network_frame(
    ctx: &egui::Context,
    network: &mut NetworkEditor,
    graph: &mut Graph,
    selected: &mut Option<NodeId>,
    time: f64,
    events: Vec<egui::Event>,
) -> bool {
    let mut mutated = false;
    let mut output = ctx.run_ui(raw_input(time, events), |ui| {
        mutated = network.ui(ui, graph, selected);
    });
    output.textures_delta.clear();
    mutated
}
