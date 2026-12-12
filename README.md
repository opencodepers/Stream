<img src="assets/stream-icon.png" width="64" height="64" alt="Stream logo">

# Stream

**A fast, native SOP workspace for procedural 3D.**

[![CI](https://github.com/opencodepers/Stream/actions/workflows/ci.yml/badge.svg)](https://github.com/opencodepers/Stream/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust edition 2024](https://img.shields.io/badge/rust-edition%202024-orange.svg)](#build-from-source)
[![Platforms: Windows, Linux, macOS](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey.svg)](#download)

Stream is a desktop application for building geometry in a node network. Generators,
modifiers and combiners feed a live wgpu viewport; parameters can be keyed on a timeline,
and the result exports as OBJ or saves as plain JSON. Models can be imported from OBJ, STL,
glTF/GLB, FBX and ASCII USD, including by dropping them onto the window. Everything runs in one Rust
process with an immediate-mode egui interface — no browser, no server, no account.

![The Stream workspace: a rigged box bent by the Rig SOP, with the Color output selected and the node network below](site/assets/img/hero.png)

## Download

Prebuilt binaries are attached to every [release](../../releases/latest):

| Platform | Archive | Run |
| --- | --- | --- |
| Windows 10/11 (x64) | `Stream-<version>-windows-x64.zip` | Unzip and launch `Stream.exe` |
| Linux (x64) | `Stream-<version>-linux-x64.tar.gz` | `tar -xzf` the archive, then `./Stream` |
| macOS (Apple silicon) | `Stream-<version>-macos-arm64.tar.gz` | `tar -xzf` the archive, then `./Stream` |

Each binary archive includes the README, license, third-party notices and a
`SHA256SUMS.txt`; the release page also carries source archives and a combined
checksum file.

The Windows binary is not code-signed, so SmartScreen may ask you to confirm the
first launch. Verify a download before running it:

```sh
sha256sum -c SHA256SUMS.txt          # Linux
shasum -a 256 -c SHA256SUMS.txt      # macOS
```

On macOS the binary is also unsigned. If Gatekeeper blocks it, run
`xattr -d com.apple.quarantine ./Stream` after extracting the archive.

## Why Stream

- **The network is the interface.** 523 node kinds: 223 primary nodes plus 300
  breadth presets that share eight implementations. Ordered inputs, cycle
  rejection and a single display flag work on all of them.
- **A real viewport.** Shaded and wireframe display, a ground grid, transform tools,
  orthographic views and framed geometry — rendered with wgpu.
- **Stills, a path tracer and solvers.** File → Render Still traces the display geometry
  with shadows, textures, AOVs, anti-aliasing and a denoiser; Path trace adds secondary
  bounces. Particle, Vellum, RBD, FLIP, Pyro and Wire SOPs run on the timeline with
  manual-time overrides. MPM, FEM, Crowd and Rig are SOPs, and so are Ocean and Hair Guides.
- **A timeline with room.** Transport, current frame, playback mode, In/Out range, FPS and
  a full-width ruler. Keys appear on the ruler and scrub with it.
- **Bring your own models.** A File SOP reads OBJ, ASCII/binary STL, glTF 2.0 (embedded,
  external or GLB), ASCII/binary FBX meshes and ASCII USD (`.usda`). Drag a model onto the window and it lands
  set as the display operator, ready for Transform, Subdivide and Merge.
- **Plain files.** Scene JSON at schema version 2, OBJ export with positions, vertex
  colors, normals and triangle faces, ASCII USD stage export with a mesh or point instancer,
  camera, lights and a preview material, and `.streamhda` HDA assets with promoted parameters.
- **Expressions and inspection.** A parameter can carry an expression such as
  `sin($F * 0.1) * amp`, where `amp` is a spare parameter on the node. Hover a
  node for its info popup, save network views as bookmarks, and open the Dope
  Sheet for keys or the UV View for the `uv` layout.
- **One visual language.** The same hexagon-and-play Stream mark is used by the title bar,
  window icon, taskbar icon and website; every other toolbar and pane icon is a Lucide icon
  on a shared grid with one border and spacing system.
- **A small codebase.** Thirty product modules plus a test-only UI harness,
  no plugin runtime and no external renderer.

## Gallery

**FEM soft body.** A sphere is embedded in a tetrahedral lattice, falls under gravity
and flattens on the studio floor. The solved lattice is mapped back onto the surface.

![FEM soft body falling and flattening on the floor](site/assets/img/gallery-fem.png)

**MPM snow.** 2,400 material-point particles carry a scale attribute. Copy to Points
instances a sphere on every particle, so the packed snow reads as individual grains.

![MPM snow grains instanced on material points](site/assets/img/gallery-mpm.png)

**Path-traced studio.** The same studio scene through the path tracer at 48 samples per
pixel and four bounces, with next-event estimation and indirect light from the floor.

![Path-traced studio scene with a FEM ball and a rigged tower](site/assets/img/gallery-path.png)

**USD stage.** File → Export USD Stage writes the scene as ASCII `.usda`; this image
opens that stage again through a File SOP and renders the imported geometry.

![The exported USD stage imported back through a File SOP](site/assets/img/gallery-usd.png)

**Crowd.** Fifty steering agents walk toward a goal with separation forces; Copy to Points
instances a tube body on every agent.

![Crowd agents walking toward a goal, instanced with Copy to Points](site/assets/img/gallery-crowd.png)

## Build from source

You need a stable Rust toolchain with edition 2024 support (Rust 1.95 or newer) and a GPU
that wgpu can use through Vulkan, Metal or DirectX 12.

```sh
# from the repository root
cargo run --release
```

For a standalone binary:

```sh
cargo build --release
# target/release/stream (target/release/stream.exe on Windows)
```

Release packaging renames that binary to `Stream` (`Stream.exe` on Windows), so Explorer
and the taskbar show the product name. See [docs/RELEASING.md](docs/RELEASING.md) and
`tools/package-release.sh`.

On Linux you also need X11 or Wayland and the usual windowing libraries (for example
`libxkbcommon` and your distribution's Mesa packages). Software Vulkan (lavapipe) works
for headless captures, but it is not a replacement for a GPU in normal use.

## First network

1. Press <kbd>Tab</kbd> over the Network pane, or click a primitive in the **Create** shelf.
2. Pick **Torus**. Stream adds the node and sets its display flag.
3. Click the viewport, press <kbd>H</kbd> to home the camera, then press <kbd>2</kbd> for the
   top view.
4. Select the node and edit **Radius** or **Tube** in Parameters.
5. Press <kbd>Ctrl</kbd> + <kbd>S</kbd> to save the scene as JSON.

To bring in a model, drag an `.obj`, `.stl`, `.glb`, `.gltf` or `.fbx` file onto the
window (or use **File → Import Model…**, <kbd>Ctrl</kbd> + <kbd>I</kbd>).

## Controls

| Input | Action |
| --- | --- |
| <kbd>Tab</kbd> | Open the network add menu under the pointer. |
| <kbd>=</kbd> | Add a File SOP in the network, matching Houdini. |
| <kbd>Shift</kbd> + <kbd>P</kbd> | Add a sticky note in the network. Drag its header to move it, its corner to resize it, and click × to delete it. |
| <kbd>Shift</kbd> + <kbd>O</kbd> | Box the selected node in the network. Drag the label band to move every node in the box; × removes the box. |
| <kbd>P</kbd> | Floating parameter pane for the selected operator, matching Houdini. |
| <kbd>Space</kbd> | Play / pause playback. A tap toggles playback; held with a key below it is Houdini's view chord. |
| <kbd>Space</kbd> + <kbd>H</kbd> / <kbd>A</kbd> / <kbd>G</kbd> / <kbd>O</kbd> | Home grid / home all / home selected / orthographic, matching Houdini. |
| <kbd>Space</kbd> + <kbd>1</kbd>–<kbd>4</kbd> | Perspective, top, front and right views, matching Houdini. |
| <kbd>Space</kbd> + <kbd>B</kbd> | Single view / quad view (persp, top, front, right), matching Houdini. |
| <kbd>←</kbd> / <kbd>→</kbd> | Step one frame. |
| <kbd>Home</kbd> | Frame the network (while the network pane is focused). |
| <kbd>F</kbd> / <kbd>A</kbd> / <kbd>H</kbd> | Frame the selected node (or all geometry when nothing is selected) / frame all / reset to the home view. Houdini's chords also work with <kbd>Alt</kbd>: <kbd>Alt</kbd>+<kbd>F</kbd> or <kbd>Alt</kbd>+<kbd>G</kbd> frame selected, <kbd>Alt</kbd>+<kbd>A</kbd> (or <kbd>Shift</kbd>+<kbd>A</kbd>) frames all, <kbd>Alt</kbd>+<kbd>H</kbd> is Home Grid. |
| <kbd>Shift</kbd> + <kbd>G</kbd> | Stream alias for framing the selected operator. Houdini's Home Selected is <kbd>Alt</kbd>+<kbd>G</kbd> / <kbd>Alt</kbd>+<kbd>F</kbd> here (<kbd>Space</kbd>+<kbd>G</kbd> / <kbd>Space</kbd>+<kbd>F</kbd> in Houdini). |
| <kbd>S</kbd> / <kbd>T</kbd> / <kbd>R</kbd> / <kbd>E</kbd> | Select, Move, Rotate and Scale tools, matching Houdini. <kbd>Esc</kbd> is Houdini's View tool. |
| <kbd>1</kbd> / <kbd>2</kbd> / <kbd>3</kbd> / <kbd>4</kbd> / <kbd>5</kbd> | Selection mode: objects / points / edges / primitives / vertices, matching Houdini. |
| <kbd>F8</kbd> | Toggle between object mode and the last component mode. |
| Click / drag a box | In a component mode, pick the current kind; <kbd>Shift</kbd> adds to the selection and <kbd>Delete</kbd> builds a Delete SOP from selected points. |
| <kbd>G</kbd> / <kbd>W</kbd> / <kbd>O</kbd> | Toggle grid / wireframe / orthographic projection. |
| <kbd>Shift</kbd> + <kbd>K</kbd> | Key every numeric channel on the selected node. |
| <kbd>Ctrl</kbd> + <kbd>I</kbd> | Import a model. |
| <kbd>Ctrl</kbd> + <kbd>S</kbd> / <kbd>O</kbd> | Save / open a scene. |
| <kbd>Ctrl</kbd> + <kbd>Z</kbd> / <kbd>Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>Z</kbd> | Undo / redo. <kbd>Ctrl</kbd> + <kbd>Y</kbd> is accepted as an alias. |
| <kbd>Ctrl</kbd> + <kbd>C</kbd> / <kbd>V</kbd> / <kbd>D</kbd> | Copy / paste / duplicate the selected node. |
| <kbd>Delete</kbd> | Delete the selected node. |

Viewport navigation: <kbd>Alt</kbd> + left mouse tumbles, <kbd>Alt</kbd> + middle mouse
tracks, <kbd>Alt</kbd> + right mouse dollies, and the wheel zooms around the pointer. These
are the same mouse chords as Houdini's view tool. Houdini's temporary view modifier is
<kbd>Space</kbd> or <kbd>Alt</kbd>; Stream keeps <kbd>Space</kbd> for playback, so the same
view chords use <kbd>Alt</kbd>. The scene-view keys follow the official
[Houdini hotkey reference](https://www.sidefx.com/docs/houdini/start/hotkeys.html) and
[viewing guide](https://www.sidefx.com/docs/houdini/basics/view.html):
<kbd>Alt</kbd>+<kbd>H</kbd> home, <kbd>Alt</kbd>+<kbd>A</kbd> / <kbd>Shift</kbd>+<kbd>A</kbd>
frame all, <kbd>Alt</kbd>+<kbd>G</kbd> or <kbd>Alt</kbd>+<kbd>F</kbd> frame selected,
<kbd>Alt</kbd>+<kbd>O</kbd> ortho and <kbd>Alt</kbd>+<kbd>1</kbd>–<kbd>4</kbd> the standard
views. Plain <kbd>H</kbd>, <kbd>A</kbd>, <kbd>F</kbd>, <kbd>O</kbd> and <kbd>1</kbd>–
<kbd>4</kbd> work as shortcuts; <kbd>W</kbd> toggles wireframe, <kbd>G</kbd> the grid, and
<kbd>S</kbd>/<kbd>T</kbd>/<kbd>R</kbd>/<kbd>E</kbd> select, move, rotate and scale.

## Command line

```sh
# print the available flags
cargo run --release -- --help

# capture the window to a PNG at frame 60 and exit
cargo run --release -- --shot frame.png --frame 60

# open a demo scene, then capture it
cargo run --release -- --scene assets/demos/crowd.json --shot frame.png --frame 60
```

`--scene` opens a scene JSON at launch. The examples in `assets/demos/` cover the MPM,
FEM, Crowd and Rig systems (`snow_grains.json`, `still.json`, `usd.json`, `crowd.json`),
and `--export-usd` writes the same scene as an ASCII stage. `--shot` still needs a GPU and a window server. For headless Linux, run under Xvfb with a
software Vulkan driver such as lavapipe.

`--export-icons` rewrites `assets/stream.ico` from the same vector mark the title bar
paints, so the Windows icon can never drift from the in-app logo. Release packaging names
the Windows binary `Stream.exe` and the Unix binary `Stream`, so the taskbar and Explorer
show the product name.

## Project layout

| Path | Responsibility |
| --- | --- |
| `src/app.rs` | Shell, workspaces, menus, shelf, timeline and actions. |
| `src/panes.rs` | Scene View, Parameters, Network, Tree View and other pane bodies. |
| `src/network.rs` | Node graph canvas, ports, add menu and interaction. |
| `src/graph.rs` | Directed graph, display flag, revision cache and scene JSON. |
| `src/nodes.rs` | Operator definitions, parameter UI, evaluation and OBJ and USD export. |
| `src/render.rs` | CPU still renderer: camera rays, BVH, lights, shadows, textures, AOVs and a denoiser. |
| `src/sim.rs` | Deterministic particle, Vellum, RBD, FLIP and Pyro solvers. |
| `src/hda.rs` | Digital asset parameter interface: promoted parameters, types and child bindings. |
| `src/sop_ops.rs`, `src/sop_curves2.rs`, `src/sop_attrs2.rs`, `src/sop_deform2.rs` | Curve, polygon, attribute, group, deformer and UV operators. |
| `src/sop_extra.rs` | Shared helpers and dispatch for the second SOP batch. |
| `src/sop_labs.rs` | Half-edge topology, mesh repair, Catmull-Clark, UV packing, heightfields and erosion. |
| `src/import.rs` | OBJ, STL, glTF/GLB, FBX and USD importers. |
| `src/text.rs` | Font SOP outline extraction, tessellation and extrusion. |
| `src/geometry.rs` | Mesh generation, bounds, winding and OBJ parsing. |
| `src/logo.rs` | Shared Stream mark, window icon and `.ico` export. |
| `src/viewport.rs` | wgpu renderer, camera, grid, mesh and wire passes. |
| `src/theme.rs`, `src/icons.rs`, `src/lucide.rs` | Design tokens, Lucide widgets and path data. |
| `site/` | Static product site and documentation. |
| `assets/` | Stream icon, Windows `.ico` and bundled Pretendard fonts. |
| `.github/` | CI checks, tagged release workflow, Dependabot and issue/PR templates. |
| `docs/RELEASING.md` | Versioning, tagging and packaging a release. |
| `tools/` | Icon generation and release packaging scripts. |
| `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md` | Release history and contribution and security policies. |

The geometry cache hashes each node's revision, its input signatures and the current frame.
A change invalidates the edited node and everything downstream of it, and nothing else.
Evaluated geometry is shared through `Arc`, not cloned.

## Documentation site

The site is plain HTML, CSS and JavaScript with a local variable font and no external
assets or tracking. Serve it locally:

```sh
python3 -m http.server 3000 --directory site
# open http://localhost:3000/
```

- `site/index.html` — product landing page
- `site/docs/index.html` — reference covering the workspace, all 523 node kinds, viewport,
  network, animation, files, shortcuts, CLI, architecture and current limits

The site is not deployed by the build. Point any static host at `site/` when you want it
online.

## Status

Stream is pre-1.0 and built around a SOP graph. Font, Platonic Solid and Path are real
generators; Camera and Light are scene objects backed by the viewport (look-through cameras
and six light types: point, spot, distant, area, ambient and environment). Those shelf
entries create their real node when clicked or dragged onto the Network, and up to four scene
lights are evaluated at once.

The item-by-item audit against Houdini 20.5 is in [docs/PARITY.md](docs/PARITY.md). It
lists 292 capabilities: **120 done** and **172 missing**, each with the Stream file or the
missing system and a rough size. It also replaces the old percentage score, which was
based on an unverifiable node count.

The **DOP Network** node is a real simulation network: solver objects with their own
transform, mass, velocity and lifetime, a fixed chain of microsolvers (Spawn, Gravity,
Wind, Ripple, Wire, Rigid Body, Lifetime), one JSON state file per frame, and a resume
that matches a fresh cook bit for bit. It writes and reads SOP geometry in both
directions, and it has its own pane with the object list, the chain and play, pause and
step. See [docs/DOP.md](docs/DOP.md). It has no constraints and no gas fields.

The **POP Network** node is a real particle network: a particle stream with an id,
position, velocity, age, life and a group, a fixed chain of six POP nodes (Birth, Emit
Velocity, Force, Collision, Age, Group) with a group filter, and one JSON state file per
frame that resumes bit for bit. The output is SOP geometry with `age`, `life`, `id`, `v`,
`group` and `Cd`, and its own pane shows the particle table and the chain. See
[docs/POP.md](docs/POP.md). It has six POP nodes, no VEX node and no particle collision.

The **FEM Network** node is a real tetrahedral network: a body with rest and current node
positions, velocities, lumped masses and a tetrahedron list, filled from a closed surface
or a box at a chosen resolution, a fixed chain of six nodes (Tetrahedralize, Pin, Gravity,
Elastic, Integrate, Collide), linear elasticity with a stable time step from the shortest
edge, pin constraints by point group, a floor and box or sphere colliders, and one JSON
state file per frame that resumes bit for bit. The output is the deformed surface as SOP
geometry with a normal per vertex, so it caches and renders, and its own pane shows the
tet count, the pin count, the body table and the chain. See [docs/FEM.md](docs/FEM.md). It
has no attach, fuse, target or self-collision, and its tet mesh follows a grid.

The **VOP Network** node is a real node graph: typed input and output sockets, wires
between the nodes, and one evaluation per point or per primitive that writes a real
attribute. It ships 18 nodes (Constant, Parameter, Add, Subtract, Multiply, Divide, Dot,
Cross, Normalize, Length, Noise, Ramp, Mix, Compare, Switch, Sin, Cos and Pow), it reads a
named input attribute per point so a graph works on any geometry, and it writes `Cd`, `N`,
`P`, `f@name` and `v@name`. The graph lives in the node and saves with the scene, and its
pane prints the result, lists the nodes, edits the selected node's type, parameters and
wires, and adds nodes. See [docs/VOP.md](docs/VOP.md). It has no VEX code generation, no
wrangle node and no shading VOP.

The **CHOP Network** node is a real channel network: a graph of channel operators
where every channel has a name, a sample rate and a sample array. It ships 11 nodes
(Constant, Wave, Noise, Math, Lag, Slope, Trigger, Merge, Switch, Resample and Animation),
it compiles the graph into order and cooks it over the whole sample range, and it
publishes its output channels so a parameter expression can read them with `ch("wave")`.
So a wave moves a Transform over the timeline and two frames give two geometries, and the
Animation node reads the app's own keyframes instead of a second animation system. Its
pane prints the channels with their rate and samples, lists the nodes, edits the selected
node's name, inputs and values, picks the output node and shows the published names. See
[docs/CHOP.md](docs/CHOP.md). It has no audio, device, layer, VEX or count operator, and
no channel editor.

The **LOP Network** node describes a USD stage with a node graph: a stage holds layers,
a layer holds prims by path with a type, attributes and a transform, and the graph
composes them. It ships 11 nodes (Stage, Sublayer, Reference, Xform, Transform, Modify,
Merge, Group, Assign Material, Switch and Subnet), so a reference lands on its target and
a sublayer stays weaker than the root layer. The pane lists the flattened prims with their
attributes and shows the `.usda` text, and `--lop-flatten <graph.json> <out.usda>` cooks a
graph, flattens it and writes the file, which reads back identical. See
[docs/LOP.md](docs/LOP.md). It reads and writes ASCII `.usda` only: no `.usdc`, no
payloads, variants, instancing or time samples.

The **COP Network** node makes and filters 2D pictures. An image is a resolution, a sample
depth of 8-bit or 32-bit float, and a list of planes, each one float sample per pixel, so
R, G, B, A and extra planes such as depth and mask all compose. It ships 14 nodes:
Constant, Ramp, Noise, File, ROP File Output, Color Correct, Blur, Composite (over, add,
multiply, screen), Transform 2D, Crop, Resize, Switch, Merge and Subnet. The cook runs in
32-bit float, and a PNG is read and written at 8 bits, so a round trip changes no sample
by more than half a level. The pane shows the picture with its resolution and planes and
the value under the cursor. See [docs/COP.md](docs/COP.md). It reads and writes 8-bit
PNG only: no EXR, no 16-bit PNG, no image sequence and no GPU.

The **TOP Network** node schedules work. A TOP graph cooks to a list of work items:
each one has an id, a frame or a frame range, a partition, an index, the items it
depends on, an attribute dictionary, a state and the files it writes. It ships 12 nodes
(File Pattern, Range, Wedge, Split, Wait for All, Merge, Partition By Attribute, Filter By
Expression, Sort, Command, ROP Fetch and Subnet), so a `$F4` pattern becomes a real file
name, a wedge makes one branch per value and a Command runs a real shell command per item
and reads its exit code. The cook orders the items by dependency, runs them one at a time,
skips an item whose files are newer than its inputs, and marks everything downstream of a
failed item as skipped instead of done. The pane lists the items with their state and the
counts of every state, and shows the selected item's attributes and files;
`--top-cook <graph.json>` cooks a graph and writes its files, and `--top-bench` times a
1,000 item cook and a dependency sort. See [docs/TOP.md](docs/TOP.md). There is no farm:
no workers across machines, no threads, no priorities or retries, and no PDG Python.

The **Material Network** node is a shading graph that runs per pixel. A material is a
graph of 17 node kinds (Constant, Parameter, Dot, Cross, Normalize, Mix, Multiply, Add,
Pow, Noise, Checker, UV Lookup, Fresnel, Normal Map, Bump, Principled and Output) that
`src/shader.rs` compiles into an ordered program and evaluates at a point, given its
position, normal, view direction, UV and tangent frame. The Principled node holds base
colour, roughness, metallic, specular, emission and opacity, and the light model is
Lambert diffuse plus a GGX lobe with Schlick Fresnel, so a half grey surface facing one
unit light gives exactly 0.5 and a light sixty degrees off gives half of that. The pane
previews the graph on a shaded sphere and prints the selected node's value;
`--mat-render <png>` shades the SOP geometry into a PNG, and `--mat-stage <png>` shades a
LOP stage prim by prim through its `material:binding`. See
[docs/MATERIALS.md](docs/MATERIALS.md). It samples no texture files, and has no
MaterialX, no IOR glass, no subsurface, no shadows and no GPU.

MPM, Rigging, FEM and Crowd are real SOPs: an MPM snow/sand solver, an automatic skeleton
with skin weights, a tetrahedral FEM soft body, and steerable crowd agents. File → Export
USD Stage writes the display geometry as a stage with a camera, lights and a preview
material. Viscous, DOP and Driven still name the solver or data model they lack.
The reference-only shelf entries state what they need and never create a fake node: Curve
Bezier needs an editable Bezier-curve SOP, Draw Curve needs an interactive viewport curve
tool, Geometry Light needs mesh-area light sampling, Volume Light needs a
participating-volume pass, GL Light needs Houdini's GL light shader model, Caustic Light
needs a photon/caustic pass, and Portal Light needs portal importance sampling.

There is no asset manager. The viewport and the quick-render path tracer still use
vertex colour and one image texture; the material graph shades in the offscreen material
renderer only, with no shadows, no global illumination and no texture sampling. The JSON schema is
versioned, but UI and parameters can still change. Scene open accepts Stream JSON only. Model
import goes through a File SOP and reads geometry only: materials, textures, skinning, cameras
and animation in an FBX or glTF file are not imported. FBX support covers model meshes and
node transforms; materials, animation and non-mesh objects are ignored. Model files are capped
at 512 MB, FBX compressed arrays at 256 MB and glTF accessors at four million rows; glTF
buffers are bounds-checked before allocation.

## Releases

Stream uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html) and
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Pushing a `v*` tag runs
`.github/workflows/release.yml`, which builds and packages Windows, Linux and macOS
binaries, adds source archives and checksums, and publishes the GitHub Release. See
[docs/RELEASING.md](docs/RELEASING.md) for the maintainer steps and the local packaging
script.

## Contributing

Issues and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) lists the build
commands and the checks CI runs. Report security problems privately as described in
[SECURITY.md](SECURITY.md).

## License

Stream is released under the [MIT License](LICENSE).

Icons are Lucide 0.469.0 (ISC). The app and site use Pretendard (SIL Open Font License 1.1).
See [THIRD_PARTY.md](THIRD_PARTY.md) for notices and the included license files.
