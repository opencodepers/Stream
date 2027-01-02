# Remesh

The **Remesh** SOP (`src/sop_remesh.rs`, `NodeKind::Remesh`) rebuilds or
simplifies polygon geometry. It has four modes, chosen with the **Mode**
parameter:

| Mode | Input | Output | How |
| --- | --- | --- | --- |
| Voxel | Polygon mesh | Logical quads (closed shell on closed input, open sheet on open input) | Occupancy grid, optional curvature refinement |
| Decimate | Polygon mesh | Logical triangles | Quadric error metric edge collapse to a target count |
| Isotropic | Polygon mesh | Logical triangles | Split, collapse, flip and tangential smoothing to a target edge length |
| Quad | Polygon mesh | Logical quads | Isotropic pass toward a target edge length, then triangle pairing into quads |

All four modes work the same way in the desktop app and the browser build.

## Parameters

| Parameter | Default | Range | Used by | Meaning |
| --- | --- | --- | --- | --- |
| Mode | Voxel | Voxel, Decimate, Isotropic, Quad | all | Remesh method |
| Voxel Size | 0.12 | 0.001 .. 10 | Voxel | World size of one voxel cell |
| Adaptive | off | on/off | Voxel | Refine grid lines near high curvature |
| Curvature Threshold | 0.35 | 0.05 .. 3.14 | Voxel with Adaptive | Angle defect in radians above which a vertex marks grid lines for refinement |
| Target Count | 200 | 4 .. 2,000,000 | Decimate | Target number of output triangles (primitives); with Symmetry the half is decimated to half this count |
| Target Edge Length | 0.12 | 0.001 .. 10 | Isotropic, Quad | World length every edge is driven toward |
| Iterations | 3 | 1 .. 8 | Isotropic, Quad | Number of split / collapse / flip / smooth passes |
| Feature Angle | 35 | 0 .. 180 | Decimate, Isotropic, Quad | Dihedral angle in degrees above which an edge is a hard edge; also used for normal splitting in the output |
| Hard Edge Preservation | 1 | 0 .. 1 | Quad | 1 keeps hard edges at Feature Angle; 0 treats every interior edge as smooth and rounds creases; between them the sharp-edge angle is raised from Feature Angle toward 180 |
| Symmetry | Off | Off, X, Y, Z | all | Remesh one side of the plane through the origin and mirror it so the output point set is mirrored |
| Adaptive Density | off | on/off | Quad, Isotropic | Shorten edges in curved regions and lengthen them on flat areas |
| Curvature Scale | 0.5 | 0 .. 2 | Quad, Isotropic with Adaptive Density | How strongly edge length follows surface curvature; 0 keeps the uniform target edge length |

Invalid values report a readable error on the node and return empty geometry:

- Voxel Size zero, negative or not finite.
- Curvature Threshold zero, negative or not finite.
- Voxel grid larger than 4,000,000 base voxels (increase Voxel Size).
- Target Count below 4 or above 2,000,000.
- Target Edge Length zero, negative or not finite, or a target so small that
  isotropic refinement would exceed 400,000 triangles.
- Feature Angle outside 0..180 degrees or not finite.
- Hard Edge Preservation outside 0..1 or not finite.
- Curvature Scale negative or not finite.
- No input connected, or an input with no polygon geometry.

## Voxel mode

Voxel mode samples the input triangles into a rectilinear occupancy grid. Every
grid cell whose box is touched by an input triangle is marked occupied (exact
triangle / box separating axis test, not point sampling alone). On a closed
input, every face between an occupied cell and an empty or outside cell becomes
one logical quad of the shell, with outward winding and shared corner points.
The result is a closed, watertight shell: an outer and an inner surface around
the marked occupancy, like a solidified voxel band. Grid corners snap outward by
at most one voxel from the input bounds. Smooth area-weighted normals are
computed on the result and split by Feature Angle.

On an **open** input (any boundary edge) Voxel mode emits a single-layer sheet
instead of a closed slab: each occupied cell contributes one quad facing along
its dominant surface normal (the axis-aligned cell face closest to the average
input face normal of the triangles in that cell), only when the neighbour in
that direction is empty. A plane therefore becomes one open layer of quads that
faces the same way as the plane, with its open boundary near the input
perimeter; a box missing one side becomes an open voxel box. The grid still
snaps to whole voxels, so the open boundary lies within one voxel of the input
boundary.

With **Adaptive** on, the SOP measures the angle defect of every input vertex
(`2 pi` minus the sum of incident triangle corner angles, absolute value). A
vertex whose defect is at or above **Curvature Threshold** marks the grid
interval that contains it along each axis. Marked intervals are split in half
along the whole axis line, so the grid is a rectilinear grid with half-size
cells in slabs near high-curvature features (creases, corners, ridges or the
inner rim of a torus). The adaptive grid is still conforming: every cell shares
whole faces with its neighbours and the shell stays closed quads. If the
refined grid would exceed 4,000,000 cells, the SOP falls back to the uniform
grid.

Voxel mode rebuilds the surface from scratch: hard edges are approximated by
axis-aligned voxel faces (never smoothed away) and normals are split by Feature
Angle so the faces shade flat, but UV seams are not cut and attributes are
re-sampled from the nearest point on the input surface.

## Decimate mode

Decimate mode converts the input logical polygons to a welded triangle mesh
(positions quantised to `1e-5` weld duplicated seam, pole or per-face points)
and runs quadric error metric (Garland and Heckbert) edge collapse:

- Each face contributes the plane quadric `(n, d)` weighted by its area.
- Open boundary edges add a constraint plane through the edge perpendicular to
  the face normal, weighted by the edge length.
- Hard edges (dihedral angle above Feature Angle) add one constraint plane per
  adjacent face, keeping the edge on its crease line.
- The priority queue stores the cheapest edge by combined quadric error. The
  new vertex position is the quadric minimiser (solved as a 3x3 system) when it
  is well conditioned and stays within 2.5 edge lengths of the midpoint;
  otherwise the best of the two endpoints and the midpoint is used.
- The link condition is checked before every collapse, so the mesh stays
  manifold. A collapse is rejected when any surviving triangle would flip its
  normal, lose its area, or change a hard boundary.

Boundary and hard-edge vertices keep their positions:

- Corners (open boundary corners sharper than Feature Angle, or closed feature
  vertices with three or more hard edges) are locked.
- A boundary vertex collapses only with another boundary vertex along a
  boundary edge, keeping one endpoint's position.
- A feature vertex collapses only with another feature vertex along a feature
  edge, keeping one endpoint's position.
- Interior vertices may collapse into a boundary or feature vertex, which
  keeps its position.

The loop stops as soon as the alive triangle count is at or below **Target
Count**; because an interior collapse removes two triangles, the final count can
be up to two below the target. If the target is above the input triangle count,
the mesh is returned unchanged. When the target cannot be reached because too
many vertices are locked, the SOP returns the closest manifold result it
reached.

Output triangles are logical triangle primitives. Vertices on hard edges are
split into one point per smoothing group, and each group carries area-weighted
normals, so creases stay flat across the edge while smooth regions shade
smoothly. A triangle mesh's hard-edge splits duplicate points, so the point
count can be higher than the compact mesh vertex count while every sharp edge
stays sharp.

## Isotropic mode

Isotropic mode converts the input to a welded triangle mesh and repeats
**Iterations** passes of four steps toward **Target Edge Length** `L`:

1. Every edge longer than `4/3 L` is split at its midpoint.
2. Every edge shorter than `4/5 L` is collapsed, shortest first, to its
   midpoint (interior edges) or to one endpoint (boundary and feature edges,
   which keeps them on their border or crease lines). The same corner locking,
   boundary / feature rules, link condition and normal flip checks as Decimate
   apply. A collapse that would remove real area is rejected instead of leaving
   a hole.
3. Interior smooth edges are flipped when the flip lowers the total deviation
   of the four vertex valences from six and keeps both new normals within 84
   degrees of the old ones. Boundary and hard edges never flip.
4. Interior vertices move half way toward the average of their neighbours and
   are projected back to the nearest point on the input surface. Boundary,
   feature and corner vertices stay fixed.

The result keeps open boundaries on the perimeter of the input (new boundary
points are edge midpoints of input boundary segments) and keeps hard edges
sharp. Output normals are split by Feature Angle in the same way as Decimate.

With **Adaptive Density** on, the SOP estimates a curvature value at every
input vertex (the largest angle between neighbouring vertex normals divided by
the edge length: zero on flat regions, about `1 / R` on a sphere of radius
`R`) and uses a local target length for each split and collapse instead of the
global `L`. Flat regions get longer edges (`L * (1 + Curvature Scale)`) and
curved regions get shorter ones (`L * (1 + Curvature Scale) / (1 + 3 *
Curvature Scale)` at full curvature), so flat areas get fewer polygons and
curved detail keeps more polygons. Flipping and smoothing are unchanged.

## Quad mode

Quad mode produces an **all-quad** mesh. It first runs the same welded-mesh
split / collapse / flip / smooth passes as Isotropic mode toward **Target Edge
Length** (with the same **Iterations**, optional **Adaptive Density** and
**Curvature Scale**), using a feature angle derived from **Feature Angle** and
**Hard Edge Preservation**. It then pairs adjacent triangles into quads:

- Candidate pairs are the two triangles sharing a smooth interior edge (an edge
  whose two triangles lie on input faces whose normals, sampled under the
  triangle centres from the input surface, differ by less than the effective
  feature angle). Boundary edges and hard edges are never paired across, so
  open borders and hard edges always stay on quad boundaries; a coarse organic
  surface such as a torus still pairs across its curvature because the input
  faces there turn by less than the feature angle.
- Each candidate is scored by how aligned the two input face normals are, how
  equal the two diagonals of the resulting quad are, and how regular its four
  sides are, so right-angled squares win over skewed kites. A greedy pass in
  score order is followed by Edmonds blossom augmenting paths for triangles
  that remain unmatched.
- A matched pair becomes one logical quad with the shared edge as its diagonal
  (fan winding keeps the input orientation). Any triangle that cannot be paired
  is split Catmull-Clark style into three quads (its corners, edge midpoints and
  centroid), so the output has only four-sided faces even on open or
  odd-boundary meshes.

Hard edges and open boundaries are preserved because the isotropic stage locks
corners, boundary vertices and feature vertices, and the pairing stage never
pairs across them. A box remeshed in Quad mode with **Hard Edge Preservation**
1 therefore keeps its eight corners, its exact bounds and flat axis-aligned
normals; with Hard Edge Preservation 0 the creases are treated as smooth, the
corners are relaxed and projected back onto the surface, and the box rounds
off. Output quad normals are split where the input faces under the two quads
differ by more than the effective feature angle, so the box is flat on every
face while the torus shades smoothly.

## Symmetry

With **Symmetry** set to X, Y or Z, the Remesh SOP mirrors the result across the
plane through the origin on that axis:

- Quad, Isotropic and Decimate run on the positive half of the input (triangles
  are clipped to the plane and the cut boundary lies exactly on the plane), then
  mirror that half across the plane and share the points on the plane. Every
  point off the plane therefore has an exact mirror point, closed inputs stay
  closed, and hard edges and boundaries on the plane stay intact.
- Voxel symmetrises the input surface first and uses a symmetric grid extent
  around the origin with an even cell count on the symmetry axis, so the voxel
  sheet or shell is a mirror too.
- Decimate halves its Target Count for the half mesh so the mirrored output is
  near the requested count.
- If the input has no geometry on the positive side, that side is mirrored into
  the positive half first.

The SOP Info line ends with `Symmetry X` (or Y / Z) when symmetry is on, and
`remesh_symmetry` records the setting.

## Attributes, UVs and groups

All four modes transfer data from the nearest point on the input surface using
a uniform-grid closest-point lookup with barycentric weights:

- Point attributes: float and vector columns are interpolated barycentrically;
  int, string, dictionary, float array, vector array and string array columns
  take the nearest source point's value. Point colours (`Cd`) are interpolated,
  `pscale` takes the nearest value.
- UVs: UV sets are vector point attributes (`uv`, `uv2`, ...), so every mode
  interpolates them from the closest input triangle. This holds for voxel,
  decimate, isotropic and quad output alike.
- Vertex attributes: every output triangle corner takes its value from the
  nearest source triangle corner (the corner with the largest barycentric
  weight of that point's closest surface hit). Float, int, vector, string,
  dictionary and array columns are copied with the same type and metadata.
- Vertex groups: an output triangle corner belongs to a group when its nearest
  source triangle corner belongs to that group.
- Primitive attributes (float, int, vector and string columns sized to the
  input primitive rows) and primitive groups are copied from the nearest input
  primitive, measured from each output primitive's centroid.
- Point groups: an output point belongs to a group when its nearest input point
  belongs to that group.
- Detail attributes are copied unchanged, then the Remesh info attributes
  below are added.

What each mode keeps and what cannot survive:

| Data | Voxel | Decimate | Isotropic | Quad |
| --- | --- | --- | --- | --- |
| Point attributes and point UVs | kept (re-sampled) | kept (re-sampled) | kept (re-sampled) | kept (re-sampled) |
| Point groups | kept by nearest point | kept by nearest point | kept by nearest point | kept by nearest point |
| Vertex attributes and vertex groups | kept by nearest source corner | kept by nearest source corner | kept by nearest source corner | kept by nearest source corner |
| Primitive attributes / groups | kept from nearest primitive | kept from nearest primitive | kept from nearest primitive | kept from nearest primitive |
| Detail attributes | kept | kept | kept | kept |
| Edge groups | dropped | dropped | dropped | dropped |
| UV seam cuts | dropped (UVs resampled across seams) | dropped (UVs resampled across seams) | dropped (UVs resampled across seams) | dropped (UVs resampled across seams) |
| Open boundaries | kept as an open voxel sheet | preserved | preserved | preserved |
| Hard edges | voxel-aligned and split by Feature Angle | preserved | preserved | preserved |
| Symmetry | supported | supported | supported | supported |

Edge groups are keyed by the old edge pairs and UV seams by the old UV
connectivity; neither can survive a topology change, so all modes drop them and
record `edge groups, UV seam cuts (UVs resampled across seams)` in
`remesh_dropped`. Vertex data is sampled from the nearest source corner rather
than recomputed, so it is approximate on coarse remeshes.

## SOP info

Every cook adds detail attributes:

- `remesh_mode` (string): `Voxel`, `Decimate`, `Isotropic` or `Quad`.
- `remesh_before_points`, `remesh_before_prims`, `remesh_after_points`,
  `remesh_after_prims`, `remesh_quads` (int): counts before and after the
  remesh and the number of output quads (0 for triangle output).
- `remesh_symmetry` (string): `Off`, `X`, `Y` or `Z`.
- `remesh_info` (string): for example
  `Decimate · Points 779 → 180 · Prims 720 → 180`, or
  `Quad · Points 1280 → 542 · Prims 1278 → 270 · Quads 270 · Symmetry X`.
- `remesh_dropped` (string): what the mode dropped.

The Parameters pane shows the `remesh_info` line in a **SOP Info** card under
the Remesh parameters, and the Geometry Spreadsheet Detail view lists the
detail attributes.

## Scene and shots

The docs scene `remesh-quad` (desktop `--ui-shot remesh-quad`, browser
`?pane=remesh-quad`) shows an organic torus quad-remeshed with X symmetry and
curvature-adaptive density on the left and a hard-edged box quad-remeshed with
Hard Edge Preservation 1 on the right. The organic Remesh node is selected so
its Quad parameters and SOP Info counts (including `Quads` and `Symmetry X`) are
in view.

Shots: `docs/shots/remesh-quad/remesh-quad-{dark,light}-{1440x900,1280x800}.png`
and `docs/shots/remesh-quad/remesh-quad-browser-dark-{1440x900,1280x800}.png`.

The earlier docs scene `remesh-modes` (desktop `--ui-shot remesh-modes`,
browser `?pane=remesh-modes`) still remeshes one torus three ways side by side:
adaptive voxel shell, quadric decimation and isotropic remeshing. Shots remain
in `docs/shots/remesh-modes/`.

## Tests

`src/sop_remesh.rs` tests (16):

- `voxel_mode_builds_a_closed_quad_shell_and_reports_counts`
- `adaptive_voxel_refines_near_curvature_and_adds_faces`
- `voxel_mode_keeps_uvs_and_point_attributes`
- `decimate_reaches_the_target_count_and_keeps_the_shape`
- `decimate_preserves_open_boundaries_and_hard_edges`
- `isotropic_reaches_the_target_edge_length_and_keeps_the_boundary`
- `isotropic_keeps_open_plane_boundary_on_the_perimeter`
- `remesh_transfers_uvs_point_vertex_attributes_and_groups_in_all_modes`
- `quad_mode_builds_an_all_quad_mesh_on_organic_shapes`
- `quad_box_keeps_sharp_corners_and_hard_preservation_controls_them`
- `symmetry_mirrors_the_point_set_on_x_y_and_z`
- `curvature_adaptive_density_keeps_more_polygons_on_curved_areas`
- `open_boundaries_and_hard_edges_are_preserved_in_every_mode`
- `remesh_reports_errors_for_bad_parameters_and_missing_input`
- `remesh_cooks_through_the_graph_with_all_four_modes`
- `old_remesh_scenes_migrate_the_voxel_size_parameter`

`src/app.rs` adds
`remesh_quad_docs_scene_builds_all_quads_with_symmetry_and_a_crisp_box` next to
`remesh_modes_docs_scene_remeshes_one_torus_three_ways_and_reports_info`.
Older scenes that stored only a Voxel Size on a Remesh node migrate on load to
Voxel mode with that voxel size; batch 17 scenes with eight parameters get the
new defaults for Hard Edge Preservation (1), Symmetry (Off), Adaptive Density
(off) and Curvature Scale (0.5) on load.

## Limits

- Quad mode pairs triangles from an isotropic triangle mesh; it is not a
  field-aligned or CAD-friendly quad layout. Unpaired triangles (rare on closed
  organic meshes, more common on open meshes with odd boundary length) are
  split into three quads each, which can leave a T-junction along the shared
  edge. Hard Edge Preservation changes the feature angle threshold only; it
  does not snap quad edges onto arbitrary feature curves.
- Symmetry is an exact mirror of the positive half about the origin plane; it
  does not detect or reuse the input's existing symmetric topology.
- Voxel mode is a surface band shell on closed input and a single-layer axis
  aligned sheet on open input. Adaptive voxel refinement splits whole grid
  lines along each axis near high-curvature vertices (rectilinear slabs), not
  individual cells; it is not an octree. Open voxel sheets lie within one voxel
  of the input boundary and can fold awkwardly where the surface turns quickly.
- Decimate mode is a greedy QEM edge collapse: it has no global optimiser, no
  attribute-aware quadrics and no quad output. Locked corners can stop it above
  the requested target count.
- Isotropic and Quad mode have no seam or feature-curve reconstruction and no
  tangential relaxation other than neighbour averaging projected to the input
  surface.
- Vertex attributes and vertex groups are sampled from the nearest source
  corner (one corner per output corner) rather than interpolated; edge groups
  and UV seam cuts are dropped by all modes. Primitive data is transferred by
  nearest primitive centroid, so small output primitives near a prim boundary
  may take a neighbour's value.
- Hard-edge splitting duplicates points along creases, so `Points` after a
  cook can be larger than the compact welded vertex count.
- The default voxel grid is capped at 4,000,000 base voxels, the result at
  2,000,000 points and isotropic/quad splitting at 400,000 triangles.
