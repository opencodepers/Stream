# Hair and fur grooming

Stream grooms hair as curve geometry on the SOP graph. On top of the existing
Hair Guides node and the Fur CVEX shading path, batch 16 added a guide grower,
six grooming SOPs, an interpolation SOP, a groom cache and shaded strand
rendering in the desktop viewport, the browser view and the still renderer.
Batch 18 completes the grooming tools: clumping in Hair Grow, move and rotate
modes in Hair Comb, a Hair Noise operator, width and strand density in Hair
Interpolation, Hair Skin to follow a posed Rig capture, and a per-frame groom
cache on desktop disk and in browser storage. `src/groom.rs` holds the data
model, the nodes, the cache codec and the ribbon display proxy.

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
normal), Droop (downward bend toward the tip), Seed, Clump, Clumps and Curve
ID offset. Each guide is bowed along a random lateral direction and gets a root
UV interpolated from the surface `uv` column, or from the sampled triangle
coordinates when the surface has no UVs. Clump (0 to 1) gathers fresh guide
tips into Clumps tufts by farthest-point clump centres while growing, using the
same clump operator as Hair Clump; roots stay on the surface. Curve ID offset
adds to every guide `curveid` so several grooms merged into one display keep
their curves separate.

### Hair Comb (`NodeKind::HairComb`, modifier)

Combs every selected guide with a Direction, Strength, Falloff, Mask and Group
and a Mode: **Bend** (default) bends toward Direction with Strength as the tip
bend in degrees (0 to 180), rotating each station's tail about the previous
station so segment lengths are kept; **Move** offsets the points along
Direction by Distance (0 to 10) at the tip; **Rotate** twists each guide about
its root around the Direction axis by Angle degrees (-360 to 360). Every mode
ramps the effect from zero at the root to the full value at the tip with
Falloff, scales it by the guide mask and group, and leaves the root pinned.

### Hair Brush (`NodeKind::HairBrush`, modifier)

Three brush modes inside a sphere: Push moves points away from Center, Pull
moves them toward Center, Smooth moves them toward the average of their
neighbours. Radius, Strength, Falloff and Center control the ball; the Mask
attribute and Group select the guides, and points outside the radius and the
roots are untouched.

### Hair Clump (`NodeKind::HairClump`, modifier)

Pulls guide tips toward one of Clumps clump centres spread over the roots by
farthest point sampling. Strength is the tip pull (0 to 1), Falloff is the
root-to-tip ramp exponent and Shape blends the target from a straight cone (0,
pointed tufts) to the clump guide's own curve (1, rounded tufts).

### Hair Frizz (`NodeKind::HairFrizz`, modifier)

Adds coherent seeded noise along each selected guide, growing from zero at the
root to Amplitude at the tip, with Frequency and Seed. The noise is smooth
along the strand so the frizz reads as waves, not jitter.

### Hair Noise (`NodeKind::HairNoise`, modifier)

Adds seeded 3D Perlin noise displacement to the selected guides with
Amplitude, Frequency, Strength, Falloff, Seed, Mask and Group. Unlike Hair
Frizz, which gives every guide its own noise island, Hair Noise samples one
world-space noise field plus a small per-guide offset, so neighbouring guides
move together in waves. The root is pinned and the displacement ramps to the
tip with Falloff, scaled by Strength, the mask and the group. It is
deterministic for a Seed, so desktop and browser agree.

### Hair Width (`NodeKind::HairWidth`, modifier)

Sets the `width` attribute from Width at the root to Tip width at the tip,
scaled by the mask and group. Widths are clamped to 0.0001 to 0.5, so ribbons
never degenerate.

### Hair Interpolation (`NodeKind::HairInterpolation`, modifier)

Keeps the input guides and adds strands until Hair count scaled by Strand
density is reached (up to 50,000). Each new strand gets a root UV jittered
around a randomly chosen guide root in UV space, within about one guide
spacing, and its points are the inverse-distance weighted average of its
nearest 4 guides in UV space (masked guides are skipped, with a plain
inverse-distance fallback when all are masked). Guides and interpolated
strands share one layout of Segments stations. Width scale multiplies the
width of every interpolated strand relative to the guide widths; Width and Tip
width (each above zero) override the root and tip width of interpolated
strands so they taper explicitly, while guides keep their own width. Curve ID
offset adds to every output `curveid` so merged grooms stay apart. The result
is deterministic for a seed.

### Hair Skin (`NodeKind::HairSkin`, modifier, 3 inputs)

Skins groomed guides to a Capture from the Rig tools so the fur follows a
posed mesh. Input 1 is hair, input 2 is the captured skin mesh (the Capture
output with `capture_joints`, `capture_weights` and the `capture_skeleton`
rest skeleton) and input 3 is the posed skeleton (the Rig Pose output). For
each guide, its root finds the Skin samples nearest captured skin points in
rest space and blends their skin weights by inverse distance; every point of
the guide is then deformed with linear blend skinning between the rest and
posed world transforms, so roots stay on the posed surface and the strand
shape follows the pose. Group and Mask select the guides, Blend mixes between
the rest guides (0) and full skinning (1). Detail attributes record
`hair_skin_guides`, `hair_skin_moved`, `hair_skin_bones` and `hair_skin_blend`.
Missing hair, capture or pose inputs, a mesh without capture weights and a
non-skeleton input each report a readable cook error.

### Hair Cache (`NodeKind::HairCache`, modifier)

Mode Save encodes the input hair (guides and interpolated strands) and passes
it through with the cache path in the `groom_cache` detail string and frame in
`groom_cache_frame`; Mode Load returns the cached curve geometry. Storage is
**Single file** (one cache per groom) or **Per frame** (one cache per scene
frame, named `<base>.<frame>.groom` with a four-digit frame). Frame is -1 to
follow the current scene frame, or an explicit frame number. See
[Groom cache](#groom-cache).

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

On the desktop the cache is a normal file written with `std::fs`. Per-frame
storage writes one file per frame (`fur.0012.groom`, `fur.0024.groom`) so a
groom cache can hold animated or re-groomed strands frame by frame.

The browser build has no writable file system. Save compresses the cache bytes
with zlib (`zg1:` + lowercase hex) and stores them in browser storage
(`localStorage`, key `stream.groom.v1/<path>`) so the cache survives a page
reload; the same session also keeps a memory copy as a fallback when storage
is full or unavailable. Load reads the memory copy first, then browser storage.
The keys are namespaced away from scene data, so no saved scene or material is
touched.

A per-frame Load that has no cache for its frame reports a clear message such
as `Hair Cache: no cached strands for frame 13 at 'fur.0013.groom': cannot read
'fur.0013.groom': ...` in the Parameters pane and status bar, and returns empty
geometry. A single-file Load keeps its `cannot read` message. Corrupt caches
report the checksum or format cause.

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
evaluates to the same points in both builds. The docs scenes `hair-groom` and
`fur-groom` open with `?pane=hair-groom` and `?pane=fur-groom` in the browser.

## Docs scene

`hair-groom` grows guides from a sphere (Density 260, 10 segments, length
0.42), combs them, clumps into 26 tufts, adds frizz, tapers the width,
interpolates to 4,200 strands from the root UV and shades them with Fur CVEX.
The Scene View shows a fur ball of warm golden strands. Shots are in
`docs/shots/hair-groom/` (desktop dark and light at 1440x900 and 1280x800, plus
browser dark at both sizes).

`fur-groom` lays out four copies of the same furry ball side by side, each with
its own curve id offset: the base groom, the result of Hair Comb (bend), the
result of Hair Brush (push) and the finished groom (comb, Hair Clump with 12
clumps, Hair Frizz, Hair Noise, Hair Interpolation to 2,800 strands with a
tapered width, and Hair Skin following a posed two-joint rig capture). A Merge
joins the four panels and one Fur CVEX shader colours every strand; the Hair
Brush node is selected so its parameters are in view. Shots are in
`docs/shots/fur-groom/` (desktop dark and light at 1440x900 and 1280x800, plus
browser dark at both sizes).

## Tests

`groom::tests` in `src/groom.rs` (22 tests): guide growth, width, root UV and
surface roots; point-input growth and cook errors; comb length and direction;
comb mask and group; comb Move and Rotate modes with mask; grow clumping; brush
push, pull and smooth with mask and group; clump centre pull and shape; seeded
frizz; Hair Noise with seed, strength, mask and group; width taper, mask, group
and clamped values; interpolation count, root UV coverage, determinism, mask
and non-hair errors; interpolation strand density, width scale and explicit
width/tip width; ribbon geometry and ribbon append on a merged surface; cache
round trip of guide and strand attributes; malformed, truncated, corrupt and
wrong-version caches; the Hair Cache node save, scene reopen and missing or
corrupt file errors; per-frame cache write, read, miss message and explicit
frame; browser storage blob round trip and corruption checks; Hair Skin
following a posed capture with mask, blend and readable input errors. The docs
scenes have their own tests in `src/app.rs`:
`hair_groom_docs_scene_grooms_interpolates_and_renders_shaded_strands` checks
strand counts, guide flags, tapered width, root UV range, determinism, fur
shader colours and a headless render; and
`fur_groom_docs_scene_shows_clumps_brush_changes_and_skinned_fur` checks the
four panels, comb and brush movement, clump tip gathering, posed skinning,
shaded ribbons, the headless render, the selected Hair Brush node and a cache
round trip.

## Limits

- Grooming is procedural and static: there is no hair dynamics simulation.
  Hair Skin follows a posed skeleton capture with linear blend skinning but has
  no collision, wind, guide-to-guide simulation or per-strand dynamics, and the
  skin weights come from the nearest captured skin points rather than a
  groom-specific paint map.
- Guide count is capped at 20,000 in Hair Grow and the hair count at 50,000 in
  Hair Interpolation; curves keep the Fur CVEX `curveid`/`curveu` layout.
- The cache stores one hair object per file (points, attributes, point groups
  and detail attributes). It does not store node graphs or recook grooms. In
  the browser, caches live in `localStorage` under the `stream.groom.v1/`
  prefix with a per-page storage quota, and a full quota falls back to memory
  for the session.
- Ribbons are flat two-vertex strips shaded with the strand normal; there is
  no per-strand cylindrical shading, transparency or level of detail.
- Clumping uses farthest-point clump centres and interpolation blends the
  nearest 4 guides in root UV space; there is no surface-distance weighting,
  guide collision, parting or frizz curling along the strand beyond Perlin
  noise.
- Hair dynamics simulation, guide-to-guide collision and multi-joint IK-driven
  secondary motion remain open in `docs/ROADMAP.md`.
