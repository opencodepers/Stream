//! OpenVDB `.vdb` file reader and writer for float grids.
//!
//! The layout follows OpenVDB's `io/Archive.cc`, `io/GridDescriptor.cc`,
//! `io/MetaMap.cc`, `io/Compression.h`, `tree/RootNode.h`,
//! `tree/InternalNode.h`, `tree/LeafNode.h` and `math/Maps.cc`:
//!
//! * A file header holds the 64-bit magic `0x56444220`, the file format
//!   version, the library version, the grid-offsets flag, a 36-byte UUID
//!   string and the file metadata map.
//! * Each grid descriptor holds a unique name, the tree type
//!   (`Tree_float_5_4_3`), an instance parent name and three 64-bit offsets:
//!   the grid data, the leaf buffers and the end of the grid.
//! * A grid stores its compression flags, metadata map (`class`, `name`,
//!   bounding box, voxel count), transform and the sparse tree. The tree is a
//!   `5_4_3` tree: root children cover 4096 voxels a side, a level-2 internal
//!   node has 32x32x32 children that cover 128 voxels a side, a level-1 internal
//!   node has 16x16x16 children that are 8x8x8 leaves, and a leaf holds 512
//!   values plus a 512-bit active mask. Topology (root tiles, internal node
//!   masks, tile values and leaf masks) is written first, then the leaf
//!   buffers.
//! * Value buffers carry a metadata byte: 6 means all values are stored; with
//!   active-mask compression the inactive values are left out and restored
//!   from up to two stored values. Zlib and Blosc (LZ4 or zlib streams with
//!   byte shuffle) compressed buffers sit behind a signed length.
//!
//! Stream writes uncompressed grids (compression 0), which OpenVDB, Houdini
//! and Blender read; the reader also understands zlib, active-mask and Blosc
//! compression, the half-float float-tree suffix, and the linear transform
//! map types that OpenVDB writes. Frustum transforms, instanced grids and
//! vector/point grid types are reported or skipped.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;

use crate::geometry::Geometry;
use crate::vdb::{LEAF_VOXELS, VdbClass, VdbGrid, VdbLeaf, VdbTile, VdbTransform};

/// The magic number at the start of every `.vdb` file, stored as an `i64`.
pub const MAGIC: i64 = 0x5644_4220;
/// File format version written by Stream (`OPENVDB_FILE_VERSION_MULTIPASS_IO`).
pub const FILE_VERSION: u32 = 224;
/// Library major version recorded in written files.
pub const LIBRARY_MAJOR_VERSION: u32 = 10;
/// Library minor version recorded in written files.
pub const LIBRARY_MINOR_VERSION: u32 = 0;
/// Oldest file format version the reader accepts (node-mask compression).
pub const MIN_READ_VERSION: u32 = 222;
/// Newest file format version the reader accepts (half-float grids).
pub const MAX_READ_VERSION: u32 = 225;
/// Tree type name for a single-precision float grid.
pub const FLOAT_TREE_TYPE: &str = "Tree_float_5_4_3";
/// Tree type name for a double-precision float grid.
pub const DOUBLE_TREE_TYPE: &str = "Tree_double_5_4_3";
/// Suffix appended to the tree type when float values are stored as half floats.
pub const HALF_FLOAT_SUFFIX: &str = "_HalfFloat";

const COMPRESS_ZIP: u32 = 0x1;
const COMPRESS_ACTIVE_MASK: u32 = 0x2;
const COMPRESS_BLOSC: u32 = 0x4;
/// All values stored, no active-mask compression for this buffer.
const NO_MASK_AND_ALL_VALS: u8 = 6;

const LEAF_DIM: i32 = 8;
const LEVEL1_DIM: i32 = 128;
const LEVEL2_DIM: i32 = 4096;
/// Fixed UUID string written into the header (36 characters, hex with dashes).
const UUID: &[u8; 36] = b"54524541-4D30-3031-3330-303030303030";

// ---- small writing helpers ----------------------------------------------------

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_i64(out: &mut Vec<u8>, value: i64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_f64(out: &mut Vec<u8>, value: f64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_string(out: &mut Vec<u8>, text: &str) {
    put_u32(out, text.len() as u32);
    out.extend_from_slice(text.as_bytes());
}

fn put_coord(out: &mut Vec<u8>, coord: [i32; 3]) {
    for value in coord {
        put_i32(out, value);
    }
}

fn put_mask(out: &mut Vec<u8>, words: &[u64]) {
    for word in words {
        out.extend_from_slice(&word.to_le_bytes());
    }
}

fn mask_set(words: &mut [u64], bit: usize, on: bool) {
    if on {
        words[bit >> 6] |= 1u64 << (bit & 63);
    }
}

fn mask_on(words: &[u64], bit: usize) -> bool {
    words
        .get(bit >> 6)
        .is_some_and(|word| (word >> (bit & 63)) & 1 == 1)
}

fn mask_count(words: &[u64]) -> usize {
    words.iter().map(|word| word.count_ones() as usize).sum()
}

/// `a mod b` for non-negative, power-of-two `b`.
fn align_down(coord: [i32; 3], dim: i32) -> [i32; 3] {
    let mask = !(dim - 1);
    [coord[0] & mask, coord[1] & mask, coord[2] & mask]
}

/// Slot index of local coordinates `0..2^log2` in an internal node mask; the
/// most significant bits hold x, then y, and z is the fastest axis.
fn slot_index(local: [i32; 3], log2: u32) -> usize {
    ((local[0] as usize) << (2 * log2)) | ((local[1] as usize) << log2) | (local[2] as usize)
}

/// Local slot coordinates of voxel block `origin` inside a parent at `base`
/// with children `dim` voxels wide.
fn slot_local(origin: [i32; 3], base: [i32; 3], dim: i32) -> [i32; 3] {
    [
        (origin[0] - base[0]) / dim,
        (origin[1] - base[1]) / dim,
        (origin[2] - base[2]) / dim,
    ]
}

// ---- metadata ------------------------------------------------------------------

struct MetaEntry {
    name: &'static str,
    type_name: &'static str,
    body: Vec<u8>,
}

fn meta_string(name: &'static str, value: &str) -> MetaEntry {
    MetaEntry {
        name,
        type_name: "string",
        body: value.as_bytes().to_vec(),
    }
}

fn meta_vec3i(name: &'static str, value: [i32; 3]) -> MetaEntry {
    let mut body = Vec::with_capacity(12);
    for component in value {
        body.extend_from_slice(&component.to_le_bytes());
    }
    MetaEntry {
        name,
        type_name: "vec3i",
        body,
    }
}

fn meta_i64(name: &'static str, value: i64) -> MetaEntry {
    MetaEntry {
        name,
        type_name: "int64",
        body: value.to_le_bytes().to_vec(),
    }
}

fn write_meta(out: &mut Vec<u8>, entries: &[MetaEntry]) {
    put_u32(out, entries.len() as u32);
    for entry in entries {
        put_string(out, entry.name);
        put_string(out, entry.type_name);
        put_u32(out, entry.body.len() as u32);
        out.extend_from_slice(&entry.body);
    }
}

/// The metadata OpenVDB records for a grid written by `io::File`: the grid
/// class, its name, the active bounding box, voxel count, estimated memory
/// use and the compression description.
fn grid_metadata(grid: &VdbGrid) -> Vec<MetaEntry> {
    let (bbox_min, bbox_max) = match grid.active_bbox() {
        Some((min, max)) => (min, max),
        None => ([i32::MAX; 3], [i32::MIN; 3]),
    };
    let mut entries = vec![
        meta_string("class", grid.class.vdb_name()),
        meta_vec3i("file_bbox_min", bbox_min),
        meta_vec3i("file_bbox_max", bbox_max),
    ];
    if !grid.name.is_empty() {
        entries.push(meta_string("name", &grid.name));
    }
    let memory = (grid.leaves.len() * (LEAF_VOXELS * 4 + 64)
        + grid.tiles.len() * 24
        + LEAF_VOXELS * 8) as i64;
    entries.push(meta_i64("file_mem_bytes", memory));
    entries.push(meta_i64("file_voxel_count", grid.active_count() as i64));
    entries.push(meta_string("file_compression", "none"));
    entries
}

// ---- transform -----------------------------------------------------------------

fn write_transform(out: &mut Vec<u8>, transform: &VdbTransform) {
    // An AffineMap whose rows are `scale` axes and a last row holding the
    // origin: world = index * matrix, so origin + index * voxel size.
    put_string(out, "AffineMap");
    let s = transform.voxel_size;
    let o = transform.origin;
    let matrix = [
        s.x as f64, 0.0, 0.0, 0.0, 0.0, s.y as f64, 0.0, 0.0, 0.0, 0.0, s.z as f64, 0.0,
        o.x as f64, o.y as f64, o.z as f64, 1.0,
    ];
    for value in matrix {
        put_f64(out, value);
    }
}

// ---- tree building -------------------------------------------------------------

struct Level1Build<'a> {
    origin: [i32; 3],
    leaves: Vec<&'a VdbLeaf>,
    tiles: Vec<VdbTile>,
}

impl Level1Build<'_> {
    fn sorted_leaves(&self) -> Vec<&VdbLeaf> {
        let mut leaves = self.leaves.clone();
        leaves.sort_by_key(|leaf| slot_index(slot_local(leaf.origin, self.origin, LEAF_DIM), 4));
        leaves
    }

    fn sorted_tiles(&self) -> Vec<VdbTile> {
        let mut tiles = self.tiles.clone();
        tiles.sort_by_key(|tile| slot_index(slot_local(tile.origin, self.origin, LEAF_DIM), 4));
        tiles
    }
}

struct Level2Build<'a> {
    origin: [i32; 3],
    levels: Vec<Level1Build<'a>>,
    tiles: Vec<VdbTile>,
}

impl<'a> Level2Build<'a> {
    fn sorted_levels(&self) -> Vec<&Level1Build<'a>> {
        let mut levels: Vec<&Level1Build<'a>> = self.levels.iter().collect();
        levels
            .sort_by_key(|level| slot_index(slot_local(level.origin, self.origin, LEVEL1_DIM), 5));
        levels
    }

    fn sorted_tiles(&self) -> Vec<VdbTile> {
        let mut tiles = self.tiles.clone();
        tiles.sort_by_key(|tile| slot_index(slot_local(tile.origin, self.origin, LEVEL1_DIM), 5));
        tiles
    }
}

struct TreeBuild<'a> {
    root_tiles: Vec<VdbTile>,
    levels: Vec<Level2Build<'a>>,
}

impl TreeBuild<'_> {
    fn sorted_levels(&self) -> Vec<&Level2Build<'_>> {
        let mut levels: Vec<&Level2Build<'_>> = self.levels.iter().collect();
        levels.sort_by_key(|level| level.origin);
        levels
    }
}

/// Turn the flat leaf/tile lists of a grid into the 5_4_3 tree levels.
fn build_tree(grid: &VdbGrid) -> Result<TreeBuild<'_>, String> {
    let mut leaves_by_origin: BTreeMap<[i32; 3], &VdbLeaf> = BTreeMap::new();
    for leaf in &grid.leaves {
        if leaf.origin.iter().any(|value| value & 7 != 0) {
            return Err(format!(
                "VDB grid {:?}: leaf origin {:?} is not aligned to 8 voxels",
                grid.name, leaf.origin
            ));
        }
        if leaf.values.len() != LEAF_VOXELS || leaf.active.len() != 8 {
            return Err(format!(
                "VDB grid {:?}: leaf at {:?} must hold 512 values and 8 mask words",
                grid.name, leaf.origin
            ));
        }
        if leaves_by_origin.insert(leaf.origin, leaf).is_some() {
            return Err(format!(
                "VDB grid {:?}: two leaves share the origin {:?}",
                grid.name, leaf.origin
            ));
        }
    }
    let mut root_tiles: Vec<VdbTile> = Vec::new();
    let mut tiles8: BTreeMap<[i32; 3], VdbTile> = BTreeMap::new();
    let mut tiles128: BTreeMap<[i32; 3], VdbTile> = BTreeMap::new();
    for tile in &grid.tiles {
        if !matches!(tile.dim, 8 | 128 | 4096) {
            return Err(format!(
                "VDB grid {:?}: tile size {} is not a 5_4_3 tile size (8, 128 or 4096)",
                grid.name, tile.dim
            ));
        }
        if tile.origin.iter().any(|value| value & (tile.dim - 1) != 0) {
            return Err(format!(
                "VDB grid {:?}: tile origin {:?} is not aligned to {} voxels",
                grid.name, tile.origin, tile.dim
            ));
        }
        match tile.dim {
            8 => {
                if tiles8.insert(tile.origin, tile.clone()).is_some() {
                    return Err(format!(
                        "VDB grid {:?}: two 8-voxel tiles share the origin {:?}",
                        grid.name, tile.origin
                    ));
                }
            }
            128 => {
                if tiles128.insert(tile.origin, tile.clone()).is_some() {
                    return Err(format!(
                        "VDB grid {:?}: two 128-voxel tiles share the origin {:?}",
                        grid.name, tile.origin
                    ));
                }
            }
            _ => root_tiles.push(tile.clone()),
        }
    }
    root_tiles.sort_by_key(|tile| tile.origin);

    // Group leaves and 8-voxel tiles by their level-1 and level-2 origins.
    let mut level1: BTreeMap<[i32; 3], Level1Build<'_>> = BTreeMap::new();
    let mut level1_of_l2: BTreeMap<[i32; 3], BTreeSet<[i32; 3]>> = BTreeMap::new();
    let mut tiles128_of_l2: BTreeMap<[i32; 3], Vec<VdbTile>> = BTreeMap::new();
    fn register_level1(
        origin: [i32; 3],
        level1: &mut BTreeMap<[i32; 3], Level1Build<'_>>,
        level1_of_l2: &mut BTreeMap<[i32; 3], BTreeSet<[i32; 3]>>,
    ) -> [i32; 3] {
        let l1 = align_down(origin, LEVEL1_DIM);
        let l2 = align_down(origin, LEVEL2_DIM);
        level1_of_l2.entry(l2).or_default().insert(l1);
        level1.entry(l1).or_insert_with(|| Level1Build {
            origin: l1,
            leaves: Vec::new(),
            tiles: Vec::new(),
        });
        l1
    }
    for origin in leaves_by_origin.keys() {
        let l1 = register_level1(*origin, &mut level1, &mut level1_of_l2);
        level1
            .get_mut(&l1)
            .unwrap()
            .leaves
            .push(leaves_by_origin[origin]);
    }
    for (origin, tile) in &tiles8 {
        if leaves_by_origin.contains_key(origin) {
            return Err(format!(
                "VDB grid {:?}: a leaf and an 8-voxel tile share the origin {:?}",
                grid.name, origin
            ));
        }
        let l1 = register_level1(*origin, &mut level1, &mut level1_of_l2);
        level1.get_mut(&l1).unwrap().tiles.push(tile.clone());
    }
    for (origin, tile) in &tiles128 {
        let l2 = align_down(*origin, LEVEL2_DIM);
        tiles128_of_l2.entry(l2).or_default().push(tile.clone());
    }
    let mut levels: Vec<Level2Build<'_>> = Vec::new();
    let all_l2: BTreeSet<[i32; 3]> = level1_of_l2
        .keys()
        .chain(tiles128_of_l2.keys())
        .copied()
        .collect();
    for l2 in all_l2 {
        let mut child_levels: Vec<Level1Build<'_>> = Vec::new();
        if let Some(origins) = level1_of_l2.get(&l2) {
            for origin in origins {
                child_levels.push(level1.remove(origin).unwrap());
            }
        }
        levels.push(Level2Build {
            origin: l2,
            levels: child_levels,
            tiles: tiles128_of_l2.remove(&l2).unwrap_or_default(),
        });
    }
    // A 128-voxel tile that coincides with a level-1 node's region would be
    // lost in the tree; reject it instead of silently dropping data.
    for level in &levels {
        for tile in &level.tiles {
            if level1_of_l2
                .get(&level.origin)
                .is_some_and(|origins| origins.contains(&tile.origin))
            {
                return Err(format!(
                    "VDB grid {:?}: a 128-voxel tile and leaf data share the origin {:?}",
                    grid.name, tile.origin
                ));
            }
        }
    }
    Ok(TreeBuild { root_tiles, levels })
}

/// Write a node's value buffer without compression: the "all values" metadata
/// byte followed by every value as a little-endian `f32`.
fn write_values(out: &mut Vec<u8>, values: &[f32]) {
    out.push(NO_MASK_AND_ALL_VALS);
    for value in values {
        put_f32(out, *value);
    }
}

fn leaf_mask(leaf: &VdbLeaf) -> [u64; 8] {
    let mut words = [0u64; 8];
    for (index, word) in leaf.active.iter().take(8).enumerate() {
        words[index] = *word;
    }
    words
}

fn write_level1_node(out: &mut Vec<u8>, level: &Level1Build<'_>, background: f32) {
    let count = 16usize * 16 * 16;
    let mut child_mask = vec![0u64; count / 64];
    let mut value_mask = vec![0u64; count / 64];
    let mut values = vec![background; count];
    for leaf in level.sorted_leaves() {
        let slot = slot_index(slot_local(leaf.origin, level.origin, LEAF_DIM), 4);
        mask_set(&mut child_mask, slot, true);
        values[slot] = 0.0;
    }
    for tile in level.sorted_tiles() {
        let slot = slot_index(slot_local(tile.origin, level.origin, LEAF_DIM), 4);
        values[slot] = tile.value;
        mask_set(&mut value_mask, slot, tile.active);
    }
    put_mask(out, &child_mask);
    put_mask(out, &value_mask);
    write_values(out, &values);
    for leaf in level.sorted_leaves() {
        put_mask(out, &leaf_mask(leaf));
    }
}

fn write_level2_node(out: &mut Vec<u8>, level: &Level2Build<'_>, background: f32) {
    let count = 32usize * 32 * 32;
    let mut child_mask = vec![0u64; count / 64];
    let mut value_mask = vec![0u64; count / 64];
    let mut values = vec![background; count];
    for child in level.sorted_levels() {
        let slot = slot_index(slot_local(child.origin, level.origin, LEVEL1_DIM), 5);
        mask_set(&mut child_mask, slot, true);
        values[slot] = 0.0;
    }
    for tile in level.sorted_tiles() {
        let slot = slot_index(slot_local(tile.origin, level.origin, LEVEL1_DIM), 5);
        values[slot] = tile.value;
        mask_set(&mut value_mask, slot, tile.active);
    }
    put_mask(out, &child_mask);
    put_mask(out, &value_mask);
    write_values(out, &values);
    for child in level.sorted_levels() {
        write_level1_node(out, child, background);
    }
}

fn write_tree_topology(out: &mut Vec<u8>, grid: &VdbGrid, tree: &TreeBuild<'_>) {
    put_i32(out, 1); // one value buffer per node
    put_f32(out, grid.background);
    put_u32(out, tree.root_tiles.len() as u32);
    put_u32(out, tree.levels.len() as u32);
    for tile in &tree.root_tiles {
        put_coord(out, tile.origin);
        put_f32(out, tile.value);
        out.push(tile.active as u8);
    }
    for level in tree.sorted_levels() {
        put_coord(out, level.origin);
        write_level2_node(out, level, grid.background);
    }
}

fn write_tree_buffers(out: &mut Vec<u8>, tree: &TreeBuild<'_>) {
    for level2 in tree.sorted_levels() {
        for level1 in level2.sorted_levels() {
            for leaf in level1.sorted_leaves() {
                put_mask(out, &leaf_mask(leaf));
                write_values(out, &leaf.values);
            }
        }
    }
}

fn unique_names<'a>(grids: &'a [VdbGrid]) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for grid in grids {
        *counts.entry(grid.name.as_str()).or_default() += 1;
    }
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut out = Vec::with_capacity(grids.len());
    for grid in grids {
        let name = grid.name.as_str();
        let mut unique = name.to_string();
        if name.is_empty() || counts[name] > 1 {
            unique = format!("{name}\u{1e}0");
        }
        let mut index = 1;
        while used.contains(&unique) {
            unique = format!("{name}\u{1e}{index}");
            index += 1;
        }
        used.insert(unique.clone());
        out.push(unique);
    }
    out
}

/// Serialize float VDB grids into `.vdb` file bytes.
///
/// Grids are written uncompressed (compression 0) with an `AffineMap`
/// transform, an OpenVDB metadata map (`class`, `name`, `file_bbox_min`,
/// `file_bbox_max`, `file_mem_bytes`, `file_voxel_count`, `file_compression`)
/// and the full 5_4_3 tree.
pub fn write_bytes(grids: &[VdbGrid]) -> Result<Vec<u8>, String> {
    if grids.is_empty() {
        return Err("there are no VDB grids to write".to_string());
    }
    // Validate the trees before any bytes are produced.
    let trees: Vec<TreeBuild<'_>> = grids.iter().map(build_tree).collect::<Result<_, _>>()?;
    let names = unique_names(grids);
    let mut out = Vec::new();
    put_i64(&mut out, MAGIC);
    put_u32(&mut out, FILE_VERSION);
    put_u32(&mut out, LIBRARY_MAJOR_VERSION);
    put_u32(&mut out, LIBRARY_MINOR_VERSION);
    out.push(1); // grid descriptors carry valid byte offsets
    out.extend_from_slice(UUID);
    write_meta(&mut out, &[]); // file-level metadata
    put_i32(&mut out, grids.len() as i32);
    for ((grid, tree), unique) in grids.iter().zip(&trees).zip(&names) {
        put_string(&mut out, unique);
        put_string(&mut out, FLOAT_TREE_TYPE);
        put_string(&mut out, ""); // instance parent
        let offsets_at = out.len();
        out.extend_from_slice(&[0u8; 24]);
        let grid_pos = out.len() as i64;
        put_u32(&mut out, 0); // compression: none
        write_meta(&mut out, &grid_metadata(grid));
        write_transform(&mut out, &grid.transform);
        write_tree_topology(&mut out, grid, tree);
        let block_pos = out.len() as i64;
        write_tree_buffers(&mut out, tree);
        let end_pos = out.len() as i64;
        out[offsets_at..offsets_at + 8].copy_from_slice(&grid_pos.to_le_bytes());
        out[offsets_at + 8..offsets_at + 16].copy_from_slice(&block_pos.to_le_bytes());
        out[offsets_at + 16..offsets_at + 24].copy_from_slice(&end_pos.to_le_bytes());
    }
    Ok(out)
}

/// Serialize the first VDB grid of a geometry, or all its grids.
pub fn write_geometry(geometry: &Geometry) -> Result<Vec<u8>, String> {
    if geometry.vdbs.is_empty() {
        return Err(
            "the display operator has no VDB volume; connect a VDB node or load a .vdb file first"
                .to_string(),
        );
    }
    write_bytes(&geometry.vdbs)
}

/// Write grid bytes to a file on a desktop build.
#[cfg(not(target_arch = "wasm32"))]
pub fn save_file(path: &str, grids: &[VdbGrid]) -> Result<(), String> {
    let bytes = write_bytes(grids)?;
    if let Some(parent) = std::path::Path::new(path).parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(path, bytes).map_err(|error| format!("could not write {path}: {error}"))
}

/// Read a `.vdb` file on a desktop build.
#[cfg(not(target_arch = "wasm32"))]
pub fn load_file(path: &str) -> Result<Vec<VdbGrid>, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("could not read {path}: {error}"))?;
    read_bytes(&bytes)
}

// ---- reader --------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Scalar {
    F32,
    F64,
}

impl Scalar {
    fn size(self) -> usize {
        match self {
            Scalar::F32 => 4,
            Scalar::F64 => 8,
        }
    }

    fn read(self, bytes: &[u8]) -> f32 {
        match self {
            Scalar::F32 => f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            Scalar::F64 => f64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]) as f32,
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    version: u32,
    compression: u32,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(count)
            .ok_or_else(|| "the VDB file is truncated".to_string())?;
        let slice = self
            .bytes
            .get(self.at..end)
            .ok_or_else(|| "the VDB file is truncated".to_string())?;
        self.at = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u32(&mut self) -> Result<u32, String> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }

    fn i64(&mut self) -> Result<i64, String> {
        let bytes = self.take(8)?;
        Ok(i64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn f64(&mut self) -> Result<f64, String> {
        let bytes = self.take(8)?;
        Ok(f64::from_le_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]))
    }

    fn f32(&mut self) -> Result<f32, String> {
        let bytes = self.take(4)?;
        Ok(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn string(&mut self) -> Result<String, String> {
        let length = self.u32()? as usize;
        if length > self.bytes.len() - self.at.min(self.bytes.len()) {
            return Err("the VDB file is truncated".to_string());
        }
        let bytes = self.take(length)?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }

    fn coord(&mut self) -> Result<[i32; 3], String> {
        Ok([self.i32()?, self.i32()?, self.i32()?])
    }

    fn vec3d(&mut self) -> Result<[f64; 3], String> {
        Ok([self.f64()?, self.f64()?, self.f64()?])
    }

    fn mask(&mut self, bits: usize) -> Result<Vec<u64>, String> {
        let words = bits / 64;
        let bytes = self.take(words * 8)?;
        let mut out = Vec::with_capacity(words);
        for chunk in bytes.chunks_exact(8) {
            out.push(u64::from_le_bytes([
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]));
        }
        Ok(out)
    }

    /// Skip a metadata map, collecting its string entries.
    fn metadata(&mut self) -> Result<Vec<(String, String)>, String> {
        let count = self.u32()?;
        let mut out = Vec::new();
        for _ in 0..count {
            let name = self.string()?;
            let type_name = self.string()?;
            let size = self.u32()? as usize;
            let body = self.take(size)?;
            if type_name == "string" {
                out.push((name, String::from_utf8_lossy(body).into_owned()));
            }
        }
        Ok(out)
    }

    fn scalar(&mut self, scalar: Scalar) -> Result<f32, String> {
        let bytes = self.take(scalar.size())?;
        Ok(scalar.read(bytes))
    }
}

fn read_transform(reader: &mut Reader<'_>) -> Result<VdbTransform, String> {
    let type_name = reader.string()?;
    let abs = |values: [f64; 3]| {
        Vec3::new(
            values[0].abs() as f32,
            values[1].abs() as f32,
            values[2].abs() as f32,
        )
    };
    match type_name.as_str() {
        "AffineMap" | "UnitaryMap" => {
            let mut matrix = [0.0f64; 16];
            for value in &mut matrix {
                *value = reader.f64()?;
            }
            let row_length = |row: usize| -> f32 {
                let (a, b, c) = (matrix[row], matrix[row + 1], matrix[row + 2]);
                (a * a + b * b + c * c).sqrt().max(1e-9) as f32
            };
            Ok(VdbTransform {
                origin: Vec3::new(matrix[12] as f32, matrix[13] as f32, matrix[14] as f32),
                voxel_size: Vec3::new(row_length(0), row_length(4), row_length(8)),
            })
        }
        "ScaleMap" | "UniformScaleMap" => {
            let scale = reader.vec3d()?;
            for _ in 0..4 {
                reader.vec3d()?;
            }
            Ok(VdbTransform {
                origin: Vec3::ZERO,
                voxel_size: abs(scale),
            })
        }
        "ScaleTranslateMap" | "UniformScaleTranslateMap" => {
            let translation = reader.vec3d()?;
            let scale = reader.vec3d()?;
            for _ in 0..4 {
                reader.vec3d()?;
            }
            Ok(VdbTransform {
                origin: Vec3::new(
                    translation[0] as f32,
                    translation[1] as f32,
                    translation[2] as f32,
                ),
                voxel_size: abs(scale),
            })
        }
        "TranslationMap" => {
            let translation = reader.vec3d()?;
            Ok(VdbTransform {
                origin: Vec3::new(
                    translation[0] as f32,
                    translation[1] as f32,
                    translation[2] as f32,
                ),
                voxel_size: Vec3::ONE,
            })
        }
        other => Err(format!("VDB transform {other} is not supported")),
    }
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = ((bits >> 15) as u32) << 31;
    let exponent = ((bits >> 10) & 0x1f) as u32;
    let fraction = (bits & 0x3ff) as u32;
    let value = match exponent {
        0 if fraction == 0 => sign,
        0 => {
            let mut e = 127 - 15 + 1;
            let mut f = fraction;
            while f & 0x400 == 0 {
                f <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((f & 0x3ff) << 13)
        }
        0x1f => sign | 0x7f80_0000 | (fraction << 13),
        _ => sign | ((exponent + 127 - 15) << 23) | (fraction << 13),
    };
    f32::from_bits(value)
}

fn inflate_zlib(block: &[u8]) -> Result<Vec<u8>, String> {
    miniz_oxide::inflate::decompress_to_vec_zlib(block)
        .map_err(|error| format!("VDB zlib block did not decompress: {error:?}"))
}

/// Decode one raw LZ4 block (the stream format Blosc stores) to `expected`
/// bytes.
fn lz4_block_decode(src: &[u8], expected: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(expected);
    let mut at = 0usize;
    while at < src.len() {
        let token = *src.get(at)?;
        at += 1;
        let mut literals = (token >> 4) as usize;
        if literals == 15 {
            loop {
                let byte = *src.get(at)?;
                at += 1;
                literals += byte as usize;
                if byte != 255 {
                    break;
                }
            }
        }
        let end = at.checked_add(literals)?;
        let slice = src.get(at..end)?;
        if out.len().checked_add(slice.len())? > expected {
            return None;
        }
        out.extend_from_slice(slice);
        at = end;
        if at >= src.len() {
            break;
        }
        let low = *src.get(at)? as usize;
        let high = *src.get(at + 1)? as usize;
        at += 2;
        let offset = low | (high << 8);
        if offset == 0 || offset > out.len() {
            return None;
        }
        let mut length = (token & 0x0f) as usize + 4;
        if (token & 0x0f) == 15 {
            loop {
                let byte = *src.get(at)?;
                at += 1;
                length += byte as usize;
                if byte != 255 {
                    break;
                }
            }
        }
        if out.len().checked_add(length)? > expected {
            return None;
        }
        let start = out.len() - offset;
        for step in 0..length {
            let byte = out[start + step];
            out.push(byte);
        }
    }
    (out.len() == expected).then_some(out)
}

/// Decompress one Blosc 1 chunk: blocks of LZ4 or zlib streams with optional
/// byte shuffle, as OpenVDB's Blosc filter stores its buffers.
fn blosc_decompress(src: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    const MEMCPYED: u8 = 0x2;
    const SHUFFLE: u8 = 0x1;
    const BITSHUFFLE: u8 = 0x4;
    const NO_SPLIT: u8 = 0x10;
    if src.len() < 16 {
        return Err("VDB Blosc chunk is truncated".to_string());
    }
    let flags = src[2];
    let typesize = (src[3] as usize).max(1);
    let nbytes = u32::from_le_bytes([src[4], src[5], src[6], src[7]]) as usize;
    let blocksize = u32::from_le_bytes([src[8], src[9], src[10], src[11]]) as usize;
    if nbytes != expected {
        return Err("VDB Blosc chunk has the wrong size".to_string());
    }
    if flags & MEMCPYED != 0 {
        return src
            .get(16..16 + nbytes)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| "VDB Blosc chunk is truncated".to_string());
    }
    if flags & BITSHUFFLE != 0 {
        return Err("VDB Blosc bit-shuffle is not supported".to_string());
    }
    if blocksize == 0 {
        return Ok(Vec::new());
    }
    let codec = flags >> 5;
    let blocks = nbytes.div_ceil(blocksize);
    let mut out = Vec::with_capacity(nbytes);
    for block_index in 0..blocks {
        let table = 16 + block_index * 4;
        let start = u32::from_le_bytes(
            src.get(table..table + 4)
                .ok_or_else(|| "VDB Blosc block table is truncated".to_string())?
                .try_into()
                .unwrap(),
        ) as usize;
        let block_size = blocksize.min(nbytes - block_index * blocksize);
        let split = flags & NO_SPLIT == 0
            && typesize <= 16
            && block_size / typesize >= 128
            && block_size == blocksize;
        let streams = if split { typesize } else { 1 };
        let per_stream = block_size / streams;
        let mut block = Vec::with_capacity(block_size);
        let mut at = start;
        for _ in 0..streams {
            let length = i32::from_le_bytes(
                src.get(at..at + 4)
                    .ok_or_else(|| "VDB Blosc stream is truncated".to_string())?
                    .try_into()
                    .unwrap(),
            );
            at += 4;
            if length < 0 {
                return Err("VDB Blosc run-length streams are not supported".to_string());
            }
            let body = src
                .get(at..at + length as usize)
                .ok_or_else(|| "VDB Blosc stream is truncated".to_string())?;
            at += length as usize;
            if length as usize == per_stream {
                block.extend_from_slice(body);
                continue;
            }
            let data = match codec {
                1 => lz4_block_decode(body, per_stream)
                    .ok_or_else(|| "VDB Blosc LZ4 stream is corrupt".to_string())?,
                3 => inflate_zlib(body)?,
                other => return Err(format!("VDB Blosc codec {other} is not supported")),
            };
            block.extend_from_slice(&data);
        }
        if block.len() != block_size {
            return Err("VDB Blosc block has the wrong size".to_string());
        }
        if flags & SHUFFLE != 0 && typesize > 1 {
            let items = block_size / typesize;
            let mut unshuffled = vec![0u8; block_size];
            for item in 0..items {
                for byte in 0..typesize {
                    unshuffled[item * typesize + byte] = block[byte * items + item];
                }
            }
            unshuffled[items * typesize..].copy_from_slice(&block[items * typesize..]);
            block = unshuffled;
        }
        out.extend_from_slice(&block);
    }
    Ok(out)
}

impl Reader<'_> {
    /// Read a value buffer of the grid's current compression, behind its
    /// signed length when compressed (raw, zlib or Blosc).
    fn data(&mut self, length: usize) -> Result<Vec<u8>, String> {
        if self.compression & (COMPRESS_BLOSC | COMPRESS_ZIP) == 0 {
            return Ok(self.take(length)?.to_vec());
        }
        let stored = self.i64()?;
        if stored <= 0 {
            let raw = self.take(stored.unsigned_abs() as usize)?.to_vec();
            if raw.len() != length {
                return Err("VDB compressed block has the wrong size".to_string());
            }
            return Ok(raw);
        }
        let block = self.take(stored as usize)?;
        let out = if self.compression & COMPRESS_BLOSC != 0 {
            blosc_decompress(block, length)?
        } else {
            inflate_zlib(block)?
        };
        if out.len() != length {
            return Err("VDB compressed block has the wrong size".to_string());
        }
        Ok(out)
    }

    /// Read a node's value buffer, restoring omitted inactive values from the
    /// metadata byte and selection mask.
    fn values(
        &mut self,
        count: usize,
        value_mask: &[u64],
        scalar: Scalar,
        half: bool,
        background: f32,
    ) -> Result<Vec<f32>, String> {
        let metadata = self.u8()?;
        if metadata > NO_MASK_AND_ALL_VALS {
            return Err(format!(
                "VDB node has an invalid compression metadata byte {metadata}"
            ));
        }
        let mut inactive0 = if metadata == 0 {
            background
        } else {
            -background
        };
        let mut inactive1 = background;
        if matches!(metadata, 2 | 4 | 5) {
            inactive0 = self.scalar(scalar)?;
            if metadata == 5 {
                inactive1 = self.scalar(scalar)?;
            }
        }
        let selection = if matches!(metadata, 3 | 4 | 5) {
            Some(self.mask(count)?)
        } else {
            None
        };
        let masked = self.compression & COMPRESS_ACTIVE_MASK != 0 && metadata != 6;
        let stored = if masked {
            mask_count(value_mask)
        } else {
            count
        };
        let size = if half { 2 } else { scalar.size() };
        let raw = if half && stored == 0 {
            Vec::new()
        } else {
            self.data(stored * size)?
        };
        let value_at = |index: usize| -> f32 {
            let bytes = &raw[index * size..];
            if half {
                f16_to_f32(u16::from_le_bytes([bytes[0], bytes[1]]))
            } else {
                scalar.read(bytes)
            }
        };
        let mut dest = vec![background; count];
        if masked {
            let mut next = 0usize;
            for (index, slot) in dest.iter_mut().enumerate() {
                if mask_on(value_mask, index) {
                    *slot = value_at(next);
                    next += 1;
                } else if selection
                    .as_ref()
                    .is_some_and(|words| mask_on(words, index))
                {
                    *slot = inactive1;
                } else {
                    *slot = inactive0;
                }
            }
        } else {
            for (index, slot) in dest.iter_mut().enumerate() {
                *slot = value_at(index);
            }
        }
        Ok(dest)
    }
}

struct TreeRead {
    scalar: Scalar,
    half: bool,
    background: f32,
}

fn read_internal(
    reader: &mut Reader<'_>,
    tree: &TreeRead,
    origin: [i32; 3],
    log2: u32,
    child_total: u32,
    tiles: &mut Vec<VdbTile>,
    leaf_origins: &mut Vec<[i32; 3]>,
) -> Result<(), String> {
    let count = 1usize << (3 * log2);
    let child_mask = reader.mask(count)?;
    let value_mask = reader.mask(count)?;
    let values = reader.values(count, &value_mask, tree.scalar, tree.half, tree.background)?;
    let dim = 1i32 << log2;
    let local = |index: usize| -> [i32; 3] {
        let x = (index >> (2 * log2)) as i32;
        let y = ((index >> log2) & (dim as usize - 1)) as i32;
        let z = (index & (dim as usize - 1)) as i32;
        [
            origin[0] + (x << child_total),
            origin[1] + (y << child_total),
            origin[2] + (z << child_total),
        ]
    };
    for (index, value) in values.iter().enumerate() {
        if !mask_on(&child_mask, index)
            && (mask_on(&value_mask, index) || *value != tree.background)
        {
            tiles.push(VdbTile {
                origin: local(index),
                dim: 1i32 << child_total,
                value: *value,
                active: mask_on(&value_mask, index),
            });
        }
    }
    for index in 0..count {
        if !mask_on(&child_mask, index) {
            continue;
        }
        let child_origin = local(index);
        if child_total == 3 {
            // A leaf: its active mask is here in the topology and again with
            // the values in the buffers section.
            let _mask = reader.mask(LEAF_VOXELS)?;
            leaf_origins.push(child_origin);
        } else {
            read_internal(
                reader,
                tree,
                child_origin,
                child_total - 3,
                3,
                tiles,
                leaf_origins,
            )?;
        }
    }
    Ok(())
}

fn read_tree(
    reader: &mut Reader<'_>,
    scalar: Scalar,
    half: bool,
) -> Result<(f32, Vec<VdbLeaf>, Vec<VdbTile>), String> {
    let buffers = reader.i32()?;
    if buffers != 1 {
        return Err(format!(
            "VDB nodes with {buffers} value buffers are not supported"
        ));
    }
    let background = reader.scalar(scalar)?;
    let num_tiles = reader.u32()?;
    let num_children = reader.u32()?;
    let tree = TreeRead {
        scalar,
        half,
        background,
    };
    let mut tiles = Vec::new();
    let mut leaf_origins = Vec::new();
    for _ in 0..num_tiles {
        let origin = reader.coord()?;
        let value = reader.scalar(scalar)?;
        let active = reader.u8()? != 0;
        tiles.push(VdbTile {
            origin,
            dim: LEVEL2_DIM,
            value,
            active,
        });
    }
    for _ in 0..num_children {
        let origin = reader.coord()?;
        read_internal(reader, &tree, origin, 5, 7, &mut tiles, &mut leaf_origins)?;
    }
    let mut leaves = Vec::with_capacity(leaf_origins.len());
    for origin in leaf_origins {
        let words = reader.mask(LEAF_VOXELS)?;
        let mut active = [0u64; 8];
        for (slot, word) in active.iter_mut().enumerate() {
            *word = words.get(slot).copied().unwrap_or(0);
        }
        let values = reader.values(LEAF_VOXELS, &active, scalar, half, background)?;
        leaves.push(VdbLeaf {
            origin,
            values,
            active: active.to_vec(),
        });
    }
    Ok((background, leaves, tiles))
}

fn read_grid(
    bytes: &[u8],
    at: usize,
    end: Option<usize>,
    version: u32,
    unique_name: &str,
    scalar: Scalar,
    half: bool,
) -> Result<(VdbGrid, usize), String> {
    let limit = end.unwrap_or(bytes.len()).min(bytes.len());
    if at > limit {
        return Err("a VDB grid offset points past the end of the file".to_string());
    }
    let mut reader = Reader {
        bytes: &bytes[..limit],
        at,
        version,
        compression: 0,
    };
    reader.compression = reader.u32()?;
    let metadata = reader.metadata()?;
    let transform = read_transform(&mut reader)?;
    let (background, leaves, tiles) = read_tree(&mut reader, scalar, half)?;
    let find = |key: &str| -> Option<&str> {
        metadata
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    };
    let class = find("class")
        .and_then(VdbClass::from_vdb_name)
        .unwrap_or(VdbClass::FogVolume);
    let descriptor_name = unique_name.split('\u{1e}').next().unwrap_or("");
    let name = find("name")
        .filter(|name| !name.is_empty())
        .unwrap_or(descriptor_name)
        .to_string();
    let grid = VdbGrid {
        name,
        class,
        background,
        transform,
        leaves,
        tiles,
    };
    Ok((grid, reader.at))
}

/// The grids read from a `.vdb` file, plus the names of grids that were
/// skipped because Stream does not store their value type.
#[derive(Clone, Debug)]
pub struct VdbFileRead {
    pub grids: Vec<VdbGrid>,
    pub skipped: Vec<String>,
}

/// Read the header, metadata, transforms and float grids of a `.vdb` file.
pub fn read_file(bytes: &[u8]) -> Result<VdbFileRead, String> {
    let mut reader = Reader {
        bytes,
        at: 0,
        version: 0,
        compression: 0,
    };
    if bytes.len() < 8 {
        return Err("not an OpenVDB file (too short for the magic number)".to_string());
    }
    let magic = reader.i64()?;
    if magic != MAGIC {
        return Err("not an OpenVDB file (bad magic number)".to_string());
    }
    let version = reader.u32()?;
    if !(MIN_READ_VERSION..=MAX_READ_VERSION).contains(&version) {
        return Err(format!(
            "unsupported VDB file format version {version}; Stream reads versions {MIN_READ_VERSION} to {MAX_READ_VERSION}"
        ));
    }
    let _major = reader.u32()?;
    let _minor = reader.u32()?;
    let has_offsets = reader.u8()? != 0;
    let _uuid = reader.take(36)?;
    reader.metadata()?;
    reader.version = version;
    let count = reader.u32()?;
    if count > 1_000_000 {
        return Err(format!("the VDB file claims {count} grids"));
    }
    let mut grids = Vec::new();
    let mut skipped = Vec::new();
    for _ in 0..count {
        let unique_name = reader.string()?;
        let mut grid_type = reader.string()?;
        let mut half = false;
        if let Some(base) = grid_type.strip_suffix(HALF_FLOAT_SUFFIX) {
            grid_type = base.to_string();
            half = true;
        }
        let instance_parent = reader.string()?;
        let grid_pos = reader.i64()?;
        let _block_pos = reader.i64()?;
        let end_pos = reader.i64()?;
        let descriptor_end = reader.at;
        let scalar = match grid_type.as_str() {
            FLOAT_TREE_TYPE => Some(Scalar::F32),
            DOUBLE_TREE_TYPE => Some(Scalar::F64),
            _ => None,
        };
        if scalar.is_none() || !instance_parent.is_empty() {
            let reason = if instance_parent.is_empty() {
                format!("{unique_name} ({grid_type})")
            } else {
                format!("{unique_name} (instanced grid)")
            };
            skipped.push(reason);
            if has_offsets {
                let next = usize::try_from(end_pos)
                    .map_err(|_| "a VDB grid offset points past the end of the file".to_string())?;
                if next > bytes.len() {
                    return Err("a VDB grid offset points past the end of the file".to_string());
                }
                reader.at = next;
                continue;
            }
            return Err(format!(
                "VDB stream without grid offsets: cannot skip the grid {unique_name}"
            ));
        }
        let scalar = scalar.unwrap();
        let (start, end, next) = if has_offsets {
            let start = usize::try_from(grid_pos)
                .map_err(|_| "a VDB grid offset points past the end of the file".to_string())?;
            let end = usize::try_from(end_pos)
                .map_err(|_| "a VDB grid offset points past the end of the file".to_string())?;
            if end > bytes.len() || start > end {
                return Err("a VDB grid offset points past the end of the file".to_string());
            }
            (start, Some(end), end)
        } else {
            (descriptor_end, None, descriptor_end)
        };
        let (grid, read_end) = read_grid(bytes, start, end, version, &unique_name, scalar, half)?;
        grids.push(grid);
        reader.at = if has_offsets { next } else { read_end };
    }
    Ok(VdbFileRead { grids, skipped })
}

/// Read the float grids of a `.vdb` file.
pub fn read_bytes(bytes: &[u8]) -> Result<Vec<VdbGrid>, String> {
    Ok(read_file(bytes)?.grids)
}

// ---- tests ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vdb::sphere_grid;

    fn sample_level() -> VdbGrid {
        sphere_grid(Vec3::ZERO, 0.9, 0.12, VdbClass::LevelSet, "surface", 3).expect("sphere")
    }

    fn sample_fog() -> VdbGrid {
        sphere_grid(Vec3::ZERO, 0.8, 0.15, VdbClass::FogVolume, "density", 2).expect("fog")
    }

    fn assert_grids_match(a: &VdbGrid, b: &VdbGrid) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.class, b.class);
        assert!((a.background - b.background).abs() < 1e-6);
        assert!((a.transform.origin - b.transform.origin).length() < 1e-6);
        assert!((a.transform.voxel_size - b.transform.voxel_size).length() < 1e-6);
        assert_eq!(a.leaves.len(), b.leaves.len());
        for (left, right) in a.leaves.iter().zip(&b.leaves) {
            assert_eq!(left.origin, right.origin);
            assert_eq!(left.active, right.active);
            assert_eq!(left.values.len(), 512);
            for (x, y) in left.values.iter().zip(&right.values) {
                assert!((x - y).abs() < 1e-6, "leaf value {x} vs {y}");
            }
        }
        let a_tiles: Vec<_> = {
            let mut tiles = a.tiles.clone();
            tiles.sort_by_key(|t| (t.origin, t.dim));
            tiles
        };
        let b_tiles: Vec<_> = {
            let mut tiles = b.tiles.clone();
            tiles.sort_by_key(|t| (t.origin, t.dim));
            tiles
        };
        assert_eq!(a_tiles.len(), b_tiles.len());
        for (left, right) in a_tiles.iter().zip(&b_tiles) {
            assert_eq!(left.origin, right.origin);
            assert_eq!(left.dim, right.dim);
            assert_eq!(left.active, right.active);
            assert!((left.value - right.value).abs() < 1e-6);
        }
        assert_eq!(a.active_count(), b.active_count());
    }

    #[test]
    fn header_is_a_spec_openvdb_header() {
        let grid = sample_level();
        let bytes = write_bytes(std::slice::from_ref(&grid)).expect("write");
        assert_eq!(
            i64::from_le_bytes(bytes[0..8].try_into().unwrap()),
            MAGIC,
            "64-bit magic"
        );
        assert_eq!(bytes[0..4], [0x20, 0x42, 0x44, 0x56], "\"VDB \" bytes");
        let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        assert_eq!(version, FILE_VERSION);
        assert!((222..=225).contains(&version));
        assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 10);
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), 0);
        assert_eq!(bytes[20], 1, "grid offsets flag");
        assert_eq!(&bytes[21..57], UUID, "36-byte UUID string");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains(FLOAT_TREE_TYPE));
        // The grid metadata names OpenVDB records.
        for key in [
            "class",
            "level set",
            "name",
            "file_bbox_min",
            "file_bbox_max",
            "file_mem_bytes",
            "file_voxel_count",
            "file_compression",
            "AffineMap",
        ] {
            let found = bytes
                .windows(key.len())
                .any(|window| window == key.as_bytes());
            assert!(found, "the file carries {key}");
        }
    }

    #[test]
    fn round_trip_level_set_and_fog_grids() {
        for grid in [sample_level(), sample_fog()] {
            let bytes = write_bytes(std::slice::from_ref(&grid)).expect("write");
            let back = read_bytes(&bytes).expect("read back");
            assert_eq!(back.len(), 1);
            assert_grids_match(&grid, &back[0]);
            // Sparse storage: the written grid holds leaves, not a dense box.
            assert!(!back[0].leaves.is_empty());
            assert!(back[0].leaves.len() < 200);
            let (lo, hi) = back[0].active_bbox().expect("active box");
            let volume = (hi[0] - lo[0] + 1) as i64
                * (hi[1] - lo[1] + 1) as i64
                * (hi[2] - lo[2] + 1) as i64;
            assert!(
                (back[0].active_count() as i64) < volume,
                "sparse active count {} vs box {volume}",
                back[0].active_count()
            );
        }
    }

    #[test]
    fn multiple_grids_keep_their_names_and_order() {
        let level = sample_level();
        let fog = sample_fog();
        let bytes = write_bytes(&[level.clone(), fog.clone()]).expect("write");
        let file = read_file(&bytes).expect("read");
        assert!(file.skipped.is_empty());
        assert_eq!(file.grids.len(), 2);
        assert_eq!(file.grids[0].name, "surface");
        assert_eq!(file.grids[0].class, VdbClass::LevelSet);
        assert_eq!(file.grids[1].name, "density");
        assert_eq!(file.grids[1].class, VdbClass::FogVolume);
        assert_grids_match(&level, &file.grids[0]);
        assert_grids_match(&fog, &file.grids[1]);
        // Duplicate names get OpenVDB's "\x1e<n>" unique suffix in the
        // descriptor while the grid keeps its readable name.
        let bytes = write_bytes(&[fog.clone(), fog.clone()]).expect("write");
        let back = read_bytes(&bytes).expect("read duplicate names");
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].name, "density");
        assert_eq!(back[1].name, "density");
        assert_grids_match(&fog, &back[0]);
        assert_grids_match(&fog, &back[1]);
    }

    #[test]
    fn tiles_and_root_tiles_round_trip() {
        // A grid made only of a root tile and a level-2 tile, plus one leaf.
        let mut grid = VdbGrid::new("tiles", VdbClass::FogVolume, 0.0, 0.25, Vec3::ZERO);
        grid.tiles.push(VdbTile {
            origin: [0, 0, 0],
            dim: 128,
            value: 0.5,
            active: true,
        });
        grid.tiles.push(VdbTile {
            origin: [8192, 0, 0],
            dim: 4096,
            value: 0.25,
            active: true,
        });
        grid.tiles.push(VdbTile {
            origin: [256, 0, 0],
            dim: 8,
            value: 0.75,
            active: false,
        });
        let leaf = grid.touch_leaf([140, 4, 4]);
        assert_eq!(leaf.origin, [136, 0, 0]);
        leaf.values[0] = 1.0;
        leaf.active[0] = 1;
        let bytes = write_bytes(std::slice::from_ref(&grid)).expect("write");
        let back = read_bytes(&bytes).expect("read");
        assert_eq!(back.len(), 1);
        assert_grids_match(&grid, &back[0]);
        assert_eq!(back[0].get_value([8192, 100, 100]), 0.25);
        assert!(back[0].is_active([8192, 100, 100]));
        assert_eq!(back[0].get_value([4, 4, 4]), 0.5);
        assert!(back[0].is_active([4, 4, 4]));
        let leaf = back[0].leaf_at([140, 4, 4]).expect("leaf at 136");
        assert_eq!(leaf.values[0], 1.0);
        assert!(back[0].is_active([136, 0, 0]));
        assert_eq!(back[0].get_value([258, 4, 4]), 0.75);
        assert!(!back[0].is_active([258, 4, 4]));
        let peak = back[0].active_peak();
        assert!((peak - 1.0).abs() < 1e-6, "peak {peak}");
    }

    #[test]
    fn handles_empty_grid_and_rejects_bad_input() {
        let empty = VdbGrid::new("empty", VdbClass::FogVolume, 0.0, 0.5, Vec3::ZERO);
        let bytes = write_bytes(std::slice::from_ref(&empty)).expect("write empty");
        let back = read_bytes(&bytes).expect("read empty");
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].name, "empty");
        assert!(back[0].leaves.is_empty());
        assert!(back[0].active_bbox().is_none());
        assert_eq!(back[0].active_peak(), 0.0);

        assert!(write_bytes(&[]).is_err());
        assert!(read_bytes(b"").is_err());
        assert!(read_bytes(b"not a vdb file at all").is_err());
        let mut bad_magic = bytes.clone();
        bad_magic[0] ^= 0xff;
        assert!(read_bytes(&bad_magic).unwrap_err().contains("magic"));
        let mut bad_version = bytes.clone();
        bad_version[8..12].copy_from_slice(&999u32.to_le_bytes());
        assert!(
            read_bytes(&bad_version)
                .unwrap_err()
                .contains("version 999")
        );
        for cut in [8, 40, 100, bytes.len() / 2, bytes.len() - 1] {
            assert!(
                read_bytes(&bytes[..cut]).is_err(),
                "a file cut at {cut} bytes is rejected"
            );
        }
        // A leaf that is not aligned to 8 voxels is refused before writing.
        let mut misaligned = sample_fog();
        misaligned.leaves[0].origin[0] += 1;
        assert!(write_bytes(&[misaligned]).is_err());
    }

    /// Build a tiny valid `.vdb` file by hand: a single fog grid holding one
    /// root tile, with a `TranslationMap` transform. This is independent of
    /// the writer and checks the reader against the documented byte layout.
    fn hand_built_single_tile_file() -> Vec<u8> {
        let mut out = Vec::new();
        put_i64(&mut out, MAGIC);
        put_u32(&mut out, 224);
        put_u32(&mut out, 10);
        put_u32(&mut out, 0);
        out.push(1);
        out.extend_from_slice(&[b'0'; 36]);
        put_u32(&mut out, 0); // file metadata
        put_i32(&mut out, 1); // one grid
        put_string(&mut out, "smoke\u{1e}0");
        put_string(&mut out, "Tree_float_5_4_3");
        put_string(&mut out, "");
        let offsets_at = out.len();
        out.extend_from_slice(&[0u8; 24]);
        let grid_pos = out.len() as i64;
        put_u32(&mut out, 0); // compression none
        // Grid metadata: class fog volume, name smoke, string and int64 entries.
        put_u32(&mut out, 3);
        put_string(&mut out, "class");
        put_string(&mut out, "string");
        let class = b"fog volume";
        put_u32(&mut out, class.len() as u32);
        out.extend_from_slice(class);
        put_string(&mut out, "name");
        put_string(&mut out, "string");
        let name = b"smoke";
        put_u32(&mut out, name.len() as u32);
        out.extend_from_slice(name);
        put_string(&mut out, "file_voxel_count");
        put_string(&mut out, "int64");
        put_u32(&mut out, 8);
        out.extend_from_slice(&(1u64 << 36).to_le_bytes());
        // TranslationMap transform: (1.5, -2.0, 3.0).
        put_string(&mut out, "TranslationMap");
        put_f64(&mut out, 1.5);
        put_f64(&mut out, -2.0);
        put_f64(&mut out, 3.0);
        // Tree: one buffer, bottom = 0, one root tile, no children.
        put_i32(&mut out, 1);
        put_f32(&mut out, 0.0);
        put_u32(&mut out, 1);
        put_u32(&mut out, 0);
        put_coord(&mut out, [4096, 0, 0]);
        put_f32(&mut out, 0.4);
        out.push(1);
        let block_pos = out.len() as i64;
        let end_pos = out.len() as i64;
        out[offsets_at..offsets_at + 8].copy_from_slice(&grid_pos.to_le_bytes());
        out[offsets_at + 8..offsets_at + 16].copy_from_slice(&block_pos.to_le_bytes());
        out[offsets_at + 16..offsets_at + 24].copy_from_slice(&end_pos.to_le_bytes());
        out
    }

    #[test]
    fn reads_a_hand_built_spec_fixture() {
        let bytes = hand_built_single_tile_file();
        let file = read_file(&bytes).expect("hand-built fixture");
        assert!(file.skipped.is_empty());
        assert_eq!(file.grids.len(), 1);
        let grid = &file.grids[0];
        assert_eq!(grid.name, "smoke", "name comes from metadata");
        assert_eq!(grid.class, VdbClass::FogVolume);
        assert_eq!(grid.background, 0.0);
        assert!((grid.transform.origin - Vec3::new(1.5, -2.0, 3.0)).length() < 1e-6);
        assert!((grid.transform.voxel_size - Vec3::ONE).length() < 1e-6);
        assert_eq!(grid.leaves.len(), 0);
        assert_eq!(grid.tiles.len(), 1);
        assert_eq!(grid.tiles[0].origin, [4096, 0, 0]);
        assert_eq!(grid.tiles[0].dim, 4096);
        assert!((grid.tiles[0].value - 0.4).abs() < 1e-6);
        assert!(grid.is_active([4096, 0, 0]));
        assert_eq!(grid.active_count(), 1u64 << 36);
    }

    fn hand_built_level_set_leaf_with_active_mask_compression() -> Vec<u8> {
        // A version-224 file with active-mask compression: one level-2 node,
        // one level-1 node and one leaf. The leaf stores metadata 3 (a
        // selection mask, no stored inactive values: inactive0 = -background,
        // inactive1 = background) and only the two active values.
        let mut out = Vec::new();
        put_i64(&mut out, MAGIC);
        put_u32(&mut out, 224);
        put_u32(&mut out, 13);
        put_u32(&mut out, 0);
        out.push(1);
        out.extend_from_slice(&[b'1'; 36]);
        put_u32(&mut out, 0);
        put_i32(&mut out, 1);
        put_string(&mut out, "ls");
        put_string(&mut out, "Tree_float_5_4_3");
        put_string(&mut out, "");
        let offsets_at = out.len();
        out.extend_from_slice(&[0u8; 24]);
        let grid_pos = out.len() as i64;
        put_u32(&mut out, COMPRESS_ACTIVE_MASK);
        // metadata: class level set, name ls
        put_u32(&mut out, 2);
        put_string(&mut out, "class");
        put_string(&mut out, "string");
        put_u32(&mut out, 9);
        out.extend_from_slice(b"level set");
        put_string(&mut out, "name");
        put_string(&mut out, "string");
        put_u32(&mut out, 2);
        out.extend_from_slice(b"ls");
        // ScaleTranslateMap: translation (0.1, 0.2, 0.3), scale (0.25, 0.25, 0.25)
        // followed by voxel size, inverse scale, inverse squared scale and
        // inverse twice scale.
        put_string(&mut out, "ScaleTranslateMap");
        for value in [0.1, 0.2, 0.3, 0.25, 0.25, 0.25, 0.25, 0.25, 0.25] {
            put_f64(&mut out, value);
        }
        for _ in 0..9 {
            put_f64(&mut out, 4.0);
        }
        // Tree topology.
        put_i32(&mut out, 1);
        put_f32(&mut out, 0.75); // background
        put_u32(&mut out, 0);
        put_u32(&mut out, 1);
        put_coord(&mut out, [0, 0, 0]); // level-2 origin
        // Level-2 node: 32768 slots, one child at local (0,0,0); one 128-tile
        // at local (1,0,0) with value 0.25 and active state on.
        let mut child2 = vec![0u64; 512];
        let mut value2 = vec![0u64; 512];
        mask_set(&mut child2, 0, true);
        mask_set(&mut value2, slot_index([1, 0, 0], 5), true);
        put_mask(&mut out, &child2);
        put_mask(&mut out, &value2);
        out.push(6); // all values stored
        for index in 0..32768usize {
            let value = if index == 0 {
                0.0
            } else if index == slot_index([1, 0, 0], 5) {
                0.25
            } else {
                0.75
            };
            put_f32(&mut out, value);
        }
        // Level-1 node at origin (0,0,0): 4096 slots, one leaf at slot 0.
        let mut child1 = vec![0u64; 64];
        let value1 = vec![0u64; 64];
        mask_set(&mut child1, 0, true);
        put_mask(&mut out, &child1);
        put_mask(&mut out, &value1);
        out.push(6);
        for index in 0..4096usize {
            put_f32(&mut out, if index == 0 { 0.0 } else { 0.75 });
        }
        // Leaf topology mask: voxel index 0 and 5 active.
        let mut leaf_mask_words = [0u64; 8];
        leaf_mask_words[0] = (1u64 << 0) | (1u64 << 5);
        put_mask(&mut out, &leaf_mask_words);
        let block_pos = out.len() as i64;
        // Leaf buffers: mask again, metadata byte 3, selection mask (none of
        // the inactive voxels are 0.75 except voxel 9 which is +background),
        // then the two active values.
        put_mask(&mut out, &leaf_mask_words);
        out.push(3);
        let mut selection = [0u64; 8];
        selection[0] = 1u64 << 9;
        put_mask(&mut out, &selection);
        put_f32(&mut out, -0.5);
        put_f32(&mut out, 0.5);
        let end_pos = out.len() as i64;
        out[offsets_at..offsets_at + 8].copy_from_slice(&grid_pos.to_le_bytes());
        out[offsets_at + 8..offsets_at + 16].copy_from_slice(&block_pos.to_le_bytes());
        out[offsets_at + 16..offsets_at + 24].copy_from_slice(&end_pos.to_le_bytes());
        out
    }

    #[test]
    fn masked_leaf_fixture_restores_inactive_values() {
        let bytes = hand_built_level_set_leaf_with_active_mask_compression();
        let file = read_file(&bytes).expect("masked fixture");
        assert_eq!(file.grids.len(), 1);
        let grid = &file.grids[0];
        assert_eq!(grid.name, "ls");
        assert_eq!(grid.class, VdbClass::LevelSet);
        assert_eq!(grid.background, 0.75);
        assert!((grid.transform.origin - Vec3::new(0.1, 0.2, 0.3)).length() < 1e-6);
        assert!((grid.transform.voxel_size - Vec3::splat(0.25)).length() < 1e-6);
        assert_eq!(grid.leaves.len(), 1);
        let leaf = &grid.leaves[0];
        assert_eq!(leaf.origin, [0, 0, 0]);
        assert_eq!(leaf.values[0], -0.5);
        assert_eq!(leaf.values[5], 0.5);
        assert_eq!(leaf.values[1], -0.75, "inactive default is -background");
        assert_eq!(leaf.values[9], 0.75, "selection mask restores +background");
        assert!(grid.is_active([0, 0, 0]));
        assert!(grid.is_active([0, 0, 5]));
        assert!(!grid.is_active([1, 0, 0]));
        // The 128 tile from the level-2 value array is restored too.
        assert_eq!(grid.get_value([128, 0, 0]), 0.25);
        assert!(grid.is_active([128, 0, 0]));
    }

    fn write_bytes_with_compression(grids: &[VdbGrid], compression: u32) -> Vec<u8> {
        // Test-only writer path: topology and masks identical to `write_bytes`,
        // values written as all-values buffers inside a compressed block.
        let trees: Vec<TreeBuild<'_>> =
            grids.iter().map(|grid| build_tree(grid).unwrap()).collect();
        let names = unique_names(grids);
        let mut out = Vec::new();
        put_i64(&mut out, MAGIC);
        put_u32(&mut out, FILE_VERSION);
        put_u32(&mut out, LIBRARY_MAJOR_VERSION);
        put_u32(&mut out, LIBRARY_MINOR_VERSION);
        out.push(1);
        out.extend_from_slice(UUID);
        write_meta(&mut out, &[]);
        put_i32(&mut out, grids.len() as i32);
        let write_compressed = |out: &mut Vec<u8>, values: &[f32]| {
            out.push(NO_MASK_AND_ALL_VALS);
            let mut raw = Vec::with_capacity(values.len() * 4);
            for value in values {
                put_f32(&mut raw, *value);
            }
            if compression & COMPRESS_BLOSC != 0 {
                // A memcpy-only Blosc chunk (flags 0x02, codec 0), 16-byte header.
                let mut frame = vec![0u8; 16];
                frame[2] = 0x2;
                frame[3] = 4;
                frame[4..8].copy_from_slice(&(raw.len() as u32).to_le_bytes());
                frame[8..12].copy_from_slice(&(raw.len() as u32).to_le_bytes());
                frame[11] = 0;
                frame[12..16].copy_from_slice(&(1u32).to_le_bytes());
                frame.extend_from_slice(&raw);
                put_i64(out, frame.len() as i64);
                out.extend_from_slice(&frame);
            } else if compression & COMPRESS_ZIP != 0 {
                let zipped = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
                if zipped.len() < raw.len() {
                    put_i64(out, zipped.len() as i64);
                    out.extend_from_slice(&zipped);
                } else {
                    put_i64(out, -(raw.len() as i64));
                    out.extend_from_slice(&raw);
                }
            } else {
                out.extend_from_slice(&raw);
            }
        };
        for ((grid, tree), unique) in grids.iter().zip(&trees).zip(&names) {
            put_string(&mut out, unique);
            put_string(&mut out, FLOAT_TREE_TYPE);
            put_string(&mut out, "");
            let offsets_at = out.len();
            out.extend_from_slice(&[0u8; 24]);
            let grid_pos = out.len() as i64;
            put_u32(&mut out, compression);
            write_meta(&mut out, &grid_metadata(grid));
            write_transform(&mut out, &grid.transform);
            // Topology with compressed value buffers.
            put_i32(&mut out, 1);
            put_f32(&mut out, grid.background);
            put_u32(&mut out, tree.root_tiles.len() as u32);
            put_u32(&mut out, tree.levels.len() as u32);
            for tile in &tree.root_tiles {
                put_coord(&mut out, tile.origin);
                put_f32(&mut out, tile.value);
                out.push(tile.active as u8);
            }
            fn level1(
                out: &mut Vec<u8>,
                level: &Level1Build<'_>,
                background: f32,
                w: &dyn Fn(&mut Vec<u8>, &[f32]),
            ) {
                let count = 16usize * 16 * 16;
                let mut child = vec![0u64; count / 64];
                let mut values = vec![background; count];
                let mut vmask = vec![0u64; count / 64];
                for leaf in level.sorted_leaves() {
                    let slot = slot_index(slot_local(leaf.origin, level.origin, LEAF_DIM), 4);
                    mask_set(&mut child, slot, true);
                    values[slot] = 0.0;
                }
                for tile in level.sorted_tiles() {
                    let slot = slot_index(slot_local(tile.origin, level.origin, LEAF_DIM), 4);
                    values[slot] = tile.value;
                    mask_set(&mut vmask, slot, tile.active);
                }
                put_mask(out, &child);
                put_mask(out, &vmask);
                w(out, &values);
                for leaf in level.sorted_leaves() {
                    put_mask(out, &leaf_mask(leaf));
                }
            }
            fn level2(
                out: &mut Vec<u8>,
                level: &Level2Build<'_>,
                background: f32,
                w: &dyn Fn(&mut Vec<u8>, &[f32]),
            ) {
                let count = 32usize * 32 * 32;
                let mut child = vec![0u64; count / 64];
                let mut values = vec![background; count];
                let mut vmask = vec![0u64; count / 64];
                for l1 in level.sorted_levels() {
                    let slot = slot_index(slot_local(l1.origin, level.origin, LEVEL1_DIM), 5);
                    mask_set(&mut child, slot, true);
                    values[slot] = 0.0;
                }
                for tile in level.sorted_tiles() {
                    let slot = slot_index(slot_local(tile.origin, level.origin, LEVEL1_DIM), 5);
                    values[slot] = tile.value;
                    mask_set(&mut vmask, slot, tile.active);
                }
                put_mask(out, &child);
                put_mask(out, &vmask);
                w(out, &values);
                for l1 in level.sorted_levels() {
                    level1(out, l1, background, w);
                }
            }
            for l2 in tree.sorted_levels() {
                put_coord(&mut out, l2.origin);
                level2(&mut out, l2, grid.background, &write_compressed);
            }
            let block_pos = out.len() as i64;
            for l2 in tree.sorted_levels() {
                for l1 in l2.sorted_levels() {
                    for leaf in l1.sorted_leaves() {
                        put_mask(&mut out, &leaf_mask(leaf));
                        write_compressed(&mut out, &leaf.values);
                    }
                }
            }
            let end_pos = out.len() as i64;
            out[offsets_at..offsets_at + 8].copy_from_slice(&grid_pos.to_le_bytes());
            out[offsets_at + 8..offsets_at + 16].copy_from_slice(&block_pos.to_le_bytes());
            out[offsets_at + 16..offsets_at + 24].copy_from_slice(&end_pos.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_zlib_and_blosc_compressed_grids() {
        let grid = sample_fog();
        for compression in [
            COMPRESS_ZIP,
            COMPRESS_ACTIVE_MASK,
            COMPRESS_ZIP | COMPRESS_ACTIVE_MASK,
            COMPRESS_BLOSC | COMPRESS_ACTIVE_MASK,
        ] {
            let bytes = write_bytes_with_compression(std::slice::from_ref(&grid), compression);
            let back = read_bytes(&bytes).expect("compressed read");
            assert_eq!(back.len(), 1);
            assert_grids_match(&grid, &back[0]);
        }
    }

    #[test]
    fn lz4_and_f16_helpers_decode_known_values() {
        // LZ4 block: token 0x40 = 4 literals, then a match of 4 bytes at
        // offset 4: "abcd" + "abcd" = "abcdabcd".
        let block = [0x40, b'a', b'b', b'c', b'd', 0x04, 0x00];
        assert_eq!(lz4_block_decode(&block, 8), Some(b"abcdabcd".to_vec()));
        assert_eq!(lz4_block_decode(&block, 9), None);
        assert_eq!(lz4_block_decode(&[0x00, 0x01, 0x00], 4), None);
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xc000), -2.0);
        assert_eq!(f16_to_f32(0x7bff), 65504.0);
        assert!(f16_to_f32(0x7c00).is_infinite());
    }

    #[test]
    fn file_sop_imports_a_vdb_file_and_reports_bad_files() {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let grid = sample_level();
            let path = std::env::temp_dir().join("stream_vdb_file_sop_test.vdb");
            let path_text = path.to_string_lossy().to_string();
            save_file(&path_text, std::slice::from_ref(&grid)).expect("save");
            let geometry = crate::import::load_path(&path_text).expect("File reads .vdb");
            assert_eq!(geometry.vdbs.len(), 1);
            assert_eq!(geometry.vdbs[0].name, "surface");
            assert_eq!(geometry.vdbs[0].class, VdbClass::LevelSet);
            assert_eq!(
                geometry.vdbs[0].active_count(),
                grid.active_count(),
                "File SOP keeps the sparse voxels"
            );
            assert_eq!(
                geometry.point_count(),
                8,
                "active box corners for pick and frame"
            );
            assert!(
                geometry.display_proxy().is_some(),
                "the imported grid previews"
            );
            // A truncated file fails with a message, not a panic.
            let bad = std::env::temp_dir().join("stream_vdb_file_sop_bad.vdb");
            let bad_text = bad.to_string_lossy().to_string();
            let bytes = std::fs::read(&path).expect("saved bytes");
            std::fs::write(&bad, &bytes[..bytes.len() / 2]).expect("write bad");
            let error = crate::import::load_path(&bad_text).expect_err("truncated VDB");
            assert!(
                error.contains("truncated") || error.contains("VDB"),
                "{error}"
            );
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(&bad);
        }
    }

    #[test]
    fn node_evaluate_covers_all_six_vdb_sops() {
        use crate::nodes::{NodeKind, defaults, evaluate};
        let torus = crate::vdb::tests_support::torus();
        let level = evaluate(
            NodeKind::VdbFromPolygons,
            &[Some(&torus)],
            &defaults(NodeKind::VdbFromPolygons),
        );
        assert_eq!(level.vdbs.len(), 1, "VDB from Polygons evaluates");
        assert_eq!(level.vdbs[0].name, "surface");
        assert_eq!(level.vdbs[0].class, VdbClass::LevelSet);

        let sphere = crate::geometry::sphere_mesh(0.7, 2);
        let mut fog_values = defaults(NodeKind::VdbFromPolygons);
        fog_values.0[crate::vdb::P_CLASS] = crate::nodes::Value::Enum(1);
        fog_values.0[crate::vdb::P_NAME] = crate::nodes::Value::Text("density".into());
        let fog = evaluate(NodeKind::VdbFromPolygons, &[Some(&sphere)], &fog_values);
        assert_eq!(fog.vdbs[0].class, VdbClass::FogVolume);

        let combined = evaluate(
            NodeKind::VdbCombine,
            &[Some(&level), Some(&fog)],
            &defaults(NodeKind::VdbCombine),
        );
        assert_eq!(combined.vdbs.len(), 1, "VDB Combine evaluates");

        let smoothed = evaluate(
            NodeKind::VdbSmooth,
            &[Some(&level)],
            &defaults(NodeKind::VdbSmooth),
        );
        assert_eq!(smoothed.vdbs.len(), 1, "VDB Smooth evaluates");

        let resampled = evaluate(
            NodeKind::VdbResample,
            &[Some(&level)],
            &defaults(NodeKind::VdbResample),
        );
        assert_eq!(resampled.vdbs.len(), 1, "VDB Resample evaluates");
        assert!((resampled.vdbs[0].transform.voxel_size.x - 0.12).abs() < 1e-6);

        let activated = evaluate(
            NodeKind::VdbActivate,
            &[Some(&level)],
            &defaults(NodeKind::VdbActivate),
        );
        assert_eq!(activated.vdbs.len(), 1, "VDB Activate evaluates");
        assert!(activated.vdbs[0].active_count() > level.vdbs[0].active_count());

        let mesh = evaluate(
            NodeKind::ConvertVdb,
            &[Some(&level)],
            &defaults(NodeKind::ConvertVdb),
        );
        assert!(mesh.vdbs.is_empty());
        assert!(
            mesh.tri_count() > 100,
            "VDB to Polygons tris {}",
            mesh.tri_count()
        );

        let mut back_values = defaults(NodeKind::ConvertVdb);
        back_values.0[crate::vdb::V_MODE] = crate::nodes::Value::Enum(1);
        back_values.0[crate::vdb::V_NAME] = crate::nodes::Value::Text("from_mesh".into());
        let grid = evaluate(NodeKind::ConvertVdb, &[Some(&torus)], &back_values);
        assert_eq!(grid.vdbs.len(), 1, "Polygons to VDB evaluates");
        assert_eq!(grid.vdbs[0].name, "from_mesh");
    }

    #[test]
    fn write_geometry_reports_missing_vdb() {
        let geometry = Geometry::new();
        let error = write_geometry(&geometry).unwrap_err();
        assert!(error.contains("no VDB volume"), "{error}");
    }

    #[test]
    fn writes_and_reads_a_real_file_on_desktop() {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let grid = sample_level();
            let path = std::env::temp_dir().join("stream_vdb_io_test.vdb");
            let path_text = path.to_string_lossy().to_string();
            save_file(&path_text, std::slice::from_ref(&grid)).expect("save");
            let bytes = std::fs::read(&path).expect("file exists");
            assert_eq!(&bytes[0..4], &[0x20, 0x42, 0x44, 0x56]);
            let back = load_file(&path_text).expect("load");
            assert_eq!(back.len(), 1);
            assert_grids_match(&grid, &back[0]);
            let _ = std::fs::remove_file(&path);
            assert!(load_file("/nonexistent/none.vdb").is_err());
        }
    }
}
