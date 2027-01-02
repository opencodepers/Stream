# Remesh

The **Remesh** SOP (`src/sop_remesh.rs`, `NodeKind::Remesh`) rebuilds or
simplifies polygon geometry. It has three modes, chosen with the **Mode**
parameter:

| Mode | Input | Output | How |
| --- | --- | --- | --- |
| Voxel | Polygon mesh | Closed shell of logical quads | Occupancy grid, optional curvature refinement |
| Decimate | Polygon mesh | Logical triangles | Quadric error metric edge collapse to a target count |
| Isotropic | Polygon mesh | Logical triangles | Split, collapse, flip and tangential smoothing to a target edge length |

All three modes work the same way in the desktop app and the browser build.

## Parameters

| Parameter | Default | Range | Used by | Meaning |
| --- | --- | --- | --- | --- |
| Mode | Voxel | Voxel, Decimate, Isotropic | all | Remesh method |
| Voxel Size | 0.12 | 0.001 .. 10 | Voxel | World size of one voxel cell |
| Adaptive | off | on/off | Voxel | Refine grid lines near high curvature |
| Curvature Threshold | 0.35 | 0.05 .. 3.14 | Voxel with Adaptive | Angle defect in radians above which a vertex marks grid lines for refinement |
| Target Count | 200 | 4 .. 2,000,000 | Decimate | Target number of output triangles (primitives) |
| Target Edge Length | 0.12 | 0.001 .. 10 | Isotropic | World length every edge is driven toward |
| Iterations | 3 | 1 .. 8 | Isotropic | Number of split / collapse / flip / smooth passes |
| Feature Angle | 35 | 0 .. 180 | Decimate, Isotropic | Dihedral angle in degrees above which an edge is a hard edge; also used for normal splitting in the output |

Invalid values report a readable error on the node and return empty geometry:

- Voxel Size zero, negative or not finite.
- Curvature Threshold zero, negative or not finite.
- Voxel grid larger than 4,000,000 base voxels (increase Voxel Size).
- Target Count below 4 or above 2,000,000.
- Target Edge Length zero, negative or not finite, or a target so small that
  isotropic refinement would exceed 400,000 triangles.
- Feature Angle outside 0..180 degrees or not finite.
- No input connected, or an input with no polygon geometry.

## Voxel mode

Voxel mode samples the input triangles into a rectilinear occupancy grid. Every
grid cell whose box is touched by an input triangle is marked occupied (exact
triangle / box separating axis test, not point sampling alone). Every face
between an occupied cell and an empty or outside cell becomes one logical quad
of the shell, with outward winding and shared corner points. The result is a
closed, watertight shell: an outer and an inner surface around the marked
occupancy, like a solidified voxel band. Grid corners snap outward by at most
one voxel from the input bounds. Smooth area-weighted normals are computed on
the result.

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

Voxel mode rebuilds the surface from scratch, so it does not preserve open
boundaries, hard edges or UV seams; attributes and UVs are re-sampled from the
nearest point on the input surface.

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

## Attributes, UVs and groups

All three modes transfer data from the nearest point on the input surface using
a uniform-grid closest-point lookup with barycentric weights:

- Point attributes: float and vector columns are interpolated barycentrically;
  int, string, dictionary, float array, vector array and string array columns
  take the nearest source point's value. Point colours (`Cd`) are interpolated,
  `pscale` takes the nearest value.
- UVs: UV sets are vector point attributes (`uv`, `uv2`, ...), so every mode
  interpolates them from the closest input triangle. This holds for voxel,
  decimate and isotropic output alike.
- Primitive attributes (float, int, vector and string columns sized to the
  input primitive rows) and primitive groups are copied from the nearest input
  primitive, measured from each output primitive's centroid.
- Point groups: an output point belongs to a group when its nearest input point
  belongs to that group.
- Detail attributes are copied unchanged, then the Remesh info attributes
  below are added.

What each mode drops:

| Data | Voxel | Decimate | Isotropic |
| --- | --- | --- | --- |
| Point attributes and point UVs | kept (re-sampled) | kept (re-sampled) | kept (re-sampled) |
| Point groups | kept by nearest point | kept by nearest point | kept by nearest point |
| Primitive attributes / groups | kept from nearest primitive | kept from nearest primitive | kept from nearest primitive |
| Detail attributes | kept | kept | kept |
| Vertex attributes | dropped | dropped | dropped |
| Vertex groups | dropped | dropped | dropped |
| Edge groups | dropped | dropped | dropped |
| Open boundaries | not preserved (closed shell) | preserved | preserved |
| Hard edges | not preserved | preserved | preserved |
| UV seams | not preserved | not preserved | not preserved |

Every mode records `remesh_dropped` in the detail attributes:
`vertex attributes, vertex groups, edge groups`. Vertex attributes, vertex
groups and edge groups are keyed by the old corner and edge topology, so all
three modes drop them and say so. UV seams are not cut: UVs are interpolated
from the nearest surface point, which can smear across a seam.

## SOP info

Every cook adds detail attributes:

- `remesh_mode` (string): `Voxel`, `Decimate` or `Isotropic`.
- `remesh_before_points`, `remesh_before_prims`, `remesh_after_points`,
  `remesh_after_prims` (int): counts before and after the remesh.
- `remesh_info` (string): for example
  `Decimate · Points 779 → 180 · Prims 720 → 180`.
- `remesh_dropped` (string): what the mode dropped.

The Parameters pane shows the `remesh_info` line in a **SOP Info** card under
the Remesh parameters, and the Geometry Spreadsheet Detail view lists the
detail attributes.

## Scene and shots

The docs scene `remesh-modes` (desktop `--ui-shot remesh-modes`, browser
`?pane=remesh-modes`) remeshes one torus three ways side by side: adaptive
voxel shell (left), quadric decimation to 180 triangles (centre) and isotropic
remeshing to a 0.2 edge length (right). The Decimate node is selected so its
parameters and the SOP Info card are in view.

Shots: `docs/shots/remesh-modes/remesh-modes-{dark,light}-{1440x900,1280x800}.png`
and `docs/shots/remesh-modes/remesh-modes-browser-dark-{1440x900,1280x800}.png`.

## Tests

`src/sop_remesh.rs` tests (11):

- `voxel_mode_builds_a_closed_quad_shell_and_reports_counts`
- `adaptive_voxel_refines_near_curvature_and_adds_faces`
- `voxel_mode_keeps_uvs_and_point_attributes`
- `decimate_reaches_the_target_count_and_keeps_the_shape`
- `decimate_preserves_open_boundaries_and_hard_edges`
- `isotropic_reaches_the_target_edge_length_and_keeps_the_boundary`
- `isotropic_keeps_open_plane_boundary_on_the_perimeter`
- `remesh_transfers_uvs_and_point_attributes_in_all_modes`
- `remesh_reports_errors_for_bad_parameters_and_missing_input`
- `remesh_cooks_through_the_graph_with_all_three_modes`
- `old_remesh_scenes_migrate_the_voxel_size_parameter`

`src/app.rs` adds
`remesh_modes_docs_scene_remeshes_one_torus_three_ways_and_reports_info`.
Older scenes that stored only a Voxel Size on a Remesh node migrate on load to
Voxel mode with that voxel size.

## Limits

- Voxel mode is a surface band shell: it marks cells touched by the input
  surface, so it produces an outer shell and an inner shell around the band
  rather than a flood-filled solid. It snaps to the grid and does not preserve
  open boundaries, hard edges or UV seams.
- Adaptive voxel refinement splits whole grid lines along each axis near
  high-curvature vertices (rectilinear slabs), not individual cells; it is not
  an octree.
- Decimate mode is a greedy QEM edge collapse: it has no global optimiser, no
  attribute-aware quadrics, no UV boundary constraints and no quad output.
  Locked corners can stop it above the requested target count.
- Isotropic mode is triangle based: it has no quad remesh, no symmetry, no
  curvature-adaptive sizing, no seam or feature-curve reconstruction and no
  tangential relaxation other than neighbour averaging projected to the input
  surface.
- Vertex attributes, vertex groups and edge groups are dropped by all modes;
  UV seams are not preserved. Primitive data is transferred by nearest
  primitive centroid, so small output primitives near a prim boundary may take
  a neighbour's value.
- Hard-edge splitting duplicates points along creases, so `Points` after a
  Decimate or Isotropic cook can be larger than the compact welded vertex count.
- The default voxel grid is capped at 4,000,000 base voxels, the result at
  2,000,000 points and isotropic splitting at 400,000 triangles.
