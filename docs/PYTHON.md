# Python and HOM

Stream embeds CPython with pyo3. There is no separate `python.exe` process; the
interpreter lives in the app. A small `hou` module makes simple Houdini scripts
run unchanged.

Source: `src/python.rs`, `src/hou.py`. Tests: `tests/python/` (48 scripts), `tests/hython.rs` and `tests/python_geometry.rs`.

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
| `node.children()` | child nodes under the node (or the top-level nodes under `/obj`) |
| `node.createNode(type, name)` | create a node from any Tab-menu type name or common Houdini alias (`box`, `xform`, `geo`, `attribwrangle`, …); `name` is optional and made unique |
| `node.destroy()` | delete the node, its children and every wire that touched it |
| `node.setInput(index, node)`, `.input(index)`, `.inputs()` | wire, read and clear input connectors (`setInput(index, None)` clears one) |
| `node.moveTo(parent, name)` | move a node under `/obj` or a subnetwork node and rename it |
| `node.setDisplayFlag(value)`, `.isDisplayFlagSet()` | set or read the display flag in that network |

### Parameters

`parm.eval()`, `.evalAsFloat()`, `.set(value)`, `.name()`,
`.parmTemplate()` and `hou.parm("/obj/node/Parm")`. In the app a set writes the
new value back into the graph (so the Parameters pane and the cooked geometry
change), and in hython it changes the in-memory scene. A Python SOP cook still
sees its own temporary snapshot. Vector parameters return `hou.Vector3` (which
compares equal to the matching tuple) and accept a `hou.Vector3`, a tuple or a
list in `set()`.

### Maths types

| Type | What works |
| --- | --- |
| `hou.Vector2(x, y)` | `.x`, `.y`, indexing, iteration, `+`, `-`, `*`, `/`, `.dot()`, `.length()`, `.normalized()` |
| `hou.Vector3(x, y, z)` | `.x`, `.y`, `.z`, indexing, iteration, `+`, `-`, `*`, `/`, `.dot()`, `.cross()`, `.length()`, `.normalized()` |
| `hou.Matrix4(values)` | identity with no arguments, 16 row-major floats or four rows; `.identity()`, `*` and `.multiply()` for matrix product, `.transform(v)` and `m * v` for a `Vector3`, `.translation(v)`, `.at()`, `.setAt()`, `.asTuple()` |

Vectors and matrices use Houdini's row-vector convention: translation lives in
the last row and `v * M` is the transformed point. `Vector3` works as a
parameter value (for example `Translate`) and as a geometry attribute value
(`point.setAttribValue(name, hou.Vector3(...))`, `point.setPosition(v)`).
`Vector2` works as a two-component parameter value and as a vector attribute
value with its third component zero.

### Geometry

A Python SOP can build topology from scratch. `hou.Geometry` keeps the logical
polygons and polylines. The viewport, the headless renderer and VEX SOPs see
the same logical primitives: a quad is one polygon with four points, not two
triangles. The GPU and headless renderers triangulate only at draw time, and
picking maps each triangle back to its polygon.

| Call | Behaviour |
| --- | --- |
| `geo.points()`, `geo.prims()` | point and primitive wrappers |
| `geo.numPoints()`, `.numPrims()`, `.numVertices()` | counts |
| `geo.createPoints([(x, y, z), …])` | append points and return `hou.Point` objects |
| `geo.createPoint()`, `.addPoint(position)` | append one point |
| `geo.createPolygon(points)`, `.createPoly(points)` | create a polygon primitive, optionally with its points |
| `geo.createPolyline(points)` | create a polyline primitive |
| `geo.createPrim(type, points=None)`, `.addPrim(type, points=None)` | create `poly`, `polyline`, `mesh`, `tet`, `circle`, `sphere` or `tube` and return its `Prim` |
| `geo.createBox(size, center)` | append an 8-point, 6-quad box; returns `(points, prims)` |
| `geo.createSphere(radius, center, rows, cols)` | append a sphere mesh; returns `(points, prims)` |
| `geo.addGroup(kind, name, members=None)` | add a named point, prim, vertex or edge group |
| `geo.findPointAttrib(name)` | return the point `Attrib`, or `None` when it does not exist |
| `point.position()`, `.setPosition(p)`, `.number()` | point access |
| `point.attribValue(name)`, `.setAttribValue(name, value)` | point attributes |
| `prim.points()`, `.vertices()`, `.numVertices()`, `.position()` | primitive access |
| `prim.setVertex(i, point)`, `.addVertex(point)` | edit primitive topology |
| `prim.attribValue(name)`, `.setAttribValue(name, value)` | primitive attributes |
| `vtx.number()`, `.point()`, `.prim()`, `.position()`, `.setPosition(p)` | vertex access |
| `vtx.attribValue(name)`, `.setAttribValue(name, value)` | vertex attributes |
| `geo.pointAttribs()`, `.primAttribs()`, `.vertexAttribs()`, `.detailAttribs()` | attribute objects |
| `geo.addAttrib(kind, name, default)` | create an attribute on point, vertex, prim or detail |

`hou.attribType.Point`, `.Prim`, `.Vertex` and `.Detail` select the class.
The attribute type comes from the default value: a float, int, `hou.Vector3` /
`hou.Vector2`, list of floats, string, dict, or list of strings. `Cd`, `N`,
`pscale` and `P` work like attributes. Reading an attribute before `addAttrib`
raises; it is not a silent zero. String, dict and string-array values work on
points, vertices and primitives and save to scene JSON. In VEX read and write
them as `s@label`, `d@info`, `s[]@tags`, and read dict keys as `d@info.word`.

### Worked example: build a triangle and a box from scratch

Put this script in a Python SOP with no input:

```python
import hou

geo = hou.pwd().geometry()

# Triangle in the XY plane, built from three points and one polygon.
tri = geo.createPoints([(-1.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.0, 1.5, 0.0)])
geo.createPolygon(tri)

# Box above it: createBox returns its 8 points and 6 quad primitives.
box_points, box_prims = geo.createBox((1.2, 1.2, 1.2), (0.0, 3.0, 0.0))

assert geo.numPoints() == 11
assert geo.numPrims() == 7
assert len(box_points) == 8 and len(box_prims) == 6
```

The node output has 11 points and 7 logical primitives. For rendering and the
other SOPs it triangulates to 3 + 12 triangles. Run it headlessly with
`stream cook scene.json` and open the scene in the app to see the mesh.

### Worked example: a quad stays one polygon

```python
import hou

geo = hou.pwd().geometry()
pts = geo.createPoints([(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.0)])
quad = geo.createPolygon(pts)

assert geo.numPoints() == 4
assert geo.numPrims() == 1          # one quad, not two triangles
assert len(quad.points()) == 4
```

Counts stay 4 points and 1 primitive after `hou.hipFile.save` and a later load.
A VEX SOP in **Primitives** mode runs the snippet once over that quad, with
`primnum == 0`, `nprims == 1`, `primpoints(0, primnum)` returning all four
point numbers and `primverts(0, primnum)` returning its four vertices. Picking
the second triangle of the quad in the viewport still selects primitive 0.

### Worked example: createPrim shapes, point attributes and groups

```python
import hou

geo = hou.pwd().geometry()

# Every call returns the Prim, so its attributes can be set.
quad = geo.createPrim("poly", [(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (1.0, 1.0, 0.0), (0.0, 1.0, 0.0)])
line = geo.addPrim("polyline", [(0.0, 2.0, 0.0), (1.0, 2.0, 0.0), (2.0, 2.0, 0.0)])
tetra = geo.createPrim("tet")
grid = geo.createPrim("mesh")
disc = geo.createPrim("circle")
ball = geo.createPrim("sphere")
pipe = geo.createPrim("tube")

geo.addAttrib(hou.attribType.Prim, "part", "")
quad.setAttribValue("part", "floor")

# createPrim shapes add N, Ng and up on their points.
assert geo.findPointAttrib("N") is not None
assert geo.findPointAttrib("Ng") is not None
assert geo.findPointAttrib("up") is not None

# Point groups are visible by name in every SOP group field.
geo.addGroup("point", "floor_corners", [quad.points()[0], quad.points()[2]])
```

`mesh` matches the Grid SOP's default 14 x 14 size and 10 rows (121 points,
one logical mesh primitive), `tet` is a regular four-point tetrahedron,
`circle` matches the Circle SOP's 64-segment default (65 points), `sphere` the
Sphere SOP's default 0.35 radius and 20 subdivisions (861 points), and `tube`
the Tube SOP's 0.6 radius, 2.0 height, 48 segments and caps (194 points). A
`poly` or `polyline` accepts existing `Point` objects or position tuples. The
returned primitive attributes save and load, and named groups resolve in
fields such as Delete's **Group** parameter, the same as numeric group
specifications.

### VEX from Python

| Call | Behaviour |
| --- | --- |
| `hou.vex(snippet, geometry=None, run_over="points")` | run VEX on a `Geometry` (or geometry data dict) and return the cooked `Geometry`; `run_over` is `points`, `vertices`, `primitives`, `detail` or `volumes`; a VEX error raises `hou.OperationError` |
| `geo.vex(snippet, run_over="points")` | method form of `hou.vex` on this Geometry |

Volume records pass through the Python geometry conversion, so `run_over="volumes"`
reads `@density` at each voxel, writes edits back and adds a volume record for a
new float field name.

```python
import hou
geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, "height", 0.0)
result = hou.vex("@height += 2.0; @P.y += @height * 0.05;", geo, "points")
```

### Default generator polygon counts

Every mesh generator SOP outputs logical polygons, not just a triangle copy.
The viewport, headless renderer, VEX, HOM and scene JSON all read these same
primitive counts. A modifier that rebuilds topology keeps polygons as
polygons; **Triangulate** is the SOP that deliberately turns each polygon into
triangles.

| Generator SOP | Default points | Logical primitives | Shape |
| --- | ---: | ---: | --- |
| Grid | 121 | 100 | 100 quads |
| Box | 24 | 6 | 6 quads |
| Sphere | 861 | 800 | 720 quads and 80 pole triangles |
| Torus | 1625 | 1536 | 1536 quads |
| Tube | 194 | 50 | 48 side quads and 2 cap n-gons |
| Cone | 98 | 49 | 48 side triangles and 1 base n-gon |
| Circle | 65 | 1 | 1 64-gon |
| Capsule | 242 | 256 | 224 quads and 32 pole triangles |
| Platonic Solid (Tetrahedron) | 12 | 4 | 4 triangles |
| Platonic Solid (Dodecahedron) | 60 | 12 | 12 pentagons |
| Line | 24 | 1 | 1 polyline of 24 points |
| Path | 17 | 1 | 1 polyline of 17 points |
| Add (Polygon on) | 3 | 1 | 1 triangle |
| Font ("O") | 2 contour n-gons per cap | 2 front + 2 back contour n-gons and one quad per outline edge | Outer outline and hole are separate polygons |

Subdivide turns a default Grid into 441 points and 400 quads. Triangulate
turns that Grid into 121 points and 200 triangles. Seed, Tube with Caps off
has 48 quads; Cone with Caps off has 48 triangles; other subdivision, segment
and side parameters scale the counts by the same rules.

### Polygon outcomes for the remaining SOPs

| SOP | Test input | Logical result |
| --- | --- | --- |
| Refine | default Grid | 441 points, 400 quads |
| PolySplit | default Grid, Iterations 1 | 441 points, 400 quads |
| PolyCut | default Box, Position 0, Y axis | 32 points, 10 quads |
| PolySoup | default Grid | 400 points, 100 quads (one isolated piece each) |
| PolyReduce | default Grid, Percent 50 | 110 points, 50 quads |
| Boolean | Subtract two default Boxes offset by 0.8 on X | 24 points, 6 quads |
| PolyWire | default Box, Radius 0.01, Sides 4 | 96 points, 72 quads (12 wires x 4 side quads + 2 cap quads) |
| Font | Text "O" | front and back outer n-gon, separate hole n-gon, and one wall quad per outline edge |

**Triangulate 2D** and **TriDivide** stay triangle makers on purpose. Their
shelf and node tooltips say so, and they are the exceptions to the polygon
rules above.

Boolean keeps whole input polygons and clips them with BSP planes. It never
fans a quad into render triangles. A triangle appears only when an input
polygon was already a triangle (for example a Sphere pole or a Font wall) or
when a cut clips a three-corner piece off a polygon. Two quad boxes subtracted
at a face-aligned plane return quads only. PolyCut also keeps one polygon per
side of each input polygon; PolyWire welds points by position first so a box
edge is one tube, not one tube per face copy.

### Worked example: move every point by its index with a point-run Python SOP

Connect the triangle from above to a second Python SOP, set **Run over** to
**Points**, **Number of iterations** to 1 and **Merge** on, then use:

```python
p = pt.position()
pt.setPosition((p[0], p[1] + 0.1 * pt.number(), p[2]))
```

The script runs once per point. `pt` is the current `hou.Point`, `npoints` and
`nprims` are available, and `pt.number()` is the point index, so the three
triangle points rise by 0.0, 0.1 and 0.2. **Primitives** binds `prim`,
**Vertices** binds `vtx` (use `vtx.point()` for its point), **Detail** runs
once, and **Numbers** binds `num` to `0 … iterations - 1`. With **Merge** off,
the geometry resets to the input before each pass or iteration; with it on,
edits accumulate. Detail with one iteration and Merge on is the default, so
older scenes keep their behaviour.

### Worked example: write a string attribute and read it back

```python
import hou

geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, "label", "")
geo.addAttrib(hou.attribType.Point, "info", {})
geo.addAttrib(hou.attribType.Point, "tags", [])

for index, point in enumerate(geo.points()):
    point.setAttribValue("label", "crest" if index == 0 else "slope")
    point.setAttribValue("info", {"row": index, "side": "left"})
    point.setAttribValue("tags", ["terrain", "part_%d" % index])

first = geo.points()[0]
assert first.attribValue("label") == "crest"
assert first.attribValue("info")["row"] == 0
assert first.attribValue("tags") == ["terrain", "part_0"]
```

The values survive `hou.hipFile.save` and a later load, and a downstream
Attribute Wrangle reads and writes them as `s@label`, `d@info`,
`d@info.row` and `s[]@tags`. Point, vertex and primitive attributes all use the
same three types, and the saved geometry JSON keeps the fields typed as
strings, dicts and string arrays.

### Frame and playbar

`hou.frame()`, `hou.setFrame(frame)`, `hou.time()`, `hou.playbar.frame()`,
`.setFrame()`, `.fps()`, `.playbackRange()`. The range comes from the real
scene playbar through `Graph::set_playback`, not a constant. A frame change in
a startup script updates the app timeline and the graph frame; in hython it
updates the session scene.

### Scene files

`hou.hipFile.save(path)` writes the current in-memory scene in Stream's scene
JSON format. `hou.hipFile.load(path)` replaces the current scene from that
file and refreshes the HOM node table. In hython these calls act on the live
scene immediately, so a later `hou.node()` sees the loaded nodes. The scene the
app writes through **File → Save** is the same format and opens in either
place.

### Worked example: build and save a scene

This script creates a Geometry object under `/obj`, builds a Box and a
Transform inside it, wires the Box into the Transform, moves the Transform
with a `hou.Vector3`, sets the display flag and saves the scene:

```python
import hou

obj = hou.node("/obj")
geo = obj.createNode("Geometry", "geo1")
box = geo.createNode("Box", "box1")
xform = geo.createNode("Transform", "xform1")
xform.setInput(0, box)
xform.parm("Translate").set(hou.Vector3(2.0, 1.5, 0.5))
xform.setDisplayFlag(True)
hou.hipFile.save("my_first_scene.json")
```

Run it headlessly and open the result in the app:

```sh
stream hython my_scene.py
stream my_first_scene.json
```

The same pattern works in one command with `--scene` and `--save`:

```sh
stream hython edit_scene.py --scene in.json --save out.json
```

`docs/shots/hython-scene/build_scene.py` is the three-node Box → Transform →
Color scene in `docs/shots/hython-scene/scene.json`; the screenshots beside it
show the app after opening the file hython saved.

![The app after opening the scene hython saved: Box, Transform and Color wired, with the Transform Translate Vector3 visible](shots/hython-scene/1440x900.png)

## Python SOP

A **Python** SOP edits its input geometry, or builds geometry from scratch when
it has no input. By default the script runs once over the whole geometry
(`Run over = Detail`, one iteration, **Merge** on), so existing detail scripts
keep their behaviour. The **Run over** choices are **Detail**, **Primitives**,
**Points**, **Vertices** and **Numbers**. Each run gets `geo` and the counts
`npoints` and `nprims`, plus the current `pt`, `prim`, `vtx` or `num`.
**Number of iterations** repeats the pass; with **Merge** off, the geometry
resets to the input before each pass or iteration. **Numbers** runs `num` from
0 to iterations - 1.

The geometry shots show a Python SOP that builds a wavy 9 x 9 quad mesh
from scratch, followed by a point-run Python SOP that lifts every point by its
index. The selected node shows **Run over** set to **Points**:

![The wavy mesh built by a Python SOP, with the point-run Python SOP selected and Run over set to Points](shots/python-geometry/1440x900.png)

![The same python-geometry scene at 1280x800](shots/python-geometry/1280x800.png)

`docs/shots/python-geometry/` has `scene.json`, `build_scene.py` that made it,
the two UI shots and a headless render in `headless.png`.

The poly-quads shots show 25 flat-shaded quads written by a Python SOP with
`createPrim("poly")`. The Geometry Spreadsheet detail view reads **Points 100**
and **Primitives 25**, one primitive per quad:

![25 script-built quads with flat shading, the Python SOP parameters and the geometry detail reading 25 primitives](shots/poly-quads/1440x900.png)

![The same poly-quads scene at 1280x800](shots/poly-quads/1280x800.png)

![Headless render of the 25 flat-shaded quads](shots/poly-quads/headless.png)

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
stream hython script.py --scene in.json --save out.json
stream hython
```

With no script and no `-c`, `stream hython` starts an interactive REPL. It
shows `>>> ` for a line and `... ` for a multi-line block; finish a block with
a blank line. Expression results print as they do in Python, an exception
prints its traceback without ending the session, and `Ctrl-D` exits. The
session keeps its input lines in `hou.replHistory()` (also `hou.history()`).

```text
>>> x = 2
>>> x + 3
5
>>> 1 / 0
Traceback (most recent call last):
  ...
ZeroDivisionError: division by zero
>>> x * 4
8
>>> def twice(v):
...     return v * 2
...
>>> twice(21)
42
```

A real captured session is in `docs/shots/hython-scene/repl.txt`.

It shares the one embedded CPython initialisation and `src/hou.py` with the
app. Standard output is the script's output, a normal return exits 0, and an
exception prints its traceback to stderr and exits 1. `--scene <path>` loads a
scene JSON into the in-memory hython session so scripts can read nodes and set
parameters without the UI; `--save <out.json>` writes the scene after the
script or REPL runs; `--no-startup-scripts` skips startup scripts. Scene
building calls (`createNode`, `destroy`, `setInput`, `moveTo`, display flags)
and `hou.hipFile.save/load` act on the live scene.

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

## Python panels

Scripts that import `stream.panels` can add their own UI tabs to Stream. A
script calls `stream.panels.register(name, title, build_fn)`; Stream scans its
panel folders (`panels/`, `python_panels/` and `.stream/panels/` next to the
executable or in the working folder, `~/.stream/panels/`, and every
`--python-panel-dir`) on load. Loaded panels appear in the pane **+** menu under
**Python panels**. A panel builds its widgets with immediate-mode calls
(`row`, `column`, `label`, `button`, `slider`, `float_field`, `int_field`,
`text_field`, `dropdown`, `toggle`, `separator`, `tree`, `log`), reads the
current node, selection and scene path from its context, and can set a node
parameter, select nodes and post a status bar message. A failing script shows
its Python traceback in its own error pane and does not stop the app or other
panels. Open panel tabs are saved in the scene `layout` field as
`python:<name>`, so they reopen when the scene loads and the script is loaded.

Two examples ship in `examples/python_panels/`: `resolution.py` sets the
resolution parameter on the selected operator, and `scene_tree.py` lists the
scene nodes in a tree and selects a node on click. Run them with:

```
stream --python-panel-dir examples/python_panels
stream panels list --python-panel-dir examples/python_panels
stream panels check examples/python_panels/resolution.py
```

The full API, load rules and example notes are in [docs/PANELS.md](PANELS.md)
(or `docs/PANELS.md` from the repository root).

![The Resolution example panel open in the editor](shots/python-panels/1440x900.png)

## Tests

`tests/python/` has 48 scripts with assertions inside the file. The runner
starts the context, runs the script, and treats a raised exception as failure
unless the file starts with `# @error <text>`. Covered: root and node lookup,
missing nodes, parm read/write/float/tuple, `nodeType().category()`, inputs and
outputs, cook, errors, frame and time, `setFrame`, playbar and `playbackRange`,
pwd/parent/children, points and prims, P and Cd, position writes, add and read
float/vector/int attributes, `Vector3` parameter and attribute values, missing
attributes, createPoint, primitive attributes and position, a full move-and-write
pipeline, a grid pipeline through the graph, tracebacks, and an unimplemented
call. `tests/hython.rs` spawns the binary to check `-c`, script files, exit
codes, the bad-snippet traceback, the interactive REPL (results, multiline
blocks, errors, history), creating and wiring three nodes, saving and loading
the scene in a second run, `--scene`/`--save`, `destroy()`, and vector and
matrix maths. `tests/python_geometry.rs` checks topology creation (triangle and
box point/primitive counts), point-run movement, vertex-run iteration counts,
string/dict/string-array save and load, VEX reads and writes of those types,
and a headless render of a box built in Python. `tests/poly_quads.rs` checks
that a Python quad stays 4 points and 1 polygon after save/load, that VEX
primitives mode runs once and reads four `primpoints()`, that viewport picking
maps back to the logical polygon, the counts and N/Ng/up attributes of every
`createPrim` type, and named point groups in a SOP group field.
`tests/sop_quads.rs` checks the default Grid (100 quads, 121 points) and Box
(6 quads), the Sphere's 720 quads and 80 pole triangles, Subdivide keeping a
quad grid as 400 quads, Triangulate making 200 triangles, and a VEX primitive
run visiting each SOP-made quad once. `tests/sop_polys.rs` checks Refine,
PolySplit, PolyCut, PolySoup, PolyReduce, Boolean subtract, PolyWire and the
Font hole, proving each keeps logical polygons and avoids unintended triangles.

## What HOM still cannot do

- `createPolygon`, `createPoly`, `createPolyline`, `createPrim`, `addPrim`,
  `createBox` and `createSphere` cover polygon, polyline and primitive-shape
  builders; there are no NURBS/Bezier/volume or packed primitives, no hex or
  point primitive type, and no constraint/connectivity attributes such as
  `class`, `connectivity` or `component`.
- The mesh generator SOPs, topology modifiers (Subdivide, Smooth, PolyBevel,
  PolyExtrude, PolyCap, Divide, Remesh, Catmull-Clark, Extrude, Sweep, Revolve,
  Loft and Skin), Refine, PolySplit, PolyCut, PolySoup, PolyReduce, Boolean,
  PolyWire and Font glyphs output logical polygons. **Triangulate**, **Triangulate 2D** and **TriDivide** are the deliberate triangle makers; some simulation output and some older triangle-only utility SOPs (PolyWire-like helpers, PolyFill, PolyExpand2D and similar older utilities) still write triangle lists.
- Groups can be created with `addGroup` and are resolved by name in SOP group
  fields, but group sets (`pointGroups()`, `primGroups()`) and editable group
  objects are not exposed, and edge/vertex groups are stored without a full
  Houdini ordered-group model.
- Logical polygons are preserved through Python SOPs, save/load, VEX and the
  viewport, and the main procedural SOPs such as Grid, Box, Boolean, PolyCut
  and PolyWire now output logical polygons. A few older utility SOPs and
  simulation outputs still rebuild triangle topology.
- Node creation covers every Tab-menu type and common Houdini alias, but
  parameter templates are still a short summary rather than full Houdini
  template objects, and node type categories are inferred from names.
- `Vector2`, `Vector3` and `Matrix4` cover the common arithmetic; `Matrix4`
  has no inverse, transpose, determinant or matrix parameters/attributes, and
  `Vector2`/`Vector3` have no rotation or matrix helpers beyond `transform`.
- Named node bundles are available: `hou.nodeBundle(name)` returns the bundle or `None`, `hou.nodeBundles()` lists every bundle, and `hou.addNodeBundle(name)` creates one. A `NodeBundle` has `name()`, `pattern()`, `setPattern()`, `nodes()`, `nodePaths()`, `contains()`, `addNode()`, `removeNode()` and `destroy()`; membership follows name/type patterns and explicit nodes, and changes are saved with the scene.
- No groups, viewport, viewer states, PDG (`pdg`), Houdini Engine
  (`hapi`) or HScript. Python panels and the panel context selection helpers
  are available through `stream.panels`; HOM itself has no panel objects.
- `hipFile` reads and writes Stream scene JSON only: no `.hip`/`.hiplc` binary
  format, no merge, no frame ranges beyond the scene playback, and no
  incremental save versions.
- A string-array attribute is stored as a typed column, but there is no
  per-attribute string dictionary UI; addAttrib cannot choose a type for an
  empty list until a string value is written.
- `stream hython` history is in memory for the session; there is no readline
  editing or saved history file.
