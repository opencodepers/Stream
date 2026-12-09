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

![The Stream workspace: a shaded torus, SOP network, parameter sliders and a full-width timeline](site/assets/img/hero.png)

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

- **The network is the interface.** 507 operators across generators, modifiers and
  combiners, with ordered inputs, cycle rejection and a single display flag.
- **A real viewport.** Shaded and wireframe display, a ground grid, transform tools,
  orthographic views and framed geometry — rendered with wgpu.
- **Stills and solvers.** File → Render Still traces the display geometry with shadows,
  textures, AOVs, anti-aliasing and a denoiser. Particle, Vellum, RBD, FLIP and Pyro SOPs
  run on the timeline with manual-time overrides.
- **A timeline with room.** Transport, current frame, playback mode, In/Out range, FPS and
  a full-width ruler. Keys appear on the ruler and scrub with it.
- **Bring your own models.** A File SOP reads OBJ, ASCII/binary STL, glTF 2.0 (embedded,
  external or GLB), ASCII/binary FBX meshes and ASCII USD (`.usda`). Drag a model onto the window and it lands
  set as the display operator, ready for Transform, Subdivide and Merge.
- **Plain files.** Scene JSON at schema version 2, OBJ export with positions, vertex
  colors, normals and triangle faces, ASCII USD export with normals and a preview material,
  and `.streamhda` HDA assets with promoted parameters.
- **One visual language.** The same hexagon-and-play Stream mark is used by the title bar,
  window icon, taskbar icon and website; every other toolbar and pane icon is a Lucide icon
  on a shared grid with one border and spacing system.
- **A small codebase.** Twenty-seven product modules plus a test-only UI harness,
  no plugin runtime and no external renderer.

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
```

`--shot` still needs a GPU and a window server. For headless Linux, run under Xvfb with a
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
- `site/docs/index.html` — reference covering the workspace, all 507 operators, viewport,
  network, animation, files, shortcuts, CLI, architecture and current limits

The site is not deployed by the build. Point any static host at `site/` when you want it
online.

## Status

Stream is pre-1.0 and built around a SOP graph. Font, Platonic Solid and Path are real
generators; Camera and Light are scene objects backed by the viewport (look-through cameras
and six light types: point, spot, distant, area, ambient and environment). Those shelf
entries create their real node when clicked or dragged onto the Network, and up to four scene
lights are evaluated at once.

Measured against Houdini's documented surface on 2026-12-09, Stream covers about 28%.
The counted table, weights and reproduction steps are in [docs/PARITY.md](docs/PARITY.md).

Solver and data-model contexts that Stream does not implement (including LOP/USD, MPM,
rigging, viscous, ocean, DOP, FEM, Wires, crowd and Driven) open their nearest real SOP
toolshelf and name the missing solver or data model. The Vellum context now opens the
Vellum cloth SOP. The reference-only shelf entries state what they need and never create a
fake node: Curve Bezier needs an editable Bezier-curve SOP, Draw Curve needs an interactive
viewport curve tool, Geometry Light needs mesh-area light sampling, Volume Light needs a
participating-volume pass, GL Light needs Houdini's GL light shader model, Caustic Light
needs a photon/caustic pass, and Portal Light needs portal importance sampling.

There is no shader authoring, path tracer or asset manager; the offline renderer has no
materials beyond vertex colour and an image texture. The JSON schema is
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
