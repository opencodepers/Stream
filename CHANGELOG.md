# Changelog

All notable changes to Stream are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Stream uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html). Stream is pre-1.0:
minor releases may change the scene JSON schema or keyboard behaviour.

## [Unreleased]

### Added

- USD: ASCII `.usda` meshes import through the File SOP (all `def Mesh`
  prims, polygons fan-triangulated) and export from File → Export as a static
  mesh prim. Transforms, materials and the prim hierarchy stay outside the
  SOP preview, as with the other formats.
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
