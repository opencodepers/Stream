# Houdini add-ons

Stream reads real Houdini `.hda` and `.otl` add-on files, installs them, makes
nodes from the readable operator definitions, draws their parameter templates
and runs the asset's Python in Stream's Python runner.

This is not a full Houdini Engine or a full `.otl` reader. Stream reads the
readable sections, keeps the original file, and reports exactly what it could
not read. Stream also has its own saved Subnet assets (`.streamhda`); Houdini
add-ons are a separate asset type that share the node graph.

## What is read and what is not

| Part of an asset | Read? | Notes |
| --- | --- | --- |
| `INDX` index container (modern `.hda` / `.otl`) | Yes | Nested operator archives, names, stored and unpacked sizes. |
| Gzip + `cpio` container (older `.hda` / `.otl`) | Yes | `odc` and `newc` headers, plain `cpio`, gzip sections. |
| `Contents.gz` | Yes | 4-byte little-endian length, then a `cpio` archive; binary `HouLC` payloads are reported with their tag. |
| `DialogScript` | Yes | Labels, parameter templates, tabs and groups. |
| `PythonModule`, `OnCreated`, `OnParmChanged`, `OnInputChanged`, other handler sections | Yes, read | Python sections run as described below; handlers that do not run are reported. |
| `ExtraFileOptions` | Partly | Used to tell Python handlers from HScript or other languages. |
| `Contents` child network | No cook | The XML wiring is read for input counts, output names, child node count and promoted parameters; the child network is not cooked. |
| Binary `Contents` (`HouLC`) | No | Reported as `binary (HouLC), not read`; the DialogScript parameters still load. |
| Dynamic menus (`opmenu`, `opdef` scripts) | No | Shown as `menu script [...]` and reported; the item list is empty. |
| `baseparm`, expression defaults, multiparms | No | Reported per parameter or operator, not silently dropped. |
| Unknown parameter types, extra files that look like Python | No | Reported in the read issues. |

A corrupt or unknown file never crashes Stream. A whole-file error says what
bytes were found (for example `unknown add-on file format: expected a Houdini
.hda or .otl archive ...`); a bad section, gzip stream or index entry gives an
error that names the section path, and the readable sections still load.

## Command line

```sh
stream addons sections examples/addons/stream_trial.hda
stream addons params examples/addons/stream_trial.hda
stream addons install examples/addons/stream_trial.hda
stream addons list
stream addons remove stream::trial::1.0
```

| Command | What it does |
| --- | --- |
| `stream addons sections <file>` | Lists every container section with its stored and unpacked size and any section error. Does not need installed assets. |
| `stream addons params <file>` (alias `operators`) | Prints each operator: type name, script name, label, category, inputs and outputs, child node count, promoted parameters, every parameter template (type, default, range with hard `!` bounds, menu items, promoted flag, Python callback), tabs, Python handlers and read issues. Exits `1` when no readable operator definition is found. |
| `stream addons install <file>` | Installs the asset into the add-on store, prints its id and the operators with parameter counts and promoted parameters. |
| `stream addons list` | Lists installed assets, their operators, parameters and issues. |
| `stream addons remove <id\|file\|type>` | Removes an installed asset by id, file name or operator type. |

Install, list and remove work on the desktop build and through `--mcp`. The
browser (wasm) build has no command line and no file system; the Add-ons pane
is its install and list surface.

### Store

The store is `~/.stream/addons` on desktop; set `STREAM_ADDONS_DIR` to use
another folder. An install:

1. Reads the asset and builds its operator definitions.
2. Refuses a duplicate operator type with `already installed as <id>`.
3. Copies the original file byte for byte to `files/<id><ext>`.
4. Writes `registry.json` (pretty JSON, through a temporary file and rename)
   with the id, source file name, format, size, install time, operators,
   parameter templates, handlers and issues.

The id is `<type-label>-<version>-<fnv1a32>`, for example
`stream-trial-1-0-0cf7242c`. `remove` deletes the registry entry and the stored
copy. Removing an unknown asset is an error (`no installed add-on matches ...`).

### MCP

`stream --mcp` exposes the same operations as JSON-RPC tools:

| Tool | Arguments | Result |
| --- | --- | --- |
| `stream_addons_install` | `path` | `Installed <id>` and the asset description, or `isError: true` with the reason. |
| `stream_addons_list` | none | The asset list, or `no add-ons installed`. |
| `stream_addons_remove` | `id` (also accepts `file` or `type`) | `Removed <id> (<file>)`, or `isError: true`. |

## Operators and parameter templates

An operator definition has:

- the type name (for example `stream::trial::1.0`), script name, label and
  category from the asset path or `Contents`;
- input and output names, and the input and output counts;
- the child node count of a readable `Contents` network;
- parameter templates in DialogScript order: machine name, label, kind
  (`float`, `int`, `toggle`, `menu`, `string`, `ramp`, `vector`, or `other`
  for buttons and unsupported types), raw DialogScript type, default value,
  minimum and maximum with hard-bound flags, menu items, dynamic menu script,
  Python callback, tab and folder path;
- tabs, folders (`group`, `groupcollapsible`, `groupsimple`, `groupradio`) and
  the rows in each;
- **promoted parameters**: top-level parameters referenced from a child
  expression in `Contents`, such as `ch("../amount")` or the escaped form in a
  `.chn` file. With no readable child network the promoted list is empty.

Read issues are kept on the operator and the asset and shown in the CLI, the
Add-ons pane and the node's Parameters pane.

## In the app

### Add-ons pane

Open **Windows → Add-ons**, use the pane **+** menu, or open the browser at
`?pane=addons`.

- The toolbar has **Refresh**; the content starts with a path field and
  **Install** on desktop, or a **Choose .hda / .otl file...** button in the
  browser that reads the file into the session store.
- The **Limits** block states what the build can do: the Contents child
  network is not cooked, an add-on node passes its first input geometry
  through, and in the browser assets live in memory for the page session and
  Python does not run.
- Each installed asset shows its id, file name, format, size, operator list,
  promoted parameters, parameter templates, tabs, Python sections, read issues
  and a **Remove** button.
- Each operator has a **Create node** button.

### Network and add-on nodes

The network **Add** menu lists installed operators under **Add-ons** (or says
`No add-ons installed`). Picking one creates an add-on node at the next free
position, connects the previously selected node to its first input, selects
the new node and makes it the display node. **Create node** in the Add-ons
pane does the same.

An add-on node (`NodeKind::Addon`) carries a snapshot of the operator
definition. Its Parameters pane draws the template controls:

- a tab bar for multiple tabs, collapsible and open folders;
- sliders or number fields with a range, steppers for bounded ints, toggles,
  segmented or select menus, text fields, vector fields, a ramp preview bar
  with a text field, and buttons;
- `promoted` badges and `python` badges on parameters that have a Python
  callback;
- the operator category, type name, source asset, promoted parameter list,
  **Reset**, the **Display** chip and the read issues.

The Contents network is not cooked, so the node passes its first input
geometry through. Edits mark the scene as changed, so they are saved with it.

### Scene files

The scene JSON stores the add-on node with its parameter values, title,
display flag, colour and the full operator snapshot (templates, handlers,
module source). A saved scene reloads and runs the node's Python without the
asset installed. Parameter values are repaired against the snapshot templates
on load if the saved list is short, has the wrong kinds or has extra values.

### Browser build

The browser build compiles the same reader, templates, store list and UI. In
the browser:

- the store is memory for the current page session; a reload clears installed
  assets, and the pane says so;
- assets install from the file picker, list with their operators and
  parameter templates, can be removed, and **Create node** / the network Add
  menu create nodes whose Parameters pane shows the template controls;
- Python does not run. Every Python section is listed as `not run (Python is
  not available in the browser build)` in the pane and on the node.

## Python in assets

The readable Python sections run in the same embedded Python runner and HOM
`hou` subset as the Python SOP, parameter expressions and startup scripts: the
same interpreter, lock, `hou` module and scene bridge, and the same rules as
the other Python features. It is not an operating-system sandbox; a script
can use the Python standard library.

| Section | When it runs |
| --- | --- |
| `PythonModule` | Once per operator type per session, before the first `OnCreated` (or before the first parameter handler after a scene reload). |
| `OnCreated` | When a node is created from the asset. `kwargs['node']` is the new node. |
| `OnParmChanged` | When a parameter value changes on the node, including Reset. `kwargs` has `node`, `parm` (a `hou.Parm`), `parm_name` and `parm_value`; for Reset `parm` is omitted. |
| Parameter `script_callback` (`parmtag`, language `python`) | When that parameter is edited or its button is clicked. `kwargs` has `node`, `parm`, `parm_name` and `parm_value`. Runs before `OnParmChanged`. |
| `OnInputChanged` | Not run. Reported: `input changes are not run for add-on nodes`. |
| HScript handlers | Not run. Reported: `HScript handlers do not run`. |
| `OnDeleted`, `OnNameChanged` and other event sections | Not run. Reported: `Stream does not run this handler`. |
| Every section in the browser | Not run. Reported: `Python is not available in the browser build`. |

The HOM calls added for add-ons:

- `hou.Node.hdaModule()` and `hou.Node.hm()` return the loaded module for the
  node's operator, so `kwargs['node'].hdaModule().bump(kwargs['node'])` calls a
  function defined in `PythonModule`.
- `hou.Color((r, g, b))` and `hou.Node.setColor(color)` set the node colour;
  `hou.Node.color()` reads it. The colour is saved in the scene.
- `hou.Parm.set(value)` (also reached through `node.parm("name").set(...)`)
  writes the parameter and applies it to the node. Add-on nodes expose their
  template parameter names (`node.parm("twist")`, `node.parm("amount")`) and
  their operator type name to HOM.

### Reports

Every Python section leaves a line on the node, listed under
**Python on this node** in the Parameters pane and saved in the scene:

- `PythonModule: ran (module loaded)` or `PythonModule: loaded earlier in this
  session`, or `PythonModule: not run (<last traceback line>)`;
- `OnCreated: ran` or `OnCreated: error: <last traceback line>`;
- `callback on "<name>": ran` / `error: <line>` / `not run (HScript callbacks
  do not run)`;
- `OnParmChanged: ran` / `error: <line>` / `not run (no parameter change has
  triggered it)` until a change triggers it;
- one `not run (<reason>)` line for every handler section that is not run.

A failing script does not panic Stream: the error is reported and the node
keeps its values.

## Trial asset

`examples/addons/stream_trial.hda` (3,306 bytes) is a small real `.hda` built
by Stream's fixture code. A user can install it directly:

```sh
stream addons install examples/addons/stream_trial.hda
# Installed stream-trial-1-0-0cf7242c
# operator stream::trial::1.0 <Trial Operator>  [Sop]  11 param(s), 3 promoted: amount, segments, twist
```

Then open **Windows → Add-ons** (or the Add menu) and create **Trial Operator**
from the Box, or press **Create node** in the Add-ons pane.

| Parameter | Type | Default | Range | Notes |
| --- | --- | --- | --- | --- |
| `amount` | float | 0.75 | 0..1 | promoted |
| `segments` | int | 24 | 1!..64! | promoted |
| `enabled` | toggle | on | | |
| `direction` | menu | Drop Down (0) | | Drop Down, Grow Out, Swirl |
| `twist` | float | 1.5 | 0..4 | promoted, Python callback `bump` (+0.25, clamped to 4.0) |
| `offset` | vector (3) | 0 0.25 0 | -2..2 | |
| `label` | string | `"trial"` | | |
| `profile` | ramp (float) | `0 0 0.5 1 1 0` | | preview bar |
| `reset` | button | | | Python callback `reset_twist` (sets `twist` to 1.5) |
| `jitter` | float | 0.1 | 0..1 | Advanced tab |
| `seed` | int | 7 | 0..1000 | Advanced tab |

Sections in the trial asset: `DialogScript`, `Contents.gz` (wiring only),
`PythonModule`, `OnCreated` (sets the node colour to `(0.28, 0.52, 0.86)`),
`OnInputChanged` (reported not run) and `Help`. The node is created as
`/obj/Trial Operator` for its Python handlers.

The asset is generated by the ignored test:

```sh
cargo test --locked write_trial_example -- --ignored
```

A comparison test fails if the committed file and the generator differ.

## Third-party assets checked

These assets were read by hand with `stream addons params` (they are not
shipped with Stream):

| Asset | What was read |
| --- | --- |
| `dannis_resample.hda` | `Daniel_BRL::Resample_By_BBX_copy::1.0` "Resample by BBX": 17 parameters, 14 promoted, an `OnCreated` Python handler; two dynamic menus reported. |
| `alaa_wheel_builder.hda` | `alaabelghith::wheel_builder::1.2` "Wheel Builder": 19 parameters in 4 tabs; three menu defaults reported. |
| `alaa_curve_flow.hda` | `alaa::curve_flow` "Curve flow": 6 parameters, all promoted, 1 input and 2 outputs from readable Contents. |
| `fieldkit_fd_sop_util.otl` | `fd_filecache` "FD File Cache": 14 parameters, tabs, a readable `PythonModule`; one expression default and one dynamic menu reported. |
| `fieldkit_fd_chop_util.otl` | `fd_normalize` and `fd_switcher_noise`: 10 and 22 parameters, tabs, promoted flags; base parameters reported. |
| `legomir_lgCarve.hda` | `lgCarve` "Vex Carve": 2 parameters; `Contents` reported as binary `HouLC`, not read. |
| `legomir_lgPromoteMinMax.otl` | `lgPromoteMinMax` "Promote min and max": 6 parameters, one dynamic menu; `Contents` reported as binary `HouLC`, not read. |

Real assets whose handlers use HOM calls outside the subset above report
those calls as errors in the node's Python reports instead of failing the
load.

## Limits

- A full `.otl` binary reader is out of scope. Binary `HouLC` contents are
  reported, not decoded, and the child network is never cooked.
- Dynamic menus, base parameters, multiparameter blocks and expression
  defaults are reported, not resolved.
- The node passes its first input geometry through. It does not run a
  `Contents` SOP network, and extra inputs beyond the first are not cooked.
- Only Python handlers listed above run. `OnInputChanged` and every other
  event section, and every HScript handler, are reported as not run.
- The browser build keeps installed assets in memory for the page session,
  cannot read local paths or run the CLI, and does not run Python. The pane
  says both limits plainly.
- Stream's own `.streamhda` subnet assets are unchanged; Houdini add-ons do not
  replace them.

## Tests

- `addons::container::tests` (10): fixture `.hda` archives built in the test,
  including INDX, gzip/cpio, newc, corrupt gzip sections, truncated tables and
  out-of-range entries.
- `addons::dialog::tests` (4): DialogScript lexer and parameter parsing.
- `addons::operator::tests` (5): definitions, promoted parameters, Contents
  root prefix, binary `HouLC` reporting.
- `addons::ui::tests` (2): kittest over the template controls, tab switching
  and folder expansion; ramp parsing.
- `addons::store::tests` (3): install, list, remove, registry round trip and
  the byte-for-byte original file.
- `addons::fixture::trial_tests` (1): the committed trial `.hda` matches the
  generator (plus 1 ignored test that writes it).
- `addons::run::tests` (2): report line formatting.
- `graph::tests::addon_node_keeps_operator_snapshot_parameters_and_colour_through_save_and_load`:
  node snapshot, values and colour save and reload, and a callback runs after
  reload without the asset installed.
- Four `graph::tests::addon_python_*` tests: `OnCreated` colour, `twist` and
  `reset` callbacks, module-level code with a side effect, `OnParmChanged`
  with `parm_name`/`parm_value`, error reports and not-run reports.
- `tests/addons_cli.rs` (2): the real binary runs install, duplicate refusal,
  list, remove, unknown input and a missing file.
- `tests/mcp_addons.rs` (1): JSON-RPC `stream_addons_install`, `_list` and
  `_remove` against `stream --mcp`.
- `app::tests::addons_docs_shot_builds_a_trial_node_from_the_seeded_asset_and_saves_it`:
  the docs view seeds the trial asset, builds the node from it and reloads it.

## Issue #45 reply line

A suggested reply for GitHub issue #45 ("compatibility with Houdini add ons"):

> Stream now reads, installs and uses readable Houdini `.hda` and `.otl`
> add-ons. `stream addons sections|params <file>` lists the container sections
> and operator definitions; `stream addons install <file>` keeps the original
> file in `~/.stream/addons` and `list`/`remove` manage it (also MCP tools
> `stream_addons_install`, `stream_addons_list`, `stream_addons_remove`). The
> Add-ons pane lists assets and their parameters, the network Add menu creates
> a node from an installed operator with template-driven controls and its
> promoted parameters, and the node saves in the scene file. The asset's
> Python runs in Stream's Python runner (`PythonModule`, `OnCreated`,
> parameter callbacks and `OnParmChanged`). Unreadable parts (binary `HouLC`
> contents, dynamic menus, multiparms, HScript handlers, `OnInputChanged` and
> other event sections, everything Python in the browser) are reported, not
> dropped. A full `.otl` binary reader and a Contents network cook are still
> out of scope; the node passes its first input through. Scope, limits and the
> trial asset `examples/addons/stream_trial.hda` are in `docs/ADDONS.md`.
