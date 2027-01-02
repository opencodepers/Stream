//! Directed acyclic node graph with revision based dirty-flag caching and
//! frame aware animation evaluation.
//!
//! Each node owns a monotonically increasing `revision`, bumped whenever its
//! parameters change. A node's cache signature is derived from its own revision,
//! the current frame and the signatures of its inputs, so a single edit (or a
//! timeline scrub) invalidates exactly the affected node and everything
//! downstream of it, and nothing else. Unchanged geometry is shared as
//! `Arc<Geometry>` instead of being cloned or recomputed.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use petgraph::Direction;
use petgraph::stable_graph::{NodeIndex, StableDiGraph};
use petgraph::visit::EdgeRef;
use serde::{Deserialize, Serialize};

use crate::anim::{Anim, Playback};
use crate::geometry::Geometry;
use crate::nodes::{self, NodeKind, Value, Values};

pub type NodeId = NodeIndex;

/// A user-defined scalar parameter. Spare parameters behave like ordinary
/// parameters, and expressions can read them by name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpareParam {
    pub name: String,
    pub value: f32,
}

impl SpareParam {
    pub fn new(name: impl Into<String>, value: f32) -> Self {
        Self {
            name: name.into(),
            value,
        }
    }
}

/// A saved view of the network editor: where the canvas was panned and how far
/// it was zoomed. Bookmarks save with the scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetworkBookmark {
    pub name: String,
    pub pan: [f32; 2],
    pub zoom: f32,
}

/// A single SOP in the network.
#[derive(Clone)]
pub struct Node {
    pub title: String,
    pub kind: NodeKind,
    pub params: Values,
    pub anim: Anim,
    /// User-defined scalar parameters, available to expressions by name.
    pub spare: Vec<SpareParam>,
    /// Parameter expressions keyed by parameter index, for example
    /// `(2, "$F * 0.5".to_string())`. An expression replaces the keyframed
    /// value for that parameter at every frame.
    pub expr: Vec<(u32, String)>,
    /// Node position in graph space.
    pub pos: [f32; 2],
    /// A bypassed node passes its first input through, Houdini's yellow flag.
    pub bypass: bool,
    /// A Subnet node's child SOP network.
    pub subnet: Option<Box<Graph>>,
    /// A Subnet's promoted parameter interface, when it is a digital asset.
    pub hda: Option<crate::hda::HdaInterface>,
    /// Values for the promoted parameters, in interface order.
    pub hda_values: Values,
    /// The operator snapshot of an add-on node (`NodeKind::Addon`), kept on
    /// the node so scenes save and load without the installed asset.
    pub addon: Option<crate::addons::AddonNode>,
    /// Node colour set by an add-on's `setColor` handler, linear RGB.
    pub addon_color: Option<[f32; 3]>,
    /// Report lines from the add-on's Python sections: what ran and what
    /// exists but was not run. Shown in the node's Parameters pane.
    pub addon_reports: Vec<String>,
    /// Parameter-set version of the node type. Scenes store it so older
    /// scenes can migrate parameters whose meaning changed on load; scenes
    /// from before 0.10 load with version 0.
    pub version: u32,
    /// Bumped on every parameter or structural change.
    revision: u64,
}

impl Node {
    pub fn new(kind: NodeKind, pos: [f32; 2]) -> Self {
        let mut node = Self {
            title: kind.label().to_string(),
            kind,
            params: nodes::defaults(kind),
            anim: Anim::new(),
            spare: Vec::new(),
            expr: Vec::new(),
            pos,
            bypass: false,
            subnet: None,
            hda: None,
            hda_values: Values::default(),
            addon: None,
            addon_color: None,
            addon_reports: Vec::new(),
            version: crate::help::operator_version(kind),
            revision: 0,
        };
        if matches!(
            kind,
            NodeKind::Subnet | NodeKind::ForEach | NodeKind::ObjGeo
        ) {
            // A fresh subnet starts with its input wired to the display flag,
            // so it passes its parent input through until nodes are added.
            let mut child = Graph::new();
            let input = child.add_node(NodeKind::SubnetInput, [0.0, 0.0]);
            child.set_display(Some(input));
            node.subnet = Some(Box::new(child));
        }
        node
    }

    /// Parameter values resolved at `frame`.
    pub fn resolved(&self, frame: f32) -> Values {
        let mut values = nodes::resolve(&self.params, &self.anim, frame);
        // A simulation follows the timeline by default. Manual Time, or a keyed
        // Time channel, takes over from the frame.
        let keyed = self.anim.get(&0).is_some_and(|curve| !curve.is_empty());
        if nodes::follows_frame(self.kind) && !nodes::manual_time(self.kind, &self.params) && !keyed
        {
            values.0[0] = Value::Float(frame);
        }
        self.apply_expressions(&mut values, frame);
        values
    }

    /// Replace parameter values that carry an expression. A broken expression
    /// leaves the ordinary value in place; the parameter pane reports it.
    fn apply_expressions(&self, values: &mut Values, frame: f32) {
        if self.expr.is_empty() {
            return;
        }
        let spare: Vec<(String, f32)> = self
            .spare
            .iter()
            .map(|param| (param.name.clone(), param.value))
            .collect();
        for (index, source) in &self.expr {
            let Ok(value) = crate::expr::evaluate(source, frame, &spare) else {
                continue;
            };
            let Some(slot) = values.0.get_mut(*index as usize) else {
                continue;
            };
            *slot = match &*slot {
                Value::Int(_) => Value::Int(value.round() as i32),
                Value::Bool(_) => Value::Bool(value != 0.0),
                // A single scalar expression fills every component of a vector.
                Value::Vec3(_) | Value::Color(_) => {
                    let component = glam::Vec3::splat(value);
                    if matches!(slot, Value::Color(_)) {
                        Value::Color(component)
                    } else {
                        Value::Vec3(component)
                    }
                }
                Value::Text(_) | Value::Enum(_) | Value::Ramp(_) => continue,
                Value::Float(_) => Value::Float(value),
            };
        }
    }

    pub fn max_inputs(&self) -> usize {
        if self.kind == NodeKind::Addon {
            return self.addon.as_ref().map_or(1, |addon| addon.input_count());
        }
        nodes::max_inputs(self.kind, &self.params)
    }
}

#[derive(Clone)]
struct CacheEntry {
    signature: u64,
    geometry: Arc<Geometry>,
}

/// A Houdini-style sticky note in the network editor. Notes live beside the
/// nodes, so they save with the scene and inside undo snapshots.
#[derive(Clone, Serialize, Deserialize)]
pub struct NetworkNote {
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub text: String,
}

impl NetworkNote {
    pub fn new(pos: [f32; 2]) -> Self {
        Self {
            pos,
            size: [200.0, 72.0],
            text: "Note".to_string(),
        }
    }
}

/// A Houdini-style network box: a labelled rectangle around a set of nodes
/// that moves them together. The bounds are recomputed from the members, so
/// the box follows edits to the graph.
#[derive(Clone)]
pub struct NetworkBox {
    pub title: String,
    pub nodes: Vec<NodeId>,
}

/// A Houdini-style bundle: a named set of nodes selected by a pattern of node
/// names and types, by an explicit list of node titles, or by both. Patterns
/// are comma- or space-separated globs (`*`, `?`); `!token` excludes, `name:`
/// matches titles only, `type:` (or `@type=`) matches node types only. A bare
/// token matches a title, a node type label, its HOM type name or its variant
/// name, ignoring ASCII case.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct NodeBundle {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pattern: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub nodes: Vec<String>,
}

/// Short alias used by callers and docs that say "bundle".
pub type Bundle = NodeBundle;

fn bundle_glob_matches(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let text: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut p, mut t) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = p;
            mark = t;
            p += 1;
        } else if star != usize::MAX {
            p = star + 1;
            mark += 1;
            t = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn bundle_token_matches(token: &str, title: &str, kind: NodeKind) -> bool {
    let lower = token.to_ascii_lowercase();
    let mut type_only = false;
    let mut name_only = false;
    let mut pattern = token;
    if let Some(rest) = lower.strip_prefix("type:") {
        type_only = true;
        pattern = &token[token.len() - rest.len()..];
    } else if let Some(rest) = lower.strip_prefix("@type=") {
        type_only = true;
        pattern = &token[token.len() - rest.len()..];
    } else if let Some(rest) = lower.strip_prefix("@type:") {
        type_only = true;
        pattern = &token[token.len() - rest.len()..];
    } else if let Some(rest) = lower.strip_prefix("name:") {
        name_only = true;
        pattern = &token[token.len() - rest.len()..];
    } else if let Some(rest) = lower.strip_prefix("title:") {
        name_only = true;
        pattern = &token[token.len() - rest.len()..];
    }
    if name_only {
        return bundle_glob_matches(pattern, title);
    }
    if type_only {
        let variant = format!("{kind:?}");
        return bundle_glob_matches(pattern, kind.label())
            || bundle_glob_matches(pattern, kind.type_name())
            || bundle_glob_matches(pattern, &variant);
    }
    let variant = format!("{kind:?}");
    bundle_glob_matches(pattern, title)
        || bundle_glob_matches(pattern, kind.label())
        || bundle_glob_matches(pattern, kind.type_name())
        || bundle_glob_matches(pattern, &variant)
}

/// True when `pattern` selects a node with this title and kind.
pub fn bundle_pattern_matches(pattern: &str, title: &str, kind: NodeKind) -> bool {
    let mut has_positive = false;
    let mut positive = false;
    let mut excluded = false;
    for raw in pattern.split(|c: char| c == ',' || c.is_whitespace()) {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        if let Some(rest) = token.strip_prefix('!') {
            let rest = rest.trim();
            if !rest.is_empty() && bundle_token_matches(rest, title, kind) {
                excluded = true;
            }
        } else {
            has_positive = true;
            if bundle_token_matches(token, title, kind) {
                positive = true;
            }
        }
    }
    if excluded {
        return false;
    }
    if has_positive {
        positive
    } else {
        !pattern.trim().is_empty()
    }
}

fn bundle_title(name: &str) -> &str {
    name.trim().strip_prefix("/obj/").unwrap_or(name.trim())
}

#[derive(Serialize, Deserialize)]
struct SceneNode {
    title: String,
    kind: NodeKind,
    params: Values,
    pos: [f32; 2],
    #[serde(default)]
    anim: Anim,
    #[serde(default)]
    bypass: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    subnet: Option<Box<SceneSubnet>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hda: Option<crate::hda::HdaInterface>,
    #[serde(default, skip_serializing_if = "Values::is_empty")]
    hda_values: Values,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    addon: Option<crate::addons::AddonNode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    addon_color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    addon_reports: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    spare: Vec<SpareParam>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    expr: Vec<(u32, String)>,
    #[serde(default)]
    version: u32,
}

/// A saved digital asset: a child network plus the promoted interface and the
/// current promoted values.
#[derive(Serialize, Deserialize)]
struct SubnetAsset {
    app: String,
    version: u32,
    #[serde(default)]
    hda: Option<crate::hda::HdaInterface>,
    #[serde(default)]
    hda_values: Values,
    #[serde(flatten)]
    subnet: SceneSubnet,
}

#[derive(Serialize, Deserialize)]
struct SceneBox {
    title: String,
    #[serde(default)]
    nodes: Vec<usize>,
}

#[derive(Serialize, Deserialize)]
struct SceneSubnet {
    #[serde(default)]
    nodes: Vec<SceneNode>,
    #[serde(default)]
    edges: Vec<SceneEdge>,
    #[serde(default)]
    display: Option<usize>,
    #[serde(default)]
    active_camera: Option<usize>,
    #[serde(default)]
    apex: ApexState,
    #[serde(default)]
    notes: Vec<NetworkNote>,
    #[serde(default)]
    boxes: Vec<SceneBox>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bookmarks: Vec<NetworkBookmark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bundles: Vec<NodeBundle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    presets: Vec<crate::recipes::NodePreset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    recipes: Vec<crate::recipes::Recipe>,
}

#[derive(Serialize, Deserialize)]
struct SceneEdge {
    from: usize,
    to: usize,
    slot: u32,
}

const SCENE_VERSION: u32 = 3;

/// UI workspace layout saved with a scene.  Pane type names are stored as
/// strings, so a Python panel tab reopens after a save and reload.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct SceneLayout {
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub build: Option<serde_json::Value>,
    #[serde(default)]
    pub main: Option<serde_json::Value>,
}

/// Scene-level camera and render defaults saved with the scene.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SceneRenderSettings {
    #[serde(default)]
    pub focus_distance: f32,
    #[serde(default)]
    pub f_stop: f32,
    #[serde(default = "default_focal_mm")]
    pub focal_mm: f32,
    #[serde(default = "default_sensor_mm")]
    pub sensor_mm: f32,
    #[serde(default)]
    pub shutter: f32,
    #[serde(default = "default_motion_samples")]
    pub motion_samples: u32,
}

fn default_focal_mm() -> f32 {
    50.0
}

fn default_sensor_mm() -> f32 {
    36.0
}

fn default_motion_samples() -> u32 {
    4
}

impl Default for SceneRenderSettings {
    fn default() -> Self {
        Self {
            focus_distance: 0.0,
            f_stop: 0.0,
            focal_mm: 50.0,
            sensor_mm: 36.0,
            shutter: 0.0,
            motion_samples: 4,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Scene {
    app: String,
    version: u32,
    nodes: Vec<SceneNode>,
    edges: Vec<SceneEdge>,
    display: Option<usize>,
    #[serde(default)]
    active_camera: Option<usize>,
    #[serde(default)]
    apex: ApexState,
    #[serde(default)]
    playback: Playback,
    #[serde(default)]
    notes: Vec<NetworkNote>,
    #[serde(default)]
    boxes: Vec<SceneBox>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bookmarks: Vec<NetworkBookmark>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    bundles: Vec<NodeBundle>,
    /// Selected node indices (the first is the primary selection). Omitted
    /// when no selection state has been recorded by the app or a caller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection: Option<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    layout: Option<SceneLayout>,
    /// Cooked CHOP channels and exports, keyed by CHOP Network title.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    channels: BTreeMap<String, crate::chop::SavedChannels>,
    /// Camera lens and motion blur defaults saved with the scene.
    #[serde(default, skip_serializing_if = "scene_render_is_default")]
    render: SceneRenderSettings,
    /// User presets saved with the scene.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    presets: Vec<crate::recipes::NodePreset>,
    /// User recipes saved with the scene.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    recipes: Vec<crate::recipes::Recipe>,
}

fn scene_render_is_default(render: &SceneRenderSettings) -> bool {
    *render == SceneRenderSettings::default()
}

/// The node network. Edge weights are the input slot index on the downstream
/// node, which is what gives Copy to Points its ordered inputs.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ApexJoint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_t: glam::Vec3,
    pub rest_r: glam::Vec3,
    pub rest_s: glam::Vec3,
    pub local_r: glam::Vec3,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ApexKey {
    pub frame: f32,
    pub rotation: glam::Vec3,
    /// Local translation delta in metres, added to the joint pivot.
    #[serde(default)]
    pub translation: glam::Vec3,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ApexTrack {
    pub joint: usize,
    pub keys: Vec<ApexKey>,
}

/// One animation clip stored with the scene: a named set of joint tracks with
/// rotation and translation keys, a frame range and an optional loop. The
/// keyframe format is the original APEX clip JSON, so older scenes keep
/// loading; `fps`, `start`, `end` and `looped` default to zero/false.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ApexClip {
    pub name: String,
    pub tracks: Vec<ApexTrack>,
    #[serde(default)]
    pub fps: f32,
    #[serde(default)]
    pub start: f32,
    #[serde(default)]
    pub end: f32,
    #[serde(default)]
    pub looped: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ApexSkin {
    pub points: Vec<glam::Vec3>,
    pub bone: Vec<usize>,
    pub weight: Vec<f32>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ApexState {
    pub joints: Vec<ApexJoint>,
    pub clips: Vec<ApexClip>,
    pub active_clip: Option<String>,
    pub skin: Option<ApexSkin>,
    pub frame: f32,
}

impl ApexState {
    pub fn world_matrices(&self, frame: f32) -> Vec<glam::Mat4> {
        // Sample active clip into a temporary local rotation override.
        let mut local = vec![glam::Vec3::ZERO; self.joints.len()];
        for joint in &self.joints {
            local[joint.parent.unwrap_or(0)] = local[joint.parent.unwrap_or(0)];
        }
        if let Some(name) = &self.active_clip {
            if let Some(clip) = self.clips.iter().find(|clip| clip.name == *name) {
                for track in &clip.tracks {
                    if track.joint < self.joints.len() {
                        local[track.joint] = sample_keys(&track.keys, frame);
                    }
                }
            }
        }
        for (index, joint) in self.joints.iter().enumerate() {
            if local[index] == glam::Vec3::ZERO && joint.local_r != glam::Vec3::ZERO {
                local[index] = joint.local_r;
            }
        }
        let mut worlds = vec![glam::Mat4::IDENTITY; self.joints.len()];
        for index in 0..self.joints.len() {
            let joint = &self.joints[index];
            let rotation = joint.rest_r + local[index];
            let matrix = glam::Mat4::from_translation(joint.rest_t)
                * glam::Mat4::from_euler(
                    glam::EulerRot::XYZ,
                    rotation.x.to_radians(),
                    rotation.y.to_radians(),
                    rotation.z.to_radians(),
                )
                * glam::Mat4::from_scale(joint.rest_s);
            worlds[index] = match joint.parent {
                Some(parent) if parent < worlds.len() => worlds[parent] * matrix,
                _ => matrix,
            };
        }
        worlds
    }
}

/// Cheap fingerprint of everything `apex_deform` reads, so the top-level
/// evaluation memo notices direct edits to `Graph::apex`.
fn apex_fingerprint(apex: &ApexState) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    apex.frame.to_bits().hash(&mut hasher);
    apex.active_clip.hash(&mut hasher);
    apex.joints.len().hash(&mut hasher);
    for joint in &apex.joints {
        joint.parent.hash(&mut hasher);
        for value in joint.rest_t.to_array() {
            value.to_bits().hash(&mut hasher);
        }
        for value in joint.rest_r.to_array() {
            value.to_bits().hash(&mut hasher);
        }
        for value in joint.rest_s.to_array() {
            value.to_bits().hash(&mut hasher);
        }
        for value in joint.local_r.to_array() {
            value.to_bits().hash(&mut hasher);
        }
    }
    apex.clips.len().hash(&mut hasher);
    for clip in &apex.clips {
        clip.name.hash(&mut hasher);
        clip.fps.to_bits().hash(&mut hasher);
        clip.start.to_bits().hash(&mut hasher);
        clip.end.to_bits().hash(&mut hasher);
        clip.looped.hash(&mut hasher);
        clip.tracks.len().hash(&mut hasher);
        for track in &clip.tracks {
            track.joint.hash(&mut hasher);
            track.keys.len().hash(&mut hasher);
            for key in &track.keys {
                key.frame.to_bits().hash(&mut hasher);
                for value in key.rotation.to_array() {
                    value.to_bits().hash(&mut hasher);
                }
                for value in key.translation.to_array() {
                    value.to_bits().hash(&mut hasher);
                }
            }
        }
    }
    if let Some(skin) = &apex.skin {
        skin.points.len().hash(&mut hasher);
        for point in &skin.points {
            for value in point.to_array() {
                value.to_bits().hash(&mut hasher);
            }
        }
        skin.bone.hash(&mut hasher);
        for weight in &skin.weight {
            weight.to_bits().hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn sample_keys(keys: &[ApexKey], frame: f32) -> glam::Vec3 {
    if keys.is_empty() {
        return glam::Vec3::ZERO;
    }
    if frame <= keys[0].frame {
        return keys[0].rotation;
    }
    if frame >= keys[keys.len() - 1].frame {
        return keys[keys.len() - 1].rotation;
    }
    for window in keys.windows(2) {
        let a = &window[0];
        let b = &window[1];
        if frame >= a.frame && frame <= b.frame {
            let span = (b.frame - a.frame).max(1e-6);
            let t = ((frame - a.frame) / span).clamp(0.0, 1.0);
            return a.rotation + (b.rotation - a.rotation) * t;
        }
    }
    keys[keys.len() - 1].rotation
}

pub fn apex_deform(state: &ApexState, frame: f32) -> Option<crate::geometry::Geometry> {
    let skin = state.skin.as_ref()?;
    if skin.points.is_empty() {
        return None;
    }
    let posed = state.world_matrices(frame);
    let bind = {
        let mut saved = state.clone();
        saved.active_clip = None;
        for joint in &mut saved.joints {
            joint.local_r = glam::Vec3::ZERO;
        }
        saved.world_matrices(frame)
    };
    let mut inv_bind = vec![glam::Mat4::IDENTITY; bind.len()];
    for (index, matrix) in bind.iter().enumerate() {
        inv_bind[index] = matrix.inverse();
    }
    let mut geometry = crate::geometry::Geometry::new();
    geometry.positions = skin
        .points
        .iter()
        .enumerate()
        .map(|(point_index, point)| {
            let bone = skin.bone.get(point_index).copied().unwrap_or(0);
            let weight = skin.weight.get(point_index).copied().unwrap_or(1.0);
            if bone >= posed.len() {
                return *point;
            }
            let deformed = posed[bone] * inv_bind[bone] * point.extend(1.0);
            point.lerp(deformed.truncate(), weight.clamp(0.0, 1.0))
        })
        .collect();
    Some(geometry)
}
#[derive(Clone)]
pub struct Graph {
    pub g: StableDiGraph<Node, u32>,
    pub display: Option<NodeId>,
    pub active_camera: Option<NodeId>,
    pub apex: ApexState,
    pub notes: Vec<NetworkNote>,
    pub boxes: Vec<NetworkBox>,
    pub bookmarks: Vec<NetworkBookmark>,
    /// Named bundles of nodes. Membership is evaluated from the bundle's
    /// pattern and explicit node titles, so it follows graph edits.
    pub bundles: Vec<NodeBundle>,
    /// User presets saved with the scene.
    pub presets: Vec<crate::recipes::NodePreset>,
    /// User recipes saved with the scene.
    pub recipes: Vec<crate::recipes::Recipe>,
    selection: Vec<NodeId>,
    selection_saved: bool,
    cache: HashMap<NodeId, CacheEntry>,
    frame: f32,
    /// The playbar range used by Python's `hou.playbar()`.
    pub playback: Playback,
    /// Workspace layout saved with the scene, when the app provides one.
    layout: Option<SceneLayout>,
    /// Camera lens and motion blur defaults saved with the scene.
    pub render: SceneRenderSettings,
    /// Network path of this graph when it is a subnet (empty means `/obj`).
    /// CHOP exports with a qualified `/obj/object.parameter` target match this
    /// path so two objects with the same child title cannot collide.
    object_path: String,
    /// Bumped whenever anything that can change the evaluation result changes.
    epoch: u64,
    /// Top-level display evaluation reuse: one result per unchanged graph/frame.
    memo: Option<EvaluateMemo>,
    /// Diagnostic counters: full display evaluations that ran and memo hits.
    pub evaluate_runs: u64,
    pub evaluate_hits: u64,
    /// Operator runs (cache misses) in the last evaluate() call, and how many
    /// of them belong to each node. A repeated cook with unchanged inputs and
    /// parameters runs no operator, so both stay at zero.
    pub last_rebuilds: usize,
    pub frame_rebuilds: HashMap<NodeId, u64>,
    /// Total operator runs per node since the graph was created.
    pub node_rebuilds: HashMap<NodeId, u64>,
    /// Memory Cache node entries: (node, target frame) -> geometry. Cleared
    /// on any graph edit so a changed upstream is never served stale.
    frame_cache: HashMap<(NodeId, i32), Arc<Geometry>>,
    /// Partial state of For-Each and block loops that run in batches.
    loop_states: HashMap<u64, crate::loops::LoopState>,
    /// True when the last branch evaluation paused inside an incremental loop.
    loop_pending_now: bool,
    /// Last complete geometry shown while an incremental loop is pending.
    last_complete: Option<Arc<Geometry>>,
    /// When true, loops run at most `loop_budget` iterations per evaluate().
    pub incremental_loops: bool,
    /// Iterations one incremental loop runs per evaluate() call.
    pub loop_budget: usize,
    /// Object Merge nodes currently resolving, to catch reference cycles.
    resolving: Vec<NodeId>,
}

#[derive(Clone)]
struct EvaluateMemo {
    key: EvaluateKey,
    result: Option<Arc<Geometry>>,
}

fn python_param_to_value(
    value: &crate::python::ParamValue,
    default: &nodes::Value,
) -> Option<nodes::Value> {
    use crate::python::ParamValue;
    use nodes::Value;
    match default {
        Value::Float(_) => match value {
            ParamValue::Float(value) => Some(Value::Float(*value as f32)),
            ParamValue::Int(value) => Some(Value::Float(*value as f32)),
            ParamValue::Bool(value) => Some(Value::Float(if *value { 1.0 } else { 0.0 })),
            _ => None,
        },
        Value::Int(_) => match value {
            ParamValue::Int(value) => Some(Value::Int(
                (*value).clamp(i32::MIN as i64, i32::MAX as i64) as i32,
            )),
            ParamValue::Float(value) => Some(Value::Int(value.round() as i32)),
            ParamValue::Bool(value) => Some(Value::Int(*value as i32)),
            _ => None,
        },
        Value::Bool(_) => match value {
            ParamValue::Bool(value) => Some(Value::Bool(*value)),
            ParamValue::Int(value) => Some(Value::Bool(*value != 0)),
            ParamValue::Float(value) => Some(Value::Bool(*value != 0.0)),
            _ => None,
        },
        Value::Enum(_) => match value {
            ParamValue::Int(value) => Some(Value::Enum((*value).max(0) as usize)),
            ParamValue::Float(value) => Some(Value::Enum(value.max(0.0).round() as usize)),
            ParamValue::Bool(value) => Some(Value::Enum(*value as usize)),
            _ => None,
        },
        Value::Text(_) => match value {
            ParamValue::Text(value) => Some(Value::Text(value.clone())),
            _ => None,
        },
        Value::Vec3(_) => match value {
            ParamValue::Vec3(value) => Some(Value::Vec3(glam::Vec3::from_array(*value))),
            _ => None,
        },
        Value::Color(_) => match value {
            ParamValue::Vec3(value) => Some(Value::Color(glam::Vec3::from_array(*value))),
            _ => None,
        },
        Value::Ramp(_) => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct EvaluateKey {
    epoch: u64,
    frame: u32,
    display: Option<NodeId>,
    apex: u64,
}

/// Find a node for a CHOP export target. A non-empty `path` scopes the search
/// to that network path: `/obj` is the top level, `/obj/group` is the subnet
/// inside the node titled `group`. A relative path such as `group` is taken
/// from `/obj`. An empty path matches any node with that title, searching
/// subnets too.
fn chop_find_node(graph: &Graph, prefix: &str, path: &str, title: &str) -> Option<NodeId> {
    let prefix = if prefix.is_empty() {
        "/obj"
    } else {
        prefix.trim_end_matches('/')
    };
    let path = path.trim().trim_end_matches('/');
    if !path.is_empty() && !path.starts_with('/') {
        return chop_find_node(graph, prefix, &format!("/obj/{path}"), title);
    }
    if path.is_empty() || path.eq_ignore_ascii_case(prefix) {
        return graph.g.node_indices().find(|id| {
            graph
                .g
                .node_weight(*id)
                .is_some_and(|node| node.title.eq_ignore_ascii_case(title))
        });
    }
    for id in graph.g.node_indices() {
        let Some(node) = graph.g.node_weight(id) else {
            continue;
        };
        let Some(child) = node.subnet.as_deref() else {
            continue;
        };
        let child_prefix = format!("{prefix}/{}", node.title);
        let head = path.get(..child_prefix.len());
        let inside = path.eq_ignore_ascii_case(&child_prefix)
            || (head.is_some_and(|head| head.eq_ignore_ascii_case(&child_prefix))
                && path.as_bytes().get(child_prefix.len()) == Some(&b'/'));
        if inside && let Some(found) = chop_find_node(child, &child_prefix, path, title) {
            return Some(found);
        }
    }
    None
}

impl Default for Graph {
    fn default() -> Self {
        Self::new()
    }
}

impl Graph {
    pub fn new() -> Self {
        Self {
            g: StableDiGraph::new(),
            display: None,
            active_camera: None,
            apex: ApexState::default(),
            notes: Vec::new(),
            boxes: Vec::new(),
            bookmarks: Vec::new(),
            bundles: Vec::new(),
            presets: Vec::new(),
            recipes: Vec::new(),
            selection: Vec::new(),
            selection_saved: false,
            cache: HashMap::new(),
            frame: 1.0,
            playback: Playback::default(),
            layout: None,
            render: SceneRenderSettings::default(),
            object_path: String::new(),
            epoch: 0,
            memo: None,
            evaluate_runs: 0,
            evaluate_hits: 0,
            last_rebuilds: 0,
            frame_rebuilds: HashMap::new(),
            node_rebuilds: HashMap::new(),
            frame_cache: HashMap::new(),
            loop_states: HashMap::new(),
            loop_pending_now: false,
            last_complete: None,
            incremental_loops: false,
            loop_budget: 8,
            resolving: Vec::new(),
        }
    }

    /// Add or replace a bundle (same name replaces in place).
    pub fn set_bundle(&mut self, name: &str, pattern: &str, nodes: Vec<String>) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        let bundle = NodeBundle {
            name: name.to_string(),
            pattern: pattern.trim().to_string(),
            nodes: nodes
                .into_iter()
                .map(|node| bundle_title(&node).to_string())
                .filter(|node| !node.is_empty())
                .collect(),
        };
        if let Some(existing) = self.bundles.iter_mut().find(|item| item.name == name) {
            *existing = bundle;
        } else {
            self.bundles.push(bundle);
        }
        true
    }

    /// Add a pattern bundle; an existing bundle with the same name is replaced.
    pub fn add_bundle(&mut self, name: &str, pattern: &str) -> bool {
        self.set_bundle(name, pattern, Vec::new())
    }

    pub fn remove_bundle(&mut self, name: &str) -> bool {
        let before = self.bundles.len();
        self.bundles.retain(|bundle| bundle.name != name.trim());
        self.bundles.len() != before
    }

    pub fn bundle(&self, name: &str) -> Option<&NodeBundle> {
        self.bundles
            .iter()
            .find(|bundle| bundle.name == name.trim())
    }

    pub fn bundle_names(&self) -> Vec<String> {
        self.bundles
            .iter()
            .map(|bundle| bundle.name.clone())
            .collect()
    }

    /// Nodes selected by a bundle, in graph order. Unknown bundle names give
    /// an empty list.
    pub fn bundle_members(&self, name: &str) -> Vec<NodeId> {
        let Some(bundle) = self.bundle(name) else {
            return Vec::new();
        };
        let explicit: HashSet<&str> = bundle.nodes.iter().map(|node| bundle_title(node)).collect();
        self.nodes()
            .into_iter()
            .filter(|id| {
                self.g.node_weight(*id).is_some_and(|node| {
                    explicit.contains(node.title.as_str())
                        || bundle_pattern_matches(&bundle.pattern, &node.title, node.kind)
                })
            })
            .collect()
    }

    /// Member node titles of a bundle, in graph order.
    pub fn bundle_member_titles(&self, name: &str) -> Vec<String> {
        self.bundle_members(name)
            .into_iter()
            .filter_map(|id| self.g.node_weight(id).map(|node| node.title.clone()))
            .collect()
    }

    pub fn node_in_bundle(&self, node: NodeId, name: &str) -> bool {
        self.bundle_members(name).contains(&node)
    }

    /// Names of every bundle that contains `node`.
    pub fn node_bundles(&self, node: NodeId) -> Vec<String> {
        self.bundles
            .iter()
            .filter(|bundle| self.bundle_members(&bundle.name).contains(&node))
            .map(|bundle| bundle.name.clone())
            .collect()
    }

    /// Record the primary selection as the saved selection state.
    pub fn select(&mut self, selected: Option<NodeId>) {
        self.selection.clear();
        if let Some(id) = selected
            && self.g.node_weight(id).is_some()
        {
            self.selection.push(id);
        }
        self.selection_saved = true;
    }

    /// Record a multi-node selection (the first node is the primary).
    pub fn set_selection(&mut self, nodes: &[NodeId]) {
        self.selection.clear();
        for id in nodes {
            if self.g.node_weight(*id).is_some() && !self.selection.contains(id) {
                self.selection.push(*id);
            }
        }
        self.selection_saved = true;
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
        self.selection_saved = true;
    }

    pub fn selection(&self) -> &[NodeId] {
        &self.selection
    }

    pub fn selected(&self) -> Option<NodeId> {
        self.selection.first().copied()
    }

    /// True when a scene load or `select`/`set_selection` recorded selection
    /// state, including an intentional empty selection.
    pub fn has_selection_state(&self) -> bool {
        self.selection_saved
    }

    /// The workspace layout stored in the scene file, if any.
    pub fn layout(&self) -> Option<&SceneLayout> {
        self.layout.as_ref()
    }

    pub fn set_layout(&mut self, layout: Option<SceneLayout>) {
        self.layout = layout;
    }

    /// Revision of the whole graph's evaluation inputs. Reused scene
    /// geometry is keyed by this, so any edit invalidates it.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    fn bump_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        // Memory caches and paused loops belong to the old state: any edit
        // drops them so the next cook starts from the new graph.
        self.frame_cache.clear();
        self.loop_states.clear();
        self.loop_pending_now = false;
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.g.node_weight(id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        if self.g.node_weight(id).is_none() {
            return None;
        }
        // Direct edits through this handle (anim, spare, expression…) can
        // change evaluation without an explicit `touch`, so invalidate the
        // whole-graph memo here as well.
        self.bump_epoch();
        self.g.node_weight_mut(id)
    }

    /// Serialise the child network of a Subnet or For-Each as a reusable asset.
    /// The asset is the same scene document without playback, so a saved subnet
    /// keeps its nodes, edges, nested subnets and annotations.
    pub fn export_subnet_asset(&self, id: NodeId) -> Result<String, String> {
        let node = self
            .node(id)
            .ok_or_else(|| "Select a Subnet to save it as an asset".to_string())?;
        if node.kind != NodeKind::Subnet {
            return Err(format!(
                "{} is a {}; only a Subnet saves as an asset",
                node.title,
                node.kind.label()
            ));
        }
        let subnet = node
            .subnet
            .as_ref()
            .ok_or_else(|| format!("{} has no child network", node.title))?;
        let asset = SubnetAsset {
            app: "stream".to_string(),
            version: SCENE_VERSION,
            hda: node.hda.clone(),
            hda_values: node.hda_values.clone(),
            subnet: subnet.scene_body(),
        };
        serde_json::to_string_pretty(&asset).map_err(|error| error.to_string())
    }

    /// Add a Subnet node that runs a network saved by `export_subnet_asset`.
    pub fn import_subnet_asset(
        &mut self,
        text: &str,
        title: &str,
        pos: [f32; 2],
    ) -> Result<NodeId, String> {
        let asset: SubnetAsset = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if asset.app != "stream" {
            return Err(format!("Not a Stream asset (found app {:?})", asset.app));
        }
        if asset.version != SCENE_VERSION {
            return Err(format!(
                "Unsupported asset version {}; this build reads version {}",
                asset.version, SCENE_VERSION
            ));
        }
        let mut child = Graph::from_body(asset.subnet);
        child.set_frame(self.frame);
        let unique = self.unique_title(title);
        let id = self.add_node(NodeKind::Subnet, pos);
        let hda_values = asset
            .hda
            .as_ref()
            .map(|interface| interface.coerce(asset.hda_values.clone()))
            .unwrap_or_default();
        let node = self.node_mut(id).expect("the new subnet exists");
        node.title = unique;
        node.subnet = Some(Box::new(child));
        node.hda = asset.hda;
        node.hda_values = hda_values;
        self.touch(id);
        Ok(id)
    }

    pub fn nodes(&self) -> Vec<NodeId> {
        self.g.node_indices().collect()
    }

    /// Keep the playbar range in step with the application timeline.
    pub fn set_playback(&mut self, playback: Playback) {
        self.playback = playback;
        let indices: Vec<NodeIndex> = self.g.node_indices().collect();
        for index in indices {
            if let Some(child) = self
                .g
                .node_weight_mut(index)
                .and_then(|node| node.subnet.as_deref_mut())
            {
                child.set_playback(playback);
            }
        }
    }

    pub fn set_frame(&mut self, frame: f32) {
        if self.frame.to_bits() != frame.to_bits() {
            self.frame = frame;
            // Scrubbing keeps stored Cache frames: they exist so the same
            // geometry can be read at another frame. Paused loops restart.
            self.epoch = self.epoch.wrapping_add(1);
            self.loop_states.clear();
            self.loop_pending_now = false;
        }
    }

    /// True when a non-camera, non-light node has keyframes.
    pub fn has_animated_geometry(&self) -> bool {
        self.g.node_weights().any(|node| {
            !node.anim.is_empty()
                && !matches!(
                    node.kind,
                    NodeKind::Camera | NodeKind::ObjCam | NodeKind::Light | NodeKind::ObjLight
                )
        })
    }

    /// Evaluate the graph at a sub-frame time, then restore the current frame.
    pub fn evaluate_at(&mut self, frame: f32) -> Option<Arc<Geometry>> {
        let saved = self.frame;
        self.set_frame(frame);
        let result = self.evaluate();
        self.set_frame(saved);
        result
    }

    pub fn set_display(&mut self, id: Option<NodeId>) {
        if self.display != id {
            self.display = id;
            self.bump_epoch();
        }
    }

    pub fn add_node(&mut self, kind: NodeKind, pos: [f32; 2]) -> NodeId {
        let mut node = Node::new(kind, pos);
        node.title = self.unique_title(kind.label());
        let id = self.g.add_node(node);
        self.bump_epoch();
        if self.display.is_none() && !kind.is_scene_object() {
            self.display = Some(id);
        }
        id
    }

    pub fn add_node_with(
        &mut self,
        title: String,
        kind: NodeKind,
        params: Values,
        anim: Anim,
        pos: [f32; 2],
    ) -> NodeId {
        let mut node = Node::new(kind, pos);
        node.title = self.unique_title(&title);
        node.params = params;
        node.anim = anim;
        let id = self.g.add_node(node);
        self.bump_epoch();
        if self.display.is_none() && !kind.is_scene_object() {
            self.display = Some(id);
        }
        id
    }

    /// Add a SOP from a shelf entry, viewport tool, palette or shelf drop. The new node
    /// continues the chain from `selected`, applies an optional preset (the
    /// Light type today), and becomes the selected node and, for geometry,
    /// the display node. Camera and Light remain scene objects.
    pub fn insert_sop(
        &mut self,
        selected: &mut Option<NodeId>,
        kind: NodeKind,
        title: Option<&str>,
        preset: Option<usize>,
        pos: [f32; 2],
    ) -> NodeId {
        let id = if let Some(title) = title {
            self.add_node_with(
                title.to_string(),
                kind,
                nodes::defaults(kind),
                Anim::new(),
                pos,
            )
        } else {
            self.add_node(kind, pos)
        };
        if let Some(previous) = *selected
            && previous != id
            && self.node(id).is_some_and(|node| node.max_inputs() > 0)
        {
            self.connect(previous, id, 0);
        }
        if kind == NodeKind::Light {
            let last = nodes::def(kind)
                .params
                .first()
                .map_or(0, |param| param.options.len().saturating_sub(1));
            let preset = preset.unwrap_or_default().min(last);
            if let Some(node) = self.node_mut(id) {
                node.params.0[0] = Value::Enum(preset);
            }
            self.touch(id);
        }
        if !kind.is_scene_object() {
            self.set_display(Some(id));
        }
        *selected = Some(id);
        id
    }

    /// Add a node for an installed add-on operator. The node carries a
    /// snapshot of the operator definition and starts with the template
    /// defaults; the asset's Contents network is not cooked, so the node
    /// passes its first input through.
    pub fn add_addon_node(
        &mut self,
        asset_id: &str,
        asset_name: &str,
        operator: &crate::addons::AddonOperator,
        pos: [f32; 2],
    ) -> NodeId {
        let mut node = Node::new(NodeKind::Addon, pos);
        node.title = self.unique_title(&operator.label);
        node.params = crate::addons::defaults(&operator.params);
        node.addon = Some(crate::addons::AddonNode {
            asset_id: asset_id.to_string(),
            asset_name: asset_name.to_string(),
            operator: operator.clone(),
        });
        let id = self.g.add_node(node);
        self.bump_epoch();
        if self.display.is_none() {
            self.display = Some(id);
        }
        // PythonModule, OnCreated and the handler reports for this new node.
        self.run_addon_created(id);
        id
    }

    /// Return a title that no node uses yet: `Box`, `Box1`, `Box2`, …
    pub fn unique_title(&self, base: &str) -> String {
        let mut count = 0;
        loop {
            let title = if count == 0 {
                base.to_string()
            } else {
                format!("{base}{count}")
            };
            let taken = self.g.node_weights().any(|node| node.title == title);
            if !taken {
                return title;
            }
            count += 1;
        }
    }

    /// Copy a node next to itself: its child network, digital asset interface
    /// and promoted values come along with its parameters and animation.
    pub fn duplicate_node(&mut self, id: NodeId) -> Option<NodeId> {
        let node = self.g.node_weight(id)?.clone();
        let title = self.unique_title(&node.title);
        let pos = [node.pos[0] + 34.0, node.pos[1] + 28.0];
        let mut copy = node;
        copy.title = title;
        copy.pos = pos;
        let id = self.g.add_node(copy);
        self.bump_epoch();
        Some(id)
    }

    pub fn remove_node(&mut self, id: NodeId) -> bool {
        if self.g.node_weight(id).is_none() {
            return false;
        }
        let removed_title = self.g.node_weight(id).map(|node| node.title.clone());
        self.g.remove_node(id);
        self.selection.retain(|selected| *selected != id);
        if let Some(title) = removed_title {
            for bundle in &mut self.bundles {
                bundle.nodes.retain(|name| bundle_title(name) != title);
            }
        }
        self.cache.remove(&id);
        self.bump_epoch();
        if self.display == Some(id) {
            self.display = self.g.node_indices().next();
        }
        if self.active_camera == Some(id) {
            self.active_camera = None;
        }
        true
    }

    /// The upstream node feeding `slot`, if any.
    pub fn input(&self, dest: NodeId, slot: u32) -> Option<NodeId> {
        self.g
            .edges_directed(dest, Direction::Incoming)
            .find(|edge| *edge.weight() == slot)
            .map(|edge| edge.source())
    }

    /// The VEX Surface material feeding the display node, if one is wired in
    /// upstream. Old graph materials and scenes with no material return `None`.
    pub fn active_vex_material(&self, frame: f32) -> Option<crate::shader::SurfaceShader> {
        let root = self.display?;
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(node) = self.node(id) else {
                continue;
            };
            if node.kind == NodeKind::MatNetwork {
                let values = node.resolved(frame);
                if values.iv(crate::shader::P_TYPE) == 1 {
                    return Some(crate::shader::compile_material(&values).0);
                }
            }
            for edge in self.g.edges_directed(id, Direction::Incoming) {
                stack.push(edge.source());
            }
        }
        None
    }

    /// The active material feeding the display node, whatever its type: a
    /// shading graph, a VEX Surface or a VOP Network compiled to surface VEX.
    pub fn active_material(&self, frame: f32) -> Option<crate::shader::SurfaceShader> {
        let root = self.display?;
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(node) = self.node(id) else {
                continue;
            };
            if node.kind == NodeKind::MatNetwork {
                let values = node.resolved(frame);
                return Some(crate::shader::compile_material(&values).0);
            }
            for edge in self.g.edges_directed(id, Direction::Incoming) {
                stack.push(edge.source());
            }
        }
        None
    }

    /// The MatNetwork parameter list feeding the display node, resolved at
    /// `frame`; used by material export.
    pub fn active_material_values(&self, frame: f32) -> Option<crate::nodes::Values> {
        let root = self.display?;
        let mut stack = vec![root];
        let mut seen = HashSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(node) = self.node(id) else {
                continue;
            };
            if node.kind == NodeKind::MatNetwork {
                return Some(node.resolved(frame));
            }
            for edge in self.g.edges_directed(id, Direction::Incoming) {
                stack.push(edge.source());
            }
        }
        // Materials are scene objects: a MatNetwork that is not wired to the
        // geometry still counts as the scene material (for example for UV Bake).
        for id in self.g.node_indices() {
            if let Some(node) = self.g.node_weight(id)
                && node.kind == NodeKind::MatNetwork
            {
                return Some(node.resolved(frame));
            }
        }
        None
    }

    /// The Light and Light Object nodes of the scene, resolved for `frame`.
    /// No fallback rig is added; callers use this when they need to know
    /// whether the scene has real lights.
    pub fn scene_lights(&self, frame: f32) -> Vec<crate::nodes::LightData> {
        self.nodes()
            .into_iter()
            .filter_map(|id| {
                self.node(id).and_then(|node| {
                    if node.kind == NodeKind::Light {
                        Some(crate::nodes::light_data(&node.resolved(frame)))
                    } else if node.kind == NodeKind::ObjLight {
                        Some(crate::nodes::obj_light_data(&node.resolved(frame)))
                    } else {
                        None
                    }
                })
            })
            .take(4)
            .collect()
    }

    /// True when adding `source -> dest` would create a cycle (including
    /// self connections).
    pub fn would_cycle(&self, source: NodeId, dest: NodeId) -> bool {
        if source == dest {
            return true;
        }
        if !self.g.contains_node(source) || !self.g.contains_node(dest) {
            return true;
        }
        let mut stack = vec![dest];
        let mut seen = HashSet::new();
        while let Some(current) = stack.pop() {
            if !seen.insert(current) {
                continue;
            }
            if current == source {
                return true;
            }
            for edge in self.g.edges_directed(current, Direction::Outgoing) {
                stack.push(edge.target());
            }
        }
        false
    }

    /// Connect `source` into the `slot` of `dest`, replacing any existing link
    /// on that slot.
    pub fn connect(&mut self, source: NodeId, dest: NodeId, slot: u32) -> bool {
        if self.would_cycle(source, dest) {
            return false;
        }
        let max_inputs = match self.node(dest) {
            Some(node) => node.max_inputs(),
            None => return false,
        };
        if slot as usize >= max_inputs {
            return false;
        }
        self.disconnect_slot(dest, slot);
        self.g.add_edge(source, dest, slot);
        self.cache.clear();
        self.touch(dest);
        true
    }

    pub fn disconnect_slot(&mut self, dest: NodeId, slot: u32) {
        let existing: Vec<_> = self
            .g
            .edges_directed(dest, Direction::Incoming)
            .filter(|edge| *edge.weight() == slot)
            .map(|edge| edge.id())
            .collect();
        for edge in existing {
            self.g.remove_edge(edge);
        }
        self.cache.clear();
        self.touch(dest);
    }

    /// Flip a node's bypass flag: a bypassed node hands its first input
    /// straight to the next node, like Houdini's yellow flag.
    pub fn toggle_bypass(&mut self, id: NodeId) -> bool {
        let Some(node) = self.g.node_weight_mut(id) else {
            return false;
        };
        node.bypass = !node.bypass;
        self.touch(id);
        true
    }

    /// Bump a node's revision and invalidate it plus every downstream node.
    pub fn touch(&mut self, id: NodeId) {
        self.bump_epoch();
        if let Some(node) = self.g.node_weight_mut(id) {
            node.revision = node.revision.wrapping_add(1);
        }
        let mut stack = vec![id];
        let mut seen = HashSet::new();
        while let Some(current) = stack.pop() {
            if !seen.insert(current) {
                continue;
            }
            self.cache.remove(&current);
            let downstream: Vec<NodeId> = self
                .g
                .edges_directed(current, Direction::Outgoing)
                .map(|edge| edge.target())
                .collect();
            stack.extend(downstream);
        }
    }

    /// Every node that `root` depends on, including `root`.
    fn dependencies(&self, root: NodeId) -> HashSet<NodeId> {
        let mut seen = HashSet::new();
        let mut stack = vec![root];
        while let Some(current) = stack.pop() {
            if !seen.insert(current) {
                continue;
            }
            for edge in self.g.edges_directed(current, Direction::Incoming) {
                stack.push(edge.source());
            }
        }
        seen
    }

    /// Kahn topological order over the dependency set of `root`.
    fn evaluation_order(&self, root: NodeId) -> Vec<NodeId> {
        let deps = self.dependencies(root);
        let mut indegree: HashMap<NodeId, usize> = deps.iter().map(|id| (*id, 0)).collect();
        for id in &deps {
            for edge in self.g.edges_directed(*id, Direction::Incoming) {
                if deps.contains(&edge.source()) {
                    *indegree.entry(*id).or_default() += 1;
                }
            }
        }
        let mut ready: Vec<NodeId> = indegree
            .iter()
            .filter(|(_, count)| **count == 0)
            .map(|(id, _)| *id)
            .collect();
        ready.sort_by_key(|id| id.index());

        let mut order = Vec::with_capacity(deps.len());
        while let Some(id) = ready.pop() {
            order.push(id);
            for edge in self.g.edges_directed(id, Direction::Outgoing) {
                let target = edge.target();
                if let Some(count) = indegree.get_mut(&target) {
                    if *count > 0 {
                        *count -= 1;
                        if *count == 0 {
                            ready.push(target);
                        }
                    }
                }
            }
        }
        order
    }

    fn signature(&self, id: NodeId, inputs: &[(u32, u64)]) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        id.index().hash(&mut hasher);
        if let Some(node) = self.g.node_weight(id) {
            node.revision.hash(&mut hasher);
            // Animated nodes, and simulations that follow the frame, depend on
            // the playhead directly. Their changed signature already propagates
            // to every downstream node, so static branches stay cached while
            // scrubbing the timeline.
            let follows_frame =
                nodes::follows_frame(node.kind) && !nodes::manual_time(node.kind, &node.params);
            // VEX snippets in Attribute Expression and Group Expression can
            // read @Frame, and a Switch in Expression mode follows the frame.
            let frame_sensitive = matches!(
                node.kind,
                NodeKind::AttributeExpression | NodeKind::GroupExpression
            ) || (node.kind == NodeKind::Switch && node.params.ev(2) == 1);
            if !node.anim.is_empty() || !node.expr.is_empty() || follows_frame || frame_sensitive {
                self.frame.to_bits().hash(&mut hasher);
            }
            // A node whose parameter is taken over by a CHOP export changes
            // with the frame and with every CHOP graph edit, even though the
            // CHOP network is not wired into it.
            if crate::chop::exports_affect(&self.object_path, &node.title) {
                self.frame.to_bits().hash(&mut hasher);
                self.epoch.hash(&mut hasher);
            }
            // A Subnet or For-Each can hold animated nodes and simulations,
            // so its result can change with the playhead even when the parent
            // node itself is static.
            if matches!(node.kind, NodeKind::Subnet | NodeKind::ForEach) {
                self.frame.to_bits().hash(&mut hasher);
            }
            // A Subnet or For-Each is a function of its whole child network,
            // and edits there never bump the parent node's revision.
            if let Some(child) = &node.subnet {
                child.g.node_count().hash(&mut hasher);
                child.g.edge_count().hash(&mut hasher);
                child.display.map(|id| id.index()).hash(&mut hasher);
                let mut revisions: Vec<u64> = child
                    .nodes()
                    .iter()
                    .filter_map(|id| child.node(*id).map(|node| node.revision))
                    .collect();
                revisions.sort_unstable();
                revisions.hash(&mut hasher);
            }
            // A File SOP is also a function of the asset on disk, so an
            // external edit invalidates exactly that node and its downstream.
            if node.kind == NodeKind::File {
                if let Some(Value::Text(path)) = node.params.0.first() {
                    if let Ok(metadata) = std::fs::metadata(path.trim()) {
                        metadata.len().hash(&mut hasher);
                        if let Ok(modified) = metadata.modified() {
                            if let Ok(age) = modified.duration_since(std::time::UNIX_EPOCH) {
                                age.as_nanos().hash(&mut hasher);
                            }
                        }
                    }
                }
            }
        }
        for (slot, signature) in inputs {
            slot.hash(&mut hasher);
            signature.hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Evaluate the display node's subtree, reusing cached `Arc<Geometry>` for
    /// every node whose signature is unchanged. The whole display result is
    /// memoized too: while the graph, frame and apex do not change, this skips
    /// the traversal and returns the same `Arc`.
    pub fn evaluate(&mut self) -> Option<Arc<Geometry>> {
        self.begin_rebuild_frame();
        let key = EvaluateKey {
            epoch: self.epoch,
            frame: self.frame.to_bits(),
            display: self.display,
            apex: apex_fingerprint(&self.apex),
        };
        self.loop_pending_now = false;
        if self.loop_states.is_empty() && self.memo.as_ref().is_some_and(|memo| memo.key == key) {
            self.evaluate_hits += 1;
            // Another network (a subnet or a preview cook) may have cooked
            // CHOP channels since the last full evaluation. Publish them
            // again so parameter expressions see the same values, but skip
            // the graph traversal and geometry evaluation.
            if let Some(root) = self.display
                && self.g.node_weight(root).is_some()
            {
                crate::chop::clear_exports();
                self.publish_chop_channels();
            }
            crate::rigging::publish_clips(&self.apex.clips);
            return self.memo.as_ref().and_then(|memo| memo.result.clone());
        }
        let mut result = self.evaluate_branch(self.display, None);
        if self.loop_pending_now {
            // Keep the last complete geometry on screen while an incremental
            // loop runs in batches; the next evaluate() resumes it.
            self.memo = None;
            return self.last_complete.clone();
        }
        if let Some(apex_geometry) = apex_deform(&self.apex, self.frame) {
            let mut combined = result
                .as_ref()
                .map(|geometry| (**geometry).clone())
                .unwrap_or_else(crate::geometry::Geometry::new);
            combined.append(&apex_geometry);
            result = Some(std::sync::Arc::new(combined));
        }
        self.evaluate_runs += 1;
        self.last_complete = result.clone();
        self.memo = Some(EvaluateMemo {
            key,
            result: result.clone(),
        });
        result
    }

    /// Reset the per-cook rebuild counters before one evaluation.
    fn begin_rebuild_frame(&mut self) {
        self.last_rebuilds = 0;
        self.frame_rebuilds.clear();
    }

    /// Operator runs in the last `evaluate()` call. Zero when nothing changed.
    pub fn rebuilds_this_frame(&self) -> usize {
        self.last_rebuilds
    }

    /// Operator runs for one node in the last `evaluate()` call.
    pub fn node_rebuilds_this_frame(&self, id: NodeId) -> u64 {
        self.frame_rebuilds.get(&id).copied().unwrap_or(0)
    }

    /// Total operator runs for one node since the graph was created.
    pub fn total_node_rebuilds(&self, id: NodeId) -> u64 {
        self.node_rebuilds.get(&id).copied().unwrap_or(0)
    }

    /// True while an incremental loop has batches left. The next `evaluate()`
    /// call resumes it; the app keeps repainting while this is true.
    pub fn loop_pending(&self) -> bool {
        self.loop_pending_now || !self.loop_states.is_empty()
    }

    /// Evaluate a single node's subtree, used by the inspector's info card.
    pub fn evaluate_node(&mut self, id: NodeId) -> Option<Arc<Geometry>> {
        self.begin_rebuild_frame();
        self.loop_pending_now = false;
        self.evaluate_branch(Some(id), None)
    }

    /// Evaluate this network with a parent subnet's input available to its
    /// Subnet Input nodes.
    pub fn evaluate_with_input(&mut self, input: Option<Arc<Geometry>>) -> Option<Arc<Geometry>> {
        self.begin_rebuild_frame();
        self.loop_pending_now = false;
        self.evaluate_branch(self.display, input)
    }

    pub fn subnet(&self, id: NodeId) -> Option<&Graph> {
        self.g
            .node_weight(id)
            .and_then(|node| node.subnet.as_deref())
    }

    pub fn subnet_mut(&mut self, id: NodeId) -> Option<&mut Graph> {
        if !self
            .g
            .node_weight(id)
            .is_some_and(|node| node.subnet.is_some())
        {
            return None;
        }
        // A Subnet node is a function of its child network, so editing the
        // child invalidates this graph's memo too.
        self.bump_epoch();
        self.g
            .node_weight_mut(id)
            .and_then(|node| node.subnet.as_deref_mut())
    }

    /// Object nodes whose Parent parameter names this node.
    pub fn obj_children(&self, id: NodeId) -> Vec<NodeId> {
        let Some(parent_name) = self.g.node_weight(id).map(|node| node.title.clone()) else {
            return Vec::new();
        };
        self.g
            .node_indices()
            .filter(|candidate| {
                if *candidate == id {
                    return false;
                }
                if let Some(node) = self.g.node_weight(*candidate) {
                    if !matches!(
                        node.kind,
                        NodeKind::ObjGeo
                            | NodeKind::ObjXform
                            | NodeKind::ObjMerge
                            | NodeKind::ObjInstance
                            | NodeKind::ObjNull
                            | NodeKind::ObjCam
                            | NodeKind::ObjLight
                    ) {
                        return false;
                    }
                    let values = node.resolved(self.frame);
                    values.string(0) == parent_name
                } else {
                    false
                }
            })
            .collect()
    }

    /// The node named by an object's Parent parameter, if any.
    pub fn obj_parent_id(&self, id: NodeId) -> Option<NodeId> {
        let node = self.g.node_weight(id)?;
        let values = node.resolved(self.frame);
        let name = values.string(0);
        if name.trim().is_empty() {
            return None;
        }
        self.g.node_indices().find(|candidate| {
            self.g
                .node_weight(*candidate)
                .map(|node| node.title == name)
                .unwrap_or(false)
        })
    }

    /// True when making `child`'s parent `parent` would create a cycle.
    pub fn obj_would_cycle(&self, child: NodeId, parent: NodeId) -> bool {
        if child == parent {
            return true;
        }
        let mut current = Some(parent);
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = current {
            if !seen.insert(id) {
                return true;
            }
            if id == child {
                return true;
            }
            current = self.obj_parent_id(id);
        }
        false
    }

    /// Set an object's Parent parameter. Refuses cycles and missing parents.
    pub fn set_obj_parent(&mut self, id: NodeId, parent_name: &str) -> Result<(), String> {
        let node = self.g.node_weight(id).ok_or("object not found")?;
        if !matches!(
            node.kind,
            NodeKind::ObjGeo
                | NodeKind::ObjXform
                | NodeKind::ObjMerge
                | NodeKind::ObjInstance
                | NodeKind::ObjNull
                | NodeKind::ObjCam
                | NodeKind::ObjLight
        ) {
            return Err("not an object node".to_string());
        }
        if !parent_name.trim().is_empty() {
            let parent_id = self
                .g
                .node_indices()
                .find(|candidate| {
                    self.g
                        .node_weight(*candidate)
                        .map(|node| node.title == parent_name)
                        .unwrap_or(false)
                })
                .ok_or_else(|| format!("no object named {parent_name}"))?;
            if self.obj_would_cycle(id, parent_id) {
                return Err("parenting would create a cycle".to_string());
            }
        }
        let node = self.g.node_weight_mut(id).ok_or("object vanished")?;
        // Parent is parameter 0.
        node.params.0[0] = Value::Text(parent_name.to_string());
        self.cache.clear();
        self.touch(id);
        Ok(())
    }

    fn evaluate_branch(
        &mut self,
        root: Option<NodeId>,
        external: Option<Arc<Geometry>>,
    ) -> Option<Arc<Geometry>> {
        let root = root?;
        if self.g.node_weight(root).is_none() {
            return None;
        }
        // A CHOP network publishes its channels before any node resolves a
        // parameter, so `ch("wave")` reads the sample at this frame whatever
        // the cook order is. A child network keeps the parent's channels.
        // The active MatNetwork values are published the same way so UV Bake
        // bakes the scene material in the viewport, CLI and Python alike.
        struct BakeMaterialScope;
        impl Drop for BakeMaterialScope {
            fn drop(&mut self) {
                crate::uv_bake::set_scene_material(None);
            }
        }
        let _bake_material = if external.is_none() {
            crate::chop::clear_exports();
            crate::uv_bake::set_scene_material(self.active_material_values(self.frame));
            Some(BakeMaterialScope)
        } else {
            None
        };
        let outer_bindings = if external.is_some() {
            Some(crate::chop::export_targets())
        } else {
            None
        };
        self.publish_chop_channels();
        // Scene clips are published like CHOP channels, so a Rig Pose or APEX
        // Rig node can play a clip stored in the scene at any frame.
        crate::rigging::publish_clips(&self.apex.clips);
        let order = self.evaluation_order(root);
        let result = self.evaluate_branch_order(root, external, &order);
        // Exports published by a nested network must not leak to its siblings.
        if let Some(outer) = outer_bindings {
            crate::chop::publish_bindings(&outer);
        }
        result
    }

    fn evaluate_branch_order(
        &mut self,
        root: NodeId,
        external: Option<Arc<Geometry>>,
        order: &[NodeId],
    ) -> Option<Arc<Geometry>> {
        let mut signatures: HashMap<NodeId, u64> = HashMap::new();
        let mut evaluated: HashMap<NodeId, Arc<Geometry>> = HashMap::new();

        // A Cache node that already holds this frame replaces its whole
        // upstream branch, so its ancestors do not cook at all.
        let mut hits: HashMap<NodeId, Arc<Geometry>> = HashMap::new();
        if external.is_none() {
            for &id in order {
                if let Some(node) = self.g.node_weight(id)
                    && node.kind == NodeKind::Cache
                    && !node.bypass
                    && let Some(geometry) =
                        self.cache_lookup(id, &node.resolved(self.frame), self.frame)
                {
                    hits.insert(id, geometry);
                }
            }
        }
        let order_set: HashSet<NodeId> = order.iter().copied().collect();
        let mut required: HashSet<NodeId> = HashSet::new();
        required.insert(root);
        for &id in order.iter().rev() {
            if !required.contains(&id) || hits.contains_key(&id) {
                continue;
            }
            let pass_through = self.g.node_weight(id).is_some_and(|node| {
                node.bypass
                    || (node.kind == NodeKind::BlockBegin && !node.resolved(self.frame).bv(7))
            });
            for edge in self.g.edges_directed(id, Direction::Incoming) {
                if pass_through && *edge.weight() != 0 {
                    continue;
                }
                if order_set.contains(&edge.source()) {
                    required.insert(edge.source());
                }
            }
        }

        for &id in order {
            if !required.contains(&id) {
                continue;
            }
            if let Some(hit) = hits.get(&id) {
                // A hit depends on the frame and the graph state, not on the
                // skipped inputs, so downstream signatures follow the hit.
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                id.index().hash(&mut hasher);
                "cache-hit".hash(&mut hasher);
                self.frame.to_bits().hash(&mut hasher);
                self.epoch.hash(&mut hasher);
                let hit_signature = hasher.finish();
                evaluated.insert(id, Arc::clone(hit));
                signatures.insert(id, hit_signature);
                continue;
            }
            let max_inputs = match self.g.node_weight(id) {
                Some(node) => node.max_inputs(),
                None => continue,
            };

            let mut input_signatures: Vec<(u32, u64)> = Vec::new();
            for edge in self.g.edges_directed(id, Direction::Incoming) {
                if let Some(signature) = signatures.get(&edge.source()) {
                    input_signatures.push((*edge.weight(), *signature));
                }
            }
            input_signatures.sort_unstable();

            let signature = self.signature(id, &input_signatures);
            // A network evaluated with a parent input cannot use its own cache:
            // Subnet Input results are not part of a node's signature.
            if external.is_none()
                && let Some(entry) = self.cache.get(&id)
                && entry.signature == signature
            {
                evaluated.insert(id, Arc::clone(&entry.geometry));
                signatures.insert(id, signature);
                continue;
            }

            let mut inputs: Vec<Option<Arc<Geometry>>> = vec![None; max_inputs];
            for edge in self.g.edges_directed(id, Direction::Incoming) {
                let slot = *edge.weight() as usize;
                if slot < inputs.len() {
                    inputs[slot] = evaluated.get(&edge.source()).cloned();
                }
            }

            let (kind, title, bypass) = match self.g.node_weight(id) {
                Some(node) => (Some(node.kind), node.title.clone(), node.bypass),
                None => continue,
            };
            crate::cook::begin(&title);
            struct CookScope;
            impl Drop for CookScope {
                fn drop(&mut self) {
                    crate::cook::end();
                }
            }
            let _cook_scope = CookScope;
            let geometry = if bypass {
                inputs.first().and_then(|input| input.clone())
            } else {
                self.last_rebuilds += 1;
                *self.frame_rebuilds.entry(id).or_default() += 1;
                *self.node_rebuilds.entry(id).or_default() += 1;
                match kind {
                    Some(NodeKind::SubnetInput) => external.clone(),
                    Some(NodeKind::Subnet) => self.evaluate_subnet(id, &inputs, signature),
                    Some(NodeKind::ForEach) => self.evaluate_foreach(id, &inputs, signature),
                    Some(NodeKind::AttributeFrameOffset) => {
                        self.evaluate_attribute_frame_offset(id, &mut inputs)
                    }
                    Some(NodeKind::TimeShift) => self.evaluate_time_shift(id, &mut inputs),
                    Some(NodeKind::ObjectMerge) => self.evaluate_object_merge(id, &inputs),
                    Some(NodeKind::Cache) => self.evaluate_cache_node(id, &inputs),
                    Some(
                        NodeKind::ObjGeo
                        | NodeKind::ObjXform
                        | NodeKind::ObjMerge
                        | NodeKind::ObjInstance
                        | NodeKind::ObjNull
                        | NodeKind::ObjCam
                        | NodeKind::ObjLight,
                    ) => self.evaluate_obj(id, &inputs),
                    _ => self.compute(id, &inputs),
                }
            };
            if self.loop_pending_now {
                return None;
            }
            let Some(mut geometry) = geometry else {
                continue;
            };
            // Stamp each source piece with a stable object id for the render
            // AOV. Downstream nodes that transform, merge or copy carry the
            // column along, so merged objects keep separate ids.
            if !geometry.attributes.floats.contains_key("object_id") {
                let object_id = self
                    .g
                    .node_indices()
                    .position(|node| node == id)
                    .unwrap_or(0) as f32
                    + 1.0;
                let geometry_mut = Arc::make_mut(&mut geometry);
                let points = geometry_mut.positions.len();
                geometry_mut
                    .attributes
                    .floats
                    .insert("object_id".to_string(), vec![object_id; points]);
            }
            if external.is_none() {
                self.cache.insert(
                    id,
                    CacheEntry {
                        signature,
                        geometry: Arc::clone(&geometry),
                    },
                );
            }
            evaluated.insert(id, geometry);
            signatures.insert(id, signature);
        }

        let mut result = evaluated.get(&root).cloned()?;
        self.stamp_light_links(&mut result);
        // Keep the stamped Arc in the memo so repeated evaluations reuse the
        // same pointer (the viewport uses pointer identity as its dirty flag).
        if let Some(slot) = evaluated.get_mut(&root) {
            *slot = Arc::clone(&result);
        }
        Some(result)
    }

    /// The Block Begin and Block End nodes of this network, when it holds a
    /// loop block.
    fn block_nodes(&self) -> Option<(NodeId, Option<NodeId>)> {
        let begin = self.g.node_indices().find(|id| {
            self.g
                .node_weight(*id)
                .is_some_and(|node| node.kind == NodeKind::BlockBegin)
        })?;
        let end = self.g.node_indices().find(|id| {
            self.g
                .node_weight(*id)
                .is_some_and(|node| node.kind == NodeKind::BlockEnd)
        });
        Some((begin, end))
    }

    /// Read a block pair into a loop description. Returns `None` when Block
    /// Begin is disabled, which makes the network behave like a plain Subnet.
    fn block_loop_spec(
        &self,
        begin: NodeId,
        end: Option<NodeId>,
        title: &str,
    ) -> Option<crate::loops::LoopSpec> {
        let values = self.g.node_weight(begin)?.resolved(self.frame);
        if !values.bv(7) {
            return None;
        }
        let gather = end
            .and_then(|id| self.g.node_weight(id))
            .map(|node| node.resolved(self.frame).ev(0))
            .unwrap_or(0);
        let block_type = values.ev(0).min(2);
        let mut metadata = values.string(6).to_string();
        if let Some(end_node) = end.and_then(|id| self.g.node_weight(id)) {
            let end_meta = end_node.resolved(self.frame).string(1).to_string();
            if !end_meta.trim().is_empty() {
                metadata = end_meta;
            }
        }
        let (mode, compiled) = match block_type {
            1 => (4, false),
            2 => (values.ev(1).min(3), true),
            _ => (values.ev(1).min(3), false),
        };
        Some(crate::loops::LoopSpec {
            title: title.to_string(),
            mode,
            group: values.string(4).to_string(),
            iterations: values.iv(2).max(1) as usize,
            start: values.iv(3).max(0) as usize,
            piece_attr: values.string(5).to_string(),
            metadata: metadata.to_string(),
            merge: gather == 0,
            compiled,
        })
    }

    /// Drive one loop for a child network: piece or iteration loops through
    /// `run_loop`, with incremental batching when the graph asks for it.
    fn drive_loop(
        &mut self,
        key: u64,
        signature: u64,
        spec: crate::loops::LoopSpec,
        input: Arc<Geometry>,
        child: &mut Graph,
    ) -> Option<Arc<Geometry>> {
        let incremental = self.incremental_loops;
        let budget = self.loop_budget;
        let total = spec.total(&input);
        let display = child.display;
        let mut compiled_order: Option<Vec<NodeId>> = None;
        let outcome = crate::loops::run_loop(
            &mut self.loop_states,
            key,
            signature,
            &spec.title,
            total,
            spec.merge,
            incremental,
            budget,
            |index, previous| {
                let display = display?;
                let mut piece = spec.iteration_input(index, &input, previous);
                crate::loops::stamp_metadata(
                    &mut piece,
                    &spec.metadata,
                    spec.start + index,
                    total,
                    &spec.piece_attr,
                );
                let result = if spec.compiled {
                    if compiled_order.is_none() {
                        // Compile blocks evaluate the order once and reuse it
                        // for every iteration.
                        compiled_order = Some(child.evaluation_order(display));
                    }
                    child.evaluate_branch_order(
                        display,
                        Some(Arc::new(piece)),
                        compiled_order.as_ref()?,
                    )
                } else {
                    child.evaluate_with_input(Some(Arc::new(piece)))
                }?;
                let mut result = (*result).clone();
                crate::loops::stamp_metadata(
                    &mut result,
                    &spec.metadata,
                    spec.start + index,
                    total,
                    &spec.piece_attr,
                );
                if spec.compiled && result.point_count() > 0 {
                    let all: Vec<u32> = (0..result.point_count() as u32).collect();
                    result
                        .attributes
                        .set_float("compiled", result.point_count(), &all, 1.0);
                }
                Some(result)
            },
        );
        match outcome {
            crate::loops::LoopOutcome::Done(geometry) => geometry,
            crate::loops::LoopOutcome::Pending => {
                self.loop_pending_now = true;
                None
            }
        }
    }

    /// Evaluate a Subnet node: a plain network with the promoted values
    /// applied, or a loop when its child holds an enabled Block Begin.
    fn evaluate_subnet(
        &mut self,
        id: NodeId,
        inputs: &[Option<Arc<Geometry>>],
        signature: u64,
    ) -> Option<Arc<Geometry>> {
        let first = inputs.first().and_then(|input| input.clone());
        let frame = self.frame;
        let (interface, hda_values, child, title) = {
            let node = self.g.node_weight(id)?;
            (
                node.hda.clone(),
                nodes::resolve(&node.hda_values, &node.anim, frame),
                node.subnet.as_deref().cloned(),
                node.title.clone(),
            )
        };
        let mut child = child?;
        child.set_frame(frame);
        {
            let parent = if self.object_path.is_empty() {
                "/obj".to_string()
            } else {
                self.object_path.clone()
            };
            child.object_path = format!("{parent}/{title}");
        }
        if let Some(interface) = interface.as_ref() {
            crate::hda::apply(interface, &hda_values, &mut child);
        }
        let spec = child
            .block_nodes()
            .and_then(|(begin, end)| child.block_loop_spec(begin, end, &title));
        let Some(spec) = spec else {
            return child.evaluate_with_input(first);
        };
        let Some(input) = first else {
            crate::cook::report_current(format!("{title}: input is not connected."));
            return Some(Arc::new(Geometry::new()));
        };
        self.drive_loop(id.index() as u64, signature, spec, input, &mut child)
    }

    /// Evaluate a For-Each node: its child network runs once per piece,
    /// iteration or feedback state, according to the For-Each parameters or an
    /// enabled block pair inside the child.
    fn evaluate_foreach(
        &mut self,
        id: NodeId,
        inputs: &[Option<Arc<Geometry>>],
        signature: u64,
    ) -> Option<Arc<Geometry>> {
        let first = inputs.first().and_then(|input| input.clone());
        let frame = self.frame;
        let (values, mut child, title) = match self.g.node_weight_mut(id) {
            Some(node) => (node.resolved(frame), node.subnet.take(), node.title.clone()),
            None => return None,
        };
        let output = match child.as_mut() {
            None => {
                crate::cook::report_current("For-Each: the node has no child network.");
                None
            }
            Some(child_graph) => {
                child_graph.set_frame(frame);
                match first {
                    None => {
                        crate::cook::report_current("For-Each: input is not connected.");
                        Some(Arc::new(Geometry::new()))
                    }
                    Some(input) => {
                        let spec = child_graph
                            .block_nodes()
                            .and_then(|(begin, end)| {
                                child_graph.block_loop_spec(begin, end, &title)
                            })
                            .unwrap_or_else(|| foreach_spec(&title, &values));
                        self.drive_loop(id.index() as u64, signature, spec, input, child_graph)
                    }
                }
            }
        };
        if let Some(child_graph) = child
            && let Some(node) = self.g.node_weight_mut(id)
        {
            node.subnet = Some(child_graph);
        }
        output
    }

    /// Time Shift: cook the upstream branch at another frame. The graph frame
    /// is swapped only for that nested branch, so every animated parameter and
    /// VEX expression upstream sees the shifted time.
    fn evaluate_time_shift(
        &mut self,
        id: NodeId,
        inputs: &mut [Option<Arc<Geometry>>],
    ) -> Option<Arc<Geometry>> {
        let frame = self.frame;
        let Some(values) = self.g.node_weight(id).map(|node| node.resolved(frame)) else {
            return None;
        };
        let source = self
            .g
            .edges_directed(id, Direction::Incoming)
            .filter(|edge| *edge.weight() == 0)
            .map(|edge| edge.source())
            .next();
        let Some(source) = source else {
            crate::cook::report_current("Time Shift: input is not connected.");
            return Some(Arc::new(Geometry::new()));
        };
        if inputs.first().and_then(|input| input.clone()).is_none() {
            crate::cook::report_current("Time Shift: input produced no geometry at this frame.");
            return Some(Arc::new(Geometry::new()));
        }
        let target = if values.ev(0) == 0 {
            frame as f64 + f64::from(values.f(1))
        } else {
            f64::from(values.f(2))
        };
        let target = if values.bv(3) {
            let start = f64::from(values.f(4));
            let end = f64::from(values.f(5));
            let (low, high) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            target.clamp(low, high)
        } else {
            target
        };
        if !target.is_finite() || target.abs() > 1_000_000.0 {
            crate::cook::report_current(format!(
                "Time Shift: target frame {target} is out of range."
            ));
            return Some(Arc::new(Geometry::new()));
        }
        let target = target as f32;
        let saved = self.frame;
        self.frame = target;
        let cooked = self.evaluate_branch(Some(source), None);
        self.frame = saved;
        if self.loop_pending_now {
            return None;
        }
        match cooked {
            Some(geometry) => Some(geometry),
            None => {
                crate::cook::report_current(format!("Time Shift: no geometry at frame {target}."));
                Some(Arc::new(Geometry::new()))
            }
        }
    }

    /// Attribute Frame Offset: cook the upstream input at
    /// `clamp(current + Offset, Start, End)` and copy the chosen attribute (or
    /// every attribute of the class) from that frame onto the current result.
    fn evaluate_attribute_frame_offset(
        &mut self,
        id: NodeId,
        inputs: &mut [Option<Arc<Geometry>>],
    ) -> Option<Arc<Geometry>> {
        use crate::sop_attr3::{P_FRAME_CLAMP, P_FRAME_END, P_FRAME_OFFSET, P_FRAME_START};
        let frame = self.frame;
        let Some(values) = self.g.node_weight(id).map(|node| node.resolved(frame)) else {
            return None;
        };
        let source = self
            .g
            .edges_directed(id, Direction::Incoming)
            .filter(|edge| *edge.weight() == 0)
            .map(|edge| edge.source())
            .next();
        let Some(source) = source else {
            crate::cook::report_current("Attribute Frame Offset: input is not connected.");
            return Some(Arc::new(Geometry::new()));
        };
        let Some(current) = inputs.first().and_then(|input| input.clone()) else {
            crate::cook::report_current(
                "Attribute Frame Offset: input produced no geometry at this frame.",
            );
            return Some(Arc::new(Geometry::new()));
        };
        let offset = f64::from(values.f(P_FRAME_OFFSET));
        let raw_target = f64::from(frame) + offset;
        let mut target = raw_target;
        if values.bv(P_FRAME_CLAMP) {
            let start = f64::from(values.f(P_FRAME_START));
            let end = f64::from(values.f(P_FRAME_END));
            let (low, high) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            target = target.clamp(low, high);
        }
        if !target.is_finite() || target.abs() > 1_000_000.0 {
            crate::cook::report_current(format!(
                "Attribute Frame Offset: target frame {target} is out of range."
            ));
            return Some(Arc::new(Geometry::new()));
        }
        let clamped = (target - raw_target).abs() > 1e-6;
        let source_frame = target as f32;
        let saved = self.frame;
        self.frame = source_frame;
        let cooked = self.evaluate_branch(Some(source), None);
        self.frame = saved;
        if self.loop_pending_now {
            return None;
        }
        let Some(upstream) = cooked else {
            crate::cook::report_current(format!(
                "Attribute Frame Offset: no geometry at frame {source_frame}."
            ));
            return Some(Arc::new(Geometry::new()));
        };
        let out = crate::sop_attr3::apply_frame_offset(
            &current,
            &upstream,
            &values,
            frame,
            source_frame,
            clamped,
        );
        Some(Arc::new(out))
    }

    /// Split an Object Merge path into its title pattern match in this
    /// network. Exact titles win over type labels so `Grid` names the node.
    fn match_nodes_in_graph(&self, pattern: &str, wildcard: bool) -> Vec<NodeId> {
        let needle = pattern.trim();
        if needle.is_empty() {
            return Vec::new();
        }
        let mut titles = Vec::new();
        let mut labels = Vec::new();
        for id in self.g.node_indices() {
            let Some(node) = self.g.node_weight(id) else {
                continue;
            };
            if node.kind == NodeKind::SubnetInput {
                continue;
            }
            if wildcard {
                if crate::attributes::wildcard_name(needle, &node.title) {
                    titles.push(id);
                }
            } else if node.title.eq_ignore_ascii_case(needle) {
                titles.push(id);
            } else if node.kind.label().eq_ignore_ascii_case(needle) {
                labels.push(id);
            }
        }
        if titles.is_empty() {
            titles = labels;
        }
        titles
    }

    /// Evaluate one referenced node as an Object Merge source, refusing
    /// self-references and reference cycles.
    fn evaluate_reference(&mut self, target: NodeId, errors: &mut Vec<String>) -> Option<Geometry> {
        let current = self.resolving.last().copied();
        if current == Some(target) {
            errors.push("a node cannot merge itself.".to_string());
            return None;
        }
        if let Some(current) = current
            && self.dependencies(target).contains(&current)
        {
            let title = self
                .node(target)
                .map(|node| node.title.clone())
                .unwrap_or_default();
            errors.push(format!("reference cycle through `{title}`."));
            return None;
        }
        let geometry = self.evaluate_branch(Some(target), None);
        if self.loop_pending_now {
            return None;
        }
        match geometry {
            Some(geometry) => Some((*geometry).clone()),
            None => {
                let title = self
                    .node(target)
                    .map(|node| node.title.clone())
                    .unwrap_or_default();
                errors.push(format!("`{title}` produced no geometry."));
                None
            }
        }
    }

    /// Resolve one Object Merge object token: a title or wildcard in this
    /// network, `/obj/<name>`, or a `subnet/node` path that descends into
    /// child networks.
    fn resolve_object_token(&mut self, token: &str, errors: &mut Vec<String>) -> Option<Geometry> {
        let mut segments = token.split('/').filter(|segment| !segment.is_empty());
        let first = segments.next()?.trim();
        if first == ".." || first == "." {
            errors.push(format!(
                "`{token}` uses a relative path; write a node title or /obj/<name>."
            ));
            return None;
        }
        let rest: Vec<&str> = segments.collect();
        let wildcard = first.contains('*') || first.contains('?');
        if wildcard && !rest.is_empty() {
            errors.push(format!(
                "`{token}` cannot use a wildcard before `{}`; name one subnet first.",
                rest[0]
            ));
            return None;
        }
        let targets = self.match_nodes_in_graph(first, wildcard);
        if targets.is_empty() {
            errors.push(format!("`{token}` was not found in this network."));
            return None;
        }
        if rest.is_empty() {
            let mut merged = Geometry::new();
            let mut any = false;
            for target in targets {
                if let Some(geometry) = self.evaluate_reference(target, errors) {
                    merged.append(&geometry);
                    any = true;
                }
            }
            return any.then_some(merged);
        }
        let Some(&top) = targets.first() else {
            return None;
        };
        let Some(mut current) = self
            .g
            .node_weight(top)
            .and_then(|node| node.subnet.as_deref().cloned())
        else {
            errors.push(format!(
                "`{first}` has no child network for `{}`.",
                rest.join("/")
            ));
            return None;
        };
        current.set_frame(self.frame);
        for (index, segment) in rest.iter().enumerate() {
            let last = index + 1 == rest.len();
            let found = current
                .match_nodes_in_graph(segment, segment.contains('*') || segment.contains('?'));
            let Some(&target) = found.first() else {
                errors.push(format!("`{segment}` was not found inside `{first}`."));
                return None;
            };
            if last {
                let label = current
                    .node(target)
                    .map(|node| node.title.clone())
                    .unwrap_or_default();
                return match current.evaluate_node(target) {
                    Some(geometry) => Some((*geometry).clone()),
                    None => {
                        errors.push(format!("`{label}` inside `{first}` produced no geometry."));
                        None
                    }
                };
            }
            match current
                .g
                .node_weight(target)
                .and_then(|node| node.subnet.as_deref().cloned())
            {
                Some(next) => {
                    current = next;
                    current.set_frame(self.frame);
                }
                None => {
                    errors.push(format!(
                        "`{segment}` inside `{first}` has no child network."
                    ));
                    return None;
                }
            }
        }
        None
    }

    /// Object Merge: combine the connected inputs and every referenced node.
    fn evaluate_object_merge(
        &mut self,
        id: NodeId,
        inputs: &[Option<Arc<Geometry>>],
    ) -> Option<Arc<Geometry>> {
        let frame = self.frame;
        let values = self.g.node_weight(id)?.resolved(frame);
        let mut parts: Vec<Geometry> = Vec::new();
        if values.bv(1) {
            for input in inputs.iter().flatten() {
                parts.push((**input).clone());
            }
        }
        let objects = values.string(0);
        let tokens: Vec<&str> = objects
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|token| !token.trim().is_empty())
            .collect();
        if tokens.is_empty() && parts.is_empty() {
            crate::cook::report_current("Object Merge: name an object or connect an input.");
            return Some(Arc::new(Geometry::new()));
        }
        let mut errors: Vec<String> = Vec::new();
        self.resolving.push(id);
        for raw in tokens {
            let token = raw.trim().trim_start_matches("op:").trim_start_matches('/');
            let token = token.strip_prefix("obj/").unwrap_or(token);
            if let Some(geometry) = self.resolve_object_token(token, &mut errors) {
                parts.push(geometry);
            }
        }
        self.resolving.pop();
        if self.loop_pending_now {
            return None;
        }
        if !errors.is_empty() {
            crate::cook::report_current(format!("Object Merge: {}", errors.join(" ")));
        }
        let mut out = if parts.is_empty() {
            Geometry::new()
        } else if parts.len() == 1 {
            parts.remove(0)
        } else {
            let refs: Vec<&Geometry> = parts.iter().collect();
            Geometry::merged(&refs)
        };
        if values.ev(2) == 1 {
            let offset = values.v(3);
            if offset != glam::Vec3::ZERO {
                for position in &mut out.positions {
                    *position += offset;
                }
            }
        }
        Some(Arc::new(out))
    }

    fn cache_settings(&self, values: &Values, frame: f32) -> (usize, String, usize, i32) {
        let storage = values.ev(0).min(1);
        let directory = values.string(1).trim().to_string();
        let mode = values.ev(2).min(2);
        let frame_param = values.iv(4);
        let target = if frame_param > 0 {
            frame_param
        } else {
            frame.round() as i32 + values.iv(3)
        };
        (storage, directory, mode, target)
    }

    /// A Cache node's stored frame, if this storage holds it and the mode
    /// allows reading.
    fn cache_lookup(&self, id: NodeId, values: &Values, frame: f32) -> Option<Arc<Geometry>> {
        let (storage, directory, mode, target) = self.cache_settings(values, frame);
        if mode == 1 {
            return None;
        }
        if storage == 0 {
            self.frame_cache.get(&(id, target)).cloned()
        } else {
            if cfg!(target_arch = "wasm32") {
                return None;
            }
            crate::cache::read_cached(&directory, target)
                .ok()
                .flatten()
                .map(Arc::new)
        }
    }

    /// Cache node that was not served from a hit: fill memory or disk storage.
    fn evaluate_cache_node(
        &mut self,
        id: NodeId,
        inputs: &[Option<Arc<Geometry>>],
    ) -> Option<Arc<Geometry>> {
        let frame = self.frame;
        let values = self.g.node_weight(id)?.resolved(frame);
        let (storage, directory, mode, target) = self.cache_settings(&values, frame);
        let Some(input) = inputs.first().and_then(|input| input.clone()) else {
            crate::cook::report_current("Cache: input is not connected.");
            return Some(Arc::new(Geometry::new()));
        };
        if storage == 0 {
            if mode == 2 {
                crate::cook::report_current(format!(
                    "Cache: frame {target} is not in the memory cache; use Read and Write to fill it."
                ));
                return Some(Arc::new(Geometry::new()));
            }
            self.frame_cache.insert((id, target), Arc::clone(&input));
            return Some(input);
        }
        if cfg!(target_arch = "wasm32") {
            crate::cook::report_current(
                "Cache: disk storage is not available in the browser; use Memory.",
            );
            return Some(input);
        }
        if mode == 1
            && let Ok(path) = crate::cache::cache_path(&directory, target)
            && path.exists()
        {
            let _ = std::fs::remove_file(&path);
        }
        match crate::cache::file_cache(&input, &directory, target, 0, mode != 2) {
            Ok(out) => Some(Arc::new(out)),
            Err(error) => {
                crate::cook::report_current(format!("Cache: {error}"));
                Some(input)
            }
        }
    }

    /// Bake one bit per scene light into the `light_link_mask` point column,
    /// so the CPU renderer, material renderer and viewport agree on which
    /// lights reach each source object. A light's Include and Exclude are node
    /// patterns matched against the source node title, `/obj/title` path and
    /// kind label.
    fn stamp_light_links(&self, geometry: &mut Arc<Geometry>) {
        let nodes = self.nodes();
        let links: Vec<(String, String)> = nodes
            .iter()
            .filter_map(|id| {
                let node = self.node(*id)?;
                if !matches!(node.kind, NodeKind::Light | NodeKind::ObjLight) {
                    return None;
                }
                let values = node.resolved(self.frame);
                let include = if node.kind == NodeKind::Light {
                    values.string(crate::nodes::LIGHT_P_INCLUDE)
                } else {
                    values.string(crate::nodes::OBJ_LIGHT_P_INCLUDE)
                };
                let exclude = if node.kind == NodeKind::Light {
                    values.string(crate::nodes::LIGHT_P_EXCLUDE)
                } else {
                    values.string(crate::nodes::OBJ_LIGHT_P_EXCLUDE)
                };
                Some((include.trim().to_string(), exclude.trim().to_string()))
            })
            .take(4)
            .collect();
        if links.is_empty() {
            return;
        }
        let points = geometry.positions.len();
        let mut masks = vec![15.0f32; points];
        if let Some(ids) = geometry.attributes.floats.get("object_id").cloned() {
            for (index, id) in ids.iter().enumerate().take(points) {
                if *id < 1.0 {
                    continue;
                }
                let Some(node_id) = nodes.get(id.round() as usize - 1) else {
                    continue;
                };
                let Some(node) = self.node(*node_id) else {
                    continue;
                };
                let mut mask = 0u32;
                for (light_index, (include, exclude)) in links.iter().enumerate() {
                    if crate::light::light_links_to(
                        include,
                        exclude,
                        &node.title,
                        node.kind.label(),
                    ) {
                        mask |= 1 << light_index;
                    }
                }
                masks[index] = mask as f32;
            }
        }
        if geometry
            .attributes
            .floats
            .get("light_link_mask")
            .is_some_and(|existing| existing == &masks)
        {
            return;
        }
        let geometry_mut = Arc::make_mut(geometry);
        geometry_mut
            .attributes
            .floats
            .insert("light_link_mask".to_string(), masks);
    }

    /// Cook every CHOP Network node in this network once, so its channels are
    /// available to a parameter expression. Parameter exports from every
    /// network are collected together before they are published, so one
    /// network without exports does not clear another network's bindings.
    fn publish_chop_channels(&self) {
        // Bindings already published belong to an enclosing network and stay
        // active while an inner network adds its own.
        let mut targets: Vec<crate::chop::ExportTarget> = crate::chop::export_targets();
        for node in self
            .g
            .node_weights()
            .filter(|node| node.kind == NodeKind::ChopNetwork)
        {
            let values = node.resolved(self.frame);
            let settings = crate::chop::Settings::from_values(&values);
            let Ok(graph) = crate::chop::Graph::parse(values.string(crate::chop::P_GRAPH)) else {
                continue;
            };
            let keys = |spec: &str| self.keyframe_channel(spec);
            match crate::chop::run(&graph, &settings, &keys) {
                Ok((channels, report)) => {
                    crate::chop::publish(&settings.name, settings.start, settings.fps, channels);
                    for target in &report.export_targets {
                        if let Err(error) = self.chop_export_target(&target.target_text()) {
                            crate::cook::report(
                                &node.title,
                                format!("CHOP Export `{}`: {error}", target.target_text()),
                            );
                        }
                    }
                    targets.extend(report.export_targets);
                }
                Err(error) => {
                    crate::cook::report(&node.title, format!("CHOP Network: {error}"));
                }
            }
        }
        crate::chop::publish_bindings(&targets);
    }

    /// Resolve a CHOP export target `node.parameter[.x|.y|.z]` or
    /// `/obj/object.parameter[.x|.y|.z]` (also `/obj/group/node.parameter`) to
    /// a node, parameter index and optional component. Errors name the missing
    /// node, parameter or component.
    pub fn chop_export_target(&self, target: &str) -> Result<(NodeId, usize, Option<u8>), String> {
        let Some((path, node_name, parameter, component)) =
            crate::chop::parse_export_target(target)
        else {
            return Err(format!(
                "export target needs `node.parameter` or `/obj/object.parameter`, got `{}`",
                target.trim()
            ));
        };
        let Some(id) = chop_find_node(self, "/obj", &path, &node_name) else {
            return Err(if path.is_empty() {
                format!("no node named {node_name}")
            } else {
                format!("no node named {node_name} under {path}")
            });
        };
        let kind = self
            .node(id)
            .map(|node| node.kind)
            .ok_or_else(|| format!("no node named {node_name}"))?;
        let def = crate::nodes::def(kind);
        let normalized: String = parameter
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .map(|ch| ch.to_ascii_lowercase())
            .collect();
        let index = parameter
            .parse::<usize>()
            .ok()
            .filter(|index| *index < def.params.len())
            .or_else(|| {
                def.params.iter().position(|param| {
                    param
                        .label
                        .chars()
                        .filter(|ch| ch.is_ascii_alphanumeric())
                        .map(|ch| ch.to_ascii_lowercase())
                        .collect::<String>()
                        == normalized
                })
            })
            .ok_or_else(|| {
                format!(
                    "{node_name} ({}) has no parameter named {parameter}",
                    def.label
                )
            })?;
        if let Some(side) = component {
            let vector = matches!(
                def.params[index].default,
                crate::nodes::Value::Vec3(_) | crate::nodes::Value::Color(_)
            );
            if !vector {
                return Err(format!(
                    "`{node_name}.{}` is not a vector parameter, so `{}` cannot pick a component",
                    def.params[index].label,
                    ["x", "y", "z"][side as usize]
                ));
            }
        }
        Ok((id, index, component))
    }

    /// Bake a CHOP Network output channel into keyframes on a target node
    /// parameter. Without a channel name the first output channel is used;
    /// without `.x/.y/.z` a vector parameter receives the curve on all three
    /// components. Returns `(keys, channels written)`.
    pub fn bake_chop_channel(
        &mut self,
        id: NodeId,
        channel: Option<&str>,
        target: &str,
        interp: crate::anim::Interpolation,
    ) -> Result<(usize, usize), String> {
        let (settings, channels, _) = self.chop_run_at(id, self.frame)?;
        let picked = match channel.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => channels
                .iter()
                .find(|item| item.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("the CHOP Network has no channel named {name}"))?,
            None => channels
                .first()
                .ok_or_else(|| "the CHOP Network has no output channel to bake".to_string())?,
        };
        let (node_id, index, component) = self.chop_export_target(target)?;
        let keys = crate::chop::bake_keys(picked, &settings, interp);
        if keys.is_empty() {
            return Err("the CHOP Network range has no frames to bake".to_string());
        }
        let vector = component.is_none()
            && self
                .node(node_id)
                .and_then(|node| node.params.0.get(index))
                .is_some_and(|value| {
                    matches!(
                        value,
                        crate::nodes::Value::Vec3(_) | crate::nodes::Value::Color(_)
                    )
                });
        let components: Vec<usize> = match component {
            Some(side) => vec![side as usize],
            None if vector => vec![0, 1, 2],
            None => vec![0],
        };
        let node = self
            .node_mut(node_id)
            .ok_or_else(|| "the target node was removed".to_string())?;
        for side in &components {
            node.anim.insert(
                crate::anim::channel(index, *side),
                crate::anim::Channel { keys: keys.clone() },
            );
        }
        let count = keys.len();
        self.touch(node_id);
        Ok((count, components.len()))
    }

    /// The id of a CHOP Network node, by title or as the first one when no
    /// name is given.
    pub fn chop_network(&self, name: Option<&str>) -> Option<NodeId> {
        let wanted = name.map(|name| name.trim().to_ascii_lowercase());
        self.g.node_indices().find(|id| {
            self.g.node_weight(*id).is_some_and(|node| {
                node.kind == NodeKind::ChopNetwork
                    && wanted.as_deref().is_none_or(|wanted| {
                        node.title.to_ascii_lowercase() == wanted
                            || node
                                .params
                                .string(crate::chop::P_NAME)
                                .eq_ignore_ascii_case(wanted)
                    })
            })
        })
    }

    /// Every CHOP Network node, in graph order.
    pub fn chop_networks(&self) -> Vec<NodeId> {
        self.g
            .node_indices()
            .filter(|id| {
                self.g
                    .node_weight(*id)
                    .is_some_and(|node| node.kind == NodeKind::ChopNetwork)
            })
            .collect()
    }

    /// Cook one CHOP Network at a frame and return its settings, channels
    /// and report without touching the published globals.
    pub fn chop_run_at(
        &self,
        id: NodeId,
        frame: f32,
    ) -> Result<
        (
            crate::chop::Settings,
            Vec<crate::chop::Channel>,
            crate::chop::Report,
        ),
        String,
    > {
        let node = self
            .g
            .node_weight(id)
            .filter(|node| node.kind == NodeKind::ChopNetwork)
            .ok_or_else(|| "CHOP Network node not found".to_string())?;
        let values = node.resolved(frame);
        let settings = crate::chop::Settings::from_values(&values);
        let graph = crate::chop::Graph::parse(values.string(crate::chop::P_GRAPH))?;
        let keys = |spec: &str| self.keyframe_channel(spec);
        let (channels, report) = crate::chop::run(&graph, &settings, &keys)?;
        Ok((settings, channels, report))
    }

    /// Snapshot every CHOP Network's channels for the scene JSON.
    pub fn chop_channels_map(&self) -> BTreeMap<String, crate::chop::SavedChannels> {
        let mut out = BTreeMap::new();
        for id in self.chop_networks() {
            let Some(node) = self.g.node_weight(id) else {
                continue;
            };
            if let Ok((settings, channels, report)) = self.chop_run_at(id, self.frame) {
                out.insert(
                    node.title.clone(),
                    crate::chop::saved_channels(
                        &settings.name,
                        &settings,
                        &channels,
                        &report.export_targets,
                    ),
                );
            }
        }
        out
    }

    /// Add an Export node to a CHOP Network, wired to the current output.
    pub fn set_chop_export(
        &mut self,
        id: NodeId,
        target: &str,
        channel: Option<&str>,
    ) -> Result<String, String> {
        // Validate the target before touching the graph so a typo names the
        // missing node, parameter or component and changes nothing.
        if !self
            .g
            .node_weight(id)
            .is_some_and(|node| node.kind == NodeKind::ChopNetwork)
        {
            return Err("CHOP Network node not found".to_string());
        }
        self.chop_export_target(target)?;
        let node = self
            .g
            .node_weight_mut(id)
            .filter(|node| node.kind == NodeKind::ChopNetwork)
            .ok_or_else(|| "CHOP Network node not found".to_string())?;
        let mut graph = crate::chop::graph_from_values(&node.params);
        let input = graph.output_node();
        let new_id = graph.add(crate::chop::ChopKind::Export);
        let export_node = graph
            .node_mut(new_id)
            .ok_or_else(|| "could not add Export node".to_string())?;
        export_node.text = target.trim().to_string();
        export_node.name = channel.unwrap_or("").trim().to_string();
        export_node.inputs = vec![input];
        graph.output = Some(new_id);
        crate::chop::store_graph(&mut node.params, &graph);
        self.touch(id);
        Ok(format!("node {new_id}"))
    }

    /// Remove every Export node in a CHOP Network aimed at `target` (or all
    /// Export nodes when `target` is empty). Returns how many were removed.
    pub fn remove_chop_exports(&mut self, id: NodeId, target: &str) -> Result<usize, String> {
        let node = self
            .g
            .node_weight_mut(id)
            .filter(|node| node.kind == NodeKind::ChopNetwork)
            .ok_or_else(|| "CHOP Network node not found".to_string())?;
        let mut graph = crate::chop::graph_from_values(&node.params);
        let wanted = target.trim().to_ascii_lowercase();
        let remove: Vec<u32> = graph
            .nodes
            .iter()
            .filter(|node| {
                node.kind_of() == Some(crate::chop::ChopKind::Export)
                    && (wanted.is_empty() || node.text.trim().to_ascii_lowercase() == wanted)
            })
            .map(|node| node.id)
            .collect();
        for id in &remove {
            let input = graph.node(*id).and_then(|node| node.input(0));
            graph.remove(*id);
            if graph.output.is_none() || graph.output == Some(*id) {
                graph.output = input.or_else(|| graph.nodes.last().map(|node| node.id));
            }
        }
        crate::chop::store_graph(&mut node.params, &graph);
        self.touch(id);
        Ok(remove.len())
    }

    /// The id of a TOP Network node, by title or Name parameter (or the first
    /// one when no name is given).
    pub fn top_network(&self, name: Option<&str>) -> Option<NodeId> {
        let wanted = name.map(|name| name.trim().to_ascii_lowercase());
        self.g.node_indices().find(|id| {
            self.g.node_weight(*id).is_some_and(|node| {
                node.kind == NodeKind::TopNetwork
                    && wanted.as_deref().is_none_or(|wanted| {
                        node.title.to_ascii_lowercase() == wanted
                            || node
                                .params
                                .string(crate::top::P_NAME)
                                .eq_ignore_ascii_case(wanted)
                    })
            })
        })
    }

    /// Every TOP Network node in graph order.
    pub fn top_networks(&self) -> Vec<NodeId> {
        self.g
            .node_indices()
            .filter(|id| {
                self.g
                    .node_weight(*id)
                    .is_some_and(|node| node.kind == NodeKind::TopNetwork)
            })
            .collect()
    }

    /// The cache directory stored on a TOP Network node.
    pub fn top_cache_of(&self, id: NodeId) -> Option<String> {
        let node = self.g.node_weight(id)?;
        (node.kind == NodeKind::TopNetwork)
            .then(|| node.params.string(crate::top::P_CACHE).trim().to_string())
    }

    /// Cook one TOP Network headless at the current frame with the given
    /// scheduler options. When `options.cache` is empty the node's Cache
    /// directory parameter is used.
    pub fn top_cook_at(
        &self,
        id: NodeId,
        options: &crate::top::Options,
    ) -> Result<crate::top::Cook, String> {
        let node = self
            .g
            .node_weight(id)
            .filter(|node| node.kind == NodeKind::TopNetwork)
            .ok_or_else(|| "TOP Network node not found".to_string())?;
        let values = node.resolved(self.frame);
        let graph = crate::top::graph_from_values(&values);
        let mut options = options.clone();
        if options.cache.as_os_str().is_empty() {
            let cache = values.string(crate::top::P_CACHE).trim();
            options.cache = if cache.is_empty() {
                std::path::PathBuf::from("cache/top")
            } else {
                std::path::PathBuf::from(cache)
            };
        }
        crate::top::cook(&graph, &options)
    }

    /// The id of a COP Network node, by title or Name parameter (or the first
    /// one when no name is given).
    pub fn cop_network(&self, name: Option<&str>) -> Option<NodeId> {
        let wanted = name.map(|name| name.trim().to_ascii_lowercase());
        self.g.node_indices().find(|id| {
            self.g.node_weight(*id).is_some_and(|node| {
                node.kind == NodeKind::CopNetwork
                    && wanted.as_deref().is_none_or(|wanted| {
                        node.title.to_ascii_lowercase() == wanted
                            || node
                                .params
                                .string(crate::cop::P_NAME)
                                .eq_ignore_ascii_case(wanted)
                    })
            })
        })
    }

    /// Every COP Network node in graph order.
    pub fn cop_networks(&self) -> Vec<NodeId> {
        self.g
            .node_indices()
            .filter(|id| {
                self.g
                    .node_weight(*id)
                    .is_some_and(|node| node.kind == NodeKind::CopNetwork)
            })
            .collect()
    }

    /// The COP graph and settings stored on a COP Network node at the current
    /// frame.
    pub fn cop_graph_at(
        &self,
        id: NodeId,
    ) -> Result<(crate::cop::Graph, crate::cop::Settings), String> {
        let node = self
            .g
            .node_weight(id)
            .filter(|node| node.kind == NodeKind::CopNetwork)
            .ok_or_else(|| "COP Network node not found".to_string())?;
        let values = node.resolved(self.frame);
        Ok((
            crate::cop::graph_from_values(&values),
            crate::cop::Settings::from_values(&values),
        ))
    }

    /// Cook one COP Network headless at the current frame and return its image
    /// and report.
    pub fn cop_cook_at(
        &self,
        id: NodeId,
    ) -> Result<(crate::cop::Image, crate::cop::Report), String> {
        let (graph, settings) = self.cop_graph_at(id)?;
        crate::cop::run(&graph, &settings)
    }

    /// The keyframes an Animation CHOP names, written `node.parameter`. This is
    /// the app's own animation, so a channel graph and the playbar share one set
    /// of keys.
    /// The keyframe curve an Animation CHOP names, written `node.parameter`.
    /// The curve keeps each key's interpolation mode and tangents.
    pub fn keyframe_channel(&self, spec: &str) -> Option<crate::anim::Channel> {
        let (node_name, parameter) = spec.split_once('.').unwrap_or((spec, ""));
        let node = self
            .g
            .node_weights()
            .find(|node| node.title == node_name.trim())?;
        let schema = crate::nodes::def(node.kind);
        let wanted = parameter.trim();
        let index = match wanted.parse::<usize>() {
            Ok(index) => index,
            Err(_) => schema
                .params
                .iter()
                .position(|param| param.label.eq_ignore_ascii_case(wanted))?,
        };
        node.anim.get(&crate::anim::channel(index, 0)).cloned()
    }

    fn keyframes(&self, spec: &str) -> Option<Vec<(f32, f32)>> {
        let curve = self.keyframe_channel(spec)?;
        Some(
            curve
                .keys
                .iter()
                .map(|key| (key.frame, key.value))
                .collect(),
        )
    }

    /// A snapshot of the graph for HOM calls made by a Python SOP.
    pub fn python_context(&self, id: NodeId) -> crate::python::Context {
        self.build_python_context(Some(id))
    }

    /// A snapshot of the whole graph for hython and startup scripts.
    /// The HOM path of a node in the top-level /obj network.
    pub fn hom_path_of(&self, id: NodeId) -> Option<String> {
        let node = self.node(id)?;
        let path = format!("/obj/{}", node.title);
        let context = self.hom_context();
        if context.nodes.iter().any(|snapshot| snapshot.path == path) {
            return Some(path);
        }
        context
            .nodes
            .iter()
            .find(|snapshot| {
                snapshot.name == node.title && snapshot.path != "/" && snapshot.path != "/obj"
            })
            .map(|snapshot| snapshot.path.clone())
            .or(Some(path))
    }

    /// Resolve a HOM node path from a panel back to a graph node id.
    pub fn node_id_by_hom_path(&self, path: &str) -> Option<NodeId> {
        let (parent, title) = Self::split_hom_path(path)?;
        if parent != "/obj" {
            return None;
        }
        self.g.node_indices().find(|id| {
            self.g
                .node_weight(*id)
                .is_some_and(|node| node.title == title)
        })
    }

    pub fn hom_context(&self) -> crate::python::Context {
        let id = self.display.or_else(|| self.g.node_indices().next());
        self.build_python_context(id)
    }

    fn build_python_context(&self, id: Option<NodeId>) -> crate::python::Context {
        let mut nodes = Vec::new();
        let root = crate::python::NodeSnapshot {
            name: "/".to_string(),
            path: "/".to_string(),
            kind: "root".to_string(),
            type_name: "root".to_string(),
            params: Vec::new(),
            inputs: Vec::new(),
            slots: Vec::new(),
            outputs: vec!["/obj".to_string()],
            display: false,
            errors: Vec::new(),
        };
        let obj = crate::python::NodeSnapshot {
            name: "obj".to_string(),
            path: "/obj".to_string(),
            kind: "obj".to_string(),
            type_name: "obj".to_string(),
            params: Vec::new(),
            inputs: Vec::new(),
            slots: Vec::new(),
            outputs: Vec::new(),
            display: false,
            errors: Vec::new(),
        };
        nodes.push(root);
        nodes.push(obj);
        self.collect_hom_nodes(self, "/obj", &mut nodes);
        let pwd = id
            .and_then(|value| {
                self.g
                    .node_weight(value)
                    .map(|node| format!("/obj/{}", node.title))
            })
            .unwrap_or_else(|| "/obj".to_string());
        let bundles = self
            .bundles
            .iter()
            .map(|bundle| crate::python::BundleSnapshot {
                name: bundle.name.clone(),
                pattern: bundle.pattern.clone(),
                nodes: bundle.nodes.clone(),
            })
            .collect();
        let chops: Vec<crate::python::ChopSnapshot> = self
            .g
            .node_indices()
            .filter(|index| {
                self.g
                    .node_weight(*index)
                    .is_some_and(|node| node.kind == NodeKind::ChopNetwork)
            })
            .filter_map(|index| {
                let node = self.g.node_weight(index)?;
                let (settings, channels, report) = self.chop_run_at(index, self.frame).ok()?;
                Some(crate::python::ChopSnapshot {
                    path: format!("/obj/{}", node.title),
                    name: node.title.clone(),
                    settings_name: settings.name.clone(),
                    rate: settings.rate,
                    fps: settings.fps,
                    start: settings.start,
                    end: settings.end_frame(),
                    channels: channels
                        .iter()
                        .map(|channel| crate::python::ChopChannelSnapshot {
                            name: channel.name.clone(),
                            samples: channel.samples.clone(),
                        })
                        .collect(),
                    exports: report
                        .export_targets
                        .iter()
                        .map(|target| crate::python::ChopExportSnapshot {
                            target: target.target_text(),
                            channel: target.channel.clone(),
                        })
                        .collect(),
                })
            })
            .collect();
        crate::python::Context {
            pwd,
            nodes,
            bundles,
            chops,
            frame: self.frame,
            start: self.playback.start,
            end: self.playback.end,
        }
    }

    fn collect_hom_nodes(
        &self,
        graph: &Graph,
        prefix: &str,
        out: &mut Vec<crate::python::NodeSnapshot>,
    ) {
        use crate::python::ParamValue;
        let mut paths: HashMap<NodeId, String> = HashMap::new();
        for index in graph.g.node_indices() {
            if let Some(node) = graph.g.node_weight(index) {
                paths.insert(index, format!("{prefix}/{}", node.title));
            }
        }
        for index in graph.g.node_indices() {
            let Some(node) = graph.g.node_weight(index) else {
                continue;
            };
            let path = paths[&index].clone();
            let values = node.resolved(self.frame);
            let param_value = |value: &nodes::Value| match value {
                nodes::Value::Float(value) => ParamValue::Float(*value as f64),
                nodes::Value::Int(value) => ParamValue::Int(*value as i64),
                nodes::Value::Bool(value) => ParamValue::Bool(*value),
                nodes::Value::Text(value) => ParamValue::Text(value.clone()),
                nodes::Value::Vec3(value) | nodes::Value::Color(value) => {
                    ParamValue::Vec3([value.x, value.y, value.z])
                }
                nodes::Value::Enum(value) => ParamValue::Int(*value as i64),
                nodes::Value::Ramp(stops) => ParamValue::Text(
                    stops
                        .iter()
                        .map(|(position, value)| format!("{position}:{value}"))
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
            };
            // Add-on nodes expose their snapshot template names (for example
            // `twist`) and operator type name to HOM; other nodes expose the
            // static schema labels.
            let (kind_label, type_name, params) = match &node.addon {
                Some(addon) => (
                    addon.operator.label.clone(),
                    addon.operator.type_name.clone(),
                    addon
                        .operator
                        .params
                        .iter()
                        .enumerate()
                        .filter_map(|(index, param)| {
                            values
                                .0
                                .get(index)
                                .map(|value| (param.name.clone(), param_value(value)))
                        })
                        .collect(),
                ),
                None => {
                    let schema = nodes::def(node.kind);
                    (
                        schema.label.to_string(),
                        node.kind.type_name().to_string(),
                        schema
                            .params
                            .iter()
                            .zip(values.0.iter())
                            .map(|(param, value)| (param.label.to_string(), param_value(value)))
                            .collect(),
                    )
                }
            };
            let mut slots: Vec<Option<String>> = vec![None; node.max_inputs()];
            let mut inputs = Vec::new();
            for edge in graph.g.edges_directed(index, Direction::Incoming) {
                if let Some(source) = paths.get(&edge.source()) {
                    let slot = *edge.weight() as usize;
                    if slot < slots.len() {
                        slots[slot] = Some(source.clone());
                    }
                    inputs.push(source.clone());
                }
            }
            let outputs = graph
                .g
                .neighbors_directed(index, Direction::Outgoing)
                .filter_map(|target| paths.get(&target).cloned())
                .collect();
            out.push(crate::python::NodeSnapshot {
                name: node.title.clone(),
                path: path.clone(),
                kind: kind_label,
                type_name,
                params,
                inputs,
                slots,
                outputs,
                display: graph.display == Some(index),
                errors: Vec::new(),
            });
            if let Some(child) = node.subnet.as_deref() {
                self.collect_hom_nodes(child, &path, out);
            }
        }
    }

    fn split_hom_path(path: &str) -> Option<(String, String)> {
        let trimmed = path.trim_end_matches('/');
        let rest = trimmed.strip_prefix("/obj/")?;
        if rest.is_empty() {
            return None;
        }
        match rest.rsplit_once('/') {
            Some((parent, name)) => Some((format!("/obj/{parent}"), name.to_string())),
            None => Some(("/obj".to_string(), rest.to_string())),
        }
    }

    fn subnet_parts_mut(&mut self, parts: &[&str]) -> Option<&mut Graph> {
        if parts.is_empty() {
            return Some(self);
        }
        let title = parts[0];
        let id = self.g.node_indices().find(|id| {
            self.g
                .node_weight(*id)
                .is_some_and(|node| node.title == title)
        })?;
        let child = self.g.node_weight_mut(id)?.subnet.as_deref_mut()?;
        child.subnet_parts_mut(&parts[1..])
    }

    fn hom_subnet_mut_at(&mut self, path: &str) -> Option<&mut Graph> {
        let trimmed = path.trim_end_matches('/');
        if trimmed == "/obj" {
            return Some(self);
        }
        let rest = trimmed.strip_prefix("/obj/")?;
        let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
        self.subnet_parts_mut(&parts)
    }

    fn hom_node_id(&self, path: &str) -> Option<NodeId> {
        let (parent, title) = Self::split_hom_path(path)?;
        let mut graph = self;
        let trimmed = parent.trim_end_matches('/');
        if trimmed != "/obj" {
            let rest = trimmed.strip_prefix("/obj/")?;
            for part in rest.split('/').filter(|part| !part.is_empty()) {
                let id = graph.g.node_indices().find(|id| {
                    graph
                        .g
                        .node_weight(*id)
                        .is_some_and(|node| node.title == part)
                })?;
                graph = graph.g.node_weight(id)?.subnet.as_deref()?;
            }
        }
        graph.g.node_indices().find(|id| {
            graph
                .g
                .node_weight(*id)
                .is_some_and(|node| node.title == title)
        })
    }

    /// Evaluate a node addressed by a HOM path and return a geometry snapshot.
    pub fn hom_geometry(&mut self, path: &str) -> Option<Geometry> {
        let id = self.hom_node_id(path)?;
        self.evaluate_node(id).map(|geometry| (*geometry).clone())
    }

    fn hom_node(&self, path: &str) -> Option<&Node> {
        let (parent, title) = Self::split_hom_path(path)?;
        let mut graph = self;
        let trimmed = parent.trim_end_matches('/');
        if trimmed != "/obj" {
            let rest = trimmed.strip_prefix("/obj/")?;
            for part in rest.split('/').filter(|part| !part.is_empty()) {
                let id = graph.g.node_indices().find(|id| {
                    graph
                        .g
                        .node_weight(*id)
                        .is_some_and(|node| node.title == part)
                })?;
                graph = graph.g.node_weight(id)?.subnet.as_deref()?;
            }
        }
        graph.g.node_weights().find(|node| node.title == title)
    }

    /// Apply the structural edits a hython session recorded.
    fn apply_hython_ops(&mut self, ops: &[crate::python::SceneOp]) {
        use crate::python::SceneOp;
        for op in ops {
            match op {
                SceneOp::Create {
                    parent,
                    kind,
                    name,
                    pos,
                } => {
                    let Some(kind) = NodeKind::from_type_name(kind) else {
                        continue;
                    };
                    let Some(graph) = self.hom_subnet_mut_at(parent) else {
                        continue;
                    };
                    let title = if name.trim().is_empty() {
                        kind.label().to_string()
                    } else {
                        name.clone()
                    };
                    graph.add_node_with(title, kind, nodes::defaults(kind), Anim::new(), *pos);
                }
                SceneOp::Destroy { path } => {
                    let Some((parent, title)) = Self::split_hom_path(path) else {
                        continue;
                    };
                    let Some(graph) = self.hom_subnet_mut_at(&parent) else {
                        continue;
                    };
                    let Some(id) = graph.g.node_indices().find(|id| {
                        graph
                            .g
                            .node_weight(*id)
                            .is_some_and(|node| node.title == title)
                    }) else {
                        continue;
                    };
                    graph.remove_node(id);
                }
                SceneOp::SetInput {
                    dest,
                    index,
                    source,
                } => {
                    let Some((dest_parent, dest_title)) = Self::split_hom_path(dest) else {
                        continue;
                    };
                    let source_split = match source {
                        Some(source) => Self::split_hom_path(source),
                        None => None,
                    };
                    if let Some(source_path) = source
                        && source_split
                            .as_ref()
                            .is_none_or(|(parent, _)| parent != &dest_parent)
                    {
                        let _ = source_path;
                        continue;
                    }
                    let Some(graph) = self.hom_subnet_mut_at(&dest_parent) else {
                        continue;
                    };
                    let dest_id = graph.g.node_indices().find(|id| {
                        graph
                            .g
                            .node_weight(*id)
                            .is_some_and(|node| node.title == dest_title)
                    });
                    let Some(dest_id) = dest_id else {
                        continue;
                    };
                    match source_split {
                        Some((_, source_title)) => {
                            let source_id = graph.g.node_indices().find(|id| {
                                graph
                                    .g
                                    .node_weight(*id)
                                    .is_some_and(|node| node.title == source_title)
                            });
                            if let Some(source_id) = source_id {
                                graph.connect(source_id, dest_id, *index as u32);
                            }
                        }
                        None => graph.disconnect_slot(dest_id, *index as u32),
                    }
                }
                SceneOp::Move { path, parent, name } => {
                    let Some((old_parent, old_title)) = Self::split_hom_path(path) else {
                        continue;
                    };
                    if &old_parent == parent {
                        let Some(graph) = self.hom_subnet_mut_at(parent) else {
                            continue;
                        };
                        let Some(id) = graph.g.node_indices().find(|id| {
                            graph
                                .g
                                .node_weight(*id)
                                .is_some_and(|node| node.title == old_title)
                        }) else {
                            continue;
                        };
                        if graph.g.node_indices().any(|other| {
                            other != id
                                && graph
                                    .g
                                    .node_weight(other)
                                    .is_some_and(|node| node.title == *name)
                        }) {
                            continue;
                        }
                        if let Some(node) = graph.node_mut(id) {
                            node.title = name.clone();
                        }
                        for bundle in &mut graph.bundles {
                            for entry in &mut bundle.nodes {
                                if bundle_title(entry) == old_title {
                                    *entry = name.clone();
                                }
                            }
                        }
                        graph.touch(id);
                        continue;
                    }
                    let extracted = {
                        let Some(graph) = self.hom_subnet_mut_at(&old_parent) else {
                            continue;
                        };
                        let Some(id) = graph.g.node_indices().find(|id| {
                            graph
                                .g
                                .node_weight(*id)
                                .is_some_and(|node| node.title == old_title)
                        }) else {
                            continue;
                        };
                        let removed = graph.g.remove_node(id);
                        graph.cache.remove(&id);
                        graph.bump_epoch();
                        if graph.display == Some(id) {
                            graph.display = graph.g.node_indices().next();
                        }
                        if graph.active_camera == Some(id) {
                            graph.active_camera = None;
                        }
                        removed
                    };
                    let Some(mut node) = extracted else {
                        continue;
                    };
                    let Some(target) = self.hom_subnet_mut_at(parent) else {
                        continue;
                    };
                    if target
                        .g
                        .node_weights()
                        .any(|existing| existing.title == *name)
                    {
                        continue;
                    }
                    node.title = name.clone();
                    let scene_object = node.kind.is_scene_object();
                    let id = target.g.add_node(node);
                    target.cache.clear();
                    target.bump_epoch();
                    if target.display.is_none() && !scene_object {
                        target.display = Some(id);
                    }
                }
                SceneOp::Display { path, value } => {
                    let Some((parent, title)) = Self::split_hom_path(path) else {
                        continue;
                    };
                    let Some(graph) = self.hom_subnet_mut_at(&parent) else {
                        continue;
                    };
                    let id = graph.g.node_indices().find(|id| {
                        graph
                            .g
                            .node_weight(*id)
                            .is_some_and(|node| node.title == title)
                    });
                    let Some(id) = id else {
                        continue;
                    };
                    if *value {
                        graph.set_display(Some(id));
                    } else if graph.display == Some(id) {
                        graph.set_display(None);
                    }
                }
                SceneOp::SetColor { path, color } => {
                    let Some((parent, title)) = Self::split_hom_path(path) else {
                        continue;
                    };
                    let Some(graph) = self.hom_subnet_mut_at(&parent) else {
                        continue;
                    };
                    let Some(id) = graph.g.node_indices().find(|id| {
                        graph
                            .g
                            .node_weight(*id)
                            .is_some_and(|node| node.title == title)
                    }) else {
                        continue;
                    };
                    if let Some(node) = graph.node_mut(id) {
                        node.addon_color = Some(*color);
                    }
                    graph.touch(id);
                }
                SceneOp::SetBundle {
                    name,
                    pattern,
                    nodes,
                } => {
                    self.set_bundle(name, pattern, nodes.clone());
                }
                SceneOp::DestroyBundle { name } => {
                    self.remove_bundle(name);
                }
            }
        }
    }

    /// Set one parameter from a Python panel.  The node is named by its HOM
    /// path and the parameter by its schema label (case and spaces ignored).
    /// Returns true only when the value really changed.
    pub fn panel_set_parameter(
        &mut self,
        path: &str,
        name: &str,
        value: &crate::python::ParamValue,
    ) -> bool {
        let normalized = |text: &str| -> String {
            text.chars()
                .filter(|ch| ch.is_ascii_alphanumeric())
                .flat_map(|ch| ch.to_lowercase())
                .collect()
        };
        let Some(kind_address) = self.hom_node(path).map(|node| node.kind) else {
            return false;
        };
        let Some((parent, title)) = Self::split_hom_path(path) else {
            return false;
        };
        let schema = nodes::def(kind_address);
        let wanted = normalized(name);
        let Some((param_index, param)) = schema.params.iter().enumerate().find(|(_, param)| {
            param.label.eq_ignore_ascii_case(name) || normalized(param.label) == wanted
        }) else {
            return false;
        };
        let Some(converted) = python_param_to_value(value, &param.default) else {
            return false;
        };
        let Some(graph) = self.hom_subnet_mut_at(&parent) else {
            return false;
        };
        let Some(id) = graph.g.node_indices().find(|id| {
            graph
                .g
                .node_weight(*id)
                .is_some_and(|node| node.title == title)
        }) else {
            return false;
        };
        let changed = {
            let Some(node) = graph.node_mut(id) else {
                return false;
            };
            if node.params.0.get(param_index) == Some(&converted) {
                false
            } else if let Some(slot) = node.params.0.get_mut(param_index) {
                *slot = converted;
                true
            } else {
                false
            }
        };
        if changed {
            graph.touch(id);
        }
        changed
    }

    /// Write parameter sets and frame changes from a HOM script back into the
    /// graph. Returns the number of parameters that changed.
    pub fn apply_python_changes(&mut self, changes: &crate::python::ScriptChanges) -> usize {
        self.apply_hython_ops(&changes.ops);
        let mut changed = 0;
        for (path, name, value) in &changes.params {
            // Add-on nodes match parameters by HOM name from their snapshot;
            // other nodes match the static schema labels.
            let addon = self.hom_node(path).and_then(|node| node.addon.clone());
            let (param_index, default) = match addon {
                Some(addon) => match addon
                    .operator
                    .params
                    .iter()
                    .enumerate()
                    .find(|(_, parameter)| parameter.name == *name)
                {
                    Some((index, parameter)) => (index, parameter.default.clone()),
                    None => continue,
                },
                None => {
                    let Some(kind_address) = self.hom_node(path).map(|node| node.kind) else {
                        continue;
                    };
                    let schema = nodes::def(kind_address);
                    match schema
                        .params
                        .iter()
                        .enumerate()
                        .find(|(_, parameter)| parameter.label == name)
                    {
                        Some((index, parameter)) => (index, parameter.default.clone()),
                        None => continue,
                    }
                }
            };
            let Some((parent, title)) = Self::split_hom_path(path) else {
                continue;
            };
            let Some(converted) = python_param_to_value(value, &default) else {
                continue;
            };
            let Some(graph) = self.hom_subnet_mut_at(&parent) else {
                continue;
            };
            let Some(id) = graph.g.node_indices().find(|id| {
                graph
                    .g
                    .node_weight(*id)
                    .is_some_and(|node| node.title == title)
            }) else {
                continue;
            };
            if let Some(node) = graph.node_mut(id) {
                if let Some(slot) = node.params.0.get_mut(param_index) {
                    *slot = converted;
                } else {
                    continue;
                }
            }
            graph.touch(id);
            changed += 1;
        }
        if let Some(frame) = changes.frame {
            self.set_frame(frame);
        }
        changed
    }

    /// Path of a top-level add-on node in the HOM snapshot, such as
    /// `/obj/Trial Operator`, for add-on Python handlers.
    fn addon_node_path(&self, id: NodeId) -> Option<String> {
        let title = self.node(id)?.title.clone();
        self.hom_context()
            .nodes
            .into_iter()
            .find(|snapshot| snapshot.name == title)
            .map(|snapshot| snapshot.path)
    }

    fn set_addon_report(&mut self, id: NodeId, prefix: &str, line: String) {
        if let Some(node) = self.node_mut(id) {
            node.addon_reports.retain(|old| !old.starts_with(prefix));
            node.addon_reports.push(line);
        }
    }

    /// Run the Python sections of an add-on node: the asset's `PythonModule`
    /// (once per operator in a session), `OnCreated`, and a report line for
    /// every handler section that exists but is not run. The reports stay on
    /// the node and are shown in its Parameters pane.
    pub fn run_addon_created(&mut self, id: NodeId) {
        let Some(addon) = self.node(id).and_then(|node| node.addon.clone()) else {
            return;
        };
        let Some(node_path) = self.addon_node_path(id) else {
            return;
        };
        let operator = &addon.operator;
        let mut reports = Vec::new();
        if operator.module.is_some() {
            let context = self.hom_context();
            let (line, changes) =
                crate::addons::run::load_module(operator, &addon.asset_name, &context);
            self.apply_python_changes(&changes);
            reports.push(line);
        }
        for handler in &operator.handlers {
            if handler.name == "OnCreated" && handler.language.eq_ignore_ascii_case("python") {
                let run = crate::python::run_addon_handler(
                    &handler.source,
                    &format!("{}:OnCreated", addon.asset_name),
                    &self.hom_context(),
                    &node_path,
                    None,
                );
                let error = run.result.as_ref().err().cloned();
                self.apply_python_changes(&run.changes);
                reports.push(match error {
                    Some(error) => {
                        format!("OnCreated: error: {}", crate::addons::run::one_line(&error))
                    }
                    None => "OnCreated: ran".to_string(),
                });
            } else {
                reports.push(crate::addons::run::not_run_line(handler));
            }
        }
        if let Some(node) = self.node_mut(id) {
            node.addon_reports = reports;
        }
        self.bump_epoch();
    }

    /// Run the Python that belongs to a parameter change on an add-on node:
    /// the parameter's own `script_callback` and the operator's
    /// `OnParmChanged` handler when they exist. An empty name means a reset
    /// changed several values at once, so only `OnParmChanged` runs.
    pub fn run_addon_param_changed(&mut self, id: NodeId, param_name: &str) {
        let Some(addon) = self.node(id).and_then(|node| node.addon.clone()) else {
            return;
        };
        let Some(node_path) = self.addon_node_path(id) else {
            return;
        };
        let operator = &addon.operator;
        // A scene loaded in a new session has no module loaded yet.
        if operator.module.is_some() {
            let had_report = self.node(id).is_some_and(|node| {
                node.addon_reports
                    .iter()
                    .any(|line| line.starts_with("PythonModule:"))
            });
            let context = self.hom_context();
            let (line, changes) =
                crate::addons::run::load_module(operator, &addon.asset_name, &context);
            self.apply_python_changes(&changes);
            // Once the module is loaded, keep its report line where it is so a
            // parameter with no Python leaves the report list unchanged.
            if !had_report || !line.starts_with("PythonModule: loaded earlier") {
                self.set_addon_report(id, "PythonModule:", line);
            }
        }
        let param = operator
            .params
            .iter()
            .find(|param| !param_name.is_empty() && param.name == param_name);
        if let Some(callback) = param.and_then(|param| param.callback.as_ref()) {
            let prefix = format!("callback on \"{param_name}\":");
            let line = if callback.language.eq_ignore_ascii_case("python") {
                let run = crate::python::run_addon_handler(
                    &callback.script,
                    &format!("{}:callback:{param_name}", addon.asset_name),
                    &self.hom_context(),
                    &node_path,
                    Some(param_name),
                );
                let error = run.result.as_ref().err().cloned();
                self.apply_python_changes(&run.changes);
                match error {
                    Some(error) => {
                        format!("{prefix} error: {}", crate::addons::run::one_line(&error))
                    }
                    None => format!("{prefix} ran"),
                }
            } else {
                format!("{prefix} not run (HScript callbacks do not run)")
            };
            self.set_addon_report(id, &prefix, line);
        }
        let parm = if param_name.is_empty() {
            None
        } else {
            Some(param_name)
        };
        for handler in &operator.handlers {
            if handler.name != "OnParmChanged" {
                continue;
            }
            let prefix = "OnParmChanged:";
            let line = if handler.language.eq_ignore_ascii_case("python") {
                let run = crate::python::run_addon_handler(
                    &handler.source,
                    &format!("{}:OnParmChanged", addon.asset_name),
                    &self.hom_context(),
                    &node_path,
                    parm,
                );
                let error = run.result.as_ref().err().cloned();
                self.apply_python_changes(&run.changes);
                match error {
                    Some(error) => {
                        format!("{prefix} error: {}", crate::addons::run::one_line(&error))
                    }
                    None => format!("{prefix} ran"),
                }
            } else {
                format!("{prefix} not run (HScript handlers do not run)")
            };
            self.set_addon_report(id, prefix, line);
        }
        self.bump_epoch();
    }

    /// The pure, per-node geometry operation at the current frame.
    fn evaluate_obj(
        &mut self,
        id: NodeId,
        inputs: &[Option<Arc<Geometry>>],
    ) -> Option<Arc<Geometry>> {
        let node = self.g.node_weight(id)?;
        let kind = node.kind;
        let frame = self.frame;
        let mut values = node.resolved(frame);
        // CHOP exports can target object-level parameters such as Translate.
        crate::chop::apply_parameter_exports_at(
            &self.object_path,
            &node.title,
            node.kind,
            &mut values,
            frame,
        );

        // Base geometry in this object's own space.
        let mut base: Geometry = match kind {
            NodeKind::ObjGeo => {
                let (interface, hda_values, mut child) = {
                    let node = self.g.node_weight(id)?;
                    (
                        node.hda.clone(),
                        nodes::resolve(&node.hda_values, &node.anim, frame),
                        node.subnet.as_deref().cloned(),
                    )
                };
                if let Some(child) = child.as_mut() {
                    child.set_frame(frame);
                    if let Some(interface) = interface.as_ref() {
                        crate::hda::apply(interface, &hda_values, child);
                    }
                }
                child
                    .as_mut()
                    .and_then(|child| child.evaluate_with_input(None))
                    .map(|arc| (*arc).clone())
                    .unwrap_or_default()
            }
            NodeKind::ObjXform => inputs
                .first()
                .and_then(|input| input.clone())
                .map(|arc| (*arc).clone())
                .unwrap_or_default(),
            NodeKind::ObjMerge => {
                let count = values.iv(6).clamp(1, 8) as usize;
                let parts: Vec<&Geometry> = (0..count)
                    .filter_map(|index| inputs.get(index).and_then(|input| input.as_deref()))
                    .collect();
                if parts.is_empty() {
                    Geometry::new()
                } else {
                    Geometry::merged(&parts)
                }
            }
            NodeKind::ObjInstance => {
                let source = inputs.first().and_then(|input| input.as_deref());
                let reference = inputs.get(1).and_then(|input| input.as_deref());
                match (source, reference) {
                    (Some(source), Some(reference)) => {
                        nodes::instance_object(source, reference, values.iv(6))
                    }
                    _ => Geometry::new(),
                }
            }
            NodeKind::ObjNull => inputs
                .first()
                .and_then(|input| input.clone())
                .map(|arc| (*arc).clone())
                .unwrap_or_default(),
            NodeKind::ObjCam | NodeKind::ObjLight => Geometry::new(),
            _ => Geometry::new(),
        };

        // Aggregate child objects.
        let children = self.obj_children(id);
        for child in children {
            if let Some(child_geo) = self.evaluate_branch(Some(child), None) {
                base.append(&child_geo);
            }
        }

        // Apply this object's local transform.
        let matrix = nodes::obj_local_transform(&values);
        let out = base.transformed(matrix, glam::Vec3::ONE);
        Some(std::sync::Arc::new(out))
    }

    fn compute(&self, id: NodeId, inputs: &[Option<Arc<Geometry>>]) -> Option<Arc<Geometry>> {
        let node = self.g.node_weight(id)?;
        let mut values = node.resolved(self.frame);
        // A CHOP Export node takes over its target parameter for this frame.
        // The node's own stored value stays untouched, so deleting the export
        // immediately gives the parameter back its own value.
        crate::chop::apply_parameter_exports_at(
            &self.object_path,
            &node.title,
            node.kind,
            &mut values,
            self.frame,
        );

        if node.kind == NodeKind::PythonSop {
            crate::python::set_context(self.python_context(id));
        }

        if node.kind == NodeKind::CopNetwork {
            crate::vex::set_frame(self.frame);
        }

        // VEX reads the playhead and the node's spare channels.
        if matches!(
            node.kind,
            NodeKind::AttributeWrangle
                | NodeKind::Cvex
                | NodeKind::CvexFur
                | NodeKind::AttributeExpression
                | NodeKind::GroupExpression
        ) {
            crate::vex::set_frame(self.frame);
            crate::vex::set_node_name(&node.title);
            let channels: Vec<(String, f32)> = node
                .spare
                .iter()
                .map(|param| (param.name.clone(), param.value))
                .collect();
            crate::vex::set_channels(&channels);
        }

        // A bypassed node hands its first input on untouched.
        if node.bypass {
            return inputs.first().and_then(|input| input.clone());
        }

        // Pass-through nodes keep sharing the upstream geometry buffer.
        match node.kind {
            NodeKind::RenderRop => inputs.first().and_then(|input| input.clone()),
            NodeKind::Null => match inputs.first().and_then(|input| input.clone()) {
                Some(geometry) => Some(geometry),
                None => {
                    crate::cook::report_current("Null: input is not connected.");
                    Some(Arc::new(Geometry::new()))
                }
            },
            NodeKind::Switch => {
                let count = nodes::max_inputs(node.kind, &node.params).max(1);
                let mut index = values.iv(1).clamp(0, count as i32 - 1) as usize;
                // Select By: 0 Index, 1 Expression. The expression follows the
                // frame and the node's spare channels, like any parameter.
                if values.ev(2) == 1 {
                    let source = values.string(3);
                    let spare: Vec<(String, f32)> = node
                        .spare
                        .iter()
                        .map(|param| (param.name.clone(), param.value))
                        .collect();
                    match crate::expr::evaluate(&source, self.frame, &spare) {
                        Ok(value) if value.is_finite() => {
                            index = (value.round() as i32).clamp(0, count as i32 - 1) as usize;
                        }
                        Ok(_) => {
                            crate::cook::report_current(format!(
                                "Switch: expression `{source}` did not give a number."
                            ));
                        }
                        Err(error) => {
                            crate::cook::report_current(format!(
                                "Switch: expression `{source}`: {error}"
                            ));
                        }
                    }
                }
                match inputs.get(index).and_then(|input| input.clone()) {
                    Some(geometry) => Some(geometry),
                    None => {
                        crate::cook::report_current(format!(
                            "Switch: input {} is not connected.",
                            index + 1
                        ));
                        Some(Arc::new(Geometry::new()))
                    }
                }
            }
            _ => {
                let slices: Vec<Option<&Geometry>> =
                    inputs.iter().map(|input| input.as_deref()).collect();
                // Operators that follow the timeline on their own (per-frame
                // groom caches) read the cook frame from cook::frame().
                let previous = crate::cook::set_frame(self.frame);
                let evaluated = nodes::evaluate(node.kind, &slices, &values);
                crate::cook::set_frame(previous);
                Some(Arc::new(evaluated))
            }
        }
    }

    pub fn to_scene_json(&self, playback: &Playback) -> Result<String, String> {
        let body = self.scene_body();
        let scene = Scene {
            app: "stream".to_string(),
            version: SCENE_VERSION,
            nodes: body.nodes,
            edges: body.edges,
            display: body.display,
            active_camera: body.active_camera,
            apex: body.apex,
            playback: *playback,
            notes: body.notes,
            boxes: body.boxes,
            bookmarks: body.bookmarks,
            bundles: body.bundles,
            selection: if self.selection_saved {
                let nodes = self.nodes();
                Some(
                    self.selection
                        .iter()
                        .filter_map(|id| nodes.iter().position(|node| node == id))
                        .collect(),
                )
            } else {
                None
            },
            layout: self.layout.clone(),
            channels: self.chop_channels_map(),
            render: self.render.clone(),
            presets: body.presets,
            recipes: body.recipes,
        };
        serde_json::to_string_pretty(&scene).map_err(|error| error.to_string())
    }

    fn scene_body(&self) -> SceneSubnet {
        let nodes = self.nodes();
        let index_of: HashMap<NodeId, usize> = nodes
            .iter()
            .enumerate()
            .map(|(index, id)| (*id, index))
            .collect();

        let scene_nodes: Vec<SceneNode> = nodes
            .iter()
            .filter_map(|id| {
                self.g.node_weight(*id).map(|node| SceneNode {
                    title: node.title.clone(),
                    kind: node.kind,
                    params: node.params.clone(),
                    pos: node.pos,
                    anim: node.anim.clone(),
                    bypass: node.bypass,
                    subnet: node
                        .subnet
                        .as_ref()
                        .map(|child| Box::new(child.scene_body())),
                    hda: node.hda.clone(),
                    hda_values: node.hda_values.clone(),
                    addon: node.addon.clone(),
                    addon_color: node.addon_color,
                    addon_reports: node.addon_reports.clone(),
                    spare: node.spare.clone(),
                    expr: node.expr.clone(),
                    version: node.version,
                })
            })
            .collect();

        let mut edges = Vec::new();
        for dest in &nodes {
            for edge in self.g.edges_directed(*dest, Direction::Incoming) {
                if let (Some(from), Some(to)) = (index_of.get(&edge.source()), index_of.get(dest)) {
                    edges.push(SceneEdge {
                        from: *from,
                        to: *to,
                        slot: *edge.weight(),
                    });
                }
            }
        }

        SceneSubnet {
            nodes: scene_nodes,
            edges,
            display: self.display.and_then(|id| index_of.get(&id).copied()),
            active_camera: self.active_camera.and_then(|id| index_of.get(&id).copied()),
            apex: self.apex.clone(),
            notes: self.notes.clone(),
            boxes: self
                .boxes
                .iter()
                .map(|group| SceneBox {
                    title: group.title.clone(),
                    nodes: group
                        .nodes
                        .iter()
                        .filter_map(|id| index_of.get(id).copied())
                        .collect(),
                })
                .filter(|group| !group.nodes.is_empty())
                .collect(),
            bookmarks: self.bookmarks.clone(),
            bundles: self.bundles.clone(),
            presets: self.presets.clone(),
            recipes: self.recipes.clone(),
        }
    }

    fn from_body(body: SceneSubnet) -> Graph {
        let SceneSubnet {
            nodes,
            edges,
            display,
            active_camera,
            apex,
            notes,
            boxes,
            bookmarks,
            bundles,
            presets,
            recipes,
        } = body;
        let mut graph = Graph::new();
        let mut ids = Vec::with_capacity(nodes.len());
        for node in nodes {
            let version = node.version;
            let raw_params = migrate_scene_params(node.kind, version, node.params);
            let mut created = Node::new(node.kind, node.pos);
            created.title = node.title;
            created.addon = node.addon;
            created.addon_color = node.addon_color;
            created.addon_reports = node.addon_reports;
            created.params = match &created.addon {
                Some(addon) => crate::addons::sanitize(&addon.operator.params, raw_params),
                None => nodes::sanitize(node.kind, raw_params),
            };
            created.version = version.max(crate::help::operator_version(node.kind));
            created.anim = node.anim;
            created.bypass = node.bypass;
            created.hda = node.hda;
            created.hda_values = node.hda_values;
            created.spare = node.spare;
            created.expr = node.expr;
            if let Some(child) = node.subnet {
                created.subnet = Some(Box::new(Graph::from_body(*child)));
            }
            ids.push(graph.g.add_node(created));
        }
        for edge in &edges {
            let (Some(source), Some(dest)) = (ids.get(edge.from), ids.get(edge.to)) else {
                continue;
            };
            if !graph.would_cycle(*source, *dest) {
                graph.g.add_edge(*source, *dest, edge.slot);
            }
        }
        graph.cache.clear();
        graph.display = display
            .and_then(|index| ids.get(index).copied())
            .or_else(|| ids.first().copied());
        graph.active_camera = active_camera
            .and_then(|index| ids.get(index).copied())
            .filter(|id| {
                graph.node(*id).is_some_and(|node| {
                    node.kind == NodeKind::Camera || node.kind == NodeKind::ObjCam
                })
            });
        graph.apex = apex;
        graph.notes = notes
            .into_iter()
            .filter(|note| note.pos.iter().all(|value| value.is_finite()))
            .map(|mut note| {
                note.size[0] = note.size[0].clamp(100.0, 900.0);
                note.size[1] = note.size[1].clamp(48.0, 600.0);
                note
            })
            .collect();
        graph.boxes = boxes
            .into_iter()
            .filter_map(|group| {
                let nodes: Vec<NodeId> = group
                    .nodes
                    .iter()
                    .filter_map(|index| ids.get(*index).copied())
                    .collect();
                (!nodes.is_empty()).then(|| NetworkBox {
                    title: group.title,
                    nodes,
                })
            })
            .collect();
        graph.bookmarks = bookmarks;
        graph.bundles = bundles
            .into_iter()
            .filter(|bundle| !bundle.name.trim().is_empty())
            .collect();
        graph.presets = presets
            .into_iter()
            .filter(|preset| !preset.name.trim().is_empty())
            .collect();
        graph.recipes = recipes
            .into_iter()
            .filter(|recipe| !recipe.name.trim().is_empty())
            .collect();
        graph
    }

    pub fn from_scene_json(text: &str) -> Result<(Graph, Playback), String> {
        let scene: Scene = serde_json::from_str(text).map_err(|error| error.to_string())?;
        if scene.app != "stream" {
            return Err(format!("Not a Stream scene (found app {:?})", scene.app));
        }
        if scene.version != SCENE_VERSION && scene.version != 2 {
            return Err(format!(
                "Unsupported scene version {}; this build reads version {}",
                scene.version, SCENE_VERSION
            ));
        }
        let _saved_channels = scene.channels;
        let render = scene.render;
        let mut playback = scene.playback;
        let mut graph = Graph::from_body(SceneSubnet {
            nodes: scene.nodes,
            edges: scene.edges,
            display: scene.display,
            active_camera: scene.active_camera,
            apex: scene.apex,
            notes: scene.notes,
            boxes: scene.boxes,
            bookmarks: scene.bookmarks,
            bundles: scene.bundles,
            presets: scene.presets,
            recipes: scene.recipes,
        });
        playback.clamp();
        graph.playback = playback;
        graph.set_frame(playback.frame);
        graph.render = SceneRenderSettings {
            focus_distance: render.focus_distance.max(0.0),
            f_stop: render.f_stop.max(0.0),
            focal_mm: if render.focal_mm > 0.0 {
                render.focal_mm
            } else {
                50.0
            },
            sensor_mm: if render.sensor_mm > 0.0 {
                render.sensor_mm
            } else {
                36.0
            },
            shutter: render.shutter.max(0.0),
            motion_samples: render.motion_samples.clamp(1, 32),
        };
        graph.layout = scene.layout;
        if let Some(indices) = scene.selection {
            let nodes = graph.nodes();
            let selected: Vec<NodeId> = indices
                .into_iter()
                .filter_map(|index| nodes.get(index).copied())
                .collect();
            graph.set_selection(&selected);
        }
        Ok((graph, playback))
    }

    /// Any node other than the display node, used to seed a fresh scene.
    pub fn first_node(&self) -> Option<NodeId> {
        self.g.node_indices().next()
    }
}

/// For-Each node parameters as a loop description: Iterate, Group, Merge
/// Results, Iterations, Start, Piece Attribute.
fn foreach_spec(title: &str, values: &Values) -> crate::loops::LoopSpec {
    crate::loops::LoopSpec {
        title: title.to_string(),
        mode: values.ev(0).min(4),
        group: values.string(1).to_string(),
        iterations: values.iv(3).max(1) as usize,
        start: values.iv(4).max(0) as usize,
        piece_attr: values.string(5).to_string(),
        metadata: String::new(),
        merge: values.bv(2),
        compiled: false,
    }
}

/// Slice the input into For-Each pieces. `Iterate` is 0 points, 1 primitives,
/// 2 connected triangle pieces; an empty group means everything.
pub(crate) fn foreach_pieces(input: &Geometry, mode: usize, group: &str) -> Vec<Geometry> {
    if input.is_empty() {
        return Vec::new();
    }
    let group = group.trim();
    let triangles = |allow: &[u32]| -> Vec<[u32; 3]> {
        input
            .indices
            .chunks_exact(3)
            .map(|tri| [tri[0], tri[1], tri[2]])
            .filter(|tri| {
                group.is_empty() || tri.iter().all(|index| allow.binary_search(index).is_ok())
            })
            .collect()
    };
    match mode {
        1 => triangles(&input.prim_group(group))
            .iter()
            .map(|tri| {
                let mut points = tri.to_vec();
                points.sort_unstable();
                points.dedup();
                extract_piece(input, &points, &[*tri])
            })
            .collect(),
        2 => {
            let tris = triangles(&input.prim_group(group));
            connected_triangles(input.point_count(), tris)
                .into_iter()
                .map(|tris| {
                    let mut points: Vec<u32> =
                        tris.iter().flat_map(|tri| tri.iter().copied()).collect();
                    points.sort_unstable();
                    points.dedup();
                    extract_piece(input, &points, &tris)
                })
                .collect()
        }
        _ => input
            .point_group(group)
            .into_iter()
            .map(|point| extract_piece(input, &[point], &[]))
            .collect(),
    }
}

/// Group triangles into connected components by shared points, keeping only
/// the point indices a piece actually uses.
fn connected_triangles(points: usize, tris: Vec<[u32; 3]>) -> Vec<Vec<[u32; 3]>> {
    let mut parent: Vec<u32> = (0..points as u32).collect();
    for tri in &tris {
        let a = find_root(&mut parent, tri[0]);
        let b = find_root(&mut parent, tri[1]);
        if a != b {
            parent[a as usize] = b;
        }
        let a = find_root(&mut parent, tri[0]);
        let c = find_root(&mut parent, tri[2]);
        if a != c {
            parent[a as usize] = c;
        }
    }
    let mut groups: std::collections::BTreeMap<u32, Vec<[u32; 3]>> = Default::default();
    for tri in tris {
        let root = find_root(&mut parent, tri[0]);
        groups.entry(root).or_default().push(tri);
    }
    groups.into_values().collect()
}

fn find_root(parent: &mut [u32], mut index: u32) -> u32 {
    while parent[index as usize] != index {
        parent[index as usize] = parent[parent[index as usize] as usize];
        index = parent[index as usize];
    }
    index
}

/// Copy the listed points, their attributes and groups into a fresh geometry.
fn extract_piece(input: &Geometry, points: &[u32], tris: &[[u32; 3]]) -> Geometry {
    let mut piece = Geometry::with_capacity(points.len(), tris.len());
    let mut map = std::collections::HashMap::with_capacity(points.len());
    for (new, &old) in points.iter().enumerate() {
        let old = old as usize;
        map.insert(old as u32, new as u32);
        piece.positions.push(input.positions[old]);
        piece
            .normals
            .push(input.normals.get(old).copied().unwrap_or_default());
        piece
            .colors
            .push(input.colors.get(old).copied().unwrap_or_default());
        piece
            .pscale
            .push(input.pscale.get(old).copied().unwrap_or(1.0));
    }
    let mut triangle_lookup: std::collections::HashMap<[u32; 3], usize> =
        std::collections::HashMap::new();
    for (index, tri) in input.indices.chunks_exact(3).enumerate() {
        triangle_lookup
            .entry([tri[0], tri[1], tri[2]])
            .or_insert(index);
    }
    let mut source_corners = Vec::with_capacity(tris.len() * 3);
    for tri in tris {
        piece
            .indices
            .extend_from_slice(&[map[&tri[0]], map[&tri[1]], map[&tri[2]]]);
        match triangle_lookup.get(tri) {
            Some(index) => {
                let base = *index as u32 * 3;
                source_corners.extend([base, base + 1, base + 2]);
            }
            None => source_corners.extend([u32::MAX; 3]),
        }
    }
    for (name, column) in &input.attributes.floats {
        piece.attributes.floats.insert(
            name.clone(),
            points
                .iter()
                .map(|&old| column.get(old as usize).copied().unwrap_or(0.0))
                .collect(),
        );
    }
    for (name, column) in &input.attributes.vectors {
        piece.attributes.vectors.insert(
            name.clone(),
            points
                .iter()
                .map(|&old| column.get(old as usize).copied().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &input.attributes.ints {
        piece.attributes.ints.insert(
            name.clone(),
            points
                .iter()
                .map(|&old| column.get(old as usize).copied().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &input.attributes.arrays {
        piece.attributes.arrays.insert(
            name.clone(),
            points
                .iter()
                .map(|&old| column.get(old as usize).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &input.attributes.vector_arrays {
        piece.attributes.vector_arrays.insert(
            name.clone(),
            points
                .iter()
                .map(|&old| column.get(old as usize).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &input.attributes.strings {
        piece.attributes.strings.insert(
            name.clone(),
            points
                .iter()
                .map(|&old| column.get(old as usize).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &input.attributes.dicts {
        piece.attributes.dicts.insert(
            name.clone(),
            points
                .iter()
                .map(|&old| column.get(old as usize).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, column) in &input.attributes.string_arrays {
        piece.attributes.string_arrays.insert(
            name.clone(),
            points
                .iter()
                .map(|&old| column.get(old as usize).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, members) in &input.groups.points {
        let remapped: Vec<u32> = points
            .iter()
            .enumerate()
            .filter(|(_, old)| members.binary_search(old).is_ok())
            .map(|(new, _)| new as u32)
            .collect();
        if !remapped.is_empty() {
            piece.groups.points.insert(name.clone(), remapped);
        }
    }
    for (name, column) in &input.vertex_attributes.floats {
        piece.vertex_attributes.floats.insert(
            name.clone(),
            source_corners
                .iter()
                .map(|corner| {
                    if *corner == u32::MAX {
                        0.0
                    } else {
                        column.get(*corner as usize).copied().unwrap_or(0.0)
                    }
                })
                .collect(),
        );
    }
    for (name, column) in &input.vertex_attributes.vectors {
        piece.vertex_attributes.vectors.insert(
            name.clone(),
            source_corners
                .iter()
                .map(|corner| {
                    if *corner == u32::MAX {
                        glam::Vec3::ZERO
                    } else {
                        column
                            .get(*corner as usize)
                            .copied()
                            .unwrap_or(glam::Vec3::ZERO)
                    }
                })
                .collect(),
        );
    }
    for (name, members) in &input.vertex_groups.corners {
        let mut remapped = Vec::new();
        for (new, corner) in source_corners.iter().enumerate() {
            if *corner != u32::MAX && members.binary_search(corner).is_ok() {
                remapped.push(new as u32);
            }
        }
        if !remapped.is_empty() {
            piece.vertex_groups.corners.insert(name.clone(), remapped);
        }
    }
    for (name, members) in &input.edge_groups.edges {
        let mut remapped = Vec::new();
        for edge in members {
            let (Some(a), Some(b)) = (map.get(&edge[0]), map.get(&edge[1])) else {
                continue;
            };
            remapped.push(if a < b { [*a, *b] } else { [*b, *a] });
        }
        remapped.sort_unstable();
        remapped.dedup();
        if !remapped.is_empty() {
            piece.edge_groups.edges.insert(name.clone(), remapped);
        }
    }
    for (name, column) in &input.prim_attributes.floats {
        piece.prim_attributes.floats.insert(
            name.clone(),
            tris.iter()
                .map(|tri| {
                    triangle_lookup
                        .get(tri)
                        .and_then(|index| column.get(*index))
                        .copied()
                        .unwrap_or(0.0)
                })
                .collect(),
        );
    }
    for (name, column) in &input.prim_attributes.vectors {
        piece.prim_attributes.vectors.insert(
            name.clone(),
            tris.iter()
                .map(|tri| {
                    triangle_lookup
                        .get(tri)
                        .and_then(|index| column.get(*index))
                        .copied()
                        .unwrap_or(glam::Vec3::ZERO)
                })
                .collect(),
        );
    }
    for (name, column) in &input.prim_attributes.ints {
        piece.prim_attributes.ints.insert(
            name.clone(),
            tris.iter()
                .map(|tri| {
                    triangle_lookup
                        .get(tri)
                        .and_then(|index| column.get(*index))
                        .copied()
                        .unwrap_or(0)
                })
                .collect(),
        );
    }
    for (name, column) in &input.prim_attributes.strings {
        piece.prim_attributes.strings.insert(
            name.clone(),
            tris.iter()
                .map(|tri| {
                    triangle_lookup
                        .get(tri)
                        .and_then(|index| column.get(*index))
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &input.prim_attributes.arrays {
        piece.prim_attributes.arrays.insert(
            name.clone(),
            tris.iter()
                .map(|tri| {
                    triangle_lookup
                        .get(tri)
                        .and_then(|index| column.get(*index))
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    for (name, column) in &input.prim_attributes.dicts {
        piece.prim_attributes.dicts.insert(
            name.clone(),
            tris.iter()
                .map(|tri| {
                    triangle_lookup
                        .get(tri)
                        .and_then(|index| column.get(*index))
                        .cloned()
                        .unwrap_or_default()
                })
                .collect(),
        );
    }
    let mut primitive_map = vec![u32::MAX; input.tri_count()];
    for (new, tri) in tris.iter().enumerate() {
        if let Some(old) = triangle_lookup.get(tri) {
            primitive_map[*old] = new as u32;
        }
    }
    for (name, members) in &input.prim_groups {
        let mut remapped: Vec<u32> = members
            .iter()
            .filter_map(|index| primitive_map.get(*index as usize).copied())
            .filter(|index| *index != u32::MAX)
            .collect();
        remapped.sort_unstable();
        remapped.dedup();
        if !remapped.is_empty() {
            piece.prim_groups.insert(name.clone(), remapped);
        }
    }
    piece.detail_attributes = input.detail_attributes.clone();
    piece
}

/// Migrate parameters from older scene versions. Version 0 to 1 scenes stored
/// the Attribute Expression, Attribute Cast and Group Expression nodes with
/// different parameters; their old values become the equivalent new
/// parameters so old scenes cook the same result.
fn migrate_scene_params(kind: NodeKind, version: u32, params: Values) -> Values {
    let target = crate::help::operator_version(kind);
    if version >= target {
        return params;
    }
    let old = |index: usize| params.0.get(index);
    let old_text = |index: usize, fallback: &str| match old(index) {
        Some(Value::Text(text)) if !text.trim().is_empty() => text.trim().to_string(),
        _ => fallback.to_string(),
    };
    let old_float = |index: usize, fallback: f32| match old(index) {
        Some(Value::Float(value)) => *value,
        _ => fallback,
    };
    let old_enum = |index: usize, fallback: usize| match old(index) {
        Some(Value::Enum(value)) => *value,
        _ => fallback,
    };
    match kind {
        NodeKind::AttributeExpression if params.0.len() <= 3 => {
            // Old layout: Attribute, Gain, Bias.
            let attribute = old_text(0, "height").trim_start_matches('@').to_string();
            let gain = old_float(1, 1.0);
            let bias = old_float(2, 0.0);
            let mut next = nodes::defaults(kind);
            next.0[0] = Value::Text(format!("@{attribute} = @{attribute} * {gain} + {bias};"));
            next
        }
        NodeKind::AttributeCast if params.0.len() <= 2 => {
            // Old layout: Attribute, Mode (0 Float to Vector, 1 Vector to Float).
            let attribute = old_text(0, "height");
            let vector_to_float = old_enum(1, 0) == 1;
            let mut next = nodes::defaults(kind);
            next.0[0] = Value::Text(attribute);
            next.0[1] = Value::Text(String::new());
            next.0[2] = Value::Enum(if vector_to_float { 0 } else { 1 });
            next.0[3] = Value::Enum(0);
            next
        }
        NodeKind::Remesh if params.0.len() <= 2 && matches!(old(0), Some(Value::Float(_))) => {
            // Old layout: Voxel Size only. Move it to the new index and use the
            // Voxel mode with the new default parameters.
            let voxel = old_float(0, 0.12);
            let mut next = nodes::defaults(kind);
            next.0[0] = Value::Enum(0);
            next.0[1] = Value::Float(voxel);
            next
        }
        NodeKind::GroupExpression if params.0.len() <= 3 => {
            // Old layout: Group, Attribute, Threshold.
            let group = old_text(0, "selected");
            let attribute = old_text(1, "height").trim_start_matches('@').to_string();
            let threshold = old_float(2, 0.5);
            let mut next = nodes::defaults(kind);
            next.0[0] = Value::Text(group);
            next.0[1] = Value::Text(format!("@{attribute} > {threshold}"));
            next
        }
        NodeKind::AttributeFade if params.0.len() <= 3 => {
            // Old layout: Attribute, From, To. The old fade ran radially from
            // the origin to zero; map it to From Point toward the constant 0.
            let attribute = old_text(0, "height");
            let from = old_float(1, 0.0);
            let to = old_float(2, 5.0);
            let mut next = nodes::defaults(kind);
            next.0[0] = Value::Text(attribute);
            next.0[6] = Value::Enum(1);
            next.0[9] = Value::Float(from);
            next.0[10] = Value::Float(to);
            next
        }
        NodeKind::AttributeComposite
            if params.0.len() <= 4 && matches!(old(0), Some(Value::Text(_))) =>
        {
            // Old layout: X, Y, Z scalar attributes into one vector Output.
            let x = old_text(0, "x");
            let y = old_text(1, "y");
            let z = old_text(2, "z");
            let output = old_text(3, "v");
            let mut next = nodes::defaults(kind);
            next.0[0] = Value::Enum(8);
            next.0[1] = Value::Text(x);
            next.0[2] = Value::Text(y);
            next.0[3] = Value::Text(z);
            next.0[4] = Value::Text(output);
            next
        }
        _ => params,
    }
}

/// Concatenate `source` onto `target`. `Geometry::append` owns the offset and
/// padding rules for every attribute and group class, so this wrapper keeps
/// ForEach and Merge on the same implementation.
fn append_geometry(target: &mut Geometry, source: &Geometry) {
    target.append(source);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addon_node_keeps_operator_snapshot_parameters_and_colour_through_save_and_load() {
        let bytes = include_bytes!("../examples/addons/stream_trial.hda");
        let (_container, operators) =
            crate::addons::read_operators(bytes, "stream_trial.hda").expect("trial asset reads");
        let operator = &operators[0];
        let mut graph = Graph::new();
        let id = graph.add_addon_node(
            "stream-trial-1-0-test",
            "stream_trial.hda",
            operator,
            [0.0, 0.0],
        );
        {
            let node = graph.node(id).expect("add-on node");
            assert_eq!(node.kind, NodeKind::Addon);
            assert_eq!(node.title, "Trial Operator");
            let addon = node.addon.as_ref().expect("operator snapshot");
            assert_eq!(addon.asset_id, "stream-trial-1-0-test");
            assert_eq!(addon.asset_name, "stream_trial.hda");
            assert_eq!(addon.type_name(), "stream::trial::1.0");
            assert_eq!(addon.promoted(), vec!["amount", "segments", "twist"]);
            assert_eq!(node.params.0.len(), operator.params.len());
            assert_eq!(node.params.0[0], Value::Float(0.75));
            assert_eq!(node.max_inputs(), 1);
        }
        // Edit a value, set a colour, and save the scene.
        let mut expected = graph.node(id).unwrap().params.clone();
        expected.0[0] = Value::Float(0.25);
        if let Some(node) = graph.node_mut(id) {
            node.params = expected.clone();
            node.addon_color = Some([0.28, 0.52, 0.86]);
        }
        graph.touch(id);
        let json = graph
            .to_scene_json(&Playback::default())
            .expect("serialize scene");
        assert!(json.contains("stream::trial::1.0"));
        assert!(
            json.contains("\"addon\""),
            "scene stores the operator snapshot"
        );

        // Reload without the installed asset: the node, its templates and its values return.
        let (loaded, _playback) = Graph::from_scene_json(&json).expect("scene loads");
        let loaded_id = loaded.nodes()[0];
        let loaded_node = loaded.node(loaded_id).expect("loaded node");
        assert_eq!(loaded_node.kind, NodeKind::Addon);
        assert_eq!(loaded_node.title, "Trial Operator");
        assert_eq!(
            loaded_node.addon.as_ref().expect("snapshot").type_name(),
            "stream::trial::1.0"
        );
        assert_eq!(loaded_node.params.0, expected.0);
        assert_eq!(loaded_node.addon_color, Some([0.28, 0.52, 0.86]));
        assert_eq!(
            loaded_node.addon_reports,
            graph.node(id).unwrap().addon_reports
        );
        assert_eq!(loaded_node.max_inputs(), 1);
        assert_eq!(
            crate::addons::sanitize(
                &loaded_node.addon.as_ref().unwrap().operator.params,
                loaded_node.params.clone()
            )
            .0,
            expected.0
        );

        // A tampered value list is repaired against the add-on templates, not the empty static table.
        let mut bad = Graph::new();
        let bad_id = bad.add_addon_node("id", "stream_trial.hda", operator, [0.0, 0.0]);
        if let Some(node) = bad.node_mut(bad_id) {
            node.params = Values(vec![Value::Text("wrong".to_string())]);
        }
        let bad_json = bad.to_scene_json(&Playback::default()).expect("serialize");
        let (repaired, _) = Graph::from_scene_json(&bad_json).expect("loads");
        let repaired_node = repaired.node(repaired.nodes()[0]).unwrap();
        assert_eq!(repaired_node.params.0.len(), operator.params.len());
        assert_eq!(repaired_node.params.0[0], Value::Float(0.75));
        assert!(matches!(repaired_node.params.0[1], Value::Int(24)));

        // A scene reloaded in a new session runs its callbacks: the PythonModule
        // loads on demand even though the asset is not installed.
        crate::python::init();
        if crate::python::available() {
            let (mut reloaded, _) = Graph::from_scene_json(&json).expect("scene loads");
            let reloaded_id = reloaded
                .nodes()
                .into_iter()
                .find(|id| {
                    reloaded
                        .node(*id)
                        .is_some_and(|node| node.kind == NodeKind::Addon)
                })
                .expect("add-on node");
            let before = match &reloaded.node(reloaded_id).unwrap().params.0[4] {
                Value::Float(value) => *value,
                other => panic!("twist is a float, found {other:?}"),
            };
            reloaded.run_addon_param_changed(reloaded_id, "twist");
            assert_eq!(
                reloaded.node(reloaded_id).unwrap().params.0[4],
                Value::Float(before + 0.25)
            );
            assert!(
                reloaded
                    .node(reloaded_id)
                    .unwrap()
                    .addon_reports
                    .iter()
                    .any(|line| line == "callback on \"twist\": ran")
            );
        }
    }

    fn trial_operator() -> crate::addons::AddonOperator {
        let bytes = include_bytes!("../examples/addons/stream_trial.hda");
        let (_container, operators) =
            crate::addons::read_operators(bytes, "stream_trial.hda").expect("trial asset reads");
        operators.into_iter().next().expect("one operator")
    }

    fn handler_section(
        name: &str,
        source: &str,
        language: &str,
    ) -> crate::addons::operator::HandlerSection {
        crate::addons::operator::HandlerSection {
            name: name.to_string(),
            source: source.to_string(),
            language: language.to_string(),
        }
    }

    #[test]
    fn addon_python_runs_module_on_created_and_parameter_callbacks() {
        crate::python::init();
        assert!(crate::python::available(), "Python must be available");
        let operator = trial_operator();
        let mut graph = Graph::new();
        let id = graph.add_addon_node(
            "stream-trial-python",
            "stream_trial.hda",
            &operator,
            [0.0, 0.0],
        );
        let node = graph.node(id).expect("add-on node");
        // OnCreated ran: it set the node colour through hou.Node.setColor.
        assert_eq!(node.addon_color, Some([0.28, 0.52, 0.86]));
        let reports = node.addon_reports.clone();
        // Another test may have loaded the same operator's module first.
        assert!(
            reports.iter().any(|line| {
                line == "PythonModule: ran (module loaded)"
                    || line == "PythonModule: loaded earlier in this session"
            }),
            "{reports:?}"
        );
        assert!(
            reports.iter().any(|line| line == "OnCreated: ran"),
            "{reports:?}"
        );
        assert!(
            reports.iter().any(|line| {
                line == "OnInputChanged: not run (input changes are not run for add-on nodes)"
            }),
            "{reports:?}"
        );
        assert_eq!(node.params.0[4], Value::Float(1.5));

        // The twist callback calls hdaModule().bump(node), which sets twist.
        graph.run_addon_param_changed(id, "twist");
        assert_eq!(graph.node(id).unwrap().params.0[4], Value::Float(1.75));
        let reports = graph.node(id).unwrap().addon_reports.clone();
        assert!(
            reports
                .iter()
                .any(|line| line == "callback on \"twist\": ran"),
            "{reports:?}"
        );
        assert!(
            reports.iter().any(|line| line == "OnCreated: ran"),
            "creation reports stay: {reports:?}"
        );

        // The button callback resets twist through the same module.
        graph.run_addon_param_changed(id, "reset");
        assert_eq!(graph.node(id).unwrap().params.0[4], Value::Float(1.5));
        let reports = graph.node(id).unwrap().addon_reports.clone();
        assert!(
            reports
                .iter()
                .any(|line| line == "callback on \"reset\": ran"),
            "{reports:?}"
        );

        // A parameter with no callback runs no handler and keeps the reports.
        let before = graph.node(id).unwrap().addon_reports.clone();
        graph.run_addon_param_changed(id, "amount");
        assert_eq!(graph.node(id).unwrap().addon_reports, before);
    }

    #[test]
    fn addon_python_module_level_code_runs_and_every_unrun_handler_is_reported() {
        crate::python::init();
        assert!(crate::python::available(), "Python must be available");
        let mut operator = trial_operator();
        // A test-only operator type keeps its module namespace apart from the
        // other add-on tests that run in parallel.
        operator.type_name = "stream::trial::module_test::1.0".to_string();
        operator.module = Some(
            "import hou\n\
             hou.node('/obj/Trial Operator').parm('twist').set(2.25)\n\
             def bump(node):\n    node.parm('twist').set(1.5)\n"
                .to_string(),
        );
        operator.handlers.push(handler_section(
            "OnDeleted",
            "hou.error('must not run')",
            "python",
        ));
        operator.handlers.push(handler_section(
            "OnNameChanged",
            "echo must-not-run",
            "hscript",
        ));
        let mut graph = Graph::new();
        let id = graph.add_addon_node(
            "stream-trial-module-test",
            "stream_trial.hda",
            &operator,
            [0.0, 0.0],
        );
        let node = graph.node(id).expect("add-on node");
        // Module-level code ran before OnCreated and its parameter write was applied.
        assert_eq!(node.params.0[4], Value::Float(2.25));
        let reports = node.addon_reports.clone();
        assert_eq!(reports[0], "PythonModule: ran (module loaded)");
        assert!(
            reports
                .iter()
                .any(|line| line == "OnDeleted: not run (Stream does not run this handler)"),
            "{reports:?}"
        );
        assert!(
            reports
                .iter()
                .any(|line| line == "OnNameChanged: not run (HScript handlers do not run)"),
            "{reports:?}"
        );
        assert!(
            reports.iter().any(|line| line == "OnCreated: ran"),
            "{reports:?}"
        );
        assert_eq!(node.addon_color, Some([0.28, 0.52, 0.86]));

        // hdaModule() reaches the function defined by the test module.
        graph.run_addon_param_changed(id, "twist");
        assert_eq!(graph.node(id).unwrap().params.0[4], Value::Float(1.5));
    }

    #[test]
    fn addon_python_errors_are_reported_and_do_not_panic() {
        crate::python::init();
        assert!(crate::python::available(), "Python must be available");
        let mut operator = trial_operator();
        operator.type_name = "stream::trial::broken::1.0".to_string();
        operator.module = Some("raise RuntimeError('module boom')".to_string());
        for handler in &mut operator.handlers {
            if handler.name == "OnCreated" {
                handler.source = "kwargs['node'].hdaModule().missing()".to_string();
            }
        }
        let mut graph = Graph::new();
        let id = graph.add_addon_node(
            "stream-trial-broken",
            "stream_trial.hda",
            &operator,
            [0.0, 0.0],
        );
        let node = graph.node(id).expect("add-on node");
        let reports = node.addon_reports.clone();
        assert!(
            reports
                .iter()
                .any(|line| line.starts_with("PythonModule: not run (")
                    && line.contains("module boom")),
            "{reports:?}"
        );
        assert!(
            reports
                .iter()
                .any(|line| line.starts_with("OnCreated: error: ") && line.contains("PythonModule")),
            "{reports:?}"
        );
        assert_eq!(node.addon_color, None);

        // A failed module is retried and reported on a parameter change, without a crash.
        graph.run_addon_param_changed(id, "twist");
        let reports = graph.node(id).unwrap().addon_reports.clone();
        assert!(
            reports
                .iter()
                .any(|line| line.starts_with("PythonModule: not run (")),
            "{reports:?}"
        );
        assert!(
            reports
                .iter()
                .any(|line| line.starts_with("callback on \"twist\": error: ")),
            "{reports:?}"
        );
    }

    #[test]
    fn addon_python_on_parm_changed_handler_runs_with_parm_kwargs() {
        crate::python::init();
        assert!(crate::python::available(), "Python must be available");
        let mut operator = trial_operator();
        operator.type_name = "stream::trial::parm_changed::1.0".to_string();
        operator.handlers.push(handler_section(
            "OnParmChanged",
            "kwargs['node'].parm('label').set(kwargs['parm_name'] + '=' + str(round(kwargs['parm_value'], 2)))",
            "python",
        ));
        let mut graph = Graph::new();
        let id = graph.add_addon_node(
            "stream-trial-parm-changed",
            "stream_trial.hda",
            &operator,
            [0.0, 0.0],
        );
        let reports = graph.node(id).unwrap().addon_reports.clone();
        assert!(
            reports
                .iter()
                .any(|line| line == "OnParmChanged: not run (no parameter change has triggered it)"),
            "{reports:?}"
        );
        // Edit amount, then run the parameter-change Python as the pane does.
        if let Some(node) = graph.node_mut(id) {
            node.params.0[0] = Value::Float(0.5);
        }
        graph.touch(id);
        graph.run_addon_param_changed(id, "amount");
        let node = graph.node(id).unwrap();
        assert_eq!(node.params.0[6], Value::Text("amount=0.5".to_string()));
        let reports = node.addon_reports.clone();
        assert!(
            reports.iter().any(|line| line == "OnParmChanged: ran"),
            "{reports:?}"
        );
        assert!(
            !reports
                .iter()
                .any(|line| line.starts_with("OnParmChanged: not run")),
            "the ran line replaces the pending line: {reports:?}"
        );
    }

    #[test]
    fn for_each_pieces_keep_every_attribute_and_group_class() {
        let mut cube = crate::geometry::box_mesh(glam::Vec3::ONE, 1);
        cube.vertex_attributes
            .floats
            .insert("corner".to_string(), vec![0.5; cube.indices.len()]);
        cube.vertex_groups
            .corners
            .insert("corners".to_string(), vec![0, 2]);
        cube.edge_groups
            .edges
            .insert("edges".to_string(), vec![[0, 1]]);
        cube.prim_attributes
            .floats
            .insert("prim".to_string(), vec![0.25; cube.tri_count()]);
        cube.prim_groups.insert("prims".to_string(), vec![0]);
        cube.detail_attributes
            .floats
            .insert("total".to_string(), vec![1.0]);

        let tris = [
            [cube.indices[0], cube.indices[1], cube.indices[2]],
            [cube.indices[3], cube.indices[4], cube.indices[5]],
        ];
        let mut points: Vec<u32> = tris.iter().flatten().copied().collect();
        points.sort_unstable();
        points.dedup();
        let piece = extract_piece(&cube, &points, &tris);
        assert_eq!(piece.vertex_attributes.floats["corner"].len(), 6);
        assert!(!piece.prim_attributes.floats["prim"].is_empty());
        assert_eq!(piece.detail_attributes.floats["total"], vec![1.0]);
        assert!(
            piece
                .vertex_groups
                .corners
                .get("corners")
                .is_some_and(|members| members.iter().all(|corner| (*corner as usize) < 6))
        );
        let mut merged = Geometry::new();
        append_geometry(&mut merged, &piece);
        assert_eq!(
            merged.vertex_attributes.floats["corner"].len(),
            merged.indices.len()
        );
        assert_eq!(
            merged.prim_attributes.floats["prim"].len(),
            merged.tri_count()
        );
    }

    #[test]
    fn python_sop_builds_and_moves_a_grid() {
        crate::python::init();
        let mut graph = Graph::new();
        let grid = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        let python = graph.add_node(NodeKind::PythonSop, [180.0, 0.0]);
        graph.connect(grid, python, 0);
        graph.display = Some(python);
        let script = "geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, \"height\", 0.0)
for index, point in enumerate(geo.points()):
    p = point.position()
    point.setPosition((p[0], p[1] + 2.0, p[2]))
    point.setAttribValue(\"height\", float(index))
";
        if let Some(node) = graph.node_mut(python) {
            node.params.0[0] = nodes::Value::Text(script.to_string());
        }
        let out = graph.evaluate().expect("Python SOP output");
        assert!(!out.positions.is_empty());
        assert!((out.positions[0].y - 2.0).abs() < 1e-5);
        let heights = out
            .attributes
            .floats
            .get("height")
            .expect("height attribute");
        assert_eq!(heights.len(), out.positions.len());
        assert!((heights[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn empty_scene_round_trips() {
        let graph = Graph::new();
        let playback = Playback::default();
        let text = graph.to_scene_json(&playback).expect("serialize scene");
        let (restored, restored_playback) =
            Graph::from_scene_json(&text).expect("deserialize scene");

        assert!(restored.nodes().is_empty());
        assert_eq!(restored_playback.start, playback.start);
        assert_eq!(restored_playback.end, playback.end);
        assert_eq!(restored_playback.fps, playback.fps);
    }

    #[test]
    fn vex_material_snippet_and_displacement_round_trip_with_the_scene() {
        use crate::nodes::Value;
        let mut graph = Graph::new();
        let ring = graph.add_node(NodeKind::Torus, [0.0, 0.0]);
        let mat = graph.add_node(NodeKind::MatNetwork, [250.0, 0.0]);
        graph.connect(ring, mat, 0);
        graph.set_display(Some(mat));
        let snippet = "@Cd = { @uv.x, noise(@P * 2.0), 0.4 };\n@refl = 0.8;\n@rough = 0.3;";
        let displacement = "@P += @N * 0.2 * sin(@P.y * 5.0);";
        {
            let node = graph.node_mut(mat).expect("material node");
            node.params.0[crate::shader::P_TYPE] = Value::Enum(1);
            node.params.0[crate::shader::P_VEXPRESSION] = Value::Text(snippet.to_string());
            node.params.0[crate::shader::P_DISPLACE] = Value::Enum(1);
            node.params.0[crate::shader::P_DISPLACEMENT] = Value::Text(displacement.to_string());
            node.params.0[crate::shader::P_DISPLACEMENT_SCALE] = Value::Float(0.4);
        }
        let text = graph
            .to_scene_json(&Playback::default())
            .expect("serialize scene");
        let (restored, _) = Graph::from_scene_json(&text).expect("load scene");
        let node = restored.node(mat).expect("material node");
        assert_eq!(node.params.0[crate::shader::P_TYPE], Value::Enum(1));
        assert_eq!(
            node.params.0[crate::shader::P_VEXPRESSION],
            Value::Text(snippet.to_string())
        );
        assert_eq!(node.params.0[crate::shader::P_DISPLACE], Value::Enum(1));
        assert_eq!(
            node.params.0[crate::shader::P_DISPLACEMENT],
            Value::Text(displacement.to_string())
        );
        assert_eq!(
            node.params.0[crate::shader::P_DISPLACEMENT_SCALE],
            Value::Float(0.4)
        );
        let material = restored
            .active_vex_material(1.0)
            .expect("restored VEX material");
        assert!(material.is_vex());
        assert!(material.has_displacement());
        let surface = crate::shader::Surface::facing(
            glam::Vec3::new(0.1, 0.2, 0.3),
            glam::Vec3::Y,
            glam::Vec3::Z,
            glam::Vec2::new(0.5, 0.25),
        );
        let shaded = material.eval(&surface);
        assert_eq!(shaded.base_color.x, 0.5);
        assert!((shaded.base_color.z - 0.4).abs() < 1e-5);
        assert!((shaded.specular - 0.8).abs() < 1e-5);
        assert!((shaded.roughness - 0.3).abs() < 1e-5);
    }

    #[test]
    fn old_graph_material_is_not_a_vex_material() {
        use crate::nodes::Value;
        let mut graph = Graph::new();
        let box_node = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        let mat = graph.add_node(NodeKind::MatNetwork, [250.0, 0.0]);
        graph.connect(box_node, mat, 0);
        graph.set_display(Some(mat));
        {
            let node = graph.node_mut(mat).expect("material node");
            node.params = crate::nodes::Values(vec![
                Value::Text("mat".to_string()),
                Value::Text(String::new()),
            ]);
        }
        assert!(graph.active_vex_material(1.0).is_none());
        let text = graph
            .to_scene_json(&Playback::default())
            .expect("serialize scene");
        let (restored, _) = Graph::from_scene_json(&text).expect("load scene");
        assert!(restored.active_vex_material(1.0).is_none());
        let node = restored.node(mat).expect("material node");
        // New parameters fill in with their defaults; the old material stays a graph.
        assert_eq!(node.params.len(), 7);
        assert_eq!(
            node.params.iv(crate::shader::P_TYPE),
            0,
            "old material must default to Graph"
        );
        let material = crate::shader::compile_values(&node.params).expect("graph compiles");
        assert!(!material.is_vex());
    }

    #[test]
    fn spare_parameters_expressions_and_bookmarks_round_trip() {
        let mut graph = Graph::new();
        let id = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        {
            let node = graph.node_mut(id).expect("box node");
            node.spare.push(SpareParam::new("amp", 3.0));
            node.expr.push((1, "$F * amp".to_string()));
        }
        graph.bookmarks.push(NetworkBookmark {
            name: "Top".to_string(),
            pan: [120.0, -8.0],
            zoom: 1.4,
        });

        let text = graph
            .to_scene_json(&Playback::default())
            .expect("serialize scene");
        let (restored, _) = Graph::from_scene_json(&text).expect("deserialize scene");
        let node = restored.node(NodeId::new(0)).expect("box node");
        assert_eq!(node.spare, vec![SpareParam::new("amp", 3.0)]);
        assert_eq!(node.expr, vec![(1, "$F * amp".to_string())]);
        assert_eq!(restored.bookmarks.len(), 1);
        assert_eq!(restored.bookmarks[0].name, "Top");
        assert!((restored.bookmarks[0].zoom - 1.4).abs() < 1e-5);

        // The expression drives the integer Divisions parameter at every frame.
        let at_five = restored
            .node(NodeId::new(0))
            .expect("box node")
            .resolved(5.0);
        assert_eq!(at_five.iv(1), 15);
        let at_two = restored
            .node(NodeId::new(0))
            .expect("box node")
            .resolved(2.0);
        assert_eq!(at_two.iv(1), 6);
    }

    #[test]
    fn a_bypassed_node_passes_its_first_input_through() {
        let mut graph = Graph::new();
        let box_id = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        let peak = graph.add_node(NodeKind::Peak, [0.0, 100.0]);
        assert!(graph.connect(box_id, peak, 0));

        graph.set_display(Some(peak));
        let peaked = graph.evaluate().expect("peaked geometry");
        graph.set_display(Some(box_id));
        let plain = graph.evaluate().expect("plain geometry");
        assert_ne!(peaked.positions, plain.positions);

        graph.set_display(Some(peak));
        assert!(graph.toggle_bypass(peak));
        let bypassed = graph.evaluate().expect("bypassed geometry");
        assert_eq!(bypassed.positions, plain.positions);
        assert_eq!(bypassed.tri_count(), plain.tri_count());

        assert!(graph.toggle_bypass(peak));
        assert_eq!(
            graph.evaluate().expect("restored geometry").positions,
            peaked.positions
        );
        assert!(!graph.toggle_bypass(NodeId::new(99)), "a stale node");
    }

    #[test]
    fn a_subnet_evaluates_its_child_network_with_the_parent_input() {
        let mut graph = Graph::new();
        let cube = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        let subnet = graph.add_node(NodeKind::Subnet, [0.0, 100.0]);
        assert!(graph.connect(cube, subnet, 0));
        graph.set_display(Some(subnet));
        let through_input = graph.evaluate().expect("subnet passes its input");
        assert!(!through_input.is_empty());

        // Put a Peak above the Subnet Input and display it instead.
        {
            let child = graph.subnet_mut(subnet).expect("child network");
            let input = child.display.expect("subnet input starts displayed");
            let peak = child.add_node(NodeKind::Peak, [0.0, 90.0]);
            assert!(child.connect(input, peak, 0));
            child.set_display(Some(peak));
        }
        let peaked = graph.evaluate().expect("peaked subnet output");
        assert_eq!(peaked.tri_count(), through_input.tri_count());
        assert_ne!(peaked.positions, through_input.positions);

        let text = graph
            .to_scene_json(&Playback::default())
            .expect("serialize scene");
        let (mut restored, _) = Graph::from_scene_json(&text).expect("deserialize scene");
        let restored_output = restored.evaluate().expect("restored subnet output");
        assert_eq!(restored_output.positions, peaked.positions);
        let restored_subnet = restored
            .nodes()
            .into_iter()
            .find(|id| {
                restored
                    .node(*id)
                    .is_some_and(|node| node.kind == NodeKind::Subnet)
            })
            .expect("restored subnet node");
        let child = restored
            .subnet(restored_subnet)
            .expect("restored child network");
        assert_eq!(child.nodes().len(), 2);
    }

    #[test]
    fn for_each_runs_the_child_network_once_per_piece() {
        let mut graph = Graph::new();
        let grid = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        let source = graph.evaluate_node(grid).expect("grid geometry");
        let points = source.point_count();
        assert!(points > 4, "the grid needs several points");

        let foreach = graph.add_node(NodeKind::ForEach, [0.0, 100.0]);
        assert!(graph.connect(grid, foreach, 0));
        graph.set_display(Some(foreach));
        if let Some(node) = graph.node_mut(foreach) {
            node.params.0[0] = Value::Enum(0); // iterate over points
        }
        graph.touch(foreach);
        {
            let child = graph.subnet_mut(foreach).expect("child network");
            let input = child.display.expect("input starts displayed");
            let transform = child.add_node(NodeKind::Transform, [0.0, 90.0]);
            assert!(child.connect(input, transform, 0));
            if let Some(node) = child.node_mut(transform) {
                node.params.0[0] = Value::Vec3(glam::Vec3::Y);
            }
            child.set_display(Some(transform));
        }

        let per_point = graph.evaluate().expect("for-each points output");
        assert_eq!(
            per_point.point_count(),
            points,
            "one translated copy per point"
        );
        assert!(
            per_point.positions.iter().all(|position| position.y > 0.0),
            "the child transform applied to every piece"
        );
        let iterations = &per_point.attributes.floats["iteration"];
        assert_eq!(iterations.len(), points);
        assert_eq!(iterations[0], 0.0);
        assert_eq!(iterations[points - 1], (points - 1) as f32);

        // Connected Pieces treats the whole grid as one piece, not per triangle.
        if let Some(node) = graph.node_mut(foreach) {
            node.params.0[0] = Value::Enum(2);
        }
        graph.touch(foreach);
        let whole = graph.evaluate().expect("for-each connected output");
        assert_eq!(whole.point_count(), points);
        assert_eq!(whole.tri_count(), source.tri_count());
        assert!(
            whole.attributes.floats["iteration"]
                .iter()
                .all(|i| *i == 0.0)
        );
    }

    #[test]
    fn sticky_notes_round_trip_with_the_scene() {
        let mut graph = Graph::new();
        graph.notes.push(NetworkNote::new([12.0, 34.0]));
        graph.notes[0].text = "Lights here".to_string();
        let text = graph
            .to_scene_json(&Playback::default())
            .expect("serialize scene");
        let (restored, _) = Graph::from_scene_json(&text).expect("deserialize scene");
        assert_eq!(restored.notes.len(), 1);
        assert_eq!(restored.notes[0].text, "Lights here");
        assert_eq!(restored.notes[0].pos, [12.0, 34.0]);
        assert_eq!(restored.notes[0].size, graph.notes[0].size);
    }

    #[test]
    fn network_boxes_round_trip_with_their_members() {
        let mut graph = Graph::new();
        let cube = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        let peak = graph.add_node(NodeKind::Peak, [0.0, 100.0]);
        graph.boxes.push(NetworkBox {
            title: "shaping".to_string(),
            nodes: vec![cube, peak],
        });
        let text = graph
            .to_scene_json(&Playback::default())
            .expect("serialize scene");
        let (restored, _) = Graph::from_scene_json(&text).expect("deserialize scene");
        assert_eq!(restored.boxes.len(), 1);
        assert_eq!(restored.boxes[0].title, "shaping");
        assert_eq!(restored.boxes[0].nodes.len(), 2);
        assert_eq!(restored.boxes[0].nodes[0], restored.nodes()[0]);
        assert_eq!(restored.boxes[0].nodes[1], restored.nodes()[1]);
    }

    #[test]
    fn rejects_unknown_scene_versions_and_apps() {
        let unknown_version = r#"{
            "app": "stream",
            "version": 99,
            "nodes": [],
            "edges": [],
            "display": null
        }"#;
        let error = match Graph::from_scene_json(unknown_version) {
            Ok(_) => panic!("unknown scene version was accepted"),
            Err(error) => error,
        };
        assert!(error.contains("Unsupported scene version 99"));

        let foreign_scene = r#"{
            "app": "something-else",
            "version": 2,
            "nodes": [],
            "edges": [],
            "display": null
        }"#;
        let error = match Graph::from_scene_json(foreign_scene) {
            Ok(_) => panic!("foreign scene was accepted"),
            Err(error) => error,
        };
        assert!(error.contains("Not a Stream scene"));
    }

    #[test]
    fn scene_survives_a_real_file_write_and_read() {
        let mut graph = Graph::new();
        let light = graph.add_node(NodeKind::Light, [10.0, 20.0]);
        let camera = graph.add_node(NodeKind::Camera, [10.0, 120.0]);
        graph.active_camera = Some(camera);
        graph.set_display(Some(light));
        if let Some(node) = graph.node_mut(camera) {
            node.params.0[2] = crate::nodes::Value::Float(85.0);
        }
        graph.touch(camera);
        let playback = Playback {
            frame: 12.0,
            ..Playback::default()
        };
        let text = graph.to_scene_json(&playback).expect("serialize");
        let path = std::env::temp_dir().join(format!(
            "stream-scene-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|time| time.as_nanos())
                .unwrap_or_default()
        ));
        std::fs::write(&path, &text).expect("write scene");
        let read = std::fs::read_to_string(&path).expect("read scene");
        let _ = std::fs::remove_file(&path);
        let (restored, restored_playback) = Graph::from_scene_json(&read).expect("open scene");
        assert_eq!(restored.nodes().len(), 2);
        assert_eq!(restored.display, Some(light));
        assert_eq!(restored.active_camera, Some(camera));
        assert_eq!(restored_playback.frame, 12.0);
        assert_eq!(
            restored.node(camera).map(|node| node.kind),
            Some(NodeKind::Camera)
        );
    }

    #[test]
    fn camera_light_font_and_platonic_round_trip() {
        let mut graph = Graph::new();
        let font = graph.add_node(NodeKind::Font, [0.0, 0.0]);
        let platonic = graph.add_node(NodeKind::Platonic, [0.0, 100.0]);
        let camera = graph.add_node(NodeKind::Camera, [0.0, 200.0]);
        let light = graph.add_node(NodeKind::Light, [0.0, 300.0]);
        graph.active_camera = Some(camera);
        graph.set_display(Some(platonic));

        let text = graph
            .to_scene_json(&Playback::default())
            .expect("serialize");
        let (restored, _) = Graph::from_scene_json(&text).expect("deserialize");
        assert_eq!(restored.nodes().len(), 4);
        assert_eq!(
            restored.node(font).map(|node| node.kind),
            Some(NodeKind::Font)
        );
        assert_eq!(
            restored.node(platonic).map(|node| node.kind),
            Some(NodeKind::Platonic)
        );
        assert_eq!(
            restored.node(camera).map(|node| node.kind),
            Some(NodeKind::Camera)
        );
        assert_eq!(
            restored.node(light).map(|node| node.kind),
            Some(NodeKind::Light)
        );
        assert_eq!(restored.display, Some(platonic));
        assert_eq!(restored.active_camera, Some(camera));
    }

    #[test]
    fn particle_simulation_follows_the_timeline_and_can_use_manual_time() {
        let mut graph = Graph::new();
        let sim = graph.add_node(NodeKind::ParticleSim, [0.0, 0.0]);
        graph.set_display(Some(sim));

        graph.set_frame(0.5);
        let early = graph.evaluate().expect("frame 0.5");
        graph.set_frame(1.5);
        let late = graph.evaluate().expect("frame 1.5");
        assert!(early.point_count() > 0, "particles exist at frame 0.5");
        assert!(late.point_count() > 0, "particles exist at frame 1.5");
        assert_ne!(
            early.positions, late.positions,
            "the simulation moves with the frame"
        );

        if let Some(node) = graph.node_mut(sim) {
            node.params.0[0] = Value::Float(0.5);
            node.params.0[7] = Value::Bool(true);
        }
        graph.touch(sim);
        graph.set_frame(1.5);
        let manual = graph.evaluate().expect("manual time at frame 1.5");
        graph.set_frame(2.5);
        let again = graph.evaluate().expect("manual time at frame 2.5");
        assert_eq!(
            manual.positions, again.positions,
            "Manual Time holds the simulation at one time"
        );
    }

    #[test]
    fn a_simulation_inside_a_subnet_follows_the_parent_frame() {
        let mut graph = Graph::new();
        let subnet = graph.add_node(NodeKind::Subnet, [0.0, 0.0]);
        {
            let child = graph.subnet_mut(subnet).expect("child network");
            let cloth = child.add_node(NodeKind::Vellum, [0.0, 0.0]);
            child.set_display(Some(cloth));
        }
        graph.set_display(Some(subnet));
        graph.set_frame(0.2);
        let early = graph.evaluate().expect("early cloth");
        graph.set_frame(1.0);
        let late = graph.evaluate().expect("late cloth");
        assert!(!early.positions.is_empty());
        assert_ne!(
            early.positions, late.positions,
            "the nested solver reads the parent playhead"
        );
    }

    #[test]
    fn a_subnet_asset_round_trips_into_a_new_node() {
        let mut source = Graph::new();
        let subnet = source.add_node(NodeKind::Subnet, [0.0, 0.0]);
        let mut child = Graph::new();
        child.add_node(NodeKind::Box, [0.0, 0.0]);
        source.node_mut(subnet).expect("subnet").subnet = Some(Box::new(child));

        let text = source
            .export_subnet_asset(subnet)
            .expect("serialize the asset");
        assert!(text.contains("\"Box\""));

        let mut target = Graph::new();
        let id = target
            .import_subnet_asset(&text, "My Asset", [30.0, 40.0])
            .expect("load the asset");
        let node = target.node(id).expect("the loaded node");
        assert_eq!(node.kind, NodeKind::Subnet);
        assert_eq!(node.title, "My Asset");
        assert_eq!(node.pos, [30.0, 40.0]);
        let child = node.subnet.as_ref().expect("the child network");
        assert_eq!(child.nodes().len(), 1);
        assert_eq!(
            child.node(child.nodes()[0]).map(|node| node.kind),
            Some(NodeKind::Box)
        );
    }

    #[test]
    fn an_hda_interface_survives_the_asset_and_drives_the_child() {
        let mut source = Graph::new();
        let subnet = source.add_node(NodeKind::Subnet, [0.0, 0.0]);
        let grid = {
            let child = source.subnet_mut(subnet).expect("child network");
            let grid = child.add_node(NodeKind::Grid, [0.0, 0.0]);
            child.set_display(Some(grid));
            grid
        };
        let parameter = crate::hda::HdaParam::from_child(
            source.subnet(subnet).expect("child network"),
            grid,
            1,
        )
        .expect("Grid Rows parameter");
        let interface = crate::hda::HdaInterface {
            label: "Cloth Asset".to_string(),
            description: "A promoted grid".to_string(),
            params: vec![parameter],
        };
        {
            let node = source.node_mut(subnet).expect("subnet");
            node.hda = Some(interface);
            node.hda_values = Values(vec![Value::Int(6)]);
        }
        source.set_display(Some(subnet));
        let text = source
            .export_subnet_asset(subnet)
            .expect("serialize the HDA asset");
        assert!(text.contains("Cloth Asset"), "the interface is saved");

        let mut target = Graph::new();
        let id = target
            .import_subnet_asset(&text, "Cloth Asset", [30.0, 40.0])
            .expect("load the HDA asset");
        target.set_display(Some(id));
        assert_eq!(
            target.node(id).expect("loaded asset").hda_values,
            Values(vec![Value::Int(6)])
        );
        let geometry = target.evaluate().expect("the asset evaluates");
        assert_eq!(
            geometry.tri_count(),
            6 * 6 * 2,
            "the promoted Rows value drives the child Grid"
        );

        // Duplicating an HDA keeps the child network, interface and values.
        let duplicate = target.duplicate_node(id).expect("duplicate the asset");
        let copy = target.node(duplicate).expect("the duplicated asset");
        assert_eq!(copy.kind, NodeKind::Subnet);
        assert!(
            copy.subnet
                .as_ref()
                .is_some_and(|child| child.nodes().iter().any(|id| child
                    .node(*id)
                    .is_some_and(|node| node.kind == NodeKind::Grid))),
            "the child network comes along"
        );
        assert_eq!(
            copy.hda.as_ref().map(|interface| interface.label.as_str()),
            Some("Cloth Asset")
        );
        assert_eq!(copy.hda_values, Values(vec![Value::Int(6)]));
        target.set_display(Some(duplicate));
        assert_eq!(
            target.evaluate().expect("the copy evaluates").tri_count(),
            6 * 6 * 2
        );

        // A promoted value is keyable like any other numeric parameter.
        {
            let node = target.node_mut(duplicate).expect("the asset");
            let mut anim = Anim::new();
            let channel = crate::anim::channel(0, 0);
            let curve = anim
                .entry(channel)
                .or_insert_with(crate::anim::Channel::default);
            let _ = curve.set(1.0, 3.0);
            let _ = curve.set(2.0, 6.0);
            node.anim = anim;
        }
        target.set_frame(1.0);
        assert_eq!(
            target.evaluate().expect("key at frame 1").tri_count(),
            3 * 3 * 2
        );
        target.set_frame(2.0);
        assert_eq!(
            target.evaluate().expect("key at frame 2").tri_count(),
            6 * 6 * 2
        );
    }

    #[test]
    fn obj_parenting_refuses_a_cycle() {
        let mut graph = Graph::new();
        let a = graph.add_node(NodeKind::ObjGeo, [0.0, 0.0]);
        let b = graph.add_node(NodeKind::ObjGeo, [100.0, 0.0]);
        graph.node_mut(a).unwrap().title = "parent_a".to_string();
        graph.node_mut(b).unwrap().title = "child_b".to_string();
        assert!(graph.set_obj_parent(b, "parent_a").is_ok());
        let error = graph.set_obj_parent(a, "child_b").unwrap_err();
        assert_eq!(error, "parenting would create a cycle");
        assert_eq!(graph.nodes().len(), 2);
    }

    #[test]
    fn apex_bind_pose_reproduces_input_points() {
        let mut state = ApexState::default();
        state.joints.push(ApexJoint {
            name: "root".to_string(),
            parent: None,
            rest_t: glam::Vec3::ZERO,
            rest_r: glam::Vec3::ZERO,
            rest_s: glam::Vec3::ONE,
            local_r: glam::Vec3::ZERO,
        });
        state.joints.push(ApexJoint {
            name: "tip".to_string(),
            parent: Some(0),
            rest_t: glam::Vec3::new(1.0, 0.0, 0.0),
            rest_r: glam::Vec3::ZERO,
            rest_s: glam::Vec3::ONE,
            local_r: glam::Vec3::ZERO,
        });
        state.skin = Some(ApexSkin {
            points: vec![
                glam::Vec3::new(0.5, 0.0, 0.0),
                glam::Vec3::new(1.5, 0.0, 0.0),
            ],
            bone: vec![0, 1],
            weight: vec![1.0, 1.0],
        });
        let geometry = apex_deform(&state, 1.0).expect("bind pose");
        assert!((geometry.positions[0] - glam::Vec3::new(0.5, 0.0, 0.0)).length() < 1e-5);
        assert!((geometry.positions[1] - glam::Vec3::new(1.5, 0.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn apex_rotated_joint_moves_only_weighted_points() {
        let mut state = ApexState::default();
        state.joints.push(ApexJoint {
            name: "root".to_string(),
            parent: None,
            rest_t: glam::Vec3::ZERO,
            rest_r: glam::Vec3::ZERO,
            rest_s: glam::Vec3::ONE,
            local_r: glam::Vec3::ZERO,
        });
        state.joints.push(ApexJoint {
            name: "tip".to_string(),
            parent: Some(0),
            rest_t: glam::Vec3::new(1.0, 0.0, 0.0),
            rest_r: glam::Vec3::ZERO,
            rest_s: glam::Vec3::ONE,
            local_r: glam::Vec3::new(0.0, 90.0, 0.0),
        });
        state.skin = Some(ApexSkin {
            points: vec![
                glam::Vec3::new(0.5, 0.0, 0.0),
                glam::Vec3::new(1.5, 0.0, 0.0),
            ],
            bone: vec![0, 1],
            weight: vec![1.0, 1.0],
        });
        let geometry = apex_deform(&state, 1.0).expect("posed");
        assert!((geometry.positions[0] - glam::Vec3::new(0.5, 0.0, 0.0)).length() < 1e-5);
        assert!((geometry.positions[1] - glam::Vec3::new(1.0, 0.0, -0.5)).length() < 1e-4);
    }

    #[test]
    fn scene_clips_save_load_and_play_frame_by_frame_through_rig_pose() {
        use crate::nodes::{NodeKind, Value};
        let mut graph = Graph::new();
        let skeleton = graph.add_node(NodeKind::Skeleton, [0.0, 0.0]);
        {
            let node = graph.node_mut(skeleton).unwrap();
            node.params.0[crate::rigging::SK_JOINTS] = Value::Int(4);
            node.params.0[crate::rigging::SK_SPACING] = Value::Float(0.6);
        }
        let pose = graph.add_node(NodeKind::RigPose, [220.0, 0.0]);
        {
            let node = graph.node_mut(pose).unwrap();
            node.params.0[crate::rigging::R_CLIP] = Value::Text("swing".to_string());
        }
        assert!(graph.connect(skeleton, pose, 0));
        graph.set_display(Some(pose));
        let clip =
            crate::rigging::make_clip("swing", "1:1:0,0,0; 1:13:0,0,60", 1.0, 13.0, 24.0, false)
                .expect("clip");
        graph.apex.clips.push(clip);
        let tip_at = |graph: &mut Graph, frame: f32| -> glam::Vec3 {
            graph.set_frame(frame);
            let geometry = graph.evaluate().expect("pose geometry");
            let parsed = crate::rigging::pose_from_geometry(&geometry, 4);
            let skeleton = crate::rigging::Skeleton::chain(4, 0.6, glam::Vec3::ZERO, "joint");
            skeleton.world_matrices(&parsed)[3].w_axis.truncate()
        };
        let frame1 = tip_at(&mut graph, 1.0);
        let frame13 = tip_at(&mut graph, 13.0);
        assert!(
            frame1.distance(frame13) > 0.3,
            "clip moves the rig between frames"
        );
        assert!((frame1 - glam::Vec3::new(0.0, 1.8, 0.0)).length() < 1e-4);

        // The clip is stored in the scene and plays the same after a reload.
        let playback = graph.playback;
        let json = graph.to_scene_json(&playback).expect("scene json");
        assert!(
            json.contains("\"swing\""),
            "clip name is in the saved scene"
        );
        let (mut loaded, _) = Graph::from_scene_json(&json).expect("load scene");
        assert_eq!(loaded.apex.clips.len(), 1);
        assert_eq!(loaded.apex.clips[0], graph.apex.clips[0]);
        let loaded_frame13 = tip_at(&mut loaded, 13.0);
        assert!((loaded_frame13 - frame13).length() < 1e-4);

        // Old scenes without clips still load: the apex field defaults to empty.
        let mut old_scene: serde_json::Value = serde_json::from_str(&json).unwrap();
        if let Some(apex) = old_scene
            .get_mut("apex")
            .and_then(|apex| apex.as_object_mut())
        {
            apex.remove("clips");
        }
        let old_json = serde_json::to_string(&old_scene).unwrap();
        let (old, _) = Graph::from_scene_json(&old_json).expect("old scene loads");
        assert!(old.apex.clips.is_empty());
    }

    #[test]
    fn animation_keys_round_trip() {
        let mut graph = Graph::new();
        let id = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        let mut anim = Anim::new();
        let channel = crate::anim::channel(0, 0);
        let curve = anim.entry(channel).or_default();
        assert!(curve.set_with(1.0, 2.0, crate::anim::Interpolation::Constant));
        assert!(curve.set_with(3.0, 5.0, crate::anim::Interpolation::Linear));
        graph.node_mut(id).expect("node").anim = anim.clone();
        let playback = graph.playback;
        let json = graph.to_scene_json(&playback).expect("scene json");
        let (loaded, _) = Graph::from_scene_json(&json).expect("load scene");
        let loaded_id = loaded
            .nodes()
            .into_iter()
            .find(|id| {
                loaded
                    .node(*id)
                    .map(|node| node.kind == NodeKind::Grid)
                    .unwrap_or(false)
            })
            .expect("grid");
        assert_eq!(loaded.node(loaded_id).unwrap().anim, anim);
    }

    #[test]
    fn light_link_mask_bakes_one_bit_per_light_per_source() {
        let mut graph = Graph::new();
        let left = graph.add_node(NodeKind::Sphere, [0.0, 0.0]);
        graph.node_mut(left).unwrap().title = "ball_left".to_string();
        let right = graph.add_node(NodeKind::Sphere, [0.0, 80.0]);
        graph.node_mut(right).unwrap().title = "ball_right".to_string();
        let merge = graph.add_node(NodeKind::Merge, [200.0, 0.0]);
        assert!(graph.connect(left, merge, 0));
        assert!(graph.connect(right, merge, 1));
        graph.set_display(Some(merge));
        let key = graph.add_node(NodeKind::Light, [0.0, 160.0]);
        {
            let node = graph.node_mut(key).unwrap();
            node.title = "key".to_string();
            node.params.0[crate::nodes::LIGHT_P_INCLUDE] =
                crate::nodes::Value::Text("ball_*".to_string());
            node.params.0[crate::nodes::LIGHT_P_EXCLUDE] =
                crate::nodes::Value::Text("ball_right".to_string());
        }
        let geometry = graph.evaluate().expect("geometry");
        let ids = geometry
            .attributes
            .floats
            .get("object_id")
            .expect("object ids");
        let masks = geometry
            .attributes
            .floats
            .get("light_link_mask")
            .expect("light link masks");
        assert_eq!(masks.len(), geometry.positions.len());
        for (id, mask) in ids.iter().zip(masks.iter()) {
            if *id < 1.5 {
                assert_eq!(*mask, 1.0, "ball_left receives key light");
            } else {
                assert_eq!(*mask, 0.0, "ball_right is excluded from key light");
            }
        }

        // Editing the light pattern updates the masks without a graph rebuild.
        {
            let node = graph.node_mut(key).unwrap();
            node.params.0[crate::nodes::LIGHT_P_INCLUDE] =
                crate::nodes::Value::Text("ball_right".to_string());
            node.params.0[crate::nodes::LIGHT_P_EXCLUDE] = crate::nodes::Value::Text(String::new());
        }
        let geometry = graph.evaluate().expect("geometry");
        let ids = geometry
            .attributes
            .floats
            .get("object_id")
            .expect("object ids");
        let masks = geometry
            .attributes
            .floats
            .get("light_link_mask")
            .expect("light link masks");
        for (id, mask) in ids.iter().zip(masks.iter()) {
            if *id < 1.5 {
                assert_eq!(*mask, 0.0, "ball_left is no longer included");
            } else {
                assert_eq!(*mask, 1.0, "ball_right is now included");
            }
        }
    }
}
#[cfg(test)]
mod flow_tests {
    use super::*;

    fn set(graph: &mut Graph, id: NodeId, edits: &[(usize, Value)]) {
        if let Some(node) = graph.node_mut(id) {
            for (index, value) in edits {
                node.params.0[*index] = value.clone();
            }
        }
        graph.touch(id);
    }

    fn grid(graph: &mut Graph, title: &str, rows: i32) -> NodeId {
        let id = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        graph.node_mut(id).unwrap().title = title.to_string();
        set(
            graph,
            id,
            &[
                (0, Value::Vec3(glam::Vec3::new(2.0, 0.0, 2.0))),
                (1, Value::Int(rows)),
            ],
        );
        id
    }

    fn block(graph: &mut Graph, kind: NodeKind, title: &str, pos: [f32; 2]) -> NodeId {
        let id = graph.add_node(kind, pos);
        graph.node_mut(id).unwrap().title = title.to_string();
        graph.touch(id);
        id
    }

    fn ramp(stops: &[(f32, f32)]) -> Value {
        Value::Ramp(stops.to_vec())
    }

    #[test]
    fn attributes_cast_groups_and_ramps_cook_through_the_graph() {
        let mut graph = Graph::new();
        let source = grid(&mut graph, "grid", 2);
        let expr = graph.add_node(NodeKind::AttributeExpression, [180.0, 0.0]);
        graph.connect(source, expr, 0);
        // Per-element evaluation with a ramp visible on the node.
        set(
            &mut graph,
            expr,
            &[
                (
                    0,
                    Value::Text(
                        "f@height = chramp(@P.x * 0.5 + 0.5); s@label = sprintf(\"p%d\", @ptnum);"
                            .to_string(),
                    ),
                ),
                (1, Value::Enum(0)),
                (2, Value::Text(String::new())),
                (3, ramp(&[(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)])),
            ],
        );
        let cast = graph.add_node(NodeKind::AttributeCast, [360.0, 0.0]);
        graph.connect(expr, cast, 0);
        set(
            &mut graph,
            cast,
            &[
                (0, Value::Text("height".to_string())),
                (1, Value::Text("height_text".to_string())),
                (2, Value::Enum(3)),
                (3, Value::Enum(0)),
            ],
        );
        let group = graph.add_node(NodeKind::GroupExpression, [540.0, 0.0]);
        graph.connect(cast, group, 0);
        set(
            &mut graph,
            group,
            &[
                (0, Value::Text("high".to_string())),
                (1, Value::Text("@height > 0.6".to_string())),
                (2, Value::Enum(0)),
            ],
        );
        graph.set_display(Some(group));
        let first = graph.evaluate().expect("data chain cooks");
        assert!(first.attributes.string("label", 0) == Some("p0"));
        assert_eq!(
            first.attributes.string("height_text", 4),
            Some("1"),
            "middle point sits on the ramp peak"
        );
        let members = first.groups.points.get("high").cloned().unwrap_or_default();
        assert!(!members.is_empty());
        assert!(
            members
                .iter()
                .all(|index| first.attributes.floats["height"][*index as usize] > 0.6)
        );
        assert!(crate::cook::error_for("Group Expression").is_none());

        // Floating the ramp with the same node parameters re-cooks the result.
        set(
            &mut graph,
            expr,
            &[(3, ramp(&[(0.0, 1.0), (0.5, 0.0), (1.0, 1.0)]))],
        );
        let second = graph.evaluate().expect("ramp edit recooks");
        assert!(second.attributes.floats["height"][0] > 0.99);
        assert!(second.attributes.floats["height"][4] < 0.01);

        // Attribute metadata from Attribute Create shows on the attribute table.
        let mut described = Graph::new();
        let grid_id = grid(&mut described, "grid", 1);
        let create = described.add_node(NodeKind::AttributeCreate, [180.0, 0.0]);
        described.connect(grid_id, create, 0);
        set(
            &mut described,
            create,
            &[
                (0, Value::Text("mask".to_string())),
                (1, Value::Enum(0)),
                (2, Value::Float(0.25)),
                (7, Value::Text("Paint mask, 0 to 1".to_string())),
            ],
        );
        described.set_display(Some(create));
        let geometry = described.evaluate().expect("attribute create cooks");
        assert_eq!(
            geometry.attributes.meta_of("mask").description,
            "Paint mask, 0 to 1"
        );
    }

    #[test]
    fn parameter_expressions_reevaluate_on_every_cook() {
        let mut graph = Graph::new();
        let source = grid(&mut graph, "grid", 1);
        let transform = graph.add_node(NodeKind::Transform, [180.0, 0.0]);
        graph.connect(source, transform, 0);
        // The Translate parameter carries an expression that follows the frame.
        graph.node_mut(transform).unwrap().expr = vec![(0, "$F * 0.5".to_string())];
        graph.touch(transform);
        graph.set_display(Some(transform));
        graph.set_frame(2.0);
        let at_two = graph.evaluate().expect("frame 2 cooks");
        let at_ten = {
            graph.set_frame(10.0);
            graph.evaluate().expect("frame 10 cooks")
        };
        assert!((at_two.positions[0].x - 0.0).abs() < 1e-4);
        assert!((at_ten.positions[0].x - 4.0).abs() < 1e-4);
        // A spare parameter resolves by name inside the expression.
        graph.node_mut(transform).unwrap().spare = vec![SpareParam::new("lift", 3.0)];
        graph.node_mut(transform).unwrap().expr = vec![(0, "lift + $F".to_string())];
        graph.touch(transform);
        let lifted = graph.evaluate().expect("spare expression cooks");
        assert!((lifted.positions[0].x - 12.0).abs() < 1e-4);
    }

    #[test]
    fn time_shift_cooks_upstream_at_another_frame_and_clamps() {
        let mut graph = Graph::new();
        let source = grid(&mut graph, "grid", 1);
        let transform = graph.add_node(NodeKind::Transform, [180.0, 0.0]);
        graph.connect(source, transform, 0);
        graph.node_mut(transform).unwrap().expr = vec![(0, "$F".to_string())];
        graph.touch(transform);
        let shift = graph.add_node(NodeKind::TimeShift, [360.0, 0.0]);
        graph.connect(transform, shift, 0);
        graph.set_frame(5.0);
        graph.set_display(Some(shift));
        // Offset -1 samples frame 4.
        set(
            &mut graph,
            shift,
            &[(0, Value::Enum(0)), (1, Value::Float(-1.0))],
        );
        let offset = graph.evaluate().expect("offset shift cooks");
        assert!((offset.positions[0].x - 3.0).abs() < 1e-4);
        assert_eq!(graph.frame, 5.0, "the graph frame is restored");
        // Set Frame 20 clamped to the range 1..=10 samples frame 10.
        set(
            &mut graph,
            shift,
            &[
                (0, Value::Enum(1)),
                (2, Value::Float(20.0)),
                (3, Value::Bool(true)),
                (4, Value::Int(1)),
                (5, Value::Int(10)),
            ],
        );
        let clamped = graph.evaluate().expect("clamped shift cooks");
        assert!((clamped.positions[0].x - 9.0).abs() < 1e-4);
        // An unconnected Time Shift reports its missing input.
        let mut lonely = Graph::new();
        let empty = lonely.add_node(NodeKind::TimeShift, [0.0, 0.0]);
        lonely.set_display(Some(empty));
        let geometry = lonely.evaluate().expect("empty shift still cooks");
        assert!(geometry.is_empty());
        assert!(
            crate::cook::error_for("Time Shift")
                .unwrap_or_default()
                .contains("input is not connected")
        );
    }

    #[test]
    fn attribute_composite_fade_and_frame_offset_cook_through_the_graph() {
        let mut graph = Graph::new();
        let left = grid(&mut graph, "left", 2);
        let right = grid(&mut graph, "right", 2);
        let left_value = block(
            &mut graph,
            NodeKind::AttributeExpression,
            "left_value",
            [180.0, 0.0],
        );
        graph.connect(left, left_value, 0);
        set(
            &mut graph,
            left_value,
            &[(
                0,
                Value::Text("f@height = @P.x * 2.0 + 1.0 + @Frame * 0.05;".to_string()),
            )],
        );
        let right_value = block(
            &mut graph,
            NodeKind::AttributeExpression,
            "right_value",
            [180.0, 130.0],
        );
        graph.connect(right, right_value, 0);
        set(
            &mut graph,
            right_value,
            &[(0, Value::Text("f@height = 3.0;".to_string()))],
        );
        let composite = block(
            &mut graph,
            NodeKind::AttributeComposite,
            "composite",
            [360.0, 0.0],
        );
        graph.connect(left_value, composite, 0);
        graph.connect(right_value, composite, 1);
        set(
            &mut graph,
            composite,
            &[
                (1, Value::Text("height".to_string())),
                (2, Value::Text("height".to_string())),
                (4, Value::Text("sum".to_string())),
                (5, Value::Enum(0)),
            ],
        );
        let fade = block(&mut graph, NodeKind::AttributeFade, "fade", [540.0, 0.0]);
        graph.connect(composite, fade, 0);
        set(
            &mut graph,
            fade,
            &[
                (0, Value::Text("sum".to_string())),
                (7, Value::Enum(0)),
                (9, Value::Float(-1.0)),
                (10, Value::Float(1.0)),
                (12, Value::Text("sum".to_string())),
            ],
        );
        let offset = block(
            &mut graph,
            NodeKind::AttributeFrameOffset,
            "offset",
            [720.0, 0.0],
        );
        graph.connect(fade, offset, 0);
        set(
            &mut graph,
            offset,
            &[
                (0, Value::Text("sum".to_string())),
                (2, Value::Float(-1.0)),
                (4, Value::Int(1)),
                (5, Value::Int(10)),
                (6, Value::Text("sum".to_string())),
            ],
        );
        graph.set_frame(5.0);
        graph.set_display(Some(offset));
        let result = graph.evaluate().expect("attribute chain cooks");
        assert_eq!(graph.frame, 5.0, "the graph frame is restored");
        let x_minus_one = result
            .positions
            .iter()
            .position(|p| (p.x + 1.0).abs() < 1e-4)
            .expect("grid point at x = -1");
        let x_one = result
            .positions
            .iter()
            .position(|p| (p.x - 1.0).abs() < 1e-4)
            .expect("grid point at x = 1");
        // Frame 5 offset -1 samples frame 4: height = x*2 + 1 + 0.2, plus 3
        // from the second input, so sum = x*2 + 4.2. The fade keeps x = -1
        // (ramp 0) and fades x = 1 fully to 0 (ramp 1).
        let sums = &result.attributes.floats["sum"];
        assert!(
            (sums[x_minus_one] - 2.2).abs() < 1e-4,
            "clamped point got {}",
            sums[x_minus_one]
        );
        assert!(sums[x_one].abs() < 1e-4, "faded end got {}", sums[x_one]);
        assert_eq!(
            result.detail_attributes.floats["frame_offset_source"][0],
            4.0
        );
        assert_eq!(
            result.detail_attributes.floats["frame_offset_current"][0],
            5.0
        );
        assert_eq!(
            result.detail_attributes.floats["frame_offset_clamped"][0],
            0.0
        );
        // A huge negative offset clamps to Start = 1: frame 1 sum at x = -1 is
        // (-2 + 1 + 0.05) + 3 = 2.05.
        set(&mut graph, offset, &[(2, Value::Float(-100.0))]);
        let clamped = graph.evaluate().expect("clamped chain cooks");
        let sums = &clamped.attributes.floats["sum"];
        assert!(
            (sums[x_minus_one] - 2.05).abs() < 2e-3,
            "clamped offset got {}",
            sums[x_minus_one]
        );
        assert_eq!(
            clamped.detail_attributes.floats["frame_offset_source"][0],
            1.0
        );
        assert_eq!(
            clamped.detail_attributes.floats["frame_offset_clamped"][0],
            1.0
        );
        assert_eq!(graph.frame, 5.0);
        // A lonely node reports its missing input.
        let mut lonely = Graph::new();
        let empty = lonely.add_node(NodeKind::AttributeFrameOffset, [0.0, 0.0]);
        lonely.set_display(Some(empty));
        let geometry = lonely.evaluate().expect("empty offset still cooks");
        assert!(geometry.is_empty());
        assert!(
            crate::cook::error_for("Attribute Frame Offset")
                .unwrap_or_default()
                .contains("input is not connected")
        );
    }

    #[test]
    fn old_attribute_fade_and_composite_scenes_migrate_to_the_new_layout() {
        let old_fade = Values(vec![
            Value::Text("height".to_string()),
            Value::Float(0.0),
            Value::Float(2.0),
        ]);
        let fade = migrate_scene_params(NodeKind::AttributeFade, 1, old_fade);
        assert_eq!(fade.string(0), "height");
        assert_eq!(fade.ev(1), 0, "point class");
        assert_eq!(fade.ev(2), 0, "constant target zero");
        assert_eq!(fade.ev(6), 1, "radial falloff from a point");
        assert_eq!(fade.f(9), 0.0);
        assert_eq!(fade.f(10), 2.0);
        assert!(matches!(fade.0[11], Value::Ramp(_)));
        // The migrated fade still fades radially toward zero: the corner at
        // distance sqrt(2) loses sqrt(2)/2 of its value and the centre keeps it.
        let mut geo = crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), 2);
        let count = geo.point_count();
        geo.attributes
            .floats
            .insert("height".to_string(), vec![10.0; count]);
        crate::cook::begin("old_fade");
        let faded = nodes::evaluate(NodeKind::AttributeFade, &[Some(&geo)], &fade);
        crate::cook::end();
        let corner = 10.0 * (1.0 - std::f32::consts::SQRT_2 * 0.5);
        assert!(
            (faded.attributes.floats["height"][0] - corner).abs() < 1e-3,
            "corner got {}",
            faded.attributes.floats["height"][0]
        );
        let center = geo
            .positions
            .iter()
            .position(|p| p.length() < 1e-5)
            .unwrap();
        assert_eq!(faded.attributes.floats["height"][center], 10.0);

        let old_composite = Values(vec![
            Value::Text("x".to_string()),
            Value::Text("y".to_string()),
            Value::Text("z".to_string()),
            Value::Text("v".to_string()),
        ]);
        let composite = migrate_scene_params(NodeKind::AttributeComposite, 1, old_composite);
        assert_eq!(composite.ev(0), 8, "Compose XYZ");
        assert_eq!(composite.string(1), "x");
        assert_eq!(composite.string(2), "y");
        assert_eq!(composite.string(3), "z");
        assert_eq!(composite.string(4), "v");
        let mut comp_geo = crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), 2);
        let count = comp_geo.point_count();
        comp_geo
            .attributes
            .floats
            .insert("x".to_string(), vec![1.0; count]);
        comp_geo
            .attributes
            .floats
            .insert("y".to_string(), vec![2.0; count]);
        comp_geo
            .attributes
            .floats
            .insert("z".to_string(), vec![3.0; count]);
        crate::cook::begin("old_comp");
        let composed =
            nodes::evaluate(NodeKind::AttributeComposite, &[Some(&comp_geo)], &composite);
        crate::cook::end();
        assert_eq!(
            composed.attributes.vectors["v"][0],
            glam::Vec3::new(1.0, 2.0, 3.0)
        );
        // Current-version layouts pass through untouched.
        let fresh = nodes::defaults(NodeKind::AttributeComposite);
        let same = migrate_scene_params(NodeKind::AttributeComposite, 2, fresh.clone());
        assert_eq!(same, fresh);
    }

    #[test]
    fn cache_keeps_memory_frames_and_read_only_misses_report() {
        let mut graph = Graph::new();
        let source = grid(&mut graph, "grid", 1);
        let transform = graph.add_node(NodeKind::Transform, [180.0, 0.0]);
        graph.connect(source, transform, 0);
        graph.node_mut(transform).unwrap().expr = vec![(0, "$F * 2".to_string())];
        graph.touch(transform);
        let cache = graph.add_node(NodeKind::Cache, [360.0, 0.0]);
        graph.connect(transform, cache, 0);
        graph.set_display(Some(cache));
        // Store frame 2 under cache key 2, then scrub to frame 7 with the same
        // Cache parameters: the stored geometry comes back, not frame 7.
        set(
            &mut graph,
            cache,
            &[
                (0, Value::Enum(0)),
                (2, Value::Enum(0)),
                (3, Value::Int(0)),
                (4, Value::Int(2)),
            ],
        );
        graph.set_frame(2.0);
        let cooked = graph.evaluate().expect("cache cooks");
        assert!((cooked.positions[0].x - 3.0).abs() < 1e-4);
        graph.set_frame(7.0);
        let hit = graph.evaluate().expect("cache hit cooks");
        assert!((hit.positions[0].x - 3.0).abs() < 1e-4);
        // Read Only on a missing memory frame reports the miss and is empty.
        set(
            &mut graph,
            cache,
            &[(2, Value::Enum(2)), (4, Value::Int(99))],
        );
        let miss = graph.evaluate().expect("read-only miss cooks");
        assert!(miss.is_empty());
        assert!(
            crate::cook::error_for("Cache")
                .unwrap_or_default()
                .contains("not in the memory cache")
        );
        // Disk storage writes and reads a frame through the cache folder.
        let directory =
            std::env::temp_dir().join(format!("stream-cache-test-{}", std::process::id()));
        let directory_text = directory.to_string_lossy().to_string();
        let _ = std::fs::remove_dir_all(&directory);
        set(
            &mut graph,
            cache,
            &[
                (0, Value::Enum(1)),
                (1, Value::Text(directory_text.clone())),
                (2, Value::Enum(0)),
                (3, Value::Int(0)),
                (4, Value::Int(5)),
            ],
        );
        graph.set_frame(5.0);
        let disk = graph.evaluate().expect("disk cache writes");
        assert!((disk.positions[0].x - 9.0).abs() < 1e-4);
        assert!(directory.join("sim.0005.sim").exists());
        // Editing upstream clears the memory cache but the disk file stays.
        set(&mut graph, transform, &[]);
        graph.node_mut(transform).unwrap().expr = vec![(0, "100".to_string())];
        graph.touch(transform);
        let reread = graph.evaluate().expect("disk cache reads");
        assert!((reread.positions[0].x - 9.0).abs() < 1e-4);
        let _ = std::fs::remove_dir_all(&directory);
        // Missing input reports clearly.
        let mut lonely = Graph::new();
        let empty = lonely.add_node(NodeKind::Cache, [0.0, 0.0]);
        lonely.set_display(Some(empty));
        let geometry = lonely.evaluate().expect("empty cache cooks");
        assert!(geometry.is_empty());
        assert!(
            crate::cook::error_for("Cache")
                .unwrap_or_default()
                .contains("input is not connected")
        );
    }

    #[test]
    fn object_merge_references_titles_wildcards_nested_paths_and_reports_errors() {
        let mut graph = Graph::new();
        let a = grid(&mut graph, "grid_src", 1); // 4 points
        let b = graph.add_node(NodeKind::Box, [180.0, 0.0]);
        graph.node_mut(b).unwrap().title = "box_src".to_string();
        graph.touch(b);
        let merge = graph.add_node(NodeKind::ObjectMerge, [360.0, 0.0]);
        graph.set_display(Some(merge));
        set(
            &mut graph,
            merge,
            &[
                (0, Value::Text("grid_src box_src".to_string())),
                (1, Value::Bool(false)),
            ],
        );
        let merged = graph.evaluate().expect("object merge cooks");
        let box_points = graph.evaluate_node(b).unwrap().point_count();
        assert_eq!(merged.point_count(), 4 + box_points);
        // Wildcards match every title with the suffix.
        set(
            &mut graph,
            merge,
            &[
                (0, Value::Text("*_src".to_string())),
                (1, Value::Bool(false)),
            ],
        );
        let wild = graph.evaluate().expect("wildcard merge cooks");
        assert_eq!(wild.point_count(), 4 + box_points);
        // /obj/ paths and whitespace separated lists resolve the same node.
        set(
            &mut graph,
            merge,
            &[
                (0, Value::Text("/obj/grid_src".to_string())),
                (1, Value::Bool(false)),
            ],
        );
        let single = graph.evaluate().expect("/obj path cooks");
        assert_eq!(single.point_count(), 4);
        // Use Input adds the connected input; Offset moves the result.
        graph.connect(a, merge, 0);
        set(
            &mut graph,
            merge,
            &[
                (0, Value::Text("box_src".to_string())),
                (1, Value::Bool(true)),
                (2, Value::Enum(1)),
                (3, Value::Vec3(glam::Vec3::new(10.0, 0.0, 0.0))),
            ],
        );
        let offset = graph.evaluate().expect("offset merge cooks");
        assert_eq!(offset.point_count(), 4 + box_points);
        assert!(offset.positions.iter().all(|p| p.x >= 3.0 - 1e-3));
        // A missing object is reported, not silently ignored.
        set(
            &mut graph,
            merge,
            &[
                (0, Value::Text("nope".to_string())),
                (1, Value::Bool(false)),
            ],
        );
        let missing = graph.evaluate().expect("missing object still cooks");
        assert!(missing.is_empty());
        assert!(
            crate::cook::error_for("Object Merge")
                .unwrap_or_default()
                .contains("`nope` was not found")
        );
        // Self reference reports a cycle error.
        let mut cyclic = Graph::new();
        let om = cyclic.add_node(NodeKind::ObjectMerge, [0.0, 0.0]);
        cyclic.node_mut(om).unwrap().title = "om".to_string();
        cyclic.touch(om);
        cyclic.set_display(Some(om));
        set(
            &mut cyclic,
            om,
            &[(0, Value::Text("om".to_string())), (1, Value::Bool(false))],
        );
        let self_merge = cyclic.evaluate().expect("self reference cooks empty");
        assert!(self_merge.is_empty());
        assert!(
            crate::cook::error_for("om")
                .unwrap_or_default()
                .contains("cannot merge itself")
        );
        // A downstream reference (om -> down, om references down) is a cycle.
        let down = cyclic.add_node(NodeKind::Transform, [180.0, 0.0]);
        cyclic.node_mut(down).unwrap().title = "down".to_string();
        cyclic.touch(down);
        cyclic.connect(om, down, 0);
        cyclic.set_display(Some(down));
        set(
            &mut cyclic,
            om,
            &[
                (0, Value::Text("down".to_string())),
                (1, Value::Bool(false)),
            ],
        );
        let _ = cyclic.evaluate();
        assert!(
            crate::cook::error_for("om")
                .unwrap_or_default()
                .contains("reference cycle through `down`")
        );
        // Nested path: sub/Grid resolves a node in a subnet's child network.
        let mut nested = Graph::new();
        let subnet = nested.add_node(NodeKind::Subnet, [0.0, 0.0]);
        nested.node_mut(subnet).unwrap().title = "sub".to_string();
        nested.touch(subnet);
        if let Some(child) = nested.subnet_mut(subnet) {
            child.add_node(NodeKind::Grid, [180.0, 0.0]);
        }
        let outer = nested.add_node(NodeKind::ObjectMerge, [180.0, 0.0]);
        nested.set_display(Some(outer));
        set(
            &mut nested,
            outer,
            &[
                (0, Value::Text("sub/Grid".to_string())),
                (1, Value::Bool(false)),
            ],
        );
        let from_child = nested.evaluate().expect("nested reference cooks");
        assert!(from_child.point_count() > 4);
        set(
            &mut nested,
            outer,
            &[
                (0, Value::Text("sub/Nope".to_string())),
                (1, Value::Bool(false)),
            ],
        );
        let _ = nested.evaluate();
        assert!(
            crate::cook::error_for("Object Merge")
                .unwrap_or_default()
                .contains("`Nope` was not found inside `sub`")
        );
        // With no input and no objects there is a clear error.
        let mut bare = Graph::new();
        let bare_om = bare.add_node(NodeKind::ObjectMerge, [0.0, 0.0]);
        bare.set_display(Some(bare_om));
        let empty = bare.evaluate().expect("bare object merge cooks empty");
        assert!(empty.is_empty());
        assert!(
            crate::cook::error_for("Object Merge")
                .unwrap_or_default()
                .contains("name an object or connect an input")
        );
    }

    #[test]
    fn switch_expression_selects_by_frame_and_reports_missing_inputs() {
        let mut graph = Graph::new();
        let small = grid(&mut graph, "small", 1); // 4 points
        let big = graph.add_node(NodeKind::Box, [0.0, 120.0]);
        graph.node_mut(big).unwrap().title = "big".to_string();
        graph.touch(big);
        let switch = graph.add_node(NodeKind::Switch, [240.0, 60.0]);
        graph.connect(small, switch, 0);
        graph.connect(big, switch, 1);
        set(
            &mut graph,
            switch,
            &[
                (0, Value::Int(2)),
                (1, Value::Int(0)),
                (2, Value::Enum(1)),
                (3, Value::Text("$F / 4".to_string())),
            ],
        );
        graph.set_display(Some(switch));
        graph.set_frame(1.0);
        assert_eq!(graph.evaluate().unwrap().point_count(), 4);
        graph.set_frame(5.0);
        let frame_five = graph.evaluate().unwrap();
        assert!(
            frame_five.point_count() > 4,
            "Switch follows the frame expression"
        );
        // An expression that cannot be parsed keeps the stored index and reports.
        set(&mut graph, switch, &[(3, Value::Text("$F +".to_string()))]);
        let _ = graph.evaluate().unwrap();
        assert!(
            crate::cook::error_for("Switch")
                .unwrap_or_default()
                .contains("expression")
        );
        // A missing selected input is reported with the human input number.
        graph.set_frame(1.0);
        graph.disconnect_slot(switch, 1);
        set(
            &mut graph,
            switch,
            &[(2, Value::Enum(0)), (1, Value::Int(1))],
        );
        let _ = graph.evaluate().unwrap();
        assert!(
            crate::cook::error_for("Switch")
                .unwrap_or_default()
                .contains("input 2 is not connected")
        );
    }

    #[test]
    fn merge_null_file_and_blend_report_missing_inputs_clearly() {
        let mut graph = Graph::new();
        let merge = graph.add_node(NodeKind::Merge, [0.0, 0.0]);
        graph.set_display(Some(merge));
        assert!(graph.evaluate().expect("merge cooks empty").is_empty());
        assert!(
            crate::cook::error_for("Merge")
                .unwrap_or_default()
                .contains("connect at least one input")
        );
        let null = graph.add_node(NodeKind::Null, [0.0, 120.0]);
        graph.set_display(Some(null));
        assert!(graph.evaluate().expect("null cooks empty").is_empty());
        assert!(
            crate::cook::error_for("Null")
                .unwrap_or_default()
                .contains("input is not connected")
        );
        // File reports a missing path, and can be set to empty geometry quietly.
        let file = graph.add_node(NodeKind::File, [0.0, 240.0]);
        graph.set_display(Some(file));
        set(
            &mut graph,
            file,
            &[
                (
                    0,
                    Value::Text("definitely_missing_stream_test.bgeo".to_string()),
                ),
                (1, Value::Enum(0)),
            ],
        );
        assert!(graph.evaluate().expect("file cooks empty").is_empty());
        assert!(
            crate::cook::error_for("File")
                .unwrap_or_default()
                .starts_with("File: ")
        );
        set(&mut graph, file, &[(1, Value::Enum(1))]);
        let quiet = graph.evaluate().expect("quiet file cooks empty");
        assert!(quiet.is_empty());
        assert!(crate::cook::error_for("File").is_none());
        // Blend with a missing input B passes input A through and reports.
        let mut blend_graph = Graph::new();
        let grid_id = grid(&mut blend_graph, "grid", 1);
        let blend = blend_graph.add_node(NodeKind::Blend, [180.0, 0.0]);
        blend_graph.connect(grid_id, blend, 0);
        blend_graph.set_display(Some(blend));
        let passthrough = blend_graph.evaluate().expect("blend cooks");
        assert_eq!(passthrough.point_count(), 4);
        assert!(
            crate::cook::error_for("Blend")
                .unwrap_or_default()
                .contains("input B is not connected")
        );
        // Blend with both inputs mixes the positions at Mix.
        let moved = blend_graph.add_node(NodeKind::Transform, [0.0, 120.0]);
        blend_graph.connect(grid_id, moved, 0);
        set(
            &mut blend_graph,
            moved,
            &[(0, Value::Vec3(glam::Vec3::new(0.0, 4.0, 0.0)))],
        );
        blend_graph.connect(moved, blend, 1);
        set(&mut blend_graph, blend, &[(0, Value::Float(0.5))]);
        let mixed = blend_graph.evaluate().expect("blend mixes");
        assert!((mixed.positions[0].y - 2.0).abs() < 1e-4);
    }

    #[test]
    fn foreach_modes_metadata_piece_attribute_and_missing_input() {
        let mut graph = Graph::new();
        let source = grid(&mut graph, "grid", 1); // 4 points
        let foreach = graph.add_node(NodeKind::ForEach, [180.0, 0.0]);
        graph.connect(source, foreach, 0);
        graph.set_display(Some(foreach));
        // Iterate Points with Start 2 and a custom piece attribute.
        set(
            &mut graph,
            foreach,
            &[
                (0, Value::Enum(0)),
                (1, Value::Text(String::new())),
                (2, Value::Bool(true)),
                (3, Value::Int(3)),
                (4, Value::Int(2)),
                (5, Value::Text("pid".to_string())),
            ],
        );
        let points = graph.evaluate().expect("point loop cooks");
        assert_eq!(points.point_count(), 4);
        assert_eq!(
            points.attributes.floats["iteration"],
            vec![2.0, 3.0, 4.0, 5.0]
        );
        assert_eq!(points.attributes.floats["iteration_count"], vec![4.0; 4]);
        assert_eq!(points.attributes.floats["pid"], vec![2.0, 3.0, 4.0, 5.0]);
        // Iterate Iterations merges one copy per iteration.
        set(
            &mut graph,
            foreach,
            &[
                (0, Value::Enum(3)),
                (2, Value::Bool(true)),
                (3, Value::Int(3)),
                (4, Value::Int(0)),
            ],
        );
        let copies = graph.evaluate().expect("iteration loop cooks");
        assert_eq!(copies.point_count(), 12);
        assert_eq!(copies.attributes.floats["iteration_count"], vec![3.0; 12]);
        // Merge Results off keeps the last iteration's result only.
        set(&mut graph, foreach, &[(2, Value::Bool(false))]);
        let last = graph.evaluate().expect("last iteration cooks");
        assert_eq!(last.point_count(), 4);
        assert!(
            last.attributes.floats["iteration"]
                .iter()
                .all(|v| *v == 2.0)
        );
        // Feedback loops chain the body result into the next iteration.
        let mut feedback = Graph::new();
        let grid_id = grid(&mut feedback, "grid", 1);
        let loop_node = feedback.add_node(NodeKind::ForEach, [180.0, 0.0]);
        feedback.connect(grid_id, loop_node, 0);
        {
            let child = feedback.subnet_mut(loop_node).expect("For-Each child");
            let input = child.g.node_indices().next().expect("Subnet Input");
            let lift = child.add_node(NodeKind::Transform, [180.0, 0.0]);
            child.node_mut(lift).unwrap().params.0[0] = Value::Vec3(glam::Vec3::new(0.0, 1.0, 0.0));
            child.touch(lift);
            child.connect(input, lift, 0);
            child.set_display(Some(lift));
        }
        set(
            &mut feedback,
            loop_node,
            &[
                (0, Value::Enum(4)),
                (2, Value::Bool(false)),
                (3, Value::Int(4)),
            ],
        );
        feedback.set_display(Some(loop_node));
        let chained = feedback.evaluate().expect("feedback loop cooks");
        assert_eq!(chained.point_count(), 4);
        assert!(chained.positions.iter().all(|p| (p.y - 4.0).abs() < 1e-4));
        assert!(
            chained.attributes.floats["iteration"]
                .iter()
                .all(|v| *v == 3.0)
        );
        // Missing input is a clear error, not a silent empty result.
        let mut lonely = Graph::new();
        let empty = lonely.add_node(NodeKind::ForEach, [0.0, 0.0]);
        lonely.set_display(Some(empty));
        let geometry = lonely.evaluate().expect("empty loop cooks empty");
        assert!(geometry.is_empty());
        assert!(
            crate::cook::error_for("For-Each")
                .unwrap_or_default()
                .contains("input is not connected")
        );
    }

    #[test]
    fn blocks_in_a_subnet_run_for_each_feedback_and_compile_with_metadata() {
        // For-Each block: Subnet Input -> Block Begin -> Block End (display).
        let mut graph = Graph::new();
        let source = grid(&mut graph, "grid", 1);
        let subnet = graph.add_node(NodeKind::Subnet, [180.0, 0.0]);
        graph.node_mut(subnet).unwrap().title = "loop".to_string();
        graph.connect(source, subnet, 0);
        graph.set_display(Some(subnet));
        {
            let child = graph.subnet_mut(subnet).expect("subnet child");
            let input = child.g.node_indices().next().expect("Subnet Input");
            let begin = block(child, NodeKind::BlockBegin, "begin", [180.0, 0.0]);
            set(
                child,
                begin,
                &[
                    (0, Value::Enum(0)),
                    (1, Value::Enum(0)),
                    (3, Value::Int(0)),
                    (6, Value::Text("outer".to_string())),
                ],
            );
            let end = block(child, NodeKind::BlockEnd, "end", [360.0, 0.0]);
            set(
                child,
                end,
                &[(0, Value::Enum(0)), (1, Value::Text(String::new()))],
            );
            child.connect(input, begin, 0);
            child.connect(begin, end, 0);
            child.set_display(Some(end));
        }
        let foreach = graph.evaluate().expect("For-Each block cooks");
        assert_eq!(foreach.point_count(), 4);
        assert_eq!(
            foreach.attributes.floats["outer_iteration"],
            vec![0.0, 1.0, 2.0, 3.0]
        );
        assert_eq!(
            foreach.attributes.floats["outer_iteration_count"],
            vec![4.0; 4]
        );
        assert_eq!(foreach.attributes.floats["piece"], vec![0.0, 1.0, 2.0, 3.0]);
        assert!(crate::cook::error_for("loop").is_none());

        // Compile block: Block End overrides the metadata prefix and stamps
        // the output as compiled.
        {
            let child = graph.subnet_mut(subnet).expect("subnet child");
            let begin = child
                .g
                .node_indices()
                .find(|id| {
                    child
                        .node(*id)
                        .is_some_and(|n| n.kind == NodeKind::BlockBegin)
                })
                .unwrap();
            set(
                child,
                begin,
                &[
                    (0, Value::Enum(2)),
                    (1, Value::Enum(0)),
                    (6, Value::Text("c".to_string())),
                ],
            );
            let end = child
                .g
                .node_indices()
                .find(|id| {
                    child
                        .node(*id)
                        .is_some_and(|n| n.kind == NodeKind::BlockEnd)
                })
                .unwrap();
            set(child, end, &[(0, Value::Enum(0))]);
        }
        let compiled = graph.evaluate().expect("compile block cooks");
        assert_eq!(compiled.point_count(), 4);
        assert_eq!(compiled.attributes.floats["compiled"], vec![1.0; 4]);
        assert_eq!(
            compiled.attributes.floats["c_iteration"],
            vec![0.0, 1.0, 2.0, 3.0]
        );

        // Feedback block: Subnet Input -> Block Begin -> Transform -> Block End.
        let mut feedback = Graph::new();
        let grid_id = grid(&mut feedback, "grid", 1);
        let subnet = feedback.add_node(NodeKind::Subnet, [180.0, 0.0]);
        feedback.node_mut(subnet).unwrap().title = "feedback".to_string();
        feedback.connect(grid_id, subnet, 0);
        feedback.set_display(Some(subnet));
        {
            let child = feedback.subnet_mut(subnet).expect("subnet child");
            let input = child.g.node_indices().next().expect("Subnet Input");
            let begin = block(child, NodeKind::BlockBegin, "begin", [180.0, 0.0]);
            set(
                child,
                begin,
                &[
                    (0, Value::Enum(1)),
                    (2, Value::Int(5)),
                    (6, Value::Text("fb".to_string())),
                ],
            );
            let lift = child.add_node(NodeKind::Transform, [360.0, 0.0]);
            child.node_mut(lift).unwrap().params.0[0] =
                Value::Vec3(glam::Vec3::new(0.0, 1.0, -0.5));
            child.touch(lift);
            let end = block(child, NodeKind::BlockEnd, "end", [540.0, 0.0]);
            set(
                child,
                end,
                &[(0, Value::Enum(1)), (1, Value::Text(String::new()))],
            );
            child.connect(input, begin, 0);
            child.connect(begin, lift, 0);
            child.connect(lift, end, 0);
            child.set_display(Some(end));
        }
        let chained = feedback.evaluate().expect("feedback block cooks");
        assert_eq!(chained.point_count(), 4);
        assert!(chained.positions.iter().all(|p| (p.y - 5.0).abs() < 1e-4));
        assert_eq!(chained.attributes.floats["fb_iteration"], vec![4.0; 4]);
        assert_eq!(
            chained.attributes.floats["fb_iteration_count"],
            vec![5.0; 4]
        );
        // Disabling Block Begin turns the Subnet back into a plain pass-through.
        {
            let child = feedback.subnet_mut(subnet).expect("subnet child");
            let begin = child
                .g
                .node_indices()
                .find(|id| {
                    child
                        .node(*id)
                        .is_some_and(|n| n.kind == NodeKind::BlockBegin)
                })
                .unwrap();
            set(child, begin, &[(7, Value::Bool(false))]);
        }
        let plain = feedback.evaluate().expect("disabled block cooks");
        assert_eq!(plain.point_count(), 4);
        // With Block Begin disabled the network cooks once like a plain Subnet.
        assert!(plain.positions.iter().all(|p| (p.y - 1.0).abs() < 1e-4));
        // A Feedback block with Gather = Merge Results gathers every state.
        {
            let child = feedback.subnet_mut(subnet).expect("subnet child");
            let begin = child
                .g
                .node_indices()
                .find(|id| {
                    child
                        .node(*id)
                        .is_some_and(|n| n.kind == NodeKind::BlockBegin)
                })
                .unwrap();
            set(child, begin, &[(7, Value::Bool(true))]);
            let end = child
                .g
                .node_indices()
                .find(|id| {
                    child
                        .node(*id)
                        .is_some_and(|n| n.kind == NodeKind::BlockEnd)
                })
                .unwrap();
            set(child, end, &[(0, Value::Enum(0))]);
        }
        let gathered = feedback.evaluate().expect("gathered feedback cooks");
        assert_eq!(gathered.point_count(), 20);
    }

    #[test]
    fn nested_blocks_keep_each_levels_metadata_apart() {
        let mut graph = Graph::new();
        let source = grid(&mut graph, "grid", 1); // 4 points
        let outer = graph.add_node(NodeKind::Subnet, [180.0, 0.0]);
        graph.node_mut(outer).unwrap().title = "outer".to_string();
        graph.connect(source, outer, 0);
        graph.set_display(Some(outer));
        {
            let child = graph.subnet_mut(outer).expect("outer child");
            let input = child.g.node_indices().next().expect("Subnet Input");
            let begin = block(child, NodeKind::BlockBegin, "outer_begin", [180.0, 0.0]);
            set(
                child,
                begin,
                &[
                    (0, Value::Enum(0)),
                    (1, Value::Enum(0)),
                    (6, Value::Text("outer".to_string())),
                ],
            );
            let inner = child.add_node(NodeKind::Subnet, [360.0, 0.0]);
            child.node_mut(inner).unwrap().title = "inner".to_string();
            child.touch(inner);
            {
                let inner_child = child.subnet_mut(inner).expect("inner child");
                let inner_input = inner_child.g.node_indices().next().expect("Subnet Input");
                let inner_begin = block(
                    inner_child,
                    NodeKind::BlockBegin,
                    "inner_begin",
                    [180.0, 0.0],
                );
                set(
                    inner_child,
                    inner_begin,
                    &[
                        (0, Value::Enum(0)),
                        (1, Value::Enum(3)),
                        (2, Value::Int(2)),
                        (6, Value::Text("inner".to_string())),
                    ],
                );
                let inner_end = block(inner_child, NodeKind::BlockEnd, "inner_end", [360.0, 0.0]);
                set(inner_child, inner_end, &[(0, Value::Enum(0))]);
                inner_child.connect(inner_input, inner_begin, 0);
                inner_child.connect(inner_begin, inner_end, 0);
                inner_child.set_display(Some(inner_end));
            }
            let end = block(child, NodeKind::BlockEnd, "outer_end", [540.0, 0.0]);
            set(child, end, &[(0, Value::Enum(0))]);
            child.connect(input, begin, 0);
            child.connect(begin, inner, 0);
            child.connect(inner, end, 0);
            child.set_display(Some(end));
        }
        let geometry = graph.evaluate().expect("nested blocks cook");
        // 4 outer pieces x 2 inner iterations.
        assert_eq!(geometry.point_count(), 8);
        assert_eq!(
            geometry.attributes.floats["outer_iteration"],
            vec![0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0]
        );
        assert_eq!(
            geometry.attributes.floats["outer_iteration_count"],
            vec![4.0; 8]
        );
        assert_eq!(
            geometry.attributes.floats["inner_iteration"],
            vec![0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0]
        );
        assert_eq!(
            geometry.attributes.floats["inner_iteration_count"],
            vec![2.0; 8]
        );
    }

    #[test]
    fn incremental_loops_report_progress_resume_and_cancel() {
        crate::loops::clear_progress();
        let mut graph = Graph::new();
        let source = grid(&mut graph, "grid", 2); // 9 points
        let foreach = graph.add_node(NodeKind::ForEach, [180.0, 0.0]);
        graph.node_mut(foreach).unwrap().title = "slow".to_string();
        graph.touch(foreach);
        graph.connect(source, foreach, 0);
        graph.set_display(Some(foreach));
        set(
            &mut graph,
            foreach,
            &[
                (0, Value::Enum(0)),
                (2, Value::Bool(true)),
                (3, Value::Int(3)),
                (4, Value::Int(0)),
            ],
        );
        graph.incremental_loops = true;
        graph.loop_budget = 3;
        assert!(
            graph.evaluate().is_none(),
            "first batch pauses without a result"
        );
        assert!(graph.loop_pending());
        let progress = crate::loops::progress().expect("progress while pending");
        assert!(progress.pending);
        assert_eq!(progress.title, "slow");
        assert_eq!((progress.done, progress.total), (3, 9));
        assert!(graph.evaluate().is_none());
        assert_eq!(crate::loops::progress().unwrap().done, 6);
        let done = graph.evaluate().expect("last batch returns the geometry");
        assert_eq!(done.point_count(), 9);
        assert_eq!(done.attributes.floats["iteration_count"], vec![9.0; 9]);
        assert!(!graph.loop_pending());
        assert!(crate::loops::progress().is_none());
        // A finished loop is memoized like any other cook.
        let runs = graph.evaluate_runs;
        let again = graph.evaluate().expect("memo hit");
        assert_eq!(again.point_count(), 9);
        assert_eq!(graph.evaluate_runs, runs);

        // Cancel stops at the current iteration and returns the partial result.
        crate::loops::clear_progress();
        set(&mut graph, foreach, &[(4, Value::Int(1))]); // restart the loop
        let _during = graph.evaluate();
        assert!(graph.loop_pending());
        assert_eq!(crate::loops::progress().unwrap().done, 3);
        crate::loops::cancel();
        let partial = graph.evaluate().expect("cancel returns the partial result");
        assert_eq!(partial.point_count(), 3);
        assert_eq!(partial.attributes.floats["iteration"], vec![1.0, 2.0, 3.0]);
        assert!(!graph.loop_pending());
        let note = crate::loops::progress().expect("cancel note stays visible");
        assert!(note.cancelled && !note.pending);
        assert_eq!((note.done, note.total), (3, 9));
        // Synchronous mode runs the whole loop in one call.
        crate::loops::clear_progress();
        graph.incremental_loops = false;
        set(&mut graph, foreach, &[(4, Value::Int(0))]);
        let all = graph.evaluate().expect("synchronous loop finishes");
        assert_eq!(all.point_count(), 9);
    }

    #[test]
    fn node_versions_migrate_old_scene_parameters_and_round_trip() {
        // A v0.9 scene: three nodes with version 0 (the field did not exist).
        let scene = r#"{
            "app": "stream",
            "version": 3,
            "nodes": [
                {"title": "grid", "kind": "Grid", "params": [{"Vec3": [2.0, 0.0, 2.0]}, {"Int": 1}], "pos": [0.0, 0.0]},
                {"title": "old_expr", "kind": "AttributeExpression", "params": [{"Text": "height"}, {"Float": 2.0}, {"Float": 1.0}], "pos": [180.0, 0.0]},
                {"title": "old_cast", "kind": "AttributeCast", "params": [{"Text": "height"}, {"Enum": 0}], "pos": [360.0, 0.0]},
                {"title": "old_group", "kind": "GroupExpression", "params": [{"Text": "grp"}, {"Text": "height"}, {"Float": 0.5}], "pos": [540.0, 0.0]}
            ],
            "edges": [
                {"from": 0, "to": 1, "slot": 0},
                {"from": 1, "to": 2, "slot": 0},
                {"from": 2, "to": 3, "slot": 0}
            ],
            "display": 3
        }"#;
        let (mut graph, _) = Graph::from_scene_json(scene).expect("old scene loads");
        let nodes = graph.nodes();
        let by_title = |graph: &Graph, title: &str| {
            graph
                .nodes()
                .into_iter()
                .find(|id| graph.node(*id).is_some_and(|node| node.title == title))
                .unwrap()
        };
        let expr = by_title(&graph, "old_expr");
        let cast = by_title(&graph, "old_cast");
        let group = by_title(&graph, "old_group");
        let _ = nodes;
        let expr_node = graph.node(expr).unwrap();
        assert_eq!(expr_node.version, 2);
        assert_eq!(expr_node.params.string(0), "@height = @height * 2 + 1;");
        assert_eq!(expr_node.params.ev(1), 0);
        assert!(matches!(expr_node.params.0[3], Value::Ramp(_)));
        let cast_node = graph.node(cast).unwrap();
        assert_eq!(cast_node.version, 2);
        assert_eq!(cast_node.params.string(0), "height");
        assert_eq!(cast_node.params.string(1), "");
        assert_eq!(
            cast_node.params.ev(2),
            1,
            "Float to Vector becomes To Type Vector"
        );
        let group_node = graph.node(group).unwrap();
        assert_eq!(group_node.version, 2);
        assert_eq!(group_node.params.string(0), "grp");
        assert_eq!(group_node.params.string(1), "@height > 0.5");
        // The migrated scene cooks: grid has no height attribute, so the old
        // expression reports an error instead of silently passing.
        let _ = graph.evaluate();
        assert!(crate::cook::error_for("old_expr").is_some());
        // New nodes carry the current version and keep it through a save.
        let fresh = grid(&mut graph, "paint", 1);
        let created = graph.node(fresh).unwrap();
        assert_eq!(
            created.version,
            crate::help::operator_version(NodeKind::Grid)
        );
        let json = graph
            .to_scene_json(&crate::anim::Playback::default())
            .expect("scene saves");
        let (loaded, _) = Graph::from_scene_json(&json).expect("scene loads");
        let loaded_expr = loaded
            .nodes()
            .into_iter()
            .find(|id| {
                loaded
                    .node(*id)
                    .is_some_and(|node| node.title == "old_expr")
            })
            .unwrap();
        assert_eq!(loaded.node(loaded_expr).unwrap().version, 2);
        assert!(matches!(
            loaded.node(loaded_expr).unwrap().params.0[3],
            Value::Ramp(_)
        ));
    }

    #[test]
    fn chop_export_drives_sop_and_obj_parameters_and_bake_writes_keys() {
        use crate::nodes::{NodeKind, Value};
        let mut graph = Graph::new();
        let shape = graph.add_node(NodeKind::Box, [0.0, 0.0]);
        let xform = graph.add_node(NodeKind::Transform, [240.0, 0.0]);
        graph.connect(shape, xform, 0);
        let object = graph.add_node(NodeKind::ObjXform, [240.0, 200.0]);
        graph.connect(shape, object, 0);
        graph.display = Some(xform);
        let xform_title = graph.node(xform).unwrap().title.clone();
        let object_title = graph.node(object).unwrap().title.clone();

        // A CHOP network with one constant channel, 24 samples at 24 Hz from
        // frame 1, so the channel covers frames 1 to 24.
        let net = graph.add_node(NodeKind::ChopNetwork, [0.0, 200.0]);
        let chop_graph = crate::chop::Graph {
            nodes: vec![crate::chop::ChopNode {
                id: 1,
                kind: "Constant".to_string(),
                name: "k".to_string(),
                inputs: vec![],
                values: vec![2.0],
                text: String::new(),
                vex: String::new(),
                channels: String::new(),
            }],
            output: Some(1),
        };
        {
            let node = graph.node_mut(net).unwrap();
            node.params.0[crate::chop::P_NAME] = Value::Text("motion".to_string());
            node.params.0[crate::chop::P_RATE] = Value::Float(24.0);
            node.params.0[crate::chop::P_COUNT] = Value::Int(24);
            node.params.0[crate::chop::P_FPS] = Value::Float(24.0);
            node.params.0[crate::chop::P_START] = Value::Int(1);
            node.params.0[crate::chop::P_GRAPH] = Value::Text(chop_graph.to_text());
        }

        // Validation errors name the missing node or parameter and leave the
        // graph untouched.
        let before = graph
            .node(net)
            .unwrap()
            .params
            .string(crate::chop::P_GRAPH)
            .to_string();
        let error = graph
            .set_chop_export(net, "missing.Translate.x", Some("k"))
            .unwrap_err();
        assert!(error.contains("no node named missing"), "{error}");
        let error = graph
            .set_chop_export(net, &format!("{xform_title}.Bogus"), Some("k"))
            .unwrap_err();
        assert!(error.contains("has no parameter named Bogus"), "{error}");
        let error = graph
            .set_chop_export(net, &format!("{xform_title}.Uniform scale.x"), Some("k"))
            .unwrap_err();
        assert!(error.contains("not a vector parameter"), "{error}");
        let error = graph
            .set_chop_export(net, "/obj/missing/child.Translate.x", Some("k"))
            .unwrap_err();
        assert!(
            error.contains("no node named child under /obj/missing"),
            "{error}"
        );
        assert_eq!(
            graph.node(net).unwrap().params.string(crate::chop::P_GRAPH),
            before,
            "a refused export changes nothing"
        );

        // Export the channel to a SOP Transform parameter and to an OBJ
        // (Xform object) parameter.
        graph
            .set_chop_export(net, &format!("{xform_title}.Translate.x"), Some("k"))
            .expect("SOP export");
        graph
            .set_chop_export(net, &format!("/obj/{object_title}.Translate.y"), Some("k"))
            .expect("OBJ export");
        graph.set_frame(1.0);
        let average = |geometry: &crate::geometry::Geometry| {
            let sum: glam::Vec3 = geometry.positions.iter().copied().sum();
            sum / geometry.point_count().max(1) as f32
        };
        let sop = average(&graph.evaluate_node(xform).expect("SOP evaluates"));
        let obj = average(&graph.evaluate_node(object).expect("OBJ evaluates"));
        assert!(
            (sop.x - 2.0).abs() < 1e-4,
            "SOP Translate.x is exported: {sop}"
        );
        assert!(
            (obj.y - 2.0).abs() < 1e-4,
            "OBJ Translate.y is exported: {obj}"
        );
        // The stored parameters are untouched.
        assert_eq!(graph.node(xform).unwrap().params.v(0), glam::Vec3::ZERO);
        assert_eq!(graph.node(object).unwrap().params.v(1), glam::Vec3::ZERO);

        // Bake into the Transform's Y (a vector parameter without a component
        // suffix receives the curve on all three components).
        let (keys, components) = graph
            .bake_chop_channel(
                net,
                Some("k"),
                &format!("{xform_title}.Translate"),
                crate::anim::Interpolation::Linear,
            )
            .expect("bake");
        assert_eq!(keys, 24, "one key per frame in the 24 sample range");
        assert_eq!(components, 3, "the vector parameter takes all three");
        let curve = graph
            .node(xform)
            .unwrap()
            .anim
            .get(&crate::anim::channel(0, 1))
            .expect("baked keys on Translate Y")
            .clone();
        assert_eq!(curve.keys.len(), 24);
        assert_eq!(curve.keys[0].frame, 1.0);
        assert_eq!(curve.keys.last().unwrap().frame, 24.0);
        for key in &curve.keys {
            assert!((key.value - 2.0).abs() < 1e-6);
            assert_eq!(key.interp, crate::anim::Interpolation::Linear);
        }
        // An unknown channel is refused by name.
        let error = graph
            .bake_chop_channel(
                net,
                Some("bogus"),
                &format!("{xform_title}.Translate.y"),
                crate::anim::Interpolation::Linear,
            )
            .unwrap_err();
        assert!(error.contains("no channel named bogus"), "{error}");

        // Remove the exports: the baked keys alone keep driving the parameter.
        let removed = graph.remove_chop_exports(net, "").expect("remove exports");
        assert_eq!(removed, 2);
        for frame in [1.0f32, 12.0, 30.0] {
            graph.set_frame(frame);
            let sop = average(&graph.evaluate_node(xform).expect("SOP evaluates"));
            let obj = average(&graph.evaluate_node(object).expect("OBJ evaluates"));
            assert!(
                (sop.x - 2.0).abs() < 1e-4
                    && (sop.y - 2.0).abs() < 1e-4
                    && (sop.z - 2.0).abs() < 1e-4,
                "baked keys drive Translate at frame {frame}: {sop}"
            );
            assert!(
                obj.y.abs() < 1e-4,
                "the removed OBJ export stops driving the object: {obj}"
            );
        }
    }

    #[test]
    fn lazy_evaluation_reports_zero_rebuilds_when_nothing_changed() {
        use crate::nodes::Value;
        let mut graph = Graph::new();
        let grid = graph.add_node(NodeKind::Grid, [0.0, 0.0]);
        let xform = graph.add_node(NodeKind::Transform, [180.0, 0.0]);
        graph.connect(grid, xform, 0);
        graph.display = Some(xform);

        // First cook runs both operators.
        let first = graph.evaluate().expect("first cook");
        assert_eq!(graph.rebuilds_this_frame(), 2);
        assert_eq!(graph.node_rebuilds_this_frame(grid), 1);
        assert_eq!(graph.node_rebuilds_this_frame(xform), 1);
        assert_eq!(graph.total_node_rebuilds(grid), 1);
        let grid_points = first.point_count();

        // Second cook on the same frame with nothing changed: zero rebuilds,
        // the memo returns the same geometry.
        let second = graph.evaluate().expect("second cook");
        assert_eq!(graph.rebuilds_this_frame(), 0);
        assert_eq!(graph.node_rebuilds_this_frame(grid), 0);
        assert_eq!(graph.node_rebuilds_this_frame(xform), 0);
        assert_eq!(graph.total_node_rebuilds(grid), 1);
        assert_eq!(graph.total_node_rebuilds(xform), 1);
        assert!(std::sync::Arc::ptr_eq(&first, &second));

        // Scrubbing a static branch still rebuilds nothing: both node
        // signatures are unchanged, so the cached geometry is reused.
        graph.set_frame(2.0);
        let moved = graph.evaluate().expect("frame 2 cook");
        assert_eq!(graph.rebuilds_this_frame(), 0);
        assert_eq!(moved.point_count(), grid_points);

        // Changing only the downstream parameter rebuilds only that node.
        graph.node_mut(xform).unwrap().params.0[0] = Value::Vec3(glam::Vec3::new(1.0, 0.0, 0.0));
        graph.touch(xform);
        let shifted = graph.evaluate().expect("after parameter edit");
        assert_eq!(graph.rebuilds_this_frame(), 1);
        assert_eq!(graph.node_rebuilds_this_frame(grid), 0);
        assert_eq!(graph.node_rebuilds_this_frame(xform), 1);
        assert_eq!(graph.total_node_rebuilds(grid), 1);
        assert_eq!(graph.total_node_rebuilds(xform), 2);
        assert!((shifted.positions[0].x - (first.positions[0].x + 1.0)).abs() < 1e-5);

        // And the next cook is quiet again until something changes.
        let _ = graph.evaluate().expect("steady cook");
        assert_eq!(graph.rebuilds_this_frame(), 0);
        let _ = graph.evaluate().expect("steady cook 2");
        assert_eq!(graph.rebuilds_this_frame(), 0);
    }

    #[test]
    fn geometry_model_keeps_hom_vex_bgeo_and_gltf_working() {
        use crate::geodata::{AttrType, AttrValue, GeoModel, GroupClass, PrimitiveLib};
        use glam::Vec3;
        let grid = crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), 2);
        let mut model = GeoModel::from_geometry(&grid);
        let points = model.point_count();
        model
            .point_attrs
            .define(
                "temp",
                AttrType::Float,
                Some(AttrValue::Float(1.5)),
                points,
                "temperature",
            )
            .unwrap();
        for point in 0..points {
            model
                .point_attrs
                .set("temp", point, AttrValue::Float(point as f32 + 2.0))
                .unwrap();
        }
        let prims = model.prim_count();
        model
            .prim_attrs
            .define(
                "panel",
                AttrType::String,
                Some(AttrValue::String("wood".to_string())),
                prims,
                "",
            )
            .unwrap();
        model
            .prim_attrs
            .set("panel", 0, AttrValue::String("metal".to_string()))
            .unwrap();
        let vertices = model.vertex_count();
        model
            .vertex_attrs
            .define(
                "corner",
                AttrType::Int,
                Some(AttrValue::Int(5)),
                vertices,
                "",
            )
            .unwrap();
        model
            .vertex_attrs
            .set("corner", 1, AttrValue::Int(8))
            .unwrap();
        model
            .detail_attrs
            .define(
                "author",
                AttrType::String,
                Some(AttrValue::String("stream".to_string())),
                1,
                "",
            )
            .unwrap();
        model
            .group_add_many(GroupClass::Point, "pins", &[0, 1])
            .unwrap();
        model.group_add(GroupClass::Prim, "first", 0).unwrap();
        model.group_add(GroupClass::Vertex, "vfirst", 0).unwrap();
        model.validate().unwrap();

        let shared = std::sync::Arc::new(model);
        let geo = shared
            .clone()
            .to_geometry_arc(&PrimitiveLib::builtin())
            .expect("model to geometry");
        assert!(geo.shared_model().is_some(), "the model handle is attached");
        assert!(
            geo.clone().shared_model().is_none(),
            "a legacy geometry clone drops the handle instead of going stale"
        );
        assert_eq!(geo.point_count(), points);
        assert_eq!(geo.logical_prim_count(), prims);
        assert_eq!(geo.attributes.floats["temp"][1], 3.0);
        assert_eq!(geo.prim_attributes.strings["panel"][0], "metal");
        assert_eq!(geo.vertex_attributes.ints["corner"][0], 5);
        assert_eq!(geo.detail_attributes.strings["author"][0], "stream");

        // VEX reads and writes the model's attributes through the geometry.
        let vexed = crate::vex::run_mode(
            "@temp += 10.0; @Cd = {1.0, 0.5, 0.0};",
            &geo,
            crate::vex::RunMode::Points,
        )
        .expect("VEX on model geometry");
        let vex_model = GeoModel::from_geometry(&vexed);
        assert_eq!(vex_model.point_attrs.get_f32("temp", 0), Some(12.0));
        assert_eq!(
            vex_model.point_attrs.get_vec3("Cd", 0),
            Some(Vec3::new(1.0, 0.5, 0.0))
        );
        assert_eq!(
            vex_model.prim_attrs.get_string("panel", 0).as_deref(),
            Some("metal")
        );

        // HOM (Python SOP) reads the model attributes and writes new ones.
        crate::python::init();
        let hom = crate::python::run_sop(
            "geo = hou.pwd().geometry()\ngeo.addAttrib(hou.attribType.Point, \"tag\", 0.0)\nfor index, point in enumerate(geo.points()):\n    p = point.position()\n    point.setPosition((p[0], p[1] + 1.0, p[2]))\n    point.setAttribValue(\"tag\", 7.0 + index)\n",
            &geo,
        )
        .expect("Python SOP on model geometry");
        let hom_model = GeoModel::from_geometry(&hom);
        assert!((hom.positions[0].y - (geo.positions[0].y + 1.0)).abs() < 1e-5);
        assert_eq!(hom_model.point_attrs.get_f32("tag", 0), Some(7.0));
        assert_eq!(hom_model.point_attrs.get_f32("tag", 2), Some(9.0));
        assert_eq!(hom_model.point_attrs.get_f32("temp", 3), Some(5.0));

        // .bgeo round trip keeps typed columns, groups and logical topology.
        let bytes = crate::bgeo::encode(&geo, false).expect("bgeo encode");
        let decoded = crate::bgeo::decode(&bytes, false).expect("bgeo decode");
        let bgeo_model = GeoModel::from_geometry(&decoded);
        assert_eq!(bgeo_model.point_count(), points);
        assert_eq!(bgeo_model.prim_count(), prims);
        assert_eq!(bgeo_model.point_attrs.get_f32("temp", 1), Some(3.0));
        assert_eq!(bgeo_model.point_attrs.ty("temp"), Some(AttrType::Float));
        assert_eq!(
            bgeo_model.prim_attrs.get_string("panel", 0).as_deref(),
            Some("metal")
        );
        assert_eq!(bgeo_model.vertex_attrs.get_i32("corner", 1), Some(8));
        assert_eq!(
            bgeo_model.detail_attrs.get_string("author", 0).as_deref(),
            Some("stream")
        );
        assert!(bgeo_model.group_contains(GroupClass::Point, "pins", 1));
        assert!(bgeo_model.group_contains(GroupClass::Prim, "first", 0));
        assert!(bgeo_model.group_contains(GroupClass::Vertex, "vfirst", 0));

        // glTF and GLB carry the tessellated mesh and its normals.
        let json = crate::geometry_types::gltf_json(&geo).expect("glTF export");
        let document: serde_json::Value = serde_json::from_str(&json).expect("glTF JSON");
        let primitive = &document["meshes"][0]["primitives"][0];
        assert!(primitive["attributes"]["POSITION"].is_number());
        assert!(primitive["attributes"]["NORMAL"].is_number());
        let accessor = primitive["indices"].as_u64().expect("index accessor") as usize;
        assert_eq!(
            document["accessors"][accessor]["count"].as_u64().unwrap() as usize,
            geo.tri_count() * 3
        );
        let glb = crate::geometry_types::gltf_glb_with(&geo, None).expect("GLB export");
        assert_eq!(&glb[..4], b"glTF");
    }
}
