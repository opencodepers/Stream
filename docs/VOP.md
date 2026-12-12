# The VOP network

A VOP network in Houdini is a graph of nodes with typed sockets: you wire them
together and they compute values per point or per primitive. Stream now has that
as one SOP node, in `src/vop.rs`. It sits beside the DOP, POP and FEM networks
and follows the same shape: one node, its settings, a graph, and a pane.

## The node

**VOP Network**, `NodeKind::VopNetwork`, one input:

- input 0: the geometry to run on. English is not needed here: the graph reads
  the geometry, it does not change its topology.

Parameters, in sheet order:

| Parameter | Meaning |
| --- | --- |
| Name | The network name, shown in the pane |
| Input attribute | The attribute a Parameter node reads, for example `amount` |
| Run on | Points or Primitives |
| VOP graph | The graph itself, as JSON |

The graph is one text parameter, so a scene saves and reopens it with everything
else. The pane writes it, and you can also edit the text by hand.

## The graph

```json
{
  "nodes": [
    { "id": 1, "kind": "Parameter", "inputs": [], "values": [0] },
    { "id": 2, "kind": "Constant", "inputs": [], "values": [0, 2, 0, 0] },
    { "id": 3, "kind": "Multiply", "inputs": [1, 2], "values": [] }
  ],
  "outputs": [{ "name": "f@twice", "from": 3 }]
}
```

- `id` is the node number, unique in the graph.
- `kind` is the node type name: `Add`, `Noise`, and so on.
- `inputs` has one entry per input socket, in socket order. An entry is the id
  of the node that feeds it, or `null` for a disconnected input.
- `values` holds the node's own numbers. What they mean depends on the kind.
- `outputs` lists the attributes the graph writes. Each one names an attribute
  and the node that feeds it.

Every node has one output. A wire connects a node's output to one input socket of
another node. Sockets are typed: `float`, `vector` or `colour`, and the pane
only offers sources whose type fits. A wire that would make a loop is refused,
and the graph reports a loop instead of cooking.

The graph is compiled once per cook: the nodes are sorted so every node comes
after the nodes it reads, and the wires become slots. The sorted list then runs
for every element.

## The nodes

| Node | Inputs | Output | Values |
| --- | --- | --- | --- |
| Constant | none | float, vector or colour | Type, X, Y, Z |
| Parameter | none | float or vector | Source |
| Add, Subtract, Multiply, Divide | a, b (float) | float | none |
| Pow | a, b (float) | float | none |
| Sin, Cos | v (float) | float | none |
| Dot | a, b (vector) | float | none |
| Cross | a, b (vector) | vector | none |
| Normalize | v (vector) | vector | none |
| Length | v (vector) | float | none |
| Noise | p (vector, optional) | float | Frequency, Amplitude, Offset X, Y, Z |
| Ramp | v (float) | colour | Stop 0-3, Colour 0-3 |
| Mix | a, b (colour), t (float) | colour | none |
| Compare | a, b (float) | float | Test: `<`, `<=`, `>`, `>=`, `==`, `!=` |
| Switch | a, b (float), index (float) | float | none |

What each one computes:

- **Constant** returns its value, in the type its Type value names.
- **Parameter** returns the value of the attribute named by the node's Input
  attribute parameter at that point, or one of `P`, `N`, the point number or
  the primitive number. A missing attribute reads as 0.
- **Noise** is Perlin noise at `p * frequency + offset`, times amplitude, in
  about -1 to 1. With `p` disconnected it uses the point position.
- **Ramp** reads the four stops as positions from 0 to 1 and a colour each, and
  interpolates linearly between the two stops around the input, clamping at the
  ends.
- **Compare** gives 1 when the test passes and 0 when it fails.
- **Switch** gives `b` when `index` is 0.5 or more, else `a`.
- **Pow** gives 0 when the base is negative or the power is not finite.

The conversion rules are the only coercion: a float becomes a vector or a colour
with all three parts equal, and a vector or a colour becomes a float as its
length. Those rules let a mismatched wire still cook, and the pane only offers
matching wires in the first place.

## Outputs and attributes

An output name sets the attribute name and, unless the wire type decides, its
type:

| Name | Result |
| --- | --- |
| `Cd` | point colour, also `attributes.vectors["Cd"]` |
| `N` | point normal |
| `P` | point position |
| `f@amount` | float attribute `amount` |
| `v@dir` | vector attribute `dir` |
| `c@tint` | vector attribute `tint` |
| `amount` | the type of the wire |

With Run on set to Points the values land in the point attributes. With
Primitives they land in the primitive attributes, one value per triangle, and
`P` and `N` become the primitive centre and face normal. A primitive output
never lands on the points.

The result is ordinary SOP geometry, so it renders, it caches and it goes
through any SOP after it.

## The pane

The **VOP Network** pane (`Pane::VopNetwork`), beside the DOP, POP and FEM
tabs in the lower dock. A VOP graph is play-free, so there is no transport bar:

- the result of the last cook, printed as a line per output with its type, its
  value count and its first three values, plus the node, step, point and
  millisecond count,
- the node list, one row per node with its type, its wires and its output type;
  click a row to select it,
- the selected node's type and its input sockets, each with a menu of the nodes
  that can feed it,
- the selected node's own values, as number fields or menus,
- an add node menu with all eighteen types, and a delete button,
- the outputs: an attribute name, a source node and a remove button, plus an add
  output button.

Edits are written straight back into the node's graph parameter, and the pane
re-runs the graph so the printed result matches what you see.

## Tests

Thirteen unit tests in `src/vop.rs` and one scenario runner in
`src/vop_scenarios.rs` cover the nodes, the graph, the wires, the binding, the
attribute names, the primitive class and the errors. The runner reads every `tests/vop/*.json` file,
so adding a case is adding a file.

| File | Proves |
| --- | --- |
| `grid_noise_ramp.json` | noise into a ramp gives the colour the hand computed ramp gives, point by point |
| `binding_amount.json` | one graph reads a named attribute on a grid and on a box |
| `primitive_class.json` | a primitive output lands on the triangles, not on the points |
| `arithmetic.json` | add, subtract, multiply, divide, pow, sin, cos, length and compare |
| `vector_math.json` | dot, cross, normalize and length on a three-four-five triangle |
| `output_names.json` | `f@`, `v@`, `c@` and `Cd` set the name and the type |
| `switch_compare.json` | compare drives a switch and a mix |
| `cycle_error.json` | a loop is reported instead of cooked |
| `unknown_node.json` | an unknown node type is named in the error |

The hand computed check found a real bug while this pass was written: the ramp
interpolated every segment from the first stop instead of the previous one, so
every colour between the second and third stop was wrong. The scenario file
compares each point against a ramp written out again in the test, and it failed
on the old code.

## Measured numbers

Release build, this laptop (Intel i5-1135G7), `--vop-bench`, three runs, exactly
100,000 points in one flat grid:

| Graph | Time | Per point |
| --- | --- | --- |
| 2 nodes, 2 steps, 1 output (Noise into Ramp into `Cd`) | 10.9-12.1 ms | 0.109-0.121 us |
| 8 nodes, 8 steps, 2 outputs (`Cd` and `f@amount`) | 17.3-19.8 ms | 0.173-0.198 us |

So a short graph costs about a tenth of a microsecond per point, and each extra
node adds about one hundredth of a microsecond. The graph is compiled once per
cook, so the node count matters only through the per-element loop.

The clock on this laptop varies, so the same command can move the times by a
few tens of percent between runs.

## What the VOP network still cannot do

- Eighteen nodes only. There is no wrangle node, no texture, geometry, volume,
  surface or shading VOP, and no subnetwork.
- No VEX code generation: the nodes are evaluated directly, so nothing compiles
  to VEX machine code and no VOP can be saved out as VEX.
- Typed sockets are float, vector and colour only: no int, matrix, string or
  array socket, and no struct.
- One output per node, so a node cannot give a vector and a float at once.
- The graph is a JSON text parameter, not a node editor with a wire canvas. The
  pane builds and wires it with menus and rows.
- There is no per-point loop, no for-each, and no access to neighbouring points
  or any geometry query. A node sees its own point and its own attributes.
- Running per primitive is new geometry only, not a real binding of primitive
  values onto points.
- No channel reference, no spare parameter binding, and no animation of a node
  value. A graph is static per scene.
- The cache is not involved: a VOP graph cooks with its node, every frame.
