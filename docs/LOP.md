# The LOP network

A LOP network in Houdini describes a USD stage with a node graph: nodes add
prims, bring in references and sublayers, and the stage composes them. Stream
now has that as one SOP node, in `src/lop.rs`, with its own layer and prim model
in Rust.

The node follows the same shape as the DOP, POP, FEM, VOP and CHOP networks: one
node, its settings, a graph, and a pane. A stage description is play-free, so
there is no transport bar.

## The node

**LOP Network**, `NodeKind::LopNetwork`, one input:

- input 0: geometry to pass through. A LOP network describes a stage, not
  geometry, so the input goes straight out unchanged.

Parameters, in sheet order:

| Parameter | Meaning |
| --- | --- |
| Name | The network name |
| LOP graph | The graph itself, as JSON |

## The stage model

The model is three levels: a stage holds layers, a layer holds prims, and a prim
has a path, a type, attributes and a transform.

```text
Stage
  layers: [Layer, Layer, ...]      strongest first
Layer
  name, default_prim, prims        BTreeMap<path, Prim>
Prim
  path    "/root/geo/box"
  kind    "Xform", "Mesh", "Cube", ... or "" for an over
  attributes
          name -> AttrValue
```

An attribute is one of `float`, `double`, `int`, `bool`, `token`, `string`,
`float3`, `color3f`, `matrix4d` or `rel` (a relationship). A transform is the
`xformOp:transform` attribute, so it composes like every other attribute.

Prims are named by path, `/root/geo/box` style. A prim with children opens a
block in the file, and the path is the nesting.

### How layers compose

The rule is written down and the code follows it exactly:

1. **Order.** A stage's layer list runs strongest to weakest. The root layer is
   first. Its sublayers follow in order: the first sublayer is stronger than the
   second, and a sublayer's own sublayers come directly after it.
2. **Prims.** A prim exists in the composed stage when any layer has a spec for
   its path. The strongest layer that carries a type sets the type. A layer
   makes an `over` when it only overrides attributes, and an over carries no
   type, so a weaker layer's type survives.
3. **Attributes.** An attribute takes the opinion of the strongest layer that
   carries it. Attributes do not add up; the strongest opinion replaces the
   weaker one.
4. **References.** A reference maps the referenced stage's default prim onto the
   target prim. The prims of a referenced `/root/geo/box` land at
   `target/geo/box`. A reference layer is weaker than every layer beside it, so
   a local opinion always wins over a referenced one.
5. **Merging two stages.** Merge puts the first input's layers before the second
   input's, so the first input wins an attribute both of them carry.

Flattening composes the stage into one layer, and that layer is what `.usda` is
written from. The flat layer keeps every composed attribute and the default prim
of the strongest layer that has one.

## The nodes

| Node | Inputs | Fields | What it does |
| --- | --- | --- | --- |
| Stage | none | Layer name, Open file | Makes a layer with a root prim, or opens a `.usda` file as the root layer |
| Sublayer | input | Sublayer file | Reads a `.usda` file into a weaker layer of the stage |
| Reference | input | Reference file, Target path | Reads a `.usda` file and puts its prims under the target prim, weaker than local opinions |
| Xform | input | Prim path, Prim type, translate, rotate, scale | Makes a prim with a type and a transform |
| Transform | input | Prim path, translate, rotate, scale | Sets the transform on every matching prim |
| Modify | input | Prim path, Attribute, Type, value | Sets an attribute on every matching prim |
| Merge | a, b | none | Combines two stages, the first stronger |
| Group | input | Collection, Match | Writes a USD collection of the matching prims on the default prim |
| Assign Material | input | Material path, Match | Writes `material:binding` on the matching prims |
| Switch | a, b | Input | Passes one input stage through |
| Subnet | input | Nested graph | Runs a nested LOP graph on the input stage |

Every node does real work on the stage: a node that matches no prim is an error,
not a silent pass. A wire that would make a loop is reported instead of cooked.

### Match rules

Xform, Transform, Modify, Group and Assign Material take a rule:

- an empty rule matches every prim;
- a rule that starts with `/` matches that prim and everything under it, so
  `/root/geo` selects `/root/geo`, `/root/geo/box` and so on;
- any other rule is a glob on the prim's own name, so `box*` selects `box`,
  `box_top` and not `table`. `?` matches one character.

### Subnet

A Subnet holds its own LOP graph in a text field. The nodes inside it run on the
Subnet's input stage, so a Subnet is a group of nodes that reads as one node.

## Flatten and write

`--lop-flatten <graph.json> <out.usda>` cooks a LOP graph, flattens it and writes
the `.usda`. It prints the node count, the layer count and the prim list:

```sh
./target/release/stream.exe --lop-flatten assets/demos/lop_graph.json /tmp/flat.usda
```

The pane shows the same text for the last cook, so an edit to a node changes the
flat result.

## What the `.usda` reader and writer cover

The writer and the reader cover the same subset, so our own output reads back
identical: writing, reading and writing again gives the same text.

**Written and read:**

- the `#usda 1.0` header with `defaultPrim`, `metersPerUnit` and `upAxis`,
- nested `def <Type> "<name>"` prims and `over "<name>"` specs,
- attributes of type `float`, `double`, `int`, `bool`, `token`, `string`,
  `float3`, `color3f` and `matrix4d`,
- `rel` relationships with one target or a list of targets,
- `uniform token[] xformOpOrder` next to a transform.

**Not written and not read:**

- binary `.usdc` and `.usdz`,
- payloads, variants, inherits, specializes and any composition arc other than a
  sublayer and a reference,
- schemas and their required attributes, applied API schemas,
- arrays other than the relationship list, dictionaries, time samples,
  interpolation modes and animation,
- instancing: no `instanceable`, no native instances and no prototype arcs,
- `class` prims with inheritance, and no namespace editing,
- namespaces and other metadata beyond `defaultPrim`, `metersPerUnit` and
  `upAxis`,
- the USD Python API.

## Tests

Eleven unit tests in `src/lop.rs` and two tests in `src/lop_scenarios.rs` cover
the compose rule, the arcs, the reader, the writer and the nodes. The scenario runner
reads every `tests/lop/*.json` file, and it writes the `.usda` files a scenario
references into a temporary directory first.

| File | Proves |
| --- | --- |
| `stage_xform_transform.json` | a stage with a root, a parent and a Cube, and the transform nesting |
| `reference.json` | a reference lands on its target, and local opinions win over referenced ones |
| `sublayer.json` | a sublayer supplies values and the root layer overrides one |
| `merge.json` | merge keeps the first stage stronger per attribute |
| `group_collection.json` | a collection lists the matching prims on the default prim |
| `material_bind.json` | `material:binding` lands on the glob match and nowhere else |
| `switch.json` | a switch passes one input stage |
| `subnet.json` | a subnet runs its nested graph on the input stage |
| `cycle_error.json` | a loop is reported instead of cooked |
| `no_match.json` | a rule that matches no prim is an error |
| `unknown_node.json` | an unknown node type is named in the error |

The `flatten_write` scenarios (reference and sublayer) are the proof for the
composition and the file: they build a stage with an arc, cook it, flatten it,
write the `.usda`, read the file back and compare every prim and every attribute
with the composed stage. `reference.json` also checks that a local `float size`
overrides the referenced `1.0` with `2.0`, and that the referenced
`token custom:label` still comes through.

## Measured numbers

Release build, this laptop, `--lop-bench`, three runs.

A ten node graph (Stage, two Xform, three Transform, two Modify, Group and
Assign Material) cooking into a stage of eight prims in one layer:

| What | Time |
| --- | --- |
| Whole cook | 0.24-0.33 ms |
| Cook, without the flatten | 0.14-0.18 ms |
| Flatten to one layer and write the `.usda` text | 0.08-0.12 ms |

Flattening a stage of a hundred prims (a hundred Cubes with a transform and one
attribute each):

| What | Time |
| --- | --- |
| Flatten to one layer | 0.09-0.10 ms |
| Write the `.usda` text, 35,712 bytes | 0.38-0.49 ms |
| Read the text back into a layer | 0.44-0.50 ms |

So a stage description costs a fraction of a millisecond, and the text is the
expensive part at about half a millisecond for a hundred prims.
