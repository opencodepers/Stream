# Point clouds and spatial queries

Stream has a first-class point cloud type: points with a position, an optional
colour (`Cd`), an optional normal (`N`), an optional point size (`pscale`) and
any number of named attribute columns, with no polygon topology. Six SOPs
build, scatter, filter, merge, convert and sample point clouds; `.ply` and `.pcf`
files read and write them; a k-d tree answers nearest, K-nearest, radius,
neighbour-count and average-position queries from VEX, Python/HOM and the
Attribute from Point Cloud SOP; and both the viewport and the headless renderer
draw the points with their size and colour.

Source: `src/pointcloud.rs` (type, codecs, spatial index, SOPs, tests),
`src/vex/pointcloud.rs` (VEX functions), `src/hou.py` and `src/python.rs`
(HOM methods), `src/viewport.rs` (point glyphs). Docs scene: `point-cloud`
(`?pane=point-cloud`). Shots: `docs/shots/point-cloud/`.

## The PointCloud type

```rust
pub struct PointCloud {
    pub positions: Vec<Vec3>,      // one per point
    pub colors: Vec<Vec3>,         // Cd, optional
    pub normals: Vec<Vec3>,        // N, optional
    pub pscale: Vec<f32>,          // point size (radius in world units), optional
    pub attributes: Attributes,    // float, vector, int, string, array, dict columns
}
```

- Every column that is present has exactly `positions.len()` rows; a column
  with zero rows is allowed for an empty cloud.
- `size_at(i)` returns the float `psize` column when it exists, otherwise
  `pscale`, otherwise `0.05`. `color_at(i)` returns `Cd`, otherwise a soft
  light blue.
- `validate()` rejects more than `MAX_CLOUD_POINTS` (1,000,000) points, a
  non-finite position, and any column whose row count differs from the point
  count.
- `from_geometry` / `to_geometry` convert between a `Geometry` and a cloud.
  Point-cloud geometry has empty indices, the cloud stored in
  `Geometry::pointcloud`, and the same positions, colours, sizes and columns in
  the ordinary geometry streams, so it composes with the SOP library and the
  spreadsheet. `keep_indices` filters every column together; `merge` unions the
  columns of several clouds (missing values default to zero or the empty
  string).
- `Geometry::pointcloud` is serialised with the scene, so a saved `.hiplc`
  keeps its clouds.

## SOPs

Every node stores its result as a `pointcloud` payload in the cooked geometry
and writes readback detail attributes (all floats unless noted).

| Node | Inputs | Parameters | Output |
| --- | --- | --- | --- |
| **Point Cloud** | 0 or 1 | Count (1 to 1,000,000), Shape (Sphere, Box, Grid), Radius, Seed, Point size, Colour (Uniform, Height, Random) | With no input, Count seeded coloured points filled into the shape. With an input, the input's points, colours, sizes and columns as a cloud, thinned to Count points by Seed. Detail: `pc_points`, `pc_generated`, and the string `pc_shape`. |
| **Point Cloud Scatter** | 1 | Count (1 to 500,000), Seed, Point size, Colour (Input, Height, Random) | Count points scattered over the input triangles with area-weighted, seeded positions, interpolated normals and colours. Detail: `pc_points`, `pc_surface_area`. Reports an error when the surface has no polygons or zero area. |
| **Point Cloud Filter** | 1 | Density (0 to 1), Radius, Min neighbours, Max neighbours, Seed | Keeps a seeded uniform fraction (Density) of the points, then keeps only points whose neighbour count within Radius lies between Min neighbours and Max neighbours (0 turns a bound off). Detail: `pc_input_points`, `pc_kept_points`, `pc_removed_points`, `pc_radius`, `pc_density`. |
| **Point Cloud Merge** | 2 to 8 (Inputs) | Inputs (2 to 8) | One cloud with the union of every connected input's points and columns. Detail: `pc_merged_points`, `pc_inputs`. Reports an error when no input is connected. |
| **Point Cloud to Points** | 1 | Add ID (on/off) | The same points with no cloud payload; Add ID writes a 0-based `id` integer column. Clouds of up to 20,000 points also get one `point` topology primitive per point. Detail: `pc_points`. |
| **Attribute from Point Cloud** | 2 (target, source cloud) | Attributes (comma or space separated names, `*` or empty for every column), Transfer (Nearest, Weighted Average), Radius, Falloff, Max points (1 to 256) | A copy of the target with the chosen columns written from the source cloud by proximity. Detail: `afpc_target_points`, `afpc_source_points`, `afpc_written` (target rows that received a sample), `afpc_attributes`. Reports an error when either input is missing or when a requested attribute does not exist on the source. |

The node types are `Point Cloud` (`pointcloud`), `Point Cloud Scatter`
(`pointcloudscatter`), `Point Cloud Filter` (`pointcloudfilter`), `Point Cloud
Merge` (`pointcloudmerge`), `Point Cloud to Points` (`pointcloudtopoints`) and
`Attribute from Point Cloud` (`attribfrompointcloud`).

## Attribute transfer by proximity

`Attribute from Point Cloud` plans one proximity sample per target point, then
applies it to every chosen column:

- **Nearest** copies the value from the single closest source point, with no
  radius limit.
- **Weighted Average** takes every source point within Radius (nearest first,
  up to Max points). A point at distance `d` gets the weight
  `(1 - d / Radius) ^ Falloff`. The result is the weighted mean of the
  non-missing samples. When no source point lies within Radius, or every
  weight rounds to zero, the sample falls back to the single nearest point so
  the target is not left with a hole.
- Columns transfer with their type: `Cd` (colour), `N` (normal, renormalised),
  `pscale` (size), float, vector, int and string columns. Array and dictionary
  columns are not transferred.
- The cloud payload of a target that is itself a point cloud is rebuilt after
  the transfer, so downstream point-cloud nodes see the new colours and
  columns.

## Spatial query API

`SpatialIndex::build(&positions)` builds a balanced k-d tree (median split,
cycling X, Y, Z axes). It is a pure function shared by the desktop and wasm
builds. Queries take the positions slice the tree was built from:

| Method | Returns |
| --- | --- |
| `nearest(positions, target)` | `Option<(index, distance)>` for the closest point |
| `k_nearest(positions, target, k)` | Up to `k` points sorted nearest first |
| `radius(positions, target, radius)` | Every point within `radius`, sorted nearest first |
| `count_within(positions, target, radius)` | Number of points within `radius` |
| `average_position(positions, target, radius)` | Mean position of the points within `radius`, or `None` |

Ties are broken by point index, so every query is deterministic. Tests build
the index over 1,000,000 points and check nearest, K-nearest, radius, count and
average queries on that cloud.

### VEX

The VEX functions follow Houdini's names. Input 0 is the geometry the VEX
program runs on; `"P"` is the built-in position attribute. Found point lists
are sorted nearest first and tie-broken by point number.

| Call | Result |
| --- | --- |
| `int[] pcfind(int input, string P, vector pos, float radius, int maxpoints)` | Point numbers within `radius` of `pos`; `maxpoints` 0 means every point in the radius. |
| `int[] nearpoints(int input, string P, vector pos, int maxpoints, float radius)` | Up to `maxpoints` nearest points; with `radius` (fifth argument) only points within it, without it the nearest points at any distance. |
| `int[] pcfind_radius(int input, string P, string radius_attr, vector pos, float radius_scale, int maxpoints)` | Points whose distance to `pos` is at most `radius_attr[i] * radius_scale` (for example `"pscale"` or a float column), nearest first. |
| `int pcopen(int input, string P, vector pos, float radius, int maxpoints)` | Opens a query and returns a handle. |
| `int pcnumfound(int handle)` | Number of points the handle found. |
| `pcimport(int handle, string attribute, int index)` | Value of `attribute` at the `index`-th found point (nearest first). `P`, `Cd`, `N`, `pscale`, `point.number`, `point.distance` and every float, int, vector or string point column are supported; the value type follows the column. `pcimportbyidx` is an alias. |
| `int pcclose(int handle)` | Releases the handle; returns 1 when it existed. |

The k-d tree used by these calls is cached per thread for the current input
buffer (keyed by buffer address, length and a position fingerprint), so a
query inside a loop over the points builds the index once. Bad handles, bad
indices, missing attributes, a non-positive radius, a non-`P` position name and
inputs other than 0 return a clear VEX error. At most 64 handles stay open at
once; opening another drops the oldest.

### Python / HOM

`hou.Geometry` (desktop `hython` and Python SOPs) has matching query methods.
The browser has no CPython, so HOM is desktop only.

| Method | Returns |
| --- | --- |
| `geo.nearestPoint(position)` | Point number of the closest point, or -1 for an empty geometry |
| `geo.nearestPoints(position, max_points=1, radius=None)` | Up to `max_points` point numbers nearest first; with `radius`, limited to that distance |
| `geo.pointsInRadius(position, radius)` | Point numbers within `radius`, nearest first |
| `geo.neighbourCount(position, radius)` | Number of points within `radius` (alias `neighborCount`) |
| `geo.averagePosition(position, radius)` | `hou.Vector3` mean position of the points within `radius`, or `None` |

The methods call the Rust `_hom_pc_query` bridge, which parses the geometry's
positions, builds the same `SpatialIndex` and answers the query. A position
with fewer than three numbers raises `hou.OperationError`.

## File formats

### `.ply`

Read: ascii, binary little-endian and binary big-endian. The `vertex` element
supplies the points; `x`, `y`, `z` are required, `nx`/`ny`/`nz` become `N`,
`red`/`green`/`blue` (8-bit) become `Cd`, `pscale` becomes the point size and
`name_x`/`name_y`/`name_z` triples become one vector column. Face and edge
elements (including mesh PLY files) are skipped. List properties on the vertex
element are rejected with a clear error.

Write: ascii or binary little-endian. Positions `x`/`y`/`z`, then `N`, `Cd`
(8-bit RGB), `pscale`, every float and int column and every other vector column
as `name_x`/`name_y`/`name_z`. String, array and dictionary columns have no
PLY representation and are not written. Files pass `validate()` first.

The file importer loads `.ply` point clouds with no triangles, and the scene
exporter writes them: `stream export scene.json --ply out.ply`, or the MCP
`stream_export` tool with `format` `ply`.

### `.pcf` (Stream point cloud)

A documented little-endian binary format:

```
"SPCF" magic (4 bytes)
u32 version (1)
u32 point count
u32 column count
per column: u16 name length, UTF-8 name, u8 kind (0 float, 1 vector, 2 int, 3 string)
data: positions (f32 x, y, z per point), then each column in order:
      floats (f32), vectors (f32 x, y, z), ints (i32), strings (u32 length + UTF-8)
```

Columns are written as `Cd` (vector, when present), `N` (vector, when
present), `pscale` (float, when present), then float, vector, int and string
attribute columns in name order. Array and dictionary columns are not stored
(use a scene or `.bgeo` file to keep those). `read_pcf` rejects a short file, a
bad magic, an unknown version, a truncated payload and a wild point count with
readable errors and without allocating for the declared count. `stream export
scene.json --pcf out.pcf` and MCP `stream_export` with `format` `pcf` write it.

## Viewport and render

- The Scene View, desktop and browser, turns the `pointcloud` payload into one
  small coloured octahedron per point: the radius is the point's size (`psize`
  column, else `pscale`) and the vertex colour is `Cd`. Up to 60,000 points are
  drawn; larger clouds are sampled evenly with a stride so the preview stays
  responsive (256,000 triangles at the cap). Plain point-only geometry without a
  cloud payload keeps the existing grey cross markers.
- The CPU still renderer (`stream --render` and the `--ui-shot` docs screenshots)
  draws the same lit octahedra with the same radii, normals, colours and
  60,000-point stride, so the desktop docs shot and the browser Scene View show
  the same cloud. Plain point-only geometry without a cloud payload keeps its
  camera-facing coloured quads.
- The docs scene `point-cloud` shows a 700-point scatter over a sphere coloured
  by attribute transfer from a 200-point random-coloured core cloud, merged
  together; the selected Attribute from Point Cloud node shows Attributes `Cd`,
  Transfer Weighted Average, Radius 0.45, Falloff 1.5 and Max points 12.
  Browser: `?pane=point-cloud`.

## CLI and MCP

- `stream export <scene.json> --ply <out.ply>` and `--pcf <out.pcf>` export the
  display node's geometry as a point cloud (existing `--obj`, `--usda`,
  `--gltf`, `--bgeo` export flags are unchanged).
- The MCP `stream_export` tool accepts `ply` and `pcf` as `format`.
- `.ply` and `.pcf` files load through the File SOP and the importer by
  extension or by magic bytes.

## Tests

- `pointcloud::tests::point_cloud_columns_validate_filter_and_merge`
- `pointcloud::tests::spatial_queries_return_nearest_k_radius_count_and_average`
- `pointcloud::tests::spatial_index_handles_one_million_points` (1,000,000 points)
- `pointcloud::tests::ply_ascii_and_binary_round_trip_keep_every_column`
- `pointcloud::tests::ply_reads_a_standard_ascii_file_and_rejects_broken_ones`
- `pointcloud::tests::pcf_round_trip_keeps_columns_and_rejects_broken_files`
- `pointcloud::tests::point_cloud_nodes_generate_scatter_filter_merge_and_convert`
- `pointcloud::tests::attribute_from_point_cloud_transfers_nearest_and_weighted_values`
- `pointcloud::tests::vex_point_cloud_queries_find_points_and_read_attributes`
- `pointcloud::tests::vex_point_cloud_queries_reject_bad_arguments`
- `python::tests::hom_point_cloud_queries_find_points`
- `viewport::tests::point_cloud_payload_builds_coloured_sized_glyph_mesh`
- `app::tests::point_cloud_docs_scene_scatters_transfers_and_merges_points`
- `app::tests::point_cloud_docs_scene_draws_coloured_points_in_the_headless_render`

## Limits

- A point cloud holds at most 1,000,000 points. Point Cloud Scatter scatters
  up to 500,000 points per cook; Point Cloud Filter and Attribute from Point
  Cloud build a k-d tree per cook, so very large clouds take time proportional
  to `n log n`.
- PLY carries no string, array or dictionary columns, and writes `Cd` as 8-bit
  RGB. PCF carries no array or dictionary columns. Neither format stores
  topology, and PLY face elements are skipped on read.
- VEX queries search the current input only, search positions through the
  built-in `"P"` attribute, and return at most the requested `maxpoints` in
  `pcfind`/`nearpoints`/`pcopen`. `pcopen` has no per-point radius (`pcfind_radius`
  covers that) and no streaming cursor; `pcimport` reads one found point at a
  time by index.
- Python/HOM point cloud queries run on the desktop only because the browser
  has no CPython. The browser has every SOP, the VEX functions, the viewport
  glyphs and the docs scene; file import/export through `std::fs` is desktop
  only, while the `.ply`/`.pcf` codecs themselves compile and run on wasm.
- The viewport and the CPU still renderer draw each point as a lit octahedron,
  not a screen-space circle, and stride-sample clouds above 60,000 points. Both
  use the same geometry so desktop and browser agree; only the lighting model
  differs between wgpu and the CPU renderer.
- Attribute transfer runs on the CPU with no surface-proximity or UV-based
  transfer; `Attribute from Point Cloud` has no group filter.
