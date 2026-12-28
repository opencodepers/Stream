//! Lucide iconography for the workstation chrome.
//!
//! Every mark is real Lucide geometry (24 x 24 grid, 2 px stroke, round caps),
//! painted as vector paths so the whole interface shares one icon language at
//! every size. `lucide.rs` holds the generated path data.

use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Vec2};

use crate::{lucide, theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    ChevronLeft,
    ChevronRight,
    ChevronDown,
    Plus,
    Close,
    Help,
    Layout,
    Tree,
    Material,
    Search,
    Settings,
    Key,
    Home,
    Frame,
    FrameSelected,
    Grid,
    Wireframe,
    Shaded,
    ViewTop,
    ViewFront,
    ViewRight,
    Select,
    Move,
    Rotate,
    Scale,
    Box,
    Sphere,
    Tube,
    Torus,
    Null,
    Line,
    Circle,
    Curve,
    Pencil,
    Path,
    Spray,
    Text,
    Polyhedron,
    Camera,
    PointLight,
    SpotLight,
    AreaLight,
    GeometryLight,
    VolumeLight,
    DistantLight,
    EnvironmentLight,
    GlLight,
    CausticLight,
    PortalLight,
    AmbientLight,
    Magnet,
    Group,
    CopyToPoints,
    Hand,
    Snap,
    Speaker,
    Loop,
    Compass,
    Globe,
    Play,
    Pause,
    ToStart,
    StepBack,
    StepForward,
    ToEnd,
}

impl Icon {
    /// Lucide's 24-unit grid, used by the view-cube face overlays.
    fn view_face(self) -> Option<&'static [[f32; 2]; 4]> {
        const TOP: [[f32; 2]; 4] = [[12.0, 2.9], [20.6, 7.7], [12.0, 12.4], [3.4, 7.7]];
        const FRONT: [[f32; 2]; 4] = [[3.4, 8.2], [12.0, 12.9], [12.0, 21.1], [3.4, 16.3]];
        const RIGHT: [[f32; 2]; 4] = [[20.6, 8.2], [12.0, 12.9], [12.0, 21.1], [20.6, 16.3]];
        match self {
            Icon::ViewTop => Some(&TOP),
            Icon::ViewFront => Some(&FRONT),
            Icon::ViewRight => Some(&RIGHT),
            _ => None,
        }
    }
}

/// Paint an icon inside `rect`, preserving Lucide's 24-unit optical grid.
pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height());
    if side < 2.0 {
        return;
    }
    let scale = side / 24.0;
    let origin = rect.center() - Vec2::splat(side * 0.5);
    let point = |p: &[f32; 2]| origin + Vec2::new(p[0], p[1]) * scale;
    let width = (2.0 * scale).max(1.1);
    let stroke = Stroke::new(width, color);

    if let Some(face) = icon.view_face() {
        painter.add(Shape::convex_polygon(
            face.iter().map(point).collect(),
            color.gamma_multiply(0.22),
            Stroke::NONE,
        ));
    }

    for subpath in lucide::paths(icon) {
        if subpath.len() < 2 {
            continue;
        }
        let points: Vec<Pos2> = subpath.iter().map(point).collect();
        painter.add(Shape::line(points.clone(), stroke));
        // Lucide uses round caps; small end caps keep the same silhouette at
        // every size without tessellating a full join circle per vertex.
        if width > 1.2 && subpath.first() != subpath.last() {
            painter.add(Shape::circle_filled(points[0], width * 0.5, color));
            painter.add(Shape::circle_filled(
                *points.last().unwrap_or(&points[0]),
                width * 0.5,
                color,
            ));
        }
    }
}

/// Square icon button at the density control height (22 px dense, 28 px
/// comfortable), so it lines up with buttons, fields and the segmented bar.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, active: bool, tooltip: &str) -> Response {
    let size = theme::tokens_for(ui).semantic.scale.control;
    icon_button_sized(ui, icon, size, active, tooltip)
}

pub fn icon_button_sized(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    active: bool,
    tooltip: &str,
) -> Response {
    let t = theme::tokens_for(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let fill = if active {
        theme::accent_faint()
    } else if pressed {
        theme::bg_pressed()
    } else if hovered {
        theme::bg_pressed()
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(theme::SHAPE_S), fill);
    }
    // The glyph scales with the font factor and never leaves a 3 px inset.
    let icon_side = (size * 0.68 * t.font_scale)
        .round()
        .clamp(9.0, (size - 6.0).max(9.0));
    paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(icon_side)),
        icon,
        if active {
            theme::accent()
        } else if hovered {
            theme::text_primary()
        } else {
            theme::text_muted()
        },
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

/// Height of one dense shelf tool cell: a 20 px icon above an 11 px caption.
/// The installed cell and icon sizes are `components.bars.shelf_cell` and
/// `shelf_icon`, which scale with the font factor.
#[allow(dead_code)]
pub const TOOL_CELL_HEIGHT: f32 = crate::tokens::BAR_DENSE.shelf_cell;
const TOOL_LABEL_SIZE: f32 = 11.0;

/// The caption is painted on one line at 11 px, never smaller. A long name
/// falls back to its first word ("Geometry Light" -> "Geometry"), which the
/// hover text still spells out in full. A word cut with "…" reads as broken,
/// so it is never used.
fn tool_caption(
    painter: &egui::Painter,
    label: &str,
    max_label_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let font = theme::regular(TOOL_LABEL_SIZE);
    let mut shown = label.to_owned();
    let mut galley = painter.layout_no_wrap(shown.clone(), font.clone(), theme::text_muted());
    if galley.size().x > max_label_width
        && let Some(first) = label.split_whitespace().next()
        && first.chars().count() > 1
    {
        shown = first.to_string();
        galley = painter.layout_no_wrap(shown.clone(), font.clone(), theme::text_muted());
    }
    if galley.size().x > max_label_width
        && let Some(head) = shown.split('-').next()
        && head.chars().count() > 1
    {
        shown = head.to_string();
        galley = painter.layout_no_wrap(shown, font, theme::text_muted());
    }
    galley
}

/// Width of one shelf tool cell, so the row can fit whole tools only.
pub fn tool_cell_width(ui: &egui::Ui, label: &str, max_label_width: f32) -> f32 {
    let galley = tool_caption(ui.painter(), label, max_label_width);
    (galley.size().x + crate::tokens::space::S5)
        .clamp(36.0, 150.0)
        .ceil()
}

/// Shelf tool cell: Lucide mark above a single-line label.
pub fn tool_button(
    ui: &mut egui::Ui,
    icon: Icon,
    label: &str,
    active: bool,
    enabled: bool,
    tooltip: &str,
    max_label_width: f32,
) -> Response {
    let bars = theme::tokens_for(ui).components.bars;
    let galley = tool_caption(ui.painter(), label, max_label_width);
    let width = tool_cell_width(ui, label, max_label_width);
    let height = bars.shelf_cell;
    let icon_side = bars.shelf_icon;
    let sense = if enabled {
        // Click creates the node; the shelf also starts a drag payload so the
        // tool can be dropped on the network at a chosen position.
        Sense::click_and_drag()
    } else {
        // Reference-only entries still accept a click so the status snackbar
        // can explain what is missing. They never start a drag payload.
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();

    let fill = if active {
        theme::accent_faint()
    } else if pressed {
        theme::bg_pressed()
    } else if hovered {
        theme::bg_pressed()
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(1.0, 1.0)),
            egui::CornerRadius::same(theme::SHAPE_S),
            fill,
        );
    }

    paint(
        ui.painter(),
        Rect::from_center_size(
            egui::pos2(
                rect.center().x,
                rect.top() + crate::tokens::space::S1 + icon_side * 0.5,
            ),
            Vec2::splat(icon_side),
        ),
        icon,
        if active {
            theme::accent()
        } else if hovered {
            theme::text_primary()
        } else if enabled {
            theme::text_muted()
        } else {
            theme::text_muted().gamma_multiply(0.45)
        },
    );
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.bottom() - crate::tokens::space::S1 - galley.size().y,
        ),
        galley,
        if active {
            theme::text_primary()
        } else if hovered {
            theme::text_muted()
        } else if enabled {
            theme::text_muted().gamma_multiply(0.86)
        } else {
            theme::text_muted().gamma_multiply(0.38)
        },
    );
    if enabled {
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tooltip)
    } else {
        response.on_hover_text(format!("{tooltip} · reference only"))
    }
}
