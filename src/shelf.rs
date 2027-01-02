//! Shelf tab metadata and the operators available from each shelf.

use std::sync::OnceLock;

use crate::graph::{Graph, NodeId};
use crate::icons::Icon;
use crate::nodes::NodeKind;
use crate::sop_presets;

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
            ShelfTab::Polygons => "Polygons",
            ShelfTab::Deform => "Deform",
            ShelfTab::Texture => "Texture",
            ShelfTab::Rigging => "Rigging",
            ShelfTab::Character => "Character",
            ShelfTab::Constraints => "Constraints",
            ShelfTab::Hair => "Hair",
            ShelfTab::Guides => "Guides",
            ShelfTab::Terrain => "Terrain",
            ShelfTab::Simplify => "Simplify",
            ShelfTab::Volume => "Volume",
            ShelfTab::New => "New Node",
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
// Whole short names, never dotted abbreviations such as "Rig...": a tab that
// reads as a cut word is unreadable at any width. The row scrolls, so a longer
// name costs nothing.
pub const CONTEXTS: [&str; 17] = [
    "Lop",
    "Collisions",
    "Particles",
    "Grains",
    "Vellum",
    "MPM",
    "Rigging",
    "Points",
    "Viscous",
    "Ocean",
    "SOP Model",
    "SOP Create",
    "DOP",
    "FEM",
    "Wires",
    "Crowd",
    "Driven",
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
        13 => ShelfTab::Deform,     // FEM: soft body tools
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
        0 => "stage export only",
        1 => "no collision solver",
        2 | 7 => "no particle solver",
        3 => "no grain solver",
        4 => "Vellum solver included",
        5 => "MPM solver included",
        6 => "auto-rig and skin included",
        8 => "no viscous solver",
        9 => "ocean SOP included",
        10 | 11 => "native SOP tools",
        12 => "no dynamics solver",
        13 => "FEM solver included",
        14 => "hair guide SOP included",
        15 => "crowd solver included",
        16 => "no constraint solver",
        _ => "native SOP tools",
    }
}

pub fn context_hint(index: usize) -> &'static str {
    match index {
        0 => "LOP context · USD stage export and lookdev SOPs (no LOP network)",
        1 => "Collisions context · polygon and topology SOPs (collision solver is not included)",
        2 => "Particles context · point and merge SOPs (particle solver is not included)",
        3 => "Grains context · scatter and copy SOPs (grain solver is not included)",
        4 => "Vellum context · Vellum cloth solver plus deformation SOPs",
        5 => "MPM context · MPM snow and sand solver plus volume SOPs",
        6 => "Rigging context · automatic rig and skin SOP",
        7 => "Particles context · point SOPs (particle solver is not included)",
        8 => "Viscous context · deformation SOPs (viscous solver is not included)",
        9 => "Ocean context · Ocean and terrain SOPs",
        10 | 11 => "SOP context · the native operator shelf",
        12 => "DOP context · modifier SOPs (dynamics solver is not included)",
        13 => "FEM context · tetrahedral soft body solver",
        14 => "Hair context · Hair Guides and curve SOPs",
        15 => "Crowd context · steering crowd solver",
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
        if let Some(reason) = self.unavailable {
            return reason;
        }
        if let Some(note) = self.kind.and_then(NodeKind::note) {
            return note;
        }
        self.label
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

const CREATE: [ShelfTool; 27] = [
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
    tool("Curve", Icon::Curve, NodeKind::Curve),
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

const MODIFY: [ShelfTool; 52] = [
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
    tool("CVEX", Icon::Line, NodeKind::Cvex),
    tool("Fur CVEX", Icon::Line, NodeKind::CvexFur),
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
    tool("Group Shrink", Icon::Group, NodeKind::GroupShrink),
    tool("Topology", Icon::Group, NodeKind::Topology),
    tool("Repair", Icon::Polyhedron, NodeKind::Repair),
    tool("Catmull-Clark", Icon::Grid, NodeKind::CatmullClark),
    tool("UV Pack", Icon::Grid, NodeKind::UvPack),
    tool("Attribute Convert", Icon::Tree, NodeKind::AttributeConvert),
    tool("Python", Icon::Line, NodeKind::PythonSop),
    tool("Ripple", Icon::Line, NodeKind::Ripple),
    tool("File Cache", Icon::Line, NodeKind::FileCache),
    tool("DOP Network", Icon::Line, NodeKind::DopNetwork),
    tool("POP Network", Icon::Sphere, NodeKind::PopNetwork),
    tool("FEM Network", Icon::Group, NodeKind::FemNetwork),
    tool("VOP Network", Icon::Tree, NodeKind::VopNetwork),
    tool("CHOP Network", Icon::Loop, NodeKind::ChopNetwork),
    tool("LOP Network", Icon::Globe, NodeKind::LopNetwork),
    tool("COP Network", Icon::Grid, NodeKind::CopNetwork),
    tool("Material Network", Icon::Material, NodeKind::MatNetwork),
    tool("TOP Network", Icon::Frame, NodeKind::TopNetwork),
];

const MODEL: [ShelfTool; 14] = [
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
    tool("Bezier Surface", Icon::Grid, NodeKind::BezierSurface),
];

const POLYGONS: [ShelfTool; 13] = [
    tool("Subdivide", Icon::Grid, NodeKind::Subdivide),
    tool("Triangulate", Icon::Grid, NodeKind::Triangulate),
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

const DEFORM: [ShelfTool; 27] = [
    tool("Vellum", Icon::Shaded, NodeKind::Vellum),
    tool("Cloth Grid", Icon::Grid, NodeKind::ClothGrid),
    tool("Cloth Pin", Icon::Magnet, NodeKind::ClothPin),
    tool("Cloth Solve", Icon::Shaded, NodeKind::ClothSolve),
    tool("Wind", Icon::Curve, NodeKind::Wind),
    tool("Fracture", Icon::Polyhedron, NodeKind::Fracture),
    tool("Fracture Points", Icon::Group, NodeKind::FracturePoints),
    tool("Glue", Icon::Magnet, NodeKind::Glue),
    tool("RBD Solve", Icon::Shaded, NodeKind::RbdSolve),
    tool("FLIP Source", Icon::Box, NodeKind::FlipSource),
    tool("FLIP Surface", Icon::Shaded, NodeKind::FlipSurface),
    tool("Volume Visualize", Icon::Shaded, NodeKind::VolumeVisualize),
    tool("Ocean Spectrum", Icon::Scale, NodeKind::OceanSpectrum),
    tool("Ocean Surface", Icon::Shaded, NodeKind::OceanSurface),
    tool("Collision Ground", Icon::Box, NodeKind::CollisionGround),
    tool("Fluid Source", Icon::Box, NodeKind::FluidSource),
    tool("Fluid Solve", Icon::Sphere, NodeKind::FluidSolve),
    tool("Fluid to Points", Icon::Group, NodeKind::FluidToPoints),
    tool("Fluid Surface", Icon::Shaded, NodeKind::FluidSurface),
    tool("FEM", Icon::Shaded, NodeKind::Fem),
    tool("Twist", Icon::Rotate, NodeKind::Twist),
    tool("Bend", Icon::Curve, NodeKind::Bend),
    tool("Taper", Icon::Scale, NodeKind::Taper),
    tool("Mountain", Icon::Polyhedron, NodeKind::Mountain),
    tool("Noise", Icon::Spray, NodeKind::Noise),
    tool("Transform", Icon::Move, NodeKind::Transform),
    tool("Wire", Icon::Line, NodeKind::Wire),
];

const TEXTURE: [ShelfTool; 3] = [
    tool("Color", Icon::Material, NodeKind::Color),
    tool("Attribute", Icon::Tree, NodeKind::Attribute),
    tool("Normal", Icon::Line, NodeKind::Normal),
];

const RIGGING: [ShelfTool; 10] = [
    tool("Skeleton", Icon::Tree, NodeKind::Skeleton),
    tool("Capture", Icon::Magnet, NodeKind::Capture),
    tool("Rig Pose", Icon::Rotate, NodeKind::RigPose),
    tool("Point Deform", Icon::Shaded, NodeKind::PointDeform),
    tool("APEX Rig", Icon::Magnet, NodeKind::ApexRig),
    tool("Rig", Icon::Magnet, NodeKind::Rig),
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Transform", Icon::Move, NodeKind::Transform),
    tool("Attribute", Icon::Tree, NodeKind::Attribute),
    tool("Switch", Icon::Snap, NodeKind::Switch),
];

const CHARACTER: [ShelfTool; 5] = [
    tool("Crowd", Icon::Group, NodeKind::Crowd),
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Transform", Icon::Move, NodeKind::Transform),
    tool("Merge", Icon::Group, NodeKind::Merge),
    tool("Switch", Icon::Snap, NodeKind::Switch),
];

const CONSTRAINTS: [ShelfTool; 5] = [
    tool(
        "Constraint Network",
        Icon::Magnet,
        NodeKind::ConstraintNetwork,
    ),
    tool("Merge", Icon::Group, NodeKind::Merge),
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Switch", Icon::Snap, NodeKind::Switch),
    tool("Blast", Icon::Close, NodeKind::Blast),
];

const HAIR: [ShelfTool; 15] = [
    tool("Line", Icon::Line, NodeKind::Line),
    tool("Scatter", Icon::Spray, NodeKind::Scatter),
    tool("Copy to Points", Icon::CopyToPoints, NodeKind::CopyToPoints),
    tool("Sweep", Icon::Curve, NodeKind::Sweep),
    tool("Hair Guides", Icon::Curve, NodeKind::Hair),
    tool("Hair Grow", Icon::Curve, NodeKind::HairGrow),
    tool("Hair Comb", Icon::Magnet, NodeKind::HairComb),
    tool("Hair Brush", Icon::Scale, NodeKind::HairBrush),
    tool("Hair Clump", Icon::CopyToPoints, NodeKind::HairClump),
    tool("Hair Frizz", Icon::Spray, NodeKind::HairFrizz),
    tool("Hair Noise", Icon::Spray, NodeKind::HairNoise),
    tool("Hair Width", Icon::Scale, NodeKind::HairWidth),
    tool(
        "Hair Interpolation",
        Icon::CopyToPoints,
        NodeKind::HairInterp,
    ),
    tool("Hair Skin", Icon::Shaded, NodeKind::HairSkin),
    tool("Hair Cache", Icon::Frame, NodeKind::HairCache),
];

const GUIDES: [ShelfTool; 4] = [
    tool("Line", Icon::Line, NodeKind::Line),
    tool("Circle", Icon::Circle, NodeKind::Circle),
    tool("Grid", Icon::Grid, NodeKind::Grid),
    tool("Null", Icon::Null, NodeKind::Null),
];

const TERRAIN: [ShelfTool; 19] = [
    tool("Heightfield", Icon::Polyhedron, NodeKind::Heightfield),
    tool("Heightfield Noise", Icon::Spray, NodeKind::HeightfieldNoise),
    tool(
        "Heightfield Pattern",
        Icon::Polyhedron,
        NodeKind::HeightfieldPattern,
    ),
    tool("Heightfield Blur", Icon::Shaded, NodeKind::HeightfieldBlur),
    tool(
        "Heightfield Adjust",
        Icon::Scale,
        NodeKind::HeightfieldAdjust,
    ),
    tool("Mask by Slope", Icon::Tree, NodeKind::HeightfieldMaskSlope),
    tool(
        "Mask by Height",
        Icon::Tree,
        NodeKind::HeightfieldMaskHeight,
    ),
    tool(
        "Mask by Curvature",
        Icon::Tree,
        NodeKind::HeightfieldMaskCurvature,
    ),
    tool(
        "Hydraulic Erosion",
        Icon::Spray,
        NodeKind::HeightfieldHydraulicErosion,
    ),
    tool(
        "Thermal Erosion",
        Icon::Spray,
        NodeKind::HeightfieldThermalErosion,
    ),
    tool("Slump", Icon::Spray, NodeKind::HeightfieldSlump),
    tool(
        "Heightfield to Mesh",
        Icon::Grid,
        NodeKind::HeightfieldToMesh,
    ),
    tool(
        "Scatter on Heightfield",
        Icon::Group,
        NodeKind::ScatterOnHeightfield,
    ),
    tool("Erode", Icon::Spray, NodeKind::Erode),
    tool("Mountain", Icon::Polyhedron, NodeKind::Mountain),
    tool("Noise", Icon::Spray, NodeKind::Noise),
    tool("Grid", Icon::Grid, NodeKind::Grid),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
    tool("Ocean", Icon::Scale, NodeKind::Ocean),
];

const SIMPLIFY: [ShelfTool; 5] = [
    tool("Null", Icon::Null, NodeKind::Null),
    tool("Blast", Icon::Close, NodeKind::Blast),
    tool("Subdivide", Icon::Grid, NodeKind::Subdivide),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
    tool("Switch", Icon::Snap, NodeKind::Switch),
];

const VOLUME: [ShelfTool; 6] = [
    tool("MPM", Icon::Spray, NodeKind::Mpm),
    tool("Box", Icon::Box, NodeKind::Box),
    tool("Sphere", Icon::Sphere, NodeKind::Sphere),
    tool("Mountain", Icon::Polyhedron, NodeKind::Mountain),
    tool("Smooth", Icon::Shaded, NodeKind::Smooth),
    tool("Volume", Icon::Sphere, NodeKind::Volume),
];

const NEW: [ShelfTool; 331] = [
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
    tool("Triangulate", Icon::Grid, NodeKind::Triangulate),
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
    tool("CVEX", Icon::Line, NodeKind::Cvex),
    tool("Fur CVEX", Icon::Line, NodeKind::CvexFur),
    tool("Python", Icon::Line, NodeKind::PythonSop),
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
    tool("Group Shrink", Icon::Group, NodeKind::GroupShrink),
    tool("Divide", Icon::Grid, NodeKind::Divide),
    tool("PolyReduce", Icon::Polyhedron, NodeKind::PolyReduce),
    tool("PolyCap", Icon::Frame, NodeKind::PolyCap),
    tool("PolyExtrude", Icon::Box, NodeKind::PolyExtrude),
    tool("Capsule", Icon::Tube, NodeKind::Capsule),
    tool("Add", Icon::Line, NodeKind::Add),
    tool("Particle Sim", Icon::Spray, NodeKind::ParticleSim),
    tool("Vellum", Icon::Shaded, NodeKind::Vellum),
    tool("RBD", Icon::Box, NodeKind::Rbd),
    tool("FLIP", Icon::Sphere, NodeKind::Flip),
    tool("Pyro", Icon::Spray, NodeKind::Pyro),
    tool("FLIP Source", Icon::Box, NodeKind::FlipSource),
    tool("FLIP Surface", Icon::Shaded, NodeKind::FlipSurface),
    tool("Volume Visualize", Icon::Shaded, NodeKind::VolumeVisualize),
    tool("Ocean Spectrum", Icon::Scale, NodeKind::OceanSpectrum),
    tool("Ocean Surface", Icon::Shaded, NodeKind::OceanSurface),
    tool(
        "VDB from Polygons",
        Icon::Polyhedron,
        NodeKind::VdbFromPolygons,
    ),
    tool("VDB Combine", Icon::Box, NodeKind::VdbCombine),
    tool("VDB Smooth", Icon::Spray, NodeKind::VdbSmooth),
    tool("VDB Resample", Icon::Grid, NodeKind::VdbResample),
    tool("VDB Activate", Icon::Box, NodeKind::VdbActivate),
    tool("Convert VDB", Icon::Polyhedron, NodeKind::ConvertVdb),
    tool("Metaballs", Icon::Sphere, NodeKind::Metaball),
    tool("Geometry Data", Icon::Tree, NodeKind::GeoData),
    tool(
        "Curve/Surface Query",
        Icon::Search,
        NodeKind::CurveSurfaceQuery,
    ),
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
    tool("Block Begin", Icon::Loop, NodeKind::BlockBegin),
    tool("Block End", Icon::Loop, NodeKind::BlockEnd),
    tool("Time Shift", Icon::Rotate, NodeKind::TimeShift),
    tool("Cache", Icon::Snap, NodeKind::Cache),
    tool("Blend", Icon::Shaded, NodeKind::Blend),
    tool("Subnet", Icon::Group, NodeKind::Subnet),
    tool("Curve", Icon::Curve, NodeKind::Curve),
    tool("Revolve", Icon::Rotate, NodeKind::Revolve),
    tool("Loft", Icon::Grid, NodeKind::Loft),
    tool("Skin", Icon::Group, NodeKind::Skin),
    tool("NURBS Curve", Icon::Curve, NodeKind::NurbsCurve),
    tool("NURBS Surface", Icon::Grid, NodeKind::NurbsSurface),
    tool("Bezier Curve", Icon::Curve, NodeKind::BezierCurve),
    tool("Bezier Patch", Icon::Grid, NodeKind::BezierPatch),
    tool(
        "Convert Surface",
        Icon::Polyhedron,
        NodeKind::ConvertSurface,
    ),
    tool(
        "Surface of Revolution",
        Icon::Rotate,
        NodeKind::SurfaceRevolve,
    ),
    tool("Skin Loft", Icon::Group, NodeKind::SkinSurface),
    tool("Join", Icon::Line, NodeKind::Join),
    tool("Ends", Icon::Line, NodeKind::Ends),
    tool("Bbox", Icon::Box, NodeKind::Bbox),
    tool("Bound", Icon::Sphere, NodeKind::Bound),
    tool("Align", Icon::Move, NodeKind::Align),
    tool("Facet", Icon::Polyhedron, NodeKind::Facet),
    tool("Edge Cusp", Icon::Frame, NodeKind::EdgeCusp),
    tool("Refine", Icon::Grid, NodeKind::Refine),
    tool("Debride", Icon::Close, NodeKind::Debride),
    tool("PolyFill", Icon::Frame, NodeKind::PolyFill),
    tool("PolyDraw", Icon::Pencil, NodeKind::PolyDraw),
    tool("PolyWire", Icon::Curve, NodeKind::PolyWire),
    tool("Hole", Icon::Circle, NodeKind::Hole),
    tool("Wave", Icon::Curve, NodeKind::Wave),
    tool("Magnet", Icon::Magnet, NodeKind::Magnet),
    tool("Edge Collapse", Icon::Close, NodeKind::EdgeCollapse),
    tool("UV Transform", Icon::Grid, NodeKind::UvTransform),
    tool("UV Flatten", Icon::Grid, NodeKind::UvFlatten),
    tool("Attribute Create", Icon::Tree, NodeKind::AttributeCreate),
    tool(
        "Attribute Visualise",
        Icon::Shaded,
        NodeKind::AttributeVisualise,
    ),
    tool(
        "Attribute Randomize",
        Icon::Spray,
        NodeKind::AttributeRandomize,
    ),
    tool("Connectivity", Icon::Group, NodeKind::Connectivity),
    tool("Group", Icon::Group, NodeKind::Group),
    tool("Group Transfer", Icon::Group, NodeKind::GroupTransfer),
    tool("PolyFrame", Icon::Line, NodeKind::PolyFrame),
    tool(
        "Attribute Interpolate",
        Icon::Tree,
        NodeKind::AttributeInterpolate,
    ),
    tool("Sprite", Icon::Grid, NodeKind::Sprite),
    tool("Point Generate", Icon::Spray, NodeKind::PointGenerate),
    tool("Spiral", Icon::Curve, NodeKind::Spiral),
    tool("Super Quad", Icon::Sphere, NodeKind::SuperQuad),
    tool("Starburst", Icon::Circle, NodeKind::Starburst),
    tool("Draw Curve", Icon::Curve, NodeKind::DrawCurve),
    tool("L-System", Icon::Tree, NodeKind::LSystem),
    tool("PolyPath", Icon::Path, NodeKind::PolyPath),
    tool("PolyKnit", Icon::Grid, NodeKind::PolyKnit),
    tool("PolySpline", Icon::Curve, NodeKind::PolySpline),
    tool("Tri Bezier", Icon::Polyhedron, NodeKind::TriBezier),
    tool("Circle from Edges", Icon::Circle, NodeKind::CircleFromEdges),
    tool("Circle Spline", Icon::Circle, NodeKind::CircleSpline),
    tool("Copy to Curves", Icon::CopyToPoints, NodeKind::CopyToCurves),
    tool("Instance", Icon::CopyToPoints, NodeKind::Instance),
    tool("Stitch", Icon::Group, NodeKind::Stitch),
    tool("PolySplit", Icon::Frame, NodeKind::PolySplit),
    tool("PolyCut", Icon::Close, NodeKind::PolyCut),
    tool("PolyDoctor", Icon::Group, NodeKind::PolyDoctor),
    tool("Triangulate 2D", Icon::Grid, NodeKind::Triangulate2D),
    tool("TriDivide", Icon::Grid, NodeKind::TriDivide),
    tool("PolySoup", Icon::Polyhedron, NodeKind::PolySoup),
    tool("Poly Bridge", Icon::Group, NodeKind::PolyBridge),
    tool("Poly Expand 2D", Icon::Scale, NodeKind::PolyExpand2D),
    tool("PolyHinge", Icon::Rotate, NodeKind::PolyHinge),
    tool("PolyPatch", Icon::Polyhedron, NodeKind::PolyPatch),
    tool("PolyLoft", Icon::Grid, NodeKind::PolyLoft),
    tool("Unsubdivide", Icon::Close, NodeKind::Unsubdivide),
    tool("Edge Divide", Icon::Grid, NodeKind::EdgeDivide),
    tool("Point Weld", Icon::Group, NodeKind::PointWeld),
    tool("Chain", Icon::Line, NodeKind::Chain),
    tool(
        "Connect Adjacent Pieces",
        Icon::Line,
        NodeKind::ConnectAdjacentPieces,
    ),
    tool("Edge Fracture", Icon::Close, NodeKind::EdgeFracture),
    tool("Separate Pieces", Icon::Group, NodeKind::SeparatePieces),
    tool("Linear Reduce", Icon::Line, NodeKind::LinearReduce),
    tool("Extract Contours", Icon::Line, NodeKind::ExtractContours),
    tool("Extract Centroid", Icon::Circle, NodeKind::ExtractCentroid),
    tool("Enumerate Pairs", Icon::Tree, NodeKind::EnumeratePairs),
    tool("Attribute Promote", Icon::Tree, NodeKind::AttributePromote),
    tool("Attribute Sort", Icon::Tree, NodeKind::AttributeSort),
    tool("Attribute Fade", Icon::Shaded, NodeKind::AttributeFade),
    tool("Attribute Mirror", Icon::Move, NodeKind::AttributeMirror),
    tool("Attribute Cast", Icon::Tree, NodeKind::AttributeCast),
    tool(
        "Attribute Composite",
        Icon::Tree,
        NodeKind::AttributeComposite,
    ),
    tool("Attribute Swap", Icon::Tree, NodeKind::AttributeSwap),
    tool("Attribute Combine", Icon::Group, NodeKind::AttributeCombine),
    tool(
        "Attribute Expression",
        Icon::Tree,
        NodeKind::AttributeExpression,
    ),
    tool("Attribute Fill", Icon::Tree, NodeKind::AttributeFill),
    tool("Attribute Remap", Icon::Tree, NodeKind::AttributeRemap),
    tool(
        "Attribute Reorient",
        Icon::Rotate,
        NodeKind::AttributeReorient,
    ),
    tool(
        "Attribute Adjust Color",
        Icon::Shaded,
        NodeKind::AttributeAdjustColor,
    ),
    tool(
        "Distance along Geometry",
        Icon::Tree,
        NodeKind::DistanceAlongGeometry,
    ),
    tool(
        "Distance from Geometry",
        Icon::Tree,
        NodeKind::DistanceFromGeometry,
    ),
    tool("Proximity", Icon::Tree, NodeKind::Proximity),
    tool(
        "Transform By Attribute",
        Icon::Move,
        NodeKind::TransformByAttribute,
    ),
    tool("Rest Position", Icon::Tree, NodeKind::RestPosition),
    tool(
        "Blast by Attribute",
        Icon::Close,
        NodeKind::BlastByAttribute,
    ),
    tool(
        "Attribute Transfer by UV",
        Icon::Tree,
        NodeKind::AttributeTransferByUV,
    ),
    tool(
        "Attribute Frame Offset",
        Icon::Tree,
        NodeKind::AttributeFrameOffset,
    ),
    tool("Extract Transform", Icon::Move, NodeKind::ExtractTransform),
    tool("Group Find Path", Icon::Tree, NodeKind::GroupFindPath),
    tool("Group Range", Icon::Group, NodeKind::GroupRange),
    tool("Group Expression", Icon::Tree, NodeKind::GroupExpression),
    tool("Group Invert", Icon::Group, NodeKind::GroupInvert),
    tool("Group Promote", Icon::Group, NodeKind::GroupPromote),
    tool(
        "Group from Attribute Boundary",
        Icon::Group,
        NodeKind::GroupFromAttributeBoundary,
    ),
    tool("Groups from Name", Icon::Tree, NodeKind::GroupsFromName),
    tool("Inflate", Icon::Sphere, NodeKind::Inflate),
    tool("Deflate", Icon::Sphere, NodeKind::Deflate),
    tool("Bulge", Icon::Sphere, NodeKind::Bulge),
    tool("Shrinkwrap", Icon::Sphere, NodeKind::Shrinkwrap),
    tool("Ray", Icon::Line, NodeKind::Ray),
    tool("Soft Peak", Icon::Magnet, NodeKind::SoftPeak),
    tool("Soft Transform", Icon::Move, NodeKind::SoftTransform),
    tool("DeltaMush", Icon::Shaded, NodeKind::DeltaMush),
    tool("Edge Relax", Icon::Grid, NodeKind::EdgeRelax),
    tool("Edge Straighten", Icon::Line, NodeKind::EdgeStraighten),
    tool("Laplacian", Icon::Shaded, NodeKind::Laplacian),
    tool("Comb", Icon::Curve, NodeKind::Comb),
    tool("Winding Number", Icon::Sphere, NodeKind::WindingNumber),
    tool("Flatten", Icon::Scale, NodeKind::Flatten),
    tool("Fractal", Icon::Spray, NodeKind::Fractal),
    tool("Sculpt", Icon::Magnet, NodeKind::Sculpt),
    tool("Trail", Icon::Line, NodeKind::Trail),
    tool("Sequence Blend", Icon::Loop, NodeKind::SequenceBlend),
    tool("Blend Shapes", Icon::Loop, NodeKind::BlendShapes),
    tool("Match Size", Icon::Scale, NodeKind::MatchSize),
    tool("Switch-If", Icon::Snap, NodeKind::SwitchIf),
    tool(
        "Attribute from Parameters",
        Icon::Tree,
        NodeKind::AttributeFromParameters,
    ),
    tool("Spline Cap", Icon::Circle, NodeKind::SplineCap),
    tool("Edge Equalize", Icon::Grid, NodeKind::EdgeEqualize),
    tool("Visibility", Icon::Shaded, NodeKind::Visibility),
    tool("UV Layout", Icon::Grid, NodeKind::UvLayout),
    tool("UV Texture", Icon::Grid, NodeKind::UvTexture),
    tool("UV Fuse", Icon::Group, NodeKind::UvFuse),
    tool("UV Relax", Icon::Grid, NodeKind::UvRelax),
    tool("UV Pelt", Icon::Circle, NodeKind::UvPelt),
    tool("UV Auto Seam", Icon::Frame, NodeKind::UvAutoSeam),
    tool("UV Smooth", Icon::Grid, NodeKind::UvSmooth),
    tool("UV Stitch", Icon::Frame, NodeKind::UvStitch),
    tool("UV Transfer", Icon::Grid, NodeKind::UvTransfer),
    tool("UV Noise", Icon::Grid, NodeKind::UvNoise),
    tool("UDIM Tiles", Icon::Frame, NodeKind::UdimTiles),
    tool("UV Bake", Icon::Material, NodeKind::UvBake),
    tool("Texture Border", Icon::Frame, NodeKind::TextureBorder),
    tool("Material Assign", Icon::Material, NodeKind::MaterialAssign),
    tool("Curve Intersect", Icon::Line, NodeKind::CurveIntersect),
    tool("Object Merge", Icon::Group, NodeKind::ObjectMerge),
    tool("Unpack Points", Icon::Polyhedron, NodeKind::UnpackPoints),
    tool("Edge Transport", Icon::Tree, NodeKind::EdgeTransport),
    tool("Topology", Icon::Group, NodeKind::Topology),
    tool("Repair", Icon::Polyhedron, NodeKind::Repair),
    tool("Catmull-Clark", Icon::Grid, NodeKind::CatmullClark),
    tool("UV Pack", Icon::Grid, NodeKind::UvPack),
    tool("Heightfield", Icon::Polyhedron, NodeKind::Heightfield),
    tool("Erode", Icon::Spray, NodeKind::Erode),
    tool("Heightfield Noise", Icon::Spray, NodeKind::HeightfieldNoise),
    tool(
        "Heightfield Pattern",
        Icon::Polyhedron,
        NodeKind::HeightfieldPattern,
    ),
    tool("Heightfield Blur", Icon::Shaded, NodeKind::HeightfieldBlur),
    tool(
        "Heightfield Adjust",
        Icon::Scale,
        NodeKind::HeightfieldAdjust,
    ),
    tool(
        "Heightfield Mask by Slope",
        Icon::Tree,
        NodeKind::HeightfieldMaskSlope,
    ),
    tool(
        "Heightfield Mask by Height",
        Icon::Tree,
        NodeKind::HeightfieldMaskHeight,
    ),
    tool(
        "Heightfield Mask by Curvature",
        Icon::Tree,
        NodeKind::HeightfieldMaskCurvature,
    ),
    tool(
        "Heightfield Hydraulic Erosion",
        Icon::Spray,
        NodeKind::HeightfieldHydraulicErosion,
    ),
    tool(
        "Heightfield Thermal Erosion",
        Icon::Spray,
        NodeKind::HeightfieldThermalErosion,
    ),
    tool("Heightfield Slump", Icon::Spray, NodeKind::HeightfieldSlump),
    tool(
        "Heightfield to Mesh",
        Icon::Grid,
        NodeKind::HeightfieldToMesh,
    ),
    tool(
        "Scatter on Heightfield",
        Icon::Group,
        NodeKind::ScatterOnHeightfield,
    ),
    tool("Fluid Source", Icon::Box, NodeKind::FluidSource),
    tool("Fluid Solve", Icon::Sphere, NodeKind::FluidSolve),
    tool("Fluid to Points", Icon::Group, NodeKind::FluidToPoints),
    tool("Fluid Surface", Icon::Shaded, NodeKind::FluidSurface),
    tool("Cloth Grid", Icon::Grid, NodeKind::ClothGrid),
    tool("Cloth Pin", Icon::Magnet, NodeKind::ClothPin),
    tool("Cloth Solve", Icon::Shaded, NodeKind::ClothSolve),
    tool("Wind", Icon::Curve, NodeKind::Wind),
    tool("Fracture", Icon::Polyhedron, NodeKind::Fracture),
    tool("Fracture Points", Icon::Group, NodeKind::FracturePoints),
    tool("Glue", Icon::Magnet, NodeKind::Glue),
    tool(
        "Constraint Network",
        Icon::Magnet,
        NodeKind::ConstraintNetwork,
    ),
    tool("RBD Solve", Icon::Shaded, NodeKind::RbdSolve),
    tool("Collision Ground", Icon::Box, NodeKind::CollisionGround),
    tool("Ocean", Icon::Scale, NodeKind::Ocean),
    tool("Hair Guides", Icon::Curve, NodeKind::Hair),
    tool("Wire", Icon::Line, NodeKind::Wire),
    tool("Bezier Surface", Icon::Grid, NodeKind::BezierSurface),
    tool("Attribute Convert", Icon::Tree, NodeKind::AttributeConvert),
    tool("Volume", Icon::Sphere, NodeKind::Volume),
    tool("Convert Curves", Icon::Grid, NodeKind::Convert),
    tool("Volume IsoSurface", Icon::Sphere, NodeKind::IsoSurface),
    tool("Pack Geometry", Icon::Group, NodeKind::Pack),
    tool("Unpack Geometry", Icon::Group, NodeKind::Unpack),
    tool("Packed Transform", Icon::Magnet, NodeKind::PackedTransform),
    tool("MPM", Icon::Spray, NodeKind::Mpm),
    tool("FEM", Icon::Shaded, NodeKind::Fem),
    tool("Crowd", Icon::Group, NodeKind::Crowd),
    tool("Rig", Icon::Magnet, NodeKind::Rig),
    tool("Geo", Icon::Group, NodeKind::ObjGeo),
    tool("Xform", Icon::Move, NodeKind::ObjXform),
    tool("Merge Object", Icon::Group, NodeKind::ObjMerge),
    tool("Instance Object", Icon::CopyToPoints, NodeKind::ObjInstance),
    tool("Null Object", Icon::Group, NodeKind::ObjNull),
    tool("Cam", Icon::Camera, NodeKind::ObjCam),
    tool("Light Object", Icon::PointLight, NodeKind::ObjLight),
    tool("Render ROP", Icon::Frame, NodeKind::RenderRop),
    tool("Spline Primitives", Icon::Curve, NodeKind::SplinePrimitive),
    tool("Spline Network", Icon::Path, NodeKind::SplineNetwork),
    tool("Spline Patches", Icon::Grid, NodeKind::SplinePatches),
    tool("Curve Edit", Icon::Curve, NodeKind::CurveEdit),
    tool("Subdivision", Icon::Shaded, NodeKind::Subdivision),
    tool(
        "Fracture Configure",
        Icon::Group,
        NodeKind::FractureConfigure,
    ),
    tool("Skeleton", Icon::Tree, NodeKind::Skeleton),
    tool("Capture", Icon::Magnet, NodeKind::Capture),
    tool("Rig Pose", Icon::Rotate, NodeKind::RigPose),
    tool("Point Deform", Icon::Shaded, NodeKind::PointDeform),
    tool("APEX Rig", Icon::Magnet, NodeKind::ApexRig),
    tool("Point Cloud", Icon::Spray, NodeKind::PointCloud),
    tool(
        "Point Cloud Scatter",
        Icon::Spray,
        NodeKind::PointCloudSurface,
    ),
    tool("Point Cloud Filter", Icon::Tree, NodeKind::PointCloudFilter),
    tool("Point Cloud Merge", Icon::Group, NodeKind::PointCloudMerge),
    tool(
        "Point Cloud to Points",
        Icon::Circle,
        NodeKind::PointCloudToPoints,
    ),
    tool(
        "Attribute from Point Cloud",
        Icon::Tree,
        NodeKind::AttributeFromPointCloud,
    ),
    tool("Hair Grow", Icon::Curve, NodeKind::HairGrow),
    tool("Hair Comb", Icon::Magnet, NodeKind::HairComb),
    tool("Hair Brush", Icon::Scale, NodeKind::HairBrush),
    tool("Hair Clump", Icon::CopyToPoints, NodeKind::HairClump),
    tool("Hair Frizz", Icon::Spray, NodeKind::HairFrizz),
    tool("Hair Noise", Icon::Spray, NodeKind::HairNoise),
    tool("Hair Width", Icon::Scale, NodeKind::HairWidth),
    tool(
        "Hair Interpolation",
        Icon::CopyToPoints,
        NodeKind::HairInterp,
    ),
    tool("Hair Skin", Icon::Shaded, NodeKind::HairSkin),
    tool("Hair Cache", Icon::Frame, NodeKind::HairCache),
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
        ShelfTab::New => all_new_tools(),
    }
}

/// The New shelf holds every primary node and the breadth batch.
fn all_new_tools() -> &'static [ShelfTool] {
    static ALL: OnceLock<Vec<ShelfTool>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut entries = NEW.to_vec();
        for (id, spec) in sop_presets::EXTRA.iter().enumerate() {
            entries.push(tool(spec.label, spec.icon, NodeKind::Extra(id as u16)));
        }
        entries
    })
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
        NodeKind::Triangulate => Icon::Grid,
        NodeKind::Smooth => Icon::Shaded,
        NodeKind::Mirror => Icon::Frame,
        NodeKind::Attribute => Icon::Tree,
        NodeKind::AttributeAdjust => Icon::Tree,
        NodeKind::GroupCreate => Icon::Group,
        NodeKind::Resample => Icon::Grid,
        NodeKind::SplinePrimitive => Icon::Curve,
        NodeKind::SplineNetwork => Icon::Path,
        NodeKind::SplinePatches => Icon::Grid,
        NodeKind::CurveEdit => Icon::Curve,
        NodeKind::Subdivision => Icon::Shaded,
        NodeKind::FractureConfigure => Icon::Group,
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
        NodeKind::Cvex | NodeKind::CvexFur => Icon::Line,
        NodeKind::PythonSop => Icon::Line,
        NodeKind::Ripple => Icon::Line,
        NodeKind::FileCache => Icon::Line,
        NodeKind::DopNetwork => Icon::Group,
        NodeKind::PopNetwork => Icon::Sphere,
        NodeKind::FemNetwork => Icon::Group,
        NodeKind::VopNetwork => Icon::Tree,
        NodeKind::ChopNetwork => Icon::Loop,
        NodeKind::LopNetwork => Icon::Globe,
        NodeKind::CopNetwork => Icon::Grid,
        NodeKind::MatNetwork => Icon::Material,
        NodeKind::TopNetwork => Icon::Frame,
        NodeKind::AttributeCopy => Icon::Tree,
        NodeKind::Measure => Icon::Grid,
        NodeKind::Sort => Icon::Snap,
        NodeKind::GroupCombine => Icon::Group,
        NodeKind::AttributeTransfer => Icon::Tree,
        NodeKind::Clip => Icon::Box,
        NodeKind::GroupExpand => Icon::Group,
        NodeKind::GroupShrink => Icon::Group,
        NodeKind::Divide => Icon::Grid,
        NodeKind::PolyReduce => Icon::Polyhedron,
        NodeKind::PolyCap => Icon::Frame,
        NodeKind::PolyExtrude => Icon::Box,
        NodeKind::Capsule => Icon::Tube,
        NodeKind::Add => Icon::Line,
        NodeKind::ParticleSim => Icon::Spray,
        NodeKind::Vellum => Icon::Shaded,
        NodeKind::Rbd => Icon::Box,
        NodeKind::Flip => Icon::Sphere,
        NodeKind::Pyro => Icon::Spray,
        NodeKind::FlipSource => Icon::Box,
        NodeKind::FlipSurface => Icon::Shaded,
        NodeKind::VolumeVisualize => Icon::Shaded,
        NodeKind::OceanSpectrum => Icon::Scale,
        NodeKind::OceanSurface => Icon::Shaded,
        NodeKind::VdbFromPolygons => Icon::Polyhedron,
        NodeKind::VdbCombine => Icon::Box,
        NodeKind::VdbSmooth => Icon::Spray,
        NodeKind::VdbResample => Icon::Grid,
        NodeKind::VdbActivate => Icon::Box,
        NodeKind::ConvertVdb => Icon::Polyhedron,
        NodeKind::Metaball => Icon::Sphere,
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
        NodeKind::RenderRop => Icon::Frame,
        NodeKind::Blast => Icon::Close,
        NodeKind::Sweep => Icon::Curve,
        NodeKind::Extrude => Icon::Box,
        NodeKind::Remesh => Icon::Polyhedron,
        NodeKind::PolyBevel => Icon::Frame,
        NodeKind::Dissolve => Icon::Tree,
        NodeKind::UvUnwrap => Icon::Grid,
        NodeKind::ForEach => Icon::Loop,
        NodeKind::BlockBegin | NodeKind::BlockEnd => Icon::Loop,
        NodeKind::TimeShift => Icon::Rotate,
        NodeKind::Cache => Icon::Snap,
        NodeKind::Blend => Icon::Shaded,
        NodeKind::Subnet => Icon::Group,
        NodeKind::SubnetInput => Icon::Null,
        NodeKind::Curve => Icon::Curve,
        NodeKind::Revolve => Icon::Rotate,
        NodeKind::Loft => Icon::Grid,
        NodeKind::Skin => Icon::Group,
        NodeKind::NurbsCurve | NodeKind::BezierCurve => Icon::Curve,
        NodeKind::NurbsSurface | NodeKind::BezierPatch => Icon::Grid,
        NodeKind::ConvertSurface => Icon::Polyhedron,
        NodeKind::SurfaceRevolve => Icon::Rotate,
        NodeKind::SkinSurface => Icon::Group,
        NodeKind::Join => Icon::Line,
        NodeKind::Ends => Icon::Line,
        NodeKind::Bbox => Icon::Box,
        NodeKind::Bound => Icon::Sphere,
        NodeKind::Align => Icon::Move,
        NodeKind::Facet => Icon::Polyhedron,
        NodeKind::EdgeCusp => Icon::Frame,
        NodeKind::Refine => Icon::Grid,
        NodeKind::Debride => Icon::Close,
        NodeKind::PolyFill => Icon::Frame,
        NodeKind::PolyDraw => Icon::Pencil,
        NodeKind::PolyWire => Icon::Curve,
        NodeKind::Hole => Icon::Circle,
        NodeKind::Wave => Icon::Curve,
        NodeKind::Magnet => Icon::Magnet,
        NodeKind::EdgeCollapse => Icon::Close,
        NodeKind::UvTransform => Icon::Grid,
        NodeKind::UvFlatten => Icon::Grid,
        NodeKind::AttributeCreate => Icon::Tree,
        NodeKind::AttributeVisualise => Icon::Shaded,
        NodeKind::AttributeRandomize => Icon::Spray,
        NodeKind::Connectivity => Icon::Group,
        NodeKind::Group => Icon::Group,
        NodeKind::GroupTransfer => Icon::Group,
        NodeKind::PolyFrame => Icon::Line,
        NodeKind::AttributeInterpolate => Icon::Tree,
        NodeKind::Sprite => Icon::Grid,
        NodeKind::PointGenerate => Icon::Spray,
        NodeKind::Spiral => Icon::Curve,
        NodeKind::SuperQuad => Icon::Sphere,
        NodeKind::Starburst => Icon::Circle,
        NodeKind::DrawCurve => Icon::Curve,
        NodeKind::LSystem => Icon::Tree,
        NodeKind::PolyPath => Icon::Path,
        NodeKind::PolyKnit => Icon::Grid,
        NodeKind::PolySpline => Icon::Curve,
        NodeKind::TriBezier => Icon::Polyhedron,
        NodeKind::CircleFromEdges => Icon::Circle,
        NodeKind::CircleSpline => Icon::Circle,
        NodeKind::CopyToCurves => Icon::CopyToPoints,
        NodeKind::Instance => Icon::CopyToPoints,
        NodeKind::Stitch => Icon::Group,
        NodeKind::PolySplit => Icon::Frame,
        NodeKind::PolyCut => Icon::Close,
        NodeKind::PolyDoctor => Icon::Group,
        NodeKind::Triangulate2D => Icon::Grid,
        NodeKind::TriDivide => Icon::Grid,
        NodeKind::PolySoup => Icon::Polyhedron,
        NodeKind::PolyBridge => Icon::Group,
        NodeKind::PolyExpand2D => Icon::Scale,
        NodeKind::PolyHinge => Icon::Rotate,
        NodeKind::PolyPatch => Icon::Polyhedron,
        NodeKind::PolyLoft => Icon::Grid,
        NodeKind::Unsubdivide => Icon::Close,
        NodeKind::EdgeDivide => Icon::Grid,
        NodeKind::PointWeld => Icon::Group,
        NodeKind::Chain => Icon::Line,
        NodeKind::ConnectAdjacentPieces => Icon::Line,
        NodeKind::EdgeFracture => Icon::Close,
        NodeKind::SeparatePieces => Icon::Group,
        NodeKind::LinearReduce => Icon::Line,
        NodeKind::ExtractContours => Icon::Line,
        NodeKind::ExtractCentroid => Icon::Circle,
        NodeKind::EnumeratePairs => Icon::Tree,
        NodeKind::AttributePromote => Icon::Tree,
        NodeKind::AttributeSort => Icon::Tree,
        NodeKind::AttributeFade => Icon::Shaded,
        NodeKind::AttributeMirror => Icon::Move,
        NodeKind::AttributeCast => Icon::Tree,
        NodeKind::AttributeComposite => Icon::Tree,
        NodeKind::AttributeSwap => Icon::Tree,
        NodeKind::AttributeCombine => Icon::Group,
        NodeKind::AttributeExpression => Icon::Tree,
        NodeKind::AttributeFill => Icon::Tree,
        NodeKind::AttributeRemap => Icon::Tree,
        NodeKind::AttributeReorient => Icon::Rotate,
        NodeKind::AttributeAdjustColor => Icon::Shaded,
        NodeKind::DistanceAlongGeometry => Icon::Tree,
        NodeKind::DistanceFromGeometry => Icon::Tree,
        NodeKind::Proximity => Icon::Tree,
        NodeKind::TransformByAttribute => Icon::Move,
        NodeKind::RestPosition => Icon::Tree,
        NodeKind::BlastByAttribute => Icon::Close,
        NodeKind::AttributeTransferByUV => Icon::Tree,
        NodeKind::AttributeFrameOffset => Icon::Tree,
        NodeKind::ExtractTransform => Icon::Move,
        NodeKind::GroupFindPath => Icon::Tree,
        NodeKind::GroupRange => Icon::Group,
        NodeKind::GroupExpression => Icon::Tree,
        NodeKind::GroupInvert => Icon::Group,
        NodeKind::GroupPromote => Icon::Group,
        NodeKind::GroupFromAttributeBoundary => Icon::Group,
        NodeKind::GroupsFromName => Icon::Tree,
        NodeKind::Inflate => Icon::Sphere,
        NodeKind::Deflate => Icon::Sphere,
        NodeKind::Bulge => Icon::Sphere,
        NodeKind::Shrinkwrap => Icon::Sphere,
        NodeKind::Ray => Icon::Line,
        NodeKind::SoftPeak => Icon::Magnet,
        NodeKind::SoftTransform => Icon::Move,
        NodeKind::DeltaMush => Icon::Shaded,
        NodeKind::EdgeRelax => Icon::Grid,
        NodeKind::EdgeStraighten => Icon::Line,
        NodeKind::Laplacian => Icon::Shaded,
        NodeKind::Comb => Icon::Curve,
        NodeKind::WindingNumber => Icon::Sphere,
        NodeKind::Flatten => Icon::Scale,
        NodeKind::Fractal => Icon::Spray,
        NodeKind::Sculpt => Icon::Magnet,
        NodeKind::Trail => Icon::Line,
        NodeKind::SequenceBlend => Icon::Loop,
        NodeKind::BlendShapes => Icon::Loop,
        NodeKind::MatchSize => Icon::Scale,
        NodeKind::SwitchIf => Icon::Snap,
        NodeKind::AttributeFromParameters => Icon::Tree,
        NodeKind::SplineCap => Icon::Circle,
        NodeKind::EdgeEqualize => Icon::Grid,
        NodeKind::Visibility => Icon::Shaded,
        NodeKind::UvLayout => Icon::Grid,
        NodeKind::UvTexture => Icon::Grid,
        NodeKind::UvFuse => Icon::Group,
        NodeKind::UvRelax => Icon::Grid,
        NodeKind::UvPelt => Icon::Circle,
        NodeKind::UvAutoSeam => Icon::Frame,
        NodeKind::UvSmooth => Icon::Grid,
        NodeKind::UvStitch => Icon::Frame,
        NodeKind::UvTransfer => Icon::Grid,
        NodeKind::UvNoise => Icon::Grid,
        NodeKind::UdimTiles => Icon::Frame,
        NodeKind::UvBake => Icon::Material,
        NodeKind::TextureBorder => Icon::Frame,
        NodeKind::MaterialAssign => Icon::Material,
        NodeKind::CurveIntersect => Icon::Line,
        NodeKind::ObjectMerge => Icon::Group,
        NodeKind::UnpackPoints => Icon::Polyhedron,
        NodeKind::EdgeTransport => Icon::Tree,
        NodeKind::Topology => Icon::Group,
        NodeKind::Repair => Icon::Polyhedron,
        NodeKind::CatmullClark => Icon::Grid,
        NodeKind::UvPack => Icon::Grid,
        NodeKind::Heightfield => Icon::Polyhedron,
        NodeKind::Erode => Icon::Spray,
        NodeKind::HeightfieldNoise => Icon::Spray,
        NodeKind::HeightfieldPattern => Icon::Polyhedron,
        NodeKind::HeightfieldBlur => Icon::Shaded,
        NodeKind::HeightfieldAdjust => Icon::Scale,
        NodeKind::HeightfieldMaskSlope => Icon::Tree,
        NodeKind::HeightfieldMaskHeight => Icon::Tree,
        NodeKind::HeightfieldMaskCurvature => Icon::Tree,
        NodeKind::HeightfieldHydraulicErosion => Icon::Spray,
        NodeKind::HeightfieldThermalErosion => Icon::Spray,
        NodeKind::HeightfieldSlump => Icon::Spray,
        NodeKind::HeightfieldToMesh => Icon::Grid,
        NodeKind::ScatterOnHeightfield => Icon::Group,
        NodeKind::FluidSource => Icon::Box,
        NodeKind::FluidSolve => Icon::Sphere,
        NodeKind::FluidToPoints => Icon::Group,
        NodeKind::FluidSurface => Icon::Shaded,
        NodeKind::ClothGrid => Icon::Grid,
        NodeKind::ClothPin => Icon::Magnet,
        NodeKind::ClothSolve => Icon::Shaded,
        NodeKind::Wind => Icon::Curve,
        NodeKind::Fracture => Icon::Polyhedron,
        NodeKind::FracturePoints => Icon::Group,
        NodeKind::Glue | NodeKind::ConstraintNetwork => Icon::Magnet,
        NodeKind::RbdSolve => Icon::Shaded,
        NodeKind::CollisionGround => Icon::Box,
        NodeKind::Ocean => Icon::Scale,
        NodeKind::Hair => Icon::Curve,
        NodeKind::HairGrow => Icon::Curve,
        NodeKind::HairComb => Icon::Magnet,
        NodeKind::HairBrush => Icon::Scale,
        NodeKind::HairClump => Icon::CopyToPoints,
        NodeKind::HairFrizz => Icon::Spray,
        NodeKind::HairNoise => Icon::Spray,
        NodeKind::HairWidth => Icon::Scale,
        NodeKind::HairInterp => Icon::CopyToPoints,
        NodeKind::HairSkin => Icon::Shaded,
        NodeKind::HairCache => Icon::Frame,
        NodeKind::Wire => Icon::Line,
        NodeKind::BezierSurface => Icon::Grid,
        NodeKind::AttributeConvert => Icon::Tree,
        NodeKind::Volume => Icon::Sphere,
        NodeKind::Convert => Icon::Grid,
        NodeKind::IsoSurface => Icon::Sphere,
        NodeKind::Pack => Icon::Group,
        NodeKind::Unpack => Icon::Group,
        NodeKind::PackedTransform => Icon::Magnet,
        NodeKind::Mpm => Icon::Spray,
        NodeKind::Fem => Icon::Shaded,
        NodeKind::Crowd => Icon::Group,
        NodeKind::Rig => Icon::Magnet,
        NodeKind::Skeleton => Icon::Tree,
        NodeKind::Capture => Icon::Magnet,
        NodeKind::RigPose => Icon::Rotate,
        NodeKind::PointDeform => Icon::Shaded,
        NodeKind::ApexRig => Icon::Magnet,
        NodeKind::PointCloud => Icon::Spray,
        NodeKind::PointCloudSurface => Icon::Spray,
        NodeKind::PointCloudFilter => Icon::Tree,
        NodeKind::PointCloudMerge => Icon::Group,
        NodeKind::PointCloudToPoints => Icon::Circle,
        NodeKind::AttributeFromPointCloud => Icon::Tree,
        NodeKind::GeoData => Icon::Tree,
        NodeKind::CurveSurfaceQuery => Icon::Search,
        NodeKind::ObjGeo
        | NodeKind::ObjXform
        | NodeKind::ObjMerge
        | NodeKind::ObjInstance
        | NodeKind::ObjNull
        | NodeKind::ObjCam
        | NodeKind::ObjLight => Icon::Group,
        NodeKind::Addon => Icon::Group,
        NodeKind::Extra(id) => sop_presets::EXTRA[id as usize].icon,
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
    fn the_triangle_makers_say_so_in_their_tooltips() {
        for tab in PRIMARY_TABS {
            for tool in tools(tab) {
                if matches!(
                    tool.kind,
                    Some(NodeKind::Triangulate2D | NodeKind::TriDivide)
                ) {
                    let tip = tool.tooltip().to_lowercase();
                    assert!(
                        tip.contains("triangle"),
                        "{} tooltip must say it makes triangles: {}",
                        tool.label,
                        tool.tooltip()
                    );
                    assert!(tip.contains("deliberately"), "{}", tool.tooltip());
                }
            }
        }
    }

    #[test]
    fn the_new_shelf_lists_every_node_kind() {
        let new_tools = tools(ShelfTab::New);
        assert_eq!(new_tools.len(), NodeKind::all().len());
        for &kind in NodeKind::all() {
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
            "stage export only",
            "no collision solver",
            "no particle solver",
            "no grain solver",
            "Vellum solver included",
            "MPM solver included",
            "auto-rig and skin included",
            "no particle solver",
            "no viscous solver",
            "ocean SOP included",
            "native SOP tools",
            "native SOP tools",
            "no dynamics solver",
            "FEM solver included",
            "hair guide SOP included",
            "crowd solver included",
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
            } else if index == 4 {
                assert!(
                    hint.contains("Vellum cloth solver"),
                    "context 4 must name the included solver: {hint}"
                );
            } else if matches!(index, 9 | 14) {
                assert!(
                    hint.contains("SOPs"),
                    "context {index} must name its included SOPs: {hint}"
                );
            } else if matches!(index, 0 | 5 | 6 | 13 | 15) {
                assert!(
                    hint.contains("solver") || hint.contains("rig") || hint.contains("stage"),
                    "context {index} must name the included system: {hint}"
                );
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
            row.hidden > 0,
            "the Create shelf should overflow 900 px so the more control is shown"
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
            row.hidden > 0,
            "the Create shelf should overflow 900 px so the more control is shown"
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
                    if let Some(note) = tool.kind.and_then(NodeKind::note) {
                        assert!(tool.tooltip().contains("triangle"), "{}", tool.label);
                        assert_eq!(tool.tooltip(), note);
                    } else {
                        assert_eq!(tool.tooltip(), tool.label);
                    }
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
            checked >= NodeKind::all().len(),
            "every node kind must be creatable by a drop"
        );
    }
}
