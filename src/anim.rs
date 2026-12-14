//! Frame animation: keyframe curves, named channels and the playbar state.
//!
//! Channels are keyed by a numeric id so that they can animate any scalar
//! parameter *and* the components of a vector parameter: the id is
//! `parameter_index * 4 + component`. The graph resolves the animated value
//! at the current frame before evaluating a node.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Interpolation between two neighbouring keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Interpolation {
    #[default]
    Smooth,
    Constant,
    Linear,
}

/// A single keyframe on a channel.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub frame: f32,
    pub value: f32,
    #[serde(default)]
    pub interp: Interpolation,
}

impl Default for Key {
    fn default() -> Self {
        Self {
            frame: 0.0,
            value: 0.0,
            interp: Interpolation::Smooth,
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
        })
    }

    pub fn has_key(&self, frame: f32) -> bool {
        self.keys.iter().any(|key| (key.frame - frame).abs() < 0.01)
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
        self.keys.push(Key {
            frame,
            value,
            interp,
        });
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
}

/// Every animated channel on a node.
pub type Anim = HashMap<u32, Channel>;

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
