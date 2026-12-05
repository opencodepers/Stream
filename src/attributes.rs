//! Named point attributes and point groups, the data layer behind the
//! attribute and group operators.
//!
//! `Geometry` keeps `colors` and `pscale` in their own columns because the
//! renderer and Copy to Points read them directly. Everything else — `height`,
//! `rest`, `mask`, and every name a user invents — lives in `Attributes`.
//! Groups are index lists per name, so a member test is a sorted lookup and a
//! group travels with the geometry through `Arc` sharing.

use std::collections::BTreeMap;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Named point attributes: `floats` holds one `f32` per point, `vectors` one
/// `Vec3` per point. A column is always `point_count` long.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Attributes {
    pub floats: BTreeMap<String, Vec<f32>>,
    pub vectors: BTreeMap<String, Vec<Vec3>>,
}

impl Attributes {
    /// Read one float attribute on one point.
    pub fn float(&self, name: &str, point: usize) -> Option<f32> {
        self.floats.get(name)?.get(point).copied()
    }

    /// Read one vector attribute on one point.
    pub fn vector(&self, name: &str, point: usize) -> Option<Vec3> {
        self.vectors.get(name)?.get(point).copied()
    }

    /// Write `value` on `indices`, creating the column when it is new and
    /// resizing it when the point count changed. Points outside `indices`
    /// keep their previous value, which is what an attribute operator with a
    /// group does in Houdini.
    pub fn set_float(&mut self, name: &str, points: usize, indices: &[u32], value: f32) {
        let name = name.trim();
        if name.is_empty() || points == 0 {
            return;
        }
        let column = self.floats.entry(name.to_string()).or_default();
        column.resize(points, 0.0);
        for &index in indices {
            if let Some(slot) = column.get_mut(index as usize) {
                *slot = value;
            }
        }
    }

    /// Write `value` on `indices`, the vector counterpart of `set_float`.
    pub fn set_vector(&mut self, name: &str, points: usize, indices: &[u32], value: Vec3) {
        let name = name.trim();
        if name.is_empty() || points == 0 {
            return;
        }
        let column = self.vectors.entry(name.to_string()).or_default();
        column.resize(points, Vec3::ZERO);
        for &index in indices {
            if let Some(slot) = column.get_mut(index as usize) {
                *slot = value;
            }
        }
    }

    /// Drop every column, used when an operator replaces the geometry.
    pub fn clear(&mut self) {
        self.floats.clear();
        self.vectors.clear();
    }

    /// Every attribute name, floats first and then vectors, for the
    /// spreadsheet's attribute list.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.floats.keys().cloned().collect();
        names.extend(self.vectors.keys().cloned());
        names
    }
}

/// Named point groups, each a sorted, duplicate free list of point indices.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Groups {
    pub points: BTreeMap<String, Vec<u32>>,
}

impl Groups {
    pub fn is_member(&self, name: &str, point: usize) -> bool {
        self.points
            .get(name)
            .is_some_and(|members| members.binary_search(&(point as u32)).is_ok())
    }

    /// Read a group as a member list, `None` when it does not exist.
    pub fn members(&self, name: &str) -> Option<&[u32]> {
        self.points.get(name).map(Vec::as_slice)
    }
}

/// Parse a Houdini-style group specification against `count` points: `""` and
/// `"*"` mean every point, `"1 3"` names two points, `"0-10"` and `"4-2"` are
/// ranges in either direction, and tokens mix with commas or spaces. Values are
/// clamped to the geometry and duplicates collapse, so a spec pasted from a
/// larger mesh still names the points that exist instead of failing.
pub fn parse_group(spec: &str, count: usize) -> Vec<u32> {
    if count == 0 {
        return Vec::new();
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed == "*" {
        return (0..count as u32).collect();
    }
    let mut indices: Vec<u32> = Vec::new();
    for token in trimmed.split([' ', ',', '\t', '\n']) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let (start, end) = match token.split_once('-') {
            Some((start, end)) => (
                start.trim().parse::<i64>().ok(),
                end.trim().parse::<i64>().ok(),
            ),
            None => {
                let value = token.parse::<i64>().ok();
                (value, value)
            }
        };
        let (Some(start), Some(end)) = (start, end) else {
            continue;
        };
        let low = start.min(end).max(0) as usize;
        let high = start.max(end).max(0) as usize;
        for index in low..=high.min(count - 1) {
            indices.push(index as u32);
        }
    }
    indices.sort_unstable();
    indices.dedup();
    indices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_spec_lists_ranges_and_single_points() {
        assert_eq!(parse_group("", 4), vec![0, 1, 2, 3]);
        assert_eq!(parse_group("*", 3), vec![0, 1, 2]);
        assert_eq!(parse_group("1 3", 5), vec![1, 3]);
        assert_eq!(parse_group("0-2, 4", 5), vec![0, 1, 2, 4]);
        // A reversed range reads the same as a forward one.
        assert_eq!(parse_group("2-0", 5), vec![0, 1, 2]);
        // Out-of-range points clamp and duplicates collapse.
        assert_eq!(parse_group("3-99", 5), vec![3, 4]);
        assert_eq!(parse_group("1 1 1", 3), vec![1]);
        assert!(parse_group("nope", 3).is_empty());
        assert!(parse_group("0-5", 0).is_empty());
    }

    #[test]
    fn float_attributes_follow_the_point_count() {
        let mut attributes = Attributes::default();
        attributes.set_float("height", 4, &[1, 3], 2.5);
        assert_eq!(attributes.floats["height"], vec![0.0, 2.5, 0.0, 2.5]);
        // A shorter geometry truncates the column.
        attributes.set_float("height", 3, &[0], 1.0);
        assert_eq!(attributes.floats["height"], vec![1.0, 2.5, 0.0]);
        assert_eq!(attributes.float("height", 1), Some(2.5));
        assert_eq!(attributes.float("missing", 0), None);
        // An empty name and a geometry without points are ignored.
        attributes.set_float("  ", 3, &[0], 9.0);
        assert!(!attributes.floats.contains_key(""));
        assert_eq!(attributes.names(), vec!["height".to_string()]);
    }

    #[test]
    fn vector_attributes_follow_the_point_count() {
        let mut attributes = Attributes::default();
        attributes.set_vector("rest", 2, &[0], Vec3::X);
        assert_eq!(attributes.vectors["rest"], vec![Vec3::X, Vec3::ZERO]);
        assert_eq!(attributes.vector("rest", 0), Some(Vec3::X));
        assert_eq!(attributes.vector("rest", 1), Some(Vec3::ZERO));
        attributes.clear();
        assert!(attributes.vectors.is_empty());
    }

    #[test]
    fn a_group_reports_its_members() {
        let mut groups = Groups::default();
        groups
            .points
            .insert("group1".to_string(), parse_group("0-2", 8));
        assert!(groups.is_member("group1", 1));
        assert!(!groups.is_member("group1", 3));
        assert!(!groups.is_member("missing", 1));
        assert_eq!(groups.members("group1").map(|m| m.len()), Some(3));
        assert_eq!(groups.members("missing"), None);
    }
}
