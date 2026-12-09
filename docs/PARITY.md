# Measured Houdini parity

This page replaces the old estimate with counted numbers.

- Measured: 2026-12-09.
- Houdini source: the 22.0.527 documentation set.
- Stream source: this repository, 507 node kinds.
- Reproduce: `python tools/parity.py houdini_sop.html houdini_keys.html`
  (use `python3` on macOS and Linux) after downloading the two documentation
  pages listed under [Reproduce](#reproduce).

## Result

| Area | Weight | Houdini | Stream | Score |
| --- | --- | --- | --- | --- |
| SOP operator surface | 35% | 1,197 documented SOPs, 8 attribute classes | 505 SOPs (507 kinds), 479 exact names, 5 attribute classes | 26.4% (25.0% exact) |
| Other contexts | 30% | 9 contexts | 1 (SOP) | 11.1% |
| Rendering and simulation | 15% | render engines and solvers | one still renderer with textures, AOVs and a denoiser; five solvers | 25.0% |
| UI shell | 12% | 68 hotkeys and 48 core features | 25 exact + 9 partial; 32 full + 4 partial | 57.1% |
| Data model | 8% | 8 attribute classes | 5 | 62.5% |
| **Overall** | **100%** | | | **28.2%** |

Rounded: **Stream covers about 28% of Houdini's documented surface on this
rubric**. The number is higher because Stream has 505 geometry SOPs, a working
viewport, most of Houdini's everyday scene-view keys, an offline renderer with
textures, AOVs and a denoiser, five solvers and an HDA parameter interface. It
is still far from 100%: Stream has one of Houdini's nine node contexts, a small
renderer, five solver families and no Houdini Engine.

## How each row is counted

### SOP operator surface: 26.4%

- Houdini's SOP documentation index lists **1,197** unique node pages.
- **845** remain after removing Labs (221), KineFX (91) and HeightField (40)
  pages.
- Stream has **507** node kinds. **505** are geometry SOPs; Camera and Light
  are scene objects, so they do not count here.
- Of those 505 names, **479 match a Houdini SOP label exactly**. The other 26
  use a different label (`PolyExtrude`, `PolyCap`, `Subnet`, `Group Create`,
  `Platonic Solid`, `Bbox`), an older or undocumented name (`Mountain`,
  `Taper`, `Debride`, `Path`, `Loft`, `Twist`, `Noise`, `Attribute`,
  `Attribute Adjust`, `For-Each`), a Labs node (`Capsule`) or a Stream name
  (`Align`, `Cone`, `Wave`). Exact matching is the conservative choice.
- Name breadth is **42.2%** of all documented SOPs and **59.8%** of the core set.
- A Houdini detail can store attributes and groups on points, vertices,
  primitives and details, plus point, vertex, primitive and edge groups: eight
  classes. Stream stores point, primitive and detail attributes and point and
  primitive groups: five classes. Depth is **62.5%**.
- The row multiplies breadth by depth, **42.2% × 62.5% = 26.4%**. Counting only
  the 479 exact names gives **25.0%**. An operator that reads only point floats
  cannot cover the surface of one that reads every class.

Counting core SOPs only gives 59.8% × 62.5% = **37.4%** for this row and **32.1%**
overall.

The depth limit is wider than attributes. Stream geometry is a triangle list
with positions, normals, colours and one scale value. Houdini also has polygons
with n-gons and quads, NURBS and Bezier surfaces, volumes and VDBs, packed
primitives and agents. Stream has none of those types.

### Other contexts: 11.1%

Houdini's node contexts are SOP, POP/DOP, LOP, COP, TOP, CHOP, VOP, ROP and
SHOP. Stream implements SOP. The other eight are absent, so the row is
**1 of 9**. SHOP is a legacy context, but it is still documented, so it counts.

### Rendering and simulation: 25%

Stream has six working systems:

- **Offline still renderer.** File → Render Still traces camera rays against the
display geometry with a BVH, shades it with the scene lights, tests shadows,
supersamples each pixel and writes a PNG. It also samples a PNG or PPM texture
through the `uv` attribute, writes normal, depth, albedo and UV AOVs, and runs
an edge-aware denoiser. It has no path tracing, shader graph or render farm.
- **Particle Sim SOP.** A deterministic particle system with staggered birth,
gravity, a lifetime, a ground bounce and a seed. The current frame drives it by
default; Manual Time, or a keyed Time channel, holds a fixed time. It accepts
points as an emitter.
- **Vellum SOP.** A Verlet cloth solver with structural, shear and bend
constraints, pins, wind and floor collision.
- **RBD SOP.** Rigid pieces with quaternion rotation, restitution and floor and
body-body sphere collisions.
- **FLIP SOP.** A particle-grid fluid with a spatial hash, density relaxation,
  wall collisions and a particle-to-grid pressure projection.
- **Pyro SOP.** A 3D Eulerian smoke grid with advection, buoyancy, dissipation
and Jacobi pressure projection.

The row scores **25%**: a working still renderer and five solver families, but
not parity with Karma, Mantra or the full Houdini FX toolset. The solvers are
small and single-threaded. There is no MPM, FEM, ocean, crowd or wire solver.

### UI shell: 57.1%

This row is the mean of two counted measures.

**Shortcuts: 43.4%.** The official hotkey page has **68** rows. Stream matches
**25** exactly and has the capability with a different chord or scope on **9**
more. A partial row counts as half: (25 + 4.5) / 68 = 43.4%.

Exact matches include `Tab`, `Space`+`H`/`A`/`G`, `W`, `D`, `Space`+`B`,
`Space`+`O`, `Space`+`1`–`4`, `S`/`T`/`R`/`E`, `Esc`, `F8`, `1`–`5`, and the
left/right frame arrows. Partial rows include the view chords (Stream uses
`Alt` with the mouse, not `Space`), selection add/toggle, and keyframing
(Stream uses `Shift`+`K` for every channel).

**Features: 70.8%.** This checklist counts 48 core UI features that the
Houdini docs name. A feature that works with a reduced scope counts as half.

| Status | Count | Features |
| --- | --- | --- |
| Full | 32 | Menus, shelves, toolbar, network editor, Tab add menu with filter, wiring, display/bypass flags, network boxes, sticky notes, node category colours, network layout, parameter pane, floating parameter pane, timeline/range/FPS, keyframes, shaded view, wireframe, grid, view tools, orthographic views, quad view, display options, transform handles, component selection, radial menu, tree view, spreadsheet columns, docking panes, status bar, undo/redo, asset error badges, channel editor |
| Partial | 4 | Template/render/lock flags (display and bypass only), snapping (magnet only), UI theme choices (one theme), HDA parameter interface (promoted, keyable parameters and save/load, no asset manager) |
| Missing | 12 | Node handles, node info popup, network bookmarks, parameter expressions, spare parameters, dope sheet, UV view, render view, compositing view, USD scene graph view, Python shell and hscript, Houdini Engine |

The mean, (43.4% + 70.8%) / 2, is **57.1%**. The feature list is a core subset,
not every dialog in Houdini, so this row flatters Stream less than a full
inventory would.

"Component selection" is full for picking. The five modes pick points, edges,
primitives and vertices, and marquee and Shift-add work. Downstream edits are
not equal yet: Delete builds a Delete SOP for point selections only. The
checklist counts the selection feature, not every operation that follows it.

### Data model: 62.5%

Eight attribute and group classes exist in Houdini. Stream stores five: point,
primitive and detail attributes, and point and primitive groups. Vertex
attributes, vertex groups and edge groups are still missing. See the SOP row
for the effect of this limit.

## What moves the score

These are arithmetic on the same weights, not promises:

| Change | Points added |
| --- | --- |
| Add one missing context, such as a LOP stage | +3.3 |
| Add 100 more SOP names with the same data model | +1.8 |
| Cover all eight attribute and group classes | +6.4 |
| Match all 68 documented hotkeys exactly | +3.4 |
| Complete all 48 UI checklist features | +1.8 |

A larger node library helps, but the data model and the missing contexts limit
the total. A full solver family or a USD stage moves the score more than another
hundred SOP nodes.

## Raw counts

| Count | Value |
| --- | --- |
| Stream node kinds (`NodeKind::PRIMARY` + `sop_presets::EXTRA`) | 507 |
| Stream geometry SOPs | 505 |
| Stream exact Houdini SOP name matches | 479 |
| Houdini documented SOP pages | 1,197 |
| Houdini Labs SOP pages | 221 |
| Houdini KineFX SOP pages | 91 |
| Houdini HeightField SOP pages | 40 |
| Houdini core SOP pages | 845 |
| Houdini documented hotkey rows | 68 |
| Hotkey rows matched exactly | 25 |
| Hotkey rows matched partly | 9 |
| UI checklist features | 48 |
| UI checklist full | 32 |
| UI checklist partial | 4 |
| UI checklist missing | 12 |
| Houdini node contexts | 9 |
| Stream node contexts | 1 |
| Houdini attribute and group classes | 8 |
| Stream attribute and group classes | 5 |

## SOP gaps behind the number

| Capability | Houdini | Stream |
| --- | --- | --- |
| Geometry types | polygons, NURBS, Bezier, volumes, VDBs, packed primitives, agents | triangles |
| Attribute classes | point, vertex, primitive, detail | point, primitive, detail |
| Group classes | point, primitive, edge, vertex | point, primitive |
| Simulation SOPs | Vellum, RBD, FLIP, Pyro, POP, MPM, FEM, ocean, wires, crowd | particle, Vellum, RBD, FLIP and Pyro SOPs |
| Volume SOPs | volume and VDB creation, conversion and shaping | none |
| USD | Solaris, LOP stage, SOP Import | ASCII `.usda` mesh import and export; no LOP stage |
| Rendering | Karma, Mantra, GL, render ROPs | viewport plus an offline CPU still renderer with textures, AOVs and a denoiser; no production engine |
| Scripting | VEX, Python, hscript, VOP networks | small VEX-style expression subset |
| HDAs and Houdini Engine | yes | Subnet assets (`.streamhda`) with a promoted parameter interface; no asset manager or Houdini Engine |
| File formats | many | six import formats, two export formats |

## Limits of this measurement

- The weights are a judgement. The raw counts are not.
- An operator name counts once. Parameter depth inside a shared name is not
  measured.
- Only 479 of the 505 SOP names match a Houdini label exactly. The other 26 are
  synonyms or Stream terms, so name breadth is a lower bound in one sense and
  an upper bound in another.
- The UI feature checklist is a 48-item core set, not every Houdini dialog.
- Houdini adds and renames SOP pages between releases, so the denominator
  moves. The date and version are part of the result.
- The hotkey row mapping is manual. The script records the row numbers it
  uses.
- Some new names implement a parameterised subset, not the full Houdini node.
  `Attribute Expression` and `Group Expression` use a gain/bias value or a
  threshold, not an arbitrary expression. `UV Layout` normalises the UV bounds
  instead of packing islands. `Unsubdivide` welds points instead of reversing a
  subdivision. The 300-row breadth batch in `src/sop_presets.rs` maps several
  names to one shared operation with different parameters; the name and the
  main effect are real, the full parameter set is not. The names follow
  Houdini; the depth does not.

## Reproduce

```sh
curl -sL https://www.sidefx.com/docs/houdini/nodes/sop/index.html -o houdini_sop.html
curl -sL https://www.sidefx.com/docs/houdini/start/hotkeys -o houdini_keys.html

# Windows
python tools/parity.py houdini_sop.html houdini_keys.html

# macOS and Linux
python3 tools/parity.py houdini_sop.html houdini_keys.html
```

The script reads `NodeKind::PRIMARY` from `src/nodes.rs`, reads the 300 rows in
`src/sop_presets.rs`, checks that the New shelf has one entry per primary kind,
and prints the table above. The tests check that the New shelf also holds all
300 breadth operators.
