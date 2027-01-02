//! Hardware accelerated 3D viewport.
//!
//! The scene is rendered in `CallbackTrait::prepare` into an offscreen MSAA
//! colour + depth target, then blitted into egui's own render pass during
//! `paint`. That indirection is what gives the viewport a real depth buffer
//! while still living inside an egui widget.

use std::sync::Arc;

use eframe::egui_wgpu::{self, wgpu};
use egui::{Align2, Sense};
use glam::camera::rh::{proj, view};
use glam::{Mat4, Vec3};

use crate::geometry::Geometry;
use crate::nodes::{CameraPose, LightData};
use crate::theme;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The 3D scene always renders into a non-sRGB byte target: the shaders tone
/// map and gamma encode themselves (like the CPU still renderer), and
/// egui-wgpu expects user textures to hold display-encoded bytes. Using the
/// window surface format here made the browser (non-sRGB canvas) skip the
/// hardware sRGB encode that native sRGB surfaces apply, so the browser looked
/// much darker and flatter than desktop.
const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Studio lights used when a scene has no Light nodes: the same three lights
/// the still renderer uses for docs shots, so viewport and render agree.
pub(crate) fn studio_lights() -> Vec<LightData> {
    vec![
        LightData {
            kind: 2,
            direction: Vec3::new(0.45, -1.0, 0.55).normalize(),
            color: Vec3::new(1.0, 0.93, 0.82),
            intensity: 3.0,
            ..LightData::default()
        },
        LightData {
            kind: 0,
            position: Vec3::new(-4.0, 3.2, 2.5),
            color: Vec3::new(0.55, 0.72, 1.0),
            intensity: 14.0,
            ..LightData::default()
        },
        LightData {
            kind: 2,
            direction: Vec3::new(-0.35, -0.55, -1.0).normalize(),
            color: Vec3::new(0.72, 0.86, 1.0),
            intensity: 1.6,
            ..LightData::default()
        },
    ]
}
const VERTEX_STRIDE: u64 = 40;
/// Each slot owns a render target and camera uniform, so the four panes of
/// the quad view can share one paint callback type.
const VIEW_SLOTS: usize = 4;
const QUAD_GAP: f32 = 2.0;
const QUAD_VIEWS: [View; VIEW_SLOTS] = [View::Perspective, View::Top, View::Front, View::Right];

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct LightUniform {
    position: [f32; 4],
    direction: [f32; 4],
    color: [f32; 4],
    params: [f32; 4],
    extra: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    viewport: [f32; 4],
    lights: [LightUniform; 4],
    light_count: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MeshVertex {
    position: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    mask: f32,
}

/// The canonical viewport views, like Houdini's P/T/F/R shortcuts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Perspective,
    Top,
    Front,
    Right,
}

/// Multisample anti-aliasing for the viewport 3D pass. WebGL2 pays a high
/// price for 4x MSAA, so browsers start at 2x while desktop keeps 4x.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Msaa {
    Off,
    X2,
    X4,
}

impl Msaa {
    pub const fn samples(self) -> u32 {
        match self {
            Msaa::Off => 1,
            Msaa::X2 => 2,
            Msaa::X4 => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Msaa::Off => "Off (1x)",
            Msaa::X2 => "2x",
            Msaa::X4 => "4x",
        }
    }

    pub const fn default_for_platform() -> Self {
        if cfg!(target_arch = "wasm32") {
            Msaa::X2
        } else {
            Msaa::X4
        }
    }
}

impl Default for Msaa {
    fn default() -> Self {
        Self::default_for_platform()
    }
}

/// Orbit camera with an arcball feel: drag to tumble, shift-drag to pan, or
/// orthographic projection for an engineering view.
pub struct Camera {
    pub target: Vec3,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y: f32,
    pub ortho: bool,
    pub view: View,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 0.35, 0.0),
            distance: 11.0,
            yaw: 0.62,
            pitch: 0.34,
            fov_y: 45.0_f32.to_radians(),
            ortho: false,
            view: View::Perspective,
        }
    }
}

/// Right handed look-at matrix for a Y-up world.
fn view_matrix(eye: Vec3, target: Vec3) -> Mat4 {
    view::look_at_mat4(eye, target, Vec3::Y)
}

/// wgpu clip space is Y-up with depth in 0..1, i.e. glam's `directx`
/// convention. Orthographic views keep the same apparent size at the target.
fn projection_matrix(fov_y: f32, aspect: f32, ortho: bool, distance: f32) -> Mat4 {
    let (near, far) = (0.05, 400.0);
    if !ortho {
        return proj::directx::perspective(fov_y, aspect.max(0.01), near, far);
    }
    let half_height = (fov_y * 0.5).tan() * distance.max(0.01);
    let half_width = half_height * aspect.max(0.01);
    Mat4::from_cols(
        glam::Vec4::new(1.0 / half_width, 0.0, 0.0, 0.0),
        glam::Vec4::new(0.0, 1.0 / half_height, 0.0, 0.0),
        glam::Vec4::new(0.0, 0.0, -1.0 / (far - near), 0.0),
        glam::Vec4::new(0.0, 0.0, -near / (far - near), 1.0),
    )
}

impl View {
    pub fn label(self) -> &'static str {
        match self {
            View::Perspective => "persp",
            View::Top => "top",
            View::Front => "front",
            View::Right => "right",
        }
    }
}

impl Camera {
    /// A `Copy` sample for the paint callback.
    fn snapshot(&self) -> CameraSnapshot {
        CameraSnapshot {
            target: self.target,
            distance: self.distance,
            yaw: self.yaw,
            pitch: self.pitch,
            fov_y: self.fov_y,
            ortho: self.ortho,
        }
    }

    pub fn eye(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        self.target + Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw) * self.distance
    }

    pub fn orbit(&mut self, delta_x: f32, delta_y: f32) {
        self.yaw -= delta_x * 0.007;
        self.pitch = (self.pitch + delta_y * 0.007).clamp(-1.45, 1.45);
    }

    pub fn pan(&mut self, delta_x: f32, delta_y: f32) {
        let eye = self.eye();
        let forward = (self.target - eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Y);
        let scale = self.distance * 0.0016;
        self.target += (-right * delta_x + up * delta_y) * scale;
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.distance = (self.distance * (-scroll * 0.0015).exp()).clamp(0.35, 240.0);
    }

    /// Drag dolly in screen pixels. A 120px drag matches a 120-unit wheel
    /// scroll, so the same gesture feels the same in the viewport and on the
    /// Dolly tool.
    pub fn dolly(&mut self, delta_y: f32) {
        self.zoom(-delta_y);
    }

    pub fn frame(&mut self, geometry: &Geometry) {
        if geometry.is_empty() {
            return;
        }
        let bounds = geometry.bounds();
        if !bounds.is_valid() {
            return;
        }
        self.target = bounds.center();
        // Fit the bounding sphere vertically with a small margin. Using the
        // FOV avoids the cropped framing a fixed radius multiplier produced.
        let fit = (self.fov_y * 0.5).sin().max(0.15);
        self.distance = (bounds.radius() / fit * 1.1).clamp(0.8, 220.0);
    }

    /// Switch to a canonical view, setting the projection accordingly.
    pub fn set_view(&mut self, view: View) {
        self.view = view;
        match view {
            View::Perspective => {
                self.yaw = 0.62;
                self.pitch = 0.34;
                self.ortho = false;
            }
            View::Top => {
                self.yaw = 0.0;
                self.pitch = 1.45;
                self.ortho = true;
            }
            View::Front => {
                self.yaw = 0.0;
                self.pitch = 0.0;
                self.ortho = true;
            }
            View::Right => {
                self.yaw = std::f32::consts::FRAC_PI_2;
                self.pitch = 0.0;
                self.ortho = true;
            }
        }
    }

    /// Reset the camera like Houdini's Home key.
    pub fn home(&mut self, geometry: Option<&Geometry>) {
        let view = self.view;
        *self = Camera::default();
        if let Some(geometry) = geometry {
            self.frame(geometry);
        }
        self.set_view(view);
    }
}

/// Houdini's selection mode. F8 toggles between objects and the last
/// component mode, and 1-5 choose the kind directly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ComponentMode {
    #[default]
    Object,
    Points,
    Edges,
    Primitives,
    Vertices,
}

impl ComponentMode {
    pub fn noun(self) -> &'static str {
        match self {
            ComponentMode::Object => "object",
            ComponentMode::Points => "point",
            ComponentMode::Edges => "edge",
            ComponentMode::Primitives => "primitive",
            ComponentMode::Vertices => "vertex",
        }
    }

    pub fn is_component(self) -> bool {
        self != ComponentMode::Object
    }
}

/// One hit from a click or marquee, tagged with its selection mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentHit {
    Point(u32),
    Edge(u32, u32),
    Primitive(u32),
    Vertex(u32, u32),
}

/// Viewport widget state owned by the app.
/// Houdini's radial tool menu, held open on C over the scene view. The
/// wedge under the pointer wins on release.
#[derive(Clone, Debug, Default)]
pub struct RadialMenu {
    pub center: egui::Pos2,
    pub highlighted: Option<usize>,
}

pub struct Viewport {
    pub camera: Camera,
    /// Sample count for the 3D pass; editable in Display options.
    pub msaa: Msaa,
    pub wireframe: bool,
    pub grid: bool,
    /// Snap viewport transforms to coarse increments, like Houdini's magnet.
    pub snap: bool,
    /// Draw the displayed geometry's point, primitive, vertex and edge groups
    /// as coloured overlays with a legend, Houdini's group visualisation.
    pub show_groups: bool,
    /// A Camera node selected in the scene-view menu. It takes over the
    /// projection until the user chooses "No cam".
    pub camera_override: Option<CameraPose>,
    /// Lights collected from the graph; the shader receives the first four.
    pub lights: Vec<LightData>,
    /// The radial tool menu while C is held down.
    pub radial: Option<RadialMenu>,
    /// Selected point indices, Houdini's component selection.
    pub picked: Vec<u32>,
    /// Selected mesh edges, as sorted point pairs.
    pub picked_edges: Vec<(u32, u32)>,
    /// Selected triangle indices.
    pub picked_prims: Vec<u32>,
    /// Selected vertices, as `(triangle, corner)` pairs.
    pub picked_vertices: Vec<(u32, u32)>,
    /// Houdini's current selection mode.
    pub mode: ComponentMode,
    /// F8 returns to this component mode after objects.
    pub last_component_mode: ComponentMode,
    /// The geometry those components belong to; a new display clears them.
    pub picked_geometry: Option<Arc<Geometry>>,
    /// The marquee rectangle's origin while a box drag is in progress.
    pub marquee: Option<egui::Pos2>,
    /// Houdini's four-pane layout: persp, top, front and right.
    pub quad: bool,
    /// The viewport rectangle from the last drawn frame, for UI tests.
    #[cfg(test)]
    pub(crate) last_rect: Option<egui::Rect>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            msaa: Msaa::default(),
            wireframe: false,
            grid: true,
            snap: false,
            show_groups: false,
            camera_override: None,
            lights: Vec::new(),
            radial: None,
            picked: Vec::new(),
            picked_edges: Vec::new(),
            picked_prims: Vec::new(),
            picked_vertices: Vec::new(),
            mode: ComponentMode::Object,
            last_component_mode: ComponentMode::Points,
            picked_geometry: None,
            marquee: None,
            quad: false,
            #[cfg(test)]
            last_rect: None,
        }
    }
}

impl Viewport {
    pub fn ui(&mut self, ui: &mut egui::Ui, geometry: Option<Arc<Geometry>>) -> egui::Response {
        let size = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        #[cfg(test)]
        {
            self.last_rect = Some(rect);
        }

        // Looking through a Camera node owns the projection; orbiting the
        // free camera underneath it would be confusing, so navigation pauses
        // until the user chooses "No cam".
        if self.camera_override.is_none() {
            if response.hovered() {
                let scroll = ui.input(|input| input.smooth_scroll_delta.y);
                if scroll.abs() > 0.01 {
                    self.camera.zoom(scroll);
                    ui.ctx().request_repaint();
                }
            }

            let delta = ui.input(|input| input.pointer.delta());
            let alt = ui.input(|input| input.modifiers.alt);
            if response.dragged_by(egui::PointerButton::Middle) {
                self.camera.pan(delta.x, delta.y);
            } else if response.dragged_by(egui::PointerButton::Primary) && alt {
                self.camera.orbit(delta.x, delta.y);
            } else if response.dragged_by(egui::PointerButton::Secondary) && alt {
                self.camera.dolly(delta.y);
            }

            if response.double_clicked() {
                if let Some(geometry) = &geometry {
                    self.camera.frame(geometry);
                } else {
                    self.camera = Camera::default();
                }
            }
        }

        if self.quad {
            self.quad_view(ui, rect, geometry);
        } else {
            let callback = self.callback(0, self.snapshot(), pixel_size(rect, ui), geometry);
            ui.painter()
                .add(egui_wgpu::Callback::new_paint_callback(rect, callback));
        }

        response
    }

    /// Draw persp/top/front/right side by side, Houdini's Space+B layout.
    fn quad_view(&self, ui: &mut egui::Ui, rect: egui::Rect, geometry: Option<Arc<Geometry>>) {
        let cell = egui::Vec2::new(
            (rect.width() - QUAD_GAP) * 0.5,
            (rect.height() - QUAD_GAP) * 0.5,
        );
        for (slot, view) in QUAD_VIEWS.into_iter().enumerate() {
            let offset = egui::Vec2::new(
                (cell.x + QUAD_GAP) * (slot % 2) as f32,
                (cell.y + QUAD_GAP) * (slot / 2) as f32,
            );
            let pane = egui::Rect::from_min_size(rect.min + offset, cell);
            if pane.width() < 2.0 || pane.height() < 2.0 {
                continue;
            }
            let callback = self.callback(
                slot,
                self.camera_sample(view),
                pixel_size(pane, ui),
                geometry.clone(),
            );
            ui.painter()
                .add(egui_wgpu::Callback::new_paint_callback(pane, callback));
            ui.painter().text(
                pane.left_top() + egui::Vec2::splat(7.0),
                Align2::LEFT_TOP,
                view.label(),
                theme::micro(),
                theme::text_muted(),
            );
        }
    }

    fn callback(
        &self,
        slot: usize,
        camera: CameraSnapshot,
        size_px: [u32; 2],
        geometry: Option<Arc<Geometry>>,
    ) -> ViewportCallback {
        let mut lights: [LightData; 4] = std::array::from_fn(|_| LightData::default());
        let mut light_count = 0;
        let studio;
        let source: &[LightData] = if self.lights.is_empty() {
            studio = studio_lights();
            &studio
        } else {
            &self.lights
        };
        for light in source.iter().take(4) {
            lights[light_count] = light.clone();
            light_count += 1;
        }
        ViewportCallback {
            slot,
            camera,
            camera_override: self.camera_override,
            lights,
            light_count,
            geometry,
            wireframe: self.wireframe,
            grid: self.grid,
            sample_count: self.msaa.samples(),
            size_px,
        }
    }

    /// The camera that draws one pane. The live camera keeps its own pane so
    /// orbiting stays direct; the other panes share its target and distance.
    fn camera_sample(&self, view: View) -> CameraSnapshot {
        if self.camera_override.is_none() && self.camera.view == view {
            return self.snapshot();
        }
        let mut camera = Camera::default();
        camera.target = self.camera.target;
        camera.distance = self.camera.distance;
        camera.fov_y = self.camera.fov_y;
        camera.set_view(view);
        camera.snapshot()
    }

    /// The pane that picking and the live camera act on. In the quad layout
    /// that is the top-left perspective pane.
    pub fn perspective_rect(&self, rect: egui::Rect) -> egui::Rect {
        if !self.quad {
            return rect;
        }
        let cell = egui::Vec2::new(
            (rect.width() - QUAD_GAP) * 0.5,
            (rect.height() - QUAD_GAP) * 0.5,
        );
        egui::Rect::from_min_size(rect.min, cell)
    }

    /// The free camera as a `Copy` sample, which owns the projection maths.
    fn snapshot(&self) -> CameraSnapshot {
        self.camera.snapshot()
    }

    /// The world-space eye of the active camera, free or overridden.
    fn eye(&self) -> Vec3 {
        match &self.camera_override {
            Some(pose) => pose.eye,
            None => self.snapshot().eye(),
        }
    }

    /// Unproject a pointer onto the horizontal plane at `plane_y`, the
    /// construction plane the Curve tool places points on.
    pub fn plane_position(
        &self,
        rect: egui::Rect,
        pointer: egui::Pos2,
        plane_y: f32,
    ) -> Option<Vec3> {
        let camera = self.snapshot();
        let eye = camera.eye();
        let forward = (camera.target - eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Y);
        let ndc_x = (pointer.x - rect.left()) / rect.width().max(1.0) * 2.0 - 1.0;
        let ndc_y = 1.0 - (pointer.y - rect.top()) / rect.height().max(1.0) * 2.0;
        let aspect = rect.width() / rect.height().max(1.0);
        let half_height = (camera.fov_y * 0.5).tan();
        let direction = if camera.ortho {
            forward
        } else {
            (forward + right * (ndc_x * half_height * aspect) + up * (ndc_y * half_height))
                .normalize_or(forward)
        };
        let origin = if camera.ortho {
            eye + right * (ndc_x * half_height * aspect * camera.distance)
                + up * (ndc_y * half_height * camera.distance)
        } else {
            eye
        };
        // A camera looking straight along the plane has no intersection.
        if direction.y.abs() < 1e-4 {
            return None;
        }
        let distance = (plane_y - origin.y) / direction.y;
        (distance > 0.0).then(|| origin + direction * distance)
    }

    /// Unproject `pointer` onto a construction plane: 0 is ground XZ at
    /// `height` on Y, 1 is XY at `height` on Z, 2 is YZ at `height` on X.
    pub fn construction_position(
        &self,
        rect: egui::Rect,
        pointer: egui::Pos2,
        plane: usize,
        height: f32,
    ) -> Option<Vec3> {
        let (normal, anchor) = match plane {
            1 => (Vec3::Z, Vec3::new(0.0, 0.0, height)),
            2 => (Vec3::X, Vec3::new(height, 0.0, 0.0)),
            _ => (Vec3::Y, Vec3::new(0.0, height, 0.0)),
        };
        let camera = self.snapshot();
        let eye = camera.eye();
        let forward = (camera.target - eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward).normalize_or(Vec3::Y);
        let ndc_x = (pointer.x - rect.left()) / rect.width().max(1.0) * 2.0 - 1.0;
        let ndc_y = 1.0 - (pointer.y - rect.top()) / rect.height().max(1.0) * 2.0;
        let aspect = rect.width() / rect.height().max(1.0);
        let half_height = (camera.fov_y * 0.5).tan();
        let direction = if camera.ortho {
            forward
        } else {
            (forward + right * (ndc_x * half_height * aspect) + up * (ndc_y * half_height))
                .normalize_or(forward)
        };
        let origin = if camera.ortho {
            eye + right * (ndc_x * half_height * aspect * camera.distance)
                + up * (ndc_y * half_height * camera.distance)
        } else {
            eye
        };
        let denominator = direction.dot(normal);
        if denominator.abs() < 1e-4 {
            return None;
        }
        let distance = (anchor - origin).dot(normal) / denominator;
        (distance > 0.0).then(|| origin + direction * distance)
    }

    /// Where `position` lands in `rect`, if the active camera sees it.
    pub fn screen_position(&self, rect: egui::Rect, position: Vec3) -> Option<egui::Pos2> {
        let eye = self.eye();
        let forward = (self.camera.target - eye).normalize_or(Vec3::NEG_Z);
        if (position - eye).dot(forward) <= 0.0 {
            return None;
        }
        let aspect = rect.width() / rect.height().max(1.0);
        let view_proj = match &self.camera_override {
            Some(pose) => pose.view_proj(aspect),
            None => self.snapshot().view_proj(aspect),
        };
        let clip = view_proj * position.extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(egui::Pos2::new(
            rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
            rect.top() + (0.5 - ndc.y * 0.5) * rect.height(),
        ))
    }

    /// Every unique undirected edge in the displayed triangles.
    pub fn mesh_edges(geometry: &Geometry) -> Vec<(u32, u32)> {
        geometry.logical_edges()
    }

    fn prim_corners(
        &self,
        rect: egui::Rect,
        geometry: &Geometry,
        prim: u32,
    ) -> Option<Vec<egui::Pos2>> {
        let points = geometry.logical_prim_points(prim as usize)?;
        if points.len() < 2 {
            return None;
        }
        let mut corners = Vec::with_capacity(points.len());
        for index in points {
            let position = geometry.positions.get(index as usize)?;
            corners.push(self.screen_position(rect, *position)?);
        }
        Some(corners)
    }

    /// Every component the current mode can pick.
    fn components(&self, geometry: &Geometry) -> Vec<ComponentHit> {
        match self.mode {
            ComponentMode::Object => Vec::new(),
            ComponentMode::Points => (0..geometry.point_count() as u32)
                .map(ComponentHit::Point)
                .collect(),
            ComponentMode::Edges => Self::mesh_edges(geometry)
                .into_iter()
                .map(|(a, b)| ComponentHit::Edge(a, b))
                .collect(),
            ComponentMode::Primitives => (0..geometry.logical_prim_count() as u32)
                .map(ComponentHit::Primitive)
                .collect(),
            ComponentMode::Vertices => (0..geometry.logical_vertex_count())
                .filter_map(|vertex| geometry.logical_vertex_location(vertex))
                .map(|(prim, corner)| ComponentHit::Vertex(prim as u32, corner as u32))
                .collect(),
        }
    }

    /// Where a component sits for marquee tests and centroid picking.
    fn component_position(&self, geometry: &Geometry, hit: ComponentHit) -> Option<Vec3> {
        match hit {
            ComponentHit::Point(point) => geometry.positions.get(point as usize).copied(),
            ComponentHit::Edge(a, b) => {
                let first = geometry.positions.get(a as usize)?;
                let second = geometry.positions.get(b as usize)?;
                Some((*first + *second) * 0.5)
            }
            ComponentHit::Primitive(prim) => geometry.logical_prim_centroid(prim as usize),
            ComponentHit::Vertex(prim, corner) => {
                let index = geometry.logical_vertex_index(prim as usize, corner as usize)?;
                let point = geometry.logical_vertex_point(index)?;
                geometry.positions.get(point as usize).copied()
            }
        }
    }

    /// The component nearest `pointer`, or the primitive under it.
    pub fn pick_component(
        &self,
        rect: egui::Rect,
        geometry: &Geometry,
        pointer: egui::Pos2,
        radius: f32,
    ) -> Option<ComponentHit> {
        if !self.mode.is_component() {
            return None;
        }
        let mut best: Option<(f32, ComponentHit)> = None;
        for hit in self.components(geometry) {
            let Some(position) = self.component_position(geometry, hit) else {
                continue;
            };
            let Some(screen) = self.screen_position(rect, position) else {
                continue;
            };
            let distance = match hit {
                ComponentHit::Primitive(prim) => match self.prim_corners(rect, geometry, prim) {
                    Some(corners) if corners.len() < 3 => screen.distance(pointer) * 2.0,
                    Some(corners)
                        if point_in_triangle(pointer, [corners[0], corners[1], corners[2]]) =>
                    {
                        0.0
                    }
                    Some(corners)
                        if corners.len() > 3
                            && (1..corners.len() - 1).any(|index| {
                                point_in_triangle(
                                    pointer,
                                    [corners[0], corners[index], corners[index + 1]],
                                )
                            }) =>
                    {
                        0.0
                    }
                    _ => screen.distance(pointer) * 2.0,
                },
                _ => screen.distance(pointer),
            };
            if distance <= radius && best.is_none_or(|(closest, _)| distance < closest) {
                best = Some((distance, hit));
            }
        }
        best.map(|(_, hit)| hit)
    }

    /// Pick the logical primitive under a world-space point, for CLI and
    /// automation checks of polygon picking.
    pub fn pick_primitive_at(geometry: &Geometry, position: Vec3) -> Option<u32> {
        let mut viewport = Viewport::default();
        viewport.mode = ComponentMode::Primitives;
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 1000.0));
        let screen = viewport.screen_position(rect, position)?;
        match viewport.pick_component(rect, geometry, screen, 2.0) {
            Some(ComponentHit::Primitive(prim)) => Some(prim),
            _ => None,
        }
    }

    /// The components whose centre lands inside `area`, Houdini's marquee.
    pub fn components_in(
        &self,
        rect: egui::Rect,
        geometry: &Geometry,
        area: egui::Rect,
    ) -> Vec<ComponentHit> {
        self.components(geometry)
            .into_iter()
            .filter(|hit| {
                self.component_position(geometry, *hit)
                    .and_then(|position| self.screen_position(rect, position))
                    .is_some_and(|screen| area.contains(screen))
            })
            .collect()
    }

    fn clear_mode_selection(&mut self) {
        match self.mode {
            ComponentMode::Object => {}
            ComponentMode::Points => self.picked.clear(),
            ComponentMode::Edges => self.picked_edges.clear(),
            ComponentMode::Primitives => self.picked_prims.clear(),
            ComponentMode::Vertices => self.picked_vertices.clear(),
        }
    }

    fn add_hit(&mut self, hit: ComponentHit) {
        match hit {
            ComponentHit::Point(point) => {
                if !self.picked.contains(&point) {
                    self.picked.push(point);
                }
            }
            ComponentHit::Edge(a, b) => {
                if !self.picked_edges.contains(&(a, b)) {
                    self.picked_edges.push((a, b));
                }
            }
            ComponentHit::Primitive(prim) => {
                if !self.picked_prims.contains(&prim) {
                    self.picked_prims.push(prim);
                }
            }
            ComponentHit::Vertex(prim, corner) => {
                if !self.picked_vertices.contains(&(prim, corner)) {
                    self.picked_vertices.push((prim, corner));
                }
            }
        }
    }

    /// Replace the current mode's selection with `hit`.
    pub fn select_component(&mut self, hit: ComponentHit) {
        self.clear_mode_selection();
        self.add_hit(hit);
    }

    /// Add or remove one component, Houdini's Shift-click.
    pub fn toggle_component(&mut self, hit: ComponentHit) {
        match hit {
            ComponentHit::Point(point) => {
                if let Some(index) = self.picked.iter().position(|picked| *picked == point) {
                    self.picked.remove(index);
                } else {
                    self.picked.push(point);
                }
            }
            ComponentHit::Edge(a, b) => {
                if let Some(index) = self.picked_edges.iter().position(|edge| *edge == (a, b)) {
                    self.picked_edges.remove(index);
                } else {
                    self.picked_edges.push((a, b));
                }
            }
            ComponentHit::Primitive(prim) => {
                if let Some(index) = self.picked_prims.iter().position(|picked| *picked == prim) {
                    self.picked_prims.remove(index);
                } else {
                    self.picked_prims.push(prim);
                }
            }
            ComponentHit::Vertex(prim, corner) => {
                if let Some(index) = self
                    .picked_vertices
                    .iter()
                    .position(|vertex| *vertex == (prim, corner))
                {
                    self.picked_vertices.remove(index);
                } else {
                    self.picked_vertices.push((prim, corner));
                }
            }
        }
    }

    /// Apply a marquee: replace the selection unless Shift is held.
    pub fn apply_components(&mut self, hits: &[ComponentHit], additive: bool) {
        if !additive {
            self.clear_mode_selection();
        }
        for hit in hits {
            self.add_hit(*hit);
        }
    }

    pub fn selection_count(&self) -> usize {
        match self.mode {
            ComponentMode::Object => 0,
            ComponentMode::Points => self.picked.len(),
            ComponentMode::Edges => self.picked_edges.len(),
            ComponentMode::Primitives => self.picked_prims.len(),
            ComponentMode::Vertices => self.picked_vertices.len(),
        }
    }

    /// The status-bar count and noun for the current mode.
    pub fn selection_summary(&self) -> Option<(usize, &'static str)> {
        let count = self.selection_count();
        (count > 0).then_some((count, self.mode.noun()))
    }

    /// Draw the selected components over the shaded image.
    pub fn paint_selection(&self, painter: &egui::Painter, rect: egui::Rect, geometry: &Geometry) {
        let dot = |position: egui::Pos2, radius: f32| {
            painter.circle_filled(position, radius, theme::accent());
            painter.circle_stroke(
                position,
                radius,
                egui::Stroke::new(1.5, theme::bg_surface()),
            );
        };
        match self.mode {
            ComponentMode::Object => {}
            ComponentMode::Points => {
                for point in self.picked.iter().take(4000) {
                    let Some(position) = geometry.positions.get(*point as usize) else {
                        continue;
                    };
                    if let Some(screen) = self.screen_position(rect, *position) {
                        dot(screen, 4.0);
                    }
                }
            }
            ComponentMode::Edges => {
                for (a, b) in self.picked_edges.iter().take(4000) {
                    let (Some(first), Some(second)) = (
                        geometry.positions.get(*a as usize),
                        geometry.positions.get(*b as usize),
                    ) else {
                        continue;
                    };
                    let (Some(start), Some(end)) = (
                        self.screen_position(rect, *first),
                        self.screen_position(rect, *second),
                    ) else {
                        continue;
                    };
                    painter.line_segment([start, end], egui::Stroke::new(2.5, theme::accent()));
                    dot(start, 2.6);
                    dot(end, 2.6);
                }
            }
            ComponentMode::Primitives => {
                for prim in self.picked_prims.iter().take(4000) {
                    let Some(corners) = self.prim_corners(rect, geometry, *prim) else {
                        continue;
                    };
                    if corners.len() >= 3 {
                        painter.add(egui::Shape::convex_polygon(
                            corners,
                            theme::accent().gamma_multiply(0.32),
                            egui::Stroke::new(1.5, theme::accent()),
                        ));
                    } else if corners.len() == 2 {
                        painter.line_segment(
                            [corners[0], corners[1]],
                            egui::Stroke::new(2.5, theme::accent()),
                        );
                    }
                }
            }
            ComponentMode::Vertices => {
                for (prim, corner) in self.picked_vertices.iter().take(4000) {
                    let Some(vertex) =
                        geometry.logical_vertex_index(*prim as usize, *corner as usize)
                    else {
                        continue;
                    };
                    let Some(index) = geometry.logical_vertex_point(vertex) else {
                        continue;
                    };
                    let Some(position) = geometry.positions.get(index as usize) else {
                        continue;
                    };
                    if let Some(screen) = self.screen_position(rect, *position) {
                        dot(screen, 3.2);
                    }
                }
            }
        }
    }

    /// Draw the displayed geometry's groups over the shaded image. Point
    /// groups are rings, primitive groups are tinted hulls, vertex groups are
    /// squares on their logical vertices and edge groups are thick segments.
    pub fn paint_groups(&self, painter: &egui::Painter, rect: egui::Rect, geometry: &Geometry) {
        let entries = group_legend_entries(geometry);
        for (name, class, colour) in &entries {
            match *class {
                0 => {
                    if let Some(members) = geometry.groups.points.get(name) {
                        for point in members.iter().take(4000) {
                            let Some(position) = geometry.positions.get(*point as usize) else {
                                continue;
                            };
                            if let Some(screen) = self.screen_position(rect, *position) {
                                painter.circle_stroke(screen, 5.0, egui::Stroke::new(2.0, *colour));
                                painter.circle_filled(screen, 1.8, *colour);
                            }
                        }
                    }
                }
                1 => {
                    if let Some(members) = geometry.prim_groups.get(name) {
                        for prim in members.iter().take(4000) {
                            let Some(corners) = self.prim_corners(rect, geometry, *prim) else {
                                continue;
                            };
                            if corners.len() >= 3 {
                                painter.add(egui::Shape::convex_polygon(
                                    corners,
                                    colour.gamma_multiply(0.22),
                                    egui::Stroke::new(1.8, *colour),
                                ));
                            } else if corners.len() == 2 {
                                painter.line_segment(
                                    [corners[0], corners[1]],
                                    egui::Stroke::new(2.5, *colour),
                                );
                            }
                        }
                    }
                }
                2 => {
                    if let Some(members) = geometry.vertex_groups.corners.get(name) {
                        for vertex in members.iter().take(4000) {
                            let Some(point) = geometry.logical_vertex_point(*vertex as usize)
                            else {
                                continue;
                            };
                            let Some(position) = geometry.positions.get(point as usize) else {
                                continue;
                            };
                            if let Some(screen) = self.screen_position(rect, *position) {
                                let square =
                                    egui::Rect::from_center_size(screen, egui::Vec2::splat(6.0));
                                painter.rect_stroke(
                                    square,
                                    egui::CornerRadius::same(1),
                                    egui::Stroke::new(1.8, *colour),
                                    egui::StrokeKind::Inside,
                                );
                            }
                        }
                    }
                }
                _ => {
                    if let Some(members) = geometry.edge_groups.edges.get(name) {
                        for pair in members.iter().take(4000) {
                            let (Some(first), Some(second)) = (
                                geometry.positions.get(pair[0] as usize),
                                geometry.positions.get(pair[1] as usize),
                            ) else {
                                continue;
                            };
                            let (Some(start), Some(end)) = (
                                self.screen_position(rect, *first),
                                self.screen_position(rect, *second),
                            ) else {
                                continue;
                            };
                            painter.line_segment([start, end], egui::Stroke::new(2.5, *colour));
                            painter.circle_filled(start, 2.2, *colour);
                            painter.circle_filled(end, 2.2, *colour);
                        }
                    }
                }
            }
        }
    }

    /// Drop the component selection, Houdini clears it with the display.
    pub fn clear_picked(&mut self) {
        self.picked.clear();
        self.picked_edges.clear();
        self.picked_prims.clear();
        self.picked_vertices.clear();
        self.picked_geometry = None;
    }
}

/// Colours for the group visualisation legend, cycled by group index.
pub(crate) fn group_colour(index: usize) -> egui::Color32 {
    const PALETTE: [(u8, u8, u8); 8] = [
        (79, 195, 247),
        (255, 183, 77),
        (129, 199, 132),
        (229, 115, 115),
        (186, 104, 200),
        (77, 208, 225),
        (220, 231, 117),
        (255, 138, 101),
    ];
    let (r, g, b) = PALETTE[index % PALETTE.len()];
    egui::Color32::from_rgb(r, g, b)
}

/// Every drawn group: name, class (0 point, 1 primitive, 2 vertex, 3 edge) and
/// colour. Used by the overlay and its legend.
pub(crate) fn group_legend_entries(geometry: &Geometry) -> Vec<(String, usize, egui::Color32)> {
    let mut entries = Vec::new();
    let mut push = |name: &str, class: usize| {
        let colour = group_colour(entries.len());
        entries.push((name.to_string(), class, colour));
    };
    for name in geometry.groups.points.keys() {
        push(name, 0);
    }
    for name in geometry.prim_groups.keys() {
        push(name, 1);
    }
    for name in geometry.vertex_groups.corners.keys() {
        push(name, 2);
    }
    for name in geometry.edge_groups.edges.keys() {
        push(name, 3);
    }
    entries
}

/// A screen-space point-in-triangle test for primitive picking.
fn point_in_triangle(point: egui::Pos2, [a, b, c]: [egui::Pos2; 3]) -> bool {
    let edge = |from: egui::Pos2, to: egui::Pos2, p: egui::Pos2| {
        (from.x - p.x) * (to.y - p.y) - (to.x - p.x) * (from.y - p.y)
    };
    let d1 = edge(a, b, point);
    let d2 = edge(b, c, point);
    let d3 = edge(c, a, point);
    let negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(negative && positive)
}

/// A `Copy` camera sample, so the paint callback is independent of app state.
#[derive(Clone, Copy)]
pub struct CameraSnapshot {
    target: Vec3,
    distance: f32,
    yaw: f32,
    pitch: f32,
    fov_y: f32,
    ortho: bool,
}

impl CameraSnapshot {
    fn eye(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        self.target + Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw) * self.distance
    }

    fn view_proj(&self, aspect: f32) -> Mat4 {
        projection_matrix(self.fov_y, aspect, self.ortho, self.distance)
            * view_matrix(self.eye(), self.target)
    }
}

impl CameraPose {
    fn view_proj(&self, aspect: f32) -> Mat4 {
        let aspect = aspect.max(0.01);
        let fov_y = 2.0 * ((self.fov_x * 0.5).tan() / aspect).atan();
        projection_matrix(fov_y, aspect, false, 1.0)
            * view::look_at_mat4(self.eye, self.target, self.up)
    }
}

struct Target {
    width: u32,
    height: u32,
    /// `None` when MSAA is off: the pass renders straight to `resolve_view`.
    msaa_view: Option<wgpu::TextureView>,
    resolve_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
}

/// Add one small octahedron per point of a point cloud to the vertex and
/// index lists: its radius is the point's size (`psize` column or `pscale`)
/// and its vertex colour is the point's colour. Clouds above 60,000 points are
/// sampled evenly so the viewport preview stays responsive.
fn append_point_cloud_glyphs(
    cloud: &crate::pointcloud::PointCloud,
    vertices: &mut Vec<MeshVertex>,
    indices: &mut Vec<u32>,
) -> bool {
    let count = cloud.len();
    if count == 0 {
        return false;
    }
    let before = indices.len();
    let stride = count.div_ceil(60_000).max(1);
    let axes = [
        glam::Vec3::X,
        glam::Vec3::NEG_X,
        glam::Vec3::Y,
        glam::Vec3::NEG_Y,
        glam::Vec3::Z,
        glam::Vec3::NEG_Z,
    ];
    for i in (0..count).step_by(stride) {
        let center = cloud.positions[i];
        let radius = cloud.size_at(i);
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            continue;
        }
        let color = cloud.color_at(i);
        let base = vertices.len() as u32;
        for axis in axes {
            let point = center + axis * radius;
            vertices.push(MeshVertex {
                position: [point.x, point.y, point.z],
                normal: [axis.x, axis.y, axis.z],
                color: [color.x, color.y, color.z],
                mask: 15.0,
            });
        }
        indices.extend_from_slice(&[
            base,
            base + 2,
            base + 4,
            base + 2,
            base + 1,
            base + 4,
            base + 1,
            base + 3,
            base + 4,
            base + 3,
            base,
            base + 4,
            base + 2,
            base,
            base + 5,
            base + 1,
            base + 2,
            base + 5,
            base + 3,
            base + 1,
            base + 5,
            base,
            base + 3,
            base + 5,
        ]);
    }
    indices.len() > before
}

/// CPU-side vertex and index data built from a geometry `Arc`.
///
/// The `Arc` pointer is the dirty flag: the graphics layer hands out a new
/// `Arc` only when the evaluated display geometry changes, so idle and camera
/// orbit frames reuse this data and the GPU buffers built from it.
#[derive(Default)]
pub(crate) struct MeshPrep {
    source: Option<Arc<Geometry>>,
    vertices: Vec<MeshVertex>,
    indices: Vec<u32>,
    wire_indices: Vec<u32>,
    /// Line list segments of curve primitives (spline networks, frozen spline
    /// edges, polylines), drawn in shaded and wireframe views. They index the
    /// vertices appended after the geometry points.
    curve_indices: Vec<u32>,
    marker_vertices: Vec<MeshVertex>,
    marker_indices: Vec<u32>,
    /// Rebuild count; one rebuild equals one buffer upload.
    pub(crate) builds: u64,
    /// Frames that reused the cached data.
    pub(crate) hits: u64,
}

impl MeshPrep {
    /// Build the mesh data if `geometry` is new. Returns true when rebuilt.
    pub(crate) fn prepare(&mut self, geometry: &Arc<Geometry>) -> bool {
        if self
            .source
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, geometry))
        {
            self.hits += 1;
            return false;
        }
        // A Volume display gets a voxel proxy so the wgpu viewport shows the
        // three dimensional field; Box and Slice keep their thin previews.
        let proxy = if crate::geometry_types::volume_is_volume_display(geometry) {
            crate::geometry_types::volume_voxel_proxy(geometry)
        } else {
            // Hair curves expand into thin shaded ribbons for display; the
            // graph keeps the guide curves themselves.
            crate::groom::ribbon_geometry(geometry).or_else(|| geometry.display_proxy())
        };
        let shown = proxy.as_ref().unwrap_or(geometry);
        let count = shown.point_count();
        let masks = shown.attributes.floats.get("light_link_mask");
        self.vertices = (0..count)
            .map(|i| {
                let p = shown.positions[i];
                let n = shown.normals[i];
                let c = shown.colors[i];
                MeshVertex {
                    position: [p.x, p.y, p.z],
                    normal: [n.x, n.y, n.z],
                    color: [c.x, c.y, c.z],
                    mask: masks
                        .and_then(|column| column.get(i))
                        .copied()
                        .unwrap_or(15.0),
                }
            })
            .collect();
        self.indices = shown.indices.clone();
        self.wire_indices = shown.wireframe_indices();
        // Curve primitives draw as smooth lines even when shading is on, so
        // spline networks and frozen spline edges stay visible on surfaces.
        self.curve_indices.clear();
        for chain in shown.display_curves() {
            if chain.len() < 2 {
                continue;
            }
            let base = self.vertices.len() as u32;
            for point in &chain {
                self.vertices.push(MeshVertex {
                    position: [point.x, point.y, point.z],
                    normal: [0.0, 1.0, 0.0],
                    color: [0.96, 0.62, 0.22],
                    mask: 15.0,
                });
            }
            for step in 0..chain.len() as u32 - 1 {
                self.curve_indices.push(base + step);
                self.curve_indices.push(base + step + 1);
            }
        }
        // NURBS and Bezier curve primitives draw as smooth gold lines through
        // their sampled points, so the curve stays visible while the control
        // handles draw as markers.
        for curve in &shown.curves {
            let chain: Vec<Vec3> = curve
                .points
                .iter()
                .filter_map(|index| shown.positions.get(*index as usize).copied())
                .collect();
            if chain.len() < 2 {
                continue;
            }
            let base = self.vertices.len() as u32;
            for point in &chain {
                self.vertices.push(MeshVertex {
                    position: [point.x, point.y, point.z],
                    normal: [0.0, 1.0, 0.0],
                    color: [0.96, 0.62, 0.22],
                    mask: 15.0,
                });
            }
            for step in 0..chain.len() as u32 - 1 {
                self.curve_indices.push(base + step);
                self.curve_indices.push(base + step + 1);
            }
        }
        // A point cloud payload draws as one small coloured octahedron per
        // point, sized by the point's `psize`/`pscale` and coloured by `Cd`,
        // so the shaded viewport shows the cloud's point size and colour in
        // both the desktop and the browser build.
        let mut cloud_glyphs = false;
        if shown.indices.is_empty()
            && let Some(cloud) = shown.pointcloud.as_ref()
        {
            cloud_glyphs = append_point_cloud_glyphs(cloud, &mut self.vertices, &mut self.indices);
        }
        let markers = if shown.indices.is_empty() && !cloud_glyphs {
            shown.marker_geometry()
        } else {
            Geometry::new()
        };
        self.marker_vertices = (0..markers.point_count())
            .map(|i| {
                let p = markers.positions[i];
                let n = markers.normals[i];
                let c = markers.colors[i];
                MeshVertex {
                    position: [p.x, p.y, p.z],
                    normal: [n.x, n.y, n.z],
                    color: [c.x, c.y, c.z],
                    mask: 15.0,
                }
            })
            .collect();
        self.marker_indices = markers.indices;
        self.source = Some(Arc::clone(geometry));
        self.builds += 1;
        true
    }
}

#[derive(Default)]
struct MeshBuffers {
    geometry: Option<Arc<Geometry>>,
    vertex: Option<wgpu::Buffer>,
    index: Option<wgpu::Buffer>,
    wire: Option<wgpu::Buffer>,
    curve: Option<wgpu::Buffer>,
    index_count: u32,
    wire_count: u32,
    curve_count: u32,
    marker_vertex: Option<wgpu::Buffer>,
    marker_index: Option<wgpu::Buffer>,
    marker_count: u32,
}

/// GPU resources, stored in egui-wgpu's `callback_resources` type map.
pub struct ViewportResources {
    mesh_pipeline: wgpu::RenderPipeline,
    wire_pipeline: wgpu::RenderPipeline,
    grid_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    blit_pipeline: wgpu::RenderPipeline,
    camera_buffers: [wgpu::Buffer; VIEW_SLOTS],
    camera_bind_groups: [wgpu::BindGroup; VIEW_SLOTS],
    blit_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    target_format: wgpu::TextureFormat,
    sample_count: u32,
    targets: [Option<Target>; VIEW_SLOTS],
    mesh: MeshBuffers,
    prep: MeshPrep,
}

impl ViewportResources {
    pub fn new(
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        sample_count: u32,
    ) -> Self {
        let sample_count = if sample_count.is_power_of_two() {
            sample_count.clamp(1, 4)
        } else {
            4
        };
        let mesh_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/mesh.wgsl").into()),
        });
        let grid_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("grid shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/grid.wgsl").into()),
        });
        let blit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/blit.wgsl").into()),
        });
        let sky_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sky shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sky.wgsl").into()),
        });

        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let camera_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("camera pipeline layout"),
                bind_group_layouts: &[Some(&camera_layout)],
                immediate_size: 0,
            });
        let blit_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("blit pipeline layout"),
            bind_group_layouts: &[Some(&blit_layout)],
            immediate_size: 0,
        });

        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: VERTEX_STRIDE,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 12,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 24,
                    shader_location: 2,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32,
                    offset: 36,
                    shader_location: 3,
                },
            ],
        };

        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mesh pipeline"),
            layout: Some(&camera_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: Some("vs_mesh"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                // Render both sides. Procedural solids, imported meshes and
                // thin surfaces (Grid, Polygon, text caps) do not always share
                // one winding convention, and culling the wrong side is what
                // made boxes look hollow and faces pop in and out while
                // orbiting. The shader flips the normal toward the eye, so
                // both sides shade correctly and the depth buffer still hides
                // the far side of closed solids.
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: Some("fs_mesh"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let wire_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("wire pipeline"),
            layout: Some(&camera_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &mesh_shader,
                entry_point: Some("vs_wire"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout.clone())],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                // Depth bias is only valid for triangle topologies, so the wire
                // depth offset happens in `vs_wire` instead.
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &mesh_shader,
                entry_point: Some("fs_wire"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let grid_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grid pipeline"),
            layout: Some(&camera_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &grid_shader,
                entry_point: Some("vs_grid"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                // The grid is a backdrop. Drawing it with depth writes would
                // punch dark seams through geometry that crosses y = 0.
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &grid_shader,
                entry_point: Some("fs_grid"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sky_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sky pipeline"),
            layout: Some(&camera_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &sky_shader,
                entry_point: Some("vs_sky"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            fragment: Some(wgpu::FragmentState {
                module: &sky_shader,
                entry_point: Some("fs_sky"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: SCENE_FORMAT,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit pipeline"),
            layout: Some(&blit_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &blit_shader,
                entry_point: Some("vs_blit"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &blit_shader,
                entry_point: Some("fs_blit"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let camera_buffers: [wgpu::Buffer; VIEW_SLOTS] = std::array::from_fn(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("camera uniform"),
                size: std::mem::size_of::<CameraUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });

        let camera_bind_groups: [wgpu::BindGroup; VIEW_SLOTS] = std::array::from_fn(|slot| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("camera bind group"),
                layout: &camera_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buffers[slot].as_entire_binding(),
                }],
            })
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("viewport sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            mesh_pipeline,
            wire_pipeline,
            grid_pipeline,
            sky_pipeline,
            blit_pipeline,
            camera_buffers,
            camera_bind_groups,
            blit_layout,
            sampler,
            target_format,
            sample_count,
            targets: [None, None, None, None],
            mesh: MeshBuffers::default(),
            prep: MeshPrep::default(),
        }
    }

    fn ensure_target(&mut self, device: &wgpu::Device, slot: usize, width: u32, height: u32) {
        if let Some(target) = &self.targets[slot] {
            if target.width == width && target.height == height {
                return;
            }
        }

        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let msaa_view = (self.sample_count > 1).then(|| {
            let msaa = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("viewport msaa"),
                size,
                mip_level_count: 1,
                sample_count: self.sample_count,
                dimension: wgpu::TextureDimension::D2,
                format: SCENE_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            msaa.create_view(&wgpu::TextureViewDescriptor::default())
        });
        let resolve = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport resolve"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SCENE_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport depth"),
            size,
            mip_level_count: 1,
            sample_count: self.sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });

        let resolve_view = resolve.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport blit bind group"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&resolve_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        self.targets[slot] = Some(Target {
            width,
            height,
            msaa_view,
            resolve_view,
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            bind_group,
        });
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, geometry: &Arc<Geometry>) {
        let vertices = &self.prep.vertices;
        let wire_indices = &self.prep.wire_indices;

        let vertex_buffer = if vertices.is_empty() {
            None
        } else {
            let bytes: &[u8] = bytemuck::cast_slice(&vertices);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mesh vertices"),
                size: bytes.len().max(4) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytes);
            Some(buffer)
        };

        let index_buffer = if self.prep.indices.is_empty() {
            None
        } else {
            let bytes: &[u8] = bytemuck::cast_slice(&self.prep.indices);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mesh indices"),
                size: bytes.len().max(4) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytes);
            Some(buffer)
        };

        let wire_buffer = if wire_indices.is_empty() {
            None
        } else {
            let bytes: &[u8] = bytemuck::cast_slice(&wire_indices);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mesh wire indices"),
                size: bytes.len().max(4) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytes);
            Some(buffer)
        };

        let curve_indices = &self.prep.curve_indices;
        let curve_buffer = if curve_indices.is_empty() {
            None
        } else {
            let bytes: &[u8] = bytemuck::cast_slice(&curve_indices[..]);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mesh curve indices"),
                size: bytes.len().max(4) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytes);
            Some(buffer)
        };

        let marker_vertex = if self.prep.marker_vertices.is_empty() {
            None
        } else {
            let bytes: &[u8] = bytemuck::cast_slice(&self.prep.marker_vertices);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("point markers"),
                size: bytes.len().max(4) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytes);
            Some(buffer)
        };
        let marker_index = if self.prep.marker_indices.is_empty() {
            None
        } else {
            let bytes: &[u8] = bytemuck::cast_slice(&self.prep.marker_indices);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("point marker indices"),
                size: bytes.len().max(4) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytes);
            Some(buffer)
        };

        self.mesh = MeshBuffers {
            geometry: Some(Arc::clone(geometry)),
            vertex: vertex_buffer,
            index: index_buffer,
            wire: wire_buffer,
            curve: curve_buffer,
            index_count: self.prep.indices.len() as u32,
            wire_count: self.prep.wire_indices.len() as u32,
            curve_count: self.prep.curve_indices.len() as u32,
            marker_vertex,
            marker_index,
            marker_count: self.prep.marker_indices.len() as u32,
        };
    }

    fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        callback: &ViewportCallback,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let slot = callback.slot.min(VIEW_SLOTS - 1);
        let [width, height] = callback.size_px;
        if width == 0 || height == 0 {
            return;
        }
        self.ensure_target(device, slot, width, height);

        match &callback.geometry {
            Some(geometry) => {
                let rebuilt = self.prep.prepare(geometry);
                let up_to_date = self
                    .mesh
                    .geometry
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, geometry));
                if rebuilt || !up_to_date {
                    self.upload(device, queue, geometry);
                }
            }
            None => {
                if self.mesh.geometry.is_some() {
                    self.mesh = MeshBuffers::default();
                }
            }
        }

        let aspect = width as f32 / height as f32;
        let (view_proj, eye) = match callback.camera_override {
            Some(pose) => (pose.view_proj(aspect), pose.eye),
            None => (callback.camera.view_proj(aspect), callback.camera.eye()),
        };
        let mut lights = [LightUniform::default(); 4];
        for (index, light) in callback
            .lights
            .iter()
            .take(callback.light_count)
            .enumerate()
        {
            let mut uniform = LightUniform {
                position: [
                    light.position.x,
                    light.position.y,
                    light.position.z,
                    light.width,
                ],
                direction: [
                    light.direction.x,
                    light.direction.y,
                    light.direction.z,
                    light.height,
                ],
                color: [light.color.x, light.color.y, light.color.z, 1.0],
                params: [
                    light.kind as f32,
                    light.intensity * crate::light::intensity_scale(light.units),
                    light.cone,
                    light.shape as f32,
                ],
                extra: [light.penumbra, light.falloff, 0.0, 0.0],
            };
            if light.kind == 5
                && let Ok(env) = crate::envmap::resolve(light)
            {
                // Mapped environment light: the shader reads the sun direction
                // from position.xyz, sun colour from direction.rgb, average
                // sky colour from color.rgb and marks the map with extra.z.
                uniform.position = [
                    env.sun_direction.x,
                    env.sun_direction.y,
                    env.sun_direction.z,
                    1.0,
                ];
                uniform.direction = [env.sun_color.x, env.sun_color.y, env.sun_color.z, 1.0];
                uniform.color = [env.average.x, env.average.y, env.average.z, 1.0];
                uniform.params = [5.0, 1.0, 0.0, 0.0];
                uniform.extra = [light.penumbra, light.falloff, 1.0, 0.0];
            }
            lights[index] = uniform;
        }
        let uniform = CameraUniform {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            eye: [eye.x, eye.y, eye.z, 1.0],
            // Key light direction shared with the CPU renderer: points toward
            // the light, wrapped diffuse below.
            light: [0.4, 0.8, 0.5, 0.0],
            viewport: [
                width as f32,
                height as f32,
                if crate::theme::dark() { 1.0 } else { 0.0 },
                0.0,
            ],
            lights,
            light_count: [callback.light_count as f32, 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&self.camera_buffers[slot], 0, bytemuck::bytes_of(&uniform));

        let Some(target) = &self.targets[slot] else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("viewport 3d pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.msaa_view.as_ref().unwrap_or(&target.resolve_view),
                depth_slice: None,
                resolve_target: target.msaa_view.as_ref().map(|_| &target.resolve_view),
                ops: wgpu::Operations {
                    // The sky pass paints every pixel; this clear only keeps
                    // the colour attachment defined before it runs.
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &target.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, width, height);
        pass.set_bind_group(0, &self.camera_bind_groups[slot], &[]);

        // Sky first, then the grid and geometry over it.
        pass.set_pipeline(&self.sky_pipeline);
        pass.draw(0..3, 0..1);

        if callback.grid {
            pass.set_pipeline(&self.grid_pipeline);
            pass.draw(0..3, 0..1);
        }

        if let (Some(vertex), Some(index)) = (&self.mesh.vertex, &self.mesh.index) {
            pass.set_pipeline(&self.mesh_pipeline);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(index.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.mesh.index_count, 0, 0..1);
        }

        // Curve primitives (splines, polylines, frozen spline edges) draw in
        // shaded and wireframe views: without this a spline network on top of
        // its patches, or a frozen spline edge, would be invisible in shading.
        if let (Some(vertex), Some(curve)) = (&self.mesh.vertex, &self.mesh.curve) {
            pass.set_pipeline(&self.wire_pipeline);
            pass.set_vertex_buffer(0, vertex.slice(..));
            pass.set_index_buffer(curve.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.mesh.curve_count, 0, 0..1);
        }

        if callback.wireframe {
            if let (Some(vertex), Some(wire)) = (&self.mesh.vertex, &self.mesh.wire) {
                pass.set_pipeline(&self.wire_pipeline);
                pass.set_vertex_buffer(0, vertex.slice(..));
                pass.set_index_buffer(wire.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh.wire_count, 0, 0..1);
            }
        }

        // Point-only geometry (Line, Scatter, Particle Sim) draws as little
        // crosses in shaded and wireframe views; without this a shaded point
        // cloud has no triangles and disappears.
        if callback.wireframe || self.mesh.index.is_none() {
            if let (Some(vertex), Some(marker)) =
                (&self.mesh.marker_vertex, &self.mesh.marker_index)
            {
                pass.set_pipeline(&self.wire_pipeline);
                pass.set_vertex_buffer(0, vertex.slice(..));
                pass.set_index_buffer(marker.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..self.mesh.marker_count, 0, 0..1);
            }
        }
    }

    fn paint(&self, pass: &mut wgpu::RenderPass<'static>, slot: usize) {
        let Some(target) = self.targets.get(slot).and_then(Option::as_ref) else {
            return;
        };
        pass.set_pipeline(&self.blit_pipeline);
        pass.set_bind_group(0, &target.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// The render target and camera uniform a callback draws with.
fn pixel_size(rect: egui::Rect, ui: &egui::Ui) -> [u32; 2] {
    let pixels_per_point = ui.ctx().pixels_per_point();
    [
        ((rect.width() * pixels_per_point).round() as u32).max(1),
        ((rect.height() * pixels_per_point).round() as u32).max(1),
    ]
}

/// The per frame paint callback handed to egui.
struct ViewportCallback {
    slot: usize,
    camera: CameraSnapshot,
    camera_override: Option<CameraPose>,
    lights: [LightData; 4],
    light_count: usize,
    geometry: Option<Arc<Geometry>>,
    wireframe: bool,
    grid: bool,
    sample_count: u32,
    size_px: [u32; 2],
}

impl egui_wgpu::CallbackTrait for ViewportCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &egui_wgpu::ScreenDescriptor,
        encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(resources) = callback_resources.get_mut::<ViewportResources>() {
            let format = resources.target_format;
            if resources.sample_count != self.sample_count {
                // Sample count changed in Display options: rebuild pipelines
                // and targets for the new count, then upload the mesh again.
                *resources = ViewportResources::new(device, format, self.sample_count);
            }
            resources.prepare(device, queue, self, encoder);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(resources) = callback_resources.get::<ViewportResources>() {
            resources.paint(render_pass, self.slot);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_construction_plane_unprojects_back_to_the_pointer() {
        let viewport = Viewport::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(800.0, 600.0));
        for pointer in [
            egui::Pos2::new(400.0, 300.0),
            egui::Pos2::new(250.0, 380.0),
            egui::Pos2::new(620.0, 220.0),
        ] {
            let world = viewport
                .plane_position(rect, pointer, 0.0)
                .expect("the camera sees the ground plane");
            assert!(world.y.abs() < 1e-3);
            let screen = viewport
                .screen_position(rect, world)
                .expect("the point re-projects");
            assert!(
                (screen - pointer).length() < 1.0,
                "{screen:?} vs {pointer:?}"
            );
        }
    }

    use super::{CameraUniform, LightUniform, Viewport};
    use crate::geometry::Geometry;
    use glam::Vec3;

    fn frame() -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0))
    }

    #[test]
    fn the_camera_projects_its_target_to_the_centre() {
        let viewport = Viewport::default();
        let screen = viewport
            .screen_position(frame(), viewport.camera.target)
            .expect("the orbit target is in front");
        assert!((screen.x - 100.0).abs() < 0.5, "{screen:?}");
        assert!((screen.y - 50.0).abs() < 0.5, "{screen:?}");
    }

    #[test]
    fn the_marquee_catches_the_points_inside_it() {
        use crate::geometry::Geometry;
        use glam::Vec3;

        let mut viewport = Viewport::default();
        viewport.mode = super::ComponentMode::Points;
        let mut geometry = Geometry::with_capacity(1, 0);
        geometry.add_point(
            viewport.camera.target,
            Vec3::Y,
            Vec3::new(1.0, 1.0, 1.0),
            1.0,
        );
        let centre = frame().center();
        let area = egui::Rect::from_center_size(centre, egui::vec2(20.0, 20.0));
        assert_eq!(
            viewport.components_in(frame(), &geometry, area),
            vec![super::ComponentHit::Point(0)]
        );
        let corner = egui::Rect::from_min_size(frame().min, egui::vec2(10.0, 10.0));
        assert!(
            viewport
                .components_in(frame(), &geometry, corner)
                .is_empty()
        );
    }

    fn triangle(viewport: &Viewport) -> Geometry {
        let target = viewport.camera.target;
        let mut geometry = Geometry::with_capacity(3, 1);
        for position in [target, target + Vec3::X, target + Vec3::Y] {
            geometry.add_point(position, Vec3::Y, Vec3::ONE, 1.0);
        }
        geometry.indices.extend([0, 1, 2]);
        geometry
    }

    #[test]
    fn component_modes_pick_their_own_kind() {
        let mut viewport = Viewport::default();
        let geometry = triangle(&viewport);
        let centre = frame().center();

        assert_eq!(
            viewport.pick_component(frame(), &geometry, centre, 12.0),
            None,
            "object mode picks nothing"
        );

        viewport.mode = super::ComponentMode::Points;
        assert_eq!(
            viewport.pick_component(frame(), &geometry, centre, 12.0),
            Some(super::ComponentHit::Point(0))
        );

        viewport.mode = super::ComponentMode::Edges;
        let midpoint = viewport
            .screen_position(frame(), viewport.camera.target + Vec3::X * 0.5)
            .expect("edge midpoint projects");
        assert_eq!(
            viewport.pick_component(frame(), &geometry, midpoint, 12.0),
            Some(super::ComponentHit::Edge(0, 1))
        );

        viewport.mode = super::ComponentMode::Primitives;
        let centroid = viewport
            .screen_position(frame(), viewport.camera.target + (Vec3::X + Vec3::Y) / 3.0)
            .expect("triangle centroid projects");
        assert_eq!(
            viewport.pick_component(frame(), &geometry, centroid, 1.0),
            Some(super::ComponentHit::Primitive(0))
        );

        viewport.mode = super::ComponentMode::Vertices;
        let corner = viewport
            .screen_position(frame(), viewport.camera.target + Vec3::Y)
            .expect("corner projects");
        assert_eq!(
            viewport.pick_component(frame(), &geometry, corner, 12.0),
            Some(super::ComponentHit::Vertex(0, 2))
        );
    }

    #[test]
    fn a_marquee_selects_the_current_component_kind() {
        let mut viewport = Viewport::default();
        let geometry = triangle(&viewport);
        viewport.mode = super::ComponentMode::Points;
        let area = egui::Rect::from_center_size(frame().center(), egui::vec2(6.0, 6.0));
        assert_eq!(
            viewport.components_in(frame(), &geometry, area),
            vec![super::ComponentHit::Point(0)]
        );
        viewport.mode = super::ComponentMode::Primitives;
        assert!(
            viewport.components_in(frame(), &geometry, area).is_empty(),
            "the triangle centroid sits outside the tiny box"
        );
    }

    #[test]
    fn the_quad_layout_splits_into_four_panes() {
        let mut viewport = Viewport::default();
        let outer = frame();
        assert_eq!(viewport.perspective_rect(outer), outer);
        viewport.quad = true;
        let perspective = viewport.perspective_rect(outer);
        assert_eq!(perspective.min, outer.min);
        assert!((perspective.width() * 2.0 + super::QUAD_GAP - outer.width()).abs() < 0.01);
        assert!((perspective.height() * 2.0 + super::QUAD_GAP - outer.height()).abs() < 0.01);
    }

    #[test]
    fn the_quad_panes_use_their_own_views() {
        let viewport = Viewport::default();
        assert!(!viewport.camera_sample(super::View::Perspective).ortho);
        assert!(viewport.camera_sample(super::View::Top).ortho);
        assert!(viewport.camera_sample(super::View::Front).ortho);
        assert!(viewport.camera_sample(super::View::Right).ortho);
    }

    #[test]
    fn a_point_behind_the_camera_does_not_project() {
        let viewport = Viewport::default();
        let behind = viewport.camera.target + (viewport.eye() - viewport.camera.target) * 2.0;
        assert!(viewport.screen_position(frame(), behind).is_none());
    }

    fn validate(source: &str) {
        let module = naga::front::wgsl::parse_str(source).expect("parse WGSL");
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        );
        validator.validate(&module).expect("validate WGSL");
    }

    #[test]
    fn every_shader_is_valid_wgsl() {
        validate(include_str!("shaders/mesh.wgsl"));
        validate(include_str!("shaders/grid.wgsl"));
        validate(include_str!("shaders/blit.wgsl"));
        validate(include_str!("shaders/sky.wgsl"));
    }

    #[test]
    fn camera_uniform_matches_the_wgsl_layout() {
        assert_eq!(std::mem::size_of::<LightUniform>(), 80);
        assert_eq!(std::mem::size_of::<CameraUniform>(), 512);
    }

    #[test]
    fn group_visualisation_paints_all_four_group_classes() {
        let grid = crate::geometry::grid_mesh(glam::Vec2::splat(2.0), 2);
        let mut geo = crate::sop_groups::group_create(&grid, "pts", "0-3", 0);
        geo = crate::sop_groups::group_create(&geo, "prims", "0-1", 1);
        geo = crate::sop_groups::group_create(&geo, "verts", "0-3", 2);
        geo = crate::sop_groups::group_create(&geo, "edges", "0 1", 3);
        let entries = super::group_legend_entries(&geo);
        assert_eq!(entries.len(), 4);
        let classes: Vec<usize> = entries.iter().map(|(_, class, _)| *class).collect();
        assert_eq!(classes, vec![0, 1, 2, 3]);
        let viewport = Viewport::default();
        assert!(!viewport.show_groups);
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640.0, 480.0));
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let painter = ui.painter();
            viewport.paint_groups(painter, rect, &geo);
        });
        assert!(!output.shapes.is_empty(), "group overlays paint shapes");
        output.textures_delta.clear();
    }

    #[test]
    fn point_cloud_payload_builds_coloured_sized_glyph_mesh() {
        use crate::pointcloud::PointCloud;
        let mut cloud = PointCloud::new();
        cloud.add_point(glam::Vec3::ZERO, glam::Vec3::new(1.0, 0.0, 0.0), 0.05);
        cloud.add_point(
            glam::Vec3::new(0.3, 0.0, 0.0),
            glam::Vec3::new(0.0, 0.0, 1.0),
            0.2,
        );
        let geometry = std::sync::Arc::new(cloud.to_geometry());
        let mut prep = super::MeshPrep::default();
        assert!(prep.prepare(&geometry));
        assert_eq!(
            prep.indices.len(),
            2 * 24,
            "two octahedra, 8 triangles each"
        );
        assert!(
            prep.marker_indices.is_empty(),
            "cloud points use the coloured glyphs, not grey crosses"
        );
        // The glyphs carry each point's colour and the second point's radius
        // of 0.2 reaches x = 0.5 from its centre at x = 0.3.
        // The first two vertices are the plain geometry points; the glyphs are
        // appended after them.
        let glyphs = &prep.vertices[geometry.point_count()..];
        assert_eq!(glyphs.len(), 12);
        let red = glyphs
            .iter()
            .filter(|vertex| vertex.color == [1.0, 0.0, 0.0])
            .count();
        assert_eq!(red, 6);
        let max_x = prep
            .vertices
            .iter()
            .map(|vertex| vertex.position[0])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (max_x - 0.5).abs() < 1e-5,
            "second point radius 0.2: {max_x}"
        );

        // Above 60,000 points the preview is stride-sampled evenly.
        let big = PointCloud {
            positions: (0..120_000)
                .map(|i| glam::Vec3::new(i as f32 * 0.001, 0.0, 0.0))
                .collect(),
            ..PointCloud::default()
        };
        let mut prep = super::MeshPrep::default();
        assert!(prep.prepare(&std::sync::Arc::new(big.to_geometry())));
        assert_eq!(prep.indices.len() / 24, 60_000);
    }
}
