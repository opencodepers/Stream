# Python panels

A Python panel is a small Python file that adds its own UI tab to Stream. The
script registers a build function with `stream.panels.register()`. Stream runs
that function to get a list of widgets, draws them with egui, and sends button
clicks and value changes back to the script. The panel can read the current
node and selection, set parameters, select nodes and write a status bar message.

Source: `src/panels_py.py` (the `stream.panels` module), `src/panels.rs` (script
loading, widget rendering and error panes). Tests: `tests/python_panels.rs` and
the `panels::tests` and `app::history_tests` panel tests.

![The Resolution example panel open beside the Grid parameters and Scene View](shots/python-panels/1440x900.png)

## Quick start

Save this as `hello_panel.py`:

```python
from stream import panels as p


def build(ctx):
    name = ctx.current_node.path if ctx.current_node else "no node selected"
    with p.column():
        p.label("Current node: %s" % name)
        clicks = p.button("Say hello", on_click=lambda: ctx.set_status("Hello from Python"))
        p.log("Clicks: %d" % clicks.value)


p.register("hello", "Hello Panel", build)
```

Load it in one of these ways:

```
stream --python-panel-dir examples/python_panels
stream --python-panel-dir my_panels
stream panels list --python-panel-dir my_panels
stream panels check my_panels/hello_panel.py
```

In the app, open the **+** menu of any dock pane and pick the panel under the
**Python panels** group. The example panels load with:

```
stream --python-panel-dir examples/python_panels
```

When Python is not available, the app still starts and says `Python panels
unavailable`; scripts are not run.

## The `stream.panels` API

### Registering a panel

```python
p.register(name, title, build_fn)
```

| Argument | Meaning |
| --- | --- |
| `name` | Panel type name. Letters, digits, `_`, `-` and `.` only; no spaces. Stored in the layout as `python:<name>`. |
| `title` | Text shown on the pane tab and in the **Python panels** menu. |
| `build_fn` | Called as `build_fn(ctx)` each time the panel draws. |

`register()` returns the panel name. A script can register more than one panel.
A duplicate name, an invalid name, an empty title or a non-callable build
function raises `ValueError` or `TypeError`.

The script runs with `__name__ == "__main__"` and `__file__` set to the script
path. `build_fn` runs in the same interpreter as the rest of Stream's Python, so
it can import standard modules and `hou`.

### Widgets

Every widget call returns a `Handle`. Read `handle.value` on the next build to
get the value the user chose; the value is kept in that panel's own state
between builds. `handle.set(value)` and `handle.value = value` change it from
Python. Handles also support `float(handle)`, `int(handle)`, `bool(handle)` and
`str(handle)`.

```python
with p.row():
    p.label("Amount")
    amount = p.slider("Amount", 0.0, 10.0, 2.5)

p.log("Stored amount: %.2f" % amount.value)
```

Each call also takes an optional `key="..."`. Without a key, the widget gets a
stable key from its kind and label; repeated labels get an occurrence suffix.
Give widgets explicit keys when two builds may change their order or when one
label appears twice.

| Call | Widget and value |
| --- | --- |
| `p.row(key=None)` | Horizontal container for widgets added inside `with p.row():`. Returns a container handle. |
| `p.column(key=None)` | Vertical container for widgets added inside `with p.column():`. The default layout is already vertical. |
| `p.label(text, key=None)` | Text line. |
| `p.button(text, on_click=None, key=None)` | Button. `on_click` runs when pressed. `handle.value` is the click count. |
| `p.slider(label, min=0.0, max=1.0, value=0.0, on_change=None, key=None, step=None)` | Float slider clamped to `min`..`max`. |
| `p.float_field(label, value=0.0, ...)` | Float input. Optional `min`, `max`, `step`, `on_change`, `key`; or positional `(label, value, min, max, on_change)`. |
| `p.int_field(label, value=0, ...)` | Integer input with the same options as `float_field`. |
| `p.text_field(label, value="", on_change=None, key=None)` | Single-line text input. |
| `p.dropdown(label, items, value=None, on_change=None, key=None)` | Choice list. `value` can be the current item or its index; `handle.value` is the chosen item string. |
| `p.toggle(label, value=False, on_change=None, key=None)` | Check box; `handle.value` is a bool. |
| `p.separator(key=None)` | Horizontal rule. |
| `p.tree(items, selected=None, on_select=None, key=None, label=None)` | Nested tree; see below. |
| `p.log(text="", key=None)` | Monospace read-only line for values, results and diagnostics. |

Labels, separators and logs are read-only and do not keep state. Buttons keep
their click count. `row` and `column` are the only containers; widgets called
outside any `with` block go into the panel's top-level column.

#### Callback arguments

`on_click`, `on_change` and `on_select` callbacks may take:

- no arguments: `lambda: ...`
- one value argument: `lambda value: ...`, receiving the new value (or the
  clicked button's count, or the selected tree item's value)
- two arguments: `lambda value, ctx: ...`
- one argument named `ctx` (or `context`): `lambda ctx: ...`

The callback runs inside the panel's Python context. `ctx.set_parameter()`,
`ctx.set_status()` and `ctx.select_node()` calls made in a callback take effect
at once, after the widget event. A callback exception shows as an error in the
panel, with its traceback, and does not stop the app or other panels.

#### Trees

`p.tree()` accepts items in any of these forms:

```python
p.tree(["Sphere", "Grid"])                          # labels and values are both strings
p.tree(["Alpha", "Beta"], selected="Alpha", on_select=pick)
p.tree([("Alpha", "a"), ("Beta", "b")], on_select=pick)   # (label, value)
p.tree([("Parent", "p", [("Child", "c")])], on_select=pick)  # (label, value, children)
p.tree([{"label": "Sphere", "value": "/obj/sphere", "children": []}])
p.tree({"Parent": ["Child A", "Child B"]})
```

`handle.value` is the selected item's value (or `None` before a selection).
Clicking an item calls `on_select(value)`. Pass `selected=` to show the current
selection from the scene; the stored tree value updates to match the selected
item and remains available on the next build.

### Panel context

`build_fn(ctx)` receives a `PanelContext`. Callbacks can also ask for it with
`lambda value, ctx: ...`, and `p.context()` returns the context of the panel
that is building.

| Member | Meaning |
| --- | --- |
| `ctx.current_node` | The node chosen from the current pane path, or the selected node, as a `NodeRef`; `None` when there is no current node. |
| `ctx.selected_nodes` | List of selected `NodeRef`s. |
| `ctx.scene_path` | Path of the open scene file, or `""` for a new scene. |
| `ctx.frame` | Current playbar frame as a float. |
| `ctx.nodes` | Every node in the scene as `NodeRef`s, in scene order. |
| `ctx.current_path`, `ctx.selected_paths` | Convenience path strings (`None` and a list). |
| `ctx.set_parameter(node, name, value)` | Set a node parameter. Also `ctx.set_parameter(name, value)` for the current node. |
| `ctx.set_status(message)` | Write a message to the status bar. Aliases: `ctx.status()`, `ctx.message()`, `ctx.show_status()`, `ctx.set_status_bar()`. |
| `ctx.select_node(node=None)` | Select one node (the current node by default). Alias: `ctx.select()`. |
| `ctx.select_nodes(nodes)` | Select a list of nodes. |
| `ctx.clear_selection()` | Clear the network selection. |

The same helpers exist at module level (`p.set_parameter(node, name, value)`,
`p.set_status(message)`, `p.status(message)`, `p.select_node(node)`), plus
`p.context()`.

A `NodeRef` is a dict with attribute access. It has `path`, `name`, `kind`
(for example `Grid`), `type` and `type_name`, `params` (a dict of current
parameter values by name) and `display` (the display flag). `NodeRef` compares
equal to a path string, so `node == "/obj/grid"` works in a callback.

```python
def build(ctx):
    node = ctx.current_node
    if node is None:
        p.label("Select an operator.")
        return
    rows = p.int_field("Rows", int(node.params.get("Rows", 10)), 1, 256)
    p.button("Apply", on_click=lambda: (
        ctx.set_parameter(node, "Rows", int(rows.value)),
        ctx.set_status("Rows set to %d" % int(rows.value)),
    ))
```

`set_parameter` accepts ints, floats, bools, strings, and 2- or 3-number lists
or tuples for vector parameters. Parameter names match parameter labels without
regard to case or spaces, so `rows`, `Rows` and `Resolution` all find the
matching control. Setting a value that the node already has does nothing, so a
build-time call does not flood the undo history. `set_parameter` needs an open
node path; the scene effect is applied after the build or callback returns.

### Widget state

Each panel has its own state dictionary, keyed by panel name and kept for the
app session. On the first build a widget stores its default value; later builds
read the stored value, even if the script passes a different default. State is
not written into the scene file; the layout only stores which panels are open.

## Load rules

On start, `stream panels list`, and `stream panels check`, Stream looks for panel
scripts in this order:

1. `panels/`, `python_panels/` and `.stream/panels/` next to the `stream`
   executable.
2. `panels/` and `python_panels/` in the current working directory.
3. `.stream/panels/` in the user home folder (`$HOME` or `%USERPROFILE%`).
4. Every folder given with `--python-panel-dir <dir>` (or
   `--python-panel-dir=<dir>`), in command-line order. Repeat the flag to add
   several folders.

In each folder Stream reads top-level files whose name ends in `.py`, skips
names that start with `_` or `.`, and runs files in sorted name order. Folders
are ignored when they do not exist or cannot be read. A folder seen twice by
two paths is scanned once, and a file already loaded in this process is not run
again. Each file runs once; duplicate panel names are an error. Subfolders are
not scanned.

Startup scripts (`pythonrc.py`, `ready.py`, `uiready.py`) are separate from
panel scripts. `--no-startup-scripts` only skips those startup scripts; panels
still load.

### Errors and isolation

A script can fail at load time or while building:

- **Load error:** If the file raises before registration completes, Stream
  adds an error entry named after the file (for example `broken (error)`) with
  the full Python traceback. If it registered a panel and then raised, that
  panel keeps its name and stores the traceback.
- **Build error:** If `build_fn` or a callback raises, or a Rust panic happens
  while rendering the escaped panel, only that panel's tab shows an error pane
  with the Python traceback. The rest of the app and every other panel keep
  running. A **Retry** button reruns the builder (for example after the scene
  state that caused the error has changed). A load error needs the script
  fixed and the app started again.
- `stream panels check <file>` reports load errors with traceback text and exit
  code 1. It never opens the app window.

Tracebacks show the script at the same lines Python reports, including the
`stream/panels.py` frames for API errors such as an invalid name.

## Pane menu and saved layouts

Each loaded panel appears in a pane's **+** menu under a **Python panels**
heading. Picking it adds a tab to that pane or focuses its existing tab.

The pane type name `python:<name>` is stored in the saved layout. Stream saves
the full workspace layouts (`build` and `main` docks) in scene JSON under
`layout`, so saving a scene with a Python panel tab open and loading it again
reopens the same tab at the same place. If the script is not loaded on the next
start, start Stream with its folder (for example `--python-panel-dir
examples/python_panels`) and the stored tab finds the panel by name again.
Layouts saved before this feature have no `layout` field and load with the
default workspace.

The panel changes the scene (parameters and selection) through the usual app
paths, so they take part in the normal scene edits, undo snapshots and status
messages.

## CLI

```
stream panels list [--python-panel-dir <dir>]...
stream panels check <file>
```

`panels list` scans the load folders and prints `Loaded N Python panels:`,
then one line for each panel with its name, title, source file and an `(error)`
marker when the script failed. The last line of each error traceback is printed
to stderr as a warning. With no panels it prints `No Python panels loaded.`

`panels check <file>` loads one script by path without opening the app or
scanning the load folders. On success it prints `OK: <file>` and each registered
panel as `name — title`, and exits 0. On error it prints the traceback to
stderr and exits 1. A missing file also exits 1. Python cannot start, exit
code is 1 with the Python status message.

`--python-panel-dir` is also accepted by the main app and `--ui-shot`, so a
screenshot or scene can load panels from a known folder:

```
stream --python-panel-dir examples/python_panels --ui-shot python-panels docs/shots/python-panels/1440x900.png --size 1440x900
```

## Examples

Both examples are in `examples/python_panels/` and require no extra files.

### Resolution (`resolution.py`)

Registers the **Resolution** panel (`resolution`). It finds a resolution-like
parameter on the selected operator (`resolution`, `rows`, `subdivisions`,
`segments`, `divisions`, `points`, or any parameter containing `resolution`),
shows an integer field holding the current value, and has an **Apply to
Selected** button. Applying calls `ctx.set_parameter()` on the node path and
writes `Set <param> on <node> to <value>` to the status bar. The panel also
logs the target parameter and pending value. When no operator is selected, or
the selected operator has no such parameter, it says so and does nothing.

```
stream --python-panel-dir examples/python_panels
```

Select a Grid and open Window menu or the pane **+** menu → Python panels →
Resolution.

![Resolution example panel at 1440x900](shots/python-panels/1440x900.png)

![Resolution example panel at 1280x800](shots/python-panels/1280x800.png)

### Scene Tree (`scene_tree.py`)

Registers the **Scene Tree** panel (`scene_tree`). It builds a tree from
`ctx.nodes`, groups nodes under their parent paths, and shows each node as
`name  (Kind)` with its scene path as the item value. The tree starts at
`/obj`. The current node is shown above the tree. Clicking a node calls
`ctx.select_node(path)` and sets the status bar to `Selected <path>`;
`selected=` keeps the tree in step with the network selection.

```
stream --python-panel-dir examples/python_panels
```

Then open the pane **+** menu → Python panels → Scene Tree and click any node.

## Limits and differences from Houdini

- Panels are immediate-mode egui trees, not Qt widgets. The API has the twelve
  widget calls above; there are no arbitrary canvas drawing calls, menus,
  tables, file dialogs, embedded viewports or custom event loops.
- Panels read scene state and set parameters, selection and the status message.
  They cannot add new node types, pane types, viewer states or cooking hooks.
- Panel state lives in memory for the app session. Only the open panel tabs and
  dock layout are saved in scenes, not widget values.
- There is no file watcher or live reload. A changed script needs an app
  restart (or `stream panels check` to test it first); **Retry** only reruns a
  builder that failed.
- The build function runs on each frame of the panel, so keep it quick and
  avoid blocking I/O inside `build()`.
- `stream panels list` and `check` run without a display and without opening the
  app, but they still need a working embedded CPython, like Python SOP and
  hython.
