# UV unwrap, noise, UDIM tiles and UV bake

The UV tools live in `src/sop_uv.rs` and `src/uv_bake.rs`; every node has a
parameter panel in the node editor and runs in the Scene View, the headless
`stream cook` command, `hython` / Python panels and the browser build.

## Projection and seams

**UV Project** (`Projection` menu) has five modes:

- **Planar**, **Cylindrical**, **Spherical** and **Camera** as before.
- **Box** lays the six box faces into a 3 x 2 atlas of face cells with a 0.01
  inset along every cell edge. The mesh is cut along face boundaries so each
  face becomes its own island and each face stays in its own cell.
- **Cut seam** (default on): cylindrical and spherical projections cut the
  wrap seam at **Seam angle** (degrees around the axis, default 180 = the -X
  meridian) and duplicate the seam points into a continuous chart, so no
  triangle crosses u = 0/1. **Seam group** (default `seams`) receives the cut
  edges; the box mode writes the face boundary edges there. With **Seam
  cutoff** below 179 degrees, edges sharper than that angle are cut as well.
- With **Cut seam** off, the projection stays on the welded mesh and seams are
  not written.

## Unwrap and geodesic sphere

**UV Unwrap** `Method` menu:

| Index | Method | Behaviour |
| --- | --- | --- |
| 0 | LSCM (angle fallback) | Sphere-like islands use the geodesic sphere chart, other islands try LSCM, then angle-based flattening. |
| 1 | LSCM | LSCM with angle fallback. |
| 2 | Angle based | Angle-based flattening only. |
| 3 | Geodesic sphere | Geodesic sphere chart for sphere-like islands, LSCM fallback for other shapes. |

The geodesic chart (`geodesic_sphere_island`) works in three steps:

1. Weld coincident positions inside the island and find the north pole (the
   highest point) and the geodesic antipode with a Dijkstra shortest edge path
   over the welded island graph.
2. Unwrap the azimuth around the pole-to-pole axis along a breadth-first
   spanning tree, adding the wrapped azimuth difference at every edge, and
   take the geodesic distance from the north pole as v. The result is a 2:1
   strip: u spans 2 pi r (the full circumference), v spans pi r (pole to pole),
   so the chart fills the atlas width and keeps a constant texel density over
   the sphere instead of collapsing into an LSCM blob.
3. Closed sphere islands (for example after a Fuse) have no boundary. They are
   cut pole to pole along the same geodesic shortest path first; the cut edges
   are added to the seam edge group and the island is unwrapped as above.

## Even texel density packing

The **UV Layout** node (`Texel density` menu) and the unwrap/flatten packers
equalise every chart to its world area (`equalise_chart`: UV area = 3D area),
then shelf-pack all islands with one shared scale inside 0..1, keeping the
padding. Two islands whose world areas have ratio 16:1 therefore keep a 16:1
UV area ratio. `Texel density` = **Even texel density** (default) keeps that
world-area relation; **Normalize islands** gives every island the same UV size
(the old behaviour) and is there for cases where relative size does not
matter.

`UDIM Tiles` uses a UDIM packer (`pack_udim_charts`) with the same equalised
islands: islands are balanced greedily across the tiles of a `Tiles U` x
`Tiles V` grid, each tile is shelf-packed with one shared global scale, and an
island never crosses a tile boundary.

## UV View: selectable islands and the UDIM tile grid

The UV View pane (`src/panes.rs::uv_view`) draws a real 2D layout:

- **Click an island** to select it. The selected island gets an accent outline
  in every mode, the other islands dim in **Islands** mode, and the footer
  reads `Island 3/6 · points · tris · texel density UV/unit`.
- **UDIM grid:** when the displayed geometry has a UDIM layout, the pane draws
  the tile grid with the 1001+ tile numbers (row 0 at the bottom, column 0 at
  the left), used tiles raised, unused tiles muted, and the selected tile
  framed in the accent colour. Click a cell to select that tile. The footer
  shows `Tile 1002 selected · 2 of 2 tiles used`.
- The **Scene View** shows the same active tile in a UDIM badge at the bottom
  right: a clickable tile strip with the used tiles marked and the active tile
  highlighted, plus the `UDIM 2x1 · tile 1002` label. The UV View and the Scene
  View share the selected tile.
- Shaded / Islands / Distortion chips stay in the toolbar; the distortion
  legend sits in the bottom-left corner.

## UV Noise

**UV Noise** moves UVs without breaking the layout:

| Parameter | Default | Meaning |
| --- | --- | --- |
| UV Attribute | `uv` | Vector attribute to move. |
| Noise | Perlin | Perlin or Worley (distance to nearest feature point). |
| Amplitude | 0.05 | Move in UV units, 0..0.5. |
| Frequency | 4.0 | 3D noise frequency; the noise is sampled at the point position. |
| Seed | 1 | Noise seed. |
| Move U / Move V | on / on | Axis mask: turn an axis off to leave that UV coordinate exactly unchanged. |

Noise is sampled from the 3D position, so seam duplicates at the same position
receive the same offset and the layout stays welded. Each moved UV is clamped
inside the tile cell that owns it (and to 0..10), so noise never pushes a
point into another UDIM tile. Amplitude 0 is an exact no-op; a missing UV
attribute is left missing.

## UDIM Tiles

**UDIM Tiles** packs the island layout into `Tiles U` x `Tiles V` tiles
(1..10 each, default 2 x 1), numbered `1001 + floor(u) + 10 * floor(v)`:

- UVs of tile (col, row) live in `[col, col+1] x [row, row+1]`.
- Point integer attribute `udim` stores the tile number of every point.
- Detail attributes: `udim_tiles_u`, `udim_tiles_v`, `udim_tile_count`
  (integers) and `udim_tiles` (the sorted used tile numbers as strings).
- Missing UVs are unwrapped first; islands are assigned by the shared-scale
  UDIM packer; no triangle straddles a tile boundary.
- `sop_uv::udim_layout(geometry)` reads the layout for the UV View, the Scene
  View badge and the exporter; a geometry without UDIM metadata and with one
  tile is a normal 0..1 layout.

The **glTF/GLB exporter** (`stream export scene.json --gltf model.gltf|glb`)
writes one texture set per used tile:

- with a UV Bake result: one PNG per tile beside the model
  (`model_1001.png`, `model_1002.png`, ...), referenced by external `uri` in
  `.gltf` (embedded in `.glb`), one material per tile
  (`StreamMaterial_1001`, ...), one texture and image per tile, and mesh
  primitives split by triangle UV tile so each primitive uses its tile's
  material;
- without a bake but with a multi-tile UDIM layout and a scene material: the
  material's base/normal textures are replicated once per tile, and each
  primitive again points at its tile's material.

The browser export and the MCP export use the same tiled material path; the
browser embeds the PNG bytes because it has no file system.

## UV Bake

**UV Bake** bakes a material or shader colour into a texture at the chosen
resolution:

| Parameter | Default | Meaning |
| --- | --- | --- |
| Material | Scene material | Scene material: the display network's active MatNetwork (graph, VEX Surface, textures); or Constant colour. |
| Colour | (0.86, 0.42, 0.18) | Constant colour, and fallback when the scene material does not compile. |
| Resolution | 1024 | 256, 512, 1024, 2048 or 4096 pixels square per tile. |
| Padding | 2 | Pixels dilated around covered UV shells (0..32); uncovered pixels are filled with the average baked colour so the PNG is opaque. |
| UV Attribute | `uv` | UV set to bake. |
| Map | Base Colour | Base Colour, Normal (tangent space), Ambient Occlusion or Curvature. |
| Samples | 16 | Hemisphere rays per point for Ambient Occlusion (1..64). |
| Distance | 1.0 | Occlusion ray length for Ambient Occlusion. |
| Strength | 1.0 | Contrast of Ambient Occlusion and Curvature (0..4). |

How it works (`src/uv_bake.rs`):

- For each used UDIM tile the node gathers the triangles whose UV centroid is
  in that tile, builds per-corner position, normal, tangent and bitangent from
  the UV derivatives, evaluates the shader colour at each corner, and
  rasterises every triangle in pixel rows with barycentric interpolation.
- The row bands run in parallel on native threads (`std::thread::scope`); the
  wasm build rasterises sequentially.
- The result is stored in `Geometry.baked` (`BakedTexture`) with one RGBA tile
  per UDIM number, the bake key, source label and elapsed milliseconds. The
  Scene View overlay renders the model with `SurfaceShader::baked(texture)`:
  the baked colour sampled through the model's UVs replaces the material
  preview while the node is displayed.
- The Parameters pane shows the bake progress line under the parameters: a
  progress bar with `Baking 512×512 · N tiles…` while it runs, then
  `Baked 512×512 · N tile(s) · Scene material · N ms` with a green status dot.
- **Normal** writes a tangent-space normal map (RGB = N * 0.5 + 0.5) from
  the interpolated corner normals. **Ambient Occlusion** (Samples, Distance,
  Strength) casts a seeded ray hemisphere per point against the mesh and
  writes white where nothing is blocked and darker in corners. **Curvature**
  uses the mean Laplacian curvature around each point, mid-grey on flat
  surfaces and brighter on convex edges and corners.
- PNGs are written only by the exporter (`write_baked_pngs`), not by the node,
  so cooking and the browser stay file-system free. The PNG row 0 is v = 0
  (the same convention as Stream textures); every map writes RGBA PNG tiles
  beside the exported model and glTF references them per tile.

## Multiple UV sets

A UV set is any point vector attribute whose name starts with `uv` (`uv`,
`uv2`, `uv3`, ...). `uv_set_names` lists them for the UV View and the UV
nodes. **UV Texture** writes `uv` and `uv2` from different planar axes; the
UV Project, Unwrap, Noise, Relax, Smooth, Stitch, Transfer, Transform, Flatten,
Layout, Pack, UDIM Tiles and UV Bake nodes take a UV Attribute name, and
UV Fuse / UV Pelt take a source UV attribute. The UV View shows a **UV Set**
selector when a geometry has more than one set and draws islands, seams,
distortion and the footer for the chosen set.

## Texture Border

**Texture Border** adds border quads around the selected UV islands (UV
Attribute, Width, Segments, Group). Each boundary edge is extruded `Width`
outside the island in `Segments` steps; border quads keep the island's 3D
position and get extended UVs only in the chosen UV attribute. Other UV sets
keep their values on the copied points.

## Material Assign

**Material Assign** (Group, Material, Texture, UV Set) writes per-face string
attributes `shop_materialpath`, `texture` and `uvset` on the selected
primitives. The glTF exporter splits primitives by assigned `texture`, adds
one image, texture and material per distinct texture URI, and sets
`TEXCOORD_1` on primitives that pick `uv2`.

## UDIM range

`UdimTiles` packs up to 10 x 10 tiles (1001 through 1100); a 100-island 10 x 10
layout reaches tile 1100. Larger tile counts are clamped to the 10 x 10 grid.

## Proof and files

- `src/attr_ops.rs` (attribute Delete, Rename, Swap, Combine, Remap and their
  unit tests), `src/sop_attr.rs` (shared table and pattern helpers).
- `src/sop_uv.rs`: `uv_project_with` (box and seam cut), `geodesic_*`
  (`geodesic_pole_path`, `geodesic_cut_edges`, `geodesic_sphere_island`),
  `equalise_chart`, `pack_charts_even`, `pack_udim_charts`, `udim_tiles`,
  `udim_layout`, `uv_noise`, `split_wrap_seam`.
- `src/uv_bake.rs`: bake node, rasteriser, padding, PNG tiles, tiled glTF
  materials.
- `src/geometry_types.rs`: tiled glTF materials (`GltfTile`), per-tile
  primitive splitting, external image URIs.
- `tests/attr_uv_batch.rs`: hython builds a scene for every attribute SOP and
  reads each node's point attribute list, the swap values, the combine sum and
  the remap result back; the UV test reads box projection, UV noise bounds,
  UDIM tiles and metadata, and the geodesic sphere chart from `hython --scene`;
  the bake test exports glTF and checks `model_1001.png` / `model_1002.png`,
  the URIs, the two materials/textures and the two split primitives.
- `sop_uv::tests`: geodesic sphere strip and even density, even packer 16:1
  area ratio, box and seam-cut projections, UV noise Perlin/Worley/axis mask
  and UDIM 1001+ metadata. `uv_bake::tests`: texture sampling, UDIM numbering,
  VEX scene-material bake. `attr_ops::tests`: delete, rename, swap, combine and
  remap.
- Desktop shots: `docs/shots/{attribute-ops,uv-unwrap,uv-noise,udim,uv-bake}/`
  at 1440x900 and 1280x800 in dark and light; browser shots with the same
  names and a `-browser-` infix. `--ui-shot <name>` or `?pane=<name>` opens
  each docs scene.
