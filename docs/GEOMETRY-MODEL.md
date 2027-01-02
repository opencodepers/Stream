# Shared geometry data model and lazy evaluation

Batch 17 starts Stream's geometry data model: one logical model shared by
operators, with owned topology, typed attributes, first-class groups, a
primitive library and a lazy cook counter. The flat `Geometry` arrays stay
the interchange and render format, so HOM, VEX, `.bgeo`, glTF, the viewport,
the renderer and the Geometry Spreadsheet keep working.

## Levels and ownership

`src/geodata.rs` defines a `GeoModel` with explicit levels:

- **Points** own positions and point attributes.
- **Vertices** are corners of a primitive. Each `Vertex` records its `point`
  index and its owning `(prim, corner)`. Vertices carry vertex attributes and
  vertex groups; a point shared by several primitives has one point record
  and one vertex per owner.
- **Primitives** own an ordered vertex run (`first_vertex`, `count`) and a
  `kind` string. They carry primitive attributes and primitive groups.
- **Detail** carries whole-geometry attributes.
- `Extras` holds flat edge groups (edges are not yet a first-class level) and
  spare extension data.

`GeoModel::validate()` checks the point / vertex / primitive relationships,
attribute row counts, group ranges and primitive kinds. `summary()` and
`describe()` report counts for tools and the SOP info attribute, and
`info_attribute()` is the text written to `model_info`.

## Typed attributes and defaults

`AttrType` covers `Float`, `Vector`, `Int`, `String`, `Dict`, `FloatArray`,
`VectorArray` and `StringArray`. `AttrTable` stores one column per name with
its type, default value, optional description and row count. Defining a new
attribute fills existing rows with the default; resizing rows extends with
the default. Wrong-type reads and writes return `None` / `Err`, never a
silent cast. `AttrValue::from_text` and `AttrValue::to_text` parse and print
the text forms used by the Geometry Data SOP.

The flat `Attributes` structure gains `AttrMeta.default` so custom defaults
survive scene save and load, `.bgeo` carries the values, and `to_model()` /
`from_geometry()` preserve the column types.

## First-class groups

`GroupClass` is `Point`, `Vertex` or `Prim`; edge groups remain in
`Extras.edge_groups` for the flat view. Groups live in `GeoModel::groups`
with their class, name and sorted member set. The model API can add, remove,
delete and rename a group, test membership and list the groups of a class.

`promote_group` moves ownership between classes: a point group promoted to
primitives selects primitives whose vertices touch selected points; a
vertex group to primitives selects owners; primitive to point gathers the
points of selected primitives; point to vertex and vertex to point translate
through ownership. The result lands in a new group name (or the same group
when the class matches), and invalid classes or missing groups return an
error.

## Primitive library

Every primitive kind goes through `PrimitiveType` and the `PrimitiveLib`
registry. A primitive reports its kind and description, whether it is a
curve, and tessellates its `PrimitiveContext` (vertex ring, point positions,
explicit triangle overrides) into triangles. `PrimitiveLib::builtin()`
registers polygon, polyline and empty primitives plus registered kinds for
composite flat primitives; `register()` replaces or adds a kind without
touching SOP code, and `PolygonPrimitive` gives a generic n-gon fan for
unregistered kinds. A custom primitive can override tessellation (for
example a quad-splitting flag primitive) and keep its data through the
model. Tessellation is span based (`Tessellation::prim_spans`), so curves
and points get no triangles and composite primitives can supply explicit
triangles.

The `GeoModel` ↔ `Geometry` bridge materialises normals (stored `N` or
area-weighted), colours (`Cd`), point scale (`pscale`), geometry attributes,
render-corner vertex attributes, replicated primitive attributes, detail
attributes, logical topology and all three group classes. Render corners map
back to logical vertices; `.bgeo` now also round-trips vertex groups through
a `vertexgroups` section.

## Geometry Data SOP

`NodeKind::GeoData` ("Geometry Data", category Model) edits the model
directly. Parameters: Operation (`Add Attribute`, `Add to Group`,
`Remove from Group`, `Promote Group`), Class (`Point`, `Vertex`, `Primitive`,
`Detail`), Name, Type, Default, Pattern, Value, To Class and New name.
Patterns use the existing group-expression syntax (`0-6`, `pinned`, etc.).
Every cook writes `model_info` on the detail and returns a geometry that
keeps the shared `Arc<GeoModel>` handle for the next model-aware SOP. The
docs scene `geometry-model` (`?pane=geometry-model`) chains a grid and
mountain through Geometry Data nodes that add `mass` (point float, default
2.5), `panel` (primitive string), `corner` (vertex int) and `source` (detail
string), add and promote the `pinned` point group to `pinned_faces`, and add
the `rim_corners` vertex group.

## Lazy evaluation

`Graph` tracks `last_rebuilds`, `frame_rebuilds` and per-node totals.
`begin_rebuild_frame()` resets the frame counters at the start of
`evaluate`, `evaluate_node` and `evaluate_with_input`; each non-bypass
computed node increments `frame_rebuilds` and its node total. Unchanged
memoised nodes are cache hits and rebuild nothing. `rebuilds_this_frame()`,
`node_rebuilds_this_frame(id)` and `total_node_rebuilds(id)` expose the
numbers, and the status bar shows `N rebuild(s)` for the last cook. The docs
scene test cooks the scene again and asserts 0 rebuilds, then touches the
display node and asserts it rebuilds once and then stays quiet.

## HOM, VEX, .bgeo and glTF

The bridge keeps existing systems on the new model:

- VEX runs on the flat geometry written from the model and its attribute
  writes read back into the model.
- HOM/Python SOPs produce flat geometry, which `from_geometry` loads into
  the model for model-aware SOPs.
- `.bgeo` round-trips geometry with attributes and point, primitive and
  vertex groups; glTF/GLB/OBJ export use the bridge's normals, topology and
  colours.

## Limits

- The model is a sidecar behind the flat `Geometry`: legacy SOPs still read
  and write flat arrays, and each Geometry Data node converts through the
  bridge instead of operating model-native end to end.
- Cloning a `Geometry` drops the shared `Arc<GeoModel>` handle (the clone
  falls back to the flat arrays).
- Edge groups are not first-class model groups yet; they stay in
  `Extras.edge_groups`.
- Unregistered primitive kinds tessellate as generic polygon fans; curves
  and points have no surface triangles.
- HOM and VEX use the bridge, not model-native APIs.
- Rebuild counters are per-cook/per-frame; there is no background cook
  thread or dependency-level dirty tracking beyond the existing memo cache.

## Evidence

- Unit tests in `src/geodata.rs` (typed attributes, text parsing, groups and
  promotion, custom primitive library plug-in, model ↔ geometry round-trip,
  custom kind serialisation, grid conversion).
- `graph::flow_tests::geometry_model_keeps_hom_vex_bgeo_and_gltf_working`
  and `graph::flow_tests::lazy_evaluation_reports_zero_rebuilds_when_nothing_changed`.
- `app::history_tests::geometry_model_docs_scene_has_typed_attributes_groups_and_zero_rebuilds`.
- Help guard test covers the Geometry Data parameters.
- Shots in `docs/shots/geometry-model/`: desktop dark/light at 1440x900 and
  1280x800, browser dark at 1440x900 and 1280x800.
