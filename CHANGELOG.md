# Changelog

## [Unreleased]

### Remaining SOPs output logical polygons

- **PolyWire:** Welds points by position before collecting logical edges, then emits four side quads and two cap quads per edge at default Sides 4. A default Box gives 12 wires, 96 points and 72 quads, with no face diagonals.
- **PolySplit and PolyCut:** PolySplit divides each polygon into one quad per side around its centre, so a default Grid becomes 400 quads. PolyCut clips each logical polygon against the plane and keeps one polygon on each side; a default Box cut at Position 0 becomes 10 quads with no triangles.
- **PolySoup:** Copies each logical polygon with its own points, so a default Grid becomes 100 separate quads with 400 points.
- **PolyReduce:** Drops whole polygons to reach the percentage target and compacts points and attributes. A default Grid at 50 percent keeps 50 polygons, all quads.
- **Boolean:** The BSP keeps whole input polygon rings instead of fanning polygons into triangles. Subtracting two default quad boxes offset by 0.8 on X returns 6 quads and 0 triangles. Triangles appear only from triangle inputs or when a cut clips a three-corner piece; this is documented in `docs/PYTHON.md`.
- **Refine:** Splits every polygon at its edge midpoints and centre into one quad per side (a triangle becomes three quads), carries primitive attributes and groups forward, and keeps a default Grid at 441 points and 400 quads.
- **Font:** Glyph contours become logical cap polygons on the front and back, with holes and counters kept as separate polygons; side walls are quads. Text "O" has two separate cap polygons per side.
- **Deliberate triangle makers:** Triangulate 2D and TriDivide stay triangle makers on purpose. Their shelf and node tooltips say so, and `docs/PYTHON.md` documents them.
- **Tests, docs and shots:** `tests/sop_polys.rs` has one test per SOP above plus the Boolean subtract, Font hole and PolyReduce quad checks. `docs/PYTHON.md` gains a polygon-outcome table and generator Font row; `docs/PARITY.md`, `README.md` and `CHANGELOG.md` are updated. `docs/shots/sop-polys/` holds the Boolean and PolyWire scene, 1440x900 and 1280x800 UI shots and `headless.png`.

### Logical polygons from every SOP

- **Generator SOPs output polygons:** Grid, Box, Sphere, Torus, Tube, Cone, Circle, Capsule, Platonic Solid, Line, Path and Add write logical polygon, n-gon and polyline primitives. A default Grid is 100 quads with 121 points, a default Box is 6 quads, and a default Sphere is 720 quads plus 80 pole triangles. Dodecahedron outputs 12 pentagons, and the Platonic Solid default is the Tetrahedron (4 triangles).
- **Topology modifiers keep polygons:** Subdivide keeps a quad grid all quads (400 quads from the default Grid) and uses the existing four-triangle rule for triangles; Smooth preserves topology; PolyBevel, PolyExtrude, PolyCap, Divide, Remesh, Catmull-Clark, Extrude, Sweep, Revolve, Loft and Skin keep or produce logical polygons. Triangulate is a new SOP that deliberately turns each polygon into independent triangles, two per quad.
- **Consistent everywhere:** SOP-made polygon counts agree in HOM, VEX `primnum`/`nprims`/`primpoints()`, group fields, viewport picking, the headless renderer and scene JSON. Old scenes without topology still load as triangle primitives exactly as before. `tests/sop_quads.rs` proves the default Grid and Box counts, the Sphere quad and pole counts, Subdivide staying quads, Triangulate making 200 triangles from the Grid, and VEX visiting each SOP-made quad once.
- **Docs and shots:** `docs/PYTHON.md` gains a table of default polygon counts for every generator SOP; `README.md`, `docs/PARITY.md` and `CHANGELOG.md` are updated. `docs/shots/sop-quads/` holds `build_scene.py`, `scene.json`, 1440x900 and 1280x800 UI shots and `headless.png` showing Grid, Box and Subdivide together with Geometry Detail reading 586 points and 506 polygon primitives.

### Logical polygons, generic createPrim and Python groups

- **Polygons stay polygons:** Python-built quads and n-gons keep their logical topology in HOM, scene JSON, the viewport, the headless renderer and VEX. `primnum` and `nprims` count logical polygons, `primpoints()` and `primverts()` return the polygon's own points and vertices, and VEX primitive runs execute once per polygon. The GPU and headless renderers triangulate at draw time, keeping a triangle-to-polygon map for viewport picking and `prim` attributes. Polylines and points stay non-triangle primitives, and the scene JSON keys old scenes use keep their shape.
- **Generic createPrim / addPrim:** `geo.createPrim(type, points=None)` and `geo.addPrim(...)` create `poly`, `polyline`, `mesh`, `tet`, `circle`, `sphere` and `tube`, matching the corresponding SOP defaults, and return the `Prim` for attributes. Shapes also write point `N`, `Ng` and `up` attributes; `geo.findPointAttrib(name)` returns the point `Attrib` or `None`.
- **Groups in SOP fields:** `geo.addGroup(kind, name, members)` writes named point, prim, vertex or edge groups into geometry and scene JSON. Named point groups resolve by name in SOP group fields such as Delete's Group parameter, with the same result as numeric group syntax.
- **Docs, shots and tests:** `docs/PYTHON.md` has quad and `createPrim` examples, `docs/PARITY.md`, `README.md`; `tests/poly_quads.rs` proves quad counts in HOM and after save/load, VEX `primpoints()` over a quad, viewport picking to the polygon, each `createPrim` type's counts and attributes, and named groups in a SOP field; `docs/shots/poly-quads/` has `build_scene.py`, `scene.json`, 1440x900 and 1280x800 UI shots and `headless.png`.

### Script-built geometry, Python SOP run modes and string attributes

- **HOM geometry topology:** `geo.createPoints([(x, y, z), ...])` returns `hou.Point` objects (`position()`, `setPosition()`, `number()`, `attribValue`/`setAttribValue`); `geo.createPolygon(points)`, `createPoly(points)`, `createPolyline(points)` and `Prim.setVertex`/`addVertex` build topology; `createBox(size, center)` and `createSphere(radius, center, rows, cols)` append quick meshes and return `(points, prims)`; `geo.addAttrib(kind, name, default)` adds point, vertex, prim and detail attributes; `geo.points()`, `.prims()`, `.numPoints()`, `.numPrims()` and `.numVertices()` read the logical mesh. Logical primitives are kept beside the triangulated render/export copy and in scene JSON.
- **Python SOP run modes:** `Run over` chooses Detail (default, unchanged), Primitives, Points, Vertices or Numbers. A For-Each style section has `Number of iterations` and `Merge`; per-run scripts get `prim`, `pt`, `vtx` or `num` plus `nprims` and `npoints`. `Merge` off resets to the input each pass; Numbers runs `0 .. iterations - 1`. A Python SOP with no input now builds geometry from scratch.
- **String, dict and string-array attributes:** new typed columns on points, vertices and primitives, readable and writable from Python (`addAttrib`, `attribValue`, `setAttribValue`), saved to scene JSON, and read/written from VEX as `s@name`, `d@name`, `s[]@name` and dict member reads (`d@info.key`).
- **Docs, shots and tests:** `docs/PYTHON.md` has three worked examples (triangle + box from scratch, point-run index lift, string/dict attributes written and read back), `docs/VEX.md`, `docs/PARITY.md`, `README.md`; `tests/python_geometry.rs` covers triangle/box counts, point-run movement, vertex-run iteration counts, string/dict/array save/load, VEX reads/writes and a headless box render; `docs/shots/python-geometry/` has `build_scene.py`, `scene.json`, 1440x900 and 1280x800 shots, and `headless.png`.

### Hython REPL, scene building and HOM maths

- **Interactive hython:** `stream hython` with no script starts a REPL with `>>> ` and `... ` prompts, one-line input and multi-line blocks ended by a blank line. Expression results print, an exception prints its traceback and the session continues, `Ctrl-D` exits, and input lines stay in `hou.replHistory()` (also `hou.history()`). It uses the same single CPython initialisation as the app.
- **Scene save and load:** `hou.hipFile.save(path)` and `hou.hipFile.load(path)` read and write the repo's Stream scene JSON format. `stream hython script.py --scene in.json --save out.json` loads, runs and writes in one command. A scene saved by hython opens in the app.
- **HOM scene building:** `node.createNode(type, name)` creates any Tab-menu type by label or common Houdini alias (`box`, `xform`, `geo`, `attribwrangle`, …), plus `destroy()`, `setInput(index, node)`, `input(index)`, `name()`, `path()`, `parent()`, `children()`, `moveTo(parent, name)` and `setDisplayFlag()`. `/obj` and subnetwork nodes (Geometry, Subnet, For-Each and other network nodes) hold children; destroying a node removes its wires.
- **HOM maths:** `hou.Vector2`, `hou.Vector3` (components, indexing, add, subtract, multiply, dot, cross, length, `normalized()`) and `hou.Matrix4` (identity, matrix multiply and `transform()`/`m * v` for `Vector3`). `Vector3` works as a parameter value and as a geometry attribute value; `Vector2` works as a parameter and vector attribute value.
- **Docs and shots:** `docs/PYTHON.md` has a worked Box + Transform Geometry script, `docs/PARITY.md`, `README.md`, tests in `tests/hython.rs` and `tests/python/49_vector_types.py`, and `docs/shots/hython-scene/` with 1440x900 and 1280x800 shots, the saved `scene.json`, `build_scene.py` and `repl.txt`.

### Fur CVEX

- **Fur CVEX node:** new `NodeKind::CvexFur` (`src/cvex.rs`, `src/vex/eval.rs`) runs one compiled VEX snippet over Hair Guides ribbons and point curves. Parameters: Context (Point/Curve), CVEX function (default `cvex_begin`, plus `fur_shader`, `disp_shader`, `surface_shader`), Group, Preserve Length and Seed. It binds `@P`, `@N`, `@v`, `@freq`, `@curveu`, `@curveid`, `@ptnum`, `@npoints`, `@curvenum`, `@ncurves`, `@curveLength`, writes `@furscale` and custom attributes, and writes curve columns back to the output geometry. Compile errors report the line and column and return the input unchanged. The node is in the Modify shelf and the New shelf, and saves with the scene.
- **Tests and docs:** seven unit tests in `src/cvex.rs`, integration tests in `tests/cvex_fur.rs`, `docs/VEX.md`, `docs/PARITY.md`, `README.md`; shots in `docs/shots/cvex-fur/` (1440x900, 1280x800, `headless.png` and `scene.json`).

### Simulation depth: constraints and the POP library

- **Constraint Network SOP:** new `NodeKind::ConstraintNetwork` (`src/constraints.rs`) outputs constraint geometry between points with Pin, Hinge, Spring, Glue and Soft types. All settings are point attributes (`constraint_type`, targets, rest length, stiffness, damping, breaking impulse/distance, hinge axis and angle limits, falloff, `broken`) and all parameters save with the scene and edit in the Parameters pane.
- **RBD Solve constraints:** input 2 accepts constraint geometry. The existing impulse solver now respects Pin, Hinge angle limits, Spring stiffness/damping, Glue impulse or distance breaking and Soft goals, and writes the `broken` attribute back on the result. Existing glue bonds and cache/resume stay unchanged.
- **Cloth Solve constraints:** input 2 accepts constraint geometry. The existing PBD cloth solver respects Pin targets, Spring and Glue distance goals with distance breaking and `broken`, and Soft goals with per-point falloff grabs.
- **POP library:** POP Network gains POP Source, POP Force (wind noise and vortex), POP Attractor, POP Collision (ground plane, stick on hit, `stuck`), POP Replicate, POP Color, POP Sprite and POP Kill (group, life, expression). Each has parameters, group filters, defaults, an Add node menu entry in the POP pane, scene save/load and checks in the per-frame chain. Result geometry adds `stuck`, `alpha`, `sprite` and `replicated`.
- **Tests and docs:** unit tests in `src/constraints.rs`, `src/rigid.rs`, `src/cloth.rs` and `src/pop.rs`; integration tests `tests/sim_constraints.rs` and `tests/pop_library.rs`; `docs/PARITY.md`, `docs/DOP.md`, `docs/POP.md`, `README.md`; shots in `docs/shots/sim-constraints/` (1440x900, 1280x800, headless capture) and `docs/shots/pop-library/` (1440x900, 1280x800).

### Python runner, startup scripts and HOM depth

- **hython:** `stream hython script.py` and `stream hython -c "<code>"` run
  Python with the same embedded CPython initialisation and `src/hou.py` as the
  app, with no window or GPU. `--scene <path>` loads a scene JSON into the
  session. Success exits 0 and an exception prints its traceback and exits 1.
- **Startup scripts:** `pythonrc.py` runs at Python start, `ready.py` when the
  app is ready and `uiready.py` after the first UI frame. They are looked up in
  the user home `.stream` folder and next to the app. A traceback becomes a
  status-bar warning (full traceback on hover), does not stop startup, and
  changes made before the error still reach the scene. `--no-startup-scripts`
  skips all three.
- **HOM:** `Node.nodeType()` and `NodeType.category()`, parameter `set()` and
  `ParmTuple.set()` write back into the graph, `hou.setFrame()`/
  `Playbar.setFrame()` update the app timeline and scene frame, and
  `playbar.playbackRange()` returns the real scene play range instead of a
  constant.
- **Docs and shots:** `docs/PARITY.md`, `docs/PYTHON.md`, `README.md`,
  `tests/hython.rs`, `tests/python/47_hom_depth.py`, and
  `docs/shots/python-runner/` with 1440x900 and 1280x800 screenshots plus the
  console output of a hython run.

### VEX light and shadow shaders

- **Lights:** the Light and Light Object nodes have a **Light Shader** choice
  (`Plain` or `VEX Light`) with a `VEXpression`, and a **Shadow Shader** choice
  (`Default` or `VEX Shadow`) with a shadow `VEXpression`. Both use the shared
  VEX parser, cache and interpreter (`src/vex/`), evaluated by `src/light.rs`.
- **Inputs and outputs:** a light snippet reads `@P`, `@N`, `@L`, `@Ldist`,
  `@Lpos` (aliases `@lightpos`, `@lightP`), `@Cd` and `@intensity` starting at
  the light's own colour and intensity, `@alpha` starting at the default shadow
  test and `@cone` starting at the spot cone falloff, and writes `@Cd`,
  `@intensity`, `@alpha` and `@cone` (spot lights only). A shadow snippet reads
  `@P`, `@N`, `@L`, `@Ldist` and `@raydepth`, starts `@shadow` at the existing
  shadow test result and writes `@shadow` (0 lit, 1 dark); a snippet that
  changes nothing matches default shadows.
- **Behaviour:** a compile error reports once, falls back to plain colour and
  intensity with default shadows, and shows `No error` or the error line in the
  light's Parameters pane. Light type, snippet and parameter values save and
  load with the scene. Both renderers (`src/render.rs` and
  `matrender::render_lights`) call the same evaluator, and the live Scene View
  CPU overlay uses it when a VEX Surface or VEX light/shadow is active, so the
  viewport preview agrees with the headless render.
- **Docs and shots:** `docs/PARITY.md`, `docs/VEX.md`, `docs/MATERIALS.md`,
  `docs/shots/vex-light/` (screenshots at 1440x900 and 1280x800 plus
  `headless.png`), and `stream --vex-light <out.png>`.

### VEX surface and displacement shaders

- **Material Network:** a **Material Type** choice (`Graph` or `VEX Surface`)
  with a `VEXpression`, and an optional **Displacement** choice with a second
  VEXpression and a bounded **Displacement Scale** (0..1, default 0.25). The
  surface and displacement snippets use the shared VEX parser, cache and
  interpreter and run through the same `matrender` path as the material pane,
  the Scene View preview and the headless render. A compile error reports once
  and falls back to plain diffuse; the material pane and Parameters pane show
  `No error` or the error line. The material saves with the scene.
  `docs/shots/vex-surface/` holds the screenshots and `stream --vex-surface
  <out.png>` renders the default VEX Surface on a torus.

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
