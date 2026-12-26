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
| Noise | p | float | VEX `noise` scaled to -1..1, with frequency, amplitude and offset. |
| Ramp | v | colour | Four colour stops with positions. |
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

## Using the editor

Select a **VOP Network** node (or a **Material Network** with Material Type
**VOP Network**). The network pane draws cards with input ports on the left and
the output port on the right, and curved wires between them.

- Click a node to select it. Its parameters appear in the **VOP Node** section
  of the Properties pane, where inputs, values, text targets and Delete are
  editable.
- Click an output port to start a wire, then click an input port to connect it.
  Click empty canvas or press Escape to cancel. Wires that would make a loop
  are refused.
- Drag a node card to move it; the position saves with the graph.
- A compile error appears in the message line and as a red outline on the node
  that caused it. The last output values are printed above the canvas.

On a Material Network, choose Material Type **VOP Network** and give it the
same kind of graph. Output targets `Cd` and `rough` set the surface colour and
roughness; `refl`, `emit` and `alpha` work as on a VEX Surface.

## Known gaps

- The node set is a small useful subset (27 kinds including Output). There are no
  texture, geometry query, volume, light or subnetwork nodes, and no node
  groups, notes or copy/paste on the VOP canvas.
- The VOP canvas has no pan or zoom, and uses a fitted layout with drag
  positions; there is no snap, grid or undo inside the canvas beyond the
  normal scene undo.
- Only one output port per node; multi-output nodes are not modelled.
- Profile/Attribute Promote-style VOP nodes and Houdini `.vfl`/`.vop` file
  import/export are not supported.
- A Material Network with VOP Network type edits its graph on the material
  pane canvas; it does not share the VOP Network SOP node's selected-node
  state.
- The VEX engine is interpreted; there is no compiled VEX backend.
