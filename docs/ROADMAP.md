# Roadmap: toward Houdini parity

Stream is a SOP workspace. Houdini is a full DCC, so "match 70%" only means
something once it is measured against a defined feature matrix rather than a
line count. This file is that matrix: what exists, what each milestone adds, and
the cumulative percentage each milestone is expected to reach.

[PARITY.md](PARITY.md) is now an item-by-item audit against Houdini 20.5: 319
capabilities, 182 done, 127 missing and 10 partial, each with a file name or the
missing system. There is no percentage score. The coverage values and milestone targets
below are planning estimates from 2026-12-08 and are kept only to show the
original order.

Percentages are counted against Houdini 22's documented surfaces, by context
(SOP, POP/DOP, LOP, COP, TOP, CHOP, VOP/VEX, ROP, SHOP) plus the cross-cutting layers
(attributes and groups, curves, UVs, rendering, HDAs, scripting, the viewport
and the network editor). Every milestone is one or more pull requests, and the
percentage is re-measured when it lands, not promised in advance.

## Where Stream is now

| Area | State | Coverage |
| --- | --- | --- |
| SOP context | 523 node kinds (521 geometry SOPs): primitives, curves, deformers, combiners, attribute/group tools, UVs, remeshing, topology, subdivision, terrain, MPM, FEM, Crowd, Rig, Subnet and For-Each | 42.2% measured before the labs and effects systems; 8 of 8 data classes |
| Attributes and groups | point, vertex, primitive and detail attributes; point, vertex, primitive and edge groups; group specs | 8 of 8 classes |
| POP/DOP simulations | Particle, Vellum, RBD, FLIP, Pyro, Wire, Ocean, Hair Guides, MPM, FEM, Crowd and Rig SOPs: particles, cloth, rigid bodies, a particle fluid, grid smoke, a cable solver, wave surfaces, snow/sand, a soft body, steering agents and a skinned skeleton; no production ocean or DOP network | ~45% |
| LOP/USD | ASCII `.usda` mesh import; stage export with a mesh or point instancer, camera, lights and a `UsdPreviewSurface` material; no LOP network or stage editing | ~20% |
| COPs/TOPs/CHOPs | none; numeric keyframed channels only | ~2% |
| VEX/VOPs/Python/hscript | a VEX interpreter (types, structs, control flow, functions, strings, dictionaries, 72 built-ins, geometry queries and creation, four run modes), a Python SOP, Python parameter expressions, hython with HOM, startup scripts and Python parameter expressions; no VOP networks or hscript | 17 of 23 audit rows are Done |
| Shading, materials, textures | a 17 node shading graph, VEX Surface and bounded VEX Displacement, VEX Light and VEX Shadow on scene lights, per-vertex `Cd` and `pscale`, one image texture in the still renderer; no texture files in a shader, MaterialX or VOP shader network | ~30% |
| Rendering | offline CPU renderer: camera rays, scene lights, shadows, textures, AOVs, anti-aliasing, an edge-aware denoiser, PNG/EXR/JPG output, HDR `.hdr`/`.exr` environment lights with luminance importance sampling and MIS in the path tracer, and 16 bounces; local render farm queue (`stream farm serve`, `stream worker`, Queue pane); no shader graph, HQueue/Deadline/Tractor or PDG farm integration | ~48% |
| File I/O | OBJ, STL, glTF/GLB, FBX, ASCII USD and `.bgeo`/gzip `.bgeo.sc` polygon meshes in; OBJ, ASCII USD and `.bgeo`/gzip `.bgeo.sc` out; scene JSON | ~8% |
| Viewport | grid, wireframe, ortho, four views, quad layout, transform tools | ~15% |
| Network editor | add menu, wiring, flags, undo, copy/paste, layout | ~30% |
| HDK/HDA/Engine | saved Subnet assets (`.streamhda`) with promoted parameters, types, defaults, ranges and child bindings; Houdini `.hda`/`.otl` reader for INDX and gzip/cpio containers with section listing (`stream addons sections`), operator definitions with parameter templates, tabs, groups and promoted parameters (`stream addons params`), install/list/remove store (`stream addons install|list|remove`, MCP `stream_addons_*`), Add-ons pane, network Add menu that creates add-on nodes whose template parameters, operator snapshot and colour save in the scene JSON, asset Python (`PythonModule`, `OnCreated`, parameter callbacks, `OnParmChanged`) in the shared Python runner with not-run reports, see [ADDONS.md](ADDONS.md); no asset manager or Houdini Engine | ~48% |
| Visual system | three-tier token engine (core scales, semantic roles, component tokens), Full Spectrum light and dark palette, 22 px dense / 28 px comfortable scale, CSS-independent egui/kbar kit adapter, typography roles, primitive layer wired through the panels, Workbench specimen pane, Settings screen (live component settings written as token overrides, versioned desktop file and browser `localStorage`, Reset, clear fallback message), audit and design-system docs (`docs/THEME.md`, `docs/AUDIT.md`, `docs/DESIGN_SYSTEM.md`) | tokens, typography, primitives, workbench, settings, audit and docs done |
| **Overall** | | **Audited in [PARITY.md](PARITY.md); no score** |

## Milestones

| # | Milestone | Adds | Target overall |
| --- | --- | --- | --- |
| M1 | Attribute and group data layer | **Done.** Named float/vector/color attributes, point groups, group specs, spreadsheet columns, Attribute Adjust, Group Create | 5% |
| M2 | SOP depth | **Done.** Remesh, PolyReduce, PolyBevel, PolyExtrude with groups, Boolean, UV-free cleanup, Attribute Transfer/Blur/Copy, Group Combine/Expand, plus the 100-, 200- and 300-operator breadth batches | 8% |
| M3 | Curves and the viewport tool | Editable Bezier/Path in the viewport, Draw Curve, curve ops (Resample, Carve, Refine, Ends, Join), component selection modes, display options | 11% |
| M4 | UVs and shading | UV attribute, UV Project/Flatten/Unwrap, attribute-driven materials, image textures, a small shader graph | 16% |
| M5 | Subnets and loops | Subnets, For-Each with metadata, Compile Blocks, Switch and Blast by expression | 20% |
| M6 | VEX | A VEX subset (wrangle SOP, point/prim attributes, `@P`, `@Cd`, `neighbour`, loops), a VOP network compiling to the same | 27% |
| M7 | Renderer | Karma-like CPU path tracer: materials, lights, sampling, denoise-lite, render ROP with a file output | 35% |
| M8 | Simulations | Vellum (cloth/grains), RBD, FLIP, Pyro, POPs with caching to disk and a SOP Solver | 48% |
| M9 | USD/Solaris | A LOP stage, SOP Import, scene graph instancing, a USD file format | 56% |
| M10 | COPs, TOPs, CHOPs | Compositing network, PDG scheduler, CHOP channels driving parameters | 64% |
| M11 | HDAs and packaging | Digital assets, a Python expression subset, Houdini Engine-style parameter interface, packaging and signing | 70% |

That ordering is deliberate: attributes and groups come first because almost
every later operator reads them, and USD, simulations and the renderer each need
the attribute layer to be meaningful.

M1 and M2 are done. The target column is the original estimate and is not
re-based. The order of the remaining milestones is still the useful part; the
concrete build order is at the end of [PARITY.md](PARITY.md).

## Visual system

The owner's visual-system batch runs before more feature code:

- [x] **Three-tier tokens:** Tier 1 core scales, Tier 2 semantic roles with WCAG AA pairs in light and dark, Tier 3 component tokens per primitive, contrast tests in both themes and a guard test that no widget module hard-codes a colour (`src/tokens.rs`, `docs/THEME.md`).
- [x] **Typography:** twelve roles on bundled Source Sans 3, Inter 4.1 with tabular digits for numbers, micro-UI and data, JetBrains Mono for code and paths, explicit whole-pixel line heights, measured and character truncation rules, pixel-snapped baselines, tests (`src/type_scale.rs`, `tools/tabular-inter.py`, `docs/THEME.md`).
- [x] **Primitives wired through real panels:** Spectrum-grade inputs, selects, comboboxes, checkboxes, radios, switches, sliders with value boxes, steppers, colour and gradient, segmented controls, tabs, tables, property grids, split panes, drawers, flying panels, badges, pills, tooltips, toasts and dialogs; replace the raw egui controls in Stream's panels, using the shared kit where it fits.
- [x] **Workbench, audit and docs:** the **Workbench** pane (`src/workbench.rs`) is a live specimen covering every primitive and state in four columns, with header switches for theme and density and `--density comfortable` for the desktop shot (browser `?pane=workbench`); nine defects found and fixed in the specimen, primitives, panels, spacing and Settings screen are recorded in `docs/AUDIT.md`; `docs/DESIGN_SYSTEM.md` is the working guide; README section, shots (desktop, browser, comfortable, 1440x900 and 1280x800, light and dark) and `docs/THEME.md` links updated.
- [x] **Settings screen:** `Pane::Settings` (File → Settings…, Windows → Settings, Settings button in the Workbench header, `--ui-shot settings`, browser `?pane=settings`) opens the whole component workbench as the settings view, with a live band for theme (System/Light/Dark), density, font scale, accent colour, toolbar gap and pad, row height, control height and corner radius, plus Reset to defaults. The choices write Tier 2/Tier 3 token overrides through `tokens::tokens_with`, persist as version 1 JSON in `STREAM_SETTINGS_DIR/settings.json` or `~/.stream/settings.json` on desktop and `localStorage` in the browser, load on start, and an older, newer, broken or out-of-range file falls back to defaults with a clear message. `tests/settings.rs` renders the real pane and checks every changed setting reaches the painted shapes; workflow, browser and Settings shots are in `docs/shots/visual-system/` (`settings-*`, `workbench-*`). Limits: kit-drawn widgets keep the kit's fixed 4 px control radius and 6 px overlay radius; font scale moves text roles and kit text, not icons or bar heights.

Remaining after the batch: more feature code (SOPs, contexts, renderer, farm integrations) resumes once the visual system is signed off.

## HDA and extensibility

- **Third-party Houdini add-ons:** `.hda` and `.otl` assets from Houdini are read as far as their readable sections go. Item 1 adds the container reader: INDX index archives, gzip/cpio archives, nested operator archives and gzip sections, listed with names and sizes by `stream addons sections <file>`; corrupt and unknown input gives a clear error that names the section. Item 2 turns the readable sections into operator definitions: type name, label, inputs and outputs, and parameter templates (float, int, toggle, menu, string, ramp, vector) with defaults, ranges, menu items, promoted flags, order, tabs and groups, printed by `stream addons params <file>`. Unreadable items are reported in an issue list, and `src/addons/ui.rs` draws the parameters from the templates alone. Item 3 installs and uses assets: `stream addons install|list|remove` (also MCP tools `stream_addons_install`, `stream_addons_list`, `stream_addons_remove`) copy the original file into `~/.stream/addons` and write a registry; the Add-ons pane lists installed assets and their operators; the network Add menu creates an add-on node that shows the template-driven controls and its promoted parameters; the node snapshots the operator so a saved scene reloads with its values, colour and templates without the asset installed. The Contents child network is not cooked, so the node passes its first input geometry through, and the browser keeps installed assets in memory for the page session. Item 4 runs the asset's Python in the shared Python runner: `PythonModule` loads once per operator, `OnCreated` runs on node creation, and a parameter's `script_callback` plus the operator's `OnParmChanged` section run on parameter changes, with `hdaModule()`, `setColor` and `Parm.set` writing back to the node. Every handler that is not run (`OnInputChanged`, HScript handlers, other event sections, all sections in the browser) is listed in a report on the node, shown in the Parameters pane and saved in the scene. Scope and limits are documented in docs/ADDONS.md at the end of this batch.

## Houdini UI and keyboard parity

Sources: SideFX's [hotkey quick reference](https://www.sidefx.com/docs/houdini/start/hotkeys),
the [network editor shortcut reference](https://www.sidefx.com/docs/houdini/network/shortcuts.html)
and [viewing the scene](https://www.sidefx.com/docs/houdini/basics/view.html).

Stream already matches Houdini where it can: `S`/`T`/`R`/`E` for the Select,
Move, Rotate and Scale tools, `Esc` for the view tool, `W` for wireframe,
`G` for the grid, `Tab` for the add menu, `Home` for framing the network, and
`Ctrl+Z`/`Ctrl+Shift+Z`/`Ctrl+Y` for undo and redo. Where Stream cannot use
Houdini's exact chord yet, the divergence is listed here instead of being left
implicit.

The README table lists the shortcuts Stream supports and the Houdini chords it
does not match. [PARITY.md](PARITY.md) counts each missing UI capability as a
separate item instead of a percentage.

| Houdini | Stream today | Gap |
| --- | --- | --- |
| `Space` held = temporary view tool | `Space`-held chords work; `Space` alone is playback on release | A held `Space` with no chord should tumble the view |
| `Space`+`H` / `A` / `G` home grid / all / selected | supported, plus plain `H` / `A` / `F` | done |
| `Space`+`1`–`5` perspective / top / front / right / UV | `Space`+`1`–`4` | No UV view yet; needs UVs (M4) |
| `1`–`5` selection modes (objects, points, edges, primitives, vertices) | `1`–`5` modes, click and marquee pick each kind, Shift adds | Delete builds a Delete SOP for point selections only |
| `F8` object/component toggle | supported | done |
| `Space`+`B` single/quad viewports, `Space`+`E` view all | `Space`+`B` splits the scene view into persp/top/front/right | `Space`+`E` view all still missing |
| `D` display options | supported | done |
| `Q` repeat last tool | supported | done |
| `Enter` node handles, `C` radial menu | `C` radial menu over the scene view | Node handles still missing |
| `X`/`C`/`V` grid/primitive/point snapping | magnet toggle; `C` is the radial menu | Needs the modifier keys during a tool drag |
| Network: `=` File node, `Shift+O` network box, `Shift+P` sticky note, `P` floating parameter pane, `H`/`G` frame all/selected | `Tab`, `Home`, the node menu, display and bypass flags, `=` File SOP, `Shift+P` sticky notes, `Shift+O` boxes, `P` floating parameters | done |

The rule for closing these: a row is only ticked when the chord behaves like
Houdini's, including the modifier and the pointer context, and a test covers it.

## Browser application (planned; not shipped unless checked off)

The native desktop application remains the primary full-capability product. A continuously updated browser version is also a product goal, not merely a marketing page or static demo.

- [ ] Establish a real browser application with its own documented build and deployment pipeline.
- [ ] Keep the browser build continuously updated from approved changes to this repository; use preview deployments for testing and a stable release channel for users.
- [ ] Show the browser app's version/build identifier and make release status clear.
- [ ] Support browser-native project creation, editing, saving, import and export wherever the underlying feature can run safely in a browser.
- [ ] Use WebAssembly and WebGPU where they are supported and appropriate; provide a clear fallback or explain the limitation when a browser lacks a required capability.
- [ ] Keep browser work local-first. Do not make an account, subscription, paid service or cloud storage mandatory.
- [ ] Add browser-specific automated tests and smoke tests, including project round-trips and representative workflows.
- [ ] Track browser support and limitations explicitly. Do not mark a feature complete merely because the desktop implementation exists; verify it in the browser build.
- [ ] Preserve the native desktop application and its existing workflows. Browser limitations must not silently reduce desktop functionality.
- [ ] Do not claim desktop/browser feature parity until each relevant workflow has been tested in both environments.

### Agent instructions

Treat this file as the canonical roadmap for this repository. Update the existing sections and checkboxes in place; do not create a competing roadmap or copy this roadmap into another file. Preserve the current release history, evidence requirements, known limitations and project-specific scope. Never mark work as done without implementation and verification evidence. Browser work is planned until the relevant checkbox is checked with proof. Do not infer that a browser version already exists from this roadmap entry.
