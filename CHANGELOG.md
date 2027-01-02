# Changelog

## [Unreleased]

### Batch 18 — remeshing finish, curve and surface queries, fur grooming and attribute operations (unreleased)

- **All-quad Remesh, symmetry, curvature-adaptive density and vertex data transfer (`src/sop_remesh.rs`, `docs/REMESH.md`):** the **Remesh** SOP gains **Quad** mode: the isotropic split / collapse / flip / smooth passes run toward **Target Edge Length** (with optional **Adaptive Density** and **Curvature Scale** shortening edges in curved regions and lengthening them on flat areas), then adjacent triangles are paired across smooth interior edges into logical quads by coplanarity, diagonal ratio and side regularity, with greedy matching, augmenting paths and a three-quad split for unpaired triangles. **Hard Edge Preservation** (1 keeps hard edges at Feature Angle, 0 rounds creases) keeps a remeshed box sharp; **Symmetry** on X, Y or Z remeshes the positive half of the origin plane and mirrors it into an exact mirrored point set (Voxel symmetrises the input and uses a symmetric grid); **open boundaries and hard edges are preserved in every mode** (Voxel now emits a single-layer open sheet for open input and splits normals by Feature Angle). **Vertex attributes and vertex groups** transfer from the nearest source triangle corner alongside point attributes, UVs, colours, groups and primitive data; edge groups and UV seam cuts are dropped and recorded in `remesh_dropped`. SOP Info and detail attributes report before/after counts, `remesh_quads` and `remesh_symmetry` (`Quad · Points … · Prims … · Quads … · Symmetry X`). Tests: `sop_remesh::tests` (16) and `app::tests::remesh_quad_docs_scene_builds_all_quads_with_symmetry_and_a_crisp_box`; docs scene `remesh-quad` with desktop dark/light and browser-dark shots at 1440x900 and 1280x800 in `docs/shots/remesh-quad/`. Known limits: quad pairing is triangle-based rather than field-aligned and unpaired triangles split into three quads (possible T-junctions on open meshes), symmetry mirrors the positive half about the origin plane, voxel open sheets snap within one voxel of the input boundary, and edge groups and UV seam cuts stay dropped.

- **Curve and surface queries (`src/curve_query.rs`, `docs/CURVE-QUERY.md`):** the new **Curve/Surface Query** SOP has eight modes: **Closest Point** on a curve or analytic/polygon surface from a Position or from points of a second input, writing `closest`, `query`, `dist`, `u`, `v` and `curve`; **Curve/Curve Intersect** and **Curve/Surface Intersect**, writing intersection points with parameters (`u`/`v` for two curves, `curveu`/`u`/`v` for curve and surface) and `hit`/`off` flags, with pattern-search refined crossings and tangencies, clean parallel and no-hit results and one-segment open-end extensions flagged `off = 1`; **Arc Length** (real per-point `arclength` and `curve_length` columns plus totals) and **Carve by Length** (carve between real arc-length distances); **Frames** (double-reflection rotation-minimising `tangent`, `normal` and `up` frames seeded from an Up vector with a Twist control in degrees that never flip); **Curvature** (analytic derivative curvature for NURBS/Bezier curves, Menger curvature for polygon curves, fundamental-form mean and Gaussian curvature for NURBS/Bezier surfaces, cotangent Laplace-Beltrami and angle-defect curvature for meshes) written as point attributes and shown through **Attribute Visualise**; and **Evaluate** for parameter evaluation and point-at-UV on NURBS and Bezier curves and surfaces (query points may carry `u`/`v`, out-of-range parameters clamp and set `off = 1`). `Geometry::append` now also carries detail string columns so the visualiser legend survives Merge. Tests: `curve_query::tests` (eleven) and `app::tests::curve_query_docs_scene_intersects_colours_curvature_and_evaluates_uv`; docs scene `curve-query` with desktop dark/light and browser-dark shots at 1440x900 and 1280x800 in `docs/shots/curve-query/`. Limits: relative intersection tolerance, off hits only from one-segment open-end extensions, analytic surface intersections report UV from a fine tessellation, discrete mesh curvature is approximate, and Evaluate requires NURBS/Bezier primitives.

- **Hair and fur grooming tools (`src/groom.rs`, `docs/GROOM.md`):** **Hair Grow** adds **Clump** and **Clumps** (fresh guides grow gathered into tufts) and **Curve ID offset**; **Hair Comb** adds **Mode** (Bend, Move, Rotate) with **Distance** and **Angle** beside Direction, Strength, Falloff, mask and group; **Hair Noise** is a new SOP with seeded world-space 3D Perlin displacement (Amplitude, Frequency, Strength, Falloff, Seed, Mask, Group); **Hair Interpolation** adds **Strand density**, **Width scale**, explicit **Width** and **Tip width**, and **Curve ID offset**; **Hair Skin** is a new 3-input SOP that skins groomed guides to a Capture and a posed Rig skeleton with linear blend skinning from root-nearest capture weights (Group, Mask, Blend, Skin samples, detail readbacks and readable input errors); **Hair Cache** adds **Storage** (Single file or Per frame with `<base>.<frame>.groom` names, **Frame** -1 = scene frame or explicit) and per-frame browser storage (zlib-compressed `localStorage` blobs under `stream.groom.v1/`, memory fallback) with a clear `no cached strands for frame N at ...` miss message. Docs scene `fur-groom` shows four panels (base, after comb, after brush, final clumped/frizzed/noised/interpolated/skinned groom) with desktop and browser-dark shots at 1440x900 and 1280x800 in `docs/shots/fur-groom/`; tests in `groom::tests` (22 tests), `app::history_tests::{hair_groom_docs_scene_grooms_interpolates_and_renders_shaded_strands, fur_groom_docs_scene_shows_clumps_brush_changes_and_skinned_fur}` and the help guard. Known limits: no hair dynamics or guide collision, skinning takes weights from the nearest captured skin points rather than a painted groom map, guides cap at 20,000 and strands at 50,000, and the browser cache is limited by the page storage quota.

- **Attribute Composite, Fade, Transfer by UV/parameter, Frame Offset and Cast warnings (`src/sop_attr3.rs`, `src/sop_attr.rs`, `src/sop_data.rs`, `src/cook.rs`):** **Attribute Composite** combines **Attribute A** on input 1 with **Attribute B** on input 2 by **Add, Subtract, Multiply, Max, Min, Average, Replace, Missing Only** (plus **Compose XYZ** for old three-scalar scenes) on Point, Primitive, Detail and Vertex classes, promoting int/float/vector operands and filling missing columns or rows from **Default A / Default B** with a warning. **Attribute Fade** blends float, int and vector attributes toward a **Constant** (or Constant vector) or a **Second Attribute** with an **Along Axis** or **From Point** distance falloff, **Start / End** distances and an editable **Ramp**, on every class with an optional group mask. **Attribute Transfer** adds **By UV** and **By Parameter** modes that barycentric-interpolate the source attribute inside the closest source triangle in UV space or in `u`/`v` parameter space (from the NURBS and Bezier tessellator), and **Attribute Transfer by UV** becomes a real interpolating transfer with Target attribute, Class and Source UV options; missing UV, parameter, attribute or polygon data writes a readable warning. **Attribute Frame Offset** (new SOP) cooks the upstream input at `current + Offset`, clamps it to **Start..End**, copies the chosen attribute (or every attribute of the class) from that frame onto the current geometry and writes `frame_offset_source`, `frame_offset_current`, `frame_offset_offset` and `frame_offset_clamped` detail attributes. **Attribute Cast** now reports warnings through `cook::warnings_for` and an amber card under the parameters for arrays to scalars, vectors to floats, strings to numbers and other lossy or invalid conversions instead of silently writing zero. Old Attribute Fade, Attribute Composite and Attribute Transfer scenes migrate on load. Docs scene `attribute-tools` with shots in `docs/shots/attribute-tools/` (desktop dark/light and browser dark at 1440x900 and 1280x800); tests in `sop_attr3::tests` (10), `sop_attr::tests`, `sop_data::tests`, `cook::tests`, two `graph::flow_tests` and the docs scene test; `docs/ATTRIBUTES.md` updated. Limits: Composite and Fade cover float, int and vector columns (other types warn and pass through), UV/parameter transfer is linear in source triangles, and the frame offset copies column data, not groups.

### Batch 17 — geometry data model, NURBS and Bezier surfaces, three-mode remesh and metaballs (unreleased)

- **Shared geometry data model and lazy evaluation (`src/geodata.rs`, `docs/GEOMETRY-MODEL.md`):** a logical `GeoModel` with point, vertex, primitive and detail ownership; typed attribute columns (float, int, vector, string, dict, float/vector/string arrays) with defaults and strict type checks; first-class point, vertex and primitive groups with add, remove, delete, rename and ownership-aware promote; a `PrimitiveType` / `PrimitiveLib` registry so new primitive kinds plug in without touching SOP code; and an Arc-shared handle on `Geometry` that bridges HOM, VEX, `.bgeo` (now round-tripping vertex groups through `vertexgroups`), glTF/GLB/OBJ, the viewport, headless render and Geometry Spreadsheet. The **Geometry Data** SOP adds attributes or edits groups on any class and writes `model_info`; `Graph` counts per-frame rebuilds and the status bar shows `N rebuild(s)` (0 on an unchanged cook). Docs scene `geometry-model` with desktop dark/light and browser-dark shots at 1440x900 and 1280x800 in `docs/shots/geometry-model/`; tests in `geodata::tests` (7), `graph::flow_tests::{lazy_evaluation_reports_zero_rebuilds_when_nothing_changed, geometry_model_keeps_hom_vex_bgeo_and_gltf_working}`, `app::tests::geometry_model_docs_scene_has_typed_attributes_groups_and_zero_rebuilds` and the help guard. Known limits: the model is a sidecar behind the flat `Geometry`, cloning drops the shared handle, edge groups stay in `Extras`, unregistered kinds fall back to a polygon fan, and HOM/VEX use the bridge.
- **NURBS and Bezier curves and surfaces (`src/nurbs.rs`, `docs/NURBS.md`):** real rational NURBS basis functions with Cox–de Boor evaluation and derivatives, clamped and periodic closed knot vectors, rational weights, degrees 1 to 3, de Casteljau Bezier curves and patches, and analytic tangents and normals (`(∂S/∂v × ∂S/∂u)`) instead of tessellation-only normals. Seven SOPs: **NURBS Curve**, **NURBS Surface**, **Bezier Curve**, **Bezier Patch**, **Convert Surface** (NURBS, Bezier or Polygon with a tolerance), **Surface of Revolution** (exact rational quadratic arcs) and **Skin Loft** (row resampling, optional closed sections). A chord-tolerance adaptive tessellator emits logical quads with `tangentu`, `tangentv`, `u` and `v` attributes, and a `SurfacePrim` payload (control net, weights, knots, degrees, closed flags, tolerance) round-trips in scene JSON and through Transform and Merge. The Scene View, browser view, `--render` headless renderer, glTF/GLB, OBJ and `.bgeo` exports carry the tessellated surface with its analytical normals. Docs scene `nurbs-surfaces` with desktop dark/light and browser-dark shots at 1440x900 and 1280x800 in `docs/shots/nurbs-surfaces/`. Tests: `nurbs::tests` (11), `app::tests::{nurbs_surfaces_docs_scene_builds_nurbs_and_bezier_surfaces, nurbs_sops_cook_real_geometry_and_report_bad_input, obj_gltf_and_bgeo_exports_carry_surface_normals_and_quads}`. Trims, curve-on-surface, birail, boundary, stitch, detach, extend, fillet and knot editing stay open; degrees clamp to 3; closed Bezier to NURBS conversion repeats the seam and closes with C0 there.
- **Three-mode Remesh SOP (`src/sop_remesh.rs`, `docs/REMESH.md`):** the existing **Remesh** node now has a **Mode** parameter. **Voxel** rebuilds a closed logical-quad shell from a rectilinear occupancy grid (exact triangle/box overlap tests) with **Voxel Size**, and **Adaptive** on with **Curvature Threshold** splits grid lines along each axis near vertices whose angle defect is above the threshold, giving half-size cells in high-curvature slabs. **Decimate** runs real quadric error metric (Garland-Heckbert) edge collapse to **Target Count** (at least 4) with area-weighted face quadrics, boundary and feature-edge constraint quadrics, corner locking, link-condition checks and normal-flip rejection; open boundaries stay on their border and hard edges stay sharp. **Isotropic** runs split, collapse, flip and tangential-smooth passes toward **Target Edge Length** (with **Iterations**), collapsing shortest first, rejecting area-destroying collapses, flipping only interior edges that lower valence error and projecting smoothed interior vertices back to the input surface. **Feature Angle** sets the hard-edge threshold and splits normals per smoothing group in the output. All modes transfer point float/vector/int/string/dictionary/array columns, colours, `pscale`, UV point attributes, point and primitive groups and primitive attributes from the nearest input surface point (uniform-grid closest-point lookup with barycentric interpolation), copy detail attributes, and drop vertex attributes, vertex groups and edge groups (recorded in `remesh_dropped`). Detail attributes `remesh_mode`, `remesh_info` (for example `Decimate · Points 779 → 180 · Prims 720 → 180`), `remesh_before_points/prims` and `remesh_after_points/prims` drive a **SOP Info** card under the Remesh parameters. Invalid parameters and missing input report readable cook errors. Old scenes storing only a Voxel Size migrate to Voxel mode on load. Docs scene `remesh-modes` remeshes one torus three ways side by side; shots in `docs/shots/remesh-modes/`. Tests: `sop_remesh::tests` (11) and `app::tests::remesh_modes_docs_scene_remeshes_one_torus_three_ways_and_reports_info`. Known limits: Voxel makes a closed band shell and does not keep open boundaries, hard edges or UV seams; adaptive refinement splits whole axis grid lines, not single cells; no quad remesh, symmetry, UV seam cut, attribute-aware quadrics or quad-output isotropic mode.
- **Metaballs (`src/metaball.rs`):** a new **Metaballs** SOP blends implicit field elements read from ordinary input geometry. Connected pieces are recognised (after spatial welding) as a sphere, an axis-aligned ellipsoid, an axis-aligned capsule, a finite plane sheet (Grid) or an axis-aligned box; a points-only input makes one sphere per point (a `radius` attribute overrides the default radius). Four compact kernels (Wyvill 6-4-3, Blinn, Quadratic, Inverse distance), a threshold, a resolution control (8 to 128 cells along the longest axis, up to 400,000 field samples), a radius scale, a global weight and padding control the field. A signed per-primitive or per-point `weight` attribute scales each element; negative weights subtract the field and cut holes and dents. The SOP polygonises the whole field with marching cubes, refines crossing vertices onto the iso-surface, shares vertices across cells into one welded closed manifold mesh, keeps four-vertex loops as logical quads and writes smooth normals from the field gradient plus a height `Cd` gradient. Output renders in the Scene View, browser view and `--render`, and exports to OBJ, glTF/GLB and `.bgeo` with the quads and normals. Detail attributes report `metaball_elements`, `metaball_samples`, `metaball_quads` and `metaball_threshold`; `docs/METABALLS.md`; docs scene `metaballs` with shots in `docs/shots/metaballs/`; tests in `metaball::tests` (eight) and the `metaballs` docs scene test. No release is cut for this batch yet.

## [0.14.0] - 2027-01-01

### Batch 16 — VDB volumes, point clouds, hair grooming and v0.13.0 fixes

- **Sparse VDB volumes (`src/vdb.rs`, `src/vdb_io.rs`):** real OpenVDB float grids stored sparsely as 8x8x8 leaves and constant 8/128/4096-voxel tiles with background values, active masks, transforms, grid names and metadata. Six SOPs: **VDB from Polygons** (narrow-band level set or fog volume from a mesh or point cloud), **VDB Combine** (Union, Intersection, Difference, Sum, Max), **VDB Smooth**, **VDB Resample**, **VDB Activate** and **Convert VDB** (watertight iso-surface mesh or polygons to VDB). The OpenVDB reader and writer read file versions 222–225 with float, double and half grids and no, zlib, active-mask or Blosc compression, and write uncompressed float 5_4_3 files that Houdini and Blender open; `.vdb` loads through the **File** SOP and **File > Export VDB…**. The Scene View, browser view and still renderer draw fog volumes and level sets as an iso-surface with coloured slice planes; VEX adds `volumesample` and `volumegradient`; `docs/VDB.md`; docs scene `vdb-volume`.
- **Point clouds and spatial queries (`src/pointcloud.rs`, `src/vex/pointcloud.rs`):** a first-class **PointCloud** payload (positions, `Cd`, `N`, `pscale`/`psize`, float/vector/int/string column attributes, no polygons) and a k-d tree answering nearest point, K nearest, radius search, neighbour count and average position. Six SOPs: **Point Cloud**, **Point Cloud Scatter**, **Point Cloud Filter**, **Point Cloud Merge**, **Point Cloud to Points** and **Attribute from Point Cloud** (nearest or falloff-weighted average within a radius). `.ply` (ascii and binary read and write) and `.pcf` (`SPCF` v1) files, `stream export --ply/--pcf` and the MCP `stream_export` tool. VEX adds `pcfind`, `nearpoints`, `pcfind_radius`, `pcopen`, `pcnumfound`, `pcimport`, `pcimportbyidx` and `pcclose`; Python/HOM adds `Geometry.nearestPoint`, `nearestPoints`, `pointsInRadius`, `neighbourCount` and `averagePosition`. The viewport, browser view and still renderer draw points as lit coloured octahedra; `docs/POINTCLOUD.md`; docs scene `point-cloud`.
- **Hair and fur grooming (`src/groom.rs`):** eight SOPs: **Hair Grow** (guide curves from a surface or point cloud with `width`, `rootuv`, `guide` and `hair` attributes on the `curveid`/`curveu` layout), **Hair Comb**, **Hair Brush** (Push, Pull, Smooth), **Hair Clump**, **Hair Frizz**, **Hair Width**, **Hair Interpolation** and **Hair Cache** (binary `.groom` cache `STRGROM1` v1 with checksum, reloaded with the scene; in memory in the browser). Guides act with mask attributes and point groups. The Scene View, browser view and `--render` headless renderer expand curves into thin ribbons shaded through the Fur CVEX path; `docs/GROOM.md`; docs scene `hair-groom` with 4,200 golden strands.
- **Ocean absorbing walls and resume cache (`src/ocean.rs`, `src/flip.rs`):** Ocean Surface adds the **Absorbing layer** control (0.16 default, 0..0.4) that damps particle velocity quadratically in a band along the four vertical walls (full speed at the inner edge to 0.2 at the wall) so waves are absorbed instead of reflecting off the tank walls, and an in-memory per-thread resume cache so cooking a later frame of the same tank steps only the frames in between (`ocean_stepped`, `ocean_resumed`, `ocean_sponge` detail attributes); an earlier frame or a changed tank, solver, forcing or spectrum restarts from Start frame.
- **MPM real shapes (`src/softbody.rs`):** the MPM SOP now outputs one rest cube per particle transported and deformed by the particle deformation gradient F (24 points, 12 triangles, corners `centre + F * corner * spacing / 2`, face normals by the inverse transpose of F with a rest-normal fallback for singular F), so stretch, squash, shear and rotation show as real block shapes instead of octahedron proxies; the `v`, `speed`, `stress`, `plastic`, `material`, `active` and `mpm_center` attributes and detail readbacks are unchanged.
- **Vector channel keys in the Animation Editor (`src/anim.rs`, `src/panes.rs`):** `anim::VectorChannel` groups a vector parameter's X, Y and Z channels and `VectorKey` pairs a frame with a vector value. Shared vector keys set X, Y and Z at the same frame, and add, delete, move, step and change interpolation mode as one unit. The editor shows a vector parameter as one **Label (vector)** channel with three value fields, a merged key list, X/Y/Z axis chips for the In/Out tangents and tangent handles, and draws the three component curves in axis colours; the `chop-animation` scene now carries a Translate vector channel.
- **Library and docs:** 619 node kinds (319 primary entries, 300 breadth presets) and 615 geometry SOPs; 92 VEX functions; 41 expression functions; 1,059 test functions (936 in `src/`, 123 in `tests/`); the full `cargo test --locked` run reports 2,288 passed and 3 ignored; operator and parameter help for every new node and the Absorbing layer; `docs/VDB.md`, `docs/POINTCLOUD.md`, `docs/GROOM.md`, updated `docs/OCEAN.md`, `docs/SOFTBODY.md` and `docs/CHOP-ANIMATION.md`, `docs/ROADMAP.md` and `docs/PARITY.md`; desktop and browser shots in `docs/shots/vdb-volume/`, `docs/shots/point-cloud/` and `docs/shots/hair-groom/`; docs scenes `vdb-volume`, `point-cloud` and `hair-groom`.
- **Known limits:** VDB writes uncompressed single-precision float grids only (compressed files are read, not written), previews only the first grid and caps a grid at 4,000,000 voxels. A point cloud holds at most 1,000,000 points and Point Cloud Scatter 500,000; VEX point queries search the current input only, Python/HOM queries are desktop only, and drawing stride-samples clouds above 60,000 points. Grooming is static with no hair dynamics or skinning, guides cap at 20,000 and strands at 50,000, ribbons are flat strips and the browser hair cache lasts only for the session. Ocean resume is an in-memory cache of one tank per thread (lost on scene reload; scrubbing back restarts from Start frame); the tank stays closed with no open ocean domain. MPM cubes are not welded into a meshed surface. Vector keys are an editing view over the stored scalar component channels, and CHOP network channels, Expression channels, VEX CHOP channels and bake output stay scalar per channel.

## [0.13.0] - 2027-01-01

### Batch 15 — Ocean, soft bodies, rigging and APEX, CHOP animation

- **Ocean Spectrum and Ocean Surface (`src/ocean.rs`):** Ocean Spectrum evaluates a seeded directional wind-sea spectrum (Pierson-Moskowitz sampling) with Calm, Swell and Storm presets and Wind speed, Wind direction, Wave scale, Choppiness, Seed, Resolution, Foam threshold, Gravity and Directional spread, and writes one point per wave component with amplitude, wavelength, direction, frequency, phase and steepness. Ocean Surface fills a FLIP tank with the spectrum's surface elevation, Gerstner choppiness and orbital velocity, drives the free surface through the wave pressure and wind drag terms in `flip::ocean_step_frame`, meshes the simulated free-surface particles and writes a per-vertex `foam` mask where the surface folds (particle crowding and crest steepness above Foam threshold). Scene View HUD badge, headless render and browser parity; `stream ocean`, MCP `stream_ocean_sim`; `docs/OCEAN.md`; scenes `ocean-waves` with shots in `docs/shots/ocean-waves/`.
- **MPM and FEM soft bodies (`src/softbody.rs`):** the **MPM** SOP is a material point method for Snow (corotated elasticity, plastic singular-value clamp and exponential hardening), Sand (Hencky elastoplasticity with Drucker-Prager friction and cohesive yield) and Mud (cohesive viscous plastic flow) with Friction, Cohesion, Hardening, Young's modulus, Poisson ratio, Plasticity, Viscosity, Density, groups, Substeps, a CFL control with automatic substepping and stiffness scaling, and a floor readback. The **FEM** SOP is a tetrahedral finite-element solver with corotated elasticity and plastic yield, Jelly, Rubber and Soft presets, Young's modulus, Poisson ratio, Density, Damping, Plasticity, Friction, pin groups, Substeps and CFL. Both read static sphere, box and ground colliders from input 2, keep deterministic seeds, write velocity, stress, plastic strain and readback detail attributes, and show in the viewport, headless render and browser; `stream mpm` / `stream fem`, MCP `stream_mpm_sim` / `stream_fem_sim`; `docs/SOFTBODY.md`; scenes `mpm-softbody` and `fem-softbody` with shots in `docs/shots/mpm-softbody/` and `docs/shots/fem-softbody/`.
- **KineFX rigging and APEX (`src/rigging.rs`, `src/apex.rs`):** **Skeleton** builds a joint chain, parent-attribute hierarchy or nearest-earlier hierarchy from points; **Capture** stores normalised skin weights, bone indices and rest positions; **Rig Pose** poses with FK (rotate and translate on a joint) and IK (cyclic coordinate descent with a two-bone polish, chain length, tolerance, iterations and weight) and draws FK and IK handles; **Point Deform** skins captured meshes with linear blend skinning and recomputed normals. Scene clips (joint tracks with rotation and translation keys, range, fps, loop) live in the scene and play frame by frame. **APEX Rig** evaluates a nine-kind wire graph (Joint, Wave, Constant, Add, Multiply, Scale, Rotate, IK, Output); the APEX pane draws it on a canvas with node dragging, wiring, value editing, clip keys and desktop save and load; `stream rig`, `stream apex`, MCP `stream_rig_pose`, `stream_rig_clip` and `stream_apex_eval/cook/pose/rig`; `docs/RIGGING.md`; scenes `rigging-pose`, `rigging-apex` and `apex` with shots in `docs/shots/rigging-pose/` and `docs/shots/rigging-apex/`.
- **CHOP and animation depth (`src/chop.rs`, `src/expr.rs`, `src/anim.rs`, `src/panes.rs`):** Wave Sample and Hold segments, Hold keys with editable tangents, first and second order Lag with Initial values, Spring, Trigger with hysteresis, edge and hold, and an Expression CHOP over a full expression language (operators, logic, conditional, functions, `$I/$C/$NC/$V/$FF/$T` and input channels by name or `ch()`). Channel export drives SOP node parameters and qualified `/obj/object` parameters, bake writes keys on any parameter, and the Animation Editor pane has a channel list, key list with editable frame, value and tangents, Smooth/Hold/Linear/Bezier modes, tangent handles on the curve canvas, timeline range controls and add/delete/navigate keys; `stream chop --bake ...`, MCP `stream_chop_list/cook/eval/export/unexport/bake`; `docs/CHOP-ANIMATION.md`, updated `docs/CHOP.md` and `docs/CHOPS.md`; scene `chop-animation` with shots in `docs/shots/chop-animation/`.
- **Library and docs:** 599 node kinds (299 primary entries, 300 breadth presets) and 595 geometry SOPs; operator and parameter help for Ocean Spectrum, Ocean Surface, Skeleton, Capture, Rig Pose, Point Deform, APEX Rig and the new CHOP parameters; subsystem docs `docs/OCEAN.md`, `docs/SOFTBODY.md`, `docs/RIGGING.md` and `docs/CHOP-ANIMATION.md` with desktop and browser shots at 1440x900 and 1280x800; README "What is in 0.13.0" and refreshed `docs/PARITY.md`.
- **Known limits:** the ocean tank has reflecting solid walls with no absorbing boundary or floating-body coupling, foam is measured from particle crowding and crest steepness without spray or bubbles, and Ocean Surface re-simulates from the start frame with a 5,200 particle cap; MPM and FEM are CPU only with static colliders, no self-collision, fracture or soft-to-soft contact, MPM blobs are octahedron proxies and no disk cache exists; rigging uses linear blend skinning with distance-based capture weights, CCD IK without pole targets or joint limits, scene-wide linear clips and a vector-only nine-kind APEX graph; CHOP keys are scalar, the Animation Editor edits one node at a time and bake samples whole frames.

## [0.12.0] - 2026-12-31

### Batch 14 - FLIP fluids, sparse Pyro, fracture collision and browser parity

- **FLIP fluid solver (`src/flip.rs`):** a FLIP/PIC hybrid liquid on the SOP graph. The **FLIP** node takes an optional emitter geometry (FLIP Source emits a jittered particle lattice with a `v` velocity) and exposes Frame, Particle separation, Grid resolution, Gravity, Viscosity, Surface tension, Substeps, Reseeding, Vorticity confinement, FLIP ratio, Container, Start frame, End frame, FPS, Seed, Cache path, Write cache, Read cache, Open top and Manual Time. A staggered MAC grid projects the velocity field to divergence free each substep, particles carry `v`, `speed`, `foam`, `spray`, `bubble`, `whitewater` and `age`, and the **FLIP Surface** node meshes a sparse narrow band with marching tetrahedra (Radius scale, Threshold, Smooth iterations, Voxel size, Narrow band, Whitewater, Foam / Spray / Bubble thresholds) plus whitewater blobs. Frame states cache to compressed bgeo (`flip.NNNN.bgeo.sc`); Write cache saves each stepped frame, Read cache plays a cached frame back or resumes from the newest earlier frame. Exposed as `stream flip --frame --separation --grid --gravity --viscosity --surface-tension --substeps --reseed --vorticity --flip --container --start --end --fps --seed --cache --write --read --open-top --input` and MCP `stream_flip_sim`; docs scene `flip-fluid`, `docs/FLUIDS.md`. Tests: `flip::tests::{fluid_falls_pools_inside_the_container_and_keeps_its_volume, open_top_lets_fast_fluid_leave_the_domain, flip_keeps_more_kinetic_energy_than_pic, viscosity_surface_tension_vorticity_and_reseeding_change_the_solve, substeps_and_grid_resolution_change_the_solve, projection_makes_a_divergent_field_almost_divergence_free, cache_writes_bgeo_sc_plays_back_and_resumes, surface_builds_a_sparse_narrow_band_water_mesh_with_whitewater, solve_geometry_writes_particle_attributes_and_reports_errors}` and `app::tests::flip_fluid_docs_scene_splashes_water_with_whitewater_inside_the_container`.
- **Sparse Pyro solver (`src/pyro.rs`):** a sparse block-grid smoke and fire solver. The **Pyro** node solves density, temperature and fuel in 8 x 8 x 8 cell blocks allocated only where smoke exists, with Frame, Voxel size, Container, Buoyancy, Dissipation, Cooling, Turbulence, Turbulence frequency, Fuel, Burn temperature, Burn rate, Divergence iterations, Wind, Source radius, Start frame, End frame, FPS, Substeps, Seed and Manual Time; the source is a sphere by default or the input geometry (closed mesh SDF or incoming volume payloads). The node outputs three volume fields (`density`, `temperature`, `fuel`) and readbacks (`pyro_frame`, `pyro_density`, `pyro_temperature`, `pyro_fuel`, `pyro_burning_cells`, `pyro_active_blocks`, `pyro_active_cells`, `pyro_dense_cells`, `pyro_peak_y`, `pyro_source`). The **Volume Visualize** node sets Field (Fire, Smoke, Density, Temperature, Fuel), Opacity, Density scale, Temperature scale, Fire intensity and Display (Volume, Box, Slice) and writes the `volume_render`, `volume_field`, `volume_opacity`, `volume_density_scale`, `volume_temperature_scale`, `volume_fire_intensity` and `volume_display` render contract. Headless render ray-marches the fields in `src/render.rs` with emission and absorption; the wgpu viewport draws a coloured voxel proxy (`geometry_types::volume_voxel_proxy`) and the Scene View shows a volume badge with the grid, active cells and readouts. Exposed as `stream pyro --frame --voxel --container --buoyancy --dissipation --cooling --turbulence --turbulence-freq --fuel --burn-temp --burn-rate --divergence --wind --source-radius --start --end --fps --substeps --seed --source` and MCP `stream_pyro_sim`; docs scene `pyro-fire`, `docs/PYRO.md`. Tests: `pyro::tests::{smoke_density_grows_and_rises_over_frames, geometry_sdf_source_lights_fire_where_the_shape_is, volume_source_injects_from_an_existing_volume, buoyancy_cooling_dissipation_and_fuel_controls_act, divergence_drops_after_projection, sparse_storage_uses_far_fewer_blocks_than_dense, visualize_contract_sets_field_and_render_attributes, solve_is_bounded_finite_and_non_negative_for_a_full_run}`, `render::tests::{volume_display_ray_marches_fire_over_the_background, smoke_and_box_display_stay_distinct}` and `app::tests::pyro_fire_docs_scene_builds_density_over_frames_and_outputs_a_fire_volume`.
- **Fracture collision, colour and glue display (`src/sop_fracture.rs`, `src/rigid.rs`):** fractured pieces keep the source material and colour (per-triangle colours, interior faces in a darker tone of the source colour, no muted grey), and **RBD Solve** gains Piece collision (Convex hull or Mesh) and Show glue. Convex hull builds an incremental 3D convex hull per piece and resolves contacts with GJK/EPA; Mesh mode tests piece vertices, edge midpoints and triangle centroids against triangles. Glue bonds carry their rest contact: intact bonds draw octahedron beads sized and coloured by remaining strength and the glue readbacks are `rbd_glue_remaining`, `rbd_glue_broken`, `rbd_glue_markers`, `rbd_glue_strength` and `rbd_impact`. A deterministic per-bond strength variation breaks weak bonds first on impact, so the `fracture` docs scene keeps strong glue visible while the rest separates. Tests: `rigid::tests::{convex_hull_contacts_resolve_along_the_face_normal, mesh_contacts_find_the_nearest_triangle_exit, hull_and_mesh_collision_separate_pieces_without_repulsion, glue_bonds_report_markers_and_impact_when_they_break}`, `sop_fracture::tests::fracture_keeps_the_source_colour_and_material_on_every_piece` and `app::tests::fracture_docs_scene_solves_broken_glue_on_the_ground`.
- **Vellum rest pose and stitches (`src/sim.rs`):** the Vellum solver no longer adds a hidden wind, so cloth starts in its rest pose at the seams, vertex normals are recomputed after the solve, stitches hold the hanging panel under gravity and cloth links are stronger than the thread stitches under tearing (`vellum_starts_in_its_rest_pose_keeps_correct_normals_and_stitches_hold_under_gravity`, `app::tests::vellum_cloth_docs_scene_stitches_then_tears_the_seam`).
- **Heightfield sculpt layers (`src/sculpt.rs`, `src/panes.rs`, `src/nodes.rs`):** the sculpt layer stack writes a `mask` attribute and a violet mask tint on the cooked surface, the raw layer text blob is replaced in the Parameters pane by a layer summary, and the layers window plus a new Scene View stack HUD show layer order, on/off state and mask coverage (`sculpt::tests::layer_order_visibility_and_mask_reach_the_cooked_surface`).
- **Browser Scene View parity (`src/viewport.rs`, `src/shaders/{mesh,grid,blit,sky}.wgsl`):** the docs shots are CPU renders that tone map and gamma-encode their bytes and light the scene with a sky and studio lights, while the browser wgpu viewport drew linear shaders into a non-sRGB target with a flat clear colour, a vignette and no sky or lights, so it looked dark and flat. The offscreen target is now always `Rgba8Unorm`, the shaders tone map and gamma-encode to display bytes matching `render::to_byte`, a sky pass draws the same sky gradient, the vignette is removed and the studio lights and key light are shared between the viewport and the CPU shots.
- **Docs and library:** 592 node kinds (292 primary entries, 300 breadth presets) and 588 geometry SOPs; operator and parameter help for FLIP, FLIP Source, FLIP Surface, Pyro, Volume Visualize and the new RBD Solve parameters; `docs/FLUIDS.md` and `docs/PYRO.md`; docs scenes `flip-fluid` and `pyro-fire` (`--ui-shot`, `?pane=flip-fluid`, `?pane=pyro-fire`) with desktop and browser shots in `docs/shots/{flip-fluid,pyro-fire}/`; refreshed `fracture`, `vellum-cloth` and `heightfield-sculpt` desktop and browser shots; README "What is in 0.12.0", ROADMAP ticks, PARITY rows and counts, and the `stream-version` 0.12.0 meta in `index.html`.
- **Known limits:** the FLIP solver is CPU-only with a 6,000 particle cap, no object colliders beyond the container and no APIC; its cache is desktop only because the browser has no writable filesystem, and `Read cache` matches states on container and separation only. Pyro grids are clamped to 8..48 cells per axis, the still renderer composites emission and absorption without depth clipping against meshes or scene-light self-shadowing, and the wgpu viewport shows volumes as voxel cubes. Fracture collision uses convex hulls per piece or triangle meshes without continuous collision; Vellum still has no shear, attach or friction constraints.

## [0.11.0] - 2026-12-31

### Batch 13 — Voronoi fracture, Vellum cloth and heightfield sculpting

- **Voronoi fracture (`src/sop_fracture.rs`):** the **Fracture** SOP builds Voronoi cells from scattered seed points inside the input geometry (Piece count, Seed, Jitter, Clustering, impact point radius and bias, Min piece volume, optional Cut plane with origin and normal). Every cell is clipped from the real input mesh; faces on the cut planes get the `shop_materialpath` Interior material (`interior` by default), and Repair cells fills open boundary loops and drops degenerate triangles. Output is either one merged surface or packed fragments (one packed prim per piece with `name`, `piece`, `centroid`, `volume` and `pivot` attributes). New **Fracture Configure** SOP writes Glue constraints with a Breaking force, Bond radius, Stiffness, Damping, Breaking distance and Max distance for the pieces, so the Constraint Network and RBD Solve use them from input 2 directly. Tests: `sop_fracture::tests::{fractured_box_gives_n_cells_and_pieces_fill_the_volume_within_one_percent, packed_fragments_carry_name_piece_centroid_volume_and_pivot, cut_plane_restricts_the_fracture_to_one_side, repair_closes_open_cells_and_removes_degenerate_triangles, fracture_configure_writes_glue_constraints_with_breaking_force, fractured_wall_dropped_on_the_ground_holds_until_the_glue_breaks}`.
- **Vellum cloth (`src/sim.rs`):** the **Vellum** SOP solves cloth links with structural and bend constraints under Substeps and Iterations and adds **stitch** (Stitch group A and Stitch group B, Stitch strength, Stitch distance: sewn pairs stretch and tear like links), **tearing** (Tear threshold; torn links set and the `broken` point attribute and `tear` point group are written back), **plasticity** (Plasticity, Plastic falloff; rest lengths grow under strain and persist across frames while link stiffness falls off) and **self-collision** (Self collision, Self thickness, Self skip distance, with a spatial hash broad phase). Detail attributes report `vellum_links`, `vellum_stitches`, `vellum_broken`, `vellum_broken_stitches`, `vellum_plastic_rest_scale`, `vellum_stiffness` and `vellum_self_collisions`. Exposed in the Vellum node parameters, the operator and parameter help, the CLI (`stream vellum --stitch-a --stitch-b --stitch-strength --stitch-distance --tear --plasticity --plastic-falloff --self-collision --self-thickness --self-skip --substeps ...`) and the MCP tool `stream_vellum_sim`. Tests: `sim::tests::{stitched_curtain_stays_closed_until_the_stitch_breaks, cloth_tears_at_the_low_threshold_seam_and_the_tear_group_matches_torn_edges, plastic_cloth_keeps_its_stretched_rest_length_after_the_force_is_removed, self_collision_stops_a_folded_cloth_from_passing_through_itself, vellum_cloth_falls_while_pinned_border_stays_put}`.
- **Heightfield sculpting (`src/sculpt.rs`):** the **Heightfield** SOP carries a sculpt layer stack in its Sculpt layers parameter: a Base layer plus named layers with opacity, blend mode (Add, Multiply, Max, Mix) and painted mask layers, cooked as a real grid geometry with `height` and `uv` attributes and the heightfield attached, so erosion, Attribute Noise and Attribute Remap read it directly. Brushes are Draw, Smooth, Flatten, Erase, Terrace, Noise and Mask with Brush radius, Brush strength, Brush falloff, Symmetry (Off, X mirror, Z mirror, XZ mirror) and Terrace steps (Brush, Brush radius, Brush strength, Brush falloff, Symmetry, Terrace steps). The Scene View **Sculpt** tool paints the selected Heightfield while the pointer drags over the terrain plane, writes the layer blob back into the node, draws brush cursor rings with the falloff ring and every mirrored copy, shows the Sculpt layers window (active layer, opacity, blend mode, Add layer, Add mask, stroke undo and redo), and records one undo step per stroke. Tests: `sculpt::tests::{draw_stroke_raises_only_points_inside_the_radius_with_the_right_falloff, mask_layer_restricts_a_second_stroke, terrace_quantises_to_the_right_step_count, undo_restores_the_first_stroke_in_one_step, layer_opacity_and_blend_modes_shape_the_bake, erase_smooth_flatten_and_noise_brushes_change_the_active_layer, encode_decode_round_trips_the_layer_stack, sculpted_heightfield_flows_into_erosion_noise_and_remap}`, `app::history_tests::{heightfield_sculpt_docs_scene_paints_layers_into_erosion_and_remap, sculpt_tool_paints_in_the_scene_view_with_one_undo_step_per_stroke}`.
- **Library and docs:** 589 node kinds (289 primary entries, 300 breadth presets) and 585 geometry SOPs; operator and parameter help for Fracture Configure, the Fracture and Vellum parameters and the Heightfield sculpt parameters; docs scenes `fracture`, `vellum-cloth` and `heightfield-sculpt` (`--ui-shot <scene>`, `?pane=<scene>`) with desktop and browser shots in `docs/shots/{fracture,vellum-cloth,heightfield-sculpt}/`; `docs/ROADMAP.md` ticks the Voronoi fracture, Vellum cloth and heightfield sculpt rows, `docs/PARITY.md` gets the updated fracture, Vellum and heightfield sculpt rows and counts, the README lists the batch and shows a screenshot, and `index.html` carries the `stream-version` 0.11.0 meta.
- **Known limits:** fracture clips convex Voronoi cells only (no boolean or material-based fracture, and piece-to-piece collision still uses bounding spheres); Vellum cloth has no shear, attach or friction constraints and its self-collision is a point-point push; heightfield sculpt layers are stored as a text blob in the Heightfield node and sediment, flow and deposition layers are not included.

### Batch 12 — sharp viewport, spline patches, curve tools and subdivision

- **Sharp Scene View live preview:** the live CPU preview overlay rendered at a fixed 240 px wide buffer, so shaded materials, baked textures and curves were blocky at 100 %, 125 % and 150 % scaling. It now renders at the Scene View pane's physical pixel size (`panes::preview_render_size`: pane points x `pixels_per_point`, width capped at 2048, aspect kept), draws a half-size draft (240 to 512 px, `panes::preview_draft_size`) while the camera or scene moves and the full size `PREVIEW_SETTLE_SECONDS` (0.18 s) after it settles; docs shots force the full size at once. The browser build keeps the canvas backing store at CSS size x `devicePixelRatio` (`web.rs::keep_canvas_sharp`), so the page stays sharp at browser zoom. The wgpu Scene View and the CPU still renderer draw spline and curve primitives through `Geometry::display_curves()`. Tests: `panes::tests::{preview_render_size_matches_the_pane_physical_pixels, preview_render_size_caps_huge_panes_and_survives_bad_input, preview_draft_stays_between_240_and_512_pixels_while_moving}`. Before and after shots at 1440x900 and 1280x800 (dark and light) in `docs/shots/viewport-hidpi/`, browser shots at 100 %, 125 % and 150 % zoom (canvas backing store 1280x800, 1600x1000 and 1920x1200 for a 1280x800 page), and refreshed `docs/shots/uv-bake/` shots.
- **Spline patch modelling (issue #46):** `src/sop_spline.rs` adds **Spline Primitives** (Square, Circle, Triangle, Pentagon, Grid 3 x 3, Star, Line), **Spline Network** (control points with `spline` curve prims) and **Spline Patches** (`Divisions` 1 to 12, `Freeze`). Every closed 3, 4 or 5-sided loop is filled with a live preview patch (Coons quads for 4 sides, barycentric fairing for 3, concentric rings for 5) that follows curve edits; Freeze turns patches into logical polygon surfaces and splines into polyline edges, so frozen patches are real n-gons in the Geometry Spreadsheet. The Scene View gets the **Spline Pen** tool (click empty ground to place points, click placed points to draw a curve through them, click the first point or press Enter to finish, Esc cancels) and the **Curve** tool edits spline networks (drag to move, click empty to add, Shift-click to remove); each edit is one undo step. Tests: `sop_spline::tests` (15), `nodes::tests::spline_curve_edit_and_subdivision_nodes_work_end_to_end`, `app::tests::{batch_12_docs_scenes_evaluate, spline_pen_and_subdivision_keys_work_in_the_scene_view}`. Scenes `spline-draw`, `spline-preview`, `spline-frozen` with desktop and browser shots in `docs/shots/spline-*/`.
- **Curve Edit:** one `CurveEdit` SOP (`src/sop_curve_tools.rs`) with 14 operations: Draw, Edit, Append, Extend, Close, Join, Reverse, Resample, Smooth, Refine, Carve, Trim, Project and Convert to Polygons. Each operation reads its real parameters (Points, Closed, Segments, First, Last, Iterations, Strength, Tolerance, Length, Axis, Plane), handles open and closed curves, and keeps point, primitive and detail attributes and groups where the elements survive. The Parameters pane shows the 14-operation menu as a searchable dropdown instead of a clipped segmented bar. Tests: `sop_curve_tools::tests` (15). Scene `curve-tools` with shots in `docs/shots/curve-tools/`.
- **Subdivision workflows:** `src/sop_subdiv.rs` adds the **Subdivision** SOP: Catmull-Clark and Loop schemes, Iterations 1 to 6, Subdivided and Limit output, Edge Creases and Vertex Creases groups with crease weights, open borders, triangles and n-gons, logical polygons kept. The Scene View Display is Smooth, Cage or Smooth + Cage (`panes.rs::subdivision_cage` draws the upstream cage edges over the smooth surface), and `[` / `]` refine the displayed node live while the pointer is over the Scene View (one undo step per key press). Limit surfaces evaluate the Catmull-Clark limit mask and the Loop fixed-point mask. Tests: `sop_subdiv::tests` (17). Scenes `subdivision-cage` and `subdivision-smooth` with shots in `docs/shots/subdivision-*/`.
- **Library and docs:** 588 node kinds (288 primary entries, 300 breadth presets) and 584 geometry SOPs; help entries for every new node and parameter; `docs/ROADMAP.md` ticks subdivision, curve toolset and spline patches, adds the sharp preview entry, `docs/PARITY.md` gets the subdivision, curve toolset, spline patch and Scene View preview rows and refreshed counts, and README lists the new features, shots and limits.
- **Known limits:** subdivision drops vertex and edge groups and array, string and dictionary columns and has no limit-surface editing or per-corner crease maps; the spline preview and Freeze drop the source primitive, point and detail attributes and groups and fills stop at 5-sided loops (8 segments per span when frozen); Curve Edit has no fillet and drops vertex and edge groups; the browser build draws the wgpu viewport, and the live VEX/texture preview overlay is CPU-rendered at the pane's physical pixels on both desktop and browser.

## [0.10.0] - 2026-12-30

### Attribute expressions and data depth

- **Attribute Expression and ramps:** `AttributeExpression` runs one VEX snippet per point, primitive, vertex or detail (`src/sop_data.rs`, `vex::run_mode_in_group`). `chramp(t)` samples the new `Value::Ramp` parameter, edited in the Parameters pane with a ramp graph (drag stops, double-click to add, numeric Position and Value fields, remove, **+ Stop**).
- **Typed attribute columns:** VEX writes strings (`s@`), dictionaries (`d@`), float arrays (`f[]@`), vector arrays (`v[]@`) and string arrays (`s[]@`); they survive later nodes and appear as typed columns (`str`, `dict`, `f32[]`, `vec3[]`, `str[]`, plus `int`) in the Geometry Spreadsheet.
- **Metadata and type conversion:** Attribute Create gained a **Description** parameter stored in `Attributes::meta`, shown on spreadsheet header hover and in Detail view. `AttributeCast` converts between Float, Vector, Integer, String, Dictionary, Array, Vector Array and String Array on any class, with an optional new name.
- **Parameter expressions in place:** a parameter with an expression shows an inline expression field that replaces its control and re-evaluates on every cook; spare parameters are listed above it.
- **Proof:** five tests in `src/sop_data.rs`, two flow tests in `src/graph.rs::flow_tests`; docs [docs/ATTRIBUTES.md](docs/ATTRIBUTES.md); scene `data-depth` (`--ui-shot data-depth`, `?pane=data-depth`) with shots in `docs/shots/data-depth/`.

### Group expressions and group visualisation

- **Group Expression:** builds point, primitive, vertex and edge groups from a VEX condition, with Merge and Invert (`src/sop_data.rs`).
- **Spreadsheet visualisation:** group columns in the Points, Vertices and Edges tables and primitive group columns in the Primitives table share the Scene View overlay colour per group; headers show a colour dot, the group name and the member count, and member rows carry the dot. The Detail view lists primitive groups and attribute metadata.
- **Proof:** `sop_data::tests::group_expression_builds_point_prim_vertex_and_edge_groups`, `viewport::tests::group_visualisation_paints_all_four_group_classes`; scene `group-expr` (`--ui-shot group-expr`, `?pane=group-expr`) with shots in `docs/shots/group-expr/`.

### Loop and block workflows

- **For-Each:** `ForEach` iterates Points, Primitives, Connected Pieces, Iterations or Feedback with Group, Start, Iterations, Merge Results and Piece Attribute, writes `iteration`, `iteration_count` and the piece attribute, and passes the piece to its child network (`src/loops.rs`, `src/graph.rs`).
- **Blocks:** `BlockBegin` / `BlockEnd` turn a subnet into a For-Each, Feedback or Compile block with Metadata prefixes, Gather modes and an Enable switch. Compile blocks evaluate the child order once and mark results `compiled`; nested subnets keep each level's metadata apart.
- **Progress and cancel:** the app runs loops in batches of 8 (`incremental_loops`), shows `<title> · done/total` in the status bar with a **Cancel** button, and repaints while pending.
- **Proof:** four `loops::tests` and four `graph::flow_tests`; docs [docs/LOOPS.md](docs/LOOPS.md); scene `loops` (`--ui-shot loops`, `?pane=loops`) with shots in `docs/shots/loops/`.

### Data flow nodes

- **Switch, Blend, Time Shift, Cache:** new `NodeKind`s. Switch selects by Index or by an expression that follows the frame; Blend mixes two equal-point-count inputs with Mix, a per-point Attribute weight on input B and optional normal blending; Time Shift cooks its input at another frame (Offset or Set Frame, optional Clamp); Cache keeps memory frames per node and frame across scrubbing and (desktop) disk frames under the chosen directory, with Read and Write, Write Only and Read Only modes.
- **Merge, Null, File, Object Merge:** every missing input reports a clear message (`cook::report_current`, shown in the Parameters pane and status); Object Merge resolves titles, `*` wildcards, `/obj/...` paths and `sub/node` paths with self-reference and cycle errors; File loads real files and reports browser disk limits; Null is a named pass-through.
- **Proof:** five `graph::flow_tests` and two `sop_flow::tests`; docs [docs/LOOPS.md](docs/LOOPS.md); scene `data-flow` (`--ui-shot data-flow`, `?pane=data-flow`) with shots in `docs/shots/data-flow/`.

### Node recipes, help and versioning

- **Help everywhere:** `src/help.rs` documents every node kind and parameter. The Parameters pane shows hover help on every row, an Operator Help card with the node version and a searchable parameter list; **Help → Help Browser…** searches operator and parameter help and selects a matching node; cook errors show as a card under the parameters. `help::tests::every_node_kind_and_parameter_has_help` fails when any kind or parameter lacks help.
- **Presets and recipes:** built-in presets for twelve node kinds apply from the Parameters pane, and the current parameters save as a scene preset; **Network options → Recipes** applies eight built-in recipes, saves the current selection as a recipe and deletes saved ones (`src/recipes.rs`). Presets and recipes save with the scene.
- **Versioning and migration:** every node has a `version`, shown in the help card; old scenes migrate Attribute Expression, Attribute Cast and Group Expression parameters and pad the shorter For-Each, Object Merge and Switch lists (`Graph::migrate_scene_params`).
- **Proof:** five `help::tests`, three `recipes::tests`, `graph::flow_tests::node_versions_migrate_old_scene_parameters_and_round_trip`; docs [docs/HELP.md](docs/HELP.md); scene `help-recipes` (`--ui-shot help-recipes`, `?pane=help-recipes`) with shots in `docs/shots/help-recipes/`.
- **Library:** 583 node kinds (283 primary entries, 300 breadth presets) and 579 geometry SOPs; default text inputs now show a neutral `Text` placeholder instead of the import-format hint.

## [0.9.0] - 2026-12-30

### Polygon editing tools

- **PolyDraw, PolyFill, PolyFrame, PolyExpand2D, PolyPath and PolyKnit:** six new polygon SOPs in `src/sop_polyedit.rs` with full parameter sets and logical polygons kept. **PolyDraw** draws a closed or open polygon on the XZ, XY or YZ construction plane at a height, with fill, divisions and a prim group; it is also an interactive **Poly Draw** viewport tool (rail and Enter shortcut) that creates a PolyDraw node on the first click and writes Points on the construction plane. **PolyFill** fills boundary loops of the selected primitives with a logical n-gon or a triangle fan, keeping or replacing the originals and reversing the winding on request. **PolyFrame** writes `N`, `tangentu` and `tangentv` frames from point or face normals and the longest, first or shortest edge, with an orthogonal option. **PolyExpand2D** offsets the selected region in the XZ, XY or YZ plane with walls, keep original and an output prim group. **PolyPath** walks point order or connected edges between Start and End with divisions, closed and reverse options. **PolyKnit** bridges curves into quads with close, flip alternate, divisions and keep curves.
- **Wiring and proof:** all six nodes are in the New shelf and the category menus, cook in desktop and browser, and are covered by `sop_polyedit::tests`, `nodes::tests::poly_edit_sops_are_wired_with_full_parameters_and_cook` and `app::history_tests::poly_draw_tool_clicks_out_polygon_points_on_the_construction_plane`; docs scene `poly-edit` (`--ui-shot poly-edit`, `?pane=poly-edit`) with shots in `docs/shots/poly-edit/`.

### UV gaps

- **Multiple UV sets:** `uv_set_names` lists every point vector attribute that starts with `uv` (`uv`, `uv2`, ...); the UV View shows a UV Set selector and draws islands, seams, distortion and the footer for the chosen set; UV Texture writes `uv` and `uv2` from separate axes and the UV nodes (Project, Unwrap, Layout, Noise, Relax, Smooth, Stitch, Transfer, Transform, Flatten, Pack, UDIM Tiles, UV Bake, Fuse, Pelt) pick a UV Attribute by name.
- **UDIM up to 10 x 10:** UDIM Tiles packs up to 100 tiles (1001 through 1100); a 100-island 10 x 10 test reaches tile 1100.
- **Texture Border:** new Texture Border SOP adds border quads around selected UV islands (UV Attribute, Width, Segments, Group) without changing other UV sets.
- **Per-face texture assignment:** new Material Assign SOP writes per-face `shop_materialpath`, `texture` and `uvset` string attributes on selected primitives (Group, Material, Texture, UV Set); the glTF/GLB exporter splits primitives by assigned texture, adds one image, texture and material per texture URI and sets `TEXCOORD_1` when the face picks `uv2`.
- **Normal, AO and curvature bakes:** UV Bake has a Map menu (Base Colour, Normal, Ambient Occlusion, Curvature), Samples (16), Distance (1.0) and Strength (1.0). Normal writes a tangent-space normal map, Ambient Occlusion casts a ray-cast hemisphere per point, and Curvature uses the mean Laplacian around each point; every map exports RGBA PNG tiles beside the model through `write_baked_pngs`.
- **Tests and docs:** unit tests for every UV gap in `sop_uv::tests`, `uv_bake::tests` and `geometry_types::tests`; docs scene `uv-sets` (`--ui-shot uv-sets`, `?pane=uv-sets`) with shots in `docs/shots/uv-sets/`; [docs/UV.md](docs/UV.md) documents the new nodes and bake maps.

### Group tools and visualisation

- **Group tools:** `src/sop_groups.rs` implements Group Create, Group Combine, Group Expand, Group Shrink, Group Promote, Group Transfer and Group Delete on point, primitive, vertex and edge groups. Group Combine takes union, intersection or difference and updates all four classes at once (including primitive groups); Group Expand and Group Shrink take a Class choice (Guess, Point, Primitive, Vertex, Edge) and Shrink removes entities touching boundary points; Group Promote takes From Class and To Class; Group Transfer samples by nearest member and takes a Class; Group Delete removes the named group from every class. A new `GroupShrink` node kind brings the library to 578 kinds and 574 geometry SOPs, and Group Promote/Transfer/Expand are wired to the new module with full parameters.
- **Group visualisation:** the Scene View can overlay group members for all four classes (points, vertices, edges and primitives) from a scene toolbar toggle, with per-class colours, accent selection and a legend card listing up to eight groups and their class. The docs scene `groups` (`--ui-shot groups`, `?pane=groups`) shows the overlay with shots in `docs/shots/groups/`.
- **Tests:** eight unit tests in `src/sop_groups.rs` cover create/delete on all four classes, combine on primitives, expand/shrink on points, primitives, edges and vertices, promote between all classes, transfer for all classes, and explicit-class transfer; `viewport::tests::group_visualisation_paints_all_four_group_classes` checks the overlay painters.

### VEX gaps

- **Struct methods:** struct bodies can declare methods (`float twice() { return mass * 2.0; }`); methods take typed parameters with defaults, read fields and `this`, write fields back with `field = ...` or `this.field = ...`, and return values. Calls use `Expr::MethodCall` in the AST and `Instr::MethodCall` in the bytecode VM, which delegates to the same `call_method` path as the interpreter, so both engines agree on results and errors.
- **Volume bindings:** `vex::run_volumes` runs a snippet once per voxel over every dense volume in a geometry. Each volume field binds as `@<field>` (`@density`), `@P` is the voxel centre, writes go back to the existing grid and a write to a new float field creates a new volume with the same grid. The DOP VEX Microsolver's Volumes run over now executes over object volumes instead of returning an error (objects without volumes still report `no volume data on the selected objects`), and DOP output carries the edited volumes. POP carries source and collision volumes on its state; POP Wrangle/VOP expose each field as a particle float binding sampled at the particle and to `volumesample()`.
- **VEX from Python/HOM:** `hou.vex(snippet, geometry=None, run_over="points")` and `Geometry.vex()` run a snippet from Python on a Geometry (or geometry data) for points, vertices, primitives, detail or volumes, return the cooked Geometry and raise `hou.OperationError` on a VEX error. Volume records pass through the Python geometry conversion.
- **Tests and docs:** bytecode/interpreter parity tests for struct method results and errors and volume bindings; DOP, POP and Python tests for volume runs and `hou.vex`; docs scene `vex-gaps` (`--ui-shot vex-gaps`, `?pane=vex-gaps`) with shots in `docs/shots/vex-gaps/`; [docs/VEX.md](docs/VEX.md), [docs/DOP.md](docs/DOP.md), [docs/POP.md](docs/POP.md) and [docs/PYTHON.md](docs/PYTHON.md) describe the new bindings and limits.

## [0.8.1] - 2026-12-29

### Attribute operators

- **Delete, Rename, Swap, Combine and Remap:** `src/attr_ops.rs` implements the five attribute SOPs with parameter panels in the node editor (`AttributeDelete`, `AttributeRename`, `AttributeSwap`, `AttributeCombine`, `AttributeRemap` node kinds). **Attribute Delete** takes a group, a comma-separated pattern list with `*` and `?` wildcards, an invert switch and an attribute class (all, point, vertex, primitive, detail) and keeps the selected geometry groups in step. **Attribute Rename** matches wildcard patterns and has two modes: parts of a name (old part, new part, optional whole name, invert, ignore case) and rename to a different name (exact or `*` destination, which takes the whole matched source name; `$1` is the matched text). **Attribute Swap** exchanges two names, or every pair in a comma-separated list, across the chosen class, keeping column types. **Attribute Combine** copies, adds, subtracts, multiplies, divides, averages, takes maximum or minimum or joins text from a list of source attributes into a destination attribute (Join Text writes a string array when any source is a string array). **Attribute Remap** replaces, remaps or maps values with an input range and output range, out-of-range clamping, a group mask, an optional source attribute and destination name, regular-expression matching with `$1` group expansion, and `_N` suffixes when several attributes match without a capture group.
- **Runs everywhere:** every node cooks in the Scene View, `stream cook`, `hython` / Python panels (the Python bridge now converts integer attribute columns in both directions for point, vertex, primitive and detail classes) and the browser build; the result is listed on the geometry's attribute list. `src/attr_ops.rs` unit tests and `tests/attr_uv_batch.rs::attribute_sops_prove_each_node_on_the_geometry_attribute_list` (hython builds every node and reads each result from the geometry) prove the five nodes.

### UV unwrap, noise, UDIM tiles and UV bake

- **Box and seam-cut projection:** UV Project has a fifth mode, Box, which puts the six faces into a 3 x 2 atlas of face cells with a 0.01 inset and cuts the face boundaries. Cylindrical and spherical projections have Cut seam (on by default), Seam angle (180 degrees), Seam group (`seams`) and Seam cutoff; seam triangles are split and duplicated so the chart stays continuous across the u = 0/1 wrap (`split_wrap_seam`).
- **Geodesic sphere unwrap:** UV Unwrap Method 3 (Geodesic sphere) and method 0 for sphere-like islands build a 2:1 pole-to-pole strip from the geodesic antipode shortest path and azimuth traversal over the island graph, unwrap the seam cut and write the cut edges to the seam group. Unused points park inside the first tile instead of at 0,0.
- **Even texel-density packer:** UV Layout has a Texel density menu (Even texel density, Normalize islands); the packer equalises each island's UV area to its world area and scales all islands with one shared scale, keeping padding. UDIM packing uses the same equalisation and balances islands across tiles without crossing tile boundaries.
- **UV View:** the pane is an interactive 2D layout: islands are drawn with per-island colours, an island is selected by clicking it (accent outline, other islands dimmed in Islands mode, footer readout with points, triangles and texel density), the UDIM tile grid is drawn with 1001+ numbers and used/unused tiles, clicking a tile cell selects it, and the footer names the selected tile. The Scene View shows a clickable UDIM tile badge (`UDIM 2x1 · tile 1002`) at the bottom right and renders the active tile.
- **UV Noise SOP:** `UvNoise` moves UVs with Perlin or Worley noise sampled at the point position; parameters UV attribute, Noise, Amplitude, Frequency, Seed, Move U and Move V axis mask. Each moved UV is clamped inside its tile cell, so the layout and UDIM boundaries hold.
- **UDIM Tiles SOP:** `UdimTiles` packs islands into a `Tiles U` x `Tiles V` grid, numbers tiles 1001+ (`1001 + column + 10 * row`), writes the point integer `udim`, detail `udim_tiles_u`, `udim_tiles_v`, `udim_tile_count` and `udim_tiles` attributes. The glTF exporter splits mesh primitives by triangle tile and writes one material per tile; with a bake it writes one PNG per tile (`model_1001.png`, ...) and one texture per tile with external URIs in `.gltf` (embedded in `.glb`).
- **UV Bake SOP:** `UvBake` bakes the active scene material (graph, VEX Surface, textures) or a constant colour into a square RGBA texture at 256, 512, 1024, 2048 or 4096 pixels per tile, with padding and average-colour fill for uncovered texels. The Scene View overlays the baked texture on the model; the Parameters pane shows the bake progress line (`Baking ...` then `Baked 512x512 · N tile(s) · source · N ms`); the exporter writes the PNGs beside the model and references them from the glTF material. Native row bands bake in parallel; wasm bakes sequentially.
- **Docs scenes, shots and tests:** `--ui-shot attribute-ops|uv-unwrap|uv-noise|udim|uv-bake` and `?pane=...` open five docs scenes; desktop and browser shots are under `docs/shots/{attribute-ops,uv-unwrap,uv-noise,udim,uv-bake}/`. `sop_uv::tests` adds geodesic, even-pack, box/seam, UV noise and UDIM tests; `uv_bake::tests` adds three; `tests/attr_uv_batch.rs` proves the nodes through hython and the glTF export. The library now has 573 kinds (273 primary entries, 300 breadth presets) and 569 geometry SOPs. See `docs/UV.md`.

### Release tooling

- **Version:** `Cargo.toml` and `Cargo.lock` are bumped to 0.8.1 and this changelog adds the `## [0.8.1]` section; the annotated tag `v0.8.1` drives the release workflow that builds the Windows, Linux and macOS archives, the standalone `Stream-0.8.1-windows-x64.exe`, the source archives and `SHA256SUMS.txt`.

## [0.8.0] - 2026-12-28

### Polygon modelling SOPs

- **Real operators:** `src/sop_poly.rs` implements PolyExtrude (group, distance, inset, divisions, twist, front translate/rotate/scale, side and front primitive groups), PolyBevel (distance, group, segments, profile, angle limit, hard corners, open-edge handling), PolyBridge (two groups, divisions, smoothness, twist), PolySplit (Point Cuts and Edge Cuts modes, axis, position, face group), PolyCut (plane axis and position, persistent `cut` edge group), PolyCap (group, cap mode, minimum area, `cap` primitive group) and PolyDoctor (weld distance, normal check, fix, report attributes for points before/after, primitives, open edges, non-manifold edges, degenerate primitives, repaired elements and manifold state). Every tool has its full parameter list in the inspector and the shelf.
- **Plane gizmo and undo:** a selected PolySplit or PolyCut draws a plane quad, normal arrow, diamond handle and label in the Scene View; dragging the handle moves the Position parameter with viewport snapping and records one undo step for the whole drag, and Ctrl+Z restores the starting plane (`app::history_tests::poly_plane_gizmo_drag_moves_the_cut_and_is_one_undo_step`).
- **Wiring and tests:** the seven SOPs are real `NodeKind` definitions in `src/nodes.rs` with evaluation wrappers; `nodes::tests::new_polygon_sops_are_wired_with_full_parameters_and_cook` checks all parameter labels and that each node changes geometry, writes its groups and reports; the library now has 570 kinds (270 primary entries, 300 breadth presets) and 566 geometry SOPs.
- **Shots:** `--ui-shot poly-tools` and `?pane=poly-tools` open a Grid → PolyExtrude → PolyBevel → PolyCut docs scene with the plane gizmo; desktop and browser shots under `docs/shots/poly-tools/`.

### UV toolset and UV View

- **Operators:** `src/sop_uv.rs` implements UV Project (planar, cylindrical, spherical and camera projection with axis, centre, scale, rotate, camera position/target/FOV), Auto Seam (dihedral-angle edges found on position-welded topology so primitives with duplicated per-face points still get their hard edges, plus boundary and spanning-tree cut fallback), Unwrap (LSCM with angle-based fallback and optional LSCM-only/angle-only mode), Flatten, Relax, Smooth, Stitch, Transfer (nearest point, nearest surface and by distance with falloff) and Layout (shelf packing, padding, optional rotate to fit). Seams are a persistent edge group (`seams` by default) that survives unwrap, flatten, relax, smooth, stitch and layout.
- **Packing and distortion:** shelf packing uses a near-square shelf width, scales the whole shelf block into 0..1 and keeps the requested padding between islands; the UV distortion map measures each island against its own median log triangle-area scale, so normalisation does not saturate the heat map.
- **UV View:** the UV View pane has Shaded / Islands / Distortion chips; Islands draws per-island fills and seam edges, Distortion draws the per-island heat map and legend, and the header line reports UV count, island count, seam count and mode.
- **Tests and shots:** `sop_uv::tests` covers projection modes, auto seams, seam cutting, unwrap methods, flatten, relax, smooth, stitch, transfer, layout padding and distortion; `nodes::tests::uv_and_attribute_sops_are_wired_and_keep_typed_attributes` checks the node wiring; desktop and browser shots are in `docs/shots/uv-tools/` and `docs/shots/uv-distortion/` (`--ui-shot uv-tools|uv-distortion`, `?pane=uv-tools|uv-distortion`).

### Attribute operators and Attribute Visualise

- **Operators:** `src/sop_attr.rs` implements Attribute Create (float, integer, vector, string, dictionary, float array, vector array and string array in every class), Adjust (add, subtract, multiply, divide, set; float, vector and integer targets), Copy, Transfer (nearest point, nearest surface, by distance with falloff), Promote between point, vertex, primitive and detail classes, Blur, Noise and Visualise (point, vertex or primitive class; Heat, Viridis, Grayscale and Hue palettes; manual or automatic range).
- **Type preservation:** dictionary, string-array, vector-array and numeric-array columns keep their types and rows through Create, Adjust, Copy, Transfer, Promote, Blur, Noise and Visualise; only the targeted numeric attribute changes.
- **Viewport legend:** Attribute Visualise writes the point/vertex colours and detail attributes for the active attribute name, palette, range and range flag; the Scene View draws a bottom-left legend card with the attribute name, palette strip and minimum/maximum values.
- **Tests and shots:** `sop_attr::tests` covers every attribute type and class; the node test above checks the wired nodes and typed preservation; `--ui-shot attributes` and `?pane=attributes` open Sphere → Attribute Noise → Attribute Visualise with the Heat ramp and legend; shots are in `docs/shots/attributes/`.

### Menu bar height at 100 % and Settings at 150 % type

- **Menu bar:** the dense menu bar is now 24 px at 100 % (30 px comfortable; 36 px dense / 45 px comfortable at 150 %) instead of 34/42 px. `components.bars.menu` and `scale_metrics` clamp to `control + 2` rather than the kit segmented height, and the workspace Build/Main switch is drawn by `theme::compact_segmented` at the bar's inner height. `tests/font_scale.rs` checks the new heights and paints the compact switch inside the bar.
- **Settings at 150 %:** at `font_scale >= 1.4` with a live preview open, `workbench.rs::settings_view` splits the right column into the settings rows (40 % width) and a three-column live preview side by side, so the dense 1280x800 window has no vertical scroll at 150 %. `tests/settings.rs` adds the `(Dense, 1280, 800, 1.5)` case with a no-scroll fit assertion; `--ui-shot settings-font150` and the `settings-font150-*` shots (desktop and browser) show the split layout.

### Release tooling

- **Version validation:** `scripts/resolve-version.sh` wraps `tools/resolve-version.sh`; it accepts an explicit `vX.Y.Z` tag (or HEAD tag / `GITHUB_REF_NAME`), requires `Cargo.toml` to hold the same version and `CHANGELOG.md` to have a matching `## [X.Y.Z]` section, and prints `<tag> <version>`.
- **Version:** `Cargo.toml` is bumped to 0.8.0 and this changelog adds the `## [0.8.0]` section; tag `v0.8.0` drives the release workflow that builds the Windows, Linux and macOS bundles, the standalone `Stream-0.8.0-windows-x64.exe`, source archives and `SHA256SUMS.txt`.


### Regrouped Workbench gallery in the same style

- **Groups and grid:** every Workbench specimen now sits under the shared collapsible section header (chevron, heading, one thin rule, open by default; click to fold) in six groups: Colour (surfaces, ink and accent, status, spectrum, gradient, colour field), Typography (twelve roles, four per cell), Inputs (text, code, note), Controls (selection, flags, token buttons), Data (property grid, table, path and status) and Feedback (states, badges/pills/keys, overlays and toasts). Each group is one even three-column grid with one cell width, `(available width − 2 × gutter) / 3`, and one gutter (two `toolbar.gap`) between cells and rows.
- **Slim header and less chrome:** the Workbench header is now only the title "Workbench" and the Settings button; the duplicate Theme button, Dense/Comfortable segmented bar and px readout were removed because Settings owns those controls. Heavy boxes and outlines around specimen groups are gone: groups separate by spacing and the single section rule; the only colour, size and radius values come from the Full Spectrum tokens. `--ui-shot workbench` still renders the full workspace window, and the new `--ui-shot workbench-gallery` renders the pane alone for the docs gallery shots; `?pane=workbench` is unchanged.
- **Token buttons:** Apply, Reset, Delete, Disabled, the overlay triggers and the Settings preview buttons use the token-driven `ui::action_button`, so control height, corner radius, border weight, accent, button style and status colours set in Settings all show on a real button.
- **Tests:** `workbench::tests` adds `workbench_groups_share_one_even_grid` (six group headers in order, three equal columns on one pitch, four roles per typography cell, header and Settings button edges) and keeps the spacing guard; `tests/settings.rs` still covers the Settings-driven geometry.
- **Shots:** `docs/shots/visual-system/workbench-{dark,light}-{1440x900,1280x800}.png` and `workbench-browser-{dark,light}-{1440x900,1280x800}.png` re-rendered from the regrouped gallery (pane only).
- **Docs:** README, `docs/THEME.md`, `docs/DESIGN_SYSTEM.md`, `docs/AUDIT.md` (defects 14 and 15, accepted behaviour and shots) and `docs/ROADMAP.md` (notes only, nothing marked done) updated with this batch.

### Settings screen in the Project Settings reference layout

- **Layout:** `src/workbench.rs::settings_view` follows the workstation Project Settings reference: a slim title bar with "Stream Settings" and Reset to defaults, a narrow sidebar of single-line categories (Appearance, Colour, Shape, Spacing, Components) with the active item highlighted, and a right column with the search field, the selected category heading and its rows, then the Live preview section. Each row puts its label and one short help line on the left and its control in a shared control column on the right so every control ends on the same right edge; category and preview headers share a chevron, heading and one thin rule and open by default. Search filters both sidebar categories and rows. Only the right column scrolls; the title bar and sidebar stay fixed and the window frame never scrolls (`settings_fit` records the right-pane viewport).
- **New tokens and settings:** optional version-1 overrides and token fields for Success, Warning, Danger and Info colours (picked `#RRGGBB` becomes `line`; `wash` mixes into the surface; `ink` steps towards white or black until it reads at WCAG AA on every surface and on its own wash), Border weight (1–3 px, `Tokens.border`; Stream hairlines and token outlines read it), button style (Solid / Outline / Soft restyling the primary `ButtonTokens` and drawn by the new token `ui::action_button`), toggle style (Switch / Checkbox in `ui::switch`), tag style (Soft / Solid / Outline restyling every badge and pill tone) and panel header style (`components.header`, Bar / Rule / Plain). Every new key is optional and its default is skipped, so the default file stays `{"version":1,"theme":"dark","density":"dense"}` and old files load unchanged.
- **Live preview:** the preview section shows real components for the current tokens: token action buttons, a field with toggle, check and select, badges, pills and keys, colour swatches, three type roles and a sample panel header. The header keeps only the title and Reset to defaults; defaults-loaded and not-saved notices show at the top of the right column.
- **Tests:** `tests/settings.rs` rewritten for the new layout (`changed_settings_reach_the_rendered_settings_pane_and_survive_a_restart` checks every setting reaches painted shapes; `settings_frame_stays_fixed_while_the_right_pane_scrolls` checks the header and sidebar at dense 1280x800 and comfortable 1440x900 at 100 % and 125 % type and proves the right pane scrolls on its own); `workbench::tests` adds category coverage, search filtering, sidebar and collapse clicks and the spacing guard; `tokens::style_tests` covers status derivation legibility, button, tag and header styles and the border clamp.
- **Shots:** `docs/shots/visual-system/settings-<state>-{dark,light}-{1440x900,1280x800}.png` and `settings-<state>-browser-{dark,light}-{1440x900,1280x800}.png` for `appearance`, `colour`, `shape`, `spacing`, `components`, `search`, `collapsed` and `font125`.

### Compile to VEX for VOP networks

- **Toolbar action and read-only panel:** the VOP Network toolbar has a **Compile to VEX** button (`App::vop_vex_open`, `vop_vex_node`, `vop_vex_copied`, passed through `PaneViewer`). While open, `panes.rs::vop_vex_panel` compiles the selected node's graph every frame with `Graph::compile_vex(Target::Geometry, bind)` (the node's bind, `amount` when empty, matching the cook) and draws the source in the `code` role inside a `semantic.sunken` frame with a `border_subtle` hairline, `components.kit.control` radius, `components.toolbar.pad` margin and a scroll area capped at 14 code lines. A summary line under the header row shows node count, output names, bind and line count (truncated with a tooltip in a narrow dock, so the Copied note never collides with it). **Copy** puts the exact source on the clipboard (CopyText) and shows **Copied** for 1.5 s. The button toggles to **Hide VEX**; selecting another node or leaving the pane closes the panel. No new tokens; light and dark use the same roles.
- **Compile errors name the node:** `vop_vex_error_line` formats `Node {id} ({kind}): {message}` with the node name in quotes when set, drawn in `semantic.danger.wash` / `line` / `ink` with no Copy button (unknown kind, unwired Output, cycle, Subnetwork without inner graph or Sub Output, Texture with an empty path).
- **Coverage:** all 45 `VopKind::ALL` kinds compile to VEX (the node table in `docs/VOP.md` gains the UV row); no VOP node falls back to a separate VOP interpreter, because the VOP cook compiles to VEX and runs it through the shared `vex::run_mode` engine, which is itself interpreted (no native code).
- **Browser:** `web.rs` maps `?pane=vop` to the docs VOP network scene and `?pane=vop-vex` to the same scene with the panel open; the desktop and browser builds run the same `vop_vex_panel` code.
- **Tests:** `src/vop.rs::compiled_vex_matches_the_vop_cook_on_the_same_geometry` builds a 20-node network, compiles it, and runs the same grid geometry and bind through `vop::run` and through `vex::run_mode(program.source(), ...)`; positions, colours, output vectors and the floats `wave` and `banded` agree within 1e-5. `compile_errors_name_the_node_that_cannot_compile`; `panes.rs::vop_vex_panel_shows_source_copies_it_and_names_a_failing_node` (Copy emits a CopyText command with the source; an unwired Output prints `Node 7 (Output): ...` with no Copy button); `app.rs::compile_to_vex_button_opens_the_read_only_panel_and_copy_copies_the_source` (clicks the real toolbar button in the docs "vop" workspace, checks the panel opens and Copy copies the source); `uishot.rs::every_pane_draws_at_two_sizes` includes `vop-vex`.
- **Shots:** `docs/shots/vop-vex/vop-vex-{dark,light}-{1440x900,1280x800}.png` (desktop, `--ui-shot vop-vex`) and `vop-vex-browser-{dark,light}-{1440x900,1280x800}.png` (browser, `?pane=vop-vex`).
- **Docs:** README, `docs/VOP.md` (UV row, Coverage and fallback, Compile to VEX panel, editor bullet, Known gaps), `docs/THEME.md`, `docs/DESIGN_SYSTEM.md`, `docs/AUDIT.md` (defect 13, shots), `docs/ROADMAP.md` and this changelog updated.

### Settings fits dense 1280x800 and comfortable 1440x900

- **Compact preview:** the Settings pane now draws a compact form of the four-column specimen (`compact = true` on the column builders): Surfaces (8 chips), Typography with six roles (display, title, heading, body, caption, code), States with the loading state and disabled check, Ink and accent (8 swatches), Status (6 swatches), Spectrum as one chip strip, Badges, pills and keys (Done, Paused, Failed, Info; Running, Blocked; Ctrl and S keys), Text and code (two inputs, error note, two-line VEX editor), Overlays and toasts (Drawer, Dialog, Confirm), Buttons (Apply, Reset, Delete, Disabled), Property grid (Name, Colour, Mix) and Table (two rows). The Workbench screen keeps the full twelve-role specimen with the empty state, gradient editor, prose editor, Selection grid, three-row table and full overlay rows, path and status line. The header, band and preview are separated by one hairline with an S1 space on each side instead of the toolbar gap. Every setting stays visible in the two-row band.
- **Fit measurement and test:** `workbench::settings_fit(ctx)` records the preview content and viewport sizes each frame. `tests/settings.rs::settings_fits_without_a_scroll_at_dense_1280x800_and_comfortable_1440x900` renders the pane at the height the app chrome leaves and asserts content <= viewport plus every setting label and section title inside the pane: content / viewport 259 / 406 (dense 100 %, pane 562), 274 / 345 (dense 125 %, pane 501), 319 / 434 (comfortable 100 %, pane 630), 335 / 365 (comfortable 125 %, pane 561).
- **Shots and docs:** new shots `settings-{dark,light}-{1440x900,1280x800}.png`, `settings-comfortable[-browser]-{dark,light}-1440x900.png`, `settings-dense125[-browser]-{dark,light}-1280x800.png` and `settings-comfortable125[-browser]-{dark,light}-1440x900.png`; the radius 0/16 and font 75/150 shots (desktop and browser) were re-rendered on the new Settings layout. README, `docs/THEME.md`, `docs/DESIGN_SYSTEM.md`, `docs/AUDIT.md` (defect 12, accepted behaviour, shots), `docs/ROADMAP.md` and this changelog updated.

### Font scale reaches icons, badges, pills and bar heights

- **Tier 3 bars:** new `BarTokens` (`components.bars`) holds the dense chrome heights plus the density control delta: menu (floor: the kit segmented workspace switch + 2 px = 34 px dense, 42 px comfortable), shelf tabs (26 / 32), shelf (44 / 50), shelf cell (40 / 46), shelf icon (20), pane toolbar (28 / 34), status (24 / 30), timeline (84) and the timeline transport row (32). `tokens_with` scales icons, badge and pill geometry and every bar with the font factor and clamps each against the content it holds: icon 8..control - 6, badge/pill height at least the micro line + 6 px, menu bar at least the workspace switch + 2, shelf at least one tool cell + 4, status at least the caption line or icon + 2, timeline at least the transport row + ruler floor. Dense 100 % values: badge 18, pill 20, icon 13, menu 34, shelf tabs 26, shelf 44, toolbar 28, status 24, timeline 84; at 150 %: badge 27, pill 30, icon 16, menu 51, shelf tabs 39, shelf 66, toolbar 42, status 36, timeline 126; at 75 % badges 14, pills 15, icon 10 and the bars clamp to their floors.
- **Kit and raw fonts:** `theme::kit_theme_for` installs the scaled icon metric (`theme.metrics.icon = scale.icon`), `theme::regular` / `medium` / `semibold` / `mono` multiply their size by the active font factor (rounded to 0.5 px), and `theme::apply_with_overrides` stores its overrides on the egui context so `tokens_for(ui)` paints widgets with the explicit tokens (tests and shots) without reading saved settings.
- **Chrome:** `icons::icon_button_sized` scales its glyph with the factor inside a 3 px inset, shelf tool cells read `bars.shelf_cell` / `bars.shelf_icon`, `app.rs` and `panes.rs` read `components.bars` instead of fixed bar constants (and the timeline ruler and transport row follow the bar height), the transport row's fixed widths (Frame/In/Out/FPS fields, Playback, Key All Channels, Auto Update) scale with the factor, and the workbench swatch elides its name to the room left beside the hex value.
- **Tests and shots:** new `tests/font_scale.rs` checks the token clamps at 75 / 100 / 125 / 150 % for both densities and themes, then paints a badge, an icon button, a pill and each of the six chrome bars through the real primitives and checks the painted text, dots, icon strokes and kit controls stay inside bounds. New shots: `docs/shots/visual-system/settings-font{75,150}-{dark,light}-{1440x900,1280x800}.png` and the browser `settings-font{75,150}-browser-{dark,light}-{1440x900,1280x800}.png`. The 100 % menu bar is 10 px taller than before in each density because the kit segmented workspace switch no longer clips (defect 11).
- **Docs:** README, `docs/THEME.md` (font scale row, `BarTokens` limits), `docs/DESIGN_SYSTEM.md` (limits for the kit radius and the font scale), `docs/AUDIT.md` (defect 11, accepted behaviour, shots), `docs/ROADMAP.md` and this changelog updated.

### Kit widgets follow the radius token

- **Vendored kit:** `opencodepers-ui` at the pinned commit `6c3377b` is copied to `vendor/opencodepers-ui` and patched through Cargo `[patch]` (`vendor/opencodepers-ui/PATCHES.md`). Its `Theme` gains `radius` (control corner radius) and `overlay_radius` (overlay corner radius) fields and `Theme::with_radius(control, overlay)`; `Theme::apply` writes both into the egui widget, menu and window corner radii. Every kit component that painted `tokens::radius::CONTROL` paints `theme.radius`; the modal frame, focus ring, checkbox, checkbox-style toggle, `Join` corners and accent picker follow the same radius family instead of fixed 4 px, 3 px, 5 px and 6 px constants.
- **Tier 3 tokens:** new `Components.kit` (`KitTokens { control, overlay }`): `control` is the base corner radius (0–16 from Settings), `overlay` is derived as base + 2. `components.checkbox.radius` now takes the base radius (the kit checkbox reads the control token), `theme::kit_theme_for` installs the kit with `with_radius(kit.control, kit.overlay)`, and `theme::apply_with_overrides(ctx, mode, density, &Overrides)` applies explicit overrides for tests and shots without touching saved settings. Radius 0 gives square controls; radius 16 rounds them; modals and overlays are 2 px at radius 0 and 18 px at radius 16; key chips stay at 2 px.
- **Shots and flags:** `--ui-shot` accepts `--radius 0..16` and `--font-scale 75..150` as shot-only settings (never read or written to the user's file); the shot Settings band now shows the theme and density the shot renders with. New shots: `docs/shots/visual-system/settings-radius{0,16}-{dark,light}-{1440x900,1280x800}.png` and the browser `settings-radius{0,16}-browser-{dark,light}-{1440x900,1280x800}.png`.
- **Tests:** new `tests/kit_radius.rs` paints a button, a text input, a select, a checkbox, a segmented bar and a modal through the real kit at corner radius 0, 4, 8 and 16 in dark and light, checks the painted corner-radius field and probes the corner geometry. `tokens::tests::overrides_write_tier_two_and_tier_three_values` checks the new kit tokens.
- **Docs:** README, `docs/THEME.md`, `docs/DESIGN_SYSTEM.md`, `docs/AUDIT.md` (defect 10; accepted behaviour; shots), `docs/ROADMAP.md` and this changelog updated.

### Engineering quality

- Expanded root `AGENTS.md` into a full development contract covering real feature functionality, end-to-end workflows, regression and failure-path tests, data integrity/recovery, security, reliability, performance, accessibility, desktop/browser parity, visual QA and evidence-based completion.

### Design guidance

- Added root-level `design.md` as the contributor/agent visual-quality contract for Stream's existing token engine, primitives and shared UI kit. It adds explicit icon-spacing, border-inset, alignment and close-up screenshot QA rules without replacing Stream's design system.

### Settings screen

- **Settings pane:** `Pane::Settings` (File → Settings…, Windows → Settings, the Settings button in the Workbench header, `--ui-shot settings`, browser `?pane=settings`) shows the whole component workbench as the settings view: a live two-row settings band above the same four specimen columns, with Reset to defaults in the header. The Workbench pane is unchanged except for the Settings button; `--ui-shot workbench` and `?pane=workbench` still open it.
- **Live settings:** Theme (System / Light / Dark), Density (Dense / Comfortable), Font scale (75–150 %), Accent colour (shared colour field), toolbar Gap (1–12), Pad (2–16), Row (18–40), Control (18–40) and Corner radius (0–16). Each edit applies at once to the real app and the browser build: it writes the settings, reinstalls the theme and requests a repaint. The workbench header Theme button, the Display menu and Ctrl+Shift+T flip to the opposite explicit theme and persist it; System follows the OS/browser colour scheme live (rechecked each frame).
- **Tokens stay the source of truth:** `tokens::Overrides` and `tokens::tokens_with(mode, density, &Overrides)` apply the settings on top of the default tables; with no overrides the result equals `tokens(mode, density)` exactly. Overrides write Tier 2 sizes (control, gap, panel pad, row/table row) and the accent family, then rebuild Tier 3: `components.toolbar` gap/pad/row, every control height, table and property row heights, Tier 3 radii (controls base, checkboxes base − 1, flyouts/tooltips/toasts base + 2, drawers/dialogs base + 4; pills/switches/progress stay full) and the twelve type roles (sizes to 0.5 px, line heights to whole pixels, ≥ size + 2 px). A custom accent derives hover/pressed shades, a wash, `on_accent` (black or white, whichever reads better on the fill) and an `accent_text` stepped until it reaches 4.5:1 on every surface and on its own wash; the destructive label stays white on the fixed danger fill. `theme::tokens`, `tokens_for`, `kit_theme_for` and `apply_for` read the active overrides; the kit theme gets the custom control/pad/gap/panel pad and scaled fonts in its metrics, and egui visuals get the custom popup and widget radii.
- **Persistence:** new `src/settings.rs` stores version 1 JSON (`version`, `theme`, `density`, plus only the overrides in use). Desktop writes `STREAM_SETTINGS_DIR/settings.json`, else `~/.stream/settings.json`, through a temp file and rename; the browser writes the same JSON to `localStorage` under `stream.settings` (`web-sys` `Storage` feature added). Settings load before the first frame (desktop `main.rs`, browser `web.rs`); a missing file is plain defaults. An older/newer/version-less file, invalid JSON, a damaged shape or an out-of-range value falls back to defaults with a clear message in the status-bar warning and in a banner at the top of the Settings band until the next successful save. Reset clears every override, returns to dark and dense, saves and applies; a value equal to the active density's default is stored as no override so it follows density again.
- **Docs and shots:** README, `docs/THEME.md` (Live settings section, accent derivation, storage, limits), `docs/AUDIT.md` (defect 9, accepted behaviour, shots), `docs/DESIGN_SYSTEM.md` (Settings screen section), `docs/ROADMAP.md` (visual system row, checklist, nine defects) and this changelog updated. New shots: `docs/shots/visual-system/settings-{dark,light}-{1440x900,1280x800}.png` and `settings-browser-{dark,light}-1440x900.png`; re-rendered `workbench-{dark,light}-{1440x900,1280x800}.png`, `workbench-comfortable-{dark,light}-1440x900.png` and `workbench-browser-{dark,light}-{1440x900,1280x800}.png` (the header now has the Settings button).
- **Tests:** `settings::tests` (defaults, JSON round trip, normalization, old/newer/broken/out-of-range fallback messages, atomic file save/load, colour helpers); `tokens::tests::default_overrides_equal_the_plain_tokens`, `overrides_write_tier_two_and_tier_three_values`, `one_override_leaves_the_other_tokens_alone`, `custom_accents_stay_legible_in_both_themes`; `workbench::tests` header assertions updated for the Settings button; new `tests/settings.rs` renders the real Settings pane offscreen and proves pad, gap, row pitch, control height, corner radius, accent fill, theme (dark, light, System) and font scale reach the painted shapes, and that a temp settings file restores them across a simulated restart. `uishot::tests` renders the new `settings` shot too.
- **Still uneven:** the shared kit draws its own buttons, inputs, selects, checkboxes, segmented bars and modals with hard-coded 4 px (controls) and 6 px (overlays) radii, so corner radius does not reshape those kit widgets; key chips keep 2 px. Font scale moves text roles and kit text, not icons, badges, pills or fixed bar heights. On the Settings screen at dense 1280x800 the two-row band makes the specimen columns scroll; all settings stay visible.

### Workbench spacing polish

- **Toolbar token:** `Components.toolbar` (`ToolbarTokens`) is a new Tier 3 spacing group: `gap` (4 px dense, 6 px comfortable), `pad` (7 / 10) and `row` (24 / 30), filled from the density scale. `theme::apply_for(ctx, mode, density)` installs one mode and density without the process switch; `theme::dark_for`, `theme::density_for` and `theme::segmented_height` support it.
- **Workbench pane:** the pane keeps `Margin::same(pad)` on all four sides; the header title, subtitle, control-size readout, density switch and theme button share one centre line; the four columns use one gap token and a two-gap gutter; button, badge, pill, key, input and overlay rows use the same gap; the twelve type rows and the swatch grid stack on the shared `row` height, matching table rows; chips, inputs, gradient, drawer, dialog, confirm, colour fields and toasts read spacing tokens.
- **Workspace chrome:** the top bar, shelf tabs, shelf tools, timeline, status bar, pane toolbars and dock tab bar use the same `gap` and `pad`, density-scaled icon buttons, tab heights and rows, and fixed bars grow by the comfortable delta (+6 px) so 28 px controls fit; shelf tab and tool cell padding and icon centres read spacing tokens.
- **Docs and shots:** README, `docs/THEME.md`, `docs/DESIGN_SYSTEM.md` and `docs/AUDIT.md` (defect 8; defects 5 and 6 reworded) updated. Re-rendered `workbench-{dark,light}-{1440x900,1280x800}.png`, `workbench-comfortable-{dark,light}-1440x900.png` and the browser workbench shots.
- **Tests:** `tokens::tests::toolbar_spacing_matches_the_density_and_the_theme_does_not_change_it`, `workbench::tests::workbench_spacing_has_no_one_off_numbers` (a guard against numeric literals in workbench spacing) and `workbench::tests::workbench_padding_gaps_and_lists_are_even_in_every_theme_and_density` (renders the pane at 1440 px in dark and light, dense and comfortable and checks pane pad, column pitch, chip and button gaps, header centre line and list row pitch).

### Houdini add-ons 5: docs, screenshots and trial asset

- **Docs:** new `docs/ADDONS.md` gives the scope, a section-by-section table of what is read and what is not, the CLI and MCP commands, the store layout, operator definitions and parameter templates, the Add-ons pane, network menu, add-on nodes, scene files, the browser build, every Python section (what runs, what is reported not run, the HOM calls added), the trial asset's parameters, the third-party assets checked, the limits, the test coverage and a suggested reply line for issue #45. `README.md` gains a "Houdini add-ons" section with the commands, the trial asset and the screenshots; the limits sentence now names the Python sections that run and the reports for the handlers that do not.
- **Screenshots:** eight new shots under `docs/shots/addons/`: `desktop-{dark,light}-{1440x900,1280x800}.png` (the Add-ons pane, the Trial Operator Parameters pane with its Python report and the Box → Trial Operator network) and `browser-{dark,light}-{1440x900,1280x800}.png` (the Add-ons pane in the wasm build at `?pane=addons`, with the seeded trial asset, its parameters and the browser limits text).
- **Trial asset:** `examples/addons/stream_trial.hda` is linked from the README section and documented parameter by parameter in `docs/ADDONS.md`; `stream addons install examples/addons/stream_trial.hda` installs it.

### Houdini add-ons 4: Python in assets

- **Asset Python:** the readable Python sections of an add-on now run in the shared embedded Python runner (`python::run_addon_module` and `python::run_addon_handler`, same lock, interpreter and HOM `hou` subset as the Python SOP and startup scripts). `PythonModule` loads once per operator in a session; `OnCreated` runs when a node is created; a parameter's `script_callback` and the operator's `OnParmChanged` section run when a parameter value changes in the Parameters pane (and on Reset). The node's `hdaModule()` / `hm()` reaches the module's functions, `hou.Node.setColor(hou.Color(...))` sets the node colour, and `hou.Parm.set()` writes back to the node's parameter values.
- **Reports:** `addon_reports` on the node records every Python section: what ran, what failed (the last traceback line) and every handler that exists but was not run, with the reason: `OnInputChanged` (input changes are not run for add-on nodes), HScript handlers, `OnDeleted` and other event sections, and every section in the browser build where Python does not run. Reports are saved in the scene file and listed under "Python on this node" in the Parameters pane.
- **Tests:** four new `graph::tests` tests cover the trial asset's `OnCreated` colour, the `twist` and `reset` callbacks, module-level code with a side effect, the `OnParmChanged` handler with `parm_name` and `parm_value`, error reporting for a broken module and handler, and the report lines for handlers that are not run. `addons::run` adds 2 unit tests; the scene reload test now also runs a callback after reload without the asset installed.

### Houdini add-ons 3: install and use

- **Store and CLI:** new `src/addons/store.rs` installs an asset under `~/.stream/addons` (`STREAM_ADDONS_DIR` overrides it): `files/<id><ext>` keeps the original file byte for byte and `registry.json` records the id, source name, format, size, operators and issues. `stream addons install <file>`, `stream addons list` and `stream addons remove <id|file|type>` install, list and remove assets; `install` prints each operator with its parameter count and promoted parameters. A duplicate operator type is refused with the installed id; removing an unknown asset is an error. The browser build keeps installed assets in memory for the page session.
- **MCP:** `stream_addons_install` (`path`), `stream_addons_list` and `stream_addons_remove` (`id`, `file` or `type`) return the same text as the CLI and set `isError` on failure.
- **Add-ons pane:** new `Pane::Addons` (Windows → Add-ons; `?pane=addons` in the browser) lists installed assets with id, format, size, operators, promoted parameters and issues, takes a path or a file picker, removes an asset, and creates a node from an operator. It states the limits for its build: the Contents child network is not cooked, an add-on node passes its first input geometry through, and in the browser assets live in memory and Python does not run yet.
- **Add-on nodes:** `NodeKind::Addon` nodes (`Graph::add_addon_node`) snapshot the operator definition on the node, draw template-driven controls in the Parameters pane (`src/addons/ui.rs`), pass the first input through, and save and load in the scene JSON with their parameter values, operator snapshot, colour and title, with or without the asset installed. The network Add menu lists installed operators (and says when none are installed) and creates a connected node; the Parameters pane shows the operator, its promoted parameters (`amount`, `segments`, `twist` for the trial asset), the tabs and the values.
- **Trial asset:** `examples/addons/stream_trial.hda` (3,306 bytes, generated by `cargo test --locked write_trial_example -- --ignored`) installs as operator `stream::trial::1.0` "Trial Operator" with 11 parameters in two tabs, three promoted, one menu, a ramp, a vector, a button and two Python callbacks. The `addons` docs shot installs it in memory, builds a Box → Trial Operator network and selects the node.
- **Tests:** `addons::` tests pass (25): container 10, dialog 4, operator 5, UI 2, store 3, trial fixture 1. New `tests/addons_cli.rs` (2 tests) runs the real binary through install, duplicate refusal, list, remove, unknown input and a missing file; `tests/mcp_addons.rs` (1 test) speaks JSON-RPC to `stream --mcp`; `graph::tests::addon_node_keeps_operator_snapshot_parameters_and_colour_through_save_and_load` and `app::tests::addons_docs_shot_builds_a_trial_node_from_the_seeded_asset_and_saves_it` cover the node, scene reload and shot.

### Houdini add-ons 2: operator definitions and parameter templates

- **Operator definitions:** `src/addons/operator.rs` builds an operator from the readable sections: type name, script name, label, category, inputs and outputs (labels from `DialogScript`, counts from the `Contents` `<root>.def` wiring block), child node count, and promoted parameters (top-level parameters referenced by a child expression such as `ch("../name")`). `Contents` archives whose root prefix is not `hdaroot` (for example `cache_corals.init`) are read too. Binary `HouLC` contents and missing wiring are reported; the DialogScript parameters still load.
- **Parameter templates:** new `src/addons/dialog.rs` parses the `DialogScript`: name, label, type (float, int, toggle, menu, string, ramp, vector), default, range with hard `!` bounds, menu items, `baseparm`, `parmtag` Python callbacks, dynamic menus, multiparms, parameter order, tabs (top-level `group`) and groups (`group`, `groupcollapsible`, `groupsimple`, `groupradio`). Unknown statements, unknown parameter types, expression defaults, unresolved dynamic menus and baseparms are reported in the issue list, not dropped.
- **Template-driven UI:** new `src/addons/ui.rs` draws parameters from the templates alone: tab bar, collapsible folders, sliders, steppers and number fields, toggle, segmented or select menu, text field, vector fields, ramp preview bar and ramp text, and promoted and python badges. It uses theme tokens only; the no-colour-literal guard in `src/tokens.rs` now covers the file.
- **CLI and tests:** `stream addons params <file>` prints the definitions with parameters, tabs, handlers and issues. `addons::` tests pass (21): container 10, dialog 4, operator 5, UI 2. The UI test uses kittest to check the drawn labels, switch to the Shape tab and expand the Extra folder. Third-party assets checked: `dannis_resample.hda`, `alaa_wheel_builder.hda`, `alaa_curve_flow.hda`, `fieldkit_fd_sop_util.otl` and `fieldkit_fd_chop_util.otl` read definitions and promoted parameters; `legomir_lgCarve.hda` and `legomir_lgPromoteMinMax.otl` report binary `HouLC` contents while their DialogScript parameters load.

### Houdini add-ons 1: file reader

- **Add-on file reader:** new `src/addons/container.rs` reads real Houdini `.hda` and `.otl` files: modern `INDX` index archives with nested operator archives and legacy gzip/`cpio` archives (odc and newc headers), inflating gzip-deflated sections such as `Contents.gz`. `stream addons sections <file>` prints every section with its stored and unpacked size. Unknown or corrupt files never panic: whole-file errors say what was found, and a bad section, gzip stream or INDEX entry is reported with the section path while the readable sections still load.
- **Tests:** `addons::container::tests` builds its archives in the test (INDX `.hda`, gzip/cpio `.hda`, newc cpio, plain cpio, unknown bytes, a truncated INDX table, an out-of-range INDEX entry, a corrupt gzip section and corrupt cpio). Ten fixture tests pass.

### Component workbench, audit and design-system docs

- **Workbench:** the new **Workbench** pane (`src/workbench.rs`, Windows → Workbench) is a live specimen of every primitive and state in four columns: the twelve type roles, surface chips, ink, accent, status and spectrum swatches with resolved hex values, buttons, badges, pills and key chips, single-line and error inputs, code and prose editors, select, number, stepper, slider, check, switch, radio, segmented and disabled states, the property grid, the table, the colour field, the gradient editor, the drawer, flyout, dialog, confirm dialog and toast triggers, and the empty, loading and status states. Its header switches theme and density; `--density comfortable` starts the desktop shot on the comfortable step, and the browser opens the same view for `?pane=workbench`.
- **Primitive and panel fixes:** the colour flyout lays out its twelve Full Spectrum presets as six per row (two rows in the narrow popup, one row in a wide column); the stepper and gradient remove buttons use ASCII `-` because the subset Source Sans 3 face has no U+2212 glyph; the table row keeps focus through arrow keys; the console focus flag no longer deadlocks the context lock; the workbench swatch grid no longer overlaps hex labels and scrolls instead of clipping. The tokens and typography browser light shots from items 1 and 2 had rendered dark because a browser tab reserves Ctrl+Shift+T; they were re-rendered through Display → Switch to light theme, and the Workbench browser shots use the header Theme button. README and `docs/THEME.md` note the browser route. Details are in `docs/AUDIT.md`.
- **Docs and shots:** new `docs/DESIGN_SYSTEM.md` (rules, type and colour roles, density, primitive picker, layout patterns, overlays, motion, keyboard map, how to add a control) and `docs/AUDIT.md`; `docs/THEME.md` links both; README section, screenshots, limits line and `docs/ROADMAP.md` updated. Shots: `docs/shots/visual-system/workbench-{dark,light}-{1440x900,1280x800}.png`, `workbench-comfortable-{dark,light}-1440x900.png`, `workbench-browser-{dark,light}-{1440x900,1280x800}.png`.
- **Tests:** `ui::tests` covers ten kittest cases; `uishot::tests::every_pane_draws_at_two_sizes` renders the Workbench at 1440x900 and 800x600.

### Primitive layer wired through the panels

- **Primitive layer:** new `src/ui.rs` sits on the kit and the tokens. Kit adapters cover single-line and code/notes editors, number fields, select, check, switch, radio, segmented, slider with an editable value box, and a stepper with minus/plus buttons. Stream-owned primitives cover status badges and pills, key chips, separators, the property grid, a keyboard-navigable table with sort marks and tooltips, a right-side drawer, screen-clamped flyouts, dialogs and a destructive confirm dialog, a stacked toast host with timers and actions, a colour field (hex, RGB sliders, Full Spectrum presets) and a gradient editor with draggable and keyboard-editable stops. All read Tier 3 component tokens and follow density.
- **Panels:** every raw `egui::ComboBox`, `DragValue`, `TextEdit`, `checkbox` and `selectable_value` in `nodes.rs`, `panes.rs`, `app.rs`, `panels.rs` and `network.rs` is replaced. The node inspector uses code editors, selects, segmented controls, slider-plus-value-box, steppers and the colour field; Queue shows job state as pills and chunk state as badges; POP particles and DOP objects are tables; the COP Ramp node uses the gradient editor; Display options is a drawer with radio-group anti-aliasing and steppers; file and render prompts are dialogs; timeline numeric fields use the kit number input; `notify` pushes toasts; Python panel widgets use the shared controls; network notes use the prose editor.
- **Tests and docs:** `tokens::tests` keeps the no-colour-literal guard over `src/ui.rs`. `ui::tests` (ten tests via `egui_kittest`) covers hex parsing, gradient operations, toasts, drawer Escape, confirm dialog answers, table keyboard and click selection, stepper clamping, slider/value-box sync, colour flyout hex entry and gradient keyboard editing. `docs/THEME.md` gains a Primitives section; README and `docs/ROADMAP.md` are updated.

### Typography roles on bundled Source Sans 3, tabular Inter and JetBrains Mono

- **Type tokens and roles:** `src/tokens.rs` adds the Tier 1 typography scales (`TYPE_DENSE`, `TYPE_COMFORTABLE`) and twelve Tier 2 roles: Display, Title, Heading, Section, Overline, Label, Body, Caption, Micro, Data, Data strong and Code. Every role has an explicit whole-pixel line height; sizes sit on a 0.5 px step and grow by 0.5–2 px from dense to comfortable. `src/type_scale.rs` resolves roles to fonts and holds the truncation and baseline helpers.
- **Bundled fonts:** Stream now ships Source Sans 3 Regular/Medium/Semibold for UI and controls, Inter 4.1 remapped to tabular digits (`Inter-Tabular-*`, made by the new `tools/tabular-inter.py` from the font's own `tnum` glyphs so egui's shaper gets equal-width digits) for numbers, micro-UI and data tables, and JetBrains Mono for code and paths. `theme::apply` installs these after the kit, re-points the kit's `ocp-medium`/`ocp-semibold` families and egui's text styles at the roles, and hints vertically only. `tools/subset-fonts.py` keeps the bundled faces small (about 38–41 KB each).
- **Numeric and code faces in panels:** frame counters, job and chunk ids, spreadsheet cells, primitive table cells, attribute values, value-box readouts and node graph labels use the role fonts (`theme::data()`, `theme::data_strong()`, `theme::medium`); code, paths and expressions stay on JetBrains Mono. `theme::overline` now uses the Inter uppercase Overline role.
- **Tests and docs:** `type_scale::tests` covers the role scale and hierarchy, family/weight/tracking assignment, comfortable growth, baseline snapping at 1x, 1.25x and 2x, measured elision plus character rules, equal digit advances in the three bundled Inter faces with `ttf-parser`, and equal egui layout widths for digits in every Inter role and for mono. `docs/THEME.md` gains a Typography section; README and `docs/ROADMAP.md` are updated.

### Three-tier visual tokens with Full Spectrum light and dark themes

- **Token engine:** new `src/tokens.rs` defines Tier 1 core scales (one 18-step neutral ramp for both modes, status ramps, the eight-hue Full Spectrum ramp, 2/4 px spacing, radii, z-layers, motion durations and curves, dense and comfortable density scales), Tier 2 semantic roles resolved per mode (surfaces, ink, borders, focus ring, accent, status, spectrum, elevation, scrim) and Tier 3 component tokens for every primitive in the owner's list (button, input, select, checkbox, radio, switch, slider, stepper, segmented, tabs, table, property grid, split pane, drawer, flyout, badge, pill, tooltip, toast, dialog, colour, gradient, progress).
- **Theme adapter and kit pin:** `src/theme.rs` is now a thin adapter over the tokens. It builds the OpenCodePers UI palette from Stream's semantic roles and installs the kit at commit `6c3377b` (v0.2.0 plus tighter density, Inter and scroll fixes); Stream's dense step maps to the kit's 22 px Compact metrics and its comfortable step to Comfortable. All existing colour, shape and size helpers read tokens, and every hard-coded colour in `src/panes.rs` and `src/theme.rs` moved to token helpers.
- **Tests:** `tokens::tests` checks every text, status, spectrum and component contrast pair at WCAG AA (4.5:1 text, 3:1 UI outlines) in dark and light at both densities, tier integrity, density ordering and pixel snaps, and a guard that fails if any widget module builds a colour literal; `theme::tests` checks the installed kit palette and metrics match the tokens.
- **Docs and shots:** `docs/THEME.md` documents all three tiers, the contrast rules and the guard; README's theme section and `docs/ROADMAP.md` are updated. New shots are `docs/shots/visual-system/tokens-main-{dark,light}-{1440x900,1280x800}.png`.
- **Still to come in this batch:** typography roles, the expanded primitive library wired through the real panels, and the workbench specimen plus audit and design-system docs.

### Local render farm queue with HTTP workers and Queue pane

- **Queue model:** `src/farm.rs` holds jobs split into frame chunks with priority, dependencies, pause/resume/cancel/retry, per-chunk state, owner worker, attempt count, output files and error text. Jobs embed the full scene JSON, so workers do not need a shared scene file; claiming takes the highest-priority runnable job, then submission order, and blocks dependents until their dependencies are done. Failed chunks stop the job until Retry; cancelled jobs reopen on Retry; done chunks stay done.
- **Server, CLI and workers:** `stream farm serve [--port N] [--bind ADDR]` runs a desktop-only HTTP/1.1 JSON API over TCP (`GET /health`, `/queue`, `/jobs/{id}`; `POST /jobs`, `/jobs/{id}/pause|resume|cancel|retry`, `/worker/claim`, `/chunks/{job}/{index}/complete|fail`, CORS and OPTIONS). `stream farm submit <scene.json>` accepts frames, chunk size, priority, dependencies, output pattern, format, width/height, samples, bounces, path trace, overwrite and AOVs; `stream farm list|status|pause|resume|cancel|retry` inspect and control jobs. `stream worker --server host:port [--name] [--once] [--max-chunks] [--idle-exit-ms] [--poll-ms]` claims chunks, renders frames through `headless::render_scene` and reports PNG/EXR/JPG files or errors.
- **Queue pane and browser:** the new **Queue** pane shows the server address, Refresh/Auto polling, a Submit Current Scene form, jobs with state badges, priority, chunk progress and dependencies, Pause/Resume/Cancel/Retry buttons, the selected job's chunk table (frames, state, worker, attempts, files or error) and a worker footer. Desktop talks to the server; the browser build edits a local in-browser `FarmQueue` with the same form and actions and states that the server and workers are desktop-only.
- **MCP:** `stream_farm_submit`, `stream_farm_list`, `stream_farm_status`, `stream_farm_pause`, `stream_farm_resume`, `stream_farm_cancel` and `stream_farm_retry` call the same HTTP JSON client.
- **Docs and tests:** `docs/FARM.md` documents the queue states, pane, HTTP API, CLI, MCP tools and limits (in-memory queue, no auth/TLS, no heartbeats or automatic reclaim, desktop-only workers, no HQueue/Deadline/Tractor or PDG integration); `docs/PARITY.md`, README and `docs/shots/farm/` are updated. `tests/farm.rs` runs a localhost server, submits dependent and retried jobs through the CLI, renders with two workers and checks output files, worker attribution, failure and retry attempts, raw HTTP responses and the MCP farm tools; unit tests cover the queue model and preview snapshot.

### Houdini `.bgeo` and gzip `.bgeo.sc` geometry files

- **Reader and writer:** `src/bgeo.rs` is a pure-Rust Houdini 13+ binary JSON codec (magic `0x7f NSJb`, tokens, uniform arrays, gzip `.bgeo.sc` with CRC32 and ISIZE trailer). Polygons write as a `Polygon_run` with `nvertices_rle` corner runs, so mixed triangles, quads and n-gons keep their vertex lists. Attributes survive on point, vertex, primitive and detail scopes: float, int (new `Attributes::ints` column), vector3, colour `Cd` and string; point and primitive groups keep their membership. The reader also handles Houdini paged `P` (`rawpagedata`/`packing`/`constantpageflags`) and `Poly`/`Poly` runs. Classic `PGEOMETRY`/`Bgeo`, non-gzip `.bgeo.sc`, open polygons and unsupported primitive types return clear errors.
- **Every entry point:** File SOP import accepts `.bgeo` and `.bgeo.sc`; File → Import Model, Ctrl+I and drop accept both, and the browser picker reads the bytes into an inline base64 reference that the same importer decodes. File → Export BGEO… exports the display geometry; `stream export scene.json --bgeo out.bgeo|out.bgeo.sc` and MCP `stream_export` (`format` `bgeo` or `bgeo.sc`) write both containers. The File SOP status line reports inline failures too.
- **Docs and tests:** `docs/BGEO.md` documents the header and sizes, `.sc` gzip wrapper, attribute mapping, limits and what was not checked in Houdini (not installed; verified with Stream's own parser); `docs/PARITY.md` updates the file-format row. New shots are `docs/shots/bgeo/`. Tests cover mixed-polygon round trips with all attribute scopes and groups in both containers, header/RLE/gzip trailer sizes, paged point data, error paths, CLI export and File SOP import (including inline browser references), and MCP export.

### HDR environment light with importance sampling

- **Map parameters and picker:** Environment lights load equirectangular Radiance `.hdr` and OpenEXR `.exr` maps. Light and Light Object nodes gain `Env map`, `Env intensity`, `Env rotation` and `Env tint` after the existing parameters, so the light linker and old scenes keep working. The Parameters pane has **Load map…**, **Clear**, the map summary (size, average, peak, sun direction) or the error, and the browser build picks binary maps into inline base64 references.
- **Importance sampling and MIS:** `src/envmap.rs` decodes RGBE `.hdr` and uncompressed/RLE/ZIPS/ZIP float RGB `.exr` in pure Rust (desktop and wasm), builds a 2D luminance CDF (solid-angle row weights plus per-row column CDFs), and exposes world-space radiance, PDF and sampling with heading, intensity and tint. The CPU path tracer samples the environment for next-event estimation and combines it with diffuse BSDF sampling through the balance heuristic; escaped primary and secondary rays show the map.
- **Preview, reports and fallback:** the wgpu Scene View, material preview and direct renderer show simple sky/sun shading whose sun direction comes from the brightest texel and stays calibrated from the map average. `stream lights` accepts `--env-map`, `--env-intensity`, `--env-rotation` and `--env-tint`. Missing or broken maps show a clear error and keep the Color/Intensity fallback; headless `stream render` prints a warning.
- **Docs and tests:** `docs/LIGHTS.md` documents the parameters, sampling, preview, fallback and limits; `docs/PARITY.md` adds the HDR environment-light row. New shots are `docs/shots/env-light/` (1440x900, 1280x800, path-traced render). Tests cover HDR/EXR round trips, importance sampling, rotation/tint, inline browser references, errors, the CLI round trip, the analytic plane radiance and brighter bright-map side, and fallback rendering.

## [0.7.1] - 2026-12-27

### Undo restores a whole viewport transform drag

- **One drag, one undo step:** a Scene View Move, Rotate or Scale drag now records its undo snapshot before the first edit and coalesces every later pointer move until release. Ctrl+Z restores the starting Translate, Rotate, Scale and Uniform scale for free drags, X/V/C axis-constrained drags and the 3D gizmo handles; Ctrl+Shift+Z puts the finished drag back. The drag covers the single selected Transform (the Scene View has no multi-object transform drag).
- **Test:** `one_viewport_transform_drag_is_one_undo_step` in `src/app.rs` drives multiple mouse-move frames for all three tools, checks one undo snapshot per drag, restores the starting transform, and redoes the final transform.

### Windows release bundles Python 3.12

- **Windows runtime:** the `windows-x64` zip and tar.gz now include the official Python 3.12.10 embeddable runtime (`python3.dll`, `python312.dll`, `python312.zip`, `python312._pth`, extension modules and support DLLs) beside `Stream.exe`, so the embedded Python SOP and `hou` module start on a PC with no Python installed. `src/python.rs` sets `PYTHONHOME` to the executable's folder when the runtime is present, and `python312._pth` keeps the interpreter isolated from system installs.
- **Packaging and checks:** `tools/fetch-windows-python.sh` downloads and checksum-verifies the runtime, `tools/package-release.sh` requires it for `windows-x64`, and `tools/verify-windows-package.sh` checks both archives and runs the packaged executable's Python SOP smoke test with no Python on `PATH`. CI and the release workflow run this check; the standalone `Stream-<version>-windows-x64.exe` is still produced.

### Light types and light linking

- **Real light types:** Light and Light Object nodes add **Area shape** (`Rect`/`Disk`) and use **Area width** and **Area height** for both shapes. Rect keeps the legacy samples; disk uses a uniform concentric disk and both cast soft area shadows. **Spot** lights add **Penumbra** (0 keeps the legacy edge; above 0 softens from outer to inner angle) and **Falloff** (exponent on the spot factor).
- **Intensity units:** **Intensity units** chooses `Intensity` (legacy), `Watts` (×12) or `Lumens` (×12/683, so 683 lm equals 1 W). The scale runs before VEX light snippets in the CPU renderer, path tracer, material preview and viewport.
- **Light linking:** each light has **Include** and **Exclude** node patterns (`*`, `?`, comma/semicolon/space lists, case-insensitive; title, `/obj/title`, `/title` or kind label). Exclude wins; empty include lights all. Graph evaluation bakes `light_link_mask` (one bit per light) onto source geometry; the direct renderer, path tracer, VEX material renderer and wgpu viewport shader all skip unlinked lights. Old scenes keep legacy defaults.
- **CLI, MCP and JSON:** Light parameters save in scene JSON; `stream lights scene.json [--node L --include P --exclude P --shape rect|disk --units intensity|watts|lumens ... --save]` lists or edits lights; `stream parm`/MCP `stream_set_parm` accept choice labels; MCP adds `stream_light_link`.
- **Tests and docs:** `tests/lights.rs` covers area size/shape, spot cone/penumbra/falloff, units parity, linking in both renderers, legacy defaults, CLI lights and MCP linking; `docs/LIGHTS.md`, `docs/PARITY.md`, README and `docs/shots/lights/` document it.

### Depth of field and motion blur

- **Thin-lens depth of field:** the CPU renderer and path tracer jitter the camera ray over a lens disk. **Focus distance** (0 = target), **F-stop** (0 = pinhole), focal length and sensor width set the aperture radius; more samples converge the blur and two f-stops give measurably different edge sharpness.
- **Motion blur:** **Shutter** (frames) and **Motion samples** evaluate the graph at sub-frame times and average beauty renders. Per-node transform keys inside the shutter smear moving geometry; a static scene or zero shutter returns after one render and stays byte-identical. AOVs use the centre frame.
- **Controls and formats:** Camera and Light Object camera nodes add Focus distance and F-stop parameters; the Render pane adds a **Camera Effects** group (focus distance, f-stop, shutter, motion samples); Render ROP adds the same four fields; scene JSON stores `"render"` defaults; `stream render` adds `--focus-distance`, `--f-stop`, `--shutter`, `--motion-samples`; MCP `stream_shot` and `stream_render` add those fields.
- **Tests and docs:** `tests/camera_effects.rs` checks focus-plane sharpness, two f-stops, path-trace lens blur, moving-ball smear, static-scene zero cost, Camera node fields and scene JSON render defaults. `docs/RENDER.md`, `docs/PARITY.md`, README and `docs/shots/camera-effects/` document it.

### Render output, sequences, EXR and AOVs

- **Pure-Rust EXR writer:** `src/exr.rs` writes real uncompressed scanline OpenEXR files with standard header attributes, channel list, line offset table and pixel blocks. Precision is 16-bit half or 32-bit float; arbitrary named channels support AOV layers. It compiles for wasm32, so desktop and browser both write EXR.
- **Sequences and resume:** the Render pane, Render ROP node, CLI and MCP hold a frame range and step and an output pattern with `$F4`, `$F` or `####` substitution. Existing frames are skipped unless overwrite is on, and every frame prints one progress line.
- **AOVs:** normal, depth (Z), position, object id and motion-free albedo are first-hit float AOVs. Each can be added to the beauty EXR as `layer.channel` planes or written to its own file. Source nodes stamp an object id that survives transform, merge and copy nodes.
- **Render ROP and Render pane:** a new pass-through **Render ROP** node stores output pattern, range, step, format, precision, AOV pick and destination, overwrite, resolution, samples, path tracing and bounces. `stream render scene.json` uses its settings when no CLI flags override them. The new **Render** pane shows the same controls and renders sequences (writing files on desktop, downloading encoded files in the browser).
- **CLI and MCP:** `stream render scene.json --frames 1-10 --format exr --aov normal,depth` (plus `--out`, `--precision`, `--aov-output`, `--overwrite`, `--step`); MCP `stream_shot` and new `stream_render` accept `frames`, `format`, `aov`, `aov_output`, `precision` and `overwrite`.
- **Tests and docs:** `tests/render_output.rs` opens EXR bytes and checks the header, channel list and pixel values, tests sequence names/step/resume, AOV layers and own files, and Render ROP defaults. `docs/RENDER.md`, `docs/PARITY.md`, README and `docs/shots/render-output/` document it.

### Textures and MaterialX

- **Texture VOP and UV VOP:** Texture reads real PNG/JPG files on disk and data-URI/base64 references in the desktop and browser builds, with `uv`/`uv2` set pick, Repeat/Clamp/Mirror wrap, tiling, offset, and a tangent-space normal-map mode with strength. The new UV VOP outputs `uv` or `uv2`. The UV Texture SOP now writes `uv`, `uv2`, `tangent` and `bitangent`; the renderer and material mesh build a tangent frame from the UV derivatives.
- **Same image everywhere:** the CPU material renderer, Scene View overlay, Material Network preview and VOP canvas Texture-card thumbnail sample the same image; a missing texture reports a clear error, shades with a magenta placeholder and never crashes or turns black.
- **MaterialX export:** `stream shader export [scene.json] --mtlx out.mtlx [--gltf out.glb]` writes the nodes the vop graph uses, image references with wrap/tiling/offset, normal-map nodes, a Standard Surface under a surface material and the root output; base64 images are written beside the file. A validating MaterialX parser in `src/shader_export.rs` reads exported documents back.
- **glTF/GLB export:** `stream export scene.json --gltf out.glb` and `stream shader export --gltf` write binary GLB with embedded PNG base-colour and normal textures, `NORMAL`, `TEXCOORD_0`/`TEXCOORD_1`, PBR factors, wrap samplers and `KHR_texture_transform` tiling/offset.
- **Tests and docs:** `tests/shader_textures.rs` proves real PNG/JPG pixels, base64 parity, wrap repeat/clamp/mirror, normal-map shading changes, GLB image bytes and UV accessors, MaterialX parse round-trip and missing-texture placeholder/errors. `docs/TEXTURES.md`, `docs/PARITY.md`, README and `docs/shots/textures/` document it.

### CHOPs

- **Channel context:** CHOP Networks gain Wave shapes (sine, square, triangle, saw with period, amplitude, offset and phase), LFO, Math add/multiply/clamp/fit range, Lag, Limit, Channel Merge, Channel Rename and Export nodes alongside the existing Constant, Noise, Slope, Trigger, Switch, Resample, Animation and VEX nodes. Channels are float curves sampled over frames and evaluate on the timeline.
- **Channel viewer and pane:** The CHOPs pane graphs every output channel with a frame cursor, legend values and range, lists channels with sample count/rate/range/value, edits Export targets, and lists published parameter exports. Scene JSON now stores each network's channel snapshot under `channels`.
- **Parameter export:** Export nodes drive `node.parameter[.x/.y/.z]` for scalar, vector, colour and enum parameters each frame. The exported value is applied to a resolved copy so the Parameters pane shows a **CHOP Exports** card while the stored value stays untouched, and removing the Export node restores the parameter's own value.
- **CLI, MCP and Python:** `stream chop scene.json --list|--eval <frame>|--export <target>|--unexport <target> [--channel] [--net] [--save]` lists, evaluates and edits exports. MCP adds `stream_chop_list`, `stream_chop_cook`, `stream_chop_eval`, `stream_chop_export` and `stream_chop_unexport`. Python adds `hou.ChopNet` / `hou.chopNet` with `channelNames()`, `channels()`, `channel()`, `samples()`, `eval()`, `exports()`, `export()`, `clearExports()` and `cook()`. `tests/chops.rs` covers the nodes, export override/restore, scene JSON, pane shot, CLI, MCP and Python; `docs/CHOPS.md`, `docs/CONTROLS.md`, `docs/PARITY.md`, README and `docs/shots/chops/` document it.

### TOPs and the local scheduler

- **Task context nodes:** TOP Networks gain File (one work item per file on disk), Geometry (builds a SOP node and writes a real OBJ file), Render (builds a SOP node and renders it to PNG with the CPU renderer) and Wedge (parameter wedge over upstream items) alongside Range, File Pattern, Wait for All, Merge, Split, Partition By Attribute, Filter, Sort, Command, ROP Fetch and Subnet (15 kinds total). Geometry, Render, File and Wedge carry `file`, `filename`, `soppath`, `wedge` and `index` attributes, and downstream Merge, Partition and Wedge read and copy them.
- **Local scheduler:** A worker-count scheduler runs dependency-ready items in parallel thread chunks and reports every item state (`waiting`, `cooking`, `done`, `failed`, `cached`, `skipped`). Each real item stores a cook key in its cache folder; a second cook skips items whose key and files still match, and a changed wedge, node parameter or missing output runs them again. The scheduler writes `<cache>/top.log` with cooking, done and cached lines.
- **TOP pane:** Shows the worker count (1-16), Cook and Plan controls, log path, every item's frame, partition and attributes, the selected item's inputs, exit code, log and files, and the node editor. The docs scene cooks a Range -> Wedge -> Geometry + Render -> Merge network.
- **CLI and MCP:** `stream top cook scene.json [--net] [--workers] [--cache] [--log]` and `stream top plan` cook or plan a network and print `TOP states:` and `TOP item` lines. MCP adds `stream_top_cook` and `stream_top_plan`. `tests/tops.rs` cooks a real File -> Wedge -> Geometry + Render -> Merge -> Partition network, checks OBJ/PNG outputs and attributes, cook-key caching and invalidation, logs, MCP plan/cook and the pane shot; `docs/TOPS.md`, `docs/CONTROLS.md`, `docs/PARITY.md`, README and `docs/shots/tops/` document it.

### COPs

- **Compositing network:** COP Networks now hold 18 image operators. New **Sharpen** (unsharp mask with amount and radius) and **Render** (renders a SOP node such as Torus or Box with the CPU material renderer into the network at its own width and height) join File, Ramp, Noise, Constant, Color (alias of Color Correct), Blur, Composite, Transform (alias of Transform 2D), Crop, Resize, Merge, Switch, Subnet, ROP File Output, VEX Generator and VEX Filter. Composite gains a third optional **mask** input: the mask's luma times its alpha scales foreground alpha for Over, Add, Multiply and Screen.
- **Images and resolution:** Images flow as real RGBA float buffers with `R`/`G`/`B`/`A`, optional `depth` and `mask` planes, and resolutions resolved per node: generators use network width/height (Render uses its own), filters keep input resolution, Crop and Resize set a new size, Composite keeps the background size and Merge fills missing planes from later inputs resampled to the first input's size.
- **COPs pane:** The pane previews the output image with plane stats and hover pixel values, shows a live thumbnail for every node in the graph, lists wires and node values, adds any of the 18 kinds, and adds an **Output PNG** path with a **Write PNG** button. The docs scene renders a torus, composites a masked VEX ring, sharpens, blooms and grades it, with Ramp, Noise and Constant preview nodes.
- **CLI, MCP, tests and docs:** `stream cop cook scene.json [--net] [--out file.png] [--frame]` cooks a network, prints resolution, planes and nodes, and writes the output PNG. MCP adds `stream_cop_cook` (with `out`) and `stream_cop_info`. `tests/cops.rs` cooks a 16-node paint network and checks real PNG pixel values, mask blending, plane flow, VEX filter pixels, CPU-rendered Render pixels, scene JSON reload, MCP cook/info and the pane shot; `docs/COPS.md`, `docs/CONTROLS.md`, `docs/PARITY.md`, README and `docs/shots/cops/` document it.

### Node bundles and selection

- **Named bundles:** A graph holds named bundles (`NodeBundle`) whose pattern covers node names and types with `*` and `?` globs, `!` exclusions and `name:`/`title:`/`type:` tokens, plus optional explicit node names. Membership follows the scene and survives renames. Bundles live per network and are saved in scene JSON for the main graph and every subnet.
- **Selection persistence:** The primary and multi-node selection is written to the scene JSON `selection` field and restored on load and in CLI/hython round trips.
- **Bundles panel:** A **Bundles** pane lists every bundle with its member count, edits patterns, creates bundles from a pattern or the selected node, selects members and deletes bundles.
- **CLI, MCP and hython inputs:** `stream bundle` lists, adds, removes and shows bundle members; `stream parm --bundle <name>` (or `--node <bundle>`) sets a parameter on every member. MCP adds `stream_set_bundle`, `stream_destroy_bundle`, `stream_bundle_members`, `stream_bundle`, `stream_list_bundles`, `stream_select_bundle`, `stream_selection`, `stream_save`, and `stream_set_parm` accepts a bundle name. Python adds `hou.nodeBundle`, `hou.nodeBundles` and `hou.addNodeBundle` with `nodes()`, `nodePaths()`, `contains()`, `addNode()`, `removeNode()`, `setPattern()`, `pattern()` and `destroy()`. `tests/bundles.rs` covers patterns, persistence, the panel, CLI, MCP and Python.

### VOP canvas finish

- **Light and shading VOPs:** Light Colour, Light Intensity, Light Position, Light Direction, Light Shadow, Lambert, Specular, Fresnel, Bump, Displace on Surface and Illum Loop are in the VOP node library. They compile to VEX builtins (`light_color`, `light_intensity`, `light_position`, `light_direction`, `light_shadow`, `lambert`, `specular`, `fresnel`, `bump`, `displace_surface`, `illum_loop`) and run through both the interpreter and the bytecode VM. Light Shadow traces a shadow ray against the input mesh.
- **Real volume and image sampling:** Volume Sample now reads a named field from real dense scalar volumes on the input geometry (such as a Volume SOP, alone or merged with a Grid) and returns 0 for a missing field or missing volume, with no procedural stand-in. Texture samples real pixels from an image file.
- **Canvas editing and live browser test:** The VOP pane has 10-unit grid snap with alignment guides, per-canvas undo/redo (64 steps) and live Ctrl+A/C/V/D, Ctrl+Z/Y, Delete, F frame and Home fit shortcuts. `tests/browser_vop_canvas.mjs` drives the web build with Playwright and presses those real keys, checks undo/redo, copy/paste/duplicate, snap-drag guides and Shift+drag marquee.
- **Docs and screenshots:** `docs/VOP.md`, `docs/PARITY.md` and README cover the new nodes and sampling; `docs/shots/vop-finish/1440x900.png` and `1280x800.png` show an 18-node light/shading network reading a real Volume SOP and checker image.

### New geometry types

- **NURBS and Bezier curves:** The Curve SOP now builds real curve geometry with Type (`NURBS`, `Bezier`, `Polyline`), control points, order, closed and divisions. Curves carry a curve primitive with point and primitive attributes, draw in the viewport and headless renderer as sampled lines with point handles, and convert to polygons or polylines through the Convert Curves SOP; Carve slices a curve span. The Convert Curves, Volume IsoSurface, Pack Geometry, Unpack Geometry and Packed Transform SOPs are in the library, CLI, MCP and web build.
- **Dense scalar volumes:** The Volume SOP builds a box or sphere volume with a named field, resolution, voxel size and source (box, sphere or input). Viewport and render use a density slice or box outline, and IsoSurface polygons the volume with marching tetrahedra.
- **Packed primitives and glTF:** Pack Geometry stores geometry as one primitive carrying a source geometry and transform (with a Copies count sharing one source), Unpack Geometry expands it, and Packed Transform edits one packed primitive. `stream export <scene> --gltf <path>` and MCP `stream_export` format `gltf` write glTF 2.0 with shared meshes and one instanced node per packed primitive.
- **Coverage:** Curve, volume and packed payloads round-trip through scene JSON; CLI and MCP can add, parameterize, cook, render and export them. `tests/geometry_types.rs` covers payload round trips, conversion, glTF instancing and real PNG renders of each type.

## [0.7.0] - 2026-12-27

Stream 0.7.0 adds Python panels, a compiled VEX engine, a full VOP node canvas with editing finish, HScript and the OpenCodePers UI kit.

### Python panels

- **Panel API:** `stream.panels.register(name, title, build_fn)` turns a Python
  script into a dockable UI panel. Stream scans `panels/`, `python_panels/` and
  `.stream/panels/` next to the executable and in the working folder,
  `~/.stream/panels/`, and every `--python-panel-dir` folder on load.
- **Widgets and state:** `row`, `column`, `label`, `button`, `slider`,
  `float_field`, `int_field`, `text_field`, `dropdown`, `toggle`, `separator`,
  `tree` and `log` return handles whose values persist in the panel's state
  across rebuilds. Callbacks take zero arguments, the value, or the value and
  context.
- **Scene context:** `build_fn(ctx)` gets the current node, selected nodes,
  scene path, frame and all nodes; helpers set a node parameter, select nodes
  and write a status bar message.
- **Errors and layout:** A failing script shows an error pane with the Python
  traceback and never stops the app or other panels. Loaded panels appear in a
  **Python panels** group in the pane **+** menu. The panel type name
  `python:<name>` is stored in the scene `layout`, so open panel tabs reopen on
  load.
- **Examples, CLI and docs:** `examples/python_panels/resolution.py` sets the
  resolution on the selected operator and `scene_tree.py` lists scene nodes in a
  tree and selects on click. `stream panels list` prints loaded panels and
  `stream panels check <file>` checks one script without opening the app. See
  `docs/PANELS.md`, `docs/PYTHON.md`, `docs/PARITY.md` and
  `docs/shots/python-panels/`.

### Compiled VEX (VCC)

- **Bytecode compiler and register VM:** Every parsed VEX snippet now also
  compiles once to linear register bytecode in `src/vex/vm.rs`, covering types,
  structs, control flow, functions and defaults, strings and dictionaries,
  built-ins, attribute reads and writes, and geometry queries and creation. A
  small register machine runs it with the same results, errors, error elements
  and compile-error lines as the interpreter. The interpreter remains the
  default.
- **Engine switch:** Set `STREAM_VEX_BYTECODE=1` (or `STREAM_VEX_VM=1`) or pass
  `--vex-vm` to run the compiled path in Attribute Wrangle, CVEX, Fur CVEX, VOP
  Network, VEX Generator/Filter, VEX Surface/Displacement, VEX Light/Shadow and
  the shared VOP/POP/DOP wrangle paths. VEX CHOP stays interpreter-only. The
  Parameters pane shows the active **VEX engine** for VEX nodes.
- **Inspect and measure:** `stream --vex-compile <snippet|file|->` prints the
  disassembly. `stream --vex-compare` runs a 4,096-point loop with a `point()`
  geometry query on both engines and reports the times and output check.
- **Parity tests and docs:** Every `tests/vex/*.vex` snippet runs through both
  engines and compares the full geometry; new tests cover the error matrix,
  CVEX, Fur CVEX, VEX Surface/Displacement, VEX Light/Shadow, VEX
  Generator/Filter COPs, geometry creation, disassembly and the engine switch.
  See `docs/VCC.md`, `docs/VEX.md`, `docs/PARITY.md` and
  `docs/shots/vcc-1440x900.png`, `docs/shots/vcc-1280x800.png`.

### VOP graphs

- **VOP Network compiler:** VOP networks now compile to VEX source in dependency order and run through the shared VEX engine. The library has 33 node kinds: Constant, Parameter (float, vector, int), Add, Subtract, Multiply, Divide, Dot Product, Cross Product, Normalize, Length, Sin, Cos, Power, Clamp, Mix, Compare, If/Choose, Bind and Bind Export, Global (`P`, `N`, `uv`, `Time`), Noise, Ramp, Switch, Output, Texture, Geometry Query, Volume Sample, Subnetwork, Sub Input and Sub Output. A cycle, an unwired Output, a missing inner Sub Output or a missing node is a clear error on the node, not a crash.
- **Texture, query, volume and subnetwork nodes:** Texture samples PNG/PPM files by UV through the shared VEX `texture()` builtin. Geometry Query reads point count, primitive count, nearest point, neighbour count or a point attribute. Volume Sample reads a named procedural sphere field (`density`, `temperature`, `mask`) through `volumesample()`. Subnetwork holds an inner VOP graph, passes its `in A` / `in B` ports through Sub Input nodes and returns the Sub Output value; it compiles inline with an `s{id}_` local prefix.
- **Geometry and materials:** The same VOP graph runs in a VOP Network SOP over points or primitives, and as the new **VOP Network** Material Type on a Material Network, where Output targets `Cd` and `rough` set the surface colour and roughness.
- **VOP editor:** The VOP pane draws node cards with typed ports and curved wires. Click an output port then an input port to wire, click empty canvas or press Escape to cancel, and drag cards to arrange them. The canvas pans by dragging empty space, zooms with the wheel, fits all nodes with **Fit** or **F** / **Home**, box-selects with Shift+drag and moves the selection together. Ctrl+C/V/D copy, paste and duplicate selected nodes with their internal wires, and Delete/Backspace removes them and their wires. **+ Add node** or a right-click menu lists every node kind. Each card shows its name, kind and first text field. Canvas editing now has undo/redo (64 steps per canvas), 10-unit grid snap, alignment guides and Shift+drag marquee add to selection, with live Ctrl+A/C/V/D, Ctrl+Z/Y, Delete, F frame and Home fit shortcuts in the desktop and browser builds.
- **Errors and Properties:** Selecting a node shows its parameters, including its Node name, in the Properties pane as **VOP Node**. A compile error shows in the message line, as a red outline and `!` marker with a hover tooltip, and as an error on the node. Selecting a Subnetwork shows its inner graph and ports below the canvas.
- **Save and load:** VOP graphs, node names, inner Subnetwork graphs and node positions save and load inside scene files like other nodes. See `docs/VOP.md` and `docs/shots/vop-canvas/`.

### HScript

- **Engine and CLI:** `src/hscript.rs` runs Houdini's text command language from the command line with `stream hscript -c` or a script file, and from the in-app **Console** pane. It handles `opset` re-cook, variables, expressions, `if`/`foreach`, `exread` and `source`, with line-numbered errors. The engine has no desktop-only dependencies, so it is in the browser build too.
- **Console pane:** The Console pane shows the current operator and frame, a scrollable transcript and a one-line input with history on Up/Down. State persists between lines, `frame`/`faketime` move the timeline, `opset` writes the parameter, re-cooks and marks the scene changed for undo, and errors show in red with line numbers. The pane type saves in layouts as `Console`. See `examples/hscript/demo.hscript`, `docs/HSCRIPT.md` and `docs/shots/hscript/`.

### Design system

- **OpenCodePers UI kit:** Stream now depends on `opencodepers-ui` at tag
  `v0.2.0` (commit `f01f0e1`, egui 0.38) and installs its theme through the
  kit's theme setter with the `STREAM` accent. The kit supplies the font
  families, dense spacing, type helpers and shared widgets (buttons, menu
  items, text inputs, segmented controls, toggles, sliders and number
  fields), replacing Stream's duplicated widget code. Chips, overlines,
  dividers, floating menu frames, transport icons and node/status colours stay
  in `src/theme.rs` where the kit has no equivalent. `src/ember_tokens.rs` is
  removed; `docs/ember/` remains for reference. Canvas screenshots are in
  `docs/shots/ds-wiring/`.

## [0.6.1] - 2026-12-26

Stream 0.6.1 adds Python panels, a compiled VEX engine and a full VOP node canvas with Texture, Geometry Query, Volume and Subnetwork nodes.

### Python panels

- **Panel API:** `stream.panels.register(name, title, build_fn)` turns a Python
  script into a dockable UI panel. Stream scans `panels/`, `python_panels/` and
  `.stream/panels/` next to the executable and in the working folder,
  `~/.stream/panels/`, and every `--python-panel-dir` folder on load.
- **Widgets and state:** `row`, `column`, `label`, `button`, `slider`,
  `float_field`, `int_field`, `text_field`, `dropdown`, `toggle`, `separator`,
  `tree` and `log` return handles whose values persist in the panel's state
  across rebuilds. Callbacks take zero arguments, the value, or the value and
  context.
- **Scene context:** `build_fn(ctx)` gets the current node, selected nodes,
  scene path, frame and all nodes; helpers set a node parameter, select nodes
  and write a status bar message.
- **Errors and layout:** A failing script shows an error pane with the Python
  traceback and never stops the app or other panels. Loaded panels appear in a
  **Python panels** group in the pane **+** menu. The panel type name
  `python:<name>` is stored in the scene `layout`, so open panel tabs reopen on
  load.
- **Examples, CLI and docs:** `examples/python_panels/resolution.py` sets the
  resolution on the selected operator and `scene_tree.py` lists scene nodes in a
  tree and selects on click. `stream panels list` prints loaded panels and
  `stream panels check <file>` checks one script without opening the app. See
  `docs/PANELS.md`, `docs/PYTHON.md`, `docs/PARITY.md` and
  `docs/shots/python-panels/`.

### Compiled VEX (VCC)

- **Bytecode compiler and register VM:** Every parsed VEX snippet now also
  compiles once to linear register bytecode in `src/vex/vm.rs`, covering types,
  structs, control flow, functions and defaults, strings and dictionaries,
  built-ins, attribute reads and writes, and geometry queries and creation. A
  small register machine runs it with the same results, errors, error elements
  and compile-error lines as the interpreter. The interpreter remains the
  default.
- **Engine switch:** Set `STREAM_VEX_BYTECODE=1` (or `STREAM_VEX_VM=1`) or pass
  `--vex-vm` to run the compiled path in Attribute Wrangle, CVEX, Fur CVEX, VOP
  Network, VEX Generator/Filter, VEX Surface/Displacement, VEX Light/Shadow and
  the shared VOP/POP/DOP wrangle paths. VEX CHOP stays interpreter-only. The
  Parameters pane shows the active **VEX engine** for VEX nodes.
- **Inspect and measure:** `stream --vex-compile <snippet|file|->` prints the
  disassembly. `stream --vex-compare` runs a 4,096-point loop with a `point()`
  geometry query on both engines and reports the times and output check.
- **Parity tests and docs:** Every `tests/vex/*.vex` snippet runs through both
  engines and compares the full geometry; new tests cover the error matrix,
  CVEX, Fur CVEX, VEX Surface/Displacement, VEX Light/Shadow, VEX
  Generator/Filter COPs, geometry creation, disassembly and the engine switch.
  See `docs/VCC.md`, `docs/VEX.md`, `docs/PARITY.md` and
  `docs/shots/vcc-1440x900.png`, `docs/shots/vcc-1280x800.png`.

### VOP graphs

- **VOP Network compiler:** VOP networks now compile to VEX source in dependency order and run through the shared VEX engine. The library has 33 node kinds: Constant, Parameter (float, vector, int), Add, Subtract, Multiply, Divide, Dot Product, Cross Product, Normalize, Length, Sin, Cos, Power, Clamp, Mix, Compare, If/Choose, Bind and Bind Export, Global (`P`, `N`, `uv`, `Time`), Noise, Ramp, Switch, Output, Texture, Geometry Query, Volume Sample, Subnetwork, Sub Input and Sub Output. A cycle, an unwired Output, a missing inner Sub Output or a missing node is a clear error on the node, not a crash.
- **Texture, query, volume and subnetwork nodes:** Texture samples PNG/PPM files by UV through the shared VEX `texture()` builtin. Geometry Query reads point count, primitive count, nearest point, neighbour count or a point attribute. Volume Sample reads a named procedural sphere field (`density`, `temperature`, `mask`) through `volumesample()`. Subnetwork holds an inner VOP graph, passes its `in A` / `in B` ports through Sub Input nodes and returns the Sub Output value; it compiles inline with an `s{id}_` local prefix.
- **Geometry and materials:** The same VOP graph runs in a VOP Network SOP over points or primitives, and as the new **VOP Network** Material Type on a Material Network, where Output targets `Cd` and `rough` set the surface colour and roughness.
- **VOP editor:** The VOP pane draws node cards with typed ports and curved wires. Click an output port then an input port to wire, click empty canvas or press Escape to cancel, and drag cards to arrange them. The canvas pans by dragging empty space, zooms with the wheel, fits all nodes with **Fit** or **F** / **Home**, box-selects with Shift+drag and moves the selection together. Ctrl+C/V/D copy, paste and duplicate selected nodes with their internal wires, and Delete/Backspace removes them and their wires. **+ Add node** or a right-click menu lists every node kind. Each card shows its name, kind and first text field.
- **Errors and Properties:** Selecting a node shows its parameters, including its Node name, in the Properties pane as **VOP Node**. A compile error shows in the message line, as a red outline and `!` marker with a hover tooltip, and as an error on the node. Selecting a Subnetwork shows its inner graph and ports below the canvas.
- **Save and load:** VOP graphs, node names, inner Subnetwork graphs and node positions save and load inside scene files like other nodes. See `docs/VOP.md` and `docs/shots/vop-canvas/`.

## [0.6.0] - 2026-12-26

Stream 0.6.0 adds VEX shaders, fur CVEX, a fuller Python pipeline, simulation constraints, a POP library and logical polygons across the SOP library.

### VEX shaders

- **Surface and displacement shaders:** Material Network can run a VEX Surface snippet and an optional VEX Displacement snippet with a bounded Displacement Scale, in the material pane, viewport and headless render.
- **Light and shadow shaders:** Light and Light Object can run a VEX Light snippet and a VEX Shadow snippet, with compile errors shown in the pane and default lighting kept on error.

### Fur and Python

- **Fur CVEX:** The new Fur CVEX node runs one VEX snippet over Hair Guides ribbons and point curves, reads curve attributes and writes `@furscale` and custom attributes.
- **hython and REPL:** `stream hython` runs scripts, `-c` code or an interactive REPL, can load and save scene JSON, and shares the app's embedded Python.
- **Startup scripts:** `pythonrc.py`, `ready.py` and `uiready.py` run when Python starts, the app is ready and the first UI frame is drawn; errors show as status warnings and do not stop startup.
- **HOM scene building and maths:** Python can create, wire, rename, move and destroy nodes, save and load scenes, and use `hou.Vector2`, `hou.Vector3` and `hou.Matrix4` as parameter and attribute values.
- **Script-built geometry:** Python SOPs can create points, polygons, polylines, boxes and spheres, add attributes and run per primitive, point, vertex or number, with string, dict and string-array attributes shared with VEX.

### Simulation

- **Simulation constraints:** The new Constraint Network SOP writes Pin, Hinge, Spring, Glue and Soft constraints, and RBD Solve and Cloth Solve read them and write `broken` back.
- **POP node library:** POP Network gains POP Source, Force, Attractor, Collision, Replicate, Color, Sprite and Kill, with group filters and saved parameters.

### Geometry

- **Logical polygons everywhere:** Generators, topology modifiers and utility SOPs (PolyWire, PolySplit, PolyCut, PolySoup, PolyReduce, Boolean, Refine, Font glyphs and more) keep logical polygons, n-gons and polylines; Triangulate, Triangulate 2D and TriDivide stay triangle makers on purpose.
- **Python-built topology and groups:** Python-built quads and n-gons keep their topology in HOM, scene JSON, VEX and the viewport, and `geo.createPrim` and `geo.addPrim` build common shapes.

### Not in this release

- USD import/export, compiled VEX, and the full Houdini node set.

## [0.5.0] - 2026-12-26

Stream 0.5.0 completes the VEX context set. VEX now runs in SOPs (Attribute
Wrangle, VOP Network and CVEX), POPs (POP Wrangle and POP VOP), DOPs, CHOPs and
COPs, all through the same parser and interpreter. Changes since v0.4.0
(`960f5f7..422fdc7`).

### VEX across the contexts

- **SOPs:** the Attribute Wrangle SOP runs a snippet over points, primitives,
  vertices or detail, and the VOP Network SOP compiles its node graph to VEX.
  The new CVEX SOP compiles one snippet once and runs it over the points of its
  input, or over a second surface input when Run Over is Surface. A snippet
  reads and writes `@P`, `@N`, `@Cd`, `@A`, `@v` and `@up`; writing `@P` moves
  the points. A surface run also supplies `@uv` and writes `@Cd` for each
  surface point. A compile error reports once and runs nothing, returning the
  input unchanged. A runtime error reports `run N: <message>`, restores that
  run's point and continues with the other points. The parameter pane shows
  the snippet, the run mode and `No error` or the error line. The node saves
  and loads with the scene.
- **POPs:** POP Wrangle runs VEX over particles with `@P`, `@v`, `@N`, `@Cd`,
  `@age`, `@life`, `@group`, `@mass` and `@radius`. POP VOP compiles a small
  typed graph to VEX and runs it through the same particle path. Both have a
  group filter, and compile or runtime errors leave particles unchanged.
- **DOPs:** the VEX Microsolver in the DOP chain runs once per step over points
  or primitives. It exposes `@P`, `@v`, `@mass`, `@orient`, `@w`, `@force` and
  the object's field attributes, with a group filter. A force written on one
  step is applied by the rigid solver on the next step. Compile and runtime
  errors leave the step unchanged and show in the DOP pane with the step
  number.
- **CHOPs:** the VEX CHOP runs a channel declaration line and `VEXpression`
  once per sample with `$T`, `$FF`, `$C`, `$NC` and `$V`. It reads input
  channels by name or with `ch()`, and can change, add or replace channels.
  Errors show in the CHOP pane as `No error` or `sample N: <message>` and
  leave the input channels unchanged.
- **COPs:** the VEX Generator COP makes an RGBA float image from a snippet, and
  the VEX Filter COP runs a snippet once per pixel of its input image. Both
  use `$X`, `$Y`, `$W`, `$H`, `$U`, `$V` and `$T`; the generator sets `@Cd` and
  `@A`, and the filter reads and writes them and reads the original pixel as
  `@input`. Errors show in the COP pane as `No error` or the error line and
  leave the input image unchanged.
- **CVEX:** the CVEX SOP runner shares the same VEX parser and interpreter as
  every other context. There is no second parser, and a compiled snippet is
  reused for every run. The CVEX node and all VEX nodes save and load with the
  scene.

### What VEX still cannot do

- **Fur CVEX:** the CVEX runner works on geometry and a surface input, but
  there is no fur or hair CVEX context.
- **Shaders:** there are no surface, displacement, light or shadow VEX
  shaders. The VOP Network SOP still evaluates its graph directly, not as VEX
  code.
- **DOP volume fields:** the VEX Microsolver has a Volumes choice, but the DOP
  solver has no gas or volume fields, so a volume run returns an error; only
  points and primitives have data.
- **Compiled code:** the parsed tree is cached and interpreted. VEX runs
  slower than compiled Houdini VEX on the same snippet, and there is no
  machine code output.

## [0.4.0] - 2026-12-25

Stream 0.4.0 makes the browser build much smaller, cuts per-frame preparation
time, and adds VEX scripting to the POP network. Changes since v0.3.1
(`4ca3b81..d08f605`).

### Browser build size

- The browser wasm is 2.74 MB gzipped, down from 9.54 MB in v0.3.1. Raw
  `stream_bg.wasm` is 6.47 MB, down from 20.8 MB. The UI fonts are subset to the
  glyphs the app uses, and the release profile uses size optimisation.

### Performance

- Per-frame preparation time fell from 54.1 ms to 1.37 ms in the headless
  per-frame prep benchmark (200-row Grid, 40,401 points, plus a Light). Cached
  viewport geometry, vertex and index buffers, and graph preparation work;
  MSAA is selectable (Off, 2x, 4x).
- Browser startup and orbit timing on the software-rendered test VM stayed
  within run-to-run noise; the measured gain is the per-frame prep test.

### VEX in particles

- POP Wrangle: a new POP chain node runs a VEX snippet over every particle with
  `@P`, `@v`, `@N`, `@Cd`, `@age`, `@life`, `@group`, `@mass` and `@radius`,
  with a group filter. Compile and runtime errors leave particles unchanged
  and show in the POP pane.
- POP VOP network node: a small typed node graph inside the POP chain with
  input nodes for P, v, N, Cd, age, life and mass, Math, Noise, Mix and Ramp
  nodes, and output nodes for P, v, N and Cd. It compiles to VEX and runs
  through the same path as the POP Wrangle, saves with the scene file, and
  starts with a Noise into Ramp into Cd example graph.

## [0.3.1] - 2026-12-24

### Added

- Terrain: heightfield nodes for noise and pattern generation, blur, adjust,
  masks by slope, height and curvature, hydraulic and thermal erosion, slump,
  heightfield to mesh and scatter on heightfield. Slopes are masked so trees sit
  on flat ground and rocks on steep ground. Demo scenes are
  `assets/demos/terrain.json` and `assets/demos/terrain_eroded.json`;
  screenshots are in `docs/shots/terrain/` (`eroded.png` and
  `slope_scatter.png`).
- Fluid and cloth simulation: SPH fluid nodes (Fluid Source, Fluid Solve, Fluid
  to Points, Fluid Surface) with a box container, viscosity, surface tension and
  an isosurface mesh; pinned cloth nodes (Cloth Grid, Cloth Pin, Cloth Solve,
  Wind) with wind noise and ground and sphere collisions. Both follow the frame
  range and write and resume per-frame cache files. Demo scenes are
  `assets/demos/fluid.json` and `assets/demos/cloth.json`; screenshots are in
  `docs/shots/sim/` (`fluid_splash.png` and `cloth_drape.png`).
- Fracture and rigid bodies: Fracture cuts a closed mesh into seeded Voronoi
  pieces with jitter, clustering, impact bias and a minimum piece volume. Glue
  holds the pieces until a contact impulse breaks the bond. RBD Solve gives the
  pieces mass from volume, gravity, ground and sphere contacts, friction,
  restitution and damping, follows the frame range and writes and resumes
  per-frame cache files. Demo scenes are `assets/demos/fracture.json` and
  `assets/demos/fracture_glue.json`; screenshots are in
  `docs/shots/fracture/` (`before_break.png`, `mid_break.png` and `pile.png`).

### Changed

- Dependencies: `eframe` and `egui` 0.38.0 to 0.38.1. This is a lockfile-only
  patch update and does not change user-visible behaviour.
- Test count on `main`: 808 tests pass.

## [0.3.0] - 2026-12-15

- Ember design system with a dark and a light theme. Press `Ctrl+Shift+T`, or
  use Display, to switch. The tokens live in `src/ember_tokens.rs`; the rules and
  colour tables are in `docs/ember/designsystem.md`.
- A compact, dense interface: 22-24 px parameter rows, a 300 px Parameters pane,
  110x26 network nodes, a 24 px menu bar and a 84 px timeline. The tool shelf and
  the tab row show whole items in one row and a "more" menu for the rest, so no
  tool or tab is cut at 1600 or 1440. No label is smaller than 11 px.
- Interface text uses Inter and readouts use JetBrains Mono. Both SIL OFL fonts
  are bundled in `assets/fonts/` with their licence files.
- The light theme viewport sky is a pale blue-grey; the dark sky is unchanged.
- The TOP network and a work item model. A TOP Network SOP node holds a graph of
  scheduling nodes that cooks to a list of work items (`src/top.rs`). A work
  item has an id, a frame or a frame range, a partition, an index, the ids it
  depends on, a text, float and int attribute dictionary, a state (waiting,
  running, done, failed, cached or skipped), a list of output files, an exit code
  and a log. Twelve nodes ship and each does real work: File Pattern with `$F`,
  `$F2`, `$F3`, `$F4` and `$OS` substitution, Range, Wedge, Split, Wait for All,
  Merge, Partition By Attribute, Filter By Expression, Sort, Command (a real
  shell command per item, with its exit code), ROP Fetch (a material render or a
  SOP cook per item) and Subnet. The cook orders the items with a topological
  sort, runs them one at a time, skips an item whose output files are newer than
  its inputs, and marks everything downstream of a failed item skipped rather
  than done. Every item that writes files gets its own cache folder. A TOP
  Network pane shows the items with their state and the counts of every state,
  the selected item's attributes, inputs, exit code, log and files, and cooks on
  demand; `--top-cook <graph.json>` cooks a graph and writes the files, and
  `--top-bench` times a 1,000 item cook and a dependency sort. Eighteen unit
  tests check the order, the cache, a failing item, thirty files from a merge of
  three branches, a wedge, a filter and a real PNG from a ROP Fetch.
  `docs/TOP.md` covers it and `docs/PARITY.md` is now 132 done and 174 missing.
- The material and shader system. A material is our own graph of nodes that run
  per pixel (`src/shader.rs`): seventeen kinds (Constant, Parameter, Dot, Cross,
  Normalize, Mix, Multiply, Add, Pow, Noise, Checker, UV Lookup, Fresnel, Normal
  Map, Bump, Principled and Output), compiled into an ordered program and
  evaluated at a point with its position, normal, view direction, UV and tangent
  frame. The Principled node carries base colour, roughness, metallic, specular,
  emission and opacity, and shading is Lambert diffuse plus a GGX specular lobe
  with Schlick Fresnel, so a half grey surface facing one unit light gives
  exactly 0.5 and sixty degrees off gives half of that. A new
  `src/matrender.rs` shades real geometry: a camera, a flat triangle list, a BVH,
  Moller-Trumbore, one ray per pixel, two directional lights, a linear float
  frame written to PNG with no tone map so 0.5 is byte 128. The `Material` LOP
  node writes the USD shape, a `Material` prim with a `Shader` prim,
  `outputs:surface` and the UsdPreviewSurface inputs, plus the graph itself in
  `string stream:shader`, and `scene_from_stage` shades each prim through its
  `material:binding`, with a default for a prim that has none. A Material
  Network SOP node and pane author the graph with a shaded sphere preview.
  `--mat-render` shades cooked SOP geometry, `--mat-stage` shades a LOP stage and
  `--mat-bench` times both. Twelve unit tests, five renderer tests and fifteen
  scenario files in `tests/mat/` check real numbers, including a quad that fills
  the frame as 0.5 in every pixel. `docs/MATERIALS.md` covers it and
  `docs/PARITY.md` is now 125 done and 176 missing.
- The COP network and an image model of our own. A COP Network SOP node holds
  an ordered graph of image operators in a text parameter. An image is a
  width, a height, a sample depth and a list of planes; a plane is one name and
  one float sample per pixel, so R, G, B, A and extra planes such as depth and
  mask all travel through a filter. The depths are 8-bit, where a sample sits on
  the 1/255 grid, and 32-bit float, which is the depth the cook always runs in:
  an 8-bit PNG is read onto the grid, filtered in float, and quantised only on
  write. Fourteen nodes ship: Constant, Ramp, Noise, File, ROP File Output,
  Color Correct, Blur, Composite (over, add, multiply and screen with a straight
  alpha), Transform 2D, Crop, Resize, Switch, Merge and Subnet. `src/png.rs` now
  reads 8-bit PNG as well as writing it, so a File node reads a real file and a
  round trip is proven. A COP Network pane shows the picture with its resolution
  and plane list, the value under the cursor and every plane's range. Twelve
  tests and 22 scenario files in `tests/cop/` check real sample values: the
  constant colour, the hand kernel weights of a blur of one pixel, the composite
  of half alpha red over blue, both ramp ends, the half pixel transform and the
  PNG round trip. `--cop-bench` times a 10 node graph at 1024x1024 and a radius
  20 blur. `docs/PARITY.md` is now 120 done and 172 missing.
- The LOP network and a USD stage model of our own. A LOP Network SOP node holds
  an ordered graph of stage operators in a text parameter. A stage holds layers,
  a layer holds prims keyed by path, and a prim has a type, attributes and a
  transform stored as `xformOp:transform`, so it composes like any attribute.
  Composition follows a written rule: the root layer is strongest, then its
  sublayers in order; a prim exists when any layer has a spec for it and the
  strongest layer with a type sets it; an attribute takes the strongest opinion;
  an `over` carries no type; a reference maps the referenced default prim onto
  its target and is weaker than every layer beside it; a merge keeps its first
  input stronger. Eleven nodes ship: Stage, Sublayer, Reference, Xform,
  Transform, Modify, Merge, Group (a USD collection), Assign Material, Switch
  and Subnet. Flatten composes the stage into one layer, `--lop-flatten`
  `<graph.json> <out.usda>` writes it, and the reader reads our own output back
  identical, including the row-major matrix order USD uses. A LOP Network pane
  lists the flattened prims with their attributes and shows the `.usda` text.
  Eleven unit tests in `src/lop.rs`, eleven scenario files in `tests/lop/`, a
  `--lop-bench` run and `docs/LOP.md` cover it: a ten node graph cooks in 0.20 ms
  and flattens in 0.11 ms, and a hundred prims flatten in 0.09 ms. Only ASCII
  `.usda` is read or written; there are no payloads, variants, instancing or
  time samples. `docs/PARITY.md` is now 115 done and 175 missing.
- The CHOP network. A CHOP Network SOP node holds an ordered graph of channel
  operators, and every channel has a name, a sample rate and a sample array, so
  a channel is a signal over time and not one number. The graph is compiled once
  into a topological order and cooked over the whole sample range; loops are
  refused. Eleven nodes ship: Constant, Wave (sine, square, triangle with
  amplitude, period and phase), Noise (smooth, deterministic, seeded), Math (add,
  multiply, sine, clamp, fit range), Lag (a first order filter from rest), Slope,
  Trigger (a pulse at a threshold crossing), Merge, Switch, Resample and
  Animation. The output channels are published after every cook, and the existing
  channel reference reads them: a parameter expression `ch("wave")` returns the
  sample at the current frame, so a wave into a Transform's Translate cooked at
  frame 1 and frame 12 moves the points by 0 and 0.517638, which is the hand
  computed sine. `ch()` also still reads spare parameters, and only `hou.` and
  `chs()` need Python now. The Animation node reads the app's own keyframes by
  `node.parameter`, so a channel graph and the playbar share one set of keys. A
  CHOP Network pane prints the channels with their rate, count and first samples,
  lists the nodes, edits the selected node's channel name, inputs and values,
  picks the output node and shows every published channel name. Eight unit tests
  in `src/chop.rs`, eleven scenario files in `tests/chop/`, a `--chop-bench` run
  and `docs/CHOP.md` cover it: ten nodes and four channels at 240 samples cook in
  0.08-0.11 ms. `docs/PARITY.md` is now 111 done and 177 missing.
- The VOP network. A VOP Network SOP node holds a graph of typed nodes and wires
  in a text parameter, so it saves and reopens with the scene. The graph is
  compiled once into a topological order and then run for every point or every
  primitive; each output writes a named attribute, so `Cd`, `N`, `P`,
  `f@amount`, `v@dir` and `c@tint` all work, and `Cd`, `N` and `P` reach the
  built-in arrays. Eighteen nodes ship: Constant (float, vector, colour),
  Parameter (the bound attribute, `P`, `N`, the point number or the primitive
  number), Add, Subtract, Multiply, Divide, Dot, Cross, Normalize, Length,
  Noise, Ramp, Mix, Compare, Switch, Sin, Cos and Pow. A Parameter node reads the
  attribute named by the node's Input attribute parameter, so one graph runs on
  any geometry. A wire that would make a loop is refused. A VOP Network pane
  prints the result of the last cook, lists the nodes, edits the selected node's
  type, inputs and values, adds and deletes nodes, and edits the outputs. The
  ramp had a real bug, found by the hand computed scenario: it interpolated
  every segment from the first stop instead of the previous one. Thirteen unit
  tests in `src/vop.rs`, nine scenario files in `tests/vop/`, a `--vop-bench`
  run and `docs/VOP.md` cover it. `docs/PARITY.md` is now 106 done and 182
  missing.
- The FEM network. A FEM Network SOP node fills a closed surface, or a box, with
  tetrahedra at a chosen resolution and simulates them as one body: rest and
  current node positions, velocities, lumped masses and a tetrahedron index
  list, with every surface point embedded barycentrically so the body deforms
  the original surface. The fixed chain Tetrahedralize, Pin, Gravity, Elastic,
  Integrate and Collide runs in order every frame. Elasticity is linear (small
  strain) and the substep count comes from the shortest rest edge and the wave
  speed, so a stiffer body takes more substeps instead of exploding. Pin holds
  the nodes within a radius of a point group at rest, and Collide keeps the
  nodes above a floor and outside sphere and box colliders. The whole state of
  a frame is one JSON `fem.NNNN.fem` file, and a cook that resumes from frame
  20 matches a fresh 1-40 cook byte for byte. The output is the deformed surface
  as SOP geometry with a normal per vertex and `fem_id`, `fem_pin`, `fem_speed`
  and `v`, so a FEM result caches and renders. A FEM Network pane lists the tet,
  node and pin counts, the body table, the chain with each node's own
  parameters, and play, pause and step. Twelve unit tests in `src/fem.rs`, eight
  scenario files in `tests/fem/`, a `--fem-bench` run and `docs/FEM.md` cover
  it. The box collider now also pushes out a point with no radius of its own.
  `docs/PARITY.md` is now 104 done and 182 missing.
- The POP network. A POP Network SOP node holds a particle stream beside the DOP
  objects: every particle has an id, position, velocity, age, life, group, mass,
  radius, colour, birth normal and source velocity. The fixed chain Birth (from
  a surface or a volume, with a rate and a life spread), Emit Velocity (normal,
  cone or inherit), Force (gravity, wind, drag), Collision (kill or slide), Age
  and Group runs in order every frame, and five of them take a group filter so
  one chain treats two groups differently. The whole stream of a frame is one
  JSON `pop.NNNN.pop` file, and a cook that resumes from frame 20 matches a
  fresh 1-40 cook byte for byte. The output is SOP geometry with `age`, `life`,
  `id`, `v`, `group`, `mass`, `radius` and `Cd`, so a POP result caches and
  renders like any other geometry. A POP Network pane lists the particles, the
  chain with each node's own parameters, and play, pause and step. Eleven unit
  tests in `src/pop.rs`, eleven scenario files in `tests/pop/` and `docs/POP.md`
  cover it. The DOP box collider now also pushes a body out through the nearest
  face when it is deep inside, which the POP slide mode needed.
  `docs/PARITY.md` is now 101 done and 182 missing.
- The DOP network. A DOP Network SOP node holds solver objects with their own
  transform, mass, velocity and lifetime, and runs the fixed chain Spawn,
  Gravity, Wind, Ripple, Wire, Rigid Body and Lifetime on them in order. The
  whole state of a frame is one JSON `dop.NNNN.dop` file, and a cook that
  resumes from the saved frame 20 matches a fresh 1-40 cook byte for byte.
  Input 0 becomes the objects, input 1 the static colliders, and the output is
  SOP geometry in world space with `dop_id`, `dop_mass`, `dop_lifetime` and
  `dop_speed` beside the object's own attributes. Rigid objects fall under
  gravity, collide with the floor, sphere and box colliders and each other,
  and settle; ripple and wire are the same solvers the SOPs use, stepped one
  frame per cook. A DOP Network pane lists the objects, the chain with each
  solver's own parameters, and play, pause and step. Ten unit tests in
  `src/dop.rs`, ten scenario files in `tests/dop/` and `docs/DOP.md` cover it.
  `docs/PARITY.md` is now 99 done and 182 missing.
- VEX depth: geometry queries, geometry creation, structs and a parse cache.
  `neighbours`, `primuv`, `intersect` and `xyzdist` read the input geometry,
  and `intersect` and `xyzdist` fill reference arguments as Houdini does.
  `addpoint` and `addprim` build new points and triangles, so a wrangle can
  create geometry and not only edit it. `struct` declarations with typed
  fields, a constructor and field read and write join the language. A snippet
  is parsed once and the tree is kept by source text, so later cooks skip the
  parse. Six new snippet files in `tests/vex/` (66 in total) and seven unit
  tests in `src/vex/tests.rs` cover the additions, which start at the same
  time as a fix that serialises calls into `hou`, because CPython can switch
  threads between bytecodes and two cooks could swap its module globals.
  `docs/PARITY.md` is now 96 done and 185 missing.
- Simulation depth. A new Ripple SOP solves a damped 2D wave equation with
  input sources, fixed edges and stable sub-stepping. Wire gains elasticity,
  plasticity with permanent rest lengths, a sphere collider and collider
  objects from a second input. A File Cache SOP writes one JSON `.sim` file per
  frame, resumes from it and retimes with a frame offset, with clear errors for
  missing or damaged files. Seven cases in `tests/sim/`, a `--sim-bench`
  benchmark, and `docs/SIMULATION.md`. `docs/PARITY.md` is now 93 done and 188
  missing.
- Python and HOM. The app embeds CPython 3.12 through pyo3 (stable ABI,
  auto-initialised), logs the version, and keeps running with a clear reason if
  the interpreter cannot start. A 64-call `hou` module covers node lookup,
  parameters, geometry points and prims, attributes, frame, time and playbar.
  A Python SOP runs once over the input geometry and shows line and traceback
  on error. Parameter fields accept `hou.`, `ch()`, `chs()`, `$F` and `$T`
  beside the old expressions. 40 script tests in `tests/python/`, a
  100,000-point Python/VEX benchmark (`--python-bench`), headless
  `--python-script`, and `docs/PYTHON.md`. `docs/PARITY.md` is now 93 done and
  188 missing.
- VEX is now a real language. `src/vex/` has a lexer, parser and interpreter
  with int, float, vector2/3/4, matrix2/3, string, dict and arrays, implicit
  casts, the full control flow (if/else, for, foreach, while, do, break,
  continue, return), user functions with defaults and recursion, all operators,
  64 built-in functions, custom and array attributes, and point/prim/vertex
  runs. Attribute Wrangle gains a Run Over parameter (points, primitives,
  vertices, detail). Compile errors name the line and column; runtime errors
  name the node and element and leave the input unchanged. 61 snippet tests in
  `tests/vex/`, a 1,000,000-point benchmark (`--vex-bench`, 1.99 s on an
  i5-1135G7), and a documented noise-displacement example in `docs/VEX.md`.
- Parity audit. `docs/PARITY.md` now lists 281 Houdini 20.5 capabilities item
  by item: 93 done and 188 missing, each with the Stream file or the missing
  system and a size. It removes the old percentage score and the unverifiable
  "1,197 SOPs" denominator. The README no longer claims 523 full operators or
  37% coverage.
- Six network and animation features: a rich node info popup on hover, saved
  network view bookmarks in the network options menu, spare parameters on every
  node, parameter expressions (`$F`, `$T`, spare names, arithmetic and maths
  functions) with inline errors, a Dope Sheet pane with key diamonds, scrubbing
  and double-click key delete, and a UV View pane that draws the `uv` layout.
  Spare parameters, expressions and bookmarks save in the scene JSON, and the
  UI feature checklist rises to 38 full of 48.
- Six foundation systems: a half-edge topology layer with boundary and
  non-manifold groups, a mesh Repair SOP, Catmull-Clark subdivision with
  crease groups, UV island packing with UDIM tiles, a noise Heightfield
  generator and thermal terrain Erosion.
- Six more working systems: a Gerstner Ocean surface, ribbon Hair Generate,
  a Verlet Wire solver, a bicubic Bezier Surface, class-to-class Attribute
  Convert and a marching-tetrahedra Volume isosurface. Hair Guides grow
  ribbon guides from the input surface.
- Six effects and pipeline systems: an MPM snow/sand solver on a staggered
  grid, a tetrahedral FEM soft body with the input surface embedded in its
  lattice, a steering Crowd solver on an optional terrain, an automatic Rig
  with linear blend skin weights, a CPU path tracer with next-event estimation and up to
  16 bounces in the render dialog, and an ASCII USD stage export with a mesh
  or point instancer, camera, lights and a preview material. The library now
  has 523 node kinds (521 geometry SOPs). `--scene <path>` opens a scene JSON at
  launch, so `--shot` can capture a demo scene; example scenes live in
  `assets/demos/`.

All notable changes to Stream are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Stream uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Stream is pre-1.0:
minor releases may change the scene JSON schema or keyboard behaviour.

## [Unreleased]

### Added

- Vertex attributes, vertex groups and edge groups. All eight Houdini attribute
  and group classes are now stored: point, vertex, primitive and detail
  attributes, plus point, vertex, primitive and edge groups. Vertex attributes
  use one row per triangle corner; edge groups use sorted point-index pairs.
- Attribute Create writes a vertex-class attribute. Group Create supports vertex
  and edge classes, and Group Rename, Group Copy and Group Delete act on every
  class. Attribute Rename and Attribute Delete also act on every class.
- The Geometry Spreadsheet has Vertices and Edges tabs. Vertices lists each
  triangle corner with its primitive and point index, vertex attributes and
  vertex groups. Edges lists unique point pairs and edge-group membership. The
  Detail tab lists vertex attributes, vertex groups and edge groups.
- Merge, Append, Extrude, ForEach, triangle retention and the shared topology
  rebuild keep vertex and edge data where the corner mapping is known. Mirrored
  geometry reverses vertex corners so the data stays on the same geometric
  corner. Older SOPs that rebuild topology without a corner mapping can still
  drop vertex or edge rows; `docs/PARITY.md` states that limit.
- Measured parity is 36.7% (about 37%), up from 28.2%, because the data model
  now covers all eight attribute and group classes.

## [0.2.0] - 2026-12-09

### Added

- Offline still renderer: File → Render Still evaluates the display geometry, traces
  camera rays through a BVH, shades with up to four scene lights, tests shadow rays,
  supersamples each pixel and writes an 800×450 PNG. It samples PNG and PPM textures
  through the `uv` attribute, writes normal, depth, albedo and UV AOVs, and runs an
  edge-aware denoiser. It is not a path tracer and has no shader graph or render farm.
- Render Still now has a settings dialog: width, height, samples, denoise, AOV output
  and a texture picker. The picker lists PNG and PPM files beside the output and in
  `assets/`, or accepts a typed path. A `<stem>_texture.png` beside the output is still
  used automatically when the texture field is empty.
- Particle Sim SOP: a deterministic, time-driven particle system with an optional
  point emitter, staggered births, gravity, life, one ground bounce, speed and seed.
  It writes `age`, `life` and `v` attributes and appears in the New shelf. The
  current frame supplies the time by default, so Play moves the system; Manual
  Time, or a keyed Time channel, holds a fixed time.
- Vellum, RBD, FLIP and Pyro SOPs. Vellum is a Verlet cloth solver with structural,
  shear and bend constraints, pins, wind and floor collision. RBD uses quaternion
  rigid bodies with restitution and floor and body-body sphere collisions. FLIP is
  a particle-grid fluid with a spatial hash, density relaxation, wall collisions
  and a particle-to-grid pressure projection. Pyro is
  a 3D Eulerian smoke grid with advection, buoyancy, dissipation and Jacobi
  pressure projection. All four are deterministic, follow the timeline by default
  and expose a Manual Time override.
- USD export now writes vertex normals and a `UsdPreviewSurface` material bound to
  the mesh, in addition to points and fan-triangulated faces.
- File → Export USD… writes the display geometry as ASCII `.usda` directly.
  Export OBJ still accepts a `.usda` path.
- HDA assets: a Subnet can promote child parameters into a real digital asset
  interface. Each promoted parameter keeps its type, range, default and a binding to
  one child node parameter; the promoted values drive the child network on every
  evaluation. File → Save HDA Asset writes the child network plus the interface to a
  `.streamhda` document, and Load HDA Asset restores both. The inspector edits the
  interface: promote, rename, rebind and remove parameters, set defaults and edit the
  asset values. Numeric promoted parameters are keyable on the timeline. There is no
  asset manager or Houdini Engine.
- 200 more SOPs, bringing the library to 407 operators (405 geometry SOPs). All
  200 labels match a Houdini SOP label. The batch is data-driven: one table in
  `src/sop_presets.rs` maps real names to shared geometry, attribute, group, UV
  and curve operations. It adds 18 generators and 182 modifiers, including
  Adaptive Prune, Assemble, Attribute Adjust Float/Integer/Vector, Cluster,
  Convert, Crease, Deformation Wrangle, Detangle, Group by Lasso, Measure
  Thickness, Planar Inflate/Patch/Pleat/Tiles, Quad Remesh, Remesh Bubbles/Grid,
  Spline Align/Basis/Clay/Creep/Fillet/Fit/Project/Round/Surfsect/Trim, Split,
  Wireframe, the Labs geometry and UV tools, and the remaining curve and
  utility operators in the Houdini index that do not need a simulation, USD or
  HDA system. Many entries run a simplified, parameterised version of the
  named Houdini node; the parity page lists that limit.
- A third breadth batch of 100 SOPs, bringing the library to 507 operators (505
  geometry SOPs). All 100 labels match a Houdini SOP label. The names cover geometry,
  deformation, attribute, group, UV, curve and utility families, including Edge Flip
  (with a coplanarity guard), Point Jitter, Exploded View, Attribute Paint, Attribute
  from Map, UV Edit, Guide Deform, Hair Generate, Metaball, Point Cloud Normal and
  Labs Texel Density. The names are backed by shared, parameterised operations: as with
  the earlier batches, many names map to a subset of the named Houdini node, and the
  parity page lists that limit.
- Primitive and detail attributes and primitive groups. Attribute Create now
  has a Class choice (Point, Primitive, Detail); Group Create writes point or
  primitive groups; the spreadsheet shows primitive and detail attributes and
  primitive groups. Stream now covers 5 of 8 Houdini attribute and group
  classes, up from 2.
- 100 more SOPs (the first breadth batch), bringing the library to 202
  operators at that point. All 100 names match a
  Houdini SOP label. Curves, polygons and topology: Sprite, Point Generate,
  Spiral, Super Quad, Starburst, Draw Curve, L-System, PolyPath, PolySpline,
  Tri Bezier, Circle from Edges, Circle Spline, Copy to Curves, Instance,
  Stitch, PolySplit, PolyCut, PolyDoctor, Triangulate 2D, TriDivide, PolySoup,
  Poly Bridge, Poly Expand 2D, PolyHinge, PolyPatch, PolyLoft, Unsubdivide,
  Edge Divide, Point Weld, Chain, Connect Adjacent Pieces, Edge Fracture,
  Separate Pieces, Linear Reduce, Extract Contours, Extract Centroid and
  Enumerate Pairs. Attributes and groups: Promote, Sort, Fade, Mirror, Cast,
  Composite, Swap, Combine, Expression, Fill, Remap, Reorient, Adjust Color,
  Distance along/from Geometry, Proximity, Transform By Attribute, Rest
  Position, Blast by Attribute, Transfer by UV, Extract Transform, Group Find
  Path, Range, Expression, Invert, Promote, from Attribute Boundary and Groups
  from Name. Deformers, UVs and utility: Inflate, Deflate, Bulge, Shrinkwrap,
  Ray, Soft Peak, Soft Transform, DeltaMush, Edge Relax, Edge Straighten,
  Laplacian, Comb, Winding Number, Flatten, Fractal, Sculpt, Trail, Sequence
  Blend, Blend Shapes, Match Size, Switch-If, Attribute from Parameters, Spline
  Cap, Edge Equalize, Visibility, UV Layout, UV Texture, UV Fuse, UV Relax, UV
  Pelt, UV Auto Seam, Curve Intersect, Object Merge, Unpack Points and Edge
  Transport.
- 28 more SOPs, bringing the library to 102 operators: Curve, Revolve, Loft,
  Skin, Join, Ends, Bbox, Bound, Align, Facet, Edge Cusp, Refine, Debride,
  PolyFill, PolyWire, Hole, Wave, Magnet, Edge Collapse, UV Transform, UV
  Flatten, Attribute Create, Attribute Randomize, Connectivity, Group, Group
  Transfer, PolyFrame and Attribute Interpolate. PolyFill matches edges by
  position and Connectivity matches points by position, so flat-shaded
  generators close and connect as one surface.
- Measured parity table (`docs/PARITY.md`): 505 geometry SOPs (507 node kinds)
  of 1,197 documented names (42.2%), 479 exact matches, 5 of 8 attribute and
  group classes, 25 of 68 hotkeys exact plus 32 full and 4 partial of 48 UI
  features, one still renderer with textures, AOVs and a denoiser, five solvers,
  weighted overall 28.2% (~28%).
  `tools/parity.py` reproduces the numbers from the saved Houdini pages.
- USD: ASCII `.usda` meshes import through the File SOP (all `def Mesh`
  prims, polygons fan-triangulated) and export from File → Export as a static
  mesh prim with normals and a preview material. USD transforms and the prim
  hierarchy stay outside the SOP preview, as with the other formats.
- Viewport transform handles: Move/Rotate/Scale draw axis handles at the
  geometry pivot, dragging one constrains to that axis, and X / V / C force
  the X / Y / Z axis mid-drag. The magnet still snaps the increments.
- Editable curves: with a Path SOP selected, `Enter` (or the Curve tool)
  edits its control points in the viewport — click to append, drag to move,
  Shift-click to remove — writing back to the node's Points parameter.
- Remesh SOP: voxel occupancy remesh that rebuilds a watertight shell at a
  chosen voxel size.
- PolyBevel SOP: inset-ring chamfer on every edge, with boundary edges closed.
- Dissolve SOP: collapses short edges in a point group to simplify topology.
- UV Unwrap SOP: harmonic (Tutte) unwrap of open islands into a vector
  attribute, with a planar fallback for closed islands.
- For-Each SOP: iterate over points, primitives or connected pieces, running
  a child network once per piece and merging the results. Each result carries
  an `iteration` attribute, and a group field limits which pieces run.
- Subnet SOPs: a Subnet node owns a child SOP network whose Subnet Input
  receives the parent's first input. Child networks evaluate recursively,
  save inside the scene JSON, and recompute when anything inside them changes.
- Component selection modes: `1`–`5` choose objects, points, edges,
  primitives or vertices and `F8` toggles object/component. Click and the
  marquee pick the current kind, Shift adds, the overlays draw edges and
  primitives as well as points, and `Delete` builds a Delete SOP from a point
  selection.
- Network sticky notes (`Shift+P`): a draggable, resizable card with inline
  text and a close chip, drawn behind the nodes and saved with the scene.
  `=` adds a File SOP in the network, matching Houdini.
- Network boxes (`Shift+O`): a labelled rectangle around the selected node
  that moves its members together and saves with the scene.
- `P` opens Houdini's floating parameter pane: the selected operator's name,
  path, display flag and parameters in a draggable window.
- `Space`+`B` (or View ▸ Quad View) splits the scene view into
  persp/top/front/right panes. Each pane gets its own render target and
  camera uniform, and picking keeps working on the perspective pane.
- Named point attributes and point groups (`src/attributes.rs`): `Geometry` carries
  float and vector attribute columns and group member lists, defaulted in scene
  JSON so a 0.1.1 scene still opens. Group specs accept `0-10 14`, `*` and clamp
  to the geometry.
- Attribute Adjust writes a named float attribute on every point or inside a
  group; Group Create builds a named point group from a point list.
- Resample redistributes a point path at an even arc length, Carve keeps the
  part between two arc-length fractions, and Reverse flips a path while
  renumbering its attribute columns and point groups.
- Delete removes the points a group spec names and the triangles that used
  them; Fuse welds points closer than a distance; Attribute Delete, Attribute
  Rename and Attribute Noise edit named attributes.
- Attribute Wrangle: a small VEX-style expression language (`@name =
  expression;` with `+ - * /`, parentheses, unary minus and references such as
  `@P.x`, `@Cd.r` and `@height`). A parse error is shown in the parameter
  pane and the node returns its input unchanged.
- Boolean: a BSP tree clips two closed meshes into a union, a difference
  or an intersection, keeping one copy of overlapping coplanar faces.
- A Select-tool drag marquee selects every point inside the box it draws.
- Component selection: click a point with the Select tool to select it,
  Shift-click adds or removes points, the viewport draws the dots, the
  status bar counts them and a new display clears them.
- The node bypass flag: a yellow chip in the network (or the node menu)
  that hands the node's first input straight downstream. Scenes keep it.
- `C` opens a radial tool menu over the scene view: hold it, point at a
  wedge and release to switch tools.
- A Display menu in the top bar: display options, wireframe, ground grid,
  orthographic, loop playback and repeat last tool.
- `D` opens a display options dialog (wireframe, ground grid,
  orthographic, playback range and FPS, framing commands) and `Q` repeats
  the last tool placed from the shelf.
- Boolean unions, subtracts and intersects two closed meshes with a BSP
  tree, splitting crossing triangles along the other mesh's planes.
- Group Copy and Enumerate, and the wrangle gains constants (`pi`, `e`)
  and functions (`sin`, `sqrt`, `clamp`, `lerp`, `pow`, `length(@P)`,
  `distance(@P, @Cd)`, `dot(@P, @Cd)` and friends).
- Capsule (latitude rings and poles), Add (points from an x y z list,
  optionally one polygon) and Clean (drop degenerate triangles and unused
  points).
- PolyExtrude (lift a face group with side walls), Attribute Blur (average
  a float attribute across edges), Group Rename and Group Delete.
- Divide (a triangle splits into (cuts + 1)<sup>2</sup>), PolyReduce (weld
  down to a percentage) and PolyCap (fan a boundary loop closed).
- Attribute Transfer (nearest-point copy between two meshes), Clip against
  an axis-aligned plane that splits crossing triangles, and Group Expand and
  Shrink across triangle edges.
- Attribute Copy, Measure (per-point `area`), Sort by attribute and Group
  Combine (union, intersection, subtract).
- Peak pushes points along their normals, Copy and Transform repeats the
  geometry with stepped translate, rotate and scale, and UV Project writes a
  planar `uv` vector attribute along X, Y or Z.
- Held <kbd>Space</kbd> is Houdini's view chord: Space+H/A/G frame grid, all
  and selected, Space+O toggles orthographic and Space+1–4 pick a view. A bare
  Space tap is still playback.

- A Path SOP: a point-only polyline through a `Points` list of `x, y, z`
  triples separated by semicolons or newlines, either straight or smoothed
  with Catmull-Rom and sampled `Divisions` times per span, and optionally
  closed. It feeds Sweep, Copy to Points and the viewport's point crosses. The
  Create shelf's reference-only Path entry is now this real operator; Curve
  Bezier still needs an editable Bezier-curve SOP.

## [0.1.1] - 2026-12-05

A dependency update: no scene format, operator or shortcut behaviour changed.

### Changed

- `miniz_oxide` 0.8.9 → 0.9.1. Crates that still require 0.8 keep their own
  0.8.9 copy, so both versions are in `Cargo.lock`.

## [0.1.0] - 2026-12-05

The first release.

### Added

- Supported shelf entries can be dragged onto the Network pane and create
  their node at the drop point, in addition to the existing click-to-create
  path.
- Headless egui tests drive the real shelf row (including its horizontal
  ScrollArea and a non-SOP context shelf through `App::shelf_tools`), the snackbar
  outcome and the real Network drop handler: click and drag-start detection,
  the drag payload, drop position and cancellation of a pending network fit.
  Activation tests cover every supported and reference-only shelf entry and
  every context shelf.

- A native workspace built with Rust, egui and wgpu: dockable panes, a Create
  shelf, menus and a dark theme that does not follow the OS theme.
- 33 SOP operators: File, Box, Sphere, Grid, Torus, Tube, Cone, Circle, Line,
  Font, Platonic Solid, Camera, Light, Transform, Mountain, Noise, Twist, Bend,
  Taper, Color, Normal, Subdivide, Smooth, Mirror, Attribute, Merge,
  Copy to Points, Scatter, Switch, Null, Blast, Sweep and Extrude.
- A wgpu viewport with shaded and wireframe display, two-sided shading, a ground
  grid, perspective and top, front and right views, framed geometry and transform
  tools.
- A timeline with current frame, playback, play mode, In/Out range, FPS and keys
  drawn on a full-width ruler.
- Model import through the File SOP for OBJ, ASCII and binary STL, glTF 2.0
  (embedded, external buffers and GLB) and ASCII/binary FBX meshes, including
  multi-file drag and drop.
- Scene save and open as versioned JSON (schema version 2), and OBJ export with
  positions, vertex colours, normals and triangle faces.
- Houdini-style navigation and shortcuts, including Alt view chords, Home Grid,
  Home All, Home Selected, the Select, Move, Rotate and Scale tools, and the four
  standard views. The README lists the full key table.
- Camera and light scene objects: look-through cameras and point, spot, distant,
  area, ambient and environment lights, with up to four evaluated at once.
- Font text generated from the bundled Pretendard outlines, with weight,
  tracking, alignment and depth controls.
- A shared Stream mark used by the title bar, Help, window icon, taskbar icon,
  website and Windows `.ico` resources, plus embedded Windows version metadata.
- A static product site and reference documentation in `site/`.
- GitHub Actions checks, a tagged release workflow, Dependabot updates, issue and
  pull request templates, and this changelog.

### Changed

- Font, Platonic Solid, Camera and Light shelf entries explicitly use the same
  real-node creation path as the other SOP tools.
- Reference-only shelf entries and non-SOP context tabs now name the concrete
  missing capability (editable curves, volume/caustic/portal lighting, a USD
  stage, a solver, or a rig/hair data model) instead of a generic notice.
  Clicking a reference-only entry shows that explanation in the status
  snackbar; it remains non-draggable and creates no node.
- Camera and Light no longer become the display node when they are the first
  nodes in an empty graph; scene objects leave the display flag unchanged.
- The viewport rail's Curve tool is now labelled Line and creates a Line SOP
  titled Line, matching the implemented simple-line operator.

### Fixed

- Sphere poles and degenerate triangles are handled explicitly.
- Box, sphere and torus faces are wound outward, and the viewport renders both
  sides of a face with correctly flipped shading normals, so surfaces no longer
  appear hollow or shift while orbiting.
- Extrude produces closed geometry for both positive and negative distances.
- Menus and dropdowns stay dark and legible when Windows uses the light theme.
- The window, taskbar and Explorer show the Stream name and icon instead of the
  Cargo package name.
- FBX transforms follow the file's Euler order, pre, post and geometric
  rotations and pivot/offset conventions, and an inactive rotation stack no
  longer applies a pre-rotation.
- glTF loading validates node transforms and accessor and buffer-view bounds, and
  repairs missing normals.

### Security

- Model imports are capped at 512 MB per file, FBX compressed arrays at 256 MB,
  glTF accessors at four million rows, and glTF buffers are bounds-checked
  against their buffer views before allocation.
- Scene files are parsed as Stream JSON only; no code or external assets are
  loaded from a scene.

### Known limits

- Stream is a SOP workspace. Solver contexts (Vellum, DOP, LOP/USD, MPM, FEM,
  crowd and ocean) open their nearest real SOP toolshelf with an explicit notice;
  they do not run a simulation.
- Curve Bezier, Draw Curve, Path, Geometry Light, Volume Light, GL Light, Caustic
  Light and Portal Light are reference shelf entries that report that they are
  unavailable.
- No image textures, shader authoring or simulation.
- Model import reads geometry and node transforms only. Materials, textures,
  skinning, cameras and animation in an FBX or glTF file are ignored.
- The Windows build is not code-signed.
