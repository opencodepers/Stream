<img src="assets/stream-icon.png" width="64" height="64" alt="Stream logo">

# Stream

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust edition 2024](https://img.shields.io/badge/rust-edition%202024-orange.svg)](#build-from-source)
[![Platforms: Windows, Linux, macOS](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey.svg)](#install-and-run)

Stream is a desktop application for building geometry in a node network. It is one Rust process with an immediate-mode egui interface, a wgpu viewport, and a playbar. It is not Houdini, but its networks, nodes and parameters are named the same way, so a Houdini user can find their way around.

Stream has ten networks today: SOP, DOP, POP, FEM, VOP, CHOP, LOP, COP, MAT and TOP. Each network is a node graph that cooks a different kind of data; the SOP graph is the one that makes geometry.

**Try it in your browser:** <https://opencodepers.github.io/Stream/>. The same node graphs, viewport and Python panels run in the web build. Project page: <https://opencodepers.github.io/projects/stream.html>.

**Version 0.14.0** adds sparse VDB volumes with real OpenVDB file read and write, first-class point clouds with spatial queries in VEX and Python and `.ply` / `.pcf` files, and hair and fur grooming with grooms, caches and shaded ribbon rendering, and fixes v0.13.0 rough edges in the ocean, MPM and Animation Editor ([CHANGELOG.md](CHANGELOG.md)).

**Unreleased (batches 17 and 18, no release yet).** Batch 17 adds a shared geometry data model with typed attributes, groups and lazy cook counts ([docs/GEOMETRY-MODEL.md](docs/GEOMETRY-MODEL.md)), NURBS and Bezier curves and surfaces with real basis functions, knots, weights, continuity and analytical normals and tangents ([docs/NURBS.md](docs/NURBS.md)), three-mode remeshing ([docs/REMESH.md](docs/REMESH.md)) and marching-cubes metaballs ([docs/METABALLS.md](docs/METABALLS.md)). Batch 18 finishes remeshing, adds curve and surface queries, completes the hair and fur grooming tools and adds attribute composite, fade, transfer and frame offset operators. No release is cut yet.

## What is new in batch 18 (unreleased)

**Attribute composite, fade, transfer and type conversion.** **Attribute Composite** combines two inputs' attributes by add, subtract, multiply, max, min, average, replace or missing-only on every class, with missing-attribute defaults and a Compose XYZ mode that keeps old scenes working. **Attribute Fade** blends an attribute toward a constant or a second attribute with an along-axis or from-point distance falloff and an editable ramp. **Attribute Transfer** gains **By UV** and **By Parameter** modes that interpolate inside the source polygons, and **Attribute Transfer by UV** is now a real interpolating transfer. The new **Attribute Frame Offset** SOP reads an upstream frame by an offset, clamps it to a range and copies the attribute from that frame. **Attribute Cast** now writes a visible warning for lossy conversions such as arrays to scalars, vectors to floats and text to numbers instead of silently using zero ([docs/ATTRIBUTES.md](docs/ATTRIBUTES.md)).

![Attribute tools: two UV-mapped grids, attribute transfer by UV, composite add, fade with a ramp along X, frame offset and the Geometry Spreadsheet with the typed columns](docs/shots/attribute-tools/attribute-tools-dark-1440x900.png)

**Known limits (attribute tools).** Composite and Fade combine float, int and vector columns; strings, dictionaries and arrays warn and pass through. UV and parameter transfer interpolate from source point attributes across source triangles with a lookup linear in the triangle count. Attribute Frame Offset copies column data rather than groups, and needs the graph cook.

## What is new in batch 18 (unreleased)

**All-quad remesh with symmetry and adaptive density.** The **Remesh** SOP adds a **Quad** mode that pairs triangles into an all-quad mesh toward a **Target Edge Length**, with **Hard Edge Preservation** (1 keeps hard edges at Feature Angle, 0 rounds creases), **Symmetry** on X, Y or Z (the positive half is remeshed and mirrored into an exact mirrored point set), **Adaptive Density** and **Curvature Scale** so flat areas get longer edges and curved areas keep more polygons, and the isotropic passes projected back to the input surface. **Quad** and **Isotropic** use the same adaptive sizing; **Voxel** now keeps open input as a single-layer open sheet and hard edges are preserved in every mode. Point attributes, UVs, vertex attributes, vertex groups, colours, groups and primitive data transfer from the nearest source surface point and corner; edge groups and UV seam cuts are dropped and listed in `remesh_dropped`. The **SOP Info** card and detail attributes report before and after counts, `remesh_quads` and `remesh_symmetry`. Docs scene `remesh-quad` shows a symmetric adaptive quad torus beside a crisp quad box ([docs/REMESH.md](docs/REMESH.md)).

![Quad remesh: a torus quad-remeshed with X symmetry and curvature-adaptive density beside a box quad-remeshed with hard edges preserved, with the Quad Remesh parameters and SOP Info counts](docs/shots/remesh-quad/remesh-quad-dark-1440x900.png)

**Known limits (remesh).** Quad mode pairs an isotropic triangle mesh rather than building a field-aligned layout; unpaired triangles split into three quads each and can leave T-junctions on open or odd-boundary meshes. Symmetry mirrors the positive half about the origin plane instead of reusing existing symmetric topology. Voxel open sheets snap to whole voxels within one voxel of the input boundary. Edge groups and UV seam cuts still cannot survive, and vertex data is sampled from the nearest source corner rather than recomputed.

**Curve and surface queries.** The new **Curve/Surface Query** SOP (`src/curve_query.rs`) collects curve and surface tools in one node with eight modes. **Closest Point** finds the nearest point on a curve or surface from a position or a second point input and writes `u`, `v` and `dist`. **Curve/Curve Intersect** and **Curve/Surface Intersect** output points with their parameters and `hit`/`off` flags, refine tangencies, and handle parallel and no-hit cases cleanly. **Arc Length** and **Carve by Length** use real arc length. **Frames** writes rotation-minimising `tangent`, `normal` and `up` vectors from an Up vector and a Twist control that never flip. **Curvature** writes curve and surface curvature that **Attribute Visualise** colours, and **Evaluate** returns points and normals at a parameter or UV on the NURBS and Bezier surfaces from batch 17 ([docs/CURVE-QUERY.md](docs/CURVE-QUERY.md)).

![Curve and surface queries: a wavy NURBS sheet coloured by its curvature through Attribute Visualise, a closed NURBS loop and a Bezier curve crossing each other and the sheet, with intersection beads and the Curve/Surface Query parameters](docs/shots/curve-query/curve-query-dark-1440x900.png)

**Known limits (curve and surface queries).** Intersection tolerance is relative to the bounding diagonal, off hits only come from one-segment extensions of open curve ends, analytic surface intersections report UV from a fine tessellation, polygon-mesh curvature is a discrete estimate, and Evaluate requires NURBS or Bezier primitives.

**Hair and fur grooming tools.** **Hair Grow** takes Clump and Clumps so fresh guides already fall into tufts, plus Curve ID offset for merged grooms. **Hair Comb** adds Move and Rotate modes beside Bend with Direction, Distance, Angle, Falloff, mask and group, and **Hair Brush** pushes, pulls or smooths inside a ball with the same mask and group. **Hair Noise** adds seeded world-space 3D Perlin displacement with Amplitude, Frequency, Strength, Falloff and Seed. **Hair Interpolation** adds Strand density, Width scale and explicit Width and Tip width. **Hair Skin** skins groomed guides to a Capture from the Rig tools so the fur follows a posed mesh, and **Hair Cache** writes and reads one cache per scene frame on desktop disk and in browser storage with a clear message when a frame misses. The `fur-groom` docs scene shows the base groom, after comb, after brush and the finished clumped, frizzed, noised, interpolated and skinned groom side by side ([docs/GROOM.md](docs/GROOM.md)).

![Hair and fur grooming tools: four furry balls showing the base groom, after Hair Comb, after Hair Brush and the final clumped and skinned groom with the Hair Brush parameters](docs/shots/fur-groom/fur-groom-dark-1440x900.png)

**Known limits (grooming).** Hair stays procedural and static with no dynamics or guide collision. Hair Skin uses linear blend skinning from root-nearest capture weights, not a groom-specific weight paint. Guide count is capped at 20,000 and strands at 50,000; ribbons are flat strips. Browser caches live in `localStorage` with a page quota and fall back to memory for the session.

## What is new in batch 17 (unreleased)

**Shared geometry data model and lazy evaluation.** The `GeoModel` in `src/geodata.rs` owns points, vertices, primitives and detail: typed attribute columns (float, int, vector, string, dictionary, float/vector/string arrays) carry defaults and strict type checks; point, vertex and primitive groups are first-class with add, remove and ownership-aware promote; a `PrimitiveType` registry plugs new primitive kinds in without touching SOP code. The **Geometry Data** SOP adds an attribute or edits a group on any class and writes `model_info`; `Geometry` keeps an Arc-shared model handle that bridges HOM, VEX, `.bgeo` (with vertex groups), glTF/GLB/OBJ, the viewport, the renderer and the Geometry Spreadsheet. The graph counts per-frame rebuilds and shows `N rebuild(s)` in the status bar, 0 when nothing changed ([docs/GEOMETRY-MODEL.md](docs/GEOMETRY-MODEL.md)).

![Geometry model: Geometry Data nodes add mass, panel, corner and source attributes, promote the pinned point group to pinned_faces and add rim_corners, with the panel string column and pinned_faces in the Geometry Spreadsheet, the group legend and 0 rebuilds](docs/shots/geometry-model/geometry-model-dark-1440x900.png)

**Known limits (geometry model).** The model is a sidecar behind the flat `Geometry`: legacy SOPs still use flat arrays, cloning drops the shared handle, edge groups are not first-class model groups yet, unregistered primitive kinds fall back to polygon fans, and HOM and VEX reach the model through the bridge.

**NURBS and Bezier curves and surfaces.** **NURBS Curve**, **NURBS Surface**, **Bezier Curve**, **Bezier Patch**, **Convert Surface**, **Surface of Revolution** and **Skin Loft** evaluate real Cox–de Boor rational basis functions and de Casteljau Bezier spans with degrees 1 to 3, clamped and periodic closed knot vectors, rational weights and a tolerance-driven adaptive tessellator. Tangents and normals come from the surface partial derivatives, not from the triangles, and travel through the Scene View, the browser view, `--render`, glTF/GLB, OBJ and `.bgeo`; the parametric payload round-trips in scene JSON. The `nurbs-surfaces` docs scene shows a rational NURBS vase, a wavy NURBS sheet and a Bezier arch converted to polygons ([docs/NURBS.md](docs/NURBS.md)).

![NURBS and Bezier surfaces: a rational NURBS vase from Surface of Revolution, a wavy NURBS surface sheet and a Bezier arch patch converted to polygons with the NURBS Surface parameters](docs/shots/nurbs-surfaces/nurbs-surfaces-dark-1440x900.png)

**Known limits (NURBS and Bezier).** Degrees above 3 are clamped to 3. There are no trims, curve-on-surface, birail, boundary, stitch, detach, extend or fillet tools, no knot editing UI, and tessellation makes regular quad grids rather than T-spline meshes. Closed Bezier rings converted to NURBS close with a repeated seam and C0 continuity there. Surface of Revolution treats its profile as a control polygon, Skin Loft resamples differing rows by arc length, and exporters write the tessellated mesh and normals but not the parametric payload or a UV layout.

**Three-mode Remesh.** The **Remesh** SOP has three real modes. **Voxel** rebuilds a closed shell of logical quads from a voxel grid, with an **Adaptive** option that splits grid lines near high-curvature vertices (above a Curvature Threshold) for half-size cells around creases and tight curves. **Decimate** runs quadric error metric (Garland and Heckbert) edge collapse to a **Target Count**, with boundary and hard-edge constraints, link-condition checks and normal-flip rejection; open boundaries stay on their border and hard edges stay sharp. **Isotropic** remeshes to a **Target Edge Length** with split, collapse, flip and tangential smooth passes that project interior vertices back to the input surface. All three modes transfer point attributes, UV point attributes, colours, point groups and primitive data from the nearest input surface point, record the mode's drops in `remesh_dropped`, and support Feature Angle normal splitting. The selected Remesh node shows a **SOP Info** card with the before and after counts, for example `Decimate · Points 779 → 180 · Prims 720 → 180`, and records `remesh_info`, `remesh_mode` and the counts as detail attributes. Old scenes with only a Voxel Size migrate to Voxel mode. Docs scene `remesh-modes` remeshes one torus three ways side by side ([docs/REMESH.md](docs/REMESH.md)).

![Remesh: one torus remeshed three ways, adaptive voxel shell, decimated low-poly and isotropic smooth, with the Decimate parameters and SOP Info counts](docs/shots/remesh-modes/remesh-modes-dark-1440x900.png)

**Metaballs.** The **Metaballs** SOP blends spheres, ellipsoids, capsules, planes and boxes read from its input geometry into one implicit field and polygonises it with marching cubes. It has four compact kernels, a threshold, a resolution control, a radius scale, a global weight and padding, and reads a signed per-primitive or per-point `weight` attribute: negative weights subtract the field and cut holes and dents. Crossing vertices are shared between cells, four-vertex loops become logical quads, vertices are refined onto the iso-surface, and normals come from the field gradient, so the mesh shades smoothly in the Scene View, browser view, `--render`, OBJ, glTF/GLB and `.bgeo` ([docs/METABALLS.md](docs/METABALLS.md)). ([docs/METABALLS.md](docs/METABALLS.md)).

![Metaballs: a blended blob on a plate with a round negative-weight hole, the source graph and the Metaballs parameters](docs/shots/metaballs/metaballs-dark-1440x900.png)

## What is in 0.14.0

**Sparse VDB volumes.** Stream reads and writes real OpenVDB files and works on sparse level-set and fog grids with six SOPs: **VDB from Polygons**, **VDB Combine**, **VDB Smooth**, **VDB Resample**, **VDB Activate** and **Convert VDB**. The Scene View, browser view and still renderer draw fog volumes and level sets as an iso-surface with coloured slice planes, and VEX `volumesample` / `volumegradient` read the grids ([docs/VDB.md](docs/VDB.md)).

![VDB: a smoothed torus level set with the iso-surface, blue/amber slice planes and the VDB from Polygons parameters](docs/shots/vdb-volume/vdb-volume-dark-1440x900.png)

**Point clouds and spatial queries.** Point clouds are first-class geometry with `Cd`, `N`, size and typed attribute columns. Six SOPs make, scatter, filter, merge and convert clouds and transfer attributes from another cloud, and a k-d tree answers nearest point, K nearest, radius and neighbour queries from VEX (`pcfind`, `nearpoints`, `pcfind_radius`, `pcopen`, `pcnumfound`, `pcimport`, `pcclose`) and Python/HOM. `.ply` (ascii and binary) and `.pcf` files round-trip the data, and the Scene View, browser view and still renderer draw points as lit coloured octahedra ([docs/POINTCLOUD.md](docs/POINTCLOUD.md)).

![Point clouds: a 700-point scatter over a sphere coloured by attribute transfer from a bright core cloud, with the Attribute from Point Cloud parameters](docs/shots/point-cloud/point-cloud-dark-1440x900.png)

**Hair and fur grooming.** **Hair Grow**, **Hair Comb**, **Hair Brush**, **Hair Clump**, **Hair Frizz**, **Hair Width**, **Hair Interpolation** and **Hair Cache** grow guide curves, groom them with masks and point groups, add strands and save a `.groom` cache. The Scene View, browser view and `--render` headless renderer expand the curves into thin ribbons shaded through the Fur CVEX path, so the `hair-groom` docs scene draws 4,200 golden strands ([docs/GROOM.md](docs/GROOM.md)).

![Hair and fur grooming: a fur ball of golden shaded strands grown, combed, clumped and interpolated with the Hair Clump parameters and the groom node graph](docs/shots/hair-groom/hair-groom-dark-1440x900.png)

**Fixes to v0.13.0 rough edges.** **Ocean Surface** adds an **Absorbing layer** along the four vertical tank walls, so waves lose their energy in the band instead of reflecting back, and an in-memory resume cache, so cooking a later frame steps only the frames in between (`ocean_stepped`, `ocean_resumed`); an earlier frame or a changed control restarts from Start frame. **MPM** now outputs one material cube per particle, transported and deformed by the particle's deformation gradient F, so stretch, squash, shear and rotation show as the real block shapes instead of octahedron proxies. The **Animation Editor** edits a vector parameter as one **vector channel**: shared vector keys set X, Y and Z at the same frame and move, delete, step and key as one unit, the canvas draws the three component curves in axis colours, and the key editor has X, Y, Z value fields and axis chips for the tangents (the `chop-animation` scene now carries a Translate vector channel).

**Known limits.** VDB writing stores uncompressed single-precision float grids only (zlib, active-mask and Blosc files are read, not written); the preview slices only the first grid; a grid is capped at 4,000,000 voxels. A point cloud holds at most 1,000,000 points and Point Cloud Scatter 500,000; VEX point queries search the current input only, Python/HOM queries are desktop only, and drawing stride-samples clouds above 60,000 points. Grooming has no hair dynamics or guide collision, Hair Skin uses root-nearest capture weights, guides are capped at 20,000 and strands at 50,000, ribbons are flat strips, and browser caches live in localStorage with a page quota and a memory fallback. Ocean resume is an in-memory cache of one tank per thread (lost on scene reload, and scrubbing back restarts from Start frame); there is no open ocean domain. Remesh Voxel mode makes a closed shell of quads and does not keep open boundaries, hard edges or UV seams; its Adaptive option refines whole axis-aligned grid lines near high-curvature vertices, not single cells. Decimate and Isotropic modes drop vertex attributes, vertex groups and edge groups, transfer UVs and point attributes from the nearest surface point (no UV seam cut), and lock boundary corners and feature vertices; there is no quad remesh or symmetry control. The geometry model is a sidecar behind the flat Geometry: legacy SOPs still use flat arrays, cloning drops the shared model handle, edge groups are not first-class and HOM and VEX use the bridge. Metaballs supports spheres, axis-aligned ellipsoids, axis-aligned capsules, finite plane rectangles and axis-aligned boxes only; other meshes report an error. Its quads are the four-vertex marching-cube loops, not an all-quad remesh; a cook is single-threaded, capped at 400,000 field samples, carries no source attributes or UVs onto the output and writes no texture; the `Cd` height gradient is display colour only.

## What is in 0.13.0

**Ocean Spectrum and Ocean Surface.** Ocean Spectrum evaluates a directional wind-sea spectrum with Calm, Swell and Storm presets and Wind speed, Wind direction, Wave scale, Choppiness, Seed, Resolution, Foam threshold, Gravity and Directional spread controls, and writes one point per wave component with its amplitude, wavelength, direction, frequency, phase and steepness. Ocean Surface fills a FLIP tank from that spectrum, gives the particles the spectrum's surface elevation, Gerstner choppiness and orbital velocity, drives the free surface with the spectrum's wave pressure and wind drag, meshes the simulated surface and writes a per-vertex `foam` mask where the surface folds. The Scene View shows an Ocean HUD badge, the scene runs in the headless renderer and the browser, and the nodes are exposed as `stream ocean` and MCP `stream_ocean_sim` ([docs/OCEAN.md](docs/OCEAN.md)).

![Ocean: a storm sea with foam on the folding crests in the tank, the Ocean HUD badge and Ocean Surface parameters](docs/shots/ocean-waves/ocean-waves-dark-1440x900.png)

**MPM and FEM soft bodies.** The MPM node solves a material point soft body with Snow (corotated elasticity with plastic hardening), Sand (Hencky elastoplastic with Drucker-Prager friction) and Mud (cohesive viscous plastic flow), material presets, Friction, Cohesion, Hardening, Young's modulus, Poisson ratio, Plasticity, Viscosity, Density, groups, Substeps and a CFL control. The FEM node solves a tetrahedral finite-element soft body with corotated elasticity and plastic yield, Jelly, Rubber and Soft presets, pin groups, Substeps and CFL. Both read static sphere, box and ground colliders from input 2, write velocity, stress and plastic strain attributes and show in the viewport, the headless renderer and the browser; `stream mpm` / `stream fem`, MCP `stream_mpm_sim` / `stream_fem_sim` ([docs/SOFTBODY.md](docs/SOFTBODY.md)).

![MPM soft bodies: a snow cube and spread sand and mud piles on the floor with the MPM parameters](docs/shots/mpm-softbody/mpm-softbody-dark-1440x900.png)

![FEM soft bodies: a squashed Jelly block beside a deforming Soft block on the floor](docs/shots/fem-softbody/fem-softbody-dark-1440x900.png)

**KineFX rigging and APEX.** Skeleton builds a joint chain or hierarchy from points, Capture stores skin weights, bone indices and rest positions, Rig Pose poses with FK and IK (cyclic coordinate descent with a two-bone polish) and draws FK and IK handles, and Point Deform skins captured meshes with linear blend skinning. Scene clips (joint tracks, frame range, fps and loop) play with Rig Pose frame by frame. APEX Rig evaluates a wire graph (Joint, Wave, Constant, Add, Multiply, Scale, Rotate, IK, Output) and the APEX pane draws it on a canvas with dragging, wiring, value editing, clip keys and desktop save and load; `stream rig`, `stream apex`, MCP `stream_rig_pose`, `stream_rig_clip` and `stream_apex_eval/cook/pose/rig` ([docs/RIGGING.md](docs/RIGGING.md)).

![Rigging: a captured box bent by FK and IK with the skeleton and FK and IK handles](docs/shots/rigging-pose/rigging-pose-dark-1440x900.png)

![APEX: the rig graph on the canvas with scene clip keys](docs/shots/rigging-apex/rigging-apex-dark-1440x900.png)

**CHOP and animation depth.** Wave Sample and Hold segments and Hold keys, first and second order Lag with Initial values, Spring, Trigger with hysteresis, edge and hold, and an Expression CHOP over a complete expression language with operators, logic, conditional, functions, `$I/$C/$NC/$V/$FF/$T` and input channels. Channels export to SOP node parameters and qualified `/obj/object` parameters, bake to keys on any parameter, and the Animation Editor pane edits the channel list, keys, frame, value, tangents, Smooth/Hold/Linear/Bezier modes, tangent handles on the curve canvas, timeline range and key navigation. Exposed as `stream chop --bake ...` and MCP `stream_chop_list/cook/eval/export/unexport/bake` ([docs/CHOP-ANIMATION.md](docs/CHOP-ANIMATION.md)).

![Animation Editor: CHOP channels, keys with tangents, the curve canvas with tangent handles and the range controls](docs/shots/chop-animation/chop-animation-dark-1440x900.png)

## Networks

### SOP (Surface Operators)

Builds geometry. Generators (box, sphere, grid, torus, tube, cone, circle, line, font, platonic) feed modifiers (transform, mountain, noise, twist, bend, taper, color, normal, subdivide, smooth, mirror) and combiners (merge, copy to points, boolean, fuse, peak, carve). Geometry is points, primitives and attributes, exported as OBJ or saved as JSON.

Houdini geometry files: the File SOP imports `.bgeo` (binary JSON, Houdini 13 and later) and gzip `.bgeo.sc` polygon geometry with mixed polygon sizes, float/int/vector3/colour/string attributes on points, vertices, primitives and detail, and point and primitive groups. File → Import Model, Ctrl+I and drag-and-drop accept `.bgeo` and `.bgeo.sc`, and the browser picker keeps the picked bytes as an inline reference. File → Export BGEO…, `stream export --bgeo` and MCP `stream_export bgeo` write plain `.bgeo` or gzip `.bgeo.sc`. In Stream `.bgeo.sc` is gzip (Houdini 13+ uses Blosc for `.sc`), so use plain `.bgeo` to open a file in Houdini; Houdini was not installed to test against. See [docs/BGEO.md](docs/BGEO.md).

![BGEO: a mixed quad and triangle mesh imported from a .bgeo file into the File SOP, with its points listed in the spreadsheet](docs/shots/bgeo/bgeo-1440x900.png)

Terrain nodes build and erode heightfields: Heightfield Noise (Perlin, Simplex, Worley), Heightfield Pattern (cone, ridge, island falloff, ramp), Heightfield Blur, Heightfield Adjust, Mask by Slope, Mask by Height, Mask by Curvature, Hydraulic Erosion, Thermal Erosion, Slump, Heightfield to Mesh and Scatter on Heightfield. Scatter feeds Copy to Points to place trees on flat ground and rocks on steep slopes.

Heightfield sculpting: the Heightfield SOP holds a sculpt layer stack in its Sculpt layers parameter (a Base layer plus named layers with opacity, Add / Multiply / Max / Mix blend and painted mask layers) and cooks it as a real grid with a `height` attribute that feeds erosion, noise and remap nodes. Brushes are Draw, Smooth, Flatten, Erase, Terrace, Noise and Mask with radius, strength, falloff, symmetry (X, Z or XZ mirror) and terrace steps. The Scene View **Sculpt** tool paints the selected Heightfield while dragging over the terrain, draws brush cursor rings with the falloff ring and mirrored copies, shows a Sculpt layers window and records one undo step per stroke.

Vellum cloth: the Vellum SOP solves structural and bend links with substeps and iterations and adds stitch (sew two edge groups with strength and search distance), tearing (a threshold that breaks links and stitches and writes the `broken` attribute and the `tear` point group back), plasticity (rest length grows under strain and persists across frames while stiffness falls off) and self-collision (thickness, skip distance and a spatial hash broad phase). The same controls are on the node, in the CLI (`stream vellum`) and in the MCP tool `stream_vellum_sim`.

Cloth and fluid simulation nodes: Cloth Grid, Cloth Pin, Cloth Solve and Wind build position-based cloth with pin sets, wind with simple noise, and collision against a ground plane and a sphere. Fluid Source, Fluid Solve, Fluid to Points and Fluid Surface build an SPH fluid with a box container, viscosity, surface tension and an isosurface mesh. Both solvers are deterministic for a seed, follow the frame range, and write and resume per-frame cache files for playback.

Fracture and rigid body nodes: the Fracture SOP builds Voronoi cells from scattered seed points inside the input geometry (piece count, seed, jitter, clustering, impact point and bias, minimum piece volume, optional cut plane with origin and normal). Each cell is clipped from the real mesh; interior cut faces carry a `shop_materialpath` material, and Repair cells fills open boundary loops and removes degenerate triangles. Output is one merged mesh or packed fragments (one packed prim per piece with `name`, `piece`, `centroid`, `volume` and `pivot`). Fracture Configure writes Glue constraints with a breaking force for the pieces, so the Constraint Network and RBD Solve use them directly. Glue bonds neighbouring pieces, and RBD Solve gives every piece a mass from its volume, gravity, contacts against a Collision Ground plane and a sphere, restitution, friction and damping. Glue holds until a contact impulse or distance threshold passes. Fracture Points puts one point at each centroid.

The Constraint Network SOP writes constraints as geometry attributes the existing solvers read through input 2: Pin (hard lock to a target or rest position), Hinge (one axis with angle limits), Spring (stiffness and damping), Glue (break above an impulse or distance threshold and write `broken` back) and Soft (distance goal with stiffness falloff). RBD Solve and Cloth Solve both respect the constraints; no second solver is used. Settings save with the scene and edit in the Parameters pane.

The CVEX SOP compiles one VEX snippet once and runs it over input points, or over a second surface input when Run Over is Surface. A snippet reads and writes `@P`, `@N`, `@Cd`, `@A`, `@v` and `@up` (`@P` moves the points), and a surface run also supplies `@uv` and writes `@Cd` per surface point. It uses the same VEX parser and interpreter as every other node, shows `No error` or the error line in the parameter pane, and saves with the scene.

The Fur CVEX SOP runs one VEX snippet over Hair Guides ribbons or point curves, per point or per curve. It binds `@P`, `@N`, `@v`, `@freq`, `@curveu`, `@curveid`, `@ptnum`, `@npoints`, `@curvenum`, `@ncurves` and `@curveLength`, and writes `@P`, `@v`, `@furscale` (a scale along the curve) and custom attributes. It has Context, CVEX function (default `cvex_begin`), Group, Preserve Length and Seed parameters, supports named entry functions such as `fur_shader`, `disp_shader` and `surface_shader`, reports compile errors with line and column, and saves with the scene.

Curves, volumes and packed primitives: the Curve SOP builds real NURBS and Bezier curves from control points, order, closed state and divisions, draws the sampled curve with point handles, keeps one curve primitive with point and primitive attributes, and the Convert Curves SOP turns it into polygons (or a polyline), while Carve slices a curve span. The Volume SOP builds a dense scalar volume from a box or sphere with a named field, resolution, voxel size and a slice or box viewport preview, and the Volume IsoSurface SOP (marching tetrahedra) turns it into polygon geometry for the rest of the graph. Pack Geometry packs geometry into one primitive carrying a source geometry and a transform, with a Copies count for shared-source instances, Unpack Geometry expands it, Packed Transform edits the transform of a packed primitive, and `export --gltf` / MCP `stream_export gltf` writes glTF 2.0 with one instanced node per packed primitive and one shared mesh per source. All three types save and load in scene JSON and work in the browser build.

Cannot do: volume rendering (volumes preview as a slice or box and polygonize through IsoSurface), polygon soup repair, boolean or material-based fracture, Vellum shear, attach and friction constraints, whitewater or foam, piece-to-piece mesh collision (pieces use bounding spheres), or collision-aware hinge stops and joint motors beyond the point constraint goals.

![SOP network: a box twisted and painted, with the paint operator selected](docs/shots/sop.png)

![CVEX: a torus deformed and coloured by a CVEX snippet, with the node and its snippet in the parameter pane](docs/shots/cvex/1440x900.png)

![Fur CVEX: hair guides on a sphere bent by a sine of curveu and tapered with furscale, with the Fur CVEX parameters open](docs/shots/cvex-fur/1440x900.png)

![Fur CVEX headless render: the same bent and tapered fur scene](docs/shots/cvex-fur/headless.png)

![Terrain: a noise heightfield after hydraulic erosion, turned into a mesh, with trees scattered on gentle slopes and rocks on steep ones](docs/shots/terrain/slope_scatter.png)

![Cloth: a pinned cloth draped over a sphere and the ground](docs/shots/sim/cloth_drape.png)

![Voronoi fracture: a fractured wall of packed cells held by glue constraints and dropped onto the ground](docs/shots/fracture/fracture-dark-1440x900.png)

![Constraints: a fractured block glued by a Constraint Network and solved by RBD Solve, with the parameters open](docs/shots/sim-constraints/1440x900.png)

![Constraints headless capture: the same constrained sim rendered at frame 24](docs/shots/sim-constraints/headless.png)

### Attribute expressions, loops, data flow and help (v0.10.0)

**Attribute Expression** runs one VEX snippet per element with `chramp(t)` sampling an editable, visible Ramp parameter. VEX writes strings, dictionaries and arrays, and the Geometry Spreadsheet shows every column with its type (`str`, `dict`, `f32[]`, `vec3[]`, `str[]`, `int`, `f32`, `vec3`). Attribute Create stores a Description as metadata; **Attribute Cast** converts any column between eight types on any class; **Group Expression** builds point, primitive, vertex and edge groups from a VEX condition and the spreadsheet draws each group column with the same colour as the Scene View overlay, a member count and a dot per member. Parameter expressions show in place of the control and re-evaluate on every cook. See [docs/ATTRIBUTES.md](docs/ATTRIBUTES.md).

![Attribute Expression: a ramp-coloured surface with the VEX snippet and ramp editor open](docs/shots/data-depth/data-depth-dark-1440x900.png)

![Group Expression: primitive groups in the Geometry Spreadsheet with colour dots, counts and typed columns](docs/shots/group-expr/group-expr-dark-1440x900.png)

**For-Each** and **Block Begin / Block End** run loops over pieces or iterations, feedback chains and compile blocks with iteration metadata and nested subnet prefixes. In the app loops run in batches, show progress in the status bar and can be cancelled. **Switch**, **Blend**, **Time Shift**, **Cache**, **Merge**, **Null**, **File** and **Object Merge** cover the data flow workflows; every missing input reports a clear message under the node's parameters and in the status bar. See [docs/LOOPS.md](docs/LOOPS.md).

![For-Each: three iteration copies of a grid fanned out by @iteration in the child network](docs/shots/loops/loops-dark-1440x900.png)

![Data flow: Grid and tile through Transform, Null, Blend, Time Shift, Cache and Switch](docs/shots/data-flow/data-flow-dark-1440x900.png)

Every node has operator and parameter help: hover any parameter, read the **Operator Help** card with the node version, or open **Help → Help Browser…** to search operator and parameter documentation. The **Presets** list applies and saves reusable parameter presets, **Network options → Recipes** applies and saves reusable node fragments, and old scenes migrate their parameters on load. A guard test fails if any node or parameter has no help. See [docs/HELP.md](docs/HELP.md).

![Help, presets and parameter docs in the Parameters pane for Blend](docs/shots/help-recipes/help-recipes-dark-1440x900.png)

### Voronoi fracture, Vellum cloth and heightfield sculpting (v0.11.0)

**Voronoi fracture.** The Fracture SOP clips Voronoi cells from a closed mesh with jitter, clustering, impact bias, cut-plane restriction, an interior `shop_materialpath` and cell repair, and outputs one merged mesh or packed fragments (`name`, `piece`, `centroid`, `volume`, `pivot`). Fracture Configure generates Glue constraints with a breaking force for the Constraint Network and RBD Solve. In the `fracture` docs scene a 12-cell terracotta wall is coloured through a Color node, glued, fractured and dropped onto the ground; weak glue bonds break on impact while the stronger ones still hold and show their magenta beads, with RBD Solve set to Convex hull collision.

![Voronoi fracture: terracotta pieces of a fractured wall resting on the ground with magenta glue beads between the remaining strong bonds and the RBD Solve parameters open](docs/shots/fracture/fracture-dark-1440x900.png)

**Vellum cloth.** Stitch, tearing, plasticity and self-collision on the Vellum SOP, with the same controls in the CLI and MCP. In the `vellum-cloth` docs scene two 9 x 9 panels hang from a pinned top row; the facing columns are stitched, the low tear threshold snaps the seam and the right panel drops away while the left panel stays hanging.

![Vellum cloth: the left panel hangs intact while the right panel tears off the stitched seam and falls](docs/shots/vellum-cloth/vellum-cloth-dark-1440x900.png)

**Heightfield sculpting.** The Heightfield SOP layer stack with Draw, Smooth, Flatten, Erase, Terrace, Noise and Mask brushes, painted in the Scene View with the Sculpt tool. In the `heightfield-sculpt` docs scene a base terrain carries a raised Ridge layer, a terraced Terraces layer and a painted mask, then cooks through thermal erosion and an Attribute Remap of its `height` attribute; the brush cursor rings, the Sculpt layers window and the Scene View stack HUD with layer order and mask coverage are in view.

![Heightfield sculpting: a layered terrain with a ridge and terraces, brush cursor rings on the surface and the Sculpt layers window](docs/shots/heightfield-sculpt/heightfield-sculpt-dark-1440x900.png)

### Spline patches, curves, subdivision and a sharp viewport (batch 12)

**Scene View sharpness.** The live CPU preview overlay now renders at the Scene View pane's physical pixel size (`panes::preview_render_size`: pane points x `pixels_per_point`, width capped at 2048, aspect kept) instead of a fixed 240 px wide buffer, so shaded VEX materials, baked textures and curves stay sharp at 100 %, 125 % and 150 % display scaling; while the camera moves it draws a half-size draft (240 to 512 px wide) and switches to the full size 0.18 s after it settles. The browser build keeps the canvas backing store at CSS size x `devicePixelRatio` (`web.rs::keep_canvas_sharp`), so the page is sharp at browser zoom; headless Chromium reported a 1600 x 1000 backing store for a 1280 x 800 page at 125 % and 1920 x 1200 at 150 %. Shots in `docs/shots/viewport-hidpi/`.

![Scene View live preview before the fix: the 240 px buffer upscaled and blocky](docs/shots/viewport-hidpi/before-dark-1440x900.png)

![Scene View live preview after the fix: the same view rendered at the pane's physical pixels](docs/shots/viewport-hidpi/after-dark-1440x900.png)

![Browser build at 125 % zoom: the baked cube stays sharp](docs/shots/viewport-hidpi/after-browser-dark-1280x800-zoom125.png)

**Spline patch modelling (issue #46).** Three new SOPs: **Spline Primitives** (Square, Circle, Triangle, Pentagon, Grid 3 x 3, Star, Line), **Spline Network** (control points plus `spline` curve prims through them) and **Spline Patches**, which fills every closed 3, 4 or 5-sided loop with a live preview patch (`Divisions` 1 to 12) that follows the curves and, with **Freeze** on, turns patches into logical polygon surfaces and splines into polyline edges; frozen patches are real n-gons in the Geometry Spreadsheet. In the Scene View the **Spline Pen** tool places lone points and draws pen curves through placed or new points as editable control points (click the first point or press Enter to finish, Esc cancels), and the **Curve** tool drags, adds and Shift-clicks away controls; each edit is one undo step. Shots in `docs/shots/{spline-draw,spline-preview,spline-frozen}/`.

![Spline Pen: points placed, pen curves drawn through them and the Spline Network node](docs/shots/spline-draw/spline-draw-dark-1440x900.png)

![Spline Patches live preview: 4, 3 and 5-sided patches following the curves](docs/shots/spline-preview/spline-preview-dark-1440x900.png)

![Spline Patches frozen: logical polygon surfaces listed in the Geometry Spreadsheet](docs/shots/spline-frozen/spline-frozen-dark-1440x900.png)

**Curve Edit.** One **Curve Edit** SOP (`src/sop_curve_tools.rs`) with 14 operations: Draw, Edit, Append, Extend, Close, Join, Reverse, Resample, Smooth, Refine, Carve, Trim, Project and Convert to Polygons. Each operation has its real parameters (Points, Closed, Segments, First, Last, Iterations, Strength, Tolerance, Length, Axis, Plane), open and closed curves are handled per operation, and point, primitive and detail attributes and groups are kept where the elements survive. Shots in `docs/shots/curve-tools/`.

![Curve Edit: a smoothed and a carved wave beside the polygon surface converted from a closed square](docs/shots/curve-tools/curve-tools-dark-1440x900.png)

**Subdivision workflows.** The **Subdivision** SOP (`src/sop_subdiv.rs`) supports Catmull-Clark and Loop, 1 to 6 iterations, Subdivided or Limit output, vertex and edge crease groups with crease weights, open borders, triangles and n-gons with logical polygons kept. The Scene View Display is Smooth, Cage or Smooth + Cage, and `[` / `]` refine the displayed node live while the pointer is over the Scene View (one undo step per key press). Shots in `docs/shots/{subdivision-cage,subdivision-smooth}/`.

![Catmull-Clark subdivision with Smooth + Cage display: the smooth surface inside the control cage](docs/shots/subdivision-cage/subdivision-cage-dark-1440x900.png)

![Catmull-Clark limit surface in Smooth display](docs/shots/subdivision-smooth/subdivision-smooth-dark-1440x900.png)

### Sparse VDB volumes (OpenVDB) (v0.14.0)

**Sparse volume data.** VDB grids are real OpenVDB float volumes stored sparsely as 8x8x8 leaves and constant 8/128/4096-voxel tiles with background values, active masks, transforms, grid names and metadata. **VDB from Polygons** builds a narrow-band level set or a fog volume from a mesh or point cloud; **VDB Combine** does Union, Intersection, Difference, Sum and Max; **VDB Smooth**, **VDB Resample** and **VDB Activate** filter, resample and fill grids; **Convert VDB** meshes a level set watertight at an iso value or builds a grid from polygons. `.vdb` files are written in the OpenVDB file format (file version 224, 5_4_3 tree, metadata, AffineMap; zlib, active-mask and Blosc files are read) through the **File** SOP and **File > Export VDB…**, so Houdini and Blender open what Stream writes. The Scene View, browser view and still renderer draw fog volumes and level sets as an iso-surface with coloured slice planes, and VEX `volumesample` / `volumegradient` read the grids ([docs/VDB.md](docs/VDB.md)).

![VDB: a smoothed torus level set with the iso-surface, blue/amber slice planes and the VDB from Polygons parameters](docs/shots/vdb-volume/vdb-volume-dark-1440x900.png)
### Point clouds and spatial queries (v0.14.0)

**Point cloud data.** Point clouds are first-class geometry: points with a position, colour (`Cd`), normal (`N`), size (`pscale` or a `psize` column) and any number of float, vector, int and string attribute columns, with no polygons. Six SOPs work on them: **Point Cloud** (seeded Sphere, Box or Grid points, or converts an input's points to a cloud), **Point Cloud Scatter** (area-weighted scatter over the polygons of the input), **Point Cloud Filter** (Density and neighbour count inside a Radius), **Point Cloud Merge** (2 to 8 clouds with the union of their columns), **Point Cloud to Points** (drops the cloud payload and adds an `id` column) and **Attribute from Point Cloud** (transfers attributes from another cloud by nearest point or by a falloff-weighted average within a Radius and Max points). A `.ply` reader and writer (ascii and binary little-endian write; ascii, little-endian and big-endian read) and a documented `.pcf` Stream point cloud format round-trip the data; `stream export scene.json --ply` / `--pcf` and the MCP `stream_export` tool write them. See [docs/POINTCLOUD.md](docs/POINTCLOUD.md).

![Point clouds: a 700-point scatter over a sphere coloured by attribute transfer from a bright core cloud, with the Attribute from Point Cloud parameters](docs/shots/point-cloud/point-cloud-dark-1440x900.png)

**Spatial queries and point drawing.** A k-d tree over the positions answers nearest point, K nearest, radius search, neighbour count and average position in a radius, tested on 1,000,000 points. VEX adds `pcfind`, `nearpoints`, `pcfind_radius` and the `pcopen` / `pcnumfound` / `pcimport` / `pcclose` handle family; Python/HOM adds `Geometry.nearestPoint`, `nearestPoints`, `pointsInRadius`, `neighbourCount` and `averagePosition`; the Attribute from Point Cloud SOP transfers attributes by nearest point or a falloff-weighted average of the points within Radius. The Scene View (desktop and browser) and the CPU still renderer draw point clouds as small lit coloured octahedra sized by each point's size; clouds above 60,000 points are stride-sampled.
### Hair and fur grooming (v0.14.0)

**Groom SOPs.** **Hair Grow** grows guide curves from a surface (or one guide per point cloud point) with Density, Length, Length variance, Lift, Droop and taper Width, and writes per-point `width`, `rootuv`, `guide` and `hair` attributes on the `curveid`/`curveu` curve layout. **Hair Comb**, **Hair Brush** (Push, Pull, Smooth), **Hair Clump** (Clumps, Strength, Falloff, Shape), **Hair Frizz** (seeded Perlin noise along each guide), **Hair Width** and **Hair Interpolation** (adds strands up to the hair count from the root UV) act on whole guides with a mask attribute and point group support. **Hair Cache** saves the guides and interpolated strands to a `.groom` file with a checksum and loads them back with the scene on reopen; the browser build keeps the cache in memory for the session. In the Scene View, the browser view and the `--render` headless renderer, `src/groom.rs` expands the curves into thin ribbons shaded through the Fur CVEX path, so the `hair-groom` docs scene draws 4,200 warm golden strands on a combed and clumped fur ball ([docs/GROOM.md](docs/GROOM.md)).

![Hair and fur grooming: a fur ball of golden shaded strands grown, combed, clumped and interpolated with the Hair Clump parameters and the groom node graph](docs/shots/hair-groom/hair-groom-dark-1440x900.png)

### DOP (Dynamic Operators)

A rigid-body and particle simulation network. Objects fall under gravity, collide with colliders, and settle. Microsolvers run in order, including a VEX Microsolver that runs over points, primitives or volume voxels: a volume run binds each dense field as `@density` (and other field names), reads `@P` as the voxel centre and writes edited or new fields back to the volume; objects without volumes still report the original error. State can be resumed from a cached frame.

Cannot do: soft bodies, fluids, cloth, or a real solver farm.

![DOP network: a box dropped by a rigid-body solve, at rest at frame 24](docs/shots/dop.png)

### POP (Particle Operators)

A particle system. The POP library has real nodes with parameters, group fields and defaults: POP Source (birth rate, impulse, life, life variance, seed), POP Force (gravity, drag, wind with noise, vortex), POP Attractor (strength, falloff, kill radius), POP Collision (ground plane and object colliders, bounce, friction, `stuck` on hit), POP Replicate, POP Color, POP Sprite and POP Kill (group, life or expression), plus the existing birth, emit, age, group, wrangle and VOP nodes. Each node appears in the POP pane Add node menu, saves and loads with the scene, and runs in the per-frame chain. Particles carry age, life, group, position, `Cd`, `pscale`, `alpha`, `sprite`, `replicated` and `stuck`. Source and collision volumes are carried on the POP state: a Wrangle or VOP snippet reads each field as a particle float binding (`@density`) and through `volumesample("density", @P)`.

Cannot do: POP groups driven by VEX, or POP networks inside DOPs as full solvers.

![POP network: a grid emitter and its particle solve at frame 24](docs/shots/pop.png)

![POP library: Source, Force, Attractor, Replicate, Collision, Color, Sprite and Kill active in one chain with a particle result](docs/shots/pop-library/1440x900.png)

### FEM (Finite Elements)

Tetrahedralizes a mesh, then applies pin, gravity, elastic and integrate solvers over substeps. Reports tets, nodes, pinned count and displacement.

Cannot do: fracture, plasticity, or tet mesh import from an external mesher.

![FEM network: a falling cube deformed by the solve at frame 24](docs/shots/fem.png)

### VOP (VEX Operators)

A visual dataflow network that compiles to VEX. Built-in nodes cover math, noise, ramps, attribute reads and writes, light nodes (colour, intensity, position, direction, shadow) and shading nodes (Lambert, specular, Fresnel, bump, displace on surface, illum loop). Texture reads a real image file, and Volume Sample reads a named field from a real dense Volume SOP. The compiled kernel runs over points, primitives or vertices. The VOP pane is a node canvas with typed ports, curved wires, click-to-wire, undo/redo, 10-unit grid snap, alignment guides, Shift+drag marquee add, copy/paste/duplicate and keyboard shortcuts, covered by a live browser test that presses the real keys. **Compile to VEX** in the pane toolbar compiles the selected network and shows the readable VEX source in a read-only panel with a **Copy** button, or a clear error naming the node it cannot compile. All 45 VOP node kinds compile to VEX; no VOP node falls back to a separate interpreter, because the VOP cook runs the compiled VEX through the shared VEX engine (which is itself interpreted). The desktop app and browser build share the same path (`?pane=vop-vex` opens the scene with the panel in the browser).

Cannot do: arbitrary VEX snippets beyond the node set, sparse VDB volumes, multi-light loops, VEX in every context, or native compiled VEX code.

![The finished VOP canvas with light and shading nodes, a real Volume Sample and a file Texture](docs/shots/vop-finish/1440x900.png)

![The compiled VEX source panel for a VOP network, dark 1440x900](docs/shots/vop-vex/vop-vex-dark-1440x900.png)

![The compiled VEX source panel for a VOP network, light 1280x800](docs/shots/vop-vex/vop-vex-light-1280x800.png)

### CHOP (Channel Operators)

Builds channels over the timeline: Constant, Wave (sine, square, triangle, saw with period, amplitude, offset and phase), Noise, LFO, Math (add, multiply, sine, clamp, fit range), Lag, Limit, Slope, Trigger, merge, Channel Rename, Switch, Resample, Animation, VEX and Export. The CHOPs pane graphs every output channel with a frame cursor and channel list. Export nodes drive `node.parameter` (or `.x`/`.y`/`.z`) on SOP nodes each frame; the parameter shows its export and removing the export gives it back its own value. Channels save in scene JSON under `channels`. Drive it with `stream chop scene.json --list|--eval <frame>|--export box1.size.x|--unexport box1.size.x [--save]`, MCP tools `stream_chop_list`, `stream_chop_eval`, `stream_chop_export`, `stream_chop_unexport`, or Python `hou.ChopNet` helpers (`channelNames()`, `channel()`, `eval()`, `export()`, `clearExports()`). See [docs/CHOPS.md](docs/CHOPS.md) and [docs/CONTROLS.md](docs/CONTROLS.md).

Cannot do: Clip, Trim, Count, audio or MIDI input, or a full channel editor.

![CHOPs pane: wave, LFO and constant channels graphed with the channel list and export](docs/shots/chops/1440x900.png)

### LOP (Lighting Operators)

A USD stage description. Primitives, lights, cameras, materials and variants are authored and flattened to a USDA file. A small prim list and property editor sit beside the graph.

Cannot do: binary USD, variants beyond simple ones, or a full Solaris-style context.

![LOP network: a stage with a floor and a transformed block, with the flattened prims](docs/shots/lop.png)

### COP (Compositing Operators)

An image context. Render renders any SOP node with the CPU renderer into the network; File loads a PNG; Ramp, Color, Noise, Constant, Blur, Sharpen, Composite (over, add, multiply, screen, with an optional mask), Crop, Resize, Transform, Merge, VEX Generator and VEX Filter cook real RGBA float buffers with their own resolutions. The COPs pane previews the output image with every node's live thumbnail and writes it as PNG with **Write PNG**; `stream cop cook scene.json --out file.png` and MCP `stream_cop_cook` do the same headless. The network saves in scene JSON.

Cannot do: GPU COPs, EXR, deep images, or time-dependent compositing beyond frames.

![COPs pane: rendered torus and VEX ring composited with live node thumbnails and the output PNG field](docs/shots/cops/1440x900.png)

### MAT (Material Operators)

Compiles a material description (principled BSDF, texture, emission, alpha) to a shader record the viewport and the renderer consume. A Material Network can hold a Graph, a VEX Surface or a VOP Network; the VOP Network adds a **Texture** VOP that reads real PNG/JPG files and data-URI/base64 images (browser-safe), with `uv`/`uv2` selection, repeat/clamp/mirror wrap, tiling, offset and tangent-space normal-map mode, and a **UV** VOP; the **UV Texture SOP** writes `uv`, `uv2`, `tangent` and `bitangent`. The renderer, Scene View overlay, material preview and VOP canvas thumbnail show the same image; a missing image gives a clear error and a magenta placeholder. `stream shader export scene.json --mtlx out.mtlx` exports the used nodes, image references and surface; glTF/GLB export embeds the texture images with UV sets and a normal map. See [docs/TEXTURES.md](docs/TEXTURES.md).

Cannot do: MaterialX import, IOR glass, subsurface, or OSL.

![Material Network: the default checker and principled material preview](docs/shots/mat.png)

![Textured material network with a checker file texture, the VOP canvas thumbnail and the shaded sphere](docs/shots/textures/canvas-1440x900.png)

![Rendered textured sphere](docs/shots/textures/surface-1440x900.png)

### Light types and light linking

Light and Light Object nodes now cover real **Area** lights (**Rect** or **Disk** with editable width and height), **Spot** lights with cone angle, **Penumbra** and **Falloff**, and **Intensity units** of Intensity, Watts or Lumens (`683 lm = 1 W`). Each light also has **Include** and **Exclude** node-pattern fields: comma-separated names with `*` and `?` wildcards (exclude wins; empty include lights everything). The graph bakes one mask bit per light into a `light_link_mask` point attribute, so the CPU renderer, path tracer, VEX material preview and wgpu Scene View all skip unlinked lights. Scene JSON keeps old defaults; `stream lights`, `stream parm`, MCP `stream_light_link` and `stream_set_parm` edit the fields and choice labels. See [docs/LIGHTS.md](docs/LIGHTS.md).

![Environment light with map controls and sky/sun shading](docs/shots/env-light/env-light-1440x900.png)

### HDR environment lights

Environment lights load equirectangular **Radiance `.hdr`** and **OpenEXR `.exr`** maps. Each Light and Light Object node gains **Env map**, **Env intensity**, **Env rotation** (heading in degrees) and **Env tint** parameters after the existing fields, so the light linker and older scene JSON keep working. **Load map…** opens a prompt on desktop and the file picker in the browser build; picked files become inline references in the browser and survive save/load. The map builds a 2D luminance importance-sampling table on load (marginal row CDF and per-row column CDF), and the CPU path tracer combines environment next-event estimation with diffuse BSDF sampling through MIS, so diffuse surfaces converge cleanly. The viewport, material preview and direct renderer show simple sky/sun shading from the map, with the sun direction taken from the brightest texel so it matches the render. Missing or broken files show the error in the Parameters pane and `stream render` warns, while the light keeps its Color/Intensity fallback. `stream lights` edits the fields with `--env-map`, `--env-intensity`, `--env-rotation` and `--env-tint`. See [docs/LIGHTS.md](docs/LIGHTS.md).

![Path-traced environment-lit sphere on a floor](docs/shots/env-light/render.png)

### Depth of field and motion blur

Thin-lens depth of field uses **Focus distance**, **F-stop**, focal length and sensor width; the camera samples a jittered lens disk and converges as samples rise. **Shutter** and **Motion samples** evaluate the graph at sub-frame times, so keyed Transform and other node motion smears inside the shutter while a static scene costs no extra renders. Controls live on the Camera node, in the Render pane's Camera Effects group and on the Render ROP, with scene JSON `render` defaults, `stream render --focus-distance --f-stop --shutter --motion-samples`, and MCP fields of the same names. See [docs/RENDER.md](docs/RENDER.md).

![Camera node: Focus distance and F-stop](docs/shots/camera-effects/camera-1440x900.png)

![Render pane: Camera Effects controls](docs/shots/camera-effects/render-1440x900.png)

### Render output, sequences, EXR and AOVs

`stream render scene.json --frames 1-10 --format exr --aov normal,depth` renders stills and frame sequences. The pure-Rust EXR writer (`src/exr.rs`) emits uncompressed scanline 16-bit half and 32-bit float files with no native dependency, so the browser build writes EXR too. Output patterns accept `$F4`, `$F` and `####`; a start/end/step range resumes by skipping existing frames unless overwrite is on and prints one progress line per frame. AOVs (`normal`, `depth`, `position`, `object_id`, `albedo`) go into the beauty EXR as layer channels or into one file per AOV. The **Render ROP** pass-through node stores those settings in the scene, the **Render** pane shows and runs them, and MCP `stream_shot` / `stream_render` take the same fields. See [docs/RENDER.md](docs/RENDER.md).

![Render pane: output pattern, frame range, EXR precision and AOV picks](docs/shots/render-output/render-pane-1440x900.png)

### TOP (Task Operators)

A PDG-style work-item graph. Geometry builds SOP nodes and writes OBJ files, Render renders SOP nodes to PNG with the CPU renderer, File makes one work item per file on disk, and Wedge, Merge and Partition move attributes downstream. A local scheduler runs dependency-ready items on a worker count, reports waiting/cooking/done/failed/cached states, skips items by cook key and writes a log. Cook it headless with `stream top cook scene.json --workers 4 --cache <dir>`, or from MCP.

Cannot do: PDG Python, feedback loops, per-item priorities, retries or cascade limits. Render jobs use the local render farm below.

![TOP network: items, attributes, states and run controls](docs/shots/tops/1440x900.png)

### Local render farm and Queue pane

A local render farm queue with jobs, frame chunks, priorities, dependencies, pause, resume, cancel and retry. `stream farm serve --port 8765` runs an in-memory HTTP/1.1 JSON server over TCP; `stream worker --server host:port` claims chunks, renders their frames with the headless CPU renderer (PNG, EXR or JPG) and reports files or errors back. `stream farm submit`, `list`, `status`, `pause`, `resume`, `cancel` and `retry` drive the queue from the CLI, and MCP adds `stream_farm_submit`, `stream_farm_list`, `stream_farm_status`, `stream_farm_pause`, `stream_farm_resume`, `stream_farm_cancel` and `stream_farm_retry`. The **Queue** pane shows jobs and chunks with state, priority, dependencies, attempts, workers and errors, submits the current scene and sends the job actions. The browser build has a local in-browser queue with the same job and action controls, but no TCP server or workers. Jobs embed their scene JSON; the queue is in memory, has no authentication or TLS, and has no heartbeats or automatic reclaim of chunks from dead workers. See [docs/FARM.md](docs/FARM.md).

![Queue pane: farm jobs with state badges, chunks, workers and queue actions](docs/shots/farm/farm-1440x900.png)

## What it does today

- 325 parity audit rows, 188 Done, 126 Missing and 11 Partial.
- 1,922 tests passing, 3 ignored (`cargo test --locked`, 2026-12-30).
- 25 panes.
- Python panels: script-built UI tabs with 13 widget calls, scene context, error panes and saved layouts, plus two examples.
- HScript: `stream hscript -c` or a script file, and the Console pane, with `opset` re-cook, variables, expressions, `if`/`foreach`, `exread`, `source` and line-numbered errors, in desktop and the browser build.
- Compile to VEX: the VOP Network toolbar shows the compiled VEX source of the selected network in a read-only panel with a Copy button, or a clear error naming the failing node; a parity test checks the compiled VEX and the VOP cook agree within 1e-5 on the same geometry and bind; desktop and browser shots in `docs/shots/vop-vex/`.
- VOP canvas finish: light VOPs (colour, intensity, position, direction, shadow) and shading VOPs (Lambert, specular, Fresnel, bump, displace on surface, illum loop) compile to VEX; Texture reads a real image file and Volume Sample reads a real dense volume from a Volume SOP; undo/redo (64 steps per canvas), 10-unit grid snap, alignment guides, Shift+drag marquee adds to selection, and live Ctrl+A/C/V/D, Ctrl+Z/Y, Delete, F frame and Home fit shortcuts in the desktop and browser builds.
- 184 shelf tools across 14 tabs, plus the New shelf with all 588 node kinds (288 primary entries and 300 breadth presets; 584 geometry SOPs).
- Scene View sharpness: the live CPU preview overlay renders at the pane's physical pixel size (100 %, 125 % and 150 % display scaling) with a half-size draft while moving and the full size after 0.18 s, and the browser build keeps the canvas backing store at CSS size x `devicePixelRatio`; the wgpu Scene View and the CPU still renderer draw spline and curve primitives (`Geometry::display_curves`). Shots in `docs/shots/viewport-hidpi/` and `docs/shots/uv-bake/`.
- Spline patch modelling: Spline Primitives (Square, Circle, Triangle, Pentagon, Grid 3 x 3, Star, Line), Spline Network and Spline Patches SOPs (`src/sop_spline.rs`) with a live 3, 4 and 5-sided patch preview (`Divisions` 1 to 12) and Freeze to logical polygon surfaces and polyline edges; the Spline Pen tool places lone points and draws pen curves through them as editable control points, and the Curve tool drags, adds and removes controls. Shots in `docs/shots/{spline-draw,spline-preview,spline-frozen}/`.
- Curve Edit SOP (`src/sop_curve_tools.rs`): one node with 14 curve operations (Draw, Edit, Append, Extend, Close, Join, Reverse, Resample, Smooth, Refine, Carve, Trim, Project, Convert to Polygons), open and closed handling, point, primitive and detail attributes and groups kept where elements survive. Shots in `docs/shots/curve-tools/`.
- Subdivision SOP (`src/sop_subdiv.rs`): Catmull-Clark and Loop, 1 to 6 iterations, Subdivided and Limit output, vertex and edge crease groups with weights, open borders, triangles and n-gons with logical polygons kept; Smooth, Cage and Smooth + Cage display and `[` / `]` interactive refinement in the Scene View. Shots in `docs/shots/{subdivision-cage,subdivision-smooth}/`.
- Polygon SOPs: PolyExtrude, PolyBevel, PolyBridge, PolySplit, PolyCut, PolyCap, PolyDoctor, PolyDraw (draw polygons on the construction plane, also an interactive Poly Draw viewport tool), PolyFill (logical n-gon fill or triangle fan), PolyFrame (N/tangentu/tangentv frames from normals or an edge), PolyExpand2D (offset region with plane and walls), PolyPath (walk points or edges with divisions) and PolyKnit (bridge curves into quads) are real SOPs with their full parameter sets, logical polygons kept, groups (`side`, `front`, `cap`, `cut`, `border`) and PolyDoctor report attributes; PolySplit and PolyCut have a viewport plane gizmo (one undo step per drag). Shots in `docs/shots/{poly-tools,poly-edit}/`.
- UV toolset: UV Project (planar, cylindrical, spherical, camera, Box with a 3 x 2 face atlas, Cut seam with seam angle, seam group and seam cutoff), Auto Seam (writes the persistent `seams` edge group), Unwrap (LSCM with angle fallback, or Geodesic sphere for a 2:1 pole-to-pole strip), Flatten, Relax, Smooth, Stitch, Transfer, Layout (Even texel density or Normalize islands), UDIM Tiles (Tiles U x Tiles V up to 10 x 10, 1001+ numbering, per-tile glTF materials), UV Noise (Perlin or Worley noise per axis), Texture Border (border quads around UV islands with segments and group selection) and Material Assign (per-face `shop_materialpath`, `texture` and `uvset` attributes, split into glTF primitives and textures on export); multiple UV sets (`uv`, `uv2` and more) are listed and switchable in the UV View and picked by UV nodes; UV Bake bakes Base Colour, tangent-space Normal, Ambient Occlusion or Curvature maps into a 256-4096 texture with padding and writes PNGs beside the exported model. The UV View is a selectable 2D layout with coloured islands, click selection, a UV set picker, the 1001+ tile grid and a footer readout; the Scene View shows the active UDIM tile badge and the baked texture on the model. See [docs/UV.md](docs/UV.md). Shots in `docs/shots/{uv-tools,uv-distortion,uv-unwrap,uv-noise,udim,uv-bake,uv-sets}/`.
- Attributes: Attribute Create, Adjust, Copy, Transfer (nearest point, nearest surface, by distance with falloff), Promote, Blur, Noise, Visualise, Delete, Rename, Swap, Combine and Remap keep dictionary, integer and array types through every node; Delete, Rename, Swap, Combine and Remap take wildcard patterns, rename modes, swap pairs, combine operations and regex remap ranges with groups. Attribute Visualise colours the viewport and draws its name, palette and range legend in the Scene View. Shots in `docs/shots/attributes/` and `docs/shots/attribute-ops/`.
- Groups: Group Create, Group Combine (union, intersection, difference on all four classes), Group Expand, Group Shrink, Group Promote, Group Transfer and Group Delete work on point, vertex, edge and primitive groups in `src/sop_groups.rs`; Group Expand and Shrink take a Class choice (Guess, Point, Primitive, Vertex, Edge) and Shrink removes entities touching boundary points. Group visualisation is a scene toolbar toggle that overlays coloured group members for all four classes in the Scene View with a legend card listing up to eight groups and their class. Shots in `docs/shots/groups/`.
- VEX struct methods and volume bindings: structs can declare methods (`float twice() { return mass * 2.0; }`) that read and write fields and `this`, return values and use parameters; the bytecode VM calls the same method path as the interpreter, with parity tests for results and errors. Volume bindings run VEX over every voxel of a dense Volume SOP: fields bind as `@density` and other names, `@P` is the voxel centre, writes go back to the existing grid and writes to new names create new fields; DOP VEX Volumes, POP VEX source/collision volumes and `hou.vex(snippet, geometry, run_over)` in Python/HOM use it. `hou.vex` and `Geometry.vex()` return a cooked Geometry for points, vertices, primitives, detail or volumes, and raise `hou.OperationError` on a VEX error. Shots in `docs/shots/vex-gaps/`.
- One cook of the whole graph: 0.08-0.11 ms (CHOP bench).
- COP image cook: about 405-561 ms for a 4K image.
- DOP: 4 rigid objects, 120 frames: 0.07-0.14 ms total.
- LOP: a 10 node graph and a flatten of 100 prims.
- New docs shots are 1440x900 and 1280x800; older network shots are 1600x900.

## Theme

Stream uses the [OpenCodePers UI kit](https://github.com/opencodepers/opencodepers-ui) at commit `6c3377b` (v0.2.0 plus tighter density, Inter and scroll fixes) for its composable widgets, wrapped by Stream's own three-tier token engine in `src/tokens.rs`. Tier 1 holds the core scales: one neutral ramp, status ramps and the eight-hue Full Spectrum ramp, a 2/4 px spacing scale, radii, z-layers, motion curves and a dense/comfortable density scale. Tier 2 holds semantic roles: surfaces, ink, borders, focus ring, status pairs, category and data hues, elevation and density. Tier 3 holds one token group per primitive (button, input, select, checkbox, radio, switch, slider, stepper, segmented, tabs, table, property grid, split pane, drawer, flyout, badge, pill, tooltip, toast, dialog, colour, gradient, progress, toolbar).

Light and dark are the same tokens resolved for two modes; spacing, radii and control behaviour never change with the mode. `src/theme.rs` installs the kit palette from Stream's roles and maps Stream's dense step to the kit's 22 px Compact scale. Press `Ctrl+Shift+T`, or use Display → "Switch to light theme" / "Switch to dark theme". A browser tab reserves `Ctrl+Shift+T`, so in the browser build use the Display menu, or the Theme control in the Settings screen. The Settings screen adds a System setting that follows the OS/browser colour scheme. The app starts in the dark theme.

Typography is tokenised too: twelve roles (Display to Code) on bundled Source Sans 3 for UI and controls, Inter 4.1 remapped to tabular digits for numbers, micro-UI and data tables, and JetBrains Mono for code and paths, with explicit whole-pixel line heights, measured ellipsis truncation and pixel-snapped baselines.

A contrast test checks every text, status, spectrum and component pair against WCAG AA in both themes. A guard test fails if any widget module hard-codes a colour. A type test checks the scale, baselines, truncation and equal digit advances. The tables, rules and integration notes are in [docs/THEME.md](docs/THEME.md).

![Stream workspace in the dark theme](docs/shots/visual-system/tokens-main-dark-1440x900.png)

![Stream workspace in the light theme](docs/shots/visual-system/tokens-main-light-1440x900.png)

Primitives are tokenised and wired through the panels. `src/ui.rs` is Stream's primitive layer over the kit: text and code editors, number boxes, selects, checks, switches, radios, segmented controls, sliders with value boxes, steppers, badges, pills, property grids, a keyboard-navigable table, a drawer, flyouts, dialogs, toasts, a colour field with hex/RGB/Full Spectrum presets, and a gradient editor with keyboard stop editing. The node inspector, Queue, POP and DOP tables, COP Ramp, Display options drawer, file and render dialogs, Python panels and network notes use them; raw egui combo boxes, drag values, text edits, checkboxes and selectable values are gone from the panels (see [docs/THEME.md](docs/THEME.md)). Tests drive the primitive layer through `egui_kittest` (table keys, stepper clamping, slider/value box sync, colour flyout, gradient keys, drawer, dialog, toasts).

The **Workbench** pane (Windows → Workbench) is a live specimen of every primitive and state in the dark and light themes at the dense and comfortable densities; the browser opens it with `index.html?pane=workbench`. It has the same slim header as the Settings screen (title plus one Settings button) and groups its specimens under collapsible section headers — Colour, Typography, Inputs, Controls, Data and Feedback — in one even three-column grid per group with one cell width and one gutter (two toolbar gaps). Specimens separate by spacing and one thin rule instead of heavy boxes; every colour, size and radius comes from the Full Spectrum tokens, and a guard test refuses numeric spacing literals in `src/workbench.rs`.

The **Settings** screen (File → Settings…, Windows → Settings, the Settings button in the Workbench header, or `index.html?pane=settings`) follows the layout of a workstation Project Settings dialog: a slim title bar with "Stream Settings" and Reset to defaults, a narrow sidebar of single-line categories with the active item highlighted, and a right column that holds the search field, the selected category heading and its rows, and the Live preview section. The sidebar lists Appearance (theme, density, font scale), Colour (accent, success, warning, danger, info), Shape (corner radius, border weight), Spacing (toolbar gap, toolbar pad, row height, control height) and Components (button, toggle, tag and panel header style). Each row puts its label and one short help line on the left and its control on the right, with every control ending on the same right edge; each category is a collapsible section with a disclosure arrow (open by default), and Live preview is its own collapsible section below the rows. The search field filters both the sidebar categories and the rows below. The right pane scrolls on its own when its content is taller than the pane while the title bar and sidebar stay fixed, and the window frame never scrolls. The preview shows real components for the current tokens: buttons (Apply, Reset, Delete, Disabled), a text field, toggle and check, a select, tags and keys, colour swatches, three type roles and a sample panel header, so button, toggle, tag and panel-header styles, status colours and border weight show at once. At 150 % type on a 1280x800 window the right column splits into the settings rows and a three-column Live preview side by side, so the settings stay visible without scrolling. `--ui-shot settings` and `?pane=settings` still work; `--ui-shot settings-appearance|colour|shape|spacing|components|search|collapsed|font125|font150` and `--ui-shot workbench-gallery` render the docs states.

Each edit writes the token overrides (`components.toolbar`, the density scale, Tier 3 radii and component styles, the derived accent and status families and the type scale), saves, and reinstalls the theme, so the workspace, kit widgets and specimens follow at once. Desktop saves a versioned `settings.json` (version 1, under `STREAM_SETTINGS_DIR`, else `~/.stream/settings.json`); the browser saves the same JSON in `localStorage` under `stream.settings`. A default value is left out of the file, so the default JSON is still `{"version":1,"theme":"dark","density":"dense"}`; the new keys (`success`, `warning`, `danger`, `info`, `border_weight`, `button_style`, `toggle_style`, `tag_style`, `panel_header_style`) are optional and old files load unchanged. An older, newer, damaged or out-of-range file falls back to the defaults with a clear message in the status bar and at the top of the Settings right column. Corner radius reaches the kit widgets too: Stream vendors the pinned kit (`vendor/opencodepers-ui`, patched from `6c3377b`) and its theme carries the Tier 3 control radius and the derived overlay radius (base + 2), so buttons, inputs, selects, checkboxes, segmented bars and modals reshape with Settings; radius 0 gives square controls and radius 16 rounds them, and key chips stay at 2 px. Font scale reaches everything that carries text: the twelve type roles, kit text and icon metrics, the raw font helpers, icons, badges, pills and the chrome bar heights (`components.bars`), each clamped against the control height and text line so nothing clips at 75 % or 150 %. At 100 % the dense top menu bar is 24 px (30 px comfortable) and carries the compact workspace switch, so it is no longer taller than its content. Limits of the theme layer: no CSS export, and no high-contrast mode beyond the light and dark palettes. The audit of defects found and fixed is in [docs/AUDIT.md](docs/AUDIT.md); the working guide is [docs/DESIGN_SYSTEM.md](docs/DESIGN_SYSTEM.md).

![Regrouped Workbench gallery in the dark theme](docs/shots/visual-system/workbench-dark-1440x900.png)

![Regrouped Workbench gallery in the light theme](docs/shots/visual-system/workbench-light-1440x900.png)

![Settings screen, Appearance category, in the dark theme](docs/shots/visual-system/settings-appearance-dark-1440x900.png)

![Settings screen, Appearance category, in the light theme](docs/shots/visual-system/settings-appearance-light-1440x900.png)

![Settings screen, Colour category, in the light theme](docs/shots/visual-system/settings-colour-light-1440x900.png)

![Settings screen with the search filtering to Row height](docs/shots/visual-system/settings-search-dark-1440x900.png)

![Settings screen with the category section collapsed](docs/shots/visual-system/settings-collapsed-dark-1440x900.png)

![Settings screen at 125 % type (light theme)](docs/shots/visual-system/settings-font125-light-1440x900.png)

![Settings screen at 150 % type with the side-by-side preview (dark theme)](docs/shots/visual-system/settings-font150-dark-1440x900.png)

![Polygon tools: PolyExtrude, PolyBevel and a PolyCut plane gizmo](docs/shots/poly-tools/poly-tools-dark-1440x900.png)

![UV View: islands and seam edges](docs/shots/uv-tools/uv-tools-light-1440x900.png)

![UV distortion heat map with legend](docs/shots/uv-distortion/uv-distortion-dark-1440x900.png)

![Attribute Visualise: noise height painted with the Heat palette and legend](docs/shots/attributes/attributes-dark-1440x900.png)

![Attribute SOPs: Rename, Swap, Combine and regex Remap on the geometry attribute spreadsheet](docs/shots/attribute-ops/attribute-ops-dark-1440x900.png)

![UV unwrap: geodesic sphere chart, box projection and even texel-density layout](docs/shots/uv-unwrap/uv-unwrap-dark-1440x900.png)

![UV noise: Perlin noise on UVs with the UV layout view](docs/shots/uv-noise/uv-noise-dark-1440x900.png)

![UDIM tiles: 2 x 1 tile grid with tile 1002 selected](docs/shots/udim/udim-dark-1440x900.png)

![UV bake: VEX material baked to a 512 texture and shown on the model](docs/shots/uv-bake/uv-bake-dark-1440x900.png)

## What it cannot do yet

No farm scheduler, no PDG Python, no binary USD, no GPU COP, no Houdini Engine, no plugin SDK. Metaballs blends five implicit element shapes only (spheres, axis-aligned ellipsoids, capsules, planes and boxes), so other implicit shapes and arbitrary input meshes are not supported, and it carries no attributes or UVs onto the output; its quads are marching-cube loops, not an all-quad remesh. The geometry model is a sidecar behind the flat Geometry: edge groups are not first-class, cloning drops the shared handle, and HOM and VEX use the bridge. Polygon tools cover PolyExtrude, PolyBevel, PolyBridge, PolySplit, PolyCut, PolyCap, PolyDoctor, PolyDraw, PolyFill, PolyFrame, PolyExpand2D, PolyPath and PolyKnit. The UV toolset covers projection (including Box and seam control), auto seams, unwrap (LSCM and geodesic sphere), flatten, relax, smooth, stitch, transfer, even-texel-density layout, UV Noise, Texture Border, multiple UV sets, per-face Material Assign (material, texture and UV set attributes with glTF primitive splitting), UDIM Tiles (1001+, up to 10 x 10 / tile 1100) and UV Bake (Base Colour, tangent-space Normal, Ambient Occlusion and Curvature to PNG and glTF, 256-4096), with the selectable UV View (UV set picker) and UDIM tile badge; it has no cage-based or position bakes. Attribute operators cover Create, Adjust, Copy, Transfer, Promote, Blur, Noise, Visualise, Delete, Rename, Swap, Combine and Remap; composite, expression and type conversion are not in this batch. Python has a HOM subset with an interactive hython REPL, scene building and save/load in Stream scene JSON, vector and matrix maths, Python SOP, parameter expressions, startup scripts and custom Python panels (`stream.panels`), but no viewer states or `.hip` files. The viewport shot is the CPU view, not the GPU view. Materials are a 17 node shading graph plus a VOP Network with file textures, UV sets and normal maps, a VEX Surface, Displacement, Light and Shadow snippets, and MaterialX export but no MaterialX import. The Scene View CPU overlay draws textured VOP/VEX materials and VEX lights; the GPU viewport still uses fixed shading. Subdivision covers Catmull-Clark and Loop with one crease weight per edge or vertex group, a limit-surface output and a cage overlay for the displayed node, but it drops vertex and edge groups and array, string and dictionary columns, and it has no limit-surface editing or per-corner crease maps. Spline patches fill 3 to 5-sided closed loops at 8 segments per span when frozen, and the preview and Freeze drop the source primitive, point and detail attributes and groups; fills with more than 5 sides and NURBS patches are not implemented. Curve Edit has no fillet and drops vertex and edge groups. NURBS and Bezier surfaces cover curves, patches, conversion, revolution and skin loft with degrees 1 to 3 and analytical normals, but have no trims, birail, boundary, stitch, detach, extend, fillet or knot editing, and their tessellation is a regular quad grid. FEM does not fracture. Heightfield work is CPU side and has no interactive sculpt brush. Cloth has no self-collision and fluid has no whitewater or foam. Houdini `.hda` / `.otl` add-ons are read section by section (`stream addons sections <file>`: INDX indexes and gzip/cpio archives, including inflating `Contents.gz`) and their readable DialogScript and Contents sections become operator definitions with parameter templates (`stream addons params <file>`); binary `HouLC` contents, dynamic menus, baseparms and multiparms are reported, not executed. Readable assets install with `stream addons install <file>` (also MCP), list in the Add-ons pane and create nodes from the network Add menu; an add-on node passes its first input geometry through because its Contents child network is not cooked. The asset's Python runs in the same embedded Python runner as the Python SOP: `PythonModule`, `OnCreated`, parameter `script_callback` scripts and `OnParmChanged` run, and every section that is not run (`OnInputChanged`, HScript handlers, other handlers, all sections in the browser) is listed on the node. The browser keeps installed assets in memory for the page session and says so in the pane. HScript is a working subset (commands, expressions, blocks, loops, `exread`), not every Houdini textport command.

## Install and run

Build from source with Rust edition 2024:

```sh
cargo build --release
```

Run the GUI:

```sh
./target/release/stream
```

Open a scene file:

```sh
./target/release/stream scene.json
```

Take a still of a scene:

```sh
./target/release/stream --shot scene.json --frame 24 --out shot.png --size 1600x900
```

Other flags that exist: `--ui-shot <name> <png>` (add `--size WxH`, `--theme dark|light`, `--density dense|comfortable`, `--radius 0..16` and `--font-scale 75..150` for shot-only settings), `--lop-bench`.

## Drive it from a script

Stream has no window in these modes. They all use the same cook and export code as the GUI.

Cook the display node and print point and primitive counts:

```sh
stream cook scene.json --frame 24
```

Export as OBJ, USDA or bgeo:

```sh
stream export scene.json --frame 24 --obj out.obj
stream export scene.json --frame 24 --usda out.usda
stream export scene.json --frame 24 --bgeo out.bgeo
stream export scene.json --frame 24 --bgeo out.bgeo.sc
```

Set a parameter (add `--save` to write the file back):

```sh
stream parm scene.json --node "Box" --set size=2.0
stream parm scene.json --node "Box" --set size=2.0 --save
```

Describe a scene:

```sh
stream info scene.json
```

### Node bundles

A node bundle is a named set of nodes. A bundle can match nodes by a pattern of names and types (`*` and `?` globs, `!` exclusions, `name:`/`title:`/`type:` tokens, separated by commas or spaces) and can also list explicit node names. Membership updates as the scene changes and is saved in scene JSON.

```sh
stream bundle scene.json --add geometry --pattern "type:Box, type:Grid, !back_*" --nodes warp --save
stream bundle scene.json --members geometry
stream bundle scene.json geometry
stream parm scene.json --bundle geometry --set Rows=24 --save
stream bundle scene.json --remove geometry --save
```

A bundle name also works where `stream parm --node` takes a node name. The **Bundles** pane creates, edits, selects and deletes bundles in the window. The selection state is saved with the scene and restored on load.

### Python: hython and startup scripts

Run Python with the same `hou` module and no window or GPU:

```sh
stream hython script.py
stream hython -c "import hou; print(hou.node('/obj').nodeType().category())"
stream hython --scene scene.json -c "print(hou.node('/obj/Box').parm('Size').eval())"
stream hython script.py --scene in.json --save out.json
stream hython
```

With no script, `stream hython` starts a REPL: `>>> ` and `... ` prompts, blank line ends a multi-line block, results print, errors keep the session alive, `Ctrl-D` exits, and `hou.replHistory()` keeps the session lines. Hython can build a scene with `createNode`, `setInput`, `destroy` and `moveTo`, set `Vector3` and `Matrix4` maths values, and save or load Stream scene JSON with `hou.hipFile.save/load`. The mesh generator SOPs and topology modifiers also output logical polygons: a default Grid is 100 quads with 121 points, a default Box is 6 quads, and Subdivide keeps quads, while Triangulate is the node that makes triangles. Refine, PolySplit, PolyCut, PolySoup, PolyReduce, Boolean, PolyWire and Font glyphs (with holes as separate polygons) also keep logical polygons; Triangulate 2D and TriDivide stay deliberate triangle makers and say so in their tooltips. A Python SOP can also build its own mesh: `geo.createPoints`, `createPolygon`, `createPoly`, `createPolyline`, `createBox` and `createSphere`, plus generic `createPrim`/`addPrim` for `poly`, `polyline`, `mesh`, `tet`, `circle`, `sphere` and `tube`. Logical quads and n-gons stay polygons in the viewport, headless renderer and VEX (`primnum`, `nprims`, `primpoints()`, `primverts()` count and return the polygon's own points), with point, vertex and primitive attributes including strings, dicts and string arrays. `addGroup` writes named groups that SOP group fields resolve, and `findPointAttrib` finds point attributes; `createPrim` shapes also write point `N`, `Ng` and `up`. `hou.nodeBundle(name)`, `hou.nodeBundles()` and `hou.addNodeBundle(name)` read and edit named bundles, with `nodes()`, `nodePaths()`, `contains()`, `addNode()`, `removeNode()`, `setPattern()` and `destroy()`. **Run over** supports Detail (default), Primitives, Points, Vertices and Numbers with `Number of iterations` and `Merge`. The worked examples are in `docs/PYTHON.md`; the scene-building shots plus `repl.txt` are in `docs/shots/hython-scene/`, the script-built mesh shots, `build_scene.py`, `scene.json` and `headless.png` are in `docs/shots/python-geometry/`, and the flat-shaded quad shots with the one-primitive-per-quad count are in `docs/shots/poly-quads/`, the Grid, Box and Subdivide polygon-chain shots are in `docs/shots/sop-quads/`, and the Boolean and PolyWire polygon shots are in `docs/shots/sop-polys/`. The default polygon counts for every generator SOP and the outcomes for the remaining polygon SOPs are in tables in `docs/PYTHON.md`. A scene saved by hython opens in the app:

![The app after opening the Box, Transform and Color scene hython saved, with Translate shown as a Vector3](docs/shots/hython-scene/1440x900.png)

![A wavy mesh built by a Python SOP script, with a point-run Python SOP lifting every point](docs/shots/python-geometry/1440x900.png)

![25 script-built quads with flat shading and a geometry detail view reading 25 primitives](docs/shots/poly-quads/1440x900.png)

![A default Grid, a default Box and a Subdivide of the Grid in one network, with Geometry Detail reading 586 points and 506 polygon primitives](docs/shots/sop-quads/1440x900.png)

![A Boolean subtract of two quad boxes and a PolyWire tube network in one scene, with Geometry Detail reading polygon counts](docs/shots/sop-polys/1440x900.png)

`hython` exits 0 on success and 1 with a traceback on error. Startup scripts
`pythonrc.py`, `ready.py` and `uiready.py` are read from `$HOME/.stream/` (or
next to the app) and run at Python start, app ready and after the first UI
frame; an error shows as a status-bar warning and startup continues. Add
`--no-startup-scripts` to skip them. Screenshots and a hython console capture
are in `docs/shots/python-runner/`.

![The app after ready.py moved the tilt Transform and raised a warning](docs/shots/python-runner/1440x900.png)

### Python panels

A Python file can become its own UI panel. It calls
`stream.panels.register(name, title, build_fn)`, builds widgets with `row`,
`column`, `label`, `button`, `slider`, `float_field`, `int_field`,
`text_field`, `dropdown`, `toggle`, `separator`, `tree` and `log`, and reads
widget values back through handles that persist in the panel's state. The
panel context gives the current node, selected nodes and scene path, and can
set a node parameter, select nodes and write a status bar message. A failing
script shows an error pane with the Python traceback and the app carries on.

Stream scans `panels/`, `python_panels/` and `.stream/panels/` next to the app
or in the working folder, `~/.stream/panels/`, and each `--python-panel-dir`.
Loaded panels appear in the pane **+** menu under **Python panels**. The saved
layout stores the panel type as `python:<name>`, so an open panel returns with
the scene. Two examples ship in `examples/python_panels/`: **Resolution** sets
the resolution parameter on the selected operator, and **Scene Tree** lists the
scene nodes in a tree and selects a node on click.

```sh
stream --python-panel-dir examples/python_panels
stream panels list --python-panel-dir examples/python_panels
stream panels check examples/python_panels/resolution.py
```

The API, load rules and examples are in `docs/PANELS.md`. Python panels need
the desktop build's embedded CPython; the browser build compiles the panel
module and shows a fallback error pane if a saved layout names a Python panel.

![The Resolution example panel open beside the Grid parameters and Scene View](docs/shots/python-panels/1440x900.png)

![The Resolution example panel at 1280x800](docs/shots/python-panels/1280x800.png)

### HScript

HScript is Houdini's text command language. Run it from the command line or
from the app's **Console** pane; both use the same Rust engine
(`src/hscript.rs`), including the browser build.

```sh
stream hscript -c "echo hello; frame 24; opset /obj/grid Rows 24"
stream hscript script.hscript
stream hscript --scene scene.json --save out.json script.hscript
```

The language has commands `opcd`, `ls`, `opexist`, `opset`/`opparm`,
`set`, `setenv`, `exread`, `echo`, `faketime`/`frame`, `source`, `exit` and
`break`/`continue`; `$VAR` and `` `expr` `` expansion; single and double quotes;
`#` comments; `if`/`else if`/`else`/`endif`; `foreach`/`end`; and user
expression functions loaded with `exread`. `opset` writes a node parameter and
re-cooks the graph. `frame` moves the timeline frame. Unknown commands and bad
expressions report `source: line N: message`; the script keeps going and the
CLI exits non-zero; `exit [code]` stops the script cleanly. `set /obj/grid Rows
24` also writes a parameter as a convenience. Two examples live in
`examples/hscript/`: `demo.hscript` and `funcs.hscript`.

Open **Console** from any pane's **+** menu. The transcript shows commands and
output, Up/Down walks history, and the session keeps variables, functions,
working operator and frame between lines. The pane saves in layouts as
`Console`. The CLI also supports interactive input, stdin (`-`), `--scene`,
`--save` and `--frame`.

The command reference, expression functions, error rules and differences from
Houdini are in `docs/HSCRIPT.md`. In the browser build the same commands run in
the Console; `source` and `exread` resolve the bundled examples from inside
the wasm binary, while arbitrary local files and `--scene`/`--save` are
desktop CLI features.

![The HScript Console pane with commands and output beside the Scene View](docs/shots/hscript/1440x900.png)

![The HScript Console pane at 1280x800](docs/shots/hscript/1280x800.png)

### Houdini add-ons

Stream reads real Houdini `.hda` and `.otl` add-on files, installs them and
turns the readable operator definitions into nodes with template-driven
controls.

```sh
stream addons sections examples/addons/stream_trial.hda
stream addons params examples/addons/stream_trial.hda
stream addons install examples/addons/stream_trial.hda
stream addons list
stream addons remove stream::trial::1.0
```

`install` keeps the original file byte for byte in `~/.stream/addons` (set
`STREAM_ADDONS_DIR` to use another folder). `list` shows installed assets,
operators, promoted parameters and read issues; `remove` takes an id, file
name or operator type. The MCP server exposes the same three operations as
`stream_addons_install`, `stream_addons_list` and `stream_addons_remove`.

Open **Windows → Add-ons** (or `?pane=addons` in the browser) to see installed
assets and their operators. **Create node** in that pane, or the **Add-ons**
section of the network **Add** menu, makes a node from an installed operator:
it snapshots the operator definition, draws the parameter templates in the
Parameters pane (tabs, folders, sliders, steppers, toggles, menus, text,
vectors, a ramp preview and buttons), marks promoted parameters, and saves and
loads in the scene file. The Contents child network is not cooked, so the node
passes its first input geometry through.

The asset's Python runs in Stream's Python runner: `PythonModule` loads once
per operator, `OnCreated` runs when a node is made, and a parameter's
`script_callback` plus the operator's `OnParmChanged` section run on parameter
changes. `hdaModule()` / `hm()`, `setColor(hou.Color(...))` and `Parm.set()`
work. Every handler that is not run (`OnInputChanged`, HScript handlers, other
event sections and every section in the browser) is listed in the node's
**Python on this node** report, as is each error.

The browser build lists installed assets and shows their parameters from the
same templates; installed assets live in memory for the page session, and the
pane says that Python does not run in the browser. Binary `HouLC` contents,
dynamic menus, base parameters and multiparams are reported, not read or
executed. `examples/addons/stream_trial.hda` is a trial asset that installs as
`stream::trial::1.0` "Trial Operator" with 11 parameters, three promoted, a
menu, a ramp, a vector, a button and Python callbacks. The full scope, limits,
tables and a suggested issue #45 reply are in [docs/ADDONS.md](docs/ADDONS.md).

![The Add-ons pane, the Trial Operator parameters and the add-on node in the network, dark theme](docs/shots/addons/desktop-dark-1440x900.png)

![The Add-ons pane, the Trial Operator parameters and the add-on node in the network, light theme](docs/shots/addons/desktop-light-1440x900.png)

![The Add-ons pane at 1280x800 in the dark theme](docs/shots/addons/desktop-dark-1280x800.png)

![The Add-ons pane at 1280x800 in the light theme](docs/shots/addons/desktop-light-1280x800.png)

![The Add-ons pane in the browser build at 1440x900, dark theme](docs/shots/addons/browser-dark-1440x900.png)

![The Add-ons pane in the browser build at 1440x900, light theme](docs/shots/addons/browser-light-1440x900.png)

![The Add-ons pane in the browser build at 1280x800, dark theme](docs/shots/addons/browser-dark-1280x800.png)

![The Add-ons pane in the browser build at 1280x800, light theme](docs/shots/addons/browser-light-1280x800.png)

### VOP canvas editing

The VOP Network pane and a Material Network's VOP Network canvas share the
same editor. Click a node to select it, Ctrl+click to toggle nodes, and drag a
node to move the whole selection. The dragged node snaps to a 10-unit grid;
when one of its edges or its centre comes near another node's edge or centre,
it pulls onto that line and an accent alignment guide spans the canvas while
you drag. Shift+drag on empty canvas draws a marquee and adds every node it
touches to the current selection.

Click the canvas to give it keyboard focus. The canvas then handles its
shortcuts live, even when the pointer leaves it: Ctrl+Z undoes, Ctrl+Shift+Z or
Ctrl+Y redoes, Ctrl+A selects all, Ctrl+C / Ctrl+V copy and paste, Ctrl+D
duplicates, Delete or Backspace removes the selection, F frames the selected
nodes, Home or the Fit button fits all nodes, and Escape cancels a wire and
releases focus. Each canvas keeps up to 64 undo steps; a new or loaded scene
clears the history. The same rules are in `docs/VOP.md`.

![The finished VOP canvas with light and shading nodes, a real Volume Sample and a file Texture](docs/shots/vop-finish/1440x900.png)

![The finished VOP canvas at 1280x800](docs/shots/vop-finish/1280x800.png)

Render a still:

```sh
stream shot scene.json --frame 24 --out shot.png --size 1600x900
```

### MCP

Run `stream --mcp` and it speaks MCP over stdio, one JSON-RPC 2.0 message per line, no port, no network. Paste this into an MCP client, with the real binary path:

```json
{
  "mcpServers": {
    "stream": {
      "command": "C:/Users/sophi/stream/target/release/stream.exe",
      "args": ["--mcp"]
    }
  }
}
```

Tools: `stream_open`, `stream_info`, `stream_add_node`, `stream_connect`, `stream_set_parm`, `stream_cook`, `stream_export`, `stream_shot`, `stream_list_node_types`, `stream_set_bundle`, `stream_destroy_bundle`, `stream_bundle_members`, `stream_bundle`, `stream_list_bundles`, `stream_select_bundle`, `stream_selection`, `stream_save`. Each returns text with real numbers. `stream_set_parm` accepts a bundle name as `node` and sets the parameter on every member. A bad tool name or bad argument comes back as a tool error.

Example session:

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"stream_list_node_types","arguments":{}}}
```

## Build from source

```sh
cargo build --release
cargo fmt --check
cargo test
```

The binary is `target/release/stream` (or `stream.exe` on Windows).