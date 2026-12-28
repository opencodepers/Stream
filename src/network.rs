//! Custom egui painter node graph editor: flat graphite cards, thin process
//! wires and a right-click action menu on every node.

use std::collections::HashMap;

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::graph::{Graph, NetworkBox, NetworkNote, Node, NodeId};
use crate::nodes::{Category, NodeKind};
use crate::shelf::ShelfTool;
use crate::theme;
use opencodepers_ui::TextInput;

const NODE_W: f32 = 110.0;
const NODE_H: f32 = 26.0;
const PORT_RADIUS: f32 = 3.5;

pub struct NetworkEditor {
    pub pan: Vec2,
    pub zoom: f32,
    link: Option<NodeId>,
    menu: Option<CreateMenu>,
    node_menu: Option<NodeMenu>,
    dragging_node: Option<NodeId>,
    /// Set by the Home shortcut; the editor fits the network on the next frame.
    pub fit: bool,
    /// Set by Shift+P; the editor leaves a sticky note at the pointer.
    pub note_requested: bool,
    /// Set by Shift+O; the editor boxes the selected node.
    pub box_requested: bool,
    /// Set by double-clicking a Subnet node; the app opens its child network.
    pub enter_subnet: Option<NodeId>,
    /// Set by the breadcrumb; the app returns to the parent network.
    pub exit_subnet: bool,
    /// The note whose header is being dragged.
    dragging_note: Option<usize>,
    /// The network box whose label band is being dragged.
    dragging_box: Option<usize>,
    /// Frame the first node added to an empty network so it cannot land under
    /// the pane edge on a short layout.
    last_node_count: usize,
    /// Screen rectangle of the last painted editor, exposed only to the
    /// headless drop test so it can verify the position mapping.
    #[cfg(test)]
    pub(crate) rect: Rect,
    /// Houdini's Tab key is captured globally, because egui also uses Tab for
    /// focus traversal. The network consumes this on the frame it is visible.
    pub tab_requested: bool,
}

struct CreateMenu {
    screen_pos: Pos2,
    graph_pos: Pos2,
    search: String,
    focus_search: bool,
    category: Option<Category>,
}

struct NodeMenu {
    screen_pos: Pos2,
    id: NodeId,
}

impl Default for NetworkEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl NetworkEditor {
    pub fn new() -> Self {
        Self {
            pan: Vec2::new(80.0, 16.0),
            zoom: 1.0,
            link: None,
            menu: None,
            node_menu: None,
            dragging_node: None,
            // Frame the startup network on the first paint.
            fit: true,
            note_requested: false,
            box_requested: false,
            enter_subnet: None,
            exit_subnet: false,
            dragging_note: None,
            dragging_box: None,
            last_node_count: 0,
            #[cfg(test)]
            rect: Rect::ZERO,
            tab_requested: false,
        }
    }

    fn to_screen(&self, rect: Rect, graph_pos: Pos2) -> Pos2 {
        rect.min + self.pan + graph_pos.to_vec2() * self.zoom
    }

    fn to_graph(&self, rect: Rect, screen_pos: Pos2) -> Pos2 {
        ((screen_pos - rect.min - self.pan) / self.zoom).to_pos2()
    }

    /// Consume one shelf tool at a screen drop point. The node is centered on
    /// the pointer; a real drop cancels any pending fit so the view stays put.
    fn accept_shelf_drop(
        &mut self,
        rect: Rect,
        screen_pos: Pos2,
        tool: ShelfTool,
        graph: &mut Graph,
        selected: &mut Option<NodeId>,
    ) -> bool {
        let graph_pos = self.to_graph(rect, screen_pos);
        let created = tool
            .activate(
                graph,
                selected,
                [graph_pos.x - NODE_W * 0.5, graph_pos.y - NODE_H * 0.5],
            )
            .is_ok();
        if created {
            self.fit = false;
            self.last_node_count = graph.nodes().len();
        }
        created
    }

    fn node_rect(&self, rect: Rect, graph: &Graph, id: NodeId) -> Option<Rect> {
        let node = graph.node(id)?;
        let min = self.to_screen(rect, Pos2::new(node.pos[0], node.pos[1]));
        Some(Rect::from_min_size(
            min,
            Vec2::new(NODE_W, NODE_H) * self.zoom,
        ))
    }

    fn input_port(&self, node_rect: Rect, slot: usize, slots: usize) -> Pos2 {
        let step = node_rect.width() / (slots as f32 + 1.0);
        Pos2::new(
            node_rect.left() + step * (slot as f32 + 1.0),
            node_rect.top(),
        )
    }

    fn output_port(&self, node_rect: Rect) -> Pos2 {
        Pos2::new(node_rect.center().x, node_rect.bottom())
    }

    /// Frame every node in the editor, like the Home key in a Houdini network.
    fn fit_network(&mut self, rect: Rect, graph: &Graph) {
        let nodes = graph.nodes();
        if nodes.is_empty() {
            self.pan = Vec2::new(24.0, 16.0);
            self.zoom = 1.0;
            return;
        }
        let mut min = Pos2::new(f32::INFINITY, f32::INFINITY);
        let mut max = Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for id in &nodes {
            let Some(node) = graph.node(*id) else {
                continue;
            };
            min = min.min(Pos2::new(node.pos[0], node.pos[1]));
            max = max.max(Pos2::new(node.pos[0] + NODE_W, node.pos[1] + NODE_H));
        }
        let size = (max - min).max(Vec2::splat(80.0));
        // A short dock pane can be under 80 px tall; do not force a larger
        // fit area than the pane itself or the chain hangs off the bottom.
        let available = (rect.size() - Vec2::new(28.0, 24.0)).max(Vec2::splat(8.0));
        let zoom = (available.x / size.x)
            .min(available.y / size.y)
            .clamp(0.25, 1.5);
        self.zoom = zoom;
        self.pan = rect.size() * 0.5 - (min.to_vec2() + size * 0.5) * zoom;
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        graph: &mut Graph,
        selected: &mut Option<NodeId>,
    ) -> bool {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        #[cfg(test)]
        {
            self.rect = rect;
        }
        let node_count = graph.nodes().len();
        if node_count > self.last_node_count {
            // A new SOP should always be visible, even when the pane is only a
            // few rows tall. Re-frame the chain after each addition.
            self.fit = true;
        }
        self.last_node_count = node_count;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(0), theme::bg_canvas());
        self.draw_backdrop(&painter, rect);

        let mut mutated = false;

        // A supported shelf tool dragged onto the network creates its node at
        // the drop point. Only consume the payload on a primary-button release
        // over this editor, so a drag can still be cancelled elsewhere.
        if egui::DragAndDrop::has_payload_of_type::<ShelfTool>(ui.ctx())
            && response.contains_pointer()
        {
            painter.rect_stroke(
                rect.shrink(2.0),
                CornerRadius::same(theme::SHAPE_S),
                Stroke::new(1.5, theme::accent()),
                StrokeKind::Inside,
            );
        }
        if ui.input(|input| input.pointer.primary_released())
            && let Some(pos) = ui.input(|input| input.pointer.latest_pos())
            && rect.contains(pos)
            && let Some(tool) = egui::DragAndDrop::take_payload::<ShelfTool>(ui.ctx())
        {
            mutated = self.accept_shelf_drop(rect, pos, *tool, graph, selected);
        }

        if std::mem::take(&mut self.fit) {
            self.fit_network(rect, graph);
        }
        let tab_requested = std::mem::take(&mut self.tab_requested);

        // ---- sticky notes ----------------------------------------------------
        if std::mem::take(&mut self.note_requested) {
            let pointer = ui
                .input(|input| input.pointer.hover_pos())
                .filter(|pos| rect.contains(*pos))
                .unwrap_or(rect.center());
            let graph_pos = self.to_graph(rect, pointer);
            graph
                .notes
                .push(NetworkNote::new([graph_pos.x, graph_pos.y]));
            mutated = true;
        }
        let mut hovered_note = false;
        self.paint_notes(ui, &painter, rect, graph, &mut mutated, &mut hovered_note);

        // ---- network boxes ---------------------------------------------------
        if std::mem::take(&mut self.box_requested) {
            let members: Vec<NodeId> = match *selected {
                Some(id) => vec![id],
                None => graph.display.into_iter().collect(),
            };
            if !members.is_empty() {
                graph.boxes.push(NetworkBox {
                    title: format!("box{}", graph.boxes.len() + 1),
                    nodes: members,
                });
                mutated = true;
            }
        }
        let mut hovered_box = false;
        self.paint_boxes(ui, &painter, rect, graph, &mut hovered_box, &mut mutated);

        let ids = graph.nodes();

        // ---- camera controls -------------------------------------------------
        if response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.01 {
                let pointer = ui
                    .input(|input| input.pointer.hover_pos())
                    .unwrap_or(rect.center());
                let anchor = self.to_graph(rect, pointer);
                self.zoom = (self.zoom * (scroll * 0.0016).exp()).clamp(0.15, 2.6);
                self.pan = pointer - rect.min - anchor.to_vec2() * self.zoom;
            }
        }

        // ---- node interaction -------------------------------------------------
        let mut hovered_node = None;
        let mut hovered_port: Option<(NodeId, usize)> = None;
        let mut pressed_output: Option<NodeId> = None;
        let mut disconnect: Option<(NodeId, usize)> = None;
        let mut set_display: Option<NodeId> = None;
        let mut toggle_bypass: Option<NodeId> = None;
        let mut open_node_menu: Option<(NodeId, Pos2)> = None;

        let mut node_rects: HashMap<NodeId, Rect> = HashMap::new();
        for id in &ids {
            if let Some(node_rect) = self.node_rect(rect, graph, *id) {
                node_rects.insert(*id, node_rect);
            }
        }

        for id in &ids {
            let Some(node_rect) = node_rects.get(id).copied() else {
                continue;
            };
            if !rect.intersects(node_rect) {
                continue;
            }

            let node_response = ui.interact(
                node_rect,
                egui::Id::unique(("sop-node", id.index())),
                Sense::click_and_drag(),
            );
            if node_response.hovered() {
                hovered_node = Some(*id);
                if let Some(node) = graph.node(*id) {
                    let display = graph.display == Some(*id);
                    node_response
                        .clone()
                        .on_hover_ui(|ui| node_info(ui, *id, node, display));
                }
            }
            if node_response.clicked() {
                *selected = Some(*id);
            }
            if node_response.double_clicked() {
                if graph
                    .node(*id)
                    .is_some_and(|node| matches!(node.kind, NodeKind::Subnet | NodeKind::ForEach))
                {
                    self.enter_subnet = Some(*id);
                } else {
                    set_display = Some(*id);
                }
            }
            if node_response.secondary_clicked() {
                *selected = Some(*id);
                let pos = ui
                    .input(|input| input.pointer.interact_pos())
                    .unwrap_or(node_rect.left_bottom());
                open_node_menu = Some((*id, pos));
            }
            if node_response.drag_started() {
                *selected = Some(*id);
                self.dragging_node = Some(*id);
            }
            if node_response.dragged() && self.dragging_node == Some(*id) {
                let delta = ui.input(|input| input.pointer.delta());
                if delta != Vec2::ZERO {
                    if let Some(node) = graph.node_mut(*id) {
                        node.pos[0] += delta.x / self.zoom;
                        node.pos[1] += delta.y / self.zoom;
                    }
                    mutated = true;
                }
            }
            if node_response.drag_stopped() {
                self.dragging_node = None;
            }

            // Display flag target, aligned with the top-left node marker.
            let scale = self.zoom.max(0.6);
            let flag_center = node_rect.left_top() + Vec2::splat(10.0 * scale);
            let flag_rect = Rect::from_center_size(flag_center, Vec2::splat(14.0 * scale));
            let flag_response = ui.interact(
                flag_rect,
                egui::Id::unique(("sop-flag", id.index())),
                Sense::click(),
            );
            if flag_response.clicked() {
                set_display = Some(*id);
            }

            // Bypass flag target, aligned with the bottom-left marker.
            let bypass_center = node_rect.left_bottom() + Vec2::splat(10.0 * scale);
            let bypass_rect = Rect::from_center_size(bypass_center, Vec2::splat(14.0 * scale));
            let bypass_response = ui.interact(
                bypass_rect,
                egui::Id::unique(("sop-bypass", id.index())),
                Sense::click(),
            );
            if bypass_response.clicked() {
                toggle_bypass = Some(*id);
            }

            // Ports.
            let slots = graph.node(*id).map(|node| node.max_inputs()).unwrap_or(0);
            for slot in 0..slots {
                let center = self.input_port(node_rect, slot, slots);
                let port_rect =
                    Rect::from_center_size(center, Vec2::splat(13.0 * self.zoom.max(0.5)));
                let port_response = ui.interact(
                    port_rect,
                    egui::Id::unique(("sop-in", id.index(), slot)),
                    Sense::click(),
                );
                if port_response.hovered() {
                    hovered_port = Some((*id, slot));
                }
                if port_response.clicked() {
                    disconnect = Some((*id, slot));
                }
            }

            let out_center = self.output_port(node_rect);
            let out_rect =
                Rect::from_center_size(out_center, Vec2::splat(13.0 * self.zoom.max(0.5)));
            let out_response = ui.interact(
                out_rect,
                egui::Id::unique(("sop-out", id.index())),
                Sense::click_and_drag(),
            );
            if out_response.hovered() {
                hovered_node = Some(*id);
            }
            if out_response.drag_started() {
                pressed_output = Some(*id);
            }
        }

        if let Some(id) = set_display {
            graph.set_display(Some(id));
            mutated = true;
        }
        if let Some(id) = toggle_bypass {
            mutated |= graph.toggle_bypass(id);
        }
        if let Some((id, slot)) = disconnect {
            graph.disconnect_slot(id, slot as u32);
            mutated = true;
        }
        if let Some(id) = pressed_output {
            self.link = Some(id);
        }
        if let Some((id, screen_pos)) = open_node_menu {
            self.node_menu = Some(NodeMenu { screen_pos, id });
            self.menu = None;
        }

        // Release a pending wire over an input port to connect.
        if ui.input(|input| input.pointer.any_released()) {
            if let Some(source) = self.link.take() {
                if let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) {
                    'search: for id in &ids {
                        let Some(node_rect) = node_rects.get(id).copied() else {
                            continue;
                        };
                        let slots = graph.node(*id).map(|node| node.max_inputs()).unwrap_or(0);
                        for slot in 0..slots {
                            let center = self.input_port(node_rect, slot, slots);
                            if (pointer - center).length() <= 14.0 * self.zoom.max(0.5)
                                && graph.connect(source, *id, slot as u32)
                            {
                                mutated = true;
                                break 'search;
                            }
                        }
                    }
                }
            }
        }

        // ---- background pan --------------------------------------------------
        let pan_drag = response.dragged_by(egui::PointerButton::Middle)
            || (response.dragged_by(egui::PointerButton::Primary)
                && hovered_node.is_none()
                && !hovered_note
                && !hovered_box
                && self.dragging_node.is_none()
                && self.dragging_note.is_none()
                && self.dragging_box.is_none());
        if pan_drag {
            self.pan += ui.input(|input| input.pointer.delta());
        }

        // ---- creation menu triggers ------------------------------------------
        if response.secondary_clicked() && hovered_node.is_none() {
            if let Some(pointer) = ui.input(|input| input.pointer.interact_pos()) {
                self.menu = Some(CreateMenu {
                    screen_pos: pointer,
                    graph_pos: self.to_graph(rect, pointer),
                    search: String::new(),
                    focus_search: true,
                    category: None,
                });
                self.node_menu = None;
            }
        }
        if self.menu.is_none() && tab_requested {
            let pointer = ui
                .input(|input| input.pointer.hover_pos())
                .unwrap_or(rect.center());
            if rect.contains(pointer) {
                self.menu = Some(CreateMenu {
                    screen_pos: pointer,
                    graph_pos: self.to_graph(rect, pointer),
                    search: String::new(),
                    focus_search: true,
                    category: None,
                });
                self.node_menu = None;
            }
        }

        // ---- paint -----------------------------------------------------------
        self.draw_wires(
            &painter,
            rect,
            graph,
            &node_rects,
            hovered_node,
            hovered_port,
        );

        for id in &ids {
            let Some(node_rect) = node_rects.get(id).copied() else {
                continue;
            };
            if !rect.intersects(node_rect) {
                continue;
            }
            self.draw_node(
                &painter,
                graph,
                *id,
                node_rect,
                *selected == Some(*id),
                graph.display == Some(*id),
                hovered_port,
            );
        }

        if let (Some(source), Some(pointer)) =
            (self.link, ui.input(|input| input.pointer.interact_pos()))
        {
            if let Some(node_rect) = node_rects.get(&source).copied() {
                let start = self.output_port(node_rect);
                let control = (pointer.y - start.y).max(24.0) * 0.55;
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [
                        start,
                        start + Vec2::new(0.0, control),
                        pointer - Vec2::new(0.0, control),
                        pointer,
                    ],
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(1.8, theme::accent()),
                ));
            }
        }

        if ids.is_empty() {
            painter.text(
                rect.center() + Vec2::new(0.0, -8.0),
                Align2::CENTER_CENTER,
                "Empty Network",
                theme::semibold(16.0),
                theme::text_muted().gamma_multiply(0.72),
            );
            painter.text(
                rect.center() + Vec2::new(0.0, 18.0),
                Align2::CENTER_CENTER,
                "Press Tab to Add Nodes",
                theme::regular(12.0),
                theme::text_muted().gamma_multiply(0.58),
            );
        }

        mutated |= self.draw_create_menu(ui, graph, selected);
        mutated |= self.draw_node_menu(ui, graph, selected);
        mutated
    }

    /// Draw the network boxes behind the nodes and drag all their members
    /// from the label band.
    fn paint_boxes(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        graph: &mut Graph,
        hovered_box: &mut bool,
        mutated: &mut bool,
    ) {
        let zoom = self.zoom;
        let mut remove = None;
        for index in 0..graph.boxes.len() {
            let mut min = Pos2::new(f32::INFINITY, f32::INFINITY);
            let mut max = Pos2::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
            for id in &graph.boxes[index].nodes {
                if let Some(node_rect) = self.node_rect(rect, graph, *id) {
                    min = min.min(node_rect.min);
                    max = max.max(node_rect.max);
                }
            }
            if !min.x.is_finite() || !max.x.is_finite() {
                continue;
            }
            let pad = 14.0 * zoom.max(0.5);
            let screen =
                Rect::from_min_max(min - Vec2::new(pad, pad + 14.0), max + Vec2::splat(pad));
            if !rect.intersects(screen) {
                continue;
            }
            let band_height = 16.0 * zoom.max(0.6);
            let band = Rect::from_min_size(screen.min, Vec2::new(screen.width(), band_height));
            painter.rect_filled(
                screen,
                CornerRadius::same(theme::SHAPE_S),
                theme::accent().gamma_multiply(0.05),
            );
            painter.rect_stroke(
                screen,
                CornerRadius::same(theme::SHAPE_S),
                Stroke::new(1.0, theme::accent().gamma_multiply(0.45)),
                StrokeKind::Inside,
            );
            let title = graph.boxes[index].title.clone();
            painter.text(
                band.left_center() + Vec2::new(8.0, 0.0),
                Align2::LEFT_CENTER,
                &title,
                theme::micro(),
                theme::accent(),
            );

            let close = Rect::from_center_size(
                Pos2::new(screen.right() - 9.0, band.center().y),
                Vec2::splat(12.0),
            );
            painter.text(
                close.center(),
                Align2::CENTER_CENTER,
                "×",
                theme::micro(),
                theme::text_muted(),
            );
            if ui
                .interact(
                    close,
                    egui::Id::unique(("sop-box-close", index)),
                    Sense::click(),
                )
                .clicked()
            {
                remove = Some(index);
                continue;
            }

            let band_response = ui.interact(
                band,
                egui::Id::unique(("sop-box", index)),
                Sense::click_and_drag(),
            );
            if band_response.hovered() || band_response.dragged() {
                *hovered_box = true;
            }
            if band_response.drag_started() {
                self.dragging_box = Some(index);
            }
            if band_response.dragged() && self.dragging_box == Some(index) {
                let delta = ui.input(|input| input.pointer.delta());
                if delta != Vec2::ZERO {
                    for id in graph.boxes[index].nodes.clone() {
                        if let Some(node) = graph.node_mut(id) {
                            node.pos[0] += delta.x / zoom;
                            node.pos[1] += delta.y / zoom;
                        }
                    }
                    *mutated = true;
                }
            }
            if band_response.drag_stopped() {
                self.dragging_box = None;
            }
        }
        if let Some(index) = remove {
            graph.boxes.remove(index);
            *mutated = true;
            self.dragging_box = None;
        }
    }

    /// Draw the sticky notes behind the nodes, and handle their header drag,
    /// corner resize, inline text and close chip.
    fn paint_notes(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        rect: Rect,
        graph: &mut Graph,
        mutated: &mut bool,
        hovered_note: &mut bool,
    ) {
        let zoom = self.zoom;
        let mut remove = None;
        for index in 0..graph.notes.len() {
            let (pos, size) = {
                let note = &graph.notes[index];
                (note.pos, note.size)
            };
            let screen = Rect::from_min_size(
                self.to_screen(rect, Pos2::new(pos[0], pos[1])),
                Vec2::new(size[0], size[1]) * zoom,
            );
            if !rect.intersects(screen) {
                continue;
            }
            let header_height = 16.0 * zoom.max(0.6);
            let header = Rect::from_min_size(screen.min, Vec2::new(screen.width(), header_height));
            let body = Rect::from_min_max(
                screen.min + Vec2::new(6.0, header_height + 2.0),
                screen.max - Vec2::splat(6.0),
            );

            painter.rect_filled(
                screen,
                CornerRadius::same(theme::SHAPE_S),
                theme::warning().gamma_multiply(0.14),
            );
            painter.rect_stroke(
                screen,
                CornerRadius::same(theme::SHAPE_S),
                Stroke::new(1.0, theme::warning().gamma_multiply(0.55)),
                StrokeKind::Inside,
            );
            painter.rect_filled(
                header,
                CornerRadius::same(theme::SHAPE_S),
                theme::warning().gamma_multiply(0.24),
            );
            painter.text(
                header.left_center() + Vec2::new(6.0, 0.0),
                Align2::LEFT_CENTER,
                "note",
                theme::micro(),
                theme::text_muted(),
            );

            let close = Rect::from_center_size(
                Pos2::new(screen.right() - 9.0, screen.top() + header_height * 0.5),
                Vec2::splat(12.0),
            );
            painter.text(
                close.center(),
                Align2::CENTER_CENTER,
                "×",
                theme::micro(),
                theme::text_muted(),
            );
            if ui
                .interact(
                    close,
                    egui::Id::unique(("sop-note-close", index)),
                    Sense::click(),
                )
                .clicked()
            {
                remove = Some(index);
                continue;
            }

            let header_response = ui.interact(
                header,
                egui::Id::unique(("sop-note", index)),
                Sense::click_and_drag(),
            );
            if header_response.hovered() || header_response.dragged() {
                *hovered_note = true;
            }
            if header_response.drag_started() {
                self.dragging_note = Some(index);
            }
            if header_response.dragged() && self.dragging_note == Some(index) {
                let delta = ui.input(|input| input.pointer.delta());
                if delta != Vec2::ZERO {
                    if let Some(note) = graph.notes.get_mut(index) {
                        note.pos[0] = pos[0] + delta.x / zoom;
                        note.pos[1] = pos[1] + delta.y / zoom;
                    }
                    *mutated = true;
                }
            }
            if header_response.drag_stopped() {
                self.dragging_note = None;
            }

            let grip = Rect::from_min_size(screen.max - Vec2::splat(12.0), Vec2::splat(12.0));
            painter.line_segment(
                [
                    grip.right_bottom() - Vec2::new(9.0, 1.0),
                    grip.right_bottom() - Vec2::new(1.0, 9.0),
                ],
                Stroke::new(1.0, theme::warning().gamma_multiply(0.7)),
            );
            let grip_response = ui.interact(
                grip,
                egui::Id::unique(("sop-note-grip", index)),
                Sense::drag(),
            );
            if grip_response.hovered() || grip_response.dragged() {
                *hovered_note = true;
            }
            if grip_response.dragged() {
                let delta = ui.input(|input| input.pointer.delta());
                if let Some(note) = graph.notes.get_mut(index) {
                    note.size[0] = (size[0] + delta.x / zoom).clamp(100.0, 900.0);
                    note.size[1] = (size[1] + delta.y / zoom).clamp(48.0, 600.0);
                }
                *mutated = true;
            }

            if body.width() > 20.0 && body.height() > 10.0 {
                let note = &mut graph.notes[index];
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(body)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                let rows = ((body.height() / 18.0).floor() as usize).max(1);
                let response = crate::ui::prose_editor(&mut child, &mut note.text, rows, "Note");
                if response.contains_pointer() || response.has_focus() {
                    *hovered_note = true;
                }
            }
        }
        if let Some(index) = remove {
            graph.notes.remove(index);
            *mutated = true;
            self.dragging_note = None;
        }
    }

    fn draw_backdrop(&self, painter: &egui::Painter, rect: Rect) {
        let spacing = 24.0 * self.zoom;
        if spacing < 7.0 {
            return;
        }
        let dot = theme::border_subtle().gamma_multiply(0.65);
        let offset = Vec2::new(self.pan.x % spacing, self.pan.y % spacing);
        let mut x = rect.left() + offset.x;
        while x < rect.right() {
            let mut y = rect.top() + offset.y;
            while y < rect.bottom() {
                painter.circle_filled(Pos2::new(x, y), 0.9, dot);
                y += spacing;
            }
            x += spacing;
        }
    }

    fn draw_wires(
        &self,
        painter: &egui::Painter,
        _rect: Rect,
        graph: &Graph,
        node_rects: &HashMap<NodeId, Rect>,
        hovered_node: Option<NodeId>,
        hovered_port: Option<(NodeId, usize)>,
    ) {
        for id in graph.nodes() {
            let Some(dest_rect) = node_rects.get(&id).copied() else {
                continue;
            };
            let slots = graph.node(id).map(|node| node.max_inputs()).unwrap_or(0);
            for slot in 0..slots {
                let Some(source) = graph.input(id, slot as u32) else {
                    continue;
                };
                let Some(source_rect) = node_rects.get(&source).copied() else {
                    continue;
                };
                let start = self.output_port(source_rect);
                let end = self.input_port(dest_rect, slot, slots);
                let control = ((end.y - start.y).abs() * 0.6).max(26.0) * self.zoom;
                let highlighted = hovered_node == Some(source)
                    || hovered_node == Some(id)
                    || hovered_port == Some((id, slot));
                painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [
                        start,
                        start + Vec2::new(0.0, control),
                        end - Vec2::new(0.0, control),
                        end,
                    ],
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(
                        if highlighted { 1.8 } else { 1.1 } * self.zoom.clamp(0.6, 1.4),
                        if highlighted {
                            theme::accent()
                        } else {
                            theme::border_strong().gamma_multiply(0.8)
                        },
                    ),
                ));
            }
        }
    }

    fn draw_node(
        &self,
        painter: &egui::Painter,
        graph: &Graph,
        id: NodeId,
        rect: Rect,
        is_selected: bool,
        is_display: bool,
        hovered_port: Option<(NodeId, usize)>,
    ) {
        let Some(node) = graph.node(id) else {
            return;
        };
        let zoom = self.zoom;
        let radius = CornerRadius::same(theme::SHAPE_S);
        painter.rect(
            rect,
            radius,
            if is_selected {
                theme::selection()
            } else {
                theme::bg_raised()
            },
            Stroke::new(
                if is_selected { 1.5 } else { 1.0 } * zoom.clamp(0.6, 1.5),
                if is_selected {
                    theme::accent()
                } else {
                    theme::border_strong()
                },
            ),
            StrokeKind::Inside,
        );

        // Display marker: corner chip filled copper on the node feeding the viewport.
        let z = zoom.max(0.6);
        let flag =
            Rect::from_center_size(rect.left_top() + Vec2::splat(9.0 * z), Vec2::splat(5.0 * z));
        if is_display {
            painter.rect_filled(flag, CornerRadius::same(1), theme::accent());
        } else {
            painter.rect_stroke(
                flag,
                CornerRadius::same(1),
                Stroke::new(1.0, theme::border_subtle().gamma_multiply(1.4)),
                StrokeKind::Inside,
            );
        }

        // Bypass marker: a yellow chip on the bottom-left corner.
        if node.bypass {
            let bypass = Rect::from_center_size(
                rect.left_bottom() + Vec2::splat(9.0 * z),
                Vec2::splat(5.0 * z),
            );
            painter.rect_filled(bypass, CornerRadius::same(1), theme::warning());
        }

        // A Subnet shows how many nodes live inside its child network.
        if let Some(child) = &node.subnet {
            let badge = Rect::from_center_size(
                rect.right_bottom() + Vec2::new(-12.0, -12.0) * z,
                Vec2::splat(13.0 * z),
            );
            painter.rect_filled(
                badge,
                CornerRadius::same(theme::SHAPE_S),
                theme::accent().gamma_multiply(0.22),
            );
            painter.text(
                badge.center(),
                Align2::CENTER_CENTER,
                format!("{}", child.nodes().len()),
                theme::micro(),
                theme::accent(),
            );
        }

        // A small tertiary diamond marks a node carrying animation.
        if !node.anim.is_empty() {
            let center = rect.right_top() + Vec2::new(-10.0, 10.0) * zoom.max(0.6);
            let r = 3.2 * zoom.max(0.6);
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(center.x, center.y - r),
                    Pos2::new(center.x + r, center.y),
                    Pos2::new(center.x, center.y + r),
                    Pos2::new(center.x - r, center.y),
                ],
                theme::warning(),
                Stroke::NONE,
            ));
        }

        // File-node asset errors are visible directly on the card.
        if node.kind == NodeKind::File {
            let error = match node.params.0.first() {
                Some(crate::nodes::Value::Text(path)) if !path.trim().is_empty() => {
                    crate::nodes::file_status(path.trim())
                }
                _ => None,
            };
            if error.is_some() {
                let center = rect.right_bottom() + Vec2::new(-12.0, -12.0) * zoom.max(0.6);
                painter.circle_filled(center, 7.0 * zoom.max(0.6), theme::down_faint());
                painter.text(
                    center,
                    Align2::CENTER_CENTER,
                    "!",
                    theme::semibold(12.0 * zoom.clamp(0.62, 1.5)),
                    theme::down(),
                );
            }
        }

        // Left-aligned, elided node name contained by the card.
        if zoom > 0.34 {
            let z = zoom.max(0.6);
            let font = theme::medium(12.0 * zoom.clamp(0.62, 1.5));
            let left = rect.left() + 17.0 * z;
            let max_width = (rect.right() - 14.0 * z - left).max(8.0);
            let mut title = node.title.clone();
            let mut galley =
                painter.layout_no_wrap(title.clone(), font.clone(), theme::text_primary());
            while galley.size().x > max_width && title.chars().count() > 1 {
                title.pop();
                galley = painter.layout_no_wrap(
                    format!("{}…", title.trim_end()),
                    font.clone(),
                    theme::text_primary(),
                );
            }
            painter.with_clip_rect(rect.shrink(1.0)).galley(
                Pos2::new(left, rect.center().y - galley.size().y * 0.5),
                galley,
                theme::text_primary(),
            );
        }

        // Ports.
        let slots = node.max_inputs();
        for slot in 0..slots {
            let center = self.input_port(rect, slot, slots);
            let active = hovered_port == Some((id, slot));
            painter.circle_filled(center, PORT_RADIUS * zoom.max(0.6), theme::bg_sunken());
            painter.circle_stroke(
                center,
                PORT_RADIUS * zoom.max(0.6),
                Stroke::new(
                    1.2,
                    if active {
                        theme::accent()
                    } else {
                        theme::border_strong()
                    },
                ),
            );
        }
        let center = self.output_port(rect);
        painter.circle_filled(center, PORT_RADIUS * zoom.max(0.6), theme::bg_sunken());
        painter.circle_stroke(
            center,
            PORT_RADIUS * zoom.max(0.6),
            Stroke::new(1.2, theme::border_strong()),
        );
    }

    fn draw_create_menu(
        &mut self,
        ui: &mut egui::Ui,
        graph: &mut Graph,
        selected: &mut Option<NodeId>,
    ) -> bool {
        let Some(menu) = self.menu.as_mut() else {
            return false;
        };
        let mut close = false;
        let mut create: Option<NodeKind> = None;
        let mut mutated = false;

        // Keep the popup inside the visible window, even when opened at the
        // very bottom edge of the network.
        let screen = ui.ctx().content_rect();
        let pos = Pos2::new(
            menu.screen_pos.x.clamp(
                screen.left() + 8.0,
                (screen.right() - 340.0).max(screen.left() + 8.0),
            ),
            menu.screen_pos.y.clamp(
                screen.top() + 8.0,
                (screen.bottom() - 460.0).max(screen.top() + 8.0),
            ),
        );

        let area = egui::Area::new(egui::Id::unique("sop-create-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                theme::menu_surface(ui, |ui| {
                    ui.set_width(288.0);
                    ui.spacing_mut().item_spacing.y = 5.0;
                    theme::overline(ui, "add sop");
                    let search = ui.add(TextInput::search(&mut menu.search).hint("Search nodes"));
                    if menu.focus_search {
                        search.request_focus();
                        menu.focus_search = false;
                    }
                    let filter = menu.search.to_lowercase();

                    // Family filter chips, one per node category.
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for category in
                            [Category::Generator, Category::Modifier, Category::Combiner]
                        {
                            let active = menu.category == Some(category);
                            if theme::chip(ui, category.label(), active) {
                                menu.category = if active { None } else { Some(category) };
                            }
                        }
                    });

                    ui.add_space(2.0);
                    egui::ScrollArea::vertical()
                        .max_height(310.0)
                        .show(ui, |ui| {
                            for kind in NodeKind::all() {
                                if let Some(category) = menu.category {
                                    if kind.category() != category {
                                        continue;
                                    }
                                }
                                if !filter.is_empty()
                                    && !kind.label().to_lowercase().contains(&filter)
                                {
                                    continue;
                                }
                                if theme::menu_item(ui, kind.label()) {
                                    create = Some(*kind);
                                }
                            }
                        });
                    if search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
                    {
                        if let Some(kind) = NodeKind::all().iter().copied().find(|kind| {
                            filter.is_empty() || kind.label().to_lowercase().contains(&filter)
                        }) {
                            create = Some(kind);
                        }
                    }
                });
            });

        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if ui.input(|input| input.pointer.any_pressed()) && !area.response.contains_pointer() {
            close = true;
        }

        if let Some(kind) = create {
            let previous = *selected;
            let graph_pos =
                if let Some(pos) = previous.and_then(|id| graph.node(id).map(|node| node.pos)) {
                    // Continue the chain below the upstream card so the new wire
                    // is never hidden behind the two node bodies.
                    [pos[0], pos[1] + NODE_H + 58.0]
                } else {
                    [
                        menu.graph_pos.x - NODE_W * 0.5,
                        menu.graph_pos.y - NODE_H * 0.5,
                    ]
                };
            let id = graph.add_node(kind, graph_pos);
            // Tab-menu authoring continues the current chain: connect the
            // selected SOP to the new node's first input when it can take one.
            if let Some(previous) = previous {
                if previous != id {
                    graph.connect(previous, id, 0);
                }
            }
            *selected = Some(id);
            close = true;
            mutated = true;
        }

        if close {
            self.menu = None;
        }
        mutated
    }

    fn draw_node_menu(
        &mut self,
        ui: &mut egui::Ui,
        graph: &mut Graph,
        selected: &mut Option<NodeId>,
    ) -> bool {
        let Some(menu) = self.node_menu.as_ref() else {
            return false;
        };
        let id = menu.id;
        let Some(node) = graph.node(id) else {
            self.node_menu = None;
            return false;
        };
        let title = node.title.clone();
        let is_display = graph.display == Some(id);
        let is_bypassed = node.bypass;
        let screen_pos = menu.screen_pos;

        let mut close = false;
        let mut mutated = false;
        let mut action: Option<u8> = None;

        let screen = ui.ctx().content_rect();
        let pos = Pos2::new(
            screen_pos.x.clamp(
                screen.left() + 8.0,
                (screen.right() - 236.0).max(screen.left() + 8.0),
            ),
            screen_pos.y.clamp(
                screen.top() + 8.0,
                (screen.bottom() - 190.0).max(screen.top() + 8.0),
            ),
        );
        let area = egui::Area::new(egui::Id::unique("sop-node-menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                theme::menu_surface(ui, |ui| {
                    ui.set_width(236.0);
                    ui.set_max_width(236.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        RichText::new(&title)
                            .font(theme::title_small())
                            .color(theme::text_primary()),
                    );
                    theme::divider(ui);
                    let display_label = if is_display {
                        "Remove display flag"
                    } else {
                        "Set display flag"
                    };
                    if theme::menu_item(ui, display_label) {
                        action = Some(0);
                    }
                    let bypass_label = if is_bypassed {
                        "Unbypass node"
                    } else {
                        "Bypass node"
                    };
                    if theme::menu_item(ui, bypass_label) {
                        action = Some(3);
                    }
                    if theme::menu_item(ui, "Duplicate node") {
                        action = Some(1);
                    }
                    theme::divider(ui);
                    if theme::menu_item(ui, "Delete node") {
                        action = Some(2);
                    }
                });
            });

        if let Some(action) = action {
            match action {
                0 => {
                    graph.set_display(if is_display { None } else { Some(id) });
                    mutated = true;
                }
                1 => {
                    if let Some(duplicate) = graph.duplicate_node(id) {
                        *selected = Some(duplicate);
                        mutated = true;
                    }
                }
                3 => mutated |= graph.toggle_bypass(id),
                _ => {
                    graph.remove_node(id);
                    if *selected == Some(id) {
                        *selected = graph.display.or_else(|| graph.first_node());
                    }
                    mutated = true;
                }
            }
            close = true;
        }

        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if ui.input(|input| input.pointer.any_pressed()) && !area.response.contains_pointer() {
            close = true;
        }
        if close {
            self.node_menu = None;
        }
        mutated
    }
}

/// Rich hover card for a node: its kind, inputs, flags, animation and a short
/// usage hint. This replaces the bare title tooltip.
fn node_info(ui: &mut egui::Ui, _id: NodeId, node: &Node, display: bool) {
    ui.set_max_width(280.0);
    ui.label(
        RichText::new(format!("{}  ·  {}", node.title, node.kind.label()))
            .font(theme::semibold(12.5))
            .color(theme::text_primary()),
    );
    ui.label(
        RichText::new(format!(
            "{} · {} inputs",
            node.kind.category().label(),
            node.max_inputs()
        ))
        .font(theme::body_small())
        .color(theme::text_muted()),
    );
    if let Some(note) = node.kind.note() {
        ui.label(
            RichText::new(note)
                .font(theme::body_small())
                .color(theme::text_secondary()),
        );
    }

    let keys: usize = node.anim.values().map(|curve| curve.keys.len()).sum();
    let mut flags: Vec<&str> = Vec::new();
    flags.push(if display { "display" } else { "no display" });
    if node.bypass {
        flags.push("bypass");
    }
    if node.hda.is_some() {
        flags.push("digital asset");
    }
    if keys > 0 {
        flags.push("animated");
    }
    ui.label(
        RichText::new(flags.join(" · "))
            .font(theme::micro())
            .color(theme::text_muted()),
    );
    let mut line = String::new();
    line.push_str(&format!("Channels: {}", node.anim.len()));
    if keys > 0 {
        line.push_str(&format!(" · {keys} keys"));
    }
    if !node.expr.is_empty() {
        line.push_str(&format!(" · {} expr", node.expr.len()));
    }
    if !node.spare.is_empty() {
        line.push_str(&format!(" · {} spare", node.spare.len()));
    }
    ui.label(
        RichText::new(line)
            .font(theme::mono(theme::FONT_MONO))
            .color(theme::text_muted()),
    );
    ui.add_space(2.0);
    ui.label(
        RichText::new(
            "Double-click to set the display flag (or enter a Subnet). Right-click for the node menu.",
        )
        .font(theme::micro())
        .color(theme::text_muted().gamma_multiply(0.8)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_harness::{context, drag_cell, network_frame, pointer_button};

    #[test]
    fn a_shelf_tool_dragged_onto_the_network_lands_at_the_drop_point_without_reframing() {
        let entries = crate::shelf::tools(crate::shelf::ShelfTab::Create);
        let tool = entries
            .iter()
            .copied()
            .find(|tool| tool.kind == Some(NodeKind::Box))
            .expect("Box entry");
        let ctx = context();
        let mut network = NetworkEditor::new();
        let mut graph = Graph::new();
        let mut selected = None;

        // Real shelf drag: press on the cell, move past egui's drag threshold,
        // and let the shelf install the payload the Network pane consumes.
        let (row, _) = drag_cell(&ctx, entries, tool, 0.0);
        assert_eq!(row.dragged, Some(tool));
        assert_eq!(
            egui::DragAndDrop::payload::<ShelfTool>(&ctx).map(|payload| *payload),
            Some(tool)
        );

        // Lay out the Network pane, then move the pointer over it while the
        // payload is still held.
        network_frame(
            &ctx,
            &mut network,
            &mut graph,
            &mut selected,
            0.4,
            Vec::new(),
        );
        let network_rect = network.rect;
        let drop_pos = network_rect.center();
        network.fit = false;
        network.pan = Vec2::new(31.0, 47.0);
        network.zoom = 1.25;
        let pan_before = network.pan;
        let zoom_before = network.zoom;
        network_frame(
            &ctx,
            &mut network,
            &mut graph,
            &mut selected,
            0.5,
            vec![egui::Event::PointerMoved(drop_pos)],
        );
        assert_eq!(network.pan, pan_before, "hovering must not pan the view");
        assert_eq!(network.zoom, zoom_before, "hovering must not zoom the view");
        assert_eq!(
            egui::DragAndDrop::payload::<ShelfTool>(&ctx).map(|payload| *payload),
            Some(tool)
        );

        // Make a fit pending immediately before the release. The drop must
        // cancel it; otherwise this frame would move the view after creating
        // the node and the assertions below would fail.
        network.fit = true;
        let mutated = network_frame(
            &ctx,
            &mut network,
            &mut graph,
            &mut selected,
            0.6,
            vec![pointer_button(drop_pos, false)],
        );
        assert!(mutated, "the drop must mark the graph as changed");

        assert_eq!(graph.nodes().len(), 1);
        let id = graph.nodes()[0];
        let node = graph.node(id).expect("dropped node");
        assert_eq!(node.kind, NodeKind::Box);
        assert_eq!(node.title, "Box");
        assert_eq!(node.params, crate::nodes::defaults(NodeKind::Box));
        let expected = network.to_graph(network_rect, drop_pos);
        assert!((node.pos[0] - (expected.x - NODE_W * 0.5)).abs() < 0.01);
        assert!((node.pos[1] - (expected.y - NODE_H * 0.5)).abs() < 0.01);
        let node_center = network.to_screen(
            network_rect,
            Pos2::new(node.pos[0] + NODE_W * 0.5, node.pos[1] + NODE_H * 0.5),
        );
        assert!(
            (node_center - drop_pos).length() < 0.01,
            "the node center must land under the pointer"
        );
        assert_eq!(selected, Some(id));
        assert_eq!(graph.display, Some(id));
        assert!(!network.fit, "a pending fit must not survive a shelf drop");
        assert_eq!(network.pan, pan_before, "drop must not pan the view");
        assert_eq!(network.zoom, zoom_before, "drop must not zoom the view");
        assert_eq!(network.last_node_count, 1);

        // The next frame must not schedule the automatic add-fit either.
        network_frame(
            &ctx,
            &mut network,
            &mut graph,
            &mut selected,
            0.7,
            Vec::new(),
        );
        assert!(!network.fit, "the add-fit must stay cancelled");
        assert_eq!(network.pan, pan_before, "the next frame must not pan");
        assert_eq!(network.zoom, zoom_before, "the next frame must not zoom");
    }

    #[test]
    fn a_sticky_note_lands_under_the_pointer() {
        let ctx = context();
        let mut network = NetworkEditor::new();
        let mut graph = Graph::new();
        let mut selected = None;
        network_frame(
            &ctx,
            &mut network,
            &mut graph,
            &mut selected,
            0.4,
            Vec::new(),
        );
        let rect = network.rect;
        let pointer = rect.center();
        network.note_requested = true;
        let mutated = network_frame(
            &ctx,
            &mut network,
            &mut graph,
            &mut selected,
            0.5,
            vec![egui::Event::PointerMoved(pointer)],
        );
        assert!(mutated);
        assert_eq!(graph.notes.len(), 1);
        let expected = network.to_graph(rect, pointer);
        assert!((graph.notes[0].pos[0] - expected.x).abs() < 0.01);
        assert!((graph.notes[0].pos[1] - expected.y).abs() < 0.01);
    }

    #[test]
    fn a_network_box_groups_the_selected_node() {
        let ctx = context();
        let mut network = NetworkEditor::new();
        let mut graph = Graph::new();
        let id = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        let mut selected = Some(id);
        network_frame(
            &ctx,
            &mut network,
            &mut graph,
            &mut selected,
            0.4,
            Vec::new(),
        );
        network.box_requested = true;
        network_frame(
            &ctx,
            &mut network,
            &mut graph,
            &mut selected,
            0.5,
            Vec::new(),
        );
        assert_eq!(graph.boxes.len(), 1);
        assert_eq!(graph.boxes[0].nodes, vec![id]);
        assert_eq!(graph.boxes[0].title, "box1");
    }
}
