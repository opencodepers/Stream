# Attributes, expressions and groups (v0.10.0)

This page covers the attribute and group work added in v0.10.0: attribute
expressions with ramps, string / dictionary / array attribute columns,
attribute metadata, type conversion, per-element evaluation and group
expressions. The group tools from v0.9.0 (Create, Combine, Expand, Shrink,
Promote, Transfer, Delete) are described in the roadmap and `src/sop_groups.rs`.

## Attribute Expression

`AttributeExpression` runs one VEX snippet per element of the chosen class
(Point, Primitive, Vertex or Detail), so every element is evaluated on its own
and can read and write its own attributes:

- `s@name` writes a string column, `f[]@name` a float array, `v[]@name` a
  vector array, `s[]@name` a string array and `d@name` a dictionary column.
- `chramp(t)` samples the node's **Ramp** parameter. The ramp is drawn in the
  Parameters pane: drag a stop to move it, double-click the graph to add a
  stop, edit Position and Value as numbers, press `x` on a row to remove it, or
  press **+ Stop** to add one.
- Strings, arrays and dictionaries survive later nodes and show up as typed
  columns in the Geometry Spreadsheet (`str`, `f32[]`, `vec3[]`, `str[]`,
  `dict`).

The Parameters pane also shows a **Ramp Wave** built-in preset and the
workspace scene `data-depth` (`--ui-shot data-depth`, `?pane=data-depth`)
selects an Attribute Expression so the VEX editor and ramp are in view.

Proof: `sop_data::tests::attribute_expression_runs_per_point_and_uses_the_ramp`,
`sop_data::tests::attribute_expression_writes_strings_dicts_and_arrays_from_vex`,
`sop_data::tests::attribute_expression_respects_point_groups_and_reports_compile_errors`,
`graph::flow_tests::attributes_cast_groups_and_ramps_cook_through_the_graph`.

## Attribute Cast

`AttributeCast` converts a column between Float, Vector, Integer, String,
Dictionary, Array, Vector Array and String Array (the **To Type** menu) on any
class. `To` renames the result; leave it empty to keep the source name. If the
source cannot be converted the original column is kept and the node reports
what happened.

Proof: `sop_data::tests::attribute_cast_converts_every_type_on_any_class_and_keeps_metadata`.

## Attribute metadata

`AttributeCreate` has a **Description** parameter. The description is stored
beside the column in `Attributes::meta` and is shown on hover over the column
header in the Geometry Spreadsheet and in the Detail view. The type shown in
the spreadsheet is always read from the stored column, so metadata can never
disagree with the data.

Proof: `sop_data::tests` covers create with a description and the meta table.

## Group Expression

`GroupExpression` builds or extends a group from a VEX condition evaluated per
element:

- **Group** is the group name, **VEXpression** the condition (for example
  `@P.x > 0.0` or `@primnum % 2 == 0`), **Class** Point, Primitive, Vertex or
  Edge.
- **Merge** adds members to an existing group instead of replacing it, and
  **Invert** keeps the elements that do not match.

Groups are visualised in two places with the same colour per group:

- **Scene View**: turn on the group toggle in the scene toolbar to overlay
  point, vertex, edge and primitive members in their group colour with a
  legend card and per-class counts (`viewport::group_legend_entries`).
- **Geometry Spreadsheet**: every group column header shows a colour dot, the
  group name and its member count, and each member row carries a dot in the
  same colour (Points, Vertices, Edges and Primitives modes).

The docs scene `group-expr` (`--ui-shot group-expr`, `?pane=group-expr`) shows
the Primitives spreadsheet with two primitive groups and typed string / float
columns; `groups` shows the Scene View overlay.

Proof: `sop_data::tests::group_expression_builds_point_prim_vertex_and_edge_groups`,
`viewport::tests::group_visualisation_paints_all_four_group_classes`.

## Parameter expressions

Any numeric parameter can carry an expression. Add one from **Parameter
Expressions** at the bottom of the Parameters pane; the parameter's control is
replaced by an expression field that re-evaluates on every cook. Expressions
read `$F`, `$T` and named **Spare Parameters**, support `+ - * /`, `floor()` and
`round()`, and report a syntax error in place while the stored value stays in
use.

Proof: `graph::flow_tests::parameter_expressions_reevaluate_on_every_cook`.
