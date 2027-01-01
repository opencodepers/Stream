//! Sparse OpenVDB-style volume data: level sets and fog volumes stored as a
//! sparse tree of 8x8x8 leaf nodes and constant tiles, with sampling, gradient,
//! CSG and filtering operations, polygonisation and a viewport slice preview.
//!
//! The `.vdb` file format itself lives in `vdb_io.rs`; this module holds the
//! data model the SOPs, VEX, the File importer and the still renderer share.
//! Storage is sparse at every level: a grid keeps only the 8x8x8 leaf blocks
//! that hold data plus constant tiles (8, 128 or 4096 voxels on a side) and a
//! background value; there is no dense 3D array.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use glam::{Vec3, Vec3Swizzles};
use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;

// ---- parameter indices --------------------------------------------------------

/// VDB from Polygons parameters, in sheet order.
pub const P_CLASS: usize = 0;
pub const P_NAME: usize = 1;
pub const P_VOXEL: usize = 2;
pub const P_BAND: usize = 3;
pub const P_FALLOFF: usize = 4;
pub const P_POINT_RADIUS: usize = 5;

/// VDB Combine parameters.
pub const C_OPERATION: usize = 0;

/// VDB Smooth parameters.
pub const S_ITERATIONS: usize = 0;
pub const S_STRENGTH: usize = 1;

/// VDB Resample parameters.
pub const R_VOXEL: usize = 0;

/// VDB Activate parameters.
pub const A_MODE: usize = 0;
pub const A_ISO: usize = 1;
pub const A_CENTER: usize = 2;
pub const A_SIZE: usize = 3;

/// Convert VDB parameters.
pub const V_MODE: usize = 0;
pub const V_NAME: usize = 1;
pub const V_ISO: usize = 2;
pub const V_VOXEL: usize = 3;
pub const V_CLASS: usize = 4;

pub const CLASS_OPTIONS: [&str; 2] = ["Level Set", "Fog Volume"];
pub const COMBINE_OPTIONS: [&str; 5] = ["Union", "Intersection", "Difference", "Sum", "Max"];
pub const ACTIVATE_OPTIONS: [&str; 2] = ["Level Set Interior", "Bounding Box"];
pub const CONVERT_OPTIONS: [&str; 2] = ["VDB to Polygons", "Polygons to VDB"];

/// Leaf nodes hold 8x8x8 voxels, as in OpenVDB's default `5_4_3` tree.
pub const LEAF_DIM: i32 = 8;
pub const LEAF_VOXELS: usize = 512;
/// Level-1 internal nodes hold 16x16x16 leaves (128 voxels per side).
pub const LEVEL1_DIM: i32 = 128;
/// Level-2 internal nodes hold 32x32x32 level-1 nodes (4096 voxels per side).
pub const LEVEL2_DIM: i32 = 4096;

/// Largest number of voxels a generated grid may cover in one bounding box.
pub const MAX_GRID_VOXELS: i64 = 4_000_000;

// ---- last error ---------------------------------------------------------------

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The last error reported by a VDB node, for tests and the CLI.
pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record_error(message: impl Into<String>) -> String {
    let message = message.into();
    crate::cook::report_current(message.clone());
    LAST_ERROR.with(|error| *error.borrow_mut() = Some(message.clone()));
    message
}

fn error_geometry(message: String) -> Geometry {
    record_error(message.clone());
    let mut out = Geometry::new();
    out.detail_attributes
        .strings
        .insert("vdb_error".to_string(), vec![message]);
    out
}

// ---- grid class and transform -------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VdbClass {
    LevelSet,
    FogVolume,
}

impl VdbClass {
    pub fn from_label(label: &str) -> Self {
        if label.eq_ignore_ascii_case("Level Set") || label.eq_ignore_ascii_case("level set") {
            VdbClass::LevelSet
        } else {
            VdbClass::FogVolume
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            VdbClass::LevelSet => "Level Set",
            VdbClass::FogVolume => "Fog Volume",
        }
    }

    /// The OpenVDB grid metadata `class` string.
    pub fn vdb_name(self) -> &'static str {
        match self {
            VdbClass::LevelSet => "level set",
            VdbClass::FogVolume => "fog volume",
        }
    }

    pub fn from_vdb_name(name: &str) -> Option<Self> {
        match name.trim() {
            "level set" => Some(VdbClass::LevelSet),
            "fog volume" => Some(VdbClass::FogVolume),
            _ => None,
        }
    }
}

/// Index-to-world transform: voxel index `i` sits at `origin + i * voxel_size`.
/// Generated grids use a uniform voxel size; a non-uniform vector is kept so a
/// foreign file with a non-uniform scale map still round-trips.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct VdbTransform {
    pub origin: Vec3,
    pub voxel_size: Vec3,
}

impl VdbTransform {
    pub fn uniform(voxel_size: f32, origin: Vec3) -> Self {
        VdbTransform {
            origin,
            voxel_size: Vec3::splat(voxel_size),
        }
    }

    pub fn index_to_world(&self, index: [i32; 3]) -> Vec3 {
        self.origin + Vec3::new(index[0] as f32, index[1] as f32, index[2] as f32) * self.voxel_size
    }

    pub fn world_to_index(&self, position: Vec3) -> Vec3 {
        let size = Vec3::new(
            self.voxel_size.x.max(1e-9),
            self.voxel_size.y.max(1e-9),
            self.voxel_size.z.max(1e-9),
        );
        (position - self.origin) / size
    }

    pub fn voxel(&self) -> f32 {
        self.voxel_size.x
    }
}

// ---- sparse tree nodes ---------------------------------------------------------

/// One 8x8x8 leaf node: 512 values and an active-voxel mask.
///
/// The value index is `(x << 6) | (y << 3) | z` with local coordinates in
/// 0..8, matching OpenVDB's leaf offset order. `active` holds 8 little-endian
/// words of 64 bits.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VdbLeaf {
    pub origin: [i32; 3],
    pub values: Vec<f32>,
    pub active: Vec<u64>,
}

impl VdbLeaf {
    pub fn new(origin: [i32; 3], background: f32) -> Self {
        VdbLeaf {
            origin,
            values: vec![background; LEAF_VOXELS],
            active: vec![0u64; 8],
        }
    }
}

/// A constant region of the tree: `dim` is 8 (one leaf block), 128 (a level-1
/// tile) or 4096 (a root tile), and `origin` is aligned down to `dim`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VdbTile {
    pub origin: [i32; 3],
    pub dim: i32,
    pub value: f32,
    pub active: bool,
}

/// One sparse float grid: a tree of leaves and tiles, a background value, an
/// index-to-world transform, a grid class and a name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VdbGrid {
    pub name: String,
    pub class: VdbClass,
    pub background: f32,
    pub transform: VdbTransform,
    /// Leaf nodes, sorted by `origin`.
    pub leaves: Vec<VdbLeaf>,
    /// Constant tiles, largest dimension last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tiles: Vec<VdbTile>,
}

/// Local value index of voxel `c` in its leaf, `(x << 6) | (y << 3) | z`.
#[inline]
pub fn leaf_offset(c: [i32; 3]) -> usize {
    (((c[0] & 7) as usize) << 6) | (((c[1] & 7) as usize) << 3) | ((c[2] & 7) as usize)
}

/// Origin of the leaf that holds voxel `c`.
#[inline]
pub fn leaf_origin(c: [i32; 3]) -> [i32; 3] {
    [c[0] & !7, c[1] & !7, c[2] & !7]
}

/// Local (0..8) coordinates of a leaf value index.
#[inline]
pub fn offset_to_local(offset: usize) -> [i32; 3] {
    [
        ((offset >> 6) & 7) as i32,
        ((offset >> 3) & 7) as i32,
        (offset & 7) as i32,
    ]
}

#[inline]
fn mask_on(words: &[u64], bit: usize) -> bool {
    words
        .get(bit >> 6)
        .is_some_and(|word| (word >> (bit & 63)) & 1 == 1)
}

#[inline]
fn mask_set(words: &mut [u64], bit: usize, on: bool) {
    if let Some(word) = words.get_mut(bit >> 6) {
        if on {
            *word |= 1u64 << (bit & 63);
        } else {
            *word &= !(1u64 << (bit & 63));
        }
    }
}

#[inline]
fn align_down(c: [i32; 3], dim: i32) -> [i32; 3] {
    let mask = !(dim - 1);
    [c[0] & mask, c[1] & mask, c[2] & mask]
}

#[inline]
fn in_tile(tile: &VdbTile, c: [i32; 3]) -> bool {
    c[0] >= tile.origin[0]
        && c[0] < tile.origin[0] + tile.dim
        && c[1] >= tile.origin[1]
        && c[1] < tile.origin[1] + tile.dim
        && c[2] >= tile.origin[2]
        && c[2] < tile.origin[2] + tile.dim
}

impl VdbGrid {
    pub fn new(
        name: &str,
        class: VdbClass,
        background: f32,
        voxel_size: f32,
        origin: Vec3,
    ) -> Self {
        VdbGrid {
            name: name.trim().to_string(),
            class,
            background,
            transform: VdbTransform::uniform(voxel_size, origin),
            leaves: Vec::new(),
            tiles: Vec::new(),
        }
    }

    /// Find a leaf by its aligned origin.
    pub fn find_leaf(&self, origin: [i32; 3]) -> Result<usize, usize> {
        self.leaves
            .binary_search_by(|leaf| leaf.origin.cmp(&origin))
    }

    /// The leaf holding voxel `c`, if it exists.
    pub fn leaf_at(&self, c: [i32; 3]) -> Option<&VdbLeaf> {
        self.find_leaf(leaf_origin(c))
            .ok()
            .map(|index| &self.leaves[index])
    }

    /// Find or create the leaf holding voxel `c`.
    pub fn touch_leaf(&mut self, c: [i32; 3]) -> &mut VdbLeaf {
        let origin = leaf_origin(c);
        match self.find_leaf(origin) {
            Ok(index) => &mut self.leaves[index],
            Err(index) => {
                self.leaves
                    .insert(index, VdbLeaf::new(origin, self.background));
                &mut self.leaves[index]
            }
        }
    }

    /// Find the smallest tile that contains `c`.
    pub fn tile_at(&self, c: [i32; 3]) -> Option<&VdbTile> {
        self.tiles
            .iter()
            .filter(|tile| in_tile(tile, c))
            .min_by_key(|tile| tile.dim)
    }

    /// The value stored at voxel `c`: leaf value, else tile value, else the
    /// background.
    pub fn get_value(&self, c: [i32; 3]) -> f32 {
        if let Some(leaf) = self.leaf_at(c) {
            return leaf.values[leaf_offset(c)];
        }
        self.tile_at(c).map_or(self.background, |tile| tile.value)
    }

    /// True when voxel `c` is active.
    pub fn is_active(&self, c: [i32; 3]) -> bool {
        if let Some(leaf) = self.leaf_at(c) {
            return mask_on(&leaf.active, leaf_offset(c));
        }
        self.tile_at(c).is_some_and(|tile| tile.active)
    }

    /// Write a value and mark the voxel active.
    pub fn set_value_active(&mut self, c: [i32; 3], value: f32) {
        let background = self.background;
        let leaf = self.touch_leaf(c);
        let offset = leaf_offset(c);
        if leaf.values.len() != LEAF_VOXELS {
            leaf.values.resize(LEAF_VOXELS, background);
        }
        leaf.values[offset] = value;
        mask_set(&mut leaf.active, offset, true);
    }

    /// Write a value and mark the voxel inactive.
    pub fn set_value_inactive(&mut self, c: [i32; 3], value: f32) {
        let background = self.background;
        let leaf = self.touch_leaf(c);
        let offset = leaf_offset(c);
        if leaf.values.len() != LEAF_VOXELS {
            leaf.values.resize(LEAF_VOXELS, background);
        }
        leaf.values[offset] = value;
        mask_set(&mut leaf.active, offset, false);
    }

    /// Mark voxel `c` active or inactive without changing its value.
    pub fn set_active(&mut self, c: [i32; 3], on: bool) {
        let offset = leaf_offset(c);
        let leaf = self.touch_leaf(c);
        mask_set(&mut leaf.active, offset, on);
    }

    /// Number of active voxels, counting tiles at their full volume.
    pub fn active_count(&self) -> u64 {
        let mut count = 0u64;
        for leaf in &self.leaves {
            for word in &leaf.active {
                count += word.count_ones() as u64;
            }
        }
        for tile in &self.tiles {
            if tile.active {
                let side = tile.dim.max(1) as u64;
                count = count.saturating_add(side.saturating_mul(side).saturating_mul(side));
            }
        }
        count
    }

    /// True when the tree holds no leaves and no tiles.
    pub fn is_empty(&self) -> bool {
        self.leaves.is_empty() && self.tiles.is_empty()
    }

    /// Inclusive index-space bounding box of the active voxels and tiles.
    pub fn active_bbox(&self) -> Option<([i32; 3], [i32; 3])> {
        let mut min = [i32::MAX; 3];
        let mut max = [i32::MIN; 3];
        let mut any = false;
        for leaf in &self.leaves {
            for (word_index, word) in leaf.active.iter().enumerate() {
                let mut bits = *word;
                while bits != 0 {
                    let bit = bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let offset = word_index * 64 + bit;
                    let local = offset_to_local(offset);
                    for axis in 0..3 {
                        min[axis] = min[axis].min(leaf.origin[axis] + local[axis]);
                        max[axis] = max[axis].max(leaf.origin[axis] + local[axis]);
                    }
                    any = true;
                }
            }
        }
        for tile in &self.tiles {
            if tile.active {
                for axis in 0..3 {
                    min[axis] = min[axis].min(tile.origin[axis]);
                    max[axis] = max[axis].max(tile.origin[axis] + tile.dim - 1);
                }
                any = true;
            }
        }
        any.then_some((min, max))
    }

    /// World-space bounding box of the active region: `(min, max)` corner of
    /// the voxel cells, not just their centres.
    pub fn world_bbox(&self) -> Option<(Vec3, Vec3)> {
        let (min, max) = self.active_bbox()?;
        let half = self.transform.voxel_size * 0.5;
        let lo = self.transform.index_to_world(min) - half;
        let hi = self.transform.index_to_world(max) + half;
        Some((lo, hi))
    }

    /// Trilinear sample at a world position. Outside the stored data the grid
    /// returns its background value.
    pub fn sample_world(&self, position: Vec3) -> f32 {
        let size = self.transform.voxel_size;
        if size.min_element() <= 1e-9 {
            return self.background;
        }
        let index = self.transform.world_to_index(position);
        if !index.is_finite() || index.abs().max_element() > 1.0e9 {
            return self.background;
        }
        let base = index.floor();
        let frac = index - base;
        let x0 = base.x as i32;
        let y0 = base.y as i32;
        let z0 = base.z as i32;
        let x1 = x0 + 1;
        let y1 = y0 + 1;
        let z1 = z0 + 1;
        let c000 = self.get_value([x0, y0, z0]);
        let c100 = self.get_value([x1, y0, z0]);
        let c010 = self.get_value([x0, y1, z0]);
        let c110 = self.get_value([x1, y1, z0]);
        let c001 = self.get_value([x0, y0, z1]);
        let c101 = self.get_value([x1, y0, z1]);
        let c011 = self.get_value([x0, y1, z1]);
        let c111 = self.get_value([x1, y1, z1]);
        let x00 = c000 + (c100 - c000) * frac.x;
        let x10 = c010 + (c110 - c010) * frac.x;
        let x01 = c001 + (c101 - c001) * frac.x;
        let x11 = c011 + (c111 - c011) * frac.x;
        let y0v = x00 + (x10 - x00) * frac.y;
        let y1v = x01 + (x11 - x01) * frac.y;
        y0v + (y1v - y0v) * frac.z
    }

    /// World-space gradient by central differences one half voxel each side.
    pub fn gradient_world(&self, position: Vec3) -> Vec3 {
        let size = self.transform.voxel_size;
        if size.min_element() <= 1e-9 {
            return Vec3::ZERO;
        }
        let h = size * 0.5;
        let dx = (self.sample_world(position + Vec3::X * h.x)
            - self.sample_world(position - Vec3::X * h.x))
            / (2.0 * h.x);
        let dy = (self.sample_world(position + Vec3::Y * h.y)
            - self.sample_world(position - Vec3::Y * h.y))
            / (2.0 * h.y);
        let dz = (self.sample_world(position + Vec3::Z * h.z)
            - self.sample_world(position - Vec3::Z * h.z))
            / (2.0 * h.z);
        Vec3::new(dx, dy, dz)
    }

    /// Maximum active value, used to normalise the preview colours.
    pub fn active_peak(&self) -> f32 {
        let mut peak = 0.0f32;
        for leaf in &self.leaves {
            for (offset, value) in leaf.values.iter().enumerate() {
                if mask_on(&leaf.active, offset) {
                    peak = peak.max(*value);
                }
            }
        }
        for tile in &self.tiles {
            if tile.active {
                peak = peak.max(tile.value);
            }
        }
        peak
    }
}

// ---- analytic sphere grid and shared block builders ----------------------------

/// Append one block of a level set to the leaf/tile lists.
///
/// `values` holds the 512 already clamped signed distances, in leaf offset
/// order. A block of pure background is dropped; a block that is entirely
/// inside the band is stored as an inactive `-background` tile; anything else
/// becomes a leaf whose active mask is the voxels strictly inside the band.
fn push_level_block(
    leaves: &mut BTreeMap<[i32; 3], VdbLeaf>,
    tiles: &mut Vec<VdbTile>,
    origin: [i32; 3],
    values: &[f32; LEAF_VOXELS],
    background: f32,
) {
    let band = background.abs().max(1e-6);
    let mut any_inside = false;
    let mut any_outside = false;
    for &value in values.iter() {
        if value < band - 1e-6 {
            any_inside = true;
        }
        if value > -band + 1e-6 {
            any_outside = true;
        }
    }
    if !any_inside {
        return; // pure background (+band)
    }
    if !any_outside {
        tiles.push(VdbTile {
            origin,
            dim: LEAF_DIM,
            value: -band,
            active: false,
        });
        return;
    }
    let mut active = vec![0u64; 8];
    for (offset, &value) in values.iter().enumerate() {
        if value > -band + 1e-6 && value < band - 1e-6 {
            mask_set(&mut active, offset, true);
        }
    }
    leaves.insert(
        origin,
        VdbLeaf {
            origin,
            values: values.to_vec(),
            active,
        },
    );
}

/// Append one block of a fog volume. `active_threshold` is the smallest value
/// treated as active; a block below it is dropped, a block of one constant
/// value above it becomes an active tile, anything else becomes a leaf.
fn push_fog_block(
    leaves: &mut BTreeMap<[i32; 3], VdbLeaf>,
    tiles: &mut Vec<VdbTile>,
    origin: [i32; 3],
    values: &[f32; LEAF_VOXELS],
    active_threshold: f32,
) {
    let mut peak = f32::NEG_INFINITY;
    let mut low = f32::INFINITY;
    for &value in values.iter() {
        peak = peak.max(value);
        low = low.min(value);
    }
    if peak <= active_threshold {
        return;
    }
    if low > active_threshold && peak - low <= 1e-4 {
        tiles.push(VdbTile {
            origin,
            dim: LEAF_DIM,
            value: (low + peak) * 0.5,
            active: true,
        });
        return;
    }
    let mut active = vec![0u64; 8];
    for (offset, &value) in values.iter().enumerate() {
        if value > active_threshold {
            mask_set(&mut active, offset, true);
        }
    }
    leaves.insert(
        origin,
        VdbLeaf {
            origin,
            values: values.to_vec(),
            active,
        },
    );
}

fn finish_grid(
    mut grid: VdbGrid,
    leaves: BTreeMap<[i32; 3], VdbLeaf>,
    tiles: Vec<VdbTile>,
) -> VdbGrid {
    grid.leaves = leaves.into_values().collect();
    grid.tiles = tiles;
    grid
}

/// Build an analytic sphere grid, a narrow-band level set or a fog volume
/// with a two-voxel falloff. Used by the CLI and the tests.
pub fn sphere_grid(
    center: Vec3,
    radius: f32,
    voxel: f32,
    class: VdbClass,
    name: &str,
    band_voxels: i32,
) -> Result<VdbGrid, String> {
    let voxel = voxel.clamp(0.002, 4.0);
    let radius = radius.max(voxel);
    let band = band_voxels.clamp(1, 16) as f32 * voxel;
    let falloff = 2.0 * voxel;
    let background = match class {
        VdbClass::LevelSet => band,
        VdbClass::FogVolume => 0.0,
    };
    let margin = radius + band + 2.0 * voxel + falloff;
    let origin = ((center - Vec3::splat(margin)) / voxel).floor() * voxel;
    let max_index = (((center + Vec3::splat(margin)) - origin) / voxel).ceil();
    let max_index = [
        max_index.x.max(0.0) as i32,
        max_index.y.max(0.0) as i32,
        max_index.z.max(0.0) as i32,
    ];
    let counts = [max_index[0] + 1, max_index[1] + 1, max_index[2] + 1];
    let total = counts[0] as i64 * counts[1] as i64 * counts[2] as i64;
    if total > MAX_GRID_VOXELS {
        return Err(format!(
            "VDB: a sphere grid needs {total} voxels, above the {} voxel cap; raise the voxel size.",
            MAX_GRID_VOXELS
        ));
    }
    let mut leaves = BTreeMap::new();
    let mut tiles = Vec::new();
    let mut ox = 0;
    while ox < counts[0] {
        let mut oy = 0;
        while oy < counts[1] {
            let mut oz = 0;
            while oz < counts[2] {
                let block_origin = [ox, oy, oz];
                let mut values = [0.0f32; LEAF_VOXELS];
                for lx in 0..8 {
                    for ly in 0..8 {
                        for lz in 0..8 {
                            let c = [ox + lx, oy + ly, oz + lz];
                            let p =
                                origin + Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) * voxel;
                            let sd = (p - center).length() - radius;
                            let offset = ((lx as usize) << 6) | ((ly as usize) << 3) | lz as usize;
                            values[offset] = match class {
                                VdbClass::LevelSet => sd.clamp(-band, band),
                                VdbClass::FogVolume => {
                                    if sd <= 0.0 {
                                        1.0
                                    } else {
                                        (1.0 - sd / falloff).clamp(0.0, 1.0)
                                    }
                                }
                            };
                        }
                    }
                }
                match class {
                    VdbClass::LevelSet => {
                        push_level_block(&mut leaves, &mut tiles, block_origin, &values, background)
                    }
                    VdbClass::FogVolume => {
                        push_fog_block(&mut leaves, &mut tiles, block_origin, &values, 1e-4)
                    }
                }
                oz += 8;
            }
            oy += 8;
        }
        ox += 8;
    }
    let grid = VdbGrid::new(name, class, background, voxel, origin);
    Ok(finish_grid(grid, leaves, tiles))
}

/// Convert a sparse tree back to a grid with the given header.
fn grid_with(
    header: &VdbGrid,
    leaves: BTreeMap<[i32; 3], VdbLeaf>,
    tiles: Vec<VdbTile>,
) -> VdbGrid {
    VdbGrid {
        name: header.name.clone(),
        class: header.class,
        background: header.background,
        transform: header.transform,
        leaves: leaves.into_values().collect(),
        tiles,
    }
}

// ---- output geometry -----------------------------------------------------------

/// World-space corners of the active bounding box, in the corner order the
/// viewport's volume box edges use.
fn bbox_corners(min: Vec3, max: Vec3) -> [Vec3; 8] {
    [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(max.x, max.y, min.z),
        Vec3::new(min.x, min.y, max.z),
        Vec3::new(max.x, min.y, max.z),
        Vec3::new(min.x, max.y, max.z),
        Vec3::new(max.x, max.y, max.z),
    ]
}

/// Wrap a grid in `Geometry`: the sparse grid in `Geometry::vdbs`, eight
/// corner points of the active box for bounds, pick and framing, a `vdb`
/// logical primitive and readback detail attributes.
pub fn vdb_geometry(grid: VdbGrid) -> Geometry {
    let mut out = Geometry::new();
    let active = grid.active_count();
    let leaves = grid.leaves.len() as f32;
    let tiles = grid.tiles.len() as f32;
    out.detail_attributes
        .floats
        .insert("vdb_active_voxels".to_string(), vec![active as f32]);
    out.detail_attributes
        .floats
        .insert("vdb_leaves".to_string(), vec![leaves]);
    out.detail_attributes
        .floats
        .insert("vdb_tiles".to_string(), vec![tiles]);
    out.detail_attributes.floats.insert(
        "vdb_voxel_size".to_string(),
        vec![grid.transform.voxel_size.x],
    );
    out.detail_attributes
        .strings
        .insert("vdb_name".to_string(), vec![grid.name.clone()]);
    out.detail_attributes.strings.insert(
        "vdb_class".to_string(),
        vec![grid.class.label().to_string()],
    );
    if let Some((lo, hi)) = grid.world_bbox() {
        out.detail_attributes
            .vectors
            .insert("vdb_bbox_min".to_string(), vec![lo]);
        out.detail_attributes
            .vectors
            .insert("vdb_bbox_max".to_string(), vec![hi]);
        for corner in bbox_corners(lo, hi) {
            out.add_point(corner, Vec3::Y, Vec3::new(0.55, 0.76, 0.96), 1.0);
        }
        out.topology = Some(crate::geometry::Topology {
            prims: vec![crate::geometry::TopologyPrim {
                kind: "vdb".to_string(),
                points: (0..8).collect(),
                triangles: Vec::new(),
            }],
        });
    } else {
        out.detail_attributes
            .vectors
            .insert("vdb_bbox_min".to_string(), vec![Vec3::ZERO]);
        out.detail_attributes
            .vectors
            .insert("vdb_bbox_max".to_string(), vec![Vec3::ZERO]);
    }
    out.vdbs = vec![grid];
    out
}

fn input_grid<'a>(
    inputs: &'a [Option<&Geometry>],
    index: usize,
    name: &str,
    node: &str,
) -> Result<&'a VdbGrid, String> {
    let Some(geometry) = inputs.get(index).copied().flatten() else {
        return Err(format!(
            "{node}: connect a VDB volume on input {}.",
            index + 1
        ));
    };
    if geometry.vdbs.is_empty() {
        return Err(format!(
            "{node}: input {} has no VDB volume (connect a VDB node or load a .vdb file).",
            index + 1
        ));
    }
    let wanted = name.trim();
    if wanted.is_empty() {
        return Ok(&geometry.vdbs[0]);
    }
    geometry
        .vdbs
        .iter()
        .find(|grid| grid.name.eq_ignore_ascii_case(wanted))
        .ok_or_else(|| {
            let names: Vec<String> = geometry
                .vdbs
                .iter()
                .map(|grid| format!("{:?}", grid.name))
                .collect();
            format!(
                "{node}: input {} has no VDB grid named {wanted:?}; grids are {}.",
                index + 1,
                names.join(", ")
            )
        })
}

// ---- signed distance from a mesh or point cloud --------------------------------

struct MeshField {
    tris: Vec<[Vec3; 3]>,
    centroids: Vec<Vec3>,
    radii: Vec<f32>,
    bounds_min: Vec3,
    bounds_max: Vec3,
}

fn closest_point_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return a + ab * v;
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return a + ac * w;
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return b + (c - b) * w;
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    a + ab * v + ac * w
}

impl MeshField {
    fn new(tris: Vec<[Vec3; 3]>) -> Self {
        let mut centroids = Vec::with_capacity(tris.len());
        let mut radii = Vec::with_capacity(tris.len());
        let mut bounds_min = Vec3::splat(f32::INFINITY);
        let mut bounds_max = Vec3::splat(f32::NEG_INFINITY);
        for tri in &tris {
            let centroid = (tri[0] + tri[1] + tri[2]) / 3.0;
            let radius = tri
                .iter()
                .map(|vertex| (*vertex - centroid).length())
                .fold(0.0f32, f32::max);
            centroids.push(centroid);
            radii.push(radius);
            for vertex in tri {
                bounds_min = bounds_min.min(*vertex);
                bounds_max = bounds_max.max(*vertex);
            }
        }
        MeshField {
            tris,
            centroids,
            radii,
            bounds_min,
            bounds_max,
        }
    }

    /// Unsigned distance to the closest triangle.
    fn distance(&self, p: Vec3) -> f32 {
        let mut best = f32::INFINITY;
        for (index, tri) in self.tris.iter().enumerate() {
            let centroid = self.centroids[index];
            let reach = best + self.radii[index];
            if reach.is_finite() && (p - centroid).length_squared() > reach * reach {
                continue;
            }
            let closest = closest_point_on_triangle(p, tri[0], tri[1], tri[2]);
            let d = (p - closest).length_squared();
            if d < best {
                best = d;
            }
        }
        if best.is_finite() { best.sqrt() } else { 0.0 }
    }

    /// Inside test by ray parity along a direction that is nearly +X, so the
    /// per-triangle YZ bounds reject almost every triangle before the exact
    /// ray-triangle test.
    fn inside(&self, p: Vec3) -> bool {
        let dir = Vec3::new(1.0, 0.000317, 0.000713).normalize();
        let mut hits = 0u32;
        for tri in &self.tris {
            let mut ymin = f32::INFINITY;
            let mut ymax = f32::NEG_INFINITY;
            let mut zmin = f32::INFINITY;
            let mut zmax = f32::NEG_INFINITY;
            for vertex in tri {
                ymin = ymin.min(vertex.y);
                ymax = ymax.max(vertex.y);
                zmin = zmin.min(vertex.z);
                zmax = zmax.max(vertex.z);
            }
            if p.y < ymin || p.y > ymax || p.z < zmin || p.z > zmax {
                continue;
            }
            if ray_triangle(p, dir, tri[0], tri[1], tri[2]) {
                hits += 1;
            }
        }
        hits % 2 == 1
    }

    fn signed_distance(&self, p: Vec3) -> f32 {
        let distance = self.distance(p);
        if self.inside(p) {
            -distance.max(0.0)
        } else {
            distance
        }
    }
}

/// Möller-Trumbore ray-triangle hit in the forward ray direction.
fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    let edge1 = b - a;
    let edge2 = c - a;
    let pvec = dir.cross(edge2);
    let det = edge1.dot(pvec);
    if det.abs() < 1e-9 {
        return false;
    }
    let inv = 1.0 / det;
    let tvec = origin - a;
    let u = tvec.dot(pvec) * inv;
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return false;
    }
    let qvec = tvec.cross(edge1);
    let v = dir.dot(qvec) * inv;
    if v < -1e-6 || u + v > 1.0 + 1e-6 {
        return false;
    }
    let t = edge2.dot(qvec) * inv;
    t > 1e-6
}

// ---- VDB from Polygons ---------------------------------------------------------

struct PolygonField {
    mesh: Option<MeshField>,
    points: Vec<Vec3>,
    radius: f32,
}

impl PolygonField {
    /// Signed distance for a mesh, or the union-of-spheres distance for points.
    fn signed_distance(&self, p: Vec3) -> f32 {
        if let Some(mesh) = &self.mesh {
            return mesh.signed_distance(p);
        }
        let mut best = f32::INFINITY;
        for point in &self.points {
            best = best.min((p - *point).length());
        }
        best - self.radius
    }

    /// Fog density: solid inside the surface and a linear falloff outside.
    fn density(&self, p: Vec3, falloff: f32) -> f32 {
        if let Some(mesh) = &self.mesh {
            let distance = mesh.distance(p);
            if mesh.inside(p) {
                return 1.0;
            }
            return (1.0 - distance / falloff).clamp(0.0, 1.0);
        }
        let mut density = 0.0f32;
        for point in &self.points {
            let d = (p - *point).length() - self.radius;
            let value = if d <= 0.0 {
                1.0
            } else {
                (1.0 - d / falloff).clamp(0.0, 1.0)
            };
            density = density.max(value);
        }
        density
    }
}

/// Build a grid from input geometry. `band_voxels` is the level set narrow
/// band in voxels, `falloff_voxels` the fog falloff in voxels and
/// `point_radius` the sphere radius used for a point cloud input (0 picks two
/// voxels).
pub fn from_polygons(
    geometry: Option<&Geometry>,
    class: VdbClass,
    name: &str,
    voxel: f32,
    band_voxels: i32,
    falloff_voxels: f32,
    point_radius: f32,
) -> Result<VdbGrid, String> {
    const NODE: &str = "VDB from Polygons";
    let Some(geometry) = geometry else {
        return Err(format!("{NODE}: connect a mesh or point cloud on input 1."));
    };
    if geometry.positions.is_empty() {
        return Err(format!(
            "{NODE}: input 1 is empty; connect a mesh or point cloud."
        ));
    }
    if !voxel.is_finite() || voxel <= 0.0 {
        return Err(format!(
            "{NODE}: Voxel size must be a finite number above 0."
        ));
    }
    if !falloff_voxels.is_finite() || falloff_voxels <= 0.0 {
        return Err(format!("{NODE}: Falloff must be a finite number above 0."));
    }
    let voxel = voxel.clamp(0.002, 4.0);
    let band = band_voxels.clamp(1, 16) as f32 * voxel;
    let falloff = falloff_voxels.clamp(0.25, 64.0) * voxel;
    let radius = if point_radius.is_finite() && point_radius > 0.0 {
        point_radius
    } else {
        2.0 * voxel
    };
    let mut triangles: Vec<[Vec3; 3]> = Vec::new();
    for tri in geometry.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a < geometry.positions.len()
            && b < geometry.positions.len()
            && c < geometry.positions.len()
        {
            let pa = geometry.positions[a];
            let pb = geometry.positions[b];
            let pc = geometry.positions[c];
            if pa.is_finite() && pb.is_finite() && pc.is_finite() {
                triangles.push([pa, pb, pc]);
            }
        }
    }
    let points: Vec<Vec3> = geometry
        .positions
        .iter()
        .copied()
        .filter(|p| p.is_finite())
        .collect();
    if points.is_empty() {
        return Err(format!("{NODE}: input 1 has no finite points."));
    }
    let field = PolygonField {
        mesh: (!triangles.is_empty()).then(|| MeshField::new(triangles)),
        points,
        radius,
    };
    // Bounds of the source, expanded by the reach of the field.
    let mut source_min = Vec3::splat(f32::INFINITY);
    let mut source_max = Vec3::splat(f32::NEG_INFINITY);
    if let Some(mesh) = &field.mesh {
        source_min = mesh.bounds_min;
        source_max = mesh.bounds_max;
    } else {
        for point in &field.points {
            source_min = source_min.min(*point);
            source_max = source_max.max(*point);
        }
        source_min -= Vec3::splat(radius);
        source_max += Vec3::splat(radius);
    }
    let margin = match class {
        VdbClass::LevelSet => band + 2.0 * voxel,
        VdbClass::FogVolume => falloff + 2.0 * voxel,
    };
    let pad_min = source_min - Vec3::splat(margin);
    let pad_max = source_max + Vec3::splat(margin);
    let origin = (pad_min / voxel).floor() * voxel;
    let max_index = ((pad_max - origin) / voxel).ceil();
    let max_index = [
        max_index.x.max(0.0) as i32,
        max_index.y.max(0.0) as i32,
        max_index.z.max(0.0) as i32,
    ];
    let counts = [max_index[0] + 1, max_index[1] + 1, max_index[2] + 1];
    let total = counts[0] as i64 * counts[1] as i64 * counts[2] as i64;
    if total > MAX_GRID_VOXELS {
        return Err(format!(
            "{NODE}: a {voxel} voxel size needs {total} voxels, above the {MAX_GRID_VOXELS} voxel cap; raise Voxel size."
        ));
    }
    let background = match class {
        VdbClass::LevelSet => band,
        VdbClass::FogVolume => 0.0,
    };
    let grid_name = if name.trim().is_empty() {
        match class {
            VdbClass::LevelSet => "surface",
            VdbClass::FogVolume => "density",
        }
    } else {
        name.trim()
    };
    let mut leaves = BTreeMap::new();
    let mut tiles = Vec::new();
    let mut ox = 0;
    while ox < counts[0] {
        let mut oy = 0;
        while oy < counts[1] {
            let mut oz = 0;
            while oz < counts[2] {
                let block_origin = [ox, oy, oz];
                let mut values = [0.0f32; LEAF_VOXELS];
                for lx in 0..8 {
                    for ly in 0..8 {
                        for lz in 0..8 {
                            let c = [ox + lx, oy + ly, oz + lz];
                            let p =
                                origin + Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) * voxel;
                            let offset = ((lx as usize) << 6) | ((ly as usize) << 3) | lz as usize;
                            values[offset] = match class {
                                VdbClass::LevelSet => field.signed_distance(p).clamp(-band, band),
                                VdbClass::FogVolume => field.density(p, falloff),
                            };
                        }
                    }
                }
                match class {
                    VdbClass::LevelSet => {
                        push_level_block(&mut leaves, &mut tiles, block_origin, &values, background)
                    }
                    VdbClass::FogVolume => {
                        push_fog_block(&mut leaves, &mut tiles, block_origin, &values, 1e-4)
                    }
                }
                oz += 8;
            }
            oy += 8;
        }
        ox += 8;
    }
    let grid = VdbGrid::new(grid_name, class, background, voxel, origin);
    Ok(finish_grid(grid, leaves, tiles))
}

/// VDB from Polygons node entry point.
pub fn from_polygons_geometry(inputs: &[Option<&Geometry>], p: &crate::nodes::Values) -> Geometry {
    clear_last_error();
    let class = VdbClass::from_label(CLASS_OPTIONS[p.ev(P_CLASS).min(1)]);
    let name = p.string(P_NAME);
    let voxel = p.f(P_VOXEL);
    let band = p.iv(P_BAND);
    let falloff = p.f(P_FALLOFF);
    let radius = p.f(P_POINT_RADIUS);
    match from_polygons(
        inputs.first().copied().flatten(),
        class,
        name,
        voxel,
        band,
        falloff,
        radius,
    ) {
        Ok(grid) => vdb_geometry(grid),
        Err(message) => error_geometry(message),
    }
}

// ---- VDB Combine ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CombineOp {
    Union,
    Intersection,
    Difference,
    Sum,
    Max,
}

impl CombineOp {
    fn from_index(index: usize) -> Self {
        match index {
            1 => CombineOp::Intersection,
            2 => CombineOp::Difference,
            3 => CombineOp::Sum,
            4 => CombineOp::Max,
            _ => CombineOp::Union,
        }
    }
}

/// Combine two grids. Level-set CSG uses min for union, max for intersection
/// and `max(a, -b)` for difference; fog volumes use max for union, min for
/// intersection and `max(a - b, 0)` for difference. `Sum` and `Max` add or
/// take the maximum of the sampled fields and produce a fog volume.
pub fn combine(a: &VdbGrid, b: &VdbGrid, op: CombineOp) -> Result<VdbGrid, String> {
    const NODE: &str = "VDB Combine";
    if !a.transform.voxel_size.min_element().is_finite()
        || a.transform.voxel_size.min_element() <= 0.0
    {
        return Err(format!("{NODE}: input 1 has an invalid voxel size."));
    }
    let is_csg = matches!(
        op,
        CombineOp::Union | CombineOp::Intersection | CombineOp::Difference
    ) && a.class == VdbClass::LevelSet
        && b.class == VdbClass::LevelSet;
    let output_class = if is_csg {
        VdbClass::LevelSet
    } else {
        VdbClass::FogVolume
    };
    let background = if is_csg { a.background.max(1e-6) } else { 0.0 };
    // Bounding box: A's active box plus B's active box mapped into A's index
    // space, with one voxel of padding.
    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    let mut any = false;
    let mut include_world = |lo: Vec3, hi: Vec3, grid: &VdbGrid| {
        let i0 = grid.transform.world_to_index(lo);
        let i1 = grid.transform.world_to_index(hi);
        let (lo_i, hi_i) = (
            [i0.x.min(i1.x), i0.y.min(i1.y), i0.z.min(i1.z)],
            [i0.x.max(i1.x), i0.y.max(i1.y), i0.z.max(i1.z)],
        );
        for axis in 0..3 {
            min[axis] = min[axis].min(lo_i[axis].floor() as i32 - 1);
            max[axis] = max[axis].max(hi_i[axis].ceil() as i32 + 1);
        }
        any = true;
    };
    if let Some((lo, hi)) = a.world_bbox() {
        include_world(lo, hi, a);
    }
    if let Some((lo, hi)) = b.world_bbox() {
        include_world(lo, hi, a);
    }
    if !any {
        return Ok(VdbGrid {
            name: a.name.clone(),
            class: output_class,
            background,
            transform: a.transform,
            leaves: Vec::new(),
            tiles: Vec::new(),
        });
    }
    // Align the box to leaf block boundaries so tiles and leaves line up.
    for axis in 0..3 {
        min[axis] = min[axis] & !7;
        max[axis] = (max[axis] + 8) & !7;
    }
    let counts = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let total = counts[0] as i64 * counts[1] as i64 * counts[2] as i64;
    if total > MAX_GRID_VOXELS {
        return Err(format!(
            "{NODE}: the combined region needs {total} voxels, above the {MAX_GRID_VOXELS} voxel cap; resample the inputs to a larger voxel size."
        ));
    }
    let mut leaves = BTreeMap::new();
    let mut tiles = Vec::new();
    let mut ox = min[0];
    while ox <= max[0] - 8 {
        let mut oy = min[1];
        while oy <= max[1] - 8 {
            let mut oz = min[2];
            while oz <= max[2] - 8 {
                let block_origin = [ox, oy, oz];
                let mut values = [0.0f32; LEAF_VOXELS];
                for lx in 0..8 {
                    for ly in 0..8 {
                        for lz in 0..8 {
                            let c = [ox + lx, oy + ly, oz + lz];
                            let p = a.transform.index_to_world(c);
                            let va = a.sample_world(p);
                            let vb = b.sample_world(p);
                            let result = if is_csg {
                                match op {
                                    CombineOp::Union => va.min(vb),
                                    CombineOp::Intersection => va.max(vb),
                                    CombineOp::Difference => va.max(-vb),
                                    CombineOp::Sum => va + vb,
                                    CombineOp::Max => va.max(vb),
                                }
                            } else {
                                match op {
                                    CombineOp::Union => va.max(vb),
                                    CombineOp::Intersection => va.min(vb),
                                    CombineOp::Difference => (va - vb).max(0.0),
                                    CombineOp::Sum => va + vb,
                                    CombineOp::Max => va.max(vb),
                                }
                            };
                            let offset = ((lx as usize) << 6) | ((ly as usize) << 3) | lz as usize;
                            values[offset] = if is_csg {
                                result.clamp(-background, background)
                            } else {
                                result.max(0.0)
                            };
                        }
                    }
                }
                if is_csg {
                    push_level_block(&mut leaves, &mut tiles, block_origin, &values, background);
                } else {
                    push_fog_block(&mut leaves, &mut tiles, block_origin, &values, 1e-4);
                }
                oz += 8;
            }
            oy += 8;
        }
        ox += 8;
    }
    Ok(VdbGrid {
        name: a.name.clone(),
        class: output_class,
        background,
        transform: a.transform,
        leaves: leaves.into_values().collect(),
        tiles,
    })
}

/// VDB Combine node entry point.
pub fn combine_geometry(inputs: &[Option<&Geometry>], p: &crate::nodes::Values) -> Geometry {
    clear_last_error();
    let op = CombineOp::from_index(p.ev(C_OPERATION));
    let a = match input_grid(inputs, 0, "", "VDB Combine") {
        Ok(grid) => grid,
        Err(message) => return error_geometry(message),
    };
    let b = match input_grid(inputs, 1, "", "VDB Combine") {
        Ok(grid) => grid,
        Err(message) => return error_geometry(message),
    };
    match combine(a, b, op) {
        Ok(grid) => vdb_geometry(grid),
        Err(message) => error_geometry(message),
    }
}

// ---- VDB Smooth ----------------------------------------------------------------

fn smooth_once(grid: &VdbGrid, min: [i32; 3], max: [i32; 3], strength: f32) -> VdbGrid {
    let mut leaves = BTreeMap::new();
    let mut tiles = Vec::new();
    let mut ox = min[0];
    while ox <= max[0] - 8 {
        let mut oy = min[1];
        while oy <= max[1] - 8 {
            let mut oz = min[2];
            while oz <= max[2] - 8 {
                let block_origin = [ox, oy, oz];
                let mut values = [grid.background; LEAF_VOXELS];
                for lx in 0..8 {
                    for ly in 0..8 {
                        for lz in 0..8 {
                            let c = [ox + lx, oy + ly, oz + lz];
                            let inside =
                                (0..3).all(|axis| c[axis] >= min[axis] && c[axis] < max[axis]);
                            let offset = ((lx as usize) << 6) | ((ly as usize) << 3) | lz as usize;
                            let value = if inside {
                                let old = grid.get_value(c);
                                let neighbours = [
                                    grid.get_value([c[0] - 1, c[1], c[2]]),
                                    grid.get_value([c[0] + 1, c[1], c[2]]),
                                    grid.get_value([c[0], c[1] - 1, c[2]]),
                                    grid.get_value([c[0], c[1] + 1, c[2]]),
                                    grid.get_value([c[0], c[1], c[2] - 1]),
                                    grid.get_value([c[0], c[1], c[2] + 1]),
                                ];
                                let average =
                                    neighbours.iter().sum::<f32>() / neighbours.len() as f32;
                                let blended = old + strength * (average - old);
                                match grid.class {
                                    VdbClass::LevelSet => {
                                        blended.clamp(-grid.background, grid.background)
                                    }
                                    VdbClass::FogVolume => blended.max(0.0),
                                }
                            } else {
                                grid.get_value(c)
                            };
                            values[offset] = value;
                        }
                    }
                }
                match grid.class {
                    VdbClass::LevelSet => push_level_block(
                        &mut leaves,
                        &mut tiles,
                        block_origin,
                        &values,
                        grid.background,
                    ),
                    VdbClass::FogVolume => {
                        push_fog_block(&mut leaves, &mut tiles, block_origin, &values, 1e-4)
                    }
                }
                oz += 8;
            }
            oy += 8;
        }
        ox += 8;
    }
    grid_with(grid, leaves, tiles)
}

/// Laplacian smoothing over the active box: each iteration blends every voxel
/// toward the average of its six neighbours by `strength`.
pub fn smooth(grid: &VdbGrid, iterations: i32, strength: f32) -> VdbGrid {
    let iterations = iterations.clamp(1, 8);
    let strength = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let Some((lo, hi)) = grid.active_bbox() else {
        return grid_with(grid, BTreeMap::new(), Vec::new());
    };
    let pad = iterations + 1;
    let min = [lo[0] - pad, lo[1] - pad, lo[2] - pad];
    let max = [hi[0] + pad + 1, hi[1] + pad + 1, hi[2] + pad + 1];
    // Align the processing box to leaf block boundaries.
    let min = [min[0] & !7, min[1] & !7, min[2] & !7];
    let max = align_ceil8(max);
    let mut current = grid.clone();
    for _ in 0..iterations {
        current = smooth_once(&current, min, max, strength);
    }
    current
}

fn align_ceil8(c: [i32; 3]) -> [i32; 3] {
    [(c[0] + 7) & !7, (c[1] + 7) & !7, (c[2] + 7) & !7]
}

/// VDB Smooth node entry point.
pub fn smooth_geometry(inputs: &[Option<&Geometry>], p: &crate::nodes::Values) -> Geometry {
    clear_last_error();
    let grid = match input_grid(inputs, 0, "", "VDB Smooth") {
        Ok(grid) => grid,
        Err(message) => return error_geometry(message),
    };
    vdb_geometry(smooth(grid, p.iv(S_ITERATIONS), p.f(S_STRENGTH)))
}

// ---- VDB Resample --------------------------------------------------------------

/// Resample onto a new voxel size by world-space trilinear sampling, keeping
/// the class, background and world bounds of the active region.
pub fn resample(grid: &VdbGrid, voxel: f32) -> Result<VdbGrid, String> {
    const NODE: &str = "VDB Resample";
    if !voxel.is_finite() || voxel <= 0.0 {
        return Err(format!(
            "{NODE}: Voxel size must be a finite number above 0."
        ));
    }
    let voxel = voxel.clamp(0.002, 4.0);
    let Some((world_min, world_max)) = grid.world_bbox() else {
        return Ok(VdbGrid {
            name: grid.name.clone(),
            class: grid.class,
            background: grid.background,
            transform: VdbTransform::uniform(voxel, grid.transform.origin),
            leaves: Vec::new(),
            tiles: Vec::new(),
        });
    };
    let origin = world_min - Vec3::splat(voxel);
    let max_index = ((world_max + Vec3::splat(voxel) - origin) / voxel).ceil();
    let max_index = [
        max_index.x.max(0.0) as i32,
        max_index.y.max(0.0) as i32,
        max_index.z.max(0.0) as i32,
    ];
    let counts = [max_index[0] + 1, max_index[1] + 1, max_index[2] + 1];
    let total = counts[0] as i64 * counts[1] as i64 * counts[2] as i64;
    if total > MAX_GRID_VOXELS {
        return Err(format!(
            "{NODE}: a {voxel} voxel size needs {total} voxels, above the {MAX_GRID_VOXELS} voxel cap; use a larger voxel size."
        ));
    }
    let mut leaves = BTreeMap::new();
    let mut tiles = Vec::new();
    let mut ox = 0;
    while ox < counts[0] {
        let mut oy = 0;
        while oy < counts[1] {
            let mut oz = 0;
            while oz < counts[2] {
                let block_origin = [ox, oy, oz];
                let mut values = [0.0f32; LEAF_VOXELS];
                for lx in 0..8 {
                    for ly in 0..8 {
                        for lz in 0..8 {
                            let c = [ox + lx, oy + ly, oz + lz];
                            let p =
                                origin + Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) * voxel;
                            let sample = grid.sample_world(p);
                            let offset = ((lx as usize) << 6) | ((ly as usize) << 3) | lz as usize;
                            values[offset] = match grid.class {
                                VdbClass::LevelSet => {
                                    sample.clamp(-grid.background, grid.background)
                                }
                                VdbClass::FogVolume => sample.max(0.0),
                            };
                        }
                    }
                }
                match grid.class {
                    VdbClass::LevelSet => push_level_block(
                        &mut leaves,
                        &mut tiles,
                        block_origin,
                        &values,
                        grid.background,
                    ),
                    VdbClass::FogVolume => {
                        push_fog_block(&mut leaves, &mut tiles, block_origin, &values, 1e-4)
                    }
                }
                oz += 8;
            }
            oy += 8;
        }
        ox += 8;
    }
    let header = VdbGrid {
        name: grid.name.clone(),
        class: grid.class,
        background: grid.background,
        transform: VdbTransform::uniform(voxel, origin),
        leaves: Vec::new(),
        tiles: Vec::new(),
    };
    Ok(grid_with(&header, leaves, tiles))
}

/// VDB Resample node entry point.
pub fn resample_geometry(inputs: &[Option<&Geometry>], p: &crate::nodes::Values) -> Geometry {
    clear_last_error();
    let grid = match input_grid(inputs, 0, "", "VDB Resample") {
        Ok(grid) => grid,
        Err(message) => return error_geometry(message),
    };
    match resample(grid, p.f(R_VOXEL)) {
        Ok(grid) => vdb_geometry(grid),
        Err(message) => error_geometry(message),
    }
}

// ---- VDB Activate --------------------------------------------------------------

fn world_box_indices(grid: &VdbGrid, center: Vec3, size: Vec3) -> ([i32; 3], [i32; 3]) {
    let half = size.abs() * 0.5;
    let a = grid.transform.world_to_index(center - half);
    let b = grid.transform.world_to_index(center + half);
    let min = [
        a.x.min(b.x).floor() as i32,
        a.y.min(b.y).floor() as i32,
        a.z.min(b.z).floor() as i32,
    ];
    let max = [
        a.x.max(b.x).ceil() as i32,
        a.y.max(b.y).ceil() as i32,
        a.z.max(b.z).ceil() as i32,
    ];
    (min, max)
}

/// Activate voxels of a grid: either the interior of a level set (found by a
/// flood fill of the outside from the padded box boundary) or every voxel in
/// a world-space box. Newly active interior voxels take `-background`, the
/// OpenVDB convention for an inactive interior filled by VDB Activate.
pub fn activate(
    grid: &VdbGrid,
    mode: usize,
    iso: f32,
    center: Vec3,
    size: Vec3,
) -> Result<VdbGrid, String> {
    const NODE: &str = "VDB Activate";
    let Some((lo, hi)) = grid.active_bbox() else {
        return Ok(grid.clone());
    };
    if mode == 0 {
        if grid.class != VdbClass::LevelSet {
            return Err(format!(
                "{NODE}: Level Set Interior needs a level set grid; input 1 is a fog volume."
            ));
        }
        if !(grid.background > 0.0) || !grid.background.is_finite() {
            return Err(format!(
                "{NODE}: the level set needs a positive background value to tell outside from inside."
            ));
        }
        if !iso.is_finite() {
            return Err(format!("{NODE}: Iso value must be a finite number."));
        }
        if let Some(tile) = grid.tiles.iter().find(|tile| {
            tile.dim > LEAF_DIM
                && tile.origin[0] + tile.dim > lo[0]
                && tile.origin[0] <= hi[0]
                && tile.origin[1] + tile.dim > lo[1]
                && tile.origin[1] <= hi[1]
                && tile.origin[2] + tile.dim > lo[2]
                && tile.origin[2] <= hi[2]
        }) {
            let _ = tile;
            return Err(format!(
                "{NODE}: the grid has a large constant tile over the active region; resample it to voxel-size tiles first."
            ));
        }
        let min = [lo[0] - 2, lo[1] - 2, lo[2] - 2];
        let max = [hi[0] + 3, hi[1] + 3, hi[2] + 3];
        let counts = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
        let total = counts[0] as i64 * counts[1] as i64 * counts[2] as i64;
        if total > 2_000_000 {
            return Err(format!(
                "{NODE}: the flood fill needs {total} voxels, above the 2,000,000 voxel cap; resample the grid first."
            ));
        }
        let index = |c: [i32; 3]| -> usize {
            let x = (c[0] - min[0]) as usize;
            let y = (c[1] - min[1]) as usize;
            let z = (c[2] - min[2]) as usize;
            (z * counts[1] as usize + y) * counts[0] as usize + x
        };
        let outside = |c: [i32; 3]| -> bool { grid.get_value(c) > iso };
        // Flood the outside from the box boundary through outside voxels.
        let mut reached = vec![false; total as usize];
        let mut queue: Vec<[i32; 3]> = Vec::new();
        for z in min[2]..max[2] {
            for y in min[1]..max[1] {
                for x in min[0]..max[0] {
                    let on_boundary = x == min[0]
                        || y == min[1]
                        || z == min[2]
                        || x + 1 == max[0]
                        || y + 1 == max[1]
                        || z + 1 == max[2];
                    let c = [x, y, z];
                    if on_boundary && outside(c) {
                        let at = index(c);
                        if !reached[at] {
                            reached[at] = true;
                            queue.push(c);
                        }
                    }
                }
            }
        }
        let mut head = 0;
        while head < queue.len() {
            let c = queue[head];
            head += 1;
            for d in [
                [-1, 0, 0],
                [1, 0, 0],
                [0, -1, 0],
                [0, 1, 0],
                [0, 0, -1],
                [0, 0, 1],
            ] {
                let n = [c[0] + d[0], c[1] + d[1], c[2] + d[2]];
                if n[0] < min[0]
                    || n[0] >= max[0]
                    || n[1] < min[1]
                    || n[1] >= max[1]
                    || n[2] < min[2]
                    || n[2] >= max[2]
                {
                    continue;
                }
                let at = index(n);
                if !reached[at] && outside(n) {
                    reached[at] = true;
                    queue.push(n);
                }
            }
        }
        let inside = |c: [i32; 3]| -> bool {
            if c[0] < min[0]
                || c[0] >= max[0]
                || c[1] < min[1]
                || c[1] >= max[1]
                || c[2] < min[2]
                || c[2] >= max[2]
            {
                return false;
            }
            !reached[index(c)]
        };
        rebuild_activated(
            grid,
            [min[0] & !7, min[1] & !7, min[2] & !7],
            align_ceil8(max),
            &inside,
            grid.background,
            grid.class,
        )
    } else {
        if !center.is_finite() || !size.is_finite() {
            return Err(format!("{NODE}: Center and Size must be finite vectors."));
        }
        let (min, max) = world_box_indices(grid, center, size);
        if max[0] < min[0] || max[1] < min[1] || max[2] < min[2] {
            return Err(format!("{NODE}: Size is too small to cover any voxel."));
        }
        let counts = [
            max[0] - min[0] + 1,
            max[1] - min[1] + 1,
            max[2] - min[2] + 1,
        ];
        let total = counts[0] as i64 * counts[1] as i64 * counts[2] as i64;
        if total > 2_000_000 {
            return Err(format!(
                "{NODE}: the box covers {total} voxels, above the 2,000,000 voxel cap; use a smaller box."
            ));
        }
        let inside = |c: [i32; 3]| -> bool {
            c[0] >= min[0]
                && c[0] <= max[0]
                && c[1] >= min[1]
                && c[1] <= max[1]
                && c[2] >= min[2]
                && c[2] <= max[2]
        };
        rebuild_activated(
            grid,
            [min[0] & !7, min[1] & !7, min[2] & !7],
            align_ceil8([max[0] + 1, max[1] + 1, max[2] + 1]),
            &inside,
            grid.background,
            grid.class,
        )
    }
}

/// Rebuild the leaf blocks covering `[block_min, block_max)`: voxels where
/// `inside` is true become active; blocks with no existing leaf and a uniform
/// inside state become active tiles instead of dense leaves.
fn rebuild_activated(
    grid: &VdbGrid,
    block_min: [i32; 3],
    block_max: [i32; 3],
    inside: &dyn Fn([i32; 3]) -> bool,
    background: f32,
    class: VdbClass,
) -> Result<VdbGrid, String> {
    let mut leaves = BTreeMap::new();
    let mut tiles = Vec::new();
    // Keep tiles that lie wholly outside the rebuilt box (possible in foreign
    // files with 128- or 4096-voxel tiles).
    for tile in &grid.tiles {
        let overlaps = (0..3).all(|axis| {
            tile.origin[axis] < block_max[axis] && tile.origin[axis] + tile.dim > block_min[axis]
        });
        if !overlaps {
            tiles.push(tile.clone());
        }
    }
    let interior_tile = if class == VdbClass::LevelSet {
        -background.abs()
    } else {
        background
    };
    let mut ox = block_min[0];
    while ox < block_max[0] {
        let mut oy = block_min[1];
        while oy < block_max[1] {
            let mut oz = block_min[2];
            while oz < block_max[2] {
                let block_origin = [ox, oy, oz];
                let existing = grid.leaf_at(block_origin).cloned();
                let mut values = [background; LEAF_VOXELS];
                let mut active = vec![0u64; 8];
                let mut all_inside = true;
                let mut any_inside = false;
                let mut uniform = true;
                let mut first = 0.0f32;
                for lx in 0..8 {
                    for ly in 0..8 {
                        for lz in 0..8 {
                            let c = [ox + lx, oy + ly, oz + lz];
                            let offset = ((lx as usize) << 6) | ((ly as usize) << 3) | lz as usize;
                            let is_inside = c >= block_min
                                && c[0] < block_max[0]
                                && c[1] >= block_min[1]
                                && c[1] < block_max[1]
                                && c[2] >= block_min[2]
                                && c[2] < block_max[2]
                                && inside(c);
                            let (mut value, was_active) = match &existing {
                                Some(leaf) => (
                                    leaf.values.get(offset).copied().unwrap_or(background),
                                    mask_on(&leaf.active, offset),
                                ),
                                None => (grid.get_value(c), grid.is_active(c)),
                            };
                            if is_inside && !was_active && value >= background.abs() - 1e-6 {
                                value = interior_tile;
                            }
                            values[offset] = value;
                            if was_active || is_inside {
                                mask_set(&mut active, offset, true);
                            }
                            if offset == 0 {
                                first = value;
                            } else if (value - first).abs() > 1e-6 {
                                uniform = false;
                            }
                            if is_inside {
                                any_inside = true;
                            } else {
                                all_inside = false;
                            }
                        }
                    }
                }
                if existing.is_some() {
                    leaves.insert(
                        block_origin,
                        VdbLeaf {
                            origin: block_origin,
                            values: values.to_vec(),
                            active,
                        },
                    );
                } else if all_inside && uniform {
                    tiles.push(VdbTile {
                        origin: block_origin,
                        dim: LEAF_DIM,
                        value: first,
                        active: true,
                    });
                } else if any_inside || uniform {
                    let mut any_active = false;
                    for word in &active {
                        any_active |= *word != 0;
                    }
                    if any_active {
                        leaves.insert(
                            block_origin,
                            VdbLeaf {
                                origin: block_origin,
                                values: values.to_vec(),
                                active,
                            },
                        );
                    }
                }
                oz += 8;
            }
            oy += 8;
        }
        ox += 8;
    }
    Ok(grid_with(grid, leaves, tiles))
}

/// VDB Activate node entry point.
pub fn activate_geometry(inputs: &[Option<&Geometry>], p: &crate::nodes::Values) -> Geometry {
    clear_last_error();
    let grid = match input_grid(inputs, 0, "", "VDB Activate") {
        Ok(grid) => grid,
        Err(message) => return error_geometry(message),
    };
    let mode = p.ev(A_MODE).min(1);
    match activate(grid, mode, p.f(A_ISO), p.v(A_CENTER), p.v(A_SIZE)) {
        Ok(grid) => vdb_geometry(grid),
        Err(message) => error_geometry(message),
    }
}

// ---- marching tetrahedra polygonisation -----------------------------------------

/// Polygonise a grid at an iso value with marching tetrahedra over Kuhn's
/// six-tetrahedron cube split, so neighbouring cells share face diagonals and
/// a closed field stays watertight. Vertices are shared along grid edges and
/// take their normals from the field gradient.
impl VdbGrid {
    pub fn polygonize(&self, iso: f32) -> Geometry {
        let mut out = Geometry::new();
        let size = self.transform.voxel_size;
        if size.min_element() <= 1e-9 || !iso.is_finite() {
            return out;
        }
        // Nudge the iso level by a tiny fraction of the field scale so a voxel
        // that sits exactly on the surface does not collapse several edge
        // crossings onto one corner, which would drop degenerate triangles and
        // leave holes in the mesh.
        let iso = iso + 1e-6 * self.background.abs().max(1e-3);
        let normal_sign = if self.class == VdbClass::FogVolume {
            -1.0
        } else {
            1.0
        };
        let color = match self.class {
            VdbClass::LevelSet => Vec3::new(0.56, 0.76, 0.97),
            VdbClass::FogVolume => Vec3::new(0.94, 0.90, 0.82),
        };
        let mut cache: HashMap<([i32; 3], [i32; 3]), u32> = HashMap::new();
        let mut visited: HashSet<[i32; 3]> = HashSet::new();
        let mut indices: Vec<u32> = Vec::new();
        const PERMUTATIONS: [[usize; 3]; 6] = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for leaf in &self.leaves {
            let origin = leaf.origin;
            for bx in -1..8i32 {
                for by in -1..8i32 {
                    for bz in -1..8i32 {
                        let base = [origin[0] + bx, origin[1] + by, origin[2] + bz];
                        if !visited.insert(base) {
                            continue;
                        }
                        let mut corner_values = [0.0f32; 8];
                        let mut low = f32::INFINITY;
                        let mut high = f32::NEG_INFINITY;
                        for x in 0..2 {
                            for y in 0..2 {
                                for z in 0..2 {
                                    let value =
                                        self.get_value([base[0] + x, base[1] + y, base[2] + z]);
                                    corner_values[((x as usize) << 2)
                                        | ((y as usize) << 1)
                                        | (z as usize)] = value;
                                    low = low.min(value);
                                    high = high.max(value);
                                }
                            }
                        }
                        if !(low < iso && high >= iso) {
                            continue;
                        }
                        for permutation in PERMUTATIONS {
                            let mut offsets = [[0i32; 3]; 4];
                            offsets[1][permutation[0]] = 1;
                            offsets[2][permutation[0]] = 1;
                            offsets[2][permutation[1]] = 1;
                            offsets[3] = [1, 1, 1];
                            let mut coords = [[0i32; 3]; 4];
                            let mut vals = [0.0f32; 4];
                            for (i, offset) in offsets.iter().enumerate() {
                                coords[i] = [
                                    base[0] + offset[0],
                                    base[1] + offset[1],
                                    base[2] + offset[2],
                                ];
                                let corner = ((offset[0] as usize) << 2)
                                    | ((offset[1] as usize) << 1)
                                    | (offset[2] as usize);
                                vals[i] = corner_values[corner];
                            }
                            let mut ins = [0usize; 4];
                            let mut outs = [0usize; 4];
                            let mut ins_count = 0usize;
                            let mut outs_count = 0usize;
                            for (i, value) in vals.iter().enumerate() {
                                if *value < iso {
                                    ins[ins_count] = i;
                                    ins_count += 1;
                                } else {
                                    outs[outs_count] = i;
                                    outs_count += 1;
                                }
                            }
                            if ins_count == 0 || ins_count == 4 {
                                continue;
                            }
                            let mut vertex =
                                |a: usize,
                                 b: usize,
                                 out: &mut Geometry,
                                 cache: &mut HashMap<([i32; 3], [i32; 3]), u32>,
                                 indices: &mut Vec<u32>| {
                                    let key = if coords[a] < coords[b] {
                                        (coords[a], coords[b])
                                    } else {
                                        (coords[b], coords[a])
                                    };
                                    if let Some(index) = cache.get(&key) {
                                        return *index;
                                    }
                                    let wa = self.transform.index_to_world(coords[a]);
                                    let wb = self.transform.index_to_world(coords[b]);
                                    let denom = vals[b] - vals[a];
                                    let t = if denom.abs() > 1e-12 {
                                        ((iso - vals[a]) / denom).clamp(0.0, 1.0)
                                    } else {
                                        0.5
                                    };
                                    let position = wa.lerp(wb, t);
                                    let gradient = self.gradient_world(position);
                                    let normal = (gradient.normalize_or_zero() * normal_sign)
                                        .normalize_or_zero();
                                    let index = out.positions.len() as u32;
                                    out.positions.push(position);
                                    out.normals.push(normal);
                                    out.colors.push(color);
                                    out.pscale.push(1.0);
                                    cache.insert(key, index);
                                    index
                                };
                            let mut push_triangle =
                                |mut a: u32,
                                 mut b: u32,
                                 mut c: u32,
                                 out: &Geometry,
                                 indices: &mut Vec<u32>| {
                                    let pa = out.positions[a as usize];
                                    let pb = out.positions[b as usize];
                                    let pc = out.positions[c as usize];
                                    if a == b || b == c || a == c {
                                        return;
                                    }
                                    let face = (pb - pa).cross(pc - pa);
                                    let avg = out.normals[a as usize]
                                        + out.normals[b as usize]
                                        + out.normals[c as usize];
                                    if avg.length_squared() > 1e-12 && face.dot(avg) < 0.0 {
                                        std::mem::swap(&mut b, &mut c);
                                    }
                                    indices.extend_from_slice(&[a, b, c]);
                                };
                            if ins_count == 2 {
                                let v00 =
                                    vertex(ins[0], outs[0], &mut out, &mut cache, &mut indices);
                                let v10 =
                                    vertex(ins[1], outs[0], &mut out, &mut cache, &mut indices);
                                let v11 =
                                    vertex(ins[1], outs[1], &mut out, &mut cache, &mut indices);
                                let v01 =
                                    vertex(ins[0], outs[1], &mut out, &mut cache, &mut indices);
                                push_triangle(v00, v10, v11, &out, &mut indices);
                                push_triangle(v00, v11, v01, &out, &mut indices);
                            } else {
                                let center = if ins_count == 1 { ins[0] } else { outs[0] };
                                let mut ring = [0usize; 3];
                                let mut count = 0usize;
                                for (i, _) in vals.iter().enumerate() {
                                    if i != center {
                                        ring[count] = i;
                                        count += 1;
                                    }
                                }
                                let v0 =
                                    vertex(center, ring[0], &mut out, &mut cache, &mut indices);
                                let v1 =
                                    vertex(center, ring[1], &mut out, &mut cache, &mut indices);
                                let v2 =
                                    vertex(center, ring[2], &mut out, &mut cache, &mut indices);
                                push_triangle(v0, v1, v2, &out, &mut indices);
                            }
                        }
                    }
                }
            }
        }
        // Fill normals at vertices where the gradient vanished from the faces.
        let mut accum = vec![Vec3::ZERO; out.positions.len()];
        for tri in indices.chunks_exact(3) {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let face =
                (out.positions[b] - out.positions[a]).cross(out.positions[c] - out.positions[a]);
            accum[a] += face;
            accum[b] += face;
            accum[c] += face;
        }
        for (index, normal) in out.normals.iter_mut().enumerate() {
            if normal.length_squared() < 1e-10 {
                *normal = accum[index].normalize_or_zero();
            }
        }
        out.indices = indices;
        let tris = out.indices.len() / 3;
        out.detail_attributes
            .floats
            .insert("vdb_converted_tris".to_string(), vec![tris as f32]);
        out.detail_attributes.floats.insert(
            "vdb_converted_points".to_string(),
            vec![out.positions.len() as f32],
        );
        out.detail_attributes
            .strings
            .insert("vdb_name".to_string(), vec![self.name.clone()]);
        out.detail_attributes.strings.insert(
            "vdb_class".to_string(),
            vec![self.class.label().to_string()],
        );
        out
    }
}

/// Convert VDB node entry point.
pub fn convert_geometry(inputs: &[Option<&Geometry>], p: &crate::nodes::Values) -> Geometry {
    clear_last_error();
    let mode = p.ev(V_MODE).min(1);
    let geometry = inputs.first().copied().flatten();
    if mode == 0 {
        let grid = match input_grid(inputs, 0, p.string(V_NAME), "Convert VDB") {
            Ok(grid) => grid,
            Err(message) => return error_geometry(message),
        };
        let iso = p.f(V_ISO);
        if !iso.is_finite() {
            return error_geometry("Convert VDB: Iso value must be a finite number.".to_string());
        }
        let mut out = grid.polygonize(iso);
        if out.indices.is_empty() {
            record_error(format!(
                "Convert VDB: the surface at iso {iso} has no polygons; check Iso value or the grid data."
            ));
            out.detail_attributes.strings.insert(
                "vdb_error".to_string(),
                vec![format!("no polygons at iso {iso}")],
            );
        }
        return out;
    }
    // Polygons to VDB.
    let Some(geometry) = geometry else {
        return error_geometry(
            "Convert VDB: connect a mesh or point cloud on input 1.".to_string(),
        );
    };
    let class = VdbClass::from_label(CLASS_OPTIONS[p.ev(V_CLASS).min(1)]);
    let name = p.string(V_NAME);
    let voxel = p.f(V_VOXEL);
    let voxel = if voxel.is_finite() && voxel > 0.0 {
        voxel
    } else {
        0.08
    };
    match from_polygons(Some(geometry), class, name, voxel, 3, 2.0, 0.0) {
        Ok(grid) => vdb_geometry(grid),
        Err(message) => error_geometry(message.replace("VDB from Polygons", "Convert VDB")),
    }
}

// ---- viewport / still render preview --------------------------------------------

fn fog_ramp(t: f32) -> Vec3 {
    let t = t.clamp(0.0, 1.0);
    let deep = Vec3::new(0.04, 0.16, 0.30);
    let mid = Vec3::new(0.20, 0.66, 0.88);
    let light = Vec3::new(0.88, 0.97, 1.0);
    if t < 0.5 {
        deep.lerp(mid, t * 2.0)
    } else {
        mid.lerp(light, (t - 0.5) * 2.0)
    }
}

fn level_ramp(t: f32) -> Vec3 {
    let t = t.clamp(-1.0, 1.0);
    let surface = Vec3::new(0.93, 0.95, 0.98);
    let inside = Vec3::new(0.12, 0.32, 0.78);
    let outside = Vec3::new(0.95, 0.55, 0.20);
    if t < 0.0 {
        surface.lerp(inside, -t)
    } else {
        surface.lerp(outside, t)
    }
}

/// Three orthogonal slice planes through the centre of the active box, with
/// each shown cell coloured by the field value. Fog uses a density ramp;
/// level sets use a blue (inside) to orange (outside) ramp over the narrow
/// band.
pub fn slice_preview(grid: &VdbGrid) -> Geometry {
    let mut out = Geometry::new();
    let Some((min, max)) = grid.active_bbox() else {
        return out;
    };
    let size = grid.transform.voxel_size;
    if size.min_element() <= 1e-9 {
        return out;
    }
    let peak = if grid.class == VdbClass::FogVolume {
        grid.active_peak().max(1e-6)
    } else {
        grid.background.abs().max(1e-6)
    };
    let is_fog = grid.class == VdbClass::FogVolume;
    let threshold = if is_fog { peak * 0.025 } else { f32::INFINITY };
    let mut quad = |out: &mut Geometry, corners: [Vec3; 4], normal: Vec3, color: Vec3| {
        let base = out.positions.len() as u32;
        for corner in corners {
            out.positions.push(corner);
            out.normals.push(normal);
            out.colors.push(color);
            out.pscale.push(1.0);
        }
        out.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    };
    for axis in 0..3 {
        let u_axis = (axis + 1) % 3;
        let v_axis = (axis + 2) % 3;
        let plane = (min[axis] + max[axis]) / 2;
        let span_u = max[u_axis] - min[u_axis] + 1;
        let span_v = max[v_axis] - min[v_axis] + 1;
        let step_u = ((span_u as f32) / 40.0).ceil().max(1.0) as i32;
        let step_v = ((span_v as f32) / 40.0).ceil().max(1.0) as i32;
        let mut u = min[u_axis];
        while u <= max[u_axis] {
            let mut v = min[v_axis];
            while v <= max[v_axis] {
                let u_end = (u + step_u).min(max[u_axis] + 1);
                let v_end = (v + step_v).min(max[v_axis] + 1);
                let mut coord = |uu: i32, vv: i32| -> [i32; 3] {
                    let mut c = [0i32; 3];
                    c[axis] = plane;
                    c[u_axis] = uu;
                    c[v_axis] = vv;
                    c
                };
                let c00 = coord(u, v);
                let c10 = coord(u_end, v);
                let c01 = coord(u, v_end);
                let c11 = coord(u_end, v_end);
                let v00 = grid.get_value(c00);
                let v10 = grid.get_value(c10);
                let v01 = grid.get_value(c01);
                let v11 = grid.get_value(c11);
                let average = (v00 + v10 + v01 + v11) * 0.25;
                let show = if is_fog {
                    v00.max(v10).max(v01).max(v11) > threshold
                } else {
                    [v00, v10, v01, v11]
                        .iter()
                        .any(|value| value.abs() < peak * 0.999)
                };
                if show {
                    let color = if is_fog {
                        fog_ramp(average / peak)
                    } else {
                        level_ramp(average / peak)
                    };
                    let mut normal = [0.0f32; 3];
                    normal[axis] = 1.0;
                    let world = |c: [i32; 3]| grid.transform.index_to_world(c);
                    quad(
                        &mut out,
                        [world(c00), world(c10), world(c11), world(c01)],
                        Vec3::from_array(normal),
                        color,
                    );
                }
                v += step_v;
            }
            u += step_u;
        }
    }
    out.detail_attributes
        .strings
        .insert("vdb_preview".to_string(), vec!["slices".to_string()]);
    out
}

/// Preview geometry for a VDB-bearing `Geometry`: the zero iso-surface of a
/// level set, the half-peak iso-surface of a fog volume and three orthogonal
/// slice planes coloured by the field. Used by `Geometry::display_proxy`, so
/// the wgpu viewport, the browser view and the CPU still renderer all draw
/// the same preview.
pub fn preview_geometry(geometry: &Geometry) -> Option<Geometry> {
    let grid = geometry.vdbs.first()?;
    let mut out = Geometry::new();
    let mut mesh = match grid.class {
        VdbClass::LevelSet => grid.polygonize(0.0),
        VdbClass::FogVolume => {
            let peak = grid.active_peak();
            if peak > 1e-6 {
                grid.polygonize(peak * 0.5)
            } else {
                Geometry::new()
            }
        }
    };
    let slices = slice_preview(grid);
    let base = out.positions.len() as u32;
    out.positions.append(&mut mesh.positions);
    out.normals.append(&mut mesh.normals);
    out.colors.append(&mut mesh.colors);
    out.pscale.append(&mut mesh.pscale);
    let mesh_indices: Vec<u32> = mesh.indices.iter().map(|index| index + base).collect();
    out.indices = mesh_indices;
    let slice_base = out.positions.len() as u32;
    out.positions.extend_from_slice(&slices.positions);
    out.normals.extend_from_slice(&slices.normals);
    out.colors.extend_from_slice(&slices.colors);
    out.pscale.extend_from_slice(&slices.pscale);
    out.indices
        .extend(slices.indices.iter().map(|index| index + slice_base));
    if out.positions.is_empty() {
        return None;
    }
    out.detail_attributes
        .strings
        .insert("vdb_preview".to_string(), vec!["slices".to_string()]);
    Some(out)
}

// ---- world-space box for the preview --------------------------------------------

impl VdbGrid {
    /// World position of the centre of voxel index `c`.
    pub fn voxel_center(&self, c: [i32; 3]) -> Vec3 {
        self.transform.index_to_world(c)
    }
}

/// Shared sample shapes for the VDB tests in this module and in `vdb_io`.
#[cfg(test)]
pub(crate) mod tests_support {
    use crate::geometry;

    pub fn torus() -> crate::geometry::Geometry {
        geometry::torus_mesh(1.0, 0.35, 24, 12)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry;

    fn cube_torus() -> Geometry {
        geometry::torus_mesh(1.0, 0.35, 24, 12)
    }

    #[test]
    fn sphere_level_set_is_sparse_narrow_band_with_negative_interior() {
        let grid = sphere_grid(Vec3::ZERO, 1.0, 0.08, VdbClass::LevelSet, "surface", 3)
            .expect("sphere grid");
        assert_eq!(grid.class, VdbClass::LevelSet);
        assert!((grid.background - 0.24).abs() < 1e-6, "background is band");
        let active = grid.active_count();
        // The narrow band is a shell, far fewer voxels than the full box.
        let (lo, hi) = grid.active_bbox().expect("active bbox");
        let box_voxels =
            (hi[0] - lo[0] + 1) as u64 * (hi[1] - lo[1] + 1) as u64 * (hi[2] - lo[2] + 1) as u64;
        assert!(active > 500, "the band has active voxels: {active}");
        assert!(
            active * 2 < box_voxels,
            "the band is sparse: {active} active in {box_voxels} bbox voxels"
        );
        // Sparse leaf storage: only leaf blocks near the surface exist.
        assert!(grid.leaves.len() < 200, "leaves {}", grid.leaves.len());
        assert!(!grid.tiles.is_empty(), "interior is stored as tiles");
        // Sampling near the centre is negative, outside is positive background.
        assert!(grid.sample_world(Vec3::ZERO) < -0.1, "centre inside");
        assert!(grid.sample_world(Vec3::new(2.0, 0.0, 0.0)) > 0.2, "outside");
        // The zero crossing lies on the sphere radius.
        let r = 1.0;
        let on = grid.sample_world(Vec3::new(r, 0.0, 0.0));
        assert!(on.abs() < 0.1, "surface value at radius {on}");
        // Gradient points outward with unit length in the band.
        let g = grid.gradient_world(Vec3::new(r, 0.0, 0.0));
        assert!(g.x > 0.5, "gradient points outward: {g:?}");
        assert!((g.length() - 1.0).abs() < 0.3, "unit gradient: {g:?}");
    }

    #[test]
    fn fog_sphere_is_sparse_and_solid_inside() {
        let grid = sphere_grid(Vec3::ZERO, 1.0, 0.08, VdbClass::FogVolume, "density", 3)
            .expect("fog grid");
        assert_eq!(grid.class, VdbClass::FogVolume);
        assert_eq!(grid.background, 0.0);
        assert!(grid.sample_world(Vec3::ZERO) > 0.95, "solid inside");
        assert!(
            grid.sample_world(Vec3::new(1.5, 0.0, 0.0)) < 0.05,
            "empty outside"
        );
        assert!(
            grid.tiles
                .iter()
                .any(|tile| tile.active && tile.value > 0.99),
            "the solid interior is an active tile, not dense leaves"
        );
        assert!(grid.active_count() > 1000);
    }

    #[test]
    fn from_polygons_mesh_makes_a_signed_level_set_and_fog() {
        let cube = geometry::box_mesh(Vec3::splat(2.0), 1);
        let level = from_polygons(Some(&cube), VdbClass::LevelSet, "surface", 0.1, 3, 2.0, 0.0)
            .expect("level set from cube");
        assert!(level.sample_world(Vec3::ZERO) < -0.25, "inside is negative");
        assert!(
            level.sample_world(Vec3::new(1.2, 0.0, 0.0)) > 0.1,
            "outside is positive"
        );
        assert!(
            level.sample_world(Vec3::new(1.0, 0.0, 0.0)).abs() < 0.12,
            "surface near 1.0"
        );
        let fog = from_polygons(
            Some(&cube),
            VdbClass::FogVolume,
            "density",
            0.1,
            3,
            2.0,
            0.0,
        )
        .expect("fog from cube");
        assert!(fog.sample_world(Vec3::ZERO) > 0.95, "solid fog inside");
        assert!(
            fog.sample_world(Vec3::new(1.15, 0.0, 0.0)) > 0.05,
            "falloff outside"
        );
        assert!(
            fog.sample_world(Vec3::new(2.2, 0.0, 0.0)) < 0.01,
            "empty far outside"
        );
        assert!(
            fog.tiles.iter().any(|tile| tile.active),
            "solid interior tile"
        );
    }

    #[test]
    fn from_polygons_point_cloud_makes_blobs() {
        let mut points = Geometry::new();
        points.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        points.add_point(Vec3::new(1.5, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        let fog = from_polygons(
            Some(&points),
            VdbClass::FogVolume,
            "density",
            0.08,
            3,
            2.0,
            0.2,
        )
        .expect("point fog");
        assert!(fog.sample_world(Vec3::ZERO) > 0.95, "dense at the point");
        assert!(
            fog.sample_world(Vec3::new(0.75, 0.0, 0.0)) < 0.01,
            "gap between points"
        );
        let level = from_polygons(
            Some(&points),
            VdbClass::LevelSet,
            "surface",
            0.08,
            3,
            2.0,
            0.2,
        )
        .expect("point level set");
        assert!(
            level.sample_world(Vec3::ZERO) < -0.1,
            "inside a point sphere"
        );
        assert!(
            level.sample_world(Vec3::new(0.35, 0.0, 0.0)) > 0.05,
            "outside the sphere"
        );
    }

    #[test]
    fn from_polygons_reports_missing_input_and_cap() {
        assert!(from_polygons(None, VdbClass::LevelSet, "s", 0.1, 3, 2.0, 0.0).is_err());
        let empty = Geometry::new();
        let error = from_polygons(Some(&empty), VdbClass::LevelSet, "s", 0.1, 3, 2.0, 0.0)
            .expect_err("empty input");
        assert!(error.contains("empty"), "{error}");
        let cube = geometry::box_mesh(Vec3::splat(10.0), 1);
        let error = from_polygons(Some(&cube), VdbClass::LevelSet, "s", 0.01, 3, 2.0, 0.0)
            .expect_err("tiny voxel should hit the cap");
        assert!(error.contains("cap"), "{error}");
        let values = crate::nodes::Values(vec![
            crate::nodes::Value::Enum(0),
            crate::nodes::Value::Text("surface".into()),
            crate::nodes::Value::Float(0.1),
            crate::nodes::Value::Int(3),
            crate::nodes::Value::Float(2.0),
            crate::nodes::Value::Float(0.1),
        ]);
        let out = from_polygons_geometry(&[None], &values);
        assert!(out.vdbs.is_empty());
        assert!(last_error().is_some_and(|message| message.contains("input 1")));
        assert!(out.detail_attributes.strings.contains_key("vdb_error"));
    }

    #[test]
    fn combine_csg_union_intersection_and_difference() {
        let a = sphere_grid(
            Vec3::new(-0.45, 0.0, 0.0),
            0.6,
            0.08,
            VdbClass::LevelSet,
            "a",
            3,
        )
        .expect("a");
        let b = sphere_grid(
            Vec3::new(0.45, 0.0, 0.0),
            0.6,
            0.08,
            VdbClass::LevelSet,
            "b",
            3,
        )
        .expect("b");
        let union = combine(&a, &b, CombineOp::Union).expect("union");
        let intersection = combine(&a, &b, CombineOp::Intersection).expect("intersection");
        let difference = combine(&a, &b, CombineOp::Difference).expect("difference");
        assert_eq!(union.class, VdbClass::LevelSet);
        assert_eq!(intersection.class, VdbClass::LevelSet);
        assert_eq!(difference.class, VdbClass::LevelSet);
        // Union covers both lobes, intersection only the middle.
        assert!(union.sample_world(Vec3::new(-0.8, 0.0, 0.0)) < 0.0);
        assert!(union.sample_world(Vec3::new(0.8, 0.0, 0.0)) < 0.0);
        assert!(
            intersection.sample_world(Vec3::new(0.0, 0.0, 0.0)) < 0.0,
            "overlap inside"
        );
        assert!(
            intersection.sample_world(Vec3::new(-0.8, 0.0, 0.0)) > 0.0,
            "outside overlap"
        );
        // Difference keeps A's left part and cuts the overlap.
        assert!(
            difference.sample_world(Vec3::new(-0.8, 0.0, 0.0)) < 0.0,
            "A only stays"
        );
        assert!(
            difference.sample_world(Vec3::new(0.0, 0.0, 0.0)) > 0.0,
            "overlap removed"
        );
        assert!(
            difference.sample_world(Vec3::new(0.8, 0.0, 0.0)) > 0.0,
            "B removed"
        );
        assert!(union.active_count() > a.active_count().max(b.active_count()));
        assert!(intersection.active_count() < a.active_count().min(b.active_count()));
    }

    #[test]
    fn combine_fog_union_intersection_difference_sum_and_max() {
        let mut a = VdbGrid::new("fog", VdbClass::FogVolume, 0.0, 0.1, Vec3::ZERO);
        let mut b = VdbGrid::new("fog", VdbClass::FogVolume, 0.0, 0.1, Vec3::ZERO);
        // Two overlapping boxes of constant density built from leaves.
        for x in 0..10 {
            for y in 0..10 {
                for z in 0..10 {
                    a.set_value_active([x, y, z], 0.4);
                }
            }
        }
        for x in 5..15 {
            for y in 0..10 {
                for z in 0..10 {
                    b.set_value_active([x, y, z], 0.7);
                }
            }
        }
        let sample =
            |grid: &VdbGrid, c: [i32; 3]| grid.sample_world(grid.transform.index_to_world(c));
        let union = combine(&a, &b, CombineOp::Union).expect("union");
        assert!((sample(&union, [2, 2, 2]) - 0.4).abs() < 1e-4);
        assert!((sample(&union, [12, 2, 2]) - 0.7).abs() < 1e-4);
        assert!(
            (sample(&union, [7, 2, 2]) - 0.7).abs() < 1e-4,
            "union takes the max"
        );
        let inter = combine(&a, &b, CombineOp::Intersection).expect("intersection");
        assert!(
            (sample(&inter, [7, 2, 2]) - 0.4).abs() < 1e-4,
            "intersection takes the min"
        );
        assert!(
            sample(&inter, [2, 2, 2]).abs() < 1e-3,
            "outside intersection is empty"
        );
        let diff = combine(&a, &b, CombineOp::Difference).expect("difference");
        assert!(
            (sample(&diff, [2, 2, 2]) - 0.4).abs() < 1e-4,
            "A only remains"
        );
        assert!(sample(&diff, [7, 2, 2]).abs() < 1e-3, "overlap is removed");
        let sum = combine(&a, &b, CombineOp::Sum).expect("sum");
        assert!((sample(&sum, [7, 2, 2]) - 1.1).abs() < 1e-4, "sum adds");
        let max = combine(&a, &b, CombineOp::Max).expect("max");
        assert!(
            (sample(&max, [7, 2, 2]) - 0.7).abs() < 1e-4,
            "max takes the larger"
        );
        assert_eq!(sum.class, VdbClass::FogVolume);
        assert_eq!(sum.background, 0.0);
    }

    #[test]
    fn combine_requires_both_inputs_and_finds_them_by_socket() {
        let cube = geometry::box_mesh(Vec3::splat(1.0), 1);
        let a = from_polygons(Some(&cube), VdbClass::LevelSet, "a", 0.2, 3, 2.0, 0.0).unwrap();
        let geo = vdb_geometry(a);
        let values = crate::nodes::Values(vec![crate::nodes::Value::Enum(0)]);
        let out = combine_geometry(&[Some(&geo), None], &values);
        assert!(out.vdbs.is_empty());
        assert!(
            last_error().is_some_and(|message| message.contains("input 2")),
            "{:?}",
            last_error()
        );
        let out = combine_geometry(&[None, Some(&geo)], &values);
        assert!(out.vdbs.is_empty());
        assert!(last_error().is_some_and(|message| message.contains("input 1")));
        let out = combine_geometry(&[Some(&geo), Some(&geo)], &values);
        assert_eq!(out.vdbs.len(), 1);
    }

    #[test]
    fn smooth_reduces_roughness_and_keeps_the_level_set_sign() {
        // A noisy fog sphere: the dipoles average out over iterations.
        let base =
            sphere_grid(Vec3::ZERO, 0.6, 0.08, VdbClass::FogVolume, "density", 3).expect("fog");
        let mut noisy = base.clone();
        for leaf in &mut noisy.leaves {
            for (offset, value) in leaf.values.iter_mut().enumerate() {
                let local = offset_to_local(offset);
                let checker = if (local[0] + local[1] + local[2]) % 2 == 0 {
                    0.18
                } else {
                    -0.12
                };
                *value = (*value + checker).clamp(0.0, 1.5);
            }
        }
        let variation = |grid: &VdbGrid| -> f32 {
            let mut total = 0.0;
            let (lo, hi) = grid.active_bbox().unwrap();
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        let c = [x, y, z];
                        let v = grid.get_value(c);
                        let dx = (grid.get_value([x + 1, y, z]) - v).abs();
                        let dy = (grid.get_value([x, y + 1, z]) - v).abs();
                        let dz = (grid.get_value([x, y, z + 1]) - v).abs();
                        total += dx + dy + dz;
                    }
                }
            }
            total
        };
        let before = variation(&noisy);
        let smoothed = smooth(&noisy, 3, 0.6);
        let after = variation(&smoothed);
        assert!(
            after < before,
            "smooth reduces variation: {after} vs {before}"
        );
        assert_eq!(smoothed.name, "density");
        assert_eq!(smoothed.class, VdbClass::FogVolume);
        assert!(smoothed.sample_world(Vec3::ZERO) > 0.8);

        let level =
            sphere_grid(Vec3::ZERO, 0.8, 0.08, VdbClass::LevelSet, "surface", 3).expect("level");
        let smoothed = smooth(&level, 2, 0.5);
        assert!(
            smoothed.sample_world(Vec3::ZERO) < -0.2,
            "still inside negative"
        );
        assert!(
            smoothed.sample_world(Vec3::new(1.6, 0.0, 0.0)) > 0.2,
            "still outside positive"
        );
        assert!(smoothed.sample_world(Vec3::new(0.8, 0.0, 0.0)).abs() < 0.15);
    }

    #[test]
    fn resample_changes_voxel_size_and_keeps_the_field() {
        let level =
            sphere_grid(Vec3::ZERO, 0.8, 0.05, VdbClass::LevelSet, "surface", 3).expect("level");
        let coarse = resample(&level, 0.12).expect("coarse");
        assert!((coarse.transform.voxel_size.x - 0.12).abs() < 1e-6);
        assert!(
            coarse.active_count() < level.active_count(),
            "coarser grid has fewer active voxels: {} vs {}",
            coarse.active_count(),
            level.active_count()
        );
        assert!(coarse.sample_world(Vec3::ZERO) < -0.1, "still inside");
        assert!(
            coarse.sample_world(Vec3::new(0.8, 0.0, 0.0)).abs() < 0.18,
            "surface radius kept"
        );
        assert!(
            coarse.sample_world(Vec3::new(1.4, 0.0, 0.0)) > 0.1,
            "still outside"
        );
        // The world bounds stay put.
        let (lo_a, hi_a) = level.world_bbox().unwrap();
        let (lo_b, hi_b) = coarse.world_bbox().unwrap();
        assert!(
            (lo_a - lo_b).length() < 0.25,
            "bounds kept: {lo_a} vs {lo_b}"
        );
        assert!((hi_a - hi_b).length() < 0.25);
        let error = resample(&level, 0.002).expect_err("tiny voxel cap");
        assert!(error.contains("cap"), "{error}");
        assert!(resample(&level, 0.0).is_err());
        // Fog resampling keeps the density.
        let fog = sphere_grid(Vec3::ZERO, 0.6, 0.06, VdbClass::FogVolume, "density", 3).unwrap();
        let fog2 = resample(&fog, 0.1).unwrap();
        assert!(fog2.sample_world(Vec3::ZERO) > 0.9);
        assert!(fog2.sample_world(Vec3::new(1.0, 0.0, 0.0)) < 0.1);
    }

    #[test]
    fn activate_fills_the_interior_or_a_box() {
        let level =
            sphere_grid(Vec3::ZERO, 1.0, 0.08, VdbClass::LevelSet, "surface", 3).expect("level");
        let before = level.active_count();
        let filled = activate(&level, 0, 0.0, Vec3::ZERO, Vec3::ONE).expect("activate interior");
        let after = filled.active_count();
        assert!(after > before, "interior activated: {after} vs {before}");
        // The interior is negative and active; the surface band keeps its values.
        assert!(
            filled.sample_world(Vec3::ZERO) < -0.2,
            "interior value -background"
        );
        let centre = level.transform.world_to_index(Vec3::ZERO);
        assert!(
            filled.is_active([
                centre.x.round() as i32,
                centre.y.round() as i32,
                centre.z.round() as i32
            ]),
            "centre voxel active"
        );
        assert!(
            filled.sample_world(Vec3::new(1.0, 0.0, 0.0)).abs() < 0.15,
            "band kept"
        );
        assert!(
            filled.sample_world(Vec3::new(2.0, 0.0, 0.0)) > 0.2,
            "outside untouched"
        );
        assert!(
            filled.tiles.iter().any(|tile| tile.active),
            "interior tiles are active"
        );
        // Running it again is stable: the interior is already active.
        let again = activate(&filled, 0, 0.0, Vec3::ZERO, Vec3::ONE).expect("second activate");
        assert_eq!(again.active_count(), after);

        // Bounding box mode activates a fog grid over a world box.
        let fog = sphere_grid(Vec3::ZERO, 0.4, 0.1, VdbClass::FogVolume, "density", 3).unwrap();
        let boxed = activate(&fog, 1, 0.0, Vec3::ZERO, Vec3::splat(1.6)).expect("box activate");
        assert!(
            boxed.active_count() > fog.active_count(),
            "the box activates empty voxels: {} vs {}",
            boxed.active_count(),
            fog.active_count()
        );
        let index_of = |p: Vec3| -> [i32; 3] {
            let i = fog.transform.world_to_index(p);
            [i.x.round() as i32, i.y.round() as i32, i.z.round() as i32]
        };
        assert!(boxed.is_active(index_of(Vec3::ZERO)));
        assert!(
            boxed.is_active(index_of(Vec3::new(0.7, 0.0, 0.0))),
            "0.7 m from centre is in the 1.6 m box"
        );
        assert!(
            !boxed.is_active(index_of(Vec3::new(0.9, 0.0, 0.0))),
            "0.9 m is outside the 1.6 m box"
        );

        let error = activate(&fog, 0, 0.0, Vec3::ZERO, Vec3::ONE).expect_err("fog interior");
        assert!(error.contains("level set"), "{error}");
    }

    #[test]
    fn polygonize_level_set_is_watertight_and_on_the_surface() {
        let grid =
            sphere_grid(Vec3::ZERO, 0.8, 0.08, VdbClass::LevelSet, "surface", 3).expect("level");
        let mesh = grid.polygonize(0.0);
        assert!(mesh.tri_count() > 200, "tris {}", mesh.tri_count());
        assert!(mesh.point_count() > 50);
        // Every vertex sits on the sphere radius within a voxel and has an
        // outward normal.
        for (i, point) in mesh.positions.iter().enumerate() {
            let radius = point.length();
            assert!(
                (radius - 0.8).abs() <= 0.09,
                "vertex radius {radius} at {point:?}"
            );
            let normal = mesh.normals[i];
            assert!(normal.length() > 0.5, "normal at vertex {i}");
            assert!(
                normal.dot(*point) > 0.0,
                "outward normal at {point:?}: {normal:?}"
            );
        }
        // Watertight: every undirected edge belongs to exactly two triangles.
        let mut edges: HashMap<(u32, u32), usize> = HashMap::new();
        for tri in mesh.indices.chunks_exact(3) {
            for k in 0..3 {
                let a = tri[k];
                let b = tri[(k + 1) % 3];
                let key = (a.min(b), a.max(b));
                *edges.entry(key).or_insert(0) += 1;
            }
        }
        let open = edges.values().filter(|count| **count != 2).count();
        assert_eq!(
            open,
            0,
            "open or non-manifold edges: {open} of {}",
            edges.len()
        );
        assert_eq!(
            mesh.detail_attributes.floats["vdb_converted_tris"][0] as usize,
            mesh.tri_count()
        );
    }

    #[test]
    fn polygonize_fog_at_iso_makes_a_surface_and_convert_node_round_trips() {
        let cube = geometry::box_mesh(Vec3::splat(1.2), 1);
        let fog = from_polygons(
            Some(&cube),
            VdbClass::FogVolume,
            "density",
            0.1,
            3,
            2.0,
            0.0,
        )
        .expect("fog");
        let mesh = fog.polygonize(0.5);
        assert!(
            mesh.tri_count() > 50,
            "fog iso surface tris {}",
            mesh.tri_count()
        );
        for point in &mesh.positions {
            // The half-density surface sits 0.1 m outside the 0.6 m cube: the
            // largest absolute coordinate of a point is about 0.7.
            let reach = point.abs().max_element();
            assert!(
                (reach - 0.7).abs() < 0.15,
                "fog surface at the falloff: {point:?}"
            );
        }
        // Convert VDB: polygons to VDB and VDB to polygons through the node.
        let mut values = crate::nodes::Values(vec![
            crate::nodes::Value::Enum(1),
            crate::nodes::Value::Text("surface".into()),
            crate::nodes::Value::Float(0.0),
            crate::nodes::Value::Float(0.1),
            crate::nodes::Value::Enum(0),
        ]);
        values.0.resize(5, crate::nodes::Value::Float(0.0));
        values.0[0] = crate::nodes::Value::Enum(1);
        values.0[1] = crate::nodes::Value::Text("surface".into());
        values.0[2] = crate::nodes::Value::Float(0.0);
        values.0[3] = crate::nodes::Value::Float(0.1);
        values.0[4] = crate::nodes::Value::Enum(0);
        let out = convert_geometry(&[Some(&cube)], &values);
        assert_eq!(out.vdbs.len(), 1, "{:?}", last_error());
        let grid = &out.vdbs[0];
        assert_eq!(grid.class, VdbClass::LevelSet);
        assert!(grid.sample_world(Vec3::ZERO) < -0.25);
        // Back to polygons with an explicit grid name.
        let mut back = values.clone();
        back.0[0] = crate::nodes::Value::Enum(0);
        back.0[1] = crate::nodes::Value::Text("surface".into());
        back.0[2] = crate::nodes::Value::Float(0.0);
        let mesh = convert_geometry(&[Some(&out)], &back);
        assert!(mesh.tri_count() > 50, "tris {}", mesh.tri_count());
        assert!(mesh.vdbs.is_empty());
        assert!(mesh.positions.iter().all(|p| p.max_element().abs() < 0.85
            && p.max_element().abs() > 0.35
            || p.min_element().abs() < 0.85));
        // Wrong grid name reports a useful error.
        back.0[1] = crate::nodes::Value::Text("missing".into());
        let failed = convert_geometry(&[Some(&out)], &back);
        assert!(failed.positions.is_empty());
        assert!(last_error().is_some_and(|message| message.contains("missing")));
        let failed = convert_geometry(&[Some(&cube)], &back);
        assert!(failed.positions.is_empty());
        assert!(last_error().is_some_and(|message| message.contains("no VDB")));
    }

    #[test]
    fn preview_draws_level_set_surface_slices_and_fog_slices() {
        let mesh = cube_torus();
        let level = from_polygons(
            Some(&mesh),
            VdbClass::LevelSet,
            "surface",
            0.12,
            3,
            2.0,
            0.0,
        )
        .expect("torus level set");
        let geometry = vdb_geometry(level);
        let proxy = geometry.display_proxy().expect("level set preview");
        assert!(proxy.tri_count() > 200, "iso surface in preview");
        assert!(proxy.indices.len() % 3 == 0);
        assert!(proxy.positions.iter().all(|p| p.is_finite()));
        assert_eq!(proxy.detail_attributes.strings["vdb_preview"][0], "slices");
        // Slice quads carry the inside/outside ramp colours: both blue-dominant
        // and orange-dominant vertices exist.
        assert!(proxy.colors.iter().any(|c| c.z > c.x + 0.2), "inside blue");
        assert!(
            proxy.colors.iter().any(|c| c.x > c.z + 0.2),
            "outside amber"
        );

        let fog = from_polygons(
            Some(&mesh),
            VdbClass::FogVolume,
            "density",
            0.12,
            3,
            2.0,
            0.0,
        )
        .expect("torus fog");
        let geometry = vdb_geometry(fog);
        let proxy = geometry.display_proxy().expect("fog preview");
        assert!(proxy.tri_count() > 100, "fog surface and slices");
        assert!(proxy.colors.iter().any(|c| c.z > c.x), "cyan fog slices");
    }

    #[test]
    fn vdb_geometry_carries_bounds_and_readback() {
        let grid = sphere_grid(Vec3::ZERO, 1.0, 0.1, VdbClass::LevelSet, "surface", 3).unwrap();
        let geometry = vdb_geometry(grid);
        assert_eq!(geometry.vdbs.len(), 1);
        assert_eq!(geometry.point_count(), 8);
        assert_eq!(geometry.tri_count(), 0);
        assert_eq!(geometry.logical_prim_count(), 1);
        let bounds = geometry.bounds();
        assert!(
            (bounds.min.x + 1.3).abs() < 0.25,
            "bounds min {:?}",
            bounds.min
        );
        assert!(
            (bounds.max.x - 1.3).abs() < 0.25,
            "bounds max {:?}",
            bounds.max
        );
        assert_eq!(
            geometry.detail_attributes.strings["vdb_class"][0],
            "Level Set"
        );
        assert!(geometry.detail_attributes.floats["vdb_active_voxels"][0] > 100.0);
        assert!(geometry.detail_attributes.floats["vdb_leaves"][0] > 1.0);
        // Scene serialisation keeps the sparse grid.
        let json = serde_json::to_string(&geometry).expect("serialize");
        let back: Geometry = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back.vdbs.len(), 1);
        assert_eq!(back.vdbs[0].leaves.len(), geometry.vdbs[0].leaves.len());
        assert_eq!(back.vdbs[0].active_count(), geometry.vdbs[0].active_count());
    }
}
