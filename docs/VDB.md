# Sparse VDB volumes (OpenVDB)

Stream stores sparse voxel volumes as real OpenVDB float grids: level sets and
fog volumes, with named grids, a transform, a background value, active voxel
masks and constant tiles. The data lives in `src/vdb.rs`; the `.vdb` reader and
writer lives in `src/vdb_io.rs`. The nodes run in the desktop app and in the
browser (wasm) build, the preview is drawn by the viewport, the browser view
and the still renderer, and VEX reads the grids through `volumesample` and
`volumegradient`. The work is tracked in `docs/ROADMAP.md` (batch 16).

## Data model

A `VdbGrid` is one float grid:

- `name`: the grid name stored in the `.vdb` metadata (`surface`, `density`,
  ...). A node can return several grids; the nodes pick the first one unless a
  grid name is given.
- `class`: `Level Set` (a signed distance in a narrow band, negative inside,
  clamped to `±background`) or `Fog Volume` (a density that is 1 inside the
  surface and falls off to 0 outside, with background 0).
- `background`: the constant value of every voxel that is not stored, `+band`
  for level sets and 0 for fog volumes.
- `transform`: voxel size and world origin. Index `i` sits at
  `origin + i * voxel_size`.
- Sparse tree storage (`5_4_3` layout): 8×8×8 leaf nodes (`VdbLeaf`, 512 values
  and a 512-bit active mask), constant tiles (`VdbTile`) of 8, 128 or 4096
  voxels a side, and the background. A solid interior is an inactive `-band`
  tile for level sets (or an active density tile for fog), so an empty or
  constant part of the volume costs one tile instead of voxels. There is no
  dense 3D array anywhere.
- `metadata`: class, grid name, active bounding box, voxel count, memory
  estimate and compression description, written into every `.vdb` grid.

Voxels are addressed in leaf offset order `(x << 6) | (y << 3) | z`, which is
OpenVDB's leaf order. Sampling (`sample_world`) is trilinear in index space;
`gradient_world` is a central difference with the voxel size.

The grid payload rides on `Geometry::vdbs` (`vdb_geometry` wraps a grid with
eight corner points of the active box for bounds, pick and framing, a `vdb`
logical primitive, and detail attributes `vdb_class`, `vdb_name`,
`vdb_active_voxels`, `vdb_leaves`, `vdb_tiles`, `vdb_voxel_size`,
`vdb_bbox_min` and `vdb_bbox_max`). `Transform` nodes move and scale the
transform with the rest of the geometry; `Merge` keeps every grid.

## SOPs

| SOP | Parameters | What it does |
| --- | --- | --- |
| **VDB from Polygons** | Class (Level Set, Fog Volume), Grid name, Voxel size, Band voxels, Falloff, Point radius | Builds a grid from an input mesh (signed distance from the triangles, inside by ray parity) or a point cloud (union of spheres of Point radius; zero uses two voxels). Level sets clamp to ±Band voxels and store the deep interior as inactive tiles; fog volumes use a linear falloff of Falloff voxels. Caps the working box at 4,000,000 voxels with an error that asks for a larger voxel size. |
| **VDB Combine** | Operation (Union, Intersection, Difference, Sum, Max) | Two grids on inputs 1 and 2. Level sets combine signed distances (Union = min, Intersection = max, Difference = `max(a, -b)`, Sum = `a + b`, Max = max); fog volumes combine densities (Union = max, Intersection = min, Difference = `max(a - b, 0)`, Sum = `a + b`, Max = max). Mixed classes are rejected with an error. |
| **VDB Smooth** | Iterations (1–16), Strength (0.05–1) | Averaging filter over the 6-neighbourhood of every active voxel, keeping the class, sign and background. |
| **VDB Resample** | Voxel size | Rebuilds the grid at a new voxel size by trilinear sampling in world space, keeping the class, name and world bounds. Caps the result at 4,000,000 voxels. |
| **VDB Activate** | Mode (Level Set Interior, Bounding Box), Iso value, Box center, Box size | Level Set Interior flood-fills the outside of a level set from a padded box boundary and activates every interior voxel with `-background`; interior regions become active tiles where they are uniform. Bounding Box activates every voxel inside a world-space box (any class). |
| **Convert VDB** | Mode (VDB to Polygons, Polygons to VDB), Grid name, Iso value, Voxel size, Class | VDB to Polygons meshes the named grid (or the first) at the iso value with marching tetrahedra over a consistent six-tetrahedron cube split, so a closed level set gives a watertight mesh with shared vertices and gradient normals. Fog volumes mesh at their iso surface. Polygons to VDB builds a level set or fog grid from the input mesh or points. |

Errors are reported through `cook::report_current` and `vdb::last_error()`
(for example "connect a VDB volume on input 1", "has no VDB volume", "has no
VDB grid named ...", "needs a level set grid", "above the 4,000,000 voxel cap"
and "the surface at iso ... has no polygons"). Failed nodes return an empty
geometry with a `vdb_error` detail string.

## `.vdb` file format

`src/vdb_io.rs` reads and writes the OpenVDB file format, not a private
container:

- **Header:** the 8-byte little-endian magic `0x56444220` (`"VDB "` plus a
  zero half), file format version `224`, library version `10.0`, a grid
  offsets flag and a 36-byte UUID string, followed by the file metadata map.
- **Grid descriptor:** unique grid name (duplicates and empty names get
  OpenVDB's `\x1e<n>` suffix), tree type `Tree_float_5_4_3`, instance parent
  (empty), and three 64-bit offsets: grid data, leaf buffers and grid end.
- **Grid:** compression flags (`0` = none, `1` = zlib, `2` = active values,
  `4` = Blosc), a metadata map (`class`, `name`, `file_bbox_min`,
  `file_bbox_max`, `file_mem_bytes`, `file_voxel_count`, `file_compression`),
  an `AffineMap` transform whose rows are the voxel-size axes and the origin,
  and the tree.
- **Tree topology:** one value buffer, the background float, root tiles
  (`coord`, value, active), root children at 4096-voxel origins, level-2
  internal nodes (32×32×32 children, 32768-bit child and value masks and value
  array), level-1 internal nodes (16×16×16 children, 4096-bit masks and value
  array), then each leaf's 512-bit value mask.
- **Leaf buffers:** for every leaf in depth-first child order, the 512-bit
  mask again and the 512 values. Each value buffer starts with OpenVDB's
  metadata byte (`6` = all values stored; `0`–`5` describe inactive-value
  masks); zlib and Blosc buffers sit behind a signed length.

Stream writes uncompressed grids (compression `0`) with version 224, which
OpenVDB, Houdini and Blender open. The reader also understands:

- file format versions 222 to 225, half-float float trees
  (`Tree_float_5_4_3_HalfFloat`), double trees (`Tree_double_5_4_3`);
- compression: none, zlib, active-value masks and Blosc (LZ4 and zlib streams
  with byte shuffle or memcpy), each block behind its signed length;
- transforms: `AffineMap`, `UnitaryMap`, `ScaleMap`, `UniformScaleMap`,
  `ScaleTranslateMap`, `UniformScaleTranslateMap` and `TranslationMap`;
- metadata maps of every OpenVDB type (unknown types are skipped by size);
- streams without grid offsets (read sequentially).

Non-float grids (vector, point data, mask, integer grids), instanced grids
and frustum transforms are reported in `VdbFileRead::skipped` or as an error;
they are never misread as float data. Malformed, truncated or foreign files
return an error message instead of panicking.

### Reading and writing files

- **Read:** the **File** SOP (and drag-and-drop import) accepts `.vdb`; each
  float grid becomes a `Geometry::vdbs` entry on the result and the first grid
  supplies the preview. The active box corners give bounds, pick and frame.
- **Write:** **File → Export VDB…** (and the same entry in the viewport menu)
  evaluates the display node and writes every VDB grid of the result to a
  `.vdb` file; the browser build downloads the same bytes. A result with no
  VDB grid reports "the display operator has no VDB volume".
- `vdb_io::write_bytes`, `read_bytes` and `read_file` are pure functions so the
  desktop and wasm builds share one codec; `save_file` and `load_file` are the
  desktop disk wrappers.

## Viewport, browser and still render

`Geometry::display_proxy` returns the VDB preview: the zero iso-surface of a
level set (half-peak iso-surface of a fog volume) meshed with the same marching
tetrahedra as Convert VDB, plus three orthogonal slice planes through the
active bounding box. Slice cells are coloured by the field: fog uses a deep
blue to white density ramp, level sets use a blue (inside) to white (surface)
to amber (outside) ramp over the narrow band. The Scene View, the browser
canvas and the CPU still renderer (and so the docs shots and `--render`) all
draw the same preview; `vdb_preview = "slices"` is recorded on the proxy.
A geometry with a VDB payload is routed through the preview in both
`src/viewport.rs` and `src/render.rs`.

The `vdb-volume` docs scene (torus → VDB from Polygons level set → VDB Smooth)
is reachable at `?pane=vdb-volume` in the browser build and has desktop shots
at 1440×900 and 1280×800 in dark and light and browser shots at
`docs/shots/vdb-volume/`.

## VEX

Two volume functions read VDB grids (they keep working on dense `VolumeData`
volumes too):

- `volumesample(name, position)` returns the field value at a world position.
  A VDB grid named `name` wins when it exists; an empty name picks the first
  grid. Returns 0 when no volume or grid matches.
- `volumegradient(name, position)` returns the `vector` gradient at a world
  position: the analytic central difference over the voxel size for VDB
  grids, and the same finite difference for dense volumes.

## Tests and checks

- `vdb::tests` (15 tests): sparse narrow-band level sets, fog tiles,
  VDB from Polygons for meshes and points, error paths, Combine CSG and fog
  arithmetic, Smooth, Resample, Activate (interior flood fill and box),
  watertight polygonisation, fog iso-surface and Convert VDB round trips,
  preview slices and colours, serialisation of the sparse grid.
- `vdb_io::tests` (13 tests): header bytes and metadata names, level set and
  fog round trips, multiple/duplicate grid names, tiles and root tiles round
  trip, empty and malformed input, a hand-built single-tile spec fixture, a
  hand-built active-mask-compressed leaf fixture, zlib/Blosc compressed round
  trips, LZ4 and half-float helpers, File SOP import of a `.vdb` file, all six
  nodes through the node table, and a real file write/read on desktop.
- `app::tests::vdb_volume_docs_scene_builds_a_smoothed_level_set_with_slice_preview`
  evaluates the docs scene, checks the preview, runs VEX `volumesample` and
  `volumegradient` on the grid, and writes/reads the scene grid as `.vdb`.

## Limits

- Grids are single-precision float only (`Tree_float_5_4_3`); vector, point
  data, integer, double output and mask grids are read (double) or skipped,
  never written.
- Stream writes uncompressed `.vdb` files (compression 0). It reads zlib,
  active-mask and Blosc files, but writes no compressed or half-float files.
- Transforms are treated as axis-aligned scale and translation; rotation or
  shear in a foreign `AffineMap` is reduced to row lengths plus the origin
  row, and frustum transforms are refused.
- Instanced grids (a grid sharing another grid's tree) are skipped, not
  expanded.
- One grid is built per node; named multi-grid files are written when several
  grids are merged, but the nodes always operate on one grid at a time.
- Level sets are built by brute-force triangle distance plus ray parity, not a
  signed-distance accelerator or FMM, so large meshes with small voxels are
  slow and capped at 4,000,000 voxels per grid.
- Fog polygonisation meshes the density iso-surface; there is no volume
  renderer/raymarcher for VDB grids and no OpenVDB filter, topology, level-set
  rebuild, scatter, advection or particle sampling beyond Activate.
- The preview slices are drawn at voxel resolution (one quad per slice cell)
  and only the first grid of a geometry is previewed.
- There is no CLI or MCP entry point for the VDB nodes; they are available in
  the graph, the docs scene and the VEX/File/Export surfaces.
