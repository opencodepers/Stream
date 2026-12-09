# Roadmap: toward Houdini parity

Stream is a SOP workspace. Houdini is a full DCC, so "match 70%" only means
something once it is measured against a defined feature matrix rather than a
line count. This file is that matrix: what exists, what each milestone adds, and
the cumulative percentage each milestone is expected to reach.

**Measured 2026-12-09: 28.2%, rounded to 28%.** The counted table, the raw
numbers and the reproduction commands are in [PARITY.md](PARITY.md). The
percentages in the milestone table below are the original plan targets, not
measurements; the measured score is already above the M2 target.

Percentages are counted against Houdini 22's documented surfaces, by context
(SOP, POP/DOP, LOP, COP, TOP, CHOP, VOP/VEX, ROP, SHOP) plus the cross-cutting layers
(attributes and groups, curves, UVs, rendering, HDAs, scripting, the viewport
and the network editor). Every milestone is one or more pull requests, and the
percentage is re-measured when it lands, not promised in advance.

## Where Stream is now

| Area | State | Coverage |
| --- | --- | --- |
| SOP context | 507 node kinds (505 geometry SOPs): primitives, curves, deformers, combiners, attribute/group tools, UVs, remeshing, Subnet and For-Each | 42.2% of 1,197 documented SOP names (479 exact), 59.8% of core names, 5 of 8 data classes |
| Attributes and groups | point, primitive and detail attributes; point and primitive groups; group specs | 5 of 8 classes |
| POP/DOP simulations | Particle, Vellum, RBD, FLIP and Pyro SOPs: particles, cloth, rigid bodies, a particle fluid and grid smoke; no MPM, FEM, ocean, crowd or wire solver | ~40% |
| LOP/USD | ASCII `.usda` mesh import and export with normals and a `UsdPreviewSurface` material; no LOP stage | ~5% |
| COPs/TOPs/CHOPs | none; numeric keyframed channels only | ~2% |
| VEX/VOPs/Python/hscript | VEX-style wrangle expressions; no VOP networks, Python or hscript | ~8% |
| Shading, materials, textures | per-vertex `Cd` and `pscale`, one image texture in the still renderer; no shader graph | ~15% |
| Rendering | offline CPU still renderer: camera rays, scene lights, shadows, textures, AOVs, anti-aliasing, an edge-aware denoiser and PNG output; no path tracer, shader graph or render farm | ~35% |
| File I/O | OBJ, STL, glTF/GLB, FBX, ASCII USD meshes in; OBJ and ASCII USD out; scene JSON | ~7% |
| Viewport | grid, wireframe, ortho, four views, quad layout, transform tools | ~15% |
| Network editor | add menu, wiring, flags, undo, copy/paste, layout | ~30% |
| HDK/HDA/Engine | saved Subnet assets (`.streamhda`) with promoted parameters, types, defaults, ranges and child bindings; no asset manager or Houdini Engine | ~45% |
| **Overall** | | **28.2% measured (~28%)** |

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
re-based; the measured 28.2% is above the M2 target of 8% because the rubric
gives the UI shell and the data layer their own counted rows, not only SOP
names. The order of the remaining milestones is still the useful part.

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

Counted on 2026-12-08: of the 68 rows in Houdini's hotkey reference, 25 match
exactly and 9 more have the capability with a different chord or scope. That is
43.4% of the reference. A separate 48-item feature checklist scores 69.8% (32
full, 3 partial); the UI row is the mean, 56.6%. [PARITY.md](PARITY.md) lists
the method and the feature table.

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
