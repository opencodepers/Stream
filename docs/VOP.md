# VOP networks

A VOP network is a visual VEX graph stored on a node. The same graph can run
inside a wrangle-style **VOP Network** SOP over geometry, or as the **VOP
Network** material type on a **Material Network** node. The graph is JSON in
the node's `VOP graph` / `Material graph` parameter, so it saves and loads with
the scene like every other node.

## Node library

Every node has typed input and output ports. A port type is `float`, `vector`,
`colour` or `int`; arithmetic, `Clamp`, `If/Choose` and `Switch` follow the
wired type, and `Mix` and `Ramp` output a colour.

| Node | Inputs | Output | Purpose |
| --- | --- | --- | --- |
| Constant | — | float, vector or colour | A stored float, vector or colour. |
| Parameter | — | float or vector | Bound input attribute, or `P`, `N`, point number, primitive number. |
| Float Parameter | — | float | A user float value. |
| Vector Parameter | — | vector | A user vector value. |
| Int Parameter | — | int | A user integer value. |
| Add, Subtract, Multiply, Divide | a, b | float, vector or int | Arithmetic. Divide by zero gives 0; vector arithmetic is component-wise. |
| Power | a, b | float or vector | `pow`, with negative bases clamped to 0. |
| Dot Product | a, b | float | Dot product of two vectors. |
| Cross Product | a, b | vector | Cross product of two vectors. |
| Normalize | v | vector | Vector normalisation. |
| Length | v | float | Vector length. |
| Sin, Cos | v | float | Sine and cosine. |
| Clamp | value, min, max | float or vector | Clamp; unwired min/max default to 0 and 1. |
| Mix | a, b, t | colour | Linear blend by `t` clamped to 0..1. |
| Compare | a, b | float | `a < b`, `<=`, `>`, `>=`, `==` or `!=` as 0 or 1. |
| Switch | a, b, index | float or vector | `b` when index >= 0.5, otherwise `a`. |
| If/Choose | condition, a, b | float or vector | `a` when condition >= 0.5, otherwise `b`. |
| Bind | — | float, vector or int | Read an attribute by name (`f@name`, `v@name`, `i@name`, `P`, `N`, `Cd`, `uv`, ...). A missing attribute reads as 0. |
| Bind Export | value | same type | Write a value to an attribute name and pass it on. |
| Global | — | float or vector | Global variables `P`, `N`, `uv`, `Time` (or `Frame`). |
| UV | — | vector | Texture coordinates: `@uv`, or `@uv2` when the Set field says `uv2`. |
| Noise | p | float | VEX `noise` scaled to -1..1, with frequency, amplitude and offset. |
| Ramp | v | colour | Four colour stops with positions. |
| Texture | uv | colour | Sample an image file (PNG or PPM, repeat-wrapped, bilinear) by UV. The file is in the File field; an empty path is an error on the node and a missing file is a runtime error. Unwired `uv` uses `@uv`. |
| Geometry Query | position, index | float or vector | Point count, primitive count, nearest point, neighbour count, or point position (`point(0, attr, index)`). Position defaults to `@P`, index to 0, attribute to `P`. |
| Volume Sample | position | float | Sample a named dense scalar field by position from a volume on the input geometry (for example a Volume SOP, alone or merged with a Grid). The field is looked up by name in the geometry's volume payloads; a missing field or an input without volumes returns 0. Position defaults to `@P`. |
| Light Colour | — | colour | Red, green and blue light colour values; defaults to white. Compiles to `light_color(r, g, b)`. |
| Light Intensity | — | float | Light intensity; defaults to 1. Compiles to `light_intensity(value)`. |
| Light Position | — | vector | Light position, default `(2, 3, 2)`. Compiles to `light_position(x, y, z)`. |
| Light Direction | — | vector | Light direction, normalised, default `(0, -1, 0)`. Compiles to `light_direction(x, y, z)`. |
| Light Shadow | position, direction | float | Shadow ray test from position along direction against the input mesh: 0 blocked, 1 lit. Defaults to `@P` and `@L`. Compiles to `light_shadow(position, direction)`. |
| Lambert | normal, light | float | Clamped Lambert term `max(0, dot(normalize(normal), normalize(light)))`. Defaults to `@N` and `@L`. Compiles to `lambert(normal, light)`. |
| Specular | normal, light, view | float | Blinn-style specular highlight with a Roughness value (default 0.25). Defaults to `@N`, `@L` and `@I`. Compiles to `specular(normal, light, view, roughness)`. |
| Fresnel | normal, view | float | Schlick Fresnel term with an IOR value (default 1.5). Defaults to `@N` and `@I`. Compiles to `fresnel(normal, view, ior)`. |
| Bump | normal, height | vector | Perturbs and normalises the normal from a height value and a Scale value (default 1). Height defaults to 0. Compiles to `bump(normal, height, scale)`. |
| Displace on Surface | position, normal, amount | vector | Moves position along the normal by amount. Defaults to `@P`, `@N` and 0. Compiles to `displace_surface(position, normal, amount)`. |
| Illum Loop | base colour, normal, light colour, light direction | colour | One-light illumination pass: base colour times ambient plus light colour times intensity times the clamped dot product. Base, light colour and light direction default to `@Cd`, `(1, 1, 1)` and `@L`; Intensity defaults to 1. Compiles to `illum_loop(base, normal, light_color, light_direction, intensity)`. |
| Subnetwork | in A, in B | same as its Sub Output | Hold its own inner VOP graph and expose two input ports and one output port. |
| Sub Input | — | vector | Inside a Subnetwork: read `in A` (port 0) or `in B` (port 1). |
| Sub Output | value | — | Inside a Subnetwork: set the value the Subnetwork passes on. |
| Output | value | — | Write the surface or geometry attribute named in its Target (`Cd`, `P`, `rough`, `refl`, `emit`, `alpha`, or any `f@name` / `v@name`). |

Older graphs with a `Graph.outputs` list (`name` + `from`) still compile beside
Output nodes. `c@name` forces a colour/vector output and `f@name`, `v@name`,
`i@name` force the matching type.

## Compilation

`Graph::compile_vex(target, bind)` walks the wires from every node with a
depth-first post-order visit. That gives a dependency order in which every
producer is emitted before its consumers. A node whose input is being visited
is a cycle: the error names that node and the compile fails without running
anything. An Output node with no input wired, an unknown node kind, a wire to
a missing node and a graph with no output are errors on the node too; the VOP
pane shows the message line and outlines the failing node in red.

Each node becomes a local VEX variable named after its node id (`v1`, `v2`,
...). Port types pick a local `float`, `vector` or `int`, and a conversion is
emitted where a wire changes type. For a geometry target the default bind
attribute is read through `f@bind` / `v@bind`; Output targets `P`, `N`, `Cd`,
`uv` and named attributes become `@P`, `@N`, `@Cd`, `@uv`, `f@name` or
`v@name`. For a surface target `Cd`, `rough`, `refl`, `emit`, `alpha`, `P`, `N`
and `uv` become the surface outputs the material renderer reads.

A Subnetwork compiles its inner graph inline at the point where the node sits,
with local names prefixed `s{id}_` so an inner node 3 of Subnetwork 5 becomes
`s5_v3`. Its `in A` / `in B` ports feed inner Sub Input nodes (port 0 or 1), and
the inner Sub Output node's value becomes the Subnetwork node's output. A
Subnetwork with no inner graph or no wired Sub Output is an error on that
node; Sub Input and Sub Output nodes at the top level are not added by the
canvas menus (they are only shown in the inner-network menu).

The Texture node lowers to `texture("file", uv)` and the Volume Sample node
to `volumesample("name", position)`; both are VEX builtins in the shared
standard library. Texture samples the real image file at the path in its File
field (PNG or PPM, repeat-wrapped, bilinear; an empty path is a compile error
and a missing file is a runtime error). Volume Sample looks up the field name in
the volumes carried by the input geometry (such as a Volume SOP, alone or merged
with a Grid), returns 0 when the field or volume is absent, and has no
procedural fallback. Light and shading nodes lower to `light_color`,
`light_intensity`, `light_position`, `light_direction`, `light_shadow`,
`lambert`, `specular`, `fresnel`, `bump`, `displace_surface` and `illum_loop`,
which run through the same interpreter and bytecode VM as the other builtins.
Light Shadow casts a shadow ray against the input mesh. Geometry Query lowers to
`npoints(0)`, `nprims(0)`, `nearpoint(0, position)`, `neighbours(0, index)` or
`point(0, attr, index)`.

### Copy and duplicate

`Graph::extract` copies selected nodes and only the wires whose two ends are
both selected, renumbering the copy from 1; `Graph::paste` gives the copied
nodes new ids, offsets them and remaps their internal wires. Selecting every
node and copying it therefore compiles to the same VEX source, and pasting
into another graph keeps the wires between the pasted nodes.

The emitted program is plain VEX source. It runs through the existing
`vex::run_mode` engine; there is no second interpreter. A missing bound
attribute is supplied as a zero column for the run, so a VOP Bind on a missing
attribute reads 0 while a plain VEX wrangle keeps its missing-attribute error.
The result goes back into the geometry, and the VOP pane prints the output
values from the last cook.

### Small example

A Grid input runs this graph (the scene in `docs/shots/vop/scene.json`):

```
Global Time -> Sin -> Multiply <- Constant (0, 0.45, 0)
Global P    -> Add  <- Multiply
Global N    -> Output (Cd)
Add         -> Output (P)
```

It compiles to:

```c
float v1 = @Time;
float v2 = sin(float(v1));
vector v3 = {0.0, 0.45, 0.0};
vector v4 = (vector(float(v2)) * vector(v3));
vector v5 = @P;
vector v6 = (vector(v5) + vector(v4));
vector v7 = @N;
@P = v6;
@Cd = v7;
```

The Grid moves in Y by `0.45 * sin(Time)` and takes its colour from the
normal. The integration test `tests/vop_network.rs` builds the same network in
a scene, cooks it with `hython` and checks every point position and `Cd`.

### Coverage and which nodes fall back

Every node kind the editor can add compiles to VEX. `VopKind::ALL` has 45 kinds
and all 45 are covered: Constant, Parameter, Float Parameter, Vector Parameter,
Int Parameter, Bind, Bind Export, Global, UV, Add, Subtract, Multiply, Divide,
Dot Product, Cross Product, Normalize, Length, Sin, Cos, Power, Clamp, Mix,
Compare, Switch, If/Choose, Noise, Ramp, Texture, Geometry Query, Volume
Sample, Light Colour, Light Intensity, Light Position, Light Direction, Light
Shadow, Lambert, Specular, Fresnel, Bump, Displace on Surface, Illum Loop,
Subnetwork, Sub Input, Sub Output and Output. The unit test
`every_node_kind_compiles_and_runs_through_vex` in `src/vop.rs` compiles and
runs each kind.

No VOP node falls back to a separate VOP interpreter, because there is none.
The VOP cook (`vop::run`) compiles the graph to VEX and runs that program
through the shared `vex::run_mode` engine; the VEX engine itself is
interpreted (a bytecode VM), so the compiled source is not native machine code.
A node that cannot compile is an error that names the node, never a silent
fallback: an unknown node kind, an Output node with no input wired, a cycle, a
Subnetwork with no inner graph or no wired Sub Output, and a Texture node with
an empty File path.

`compiled_vex_matches_the_vop_cook_on_the_same_geometry` in `src/vop.rs`
builds a 20-node network (Bind, Global P and N, UV, Noise, Ramp, two
Constants, Mix, Sin, Multiply, Multiply, Add, two Clamp bounds, Clamp, two
Outputs and two Bind Exports), compiles it, and runs the same grid geometry and
bind name through `vop::run` and through `vex::run_mode(program.source(), ...)`
directly. Positions, colours, output vectors and the output floats `wave` and
`banded` must agree within 1e-5. `compile_errors_name_the_node_that_cannot_compile`
checks the node id and message of an unknown kind and an unwired Output.

### Compile to VEX panel

The **Compile to VEX** button at the right of the VOP Network toolbar compiles
the selected node's graph on every frame while the panel is open: the same
`Graph::compile_vex(Target::Geometry, bind)` call the cook uses, with the
node's bind setting (`amount` when the bind field is empty). The panel sits
above the Result section in the pane's scroll area:

- A read-only frame shows the VEX source in the `code` type role, selectable,
  unwrapped, with its own scroll area when the program is longer than 14 lines.
  A summary line under the header shows the node count, output names, bind and
  line count, truncated with a tooltip when the pane is narrow.
- **Copy** puts the exact source text on the clipboard (the CopyText output
  command) and shows **Copied** for 1.5 seconds.
- A compile error prints `Node {id} ({kind}): {message}` (with the node's name
  in quotes when it has one) in the danger wash and does not offer Copy.
- The button toggles to **Hide VEX** while open. Selecting another node (or
  leaving the VOP pane) closes the panel.

The panel reads only tokens: `semantic.sunken` fill, the `border_subtle`
hairline, `semantic.ink` text, `semantic.success.ink` for the Copied note,
`semantic.danger.wash` / `line` / `ink` for compile errors, the
`components.kit.control` corner radius, `components.toolbar.pad` inner margin
and the `code` role for the source text. Light and dark themes use the same
roles.

The desktop app and the browser build share the same code path (`vop_vex_panel`
in `src/panes.rs`). In the browser, `?pane=vop` opens the docs VOP network
scene and `?pane=vop-vex` opens it with the panel shown, like the docs shots.
Unit tests: `vop_vex_panel_shows_source_copies_it_and_names_a_failing_node` in
`src/panes.rs` paints the panel and checks Copy emits the source as a CopyText
command and a failing Output shows `Node 7 (Output): ...` with no Copy button;
`compile_to_vex_button_opens_the_read_only_panel_and_copy_copies_the_source`
in `src/app.rs` clicks the toolbar button on the docs "vop" scene, checks the
panel opens, toggles to Hide VEX and Copy puts the full compiled source on the
clipboard. Shots: `docs/shots/vop-vex/vop-vex-{dark,light}-{1440x900,1280x800}.png`
and `vop-vex-browser-{dark,light}-{1440x900,1280x800}.png`.

## Using the editor

Select a **VOP Network** node (or a **Material Network** with Material Type
**VOP Network**). The network pane draws cards with input ports on the left and
the output port on the right, and curved wires between them. The Graph header
shows the node count, selected count and snap step (`snap 10`).

- Click a node to select it; Ctrl+click toggles nodes into the selection. Its
  parameters, including **Node name**, appear in the **VOP Node** section of the
  Properties pane, where inputs, values, text targets and Delete are editable.
- Click an output port to start a wire, then click an input port to connect it.
  Click empty canvas or press Escape to cancel. Wires that would make a loop
  are refused.
- Drag empty canvas to pan; use the mouse wheel to zoom around the pointer.
- Dragging a node moves the whole selection together. The dragged node snaps to
  the 10-unit grid. When its left, centre or right edge (or top, middle or
  bottom edge) comes within about 6 screen pixels of another node's edge, the
  node pulls onto that line and an accent guide line shows the alignment. The
  other selected nodes keep their offsets from the dragged node. Positions save
  with the graph.
- Hold Shift and drag on empty canvas to draw a marquee. Every node the box
  touches is **added** to the current selection; the previous primary node
  stays primary when it is still selected. Plain drag on empty canvas still
  pans.
- Click the canvas once and it takes keyboard focus, so these shortcuts keep
  working while the pointer is elsewhere on the window: **Ctrl+A** selects all
  nodes, **F** frames the selected nodes, **Home** or the **Fit** button fits
  all nodes, **Ctrl+C** copies selected nodes and the wires between them,
  **Ctrl+V** pastes with an offset, **Ctrl+D** duplicates with a small offset,
  and **Delete** or **Backspace** removes all selected nodes and their wires.
  Clicking another widget or pressing Escape releases the canvas focus.
- **Ctrl+Z** undoes and **Ctrl+Shift+Z** or **Ctrl+Y** redoes the last canvas
  edit: node moves, add, delete, paste, duplicate, wire connect, Sub Input /
  Sub Output, and edits made in the Graph pane's node, wire and output controls.
  Each VOP canvas keeps up to 64 steps. Undo restores the graph and the
  selection; a new or loaded scene clears the history. Subnetwork inner graphs
  and the Material Network VOP canvas have their own history.
- **+ Add node** opens a list of every top-level kind. Right-click the canvas
  opens the same list at the pointer. Select a Subnetwork to edit its inner
  graph below the main canvas; use **+ Sub Input**, **+ Sub Output** or
  right-click inside it, then open **Inner node parameters** to edit the
  selected inner node.
- Each card shows its node name, then kind, id and first text field.
- A compile error appears in the message line, as a red outline and red `!`
  marker on the node that caused it, and as a tooltip with the full message
  when you hover that node. The last output values are printed above the
  canvas.
- **Compile to VEX** at the right of the toolbar opens the read-only VEX source
  panel with its **Copy** button; a compile error in the panel names the node.
  The panel closes when you select another node or leave the pane.

The documentation scene in `docs/shots/vop-canvas/scene.json` uses the Grid to
show Texture, Geometry Query, Volume Sample and a selected Subnetwork together.
The shots `docs/shots/vop-canvas/1440x900.png` and `1280x800.png` show the
canvas with nodes 4, 5 and 6 selected and the Graph header showing the
selection count and snap step.

The shots `docs/shots/vop-finish/1440x900.png` and `1280x800.png` show the
finished canvas: a Grid merged with a real Volume SOP runs an 18-node VOP
network with Light Colour, Light Direction, Light Intensity, Light Shadow,
Lambert, Specular, Fresnel, Bump, Displace on Surface and Illum Loop. The
Volume Sample reads the Volume SOP's `density` field, the Texture reads
`docs/shots/vop-canvas/checker.png`, and the selected Illum Loop node shows its
light inputs in the Properties pane. The canvas header shows `snap 10`,
selection count and the shortcut reminder bar.

On a Material Network, choose Material Type **VOP Network** and give it the
same kind of graph. Output targets `Cd` and `rough` set the surface colour and
roughness; `refl`, `emit` and `alpha` work as on a VEX Surface.

## Known gaps

- The node set is a useful subset (45 kinds including UV and Output; all 45
  compile to VEX, see Coverage above), with Light, shading, Texture and Volume
  Sample nodes included. There are no node
  groups, notes, light loops over multiple lights or a node search box. Canvas
  edits have their own undo history; changes made outside the VOP pane (for
  example HScript or a Python panel editing the node parameters) still undo
  through the scene history, not the canvas history.
- Volume Sample reads dense scalar volumes made by the Volume SOP (or merged
  into the input geometry) by field name; sparse VDB volumes and multi-field
  grids other than the payload's named field are not supported yet.
- Texture reads PNG/PPM files with repeat wrapping; no EXR, HDR, atlas or
  colour-space conversion yet.
- Subnetwork editing shows one inner level. Nested subnetworks compile, but
  the pane does not open a second inner level for editing.
- Only one output port per node; multi-output nodes are not modelled.
- Profile/Attribute Promote-style VOP nodes and Houdini `.vfl`/`.vop` file
  import/export are not supported.
- A Material Network with VOP Network type edits its graph on the material
  pane canvas; it does not share the VOP Network SOP node's selected-node
  state.
- The VEX engine is interpreted (bytecode VM). "Compile to VEX" emits VEX
  source for that shared interpreter, not native machine code. There is no
  separate VOP interpreter and no VOP node falls back to one.
