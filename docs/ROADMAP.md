# Stream roadmap — full Houdini capability parity

## Engineering quality contract

Root `AGENTS.md` defines how every roadmap item must be implemented and verified: usable end-to-end workflows, failure and edge-case tests, safe data handling, security, performance, accessibility, desktop/web behaviour and visual evidence. It does not mark any roadmap feature complete.

## Visual design guidance

The root [`design.md`](../design.md) is the contributor/agent visual-quality contract for Stream's existing design system. It formalises precision, screenshot inspection and workbench/audit expectations; it does not introduce a new visual system or claim that the existing visual audit is complete.

## Parity ledger

The detailed [Houdini feature and workflow parity audit](PARITY.md) is the authoritative gap ledger across networks, desktop, browser, CLI, Python/HOM, MCP, interchange and production workflows.

## The end goal

Stream's long-term goal is **full feature and workflow parity with SideFX Houdini 22.0**, while remaining an independent, open-source Rust application with its own interface, architecture and identity.

This is not a plan to make a small Houdini-inspired SOP editor. Stream is intended to grow into a complete procedural 3D creation, animation, simulation, look-development, rendering and production-pipeline environment.

"100% parity" means every documented first-party Houdini capability in the defined reference scope has a usable Stream equivalent at comparable functional depth. It does not mean matching Houdini's source code, UI pixel-for-pixel, licensing, internal implementation or proprietary infrastructure. A feature is not complete just because a node with the same name exists.

### Reference scope

- **Baseline:** Houdini 22.0 and its official documentation, node families, workflows, APIs and release features.
- **Core scope:** first-party Houdini capabilities documented by SideFX: OBJ, SOP, DOP, POP, VOP/VEX, CHOP, COP/Copernicus, LOP/Solaris/USD, TOP/PDG, ROP, MAT/materials, APEX/KineFX, rendering, animation, scripting, asset creation, pipeline and UI.
- **Houdini 22 additions are included:** Gaussian splats, modern character/APEX workflows, improved quad remeshing and subdivision editing, curve animation/morphing, Solaris world-building and instancing, USD-in-SOP workflows, Karma improvements, Copernicus workflows and ML/data-generation tools.
- **SideFX Labs:** track useful first-party Labs tools as an additional compatibility programme. Labs tools are not a reason to narrow or delay core Houdini parity.
- **Third-party plugins:** not part of the 100% first-party baseline, but Stream must provide a documented extension SDK so an ecosystem can grow.
- **Desktop and web:** native desktop remains the primary full-capability product. The continuously updated browser app is also a real product and should reach the greatest practical parity; browser-only platform restrictions must be explicit and must not limit desktop.

### Reference documentation

- [Houdini 22.0 documentation](https://www.sidefx.com/docs/houdini/)
- [Houdini 22 — What's New](https://www.sidefx.com/products/whats-new-in-h22/)
- [Houdini node families](https://www.sidefx.com/docs/houdini/nodes)
- [Houdini geometry/SOPs](https://www.sidefx.com/docs/houdini/nodes/sop)
- [Solaris, Karma and Copernicus in H22](https://www.sidefx.com/products/whats-new-in-h22/lookdev/)
- [VEX reference](https://www.sidefx.com/docs/houdini/vex/)
- [Houdini Object Model / Python](https://www.sidefx.com/docs/houdini/hom/)
- [TOPs / PDG schedulers](https://www.sidefx.com/docs/houdini/tops/schedulers.html)

## How this roadmap is maintained

- This is the **one canonical roadmap**. Update this file in place; do not create another competing roadmap.
- [PARITY.md](PARITY.md) is the detailed, item-by-item implementation audit. Refresh it against the current repository and Houdini 22.0 before using old counts or declaring a percentage.
- The previous parity audit is a historical snapshot, not proof of the current state. The README, roadmap and audit have drifted as features shipped. Reconcile them before prioritising individual gaps.
- Do not publish a guessed overall percentage. Count individual capabilities and workflows, and distinguish **Done**, **Partial**, **Missing**, **Not applicable** and **Needs verification**.
- A capability is **Done** only when its real implementation, parameters, inputs/outputs, data semantics, error handling, documentation and automated tests are present. A similarly named placeholder, preset alias or pass-through node is not parity.
- A broad node family is not complete because a few representative nodes work. Audit the actual documented node families and their meaningful variants.
- Preserve existing completed work, release history, known limitations and architecture. Never replace a working subsystem merely to make it look more like Houdini.
- Every major subsystem must integrate with the others: geometry, attributes, VEX, Python, simulation, USD, materials, rendering, animation and PDG must be composable in real projects.
- Each milestone is a sequence of reviewable changes. Build foundations before dependent systems, add regression tests, and update [PARITY.md](PARITY.md) as each capability lands.

## Current project baseline

Stream has already moved well beyond its original small SOP-workspace scope. The repository README documents a native Rust/egui/wgpu application and a browser build. Existing work includes geometry and attribute workflows, a large SOP catalogue, multiple network types, VEX and VOP work, Python/Hython and HScript subsets, simulation systems, USD/LOP functionality, materials, an offline renderer, a local render queue, asset loading and a custom visual system.

The following are **existing foundations, not claims of full Houdini parity**. Their depth and limitations must be re-audited against the current code before a phase is closed:

- Geometry SOPs, logical polygons, attributes, groups, curves, UVs, terrain and procedural geometry.
- Object/scene graph, cameras, lights, transforms, instancing and scene viewport.
- DOP/POP/FEM/CHOP/COP/LOP/TOP/VOP/APEX-related graph or network foundations.
- VEX interpreter/compiler paths, wrangle-style workflows and VOP graph evaluation.
- Python SOPs, parameter expressions, a HOM-inspired API, Hython and Python panels.
- HScript subset, scene automation, CLI and MCP access.
- Cloth, fluid, rigid-body, pyro, wire, ocean, MPM, FEM, crowd and rig-related foundations.
- USD stage workflows, material/shading graphs, CPU rendering, AOVs, image I/O and render queue.
- Houdini asset readers and Stream's own subnet/digital-asset foundations.
- Shared design tokens, typography, reusable UI primitives, settings and visual audit tooling.
- Browser build and local-first workflows.

**Node counts are not a measure of parity.** A large catalogue made from shared presets does not equal hundreds of independently implemented Houdini operators. Audit implementation depth and behavior, not labels.

---

# Full capability roadmap

The sections below define the complete target surface. Individual checkboxes are open work unless the current implementation is verified and recorded in [PARITY.md](PARITY.md). Existing working features should be marked complete only after that verification.

## 0. Parity audit, architecture and release discipline

- [ ] Re-audit every existing Stream capability against the current source tree; reconcile README, ROADMAP and PARITY so they describe the same build.
- [ ] Build a Houdini 22 capability inventory from official docs: contexts, node families, tools, panes, APIs, file formats, render features and production workflows.
- [ ] Give every audit row a stable ID, reference link, Stream implementation path, status, test/evidence link, known limitation and dependency.
- [ ] Split "node exists" from "node behavior is compatible"; record parameter, input, output, data-type and edge-case coverage.
- [ ] Track compatibility by workflow as well as individual nodes: model, groom, rig, simulate, shade, light, render, composite, publish and automate.
- [ ] Establish reference scenes and golden outputs for geometry, simulation, materials, USD, animation, image processing and rendering.
- [ ] Establish a versioned scene/project format with migrations, deterministic serialization, recovery and backward compatibility.
- [ ] Define a stable internal data model for geometry, volumes, curves, packed data, agents, USD, images, channels and work items.
- [ ] Define a common cook/evaluation model: dependency graph, dirty propagation, caching, time dependency, error states, cancellation, scheduling and profiling.
- [ ] Establish capability gates for desktop and browser so each feature's support is visible and testable.
- [ ] Add release notes and compatibility notes for every shipped milestone.

## 1. Geometry data model and core procedural foundations

Houdini's breadth depends on supporting more than triangle meshes. Stream needs a general geometry/data model that all contexts and operators can use.
- [x] Shared geometry data model, typed attributes, first-class groups, primitive library and lazy evaluation (batch 17, unreleased): `src/geodata.rs` owns points, vertices with point and primitive ownership, primitives with vertex runs and detail; typed attribute columns (float, int, vector, string, dict, float/vector/string arrays) with defaults and strict type checks; point, vertex and primitive groups with add, remove, delete, rename and ownership-aware promote; a `PrimitiveType` / `PrimitiveLib` registry for plugging in new primitive kinds; an Arc-shared model handle on `Geometry` bridging HOM, VEX, `.bgeo` (with vertex groups), glTF/GLB/OBJ, viewport, headless render and Geometry Spreadsheet; the **Geometry Data** SOP; and `Graph` rebuild counters with 0 rebuilds on an unchanged cook shown in the status bar. Tests: `geodata::tests` (7), graph lazy/HOM/VEX/bgeo/glTF and `geometry-model` docs scene tests; `docs/GEOMETRY-MODEL.md`; scene `geometry-model` with shots in `docs/shots/geometry-model/`. The model is a sidecar behind the flat arrays; edge groups, full intrinsics, ordered selections and model-native HOM/VEX APIs stay open.

- [ ] Complete point, vertex, primitive and detail attribute semantics, including type info, defaults, metadata, groups, intrinsics, ownership and conversion rules.
- [ ] Complete point, vertex, edge and primitive groups, ordered selections, group expressions, pattern syntax, membership operations and group transfer.
- [ ] Add native NURBS curves and surfaces, rational weights, knots, orders, CVs, trims and surface parameterisation.
- [ ] Complete Bezier curves and surfaces, editable handles, tangent modes, arc-length parameterisation and curve/surface evaluation.
- [ ] Add native volume primitives, named fields, transforms, voxel metadata, sampling, resampling and sparse storage.
- [ ] Add OpenVDB-compatible sparse volumes, level sets, fog volumes, vector grids, topology operations and VDB I/O.
- [ ] Complete packed primitives, packed fragments, instances, prototypes, point instancers and efficient shared geometry.
- [ ] Add first-class point-cloud data and spatial-query APIs, including nearest point, radius search, neighbours and density workflows.
- [ ] Add tetrahedral, polygonal, curve, particle, agent, hair, groom, skeletal and USD-backed data types.
- [ ] Add robust mesh topology operations, half-edge/adjacency queries, manifold checks, non-manifold handling and repair.
- [ ] Add precision controls, large-coordinate support, stable transforms, units, normals, tangents and consistent coordinate conventions.
- [ ] Define interoperable geometry APIs for SOPs, VEX, Python, simulations, rendering and USD.

## 2. SOPs — complete geometry and procedural modelling

The target is the documented Houdini SOP surface, not just the current starter set.

### Core modelling and topology
- [ ] Audit and implement the full documented SOP catalogue with real independent behavior and complete parameter sets.
- [x] Polygon editing batch (v0.8.0): PolyExtrude (groups, inset, divisions, twist, front translate/rotate/scale), PolyBevel (segments, profile, angle limit, hard corners), PolyBridge, PolySplit (point/edge modes), PolyCut with a viewport plane gizmo, PolyCap and PolyDoctor (report attributes, fix), in `src/sop_poly.rs`.
- [x] Polygon editing (v0.9.0): PolyDraw (draw polygons on the construction plane, also an interactive viewport tool), PolyFill (logical n-gon fill or triangle fan, keep original, reverse), PolyFrame (N/tangentu/tangentv from normals or an edge, orthogonal option), PolyExpand2D (offset region with plane, walls, keep original and output group), PolyPath (walk points or edges with divisions, closed and reverse), PolyKnit (bridge curves into quads with close, flip alternate, divisions and keep curves); logical polygons kept, full parameters and tests (`src/sop_polyedit.rs`).
- [x] Three-mode remeshing (batch 17, unreleased): the **Remesh** SOP (`src/sop_remesh.rs`, `docs/REMESH.md`) adds **Voxel** mode (closed quad shell from a voxel grid, with **Adaptive** refinement of axis grid lines near high-curvature vertices above a Curvature Threshold), **Decimate** mode (quadric error metric edge collapse to a Target Count with link-condition checks, normal-flip rejection, and boundary / hard-edge preservation by locking corners and keeping boundary and feature vertices in place) and **Isotropic** mode (split / collapse / flip / smooth passes to a Target Edge Length, interior vertices projected back to the input surface, boundaries and hard edges kept). All modes transfer point attributes, UV point attributes, colours, point and primitive groups and primitive attributes from the nearest input surface point, report before and after counts in the SOP Info card and detail attributes (`remesh_info`, `remesh_mode`, `remesh_before_points/prims`, `remesh_after_points/prims`, `remesh_dropped`), and drop vertex attributes, vertex groups and edge groups. Old Remesh scenes migrate Voxel Size to Voxel mode. Tests: `sop_remesh::tests` (11) and `app::tests::remesh_modes_docs_scene_remeshes_one_torus_three_ways_and_reports_info`; scene `remesh-modes` with shots in `docs/shots/remesh-modes/`.
- [x] Four-mode remeshing with all-quad output, symmetry, curvature-adaptive density and vertex data transfer (batch 18, unreleased): the **Remesh** SOP (`src/sop_remesh.rs`, `docs/REMESH.md`) adds **Quad** mode, which runs the isotropic split / collapse / flip / smooth passes toward Target Edge Length (with optional **Adaptive Density** and **Curvature Scale** so flat areas get longer edges and curved areas keep more polygons), then pairs triangles across smooth interior edges into logical quads (scoring coplanarity, diagonal ratio and side regularity; greedy matching plus augmenting paths; unpaired triangles split into three quads), with **Hard Edge Preservation** (1 keeps hard edges at Feature Angle, 0 rounds creases). **Symmetry** on X, Y or Z remeshes the positive half of the origin plane and mirrors it to an exact mirrored point set (Voxel symmetrises the input and uses a symmetric grid). **Vertex attributes and vertex groups** now transfer from the nearest source triangle corner alongside point attributes, UVs, colours, groups and primitive data; **open boundaries and hard edges are preserved in every mode** (Voxel emits a single-layer open sheet for open input instead of a closed slab and splits normals by Feature Angle). SOP Info and detail attributes report before/after counts, `remesh_quads` and `remesh_symmetry` (`Quad · Points … · Prim … · Quads … · Symmetry X`). Old one-parameter and batch 17 scenes migrate on load. Tests: `sop_remesh::tests` (16) and `app::tests::remesh_quad_docs_scene_builds_all_quads_with_symmetry_and_a_crisp_box`; scene `remesh-quad` with shots in `docs/shots/remesh-quad/`.
- [ ] Remaining remeshing work: CAD-friendly topology and organic quad flow, field-aligned or feature-curve guided quads, per-cell (octree) adaptive voxel refinement, UV seam preservation and cutting, attribute-aware decimation and symmetry in Decimate without halving the target count.
- [x] Subdivision workflows (batch 12): the **Subdivision** SOP (`src/sop_subdiv.rs`) supports Catmull-Clark and Loop schemes, 1 to 6 iterations, Subdivided and Limit output, vertex and edge crease groups with crease weights, open borders, triangles and n-gons, with logical polygons kept. The Scene View shows the smooth surface, the cage or Smooth + Cage (`panes.rs::subdivision_cage`), and `[` / `]` refine the displayed node live while the pointer is over the Scene View, each key press one undo step. Limit surfaces use the Catmull-Clark limit mask `(n²P + 4ΣE + ΣF) / (n(n + 5))` and the Loop fixed-point mask. Tests: `sop_subdiv::tests` (17), `nodes::tests::spline_curve_edit_and_subdivision_nodes_work_end_to_end`, `app::tests::spline_pen_and_subdivision_keys_work_in_the_scene_view`. Scenes `subdivision-cage` and `subdivision-smooth` with shots in `docs/shots/subdivision-cage/` and `docs/shots/subdivision-smooth/`. Limit-surface editing, separate per-corner crease maps and attribute/group transfer through subdivision stay open.
- [x] Metaballs (batch 17): the **Metaballs** SOP (`src/metaball.rs`) recognises spheres, axis-aligned ellipsoids, axis-aligned capsules, finite plane sheets and axis-aligned boxes from its input geometry, sums four compact kernels (Wyvill 6-4-3, Blinn, Quadratic, Inverse distance) with a threshold, resolution control, radius scale, global weight and padding, and reads a signed per-primitive or per-point `weight` attribute so negative elements subtract the field and cut holes. It polygonises the whole field with marching cubes, keeps four-vertex loops as logical quads, refines vertices onto the iso-surface, welds shared crossing vertices into one closed manifold mesh and writes smooth normals and a `Cd` gradient from the field. Viewport, browser, `--render`, OBJ, glTF/GLB and `.bgeo` carry the mesh and normals; detail attributes report element, sample and quad counts; `docs/METABALLS.md`; scene `metaballs` with shots in `docs/shots/metaballs/`; tests in `metaball::tests` (eight) and the `metaballs` docs scene test. Other implicit-surface meshing, rotated ellipsoids/capsules/boxes, arbitrary input meshes, all-quad remeshing and attribute or UV transfer stay open.
- [ ] Complete the remaining implicit-surface and conversion workflows: general implicit primitives, adaptive resolution, attribute and UV transfer, and motion or blend-shape deformation of field elements.
- [ ] Complete Boolean operations, robust intersections, holes, self-intersections, open meshes and attribute/group preservation.
- [ ] Add CAD-style modelling support, curves-on-surface, fillets, bevels, shells, thickness and precision construction tools.
- [ ] Complete procedural primitives, generators, copying, instancing, packing, stamping and attribute-driven variation.

### Curves and surfaces
- [x] Curve toolset (batch 12): one **Curve Edit** SOP (`src/sop_curve_tools.rs`) with 14 operations: Draw, Edit, Append, Extend, Close, Join, Reverse, Resample, Smooth, Refine, Carve, Trim, Project and Convert to Polygons, each with its parameters (Points, Closed, Segments, First, Last, Iterations, Strength, Tolerance, Length, Axis, Plane); open and closed curves are handled per operation, point, primitive and detail attributes and groups are kept where the elements survive, and every edit records one undo step. The viewport **Curve** tool edits spline networks (place, drag, Shift-click remove) and **Spline Pen** draws pen curves. Fillet stays open. Tests: `sop_curve_tools::tests` (15), `nodes::tests::spline_curve_edit_and_subdivision_nodes_work_end_to_end`, `app::tests::spline_pen_and_subdivision_keys_work_in_the_scene_view`. Scene `curve-tools` with shots in `docs/shots/curve-tools/`.
- [ ] Full NURBS/Bezier surface workflows: loft, sweep, revolve, skin, birail, boundary, stitch, trim, detach, extend and tessellate.
- [x] NURBS and Bezier curves and surfaces (batch 17): `src/nurbs.rs` adds real Cox–de Boor rational NURBS basis functions and derivatives, clamped and periodic closed knot vectors, rational weights, degrees 1 to 3, de Casteljau Bezier curves and patches, analytic tangents and normals (`(∂S/∂v × ∂S/∂u)`), and a chord-tolerance adaptive quad tessellator. Seven SOPs: **NURBS Curve**, **NURBS Surface**, **Bezier Curve**, **Bezier Patch**, **Convert Surface** (NURBS, Bezier or Polygon), **Surface of Revolution** (exact rational quadratic arcs with tangent-intersection control points and double interior knots) and **Skin Loft** (arc-length row resampling, optional closed sections). The viewport, browser view, `--render`, glTF/GLB, OBJ and `.bgeo` carry the tessellated quads with analytic normals; `SurfacePrim` (control net, weights, knots, degrees, closed flags, tolerance) round-trips in scene JSON and through Transform and Merge. Tests: `nurbs::tests` (11), `app::tests::{nurbs_surfaces_docs_scene_builds_nurbs_and_bezier_surfaces, nurbs_sops_cook_real_geometry_and_report_bad_input, obj_gltf_and_bgeo_exports_carry_surface_normals_and_quads}`. Scene `nurbs-surfaces` with shots in `docs/shots/nurbs-surfaces/`; `docs/NURBS.md`. Trims, curve-on-surface, birail, boundary, stitch, detach, extend, fillet and a knot editing UI stay open; closed Bezier to NURBS conversion closes with a repeated seam and C0 continuity there.
- [x] Spline patch modelling (batch 12, from issue #46): **Spline Primitives** (Square, Circle, Triangle, Pentagon, Grid 3 x 3, Star, Line), **Spline Network** (control points with `spline` curve prims through them) and **Spline Patches** (`src/sop_spline.rs`). The viewport **Spline Pen** tool places lone points and draws pen curves through placed or new points as editable control points; the **Curve** tool drags, adds and removes controls, and each edit is one undo step. **Spline Patches** fills every closed 3, 4 or 5-sided loop with a live preview patch (`Divisions` 1 to 12) that follows the curves, and Freeze turns patches into logical polygon surfaces and splines into polyline edges; frozen patches are real n-gons in the Geometry Spreadsheet. Desktop and browser. Tests: `sop_spline::tests` (15), `nodes::tests::spline_curve_edit_and_subdivision_nodes_work_end_to_end`, `app::tests::{batch_12_docs_scenes_evaluate, spline_pen_and_subdivision_keys_work_in_the_scene_view}`. Scenes `spline-draw`, `spline-preview` and `spline-frozen` with shots in `docs/shots/spline-*/`. Fills with more than 5 sides and NURBS patches stay open.
- [x] Curve and surface queries (batch 18, unreleased): the **Curve/Surface Query** SOP (`src/curve_query.rs`, `docs/CURVE-QUERY.md`, new `CurveSurfaceQuery` node kind) has eight modes. **Closest Point** finds the closest point on a curve or analytic/polygon surface from a Position or from points of a second input and writes `closest`, `query`, `dist`, `u`, `v` and `curve`. **Curve/Curve Intersect** and **Curve/Surface Intersect** output points with parameters (`u`/`v` for two curves, `curveu`/`u`/`v` for curve and surface), `hit` and `off` flags, pattern-search refined crossings and tangencies, clean parallel and no-hit cases, and intersections on one-segment extended open ends flagged `off = 1`. **Arc Length** writes real `arclength` and `curve_length` attributes and totals; **Carve by Length** cuts curves between real arc-length distances. **Frames** writes double-reflection rotation-minimising `tangent`, `normal` and `up` vectors seeded from an Up vector with a Twist control, so frames never flip. **Curvature** writes curve curvature (analytic derivative or Menger) and surface mean/Gaussian curvature (analytic fundamental forms or cotangent Laplace-Beltrami and angle defect) and works with **Attribute Visualise**. **Evaluate** evaluates NURBS and Bezier curves and surfaces at U/V parameters or UV query points, clamping and flagging off-range parameters. Tests: `curve_query::tests` (eleven) and `app::tests::curve_query_docs_scene_intersects_colours_curvature_and_evaluates_uv`; scene `curve-query` with shots in `docs/shots/curve-query/`. Limits: intersection tolerance is relative to the bounding diagonal, off hits only come from extending the first and last segment of open curves by one segment length, analytic surface intersections report UV from a fine tessellation, polygon-mesh curvature is a discrete estimate, and Evaluate needs NURBS/Bezier primitives.
- [ ] Curve animation and morphing with stable topology, tangent interpolation and profile blending.

### Attributes, groups and procedural logic
- [x] Attribute operations batch (v0.8.0): Attribute Create, Adjust, Copy, Transfer (nearest point, nearest surface, by distance with falloff), Promote between classes, Blur, Noise and Visualise (viewport colour plus legend), keeping dictionary, string-array and numeric array types through every node (`src/sop_attr.rs`).
- [x] Attribute Delete, Rename, Swap, Combine and Remap batch (v0.8.1): wildcard, rename-mode, swap-pair, combine-op and regex remap panels, exposed in the viewport, CLI, hython and browser (`src/attr_ops.rs`).
- [x] Attribute composite, fade, transfer by UV/parameter, frame offset and type conversion (batch 18, unreleased): **Attribute Composite** (`src/sop_attr3.rs`) combines **Attribute A** of input 1 with **Attribute B** of input 2 by **Add, Subtract, Multiply, Max, Min, Average, Replace, Missing Only** (plus **Compose XYZ** for old three-scalar scenes) on **Point, Primitive, Detail and Vertex** classes, with **Default A / Default B** missing-attribute defaults and a warning whenever a default is used; **Attribute Fade** blends float, int or vector attributes toward a **Constant** (or Constant vector) or a **Second Attribute** with an **Along Axis** or **From Point** distance falloff, **Start / End** distances and an editable **Ramp**, on every class; **Attribute Transfer** gains real **By UV** and **By Parameter** modes that barycentric-interpolate inside the source polygons (the UV point attribute or `u`/`v` parameter attributes written by the NURBS and Bezier tessellator), and **Attribute Transfer by UV** is now a real interpolating transfer with class, target-name and source-UV options; **Attribute Frame Offset** (new SOP) cooks its input at `current + Offset`, clamps to **Start..End** and copies the chosen attribute (or every attribute of the class) from that frame with `frame_offset_source`, `frame_offset_current`, `frame_offset_offset` and `frame_offset_clamped` readbacks; **Attribute Cast** warns through `cook::warnings_for` and an amber card in the Parameters pane for arrays to scalars, vectors to floats, strings to numbers and other lossy or invalid conversions instead of writing zero silently. Old Attribute Fade, Attribute Composite and Attribute Transfer scenes migrate on load. Tests: `sop_attr3::tests` (10), `sop_attr::tests`, `sop_data::tests::attribute_cast_warns_for_lossy_conversions_instead_of_silent_zero`, `cook::tests::a_warning_belongs_to_one_node_and_clears_on_the_next_cook`, `graph::flow_tests::{attribute_composite_fade_and_frame_offset_cook_through_the_graph, old_attribute_fade_and_composite_scenes_migrate_to_the_new_layout}` and `app::history_tests::attribute_tools_docs_scene_combines_fades_transfers_and_offsets_attributes`; docs `docs/ATTRIBUTES.md`; scene `attribute-tools` with shots in `docs/shots/attribute-tools/`. Composite and Fade cover float, int and vector columns; strings, dictionaries and arrays stay unchanged with a warning, the UV/parameter lookup is linear in the source triangle count, and the frame offset copies columns rather than groups.
- [x] Attribute expressions and data depth (v0.10.0): Attribute Expression runs one VEX snippet per point, primitive, vertex or detail with `chramp(t)` sampling an editable, visible Ramp parameter in the Parameters pane (`src/sop_data.rs`, `src/nodes.rs::ramp_editor`); string, dictionary, float array, vector array and string array columns are written by VEX and shown as typed columns (`str`, `dict`, `f32[]`, `vec3[]`, `str[]`) in the Geometry Spreadsheet; Attribute Create stores a Description in `Attributes::meta`, shown on the column hover and in Detail view; Attribute Cast converts between Float, Vector, Integer, String, Dictionary, Array, Vector Array and String Array on every class; parameter expressions replace the control with an inline expression field that re-evaluates on every cook (`nodes::params_ui_expr`). Tests: `sop_data::tests` (five), `graph::flow_tests::{attributes_cast_groups_and_ramps_cook_through_the_graph, parameter_expressions_reevaluate_on_every_cook}`. Docs `docs/ATTRIBUTES.md`; scene `data-depth` with shots in `docs/shots/data-depth/`.
- [x] Group tools batch (v0.9.0): Group Create, Group Combine (union, intersection, difference), Group Expand, Group Shrink, Group Promote, Group Transfer and Group Delete on point, vertex, edge and primitive groups, with a Class choice on expand/shrink and a From/To Class choice on promote; Group Transfer is class-aware nearest-sample transfer; Group visualisation overlays all four group classes in the Scene View from a scene toolbar toggle with a group legend card; tests for every tool and all four classes in `src/sop_groups.rs` and `viewport::tests`, docs scene `groups` with shots in `docs/shots/groups/`.
- [x] Group expressions and visualisation (v0.10.0): Group Expression builds point, primitive, vertex and edge groups from a VEX condition with Merge and Invert (`src/sop_data.rs`, `src/vex` group runs); groups share one colour per group across the Scene View overlay and legend (v0.9.0) and the Geometry Spreadsheet, where every group column shows a colour dot, name and member count and each member row carries the dot (Points, Vertices, Edges, Primitives). Tests: `sop_data::tests::group_expression_builds_point_prim_vertex_and_edge_groups`, `viewport::tests::group_visualisation_paints_all_four_group_classes`, `graph::flow_tests::attributes_cast_groups_and_ramps_cook_through_the_graph`. Scene `group-expr` with shots in `docs/shots/group-expr/`. Ordered selections and full pattern syntax stay open.
- [x] Loop and block workflows (v0.10.0): For-Each over Points, Primitives, Connected Pieces, Iterations and Feedback, with a Group mask, Start, Iterations, Merge Results and Piece Attribute (`src/loops.rs`, `Graph::evaluate_foreach`); Block Begin / Block End pair inside subnets for For-Each, Feedback and Compile blocks with Gather (Merge Results, Feedback Loop, Keep Last) and a Metadata prefix so nested blocks keep each level's counters apart; Compile blocks evaluate the child order once and mark results `compiled`; loops are deterministic, run in batches in the app (`incremental_loops`, budget 8), show `<title> · done/total` in the status bar with a Cancel button, and `loops::cancel` stops early. Tests: `loops::tests` (four), `graph::flow_tests::{foreach_modes_metadata_piece_attribute_and_missing_input, blocks_in_a_subnet_run_for_each_feedback_and_compile_with_metadata, nested_blocks_keep_each_levels_metadata_apart, incremental_loops_report_progress_resume_and_cancel}`. Docs `docs/LOOPS.md`; scene `loops` with shots in `docs/shots/loops/`.
- [x] Data flow nodes (v0.10.0): Switch (Index or frame/spare Expression, with a clear message for a missing input), Blend (Mix, per-point Attribute weight on input B, Blend Normals, equal-point-count check), Merge, Null, File (real load with `File: ...` errors), Time Shift (Offset or Set Frame, Clamp to Start..End), Cache (memory frames that survive scrubbing plus desktop disk frames via `cache::file_cache`/`read_cached`, Read and Write / Write Only / Read Only modes, clear miss messages and a browser message for disk storage) and Object Merge (titles, `*` wildcards, `/obj/...` and `sub/node` paths, Use Input, As Is / Offset transform, self-reference and cycle errors) (`src/graph.rs`, `src/cache.rs`, `src/cook.rs`). Tests: `graph::flow_tests::{time_shift_cooks_upstream_at_another_frame_and_clamps, cache_keeps_memory_frames_and_read_only_misses_report, object_merge_references_titles_wildcards_nested_paths_and_reports_errors, switch_expression_selects_by_frame_and_reports_missing_inputs, merge_null_file_and_blend_report_missing_inputs_clearly}`, `sop_flow::tests`. Docs `docs/LOOPS.md`; scene `data-flow` with shots in `docs/shots/data-flow/`.
- [x] Node recipes and help (v0.10.0): `src/help.rs` holds operator and per-parameter help for every node kind; the Parameters pane shows hover help for every row, an Operator Help card with the node version and a searchable parameter list, and a red cook-error card; **Help → Help Browser…** searches operator and parameter help and can select a matching node; the Presets list applies built-in presets and saves or deletes scene presets; **Network options → Recipes** applies eight built-in recipes and one-step result, saves the selection as a recipe and deletes saved recipes (`src/recipes.rs`); `Node.version` is stored and saved, shown in the help card, and old scenes migrate in `Graph::migrate_scene_params`. The guard test fails when a node or parameter lacks help: `help::tests::every_node_kind_and_parameter_has_help` and `the_guard_fails_when_help_is_missing_or_only_repeats_the_label`. Tests: `help::tests` (five), `recipes::tests` (three), `graph::flow_tests::node_versions_migrate_old_scene_parameters_and_round_trip`. Docs `docs/HELP.md`; scene `help-recipes` with shots in `docs/shots/help-recipes/`.

### UVs, textures and surfaces
- [x] UV toolset batch (v0.8.0): UV Project (planar, cylindrical, spherical, camera), Unwrap (LSCM with angle fallback), Flatten, Relax, Smooth, Stitch, Transfer, Auto Seam and Layout (shelf packing and padding), with seams kept in the persistent `seams` edge group (`src/sop_uv.rs`).
- [x] UV View mode: island fills, seam edges and a per-island distortion heat map with a legend, plus the Shaded / Islands / Distortion view switch (`src/panes.rs`).
- [x] UV batch (v0.8.1): Box projection and seam control (seam angle, seam group, seam cutoff), geodesic sphere unwrap (2:1 pole-to-pole strip), even texel-density packer, selectable UV View with UDIM tile grid, UV Noise (Perlin/Worley, amplitude, frequency, axis mask), UDIM Tiles (1001+, per-tile glTF texture sets), UV Bake (scene material to 256-4096 PNG with padding, progress line and Scene View overlay) (`src/sop_uv.rs`, `src/uv_bake.rs`, `src/geometry_types.rs`, `docs/UV.md`).
- [x] UV edit batch (v0.9.0): multiple UV sets (`uv`, `uv2` and more) listed and switchable in the UV View and picked by UV nodes, UDIM Tiles up to 10 x 10 (tile 1100), Texture Border (border quads with width, segments and group selection), per-face Material Assign (`shop_materialpath`, `texture` and `uvset` attributes; glTF exporter splits primitives and adds textures/materials per assigned texture) (`src/sop_uv.rs`, `src/panes.rs`, `src/geometry_types.rs`, `docs/UV.md`).
- [x] Base-colour texture baking with padding, per-tile PNG export and glTF references (`UvBake`).
- [x] Normal, ambient occlusion and curvature bakes (v0.9.0): UV Bake Map menu bakes Base Colour, tangent-space Normal, Ambient Occlusion (ray-cast hemisphere) or Curvature (Laplacian) with Samples, Distance and Strength; PNG export and glTF tiles work for every map (`src/uv_bake.rs`).
- [ ] Add cage-based and position bakes.
- [ ] Complete surface attribute workflows for normals, tangents, curvature, thickness, rest positions and shading groups.

### Terrain and world building
- [ ] Complete heightfield layer model, masks, erosion, sediment, flow, deposition, remapping and compositing.
- [x] Heightfield sculpt layers and masks (v0.11.0): the Heightfield SOP holds a Base layer plus named layers with opacity, Add / Multiply / Max / Mix blends and painted mask layers (`src/sculpt.rs`), cooked as a real grid with a `height` attribute that flows into erosion, noise and remap nodes.
- [x] Interactive heightfield sculpt brushes (v0.11.0): Draw, Smooth, Flatten, Erase, Terrace, Noise and Mask brushes with radius, strength, falloff and X / Z / XZ symmetry, painted with the Scene View Sculpt tool with brush cursor feedback, a layers window and one undo step per stroke.
- [ ] Add terrain tile streaming, LOD, erosion at scale, river networks, roads, paths, sediment and biome tools.
- [ ] Add procedural vegetation, scattering, instancing, environment dressing, art-directed distribution and collision-aware placement.
- [ ] Add Houdini 22-style world-building and layout workflows, including USD-native and SOP-native variants.

### Advanced SOP data and effects
- [ ] Complete dense and sparse volume SOPs, VDB conversion, filtering, morphology, segmentation, advection and volume deformation.
- [x] Point clouds and spatial queries (v0.14.0): a first-class **PointCloud** payload (positions, `Cd`, `N`, `pscale`/`psize` and any named attribute columns, no topology, up to 1,000,000 points) with `.ply` (ascii and binary read/write) and `.pcf` (documented Stream format) file I/O, **Point Cloud**, **Point Cloud Scatter**, **Point Cloud Filter**, **Point Cloud Merge**, **Point Cloud to Points** and **Attribute from Point Cloud** SOPs (nearest and falloff-weighted proximity transfer), a k-d tree spatial query API (nearest, K nearest, radius, neighbour count, average position in a radius) exposed in VEX (`pcfind`, `nearpoints`, `pcfind_radius`, `pcopen`, `pcnumfound`, `pcimport`, `pcclose`), Python/HOM (`Geometry.nearestPoint`, `nearestPoints`, `pointsInRadius`, `neighbourCount`, `averagePosition`) and the Attribute from Point Cloud SOP, coloured sized point drawing in the desktop and browser Scene View and the headless renderer, `stream export --ply/--pcf`, MCP `stream_export`, `docs/POINTCLOUD.md`, and the `point-cloud` docs scene with desktop and browser shots (`src/pointcloud.rs`, `src/vex/pointcloud.rs`, `src/hou.py`, `src/python.rs`, `src/viewport.rs`; tests in `pointcloud::tests`, `python::tests::hom_point_cloud_queries_find_points`, `viewport::tests::point_cloud_payload_builds_coloured_sized_glyph_mesh` and the `point-cloud` docs scene tests).
- [ ] Add surfel workflows, point rasterisation and point-based reconstruction beyond the point-cloud SOPs.
- [ ] Complete packed geometry and instance SOPs, packed fragment workflows and prototype editing.
- [ ] Add Gaussian splat creation, import, editing, animation, relighting, simulation, rendering and compositing.
- [x] Hair and fur grooming (v0.14.0): **Hair Grow** grows guide curves with per-point `width`, `rootuv`, `guide` and `hair` attributes from a surface with Density, Length, Length variance, Lift, Droop, Width, Tip width and Seed (or one guide per point cloud point); **Hair Comb** bends guides toward a Direction with a root-to-tip Falloff while keeping segment lengths; **Hair Brush** pushes, pulls or smooths inside a sphere; **Hair Clump** pulls tips toward farthest-point clump centres with Strength, Falloff and Shape; **Hair Frizz** adds seeded Perlin noise along each guide; **Hair Width** sets root and tip width; **Hair Interpolation** adds strands up to Hair count from the root UV with inverse-distance guide blending; every node takes a mask attribute and point group. **Hair Cache** writes and reads a `.groom` cache (magic `STRGROM1`, version, point arrays, attribute tables, groups, detail attributes, FNV-1a checksum) that reloads guides and strands with the scene on desktop and stays in memory in the browser. The desktop viewport, the browser view, the material preview and the headless renderer draw hair as thin ribbons shaded through the Fur CVEX path (`src/groom.rs`, `docs/GROOM.md`, tests in `groom::tests` and the `hair-groom` docs scene tests).
- [x] Hair grooming completion (batch 18, unreleased): **Hair Grow** adds Clump and Clumps so fresh guides grow already gathered into tufts, plus a Curve ID offset for merged grooms; **Hair Comb** adds Move and Rotate modes beside Bend with Direction, Distance, Angle, Falloff, mask and group; **Hair Noise** adds seeded world-space 3D Perlin displacement with Amplitude, Frequency, Strength, Falloff, Seed, mask and group; **Hair Interpolation** adds Strand density, Width scale and explicit Width and Tip width (plus Curve ID offset); **Hair Skin** takes hair, a Capture and a posed skeleton and deforms every guide with linear blend skinning from root-nearest capture weights so groomed fur follows a posed mesh, with Blend, Group, Mask and Skin samples; **Hair Cache** adds Per frame storage (`<base>.<frame>.groom`, four-digit frame, Frame -1 = scene frame or explicit), desktop disk files and compressed browser `localStorage` blobs, and a clear miss message naming the frame and path; every groom node keeps its mask attribute and point group. Docs scene `fur-groom` shows four panels (base, after comb, after brush, final clumped/frizzed/noised/interpolated/skinned groom) with shots in `docs/shots/fur-groom/`; tests in `groom::tests` (22), `app::history_tests::{hair_groom_docs_scene_grooms_interpolates_and_renders_shaded_strands, fur_groom_docs_scene_shows_clumps_brush_changes_and_skinned_fur}` and the help guard; `docs/GROOM.md`.
- [ ] Add hair dynamics simulation, guide collision and secondary motion on top of the skinned grooms.
- [ ] Complete KineFX SOPs and APEX geometry integration.
- [ ] Add all remaining documented SOP families and variants discovered in the maintained audit.

## 3. Object level, scene graph and viewport

- [ ] Complete OBJ/object network behavior: parenting, hierarchy, transforms, pivots, constraints, display/render flags, object merges and instancing.
- [ ] Add object types and workflows for geometry, cameras, lights, bones, agents, volumes, effects and USD references.
- [ ] Complete transform spaces, handles, construction planes, snapping, alignment, pivot editing and transform orientation.
- [ ] Add full viewport states and interactive tools, including custom viewer states and tool handles.
- [ ] Complete selection, component editing, soft selection, lasso, brush, selection masks, groups and reusable selection sets.
- [ ] Add robust viewport shading modes, material preview, texture display, volumes, hair, particles, splats and USD Hydra-style viewing.
- [ ] Add viewport render, progressive feedback, overlays, guides, annotations, measurement and visualisation controls.
- [ ] Complete camera tools, physical camera controls, lens effects, depth of field, motion blur preview and camera rigs.
- [x] Sharp Scene View live preview (batch 12): the live CPU preview overlay renders at the pane's physical pixel size (`panes::preview_render_size`, width capped at 2048, aspect kept) at 100 %, 125 % and 150 % display scaling on desktop instead of a fixed 240 px wide buffer, uses a half-size draft while the camera moves (`preview_draft_size`, 240 to 512 px) and the full size 0.18 s after it settles; the browser build keeps the canvas backing store at CSS size x `devicePixelRatio` (`web.rs::keep_canvas_sharp`), so the page stays sharp at browser zoom; wgpu draws `display_curves()` (spline and other curve prims) in the Scene View and the CPU still renderer draws them as ribbons. Tests: `panes::tests::{preview_render_size_matches_the_pane_physical_pixels, preview_render_size_caps_huge_panes_and_survives_bad_input, preview_draft_stays_between_240_and_512_pixels_while_moving}`. Shots: `docs/shots/viewport-hidpi/` (before and after at 1440x900 and 1280x800, browser at 100 %, 125 % and 150 % zoom) and `docs/shots/uv-bake/`.
- [ ] Add viewport performance controls: LOD, display budgets, proxy geometry, background cooking and memory reporting.

## 4. VEX, VOPs and procedural programming

### VEX language and runtime
- Struct methods (v0.9.0) are done inside the struct section above; full VEX language compatibility (types, arrays, structs, dictionaries, strings, matrices, functions, overloads, scopes, control flow and error behavior) stays open.
- [ ] Complete VEX language compatibility: types, arrays, structs, dictionaries, strings, matrices, functions, overloads, scopes, control flow and error behavior.
- [ ] Implement the full relevant VEX standard library, including math, geometry, topology, noise, volumes, strings, arrays, dictionaries, matrices, sampling and shading functions.
- [ ] Complete geometry queries and mutation APIs with matching ownership, return values, reference arguments and failure semantics.
- [ ] Support all relevant run-over modes and contexts: points, vertices, primitives, detail, numbers, volumes, particles, channels, shading and CVEX.
- [ ] Complete random/noise functions and deterministic seeding behavior.
- [ ] Add compiler diagnostics, source locations, warnings, debugging, profiling, optimisation and bytecode/runtime parity tests.
- [ ] Add multithreaded execution, SIMD/vectorisation where useful, safe parallel writes and predictable determinism.
- [x] VEX gap batch (v0.9.0): struct methods with field and `this` read/write, parameters, return values and shared interpreter/bytecode VM dispatch; volume bindings over dense volume voxels in DOP VEX Volumes runs and POP VEX source/collision volume bindings, with writes back to volume grids and new field creation; `hou.vex()` and `Geometry.vex()` call VEX from Python/HOM and return a cooked Geometry; parity tests in `src/vex/tests.rs`, `src/dop.rs`, `src/pop.rs` and `src/python.rs`.
- [ ] Expand VEX use consistently across SOP, POP, DOP, CHOP, COP, CVEX and shader workflows.

### VOP networks
- [ ] Complete general VOP graph editing, node types, signatures, type conversion, subnet interfaces, parameter promotion and graph inspection.
- [ ] Add VOP nodes for the complete relevant VEX function surface.
- [ ] Add shader VOPs, material VOPs, lighting VOPs, displacement, volume and utility nodes.
- [ ] Add VOP graph compilation, generated-code inspection, error localisation and parity with direct VEX snippets.
- [ ] Add reusable VOP subnet assets, galleries and versioning.

### Python, HOM and HScript
- [ ] Expand the HOM-compatible API across nodes, networks, geometry, attributes, groups, parameters, keyframes, animation, viewers, panes, assets, USD, rendering and PDG.
- [ ] Add Python-defined node types, parameter templates, callbacks, event handlers, state registration and custom tools.
- [ ] Add Python viewer states and interactive viewport handles.
- [ ] Complete Python SOP, Python expressions, Python panels, startup scripts, shelf tools and package loading.
- [ ] Add robust Python debugging, console, script editor, traceback navigation, profiling and documentation.
- [ ] Expand HScript command and expression compatibility, including textport workflows and documented commands.
- [ ] Add compatibility tests and clear reports for unsupported Houdini API calls.
- [ ] Keep Stream's scene format distinct and documented; do not claim native .hip compatibility unless it is genuinely implemented.

## 5. DOPs, POPs and simulation framework

- [ ] Provide a real DOP network context with objects, data, relationships, solver nodes, microsolvers, merge/modify behavior and network-level controls.
- [ ] Provide a complete POP network context with the documented particle operators, forces, sources, collisions, attributes, groups, instancing and render properties.
- [ ] Build a shared simulation framework for substeps, constraints, fields, collision geometry, time stepping, caching, retiming, checkpointing and deterministic resume.
- [ ] Support CPU and GPU solver backends, with documented feature parity and fallback behavior.
- [ ] Add simulation visualisation, guides, diagnostics, solver profiling, cache inspection and interactive playback.

### Rigid bodies and destruction
- [ ] Complete RBD objects, packed pieces, constraints, glue, pin, hinge, slider, spring, cone twist, soft constraints and constraint breaking.
- [ ] Add robust collision detection, continuous collision detection, friction, restitution, sleeping, substeps and high-speed stability.
- [x] Voronoi fracture and repair (v0.11.0): Fracture builds cells from scattered seed points with count, seed, jitter, clustering, impact point bias and cut-plane restriction, an interior `shop_materialpath`, open and degenerate cell repair, and one merged mesh or packed fragments with `name`, `piece`, `centroid`, `volume` and `pivot` (`src/sop_fracture.rs`).
- [x] Fracture glue constraints (v0.11.0): Fracture Configure writes Glue constraints with a breaking force for the pieces so the Constraint Network and RBD Solve use them from input 2.
- [x] Fracture convex hull and mesh collision, source colour and glue display (v0.12.0): pieces keep the source material and colour, RBD Solve has Piece collision (Convex hull with incremental 3D hulls and GJK/EPA contacts, or Mesh with probe points against triangles) and Show glue draws octahedron beads sized by remaining bond strength; a deterministic per-bond strength variation breaks weak bonds first and the glue readbacks are written back (`src/sop_fracture.rs`, `src/rigid.rs`; tests in `rigid::tests`, `sop_fracture::tests` and the `fracture` docs scene test).
- [ ] Complete fracture workflows: boolean and material-based fracture, procedural fracture, clusters and further repair cases.
- [ ] Add deforming/animated colliders, packed fragments, active/passive objects and proxy workflows.
- [ ] Add production behavior, caching, retiming and large-scale simulations.

### Vellum, cloth, grains and soft bodies
- [ ] Complete Vellum cloth: stretch, bend, shear, stitch, attach, pin, plasticity, tearing, self-collision and friction.
- [x] Vellum stitch, tearing, plasticity and self-collision (v0.11.0): the Vellum SOP sews two edge groups with strength and search distance, tears links and stitches at a threshold and writes `broken` and the `tear` group back, grows rest lengths that persist across frames with stiffness falloff, and resolves self-collision through a spatial hash broad phase with thickness and skip distance; exposed on the node, in the CLI and in MCP (`src/sim.rs`).
- [x] Vellum substeps (v0.11.0): Substeps run several constraint iterations per frame so hanging cloth stays stiff, with per-link rest length, stiffness and broken state.
- [x] Vellum rest pose and stitch strength (v0.12.0): the solver adds no hidden wind, cloth starts in its rest pose at the seams, normals are recomputed after the solve, stitches hold the hanging panel under gravity and cloth links are stronger than stitches under tearing (`src/sim.rs`; test `vellum_starts_in_its_rest_pose_keeps_correct_normals_and_stitches_hold_under_gravity` and the `vellum-cloth` docs scene test).
- [ ] Add hair, fur, strings, wires, balloons, soft bodies, grains and fluid-like Vellum constraints.
- [ ] Add constraint painting, constraint geometry, post-solve constraints, collision layers and per-constraint attributes.
- [ ] Add stable high-resolution solving, pressure and cache workflows beyond substeps.

### Fluids, Pyro, volumes and oceans
- [x] FLIP/PIC fluid solver, narrow-band surface and cache playback (v0.12.0): the FLIP node solves a staggered MAC grid with Particle separation, Grid resolution, Viscosity, Surface tension, Substeps, Reseeding, Vorticity confinement and FLIP ratio controls, writes velocity, whitewater and age attributes, caches frames as `.bgeo.sc` with write, read and resume, and FLIP Source and FLIP Surface (narrow band, foam, spray, bubbles) complete the graph; exposed as `stream flip` and MCP `stream_flip_sim` (`src/flip.rs`, `docs/FLUIDS.md`, tests in `flip::tests` and the `flip-fluid` docs scene test).
- [x] Sparse Pyro solver, Volume Visualize and volume render (v0.12.0): Pyro solves density, temperature and fuel in sparse 8 x 8 x 8 blocks with Buoyancy, Dissipation, Cooling, Turbulence, Turbulence frequency, Fuel, Burn temperature, Burn rate, Divergence iterations, Wind and a sphere or geometry SDF source; Volume Visualize selects the field and display, the headless renderer ray-marches the volume and the viewport draws a coloured voxel proxy with a volume badge; exposed as `stream pyro` and MCP `stream_pyro_sim` (`src/pyro.rs`, `src/render.rs`, `docs/PYRO.md`, tests in `pyro::tests`, `render::tests` and the `pyro-fire` docs scene test).
- [ ] Complete FLIP fluids: sourcing, reseeding, viscosity, surface tension, narrow band, boundaries, colliders, whitewater, foam, spray and meshing.
- [ ] Add APIC/FLIP variants, particle-grid transfers, adaptive grids and production-scale fluid controls.
- [ ] Complete Pyro: sparse volumes, density, temperature, fuel, combustion, flames, pressure, divergence, turbulence, shredding, disturbance, dissipation and microsolvers.
- [ ] Add smoke/fire/explosion sourcing, shaping, resizing, guiding, retiming, caching and rendering.
- [ ] Add gas microsolver families, field operations, advection, confinement, turbulence, sourcing and custom VEX microsolvers.
- [x] Ocean spectrum and FLIP-driven ocean surface (v0.13.0): the **Ocean Spectrum** SOP evaluates a directional wind-sea spectrum with Wind speed, Wind direction, Wave scale, Choppiness, Seed, Resolution, Foam threshold, Gravity and Directional spread plus Calm, Swell and Storm presets, and writes one geometry point per wave component with its amplitude, wavelength, direction, frequency, phase and steepness. The **Ocean Surface** SOP fills a FLIP tank from that spectrum, gives the particles the spectrum's surface elevation, Gerstner choppiness and orbital velocity, drives the free surface with the spectrum's wave pressure and wind drag through `flip::ocean_step_frame`, meshes the simulated free-surface particles and writes a per-vertex `foam` mask where the surface folds (particle crowding and crest steepness above the spectrum's Foam threshold). Both run in the viewport (with an Ocean HUD badge), the headless renderer and the browser build; exposed as `stream ocean` and MCP `stream_ocean_sim` (`src/ocean.rs`, `src/flip.rs`, `docs/OCEAN.md`, tests in `ocean::tests`, `tests/ocean_cli.rs` and the `ocean-waves` docs scene test).
- [x] Ocean absorbing walls and incremental resume (v0.14.0): Ocean Surface adds an Absorbing layer along the four vertical walls (quadratic velocity damping in a band, full speed at the inner edge to 0.2 at the wall, `ocean_sponge` detail) so waves are absorbed instead of reflecting, and an in-memory per-thread resume cache so a later frame of the same tank steps only the frames in between (`ocean_stepped`, `ocean_resumed`); an earlier frame or a changed control restarts from Start frame; tests in `src/ocean.rs` and `docs/OCEAN.md`.
- [ ] Add ocean tools, flat tanks, shallow water, whitecap spray and ocean-driven objects.
- [x] Sparse VDB volumes (OpenVDB) (v0.14.0): the **VDB from Polygons** SOP builds a sparse float grid from a mesh or point cloud as a narrow-band **Level Set** (signed distance, negative inside, inactive interior tiles) or a **Fog Volume** (density with a linear falloff), with Grid name, Voxel size, Band voxels, Falloff and Point radius; **VDB Combine** does Union, Intersection, Difference, Sum and Max on two grids; **VDB Smooth** filters the active band; **VDB Resample** rebuilds at a new voxel size; **VDB Activate** flood-fills the interior of a level set or activates a world-space box; **Convert VDB** meshes a grid at an iso value with watertight marching tetrahedra or builds a grid from polygons. Grids are stored sparsely as 8x8x8 leaves and 8/128/4096-voxel tiles with active masks, background values and transforms in `src/vdb.rs`; `src/vdb_io.rs` reads and writes real `.vdb` files (OpenVDB file format 224, 5_4_3 tree, metadata, AffineMap, uncompressed write; none/zlib/active-mask/Blosc and dual/transform variants on read), wired to the **File** SOP and **File > Export VDB...**. The viewport, browser view and still renderer draw the iso-surface plus three coloured slice planes; VEX `volumesample` and `volumegradient` read VDB grids; docs scene `vdb-volume` with shots in `docs/shots/vdb-volume/`; tests in `vdb::tests`, `vdb_io::tests` and the `vdb-volume` docs scene test; documented in `docs/VDB.md`.
- [ ] Add ripple, wave, SDF and other documented fluid solver families.

### Other simulation systems
- [x] MPM soft bodies and tetrahedral FEM (v0.13.0): the **MPM** SOP is a material point method for Snow, Sand and Mud with hardening, Drucker-Prager friction and cohesive viscous plasticity, friction, cohesion, Young's modulus, Poisson ratio, groups, Substeps and a CFL control; the **FEM** SOP is a tetrahedral finite element solver with corotated elasticity, plastic yield, material presets (Jelly, Rubber, Soft), Young's modulus, Poisson ratio, density, damping, plasticity, friction, pin groups, Substeps and a CFL control. Both read static colliders from input 2 like RBD Solve, write per-point velocity, stress, plastic strain and readback detail attributes, and show in the viewport, the headless renderer and the browser; exposed as `stream mpm` / `stream fem` and MCP `stream_mpm_sim` / `stream_fem_sim` (`src/softbody.rs`, `docs/SOFTBODY.md`, tests in `softbody::tests` and the `mpm-softbody`/`fem-softbody` docs scene tests).
- [x] MPM real shapes (v0.14.0): the MPM SOP outputs one rest cube per particle transported and deformed by the particle deformation gradient F (24 points and 12 triangles, corners `centre + F * corner * spacing / 2`, face normals by the inverse transpose of F), so stretch, squash, shear and rotation show as real block shapes instead of octahedron proxies; tests in `src/softbody.rs` and `docs/SOFTBODY.md`.
- [ ] Complete MPM materials and solvers: soil, concrete, metal, rubber, jello, water and honey, material mixing, containers and GPU paths.
- [ ] Complete FEM: fracture, attachments, targets, fusing and self-collision beyond the pin group and static colliders.
- [ ] Complete wire/filament simulation, collisions, plasticity, constraints and rendering.
- [ ] Complete particle tools: emission, forces, collision, fluids, trails, sprites, instancing, advection, attributes and cache workflows.
- [ ] Complete crowd agents: agent primitives, clips, layers, locomotion, steering, avoidance, crowd state, ragdolls and simulation.
- [ ] Complete hair dynamics and grooming simulation.
- [ ] Add solver interoperability so particles, fluids, RBD, Vellum, Pyro, MPM, FEM, crowds and geometry can interact.

## 6. KineFX, APEX, character and motion workflows

- [x] KineFX rigging and APEX graph (v0.13.0): the **Skeleton** SOP builds a joint hierarchy from points (chain, parent attribute or nearest earlier) or a default chain, **Capture** stores normalised skin weights, bone indices and rest positions as point arrays, **Rig Pose** poses with FK (rotate and translate on a joint) and IK (cyclic coordinate descent with a two-bone polish, chain length, tolerance, iterations and weight) and draws FK and IK handles, and **Point Deform** skins captured meshes with linear blend skinning and recomputed normals. Animation clips (joint tracks with rotation and translation keys, frame range, fps and loop) are stored with the scene in `Graph::apex.clips` and played by Rig Pose frame by frame. The **APEX Rig** SOP evaluates a nine-kind wire graph (Joint, Wave, Constant, Add, Multiply, Scale, Rotate, IK, Output) and the APEX Graph pane draws it on a canvas with node dragging, wiring, value editing, scene clip keys, and desktop save and load; exposed as `stream rig`, `stream apex` and MCP `stream_rig_pose`, `stream_rig_clip`, `stream_apex_eval` (`src/rigging.rs`, `src/apex.rs`, `src/panes.rs`, docs/RIGGING.md, tests in `rigging::tests`, `apex::tests`, `graph::tests` and the `rigging-pose`/`rigging-apex` docs scenes).
- [ ] Complete skeleton creation, joint capture, rig attributes, rest transforms, skinning, blend shapes and deformation.
- [ ] Add full KineFX SOP workflows: skeleton editing, capture, deform, retarget, motion clips, motion blending, pose tools and character import/export.
- [ ] Build a complete APEX graph system: graph construction, ports, functions, joints, transforms, rig components, graph compilation and debugging.
- [ ] Add APEX rig components, controls, solvers, state machines, animation graphs and reusable rig components.
- [ ] Add character rigging tools, autorigging, rig validation, pose libraries and mirroring.
- [ ] Add animation retargeting, motion matching, locomotion, ragdolls, constraints and procedural secondary motion.
- [ ] Add crowd/character integration, agent clips and animation layers.
- [ ] Add facial rigging, blendshape workflows and deformation tools.
- [ ] Add character pipeline import/export and USD skeleton/animation interchange.

## 7. Animation, CHOPs and time

- [ ] Complete CHOP network behavior and the documented channel operator library.
- [ ] Add channel groups, channel naming, channel layers, sample rates, time ranges and channel export/import.
- [ ] Add filters, math, audio, motion, noise, lag, spring, trigger, lookup, retime, blend and constraint CHOP families.
- [x] CHOP and animation depth (v0.13.0): sample-and-hold Wave segments and Hold keys, first/second order Lag and Initial, Spring, Trigger with hysteresis, edge and hold, the Expression CHOP over a complete expression language (operators, logic, conditional, functions, `$I/$C/$NC/$V/$FF/$T`, input channels by name or `ch()`), exported channels driving SOP node parameters and qualified `/obj/object` parameters, bake to keys on any parameter, and the Animation Editor pane with channel list, key list, editable frame/value/tangents, Smooth/Hold/Linear/Bezier modes, tangent handles on the curve canvas, timeline range controls and add/delete/navigate keys (`src/anim.rs`, `src/expr.rs`, `src/chop.rs`, `src/panes.rs`; `docs/CHOP-ANIMATION.md`, CLI `stream chop --bake`, MCP `stream_chop_bake`; scene `chop-animation`).
- [x] Vector channel keys in the Animation Editor (v0.14.0): a vector parameter's X, Y and Z channels are grouped as one vector channel (`anim::VectorChannel`, `VectorKey`): shared vector keys set X, Y and Z together and add, delete, move, step and change mode as one unit; the canvas draws the three component curves in axis colours; the key editor has X, Y, Z value fields and axis chips for the In/Out tangents and tangent handles; the `chop-animation` scene uses a Translate vector channel; tests in `src/anim.rs` and `src/app.rs`, `docs/CHOP-ANIMATION.md`.
- [ ] Complete animation editor: graph editor, dopesheet, channel list, channel table, tangent handles, interpolation modes and editing tools.
- [ ] Add animation layers, takes, overrides, blending, clips, constraints, parenting and motion paths.
- [ ] Add keyframe copy/paste, scale, shift, retime, breakdowns, bookmarks, channel colours and reusable animation presets.
- [ ] Add time warp, retiming, subframes, fractional frames, motion blur samples and robust playback controls.
- [ ] Add audio import, waveform display, scrubbing, sync and audio-driven channels.
- [ ] Connect CHOPs to parameters, geometry, rigs, simulations, cameras, lights and render settings.

## 8. LOPs, Solaris and USD production workflows

- [ ] Complete a true LOP network context with editable stage composition and node-by-node USD evaluation.
- [ ] Support USD layers, sublayers, references, payloads, variants, inherits, specializes, collections, relationships and metadata.
- [ ] Add stage manager, scene graph tree, layer stack, primitive properties, variant editor and composition diagnostics.
- [ ] Complete SOP Import, SOP Create, component builders, USD in SOPs, USD instancing and round-trip workflows.
- [ ] Add USD asset/component workflows, pivots, proxies, purpose, visibility, purpose switching and asset resolution.
- [ ] Add layout, scatter, paint instances, procedural instancing, masking, variation, deferred evaluation and large-scene handling.
- [ ] Add Solaris lighting, cameras, light filters, light blockers, render settings, render products and render vars.
- [ ] Add USD materials, MaterialX assignment, collections, bindings, overrides and look development.
- [ ] Add USD animation, skeletons, blend shapes, clips, point caches and simulation caches.
- [ ] Add USD validation, diagnostics, flattening, publishing, package resolution and production asset management.
- [ ] Verify .usd, .usda, .usdc, .usdz and supported schema interoperability with external USD tools.

## 9. COPs / Copernicus and image processing

- [ ] Complete the COP network and modern Copernicus 2D/3D image processing model.
- [ ] Add GPU-accelerated image graph evaluation, tiled processing, caching, deep images and large-format support.
- [ ] Implement the documented image operator families: input/output, colour, levels, blur, sharpen, transform, distort, filter, noise, masks, channels, compositing and utility nodes.
- [ ] Add layer/plane workflows, AOV manipulation, alpha handling, premultiplication, colour management and deep compositing.
- [ ] Add 3D texture workflows, volume/image sampling, procedural textures and material-library integration.
- [ ] Add image painting, clone/retouch, masks, projection, texture authoring and interactive tools.
- [ ] Add texture baking and USD-native image filters.
- [ ] Add machine-learning image operations where part of the Houdini 22 documented workflow.
- [ ] Add image sequences, metadata, colour profiles, OCIO integration and production export.
- [ ] Complete Composite View and image inspection tools.

## 10. Materials, VOP shading and look development

- [ ] Complete the MAT/material network context and the full documented material/shader node families.
- [ ] Add physically based surface models: diffuse, conductor, dielectric, glass, coat, sheen, subsurface, thin film, hair and layered materials.
- [ ] Add complete MaterialX authoring, import, export, validation, node coverage and renderer compatibility.
- [ ] Add texture workflows: file textures, UDIMs, image sequences, procedural textures, triplanar, projection, normal/bump/displacement and filtering.
- [ ] Add material layering, masks, blends, overrides, inheritance, assignments and per-face materials.
- [ ] Add VEX surface, displacement, light, shadow, volume and CVEX shading compatibility.
- [ ] Add volume, hair, particle, ocean, splat and point-cloud shading.
- [ ] Add material libraries, galleries, presets, asset previews and searchable help.
- [ ] Add interactive material preview and viewport/render consistency.
- [ ] Add MaterialX features introduced in Houdini 22, including flakes, curvature and ambient-occlusion shading.

## 11. Rendering, Karma and ROPs

- [ ] Build a complete render-output context with render nodes, dependencies, render settings, output drivers and batch rendering.
- [ ] Develop a production path tracer and/or equivalent renderer with CPU and GPU backends.
- [ ] Add Karma-equivalent render workflows: CPU/XPU-style backend selection, interactive rendering, progressive refinement and production output.
- [ ] Complete physically based lighting, indirect illumination, MIS, specular transport, caustics, volumes, hair and displacement.
- [ ] Add volumetric rendering, heterogeneous media, phase functions, volume lights and high-quality volume sampling.
- [ ] Add motion blur, depth of field, rolling shutter, lens distortion, camera exposure and physical camera models.
- [ ] Add render passes/AOVs, deep output, Cryptomatte-style masks, arbitrary data outputs and multi-layer EXR.
- [ ] Add denoising, adaptive sampling, variance control, render diagnostics and reproducible sampling.
- [ ] Add render regions, render gallery, render history, background renders, resumable renders and render comparisons.
- [ ] Add render products, image sequences, output templates, path variables and versioned publishing.
- [ ] Add light linking, shadow linking, light filters, blockers, per-instance lights and advanced light sampling.
- [ ] Add Hydra/viewport render integration and USD render delegation.
- [ ] Add Mantra-era compatibility workflows where they remain part of the documented Houdini surface; prioritise current Karma workflows.
- [ ] Verify material, viewport and final-render consistency.

## 12. TOPs / PDG and procedural automation

- [ ] Complete a full TOP/PDG graph and work-item data model.
- [ ] Implement the documented TOP node families: work-item generation, partitioning, filtering, mapping, batching, wedge, attribute, cache, file, script and service nodes.
- [ ] Add dependency graph planning, dirty propagation, dynamic work items, nested graphs and graph inspection.
- [ ] Add local process, local scheduler, HQueue-compatible, farm and custom scheduler interfaces.
- [ ] Add distributed workers, heartbeats, leases, retries, cancellation, resource requirements, job priorities and persistent queues.
- [ ] Add work-item logs, output files, attributes, performance metrics and visual debugging.
- [ ] Add PDG integration with SOPs, simulations, renders, USD publishing, COPs and external tools.
- [ ] Add Python callbacks, command execution, environment variables, containers and custom task plugins.
- [ ] Add path maps, data layers, work-item tables, task graphs and scheduler monitoring.
- [ ] Integrate render farm scheduling with PDG rather than keeping render jobs isolated.

## 13. Digital assets, extensibility and SDK

- [ ] Complete Stream digital assets with editable contents, nested networks, versioning, namespaces, libraries, dependencies and migration.
- [ ] Improve Houdini HDA/OTL compatibility: parameter templates, multiparms, ramps, dynamic menus, conditionals, callbacks, help, sections and embedded contents.
- [ ] Execute compatible asset contents where technically feasible; clearly report unsupported binary or proprietary sections.
- [ ] Add asset manager, search, categories, version control, install/uninstall, dependency resolution and asset publishing.
- [ ] Add Python-defined custom node types and custom parameter interfaces.
- [ ] Add custom viewer states, handles, shelf tools, scripts, packages and startup hooks.
- [ ] Design a stable Rust plugin SDK for custom SOP/DOP/ROP/LOP/COP/TOP nodes, data types, panes and tools.
- [ ] Add a C ABI or another documented cross-language boundary for external plugins where appropriate.
- [ ] Add node registration, versioning, capability declarations, permissions, error isolation and plugin diagnostics.
- [ ] Add custom UI panels, inspectors, node help, documentation generators and examples.
- [ ] Add a documented Houdini Engine/HAPI-compatible integration layer or a clearly scoped equivalent for embedding Stream in external applications.
- [ ] Add an SDK sample repository and automated compatibility tests.

## 14. File formats, interchange and pipeline

- [ ] Complete geometry interchange: OBJ, STL, FBX, Alembic, glTF/GLB, USD, BGEO and relevant Houdini geometry variants.
- [ ] Add Alembic import/export with hierarchy, transforms, geometry, curves, cameras, attributes and animation.
- [ ] Complete FBX import/export for meshes, transforms, cameras, lights, skeletons, skinning, animation and materials.
- [ ] Complete glTF/GLB export for static and animated geometry, skinning, morph targets, materials, textures and instancing.
- [ ] Complete Houdini geometry compatibility: ASCII .geo, binary .bgeo, compressed .bgeo.sc and supported primitive/attribute types.
- [ ] Add OpenVDB import/export and volume cache interoperability.
- [ ] Complete USD formats and schemas, including binary and package forms.
- [ ] Add image formats and sequences: EXR, HDR, PNG, JPEG, TIFF, RAT/PIC-compatible paths where appropriate, plus multi-plane/deep formats.
- [ ] Add simulation cache formats, versioning, compression, checkpoints, partial reads and cache manifests.
- [ ] Add audio, motion capture, camera, point-cloud, Gaussian splat and character interchange.
- [ ] Add colour management with OCIO, units, frame rates, timecode, coordinate systems and metadata preservation.
- [ ] Add robust import/export reports, warnings, conversion settings and round-trip tests.
- [ ] Support command-line batch processing, headless cooking, rendering, conversion and publishing.

## 15. UI, interaction and production usability

- [ ] Complete the Houdini-style pane/workspace model: split, tab, float, dock, pin, link, save, restore and workspace presets.
- [ ] Add all relevant editors and viewers: network, scene, geometry spreadsheet, parameter, animation, channel, UV, material, composite, motion FX, render, stage/scene graph, task graph and performance monitor.
- [ ] Complete network editor behavior: node creation, search, wiring, reroute, sticky notes, network boxes, bookmarks, flags, bypass, lock, display, templates and context menus.
- [ ] Add node recipes, galleries, operator help, tooltips, node info, parameter search and contextual documentation.
- [ ] Complete parameter interfaces: folders, tabs, multiparms, ramps, colour ramps, menus, conditionals, callbacks, spare parameters and promoted parameters.
- [ ] Complete viewer interaction: state tools, handles, snapping, construction planes, radial menus, selection modes and context-sensitive shortcuts.
- [ ] Audit the full documented Houdini hotkey set and implement matching behavior where it makes sense.
- [ ] Add takes, bundles, groups, selection sets, bookmarks, shelves, toolbars and custom workspaces.
- [ ] Add performance monitor, cook history, node timing, memory usage, cache inspection and profiling.
- [ ] Add accessible keyboard navigation, scalable UI, high-DPI support, localisation and configurable shortcuts.
- [ ] Preserve Stream's own design system and interaction quality; parity is about capability, not copying Houdini's visual design.

> Note (current batch): the Settings screen restyle (category sidebar, search, label/control rows, collapsible sections, live preview, component styles) and the regrouped Workbench gallery touch the parameter-interface and design-system items above. They are Stream UI quality work; every checkbox in this section remains open.

## 16. Pipeline, production and machine learning

- [ ] Add project management: project roots, variables, path mapping, package environments, dependencies and portable project archives.
- [ ] Add production publishing, versioning, asset validation, dependency reports and reproducible builds.
- [ ] Add render-farm and compute-farm orchestration with scheduler plugins, worker management, monitoring and recovery.
- [ ] Add batch/headless execution for every major context and command-line automation.
- [ ] Add machine-learning data generation, synthetic dataset creation, labelling, preprocessing, training/export integration and inference workflows corresponding to Houdini's documented ML surface.
- [ ] Add Gaussian splat and neural scene workflows where they intersect with geometry, animation, simulation, rendering and compositing.
- [ ] Add external DCC/game-engine integration, USD pipelines, asset exchange and documented automation APIs.
- [ ] Add logging, diagnostics, crash recovery, autosave, backup, project repair and migration tooling.
- [ ] Add performance targets and stress scenes for large geometry, dense simulations, complex USD stages, large PDG graphs and high-resolution rendering.

## 17. Browser application parity

The browser application is already linked from the project README. It is a product, not a future placeholder. Its exact current capability coverage must be tested rather than inferred.

- [ ] Maintain continuous deployment from approved repository changes, with preview builds and a stable release channel.
- [ ] Show version/build identifiers and clearly communicate browser-specific limitations.
- [ ] Support project creation, editing, saving, import/export and local-first persistence.
- [ ] Reach parity for all features that can run in the browser through Rust/WASM, WebGPU or browser APIs.
- [ ] Add browser equivalents or clear alternatives for desktop-only Python, filesystem, plugin, process and farm workflows.
- [ ] Add browser-safe local asset storage, project portability and explicit user-controlled file access.
- [ ] Add WebGPU capability detection and a documented fallback for unsupported hardware/browsers.
- [ ] Add browser automated tests for node graphs, geometry, VEX, materials, rendering, image processing, USD, project round-trips and representative workflows.
- [ ] Keep desktop functionality independent; browser restrictions must never silently remove or downgrade native capabilities.
- [ ] Track desktop and browser status separately in [PARITY.md](PARITY.md).

> Note (v0.8.0): the polygon, UV and attribute docs scenes, the UV View mode and the restyled Settings and Workbench screens ship in the browser build and were checked at 1440x900 and 1280x800 in dark and light; this verifies shared UI only and closes no browser parity item above.

> Note (v0.8.1): the attribute operator batch and the UV batch above ship in the desktop and browser builds as release 0.8.1; the browser build was checked with the docs scenes (`?pane=attribute-ops|uv-unwrap|uv-noise|udim|uv-bake`), and this closes no browser parity item above.

> Note (batch 12): the spline, curve and subdivision docs scenes and the sharp canvas fix ship in the desktop and browser builds; the browser was checked with `?pane=spline-draw|spline-preview|spline-frozen|curve-tools|subdivision-cage|subdivision-smooth` at 1440x900 and 1280x800, and the canvas backing store was checked at 100 %, 125 % and 150 % browser zoom (backing store = CSS size x devicePixelRatio), and this closes no browser parity item above.

## 18. Quality, compatibility and definition of complete parity

- [ ] Maintain a test for every audited capability and meaningful parameter/behavior variant.
- [ ] Maintain golden reference projects covering complete Houdini-style production workflows.
- [ ] Test interoperability with real files produced by Houdini and other DCC tools; record the exact tested versions.
- [ ] Validate geometry, attributes, topology, simulation stability, USD composition, shader output, render output and animation over time.
- [ ] Add performance benchmarks for cook speed, memory, GPU use, viewport interaction, cache throughput, render throughput and startup.
- [ ] Test large production scenes, long simulations, high-resolution images and distributed jobs.
- [ ] Add deterministic/reproducible modes where expected and document nondeterministic GPU behavior.
- [ ] Add regression testing for saved projects across releases and schema migrations.
- [ ] Ensure errors are actionable and unsupported workflows fail clearly rather than silently producing incorrect output.
- [ ] Publish a current compatibility matrix with links to implementation and evidence.

A feature family is complete only when its documented workflows are implemented to production-usable depth, not when the menu, node name or basic demonstration exists. Full parity is reached only when the maintained Houdini 22.0 audit has no unexplained Missing or Partial items inside the agreed first-party scope.

---

# Delivery order

The following order is dependency-aware. It is a planning sequence, not a claim that later areas are unimportant. The parity audit may change the order as implementation evidence improves.

| Phase | Focus | Main outcome |
| --- | --- | --- |
| P0 | Audit and architecture | Current, reproducible Houdini 22.0 gap inventory; reconcile docs and establish shared data/cook contracts |
| P1 | Geometry core | Complete geometry types, topology, attributes, groups, curves, volumes, packed data and point clouds |
| P2 | SOP completeness | Real operator implementations across modelling, curves, UVs, terrain, volumes, procedural tools and advanced data |
| P3 | Object level and viewport | Production scene graph, viewer states, selection, handles, display and viewport workflows |
| P4 | VEX/VOP and scripting | Deep VEX/VOP coverage, HOM, Python node types, viewer states and HScript compatibility |
| P5 | Simulation framework | Full DOP/POP model, constraints, caches, fields, substeps, GPU backends and solver interoperability |
| P6 | Simulation families | Production RBD, Vellum, FLIP, Pyro, ocean, MPM, FEM, wire, hair, grains, crowds and particles |
| P7 | KineFX/APEX and animation | Character rigging, graph-based rigs, retargeting, CHOPs, animation layers and motion workflows |
| P8 | Solaris/USD | Editable USD stages, composition, layout, instancing, lighting and production publishing |
| P9 | Materials and rendering | MaterialX, full shading, Karma-class rendering, ROPs, AOVs, volumes and image sequences |
| P10 | Copernicus | GPU image processing, compositing, texture authoring, baking and image workflows |
| P11 | TOPs/PDG | Full work-item graphs, schedulers, farm integration, distributed processing and data layers |
| P12 | Assets and SDK | Complete digital assets, Python-defined nodes, viewer states, plugin SDK and Engine-style integration |
| P13 | Interchange and pipeline | Production file formats, project management, colour management and external pipelines |
| P14 | UI and production polish | Complete editors, panes, shortcuts, profiling, help, accessibility and workflow consistency |
| P15 | Browser parity | Continuous browser product with independently verified feature coverage |
| P16 | Conformance | No unexplained gaps in the agreed Houdini 22.0 first-party audit; performance and interoperability evidence published |

## Existing completed work and project-specific notes

The original roadmap's early foundation milestones remain historical completed work:

- **M1 — Attribute and group data layer: Done.** Named attributes, point groups, group specs, spreadsheet support, Attribute Adjust and Group Create.
- **M2 — SOP depth: Done at the scope originally recorded.** Remesh, PolyReduce, PolyBevel, PolyExtrude with groups, Boolean, cleanup, Attribute Transfer/Blur/Copy, Group Combine/Expand and the original breadth batches. This does not mean the full Houdini SOP library is complete.
- The visual-system batch below is recorded as completed in the previous roadmap. Keep its evidence and limitations; do not redo it just to satisfy feature parity.
- Existing feature implementations and tests remain in place. New work should deepen and connect them rather than discard them.

## Visual system — existing completed work

- [x] **Three-tier tokens:** core scales, semantic roles with WCAG AA pairs in light/dark, component tokens per primitive, contrast tests and a guard against hard-coded widget colours (src/tokens.rs, docs/THEME.md).
- [x] **Typography:** Source Sans 3, Inter with tabular digits, JetBrains Mono for code/paths, twelve roles, explicit line heights, truncation rules and tests (src/type_scale.rs, tools/tabular-inter.py).
- [x] **Primitives wired through panels:** inputs, selects, comboboxes, checkboxes, radios, switches, sliders, steppers, colour controls, segmented controls, tabs, tables, property grids, split panes, drawers, badges, pills, tooltips, toasts and dialogs.
- [x] **Workbench, audit and docs:** live Workbench specimen, theme/density switches, audit findings and fixes, design-system guide, README updates and desktop/browser screenshots (src/workbench.rs, docs/AUDIT.md, docs/DESIGN_SYSTEM.md).
- [x] **Settings screen:** theme, density, font scale, accent, spacing and sizing controls; versioned persistence on desktop and browser; reset and fallback behavior; tests that verify settings affect rendered shapes.
- [x] **Settings fits dense and comfortable:** the Settings band stays two rows with every control visible, separated by tighter S1 hairlines, and the Settings pane draws a compact four-column preview (six type roles, loading and disabled states, spectrum chip strip, two badge/pill rows with key chips, inputs and VEX editor, overlay buttons, three-row property grid, two-row table) that fits without a scroll at dense 1280x800 and comfortable 1440x900 with the type at 100 % and 125 %; `tests/settings.rs` checks content against viewport and all settings and sections inside the pane; desktop and browser shots at dense 1280x800, comfortable 1440x900 and 125 %.
- [x] **Font scale everywhere:** icons, kit icon metrics, raw font helpers, badges, pills and the fixed chrome bar heights scale with the font factor and clamp against their content; `tests/font_scale.rs` checks a badge, an icon button, a pill and each bar at 75 %, 100 %, 125 % and 150 %; desktop and browser shots at 75 % and 150 %.
- [x] **Compile to VEX:** the VOP Network toolbar opens a read-only panel with the graph's compiled VEX source and a Copy button, or a clear error naming the node it cannot compile; all 45 `VopKind` kinds compile and no node falls back to a separate interpreter (the cook runs the compiled VEX on the shared engine); `src/vop.rs::compiled_vex_matches_the_vop_cook_on_the_same_geometry` checks the compiled VEX and `vop::run` agree within 1e-5; kittest tests click the real button and Copy; desktop and browser shots in `docs/shots/vop-vex/`; docs/VOP.md lists coverage.
- [x] **Kit radius tokens:** the vendored kit reads the Tier 3 control radius and the derived overlay radius (base + 2) from its theme, so buttons, inputs, selects, checkboxes, segmented bars, tabs, menus and modals reshape with Settings; radius 0 is square and radius 16 is round; key chips stay 2 px (vendor/opencodepers-ui, tests/kit_radius.rs).

> Note (current batch): the Settings screen now follows the Project Settings reference layout (sidebar categories, search, label-left/control-right rows, collapsible sections, right pane that scrolls on its own) and the Workbench is regrouped into six collapsible even grids. This supersedes the earlier two-row band and compact four-column preview notes above; nothing is newly marked done and every open item stays open.

## Existing HDA and extensibility work — preserve and deepen

Stream already has a Houdini .hda/.otl reader for supported container and readable sections, operator-definition extraction, install/list/remove workflows, an Add-ons pane, template-driven parameter display and limited asset Python callbacks. See [ADDONS.md](ADDONS.md).

Known limits that remain roadmap work:
- [ ] Cook the asset's internal Contents network rather than passing geometry through.
- [ ] Support multiparms, dynamic menus, conditional parameters, full parameter template semantics and additional event handlers.
- [ ] Improve binary/proprietary section handling where technically possible and report unsupported sections accurately.
- [ ] Add asset help, type properties, versioning, dependency management and a complete asset browser.
- [ ] Add Python-defined nodes, viewer states and the Stream plugin SDK.
- [ ] Add an Engine/HAPI-style integration or a documented equivalent.

> Note (v0.8.0): the polygon, UV and attribute batches above, the UV View mode, the 24 px menu bar at 100 % and the 150 % Settings split preview ship in the desktop and browser builds; only the specific sub-rows ticked above are complete, the wider rows stay open.

## Houdini interaction and keyboard parity

Keep the existing shortcut audit and update it against the current application and current SideFX documentation. Existing supported chords must remain working. Known historical gaps include temporary view-tool behavior, UV view shortcuts, view-all, node handles and modifier-based snapping; verify each against current code before carrying it forward as open.

The rule for closing a shortcut gap: test the exact key, modifiers, pointer context, focus behavior and resulting action. Do not mark it done because a similar shortcut exists.

## Agent and contributor instructions

1. Read this roadmap, [PARITY.md](PARITY.md), the README and relevant subsystem documentation before changing Stream.
2. Inspect the current source and tests. Do not assume this document's status notes are newer than the code.
3. Update the existing implementation and audit in place. Do not create a second roadmap.
4. Work in small, coherent milestones. Avoid giant placeholder batches and avoid adding node names backed by shared pass-through implementations.
5. For every feature, implement the real behavior, complete parameters, validation, error handling, docs and tests.
6. Add cross-system tests where a feature should compose with another system (for example SOP → USD → render, VEX → simulation, CHOP → animation, TOP → render).
7. Update README and subsystem docs when user-visible capabilities change.
8. Update [PARITY.md](PARITY.md) with source paths and evidence; distinguish desktop and browser support.
9. Never mark a capability Done without tests or reproducible verification. Keep Partial items Partial until the missing behavior is implemented.
10. Preserve existing release history, completed work, architecture decisions and known limitations.
11. Prefer native Rust implementations and shared infrastructure where appropriate; do not compromise the native app to simplify the web build.
12. Do not claim 100% parity until every in-scope audit row and end-to-end workflow is verified against the Houdini 22.0 reference.
