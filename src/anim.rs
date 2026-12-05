//! Frame animation: keyframe curves, named channels and the playbar state.
//!
//! Channels are keyed by a numeric id so that they can animate any scalar
//! parameter *and* the components of a vector parameter: the id is
//! `parameter_index * 4 + component`. The graph resolves the animated value
//! at the current frame before evaluating a node.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// A single keyframe on a channel.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Key {
    pub frame: f32,
    pub value: f32,
}

/// A scalar animation curve. Values ease between neighbouring keys, so a
/// two key animation has the familiar "hold, ease, hold" shape.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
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
        // Smoothstep ease, the visual equivalent of Houdini's default
        // bezier handles between neighbouring keys.
        let eased = t * t * (3.0 - 2.0 * t);
        Some(a.value + (b.value - a.value) * eased)
    }

    pub fn has_key(&self, frame: f32) -> bool {
        self.keys.iter().any(|key| (key.frame - frame).abs() < 0.01)
    }

    /// Insert or update the key at `frame`. Returns `true` when the channel
    /// changed.
    pub fn set(&mut self, frame: f32, value: f32) -> bool {
        if let Some(key) = self
            .keys
            .iter_mut()
            .find(|key| (key.frame - frame).abs() < 0.01)
        {
            let changed = (key.value - value).abs() > f32::EPSILON;
            key.value = value;
            return changed;
        }
        self.keys.push(Key { frame, value });
        self.keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
        true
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
}
