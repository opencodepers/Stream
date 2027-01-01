# Hair and fur grooming

Stream grooms hair as curve geometry on the SOP graph. On top of the existing
Hair Guides node and the Fur CVEX shading path, batch 16 adds a guide grower,
six grooming SOPs, an interpolation SOP, a groom cache and shaded strand
rendering in the desktop viewport, the browser view and the still renderer.
`src/groom.rs` holds the data model, the nodes, the cache codec and the ribbon
display proxy.

## The hair object

A hair object is point geometry with no polygons, grouped into strands by the
`curveid` and `curveu` float attributes (0 at the root, 1 at the tip), the same
layout Fur CVEX reads. Hair Grow and Hair Interpolation add these columns:

| Attribute | Type | Meaning |
| --- | --- | --- |
| `curveid` | float per point | Strand id, from 0 upward. |
| `curveu` | float per point | Position along the strand, 0 at the root, 1 at the tip. |
| `width` | float per point | Strand width in world units. |
| `rootuv` | vector per point | UV coordinate of the root on the source surface, stored as `(u, v, 0)`. |
| `guide` | float per point | 1 on a guide, 0 on an interpolated strand. |
| `hair` | float per point | 1 on hair points, 0 on other geometry. A surface merged under the hair fills this column with 0, so the groom nodes and the ribbon proxy skip the surface points. |
| `uv` | vector per point | Texture coordinate along the strand: `(root u, curveu, 0)`. |

The detail attributes `hair_guides`, `hair_strands`, `hair_interpolated` and
`hair_segments` record the counts and the segment count; Hair Grow also writes
`hair_length` (mean guide length) and `surface_area` (the sampled input area).

Grow is deterministic for a given input and Seed, so the desktop build and the
browser build produce the same points.

## Nodes

All groom nodes accept an optional float mask attribute (`Mask`, default
`mask`, read at the guide root and clamped to 0 to 1) and a point group
(`Group`, empty means every guide; a guide is affected when any of its points
is in the group). Roots stay on the surface for every node except Hair Width.
Input without hair attributes reports a cook error and returns empty geometry.

### Hair Grow (`NodeKind::HairGrow`, generator, 1 input)

Grows guide curves from an input polygon surface by area-weighted random
sampling, or from a point cloud (one guide per point) or an empty input with a
default grid. Parameters: Density (guides per unit surface area), Segments
(2 to 64), Length, Length variance, Width, Tip width, Lift (along the surface
normal), Droop (downward bend toward the tip) and Seed. Each guide is bowed
along a random lateral direction and gets a root UV interpolated from the
surface `uv` column, or from the sampled triangle coordinates when the surface
has no UVs.

### Hair Comb (`NodeKind::HairComb`, modifier)

Bends every selected guide toward Direction with Strength (tip bend in
degrees, 0 to 180) and Falloff (root-to-tip ramp exponent). Each station
rotates the remaining tail about the previous station, so segment lengths are
kept and the root does not move.

### Hair Brush (`NodeKind::HairBrush`, modifier)

Three brush modes inside a sphere: Push moves points away from Center, Pull
moves them toward Center, Smooth moves them toward the average of their
neighbours. Radius, Strength, Falloff and Center control the ball; points
outside the radius and the roots are untouched.

### Hair Clump (`NodeKind::HairClump`, modifier)

Pulls guide tips toward one of Clumps clump centres spread over the roots by
farthest point sampling. Strength is the tip pull (0 to 1), Falloff is the
root-to-tip ramp exponent and Shape blends the target from a straight cone (0,
pointed tufts) to the clump guide's own curve (1, rounded tufts).

### Hair Frizz (`NodeKind::HairFrizz`, modifier)

Adds coherent seeded noise along each selected guide, growing from zero at the
root to Amplitude at the tip, with Frequency and Seed. The noise is smooth
along the strand so the frizz reads as waves, not jitter.

### Hair Width (`NodeKind::HairWidth`, modifier)

Sets the `width` attribute from Width at the root to Tip width at the tip,
scaled by the mask and group. Widths are clamped to 0.0001 to 0.5, so ribbons
never degenerate.

### Hair Interpolation (`NodeKind::HairInterpolation`, modifier)

Keeps the input guides and adds strands until Hair count is reached (up to
50,000). Each new strand gets a root UV jittered around a randomly chosen
guide root in UV space, within about one guide spacing, and its points are the
inverse-distance weighted average of its nearest 4 guides in UV space (masked
guides are skipped, with a plain inverse-distance fallback when all are
masked). Guides and interpolated strands share one layout of Segments
stations. The result is deterministic for a seed.

### Hair Cache (`NodeKind::HairCache`, modifier)

Mode Save encodes the input hair (guides and interpolated strands) to File and
passes the hair through with the path recorded in the `groom_cache` detail
string. Mode Load reads File with no input required and returns the cached
curve geometry. See [Groom cache](#groom-cache).

## Rendering

`groom::ribbon_geometry` expands every hair strand into a triangle strip two
vertices wide: the width at each station comes from the `width` attribute and
each ribbon lies across the strand along its normal. The proxy is used by:

- the desktop viewport (`src/viewport.rs`, `MeshPrep`),
- the browser view through the same viewport code in the wasm build,
- the CPU material preview and still renderer (`src/matrender.rs`),
- the headless `--render` path (`src/render.rs`).

When the input has polygons too (a surface merged with hair), the polygons are
kept and the ribbons are appended. Fur CVEX shades the ribbons through the
existing fur shader path: the docs scene's `fur_shader` writes a warm
root-to-tip gradient into `@Cd` and `@fur_tip`, and that colour travels onto
the ribbon vertices. Hair Width changes the ribbon width directly.

## Groom cache

The cache is one binary file per groom. All numbers are little-endian.

| Field | Type | Notes |
| --- | --- | --- |
| magic | 8 bytes | `STRGROM1` |
| version | u32 | 1; other versions are rejected with the supported version in the message |
| point count | u32 | Up to 5,000,000 |
| positions, normals, colors | 3 x Vec3 x count | f32 triples |
| pscale | f32 x count | |
| float attributes | u32 count, then name (u16 length + UTF-8), u32 column length, f32 values | curveid, curveu, width, guide, hair, ... |
| vector attributes | same layout with Vec3 values | rootuv, uv |
| string attributes | same layout with length-prefixed UTF-8 values | |
| point groups | u32 count, then name, u32 member count, u32 indices | |
| detail float attributes | same layout as float columns | hair_guides, hair_strands, ... |
| detail string attributes | same layout as string columns | |
| checksum | u32 | FNV-1a over every preceding byte |

Errors are specific: `truncated` for a short file, `bad magic` for another
file type, `checksum mismatch` for a flipped byte or a truncated tail,
`unsupported version` for another version and `trailing bytes` for extra data.
Selection, point counts and column lengths are bounds-checked before memory
is reserved.

On the desktop the cache is a normal file written with `std::fs`. The browser
build has no writable file system, so Save stores the bytes in an in-memory
session store keyed by the file name and Load reads them back in the same
session; a missing name reports that the cache lives in memory.

### Scene reload

A scene stores the Hair Cache node in Load mode with its File parameter in the
scene JSON. Reopening the scene cooks that node and restores the cached guides
and strands (curves, width, root UV, guide flags, groups and detail counts)
without the groom nodes above it. If the cache file is missing or corrupt the
node reports the error and returns empty geometry. The cache is a geometry
snapshot: it does not re-run the groom nodes or follow an animated source
surface.

## Browser and desktop

The groom nodes, the cache codec, the ribbon proxy and the docs scene run in
the desktop build and the wasm build from the same code (`src/groom.rs`). The
graph keeps curves; only the display proxy adds triangles, so the scene
evaluates to the same points in both builds. The docs scene `hair-groom` opens
with `?pane=hair-groom` in the browser.

## Docs scene

`hair-groom` grows guides from a sphere (Density 260, 10 segments, length
0.42), combs them, clumps into 26 tufts, adds frizz, tapers the width,
interpolates to 4,200 strands from the root UV and shades them with Fur CVEX.
The Scene View shows a fur ball of warm golden strands. Shots are in
`docs/shots/hair-groom/` (desktop dark and light at 1440x900 and 1280x800, plus
browser dark at both sizes).

## Tests

`groom::tests` in `src/groom.rs` (14 tests): guide growth, width, root UV and
surface roots; point-input growth and cook errors; comb length and direction;
comb mask and group; brush push, pull and smooth; clump centre pull and shape;
seeded frizz; width taper, mask, group and clamped values; interpolation count,
root UV coverage, determinism, mask and non-hair errors; ribbon geometry and
ribbon append on a merged surface; cache round trip of guide and strand
attributes; malformed, truncated, corrupt and wrong-version caches; the Hair
Cache node save, scene reopen and missing/corrupt file errors. The docs scene
has its own test in `src/app.rs`
(`hair_groom_docs_scene_grooms_interpolates_and_renders_shaded_strands`),
which checks strand counts, guide flags, tapered width, root UV range,
determinism, fur shader colours on the ribbons and a headless render of shaded
strands.

## Limits

- Grooming is procedural and static: there is no hair dynamics or simulation
  and no skinning of guides to a deforming surface.
- Guide count is capped at 20,000 in Hair Grow and the hair count at 50,000 in
  Hair Interpolation; curves keep the Fur CVEX `curveid`/`curveu` layout.
- The cache stores one hair object per file (points, attributes, point groups
  and detail attributes). It does not store node graphs or recook grooms, and
  the browser store lasts only for the session.
- Ribbons are flat two-vertex strips shaded with the strand normal; there is
  no per-strand cylindrical shading, transparency or level of detail.
- Clumping uses farthest-point clump centres and interpolation blends the
  nearest 4 guides in root UV space; there is no surface-distance weighting,
  guide collision, parting or frizz curling along the strand beyond Perlin
  noise.
- Hair skinning, guide deformation with a rig and hair dynamics remain open in
  `docs/ROADMAP.md`.
