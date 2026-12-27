# Houdini `.bgeo` and gzip `.bgeo.sc`

Stream reads and writes Houdini's binary JSON geometry format (`.bgeo`,
Houdini 13 and later) for polygon geometry. A `.bgeo.sc` file in Stream is the
same tree inside a standard gzip stream (RFC 1952). This follows the project's
documented `.sc` convention: **Houdini 13+ itself compresses `.bgeo.sc` with
Blosc (`scf1`)**, not gzip, so write plain `.bgeo` when the file must open
directly in Houdini, or gunzip a Stream `.bgeo.sc` to `.bgeo` first.

Houdini is not installed on the build machine. The writer and reader were
verified against the documented binary JSON layout and each other with
Stream's own parser (`src/bgeo.rs`, `tests/bgeo.rs`); the files were **not**
opened in Houdini itself. What that leaves unchecked is noted at the end.

## Where it works

| Entry point | Behaviour |
| --- | --- |
| File SOP | `File` path ending in `.bgeo` or `.bgeo.sc`; the status line reports missing/broken files |
| File → Import Model / Ctrl+I / drag-and-drop | `.bgeo` and `.bgeo.sc` are accepted beside OBJ, STL, glTF, FBX and USDA |
| Browser File → Import Model | The picker reads the file as bytes and stores an inline `data:` reference with the file name; the same File SOP importer decodes it (`.bgeo.sc` must be gzip) |
| File → Export BGEO… / browser download | Writes the display geometry; the output name ending in `.bgeo.sc` selects gzip |
| CLI | `stream export scene.json --bgeo out.bgeo` or `--bgeo out.bgeo.sc` |
| MCP | `stream_export` with `format` `bgeo` (or `bgeo.sc`); a `.sc` path or format selects gzip |

## Layout and sizes

The plain file is one binary JSON tree:

- Magic: `7f 4e 53 4a 62` (`0x7f` then `NSJb`, little-endian). The reader also
  accepts big-endian `bJSN`.
- Root flat key/value list: `fileversion` (`"16.5.268"` written by Stream),
  `hasindex` (`false`), `pointcount`, `vertexcount`, `primitivecount`,
  `topology`, `attributes`, `primitives`, and optional `pointgroups` and
  `primitivegroups`.
- `topology.pointref.indices` holds one point number per polygon corner, in
  polygon order. `vertexcount` equals the sum of all polygon corner counts.
- `primitives` is one `Polygon_run` primitive with `startvertex` 0,
  `nprimitives` equal to the polygon count, and `nvertices_rle` as pairs
  `(corners, how many polygons have that corner count)`. A quad followed by a
  triangle writes `[4, 1, 3, 1]`. Vertex numbers are consecutive: polygon `i`
  uses the next `corners` vertex numbers, and each maps through
  `topology.pointref.indices` to its point.
- `pointcount` is the number of positions; `primitivecount` is the number of
  logical polygons (not render triangles).
- Keys and repeated strings are defined once as tokens (`0x2b`, id, text,
  then `0x26`, id), and repeated numbers in threes or more become uniform
  arrays (`0x40`, element type, count, packed values). Lengths below `0xf1`
  are one byte; `0xf2`, `0xf4` and `0xf8` prefix 2, 4 and 8 byte lengths.

`.bgeo.sc` adds a 10-byte gzip header (`1f 8b 08 ...`), the raw DEFLATE stream
of the plain tree, and an 8-byte trailer with the CRC32 and uncompressed byte
length (ISIZE). The writer uses DEFLATE level 6. The test parser checks that
the header counts equal the geometry counts, the RLE runs sum to the polygon
corner counts, and the gzip trailer size and CRC match the plain tree.

The reader also accepts textured Houdini `.bgeo` details where positions are
paged (`rawpagedata` with `pagesize`, `packing` and `constantpageflags`), and
reads `Poly` and `Poly`-run primitives beside `Polygon_run`.

## Attribute mapping

Stream stores attributes on points, render-triangle corners, primitives and the
detail. The bgeo scopes map as follows:

| Stream | bgeo scope | bgeo type |
| --- | --- | --- |
| `positions` | point `P` | numeric, size 3, `fpreal32` |
| `normals` (when any is non-zero) | point `N` | numeric, size 3, `fpreal32` |
| `colors` (when not all white) | point `Cd` | numeric, size 3, `fpreal32`, colour option |
| `pscale` (when not all 1) | point `pscale` | numeric, size 1, `fpreal32` |
| `attributes.floats` | point | numeric, size 1, `fpreal32` |
| `attributes.ints` | point | numeric, size 1, `int32` |
| `attributes.vectors` | point | numeric, size 3, `fpreal32` |
| `attributes.strings` | point | string table with int32 indices |
| `vertex_attributes` | vertex | same types, one value per polygon corner |
| `prim_attributes` | primitive | same types, one value per logical polygon |
| `detail_attributes` | detail | same types, one value |
| `groups.points` | `pointgroups` | unordered `i8` membership flags |
| `prim_groups` | `primitivegroups` | unordered `i8` membership flags |

Byte-based naming is preserved: a vector attribute named `Cd` on vertex or
primitive scope is written as a colour (`size 3`, colour option); point `Cd`
maps to Stream's built-in `colors`. Other numeric vectors, including `v`, keep
their values and become size-3 float attributes. `P`, `N`, `Cd` and `pscale`
are reserved on the point scope so they are not written twice.

Vertex attributes need one translation: Stream stores them per render-triangle
corner, while Houdini stores them per polygon corner. Logical vertex helpers in
`src/geometry.rs` map between the two. The writer takes the logical corner
value (the first render corner for that polygon corner), and the reader
expands each polygon corner back to every render corner that uses it. For a
pure triangle mesh this is lossless; for a quad or n-gon, two Stream render
corners that share the same polygon corner necessarily receive the same value
after a bgeo round trip.

Primitive attributes are written one per logical polygon. When Stream's column
length already equals the logical primitive count it is indexed by polygon;
otherwise the writer uses the primitive's first render triangle (or placeholder
row). The reader stores primitive attributes with one row per logical polygon.

Attribute arrays, vector arrays, dictionaries and string arrays are not
written; unsupported attribute sizes and array/dictionary kinds are skipped on
read. Vertex and edge groups are not written either.

## Polygons and triangulation

Stream renders triangles while keeping the logical polygon rings in its
topology sidecar, so a quad stays a quad through `.bgeo`. On read, every
polygon becomes one logical primitive with its point ring; its render
triangles are a fan from the first corner. The same fan rule applies to
Stream's native polygons, so convex polygons and all triangles are exact, while
a concave n-gon can shade differently from a proper triangulation.

The writer accepts polygon topology (`TopologyPrim.kind == "polygon"`) or a
plain triangle mesh (each triangle becomes a three-corner polygon). It refuses
curves, polylines, points, volumes and packed primitives with a clear message
instead of silently writing something else. The reader supports closed
polygons in `Polygon_run`, `Poly` and `Poly` runs. Open polygons (curves),
`PolySoup`, packed primitives, volumes and other primitive types return an
explicit unsupported-type error. Classic `PGEOMETRY` / `Bgeo` files (Houdini 12
and older) are detected and refused with a message saying to re-save in
Houdini 13 or later. A `.bgeo.sc` without the gzip magic is refused.

Limits: 2,000,000 points, 16,000,000 polygon corners and 4,000,000
primitives. Compressed input inflates to at most 512 MB, and browser inline
models have the same 512 MB limit as file imports.

## Round-trip proof

`tests/bgeo.rs` and the unit tests in `src/bgeo.rs` cover:

- `round_trip_preserves_mixed_polygons_attributes_and_groups`: a quad plus a
  triangle with point `P`, `N`, `Cd`, `pscale`, float/int/vector/string
  attributes, vertex float/int/vector attributes, primitive float/int/vector
  attributes, detail float/int/vector/string attributes, a point group and a
  primitive group, written and read back as both `.bgeo` and gzip `.bgeo.sc`
  with identical counts and values.
- `header_and_sizes_match_the_documented_layout`: parses the tree directly and
  checks `fileversion`, `pointcount`, `vertexcount`, `primitivecount`, the
  pointref indices, the `(corners, repeat)` RLE run, attribute entry counts and
  the gzip CRC32/ISIZE trailer.
- `reads_houdini_paged_point_positions`: decodes a minimal Houdini-style paged
  `P` attribute with `packing` `[3, 1]` and constant `w` flags.
- `rejects_broken_headers_gzip_and_classic_files`: classic headers, wrong
  magic, truncation, missing gzip on `.sc`, bad CRC and non-bgeo data return
  errors. The integration test also checks that a File SOP rejects a non-gzip
  `.bgeo.sc`.
- CLI export of a Box (six quads) to `.bgeo` and `.bgeo.sc`, header magic
  checks, File SOP import of plain, compressed and inline browser-style
  references (all cook back to 24 points and 6 quads), and MCP `stream_export`
  for both containers.

## Screenshots

`docs/shots/bgeo/scene.bgeo` (and its gzip twin `scene.bgeo.sc`) is a
13-point, 7-primitive mesh with six quads and one triangle, point attributes
`density`, `id`, `v`, `tag`, primitive attributes `area`, `prim_id`, `material`,
vertex attributes `weight`, `vid`, `vdir`, `corner_tag`, detail attribute
`author`, point group `top` and primitive group `tiles`. The real app imports it
through the File SOP; the node shows the path and the spreadsheet lists its
points.

![BGEO import at 1440x900](shots/bgeo/bgeo-1440x900.png)

![BGEO import at 1280x800](shots/bgeo/bgeo-1280x800.png)

## Not checked against Houdini

Because Houdini is not on this machine:

- Files written by Stream were not opened in Houdini's File SOP, nor exported
  from Houdini and compared byte for byte. The tree layout, tokens, `Polygon_run`
  fields and attribute definitions follow the documented binary JSON schema
  and the reader accepts both plain tuples and paged data, but Houdini's reader
  has not confirmed the writer's exact token/attribute spelling.
- Stream's gzip `.bgeo.sc` will not be read as `.bgeo.sc` by Houdini 13+, which
  expects Blosc (`scf1`) in that container. Rename/gunzip to `.bgeo` or export
  `.bgeo` for Houdini.
- Houdini's own `.bgeo.sc`, `.bgeo.lzma`, classic `.bgeo`/`.geo` and
  `PolySoup`/volume/packed primitives were not tested; Stream refuses them
  with clear errors (except plain binary JSON polygon files, which it reads).
