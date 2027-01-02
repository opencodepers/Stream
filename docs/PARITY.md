# Houdini parity audit

This page is the authoritative gap list. It replaces the old percentage score.
Every row is either **Done** or **Missing**. Done means Stream has a working
implementation at the scope written in the Stream column. It does not mean the
result equals Houdini in depth, speed or quality.

- Audited: 2026-12-12; counts refreshed 2027-01-02 for v0.15.0 (batches 17 and 18).
- Reference: Houdini 20.5 documentation (gold, July 2024). The newest release
  confirmed at audit time is Houdini 22.0. Where 21/22 changed something named
  here, the note says so.
- Stream source: this repository at the same date.
- Sizes: S = small, M = medium, L = large, XL = very large. The size is the
  work to reach the named Houdini capability, not to improve what exists.

Sources: [Houdini 20.5 docs](https://www.sidefx.com/docs/houdini20.5/),
[SOP index](https://www.sidefx.com/docs/houdini20.5/nodes/sop/index.html),
[DOP index](https://www.sidefx.com/docs/houdini20.5/nodes/dop/index.html),
[VEX](https://www.sidefx.com/docs/houdini/vex),
[expressions](https://www.sidefx.com/docs/houdini/network/expressions.html),
[HOM](https://www.sidefx.com/docs/houdini/hom/index),
[Solaris](https://www.sidefx.com/docs/houdini/solaris/usd.html),
[Copernicus](https://www.sidefx.com/docs/houdini/news/20_5/copernicus.html),
[Karma](https://www.sidefx.com/docs/houdini/news/20_5/karma.html),
[viewports](https://www.sidefx.com/docs/houdini/news/20_5/viewport.html),
[TOPs schedulers](https://www.sidefx.com/docs/houdini/tops/schedulers.html),
[HDA](https://www.sidefx.com/docs/houdini20.5/assets/index.html),
[HDK](https://www.sidefx.com/docs/hdk/_h_d_k__viewport.html),
[file formats](https://www.sidefx.com/docs/houdini/io/formats/geometry_formats.html).

## Counts and how to reproduce them

SideFX publishes no official total node count. The earlier claim of "1,197
documented SOPs" came from scraping one documentation index; that index also
contains Labs and third-party pages, and the number cannot be reproduced from
an official SideFX statement. It is removed from this page and the README.

Stream numbers are counted from the code:

```sh
# 332 primary entries, 300 breadth presets, 632 node kinds total
python - <<'EOF'
import re
src=open('src/nodes.rs',encoding='utf-8').read()
print(len(re.findall(r'NodeKind::\w+', src[src.index('pub const PRIMARY'):].split('];')[0])))
sp=open('src/sop_presets.rs',encoding='utf-8').read()
print(re.search(r'\[ExtraSpec; (\d+)\]',sp).group(1))
EOF

# solver functions
grep -n "^pub fn" src/sim.rs src/sop_fx.rs

# VEX functions (92) and expression functions (41)
grep -oE '^\s+"[a-z0-9_]+"' src/vex/stdlib.rs | sort -u
sed -n '/pub const FUNCTIONS/,/^];/p' src/expr.rs | grep -c '^    "'

# test count
grep -c "#\[test\]" src/*.rs | awk -F: '{s+=$2} END {print s}'

# 11 panes
sed -n '/pub enum Pane/,/^}/p' src/app.rs | grep -c '^    [A-Z]'

# 8 preset families
sed -n '/pub enum Family/,/^}/p' src/sop_presets.rs | grep -c '^    [A-Z]'
```

Result at audit time: 256 primary node entries + 300 presets = **556 node
kinds**. Camera and Light are scene objects, so **552 are geometry SOPs**.

After batch 12: 288 primary node entries + 300 presets = **588 node kinds**;
Camera and Light are scene objects, so **584 are geometry SOPs**. After batch 13
(v0.11.0): 289 primary node entries + 300 presets = **589 node kinds**; Camera
and Light are scene objects, so **585 are geometry SOPs**. After batch 14
(v0.12.0): 292 primary node entries + 300 presets = **592 node kinds**; Camera
and Light are scene objects, so **588 are geometry SOPs**. After batch 15
(v0.13.0): 299 primary node entries + 300 presets = **599 node kinds**; Camera
and Light are scene objects, so **595 are geometry SOPs**. After batch 16
(v0.14.0): 319 primary node entries + 300 presets = **619 node kinds**; Camera
and Light are scene objects, so **615 are geometry SOPs**. After batch 17
(v0.15.0): 328 primary node entries + 300 presets = **628 node kinds**;
Camera and Light are scene objects, so **624 are geometry SOPs**. After batch
18 (v0.15.0): 332 primary node entries + 300 presets = **632 node kinds**;
Camera and Light are scene objects, so **628 are geometry SOPs**.
**300 of those
names share eight implementations** (`Family` in `src/sop_presets.rs`). There
are **9 solver or deformation SOPs** in `src/sim.rs` and `src/sop_fx.rs`, plus
Wire, Ocean, Hair Guides and the terrain pair in `src/sop_labs.rs`, the
heightfield node family in `src/heightfield.rs`, the fluid and cloth solvers in
`src/fluid.rs` and `src/cloth.rs`, the FLIP fluid solver in `src/flip.rs`, the
sparse Pyro solver and Volume Visualize in `src/pyro.rs`, the ocean spectrum
and FLIP-driven surface in `src/ocean.rs`, the MPM and FEM soft-body solvers in
`src/softbody.rs`, the fracture and rigid body solvers in `src/fracture.rs` and
`src/rigid.rs`, KineFX rigging in `src/rigging.rs`, the APEX graph in
`src/apex.rs`, CHOP, expression and animation in `src/chop.rs`, `src/expr.rs`
and `src/anim.rs`, hair grooming in `src/groom.rs`, sparse VDB grids and
OpenVDB files in `src/vdb.rs` and `src/vdb_io.rs`, and point clouds, PLY/PCF
files and spatial queries in `src/pointcloud.rs` and `src/vex/pointcloud.rs`,
and NURBS, Bezier, revolution and skin surfaces in `src/nurbs.rs`, metaball
implicit surfaces in `src/metaball.rs`, four-mode remeshing in
`src/sop_remesh.rs`, curve and surface queries in `src/curve_query.rs`,
attribute composite, fade, transfer by UV/parameter and frame offset in
`src/sop_attr3.rs`, and the shared geometry model, primitive library and lazy
rebuild counters in `src/geodata.rs`;
**92 VEX functions**; **41 expression functions**; **29 UI panes**; **1 node
context** (SOP, with DOP, POP, FEM, VOP, CHOP, LOP and COP network nodes that
hold solver objects, particles, tetrahedral bodies, node graphs, channel
graphs, USD stages and image graphs); **1,147 test functions** (1,024 in `src/`
and 123 in `tests/`); the batch 16 full `cargo test --locked` run reports 2,288 passed and 3 ignored; the batch 17 run reports 2,396 passed and 3 ignored (1,033 unit tests, 1,036 in `ui_sweep`, 327 across the other integration files); the v0.15.0 full `cargo test --locked --all-targets` run reports 2,482 passed and 3 ignored (1,076 unit tests, 1,079 in `ui_sweep`, 327 across the other integration files).

---

## 1. SOPs (geometry)

Houdini: a large SOP library over polygon, NURBS, Bezier, volume, VDB, packed
and agent geometry. Stream: 332 primary kinds plus 300 breadth names.

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| Triangle polygon mesh | Poly soups and triangle meshes with all attribute classes | `src/geometry.rs`, `src/attributes.rs` | Done | - |
| Quad and n-gon polygons | Native quads and n-gons, not just triangles | Python-built quads and SOP-made polygons keep logical topology through HOM, scene JSON, VEX, the viewport and the headless renderer, triangulated only at draw time with picking mapped back to the polygon. Grid (100 quads, 121 points), Box (6 quads), Sphere (720 quads and 80 pole triangles), Font outlines (holes as separate polygons) and the other generators output logical polygons; Subdivide, Smooth, Bevel, PolyExtrude, PolyCap, Divide, Remesh, Catmull-Clark, Extrude, Sweep, Revolve, Loft, Skin, Refine, PolySplit, PolyCut, PolySoup, PolyReduce, PolyWire and Boolean keep or make polygons. Boolean clips whole polygons and emits triangles only from triangle inputs or three-corner cut pieces. Triangulate, Triangulate 2D and TriDivide deliberately make triangles and say so in their tooltips (`src/geometry.rs`, `src/sop_curves2.rs`, `src/sop_ops.rs`, `src/text.rs`, `src/viewport.rs`, `src/vex/`, `tests/poly_quads.rs`, `tests/sop_quads.rs`, `tests/sop_polys.rs`) | Done | - |
| Shared geometry data model and lazy evaluation | Point, vertex, primitive and detail ownership; typed attributes with defaults; first-class groups; pluggable primitives; lazy cook counts | `src/geodata.rs`, `docs/GEOMETRY-MODEL.md`: `GeoModel` owns points, vertices (each with point and `(prim, corner)` owner), primitives with vertex runs and kinds, and detail; `AttrTable` stores float, int, vector, string, dict, float-array, vector-array and string-array columns with defaults and rejects wrong types; point, vertex and primitive groups add, remove, delete, rename and promote through ownership; `PrimitiveType` and `PrimitiveLib` register kinds (polygon, polyline and empty built in) without SOP changes; `Graph` reports 0 rebuilds on an unchanged cook and per-node totals, shown in the status bar; the **Geometry Data** SOP edits attributes and groups and writes `model_info`; `Geometry` carries an Arc-shared model handle that bridges HOM, VEX (`.bgeo` serialises vertex groups too), glTF/GLB/OBJ, viewport, renderer and Geometry Spreadsheet; limits: sidecar behind flat arrays, clone drops the handle, edge groups stay in `Extras`, HOM/VEX use the bridge; `geodata::tests` (7), graph lazy/HOM/VEX/bgeo/glTF and docs-scene tests | Done | - |
| NURBS curves and surfaces | Native NURBS primitives and SOPs | `src/nurbs.rs` and `docs/NURBS.md`: **NURBS Curve** and **NURBS Surface** with Cox–de Boor rational basis functions, clamped and periodic closed knot vectors, weights, degrees 1 to 3, analytic tangents and a chord-tolerance adaptive quad tessellator; **Convert Surface** (NURBS, Bezier or Polygon); **Surface of Revolution** with exact rational quadratic arcs; **Skin Loft**; Normals from surface derivatives travel through the Scene View, browser view, `--render`, glTF/GLB, OBJ and `.bgeo`; `SurfacePrim` round-trips in scene JSON; scene `nurbs-surfaces` with shots in `docs/shots/nurbs-surfaces/`; `nurbs::tests` (11) and three integration tests in `src/app.rs`. Trims, curve-on-surface, birail, boundary, stitch, detach, extend, fillet and knot editing are not implemented | Partial | L |
| Bezier curve SOP | Editable Bezier curves with handles | **Bezier Curve** SOP (`src/nurbs.rs`): piecewise de Casteljau spans of degree 1 to 3, rational weights, closed rings, analytical tangent (`tangent` attribute), control handles, `nurbs-surfaces` docs scene and tests in `nurbs::tests` and `src/app.rs`; editing handles in the viewport stays open | Done | - |
| Bezier surface generator | Tessellated Bezier patch | **Bezier Patch** SOP (`src/nurbs.rs`): piecewise tensor-product Bezier patches with degree U and V 1 to 3, closed directions, rational weights, analytic normals and tangents, adaptive quad tessellation, export through glTF/GLB, OBJ and `.bgeo`; earlier `sop_labs.rs` bicubic surface remains; `nurbs-surfaces` docs scene and tests in `nurbs::tests` | Done | - |
| Volumes and VDBs | Native volume and VDB primitives, many volume SOPs | Dense scalar Volume SOP (box/sphere, named field, resolution, voxel size, slice/box preview) and Volume IsoSurface marching-tetrahedra conversion; sparse Pyro outputs density, temperature and fuel volumes rendered by the CPU ray-march and the viewport voxel proxy (`src/pyro.rs`, `src/render.rs`); no VDB sparse volumes, volume VOPs or volume light transport | Partial | L |
| Packed primitives | Packed geometry and packed fragments | Pack Geometry / Unpack Geometry / Packed Transform SOPs, one-primitive packed geometry with source and transform, Copies sharing one source, glTF instanced nodes | Partial | M |
| Point cloud primitive | Native point cloud primitives, pcopen and point files | First-class `PointCloud` payload (positions, `Cd`, `N`, `pscale`/`psize` and any named columns, no topology, up to 1,000,000 points) with `.ply` (ascii/binary read and write) and `.pcf` file I/O, **Point Cloud**, **Point Cloud Scatter**, **Point Cloud Filter**, **Point Cloud Merge**, **Point Cloud to Points** and **Attribute from Point Cloud** SOPs (nearest and falloff-weighted proximity transfer), a k-d tree API (nearest, K nearest, radius, neighbour count, average position) in VEX (`pcfind`, `nearpoints`, `pcfind_radius`, `pcopen`, `pcnumfound`, `pcimport`, `pcclose`) and Python/HOM (`Geometry.nearestPoint`, `nearestPoints`, `pointsInRadius`, `neighbourCount`, `averagePosition`), coloured sized point drawing in the desktop and browser Scene View and the headless renderer, `stream export --ply/--pcf`, MCP `stream_export`, docs scene `point-cloud` (`src/pointcloud.rs`, `src/vex/pointcloud.rs`, `src/hou.py`, `src/python.rs`, `src/viewport.rs`, `docs/POINTCLOUD.md`) | Done | - |
| Box, sphere, grid, torus, tube, cone, circle, line | Generators | `src/nodes.rs` | Done | - |
| Path and polyline | Polygon curves | Path SOP | Done | - |
| Font/text | Text with holes and extrusion | `src/text.rs`, Font SOP | Done | - |
| Platonic solids | Platonic Solid SOP | Done | Done | - |
| Boolean, extrude, sweep, revolve | Core modeling | `src/nodes.rs`, `sop_ops.rs`, `src/geometry.rs` (Boolean keeps polygon rings; quads stay quads where cuts allow) | Done | - |
| Polygon editing SOPs | Extrude, bevel, bridge, split, cut, cap, repair, draw, fill, frame, expand, path, knit | PolyExtrude (group, distance, inset, divisions, twist, front translate/rotate/scale, side/front groups), PolyBevel (distance, group, segments, profile, angle limit, hard corners), PolyBridge (two groups, divisions, smoothness, twist), PolySplit (point/edge modes), PolyCut (plane axis and position, viewport plane gizmo, persistent `cut` edge group), PolyCap (group, mode, min area, `cap` prim group), PolyDoctor (weld distance, normal check, fix, report attributes) in `src/sop_poly.rs`; PolyDraw (plane, height, points, closed, fill, divisions, group; interactive Poly Draw viewport tool), PolyFill (group, Polygon/Triangle fan, keep original, reverse), PolyFrame (N/tangentu/tangentv names, normal source, edge, orthogonal), PolyExpand2D (group, distance, plane, walls, keep original, output group), PolyPath (start, end, follow edges, divisions, closed, reverse) and PolyKnit (group, close, flip alternate, divisions, keep curves) in `src/sop_polyedit.rs`, logical polygons kept; `nodes::tests::{new_polygon_sops_are_wired_with_full_parameters_and_cook,poly_edit_sops_are_wired_with_full_parameters_and_cook}` and `app::history_tests::poly_plane_gizmo_drag_moves_the_cut_and_is_one_undo_step`; docs scene `poly-edit` | Done | - |
| Subdivide and Catmull-Clark | Subdivision surfaces with creases | `geometry.rs`, `sop_labs.rs`; the **Subdivision** SOP (`src/sop_subdiv.rs`) adds Catmull-Clark and Loop schemes, Iterations 1 to 6, Subdivided and Limit output, vertex and edge crease groups with crease weights, open borders, triangles and n-gons, with logical polygons kept; Scene View Display is Smooth, Cage or Smooth + Cage and `[` / `]` refine the displayed node (`panes.rs::subdivision_cage`); `sop_subdiv::tests` (17), `nodes::tests::spline_curve_edit_and_subdivision_nodes_work_end_to_end`, `app::tests::spline_pen_and_subdivision_keys_work_in_the_scene_view`; scenes `subdivision-cage`, `subdivision-smooth` with shots in `docs/shots/subdivision-*/` | Done | - |
| Curve toolset | Draw, edit, append, extend, close, join, reverse, resample, smooth, refine, carve, trim, fillet, project and convert curves | `CurveEdit` SOP (`src/sop_curve_tools.rs`) with 14 operations: Draw, Edit, Append, Extend, Close, Join, Reverse, Resample, Smooth, Refine, Carve, Trim, Project and Convert to Polygons, on an input curve or point list, with Points, Closed, Segments, First, Last, Iterations, Strength, Tolerance, Length, Axis and Plane parameters, open and closed curve handling, and point, primitive and detail attributes and groups kept where the elements survive. The viewport **Curve** tool edits spline networks (place, drag, Shift-click remove) and **Spline Pen** draws pen curves. `sop_curve_tools::tests` (15), `nodes::tests::spline_curve_edit_and_subdivision_nodes_work_end_to_end`; scene `curve-tools` with shots in `docs/shots/curve-tools/`. Fillet is not implemented yet | Partial | M |
| Curve and surface queries | Curve/surface intersections, closest-point queries, UV/parameter evaluation, frames, curvature and arc-length tools | **Curve/Surface Query** SOP (`src/curve_query.rs`, `docs/CURVE-QUERY.md`, new `CurveSurfaceQuery` kind): **Closest Point** on curves or analytic/polygon surfaces from a position or second point input (writes `closest`, `query`, `dist`, `u`, `v`); **Curve/Curve Intersect** and **Curve/Surface Intersect** with parameters (`u`, `v`, `curveu`), `hit`/`off` flags, refined tangencies, clean parallel/no-hit cases and one-segment off extensions; **Arc Length** and **Carve by Length** by real arc length; **Frames** with rotation-minimising `tangent`/`normal`/`up`, an Up seeding vector and Twist that never flip; **Curvature** along curves and across surfaces (analytic fundamental forms for NURBS/Bezier, Menger for polygon curves, cotangent Laplace-Beltrami and angle defect for meshes) usable with Attribute Visualise; **Evaluate** for parameter evaluation and point-at-UV on NURBS/Bezier curves and surfaces. Tests: `curve_query::tests` (eleven), `app::tests::curve_query_docs_scene_intersects_colours_curvature_and_evaluates_uv`; scene `curve-query` with shots in `docs/shots/curve-query/`. Limits: relative intersection tolerance, one-segment off extensions only, UV from a fine tessellation for analytic surface intersections, discrete mesh curvature is an estimate, Evaluate needs parametric primitives | Done | - |
| Spline patch modelling | Place lone vertices, draw pen curves through them as editable control points, fill 3 to 5 sided patches with live previews, freeze patches to polygons and splines to edges, spline-network primitives | **Spline Primitives** (Square, Circle, Triangle, Pentagon, Grid 3 x 3, Star, Line), **Spline Network** (control points with `spline` curve prims) and **Spline Patches** (`src/sop_spline.rs`): the live preview fills every closed 3, 4 or 5-sided loop (Divisions 1 to 12) and follows edits; Freeze turns patches into logical polygon surfaces and splines into polyline edges, and frozen patches are real n-gons in the Geometry Spreadsheet. The viewport **Spline Pen** places lone points and draws pen curves through placed or new points; the **Curve** tool drags, adds and removes controls; each edit is one undo step. Desktop and browser; `sop_spline::tests` (15), `app::tests::{batch_12_docs_scenes_evaluate, spline_pen_and_subdivision_keys_work_in_the_scene_view}`; scenes `spline-draw`, `spline-preview`, `spline-frozen` with shots in `docs/shots/spline-*/`. Fills with more than 5 sides and NURBS patches are not implemented | Done | - |
| Remesh and polyreduce | Voxel (uniform and curvature-adaptive), quadric edge collapse decimation, isotropic remeshing, all-quad remeshing with symmetry and adaptive density | **Remesh** SOP (`src/sop_remesh.rs`, `docs/REMESH.md`): **Voxel** builds a closed logical-quad shell from a rectilinear occupancy grid (exact triangle / box tests) with **Adaptive** half-size grid lines near vertices whose angle defect exceeds the Curvature Threshold; **Decimate** runs Garland-Heckbert quadric edge collapse to a Target Count with boundary and hard-edge constraint quadrics, corner locking, link-condition checks and normal-flip rejection; **Isotropic** runs split / collapse / flip / smooth passes to a Target Edge Length with projection to the input surface. Boundaries and hard edges are kept in Decimate and Isotropic, and hard-edge normal splitting keeps creases flat. **Quad** (batch 18) runs the isotropic passes toward Target Edge Length with optional **Adaptive Density** / **Curvature Scale** (flat areas get longer edges, curved regions keep more polygons), then pairs triangles across smooth interior edges into logical quads (scoring coplanarity from the input face under each triangle, diagonal ratio and side regularity; greedy plus Edmonds blossom augmenting paths; leftover triangles split into three quads inside the face); **Hard Edge Preservation** (1 keeps input hard edges at Feature Angle, 0 rounds creases) keeps a box sharp; **Symmetry** on X, Y or Z remeshes one side of the origin plane and mirrors it to an exact mirrored point set. **Open boundaries and hard edges are preserved in every mode** (Voxel emits a single-layer open sheet for open input and splits normals by Feature Angle). Point attributes, colours, UV point attributes, **vertex attributes and vertex groups** (nearest source corner), point/primitive groups and primitive attributes transfer from the nearest input surface; edge groups and UV seam cuts are dropped and `remesh_dropped` records it. SOP Info card and detail attributes report before/after point and prim counts, `remesh_quads` and `remesh_symmetry`. Old one-parameter and batch 17 Remesh scenes migrate on load. Tests: `sop_remesh::tests` (16), `app::tests::{remesh_modes_docs_scene_remeshes_one_torus_three_ways_and_reports_info, remesh_quad_docs_scene_builds_all_quads_with_symmetry_and_a_crisp_box}`, scenes `remesh-modes` and `remesh-quad` with shots in `docs/shots/remesh-modes/` and `docs/shots/remesh-quad/`. Limits: quad pairing is triangle-based rather than field-aligned, symmetry mirrors the positive half about the origin plane, voxel open sheets snap to whole voxels, and there is no UV seam cut, attribute-aware decimation or octree adaptive cells | Done | - |
| Metaballs and isosurfaces | Metaball and convert-volume workflows | **Metaballs** SOP (`src/metaball.rs`): sphere, axis-aligned ellipsoid, capsule, plane and box elements recognised from input geometry by shape tests on spatially welded components; four compact kernels (Wyvill 6-4-3, Blinn, Quadratic, Inverse distance), Threshold, Resolution, Radius scale, Weight and Padding; signed per-primitive or per-point `weight` attribute (negative subtracts, punching holes and dents); marching cubes over the whole field with shared crossing vertices, four-vertex loops kept as logical quads, two clamped Newton iso-surface refinement steps, analytic field-gradient normals with face-normal fallback and a blue-teal-amber `Cd` height gradient; detail attributes report element, sample and quad counts; viewport, browser, `--render`, OBJ, glTF/GLB and `.bgeo` exports; `docs/METABALLS.md`; scene `metaballs` with shots; 9 tests. Only the five element shapes are supported, ellipsoids/capsules/boxes/planes must be axis-aligned, quads are only four-vertex marching-cube loops, source attributes and UVs are not transferred, and other implicit-surface meshing stays open | Done | - |
| Sparse VDB volumes | OpenVDB level sets and fog volumes, `.vdb` file read and write, VDB SOPs, VEX volume sample and gradient | `src/vdb.rs`, `src/vdb_io.rs`: **VDB from Polygons** (level set and fog, mesh or point cloud), **VDB Combine** (union, intersection, difference, sum, max), **VDB Smooth**, **VDB Resample**, **VDB Activate** and **Convert VDB** (watertight marching tetrahedra to polygons and polygons to VDB); sparse 8x8x8 leaf and 8/128/4096 tile tree; OpenVDB format 224 reader/writer (uncompressed write, none/zlib/active-mask/Blosc read), File SOP import and File > Export VDB; preview iso-surface with three slice planes in the viewport, browser and still render; VEX `volumesample` / `volumegradient`; docs scene `vdb-volume` (`docs/VDB.md`) | Done | - |
| Terrain heightfield | Noise heightfield and thermal erosion | `sop_labs.rs` | Done | - |
| Heightfield layers, masks and scatter | Layered heightfields with masks and scatter | Noise, pattern, blur, adjust, slope/height/curvature masks, hydraulic, thermal and slump erosion, heightfield to mesh and scatter (`src/heightfield.rs`) | Done | - |
| Heightfield sculpting | Interactive heightfield paint and sculpt brushes | `src/sculpt.rs` and the Heightfield SOP: a layer stack stored in the node (Base plus named layers with opacity, Add / Multiply / Max / Mix blend and painted mask layers) cooks a real grid geometry with `height` and `uv` attributes that feeds erosion, noise and remap nodes; brushes Draw, Smooth, Flatten, Erase, Terrace, Noise and Mask with radius, strength, falloff, symmetry and terrace steps; the Scene View Sculpt tool paints strokes with brush cursor rings, a layers window and one undo step per stroke | Done | - |
| Ocean surface | Gerstner ocean surface | `sop_labs.rs` | Done | - |
| Hair and fur | Grooming, guides, dynamics | `src/groom.rs`: **Hair Grow** grows curve guides with `width`, `rootuv`, `guide` and `hair` attributes from a surface (Density, Length, Length variance, Lift, Droop, Width, Tip width, Seed, Clump, Clumps, Curve ID offset) or one per point; **Hair Comb** (Bend, Move, Rotate with Direction, Strength, Distance, Angle, Falloff), **Hair Brush** (Push, Pull, Smooth with Center, Radius, Strength, Falloff), **Hair Clump** (Strength, Falloff, Shape), **Hair Frizz** (seeded Perlin noise), **Hair Noise** (seeded world-space 3D Perlin noise with Amplitude, Frequency, Strength, Falloff, Seed), **Hair Width**, **Hair Interpolation** (Hair count, Strand density, Width scale, Width, Tip width, Curve ID offset, root-UV inverse-distance guide blending), **Hair Skin** (linear blend skinning of guides from root-nearest Capture weights to a posed Rig skeleton, Blend, Skin samples) and **Hair Cache** (binary `.groom` format with version, checksum, attribute tables, groups, detail attributes; single-file and per-frame `frame` caches on desktop disk and compressed browser `localStorage`, clear miss message, scene reload), all with mask attribute and point group support; guide ribbons shade through the Fur CVEX path in the desktop viewport, browser view, material preview and headless renderer (`docs/GROOM.md`, scenes `hair-groom` and `fur-groom` with shots in `docs/shots/hair-groom/` and `docs/shots/fur-groom/`); hair dynamics simulation is not implemented | Partial | L |
| UV project, flatten, unwrap, pack | UV project, flatten, unwrap and pack | `src/sop_uv.rs`: UV Project (planar, cylindrical, spherical, camera, Box 3 x 2 atlas; Cut seam with seam angle, seam group and seam cutoff for cylindrical/spherical), Auto Seam (dihedral angle on position-welded topology, boundary/spanning-tree cut fallback, writes the persistent `seams` edge group), Unwrap (LSCM with angle fallback, Geodesic sphere 2:1 pole-to-pole strip), Flatten, Relax, Smooth, Stitch, Transfer and Layout (even texel-density packing with one shared scale, padding, optional rotate); older UV nodes call it from `src/nodes.rs` | Done | - |
| UV viewport inspect and distortion heat map | UV View with islands, seams, distortion | UV View pane draws Shaded / Islands / Distortion modes, coloured per-island fills, seam edges from the persistent edge group, a per-island area-distortion heat map and its legend, click-selectable islands with an accent outline and texel-density footer, the 1001+ UDIM tile grid with used/unused tiles and a clickable selected tile; the Scene View shows a clickable UDIM tile badge; docs scenes `uv-tools`, `uv-distortion`, `uv-unwrap`, `uv-noise`, `udim` (`src/panes.rs`, `src/app.rs`, `src/web.rs`, `docs/UV.md`) | Done | - |
| UV noise and texture border | UV Noise, Texture Border | `UvNoise` moves UVs with Perlin or Worley noise sampled at the point position (amplitude, frequency, seed, Move U / Move V axis mask), clamped inside the owning tile cell; `TextureBorder` adds border quads around the selected UV islands (UV attribute, width, segments, group) without changing other UV sets (`src/sop_uv.rs`, `docs/UV.md`) | Done | - |
| Multiple UV sets and per-face texture assignment | uv, uv2 and more; per-face material/texture/UV set | `uv_set_names` lists every UV vector attribute; the UV View has a UV Set picker and UV nodes take a UV Attribute (UV Texture writes `uv` and `uv2`); `MaterialAssign` writes per-face `shop_materialpath`, `texture` and `uvset` strings and the glTF exporter splits primitives, adds images/textures/materials and sets `TEXCOORD_1` for `uv2` (`src/sop_uv.rs`, `src/sop_deform2.rs`, `src/panes.rs`, `src/geometry_types.rs`, `docs/UV.md`) | Done | - |
| UDIM tiles and UV bake | UDIM tiles 1001+, one texture set per tile, texture baking | `UdimTiles` packs islands in a Tiles U x Tiles V grid up to 10 x 10 (1001..1100, tested at tile 1100), point `udim` and detail tile metadata; the glTF/GLB exporter splits primitives by tile and writes one material and texture set per tile (PNG per tile from `UvBake`, or the scene material replicated per tile); `UvBake` bakes Base Colour, tangent-space Normal, Ambient Occlusion or Curvature (Samples, Distance, Strength) at 256-4096 with padding into PNGs beside the model, overlays the result in the Scene View and reports progress in the Parameters pane (`src/sop_uv.rs`, `src/uv_bake.rs`, `src/geometry_types.rs`, `docs/UV.md`) | Done | - |
| KineFX rigging | Skeleton, skin weights and bind pose | Automatic bone chain and linear blend skin (`sop_fx.rs`) | Done | - |
| APEX rig graph and retargeting | APEX graph, joint tagging, retarget | None | Missing | XL |
| Crowd agents as a primitive | Agent primitive with clips and layers | Steering point solver (`sop_fx.rs`) | Missing | L |
| Attribute operators | Attribute create, copy, rename, delete, transfer, blur, promote, sort, fade, mirror, cast, composite, swap, combine, expression, fill, remap and noise | `src/sop_attr.rs` adds Attribute Create, Adjust, Copy, Transfer (nearest point, nearest surface, by distance with falloff, and batch 18 By UV and By Parameter barycentric interpolation in UV or U/V parameter space), Promote between point/vertex/primitive/detail, Blur, Noise and Visualise (viewport colour, palette and range legend); dictionary, string-array, vector-array and numeric-array columns keep their types through every node; attribute finishing in `src/sop_attr3.rs`: Attribute Composite (Add, Subtract, Multiply, Max, Min, Average, Replace, Missing Only and Compose XYZ over two inputs on every class with **Default A / Default B** missing-attribute defaults), Attribute Fade (constant or second attribute, along-axis or from-point falloff, editable ramp), Attribute Transfer by UV (interpolating, class and source-UV options) and Attribute Frame Offset (new SOP, clamped upstream frame read with detail readbacks); Attribute Cast reports lossy conversions such as arrays to scalars, vectors to floats and strings to numbers as cook warnings shown in the Parameters pane (`src/sop_data.rs`, `src/cook.rs`); old Attribute Fade, Attribute Composite and Attribute Transfer scenes migrate on load; docs scene `attribute-tools` with shots in `docs/shots/attribute-tools/`, tests in `sop_attr3::tests` (10), `sop_attr::tests`, `sop_data::tests`, `cook::tests`, `graph::flow_tests` and the docs scene; `nodes::tests::uv_and_attribute_sops_are_wired_and_keep_typed_attributes`; older operators in `sop_attrs2.rs`, `sop_presets.rs`; Attribute Delete, Rename, Swap, Combine and Remap are in `src/attr_ops.rs` (wildcards, rename modes, swap pairs, combine operations, regex remap with groups and ranges), with hython proof in `tests/attr_uv_batch.rs` | Done | - |
| Group operators | Point, prim, edge, vertex groups | All four classes (`src/attributes.rs`); Group Create, Group Combine (union, intersection, difference), Group Expand, Group Shrink, Group Promote, Group Transfer and Group Delete on points, vertices, edges and primitives with a Class choice on expand/shrink and a From/To Class choice on promote, class-aware nearest-sample transfer, plus a Scene View group overlay showing all four classes with a legend card and a scene toolbar toggle (`src/sop_groups.rs`, `src/nodes.rs`, `src/viewport.rs`, `src/panes.rs`, `docs/shots/groups/`) | Done | - |
| 300 breadth SOP names | Full nodes with full parameter sets | Names exist, eight shared implementations (`sop_presets.rs`) | Missing | XL |
| Remaining documented SOPs | Hundreds of named SOPs | No node at all (for example PolyKnot, Sculpt, Texture Mask Paint, MPM Source/Collider/Container/Solver) | Missing | XL |

## 2. DOPs and simulation

Houdini: DOP networks with solver objects, constraints, microsolvers, cached
state and GPU/OpenCL paths. Stream: a DOP Network node (`src/dop.rs`) that
holds solver objects with their own transform, mass, velocity and lifetime,
runs an ordered chain of eight microsolvers on them, writes one JSON state file
per frame and resumes from it bit for bit; beside it the standalone solver
SOPs, the per-frame File Cache, wire colliders and plasticity, the Constraint
Network SOP (`src/constraints.rs`) that writes Pin, Hinge, Spring, Glue and
Soft constraints as geometry attributes read by RBD Solve and Cloth Solve, and
a POP Network node (`src/pop.rs`) that holds a particle stream, runs an ordered
chain of POP nodes on it every frame (including the new POP Source, Force,
Attractor, Collision, Replicate, Color, Sprite and Kill nodes), and saves and
resumes the whole stream. There is no separate DOP graph context, no gas
fields and no full 70-node POP library yet.

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| DOP network context | Separate DOP graph with objects and data | One DOP Network SOP node with two inputs: objects keep a transform, mass, velocity and lifetime, the fixed chain Spawn, Gravity, Wind, Ripple, Wire, Rigid Body, VEX Microsolver, Lifetime runs in order, and the whole state of a frame is saved and resumed (`src/dop.rs`, `tests/dop/*.json`, `docs/DOP.md`) | Done | - |
| Simulation state cache | `.sim` and bgeo cache, resume, retime | File Cache SOP writes one JSON `.sim` file per frame, reads it back on the next cook, and has a retime offset (`src/cache.rs`, `tests/sim/cache_*.json`); the DOP network writes and resumes `dop.NNNN.dop` state files the same way, and frames 21-40 from the saved frame 20 match a fresh 1-40 cook (`src/dop.rs`, `tests/dop/resume.json`); Fluid Solve and Cloth Solve write and resume `fluid.NNNN.fluid` and `cloth.NNNN.cloth` state files with a matching bake and resume check (`src/fluid.rs`, `src/cloth.rs`); RBD Solve writes and resumes `rigid.NNNN.rbd` state files the same way (`src/rigid.rs`); FLIP writes every frame as `flip.NNNN.bgeo.sc` and plays back or resumes from the cache (`src/flip.rs`) | Done | - |
| RBD rigid body solver | Rigid bodies with floor and body collisions | Sphere, box and floor collisions, body-body contacts, restitution and friction in the DOP chain, plus the single-SOP version (`src/dop.rs`, `src/sim.rs`, `tests/dop/rigid_settles.json`, `tests/dop/box_collider.json`); Fracture, Glue, RBD Solve and Collision Ground add fractured pieces with mass from volume, vertex contacts against a ground plane and a sphere, piece-to-piece collision with Piece collision (Convex hull: incremental 3D hull per piece and GJK/EPA contacts; Mesh: vertices, edge midpoints and triangle centroids against triangles), restitution, friction, damping, glue beads drawn at intact bonds with `rbd_glue_remaining`, `rbd_glue_broken`, `rbd_glue_markers`, `rbd_glue_strength` and `rbd_impact` readbacks, and cached `rigid.NNNN.rbd` state (`src/fracture.rs`, `src/rigid.rs`); continuous collision and sleeping are missing | Partial | M |
| Voronoi fracture | Voronoi fracture of a closed mesh into pieces with glue | `src/sop_fracture.rs`: the Fracture SOP builds convex Voronoi cells from scattered seed points inside the input mesh (Piece count, Seed, Jitter, Clustering, impact point radius and bias, Min piece volume, cut-plane restriction), keeps the source material and per-triangle colour on every piece with interior cut faces in a darker tone, repairs open boundary loops and degenerate triangles, and outputs one merged mesh or packed fragments with `name`, `piece`, `centroid`, `volume` and `pivot`; Fracture Configure writes Glue constraints with a breaking force that Constraint Network and RBD Solve read from input 2, with a per-bond strength variation so weak bonds break first; Fracture Points puts one point at each centroid | Done | - |
| RBD constraints | Pin, spring, glue, angular, hard | Constraint Network SOP writes Pin, Hinge, Spring, Glue and Soft constraints as point attributes with editable parameters; RBD Solve reads them from input 2. Pin locks a piece to a target, Hinge limits rotation to one axis and angle range, Spring pulls pairs to rest with stiffness and damping, Glue breaks above an impulse or distance threshold and writes `broken` back, Soft pulls toward a goal with falloff (`src/constraints.rs`, `src/rigid.rs`, `docs/DOP.md`, `docs/shots/sim-constraints/`) | Done | - |
| Vellum cloth | Cloth with structural, shear and bend constraints | `src/sim.rs` Vellum SOP: structural and bend links with Substeps and Iterations, pins, floor and damping; no hidden wind, so cloth starts in its rest pose at the seams and normals are recomputed after the solve; stitch (Stitch group A and B, Stitch strength, Stitch distance), tearing (Tear threshold, cloth links stronger than stitches, `broken` attribute and `tear` point group written back), plasticity (rest length grows under strain and persists across frames with stiffness falloff), self-collision (Self collision, Self thickness, Self skip distance with a spatial hash broad phase), and readbacks `vellum_links`, `vellum_stitches`, `vellum_broken`, `vellum_broken_stitches`, `vellum_plastic_rest_scale`, `vellum_stiffness` and `vellum_self_collisions`; CLI `stream vellum` and MCP `stream_vellum_sim`; no shear, attach or friction constraints | Partial | M |
| Vellum constraints | Stitch, plastic, attach, collide | Stitch, tearing, plasticity and self-collision in the Vellum SOP (`src/sim.rs`); pins, wind and ground and sphere collision, plus Constraint Network Pin, Spring, Glue, Soft goals and falloff grabs read from Cloth Solve input 2 (`src/constraints.rs`, `src/cloth.rs`, `docs/DOP.md`); no attach or shear constraints | Partial | L |
| Wire solver | Cable with pinned ends and gravity | Verlet cable with pinned ends (`sop_labs.rs`) | Done | - |
| Wire constraints and collision | Elasticity, plasticity, collider objects | Elasticity, plasticity with permanent rest length, floor, sphere collider, and collider points with `radius` or `pscale` from a second input (`src/sop_labs.rs`, `tests/sim/wire_*.json`) | Done | - |
| FLIP fluid | Particle-grid fluid with pressure and walls | `src/flip.rs`: FLIP/PIC hybrid on a staggered MAC grid with pressure projection, particle separation, grid resolution, gravity, viscosity, surface tension, substeps, reseeding, vorticity confinement, FLIP ratio, container with open or closed top, particle attributes `v`, `speed`, `foam`, `spray`, `bubble`, `whitewater` and `age`, `.bgeo.sc` frame cache with write, read and resume; FLIP Source and FLIP Surface (sparse narrow band with marching tetrahedra); CLI `stream flip`; MCP `stream_flip_sim`; `docs/FLUIDS.md`; no object colliders and no APIC | Done | - |
| FLIP extras | Whitewater, foam, spray, surface tension, viscosity | `src/flip.rs`: whitewater foam, spray and bubble flags with thresholders on FLIP Surface, whitewater blob geometry, viscosity, surface tension, vorticity confinement, reseeding and a narrow-band surface with smoothing; no production-scale particle counts or GPU solve | Done | - |
| Pyro solver | Grid smoke with buoyancy and pressure | `src/flip.rs` / `src/pyro.rs`: sparse 8 x 8 x 8 block grid (`src/pyro.rs`) overlaying the older dense `src/sim.rs` solver, with density, temperature and fuel fields, buoyancy, dissipation, cooling, turbulence and frequency, fuel, burn temperature and rate, divergence projection, wind, sphere or geometry SDF/volume source, Volume Visualize (Fire, Smoke, Density, Temperature, Fuel; Volume, Box, Slice) and a render contract for the headless ray-march and viewport voxel proxy; CLI `stream pyro`; MCP `stream_pyro_sim`; `docs/PYRO.md` | Done | - |
| Pyro extras | Sparse grids, temperature/fuel, combustion, microsolvers | `src/pyro.rs`: sparse blocks, temperature and fuel fields, combustion with burn temperature and rate, divergence projection, turbulence and wind; no gas microsolver graph, explosion sourcing, retiming, guiding or self-shadowing volume lighting | Partial | M |
| POP network context | Particle stream with an ordered POP chain and cached state | One POP Network SOP node with two inputs: a particle stream with id, position, velocity, age, life, group, stuck, alpha and sprite attributes, the ordered chain Source, Birth, Emit Velocity, Force, Attractor, Replicate, Collision, Age, Kill, Color, Sprite, Group, Wrangle, VOP, and `pop.NNNN.pop` state that resumes (`src/pop.rs`, `tests/pop/*.json`, `docs/POP.md`) | Done | - |
| POP node library | About 70 POP nodes | Birth, Emit Velocity, Force (gravity, drag, wind with noise, vortex), Collision (ground plane and object colliders, bounce, friction, `stuck` on hit), Age, Group, Wrangle, VOP, plus POP Source, POP Attractor, POP Replicate, POP Color, POP Sprite and POP Kill; every library node has parameters, group fields and defaults, appears in the POP pane Add node menu, saves with the scene and runs in the per-frame chain (`src/pop.rs`, `src/panes.rs`, `tests/pop_library.rs`, `docs/POP.md`, `docs/shots/pop-library/`) | Done | - |
| MPM solver | Snow and sand material point simulation | **MPM** SOP with Snow, Sand and Mud, groups, colliders and CFL, CPU (`src/softbody.rs`); output is one deformed material cube per particle | Done | - |
| MPM extras | More materials, material mixing, containers, GPU | Colliders, groups, 3 materials in `src/softbody.rs`; no soil, concrete, metal, rubber, jello, water or honey, no mixing, no GPU | Missing | XL |
| FEM soft body | Tetrahedral soft body | One tetrahedral soft body (`sop_fx.rs`) | Done | - |
| FEM network context | Tetrahedral bodies, an ordered FEM chain and cached state | One FEM Network SOP node with two inputs: a body with rest and current node positions, velocities, lumped masses and a tetrahedron index list, the fixed chain Tetrahedralize, Pin, Gravity, Elastic, Integrate, Collide, and `fem.NNNN.fem` state that resumes (`src/fem.rs`, `tests/fem/resume_20.json`, `docs/FEM.md`) | Done | - |
| FEM tet meshing | Turn a closed surface or a box into tetrahedra | Grid fill of a closed surface with a resolution control, barycentric embedding of every surface point, mass lumping (`src/fem.rs`, `tests/fem/box_build.json`, `tests/fem/sphere_build.json`) | Done | - |
| FEM pin constraints | Pin a group of points | Nodes within Pin radius of a point group in Pin group stay at their rest position with zero velocity (`src/fem.rs`, `tests/fem/pin_group.json`) | Done | - |
| FEM extras | Attach, fuse, target, self-collision | None | Missing | M |
| Crowd solver | Steering agents with seek and separation | Seek, arrive, separation, terrain (`sop_fx.rs`) | Done | - |
| Crowd extras | Agent clips, layers, fuzzy logic, ragdoll | None | Missing | L |
| Rig and skinning | Automatic bone chain and skin weights | Bone chain and LBS (`sop_fx.rs`) | Done | - |
| Ocean simulation | Ocean spectrum, evaluate, flat tank, FLIP coupling | **Ocean Spectrum** and FLIP-driven **Ocean Surface** with fold foam, absorbing wall layer and in-memory resume cache (`src/ocean.rs`, `src/flip.rs`); no flat tank, shallow water, spray or open ocean domain | Missing | L |
| Hair dynamics | Hair simulation and grooming | Grooming SOPs, interpolation, skinning to a posed Capture and single-file/per-frame caches in `src/groom.rs`; no hair dynamics simulation or guide-to-guide collision | Partial | L |
| Ripple solver | Ripple configure/object/solver | Damped 2D wave equation on a heightfield, fixed edges, sub-stepped for stability, input points as sources (`src/sim.rs`, `tests/sim/ripple_*.json`) | Done | - |
| Filament solver | Filament object/solver/source | None | Missing | L |
| SDF fluid solver | Fluid Solver and Particle Fluid | None | Missing | L |
| Smoke solver | Smoke Solver and sparse smoke | None | Missing | L |
| Gas microsolvers | Dozens of gas nodes | None | Missing | XL |
| Force and field objects | Gravity, wind, buoyancy, impulse DOPs | Gravity and wind are microsolvers in the DOP chain, with a drag term and per-network forces; no buoyancy, impulse or field objects (`src/dop.rs`) | Missing | M |
| GPU and OpenCL solvers | OpenCL MPM, XPU-adjacent paths | CPU only | Missing | XL |

## 3. VEX

Houdini: a compiled language with types, arrays, structs, control flow, user
functions, geometry queries, and SOP/POP/DOP/CHOP/COP/CVEX/shader contexts.
Stream: a real interpreter in `src/vex/` (lexer, parser, evaluator, standard
library) and an optional register bytecode compiler and VM (VCC in
`src/vex/vm.rs`), 87 built-in functions including light and shading VOP builtins, structs, geometry queries and creation,
four SOP run modes, a per-thread parse cache, and 66 snippet files plus 22
unit tests in `src/vex/tests.rs`.

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| Attribute assignments | `@name = expr;` writes | Yes, scalar and vector components | Done | - |
| Arithmetic | Full operator set | `+ - * / %`, vector and matrix maths, unary minus (`src/vex/eval.rs`) | Done | - |
| Comparison and boolean operators | Equality, ordering, and, or, not | Full set, short-circuit `&&` and `||` (`src/vex/ast.rs`, `src/vex/eval.rs`) | Done | - |
| `@P`, `@Cd`, `@uv` access | Full vector and swizzle access | Whole-vector and component reads and writes (`src/vex/eval.rs`) | Done | - |
| Attribute types | float, int, vector, matrix, string, dict | int, float, vector2/3/4, matrix2/3, string, dict and arrays; implicit casts (`src/vex/mod.rs`, `src/attributes.rs`) | Done | - |
| Math functions | Large library | 87 built-in names in `src/vex/stdlib.rs` | Done | - |
| Geometry functions | `neighbours`, `primuv`, `intersect`, `xyzdist`, `npoints`, `nprims`, `primpoints`, `primverts` | All of them: `neighbours` by shared edge, `primuv` by barycentric uv, `intersect` by ray and `xyzdist` by closest point, with reference out-arguments; `point`, `prim`, `vertex`, `npoints`, `nprims`, `primpoints`, `primverts` and `set*attrib`; primitive runs and counts use logical polygons, so `primpoints()` on a quad returns its four points (`src/vex/stdlib.rs`, `src/vex/eval.rs`, `tests/vex/`, `tests/poly_quads.rs`) | Done | - |
| Control flow | if/else, for, while, foreach, break, return | All forms, plus do/while and continue (`src/vex/ast.rs`, `src/vex/eval.rs`) | Done | - |
| Arrays and dictionaries | Native arrays, structs, dictionaries | Typed arrays, array literals and dicts; declared structs with typed fields and methods, a constructor in field order, field read/write and `this`; no inheritance or field defaults (`src/vex/eval.rs`, `tests/vex/11_array.vex`, `src/vex/tests.rs`) | Done | - |
| User functions | `function` definitions | Typed parameters, defaults, multiple functions, recursion (`src/vex/eval.rs`) | Done | - |
| String handling | Strings, sprintf, split | concat, sprintf, strlen, find, substr, split, join, tostring (`src/vex/stdlib.rs`) | Done | - |
| Geometry creation | addpoint, addprim, setpointattrib | `addpoint` and `addprim` ("poly" or "tri" from three points) beside the `set*attrib` functions; no polyline, n-gon, sphere or curve primitive (`src/vex/stdlib.rs`, `src/vex/tests.rs`) | Done | - |
| VEX in POPs | POP Wrangle and VOP | A POP Wrangle node runs a VEX snippet over particles with `@P`, `@v`, `@N`, `@Cd`, `@age`, `@life`, `@group`, `@mass` and `@radius`; source and collision volumes are carried on the POP state, each volume field is sampled at the particle as a float binding (`@density`) and exposed to `volumesample("density", @P)`. A POP VOP node holds a JSON graph with P, v, N, Cd, age, life and mass input nodes, Math, Noise, Mix and Ramp nodes and output nodes for P, v, N and Cd. The VOP graph compiles to VEX and runs through the same particle path as the Wrangle, with the same result and the same error text. Both have a group filter (`src/pop.rs`, `src/pop_vop.rs`, `src/vex/`, `docs/POP.md`, `src/pop.rs::tests::pop_vex_binds_volume_fields_and_volumesample`) | Done | - |
| VEX in DOPs | Geometry and gas field wrangles | A VEX Microsolver in the DOP chain runs once per step, after the object solvers, over points, primitives or volume voxels. A Volumes run binds every dense volume field as `@<field>` (`@density`), exposes `@P` as the voxel centre and writes edited values back to the grid; a write to a new field name creates a new volume with the same grid, and the SOP output carries the volumes. It exposes `@P`, `@v`, `@mass`, `@orient` (Euler radians), `@w`, `@force` and the object's field attributes such as `ripple`, `wave_velocity`, `wire_tension` and `dop_prev` for read and write, with a group filter (All, Rigid, Wire, Ripple, Static). A force written on one step is applied by the rigid solver on the next step; edits go back to the object and field values reach the next step. Compile and runtime errors leave the whole step unchanged and are shown in the DOP pane with the step number. The microsolver is a normal chain node and saves with the scene (`src/dop.rs`, `src/vex/`, `src/panes.rs`, `docs/DOP.md`, `docs/VEX.md`, `docs/shots/vex-dops/`, `src/dop.rs::tests::the_vex_microsolver_runs_over_volumes_and_writes_fields`) | Done | - |
| VEX in CHOPs | VEX CHOP | A VEX CHOP node runs a channel declaration line and `VEXpression` once per sample over the network range with `$T`, `$FF`, `$C`, `$NC` and `$V`, reading optional input channels by name (or `$name` / `ch("name")`) and modifying, adding to or replacing them; errors are shown in the CHOP pane as `No error` or `sample N: <message>` and leave the input channels unchanged (`src/chop.rs`, `src/vex/`, `src/panes.rs`, `docs/VEX.md`, `docs/CHOP.md`, `docs/shots/vex-chops/`) | Done | - |
| VEX in COPs | VEX generator and filter | VEX Generator makes an RGBA float image from a snippet at the network cook size, and VEX Filter runs a snippet once per pixel on an input image. Both use the shared VEX interpreter with `$X`, `$Y`, `$W`, `$H`, `$U`, `$V` and `$T`; the generator sets `@Cd` and `@A`, and the filter reads and writes `@Cd` and `@A` and reads the original pixel in `@input` (vector4 RGBA, read-only). Errors show in the COP pane as `No error` or the error text and leave the input image unchanged. Both nodes are normal COP chain nodes and save with the scene (`src/cop.rs`, `src/vex/`, `src/panes.rs`, `docs/VEX.md`, `docs/COP.md`, `docs/shots/vex-cops/`) | Done | - |
| CVEX context | Snippet and fur CVEX | The CVEX SOP compiles one VEX snippet once through the shared parser and runs it over the points of input 0, or over the points of a second surface input when Run Over is Surface; it reads and writes `@P`, `@N`, `@Cd`, `@A`, `@v` and `@up`, and the surface run also supplies `@uv` and writes `@Cd` per surface point. The Fur CVEX SOP runs the shared interpreter on Hair Guides ribbons and point curves, per point or per curve, with `@P`, `@N`, `@v`, `@freq`, `@curveu`, `@curveid`, `@ptnum`, `@npoints`, `@curvenum`, `@ncurves`, `@curveLength`, `@furscale`, custom attributes, named entry functions (`cvex_begin`, `fur_shader`, `disp_shader`, `surface_shader`), group filter, Preserve Length and Seed. A compile error runs nothing and returns the input; a runtime error leaves that run's point or curve unchanged as `run N: <message>`; the parameter pane shows `No error` or the error line. Both nodes save with the scene (`src/cvex.rs`, `src/vex/`, `src/nodes.rs`, `src/panes.rs`, `docs/VEX.md`, `docs/shots/cvex/`, `docs/shots/cvex-fur/`, `tests/cvex_fur.rs`) | Done | - |
| VOP network context | Visual VEX networks compiled to VEX | One VOP Network SOP node with a graph of typed nodes, ports and wires in a text parameter, compiled to VEX in dependency order and run per point or per primitive through the shared VEX engine, writing `Cd`, `N`, `P`, `f@name` and `v@name` attributes; the same graph also runs as a Material Network's VOP Network type. The VOP pane draws a node canvas with ports, curved wires, click-to-wire, Escape/empty-click cancel, per-canvas undo/redo (64 steps), 10-unit grid snap, alignment guides, Shift+drag marquee add, live Ctrl+A/C/V/D, Ctrl+Z/Y, Delete, F frame and Home fit shortcuts, and a Properties selected-node section; the browser test presses those real keys through Playwright; light and shading VOPs compile to VEX builtins, Texture reads a real image file and Volume Sample reads a dense scalar volume field from the input geometry; cycles, unwired Output and missing nodes report on the node (`src/vop.rs`, `tests/vop/*.json`, `tests/vop_network.rs`, `tests/browser_vop_canvas.mjs`, `docs/VOP.md`, `docs/shots/vop/`, `docs/shots/vop-finish/`), plus the POP VOP node inside the POP chain, which compiles its graph to VEX through the POP Wrangle path (`src/pop_vop.rs`) | Done | - |
| VOP node library | About 500 VOP and VEX nodes | 44 VOP SOP nodes (Constant, Parameter, Float/Vector/Int Parameter, Add, Subtract, Multiply, Divide, Dot Product, Cross Product, Normalize, Length, Sin, Cos, Power, Clamp, Mix, Compare, If/Choose, Bind, Bind Export, Global, Noise, Ramp, Switch, Output, Texture, Geometry Query, Volume Sample, Subnetwork, Sub Input, Sub Output, Light Colour, Light Intensity, Light Position, Light Direction, Light Shadow, Lambert, Specular, Fresnel, Bump, Displace on Surface, Illum Loop) plus 15 POP VOP nodes. Light and shading nodes compile to VEX builtins, Texture reads a real image file, and Volume Sample reads a named field from dense scalar volumes on the input geometry (for example a Volume SOP). The canvas has pan, zoom, fit, box select, multi-move, copy/paste/duplicate, Delete/Backspace, 10-unit grid snap, alignment guides, per-canvas undo/redo (64 steps), live keyboard shortcuts, add menus and one-level subnetwork editing. No multi-light loop, node groups, notes or sparse VDB volumes (`src/vop.rs`, `src/pop_vop.rs`, `docs/VOP.md`, `docs/shots/vop-finish/`) | Partial | L |
| VEX surface shaders | Surface shaders | A Material Network node can be a VEX Surface: one VEXpression read through the shared VEX parser and interpreter, with `@P`, `@N`, `@uv`, `@I`, `@L` and `@Cd` inputs and `@Cd`, `@refl`, `@rough`, `@emit` and `@alpha` outputs. A snippet that sets nothing is plain diffuse; a compile error reports once, falls back to plain diffuse and shows `No error` or the error line in the material pane. The material pane can also use Material Type **VOP Network**: the same VOP graph compiles to surface VEX and sets `Cd`, `rough`, `refl`, `emit` and `alpha` through its Output nodes. The Scene View, material pane and headless render use the same `matrender` path and camera/lights, and the material saves with the scene (`src/vex/`, `src/vop.rs`, `src/shader.rs`, `src/matrender.rs`, `docs/VEX.md`, `docs/VOP.md`, `docs/shots/vex-surface/`) | Done | - |
| VEX light and shadow shaders | Light and shadow shaders | A Light or Light Object node has a **Light Shader** choice (`Plain` or `VEX Light`) and a **Shadow Shader** choice (`Default` or `VEX Shadow`), each with a `VEXpression` read through the shared VEX parser, cache and interpreter. A light snippet sees `@P`, `@N`, `@L`, `@Ldist`, `@Lpos` (aliases `@lightpos`, `@lightP`), `@Cd` and `@intensity` starting at the light's own values, `@alpha` starting at the shadow test result, and `@cone` starting at the spot cone falloff; it writes `@Cd`, `@intensity`, `@alpha` and `@cone` (spot lights only). A shadow snippet sees `@P`, `@N`, `@L`, `@Ldist` and `@raydepth`, starts `@shadow` at the existing shadow ray result and writes `@shadow` (0 lit, 1 dark); a snippet that changes nothing matches default shadows. A compile error reports once, falls back to the plain colour/intensity and default shadows, and shows `No error` or the error line in the light Parameters pane. Both renderers (`src/render.rs` and `matrender::render_lights`) call the same evaluator in `src/light.rs`, so the Scene View preview and headless renders agree. Light type, snippet and parameter values save with the scene (`src/vex/`, `src/light.rs`, `src/nodes.rs`, `src/render.rs`, `src/matrender.rs`, `docs/VEX.md`, `docs/MATERIALS.md`, `docs/shots/vex-light/`) | Done | - |
| Compile cache and performance | VCC, cached compiled code | Parse cache keyed by source text: one parse per snippet per thread (0.11-0.19 ms for the benchmark snippet, four runs), then one hash lookup per cook, checked in `src/vex/tests.rs`; attribute names are interned at parse time. Each parsed program also compiles once to register bytecode with a disassembler and a small register VM (`src/vex/vm.rs`, `docs/VCC.md`). The interpreter stays the default; `STREAM_VEX_BYTECODE=1`, `STREAM_VEX_VM=1` or `--vex-vm` runs the bytecode path in the Wrangle, CVEX, Fur CVEX, VOP Network, VEX Generator/Filter, VEX Surface/Displacement and VEX Light/Shadow paths, while VEX CHOP stays interpreter-only. Tests run every snippet through both engines and compare results and errors; `--vex-compare` times a loop with a `point()` query on both (`--vex-compile` prints the disassembly). Still bytecode, not native machine code (`src/vex/mod.rs`, `src/vex/eval.rs`, `tests/vex/`) | Done | - |
| Run modes | Points, primitives, vertices, detail | All four, selected by the Run Over parameter (`src/vex/eval.rs`, `tests/vex/56_run_primitives.vex`) | Done | - |
| Error reporting | Line/column compile errors, element runtime errors | Compile errors name line and column; runtime errors name the node and element and leave the input unchanged (`src/vex/mod.rs`, `src/vex/tests.rs`) | Done | - |
| Structs | User-defined structs | Declared structs with typed fields, methods, a constructor in field order, field and `this` read and write, parameters, return values and method calls on struct values; struct methods run through one shared dispatch path in the interpreter and the bytecode VM with parity tests for results and errors. No inheritance, field defaults or struct attributes (`src/vex/ast.rs`, `src/vex/eval.rs`, `src/vex/vm.rs`, `tests/vex/66_struct.vex`, `src/vex/tests.rs`) | Done | - |

## 4. Python and the expression language

Houdini: Python 3.11 with the full HOM API, Python SOP, Python parameter
expressions, panels, viewer states, PDG and hapi, plus HScript and a large
expression library. Stream: an embedded CPython 3.12 interpreter through
pyo3 (`src/python.rs`), a small `hou` module (`src/hou.py`), a Python SOP and
Python parameter expressions, plus the older arithmetic expression evaluator
(`src/expr.rs`).

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| Python runtime | Python 3.11 and 3.10 builds | Embedded CPython 3.12.10 through pyo3, auto-initialised, version shown at start (`src/python.rs`) | Done | - |
| HOM API | `hou` modules for every context | Working subset: node lookup, `nodeType().category()`, parm read and write back to the scene, parmTuple, geometry, frame and `setFrame()`, time, playbar `playbackRange()`, cook and display flags; scene building with `createNode` for every Tab-menu type and common aliases, `destroy()`, `setInput()`, `input()`, `moveTo()`, `parent()` and `children()` for `/obj` and subnetworks; geometry topology creation with `createPoints`, `createPolygon`, `createPoly`, `createPolyline`, `createPrim`/`addPrim` (`poly`, `polyline`, `mesh`, `tet`, `circle`, `sphere`, `tube`), `createBox`, `createSphere`, `addGroup`, `findPointAttrib`, `Point`, `Prim` and `Vertex`; `hou.hipFile.save/load` in Stream scene JSON; `hou.vex(snippet, geometry, run_over)` and `Geometry.vex()` run a VEX snippet on geometry for points, vertices, primitives, detail or volumes and return a cooked Geometry (errors raise `hou.OperationError`); `Vector2`, `Vector3` and `Matrix4` maths as parameters and geometry attribute values (`src/hou.py`, `src/python.rs`, `src/graph.rs`, `tests/python/`, `tests/hython.rs`, `tests/python_geometry.rs`, `tests/poly_quads.rs`, `tests/sop_quads.rs`) | Done | - |
| Geometry attributes | Point, vertex, prim and detail attributes of every VEX type | Float, int, vector, array, string, dict and string-array columns on points, vertices and primitives, writable from Python and via VEX `s@`, `d@`, `s[]@` and dict key reads; saved in scene JSON (`src/attributes.rs`, `src/geometry.rs`, `src/hou.py`, `src/vex/`) | Done | - |
| Python SOP | Script a SOP in Python | `Run over` Detail (default), Primitives, Points, Vertices and Numbers, with For-Each style `Number of iterations` and `Merge`; binds `pt`, `prim`, `vtx`, `num`, `npoints` and `nprims`; geometry creation from scratch, traceback in the parameter pane (`src/nodes.rs`, `src/python.rs`, `src/hou.py`, `tests/python_geometry.rs`) | Done | - |
| Python parameter expressions | Per-parameter language switch | `hou.`, `ch()`, `chs()`, `$F` and `$T` beside the old expressions; inline errors (`src/expr.rs`, `src/python.rs`) | Done | - |
| Startup scripts | pythonrc.py, ready.py, uiready.py | `pythonrc.py` at Python start, `ready.py` when the app is ready and `uiready.py` after the first UI frame, looked up in the user home `.stream` folder and next to the app; a traceback shows as a warning and startup continues; `--no-startup-scripts` skips them (`src/python.rs`, `src/app.rs`) | Done | - |
| Python panels | Custom Qt panels | `stream.panels`: `register(name, title, build_fn)`; load folders plus `--python-panel-dir`; immediate-mode widgets (`row`, `column`, `label`, `button`, `slider`, `float_field`, `int_field`, `text_field`, `dropdown`, `toggle`, `separator`, `tree`, `log`) with persistent handles; context with current and selected nodes, scene path, parameter setter, selection and status helpers; isolated error pane with Python traceback; pane menu group, saved layouts, two examples, `stream panels list/check` (`src/panels_py.py`, `src/panels.rs`, `examples/python_panels/`, `tests/python_panels.rs`, `docs/PANELS.md`) | Done | - |
| Python viewer states | `hou.ViewerState`, handles, selectors | None | Missing | XL |
| hython shell | Standalone Python with HOM | `stream hython [--scene <path>] [--save <out.json>] script.py`, `stream hython -c "<code>"` and the interactive `stream hython` REPL (prompts, blank-line-ended blocks, printed results, errors that keep the session alive, Ctrl-D exit, `hou.replHistory()`) run the same embedded CPython and `hou` module with no window or GPU; `--scene` loads and `--save` writes Stream scene JSON; exit 0 on success and 1 with a traceback on error (`src/main.rs`, `src/python.rs`, `src/graph.rs`, `tests/hython.rs`, `docs/shots/hython-scene/`) | Done | - |
| PDG Python API | `pdg` module | None | Missing | L |
| Houdini Engine Python | `hapi` wrapper | None | Missing | XL |
| HScript | Documented command language | Shared Rust engine for `stream hscript -c "..."` / `script.hscript` (also stdin, `--scene`, `--save`, `--frame`) and the in-app Console pane; commands `opcd`, `ls`, `opexist`, `opset`/`opparm`, `set`, `setenv`, `exread`, `echo`, `faketime`/`frame`, `source`, `exit`, `break`, `continue`; `$VAR`, `${VAR:modifier}` and `` `expr` `` expansion, single/double quotes, comments and `;`; `if`/`else if`/`else`/`endif`, `foreach`/`end`; user expression functions; line-numbered errors that keep the script going, non-zero CLI exit, 200k-command guard; same engine in wasm with bundled example files (`src/hscript.rs`, `src/main.rs`, `src/panes.rs`, `examples/hscript/`, `tests/hscript.rs`, `docs/HSCRIPT.md`) | Done | - |
| Expression arithmetic | `$F`, `$T`, operators | `$F`, `$T`, `+ - * / % ^`, comparisons (`src/expr.rs`) | Done | - |
| Global frame variables | `$F`, `$FF`, `$FPS`, `$FSTART`, `$FEND`, `$NFRAMES` | `$F`, `$T` only | Missing | S |
| Path and environment variables | `$HIP`, `$JOB`, `$HOME`, env | None | Missing | S |
| Local variables | `$CEX`, `$YMAX`, `$TX`, `@numpt` | Spare parameter names only | Missing | M |
| Attribute references | `@name` in parameter expressions | None | Missing | M |
| Expression functions | Hundreds of HScript functions | 16 (`src/expr.rs`) | Missing | L |
| String and date functions | String, time and matrix functions | None | Missing | M |
| Custom expression functions | exread-defined functions | `exread` loads `name(args) = expr`, `func`/`def` and C-like `type name(args) { return expr; }` definitions as HScript expression functions; parameters work as bare or `$` names; bad lines report file and line (`src/hscript.rs`, `examples/hscript/funcs.hscript`, `docs/HSCRIPT.md`) | Done | - |
| Expression error reporting | Node error/warning badges | Inline error in the parameter pane | Done | - |

## 5. LOPs and USD (Solaris)

Houdini: Solaris LOP networks on USD 24.03, with stage editing, composition,
instancing, render settings and Hydra delegates. Stream: a LOP Network SOP node
with its own layer and prim model (`src/lop.rs`), a stage exporter
(`src/stage.rs`) and an ASCII USD mesh importer (`src/import.rs`).

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| LOP network context | Editable USD stage as a node graph | One LOP Network SOP node holding an ordered graph of eleven nodes: a stage holds layers, a layer holds prims by path with a type, attributes and a transform, and the graph cooks into a composed stage (`src/lop.rs`, `tests/lop/*.json`, `docs/LOP.md`) | Done | - |
| Stage export from SOPs | Export the display geometry to a stage | Whole display detail exported | Done | - |
| ASCII USD mesh import | Read an ASCII USD mesh | `.usda` meshes only (`src/import.rs`) | Done | - |
| Mesh prim authoring | Full Mesh schema | Mesh prim | Done | - |
| Point instancer authoring | Instancer, clones, prototypes | PointInstancer for point clouds | Done | - |
| Camera authoring | Camera with aperture and clipping | USD Camera | Done | - |
| Light authoring | All USD light types | Sphere, Distant and Dome only | Missing | M |
| Material authoring | One UsdPreviewSurface material | `src/stage.rs` | Done | - |
| Material networks | MaterialX and UsdShade graphs | Material Network with Graph, VEX Surface and VOP Network types, plus MaterialX export; USD stage material networks are not editable (`src/shader.rs`, `src/vop.rs`, `src/shader_export.rs`) | Partial | M |
| Layer composition: sublayers and references | Sublayers and references, with a written rule for which layer wins | The root layer is strongest, then its sublayers in order; a reference maps the referenced default prim onto its target and is weaker than every layer beside it; an over carries no type (`src/lop.rs`, `tests/lop/reference.json`, `sublayer.json`, `merge.json`) | Done | - |
| Flatten and `.usda` round trip | Flatten a stage and write USD text | Flatten composes the stage into one layer, `--lop-flatten <graph.json> <out.usda>` writes it, and the reader reads our own output back identical (`src/lop.rs`, `tests/lop/reference.json`, `sublayer.json`, `docs/LOP.md`) | Done | - |
| Payloads, variants and inheritance arcs | Payloads, variants, inherits, specializes | None: only a sublayer and a reference compose | Missing | L |
| Stage manager | Prim tree editing, activation, visibility | None | Missing | L |
| Instancing controls | Prototypes, native instances, clones | PointInstancer only | Missing | L |
| Render settings LOPs | RenderSettings, RenderProduct, RenderVar | None | Missing | L |
| Hydra delegate selection | Karma, Storm, third-party | None | Missing | XL |
| Binary USD | `.usdc` read and write | `.usdc` crate files via `openusd`, guessed from the extension (`src/lop.rs` `to_usdc`/`parse_usdc`, `read_file`, `write_flat`; tests `every_value_type_round_trips_through_usdc`, `a_stage_with_two_sublayers_round_trips_through_usdc`, `a_reference_round_trips_through_usdc`, `a_truncated_usdc_fails_clearly`) | Done | - |
| Curve, point and volume prims | Native USD schemas | Mesh and PointInstancer only | Missing | L |
| USD animation | Time samples and animation | None | Missing | L |
| Units and up axis | Configurable stage metadata | Fixed Y-up, meters | Missing | S |
| USD Python API | `pxr` modules | None | Missing | L |

## 6. COPs (compositing)

Houdini 20.5 has the legacy COP2 network and the new GPU Copernicus COP
(beta in 20.5, production work continued in 21). Stream has a COP Network SOP
node with an image model of its own (`src/cop.rs`): a picture is a resolution, a
sample depth and a list of planes of float samples, and 18 nodes make or filter
it on the CPU, including CPU Render, Sharpen, VEX Generator and VEX Filter. The
COPs pane previews the output with live per-node thumbnails and writes PNGs.

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| COP network context | Node graph for 2D/3D image layers | One COP Network node holding an ordered graph of 18 image operators: an image has a resolution, an 8-bit or 32-bit float depth and RGBA plus optional depth/mask planes, each a float sample per pixel; the graph saves in scene JSON and the COPs pane shows the output and a live thumbnail per node (`src/cop.rs`, `src/graph.rs`, `src/panes.rs`, `tests/cops.rs`, `docs/COPS.md`) | Done | - |
| Copernicus COP | GPU, 2D+3D, ONNX, slap comp | None | Missing | XL |
| Compositing operators | Over, merge, color correct, blur, key | Composite with Over, Add, Multiply and Screen, straight alpha, opacity and an optional mask input (mask luma times alpha scales foreground alpha); Color/Color Correct with brightness, contrast, gamma and saturation; separable Gaussian Blur; Sharpen (unsharp mask amount and radius); Transform 2D/Transform, Crop, Resize, Merge, Switch and Subnet. No keyer (`src/cop.rs`, `tests/cop/*.json`, `tests/cops.rs`) | Done | - |
| 2D layers and extra planes | Layer types with depth and geometry | An image holds R, G, B, A and any further plane a node adds, so `depth` and `mask` travel through a filter and a Merge; no 3D layer, no geometry and no layer stack with its own transform (`src/cop.rs`, `tests/cop/merge_planes.json`) | Done | - |
| 3D layers with geometry | Layers that carry geometry and a camera | None: every plane is 2D | Missing | L |
| GPU rasterizer | Vulkan geometry rasterizer | None | Missing | L |
| ONNX inference | ML nodes in Copernicus | None | Missing | L |
| Slap comp viewer | Compare renders beside the viewport | None | Missing | M |
| COP VEX | VEX generator and filter | A VEX Generator COP and a VEX Filter COP run one shared VEX snippet per pixel with `$X`, `$Y`, `$W`, `$H`, `$U`, `$V` and `$T`; `@Cd` and `@A` are writable and the filter also reads the original pixel as `@input`; errors show in the COP pane and leave the input image unchanged (`src/cop.rs`, `src/vex/`, `tests/cop/vex_cops.json`, `docs/VEX.md`, `docs/shots/vex-cops/`) | Done | - |
| PNG image input and output | EXR and other image input/output | A File node reads an 8-bit PNG (grey, RGB and their alpha forms, every filter type); ROP File Output, the pane's Write PNG button, CLI `stream cop cook --out` and MCP `stream_cop_cook` write the output PNG; writing then reading gives the samples back within half a level (`src/png.rs`, `src/cop.rs`, `src/main.rs`, `tests/cops.rs`, `tests/cop/file.json`) | Done | - |
| Render COP | Render SOPs into the image network | A Render node renders a SOP node type (Torus, Box, Grid, ...) with Stream's CPU material renderer into an RGBA float image at its Width x Height values (`src/cop.rs`, `src/top.rs`, `tests/cops.rs`) | Done | - |
| EXR, 16-bit and image sequences | Half float and float EXR, 16-bit PNG, `$F` sequences | Pure-Rust EXR writer in `src/exr.rs` writes uncompressed scanline 16-bit half and 32-bit float files in desktop and browser builds. Render ROP node and Render pane hold output pattern, frame range and step; `$F4`/`$F`/`####` patterns expand, existing frames are skipped unless overwrite is on, and each frame prints one progress line. AOVs normal, depth, position, object_id, albedo (and beauty) are written as EXR layer channels in the beauty file or to own per-AOV files. CLI `stream render` and MCP `stream_shot`/`stream_render` expose frames, format, aov, precision and overwrite. `tests/render_output.rs`, `docs/RENDER.md`, `docs/shots/render-output/` | Done | - |
| Composite View pane | Working viewer | The **COP Network** pane shows the output image preview, hover pixel values, plane stats, **Output PNG** field and **Write PNG** button, a live preview thumbnail for every node, the node editor, add menu and output picker (`src/panes.rs`, `src/cop.rs`, `tests/cops.rs`, `docs/COPS.md`) | Done | - |

## 7. CHOPs (channels)

Houdini: a CHOP network for channel data, animation layers, audio, device
input and parameter export. Stream: keyframe curves (`src/anim.rs`) plus a
CHOP Network node with sixteen channel operators, a timeline-evaluated channel
viewer and parameter Export nodes (`docs/CHOPS.md`).

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| CHOP network context | Channel node graph | One CHOP Network node holding an ordered graph of channel operators: every channel has a name, a sample rate and a sample array, compiled into a topological order and cooked over the whole range at once; the CHOPs pane graphs the channels on the timeline and the channel snapshot is saved in scene JSON under `channels` (`src/chop.rs`, `src/graph.rs`, `docs/CHOPS.md`, `tests/chops.rs`) | Done | - |
| Channel operators | Math, filter, lag, noise, count, shift | Sixteen real operators: Constant, Wave (sine, square, triangle, saw), Noise (seeded), LFO (sine, square, triangle, saw), Math (add, multiply, sine, clamp, fit range), Lag, Limit, Merge, Channel Rename, Switch, Resample, Animation, VEX, Export (`src/chop.rs`, `src/panes.rs`, `tests/chop/*.json`, `tests/chops.rs`) | Done | - |
| CHOP node library | About 100 channel operators | Sixteen of them; no Count, Shift, Trim, Sequence, Sort, Record, Hold, Logic, Filter, Cycle, Slope/Trigger are present but no channel editor beyond the channel viewer (`docs/CHOPS.md`) | Missing | M |
| CHOP export to parameters | Drive any parameter from a channel | Export nodes bind a channel to `node.parameter[.x/.y/.z]`; the exported channel takes over the parameter each frame on a resolved copy, the Parameters pane shows a CHOP Exports card, and removing the export restores the parameter's own value. The older `ch("wave")` expression reference still reads published channels (`src/chop.rs`, `src/graph.rs`, `src/panes.rs`, `src/main.rs`, `tests/chops.rs`) | Done | - |
| Animation layers | Layer CHOP and Animation Layer pane | None | Missing | L |
| Audio CHOP | Audio input and analysis | None | Missing | M |
| Device and mocap input | MIDI, OSC, mocap | None | Missing | L |
| VEX CHOP | Run VEX over channels | A VEX CHOP node with a channel declaration line and `VEXpression` runs once per sample with `$T`, `$FF`, `$C`, `$NC`, `$V`, reads input channels by name and modifies, adds or replaces channels; errors show in the CHOP pane and leave inputs unchanged (`src/chop.rs`, `src/vex/`, `docs/VEX.md`, `docs/shots/vex-chops/`) | Done | - |
| Clip and sequence tools | Clip Blend, Sequence, Trigger | None | Missing | M |
| Channel expressions | CHOP local variables and functions | None | Missing | M |
| CHOP constraints | Constraint networks driving channels | None | Missing | M |

## 8. TOPs and the render farm (PDG)

Houdini: PDG work items, schedulers (Local, HQueue, Deadline, Tractor, Python)
and farm management. Stream: a work-item model, fifteen scheduling nodes, and a
local worker-count scheduler with cook-key caching and a log (`src/top.rs`,
`docs/TOPS.md`, `tests/tops.rs`).

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| TOP/PDG network | Work-item graph | A TOP Network SOP node holds a graph of fifteen nodes (Range, File Pattern, File, Geometry, Render, Wedge, Wait for All, Merge, Split, Partition By Attribute, Filter, Sort, Command, ROP Fetch, Subnet) that cooks to work items, with a TOP Network pane (`src/top.rs`, `src/panes.rs`, `tests/tops.rs`) | Done | - |
| Work items and attributes | Typed work items with attributes | An id, state, frame, partition, index, input ids, a text/float/int attribute dictionary, a file list and an exit code. File items carry `file`/`filename`/`index`, Wedge items carry the wedge variable, Geometry and Render add `soppath` and their output `file`; Merge, Wedge and Partition copy attributes downstream (`src/top.rs`, `tests/tops.rs`) | Done | - |
| Dependencies and partitioning | Partitioners, processors, feedback | Wait for All adds dependencies, Split, Wedge, Merge and Partition By Attribute group items and copy upstream attributes, and a topological sort orders work (`src/top.rs`, `tests/tops.rs`) | Done | - |
| Wedging and caching | Parameter wedges and cached results | A wedge makes one branch per value. Every real item stores a cook key (`<cache>/<node>_<id>/cook.key`) hashing node, pattern, output, frame, wedge and attributes; a second cook reports `cached` and runs zero items, and a changed wedge/parameter or missing output runs only the affected items (`tests/tops.rs`, `src/top.rs` unit tests) | Done | - |
| Local scheduler | In-process and out-of-process local jobs | Thread-backed worker count (`--workers`, pane Workers 1-16, MCP `workers`): dependency-ready items run in parallel chunks, with states waiting, cooking, done, failed, cached and skipped. Real work: OBJ geometry writing, CPU PNG renders, file scans, shell commands and ROP fetches. Writes `<cache>/top.log` or `--log` (`src/top.rs`, `tests/tops.rs`) | Done | - |
| Render scheduler pane | Queue and monitor renders | The TOP pane lists items with state, frame, partition, index and attributes, counts of every state, workers, Cook/Plan, log path, and the selected item's inputs, exit code, log and files; the separate **Queue** pane lists local farm jobs with state badges, priority, chunk progress, dependencies, actions, the selected job's chunks and workers (`src/panes.rs`, `src/farm.rs`, `docs/CONTROLS.md`, `docs/FARM.md`, `docs/shots/farm/`) | Done | - |
| Parallel local jobs | Core and thread counts | Worker count 1-16 runs dependency-ready items on `std::thread::scope` worker chunks; the local render farm adds out-of-process `stream worker` processes claiming chunks from `stream farm serve` over HTTP JSON (`src/top.rs`, `src/farm.rs`, `tests/tops.rs`, `tests/farm.rs`) | Done | - |
| Feedback loops | Feedback and upstream dependency | None | Missing | M |
| Priorities, retries and item limits | Job priority, retries, cascade | TOP work items have no per-item priority, retry or cascade limit; the local render farm has job priorities, dependencies, pause/resume/cancel and retry of failed chunks (`src/farm.rs`, `docs/FARM.md`) | Missing | M |
| HQueue scheduler | Houdini's free farm | None | Missing | L |
| Deadline and Tractor schedulers | Commercial farm integration | None | Missing | L |
| Python scheduler | Custom Python scheduler | None | Missing | M |
| PDG Python API | `pdg` module and Python nodes | None | Missing | L |
| Path mapping and data layers | PDG path map and data layer panes | None; one cache folder per graph | Missing | M |
| Render gallery | Background renders with thumbnails | None | Missing | M |
| Distributed farm | Workers across machines | None; one machine | Missing | XL |

## 9. Materials and shaders

Houdini: Karma CPU and XPU, MaterialX, VOP shader networks, VEX shaders, a
Vulkan viewport and an OpenGL option. Stream: a graph of 17 shading nodes that
run per pixel (`src/shader.rs`), a VEX Surface with optional bounded VEX
Displacement on the same Material Network node (`src/vex/`), a CPU ray tracer
that shades SOP geometry and a LOP stage through it (`src/matrender.rs`),
per-vertex colour and one viewport image texture.

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| Material network context | MAT/VOP shader graphs | A MAT context: a Material Network SOP node holds a shading graph, `src/shader.rs` compiles it to an ordered program of 17 node kinds and a Material Network pane edits it (`tests/mat/`, `src/mat_scenarios.rs`) | Done | - |
| Per-vertex colour shading | `Cd` | `geometry.colors` | Done | - |
| One image texture | Sample one image texture through UV | One PNG/PPM through `uv` | Done | - |
| USD Preview Surface | UsdPreviewSurface export | A `Material` prim with a `Shader` prim, `outputs:surface` and the diffuse colour, roughness, metallic, specular, emission and opacity inputs (`tests/mat/stage_two_materials.json`) | Done | - |
| Material binding | `material:binding` and a renderer that walks the stage | Assign Material writes the relationship and the renderer shades each prim with its own material, or with the default when it has none (`tests/mat/stage_two_materials.json`) | Done | - |
| Principled BRDF | Principled and Karma materials | Base colour, roughness, metallic, specular, emission and opacity: Lambert diffuse and a GGX specular lobe with Schlick Fresnel (`tests/mat/metallic_highlight.json`) | Done | - |
| Normal maps and bump | Normal maps and bump | A Normal Map node from a tangent-space colour, and a Bump node that tilts the normal from the height gradient (`tests/mat/normal_map.json`, `tests/mat/bump_tilt.json`) | Done | - |
| MaterialX | `.mtlx` and MtlX VOPs | `stream shader export --mtlx out.mtlx` exports Graph and VOP Network materials as MaterialX 1.38: used nodes, `<image>` references with wrap/tiling/offset, `<normalmap>`, `<texcoord>` for uv/uv2, `<standard_surface>`, `<surfacematerial>` and root `<output>`, validated by a parser; inline images are written beside the file; no MaterialX import (`src/shader_export.rs`, `tests/shader_textures.rs`, `docs/TEXTURES.md`) | Partial | M |
| Texture sampling in a shader | File and texture nodes in a shader | Texture VOP reads real PNG/JPG files and data-URI/base64 images in the browser build, with uv/uv2 selection, repeat/clamp/mirror wrap, tiling, offset, optional tangent-space normal-map mode and strength; bilinear sampling; magenta placeholder and clear error on missing images; renderer, Scene View overlay, material preview and VOP canvas thumbnail show the same image (`src/texture.rs`, `src/vop.rs`, `src/vex/stdlib.rs`, `tests/shader_textures.rs`, `docs/TEXTURES.md`) | Done | - |
| Displacement | Displacement and subdivision | VEX Displacement on the same Material Network node: a snippet writes `@P` along `@N`, runs before shading in `matrender`, and the delta is clamped to the bounded Displacement Scale (maximum 1.0); no subdivision (`src/vex/`, `src/shader.rs`, `src/matrender.rs`, `docs/MATERIALS.md`) | Done | - |
| IOR glass and refraction | Glass, IOR and transmission | None | Missing | L |
| Subsurface scattering | SSS | None | Missing | L |
| Sheen, clearcoat and thin film | Extra reflection lobes | None | Missing | M |
| Layered materials and masks | Layer and mask inputs | None | Missing | L |
| Shading node set depth | Subnets, ramps, light path, AO, wireframe | 17 graph node kinds plus a VOP Network with 45 kinds including UV, Texture, Subnetwork and shading VOPs; no light path, AO or wireframe node | Partial | L |
| Texture projections | UV, triplanar, cylindrical | UV and uv2 sets; UV Texture SOP writes uv/uv2 plus a tangent/bitangent frame from UV derivatives; no triplanar or cylindrical projection (`src/sop_deform2.rs`, `tests/shader_textures.rs`) | Partial | M |
| Per-prim material overrides | Material variants and overrides | None | Missing | M |
| Material library | Material palette and asset browser | Eight Color SOP swatches (`src/panes.rs`) | Missing | L |
| Karma CPU | Production path tracer | A CPU ray tracer (`src/matrender.rs`): one ray per pixel, two directional lights, no global illumination | Missing | XL |
| Karma XPU | GPU and CPU hybrid renderer | None | Missing | XL |
| Hydra delegate | Render delegate interface | None | Missing | XL |
| Vulkan viewport | Houdini's Vulkan renderer | wgpu rasterizer (`src/viewport.rs`) | Missing | L |
| OpenGL viewport option | Houdini GL | None; wgpu chooses a backend | Missing | M |
| Scene View preview sharpness | Live shaded viewport that stays sharp at 100 %, 125 % and 150 % display scale and at browser zoom | The Scene View live CPU preview overlay renders at the pane's physical pixel size (`panes::preview_render_size`, width capped at 2048, aspect kept) instead of a fixed 240 px wide buffer, with a half-size draft while the camera moves (`panes::preview_draft_size`, 240 to 512 px) and the full size 0.18 s after it settles; the browser build keeps the canvas backing store at CSS size x `devicePixelRatio` (`web.rs::keep_canvas_sharp`); wgpu draws `display_curves()` and the CPU still renderer draws them as ribbons. Tests `panes::tests::{preview_render_size_matches_the_pane_physical_pixels, preview_render_size_caps_huge_panes_and_survives_bad_input, preview_draft_stays_between_240_and_512_pixels_while_moving}`; before and after shots in `docs/shots/viewport-hidpi/` and `docs/shots/uv-bake/` | Done | - |
| Viewport shadows and AO | Shadows, AO, environment light | wgpu viewport has fixed key/fill only; the CPU preview overlay for VEX materials and VEX lights traces scene-light shadow rays, with no ambient occlusion or environment lighting | Missing | M |
| Texture formats | EXR, HDR, RAT, PIC | PNG and PPM only | Missing | M |

## 10. Render output

Houdini: ROP networks, Mantra, Karma, husk, EXR/deep output, motion blur, DOF,
render products and farm rendering. Stream: one CPU still renderer writing a
PNG, with five AOV buffers in memory (`src/render.rs`, `src/headless.rs`).

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| Still renderer | A camera-ray still renderer | CPU ray caster (`src/render.rs`) | Done | - |
| Path tracing | Secondary bounces in a renderer | CPU path tracer, up to 16 bounces | Done | - |
| Denoiser | Noise denoiser | Edge-aware denoiser | Done | - |
| AOV buffers | Utility AOV buffers | Normal, depth, albedo, UV | Done | - |
| PNG output | Many formats | PNG | Done | - |
| Render settings | Resolution, samples, camera | Real resolution, samples and camera FOV (`src/render.rs`, `render::different_fovs_give_different_images`, `render::more_samples_changes_the_image`) | Done | - |
| Depth pass | Depth AOV | Normalised depth EXR (`src/render.rs`, `render::depth_is_normalised_and_linear`) | Done | - |
| Output naming and folders | `$F` sequences, folders | `name.####.exr`, folder creation (`src/headless.rs`, `headless::render_scene_creates_folders_and_writes_png`) | Done | - |
| ROP network | Output node graph | None | Missing | L |
| EXR output | EXR, multilayer | Half-float RGB EXR write and read (`src/imageio.rs`, `imageio::exr_round_trips_floats`) | Done | - |
| Deep output | Deep EXR | None | Missing | L |
| Motion blur | Camera and object blur | Animated geometry sampled inside the shutter (`tests/camera_effects.rs`) | Done | - |
| Depth of field | Physical camera DOF | Thin-lens focus distance, f-stop, focal length and sensor size (`tests/camera_effects.rs`) | Done | - |
| Adaptive sampling | Variance-based sampling | Fixed sample count | Missing | M |
| Render products and versions | Render Product/Var LOPs, versioning | One beauty file | Missing | M |
| husk standalone renderer | Command-line USD render | `--render` on a Stream scene | Missing | L |
| Render farm | HQueue and PDG | Local render farm in `src/farm.rs`: `stream farm serve` runs an in-memory HTTP/1.1 JSON queue over TCP, `stream worker --server host:port` claims chunks and renders frames with the headless CPU renderer, `stream farm submit/list/status/pause/resume/cancel/retry` and MCP `stream_farm_*` tools drive it, and the **Queue** pane shows jobs, chunks, workers and actions (browser build: local in-browser queue only). No HQueue/Deadline/Tractor, PDG integration, auth/TLS, heartbeats, persistent queue or automatic reclaim of chunks from dead workers (`docs/FARM.md`, `tests/farm.rs`, `docs/shots/farm/`) | Done | M |
| Background renders | Render gallery | None | Missing | M |
| HDR environment light | Dome light with `.hdr`/`.exr` equirectangular maps and luminance importance sampling | Equirectangular Radiance `.hdr` and OpenEXR `.exr` (uncompressed, RLE, ZIPS, ZIP float RGB) loading in pure Rust for desktop and wasm; Light/ObjLight `Env map`, `Env intensity`, `Env rotation`, `Env tint`; 2D luminance CDF with solid-angle row weights; CPU path tracer environment NEE + diffuse BSDF MIS; simple sky/sun shading in the wgpu viewport, material preview and direct renderer; file picker with inline browser references; clear errors and Color/Intensity fallback (`src/envmap.rs`, `src/render.rs`, `tests/env_light.rs`, `docs/LIGHTS.md`, `docs/shots/env-light/`) | Done | - |
| Physical camera | Exposure, ISO, shutter | FOV and look-at only | Missing | M |
| Light types and intensity units | Point, spot, distant, area and ambient lights with physical units | Point, Spot (cone angle, penumbra, falloff), Distant, Area (Rect/Disk with width/height), Ambient and constant Environment; intensity units Intensity, Watts and Lumens (`683 lm = 1 W`); CPU renderer, path tracer, material preview and wgpu viewport agree (`tests/lights.rs`, `docs/LIGHTS.md`) | Done | - |
| Light linking | Per-light light linker collections | Include/Exclude node patterns (`*`, `?`, title or `/obj/title` path; exclude wins) baked as `light_link_mask` per source object and respected by direct renderer, path tracer, VEX material preview and viewport (`tests/lights.rs`, `src/graph.rs`, `docs/LIGHTS.md`) | Done | - |
| Light sampling | Importance sampling | Per-light area/disk/rect sampling; environment maps use a 2D luminance importance table with MIS against diffuse BSDF sampling in the path tracer; no general light-tree or specular MIS | Partial | M |
| Volumetrics | Volumes in render | None | Missing | XL |
| Displacement | Render-time displacement | None | Missing | L |
| Render instancing | Packed and native instances | Point instancer export only | Missing | M |
| Caustics | Photon and caustic options | None | Missing | L |

## 11. Animation and keyframes

Houdini: keyframes, graph/dopesheet/table editors, channel groups, animation
layers, CHOP export, constraints and APEX animation. Stream: keyframes,
smoothstep interpolation, a channel graph, a dope sheet and parameter
expressions (`src/anim.rs`, `src/panes.rs`).

Cook time per frame on the twist scene (24 frames, 40x40 grid): 1.19 ms with
animation, 0.059 ms without.

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| Keyframes on any parameter | Scalar and vector channels | `src/anim.rs` (`anim::tests::constant_linear_smooth_at_midpoint`, `key_added_and_removed`, `value_outside_range_holds_end_value`, `one_key_holds_everywhere`) | Done | - |
| Playbar, range and FPS | Transport, In/Out, FPS | `src/app.rs` (`anim::tests::playback_600_frames`) | Done | - |
| Channel graph editor | Graph view with curves | Animation Editor: channel list (a vector parameter as one vector channel), key list, key editor, curve canvas with tangent handles and timeline range | Done | - |
| Vector channel keys | Vector keys set X, Y and Z together | `anim::VectorChannel` groups a vector parameter's three channels; shared vector keys set, move, delete and change mode on X, Y and Z together and are edited as one key in the Animation Editor (`src/anim.rs`, `src/panes.rs`, `anim::tests::vector_channel_*`, `chop-animation` scene) | Done | - |
| Dope sheet | Key sheet with drag and trim | Dope Sheet pane | Done | - |
| Smooth interpolation | Interpolation between keys | Smoothstep only (`anim::tests::constant_linear_smooth_at_midpoint`) | Done | - |
| Bezier handles and interpolation modes | Editable handles, constant/linear/bezier | Constant, linear and smooth modes on each key (`src/anim.rs`, `anim::tests::constant_linear_smooth_at_midpoint`) | Done | - |
| Channel groups and colors | Grouped channels | None | Missing | S |
| Table view | Numeric key table | None | Missing | M |
| Animation layers | Weighted layers and layer keys | None | Missing | L |
| CHOP export | Channels driving parameters | Export CHOP nodes drive node parameters each frame and restore own values when removed (`tests/chops.rs`); a wave into a Transform's Translate through `ch("wave")` still cooks at frames 1 and 12 (`tests/chop/two_frames.json`); the Animation CHOP reads the app's own keyframes (`tests/chop/animation_keys.json`) | Done | - |
| Constraints and parenting | Parent, blend, constraint networks | None | Missing | L |
| APEX Animate and ragdoll | APEX animation, ragdoll, pose mirror | None | Missing | XL |
| Motion paths | Editable motion path | None | Missing | M |
| Time warp and retime | Time warp, retime, playback modes | None | Missing | M |
| Copy, paste and scale keys | Key editing operations | Add and delete a key only | Missing | S |
| Audio sync | Audio playback and sync | None | Missing | S |

## 12. UI

Houdini: ten-plus node contexts and about forty panes. Stream: one context
(SOP) and eleven panes (`Pane` in `src/app.rs`, `src/panes.rs`).

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| SOP network editor | Full network editor | `src/network.rs` | Done | - |
| Node info window | Node Info Window | Hover card | Done | - |
| Network bookmarks | Saved views | Pan and zoom bookmarks | Done | - |
| Sticky notes and network boxes | Both | `src/graph.rs` | Done | - |
| Parameter pane and floating parameters | Both | `src/panes.rs` | Done | - |
| Spare parameters | User parameters | Named scalars | Done | - |
| Parameter expressions UI | Expression editor | Inline expression fields | Done | - |
| Dope sheet pane | Yes | New pane | Done | - |
| UV view pane | UV viewport | New pane | Done | - |
| Tree view | Scene tree | `src/panes.rs` | Done | - |
| Geometry spreadsheet | Point/prim/detail tables | Detail, points, vertices, edges | Done | - |
| Material palette | Material library | Eight swatches that add a Color SOP | Missing | M |
| Composite View pane | Working viewer | Empty placeholder | Missing | M |
| Motion FX View pane | Simulation viewer | Empty placeholder | Missing | M |
| Status bar | Yes | Yes | Done | - |
| Undo and redo | Yes | Yes | Done | - |
| Quad view | Yes | Yes | Done | - |
| Component selection | Five modes | Five modes | Done | - |
| Radial menu | Yes | Yes | Done | - |
| Tool palette and shelf | Yes | Shelf tabs | Done | - |
| OBJ context | Object network | Object nodes with parenting, transforms, geo SOP networks, xform, merge, instance, null, cam and light; cook and export the assembled scene (`src/nodes.rs`, `src/graph.rs`) | Done | - |
| DOP context | Simulation network | DOP Network pane lists objects with mass, speed, lifetime and position, each microsolver in chain order with only its own parameters, and play, pause and step (`src/panes.rs`, `src/dop.rs`) | Done | - |
| POP context | Particle network | POP Network pane lists the particle count and a table of id, group, age, life, speed and position, each POP node in chain order with only its own parameters, and play, pause and step (`src/panes.rs`, `src/pop.rs`) | Done | - |
| VOP context | Shader and VEX networks | A VOP Network pane: the printed result, the node list, the selected node's type, parameters and wires, the outputs and an add node menu (`src/panes.rs`, `src/vop.rs`) | Done | - |
| TOP context | Work item network | A TOP Network pane: the work items with their state, frame, partition, index and attributes, the counts of every state, the workers field, Cook and Plan buttons, log path, the selected item's attributes, inputs, exit code, log and files, the node list, the selected node's type, name, text and values (`src/panes.rs`, `src/top.rs`, `tests/tops.rs`) | Done | - |
| MAT context | Shading network | A Material Network pane: a shaded sphere preview of the graph, the node list with each node's wires, the selected node's type, name, inputs and values, and the value that node gives at a point on the preview sphere (`src/panes.rs`, `src/shader.rs`, `src/matrender.rs`) | Done | - |
| LOP context | USD stage network | A LOP Network pane: the flattened prim list with each prim's attributes, the layer count and cook times, the node list, the selected node's paths, values and wires, an add node menu and the flattened `.usda` text (`src/panes.rs`, `src/lop.rs`) | Done | - |
| ROP context | Output network | None | Missing | L |
| CHOP context | Channel network | A CHOP Network pane: the printed channels with their rate and samples, the node list, the selected node's type, channel name, values and wires, VEXpression and channel declaration fields with a `No error` or error line for a VEX node, the output node, an add node menu and the exported channel names (`src/panes.rs`, `src/chop.rs`) | Done | - |
| COP context | Image network | A COP Network pane: the cooked picture as a preview with its resolution, depth and plane list, the value under the cursor, every plane's min, max and mean, the files a ROP wrote, an Output PNG field with Write PNG, the graph list with a live preview thumbnail per node, the selected node's name, text, values and wires (including Composite's mask input), an add node menu and the output node (`src/panes.rs`, `src/cop.rs`, `tests/cops.rs`) | Done | - |
| APEX context | Rig and animation graph | APEX joints, parenting, rest and local transforms, skinning, clips, pose and cook (`src/graph.rs`) | Done | - |
| Node recipes | Quick node presets | None | Missing | M |
| Bundle list | Named bundles | A **Bundles** pane and named `NodeBundle` sets matched by name/type patterns (`*`, `?`, `!`, `name:`, `type:`) plus explicit nodes, saved in scene JSON; selected nodes persist in scene `selection`; usable from CLI `stream bundle`/`stream parm --bundle`, MCP bundle tools and Python `hou.nodeBundle`/`nodeBundles`/`addNodeBundle` (`src/graph.rs`, `src/panes.rs`, `src/main.rs`, `src/hou.py`, `tests/bundles.rs`) | Done | - |
| Take list | Takes | None | Missing | M |
| Render scheduler pane | Queue monitor | The **TOP Network** pane monitors TOP work items (state, frame, partition, attributes, counts, worker count, log path, run controls, `src/panes.rs`, `src/top.rs`, `tests/tops.rs`); the **Queue** pane monitors local render farm jobs, chunks, workers and actions (`src/panes.rs`, `src/farm.rs`, `docs/FARM.md`) | Done | - |
| Performance monitor | Profile and timings | None | Missing | M |
| Python panel | Custom panels | Python panel tabs in the pane **+** menu under **Python panels**; layout stored as `python:<name>` in scene `layout`; error pane for failing scripts (`src/app.rs`, `src/panes.rs`, `docs/PANELS.md`) | Done | - |
| PDG path map and data layer panes | PDG panes | None | Missing | L |
| Asset browser | HDA and material assets | None | Missing | L |
| Context view | Mini context map | None | Missing | S |
| Handle list | Handle manager | None | Missing | S |
| Houdini hotkey coverage | 68 documented rows | 25 exact and 9 partial (README table) | Missing | L |

## 13. HDA, custom nodes and the plugin SDK

Houdini: HDA/OTL assets with type properties and help, Python-defined nodes and
states, the C++ HDK, SOHO and Houdini Engine. Stream: Subnet assets with a
promoted parameter interface saved as JSON (`src/hda.rs`).

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| Promoted parameter interface | HDA parameters | Types, ranges, defaults, bindings | Done | - |
| Asset save and load | HDA/OTL libraries | `.streamhda` JSON file | Done | - |
| Parameter interface editor | Type properties | `hda_editor` in `src/panes.rs` | Done | - |
| Embedded help | Per-parameter and asset help | None | Missing | S |
| Type properties and labels | Tabs, groups, conditions | Flat list only | Missing | M |
| Asset library and versioning | Asset manager | None | Missing | L |
| Python-defined node types | Python SOP and hdaModule | None | Missing | L |
| Python viewer states | Interactive tools and handles | Only built-in viewport tools | Missing | XL |
| HDK C++ SDK | Custom SOP/DOP/ROP nodes | None | Missing | XL |
| Custom viewport hooks | GUI_PrimitiveHook and scene hooks | None | Missing | XL |
| SOHO scripted output | Scripted render output | None | Missing | L |
| Houdini Engine and HAPI | Embed Houdini in other apps | None | Missing | XL |
| SessionSync | Houdini Engine session | None | Missing | XL |

## 14. File formats

Houdini: native bgeo/geo, USD, Alembic, FBX, OBJ, glTF, image formats and
simulation caches. Stream: seven import paths and three geometry export paths.

| Item | Houdini | Stream | Status | Size |
| --- | --- | --- | --- | --- |
| OBJ import | Yes | `src/import.rs` | Done | - |
| STL import | ASCII and binary | `src/import.rs` | Done | - |
| glTF and GLB import | Yes | `src/import.rs` | Done | - |
| FBX mesh import | Import FBX mesh geometry | ASCII and binary meshes | Done | - |
| ASCII USD import | Import an ASCII USD mesh | `.usda` meshes | Done | - |
| OBJ export | Export OBJ geometry | `src/nodes.rs::to_obj` | Done | - |
| ASCII USD export | Yes | `src/stage.rs` | Done | - |
| Scene JSON | Houdini .hip | Stream scene JSON | Done | - |
| PNG output | Yes | `src/png.rs` | Done | - |
| PNG and PPM texture read | Yes | `src/render.rs` | Done | - |
| bgeo and gzip bgeo.sc | Native Houdini geometry | Houdini 13+ binary JSON polygon geometry read and written in `src/bgeo.rs`: mixed `Polygon_run` polygons, float/int/vector3/colour/string attributes on point, vertex, primitive and detail scopes, point and primitive groups; File SOP import, CLI `--bgeo`, MCP `stream_export bgeo`, browser Import Model and Export BGEO (`docs/BGEO.md`, `tests/bgeo.rs`). `.bgeo.sc` is gzip here (Houdini 13+ uses Blosc for `.sc`), so plain `.bgeo` is the Houdini-readable output; no `.geo` text, classic PGEOMETRY, PolySoup, curves, volumes or packed primitives; not opened in Houdini itself | Done | M |
| Alembic | `.abc` in and out | None | Missing | L |
| Binary USD | `.usdc` | `.usdc` crate files via `openusd`, guessed from the extension (`src/lop.rs` `read_file`/`write_flat`) | Done | - |
| USDZ | `.usdz` | None | Missing | M |
| VDB | `.vdb` | None | Missing | XL |
| EXR images | Half float and float EXR | Half-float EXR read and write (`src/imageio.rs`, `imageio::exr_round_trips_floats`) | Done | - |
| HDR images | HDR | None | Missing | M |
| JPEG images | JPEG | Quality JPEG read and write (`src/imageio.rs`, `imageio::jpeg_round_trips_loosely`) | Done | - |
| TIFF, RAT and PIC | TIFF, RAT, PIC | None | Missing | M |
| DOP simulation cache | `.sim` | JSON `dop.NNNN.dop` state files, one per frame, written and read by the DOP Network node; not Houdini's binary format (`src/dop.rs`, `tests/dop/resume.json`) | Done | - |
| FBX export | Yes | None | Missing | L |
| glTF export | Yes | Geometry glTF/GLB export with packed instancing, normals, TEXCOORD_0/TEXCOORD_1, PBR material, embedded PNG base-colour and normal textures, wrap samplers and KHR_texture_transform for tiling/offset; static geometry only, no animation or skinning (`src/geometry_types.rs`, `src/shader_export.rs`, `tests/shader_textures.rs`) | Partial | M |
| DXF and RIB export | Yes | None | Missing | M |
| Image sequences | Yes | Single PNG per render | Missing | M |

---

## Build order

The order is chosen by daily use and by what unblocks the most later work.

| Phase | Work | Why it is here | Size |
| --- | --- | --- | --- |
| 1 | Complete VEX: control flow, arrays, types, geometry queries, POP/DOP/CHOP/COP/CVEX contexts, then VOPs | VEX is used in every context and is the cheapest way to make the existing SOPs much deeper | 4-6 turns |
| 2 | Python 3.11 with HOM, Python SOP, Python parameter expressions, hython | Python is the second most used tool and unlocks scripting, pipelines and custom tools | 5-7 turns |
| 3 | Simulation depth: constraints, POP node library, full RBD/Vellum/FLIP/Pyro/MPM | The DOP and POP networks hold state and a chain, but they have no constraints, six POP nodes out of about seventy, and one solver per object kind | 8-12 turns |
| 4 | USD: LOP network, layers, composition, stage manager, USD animation, render settings | The stage export is a dead end today; an editable stage is the pipeline backbone | 6-8 turns |
| 5 | Materials and render output: VOP/MaterialX shaders, more render AOVs, EXR, motion blur, DOF | Rendering quality is limited by fixed shading and PNG-only output | 5-7 turns |
| 6 | COPs: compositing network and layer compositing | Needed for slap comps and texture work; not required before shading and render are real | 4-6 turns |
| 7 | CHOPs and animation layers | Animation needs channel data and layers; it depends on Python and the DOP/CHOP data model | 4-6 turns |
| 8 | TOPs and the farm: PDG work items, local and HQueue schedulers, caching | The local render farm queue (HTTP JSON server, `stream worker` processes, Queue pane, priorities, dependencies, pause/resume/cancel/retry) is shipped in `src/farm.rs`; what remains is PDG integration, HQueue/Deadline/Tractor schedulers, persistent queue storage, heartbeats/leases and auth/TLS | 5-7 turns |
| 9 | HDA depth and the SDK: type properties, Python states, HDK plugins, Houdini Engine | Extensibility needs the earlier contexts and a stable node model | 7-10 turns |
| 10 | File formats and UI parity: bgeo, Alembic, EXR, remaining panes and hotkeys | Broad but lower value than the systems above | 3-5 turns |

## Bottom line

| Area | Done | Partial | Missing |
| --- | --- | --- | --- |
| SOPs | 23 | 4 | 9 |
| DOPs and simulation | 20 | 0 | 14 |
| VEX | 24 | 1 | 0 |
| Python and expressions | 12 | 0 | 9 |
| LOPs and USD | 10 | 1 | 10 |
| COPs | 8 | 0 | 5 |
| CHOPs | 4 | 0 | 7 |
| TOPs and the farm | 7 | 0 | 9 |
| Materials and shaders | 10 | 3 | 13 |
| Render output | 15 | 1 | 11 |
| Animation | 7 | 0 | 9 |
| UI | 30 | 0 | 12 |
| HDA and SDK | 3 | 0 | 10 |
| File formats | 15 | 1 | 8 |
| **Total** | **188** | **11** | **126** |

Total rows: **325**. Done: **188**. Partial: **11**. Missing: **126**.

The five largest gaps in plain terms:

1. DOP,
   POP, FEM, VOP, CHOP, LOP, COP, MAT and TOP exist as one SOP node each, with
   their own objects, particles, bodies, node graphs, channel graphs, USD
   stages, image graphs, shading graphs or work item lists, not as separate
   graph contexts.
2. VEX has types, structs, control flow, arrays, dictionaries, functions,
   strings, geometry queries, geometry creation and four SOP run modes, plus
   POP Wrangle, a POP VOP network that compiles to VEX, a VEX Microsolver
   in the DOP chain, a VEX CHOP, VEX Generator and Filter COPs, a CVEX SOP
   runner, VEX Surface plus Displacement shaders in the material system and VEX
   light and shadow shaders on the Light and Light Object nodes. A register
   bytecode compiler and VM (VCC) is an opt-in second path for those VEX nodes
   while the interpreter remains the default; VEX CHOP stays interpreter-only
   and there is no native machine-code backend. The VOP Network SOP compiles
   its graph to VEX and runs it through the shared engine.
3. Python has a HOM subset that can build, wire, save and load scenes from
   hython, an interactive REPL, Python SOP, parameter expressions, the three
   startup scripts and `stream.panels` custom panels with two examples. Panel
   widgets are immediate-mode egui controls, not Qt or HOM panel objects. There
   are no viewer states, PDG or Houdini Engine, and `hipFile` uses Stream
   scene JSON, not `.hip` files.
4. Most standalone solvers are single SOPs with no constraints; the cloth
   solver has structural and bend constraints and pin sets, the fluid solver is
   SPH particles with a surface mesh, and the rigid solver has fractured pieces
   with glue bonds, a ground plane and a sphere collider. The DOP network
   has no constraints, no gas fields, one solver per object kind and a VEX
   microsolver but no volume data for it to run over, and the POP network has
   eight nodes, a VEX Wrangle and a VOP network, but no particle collision.
5. Materials are a graph of 17 nodes plus a VOP Network with file textures,
   UV sets and normal maps, a VEX Surface with bounded VEX Displacement, and
   MaterialX export, but there is no MaterialX import, no IOR glass, no
   subsurface, no layers and no Karma-class renderer; output is still PNG
   only.

## Cross-surface workflow and production-pipeline parity

The node/network inventory above remains the detailed feature ledger. This section defines parity across desktop, browser, CLI, Python/HOM subset, MCP and interchange formats. A node with a Houdini-like name is not workflow parity.

### Status and evidence rules
- **Done:** exact scope is implemented and has reproducible repository evidence.
- **Partial:** subset exists; list missing semantics, limits or contexts.
- **Missing:** no usable equivalent in declared scope.
- **Unverified:** docs/tests do not establish claim.
- **Different by design:** Stream uses another architecture; explain user-visible consequence.

Matching names, successful compile or panel screenshot are insufficient evidence.

### Surface contract

| Surface | Responsibility | Required evidence |
|---|---|---|
| Native desktop | Graph authoring, viewport, playbar, parameter editing, network navigation, simulation, projects | Real interaction, state/undo, cooking, persistence and screenshots |
| Browser/WASM | Browser graph editor and supported viewport/panels | Real browser automation, console checks, file picker/download, responsive checks |
| CLI | Headless scene creation/edit/cook/render/import/export, automation and batch | Same core semantics, deterministic output, machine-readable errors |
| Python/HOM subset | Scene construction/inspection, expressions, Python SOP, custom panels | API contract tests, script lifecycle and explicit unsupported HOM/Qt APIs |
| MCP | Agent operations | Tool schema/default/result/error parity with shared command/core |
| Interchange | BGEO, OBJ and documented geometry/material/scene formats | Exact attributes, units, axes, compression and independent-reader validation |
| Renderer | Viewport and render outputs | Separate preview, headless render, passes, colour management and formats |

### End-to-end workflows

| Workflow | Required lifecycle | Evidence |
|---|---|---|
| SOP modeling | Create geometry → wire nodes → edit → cook → inspect attributes → save/reopen → export | Node/evaluation tests, round trip and independent geometry validation |
| Attributes | Create/read/write → preserve class/type/name → downstream use → export | Point/vertex/primitive/detail tests and type-preserving format round trip |
| VEX/VOP | Edit → compile/validate → execute in declared context/run-over → inspect error → save | Parser/compiler/interpreter, context binding and deterministic fixtures |
| Simulation | Configure solver/inputs → frame range/seed → cook/cache → scrub/play → resume/invalidate → export | Determinism, cache invalidation, continuity, cancel/recovery tests |
| Animation/CHOP | Channels/keys → curve edit → export channels to parameters → scrub/play → save | Sampling, interpolation, time/frame conversion and persistence tests |
| Materials | Build graph → assign geometry → textures/UVs → preview → export | Shader tests, path handling, UV/material validation and external inspection |
| USD/LOP | Stage/prim hierarchy → properties → save/export → inspect | USD schema tests and independent reader; composition/render limits explicit |
| COP | Image graph → evaluate → inspect channels → save/export | Pixel/channel/colour-space tests |
| TOP/PDG | Work-item graph → schedule → execute → logs/results → retry/cancel | Stable identity, failure isolation, retry/cancel and output validation |
| Python | Run API/script → query/mutate scene → save → reopen in editor | API tests, subprocess tests, path/security tests |
| Browser | Open → edit/cook → save/download → reload/import | Real-browser interaction and download validation |

### Desktop/browser/CLI/Python/MCP matrix

| Capability | Desktop | Browser | CLI | Python/HOM | MCP |
|---|---|---|---|---|---|
| Project lifecycle | Native workflow | Picker/download or documented storage | Explicit paths | Supported scene API | Supported tools |
| Graph editing | Full editor | Browser-supported subset | Scriptable operations listed in CLI | HOM subset | Listed tools |
| Parameter edit | Inspector | Browser inspector | Flags/commands | Expressions/API | Tool arguments |
| Cook/evaluate | Interactive | Browser-safe path | Headless | Scripted where documented | Shared command |
| Undo/redo | Editor history | Only if implemented | Not assumed | Not assumed for scripts | Not assumed |
| Viewport | Native wgpu | Web renderer/fallback | Headless output | No Qt viewport claim | No interactive viewport claim |
| Simulation/cache | Interactive controls | Browser-supported path | Batch/cache commands | Documented API | Shared commands |
| File I/O | Native dialog/drag-drop | Picker/download | Explicit paths | Supported API | Bounded paths |
| Extensibility | Plugins/panels | Browser-safe subset | Supported scripts/plugins | Python panels/API | MCP server |

Detailed node/network rows elsewhere take precedence. Replace generic wording with exact node families/options/formats when adding a capability. Unexercised cells are Unverified.

### Data, determinism and interchange

- Node IDs, connections, parameter values, network context and metadata survive save/load; invalid connections fail clearly.
- Dependency order, dirty propagation, cache keys, frame/time context and error propagation agree across front ends.
- Point, vertex, primitive and detail attributes remain distinct; scalar/vector/integer/string/colour types and groups are not silently coerced/dropped.
- Units, axes, frame rate, time units, colour space and transform order are explicit at interchange boundaries.
- Simulation cache identity includes every result-affecting input; changed inputs invalidate stale frames.
- Distinguish Stream scene JSON from Houdini .hip, BGEO from BGEO.SC compression, and MaterialX/USD interchange from full Houdini compatibility.
- Enumerate implemented HOM APIs and signatures. Do not claim unsupported Qt panels, viewer states, HDK or Houdini Engine.
- State which renderers, passes, lights, materials, volumes and output formats are production implementations versus previews/placeholders.

### Reference scope and gap accounting

Use official SideFX documentation and release notes, not screenshots or third-party node lists. Keep Houdini version and audit date explicit. On version change, review release notes, add newly documented capabilities before changing counts, separate new Houdini features from Stream improvements, and recalculate counts using reproducible scripts/table rows. Never claim 100% using a denominator that omits networks, workflows, APIs or production capabilities in the declared scope.

### Audit checklist

- [ ] All ten network contexts accounted for; distinguish a standalone SOP node from a full network context.
- [ ] Every node row states inputs, outputs, parameters, data types, context and limits.
- [ ] Desktop and browser behavior tested separately.
- [ ] CLI/MCP traced to shared core; differences listed.
- [ ] Python/HOM coverage enumerated without implying full HOM/Qt compatibility.
- [ ] Simulation, animation, caching and work-item failure/recovery tested.
- [ ] Import/export formats have schema, round-trip and independent-reader evidence where possible.
- [ ] Reference version, audit date, counts and counting method reproducible.
- [ ] Roadmap gaps link to missing rows; Done rows link to tests/proofs.
