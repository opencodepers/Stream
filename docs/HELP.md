# Node presets, recipes, help and versioning (v0.10.0)

## Operator and parameter help

Every node kind has an operator summary and a help line for every parameter in
`src/help.rs`. The same text is shown in three places:

- **Parameters pane**: hover any parameter row for its help line. Under the
  controls, the **Operator Help** card shows the operator summary, the node
  version (`v1` or `v2`) and a searchable list of every parameter's help. Type
  in **Search parameters** to filter the rows.
- **Help Browser**: open **Help → Help Browser…** (or the `?` button in the top
  bar). Search by operator or parameter name or by any word in the help text.
  Click a result to read the operator's full summary and parameter list, and
  press **Select in network** to select a matching node in the current graph.
- **Cook errors**: a failed cook for the selected node is shown as a red card
  just below its parameters, with the same message as the status bar.

The guard test `help::tests::every_node_kind_and_parameter_has_help` fails when
any kind in `NodeKind::all()` has no operator help or a parameter lacks help.
`help::tests::the_guard_fails_when_help_is_missing_or_only_repeats_the_label`
feeds a small list with a missing entry and checks that the guard reports it,
so the guard itself cannot silently pass. `search_finds_ramps_blend_and_parameters`
checks that searching finds operator text and parameter rows.

## Node presets

A preset is a named parameter set for one node kind. Presets appear in the
**Presets** list at the bottom of the Parameters pane for the selected node:

- Click a built-in preset (for example **Half Mix** or **Weight Attribute** for
  Blend, **Ramp Wave** for Attribute Expression) to apply it to the node.
- Press **Save** to store the current parameters as a preset for that node
  type. Saved presets are listed beside the built-ins and get an `x` button to
  delete them.
- User presets are stored in the scene (`Graph.presets`) and round-trip
  through save and load.

Built-in presets ship for Attribute Expression, Attribute Cast, Attribute Create, Group Create, Group Expression, For-Each, Block Begin, Time Shift, Cache, Blend, Switch and Object Merge (`recipes::builtin_presets`). Other kinds show `No presets for this operator yet.` and still accept saved user presets.

Proof: `recipes::tests::builtin_presets_apply_and_change_node_parameters`,
`recipes::tests::user_presets_and_recipes_save_into_the_scene_and_round_trip`.

## Node recipes

A recipe is a small reusable network fragment: nodes with their parameters and
the edges between them. Open **Network options (gear) → Recipes** in the
Network pane:

- The top row saves the current selection (or the whole network when nothing
  is selected) under a name as a recipe. Built-in names are reserved.
- Below it, built-in recipes (**Ramp Wave**, **Blend Two Shapes**, **Height to
  Label**, **Time Shift Echo**, **Cached Switch**, **Group and Clean**,
  **For-Each Points**, **Reference Input**) and your saved recipes are listed.
  Click a recipe to add its nodes below the selected node (or near the origin
  when nothing is selected) and select the last node it created. Saved recipes
  get an `x` button to delete them.
- User recipes are stored in the scene (`Graph.recipes`) and round-trip
  through save and load.

Proof: `recipes::tests::every_builtin_recipe_cooks_to_geometry`,
`recipes::tests::user_presets_and_recipes_save_into_the_scene_and_round_trip`.

## Node versions and scene migration

Every node carries a `version` (`Node.version`, saved as `SceneNode.version`).
New nodes get `help::operator_version(kind)`; most kinds are version 1, and
the nodes whose parameter meanings changed in v0.10.0 are version 2:
Attribute Expression, Attribute Cast, Group Expression, For-Each, Object
Merge, Switch, Time Shift, Blend and Cache. The Parameters pane shows the
version on the Operator Help card.

Older scenes (saved before `version` existed, so `version` is 0) are migrated
when they load by `Graph::migrate_scene_params`:

- **Attribute Expression**: old Attribute/Gain/Bias become VEXpression / Class
  / Group / Ramp (`@height = @height * Gain + Bias`).
- **Attribute Cast**: old Attribute/Mode become Attribute / To / To Type / Class.
- **Group Expression**: old Group/Attribute/Threshold become Group / VEXpression
  (`@<attribute> > <threshold>`) / Class / Merge / Invert.
- For-Each, Object Merge and Switch are marked version 2 and their shorter
  parameter lists are padded with defaults without losing stored values.

Proof: `graph::flow_tests::node_versions_migrate_old_scene_parameters_and_round_trip`,
`help::tests::operator_versions_are_one_or_two`.

The docs scene `help-recipes` (`--ui-shot help-recipes`, `?pane=help-recipes`)
shows the Parameters pane with presets, the Operator Help card and the
parameter search field. Shots are in `docs/shots/help-recipes/`.
