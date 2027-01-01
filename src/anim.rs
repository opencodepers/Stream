//! Frame animation: keyframe curves, named channels and the playbar state.
//!
//! Channels are keyed by a numeric id so that they can animate any scalar
//! parameter *and* the components of a vector parameter: the id is
//! `parameter_index * 4 + component`. The graph resolves the animated value
//! at the current frame before evaluating a node. A vector parameter's three
//! component channels are also edited together as a [`VectorChannel`], so one
//! vector key sets X, Y and Z at the same frame and moves or deletes as one
//! unit.
//!
//! A channel is a list of keys. Each key has a frame, a value, an
//! interpolation mode and two optional tangent slopes (value units per frame):
//! Beziers ease with the chosen slopes, Smooth eases with the classic
//! smoothstep curve, Linear is a straight line and Constant holds the left
//! key until the next one. A key with no tangent uses the automatic
//! Catmull-Rom slope of its neighbours, so a fresh Bezier key is already
//! smooth and a flat tangent is asked for explicitly with `Some(0.0)`.

use std::collections::HashMap;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Interpolation between two neighbouring keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Interpolation {
    #[default]
    Smooth,
    /// Sample and hold: the left key's value is kept until the next key.
    Constant,
    Linear,
    /// Cubic Hermite curve using the key tangents.
    Bezier,
}

impl Interpolation {
    /// Every interpolation mode, in menu order.
    pub const ALL: [Interpolation; 4] = [
        Interpolation::Smooth,
        Interpolation::Constant,
        Interpolation::Linear,
        Interpolation::Bezier,
    ];

    /// The name the animation editor shows.
    pub fn label(self) -> &'static str {
        match self {
            Interpolation::Smooth => "Smooth",
            Interpolation::Constant => "Hold",
            Interpolation::Linear => "Linear",
            Interpolation::Bezier => "Bezier",
        }
    }

    /// Read a mode name, including the aliases used in text and CLI flags.
    pub fn from_label(text: &str) -> Option<Interpolation> {
        let name = text.trim().to_ascii_lowercase();
        Interpolation::ALL.into_iter().find(|mode| {
            mode.label().eq_ignore_ascii_case(&name)
                || matches!(
                    (mode, name.as_str()),
                    (
                        Interpolation::Constant,
                        "constant" | "step" | "samplehold" | "sample hold" | "sample & hold"
                    ) | (Interpolation::Smooth, "ease" | "smoothstep")
                        | (Interpolation::Bezier, "hermite" | "curve")
                )
        })
    }
}

/// A single keyframe on a channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub frame: f32,
    pub value: f32,
    #[serde(default)]
    pub interp: Interpolation,
    /// Incoming tangent slope in value units per frame. `None` is automatic.
    #[serde(default)]
    pub in_tangent: Option<f32>,
    /// Outgoing tangent slope in value units per frame. `None` is automatic.
    #[serde(default)]
    pub out_tangent: Option<f32>,
}

impl Default for Key {
    fn default() -> Self {
        Self {
            frame: 0.0,
            value: 0.0,
            interp: Interpolation::Smooth,
            in_tangent: None,
            out_tangent: None,
        }
    }
}

impl Key {
    /// A key with the default mode and automatic tangents.
    pub fn new(frame: f32, value: f32, interp: Interpolation) -> Self {
        Self {
            frame,
            value,
            interp,
            in_tangent: None,
            out_tangent: None,
        }
    }
}

/// A scalar animation curve. Values ease between neighbouring keys.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub keys: Vec<Key>,
}

impl Channel {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The index of the key at `frame`, when there is one.
    pub fn key_index(&self, frame: f32) -> Option<usize> {
        self.keys
            .iter()
            .position(|key| (key.frame - frame).abs() < 0.01)
    }

    /// The value the curve would have at `frame` when every key uses the
    /// smooth default. Used by the interpolation menu before a scene stores
    /// tangents.
    pub fn at(&self, frame: f32) -> Option<f32> {
        self.value(frame)
    }

    /// The automatic Catmull-Rom slope at key `index`, in value units per
    /// frame. End keys take the slope of the one segment they touch.
    pub fn auto_slope(&self, index: usize) -> f32 {
        let Some(key) = self.keys.get(index) else {
            return 0.0;
        };
        let prev = if index > 0 {
            Some(self.keys[index - 1])
        } else {
            None
        };
        let next = self.keys.get(index + 1).copied();
        match (prev, next) {
            (Some(prev), Some(next)) => {
                let span = (next.frame - prev.frame).max(1e-5);
                (next.value - prev.value) / span
            }
            (None, Some(next)) => {
                let span = (next.frame - key.frame).max(1e-5);
                (next.value - key.value) / span
            }
            (Some(prev), None) => {
                let span = (key.frame - prev.frame).max(1e-5);
                (key.value - prev.value) / span
            }
            (None, None) => 0.0,
        }
    }

    /// The outgoing slope of key `index`: the stored tangent or the automatic
    /// slope when the key leaves it unset.
    pub fn out_slope(&self, index: usize) -> f32 {
        let key = self.keys[index];
        key.out_tangent.unwrap_or_else(|| self.auto_slope(index))
    }

    /// The incoming slope of key `index`: the stored tangent or the automatic
    /// slope when the key leaves it unset.
    pub fn in_slope(&self, index: usize) -> f32 {
        let key = self.keys[index];
        key.in_tangent.unwrap_or_else(|| self.auto_slope(index))
    }

    /// A finite difference slope of the curve at `frame`, by central
    /// difference over half a frame. The animation editor shows this beside
    /// the key tangents.
    pub fn slope_at(&self, frame: f32) -> Option<f32> {
        let step = 0.25;
        let before = self.value(frame - step)?;
        let after = self.value(frame + step)?;
        Some((after - before) / (2.0 * step))
    }

    /// The channel's value at `frame`, clamped outside the key range.
    pub fn value(&self, frame: f32) -> Option<f32> {
        let first = self.keys.first()?;
        let last = self.keys.last()?;
        if frame <= first.frame {
            return Some(first.value);
        }
        if frame >= last.frame {
            return Some(last.value);
        }
        let index = self
            .keys
            .partition_point(|key| key.frame <= frame)
            .saturating_sub(1);
        let a = self.keys[index];
        let b = self.keys[index + 1];
        let span = (b.frame - a.frame).max(1e-5);
        let t = ((frame - a.frame) / span).clamp(0.0, 1.0);
        Some(match a.interp {
            Interpolation::Constant => a.value,
            Interpolation::Linear => a.value + (b.value - a.value) * t,
            Interpolation::Smooth => {
                let eased = t * t * (3.0 - 2.0 * t);
                a.value + (b.value - a.value) * eased
            }
            Interpolation::Bezier => {
                // Cubic Hermite basis: h00, h10, h01, h11.
                let t2 = t * t;
                let t3 = t2 * t;
                let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
                let h10 = t3 - 2.0 * t2 + t;
                let h01 = -2.0 * t3 + 3.0 * t2;
                let h11 = t3 - t2;
                let m0 = self.out_slope(index);
                let m1 = self.in_slope(index + 1);
                h00 * a.value + h10 * span * m0 + h01 * b.value + h11 * span * m1
            }
        })
    }

    pub fn has_key(&self, frame: f32) -> bool {
        self.key_index(frame).is_some()
    }

    /// Insert or update the key at `frame` with smooth interpolation.
    #[allow(dead_code)]
    pub fn set(&mut self, frame: f32, value: f32) -> bool {
        self.set_with(frame, value, Interpolation::Smooth)
    }

    #[allow(dead_code)]
    /// Insert or update the key at `frame` with the given interpolation.
    pub fn set_with(&mut self, frame: f32, value: f32, interp: Interpolation) -> bool {
        if let Some(key) = self
            .keys
            .iter_mut()
            .find(|key| (key.frame - frame).abs() < 0.01)
        {
            let changed = (key.value - value).abs() > f32::EPSILON || key.interp != interp;
            key.value = value;
            key.interp = interp;
            return changed;
        }
        self.keys.push(Key::new(frame, value, interp));
        self.keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        true
    }

    /// Insert or update a key with explicit tangents. `None` keeps automatic
    /// slope for that side.
    pub fn set_bezier(
        &mut self,
        frame: f32,
        value: f32,
        in_tangent: Option<f32>,
        out_tangent: Option<f32>,
    ) -> bool {
        let changed = self.set_with(frame, value, Interpolation::Bezier);
        let mut changed = changed;
        if let Some(key) = self
            .keys
            .iter_mut()
            .find(|key| (key.frame - frame).abs() < 0.01)
        {
            if key.in_tangent != in_tangent || key.out_tangent != out_tangent {
                key.in_tangent = in_tangent;
                key.out_tangent = out_tangent;
                changed = true;
            }
        }
        changed
    }

    /// Set the incoming and outgoing tangents of an existing key. `None`
    /// restores the automatic Catmull-Rom slope on that side.
    pub fn set_tangents(
        &mut self,
        frame: f32,
        in_tangent: Option<f32>,
        out_tangent: Option<f32>,
    ) -> bool {
        let Some(key) = self
            .keys
            .iter_mut()
            .find(|key| (key.frame - frame).abs() < 0.01)
        else {
            return false;
        };
        if key.in_tangent == in_tangent && key.out_tangent == out_tangent {
            return false;
        }
        key.in_tangent = in_tangent;
        key.out_tangent = out_tangent;
        true
    }

    /// Set one side's tangent: `incoming` true for the incoming slope, false
    /// for the outgoing slope.
    pub fn set_tangent(&mut self, frame: f32, incoming: bool, slope: Option<f32>) -> bool {
        let Some(key) = self
            .keys
            .iter()
            .find(|key| (key.frame - frame).abs() < 0.01)
            .copied()
        else {
            return false;
        };
        if incoming {
            self.set_tangents(frame, slope, key.out_tangent)
        } else {
            self.set_tangents(frame, key.in_tangent, slope)
        }
    }

    /// Move the key at `from` to `to`, keeping its value, mode and tangents.
    /// Returns false when there is no key at `from` or another key already
    /// sits at `to`.
    pub fn move_key(&mut self, from: f32, to: f32) -> bool {
        let Some(index) = self.key_index(from) else {
            return false;
        };
        if index != self.key_index(to).unwrap_or(usize::MAX) && self.has_key(to) {
            return false;
        }
        self.keys[index].frame = to;
        self.keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        true
    }

    #[allow(dead_code)]

    /// Backwards-friendly alias for `set_with`.
    pub fn set_key(&mut self, frame: f32, value: f32, interp: Interpolation) -> bool {
        self.set_with(frame, value, interp)
    }

    #[allow(dead_code)]
    pub fn set_interp(&mut self, frame: f32, interp: Interpolation) -> bool {
        if let Some(key) = self
            .keys
            .iter_mut()
            .find(|key| (key.frame - frame).abs() < 0.01)
        {
            if key.interp == interp {
                return false;
            }
            key.interp = interp;
            return true;
        }
        false
    }

    /// Remove the key at `frame`, if there is one.
    pub fn remove(&mut self, frame: f32) -> bool {
        let before = self.keys.len();
        self.keys.retain(|key| (key.frame - frame).abs() >= 0.01);
        before != self.keys.len()
    }

    /// The neighbouring key frames around `frame`: the previous and next key
    /// in time, clamped to the ends.
    pub fn neighbours(&self, frame: f32) -> (Option<f32>, Option<f32>) {
        let before = self
            .keys
            .iter()
            .filter(|key| key.frame < frame - 0.01)
            .map(|key| key.frame)
            .next_back();
        let after = self
            .keys
            .iter()
            .find(|key| key.frame > frame + 0.01)
            .map(|key| key.frame);
        (before, after)
    }

    /// The frame of the next key after `frame`, or the last key's frame.
    pub fn next_key_frame(&self, frame: f32) -> Option<f32> {
        self.keys
            .iter()
            .find(|key| key.frame > frame + 0.01)
            .map(|key| key.frame)
    }

    /// The frame of the previous key before `frame`.
    pub fn previous_key_frame(&self, frame: f32) -> Option<f32> {
        self.keys
            .iter()
            .filter(|key| key.frame < frame - 0.01)
            .map(|key| key.frame)
            .next_back()
    }

    /// Scale every key frame about `pivot` by `factor` (retime) and scale the
    /// tangents by the same factor so the curve keeps its shape.
    pub fn retime(&mut self, pivot: f32, factor: f32) {
        if factor.abs() < 1e-4 {
            return;
        }
        for key in &mut self.keys {
            key.frame = pivot + (key.frame - pivot) * factor;
            if let Some(slope) = key.in_tangent.as_mut() {
                *slope /= factor;
            }
            if let Some(slope) = key.out_tangent.as_mut() {
                *slope /= factor;
            }
        }
        self.keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    }

    /// Shift every key by `offset` frames.
    pub fn shift(&mut self, offset: f32) {
        for key in &mut self.keys {
            key.frame += offset;
        }
    }

    /// Sample the curve at `count` evenly spaced frames from `start` with
    /// `step`, returning the values. Used when baking a channel into keys.
    pub fn sample_range(&self, start: f32, step: f32, count: usize) -> Vec<f32> {
        (0..count)
            .map(|index| self.value(start + step * index as f32).unwrap_or(0.0))
            .collect()
    }
}

/// Every animated channel on a node.
pub type Anim = HashMap<u32, Channel>;

/// One vector key: a frame and the X, Y and Z value of a vector parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VectorKey {
    pub frame: f32,
    pub value: Vec3,
}

/// A vector parameter animated as one unit: three scalar component channels
/// (X, Y, Z) that carry shared vector keys. Scenes still store the three
/// scalar channels in [`Anim`], so old files load unchanged; this type groups
/// them for vector key editing and CHOP export.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VectorChannel {
    pub components: [Channel; 3],
}

impl VectorChannel {
    /// Collect the X, Y and Z channels of parameter `index` from a node's
    /// animation map. Missing components are empty curves.
    pub fn from_anim(anim: &Anim, index: usize) -> Self {
        let mut components = [Channel::default(), Channel::default(), Channel::default()];
        for (axis, component) in components.iter_mut().enumerate() {
            if let Some(curve) = anim.get(&channel(index, axis)) {
                *component = curve.clone();
            }
        }
        Self { components }
    }

    /// Write the component channels back to a node's animation map. Empty
    /// curves are removed so deleting the last key leaves no dead channels.
    pub fn write_to(&self, anim: &mut Anim, index: usize) {
        for (axis, component) in self.components.iter().enumerate() {
            let id = channel(index, axis);
            if component.is_empty() {
                anim.remove(&id);
            } else {
                anim.insert(id, component.clone());
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.components.iter().all(Channel::is_empty)
    }

    /// Number of scalar keys across the three component curves.
    pub fn scalar_keys(&self) -> usize {
        self.components.iter().map(|curve| curve.keys.len()).sum()
    }

    /// Distinct key frames in time order: every frame where at least one
    /// component has a key.
    pub fn key_frames(&self) -> Vec<f32> {
        let mut frames: Vec<f32> = self
            .components
            .iter()
            .flat_map(|curve| curve.keys.iter().map(|key| key.frame))
            .collect();
        frames.sort_by(|a, b| a.total_cmp(b));
        frames.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        frames
    }

    /// Number of vector keys (distinct key frames).
    pub fn key_count(&self) -> usize {
        self.key_frames().len()
    }

    /// The vector keys in time order, each sampled from the component curves
    /// at its frame.
    pub fn keys(&self) -> Vec<VectorKey> {
        self.key_frames()
            .into_iter()
            .map(|frame| VectorKey {
                frame,
                value: self.value(frame),
            })
            .collect()
    }

    pub fn has_key(&self, frame: f32) -> bool {
        self.components.iter().any(|curve| curve.has_key(frame))
    }

    /// The X, Y and Z value of the parameter at `frame`; a component with no
    /// keys reads as zero.
    pub fn value(&self, frame: f32) -> Vec3 {
        Vec3::new(
            self.components[0].value(frame).unwrap_or(0.0),
            self.components[1].value(frame).unwrap_or(0.0),
            self.components[2].value(frame).unwrap_or(0.0),
        )
    }

    /// Insert or update one vector key: all three components get a key at
    /// `frame` with the matching value and interpolation.
    pub fn set_key(&mut self, frame: f32, value: Vec3, interp: Interpolation) -> bool {
        let parts = [value.x, value.y, value.z];
        let mut changed = false;
        for (axis, component) in self.components.iter_mut().enumerate() {
            changed |= component.set_with(frame, parts[axis], interp);
        }
        changed
    }

    /// Insert or update one component of the vector key at `frame`, keeping
    /// the key's interpolation (Smooth for a new key).
    pub fn set_component(&mut self, frame: f32, axis: usize, value: f32) -> bool {
        let Some(component) = self.components.get_mut(axis) else {
            return false;
        };
        let interp = component
            .keys
            .iter()
            .find(|key| (key.frame - frame).abs() < 0.01)
            .map(|key| key.interp)
            .unwrap_or(Interpolation::Smooth);
        component.set_with(frame, value, interp)
    }

    /// Set the interpolation of every component key at `frame`.
    pub fn set_interp(&mut self, frame: f32, interp: Interpolation) -> bool {
        let mut changed = false;
        for component in &mut self.components {
            changed |= component.set_interp(frame, interp);
        }
        changed
    }

    /// Remove the vector key at `frame` from every component.
    pub fn remove_key(&mut self, frame: f32) -> bool {
        let mut changed = false;
        for component in &mut self.components {
            changed |= component.remove(frame);
        }
        changed
    }

    /// Move the vector key at `from` to `to`, keeping the value, mode and
    /// tangents of every component. Refused when no component has a key at
    /// `from` or any component already has a key at `to`.
    pub fn move_key(&mut self, from: f32, to: f32) -> bool {
        if !self.has_key(from)
            || ((from - to).abs() >= 0.01 && self.components.iter().any(|curve| curve.has_key(to)))
        {
            return false;
        }
        let mut moved = false;
        for component in &mut self.components {
            if let Some(index) = component.key_index(from) {
                let mut key = component.keys[index];
                component.remove(from);
                key.frame = to;
                component.keys.push(key);
                component.keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
                moved = true;
            }
        }
        moved
    }

    /// The next key frame after `frame` across all components.
    pub fn next_key_frame(&self, frame: f32) -> Option<f32> {
        self.key_frames().into_iter().find(|at| *at > frame + 0.01)
    }

    /// The previous key frame before `frame` across all components.
    pub fn previous_key_frame(&self, frame: f32) -> Option<f32> {
        self.key_frames()
            .into_iter()
            .filter(|at| *at < frame - 0.01)
            .next_back()
    }

    /// Shift every component key by `offset` frames.
    pub fn shift(&mut self, offset: f32) {
        for component in &mut self.components {
            component.shift(offset);
        }
    }
}

/// The channel id for a parameter component.
pub fn channel(index: usize, component: usize) -> u32 {
    index as u32 * 4 + component as u32
}

/// The playbar: frame range, frame rate and the current frame.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Playback {
    pub start: f32,
    pub end: f32,
    pub fps: f32,
    pub frame: f32,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            start: 1.0,
            end: 240.0,
            fps: 24.0,
            frame: 1.0,
        }
    }
}

impl Playback {
    /// Clamp the current frame into the range, keeping the range valid.
    pub fn clamp(&mut self) {
        if self.end < self.start {
            std::mem::swap(&mut self.start, &mut self.end);
        }
        self.start = self.start.max(0.0);
        self.end = self.end.max(self.start + 1.0);
        self.fps = self.fps.clamp(1.0, 240.0);
        self.frame = self.frame.clamp(self.start, self.end);
    }

    pub fn step(&mut self, frames: f32) {
        self.frame = (self.frame + frames).clamp(self.start, self.end);
        if self.frame < self.start {
            self.frame = self.start;
        }
    }

    #[allow(dead_code)]
    /// Advance by wall-clock time, using the frame rate.
    pub fn advance(&mut self, seconds: f32) {
        self.frame += seconds * self.fps;
        self.clamp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_linear_smooth_at_midpoint() {
        let mut constant = Channel::default();
        constant.set_with(0.0, 0.0, Interpolation::Constant);
        constant.set_with(2.0, 6.0, Interpolation::Constant);
        let mut linear = Channel::default();
        linear.set_with(0.0, 0.0, Interpolation::Linear);
        linear.set_with(2.0, 6.0, Interpolation::Linear);
        let mut smooth = Channel::default();
        smooth.set_with(0.0, 0.0, Interpolation::Smooth);
        smooth.set_with(2.0, 6.0, Interpolation::Smooth);
        assert_eq!(constant.value(1.0), Some(0.0));
        assert_eq!(linear.value(1.0), Some(3.0));
        assert_eq!(smooth.value(1.0), Some(3.0));
    }

    #[test]
    fn key_added_and_removed() {
        let mut channel = Channel::default();
        assert!(channel.set(1.0, 2.0));
        assert!(channel.has_key(1.0));
        assert!(channel.remove(1.0));
        assert!(!channel.has_key(1.0));
        assert!(channel.is_empty());
    }

    #[test]
    fn value_outside_range_holds_end_value() {
        let mut channel = Channel::default();
        channel.set_with(1.0, 2.0, Interpolation::Linear);
        channel.set_with(3.0, 8.0, Interpolation::Linear);
        assert_eq!(channel.value(10.0), Some(8.0));
        assert_eq!(channel.value(-5.0), Some(2.0));
    }

    #[test]
    fn one_key_holds_everywhere() {
        let mut channel = Channel::default();
        channel.set(5.0, 7.0);
        assert_eq!(channel.value(0.0), Some(7.0));
        assert_eq!(channel.value(5.0), Some(7.0));
        assert_eq!(channel.value(100.0), Some(7.0));
    }

    #[test]
    fn hold_segment_keeps_the_left_value_until_the_next_key() {
        let mut channel = Channel::default();
        channel.set_with(1.0, 0.0, Interpolation::Constant);
        channel.set_with(5.0, 10.0, Interpolation::Constant);
        channel.set_with(9.0, 10.0, Interpolation::Constant);
        for frame in [1.0, 2.0, 3.0, 4.0, 4.99] {
            assert_eq!(channel.value(frame), Some(0.0), "frame {frame}");
        }
        // The next key's step lands exactly on its frame.
        assert_eq!(channel.value(5.0), Some(10.0));
        assert_eq!(channel.value(8.5), Some(10.0));
        // Changing the mode to linear between the same keys removes the step.
        assert!(channel.set_interp(1.0, Interpolation::Linear));
        assert!((channel.value(3.0).unwrap() - 5.0).abs() < 1e-5);
    }

    #[test]
    fn bezier_uses_manual_tangents_and_auto_slopes_by_default() {
        let mut auto = Channel::default();
        auto.set_bezier(0.0, 0.0, None, None);
        auto.set_bezier(2.0, 6.0, None, None);
        // With equal auto slopes (3 per frame at both keys) the midpoint is
        // still the average, but the curve is a cubic Hermite, not smoothstep.
        let mid_auto = auto.value(1.0).unwrap();
        assert!((mid_auto - 3.0).abs() < 1e-5, "midpoint {mid_auto}");
        // Both automatic slopes equal the chord slope (3 per frame), so the
        // Hermite curve is the straight line: 1.5 at the quarter point.
        let quarter = auto.value(0.5).unwrap();
        assert!((quarter - 1.5).abs() < 1e-5, "quarter {quarter}");

        let mut flat = Channel::default();
        flat.set_bezier(0.0, 0.0, None, Some(0.0));
        flat.set_bezier(2.0, 6.0, Some(0.0), None);
        // Flat tangents ease in and out: h01(0.25) * 6 = 0.9375.
        let eased = flat.value(0.5).unwrap();
        assert!((eased - 0.9375).abs() < 1e-5, "flat quarter {eased}");
        assert!((flat.value(1.0).unwrap() - 3.0).abs() < 1e-5);

        // A steep outgoing tangent overshoots the straight line at the start:
        // h10(0.25) * 2 * 8 + 0.9375 = 3.1875.
        let mut steep = Channel::default();
        steep.set_bezier(0.0, 0.0, None, Some(8.0));
        steep.set_bezier(2.0, 6.0, Some(0.0), None);
        let overshoot = steep.value(0.5).unwrap();
        assert!((overshoot - 3.1875).abs() < 1e-5, "overshoot {overshoot}");
    }

    #[test]
    fn tangents_can_be_edited_and_reset_to_auto() {
        let mut channel = Channel::default();
        channel.set_bezier(1.0, 0.0, None, None);
        channel.set_bezier(5.0, 4.0, None, None);
        assert!(channel.set_tangent(1.0, false, Some(2.0)));
        assert_eq!(channel.keys[0].out_tangent, Some(2.0));
        assert_eq!(channel.out_slope(0), 2.0);
        assert!(channel.set_tangents(5.0, Some(-1.0), Some(0.5)));
        assert_eq!(channel.in_slope(1), -1.0);
        assert_eq!(channel.out_slope(1), 0.5);
        // Values move when the tangent changes.
        let before = channel.value(2.0).unwrap();
        channel.set_tangent(1.0, false, Some(6.0));
        let after = channel.value(2.0).unwrap();
        assert!(after > before, "{after} > {before}");
        // Clearing the tangent restores the automatic slope.
        assert!(channel.set_tangents(1.0, None, None));
        assert_eq!(channel.out_slope(0), 1.0);
    }

    #[test]
    fn keys_move_retime_and_find_neighbours() {
        let mut channel = Channel::default();
        channel.set_with(1.0, 0.0, Interpolation::Linear);
        channel.set_with(5.0, 4.0, Interpolation::Bezier);
        channel.set_with(9.0, 8.0, Interpolation::Constant);
        assert_eq!(channel.neighbours(5.0), (Some(1.0), Some(9.0)));
        assert_eq!(channel.next_key_frame(1.0), Some(5.0));
        assert_eq!(channel.previous_key_frame(9.0), Some(5.0));
        // Moving onto another key is refused; moving into free space works.
        assert!(!channel.move_key(1.0, 5.0));
        assert!(channel.move_key(1.0, 0.0));
        assert_eq!(channel.keys[0].frame, 0.0);
        // Retiming about frame 0 doubles the frames and halves the slopes.
        channel.set_tangents(5.0, Some(2.0), Some(2.0));
        channel.retime(0.0, 2.0);
        assert_eq!(channel.keys[1].frame, 10.0);
        assert_eq!(channel.in_slope(1), 1.0);
        channel.shift(1.0);
        assert_eq!(channel.keys[1].frame, 11.0);
    }

    #[test]
    fn vector_channel_sets_moves_and_removes_vector_keys() {
        let mut track = VectorChannel::default();
        assert!(track.is_empty());
        assert!(track.set_key(1.0, Vec3::new(0.0, 0.0, 0.0), Interpolation::Linear));
        assert!(track.set_key(11.0, Vec3::new(1.0, 2.0, -1.0), Interpolation::Linear));
        assert!(!track.is_empty());
        assert_eq!(track.key_count(), 2);
        assert_eq!(track.scalar_keys(), 6);
        assert_eq!(track.key_frames(), vec![1.0, 11.0]);
        assert_eq!(track.keys()[1].value, Vec3::new(1.0, 2.0, -1.0));
        assert_eq!(track.value(6.0), Vec3::new(0.5, 1.0, -0.5));
        assert_eq!(track.next_key_frame(1.0), Some(11.0));
        assert_eq!(track.previous_key_frame(11.0), Some(1.0));
        // Changing one component keeps the key's mode and the other values.
        assert!(track.set_component(11.0, 1, 4.0));
        assert_eq!(track.value(11.0), Vec3::new(1.0, 4.0, -1.0));
        assert!(
            track.components[1]
                .keys
                .iter()
                .all(|key| key.interp == Interpolation::Linear)
        );
        // A vector key moves all three components together and refuses to
        // land on an existing key.
        assert!(!track.move_key(1.0, 11.0));
        assert!(!track.move_key(5.0, 7.0));
        assert!(track.move_key(1.0, 3.0));
        assert_eq!(track.key_frames(), vec![3.0, 11.0]);
        assert_eq!(track.value(3.0), Vec3::new(0.0, 0.0, 0.0));
        // The interpolation mode applies to every component key at the frame.
        assert!(track.set_interp(3.0, Interpolation::Constant));
        for component in &track.components {
            assert_eq!(component.keys[0].interp, Interpolation::Constant);
        }
        // Deleting a vector key removes it from all three curves.
        assert!(track.remove_key(3.0));
        assert_eq!(track.scalar_keys(), 3);
        assert!(!track.has_key(3.0));
        // An isolated component key is still one vector key.
        let mut single = VectorChannel::default();
        assert!(single.set_component(5.0, 1, 3.0));
        assert_eq!(single.key_count(), 1);
        assert_eq!(single.value(5.0), Vec3::new(0.0, 3.0, 0.0));
        // Components with no keys read as zero; a lone key holds its value.
        assert_eq!(single.value(0.0), Vec3::new(0.0, 3.0, 0.0));
        let empty = VectorChannel::default();
        assert_eq!(empty.value(0.0), Vec3::ZERO);
    }

    #[test]
    fn vector_channel_round_trips_through_the_node_animation_map() {
        let mut anim = Anim::new();
        anim.insert(
            channel(2, 1),
            Channel {
                keys: vec![Key::new(4.0, 1.5, Interpolation::Smooth)],
            },
        );
        let mut track = VectorChannel::from_anim(&anim, 2);
        assert_eq!(track.value(4.0), Vec3::new(0.0, 1.5, 0.0));
        assert!(track.set_key(8.0, Vec3::new(-1.0, 2.0, 0.5), Interpolation::Bezier));
        track.write_to(&mut anim, 2);
        assert!(anim.contains_key(&channel(2, 0)));
        assert!(anim.contains_key(&channel(2, 1)));
        assert!(anim.contains_key(&channel(2, 2)));
        assert_eq!(anim[&channel(2, 1)].keys.len(), 2);
        assert_eq!(VectorChannel::from_anim(&anim, 2), track);
        // Another parameter index is untouched.
        assert!(!anim.contains_key(&channel(3, 0)));
        // Removing every key removes all three component channels.
        assert!(track.remove_key(4.0));
        assert!(track.remove_key(8.0));
        assert!(track.is_empty());
        track.write_to(&mut anim, 2);
        assert!(anim.is_empty());
        // An empty track reads as an empty channel.
        assert!(VectorChannel::from_anim(&anim, 0).is_empty());
    }

    #[test]
    fn interpolation_labels_round_trip() {
        for mode in Interpolation::ALL {
            assert_eq!(Interpolation::from_label(mode.label()), Some(mode));
        }
        assert_eq!(
            Interpolation::from_label("sample hold"),
            Some(Interpolation::Constant)
        );
        assert_eq!(
            Interpolation::from_label("hold"),
            Some(Interpolation::Constant)
        );
        assert_eq!(Interpolation::from_label("nope"), None);
    }

    #[test]
    fn playback_600_frames() {
        let mut playback = Playback {
            start: 0.0,
            end: 1000.0,
            fps: 24.0,
            frame: 0.0,
        };
        for _ in 0..600 {
            playback.step(1.0);
        }
        assert_eq!(playback.frame, 600.0);
        let mut playback = Playback {
            start: 0.0,
            end: 1000.0,
            fps: 24.0,
            frame: 0.0,
        };
        playback.advance(25.0);
        assert_eq!(playback.frame, 600.0);
    }
}
