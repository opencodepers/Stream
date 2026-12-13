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

/// Square icon button, 26 px by default.
pub fn icon_button(ui: &mut egui::Ui, icon: Icon, active: bool, tooltip: &str) -> Response {
    icon_button_sized(ui, icon, 26.0, active, tooltip)
}

pub fn icon_button_sized(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    active: bool,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let fill = if active {
        theme::PRIMARY_CONTAINER
    } else if pressed {
        theme::FILL_NORMAL
    } else if hovered {
        theme::FILL_SUBTLE
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(theme::SHAPE_S), fill);
    }
    let icon_side = (size * 0.66).clamp(13.0, 20.0);
    paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(icon_side)),
        icon,
        if active {
            theme::PRIMARY
        } else if hovered {
            theme::ON_SURFACE
        } else {
            theme::ON_SURFACE_VARIANT
        },
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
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
    // The caption must fit the cell on one line with no ellipsis mid-word.
    // Try the full name at the label size, then a step smaller, then the
    // written short name ("Geometry Light" -> "Geometry"), which is what the
    // hover text still spells out in full. A partial word with "…" reads as a
    // broken label, so it is never used.
    let mut shown = label.to_owned();
    let mut size = 10.0;
    let mut galley = ui.painter().layout_no_wrap(
        shown.clone(),
        theme::regular(size),
        theme::ON_SURFACE_VARIANT,
    );
    for smaller in [9.0, 8.5] {
        if galley.size().x <= max_label_width {
            break;
        }
        size = smaller;
        galley = ui.painter().layout_no_wrap(
            shown.clone(),
            theme::regular(size),
            theme::ON_SURFACE_VARIANT,
        );
    }
    if galley.size().x > max_label_width
        && let Some(first) = label.split_whitespace().next()
        && first.chars().count() > 1
    {
        shown = first.to_string();
        galley = ui.painter().layout_no_wrap(
            shown.clone(),
            theme::regular(size),
            theme::ON_SURFACE_VARIANT,
        );
    }
    while galley.size().x > max_label_width && size > 7.5 {
        size = (size - 0.5).max(7.5);
        galley = ui.painter().layout_no_wrap(
            shown.clone(),
            theme::regular(size),
            theme::ON_SURFACE_VARIANT,
        );
    }
    let width = (galley.size().x + 14.0).clamp(46.0, max_label_width + 14.0);
    let sense = if enabled {
        // Click creates the node; the shelf also starts a drag payload so the
        // tool can be dropped on the network at a chosen position.
        Sense::click_and_drag()
    } else {
        // Reference-only entries still accept a click so the status snackbar
        // can explain what is missing. They never start a drag payload.
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 44.0), sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();

    let fill = if active {
        theme::PRIMARY_CONTAINER
    } else if pressed {
        theme::FILL_NORMAL
    } else if hovered {
        theme::FILL_SUBTLE
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(1.0, 2.0)),
            egui::CornerRadius::same(theme::SHAPE_S),
            fill,
        );
    }

    paint(
        ui.painter(),
        Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + 16.0),
            Vec2::splat(18.0),
        ),
        icon,
        if active {
            theme::PRIMARY
        } else if hovered {
            theme::ON_SURFACE
        } else if enabled {
            theme::ON_SURFACE_VARIANT
        } else {
            theme::ON_SURFACE_VARIANT.gamma_multiply(0.45)
        },
    );
    ui.painter().galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.bottom() - 13.0,
        ),
        galley,
        if active {
            theme::ON_SURFACE
        } else if hovered {
            theme::ON_SURFACE_VARIANT
        } else if enabled {
            theme::ON_SURFACE_VARIANT.gamma_multiply(0.86)
        } else {
            theme::ON_SURFACE_VARIANT.gamma_multiply(0.38)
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
