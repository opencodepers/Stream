//! KineFX rigging: skeleton geometry, point capture, FK and IK posing, point
//! deform and animation clips.
//!
//! A skeleton is an ordered joint hierarchy. Every joint has a rest position
//! in world space and a parent index. Posing gives each joint a local rotation
//! and translation delta: the world transform of joint `i` is the parent's
//! world transform times the joint's local translation and rotation, so a
//! rotation at a joint swings its children around it. Skinning uses linear
//! blend skinning between the rest and posed world transforms.
//!
//! Clips are stored with the scene in `Graph::apex.clips` and are published
//! before a cook, like CHOP channels, so a Rig Pose node can play a clip by
//! name at the current frame.

use std::cell::RefCell;

use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::graph::{ApexClip, ApexKey, ApexTrack};
use crate::nodes::{Value, Values};

// ---- parameter slots ---------------------------------------------------------

pub const SK_JOINTS: usize = 0;
pub const SK_SPACING: usize = 1;
pub const SK_PARENT: usize = 2;
pub const SK_ROOT: usize = 3;
pub const SK_PREFIX: usize = 4;
pub const SK_RADIUS: usize = 5;

pub const C_METHOD: usize = 0;
pub const C_MAX: usize = 1;
pub const C_FALLOFF: usize = 2;
pub const C_REACH: usize = 3;
pub const C_GROUP: usize = 4;

pub const R_FRAME: usize = 0;
pub const R_CLIP: usize = 1;
pub const R_FK_JOINT: usize = 2;
pub const R_ROTATE: usize = 3;
pub const R_TRANSLATE: usize = 4;
pub const R_IK: usize = 5;
pub const R_IK_JOINT: usize = 6;
pub const R_IK_TARGET: usize = 7;
pub const R_IK_CHAIN: usize = 8;
pub const R_IK_ITER: usize = 9;
pub const R_IK_TOL: usize = 10;
pub const R_IK_WEIGHT: usize = 11;
pub const R_HANDLES: usize = 12;
pub const R_MANUAL: usize = 13;

pub const D_GROUP: usize = 0;
pub const D_BLEND: usize = 1;
pub const D_REST: usize = 2;

pub const A_FRAME: usize = 0;
pub const A_GRAPH: usize = 1;
pub const A_MANUAL: usize = 2;

/// Maximum joints a skeleton can carry.
pub const MAX_JOINTS: usize = 64;

const COLOUR_JOINT: Vec3 = Vec3::new(0.96, 0.66, 0.16);
const COLOUR_FK: Vec3 = Vec3::new(0.18, 0.82, 0.96);
const COLOUR_IK: Vec3 = Vec3::new(0.95, 0.24, 0.20);
const COLOUR_BONE: Vec3 = Vec3::new(0.78, 0.55, 0.30);

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static CLIPS: RefCell<Vec<ApexClip>> = const { RefCell::new(Vec::new()) };
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: impl Into<String>) {
    let message = message.into();
    crate::cook::report_current(message.clone());
    LAST_ERROR.with(|error| *error.borrow_mut() = Some(message));
}

/// Publish the scene's clips for the next cook. The graph calls this before it
/// evaluates any node, like CHOP channel publishing.
pub fn publish_clips(clips: &[ApexClip]) {
    CLIPS.with(|slot| *slot.borrow_mut() = clips.to_vec());
}

/// The clips published by the last cook or a direct `publish_clips` call.
pub fn published_clips() -> Vec<ApexClip> {
    CLIPS.with(|slot| slot.borrow().clone())
}

/// One published clip by name.
pub fn published_clip(name: &str) -> Option<ApexClip> {
    let wanted = name.trim();
    if wanted.is_empty() {
        return None;
    }
    CLIPS.with(|slot| {
        slot.borrow()
            .iter()
            .find(|clip| clip.name.trim().eq_ignore_ascii_case(wanted))
            .cloned()
    })
}

// ---- clips -------------------------------------------------------------------

impl ApexClip {
    /// Clip frame rate; zero in older scenes means 24 fps.
    pub fn fps_or_default(&self) -> f32 {
        if self.fps > 0.0 { self.fps } else { 24.0 }
    }

    /// The clip's playback range. When `start` and `end` are both zero the
    /// range comes from the key frames.
    pub fn range(&self) -> (f32, f32) {
        if self.end > self.start {
            return (self.start, self.end);
        }
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for track in &self.tracks {
            for key in &track.keys {
                min = min.min(key.frame);
                max = max.max(key.frame);
            }
        }
        if min.is_finite() && max.is_finite() {
            (min, max)
        } else {
            (1.0, 24.0)
        }
    }

    /// Clip time for a scene frame: loops inside the range when `looped` is on.
    pub fn clip_frame(&self, frame: f32) -> f32 {
        if !self.looped {
            return frame;
        }
        let (start, end) = self.range();
        let span = end - start;
        if span <= 1e-6 {
            return start;
        }
        start + (frame - start).rem_euclid(span)
    }

    /// Sample every track at `frame`: local rotation and translation deltas
    /// per joint, linearly interpolated between keys and held outside them.
    pub fn sample(&self, frame: f32) -> Vec<SampledJoint> {
        let frame = self.clip_frame(frame);
        let mut out = Vec::with_capacity(self.tracks.len());
        for track in &self.tracks {
            let keys = &track.keys;
            if keys.is_empty() {
                continue;
            }
            let mut sorted: Vec<&ApexKey> = keys.iter().collect();
            sorted.sort_by(|a, b| a.frame.total_cmp(&b.frame));
            let (rotation, translation) = if frame <= sorted[0].frame {
                (sorted[0].rotation, sorted[0].translation)
            } else if frame >= sorted[sorted.len() - 1].frame {
                let last = sorted[sorted.len() - 1];
                (last.rotation, last.translation)
            } else {
                let mut a = sorted[0];
                let mut b = sorted[0];
                for window in sorted.windows(2) {
                    if frame >= window[0].frame && frame <= window[1].frame {
                        a = window[0];
                        b = window[1];
                        break;
                    }
                }
                let span = (b.frame - a.frame).max(1e-6);
                let t = ((frame - a.frame) / span).clamp(0.0, 1.0);
                (
                    a.rotation + (b.rotation - a.rotation) * t,
                    a.translation + (b.translation - a.translation) * t,
                )
            };
            out.push(SampledJoint {
                joint: track.joint,
                rotation,
                translation,
            });
        }
        out
    }

    /// Set or replace a key on a joint track at `frame`. Tracks and keys stay
    /// sorted by frame so sampling and saving are deterministic.
    pub fn set_key(&mut self, joint: usize, frame: f32, rotation: Vec3, translation: Vec3) {
        let track = match self.tracks.iter_mut().find(|track| track.joint == joint) {
            Some(track) => track,
            None => {
                self.tracks.push(ApexTrack {
                    joint,
                    keys: Vec::new(),
                });
                self.tracks.last_mut().expect("track just pushed")
            }
        };
        if let Some(key) = track
            .keys
            .iter_mut()
            .find(|key| (key.frame - frame).abs() < 1e-3)
        {
            key.rotation = rotation;
            key.translation = translation;
        } else {
            track.keys.push(ApexKey {
                frame,
                rotation,
                translation,
            });
        }
        track.keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    }

    /// Remove the key at `frame` from a joint track. Returns true when a key
    /// was removed.
    pub fn remove_key(&mut self, joint: usize, frame: f32) -> bool {
        let mut removed = false;
        for track in &mut self.tracks {
            if track.joint == joint {
                let before = track.keys.len();
                track.keys.retain(|key| (key.frame - frame).abs() >= 1e-3);
                removed |= before != track.keys.len();
            }
        }
        self.tracks.retain(|track| !track.keys.is_empty());
        removed
    }

    /// The frames where any track carries a key, sorted and unique.
    pub fn key_frames(&self) -> Vec<f32> {
        let mut frames: Vec<f32> = self
            .tracks
            .iter()
            .flat_map(|track| track.keys.iter().map(|key| key.frame))
            .collect();
        frames.sort_by(|a, b| a.total_cmp(b));
        frames.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
        frames
    }

    /// The joints with at least one key.
    pub fn animated_joints(&self) -> Vec<usize> {
        let mut joints: Vec<usize> = self
            .tracks
            .iter()
            .filter(|track| !track.keys.is_empty())
            .map(|track| track.joint)
            .collect();
        joints.sort_unstable();
        joints.dedup();
        joints
    }
}

/// One joint's sampled clip value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SampledJoint {
    pub joint: usize,
    pub rotation: Vec3,
    pub translation: Vec3,
}

/// Parse clip keys written `joint:frame:rx:ry:rz[:tx:ty:tz]`, separated by `;`
/// or new lines. Rotations are Euler XYZ degrees; translations are metres.
pub fn parse_clip_keys(text: &str) -> Result<Vec<(usize, f32, Vec3, Vec3)>, String> {
    let mut keys = Vec::new();
    for (index, entry) in text
        .split([';', '\n'])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .enumerate()
    {
        let parts: Vec<&str> = entry.split([':', ',']).map(str::trim).collect();
        if parts.len() != 5 && parts.len() != 8 {
            return Err(format!(
                "key {} `{entry}` needs joint:frame:rx:ry:rz or joint:frame:rx:ry:rz:tx:ty:tz",
                index + 1
            ));
        }
        let numbers: Vec<f32> = parts[1..]
            .iter()
            .map(|part| {
                part.parse::<f32>()
                    .map_err(|_| format!("key {} `{entry}`: `{part}` is not a number", index + 1))
            })
            .collect::<Result<_, _>>()?;
        if numbers.iter().any(|value| !value.is_finite()) {
            return Err(format!(
                "key {} `{entry}` has a non-finite number",
                index + 1
            ));
        }
        let joint: usize = parts[0].parse().map_err(|_| {
            format!(
                "key {} `{entry}`: `{}` is not a joint index",
                index + 1,
                parts[0]
            )
        })?;
        let translation = if numbers.len() == 7 {
            Vec3::new(numbers[4], numbers[5], numbers[6])
        } else {
            Vec3::ZERO
        };
        keys.push((
            joint,
            numbers[0],
            Vec3::new(numbers[1], numbers[2], numbers[3]),
            translation,
        ));
    }
    if keys.is_empty() {
        return Err("no keys; write joint:frame:rx:ry:rz entries separated by `;`".to_string());
    }
    Ok(keys)
}

/// Build a clip from key text.
pub fn make_clip(
    name: &str,
    keys_text: &str,
    start: f32,
    end: f32,
    fps: f32,
    looped: bool,
) -> Result<ApexClip, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a clip needs a name".to_string());
    }
    let keys = parse_clip_keys(keys_text)?;
    let mut clip = ApexClip {
        name: name.to_string(),
        tracks: Vec::new(),
        fps,
        start,
        end,
        looped,
    };
    for (joint, frame, rotation, translation) in keys {
        clip.set_key(joint, frame, rotation, translation);
    }
    Ok(clip)
}

/// A clip as key lines, so CLI and MCP readbacks can show the exact keys.
pub fn clip_summary(clip: &ApexClip) -> String {
    let (start, end) = clip.range();
    let keys = clip
        .tracks
        .iter()
        .flat_map(|track| {
            track.keys.iter().map(move |key| {
                format!(
                    "{}:{}:{:.2},{:.2},{:.2}",
                    track.joint, key.frame, key.rotation.x, key.rotation.y, key.rotation.z
                )
            })
        })
        .collect::<Vec<_>>()
        .join(";");
    format!(
        "clip {} frames {:.0}-{:.0} fps {:.0} loop {} tracks {} keys {} [{}]",
        clip.name,
        start,
        end,
        clip.fps_or_default(),
        if clip.looped { "on" } else { "off" },
        clip.tracks.len(),
        clip.key_frames().len(),
        keys
    )
}

// ---- skeleton ----------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    /// Rest position in world space.
    pub rest_pos: Vec3,
    /// Rest orientation as Euler XYZ degrees.
    #[serde(default)]
    pub rest_rot: Vec3,
}

/// A joint hierarchy with rest positions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Skeleton {
    pub joints: Vec<Joint>,
}

/// Local pose deltas: rotation and translation per joint.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub rotations: Vec<Vec3>,
    pub translations: Vec<Vec3>,
}

impl Pose {
    pub fn rest(joints: usize) -> Self {
        Self {
            rotations: vec![Vec3::ZERO; joints],
            translations: vec![Vec3::ZERO; joints],
        }
    }

    fn sized(&mut self, joints: usize) {
        self.rotations.resize(joints, Vec3::ZERO);
        self.translations.resize(joints, Vec3::ZERO);
    }

    pub fn is_rest(&self) -> bool {
        self.rotations
            .iter()
            .chain(self.translations.iter())
            .all(|value| value.length_squared() < 1e-12)
    }
}

impl Skeleton {
    /// A straight chain of `count` joints along +Y from `root`.
    pub fn chain(count: usize, spacing: f32, root: Vec3, prefix: &str) -> Self {
        let count = count.clamp(1, MAX_JOINTS);
        let prefix = if prefix.trim().is_empty() {
            "joint"
        } else {
            prefix.trim()
        };
        let joints = (0..count)
            .map(|index| Joint {
                name: format!("{prefix}{}", index + 1),
                parent: if index == 0 { None } else { Some(index - 1) },
                rest_pos: root + Vec3::new(0.0, spacing.max(0.01) * index as f32, 0.0),
                rest_rot: Vec3::ZERO,
            })
            .collect();
        Self { joints }
    }

    /// Build a skeleton from joint positions. `parents` must have one entry
    /// per point; out-of-range or forward parents become roots.
    pub fn from_points(
        points: &[Vec3],
        parents: Option<&[Option<usize>]>,
        names: Option<&[String]>,
        prefix: &str,
    ) -> Self {
        let count = points.len().min(MAX_JOINTS);
        let prefix = if prefix.trim().is_empty() {
            "joint"
        } else {
            prefix.trim()
        };
        let mut joints = Vec::with_capacity(count);
        for index in 0..count {
            let parent = parents
                .and_then(|parents| parents.get(index).copied().flatten())
                .filter(|&parent| parent < index);
            let name = names
                .and_then(|names| names.get(index))
                .filter(|name| !name.trim().is_empty())
                .cloned()
                .unwrap_or_else(|| format!("{prefix}{}", index + 1));
            joints.push(Joint {
                name,
                parent,
                rest_pos: points[index],
                rest_rot: Vec3::ZERO,
            });
        }
        Self { joints }
    }

    pub fn len(&self) -> usize {
        self.joints.len()
    }

    pub fn is_empty(&self) -> bool {
        self.joints.is_empty()
    }

    /// Check that every parent index is valid and comes before its child.
    pub fn validate(&self) -> Result<(), String> {
        for (index, joint) in self.joints.iter().enumerate() {
            if let Some(parent) = joint.parent {
                if parent >= self.joints.len() {
                    return Err(format!(
                        "joint {} ({}) has parent {parent}, which does not exist",
                        index, joint.name
                    ));
                }
                if parent >= index {
                    return Err(format!(
                        "joint {} ({}) has parent {parent}, which is not an earlier joint",
                        index, joint.name
                    ));
                }
            }
        }
        Ok(())
    }

    /// Local translation of a joint relative to its parent's rest position.
    pub fn local_translation(&self, index: usize) -> Vec3 {
        let joint = &self.joints[index];
        match joint.parent {
            Some(parent) if parent < self.joints.len() => {
                joint.rest_pos - self.joints[parent].rest_pos
            }
            _ => joint.rest_pos,
        }
    }

    pub fn children(&self, index: usize) -> Vec<usize> {
        self.joints
            .iter()
            .enumerate()
            .filter(|(_, joint)| joint.parent == Some(index))
            .map(|(child, _)| child)
            .collect()
    }

    /// World transform of every joint for `pose`. The root transform is its
    /// local translation and rotation; every child carries its parent's pose.
    pub fn world_matrices(&self, pose: &Pose) -> Vec<Mat4> {
        let mut worlds = vec![Mat4::IDENTITY; self.joints.len()];
        for index in 0..self.joints.len() {
            let joint = &self.joints[index];
            let parent = joint.parent.filter(|&parent| parent < index);
            let parent_world = parent
                .map(|parent| worlds[parent])
                .unwrap_or(Mat4::IDENTITY);
            let local_t = self.local_translation(index)
                + pose.translations.get(index).copied().unwrap_or(Vec3::ZERO);
            let delta = pose.rotations.get(index).copied().unwrap_or(Vec3::ZERO);
            let rotation = Quat::from_euler(
                EulerRot::XYZ,
                joint.rest_rot.x.to_radians(),
                joint.rest_rot.y.to_radians(),
                joint.rest_rot.z.to_radians(),
            ) * Quat::from_euler(
                EulerRot::XYZ,
                delta.x.to_radians(),
                delta.y.to_radians(),
                delta.z.to_radians(),
            );
            worlds[index] =
                parent_world * Mat4::from_translation(local_t) * Mat4::from_quat(rotation);
        }
        worlds
    }

    /// World transforms at rest (zero pose deltas).
    pub fn rest_matrices(&self) -> Vec<Mat4> {
        self.world_matrices(&Pose::rest(self.joints.len()))
    }

    /// World position of a joint at rest.
    pub fn rest_position(&self, index: usize) -> Vec3 {
        self.joints[index].rest_pos
    }

    /// Skin one rest-space point with a list of (joint, weight) pairs.
    pub fn skin_point(
        &self,
        point: Vec3,
        influences: &[(usize, f32)],
        posed: &[Mat4],
        rest: &[Mat4],
    ) -> Vec3 {
        let mut blended = Vec3::ZERO;
        let mut total = 0.0f32;
        for &(joint, weight) in influences {
            if joint >= self.joints.len() || weight <= 0.0 {
                continue;
            }
            let matrix = posed[joint] * rest[joint].inverse();
            blended += matrix.transform_point3(point) * weight;
            total += weight;
        }
        if total > 1e-8 { blended / total } else { point }
    }

    /// Read a skeleton from geometry: the `skeleton` detail JSON when present,
    /// otherwise the geometry's points with an optional `parent` attribute.
    pub fn from_geometry(geometry: &Geometry) -> Option<Self> {
        if let Some(json) = geometry
            .detail_attributes
            .strings
            .get("skeleton")
            .and_then(|texts| texts.first())
        {
            let skeleton: Skeleton = serde_json::from_str(json).ok()?;
            if !skeleton.joints.is_empty() && skeleton.validate().is_ok() {
                return Some(skeleton);
            }
        }
        if geometry.positions.is_empty() {
            return None;
        }
        let names: Vec<String> = geometry
            .attributes
            .strings
            .get("name")
            .cloned()
            .unwrap_or_default();
        let parents: Option<Vec<Option<usize>>> =
            geometry.attributes.ints.get("parent").map(|values| {
                values
                    .iter()
                    .enumerate()
                    .map(|(index, &parent)| {
                        if parent >= 0 && (parent as usize) < index {
                            Some(parent as usize)
                        } else {
                            None
                        }
                    })
                    .collect()
            });
        let mut skeleton = Self::from_points(
            &geometry.positions,
            parents.as_deref(),
            Some(&names),
            "joint",
        );
        if let Some(rotations) = geometry.attributes.vectors.get("rot") {
            for (index, joint) in skeleton.joints.iter_mut().enumerate() {
                if let Some(rotation) = rotations.get(index) {
                    joint.rest_rot = *rotation;
                }
            }
        }
        Some(skeleton)
    }
}

/// Read the local pose deltas a Rig Pose or APEX Rig node wrote into a
/// skeleton geometry's `rig_pose` detail attribute.
pub fn pose_from_geometry(geometry: &Geometry, joints: usize) -> Pose {
    let mut pose = Pose::rest(joints);
    let Some(json) = geometry
        .detail_attributes
        .strings
        .get("rig_pose")
        .and_then(|texts| texts.first())
    else {
        return pose;
    };
    let Ok(parsed) = serde_json::from_str::<Pose>(json) else {
        return pose;
    };
    for index in 0..joints.min(parsed.rotations.len()) {
        pose.rotations[index] = parsed.rotations[index];
    }
    for index in 0..joints.min(parsed.translations.len()) {
        pose.translations[index] = parsed.translations[index];
    }
    pose
}

// ---- skeleton geometry -------------------------------------------------------

fn add_octahedron(geometry: &mut Geometry, center: Vec3, radius: f32, color: Vec3) {
    let r = radius.max(0.005);
    let x = geometry.add_point(center + Vec3::X * r, Vec3::X, color, r * 0.5);
    let nx = geometry.add_point(center - Vec3::X * r, -Vec3::X, color, r * 0.5);
    let y = geometry.add_point(center + Vec3::Y * r, Vec3::Y, color, r * 0.5);
    let ny = geometry.add_point(center - Vec3::Y * r, -Vec3::Y, color, r * 0.5);
    let z = geometry.add_point(center + Vec3::Z * r, Vec3::Z, color, r * 0.5);
    let nz = geometry.add_point(center - Vec3::Z * r, -Vec3::Z, color, r * 0.5);
    for tri in [
        [x, y, z],
        [y, nx, z],
        [nx, ny, z],
        [ny, x, z],
        [y, x, nz],
        [nx, y, nz],
        [ny, nx, nz],
        [x, ny, nz],
    ] {
        geometry.add_tri(tri[0], tri[1], tri[2]);
    }
}

fn add_bone(geometry: &mut Geometry, from: Vec3, to: Vec3, radius: f32, color: Vec3) {
    let axis = to - from;
    let length = axis.length();
    if length < 1e-5 {
        return;
    }
    let dir = axis / length;
    let side = if dir.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
    let u = dir.cross(side).normalize_or_zero() * radius.max(0.01);
    let v = dir.cross(u).normalize_or_zero() * radius.max(0.01);
    let base = from + dir * (length * 0.18);
    let tip = to;
    let left = geometry.add_point(base + u, dir, color, radius * 0.5);
    let right = geometry.add_point(base - u, dir, color, radius * 0.5);
    let front = geometry.add_point(base + v, dir, color, radius * 0.5);
    let back = geometry.add_point(base - v, dir, color, radius * 0.5);
    let start = geometry.add_point(from, -dir, color, radius * 0.5);
    let end = geometry.add_point(tip, dir, color, radius * 0.5);
    for tri in [
        [start, left, front],
        [start, front, right],
        [start, right, back],
        [start, back, left],
        [end, front, left],
        [end, right, front],
        [end, back, right],
        [end, left, back],
    ] {
        geometry.add_tri(tri[0], tri[1], tri[2]);
    }
}

/// Build the display geometry for a skeleton at `pose`: joint points (with
/// `name`, `parent`, `rest` and `bone_length` attributes), bone meshes, an
/// optional FK highlight on one joint and an optional IK target handle.
pub fn skeleton_geometry(
    skeleton: &Skeleton,
    pose: &Pose,
    radius: f32,
    highlight: Option<usize>,
    ik_target: Option<Vec3>,
) -> Geometry {
    let radius = radius.clamp(0.005, 1.0);
    let worlds = skeleton.world_matrices(pose);
    let rests = skeleton.rest_matrices();
    let joints = skeleton.joints.len();
    let mut geometry = Geometry::new();
    let mut names = Vec::with_capacity(joints);
    let mut parents = Vec::with_capacity(joints);
    let mut lengths = Vec::with_capacity(joints);
    let mut rest_positions = Vec::with_capacity(joints);
    for index in 0..joints {
        let joint = &skeleton.joints[index];
        let position = worlds[index].w_axis.truncate();
        let color = if highlight == Some(index) {
            COLOUR_FK
        } else {
            COLOUR_JOINT
        };
        geometry.add_point(position, Vec3::Y, color, radius);
        names.push(joint.name.clone());
        parents.push(joint.parent.map(|parent| parent as i32).unwrap_or(-1));
        let child = skeleton.children(index).first().copied();
        let bone_length = match child {
            Some(child) => (skeleton.joints[child].rest_pos - joint.rest_pos).length(),
            None => radius * 6.0,
        };
        lengths.push(bone_length);
        rest_positions.push(joint.rest_pos);
    }
    // Bones: one tapered octahedron per parent-to-child segment, and a short
    // tail on every leaf so its joint is visible in the viewport.
    for index in 0..joints {
        let from = worlds[index].w_axis.truncate();
        let children = skeleton.children(index);
        if children.is_empty() {
            let dir = match skeleton.joints[index].parent {
                Some(parent) if parent < joints => {
                    let parent_pos = worlds[parent].w_axis.truncate();
                    (worlds[index].w_axis.truncate() - parent_pos).normalize_or_zero()
                }
                _ => Vec3::Y,
            };
            let dir = if dir.length_squared() < 1e-6 {
                Vec3::Y
            } else {
                dir
            };
            add_bone(
                &mut geometry,
                from,
                from + dir * radius * 6.0,
                radius * 0.45,
                COLOUR_BONE,
            );
        }
        for child in children {
            let to = worlds[child].w_axis.truncate();
            let tone = COLOUR_BONE + Vec3::new(0.05, 0.06, 0.08) * ((index % 4) as f32 * 0.25);
            add_bone(&mut geometry, from, to, radius * 0.45, tone);
        }
    }
    // Handles: an FK diamond on the selected joint and a red IK target marker.
    if let Some(joint) = highlight
        && joint < joints
    {
        add_octahedron(
            &mut geometry,
            worlds[joint].w_axis.truncate(),
            radius * 2.2,
            COLOUR_FK,
        );
    }
    if let Some(target) = ik_target {
        add_octahedron(&mut geometry, target, radius * 2.6, COLOUR_IK);
    }
    let total = geometry.positions.len();
    // Pad the joint columns over the bone and handle vertices.
    names.resize(total, String::new());
    parents.resize(total, -1);
    lengths.resize(total, 0.0);
    rest_positions.resize(total, Vec3::ZERO);
    geometry
        .attributes
        .strings
        .insert("name".to_string(), names);
    geometry
        .attributes
        .ints
        .insert("parent".to_string(), parents);
    geometry
        .attributes
        .floats
        .insert("bone_length".to_string(), lengths);
    geometry
        .attributes
        .vectors
        .insert("rest".to_string(), rest_positions);
    geometry.compute_normals();
    geometry
        .detail_attributes
        .floats
        .insert("skeleton_joints".to_string(), vec![joints as f32]);
    let roots = skeleton
        .joints
        .iter()
        .filter(|joint| joint.parent.is_none())
        .count();
    geometry
        .detail_attributes
        .floats
        .insert("skeleton_roots".to_string(), vec![roots as f32]);
    if let Ok(json) = serde_json::to_string(skeleton) {
        geometry
            .detail_attributes
            .strings
            .insert("skeleton".to_string(), vec![json]);
    }
    let _ = rests;
    geometry
}

// ---- Skeleton SOP ------------------------------------------------------------

/// Build a joint hierarchy from input points, or a default chain when the
/// input has no points.
pub fn eval_skeleton(input: Option<&Geometry>, p: &Values) -> Geometry {
    clear_last_error();
    let count = p.iv(SK_JOINTS).clamp(1, MAX_JOINTS as i32) as usize;
    let spacing = p.f(SK_SPACING).clamp(0.01, 10.0);
    let mode = p.ev(SK_PARENT).min(2);
    let root = p.v(SK_ROOT);
    let prefix = p.string(SK_PREFIX);
    let radius = p.f(SK_RADIUS).clamp(0.005, 1.0);
    let skeleton = match input.filter(|geometry| !geometry.positions.is_empty()) {
        Some(geometry) => {
            let points = &geometry.positions;
            let names: Vec<String> = geometry
                .attributes
                .strings
                .get("name")
                .cloned()
                .unwrap_or_default();
            let parents: Vec<Option<usize>> = match mode {
                0 => (0..points.len())
                    .map(|index| if index == 0 { None } else { Some(index - 1) })
                    .collect(),
                1 => match geometry.attributes.ints.get("parent") {
                    Some(values) => {
                        let mut bad = 0;
                        let parents: Vec<Option<usize>> = (0..points.len())
                            .map(|index| {
                                let parent = values.get(index).copied().unwrap_or(-1);
                                if parent < 0 {
                                    None
                                } else if (parent as usize) < index {
                                    Some(parent as usize)
                                } else {
                                    bad += 1;
                                    None
                                }
                            })
                            .collect();
                        if bad > 0 {
                            record_error(format!(
                                "Skeleton: {bad} point parent values are not earlier points; those points became roots."
                            ));
                        }
                        parents
                    }
                    None => {
                        record_error(
                            "Skeleton: Parent is set to parent attribute but the input points have no parent attribute; used a chain.",
                        );
                        (0..points.len())
                            .map(|index| if index == 0 { None } else { Some(index - 1) })
                            .collect()
                    }
                },
                _ => {
                    let mut parents = vec![None; points.len()];
                    for index in 1..points.len() {
                        let mut best = 0usize;
                        let mut best_distance = f32::INFINITY;
                        for candidate in 0..index {
                            let distance = points[index].distance(points[candidate]);
                            if distance < best_distance {
                                best_distance = distance;
                                best = candidate;
                            }
                        }
                        parents[index] = Some(best);
                    }
                    parents
                }
            };
            let mut skeleton =
                Skeleton::from_points(points, Some(&parents), Some(&names), prefix.trim());
            if let Some(rotations) = geometry.attributes.vectors.get("rot") {
                for (index, joint) in skeleton.joints.iter_mut().enumerate() {
                    if let Some(rotation) = rotations.get(index) {
                        joint.rest_rot = *rotation;
                    }
                }
            }
            skeleton
        }
        None => Skeleton::chain(count, spacing, root, prefix),
    };
    let mut out = skeleton_geometry(
        &skeleton,
        &Pose::rest(skeleton.joints.len()),
        radius,
        None,
        None,
    );
    out.detail_attributes
        .floats
        .insert("skeleton_mode".to_string(), vec![mode as f32]);
    out
}

// ---- Capture SOP -------------------------------------------------------------

fn segment_distance(point: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let denom = ab.length_squared();
    let t = if denom < 1e-12 {
        0.0
    } else {
        ((point - a).dot(ab) / denom).clamp(0.0, 1.0)
    };
    point.distance(a + ab * t)
}

/// The bone segments that belong to joint `index`: one segment to each child,
/// or a short tail for a leaf joint.
pub fn joint_segments(skeleton: &Skeleton, index: usize) -> Vec<(Vec3, Vec3)> {
    let joint = &skeleton.joints[index];
    let children = skeleton.children(index);
    if children.is_empty() {
        let tail = match joint.parent {
            Some(parent) if parent < skeleton.joints.len() => {
                let dir = (joint.rest_pos - skeleton.joints[parent].rest_pos).normalize_or_zero();
                let length = (joint.rest_pos - skeleton.joints[parent].rest_pos).length();
                let dir = if dir.length_squared() < 1e-6 {
                    Vec3::Y
                } else {
                    dir
                };
                (
                    joint.rest_pos,
                    joint.rest_pos + dir * (length * 0.5).max(0.3),
                )
            }
            _ => (joint.rest_pos, joint.rest_pos + Vec3::Y * 0.5),
        };
        vec![tail]
    } else {
        children
            .iter()
            .map(|&child| (joint.rest_pos, skeleton.joints[child].rest_pos))
            .collect()
    }
}

/// Skin weight for one point against one joint.
pub fn joint_distance(skeleton: &Skeleton, index: usize, point: Vec3) -> f32 {
    joint_segments(skeleton, index)
        .into_iter()
        .map(|(a, b)| segment_distance(point, a, b))
        .fold(f32::INFINITY, f32::min)
}

/// Capture `mesh` to `skeleton`: writes normalised skin weights, the rest
/// positions and the rest skeleton.
pub fn capture(
    mesh: &Geometry,
    skeleton: &Skeleton,
    method: usize,
    max_influences: usize,
    falloff: f32,
    reach: f32,
    group: &str,
) -> Geometry {
    let mut out = mesh.clone();
    let points = mesh.point_count();
    let joints = skeleton.joints.len();
    let max_influences = max_influences.clamp(1, 8);
    let falloff = falloff.clamp(0.1, 16.0);
    let reach = reach.max(0.0);
    let mask: Vec<bool> = if group.trim().is_empty() {
        vec![true; points]
    } else {
        let mut mask = vec![false; points];
        for point in mesh.point_group(group) {
            if let Some(slot) = mask.get_mut(point as usize) {
                *slot = true;
            }
        }
        mask
    };
    let mut bone_attr = vec![-1i32; points];
    let mut weight_attr = vec![0.0f32; points];
    let mut joints_attr: Vec<Vec<f32>> = Vec::with_capacity(points);
    let mut weights_attr: Vec<Vec<f32>> = Vec::with_capacity(points);
    let mut influenced = 0usize;
    for (point_index, point) in mesh.positions.iter().enumerate() {
        if joints == 0 || !mask[point_index] {
            joints_attr.push(Vec::new());
            weights_attr.push(Vec::new());
            continue;
        }
        let distances: Vec<f32> = (0..joints)
            .map(|joint| joint_distance(skeleton, joint, *point))
            .collect();
        let mut weights: Vec<(usize, f32)> = if method == 1 {
            let mut best = 0usize;
            let mut best_distance = f32::INFINITY;
            for (joint, distance) in distances.iter().enumerate() {
                if *distance < best_distance {
                    best_distance = *distance;
                    best = joint;
                }
            }
            vec![(best, 1.0)]
        } else {
            distances
                .iter()
                .enumerate()
                .map(|(joint, distance)| {
                    let weight = if reach > 0.0 && *distance > reach {
                        0.0
                    } else {
                        1.0 / (*distance + 0.05).powf(falloff)
                    };
                    (joint, weight)
                })
                .collect()
        };
        weights.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        // A point farther than Reach from every joint still follows the
        // nearest joint, so no captured point is ever left behind.
        if weights.first().is_none_or(|(_, weight)| *weight <= 0.0) {
            let mut best = 0usize;
            let mut best_distance = f32::INFINITY;
            for (joint, distance) in distances.iter().enumerate() {
                if *distance < best_distance {
                    best_distance = *distance;
                    best = joint;
                }
            }
            weights = vec![(best, 1.0)];
        }
        weights.truncate(max_influences);
        let total: f32 = weights.iter().map(|(_, weight)| *weight).sum();
        if total <= 1e-12 || !total.is_finite() {
            weights = vec![(0, 1.0)];
        }
        let total: f32 = weights.iter().map(|(_, weight)| *weight).sum();
        for (_, weight) in &mut weights {
            *weight /= total;
        }
        joints_attr.push(weights.iter().map(|(joint, _)| *joint as f32).collect());
        weights_attr.push(weights.iter().map(|(_, weight)| *weight).collect());
        bone_attr[point_index] = weights[0].0 as i32;
        weight_attr[point_index] = weights[0].1;
        influenced += 1;
    }
    out.attributes
        .ints
        .insert("capture_bone".to_string(), bone_attr);
    out.attributes
        .floats
        .insert("capture_weight".to_string(), weight_attr);
    out.attributes
        .vectors
        .insert("rest".to_string(), mesh.positions.clone());
    out.attributes
        .arrays
        .insert("capture_joints".to_string(), joints_attr);
    out.attributes
        .arrays
        .insert("capture_weights".to_string(), weights_attr);
    out.detail_attributes
        .floats
        .insert("capture_points".to_string(), vec![points as f32]);
    out.detail_attributes
        .floats
        .insert("capture_influenced".to_string(), vec![influenced as f32]);
    out.detail_attributes
        .floats
        .insert("capture_bones".to_string(), vec![joints as f32]);
    out.detail_attributes.floats.insert(
        "capture_max_influences".to_string(),
        vec![max_influences as f32],
    );
    if let Ok(json) = serde_json::to_string(skeleton) {
        out.detail_attributes
            .strings
            .insert("capture_skeleton".to_string(), vec![json]);
    }
    out
}

pub fn eval_capture(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let method = p.ev(C_METHOD);
    let max_influences = p.iv(C_MAX).clamp(1, 8) as usize;
    let falloff = p.f(C_FALLOFF).clamp(0.1, 16.0);
    let reach = p.f(C_REACH).max(0.0);
    let group = p.string(C_GROUP);
    let Some(mesh) = inputs.first().and_then(|input| *input) else {
        record_error("Capture: connect the geometry to skin on input 1.");
        return Geometry::new();
    };
    let Some(skeleton_geo) = inputs.get(1).and_then(|input| *input) else {
        record_error("Capture: connect a skeleton on input 2.");
        return with_error(mesh.clone(), "Capture: connect a skeleton on input 2.");
    };
    let Some(skeleton) = Skeleton::from_geometry(skeleton_geo) else {
        let message = "Capture: input 2 is not a skeleton (connect a Skeleton node).";
        record_error(message);
        return with_error(mesh.clone(), message);
    };
    if let Err(error) = skeleton.validate() {
        let message = format!("Capture: {error}.");
        record_error(&message);
        return with_error(mesh.clone(), &message);
    }
    if mesh.point_count() == 0 {
        return mesh.clone();
    }
    let mut out = capture(
        mesh,
        &skeleton,
        method,
        max_influences,
        falloff,
        reach,
        group,
    );
    if !group.trim().is_empty()
        && out
            .detail_attributes
            .floats
            .get("capture_influenced")
            .is_some_and(|value| value.first() == Some(&0.0))
    {
        record_error(format!(
            "Capture: group `{group}` has no points to capture."
        ));
    }
    out.detail_attributes
        .strings
        .insert("rigging_ok".to_string(), vec!["1".to_string()]);
    out
}

fn with_error(mut geometry: Geometry, message: &str) -> Geometry {
    geometry
        .detail_attributes
        .strings
        .insert("rigging_error".to_string(), vec![message.to_string()]);
    geometry
}

// ---- pose and IK -------------------------------------------------------------

/// Result of an IK solve.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IkResult {
    pub iterations: usize,
    pub rotations: usize,
    pub error: f32,
    pub reached: bool,
    pub chain: Vec<usize>,
    pub end_position: Vec3,
}

/// Rotate `joint` in world space so the direction `from` turns onto `to`,
/// writing the result into the joint's local rotation delta.
fn rotate_joint_toward(
    skeleton: &Skeleton,
    pose: &mut Pose,
    worlds: &[Mat4],
    joint: usize,
    from: Vec3,
    to: Vec3,
) -> bool {
    if from.length_squared() < 1e-12 || to.length_squared() < 1e-12 {
        return false;
    }
    let rotation = Quat::from_rotation_arc(from.normalize(), to.normalize());
    let parent_rot = skeleton.joints[joint]
        .parent
        .filter(|&parent| parent < worlds.len())
        .map(|parent| {
            let (_, rotation, _) = worlds[parent].to_scale_rotation_translation();
            rotation
        })
        .unwrap_or(Quat::IDENTITY);
    let current_rest = Quat::from_euler(
        EulerRot::XYZ,
        skeleton.joints[joint].rest_rot.x.to_radians(),
        skeleton.joints[joint].rest_rot.y.to_radians(),
        skeleton.joints[joint].rest_rot.z.to_radians(),
    );
    let current_delta = Quat::from_euler(
        EulerRot::XYZ,
        pose.rotations[joint].x.to_radians(),
        pose.rotations[joint].y.to_radians(),
        pose.rotations[joint].z.to_radians(),
    );
    let local_total = current_rest * current_delta;
    let new_local_total = parent_rot.inverse() * rotation * parent_rot * local_total;
    let new_delta = current_rest.inverse() * new_local_total;
    let (x, y, z) = new_delta.to_euler(EulerRot::XYZ);
    pose.rotations[joint] = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
    true
}

/// Two-bone analytic polish for the last three joints of the chain: place the
/// middle joint at the law-of-cosines position in the plane of the current
/// bend, then aim the end bone at the target. This removes the slow limit
/// cycle plain CCD can fall into near a straight or folded chain.
fn polish_two_bone(
    skeleton: &Skeleton,
    pose: &mut Pose,
    base: usize,
    mid: usize,
    end: usize,
    target: Vec3,
) -> usize {
    let mut worlds = skeleton.world_matrices(pose);
    let base_pos = worlds[base].w_axis.truncate();
    let mid_pos = worlds[mid].w_axis.truncate();
    let end_pos = worlds[end].w_axis.truncate();
    let l1 = (mid_pos - base_pos).length();
    let l2 = (end_pos - mid_pos).length();
    let to = target - base_pos;
    let distance = to.length();
    if l1 < 1e-5 || l2 < 1e-5 || distance < 1e-5 {
        return 0;
    }
    let dir = to / distance;
    let max_reach = l1 + l2;
    let min_reach = (l1 - l2).abs();
    let clamped = if distance > max_reach {
        max_reach
    } else if distance < min_reach {
        min_reach
    } else {
        distance
    };
    let reachable = (clamped - distance).abs() < 1e-6;
    // Bend direction: keep the current side of the chain, falling back to a
    // perpendicular when the chain is straight along the target line.
    let mut pole = (mid_pos - base_pos) - dir * (mid_pos - base_pos).dot(dir);
    if pole.length_squared() < 1e-8 {
        pole = dir.cross(Vec3::Y);
        if pole.length_squared() < 1e-8 {
            pole = dir.cross(Vec3::X);
        }
    }
    let pole = pole.normalize();
    let cos_base =
        ((l1 * l1 + clamped * clamped - l2 * l2) / (2.0 * l1 * clamped)).clamp(-1.0, 1.0);
    let sin_base = (1.0 - cos_base * cos_base).max(0.0).sqrt();
    let mid_goal = base_pos + (dir * cos_base + pole * sin_base) * l1;
    let mut rotations = 0;
    if rotate_joint_toward(
        skeleton,
        pose,
        &worlds,
        base,
        mid_pos - base_pos,
        mid_goal - base_pos,
    ) {
        rotations += 1;
    }
    worlds = skeleton.world_matrices(pose);
    let mid_now = worlds[mid].w_axis.truncate();
    let end_now = worlds[end].w_axis.truncate();
    let end_goal = if reachable {
        target
    } else {
        base_pos + dir * clamped
    };
    if rotate_joint_toward(
        skeleton,
        pose,
        &worlds,
        mid,
        end_now - mid_now,
        end_goal - mid_now,
    ) {
        rotations += 1;
    }
    rotations
}

/// Solve IK with cyclic coordinate descent: rotate each joint of the chain
/// from the parent of the end joint up to the top of the chain so the end
/// joint moves toward `target`. Chains of three or more joints finish with a
/// two-bone analytic polish that lands the end joint exactly on a reachable
/// target.
pub fn solve_ik(
    skeleton: &Skeleton,
    pose: &mut Pose,
    end_joint: usize,
    target: Vec3,
    chain: usize,
    iterations: usize,
    tolerance: f32,
) -> Result<IkResult, String> {
    let joints = skeleton.joints.len();
    if joints == 0 || end_joint >= joints {
        return Err(format!(
            "IK end joint {end_joint} does not exist; the skeleton has {joints} joints"
        ));
    }
    pose.sized(joints);
    let chain_len = chain.clamp(1, MAX_JOINTS);
    let mut path = vec![end_joint];
    let mut cursor = end_joint;
    while path.len() < chain_len {
        match skeleton.joints[cursor].parent {
            Some(parent) if parent < joints => {
                path.push(parent);
                cursor = parent;
            }
            _ => break,
        }
    }
    path.reverse(); // top .. end
    let iterations = iterations.clamp(1, 256);
    let tolerance = tolerance.clamp(1e-5, 1.0);
    let mut result = IkResult {
        iterations: 0,
        rotations: 0,
        error: f32::INFINITY,
        reached: false,
        chain: path.clone(),
        end_position: Vec3::ZERO,
    };
    let mut worlds = skeleton.world_matrices(pose);
    result.end_position = worlds[end_joint].w_axis.truncate();
    result.error = result.end_position.distance(target);
    if path.len() < 2 {
        // A single joint cannot move its own end point; nothing to rotate.
        result.reached = result.error <= tolerance;
        return Ok(result);
    }
    for sweep in 0..iterations {
        result.iterations = sweep + 1;
        let end_pos = worlds[end_joint].w_axis.truncate();
        if end_pos.distance(target) <= tolerance {
            break;
        }
        for position in (0..path.len() - 1).rev() {
            let joint = path[position];
            let pivot = worlds[joint].w_axis.truncate();
            let end_pos = worlds[end_joint].w_axis.truncate();
            let from = end_pos - pivot;
            let to = target - pivot;
            if from.length_squared() < 1e-10 || to.length_squared() < 1e-10 {
                continue;
            }
            if rotate_joint_toward(skeleton, pose, &worlds, joint, from, to) {
                result.rotations += 1;
            }
            worlds = skeleton.world_matrices(pose);
        }
    }
    if path.len() >= 3 {
        let count = path.len();
        result.rotations += polish_two_bone(
            skeleton,
            pose,
            path[count - 3],
            path[count - 2],
            path[count - 1],
            target,
        );
    }
    worlds = skeleton.world_matrices(pose);
    result.end_position = worlds[end_joint].w_axis.truncate();
    result.error = result.end_position.distance(target);
    result.reached = result.error <= tolerance;
    Ok(result)
}

/// The result of posing a skeleton with the Rig Pose controls.
#[derive(Clone, Debug)]
pub struct PoseOutcome {
    pub pose: Pose,
    pub ik_iterations: usize,
    pub ik_rotations: usize,
    pub ik_error: f32,
    pub ik_reached: bool,
    pub ik_chain: Vec<usize>,
    pub clip: String,
    pub fk_joint: usize,
}

fn euler_from_values(value: &Value) -> Vec3 {
    match value {
        Value::Vec3(vector) | Value::Color(vector) => *vector,
        _ => Vec3::ZERO,
    }
}

/// Pose a skeleton from the Rig Pose parameters: a scene clip, FK rotation
/// and translation on one joint, then an optional IK solve weighted in.
pub fn pose_skeleton(skeleton: &Skeleton, p: &Values, frame: f32) -> Result<PoseOutcome, String> {
    let joints = skeleton.joints.len();
    if joints == 0 {
        return Err("the skeleton has no joints".to_string());
    }
    skeleton.validate()?;
    let mut pose = Pose::rest(joints);
    let clip_name = p.string(R_CLIP).trim().to_string();
    let mut used_clip = String::new();
    if !clip_name.is_empty() {
        let clip = published_clip(&clip_name).ok_or_else(|| {
            format!(
                "clip `{clip_name}` is not in the scene; add it to the scene clips or clear the Clip field"
            )
        })?;
        for sampled in clip.sample(frame) {
            if sampled.joint < joints {
                pose.rotations[sampled.joint] += sampled.rotation;
                pose.translations[sampled.joint] += sampled.translation;
            }
        }
        used_clip = clip.name.clone();
    }
    let fk_joint = p.iv(R_FK_JOINT).clamp(0, joints as i32 - 1) as usize;
    let fk_rotate = euler_from_values(p.0.get(R_ROTATE).unwrap_or(&Value::Vec3(Vec3::ZERO)));
    let fk_translate = euler_from_values(p.0.get(R_TRANSLATE).unwrap_or(&Value::Vec3(Vec3::ZERO)));
    pose.rotations[fk_joint] += fk_rotate;
    pose.translations[fk_joint] += fk_translate;
    let mut ik_iterations = 0;
    let mut ik_rotations = 0;
    let mut ik_error = 0.0;
    let mut ik_reached = true;
    let mut ik_chain = Vec::new();
    if p.bv(R_IK) {
        let end_joint = p.iv(R_IK_JOINT).clamp(0, joints as i32 - 1) as usize;
        let target = euler_from_values(p.0.get(R_IK_TARGET).unwrap_or(&Value::Vec3(Vec3::ZERO)));
        let chain = p.iv(R_IK_CHAIN).clamp(1, MAX_JOINTS as i32) as usize;
        let iterations = p.iv(R_IK_ITER).clamp(1, 128) as usize;
        let tolerance = p.f(R_IK_TOL).clamp(1e-4, 1.0);
        let weight = p.f(R_IK_WEIGHT).clamp(0.0, 1.0);
        let before = pose.clone();
        let mut solved = pose.clone();
        let result = solve_ik(
            skeleton,
            &mut solved,
            end_joint,
            target,
            chain,
            iterations,
            tolerance,
        )?;
        ik_iterations = result.iterations;
        ik_rotations = result.rotations;
        ik_chain = result.chain.clone();
        for joint in &result.chain {
            let from = before.rotations[*joint];
            let to = solved.rotations[*joint];
            pose.rotations[*joint] = from.lerp(to, weight);
        }
        let worlds = skeleton.world_matrices(&pose);
        ik_error = worlds[end_joint].w_axis.truncate().distance(target);
        ik_reached = ik_error <= tolerance;
    }
    Ok(PoseOutcome {
        pose,
        ik_iterations,
        ik_rotations,
        ik_error,
        ik_reached,
        ik_chain,
        clip: used_clip,
        fk_joint,
    })
}

pub fn eval_rig_pose(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let Some(geometry) = inputs.first().and_then(|input| *input) else {
        record_error("Rig Pose: connect a skeleton on input 1.");
        return Geometry::new();
    };
    let Some(skeleton) = Skeleton::from_geometry(geometry) else {
        record_error("Rig Pose: input 1 is not a skeleton (connect a Skeleton node).");
        return Geometry::new();
    };
    let frame = p.f(R_FRAME);
    let outcome = match pose_skeleton(&skeleton, p, frame) {
        Ok(outcome) => outcome,
        Err(error) => {
            let message = format!("Rig Pose: {error}.");
            record_error(&message);
            let out = skeleton_geometry(
                &skeleton,
                &Pose::rest(skeleton.joints.len()),
                p.f(SK_RADIUS).max(0.06),
                None,
                None,
            );
            return with_error(out, &message);
        }
    };
    let handles = p.bv(R_HANDLES);
    let highlight = if handles {
        Some(outcome.fk_joint)
    } else {
        None
    };
    let ik_target = if handles && p.bv(R_IK) {
        Some(euler_from_values(
            p.0.get(R_IK_TARGET).unwrap_or(&Value::Vec3(Vec3::ZERO)),
        ))
    } else {
        None
    };
    let radius = 0.07;
    let mut out = skeleton_geometry(&skeleton, &outcome.pose, radius, highlight, ik_target);
    let detail_floats = &mut out.detail_attributes.floats;
    detail_floats.insert(
        "rig_ik_iterations".to_string(),
        vec![outcome.ik_iterations as f32],
    );
    detail_floats.insert(
        "rig_ik_rotations".to_string(),
        vec![outcome.ik_rotations as f32],
    );
    detail_floats.insert("rig_ik_error".to_string(), vec![outcome.ik_error]);
    detail_floats.insert(
        "rig_ik_reached".to_string(),
        vec![if outcome.ik_reached { 1.0 } else { 0.0 }],
    );
    detail_floats.insert("rig_joints".to_string(), vec![skeleton.joints.len() as f32]);
    detail_floats.insert("rig_fk_joint".to_string(), vec![outcome.fk_joint as f32]);
    detail_floats.insert(
        "rig_ik_weight".to_string(),
        vec![p.f(R_IK_WEIGHT).clamp(0.0, 1.0)],
    );
    out.detail_attributes
        .strings
        .insert("rig_clip".to_string(), vec![outcome.clip.clone()]);
    if let Ok(json) = serde_json::to_string(&outcome.pose) {
        out.detail_attributes
            .strings
            .insert("rig_pose".to_string(), vec![json]);
    }
    out.detail_attributes
        .floats
        .insert("rig_frame".to_string(), vec![frame]);
    out
}

// ---- Point Deform SOP --------------------------------------------------------

/// Deform a captured mesh with linear blend skinning. `rest` is the skeleton
/// the weights were captured on and `posed` the skeleton in its current pose.
pub fn deform_points(
    mesh: &Geometry,
    rest: &Skeleton,
    posed: &Skeleton,
    pose: &Pose,
    blend: f32,
    group: &str,
) -> (Geometry, usize, f32) {
    let mut out = mesh.clone();
    let points = mesh.point_count();
    let joints = rest.joints.len().min(posed.joints.len());
    let posed_mats = posed.world_matrices(pose);
    let rest_mats = rest.rest_matrices();
    let blend = blend.clamp(0.0, 1.0);
    let mask: Vec<bool> = if group.trim().is_empty() {
        vec![true; points]
    } else {
        let mut mask = vec![false; points];
        for point in mesh.point_group(group) {
            if let Some(slot) = mask.get_mut(point as usize) {
                *slot = true;
            }
        }
        mask
    };
    let rest_positions = mesh
        .attributes
        .vectors
        .get("rest")
        .cloned()
        .unwrap_or_else(|| mesh.positions.clone());
    let joints_column = mesh.attributes.arrays.get("capture_joints");
    let weights_column = mesh.attributes.arrays.get("capture_weights");
    let mut moved = 0usize;
    let mut max_move = 0.0f32;
    for index in 0..points {
        if !mask[index] {
            continue;
        }
        let Some(joint_list) = joints_column.and_then(|column| column.get(index)) else {
            continue;
        };
        let Some(weight_list) = weights_column.and_then(|column| column.get(index)) else {
            continue;
        };
        if joint_list.is_empty() || joint_list.len() != weight_list.len() {
            continue;
        }
        let influences: Vec<(usize, f32)> = joint_list
            .iter()
            .zip(weight_list.iter())
            .filter_map(|(&joint, &weight)| {
                let joint = joint.round() as isize;
                if joint >= 0 {
                    Some((joint as usize, weight))
                } else {
                    None
                }
            })
            .collect();
        let rest_point = rest_positions[index];
        let skinned = rest.skin_point(
            rest_point,
            &influences,
            &posed_mats[..joints.min(posed_mats.len())],
            &rest_mats[..joints.min(rest_mats.len())],
        );
        let current = mesh.positions[index];
        let deformed = if blend >= 1.0 {
            skinned
        } else {
            current.lerp(skinned, blend)
        };
        if let Some(slot) = out.positions.get_mut(index) {
            *slot = deformed;
        }
        let move_distance = deformed.distance(current);
        if move_distance > 1e-5 {
            moved += 1;
            max_move = max_move.max(move_distance);
        }
    }
    if points > 0 {
        out.compute_normals();
    }
    (out, moved, max_move)
}

pub fn eval_point_deform(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    clear_last_error();
    let group = p.string(D_GROUP);
    let blend = p.f(D_BLEND).clamp(0.0, 1.0);
    let rest_mode = p.ev(D_REST).min(1);
    let Some(mesh) = inputs.first().and_then(|input| *input).cloned() else {
        record_error("Point Deform: connect a captured geometry on input 1.");
        return Geometry::new();
    };
    let has_weights = mesh
        .attributes
        .arrays
        .get("capture_joints")
        .is_some_and(|column| column.len() == mesh.point_count())
        && mesh
            .attributes
            .arrays
            .get("capture_weights")
            .is_some_and(|column| column.len() == mesh.point_count());
    if !has_weights {
        let message = "Point Deform: input 1 has no capture weights (connect Capture first).";
        record_error(message);
        return with_error(mesh, message);
    }
    let Some(posed_geo) = inputs.get(1).and_then(|input| *input) else {
        let message = "Point Deform: connect the posed skeleton on input 2.";
        record_error(message);
        return with_error(mesh, message);
    };
    let Some(posed) = Skeleton::from_geometry(posed_geo) else {
        let message = "Point Deform: input 2 is not a skeleton.";
        record_error(message);
        return with_error(mesh, message);
    };
    let rest = if rest_mode == 1 {
        match inputs
            .get(2)
            .and_then(|input| *input)
            .and_then(Skeleton::from_geometry)
        {
            Some(skeleton) => skeleton,
            None => {
                let message =
                    "Point Deform: Rest skeleton is set to Input 3 but input 3 has no skeleton.";
                record_error(message);
                return with_error(mesh, message);
            }
        }
    } else {
        match mesh
            .detail_attributes
            .strings
            .get("capture_skeleton")
            .and_then(|texts| texts.first())
            .and_then(|json| serde_json::from_str::<Skeleton>(json).ok())
        {
            Some(skeleton) => skeleton,
            None => {
                let message = "Point Deform: the captured geometry has no rest skeleton; capture it again or connect the rest skeleton on input 3.";
                record_error(message);
                return with_error(mesh, message);
            }
        }
    };
    if rest.joints.len() != posed.joints.len() {
        let message = format!(
            "Point Deform: the rest skeleton has {} joints but the posed skeleton has {}.",
            rest.joints.len(),
            posed.joints.len()
        );
        record_error(&message);
        return with_error(mesh, &message);
    }
    let pose = pose_from_geometry(posed_geo, posed.joints.len());
    let (mut out, moved, max_move) = deform_points(&mesh, &rest, &posed, &pose, blend, group);
    out.detail_attributes
        .floats
        .insert("deform_points".to_string(), vec![mesh.point_count() as f32]);
    out.detail_attributes
        .floats
        .insert("deform_moved".to_string(), vec![moved as f32]);
    out.detail_attributes
        .floats
        .insert("deform_max_move".to_string(), vec![max_move]);
    out.detail_attributes
        .floats
        .insert("deform_bones".to_string(), vec![rest.joints.len() as f32]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_finite(geometry: &Geometry) {
        for point in &geometry.positions {
            assert!(point.is_finite(), "non-finite point {point:?}");
        }
    }

    fn chain_pose(values: Vec<Value>) -> Values {
        Values(values)
    }

    #[test]
    fn skeleton_chain_builds_joints_parents_and_bones() {
        let skeleton = Skeleton::chain(4, 0.8, Vec3::new(0.0, 0.0, 0.0), "arm");
        assert_eq!(skeleton.joints.len(), 4);
        assert_eq!(skeleton.joints[0].parent, None);
        assert_eq!(skeleton.joints[3].parent, Some(2));
        assert_eq!(skeleton.joints[3].name, "arm4");
        assert!((skeleton.joints[2].rest_pos.y - 1.6).abs() < 1e-6);
        let geometry = skeleton_geometry(&skeleton, &Pose::rest(4), 0.07, None, None);
        assert!(geometry.point_count() > 4);
        assert_finite(&geometry);
        assert_eq!(
            geometry.detail_attributes.floats["skeleton_joints"],
            vec![4.0]
        );
        assert_eq!(
            geometry.detail_attributes.floats["skeleton_roots"],
            vec![1.0]
        );
        let names = &geometry.attributes.strings["name"];
        assert_eq!(names[0], "arm1");
        assert_eq!(geometry.attributes.ints["parent"][3], 2);
        // The detail JSON round trips back to the same hierarchy.
        let parsed = Skeleton::from_geometry(&geometry).expect("parsed skeleton");
        assert_eq!(parsed.joints.len(), 4);
        assert_eq!(parsed.joints[2].parent, Some(1));
        assert!((parsed.joints[3].rest_pos.y - 2.4).abs() < 1e-5);
    }

    #[test]
    fn skeleton_from_points_builds_a_chain_and_reads_parent_attribute() {
        let mut points = Geometry::new();
        for position in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.5, 1.4, 0.0),
        ] {
            points.add_point(position, Vec3::Y, Vec3::ONE, 0.05);
        }
        let params = chain_pose(vec![
            Value::Int(4),
            Value::Float(0.9),
            Value::Enum(0),
            Value::Vec3(Vec3::ZERO),
            Value::Text("j".to_string()),
            Value::Float(0.06),
        ]);
        let out = eval_skeleton(Some(&points), &params);
        let skeleton = Skeleton::from_geometry(&out).expect("skeleton");
        assert_eq!(skeleton.joints.len(), 4);
        assert_eq!(skeleton.joints[1].parent, Some(0));
        assert!((skeleton.joints[1].rest_pos - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);
        // Parent attribute mode: point 3 names point 1 as its parent.
        points
            .attributes
            .ints
            .insert("parent".to_string(), vec![-1, 0, 1, 1]);
        let mut params2 = params.clone();
        params2.0[SK_PARENT] = Value::Enum(1);
        let out = eval_skeleton(Some(&points), &params2);
        let skeleton = Skeleton::from_geometry(&out).expect("skeleton");
        assert_eq!(skeleton.joints[3].parent, Some(1));
        assert_eq!(skeleton.children(1), vec![2, 3]);
        // Nearest mode builds a tree from an unsorted point cloud.
        let mut params3 = params;
        params3.0[SK_PARENT] = Value::Enum(2);
        let out = eval_skeleton(Some(&points), &params3);
        let skeleton = Skeleton::from_geometry(&out).expect("skeleton");
        assert_eq!(skeleton.joints.len(), 4);
        assert_eq!(skeleton.joints[0].parent, None);
        assert!(skeleton.validate().is_ok());
    }

    #[test]
    fn missing_parent_attribute_reports_an_error_and_falls_back_to_a_chain() {
        let mut points = Geometry::new();
        points.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 0.05);
        points.add_point(Vec3::new(0.0, 1.0, 0.0), Vec3::Y, Vec3::ONE, 0.05);
        let params = chain_pose(vec![
            Value::Int(2),
            Value::Float(0.9),
            Value::Enum(1),
            Value::Vec3(Vec3::ZERO),
            Value::Text("j".to_string()),
            Value::Float(0.06),
        ]);
        let out = eval_skeleton(Some(&points), &params);
        assert!(last_error().is_some_and(|error| error.contains("no parent attribute")));
        let skeleton = Skeleton::from_geometry(&out).expect("skeleton");
        assert_eq!(skeleton.joints[1].parent, Some(0));
    }

    #[test]
    fn capture_weights_are_normalised_bounded_and_deterministic() {
        let skeleton = Skeleton::chain(3, 0.7, Vec3::ZERO, "j");
        let mut mesh = Geometry::new();
        for index in 0..12 {
            let y = index as f32 * 0.18;
            mesh.add_point(
                Vec3::new(0.15 * (index as f32).sin(), y, 0.1),
                Vec3::Y,
                Vec3::ONE,
                0.05,
            );
        }
        let captured = capture(&mesh, &skeleton, 0, 2, 2.0, 0.0, "");
        let joints = &captured.attributes.arrays["capture_joints"];
        let weights = &captured.attributes.arrays["capture_weights"];
        assert_eq!(joints.len(), 12);
        for index in 0..12 {
            assert!(!joints[index].is_empty());
            assert!(joints[index].len() <= 2, "max influences respected");
            let sum: f32 = weights[index].iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "weights sum to {sum}");
            assert!(
                weights[index]
                    .iter()
                    .all(|weight| *weight >= 0.0 && *weight <= 1.0)
            );
            let dominant = captured.attributes.ints["capture_bone"][index];
            assert!((0..3).contains(&dominant));
            assert_eq!(joints[index][0] as i32, dominant);
        }
        // Points near the top joint lean toward joint 2.
        let top = &joints[11];
        assert_eq!(top[0] as usize, 2, "top point follows the top joint");
        assert_eq!(
            captured.detail_attributes.floats["capture_bones"],
            vec![3.0]
        );
        // Nearest method gives a single rigid influence.
        let rigid = capture(&mesh, &skeleton, 1, 4, 2.0, 0.0, "");
        assert!(
            rigid.attributes.arrays["capture_weights"]
                .iter()
                .all(|weights| weights.len() == 1)
        );
        // Different falloff changes the weights but not their sum.
        let soft = capture(&mesh, &skeleton, 0, 2, 0.5, 0.0, "");
        assert_ne!(soft.attributes.arrays["capture_weights"][5], weights[5]);
        assert_finite(&captured);
    }

    #[test]
    fn capture_sops_report_a_missing_skeleton_and_bad_group() {
        let skeleton = Skeleton::chain(2, 1.0, Vec3::ZERO, "j");
        let skeleton_geo = skeleton_geometry(&skeleton, &Pose::rest(2), 0.06, None, None);
        let mut mesh = Geometry::new();
        for index in 0..4 {
            mesh.add_point(
                Vec3::new(0.0, index as f32 * 0.4, 0.0),
                Vec3::Y,
                Vec3::ONE,
                0.05,
            );
        }
        let params = chain_pose(vec![
            Value::Enum(0),
            Value::Int(4),
            Value::Float(2.0),
            Value::Float(0.0),
            Value::Text(String::new()),
        ]);
        let missing = eval_capture(&[Some(&mesh), None], &params);
        assert!(last_error().is_some_and(|error| error.contains("input 2")));
        assert!(
            missing
                .detail_attributes
                .strings
                .contains_key("rigging_error")
        );
        let ok = eval_capture(&[Some(&mesh), Some(&skeleton_geo)], &params);
        assert!(last_error().is_none());
        assert_eq!(ok.attributes.arrays["capture_joints"].len(), 4);
        let none = eval_capture(&[None, Some(&skeleton_geo)], &params);
        assert!(last_error().is_some_and(|error| error.contains("input 1")));
        assert!(none.is_empty());
        let mut bad_group = params.clone();
        bad_group.0[C_GROUP] = Value::Text("nope".to_string());
        let _ = eval_capture(&[Some(&mesh), Some(&skeleton_geo)], &bad_group);
        assert!(last_error().is_some_and(|error| error.contains("nope")));
        // A group mask limits which points are captured.
        mesh.groups.points.insert("top".to_string(), vec![2, 3]);
        let mut grouped = params;
        grouped.0[C_GROUP] = Value::Text("top".to_string());
        let out = eval_capture(&[Some(&mesh), Some(&skeleton_geo)], &grouped);
        assert!(out.attributes.arrays["capture_weights"][0].is_empty());
        assert!(!out.attributes.arrays["capture_weights"][2].is_empty());
    }

    #[test]
    fn fk_rotation_swings_children_around_their_parent_joint() {
        let skeleton = Skeleton::chain(3, 1.0, Vec3::ZERO, "j");
        let mut pose = Pose::rest(3);
        // Rotate joint 1 by 90 degrees about Z: its child at (0, 1, 0)
        // swings to (-1, 0, 0) plus the joint's own height of 1.
        pose.rotations[1] = Vec3::new(0.0, 0.0, 90.0);
        let worlds = skeleton.world_matrices(&pose);
        let joint1 = worlds[1].w_axis.truncate();
        let joint2 = worlds[2].w_axis.truncate();
        assert!((joint1 - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-4);
        assert!((joint2 - Vec3::new(-1.0, 1.0, 0.0)).length() < 1e-4);
        // Root rotation carries the whole chain.
        let mut root_pose = Pose::rest(3);
        root_pose.rotations[0] = Vec3::new(0.0, 0.0, 90.0);
        let worlds = skeleton.world_matrices(&root_pose);
        assert!((worlds[2].w_axis.truncate() - Vec3::new(-2.0, 0.0, 0.0)).length() < 1e-4);
        // Translation moves a joint and its subtree.
        let mut move_pose = Pose::rest(3);
        move_pose.translations[1] = Vec3::new(0.5, 0.0, 0.0);
        let worlds = skeleton.world_matrices(&move_pose);
        assert!((worlds[2].w_axis.truncate() - Vec3::new(0.5, 2.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn ik_reaches_a_reachable_target_and_reports_an_unreachable_one() {
        let skeleton = Skeleton::chain(3, 1.0, Vec3::ZERO, "j");
        // Target 1.5 out along +X from the middle joint: reachable (2 m).
        let mut pose = Pose::rest(3);
        let target = Vec3::new(1.5, 1.0, 0.0);
        let result = solve_ik(&skeleton, &mut pose, 2, target, 3, 64, 1e-3).expect("ik");
        assert!(
            result.reached,
            "error {} after {} iterations",
            result.error, result.iterations
        );
        assert!(result.error < 1e-3);
        assert_eq!(result.chain, vec![0, 1, 2]);
        assert!(result.iterations > 0 && result.iterations <= 64);
        let worlds = skeleton.world_matrices(&pose);
        assert!(worlds[2].w_axis.truncate().distance(target) < 1e-3);
        // A target beyond the chain length: closest reach stays on the chain.
        let mut pose = Pose::rest(3);
        let far = Vec3::new(0.0, 10.0, 0.0);
        let result = solve_ik(&skeleton, &mut pose, 2, far, 3, 32, 1e-3).expect("ik");
        assert!(!result.reached);
        let worlds = skeleton.world_matrices(&pose);
        let end = worlds[2].w_axis.truncate();
        assert!(
            end.distance(far) >= 2.0 - 1e-3,
            "end {end:?} cannot reach {far:?}"
        );
        assert!(
            (end.length() - 2.0).abs() < 0.05,
            "chain stays straight toward target"
        );
        // Invalid joint index is an error.
        assert!(solve_ik(&skeleton, &mut pose, 9, target, 3, 8, 1e-3).is_err());
        // One-joint chain cannot rotate and reports the distance.
        let mut pose = Pose::rest(3);
        let result = solve_ik(&skeleton, &mut pose, 2, target, 1, 8, 1e-3).expect("ik");
        assert_eq!(result.rotations, 0);
        assert!(!result.reached);
    }

    #[test]
    fn rig_pose_fk_and_ik_outputs_geometry_and_readbacks() {
        let skeleton = Skeleton::chain(4, 0.8, Vec3::ZERO, "j");
        let skeleton_geo = skeleton_geometry(&skeleton, &Pose::rest(4), 0.07, None, None);
        let mut params = chain_pose(vec![
            Value::Float(12.0),
            Value::Text(String::new()),
            Value::Int(1),
            Value::Vec3(Vec3::new(0.0, 0.0, 35.0)),
            Value::Vec3(Vec3::ZERO),
            Value::Bool(false),
            Value::Int(3),
            Value::Vec3(Vec3::new(1.2, 1.6, 0.0)),
            Value::Int(4),
            Value::Int(32),
            Value::Float(0.001),
            Value::Float(1.0),
            Value::Bool(true),
            Value::Bool(true),
        ]);
        let fk = eval_rig_pose(&[Some(&skeleton_geo)], &params);
        assert!(last_error().is_none());
        assert_finite(&fk);
        let pose = pose_from_geometry(&fk, 4);
        assert!((pose.rotations[1].z - 35.0).abs() < 1e-4);
        assert!(fk.detail_attributes.floats["rig_joints"] == vec![4.0]);
        assert_eq!(
            fk.detail_attributes.strings["rig_clip"],
            vec![String::new()]
        );
        let posed = Skeleton::from_geometry(&fk).unwrap();
        let worlds = posed.world_matrices(&pose);
        // Rotation at joint 1 moves the leaf off the straight line.
        assert!((worlds[3].w_axis.truncate().x - 0.0).abs() > 0.2);
        // IK toward a reachable point.
        params.0[R_ROTATE] = Value::Vec3(Vec3::ZERO);
        params.0[R_IK] = Value::Bool(true);
        let ik = eval_rig_pose(&[Some(&skeleton_geo)], &params);
        assert!(last_error().is_none());
        let reached = ik.detail_attributes.floats["rig_ik_reached"][0];
        assert_eq!(
            reached, 1.0,
            "ik error {}",
            ik.detail_attributes.floats["rig_ik_error"][0]
        );
        assert!(ik.detail_attributes.floats["rig_ik_iterations"][0] >= 1.0);
        assert!(ik.detail_attributes.floats["rig_ik_error"][0] < 0.01);
        // Missing input and non-skeleton input report errors.
        let missing = eval_rig_pose(&[None], &params);
        assert!(missing.is_empty());
        assert!(last_error().is_some_and(|error| error.contains("input 1")));
        let mut box_geo = Geometry::new();
        box_geo.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 0.1);
        let _ = eval_rig_pose(&[Some(&box_geo)], &params);
        // A single point is read as a one-joint skeleton, so IK on joint 3 is
        // clamped to joint 0 and succeeds trivially.
    }

    #[test]
    fn unknown_clip_reports_an_error_and_returns_the_rest_pose() {
        let skeleton = Skeleton::chain(2, 1.0, Vec3::ZERO, "j");
        let geometry = skeleton_geometry(&skeleton, &Pose::rest(2), 0.07, None, None);
        let params = chain_pose(vec![
            Value::Float(1.0),
            Value::Text("missing".to_string()),
            Value::Int(0),
            Value::Vec3(Vec3::ZERO),
            Value::Vec3(Vec3::ZERO),
            Value::Bool(false),
            Value::Int(1),
            Value::Vec3(Vec3::ZERO),
            Value::Int(2),
            Value::Int(8),
            Value::Float(0.001),
            Value::Float(1.0),
            Value::Bool(true),
            Value::Bool(true),
        ]);
        publish_clips(&[]);
        let out = eval_rig_pose(&[Some(&geometry)], &params);
        assert!(last_error().is_some_and(|error| error.contains("missing")));
        let pose = pose_from_geometry(&out, 2);
        assert!(pose.is_rest());
    }

    #[test]
    fn point_deform_skins_captured_points_and_recomputes_normals() {
        let skeleton = Skeleton::chain(3, 1.0, Vec3::ZERO, "j");
        let mut mesh = Geometry::new();
        // A small triangle strip along the chain.
        let a = mesh.add_point(Vec3::new(-0.2, 0.2, 0.0), Vec3::Z, Vec3::ONE, 0.05);
        let b = mesh.add_point(Vec3::new(0.2, 0.2, 0.0), Vec3::Z, Vec3::ONE, 0.05);
        let c = mesh.add_point(Vec3::new(0.0, 2.2, 0.0), Vec3::Z, Vec3::ONE, 0.05);
        mesh.add_tri(a, b, c);
        mesh.compute_normals();
        let captured = capture(&mesh, &skeleton, 0, 3, 2.0, 0.0, "");
        let skeleton_geo = skeleton_geometry(&skeleton, &Pose::rest(3), 0.07, None, None);
        // Rest pose deform leaves the points where they are.
        let params = chain_pose(vec![
            Value::Text(String::new()),
            Value::Float(1.0),
            Value::Enum(0),
        ]);
        let rest_out = eval_point_deform(&[Some(&captured), Some(&skeleton_geo)], &params);
        assert!(last_error().is_none());
        assert!(rest_out.detail_attributes.floats["deform_max_move"][0] < 1e-5);
        for (before, after) in mesh.positions.iter().zip(rest_out.positions.iter()) {
            assert!(before.distance(*after) < 1e-4);
        }
        // Pose joint 1 by 90 degrees about Z: the top point swings left.
        let mut pose = Pose::rest(3);
        pose.rotations[1] = Vec3::new(0.0, 0.0, 90.0);
        let posed_geo = {
            let mut geo = skeleton_geometry(&skeleton, &pose, 0.07, None, None);
            geo.detail_attributes.strings.insert(
                "rig_pose".to_string(),
                vec![serde_json::to_string(&pose).unwrap()],
            );
            geo
        };
        let out = eval_point_deform(&[Some(&captured), Some(&posed_geo)], &params);
        assert!(last_error().is_none());
        assert!(out.detail_attributes.floats["deform_max_move"][0] > 0.5);
        assert!(out.detail_attributes.floats["deform_moved"][0] >= 1.0);
        // The top point was weighted to the upper joints, so it moved.
        assert!(out.positions[2].distance(mesh.positions[2]) > 0.2);
        // Blend 0 keeps the input shape.
        let mut reduced = params.clone();
        reduced.0[D_BLEND] = Value::Float(0.0);
        let unchanged = eval_point_deform(&[Some(&captured), Some(&posed_geo)], &reduced);
        assert_eq!(unchanged.positions, mesh.positions);
        // Errors: no weights, missing skeleton.
        let _ = eval_point_deform(&[Some(&mesh), Some(&posed_geo)], &params);
        assert!(last_error().is_some_and(|error| error.contains("no capture weights")));
        let _ = eval_point_deform(&[Some(&captured), None], &params);
        assert!(last_error().is_some_and(|error| error.contains("input 2")));
    }

    #[test]
    fn clip_keys_sample_linearly_and_loop() {
        let mut clip =
            make_clip("swing", "1:1:0,0,0; 1:13:0,0,60", 1.0, 13.0, 24.0, false).expect("clip");
        assert_eq!(clip.range(), (1.0, 13.0));
        assert_eq!(clip.key_frames(), vec![1.0, 13.0]);
        let start = clip.sample(1.0);
        assert_eq!(start.len(), 1);
        assert!(start[0].rotation.length() < 1e-6);
        let middle = clip.sample(7.0);
        assert!((middle[0].rotation.z - 30.0).abs() < 1e-4);
        let end = clip.sample(13.0);
        assert!((end[0].rotation.z - 60.0).abs() < 1e-4);
        // Outside the range keys hold.
        assert!((clip.sample(0.0)[0].rotation.z).abs() < 1e-6);
        assert!((clip.sample(99.0)[0].rotation.z - 60.0).abs() < 1e-4);
        // A looped clip wraps the frame into its range.
        clip.looped = true;
        let wrapped = clip.sample(25.0);
        assert!(
            (wrapped[0].rotation.z).abs() < 1e-4,
            "frame 25 wraps to frame 1"
        );
        assert!((clip.sample(19.0)[0].rotation.z - 30.0).abs() < 1e-4);
        // Range comes from keys when start/end are zero.
        let mut auto = make_clip(
            "auto",
            "1:4:0,0,0:0,0.5,0; 1:8:0,0,90:0,1,0",
            0.0,
            0.0,
            0.0,
            false,
        )
        .expect("clip");
        assert_eq!(auto.range(), (4.0, 8.0));
        assert_eq!(auto.fps_or_default(), 24.0);
        let mid = auto.sample(6.0);
        assert!((mid[0].rotation.z - 45.0).abs() < 1e-4);
        assert!((mid[0].translation.y - 0.75).abs() < 1e-4);
        // Edit helpers.
        auto.set_key(2, 4.0, Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
        assert_eq!(auto.animated_joints(), vec![1, 2]);
        assert!(auto.remove_key(2, 4.0));
        assert!(!auto.remove_key(2, 4.0));
        assert_eq!(auto.animated_joints(), vec![1]);
        // Bad key text is refused with a readable message.
        assert!(parse_clip_keys("").is_err());
        assert!(parse_clip_keys("1:2:0,0").is_err());
        assert!(parse_clip_keys("x:2:0,0,0").is_err());
        assert!(parse_clip_keys("1:2:0,0,nan").is_err());
        assert!(make_clip("", "1:1:0,0,0", 1.0, 24.0, 24.0, false).is_err());
        let summary = clip_summary(&auto);
        assert!(summary.contains("clip auto"));
        assert!(summary.contains("keys 2"));
    }

    #[test]
    fn published_clip_is_played_by_rig_pose_frame_by_frame() {
        let skeleton = Skeleton::chain(3, 1.0, Vec3::ZERO, "j");
        let geometry = skeleton_geometry(&skeleton, &Pose::rest(3), 0.07, None, None);
        let clip =
            make_clip("wave", "1:1:0,0,0; 1:25:0,0,80", 1.0, 25.0, 24.0, false).expect("clip");
        publish_clips(&[clip]);
        let params = chain_pose(vec![
            Value::Float(1.0),
            Value::Text("wave".to_string()),
            Value::Int(0),
            Value::Vec3(Vec3::ZERO),
            Value::Vec3(Vec3::ZERO),
            Value::Bool(false),
            Value::Int(2),
            Value::Vec3(Vec3::ZERO),
            Value::Int(2),
            Value::Int(8),
            Value::Float(0.001),
            Value::Float(1.0),
            Value::Bool(false),
            Value::Bool(true),
        ]);
        let tip_at = |frame: f32| -> Vec3 {
            let mut p = params.clone();
            p.0[R_FRAME] = Value::Float(frame);
            let out = eval_rig_pose(&[Some(&geometry)], &p);
            let pose = pose_from_geometry(&out, 3);
            skeleton.world_matrices(&pose)[2].w_axis.truncate()
        };
        let frame1 = tip_at(1.0);
        let frame13 = tip_at(13.0);
        let frame25 = tip_at(25.0);
        assert!((frame1 - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-4);
        // Frame 13 is halfway: 40 degrees about Z at joint 1, which sits at
        // (0, 1, 0), so the tip swings around that pivot.
        let expected = Vec3::new(
            -40f32.to_radians().sin(),
            1.0 + 40f32.to_radians().cos(),
            0.0,
        );
        assert!(
            (frame13 - expected).length() < 0.02,
            "frame 13 tip {frame13:?} vs {expected:?}"
        );
        // Frame 25 is 80 degrees.
        let expected = Vec3::new(
            -80f32.to_radians().sin(),
            1.0 + 80f32.to_radians().cos(),
            0.0,
        );
        assert!(
            (frame25 - expected).length() < 0.02,
            "frame 25 tip {frame25:?} vs {expected:?}"
        );
        assert!(frame1.distance(frame13) > 0.5);
        assert!(frame13.distance(frame25) > 0.5);
        publish_clips(&[]);
    }
}
