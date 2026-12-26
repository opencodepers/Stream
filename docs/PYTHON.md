# Python and HOM

Stream embeds CPython with pyo3. There is no separate `python.exe` process; the
interpreter lives in the app. A small `hou` module makes simple Houdini scripts
run unchanged.

Source: `src/python.rs`, `src/hou.py`. Tests: `tests/python/` (47 scripts) and `tests/hython.rs`.

## Python version

The build links against the CPython stable ABI (`abi3-py38`), so CPython 3.8 or
newer can load the interpreter. Development and tests used **CPython 3.12.10**
on Windows 11 on an Intel i5-1135G7.

At start the app prints the interpreter it found:

```
Python: 3.12.10 (tags/v3.12.10:0cc8128, Apr  8 2025, 12:21:36) [MSC v.1943 64 bit (AMD64)]
```

The status bar shows `Python 3.12.10`, and the Python SOP parameter pane shows
the full version. If the interpreter cannot start, the app keeps running, the
status says `Python unavailable`, and every Python node and expression reports
the reason.

The stable ABI needs `python3.dll` on the machine. If that library is absent,
Windows cannot load the app at all; this build cannot hide a missing DLL.

## The `hou` module

A growing subset is implemented. Anything else raises `hou.OperationError` with
the missing name, for example `hou.Node.intersect is not implemented`.

### Nodes

| Call | Behaviour |
| --- | --- |
| `hou.node(path)` | find a node at `/obj/<title>`; missing paths raise |
| `hou.node("/")`, `hou.node("/obj")` | root and object folder |
| `hou.pwd()`, `hou.parent()`, `hou.root()` | current and parent nodes |
| `node.name()`, `.path()`, `.type()` | identity |
| `node.nodeType()` | node type with `.name()` and `.category()` (`Sop`, `Object`, `Manager`, …) |
| `node.parm(name)` | one parameter; missing names raise |
| `node.parmTuple(name)` | parameter tuple |
| `node.inputs()`, `.outputs()` | connected nodes |
| `node.cook(force)` | no-op cook for this graph |
| `node.errors()` | tuple of error strings |
| `node.geometry()` | geometry of the cooking node |
| `node.children()` | child nodes |

### Parameters

`parm.eval()`, `.evalAsFloat()`, `.set(value)`, `.name()`,
`.parmTemplate()` and `hou.parm("/obj/node/Parm")`. In the app a set writes the
new value back into the graph (so the Parameters pane and the cooked geometry
change), and in hython it changes the in-memory scene. A Python SOP cook still
sees its own temporary snapshot.

### Geometry

| Call | Behaviour |
| --- | --- |
| `geo.points()`, `geo.prims()` | point and triangle wrappers |
| `geo.pointAttribs()`, `.primAttribs()`, `.vertexAttribs()`, `.detailAttribs()` | attribute objects |
| `point.position()`, `.setPosition(p)` | point position |
| `point.attribValue(name)`, `.setAttribValue(name, value)` | any point attribute |
| `prim.points()`, `.position()`, `.attribValue()`, `.setAttribValue()` | primitive access |
| `geo.createPoint()` | append a point |
| `geo.addAttrib(kind, name, default)` | create a float, int, vector or array attribute |

`hou.attribType.Point`, `.Prim`, `.Vertex` and `.Detail` select the class.
`Cd`, `N`, `pscale` and `P` work like attributes. Reading an attribute before
`addAttrib` raises; it is not a silent zero.

### Frame and playbar

`hou.frame()`, `hou.setFrame(frame)`, `hou.time()`, `hou.playbar.frame()`,
`.setFrame()`, `.fps()`, `.playbackRange()`. The range comes from the real
scene playbar through `Graph::set_playback`, not a constant. A frame change in
a startup script updates the app timeline and the graph frame; in hython it
updates the session scene.

## Python SOP

Create a **Python** SOP. The script runs once, not once per point, and edits
the input geometry itself. Use a loop over `geo.points()` for per-point work,
like a wrangle that runs over points:

```python
import hou

geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, "height", 0.0)
for index, point in enumerate(geo.points()):
    p = point.position()
    point.setPosition((p[0], p[1] + 1.0, p[2]))
    point.setAttribValue("height", float(index))
```

The returned geometry becomes the node output. On error the node returns its
input unchanged, and the parameter pane shows the full traceback with the
script line:

```
Traceback (most recent call last):
  File "hou.py", line 535, in _run_sop
  File "<Python SOP>", line 3, in <module>
AssertionError
```

![A 120x120 grid whose Y positions were rewritten by a Python SOP using math.sin on the point X and the frame](shots/python.png)

## Parameter expressions

A parameter field can use Python when it contains `hou.`, `ch(` or `chs(`, or
when it starts with `python:`:

```text
hou.frame() * 0.5
hou.time() + 2
ch("height") * 2
chs("label") == "on"
$F + ch("offset")
python:hou.frame()*2
```

`ch()` and `chs()` read the node's spare parameters. `$F` and `$T` are
expanded in the same expression. `python:` forces Python even when the text has
no `hou.` call, and the result is re-evaluated for each frame. Existing
expressions such as `$F * 0.5` or `clamp(sin($F * 0.05), 0, 1) * height` still
use the old parser and do not start Python. A Python error appears inline on the
field.

## Headless use

Run one Python SOP script over a grid:

```
stream --python-script assets/demos/python_wave.py
```

Run it on a scene's display geometry instead:

```
stream --python-script assets/demos/python_wave.py --scene assets/demos/vex_noise.json
```

Compare Python and VEX point loops over 100,000 points:

```
stream --python-bench
```

The test suite runs every script in `tests/python/`:

```
cargo test --bin stream python::tests
```

## Performance

`--python-bench` moves 100,000 points with the same loop in Python and VEX:

| Language | Time | Per point |
| --- | --- | --- |
| Python SOP | 743 ms | 7.4 µs |
| VEX | 14 ms | 0.14 µs |

Python pays for building `Point` objects, one Python call per position read and
write, and converting the geometry in and out. VEX runs inside the interpreter
with no boundary crossing. This is the cost of the boundary.

## hython

`stream hython` runs Python with the same `hou` module and no window or GPU:

```sh
stream hython script.py
stream hython -c "import hou; print(hou.node('/obj').nodeType().category())"
stream hython --scene scene.json -c "print(hou.node('/obj/Box').parm('Size').eval())"
```

It shares the one embedded CPython initialisation and `src/hou.py` with the
app. Standard output is the script's output, a normal return exits 0, and an
exception prints its traceback to stderr and exits 1. `--scene <path>` loads a
scene JSON into the in-memory hython session so scripts can read nodes and set
parameters without the UI; `--no-startup-scripts` skips startup scripts.

```text
$ stream hython --no-startup-scripts -c "import hou; print('hython', hou.frame(), hou.playbar.playbackRange(), hou.node('/obj').nodeType().category())"
Python: 3.12.10 ...
hython 1.0 (1.0, 240.0) Object
```

## Startup scripts

At Python start, app ready and after the first UI frame Stream looks for these
scripts in `$HOME/.stream/` (or `%USERPROFILE%\.stream\` on Windows), then in
`.stream/` and directly next to the executable:

| Script | When it runs |
| --- | --- |
| `pythonrc.py` | when Python starts, before the app window |
| `ready.py` | when the app has loaded its scene and is ready |
| `uiready.py` | after the UI has drawn its first frame |

A traceback in any startup script becomes a warning line in the status bar
(with the full traceback on hover), does not stop startup, and parameter or
frame changes made before the error still reach the scene. `--no-startup-scripts`
skips all three for tests.

![The app after ready.py changed the tilt Transform and raised a warning](shots/python-runner/1440x900.png)

## Tests

`tests/python/` has 47 scripts with assertions inside the file. The runner
starts the context, runs the script, and treats a raised exception as failure
unless the file starts with `# @error <text>`. Covered: root and node lookup,
missing nodes, parm read/write/float/tuple, `nodeType().category()`, inputs and
outputs, cook, errors, frame and time, `setFrame`, playbar and `playbackRange`,
pwd/parent/children, points and prims, P and Cd, position writes, add and read
float/vector/int attributes, missing attributes, createPoint, primitive
attributes and position, a full move-and-write pipeline, a grid pipeline
through the graph, tracebacks, and an unimplemented call. `tests/hython.rs`
spawns the binary to check `-c`, script files, exit codes and the bad-snippet
traceback.

## What HOM still cannot do

- No `hou.Geometry` topology creation (`createPrim`, `addPrim`).
- No node creation, deletion, wiring or parameter templates with full types.
- No `hou.Vector3`, `hou.Matrix4`, groups, bundles, selections or viewport.
- No Python panels, viewer states, PDG (`pdg`), Houdini Engine (`hapi`) or
  HScript.
- No interactive hython REPL; hython runs one script file or `-c` snippet.
- No scene save from hython (`hipFile`).
- No geometry attributes of type string or dict, and no string arrays as
  attributes.
- The Python SOP has no For-Each or per-point run mode, matching Houdini.
