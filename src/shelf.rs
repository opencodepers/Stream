//! Shelf tab metadata and the operators available from each shelf.

use crate::graph::{Graph, NodeId};
use crate::icons::Icon;
use crate::nodes::NodeKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfTab {
    Create,
    Modify,
    Model,
    Polygons,
    Deform,
    Texture,
    Rigging,
    Character,
    Constraints,
    Hair,
    Guides,
    Terrain,
    Simplify,
    Volume,
    New,
}

impl ShelfTab {
    pub fn label(self) -> &'static str {
        match self {
            ShelfTab::Create => "Create",
            ShelfTab::Modify => "Modify",
            ShelfTab::Model => "Model",
            ShelfTab::Polygons => "Polyg.",
            ShelfTab::Deform => "Deform",
            ShelfTab::Texture => "Texture",
            ShelfTab::Rigging => "Rigging",
            ShelfTab::Character => "Char.",
            ShelfTab::Constraints => "Const.",
            ShelfTab::Hair => "Hair",
            ShelfTab::Guides => "Guid.",
            ShelfTab::Terrain => "Terra.",
            ShelfTab::Simplify => "Simpl.",
            ShelfTab::Volume => "Volume",
            ShelfTab::New => "New…",
        }
    }
}

pub const PRIMARY_TABS: [ShelfTab; 15] = [
    ShelfTab::Create,
    ShelfTab::Modify,
    ShelfTab::Model,
    ShelfTab::Polygons,
    ShelfTab::Deform,
    ShelfTab::Texture,
    ShelfTab::Rigging,
    ShelfTab::Character,
    ShelfTab::Constraints,
    ShelfTab::Hair,
    ShelfTab::Guides,
    ShelfTab::Terrain,
    ShelfTab::Simplify,
    ShelfTab::Volume,
    ShelfTab::New,
];

/// Network-context tabs shown to the right of the shelf tabs.
pub const CONTEXTS: [&str; 17] = [
    "Lop", "Colli.", "Part.", "Grains", "Vellum", "MPM", "Rig...", "Part...", "Visc...", "Oce...",
    "SOP...", "SOP...", "DOP...", "FEM", "Wires", "Cro...", "Driv...",
];

/// Houdini's shelf row also exposes network contexts. Stream is a SOP engine,
/// so every context opens the closest real SOP toolset instead of creating a
/// fake Vellum/DOP/LOP node. The status line says which solver is not included.
pub fn context_shelf(index: usize) -> ShelfTab {
    match index {
        0 => ShelfTab::Texture,     // LOP: materials and lookdev
        1 => ShelfTab::Polygons,    // Collisions: polygon cleanup
        2 => ShelfTab::Model,       // Particles: points and merging
        3 => ShelfTab::Model,       // Grains: points/scatter
        4 => ShelfTab::Deform,      // Vellum: deformation tools
        5 => ShelfTab::Volume,      // MPM: volume tools
        6 => ShelfTab::Rigging,     // Rigging
        7 => ShelfTab::Model,       // Particles
        8 => ShelfTab::Deform,      // Viscous: deformation
        9 => ShelfTab::Terrain,     // Ocean: terrain/height fields
        10 => ShelfTab::Model,      // SOP
        11 => ShelfTab::Create,     // SOP
        12 => ShelfTab::Modify,     // DOP: modifier tools
        13 => ShelfTab::Polygons,   // FEM: topology tools
        14 => ShelfTab::Hair,       // Wires
        15 => ShelfTab::Character,  // Crowd
        _ => ShelfTab::Constraints, // Driven
    }
}

/// The header text shown above a context shelf. It names the context and the
/// concrete solver or data model Stream does not implement, so the reference
/// tab never implies it is a working solver of that kind.
pub fn context_header(index: usize) -> String {
    format!("{} · SOP · {}", CONTEXTS[index], context_notice(index))
}

/// Short, persistent notice printed beside the active context shelf. The
/// longer hint goes to the status line. A non-SOP context names the concrete
/// solver or data model Stream does not implement; it never implies the tab is
/// a working solver of that kind.
pub fn context_notice(index: usize) -> &'static str {
    match index {
        0 => "no USD stage",
        1 => "no collision solver",
        2 | 7 => "no particle solver",
        3 => "no grain solver",
        4 => "no Vellum solver",
        5 => "no MPM solver",
        6 => "no rig data model",
        8 => "no viscous solver",
        9 => "no ocean solver",
        10 | 11 => "native SOP tools",
        12 => "no dynamics solver",
        13 => "no FEM solver",
        14 => "no hair guide model",
        15 => "no crowd solver",
        16 => "no constraint solver",
        _ => "native SOP tools",
    }
}

pub fn context_hint(index: usize) -> &'static str {
    match index {
        0 => "LOP context · material and lookdev SOPs (USD authoring is not included)",
        1 => "Collisions context · polygon and topology SOPs (collision solver is not included)",
        2 => "Particles context · point and merge SOPs (particle solver is not included)",
        3 => "Grains context · scatter and copy SOPs (grain solver is not included)",
        4 => "Vellum context · deformation SOPs (cloth solver is not included)",
        5 => "MPM context · volume SOPs (MPM solver is not included)",
        6 => "Rigging context · SOP rigging controls (rig data model is not included)",
        7 => "Particles context · point SOPs (particle solver is not included)",
        8 => "Viscous context · deformation SOPs (viscous solver is not included)",
        9 => "Ocean context · terrain SOPs (ocean solver is not included)",
        10 | 11 => "SOP context · the native operator shelf",
        12 => "DOP context · modifier SOPs (dynamics solver is not included)",
        13 => "FEM context · topology SOPs (FEM solver is not included)",
        14 => "Wires context · hair and curve SOPs (hair guide data model is not included)",
        15 => "Crowd context · character SOPs (crowd solver is not included)",
        16 => "Driven context · constraint-style SOPs (constraint solver is not included)",
        _ => "SOP context · the native operator shelf",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShelfTool {
    pub label: &'static str,
    pub icon: Icon,
    pub kind: Option<NodeKind>,
    /// Optional title override for tools represented by a compatible SOP.
    pub title: Option<&'static str>,
    /// Initial enum value for a node with presets, such as a Light type.
    pub preset: usize,
    /// Why this reference-only entry cannot create a node. `None` means the
    /// entry is backed by a real `NodeKind` and creates one when activated.
    pub unavailable: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfGesture {
    Click(ShelfTool),
    Drag(ShelfTool),
}

impl ShelfTool {
    /// Hover text: the label for a real tool, or the concrete missing
    /// capability for a reference-only entry.
    pub fn tooltip(self) -> &'static str {
        self.unavailable.unwrap_or(self.label)
    }

    /// Draw the real shelf cell for one frame and report the user gesture it
    /// received. A supported entry starts an egui drag payload on a drag and
    /// returns [`ShelfGesture::Drag`]; clicking returns [`ShelfGesture::Click`].
    /// Reference-only entries are click-only and never install a drag payload.
    /// The app's shelf renders through this shim, so a headless test exercises
    /// the same widget, sense and payload code as the running UI.
    pub fn gesture(
        self,
        ui: &mut egui::Ui,
        max_label_width: f32,
    ) -> (egui::Response, Option<ShelfGesture>) {
        let response = crate::icons::tool_button(
            ui,
            self.icon,
            self.label,
            false,
            self.kind.is_some(),
            self.tooltip(),
            max_label_width,
        );
        let gesture = if response.drag_started() {
            egui::DragAndDrop::set_payload(ui.ctx(), self);
            Some(ShelfGesture::Drag(self))
        } else if response.clicked() {
            Some(ShelfGesture::Click(self))
        } else {
            None
        };
        (response, gesture)
    }

    /// Create this entry's real node at `pos`. Reference-only entries create
    /// nothing and return the concrete missing capability. This is the headless
    /// path shared by a shelf click and a drop on the Network pane.
    pub fn activate(
        self,
        graph: &mut Graph,
        selected: &mut Option<NodeId>,
        pos: [f32; 2],
    ) -> Result<NodeId, &'static str> {
        let kind = self.kind.ok_or_else(|| {
            self.unavailable
                .unwrap_or("This shelf entry has no implementation in Stream yet.")
        })?;
        Ok(graph.insert_sop(selected, kind, self.title, Some(self.preset), pos))
    }
}

const fn tool(label: &'static str, icon: Icon, kind: NodeKind) -> ShelfTool {
    ShelfTool {
        label,
        icon,
        kind: Some(kind),
        title: None,
        preset: 0,
        unavailable: None,
    }
}

const fn alias(label: &'static str, icon: Icon, kind: NodeKind, title: &'static str) -> ShelfTool {
    ShelfTool {
        label,
        icon,
        kind: Some(kind),
        title: Some(title),
        preset: 0,
        unavailable: None,
    }
}

const fn light(label: &'static str, icon: Icon, preset: usize) -> ShelfTool {
    ShelfTool {
        label,
        icon,
        kind: Some(NodeKind::Light),
        title: None,
        preset,
        unavailable: None,
    }
}

const fn unavailable(label: &'static str, icon: Icon, reason: &'static str) -> ShelfTool {
    ShelfTool {
        label,
        icon,
        kind: None,
        title: None,
        preset: 0,
        unavailable: Some(reason),
    }
}

const CREATE: [ShelfTool; 26] = [
    tool("Box", Icon::Box, NodeKind::Box),
    tool("Sphere", Icon::Sphere, NodeKind::Sphere),
    tool("Tube", Icon::Tube, NodeKind::Tube),
    tool("Torus", Icon::Torus, NodeKind::Torus),
    tool("Grid", Icon::Grid, NodeKind::Grid),
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Line", Icon::Line, NodeKind::Line),
    tool("Circle", Icon::Circle, NodeKind::Circle),
    unavailable(
        "Curve Bezier",
        Icon::Curve,
        "Curve Bezier needs an editable Bezier-curve SOP; only Line and Circle are implemented",
    ),
    unavailable(
        "Draw Curve",
        Icon::Pencil,
        "Draw Curve needs an interactive viewport curve-editing tool; it is not implemented",
    ),
    tool("Path", Icon::Path, NodeKind::Path),
    alias("Spray Paint", Icon::Spray, NodeKind::Scatter, "Spray Paint"),
    tool("Font", Icon::Text, NodeKind::Font),
    tool("Platonic Solid", Icon::Polyhedron, NodeKind::Platonic),
    tool("Camera", Icon::Camera, NodeKind::Camera),
    light("Point Light", Icon::PointLight, 0),
    light("Spot Light", Icon::SpotLight, 1),
    light("Area Light", Icon::AreaLight, 3),
    unavailable(
        "Geometry Light",
        Icon::GeometryLight,
        "Geometry Light needs mesh-area light sampling; the renderer samples analytic lights only",
    ),
    unavailable(
        "Volume Light",
        Icon::VolumeLight,
        "Volume Light needs participating-volume scattering; the renderer has no volume pass",
    ),
    light("Distant Light", Icon::DistantLight, 2),
    light("Environment Light", Icon::EnvironmentLight, 5),
    unavailable(
        "GL Light",
        Icon::GlLight,
        "GL Light needs Houdini's GL light shader model; the wgpu renderer does not implement it",
    ),
    unavailable(
        "Caustic Light",
        Icon::CausticLight,
        "Caustic Light needs a photon/caustic pass; the renderer has no caustic simulation",
    ),
    unavailable(
        "Portal Light",
        Icon::PortalLight,
        "Portal Light needs portal geometry and importance sampling; portals are not implemented",
    ),
    light("Ambient Light", Icon::AmbientLight, 4),
];

const MODIFY: [ShelfTool; 32] = [
    tool("Transform", Icon::Move, NodeKind::Transform),
    tool("Bend", Icon::Curve, NodeKind::Bend),
    tool("Twist", Icon::Rotate, NodeKind::Twist),
    tool("Taper", Icon::Scale, NodeKind::Taper),
    tool("Mountain", Icon::Polyhedron, NodeKind::Mountain),
    tool("Noise", Icon::Spray, NodeKind::Noise),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
    tool("Subdivide", Icon::Grid, NodeKind::Subdivide),
    tool("Color", Icon::Material, NodeKind::Color),
    tool("Normal", Icon::Line, NodeKind::Normal),
    tool("Mirror", Icon::Frame, NodeKind::Mirror),
    tool("Attribute Adjust", Icon::Tree, NodeKind::AttributeAdjust),
    tool("Group Create", Icon::Group, NodeKind::GroupCreate),
    tool("Resample", Icon::Grid, NodeKind::Resample),
    tool("Carve", Icon::Curve, NodeKind::Carve),
    tool("Reverse", Icon::Line, NodeKind::Reverse),
    tool("Delete", Icon::Close, NodeKind::Delete),
    tool("Fuse", Icon::Group, NodeKind::Fuse),
    tool("Attribute Delete", Icon::Tree, NodeKind::AttributeDelete),
    tool("Attribute Rename", Icon::Tree, NodeKind::AttributeRename),
    tool("Attribute Noise", Icon::Spray, NodeKind::AttributeNoise),
    tool("Peak", Icon::Scale, NodeKind::Peak),
    tool(
        "Copy and Transform",
        Icon::CopyToPoints,
        NodeKind::CopyAndTransform,
    ),
    tool("UV Project", Icon::Grid, NodeKind::UvProject),
    tool("Attribute Wrangle", Icon::Line, NodeKind::AttributeWrangle),
    tool("Attribute Copy", Icon::Tree, NodeKind::AttributeCopy),
    tool("Measure", Icon::Grid, NodeKind::Measure),
    tool("Sort", Icon::Snap, NodeKind::Sort),
    tool("Group Combine", Icon::Group, NodeKind::GroupCombine),
    tool(
        "Attribute Transfer",
        Icon::Tree,
        NodeKind::AttributeTransfer,
    ),
    tool("Clip", Icon::Box, NodeKind::Clip),
    tool("Group Expand", Icon::Group, NodeKind::GroupExpand),
];

const MODEL: [ShelfTool; 13] = [
    tool("Box", Icon::Box, NodeKind::Box),
    tool("Sphere", Icon::Sphere, NodeKind::Sphere),
    tool("Tube", Icon::Tube, NodeKind::Tube),
    tool("Torus", Icon::Torus, NodeKind::Torus),
    tool("Grid", Icon::Grid, NodeKind::Grid),
    tool("Line", Icon::Line, NodeKind::Line),
    tool("Circle", Icon::Circle, NodeKind::Circle),
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Merge", Icon::Group, NodeKind::Merge),
    tool("Copy to Points", Icon::CopyToPoints, NodeKind::CopyToPoints),
    tool("Scatter", Icon::Spray, NodeKind::Scatter),
    tool("Sweep", Icon::Curve, NodeKind::Sweep),
    tool("Extrude", Icon::Box, NodeKind::Extrude),
];

const POLYGONS: [ShelfTool; 12] = [
    tool("Subdivide", Icon::Grid, NodeKind::Subdivide),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
    tool("Blast", Icon::Close, NodeKind::Blast),
    tool("Normal", Icon::Line, NodeKind::Normal),
    tool("Merge", Icon::Group, NodeKind::Merge),
    tool("Extrude", Icon::Box, NodeKind::Extrude),
    tool("Sweep", Icon::Curve, NodeKind::Sweep),
    tool("Divide", Icon::Grid, NodeKind::Divide),
    tool("PolyReduce", Icon::Polyhedron, NodeKind::PolyReduce),
    tool("PolyCap", Icon::Frame, NodeKind::PolyCap),
    tool("PolyExtrude", Icon::Box, NodeKind::PolyExtrude),
    tool("Switch", Icon::Snap, NodeKind::Switch),
];

const DEFORM: [ShelfTool; 6] = [
    tool("Twist", Icon::Rotate, NodeKind::Twist),
    tool("Bend", Icon::Curve, NodeKind::Bend),
    tool("Taper", Icon::Scale, NodeKind::Taper),
    tool("Mountain", Icon::Polyhedron, NodeKind::Mountain),
    tool("Noise", Icon::Spray, NodeKind::Noise),
    tool("Transform", Icon::Move, NodeKind::Transform),
];

const TEXTURE: [ShelfTool; 3] = [
    tool("Color", Icon::Material, NodeKind::Color),
    tool("Attribute", Icon::Tree, NodeKind::Attribute),
    tool("Normal", Icon::Line, NodeKind::Normal),
];

const RIGGING: [ShelfTool; 4] = [
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Transform", Icon::Move, NodeKind::Transform),
    tool("Attribute", Icon::Tree, NodeKind::Attribute),
    tool("Switch", Icon::Snap, NodeKind::Switch),
];

const CHARACTER: [ShelfTool; 4] = [
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Transform", Icon::Move, NodeKind::Transform),
    tool("Merge", Icon::Group, NodeKind::Merge),
    tool("Switch", Icon::Snap, NodeKind::Switch),
];

const CONSTRAINTS: [ShelfTool; 4] = [
    tool("Merge", Icon::Group, NodeKind::Merge),
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Switch", Icon::Snap, NodeKind::Switch),
    tool("Blast", Icon::Close, NodeKind::Blast),
];

const HAIR: [ShelfTool; 4] = [
    tool("Line", Icon::Line, NodeKind::Line),
    tool("Scatter", Icon::Spray, NodeKind::Scatter),
    tool("Copy to Points", Icon::CopyToPoints, NodeKind::CopyToPoints),
    tool("Sweep", Icon::Curve, NodeKind::Sweep),
];

const GUIDES: [ShelfTool; 4] = [
    tool("Line", Icon::Line, NodeKind::Line),
    tool("Circle", Icon::Circle, NodeKind::Circle),
    tool("Grid", Icon::Grid, NodeKind::Grid),
    tool("Null", Icon::Null, NodeKind::Null),
];

const TERRAIN: [ShelfTool; 4] = [
    tool("Mountain", Icon::Polyhedron, NodeKind::Mountain),
    tool("Noise", Icon::Spray, NodeKind::Noise),
    tool("Grid", Icon::Grid, NodeKind::Grid),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
];

const SIMPLIFY: [ShelfTool; 5] = [
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Blast", Icon::Close, NodeKind::Blast),
    tool("Subdivide", Icon::Grid, NodeKind::Subdivide),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
    tool("Switch", Icon::Snap, NodeKind::Switch),
];

const VOLUME: [ShelfTool; 4] = [
    tool("Box", Icon::Box, NodeKind::Box),
    tool("Sphere", Icon::Sphere, NodeKind::Sphere),
    tool("Mountain", Icon::Polyhedron, NodeKind::Mountain),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
];

const NEW: [ShelfTool; 74] = [
    tool("File", Icon::Search, NodeKind::File),
    tool("Box", Icon::Box, NodeKind::Box),
    tool("Sphere", Icon::Sphere, NodeKind::Sphere),
    tool("Grid", Icon::Grid, NodeKind::Grid),
    tool("Torus", Icon::Torus, NodeKind::Torus),
    tool("Tube", Icon::Tube, NodeKind::Tube),
    tool("Cone", Icon::Polyhedron, NodeKind::Cone),
    tool("Circle", Icon::Circle, NodeKind::Circle),
    tool("Line", Icon::Line, NodeKind::Line),
    tool("Path", Icon::Path, NodeKind::Path),
    tool("Font", Icon::Text, NodeKind::Font),
    tool("Platonic Solid", Icon::Polyhedron, NodeKind::Platonic),
    tool("Camera", Icon::Camera, NodeKind::Camera),
    tool("Light", Icon::PointLight, NodeKind::Light),
    tool("Transform", Icon::Move, NodeKind::Transform),
    tool("Mountain", Icon::Polyhedron, NodeKind::Mountain),
    tool("Noise", Icon::Spray, NodeKind::Noise),
    tool("Twist", Icon::Rotate, NodeKind::Twist),
    tool("Bend", Icon::Curve, NodeKind::Bend),
    tool("Taper", Icon::Scale, NodeKind::Taper),
    tool("Color", Icon::Material, NodeKind::Color),
    tool("Normal", Icon::Line, NodeKind::Normal),
    tool("Subdivide", Icon::Grid, NodeKind::Subdivide),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
    tool("Mirror", Icon::Frame, NodeKind::Mirror),
    tool("Attribute", Icon::Tree, NodeKind::Attribute),
    tool("Attribute Adjust", Icon::Tree, NodeKind::AttributeAdjust),
    tool("Group Create", Icon::Group, NodeKind::GroupCreate),
    tool("Resample", Icon::Grid, NodeKind::Resample),
    tool("Carve", Icon::Curve, NodeKind::Carve),
    tool("Reverse", Icon::Line, NodeKind::Reverse),
    tool("Delete", Icon::Close, NodeKind::Delete),
    tool("Fuse", Icon::Group, NodeKind::Fuse),
    tool("Attribute Delete", Icon::Tree, NodeKind::AttributeDelete),
    tool("Attribute Rename", Icon::Tree, NodeKind::AttributeRename),
    tool("Attribute Noise", Icon::Spray, NodeKind::AttributeNoise),
    tool("Peak", Icon::Scale, NodeKind::Peak),
    tool(
        "Copy and Transform",
        Icon::CopyToPoints,
        NodeKind::CopyAndTransform,
    ),
    tool("UV Project", Icon::Grid, NodeKind::UvProject),
    tool("Attribute Wrangle", Icon::Line, NodeKind::AttributeWrangle),
    tool("Attribute Copy", Icon::Tree, NodeKind::AttributeCopy),
    tool("Measure", Icon::Grid, NodeKind::Measure),
    tool("Sort", Icon::Snap, NodeKind::Sort),
    tool("Group Combine", Icon::Group, NodeKind::GroupCombine),
    tool(
        "Attribute Transfer",
        Icon::Tree,
        NodeKind::AttributeTransfer,
    ),
    tool("Clip", Icon::Box, NodeKind::Clip),
    tool("Group Expand", Icon::Group, NodeKind::GroupExpand),
    tool("Divide", Icon::Grid, NodeKind::Divide),
    tool("PolyReduce", Icon::Polyhedron, NodeKind::PolyReduce),
    tool("PolyCap", Icon::Frame, NodeKind::PolyCap),
    tool("PolyExtrude", Icon::Box, NodeKind::PolyExtrude),
    tool("Capsule", Icon::Tube, NodeKind::Capsule),
    tool("Add", Icon::Line, NodeKind::Add),
    tool("Clean", Icon::Spray, NodeKind::Clean),
    tool("Attribute Blur", Icon::Spray, NodeKind::AttributeBlur),
    tool("Group Rename", Icon::Tree, NodeKind::GroupRename),
    tool("Group Delete", Icon::Close, NodeKind::GroupDelete),
    tool("Group Copy", Icon::Group, NodeKind::GroupCopy),
    tool("Enumerate", Icon::Tree, NodeKind::Enumerate),
    tool("Boolean", Icon::Polyhedron, NodeKind::Boolean),
    tool("Merge", Icon::Group, NodeKind::Merge),
    tool("Copy to Points", Icon::CopyToPoints, NodeKind::CopyToPoints),
    tool("Scatter", Icon::Spray, NodeKind::Scatter),
    tool("Switch", Icon::Snap, NodeKind::Switch),
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Blast", Icon::Close, NodeKind::Blast),
    tool("Sweep", Icon::Curve, NodeKind::Sweep),
    tool("Extrude", Icon::Box, NodeKind::Extrude),
    tool("Remesh", Icon::Polyhedron, NodeKind::Remesh),
    tool("PolyBevel", Icon::Frame, NodeKind::PolyBevel),
    tool("Dissolve", Icon::Tree, NodeKind::Dissolve),
    tool("UV Unwrap", Icon::Grid, NodeKind::UvUnwrap),
    tool("For-Each", Icon::Loop, NodeKind::ForEach),
    tool("Subnet", Icon::Group, NodeKind::Subnet),
];

pub fn tools(tab: ShelfTab) -> &'static [ShelfTool] {
    match tab {
        ShelfTab::Create => &CREATE,
        ShelfTab::Modify => &MODIFY,
        ShelfTab::Model => &MODEL,
        ShelfTab::Polygons => &POLYGONS,
        ShelfTab::Deform => &DEFORM,
        ShelfTab::Texture => &TEXTURE,
        ShelfTab::Rigging => &RIGGING,
        ShelfTab::Character => &CHARACTER,
        ShelfTab::Constraints => &CONSTRAINTS,
        ShelfTab::Hair => &HAIR,
        ShelfTab::Guides => &GUIDES,
        ShelfTab::Terrain => &TERRAIN,
        ShelfTab::Simplify => &SIMPLIFY,
        ShelfTab::Volume => &VOLUME,
        ShelfTab::New => &NEW,
    }
}

/// Shelf icon for a node type, used by the New shelf and tree lists.
pub fn node_icon(kind: NodeKind) -> Icon {
    match kind {
        NodeKind::File => Icon::Search,
        NodeKind::Box => Icon::Box,
        NodeKind::Sphere => Icon::Sphere,
        NodeKind::Grid => Icon::Grid,
        NodeKind::Torus => Icon::Torus,
        NodeKind::Tube => Icon::Tube,
        NodeKind::Cone => Icon::Polyhedron,
        NodeKind::Circle => Icon::Circle,
        NodeKind::Line => Icon::Line,
        NodeKind::Path => Icon::Path,
        NodeKind::Font => Icon::Text,
        NodeKind::Platonic => Icon::Polyhedron,
        NodeKind::Camera => Icon::Camera,
        NodeKind::Light => Icon::PointLight,
        NodeKind::Transform => Icon::Move,
        NodeKind::Mountain => Icon::Polyhedron,
        NodeKind::Noise => Icon::Spray,
        NodeKind::Twist => Icon::Rotate,
        NodeKind::Bend => Icon::Curve,
        NodeKind::Taper => Icon::Scale,
        NodeKind::Color => Icon::Material,
        NodeKind::Normal => Icon::Line,
        NodeKind::Subdivide => Icon::Grid,
        NodeKind::Smooth => Icon::Shaded,
        NodeKind::Mirror => Icon::Frame,
        NodeKind::Attribute => Icon::Tree,
        NodeKind::AttributeAdjust => Icon::Tree,
        NodeKind::GroupCreate => Icon::Group,
        NodeKind::Resample => Icon::Grid,
        NodeKind::Carve => Icon::Curve,
        NodeKind::Reverse => Icon::Line,
        NodeKind::Delete => Icon::Close,
        NodeKind::Fuse => Icon::Group,
        NodeKind::AttributeDelete => Icon::Tree,
        NodeKind::AttributeRename => Icon::Tree,
        NodeKind::AttributeNoise => Icon::Spray,
        NodeKind::Peak => Icon::Scale,
        NodeKind::CopyAndTransform => Icon::CopyToPoints,
        NodeKind::UvProject => Icon::Grid,
        NodeKind::AttributeWrangle => Icon::Line,
        NodeKind::AttributeCopy => Icon::Tree,
        NodeKind::Measure => Icon::Grid,
        NodeKind::Sort => Icon::Snap,
        NodeKind::GroupCombine => Icon::Group,
        NodeKind::AttributeTransfer => Icon::Tree,
        NodeKind::Clip => Icon::Box,
        NodeKind::GroupExpand => Icon::Group,
        NodeKind::Divide => Icon::Grid,
        NodeKind::PolyReduce => Icon::Polyhedron,
        NodeKind::PolyCap => Icon::Frame,
        NodeKind::PolyExtrude => Icon::Box,
        NodeKind::Capsule => Icon::Tube,
        NodeKind::Add => Icon::Line,
        NodeKind::Clean => Icon::Spray,
        NodeKind::AttributeBlur => Icon::Spray,
        NodeKind::GroupRename => Icon::Tree,
        NodeKind::GroupDelete => Icon::Close,
        NodeKind::GroupCopy => Icon::Group,
        NodeKind::Enumerate => Icon::Tree,
        NodeKind::Boolean => Icon::Polyhedron,
        NodeKind::Merge => Icon::Group,
        NodeKind::CopyToPoints => Icon::CopyToPoints,
        NodeKind::Scatter => Icon::Spray,
        NodeKind::Switch => Icon::Snap,
        NodeKind::Null => Icon::Null,
        NodeKind::Blast => Icon::Close,
        NodeKind::Sweep => Icon::Curve,
        NodeKind::Extrude => Icon::Box,
        NodeKind::Remesh => Icon::Polyhedron,
        NodeKind::PolyBevel => Icon::Frame,
        NodeKind::Dissolve => Icon::Tree,
        NodeKind::UvUnwrap => Icon::Grid,
        NodeKind::ForEach => Icon::Loop,
        NodeKind::Subnet => Icon::Group,
        NodeKind::SubnetInput => Icon::Null,
    }
}

/// Every entry occurrence in the primary shelves and in each context shelf,
/// paired with a readable source label. Test-only so the activation suites
/// agree on exactly which entries they cover.
#[cfg(test)]
pub(crate) fn test_entries() -> Vec<(&'static str, ShelfTool)> {
    let mut entries = Vec::new();
    for tab in PRIMARY_TABS {
        for tool in tools(tab) {
            entries.push((tab.label(), *tool));
        }
    }
    for (index, source) in CONTEXTS.iter().enumerate() {
        for tool in tools(context_shelf(index)) {
            entries.push((*source, *tool));
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Graph;
    use crate::test_harness::{
        click_cell, context, drag_cell, drag_context_cell, pointer_button, shelf_row_frame,
    };

    #[test]
    fn the_new_shelf_lists_every_node_kind() {
        let new_tools = tools(ShelfTab::New);
        assert_eq!(new_tools.len(), NodeKind::ALL.len());
        for kind in NodeKind::ALL {
            assert!(
                new_tools.iter().any(|tool| tool.kind == Some(kind)),
                "{} is missing from the New shelf",
                kind.label()
            );
        }
    }

    #[test]
    fn every_context_maps_to_a_real_shelf_and_names_the_gap() {
        const NOTICES: [&str; 17] = [
            "no USD stage",
            "no collision solver",
            "no particle solver",
            "no grain solver",
            "no Vellum solver",
            "no MPM solver",
            "no rig data model",
            "no particle solver",
            "no viscous solver",
            "no ocean solver",
            "native SOP tools",
            "native SOP tools",
            "no dynamics solver",
            "no FEM solver",
            "no hair guide model",
            "no crowd solver",
            "no constraint solver",
        ];
        assert_eq!(NOTICES.len(), CONTEXTS.len());
        for (index, expected) in NOTICES.iter().enumerate() {
            let tab = context_shelf(index);
            assert!(!tools(tab).is_empty(), "context {index} has no tools");
            let notice = context_notice(index);
            let hint = context_hint(index);
            assert_eq!(notice, *expected, "context {index} notice");
            assert_eq!(
                context_header(index),
                format!("{} · SOP · {}", CONTEXTS[index], expected),
                "context {index} header"
            );
            assert!(!hint.is_empty(), "context {index} has no hint");
            if matches!(index, 10 | 11) {
                assert_eq!(notice, "native SOP tools", "context {index}");
            } else {
                assert!(
                    hint.contains("not included"),
                    "context {index} hint does not name the missing capability: {hint}"
                );
            }
        }
    }

    #[test]
    fn the_real_shelf_row_reports_a_click_and_creates_its_node() {
        let entries = tools(ShelfTab::Create);
        let tool = entries
            .iter()
            .copied()
            .find(|tool| tool.kind == Some(NodeKind::Box))
            .expect("Box entry");
        let ctx = context();
        let row = click_cell(&ctx, entries, tool, 0.0);
        assert!(
            row.rects.iter().any(|(_, rect)| rect.right() > 900.0),
            "the Create shelf should overflow the viewport so the ScrollArea is exercised"
        );
        assert_eq!(row.clicked, Some(tool));

        let mut graph = Graph::new();
        let mut selected = None;
        let (added, message) = crate::app::shelf_tool_outcome(&mut graph, &mut selected, tool);
        assert!(added);
        assert_eq!(message, "Added Box");
        let node = graph
            .node(selected.expect("Box selection"))
            .expect("created Box node");
        assert_eq!(node.kind, NodeKind::Box);
        assert_eq!(node.title, "Box");
        assert_eq!(node.params, crate::nodes::defaults(NodeKind::Box));
    }

    #[test]
    fn the_real_shelf_row_starts_a_drag_payload_only_for_supported_entries() {
        let entries = tools(ShelfTab::Create);
        let supported = entries
            .iter()
            .copied()
            .find(|tool| tool.kind == Some(NodeKind::Box))
            .expect("Box entry");
        let ctx = context();
        let (row, drag_pos) = drag_cell(&ctx, entries, supported, 0.0);
        assert_eq!(row.dragged, Some(supported));
        assert_eq!(
            egui::DragAndDrop::payload::<ShelfTool>(&ctx).map(|payload| *payload),
            Some(supported)
        );
        let row = shelf_row_frame(&ctx, entries, 0.4, vec![pointer_button(drag_pos, false)]);
        assert_eq!(
            row.clicked, None,
            "releasing a drag must not also fire a shelf click"
        );

        let unavailable = entries
            .iter()
            .copied()
            .find(|tool| tool.label == "Curve Bezier")
            .expect("Curve Bezier entry");
        let ctx = context();
        let (row, _) = drag_cell(&ctx, entries, unavailable, 0.0);
        assert_eq!(row.dragged, None);
        assert!(egui::DragAndDrop::payload::<ShelfTool>(&ctx).is_none());
    }

    #[test]
    fn a_context_shelf_row_starts_a_drag_payload_for_supported_entries() {
        let entries = tools(context_shelf(4));
        let tool = *entries.first().expect("context shelf must expose a tool");
        let ctx = context();
        let (row, _) = drag_context_cell(&ctx, entries, 4, tool, 0.0);
        assert_eq!(row.dragged, Some(tool));
        assert_eq!(
            egui::DragAndDrop::payload::<ShelfTool>(&ctx).map(|payload| *payload),
            Some(tool)
        );
    }

    #[test]
    fn a_reference_only_click_creates_nothing_and_surfaces_its_reason() {
        let entries = tools(ShelfTab::Create);
        let tool = entries
            .iter()
            .copied()
            .find(|tool| tool.label == "Curve Bezier")
            .expect("Curve Bezier entry");
        let ctx = context();
        let row = click_cell(&ctx, entries, tool, 0.0);
        assert!(
            row.rects.iter().any(|(_, rect)| rect.right() > 900.0),
            "the Create shelf should overflow the viewport so the ScrollArea is exercised"
        );
        assert_eq!(row.clicked, Some(tool));

        let mut graph = Graph::new();
        let mut selected = None;
        let (added, message) = crate::app::shelf_tool_outcome(&mut graph, &mut selected, tool);
        assert!(!added);
        assert!(message.starts_with(tool.label));
        assert!(!message.contains("is not available in Stream"));
        assert!(graph.nodes().is_empty());
        assert_eq!(selected, None);
    }

    #[test]
    fn reference_only_reasons_name_their_specific_capability() {
        let expected: [(&str, &[&str]); 7] = [
            ("Curve Bezier", &["Bezier", "Line", "Circle"]),
            (
                "Draw Curve",
                &["viewport", "curve-editing", "not implemented"],
            ),
            ("Geometry Light", &["mesh-area", "analytic"]),
            ("Volume Light", &["participating-volume", "volume pass"]),
            ("GL Light", &["GL light shader", "wgpu"]),
            ("Caustic Light", &["photon", "caustic"]),
            ("Portal Light", &["portal", "importance sampling"]),
        ];
        let mut seen = Vec::new();
        for tool in tools(ShelfTab::Create) {
            if tool.kind.is_some() {
                continue;
            }
            let keywords = expected
                .iter()
                .find(|(label, _)| *label == tool.label)
                .map(|(_, keywords)| *keywords)
                .unwrap_or_else(|| panic!("{} has no expected capability keywords", tool.label));
            assert!(
                tool.tooltip().starts_with(tool.label),
                "{} reason must identify the entry: {}",
                tool.label,
                tool.tooltip()
            );
            for keyword in keywords.iter().copied() {
                assert!(
                    tool.tooltip().contains(keyword),
                    "{} reason must mention {keyword}: {}",
                    tool.label,
                    tool.tooltip()
                );
            }
            seen.push(tool.label);
        }
        for (label, _) in expected {
            assert!(
                seen.contains(&label),
                "expected reference-only entry {label} is missing from the Create shelf"
            );
        }
    }

    #[test]
    fn supported_tools_have_a_kind_and_reference_tools_explain_themselves() {
        let mut supported = 0;
        let mut unavailable = 0;
        for tab in PRIMARY_TABS {
            for tool in tools(tab) {
                assert_eq!(
                    tool.kind.is_some(),
                    tool.unavailable.is_none(),
                    "{} has a kind and/or an unavailable reason",
                    tool.label
                );
                if tool.kind.is_some() {
                    supported += 1;
                    assert_eq!(tool.tooltip(), tool.label);
                } else {
                    unavailable += 1;
                    assert!(
                        tool.tooltip().len() >= 30,
                        "{} has no concrete missing capability",
                        tool.label
                    );
                    assert!(
                        !tool.tooltip().contains("is not available in Stream"),
                        "{} still uses the old generic notice",
                        tool.label
                    );
                }
            }
        }
        assert!(supported > 0);
        assert!(
            unavailable > 0,
            "the suite must cover reference-only shelf entries"
        );
    }

    #[test]
    fn activating_a_tool_at_a_drop_position_creates_the_same_real_node() {
        let mut checked = 0;
        for tab in PRIMARY_TABS {
            for tool in tools(tab) {
                let mut graph = Graph::new();
                let mut selected = None;
                match tool.activate(&mut graph, &mut selected, [120.0, 240.0]) {
                    Ok(id) => {
                        let node = graph.node(id).expect("a supported tool must create a node");
                        assert_eq!(node.kind, tool.kind.unwrap(), "{}", tool.label);
                        assert_eq!(node.pos, [120.0, 240.0], "{} drop position", tool.label);
                        assert_eq!(selected, Some(id), "{}", tool.label);
                        checked += 1;
                    }
                    Err(reason) => {
                        assert_eq!(tool.kind, None, "{} failed unexpectedly", tool.label);
                        assert!(graph.nodes().is_empty(), "{} created a node", tool.label);
                        assert!(reason.len() >= 30, "{}", tool.label);
                    }
                }
            }
        }
        assert!(
            checked >= NodeKind::ALL.len(),
            "every node kind must be creatable by a drop"
        );
    }
}
