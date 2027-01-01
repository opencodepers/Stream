//! First-class point clouds, `.ply` / `.pcf` files, spatial queries and the
//! point-cloud SOP operators.
//!
//! A [`PointCloud`] is points with a position, an optional colour (`Cd`), an
//! optional normal (`N`), an optional point size (`pscale` or a `psize` float
//! column) and any number of named attribute columns. It has no polygon
//! topology. Every point-cloud node stores the cloud as the `pointcloud`
//! payload of the cooked [`Geometry`], next to the same points in the ordinary
//! geometry streams, so the nodes compose with the rest of the SOP library, the
//! viewport and both renderers.
//!
//! The `.ply` and `.pcf` codecs and the spatial index are pure functions: they
//! compile and run in the desktop app and in the wasm browser build alike.
//! Only the `std::fs` wrappers are desktop-only.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::attributes::Attributes;
use crate::geometry::{Bounds, Geometry};
use crate::nodes::{NodeKind, Values};

/// Largest point count a point-cloud node will cook in one go.
pub const MAX_CLOUD_POINTS: usize = 1_000_000;

// Parameter indices, shared by the nodes, the docs scene and the tests.
pub const PC_COUNT: usize = 0;
pub const PC_SHAPE: usize = 1;
pub const PC_RADIUS: usize = 2;
pub const PC_SEED: usize = 3;
pub const PC_SIZE: usize = 4;
pub const PC_COLOUR: usize = 5;

pub const PCS_COUNT: usize = 0;
pub const PCS_SEED: usize = 1;
pub const PCS_SIZE: usize = 2;
pub const PCS_COLOUR: usize = 3;

pub const PCF_DENSITY: usize = 0;
pub const PCF_RADIUS: usize = 1;
pub const PCF_MIN_NEIGHBOURS: usize = 2;
pub const PCF_MAX_NEIGHBOURS: usize = 3;
pub const PCF_SEED: usize = 4;

pub const PCM_INPUTS: usize = 0;

pub const PCP_ADD_ID: usize = 0;

pub const AFPC_ATTRIBUTES: usize = 0;
pub const AFPC_TRANSFER: usize = 1;
pub const AFPC_RADIUS: usize = 2;
pub const AFPC_FALLOFF: usize = 3;
pub const AFPC_MAX_POINTS: usize = 4;

pub const SHAPES: &[&str] = &["Sphere", "Box", "Grid"];
pub const COLOURS: &[&str] = &["Uniform", "Height", "Random"];
pub const TRANSFERS: &[&str] = &["Nearest", "Weighted Average"];

// ---- the point cloud type ------------------------------------------------------

/// Points with a position and any number of named attribute columns, and no
/// polygon topology.
///
/// `colors` is the `Cd` column, `normals` is `N` and `pscale` is the point
/// size (radius in world units). Every other named column lives in
/// `attributes`; a float column named `psize` takes precedence over `pscale`
/// as the point size. Every column that is present has exactly `positions.len()`
/// rows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PointCloud {
    pub positions: Vec<Vec3>,
    #[serde(default)]
    pub colors: Vec<Vec3>,
    #[serde(default)]
    pub normals: Vec<Vec3>,
    #[serde(default)]
    pub pscale: Vec<f32>,
    #[serde(default)]
    pub attributes: Attributes,
}

impl PointCloud {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Append one point with a colour and a point size.
    pub fn add_point(&mut self, position: Vec3, color: Vec3, size: f32) {
        self.positions.push(position);
        self.colors.push(color);
        self.normals.push(Vec3::Y);
        self.pscale.push(size);
    }

    /// Bounding box of all positions. Empty clouds report a zero box at the
    /// origin.
    pub fn bounds(&self) -> Bounds {
        if self.positions.is_empty() {
            return Bounds {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
            };
        }
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for point in &self.positions {
            min = min.min(*point);
            max = max.max(*point);
        }
        Bounds { min, max }
    }

    /// Point size (radius) of point `index`: the `psize` float column when it
    /// exists, else `pscale`, else the default 0.05.
    pub fn size_at(&self, index: usize) -> f32 {
        if let Some(value) = self
            .attributes
            .floats
            .get("psize")
            .and_then(|c| c.get(index))
        {
            if value.is_finite() && *value > 0.0 {
                return *value;
            }
        }
        if let Some(value) = self.pscale.get(index) {
            if value.is_finite() && *value > 0.0 {
                return *value;
            }
        }
        0.05
    }

    /// Colour of point `index`, defaulting to a soft light blue that reads on
    /// both the dark and the light viewport background.
    pub fn color_at(&self, index: usize) -> Vec3 {
        self.colors
            .get(index)
            .copied()
            .unwrap_or(Vec3::new(0.56, 0.72, 0.93))
    }

    /// Check that every column has one row per point and every position is
    /// finite. Returns a readable error otherwise.
    pub fn validate(&self) -> Result<(), String> {
        let n = self.positions.len();
        if n > MAX_CLOUD_POINTS {
            return Err(format!(
                "point cloud has {n} points; the limit is {MAX_CLOUD_POINTS}"
            ));
        }
        if let Some((index, _)) = self
            .positions
            .iter()
            .enumerate()
            .find(|(_, position)| !position.is_finite())
        {
            return Err(format!("point {index} has a non-finite position"));
        }
        let check = |name: &str, len: usize| -> Result<(), String> {
            if len != 0 && len != n {
                Err(format!(
                    "column {name:?} has {len} rows but the cloud has {n} points"
                ))
            } else {
                Ok(())
            }
        };
        check("Cd", self.colors.len())?;
        check("N", self.normals.len())?;
        check("pscale", self.pscale.len())?;
        for (name, column) in &self.attributes.floats {
            check(name, column.len())?;
        }
        for (name, column) in &self.attributes.ints {
            check(name, column.len())?;
        }
        for (name, column) in &self.attributes.vectors {
            check(name, column.len())?;
        }
        for (name, column) in &self.attributes.strings {
            check(name, column.len())?;
        }
        for (name, column) in &self.attributes.arrays {
            check(name, column.len())?;
        }
        for (name, column) in &self.attributes.vector_arrays {
            check(name, column.len())?;
        }
        for (name, column) in &self.attributes.dicts {
            check(name, column.len())?;
        }
        for (name, column) in &self.attributes.string_arrays {
            check(name, column.len())?;
        }
        Ok(())
    }

    /// Convert a geometry's points and attributes into a point cloud. The
    /// built-in `Cd`, `N` and `pscale` columns move into their dedicated
    /// fields; every other point attribute is kept as a column.
    pub fn from_geometry(geometry: &Geometry) -> Self {
        let n = geometry.positions.len();
        let mut attributes = geometry.attributes.clone();
        attributes.vectors.remove("Cd");
        attributes.vectors.remove("N");
        attributes.floats.remove("pscale");
        let take_f32 = |column: &Vec<f32>| -> Vec<f32> {
            if column.len() == n {
                column.clone()
            } else {
                let mut out = column.clone();
                out.resize(n, 0.0);
                out
            }
        };
        let colors = if geometry.colors.len() == n {
            geometry.colors.clone()
        } else {
            let mut out = geometry.colors.clone();
            out.resize(n, Vec3::new(0.56, 0.72, 0.93));
            out
        };
        let normals = if geometry.normals.len() == n {
            geometry.normals.clone()
        } else {
            let mut out = geometry.normals.clone();
            out.resize(n, Vec3::Y);
            out
        };
        let pscale = if geometry.pscale.len() == n {
            geometry.pscale.clone()
        } else {
            let mut out = geometry.pscale.clone();
            out.resize(n, 0.05);
            out
        };
        let mut floats = BTreeMap::new();
        for (name, column) in attributes.floats {
            floats.insert(name, take_f32(&column));
        }
        attributes.floats = floats;
        Self {
            positions: geometry.positions.clone(),
            colors,
            normals,
            pscale,
            attributes,
        }
    }

    /// Convert the cloud into geometry points: the same positions, colours,
    /// normals, sizes and columns, no triangles, and the cloud stored as the
    /// `pointcloud` payload.
    pub fn to_geometry(&self) -> Geometry {
        let n = self.positions.len();
        let mut geometry = Geometry::with_capacity(n, 0);
        geometry.positions = self.positions.clone();
        geometry.colors = (0..n).map(|i| self.color_at(i)).collect();
        geometry.normals = if self.normals.len() == n {
            self.normals.clone()
        } else {
            vec![Vec3::Y; n]
        };
        geometry.pscale = (0..n).map(|i| self.size_at(i)).collect();
        geometry.attributes = self.attributes.clone();
        geometry.pointcloud = Some(self.clone());
        geometry
    }

    /// Keep only the points at `indices` (in the given order), filtering every
    /// column with them.
    pub fn keep_indices(&self, indices: &[usize]) -> Self {
        let n = self.len();
        let mut out = Self {
            positions: indices.iter().map(|i| self.positions[*i]).collect(),
            colors: if self.colors.len() == n {
                indices.iter().map(|i| self.colors[*i]).collect()
            } else {
                Vec::new()
            },
            normals: if self.normals.len() == n {
                indices.iter().map(|i| self.normals[*i]).collect()
            } else {
                Vec::new()
            },
            pscale: if self.pscale.len() == n {
                indices.iter().map(|i| self.pscale[*i]).collect()
            } else {
                Vec::new()
            },
            attributes: Attributes::default(),
        };
        let keep_f = |column: &Vec<f32>| -> Vec<f32> {
            if column.len() == n {
                indices.iter().map(|i| column[*i]).collect()
            } else {
                Vec::new()
            }
        };
        for (name, column) in &self.attributes.floats {
            out.attributes.floats.insert(name.clone(), keep_f(column));
        }
        for (name, column) in &self.attributes.ints {
            out.attributes.ints.insert(
                name.clone(),
                if column.len() == n {
                    indices.iter().map(|i| column[*i]).collect()
                } else {
                    Vec::new()
                },
            );
        }
        for (name, column) in &self.attributes.vectors {
            out.attributes.vectors.insert(
                name.clone(),
                if column.len() == n {
                    indices.iter().map(|i| column[*i]).collect()
                } else {
                    Vec::new()
                },
            );
        }
        for (name, column) in &self.attributes.strings {
            out.attributes.strings.insert(
                name.clone(),
                if column.len() == n {
                    indices.iter().map(|i| column[*i].clone()).collect()
                } else {
                    Vec::new()
                },
            );
        }
        for (name, column) in &self.attributes.arrays {
            out.attributes.arrays.insert(
                name.clone(),
                if column.len() == n {
                    indices.iter().map(|i| column[*i].clone()).collect()
                } else {
                    Vec::new()
                },
            );
        }
        for (name, column) in &self.attributes.vector_arrays {
            out.attributes.vector_arrays.insert(
                name.clone(),
                if column.len() == n {
                    indices.iter().map(|i| column[*i].clone()).collect()
                } else {
                    Vec::new()
                },
            );
        }
        for (name, column) in &self.attributes.dicts {
            out.attributes.dicts.insert(
                name.clone(),
                if column.len() == n {
                    indices.iter().map(|i| column[*i].clone()).collect()
                } else {
                    Vec::new()
                },
            );
        }
        for (name, column) in &self.attributes.string_arrays {
            out.attributes.string_arrays.insert(
                name.clone(),
                if column.len() == n {
                    indices.iter().map(|i| column[*i].clone()).collect()
                } else {
                    Vec::new()
                },
            );
        }
        out
    }

    /// Merge several clouds into one. Columns are the union of every input's
    /// columns; inputs that lack a column contribute its default value (zero
    /// or the empty string).
    pub fn merge(clouds: &[PointCloud]) -> PointCloud {
        let total: usize = clouds.iter().map(PointCloud::len).sum();
        let mut out = PointCloud {
            positions: Vec::with_capacity(total),
            colors: Vec::with_capacity(total),
            normals: Vec::with_capacity(total),
            pscale: Vec::with_capacity(total),
            attributes: Attributes::default(),
        };
        let any_colors = clouds.iter().any(|c| !c.colors.is_empty());
        let any_normals = clouds.iter().any(|c| !c.normals.is_empty());
        let any_pscale = clouds.iter().any(|c| !c.pscale.is_empty());
        for cloud in clouds {
            out.positions.extend_from_slice(&cloud.positions);
            if any_colors {
                for i in 0..cloud.len() {
                    out.colors.push(
                        cloud
                            .colors
                            .get(i)
                            .copied()
                            .unwrap_or(Vec3::new(0.56, 0.72, 0.93)),
                    );
                }
            }
            if any_normals {
                for i in 0..cloud.len() {
                    out.normals
                        .push(cloud.normals.get(i).copied().unwrap_or(Vec3::Y));
                }
            }
            if any_pscale {
                for i in 0..cloud.len() {
                    out.pscale
                        .push(cloud.pscale.get(i).copied().unwrap_or(0.05));
                }
            }
        }
        let mut float_names: Vec<String> = Vec::new();
        let mut int_names: Vec<String> = Vec::new();
        let mut vector_names: Vec<String> = Vec::new();
        let mut string_names: Vec<String> = Vec::new();
        for cloud in clouds {
            for name in cloud.attributes.floats.keys() {
                if !float_names.contains(name) {
                    float_names.push(name.clone());
                }
            }
            for name in cloud.attributes.ints.keys() {
                if !int_names.contains(name) {
                    int_names.push(name.clone());
                }
            }
            for name in cloud.attributes.vectors.keys() {
                if !vector_names.contains(name) {
                    vector_names.push(name.clone());
                }
            }
            for name in cloud.attributes.strings.keys() {
                if !string_names.contains(name) {
                    string_names.push(name.clone());
                }
            }
        }
        for name in float_names {
            let mut column = Vec::with_capacity(total);
            for cloud in clouds {
                let source = cloud.attributes.floats.get(&name);
                for i in 0..cloud.len() {
                    column.push(source.and_then(|c| c.get(i)).copied().unwrap_or(0.0));
                }
            }
            out.attributes.floats.insert(name, column);
        }
        for name in int_names {
            let mut column = Vec::with_capacity(total);
            for cloud in clouds {
                let source = cloud.attributes.ints.get(&name);
                for i in 0..cloud.len() {
                    column.push(source.and_then(|c| c.get(i)).copied().unwrap_or(0));
                }
            }
            out.attributes.ints.insert(name, column);
        }
        for name in vector_names {
            let mut column = Vec::with_capacity(total);
            for cloud in clouds {
                let source = cloud.attributes.vectors.get(&name);
                for i in 0..cloud.len() {
                    column.push(source.and_then(|c| c.get(i)).copied().unwrap_or(Vec3::ZERO));
                }
            }
            out.attributes.vectors.insert(name, column);
        }
        for name in string_names {
            let mut column = Vec::with_capacity(total);
            for cloud in clouds {
                let source = cloud.attributes.strings.get(&name);
                for i in 0..cloud.len() {
                    column.push(source.and_then(|c| c.get(i)).cloned().unwrap_or_default());
                }
            }
            out.attributes.strings.insert(name, column);
        }
        out
    }
}

// ---- spatial index -------------------------------------------------------------

const NONE: u32 = u32::MAX;
const LEAF_SIZE: usize = 8;

#[derive(Clone, Copy, Debug)]
struct KdNode {
    point: u32,
    left: u32,
    right: u32,
    axis: u8,
}

/// A balanced k-d tree over point positions. Build once with
/// [`SpatialIndex::build`], then query with the positions slice the index was
/// built from. Queries never allocate more than the result they return, and
/// building over one million points takes a fraction of a second.
#[derive(Clone, Debug, Default)]
pub struct SpatialIndex {
    nodes: Vec<KdNode>,
    root: u32,
}

fn coord(position: Vec3, axis: u8) -> f32 {
    match axis {
        0 => position.x,
        1 => position.y,
        _ => position.z,
    }
}

#[derive(Clone, Copy, Debug)]
struct Near {
    distance: f32,
    index: usize,
}

impl PartialEq for Near {
    fn eq(&self, other: &Self) -> bool {
        self.distance.to_bits() == other.distance.to_bits() && self.index == other.index
    }
}
impl Eq for Near {}
impl PartialOrd for Near {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Near {
    fn cmp(&self, other: &Self) -> Ordering {
        self.distance
            .total_cmp(&other.distance)
            .then(self.index.cmp(&other.index))
    }
}

impl SpatialIndex {
    /// Build a balanced k-d tree over `positions`.
    pub fn build(positions: &[Vec3]) -> Self {
        let mut order: Vec<u32> = (0..positions.len() as u32).collect();
        let mut nodes = Vec::with_capacity(positions.len());
        let root = if positions.is_empty() {
            NONE
        } else {
            build_kd(positions, &mut order, 0, &mut nodes)
        };
        Self { nodes, root }
    }

    pub fn is_empty(&self) -> bool {
        self.root == NONE
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Closest point to `target`: its index and distance.
    pub fn nearest(&self, positions: &[Vec3], target: Vec3) -> Option<(usize, f32)> {
        if self.root == NONE {
            return None;
        }
        let mut best = Near {
            distance: f32::INFINITY,
            index: usize::MAX,
        };
        self.nearest_node(positions, self.root, target, &mut best);
        (best.index != usize::MAX).then_some((best.index, best.distance.sqrt()))
    }

    fn nearest_node(&self, positions: &[Vec3], node: u32, target: Vec3, best: &mut Near) {
        let current = &self.nodes[node as usize];
        let position = positions[current.point as usize];
        let distance = (position - target).length_squared();
        if distance < best.distance
            || (distance == best.distance && (current.point as usize) < best.index)
        {
            best.distance = distance;
            best.index = current.point as usize;
        }
        let axis = current.axis;
        let delta = coord(target, axis) - coord(position, axis);
        let (near, far) = if delta <= 0.0 {
            (current.left, current.right)
        } else {
            (current.right, current.left)
        };
        if near != NONE {
            self.nearest_node(positions, near, target, best);
        }
        if far != NONE && delta * delta <= best.distance {
            self.nearest_node(positions, far, target, best);
        }
    }

    /// Up to `k` closest points to `target`, sorted nearest first.
    pub fn k_nearest(&self, positions: &[Vec3], target: Vec3, k: usize) -> Vec<(usize, f32)> {
        if self.root == NONE || k == 0 {
            return Vec::new();
        }
        let mut heap: BinaryHeap<Near> = BinaryHeap::new();
        self.k_node(positions, self.root, target, k, &mut heap);
        let mut out: Vec<(usize, f32)> = heap
            .into_iter()
            .map(|near| (near.index, near.distance.sqrt()))
            .collect();
        out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        out
    }

    fn k_node(
        &self,
        positions: &[Vec3],
        node: u32,
        target: Vec3,
        k: usize,
        heap: &mut BinaryHeap<Near>,
    ) {
        let current = &self.nodes[node as usize];
        let position = positions[current.point as usize];
        let distance = (position - target).length_squared();
        if heap.len() < k {
            heap.push(Near {
                distance,
                index: current.point as usize,
            });
        } else if let Some(worst) = heap.peek()
            && (distance < worst.distance
                || (distance == worst.distance && (current.point as usize) < worst.index))
        {
            heap.pop();
            heap.push(Near {
                distance,
                index: current.point as usize,
            });
        }
        let axis = current.axis;
        let delta = coord(target, axis) - coord(position, axis);
        let (near, far) = if delta <= 0.0 {
            (current.left, current.right)
        } else {
            (current.right, current.left)
        };
        if near != NONE {
            self.k_node(positions, near, target, k, heap);
        }
        let limit = if heap.len() < k {
            f32::INFINITY
        } else {
            heap.peek()
                .map(|near| near.distance)
                .unwrap_or(f32::INFINITY)
        };
        if far != NONE && delta * delta <= limit {
            self.k_node(positions, far, target, k, heap);
        }
    }

    /// Every point within `radius` of `target`, sorted nearest first.
    pub fn radius(&self, positions: &[Vec3], target: Vec3, radius: f32) -> Vec<(usize, f32)> {
        let mut out = Vec::new();
        if self.root == NONE || radius <= 0.0 || !radius.is_finite() {
            return out;
        }
        let radius_sq = radius * radius;
        self.radius_node(positions, self.root, target, radius_sq, &mut out);
        out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        out
    }

    fn radius_node(
        &self,
        positions: &[Vec3],
        node: u32,
        target: Vec3,
        radius_sq: f32,
        out: &mut Vec<(usize, f32)>,
    ) {
        let current = &self.nodes[node as usize];
        let position = positions[current.point as usize];
        let distance = (position - target).length_squared();
        if distance <= radius_sq {
            out.push((current.point as usize, distance.sqrt()));
        }
        let axis = current.axis;
        let delta = coord(target, axis) - coord(position, axis);
        let (near, far) = if delta <= 0.0 {
            (current.left, current.right)
        } else {
            (current.right, current.left)
        };
        if near != NONE {
            self.radius_node(positions, near, target, radius_sq, out);
        }
        if far != NONE && delta * delta <= radius_sq {
            self.radius_node(positions, far, target, radius_sq, out);
        }
    }

    /// Number of points within `radius` of `target`, including a point sitting
    /// exactly at `target`.
    pub fn count_within(&self, positions: &[Vec3], target: Vec3, radius: f32) -> usize {
        self.radius(positions, target, radius).len()
    }

    /// Mean position of every point within `radius` of `target`, or `None`
    /// when the search finds no point.
    pub fn average_position(&self, positions: &[Vec3], target: Vec3, radius: f32) -> Option<Vec3> {
        let hits = self.radius(positions, target, radius);
        if hits.is_empty() {
            return None;
        }
        let mut sum = Vec3::ZERO;
        for (index, _) in &hits {
            sum += positions[*index];
        }
        Some(sum / hits.len() as f32)
    }
}

fn build_kd(positions: &[Vec3], order: &mut [u32], depth: usize, nodes: &mut Vec<KdNode>) -> u32 {
    let len = order.len();
    if len == 0 {
        return NONE;
    }
    let axis = (depth % 3) as u8;
    if len == 1 {
        let index = nodes.len() as u32;
        nodes.push(KdNode {
            point: order[0],
            left: NONE,
            right: NONE,
            axis,
        });
        return index;
    }
    let mid = len / 2;
    order.select_nth_unstable_by(mid, |a, b| {
        coord(positions[*a as usize], axis)
            .total_cmp(&coord(positions[*b as usize], axis))
            .then(a.cmp(b))
    });
    let point = order[mid];
    let index = nodes.len() as u32;
    nodes.push(KdNode {
        point,
        left: NONE,
        right: NONE,
        axis,
    });
    let (left_slice, rest) = order.split_at_mut(mid);
    let right_slice = &mut rest[1..];
    let left = build_kd(positions, left_slice, depth + 1, nodes);
    let right = build_kd(positions, right_slice, depth + 1, nodes);
    nodes[index as usize].left = left;
    nodes[index as usize].right = right;
    index
}

// ---- deterministic random numbers ----------------------------------------------

/// SplitMix64 step, so every node gives the same answer for the same seed on
/// every platform.
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x243F_6A88_85A3_08D3),
        }
    }

    fn next_u64(&mut self) -> u64 {
        splitmix(&mut self.state)
    }

    /// Uniform float in `[0, 1)`.
    fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
}

/// Stable hash of a seed and an index in `[0, 1)`.
pub fn hash01(seed: u32, index: u32) -> f32 {
    let mut state = ((seed as u64) << 32) | index as u64;
    (splitmix(&mut state) >> 40) as f32 / (1u64 << 24) as f32
}

/// Blue to teal to green to warm orange ramp used when a point-cloud node
/// colours points by height or by a random value.
pub fn ramp(t: f32) -> Vec3 {
    let t = t.clamp(0.0, 1.0);
    const STOPS: [(f32, Vec3); 4] = [
        (0.0, Vec3::new(0.10, 0.30, 0.80)),
        (0.35, Vec3::new(0.15, 0.62, 0.82)),
        (0.65, Vec3::new(0.42, 0.78, 0.50)),
        (1.0, Vec3::new(0.98, 0.62, 0.24)),
    ];
    for pair in STOPS.windows(2) {
        let (a, ca) = pair[0];
        let (b, cb) = pair[1];
        if t <= b {
            let f = if (b - a).abs() < 1e-9 {
                0.0
            } else {
                (t - a) / (b - a)
            };
            return ca.lerp(cb, f);
        }
    }
    STOPS[STOPS.len() - 1].1
}

/// Soft light blue used for points with no `Cd` column.
pub const DEFAULT_COLOUR: Vec3 = Vec3::new(0.56, 0.72, 0.93);

// ---- attribute transfer --------------------------------------------------------

/// One source attribute column selected for proximity transfer.
#[derive(Clone, Debug, PartialEq)]
pub enum Column {
    Colour,
    Normal,
    Pscale,
    Float(String),
    Vector(String),
    Int(String),
    String(String),
}

impl Column {
    pub fn name(&self) -> &str {
        match self {
            Column::Colour => "Cd",
            Column::Normal => "N",
            Column::Pscale => "pscale",
            Column::Float(name)
            | Column::Vector(name)
            | Column::Int(name)
            | Column::String(name) => name,
        }
    }
}

/// Every column a point cloud can transfer by proximity, in a stable order:
/// `Cd`, `N`, `pscale`, then floats, vectors, ints and strings by name.
pub fn transferable_columns(cloud: &PointCloud) -> Vec<Column> {
    let n = cloud.len();
    let mut out = Vec::new();
    if cloud.colors.len() == n {
        out.push(Column::Colour);
    }
    if cloud.normals.len() == n {
        out.push(Column::Normal);
    }
    if cloud.pscale.len() == n {
        out.push(Column::Pscale);
    }
    for name in cloud.attributes.floats.keys() {
        out.push(Column::Float(name.clone()));
    }
    for name in cloud.attributes.vectors.keys() {
        out.push(Column::Vector(name.clone()));
    }
    for name in cloud.attributes.ints.keys() {
        out.push(Column::Int(name.clone()));
    }
    for name in cloud.attributes.strings.keys() {
        out.push(Column::String(name.clone()));
    }
    out
}

/// Resolve an attribute name to a column of the cloud.
pub fn find_column(cloud: &PointCloud, name: &str) -> Option<Column> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    transferable_columns(cloud)
        .into_iter()
        .find(|column| column.name() == name)
}

/// How one target point picks its source sample or samples.
#[derive(Clone, Debug)]
pub enum Sample {
    None,
    One(usize),
    Blend(Vec<(usize, f32)>),
}

/// Plan the proximity queries for every target position once, then reuse the
/// plan for each attribute.
pub fn plan_samples(
    source: &PointCloud,
    target_positions: &[Vec3],
    weighted: bool,
    radius: f32,
    falloff: f32,
    max_points: usize,
) -> Vec<Sample> {
    let index = SpatialIndex::build(&source.positions);
    let max_points = max_points.max(1);
    let radius = radius.max(1e-6);
    let falloff = falloff.max(0.01);
    let mut plans = Vec::with_capacity(target_positions.len());
    for position in target_positions {
        if source.is_empty() {
            plans.push(Sample::None);
            continue;
        }
        if weighted {
            let hits = index.radius(&source.positions, *position, radius);
            let mut samples = Vec::new();
            let mut total = 0.0f32;
            for (point, distance) in hits.into_iter().take(max_points) {
                let t = (1.0 - distance / radius).clamp(0.0, 1.0);
                let weight = t.powf(falloff);
                if weight > 1e-7 {
                    samples.push((point, weight));
                    total += weight;
                }
            }
            if total > 1e-7 {
                for (_, weight) in &mut samples {
                    *weight /= total;
                }
                plans.push(Sample::Blend(samples));
            } else if let Some((point, _)) = index.nearest(&source.positions, *position) {
                // Inside the search radius but with zero falloff weight: keep
                // the nearest point so the point is not left with a hole.
                plans.push(Sample::One(point));
            } else {
                plans.push(Sample::None);
            }
        } else {
            match index.nearest(&source.positions, *position) {
                Some((point, _)) => plans.push(Sample::One(point)),
                None => plans.push(Sample::None),
            }
        }
    }
    plans
}

/// Transfer one column onto one target row.
pub fn sample_float(cloud: &PointCloud, column: &Column, sample: &Sample) -> Option<f32> {
    let value = |index: usize| -> Option<f32> {
        match column {
            Column::Pscale => cloud.pscale.get(index).copied(),
            Column::Float(name) => cloud.attributes.floats.get(name)?.get(index).copied(),
            Column::Colour | Column::Normal | Column::Vector(_) => None,
            Column::Int(name) => cloud
                .attributes
                .ints
                .get(name)?
                .get(index)
                .map(|value| *value as f32),
            Column::String(_) => None,
        }
    };
    match sample {
        Sample::None => None,
        Sample::One(index) => value(*index),
        Sample::Blend(samples) => {
            let mut sum = 0.0f32;
            let mut total = 0.0f32;
            for (index, weight) in samples {
                if let Some(v) = value(*index) {
                    sum += v * weight;
                    total += weight;
                }
            }
            (total > 1e-7).then_some(sum / total)
        }
    }
}

pub fn sample_vector(cloud: &PointCloud, column: &Column, sample: &Sample) -> Option<Vec3> {
    let value = |index: usize| -> Option<Vec3> {
        match column {
            Column::Colour => cloud.colors.get(index).copied(),
            Column::Normal => cloud.normals.get(index).copied(),
            Column::Vector(name) => cloud.attributes.vectors.get(name)?.get(index).copied(),
            _ => None,
        }
    };
    match sample {
        Sample::None => None,
        Sample::One(index) => value(*index),
        Sample::Blend(samples) => {
            let mut sum = Vec3::ZERO;
            let mut total = 0.0f32;
            for (index, weight) in samples {
                if let Some(v) = value(*index) {
                    sum += v * weight;
                    total += weight;
                }
            }
            (total > 1e-7).then_some(sum / total)
        }
    }
}

pub fn sample_int(cloud: &PointCloud, column: &Column, sample: &Sample) -> Option<i32> {
    match sample {
        Sample::None => None,
        Sample::One(index) => sample_int_at(cloud, column, *index),
        Sample::Blend(_) => sample_float(cloud, column, sample).map(|value| value.round() as i32),
    }
}

pub fn sample_int_at(cloud: &PointCloud, column: &Column, index: usize) -> Option<i32> {
    match column {
        Column::Int(name) => cloud.attributes.ints.get(name)?.get(index).copied(),
        Column::Pscale => cloud.pscale.get(index).map(|v| v.round() as i32),
        Column::Float(name) => cloud
            .attributes
            .floats
            .get(name)?
            .get(index)
            .map(|v| v.round() as i32),
        _ => None,
    }
}

pub fn sample_string(cloud: &PointCloud, column: &Column, sample: &Sample) -> Option<String> {
    let Column::String(name) = column else {
        return None;
    };
    let column = cloud.attributes.strings.get(name)?;
    let index = match sample {
        Sample::None => return None,
        Sample::One(index) => *index,
        Sample::Blend(samples) => samples.first()?.0,
    };
    column.get(index).cloned()
}

// ---- .ply ----------------------------------------------------------------------

/// PLY storage format. Binary files are written little-endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlyFormat {
    Ascii,
    Binary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlyType {
    Char,
    UChar,
    Short,
    UShort,
    Int,
    UInt,
    Float,
    Double,
}

impl PlyType {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "char" | "int8" => Some(Self::Char),
            "uchar" | "uint8" => Some(Self::UChar),
            "short" | "int16" => Some(Self::Short),
            "ushort" | "uint16" => Some(Self::UShort),
            "int" | "int32" => Some(Self::Int),
            "uint" | "uint32" => Some(Self::UInt),
            "float" | "float32" => Some(Self::Float),
            "double" | "float64" => Some(Self::Double),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Char => "char",
            Self::UChar => "uchar",
            Self::Short => "short",
            Self::UShort => "ushort",
            Self::Int => "int",
            Self::UInt => "uint",
            Self::Float => "float",
            Self::Double => "double",
        }
    }

    fn size(self) -> usize {
        match self {
            Self::Char | Self::UChar => 1,
            Self::Short | Self::UShort => 2,
            Self::Int | Self::UInt | Self::Float => 4,
            Self::Double => 8,
        }
    }

    fn is_integer(self) -> bool {
        !matches!(self, Self::Float | Self::Double)
    }
}

#[derive(Clone, Debug)]
struct PlyProp {
    name: String,
    ty: PlyType,
    list: Option<(PlyType, PlyType)>,
}

#[derive(Clone, Debug)]
struct PlyElement {
    name: String,
    count: usize,
    props: Vec<PlyProp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlyStorage {
    Ascii,
    Little,
    Big,
}

fn ply_header(bytes: &[u8]) -> Result<(usize, PlyStorage, Vec<PlyElement>), String> {
    let mut offset = 0usize;
    let mut lines: Vec<&str> = Vec::new();
    loop {
        if offset >= bytes.len() {
            return Err("PLY: missing end_header".to_string());
        }
        let start = offset;
        while offset < bytes.len() && bytes[offset] != b'\n' {
            offset += 1;
        }
        let mut end = offset;
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
        let line = std::str::from_utf8(&bytes[start..end])
            .map_err(|_| "PLY: the header is not ASCII text".to_string())?;
        lines.push(line);
        if offset < bytes.len() {
            offset += 1;
        }
        if line.trim() == "end_header" {
            break;
        }
        if lines.len() > 10_000 {
            return Err("PLY: header has too many lines".to_string());
        }
    }
    let mut storage = None;
    let mut elements: Vec<PlyElement> = Vec::new();
    for (number, line) in lines.iter().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut words = line.split_whitespace();
        match words.next().unwrap_or("") {
            "ply" => {
                if number != 0 {
                    return Err("PLY: misplaced ply magic line".to_string());
                }
            }
            "format" => {
                let kind = words.next().unwrap_or("");
                let version = words.next().unwrap_or("");
                if version != "1.0" {
                    return Err(format!("PLY: unsupported format version {version:?}"));
                }
                storage = Some(match kind {
                    "ascii" => PlyStorage::Ascii,
                    "binary_little_endian" => PlyStorage::Little,
                    "binary_big_endian" => PlyStorage::Big,
                    other => return Err(format!("PLY: unknown format {other:?}")),
                });
            }
            "comment" | "obj_info" => {}
            "element" => {
                let name = words
                    .next()
                    .ok_or_else(|| "PLY: element has no name".to_string())?;
                let count = words
                    .next()
                    .ok_or_else(|| "PLY: element has no count".to_string())?
                    .parse::<usize>()
                    .map_err(|_| format!("PLY: element {name:?} has a bad count"))?;
                if count > MAX_CLOUD_POINTS.saturating_mul(4) {
                    return Err(format!("PLY: element {name:?} count {count} is too large"));
                }
                elements.push(PlyElement {
                    name: name.to_string(),
                    count,
                    props: Vec::new(),
                });
            }
            "property" => {
                let element = elements
                    .last_mut()
                    .ok_or_else(|| "PLY: property before the first element".to_string())?;
                let first = words
                    .next()
                    .ok_or_else(|| "PLY: property has no type".to_string())?;
                if first == "list" {
                    let count_type =
                        PlyType::parse(words.next().unwrap_or("")).ok_or_else(|| {
                            "PLY: list property has an unknown count type".to_string()
                        })?;
                    let item_type = PlyType::parse(words.next().unwrap_or(""))
                        .ok_or_else(|| "PLY: list property has an unknown item type".to_string())?;
                    let name = words
                        .next()
                        .ok_or_else(|| "PLY: list property has no name".to_string())?;
                    element.props.push(PlyProp {
                        name: name.to_string(),
                        ty: item_type,
                        list: Some((count_type, item_type)),
                    });
                } else {
                    let ty = PlyType::parse(first)
                        .ok_or_else(|| format!("PLY: unknown property type {first:?}"))?;
                    let name = words
                        .next()
                        .ok_or_else(|| "PLY: property has no name".to_string())?;
                    element.props.push(PlyProp {
                        name: name.to_string(),
                        ty,
                        list: None,
                    });
                }
            }
            "end_header" => {}
            "magic" => {}
            other => return Err(format!("PLY: unknown header keyword {other:?}")),
        }
    }
    if lines.first().map(|line| line.trim()) != Some("ply") {
        return Err("PLY: the file does not start with ply".to_string());
    }
    let storage = storage.ok_or_else(|| "PLY: header has no format line".to_string())?;
    Ok((offset, storage, elements))
}

fn ply_binary_scalar(
    bytes: &[u8],
    offset: &mut usize,
    ty: PlyType,
    little: bool,
) -> Result<f64, String> {
    let size = ty.size();
    let end = offset
        .checked_add(size)
        .ok_or_else(|| "PLY: offset overflow".to_string())?;
    if end > bytes.len() {
        return Err(format!("PLY: truncated binary data at byte {}", *offset));
    }
    let mut raw = [0u8; 8];
    raw[..size].copy_from_slice(&bytes[*offset..end]);
    *offset = end;
    if !little && size > 1 {
        raw[..size].reverse();
    }
    let value = match ty {
        PlyType::Char => i8::from_le_bytes([raw[0]]) as f64,
        PlyType::UChar => raw[0] as f64,
        PlyType::Short => i16::from_le_bytes([raw[0], raw[1]]) as f64,
        PlyType::UShort => u16::from_le_bytes([raw[0], raw[1]]) as f64,
        PlyType::Int => i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as f64,
        PlyType::UInt => u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as f64,
        PlyType::Float => f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as f64,
        PlyType::Double => f64::from_le_bytes(raw),
    };
    if !value.is_finite() {
        return Err("PLY: a binary value is not finite".to_string());
    }
    Ok(value)
}

enum PlySource<'a> {
    Ascii(std::str::SplitAsciiWhitespace<'a>),
    Binary {
        bytes: &'a [u8],
        offset: usize,
        little: bool,
    },
}

impl<'a> PlySource<'a> {
    fn new(bytes: &'a [u8], storage: PlyStorage, offset: usize) -> Result<Self, String> {
        Ok(match storage {
            PlyStorage::Ascii => {
                let text = std::str::from_utf8(&bytes[offset..])
                    .map_err(|_| "PLY: an ascii PLY file is not valid UTF-8 text".to_string())?;
                PlySource::Ascii(text.split_ascii_whitespace())
            }
            PlyStorage::Little => PlySource::Binary {
                bytes,
                offset,
                little: true,
            },
            PlyStorage::Big => PlySource::Binary {
                bytes,
                offset,
                little: false,
            },
        })
    }

    fn next_scalar(&mut self, ty: PlyType) -> Result<f64, String> {
        match self {
            PlySource::Ascii(tokens) => {
                let token = tokens
                    .next()
                    .ok_or_else(|| "PLY: unexpected end of ascii data".to_string())?;
                if ty.is_integer() {
                    if let Ok(value) = token.parse::<i64>() {
                        return Ok(value as f64);
                    }
                    if let Ok(value) = token.parse::<u64>() {
                        return Ok(value as f64);
                    }
                    Err(format!("PLY: {token:?} is not an integer"))
                } else {
                    let value: f64 = token
                        .parse()
                        .map_err(|_| format!("PLY: {token:?} is not a number"))?;
                    if !value.is_finite() {
                        return Err(format!("PLY: {token:?} is not a finite number"));
                    }
                    Ok(value)
                }
            }
            PlySource::Binary {
                bytes,
                offset,
                little,
            } => ply_binary_scalar(bytes, offset, ty, *little),
        }
    }

    fn skip_element(&mut self, element: &PlyElement) -> Result<(), String> {
        match self {
            PlySource::Ascii(_) => {
                for _ in 0..element.count {
                    for prop in &element.props {
                        if let Some((count_type, _)) = prop.list {
                            let count = self.next_scalar(count_type)?;
                            if !(0.0..=10_000_000.0).contains(&count) {
                                return Err("PLY: bad list length".to_string());
                            }
                            for _ in 0..count as usize {
                                self.next_scalar(prop.ty)?;
                            }
                        } else {
                            self.next_scalar(prop.ty)?;
                        }
                    }
                }
                Ok(())
            }
            PlySource::Binary {
                bytes,
                offset,
                little,
            } => {
                let bytes = *bytes;
                let little = *little;
                for _ in 0..element.count {
                    for prop in &element.props {
                        if let Some((count_type, _)) = prop.list {
                            let count = ply_binary_scalar(bytes, offset, count_type, little)?;
                            if !(0.0..=10_000_000.0).contains(&count) {
                                return Err("PLY: bad list length".to_string());
                            }
                            let skip = (count as usize)
                                .checked_mul(prop.ty.size())
                                .ok_or_else(|| "PLY: list size overflow".to_string())?;
                            let end = offset
                                .checked_add(skip)
                                .ok_or_else(|| "PLY: list size overflow".to_string())?;
                            if end > bytes.len() {
                                return Err("PLY: truncated binary data".to_string());
                            }
                            *offset = end;
                        } else {
                            let end = offset
                                .checked_add(prop.ty.size())
                                .ok_or_else(|| "PLY: offset overflow".to_string())?;
                            if end > bytes.len() {
                                return Err("PLY: truncated binary data".to_string());
                            }
                            *offset = end;
                        }
                    }
                }
                Ok(())
            }
        }
    }
}

fn channel_color(value: f64, ty: PlyType) -> f32 {
    if ty.is_integer() {
        (value / 255.0).clamp(0.0, 1.0) as f32
    } else {
        value.clamp(0.0, 1.0) as f32
    }
}

fn read_vertex(source: &mut PlySource, element: &PlyElement) -> Result<PointCloud, String> {
    for prop in &element.props {
        if prop.list.is_some() {
            return Err(format!(
                "PLY: list property {:?} on the vertex element is not a point-cloud column",
                prop.name
            ));
        }
    }
    let n = element.count;
    if n > MAX_CLOUD_POINTS {
        return Err(format!(
            "PLY: {n} vertices; the limit is {MAX_CLOUD_POINTS}"
        ));
    }
    let mut columns: Vec<Vec<f64>> = Vec::with_capacity(element.props.len());
    for _ in &element.props {
        columns.push(Vec::with_capacity(n));
    }
    for _ in 0..n {
        for (slot, prop) in element.props.iter().enumerate() {
            columns[slot].push(source.next_scalar(prop.ty)?);
        }
    }
    let find =
        |name: &str| -> Option<usize> { element.props.iter().position(|prop| prop.name == name) };
    let (xi, yi, zi) = match (find("x"), find("y"), find("z")) {
        (Some(x), Some(y), Some(z)) => (x, y, z),
        _ => return Err("PLY: the vertex element needs x, y and z properties".to_string()),
    };
    let mut cloud = PointCloud::new();
    for row in 0..n {
        let position = Vec3::new(
            columns[xi][row] as f32,
            columns[yi][row] as f32,
            columns[zi][row] as f32,
        );
        if !position.is_finite() {
            return Err(format!("PLY: point {row} has a non-finite position"));
        }
        cloud.positions.push(position);
    }
    let mut consumed = vec![false; element.props.len()];
    consumed[xi] = true;
    consumed[yi] = true;
    consumed[zi] = true;
    if let (Some(nx), Some(ny), Some(nz)) = (find("nx"), find("ny"), find("nz")) {
        for row in 0..n {
            let normal = Vec3::new(
                columns[nx][row] as f32,
                columns[ny][row] as f32,
                columns[nz][row] as f32,
            );
            cloud.normals.push(normal.normalize_or(Vec3::Y));
        }
        consumed[nx] = true;
        consumed[ny] = true;
        consumed[nz] = true;
    }
    if let (Some(r), Some(g), Some(b)) = (find("red"), find("green"), find("blue")) {
        let (rt, gt, bt) = (
            element.props[r].ty,
            element.props[g].ty,
            element.props[b].ty,
        );
        for row in 0..n {
            cloud.colors.push(Vec3::new(
                channel_color(columns[r][row], rt),
                channel_color(columns[g][row], gt),
                channel_color(columns[b][row], bt),
            ));
        }
        consumed[r] = true;
        consumed[g] = true;
        consumed[b] = true;
    }
    if let Some(index) = find("alpha") {
        consumed[index] = true;
    }
    if let Some(index) = find("pscale") {
        cloud.pscale = columns[index]
            .iter()
            .map(|v| (*v as f32).max(0.0))
            .collect();
        consumed[index] = true;
    }
    // `name_x`, `name_y`, `name_z` triples become one vector column `name`.
    let mut vector_claims: Vec<(String, usize, usize, usize)> = Vec::new();
    for (index, prop) in element.props.iter().enumerate() {
        if consumed[index] {
            continue;
        }
        if let Some(base) = prop.name.strip_suffix("_x")
            && !base.is_empty()
            && let (Some(y), Some(z)) = (find(&format!("{base}_y")), find(&format!("{base}_z")))
            && !consumed[y]
            && !consumed[z]
            && y != index
            && z != index
        {
            vector_claims.push((base.to_string(), index, y, z));
        }
    }
    for (base, x, y, z) in vector_claims {
        if consumed[x] || consumed[y] || consumed[z] {
            continue;
        }
        let mut column = Vec::with_capacity(n);
        for row in 0..n {
            column.push(Vec3::new(
                columns[x][row] as f32,
                columns[y][row] as f32,
                columns[z][row] as f32,
            ));
        }
        cloud.attributes.vectors.insert(base, column);
        consumed[x] = true;
        consumed[y] = true;
        consumed[z] = true;
    }
    for (index, prop) in element.props.iter().enumerate() {
        if consumed[index] {
            continue;
        }
        if prop.ty.is_integer() {
            let column: Vec<i32> = columns[index]
                .iter()
                .map(|value| value.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32)
                .collect();
            cloud.attributes.ints.insert(prop.name.clone(), column);
        } else {
            let column: Vec<f32> = columns[index].iter().map(|value| *value as f32).collect();
            cloud.attributes.floats.insert(prop.name.clone(), column);
        }
    }
    cloud.validate()?;
    Ok(cloud)
}

/// Read a point cloud from `.ply` bytes: ascii, binary little-endian or
/// binary big-endian. The `vertex` element supplies the points; `x`, `y` and
/// `z` are required. `nx`/`ny`/`nz` become `N`, `red`/`green`/`blue` become
/// `Cd`, `pscale` becomes the point size and `name_x`/`name_y`/`name_z`
/// triples become one vector column. Face and edge elements are skipped.
/// List properties on the vertex element are rejected with a clear error.
pub fn read_ply(bytes: &[u8]) -> Result<PointCloud, String> {
    let (offset, storage, elements) = ply_header(bytes)?;
    let mut source = PlySource::new(bytes, storage, offset)?;
    let mut cloud: Option<PointCloud> = None;
    for element in &elements {
        if element.name == "vertex" {
            if cloud.is_some() {
                return Err("PLY: more than one vertex element".to_string());
            }
            cloud = Some(read_vertex(&mut source, element)?);
        } else {
            source.skip_element(element)?;
        }
    }
    cloud.ok_or_else(|| "PLY: the file has no vertex element".to_string())
}

#[derive(Clone, Debug)]
enum PlyOut {
    Px,
    Py,
    Pz,
    Nx,
    Ny,
    Nz,
    Red,
    Green,
    Blue,
    Pscale,
    Float(String),
    Int(String),
    VecX(String),
    VecY(String),
    VecZ(String),
}

impl PlyOut {
    fn name(&self) -> String {
        match self {
            PlyOut::Px => "x".into(),
            PlyOut::Py => "y".into(),
            PlyOut::Pz => "z".into(),
            PlyOut::Nx => "nx".into(),
            PlyOut::Ny => "ny".into(),
            PlyOut::Nz => "nz".into(),
            PlyOut::Red => "red".into(),
            PlyOut::Green => "green".into(),
            PlyOut::Blue => "blue".into(),
            PlyOut::Pscale => "pscale".into(),
            PlyOut::Float(name) | PlyOut::Int(name) => name.clone(),
            PlyOut::VecX(name) => format!("{name}_x"),
            PlyOut::VecY(name) => format!("{name}_y"),
            PlyOut::VecZ(name) => format!("{name}_z"),
        }
    }

    fn ty(&self) -> PlyType {
        match self {
            PlyOut::Px
            | PlyOut::Py
            | PlyOut::Pz
            | PlyOut::Nx
            | PlyOut::Ny
            | PlyOut::Nz
            | PlyOut::Pscale
            | PlyOut::Float(_)
            | PlyOut::VecX(_)
            | PlyOut::VecY(_)
            | PlyOut::VecZ(_) => PlyType::Float,
            PlyOut::Red | PlyOut::Green | PlyOut::Blue => PlyType::UChar,
            PlyOut::Int(_) => PlyType::Int,
        }
    }

    fn value(&self, cloud: &PointCloud, row: usize) -> f64 {
        match self {
            PlyOut::Px => cloud.positions[row].x as f64,
            PlyOut::Py => cloud.positions[row].y as f64,
            PlyOut::Pz => cloud.positions[row].z as f64,
            PlyOut::Nx => cloud.normals[row].x as f64,
            PlyOut::Ny => cloud.normals[row].y as f64,
            PlyOut::Nz => cloud.normals[row].z as f64,
            PlyOut::Red => (cloud.colors[row].x.clamp(0.0, 1.0) * 255.0).round() as f64,
            PlyOut::Green => (cloud.colors[row].y.clamp(0.0, 1.0) * 255.0).round() as f64,
            PlyOut::Blue => (cloud.colors[row].z.clamp(0.0, 1.0) * 255.0).round() as f64,
            PlyOut::Pscale => cloud.pscale[row] as f64,
            PlyOut::Float(name) => cloud.attributes.floats[name][row] as f64,
            PlyOut::Int(name) => cloud.attributes.ints[name][row] as f64,
            PlyOut::VecX(name) => cloud.attributes.vectors[name][row].x as f64,
            PlyOut::VecY(name) => cloud.attributes.vectors[name][row].y as f64,
            PlyOut::VecZ(name) => cloud.attributes.vectors[name][row].z as f64,
        }
    }
}

/// Write a point cloud as `.ply`: positions `x`/`y`/`z`, then `N`, `Cd`
/// (8-bit RGB), `pscale`, every float and int column and every other vector
/// column as `name_x`/`name_y`/`name_z`. String, array and dictionary columns
/// have no PLY representation and are not written.
pub fn write_ply(cloud: &PointCloud, format: PlyFormat) -> Result<Vec<u8>, String> {
    cloud.validate()?;
    let n = cloud.len();
    let mut props: Vec<PlyOut> = vec![PlyOut::Px, PlyOut::Py, PlyOut::Pz];
    if cloud.normals.len() == n {
        props.extend([PlyOut::Nx, PlyOut::Ny, PlyOut::Nz]);
    }
    if cloud.colors.len() == n {
        props.extend([PlyOut::Red, PlyOut::Green, PlyOut::Blue]);
    }
    if cloud.pscale.len() == n {
        props.push(PlyOut::Pscale);
    }
    for name in cloud.attributes.floats.keys() {
        props.push(PlyOut::Float(name.clone()));
    }
    for name in cloud.attributes.ints.keys() {
        props.push(PlyOut::Int(name.clone()));
    }
    for name in cloud.attributes.vectors.keys() {
        props.push(PlyOut::VecX(name.clone()));
        props.push(PlyOut::VecY(name.clone()));
        props.push(PlyOut::VecZ(name.clone()));
    }
    let mut seen = std::collections::BTreeSet::new();
    for prop in &props {
        let name = prop.name();
        if !seen.insert(name.clone()) {
            return Err(format!(
                "PLY: property name {name:?} appears twice; rename the colliding attribute"
            ));
        }
        if seen.len() > 4096 {
            return Err("PLY: too many vertex properties".to_string());
        }
    }
    let mut header = String::new();
    header.push_str("ply\n");
    header.push_str(match format {
        PlyFormat::Ascii => "format ascii 1.0\n",
        PlyFormat::Binary => "format binary_little_endian 1.0\n",
    });
    header.push_str("comment Stream point cloud\n");
    header.push_str(&format!("element vertex {n}\n"));
    for prop in &props {
        header.push_str(&format!("property {} {}\n", prop.ty().name(), prop.name()));
    }
    header.push_str("end_header\n");
    let mut out = header.into_bytes();
    match format {
        PlyFormat::Ascii => {
            use std::fmt::Write as _;
            for row in 0..n {
                for (slot, prop) in props.iter().enumerate() {
                    if slot > 0 {
                        out.push(b' ');
                    }
                    let text = match prop.ty() {
                        PlyType::UChar => {
                            let value = prop.value(cloud, row).round().clamp(0.0, 255.0) as u32;
                            value.to_string()
                        }
                        PlyType::Int => {
                            let value = prop.value(cloud, row).round() as i32;
                            value.to_string()
                        }
                        _ => {
                            let mut text = String::new();
                            let _ = write!(&mut text, "{}", prop.value(cloud, row) as f32);
                            text
                        }
                    };
                    out.extend_from_slice(text.as_bytes());
                }
                out.push(b'\n');
            }
        }
        PlyFormat::Binary => {
            for row in 0..n {
                for prop in &props {
                    let value = prop.value(cloud, row);
                    match prop.ty() {
                        PlyType::UChar => {
                            out.push(value.round().clamp(0.0, 255.0) as u8);
                        }
                        PlyType::Int => {
                            out.extend_from_slice(&(value.round() as i32).to_le_bytes());
                        }
                        _ => {
                            out.extend_from_slice(&(value as f32).to_le_bytes());
                        }
                    }
                }
            }
        }
    }
    Ok(out)
}

// ---- .pcf (Stream point cloud file) --------------------------------------------

/// Magic bytes of a Stream `.pcf` point cloud file.
pub const PCF_MAGIC: &[u8; 4] = b"SPCF";
/// Current `.pcf` version.
pub const PCF_VERSION: u32 = 1;

/// Write a point cloud as a `.pcf` file.
///
/// Layout (all integers and floats little-endian):
/// `SPCF` magic, `u32` version (1), `u32` point count, `u32` column count,
/// then one record per column: `u16` name length, UTF-8 name, `u8` kind
/// (0 float, 1 vector, 2 int, 3 string). The data section holds the point
/// positions (`f32 x, y, z` per point) followed by each column in order:
/// floats (`f32`), vectors (`f32 x, y, z`), ints (`i32`) and strings
/// (`u32` length plus UTF-8 bytes).
///
/// The columns are `Cd` (vector, when present), `N` (vector, when present),
/// `pscale` (float, when present), then float, vector, int and string
/// attribute columns in name order. Array and dictionary columns are not
/// stored; use a scene or `.bgeo` file to keep those.
pub fn write_pcf(cloud: &PointCloud) -> Result<Vec<u8>, String> {
    cloud.validate()?;
    let n = cloud.len();
    struct Column {
        name: String,
        kind: u8,
    }
    let mut columns: Vec<Column> = Vec::new();
    if cloud.colors.len() == n {
        columns.push(Column {
            name: "Cd".into(),
            kind: 1,
        });
    }
    if cloud.normals.len() == n {
        columns.push(Column {
            name: "N".into(),
            kind: 1,
        });
    }
    if cloud.pscale.len() == n {
        columns.push(Column {
            name: "pscale".into(),
            kind: 0,
        });
    }
    for name in cloud.attributes.floats.keys() {
        columns.push(Column {
            name: name.clone(),
            kind: 0,
        });
    }
    for name in cloud.attributes.vectors.keys() {
        columns.push(Column {
            name: name.clone(),
            kind: 1,
        });
    }
    for name in cloud.attributes.ints.keys() {
        columns.push(Column {
            name: name.clone(),
            kind: 2,
        });
    }
    for name in cloud.attributes.strings.keys() {
        columns.push(Column {
            name: name.clone(),
            kind: 3,
        });
    }
    if columns.len() > 4096 {
        return Err("PCF: too many columns".to_string());
    }
    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(PCF_MAGIC);
    out.extend_from_slice(&PCF_VERSION.to_le_bytes());
    out.extend_from_slice(&(n as u32).to_le_bytes());
    out.extend_from_slice(&(columns.len() as u32).to_le_bytes());
    for column in &columns {
        let name = column.name.as_bytes();
        if name.is_empty() || name.len() > 255 || !column.name.is_ascii() {
            return Err(format!(
                "PCF: column name {:?} must be 1 to 255 ASCII characters",
                column.name
            ));
        }
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name);
        out.push(column.kind);
    }
    for position in &cloud.positions {
        out.extend_from_slice(&position.x.to_le_bytes());
        out.extend_from_slice(&position.y.to_le_bytes());
        out.extend_from_slice(&position.z.to_le_bytes());
    }
    for column in &columns {
        match column.name.as_str() {
            "Cd" if column.kind == 1 => {
                for color in &cloud.colors {
                    out.extend_from_slice(&color.x.to_le_bytes());
                    out.extend_from_slice(&color.y.to_le_bytes());
                    out.extend_from_slice(&color.z.to_le_bytes());
                }
            }
            "N" if column.kind == 1 => {
                for normal in &cloud.normals {
                    out.extend_from_slice(&normal.x.to_le_bytes());
                    out.extend_from_slice(&normal.y.to_le_bytes());
                    out.extend_from_slice(&normal.z.to_le_bytes());
                }
            }
            "pscale" if column.kind == 0 => {
                for value in &cloud.pscale {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
            name => match column.kind {
                0 => {
                    for value in &cloud.attributes.floats[name] {
                        out.extend_from_slice(&value.to_le_bytes());
                    }
                }
                1 => {
                    for value in &cloud.attributes.vectors[name] {
                        out.extend_from_slice(&value.x.to_le_bytes());
                        out.extend_from_slice(&value.y.to_le_bytes());
                        out.extend_from_slice(&value.z.to_le_bytes());
                    }
                }
                2 => {
                    for value in &cloud.attributes.ints[name] {
                        out.extend_from_slice(&value.to_le_bytes());
                    }
                }
                _ => {
                    for value in &cloud.attributes.strings[name] {
                        let bytes = value.as_bytes();
                        if bytes.len() > 16 * 1024 * 1024 {
                            return Err("PCF: string value is too long".to_string());
                        }
                        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
                        out.extend_from_slice(bytes);
                    }
                }
            },
        }
    }
    Ok(out)
}

/// Read and validate a `.pcf` file.
pub fn read_pcf(bytes: &[u8]) -> Result<PointCloud, String> {
    if bytes.len() < 16 {
        return Err("PCF: file is too short".to_string());
    }
    if &bytes[0..4] != PCF_MAGIC {
        return Err("PCF: bad magic; expected a Stream point cloud file".to_string());
    }
    let u32_at = |offset: usize| -> u32 {
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    };
    let version = u32_at(4);
    if version != PCF_VERSION {
        return Err(format!(
            "PCF: version {version} is not supported (this build reads version {PCF_VERSION})"
        ));
    }
    let count = u32_at(8) as usize;
    let column_count = u32_at(12) as usize;
    if count > MAX_CLOUD_POINTS {
        return Err(format!(
            "PCF: {count} points; the limit is {MAX_CLOUD_POINTS}"
        ));
    }
    if column_count > 4096 {
        return Err(format!("PCF: {column_count} columns; the limit is 4096"));
    }
    let mut offset = 16usize;
    let mut columns: Vec<(String, u8)> = Vec::with_capacity(column_count);
    let mut names = std::collections::BTreeSet::new();
    for _ in 0..column_count {
        if offset + 2 > bytes.len() {
            return Err("PCF: truncated column table".to_string());
        }
        let len = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) as usize;
        offset += 2;
        if len == 0 || len > 255 || offset + len + 1 > bytes.len() {
            return Err("PCF: malformed column record".to_string());
        }
        let name = std::str::from_utf8(&bytes[offset..offset + len])
            .map_err(|_| "PCF: a column name is not valid UTF-8".to_string())?
            .to_string();
        offset += len;
        let kind = bytes[offset];
        offset += 1;
        if kind > 3 {
            return Err(format!("PCF: column {name:?} has unknown kind {kind}"));
        }
        if !name.is_ascii() || name.trim().is_empty() {
            return Err(format!("PCF: invalid column name {name:?}"));
        }
        if !names.insert(name.clone()) {
            return Err(format!("PCF: column {name:?} appears twice"));
        }
        match name.as_str() {
            "Cd" | "N" if kind != 1 => {
                return Err(format!("PCF: column {name:?} must be a vector"));
            }
            "pscale" if kind != 0 => {
                return Err("PCF: column \"pscale\" must be a float".to_string());
            }
            _ => {}
        }
        columns.push((name, kind));
    }
    let positions_bytes = count
        .checked_mul(12)
        .ok_or_else(|| "PCF: point count overflow".to_string())?;
    if offset + positions_bytes > bytes.len() {
        return Err(format!(
            "PCF: truncated point data; expected {positions_bytes} position bytes"
        ));
    }
    let mut cloud = PointCloud::new();
    cloud.positions.reserve(count);
    for _ in 0..count {
        let x = f32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ]);
        let y = f32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]);
        let z = f32::from_le_bytes([
            bytes[offset + 8],
            bytes[offset + 9],
            bytes[offset + 10],
            bytes[offset + 11],
        ]);
        offset += 12;
        let position = Vec3::new(x, y, z);
        if !position.is_finite() {
            return Err("PCF: a point position is not finite".to_string());
        }
        cloud.positions.push(position);
    }
    for (name, kind) in &columns {
        let scalar_values =
            |bytes: &[u8], offset: &mut usize, stride: usize| -> Result<Vec<f32>, String> {
                let total = count
                    .checked_mul(stride)
                    .and_then(|n| n.checked_mul(4))
                    .ok_or_else(|| "PCF: column size overflow".to_string())?;
                if *offset + total > bytes.len() {
                    return Err(format!("PCF: truncated column {name:?}"));
                }
                let mut out = Vec::with_capacity(count * stride);
                for _ in 0..count * stride {
                    let value = f32::from_le_bytes([
                        bytes[*offset],
                        bytes[*offset + 1],
                        bytes[*offset + 2],
                        bytes[*offset + 3],
                    ]);
                    *offset += 4;
                    if !value.is_finite() {
                        return Err(format!("PCF: column {name:?} has a non-finite value"));
                    }
                    out.push(value);
                }
                Ok(out)
            };
        match *kind {
            0 => {
                let values = scalar_values(bytes, &mut offset, 1)?;
                if name == "pscale" {
                    cloud.pscale = values;
                } else {
                    cloud.attributes.floats.insert(name.clone(), values);
                }
            }
            1 => {
                let values = scalar_values(bytes, &mut offset, 3)?;
                let mut column = Vec::with_capacity(count);
                for chunk in values.chunks_exact(3) {
                    column.push(Vec3::new(chunk[0], chunk[1], chunk[2]));
                }
                match name.as_str() {
                    "Cd" => cloud.colors = column,
                    "N" => cloud.normals = column,
                    _ => {
                        cloud.attributes.vectors.insert(name.clone(), column);
                    }
                }
            }
            2 => {
                let total = count
                    .checked_mul(4)
                    .ok_or_else(|| "PCF: column size overflow".to_string())?;
                if offset + total > bytes.len() {
                    return Err(format!("PCF: truncated column {name:?}"));
                }
                let mut column = Vec::with_capacity(count);
                for _ in 0..count {
                    column.push(i32::from_le_bytes([
                        bytes[offset],
                        bytes[offset + 1],
                        bytes[offset + 2],
                        bytes[offset + 3],
                    ]));
                    offset += 4;
                }
                cloud.attributes.ints.insert(name.clone(), column);
            }
            _ => {
                let mut column = Vec::with_capacity(count);
                for _ in 0..count {
                    if offset + 4 > bytes.len() {
                        return Err(format!("PCF: truncated string column {name:?}"));
                    }
                    let len = u32::from_le_bytes([
                        bytes[offset],
                        bytes[offset + 1],
                        bytes[offset + 2],
                        bytes[offset + 3],
                    ]) as usize;
                    offset += 4;
                    if len > 16 * 1024 * 1024 || offset + len > bytes.len() {
                        return Err(format!("PCF: truncated string column {name:?}"));
                    }
                    let value = std::str::from_utf8(&bytes[offset..offset + len])
                        .map_err(|_| format!("PCF: string column {name:?} is not valid UTF-8"))?
                        .to_string();
                    offset += len;
                    column.push(value);
                }
                cloud.attributes.strings.insert(name.clone(), column);
            }
        }
    }
    if offset != bytes.len() {
        return Err(format!(
            "PCF: {} trailing bytes after the last column",
            bytes.len() - offset
        ));
    }
    cloud.validate()?;
    Ok(cloud)
}

// ---- SOP operators -------------------------------------------------------------

fn set_detail(geometry: &mut Geometry, name: &str, value: f32) {
    geometry
        .detail_attributes
        .floats
        .insert(name.to_string(), vec![value]);
}

/// The **Point Cloud** SOP. With no input it generates Count points in a
/// Sphere, Box or Grid, sized by Point size and coloured by Uniform, Height or
/// Random. With an input it converts the input geometry's points, colours,
/// sizes and attributes into a point cloud, keeping at most Count points
/// (selected deterministically from Seed).
pub fn eval_point_cloud(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let count = p.iv(PC_COUNT).clamp(1, MAX_CLOUD_POINTS as i32) as usize;
    let seed = p.iv(PC_SEED).max(0) as u32;
    let size = p.f(PC_SIZE).clamp(0.0001, 5.0);
    let colour_mode = p.ev(PC_COLOUR);
    if let Some(input) = inputs.first().copied().flatten() {
        if input.positions.is_empty() {
            crate::cook::report_current("Point Cloud: the input geometry has no points.");
            return Geometry::new();
        }
        let mut cloud = PointCloud::from_geometry(input);
        if cloud.len() > count {
            let mut order: Vec<usize> = (0..cloud.len()).collect();
            order.sort_by(|a, b| {
                hash01(seed, *a as u32)
                    .total_cmp(&hash01(seed, *b as u32))
                    .then(a.cmp(b))
            });
            order.truncate(count);
            order.sort_unstable();
            cloud = cloud.keep_indices(&order);
        }
        let points = cloud.len() as f32;
        let mut out = cloud.to_geometry();
        set_detail(&mut out, "pc_points", points);
        set_detail(&mut out, "pc_generated", 0.0);
        return out;
    }
    let radius = p.f(PC_RADIUS).clamp(0.001, 100.0);
    let shape = p.ev(PC_SHAPE);
    let mut rng = Rng::new(seed as u64);
    let mut positions: Vec<Vec3> = Vec::with_capacity(count);
    match shape {
        1 => {
            for _ in 0..count {
                positions.push(Vec3::new(
                    rng.range(-radius, radius),
                    rng.range(-radius, radius),
                    rng.range(-radius, radius),
                ));
            }
        }
        2 => {
            let side = ((count as f64).cbrt().round() as usize).clamp(1, 100);
            let cell = |i: usize| -> f32 { ((i as f32 + 0.5) / side as f32 * 2.0 - 1.0) * radius };
            for z in 0..side {
                for y in 0..side {
                    for x in 0..side {
                        positions.push(Vec3::new(cell(x), cell(y), cell(z)));
                    }
                }
            }
        }
        _ => {
            for _ in 0..count {
                let r = radius * rng.unit().cbrt();
                let z = rng.range(-1.0, 1.0);
                let phi = rng.range(0.0, std::f32::consts::TAU);
                let s = (1.0 - z * z).max(0.0).sqrt();
                positions.push(Vec3::new(r * s * phi.cos(), r * z, r * s * phi.sin()));
            }
        }
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for position in &positions {
        min_y = min_y.min(position.y);
        max_y = max_y.max(position.y);
    }
    let span = (max_y - min_y).max(1e-6);
    let mut cloud = PointCloud::new();
    for position in &positions {
        let t = (position.y - min_y) / span;
        let color = match colour_mode {
            1 => ramp(t),
            2 => ramp(rng.unit()),
            _ => DEFAULT_COLOUR,
        };
        cloud.add_point(*position, color, size);
    }
    let points = cloud.len() as f32;
    let mut out = cloud.to_geometry();
    detail_set_shape(&mut out, shape);
    set_detail(&mut out, "pc_points", points);
    set_detail(&mut out, "pc_generated", points);
    out
}

fn detail_set_shape(geometry: &mut Geometry, shape: usize) {
    let label = SHAPES.get(shape).copied().unwrap_or("Sphere");
    geometry
        .detail_attributes
        .strings
        .insert("pc_shape".to_string(), vec![label.to_string()]);
}

fn color_of(input: &Geometry, index: usize) -> Vec3 {
    input.colors.get(index).copied().unwrap_or(DEFAULT_COLOUR)
}

fn normal_of(input: &Geometry, index: usize) -> Vec3 {
    input.normals.get(index).copied().unwrap_or(Vec3::Y)
}

/// The **Point Cloud Scatter** SOP: scatter Count points over the input
/// polygon surface, area-weighted and seeded. Each point gets the surface
/// normal (`N`), Point size and a colour from the surface, by height or random.
pub fn eval_point_cloud_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(input) = inputs.first().copied().flatten() else {
        crate::cook::report_current("Point Cloud Scatter: input 1 (the surface) is not connected.");
        return Geometry::new();
    };
    let tris = input.tri_count();
    if tris == 0 || input.positions.is_empty() {
        crate::cook::report_current("Point Cloud Scatter: the input surface has no polygons.");
        return Geometry::new();
    }
    let count = p.iv(PCS_COUNT).clamp(1, 500_000) as usize;
    let seed = p.iv(PCS_SEED).max(0) as u32;
    let size = p.f(PCS_SIZE).clamp(0.0001, 5.0);
    let colour_mode = p.ev(PCS_COLOUR);
    let point_count = input.positions.len();
    let valid_tri =
        |tri: &[u32]| -> bool { tri.iter().all(|index| (*index as usize) < point_count) };
    let mut cdf = Vec::with_capacity(tris);
    let mut total = 0.0f32;
    for tri in input.indices.chunks_exact(3) {
        if !valid_tri(tri) {
            cdf.push(total);
            continue;
        }
        let a = input.positions[tri[0] as usize];
        let b = input.positions[tri[1] as usize];
        let c = input.positions[tri[2] as usize];
        total += (b - a).cross(c - a).length() * 0.5;
        cdf.push(total);
    }
    if total <= 1e-9 {
        crate::cook::report_current("Point Cloud Scatter: the input surface has zero area.");
        return Geometry::new();
    }
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for position in &input.positions {
        min_y = min_y.min(position.y);
        max_y = max_y.max(position.y);
    }
    let span = (max_y - min_y).max(1e-6);
    let mut rng = Rng::new(seed as u64);
    let mut cloud = PointCloud::new();
    for _ in 0..count {
        let target = rng.unit() * total;
        let index = cdf.partition_point(|value| *value < target).min(tris - 1);
        let tri = &input.indices[index * 3..index * 3 + 3];
        if !valid_tri(tri) {
            continue;
        }
        let a = input.positions[tri[0] as usize];
        let b = input.positions[tri[1] as usize];
        let c = input.positions[tri[2] as usize];
        let r = rng.unit().sqrt();
        let s = rng.unit();
        let w0 = 1.0 - r;
        let w1 = r * (1.0 - s);
        let w2 = r * s;
        let position = a * w0 + b * w1 + c * w2;
        let face = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let normal = (normal_of(input, tri[0] as usize) * w0
            + normal_of(input, tri[1] as usize) * w1
            + normal_of(input, tri[2] as usize) * w2)
            .normalize_or(face);
        let height = ramp((position.y - min_y) / span);
        let color = match colour_mode {
            0 => {
                if input.colors.len() == point_count {
                    color_of(input, tri[0] as usize) * w0
                        + color_of(input, tri[1] as usize) * w1
                        + color_of(input, tri[2] as usize) * w2
                } else {
                    height
                }
            }
            1 => height,
            _ => ramp(rng.unit()),
        };
        cloud.add_point(position, color, size);
        let last = cloud.len() - 1;
        cloud.normals[last] = normal;
    }
    let points = cloud.len() as f32;
    let mut out = cloud.to_geometry();
    set_detail(&mut out, "pc_points", points);
    set_detail(&mut out, "pc_surface_area", total);
    out
}

/// The **Point Cloud Filter** SOP: thin the input cloud by a seeded uniform
/// Density keep fraction and keep only points whose neighbour count within
/// Radius lies between Min neighbours and Max neighbours (0 turns a bound off).
pub fn eval_point_cloud_filter(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(input) = inputs.first().copied().flatten() else {
        crate::cook::report_current(
            "Point Cloud Filter: input 1 (the point cloud) is not connected.",
        );
        return Geometry::new();
    };
    let cloud = PointCloud::from_geometry(input);
    if cloud.is_empty() {
        crate::cook::report_current("Point Cloud Filter: the input has no points.");
        return Geometry::new();
    }
    let density = p.f(PCF_DENSITY).clamp(0.0, 1.0);
    let radius = p.f(PCF_RADIUS).max(0.0);
    let min_neighbours = p.iv(PCF_MIN_NEIGHBOURS).max(0) as usize;
    let max_neighbours = p.iv(PCF_MAX_NEIGHBOURS).max(0) as usize;
    let seed = p.iv(PCF_SEED).max(0) as u32;
    let check_radius = radius > 0.0 && (min_neighbours > 0 || max_neighbours > 0);
    let index = if check_radius {
        Some(SpatialIndex::build(&cloud.positions))
    } else {
        None
    };
    let mut kept: Vec<usize> = Vec::with_capacity(cloud.len());
    for i in 0..cloud.len() {
        if density < 1.0 && hash01(seed, i as u32) >= density {
            continue;
        }
        if let Some(index) = &index {
            let within = index.count_within(&cloud.positions, cloud.positions[i], radius);
            let neighbours = within.saturating_sub(1);
            if neighbours < min_neighbours {
                continue;
            }
            if max_neighbours > 0 && neighbours > max_neighbours {
                continue;
            }
        }
        kept.push(i);
    }
    let out_cloud = cloud.keep_indices(&kept);
    let input_points = cloud.len() as f32;
    let kept_points = out_cloud.len() as f32;
    let mut out = out_cloud.to_geometry();
    set_detail(&mut out, "pc_input_points", input_points);
    set_detail(&mut out, "pc_kept_points", kept_points);
    set_detail(&mut out, "pc_removed_points", input_points - kept_points);
    set_detail(&mut out, "pc_radius", radius);
    set_detail(&mut out, "pc_density", density);
    out
}

/// The **Point Cloud Merge** SOP: combine Inputs point clouds (2 to 8) into
/// one. Columns are the union of every input's float, int, vector and string
/// columns; missing values become zero or the empty string.
pub fn eval_point_cloud_merge(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let count = p.iv(PCM_INPUTS).clamp(2, 8) as usize;
    let mut clouds = Vec::new();
    let mut connected = 0usize;
    for slot in 0..count {
        if let Some(input) = inputs.get(slot).copied().flatten() {
            connected += 1;
            if !input.positions.is_empty() {
                clouds.push(PointCloud::from_geometry(input));
            }
        }
    }
    if connected == 0 {
        crate::cook::report_current("Point Cloud Merge: no input is connected.");
        return Geometry::new();
    }
    let cloud = PointCloud::merge(&clouds);
    let points = cloud.len() as f32;
    let mut out = cloud.to_geometry();
    set_detail(&mut out, "pc_merged_points", points);
    set_detail(&mut out, "pc_inputs", connected as f32);
    out
}

/// The **Point Cloud to Points** SOP: turn the cloud payload into ordinary
/// point geometry. `Add ID` writes a 0-based `id` integer column; clouds of up
/// to 20,000 points also get one `point` topology primitive per point, so HOM
/// and the spreadsheet report the points as primitives too.
pub fn eval_point_cloud_to_points(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(input) = inputs.first().copied().flatten() else {
        crate::cook::report_current(
            "Point Cloud to Points: input 1 (the point cloud) is not connected.",
        );
        return Geometry::new();
    };
    let cloud = PointCloud::from_geometry(input);
    let points = cloud.len() as f32;
    let mut out = cloud.to_geometry();
    out.pointcloud = None;
    if p.bv(PCP_ADD_ID) {
        let ids: Vec<i32> = (0..cloud.len() as i32).collect();
        out.attributes.ints.insert("id".to_string(), ids);
    }
    if cloud.len() <= 20_000 {
        out.topology = Some(crate::geometry::Topology {
            prims: (0..cloud.len())
                .map(|index| crate::geometry::TopologyPrim {
                    kind: "point".to_string(),
                    points: vec![index as u32],
                    triangles: Vec::new(),
                })
                .collect(),
        });
    }
    set_detail(&mut out, "pc_points", points);
    out
}

fn write_transfer_column(
    out: &mut Geometry,
    cloud: &PointCloud,
    column: &Column,
    plans: &[Sample],
    count: usize,
) {
    match column {
        Column::Colour => {
            if out.colors.len() < count {
                out.colors.resize(count, Vec3::ONE);
            }
            for (row, plan) in plans.iter().enumerate() {
                if row < out.colors.len()
                    && let Some(value) = sample_vector(cloud, column, plan)
                {
                    out.colors[row] = value;
                }
            }
        }
        Column::Normal => {
            if out.normals.len() < count {
                out.normals.resize(count, Vec3::Y);
            }
            for (row, plan) in plans.iter().enumerate() {
                if row < out.normals.len()
                    && let Some(value) = sample_vector(cloud, column, plan)
                {
                    out.normals[row] = value.normalize_or(Vec3::Y);
                }
            }
        }
        Column::Pscale => {
            out.pscale.resize(count, 0.05);
            for (row, plan) in plans.iter().enumerate() {
                if let Some(value) = sample_float(cloud, column, plan) {
                    out.pscale[row] = value.max(0.0);
                }
            }
        }
        Column::Float(name) => {
            let column_vec = out
                .attributes
                .floats
                .entry(name.clone())
                .or_insert_with(|| vec![0.0; count]);
            column_vec.resize(count, 0.0);
            for (row, plan) in plans.iter().enumerate() {
                if let Some(value) = sample_float(cloud, column, plan) {
                    column_vec[row] = value;
                }
            }
        }
        Column::Vector(name) => {
            let column_vec = out
                .attributes
                .vectors
                .entry(name.clone())
                .or_insert_with(|| vec![Vec3::ZERO; count]);
            column_vec.resize(count, Vec3::ZERO);
            for (row, plan) in plans.iter().enumerate() {
                if let Some(value) = sample_vector(cloud, column, plan) {
                    column_vec[row] = value;
                }
            }
        }
        Column::Int(name) => {
            let column_vec = out
                .attributes
                .ints
                .entry(name.clone())
                .or_insert_with(|| vec![0; count]);
            column_vec.resize(count, 0);
            for (row, plan) in plans.iter().enumerate() {
                if let Some(value) = sample_int(cloud, column, plan) {
                    column_vec[row] = value;
                }
            }
        }
        Column::String(name) => {
            let column_vec = out
                .attributes
                .strings
                .entry(name.clone())
                .or_insert_with(|| vec![String::new(); count]);
            column_vec.resize(count, String::new());
            for (row, plan) in plans.iter().enumerate() {
                if let Some(value) = sample_string(cloud, column, plan) {
                    column_vec[row] = value;
                }
            }
        }
    }
}

/// The **Attribute from Point Cloud** SOP: for every point of input 1, sample
/// the named columns of the point cloud on input 2 by nearest point or by a
/// falloff-weighted average of the points within Radius (up to Max points).
/// An empty list or `*` transfers every column.
pub fn eval_attribute_from_point_cloud(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(target) = inputs.first().copied().flatten() else {
        crate::cook::report_current(
            "Attribute from Point Cloud: input 1 (the target geometry) is not connected.",
        );
        return Geometry::new();
    };
    let Some(source) = inputs.get(1).copied().flatten() else {
        crate::cook::report_current(
            "Attribute from Point Cloud: input 2 (the source point cloud) is not connected.",
        );
        return target.clone();
    };
    let cloud = PointCloud::from_geometry(source);
    if cloud.is_empty() {
        crate::cook::report_current(
            "Attribute from Point Cloud: the source point cloud has no points.",
        );
        return target.clone();
    }
    let weighted = p.ev(AFPC_TRANSFER) == 1;
    let radius = p.f(AFPC_RADIUS).max(0.0001);
    let falloff = p.f(AFPC_FALLOFF).clamp(0.05, 16.0);
    let max_points = p.iv(AFPC_MAX_POINTS).clamp(1, 256) as usize;
    let requested = p.string(AFPC_ATTRIBUTES);
    let available = transferable_columns(&cloud);
    let mut columns: Vec<Column> = Vec::new();
    let text = requested.trim();
    let tokens: Vec<&str> = text
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|token| !token.is_empty())
        .collect();
    if tokens.is_empty() || tokens.iter().any(|token| *token == "*") {
        columns = available;
    } else {
        for token in tokens {
            match find_column(&cloud, token) {
                Some(column) => {
                    if !columns.contains(&column) {
                        columns.push(column);
                    }
                }
                None => crate::cook::report_current(format!(
                    "Attribute from Point Cloud: the source point cloud has no attribute {token:?}."
                )),
            }
        }
    }
    if columns.is_empty() {
        return target.clone();
    }
    let count = target.positions.len();
    let plans = plan_samples(
        &cloud,
        &target.positions,
        weighted,
        radius,
        falloff,
        max_points,
    );
    let mut out = target.clone();
    for column in &columns {
        write_transfer_column(&mut out, &cloud, column, &plans, count);
    }
    let written = plans
        .iter()
        .filter(|plan| !matches!(plan, Sample::None))
        .count() as f32;
    let target_points = count as f32;
    let source_points = cloud.len() as f32;
    let attribute_count = columns.len() as f32;
    if out.pointcloud.is_some() {
        out.pointcloud = Some(PointCloud::from_geometry(&out));
    }
    set_detail(&mut out, "afpc_target_points", target_points);
    set_detail(&mut out, "afpc_source_points", source_points);
    set_detail(&mut out, "afpc_written", written);
    set_detail(&mut out, "afpc_attributes", attribute_count);
    out
}

/// True for the node kinds implemented by this module.
pub fn handles(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::PointCloud
            | NodeKind::PointCloudSurface
            | NodeKind::PointCloudFilter
            | NodeKind::PointCloudMerge
            | NodeKind::PointCloudToPoints
            | NodeKind::AttributeFromPointCloud
    )
}

// ==== continuation ====
#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Value;

    fn detail(geometry: &Geometry, name: &str) -> f32 {
        geometry
            .detail_attributes
            .floats
            .get(name)
            .and_then(|values| values.first().copied())
            .unwrap_or(0.0)
    }

    fn sample_cloud() -> PointCloud {
        let mut cloud = PointCloud::new();
        cloud.add_point(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 0.1);
        cloud.add_point(Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 1.0);
        cloud.add_point(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 0.2);
        cloud.add_point(Vec3::new(2.0, 0.0, 0.0), Vec3::new(1.0, 1.0, 0.0), 0.1);
        cloud.add_point(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.25, 0.5, 0.75), 0.3);
        cloud
            .attributes
            .floats
            .insert("heat".to_string(), vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        cloud
            .attributes
            .ints
            .insert("seg".to_string(), vec![10, 11, 12, 13, 14]);
        cloud.attributes.strings.insert(
            "label".to_string(),
            ["a", "b", "c", "d", "e"]
                .into_iter()
                .map(String::from)
                .collect(),
        );
        cloud.attributes.vectors.insert(
            "rest".to_string(),
            vec![
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(0.0, 0.0, 3.0),
                Vec3::new(0.5, 0.5, 0.5),
                Vec3::new(-1.0, -2.0, -3.0),
            ],
        );
        cloud
    }

    #[test]
    fn point_cloud_columns_validate_filter_and_merge() {
        let cloud = sample_cloud();
        assert_eq!(cloud.len(), 5);
        cloud.validate().expect("valid cloud");
        assert_eq!(cloud.size_at(1), 1.0);
        assert_eq!(cloud.size_at(9), 0.05);
        assert_eq!(cloud.color_at(1), Vec3::new(0.0, 1.0, 0.0));
        assert_eq!(cloud.bounds().min, Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(cloud.bounds().max, Vec3::new(2.0, 1.0, 0.0));

        // A `psize` float column takes precedence over `pscale`.
        let mut sized = cloud.clone();
        sized
            .attributes
            .floats
            .insert("psize".to_string(), vec![0.4, 0.4, 0.4, 0.4, 0.4]);
        assert_eq!(sized.size_at(0), 0.4);
        sized.validate().expect("psize is a normal float column");

        // A wrong column length and a non-finite position are rejected.
        let mut broken = cloud.clone();
        broken
            .attributes
            .floats
            .insert("bad".to_string(), vec![1.0, 2.0]);
        let error = broken.validate().expect_err("short column");
        assert!(
            error.contains("\"bad\"") && error.contains("5 points"),
            "{error}"
        );
        let mut infinite = cloud.clone();
        infinite.positions[2].x = f32::NAN;
        assert!(infinite.validate().unwrap_err().contains("non-finite"));

        // Filtering keeps every column in step; merging takes the column union.
        let kept = cloud.keep_indices(&[4, 1]);
        assert_eq!(
            kept.positions,
            vec![Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.5, 0.0, 0.0)]
        );
        assert_eq!(
            kept.colors,
            vec![Vec3::new(0.25, 0.5, 0.75), Vec3::new(0.0, 1.0, 0.0)]
        );
        assert_eq!(kept.attributes.floats["heat"], vec![5.0, 2.0]);
        assert_eq!(kept.attributes.ints["seg"], vec![14, 11]);
        assert_eq!(
            kept.attributes.strings["label"],
            vec!["e".to_string(), "b".to_string()]
        );
        assert_eq!(
            kept.attributes.vectors["rest"][0],
            Vec3::new(-1.0, -2.0, -3.0)
        );
        kept.validate().expect("filtered cloud");

        let mut other = PointCloud::new();
        other.add_point(Vec3::new(9.0, 9.0, 9.0), Vec3::ONE, 0.2);
        other
            .attributes
            .floats
            .insert("weight".to_string(), vec![7.0]);
        let merged = PointCloud::merge(&[cloud.clone(), other]);
        assert_eq!(merged.len(), 6);
        assert_eq!(
            merged.attributes.floats["heat"],
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 0.0]
        );
        assert_eq!(
            merged.attributes.floats["weight"],
            vec![0.0, 0.0, 0.0, 0.0, 0.0, 7.0]
        );
        assert_eq!(merged.attributes.strings["label"].len(), 6);
        assert_eq!(merged.attributes.strings["label"][5], "");
        assert_eq!(merged.colors.len(), 6);
        merged.validate().expect("merged cloud");

        // Geometry conversion keeps the cloud payload and the point streams.
        let geometry = cloud.to_geometry();
        assert!(geometry.indices.is_empty());
        assert_eq!(geometry.point_count(), 5);
        assert_eq!(geometry.pscale, vec![0.1, 1.0, 0.2, 0.1, 0.3]);
        assert_eq!(geometry.pointcloud.as_ref().map(PointCloud::len), Some(5));
        let round = PointCloud::from_geometry(&geometry);
        assert_eq!(round.positions, cloud.positions);
        assert_eq!(
            round.attributes.floats["heat"],
            cloud.attributes.floats["heat"]
        );
        assert_eq!(
            round.attributes.vectors["rest"],
            cloud.attributes.vectors["rest"]
        );
        assert_eq!(
            round.attributes.strings["label"],
            cloud.attributes.strings["label"]
        );
    }

    #[test]
    fn spatial_queries_return_nearest_k_radius_count_and_average() {
        let positions = sample_cloud().positions;
        let index = SpatialIndex::build(&positions);
        assert_eq!(index.len(), 5);
        let (first, first_distance) = index
            .nearest(&positions, Vec3::new(0.1, 0.0, 0.0))
            .expect("nearest");
        assert_eq!(first, 0);
        assert!((first_distance - 0.1).abs() < 1e-6);
        let (second, second_distance) = index
            .nearest(&positions, Vec3::new(0.9, 0.0, 0.0))
            .expect("nearest");
        assert_eq!(second, 2);
        assert!((second_distance - 0.1).abs() < 1e-6);
        assert_eq!(
            index
                .nearest(&positions, Vec3::new(5.0, 5.0, 5.0))
                .map(|(i, _)| i),
            Some(3)
        );

        let k = index.k_nearest(&positions, Vec3::new(0.9, 0.0, 0.0), 3);
        assert_eq!(k.iter().map(|(i, _)| *i).collect::<Vec<_>>(), vec![2, 1, 0]);
        assert!((k[0].1 - 0.1).abs() < 1e-6);
        assert_eq!(index.k_nearest(&positions, Vec3::ZERO, 0).len(), 0);
        assert_eq!(index.k_nearest(&positions, Vec3::ZERO, 99).len(), 5);

        let radius = index.radius(&positions, Vec3::ZERO, 1.01);
        assert_eq!(
            radius.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
            vec![0, 1, 2, 4]
        );
        assert_eq!(index.count_within(&positions, Vec3::ZERO, 1.01), 4);
        assert!(index.radius(&positions, Vec3::ZERO, 0.0).is_empty());
        assert!(index.radius(&positions, Vec3::ZERO, f32::NAN).is_empty());
        assert_eq!(index.count_within(&positions, Vec3::ZERO, 0.4), 1);

        let average = index
            .average_position(&positions, Vec3::ZERO, 1.01)
            .expect("average in radius");
        assert!((average - Vec3::new(0.375, 0.25, 0.0)).length() < 1e-5);
        assert_eq!(
            index.average_position(&positions, Vec3::new(9.0, 0.0, 0.0), 0.5),
            None
        );

        let empty = SpatialIndex::build(&[]);
        assert!(empty.is_empty());
        assert_eq!(empty.nearest(&[], Vec3::ZERO), None);
        assert!(empty.k_nearest(&[], Vec3::ZERO, 4).is_empty());
        assert!(empty.radius(&[], Vec3::ZERO, 1.0).is_empty());
        assert_eq!(empty.average_position(&[], Vec3::ZERO, 1.0), None);
    }

    #[test]
    fn spatial_index_handles_one_million_points() {
        // A 100 x 100 x 100 lattice: 1,000,000 points, no topology.
        let side = 100usize;
        let mut positions = Vec::with_capacity(side * side * side);
        for z in 0..side {
            for y in 0..side {
                for x in 0..side {
                    positions.push(Vec3::new(x as f32, y as f32, z as f32));
                }
            }
        }
        let cloud = PointCloud {
            positions,
            ..PointCloud::default()
        };
        assert_eq!(cloud.len(), 1_000_000);
        cloud
            .validate()
            .expect("one million points is the supported limit");

        let index = SpatialIndex::build(&cloud.positions);
        assert_eq!(index.len(), 1_000_000);

        let target = Vec3::new(10.2, 20.7, 30.4);
        let (nearest, distance) = index.nearest(&cloud.positions, target).expect("nearest");
        assert_eq!(cloud.positions[nearest], Vec3::new(10.0, 21.0, 30.0));
        assert!((distance - 0.29f32.sqrt()).abs() < 1e-5);

        let center = Vec3::new(50.0, 50.0, 50.0);
        let k = index.k_nearest(&cloud.positions, center, 8);
        assert_eq!(k.len(), 8);
        assert_eq!(cloud.positions[k[0].0], center);
        assert_eq!(k[0].1, 0.0);
        assert!(k.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        for (point, distance) in &k {
            assert!(((cloud.positions[*point] - center).length() - distance).abs() < 1e-4);
        }

        // Self plus the six axis neighbours sit inside 1.01 of a lattice point.
        let within = index.radius(&cloud.positions, center, 1.01);
        assert_eq!(within.len(), 7, "self and six axis neighbours");
        assert_eq!(index.count_within(&cloud.positions, center, 1.01), 7);
        assert_eq!(
            index.average_position(&cloud.positions, center, 1.01),
            Some(center)
        );

        // A query in the corner only finds the three axis neighbours there.
        assert_eq!(index.count_within(&cloud.positions, Vec3::ZERO, 1.01), 4);
        let corner = index
            .average_position(&cloud.positions, Vec3::ZERO, 1.01)
            .expect("corner average");
        assert!((corner - Vec3::new(0.25, 0.25, 0.25)).length() < 1e-5);

        // Radius search past a million points still returns none for a gap.
        assert!(
            index
                .radius(&cloud.positions, Vec3::new(-5.0, -5.0, -5.0), 0.5)
                .is_empty()
        );
        // One point past the supported limit is rejected.
        let mut too_many = cloud;
        too_many.positions.push(Vec3::ZERO);
        assert!(too_many.validate().unwrap_err().contains("limit"));
    }

    #[test]
    fn ply_ascii_and_binary_round_trip_keep_every_column() {
        let cloud = sample_cloud();
        for (format, name) in [(PlyFormat::Ascii, "ascii"), (PlyFormat::Binary, "binary")] {
            let bytes = write_ply(&cloud, format).expect("write ply");
            assert!(bytes.starts_with(b"ply\n"), "{name}: PLY magic");
            let text = String::from_utf8_lossy(&bytes[..bytes.len().min(600)]);
            assert!(text.contains("element vertex 5"), "{name}: vertex count");
            assert!(text.contains("property float x"), "{name}: x property");
            let read = read_ply(&bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(read.len(), 5, "{name}: point count");
            for (a, b) in read.positions.iter().zip(&cloud.positions) {
                assert!((*a - *b).length() < 1e-5, "{name}: position {a:?} vs {b:?}");
            }
            for (a, b) in read.colors.iter().zip(&cloud.colors) {
                assert!(
                    (*a - *b).length() < 2.0 / 255.0,
                    "{name}: colour {a:?} vs {b:?}"
                );
            }
            for (a, b) in read.normals.iter().zip(&cloud.normals) {
                assert!((*a - *b).length() < 1e-4, "{name}: normal {a:?} vs {b:?}");
            }
            for (a, b) in read.pscale.iter().zip(&cloud.pscale) {
                assert!((a - b).abs() < 1e-5, "{name}: pscale {a} vs {b}");
            }
            assert_eq!(
                read.attributes.floats["heat"],
                cloud.attributes.floats["heat"]
            );
            assert_eq!(read.attributes.ints["seg"], cloud.attributes.ints["seg"]);
            assert_eq!(
                read.attributes.vectors["rest"],
                cloud.attributes.vectors["rest"]
            );
            assert!(
                !read.attributes.strings.contains_key("label"),
                "{name}: strings have no PLY form"
            );
            read.validate().expect("round-tripped cloud validates");
        }
    }

    #[test]
    fn ply_reads_a_standard_ascii_file_and_rejects_broken_ones() {
        let text = b"ply\nformat ascii 1.0\ncomment made by another tool\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nproperty uchar red\nproperty uchar green\nproperty uchar blue\nproperty float intensity\nproperty float nx\nproperty float ny\nproperty float nz\nend_header\n0 0 0 255 0 0 1.5 0 0 1\n1 2 3 0 128 255 2.5 0 1 0\n-1 0.5 2 10 20 30 3.5 1 0 0\n";
        let cloud = read_ply(text).expect("read external ply");
        assert_eq!(cloud.len(), 3);
        assert_eq!(cloud.positions[1], Vec3::new(1.0, 2.0, 3.0));
        assert!((cloud.colors[0] - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-6);
        assert!((cloud.colors[1].y - 128.0 / 255.0).abs() < 1e-3);
        assert_eq!(cloud.attributes.floats["intensity"], vec![1.5, 2.5, 3.5]);
        assert!((cloud.normals[1] - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6);
        cloud.validate().expect("external ply validates");

        // A mesh file with a face element still gives its vertices as a cloud.
        let mesh = b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n";
        let cloud = read_ply(mesh).expect("mesh ply vertices");
        assert_eq!(cloud.len(), 3);
        assert_eq!(cloud.positions[2], Vec3::new(0.0, 1.0, 0.0));

        // Broken files report readable errors instead of panicking.
        assert!(read_ply(b"not a ply file").unwrap_err().contains("PLY"));
        assert!(
            read_ply(b"ply\nformat ascii 1.0\n")
                .unwrap_err()
                .contains("end_header")
        );
        assert!(
            read_ply(
                b"ply\nformat ascii 1.0\nelement vertex 2\nproperty float x\nend_header\n0\n1\n"
            )
            .unwrap_err()
            .contains("z")
        );
        assert!(
            read_ply(b"ply\nformat ascii 1.0\nelement vertex 2\nproperty float x\nproperty float y\nproperty float z\nend_header\n0 1 2\n")
                .is_err()
        );
        let list_vertex = b"ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nproperty float y\nproperty float z\nproperty list uchar int extra\nend_header\n0 1 2 0\n";
        assert!(read_ply(list_vertex).unwrap_err().contains("list"));

        // The importer accepts a point-cloud PLY with no triangles.
        let bytes = write_ply(&sample_cloud(), PlyFormat::Binary).expect("write ply");
        let geometry =
            crate::import::load(&bytes, crate::import::Format::Ply, None).expect("import ply");
        assert_eq!(geometry.point_count(), 5);
        assert_eq!(geometry.tri_count(), 0);
        assert!(geometry.pointcloud.is_some());
        assert!(
            crate::import::load(b"ply\nformat ascii 1.0\n", crate::import::Format::Ply, None)
                .is_err()
        );
    }

    #[test]
    fn pcf_round_trip_keeps_columns_and_rejects_broken_files() {
        let cloud = sample_cloud();
        let bytes = write_pcf(&cloud).expect("write pcf");
        assert!(bytes.starts_with(PCF_MAGIC), "PCF magic");
        let read = read_pcf(&bytes).expect("read pcf");
        assert_eq!(read.len(), 5);
        assert_eq!(read.positions, cloud.positions);
        assert_eq!(read.colors, cloud.colors);
        assert_eq!(read.normals, cloud.normals);
        assert_eq!(read.pscale, cloud.pscale);
        assert_eq!(read.attributes.floats, cloud.attributes.floats);
        assert_eq!(read.attributes.ints, cloud.attributes.ints);
        assert_eq!(read.attributes.vectors, cloud.attributes.vectors);
        assert_eq!(read.attributes.strings, cloud.attributes.strings);
        read.validate().expect("pcf cloud validates");

        // An empty cloud round-trips too and still carries its schema.
        let mut empty = PointCloud::new();
        empty
            .attributes
            .floats
            .insert("heat".to_string(), Vec::new());
        let empty_bytes = write_pcf(&empty).expect("write empty pcf");
        let empty_read = read_pcf(&empty_bytes).expect("read empty pcf");
        assert_eq!(empty_read.len(), 0);
        assert!(empty_read.attributes.floats.contains_key("heat"));

        // Broken files are rejected with readable errors.
        assert!(read_pcf(b"short").unwrap_err().contains("too short"));
        let mut wrong_magic = bytes.clone();
        wrong_magic[0] = b'X';
        assert!(read_pcf(&wrong_magic).unwrap_err().contains("magic"));
        let mut wrong_version = bytes.clone();
        wrong_version[4..8].copy_from_slice(&99u32.to_le_bytes());
        assert!(read_pcf(&wrong_version).unwrap_err().contains("version"));
        let truncated = &bytes[..bytes.len() / 2];
        assert!(read_pcf(truncated).is_err());
        let mut huge = bytes.clone();
        huge[8..12].copy_from_slice(&50_000_000u32.to_le_bytes());
        assert!(
            read_pcf(&huge).is_err(),
            "a wild point count must not allocate"
        );

        let geometry =
            crate::import::load(&bytes, crate::import::Format::Pcf, None).expect("import pcf");
        assert_eq!(geometry.point_count(), 5);
        assert_eq!(geometry.tri_count(), 0);
        assert!(geometry.pointcloud.is_some());
    }

    fn values(items: Vec<Value>) -> Values {
        Values(items)
    }

    #[test]
    fn point_cloud_nodes_generate_scatter_filter_merge_and_convert() {
        // Point Cloud with no input makes a seeded coloured cloud.
        let generated = eval_point_cloud(
            &[None],
            &values(vec![
                Value::Int(200),
                Value::Enum(0),
                Value::Float(1.0),
                Value::Int(4),
                Value::Float(0.04),
                Value::Enum(1),
            ]),
        );
        assert_eq!(generated.point_count(), 200);
        let cloud = generated.pointcloud.as_ref().expect("generated payload");
        assert_eq!(cloud.len(), 200);
        assert!(cloud.pscale.iter().all(|size| (*size - 0.04).abs() < 1e-6));
        assert!(cloud.colors.iter().any(|c| *c != cloud.colors[0]));
        assert_eq!(detail(&generated, "pc_points"), 200.0);
        assert_eq!(detail(&generated, "pc_generated"), 200.0);
        assert_eq!(
            generated.detail_attributes.strings["pc_shape"],
            vec!["Sphere"]
        );
        assert!(generated.positions.iter().all(|p| p.length() <= 1.0001));

        // Box and Grid shapes.
        let box_cloud = eval_point_cloud(
            &[None],
            &values(vec![
                Value::Int(27),
                Value::Enum(1),
                Value::Float(1.0),
                Value::Int(1),
                Value::Float(0.05),
                Value::Enum(0),
            ]),
        );
        assert_eq!(box_cloud.point_count(), 27);
        assert_eq!(box_cloud.colors[0], DEFAULT_COLOUR);
        let grid = eval_point_cloud(
            &[None],
            &values(vec![
                Value::Int(27),
                Value::Enum(2),
                Value::Float(1.0),
                Value::Int(1),
                Value::Float(0.05),
                Value::Enum(2),
            ]),
        );
        assert_eq!(grid.point_count(), 27);
        assert!(grid.positions.iter().any(|p| (p.x + 0.6667).abs() < 0.01));

        // With an input it converts and thins to Count points.
        let thin = eval_point_cloud(
            &[Some(&generated)],
            &values(vec![
                Value::Int(50),
                Value::Enum(0),
                Value::Float(1.0),
                Value::Int(2),
                Value::Float(0.04),
                Value::Enum(1),
            ]),
        );
        assert_eq!(thin.point_count(), 50);
        assert_eq!(detail(&thin, "pc_generated"), 0.0);
        assert!(thin.pointcloud.is_some());

        // Point Cloud Scatter scatters over a unit square of two triangles.
        let mut quad = Geometry::new();
        quad.positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        ];
        quad.normals = vec![Vec3::Z; 4];
        quad.colors = vec![Vec3::ONE; 4];
        quad.indices = vec![0, 1, 2, 1, 3, 2];
        let scattered = eval_point_cloud_surface(
            &[Some(&quad)],
            &values(vec![
                Value::Int(300),
                Value::Int(5),
                Value::Float(0.02),
                Value::Enum(1),
            ]),
        );
        assert_eq!(scattered.point_count(), 300);
        assert!((detail(&scattered, "pc_surface_area") - 1.0).abs() < 1e-4);
        assert!(scattered.positions.iter().all(|p| p.x >= 0.0
            && p.x <= 1.0
            && p.y >= 0.0
            && p.y <= 1.0
            && p.z.abs() < 1e-6));
        let scatter_cloud = scattered.pointcloud.as_ref().expect("scatter payload");
        assert!(scatter_cloud.normals.iter().all(|n| n.z > 0.99));
        assert!(
            scatter_cloud.colors.iter().any(|c| c.z > c.x),
            "height ramp colour"
        );
        let empty_surface = eval_point_cloud_surface(
            &[None],
            &values(vec![
                Value::Int(10),
                Value::Int(1),
                Value::Float(0.02),
                Value::Enum(1),
            ]),
        );
        assert!(empty_surface.is_empty());

        // Point Cloud Filter thins by density and by neighbour count.
        let mut grid_cloud = PointCloud::new();
        for z in -1..=1 {
            for x in -1..=1 {
                grid_cloud.add_point(
                    Vec3::new(x as f32 * 0.1, 0.0, z as f32 * 0.1),
                    Vec3::ONE,
                    0.02,
                );
            }
        }
        let grid_geometry = grid_cloud.to_geometry();
        let filtered = eval_point_cloud_filter(
            &[Some(&grid_geometry)],
            &values(vec![
                Value::Float(1.0),
                Value::Float(0.11),
                Value::Int(4),
                Value::Int(0),
                Value::Int(1),
            ]),
        );
        assert_eq!(
            filtered.point_count(),
            1,
            "only the centre has four neighbours"
        );
        assert_eq!(filtered.positions[0], Vec3::ZERO);
        assert_eq!(detail(&filtered, "pc_removed_points"), 8.0);
        let thinned = eval_point_cloud_filter(
            &[Some(&grid_geometry)],
            &values(vec![
                Value::Float(0.5),
                Value::Float(0.0),
                Value::Int(0),
                Value::Int(0),
                Value::Int(1),
            ]),
        );
        assert!(thinned.point_count() > 0 && thinned.point_count() < 9);
        assert_eq!(detail(&thinned, "pc_density"), 0.5);

        // Merge unions columns of two clouds.
        let mut a = PointCloud::new();
        a.add_point(Vec3::ZERO, Vec3::X, 0.02);
        a.attributes.floats.insert("heat".to_string(), vec![1.0]);
        let mut b = PointCloud::new();
        b.add_point(Vec3::X, Vec3::Y, 0.03);
        b.attributes.ints.insert("seg".to_string(), vec![7]);
        let merged = eval_point_cloud_merge(
            &[Some(&a.to_geometry()), Some(&b.to_geometry()), None],
            &values(vec![Value::Int(2)]),
        );
        assert_eq!(merged.point_count(), 2);
        assert_eq!(detail(&merged, "pc_merged_points"), 2.0);
        assert_eq!(detail(&merged, "pc_inputs"), 2.0);
        let merged_cloud = merged.pointcloud.as_ref().expect("merge payload");
        assert_eq!(merged_cloud.attributes.floats["heat"], vec![1.0, 0.0]);
        assert_eq!(merged_cloud.attributes.ints["seg"], vec![0, 7]);
        let none = eval_point_cloud_merge(&[None, None], &values(vec![Value::Int(2)]));
        assert!(none.is_empty());

        // Point Cloud to Points drops the payload and adds the id column.
        let points =
            eval_point_cloud_to_points(&[Some(&grid_geometry)], &values(vec![Value::Bool(true)]));
        assert!(points.pointcloud.is_none());
        assert_eq!(points.point_count(), 9);
        assert_eq!(points.attributes.ints["id"], (0..9).collect::<Vec<i32>>());
        let prims = &points.topology.as_ref().expect("point prims").prims;
        assert_eq!(prims.len(), 9);
        assert!(
            prims
                .iter()
                .all(|prim| prim.kind == "point" && prim.points.len() == 1)
        );
        let without_ids =
            eval_point_cloud_to_points(&[Some(&grid_geometry)], &values(vec![Value::Bool(false)]));
        assert!(!without_ids.attributes.ints.contains_key("id"));
    }

    #[test]
    fn attribute_from_point_cloud_transfers_nearest_and_weighted_values() {
        // Source cloud: A at x = -1 (heat 10), B at x = 1 (heat 30), C far away (99).
        let mut source = PointCloud::new();
        source.add_point(Vec3::new(-1.0, 0.0, 0.0), Vec3::X, 0.05);
        source.add_point(Vec3::new(1.0, 0.0, 0.0), Vec3::Y, 0.05);
        source.add_point(Vec3::new(5.0, 0.0, 0.0), Vec3::Z, 0.05);
        source
            .attributes
            .floats
            .insert("heat".to_string(), vec![10.0, 30.0, 99.0]);
        source
            .attributes
            .strings
            .insert("tag".to_string(), vec!["a".into(), "b".into(), "c".into()]);
        let source_geometry = source.to_geometry();

        let mut target = Geometry::new();
        target.positions = vec![
            Vec3::new(0.5, 0.0, 0.0),
            Vec3::new(4.5, 0.0, 0.0),
            Vec3::new(9.0, 0.0, 0.0),
        ];
        target.normals = vec![Vec3::Y; 3];
        target.colors = vec![Vec3::ONE; 3];
        target.pscale = vec![0.1; 3];
        target.pointcloud = Some(PointCloud::from_geometry(&target));
        let params = |transfer: usize, radius: f32, falloff: f32, max_points: i32| {
            values(vec![
                Value::Text("heat".to_string()),
                Value::Enum(transfer),
                Value::Float(radius),
                Value::Float(falloff),
                Value::Int(max_points),
            ])
        };

        // Nearest: copies the value of the single closest source point, with
        // no radius limit, so even the far target takes the nearest value.
        let nearest = eval_attribute_from_point_cloud(
            &[Some(&target), Some(&source_geometry)],
            &params(0, 3.0, 2.0, 8),
        );
        assert_eq!(nearest.attributes.floats["heat"], vec![30.0, 99.0, 99.0]);
        assert_eq!(detail(&nearest, "afpc_written"), 3.0);
        assert_eq!(detail(&nearest, "afpc_attributes"), 1.0);
        assert_eq!(detail(&nearest, "afpc_target_points"), 3.0);
        assert_eq!(detail(&nearest, "afpc_source_points"), 3.0);

        // Weighted average with falloff 1 and radius 3 around x = 0.5:
        // A is 1.5 away (weight 1 - 1.5/3 = 0.5), B is 0.5 away (weight 5/6).
        let expected = (10.0 * 0.5 + 30.0 * (5.0 / 6.0)) / (0.5 + 5.0 / 6.0);
        let weighted = eval_attribute_from_point_cloud(
            &[Some(&target), Some(&source_geometry)],
            &params(1, 3.0, 1.0, 8),
        );
        let heat = &weighted.attributes.floats["heat"];
        assert!(
            (heat[0] - expected).abs() < 1e-3,
            "weighted heat {} vs {expected}",
            heat[0]
        );
        assert_eq!(heat[1], 99.0, "only C is inside the radius");
        assert_eq!(
            heat[2], 99.0,
            "with no source inside the radius the transfer falls back to the nearest point"
        );
        let cloud = weighted.pointcloud.as_ref().expect("payload updated");
        assert!((cloud.attributes.floats["heat"][0] - expected).abs() < 1e-3);

        // Falloff 2 gives the closer point more weight than falloff 1.
        let sharper = eval_attribute_from_point_cloud(
            &[Some(&target), Some(&source_geometry)],
            &params(1, 3.0, 2.0, 8),
        );
        let sharp = sharper.attributes.floats["heat"][0];
        assert!(
            sharp > expected + 1.0 && sharp < 30.0,
            "falloff 2 = {sharp}"
        );

        // Max points limits the blend to the nearest neighbours.
        let mut three = PointCloud::new();
        three.add_point(Vec3::new(1.0, 0.0, 0.0), Vec3::X, 0.05);
        three.add_point(Vec3::new(-1.0, 0.0, 0.0), Vec3::Y, 0.05);
        three.add_point(Vec3::ZERO, Vec3::Z, 0.05);
        three
            .attributes
            .floats
            .insert("heat".to_string(), vec![10.0, 30.0, 100.0]);
        let mut origin = Geometry::new();
        origin.positions = vec![Vec3::ZERO];
        origin.normals = vec![Vec3::Y];
        origin.colors = vec![Vec3::ONE];
        let limited = eval_attribute_from_point_cloud(
            &[Some(&origin), Some(&three.to_geometry())],
            &params(1, 2.0, 1.0, 2),
        );
        // Centre (weight 1) and index 0 at x = 1 (weight 0.5).
        let limited_heat = limited.attributes.floats["heat"][0];
        assert!(
            (limited_heat - 70.0).abs() < 1e-3,
            "max 2 points = {limited_heat}"
        );

        // Colour and string columns transfer as well, and * means every column.
        let mut tinted = PointCloud::new();
        tinted.add_point(Vec3::ZERO, Vec3::new(1.0, 0.5, 0.25), 0.05);
        let all = eval_attribute_from_point_cloud(
            &[Some(&origin), Some(&tinted.to_geometry())],
            &values(vec![
                Value::Text("*".to_string()),
                Value::Enum(0),
                Value::Float(1.0),
                Value::Float(2.0),
                Value::Int(8),
            ]),
        );
        assert!((all.colors[0] - Vec3::new(1.0, 0.5, 0.25)).length() < 1e-5);
        assert!((all.pscale[0] - 0.05).abs() < 1e-5);
        assert_eq!(detail(&all, "afpc_attributes"), 3.0, "Cd, N and pscale");

        let missing = eval_attribute_from_point_cloud(
            &[Some(&origin), Some(&source_geometry)],
            &values(vec![
                Value::Text("nope".to_string()),
                Value::Enum(0),
                Value::Float(1.0),
                Value::Float(2.0),
                Value::Int(8),
            ]),
        );
        assert_eq!(detail(&missing, "afpc_attributes"), 0.0);
        assert_eq!(missing.positions, origin.positions);
    }

    fn vex_detail(source: &str, geometry: &Geometry) -> Geometry {
        crate::vex::run_mode(source, geometry, crate::vex::RunMode::Detail)
            .unwrap_or_else(|error| panic!("vex failed: {error}\nsource:\n{source}"))
    }

    #[test]
    fn vex_point_cloud_queries_find_points_and_read_attributes() {
        let geometry = sample_cloud().to_geometry();

        let found = vex_detail(
            r#"
int hits[] = pcfind(0, "P", {0, 0, 0}, 1.1, 10);
f@found = len(hits);
f@first = hits[0];
f@second = hits[1];
f@third = hits[2];
f@fourth = hits[3];
int capped[] = pcfind(0, "P", {0, 0, 0}, 1.1, 2);
f@capped = len(capped);
f@cap_last = capped[1];
f@nearest = nearpoint(0, {0.9, 0, 0});
"#,
            &geometry,
        );
        assert_eq!(detail(&found, "found"), 4.0);
        assert_eq!(detail(&found, "first"), 0.0);
        assert_eq!(detail(&found, "second"), 1.0);
        assert_eq!(detail(&found, "third"), 2.0);
        assert_eq!(detail(&found, "fourth"), 4.0);
        assert_eq!(detail(&found, "capped"), 2.0);
        assert_eq!(detail(&found, "cap_last"), 1.0);
        assert_eq!(detail(&found, "nearest"), 2.0);

        // K nearest with and without a radius limit.
        let near = vex_detail(
            r#"
int near[] = nearpoints(0, "P", {0.9, 0, 0}, 3);
f@n0 = near[0]; f@n1 = near[1]; f@n2 = near[2]; f@count = len(near);
int within[] = nearpoints(0, "P", {0, 0, 0}, 10, 1.01);
f@within = len(within);
"#,
            &geometry,
        );
        assert_eq!(detail(&near, "count"), 3.0);
        assert_eq!(detail(&near, "n0"), 2.0);
        assert_eq!(detail(&near, "n1"), 1.0);
        assert_eq!(detail(&near, "n2"), 0.0);
        assert_eq!(detail(&near, "within"), 4.0);

        // pcfind_radius uses each point's own radius attribute.
        let radius = vex_detail(
            r#"
int hits[] = pcfind_radius(0, "P", "pscale", {0, 0, 0}, 1.0, 10);
f@count = len(hits);
f@first = hits[0];
f@second = hits[1];
int scaled[] = pcfind_radius(0, "P", "pscale", {1.0, 0, 0}, 1.0, 10);
f@scaled_count = len(scaled);
f@scaled_first = scaled[0];
"#,
            &geometry,
        );
        assert_eq!(
            detail(&radius, "count"),
            2.0,
            "points 0 and 1 cover the origin"
        );
        assert_eq!(detail(&radius, "first"), 0.0);
        assert_eq!(detail(&radius, "second"), 1.0);
        assert_eq!(
            detail(&radius, "scaled_count"),
            2.0,
            "points 1 (radius 1.0) and 2 (radius 0.2 at distance 0)"
        );
        assert_eq!(
            detail(&radius, "scaled_first"),
            2.0,
            "the point at the target comes first"
        );

        // pcopen, pcnumfound, pcimport and pcclose.
        let opened = vex_detail(
            r#"
int handle = pcopen(0, "P", {0, 0, 0}, 1.1, 3);
f@num = pcnumfound(handle);
vector p = pcimport(handle, "P", 2);
f@px = p.x; f@py = p.y;
float heat = pcimport(handle, "heat", 1);
f@heat = heat;
float size = pcimport(handle, "pscale", 0);
f@size = size;
int number = pcimport(handle, "point.number", 2);
f@number = number;
float distance = pcimport(handle, "point.distance", 2);
f@distance = distance;
vector cd = pcimport(handle, "Cd", 1);
f@green = cd.y;
int closed = pcclose(handle);
f@closed = closed;
"#,
            &geometry,
        );
        assert_eq!(detail(&opened, "num"), 3.0);
        assert_eq!(detail(&opened, "px"), 1.0);
        assert_eq!(detail(&opened, "py"), 0.0);
        assert_eq!(detail(&opened, "heat"), 2.0);
        assert!((detail(&opened, "size") - 0.1).abs() < 1e-6);
        assert_eq!(detail(&opened, "number"), 2.0);
        assert!((detail(&opened, "distance") - 1.0).abs() < 1e-6);
        assert_eq!(detail(&opened, "green"), 1.0);
        assert_eq!(detail(&opened, "closed"), 1.0);

        // In points mode every point sees the same cloud inputs.
        let per_point = crate::vex::run_mode(
            r#"
int hits[] = pcfind(0, "P", @P, 0.6, 4);
f@near_count = len(hits);
"#,
            &geometry,
            crate::vex::RunMode::Points,
        )
        .expect("points vex");
        let counts = &per_point.attributes.floats["near_count"];
        assert_eq!(counts.len(), 5);
        // Point 1 at x = 0.5 has itself (0.0) and points 0 and 2 (both 0.5)
        // inside 0.6.
        assert_eq!(counts[1], 3.0);
        // Point 3 at x = 2 has only itself inside 0.6.
        assert_eq!(counts[3], 1.0);
    }

    #[test]
    fn vex_point_cloud_queries_reject_bad_arguments() {
        let geometry = sample_cloud().to_geometry();
        let error = |source: &str| {
            crate::vex::run_mode(source, &geometry, crate::vex::RunMode::Detail)
                .expect_err("must fail")
                .to_string()
        };
        assert!(
            error("int h = pcopen(0, \"P\", {0,0,0}, 1.0, 4); f@x = pcnumfound(h + 100);")
                .contains("unknown point cloud handle")
        );
        let closed = error(
            "int h = pcopen(0, \"P\", {0,0,0}, 1.0, 4); pcclose(h); f@x = pcimport(h, \"P\", 0);",
        );
        assert!(closed.contains("unknown point cloud handle"), "{closed}");
        assert!(
            error("int h = pcopen(0, \"P\", {0,0,0}, 1.0, 4); f@x = pcimport(h, \"nope\", 0);")
                .contains("no point attribute")
        );
        assert!(
            error("int h = pcopen(0, \"P\", {0,0,0}, 1.0, 4); f@x = pcimport(h, \"P\", 9);")
                .contains("outside")
        );
        assert!(
            error("int a[] = pcfind(0, \"P\", {0,0,0}, 0.0, 4); f@x = len(a);")
                .contains("positive radius")
        );
        assert!(
            error("int a[] = pcfind(0, \"P\", {0,0,0}, 1.0, 4); f@x = pcnumfound(0);")
                .contains("unknown point cloud handle")
        );
        assert!(
            error("int a[] = pcfind(0, \"uv\", {0,0,0}, 1.0, 4); f@x = len(a);")
                .contains("position attribute")
        );
        assert!(
            error("int a[] = pcfind(1, \"P\", {0,0,0}, 1.0, 4); f@x = len(a);").contains("input 1")
        );
        assert!(
            error("int a[] = pcfind_radius(0, \"P\", \"missing\", {0,0,0}, 1.0, 4); f@x = len(a);")
                .contains("no point radius attribute")
        );
        assert!(
            error("int a[] = pcfind_radius(0, \"P\", \"P\", {0,0,0}, 1.0, 4); f@x = len(a);")
                .contains("not the position attribute")
        );
    }
}
