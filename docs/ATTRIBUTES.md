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

## Batch 18: attribute composite, fade, transfer and frame offset (unreleased)

The finishing operators live in `src/sop_attr3.rs` and `src/sop_attr.rs`; the
conversion warnings are in `src/sop_data.rs` and `src/cook.rs`. They run the same
way in the desktop app and the browser build and appear in the docs scene
`attribute-tools` (`--ui-shot attribute-tools`, `?pane=attribute-tools`).

### Attribute Composite

**Attribute Composite** now combines the attribute named in **Attribute A** on
input 1 with **Attribute B** on input 2 by one of eight operations: **Add**,
**Subtract**, **Multiply**, **Max**, **Min**, **Average**, **Replace** (B onto
A) and **Missing Only** (keep A where it has a value and fill rows where A is
missing from B). It works on every class (**Point**, **Primitive**, **Detail**,
**Vertex**), supports float, int and vector columns, promotes int and float
pairs to float and scalar and vector pairs to vector, and keeps the output type
of the promoted operands.

- **Default A** and **Default B** are the missing-attribute defaults: a missing
  column, or a row past the end of a column, uses the default and reports a
  readable warning. **Missing Only** falls back to Default B when neither input
  has the row.
- **Output** names the written column (empty keeps Attribute A); the source
  description metadata follows the column.
- **Compose XYZ** (the last Operation entry) keeps the old three-scalar to one
  vector behaviour: **Attribute A**, **Attribute B** and **Attribute C** of
  input 1 become the X, Y and Z components of the vector written to Output.
- Old scenes saved with the four text parameters X, Y, Z, Output migrate to
  Compose XYZ with the same attribute and output names on load
  (`graph::migrate_scene_params`).
- Non-numeric columns and a missing second input are reported as errors and the
  first input passes through unchanged.

Proof: `sop_attr3::tests::{attribute_composite_runs_every_operation_on_point_attributes,
attribute_composite_keeps_types_and_handles_vectors_and_integers,
attribute_composite_uses_defaults_and_missing_only_on_every_class,
attribute_composite_composes_xyz_and_reports_missing_input}` and
`graph::flow_tests::attribute_composite_fade_and_frame_offset_cook_through_the_graph`.

### Attribute Fade

**Attribute Fade** blends a float, int or vector attribute toward a **Constant**
(or **Constant vector**) or toward a **Second Attribute** (on input 2, or input 1
when input 2 is not connected). The blend factor comes from a distance falloff:
**Along Axis** (X, Y or Z coordinate) or **From Point** (distance from **Point**),
with **Start** and **End** giving the distance where the ramp runs from 0 to 1.
An editable **Ramp** parameter turns that progress into the blend weight
(`value + (target - value) * ramp(t)`, clamped to 0..1), so a linear ramp fades
steadily, a tent ramp fades the middle and keeps both ends, and any other shape
can be drawn in the Parameters pane.

- **Class** selects Point, Primitive, Detail or Vertex; **Output** renames the
  result (empty overwrites the source attribute); **Group** restricts the rows
  that fade.
- A missing second attribute warns and fades toward the constant instead; a
  missing input attribute is a reported error. Non-numeric columns warn and pass
  through.
- Old three-parameter scenes (Attribute, From, To) migrate to a From Point fade
  from the origin with the same distances and a linear ramp, which reproduces
  the old radial fade.

Proof: `sop_attr3::tests::{attribute_fade_blends_along_an_axis_with_a_ramp,
attribute_fade_uses_a_point_falloff_and_a_second_attribute,
attribute_fade_works_on_primitive_vertex_and_detail_classes}` and
`graph::flow_tests::old_attribute_fade_and_composite_scenes_migrate_to_the_new_layout`.

### Attribute Transfer by UV and by parameter

**Attribute Transfer** gains two modes next to Nearest Point, Nearest Surface and
By Distance:

- **By UV** matches each target row's vector UV attribute (**UV attribute**, with
  **Source UV attribute** defaulting to the same name) to the source triangles
  in UV space. The source attribute is barycentric-blended from the three point
  values of the closest source triangle, so fractional UVs interpolate instead of
  snapping to a vertex.
- **By Parameter** does the same in a surface parameter space given by the float
  **U attribute** and **V attribute** (default `u` and `v`, the attributes the
  NURBS and Bezier tessellator writes).
- Both work on every class (point, primitive, detail, vertex): a primitive row
  uses the average of its corners' coordinates and a detail row the average of
  all points. Float, int, vector, array, vector-array, string, dictionary and
  string-array columns keep their type.
- A missing UV or parameter attribute, a missing source attribute or a source
  with no polygons writes a readable warning under the parameters and leaves the
  target unchanged.
- The **Attribute Transfer by UV** SOP is now a real interpolating transfer with
  **Attribute**, **UV**, **Target attribute**, **Class** and **Source UV**
  parameters; old two-parameter scenes keep working and gain interpolation.

Proof: `sop_attr3::tests::attribute_transfer_by_uv_interpolates_and_warns_when_uv_is_missing`,
`sop_attr::tests` transfer tests, and the docs scene test
`app::history_tests::attribute_tools_docs_scene_combines_fades_transfers_and_offsets_attributes`.

### Attribute Frame Offset

**Attribute Frame Offset** (new SOP, one input) reads an upstream frame at
`current frame + Offset`, clamps it to **Start**..**End** when **Clamp** is on,
cooks the upstream input at that frame and copies the chosen **Attribute** (or
every attribute column of the **Class** when Attribute is empty) from that frame
onto the current geometry. **Output** renames the copied column. Detail
attributes `frame_offset_source`, `frame_offset_current`, `frame_offset_offset`
and `frame_offset_clamped` report which frame was read, whether it was clamped
and the applied offset. A missing upstream attribute warns and leaves the
current value; an unconnected input or an out-of-range frame reports an error.
The graph evaluates the node through `Graph::evaluate_attribute_frame_offset`
like Time Shift, so the input node really cooks at the offset frame.

Proof: `sop_attr3::tests::{attribute_frame_offset_copies_the_attribute_and_writes_readbacks,
attribute_frame_offset_fallback_warns_and_passes_through}` and
`graph::flow_tests::attribute_composite_fade_and_frame_offset_cook_through_the_graph`.

### Attribute Cast warnings

**Attribute Cast** still converts between all eight stored types on every class,
but lossy or invalid conversions now report a **warning** instead of silently
writing zero:

- Arrays to scalars keep the first value (or zero for an empty array) and warn
  with the array length; vector arrays to floats warn that they fold to the
  first vector; vector to float uses the vector length and warns that it was
  folded.
- Strings and string arrays to numbers parse the value, and unparsable or
  non-finite text becomes zero with a warning naming the text. A fractional
  string or float cast to an integer warns that it was rounded.
- Arrays that do not fill a vector, arrays that are not a multiple of three when
  cast to a vector array, dictionaries without the expected numeric keys and
  text arrays with skipped parts all warn with the reason.
- Clean conversions report nothing. Warnings are stored per cook in
  `cook::warnings_for` (cleared on the next cook of the node) and shown as an
  amber card under the operator's parameters in the Parameters pane.

Proof: `sop_data::tests::attribute_cast_warns_for_lossy_conversions_instead_of_silent_zero`,
`cook::tests::a_warning_belongs_to_one_node_and_clears_on_the_next_cook`.

### Tests, docs scene and limits

- Unit tests: `sop_attr3::tests` (10), `sop_attr::tests` (transfer tests),
  `sop_data::tests`, `cook::tests` and two `graph::flow_tests`.
- Docs scene `attribute-tools`: two grids with planar UVs; Attribute Transfer by
  UV interpolates `height_b` from the second grid, an animated Attribute
  Expression writes `height`, Attribute Composite adds both into `energy`,
  Attribute Fade shapes `energy` along X with a three-stop ramp and Attribute
  Frame Offset reads the same geometry six frames back before Attribute
  Visualise colours it. The Geometry Spreadsheet lists the columns and the
  selected Attribute Fade node shows its ramp editor. Shots are in
  `docs/shots/attribute-tools/` (desktop dark and light and browser dark at
  1440x900 and 1280x800).
- Known limits: Composite works on float, int and vector attributes (strings,
  dictionaries and arrays warn and pass through); Fade shares that type set and
  fades one scalar constant plus one constant vector. Transfer by UV and by
  parameter always interpolate from the source's point attributes, matching a
  target row's own class coordinate; the source lookup is linear in the
  triangle count. Attribute Frame Offset copies column data only (not groups or
  built-in colours when Attribute is empty) and needs the graph cook, so calling
  the operator outside a graph passes the input through with a warning.
