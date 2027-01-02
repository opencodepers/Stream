//! Named attributes and groups for every geometry class, the data layer behind
//! the attribute and group operators.
//!
//! `Geometry` keeps `colors` and `pscale` in their own columns because the
//! renderer and Copy to Points read them directly. Everything else — `height`,
//! `rest`, `mask`, and every name a user invents — lives in `Attributes`.
//! Point, vertex, primitive and detail attributes use the same column type;
//! only the row count differs. Groups are index lists per name, so a member
//! test is a sorted lookup and a group travels with the geometry through `Arc`
//! sharing.

use std::collections::BTreeMap;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Named point attributes: `floats` holds one `f32` per point, `vectors` one
/// `Vec3` per point. A column is always `point_count` long.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Attributes {
    pub floats: BTreeMap<String, Vec<f32>>,
    /// Integer attributes: one `i32` per column row (`.bgeo` integer attributes).
    #[serde(default)]
    pub ints: BTreeMap<String, Vec<i32>>,
    pub vectors: BTreeMap<String, Vec<Vec3>>,
    /// Array attributes: one `Vec<f32>` per point or primitive. VEX can read
    /// and write these; the rest of the SOP library treats them as opaque.
    #[serde(default)]
    pub arrays: BTreeMap<String, Vec<Vec<f32>>>,
    /// Vector array attributes.
    #[serde(default)]
    pub vector_arrays: BTreeMap<String, Vec<Vec<Vec3>>>,
    /// String attributes: one `String` per point, primitive, vertex or detail.
    #[serde(default)]
    pub strings: BTreeMap<String, Vec<String>>,
    /// Dictionary attributes stored as JSON-like key/value maps.
    #[serde(default)]
    pub dicts: BTreeMap<String, Vec<BTreeMap<String, serde_json::Value>>>,
    /// String array attributes: one `Vec<String>` per row.
    #[serde(default)]
    pub string_arrays: BTreeMap<String, Vec<Vec<String>>>,
    /// Attribute metadata: a description for any named column. The type is
    /// always read from the column itself, so metadata can never disagree with
    /// the stored data.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub meta: BTreeMap<String, AttrMeta>,
}

/// Documentation metadata stored beside an attribute column.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AttrMeta {
    /// Free-form note set by Attribute Create or edited in the spreadsheet.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Custom default stored with the column by the geometry data model, so a
    /// scene save keeps typed defaults. `None` means the natural zero value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<crate::geodata::AttrValue>,
}

impl Attributes {
    /// Read one float attribute on one point.
    pub fn float(&self, name: &str, point: usize) -> Option<f32> {
        self.floats.get(name)?.get(point).copied()
    }

    /// Read one integer attribute on one point.
    pub fn int(&self, name: &str, point: usize) -> Option<i32> {
        self.ints.get(name)?.get(point).copied()
    }

    /// Write `value` on `indices`, creating the integer column when it is new
    /// and resizing it when the row count changed.
    pub fn set_int(&mut self, name: &str, points: usize, indices: &[u32], value: i32) {
        let name = name.trim();
        if name.is_empty() || points == 0 {
            return;
        }
        let column = self.ints.entry(name.to_string()).or_default();
        column.resize(points, 0);
        for &index in indices {
            if let Some(slot) = column.get_mut(index as usize) {
                *slot = value;
            }
        }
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

    /// Drop a named float, vector or array attribute.
    pub fn remove(&mut self, name: &str) {
        self.floats.remove(name);
        self.ints.remove(name);
        self.vectors.remove(name);
        self.arrays.remove(name);
        self.vector_arrays.remove(name);
        self.strings.remove(name);
        self.dicts.remove(name);
        self.string_arrays.remove(name);
        self.meta.remove(name);
    }

    /// The stored type of `name`, read from whichever column holds it.
    pub fn kind_of(&self, name: &str) -> Option<&'static str> {
        let name = name.trim();
        if self.floats.contains_key(name) {
            Some("float")
        } else if self.ints.contains_key(name) {
            Some("int")
        } else if self.vectors.contains_key(name) {
            Some("vector")
        } else if self.arrays.contains_key(name) {
            Some("array")
        } else if self.vector_arrays.contains_key(name) {
            Some("vector array")
        } else if self.strings.contains_key(name) {
            Some("string")
        } else if self.dicts.contains_key(name) {
            Some("dictionary")
        } else if self.string_arrays.contains_key(name) {
            Some("string array")
        } else {
            None
        }
    }

    /// Metadata for `name`; empty when none was ever set.
    pub fn meta_of(&self, name: &str) -> AttrMeta {
        self.meta.get(name.trim()).cloned().unwrap_or_default()
    }

    /// Set the documentation note for an existing attribute column.
    pub fn set_description(&mut self, name: &str, description: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let description = description.trim();
        if description.is_empty() {
            self.meta.remove(name);
        } else {
            self.meta.entry(name.to_string()).or_default().description = description.to_string();
        }
    }

    /// Read one string attribute row.
    pub fn string(&self, name: &str, index: usize) -> Option<&str> {
        self.strings.get(name)?.get(index).map(String::as_str)
    }

    /// Read one dictionary attribute row.
    pub fn dict(&self, name: &str, index: usize) -> Option<&BTreeMap<String, serde_json::Value>> {
        self.dicts.get(name)?.get(index)
    }

    /// Read one string array attribute row.
    pub fn string_array(&self, name: &str, index: usize) -> Option<&[String]> {
        self.string_arrays.get(name)?.get(index).map(Vec::as_slice)
    }

    /// Write one string attribute row, growing the column to `count` rows.
    pub fn set_string(&mut self, name: &str, count: usize, index: usize, value: String) {
        if name.trim().is_empty() || index >= count {
            return;
        }
        let column = self.strings.entry(name.to_string()).or_default();
        column.resize_with(count, String::new);
        column[index] = value;
    }

    /// Write one dictionary attribute row.
    pub fn set_dict(
        &mut self,
        name: &str,
        count: usize,
        index: usize,
        value: BTreeMap<String, serde_json::Value>,
    ) {
        if name.trim().is_empty() || index >= count {
            return;
        }
        let column = self.dicts.entry(name.to_string()).or_default();
        column.resize_with(count, BTreeMap::new);
        column[index] = value;
    }

    /// Write one string array attribute row.
    pub fn set_string_array(&mut self, name: &str, count: usize, index: usize, value: Vec<String>) {
        if name.trim().is_empty() || index >= count {
            return;
        }
        let column = self.string_arrays.entry(name.to_string()).or_default();
        column.resize_with(count, Vec::new);
        column[index] = value;
    }

    /// Read one array attribute row.
    pub fn array(&self, name: &str, index: usize) -> Option<&[f32]> {
        self.arrays.get(name)?.get(index).map(Vec::as_slice)
    }

    /// Read one vector array attribute row.
    pub fn vector_array(&self, name: &str, index: usize) -> Option<&[Vec3]> {
        self.vector_arrays.get(name)?.get(index).map(Vec::as_slice)
    }

    /// Write one array attribute row, growing the column to `count` rows.
    pub fn set_array(&mut self, name: &str, count: usize, index: usize, value: Vec<f32>) {
        if name.trim().is_empty() || index >= count {
            return;
        }
        let column = self.arrays.entry(name.to_string()).or_default();
        column.resize_with(count, Vec::new);
        column[index] = value;
    }

    /// Write one vector array attribute row.
    pub fn set_vector_array(&mut self, name: &str, count: usize, index: usize, value: Vec<Vec3>) {
        if name.trim().is_empty() || index >= count {
            return;
        }
        let column = self.vector_arrays.entry(name.to_string()).or_default();
        column.resize_with(count, Vec::new);
        column[index] = value;
    }

    /// Copy one attribute column to another name, the Attribute Copy SOP.
    pub fn copy(&mut self, from: &str, to: &str) {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        if let Some(column) = self.floats.get(from) {
            self.floats.insert(to.to_string(), column.clone());
        } else if let Some(column) = self.ints.get(from) {
            self.ints.insert(to.to_string(), column.clone());
        } else if let Some(column) = self.vectors.get(from) {
            self.vectors.insert(to.to_string(), column.clone());
        } else if let Some(column) = self.arrays.get(from) {
            self.arrays.insert(to.to_string(), column.clone());
        } else if let Some(column) = self.vector_arrays.get(from) {
            self.vector_arrays.insert(to.to_string(), column.clone());
        } else if let Some(column) = self.strings.get(from) {
            self.strings.insert(to.to_string(), column.clone());
        } else if let Some(column) = self.dicts.get(from) {
            self.dicts.insert(to.to_string(), column.clone());
        } else if let Some(column) = self.string_arrays.get(from) {
            self.string_arrays.insert(to.to_string(), column.clone());
        }
    }

    /// Move a named attribute to `to`, dropping any attribute already there,
    /// the Attribute Rename SOP. A name is enough to find the column, so a
    /// float and a vector cannot share one.
    pub fn rename(&mut self, from: &str, to: &str) {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        if let Some(column) = self.floats.remove(from) {
            self.floats.insert(to.to_string(), column);
        }
        if let Some(column) = self.ints.remove(from) {
            self.ints.insert(to.to_string(), column);
        }
        if let Some(column) = self.vectors.remove(from) {
            self.vectors.insert(to.to_string(), column);
        }
        if let Some(column) = self.arrays.remove(from) {
            self.arrays.insert(to.to_string(), column);
        }
        if let Some(column) = self.vector_arrays.remove(from) {
            self.vector_arrays.insert(to.to_string(), column);
        }
        if let Some(column) = self.strings.remove(from) {
            self.strings.insert(to.to_string(), column);
        }
        if let Some(column) = self.dicts.remove(from) {
            self.dicts.insert(to.to_string(), column);
        }
        if let Some(column) = self.string_arrays.remove(from) {
            self.string_arrays.insert(to.to_string(), column);
        }
    }

    /// Every attribute name, floats first and then integers and vectors, for
    /// the spreadsheet's attribute list.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.floats.keys().cloned().collect();
        names.extend(self.ints.keys().cloned());
        names.extend(self.vectors.keys().cloned());
        names.extend(self.arrays.keys().cloned());
        names.extend(self.vector_arrays.keys().cloned());
        names.extend(self.strings.keys().cloned());
        names.extend(self.dicts.keys().cloned());
        names.extend(self.string_arrays.keys().cloned());
        names
    }
}

/// Named point groups, each a sorted, duplicate free list of point indices.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Groups {
    pub points: BTreeMap<String, Vec<u32>>,
}

impl Groups {
    /// Duplicate a group under another name, the Group Copy SOP.
    pub fn copy_group(&mut self, from: &str, to: &str) {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        if let Some(members) = self.points.get(from) {
            self.points.insert(to.to_string(), members.clone());
        }
    }

    /// Move a group to another name, the Group Rename SOP.
    pub fn rename_group(&mut self, from: &str, to: &str) {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        if let Some(members) = self.points.remove(from) {
            self.points.insert(to.to_string(), members);
        }
    }

    /// Remove a group, the Group Delete SOP.
    pub fn delete_group(&mut self, name: &str) {
        self.points.remove(name.trim());
    }

    /// Combine two groups into `target`, the Group Combine SOP: `0` is a
    /// union, `1` an intersection and `2` a difference of the first minus the
    /// second. A missing source reads as an empty group.
    pub fn combine(&mut self, first: &str, second: &str, target: &str, mode: usize) {
        let target = target.trim();
        if target.is_empty() {
            return;
        }
        let left = self.points.get(first).cloned().unwrap_or_default();
        let right = self.points.get(second).cloned().unwrap_or_default();
        let members = match mode {
            1 => left
                .iter()
                .copied()
                .filter(|index| right.binary_search(index).is_ok())
                .collect(),
            2 => left
                .iter()
                .copied()
                .filter(|index| right.binary_search(index).is_err())
                .collect(),
            _ => {
                let mut members = left.clone();
                members.extend(right);
                members.sort_unstable();
                members.dedup();
                members
            }
        };
        self.points.insert(target.to_string(), members);
    }

    pub fn is_member(&self, name: &str, point: usize) -> bool {
        self.points
            .get(name)
            .is_some_and(|members| members.binary_search(&(point as u32)).is_ok())
    }
}

/// Named vertex groups, each a sorted list of triangle-corner indices. A
/// vertex is one corner of one primitive, so its index is the position in
/// `Geometry::indices` (`primitive * 3 + corner`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VertexGroups {
    pub corners: BTreeMap<String, Vec<u32>>,
}

impl VertexGroups {
    pub fn is_member(&self, name: &str, corner: usize) -> bool {
        self.corners
            .get(name)
            .is_some_and(|members| members.binary_search(&(corner as u32)).is_ok())
    }

    pub fn rename_group(&mut self, from: &str, to: &str) {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        if let Some(members) = self.corners.remove(from) {
            self.corners.insert(to.to_string(), members);
        }
    }

    pub fn delete_group(&mut self, name: &str) {
        self.corners.remove(name.trim());
    }

    pub fn copy_group(&mut self, from: &str, to: &str) {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        if let Some(members) = self.corners.get(from) {
            self.corners.insert(to.to_string(), members.clone());
        }
    }

    /// Union, intersection or difference of two vertex groups.
    pub fn combine(&mut self, first: &str, second: &str, target: &str, mode: usize) {
        let target = target.trim();
        if target.is_empty() {
            return;
        }
        let left = self.corners.get(first).cloned().unwrap_or_default();
        let right = self.corners.get(second).cloned().unwrap_or_default();
        let members = match mode {
            1 => left
                .iter()
                .copied()
                .filter(|index| right.binary_search(index).is_ok())
                .collect(),
            2 => left
                .iter()
                .copied()
                .filter(|index| right.binary_search(index).is_err())
                .collect(),
            _ => {
                let mut members = left.clone();
                members.extend(right);
                members.sort_unstable();
                members.dedup();
                members
            }
        };
        self.corners.insert(target.to_string(), members);
    }
}

/// Named edge groups, each a sorted list of point-index pairs. A pair is
/// stored small index first, so two edges test equal regardless of winding.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EdgeGroups {
    pub edges: BTreeMap<String, Vec<[u32; 2]>>,
}

impl EdgeGroups {
    pub fn is_member(&self, name: &str, edge: [u32; 2]) -> bool {
        let edge = if edge[0] <= edge[1] {
            edge
        } else {
            [edge[1], edge[0]]
        };
        self.edges
            .get(name)
            .is_some_and(|members| members.binary_search(&edge).is_ok())
    }

    pub fn rename_group(&mut self, from: &str, to: &str) {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        if let Some(members) = self.edges.remove(from) {
            self.edges.insert(to.to_string(), members);
        }
    }

    pub fn delete_group(&mut self, name: &str) {
        self.edges.remove(name.trim());
    }

    pub fn copy_group(&mut self, from: &str, to: &str) {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() || from == to {
            return;
        }
        if let Some(members) = self.edges.get(from) {
            self.edges.insert(to.to_string(), members.clone());
        }
    }

    /// Union, intersection or difference of two edge groups.
    pub fn combine(&mut self, first: &str, second: &str, target: &str, mode: usize) {
        let target = target.trim();
        if target.is_empty() {
            return;
        }
        let left = self.edges.get(first).cloned().unwrap_or_default();
        let right = self.edges.get(second).cloned().unwrap_or_default();
        let members = match mode {
            1 => left
                .iter()
                .copied()
                .filter(|edge| right.binary_search(edge).is_ok())
                .collect(),
            2 => left
                .iter()
                .copied()
                .filter(|edge| right.binary_search(edge).is_err())
                .collect(),
            _ => {
                let mut members = left.clone();
                members.extend(right);
                members.sort_unstable();
                members.dedup();
                members
            }
        };
        self.edges.insert(target.to_string(), members);
    }
}

/// Parse a Houdini edge group: `""` and `"*"` mean every edge, and each
/// token is a point pair such as `0-1` or `5-12`. A range of edge numbers is
/// not an edge group; Houdini selects the edge between two points. Pairs that
/// are not in `edges` are ignored, so a pasted group stays valid.
pub fn parse_edge_group(spec: &str, edges: &[[u32; 2]], point_count: usize) -> Vec<[u32; 2]> {
    if point_count == 0 || edges.is_empty() {
        return Vec::new();
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed == "*" {
        return edges.to_vec();
    }
    let mut selected = Vec::new();
    for token in trimmed.split([' ', ',', '\t', '\n']) {
        let token = token.trim();
        let Some((first, second)) = token.split_once('-') else {
            continue;
        };
        let (Ok(first), Ok(second)) = (first.trim().parse::<i64>(), second.trim().parse::<i64>())
        else {
            continue;
        };
        if first < 0 || second < 0 || first >= point_count as i64 || second >= point_count as i64 {
            continue;
        }
        let a = first as u32;
        let b = second as u32;
        if a == b {
            continue;
        }
        let pair = if a < b { [a, b] } else { [b, a] };
        if edges.binary_search(&pair).is_ok() {
            selected.push(pair);
        }
    }
    selected.sort_unstable();
    selected.dedup();
    selected
}

/// Parse a Houdini-style group specification against `count` points: `""` and
/// `"*"` mean every point, `"1 3"` names two points, `"0-10"` and `"4-2"` are
/// ranges in either direction, and tokens mix with commas or spaces. Values are
/// clamped to the geometry and duplicates collapse, so a spec pasted from a
/// larger mesh still names the points that exist instead of failing.
/// Resolve a named group before falling back to numeric range syntax. A name
/// wins over parsing so a group called `top` or `left` works in every SOP
/// group field, the way Houdini resolves group names.
/// Group specifications combine names, wildcard name patterns, index ranges
/// and exclusions, applied left to right: `top* ^top_corners 4-8` adds every
/// group whose name matches `top*`, removes the members of `top_corners`, then
/// adds points 4 to 8. A leading `^` or `!` removes from the selection, `@name`
/// names a group explicitly, and an empty spec or `*` selects everything.
pub fn resolve_group(
    spec: &str,
    count: usize,
    groups: &std::collections::BTreeMap<String, Vec<u32>>,
) -> Vec<u32> {
    if count == 0 {
        return Vec::new();
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "@*" {
        return (0..count as u32).collect();
    }
    let tokens: Vec<&str> = trimmed
        .split([' ', ',', '\t', '\n'])
        .filter(|token| !token.is_empty())
        .collect();
    // A single plain token keeps the old exact-name behaviour, including
    // group names that contain characters numeric parsing would otherwise
    // split such as `left-top`.
    if tokens.len() == 1 && !tokens[0].starts_with(['^', '!']) {
        let name = tokens[0].strip_prefix('@').unwrap_or(tokens[0]);
        if let Some(members) = groups.get(name) {
            let mut indices: Vec<u32> = members
                .iter()
                .copied()
                .filter(|index| (*index as usize) < count)
                .collect();
            indices.sort_unstable();
            indices.dedup();
            return indices;
        }
    }
    let mut selected: Vec<u32> = Vec::new();
    let mut touched = false;
    for raw in tokens {
        let (negated, token) = match raw.strip_prefix(['^', '!']) {
            Some(rest) => (true, rest),
            None => (false, raw),
        };
        let named = token.strip_prefix('@');
        let mut added: Vec<u32> = Vec::new();
        let mut matched = false;
        if let Some(name) = named {
            if name.contains(['*', '?']) {
                for (group, members) in groups {
                    if wildcard_name(name, group) {
                        matched = true;
                        added.extend(members.iter().copied());
                    }
                }
            } else if let Some(members) = groups.get(name) {
                matched = true;
                added.extend(members.iter().copied());
            }
        } else if let Some(members) = groups.get(token) {
            matched = true;
            added.extend(members.iter().copied());
        } else if token.contains(['*', '?']) && token.parse::<i64>().is_err() {
            for (group, members) in groups {
                if wildcard_name(token, group) {
                    matched = true;
                    added.extend(members.iter().copied());
                }
            }
        }
        if matched {
            touched = true;
            added.retain(|index| (*index as usize) < count);
        } else if named.is_some() {
            // `@name` only ever names a group; an unknown one matches nothing.
            touched = true;
        } else {
            // Numeric points and ranges, including named groups whose names look
            // like ranges (already checked above).
            let numeric = parse_group(token, count);
            if !numeric.is_empty() {
                touched = true;
                added = numeric;
            }
        }
        if negated {
            selected.retain(|index| !added.contains(index));
        } else {
            selected.extend(added);
        }
    }
    if !touched {
        // Nothing named a group: fall back to the numeric range syntax so a
        // spec pasted from a larger mesh behaves as before.
        return parse_group(spec, count);
    }
    selected.sort_unstable();
    selected.dedup();
    selected
}

/// Resolve an edge group specification: named edge groups, wildcard group
/// name patterns, `^`/`!` exclusions and `a-b` point pairs applied left to
/// right, in the same way as [`resolve_group`].
pub fn resolve_edge_group(
    spec: &str,
    edges: &[[u32; 2]],
    point_count: usize,
    groups: &std::collections::BTreeMap<String, Vec<[u32; 2]>>,
) -> Vec<[u32; 2]> {
    if point_count == 0 || edges.is_empty() {
        return Vec::new();
    }
    let trimmed = spec.trim();
    if trimmed.is_empty() || trimmed == "*" || trimmed == "@*" {
        return edges.to_vec();
    }
    let tokens: Vec<&str> = trimmed
        .split([' ', ',', '\t', '\n'])
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.len() == 1 && !tokens[0].starts_with(['^', '!']) {
        let name = tokens[0].strip_prefix('@').unwrap_or(tokens[0]);
        if let Some(members) = groups.get(name) {
            let mut out: Vec<[u32; 2]> = members
                .iter()
                .copied()
                .filter(|pair| edges.binary_search(pair).is_ok())
                .collect();
            out.sort_unstable();
            out.dedup();
            return out;
        }
    }
    let mut selected: Vec<[u32; 2]> = Vec::new();
    let mut touched = false;
    for raw in tokens {
        let (negated, token) = match raw.strip_prefix(['^', '!']) {
            Some(rest) => (true, rest),
            None => (false, raw),
        };
        let named = token.strip_prefix('@');
        let mut added: Vec<[u32; 2]> = Vec::new();
        let mut matched = false;
        let mut collect = |pattern: &str, wildcard: bool| {
            for (group, members) in groups {
                if (wildcard && wildcard_name(pattern, group)) || (!wildcard && group == pattern) {
                    matched = true;
                    added.extend(members.iter().copied());
                }
            }
        };
        if let Some(name) = named {
            collect(name, name.contains(['*', '?']));
        } else if groups.contains_key(token) {
            added.extend(groups.get(token).into_iter().flatten().copied());
            matched = true;
        } else if token.contains(['*', '?']) && token.parse::<i64>().is_err() {
            collect(token, true);
        }
        if matched || named.is_some() {
            touched = true;
            added.retain(|pair| edges.binary_search(pair).is_ok());
        } else {
            let pairs = parse_edge_group(token, edges, point_count);
            if !pairs.is_empty() {
                touched = true;
                added = pairs;
            }
        }
        if negated {
            selected.retain(|pair| !added.contains(pair));
        } else {
            selected.extend(added);
        }
    }
    if !touched {
        return parse_edge_group(spec, edges, point_count);
    }
    selected.sort_unstable();
    selected.dedup();
    selected
}

/// Case-insensitive glob where `*` matches any run of characters and `?` one
/// character.
pub(crate) fn wildcard_name(pattern: &str, name: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let name = name.to_lowercase();
    let p: Vec<char> = pattern.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let (mut pi, mut ni) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            pi += 1;
            mark = ni;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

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
    fn vector_attributes_read_by_point() {
        let mut attributes = Attributes::default();
        attributes
            .vectors
            .insert("rest".to_string(), vec![Vec3::X, Vec3::ZERO]);
        assert_eq!(attributes.vector("rest", 0), Some(Vec3::X));
        assert_eq!(attributes.vector("rest", 1), Some(Vec3::ZERO));
        assert_eq!(attributes.vector("rest", 2), None);
        assert_eq!(attributes.names(), vec!["rest".to_string()]);
    }

    #[test]
    fn edge_groups_select_point_pairs_not_edge_numbers() {
        let edges = vec![[0, 1], [1, 2], [2, 3]];
        assert_eq!(parse_edge_group("0-1", &edges, 4), vec![[0, 1]]);
        assert_eq!(parse_edge_group("1-0 2-3", &edges, 4), vec![[0, 1], [2, 3]]);
        assert_eq!(parse_edge_group("*", &edges, 4), edges);
        assert_eq!(parse_edge_group("0-9", &edges, 4), Vec::<[u32; 2]>::new());
        assert!(parse_edge_group("0-1", &edges, 0).is_empty());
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
        assert_eq!(groups.points["group1"].len(), 3);
    }
}
