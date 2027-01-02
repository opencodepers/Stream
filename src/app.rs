//! Application shell: Houdini-style workspace, Wanted Design System chrome,
//! shelf, dockable panes, global timeline, key controls, prompts and capture.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
use egui::{Align, Align2, Color32, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Vec2};
use egui_dock::{DockArea, DockState, NodeIndex, NodePath};
use opencodepers_ui::{Button, NumberInput, TextInput};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::anim::{Anim, Channel, Playback};
use crate::geometry::Geometry;
use crate::graph::{Graph, NodeId};
use crate::icons::{self, Icon};
use crate::network::NetworkEditor;
use crate::nodes::{self, NodeKind, Value, Values};
use crate::sculpt::{BlendMode, Brush, BrushKind, SculptDoc};
use crate::shelf::{self, ShelfTab, ShelfTool};
use crate::theme;
use crate::tokens;
use crate::viewport::{ComponentMode, Msaa, View, Viewport, ViewportResources};

pub struct ShotRequest {
    pub path: PathBuf,
    pub frame: f32,
}

/// A dockable workspace pane.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pane {
    SceneView,
    AnimationEditor,
    CompositeView,
    MotionFxView,
    DopNetwork,
    PopNetwork,
    FemNetwork,
    VopNetwork,
    ChopNetwork,
    LopNetwork,
    CopNetwork,
    MatNetwork,
    TopNetwork,
    GeometrySpreadsheet,
    Parameters,
    Network,
    TreeView,
    MaterialPalette,
    DopeSheet,
    UvView,
    /// The HScript text console.
    Console,
    /// Named node bundles with patterns and members.
    Bundles,
    /// Render sequence, EXR format and AOV controls.
    Render,
    /// Local render farm queue: jobs, chunks, workers and queue actions.
    Queue,
    /// Live specimen of every primitive and state.
    Workbench,
    /// The Settings screen: live component settings above the workbench.
    Settings,
    /// Installed Houdini add-on assets, their operators and parameters.
    Addons,
    /// The APEX graph canvas and scene clip editor.
    ApexRig,
    /// A user panel loaded from Python.  The string is the panel type name
    /// passed to `stream.panels.register`; it is stored in the saved layout.
    PythonPanel(String),
}

/// Settings shown in the Render pane. The same fields feed the Render ROP
/// node, the CLI and MCP render options.
#[derive(Clone, Debug)]
pub struct RenderPaneState {
    pub pattern: String,
    pub start: i32,
    pub end: i32,
    pub step: i32,
    pub format: usize,
    pub precision: usize,
    pub aov_normal: bool,
    pub aov_depth: bool,
    pub aov_position: bool,
    pub aov_object_id: bool,
    pub aov_albedo: bool,
    pub aov_layers: bool,
    pub overwrite: bool,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub path_trace: bool,
    pub bounces: u32,
    pub focus_distance: f32,
    pub f_stop: f32,
    pub shutter: f32,
    pub motion_samples: u32,
    pub message: String,
}

impl Default for RenderPaneState {
    fn default() -> Self {
        Self {
            pattern: "beauty.$F4.exr".to_string(),
            start: 1,
            end: 4,
            step: 1,
            format: 1,
            precision: 0,
            aov_normal: true,
            aov_depth: true,
            aov_position: false,
            aov_object_id: false,
            aov_albedo: false,
            aov_layers: true,
            overwrite: false,
            width: 640,
            height: 360,
            samples: 2,
            path_trace: false,
            bounces: 3,
            focus_distance: 0.0,
            f_stop: 0.0,
            shutter: 0.0,
            motion_samples: 4,
            message: String::new(),
        }
    }
}

impl RenderPaneState {
    pub fn aovs(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.aov_normal {
            out.push("normal".to_string());
        }
        if self.aov_depth {
            out.push("depth".to_string());
        }
        if self.aov_position {
            out.push("position".to_string());
        }
        if self.aov_object_id {
            out.push("object_id".to_string());
        }
        if self.aov_albedo {
            out.push("albedo".to_string());
        }
        out
    }

    pub fn request(&self) -> crate::headless::StillRequest {
        let format = ["png", "exr", "jpg"][self.format.min(2)].to_string();
        let mut request = crate::headless::StillRequest::default();
        request.path = std::path::PathBuf::from(self.pattern.trim());
        request.frames = Some((self.start, self.end.max(self.start), self.step.max(1)));
        request.format = format;
        request.exr_half = self.precision == 0;
        request.aovs = self.aovs();
        request.aov_layers = self.aov_layers;
        request.overwrite = self.overwrite;
        request.width = self.width;
        request.height = self.height;
        request.samples = self.samples;
        request.path_trace = self.path_trace;
        request.bounces = self.bounces;
        request.focus_distance = Some(self.focus_distance.max(0.0));
        request.f_stop = Some(self.f_stop.max(0.0));
        request.shutter = Some(self.shutter.max(0.0));
        request.motion_samples = Some(self.motion_samples.clamp(1, 32));
        request
    }
}

impl Pane {
    pub const ALL: [Pane; 28] = [
        Pane::SceneView,
        Pane::AnimationEditor,
        Pane::CompositeView,
        Pane::MotionFxView,
        Pane::DopNetwork,
        Pane::PopNetwork,
        Pane::FemNetwork,
        Pane::VopNetwork,
        Pane::ChopNetwork,
        Pane::LopNetwork,
        Pane::CopNetwork,
        Pane::MatNetwork,
        Pane::TopNetwork,
        Pane::GeometrySpreadsheet,
        Pane::Parameters,
        Pane::Network,
        Pane::TreeView,
        Pane::MaterialPalette,
        Pane::DopeSheet,
        Pane::UvView,
        Pane::Console,
        Pane::Bundles,
        Pane::Render,
        Pane::Queue,
        Pane::Workbench,
        Pane::Settings,
        Pane::Addons,
        Pane::ApexRig,
    ];

    pub fn python_panel(name: impl Into<String>) -> Pane {
        Pane::PythonPanel(name.into())
    }

    /// The stable type name stored in a saved layout.
    pub fn type_name(&self) -> String {
        match self {
            Pane::SceneView => "SceneView".to_string(),
            Pane::AnimationEditor => "AnimationEditor".to_string(),
            Pane::CompositeView => "CompositeView".to_string(),
            Pane::MotionFxView => "MotionFxView".to_string(),
            Pane::DopNetwork => "DopNetwork".to_string(),
            Pane::PopNetwork => "PopNetwork".to_string(),
            Pane::FemNetwork => "FemNetwork".to_string(),
            Pane::VopNetwork => "VopNetwork".to_string(),
            Pane::ChopNetwork => "ChopNetwork".to_string(),
            Pane::LopNetwork => "LopNetwork".to_string(),
            Pane::CopNetwork => "CopNetwork".to_string(),
            Pane::MatNetwork => "MatNetwork".to_string(),
            Pane::TopNetwork => "TopNetwork".to_string(),
            Pane::GeometrySpreadsheet => "GeometrySpreadsheet".to_string(),
            Pane::Parameters => "Parameters".to_string(),
            Pane::Network => "Network".to_string(),
            Pane::TreeView => "TreeView".to_string(),
            Pane::MaterialPalette => "MaterialPalette".to_string(),
            Pane::DopeSheet => "DopeSheet".to_string(),
            Pane::UvView => "UvView".to_string(),
            Pane::Console => "Console".to_string(),
            Pane::Bundles => "Bundles".to_string(),
            Pane::Render => "Render".to_string(),
            Pane::Queue => "Queue".to_string(),
            Pane::Workbench => "Workbench".to_string(),
            Pane::Settings => "Settings".to_string(),
            Pane::Addons => "Addons".to_string(),
            Pane::ApexRig => "ApexRig".to_string(),
            Pane::PythonPanel(name) => format!("python:{name}"),
        }
    }

    /// Parse a pane type name from a saved layout.
    pub fn from_type_name(name: &str) -> Pane {
        match name {
            "SceneView" => Pane::SceneView,
            "AnimationEditor" => Pane::AnimationEditor,
            "CompositeView" => Pane::CompositeView,
            "MotionFxView" => Pane::MotionFxView,
            "DopNetwork" => Pane::DopNetwork,
            "PopNetwork" => Pane::PopNetwork,
            "FemNetwork" => Pane::FemNetwork,
            "VopNetwork" => Pane::VopNetwork,
            "ChopNetwork" => Pane::ChopNetwork,
            "LopNetwork" => Pane::LopNetwork,
            "CopNetwork" => Pane::CopNetwork,
            "MatNetwork" => Pane::MatNetwork,
            "TopNetwork" => Pane::TopNetwork,
            "GeometrySpreadsheet" => Pane::GeometrySpreadsheet,
            "Parameters" => Pane::Parameters,
            "Network" => Pane::Network,
            "TreeView" => Pane::TreeView,
            "MaterialPalette" => Pane::MaterialPalette,
            "DopeSheet" => Pane::DopeSheet,
            "UvView" => Pane::UvView,
            "Console" => Pane::Console,
            "Bundles" => Pane::Bundles,
            "Render" => Pane::Render,
            "Queue" => Pane::Queue,
            "Workbench" => Pane::Workbench,
            "Settings" => Pane::Settings,
            "Addons" => Pane::Addons,
            "ApexRig" => Pane::ApexRig,
            other => {
                if let Some(panel) = other.strip_prefix("python:") {
                    Pane::PythonPanel(panel.to_string())
                } else {
                    Pane::PythonPanel(other.to_string())
                }
            }
        }
    }

    pub fn title(&self) -> String {
        match self {
            Pane::SceneView => "Scene View".to_string(),
            Pane::AnimationEditor => "Animation Editor".to_string(),
            Pane::CompositeView => "Composite View".to_string(),
            Pane::MotionFxView => "Motion FX View".to_string(),
            Pane::DopNetwork => "DOP Network".to_string(),
            Pane::PopNetwork => "POP Network".to_string(),
            Pane::FemNetwork => "FEM Network".to_string(),
            Pane::VopNetwork => "VOP Network".to_string(),
            Pane::ChopNetwork => "CHOP Network".to_string(),
            Pane::LopNetwork => "LOP Network".to_string(),
            Pane::CopNetwork => "COP Network".to_string(),
            Pane::MatNetwork => "Material Network".to_string(),
            Pane::TopNetwork => "TOP Network".to_string(),
            Pane::GeometrySpreadsheet => "Geometry Spreadsheet".to_string(),
            Pane::Parameters => "Parameters".to_string(),
            Pane::Network => "/obj".to_string(),
            Pane::TreeView => "Tree View".to_string(),
            Pane::MaterialPalette => "Material Palette".to_string(),
            Pane::DopeSheet => "Dope Sheet".to_string(),
            Pane::UvView => "UV View".to_string(),
            Pane::Console => "Console".to_string(),
            Pane::Bundles => "Bundles".to_string(),
            Pane::Render => "Render".to_string(),
            Pane::Queue => "Queue".to_string(),
            Pane::Workbench => "Workbench".to_string(),
            Pane::Settings => "Settings".to_string(),
            Pane::Addons => "Add-ons".to_string(),
            Pane::ApexRig => "APEX Graph".to_string(),

            Pane::PythonPanel(name) => crate::panels::title(name).unwrap_or_else(|| name.clone()),
        }
    }
}

impl Serialize for Pane {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.type_name())
    }
}

impl<'de> Deserialize<'de> for Pane {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let name = String::deserialize(deserializer)?;
        Ok(Pane::from_type_name(&name))
    }
}

/// The live state of the Scene View sculpt tool for one Heightfield node: its
/// layer stack, the layer blob last written to the node, and the brush cursor.
pub struct SculptSession {
    pub node: NodeId,
    pub doc: crate::sculpt::SculptDoc,
    pub last_blob: String,
    pub cursor: Option<(f32, f32)>,
    pub last_dab: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceTab {
    Build,
    Main,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportTool {
    Select,
    Move,
    Rotate,
    Scale,
    Box,
    Sphere,
    Tube,
    Torus,
    Grid,
    Circle,
    Line,
    /// Edit a Path SOP's control points in the viewport.
    Curve,
    /// Draw polygon points on the construction plane with a PolyDraw node.
    PolyDraw,
    /// Draw pen curves through placed vertices on a Spline Network node.
    SplinePen,
    /// Paint a Heightfield node's sculpt layers in the viewport.
    Sculpt,
    Null,
    Orbit,
    Dolly,
    Hand,
}

impl ViewportTool {
    pub fn label(self) -> &'static str {
        match self {
            ViewportTool::Select => "Select",
            ViewportTool::Move => "Move",
            ViewportTool::Rotate => "Rotate",
            ViewportTool::Scale => "Scale",
            ViewportTool::Box => "Box",
            ViewportTool::Sphere => "Sphere",
            ViewportTool::Tube => "Tube",
            ViewportTool::Torus => "Torus",
            ViewportTool::Grid => "Grid",
            ViewportTool::Circle => "Circle",
            ViewportTool::Line => "Line",
            ViewportTool::Curve => "Curve",
            ViewportTool::PolyDraw => "Poly Draw",
            ViewportTool::SplinePen => "Spline Pen",
            ViewportTool::Sculpt => "Sculpt",
            ViewportTool::Null => "Null",
            ViewportTool::Orbit => "Orbit view",
            ViewportTool::Dolly => "Dolly view",
            ViewportTool::Hand => "Pan view",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            ViewportTool::Select => Icon::Select,
            ViewportTool::Move => Icon::Move,
            ViewportTool::Rotate => Icon::Rotate,
            ViewportTool::Scale => Icon::Scale,
            ViewportTool::Box => Icon::Box,
            ViewportTool::Sphere => Icon::Sphere,
            ViewportTool::Tube => Icon::Tube,
            ViewportTool::Torus => Icon::Torus,
            ViewportTool::Grid => Icon::Grid,
            ViewportTool::Circle => Icon::Circle,
            ViewportTool::Line => Icon::Curve,
            ViewportTool::Curve => Icon::Curve,
            ViewportTool::PolyDraw => Icon::Pencil,
            ViewportTool::SplinePen => Icon::Pencil,
            ViewportTool::Sculpt => Icon::Pencil,
            ViewportTool::Null => Icon::Null,
            ViewportTool::Orbit => Icon::Compass,
            ViewportTool::Dolly => Icon::Search,
            ViewportTool::Hand => Icon::Hand,
        }
    }

    pub fn node_kind(self) -> Option<NodeKind> {
        match self {
            ViewportTool::Box => Some(NodeKind::Box),
            ViewportTool::Sphere => Some(NodeKind::Sphere),
            ViewportTool::Tube => Some(NodeKind::Tube),
            ViewportTool::Torus => Some(NodeKind::Torus),
            ViewportTool::Grid => Some(NodeKind::Grid),
            ViewportTool::Circle => Some(NodeKind::Circle),
            ViewportTool::Line => Some(NodeKind::Line),
            ViewportTool::Null => Some(NodeKind::Null),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpreadsheetMode {
    Points,
    Vertices,
    Edges,
    Primitives,
    Detail,
}

fn model_import_title(name: &str) -> String {
    let file_name = std::path::Path::new(name)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(name);
    let lower = file_name.to_ascii_lowercase();
    let stem = if lower.ends_with(".bgeo.sc") {
        &file_name[..file_name.len() - ".bgeo.sc".len()]
    } else {
        std::path::Path::new(file_name)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or(file_name)
    };
    let title = stem.replace(['_', '-'], " ");
    let title = title.trim();
    if title.is_empty() {
        "Import".to_string()
    } else {
        title.to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Action {
    NewScene,
    Save,
    Load,
    Import,
    Export,
    ExportUsd,
    ExportBgeo,
    ExportVdb,
    SaveAsset,
    LoadAsset,
    Render,
    Quit,
    Undo,
    Redo,
    DuplicateNode,
    CopyNode,
    PasteNode,
    DeleteNode,
    AddNode(NodeKind),
    ReloadAssets,
    FrameGeometry,
    FrameSelected,
    Home,
    ViewPerspective,
    ViewTop,
    ViewFront,
    ViewRight,
    ToggleWireframe,
    ToggleGrid,
    ToggleOrtho,
    ToggleQuad,
    ToggleParameters,
    KeyAllChannels,
    RepeatTool,
    DisplayOptions,
    ToggleLoop,
    ToggleTheme,
    OpenPane(Pane),
    ResetLayout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PromptMode {
    Save,
    Load,
    Import,
    Export,
    ExportUsd,
    ExportBgeo,
    ExportVdb,
    SaveAsset,
    LoadAsset,
    EnvMap,
    Render,
}

impl PromptMode {
    fn title(self) -> &'static str {
        match self {
            PromptMode::Save => "Save scene",
            PromptMode::Load => "Open scene",
            PromptMode::Import => "Import model",
            PromptMode::Export => "Export OBJ",
            PromptMode::ExportUsd => "Export USD stage",
            PromptMode::ExportBgeo => "Export BGEO",
            PromptMode::ExportVdb => "Export VDB",
            PromptMode::SaveAsset => "Save HDA asset",
            PromptMode::LoadAsset => "Load HDA asset",
            PromptMode::EnvMap => "Load environment map",
            PromptMode::Render => "Render still",
        }
    }

    fn default_path(self) -> &'static str {
        match self {
            PromptMode::Export => "export.obj",
            PromptMode::ExportUsd => "export.usda",
            PromptMode::ExportBgeo => "export.bgeo",
            PromptMode::ExportVdb => "export.vdb",
            PromptMode::Import => "model.glb",
            PromptMode::SaveAsset | PromptMode::LoadAsset => "asset.streamhda",
            PromptMode::EnvMap => "environment.hdr",
            PromptMode::Render => "render.png",
            _ => "scene.json",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            PromptMode::Import => crate::import::FORMAT_HINT,
            PromptMode::Export => "export.obj",
            PromptMode::ExportUsd => {
                "export.usda · stage with a mesh or instancer, camera, lights and a preview material"
            }
            PromptMode::ExportBgeo => {
                "export.bgeo or export.bgeo.sc · Houdini binary JSON polygon geometry (gzip .sc)"
            }
            PromptMode::ExportVdb => {
                "export.vdb · OpenVDB float grids (level set or fog volume) that Houdini and Blender open"
            }
            PromptMode::SaveAsset | PromptMode::LoadAsset => {
                "asset.streamhda · Subnet plus promoted parameter interface"
            }
            PromptMode::EnvMap => "environment.hdr or environment.exr · equirectangular HDR map",
            PromptMode::Render => {
                "render.png · 800×450 PNG with AOVs, path tracing and an optional _texture.png"
            }
            _ => "scene.json",
        }
    }

    fn confirm_label(self) -> &'static str {
        match self {
            PromptMode::Save => "Save",
            PromptMode::Load => "Open",
            PromptMode::Import => "Import",
            PromptMode::Export => "Export",
            PromptMode::ExportUsd => "Export",
            PromptMode::ExportBgeo => "Export",
            PromptMode::ExportVdb => "Export",
            PromptMode::SaveAsset => "Save asset",
            PromptMode::LoadAsset => "Load asset",
            PromptMode::EnvMap => "Load map",
            PromptMode::Render => "Render",
        }
    }
}

struct Prompt {
    open: bool,
    mode: PromptMode,
    path: String,
    error: Option<String>,
    render_width: u32,
    render_height: u32,
    render_samples: u32,
    render_denoise: bool,
    render_aovs: bool,
    render_path_trace: bool,
    render_bounces: u32,
    texture: String,
}

impl Default for Prompt {
    fn default() -> Self {
        Self {
            open: false,
            mode: PromptMode::Save,
            path: PromptMode::Save.default_path().to_string(),
            error: None,
            render_width: 800,
            render_height: 450,
            render_samples: 2,
            render_denoise: true,
            render_aovs: true,
            render_path_trace: false,
            render_bounces: 3,
            texture: String::new(),
        }
    }
}

/// PNG and PPM paths in a folder, for the texture picker.
fn image_files(folder: &std::path::Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| {
                    extension.eq_ignore_ascii_case("png") || extension.eq_ignore_ascii_case("ppm")
                })
        })
        .map(|path| path.display().to_string())
        .collect()
}

impl Prompt {
    fn open_as(&mut self, mode: PromptMode) {
        if !self.open || self.mode != mode {
            self.path = mode.default_path().to_string();
        }
        self.mode = mode;
        self.open = true;
        self.error = None;
    }
}

#[derive(Clone)]
struct Snapshot {
    graph: Graph,
    selected: Option<NodeId>,
    timeline: Playback,
}

#[derive(Clone)]
struct Clip {
    title: String,
    kind: NodeKind,
    params: Values,
    anim: Anim,
    subnet: Option<Box<Graph>>,
    hda: Option<crate::hda::HdaInterface>,
    hda_values: Values,
}

struct Shot {
    path: PathBuf,
    frame: f32,
    frames: u32,
    requested: bool,
}

pub struct App {
    dock: DockState<Pane>,
    main_dock: DockState<Pane>,
    graph: Graph,
    /// The scene file path last opened or saved, empty when unsaved.
    scene_path: String,
    selected: Option<NodeId>,
    viewport: Viewport,
    network: NetworkEditor,
    prompt: Prompt,
    render_pane: RenderPaneState,
    /// Local render farm queue pane: server address, form, snapshot and browser queue.
    farm: crate::farm::FarmPaneState,
    /// Installed add-on assets: listed by the Add-ons pane and the network
    /// Add menu, and the raw material for add-on nodes.
    addons: Vec<crate::addons::InstalledAsset>,
    /// Desktop Add-ons pane install field: path to a .hda or .otl file.
    addon_path: String,
    /// Last install or remove message shown by the Add-ons pane.
    addons_message: String,
    hint: String,
    snackbar: Option<(String, f64)>,
    /// Transient notification stack drawn in the top-right corner.
    toasts: crate::ui::Toasts,
    timeline: Playback,
    playing: bool,
    space_down: bool,
    space_chord: bool,
    auto_update: bool,
    loop_playback: bool,
    last_time: f64,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// The graph state captured when the last clean frame ended, so the undo
    /// snapshot is cloned only after the graph changes, not on every frame.
    undo_baseline: Option<Graph>,
    /// Reusable display + gizmo geometry for the scene view.
    scene_cache: crate::panes::SceneGeometryCache,
    clipboard: Option<Clip>,
    shot: Option<Shot>,
    shelf_tab: ShelfTab,
    context_tab: Option<usize>,
    workspace_tab: WorkspaceTab,
    active_tool: ViewportTool,
    spreadsheet_mode: SpreadsheetMode,

    range_memory: Option<(f32, f32)>,
    display_options: bool,
    /// Houdini's P: a floating parameter pane for the selected operator.
    parameters_window: bool,
    // The Path node and control point currently dragged by the Curve tool.
    curve_drag: Option<(NodeId, usize)>,
    /// The spline network and control points of the pen curve in progress.
    spline_pen: Option<(NodeId, Vec<u32>)>,
    /// The sculpt tool session: the Heightfield node and its layer stack.
    sculpt_session: Option<SculptSession>,
    /// One undo step per sculpt stroke, like the viewport transform drag.
    sculpt_drag_active: bool,
    sculpt_drag_recorded: bool,
    /// The axis handle under a transform drag, or held down via X/C/V.
    handle_axis: Option<usize>,
    /// True while a viewport Move/Rotate/Scale drag is in progress. All graph
    /// edits in one drag share the snapshot taken when the drag started.
    transform_drag_active: bool,
    transform_drag_recorded: bool,
    /// Subnet nodes from the root into the network being edited.
    subnet_path: Vec<NodeId>,
    /// Their titles, shown as the network breadcrumb.
    subnet_labels: Vec<String>,
    last_tool: Option<ShelfTool>,
    /// A TOP cook prepared for a docs shot, so the TOP pane opens on real items.
    top_shot_cook: Option<crate::top::Cook>,
    /// The in-app HScript Console transcript, session and input line.
    console: crate::hscript::ConsoleState,
    /// The inner VOP node selected in the VOP Network editor and Properties.
    vop_selected: u32,
    /// All VOP nodes selected on the canvas; the primary is `vop_selected`.
    vop_selected_many: Vec<u32>,
    /// The VOP output port a wire is being dragged from, if any.
    vop_link: Option<(u32, usize)>,
    /// Undo and redo history for each VOP canvas, cleared with the scene.
    vop_history: std::collections::HashMap<String, crate::panes::VopHistory>,
    /// True when the VOP Network pane shows the compiled VEX source panel.
    vop_vex_open: bool,
    /// The VOP node the compiled VEX panel was opened for.
    vop_vex_node: Option<NodeId>,
    /// Input time of the last Copy click, for the Copied note.
    vop_vex_copied: f64,
    /// A docs scene draws the whole workspace, not one pane.
    docs_shot: bool,
    /// Give the Parameters column extra width in docs shots whose selected
    /// operator has a ramp or long parameter list (attribute-tools).
    docs_wide_params: bool,
    /// Draw the live CPU material overlay in documentation shots too.
    pub(crate) force_vex_overlay: bool,
    /// Cached Scene View live CPU preview (texture, key and settle time).
    pub(crate) vex_preview: crate::panes::PreviewCache,
    /// Open the Help/About popup for its offscreen shot.
    about_shot: bool,
    /// Warnings from pythonrc, ready and uiready startup scripts.
    startup_warnings: Vec<crate::python::StartupWarning>,
    /// Set after uiready.py has had its first chance to run.
    ui_ready_done: bool,
    /// Window width the dock split was last set for.
    dock_width: f32,
    /// Docs shots only: wider Parameters column when a node has a long
    /// control or info card (0 keeps `theme::PARAMS_WIDTH`).
    docs_param_width: f32,
}

/// Walk from the root into the Subnet child network at `path`.
fn subnet_graph_mut<'a>(graph: &'a mut Graph, path: &[NodeId]) -> &'a mut Graph {
    let Some((id, rest)) = path.split_first() else {
        return graph;
    };
    if graph.subnet(*id).is_none() {
        return graph;
    }
    subnet_graph_mut(graph.subnet_mut(*id).expect("checked above"), rest)
}

/// Compress point indices into a Houdini group spec (`0 2 5-9`).
fn component_spec(points: &[u32]) -> String {
    let mut sorted = points.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts = Vec::new();
    let mut start: Option<u32> = None;
    let mut previous = 0;
    for point in sorted {
        match start {
            None => {
                start = Some(point);
                previous = point;
            }
            Some(_) if point == previous + 1 => previous = point,
            Some(begin) => {
                parts.push(if begin == previous {
                    format!("{begin}")
                } else {
                    format!("{begin}-{previous}")
                });
                start = Some(point);
                previous = point;
            }
        }
    }
    if let Some(begin) = start {
        parts.push(if begin == previous {
            format!("{begin}")
        } else {
            format!("{begin}-{previous}")
        });
    }
    parts.join(" ")
}

fn undo_step(
    undo: &mut Vec<Snapshot>,
    redo: &mut Vec<Snapshot>,
    graph: &mut Graph,
    selected: &mut Option<NodeId>,
    timeline: &mut Playback,
) -> bool {
    let Some(snapshot) = undo.pop() else {
        return false;
    };
    redo.push(Snapshot {
        graph: graph.clone(),
        selected: *selected,
        timeline: *timeline,
    });
    *graph = snapshot.graph;
    *selected = snapshot.selected;
    *timeline = snapshot.timeline;
    graph.set_frame(timeline.frame);
    true
}

fn redo_step(
    undo: &mut Vec<Snapshot>,
    redo: &mut Vec<Snapshot>,
    graph: &mut Graph,
    selected: &mut Option<NodeId>,
    timeline: &mut Playback,
) -> bool {
    let Some(snapshot) = redo.pop() else {
        return false;
    };
    undo.push(Snapshot {
        graph: graph.clone(),
        selected: *selected,
        timeline: *timeline,
    });
    *graph = snapshot.graph;
    *selected = snapshot.selected;
    *timeline = snapshot.timeline;
    graph.set_frame(timeline.frame);
    true
}

/// Control points and curve routes of the docs spline network: one 4 sided,
/// one 3 sided and one 5 sided patch loop with curved sides.
fn docs_spline_patch_network() -> (String, String) {
    fn patch_loop(
        points: &mut Vec<glam::Vec3>,
        curves: &mut Vec<Vec<u32>>,
        corners: &[glam::Vec3],
        mids: &[&[glam::Vec3]],
    ) {
        let base = points.len() as u32;
        let sides = corners.len();
        points.extend_from_slice(corners);
        for (side, side_mids) in mids.iter().enumerate() {
            let mut ring = vec![base + side as u32];
            for &mid in *side_mids {
                points.push(mid);
                ring.push(points.len() as u32 - 1);
            }
            ring.push(base + ((side + 1) % sides) as u32);
            curves.push(ring);
        }
    }
    let v = |x: f32, z: f32| glam::Vec3::new(x, 0.0, z);
    // Mid-side control points sit above the corners so every patch becomes a
    // curved dome that shows the live surface shading.
    let m = |x: f32, z: f32| glam::Vec3::new(x, 0.38, z);
    let mut points = Vec::new();
    let mut curves = Vec::new();
    // 4 sided patch on the left.
    patch_loop(
        &mut points,
        &mut curves,
        &[v(-3.4, -0.4), v(-0.6, -0.4), v(-0.6, 2.0), v(-3.4, 2.0)],
        &[
            &[m(-2.0, -0.95)],
            &[m(-0.02, 0.8)],
            &[m(-2.0, 2.58)],
            &[m(-3.98, 0.8)],
        ],
    );
    // 3 sided patch on the right back.
    patch_loop(
        &mut points,
        &mut curves,
        &[v(1.7, -1.9), v(0.5, 0.15), v(2.9, 0.15)],
        &[&[m(0.62, -1.15)], &[m(1.7, 0.74)], &[m(2.78, -1.15)]],
    );
    // 5 sided patch on the right front.
    patch_loop(
        &mut points,
        &mut curves,
        &[
            v(1.7, 1.3),
            v(0.18, 2.41),
            v(0.76, 4.19),
            v(2.64, 4.19),
            v(3.22, 2.41),
        ],
        &[
            &[m(0.65, 1.45)],
            &[m(0.0, 3.47)],
            &[m(1.7, 4.73)],
            &[m(3.4, 3.47)],
            &[m(2.75, 1.45)],
        ],
    );
    (
        crate::sop_spline::format_points(&points),
        crate::sop_spline::format_curves(&curves),
    )
}

/// A wavy open curve in the XZ plane on the row at `z`.
fn docs_wave_points(z: f32) -> String {
    let points = [
        glam::Vec3::new(0.0, 0.0, z),
        glam::Vec3::new(0.85, 0.0, z - 0.7),
        glam::Vec3::new(1.7, 0.0, z + 0.6),
        glam::Vec3::new(2.55, 0.0, z - 0.6),
        glam::Vec3::new(3.4, 0.0, z + 0.5),
        glam::Vec3::new(4.25, 0.0, z),
    ];
    crate::sop_spline::format_points(&points)
}

/// Add a node with a readable title, used only by the docs scenes.
fn docs_add(graph: &mut Graph, title: &str, kind: NodeKind, pos: [f32; 2]) -> NodeId {
    let id = graph.add_node(kind, pos);
    if let Some(node) = graph.node_mut(id) {
        node.title = title.to_string();
    }
    id
}

fn docs_connect(graph: &mut Graph, source: NodeId, dest: NodeId) {
    graph.connect(source, dest, 0);
}

fn docs_set(graph: &mut Graph, id: NodeId, index: usize, value: Value) {
    if let Some(node) = graph.node_mut(id)
        && index < node.params.0.len()
    {
        node.params.0[index] = value;
    }
}

/// Fill a Pane menu with the built-in panes, then the loaded Python panels
/// under a **Python panels** heading.  The title is the panel's own title.
fn pane_menu_entries(ui: &mut egui::Ui, open_panes: &[Pane], action: &mut Option<Action>) {
    for pane in Pane::ALL {
        let open = open_panes.contains(&pane);
        let label = if open {
            format!("✓ {}", pane.title())
        } else {
            pane.title()
        };
        if theme::menu_item(ui, &label) {
            *action = Some(Action::OpenPane(pane));
            ui.close();
        }
    }
    theme::divider(ui);
    ui.label(
        RichText::new("Python panels")
            .font(theme::label_small())
            .color(theme::text_muted()),
    );
    ui.add_space(2.0);
    let panels = crate::panels::loaded_panels();
    if panels.is_empty() {
        ui.label(
            RichText::new("No panels loaded")
                .font(theme::body_small())
                .color(theme::text_muted()),
        );
    }
    for meta in panels {
        let pane = Pane::PythonPanel(meta.name);
        let open = open_panes.contains(&pane);
        let label = if open {
            format!("✓ {}", meta.title)
        } else {
            meta.title
        };
        if theme::menu_item(ui, &label) {
            *action = Some(Action::OpenPane(pane));
            ui.close();
        }
    }
}

/// A dock's egui tree stores a `Rect` for each node. Before the first frame
/// those rects hold non-finite numbers, which `serde_json` writes as `null`
/// and then refuses to read back. Replace those placeholders with zero so a
/// layout saved at any time can always be loaded again.
fn dock_layout_json(dock: &DockState<Pane>) -> Option<serde_json::Value> {
    let mut value = serde_json::to_value(dock).ok()?;
    sanitize_dock_rects(&mut value);
    Some(value)
}

fn dock_from_layout_json(
    value: &mut serde_json::Value,
) -> Result<DockState<Pane>, serde_json::Error> {
    sanitize_dock_rects(value);
    serde_json::from_value(value.clone())
}

fn sanitize_dock_rects(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            let is_rect = map.contains_key("min") && map.contains_key("max");
            for (key, child) in map.iter_mut() {
                if is_rect && (key == "min" || key == "max") {
                    if let Some(point) = child.as_object_mut() {
                        for axis in ["x", "y"] {
                            if point.get(axis).is_some_and(serde_json::Value::is_null) {
                                point.insert(axis.to_string(), serde_json::json!(0.0));
                            }
                        }
                    }
                }
                sanitize_dock_rects(child);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                sanitize_dock_rects(item);
            }
        }
        _ => {}
    }
}

impl App {
    fn base() -> Self {
        let mut app = Self {
            dock: build_dock(),
            main_dock: build_main_dock(),
            graph: Graph::new(),
            scene_path: String::new(),
            selected: None,
            viewport: Viewport::default(),
            network: NetworkEditor::new(),
            prompt: Prompt::default(),
            render_pane: RenderPaneState::default(),
            farm: crate::farm::FarmPaneState::default(),
            addons: crate::addons::store::list(),
            addon_path: String::new(),
            addons_message: String::new(),
            hint: "Shift+RMB to toggle full range".to_string(),
            snackbar: None,
            toasts: crate::ui::Toasts::new(),
            timeline: Playback::default(),
            playing: false,
            space_down: false,
            space_chord: false,
            auto_update: true,
            loop_playback: true,
            last_time: 0.0,
            undo: Vec::new(),
            redo: Vec::new(),
            undo_baseline: None,
            scene_cache: crate::panes::SceneGeometryCache::default(),
            clipboard: None,
            shot: None,
            shelf_tab: ShelfTab::Create,
            context_tab: None,
            workspace_tab: WorkspaceTab::Build,
            active_tool: ViewportTool::Select,
            spreadsheet_mode: SpreadsheetMode::Points,
            range_memory: None,
            display_options: false,
            parameters_window: false,
            curve_drag: None,
            spline_pen: None,
            sculpt_session: None,
            sculpt_drag_active: false,
            sculpt_drag_recorded: false,
            handle_axis: None,
            transform_drag_active: false,
            transform_drag_recorded: false,
            subnet_path: Vec::new(),
            subnet_labels: Vec::new(),
            last_tool: None,
            top_shot_cook: None,
            console: crate::hscript::ConsoleState::default(),
            vop_selected: 0,
            vop_selected_many: Vec::new(),
            vop_link: None,
            vop_history: std::collections::HashMap::new(),
            vop_vex_open: false,
            vop_vex_node: None,
            vop_vex_copied: 0.0,
            docs_shot: false,
            docs_wide_params: false,
            force_vex_overlay: false,
            vex_preview: crate::panes::PreviewCache::default(),
            about_shot: false,
            startup_warnings: Vec::new(),
            ui_ready_done: false,
            dock_width: 0.0,
            docs_param_width: 0.0,
        };
        // Long For-Each loops run in batches so the UI stays responsive and
        // the status bar can show progress and a Cancel button.
        app.graph.incremental_loops = true;
        app
    }

    #[cfg(test)]
    fn headless() -> Self {
        Self::base()
    }

    pub fn new(
        cc: &eframe::CreationContext<'_>,
        shot: Option<ShotRequest>,
        scene_path: Option<std::path::PathBuf>,
    ) -> Self {
        // Settings loaded before the window started (desktop main, browser
        // web entry) decide the first theme, density and live overrides.
        crate::settings::apply_theme(&cc.egui_ctx);

        if let Some(render_state) = cc.wgpu_render_state.as_ref() {
            let resources = ViewportResources::new(
                &render_state.device,
                render_state.target_format,
                Msaa::default().samples(),
            );
            render_state
                .renderer
                .write()
                .callback_resources
                .insert(resources);
        }

        let mut app = Self::base();
        if let Some(notice) = crate::settings::take_startup_notice() {
            app.startup_warnings.push(crate::python::StartupWarning {
                summary: notice.clone(),
                traceback: format!(
                    "{notice}\nSettings are stored at {}",
                    crate::settings::storage_label()
                ),
            });
        }
        let capture = shot.is_some();

        if let Some(path) = scene_path {
            match std::fs::read_to_string(&path) {
                Ok(text) => match Graph::from_scene_json(&text) {
                    Ok((graph, playback)) => {
                        app.selected = if graph.has_selection_state() {
                            graph.selected()
                        } else {
                            graph.display
                        };
                        app.timeline = playback;
                        app.graph = graph;
                        app.scene_path = path.display().to_string();
                        if let Some(layout) = app.graph.layout().cloned() {
                            app.apply_layout(&layout);
                        }
                        app.hint = if capture {
                            String::new()
                        } else {
                            format!("Opened scene from {}", path.display())
                        };
                    }
                    Err(error) => eprintln!("could not open {}: {error}", path.display()),
                },
                Err(error) => eprintln!("could not read {}: {error}", path.display()),
            }
        }

        if let Some(request) = shot {
            app.timeline.frame = request.frame;
            app.graph.set_frame(request.frame);
            app.shot = Some(Shot {
                path: request.path,
                frame: request.frame,
                frames: 0,
                requested: false,
            });
        }

        app.viewport.camera.home(None);
        app.startup_ready();
        if let Some(geometry) = app.graph.evaluate() {
            app.viewport.camera.frame(&geometry);
        }
        app
    }

    fn apply_script_changes(&mut self, changes: &crate::python::ScriptChanges) {
        self.graph.apply_python_changes(changes);
        if let Some(frame) = changes.frame {
            self.timeline.frame = frame;
            self.timeline.clamp();
            self.graph.set_frame(self.timeline.frame);
        }
    }

    fn collect_startup_warnings(&mut self) {
        self.startup_warnings
            .extend(crate::python::take_startup_warnings());
    }

    fn startup_ready_from(&mut self, path: Option<PathBuf>) {
        self.graph.set_playback(self.timeline);
        self.graph.set_frame(self.timeline.frame);
        if let Some(path) = path {
            let context = self.graph.hom_context();
            let outcome =
                crate::python::run_startup_file(crate::python::StartupKind::Ready, &path, &context);
            self.apply_script_changes(&outcome.changes);
        }
        self.collect_startup_warnings();
    }

    fn startup_ready(&mut self) {
        if !crate::python::startup_scripts_enabled() {
            self.collect_startup_warnings();
            return;
        }
        let path = crate::python::find_startup_script(crate::python::StartupKind::Ready);
        self.startup_ready_from(path);
    }

    fn startup_uiready_from(&mut self, path: Option<PathBuf>) {
        self.graph.set_playback(self.timeline);
        self.graph.set_frame(self.timeline.frame);
        if let Some(path) = path {
            let context = self.graph.hom_context();
            let outcome = crate::python::run_startup_file(
                crate::python::StartupKind::UiReady,
                &path,
                &context,
            );
            self.apply_script_changes(&outcome.changes);
        }
        self.collect_startup_warnings();
    }

    fn startup_uiready(&mut self) {
        if !crate::python::startup_scripts_enabled() {
            return;
        }
        let path = crate::python::find_startup_script(crate::python::StartupKind::UiReady);
        self.startup_uiready_from(path);
    }

    fn notify(&mut self, ctx: &egui::Context, message: impl Into<String>) {
        let text = message.into();
        self.snackbar = Some((text.clone(), ctx.input(|input| input.time) + 4.0));
        self.toasts.push(crate::ui::Tone::Info, &text, "");
    }

    fn record(&mut self, graph: Graph, selected: Option<NodeId>, timeline: Playback) {
        self.undo.push(Snapshot {
            graph,
            selected,
            timeline,
        });
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn undo(&mut self, ctx: &egui::Context) {
        if self.transform_drag_active || self.sculpt_drag_active {
            return;
        }
        if undo_step(
            &mut self.undo,
            &mut self.redo,
            &mut self.graph,
            &mut self.selected,
            &mut self.timeline,
        ) {
            // The restored graph may hold an older layer blob; the sculpt
            // tool reloads its session from the node on the next frame.
            self.sculpt_session = None;
            self.notify(ctx, "Undo");
        } else {
            self.notify(ctx, "Nothing to undo");
        }
    }

    fn redo(&mut self, ctx: &egui::Context) {
        if self.transform_drag_active || self.sculpt_drag_active {
            return;
        }
        if redo_step(
            &mut self.undo,
            &mut self.redo,
            &mut self.graph,
            &mut self.selected,
            &mut self.timeline,
        ) {
            self.sculpt_session = None;
            self.notify(ctx, "Redo");
        } else {
            self.notify(ctx, "Nothing to redo");
        }
    }

    fn copy_selected(&mut self, ctx: &egui::Context) {
        let Some(node) = self.selected.and_then(|id| self.active_graph().node(id)) else {
            self.notify(ctx, "Select an operator to copy");
            return;
        };
        let title = node.title.clone();
        self.clipboard = Some(Clip {
            title: title.clone(),
            kind: node.kind,
            params: node.params.clone(),
            anim: node.anim.clone(),
            subnet: node.subnet.clone(),
            hda: node.hda.clone(),
            hda_values: node.hda_values.clone(),
        });
        self.notify(ctx, format!("Copied {title}"));
    }

    fn duplicate_selected(&mut self, ctx: &egui::Context) -> bool {
        let Some(id) = self.selected else {
            self.notify(ctx, "Select an operator to duplicate");
            return false;
        };
        let Some(duplicate) = self.active_graph_mut().duplicate_node(id) else {
            return false;
        };
        self.selected = Some(duplicate);
        self.notify(ctx, "Duplicated the selected operator");
        true
    }

    fn paste(&mut self, ctx: &egui::Context) -> bool {
        let Some(clip) = self.clipboard.clone() else {
            self.notify(ctx, "Nothing to paste");
            return false;
        };
        let title = self.active_graph().unique_title(&clip.title);
        let pos = self
            .selected
            .and_then(|id| self.active_graph().node(id))
            .map(|node| [node.pos[0] + 28.0, node.pos[1] + 72.0])
            .unwrap_or([120.0, 120.0]);
        let id =
            self.active_graph_mut()
                .add_node_with(title, clip.kind, clip.params, clip.anim, pos);
        if let Some(node) = self.active_graph_mut().node_mut(id) {
            node.subnet = clip.subnet;
            node.hda = clip.hda;
            node.hda_values = clip.hda_values;
        }
        self.active_graph_mut().touch(id);
        self.selected = Some(id);
        self.notify(ctx, "Pasted the operator");
        true
    }

    /// Delete the selected points by appending a Delete SOP to the display
    /// chain, the way Houdini's Delete key builds a component group.
    fn delete_components(&mut self, ctx: &egui::Context) -> bool {
        if self.viewport.mode != ComponentMode::Points {
            self.notify(ctx, "Delete supports point selections; press 2 for points");
            return false;
        }
        let points = self.viewport.picked.clone();
        if self.active_graph().display.is_none() {
            self.notify(ctx, "Nothing is displayed to delete from");
            return false;
        }
        let id = {
            let graph = self.active_graph_mut();
            let display = graph.display.expect("display checked above");
            let position = graph
                .node(display)
                .map(|node| [node.pos[0], node.pos[1] + 96.0])
                .unwrap_or([0.0, 0.0]);
            let mut previous = Some(display);
            let id = graph.insert_sop(
                &mut previous,
                NodeKind::Delete,
                Some("Delete"),
                None,
                position,
            );
            if let Some(node) = graph.node_mut(id)
                && let Some(Value::Text(group)) = node.params.0.first_mut()
            {
                *group = component_spec(&points);
            }
            graph.touch(id);
            graph.set_display(Some(id));
            id
        };
        self.selected = Some(id);
        self.viewport.clear_picked();
        self.notify(
            ctx,
            format!(
                "Deleted {} selected point{}",
                points.len(),
                if points.len() == 1 { "" } else { "s" }
            ),
        );
        true
    }

    fn set_component_mode(&mut self, mode: ComponentMode) {
        if mode.is_component() {
            self.viewport.last_component_mode = mode;
            self.active_tool = ViewportTool::Select;
        }
        self.viewport.mode = mode;
    }

    /// Houdini's F8: switch between objects and the last component mode.
    fn toggle_component_mode(&mut self) {
        if self.viewport.mode == ComponentMode::Object {
            let mode = self.viewport.last_component_mode;
            self.viewport.mode = if mode.is_component() {
                mode
            } else {
                ComponentMode::Points
            };
            self.active_tool = ViewportTool::Select;
        } else {
            self.viewport.last_component_mode = self.viewport.mode;
            self.viewport.mode = ComponentMode::Object;
        }
    }

    fn delete_selected(&mut self, ctx: &egui::Context) -> bool {
        let Some(id) = self.selected else {
            self.notify(ctx, "Select an operator to delete");
            return false;
        };
        let fallback = {
            let graph = self.active_graph_mut();
            if !graph.remove_node(id) {
                return false;
            }
            graph.display.or_else(|| graph.first_node())
        };
        self.selected = fallback;
        self.notify(ctx, "Deleted the selected operator");
        true
    }

    /// The network currently being edited: the root, or a Subnet's child.
    fn active_graph(&self) -> &Graph {
        let mut graph = &self.graph;
        for id in &self.subnet_path {
            let Some(child) = graph.subnet(*id) else {
                break;
            };
            graph = child;
        }
        graph
    }

    fn active_graph_mut(&mut self) -> &mut Graph {
        subnet_graph_mut(&mut self.graph, &self.subnet_path)
    }

    fn free_camera(&mut self) {
        self.graph.active_camera = None;
    }

    fn free_view(&mut self, view: View) {
        self.free_camera();
        self.viewport.camera.set_view(view);
    }

    fn reframe(&mut self) {
        self.free_camera();
        if let Some(geometry) = self.graph.evaluate() {
            self.viewport.camera.frame(&geometry);
        }
    }

    fn home_camera(&mut self) {
        self.free_camera();
        // Houdini's Home Grid (Space+H / Alt+H) resets to the default view;
        // framing the display geometry is Home All, which is A / Shift+A.
        self.viewport.camera.home(None);
    }

    /// Frame the selected operator's geometry (Houdini's Home Selected is
    /// Space+G/F; Stream uses Alt+G/F, F and the Shift+G alias).
    fn frame_selected(&mut self) {
        self.free_camera();
        let target = self.selected.or(self.active_graph().display);
        if let Some(id) = target {
            if let Some(geometry) = self.active_graph_mut().evaluate_node(id) {
                self.viewport.camera.frame(&geometry);
            }
        }
    }

    fn key_all_channels(&mut self, ctx: &egui::Context) -> bool {
        let Some(id) = self.selected else {
            self.notify(ctx, "Select an operator to key its channels");
            return false;
        };
        let Some(node) = self.active_graph().node(id) else {
            return false;
        };
        let kind = node.kind;
        let params = node.params.clone();
        let hda = node.hda.clone();
        let hda_values = node.hda_values.clone();
        let mut anim = node.anim.clone();
        let frame = self.timeline.frame;
        let mut channels = 0;
        let mut keys = 0;
        for (index, schema) in nodes::def(kind).params.iter().enumerate() {
            let components = match schema.default {
                Value::Float(_) | Value::Int(_) => 1,
                Value::Vec3(_) => schema.components.max(1),
                _ => 0,
            };
            if components == 0 {
                continue;
            }
            for component in 0..components {
                let channel = crate::anim::channel(index, component);
                let base = match params.0.get(index) {
                    Some(Value::Float(value)) => *value,
                    Some(Value::Int(value)) => *value as f32,
                    Some(Value::Vec3(value)) => match component {
                        0 => value.x,
                        1 => value.y,
                        _ => value.z,
                    },
                    _ => continue,
                };
                let value = anim
                    .get(&channel)
                    .and_then(|curve| curve.value(frame))
                    .unwrap_or(base);
                let curve = anim.entry(channel).or_insert_with(Channel::default);
                if curve.set(frame, value) {
                    keys += 1;
                }
                channels += 1;
            }
        }
        if let Some(interface) = &hda {
            for (index, parameter) in interface.params.iter().enumerate() {
                let components = match parameter.default {
                    Value::Float(_) | Value::Int(_) => 1,
                    Value::Vec3(_) => 3,
                    _ => 0,
                };
                for component in 0..components {
                    let channel = crate::anim::channel(index, component);
                    let base = match hda_values.0.get(index) {
                        Some(Value::Float(value)) => *value,
                        Some(Value::Int(value)) => *value as f32,
                        Some(Value::Vec3(value)) => match component {
                            0 => value.x,
                            1 => value.y,
                            _ => value.z,
                        },
                        _ => continue,
                    };
                    let value = anim
                        .get(&channel)
                        .and_then(|curve| curve.value(frame))
                        .unwrap_or(base);
                    let curve = anim.entry(channel).or_insert_with(Channel::default);
                    if curve.set(frame, value) {
                        keys += 1;
                    }
                    channels += 1;
                }
            }
        }
        {
            let graph = self.active_graph_mut();
            if let Some(node) = graph.node_mut(id) {
                node.anim = anim;
            }
            graph.touch(id);
        }
        self.notify(
            ctx,
            format!(
                "Keyed {channels} channel{} · {keys} key{} at frame {:.0}",
                if channels == 1 { "" } else { "s" },
                if keys == 1 { "" } else { "s" },
                frame
            ),
        );
        channels > 0
    }

    fn channel_summary(&self) -> (usize, usize, usize) {
        let Some(id) = self.selected else {
            return (0, 0, 0);
        };
        let Some(node) = self.active_graph().node(id) else {
            return (0, 0, 0);
        };
        let animated = node.anim.values().filter(|curve| !curve.is_empty()).count();
        let keys: usize = node.anim.values().map(|curve| curve.keys.len()).sum();
        let mut total: usize = nodes::def(node.kind)
            .params
            .iter()
            .map(|param| match param.default {
                Value::Float(_) | Value::Int(_) => 1,
                Value::Vec3(_) => param.components.max(1),
                _ => 0,
            })
            .sum();
        if let Some(interface) = &node.hda {
            total += interface
                .params
                .iter()
                .map(|param| match param.default {
                    Value::Float(_) | Value::Int(_) => 1,
                    Value::Vec3(_) => 3,
                    _ => 0,
                })
                .sum::<usize>();
        }
        (keys, animated, total)
    }

    fn apply(&mut self, ctx: &egui::Context, action: Action) -> bool {
        let mut mutated = false;
        match action {
            Action::NewScene => {
                self.graph = Graph::new();
                self.scene_path.clear();
                self.timeline = Playback::default();
                self.selected = None;
                self.subnet_path.clear();
                self.subnet_labels.clear();
                self.graph.active_camera = None;
                self.playing = false;
                self.undo.clear();
                self.redo.clear();
                self.vop_history.clear();
                self.hint = "Empty network · press Tab to add a SOP".to_string();
                self.notify(ctx, "Started an empty scene");
                mutated = true;
            }
            Action::Save => self.prompt.open_as(PromptMode::Save),
            Action::Load => {
                #[cfg(target_arch = "wasm32")]
                {
                    crate::web::pick_text_file(".json,application/json");
                    self.notify(ctx, "Choose a scene JSON file");
                }
                #[cfg(not(target_arch = "wasm32"))]
                self.prompt.open_as(PromptMode::Load);
            }
            Action::Import => {
                #[cfg(target_arch = "wasm32")]
                {
                    crate::web::pick_model_file();
                    self.notify(ctx, "Choose a model file");
                }
                #[cfg(not(target_arch = "wasm32"))]
                self.prompt.open_as(PromptMode::Import);
            }
            Action::Export => self.prompt.open_as(PromptMode::Export),
            Action::ExportUsd => self.prompt.open_as(PromptMode::ExportUsd),
            Action::ExportBgeo => self.prompt.open_as(PromptMode::ExportBgeo),
            Action::ExportVdb => self.prompt.open_as(PromptMode::ExportVdb),
            Action::SaveAsset => self.prompt.open_as(PromptMode::SaveAsset),
            Action::LoadAsset => {
                #[cfg(target_arch = "wasm32")]
                {
                    crate::web::pick_asset_file(".streamhda,.json,application/json");
                    self.notify(ctx, "Choose a subnet asset file");
                }
                #[cfg(not(target_arch = "wasm32"))]
                self.prompt.open_as(PromptMode::LoadAsset);
            }
            Action::Render => self.prompt.open_as(PromptMode::Render),
            Action::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Action::Undo => self.undo(ctx),
            Action::Redo => self.redo(ctx),
            Action::DuplicateNode => mutated = self.duplicate_selected(ctx),
            Action::CopyNode => self.copy_selected(ctx),
            Action::PasteNode => mutated = self.paste(ctx),
            Action::DeleteNode => mutated = self.delete_selected(ctx),
            Action::AddNode(kind) => {
                let id = create_sop(
                    subnet_graph_mut(&mut self.graph, &self.subnet_path),
                    &mut self.selected,
                    kind,
                    None,
                );
                if kind == NodeKind::File {
                    self.selected = Some(id);
                }
                self.notify(ctx, format!("Added {}", kind.label()));
                mutated = true;
            }
            Action::ReloadAssets => {
                let mut count = 0;
                for id in self.graph.nodes() {
                    if self
                        .graph
                        .node(id)
                        .is_some_and(|node| node.kind == NodeKind::File)
                    {
                        self.graph.touch(id);
                        count += 1;
                    }
                }
                self.notify(
                    ctx,
                    format!(
                        "Reloaded {count} file asset{}",
                        if count == 1 { "" } else { "s" }
                    ),
                );
                mutated = count > 0;
            }
            Action::RepeatTool => {
                if let Some(tool) = self.last_tool {
                    mutated |= self.use_shelf_tool(ctx, tool);
                }
            }
            Action::DisplayOptions => self.display_options = !self.display_options,
            Action::ToggleLoop => self.loop_playback = !self.loop_playback,
            Action::ToggleTheme => {
                let _ = crate::settings::toggle_theme(ctx);
                self.notify(
                    ctx,
                    format!("{} theme", if theme::dark() { "Dark" } else { "Light" }),
                );
            }
            Action::FrameGeometry => {
                self.reframe();
                self.notify(ctx, "Framed the display geometry");
            }
            Action::FrameSelected => {
                self.frame_selected();
                self.notify(ctx, "Framed the selected operator");
            }
            Action::Home => {
                self.home_camera();
                self.notify(ctx, "Home view");
            }
            Action::ViewPerspective => self.free_view(View::Perspective),
            Action::ViewTop => self.free_view(View::Top),
            Action::ViewFront => self.free_view(View::Front),
            Action::ViewRight => self.free_view(View::Right),
            Action::ToggleWireframe => self.viewport.wireframe = !self.viewport.wireframe,
            Action::ToggleGrid => self.viewport.grid = !self.viewport.grid,
            Action::ToggleOrtho => {
                self.free_camera();
                self.viewport.camera.ortho = !self.viewport.camera.ortho;
            }
            Action::ToggleQuad => self.viewport.quad = !self.viewport.quad,
            Action::ToggleParameters => self.parameters_window = !self.parameters_window,
            Action::KeyAllChannels => mutated = self.key_all_channels(ctx),
            Action::OpenPane(pane) => self.ensure_pane(pane),
            Action::ResetLayout => {
                self.dock = build_dock();
                self.main_dock = build_main_dock();
                self.notify(ctx, "Workspace layout reset");
            }
        }
        mutated
    }

    fn layout_snapshot(&self) -> crate::graph::SceneLayout {
        crate::graph::SceneLayout {
            workspace: match self.workspace_tab {
                WorkspaceTab::Build => "build",
                WorkspaceTab::Main => "main",
            }
            .to_string(),
            build: dock_layout_json(&self.dock),
            main: dock_layout_json(&self.main_dock),
        }
    }

    fn apply_layout(&mut self, layout: &crate::graph::SceneLayout) {
        if let Some(mut build) = layout.build.clone()
            && let Ok(dock) = dock_from_layout_json(&mut build)
        {
            self.dock = dock;
        }
        if let Some(mut main) = layout.main.clone()
            && let Ok(dock) = dock_from_layout_json(&mut main)
        {
            self.main_dock = dock;
        }
        if layout.workspace == "main" {
            self.workspace_tab = WorkspaceTab::Main;
        } else if layout.workspace == "build" {
            self.workspace_tab = WorkspaceTab::Build;
        }
    }

    fn active_dock(&self) -> &DockState<Pane> {
        match self.workspace_tab {
            WorkspaceTab::Build => &self.dock,
            WorkspaceTab::Main => &self.main_dock,
        }
    }

    fn active_dock_mut(&mut self) -> &mut DockState<Pane> {
        match self.workspace_tab {
            WorkspaceTab::Build => &mut self.dock,
            WorkspaceTab::Main => &mut self.main_dock,
        }
    }

    fn ensure_pane(&mut self, pane: Pane) {
        let dock = self.active_dock_mut();
        if let Some(path) = dock.find_tab(&pane) {
            let _ = dock.set_active_tab(path);
        } else {
            dock.push_to_focused_leaf(pane);
        }
    }

    fn focus_or_add_pane(&mut self, path: NodePath, pane: Pane) {
        let dock = self.active_dock_mut();
        if let Some(existing) = dock.find_tab(&pane) {
            let _ = dock.set_active_tab(existing);
        } else {
            dock[path.surface].push_to_focused_leaf(pane);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) -> bool {
        if ctx.memory(|memory| memory.focused().is_some()) {
            return false;
        }
        // Ctrl+Shift+T switches between the dark and the light Ember theme.
        if ctx.input(|input| {
            input.modifiers.command && input.modifiers.shift && input.key_pressed(egui::Key::T)
        }) {
            return self.apply(ctx, Action::ToggleTheme);
        }
        let mut mutated = false;
        let (
            _space,
            left,
            right,
            home,
            frame_key,
            letter_h,
            letter_g,
            letter_w,
            letter_o,
            letter_n,
            letter_p,
            key_all,
        ) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::Space),
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
                input.key_pressed(egui::Key::Home),
                input.key_pressed(egui::Key::F),
                input.key_pressed(egui::Key::H),
                input.key_pressed(egui::Key::G),
                input.key_pressed(egui::Key::W),
                input.key_pressed(egui::Key::O) && !input.modifiers.shift,
                input.key_pressed(egui::Key::N),
                input.key_pressed(egui::Key::P)
                    && !input.modifiers.shift
                    && !input.modifiers.command,
                input.modifiers.shift && input.key_pressed(egui::Key::K),
            )
        });
        // Houdini's D opens the display options and Q repeats the last tool
        // that was placed, with no modifier on either.
        let (letter_d, letter_q) = ctx.input(|input| {
            (
                input.key_pressed(egui::Key::D) && !input.modifiers.command,
                input.key_pressed(egui::Key::Q) && !input.modifiers.command,
            )
        });
        // Houdini's network keys: Shift+P leaves a sticky note and `=` adds a
        // File SOP.
        let (note_key, file_key, box_key) = ctx.input(|input| {
            (
                input.modifiers.shift
                    && !input.modifiers.command
                    && input.key_pressed(egui::Key::P),
                !input.modifiers.command && input.key_pressed(egui::Key::Equals),
                input.modifiers.shift
                    && !input.modifiers.command
                    && input.key_pressed(egui::Key::O),
            )
        });
        // Houdini's 1–5 choose the selection mode; the standard views keep
        // their Space chords (Space+1–4) and the View menu.
        let (mode_keys, f8) = ctx.input(|input| {
            (
                [
                    input.key_pressed(egui::Key::Num1),
                    input.key_pressed(egui::Key::Num2),
                    input.key_pressed(egui::Key::Num3),
                    input.key_pressed(egui::Key::Num4),
                    input.key_pressed(egui::Key::Num5),
                ],
                input.key_pressed(egui::Key::F8),
            )
        });
        let (control, shift, z, y, s, o, c, v, d, i, delete) = ctx.input(|input| {
            (
                input.modifiers.command,
                input.modifiers.shift,
                input.key_pressed(egui::Key::Z),
                input.key_pressed(egui::Key::Y),
                input.key_pressed(egui::Key::S),
                input.key_pressed(egui::Key::O),
                input.key_pressed(egui::Key::C),
                input.key_pressed(egui::Key::V),
                input.key_pressed(egui::Key::D),
                input.key_pressed(egui::Key::I),
                input.key_pressed(egui::Key::Delete),
            )
        });
        // Houdini's scene-view tool and framing keys. Houdini accepts Space or
        // Alt as the temporary view modifier; Stream keeps Space for playback
        // and supports the same chords with Alt.
        let (
            alt,
            frame_all,
            frame_selected,
            alt_frame_selected,
            select_tool,
            move_tool,
            rotate_tool,
            scale_tool,
            escape,
            enter,
        ) = ctx.input(|input| {
            (
                input.modifiers.alt,
                input.key_pressed(egui::Key::A),
                input.modifiers.shift && input.key_pressed(egui::Key::G),
                input.modifiers.alt && input.key_pressed(egui::Key::G),
                input.key_pressed(egui::Key::S),
                input.key_pressed(egui::Key::T),
                input.key_pressed(egui::Key::R),
                input.key_pressed(egui::Key::E),
                input.key_pressed(egui::Key::Escape),
                input.key_pressed(egui::Key::Enter),
            )
        });

        if control {
            if z {
                if shift {
                    self.redo(ctx);
                } else {
                    self.undo(ctx);
                }
            } else if y {
                self.redo(ctx);
            } else if s {
                self.prompt.open_as(PromptMode::Save);
            } else if o {
                #[cfg(target_arch = "wasm32")]
                crate::web::pick_text_file(".json,application/json");
                #[cfg(not(target_arch = "wasm32"))]
                self.prompt.open_as(PromptMode::Load);
            } else if i {
                #[cfg(target_arch = "wasm32")]
                crate::web::pick_model_file();
                #[cfg(not(target_arch = "wasm32"))]
                self.prompt.open_as(PromptMode::Import);
            } else if c {
                self.copy_selected(ctx);
            } else if v {
                mutated |= self.paste(ctx);
            } else if d {
                mutated |= self.duplicate_selected(ctx);
            } else if letter_n {
                mutated |= self.apply(ctx, Action::NewScene);
            }
            return mutated;
        }

        if key_all {
            mutated |= self.key_all_channels(ctx);
        }
        // Houdini holds Space for the view tool and its chords, and Stream's
        // bare Space is playback. A tap only counts when Space comes up
        // without a chord, so Space+H never also starts playback.
        let (
            space_down,
            space_home,
            space_all,
            space_selected,
            space_ortho,
            space_quad,
            space_view,
        ) = ctx.input(|input| {
            let held = input.key_down(egui::Key::Space);
            (
                held,
                held && input.key_pressed(egui::Key::H),
                held && input.key_pressed(egui::Key::A),
                held && input.key_pressed(egui::Key::G),
                held && input.key_pressed(egui::Key::O),
                held && input.key_pressed(egui::Key::B),
                [
                    held && input.key_pressed(egui::Key::Num1),
                    held && input.key_pressed(egui::Key::Num2),
                    held && input.key_pressed(egui::Key::Num3),
                    held && input.key_pressed(egui::Key::Num4),
                ],
            )
        });
        if space_down {
            if !self.space_down {
                self.space_down = true;
                self.space_chord = false;
            }
            if space_home
                || space_all
                || space_selected
                || space_ortho
                || space_quad
                || space_view.into_iter().any(|chord| chord)
            {
                self.space_chord = true;
            }
        } else if self.space_down {
            self.space_down = false;
            if !self.space_chord {
                self.playing = !self.playing;
                self.last_time = ctx.input(|input| input.time);
            }
        }
        let home = home || space_home;
        let frame_all = frame_all || space_all;
        let frame_selected = frame_selected || space_selected;
        let letter_o = letter_o || space_ortho;
        if space_quad {
            self.viewport.quad = !self.viewport.quad;
        }
        let view_one = space_view[0];
        let view_two = space_view[1];
        let view_three = space_view[2];
        let view_four = space_view[3];
        for (index, mode) in [
            ComponentMode::Object,
            ComponentMode::Points,
            ComponentMode::Edges,
            ComponentMode::Primitives,
            ComponentMode::Vertices,
        ]
        .into_iter()
        .enumerate()
        {
            if mode_keys[index] {
                self.set_component_mode(mode);
            }
        }
        if f8 {
            self.toggle_component_mode();
        }

        if left {
            self.timeline.step(-1.0);
            self.graph.set_frame(self.timeline.frame);
        }
        if right {
            self.timeline.step(1.0);
            self.graph.set_frame(self.timeline.frame);
        }
        if home {
            self.network.fit = true;
        }
        if frame_all {
            self.reframe();
        }
        if frame_key {
            // Houdini's F frames the selection and falls back to everything.
            if self.selected.is_some() {
                self.frame_selected();
            } else {
                self.reframe();
            }
        }
        if frame_selected || alt_frame_selected {
            self.frame_selected();
        }
        if letter_h {
            self.home_camera();
        }
        if letter_g && !shift && !alt {
            self.viewport.grid = !self.viewport.grid;
        }
        if letter_w {
            self.viewport.wireframe = !self.viewport.wireframe;
        }
        if letter_o {
            self.free_camera();
            self.viewport.camera.ortho = !self.viewport.camera.ortho;
        }
        if select_tool || move_tool || rotate_tool || scale_tool {
            self.free_camera();
            self.active_tool = if move_tool {
                ViewportTool::Move
            } else if rotate_tool {
                ViewportTool::Rotate
            } else if scale_tool {
                ViewportTool::Scale
            } else {
                ViewportTool::Select
            };
        }
        if escape {
            // Houdini's Esc is the View tool, not Select.
            self.free_camera();
            self.active_tool = ViewportTool::Orbit;
        }
        // Houdini's Curve tool: Enter with a Path SOP selected edits it.
        if enter
            && self.active_tool != ViewportTool::Curve
            && self.selected.is_some_and(|id| {
                self.active_graph()
                    .node(id)
                    .is_some_and(|node| node.kind == NodeKind::Path)
            })
        {
            self.active_tool = ViewportTool::Curve;
            self.notify(
                ctx,
                "Curve tool · click to add · drag to move · Shift-click to remove",
            );
        }
        if enter
            && self.active_tool != ViewportTool::PolyDraw
            && self.selected.is_some_and(|id| {
                self.active_graph()
                    .node(id)
                    .is_some_and(|node| node.kind == NodeKind::PolyDraw)
            })
        {
            self.active_tool = ViewportTool::PolyDraw;
            self.notify(
                ctx,
                "PolyDraw · click to add points · drag to move · Shift-click to remove",
            );
        }
        if letter_d {
            self.display_options = !self.display_options;
        }
        if letter_p {
            self.parameters_window = !self.parameters_window;
        }
        if letter_q {
            if let Some(tool) = self.last_tool {
                mutated |= self.use_shelf_tool(ctx, tool);
            }
        }
        if note_key {
            self.network.note_requested = true;
        }
        if file_key {
            mutated |= self.apply(ctx, Action::AddNode(NodeKind::File));
        }
        if box_key {
            self.network.box_requested = true;
        }
        if view_one {
            self.free_view(View::Perspective);
        }
        if view_two {
            self.free_view(View::Top);
        }
        if view_three {
            self.free_view(View::Front);
        }
        if view_four {
            self.free_view(View::Right);
        }
        if delete {
            if self.viewport.mode.is_component() && self.viewport.selection_count() > 0 {
                mutated |= self.delete_components(ctx);
            } else {
                mutated |= self.delete_selected(ctx);
            }
        }
        mutated
    }

    /// The Display options window, Houdini's `D`: the view toggles, the
    /// playback range and the framing commands in one small dialog.
    fn display_options_window(&mut self, ctx: &egui::Context) {
        if !self.display_options {
            return;
        }
        let mut open = self.display_options;
        crate::ui::drawer(
            ctx,
            "display-options",
            "Display options",
            &mut open,
            300.0,
            |ui| {
                theme::overline(ui, "View");
                crate::ui::check(ui, &mut self.viewport.wireframe, "Wireframe");
                crate::ui::check(ui, &mut self.viewport.grid, "Ground grid");
                crate::ui::check(ui, &mut self.viewport.camera.ortho, "Orthographic");
                theme::overline(ui, "Anti-aliasing");
                let modes = [Msaa::Off, Msaa::X2, Msaa::X4];
                let labels: Vec<&str> = modes.iter().map(|msaa| msaa.label()).collect();
                let mut current = modes
                    .iter()
                    .position(|msaa| *msaa == self.viewport.msaa)
                    .unwrap_or(0);
                if crate::ui::radio_group(ui, &mut current, &labels, true) {
                    self.viewport.msaa = modes[current];
                }
                crate::ui::separator(ui);
                theme::overline(ui, "Playback");
                crate::ui::check(ui, &mut self.loop_playback, "Loop playback");
                ui.horizontal(|ui| {
                    ui.label("Range");
                    let mut start = f64::from(self.timeline.start);
                    if crate::ui::stepper(ui, &mut start, 0.0..=1_000_000.0, 1.0, 0, 54.0) {
                        self.timeline.start = start as f32;
                    }
                    ui.label("to");
                    let mut end = f64::from(self.timeline.end);
                    if crate::ui::stepper(ui, &mut end, 1.0..=1_000_000.0, 1.0, 0, 54.0) {
                        self.timeline.end = end as f32;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("FPS");
                    let mut fps = f64::from(self.timeline.fps);
                    if crate::ui::stepper(ui, &mut fps, 1.0..=240.0, 1.0, 0, 44.0) {
                        self.timeline.fps = fps as f32;
                    }
                });
                self.timeline.clamp();
                self.graph.set_frame(self.timeline.frame);
                crate::ui::separator(ui);
                ui.horizontal(|ui| {
                    if ui.add(Button::new("Frame all")).clicked() {
                        self.reframe();
                    }
                    if ui.add(Button::new("Home view")).clicked() {
                        self.home_camera();
                    }
                });
            },
        );
        self.display_options = open;
    }

    /// Houdini's P pane: the selected operator's parameters in a window that
    /// floats above the workspace and can be dragged anywhere.
    fn floating_parameters(&mut self, ctx: &egui::Context) -> bool {
        if !self.parameters_window {
            return false;
        }
        let mut open = true;
        let mut mutated = false;
        egui::Window::new(
            RichText::new("Parameters")
                .font(theme::headline_small())
                .color(theme::text_primary()),
        )
        .id(egui::Id::unique("floating-parameters"))
        .open(&mut open)
        .collapsible(true)
        .resizable(true)
        .default_size([320.0, 420.0])
        // A floating pane belongs to the workspace, never on top of the menu
        // bar: clamp it to the area below the menu bar so File, Edit and
        // Render stay readable and clickable while it is open.
        .constrain_to(egui::Rect::from_min_max(
            egui::pos2(
                ctx.content_rect().left(),
                theme::tokens().components.bars.menu,
            ),
            ctx.content_rect().max,
        ))
        .frame(
            egui::Frame::new()
                .fill(theme::bg_overlay())
                .corner_radius(egui::CornerRadius::same(theme::SHAPE_XL))
                .inner_margin(egui::Margin::same(12)),
        )
        .show(ctx, |ui| mutated |= self.floating_parameters_body(ui));
        if !open {
            self.parameters_window = false;
        }
        mutated
    }

    fn floating_parameters_body(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(id) = self.selected else {
            ui.label(
                RichText::new("No operator selected")
                    .font(theme::body_small())
                    .color(theme::text_muted()),
            );
            return false;
        };
        let Some(node) = self.graph.node(id) else {
            self.selected = None;
            return false;
        };
        let kind = node.kind;
        let mut title = node.title.clone();
        let mut params = node.params.clone();
        let mut anim = node.anim.clone();
        let mut hda = node.hda.clone();
        let mut hda_values = node.hda_values.clone();
        let hda_child = if kind == NodeKind::Subnet {
            self.graph.subnet(id).cloned()
        } else {
            None
        };
        let mut displayed = self.graph.display == Some(id);
        let frame = self.timeline.frame;
        let path = format!("/obj/{}", title.to_lowercase().replace(' ', "_"));

        let mut changed = false;
        let mut hda_changed = false;
        let mut display_change = false;
        let mut reset = false;

        ui.spacing_mut().item_spacing.y = 8.0;
        changed |= ui
            .add(TextInput::new(&mut title).hint("Operator name"))
            .changed();
        ui.label(
            RichText::new(&path)
                .font(theme::mono(theme::FONT_MONO))
                .color(theme::text_muted().gamma_multiply(0.72)),
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            theme::overline(ui, "Parameters");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(Button::subtle("Reset")).clicked() {
                    reset = true;
                }
                if theme::chip(ui, "Display", displayed) {
                    displayed = !displayed;
                    display_change = true;
                }
            });
        });
        ui.style_mut().override_font_id = Some(theme::mono(theme::FONT_MONO));
        changed |= nodes::params_ui(ui, kind, &mut params, &mut anim, frame);
        if kind == NodeKind::Subnet {
            theme::divider(ui);
            hda_changed |= crate::panes::hda_editor(
                ui,
                &mut hda,
                &mut hda_values,
                hda_child.as_ref(),
                &mut anim,
                frame,
            );
        }

        if reset {
            params = nodes::defaults(kind);
            anim.clear();
            changed = true;
        }
        if changed {
            if let Some(node) = self.graph.node_mut(id) {
                node.title = title;
                node.params = params;
                node.anim = anim.clone();
            }
            self.graph.touch(id);
        }
        if hda_changed {
            if let Some(node) = self.graph.node_mut(id) {
                if let Some(interface) = &hda {
                    hda_values = interface.coerce(hda_values);
                }
                node.hda = hda;
                node.hda_values = hda_values;
                node.anim = anim;
            }
            self.graph.touch(id);
            changed = true;
        }
        if display_change {
            self.graph
                .set_display(if displayed { Some(id) } else { None });
            changed = true;
        }
        changed
    }

    fn advance(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        let delta = (now - self.last_time).clamp(0.0, 0.25) as f32;
        self.last_time = now;

        // Playback belongs to the focused window only. A window behind another
        // window must not advance frames on its own: the sweep caught the
        // timeline running from frame 1 to 48 with no Play press and the
        // workspace behind another application.
        if self.playing && ctx.input(|input| input.focused) {
            self.timeline.frame += delta * self.timeline.fps;
            if self.timeline.frame > self.timeline.end + 0.999 {
                if self.loop_playback {
                    self.timeline.frame = self.timeline.start;
                } else {
                    self.timeline.frame = self.timeline.end;
                    self.playing = false;
                }
            }
            ctx.request_repaint();
        }
        if let Some(shot) = &self.shot {
            self.timeline.frame = shot.frame;
        }
        self.timeline.clamp();
        if self.auto_update || self.shot.is_some() {
            self.graph.set_frame(self.timeline.frame);
        }
    }

    // ---- shell -------------------------------------------------------------

    fn top_bar(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let mut action = None;
        let open_panes: Vec<Pane> = self
            .active_dock()
            .iter_all_tabs()
            .map(|(_, tab)| tab.clone())
            .collect();
        let width = ui.available_width();
        let t = theme::tokens_for(ui);
        let tb = t.components.toolbar;
        ui.horizontal(|ui| {
            ui.set_min_width(width);
            ui.set_max_height(t.semantic.scale.control);
            ui.spacing_mut().item_spacing.x = tb.gap;

            let (mark, _) = ui.allocate_exact_size(Vec2::splat(tokens::space::S6), Sense::hover());
            crate::logo::paint(ui.painter(), mark, crate::logo::BLUE);
            ui.label(
                RichText::new("Stream")
                    .font(theme::semibold(12.0))
                    .color(theme::text_primary()),
            );
            let (brand_rule, _) = ui.allocate_exact_size(
                Vec2::new(
                    tokens::stroke::HAIRLINE,
                    tokens::space::S5 + tokens::space::S1,
                ),
                Sense::hover(),
            );
            ui.painter()
                .rect_filled(brand_rule, CornerRadius::same(0), theme::border_subtle());

            top_menu(ui, "File", |ui| {
                if theme::menu_item_shortcut(ui, "New Scene", "") {
                    action = Some(Action::NewScene);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Open Scene…", "Ctrl+O") {
                    action = Some(Action::Load);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Save Scene…", "Ctrl+S") {
                    action = Some(Action::Save);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Import Model…", "Ctrl+I") {
                    action = Some(Action::Import);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Save HDA Asset…", "") {
                    action = Some(Action::SaveAsset);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Load HDA Asset…", "") {
                    action = Some(Action::LoadAsset);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Export OBJ…", "") {
                    action = Some(Action::Export);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Export USD Stage…", "") {
                    action = Some(Action::ExportUsd);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Export BGEO…", "") {
                    action = Some(Action::ExportBgeo);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Export VDB…", "") {
                    action = Some(Action::ExportVdb);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Render Still…", "") {
                    action = Some(Action::Render);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Settings…", "") {
                    action = Some(Action::OpenPane(Pane::Settings));
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Quit", "") {
                    action = Some(Action::Quit);
                    ui.close();
                }
            });
            top_menu(ui, "Edit", |ui| {
                if theme::menu_item_shortcut(ui, "Undo", "Ctrl+Z") {
                    action = Some(Action::Undo);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Redo", "Ctrl+Shift+Z") {
                    action = Some(Action::Redo);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Copy Operator", "Ctrl+C") {
                    action = Some(Action::CopyNode);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Paste Operator", "Ctrl+V") {
                    action = Some(Action::PasteNode);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Duplicate Operator", "Ctrl+D") {
                    action = Some(Action::DuplicateNode);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Delete Operator", "Delete") {
                    action = Some(Action::DeleteNode);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Key All Channels", "Shift+K") {
                    action = Some(Action::KeyAllChannels);
                    ui.close();
                }
            });
            top_menu(ui, "Render", |ui| {
                if theme::menu_item_shortcut(ui, "Frame All Geometry", "A") {
                    action = Some(Action::FrameGeometry);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Frame Selected Operator", "F") {
                    action = Some(Action::FrameSelected);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Home View", "H") {
                    action = Some(Action::Home);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Perspective View", "1") {
                    action = Some(Action::ViewPerspective);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Top View", "2") {
                    action = Some(Action::ViewTop);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Front View", "3") {
                    action = Some(Action::ViewFront);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Right View", "4") {
                    action = Some(Action::ViewRight);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Quad View", "Space+B") {
                    action = Some(Action::ToggleQuad);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Floating Parameter Pane…", "P") {
                    action = Some(Action::ToggleParameters);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Toggle Wireframe", "W") {
                    action = Some(Action::ToggleWireframe);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Toggle Grid", "G") {
                    action = Some(Action::ToggleGrid);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Toggle Orthographic", "O") {
                    action = Some(Action::ToggleOrtho);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Export OBJ…", "") {
                    action = Some(Action::Export);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Export USD Stage…", "") {
                    action = Some(Action::ExportUsd);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Export VDB…", "") {
                    action = Some(Action::ExportVdb);
                    ui.close();
                }
            });
            top_menu(ui, "Display", |ui| {
                if theme::menu_item_shortcut(ui, "Display Options…", "D") {
                    action = Some(Action::DisplayOptions);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Toggle Wireframe", "W") {
                    action = Some(Action::ToggleWireframe);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Toggle Ground Grid", "G") {
                    action = Some(Action::ToggleGrid);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Toggle Orthographic", "O") {
                    action = Some(Action::ToggleOrtho);
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Toggle Loop Playback", "") {
                    action = Some(Action::ToggleLoop);
                    ui.close();
                }
                theme::divider(ui);
                if theme::menu_item_shortcut(ui, "Repeat Last Tool", "Q") {
                    action = Some(Action::RepeatTool);
                    ui.close();
                }
                theme::divider(ui);
                let theme_label = if theme::dark() {
                    "Switch to light theme"
                } else {
                    "Switch to dark theme"
                };
                if theme::menu_item_shortcut(ui, theme_label, "Ctrl Shift T") {
                    action = Some(Action::ToggleTheme);
                    ui.close();
                }
            });
            top_menu(ui, "Assets", |ui| {
                if theme::menu_item_shortcut(ui, "Add File SOP", "") {
                    action = Some(Action::AddNode(NodeKind::File));
                    ui.close();
                }
                if theme::menu_item_shortcut(ui, "Reload File SOPs", "") {
                    action = Some(Action::ReloadAssets);
                    ui.close();
                }
            });
            top_menu(ui, "Windows", |ui| {
                pane_menu_entries(ui, &open_panes, &mut action);
                theme::divider(ui);
                if theme::menu_item(ui, "Reset Layout") {
                    action = Some(Action::ResetLayout);
                    ui.close();
                }
            });
            top_menu(ui, "Help", |ui| {
                help_contents(ui);
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let help = icons::icon_button(ui, Icon::Help, false, "Help");
                let mut help_popup = egui::Popup::menu(&help);
                if self.about_shot {
                    help_popup = help_popup.open(true);
                }
                help_popup.show(|ui| {
                    ui.set_width(340.0);
                    help_contents(ui);
                });
                let layout = icons::icon_button(ui, Icon::Layout, false, "Workspace layout");
                egui::Popup::menu(&layout).show(|ui| {
                    ui.set_width(190.0);
                    ui.label(
                        RichText::new("Panes")
                            .font(theme::label_small())
                            .color(theme::text_muted()),
                    );
                    ui.add_space(tokens::space::S1);
                    pane_menu_entries(ui, &open_panes, &mut action);
                    theme::divider(ui);
                    if theme::menu_item(ui, "Reset Layout") {
                        action = Some(Action::ResetLayout);
                        ui.close();
                    }
                });
                let mut workspace = match self.workspace_tab {
                    WorkspaceTab::Build => 0usize,
                    WorkspaceTab::Main => 1usize,
                };
                let segments = ["Build", "Main"];
                let switch_height = (t.components.bars.menu - 2.0).max(16.0);
                if crate::theme::compact_segmented(ui, &mut workspace, &segments, switch_height) {
                    self.workspace_tab = if workspace == 0 {
                        WorkspaceTab::Build
                    } else {
                        WorkspaceTab::Main
                    };
                }
            });
        });
        action
    }

    fn shelf_tabs(&mut self, ui: &mut egui::Ui) {
        let available = ui.available_width();
        let primary = shelf::PRIMARY_TABS.len();
        // Fit whole tabs only. When a tab does not fit, a chevron at the right
        // edge lists every shelf and context, so no label is cut by the edge.
        let mut widths: Vec<f32> = shelf::PRIMARY_TABS
            .iter()
            .map(|tab| {
                let active = self.context_tab.is_none() && self.shelf_tab == *tab;
                shelf_tab_width(ui, tab.label(), active, false)
            })
            .collect();
        for (index, label) in shelf::CONTEXTS.iter().enumerate() {
            widths.push(shelf_tab_width(
                ui,
                label,
                self.context_tab == Some(index),
                true,
            ));
        }
        let t = theme::tokens_for(ui);
        let tb = t.components.toolbar;
        let control = t.semantic.scale.control;
        let divider = tab_divider_width(tb);
        let total: f32 = widths.iter().sum::<f32>() + divider + control;
        let overflow = total > available;
        let mut show = widths.len();
        if overflow {
            // The divider is counted when the row crosses into the contexts.
            let budget = (available - control - tb.gap).max(0.0);
            let mut used = 0.0;
            show = 0;
            for (index, width) in widths.iter().enumerate() {
                let extra = if index == primary { divider } else { 0.0 };
                if used + extra + *width > budget {
                    break;
                }
                used += extra + *width;
                show = index + 1;
            }
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = tokens::space::S0;
            for (index, tab) in shelf::PRIMARY_TABS.iter().enumerate() {
                if index >= show {
                    break;
                }
                let active = self.context_tab.is_none() && self.shelf_tab == *tab;
                let response = shelf_tab_button(ui, tab.label(), active, false);
                if response.clicked() {
                    self.shelf_tab = *tab;
                    self.context_tab = None;
                    self.hint = "Shift+RMB to toggle full range".to_string();
                }
            }
            if !overflow {
                let plus = icons::icon_button(ui, Icon::Plus, false, "Shelf tabs");
                egui::Popup::menu(&plus).show(|ui| {
                    ui.set_width(170.0);
                    for tab in shelf::PRIMARY_TABS {
                        if theme::menu_item(ui, tab.label()) {
                            self.shelf_tab = tab;
                            self.context_tab = None;
                            self.hint = "Shift+RMB to toggle full range".to_string();
                            ui.close();
                        }
                    }
                });
            }
            if show > primary {
                tab_divider(ui);
                for (index, label) in shelf::CONTEXTS.iter().enumerate() {
                    if primary + index >= show {
                        break;
                    }
                    let active = self.context_tab == Some(index);
                    let response = shelf_tab_button(ui, label, active, true);
                    if response.clicked() {
                        self.context_tab = Some(index);
                        self.hint = shelf::context_hint(index).to_string();
                    }
                }
            }
            if !overflow {
                let plus = icons::icon_button(ui, Icon::Plus, false, "Network contexts");
                egui::Popup::menu(&plus).show(|ui| {
                    ui.set_width(160.0);
                    ui.label(
                        RichText::new("CONTEXTS")
                            .font(theme::label_small())
                            .extra_letter_spacing(0.6)
                            .color(theme::text_muted()),
                    );
                    for (index, label) in shelf::CONTEXTS.iter().enumerate() {
                        if theme::menu_item(ui, label) {
                            self.context_tab = Some(index);
                            self.hint = shelf::context_hint(index).to_string();
                            ui.close();
                        }
                    }
                });
            } else {
                let more =
                    icons::icon_button(ui, Icon::ChevronRight, false, "More shelves and contexts");
                egui::Popup::menu(&more).show(|ui| {
                    ui.set_width(180.0);
                    ui.label(
                        RichText::new("SHELVES")
                            .font(theme::label_small())
                            .extra_letter_spacing(0.6)
                            .color(theme::text_muted()),
                    );
                    for tab in shelf::PRIMARY_TABS {
                        if theme::menu_item(ui, tab.label()) {
                            self.shelf_tab = tab;
                            self.context_tab = None;
                            self.hint = "Shift+RMB to toggle full range".to_string();
                            ui.close();
                        }
                    }
                    theme::divider(ui);
                    ui.label(
                        RichText::new("CONTEXTS")
                            .font(theme::label_small())
                            .extra_letter_spacing(0.6)
                            .color(theme::text_muted()),
                    );
                    for (index, label) in shelf::CONTEXTS.iter().enumerate() {
                        if theme::menu_item(ui, label) {
                            self.context_tab = Some(index);
                            self.hint = shelf::context_hint(index).to_string();
                            ui.close();
                        }
                    }
                });
            }
        });
    }

    fn shelf_tools(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> bool {
        let context = self.context_tab;
        let tools: &[ShelfTool] = match context {
            Some(index) => shelf::tools(shelf::context_shelf(index)),
            None => shelf::tools(self.shelf_tab),
        };
        let available = ui.available_width();
        let max_label_width = if available > 1480.0 { 80.0 } else { 64.0 };
        let row = shelf_tool_row(ui, tools, context, available, max_label_width);
        if let Some(tool) = row.clicked {
            return self.use_shelf_tool(ctx, tool);
        }
        false
    }

    fn use_shelf_tool(&mut self, ctx: &egui::Context, tool: ShelfTool) -> bool {
        self.last_tool = Some(tool);
        let (added, message) = shelf_tool_outcome(
            subnet_graph_mut(&mut self.graph, &self.subnet_path),
            &mut self.selected,
            tool,
        );
        self.notify(ctx, message);
        added
    }

    fn timeline_bar(&mut self, ctx: &egui::Context, ui: &mut egui::Ui) -> bool {
        let rect = ui.max_rect();
        ui.painter()
            .rect_filled(rect, CornerRadius::same(0), theme::bg_surface());
        ui.painter().hline(
            rect.x_range(),
            rect.top(),
            Stroke::new(1.0, theme::border_subtle()),
        );

        let t = theme::tokens_for(ui);
        let tb = t.components.toolbar;
        let key_frames = self.key_frames();
        let inner = rect.shrink2(Vec2::new(tb.pad, 0.0));
        let top = egui::Rect::from_min_max(
            inner.min,
            egui::pos2(inner.right(), inner.top() + t.components.bars.timeline_top),
        );
        let ruler_area = egui::Rect::from_min_max(
            egui::pos2(inner.left(), top.bottom()),
            egui::pos2(inner.right(), inner.bottom() - 5.0),
        );

        let mut timeline = self.timeline;
        let mut playing = self.playing;
        let mut frame_changed = false;
        let mut toggle_range = false;
        let mut key_all = false;
        let (keys, channels, total) = self.channel_summary();

        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(top)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = tb.gap;
                if theme::transport(ui, theme::TransportIcon::ToStart, false).clicked() {
                    timeline.frame = timeline.start;
                    frame_changed = true;
                }
                if theme::transport(ui, theme::TransportIcon::StepBack, false).clicked() {
                    timeline.step(-1.0);
                    frame_changed = true;
                }
                if theme::transport(
                    ui,
                    if playing {
                        theme::TransportIcon::Pause
                    } else {
                        theme::TransportIcon::Play
                    },
                    true,
                )
                .clicked()
                {
                    playing = !playing;
                }
                if theme::transport(ui, theme::TransportIcon::StepForward, false).clicked() {
                    timeline.step(1.0);
                    frame_changed = true;
                }
                if theme::transport(ui, theme::TransportIcon::ToEnd, false).clicked() {
                    timeline.frame = timeline.end;
                    frame_changed = true;
                }
                timeline_label(ui, "Frame");
                if frame_field(ui, &mut timeline.frame, 54.0) {
                    frame_changed = true;
                }
                if icons::icon_button(ui, Icon::Loop, self.loop_playback, "Loop playback").clicked()
                {
                    self.loop_playback = !self.loop_playback;
                }
                pill_menu(ui, "Playback", 74.0, |ui| {
                    if theme::menu_item(ui, "Play once") {
                        self.loop_playback = false;
                        ui.close();
                    }
                    if theme::menu_item(ui, "Loop") {
                        self.loop_playback = true;
                        ui.close();
                    }
                });
                vertical_rule(ui, (tokens::space::S6 * t.font_scale).round());
                timeline_label(ui, "In");
                if frame_field(ui, &mut timeline.start, 46.0) {
                    timeline.clamp();
                    frame_changed = true;
                }
                timeline_label(ui, "Out");
                if frame_field(ui, &mut timeline.end, 46.0) {
                    timeline.clamp();
                    frame_changed = true;
                }
                timeline_label(ui, "FPS");
                let mut fps = timeline.fps;
                if number_field(ui, &mut fps, 1.0, 1.0, 240.0, 40.0, 0) {
                    timeline.fps = fps.clamp(1.0, 240.0);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if status_button(ui, "Key All Channels", Icon::Key, 112.0) {
                        key_all = true;
                    }
                    ui.label(
                        RichText::new(format!(
                            "{keys} key{} · {channels}/{total} channels",
                            if keys == 1 { "" } else { "s" }
                        ))
                        .font(theme::micro())
                        .color(theme::text_muted()),
                    );
                });
            },
        );

        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(ruler_area)
                .layout(Layout::top_down(Align::Min)),
            |ui| {
                let result = timeline_ruler(ui, ruler_area, &mut timeline, &key_frames);
                frame_changed |= result.scrubbed;
                toggle_range = result.toggle_range;
            },
        );

        if toggle_range {
            if let Some((start, end)) = self.range_memory.take() {
                timeline.start = start;
                timeline.end = end;
                self.notify(ctx, "Restored the playback range");
            } else {
                self.range_memory = Some((timeline.start, timeline.end));
                timeline.start = 1.0;
                timeline.end = 240.0;
                self.notify(ctx, "Full playback range");
            }
            frame_changed = true;
        }

        if frame_changed {
            timeline.clamp();
            if self.auto_update {
                self.graph.set_frame(timeline.frame);
            }
        }
        self.timeline = timeline;
        self.playing = playing;
        key_all
    }

    fn key_frames(&self) -> Vec<(f32, bool)> {
        let mut frames: Vec<(f32, bool)> = Vec::new();
        for id in self.graph.nodes() {
            let Some(node) = self.graph.node(id) else {
                continue;
            };
            let selected = self.selected == Some(id);
            for curve in node.anim.values() {
                for key in &curve.keys {
                    frames.push((key.frame, selected));
                }
            }
        }
        frames.sort_by(|a, b| a.0.total_cmp(&b.0));
        frames.dedup_by(|a, b| (a.0 - b.0).abs() < 0.1 && a.1 == b.1);
        if frames.len() > 160 {
            frames.truncate(160);
        }
        frames
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let tb = theme::tokens_for(ui).components.toolbar;
        ui.painter().hline(
            rect.x_range(),
            rect.top(),
            Stroke::new(tokens::stroke::HAIRLINE, theme::border_subtle()),
        );
        ui.add_space(tokens::stroke::HAIRLINE);
        ui.horizontal(|ui| {
            ui.set_min_width(rect.width());
            ui.spacing_mut().item_spacing.x = tb.gap;
            if let Some(warning) = self.startup_warnings.last().cloned() {
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("Warning: {}", warning.summary))
                            .font(theme::body_small())
                            .color(theme::warning()),
                    )
                    .truncate(),
                )
                .on_hover_text(warning.traceback);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(&self.hint)
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                )
                .truncate(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // Loop progress: shown while a For-Each or block loop is still
                // running in batches, and after the user cancels it.
                if let Some(progress) = crate::loops::progress() {
                    if progress.cancelled && !progress.pending {
                        ui.label(
                            RichText::new(format!("{} cancelled", progress.title))
                                .font(theme::body_small())
                                .color(theme::down()),
                        )
                        .on_hover_text("The loop stopped before its last iteration");
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "{} · {}/{}",
                                progress.title, progress.done, progress.total
                            ))
                            .font(theme::body_small())
                            .color(theme::accent()),
                        )
                        .on_hover_text("Loop iterations finished on this cook");
                        if self.graph.loop_pending() {
                            if ui
                                .add(Button::subtle("Cancel"))
                                .on_hover_text("Stop the loop after the current batch")
                                .clicked()
                            {
                                crate::loops::cancel();
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                }
                let rebuilds = self.graph.rebuilds_this_frame();
                ui.label(
                    RichText::new(format!(
                        "{rebuilds} rebuild{}",
                        if rebuilds == 1 { "" } else { "s" }
                    ))
                    .font(theme::body_small())
                    .color(theme::text_muted()),
                )
                .on_hover_text(
                    "Operators that ran on the last cook. Zero means every node reused its cached geometry because no input or parameter changed.",
                );
                ui.label(
                    RichText::new(crate::python::short_status())
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                )
                .on_hover_text(crate::python::status_text());
                if let Some((count, noun)) = self.viewport.selection_summary() {
                    ui.label(
                        RichText::new(format!(
                            "{} {}{}",
                            count,
                            noun,
                            if count == 1 { "" } else { "s" }
                        ))
                        .font(theme::body_small())
                        .color(theme::accent()),
                    );
                }
                compact_toggle(ui, &mut self.auto_update, "Auto Update", 92.0);
                crate::panes::disabled_icon(
                    ui,
                    Icon::Speaker,
                    "Audio is not available in this build",
                );
                let loop_response =
                    icons::icon_button(ui, Icon::Loop, self.loop_playback, "Loop playback");
                if loop_response.clicked() {
                    self.loop_playback = !self.loop_playback;
                }
            });
        });
    }

    /// Searchable operator and parameter documentation. Opened from the Help
    /// menu and the Help popover. The open flag, query and focused operator
    /// live in egui memory, so the window needs no application fields.
    fn help_window(&mut self, ctx: &egui::Context) {
        let open_id = egui::Id::new("help-window-open");
        let mut open = ctx
            .data(|data| data.get_temp::<bool>(open_id))
            .unwrap_or(false);
        if !open {
            return;
        }
        let query_id = egui::Id::new("help-window-query");
        let focus_id = egui::Id::new("help-window-focus");
        let mut query = ctx
            .data(|data| data.get_temp::<String>(query_id))
            .unwrap_or_default();
        let mut focus = ctx
            .data(|data| data.get_temp::<String>(focus_id))
            .unwrap_or_default();
        egui::Window::new("Help")
            .open(&mut open)
            .default_width(470.0)
            .default_height(540.0)
            .resizable(true)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Search")
                            .font(theme::body_small())
                            .color(theme::text_muted()),
                    );
                    if crate::ui::text_input_sized(
                        ui,
                        &mut query,
                        "Operator or parameter, e.g. ramp, group, cache",
                        280.0,
                        false,
                    )
                    .changed()
                    {
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(query_id, query.clone()));
                    }
                    if ui.add(Button::subtle("Clear")).clicked() {
                        query.clear();
                        focus.clear();
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(query_id, query.clone());
                            data.insert_temp(focus_id, focus.clone());
                        });
                    }
                });
                theme::divider(ui);
                egui::ScrollArea::vertical()
                    .max_height(430.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if !focus.is_empty() {
                            let kind = NodeKind::all()
                                .iter()
                                .copied()
                                .find(|kind| nodes::def(*kind).label == focus);
                            if let Some(kind) = kind {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(nodes::def(kind).label)
                                            .font(theme::title_small())
                                            .color(theme::text_primary()),
                                    );
                                    ui.label(
                                        RichText::new(format!(
                                            "v{}",
                                            crate::help::operator_version(kind)
                                        ))
                                        .font(theme::micro())
                                        .color(theme::text_muted()),
                                    );
                                    if ui.add(Button::subtle("Back to results")).clicked() {
                                        focus.clear();
                                        ui.ctx().data_mut(|data| {
                                            data.insert_temp(focus_id, focus.clone());
                                        });
                                    }
                                });
                                if let Some(text) = crate::help::operator_help(kind) {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(text)
                                                .font(theme::body_small())
                                                .color(theme::text_muted()),
                                        )
                                        .wrap(),
                                    );
                                }
                                let exists =
                                    self.graph.nodes().into_iter().any(|id| {
                                        self.graph.node(id).is_some_and(|n| n.kind == kind)
                                    });
                                if exists && ui.add(Button::subtle("Select in network")).clicked() {
                                    if let Some(id) = self.graph.nodes().into_iter().find(|id| {
                                        self.graph.node(*id).is_some_and(|n| n.kind == kind)
                                    }) {
                                        self.selected = Some(id);
                                        self.hint = format!("Selected {}", nodes::def(kind).label);
                                    }
                                }
                                theme::divider(ui);
                                theme::overline(ui, "Parameters");
                                let def = nodes::def(kind);
                                for index in 0..def.params.len() {
                                    let Some(text) = crate::help::param_help(kind, index) else {
                                        continue;
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!(
                                                "{} — {text}",
                                                def.params[index].label
                                            ))
                                            .font(theme::body_small())
                                            .color(theme::text_muted()),
                                        )
                                        .wrap(),
                                    );
                                }
                            } else {
                                focus.clear();
                            }
                            return;
                        }
                        let hits = crate::help::search(&query, 60);
                        if hits.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "No operator or parameter matches `{query}`."
                                ))
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                            );
                            return;
                        }
                        ui.label(
                            RichText::new(format!(
                                "{} result{}",
                                hits.len(),
                                if hits.len() == 1 { "" } else { "s" }
                            ))
                            .font(theme::micro())
                            .color(theme::text_muted()),
                        );
                        let mut pick: Option<String> = None;
                        for hit in &hits {
                            let title = match &hit.param {
                                Some(param) => format!("{} · {param}", hit.operator),
                                None => hit.operator.clone(),
                            };
                            if ui.add(Button::subtle(title.as_str())).clicked() {
                                pick = Some(hit.operator.clone());
                            }
                            let snippet: String = hit.text.chars().take(96).collect();
                            ui.label(
                                RichText::new(if hit.text.chars().count() > 96 {
                                    format!("{snippet}…")
                                } else {
                                    snippet
                                })
                                .font(theme::micro())
                                .color(theme::text_muted()),
                            );
                        }
                        if let Some(operator) = pick {
                            focus = operator;
                            ui.ctx()
                                .data_mut(|data| data.insert_temp(focus_id, focus.clone()));
                        }
                    });
            });
        ctx.data_mut(|data| data.insert_temp(open_id, open));
    }

    fn prompt_window(&mut self, ctx: &egui::Context) {
        if !self.prompt.open {
            return;
        }
        let mut open = self.prompt.open;
        let mut confirm = false;
        let mut cancel = false;
        let mut choice = crate::ui::DialogChoice::None;
        let title = self.prompt.mode.title();
        crate::ui::dialog(ctx, "prompt", &title, &mut open, 440.0, |ui| {
            ui.set_min_width(400.0);
            ui.label(
                RichText::new(if self.prompt.mode == PromptMode::Import {
                    "Model path, or drag a file into the window"
                } else if cfg!(target_arch = "wasm32") {
                    "File name for the browser download"
                } else {
                    "Path relative to the working directory"
                })
                .font(theme::body_medium())
                .color(theme::text_muted()),
            );
            ui.add_space(8.0);
            crate::ui::text_input(ui, &mut self.prompt.path, self.prompt.mode.hint());
            if self.prompt.mode == PromptMode::Render {
                ui.add_space(10.0);
                theme::overline(ui, "Render Settings");
                ui.horizontal(|ui| {
                    ui.label("Width");
                    let mut width = f64::from(self.prompt.render_width);
                    if crate::ui::stepper(ui, &mut width, 64.0..=4096.0, 8.0, 0, 54.0) {
                        self.prompt.render_width = width.round() as u32;
                    }
                    ui.label("Height");
                    let mut height = f64::from(self.prompt.render_height);
                    if crate::ui::stepper(ui, &mut height, 64.0..=4096.0, 8.0, 0, 54.0) {
                        self.prompt.render_height = height.round() as u32;
                    }
                    ui.label("Samples");
                    let mut samples = f64::from(self.prompt.render_samples);
                    if crate::ui::stepper(ui, &mut samples, 1.0..=64.0, 1.0, 0, 42.0) {
                        self.prompt.render_samples = samples.round() as u32;
                    }
                });
                ui.horizontal(|ui| {
                    crate::ui::check(ui, &mut self.prompt.render_denoise, "Denoise");
                    crate::ui::check(ui, &mut self.prompt.render_aovs, "Write AOVs");
                });
                ui.horizontal(|ui| {
                    crate::ui::switch(ui, &mut self.prompt.render_path_trace, "Path trace");
                    ui.add_enabled_ui(self.prompt.render_path_trace, |ui| {
                        ui.label("Bounces");
                        let mut bounces = f64::from(self.prompt.render_bounces);
                        if crate::ui::stepper(ui, &mut bounces, 1.0..=16.0, 1.0, 0, 40.0) {
                            self.prompt.render_bounces = bounces.round() as u32;
                        }
                    });
                    if self.prompt.render_path_trace {
                        ui.label(
                            RichText::new("more samples give a cleaner still")
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Texture");
                    crate::ui::text_input_sized(
                        ui,
                        &mut self.prompt.texture,
                        "none · or a PNG/PPM path",
                        240.0,
                        false,
                    );
                    ui.menu_button("Choose…", |ui| {
                        if ui.button("None").clicked() {
                            self.prompt.texture.clear();
                            ui.close();
                        }
                        let folder = std::path::Path::new(&self.prompt.path)
                            .parent()
                            .filter(|parent| !parent.as_os_str().is_empty())
                            .unwrap_or_else(|| std::path::Path::new("."));
                        let mut files = image_files(folder);
                        files.extend(image_files(std::path::Path::new("assets")));
                        files.sort();
                        files.dedup();
                        if files.is_empty() {
                            ui.label(
                                RichText::new("No PNG or PPM files in this folder")
                                    .font(theme::body_small())
                                    .color(theme::text_muted()),
                            );
                        }
                        for file in files {
                            if ui.button(&file).clicked() {
                                self.prompt.texture = file;
                                ui.close();
                            }
                        }
                    });
                });
            }
            if self.prompt.mode == PromptMode::Import {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Supported: {} · the import lands as a File SOP",
                        crate::import::FORMAT_HINT
                    ))
                    .font(theme::body_small())
                    .color(theme::text_muted()),
                );
            }
            if let Some(error) = &self.prompt.error {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(error)
                        .font(theme::body_small())
                        .color(theme::down()),
                );
            }
            ui.add_space(8.0);
            choice =
                crate::ui::dialog_buttons(ui, self.prompt.mode.confirm_label(), false, "Cancel");
        });
        if choice == crate::ui::DialogChoice::Confirm {
            confirm = true;
        }
        if choice == crate::ui::DialogChoice::Cancel {
            cancel = true;
        }

        if cancel {
            self.prompt.open = false;
        }
        if confirm {
            self.finish_prompt(ctx);
        }
        if !open {
            self.prompt.open = false;
        }
    }

    /// Validate an environment map reference and store it on the selected
    /// Light or Light Object. A bad map leaves the existing fallback intact.
    fn apply_env_map_to_selected(&mut self, reference: &str) -> Result<String, String> {
        let id = self
            .selected
            .filter(|id| {
                self.graph
                    .node(*id)
                    .is_some_and(|node| matches!(node.kind, NodeKind::Light | NodeKind::ObjLight))
            })
            .ok_or_else(|| "Select a Light or Light Object first".to_string())?;
        let kind = self.graph.node(id).ok_or("light vanished")?.kind;
        let test_light = nodes::LightData {
            kind: 5,
            env_map: reference.to_string(),
            ..nodes::LightData::default()
        };
        let env = crate::envmap::resolve(&test_light)?;
        let index = if kind == NodeKind::Light {
            nodes::LIGHT_P_ENV_MAP
        } else {
            nodes::OBJ_LIGHT_P_ENV_MAP
        };
        let node = self.graph.node_mut(id).ok_or("light vanished")?;
        if let Some(slot) = node.params.0.get_mut(index) {
            *slot = nodes::Value::Text(reference.to_string());
        } else {
            return Err("the light has no environment map parameter".to_string());
        }
        self.graph.touch(id);
        self.undo_baseline = None;
        Ok(format!(
            "Loaded {}×{} environment map",
            env.map.width, env.map.height
        ))
    }

    fn apply_scene_text(
        &mut self,
        ctx: &egui::Context,
        source: &str,
        text: &str,
    ) -> Result<(), String> {
        let (graph, playback) = Graph::from_scene_json(text)?;
        self.graph = graph;
        self.scene_path = source.to_string();
        self.timeline = playback;
        self.playing = false;
        self.selected = if self.graph.has_selection_state() {
            self.graph.selected()
        } else {
            None
        };
        if let Some(layout) = self.graph.layout().cloned() {
            self.apply_layout(&layout);
        }
        self.subnet_path.clear();
        self.subnet_labels.clear();
        self.graph.active_camera = None;
        self.undo.clear();
        self.redo.clear();
        self.vop_history.clear();
        self.graph.set_frame(self.timeline.frame);
        self.hint = "Open network · select an operator to edit".to_string();
        self.reframe();
        self.prompt.open = false;
        self.notify(ctx, format!("Opened scene from {source}"));
        Ok(())
    }

    fn apply_asset_text(
        &mut self,
        ctx: &egui::Context,
        source: &str,
        text: &str,
    ) -> Result<(), String> {
        let title = std::path::Path::new(source)
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(|stem| stem.replace(['_', '-'], " "))
            .filter(|stem| !stem.trim().is_empty())
            .unwrap_or_else(|| "Subnet Asset".to_string());
        let pos = self
            .selected
            .and_then(|id| self.active_graph().node(id))
            .map(|node| [node.pos[0] + 40.0, node.pos[1] + 40.0])
            .unwrap_or([40.0, 40.0]);
        let before = self.graph.clone();
        let previous = self.selected;
        let id = self
            .active_graph_mut()
            .import_subnet_asset(text, &title, pos)?;
        self.active_graph_mut().set_display(Some(id));
        self.selected = Some(id);
        self.record(before, previous, self.timeline);
        self.prompt.open = false;
        self.notify(ctx, format!("Loaded subnet asset {title}"));
        Ok(())
    }

    fn finish_prompt(&mut self, ctx: &egui::Context) {
        let path = self.prompt.path.trim().to_string();
        if path.is_empty() {
            self.prompt.error = Some("A file path is required".to_string());
            return;
        }

        match self.prompt.mode {
            PromptMode::Save => {
                self.graph.select(self.selected);
                self.graph.set_layout(Some(self.layout_snapshot()));
                match self.graph.to_scene_json(&self.timeline) {
                    Ok(text) => {
                        #[cfg(target_arch = "wasm32")]
                        {
                            let name = std::path::Path::new(&path)
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or("scene.json")
                                .to_string();
                            crate::web::download(&name, "application/json", text.as_bytes());
                            self.prompt.open = false;
                            self.scene_path = name.clone();
                            self.notify(ctx, format!("Saved scene as download {name}"));
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        match std::fs::write(&path, text) {
                            Ok(()) => {
                                self.prompt.open = false;
                                self.scene_path = path.clone();
                                self.notify(ctx, format!("Saved scene to {path}"));
                            }
                            Err(error) => self.prompt.error = Some(error.to_string()),
                        }
                    }
                    Err(error) => self.prompt.error = Some(error),
                }
            }
            PromptMode::Load => match std::fs::read_to_string(&path) {
                Ok(text) => {
                    if let Err(error) = self.apply_scene_text(ctx, &path, &text) {
                        self.prompt.error = Some(error);
                    }
                }
                Err(error) => self.prompt.error = Some(error.to_string()),
            },
            PromptMode::Import => {
                let before = self.graph.clone();
                let previous_selected = self.selected;
                match self.import_model(ctx, &path) {
                    Ok(_) => {
                        self.record(before, previous_selected, self.timeline);
                        self.prompt.open = false;
                    }
                    Err(error) => self.prompt.error = Some(error),
                }
            }
            PromptMode::Export | PromptMode::ExportUsd => {
                let Some(geometry) = self.graph.evaluate() else {
                    self.prompt.error =
                        Some("The display operator produced no geometry".to_string());
                    return;
                };
                let name = self
                    .graph
                    .display
                    .and_then(|id| self.graph.node(id))
                    .map(|node| node.title.clone())
                    .unwrap_or_else(|| "geometry".to_string());
                let usd = self.prompt.mode == PromptMode::ExportUsd
                    || std::path::Path::new(&path)
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("usda"));
                let text = if usd {
                    let aspect = self.prompt.render_width.max(1) as f32
                        / self.prompt.render_height.max(1) as f32;
                    let stage_camera = if let Some(pose) = self.viewport.camera_override {
                        crate::stage::StageCamera {
                            eye: pose.eye,
                            target: pose.target,
                            up: pose.up,
                            fov_y: 2.0 * ((pose.fov_x * 0.5).tan() / aspect).atan(),
                            aspect,
                        }
                    } else {
                        let camera = &self.viewport.camera;
                        let (sin_yaw, cos_yaw) = camera.yaw.sin_cos();
                        let (sin_pitch, cos_pitch) = camera.pitch.sin_cos();
                        crate::stage::StageCamera {
                            eye: camera.target
                                + glam::Vec3::new(
                                    cos_pitch * sin_yaw,
                                    sin_pitch,
                                    cos_pitch * cos_yaw,
                                ) * camera.distance,
                            target: camera.target,
                            up: glam::Vec3::Y,
                            fov_y: camera.fov_y,
                            aspect,
                        }
                    };
                    crate::stage::export(
                        &geometry,
                        &name,
                        Some(&stage_camera),
                        &self.viewport.lights,
                    )
                } else {
                    nodes::to_obj(&geometry, &name)
                };

                #[cfg(target_arch = "wasm32")]
                {
                    let name = std::path::Path::new(&path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("export.txt")
                        .to_string();
                    let mime = if usd { "text/plain" } else { "text/plain" };
                    crate::web::download(&name, mime, text.as_bytes());
                    self.prompt.open = false;
                    self.notify(
                        ctx,
                        format!(
                            "Exported {} points as download {name}",
                            geometry.point_count()
                        ),
                    );
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    if let Some(parent) = std::path::Path::new(&path).parent() {
                        if !parent.as_os_str().is_empty() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                    }
                    match std::fs::write(&path, text) {
                        Ok(()) => {
                            self.prompt.open = false;
                            self.notify(
                                ctx,
                                format!("Exported {} points to {path}", geometry.point_count()),
                            );
                        }
                        Err(error) => self.prompt.error = Some(error.to_string()),
                    }
                }
            }
            PromptMode::ExportBgeo => {
                let Some(geometry) = self.graph.evaluate() else {
                    self.prompt.error =
                        Some("The display operator produced no geometry".to_string());
                    return;
                };
                let compress = path.to_ascii_lowercase().ends_with(".bgeo.sc");
                let bytes = match crate::bgeo::encode(&geometry, compress) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        self.prompt.error = Some(error);
                        return;
                    }
                };
                #[cfg(target_arch = "wasm32")]
                {
                    let name = std::path::Path::new(&path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("export.bgeo")
                        .to_string();
                    crate::web::download(&name, "application/octet-stream", &bytes);
                    self.prompt.open = false;
                    self.notify(
                        ctx,
                        format!(
                            "Exported {} points as download {name} · {} bytes BGEO",
                            geometry.point_count(),
                            bytes.len()
                        ),
                    );
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    if let Some(parent) = std::path::Path::new(&path).parent()
                        && !parent.as_os_str().is_empty()
                    {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::write(&path, &bytes) {
                        Ok(()) => {
                            self.prompt.open = false;
                            self.notify(
                                ctx,
                                format!(
                                    "Exported {} points to {path} · {} bytes BGEO",
                                    geometry.point_count(),
                                    bytes.len()
                                ),
                            );
                        }
                        Err(error) => self.prompt.error = Some(error.to_string()),
                    }
                }
            }
            PromptMode::ExportVdb => {
                let Some(geometry) = self.graph.evaluate() else {
                    self.prompt.error =
                        Some("The display operator produced no geometry".to_string());
                    return;
                };
                let bytes = match crate::vdb_io::write_geometry(&geometry) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        self.prompt.error = Some(error);
                        return;
                    }
                };
                let grids = geometry.vdbs.len();
                #[cfg(target_arch = "wasm32")]
                {
                    let name = std::path::Path::new(&path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("export.vdb")
                        .to_string();
                    crate::web::download(&name, "application/octet-stream", &bytes);
                    self.prompt.open = false;
                    self.notify(
                        ctx,
                        format!(
                            "Exported {grids} VDB grids as download {name} · {} bytes VDB",
                            bytes.len()
                        ),
                    );
                }
                #[cfg(not(target_arch = "wasm32"))]
                {
                    if let Some(parent) = std::path::Path::new(&path).parent()
                        && !parent.as_os_str().is_empty()
                    {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::write(&path, &bytes) {
                        Ok(()) => {
                            self.prompt.open = false;
                            self.notify(
                                ctx,
                                format!(
                                    "Exported {grids} VDB grids to {path} · {} bytes VDB",
                                    bytes.len()
                                ),
                            );
                        }
                        Err(error) => self.prompt.error = Some(error.to_string()),
                    }
                }
            }
            PromptMode::SaveAsset => {
                let Some(id) = self.selected else {
                    self.prompt.error = Some("Select a Subnet to save as an asset".to_string());
                    return;
                };
                let exported = self.active_graph().export_subnet_asset(id);
                match exported {
                    Ok(text) => {
                        #[cfg(target_arch = "wasm32")]
                        {
                            let name = std::path::Path::new(&path)
                                .file_name()
                                .and_then(|name| name.to_str())
                                .filter(|name| !name.is_empty())
                                .unwrap_or("asset.streamhda")
                                .to_string();
                            crate::web::download(
                                &name,
                                "application/octet-stream",
                                text.as_bytes(),
                            );
                            self.prompt.open = false;
                            self.notify(ctx, format!("Saved subnet asset as download {name}"));
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            if let Some(parent) = std::path::Path::new(&path).parent()
                                && !parent.as_os_str().is_empty()
                            {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            match std::fs::write(&path, text) {
                                Ok(()) => {
                                    self.prompt.open = false;
                                    self.notify(ctx, format!("Saved subnet asset to {path}"));
                                }
                                Err(error) => self.prompt.error = Some(error.to_string()),
                            }
                        }
                    }
                    Err(error) => self.prompt.error = Some(error),
                }
            }
            PromptMode::LoadAsset => {
                let text = match std::fs::read_to_string(&path) {
                    Ok(text) => text,
                    Err(error) => {
                        self.prompt.error = Some(error.to_string());
                        return;
                    }
                };
                if let Err(error) = self.apply_asset_text(ctx, &path, &text) {
                    self.prompt.error = Some(error);
                }
            }
            PromptMode::EnvMap => match self.apply_env_map_to_selected(&path) {
                Ok(summary) => {
                    self.prompt.open = false;
                    self.notify(ctx, summary);
                }
                Err(error) => self.prompt.error = Some(error),
            },
            PromptMode::Render => {
                let Some(geometry) = self.active_graph_mut().evaluate() else {
                    self.prompt.error =
                        Some("The display operator produced no geometry".to_string());
                    return;
                };
                let mut settings = crate::render::RenderSettings {
                    width: self.prompt.render_width.clamp(64, 4096),
                    height: self.prompt.render_height.clamp(64, 4096),
                    samples: self.prompt.render_samples.clamp(1, 64),
                    denoise: self.prompt.render_denoise,
                    texture: None,
                    path_trace: self.prompt.render_path_trace,
                    bounces: self.prompt.render_bounces.clamp(1, 16),
                    ..crate::render::RenderSettings::default()
                };
                let output_path = std::path::Path::new(&path);
                if !self.prompt.texture.trim().is_empty() {
                    match crate::render::Texture::load(std::path::Path::new(
                        self.prompt.texture.trim(),
                    )) {
                        Ok(texture) => settings.texture = Some(texture),
                        Err(error) => {
                            self.prompt.error = Some(error);
                            return;
                        }
                    }
                } else if let Some(stem) = output_path.file_stem().and_then(|stem| stem.to_str())
                    && let Some(parent) = output_path.parent()
                {
                    // Fallback: a texture named `<stem>_texture.png` or `.ppm`
                    // next to the output is picked up automatically.
                    for extension in ["png", "ppm"] {
                        let candidate = parent.join(format!("{stem}_texture.{extension}"));
                        if candidate.is_file() {
                            if let Ok(texture) = crate::render::Texture::load(&candidate) {
                                settings.texture = Some(texture);
                            }
                            break;
                        }
                    }
                }
                let aspect = settings.width as f32 / settings.height.max(1) as f32;
                let camera = if let Some(pose) = self.viewport.camera_override {
                    crate::render::RenderCamera {
                        eye: pose.eye,
                        target: pose.target,
                        up: pose.up,
                        fov_y: 2.0 * ((pose.fov_x * 0.5).tan() / aspect).atan(),
                        ortho: false,
                    }
                } else {
                    let camera = &self.viewport.camera;
                    let (sin_yaw, cos_yaw) = camera.yaw.sin_cos();
                    let (sin_pitch, cos_pitch) = camera.pitch.sin_cos();
                    crate::render::RenderCamera {
                        eye: camera.target
                            + glam::Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw)
                                * camera.distance,
                        target: camera.target,
                        up: glam::Vec3::Y,
                        fov_y: camera.fov_y,
                        ortho: camera.ortho,
                    }
                };
                if let Some(parent) = std::path::Path::new(&path).parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                let outputs = crate::render::render_outputs(
                    &geometry,
                    &camera,
                    &self.viewport.lights,
                    &settings,
                );
                let width = settings.width.max(1);
                let height = settings.height.max(1);
                let mut written = 0usize;
                let mut failure = None;
                let mut images: Vec<(Option<&str>, &Vec<u8>)> = vec![(None, &outputs.beauty)];
                if self.prompt.render_aovs {
                    images.extend([
                        (Some("normal"), &outputs.normal),
                        (Some("depth"), &outputs.depth),
                        (Some("albedo"), &outputs.albedo),
                        (Some("uv"), &outputs.uv),
                    ]);
                }
                for (suffix, buffer) in images {
                    let target = match suffix {
                        Some(suffix) => output_path.with_file_name(format!(
                            "{}_{suffix}.png",
                            output_path
                                .file_stem()
                                .and_then(|stem| stem.to_str())
                                .unwrap_or("render")
                        )),
                        None => output_path.to_path_buf(),
                    };
                    match crate::png::write(&target, width, height, buffer) {
                        Ok(()) => written += 1,
                        Err(error) => {
                            failure = Some(error.to_string());
                            break;
                        }
                    }
                }
                match failure {
                    None => {
                        self.prompt.open = false;
                        self.notify(
                            ctx,
                            format!(
                                "Rendered {geometry_points} points to {path} · {written} images",
                                geometry_points = geometry.point_count()
                            ),
                        );
                    }
                    Some(error) => self.prompt.error = Some(error),
                }
            }
        }
    }

    /// Import a model as a File SOP, frame it and report what landed. Shared by
    /// File → Import Model, Ctrl+I and drag-and-drop so every entry point
    /// behaves the same way.
    fn import_model(&mut self, ctx: &egui::Context, path: &str) -> Result<(String, usize), String> {
        let path = path.trim();
        if path.is_empty() {
            return Err("A file path is required".to_string());
        }
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(path)
            .to_string();
        let title = model_import_title(&name);
        self.import_model_as(ctx, path, &name, &title)
    }

    /// Import a model picked in the browser. The reference is an inline data
    /// URI and `display_name` is the original file name with its extension.
    fn import_model_reference(
        &mut self,
        ctx: &egui::Context,
        display_name: &str,
        reference: &str,
    ) -> Result<(String, usize), String> {
        let reference = reference.trim();
        if reference.is_empty() {
            return Err("the model file is empty".to_string());
        }
        let name = display_name.trim();
        let name = if name.is_empty() {
            "model.bgeo.sc"
        } else {
            name
        };
        let title = model_import_title(name);
        self.import_model_as(ctx, reference, name, &title)
    }

    fn import_model_as(
        &mut self,
        ctx: &egui::Context,
        reference: &str,
        display_name: &str,
        title: &str,
    ) -> Result<(String, usize), String> {
        let inline = reference.starts_with("data:");
        let format_source = if inline { display_name } else { reference };
        let Some(format) = crate::import::Format::from_path(format_source) else {
            return Err(format!(
                "unsupported model format · use {}",
                crate::import::FORMAT_HINT
            ));
        };

        let before = self.graph.clone();
        let previous_selected = self.selected;
        let id = create_sop(
            subnet_graph_mut(&mut self.graph, &self.subnet_path),
            &mut self.selected,
            NodeKind::File,
            Some(title),
        );
        {
            let graph = subnet_graph_mut(&mut self.graph, &self.subnet_path);
            if let Some(node) = graph.node_mut(id) {
                node.params.0[0] = Value::Text(reference.to_string());
            }
            graph.touch(id);
            graph.set_display(Some(id));
        }

        // Evaluate once so a broken or empty asset is reported instead of
        // leaving an empty File SOP behind. The cache keeps the successful
        // load, so the viewport does not read the file twice.
        let geometry = subnet_graph_mut(&mut self.graph, &self.subnet_path)
            .evaluate_node(id)
            .filter(|geometry| geometry.tri_count() > 0);
        let Some(geometry) = geometry else {
            let error = nodes::file_status(reference)
                .unwrap_or_else(|| "no drawable triangles in the file".to_string());
            self.graph = before;
            self.selected = previous_selected;
            return Err(error);
        };

        // The caller owns the undo entry: drag-and-drop records one snapshot
        // for the whole frame, and the prompt records on success only.
        nodes::remember_file_ok(reference);
        self.free_camera();
        self.viewport.camera.frame(&geometry);
        self.notify(
            ctx,
            format!(
                "Imported {display_name} · {} · {} points",
                format.label(),
                geometry.point_count()
            ),
        );
        Ok((display_name.to_string(), geometry.point_count()))
    }

    /// Handle files dropped anywhere on the window, the fastest way to bring a
    /// model into the network.
    fn dropped_files(&mut self, ctx: &egui::Context) -> bool {
        let files: Vec<PathBuf> = ctx.input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .map(|file| file.path().to_path_buf())
                .collect()
        });
        if files.is_empty() {
            return false;
        }
        let mut mutated = false;
        for path in files {
            let text = path.to_string_lossy().into_owned();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("that file")
                .to_string();
            if crate::import::Format::from_path(&text).is_none() {
                self.notify(
                    ctx,
                    format!(
                        "{name} is not a supported model · use {}",
                        crate::import::FORMAT_HINT
                    ),
                );
                continue;
            }
            match self.import_model(ctx, &text) {
                Ok(_) => mutated = true,
                Err(error) => self.notify(ctx, format!("Could not import {name}: {error}")),
            }
        }
        mutated
    }

    /// A drop target drawn over the workspace while files are hovering.
    fn drop_overlay(&self, ctx: &egui::Context) {
        let hovering = ctx.input(|input| !input.raw.hovered_files.is_empty());
        if !hovering {
            return;
        }
        egui::Area::new(egui::Id::unique("stream-drop-target"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::bg_overlay())
                    .stroke(Stroke::new(2.0, theme::accent()))
                    .corner_radius(CornerRadius::same(theme::SHAPE_XL))
                    .inner_margin(Margin::same(22))
                    .shadow(theme::elevation3())
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (mark, _) =
                                ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                            crate::logo::paint(ui.painter(), mark, crate::logo::BLUE);
                            ui.add_space(8.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new("Drop to import")
                                        .font(theme::title_small())
                                        .color(theme::text_primary()),
                                );
                                ui.label(
                                    RichText::new(crate::import::FORMAT_HINT)
                                        .font(theme::body_small())
                                        .color(theme::text_muted()),
                                );
                            });
                        });
                    });
            });
    }

    fn snackbar(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        if let Some((_, until)) = &self.snackbar {
            if now >= *until {
                self.snackbar = None;
            }
        }
        let dt = ctx.input(|input| input.stable_dt).clamp(0.0, 0.1);
        self.toasts.show(ctx, dt);
    }

    fn capture(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else {
            return;
        };
        shot.frames += 1;
        if shot.requested {
            ctx.request_repaint();
            return;
        }
        if shot.frames < 24 {
            ctx.request_repaint();
            return;
        }

        let path = shot.path.clone();
        let context = ctx.clone();
        ctx.request_screenshot(move |image| {
            let [width, height] = image.resolution();
            let mut rgba = Vec::with_capacity(width * height * 4);
            for color in image.pixels() {
                rgba.extend_from_slice(&[color.r(), color.g(), color.b(), color.a()]);
            }
            match crate::png::write(&path, width as u32, height as u32, &rgba) {
                Ok(()) => eprintln!(
                    "saved viewport capture to {} ({width}x{height})",
                    path.display()
                ),
                Err(error) => eprintln!("could not save the viewport capture: {error}"),
            }
            context.send_viewport_cmd(egui::ViewportCommand::Close);
            context.request_repaint();
        });
        shot.requested = true;
        ctx.request_repaint();
    }
}

fn help_contents(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let (mark, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        crate::logo::paint(ui.painter(), mark, crate::logo::BLUE);
        ui.add_space(3.0);
        ui.label(
            RichText::new(format!("Stream {}", env!("CARGO_PKG_VERSION")))
                .font(theme::bold(15.0))
                .color(theme::text_primary()),
        );
    });
    ui.label(
        RichText::new(
            "A procedural SOP workspace. The layout and viewport keys follow Houdini; the visual system follows Wanted.",
        )
        .font(theme::body_small())
        .color(theme::text_muted()),
    );
    theme::divider(ui);
    help_section(
        ui,
        "Workspaces",
        "Build keeps the analysis tabs; Main is the focused scene, parameters, network and tree layout.",
    );
    help_section(
        ui,
        "Viewport · Houdini keys",
        "Alt + LMB tumble  ·  Alt + MMB track  ·  Alt + RMB dolly. Houdini's view modifier is Space or Alt; Stream keeps Space for playback, so the same view chords use Alt: Alt+H home grid, Alt+A / Shift+A home all, Alt+G or Alt+F home selected, Alt+O ortho, Alt+1–4 views. Plain H, A/F and O work too. 1–5 choose objects / points / edges / primitives / vertices and F8 toggles object and component mode; standard views stay on Space+1–4 and the View menu. W wireframe  ·  G grid  ·  S/T/R/E tools  ·  Esc View tool.",
    );
    help_section(
        ui,
        "Import",
        "File → Import Model… (Ctrl+I) or drag a file onto the window. OBJ, STL, GLB, glTF and FBX land as a File SOP you can transform, merge and subdivide.",
    );
    help_section(
        ui,
        "Network",
        "Tab or right-click to add (the Houdini Tab menu)  ·  drag ports to wire  ·  double-click for display  ·  Home frames",
    );
    ui.hyperlink_to(
        "SideFX hotkey reference",
        "https://www.sidefx.com/docs/houdini/start/hotkeys.html",
    );
    ui.hyperlink_to(
        "SideFX: viewing the scene",
        "https://www.sidefx.com/docs/houdini/basics/view.html",
    );
    ui.add_space(4.0);
    help_section(
        ui,
        "Parameters",
        "Select an operator  ·  click a key diamond to set a key  ·  Auto Key records edits",
    );
    help_section(
        ui,
        "Playbar",
        "Space plays  ·  arrows step  ·  Shift+K keys all channels  ·  Shift+RMB toggles full range",
    );
    theme::divider(ui);
    if theme::menu_item(ui, "Help Browser…") {
        ui.ctx().data_mut(|data| {
            data.insert_temp(egui::Id::new("help-window-open"), true);
        });
        ui.close();
    }
}

fn help_section(ui: &mut egui::Ui, title: &str, text: &str) {
    ui.label(
        RichText::new(title)
            .font(theme::label_medium())
            .color(theme::text_primary()),
    );
    ui.label(
        RichText::new(text)
            .font(theme::body_small())
            .color(theme::text_muted()),
    );
    ui.add_space(7.0);
}

/// A flat top-level menu in the Houdini menu bar.
fn top_menu<R>(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        widgets.inactive.bg_fill = Color32::TRANSPARENT;
        widgets.inactive.bg_stroke = Stroke::NONE;
        widgets.hovered.weak_bg_fill = theme::bg_hover();
        widgets.hovered.bg_fill = theme::bg_hover();
        widgets.hovered.bg_stroke = Stroke::NONE;
        widgets.active.weak_bg_fill = theme::bg_pressed();
        widgets.active.bg_fill = theme::bg_pressed();
        widgets.active.bg_stroke = Stroke::NONE;
        ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
        ui.menu_button(
            RichText::new(label)
                .font(theme::regular(12.0))
                .color(theme::text_muted()),
            |ui| {
                ui.set_width(220.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                add(ui)
            },
        )
        .inner
    })
    .inner
}

/// Padding on each side of a shelf tab label. The tab height follows the
/// density control height, so tabs line up with the icon buttons beside them.
fn shelf_tab_padding(compact: bool) -> f32 {
    if compact {
        tokens::space::S4
    } else {
        tokens::space::S4 + tokens::space::S1
    }
}

fn shelf_tab_font(active: bool) -> egui::FontId {
    if active {
        theme::medium(11.0)
    } else {
        theme::regular(11.0)
    }
}

fn shelf_tab_width(ui: &egui::Ui, label: &str, active: bool, compact: bool) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        shelf_tab_font(active),
        theme::text_muted(),
    );
    galley.size().x + shelf_tab_padding(compact) * 2.0
}

fn shelf_tab_button(ui: &mut egui::Ui, label: &str, active: bool, compact: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        shelf_tab_font(active),
        if active {
            theme::text_primary()
        } else {
            theme::text_muted()
        },
    );
    let padding = shelf_tab_padding(compact);
    let height = theme::tokens_for(ui).semantic.scale.control;
    let width = galley.size().x + padding * 2.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = response.hovered();
    if hovered && !active {
        ui.painter().rect_filled(
            rect.shrink2(Vec2::new(1.0, 1.0)),
            CornerRadius::same(theme::SHAPE_S),
            theme::bg_hover(),
        );
    }
    ui.painter().galley(
        rect.center() - galley.size() * 0.5,
        galley,
        if active {
            theme::text_primary()
        } else {
            theme::text_muted()
        },
    );
    if active {
        let underline = egui::Rect::from_min_max(
            egui::pos2(rect.left() + padding * 0.5, rect.bottom() - 1.0),
            egui::pos2(rect.right() - padding * 0.5, rect.bottom()),
        );
        ui.painter()
            .rect_filled(underline, CornerRadius::same(1), theme::accent());
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Width of the shelf-tab divider with its equal gap token on both sides.
fn tab_divider_width(tb: tokens::ToolbarTokens) -> f32 {
    tokens::stroke::HAIRLINE + tb.gap * 2.0
}

fn tab_divider(ui: &mut egui::Ui) {
    let gap = theme::tokens_for(ui).components.toolbar.gap;
    ui.add_space(gap);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(
            tokens::stroke::HAIRLINE,
            tokens::space::S5 + tokens::space::S1,
        ),
        Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(0), theme::border_subtle());
    ui.add_space(gap);
}

/// A Wanted pill button that opens a menu.
fn pill_menu<R>(ui: &mut egui::Ui, label: &str, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) {
    let t = theme::tokens_for(ui);
    let scale = t.semantic.scale;
    let width = (width * t.font_scale).round();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, scale.control), Sense::click());
    let hovered = response.hovered();
    ui.painter().rect(
        rect,
        CornerRadius::same(theme::SHAPE_M),
        if hovered {
            theme::bg_hover()
        } else {
            theme::bg_sunken()
        },
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        egui::pos2(rect.left() + scale.pad_x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::body_small(),
        theme::text_primary(),
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            egui::pos2(rect.right() - scale.pad_x, rect.center().y),
            Vec2::splat(scale.icon - tokens::space::S1),
        ),
        Icon::ChevronDown,
        theme::text_muted(),
    );
    egui::Popup::menu(&response).show(|ui| {
        ui.set_width(160.0);
        add(ui);
    });
}

/// Full-range ruler with an interactive playhead and animation keys.
struct RulerResult {
    scrubbed: bool,
    toggle_range: bool,
}

fn timeline_ruler(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    timeline: &mut Playback,
    keys: &[(f32, bool)],
) -> RulerResult {
    let response = ui.interact(
        rect,
        ui.scope_id().with("global-timeline-ruler"),
        Sense::click_and_drag(),
    );
    let mut result = RulerResult {
        scrubbed: false,
        toggle_range: false,
    };
    if response.secondary_clicked() && ui.input(|input| input.modifiers.shift) {
        result.toggle_range = true;
    }
    if (response.clicked() || response.dragged())
        && !ui.input(|input| input.modifiers.shift)
        && let Some(position) = ui.input(|input| input.pointer.interact_pos())
    {
        let t = ((position.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let frame = (timeline.start + (timeline.end - timeline.start) * t).round();
        if (frame - timeline.frame).abs() > 0.01 {
            timeline.frame = frame;
            result.scrubbed = true;
        }
    }

    let painter = ui.painter();
    painter.rect(
        rect,
        CornerRadius::same(theme::SHAPE_M),
        theme::bg_canvas(),
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    let plot = rect.shrink2(Vec2::new(14.0, 0.0));
    let rail_y = rect.top() + (rect.height() * 0.5).clamp(14.0, 48.0);
    painter.hline(plot.x_range(), rail_y, Stroke::new(1.0, theme::bg_hover()));

    let span = (timeline.end - timeline.start).max(1.0);
    let mut step = 24.0;
    while span / step > (plot.width() / 74.0).max(2.0) {
        step *= 2.0;
    }
    let first = (timeline.start / step).ceil() * step;
    let mut tick = first;
    while tick <= timeline.end + 0.01 {
        let t = ((tick - timeline.start) / span).clamp(0.0, 1.0);
        let x = plot.left() + plot.width() * t;
        painter.vline(
            x,
            egui::Rangef::new(rail_y - 3.0, rail_y + 3.0),
            Stroke::new(1.0, theme::border_subtle()),
        );
        painter.text(
            egui::pos2(x, rect.bottom() - 3.0),
            Align2::CENTER_BOTTOM,
            format!("{tick:.0}"),
            theme::micro(),
            theme::text_muted().gamma_multiply(0.78),
        );
        tick += step;
    }

    for (frame, selected) in keys {
        if *frame < timeline.start || *frame > timeline.end {
            continue;
        }
        let t = ((*frame - timeline.start) / span).clamp(0.0, 1.0);
        let x = plot.left() + plot.width() * t;
        let center = egui::pos2(x, rail_y);
        let radius = if *selected { 3.4 } else { 2.6 };
        painter.add(egui::Shape::convex_polygon(
            vec![
                center + Vec2::new(0.0, -radius),
                center + Vec2::new(radius, 0.0),
                center + Vec2::new(0.0, radius),
                center + Vec2::new(-radius, 0.0),
            ],
            if *selected {
                theme::warning()
            } else {
                theme::text_muted().gamma_multiply(0.6)
            },
            Stroke::NONE,
        ));
    }

    let t = ((timeline.frame - timeline.start) / span).clamp(0.0, 1.0);
    let head_x = plot.left() + plot.width() * t;
    painter.vline(
        head_x,
        egui::Rangef::new(rail_y - 12.0, rect.bottom() - 2.0),
        Stroke::new(1.5, theme::accent()),
    );
    painter.circle_filled(egui::pos2(head_x, rail_y), 4.5, theme::accent());
    painter.circle_filled(egui::pos2(head_x, rail_y), 2.0, theme::on_accent());

    let label = format!("{:.0}", timeline.frame);
    let galley = painter.layout_no_wrap(label, theme::readout(), theme::on_accent());
    let lift = (rect.height() * 0.22).clamp(8.0, 20.0);
    let bubble = egui::Rect::from_center_size(
        egui::pos2(
            head_x.clamp(rect.left() + 24.0, rect.right() - 24.0),
            rect.top() + lift,
        ),
        galley.size() + Vec2::new(14.0, 6.0),
    );
    painter.rect_filled(bubble, CornerRadius::same(theme::SHAPE_S), theme::accent());
    painter.galley(
        bubble.center() - galley.size() * 0.5,
        galley,
        theme::on_accent(),
    );
    result
}

fn frame_field(ui: &mut egui::Ui, value: &mut f32, width: f32) -> bool {
    number_field(ui, value, 0.25, 0.0, 100_000.0, width, 0)
}

fn number_field(
    ui: &mut egui::Ui,
    value: &mut f32,
    speed: f32,
    min: f32,
    max: f32,
    width: f32,
    decimals: usize,
) -> bool {
    let mut shown = f64::from(*value);
    let t = theme::tokens_for(ui);
    // The field grows with the font so its digits stay inside the box.
    let width = (width * t.font_scale).round();
    let response = ui.add(
        NumberInput::new(&mut shown)
            .range(f64::from(min)..=f64::from(max))
            .step(f64::from(speed))
            .decimals(decimals)
            .width(width),
    );
    if response.changed() {
        *value = shown as f32;
        true
    } else {
        false
    }
}

fn timeline_label(ui: &mut egui::Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(theme::label_small())
            .color(theme::text_muted()),
    );
}

fn vertical_rule(ui: &mut egui::Ui, height: f32) {
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(tokens::stroke::HAIRLINE, height), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(0), theme::border_subtle());
}

fn compact_toggle(ui: &mut egui::Ui, value: &mut bool, label: &str, width: f32) -> bool {
    let t = theme::tokens_for(ui);
    let control = t.semantic.scale.control;
    let width = (width * t.font_scale).round();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, control), Sense::click());
    let mut changed = false;
    if response.clicked() {
        *value = !*value;
        changed = true;
    }
    let hovered = response.hovered();
    let track = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 13.0, rect.center().y),
        Vec2::new(26.0, 14.0),
    );
    let t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("compact-toggle"), *value, 0.12);
    ui.painter().rect(
        track,
        CornerRadius::same(7),
        theme::mix(theme::bg_sunken(), theme::accent(), t),
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    ui.painter().circle_filled(
        egui::pos2(
            track.left() + 7.0 + (track.width() - 14.0) * t,
            track.center().y,
        ),
        5.0,
        theme::mix(theme::text_muted(), theme::on_accent(), t),
    );
    ui.painter().text(
        egui::pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        label,
        theme::body_small(),
        if hovered {
            theme::text_primary()
        } else {
            theme::text_muted()
        },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

fn status_button(ui: &mut egui::Ui, text: &str, icon: Icon, width: f32) -> bool {
    let t = theme::tokens_for(ui);
    let scale = t.semantic.scale;
    let width = (width * t.font_scale).round();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, scale.control), Sense::click());
    let hovered = response.hovered();
    ui.painter().rect(
        rect,
        CornerRadius::same(theme::SHAPE_S),
        if hovered {
            theme::bg_hover()
        } else {
            theme::bg_sunken()
        },
        Stroke::new(1.0, theme::border_subtle()),
        egui::StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        egui::Rect::from_center_size(
            egui::pos2(
                rect.left() + scale.pad_x + tokens::space::S1,
                rect.center().y,
            ),
            Vec2::splat(scale.icon),
        ),
        icon,
        if hovered {
            theme::text_primary()
        } else {
            theme::text_muted()
        },
    );
    ui.painter().text(
        egui::pos2(
            rect.left() + scale.pad_x + tokens::space::S5,
            rect.center().y,
        ),
        Align2::LEFT_CENTER,
        text,
        theme::label_medium(),
        theme::text_primary(),
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

/// The real shelf row, including its horizontal scroll container. Returns the
/// clicked entry (if any); headless tests additionally collect drag starts and
/// each cell's screen rectangle so they drive the same hit targets the user
/// does.
pub(crate) struct ShelfRow {
    pub clicked: Option<ShelfTool>,
    /// Tools that did not fit on the row and sit behind the "more" control.
    pub hidden: usize,
    #[cfg(test)]
    pub dragged: Option<ShelfTool>,
    #[cfg(test)]
    pub rects: Vec<(ShelfTool, egui::Rect)>,
}

/// One tight shelf row: whole tool cells only. When the tools do not all fit,
/// a chevron button at the right edge lists them in a menu, so no cell is cut
/// in half by the window edge.
pub(crate) fn shelf_tool_row(
    ui: &mut egui::Ui,
    tools: &[ShelfTool],
    context: Option<usize>,
    available: f32,
    max_label_width: f32,
) -> ShelfRow {
    let mut row = ShelfRow {
        clicked: None,
        hidden: 0,
        #[cfg(test)]
        dragged: None,
        #[cfg(test)]
        rects: Vec::new(),
    };
    let t = theme::tokens_for(ui);
    let spacing = t.components.toolbar.gap;
    let more_width = t.semantic.scale.control;
    let header = context.map(shelf::context_header);
    let header_width = header.as_deref().map_or(0.0, |text| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), theme::micro(), theme::text_muted())
            .size()
            .x
            + spacing * 2.0
    });
    let widths: Vec<f32> = tools
        .iter()
        .map(|tool| icons::tool_cell_width(ui, tool.label, max_label_width))
        .collect();
    let full: f32 =
        header_width + widths.iter().sum::<f32>() + spacing * tools.len().saturating_sub(1) as f32;
    let mut show = tools.len();
    if full > available {
        let budget = (available - more_width - spacing).max(tokens::space::S4);
        let mut used = header_width;
        show = 0;
        for (index, width) in widths.iter().enumerate() {
            let next = used + if index == 0 { *width } else { spacing + *width };
            if next > budget {
                break;
            }
            used = next;
            show = index + 1;
        }
    }
    row.hidden = tools.len() - show;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = spacing;
        if let Some(text) = header.as_deref() {
            ui.label(
                RichText::new(text)
                    .font(theme::micro())
                    .color(theme::text_muted().gamma_multiply(0.65)),
            );
        }
        for tool in &tools[..show] {
            let (_response, gesture) = tool.gesture(ui, max_label_width);
            #[cfg(test)]
            row.rects.push((*tool, _response.rect));
            match gesture {
                Some(shelf::ShelfGesture::Click(tool)) => row.clicked = Some(tool),
                #[cfg(test)]
                Some(shelf::ShelfGesture::Drag(tool)) => row.dragged = Some(tool),
                _ => {}
            }
        }
        if show < tools.len() {
            let more = icons::icon_button(ui, Icon::ChevronRight, false, "More tools");
            egui::Popup::menu(&more).show(|ui| {
                ui.set_width(190.0);
                ui.label(
                    RichText::new("ALL TOOLS")
                        .font(theme::label_small())
                        .extra_letter_spacing(0.6)
                        .color(theme::text_muted()),
                );
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for tool in tools {
                            if theme::menu_item(ui, tool.label) {
                                row.clicked = Some(*tool);
                                ui.close();
                            }
                        }
                    });
            });
        }
    });
    row
}

pub(crate) fn next_sop_pos(graph: &Graph, selected: Option<NodeId>) -> [f32; 2] {
    selected
        .and_then(|id| graph.node(id))
        .map(|node| [node.pos[0] + 26.0, node.pos[1] + 76.0])
        .unwrap_or([32.0, 32.0])
}

/// Build a SOP from the shelf/rail and continue the selected chain.
pub(crate) fn create_sop(
    graph: &mut Graph,
    selected: &mut Option<NodeId>,
    kind: NodeKind,
    title: Option<&str>,
) -> NodeId {
    let pos = next_sop_pos(graph, *selected);
    graph.insert_sop(selected, kind, title, None, pos)
}

/// The headless side of clicking or dropping a shelf tool: a supported entry
/// creates a real node with its defaults (and Light preset); a reference-only
/// entry creates nothing and returns the concrete missing capability.
pub(crate) fn activate_shelf_tool(
    graph: &mut Graph,
    selected: &mut Option<NodeId>,
    tool: ShelfTool,
) -> Result<NodeId, &'static str> {
    let pos = next_sop_pos(graph, *selected);
    tool.activate(graph, selected, pos)
}

/// What a shelf click should add to the graph and show in the snackbar. A
/// supported entry creates its node and reports the title; a reference-only
/// entry creates nothing and reports its concrete missing capability.
pub(crate) fn shelf_tool_outcome(
    graph: &mut Graph,
    selected: &mut Option<NodeId>,
    tool: ShelfTool,
) -> (bool, String) {
    match activate_shelf_tool(graph, selected, tool) {
        Ok(_) => (true, format!("Added {}", tool.title.unwrap_or(tool.label))),
        Err(reason) => (false, reason.to_string()),
    }
}

/// Panes are grouped the way the reference workspace groups them.
fn build_dock() -> DockState<Pane> {
    let mut state = DockState::new(vec![
        Pane::SceneView,
        Pane::AnimationEditor,
        Pane::CompositeView,
        Pane::MotionFxView,
        Pane::GeometrySpreadsheet,
    ]);
    let surface = state.main_surface_mut();
    let [left, right] = surface.split_right(NodeIndex::root(), 0.80, vec![Pane::Parameters]);
    let [_, lower] = surface.split_below(
        right,
        0.55,
        vec![
            Pane::TreeView,
            Pane::MaterialPalette,
            Pane::DopNetwork,
            Pane::PopNetwork,
            Pane::FemNetwork,
            Pane::VopNetwork,
            Pane::ChopNetwork,
            Pane::ApexRig,
            Pane::LopNetwork,
            Pane::CopNetwork,
            Pane::MatNetwork,
            Pane::TopNetwork,
            Pane::DopeSheet,
            Pane::UvView,
            Pane::Console,
            Pane::Bundles,
            Pane::Queue,
        ],
    );
    let _ = surface.set_active_tab(lower, 0);
    let [_, network] = surface.split_below(left, 0.62, vec![Pane::Network]);
    let _ = surface.set_active_tab(network, 0);
    state
}

/// Main is the focused desktop: one scene tab, the parameter sheet, the
/// network and the scene tree. Build keeps the full review/analysis tab set.
fn build_main_dock() -> DockState<Pane> {
    let mut state = DockState::new(vec![Pane::SceneView]);
    let surface = state.main_surface_mut();
    let [left, right] = surface.split_right(NodeIndex::root(), 0.80, vec![Pane::Parameters]);
    let [_, lower] = surface.split_below(
        right,
        0.55,
        vec![
            Pane::TreeView,
            Pane::DopeSheet,
            Pane::UvView,
            Pane::Console,
            Pane::Bundles,
            Pane::Queue,
        ],
    );
    let _ = surface.set_active_tab(lower, 0);
    let [_, network] = surface.split_below(left, 0.62, vec![Pane::Network]);
    let _ = surface.set_active_tab(network, 0);
    state
}

/// Docs layout: scene view over the network on the left, the compact
/// Parameters pane on the right, and the network's detail pane as a middle
/// column when the shot needs one. `set_dock_widths` fixes the column widths.
fn build_docs_dock(detail: Option<Pane>) -> DockState<Pane> {
    let mut state = DockState::new(vec![Pane::SceneView]);
    let surface = state.main_surface_mut();
    let [left, _right] = surface.split_right(NodeIndex::root(), 0.80, vec![Pane::Parameters]);
    let left = if let Some(detail) = detail {
        surface.split_right(left, 0.70, vec![detail])[0]
    } else {
        left
    };
    let [_, network] = surface.split_below(left, 0.62, vec![Pane::Network]);
    let _ = surface.set_active_tab(network, 0);
    state
}

/// Set the Parameters column to `theme::PARAMS_WIDTH` px and, when the dock
/// has a middle detail column, that column to `theme::DETAIL_WIDTH` px.
fn set_dock_widths(dock: &mut DockState<Pane>, total: f32, params_width: f32) {
    let total = total.max(1.0);
    let tree = dock.main_surface_mut();
    if let egui_dock::Node::Horizontal(split) = &mut tree[NodeIndex::root()] {
        split.fraction = (1.0 - params_width / total).clamp(0.35, 0.92);
    }
    if tree.len() > 1 {
        let left = NodeIndex::root().left();
        if let egui_dock::Node::Horizontal(split) = &mut tree[left] {
            let left_width = (total - params_width).max(1.0);
            split.fraction = (1.0 - theme::DETAIL_WIDTH / left_width).clamp(0.4, 0.85);
        }
    }
}

/// Widen the Parameters column for docs shots that show a ramp editor: the
/// default `theme::PARAMS_WIDTH` column clips a segmented Class control and a
/// full ramp row, while the attribute-tools shot needs both readable.
fn set_dock_wide_params(dock: &mut DockState<Pane>, total: f32, width: f32) {
    let total = total.max(1.0);
    let tree = dock.main_surface_mut();
    if let egui_dock::Node::Horizontal(split) = &mut tree[NodeIndex::root()] {
        split.fraction = (1.0 - width / total).clamp(0.35, 0.92);
    }
}

fn dock_style(style: &egui::Style) -> egui_dock::Style {
    let t = theme::tokens();
    let tb = t.components.toolbar;
    let mut dock = egui_dock::Style::from_egui(style);
    dock.dock_area_padding = None;
    dock.tab_bar.bg_fill = theme::bg_raised();
    dock.tab_bar.height = t.components.bars.shelf_tabs;
    dock.tab_bar.hline_color = theme::border_subtle();
    dock.tab_bar.corner_radius = CornerRadius::same(0);
    dock.tab_bar.inner_margin = Margin::symmetric(tb.pad.round() as i8, 0);

    dock.tab.hline_below_active_tab_name = false;
    dock.tab.spacing = tokens::space::S1;
    dock.tab.minimum_width = Some(0.0);
    let active_radius = CornerRadius {
        nw: 6,
        ne: 6,
        sw: 0,
        se: 0,
    };
    dock.tab.active.bg_fill = theme::bg_surface();
    dock.tab.active.text_color = theme::text_primary();
    dock.tab.active.outline_color = Color32::TRANSPARENT;
    dock.tab.active.corner_radius = active_radius;
    dock.tab.focused.bg_fill = theme::bg_surface();
    dock.tab.focused.text_color = theme::text_primary();
    dock.tab.focused.outline_color = Color32::TRANSPARENT;
    dock.tab.focused.corner_radius = active_radius;
    dock.tab.inactive.bg_fill = Color32::TRANSPARENT;
    dock.tab.inactive.text_color = theme::text_muted();
    dock.tab.inactive.outline_color = Color32::TRANSPARENT;
    dock.tab.inactive.corner_radius = active_radius;
    dock.tab.hovered.bg_fill = theme::bg_hover();
    dock.tab.hovered.text_color = theme::text_primary();
    dock.tab.hovered.outline_color = Color32::TRANSPARENT;
    dock.tab.hovered.corner_radius = active_radius;
    dock.tab.inactive_with_kb_focus.bg_fill = Color32::TRANSPARENT;
    dock.tab.inactive_with_kb_focus.text_color = theme::text_muted();
    dock.tab.inactive_with_kb_focus.corner_radius = active_radius;
    dock.tab.active_with_kb_focus.bg_fill = theme::bg_surface();
    dock.tab.active_with_kb_focus.text_color = theme::text_primary();
    dock.tab.active_with_kb_focus.corner_radius = active_radius;
    dock.tab.tab_body.bg_fill = theme::bg_surface();
    dock.tab.tab_body.stroke = Stroke::NONE;
    dock.tab.tab_body.corner_radius = CornerRadius::same(0);
    dock.tab.tab_body.inner_margin = Margin::same(0);

    dock.buttons.close_tab_color = theme::text_muted();
    dock.buttons.close_tab_active_color = theme::text_primary();
    dock.buttons.close_tab_bg_fill = Color32::TRANSPARENT;
    dock.buttons.add_tab_color = theme::text_muted();
    dock.buttons.add_tab_active_color = theme::accent();
    dock.buttons.add_tab_bg_fill = Color32::TRANSPARENT;
    dock.buttons.add_tab_border_color = Color32::TRANSPARENT;
    dock.buttons.close_all_tabs_color = theme::text_muted();
    dock.buttons.close_all_tabs_bg_fill = Color32::TRANSPARENT;
    dock.buttons.close_all_tabs_border_color = Color32::TRANSPARENT;

    dock.separator.width = 1.0;
    dock.separator.extra_interact_width = 4.0;
    dock.separator.color_idle = theme::border_subtle();
    dock.separator.color_hovered = theme::border_strong();
    dock.separator.color_dragged = theme::accent();

    dock.main_surface_border_stroke = Stroke::new(1.0, theme::border_subtle());
    dock.main_surface_border_rounding = CornerRadius::same(0);
    dock
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // A System theme choice follows a live OS/browser scheme change.
        crate::settings::sync_system_theme(ui.ctx());
        self.graph.set_playback(self.timeline);
        let rect = ui.available_rect_before_wrap();
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
            |ui| self.workspace(ui),
        );
        if !self.ui_ready_done {
            self.ui_ready_done = true;
            self.startup_uiready();
            ui.ctx().request_repaint();
        }
        #[cfg(target_arch = "wasm32")]
        {
            let ctx = ui.ctx().clone();
            for (kind, name, text) in crate::web::take_picked() {
                match kind {
                    crate::web::PickedFile::Asset => {
                        if let Err(error) = self.apply_asset_text(&ctx, &name, &text) {
                            self.notify(&ctx, format!("Could not open {name}: {error}"));
                        }
                    }
                    crate::web::PickedFile::Model => {
                        let before = self.graph.clone();
                        let previous_selected = self.selected;
                        match self.import_model_reference(&ctx, &name, &text) {
                            Ok(_) => self.record(before, previous_selected, self.timeline),
                            Err(error) => {
                                self.notify(&ctx, format!("Could not import {name}: {error}"))
                            }
                        }
                    }
                    crate::web::PickedFile::Scene => {
                        if let Err(error) = self.apply_scene_text(&ctx, &name, &text) {
                            self.notify(&ctx, format!("Could not open {name}: {error}"));
                        }
                    }
                    crate::web::PickedFile::EnvMap => match self.apply_env_map_to_selected(&text) {
                        Ok(summary) => self.notify(&ctx, summary),
                        Err(error) => self.notify(&ctx, format!("Could not load {name}: {error}")),
                    },
                    crate::web::PickedFile::Addon => {
                        let decoded = text
                            .split_once(";base64,")
                            .and_then(|(_, payload)| crate::texture::decode_base64(payload));
                        match decoded {
                            Some(bytes) => {
                                match crate::addons::store::install_bytes(&name, &bytes) {
                                    Ok(asset) => {
                                        self.addons = crate::addons::store::list();
                                        self.addons_message = format!(
                                            "Installed {} ({} operator(s)); the list lasts for this browser session",
                                            asset.file_name,
                                            asset.operators.len()
                                        );
                                    }
                                    Err(error) => {
                                        self.addons_message = format!("Install failed: {error}");
                                        self.notify(
                                            &ctx,
                                            format!("Could not install {name}: {error}"),
                                        );
                                    }
                                }
                            }
                            None => {
                                self.addons_message = format!(
                                    "Could not read {name}: the picked file was not valid base64"
                                );
                                self.notify(&ctx, format!("Could not read {name}"));
                            }
                        }
                    }
                }
            }
        }
        self.display_options_window(ui.ctx());
        self.capture(ui.ctx());
        self.drop_overlay(ui.ctx());
    }
}

impl App {
    pub(crate) fn pane_viewer(&mut self) -> PaneViewer<'_> {
        let geometry = self.graph.evaluate();
        let open_panes: Vec<Pane> = self
            .active_dock()
            .iter_all_tabs()
            .map(|(_, tab)| tab.clone())
            .collect();
        PaneViewer {
            graph: &mut self.graph,
            subnet_labels: &mut self.subnet_labels,
            curve_drag: &mut self.curve_drag,
            spline_pen: &mut self.spline_pen,
            sculpt_session: &mut self.sculpt_session,
            handle_axis: &mut self.handle_axis,
            selected: &mut self.selected,
            viewport: &mut self.viewport,
            network: &mut self.network,
            geometry,
            scene_cache: &mut self.scene_cache,
            timeline: &mut self.timeline,
            playing: &mut self.playing,
            active_tool: &mut self.active_tool,
            spreadsheet_mode: &mut self.spreadsheet_mode,
            open_panes,
            scene_path: &self.scene_path,
            pending_pane: None,
            feedback: None,
            key_all_requested: false,
            transform_drag_started: false,
            transform_drag_stopped: false,
            sculpt_stroke_started: false,
            sculpt_stroke_stopped: false,
            mutated: false,
            vop_selected: &mut self.vop_selected,
            vop_selected_many: &mut self.vop_selected_many,
            vop_link: &mut self.vop_link,
            vop_history: &mut self.vop_history,
            vop_vex_open: &mut self.vop_vex_open,
            vop_vex_node: &mut self.vop_vex_node,
            vop_vex_copied: &mut self.vop_vex_copied,
            chop_selected: 0,
            lop_selected: 0,
            lop_prim: 0,
            cop_selected: 0,
            cop_texture: None,
            cop_thumbs: std::collections::BTreeMap::new(),
            cop_out_path: "target/cop.png".to_string(),
            cop_message: String::new(),
            mat_selected: 0,
            mat_texture: None,
            mat_preview_key: 0,
            vex_preview: &mut self.vex_preview,
            docs_shot: self.docs_shot,
            vex_overlay: !self.docs_shot || self.force_vex_overlay,
            top_selected: 0,
            top_node: 0,
            top_cook: self.top_shot_cook.clone(),
            top_message: String::new(),
            top_workers: 4,
            render_pane: &mut self.render_pane,
            farm: &mut self.farm,
            addons: &mut self.addons,
            addon_path: &mut self.addon_path,
            addons_message: &mut self.addons_message,
            console: &mut self.console,
            open_env_map_prompt: false,
        }
    }

    pub fn demo() -> Self {
        let mut app = Self::base();
        // The demo session carries the trial add-on in memory so the Add-ons
        // pane and the network Add menu have something to show without
        // touching the user's store.
        app.seed_demo_addon();
        // Load the hero scene so the viewport and parameters panes have real geometry.
        #[cfg(target_arch = "wasm32")]
        let hero = Some(include_str!("../assets/demos/hero.json").to_string());
        #[cfg(not(target_arch = "wasm32"))]
        let hero = std::fs::read_to_string("assets/demos/hero.json").ok();
        if let Some(text) = hero
            && let Ok((graph, playback)) = Graph::from_scene_json(&text)
        {
            app.selected = graph.display;
            app.timeline = playback;
            app.graph = graph;
        }
        // Add one node of each network kind, chained off the display node.
        let mut selected = app.graph.display;
        for kind in [
            NodeKind::VopNetwork,
            NodeKind::ChopNetwork,
            NodeKind::LopNetwork,
            NodeKind::CopNetwork,
            NodeKind::MatNetwork,
            NodeKind::TopNetwork,
            NodeKind::DopNetwork,
            NodeKind::PopNetwork,
            NodeKind::FemNetwork,
        ] {
            let id = app.graph.add_node(kind, [32.0, 32.0]);
            if let Some(previous) = selected
                && app.graph.node(id).is_some_and(|n| n.max_inputs() > 0)
            {
                app.graph.connect(previous, id, 0);
            }
            selected = Some(id);
        }
        // Configure the DOP, POP and FEM demos.
        if let Some(id) = app.network_node(NodeKind::PopNetwork)
            && let Some(node) = app.graph.node_mut(id)
        {
            // Enable collision so the pane shows a real collider.
            if node.params.len() > crate::pop::P_COLLISION_ON {
                node.params.0[crate::pop::P_COLLISION_ON] = crate::nodes::Value::Bool(true);
            }
        }
        if let Some(id) = app.network_node(NodeKind::FemNetwork)
            && let Some(node) = app.graph.node_mut(id)
        {
            // Pin an attach group so the pane shows a real constraint.
            if node.params.len() > crate::fem::P_PIN_ON {
                node.params.0[crate::fem::P_PIN_ON] = crate::nodes::Value::Bool(true);
            }
        }
        // Cook the networks that need it.
        for kind in [
            NodeKind::VopNetwork,
            NodeKind::ChopNetwork,
            NodeKind::LopNetwork,
            NodeKind::CopNetwork,
            NodeKind::MatNetwork,
            NodeKind::DopNetwork,
            NodeKind::PopNetwork,
            NodeKind::FemNetwork,
        ] {
            if let Some(id) = app.network_node(kind) {
                let _ = app.graph.evaluate_node(id);
            }
        }
        // TOP graph: shell-free demo so the TOP pane is instant.
        let demo_top = crate::top::Graph {
            nodes: vec![
                crate::top::TopNode {
                    id: 1,
                    kind: "Range".to_string(),
                    name: "range".to_string(),
                    values: vec![1.0, 24.0, 1.0],
                    ..crate::top::TopNode::default()
                },
                crate::top::TopNode {
                    id: 2,
                    kind: "Wedge".to_string(),
                    name: "wedge".to_string(),
                    values: vec![1.0, 2.0, 3.0],
                    inputs: vec![Some(1)],
                    ..crate::top::TopNode::default()
                },
                crate::top::TopNode {
                    id: 3,
                    kind: "Sort".to_string(),
                    name: "sort".to_string(),
                    values: vec![0.0],
                    inputs: vec![Some(2)],
                    ..crate::top::TopNode::default()
                },
            ],
            output: Some(3),
        };
        if let Some(id) = app.network_node(NodeKind::TopNetwork) {
            let mut params = crate::nodes::defaults(NodeKind::TopNetwork);
            // Ensure length.
            while params.len() <= crate::top::P_GRAPH {
                params.0.push(crate::nodes::Value::Text(String::new()));
            }
            params.0[crate::top::P_GRAPH] = crate::nodes::Value::Text(demo_top.to_text());
            // cache path
            while params.len() <= crate::top::P_CACHE {
                params.0.push(crate::nodes::Value::Text(String::new()));
            }
            params.0[crate::top::P_CACHE] =
                crate::nodes::Value::Text("target/tmp/ui-shot-top".to_string());
            if let Some(node) = app.graph.node_mut(id) {
                node.params = params;
            }
            app.selected = Some(id);
            // cook it
            if let Some(node) = app.graph.node(id) {
                let graph = crate::top::graph_from_values(&node.params);
                let cache = node.params.string(crate::top::P_CACHE).to_string();
                if let Ok(cook) = crate::top::cook_text(&graph.to_text(), &cache) {
                    // store cook? PaneViewer will cook on draw? Actually top_network pane uses self.top_cook.
                    // We'll set via app? App doesn't have top_cook. PaneViewer has. Can't store in app.
                    let _ = cook;
                }
            }
        }
        // Home the camera.
        app.graph.set_frame(1.0);
        if let Some(geometry) = app.graph.evaluate() {
            app.viewport.camera.home(Some(&geometry));
        }
        app
    }

    /// Replace the main dock with the Workbench specimen alone so the browser
    /// build can show it for `?pane=workbench` (the docs shots).
    pub fn open_workbench(&mut self) {
        self.workspace_tab = WorkspaceTab::Main;
        self.main_dock = DockState::new(vec![Pane::Workbench]);
    }

    /// Replace the main dock with the Settings screen alone so the browser
    /// build can show it for `?pane=settings` (the docs shots).
    pub fn open_settings(&mut self) {
        self.workspace_tab = WorkspaceTab::Main;
        self.main_dock = DockState::new(vec![Pane::Settings]);
    }

    /// Replace the main dock with the Add-ons pane alone so the browser build
    /// can show it for `?pane=addons`. The browser has no disk store, so the
    /// trial asset from the examples folder goes into the session store when
    /// nothing is installed yet.
    pub fn open_addons(&mut self) {
        self.workspace_tab = WorkspaceTab::Main;
        #[cfg(target_arch = "wasm32")]
        let seeded = {
            let mut seeded = false;
            if crate::addons::store::list().is_empty() {
                seeded = crate::addons::store::install_bytes(
                    "stream_trial.hda",
                    include_bytes!("../examples/addons/stream_trial.hda"),
                )
                .is_ok();
            }
            self.addons = crate::addons::store::list();
            seeded
        };
        #[cfg(not(target_arch = "wasm32"))]
        let seeded = {
            let before = self.addons.len();
            self.seed_demo_addon();
            self.addons.len() > before
        };
        if seeded {
            self.addons_message = "Installed stream_trial.hda from the examples folder".to_string();
        }
        self.main_dock = DockState::new(vec![Pane::Addons]);
    }

    /// Put the trial add-on asset in the in-memory list for demo and docs
    /// shots without touching the user's add-on store.
    fn seed_demo_addon(&mut self) {
        if !self.addons.is_empty() {
            return;
        }
        if let Ok(asset) = crate::addons::store::asset_from_bytes(
            "stream_trial.hda",
            include_bytes!("../examples/addons/stream_trial.hda"),
        ) {
            self.addons.push(asset);
        }
    }

    /// A small, deterministic working session for the documentation shots.
    /// Every graph has three connected operators; the viewport shows their
    /// result and the dock gives the network and its detail pane real room.
    pub fn docs(what: &str) -> Option<Self> {
        if !matches!(
            what,
            "about"
                | "sop"
                | "cvex"
                | "cvex-fur"
                | "hair-groom"
                | "fur-groom"
                | "hython-scene"
                | "python-geometry"
                | "poly-quads"
                | "sop-quads"
                | "sop-polys"
                | "dop"
                | "pop"
                | "pop-wrangle"
                | "pop-vop"
                | "sim-constraints"
                | "pop-library"
                | "vex-dops"
                | "fem"
                | "vop"
                | "vop-vex"
                | "vop-canvas"
                | "vop-finish"
                | "vcc"
                | "vex-chops"
                | "vex-cops"
                | "vex-cops-generator"
                | "chop"
                | "chop-animation"
                | "point-cloud"
                | "lop"
                | "cop"
                | "mat"
                | "textures"
                | "vex-surface"
                | "vex-light"
                | "top"
                | "python-runner"
                | "python-panels"
                | "hscript"
                | "render-output"
                | "camera-effects"
                | "lights"
                | "env-light"
                | "bgeo"
                | "queue"
                | "workbench"
                | "settings"
                | "poly-tools"
                | "uv-tools"
                | "uv-distortion"
                | "attributes"
                | "attribute-ops"
                | "uv-unwrap"
                | "uv-noise"
                | "udim"
                | "uv-bake"
                | "poly-edit"
                | "uv-sets"
                | "groups"
                | "vex-gaps"
                | "data-depth"
                | "group-expr"
                | "loops"
                | "data-flow"
                | "spline-draw"
                | "spline-preview"
                | "spline-frozen"
                | "curve-tools"
                | "subdivision-cage"
                | "subdivision-smooth"
                | "remesh-modes"
                | "remesh-quad"
                | "fracture"
                | "vellum-cloth"
                | "heightfield-sculpt"
                | "flip-fluid"
                | "pyro-fire"
                | "mpm-softbody"
                | "fem-softbody"
                | "ocean-waves"
                | "vdb-volume"
                | "nurbs-surfaces"
                | "curve-query"
                | "metaballs"
                | "rigging-pose"
                | "rigging-apex"
                | "help-recipes"
                | "addons"
                | "geometry-model"
                | "attribute-tools"
        ) {
            return None;
        }
        let mut app = Self::base();
        // The POP Wrangle, POP VOP and VEX DOPs docs shots render their pane on
        // its own, so the table and the node parameters are both in view.
        app.about_shot = what == "about";
        app.force_vex_overlay = what == "textures" || what == "uv-bake";
        app.docs_wide_params = what == "attribute-tools";
        crate::uishot::set_attribute_scene(what == "attribute-tools");
        app.docs_shot = !matches!(
            what,
            "pop-wrangle"
                | "pop-vop"
                | "vex-dops"
                | "vex-chops"
                | "vex-cops"
                | "vex-cops-generator"
                | "render-output"
                | "group-expr"
                | "help-recipes"
        );
        app.workspace_tab = WorkspaceTab::Main;
        app.timeline = Playback {
            start: 1.0,
            end: 240.0,
            fps: 24.0,
            frame: 24.0,
        };
        app.graph = Graph::new();
        app.graph.set_frame(24.0);
        app.selected = None;
        app.playing = false;
        app.network.fit = true;
        app.viewport = Viewport::default();
        app.hint.clear();
        // Installed add-ons come from the reader on disk in normal sessions;
        // docs shots build their own list so every shot is repeatable.
        app.addons.clear();
        app.addons_message.clear();

        let detail = match what {
            "cvex" => {
                // A torus deformed and coloured by a CVEX snippet. The selected
                // CVEX node shows its snippet, run mode and status line.
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                let cvex = docs_add(&mut app.graph, "cvex", NodeKind::Cvex, [250.0, 0.0]);
                docs_connect(&mut app.graph, ring, cvex);
                app.graph.set_display(Some(cvex));
                app.selected = Some(cvex);
                None
            }
            "hython-scene" => {
                // The exact scene written by hython from
                // docs/shots/hython-scene/build_scene.py: Box -> Transform ->
                // Color. The selected Transform shows its Vector3 Translate.
                let text = include_str!("../docs/shots/hython-scene/scene.json");
                let (graph, playback) =
                    Graph::from_scene_json(text).expect("the hython-shot scene loads");
                app.graph = graph;
                app.timeline = playback;
                app.graph.set_playback(playback);
                app.graph.set_frame(playback.frame);
                app.selected = app.graph.nodes().into_iter().find(|&id| {
                    app.graph
                        .node(id)
                        .is_some_and(|node| node.title == "transform1")
                });
                app.network.fit = true;
                None
            }
            "python-geometry" => {
                // The scene built by docs/shots/python-geometry/build_scene.py:
                // a Python SOP grows a wavy grid, then a Points-run Python SOP
                // lifts every point. The selected second node shows its
                // Run over, iterations and Points script.
                let text = include_str!("../docs/shots/python-geometry/scene.json");
                let (graph, playback) =
                    Graph::from_scene_json(text).expect("the python-geometry shot scene loads");
                app.graph = graph;
                app.timeline = playback;
                app.graph.set_playback(playback);
                app.graph.set_frame(playback.frame);
                app.selected = app
                    .graph
                    .nodes()
                    .into_iter()
                    .find(|&id| app.graph.node(id).is_some_and(|node| node.title == "move"));
                app.network.fit = true;
                None
            }
            "poly-quads" => {
                // The scene built by docs/shots/poly-quads/build_scene.py: a
                // Python SOP makes 25 flat-shaded quads with createPrim("poly").
                // The detail spreadsheet shows Points 100 and Primitives 25,
                // one primitive per quad.
                let text = include_str!("../docs/shots/poly-quads/scene.json");
                let (graph, playback) =
                    Graph::from_scene_json(text).expect("the poly-quads shot scene loads");
                app.graph = graph;
                app.timeline = playback;
                app.graph.set_playback(playback);
                app.graph.set_frame(playback.frame);
                app.selected = app
                    .graph
                    .nodes()
                    .into_iter()
                    .find(|&id| app.graph.node(id).is_some_and(|node| node.title == "quads"));
                app.network.fit = true;
                app.spreadsheet_mode = SpreadsheetMode::Detail;
                Some(Pane::GeometrySpreadsheet)
            }
            "sop-quads" => {
                // The scene built by docs/shots/sop-quads/build_scene.py: a
                // default Grid feeds a Subdivide, a default Box sits beside it
                // and two Merges make the final quads output. Geometry Detail
                // reads the combined points and polygon primitives.
                let text = include_str!("../docs/shots/sop-quads/scene.json");
                let (graph, playback) =
                    Graph::from_scene_json(text).expect("the sop-quads shot scene loads");
                app.graph = graph;
                app.timeline = playback;
                app.graph.set_playback(playback);
                app.graph.set_frame(playback.frame);
                app.selected = app
                    .graph
                    .nodes()
                    .into_iter()
                    .find(|&id| app.graph.node(id).is_some_and(|node| node.title == "quads"));
                app.network.fit = true;
                app.spreadsheet_mode = SpreadsheetMode::Detail;
                Some(Pane::GeometrySpreadsheet)
            }
            "sop-polys" => {
                // The scene built by docs/shots/sop-polys/build_scene.py: a
                // Boolean subtract of two quad boxes sits beside a PolyWire
                // box, and the Merge output's Geometry Detail reads the
                // combined points and polygon primitives.
                let text = include_str!("../docs/shots/sop-polys/scene.json");
                let (graph, playback) =
                    Graph::from_scene_json(text).expect("the sop-polys shot scene loads");
                app.graph = graph;
                app.timeline = playback;
                app.graph.set_playback(playback);
                app.graph.set_frame(playback.frame);
                app.selected = app
                    .graph
                    .nodes()
                    .into_iter()
                    .find(|&id| app.graph.node(id).is_some_and(|node| node.title == "polys"));
                app.network.fit = true;
                app.spreadsheet_mode = SpreadsheetMode::Detail;
                Some(Pane::GeometrySpreadsheet)
            }
            "poly-tools" => {
                // Grid -> PolyExtrude -> PolyBevel -> PolyCut. The selected
                // PolyCut shows its plane gizmo, position, axis and mode.
                let base = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    base,
                    0,
                    Value::Vec3(glam::Vec3::new(1.5, 0.0, 1.5)),
                );
                docs_set(&mut app.graph, base, 1, Value::Int(8));
                let extrude = docs_add(
                    &mut app.graph,
                    "extrude",
                    NodeKind::PolyExtrude,
                    [220.0, 0.0],
                );
                docs_set(&mut app.graph, extrude, 1, Value::Float(0.46));
                docs_set(&mut app.graph, extrude, 2, Value::Float(0.1));
                docs_set(&mut app.graph, extrude, 3, Value::Int(2));
                docs_set(&mut app.graph, extrude, 4, Value::Float(28.0));
                docs_set(
                    &mut app.graph,
                    extrude,
                    7,
                    Value::Vec3(glam::Vec3::new(0.82, 0.82, 0.82)),
                );
                let bevel = docs_add(&mut app.graph, "bevel", NodeKind::PolyBevel, [440.0, 0.0]);
                docs_set(&mut app.graph, bevel, 0, Value::Float(0.025));
                docs_set(&mut app.graph, bevel, 2, Value::Int(2));
                let cut = docs_add(&mut app.graph, "cut", NodeKind::PolyCut, [660.0, 0.0]);
                docs_set(&mut app.graph, cut, 0, Value::Float(0.42));
                docs_set(&mut app.graph, cut, 1, Value::Enum(1));
                docs_connect(&mut app.graph, base, extrude);
                docs_connect(&mut app.graph, extrude, bevel);
                docs_connect(&mut app.graph, bevel, cut);
                app.graph.set_display(Some(cut));
                app.selected = Some(cut);
                None
            }
            "uv-tools" | "uv-distortion" => {
                // Box and Sphere merged: UvAutoSeam writes the persistent
                // `seams` edge group, UvUnwrap builds island UVs and UvLayout
                // packs them with padding. The UvView pane shows islands or
                // the distortion heat map.
                let base = docs_add(&mut app.graph, "box", NodeKind::Box, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    base,
                    0,
                    Value::Vec3(glam::Vec3::splat(0.85)),
                );
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 210.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(0.55));
                docs_set(&mut app.graph, ball, 1, Value::Int(24));
                let place = docs_add(&mut app.graph, "place", NodeKind::Transform, [200.0, 210.0]);
                docs_set(
                    &mut app.graph,
                    place,
                    0,
                    Value::Vec3(glam::Vec3::new(1.1, 0.0, 0.0)),
                );
                docs_connect(&mut app.graph, ball, place);
                let merge = docs_add(&mut app.graph, "merge", NodeKind::Merge, [200.0, 0.0]);
                docs_connect(&mut app.graph, base, merge);
                app.graph.connect(place, merge, 1);
                let seams = docs_add(&mut app.graph, "seams", NodeKind::UvAutoSeam, [400.0, 0.0]);
                docs_set(&mut app.graph, seams, 0, Value::Float(60.0));
                docs_set(&mut app.graph, seams, 1, Value::Text("seams".to_string()));
                let unwrap = docs_add(&mut app.graph, "unwrap", NodeKind::UvUnwrap, [600.0, 0.0]);
                docs_set(&mut app.graph, unwrap, 1, Value::Text("seams".to_string()));
                docs_set(&mut app.graph, unwrap, 2, Value::Enum(1));
                let layout = docs_add(&mut app.graph, "layout", NodeKind::UvLayout, [800.0, 0.0]);
                docs_set(&mut app.graph, layout, 0, Value::Float(0.02));
                docs_set(&mut app.graph, layout, 1, Value::Text("uv".to_string()));
                docs_set(&mut app.graph, layout, 2, Value::Text("seams".to_string()));
                docs_connect(&mut app.graph, merge, seams);
                docs_connect(&mut app.graph, seams, unwrap);
                docs_connect(&mut app.graph, unwrap, layout);
                app.graph.set_display(Some(layout));
                app.selected = Some(layout);
                Some(Pane::UvView)
            }
            "attribute-ops" => {
                // Grid -> Attribute Noise (height) -> Attribute Rename -> a
                // second noise (height_bias) -> wildcard Rename -> Swap ->
                // Combine -> regex Remap -> Delete. Geometry Detail lists the
                // surviving attributes and the selected Attribute Remap shows
                // its regex and range parameters.
                let base = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    base,
                    0,
                    Value::Vec3(glam::Vec3::new(2.4, 0.0, 2.4)),
                );
                docs_set(&mut app.graph, base, 1, Value::Int(12));
                let noise = docs_add(
                    &mut app.graph,
                    "noise_height",
                    NodeKind::AttributeNoise,
                    [200.0, 0.0],
                );
                docs_set(&mut app.graph, noise, 0, Value::Text("height".to_string()));
                docs_set(&mut app.graph, noise, 1, Value::Float(0.6));
                docs_set(&mut app.graph, noise, 2, Value::Float(1.6));
                docs_set(&mut app.graph, noise, 3, Value::Int(5));
                let rename = docs_add(
                    &mut app.graph,
                    "rename_height",
                    NodeKind::AttributeRename,
                    [400.0, 0.0],
                );
                docs_set(&mut app.graph, rename, 0, Value::Text("height".to_string()));
                docs_set(
                    &mut app.graph,
                    rename,
                    1,
                    Value::Text("elev_height".to_string()),
                );
                let bias = docs_add(
                    &mut app.graph,
                    "noise_bias",
                    NodeKind::AttributeNoise,
                    [600.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    bias,
                    0,
                    Value::Text("height_bias".to_string()),
                );
                docs_set(&mut app.graph, bias, 1, Value::Float(0.35));
                docs_set(&mut app.graph, bias, 2, Value::Float(2.2));
                docs_set(&mut app.graph, bias, 3, Value::Int(9));
                let pattern = docs_add(
                    &mut app.graph,
                    "wildcard_rename",
                    NodeKind::AttributeRename,
                    [800.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    pattern,
                    0,
                    Value::Text("height*".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    pattern,
                    1,
                    Value::Text("elev_*".to_string()),
                );
                let swap = docs_add(
                    &mut app.graph,
                    "swap",
                    NodeKind::AttributeSwap,
                    [1000.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    swap,
                    2,
                    Value::Text("elev_height".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    swap,
                    3,
                    Value::Text("elev_height_bias".to_string()),
                );
                let combine = docs_add(
                    &mut app.graph,
                    "combine",
                    NodeKind::AttributeCombine,
                    [1200.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    combine,
                    2,
                    Value::Text("elev_total".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    combine,
                    3,
                    Value::Text("elev_height elev_height_bias".to_string()),
                );
                docs_set(&mut app.graph, combine, 4, Value::Enum(1));
                let remap = docs_add(
                    &mut app.graph,
                    "remap",
                    NodeKind::AttributeRemap,
                    [1400.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    remap,
                    2,
                    Value::Text("(elev)(_.*)".to_string()),
                );
                docs_set(&mut app.graph, remap, 3, Value::Text("$1$2_v2".to_string()));
                docs_set(&mut app.graph, remap, 4, Value::Float(0.0));
                docs_set(&mut app.graph, remap, 5, Value::Float(1.0));
                docs_set(&mut app.graph, remap, 6, Value::Float(0.0));
                docs_set(&mut app.graph, remap, 7, Value::Float(10.0));
                let delete = docs_add(
                    &mut app.graph,
                    "clean_up",
                    NodeKind::AttributeDelete,
                    [1600.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    delete,
                    0,
                    Value::Text("^elev_*".to_string()),
                );
                docs_set(&mut app.graph, delete, 4, Value::Bool(true));
                docs_connect(&mut app.graph, base, noise);
                docs_connect(&mut app.graph, noise, rename);
                docs_connect(&mut app.graph, rename, bias);
                docs_connect(&mut app.graph, bias, pattern);
                docs_connect(&mut app.graph, pattern, swap);
                docs_connect(&mut app.graph, swap, combine);
                docs_connect(&mut app.graph, combine, remap);
                docs_connect(&mut app.graph, remap, delete);
                app.graph.set_display(Some(delete));
                app.selected = Some(remap);
                app.spreadsheet_mode = SpreadsheetMode::Detail;
                Some(Pane::GeometrySpreadsheet)
            }
            "uv-unwrap" => {
                // Box -> UV Project (Box) on the left, Sphere -> UV Unwrap
                // (Geodesic sphere) on the right, both merged and packed by
                // UV Layout with even texel density. The selected UV Unwrap
                // shows the geodesic method; the UV pane shows both islands.
                let base = docs_add(&mut app.graph, "box", NodeKind::Box, [0.0, 0.0]);
                docs_set(&mut app.graph, base, 0, Value::Vec3(glam::Vec3::splat(0.9)));
                let project = docs_add(
                    &mut app.graph,
                    "box_project",
                    NodeKind::UvProject,
                    [200.0, 0.0],
                );
                docs_set(&mut app.graph, project, 1, Value::Enum(4));
                let place_box = docs_add(
                    &mut app.graph,
                    "place_box",
                    NodeKind::Transform,
                    [400.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    place_box,
                    0,
                    Value::Vec3(glam::Vec3::new(-0.8, 0.2, 0.0)),
                );
                let ball = docs_add(&mut app.graph, "sphere", NodeKind::Sphere, [0.0, 210.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(0.62));
                docs_set(&mut app.graph, ball, 1, Value::Int(20));
                let unwrap = docs_add(&mut app.graph, "unwrap", NodeKind::UvUnwrap, [200.0, 210.0]);
                docs_set(&mut app.graph, unwrap, 2, Value::Enum(3));
                let place_ball = docs_add(
                    &mut app.graph,
                    "place_sphere",
                    NodeKind::Transform,
                    [400.0, 210.0],
                );
                docs_set(
                    &mut app.graph,
                    place_ball,
                    0,
                    Value::Vec3(glam::Vec3::new(0.8, 0.2, 0.0)),
                );
                let merge = docs_add(&mut app.graph, "merge", NodeKind::Merge, [600.0, 70.0]);
                let layout = docs_add(&mut app.graph, "layout", NodeKind::UvLayout, [800.0, 70.0]);
                docs_set(&mut app.graph, layout, 0, Value::Float(0.02));
                docs_connect(&mut app.graph, base, project);
                docs_connect(&mut app.graph, project, place_box);
                docs_connect(&mut app.graph, place_box, merge);
                docs_connect(&mut app.graph, ball, unwrap);
                docs_connect(&mut app.graph, unwrap, place_ball);
                app.graph.connect(place_ball, merge, 1);
                docs_connect(&mut app.graph, merge, layout);
                app.graph.set_display(Some(layout));
                app.selected = Some(unwrap);
                Some(Pane::UvView)
            }
            "uv-noise" => {
                // Box -> UV Project (Box) -> UV Noise (Perlin, amplitude 0.035,
                // frequency 3). The UV pane shows the six islands moved inside
                // their cells without leaving the layout.
                let base = docs_add(&mut app.graph, "box", NodeKind::Box, [0.0, 0.0]);
                docs_set(&mut app.graph, base, 0, Value::Vec3(glam::Vec3::ONE));
                let project = docs_add(
                    &mut app.graph,
                    "box_project",
                    NodeKind::UvProject,
                    [200.0, 0.0],
                );
                docs_set(&mut app.graph, project, 1, Value::Enum(4));
                let noise = docs_add(&mut app.graph, "uv_noise", NodeKind::UvNoise, [400.0, 0.0]);
                docs_set(&mut app.graph, noise, 1, Value::Enum(0));
                docs_set(&mut app.graph, noise, 2, Value::Float(0.035));
                docs_set(&mut app.graph, noise, 3, Value::Float(3.0));
                docs_set(&mut app.graph, noise, 4, Value::Int(3));
                docs_connect(&mut app.graph, base, project);
                docs_connect(&mut app.graph, project, noise);
                app.graph.set_display(Some(noise));
                app.selected = Some(noise);
                Some(Pane::UvView)
            }
            "udim" => {
                // Box -> UV Project (Box) -> UDIM Tiles 2 x 1. The UV pane
                // draws the 1001/1002 tile grid with the selected tile framed,
                // and the Scene View badge shows the same active tile.
                let base = docs_add(&mut app.graph, "box", NodeKind::Box, [0.0, 0.0]);
                docs_set(&mut app.graph, base, 0, Value::Vec3(glam::Vec3::splat(0.9)));
                let project = docs_add(
                    &mut app.graph,
                    "box_project",
                    NodeKind::UvProject,
                    [200.0, 0.0],
                );
                docs_set(&mut app.graph, project, 1, Value::Enum(4));
                let tiles = docs_add(&mut app.graph, "udim", NodeKind::UdimTiles, [400.0, 0.0]);
                docs_set(&mut app.graph, tiles, 2, Value::Int(2));
                docs_set(&mut app.graph, tiles, 3, Value::Int(1));
                docs_set(&mut app.graph, tiles, 4, Value::Float(0.02));
                docs_connect(&mut app.graph, base, project);
                docs_connect(&mut app.graph, project, tiles);
                app.graph.set_display(Some(tiles));
                app.selected = Some(tiles);
                Some(Pane::UvView)
            }
            "uv-bake" => {
                // Box -> UV Project (Box) -> UV Bake at 512 with a VEX Surface
                // material from the scene's MatNetwork. The Scene View paints
                // the baked texture on the model and the Parameters pane shows
                // the bake progress line and result summary.
                let base = docs_add(&mut app.graph, "box", NodeKind::Box, [0.0, 0.0]);
                docs_set(&mut app.graph, base, 0, Value::Vec3(glam::Vec3::splat(1.0)));
                let project = docs_add(
                    &mut app.graph,
                    "box_project",
                    NodeKind::UvProject,
                    [200.0, 0.0],
                );
                docs_set(&mut app.graph, project, 1, Value::Enum(4));
                let surface = docs_add(
                    &mut app.graph,
                    "surface",
                    NodeKind::MatNetwork,
                    [420.0, 200.0],
                );
                docs_set(&mut app.graph, surface, 2, Value::Enum(1));
                docs_set(
                    &mut app.graph,
                    surface,
                    3,
                    Value::Text(
                        "float bands = 0.5 + 0.5 * sin(@uv.x * 18.0 + @uv.y * 9.0);\n@Cd = { 0.55 - 0.40 * bands, 0.38 + 0.42 * bands, 0.30 + 0.35 * @uv.y };"
                            .to_string(),
                    ),
                );
                let bake = docs_add(&mut app.graph, "bake", NodeKind::UvBake, [420.0, 0.0]);
                docs_set(&mut app.graph, bake, 2, Value::Enum(1));
                docs_set(&mut app.graph, bake, 3, Value::Int(4));
                docs_connect(&mut app.graph, base, project);
                docs_connect(&mut app.graph, project, bake);
                app.graph.set_display(Some(bake));
                app.selected = Some(bake);
                None
            }
            "poly-edit" => {
                // PolyDraw -> PolyExpand2D -> PolyFrame on the left, Grid ->
                // PolyFill and PolyPath branches, and two drawn rails knitted
                // by PolyKnit on the right; the selected PolyKnit shows its
                // parameters and the Scene View merges both results.
                let draw = docs_add(&mut app.graph, "draw", NodeKind::PolyDraw, [0.0, -80.0]);
                docs_set(
                    &mut app.graph,
                    draw,
                    2,
                    Value::Text(
                        "-2.6, -0.6; -1.4, -0.8; -1.2, 0.5; -1.9, 0.9; -2.6, 0.4".to_string(),
                    ),
                );
                let expand = docs_add(
                    &mut app.graph,
                    "expand",
                    NodeKind::PolyExpand2D,
                    [210.0, -80.0],
                );
                docs_set(&mut app.graph, expand, 1, Value::Float(0.16));
                docs_set(&mut app.graph, expand, 5, Value::Text("border".to_string()));
                let frame = docs_add(&mut app.graph, "frame", NodeKind::PolyFrame, [420.0, -80.0]);
                docs_connect(&mut app.graph, draw, expand);
                docs_connect(&mut app.graph, expand, frame);

                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 90.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(1.7, 0.0, 1.7)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(3));
                let fill = docs_add(&mut app.graph, "fill", NodeKind::PolyFill, [210.0, 90.0]);
                docs_connect(&mut app.graph, grid, fill);
                let path = docs_add(&mut app.graph, "path", NodeKind::PolyPath, [210.0, 250.0]);
                docs_connect(&mut app.graph, grid, path);

                let rail_a = docs_add(&mut app.graph, "rail_a", NodeKind::PolyDraw, [0.0, 440.0]);
                docs_set(
                    &mut app.graph,
                    rail_a,
                    2,
                    Value::Text("0.4, -0.9; 1.0, 0.1; 1.6, -0.1; 2.5, -0.9".to_string()),
                );
                docs_set(&mut app.graph, rail_a, 3, Value::Bool(false));
                docs_set(&mut app.graph, rail_a, 4, Value::Bool(false));
                docs_set(&mut app.graph, rail_a, 6, Value::Text(String::new()));
                let rail_b = docs_add(&mut app.graph, "rail_b", NodeKind::PolyDraw, [0.0, 580.0]);
                docs_set(&mut app.graph, rail_b, 1, Value::Float(0.55));
                docs_set(
                    &mut app.graph,
                    rail_b,
                    2,
                    Value::Text("0.4, -0.25; 1.0, 0.75; 1.6, 0.55; 2.5, -0.25".to_string()),
                );
                docs_set(&mut app.graph, rail_b, 3, Value::Bool(false));
                docs_set(&mut app.graph, rail_b, 4, Value::Bool(false));
                docs_set(&mut app.graph, rail_b, 6, Value::Text(String::new()));
                let rails = docs_add(&mut app.graph, "rails", NodeKind::Merge, [210.0, 500.0]);
                docs_connect(&mut app.graph, rail_a, rails);
                app.graph.connect(rail_b, rails, 1);
                let knit = docs_add(&mut app.graph, "knit", NodeKind::PolyKnit, [420.0, 500.0]);
                docs_set(&mut app.graph, knit, 3, Value::Int(2));
                docs_connect(&mut app.graph, rails, knit);

                let result = docs_add(&mut app.graph, "result", NodeKind::Merge, [650.0, 160.0]);
                docs_set(&mut app.graph, result, 0, Value::Int(2));
                docs_connect(&mut app.graph, frame, result);
                app.graph.connect(knit, result, 1);
                app.graph.set_display(Some(result));
                app.selected = Some(knit);
                None
            }
            "uv-sets" => {
                // Box -> UV Project (Box) -> UV Texture (uv and uv2) ->
                // Texture Border -> Material Assign. The UV View's set picker
                // switches between uv and uv2 and the border strip grows past
                // the 0..1 tile.
                let base = docs_add(&mut app.graph, "box", NodeKind::Box, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    base,
                    0,
                    Value::Vec3(glam::Vec3::new(1.2, 1.2, 1.2)),
                );
                let project = docs_add(
                    &mut app.graph,
                    "box_project",
                    NodeKind::UvProject,
                    [200.0, 0.0],
                );
                docs_set(&mut app.graph, project, 1, Value::Enum(4));
                let sets = docs_add(&mut app.graph, "uv_sets", NodeKind::UvTexture, [400.0, 0.0]);
                docs_set(&mut app.graph, sets, 1, Value::Float(0.8));
                let border = docs_add(
                    &mut app.graph,
                    "border",
                    NodeKind::TextureBorder,
                    [600.0, 0.0],
                );
                docs_set(&mut app.graph, border, 1, Value::Float(0.08));
                docs_set(&mut app.graph, border, 2, Value::Int(2));
                let assign = docs_add(
                    &mut app.graph,
                    "assign",
                    NodeKind::MaterialAssign,
                    [800.0, 0.0],
                );
                docs_set(&mut app.graph, assign, 1, Value::Text("wood".to_string()));
                docs_set(
                    &mut app.graph,
                    assign,
                    2,
                    Value::Text("wood.png".to_string()),
                );
                docs_set(&mut app.graph, assign, 3, Value::Text("uv2".to_string()));
                docs_connect(&mut app.graph, base, project);
                docs_connect(&mut app.graph, project, sets);
                docs_connect(&mut app.graph, sets, border);
                docs_connect(&mut app.graph, border, assign);
                app.graph.set_display(Some(assign));
                app.selected = Some(border);
                Some(Pane::UvView)
            }
            "vex-gaps" => {
                // Grid -> Attribute Wrangle whose snippet declares a struct with
                // a method, calls it to lift the surface and writes the height
                // to a point attribute. The selected node shows the snippet.
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(3.2, 0.0, 3.2)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(28));
                let wrangle = docs_add(
                    &mut app.graph,
                    "struct_methods",
                    NodeKind::AttributeWrangle,
                    [230.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    wrangle,
                    0,
                    Value::Text(
                        "struct Wave { float amp; float height(vector p) { return amp * sin(p.x * 2.2) * cos(p.z * 2.2); } }\nWave w = Wave(0.28);\n@P.y += w.height(@P);\n@lift = w.height(@P);\n"
                            .to_string(),
                    ),
                );
                docs_connect(&mut app.graph, grid, wrangle);
                app.graph.set_display(Some(wrangle));
                app.selected = Some(wrangle);
                None
            }
            "groups" => {
                // Grid -> Group Create (point) -> Group Create (prim) ->
                // Group Expand -> Group Shrink -> Group Promote -> Group
                // Create (edge) -> Group Create (vertex). The Scene View's
                // group visualisation toggle is on so all four classes draw
                // with their legend.
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(2.6, 0.0, 2.6)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(3));
                let corners = docs_add(
                    &mut app.graph,
                    "corners",
                    NodeKind::GroupCreate,
                    [190.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    corners,
                    0,
                    Value::Text("corners".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    corners,
                    1,
                    Value::Text("0 3 12 15".to_string()),
                );
                let quads = docs_add(
                    &mut app.graph,
                    "centre_quads",
                    NodeKind::GroupCreate,
                    [380.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    quads,
                    0,
                    Value::Text("centre_quads".to_string()),
                );
                docs_set(&mut app.graph, quads, 1, Value::Text("0-1".to_string()));
                docs_set(&mut app.graph, quads, 2, Value::Enum(1));
                let expand = docs_add(
                    &mut app.graph,
                    "expand",
                    NodeKind::GroupExpand,
                    [570.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    expand,
                    0,
                    Value::Text("centre_quads".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    expand,
                    1,
                    Value::Text("grown_quads".to_string()),
                );
                let shrink = docs_add(
                    &mut app.graph,
                    "shrink",
                    NodeKind::GroupShrink,
                    [760.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    shrink,
                    0,
                    Value::Text("grown_quads".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    shrink,
                    1,
                    Value::Text("core_quads".to_string()),
                );
                let promote = docs_add(
                    &mut app.graph,
                    "promote",
                    NodeKind::GroupPromote,
                    [950.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    promote,
                    0,
                    Value::Text("centre_quads".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    promote,
                    1,
                    Value::Text("quad_points".to_string()),
                );
                let edges = docs_add(
                    &mut app.graph,
                    "edge_ring",
                    NodeKind::GroupCreate,
                    [190.0, 190.0],
                );
                docs_set(
                    &mut app.graph,
                    edges,
                    0,
                    Value::Text("edge_ring".to_string()),
                );
                docs_set(&mut app.graph, edges, 1, Value::Text("0-7".to_string()));
                docs_set(&mut app.graph, edges, 2, Value::Enum(3));
                let verts = docs_add(
                    &mut app.graph,
                    "vertex_fan",
                    NodeKind::GroupCreate,
                    [380.0, 190.0],
                );
                docs_set(
                    &mut app.graph,
                    verts,
                    0,
                    Value::Text("vertex_fan".to_string()),
                );
                docs_set(&mut app.graph, verts, 1, Value::Text("0-7".to_string()));
                docs_set(&mut app.graph, verts, 2, Value::Enum(2));
                for (source, dest) in [
                    (grid, corners),
                    (corners, quads),
                    (quads, expand),
                    (expand, shrink),
                    (shrink, promote),
                    (promote, edges),
                    (edges, verts),
                ] {
                    docs_connect(&mut app.graph, source, dest);
                }
                app.graph.set_display(Some(verts));
                app.selected = Some(expand);
                app.viewport.show_groups = true;
                None
            }
            "attribute-tools" => {
                // Two grids with planar UVs: the second one carries height_b,
                // which Attribute Transfer by UV interpolates onto the first,
                // then an animated Attribute Expression writes height, Attribute
                // Composite adds height_b and Attribute Fade shapes energy along
                // X with a ramp. Attribute Frame Offset reads energy back six
                // frames on the same geometry and Attribute Visualise colours
                // it. The selected Attribute Fade node shows its ramp editor.
                let grid_a = docs_add(&mut app.graph, "grid_a", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid_a,
                    0,
                    Value::Vec3(glam::Vec3::new(2.4, 0.0, 2.4)),
                );
                docs_set(&mut app.graph, grid_a, 1, Value::Int(8));
                let uv_a = docs_add(&mut app.graph, "uv_a", NodeKind::UvProject, [175.0, 0.0]);
                let grid_b = docs_add(&mut app.graph, "grid_b", NodeKind::Grid, [0.0, 130.0]);
                docs_set(
                    &mut app.graph,
                    grid_b,
                    0,
                    Value::Vec3(glam::Vec3::new(2.4, 0.0, 2.4)),
                );
                docs_set(&mut app.graph, grid_b, 1, Value::Int(8));
                let uv_b = docs_add(&mut app.graph, "uv_b", NodeKind::UvProject, [175.0, 130.0]);
                let noise_b = docs_add(
                    &mut app.graph,
                    "noise_b",
                    NodeKind::AttributeNoise,
                    [350.0, 130.0],
                );
                docs_set(
                    &mut app.graph,
                    noise_b,
                    0,
                    Value::Text("height_b".to_string()),
                );
                docs_set(&mut app.graph, noise_b, 1, Value::Float(0.9));
                docs_set(&mut app.graph, noise_b, 2, Value::Float(1.6));
                docs_set(&mut app.graph, noise_b, 3, Value::Int(5));
                let transfer = docs_add(
                    &mut app.graph,
                    "transfer_uv",
                    NodeKind::AttributeTransferByUV,
                    [525.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    transfer,
                    0,
                    Value::Text("height_b".to_string()),
                );
                let anim = docs_add(
                    &mut app.graph,
                    "frame_wave",
                    NodeKind::AttributeExpression,
                    [700.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    anim,
                    0,
                    Value::Text(
                        "float wave = 0.5 + 0.5 * sin(@uv.x * 6.2831853 + @Frame * 0.11);\nf@height = @uv.y * 0.8 + @Frame * 0.04 + wave;"
                            .to_string(),
                    ),
                );
                let composite = docs_add(
                    &mut app.graph,
                    "composite",
                    NodeKind::AttributeComposite,
                    [875.0, 0.0],
                );
                docs_set(&mut app.graph, composite, 0, Value::Enum(0));
                docs_set(
                    &mut app.graph,
                    composite,
                    1,
                    Value::Text("height".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    composite,
                    2,
                    Value::Text("height_b".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    composite,
                    4,
                    Value::Text("energy".to_string()),
                );
                let fade = docs_add(
                    &mut app.graph,
                    "fade",
                    NodeKind::AttributeFade,
                    [1050.0, 0.0],
                );
                docs_set(&mut app.graph, fade, 0, Value::Text("energy".to_string()));
                docs_set(&mut app.graph, fade, 7, Value::Enum(0));
                docs_set(&mut app.graph, fade, 9, Value::Float(-1.2));
                docs_set(&mut app.graph, fade, 10, Value::Float(1.2));
                docs_set(
                    &mut app.graph,
                    fade,
                    11,
                    Value::Ramp(vec![(0.0, 0.0), (0.35, 0.85), (1.0, 1.0)]),
                );
                docs_set(&mut app.graph, fade, 12, Value::Text("energy".to_string()));
                let offset = docs_add(
                    &mut app.graph,
                    "frame_offset",
                    NodeKind::AttributeFrameOffset,
                    [1225.0, 0.0],
                );
                docs_set(&mut app.graph, offset, 0, Value::Text("energy".to_string()));
                docs_set(&mut app.graph, offset, 2, Value::Float(-6.0));
                docs_set(&mut app.graph, offset, 4, Value::Int(1));
                docs_set(&mut app.graph, offset, 5, Value::Int(48));
                docs_set(&mut app.graph, offset, 6, Value::Text("energy".to_string()));
                let visualise = docs_add(
                    &mut app.graph,
                    "visualise",
                    NodeKind::AttributeVisualise,
                    [1400.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    visualise,
                    0,
                    Value::Text("energy".to_string()),
                );
                docs_connect(&mut app.graph, grid_a, uv_a);
                docs_connect(&mut app.graph, grid_b, uv_b);
                docs_connect(&mut app.graph, uv_b, noise_b);
                docs_connect(&mut app.graph, uv_a, transfer);
                app.graph.connect(noise_b, transfer, 1);
                docs_connect(&mut app.graph, transfer, anim);
                docs_connect(&mut app.graph, anim, composite);
                app.graph.connect(noise_b, composite, 1);
                docs_connect(&mut app.graph, composite, fade);
                docs_connect(&mut app.graph, fade, offset);
                docs_connect(&mut app.graph, offset, visualise);
                app.graph.set_display(Some(visualise));
                app.selected = Some(fade);
                None
            }
            "attributes" => {
                // Sphere -> Attribute Noise on height -> Attribute Visualise
                // (Heat ramp, auto range). The viewport colours the mesh and
                // the legend reads height 0..max.
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 0.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(1.1));
                docs_set(&mut app.graph, ball, 1, Value::Int(32));
                let noise = docs_add(
                    &mut app.graph,
                    "noise",
                    NodeKind::AttributeNoise,
                    [220.0, 0.0],
                );
                docs_set(&mut app.graph, noise, 1, Value::Float(1.4));
                docs_set(&mut app.graph, noise, 2, Value::Float(1.8));
                docs_set(&mut app.graph, noise, 3, Value::Int(7));
                let vis = docs_add(
                    &mut app.graph,
                    "visualise",
                    NodeKind::AttributeVisualise,
                    [440.0, 0.0],
                );
                docs_set(&mut app.graph, vis, 0, Value::Text("height".to_string()));
                docs_connect(&mut app.graph, ball, noise);
                docs_connect(&mut app.graph, noise, vis);
                app.graph.set_display(Some(vis));
                app.selected = Some(vis);
                None
            }
            "data-depth" => {
                // Grid -> Attribute Expression (chramp, string, array and
                // dictionary columns) -> Attribute Cast to integer. The
                // selected Attribute Expression shows its ramp editor.
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(2.6, 0.0, 2.6)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(5));
                let expr = docs_add(
                    &mut app.graph,
                    "surface_vex",
                    NodeKind::AttributeExpression,
                    [210.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    expr,
                    0,
                    Value::Text(
                        "float t = chramp(clamp((@P.x + 1.3) / 2.6, 0.0, 1.0));\n@height = t;\n@P.y = t * 0.9;\n@Cd = {t, 0.35 + 0.4 * t, 1.0 - 0.7 * t};\ns@label = sprintf(\"p%d\", @ptnum);\nf[]@weights = { t, 1.0 - t };\nd@info = {\"n\": @ptnum};"
                            .to_string(),
                    ),
                );
                docs_set(
                    &mut app.graph,
                    expr,
                    3,
                    Value::Ramp(vec![(0.0, 0.0), (0.45, 0.3), (1.0, 1.0)]),
                );
                let cast = docs_add(
                    &mut app.graph,
                    "height_int",
                    NodeKind::AttributeCast,
                    [430.0, 0.0],
                );
                docs_set(&mut app.graph, cast, 0, Value::Text("height".to_string()));
                docs_set(&mut app.graph, cast, 1, Value::Text("height_i".to_string()));
                docs_set(&mut app.graph, cast, 2, Value::Enum(2));
                docs_connect(&mut app.graph, grid, expr);
                docs_connect(&mut app.graph, expr, cast);
                app.graph.set_display(Some(cast));
                app.selected = Some(expr);
                None
            }
            "group-expr" => {
                // Grid -> point Group Expression -> primitive string
                // Attribute Expression -> two primitive Group Expressions.
                // The Primitives spreadsheet shows the coloured group columns
                // and the typed string column.
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(2.4, 0.0, 2.4)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(4));
                let warm = docs_add(
                    &mut app.graph,
                    "warm_points",
                    NodeKind::GroupExpression,
                    [190.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    warm,
                    0,
                    Value::Text("warm_points".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    warm,
                    1,
                    Value::Text("@P.x > 0.0".to_string()),
                );
                let tag = docs_add(
                    &mut app.graph,
                    "quad_tags",
                    NodeKind::AttributeExpression,
                    [380.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    tag,
                    0,
                    Value::Text(
                        "s@tag = sprintf(\"quad%d\", @primnum);\nf@rank = @primnum * 0.25;"
                            .to_string(),
                    ),
                );
                docs_set(&mut app.graph, tag, 1, Value::Enum(1));
                let checker = docs_add(
                    &mut app.graph,
                    "checker",
                    NodeKind::GroupExpression,
                    [570.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    checker,
                    0,
                    Value::Text("checker".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    checker,
                    1,
                    Value::Text("@primnum % 2 == 0".to_string()),
                );
                docs_set(&mut app.graph, checker, 2, Value::Enum(1));
                let left = docs_add(
                    &mut app.graph,
                    "left_half",
                    NodeKind::GroupExpression,
                    [760.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    left,
                    0,
                    Value::Text("left_half".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    left,
                    1,
                    Value::Text("@P.x < 0.0".to_string()),
                );
                docs_set(&mut app.graph, left, 2, Value::Enum(1));
                for (source, dest) in [(grid, warm), (warm, tag), (tag, checker), (checker, left)] {
                    docs_connect(&mut app.graph, source, dest);
                }
                app.graph.set_display(Some(left));
                app.selected = Some(left);
                app.spreadsheet_mode = SpreadsheetMode::Primitives;
                Some(Pane::GeometrySpreadsheet)
            }
            "loops" => {
                // Grid -> For-Each (Iterations, Merge Results) with a child
                // Transform that lifts each copy. The For-Each is selected so
                // its loop settings are visible beside the merged result.
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(1.8, 0.0, 1.8)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(2));
                let foreach = docs_add(
                    &mut app.graph,
                    "stack_loop",
                    NodeKind::ForEach,
                    [220.0, 0.0],
                );
                docs_set(&mut app.graph, foreach, 0, Value::Enum(3));
                docs_set(&mut app.graph, foreach, 2, Value::Bool(true));
                docs_set(&mut app.graph, foreach, 3, Value::Int(3));
                if let Some(child) = app.graph.subnet_mut(foreach) {
                    let input = child
                        .g
                        .node_indices()
                        .find(|id| {
                            child
                                .node(*id)
                                .is_some_and(|node| node.kind == NodeKind::SubnetInput)
                        })
                        .expect("For-Each child input");
                    let lift = child.add_node(NodeKind::AttributeExpression, [190.0, 0.0]);
                    if let Some(node) = child.node_mut(lift) {
                        node.title = "spread".to_string();
                        // Each iteration reads the loop's @iteration attribute
                        // and moves its copy sideways, so Merge Results shows
                        // three distinct tiles.
                        node.params.0[0] = Value::Text("@P.x += @iteration * 1.9;".to_string());
                    }
                    child.touch(lift);
                    child.connect(input, lift, 0);
                    child.set_display(Some(lift));
                }
                docs_connect(&mut app.graph, grid, foreach);
                app.graph.set_display(Some(foreach));
                app.selected = Some(foreach);
                None
            }
            "data-flow" => {
                // Grid and Sphere -> Transform -> Null -> Blend -> Time Shift
                // -> Cache -> Switch -> Null. The selected Blend shows its Mix
                // and attribute settings.
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(1.6, 0.0, 1.6)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(3));
                let ball = docs_add(&mut app.graph, "tile", NodeKind::Grid, [0.0, 190.0]);
                docs_set(
                    &mut app.graph,
                    ball,
                    0,
                    Value::Vec3(glam::Vec3::new(1.2, 0.0, 1.2)),
                );
                docs_set(&mut app.graph, ball, 1, Value::Int(3));
                let move_a = docs_add(&mut app.graph, "move_a", NodeKind::Transform, [190.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    move_a,
                    0,
                    Value::Vec3(glam::Vec3::new(-0.8, 0.0, 0.0)),
                );
                let move_b = docs_add(
                    &mut app.graph,
                    "move_b",
                    NodeKind::Transform,
                    [190.0, 190.0],
                );
                docs_set(
                    &mut app.graph,
                    move_b,
                    0,
                    Value::Vec3(glam::Vec3::new(0.35, 0.7, 0.25)),
                );
                docs_set(
                    &mut app.graph,
                    move_b,
                    1,
                    Value::Vec3(glam::Vec3::new(0.0, 35.0, 0.0)),
                );
                let null_a = docs_add(&mut app.graph, "plate_a", NodeKind::Null, [380.0, 0.0]);
                let null_b = docs_add(&mut app.graph, "ball_b", NodeKind::Null, [380.0, 190.0]);
                let blend = docs_add(&mut app.graph, "morph", NodeKind::Blend, [570.0, 95.0]);
                docs_set(&mut app.graph, blend, 0, Value::Float(0.5));
                let shift = docs_add(&mut app.graph, "echo", NodeKind::TimeShift, [760.0, 95.0]);
                docs_set(&mut app.graph, shift, 1, Value::Float(-1.0));
                let cache = docs_add(&mut app.graph, "hold", NodeKind::Cache, [950.0, 95.0]);
                let switch = docs_add(&mut app.graph, "pick", NodeKind::Switch, [1140.0, 95.0]);
                docs_set(&mut app.graph, switch, 0, Value::Int(1));
                let out = docs_add(&mut app.graph, "out", NodeKind::Null, [1330.0, 95.0]);
                for (source, dest, slot) in [
                    (grid, move_a, 0),
                    (ball, move_b, 0),
                    (move_a, null_a, 0),
                    (move_b, null_b, 0),
                    (null_a, blend, 0),
                    (null_b, blend, 1),
                    (blend, shift, 0),
                    (shift, cache, 0),
                    (cache, switch, 0),
                    (switch, out, 0),
                ] {
                    app.graph.connect(source, dest, slot);
                }
                app.graph.set_display(Some(out));
                app.selected = Some(blend);
                None
            }
            "help-recipes" => {
                // Grid and Box -> Blend, with the Parameters pane shown on its
                // own: presets, operator help and searchable parameter docs.
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(1.6, 0.0, 1.6)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(3));
                let block = docs_add(&mut app.graph, "tile", NodeKind::Grid, [0.0, 150.0]);
                docs_set(
                    &mut app.graph,
                    block,
                    0,
                    Value::Vec3(glam::Vec3::new(1.2, 0.0, 1.2)),
                );
                docs_set(&mut app.graph, block, 1, Value::Int(3));
                let blend = docs_add(&mut app.graph, "morph", NodeKind::Blend, [220.0, 75.0]);
                docs_connect(&mut app.graph, grid, blend);
                app.graph.connect(block, blend, 1);
                app.graph.set_display(Some(blend));
                app.selected = Some(blend);
                Some(Pane::Parameters)
            }
            "cvex-fur" => {
                // A sphere covered with ribbon hair guides. A Fur CVEX node
                // bends every guide with a sine of @curveu and tapers it with
                // @furscale. The selected node shows its parameters and
                // snippet status line.
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 0.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(0.55));
                docs_set(&mut app.graph, ball, 1, Value::Int(24));
                let groom = docs_add(&mut app.graph, "hair", NodeKind::Hair, [250.0, 0.0]);
                docs_set(&mut app.graph, groom, 0, Value::Int(240));
                docs_set(&mut app.graph, groom, 1, Value::Int(6));
                docs_set(&mut app.graph, groom, 2, Value::Float(0.5));
                docs_set(&mut app.graph, groom, 3, Value::Float(0.22));
                docs_set(&mut app.graph, groom, 4, Value::Float(0.03));
                docs_set(&mut app.graph, groom, 5, Value::Float(0.008));
                docs_set(&mut app.graph, groom, 6, Value::Int(2));
                let fur = docs_add(&mut app.graph, "fur_cvex", NodeKind::CvexFur, [500.0, 0.0]);
                docs_connect(&mut app.graph, ball, groom);
                docs_connect(&mut app.graph, groom, fur);
                app.graph.set_display(Some(fur));
                app.selected = Some(fur);
                None
            }
            "sop" => {
                // A dense box, twisted and painted, with the paint node selected.
                let block = docs_add(&mut app.graph, "block", NodeKind::Box, [0.0, 0.0]);
                docs_set(&mut app.graph, block, 1, Value::Int(32));
                let twist = docs_add(&mut app.graph, "twist", NodeKind::Twist, [250.0, 0.0]);
                docs_set(&mut app.graph, twist, 0, Value::Float(70.0));
                let paint = docs_add(&mut app.graph, "paint", NodeKind::Color, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    paint,
                    0,
                    Value::Color(glam::Vec3::new(0.12, 0.48, 0.64)),
                );
                docs_set(
                    &mut app.graph,
                    paint,
                    1,
                    Value::Color(glam::Vec3::new(0.96, 0.62, 0.22)),
                );
                docs_connect(&mut app.graph, block, twist);
                docs_connect(&mut app.graph, twist, paint);
                app.graph.set_display(Some(paint));
                app.selected = Some(paint);
                None
            }
            "dop" => {
                // A box lifted over the floor, dropped by a rigid-body solve.
                let block = docs_add(&mut app.graph, "block", NodeKind::Box, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    block,
                    0,
                    Value::Vec3(glam::Vec3::new(1.2, 1.2, 1.2)),
                );
                docs_set(&mut app.graph, block, 1, Value::Int(12));
                let lift = docs_add(&mut app.graph, "lift", NodeKind::Transform, [250.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    lift,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 2.2, 0.0)),
                );
                let sim = docs_add(&mut app.graph, "sim", NodeKind::DopNetwork, [500.0, 0.0]);
                docs_set(&mut app.graph, sim, crate::dop::P_FRAME, Value::Int(24));
                docs_connect(&mut app.graph, block, lift);
                docs_connect(&mut app.graph, lift, sim);
                app.graph.set_display(Some(sim));
                app.selected = Some(sim);
                Some(Pane::DopNetwork)
            }
            "fracture" => {
                // A wall cracks into 12 packed Voronoi cells, Fracture
                // Configure writes the glue bonds with a breaking force and
                // RBD Solve drops the wall onto the ground so the bonds break
                // and the pieces scatter. The Fracture Configure node is
                // selected so its breaking force and bond radius are in view.
                let wall = docs_add(&mut app.graph, "wall", NodeKind::Box, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    wall,
                    0,
                    Value::Vec3(glam::Vec3::new(2.2, 1.4, 0.5)),
                );
                // A real source colour: terracotta paint on the wall, kept by
                // every fractured piece (cut faces take a darker tone).
                let wall_colour =
                    docs_add(&mut app.graph, "wall_colour", NodeKind::Color, [100.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    wall_colour,
                    0,
                    Value::Vec3(glam::Vec3::new(0.80, 0.37, 0.24)),
                );
                docs_set(&mut app.graph, wall_colour, 2, Value::Enum(1));
                let lift = docs_add(&mut app.graph, "lift", NodeKind::Transform, [200.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    lift,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 1.1, 0.0)),
                );
                let fracture =
                    docs_add(&mut app.graph, "fracture", NodeKind::Fracture, [400.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    fracture,
                    crate::sop_fracture::P_COUNT,
                    Value::Int(12),
                );
                docs_set(
                    &mut app.graph,
                    fracture,
                    crate::sop_fracture::P_SEED,
                    Value::Int(7),
                );
                docs_set(
                    &mut app.graph,
                    fracture,
                    crate::sop_fracture::P_JITTER,
                    Value::Float(0.3),
                );
                docs_set(
                    &mut app.graph,
                    fracture,
                    crate::sop_fracture::P_CLUSTERING,
                    Value::Float(0.2),
                );
                docs_set(
                    &mut app.graph,
                    fracture,
                    crate::sop_fracture::P_OUTPUT,
                    Value::Enum(crate::sop_fracture::OUTPUT_PACKED),
                );
                let glue = docs_add(
                    &mut app.graph,
                    "glue",
                    NodeKind::FractureConfigure,
                    [600.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    glue,
                    crate::sop_fracture::C_BREAK_FORCE,
                    Value::Float(4.4),
                );
                docs_set(
                    &mut app.graph,
                    glue,
                    crate::sop_fracture::C_BOND_RADIUS,
                    Value::Float(0.22),
                );
                let ground = docs_add(
                    &mut app.graph,
                    "ground",
                    NodeKind::CollisionGround,
                    [600.0, 200.0],
                );
                let solve = docs_add(
                    &mut app.graph,
                    "rbd_solve",
                    NodeKind::RbdSolve,
                    [820.0, 0.0],
                );
                docs_set(&mut app.graph, solve, 0, Value::Float(36.0));
                docs_set(&mut app.graph, solve, 12, Value::Int(60));
                // Real convex hull collision per piece and the glue markers on.
                docs_set(&mut app.graph, solve, 17, Value::Enum(0));
                docs_set(&mut app.graph, solve, 18, Value::Bool(true));
                docs_connect(&mut app.graph, wall, wall_colour);
                docs_connect(&mut app.graph, wall_colour, lift);
                docs_connect(&mut app.graph, lift, fracture);
                docs_connect(&mut app.graph, fracture, glue);
                docs_connect(&mut app.graph, fracture, solve);
                app.graph.connect(ground, solve, 1);
                app.graph.connect(glue, solve, 2);
                app.graph.set_display(Some(solve));
                app.selected = Some(solve);
                None
            }
            "flip-fluid" => {
                // A block of FLIP particles falls into the container and
                // splashes; FLIP Surface turns the particles into a water mesh
                // with whitewater foam, spray and bubbles. FLIP is selected so
                // its solver controls and cache playback are in view.
                let source = docs_add(
                    &mut app.graph,
                    "flip_source",
                    NodeKind::FlipSource,
                    [0.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    source,
                    crate::flip::FS_BOX_SIZE,
                    Value::Vec3(glam::Vec3::new(1.05, 0.5, 0.8)),
                );
                docs_set(
                    &mut app.graph,
                    source,
                    crate::flip::FS_CENTER,
                    Value::Vec3(glam::Vec3::new(0.0, 0.45, 0.0)),
                );
                docs_set(
                    &mut app.graph,
                    source,
                    crate::flip::FS_VELOCITY,
                    Value::Vec3(glam::Vec3::new(0.0, -0.6, 0.0)),
                );
                docs_set(
                    &mut app.graph,
                    source,
                    crate::flip::FS_SEPARATION,
                    Value::Float(0.11),
                );
                docs_set(&mut app.graph, source, crate::flip::FS_SEED, Value::Int(1));
                let solve = docs_add(&mut app.graph, "flip_solve", NodeKind::Flip, [230.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_FRAME,
                    Value::Float(24.0),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_SEPARATION,
                    Value::Float(0.11),
                );
                docs_set(&mut app.graph, solve, crate::flip::F_GRID, Value::Int(24));
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_GRAVITY,
                    Value::Float(-9.8),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_VISCOSITY,
                    Value::Float(0.08),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_SURFACE_TENSION,
                    Value::Float(0.12),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_SUBSTEPS,
                    Value::Int(2),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_RESEED,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_VORTICITY,
                    Value::Float(0.3),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_FLIP,
                    Value::Float(0.95),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_CONTAINER,
                    Value::Vec3(glam::Vec3::new(2.4, 2.4, 2.4)),
                );
                docs_set(&mut app.graph, solve, crate::flip::F_START, Value::Int(1));
                docs_set(&mut app.graph, solve, crate::flip::F_END, Value::Int(48));
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_FPS,
                    Value::Float(24.0),
                );
                docs_set(&mut app.graph, solve, crate::flip::F_SEED, Value::Int(1));
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_CACHE,
                    Value::Text("stream_flip_cache".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_WRITE,
                    Value::Bool(false),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_READ,
                    Value::Bool(false),
                );
                docs_set(
                    &mut app.graph,
                    solve,
                    crate::flip::F_OPEN_TOP,
                    Value::Bool(true),
                );
                let surface = docs_add(
                    &mut app.graph,
                    "flip_surface",
                    NodeKind::FlipSurface,
                    [460.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_RADIUS,
                    Value::Float(1.6),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_THRESHOLD,
                    Value::Float(0.45),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_SMOOTH,
                    Value::Int(1),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_VOXEL,
                    Value::Float(0.07),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_BAND,
                    Value::Float(2.0),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_WHITEWATER,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_FOAM,
                    Value::Float(0.25),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_SPRAY,
                    Value::Float(0.3),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::flip::SF_BUBBLE,
                    Value::Float(0.3),
                );
                docs_connect(&mut app.graph, source, solve);
                docs_connect(&mut app.graph, solve, surface);
                app.graph.set_display(Some(surface));
                app.selected = Some(solve);
                None
            }
            "pyro-fire" => {
                // Pyro lights a fire from a sphere source; smoke, heat and
                // fuel rise and cool over 24 frames. Volume Visualize turns
                // the fields into a ray-marched fire volume. Pyro is selected
                // so its solver controls are in view.
                let pyro = docs_add(&mut app.graph, "pyro_solve", NodeKind::Pyro, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_FRAME,
                    Value::Float(24.0),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_VOXEL,
                    Value::Float(0.11),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_CONTAINER,
                    Value::Vec3(glam::Vec3::new(2.2, 3.0, 2.0)),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_BUOYANCY,
                    Value::Float(4.0),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_DISSIPATION,
                    Value::Float(0.1),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_COOLING,
                    Value::Float(0.6),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_TURBULENCE,
                    Value::Float(1.4),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_TURB_FREQ,
                    Value::Float(1.6),
                );
                docs_set(&mut app.graph, pyro, crate::pyro::Y_FUEL, Value::Float(1.0));
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_BURN_TEMP,
                    Value::Float(1.2),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_BURN_RATE,
                    Value::Float(2.0),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_DIVERGENCE,
                    Value::Int(12),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_WIND,
                    Value::Vec3(glam::Vec3::ZERO),
                );
                docs_set(
                    &mut app.graph,
                    pyro,
                    crate::pyro::Y_SOURCE_RADIUS,
                    Value::Float(0.55),
                );
                docs_set(&mut app.graph, pyro, crate::pyro::Y_START, Value::Int(1));
                docs_set(&mut app.graph, pyro, crate::pyro::Y_END, Value::Int(48));
                docs_set(&mut app.graph, pyro, crate::pyro::Y_FPS, Value::Float(24.0));
                docs_set(&mut app.graph, pyro, crate::pyro::Y_SUBSTEPS, Value::Int(2));
                docs_set(&mut app.graph, pyro, crate::pyro::Y_SEED, Value::Int(1));
                let visualize = docs_add(
                    &mut app.graph,
                    "volume_visualize",
                    NodeKind::VolumeVisualize,
                    [230.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    visualize,
                    crate::pyro::V_FIELD,
                    Value::Enum(0),
                );
                docs_set(
                    &mut app.graph,
                    visualize,
                    crate::pyro::V_OPACITY,
                    Value::Float(0.6),
                );
                docs_set(
                    &mut app.graph,
                    visualize,
                    crate::pyro::V_DENSITY_SCALE,
                    Value::Float(1.0),
                );
                docs_set(
                    &mut app.graph,
                    visualize,
                    crate::pyro::V_TEMPERATURE_SCALE,
                    Value::Float(1.0),
                );
                docs_set(
                    &mut app.graph,
                    visualize,
                    crate::pyro::V_FIRE_INTENSITY,
                    Value::Float(2.6),
                );
                docs_set(
                    &mut app.graph,
                    visualize,
                    crate::pyro::V_DISPLAY,
                    Value::Enum(0),
                );
                docs_connect(&mut app.graph, pyro, visualize);
                app.graph.set_display(Some(visualize));
                app.selected = Some(pyro);
                None
            }
            "ocean-waves" => {
                // Ocean Spectrum shapes a storm sea; Ocean Surface fills a
                // FLIP tank with the spectrum's waves, drives the water with
                // the wave pressure and wind, and meshes the simulated surface
                // with white foam on the folding crests. Ocean Surface is
                // selected so its tank and surface controls are in view.
                let spectrum = docs_add(
                    &mut app.graph,
                    "ocean_spectrum",
                    NodeKind::OceanSpectrum,
                    [0.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_PRESET,
                    Value::Enum(2),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_WIND_SPEED,
                    Value::Float(14.0),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_WIND_DIRECTION,
                    Value::Float(28.0),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_WAVE_SCALE,
                    Value::Float(1.0),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_CHOPPINESS,
                    Value::Float(1.0),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_SEED,
                    Value::Int(3),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_RESOLUTION,
                    Value::Int(96),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_FOAM_THRESHOLD,
                    Value::Float(0.30),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_GRAVITY,
                    Value::Float(9.81),
                );
                docs_set(
                    &mut app.graph,
                    spectrum,
                    crate::ocean::OS_SPREAD,
                    Value::Float(25.0),
                );
                let surface = docs_add(
                    &mut app.graph,
                    "ocean_surface",
                    NodeKind::OceanSurface,
                    [230.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_FRAME,
                    Value::Float(24.0),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_START,
                    Value::Int(1),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_END,
                    Value::Int(40),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_FPS,
                    Value::Float(24.0),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_CONTAINER,
                    Value::Vec3(glam::Vec3::new(4.6, 2.0, 3.2)),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_FILL,
                    Value::Float(1.05),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_SEPARATION,
                    Value::Float(0.17),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_GRID,
                    Value::Int(24),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_SUBSTEPS,
                    Value::Int(2),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_GRAVITY,
                    Value::Float(-9.8),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_WAVE_HEIGHT,
                    Value::Float(1.25),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_WIND_FORCING,
                    Value::Float(1.0),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_FOAM_AMOUNT,
                    Value::Float(1.0),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_VOXEL,
                    Value::Float(0.11),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_THRESHOLD,
                    Value::Float(0.22),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_SMOOTH,
                    Value::Int(2),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_VISCOSITY,
                    Value::Float(0.03),
                );
                docs_set(
                    &mut app.graph,
                    surface,
                    crate::ocean::SU_SEED,
                    Value::Int(1),
                );
                docs_connect(&mut app.graph, spectrum, surface);
                app.graph.set_display(Some(surface));
                app.selected = Some(surface);
                None
            }
            "vdb-volume" => {
                // A torus becomes a narrow-band OpenVDB level set and VDB
                // Smooth filters the band. The Scene View preview draws the
                // zero iso-surface plus three orthogonal slice planes coloured
                // by the field, and VDB from Polygons is selected so its
                // class, grid name, voxel size and band controls are in view.
                let torus = docs_add(&mut app.graph, "torus", NodeKind::Torus, [-380.0, -80.0]);
                docs_set(&mut app.graph, torus, 0, Value::Float(1.1));
                docs_set(&mut app.graph, torus, 1, Value::Float(0.38));
                let vdb = docs_add(
                    &mut app.graph,
                    "vdb_from_polygons",
                    NodeKind::VdbFromPolygons,
                    [-100.0, -80.0],
                );
                docs_set(&mut app.graph, vdb, crate::vdb::P_CLASS, Value::Enum(0));
                docs_set(
                    &mut app.graph,
                    vdb,
                    crate::vdb::P_NAME,
                    Value::Text("surface".into()),
                );
                docs_set(&mut app.graph, vdb, crate::vdb::P_VOXEL, Value::Float(0.1));
                docs_set(&mut app.graph, vdb, crate::vdb::P_BAND, Value::Int(3));
                docs_set(
                    &mut app.graph,
                    vdb,
                    crate::vdb::P_FALLOFF,
                    Value::Float(2.0),
                );
                docs_set(
                    &mut app.graph,
                    vdb,
                    crate::vdb::P_POINT_RADIUS,
                    Value::Float(0.0),
                );
                let smooth = docs_add(
                    &mut app.graph,
                    "vdb_smooth",
                    NodeKind::VdbSmooth,
                    [180.0, -80.0],
                );
                docs_set(
                    &mut app.graph,
                    smooth,
                    crate::vdb::S_ITERATIONS,
                    Value::Int(2),
                );
                docs_set(
                    &mut app.graph,
                    smooth,
                    crate::vdb::S_STRENGTH,
                    Value::Float(0.5),
                );
                docs_connect(&mut app.graph, torus, vdb);
                docs_connect(&mut app.graph, vdb, smooth);
                app.graph.set_display(Some(smooth));
                app.selected = Some(vdb);
                None
            }
            "metaballs" => {
                // Five primitive types (sphere, axis-scaled sphere ellipsoid,
                // capsule, Grid plate and box) plus a negative-weight cutter
                // sphere feed one Metaball SOP. The cutter's Attribute Wrangle
                // sets a negative prim weight so its field subtracts and dents
                // the blended surface; the plate carries a lower weight.
                use crate::metaball::{
                    DEFAULT_PADDING, DEFAULT_THRESHOLD, DEFAULT_WEIGHT, KERNEL_WYVILL, MB_KERNEL,
                    MB_PADDING, MB_RADIUS_SCALE, MB_RESOLUTION, MB_THRESHOLD, MB_WEIGHT,
                };
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, -60.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(1.15));
                docs_set(&mut app.graph, ball, 1, Value::Int(24));

                let ellipsoid_sphere =
                    docs_add(&mut app.graph, "ell_src", NodeKind::Sphere, [0.0, 0.0]);
                docs_set(&mut app.graph, ellipsoid_sphere, 0, Value::Float(0.95));
                docs_set(&mut app.graph, ellipsoid_sphere, 1, Value::Int(20));
                let ellipsoid_xf = docs_add(
                    &mut app.graph,
                    "ellipsoid",
                    NodeKind::Transform,
                    [170.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    ellipsoid_xf,
                    0,
                    Value::Vec3(glam::Vec3::new(0.62, 0.18, 0.05)),
                );
                docs_set(
                    &mut app.graph,
                    ellipsoid_xf,
                    2,
                    Value::Vec3(glam::Vec3::new(1.25, 0.68, 0.9)),
                );

                let capsule_src =
                    docs_add(&mut app.graph, "cap_src", NodeKind::Capsule, [0.0, 60.0]);
                docs_set(&mut app.graph, capsule_src, 0, Value::Float(0.55));
                docs_set(&mut app.graph, capsule_src, 1, Value::Float(1.3));
                docs_set(&mut app.graph, capsule_src, 2, Value::Int(16));
                let capsule_xf = docs_add(
                    &mut app.graph,
                    "capsule",
                    NodeKind::Transform,
                    [170.0, 60.0],
                );
                docs_set(
                    &mut app.graph,
                    capsule_xf,
                    0,
                    Value::Vec3(glam::Vec3::new(-0.18, 0.62, -0.35)),
                );

                let ground_grid =
                    docs_add(&mut app.graph, "plate_src", NodeKind::Grid, [340.0, -60.0]);
                docs_set(
                    &mut app.graph,
                    ground_grid,
                    0,
                    Value::Vec3(glam::Vec3::new(2.2, 0.0, 1.7)),
                );
                docs_set(&mut app.graph, ground_grid, 1, Value::Int(4));
                let ground_xf = docs_add(
                    &mut app.graph,
                    "plate_xf",
                    NodeKind::Transform,
                    [510.0, -60.0],
                );
                docs_set(
                    &mut app.graph,
                    ground_xf,
                    0,
                    Value::Vec3(glam::Vec3::new(0.15, -0.66, 0.0)),
                );
                let ground_weight = docs_add(
                    &mut app.graph,
                    "plate_w",
                    NodeKind::AttributeWrangle,
                    [680.0, -60.0],
                );
                docs_set(
                    &mut app.graph,
                    ground_weight,
                    0,
                    Value::Text("@weight = 0.9;".to_string()),
                );
                docs_set(&mut app.graph, ground_weight, 1, Value::Enum(1));

                let box_src = docs_add(&mut app.graph, "box_src", NodeKind::Box, [340.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    box_src,
                    0,
                    Value::Vec3(glam::Vec3::new(0.72, 0.62, 0.68)),
                );
                docs_set(&mut app.graph, box_src, 1, Value::Int(1));
                let box_xf = docs_add(&mut app.graph, "box", NodeKind::Transform, [510.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    box_xf,
                    0,
                    Value::Vec3(glam::Vec3::new(1.02, 0.16, -0.42)),
                );

                let cutter_sphere =
                    docs_add(&mut app.graph, "cut_src", NodeKind::Sphere, [340.0, 60.0]);
                docs_set(&mut app.graph, cutter_sphere, 0, Value::Float(0.42));
                docs_set(&mut app.graph, cutter_sphere, 1, Value::Int(20));
                let cutter_xf =
                    docs_add(&mut app.graph, "cutter", NodeKind::Transform, [510.0, 60.0]);
                docs_set(
                    &mut app.graph,
                    cutter_xf,
                    0,
                    Value::Vec3(glam::Vec3::new(-0.55, -0.66, 0.42)),
                );
                let cutter_weight = docs_add(
                    &mut app.graph,
                    "cut_w",
                    NodeKind::AttributeWrangle,
                    [680.0, 60.0],
                );
                docs_set(
                    &mut app.graph,
                    cutter_weight,
                    0,
                    Value::Text("@weight = -2.2;".to_string()),
                );
                docs_set(&mut app.graph, cutter_weight, 1, Value::Enum(1));

                let merge = docs_add(&mut app.graph, "sources", NodeKind::Merge, [880.0, 0.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(6));
                let metaball = docs_add(
                    &mut app.graph,
                    "metaball",
                    NodeKind::Metaball,
                    [1080.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    metaball,
                    MB_KERNEL,
                    Value::Enum(KERNEL_WYVILL),
                );
                docs_set(
                    &mut app.graph,
                    metaball,
                    MB_THRESHOLD,
                    Value::Float(DEFAULT_THRESHOLD),
                );
                docs_set(&mut app.graph, metaball, MB_RESOLUTION, Value::Int(48));
                docs_set(&mut app.graph, metaball, MB_RADIUS_SCALE, Value::Float(1.2));
                docs_set(
                    &mut app.graph,
                    metaball,
                    MB_WEIGHT,
                    Value::Float(DEFAULT_WEIGHT),
                );
                docs_set(
                    &mut app.graph,
                    metaball,
                    MB_PADDING,
                    Value::Float(DEFAULT_PADDING),
                );

                docs_connect(&mut app.graph, ellipsoid_sphere, ellipsoid_xf);
                docs_connect(&mut app.graph, capsule_src, capsule_xf);
                docs_connect(&mut app.graph, ground_grid, ground_xf);
                docs_connect(&mut app.graph, ground_xf, ground_weight);
                docs_connect(&mut app.graph, box_src, box_xf);
                docs_connect(&mut app.graph, cutter_sphere, cutter_xf);
                docs_connect(&mut app.graph, cutter_xf, cutter_weight);
                app.graph.connect(ball, merge, 0);
                app.graph.connect(ellipsoid_xf, merge, 1);
                app.graph.connect(capsule_xf, merge, 2);
                app.graph.connect(ground_weight, merge, 3);
                app.graph.connect(box_xf, merge, 4);
                app.graph.connect(cutter_weight, merge, 5);
                docs_connect(&mut app.graph, merge, metaball);
                app.graph.set_display(Some(metaball));
                app.selected = Some(metaball);
                None
            }
            "mpm-softbody" => {
                // Snow, sand and mud drop onto the floor side by side. Each
                // MPM node simulates its own 1.4 m domain; a Transform moves
                // its pile into a column and a Merge collects all three. The
                // sand solver is selected so its material, friction, cohesion
                // and CFL controls are in view, and a Collision Ground feeds
                // its collider input.
                let snow = docs_add(&mut app.graph, "mpm_snow", NodeKind::Mpm, [-380.0, -80.0]);
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_FRAME,
                    Value::Float(24.0),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_MATERIAL,
                    Value::Enum(0),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_PARTICLES,
                    Value::Int(512),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_RESOLUTION,
                    Value::Int(18),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_SIZE,
                    Value::Float(1.4),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_FRICTION,
                    Value::Float(0.55),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_COHESION,
                    Value::Float(0.0),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_HARDENING,
                    Value::Float(10.0),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_YOUNGS,
                    Value::Float(60000.0),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_POISSON,
                    Value::Float(0.20),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_PLASTICITY,
                    Value::Float(0.025),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_VISCOSITY,
                    Value::Float(0.05),
                );
                docs_set(
                    &mut app.graph,
                    snow,
                    crate::softbody::M_DENSITY,
                    Value::Float(300.0),
                );
                docs_set(&mut app.graph, snow, crate::softbody::M_END, Value::Int(40));
                let snow_move = docs_add(
                    &mut app.graph,
                    "snow_move",
                    NodeKind::Transform,
                    [-170.0, -80.0],
                );
                docs_set(
                    &mut app.graph,
                    snow_move,
                    0,
                    Value::Vec3(glam::Vec3::new(-1.15, 0.0, 0.0)),
                );
                let sand = docs_add(&mut app.graph, "mpm_sand", NodeKind::Mpm, [-380.0, 40.0]);
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_FRAME,
                    Value::Float(24.0),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_MATERIAL,
                    Value::Enum(1),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_PARTICLES,
                    Value::Int(512),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_RESOLUTION,
                    Value::Int(18),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_SIZE,
                    Value::Float(1.4),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_FRICTION,
                    Value::Float(0.75),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_COHESION,
                    Value::Float(0.0),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_HARDENING,
                    Value::Float(0.0),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_YOUNGS,
                    Value::Float(100000.0),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_POISSON,
                    Value::Float(0.30),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_PLASTICITY,
                    Value::Float(0.02),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_VISCOSITY,
                    Value::Float(0.05),
                );
                docs_set(
                    &mut app.graph,
                    sand,
                    crate::softbody::M_DENSITY,
                    Value::Float(1500.0),
                );
                docs_set(&mut app.graph, sand, crate::softbody::M_END, Value::Int(40));
                let sand_move = docs_add(
                    &mut app.graph,
                    "sand_move",
                    NodeKind::Transform,
                    [-170.0, 40.0],
                );
                let ground = docs_add(
                    &mut app.graph,
                    "sand_ground",
                    NodeKind::CollisionGround,
                    [-380.0, 160.0],
                );
                docs_set(&mut app.graph, ground, 1, Value::Float(0.65));
                docs_set(&mut app.graph, ground, 3, Value::Bool(false));
                let mud = docs_add(&mut app.graph, "mpm_mud", NodeKind::Mpm, [-380.0, 280.0]);
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_FRAME,
                    Value::Float(24.0),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_MATERIAL,
                    Value::Enum(2),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_PARTICLES,
                    Value::Int(512),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_RESOLUTION,
                    Value::Int(18),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_SIZE,
                    Value::Float(1.4),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_FRICTION,
                    Value::Float(0.15),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_COHESION,
                    Value::Float(1200.0),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_HARDENING,
                    Value::Float(0.0),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_YOUNGS,
                    Value::Float(4000.0),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_POISSON,
                    Value::Float(0.35),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_PLASTICITY,
                    Value::Float(0.05),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_VISCOSITY,
                    Value::Float(0.20),
                );
                docs_set(
                    &mut app.graph,
                    mud,
                    crate::softbody::M_DENSITY,
                    Value::Float(1600.0),
                );
                docs_set(&mut app.graph, mud, crate::softbody::M_END, Value::Int(40));
                let mud_move = docs_add(
                    &mut app.graph,
                    "mud_move",
                    NodeKind::Transform,
                    [-170.0, 280.0],
                );
                docs_set(
                    &mut app.graph,
                    mud_move,
                    0,
                    Value::Vec3(glam::Vec3::new(1.15, 0.0, 0.0)),
                );
                let merge = docs_add(&mut app.graph, "soft_piles", NodeKind::Merge, [60.0, 40.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(3));
                docs_connect(&mut app.graph, snow, snow_move);
                docs_connect(&mut app.graph, sand, sand_move);
                docs_connect(&mut app.graph, mud, mud_move);
                app.graph.connect(snow_move, merge, 0);
                app.graph.connect(sand_move, merge, 1);
                app.graph.connect(mud_move, merge, 2);
                app.graph.connect(ground, sand, 1);
                app.graph.set_display(Some(merge));
                app.selected = Some(sand);
                None
            }
            "fem-softbody" => {
                // A rose Jelly block and a pale blue Soft block drop onto the
                // floor; the Soft solver reads a Collision Ground on input 2.
                // The Jelly block is selected so its FEM controls are in view.
                let jelly = docs_add(&mut app.graph, "fem_jelly", NodeKind::Fem, [-360.0, -60.0]);
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_FRAME,
                    Value::Float(36.0),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_MATERIAL,
                    Value::Enum(0),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_RESOLUTION,
                    Value::Int(5),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_YOUNGS,
                    Value::Float(30000.0),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_POISSON,
                    Value::Float(0.42),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_DENSITY,
                    Value::Float(1000.0),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_DAMPING,
                    Value::Float(0.18),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_PLASTICITY,
                    Value::Float(0.0),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_FRICTION,
                    Value::Float(0.35),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_END,
                    Value::Int(48),
                );
                docs_set(
                    &mut app.graph,
                    jelly,
                    crate::softbody::F_MANUAL,
                    Value::Bool(true),
                );
                let jelly_move = docs_add(
                    &mut app.graph,
                    "jelly_move",
                    NodeKind::Transform,
                    [-160.0, -60.0],
                );
                docs_set(
                    &mut app.graph,
                    jelly_move,
                    0,
                    Value::Vec3(glam::Vec3::new(-0.8, 0.0, 0.0)),
                );
                let soft = docs_add(&mut app.graph, "fem_soft", NodeKind::Fem, [-360.0, 100.0]);
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_FRAME,
                    Value::Float(36.0),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_MATERIAL,
                    Value::Enum(2),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_RESOLUTION,
                    Value::Int(5),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_YOUNGS,
                    Value::Float(30000.0),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_POISSON,
                    Value::Float(0.30),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_DENSITY,
                    Value::Float(300.0),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_DAMPING,
                    Value::Float(0.25),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_PLASTICITY,
                    Value::Float(0.10),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_FRICTION,
                    Value::Float(0.66),
                );
                docs_set(
                    &mut app.graph,
                    soft,
                    crate::softbody::F_MANUAL,
                    Value::Bool(true),
                );
                let soft_move = docs_add(
                    &mut app.graph,
                    "soft_move",
                    NodeKind::Transform,
                    [-160.0, 100.0],
                );
                docs_set(
                    &mut app.graph,
                    soft_move,
                    0,
                    Value::Vec3(glam::Vec3::new(0.8, 0.0, 0.0)),
                );
                let ground = docs_add(
                    &mut app.graph,
                    "floor",
                    NodeKind::CollisionGround,
                    [-360.0, 240.0],
                );
                docs_set(&mut app.graph, ground, 3, Value::Bool(false));
                let merge = docs_add(&mut app.graph, "soft_bodies", NodeKind::Merge, [60.0, 20.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(2));
                docs_connect(&mut app.graph, jelly, jelly_move);
                docs_connect(&mut app.graph, soft, soft_move);
                app.graph.connect(jelly_move, merge, 0);
                app.graph.connect(soft_move, merge, 1);
                app.graph.connect(ground, soft, 1);
                app.graph.set_display(Some(merge));
                app.selected = Some(jelly);
                None
            }
            "point-cloud" => {
                // Point clouds: a sphere's polygons scatter into a 700-point
                // cloud, a smaller Point Cloud node makes a bright 260-point
                // core, and Attribute from Point Cloud samples the core's
                // colours onto the shell by a falloff-weighted average. A
                // Merge adds the core back so both clouds show, sized and
                // coloured, in the viewport and the headless render. The
                // selected transfer node shows the Attributes, Transfer,
                // Radius, Falloff and Max points controls.
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 0.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(0.80));
                let shell = docs_add(
                    &mut app.graph,
                    "shell",
                    NodeKind::PointCloudSurface,
                    [240.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    shell,
                    crate::pointcloud::PCS_COUNT,
                    Value::Int(700),
                );
                docs_set(
                    &mut app.graph,
                    shell,
                    crate::pointcloud::PCS_SEED,
                    Value::Int(7),
                );
                docs_set(
                    &mut app.graph,
                    shell,
                    crate::pointcloud::PCS_SIZE,
                    Value::Float(0.045),
                );
                docs_set(
                    &mut app.graph,
                    shell,
                    crate::pointcloud::PCS_COLOUR,
                    Value::Enum(0),
                );
                let core = docs_add(&mut app.graph, "core", NodeKind::PointCloud, [240.0, 170.0]);
                docs_set(
                    &mut app.graph,
                    core,
                    crate::pointcloud::PC_COUNT,
                    Value::Int(200),
                );
                docs_set(
                    &mut app.graph,
                    core,
                    crate::pointcloud::PC_RADIUS,
                    Value::Float(0.66),
                );
                docs_set(
                    &mut app.graph,
                    core,
                    crate::pointcloud::PC_SEED,
                    Value::Int(3),
                );
                docs_set(
                    &mut app.graph,
                    core,
                    crate::pointcloud::PC_SIZE,
                    Value::Float(0.055),
                );
                docs_set(
                    &mut app.graph,
                    core,
                    crate::pointcloud::PC_COLOUR,
                    Value::Enum(2),
                );
                let transfer = docs_add(
                    &mut app.graph,
                    "transfer",
                    NodeKind::AttributeFromPointCloud,
                    [480.0, 60.0],
                );
                docs_set(
                    &mut app.graph,
                    transfer,
                    crate::pointcloud::AFPC_ATTRIBUTES,
                    Value::Text("Cd".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    transfer,
                    crate::pointcloud::AFPC_TRANSFER,
                    Value::Enum(1),
                );
                docs_set(
                    &mut app.graph,
                    transfer,
                    crate::pointcloud::AFPC_RADIUS,
                    Value::Float(0.45),
                );
                docs_set(
                    &mut app.graph,
                    transfer,
                    crate::pointcloud::AFPC_FALLOFF,
                    Value::Float(1.5),
                );
                docs_set(
                    &mut app.graph,
                    transfer,
                    crate::pointcloud::AFPC_MAX_POINTS,
                    Value::Int(12),
                );
                let cloud = docs_add(
                    &mut app.graph,
                    "cloud",
                    NodeKind::PointCloudMerge,
                    [720.0, 60.0],
                );
                docs_connect(&mut app.graph, ball, shell);
                app.graph.connect(shell, transfer, 0);
                app.graph.connect(core, transfer, 1);
                app.graph.connect(transfer, cloud, 0);
                app.graph.connect(core, cloud, 1);
                app.graph.set_display(Some(cloud));
                app.selected = Some(transfer);
                None
            }
            "vellum-cloth" => {
                // Two 9 by 9 cloth panels hang from the left panel's top row.
                // The facing columns are the seam groups: stitch links sew them
                // together, the low tear threshold snaps the seam and the right
                // panel drops onto the floor while the left one stays pinned.
                // The Vellum node is selected so its stitch, tear, plasticity
                // and self-collision parameters and operator help are in view.
                let left_grid = docs_add(
                    &mut app.graph,
                    "left_panel",
                    NodeKind::ClothGrid,
                    [0.0, 0.0],
                );
                docs_set(&mut app.graph, left_grid, 0, Value::Float(0.84));
                docs_set(&mut app.graph, left_grid, 1, Value::Float(1.0));
                docs_set(&mut app.graph, left_grid, 2, Value::Int(9));
                docs_set(&mut app.graph, left_grid, 3, Value::Int(9));
                docs_set(
                    &mut app.graph,
                    left_grid,
                    4,
                    Value::Vec3(glam::Vec3::new(-0.45, 1.7, 0.0)),
                );
                let left_hang = docs_add(
                    &mut app.graph,
                    "left_hang",
                    NodeKind::Transform,
                    [190.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    left_hang,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 1.7, 0.0)),
                );
                docs_set(
                    &mut app.graph,
                    left_hang,
                    1,
                    Value::Vec3(glam::Vec3::new(90.0, 0.0, 0.0)),
                );
                let left_seam = docs_add(
                    &mut app.graph,
                    "left_seam",
                    NodeKind::GroupExpression,
                    [380.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    left_seam,
                    0,
                    Value::Text("seam_a".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    left_seam,
                    1,
                    Value::Text("@P.x > -0.05".to_string()),
                );
                let left_pin = docs_add(
                    &mut app.graph,
                    "left_pin",
                    NodeKind::GroupExpression,
                    [570.0, 0.0],
                );
                docs_set(&mut app.graph, left_pin, 0, Value::Text("pin".to_string()));
                docs_set(
                    &mut app.graph,
                    left_pin,
                    1,
                    Value::Text("@P.y > 2.15".to_string()),
                );
                let right_grid = docs_add(
                    &mut app.graph,
                    "right_panel",
                    NodeKind::ClothGrid,
                    [0.0, 180.0],
                );
                docs_set(&mut app.graph, right_grid, 0, Value::Float(0.84));
                docs_set(&mut app.graph, right_grid, 1, Value::Float(1.0));
                docs_set(&mut app.graph, right_grid, 2, Value::Int(9));
                docs_set(&mut app.graph, right_grid, 3, Value::Int(9));
                docs_set(
                    &mut app.graph,
                    right_grid,
                    4,
                    Value::Vec3(glam::Vec3::new(0.45, 1.7, 0.0)),
                );
                let right_hang = docs_add(
                    &mut app.graph,
                    "right_hang",
                    NodeKind::Transform,
                    [190.0, 180.0],
                );
                docs_set(
                    &mut app.graph,
                    right_hang,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 1.7, 0.0)),
                );
                docs_set(
                    &mut app.graph,
                    right_hang,
                    1,
                    Value::Vec3(glam::Vec3::new(90.0, 0.0, 0.0)),
                );
                let right_seam = docs_add(
                    &mut app.graph,
                    "right_seam",
                    NodeKind::GroupExpression,
                    [380.0, 180.0],
                );
                docs_set(
                    &mut app.graph,
                    right_seam,
                    0,
                    Value::Text("seam_b".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    right_seam,
                    1,
                    Value::Text("@P.x < 0.05".to_string()),
                );
                let merge = docs_add(&mut app.graph, "panels", NodeKind::Merge, [760.0, 90.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(2));
                let vellum = docs_add(
                    &mut app.graph,
                    "vellum_cloth",
                    NodeKind::Vellum,
                    [940.0, 90.0],
                );
                docs_set(&mut app.graph, vellum, 0, Value::Float(0.5));
                docs_set(&mut app.graph, vellum, 2, Value::Float(1.0));
                docs_set(&mut app.graph, vellum, 3, Value::Int(8));
                docs_set(&mut app.graph, vellum, 4, Value::Text("pin".to_string()));
                docs_set(&mut app.graph, vellum, 6, Value::Float(0.03));
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_STITCH_A,
                    Value::Text("seam_a".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_STITCH_B,
                    Value::Text("seam_b".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_STITCH_STRENGTH,
                    Value::Float(1.0),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_STITCH_DISTANCE,
                    Value::Float(0.1),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_TEAR,
                    Value::Float(0.04),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_PLASTICITY,
                    Value::Float(0.1),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_SELF_COLLISION,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_SELF_THICKNESS,
                    Value::Float(0.03),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_SELF_SKIP,
                    Value::Float(0.11),
                );
                docs_set(
                    &mut app.graph,
                    vellum,
                    crate::sim::V_SUBSTEPS,
                    Value::Int(8),
                );
                docs_set(&mut app.graph, vellum, 7, Value::Bool(true));
                docs_connect(&mut app.graph, left_grid, left_hang);
                docs_connect(&mut app.graph, left_hang, left_seam);
                docs_connect(&mut app.graph, left_seam, left_pin);
                docs_connect(&mut app.graph, right_grid, right_hang);
                docs_connect(&mut app.graph, right_hang, right_seam);
                app.graph.connect(left_pin, merge, 0);
                app.graph.connect(right_seam, merge, 1);
                docs_connect(&mut app.graph, merge, vellum);
                app.graph.set_display(Some(vellum));
                app.selected = Some(vellum);
                app.viewport.camera.target = glam::Vec3::new(0.0, 1.1, 1.1);
                None
            }
            "heightfield-sculpt" => {
                // A Heightfield node sculpted in the Scene View: a hilly base
                // terrain, a raised ridge layer, a terraced plateau layer and a
                // painted mask, then thermal erosion and an Attribute Remap of
                // the baked height attribute. The Heightfield node stays
                // selected with the Sculpt tool active so the brush cursor and
                // the sculpt layers window are in view.
                let field = docs_add(&mut app.graph, "terrain", NodeKind::Heightfield, [0.0, 0.0]);
                docs_set(&mut app.graph, field, 0, Value::Float(10.0));
                docs_set(&mut app.graph, field, 1, Value::Int(44));
                docs_set(&mut app.graph, field, 2, Value::Float(5.0));
                docs_set(&mut app.graph, field, 3, Value::Float(0.5));
                docs_set(&mut app.graph, field, 4, Value::Int(4));
                docs_set(&mut app.graph, field, 5, Value::Int(4));
                docs_set(&mut app.graph, field, 6, Value::Bool(false));
                let values = app.graph.node(field).expect("terrain node").params.clone();
                let mut doc = SculptDoc::from_values(&values);
                // Ridge layer: a raised diagonal ridge painted with Draw.
                let ridge = doc.add_layer("Ridge", BlendMode::Add, 0.9);
                doc.brush = Brush {
                    kind: BrushKind::Draw,
                    radius: 1.2,
                    strength: 0.85,
                    falloff: 0.8,
                    symmetry: 0,
                    terrace_steps: 4,
                    seed: 5,
                };
                doc.begin_stroke();
                for step in 0..13 {
                    let t = step as f32 / 12.0;
                    doc.dab(-3.3 + t * 4.0, -1.9 + t * 1.3);
                }
                doc.end_stroke();
                // A spur off the ridge, painted with the mirrored brush.
                doc.brush.radius = 0.8;
                doc.brush.strength = 0.7;
                doc.brush.symmetry = 1;
                doc.begin_stroke();
                for step in 0..5 {
                    let t = step as f32 / 4.0;
                    doc.dab(0.3 + t * 0.5, -0.9 + t * 0.7);
                }
                doc.end_stroke();
                doc.brush.symmetry = 0;
                // Terraced layer: a raised plateau on the right side, lifted
                // with the Draw brush then cut into steps with the Terrace
                // brush and blended with Max.
                let terraces = doc.add_layer("Terraces", BlendMode::Max, 0.9);
                doc.brush.kind = BrushKind::Draw;
                doc.brush.radius = 1.9;
                doc.brush.strength = 0.8;
                doc.brush.falloff = 0.75;
                doc.begin_stroke();
                for step in 0..6 {
                    let t = step as f32 / 5.0;
                    doc.dab(1.3 + t * 1.5, 0.3 + t * 1.5);
                }
                doc.end_stroke();
                doc.brush.kind = BrushKind::Terrace;
                doc.brush.radius = 2.4;
                doc.brush.strength = 1.0;
                doc.brush.falloff = 0.5;
                doc.brush.terrace_steps = 4;
                doc.begin_stroke();
                for step in 0..8 {
                    let t = step as f32 / 7.0;
                    doc.dab(1.2 + t * 1.7, 0.2 + t * 1.7);
                }
                doc.end_stroke();
                // Mask layer: a soft-edged blob on the lower-left corner that
                // limits any later strokes painted there.
                doc.ensure_mask();
                doc.brush.kind = BrushKind::Mask;
                doc.brush.radius = 2.0;
                doc.brush.strength = 0.9;
                doc.brush.falloff = 0.5;
                doc.begin_stroke();
                doc.dab(-2.9, 2.3);
                doc.end_stroke();
                doc.active = ridge;
                doc.clear_history();
                doc.brush = Brush {
                    kind: BrushKind::Draw,
                    radius: 1.2,
                    strength: 0.85,
                    falloff: 0.8,
                    symmetry: 2,
                    terrace_steps: 4,
                    seed: 5,
                };
                let blob = doc.encode();
                docs_set(
                    &mut app.graph,
                    field,
                    crate::sculpt::P_SCULPT,
                    Value::Text(blob.clone()),
                );
                docs_set(
                    &mut app.graph,
                    field,
                    crate::sculpt::P_BRUSH,
                    Value::Enum(0),
                );
                docs_set(
                    &mut app.graph,
                    field,
                    crate::sculpt::P_RADIUS,
                    Value::Float(1.2),
                );
                docs_set(
                    &mut app.graph,
                    field,
                    crate::sculpt::P_STRENGTH,
                    Value::Float(0.85),
                );
                docs_set(
                    &mut app.graph,
                    field,
                    crate::sculpt::P_FALLOFF,
                    Value::Float(0.8),
                );
                docs_set(
                    &mut app.graph,
                    field,
                    crate::sculpt::P_SYMMETRY,
                    Value::Enum(2),
                );
                docs_set(
                    &mut app.graph,
                    field,
                    crate::sculpt::P_TERRACE_STEPS,
                    Value::Int(4),
                );
                let erode = docs_add(
                    &mut app.graph,
                    "thermal_erosion",
                    NodeKind::HeightfieldThermalErosion,
                    [240.0, 0.0],
                );
                docs_set(&mut app.graph, erode, 0, Value::Float(42.0));
                docs_set(&mut app.graph, erode, 1, Value::Int(8));
                docs_set(&mut app.graph, erode, 2, Value::Float(0.3));
                let remap = docs_add(
                    &mut app.graph,
                    "remap",
                    NodeKind::AttributeRemap,
                    [470.0, 0.0],
                );
                docs_set(&mut app.graph, remap, 2, Value::Text("height".to_string()));
                docs_set(&mut app.graph, remap, 3, Value::Text("height".to_string()));
                docs_set(&mut app.graph, remap, 4, Value::Float(0.0));
                docs_set(&mut app.graph, remap, 5, Value::Float(3.0));
                docs_set(&mut app.graph, remap, 6, Value::Float(0.0));
                docs_set(&mut app.graph, remap, 7, Value::Float(1.0));
                docs_connect(&mut app.graph, field, erode);
                docs_connect(&mut app.graph, erode, remap);
                app.graph.set_display(Some(remap));
                app.selected = Some(field);
                app.active_tool = ViewportTool::Sculpt;
                app.viewport.camera.target = glam::Vec3::new(0.0, 0.35, 0.0);
                // Start the session with the brush cursor parked on the ridge.
                app.sculpt_session = Some(SculptSession {
                    node: field,
                    doc,
                    last_blob: blob,
                    cursor: Some((1.5, 0.45)),
                    last_dab: None,
                });
                None
            }
            "sim-constraints" => {
                // A fractured block glued by a Constraint Network and dropped
                // by RBD Solve. The Constraint Network is selected so its
                // parameters are open; the viewport shows the solved pieces
                // and the constraint markers together.
                let block = docs_add(&mut app.graph, "block", NodeKind::Box, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    block,
                    0,
                    Value::Vec3(glam::Vec3::new(1.4, 1.4, 1.4)),
                );
                docs_set(&mut app.graph, block, 1, Value::Int(8));
                let lift = docs_add(&mut app.graph, "lift", NodeKind::Transform, [200.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    lift,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 2.2, 0.0)),
                );
                let fracture =
                    docs_add(&mut app.graph, "fracture", NodeKind::Fracture, [400.0, 0.0]);
                docs_set(&mut app.graph, fracture, 0, Value::Int(8));
                docs_set(&mut app.graph, fracture, 1, Value::Int(5));
                let network = docs_add(
                    &mut app.graph,
                    "constraints",
                    NodeKind::ConstraintNetwork,
                    [600.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    network,
                    crate::constraints::P_TYPE,
                    Value::Enum(crate::constraints::GLUE as usize),
                );
                docs_set(
                    &mut app.graph,
                    network,
                    crate::constraints::P_MAX_DISTANCE,
                    Value::Float(1.5),
                );
                docs_set(
                    &mut app.graph,
                    network,
                    crate::constraints::P_BREAK_DISTANCE,
                    Value::Float(0.22),
                );
                docs_set(
                    &mut app.graph,
                    network,
                    crate::constraints::P_BREAK_IMPULSE,
                    Value::Float(2.0),
                );
                let ground = docs_add(
                    &mut app.graph,
                    "ground",
                    NodeKind::CollisionGround,
                    [600.0, 200.0],
                );
                docs_set(&mut app.graph, ground, 3, Value::Bool(false));
                let solve = docs_add(
                    &mut app.graph,
                    "rbd_solve",
                    NodeKind::RbdSolve,
                    [820.0, 0.0],
                );
                docs_set(&mut app.graph, solve, 0, Value::Float(24.0));
                docs_set(&mut app.graph, solve, 12, Value::Int(60));
                let merge = docs_add(&mut app.graph, "show", NodeKind::Merge, [1040.0, 0.0]);
                docs_connect(&mut app.graph, block, lift);
                docs_connect(&mut app.graph, lift, fracture);
                docs_connect(&mut app.graph, fracture, network);
                docs_connect(&mut app.graph, fracture, solve);
                docs_connect(&mut app.graph, ground, solve);
                docs_set(&mut app.graph, solve, 0, Value::Float(24.0));
                app.graph.connect(network, solve, 2);
                docs_connect(&mut app.graph, solve, merge);
                app.graph.connect(network, merge, 1);
                app.graph.set_display(Some(merge));
                app.selected = Some(network);
                None
            }
            "pop-library" => {
                // Several POP library nodes in one chain: Source emits, Force
                // pushes, Attractor pulls, Replicate copies, Color and Sprite
                // dress, and Collision keeps particles on the ground.
                let emitter = docs_add(&mut app.graph, "emitter", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    emitter,
                    0,
                    Value::Vec3(glam::Vec3::new(2.4, 0.0, 2.4)),
                );
                docs_set(&mut app.graph, emitter, 1, Value::Int(16));
                let spray = docs_add(&mut app.graph, "pop", NodeKind::PopNetwork, [250.0, 0.0]);
                docs_set(&mut app.graph, spray, crate::pop::P_FRAME, Value::Int(24));
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_BIRTH_ON,
                    Value::Bool(false),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_EMIT_ON,
                    Value::Bool(false),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_AGE_ON,
                    Value::Bool(false),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_SOURCE_ON,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_SOURCE_RATE,
                    Value::Float(36.0),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_SOURCE_IMPULSE,
                    Value::Float(2.6),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_SOURCE_LIFE,
                    Value::Float(2.5),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_SOURCE_GROUP,
                    Value::Enum(1),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_GRAVITY,
                    Value::Vec3(glam::Vec3::new(0.0, -2.5, 0.0)),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_WIND,
                    Value::Vec3(glam::Vec3::new(0.7, 0.2, 0.0)),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_DRAG,
                    Value::Float(0.15),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_FORCE_WIND_NOISE,
                    Value::Float(0.5),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_VORTEX,
                    Value::Float(0.8),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_ATTRACTOR_ON,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_ATTRACTOR_STRENGTH,
                    Value::Float(1.4),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_ATTRACTOR_FALLOFF,
                    Value::Float(0.5),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_REPLICATE_ON,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_REPLICATE_COUNT,
                    Value::Int(2),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_REPLICATE_OFFSET,
                    Value::Vec3(glam::Vec3::new(0.12, 0.03, 0.0)),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_COLLISION_ON,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_COLLISION_MODE,
                    Value::Enum(1),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_COLLISION_GROUND,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_BOUNCE,
                    Value::Float(0.35),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_COLOR_ON,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_COLOR_VALUE,
                    Value::Vec3(glam::Vec3::new(0.96, 0.42, 0.16)),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_SPRITE_ON,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_SPRITE_SIZE,
                    Value::Float(0.16),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_SPRITE_ALPHA,
                    Value::Float(0.85),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_KILL_ON,
                    Value::Bool(true),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_KILL_MODE,
                    Value::Enum(0),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    crate::pop::P_KILL_GROUP,
                    Value::Enum(2),
                );
                docs_connect(&mut app.graph, emitter, spray);
                app.graph.set_display(Some(spray));
                app.selected = Some(spray);
                Some(Pane::PopNetwork)
            }
            "vex-dops" => {
                // A block dropped by a rigid-body solve, with a VEX microsolver
                // that adds an upward force and sideways speed every step. After
                // 24 steps the block has drifted and spun away from the plain fall.
                let block = docs_add(&mut app.graph, "block", NodeKind::Box, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    block,
                    0,
                    Value::Vec3(glam::Vec3::new(1.2, 1.2, 1.2)),
                );
                docs_set(&mut app.graph, block, 1, Value::Int(12));
                let lift = docs_add(&mut app.graph, "lift", NodeKind::Transform, [250.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    lift,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 2.4, 0.0)),
                );
                let sim = docs_add(&mut app.graph, "sim", NodeKind::DopNetwork, [500.0, 0.0]);
                docs_set(&mut app.graph, sim, crate::dop::P_FRAME, Value::Int(24));
                docs_set(&mut app.graph, sim, crate::dop::P_VEX_ON, Value::Bool(true));
                docs_set(
                    &mut app.graph,
                    sim,
                    crate::dop::P_VEX_CODE,
                    Value::Text(
                        "@force += {0, 9.5, 0}; @v.x += 0.4; @w = {0, 1.2, 0};".to_string(),
                    ),
                );
                docs_connect(&mut app.graph, block, lift);
                docs_connect(&mut app.graph, lift, sim);
                app.graph.set_display(Some(sim));
                app.selected = Some(sim);
                Some(Pane::DopNetwork)
            }
            "pop" | "pop-wrangle" | "pop-vop" => {
                // A grid emitter feeding a particle solve. The second shot turns
                // on the POP Wrangle and gives the particles a visible wave and
                // a new colour through a VEX snippet. The third turns on the POP
                // VOP network: Noise added to P, mixed with P and written back,
                // and a Ramp of the noise written to Cd.
                let wrangle = what == "pop-wrangle";
                let vop = what == "pop-vop";
                let special = wrangle || vop;
                let emitter = docs_add(&mut app.graph, "emitter", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    emitter,
                    0,
                    Value::Vec3(glam::Vec3::new(3.0, 0.0, 3.0)),
                );
                docs_set(&mut app.graph, emitter, 1, Value::Int(18));
                let spray = docs_add(&mut app.graph, "spray", NodeKind::PopNetwork, [250.0, 0.0]);
                docs_set(&mut app.graph, spray, crate::pop::P_FRAME, Value::Int(24));
                docs_set(
                    &mut app.graph,
                    spray,
                    3,
                    Value::Float(if special { 10.0 } else { 60.0 }),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    4,
                    Value::Float(if special { 5.0 } else { 1.0 }),
                );
                docs_set(&mut app.graph, spray, 8, Value::Float(0.045));
                docs_set(
                    &mut app.graph,
                    spray,
                    11,
                    Value::Float(if vop {
                        0.0
                    } else if wrangle {
                        1.0
                    } else {
                        1.8
                    }),
                );
                docs_set(
                    &mut app.graph,
                    spray,
                    14,
                    Value::Vec3(glam::Vec3::new(0.0, if special { 0.0 } else { -4.0 }, 0.0)),
                );
                if special {
                    // Keep the chain short so the node section is in view.
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_FORCE_ON,
                        Value::Bool(false),
                    );
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_AGE_ON,
                        Value::Bool(false),
                    );
                }
                if vop {
                    use crate::pop_vop::{Graph as VopGraph, Kind, Node};
                    let graph = VopGraph {
                        nodes: vec![
                            Node {
                                id: 1,
                                kind: Kind::InputP.name().to_string(),
                                inputs: vec![],
                                values: vec![],
                            },
                            Node {
                                id: 2,
                                kind: Kind::Noise.name().to_string(),
                                inputs: vec![Some(1)],
                                values: vec![1.5, 0.5, 0.0, 0.0, 0.0],
                            },
                            Node {
                                id: 3,
                                kind: Kind::Math.name().to_string(),
                                inputs: vec![Some(1), Some(2)],
                                values: vec![0.0],
                            },
                            Node {
                                id: 4,
                                kind: Kind::Mix.name().to_string(),
                                inputs: vec![Some(1), Some(3), Some(2)],
                                values: vec![],
                            },
                            Node {
                                id: 5,
                                kind: Kind::Ramp.name().to_string(),
                                inputs: vec![Some(2)],
                                values: Kind::Ramp.defaults(),
                            },
                            Node {
                                id: 6,
                                kind: Kind::OutputP.name().to_string(),
                                inputs: vec![Some(4)],
                                values: vec![],
                            },
                            Node {
                                id: 7,
                                kind: Kind::OutputCd.name().to_string(),
                                inputs: vec![Some(5)],
                                values: vec![],
                            },
                        ],
                    };
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_VOP_ON,
                        Value::Bool(true),
                    );
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_VOP_GRAPH,
                        Value::Text(graph.to_text()),
                    );
                }
                if wrangle {
                    // Keep the chain short so the Wrangle section is in view.
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_FORCE_ON,
                        Value::Bool(false),
                    );
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_AGE_ON,
                        Value::Bool(false),
                    );
                    // Keep the chain short so the Wrangle section is in view.
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_FORCE_ON,
                        Value::Bool(false),
                    );
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_AGE_ON,
                        Value::Bool(false),
                    );
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_WRANGLE_ON,
                        Value::Bool(true),
                    );
                    docs_set(
                        &mut app.graph,
                        spray,
                        crate::pop::P_WRANGLE_CODE,
                        Value::Text(
                            "@P.y += sin(@P.x * 2.0) * 0.8; @v = @v * 0.96; @Cd = {0.35, 0.78, 1.0};"
                                .to_string(),
                        ),
                    );
                }
                let place = docs_add(&mut app.graph, "place", NodeKind::Transform, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    place,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 0.25, 0.0)),
                );
                docs_connect(&mut app.graph, emitter, spray);
                docs_connect(&mut app.graph, spray, place);
                app.graph.set_display(Some(place));
                app.selected = Some(spray);
                Some(Pane::PopNetwork)
            }
            "fem" => {
                // A falling cube that deforms when it meets the floor.
                let cube = docs_add(&mut app.graph, "cube", NodeKind::Box, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    cube,
                    0,
                    Value::Vec3(glam::Vec3::new(1.35, 1.35, 1.35)),
                );
                docs_set(&mut app.graph, cube, 1, Value::Int(10));
                let jelly = docs_add(&mut app.graph, "jelly", NodeKind::FemNetwork, [250.0, 0.0]);
                docs_set(&mut app.graph, jelly, crate::fem::P_FRAME, Value::Int(24));
                docs_set(&mut app.graph, jelly, 3, Value::Int(4));
                docs_set(&mut app.graph, jelly, 13, Value::Float(160.0));
                let settle = docs_add(&mut app.graph, "settle", NodeKind::Transform, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    settle,
                    1,
                    Value::Vec3(glam::Vec3::new(0.0, 12.0, 0.0)),
                );
                docs_connect(&mut app.graph, cube, jelly);
                docs_connect(&mut app.graph, jelly, settle);
                app.graph.set_display(Some(settle));
                app.selected = Some(jelly);
                Some(Pane::FemNetwork)
            }
            "vop" | "vop-vex" => {
                // A Grid moves in Y by a sine of Time and takes its colour from
                // the normal. Seven wired VOP nodes plus two Output nodes show
                // the canvas, the properties and the result at once.
                use crate::vop::{Graph as VopGraph, VopNode};
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                let kernel = docs_add(&mut app.graph, "waves", NodeKind::VopNetwork, [250.0, 0.0]);
                let make = |id: u32,
                            kind: &str,
                            inputs: Vec<Option<u32>>,
                            values: Vec<f32>,
                            text: Vec<&str>,
                            pos: [f32; 2]| {
                    VopNode {
                        id,
                        kind: kind.to_string(),
                        inputs,
                        values,
                        text: text.into_iter().map(str::to_string).collect(),
                        pos,
                        name: String::new(),
                        subnet: None,
                    }
                };
                let graph = VopGraph {
                    nodes: vec![
                        make(1, "Global", vec![], vec![3.0], vec!["Time"], [0.0, 0.0]),
                        make(2, "Sin", vec![Some(1)], vec![], vec![], [150.0, 0.0]),
                        make(
                            3,
                            "Constant",
                            vec![],
                            vec![1.0, 0.0, 0.45, 0.0],
                            vec![],
                            [0.0, 66.0],
                        ),
                        make(
                            4,
                            "Multiply",
                            vec![Some(2), Some(3)],
                            vec![],
                            vec![],
                            [300.0, 33.0],
                        ),
                        make(5, "Global", vec![], vec![0.0], vec!["P"], [0.0, 132.0]),
                        make(
                            6,
                            "Add",
                            vec![Some(5), Some(4)],
                            vec![],
                            vec![],
                            [450.0, 70.0],
                        ),
                        make(7, "Global", vec![], vec![1.0], vec!["N"], [0.0, 198.0]),
                        make(8, "Output", vec![Some(6)], vec![], vec!["P"], [600.0, 70.0]),
                        make(
                            9,
                            "Output",
                            vec![Some(7)],
                            vec![],
                            vec!["Cd"],
                            [600.0, 180.0],
                        ),
                    ],
                    outputs: vec![],
                };
                docs_set(&mut app.graph, kernel, 3, Value::Text(graph.to_text()));
                docs_connect(&mut app.graph, grid, kernel);
                app.graph.set_display(Some(kernel));
                app.selected = Some(kernel);
                app.vop_selected = 4;
                app.vop_selected_many = vec![4];
                // The "vop-vex" shot opens the compiled VEX source panel for
                // this network; the plain "vop" shot keeps it closed.
                app.vop_vex_open = what == "vop-vex";
                app.vop_vex_node = Some(kernel);
                Some(Pane::VopNetwork)
            }
            "vcc" => {
                // A Grid cooked by a VEX wrangle with a loop and a geometry
                // query. The selected node shows its snippet and which VEX
                // engine is active; launch with STREAM_VEX_BYTECODE=1 to show
                // the compiled VCC path selected.
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                let wrangle = docs_add(
                    &mut app.graph,
                    "compiled",
                    NodeKind::AttributeWrangle,
                    [250.0, 0.0],
                );
                docs_connect(&mut app.graph, grid, wrangle);
                docs_set(
                    &mut app.graph,
                    wrangle,
                    0,
                    crate::nodes::Value::Text(
                        "float total = 0;\nfor (int i = 0; i < 128; i++) {\n    int j = (ptnum * 131 + i * 7919) % numpt;\n    vector p = point(0, \"P\", j);\n    total += distance(p, @P);\n}\n@Cd = {total * 0.001, @P.y, @P.z};\n"
                            .to_string(),
                    ),
                );
                app.graph.set_display(Some(wrangle));
                app.selected = Some(wrangle);
                None
            }
            "vop-canvas" => {
                // A Grid feeds a VOP network with a file texture, a geometry
                // query, a volume sample and a subnetwork. The query and the
                // subnetwork are both selected so the canvas and Properties
                // show multi-selection and the inner network.
                use crate::vop::{Graph as VopGraph, VopNode};
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                let kernel = docs_add(&mut app.graph, "look", NodeKind::VopNetwork, [250.0, 0.0]);
                let make = |id: u32,
                            kind: &str,
                            inputs: Vec<Option<u32>>,
                            values: Vec<f32>,
                            text: Vec<&str>,
                            pos: [f32; 2],
                            name: &str| {
                    VopNode {
                        id,
                        kind: kind.to_string(),
                        inputs,
                        values,
                        text: text.into_iter().map(str::to_string).collect(),
                        pos,
                        name: name.to_string(),
                        subnet: None,
                    }
                };
                let inner = VopGraph {
                    nodes: vec![
                        make(
                            10,
                            "Sub Input",
                            vec![],
                            vec![0.0],
                            vec![],
                            [0.0, 0.0],
                            "Colour In",
                        ),
                        make(
                            11,
                            "Float Parameter",
                            vec![],
                            vec![0.55],
                            vec![],
                            [0.0, 84.0],
                            "Ripple Gain",
                        ),
                        make(
                            12,
                            "Multiply",
                            vec![Some(10), Some(11)],
                            vec![],
                            vec![],
                            [180.0, 12.0],
                            "Scale",
                        ),
                        make(
                            13,
                            "Sub Output",
                            vec![Some(12)],
                            vec![],
                            vec![],
                            [370.0, 12.0],
                            "Colour Out",
                        ),
                    ],
                    outputs: vec![],
                };
                let mut sub = make(
                    5,
                    "Subnetwork",
                    vec![Some(2)],
                    vec![],
                    vec![],
                    [340.0, 60.0],
                    "Ripple",
                );
                sub.subnet = Some(Box::new(inner));
                let mut texture = make(
                    2,
                    "Texture",
                    vec![Some(1)],
                    vec![],
                    vec!["docs/shots/vop-canvas/checker.png"],
                    [0.0, 70.0],
                    "Checker",
                );
                texture.name = "Checker".to_string();
                let graph = VopGraph {
                    nodes: vec![
                        make(
                            1,
                            "Global",
                            vec![],
                            vec![0.0],
                            vec!["P"],
                            [0.0, 0.0],
                            "Texture P",
                        ),
                        texture,
                        make(
                            3,
                            "Global",
                            vec![],
                            vec![0.0],
                            vec!["P"],
                            [0.0, 170.0],
                            "Surface P",
                        ),
                        make(
                            4,
                            "Geometry Query",
                            vec![Some(3), None],
                            vec![0.0],
                            vec!["P"],
                            [190.0, 200.0],
                            "Point Count",
                        ),
                        sub,
                        make(
                            6,
                            "Volume Sample",
                            vec![Some(3)],
                            vec![],
                            vec!["density"],
                            [340.0, 200.0],
                            "Volume",
                        ),
                        make(
                            7,
                            "Add",
                            vec![Some(2), Some(5)],
                            vec![],
                            vec![],
                            [540.0, 70.0],
                            "Mix Glow",
                        ),
                        make(
                            8,
                            "Output",
                            vec![Some(7)],
                            vec![],
                            vec!["Cd"],
                            [730.0, 70.0],
                            "Colour",
                        ),
                        make(
                            9,
                            "Multiply",
                            vec![Some(6), Some(4)],
                            vec![],
                            vec![],
                            [540.0, 200.0],
                            "Density x",
                        ),
                        make(
                            14,
                            "Output",
                            vec![Some(9)],
                            vec![],
                            vec!["density"],
                            [730.0, 200.0],
                            "Density Out",
                        ),
                    ],
                    outputs: vec![],
                };
                docs_set(&mut app.graph, kernel, 3, Value::Text(graph.to_text()));
                docs_connect(&mut app.graph, grid, kernel);
                app.graph.set_display(Some(kernel));
                app.selected = Some(kernel);
                app.vop_selected = 5;
                app.vop_selected_many = vec![4, 5, 6];
                Some(Pane::VopNetwork)
            }
            "vop-finish" => {
                // A Grid and a real Volume SOP are merged into one VOP network:
                // the light and shading nodes drive colour, the Volume Sample
                // reads the density field and a Texture reads a real image file.
                use crate::vop::{Graph as VopGraph, VopNode};
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    Value::Vec3(glam::Vec3::new(4.0, 0.0, 4.0)),
                );
                docs_set(&mut app.graph, grid, 1, Value::Int(8));
                let volume = docs_add(&mut app.graph, "volume", NodeKind::Volume, [0.0, 110.0]);
                docs_set(&mut app.graph, volume, 0, Value::Int(18));
                docs_set(&mut app.graph, volume, 1, Value::Float(0.85));
                docs_set(&mut app.graph, volume, 2, Value::Float(0.35));
                docs_set(&mut app.graph, volume, 3, Value::Enum(1));
                docs_set(
                    &mut app.graph,
                    volume,
                    4,
                    Value::Vec3(glam::Vec3::new(1.8, 1.8, 1.8)),
                );
                docs_set(
                    &mut app.graph,
                    volume,
                    5,
                    Value::Text("density".to_string()),
                );
                docs_set(&mut app.graph, volume, 7, Value::Enum(0));
                let merge = docs_add(&mut app.graph, "merge", NodeKind::Merge, [250.0, 40.0]);
                app.graph.connect(grid, merge, 0);
                app.graph.connect(volume, merge, 1);
                let kernel = docs_add(&mut app.graph, "look", NodeKind::VopNetwork, [500.0, 40.0]);
                let make = |id: u32,
                            kind: &str,
                            inputs: Vec<Option<u32>>,
                            values: Vec<f32>,
                            text: Vec<&str>,
                            pos: [f32; 2],
                            name: &str| {
                    VopNode {
                        id,
                        kind: kind.to_string(),
                        inputs,
                        values,
                        text: text.into_iter().map(str::to_string).collect(),
                        pos,
                        name: name.to_string(),
                        subnet: None,
                    }
                };
                let graph = VopGraph {
                    nodes: vec![
                        make(
                            1,
                            "Global",
                            vec![],
                            vec![0.0],
                            vec!["P"],
                            [0.0, 0.0],
                            "Position",
                        ),
                        make(
                            2,
                            "Global",
                            vec![],
                            vec![0.0],
                            vec!["P"],
                            [0.0, 84.0],
                            "Texture Map",
                        ),
                        make(
                            3,
                            "Global",
                            vec![],
                            vec![1.0],
                            vec!["N"],
                            [0.0, 168.0],
                            "Normal",
                        ),
                        make(
                            4,
                            "Volume Sample",
                            vec![Some(1)],
                            vec![],
                            vec!["density"],
                            [175.0, 0.0],
                            "Volume Density",
                        ),
                        make(
                            5,
                            "Texture",
                            vec![Some(2)],
                            vec![],
                            vec!["docs/shots/vop-canvas/checker.png"],
                            [175.0, 84.0],
                            "Checker File",
                        ),
                        make(
                            6,
                            "Light Colour",
                            vec![],
                            vec![1.0, 0.85, 0.65],
                            vec![],
                            [0.0, 260.0],
                            "Key Colour",
                        ),
                        make(
                            7,
                            "Light Direction",
                            vec![],
                            vec![0.3, -1.0, 0.45],
                            vec![],
                            [175.0, 168.0],
                            "Key Direction",
                        ),
                        make(
                            8,
                            "Light Intensity",
                            vec![],
                            vec![1.6],
                            vec![],
                            [175.0, 252.0],
                            "Key Intensity",
                        ),
                        make(
                            9,
                            "Lambert",
                            vec![Some(3), Some(7)],
                            vec![],
                            vec![],
                            [350.0, 168.0],
                            "Lambert",
                        ),
                        make(
                            10,
                            "Fresnel",
                            vec![Some(3), Some(3)],
                            vec![1.5],
                            vec![],
                            [350.0, 84.0],
                            "Fresnel",
                        ),
                        make(
                            11,
                            "Illum Loop",
                            vec![Some(5), Some(3), Some(6), Some(7)],
                            vec![1.2],
                            vec![],
                            [350.0, 0.0],
                            "Illum Loop",
                        ),
                        make(
                            12,
                            "Output",
                            vec![Some(11)],
                            vec![],
                            vec!["Cd"],
                            [525.0, 0.0],
                            "Colour Out",
                        ),
                        make(
                            13,
                            "Displace on Surface",
                            vec![Some(1), Some(3), Some(4)],
                            vec![],
                            vec![],
                            [350.0, 260.0],
                            "Density Displace",
                        ),
                        make(
                            14,
                            "Output",
                            vec![Some(13)],
                            vec![],
                            vec!["P"],
                            [525.0, 260.0],
                            "Position Out",
                        ),
                        make(
                            15,
                            "Light Shadow",
                            vec![Some(1), Some(7)],
                            vec![],
                            vec![],
                            [175.0, 344.0],
                            "Shadow Ray",
                        ),
                        make(
                            16,
                            "Output",
                            vec![Some(15)],
                            vec![],
                            vec!["f@shadow"],
                            [350.0, 344.0],
                            "Shadow Out",
                        ),
                        make(
                            17,
                            "Bump",
                            vec![Some(3), Some(4)],
                            vec![1.0],
                            vec![],
                            [525.0, 132.0],
                            "Bump",
                        ),
                        make(
                            18,
                            "Specular",
                            vec![Some(3), Some(7), Some(7)],
                            vec![0.3],
                            vec![],
                            [525.0, 196.0],
                            "Specular",
                        ),
                    ],
                    outputs: vec![],
                };
                docs_set(&mut app.graph, kernel, 3, Value::Text(graph.to_text()));
                docs_connect(&mut app.graph, merge, kernel);
                app.graph.set_display(Some(kernel));
                app.selected = Some(kernel);
                app.vop_selected = 11;
                app.vop_selected_many = vec![11];
                Some(Pane::VopNetwork)
            }
            "vex-chops" => {
                // One VEX node modifies an input wave and declares two new channels.
                // The VEX node is first in the list so the pane selects it.
                use crate::chop::{ChopNode, Graph as ChopGraph};
                let channels = ChopNode {
                    id: 2,
                    kind: "Wave".to_string(),
                    name: "wave".to_string(),
                    inputs: vec![],
                    values: vec![0.0, 1.0, 1.0, 0.0, 0.0],
                    text: String::new(),
                    vex: String::new(),
                    channels: String::new(),
                };
                let vex = ChopNode {
                    id: 1,
                    kind: "VEX".to_string(),
                    name: "vex".to_string(),
                    inputs: vec![Some(2)],
                    values: vec![],
                    text: String::new(),
                    vex: "wave = wave * 0.6; pulse = pulse * (0.5 + $C / $NC);".to_string(),
                    channels: "float pulse = sin($T * 6.2832); float lift = 0.5 + 0.5 * sin($FF / $V * 6.2832);".to_string(),
                };
                let chop_graph = ChopGraph {
                    nodes: vec![vex, channels],
                    output: Some(1),
                };
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, ring, 0, Value::Float(1.1));
                docs_set(&mut app.graph, ring, 1, Value::Float(0.35));
                let motion = docs_add(&mut app.graph, "vex", NodeKind::ChopNetwork, [250.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    motion,
                    crate::chop::P_NAME,
                    Value::Text("vex".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    motion,
                    crate::chop::P_RATE,
                    Value::Float(24.0),
                );
                docs_set(&mut app.graph, motion, crate::chop::P_COUNT, Value::Int(24));
                docs_set(
                    &mut app.graph,
                    motion,
                    crate::chop::P_FPS,
                    Value::Float(24.0),
                );
                docs_set(&mut app.graph, motion, crate::chop::P_START, Value::Int(1));
                docs_set(
                    &mut app.graph,
                    motion,
                    crate::chop::P_GRAPH,
                    Value::Text(chop_graph.to_text()),
                );
                let tilt = docs_add(&mut app.graph, "tilt", NodeKind::Transform, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tilt,
                    1,
                    Value::Vec3(glam::Vec3::new(14.0, 0.0, 0.0)),
                );
                let tint = docs_add(&mut app.graph, "tint", NodeKind::Color, [750.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tint,
                    0,
                    Value::Color(glam::Vec3::new(0.2, 0.5, 0.68)),
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    1,
                    Value::Color(glam::Vec3::new(0.95, 0.72, 0.4)),
                );
                docs_connect(&mut app.graph, ring, motion);
                docs_connect(&mut app.graph, motion, tilt);
                docs_connect(&mut app.graph, tilt, tint);
                app.graph.set_display(Some(tint));
                app.selected = Some(motion);
                Some(Pane::ChopNetwork)
            }
            "chop" => {
                // The default wave and lag channels sit beside a real surface.
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, ring, 0, Value::Float(1.1));
                docs_set(&mut app.graph, ring, 1, Value::Float(0.35));
                let motion = docs_add(
                    &mut app.graph,
                    "motion",
                    NodeKind::ChopNetwork,
                    [250.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    motion,
                    5,
                    Value::Text(
                        r#"{"nodes":[{"id":1,"kind":"Wave","name":"sine","values":[0.0,1.0,1.0,0.0,0.0]},{"id":2,"kind":"LFO","name":"pulse","values":[1.0,2.0,0.5,0.25,0.0]},{"id":3,"kind":"Constant","name":"offset","values":[0.25]},{"id":4,"kind":"Merge","inputs":[1,2],"values":[]},{"id":5,"kind":"Merge","inputs":[4,3],"values":[]},{"id":6,"kind":"Export","name":"","inputs":[1],"values":[],"text":"ring.radius"}],"output":5}"#
                            .to_string(),
                    ),
                );
                let tilt = docs_add(&mut app.graph, "tilt", NodeKind::Transform, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tilt,
                    1,
                    Value::Vec3(glam::Vec3::new(14.0, 0.0, 0.0)),
                );
                let tint = docs_add(&mut app.graph, "tint", NodeKind::Color, [750.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tint,
                    0,
                    Value::Color(glam::Vec3::new(0.2, 0.5, 0.68)),
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    1,
                    Value::Color(glam::Vec3::new(0.95, 0.72, 0.4)),
                );
                docs_connect(&mut app.graph, ring, motion);
                docs_connect(&mut app.graph, motion, tilt);
                docs_connect(&mut app.graph, tilt, tint);
                app.graph.set_display(Some(tint));
                app.selected = Some(motion);
                Some(Pane::ChopNetwork)
            }
            "chop-animation" => {
                // Animation depth: a Spring-smoothed CHOP channel drives the X
                // of a Transform and a second channel drives the Y of an ObjXform
                // through Export nodes; the Transform also carries Translate
                // vector keys (X, Y and Z keyed together) with manual Bezier
                // tangents so the Animation Editor shows the vector channel,
                // its three component curves, keys and tangent handles. The
                // selection is the Transform, so the Parameters pane lists its
                // CHOP Exports card beside the keys.
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, ring, 0, Value::Float(0.95));
                docs_set(&mut app.graph, ring, 1, Value::Float(0.26));
                let sway = docs_add(&mut app.graph, "sway", NodeKind::Transform, [240.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    sway,
                    1,
                    Value::Vec3(glam::Vec3::new(24.0, 0.0, 0.0)),
                );
                if let Some(node) = app.graph.node_mut(sway) {
                    // One vector channel: a shared key at every frame sets X, Y
                    // and Z together, with manual Bezier tangents.
                    use crate::anim::{Interpolation, VectorChannel};
                    let mut motion = VectorChannel::default();
                    motion.set_key(1.0, glam::Vec3::new(0.0, 0.0, 0.0), Interpolation::Bezier);
                    motion.set_key(
                        12.0,
                        glam::Vec3::new(0.18, 0.42, -0.12),
                        Interpolation::Bezier,
                    );
                    motion.set_key(24.0, glam::Vec3::new(0.0, 0.0, 0.0), Interpolation::Bezier);
                    motion.components[0].set_tangents(1.0, None, Some(0.0));
                    motion.components[0].set_tangents(12.0, Some(0.03), Some(-0.03));
                    motion.components[0].set_tangents(24.0, Some(0.0), None);
                    motion.components[1].set_tangents(1.0, None, Some(0.0));
                    motion.components[1].set_tangents(12.0, Some(0.06), Some(-0.06));
                    motion.components[1].set_tangents(24.0, Some(0.0), None);
                    motion.components[2].set_tangents(1.0, None, Some(0.0));
                    motion.components[2].set_tangents(12.0, Some(-0.015), Some(0.015));
                    motion.components[2].set_tangents(24.0, Some(0.0), None);
                    motion.write_to(&mut node.anim, 0);
                }
                let cube = docs_add(&mut app.graph, "cube", NodeKind::Box, [0.0, 220.0]);
                docs_set(
                    &mut app.graph,
                    cube,
                    0,
                    Value::Vec3(glam::Vec3::splat(0.46)),
                );
                let boom = docs_add(&mut app.graph, "boom", NodeKind::ObjXform, [240.0, 220.0]);
                docs_set(
                    &mut app.graph,
                    boom,
                    1,
                    Value::Vec3(glam::Vec3::new(0.0, 0.2, 0.0)),
                );
                docs_set(
                    &mut app.graph,
                    boom,
                    2,
                    Value::Vec3(glam::Vec3::new(18.0, 32.0, 0.0)),
                );
                let show = docs_add(&mut app.graph, "show", NodeKind::Merge, [480.0, 60.0]);
                docs_connect(&mut app.graph, ring, sway);
                docs_connect(&mut app.graph, cube, boom);
                docs_connect(&mut app.graph, sway, show);
                app.graph.connect(boom, show, 1);
                let chop_node =
                    |id: u32,
                     kind: &str,
                     name: &str,
                     inputs: Vec<Option<u32>>,
                     values: Vec<f32>,
                     text: &str,
                     channels: &str| crate::chop::ChopNode {
                        id,
                        kind: kind.to_string(),
                        name: name.to_string(),
                        inputs,
                        values,
                        text: text.to_string(),
                        vex: String::new(),
                        channels: channels.to_string(),
                    };
                let chop_graph = crate::chop::Graph {
                    nodes: vec![
                        chop_node(
                            1,
                            "Wave",
                            "wave",
                            vec![],
                            vec![0.0, 1.0, 1.0, 0.0, 0.0],
                            "",
                            "",
                        ),
                        chop_node(
                            2,
                            "Lag",
                            "lagged",
                            vec![Some(1)],
                            vec![0.14, 1.0, 2.0, 0.0],
                            "",
                            "",
                        ),
                        chop_node(
                            3,
                            "Expression",
                            "expr",
                            vec![Some(2)],
                            vec![],
                            "",
                            "sway_x = lagged * 0.62\nlift = 0.22 + 0.22 * (0.5 + 0.5 * sin($T * 6.2832))",
                        ),
                        chop_node(
                            4,
                            "Export",
                            "sway_x",
                            vec![Some(3)],
                            vec![],
                            "sway.Translate.x",
                            "",
                        ),
                        chop_node(
                            5,
                            "Export",
                            "lift",
                            vec![Some(3)],
                            vec![],
                            "/obj/boom.Translate.y",
                            "",
                        ),
                    ],
                    output: Some(5),
                };
                let motion = docs_add(
                    &mut app.graph,
                    "motion",
                    NodeKind::ChopNetwork,
                    [0.0, 220.0],
                );
                docs_set(
                    &mut app.graph,
                    motion,
                    crate::chop::P_NAME,
                    Value::Text("motion".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    motion,
                    crate::chop::P_RATE,
                    Value::Float(24.0),
                );
                docs_set(&mut app.graph, motion, crate::chop::P_COUNT, Value::Int(24));
                docs_set(
                    &mut app.graph,
                    motion,
                    crate::chop::P_FPS,
                    Value::Float(24.0),
                );
                docs_set(&mut app.graph, motion, crate::chop::P_START, Value::Int(1));
                docs_set(
                    &mut app.graph,
                    motion,
                    crate::chop::P_GRAPH,
                    Value::Text(chop_graph.to_text()),
                );
                app.graph.set_display(Some(show));
                app.selected = Some(sway);
                Some(Pane::AnimationEditor)
            }
            "lop" => {
                // A stage with a floor and a transformed block, painted for the viewport.
                let block = docs_add(&mut app.graph, "block", NodeKind::Box, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    block,
                    0,
                    Value::Vec3(glam::Vec3::new(1.4, 1.4, 1.4)),
                );
                docs_set(&mut app.graph, block, 1, Value::Int(12));
                let stage = docs_add(&mut app.graph, "stage", NodeKind::LopNetwork, [250.0, 0.0]);
                let mut lop = crate::lop::Graph::default_graph();
                lop.nodes[1].name = "/root/geo/floor".to_string();
                lop.nodes[1].attribute = "Cube".to_string();
                lop.nodes[1].values = vec![0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 3.0, 0.1, 3.0];
                lop.nodes[2].kind = "Xform".to_string();
                lop.nodes[2].name = "/root/geo/block".to_string();
                lop.nodes[2].attribute = "Cube".to_string();
                lop.nodes[2].values = vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.6, 0.6, 0.6];
                lop.nodes.push(crate::lop::LopNode {
                    id: 4,
                    kind: "Transform".to_string(),
                    name: "/root/geo/block".to_string(),
                    path: String::new(),
                    attribute: String::new(),
                    value: String::new(),
                    inputs: vec![Some(3)],
                    values: vec![0.0, -0.3, 0.0, 0.0, 25.0, 0.0, 1.0, 1.0, 1.0],
                });
                lop.nodes.push(crate::lop::LopNode {
                    id: 5,
                    kind: "Merge".to_string(),
                    name: String::new(),
                    path: String::new(),
                    attribute: String::new(),
                    value: String::new(),
                    inputs: vec![Some(2), Some(4)],
                    values: vec![],
                });
                lop.output = Some(5);
                docs_set(
                    &mut app.graph,
                    stage,
                    crate::lop::P_GRAPH,
                    Value::Text(lop.to_text()),
                );
                let clay = docs_add(&mut app.graph, "clay", NodeKind::Color, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    clay,
                    0,
                    Value::Color(glam::Vec3::new(0.18, 0.52, 0.62)),
                );
                docs_set(
                    &mut app.graph,
                    clay,
                    1,
                    Value::Color(glam::Vec3::new(0.95, 0.66, 0.3)),
                );
                docs_connect(&mut app.graph, block, stage);
                docs_connect(&mut app.graph, stage, clay);
                app.graph.set_display(Some(clay));
                app.selected = Some(clay);
                Some(Pane::LopNetwork)
            }
            "vex-cops" | "vex-cops-generator" => {
                // A VEX Generator makes a gradient and a VEX Filter refines it.
                // The selected node's order picks which snippet the pane shows.
                use crate::cop::{CopNode, Graph as CopGraph};
                let generator = CopNode {
                    id: 1,
                    kind: "VEX Generator".to_string(),
                    name: "gen".to_string(),
                    inputs: vec![],
                    values: vec![],
                    text: "float w = 0.5 + 0.5 * sin($U * 8.0 + $T * 6.2832); @Cd = { $U, $V, w };"
                        .to_string(),
                };
                let filter = CopNode {
                    id: 2,
                    kind: "VEX Filter".to_string(),
                    name: "filter".to_string(),
                    inputs: vec![Some(1)],
                    values: vec![],
                    text: "vector s = @input; @Cd = s * 0.5 + @Cd * 0.25 + { 0.2, 0.1, 0.0 }; @A = 0.9;"
                        .to_string(),
                };
                let nodes = if what == "vex-cops-generator" {
                    vec![generator, filter]
                } else {
                    vec![filter, generator]
                };
                let cop_graph = CopGraph {
                    nodes,
                    output: Some(2),
                };
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, ring, 0, Value::Float(1.1));
                docs_set(&mut app.graph, ring, 1, Value::Float(0.35));
                let plate = docs_add(&mut app.graph, "plate", NodeKind::CopNetwork, [250.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    plate,
                    crate::cop::P_NAME,
                    Value::Text("vex".to_string()),
                );
                docs_set(&mut app.graph, plate, crate::cop::P_WIDTH, Value::Int(256));
                docs_set(&mut app.graph, plate, crate::cop::P_HEIGHT, Value::Int(192));
                docs_set(
                    &mut app.graph,
                    plate,
                    crate::cop::P_GRAPH,
                    Value::Text(cop_graph.to_text()),
                );
                let tint = docs_add(&mut app.graph, "tint", NodeKind::Color, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tint,
                    0,
                    Value::Color(glam::Vec3::new(0.16, 0.46, 0.66)),
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    1,
                    Value::Color(glam::Vec3::new(0.96, 0.7, 0.36)),
                );
                docs_connect(&mut app.graph, ring, plate);
                docs_connect(&mut app.graph, plate, tint);
                app.graph.set_display(Some(tint));
                app.selected = Some(plate);
                Some(Pane::CopNetwork)
            }
            "cop" => {
                // A compositing network: a CPU render of a torus, a gold VEX
                // ring over it with a mask, sharpen, bloom and a colour grade,
                // plus a ramp, noise and constant kept as live preview nodes.
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, ring, 0, Value::Float(1.2));
                docs_set(&mut app.graph, ring, 1, Value::Float(0.4));
                let plate = docs_add(&mut app.graph, "plate", NodeKind::CopNetwork, [250.0, 0.0]);
                let cop_graph = crate::cop::Graph::parse(
                    r#"{"nodes":[
                        {"id":1,"kind":"Render","name":"torus","text":"Torus","values":[160.0,120.0]},
                        {"id":2,"kind":"VEX Generator","name":"ring","text":"float dx = $U - 0.5; float dy = ($V - 0.5) * 0.75; float d = sqrt(dx*dx + dy*dy); float ring = clamp(1.0 - abs(d - 0.25) / 0.045, 0.0, 1.0); @Cd = { 0.98 * ring, 0.72 * ring, 0.28 * ring }; @A = ring;"},
                        {"id":3,"kind":"Composite","name":"over","inputs":[1,2,10],"values":[0.0,1.0]},
                        {"id":4,"kind":"Sharpen","name":"crisp","inputs":[3],"values":[0.45,1.0]},
                        {"id":5,"kind":"Blur","name":"bloom","inputs":[4],"values":[2.0]},
                        {"id":6,"kind":"Composite","name":"bloommix","inputs":[4,5],"values":[3,0.35]},
                        {"id":7,"kind":"Color","name":"grade","inputs":[6],"values":[1.12,1.05,1.0,1.1]},
                        {"id":8,"kind":"Ramp","name":"sky","values":[1.0,0.0,0.04,0.08,0.22,0.9,0.4,0.22]},
                        {"id":9,"kind":"Noise","name":"grain","values":[0.3,5.0,3.0,0.0]},
                        {"id":10,"kind":"Constant","name":"mask","values":[1.0,1.0,1.0,1.0,0.0,1.0]}
                    ],"output":7}"#,
                ).unwrap_or_default();
                docs_set(
                    &mut app.graph,
                    plate,
                    crate::cop::P_NAME,
                    Value::Text("paint".to_string()),
                );
                docs_set(&mut app.graph, plate, crate::cop::P_WIDTH, Value::Int(160));
                docs_set(&mut app.graph, plate, crate::cop::P_HEIGHT, Value::Int(120));
                docs_set(
                    &mut app.graph,
                    plate,
                    crate::cop::P_GRAPH,
                    Value::Text(cop_graph.to_text()),
                );
                let tint = docs_add(&mut app.graph, "tint", NodeKind::Color, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tint,
                    0,
                    Value::Color(glam::Vec3::new(0.16, 0.46, 0.66)),
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    1,
                    Value::Color(glam::Vec3::new(0.96, 0.7, 0.36)),
                );
                docs_connect(&mut app.graph, ring, plate);
                docs_connect(&mut app.graph, plate, tint);
                app.graph.set_display(Some(tint));
                app.selected = Some(plate);
                Some(Pane::CopNetwork)
            }
            "mat" => {
                // The default checker and principled material preview on a sphere.
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, ring, 0, Value::Float(1.2));
                docs_set(&mut app.graph, ring, 1, Value::Float(0.4));
                let brass = docs_add(&mut app.graph, "brass", NodeKind::MatNetwork, [250.0, 0.0]);
                let tint = docs_add(&mut app.graph, "tint", NodeKind::Color, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tint,
                    0,
                    Value::Color(glam::Vec3::new(0.72, 0.42, 0.16)),
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    1,
                    Value::Color(glam::Vec3::new(0.98, 0.82, 0.5)),
                );
                docs_connect(&mut app.graph, ring, brass);
                docs_connect(&mut app.graph, brass, tint);
                app.graph.set_display(Some(tint));
                app.selected = Some(brass);
                Some(Pane::MatNetwork)
            }
            "textures" => {
                // A textured material network: UV set -> Texture (PNG file)
                // feeding the surface colour, with the checker thumbnail on
                // the canvas and the same image on the shaded geometry.
                use crate::vop::{Graph as VopGraph, VopNode};
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 0.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(1.0));
                let material = docs_add(
                    &mut app.graph,
                    "textured",
                    NodeKind::MatNetwork,
                    [250.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    material,
                    crate::shader::P_TYPE,
                    Value::Enum(2),
                );
                let make = |id: u32,
                            kind: &str,
                            inputs: Vec<Option<u32>>,
                            values: Vec<f32>,
                            text: Vec<&str>,
                            pos: [f32; 2],
                            name: &str| VopNode {
                    id,
                    kind: kind.to_string(),
                    inputs,
                    values,
                    text: text.into_iter().map(str::to_string).collect(),
                    pos,
                    name: name.to_string(),
                    subnet: None,
                };
                let graph = VopGraph {
                    nodes: vec![
                        make(1, "UV", vec![], vec![], vec!["uv"], [20.0, 40.0], "UV Set"),
                        make(
                            2,
                            "Texture",
                            vec![Some(1)],
                            vec![2.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
                            vec!["docs/shots/vop-canvas/checker.png"],
                            [200.0, 20.0],
                            "Checker File",
                        ),
                        make(
                            3,
                            "Output",
                            vec![Some(2)],
                            vec![],
                            vec!["Cd"],
                            [430.0, 20.0],
                            "Surface Colour",
                        ),
                    ],
                    outputs: vec![],
                };
                docs_set(
                    &mut app.graph,
                    material,
                    crate::shader::P_GRAPH,
                    Value::Text(serde_json::to_string(&graph).unwrap_or_default()),
                );
                docs_connect(&mut app.graph, ball, material);
                app.graph.set_display(Some(material));
                app.selected = Some(material);
                Some(Pane::MatNetwork)
            }
            "vex-surface" => {
                // A torus shaded and displaced by the VEX Surface material.
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, ring, 0, Value::Float(1.3));
                docs_set(&mut app.graph, ring, 1, Value::Float(0.48));
                let material = docs_add(
                    &mut app.graph,
                    "vex_surface",
                    NodeKind::MatNetwork,
                    [250.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    material,
                    crate::shader::P_TYPE,
                    Value::Enum(1),
                );
                docs_set(
                    &mut app.graph,
                    material,
                    crate::shader::P_VEXPRESSION,
                    Value::Text(crate::shader::DEFAULT_VEX_SURFACE.to_string()),
                );
                docs_set(
                    &mut app.graph,
                    material,
                    crate::shader::P_DISPLACE,
                    Value::Enum(1),
                );
                docs_set(
                    &mut app.graph,
                    material,
                    crate::shader::P_DISPLACEMENT,
                    Value::Text(crate::shader::DEFAULT_VEX_DISPLACEMENT.to_string()),
                );
                docs_set(
                    &mut app.graph,
                    material,
                    crate::shader::P_DISPLACEMENT_SCALE,
                    Value::Float(0.25),
                );
                docs_connect(&mut app.graph, ring, material);
                app.graph.set_display(Some(material));
                app.selected = Some(material);
                Some(Pane::MatNetwork)
            }
            "vex-light" => {
                // A torus over a floor lit by a VEX light and shadow snippet.
                // The selected Light node shows both VEXpression editors and
                // their flat status lines.
                app.graph = crate::light::demo_graph();
                let light = app
                    .network_node(NodeKind::Light)
                    .expect("the VEX light demo has a light");
                app.selected = Some(light);
                None
            }
            "python-runner" => {
                // A box moved by ready.py; the selected Transform shows the
                // parameter and frame the script changed.
                let block = docs_add(&mut app.graph, "block", NodeKind::Box, [0.0, 0.0]);
                docs_set(&mut app.graph, block, 1, Value::Int(16));
                let tilt = docs_add(&mut app.graph, "tilt", NodeKind::Transform, [250.0, 0.0]);
                docs_connect(&mut app.graph, block, tilt);
                app.graph.set_display(Some(tilt));
                app.selected = Some(tilt);
                None
            }
            "top" => {
                // The default file/command graph cooks real work items.
                let ring = docs_add(&mut app.graph, "ring", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, ring, 0, Value::Float(1.2));
                docs_set(&mut app.graph, ring, 1, Value::Float(0.4));
                let schedule = docs_add(
                    &mut app.graph,
                    "schedule",
                    NodeKind::TopNetwork,
                    [250.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    schedule,
                    crate::top::P_CACHE,
                    Value::Text("target/docs-top".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    schedule,
                    1,
                    Value::Text(
                        r#"{"nodes":[{"id":1,"kind":"Range","name":"frames","values":[1.0,2.0,1.0]},{"id":2,"kind":"Wedge","name":"wedge","variable":"wedge","values":[1.0,2.0],"inputs":[1]},{"id":3,"kind":"Geometry","name":"geo","pattern":"Box","attribute":"geo_$F4_@wedge.obj","inputs":[2]},{"id":4,"kind":"Render","name":"render","pattern":"Torus","attribute":"render_$F4_@wedge.png","values":[128.0,96.0],"inputs":[2]},{"id":5,"kind":"Merge","name":"all","inputs":[3,4]}],"output":5}"#
                            .to_string(),
                    ),
                );
                let tilt = docs_add(&mut app.graph, "tilt", NodeKind::Transform, [500.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tilt,
                    1,
                    Value::Vec3(glam::Vec3::new(16.0, 0.0, 0.0)),
                );
                let tint = docs_add(&mut app.graph, "tint", NodeKind::Color, [750.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    tint,
                    0,
                    Value::Color(glam::Vec3::new(0.22, 0.52, 0.66)),
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    1,
                    Value::Color(glam::Vec3::new(0.96, 0.74, 0.42)),
                );
                docs_connect(&mut app.graph, ring, schedule);
                docs_connect(&mut app.graph, schedule, tilt);
                docs_connect(&mut app.graph, tilt, tint);
                app.graph.set_display(Some(tint));
                app.selected = Some(schedule);
                Some(Pane::TopNetwork)
            }
            "python-panels" => {
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                let xform = docs_add(&mut app.graph, "xform", NodeKind::Transform, [240.0, 0.0]);
                let color = docs_add(&mut app.graph, "color", NodeKind::Color, [480.0, 0.0]);
                docs_connect(&mut app.graph, grid, xform);
                docs_connect(&mut app.graph, xform, color);
                app.graph.set_display(Some(color));
                app.selected = Some(grid);
                Some(Pane::PythonPanel("resolution".to_string()))
            }
            "hscript" => {
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                let xform = docs_add(&mut app.graph, "xform", NodeKind::Transform, [240.0, 0.0]);
                let color = docs_add(&mut app.graph, "color", NodeKind::Color, [480.0, 0.0]);
                docs_connect(&mut app.graph, grid, xform);
                docs_connect(&mut app.graph, xform, color);
                app.graph.set_display(Some(color));
                app.selected = Some(grid);
                Some(Pane::Console)
            }
            "lights" => {
                // A disk area light linked to the left ball and the floor, plus
                // a cool spot linked to the right ball. The selected ObjLight
                // shows units, shape, penumbra, falloff and the linker.
                let floor = docs_add(&mut app.graph, "floor", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    floor,
                    0,
                    Value::Vec3(glam::Vec3::new(18.0, 0.0, 18.0)),
                );
                docs_set(&mut app.graph, floor, 1, Value::Int(40));
                let floor_color =
                    docs_add(&mut app.graph, "floor_color", NodeKind::Color, [210.0, 0.0]);
                for index in [0, 1] {
                    docs_set(
                        &mut app.graph,
                        floor_color,
                        index,
                        Value::Color(glam::Vec3::new(0.12, 0.14, 0.18)),
                    );
                }
                docs_set(&mut app.graph, floor_color, 2, Value::Enum(1));
                docs_connect(&mut app.graph, floor, floor_color);
                let left = docs_add(&mut app.graph, "ball_left", NodeKind::Sphere, [0.0, 120.0]);
                docs_set(&mut app.graph, left, 0, Value::Float(0.62));
                let left_move = docs_add(
                    &mut app.graph,
                    "shift_left",
                    NodeKind::Transform,
                    [190.0, 120.0],
                );
                docs_set(
                    &mut app.graph,
                    left_move,
                    0,
                    Value::Vec3(glam::Vec3::new(-1.25, 0.7, 0.0)),
                );
                docs_connect(&mut app.graph, left, left_move);
                let right = docs_add(&mut app.graph, "ball_right", NodeKind::Sphere, [0.0, 240.0]);
                docs_set(&mut app.graph, right, 0, Value::Float(0.62));
                let right_move = docs_add(
                    &mut app.graph,
                    "shift_right",
                    NodeKind::Transform,
                    [190.0, 240.0],
                );
                docs_set(
                    &mut app.graph,
                    right_move,
                    0,
                    Value::Vec3(glam::Vec3::new(1.35, 0.7, -0.1)),
                );
                docs_connect(&mut app.graph, right, right_move);
                let left_color = docs_add(
                    &mut app.graph,
                    "left_color",
                    NodeKind::Color,
                    [330.0, 120.0],
                );
                for index in [0, 1] {
                    docs_set(
                        &mut app.graph,
                        left_color,
                        index,
                        Value::Color(glam::Vec3::new(0.24, 0.27, 0.34)),
                    );
                }
                docs_set(&mut app.graph, left_color, 2, Value::Enum(1));
                docs_connect(&mut app.graph, left_move, left_color);
                let right_color = docs_add(
                    &mut app.graph,
                    "right_color",
                    NodeKind::Color,
                    [330.0, 240.0],
                );
                for index in [0, 1] {
                    docs_set(
                        &mut app.graph,
                        right_color,
                        index,
                        Value::Color(glam::Vec3::new(0.24, 0.27, 0.34)),
                    );
                }
                docs_set(&mut app.graph, right_color, 2, Value::Enum(1));
                docs_connect(&mut app.graph, right_move, right_color);
                let merge = docs_add(&mut app.graph, "merge", NodeKind::Merge, [480.0, 120.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(3));
                app.graph.connect(floor_color, merge, 0);
                app.graph.connect(left_color, merge, 1);
                app.graph.connect(right_color, merge, 2);
                app.graph.set_display(Some(merge));
                let area = docs_add(&mut app.graph, "area_key", NodeKind::ObjLight, [0.0, 380.0]);
                docs_set(
                    &mut app.graph,
                    area,
                    1,
                    Value::Vec3(glam::Vec3::new(1.2, 3.2, 2.4)),
                );
                docs_set(
                    &mut app.graph,
                    area,
                    2,
                    Value::Vec3(glam::Vec3::new(-55.0, 20.0, 0.0)),
                );
                docs_set(&mut app.graph, area, 6, Value::Enum(3));
                docs_set(
                    &mut app.graph,
                    area,
                    7,
                    Value::Color(glam::Vec3::new(1.0, 0.9, 0.76)),
                );
                docs_set(&mut app.graph, area, 8, Value::Float(0.12));
                docs_set(&mut app.graph, area, 10, Value::Float(1.6));
                docs_set(&mut app.graph, area, 15, Value::Float(3.0));
                docs_set(&mut app.graph, area, 16, Value::Float(2.0));
                docs_set(&mut app.graph, area, 17, Value::Enum(1));
                docs_set(&mut app.graph, area, 18, Value::Enum(1));
                docs_set(&mut app.graph, area, 19, Value::Float(0.45));
                docs_set(
                    &mut app.graph,
                    area,
                    20,
                    Value::Text("ball_*,floor".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    area,
                    21,
                    Value::Text("ball_right".to_string()),
                );
                let spot = docs_add(&mut app.graph, "spot_fill", NodeKind::Light, [220.0, 380.0]);
                docs_set(&mut app.graph, spot, 0, Value::Enum(1));
                docs_set(
                    &mut app.graph,
                    spot,
                    1,
                    Value::Color(glam::Vec3::new(0.42, 0.62, 1.0)),
                );
                docs_set(&mut app.graph, spot, 2, Value::Float(1.1));
                docs_set(
                    &mut app.graph,
                    spot,
                    3,
                    Value::Vec3(glam::Vec3::new(-2.6, 3.0, 2.2)),
                );
                docs_set(
                    &mut app.graph,
                    spot,
                    4,
                    Value::Vec3(glam::Vec3::new(0.8, 0.4, 0.0)),
                );
                docs_set(&mut app.graph, spot, 5, Value::Float(30.0));
                docs_set(&mut app.graph, spot, 14, Value::Float(0.65));
                docs_set(&mut app.graph, spot, 15, Value::Float(2.0));
                docs_set(
                    &mut app.graph,
                    spot,
                    16,
                    Value::Text("ball_right".to_string()),
                );
                let camera = docs_add(&mut app.graph, "camera", NodeKind::Camera, [440.0, 380.0]);
                docs_set(
                    &mut app.graph,
                    camera,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 2.6, 6.4)),
                );
                docs_set(
                    &mut app.graph,
                    camera,
                    1,
                    Value::Vec3(glam::Vec3::new(0.0, 0.65, 0.0)),
                );
                app.graph.active_camera = Some(camera);
                app.selected = Some(area);
                None
            }
            "env-light" => {
                // A sunset equirectangular HDR map lights a white ball on a
                // grey floor. The selected Environment light shows the map
                // path, intensity, rotation, tint and the fallback color.
                let floor = docs_add(&mut app.graph, "floor", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    floor,
                    0,
                    Value::Vec3(glam::Vec3::new(24.0, 0.0, 24.0)),
                );
                docs_set(&mut app.graph, floor, 1, Value::Int(48));
                let floor_color =
                    docs_add(&mut app.graph, "floor_color", NodeKind::Color, [210.0, 0.0]);
                for index in [0, 1] {
                    docs_set(
                        &mut app.graph,
                        floor_color,
                        index,
                        Value::Color(glam::Vec3::new(0.34, 0.36, 0.40)),
                    );
                }
                docs_set(&mut app.graph, floor_color, 2, Value::Enum(1));
                docs_set(&mut app.graph, floor_color, 3, Value::Enum(1));
                docs_connect(&mut app.graph, floor, floor_color);
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 140.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(0.9));
                let ball_move = docs_add(
                    &mut app.graph,
                    "ball_move",
                    NodeKind::Transform,
                    [190.0, 140.0],
                );
                docs_set(
                    &mut app.graph,
                    ball_move,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 0.9, 0.0)),
                );
                docs_connect(&mut app.graph, ball, ball_move);
                let merge = docs_add(&mut app.graph, "merge", NodeKind::Merge, [380.0, 60.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(2));
                app.graph.connect(floor_color, merge, 0);
                app.graph.connect(ball_move, merge, 1);
                app.graph.set_display(Some(merge));
                let light = docs_add(&mut app.graph, "env_light", NodeKind::Light, [0.0, 320.0]);
                docs_set(&mut app.graph, light, 0, Value::Enum(5));
                docs_set(
                    &mut app.graph,
                    light,
                    1,
                    Value::Color(glam::Vec3::new(1.0, 0.55, 0.3)),
                );
                docs_set(&mut app.graph, light, 2, Value::Float(2.5));
                docs_set(
                    &mut app.graph,
                    light,
                    18,
                    Value::Text("docs/shots/env-light/sky.hdr".to_string()),
                );
                docs_set(&mut app.graph, light, 19, Value::Float(1.0));
                docs_set(&mut app.graph, light, 20, Value::Float(12.0));
                docs_set(
                    &mut app.graph,
                    light,
                    21,
                    Value::Color(glam::Vec3::new(1.0, 0.97, 0.92)),
                );
                let camera = docs_add(&mut app.graph, "camera", NodeKind::Camera, [280.0, 320.0]);
                docs_set(
                    &mut app.graph,
                    camera,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 2.6, 8.8)),
                );
                docs_set(
                    &mut app.graph,
                    camera,
                    1,
                    Value::Vec3(glam::Vec3::new(0.0, 0.95, 0.0)),
                );
                app.graph.active_camera = Some(camera);
                app.selected = Some(light);
                None
            }
            "queue" => {
                // The local render farm queue with done, running, paused,
                // failed and blocked jobs from the same queue engine the
                // server runs.
                app.farm.snapshot = Some(crate::farm::preview_snapshot());
                app.farm.selected = Some(2);
                app.farm.message =
                    "connected to 127.0.0.1:8765 · 5 job(s) · 2 worker(s)".to_string();
                None
            }
            "bgeo" => {
                // A mixed quad and triangle mesh imported from a .bgeo file by
                // the File SOP. The selected node shows the file path and the
                // spreadsheet shows the imported point attributes and groups.
                let file = docs_add(&mut app.graph, "bgeo_import", NodeKind::File, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    file,
                    0,
                    Value::Text("docs/shots/bgeo/scene.bgeo".to_string()),
                );
                app.graph.set_display(Some(file));
                app.selected = Some(file);
                app.network.fit = true;
                app.spreadsheet_mode = SpreadsheetMode::Points;
                Some(Pane::GeometrySpreadsheet)
            }
            "camera-effects" => {
                // Two balls at different depths with the Camera node selected,
                // so the Parameters pane shows Focus distance and F-stop.
                let near = docs_add(&mut app.graph, "near", NodeKind::Sphere, [0.0, 0.0]);
                docs_set(&mut app.graph, near, 0, Value::Float(0.35));
                let near_move = docs_add(
                    &mut app.graph,
                    "near_move",
                    NodeKind::Transform,
                    [190.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    near_move,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 0.0, 1.5)),
                );
                docs_connect(&mut app.graph, near, near_move);
                let far = docs_add(&mut app.graph, "far", NodeKind::Sphere, [0.0, 130.0]);
                docs_set(&mut app.graph, far, 0, Value::Float(0.6));
                let far_move = docs_add(
                    &mut app.graph,
                    "far_move",
                    NodeKind::Transform,
                    [190.0, 130.0],
                );
                docs_set(
                    &mut app.graph,
                    far_move,
                    0,
                    Value::Vec3(glam::Vec3::new(1.6, 0.5, -1.0)),
                );
                docs_connect(&mut app.graph, far, far_move);
                let merge = docs_add(&mut app.graph, "merge", NodeKind::Merge, [380.0, 40.0]);
                app.graph.connect(near_move, merge, 0);
                app.graph.connect(far_move, merge, 1);
                app.graph.set_display(Some(merge));
                let camera = docs_add(&mut app.graph, "camera", NodeKind::Camera, [0.0, 260.0]);
                docs_set(
                    &mut app.graph,
                    camera,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 0.0, 6.0)),
                );
                docs_set(&mut app.graph, camera, 5, Value::Float(4.5));
                docs_set(&mut app.graph, camera, 6, Value::Float(2.8));
                app.graph.active_camera = Some(camera);
                app.selected = Some(camera);
                app.graph.render.focus_distance = 4.5;
                app.graph.render.f_stop = 2.8;
                app.graph.render.shutter = 0.5;
                app.graph.render.motion_samples = 8;
                None
            }
            "render-output" => {
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 0.0]);
                let rop = docs_add(
                    &mut app.graph,
                    "render_rop",
                    NodeKind::RenderRop,
                    [240.0, 0.0],
                );
                docs_connect(&mut app.graph, ball, rop);
                app.graph.set_display(Some(rop));
                app.selected = Some(rop);
                app.render_pane = RenderPaneState {
                    pattern: "docs/shots/render-output/beauty.$F4.exr".to_string(),
                    start: 1,
                    end: 4,
                    step: 1,
                    format: 1,
                    precision: 0,
                    aov_normal: true,
                    aov_depth: true,
                    aov_position: false,
                    aov_object_id: true,
                    aov_albedo: false,
                    aov_layers: true,
                    overwrite: false,
                    width: 960,
                    height: 540,
                    samples: 8,
                    path_trace: false,
                    bounces: 4,
                    focus_distance: 6.0,
                    f_stop: 2.8,
                    shutter: 0.5,
                    motion_samples: 8,
                    message: "Ready · frames 1-4 · EXR half · 2 AOV layers".to_string(),
                };
                Some(Pane::Render)
            }
            "workbench" => None,
            "settings" => None,
            "about" => None,
            "addons" => {
                // The trial add-on from examples/addons, installed in memory
                // and feeding one node: the Add-ons pane lists the asset with
                // its operators and templates, the Parameters pane shows the
                // template-driven controls, and the network has the node.
                app.seed_demo_addon();
                let asset = app.addons[0].clone();
                let operator = asset.operators[0].clone();
                let base = docs_add(&mut app.graph, "box", NodeKind::Box, [0.0, 0.0]);
                let addon =
                    app.graph
                        .add_addon_node(&asset.id, &asset.file_name, &operator, [210.0, 0.0]);
                docs_connect(&mut app.graph, base, addon);
                app.graph.set_display(Some(addon));
                app.selected = Some(addon);
                app.network.fit = true;
                app.addons_message = "Installed stream_trial.hda from examples/addons".to_string();
                Some(Pane::Addons)
            }
            "spline-draw" => {
                // A spline network being drawn: placed lone vertices first,
                // then pen curves through them. The Pen tool is active and the
                // network node is selected so its Points and Curves show.
                let net = docs_add(
                    &mut app.graph,
                    "spline_net",
                    NodeKind::SplineNetwork,
                    [0.0, 0.0],
                );
                docs_set(
                    &mut app.graph,
                    net,
                    0,
                    Value::Text(
                        "0.0, 0.0, 0.0; 1.5, 0.5, 0.6; 3.0, 0.0, 0.0; 3.4, 0.45, 1.7; 3.0, 0.0, 3.4; 1.4, 0.5, 3.0; 0.0, 0.0, 3.4; 0.6, 0.35, 1.2; 4.4, 0.35, 1.6; 4.6, 0.6, 3.0; 1.2, 0.0, 4.6; 2.8, 0.0, 4.8".to_string(),
                    ),
                );
                docs_set(
                    &mut app.graph,
                    net,
                    1,
                    Value::Text("0, 1, 2; 2, 3, 4; 4, 5, 6; 6, 7, 0; 2, 8, 9".to_string()),
                );
                app.graph.set_display(Some(net));
                app.selected = Some(net);
                app.active_tool = ViewportTool::SplinePen;
                app.hint = "Spline Pen · click placed points to draw · click the first point again to close".to_string();
                None
            }
            "spline-preview" | "spline-frozen" => {
                // A spline network with 3, 4 and 5 sided loops under Spline
                // Patches: live preview (patches and splines) or frozen
                // (logical polygon surfaces and baked spline edges).
                let net = docs_add(
                    &mut app.graph,
                    "spline_net",
                    NodeKind::SplineNetwork,
                    [0.0, 0.0],
                );
                let (points, curves) = docs_spline_patch_network();
                docs_set(&mut app.graph, net, 0, Value::Text(points));
                docs_set(&mut app.graph, net, 1, Value::Text(curves));
                let patches = docs_add(
                    &mut app.graph,
                    "patches",
                    NodeKind::SplinePatches,
                    [260.0, 0.0],
                );
                docs_set(&mut app.graph, patches, 0, Value::Int(6));
                docs_set(
                    &mut app.graph,
                    patches,
                    1,
                    Value::Bool(what == "spline-frozen"),
                );
                docs_connect(&mut app.graph, net, patches);
                app.graph.set_display(Some(patches));
                app.selected = Some(patches);
                if what == "spline-frozen" {
                    app.spreadsheet_mode = SpreadsheetMode::Primitives;
                    Some(Pane::GeometrySpreadsheet)
                } else {
                    None
                }
            }
            "curve-tools" => {
                // Three Curve Edit tools in one viewport: Smooth, Carve and
                // Convert to Polygons, each fed by its own spline row.
                let wave_a = docs_add(&mut app.graph, "wave", NodeKind::SplineNetwork, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    wave_a,
                    0,
                    Value::Text(docs_wave_points(0.4)),
                );
                docs_set(
                    &mut app.graph,
                    wave_a,
                    1,
                    Value::Text("0, 1, 2, 3, 4, 5".to_string()),
                );
                let smooth = docs_add(&mut app.graph, "smooth", NodeKind::CurveEdit, [230.0, 0.0]);
                docs_set(&mut app.graph, smooth, 0, Value::Enum(8));
                docs_set(&mut app.graph, smooth, 7, Value::Int(3));
                docs_set(&mut app.graph, smooth, 8, Value::Float(0.75));
                docs_connect(&mut app.graph, wave_a, smooth);
                let wave_b = docs_add(
                    &mut app.graph,
                    "wave_cut",
                    NodeKind::SplineNetwork,
                    [0.0, 170.0],
                );
                docs_set(
                    &mut app.graph,
                    wave_b,
                    0,
                    Value::Text(docs_wave_points(2.7)),
                );
                docs_set(
                    &mut app.graph,
                    wave_b,
                    1,
                    Value::Text("0, 1, 2, 3, 4, 5".to_string()),
                );
                let carve = docs_add(&mut app.graph, "carve", NodeKind::CurveEdit, [230.0, 170.0]);
                docs_set(&mut app.graph, carve, 0, Value::Enum(10));
                docs_set(&mut app.graph, carve, 5, Value::Float(0.18));
                docs_set(&mut app.graph, carve, 6, Value::Float(0.78));
                docs_connect(&mut app.graph, wave_b, carve);
                let square = docs_add(
                    &mut app.graph,
                    "square_spline",
                    NodeKind::SplinePrimitive,
                    [0.0, 340.0],
                );
                docs_set(&mut app.graph, square, 0, Value::Enum(0));
                docs_set(&mut app.graph, square, 1, Value::Float(1.0));
                let move_square = docs_add(
                    &mut app.graph,
                    "place_square",
                    NodeKind::Transform,
                    [230.0, 340.0],
                );
                docs_set(
                    &mut app.graph,
                    move_square,
                    0,
                    Value::Vec3(glam::Vec3::new(1.6, 0.0, -2.8)),
                );
                docs_connect(&mut app.graph, square, move_square);
                let to_polygons = docs_add(
                    &mut app.graph,
                    "to_polygons",
                    NodeKind::CurveEdit,
                    [460.0, 340.0],
                );
                docs_set(&mut app.graph, to_polygons, 0, Value::Enum(13));
                docs_set(&mut app.graph, to_polygons, 4, Value::Int(4));
                docs_connect(&mut app.graph, move_square, to_polygons);
                let merge = docs_add(&mut app.graph, "show", NodeKind::Merge, [700.0, 150.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(3));
                app.graph.connect(smooth, merge, 0);
                app.graph.connect(carve, merge, 1);
                app.graph.connect(to_polygons, merge, 2);
                app.graph.set_display(Some(merge));
                app.selected = Some(smooth);
                None
            }
            "remesh-modes" => {
                // One torus remeshed three ways side by side: adaptive voxel
                // shell (left), quadric edge collapse decimation (centre) and
                // isotropic remeshing (right). Three Transforms space the
                // results and a Merge shows them together; the Decimate node
                // is selected so its parameters and SOP Info card are in view.
                use crate::sop_remesh::{
                    P_ADAPTIVE, P_CURVATURE, P_EDGE, P_ITERATIONS, P_MODE, P_TARGET, P_VOXEL,
                };
                let torus = docs_add(&mut app.graph, "torus", NodeKind::Torus, [0.0, 0.0]);
                docs_set(&mut app.graph, torus, 0, Value::Float(0.85));
                docs_set(&mut app.graph, torus, 1, Value::Float(0.36));
                docs_set(&mut app.graph, torus, 2, Value::Int(40));
                docs_set(&mut app.graph, torus, 3, Value::Int(18));
                let voxel = docs_add(&mut app.graph, "voxel", NodeKind::Remesh, [230.0, -130.0]);
                docs_set(&mut app.graph, voxel, P_MODE, Value::Enum(0));
                docs_set(&mut app.graph, voxel, P_VOXEL, Value::Float(0.24));
                docs_set(&mut app.graph, voxel, P_ADAPTIVE, Value::Bool(true));
                docs_set(&mut app.graph, voxel, P_CURVATURE, Value::Float(0.07));
                let decimate =
                    docs_add(&mut app.graph, "decimate", NodeKind::Remesh, [230.0, 10.0]);
                docs_set(&mut app.graph, decimate, P_MODE, Value::Enum(1));
                docs_set(&mut app.graph, decimate, P_TARGET, Value::Int(180));
                let isotropic = docs_add(
                    &mut app.graph,
                    "isotropic",
                    NodeKind::Remesh,
                    [230.0, 150.0],
                );
                docs_set(&mut app.graph, isotropic, P_MODE, Value::Enum(2));
                docs_set(&mut app.graph, isotropic, P_EDGE, Value::Float(0.2));
                docs_set(&mut app.graph, isotropic, P_ITERATIONS, Value::Int(3));
                docs_connect(&mut app.graph, torus, voxel);
                docs_connect(&mut app.graph, torus, decimate);
                docs_connect(&mut app.graph, torus, isotropic);
                let mut merged = Vec::new();
                for (source, title, x, y) in [
                    (voxel, "move_voxel", -2.9, -130.0),
                    (decimate, "move_dec", 0.0, 10.0),
                    (isotropic, "move_iso", 2.9, 150.0),
                ] {
                    let transform =
                        docs_add(&mut app.graph, title, NodeKind::Transform, [480.0, y]);
                    docs_set(
                        &mut app.graph,
                        transform,
                        0,
                        Value::Vec3(glam::Vec3::new(x, 0.0, 0.0)),
                    );
                    docs_connect(&mut app.graph, source, transform);
                    merged.push(transform);
                }
                let merge = docs_add(&mut app.graph, "modes", NodeKind::Merge, [730.0, 10.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(3));
                for (slot, transform) in merged.into_iter().enumerate() {
                    app.graph.connect(transform, merge, slot as u32);
                }
                app.graph.set_display(Some(merge));
                app.selected = Some(decimate);
                None
            }
            "remesh-quad" => {
                // All-quad remeshing: an organic torus quad-remeshed with X
                // symmetry and curvature-adaptive density on the left, and a
                // hard-edged box quad-remeshed with Hard Edge Preservation 1
                // on the right. The organic Remesh node is selected so its
                // Quad parameters and SOP Info counts are in view.
                use crate::sop_remesh::{
                    P_ADAPTIVE_DENSITY, P_CURVATURE_SCALE, P_EDGE, P_FEATURE, P_HARD_PRESERVE,
                    P_ITERATIONS, P_MODE, P_SYMMETRY,
                };
                let torus = docs_add(&mut app.graph, "torus", NodeKind::Torus, [0.0, -80.0]);
                docs_set(&mut app.graph, torus, 0, Value::Float(0.82));
                docs_set(&mut app.graph, torus, 1, Value::Float(0.34));
                docs_set(&mut app.graph, torus, 2, Value::Int(36));
                docs_set(&mut app.graph, torus, 3, Value::Int(16));
                let quad = docs_add(
                    &mut app.graph,
                    "quad_organic",
                    NodeKind::Remesh,
                    [230.0, -80.0],
                );
                docs_set(&mut app.graph, quad, P_MODE, Value::Enum(3));
                docs_set(&mut app.graph, quad, P_EDGE, Value::Float(0.26));
                docs_set(&mut app.graph, quad, P_ITERATIONS, Value::Int(3));
                docs_set(&mut app.graph, quad, P_FEATURE, Value::Float(35.0));
                docs_set(&mut app.graph, quad, P_HARD_PRESERVE, Value::Float(1.0));
                docs_set(&mut app.graph, quad, P_SYMMETRY, Value::Enum(1));
                docs_set(&mut app.graph, quad, P_ADAPTIVE_DENSITY, Value::Bool(true));
                docs_set(&mut app.graph, quad, P_CURVATURE_SCALE, Value::Float(0.7));
                docs_connect(&mut app.graph, torus, quad);
                let cube = docs_add(&mut app.graph, "box", NodeKind::Box, [0.0, 80.0]);
                docs_set(
                    &mut app.graph,
                    cube,
                    0,
                    Value::Vec3(glam::Vec3::new(1.3, 1.3, 1.3)),
                );
                docs_set(&mut app.graph, cube, 1, Value::Int(1));
                let box_quad =
                    docs_add(&mut app.graph, "quad_box", NodeKind::Remesh, [230.0, 80.0]);
                docs_set(&mut app.graph, box_quad, P_MODE, Value::Enum(3));
                docs_set(&mut app.graph, box_quad, P_EDGE, Value::Float(0.26));
                docs_set(&mut app.graph, box_quad, P_ITERATIONS, Value::Int(3));
                docs_set(&mut app.graph, box_quad, P_FEATURE, Value::Float(35.0));
                docs_set(&mut app.graph, box_quad, P_HARD_PRESERVE, Value::Float(1.0));
                docs_set(&mut app.graph, box_quad, P_SYMMETRY, Value::Enum(0));
                docs_set(
                    &mut app.graph,
                    box_quad,
                    P_ADAPTIVE_DENSITY,
                    Value::Bool(false),
                );
                docs_connect(&mut app.graph, cube, box_quad);
                let tint_torus = docs_add(
                    &mut app.graph,
                    "tint_torus",
                    NodeKind::Color,
                    [350.0, -80.0],
                );
                docs_set(
                    &mut app.graph,
                    tint_torus,
                    0,
                    Value::Color(glam::Vec3::new(0.18, 0.50, 0.72)),
                );
                docs_set(&mut app.graph, tint_torus, 2, Value::Enum(1));
                docs_connect(&mut app.graph, quad, tint_torus);
                let tint_box = docs_add(&mut app.graph, "tint_box", NodeKind::Color, [350.0, 80.0]);
                docs_set(
                    &mut app.graph,
                    tint_box,
                    0,
                    Value::Color(glam::Vec3::new(0.90, 0.58, 0.24)),
                );
                docs_set(&mut app.graph, tint_box, 2, Value::Enum(1));
                docs_connect(&mut app.graph, box_quad, tint_box);
                let move_torus = docs_add(
                    &mut app.graph,
                    "move_torus",
                    NodeKind::Transform,
                    [470.0, -80.0],
                );
                docs_set(
                    &mut app.graph,
                    move_torus,
                    0,
                    Value::Vec3(glam::Vec3::new(-1.5, 0.0, 0.0)),
                );
                docs_connect(&mut app.graph, tint_torus, move_torus);
                let move_box = docs_add(
                    &mut app.graph,
                    "move_box",
                    NodeKind::Transform,
                    [470.0, 80.0],
                );
                docs_set(
                    &mut app.graph,
                    move_box,
                    0,
                    Value::Vec3(glam::Vec3::new(1.5, 0.0, 0.0)),
                );
                docs_connect(&mut app.graph, tint_box, move_box);
                let merge = docs_add(
                    &mut app.graph,
                    "quad_remeshes",
                    NodeKind::Merge,
                    [710.0, 0.0],
                );
                docs_set(&mut app.graph, merge, 0, Value::Int(2));
                app.graph.connect(move_torus, merge, 0);
                app.graph.connect(move_box, merge, 1);
                app.graph.set_display(Some(merge));
                app.selected = Some(quad);
                app.docs_param_width = 510.0;
                None
            }
            "subdivision-cage" => {
                // Box under Catmull-Clark subdivision with Smooth + Cage
                // display: the smooth surface with the control cage over it.
                let cube = docs_add(&mut app.graph, "cage", NodeKind::Box, [0.0, 0.0]);
                docs_set(&mut app.graph, cube, 0, Value::Vec3(glam::Vec3::splat(2.4)));
                let subdiv = docs_add(
                    &mut app.graph,
                    "subdiv",
                    NodeKind::Subdivision,
                    [250.0, 0.0],
                );
                docs_set(&mut app.graph, subdiv, 0, Value::Enum(0));
                docs_set(&mut app.graph, subdiv, 1, Value::Int(2));
                docs_set(&mut app.graph, subdiv, 2, Value::Enum(0));
                docs_set(&mut app.graph, subdiv, 7, Value::Enum(2));
                docs_connect(&mut app.graph, cube, subdiv);
                app.graph.set_display(Some(subdiv));
                app.selected = Some(subdiv);
                None
            }
            "subdivision-smooth" => {
                // Box under Catmull-Clark subdivision on its limit surface
                // with the plain Smooth display: the cage is gone and the
                // surface has settled on the limit shape.
                let cube = docs_add(&mut app.graph, "cage", NodeKind::Box, [0.0, 0.0]);
                docs_set(&mut app.graph, cube, 0, Value::Vec3(glam::Vec3::splat(2.6)));
                let subdiv = docs_add(
                    &mut app.graph,
                    "subdiv",
                    NodeKind::Subdivision,
                    [250.0, 0.0],
                );
                docs_set(&mut app.graph, subdiv, 0, Value::Enum(0));
                docs_set(&mut app.graph, subdiv, 1, Value::Int(3));
                docs_set(&mut app.graph, subdiv, 2, Value::Enum(1));
                docs_set(&mut app.graph, subdiv, 7, Value::Enum(0));
                docs_connect(&mut app.graph, cube, subdiv);
                app.graph.set_display(Some(subdiv));
                app.selected = Some(subdiv);
                None
            }
            "rigging-pose" => {
                // A subdivided box is captured to a five joint skeleton. Rig
                // Pose swings joint 1 with FK and aims the tip with IK, and
                // the stored `sway` clip turns the root at frame 24. Point
                // Deform skins the captured box and Merge shows it with the
                // posed skeleton, FK and IK handles.
                use crate::rigging::{
                    A_GRAPH, C_FALLOFF, C_MAX, R_CLIP, R_FK_JOINT, R_IK, R_IK_CHAIN, R_IK_ITER,
                    R_IK_JOINT, R_IK_TARGET, R_ROTATE, SK_JOINTS, SK_PARENT, SK_RADIUS, SK_ROOT,
                    SK_SPACING,
                };
                let skeleton = docs_add(&mut app.graph, "skeleton", NodeKind::Skeleton, [0.0, 0.0]);
                docs_set(&mut app.graph, skeleton, SK_JOINTS, Value::Int(5));
                docs_set(&mut app.graph, skeleton, SK_SPACING, Value::Float(0.55));
                docs_set(&mut app.graph, skeleton, SK_PARENT, Value::Enum(0));
                docs_set(
                    &mut app.graph,
                    skeleton,
                    SK_ROOT,
                    Value::Vec3(glam::Vec3::new(0.0, -1.05, 0.0)),
                );
                docs_set(&mut app.graph, skeleton, SK_RADIUS, Value::Float(0.085));
                let body = docs_add(&mut app.graph, "body", NodeKind::Box, [0.0, 160.0]);
                docs_set(
                    &mut app.graph,
                    body,
                    0,
                    Value::Vec3(glam::Vec3::new(0.92, 2.2, 0.72)),
                );
                docs_set(&mut app.graph, body, 1, Value::Int(6));
                let tint = docs_add(
                    &mut app.graph,
                    "skin_colour",
                    NodeKind::Color,
                    [210.0, 160.0],
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    0,
                    Value::Color(glam::Vec3::new(0.42, 0.60, 0.86)),
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    1,
                    Value::Color(glam::Vec3::new(0.42, 0.60, 0.86)),
                );
                docs_set(&mut app.graph, tint, 2, Value::Enum(1));
                docs_connect(&mut app.graph, body, tint);
                let capture = docs_add(&mut app.graph, "capture", NodeKind::Capture, [330.0, 90.0]);
                docs_set(&mut app.graph, capture, C_MAX, Value::Int(4));
                docs_set(&mut app.graph, capture, C_FALLOFF, Value::Float(2.4));
                docs_connect(&mut app.graph, tint, capture);
                app.graph.connect(skeleton, capture, 1);
                let pose = docs_add(
                    &mut app.graph,
                    "rig_pose",
                    NodeKind::RigPose,
                    [330.0, 260.0],
                );
                docs_set(
                    &mut app.graph,
                    pose,
                    R_CLIP,
                    Value::Text("sway".to_string()),
                );
                docs_set(&mut app.graph, pose, R_FK_JOINT, Value::Int(1));
                docs_set(
                    &mut app.graph,
                    pose,
                    R_ROTATE,
                    Value::Vec3(glam::Vec3::new(0.0, 0.0, 22.0)),
                );
                docs_set(&mut app.graph, pose, R_IK, Value::Bool(true));
                docs_set(&mut app.graph, pose, R_IK_JOINT, Value::Int(4));
                docs_set(
                    &mut app.graph,
                    pose,
                    R_IK_TARGET,
                    Value::Vec3(glam::Vec3::new(0.45, 0.35, 0.0)),
                );
                docs_set(&mut app.graph, pose, R_IK_CHAIN, Value::Int(3));
                docs_set(&mut app.graph, pose, R_IK_ITER, Value::Int(32));
                docs_connect(&mut app.graph, skeleton, pose);
                let deform = docs_add(
                    &mut app.graph,
                    "point_deform",
                    NodeKind::PointDeform,
                    [560.0, 130.0],
                );
                docs_connect(&mut app.graph, capture, deform);
                app.graph.connect(pose, deform, 1);
                // The skeleton and its handles sit beside the skinned body so
                // the bones, the FK handle and the IK target are all in view.
                let rig_view = docs_add(
                    &mut app.graph,
                    "rig_view",
                    NodeKind::Transform,
                    [560.0, 300.0],
                );
                docs_set(
                    &mut app.graph,
                    rig_view,
                    0,
                    Value::Vec3(glam::Vec3::new(1.15, 0.0, 0.0)),
                );
                docs_connect(&mut app.graph, pose, rig_view);
                let result = docs_add(&mut app.graph, "result", NodeKind::Merge, [820.0, 130.0]);
                docs_connect(&mut app.graph, deform, result);
                app.graph.connect(rig_view, result, 1);
                // The scene clip that Rig Pose plays at the current frame.
                app.graph.apex.clips.push(
                    crate::rigging::make_clip(
                        "sway",
                        "0:1:0,0,0; 0:24:0,0,8; 0:48:0,0,0",
                        1.0,
                        48.0,
                        24.0,
                        true,
                    )
                    .expect("docs sway clip"),
                );
                app.graph.set_display(Some(result));
                app.selected = Some(pose);
                None
            }
            "rigging-apex" => {
                // The APEX graph on the canvas swings the root and middle
                // joints with waves and aims the tip joint at a target with IK.
                // Point Deform skins the captured box to the APEX posed
                // skeleton; the scene also stores a `walk` clip for the pane.
                use crate::rigging::{
                    A_FRAME, A_GRAPH, C_FALLOFF, C_MAX, SK_JOINTS, SK_PARENT, SK_RADIUS, SK_ROOT,
                    SK_SPACING,
                };
                let skeleton = docs_add(&mut app.graph, "skeleton", NodeKind::Skeleton, [0.0, 0.0]);
                docs_set(&mut app.graph, skeleton, SK_JOINTS, Value::Int(5));
                docs_set(&mut app.graph, skeleton, SK_SPACING, Value::Float(0.55));
                docs_set(&mut app.graph, skeleton, SK_PARENT, Value::Enum(0));
                docs_set(
                    &mut app.graph,
                    skeleton,
                    SK_ROOT,
                    Value::Vec3(glam::Vec3::new(0.0, -1.05, 0.0)),
                );
                docs_set(&mut app.graph, skeleton, SK_RADIUS, Value::Float(0.085));
                let body = docs_add(&mut app.graph, "body", NodeKind::Box, [0.0, 160.0]);
                docs_set(
                    &mut app.graph,
                    body,
                    0,
                    Value::Vec3(glam::Vec3::new(0.92, 2.2, 0.72)),
                );
                docs_set(&mut app.graph, body, 1, Value::Int(6));
                let tint = docs_add(
                    &mut app.graph,
                    "skin_colour",
                    NodeKind::Color,
                    [210.0, 160.0],
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    0,
                    Value::Color(glam::Vec3::new(0.86, 0.72, 0.52)),
                );
                docs_set(
                    &mut app.graph,
                    tint,
                    1,
                    Value::Color(glam::Vec3::new(0.86, 0.72, 0.52)),
                );
                docs_set(&mut app.graph, tint, 2, Value::Enum(1));
                docs_connect(&mut app.graph, body, tint);
                let capture = docs_add(&mut app.graph, "capture", NodeKind::Capture, [330.0, 90.0]);
                docs_set(&mut app.graph, capture, C_MAX, Value::Int(4));
                docs_set(&mut app.graph, capture, C_FALLOFF, Value::Float(2.4));
                docs_connect(&mut app.graph, tint, capture);
                app.graph.connect(skeleton, capture, 1);
                let apex_node = docs_add(
                    &mut app.graph,
                    "apex_rig",
                    NodeKind::ApexRig,
                    [330.0, 260.0],
                );
                docs_set(
                    &mut app.graph,
                    apex_node,
                    A_GRAPH,
                    Value::Text(crate::apex::demo_graph().to_text()),
                );
                docs_set(&mut app.graph, apex_node, A_FRAME, Value::Float(24.0));
                docs_connect(&mut app.graph, skeleton, apex_node);
                let deform = docs_add(
                    &mut app.graph,
                    "point_deform",
                    NodeKind::PointDeform,
                    [560.0, 130.0],
                );
                docs_connect(&mut app.graph, capture, deform);
                app.graph.connect(apex_node, deform, 1);
                let result = docs_add(&mut app.graph, "result", NodeKind::Merge, [800.0, 130.0]);
                docs_connect(&mut app.graph, deform, result);
                app.graph.connect(apex_node, result, 1);
                app.graph.apex.clips.push(
                    crate::rigging::make_clip(
                        "walk",
                        "0:1:0,0,0; 0:24:0,0,20; 1:1:0,0,0; 1:12:0,0,-28; 1:24:0,0,0; 2:1:0,0,0; 2:24:0,0,16",
                        1.0,
                        24.0,
                        24.0,
                        true,
                    )
                    .expect("docs walk clip"),
                );
                app.graph.set_display(Some(result));
                app.selected = Some(apex_node);
                Some(Pane::ApexRig)
            }
            "hair-groom" => {
                // A fur ball grown from a sphere, swept with a comb, gathered
                // into clumps, roughened with frizz, tapered with Hair Width
                // and interpolated to the full strand count. A Fur CVEX node
                // with a fur_shader entry writes the root-to-tip colour that
                // shades the ribbons in the viewport and the still renderer.
                use crate::groom::{
                    HC_DIRECTION, HC_FALLOFF, HC_GROUP, HC_MASK, HC_STRENGTH, HF_AMPLITUDE,
                    HF_FALLOFF, HF_FREQUENCY, HF_GROUP, HF_MASK, HF_SEED, HG_DENSITY, HG_DROOP,
                    HG_LENGTH, HG_LENGTH_VARIANCE, HG_LIFT, HG_SEED, HG_SEGMENTS, HG_TIP_WIDTH,
                    HG_WIDTH, HI_GROUP, HI_HAIR_COUNT, HI_MASK, HI_SEED, HI_SEGMENTS, HL_CLUMPS,
                    HL_FALLOFF, HL_GROUP, HL_MASK, HL_SHAPE, HL_STRENGTH, HW_GROUP, HW_MASK,
                    HW_TIP_WIDTH, HW_WIDTH,
                };
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 80.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(0.55));
                docs_set(&mut app.graph, ball, 1, Value::Int(32));
                let grow = docs_add(&mut app.graph, "grow", NodeKind::HairGrow, [220.0, 80.0]);
                docs_set(&mut app.graph, grow, HG_DENSITY, Value::Float(260.0));
                docs_set(&mut app.graph, grow, HG_SEGMENTS, Value::Int(10));
                docs_set(&mut app.graph, grow, HG_LENGTH, Value::Float(0.42));
                docs_set(&mut app.graph, grow, HG_LENGTH_VARIANCE, Value::Float(0.35));
                docs_set(&mut app.graph, grow, HG_WIDTH, Value::Float(0.007));
                docs_set(&mut app.graph, grow, HG_TIP_WIDTH, Value::Float(0.0008));
                docs_set(&mut app.graph, grow, HG_LIFT, Value::Float(1.0));
                docs_set(&mut app.graph, grow, HG_DROOP, Value::Float(0.45));
                docs_set(&mut app.graph, grow, HG_SEED, Value::Int(7));
                let comb = docs_add(&mut app.graph, "comb", NodeKind::HairComb, [440.0, 80.0]);
                docs_set(
                    &mut app.graph,
                    comb,
                    HC_DIRECTION,
                    Value::Vec3(glam::Vec3::new(1.0, -0.15, 0.2)),
                );
                docs_set(&mut app.graph, comb, HC_STRENGTH, Value::Float(55.0));
                docs_set(&mut app.graph, comb, HC_FALLOFF, Value::Float(1.3));
                docs_set(
                    &mut app.graph,
                    comb,
                    HC_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, comb, HC_GROUP, Value::Text(String::new()));
                let clump = docs_add(&mut app.graph, "clump", NodeKind::HairClump, [660.0, 80.0]);
                docs_set(&mut app.graph, clump, HL_CLUMPS, Value::Int(26));
                docs_set(&mut app.graph, clump, HL_STRENGTH, Value::Float(0.75));
                docs_set(&mut app.graph, clump, HL_FALLOFF, Value::Float(2.0));
                docs_set(&mut app.graph, clump, HL_SHAPE, Value::Float(0.55));
                docs_set(
                    &mut app.graph,
                    clump,
                    HL_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, clump, HL_GROUP, Value::Text(String::new()));
                let frizz = docs_add(&mut app.graph, "frizz", NodeKind::HairFrizz, [880.0, 80.0]);
                docs_set(&mut app.graph, frizz, HF_AMPLITUDE, Value::Float(0.02));
                docs_set(&mut app.graph, frizz, HF_FREQUENCY, Value::Float(9.0));
                docs_set(&mut app.graph, frizz, HF_FALLOFF, Value::Float(1.6));
                docs_set(&mut app.graph, frizz, HF_SEED, Value::Int(5));
                docs_set(
                    &mut app.graph,
                    frizz,
                    HF_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, frizz, HF_GROUP, Value::Text(String::new()));
                let width = docs_add(&mut app.graph, "width", NodeKind::HairWidth, [1100.0, 80.0]);
                docs_set(&mut app.graph, width, HW_WIDTH, Value::Float(0.0075));
                docs_set(&mut app.graph, width, HW_TIP_WIDTH, Value::Float(0.0007));
                docs_set(
                    &mut app.graph,
                    width,
                    HW_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, width, HW_GROUP, Value::Text(String::new()));
                let interp = docs_add(
                    &mut app.graph,
                    "interpolate",
                    NodeKind::HairInterp,
                    [1320.0, 80.0],
                );
                docs_set(&mut app.graph, interp, HI_HAIR_COUNT, Value::Int(4200));
                docs_set(&mut app.graph, interp, HI_SEGMENTS, Value::Int(10));
                docs_set(&mut app.graph, interp, HI_SEED, Value::Int(3));
                docs_set(
                    &mut app.graph,
                    interp,
                    HI_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, interp, HI_GROUP, Value::Text(String::new()));
                let fur = docs_add(
                    &mut app.graph,
                    "fur_shader",
                    NodeKind::CvexFur,
                    [1540.0, 80.0],
                );
                docs_set(
                    &mut app.graph,
                    fur,
                    0,
                    Value::Text(
                        "void fur_shader() {\n    float t = @curveu;\n    @Cd = {0.12 + 0.62 * t, 0.06 + 0.40 * t, 0.025 + 0.20 * t};\n    @fur_tip = t;\n}"
                            .to_string(),
                    ),
                );
                docs_set(&mut app.graph, fur, 1, Value::Enum(0));
                docs_set(
                    &mut app.graph,
                    fur,
                    2,
                    Value::Text("fur_shader".to_string()),
                );
                docs_set(&mut app.graph, fur, 3, Value::Text(String::new()));
                docs_set(&mut app.graph, fur, 4, Value::Bool(false));
                docs_set(&mut app.graph, fur, 5, Value::Int(1));
                for (source, dest) in [
                    (ball, grow),
                    (grow, comb),
                    (comb, clump),
                    (clump, frizz),
                    (frizz, width),
                    (width, interp),
                    (interp, fur),
                ] {
                    docs_connect(&mut app.graph, source, dest);
                }
                app.graph.set_display(Some(fur));
                app.selected = Some(clump);
                None
            }
            "fur-groom" => {
                // Four copies of the same furry ball side by side: the base
                // guides, after Hair Comb, after Hair Brush and the finished
                // groom (comb, clump, frizz, noise, interpolation and Hair Skin
                // following a posed rig capture). Each copy has its own curve
                // id offset so the merged display keeps every strand separate;
                // one Fur CVEX shader colours all four panels.
                use crate::groom::{
                    HB_CENTER, HB_FALLOFF, HB_GROUP, HB_MASK, HB_MODE, HB_RADIUS, HB_STRENGTH,
                    HC_ANGLE, HC_DIRECTION, HC_DISTANCE, HC_FALLOFF, HC_GROUP, HC_MASK, HC_MODE,
                    HC_STRENGTH, HF_AMPLITUDE, HF_FALLOFF, HF_FREQUENCY, HF_GROUP, HF_MASK,
                    HF_SEED, HG_CLUMP, HG_CLUMPS, HG_CURVE_OFFSET, HG_DENSITY, HG_DROOP, HG_LENGTH,
                    HG_LENGTH_VARIANCE, HG_LIFT, HG_SEED, HG_SEGMENTS, HG_TIP_WIDTH, HG_WIDTH,
                    HI_CURVE_OFFSET, HI_GROUP, HI_HAIR_COUNT, HI_MASK, HI_SEED, HI_SEGMENTS,
                    HI_TIP_WIDTH, HI_WIDTH, HL_CLUMPS, HL_FALLOFF, HL_GROUP, HL_MASK, HL_SHAPE,
                    HL_STRENGTH, HN_AMPLITUDE, HN_FALLOFF, HN_FREQUENCY, HN_GROUP, HN_MASK,
                    HN_SEED, HN_STRENGTH, HS_BLEND, HS_GROUP, HS_MASK, HS_SAMPLES, HW_TIP_WIDTH,
                    HW_WIDTH,
                };
                use crate::rigging::{
                    C_FALLOFF, C_GROUP, C_MAX, C_METHOD, C_REACH, R_FK_JOINT, R_ROTATE, SK_JOINTS,
                    SK_ROOT, SK_SPACING,
                };
                let ball = docs_add(&mut app.graph, "ball", NodeKind::Sphere, [0.0, 70.0]);
                docs_set(&mut app.graph, ball, 0, Value::Float(0.5));
                docs_set(&mut app.graph, ball, 1, Value::Int(32));
                // Each panel grows its own identical guides with a distinct
                // curve id range: 0, 1000, 2000 and 3000.
                let mut grows = Vec::new();
                for (title, y, offset) in [
                    ("grow_base", -90.0, 0),
                    ("grow_comb", 10.0, 1000),
                    ("grow_brush", 110.0, 2000),
                    ("grow_final", 210.0, 0),
                ] {
                    let id = docs_add(&mut app.graph, title, NodeKind::HairGrow, [140.0, y]);
                    docs_set(&mut app.graph, id, HG_DENSITY, Value::Float(170.0));
                    docs_set(&mut app.graph, id, HG_SEGMENTS, Value::Int(10));
                    docs_set(&mut app.graph, id, HG_LENGTH, Value::Float(0.42));
                    docs_set(&mut app.graph, id, HG_LENGTH_VARIANCE, Value::Float(0.3));
                    docs_set(&mut app.graph, id, HG_WIDTH, Value::Float(0.0075));
                    docs_set(&mut app.graph, id, HG_TIP_WIDTH, Value::Float(0.0008));
                    docs_set(&mut app.graph, id, HG_LIFT, Value::Float(1.0));
                    docs_set(&mut app.graph, id, HG_DROOP, Value::Float(0.35));
                    docs_set(&mut app.graph, id, HG_SEED, Value::Int(7));
                    docs_set(&mut app.graph, id, HG_CLUMP, Value::Float(0.0));
                    docs_set(&mut app.graph, id, HG_CLUMPS, Value::Int(12));
                    docs_set(&mut app.graph, id, HG_CURVE_OFFSET, Value::Int(offset));
                    docs_connect(&mut app.graph, ball, id);
                    grows.push(id);
                }
                let (grow_base, grow_comb, grow_brush, grow_final) =
                    (grows[0], grows[1], grows[2], grows[3]);
                // Panel 1: base guides moved to the left.
                let panel_base = docs_add(
                    &mut app.graph,
                    "panel_base",
                    NodeKind::Transform,
                    [280.0, -90.0],
                );
                docs_set(
                    &mut app.graph,
                    panel_base,
                    0,
                    Value::Vec3(glam::Vec3::new(-3.3, 0.0, 0.0)),
                );
                docs_connect(&mut app.graph, grow_base, panel_base);
                // Panel 2: after Hair Comb (bend).
                let comb = docs_add(
                    &mut app.graph,
                    "comb_after",
                    NodeKind::HairComb,
                    [280.0, 10.0],
                );
                docs_set(
                    &mut app.graph,
                    comb,
                    HC_DIRECTION,
                    Value::Vec3(glam::Vec3::new(1.0, -0.15, 0.2)),
                );
                docs_set(&mut app.graph, comb, HC_STRENGTH, Value::Float(65.0));
                docs_set(&mut app.graph, comb, HC_FALLOFF, Value::Float(1.2));
                docs_set(
                    &mut app.graph,
                    comb,
                    HC_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, comb, HC_GROUP, Value::Text(String::new()));
                docs_set(&mut app.graph, comb, HC_MODE, Value::Enum(0));
                docs_set(&mut app.graph, comb, HC_DISTANCE, Value::Float(0.15));
                docs_set(&mut app.graph, comb, HC_ANGLE, Value::Float(45.0));
                docs_connect(&mut app.graph, grow_comb, comb);
                let panel_comb = docs_add(
                    &mut app.graph,
                    "panel_comb",
                    NodeKind::Transform,
                    [420.0, 10.0],
                );
                docs_set(
                    &mut app.graph,
                    panel_comb,
                    0,
                    Value::Vec3(glam::Vec3::new(-1.1, 0.0, 0.0)),
                );
                docs_connect(&mut app.graph, comb, panel_comb);
                // Panel 3: after Hair Brush (push inside a sphere).
                let brush = docs_add(
                    &mut app.graph,
                    "brush_after",
                    NodeKind::HairBrush,
                    [280.0, 110.0],
                );
                docs_set(&mut app.graph, brush, HB_MODE, Value::Enum(0));
                docs_set(
                    &mut app.graph,
                    brush,
                    HB_CENTER,
                    Value::Vec3(glam::Vec3::new(0.4, 0.38, 0.3)),
                );
                docs_set(&mut app.graph, brush, HB_RADIUS, Value::Float(0.58));
                docs_set(&mut app.graph, brush, HB_STRENGTH, Value::Float(0.95));
                docs_set(&mut app.graph, brush, HB_FALLOFF, Value::Float(0.7));
                docs_set(
                    &mut app.graph,
                    brush,
                    HB_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, brush, HB_GROUP, Value::Text(String::new()));
                docs_connect(&mut app.graph, grow_brush, brush);
                let panel_brush = docs_add(
                    &mut app.graph,
                    "panel_brush",
                    NodeKind::Transform,
                    [420.0, 110.0],
                );
                docs_set(
                    &mut app.graph,
                    panel_brush,
                    0,
                    Value::Vec3(glam::Vec3::new(1.1, 0.0, 0.0)),
                );
                docs_connect(&mut app.graph, brush, panel_brush);
                // Panel 4: comb, clump, frizz, noise, interpolate and skin.
                let comb_final = docs_add(
                    &mut app.graph,
                    "comb_final",
                    NodeKind::HairComb,
                    [280.0, 210.0],
                );
                docs_set(
                    &mut app.graph,
                    comb_final,
                    HC_DIRECTION,
                    Value::Vec3(glam::Vec3::new(1.0, -0.15, 0.2)),
                );
                docs_set(&mut app.graph, comb_final, HC_STRENGTH, Value::Float(55.0));
                docs_set(&mut app.graph, comb_final, HC_FALLOFF, Value::Float(1.3));
                docs_set(
                    &mut app.graph,
                    comb_final,
                    HC_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(
                    &mut app.graph,
                    comb_final,
                    HC_GROUP,
                    Value::Text(String::new()),
                );
                docs_connect(&mut app.graph, grow_final, comb_final);
                let clump = docs_add(&mut app.graph, "clump", NodeKind::HairClump, [420.0, 210.0]);
                docs_set(&mut app.graph, clump, HL_CLUMPS, Value::Int(12));
                docs_set(&mut app.graph, clump, HL_STRENGTH, Value::Float(0.95));
                docs_set(&mut app.graph, clump, HL_FALLOFF, Value::Float(2.2));
                docs_set(&mut app.graph, clump, HL_SHAPE, Value::Float(0.3));
                docs_set(
                    &mut app.graph,
                    clump,
                    HL_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, clump, HL_GROUP, Value::Text(String::new()));
                docs_connect(&mut app.graph, comb_final, clump);
                let frizz = docs_add(&mut app.graph, "frizz", NodeKind::HairFrizz, [560.0, 210.0]);
                docs_set(&mut app.graph, frizz, HF_AMPLITUDE, Value::Float(0.012));
                docs_set(&mut app.graph, frizz, HF_FREQUENCY, Value::Float(9.0));
                docs_set(&mut app.graph, frizz, HF_FALLOFF, Value::Float(1.6));
                docs_set(&mut app.graph, frizz, HF_SEED, Value::Int(5));
                docs_set(
                    &mut app.graph,
                    frizz,
                    HF_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, frizz, HF_GROUP, Value::Text(String::new()));
                docs_connect(&mut app.graph, clump, frizz);
                let noise = docs_add(&mut app.graph, "noise", NodeKind::HairNoise, [700.0, 210.0]);
                docs_set(&mut app.graph, noise, HN_AMPLITUDE, Value::Float(0.012));
                docs_set(&mut app.graph, noise, HN_FREQUENCY, Value::Float(5.0));
                docs_set(&mut app.graph, noise, HN_STRENGTH, Value::Float(0.8));
                docs_set(&mut app.graph, noise, HN_FALLOFF, Value::Float(1.5));
                docs_set(&mut app.graph, noise, HN_SEED, Value::Int(3));
                docs_set(
                    &mut app.graph,
                    noise,
                    HN_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, noise, HN_GROUP, Value::Text(String::new()));
                docs_connect(&mut app.graph, frizz, noise);
                let interp = docs_add(
                    &mut app.graph,
                    "interpolate",
                    NodeKind::HairInterp,
                    [840.0, 210.0],
                );
                docs_set(&mut app.graph, interp, HI_HAIR_COUNT, Value::Int(2800));
                docs_set(&mut app.graph, interp, HI_SEGMENTS, Value::Int(10));
                docs_set(&mut app.graph, interp, HI_SEED, Value::Int(3));
                docs_set(
                    &mut app.graph,
                    interp,
                    HI_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, interp, HI_GROUP, Value::Text(String::new()));
                docs_set(&mut app.graph, interp, HI_WIDTH, Value::Float(0.0072));
                docs_set(&mut app.graph, interp, HI_TIP_WIDTH, Value::Float(0.0007));
                docs_set(&mut app.graph, interp, HI_CURVE_OFFSET, Value::Int(3000));
                docs_connect(&mut app.graph, noise, interp);
                // Rig: capture the ball to a two-joint chain and rotate the
                // root joint so the skinned fur bends with the posed surface.
                let skeleton = docs_add(&mut app.graph, "rig", NodeKind::Skeleton, [420.0, 340.0]);
                docs_set(&mut app.graph, skeleton, SK_JOINTS, Value::Int(2));
                docs_set(&mut app.graph, skeleton, SK_SPACING, Value::Float(0.55));
                docs_set(
                    &mut app.graph,
                    skeleton,
                    SK_ROOT,
                    Value::Vec3(glam::Vec3::new(0.0, -0.45, 0.0)),
                );
                let capture =
                    docs_add(&mut app.graph, "capture", NodeKind::Capture, [560.0, 340.0]);
                docs_set(&mut app.graph, capture, C_METHOD, Value::Enum(0));
                docs_set(&mut app.graph, capture, C_MAX, Value::Int(2));
                docs_set(&mut app.graph, capture, C_FALLOFF, Value::Float(2.0));
                docs_set(&mut app.graph, capture, C_REACH, Value::Float(0.0));
                docs_set(&mut app.graph, capture, C_GROUP, Value::Text(String::new()));
                app.graph.connect(ball, capture, 0);
                app.graph.connect(skeleton, capture, 1);
                let rig_pose = docs_add(&mut app.graph, "posed", NodeKind::RigPose, [700.0, 340.0]);
                docs_set(&mut app.graph, rig_pose, R_FK_JOINT, Value::Int(0));
                docs_set(
                    &mut app.graph,
                    rig_pose,
                    R_ROTATE,
                    Value::Vec3(glam::Vec3::new(0.0, 0.0, 20.0)),
                );
                docs_connect(&mut app.graph, skeleton, rig_pose);
                let skin = docs_add(&mut app.graph, "skin", NodeKind::HairSkin, [980.0, 210.0]);
                docs_set(&mut app.graph, skin, HS_GROUP, Value::Text(String::new()));
                docs_set(
                    &mut app.graph,
                    skin,
                    HS_MASK,
                    Value::Text("mask".to_string()),
                );
                docs_set(&mut app.graph, skin, HS_BLEND, Value::Float(1.0));
                docs_set(&mut app.graph, skin, HS_SAMPLES, Value::Int(3));
                docs_connect(&mut app.graph, interp, skin);
                app.graph.connect(capture, skin, 1);
                app.graph.connect(rig_pose, skin, 2);
                let panel_skin = docs_add(
                    &mut app.graph,
                    "panel_skin",
                    NodeKind::Transform,
                    [1120.0, 210.0],
                );
                docs_set(
                    &mut app.graph,
                    panel_skin,
                    0,
                    Value::Vec3(glam::Vec3::new(3.3, 0.0, 0.0)),
                );
                docs_connect(&mut app.graph, skin, panel_skin);
                let merge = docs_add(&mut app.graph, "panels", NodeKind::Merge, [1260.0, 60.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(4));
                for (slot, panel) in [panel_base, panel_comb, panel_brush, panel_skin]
                    .into_iter()
                    .enumerate()
                {
                    app.graph.connect(panel, merge, slot as u32);
                }
                let fur = docs_add(
                    &mut app.graph,
                    "fur_shader",
                    NodeKind::CvexFur,
                    [1400.0, 60.0],
                );
                docs_set(
                    &mut app.graph,
                    fur,
                    0,
                    Value::Text(
                        "void fur_shader() {\n    float t = @curveu;\n    @Cd = {0.12 + 0.62 * t, 0.06 + 0.40 * t, 0.025 + 0.20 * t};\n    @fur_tip = t;\n}"
                            .to_string(),
                    ),
                );
                docs_set(&mut app.graph, fur, 1, Value::Enum(0));
                docs_set(
                    &mut app.graph,
                    fur,
                    2,
                    Value::Text("fur_shader".to_string()),
                );
                docs_set(&mut app.graph, fur, 3, Value::Text(String::new()));
                docs_set(&mut app.graph, fur, 4, Value::Bool(false));
                docs_set(&mut app.graph, fur, 5, Value::Int(1));
                docs_connect(&mut app.graph, merge, fur);
                app.graph.set_display(Some(fur));
                app.selected = Some(brush);
                None
            }
            "geometry-model" => {
                // Grid -> Mountain -> Geometry Data chain. The chain adds typed
                // attributes on all four classes (point mass, primitive panel,
                // vertex corner, detail source), builds a point group, promotes
                // it to a primitive group through ownership and adds a vertex
                // group. The grid is displayed with the group overlay on and
                // the Geometry Spreadsheet points tab shows the typed columns.
                use crate::nodes::Value as V;
                let grid = docs_add(&mut app.graph, "grid", NodeKind::Grid, [0.0, 0.0]);
                docs_set(
                    &mut app.graph,
                    grid,
                    0,
                    V::Vec3(glam::Vec3::new(2.8, 0.0, 2.8)),
                );
                docs_set(&mut app.graph, grid, 1, V::Int(6));
                let mountain = docs_add(&mut app.graph, "relief", NodeKind::Mountain, [170.0, 0.0]);
                docs_set(&mut app.graph, mountain, 0, V::Float(0.42));
                docs_set(&mut app.graph, mountain, 1, V::Float(0.72));
                fn add_attr(
                    graph: &mut Graph,
                    title: &str,
                    x: f32,
                    class: usize,
                    name: &str,
                    ty: usize,
                    default: &str,
                    pattern: &str,
                    value: &str,
                ) -> NodeId {
                    let id = docs_add(graph, title, NodeKind::GeoData, [x, 0.0]);
                    docs_set(graph, id, 0, V::Enum(0));
                    docs_set(graph, id, 1, V::Enum(class));
                    docs_set(graph, id, 2, V::Text(name.to_string()));
                    docs_set(graph, id, 3, V::Enum(ty));
                    docs_set(graph, id, 4, V::Text(default.to_string()));
                    docs_set(graph, id, 5, V::Text(pattern.to_string()));
                    docs_set(graph, id, 6, V::Text(value.to_string()));
                    id
                }
                let panel = add_attr(
                    &mut app.graph,
                    "prim_panel",
                    340.0,
                    2,
                    "panel",
                    3,
                    "wood",
                    "0-17",
                    "metal",
                );
                let corner = add_attr(
                    &mut app.graph,
                    "vert_corner",
                    510.0,
                    1,
                    "corner",
                    2,
                    "0",
                    "0-3",
                    "1",
                );
                let source = add_attr(
                    &mut app.graph,
                    "detail_source",
                    680.0,
                    3,
                    "source",
                    3,
                    "procedural",
                    "",
                    "",
                );
                let pin = docs_add(
                    &mut app.graph,
                    "point_group",
                    NodeKind::GeoData,
                    [850.0, 0.0],
                );
                docs_set(&mut app.graph, pin, 0, V::Enum(1));
                docs_set(&mut app.graph, pin, 1, V::Enum(0));
                docs_set(&mut app.graph, pin, 2, V::Text("pinned".to_string()));
                docs_set(&mut app.graph, pin, 5, V::Text("0-6".to_string()));
                let promote = docs_add(&mut app.graph, "promote", NodeKind::GeoData, [1020.0, 0.0]);
                docs_set(&mut app.graph, promote, 0, V::Enum(3));
                docs_set(&mut app.graph, promote, 1, V::Enum(0));
                docs_set(&mut app.graph, promote, 2, V::Text("pinned".to_string()));
                docs_set(&mut app.graph, promote, 7, V::Enum(2));
                docs_set(
                    &mut app.graph,
                    promote,
                    8,
                    V::Text("pinned_faces".to_string()),
                );
                let verts = docs_add(
                    &mut app.graph,
                    "vertex_group",
                    NodeKind::GeoData,
                    [1190.0, 0.0],
                );
                docs_set(&mut app.graph, verts, 0, V::Enum(1));
                docs_set(&mut app.graph, verts, 1, V::Enum(1));
                docs_set(&mut app.graph, verts, 2, V::Text("rim_corners".to_string()));
                docs_set(&mut app.graph, verts, 5, V::Text("0-3".to_string()));
                // The selected and displayed node is the last one, so its
                // geometry carries every attribute and group in the chain.
                let mass = add_attr(
                    &mut app.graph,
                    "point_mass",
                    1360.0,
                    0,
                    "mass",
                    0,
                    "2.5",
                    "0-6",
                    "6",
                );
                for (from, to) in [
                    (grid, mountain),
                    (mountain, panel),
                    (panel, corner),
                    (corner, source),
                    (source, pin),
                    (pin, promote),
                    (promote, verts),
                    (verts, mass),
                ] {
                    docs_connect(&mut app.graph, from, to);
                }
                app.graph.set_display(Some(mass));
                app.selected = Some(mass);
                app.viewport.show_groups = true;
                app.spreadsheet_mode = SpreadsheetMode::Primitives;
                Some(Pane::GeometrySpreadsheet)
            }
            "nurbs-surfaces" => {
                // A revolved rational NURBS vase on the left, a wavy NURBS
                // surface in the middle and a Bezier saddle converted to
                // polygons on the right. Each branch gets a constant Color so
                // the three forms read apart, and the NURBS Surface node is
                // selected so its orders, control net size, closed flags,
                // weights and tolerance sit beside the result.
                let revolve = docs_add(
                    &mut app.graph,
                    "revolve",
                    NodeKind::SurfaceRevolve,
                    [-480.0, -150.0],
                );
                docs_set(&mut app.graph, revolve, 0, Value::Enum(1));
                docs_set(&mut app.graph, revolve, 1, Value::Float(360.0));
                docs_set(&mut app.graph, revolve, 2, Value::Float(0.012));
                let place_vase = docs_add(
                    &mut app.graph,
                    "place_vase",
                    NodeKind::Transform,
                    [-260.0, -150.0],
                );
                docs_set(
                    &mut app.graph,
                    place_vase,
                    0,
                    Value::Vec3(glam::Vec3::new(-2.02, 0.02, 0.0)),
                );
                docs_set(&mut app.graph, place_vase, 3, Value::Float(0.80));
                docs_connect(&mut app.graph, revolve, place_vase);
                let tint_vase = docs_add(
                    &mut app.graph,
                    "tint_vase",
                    NodeKind::Color,
                    [-40.0, -150.0],
                );
                docs_set(
                    &mut app.graph,
                    tint_vase,
                    0,
                    Value::Color(glam::Vec3::new(0.46, 0.27, 0.10)),
                );
                docs_set(&mut app.graph, tint_vase, 2, Value::Enum(1));
                docs_connect(&mut app.graph, place_vase, tint_vase);

                let nurbs = docs_add(
                    &mut app.graph,
                    "dome",
                    NodeKind::NurbsSurface,
                    [-480.0, -68.0],
                );
                docs_set(&mut app.graph, nurbs, 0, Value::Int(5));
                docs_set(&mut app.graph, nurbs, 1, Value::Int(5));
                docs_set(&mut app.graph, nurbs, 2, Value::Int(3));
                docs_set(&mut app.graph, nurbs, 3, Value::Int(3));
                docs_set(&mut app.graph, nurbs, 4, Value::Bool(false));
                docs_set(&mut app.graph, nurbs, 5, Value::Bool(false));
                docs_set(&mut app.graph, nurbs, 6, Value::Text(String::new()));
                docs_set(&mut app.graph, nurbs, 7, Value::Float(0.012));
                let place_dome = docs_add(
                    &mut app.graph,
                    "place_dome",
                    NodeKind::Transform,
                    [-260.0, -68.0],
                );
                docs_set(
                    &mut app.graph,
                    place_dome,
                    0,
                    Value::Vec3(glam::Vec3::new(0.0, 0.30, 0.0)),
                );
                docs_set(&mut app.graph, place_dome, 3, Value::Float(0.58));
                docs_connect(&mut app.graph, nurbs, place_dome);
                let tint_dome =
                    docs_add(&mut app.graph, "tint_dome", NodeKind::Color, [-40.0, -68.0]);
                docs_set(
                    &mut app.graph,
                    tint_dome,
                    0,
                    Value::Color(glam::Vec3::new(0.06, 0.20, 0.34)),
                );
                docs_set(&mut app.graph, tint_dome, 2, Value::Enum(1));
                docs_connect(&mut app.graph, place_dome, tint_dome);

                let bezier = docs_add(
                    &mut app.graph,
                    "cushion",
                    NodeKind::BezierPatch,
                    [-480.0, 14.0],
                );
                docs_set(&mut app.graph, bezier, 0, Value::Int(4));
                docs_set(&mut app.graph, bezier, 1, Value::Int(4));
                docs_set(&mut app.graph, bezier, 2, Value::Int(3));
                docs_set(&mut app.graph, bezier, 3, Value::Int(3));
                docs_set(&mut app.graph, bezier, 4, Value::Bool(false));
                docs_set(&mut app.graph, bezier, 5, Value::Bool(false));
                docs_set(&mut app.graph, bezier, 6, Value::Text(String::new()));
                docs_set(&mut app.graph, bezier, 7, Value::Float(0.01));
                let convert = docs_add(
                    &mut app.graph,
                    "to_poly",
                    NodeKind::ConvertSurface,
                    [-260.0, 14.0],
                );
                docs_set(&mut app.graph, convert, 0, Value::Enum(2));
                docs_set(&mut app.graph, convert, 1, Value::Float(0.01));
                docs_connect(&mut app.graph, bezier, convert);
                let place_patch = docs_add(
                    &mut app.graph,
                    "place_patch",
                    NodeKind::Transform,
                    [-40.0, 14.0],
                );
                docs_set(
                    &mut app.graph,
                    place_patch,
                    0,
                    Value::Vec3(glam::Vec3::new(2.02, 0.35, 0.08)),
                );
                docs_set(&mut app.graph, place_patch, 3, Value::Float(0.62));
                docs_connect(&mut app.graph, convert, place_patch);
                let tint_patch =
                    docs_add(&mut app.graph, "tint_patch", NodeKind::Color, [180.0, 14.0]);
                docs_set(
                    &mut app.graph,
                    tint_patch,
                    0,
                    Value::Color(glam::Vec3::new(0.48, 0.12, 0.07)),
                );
                docs_set(&mut app.graph, tint_patch, 2, Value::Enum(1));
                docs_connect(&mut app.graph, place_patch, tint_patch);

                let merge = docs_add(&mut app.graph, "surfaces", NodeKind::Merge, [420.0, -68.0]);
                docs_set(&mut app.graph, merge, 0, Value::Int(3));
                app.graph.connect(tint_vase, merge, 0);
                app.graph.connect(tint_dome, merge, 1);
                app.graph.connect(tint_patch, merge, 2);
                app.graph.set_display(Some(merge));
                app.selected = Some(nurbs);
                None
            }
            "curve-query" => {
                // A wavy NURBS sheet coloured by its mean curvature through
                // Curve/Surface Query (Curvature) and Attribute Visualise. A
                // closed NURBS loop and a Bezier curve cross each other and the
                // sheet; the Curve/Surface Query nodes report the curve/curve
                // and curve/surface crossings plus a point evaluated at UV, and
                // the points are copied as small warm beads.
                let sheet = docs_add(
                    &mut app.graph,
                    "sheet",
                    NodeKind::NurbsSurface,
                    [-500.0, -110.0],
                );
                docs_set(&mut app.graph, sheet, 0, Value::Int(5));
                docs_set(&mut app.graph, sheet, 1, Value::Int(5));
                docs_set(&mut app.graph, sheet, 2, Value::Int(3));
                docs_set(&mut app.graph, sheet, 3, Value::Int(3));
                docs_set(&mut app.graph, sheet, 7, Value::Float(0.02));
                let curvature = docs_add(
                    &mut app.graph,
                    "curvature",
                    NodeKind::CurveSurfaceQuery,
                    [-280.0, -110.0],
                );
                docs_set(&mut app.graph, curvature, 0, Value::Enum(6));
                docs_connect(&mut app.graph, sheet, curvature);
                let visualise = docs_add(
                    &mut app.graph,
                    "visualise",
                    NodeKind::AttributeVisualise,
                    [-60.0, -110.0],
                );
                docs_set(
                    &mut app.graph,
                    visualise,
                    0,
                    Value::Text("curvature".to_string()),
                );
                docs_set(&mut app.graph, visualise, 2, Value::Enum(0));
                docs_set(&mut app.graph, visualise, 5, Value::Bool(true));
                docs_connect(&mut app.graph, curvature, visualise);

                let loop_node =
                    docs_add(&mut app.graph, "loop", NodeKind::NurbsCurve, [-500.0, 10.0]);
                docs_set(
                    &mut app.graph,
                    loop_node,
                    0,
                    Value::Text(
                        "1.15, 0, 0.28; 0.813, 0.813, 0.28; 0, 1.15, 0.28; -0.813, 0.813, 0.28; -1.15, 0, 0.28; -0.813, -0.813, 0.28; 0, -1.15, 0.28; 0.813, -0.813, 0.28"
                            .to_string(),
                    ),
                );
                docs_set(&mut app.graph, loop_node, 1, Value::Int(3));
                docs_set(&mut app.graph, loop_node, 2, Value::Bool(true));
                docs_set(&mut app.graph, loop_node, 4, Value::Float(0.008));

                let cross = docs_add(
                    &mut app.graph,
                    "cross",
                    NodeKind::BezierCurve,
                    [-500.0, 125.0],
                );
                docs_set(
                    &mut app.graph,
                    cross,
                    0,
                    Value::Text(
                        "-1.7, -1.35, 0.28; -0.6, -0.45, 0.28; 0.6, 0.45, 0.28; 1.7, 1.35, 0.28"
                            .to_string(),
                    ),
                );
                docs_set(&mut app.graph, cross, 1, Value::Int(3));
                docs_set(&mut app.graph, cross, 4, Value::Float(0.008));

                let hit_curves = docs_add(
                    &mut app.graph,
                    "hit_curves",
                    NodeKind::CurveSurfaceQuery,
                    [-280.0, 10.0],
                );
                docs_set(&mut app.graph, hit_curves, 0, Value::Enum(1));
                app.graph.connect(loop_node, hit_curves, 0);
                app.graph.connect(cross, hit_curves, 1);

                let hit_surface = docs_add(
                    &mut app.graph,
                    "hit_surface",
                    NodeKind::CurveSurfaceQuery,
                    [-280.0, 125.0],
                );
                docs_set(&mut app.graph, hit_surface, 0, Value::Enum(2));
                app.graph.connect(sheet, hit_surface, 0);
                app.graph.connect(loop_node, hit_surface, 1);

                let evaluate = docs_add(
                    &mut app.graph,
                    "evaluate",
                    NodeKind::CurveSurfaceQuery,
                    [-60.0, 15.0],
                );
                docs_set(&mut app.graph, evaluate, 0, Value::Enum(7));
                docs_set(&mut app.graph, evaluate, 6, Value::Float(0.32));
                docs_set(&mut app.graph, evaluate, 7, Value::Float(0.7));
                docs_connect(&mut app.graph, sheet, evaluate);

                let bead = docs_add(&mut app.graph, "bead", NodeKind::Sphere, [-60.0, 140.0]);
                docs_set(&mut app.graph, bead, 0, Value::Float(0.075));
                docs_set(&mut app.graph, bead, 1, Value::Int(3));
                let bead_color = docs_add(
                    &mut app.graph,
                    "bead_color",
                    NodeKind::Color,
                    [140.0, 150.0],
                );
                docs_set(
                    &mut app.graph,
                    bead_color,
                    0,
                    Value::Color(glam::Vec3::new(1.0, 0.28, 0.08)),
                );
                docs_set(&mut app.graph, bead_color, 2, Value::Enum(1));
                docs_connect(&mut app.graph, bead, bead_color);

                let points = docs_add(&mut app.graph, "points", NodeKind::Merge, [150.0, 20.0]);
                docs_set(&mut app.graph, points, 0, Value::Int(3));
                app.graph.connect(hit_curves, points, 0);
                app.graph.connect(hit_surface, points, 1);
                app.graph.connect(evaluate, points, 2);
                let beads = docs_add(
                    &mut app.graph,
                    "beads",
                    NodeKind::CopyToPoints,
                    [380.0, 70.0],
                );
                docs_set(&mut app.graph, beads, 0, Value::Bool(false));
                docs_set(&mut app.graph, beads, 1, Value::Bool(false));
                app.graph.connect(bead_color, beads, 0);
                app.graph.connect(points, beads, 1);

                let result = docs_add(&mut app.graph, "result", NodeKind::Merge, [620.0, -40.0]);
                docs_set(&mut app.graph, result, 0, Value::Int(4));
                app.graph.connect(visualise, result, 0);
                app.graph.connect(loop_node, result, 1);
                app.graph.connect(cross, result, 2);
                app.graph.connect(beads, result, 3);
                app.graph.set_display(Some(result));
                app.selected = Some(hit_surface);
                None
            }
            _ => unreachable!(),
        };

        // The COP preview is a 220 px square in the detail pane, so that shot
        // gives the detail pane the height it needs to show the whole picture.
        app.main_dock = build_docs_dock(detail);
        if what == "geometry-model" {
            // Give the Geometry Spreadsheet a wide column beside the Scene
            // View so the typed point columns are readable next to the groups.
            let mut state = DockState::new(vec![Pane::SceneView]);
            let surface = state.main_surface_mut();
            let [left, _params] =
                surface.split_right(NodeIndex::root(), 0.78, vec![Pane::Parameters]);
            let [top, network] = surface.split_below(left, 0.62, vec![Pane::Network]);
            let _ = surface.split_right(top, 0.38, vec![Pane::GeometrySpreadsheet]);
            let _ = surface.set_active_tab(network, 0);
            app.main_dock = state;
        }
        if what == "attribute-tools" {
            // The finishing scene keeps the Scene View, Geometry Spreadsheet
            // and Parameters side by side so the attribute columns and the
            // selected Attribute Fade ramp read together.
            let mut state = DockState::new(vec![Pane::SceneView]);
            let surface = state.main_surface_mut();
            let [left, _params] =
                surface.split_right(NodeIndex::root(), 0.76, vec![Pane::Parameters]);
            let [top, network] = surface.split_below(left, 0.60, vec![Pane::Network]);
            let _ = surface.split_right(top, 0.48, vec![Pane::GeometrySpreadsheet]);
            let _ = surface.set_active_tab(network, 0);
            app.main_dock = state;
        }
        if what == "queue" {
            app.main_dock = DockState::new(vec![Pane::Queue]);
        }
        if what == "workbench" {
            app.main_dock = DockState::new(vec![Pane::Workbench]);
        }
        if what == "settings" {
            app.main_dock = DockState::new(vec![Pane::Settings]);
        }
        if what == "rigging-apex" {
            // The APEX shot gives the graph canvas the main pane with the
            // APEX Rig parameters beside it.
            let mut state = DockState::new(vec![Pane::ApexRig]);
            let surface = state.main_surface_mut();
            let _ = surface.split_right(NodeIndex::root(), 0.80, vec![Pane::Parameters]);
            app.main_dock = state;
        }
        app.graph.set_frame(24.0);
        // The animation docs scene opens at the middle key so the ring is off
        // its rest height and the selected key shows its manual tangents. Its
        // timeline range is fitted to the 1..24 key range with two frames of
        // padding, so the curve fills the editor.
        let docs_frame = if what == "chop-animation" { 12.0 } else { 24.0 };
        app.timeline.frame = docs_frame;
        if what == "chop-animation" {
            app.timeline.start = 1.0;
            app.timeline.end = 26.0;
        }
        app.graph.set_frame(docs_frame);
        if what == "hscript" {
            app.console.prepare_docs(&mut app.graph, &mut app.timeline);
        }
        if what == "python-runner" {
            app.startup_ready();
        }
        if let Some(geometry) = app.graph.evaluate() {
            app.viewport.camera.frame(&geometry);
        }
        // The spline and curve scenes are wide and flat, so frame them closer.
        if matches!(
            what,
            "spline-draw" | "spline-preview" | "spline-frozen" | "curve-tools"
        ) {
            app.viewport.camera.zoom(300.0);
        }
        // A higher camera shows the 3, 4 and 5 sided patch outlines clearly.
        if matches!(what, "spline-preview" | "spline-frozen") {
            app.viewport.camera.pitch = 0.82;
            app.viewport.camera.yaw = 0.42;
        }
        // The fracture scene looks down at the broken wall on the ground; a
        // closer camera fills the viewport with the scattered pieces.
        if what == "fracture" {
            app.viewport.camera.pitch = 0.52;
            app.viewport.camera.yaw = 0.68;
            app.viewport.camera.zoom(230.0);
        }
        // The vellum scene faces the two hanging panels and the seam that tears.
        if what == "vellum-cloth" {
            app.viewport.camera.pitch = 0.14;
            app.viewport.camera.yaw = 0.32;
            app.viewport.camera.zoom(250.0);
        }
        // The sculpt scene looks down on the terrain from the front right.
        if what == "heightfield-sculpt" {
            app.viewport.camera.pitch = 0.62;
            app.viewport.camera.yaw = 0.62;
            app.viewport.camera.zoom(430.0);
        }
        // The FLIP scene looks down into the container so the pool and the
        // whitewater splash read together.
        if what == "flip-fluid" {
            app.viewport.camera.target = glam::Vec3::new(0.0, -0.35, 0.0);
            app.viewport.camera.pitch = 0.46;
            app.viewport.camera.yaw = 0.62;
            app.viewport.camera.zoom(340.0);
        }
        // The animation scene frames the spring-driven ring and the lifting cube.
        if what == "chop-animation" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.35, 0.0);
            app.viewport.camera.pitch = 0.34;
            app.viewport.camera.yaw = 0.62;
            app.viewport.camera.zoom(300.0);
        }
        // The point cloud scene frames the scattered sphere cloud and its core.
        if what == "point-cloud" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.0, 0.0);
            app.viewport.camera.pitch = 0.24;
            app.viewport.camera.yaw = 0.62;
            app.viewport.camera.zoom(285.0);
        }
        // The groom scene frames the fur ball with its combed, clumped tips.
        if what == "hair-groom" {
            app.viewport.camera.target = glam::Vec3::new(0.05, 0.42, 0.0);
            app.viewport.camera.pitch = 0.18;
            app.viewport.camera.yaw = 0.55;
            app.viewport.camera.distance = 3.0;
        }
        // The fur scene frames the four panel balls side by side: base, after
        // comb, after brush and the finished clumped and skinned groom.
        if what == "fur-groom" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.28, 0.0);
            app.viewport.camera.pitch = 0.12;
            app.viewport.camera.yaw = 0.3;
            app.viewport.camera.distance = 4.6;
        }
        // The Pyro scene frames the fire column in the middle of the domain.
        if what == "pyro-fire" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.55, 0.0);
            app.viewport.camera.pitch = 0.14;
            app.viewport.camera.yaw = 0.45;
            app.viewport.camera.distance = 4.4;
        }
        // The ocean scene looks across the tank so the wave crests and their
        // foam read against the water.
        if what == "ocean-waves" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.72, 0.0);
            app.viewport.camera.pitch = 0.27;
            app.viewport.camera.yaw = 0.62;
            app.viewport.camera.distance = 4.7;
        }
        // The remesh scene shows the three results side by side across the
        // wide scene view.
        if what == "remesh-modes" {
            app.viewport.camera.target = glam::Vec3::new(0.0, -0.16, 0.0);
            app.viewport.camera.pitch = 0.46;
            app.viewport.camera.yaw = 0.62;
            app.viewport.camera.distance = 6.2;
            // The four-mode Mode bar and the SOP Info card need a wider
            // Parameters column than the default compact width.
            app.docs_param_width = 510.0;
        }
        // The quad remesh scene frames the organic quad torus and the crisp
        // quad box side by side, with the Quad Remesh parameters on the right.
        if what == "remesh-quad" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.0, 0.0);
            app.viewport.camera.pitch = 0.5;
            app.viewport.camera.yaw = 0.6;
            app.viewport.camera.distance = 5.0;
        }
        // The VDB scene frames the torus level set, its slice planes and the
        // three node graph below.
        if what == "vdb-volume" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.0, 0.0);
            app.viewport.camera.pitch = 0.42;
            app.viewport.camera.yaw = 0.62;
            app.viewport.camera.distance = 5.0;
        }
        // The NURBS scene frames the revolved vase, wavy NURBS dome and
        // converted Bezier patch side by side.
        if what == "nurbs-surfaces" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.22, 0.0);
            app.viewport.camera.pitch = 0.66;
            app.viewport.camera.yaw = 0.34;
            app.viewport.camera.distance = 5.8;
        }
        // The curve/surface query scene frames the heat-curved NURBS sheet,
        // the crossing loop and Bezier curve and the intersection beads.
        if what == "curve-query" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.03, 0.12);
            app.viewport.camera.pitch = 0.40;
            app.viewport.camera.yaw = 0.56;
            app.viewport.camera.distance = 4.2;
        }
        // The metaball shot frames the blended blob cluster on its plate and
        // the source graph with the Metaball parameters in view.
        if what == "metaballs" {
            app.viewport.camera.target = glam::Vec3::new(0.14, 0.24, -0.02);
            app.viewport.camera.pitch = 0.52;
            app.viewport.camera.yaw = 0.68;
            app.viewport.camera.distance = 4.4;
        }
        // The rigging shot frames the bent, skinned body and the skeleton with
        // its FK and IK handles.
        if what == "rigging-pose" {
            app.viewport.camera.target = glam::Vec3::new(0.3, 0.03, 0.0);
            app.viewport.camera.pitch = 0.14;
            app.viewport.camera.yaw = 0.32;
            app.viewport.camera.zoom(260.0);
        }
        if what == "rigging-apex" {
            app.viewport.camera.target = glam::Vec3::new(0.05, 0.1, 0.0);
            app.viewport.camera.pitch = 0.16;
            app.viewport.camera.yaw = 0.5;
            app.viewport.camera.zoom(360.0);
        }
        // The geometry model scene looks down on the relief grid so its groups
        // and the typed columns read clearly.
        if what == "geometry-model" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.05, 0.0);
            app.viewport.camera.pitch = 0.62;
            app.viewport.camera.yaw = 0.62;
            app.viewport.camera.distance = 4.4;
        }
        // The attribute finishing scene looks down on the coloured grid so the
        // fade along X reads across the whole surface.
        if what == "attribute-tools" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.0, 0.0);
            app.viewport.camera.pitch = 0.72;
            app.viewport.camera.yaw = 0.45;
            app.viewport.camera.distance = 3.6;
        }
        // The MPM scene frames the three piles side by side on the floor.
        if what == "mpm-softbody" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.22, 0.0);
            app.viewport.camera.pitch = 0.32;
            app.viewport.camera.yaw = 0.45;
            app.viewport.camera.distance = 3.6;
        }
        // The FEM scene frames the two soft blocks on the floor.
        if what == "fem-softbody" {
            app.viewport.camera.target = glam::Vec3::new(0.0, 0.42, 0.0);
            app.viewport.camera.pitch = 0.3;
            app.viewport.camera.yaw = 0.45;
            app.viewport.camera.distance = 3.8;
        }
        if what == "top" {
            if let Some(id) = app.network_node(NodeKind::TopNetwork) {
                if let Some(node) = app.graph.node(id) {
                    let graph = crate::top::graph_from_values(&node.params);
                    let cache = node.params.string(crate::top::P_CACHE).to_string();
                    app.top_shot_cook =
                        crate::top::cook(&graph, &crate::top::Options::run(&cache)).ok();
                }
            }
        }
        Some(app)
    }

    pub fn network_node(&self, kind: NodeKind) -> Option<NodeId> {
        self.graph
            .nodes()
            .into_iter()
            .find(|&id| self.graph.node(id).is_some_and(|n| n.kind == kind))
    }

    pub fn shot_ui(&mut self, what: &str, ui: &mut egui::Ui) {
        if self.docs_shot {
            self.workspace(ui);
            return;
        }
        if what == "main" {
            self.workspace_tab = WorkspaceTab::Main;
            self.workspace(ui);
            return;
        }
        // Set selection for network panes.
        let pane = match Self::pane_from_shot(what) {
            Some(pane) => pane,
            None => return,
        };
        match pane {
            Pane::VopNetwork => {
                if let Some(id) = self.network_node(NodeKind::VopNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::ChopNetwork => {
                if let Some(id) = self.network_node(NodeKind::ChopNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::LopNetwork => {
                if let Some(id) = self.network_node(NodeKind::LopNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::CopNetwork => {
                if let Some(id) = self.network_node(NodeKind::CopNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::MatNetwork => {
                if let Some(id) = self.network_node(NodeKind::MatNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::TopNetwork => {
                if let Some(id) = self.network_node(NodeKind::TopNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::DopNetwork => {
                if let Some(id) = self.network_node(NodeKind::DopNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::PopNetwork => {
                if let Some(id) = self.network_node(NodeKind::PopNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::FemNetwork => {
                if let Some(id) = self.network_node(NodeKind::FemNetwork) {
                    self.selected = Some(id);
                }
            }
            Pane::Network => {
                self.selected = self.graph.display;
            }
            _ => {}
        }
        // Cook the TOP graph ahead of borrowing the pane viewer.
        let top_cook = if pane == Pane::TopNetwork {
            self.network_node(NodeKind::TopNetwork).and_then(|id| {
                let node = self.graph.node(id)?;
                let graph = crate::top::graph_from_values(&node.params);
                let cache = node.params.string(crate::top::P_CACHE).to_string();
                let cook = crate::top::cook_text(&graph.to_text(), &cache).ok()?;
                Some((cook, graph.nodes.first().map(|n| n.id).unwrap_or(0)))
            })
        } else {
            None
        };
        let mut viewer = self.pane_viewer();
        let mut tab = pane;
        if let Some((cook, node_id)) = top_cook {
            viewer.top_cook = Some(cook);
            viewer.top_node = node_id;
        }
        viewer.pane(ui, &mut tab);
    }

    pub fn shot_scene(&mut self, width: u32, height: u32) -> Option<Vec<u8>> {
        self.graph.set_frame(self.timeline.frame);
        let geometry = self.graph.evaluate()?;
        // camera
        let aspect = width as f32 / height.max(1) as f32;
        let camera = if let Some(pose) = self.graph.active_camera.and_then(|id| {
            self.graph
                .node(id)
                .filter(|node| node.kind == NodeKind::Camera || node.kind == NodeKind::ObjCam)
                .map(|node| {
                    if node.kind == NodeKind::ObjCam {
                        nodes::obj_camera_pose(&node.resolved(1.0))
                    } else {
                        nodes::camera_pose(&node.resolved(1.0))
                    }
                })
        }) {
            crate::render::RenderCamera {
                eye: pose.eye,
                target: pose.target,
                up: pose.up,
                fov_y: 2.0 * ((pose.fov_x * 0.5).tan() / aspect.max(0.01)).atan(),
                ortho: false,
            }
        } else {
            let camera = &self.viewport.camera;
            crate::render::RenderCamera {
                eye: camera.eye(),
                target: camera.target,
                up: glam::Vec3::Y,
                fov_y: camera.fov_y,
                ortho: camera.ortho,
            }
        };
        if let Some(material) = self.graph.active_material(self.timeline.frame) {
            let camera = crate::matrender::Camera {
                eye: camera.eye,
                target: camera.target,
                up: camera.up,
                fov_y: camera.fov_y,
            };
            let mesh = crate::matrender::mesh_from_geometry(&geometry, material);
            let scene_lights = self.graph.scene_lights(self.timeline.frame);
            let (frame, _) = if scene_lights.is_empty() {
                crate::matrender::render(
                    &[mesh],
                    &camera,
                    &crate::shader::preview_lights(),
                    glam::Vec3::splat(0.04),
                    width,
                    height,
                )
            } else {
                crate::matrender::render_lights(
                    &[mesh],
                    &camera,
                    &scene_lights,
                    glam::Vec3::ZERO,
                    width,
                    height,
                )
            };
            return Some(frame.to_rgba8());
        }
        let lights = self.demo_shot_lights();
        let settings = crate::render::RenderSettings {
            width,
            height,
            samples: 4,
            denoise: true,
            texture: None,
            path_trace: false,
            bounces: 4,
            ..crate::render::RenderSettings::default()
        };
        Some(crate::render::render(
            &geometry, &camera, &lights, &settings,
        ))
    }

    pub fn demo_shot_lights(&self) -> Vec<nodes::LightData> {
        let mut lights: Vec<nodes::LightData> = self
            .graph
            .nodes()
            .into_iter()
            .filter_map(|id| {
                self.graph.node(id).and_then(|node| {
                    if node.kind == NodeKind::ObjLight {
                        Some(nodes::obj_light_data(&node.resolved(1.0)))
                    } else if node.kind == NodeKind::Light {
                        Some(nodes::light_data(&node.resolved(1.0)))
                    } else {
                        None
                    }
                })
            })
            .take(4)
            .collect();
        if lights.is_empty() {
            lights.extend(crate::viewport::studio_lights());
        }
        lights
    }

    #[allow(dead_code)]
    pub fn shot_name(pane: Pane) -> &'static str {
        match pane {
            Pane::SceneView => "viewport",
            Pane::AnimationEditor => "animation",
            Pane::CompositeView => "composite",
            Pane::MotionFxView => "motionfx",
            Pane::DopNetwork => "dop",
            Pane::PopNetwork => "pop",
            Pane::FemNetwork => "fem",
            Pane::VopNetwork => "vop",
            Pane::ChopNetwork => "chop",
            Pane::LopNetwork => "lop",
            Pane::CopNetwork => "cop",
            Pane::MatNetwork => "mat",
            Pane::TopNetwork => "top",
            Pane::GeometrySpreadsheet => "spreadsheet",
            Pane::Parameters => "parameters",
            Pane::Network => "sop",
            Pane::TreeView => "tree",
            Pane::MaterialPalette => "palette",
            Pane::DopeSheet => "dope",
            Pane::UvView => "uv",
            Pane::Console => "console",
            Pane::Bundles => "bundles",
            Pane::Render => "render-output",
            Pane::Queue => "queue",
            Pane::Workbench => "workbench",
            Pane::Settings => "settings",
            Pane::Addons => "addons",
            Pane::ApexRig => "apex",
            Pane::PythonPanel(_) => "python-panel",
        }
    }

    #[allow(dead_code)]
    pub fn pane_from_shot(name: &str) -> Option<Pane> {
        if name == "vop-canvas" || name == "vop-finish" || name == "vop-vex" {
            return Some(Pane::VopNetwork);
        }
        if name == "vcc" {
            return Some(Pane::Parameters);
        }
        match name {
            "about" => None,
            "viewport" => Some(Pane::SceneView),
            "animation" => Some(Pane::AnimationEditor),
            "composite" => Some(Pane::CompositeView),
            "motionfx" => Some(Pane::MotionFxView),
            "dop" => Some(Pane::DopNetwork),
            "pop" | "pop-wrangle" | "pop-vop" | "pop-library" => Some(Pane::PopNetwork),
            "sim-constraints" => Some(Pane::Network),
            "vex-dops" => Some(Pane::DopNetwork),
            "vex-chops" => Some(Pane::ChopNetwork),
            "fem" => Some(Pane::FemNetwork),
            "vop" => Some(Pane::VopNetwork),
            "chop" => Some(Pane::ChopNetwork),
            "apex" => Some(Pane::ApexRig),
            "chop-animation" => Some(Pane::AnimationEditor),
            "lop" => Some(Pane::LopNetwork),
            "cop" | "vex-cops" | "vex-cops-generator" => Some(Pane::CopNetwork),
            "mat" | "vex-surface" | "textures" => Some(Pane::MatNetwork),
            "vex-light" => Some(Pane::Parameters),
            "top" => Some(Pane::TopNetwork),
            "python-runner" => Some(Pane::Parameters),
            "python-panels" => Some(Pane::PythonPanel("resolution".to_string())),
            "console" | "hscript" => Some(Pane::Console),
            "bundles" => Some(Pane::Bundles),
            "render-output" | "render" => Some(Pane::Render),
            "queue" => Some(Pane::Queue),
            "workbench" | "workbench-gallery" => Some(Pane::Workbench),
            "poly-tools" => Some(Pane::SceneView),
            "uv-tools" | "uv-distortion" => Some(Pane::UvView),
            "uv-unwrap" | "uv-noise" | "udim" | "uv-sets" => Some(Pane::UvView),
            "uv-bake" | "poly-edit" | "groups" | "vex-gaps" => None,
            "data-depth" | "loops" | "data-flow" => None,
            "group-expr" | "geometry-model" | "attribute-tools" => Some(Pane::GeometrySpreadsheet),
            "help-recipes" => Some(Pane::Parameters),

            "attribute-ops" => Some(Pane::GeometrySpreadsheet),
            "attributes" => Some(Pane::SceneView),
            "settings"
            | "settings-appearance"
            | "settings-colour"
            | "settings-shape"
            | "settings-spacing"
            | "settings-components"
            | "settings-search"
            | "settings-collapsed"
            | "settings-font125"
            | "settings-font150" => Some(Pane::Settings),
            "addons" => Some(Pane::Addons),
            "spreadsheet" => Some(Pane::GeometrySpreadsheet),
            "parameters" => Some(Pane::Parameters),
            "sop" => Some(Pane::Network),
            "cvex" | "cvex-fur" | "hython-scene" | "python-geometry" => Some(Pane::Parameters),
            "poly-quads" | "sop-quads" | "sop-polys" => Some(Pane::GeometrySpreadsheet),
            "tree" => Some(Pane::TreeView),
            "palette" => Some(Pane::MaterialPalette),
            "dope" => Some(Pane::DopeSheet),
            "uv" => Some(Pane::UvView),
            _ => None,
        }
    }

    #[allow(dead_code)]
    pub fn valid_shot(name: &str) -> bool {
        name == "main"
            || name == "about"
            || name == "uv-bake"
            || name == "poly-edit"
            || name == "groups"
            || name == "vex-gaps"
            || name == "data-depth"
            || name == "loops"
            || name == "data-flow"
            || name == "spline-draw"
            || name == "spline-preview"
            || name == "spline-frozen"
            || name == "curve-tools"
            || name == "subdivision-cage"
            || name == "subdivision-smooth"
            || name == "remesh-modes"
            || name == "remesh-quad"
            || name == "fracture"
            || name == "vellum-cloth"
            || name == "hair-groom"
            || name == "fur-groom"
            || name == "heightfield-sculpt"
            || name == "flip-fluid"
            || name == "pyro-fire"
            || name == "mpm-softbody"
            || name == "fem-softbody"
            || name == "ocean-waves"
            || name == "vdb-volume"
            || name == "nurbs-surfaces"
            || name == "curve-query"
            || name == "metaballs"
            || name == "rigging-pose"
            || name == "rigging-apex"
            || name == "geometry-model"
            || name == "attribute-tools"
            || name == "point-cloud"
            || name == "camera-effects"
            || name == "lights"
            || name == "env-light"
            || name == "bgeo"
            || name == "queue"
            || Self::pane_from_shot(name).is_some()
    }
}

#[allow(dead_code)]
pub fn shot_name(pane: Pane) -> &'static str {
    App::shot_name(pane)
}
#[allow(dead_code)]
pub fn pane_from_shot(name: &str) -> Option<Pane> {
    App::pane_from_shot(name)
}
#[allow(dead_code)]
pub fn valid_shot(name: &str) -> bool {
    App::valid_shot(name)
}

impl App {
    fn workspace(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.advance(&ctx);
        if ctx.input(|input| input.key_pressed(egui::Key::Tab))
            && ctx.memory(|memory| memory.focused().is_none())
        {
            self.network.tab_requested = true;
        }

        // Clone the undo snapshot only when the graph changed since the last
        // clean frame. Idle and camera orbit frames reuse the baseline.
        let before_selected = self.selected;
        let before_timeline = self.timeline;
        let before = match self.undo_baseline.take() {
            Some(baseline) if baseline.epoch() == self.graph.epoch() => baseline,
            _ => self.graph.clone(),
        };
        let mut mutated = self.shortcuts(&ctx);
        mutated |= self.dropped_files(&ctx);

        let mut action = None;
        // Bar heights come from `components.bars`: the dense base plus the
        // density control delta and the font scale, clamped against content.
        // Each bar shares the pane pad on both sides, so the kit controls sit
        // inside them with the same inset on every edge.
        let t = theme::tokens_for(ui);
        let tb = t.components.toolbar;
        let bars = t.components.bars;
        let pad_x = tb.pad.round() as i8;
        let bar_pad_y = tokens::stroke::HAIRLINE.round() as i8;
        let tab_pad_y = tokens::space::S1.round() as i8;
        egui::Panel::top("menu-bar")
            .exact_size(bars.menu)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_surface())
                    .inner_margin(Margin::symmetric(pad_x, bar_pad_y)),
            )
            .show(ui, |ui| {
                action = self.top_bar(ui);
            });
        if let Some(action) = action {
            mutated |= self.apply(&ctx, action);
        }

        egui::Panel::top("shelf-tabs")
            .exact_size(bars.shelf_tabs)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_raised())
                    .inner_margin(Margin::symmetric(pad_x, tab_pad_y)),
            )
            .show(ui, |ui| {
                self.shelf_tabs(ui);
            });

        egui::Panel::top("shelf-tools")
            .exact_size(bars.shelf)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_surface())
                    .inner_margin(Margin::symmetric(pad_x, tab_pad_y)),
            )
            .show(ui, |ui| {
                mutated |= self.shelf_tools(&ctx, ui);
            });

        egui::Panel::bottom("key-controls")
            .exact_size(bars.status)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_surface())
                    .inner_margin(Margin::symmetric(pad_x, 0)),
            )
            .show(ui, |ui| {
                self.status_bar(ui);
            });

        let mut key_all = false;
        egui::Panel::bottom("global-timeline")
            .exact_size(bars.timeline)
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_surface())
                    .inner_margin(Margin::same(0)),
            )
            .show(ui, |ui| {
                key_all = self.timeline_bar(&ctx, ui);
            });
        if key_all {
            mutated |= self.key_all_channels(&ctx);
        }

        // The pane state borrows most of `self`, so the dock it draws into is
        // taken out for the call and put back once the panes are done.
        // Keep the Parameters pane at a fixed compact width. This runs only
        // when the window width changes, so a separator drag by the user stays.
        let dock_width = ui.available_width();
        if (self.dock_width - dock_width).abs() > 0.5 {
            self.dock_width = dock_width;
            let params_width = if self.docs_param_width > 0.0 {
                self.docs_param_width
            } else if self.docs_wide_params {
                505.0
            } else {
                theme::PARAMS_WIDTH
            };
            set_dock_widths(&mut self.dock, dock_width, params_width);
            set_dock_widths(&mut self.main_dock, dock_width, params_width);
        }

        let mut dock = match self.workspace_tab {
            WorkspaceTab::Build => std::mem::replace(&mut self.dock, DockState::new(Vec::new())),
            WorkspaceTab::Main => {
                std::mem::replace(&mut self.main_dock, DockState::new(Vec::new()))
            }
        };

        let (
            mutated_dock,
            feedback,
            pending,
            key_all_requested,
            transform_drag_started,
            transform_drag_stopped,
            sculpt_stroke_started,
            sculpt_stroke_stopped,
            open_env_map_prompt,
        ) = {
            let mut viewer = self.pane_viewer();
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(theme::bg_surface())
                        .inner_margin(Margin::same(0)),
                )
                .show(ui, |ui| {
                    let style = dock_style(ui.style().as_ref());
                    DockArea::new(&mut dock)
                        .style(style)
                        .show_close_buttons(true)
                        .show_leaf_close_all_buttons(false)
                        .show_add_buttons(true)
                        .show_add_popup(true)
                        .show_leaf_collapse_buttons(false)
                        .show_inside(ui, &mut viewer);
                });
            (
                viewer.mutated,
                viewer.feedback.take(),
                viewer.pending_pane,
                viewer.key_all_requested,
                viewer.transform_drag_started,
                viewer.transform_drag_stopped,
                viewer.sculpt_stroke_started,
                viewer.sculpt_stroke_stopped,
                viewer.open_env_map_prompt,
            )
        };
        match self.workspace_tab {
            WorkspaceTab::Build => self.dock = dock,
            WorkspaceTab::Main => self.main_dock = dock,
        }

        if open_env_map_prompt {
            self.prompt.open_as(PromptMode::EnvMap);
        }
        if let Some((path, pane)) = pending {
            self.focus_or_add_pane(path, pane);
        }
        if key_all_requested {
            mutated |= self.key_all_channels(&ctx);
        }
        if !self
            .active_dock()
            .iter_all_tabs()
            .any(|(_, tab)| *tab == Pane::Network)
        {
            self.network.tab_requested = false;
        }
        if let Some(message) = feedback {
            self.hint = message.clone();
            self.notify(&ctx, message);
        }
        mutated |= mutated_dock;
        if let Some(id) = self.network.enter_subnet.take() {
            let label = self
                .active_graph()
                .node(id)
                .map(|node| node.title.clone())
                .unwrap_or_else(|| "subnet".to_string());
            self.subnet_path.push(id);
            self.subnet_labels.push(label);
            self.selected = None;
            self.network.fit = true;
            self.viewport.clear_picked();
        }
        if std::mem::take(&mut self.network.exit_subnet) {
            self.subnet_path.pop();
            self.subnet_labels.pop();
            self.selected = self.subnet_path.last().copied();
            self.network.fit = true;
            self.viewport.clear_picked();
        }
        mutated |= self.floating_parameters(&ctx);

        if self.auto_update {
            self.graph.set_frame(self.timeline.frame);
        }

        self.prompt_window(&ctx);
        self.help_window(&ctx);
        self.snackbar(&ctx);

        // One Move/Rotate/Scale drag is one undo step. Record the snapshot
        // before the first edit of the drag and ignore later frames until the
        // pointer is released, so Ctrl+Z restores the transform the drag began
        // with and Ctrl+Shift+Z puts the finished drag back.
        if transform_drag_started {
            self.transform_drag_active = true;
            self.transform_drag_recorded = false;
        }
        let drag_ended = transform_drag_stopped
            || (self.transform_drag_active && !ctx.input(|input| input.pointer.primary_down()));
        // One sculpt stroke is one undo step too: record the state before the
        // press and ignore later frames until the pointer is released.
        if sculpt_stroke_started {
            self.sculpt_drag_active = true;
            self.sculpt_drag_recorded = false;
        }
        if mutated {
            if self.transform_drag_active || self.sculpt_drag_active {
                if !(self.transform_drag_recorded || self.sculpt_drag_recorded) {
                    self.record(before, before_selected, before_timeline);
                    self.transform_drag_recorded = true;
                    self.sculpt_drag_recorded = true;
                }
                self.undo_baseline = None;
            } else {
                self.record(before, before_selected, before_timeline);
                self.undo_baseline = None;
            }
        } else {
            self.undo_baseline = Some(before);
        }
        if drag_ended {
            self.transform_drag_active = false;
            self.transform_drag_recorded = false;
        }
        let sculpt_ended = sculpt_stroke_stopped
            || (self.sculpt_drag_active && !ctx.input(|input| input.pointer.primary_down()));
        if sculpt_ended {
            self.sculpt_drag_active = false;
            self.sculpt_drag_recorded = false;
        }
    }
}

/// State shared with the pane implementations in `panes.rs`.
pub(crate) struct PaneViewer<'a> {
    pub(crate) graph: &'a mut Graph,
    pub(crate) subnet_labels: &'a mut Vec<String>,
    pub(crate) curve_drag: &'a mut Option<(NodeId, usize)>,
    pub(crate) spline_pen: &'a mut Option<(NodeId, Vec<u32>)>,
    pub(crate) sculpt_session: &'a mut Option<SculptSession>,
    pub(crate) handle_axis: &'a mut Option<usize>,
    pub(crate) selected: &'a mut Option<NodeId>,
    pub(crate) viewport: &'a mut Viewport,
    pub(crate) network: &'a mut NetworkEditor,
    pub(crate) geometry: Option<Arc<Geometry>>,
    pub(crate) scene_cache: &'a mut crate::panes::SceneGeometryCache,
    pub(crate) timeline: &'a mut Playback,
    pub(crate) playing: &'a mut bool,
    pub(crate) active_tool: &'a mut ViewportTool,
    pub(crate) spreadsheet_mode: &'a mut SpreadsheetMode,
    pub(crate) open_panes: Vec<Pane>,
    /// The scene file path shown to Python panel contexts.
    pub(crate) scene_path: &'a str,
    pub(crate) pending_pane: Option<(NodePath, Pane)>,
    pub(crate) feedback: Option<String>,
    pub(crate) key_all_requested: bool,
    /// Signals for the one-undo-step viewport transform drag.
    pub(crate) transform_drag_started: bool,
    pub(crate) transform_drag_stopped: bool,
    /// Signals for the one-undo-step sculpt stroke.
    pub(crate) sculpt_stroke_started: bool,
    pub(crate) sculpt_stroke_stopped: bool,
    pub(crate) mutated: bool,
    /// The VOP node the VOP Network pane has selected.
    pub(crate) vop_selected: &'a mut u32,
    /// All selected VOP nodes, including the primary one.
    pub(crate) vop_selected_many: &'a mut Vec<u32>,
    /// The VOP output port a wire is being dragged from, if any.
    pub(crate) vop_link: &'a mut Option<(u32, usize)>,
    /// Undo and redo history for each VOP canvas.
    pub(crate) vop_history: &'a mut std::collections::HashMap<String, crate::panes::VopHistory>,
    /// Whether the VOP Network pane shows the compiled VEX source panel.
    pub(crate) vop_vex_open: &'a mut bool,
    /// The VOP node the compiled VEX panel belongs to.
    pub(crate) vop_vex_node: &'a mut Option<NodeId>,
    /// Input time of the last Copy click, for the Copied note.
    pub(crate) vop_vex_copied: &'a mut f64,
    /// The CHOP node the CHOP Network pane has selected.
    pub(crate) chop_selected: u32,
    /// The LOP node the LOP Network pane has selected.
    pub(crate) lop_selected: u32,
    /// The row of the flattened prim list the LOP pane shows.
    pub(crate) lop_prim: usize,
    /// The COP node the COP Network pane has selected.
    pub(crate) cop_selected: u32,
    /// The preview texture the COP pane keeps between frames.
    pub(crate) cop_texture: Option<egui::TextureHandle>,
    /// Live preview texture for every COP node in the pane's graph.
    pub(crate) cop_thumbs: std::collections::BTreeMap<u32, egui::TextureHandle>,
    /// Where the COP pane's Write PNG button writes the output image.
    pub(crate) cop_out_path: String,
    /// What the last output write said.
    pub(crate) cop_message: String,
    /// The shading node the Material pane has selected.
    pub(crate) mat_selected: u32,
    /// The preview texture the Material pane keeps between frames.
    pub(crate) mat_texture: Option<egui::TextureHandle>,
    /// The graph the preview texture was made from, so it is only rebuilt when
    /// the graph changes.
    pub(crate) mat_preview_key: u64,
    /// The cached CPU preview of an active VEX Surface material, VEX light or
    /// baked texture in the Scene View.
    pub(crate) vex_preview: &'a mut crate::panes::PreviewCache,
    /// Documentation shots draw the preview at its full physical size at once.
    pub(crate) docs_shot: bool,
    /// False for documentation shots, where the offscreen shot fills the
    /// Scene View at full size instead of the live CPU preview overlay.
    pub(crate) vex_overlay: bool,
    /// The work item the TOP pane has selected.
    pub(crate) top_selected: u32,
    /// The TOP graph node the pane shows the items of.
    pub(crate) top_node: u32,
    /// The last TOP cook, kept between frames so the list does not recook.
    pub(crate) top_cook: Option<crate::top::Cook>,
    /// What the last TOP cook said.
    pub(crate) top_message: String,
    /// The worker count the TOP pane's Cook button uses.
    pub(crate) top_workers: u32,
    /// The Render pane's sequence, format and AOV settings.
    pub(crate) render_pane: &'a mut crate::app::RenderPaneState,
    /// The farm Queue pane's server address, form, snapshot and browser queue.
    pub(crate) farm: &'a mut crate::farm::FarmPaneState,
    /// Installed add-on assets for the Add-ons pane and the network Add menu.
    pub(crate) addons: &'a mut Vec<crate::addons::InstalledAsset>,
    /// Desktop Add-ons pane install field.
    pub(crate) addon_path: &'a mut String,
    /// Add-ons pane feedback line.
    pub(crate) addons_message: &'a mut String,
    /// The in-app HScript console state and transcript.
    pub(crate) console: &'a mut crate::hscript::ConsoleState,
    /// Set by the Parameters pane's Load map button on desktop.
    pub(crate) open_env_map_prompt: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_12_docs_scenes_evaluate() {
        // Batch 12 docs scenes build, evaluate and frame without panics.
        for (scene, min_faces) in [
            ("spline-draw", 0usize),
            ("spline-preview", 3),
            ("spline-frozen", 3),
            ("curve-tools", 0),
            ("subdivision-cage", 24),
            ("subdivision-smooth", 24),
        ] {
            let mut app = App::docs(scene).unwrap_or_else(|| panic!("{scene} docs scene"));
            let geometry = app
                .graph
                .evaluate()
                .unwrap_or_else(|| panic!("{scene} evaluates"));
            assert!(
                geometry.positions.iter().all(|point| point.is_finite()),
                "{scene} has finite points"
            );
            assert!(
                geometry.logical_polygons().len() >= min_faces,
                "{scene}: {} polygons",
                geometry.logical_polygons().len()
            );
            if scene.starts_with("spline-") || scene == "curve-tools" {
                assert!(
                    !geometry.display_curves().is_empty(),
                    "{scene} shows its spline curves"
                );
            }
            if scene == "subdivision-smooth" {
                assert!(
                    app.graph
                        .node(app.graph.display.unwrap())
                        .is_some_and(|node| {
                            node.kind == NodeKind::Subdivision
                                && node.params.ev(2) == 1
                                && node.params.ev(7) == 0
                                && node.params.iv(1) == 3
                        }),
                    "subdivision-smooth uses Limit output and Smooth display"
                );
            }
            if scene == "spline-frozen" {
                let faces = geometry.logical_polygons();
                assert!(faces.iter().all(|face| face.len() == 3 || face.len() == 4));
                let prims = &geometry.topology.as_ref().unwrap().prims;
                assert!(prims.iter().all(|prim| prim.kind != "spline"));
                assert!(prims.iter().any(|prim| prim.kind == "polyline"));
            }
            if scene == "spline-preview" {
                let prims = &geometry.topology.as_ref().unwrap().prims;
                assert!(prims.iter().any(|prim| prim.kind == "spline"));
            }
            if scene == "spline-draw" {
                assert_eq!(app.active_tool, ViewportTool::SplinePen);
                assert_eq!(geometry.point_count(), 12);
            }
            if scene == "curve-tools" {
                let prims = &geometry.topology.as_ref().unwrap().prims;
                assert!(prims.iter().any(|prim| prim.kind == "polygon"));
                assert!(prims.iter().filter(|prim| prim.kind == "spline").count() >= 2);
            }
        }
    }

    #[test]
    fn flip_fluid_docs_scene_splashes_water_with_whitewater_inside_the_container() {
        let mut app = App::docs("flip-fluid").expect("flip-fluid docs scene");
        let geometry = app.graph.evaluate().expect("flip-fluid scene evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::FlipSurface);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::Flip);
        assert_eq!(selected.params.f(crate::flip::F_SEPARATION), 0.11);
        assert_eq!(selected.params.iv(crate::flip::F_GRID), 24);
        assert_eq!(selected.params.f(crate::flip::F_VISCOSITY), 0.08);
        assert_eq!(selected.params.f(crate::flip::F_SURFACE_TENSION), 0.12);
        assert_eq!(selected.params.iv(crate::flip::F_SUBSTEPS), 2);
        assert!(selected.params.bv(crate::flip::F_RESEED));
        assert_eq!(selected.params.f(crate::flip::F_VORTICITY), 0.3);
        let detail = |name: &str| {
            geometry
                .detail_attributes
                .floats
                .get(name)
                .and_then(|values| values.first().copied())
                .unwrap_or(0.0)
        };
        assert!(
            detail("flip_surface") > 50.0,
            "the water surface has triangles: {}",
            detail("flip_surface")
        );
        assert!(
            detail("flip_foam") > 0.0 && detail("flip_spray") > 0.0 && detail("flip_bubbles") > 0.0,
            "whitewater foam {} spray {} bubbles {}",
            detail("flip_foam"),
            detail("flip_spray"),
            detail("flip_bubbles")
        );
        let (low, high) = geometry.positions.iter().fold(
            (
                glam::Vec3::splat(f32::INFINITY),
                glam::Vec3::splat(f32::NEG_INFINITY),
            ),
            |(low, high), point| (low.min(*point), high.max(*point)),
        );
        assert!(
            low.x >= -1.45
                && high.x <= 1.45
                && low.y >= -1.45
                && high.y <= 1.45
                && low.z >= -1.45
                && high.z <= 1.45,
            "the water surface stays in the container: {low:?} to {high:?}"
        );
        // With the FLIP node displayed instead, the solver output is the
        // particle cloud: positions inside the container and velocity attributes.
        let solve = app.selected.unwrap();
        app.graph.set_display(Some(solve));
        let particles = app.graph.evaluate().expect("flip particle output");
        assert!(
            particles.point_count() > 800,
            "the emitter fills the container: {}",
            particles.point_count()
        );
        assert_eq!(
            particles.attributes.vectors["v"].len(),
            particles.point_count(),
            "every particle carries a velocity"
        );
        assert!(
            particles.positions.iter().all(|point| {
                point.x >= -1.25
                    && point.x <= 1.25
                    && point.y >= -1.25
                    && point.y <= 1.3
                    && point.z >= -1.25
                    && point.z <= 1.25
            }),
            "every particle stays inside the container"
        );
        assert!(
            particles.attributes.floats["whitewater"]
                .iter()
                .any(|value| *value > 0.0),
            "whitewater flags reach the particle output"
        );
    }

    #[test]
    fn ocean_waves_docs_scene_simulates_a_flipping_sea_with_fold_foam() {
        let mut app = App::docs("ocean-waves").expect("ocean-waves docs scene");
        let geometry = app.graph.evaluate().expect("ocean-waves scene evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::OceanSurface);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::OceanSurface);
        assert_eq!(selected.params.f(crate::ocean::SU_FILL), 1.05);
        assert_eq!(selected.params.f(crate::ocean::SU_SEPARATION), 0.17);
        assert_eq!(selected.params.iv(crate::ocean::SU_GRID), 24);
        let detail = |name: &str| {
            geometry
                .detail_attributes
                .floats
                .get(name)
                .and_then(|values| values.first().copied())
                .unwrap_or(0.0)
        };
        assert!(
            detail("ocean_triangles") > 100.0,
            "the sea meshes to a water surface: {}",
            detail("ocean_triangles")
        );
        assert!(detail("ocean_particles") > 1500.0);
        assert_eq!(detail("ocean_frame"), 24.0);
        assert_eq!(detail("ocean_stepped"), 23.0);
        assert_eq!(
            geometry.detail_attributes.strings["ocean_preset_name"][0],
            "Storm"
        );
        assert!(
            detail("ocean_wave_range") > 0.15,
            "the storm sea has real height: {}",
            detail("ocean_wave_range")
        );
        assert!(
            detail("ocean_foam_vertices") > 0.0 && detail("ocean_foam_coverage") > 0.0,
            "foam marks the folding crests: {} vertices, coverage {}",
            detail("ocean_foam_vertices"),
            detail("ocean_foam_coverage")
        );
        assert!(
            geometry.attributes.floats["foam"].len() == geometry.point_count(),
            "every water vertex carries the foam mask"
        );
        let (low, high) = geometry.positions.iter().fold(
            (
                glam::Vec3::splat(f32::INFINITY),
                glam::Vec3::splat(f32::NEG_INFINITY),
            ),
            |(low, high), point| (low.min(*point), high.max(*point)),
        );
        assert!(
            low.x >= -2.45
                && high.x <= 2.45
                && low.y >= 0.0
                && high.y <= 2.05
                && low.z >= -1.75
                && high.z <= 1.75,
            "the water stays in the tank: {low:?} to {high:?}"
        );
        // The spectrum node output is a real wave-component geometry.
        let spectrum = app
            .network_node(NodeKind::OceanSpectrum)
            .expect("ocean_spectrum node");
        app.graph.set_display(Some(spectrum));
        let waves = app.graph.evaluate().expect("ocean spectrum output");
        assert_eq!(waves.point_count(), 96);
        assert_eq!(waves.detail_attributes.floats["ocean_components"][0], 96.0);
        assert!(waves.attributes.floats["ocean_amplitude"].len() == 96);
        assert!(
            waves.detail_attributes.floats["ocean_significant_height"][0] > 0.3,
            "the storm spectrum is a high sea"
        );
    }

    #[test]
    fn remesh_modes_docs_scene_remeshes_one_torus_three_ways_and_reports_info() {
        use crate::sop_remesh::{P_EDGE, P_MODE, P_TARGET};
        let mut app = App::docs("remesh-modes").expect("remesh-modes docs scene");
        let geometry = app.graph.evaluate().expect("remesh-modes evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::Merge);
        assert_eq!(display.params.iv(0), 3);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::Remesh);
        assert_eq!(selected.title, "decimate");
        assert_eq!(selected.params.ev(P_MODE), 1);
        assert_eq!(selected.params.iv(P_TARGET), 180);
        let by_title = |app: &App, title: &str| {
            app.graph
                .nodes()
                .into_iter()
                .find(|id| app.graph.node(*id).is_some_and(|node| node.title == title))
                .unwrap_or_else(|| panic!("{title} node"))
        };
        let title = ["voxel", "decimate", "isotropic"];
        let mut outputs = Vec::new();
        for name in title {
            let id = by_title(&app, name);
            outputs.push(app.graph.evaluate_node(id).expect("branch cooks"));
        }
        let voxel = &outputs[0];
        assert_eq!(voxel.detail_attributes.strings["remesh_mode"][0], "Voxel");
        assert!(
            voxel
                .logical_polygons()
                .iter()
                .all(|polygon| polygon.len() == 4),
            "voxel branch is quads"
        );
        assert!(voxel.detail_attributes.ints["remesh_after_prims"][0] > 100);
        let decimate = &outputs[1];
        assert_eq!(
            decimate.detail_attributes.strings["remesh_mode"][0],
            "Decimate"
        );
        assert!(
            (decimate.prim_count() as i32 - 180).abs() <= 2,
            "decimate branch prims {}",
            decimate.prim_count()
        );
        let isotropic = &outputs[2];
        assert_eq!(
            isotropic.detail_attributes.strings["remesh_mode"][0],
            "Isotropic"
        );
        assert_eq!(
            isotropic.detail_attributes.ints["remesh_after_prims"][0],
            isotropic.prim_count() as i32
        );
        assert!(
            isotropic.detail_attributes.strings["remesh_info"][0].starts_with("Isotropic · Points"),
            "SOP info line: {}",
            isotropic.detail_attributes.strings["remesh_info"][0]
        );
        // The Merge carries all three branches spaced along X, and the
        // selected Decimate node exposes the info card text the pane reads.
        let bounds = geometry.bounds();
        assert!(
            bounds.size().x > 6.0,
            "three spaced results: {:?}",
            bounds.size()
        );
        let selected_geometry = app.graph.evaluate_node(app.selected.unwrap()).unwrap();
        assert!(
            selected_geometry.detail_attributes.strings["remesh_info"][0]
                .starts_with("Decimate · Points")
        );
        let shot = app.shot_scene(320, 180).expect("headless shot");
        assert!(shot.len() > 1000);
    }

    #[test]
    fn remesh_quad_docs_scene_builds_all_quads_with_symmetry_and_a_crisp_box() {
        use crate::sop_remesh::P_MODE;
        let mut app = App::docs("remesh-quad").expect("remesh-quad docs scene");
        let geometry = app.graph.evaluate().expect("remesh-quad evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::Merge);
        assert_eq!(display.params.iv(0), 2);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::Remesh);
        assert_eq!(selected.title, "quad_organic");
        assert_eq!(selected.params.ev(P_MODE), 3);
        let by_title = |app: &App, title: &str| {
            app.graph
                .nodes()
                .into_iter()
                .find(|id| app.graph.node(*id).is_some_and(|node| node.title == title))
                .unwrap_or_else(|| panic!("{title} node"))
        };
        let organic = app
            .graph
            .evaluate_node(by_title(&app, "quad_organic"))
            .expect("organic branch cooks");
        let box_quad = app
            .graph
            .evaluate_node(by_title(&app, "quad_box"))
            .expect("box branch cooks");
        for geo in [&organic, &box_quad] {
            let polygons = geo.logical_polygons();
            assert!(polygons.len() > 20, "quad polygons {}", polygons.len());
            assert!(
                polygons.iter().all(|polygon| polygon.len() == 4),
                "every output face is a quad"
            );
            assert_eq!(geo.detail_attributes.strings["remesh_mode"][0], "Quad");
            assert_eq!(
                geo.detail_attributes.ints["remesh_quads"][0] as usize,
                polygons.len()
            );
        }
        let info = organic.detail_attributes.strings["remesh_info"][0].clone();
        assert!(info.starts_with("Quad · Points"), "info: {info}");
        assert!(info.contains(" · Quads "), "info lists quads: {info}");
        assert!(
            info.contains(" · Symmetry X"),
            "info lists symmetry: {info}"
        );
        assert_eq!(organic.detail_attributes.strings["remesh_symmetry"][0], "X");
        // The organic branch is mirrored on X: every point has a mirror point.
        for p in &organic.positions {
            let mirror = glam::Vec3::new(-p.x, p.y, p.z);
            assert!(
                organic
                    .positions
                    .iter()
                    .any(|q| (*q - mirror).length() < 1e-4),
                "point {p:?} has no X mirror"
            );
        }
        // The box branch keeps sharp, axis-aligned corners on its bounds.
        let bounds = box_quad.bounds();
        assert!((bounds.min - glam::Vec3::splat(-0.65)).length() < 1e-3);
        assert!((bounds.max - glam::Vec3::splat(0.65)).length() < 1e-3);
        assert!(box_quad.normals.iter().all(|normal| {
            normal.abs().max_element() > 0.99 && normal.abs().min_element() < 0.02
        }));
        let shot = app.shot_scene(320, 180).expect("headless shot");
        assert!(shot.len() > 1000);
    }

    #[test]
    fn metaballs_docs_scene_polygonises_a_blended_manifold_mesh() {
        let mut app = App::docs("metaballs").expect("metaballs docs scene");
        let geometry = app.graph.evaluate().expect("metaballs scene evaluates");
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::Metaball);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::Metaball);
        assert_eq!(selected.params.iv(crate::metaball::MB_RESOLUTION), 48);
        assert!((selected.params.f(crate::metaball::MB_RADIUS_SCALE) - 1.2).abs() < 1e-5);
        assert_eq!(
            geometry.detail_attributes.floats["metaball_elements"][0], 6.0,
            "five positive shapes plus the negative cutter"
        );
        assert!(
            geometry.point_count() > 1000,
            "metaball points {}",
            geometry.point_count()
        );
        assert!(geometry.logical_polygons().len() > 1000);
        let quads = geometry
            .topology
            .as_ref()
            .expect("quad topology")
            .prims
            .iter()
            .filter(|prim| prim.points.len() == 4)
            .count();
        assert!(quads > 100, "quads {quads}");
        let mut edges = std::collections::HashMap::new();
        for triangle in geometry.indices.chunks_exact(3) {
            for (a, b) in [
                (triangle[0], triangle[1]),
                (triangle[1], triangle[2]),
                (triangle[2], triangle[0]),
            ] {
                let key = (a.min(b), a.max(b));
                *edges.entry(key).or_insert(0usize) += 1;
            }
        }
        assert!(
            edges.values().all(|count| *count == 2),
            "every edge is shared by exactly two faces"
        );
        // The negative-weight cutter punches a round hole through the plate:
        // no surface lies on the hole axis inside the plate slab, while a rim
        // of plate vertices surrounds the opening.
        let hole = (-0.55_f32, 0.42_f32);
        let hollow = geometry
            .positions
            .iter()
            .filter(|point| {
                (point.y + 0.66).abs() < 0.25
                    && (point.x - hole.0).powi(2) + (point.z - hole.1).powi(2) < 0.1_f32.powi(2)
            })
            .count();
        assert_eq!(
            hollow, 0,
            "the negative cutter opens the plate: {hollow} points"
        );
        let rim = geometry
            .positions
            .iter()
            .filter(|point| {
                let radius = ((point.x - hole.0).powi(2) + (point.z - hole.1).powi(2)).sqrt();
                (point.y + 0.66).abs() < 0.3 && (0.2..0.5).contains(&radius)
            })
            .count();
        assert!(rim > 20, "the hole has a rim: {rim} vertices");
        let bounds = geometry.bounds();
        assert!(bounds.min.x < -0.65, "ball fills the left side: {bounds:?}");
        assert!(bounds.max.x > 1.2, "box sits on the right: {bounds:?}");
        assert!(
            geometry.positions.iter().all(|point| point.is_finite()),
            "finite points"
        );
        assert!(
            geometry
                .normals
                .iter()
                .all(|normal| (normal.length() - 1.0).abs() < 1e-3),
            "unit normals"
        );
    }

    #[test]
    fn vdb_volume_docs_scene_builds_a_smoothed_level_set_with_slice_preview() {
        let mut app = App::docs("vdb-volume").expect("vdb-volume docs scene");
        let geometry = app.graph.evaluate().expect("vdb-volume scene evaluates");
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::VdbSmooth);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::VdbFromPolygons);
        assert_eq!(selected.params.f(crate::vdb::P_VOXEL), 0.1);
        assert_eq!(selected.params.iv(crate::vdb::P_BAND), 3);
        assert_eq!(geometry.vdbs.len(), 1);
        let grid = &geometry.vdbs[0];
        assert_eq!(grid.class, crate::vdb::VdbClass::LevelSet);
        assert_eq!(grid.name, "surface");
        assert!(grid.active_count() > 1000, "active {}", grid.active_count());
        assert!(!grid.leaves.is_empty());
        // The preview is real geometry: the zero iso-surface plus three slices.
        let proxy = geometry.display_proxy().expect("VDB display preview");
        assert!(
            proxy.tri_count() > 200,
            "preview tris {}",
            proxy.tri_count()
        );
        let pb = proxy.bounds();
        assert!(
            pb.min.x > -2.5 && pb.max.x < 2.5 && pb.min.y > -1.2 && pb.max.y < 1.2,
            "proxy bounds stay on the grid: {:?} {:?}",
            pb.min,
            pb.max
        );
        assert_eq!(proxy.detail_attributes.strings["vdb_preview"][0], "slices");
        assert!(proxy.colors.iter().any(|c| c.z > c.x + 0.2), "inside blue");
        assert!(
            proxy.colors.iter().any(|c| c.x > c.z + 0.2),
            "outside amber"
        );
        // VEX reads the VDB grid: volume sample and gradient at the surface.
        let mut points = crate::geometry::Geometry::new();
        for position in [
            glam::Vec3::new(1.48, 0.0, 0.0),
            glam::Vec3::new(1.1, 0.0, 0.0),
            glam::Vec3::new(3.0, 0.0, 0.0),
        ] {
            points.add_point(position, glam::Vec3::Y, glam::Vec3::ONE, 1.0);
        }
        points.vdbs = geometry.vdbs.clone();
        let vexed = crate::vex::run_mode(
            "@val = volumesample(\"surface\", @P); @grad = volumegradient(\"surface\", @P);",
            &points,
            crate::vex::RunMode::Points,
        )
        .expect("VEX reads the VDB grid");
        let vals = &vexed.attributes.floats["val"];
        let grads = &vexed.attributes.vectors["grad"];
        assert!(vals[0].abs() < 0.2, "surface sample near zero: {}", vals[0]);
        assert!(vals[1] < -0.2, "tube centre is inside: {}", vals[1]);
        assert!(vals[2] > 0.2, "far outside is positive: {}", vals[2]);
        assert!(grads[0].x > 0.2, "gradient points outward: {:?}", grads[0]);
        // Exporting the display grid produces a .vdb that reads back.
        let bytes = crate::vdb_io::write_geometry(&geometry).expect("write VDB");
        assert_eq!(&bytes[0..4], &[0x20, 0x42, 0x44, 0x56]);
        let back = crate::vdb_io::read_bytes(&bytes).expect("read VDB");
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].name, "surface");
        assert_eq!(back[0].active_count(), grid.active_count());
        assert_eq!(back[0].leaves.len(), grid.leaves.len());
    }

    #[test]
    fn chop_animation_docs_scene_drives_sop_and_obj_parameters_with_keys_and_tangents() {
        let mut app = App::docs("chop-animation").expect("chop-animation docs scene");
        assert_eq!(
            App::pane_from_shot("chop-animation"),
            Some(Pane::AnimationEditor),
            "the scene opens the Animation Editor"
        );
        let sway_id = app.selected.expect("selected node");
        let selected = app.graph.node(sway_id).expect("selected node").clone();
        assert_eq!(selected.kind, NodeKind::Transform);
        assert_eq!(selected.title, "sway");
        // Bezier keys with manual tangents for the animation editor.
        let curve = selected
            .anim
            .get(&crate::anim::channel(0, 1))
            .expect("keyed Translate Y");
        assert_eq!(curve.keys.len(), 3);
        assert!(
            curve
                .keys
                .iter()
                .all(|key| key.interp == crate::anim::Interpolation::Bezier)
        );
        assert_eq!(curve.keys[1].in_tangent, Some(0.06));
        assert_eq!(curve.keys[1].out_tangent, Some(-0.06));
        assert_eq!(curve.value(1.0), Some(0.0));
        assert!((curve.value(12.0).unwrap() - 0.42).abs() < 1e-5);
        // Translate is one vector channel: X, Y and Z share vector keys.
        let track = crate::anim::VectorChannel::from_anim(&selected.anim, 0);
        assert_eq!(track.key_count(), 3, "three vector keys");
        assert_eq!(track.scalar_keys(), 9, "three components on three keys");
        assert_eq!(track.key_frames(), vec![1.0, 12.0, 24.0]);
        assert!(track.has_key(12.0));
        let peak = track.value(12.0);
        assert!((peak.x - 0.18).abs() < 1e-5);
        assert!((peak.y - 0.42).abs() < 1e-5);
        assert!((peak.z + 0.12).abs() < 1e-5);
        for axis in 0..3 {
            assert_eq!(selected.anim[&crate::anim::channel(0, axis)].keys.len(), 3);
        }
        // The CHOP network runs the cascaded Lag and Expression channels and
        // exports one to a SOP parameter and one to an OBJ (Xform) parameter.
        let net = app
            .graph
            .chop_network(Some("motion"))
            .expect("CHOP Network motion");
        let (settings, channels, report) = app.graph.chop_run_at(net, 7.0).expect("chop run");
        assert_eq!(settings.rate, 24.0);
        let names: Vec<&str> = channels
            .iter()
            .map(|channel| channel.name.as_str())
            .collect();
        assert_eq!(names, vec!["sway_x", "lift"]);
        let targets: Vec<String> = report
            .export_targets
            .iter()
            .map(|target| target.target_text())
            .collect();
        assert_eq!(
            targets,
            vec![
                "sway.Translate.x".to_string(),
                "/obj/boom.Translate.y".to_string()
            ]
        );
        let boom = app
            .graph
            .nodes()
            .into_iter()
            .find(|id| {
                app.graph
                    .node(*id)
                    .is_some_and(|node| node.title == "boom" && node.kind == NodeKind::ObjXform)
            })
            .expect("ObjXform boom");
        let centroid = |geometry: &Geometry| {
            let sum: glam::Vec3 = geometry.positions.iter().copied().sum();
            sum / geometry.point_count().max(1) as f32
        };
        app.graph.set_frame(1.0);
        let sway_first = centroid(
            &app.graph
                .evaluate_node(sway_id)
                .expect("sway evaluates at frame 1"),
        );
        let boom_first = centroid(
            &app.graph
                .evaluate_node(boom)
                .expect("boom evaluates at frame 1"),
        );
        app.graph.set_frame(7.0);
        let sway_later = centroid(
            &app.graph
                .evaluate_node(sway_id)
                .expect("sway evaluates at frame 7"),
        );
        let boom_later = centroid(
            &app.graph
                .evaluate_node(boom)
                .expect("boom evaluates at frame 7"),
        );
        assert!(
            sway_later.x - sway_first.x > 0.2,
            "the exported channel drives the Transform X: {} -> {}",
            sway_first.x,
            sway_later.x
        );
        assert!(
            (boom_later.y - boom_first.y - 0.11).abs() < 0.03,
            "the exported channel drives the ObjXform Y: {} -> {}",
            boom_first.y,
            boom_later.y
        );
        // The stored parameters stay untouched; the export only overrides the
        // resolved values during the cook.
        assert_eq!(app.graph.node(sway_id).unwrap().params.v(0).x, 0.0);
        assert_eq!(app.graph.node(boom).unwrap().params.v(1).y, 0.2);
        app.graph.set_frame(24.0);
        let geometry = app.graph.evaluate().expect("display evaluates");
        assert!(geometry.point_count() > 100, "ring and cube are displayed");
        assert!(crate::cook::error_for("motion").is_none());
    }

    #[test]
    fn mpm_softbody_docs_scene_settles_snow_sand_and_mud_on_the_floor() {
        let mut app = App::docs("mpm-softbody").expect("mpm-softbody docs scene");
        let geometry = app.graph.evaluate().expect("mpm-softbody scene evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::Merge);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::Mpm);
        assert_eq!(selected.params.ev(crate::softbody::M_MATERIAL), 1);
        assert_eq!(selected.params.f(crate::softbody::M_FRICTION), 0.75);
        assert_eq!(selected.params.f(crate::softbody::M_CFL), 0.8);
        // Three 512 particle solvers, each with 12 triangles per particle cube.
        assert_eq!(geometry.tri_count(), 3 * 512 * 12);
        assert!(geometry.tri_count() > 10000);
        // Every pile sits above the floor and inside its own column.
        let bounds = geometry.bounds();
        assert!(
            bounds.min.y > -0.02,
            "piles rest on the floor: {}",
            bounds.min.y
        );
        assert!(bounds.max.y < 1.2, "piles have fallen: {}", bounds.max.y);
        assert!(bounds.min.x > -2.2 && bounds.max.x < 2.2);
        // The sand node's detail readbacks are available when it is displayed.
        let sand = app.selected.unwrap();
        app.graph.set_display(Some(sand));
        let sand_out = app.graph.evaluate().expect("sand evaluates");
        let detail = |g: &crate::geometry::Geometry, name: &str| {
            g.detail_attributes
                .floats
                .get(name)
                .and_then(|values| values.first().copied())
                .unwrap_or(0.0)
        };
        assert_eq!(detail(&sand_out, "mpm_particles"), 512.0);
        assert!(detail(&sand_out, "mpm_substeps") >= 2.0);
        assert!(detail(&sand_out, "mpm_cfl") <= 0.8 + 1e-3);
        assert_eq!(detail(&sand_out, "mpm_frame"), 24.0);
        assert!(detail(&sand_out, "mpm_max_speed") < 2.0);
        // Orange-tan sand vertices.
        assert!(sand_out.colors[0].x > sand_out.colors[0].z);
    }

    #[test]
    fn fem_softbody_docs_scene_deforms_two_blocks_on_the_floor() {
        let mut app = App::docs("fem-softbody").expect("fem-softbody docs scene");
        let geometry = app.graph.evaluate().expect("fem-softbody scene evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::Merge);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::Fem);
        assert_eq!(selected.params.ev(crate::softbody::F_MATERIAL), 0);
        assert_eq!(selected.params.f(crate::softbody::F_YOUNGS), 30000.0);
        assert!(geometry.point_count() > 100);
        let bounds = geometry.bounds();
        assert!(
            bounds.min.y >= -0.02,
            "blocks rest on the floor: {}",
            bounds.min.y
        );
        assert!(bounds.max.y < 0.95, "blocks have fallen: {}", bounds.max.y);
        // The selected Jelly block deformed on impact.
        let jelly = app.selected.unwrap();
        app.graph.set_display(Some(jelly));
        let jelly_out = app.graph.evaluate().expect("jelly evaluates");
        let detail = |g: &crate::geometry::Geometry, name: &str| {
            g.detail_attributes
                .floats
                .get(name)
                .and_then(|values| values.first().copied())
                .unwrap_or(0.0)
        };
        assert!(detail(&jelly_out, "fem_tets") > 100.0);
        assert!(detail(&jelly_out, "fem_nodes") > 20.0);
        assert!(
            detail(&jelly_out, "fem_max_displacement") > 0.05,
            "the jelly block deformed: {}",
            detail(&jelly_out, "fem_max_displacement")
        );
        assert_eq!(detail(&jelly_out, "fem_frame"), 36.0);
        assert!(detail(&jelly_out, "fem_substeps") >= 2.0);
        // The Soft block reads the Collision Ground on its second input.
        let soft = app
            .graph
            .nodes()
            .into_iter()
            .find(|id| {
                app.graph
                    .node(*id)
                    .is_some_and(|node| node.kind == NodeKind::Fem && node.title == "fem_soft")
            })
            .expect("fem_soft node");
        app.graph.set_display(Some(soft));
        let soft_out = app.graph.evaluate().expect("soft evaluates");
        assert!(
            soft_out.attributes.floats["fem_plastic"]
                .iter()
                .any(|value| *value > 0.0)
        );
    }

    #[test]
    fn softbody_docs_scenes_render_headless() {
        let directory =
            std::env::temp_dir().join(format!("stream-softbody-render-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("temp folder");
        for scene in ["mpm-softbody", "fem-softbody"] {
            let app = App::docs(scene).expect("docs scene");
            let text = app
                .graph
                .to_scene_json(&crate::anim::Playback::default())
                .expect("scene json");
            let path = directory.join(format!("{scene}.json"));
            std::fs::write(&path, text).expect("write scene");
            let output = directory.join(format!("{scene}.png"));
            let mut request = crate::headless::StillRequest::default();
            request.path = output.clone();
            request.width = 320;
            request.height = 200;
            request.samples = 1;
            crate::headless::render_scene(&path, &request).expect("headless render");
            let bytes = std::fs::metadata(&output).expect("render exists").len();
            assert!(bytes > 2000, "{scene} render has content: {bytes} bytes");
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn point_cloud_docs_scene_scatters_transfers_and_merges_points() {
        let mut app = App::docs("point-cloud").expect("point-cloud docs scene");
        let geometry = app.graph.evaluate().expect("point-cloud scene evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::PointCloudMerge);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::AttributeFromPointCloud);
        assert_eq!(
            selected.params.string(crate::pointcloud::AFPC_ATTRIBUTES),
            "Cd"
        );
        assert_eq!(selected.params.ev(crate::pointcloud::AFPC_TRANSFER), 1);
        assert_eq!(selected.params.f(crate::pointcloud::AFPC_RADIUS), 0.45);
        assert_eq!(selected.params.f(crate::pointcloud::AFPC_FALLOFF), 1.5);
        assert_eq!(selected.params.iv(crate::pointcloud::AFPC_MAX_POINTS), 12);
        let cloud = geometry.pointcloud.as_ref().expect("merged cloud payload");
        assert_eq!(cloud.len(), geometry.positions.len());
        assert!(
            cloud.len() >= 700 + 190,
            "the shell and the core merge: {} points",
            cloud.len()
        );
        assert!(
            geometry.indices.is_empty(),
            "a point cloud has no triangles"
        );

        let find = |app: &App, title: &str| {
            app.graph
                .nodes()
                .into_iter()
                .find(|id| app.graph.node(*id).is_some_and(|node| node.title == title))
                .expect("scene node")
        };
        let shell = find(&app, "shell");
        app.graph.set_display(Some(shell));
        let shell_geometry = app.graph.evaluate().expect("shell evaluates");
        let shell_cloud = shell_geometry.pointcloud.as_ref().expect("shell cloud");
        assert_eq!(shell_cloud.len(), 700);
        let transfer = find(&app, "transfer");
        app.graph.set_display(Some(transfer));
        let transfer_geometry = app.graph.evaluate().expect("transfer evaluates");
        let detail = |name: &str| {
            transfer_geometry
                .detail_attributes
                .floats
                .get(name)
                .and_then(|values| values.first().copied())
                .unwrap_or(0.0)
        };
        assert_eq!(detail("afpc_target_points"), 700.0);
        assert_eq!(detail("afpc_source_points"), 200.0);
        assert_eq!(detail("afpc_attributes"), 1.0);
        assert!(
            detail("afpc_written") > 60.0,
            "the core colours reach shell points near it: {}",
            detail("afpc_written")
        );
        let transfer_cloud = transfer_geometry
            .pointcloud
            .as_ref()
            .expect("transfer cloud");
        assert_eq!(transfer_cloud.len(), shell_cloud.len());
        let changed = shell_cloud
            .colors
            .iter()
            .zip(&transfer_cloud.colors)
            .filter(|(before, after)| (**before - **after).length() > 0.01)
            .count();
        assert!(
            changed > 60,
            "the weighted transfer recolours the shell: {changed} points changed"
        );
    }

    #[test]
    fn point_cloud_docs_scene_draws_coloured_points_in_the_headless_render() {
        let mut app = App::docs("point-cloud").expect("point-cloud docs scene");
        app.timeline.frame = 24.0;
        let pixels = app.shot_scene(480, 270).expect("headless render");
        assert_eq!(pixels.len(), 480 * 270 * 4);
        let background = [pixels[0], pixels[1], pixels[2], pixels[3]];
        let mut differing = 0usize;
        let mut coloured = 0usize;
        for pixel in pixels.chunks_exact(4) {
            if pixel != background {
                differing += 1;
            }
            let high = pixel[0].max(pixel[1]).max(pixel[2]);
            let low = pixel[0].min(pixel[1]).min(pixel[2]);
            if high > 90 && high - low > 40 {
                coloured += 1;
            }
        }
        assert!(
            differing > 400,
            "the point clouds are visible in the render: {differing} pixels differ from the background"
        );
        assert!(
            coloured > 200,
            "the cloud colours show in the render: {coloured} coloured pixels"
        );
    }

    #[test]
    fn pyro_fire_docs_scene_builds_density_over_frames_and_outputs_a_fire_volume() {
        let mut app = App::docs("pyro-fire").expect("pyro-fire docs scene");
        let geometry = app.graph.evaluate().expect("pyro-fire scene evaluates");
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::VolumeVisualize);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::Pyro);
        assert_eq!(selected.params.f(crate::pyro::Y_VOXEL), 0.11);
        assert_eq!(selected.params.f(crate::pyro::Y_DISSIPATION), 0.1);
        assert_eq!(selected.params.iv(crate::pyro::Y_DIVERGENCE), 12);
        let detail = |g: &Geometry, name: &str| {
            g.detail_attributes
                .floats
                .get(name)
                .and_then(|values| values.first().copied())
                .unwrap_or(0.0)
        };
        assert_eq!(geometry.volumes.len(), 3, "density, temperature and fuel");
        for name in ["density", "temperature", "fuel"] {
            assert!(
                geometry.volumes.iter().any(|volume| volume.name == name),
                "the volume payload includes {name}"
            );
        }
        assert_eq!(detail(&geometry, "volume_render"), 1.0);
        assert_eq!(detail(&geometry, "volume_display"), 1.0);
        assert_eq!(
            geometry.detail_attributes.strings["volume_field"][0],
            "Fire"
        );
        assert_eq!(detail(&geometry, "pyro_frame"), 24.0);
        assert!(
            detail(&geometry, "pyro_density") > 1.0,
            "density at frame 24: {}",
            detail(&geometry, "pyro_density")
        );
        assert!(detail(&geometry, "pyro_temperature") > 0.5);
        assert!(detail(&geometry, "pyro_burning_cells") >= 1.0);
        // Density grows from an early frame to frame 24: the smoke builds up.
        let early = app.graph.evaluate_at(4.0).expect("early pyro frame");
        assert_eq!(detail(&early, "pyro_frame"), 4.0);
        assert!(detail(&early, "pyro_density") > 0.0);
        assert!(
            detail(&geometry, "pyro_density") > detail(&early, "pyro_density"),
            "density grows over frames: {} vs {}",
            detail(&geometry, "pyro_density"),
            detail(&early, "pyro_density")
        );
        let density = geometry
            .volumes
            .iter()
            .find(|volume| volume.name == "density")
            .expect("density volume");
        let peak_density = density.values.iter().copied().fold(0.0f32, f32::max);
        assert!(
            peak_density > 0.02,
            "the density field carries smoke: peak {peak_density}"
        );
        assert!(
            density
                .values
                .iter()
                .all(|value| value.is_finite() && *value >= 0.0),
            "density values are finite and non-negative"
        );
        let temperature = geometry
            .volumes
            .iter()
            .find(|volume| volume.name == "temperature")
            .expect("temperature volume");
        assert!(
            temperature.values.iter().any(|value| *value > 0.1),
            "the temperature field carries heat"
        );
    }

    #[test]
    fn vellum_cloth_docs_scene_stitches_then_tears_the_seam() {
        let mut app = App::docs("vellum-cloth").expect("vellum-cloth docs scene");
        let geometry = app.graph.evaluate().expect("vellum-cloth scene evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        assert!(
            geometry.point_count() >= 162,
            "two 9 by 9 panels: {}",
            geometry.point_count()
        );
        let detail = |name: &str| geometry.detail_attributes.floats[name][0];
        assert_eq!(
            detail("vellum_stitches"),
            9.0,
            "nine seam stitches are sewn"
        );
        assert!(
            detail("vellum_broken_stitches") >= 1.0,
            "the seam tears at the low threshold: {}",
            detail("vellum_broken_stitches")
        );
        let tear = geometry
            .groups
            .points
            .get("tear")
            .expect("the tear group is written back");
        assert!(!tear.is_empty(), "the torn seam has tear points");
        let broken = &geometry.attributes.floats["broken"];
        assert_eq!(broken.len(), geometry.point_count());
        assert!(tear.iter().all(|&index| broken[index as usize] >= 0.5));
        let top = geometry
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (top - 2.2).abs() < 0.1,
            "the pinned top edge of the left panel stays up: {top}"
        );
        let lowest = geometry
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            lowest >= -0.05,
            "the torn panel rests on the floor: {lowest}"
        );
        // Only the seam stitches tear; the left panel hangs intact and the
        // right panel ends up on the floor.
        assert_eq!(
            detail("vellum_broken"),
            detail("vellum_broken_stitches"),
            "only stitch links break in the scene"
        );
        let left_low = geometry.positions[..81]
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        let right_low = geometry.positions[81..]
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            left_low > 0.9,
            "the stitched left panel stays up: {left_low}"
        );
        assert!(
            right_low < 0.9,
            "the torn right panel drops from the seam: {right_low}"
        );
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::Vellum);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::Vellum);
        assert_eq!(selected.params.string(crate::sim::V_STITCH_A), "seam_a");
        assert_eq!(selected.params.string(crate::sim::V_STITCH_B), "seam_b");
        assert_eq!(selected.params.f(crate::sim::V_TEAR), 0.04);
        assert!(selected.params.bv(crate::sim::V_SELF_COLLISION));
    }

    #[test]
    fn fracture_docs_scene_solves_broken_glue_on_the_ground() {
        let mut app = App::docs("fracture").expect("fracture docs scene");
        let geometry = app.graph.evaluate().expect("fracture scene evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let info = geometry.fracture.as_ref().expect("fractured pieces");
        assert_eq!(info.pieces.len(), 12, "the wall cracks into 12 cells");
        assert!(
            geometry.detail_attributes.floats["rbd_broken"][0] > 0.0,
            "the glue breaks when the wall hits the ground"
        );
        assert_eq!(
            geometry.detail_attributes.floats["rbd_bonds"][0],
            geometry.detail_attributes.floats["constraint_count"][0],
            "every Fracture Configure bond reaches RBD Solve"
        );
        let lowest = geometry
            .positions
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(lowest >= -0.05, "the pieces rest on the ground: {lowest}");
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::RbdSolve);
        // Glue strength and impact separation are readable from the RBD Solve
        // readback and visible as markers: intact bonds keep a magenta
        // marker, broken bonds lose it, and the impact impulse is reported.
        let detail = |name: &str| geometry.detail_attributes.floats[name][0];
        let bonds = detail("rbd_bonds");
        let remaining = detail("rbd_glue_remaining");
        let broken_glue = detail("rbd_glue_broken");
        assert_eq!(bonds, detail("constraint_count"));
        assert_eq!(
            remaining + broken_glue,
            bonds,
            "intact and broken glue add up"
        );
        assert_eq!(detail("rbd_glue_markers"), remaining);
        assert!(detail("rbd_impact") > 0.1, "the impact impulse is reported");
        assert!(detail("rbd_glue_strength") > 0.0 && detail("rbd_glue_strength") <= 1.0);
        // The fractured pieces keep the terracotta wall colour, never grey.
        let terracotta = geometry
            .colors
            .iter()
            .filter(|color| color.x > color.y * 1.15 && color.x > color.z * 1.5)
            .count();
        assert!(
            terracotta * 10 > geometry.point_count() * 6,
            "the wall keeps its source terracotta colour: {terracotta} of {}",
            geometry.point_count()
        );
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::RbdSolve);
        assert_eq!(selected.params.ev(17), 0, "convex hull collision per piece");
        assert!(selected.params.bv(18), "glue markers are on");
        let glue = app
            .graph
            .nodes()
            .into_iter()
            .find(|id| {
                app.graph
                    .node(*id)
                    .is_some_and(|node| node.kind == NodeKind::FractureConfigure)
            })
            .expect("Fracture Configure node");
        assert_eq!(
            app.graph
                .node(glue)
                .unwrap()
                .params
                .f(crate::sop_fracture::C_BREAK_FORCE),
            4.4
        );
    }

    #[test]
    fn spline_pen_and_subdivision_keys_work_in_the_scene_view() {
        use egui_kittest::Harness;

        fn scene_harness(scene: &'static str) -> Harness<'static, App> {
            let app = App::docs(scene).expect("docs scene");
            let mut harness = Harness::builder()
                .with_size(egui::Vec2::new(1440.0, 900.0))
                .with_accessibility_check(false)
                .build_ui_state(
                    move |ui, app: &mut App| {
                        if ui.ctx().cumulative_pass_nr() == 0 {
                            crate::theme::apply(ui.ctx());
                            return;
                        }
                        app.shot_ui(scene, ui);
                    },
                    app,
                );
            harness.run();
            harness
        }

        // Spline pen: a click on empty ground in the spline-draw scene places
        // a control point on the selected spline network and starts a curve.
        let mut harness = scene_harness("spline-draw");
        let net = harness
            .state()
            .graph
            .nodes()
            .into_iter()
            .find(|id| {
                harness
                    .state()
                    .graph
                    .node(*id)
                    .is_some_and(|node| node.kind == NodeKind::SplineNetwork)
            })
            .expect("spline network node");
        let before = harness
            .state_mut()
            .graph
            .evaluate_node(net)
            .expect("network")
            .point_count();
        assert_eq!(before, 12);
        let empty_ground = egui::pos2(950.0, 430.0);
        harness.hover_at(empty_ground);
        harness.step();
        harness.drag_at(empty_ground);
        harness.step();
        harness.drop_at(empty_ground);
        harness.run();
        let placed = harness
            .state_mut()
            .graph
            .evaluate_node(net)
            .expect("network")
            .point_count();
        assert_eq!(placed, before + 1, "the click places one control point");
        let pen = harness
            .state()
            .spline_pen
            .clone()
            .expect("the pen holds the curve in progress");
        assert_eq!(pen.0, net);
        assert_eq!(pen.1.len(), 1);
        // Enter finishes the curve: the pen closes and the point stays.
        harness.hover_at(empty_ground);
        harness.run();
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(
            harness.state().spline_pen.is_none(),
            "Enter finishes the curve"
        );
        let node = harness.state().graph.node(net).expect("network").clone();
        let controls = node.params.string(0);
        assert!(
            controls.starts_with("0, 0, 0; 1.5, 0.5, 0.6;") && controls.matches(';').count() == 12,
            "existing control points stay and the placed point is added: {controls}"
        );

        // Subdivision: `]` and `[` refine the displayed node while the pointer
        // is over the Scene View, and the refined mesh gets denser.
        let mut harness = scene_harness("subdivision-cage");
        let subdiv = harness.state().graph.display.expect("subdivision display");
        assert_eq!(harness.state().graph.node(subdiv).unwrap().params.iv(1), 2);
        let coarse = harness
            .state_mut()
            .graph
            .evaluate_node(subdiv)
            .expect("subdivision")
            .point_count();
        let over_cage = egui::pos2(760.0, 420.0);
        harness.hover_at(over_cage);
        harness.run();
        harness.key_press(egui::Key::CloseBracket);
        harness.run();
        assert_eq!(
            harness.state().graph.node(subdiv).unwrap().params.iv(1),
            3,
            "] raises the subdivision level"
        );
        let refined = harness
            .state_mut()
            .graph
            .evaluate_node(subdiv)
            .expect("subdivision")
            .point_count();
        assert!(
            refined > coarse,
            "one more iteration refines the mesh: {coarse} -> {refined}"
        );
        harness.hover_at(over_cage);
        harness.run();
        harness.key_press(egui::Key::OpenBracket);
        harness.run();
        assert_eq!(
            harness.state().graph.node(subdiv).unwrap().params.iv(1),
            2,
            "[ lowers the subdivision level"
        );
        let lowered = harness
            .state_mut()
            .graph
            .evaluate_node(subdiv)
            .expect("subdivision")
            .point_count();
        assert_eq!(lowered, coarse, "lowering returns the coarser mesh");
    }

    #[test]
    fn compile_to_vex_button_opens_the_read_only_panel_and_copy_copies_the_source() {
        use egui_kittest::{Harness, kittest::Queryable};
        let app = App::docs("vop").expect("vop docs app");
        // The dock splitters of the full workspace have no accessible name;
        // this test is about the VOP toolbar button and the VEX panel.
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(1440.0, 900.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, app: &mut App| {
                    if ui.ctx().cumulative_pass_nr() == 0 {
                        crate::theme::apply(ui.ctx());
                        return;
                    }
                    app.shot_ui("vop", ui);
                },
                app,
            );
        harness.run();
        assert!(!harness.state().vop_vex_open, "the panel starts closed");
        assert!(
            harness.query_by_label("Copy").is_none(),
            "no compiled source is shown before the button is clicked"
        );
        harness.get_by_label("Compile to VEX").click();
        harness.run();
        assert!(
            harness.state().vop_vex_open,
            "the toolbar button compiles the network and opens the panel"
        );
        assert!(
            harness.query_by_label("Hide VEX").is_some(),
            "the button toggles to Hide VEX"
        );
        assert!(
            harness.query_by_label("VEX SOURCE").is_some(),
            "the read-only source panel is shown"
        );
        let id = harness
            .state()
            .network_node(NodeKind::VopNetwork)
            .expect("VOP network node");
        let node = harness
            .state()
            .graph
            .node(id)
            .expect("selected VOP node")
            .clone();
        let settings = crate::vop::Settings::from_values(&node.params);
        let graph = crate::vop::graph_from_values(&node.params);
        let source = graph
            .compile_vex(crate::vop::Target::Geometry, &settings.bind)
            .expect("the shot network compiles")
            .source()
            .to_string();
        assert!(
            source.contains("float v1 = @Time;"),
            "unexpected source:\n{source}"
        );
        harness.get_by_label("Copy").click();
        // One frame only: the CopyText command belongs to the frame that
        // handles the click.
        harness.step();
        let copied = harness.output().platform_output.commands.iter().any(
            |command| matches!(command, egui::OutputCommand::CopyText(text) if *text == source),
        );
        assert!(
            copied,
            "Copy must put the compiled VEX source on the clipboard"
        );
    }

    #[test]
    fn vex_surface_docs_shot_draws_with_and_without_a_snippet_error() {
        use crate::nodes::Value;
        for bad in [false, true] {
            let mut app = App::docs("vex-surface").expect("docs app");
            if bad {
                let id = app
                    .network_node(NodeKind::MatNetwork)
                    .expect("material node");
                let node = app.graph.node_mut(id).expect("material node");
                node.params.0[crate::shader::P_VEXPRESSION] = Value::Text("@Cd = ;".to_string());
            }
            let shot = crate::uishot::shot(&mut app, "vex-surface", 800, 600).expect("shot");
            let (colours, varied) = shot.variety();
            assert!(colours > 8, "bad={bad} drew {colours} colours");
            assert!(varied > 2_000, "bad={bad} painted {varied} pixels");
        }
    }

    #[test]
    fn vex_light_docs_shot_draws_with_and_without_a_snippet_error() {
        use crate::nodes::Value;
        for bad in [false, true] {
            let mut app = App::docs("vex-light").expect("docs app");
            if bad {
                let id = app.network_node(NodeKind::Light).expect("light node");
                let node = app.graph.node_mut(id).expect("light node");
                node.params.0[crate::nodes::LIGHT_P_VEX] = Value::Text("@Cd = ;".to_string());
            }
            let shot = crate::uishot::shot(&mut app, "vex-light", 800, 600).expect("shot");
            let (colours, varied) = shot.variety();
            assert!(colours > 8, "bad={bad} drew {colours} colours");
            assert!(varied > 2_000, "bad={bad} painted {varied} pixels");
        }
    }

    #[test]
    fn addons_docs_shot_builds_a_trial_node_from_the_seeded_asset_and_saves_it() {
        use crate::addons::ParamKind;
        use crate::nodes::Value;
        let mut app = App::docs("addons").expect("addons docs shot");
        assert_eq!(app.addons.len(), 1, "the shot seeds the trial add-on");
        let asset = app.addons[0].clone();
        assert_eq!(asset.file_name, "stream_trial.hda");
        assert_eq!(asset.operators.len(), 1);
        let operator = &asset.operators[0];
        assert_eq!(operator.type_name, "stream::trial::1.0");
        assert_eq!(operator.label, "Trial Operator");
        assert_eq!(operator.promoted, vec!["amount", "segments", "twist"]);
        assert_eq!(operator.inputs.len(), 1);

        let id = app.selected.expect("the add-on node is selected");
        let node = app.graph.node(id).expect("add-on node");
        assert_eq!(node.kind, NodeKind::Addon);
        assert_eq!(node.title, "Trial Operator");
        let addon = node.addon.as_ref().expect("operator snapshot");
        assert_eq!(addon.asset_id, asset.id);
        assert_eq!(addon.type_name(), "stream::trial::1.0");
        assert_eq!(addon.promoted(), vec!["amount", "segments", "twist"]);
        assert_eq!(addon.input_count(), 1);
        assert_eq!(node.params.0.len(), 11);
        assert_eq!(node.params.0[0], Value::Float(0.75));
        assert_eq!(node.params.0[1], Value::Int(24));

        let param = |name: &str| {
            addon
                .params()
                .iter()
                .find(|param| param.name == name)
                .unwrap_or_else(|| panic!("parameter {name}"))
        };
        let amount = param("amount");
        assert_eq!(amount.kind, ParamKind::Float);
        assert_eq!(amount.default, Value::Float(0.75));
        assert_eq!((amount.min, amount.max), (Some(0.0), Some(1.0)));
        assert!(amount.promoted);
        let direction = param("direction");
        assert_eq!(direction.kind, ParamKind::Menu);
        let menu: Vec<&str> = direction
            .menu
            .iter()
            .map(|entry| entry.label.as_str())
            .collect();
        assert_eq!(menu, ["Drop Down", "Grow Out", "Swirl"]);
        assert_eq!(param("profile").kind, ParamKind::Ramp);
        assert_eq!(param("offset").kind, ParamKind::Vector);
        assert_eq!(param("enabled").kind, ParamKind::Toggle);
        assert_eq!(param("label").kind, ParamKind::String);

        // The node, its templates and its values travel through the scene file.
        let json = app
            .graph
            .to_scene_json(&app.timeline)
            .expect("serialize scene");
        assert!(json.contains("stream::trial::1.0"));
        let (loaded, _playback) = Graph::from_scene_json(&json).expect("scene loads");
        let loaded_id = loaded
            .nodes()
            .into_iter()
            .find(|id| {
                loaded
                    .node(*id)
                    .is_some_and(|node| node.kind == NodeKind::Addon)
            })
            .expect("add-on node reloads");
        let loaded_node = loaded.node(loaded_id).expect("loaded node");
        assert_eq!(loaded_node.title, "Trial Operator");
        assert_eq!(loaded_node.params.0, node.params.0);
        assert_eq!(loaded_node.addon.as_ref().unwrap().params().len(), 11);

        // The shot draws the pane, the template controls and the node.
        let shot = crate::uishot::shot(&mut app, "addons", 800, 600).expect("shot");
        let (colours, varied) = shot.variety();
        assert!(colours > 8, "drew {colours} colours");
        assert!(varied > 2_000, "painted {varied} pixels");
    }

    use crate::test_harness::{
        cell_rect, context_shelf_row_frame, pointer_button, raw_input, shelf_row_frame,
    };

    fn app_shelf_frame(
        ctx: &egui::Context,
        app: &mut App,
        time: f64,
        events: Vec<egui::Event>,
    ) -> bool {
        let mut clicked = false;
        let mut output = ctx.run_ui(raw_input(time, events), |ui| {
            let frame_ctx = ui.ctx().clone();
            clicked = app.shelf_tools(&frame_ctx, ui);
        });
        output.textures_delta.clear();
        clicked
    }

    fn app_click_cell(ctx: &egui::Context, app: &mut App, center: egui::Pos2, start: f64) -> bool {
        app_shelf_frame(
            ctx,
            app,
            start + 0.1,
            vec![egui::Event::PointerMoved(center)],
        );
        app_shelf_frame(ctx, app, start + 0.2, vec![pointer_button(center, true)]);
        app_shelf_frame(ctx, app, start + 0.3, vec![pointer_button(center, false)])
    }

    #[test]
    fn hom_node_parm_and_frame_change_the_scene() {
        crate::python::init();
        assert!(crate::python::available(), "Python must be available");
        let mut graph = Graph::new();
        let block = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        let tilt = graph.add_node(NodeKind::Transform, [240.0, 0.0]);
        graph.connect(block, tilt, 0);
        graph.set_display(Some(tilt));
        graph.set_playback(Playback {
            start: 1.0,
            end: 60.0,
            fps: 24.0,
            frame: 24.0,
        });
        graph.set_frame(24.0);
        let before = graph.evaluate().expect("box geometry").positions[0].x;
        let context = graph.hom_context();
        let script = "import hou\n\
node = hou.node('/obj/Transform')\n\
assert node.nodeType().category() == 'Sop'\n\
assert hou.node('/obj').nodeType().category() == 'Object'\n\
node.parm('Translate').set((2.5, 1.0, 0.0))\n\
hou.setFrame(12.0)\n\
assert hou.playbar.playbackRange() == (1.0, 60.0)\n\
assert hou.frame() == 12.0\n";
        let run = crate::python::run_script(script, "<scene test>", &context, None);
        assert!(run.result.is_ok(), "script failed: {:?}", run.result);
        assert_eq!(graph.apply_python_changes(&run.changes), 1);
        let node = graph.node(tilt).expect("tilt node");
        assert_eq!(
            node.params.v(0),
            glam::Vec3::new(2.5, 1.0, 0.0),
            "parm set must write the Translate parameter"
        );
        let after = graph.evaluate().expect("moved geometry").positions[0].x;
        assert!(
            (after - before - 2.5).abs() < 1e-4,
            "the scene geometry must move with the parameter (before {before}, after {after})"
        );
        assert_eq!(
            graph.hom_context().frame,
            12.0,
            "setFrame must update the scene frame"
        );
    }

    #[test]
    fn startup_script_error_leaves_the_app_starting() {
        crate::python::init();
        let folder = std::env::temp_dir().join(format!(
            "stream-startup-error-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.subsec_nanos())
        ));
        std::fs::create_dir_all(&folder).expect("create startup folder");
        let script = folder.join("ready.py");
        std::fs::write(
            &script,
            "import hou\n\
hou.node('/obj/Transform').parm('Translate').set((1.5, 0.5, 0.0))\n\
raise RuntimeError('ready script boom')\n",
        )
        .expect("write ready.py");
        let _ = crate::python::take_startup_warnings();
        let mut app = App::headless();
        let block = app.graph.add_node(NodeKind::Box, [0.0, 0.0]);
        let tilt = app.graph.add_node(NodeKind::Transform, [240.0, 0.0]);
        app.graph.connect(block, tilt, 0);
        app.graph.set_display(Some(tilt));
        app.selected = Some(tilt);

        app.startup_ready_from(Some(script));

        assert!(
            app.startup_warnings
                .iter()
                .any(|warning| warning.summary.contains("ready.py")
                    && warning.summary.contains("ready script boom")),
            "app warnings were: {:?}",
            app.startup_warnings
        );
        assert!(
            app.startup_warnings.iter().any(|warning| warning
                .traceback
                .contains("Traceback (most recent call last)")),
            "the full traceback must be kept"
        );
        assert_eq!(
            app.graph.node(tilt).expect("tilt node").params.v(0),
            glam::Vec3::new(1.5, 0.5, 0.0),
            "changes made before the error must still reach the scene"
        );
        assert!(app.graph.evaluate().is_some(), "the app graph still cooks");
        assert_eq!(
            app.selected,
            Some(tilt),
            "the app is still usable after the warning"
        );
        let _ = crate::python::take_startup_warnings();
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn the_active_graph_walks_the_subnet_path() {
        let mut app = App::headless();
        let subnet = create_sop(
            &mut app.graph,
            &mut app.selected,
            NodeKind::Subnet,
            Some("Inner"),
        );
        app.subnet_path.push(subnet);
        app.subnet_labels.push("Inner".to_string());
        {
            let child = app.active_graph_mut();
            assert_eq!(child.nodes().len(), 1, "a new subnet holds just its input");
            assert_eq!(child.display, child.first_node());
        }
        let ball = create_sop(
            subnet_graph_mut(&mut app.graph, &app.subnet_path),
            &mut app.selected,
            NodeKind::Sphere,
            Some("Ball"),
        );
        {
            let child = app.active_graph_mut();
            assert_eq!(child.nodes().len(), 2);
            assert_eq!(child.display, Some(ball));
        }
        app.subnet_path.clear();
        assert_eq!(
            app.active_graph().nodes().len(),
            1,
            "the root stayed untouched"
        );
        let inner = app.graph.subnet(subnet).expect("child network");
        assert_eq!(inner.nodes().len(), 2);
        assert!(inner.node(inner.display.expect("display")).is_some());
    }

    #[test]
    fn the_texture_picker_lists_png_and_ppm_files_only() {
        let folder = std::env::temp_dir().join(format!(
            "stream-texture-picker-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.subsec_nanos())
        ));
        std::fs::create_dir_all(&folder).expect("create the picker folder");
        std::fs::write(folder.join("checker.png"), b"not a real image").expect("write png");
        std::fs::write(folder.join("noise.ppm"), b"P3").expect("write ppm");
        std::fs::write(folder.join("notes.txt"), b"ignore me").expect("write txt");
        let files = image_files(&folder);
        assert_eq!(files.len(), 2, "only image files are listed: {files:?}");
        assert!(files.iter().any(|file| file.ends_with("checker.png")));
        assert!(files.iter().any(|file| file.ends_with("noise.ppm")));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn point_runs_compress_into_a_group_spec() {
        assert_eq!(component_spec(&[5, 0, 1, 2, 9]), "0-2 5 9");
        assert_eq!(component_spec(&[7]), "7");
        assert_eq!(component_spec(&[]), "");
    }

    #[test]
    fn a_non_sop_context_shelf_click_notifies_and_creates_the_node() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut app = App::headless();
        // Context 4 is the Vellum tab; it opens the Deform shelf, which now
        // starts with the real Vellum cloth solver.
        app.context_tab = Some(4);
        let entries = shelf::tools(shelf::context_shelf(4));
        let tool = *entries.first().expect("context shelf must expose a tool");
        let row = context_shelf_row_frame(&ctx, entries, 4, 0.0, Vec::new());
        let center = cell_rect(&row, tool).center();

        assert!(
            app_click_cell(&ctx, &mut app, center, 0.0),
            "the real context shelf click must report a graph change"
        );

        assert_eq!(app.graph.nodes().len(), 1);
        let id = app.graph.nodes()[0];
        let node = app.graph.node(id).expect("created context-shelf node");
        let kind = tool.kind.expect("context shelf should expose a real tool");
        assert_eq!(node.kind, kind);
        assert_eq!(node.params, crate::nodes::defaults(kind));
        assert_eq!(app.selected, Some(id));
        assert_eq!(app.graph.display, Some(id));
        let (message, until) = app.snackbar.as_ref().expect("snackbar message");
        assert_eq!(
            message,
            &format!("Added {}", tool.title.unwrap_or(tool.label))
        );
        assert!(*until > 0.0, "snackbar should be scheduled");
    }

    #[test]
    fn a_reference_only_app_click_keeps_the_graph_empty_and_shows_the_reason() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut app = App::headless();
        let entries = shelf::tools(ShelfTab::Create);
        let tool = entries
            .iter()
            .copied()
            .find(|tool| tool.label == "Curve Bezier")
            .expect("Curve Bezier entry");
        let row = shelf_row_frame(&ctx, entries, 0.0, Vec::new());
        let center = cell_rect(&row, tool).center();

        assert!(
            !app_click_cell(&ctx, &mut app, center, 0.0),
            "a reference-only click must not report a graph change"
        );
        assert!(app.graph.nodes().is_empty());
        assert_eq!(app.selected, None);
        assert_eq!(app.graph.display, None);
        let (message, until) = app.snackbar.as_ref().expect("snackbar reason");
        assert_eq!(message, tool.unavailable.expect("concrete reason"));
        assert!(*until > 0.0, "snackbar reason should be scheduled");
    }

    #[test]
    fn shelf_activation_continues_the_selected_chain() {
        let mut graph = Graph::new();
        let mut selected = None;
        let box_id = create_sop(&mut graph, &mut selected, NodeKind::Box, None);
        let transform = shelf::tools(ShelfTab::Modify)
            .iter()
            .copied()
            .find(|tool| tool.kind == Some(NodeKind::Transform))
            .expect("Transform shelf entry");
        let id = activate_shelf_tool(&mut graph, &mut selected, transform)
            .expect("Transform is a supported entry");
        assert_eq!(graph.input(id, 0), Some(box_id));
        assert_eq!(selected, Some(id));
        assert_eq!(graph.display, Some(id));
    }

    #[test]
    fn every_supported_shelf_entry_creates_a_real_node_with_defaults() {
        let mut checked = 0;
        for (source, tool) in shelf::test_entries() {
            let Some(kind) = tool.kind else {
                continue;
            };
            checked += 1;
            let mut graph = Graph::new();
            let mut selected = None;
            let id = activate_shelf_tool(&mut graph, &mut selected, tool)
                .unwrap_or_else(|reason| panic!("{source}/{}: {reason}", tool.label));

            assert_eq!(selected, Some(id), "{source}/{}", tool.label);
            let node = graph.node(id).expect("the shelf entry must create a node");
            assert_eq!(node.kind, kind, "{source}/{}", tool.label);
            assert_eq!(
                node.title,
                tool.title.unwrap_or(kind.label()),
                "{source}/{} title",
                tool.label
            );

            let mut expected = nodes::defaults(kind);
            if kind == NodeKind::Light {
                let last = nodes::def(kind)
                    .params
                    .first()
                    .map_or(0, |param| param.options.len().saturating_sub(1));
                expected.0[0] = Value::Enum(tool.preset.min(last));
            }
            assert_eq!(
                node.params, expected,
                "{source}/{} must use the node defaults",
                tool.label
            );
            if !kind.is_scene_object() {
                assert_eq!(graph.display, Some(id), "{source}/{}", tool.label);
            }
        }
        assert!(
            checked >= NodeKind::all().len(),
            "every node kind must be reachable from a shelf entry"
        );
    }

    #[test]
    fn reference_only_shelf_entries_create_nothing_and_name_the_gap() {
        let mut checked = 0;
        for (source, tool) in shelf::test_entries() {
            if tool.kind.is_some() {
                continue;
            }
            checked += 1;
            let mut graph = Graph::new();
            let mut selected = None;
            let reason = activate_shelf_tool(&mut graph, &mut selected, tool)
                .expect_err("a reference-only entry must not create a node");
            assert!(
                graph.nodes().is_empty(),
                "{source}/{} created a node",
                tool.label
            );
            assert_eq!(selected, None, "{source}/{}", tool.label);
            assert!(
                reason.len() >= 30,
                "{source}/{} has a vague reason: {reason}",
                tool.label
            );
            assert!(
                reason.contains("needs") || reason.contains("not implemented"),
                "{source}/{} must name the missing capability: {reason}",
                tool.label
            );
            assert!(
                reason.starts_with(tool.label),
                "{source}/{} snackbar text must identify the entry: {reason}",
                tool.label
            );
            assert!(!reason.contains("is not available in Stream"));
        }
        assert!(checked > 0, "the suite must cover reference-only entries");
    }

    #[test]
    fn the_viewport_line_tool_creates_a_line_titled_line() {
        assert_eq!(ViewportTool::Line.label(), "Line");
        assert_eq!(ViewportTool::Line.node_kind(), Some(NodeKind::Line));
        let mut graph = Graph::new();
        let mut selected = None;
        let kind = ViewportTool::Line.node_kind().expect("Line tool kind");
        let id = create_sop(&mut graph, &mut selected, kind, None);
        let node = graph.node(id).expect("viewport Line tool node");
        assert_eq!(node.kind, NodeKind::Line);
        assert_eq!(node.title, "Line");
    }

    #[test]
    fn scene_shelf_entries_do_not_become_display_on_an_empty_graph() {
        let mut checked = 0;
        for tool in shelf::tools(ShelfTab::Create) {
            if !matches!(tool.kind, Some(NodeKind::Camera | NodeKind::Light)) {
                continue;
            }
            checked += 1;
            let mut graph = Graph::new();
            let mut selected = None;
            let id = activate_shelf_tool(&mut graph, &mut selected, *tool)
                .unwrap_or_else(|reason| panic!("{}: {reason}", tool.label));
            assert_eq!(graph.display, None, "{}", tool.label);
            assert_eq!(selected, Some(id), "{}", tool.label);
        }
        assert!(
            checked > 0,
            "the Create shelf should expose the camera and light entries"
        );
    }

    #[test]
    fn shelf_light_presets_are_real_and_scene_objects_keep_the_display() {
        let mut graph = Graph::new();
        let mut selected = None;
        let torus = create_sop(&mut graph, &mut selected, NodeKind::Torus, None);

        let mut lights = 0;
        let mut scene_objects = 0;
        for tool in shelf::tools(ShelfTab::Create) {
            if !matches!(tool.kind, Some(NodeKind::Camera | NodeKind::Light)) {
                continue;
            }
            scene_objects += 1;
            let id = activate_shelf_tool(&mut graph, &mut selected, *tool)
                .unwrap_or_else(|reason| panic!("{}: {reason}", tool.label));
            assert_eq!(graph.display, Some(torus), "{}", tool.label);
            if tool.kind == Some(NodeKind::Light) {
                lights += 1;
                assert_eq!(
                    graph.node(id).unwrap().params.0[0],
                    Value::Enum(tool.preset),
                    "{} preset",
                    tool.label
                );
            }
        }
        assert!(
            lights > 0,
            "the Create shelf should expose real light types"
        );
        assert!(
            scene_objects > lights,
            "the Create shelf should expose the camera alongside the lights"
        );
    }

    #[test]
    fn adding_scene_objects_never_steals_the_display_flag() {
        let mut graph = Graph::new();
        let mut selected = None;
        let torus = create_sop(&mut graph, &mut selected, NodeKind::Torus, None);
        assert_eq!(graph.display, Some(torus));

        let camera = create_sop(&mut graph, &mut selected, NodeKind::Camera, None);
        assert_eq!(graph.display, Some(torus));
        assert_eq!(selected, Some(camera));

        let light = create_sop(&mut graph, &mut selected, NodeKind::Light, None);
        assert_eq!(graph.display, Some(torus));
        assert_eq!(selected, Some(light));
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn undo_and_redo_restore_the_camera_and_timeline() {
        let mut graph = Graph::new();
        let camera = graph.add_node(NodeKind::Camera, [0.0, 0.0]);
        graph.active_camera = Some(camera);
        let mut selected = Some(camera);
        let mut timeline = Playback::default();
        let mut undo = vec![Snapshot {
            graph,
            selected,
            timeline,
        }];
        let mut redo = Vec::new();

        graph = Graph::new();
        graph.add_node(NodeKind::Torus, [0.0, 0.0]);
        selected = None;
        timeline.frame = 24.0;

        assert!(undo_step(
            &mut undo,
            &mut redo,
            &mut graph,
            &mut selected,
            &mut timeline,
        ));
        assert_eq!(selected, Some(camera));
        assert_eq!(graph.active_camera, Some(camera));
        assert_eq!(timeline.frame, 1.0);

        assert!(redo_step(
            &mut undo,
            &mut redo,
            &mut graph,
            &mut selected,
            &mut timeline,
        ));
        assert_eq!(selected, None);
        assert_eq!(graph.active_camera, None);
        assert_eq!(timeline.frame, 24.0);
    }
    #[test]
    fn python_panel_tab_survives_scene_save_and_reload() {
        let mut app = App::headless();
        app.dock
            .push_to_focused_leaf(Pane::PythonPanel("resolution".to_string()));
        let layout = app.layout_snapshot();
        let layout_json = serde_json::to_string(&layout).expect("layout json");
        assert!(
            layout_json.contains("python:resolution"),
            "the panel type name must be stored in the layout: {layout_json}"
        );
        let mut graph = Graph::new();
        graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        graph.set_layout(Some(layout.clone()));
        let scene = graph
            .to_scene_json(&Playback::default())
            .expect("scene json");
        assert!(scene.contains("\"layout\""), "{scene}");
        assert!(scene.contains("python:resolution"), "{scene}");
        let (restored, _) = Graph::from_scene_json(&scene).expect("scene loads");
        assert_eq!(restored.layout(), Some(&layout));
        let mut restored_app = App::headless();
        restored_app.apply_layout(restored.layout().expect("restored layout"));
        let pane = Pane::PythonPanel("resolution".to_string());
        assert!(
            restored_app
                .dock
                .iter_all_tabs()
                .any(|(_, tab)| tab == &pane),
            "the Python panel tab must reopen after loading the scene"
        );
    }

    #[test]
    fn failing_python_panel_draws_an_error_and_the_app_carries_on() {
        crate::python::init();
        assert!(
            crate::python::available(),
            "Python must be available: {}",
            crate::python::status_text()
        );
        let unique = format!(
            "{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.subsec_nanos())
        );
        let name = format!("app_fail_{unique}");
        let folder = std::env::temp_dir().join(format!("stream-app-panel-{unique}"));
        std::fs::create_dir_all(&folder).expect("temp panel folder");
        let path = folder.join("failing_panel.py");
        let source = format!(
            "from stream import panels as p\n\n\
             def build(ctx):\n    \
             raise RuntimeError('panel boom')\n\n\
             p.register({name:?}, 'App Fail', build)\n"
        );
        std::fs::write(&path, source).expect("write failing panel");
        let report = crate::panels::load_panel_file(&path).expect("load failing panel");
        assert!(report.error.is_none(), "load error: {:?}", report.error);

        let mut app = App::headless();
        let grid = app.graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        app.graph.set_display(Some(grid));
        app.selected = Some(grid);
        app.main_dock = build_docs_dock(Some(Pane::PythonPanel(name.clone())));
        app.workspace_tab = WorkspaceTab::Main;
        app.docs_shot = true;

        let ctx = egui::Context::default();
        theme::apply(&ctx);
        ctx.set_pixels_per_point(1.0);
        let mut shapes = 0;
        for pass in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                time: Some(pass as f64 * 0.25),
                focused: true,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.shot_ui("main", ui));
            output.textures_delta.clear();
            shapes += output.shapes.len();
        }
        assert!(shapes > 0, "the workspace with the error panel must draw");
        assert!(
            app.graph.node(grid).is_some(),
            "the rest of the app and its scene must keep working"
        );
        assert!(
            app.main_dock
                .iter_all_tabs()
                .any(|(_, tab)| tab == &Pane::PythonPanel(name.clone())),
            "the failing panel stays in its own tab"
        );
    }

    #[test]
    fn hscript_console_pane_takes_typed_input_from_pointer_and_keys() {
        let mut app = App::headless();
        app.workspace_tab = WorkspaceTab::Build;
        app.ensure_pane(Pane::Console);
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        ctx.set_pixels_per_point(1.0);
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1440.0, 900.0));
        let pos = egui::pos2(1250.0, 772.0);
        let mut time = 0.0;
        let mut run = |events: Vec<egui::Event>, app: &mut App| {
            time += 0.1;
            let input = egui::RawInput {
                screen_rect: Some(rect),
                time: Some(time),
                focused: true,
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| app.workspace(ui));
            output.textures_delta.clear();
        };
        run(Vec::new(), &mut app);
        run(vec![egui::Event::PointerMoved(pos)], &mut app);
        for pressed in [true, false] {
            run(
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
                &mut app,
            );
        }
        run(vec![egui::Event::Text("echo hi".to_string())], &mut app);
        assert_eq!(
            app.console.input, "echo hi",
            "typing must reach the focused console input"
        );
        run(
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            &mut app,
        );
        assert!(
            app.console
                .lines
                .iter()
                .any(|line| line.kind == crate::hscript::ConsoleLineKind::Output
                    && line.text == "hi"),
            "Enter runs the typed command"
        );
        assert!(
            app.console.focus_input,
            "the input asks for focus again after a command"
        );
    }

    #[test]
    fn hscript_console_pane_runs_commands_and_updates_the_app() {
        let mut app = App::headless();
        let grid = app.graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        if let Some(node) = app.graph.node_mut(grid) {
            node.title = "grid".to_string();
        }
        app.graph.set_display(Some(grid));
        app.selected = Some(grid);

        let report =
            app.console
                .submit(&mut app.graph, &mut app.timeline, "opset /obj/grid Rows 14");
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.mutations, 1);
        let rows = app
            .graph
            .hom_context()
            .nodes
            .into_iter()
            .find(|node| node.path == "/obj/grid")
            .and_then(|node| {
                node.params
                    .into_iter()
                    .find(|(label, _)| label == "Rows")
                    .map(|(_, value)| value)
            });
        assert!(matches!(rows, Some(crate::python::ParamValue::Int(14))));

        let report = app
            .console
            .submit(&mut app.graph, &mut app.timeline, "frame 36");
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(app.timeline.frame, 36.0);
        assert_eq!(app.graph.hom_context().frame, 36.0);

        let report = app
            .console
            .submit(&mut app.graph, &mut app.timeline, "nope");
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.errors[0].line, 1);
        assert!(
            app.console
                .lines
                .iter()
                .any(|line| line.text.contains("unknown command"))
        );

        assert_eq!(
            Pane::from_type_name(&Pane::Console.type_name()),
            Pane::Console
        );
        let docs = App::docs("hscript").expect("hscript docs shot");
        assert!(
            docs.main_dock
                .iter_all_tabs()
                .any(|(_, tab)| tab == &Pane::Console),
            "the docs shot opens the Console pane"
        );
    }

    fn workspace_frame(
        ctx: &egui::Context,
        app: &mut App,
        time: &mut f64,
        events: Vec<egui::Event>,
    ) {
        *time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            time: Some(*time),
            focused: true,
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| app.workspace(ui));
        output.textures_delta.clear();
    }

    fn primary_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn key_event(key: egui::Key, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }
    }

    fn transform_undo_app(tool: ViewportTool) -> (App, NodeId) {
        let mut app = App::headless();
        app.graph = Graph::new();
        let grid = app.graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        let transform = app.graph.add_node(NodeKind::Transform, [240.0, 0.0]);
        assert!(app.graph.connect(grid, transform, 0));
        app.graph.set_display(Some(transform));
        app.selected = Some(transform);
        app.active_tool = tool;
        (app, transform)
    }

    fn transform_state(app: &App, id: NodeId) -> (glam::Vec3, glam::Vec3, glam::Vec3, f32) {
        let node = app.graph.node(id).expect("transform node");
        match (
            &node.params.0[0],
            &node.params.0[1],
            &node.params.0[2],
            &node.params.0[3],
        ) {
            (Value::Vec3(t), Value::Vec3(r), Value::Vec3(s), Value::Float(u)) => (*t, *r, *s, *u),
            other => panic!("unexpected Transform parameters: {other:?}"),
        }
    }

    #[test]
    fn poly_plane_gizmo_drag_moves_the_cut_and_is_one_undo_step() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        ctx.set_pixels_per_point(1.0);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut time = 0.0;
        for kind in [NodeKind::PolyCut, NodeKind::PolySplit] {
            let mut app = App::headless();
            app.graph = Graph::new();
            let grid = app.graph.add_node(NodeKind::Grid, [0.0, 0.0]);
            let cut = app.graph.add_node(kind, [240.0, 0.0]);
            assert!(app.graph.connect(grid, cut, 0));
            if let Some(node) = app.graph.node_mut(cut) {
                // Cut through the grid at z = 0.35 along the Z axis.
                node.params.0[0] = Value::Float(0.35);
                node.params.0[1] = Value::Enum(2);
            }
            app.graph.set_display(Some(cut));
            app.selected = Some(cut);
            app.active_tool = ViewportTool::Select;
            workspace_frame(&ctx, &mut app, &mut time, Vec::new());
            let rect = app.viewport.last_rect.expect("viewport rectangle");
            let geometry = app.graph.evaluate().expect("grid through cut");
            let bounds = geometry.bounds();
            let mut center = bounds.center();
            center.z = 0.35;
            let from = app
                .viewport
                .screen_position(rect, center)
                .expect("plane centre on screen");
            let tip = app
                .viewport
                .screen_position(rect, center + glam::Vec3::Z)
                .expect("Z axis tip on screen");
            let direction = (tip - from).normalized();
            let points = [
                from,
                from + direction * 6.0,
                from + direction * 14.0,
                from + direction * 24.0,
            ];
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![egui::Event::PointerMoved(points[0])],
            );
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![primary_button(points[0], true)],
            );
            for point in &points[1..] {
                workspace_frame(
                    &ctx,
                    &mut app,
                    &mut time,
                    vec![egui::Event::PointerMoved(*point)],
                );
            }
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![primary_button(points[3], false)],
            );
            let after = match &app.graph.node(cut).unwrap().params.0[0] {
                Value::Float(value) => *value,
                other => panic!("unexpected position value: {other:?}"),
            };
            assert_ne!(
                after, 0.35,
                "{kind:?}: dragging the plane handle must move the cut position"
            );
            assert_eq!(
                app.undo.len(),
                1,
                "{kind:?}: one plane drag must record one undo snapshot"
            );
            assert!(!app.transform_drag_active, "the drag must end on release");
            let command = egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            };
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![
                    egui::Event::ModifiersChanged(command),
                    key_event(egui::Key::Z, true, command),
                ],
            );
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![
                    key_event(egui::Key::Z, false, command),
                    egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                ],
            );
            let restored = match &app.graph.node(cut).unwrap().params.0[0] {
                Value::Float(value) => *value,
                other => panic!("unexpected position value: {other:?}"),
            };
            assert!(
                (restored - 0.35).abs() < 1e-6,
                "{kind:?}: Ctrl+Z must restore the start position, got {restored}"
            );
        }
    }

    #[test]
    fn poly_draw_tool_clicks_out_polygon_points_on_the_construction_plane() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        ctx.set_pixels_per_point(1.0);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut time = 0.0;
        let mut app = App::headless();
        app.graph = Graph::new();
        app.active_tool = ViewportTool::PolyDraw;
        workspace_frame(&ctx, &mut app, &mut time, Vec::new());
        let rect = app.viewport.last_rect.expect("viewport rectangle");
        let worlds = [
            glam::Vec3::new(-0.35, 0.0, 0.2),
            glam::Vec3::new(0.4, 0.0, 0.55),
            glam::Vec3::new(0.0, 0.0, -0.6),
        ];
        for (index, world) in worlds.iter().enumerate() {
            let pos = app
                .viewport
                .screen_position(rect, *world)
                .expect("construction point on screen");
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![egui::Event::PointerMoved(pos)],
            );
            workspace_frame(&ctx, &mut app, &mut time, vec![primary_button(pos, true)]);
            workspace_frame(&ctx, &mut app, &mut time, vec![primary_button(pos, false)]);
            let id = app
                .selected
                .expect("the first click creates and selects a PolyDraw node");
            let node = app.graph.node(id).expect("PolyDraw node");
            assert_eq!(node.kind, NodeKind::PolyDraw);
            let text = match &node.params.0[2] {
                Value::Text(text) => text.clone(),
                other => panic!("unexpected Points value: {other:?}"),
            };
            let parsed: Vec<&str> = text
                .split(';')
                .filter(|part| !part.trim().is_empty())
                .collect();
            assert_eq!(
                parsed.len(),
                4 + index + 1,
                "the first click creates the default polygon and adds its point; every click adds one: {text}"
            );
            if index == 0 {
                let cooked = app
                    .graph
                    .evaluate_node(id)
                    .expect("new PolyDraw node cooks");
                assert_eq!(cooked.point_count(), 5);
            }
        }
        let id = app.selected.expect("PolyDraw node stays selected");
        let geometry = app.graph.evaluate_node(id).expect("PolyDraw cooks");
        assert!(geometry.point_count() >= 3);
        assert!(
            geometry.logical_prim_count() >= 1,
            "Fill closes the drawn polygon"
        );
    }

    #[test]
    fn one_viewport_transform_drag_is_one_undo_step() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        ctx.set_pixels_per_point(1.0);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let free_start = egui::pos2(500.0, 350.0);
        let free_points = [
            free_start,
            free_start + egui::vec2(14.0, 4.0),
            free_start + egui::vec2(34.0, 11.0),
            free_start + egui::vec2(52.0, 19.0),
            free_start + egui::vec2(71.0, 26.0),
        ];
        // `axis_key` holds X for a constrained drag; `gizmo` clicks the X axis
        // handle itself. Both use the same constraint path as the 3D gizmo.
        let cases = [
            (ViewportTool::Move, None, false, 0),
            (ViewportTool::Move, Some(egui::Key::X), false, 0),
            (ViewportTool::Move, None, true, 0),
            (ViewportTool::Rotate, None, false, 1),
            (ViewportTool::Rotate, Some(egui::Key::X), false, 1),
            (ViewportTool::Rotate, None, true, 1),
            (ViewportTool::Scale, None, false, 3),
            (ViewportTool::Scale, Some(egui::Key::X), false, 2),
            (ViewportTool::Scale, None, true, 2),
        ];
        let mut time = 0.0;
        for (tool, axis_key, gizmo, param) in cases {
            let (mut app, transform) = transform_undo_app(tool);
            let before = transform_state(&app, transform);
            workspace_frame(&ctx, &mut app, &mut time, Vec::new());
            let (start, points) = if gizmo {
                let rect = app.viewport.last_rect.expect("viewport rectangle");
                let geometry = app.graph.evaluate().expect("grid through Transform");
                let bounds = geometry.bounds();
                let pivot = bounds.center();
                let length = (bounds.max - bounds.min).max_element().clamp(0.4, 25.0) * 0.5;
                let from = app
                    .viewport
                    .screen_position(rect, pivot)
                    .expect("pivot on screen");
                let tip = app
                    .viewport
                    .screen_position(rect, pivot + glam::Vec3::X * length)
                    .expect("X handle on screen");
                let direction = (tip - from).normalized();
                let start = from + (tip - from) * 0.5;
                (
                    start,
                    vec![
                        start,
                        start + direction * 8.0,
                        start + direction * 22.0,
                        start + direction * 38.0,
                        start + direction * 55.0,
                    ],
                )
            } else {
                (free_start, free_points.to_vec())
            };
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![egui::Event::PointerMoved(start)],
            );
            workspace_frame(&ctx, &mut app, &mut time, vec![primary_button(start, true)]);
            if let Some(key) = axis_key {
                workspace_frame(
                    &ctx,
                    &mut app,
                    &mut time,
                    vec![key_event(key, true, egui::Modifiers::NONE)],
                );
            }
            for (index, &point) in points[1..].iter().enumerate() {
                workspace_frame(
                    &ctx,
                    &mut app,
                    &mut time,
                    vec![egui::Event::PointerMoved(point)],
                );
                if index == 0 && gizmo {
                    assert_eq!(
                        app.handle_axis,
                        Some(0),
                        "{tool:?} drag must grab the X gizmo handle"
                    );
                }
            }
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![primary_button(*points.last().unwrap(), false)],
            );
            if let Some(key) = axis_key {
                workspace_frame(
                    &ctx,
                    &mut app,
                    &mut time,
                    vec![key_event(key, false, egui::Modifiers::NONE)],
                );
            }
            let after = transform_state(&app, transform);
            assert_ne!(
                before, after,
                "{tool:?} drag (axis key {axis_key:?}, gizmo {gizmo}) must move the Transform"
            );
            let constrained = axis_key.is_some() || gizmo;
            match (tool, constrained, param) {
                (ViewportTool::Move, false, _) => {
                    assert_ne!(after.0.x, before.0.x);
                    assert_ne!(after.0.z, before.0.z);
                }
                (ViewportTool::Move, true, _) => {
                    assert_ne!(after.0.x, before.0.x);
                    assert_eq!((after.0.y, after.0.z), (before.0.y, before.0.z));
                }
                (ViewportTool::Rotate, false, _) => {
                    assert_ne!(after.1.y, before.1.y);
                }
                (ViewportTool::Rotate, true, _) => {
                    assert_ne!(after.1.x, before.1.x);
                    assert_eq!((after.1.y, after.1.z), (before.1.y, before.1.z));
                }
                (ViewportTool::Scale, false, _) => {
                    assert_ne!(after.3, before.3);
                }
                (ViewportTool::Scale, true, _) => {
                    assert_ne!(after.2.x, before.2.x);
                    assert_eq!((after.2.y, after.2.z), (before.2.y, before.2.z));
                }
                _ => unreachable!(),
            }
            assert_eq!(
                app.undo.len(),
                1,
                "{tool:?} drag (axis key {axis_key:?}, gizmo {gizmo}) must record one undo snapshot, not one per mouse move"
            );
            assert!(!app.transform_drag_active, "the drag must end on release");

            let command = egui::Modifiers {
                ctrl: true,
                command: true,
                ..Default::default()
            };
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![
                    egui::Event::ModifiersChanged(command),
                    key_event(egui::Key::Z, true, command),
                ],
            );
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![
                    key_event(egui::Key::Z, false, command),
                    egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                ],
            );
            assert_eq!(
                transform_state(&app, transform),
                before,
                "Ctrl+Z after a {tool:?} drag must restore the starting transform"
            );
            assert!(app.undo.is_empty());
            assert_eq!(app.redo.len(), 1);

            let redo = egui::Modifiers {
                ctrl: true,
                command: true,
                shift: true,
                ..Default::default()
            };
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![
                    egui::Event::ModifiersChanged(redo),
                    key_event(egui::Key::Z, true, redo),
                ],
            );
            workspace_frame(
                &ctx,
                &mut app,
                &mut time,
                vec![
                    key_event(egui::Key::Z, false, redo),
                    egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                ],
            );
            assert_eq!(
                transform_state(&app, transform),
                after,
                "Ctrl+Shift+Z after undo must put the {tool:?} drag back"
            );
            assert_eq!(app.undo.len(), 1);
            assert!(app.redo.is_empty());
        }
    }
    #[test]
    fn heightfield_sculpt_docs_scene_paints_layers_into_erosion_and_remap() {
        let mut app = App::docs("heightfield-sculpt").expect("heightfield-sculpt docs scene");
        let geometry = app.graph.evaluate().expect("heightfield scene evaluates");
        assert!(
            geometry.heightfield.is_some(),
            "the display is a real heightfield grid"
        );
        let height = &geometry.attributes.floats["height"];
        assert_eq!(height.len(), geometry.point_count());
        assert!(geometry.point_count() >= 45 * 44);
        let remap = app.graph.display.expect("remap display");
        assert_eq!(
            app.graph.node(remap).expect("remap node").kind,
            NodeKind::AttributeRemap
        );
        // Erosion thins the sculpted relief and the Attribute Remap normalises
        // the height attribute into 0..1.
        let low = height.iter().cloned().fold(f32::INFINITY, f32::min);
        let high = height.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            low >= -0.001 && high <= 1.001,
            "the remapped height stays in 0..1: {low}..{high}"
        );
        assert!(
            high - low > 0.5,
            "the sculpted terrain has relief: {low}..{high}"
        );
        // The selected Heightfield node carries the sculpted layer stack.
        let field = app.selected.expect("Heightfield selected");
        let node = app.graph.node(field).expect("terrain node");
        assert_eq!(node.kind, NodeKind::Heightfield);
        let doc = SculptDoc::decode(node.params.string(crate::sculpt::P_SCULPT))
            .expect("layer blob decodes");
        let names: Vec<&str> = doc.layers.iter().map(|layer| layer.name.as_str()).collect();
        assert_eq!(names, vec!["Base", "Ridge", "Terraces", "Mask"]);
        assert_eq!(doc.layers[1].blend, BlendMode::Add);
        assert_eq!(doc.layers[2].blend, BlendMode::Max);
        assert!(doc.layers[3].mask);
        let peak = |layer: &crate::sculpt::Layer| {
            layer
                .heights
                .iter()
                .cloned()
                .fold(f32::NEG_INFINITY, f32::max)
        };
        assert!(peak(&doc.layers[1]) > 0.05, "the ridge layer holds paint");
        assert!(peak(&doc.layers[2]) > 0.02, "the terrace layer holds paint");
        assert!(peak(&doc.layers[3]) > 0.1, "the mask layer holds paint");
        // The Sculpt tool is active on the Heightfield node with the cursor parked.
        assert_eq!(app.active_tool, ViewportTool::Sculpt);
        let session = app.sculpt_session.as_ref().expect("sculpt session");
        assert_eq!(session.node, field);
        assert!(session.cursor.is_some(), "the brush cursor has a position");
    }

    #[test]
    fn sculpt_tool_paints_in_the_scene_view_with_one_undo_step_per_stroke() {
        use egui_kittest::Harness;

        let app = App::docs("heightfield-sculpt").expect("heightfield-sculpt docs scene");
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(1440.0, 900.0))
            .with_accessibility_check(false)
            .build_ui_state(
                move |ui, app: &mut App| {
                    if ui.ctx().cumulative_pass_nr() == 0 {
                        crate::theme::apply(ui.ctx());
                        return;
                    }
                    app.shot_ui("heightfield-sculpt", ui);
                },
                app,
            );
        harness.run();
        let field = harness.state().selected.expect("Heightfield selected");
        assert_eq!(
            harness.state().graph.node(field).expect("terrain").kind,
            NodeKind::Heightfield
        );
        let blob_of = |harness: &Harness<'_, App>| {
            harness
                .state()
                .graph
                .node(field)
                .expect("terrain")
                .params
                .string(crate::sculpt::P_SCULPT)
                .to_string()
        };
        let blob_before = blob_of(&harness);
        let before = SculptDoc::decode(&blob_before).expect("blob decodes");
        let undo_before = harness.state().undo.len();

        // First stroke: press on the terrain and drag across it.
        let start = egui::pos2(560.0, 330.0);
        let middle = egui::pos2(600.0, 340.0);
        let finish = egui::pos2(650.0, 352.0);
        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.step();
        harness.hover_at(middle);
        harness.run();
        harness.hover_at(finish);
        harness.run();
        harness.drop_at(finish);
        harness.run();
        let blob_one = blob_of(&harness);
        assert_ne!(
            blob_one, blob_before,
            "the stroke writes the layer blob into the Heightfield node"
        );
        let after_one = SculptDoc::decode(&blob_one).expect("blob decodes");
        let active = after_one.active;
        let painted: f32 = after_one.layers[active]
            .heights
            .iter()
            .zip(before.layers[active].heights.iter())
            .map(|(now, then)| (now - then).abs())
            .sum();
        assert!(
            painted > 0.05,
            "the brush changed the active layer inside the stroke: {painted}"
        );
        assert_eq!(
            harness
                .state()
                .sculpt_session
                .as_ref()
                .expect("sculpt session")
                .doc
                .undo_depth(),
            1,
            "the stroke is one doc undo step"
        );
        assert_eq!(
            harness.state().undo.len(),
            undo_before + 1,
            "the drag is one app undo step"
        );
        assert_eq!(
            harness.state().graph.display,
            Some(
                harness
                    .state()
                    .graph
                    .nodes()
                    .into_iter()
                    .find(|id| {
                        harness
                            .state()
                            .graph
                            .node(*id)
                            .is_some_and(|node| node.kind == NodeKind::AttributeRemap)
                    })
                    .expect("remap node")
            ),
            "the display chain is unchanged"
        );

        // Second stroke elsewhere on the terrain.
        let start = egui::pos2(480.0, 310.0);
        let finish = egui::pos2(520.0, 290.0);
        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.step();
        harness.hover_at(finish);
        harness.run();
        harness.drop_at(finish);
        harness.run();
        let blob_two = blob_of(&harness);
        assert_ne!(blob_two, blob_one, "the second stroke paints again");
        assert_eq!(
            harness.state().undo.len(),
            undo_before + 2,
            "the second stroke is a second undo step"
        );

        // One undo restores the state after the first stroke in a single step.
        harness.hover_at(egui::pos2(20.0, 20.0));
        harness.run();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        harness.run();
        assert_eq!(
            blob_of(&harness),
            blob_one,
            "one undo removes only the second stroke"
        );
        let reloaded = harness
            .state()
            .sculpt_session
            .as_ref()
            .expect("the session reloads from the restored node");
        assert_eq!(reloaded.last_blob, blob_one);
        assert_eq!(reloaded.doc.undo_depth(), 0);
        // A second undo restores the original sculpted terrain.
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
        harness.run();
        assert_eq!(
            blob_of(&harness),
            blob_before,
            "the second undo removes the first stroke"
        );
    }

    #[test]
    fn rigging_docs_scenes_pose_a_captured_mesh_and_run_an_apex_graph() {
        // rigging-pose: Skeleton -> Capture -> Rig Pose -> Point Deform with a
        // stored clip, FK and IK, and handles.
        let mut app = App::docs("rigging-pose").expect("rigging-pose docs scene");
        let geometry = app.graph.evaluate().expect("rigging-pose evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::Merge);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::RigPose);
        let pose_id = app
            .graph
            .nodes()
            .into_iter()
            .find(|id| {
                app.graph
                    .node(*id)
                    .is_some_and(|node| node.title == "rig_pose")
            })
            .expect("pose node");
        let pose_geo = app.graph.evaluate_node(pose_id).expect("pose evaluates");
        assert_eq!(
            pose_geo.detail_attributes.strings["rig_clip"],
            vec!["sway".to_string()]
        );
        assert_eq!(
            pose_geo.detail_attributes.floats["rig_ik_reached"],
            vec![1.0]
        );
        assert!(pose_geo.detail_attributes.floats["rig_ik_error"][0] < 0.01);
        assert_eq!(pose_geo.detail_attributes.floats["rig_joints"], vec![5.0]);
        let deform_id = app
            .graph
            .nodes()
            .into_iter()
            .find(|id| {
                app.graph
                    .node(*id)
                    .is_some_and(|node| node.title == "point_deform")
            })
            .expect("deform node");
        let deform_geo = app
            .graph
            .evaluate_node(deform_id)
            .expect("deform evaluates");
        assert!(
            deform_geo.detail_attributes.floats["deform_max_move"][0] > 0.1,
            "the captured box follows the posed skeleton"
        );
        assert!(deform_geo.detail_attributes.floats["deform_moved"][0] > 20.0);
        assert!(deform_geo.attributes.arrays.contains_key("capture_joints"));
        assert_eq!(app.graph.apex.clips.len(), 1);
        assert_eq!(app.graph.apex.clips[0].name, "sway");
        // The clip plays frame by frame: the root joint moves between frames.
        let mut samples = Vec::new();
        for frame in [1.0f32, 13.0, 24.0] {
            app.graph.set_frame(frame);
            let pose = app.graph.evaluate_node(pose_id).expect("pose at frame");
            let parsed = crate::rigging::pose_from_geometry(&pose, 5);
            samples.push(parsed.rotations[0].z);
        }
        assert!(
            samples[0].abs() < 0.5,
            "frame 1 root rotation {}",
            samples[0]
        );
        assert!(
            (samples[1] - 4.0).abs() < 0.6,
            "frame 13 root rotation {}",
            samples[1]
        );
        assert!(samples[2] > 6.0, "frame 24 root rotation {}", samples[2]);

        // rigging-apex: the APEX graph drives the skeleton and the capture.
        let mut app = App::docs("rigging-apex").expect("rigging-apex docs scene");
        let geometry = app.graph.evaluate().expect("rigging-apex evaluates");
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::ApexRig);
        let apex_id = app.selected.unwrap();
        let apex_geo = app.graph.evaluate_node(apex_id).expect("apex evaluates");
        assert_eq!(apex_geo.detail_attributes.floats["apex_nodes"], vec![9.0]);
        assert_eq!(apex_geo.detail_attributes.floats["apex_outputs"], vec![3.0]);
        let pose = crate::rigging::pose_from_geometry(&apex_geo, 5);
        assert!(pose.rotations[0].length() > 5.0);
        assert!(pose.rotations[1].length() > 5.0);
        assert!(pose.rotations[2].length() > 5.0);
        let deform_id = app
            .graph
            .nodes()
            .into_iter()
            .find(|id| {
                app.graph
                    .node(*id)
                    .is_some_and(|node| node.title == "point_deform")
            })
            .expect("apex deform node");
        let deform_geo = app
            .graph
            .evaluate_node(deform_id)
            .expect("apex deform evaluates");
        assert!(deform_geo.detail_attributes.floats["deform_max_move"][0] > 0.1);
        assert_eq!(app.graph.apex.clips[0].name, "walk");
        // The pane opened by this scene is the APEX canvas.
        assert_eq!(App::shot_name(Pane::ApexRig), "apex");
        assert!(matches!(
            crate::app::App::pane_from_shot("apex"),
            Some(Pane::ApexRig)
        ));
    }

    #[test]
    fn rigging_docs_scene_renders_in_the_headless_renderer() {
        // The posed, skinned rig is ordinary geometry, so the CPU renderer
        // that backs the Scene View and the headless still draws it: the blue
        // skinned body beside the bones and handles, not a flat background.
        let mut app = App::docs("rigging-pose").expect("rigging-pose docs scene");
        app.timeline.frame = 24.0;
        let pixels = app.shot_scene(480, 270).expect("headless render");
        assert_eq!(pixels.len(), 480 * 270 * 4);
        let _ = crate::png::write(
            &std::env::temp_dir().join("stream-rig-headless-test.png"),
            480,
            270,
            &pixels,
        );
        let background = [pixels[0], pixels[1], pixels[2], pixels[3]];
        let mut differing = 0usize;
        let mut blue = 0usize;
        for pixel in pixels.chunks_exact(4) {
            if pixel != background {
                differing += 1;
            }
            let (red, green, blue_channel) = (pixel[0] as i32, pixel[1] as i32, pixel[2] as i32);
            if blue_channel > red + 20 && blue_channel > 90 && green > 60 {
                blue += 1;
            }
        }
        assert!(
            differing > 200,
            "the rig is visible in the render: {differing} pixels differ from the background"
        );
        assert!(
            blue > 60,
            "the blue skinned body is visible: {blue} blue pixels"
        );
    }

    #[test]
    fn hair_groom_docs_scene_grooms_interpolates_and_renders_shaded_strands() {
        // Guides are grown, combed, clumped, frizzed, tapered and expanded to
        // 4,200 strands from the root UV, then coloured by a Fur CVEX shader.
        let mut app = App::docs("hair-groom").expect("hair-groom docs scene");
        app.timeline.frame = 24.0;
        let geometry = app.graph.evaluate().expect("hair-groom evaluates");
        assert!(
            geometry.indices.is_empty(),
            "hair stays curves, no polygons"
        );
        let curves = crate::groom::read_guides(&geometry).expect("hair attributes");
        let strands = geometry.detail_attributes.floats["hair_strands"][0] as usize;
        let guides = geometry.detail_attributes.floats["hair_guides"][0] as usize;
        let interpolated = geometry.detail_attributes.floats["hair_interpolated"][0] as usize;
        assert!(guides > 900, "the sphere is covered with guides: {guides}");
        assert!(
            interpolated > 3000,
            "interpolation adds strands: {interpolated}"
        );
        assert_eq!(strands, guides + interpolated);
        assert_eq!(curves.len(), strands, "every strand is a curve");
        let flags = geometry.attributes.floats.get("guide").expect("guide flag");
        assert_eq!(
            flags.iter().filter(|value| **value > 0.5).count(),
            guides * 11
        );
        let widths = geometry.attributes.floats.get("width").expect("width");
        let rootuv = geometry.attributes.vectors.get("rootuv").expect("rootuv");
        let root_width = widths[curves[0][0]];
        let tip_width = widths[*curves[0].last().unwrap()];
        assert!(
            root_width > tip_width && tip_width > 0.0,
            "tapered width {root_width} -> {tip_width}"
        );
        for curve in &curves {
            let uv = rootuv[curve[0]];
            assert!(
                (0.0..=1.0).contains(&uv.x) && (0.0..=1.0).contains(&uv.y),
                "root uv {uv}"
            );
            assert!(curve.len() == 11, "10 segments");
        }
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        // Deterministic: the browser and desktop get the same groom.
        let again = App::docs("hair-groom").unwrap().graph.evaluate().unwrap();
        assert_eq!(geometry.positions, again.positions);
        // The display proxy has thin ribbons and the fur shader's warm gradient.
        let ribbons = crate::groom::ribbon_geometry(&geometry).expect("ribbons");
        let expected_triangles: usize = curves.iter().map(|curve| (curve.len() - 1) * 2).sum();
        assert_eq!(ribbons.indices.len(), expected_triangles * 3);
        let warm = ribbons
            .colors
            .iter()
            .filter(|color| color.x > color.z + 0.2)
            .count();
        assert!(
            warm > ribbons.colors.len() / 2,
            "fur shader colours on the ribbons: {warm}"
        );
        let white = ribbons
            .colors
            .iter()
            .filter(|color| color.x > 0.99 && color.y > 0.99 && color.z > 0.99)
            .count();
        assert_eq!(white, 0, "every ribbon vertex is shaded by the fur shader");
        // The headless renderer draws shaded strands, not a flat background.
        let pixels = app.shot_scene(480, 270).expect("headless render");
        assert_eq!(pixels.len(), 480 * 270 * 4);
        let background = [pixels[0], pixels[1], pixels[2], pixels[3]];
        let mut differing = 0usize;
        let mut warm_pixels = 0usize;
        for pixel in pixels.chunks_exact(4) {
            if pixel != background {
                differing += 1;
            }
            if pixel[0] as i32 > pixel[2] as i32 + 24 && pixel[0] > 70 {
                warm_pixels += 1;
            }
        }
        assert!(
            differing > 1500,
            "the hair is visible in the render: {differing}"
        );
        assert!(warm_pixels > 400, "the fur colour shows: {warm_pixels}");
        // The scene keeps the groom and reopens to the same strands.
        let text = app.graph.to_scene_json(&app.timeline).unwrap();
        let (mut reopened, _) = Graph::from_scene_json(&text).unwrap();
        reopened.set_frame(24.0);
        let back = reopened.evaluate().expect("reopened groom evaluates");
        assert_eq!(back.positions, geometry.positions);
        assert_eq!(back.attributes.floats, geometry.attributes.floats);
    }

    #[test]
    fn fur_groom_docs_scene_shows_clumps_brush_changes_and_skinned_fur() {
        use glam::Vec3;
        let mut app = App::docs("fur-groom").expect("fur-groom docs scene");
        app.timeline.frame = 24.0;
        let grow_one = |app: &mut App, title: &str| -> Geometry {
            let id = app
                .graph
                .nodes()
                .into_iter()
                .find(|&id| app.graph.node(id).is_some_and(|node| node.title == title))
                .unwrap_or_else(|| panic!("{title} node"));
            (*app.graph.evaluate_node(id).expect("growth evaluates")).clone()
        };
        let base_geo = grow_one(&mut app, "grow_base");
        let guides = crate::groom::read_guides(&base_geo).unwrap().len();
        assert!(guides > 300, "the ball carries guides: {guides}");
        let geometry = (*app.graph.evaluate().expect("fur-groom evaluates")).clone();
        assert!(geometry.positions.iter().all(|point| point.is_finite()));
        assert_eq!(
            geometry.indices.len(),
            0,
            "hair stays curves before display"
        );
        let curves = crate::groom::read_guides(&geometry).expect("merged hair curves");
        let stations = 11usize;
        let panel = guides * stations;
        let final_strands = 2800usize;
        assert_eq!(
            curves.len(),
            3 * guides + final_strands,
            "base, comb, brush and final panels keep separate curves"
        );
        assert_eq!(
            geometry.positions.len(),
            3 * panel + final_strands * stations,
            "four panels of curves"
        );
        // Roots sit around the four panel centres.
        let root_x = |curve: &[usize]| geometry.positions[curve[0]].x;
        let close = |x: f32, centre: f32| (x - centre).abs() < 0.75;
        for (index, centre) in [(0usize, -3.3f32), (guides, -1.1), (2 * guides, 1.1)]
            .into_iter()
            .chain((0..final_strands).map(|_| (3 * guides, 3.3)))
        {
            assert!(
                close(root_x(&curves[index]), centre),
                "curve {index} root at {centre}: {}",
                root_x(&curves[index])
            );
        }
        // Hair Comb bends the comb panel's tips away from the base panel.
        let mut comb_moved = 0;
        let mut comb_max = 0.0f32;
        for index in 0..guides {
            let base_tip = geometry.positions[*curves[index].last().unwrap()];
            let comb_tip = geometry.positions[*curves[guides + index].last().unwrap()];
            let shift = (comb_tip - base_tip - Vec3::new(2.2, 0.0, 0.0)).length();
            comb_max = comb_max.max(shift);
            if shift > 0.05 {
                comb_moved += 1;
            }
        }
        assert!(
            comb_moved > guides / 2 && comb_max > 0.15,
            "comb bends most tips: {comb_moved}/{guides}, max {comb_max}"
        );
        // Hair Brush pushes the brush panel's guides inside its ball.
        let mut brush_moved = 0;
        let mut brush_max = 0.0f32;
        for index in 0..guides {
            let base_tip = geometry.positions[*curves[index].last().unwrap()];
            let brush_tip = geometry.positions[*curves[2 * guides + index].last().unwrap()];
            let shift = (brush_tip - base_tip - Vec3::new(4.4, 0.0, 0.0)).length();
            brush_max = brush_max.max(shift);
            if shift > 0.02 {
                brush_moved += 1;
            }
        }
        assert!(
            brush_moved > 20 && brush_max > 0.1,
            "brush moves its panel: {brush_moved}/{guides}, max {brush_max}"
        );
        // Hair Clump gathers the final panel's guide tips into clumps: the
        // mean nearest-tip distance drops against the untouched base panel.
        let spread = |tips: &[Vec3]| -> f32 {
            let mut total = 0.0;
            for (index, tip) in tips.iter().enumerate() {
                let nearest = tips
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, other)| tip.distance(*other))
                    .fold(f32::INFINITY, f32::min);
                total += nearest;
            }
            total / tips.len() as f32
        };
        let base_tips: Vec<Vec3> = (0..guides)
            .map(|index| geometry.positions[*curves[index].last().unwrap()])
            .collect();
        let final_tips: Vec<Vec3> = (0..guides)
            .map(|index| geometry.positions[*curves[3 * guides + index].last().unwrap()])
            .collect();
        let before = spread(&base_tips);
        let after = spread(&final_tips);
        assert!(
            after < before * 0.85,
            "clumps gather the final tips: {before} -> {after}"
        );
        // Hair Skin posed the final panel: roots moved off the rest sphere
        // around the root joint, keeping their distance to the joint pivot.
        let pivot = Vec3::new(0.0, -0.45, 0.0);
        let final_offset = Vec3::new(3.3, 0.0, 0.0);
        let rotation = glam::Quat::from_rotation_z(20.0_f32.to_radians());
        let base_offset = Vec3::new(-3.3, 0.0, 0.0);
        let mut skinned_roots = 0;
        let mut follows_pose = 0;
        for index in 0..guides {
            let base_root = geometry.positions[curves[index][0]] - base_offset;
            let final_root = geometry.positions[curves[3 * guides + index][0]] - final_offset;
            if base_root.distance(final_root) > 0.02 {
                skinned_roots += 1;
            }
            let expected = pivot + rotation * (base_root - pivot);
            if final_root.distance(expected) < 0.02 {
                follows_pose += 1;
            }
        }
        assert!(
            skinned_roots > guides / 2,
            "posed fur follows the skin: {skinned_roots}/{guides} roots moved"
        );
        assert!(
            follows_pose > guides * 9 / 10,
            "skinned roots follow the posed skin: {follows_pose}/{guides}"
        );
        // The Fur CVEX shader colours the ribbons warm and the still renderer
        // draws the four groomed panels.
        let ribbons = crate::groom::ribbon_geometry(&geometry).expect("ribbons");
        let warm = ribbons
            .colors
            .iter()
            .filter(|color| color.x > color.z + 0.2)
            .count();
        assert!(
            warm > ribbons.colors.len() / 2,
            "fur shader colours on the ribbons: {warm}"
        );
        let white = ribbons
            .colors
            .iter()
            .filter(|color| color.x > 0.99 && color.y > 0.99 && color.z > 0.99)
            .count();
        assert_eq!(white, 0, "every ribbon vertex is shaded");
        let pixels = app.shot_scene(480, 270).expect("headless render");
        let background = [pixels[0], pixels[1], pixels[2], pixels[3]];
        let mut differing = 0usize;
        let mut warm_pixels = 0usize;
        for pixel in pixels.chunks_exact(4) {
            if pixel != background {
                differing += 1;
            }
            if pixel[0] as i32 > pixel[2] as i32 + 24 && pixel[0] > 70 {
                warm_pixels += 1;
            }
        }
        assert!(differing > 1500, "the four panels show: {differing}");
        assert!(warm_pixels > 400, "the fur colour shows: {warm_pixels}");
        // Selected node is Hair Brush so the shot shows the brush settings.
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::HairBrush);
        assert_eq!(selected.params.ev(0), 0);
        // Per-frame groom cache round trip on the evaluated groom: encode,
        // save one frame, load it back and compare strands and attributes.
        let bytes = crate::groom::encode_cache(&geometry);
        let dir =
            std::env::temp_dir().join(format!("stream-fur-scene-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = crate::groom::frame_cache_path(&dir.join("fur.groom").to_string_lossy(), 12);
        crate::groom::save_cache(&path, &bytes).expect("save groom cache");
        let loaded = crate::groom::load_cache(&path).expect("load groom cache");
        let restored = crate::groom::decode_cache(&loaded).expect("decode groom cache");
        assert_eq!(restored.positions, geometry.positions);
        assert_eq!(restored.attributes.floats, geometry.attributes.floats);
        assert_eq!(restored.attributes.vectors, geometry.attributes.vectors);
        let _ = std::fs::remove_dir_all(&dir);
        // Deterministic and reopens to the same groom.
        let again = App::docs("fur-groom").unwrap().graph.evaluate().unwrap();
        assert_eq!(geometry.positions, again.positions);
        let text = app.graph.to_scene_json(&app.timeline).unwrap();
        let (mut reopened, _) = Graph::from_scene_json(&text).unwrap();
        reopened.set_frame(24.0);
        let back = reopened.evaluate().expect("reopened fur scene evaluates");
        assert_eq!(back.positions, geometry.positions);
    }

    #[test]
    fn geometry_model_docs_scene_has_typed_attributes_groups_and_zero_rebuilds() {
        use crate::geodata::{AttrType, GroupClass};
        let mut app = App::docs("geometry-model").expect("geometry-model docs scene");
        let geometry = app.graph.evaluate().expect("geometry-model evaluates");
        assert!(
            geometry.shared_model().is_some(),
            "the display geometry keeps its model"
        );
        let model = geometry.to_model();
        model.validate().expect("model is valid");
        assert_eq!(model.point_attrs.ty("mass"), Some(AttrType::Float));
        assert_eq!(model.point_attrs.get_f32("mass", 0), Some(6.0));
        assert_eq!(model.point_attrs.get_f32("mass", 7), Some(2.5));
        assert_eq!(model.prim_attrs.ty("panel"), Some(AttrType::String));
        assert_eq!(
            model.prim_attrs.get_string("panel", 0).as_deref(),
            Some("metal")
        );
        assert_eq!(
            model.prim_attrs.get_string("panel", 18).as_deref(),
            Some("wood")
        );
        assert_eq!(model.vertex_attrs.ty("corner"), Some(AttrType::Int));
        assert_eq!(model.vertex_attrs.get_i32("corner", 0), Some(1));
        assert_eq!(model.vertex_attrs.get_i32("corner", 4), Some(0));
        assert_eq!(
            model.detail_attrs.get_string("source", 0).as_deref(),
            Some("procedural")
        );
        assert!(model.group_contains(GroupClass::Point, "pinned", 0));
        assert!(!model.group_contains(GroupClass::Point, "pinned", 7));
        assert!(model.group_contains(GroupClass::Prim, "pinned_faces", 0));
        assert!(model.group_contains(GroupClass::Vertex, "rim_corners", 0));
        assert!(
            geometry.detail_attributes.strings["model_info"][0].contains(" points"),
            "the Geometry Data SOP writes a model info detail attribute"
        );
        // Cooking the unchanged scene again rebuilds no operator; after a
        // touch the chain rebuilds once and then stays quiet.
        let _ = app.graph.evaluate().expect("unchanged cook");
        assert_eq!(app.graph.rebuilds_this_frame(), 0);
        let display = app.graph.display.expect("display node");
        app.graph.touch(display);
        let _ = app.graph.evaluate().expect("rebuilt cook");
        assert!(app.graph.rebuilds_this_frame() > 0);
        let again = app.graph.evaluate().expect("steady cook");
        assert_eq!(app.graph.rebuilds_this_frame(), 0);
        assert_eq!(again.point_count(), geometry.point_count());
    }

    #[test]
    fn curve_query_docs_scene_intersects_colours_curvature_and_evaluates_uv() {
        use crate::curve_query::{P_MODE, P_U, P_V};
        let mut app = App::docs("curve-query").expect("curve-query docs scene");
        let geometry = app.graph.evaluate().expect("curve-query scene evaluates");
        assert!(!geometry.is_empty());
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::Merge);
        assert_eq!(display.params.iv(0), 4);
        // The displayed merge carries the curvature visualiser legend name,
        // the heat-coloured sheet, both curves and the intersection beads.
        assert_eq!(
            geometry.detail_attributes.strings["visualise_name"][0],
            "curvature"
        );
        assert!(
            geometry
                .attributes
                .floats
                .get("curvature")
                .is_some_and(|column| column.iter().any(|value| *value > 0.05)),
            "curvature flows into the displayed merge"
        );
        assert!(
            geometry.curves.len() >= 2,
            "the loop and cross curves keep their curve payloads: {}",
            geometry.curves.len()
        );
        assert!(geometry.prim_count() > 20, "sheet and beads have faces");
        let by_title = |app: &App, title: &str| {
            app.graph
                .nodes()
                .into_iter()
                .find(|id| app.graph.node(*id).is_some_and(|node| node.title == title))
                .unwrap_or_else(|| panic!("{title} node"))
        };
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::CurveSurfaceQuery);
        assert_eq!(selected.title, "hit_surface");
        assert_eq!(selected.params.ev(P_MODE), 2);
        let hit_surface = app
            .graph
            .evaluate_node(by_title(&app, "hit_surface"))
            .expect("curve/surface query cooks");
        assert_eq!(
            hit_surface.detail_attributes.strings["kind"][0],
            "curve/surface"
        );
        assert!(
            hit_surface.detail_attributes.floats["hit_count"][0] >= 2.0,
            "the loop crosses the sheet: {:?}",
            hit_surface.detail_attributes
        );
        for name in ["u", "v", "curveu", "hit", "off"] {
            assert!(
                hit_surface.attributes.floats.contains_key(name),
                "hit_surface writes {name}"
            );
        }
        let hit_curves = app
            .graph
            .evaluate_node(by_title(&app, "hit_curves"))
            .expect("curve/curve query cooks");
        assert!(
            hit_curves.detail_attributes.floats["hit_count"][0] >= 2.0,
            "the Bezier cross cuts the loop: {:?}",
            hit_curves.detail_attributes
        );
        let evaluate = app
            .graph
            .evaluate_node(by_title(&app, "evaluate"))
            .expect("evaluate query cooks");
        assert_eq!(evaluate.point_count(), 1);
        assert_eq!(evaluate.attributes.floats["off"][0], 0.0);
        let curvature = app
            .graph
            .evaluate_node(by_title(&app, "curvature"))
            .expect("curvature query cooks");
        assert!(
            curvature.attributes.floats["curvature"]
                .iter()
                .any(|value| *value > 0.05),
            "the wavy sheet has curvature"
        );
        assert_eq!(
            curvature.detail_attributes.floats["curvature_points"][0] as usize,
            curvature.point_count()
        );
        let evaluate_node = app.graph.node(by_title(&app, "evaluate")).unwrap();
        assert!((evaluate_node.params.f(P_U) - 0.32).abs() < 1e-6);
        assert!((evaluate_node.params.f(P_V) - 0.7).abs() < 1e-6);
        let shot = app.shot_scene(320, 180).expect("headless shot");
        assert!(shot.len() > 1000);
    }

    #[test]
    fn attribute_tools_docs_scene_combines_fades_transfers_and_offsets_attributes() {
        let mut app = App::docs("attribute-tools").expect("attribute-tools docs scene");
        let geometry = app.graph.evaluate().expect("attribute-tools evaluates");
        assert_eq!(geometry.point_count(), 81);
        assert!(geometry.attributes.vectors.contains_key("uv"));
        for name in ["height", "height_b", "energy"] {
            assert!(
                geometry.attributes.floats.contains_key(name),
                "missing float attribute {name}"
            );
        }
        let display = app.graph.node(app.graph.display.unwrap()).unwrap();
        assert_eq!(display.kind, NodeKind::AttributeVisualise);
        let selected = app.graph.node(app.selected.unwrap()).unwrap();
        assert_eq!(selected.kind, NodeKind::AttributeFade);
        assert!(
            matches!(&selected.params.0[11], Value::Ramp(stops) if stops.len() == 3),
            "the selected Attribute Fade node shows its ramp"
        );
        // Transfer by UV interpolates height_b from the second grid; identical
        // planar UV layouts make every transferred point match its source.
        let noise = app.network_node(NodeKind::AttributeNoise).unwrap();
        let source = app.graph.evaluate_node(noise).expect("noise_b cooks");
        let transferred = &geometry.attributes.floats["height_b"];
        let expected = &source.attributes.floats["height_b"];
        for (index, (got, want)) in transferred.iter().zip(expected.iter()).enumerate() {
            assert!(
                (got - want).abs() < 2e-3,
                "transfer by UV row {index}: {got} != {want}"
            );
        }
        // Attribute Frame Offset read the upstream frame 6 back (24 - 6 = 18).
        assert_eq!(
            geometry.detail_attributes.floats["frame_offset_source"][0],
            18.0
        );
        assert_eq!(
            geometry.detail_attributes.floats["frame_offset_clamped"][0],
            0.0
        );
        let fade_id = app.network_node(NodeKind::AttributeFade).unwrap();
        let current = app.graph.evaluate_node(fade_id).expect("fade cooks");
        // Attribute Frame Offset read frame 18 (24 - 6); evaluate the fade and
        // its unfaded input at that same frame to compare like with like.
        app.graph.set_frame(18.0);
        let earlier = app
            .graph
            .evaluate_node(fade_id)
            .expect("fade cooks at frame 18");
        let composite_id = app.network_node(NodeKind::AttributeComposite).unwrap();
        let unfaded = app
            .graph
            .evaluate_node(composite_id)
            .expect("composite cooks at frame 18");
        app.graph.set_frame(24.0);
        let energy = &geometry.attributes.floats["energy"];
        let current_energy = &current.attributes.floats["energy"];
        let earlier_energy = &earlier.attributes.floats["energy"];
        let unfaded_energy = &unfaded.attributes.floats["energy"];
        let plus = geometry
            .positions
            .iter()
            .position(|p| p.x > 1.15)
            .expect("point at +X");
        let minus = geometry
            .positions
            .iter()
            .position(|p| p.x < -1.15)
            .expect("point at -X");
        assert!(
            energy[plus].abs() < 1e-3,
            "the +X edge is fully faded to the constant zero: {}",
            energy[plus]
        );
        assert!(
            energy
                .iter()
                .zip(earlier_energy.iter())
                .all(|(got, want)| (got - want).abs() < 1e-5),
            "the offset copies the frame 18 fade values"
        );
        assert!(
            (energy[minus] - unfaded_energy[minus]).abs() < 1e-3,
            "the unfaded -X edge keeps the frame 18 value"
        );
        assert!(
            geometry
                .positions
                .iter()
                .enumerate()
                .any(|(index, p)| p.x > 0.0
                    && p.x < 1.0
                    && (unfaded_energy[index] - energy[index]).abs() > 0.05),
            "the ramp fades the middle of the grid toward zero"
        );
        assert!(
            geometry
                .positions
                .iter()
                .enumerate()
                .any(|(index, p)| p.x > 0.0
                    && p.x < 1.0
                    && (energy[index] - current_energy[index]).abs() > 0.02),
            "the offset frame changes the faded middle of the grid"
        );
        // The scene is deterministic across cooks (same in desktop and browser).
        let again = App::docs("attribute-tools")
            .unwrap()
            .graph
            .evaluate()
            .unwrap();
        assert_eq!(
            geometry.attributes.floats["energy"],
            again.attributes.floats["energy"]
        );
    }

    #[test]
    fn nurbs_surfaces_docs_scene_builds_nurbs_and_bezier_surfaces() {
        let mut app = App::docs("nurbs-surfaces").expect("nurbs-surfaces docs scene");
        let geometry = app
            .graph
            .evaluate()
            .expect("nurbs-surfaces scene evaluates");
        assert!(geometry.point_count() > 200, "three surfaces tessellate");
        for (name, cols) in [
            ("vase", [0.78f32, 0.60, 0.38]),
            ("dome", [0.24, 0.55, 0.72]),
            ("patch", [0.82, 0.36, 0.24]),
        ] {
            let target = glam::Vec3::new(cols[0], cols[1], cols[2]);
            let idx: Vec<usize> = geometry
                .colors
                .iter()
                .enumerate()
                .filter(|(_, c)| c.distance(target) < 0.05)
                .map(|(i, _)| i)
                .collect();
            if idx.is_empty() {
                eprintln!("{name}: none");
                continue;
            }
            let mut min = glam::Vec3::splat(1e9);
            let mut max = glam::Vec3::splat(-1e9);
            let mut ny = 0;
            let mut ny_neg = 0;
            for &i in &idx {
                min = min.min(geometry.positions[i]);
                max = max.max(geometry.positions[i]);
                if geometry.normals[i].y > 0.0 {
                    ny += 1;
                } else {
                    ny_neg += 1;
                }
            }
            let tris = geometry
                .indices
                .chunks_exact(3)
                .filter(|t| idx.contains(&(t[0] as usize)))
                .count();
            eprintln!(
                "{name}: points {} tris {} min {:?} max {:?} ny+ {} ny- {}",
                idx.len(),
                tris,
                min,
                max,
                ny,
                ny_neg
            );
        }
        assert!(
            geometry
                .logical_polygons()
                .iter()
                .all(|polygon| polygon.len() == 4),
            "vase, NURBS dome and converted Bezier patch are all quads"
        );
        assert_eq!(
            geometry.surfaces.len(),
            2,
            "vase and NURBS dome keep payloads"
        );
        assert!(
            geometry
                .normals
                .iter()
                .all(|n| (n.length() - 1.0).abs() < 1e-2),
            "all display normals are unit length"
        );
        assert!(
            app.selected
                .and_then(|id| app.graph.node(id))
                .is_some_and(|node| {
                    node.kind == NodeKind::NurbsSurface
                        && node.params.iv(0) == 5
                        && node.params.iv(1) == 5
                }),
            "the NURBS Surface node is selected with its control net in view"
        );
        let kinds: Vec<NodeKind> = app
            .graph
            .nodes()
            .into_iter()
            .filter_map(|id| app.graph.node(id).map(|node| node.kind))
            .collect();
        for expected in [
            NodeKind::SurfaceRevolve,
            NodeKind::NurbsSurface,
            NodeKind::BezierPatch,
            NodeKind::ConvertSurface,
        ] {
            assert!(
                kinds.contains(&expected),
                "{expected:?} is in the docs graph"
            );
        }
        // Headless render draws the three shaded surfaces, not a blank frame.
        let pixels = app.shot_scene(480, 270).expect("headless render");
        assert_eq!(pixels.len(), 480 * 270 * 4);
        let background = [pixels[0], pixels[1], pixels[2], pixels[3]];
        let differing = pixels
            .chunks_exact(4)
            .filter(|pixel| **pixel != background)
            .count();
        assert!(differing > 1500, "the surfaces are visible: {differing}");

        // Scene file round trip: the graph re-evaluates to the same surface.
        let text = app.graph.to_scene_json(&app.timeline).unwrap();
        let (mut reopened, _) = Graph::from_scene_json(&text).unwrap();
        reopened.set_frame(24.0);
        let back = reopened.evaluate().expect("reopened scene evaluates");
        assert_eq!(back.surfaces.len(), geometry.surfaces.len());
        assert_eq!(back.surfaces, geometry.surfaces);
        assert_eq!(back.point_count(), geometry.point_count());
        assert_eq!(back.tri_count(), geometry.tri_count());
        for (a, b) in back.positions.iter().zip(geometry.positions.iter()) {
            assert!(a.distance(*b) < 1e-4);
        }
    }

    #[test]
    fn nurbs_sops_cook_real_geometry_and_report_bad_input() {
        use crate::graph::Graph;
        use crate::nodes::{NodeKind, Value};
        let mut graph = Graph::new();
        for kind in [
            NodeKind::NurbsCurve,
            NodeKind::NurbsSurface,
            NodeKind::BezierCurve,
            NodeKind::BezierPatch,
            NodeKind::ConvertSurface,
            NodeKind::SurfaceRevolve,
            NodeKind::SkinSurface,
        ] {
            let id = graph.add_node(kind, [0.0, 0.0]);
            let label = crate::nodes::def(kind).label;
            if kind == NodeKind::ConvertSurface {
                let geometry = graph.evaluate_node(id).expect("empty convert cooks");
                assert!(geometry.is_empty());
                let error = crate::cook::error_for(&graph.node(id).unwrap().title)
                    .expect("missing input error");
                assert!(error.contains("input is not connected"), "{label}: {error}");
                continue;
            }
            let geometry = graph
                .evaluate_node(id)
                .unwrap_or_else(|| panic!("{label} cooks"));
            assert!(!geometry.is_empty(), "{label} builds geometry");
            assert!(
                !geometry.surfaces.is_empty(),
                "{label} carries a surface payload"
            );
            assert!(
                geometry.normals.iter().all(|n| n.is_finite()),
                "{label} normals are finite"
            );
            if kind == NodeKind::NurbsSurface
                || kind == NodeKind::BezierPatch
                || kind == NodeKind::SurfaceRevolve
                || kind == NodeKind::SkinSurface
            {
                assert!(geometry.tri_count() > 0, "{label} tessellates");
                let polygons = geometry.logical_polygons();
                assert!(polygons.iter().all(|p| p.len() == 4), "{label} makes quads");
                let prim = &geometry.surfaces[0];
                assert!(
                    geometry
                        .detail_attributes
                        .floats
                        .contains_key("surface_degree_u"),
                    "{label} reports its degree"
                );
                let sample = prim.eval_surface(0.37, 0.42).expect("sample");
                assert!((sample.normal.length() - 1.0).abs() < 1e-3);
            } else {
                assert!(!geometry.curves.is_empty(), "{label} keeps its curve");
            }
        }
        let id = graph.add_node(NodeKind::NurbsCurve, [0.0, 0.0]);
        let title = graph.node(id).unwrap().title.clone();
        graph.node_mut(id).unwrap().params.0[3] = Value::Text("oops".to_string());
        graph.touch(id);
        let geometry = graph.evaluate_node(id).expect("error cook");
        assert!(geometry.is_empty());
        let error = crate::cook::error_for(&title).expect("weight error");
        assert!(error.contains("Weights"), "{error}");
        let id = graph.add_node(NodeKind::BezierCurve, [0.0, 0.0]);
        let title = graph.node(id).unwrap().title.clone();
        graph.node_mut(id).unwrap().params.0[0] =
            Value::Text("0,0,0; 1,0,0; 2,1,0; 3,0,0; 4,0,1".to_string());
        graph.node_mut(id).unwrap().params.0[1] = Value::Int(3);
        graph.touch(id);
        let geometry = graph.evaluate_node(id).expect("error cook");
        assert!(geometry.is_empty());
        let error = crate::cook::error_for(&title).expect("bezier count error");
        assert!(error.contains("control points"), "{error}");
    }

    #[test]
    fn obj_gltf_and_bgeo_exports_carry_surface_normals_and_quads() {
        let prim = {
            let profile = [
                glam::Vec3::new(0.6, -0.8, 0.0),
                glam::Vec3::new(0.6, -0.25, 0.0),
                glam::Vec3::new(0.6, 0.25, 0.0),
                glam::Vec3::new(0.6, 0.8, 0.0),
            ];
            crate::nurbs::revolve_surface(&profile, 1, 360.0, 0.02).expect("revolve")
        };
        let geo = crate::nurbs::surface_to_geometry(&prim);
        let obj = crate::nodes::to_obj(&geo, "surface");
        let vn: Vec<glam::Vec3> = obj
            .lines()
            .filter_map(|line| line.strip_prefix("vn "))
            .map(|line| {
                let values: Vec<f32> = line
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                glam::Vec3::new(values[0], values[1], values[2])
            })
            .collect();
        assert_eq!(vn.len(), geo.point_count());
        for (a, b) in vn.iter().zip(geo.normals.iter()) {
            assert!(a.distance(*b) < 1e-4);
        }
        assert!(obj.contains("//"));
        let glb = crate::geometry_types::gltf_glb_with(&geo, None).expect("glb");
        let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
        let document: serde_json::Value =
            serde_json::from_slice(&glb[20..20 + json_len]).expect("glb json");
        let primitive = &document["meshes"][0]["primitives"][0];
        let normal_accessor = primitive["attributes"]["NORMAL"].as_u64().expect("NORMAL") as usize;
        let accessor = &document["accessors"][normal_accessor];
        assert_eq!(accessor["type"], "VEC3");
        assert_eq!(
            accessor["count"].as_u64().unwrap() as usize,
            geo.point_count()
        );
        let view = accessor["bufferView"].as_u64().unwrap() as usize;
        let offset = document["bufferViews"][view]["byteOffset"]
            .as_u64()
            .unwrap() as usize;
        let bin_start = 20 + json_len + 8;
        let mut exported = Vec::new();
        for i in 0..geo.point_count() {
            let base = bin_start + offset + i * 12;
            let x = f32::from_le_bytes(glb[base..base + 4].try_into().unwrap());
            let y = f32::from_le_bytes(glb[base + 4..base + 8].try_into().unwrap());
            let z = f32::from_le_bytes(glb[base + 8..base + 12].try_into().unwrap());
            exported.push(glam::Vec3::new(x, y, z));
        }
        for (a, b) in exported.iter().zip(geo.normals.iter()) {
            assert!(a.distance(*b) < 1e-4, "{a} vs {b}");
        }
        let bytes = crate::bgeo::encode(&geo, false).expect("bgeo encode");
        let decoded = crate::bgeo::decode(&bytes, false).expect("bgeo decode");
        assert_eq!(decoded.point_count(), geo.point_count());
        assert_eq!(decoded.tri_count(), geo.tri_count());
        for (a, b) in decoded.normals.iter().zip(geo.normals.iter()) {
            assert!(a.distance(*b) < 1e-4);
        }
        assert!(
            decoded
                .logical_polygons()
                .iter()
                .all(|polygon| polygon.len() == 4),
            "bgeo keeps the tessellated quads"
        );
    }
}
