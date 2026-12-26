"""A small Houdini Object Model for Stream's Python SOP.

The module is executed inside the embedded CPython interpreter. Rust sets the
current node, a node snapshot and the input geometry for each script. Anything
outside this file is not implemented, and asking for it raises an error that
names the missing call.
"""

import builtins
import math
import sys
import traceback


class OperationError(Exception):
    """A HOM call failed the way Houdini would report it."""


class _MissingAttribute(OperationError):
    pass


class _AttribKind:
    def __init__(self, name):
        self._name = name

    def __repr__(self):
        return "hou.attribType.%s" % self._name


class _AttribTypeNamespace:
    Point = _AttribKind("Point")
    Prim = _AttribKind("Prim")
    Vertex = _AttribKind("Vertex")
    Detail = _AttribKind("Detail")


attribType = _AttribTypeNamespace()


class _NodeType(str):
    def name(self):
        return str(self)

    def category(self):
        kind = str(self)
        if kind == "root":
            return "Manager"
        if kind == "obj":
            return "Object"
        for label, category in (
            ("Dop Network", "Dop"),
            ("Pop Network", "Pop"),
            ("Fem Network", "Dop"),
            ("Vop Network", "Vop"),
            ("Chop Network", "Chop"),
            ("Lop Network", "Lop"),
            ("Cop Network", "Cop"),
            ("Mat Network", "Shop"),
            ("Top Network", "Top"),
            ("Camera", "Object"),
            ("Light", "Object"),
        ):
            if kind == label:
                return category
        if "SOP" in kind or kind in ("Python", "Python SOP"):
            return "Sop"
        return "Sop"


class _Namespace:
    pass


def _kind_name(kind):
    if kind not in (attribType.Point, attribType.Prim, attribType.Vertex, attribType.Detail):
        raise OperationError("attrib type must be hou.attribType.Point, Prim, Vertex or Detail")
    return {attribType.Point: "point", attribType.Prim: "prim", attribType.Vertex: "vertex", attribType.Detail: "detail"}[kind]


def _value_type(default):
    if isinstance(default, tuple) or isinstance(default, list):
        if len(default) == 3 and all(isinstance(item, (int, float)) for item in default):
            return "vector"
        return "array"
    if isinstance(default, int) and not isinstance(default, bool):
        return "int"
    return "float"


def _copy_value(value):
    if isinstance(value, (list, tuple)):
        return list(value)
    return value


class Attrib:
    def __init__(self, name, kind, size=1):
        self._name = name
        self._kind = kind
        self._size = size

    def name(self):
        return self._name

    def type(self):
        return _NodeType(self._kind)

    def size(self):
        return self._size

    def dataType(self):
        return self._kind

    def __getattr__(self, name):
        raise OperationError("hou.Attrib.%s is not implemented" % name)


class Point:
    __slots__ = ("_geo", "_index")

    def __init__(self, geometry, index):
        self._geo = geometry
        self._index = index

    def number(self):
        return self._index

    def position(self):
        return tuple(self._geo._positions[self._index])

    def setPosition(self, position):
        values = list(position)
        if len(values) != 3:
            raise OperationError("setPosition needs three numbers")
        self._geo._positions[self._index] = [float(values[0]), float(values[1]), float(values[2])]

    def attribValue(self, name):
        return self._geo._point_value(self._index, name)

    def setAttribValue(self, name, value):
        self._geo._set_point_value(self._index, name, value)

    def geometry(self):
        return self._geo

    def __getattr__(self, name):
        raise OperationError("hou.Point.%s is not implemented" % name)


class Prim:
    __slots__ = ("_geo", "_index")

    def __init__(self, geometry, index):
        self._geo = geometry
        self._index = index

    def number(self):
        return self._index

    def points(self):
        base = self._index * 3
        return tuple(Point(self._geo, self._geo._indices[base + offset]) for offset in range(3))

    def vertices(self):
        return self.points()

    def position(self):
        points = self.points()
        if not points:
            raise OperationError("primitive %d has no points" % self._index)
        total = [0.0, 0.0, 0.0]
        for point in points:
            value = point.position()
            for axis in range(3):
                total[axis] += value[axis]
        return tuple(total[axis] / len(points) for axis in range(3))

    def attribValue(self, name):
        return self._geo._prim_value(self._index, name)

    def setAttribValue(self, name, value):
        self._geo._set_prim_value(self._index, name, value)

    def geometry(self):
        return self._geo

    def __getattr__(self, name):
        raise OperationError("hou.Prim.%s is not implemented" % name)


class Geometry:
    def __init__(self, data):
        self._positions = [list(value) for value in data.get("positions", [])]
        self._indices = list(data.get("indices", []))
        self._attrs = {"point": {}, "prim": {}, "vertex": {}, "detail": {}}
        for owner, table in data.get("attrs", {}).items():
            for name, column in table.items():
                self._attrs[owner][name] = {
                    "kind": column["kind"],
                    "values": [_copy_value(value) for value in column["values"]],
                }

    # ---- attributes ---------------------------------------------------------

    def _count(self, owner):
        if owner == "point":
            return len(self._positions)
        if owner == "prim":
            return len(self._indices) // 3
        if owner == "vertex":
            return len(self._indices)
        return 1

    def _default(self, kind):
        if kind == "vector":
            return [0.0, 0.0, 0.0]
        if kind == "array":
            return []
        if kind == "int":
            return 0
        return 0.0

    def addAttrib(self, kind, name, default=0.0, transform_as_normal=False):
        owner = _kind_name(kind)
        if not name:
            raise OperationError("addAttrib needs a name")
        if name in self._attrs[owner]:
            return Attrib(name, self._attrs[owner][name]["kind"])
        value_kind = _value_type(default)
        count = self._count(owner)
        self._attrs[owner][name] = {
            "kind": value_kind,
            "values": [_copy_value(default) for _ in range(count)],
        }
        return Attrib(name, value_kind, len(default) if isinstance(default, (list, tuple)) else 1)

    def _attrib_objects(self, owner):
        result = []
        if owner == "point":
            result.append(Attrib("P", "vector", 3))
    # Houdini exposes the built-in point attributes too.
        if owner == "point":
            for name, special in (("Cd", "vector"), ("N", "vector"), ("pscale", "float")):
                if name not in self._attrs[owner]:
                    result.append(Attrib(name, special, 3 if special == "vector" else 1))
        for name, column in self._attrs[owner].items():
            size = 3 if column["kind"] == "vector" else 1
            result.append(Attrib(name, column["kind"], size))
        return tuple(result)

    def pointAttribs(self, kind=None):
        if kind is not None and kind != attribType.Point:
            return tuple()
        return self._attrib_objects("point")

    def primAttribs(self, kind=None):
        if kind is not None and kind != attribType.Prim:
            return tuple()
        return self._attrib_objects("prim")

    def vertexAttribs(self):
        return self._attrib_objects("vertex")

    def detailAttribs(self):
        return self._attrib_objects("detail")

    # ---- values -------------------------------------------------------------

    def _get(self, owner, index, name):
        if owner == "point" and name == "P":
            return tuple(self._positions[index])
        if name not in self._attrs[owner]:
            raise _MissingAttribute("no %s attribute named %s" % (owner, name))
        column = self._attrs[owner][name]
        value = _copy_value(column["values"][index])
        if column["kind"] == "vector":
            return tuple(value)
        return value

    def _set(self, owner, index, name, value):
        if owner == "point" and name == "P":
            self._positions[index] = [float(value[0]), float(value[1]), float(value[2])]
            return
        if name not in self._attrs[owner]:
            raise _MissingAttribute(
                "no %s attribute named %s; call geo.addAttrib() first" % (owner, name)
            )
        column = self._attrs[owner][name]
        if column["kind"] == "vector":
            values = [float(value[0]), float(value[1]), float(value[2])]
        elif column["kind"] == "array":
            values = list(value)
        elif column["kind"] == "int":
            values = int(value)
        else:
            values = float(value)
        column["values"][index] = values

    def _point_value(self, index, name):
        return self._get("point", index, name)

    def _set_point_value(self, index, name, value):
        self._set("point", index, name, value)

    def _prim_value(self, index, name):
        return self._get("prim", index, name)

    def _set_prim_value(self, index, name, value):
        self._set("prim", index, name, value)

    # ---- topology -----------------------------------------------------------

    def points(self):
        return tuple(Point(self, index) for index in range(len(self._positions)))

    def prims(self):
        return tuple(Prim(self, index) for index in range(len(self._indices) // 3))

    def createPoint(self):
        self._positions.append([0.0, 0.0, 0.0])
        for column in self._attrs["point"].values():
            column["values"].append(_copy_value(self._default(column["kind"])))
        return Point(self, len(self._positions) - 1)

    def addPoint(self, position):
        values = list(position)
        if len(values) != 3:
            raise OperationError("addPoint needs three numbers")
        self._positions.append([float(values[0]), float(values[1]), float(values[2])])
        for column in self._attrs["point"].values():
            column["values"].append(_copy_value(self._default(column["kind"])))
        return Point(self, len(self._positions) - 1)

    def numPoints(self):
        return len(self._positions)

    def numPrims(self):
        return len(self._indices) // 3

    def pointFloatAttribValues(self, name):
        if name == "P":
            return [float(coord) for position in self._positions for coord in position]
        if name not in self._attrs["point"]:
            raise OperationError('No point attribute named "%s"' % name)
        column = self._attrs["point"][name]
        if column["kind"] == "vector":
            return [float(item) for value in column["values"] for item in value]
        return [float(value) for value in column["values"]]

    def pointIntAttribValues(self, name):
        if name == "P":
            return [int(coord) for position in self._positions for coord in position]
        if name not in self._attrs["point"]:
            raise OperationError('No point attribute named "%s"' % name)
        column = self._attrs["point"][name]
        if column["kind"] == "vector":
            return [int(item) for value in column["values"] for item in value]
        return [int(value) for value in column["values"]]

    def _data(self):
        return {
            "positions": [list(position) for position in self._positions],
            "indices": list(self._indices),
            "attrs": {
                owner: {
                    name: {"kind": column["kind"], "values": [_copy_value(value) for value in column["values"]]}
                    for name, column in table.items()
                }
                for owner, table in self._attrs.items()
            },
        }

    def __getattr__(self, name):
        raise OperationError("hou.Geometry.%s is not implemented" % name)


class ParmTemplate:
    def __init__(self, name, kind):
        self._name = name
        self._kind = kind

    def name(self):
        return self._name

    def type(self):
        return _NodeType(self._kind)

    def __getattr__(self, name):
        raise OperationError("hou.ParmTemplate.%s is not implemented" % name)


class Parm:
    def __init__(self, path, name):
        self._path = path
        self._name = name

    def name(self):
        return self._name

    def path(self):
        return "%s/%s" % (self._path.rstrip("/"), self._name)

    def type(self):
        value = self.eval()
        if isinstance(value, (list, tuple)):
            return _NodeType("vector")
        if isinstance(value, bool):
            return _NodeType("toggle")
        if isinstance(value, int):
            return _NodeType("int")
        if isinstance(value, str):
            return _NodeType("string")
        return _NodeType("float")

    def eval(self):
        return _node_data(self._path)["params"].get(self._name)

    def evalAsFloat(self):
        value = self.eval()
        if isinstance(value, (list, tuple)):
            if not value:
                raise OperationError("parameter %s is empty" % self._name)
            return float(value[0])
        return float(value)

    def set(self, value):
        if isinstance(value, (list, tuple)):
            value = list(value)
        _node_data(self._path)["params"][self._name] = value
        _dirty.setdefault(self._path, {})[self._name] = _copy_value(value)

    def parmTemplate(self):
        value = self.eval()
        kind = "vector" if isinstance(value, (list, tuple)) else "float"
        return ParmTemplate(self._name, kind)

    def __getattr__(self, name):
        raise OperationError("hou.Parm.%s is not implemented" % name)


class ParmTuple:
    def __init__(self, path, name):
        self._path = path
        self._name = name

    def set(self, value):
        if isinstance(value, (list, tuple)):
            value = list(value)
        _node_data(self._path)["params"][self._name] = value
        _dirty.setdefault(self._path, {})[self._name] = _copy_value(value)

    def name(self):
        return self._name

    def type(self):
        value = self.eval()
        if isinstance(value, (list, tuple)):
            return _NodeType("vector")
        if isinstance(value, bool):
            return _NodeType("toggle")
        if isinstance(value, int):
            return _NodeType("int")
        if isinstance(value, str):
            return _NodeType("string")
        return _NodeType("float")

    def eval(self):
        return _node_data(self._path)["params"].get(self._name)

    def parm(self, index):
        return Parm(self._path, self._name)

    def parms(self):
        return (Parm(self._path, self._name),)

    def __getattr__(self, name):
        raise OperationError("hou.ParmTuple.%s is not implemented" % name)


class Node:
    def __init__(self, path):
        self._path = path

    def name(self):
        return _node_data(self._path)["name"]

    def path(self):
        return _node_data(self._path)["path"]

    def type(self):
        return _NodeType(_node_data(self._path).get("kind", "unknown"))

    def nodeType(self):
        return self.type()

    def geometry(self):
        if self._path != _pwd:
            raise OperationError(
                "geometry() is only available on the node that is cooking (%s)" % _pwd
            )
        return _geometry

    def parm(self, name):
        data = _node_data(self._path)
        if name not in data["params"]:
            raise OperationError('No parameter named "%s" on %s' % (name, self._path))
        return Parm(self._path, name)

    def parmTuple(self, name):
        data = _node_data(self._path)
        if name not in data["params"]:
            raise OperationError('No parameter tuple named "%s" on %s' % (name, self._path))
        return ParmTuple(self._path, name)

    def inputs(self):
        return tuple(Node(path) for path in _node_data(self._path).get("inputs", []))

    def outputs(self):
        return tuple(Node(path) for path in _node_data(self._path).get("outputs", []))

    def cook(self, force=False):
        _node_data(self._path)
        return None

    def setDisplayFlag(self, value):
        _node_data(self._path)["displayFlag"] = bool(value)
        return None

    def errors(self):
        return tuple(_node_data(self._path).get("errors", []))

    def warnings(self):
        return tuple()

    def parent(self):
        path = self._path.rstrip("/")
        if "/" not in path[1:]:
            return Node("/")
        return Node(path.rsplit("/", 1)[0])

    def children(self):
        prefix = self._path.rstrip("/") + "/"
        return tuple(
            Node(path)
            for path in _nodes
            if path.startswith(prefix) and "/" not in path[len(prefix):]
        )

    def __getattr__(self, name):
        raise OperationError("hou.Node.%s is not implemented" % name)


class Playbar:
    def frame(self):
        return _frame

    def setFrame(self, frame):
        global _frame, _frame_dirty
        _frame = float(frame)
        _frame_dirty = True

    def fps(self):
        return 24.0

    def time(self):
        return _frame / 24.0

    def playbackRange(self):
        return (float(_start), float(_end))

    def __getattr__(self, name):
        raise OperationError("hou.Playbar.%s is not implemented" % name)


playbar = Playbar()


_nodes = {}
_pwd = "/obj/python1"
_geometry = None
_frame = 1.0
_start = 1.0
_end = 120.0
_spare = {}
_dirty = {}
_frame_dirty = False
_script_namespaces = {}


def _node_data(path):
    if path not in _nodes:
        raise OperationError('No node found at path "%s"' % path)
    return _nodes[path]


def node(path):
    if not isinstance(path, str):
        raise OperationError("hou.node needs a node path string")
    if path == "":
        raise OperationError("hou.node needs a node path")
    if not path.startswith("/"):
        base = _pwd.rsplit("/", 1)[0]
        path = base + "/" + path
    path = "/" + "/".join(part for part in path.split("/") if part)
    if path == "":
        path = "/"
    if path not in _nodes:
        raise OperationError('No node found at path "%s"' % path)
    return Node(path)


def pwd():
    return Node(_pwd)


def parent():
    return pwd().parent()


def root():
    return Node("/")


def frame():
    return _frame


def time():
    return _frame / 24.0


def setFrame(frame):
    global _frame, _frame_dirty
    _frame = float(frame)
    _frame_dirty = True


def appendSessionModule():
    return None


def error(message):
    raise OperationError(str(message))


def parm(path):
    if not isinstance(path, str):
        raise OperationError("hou.parm needs a parameter path string")
    if "/" not in path.strip("/"):
        raise OperationError("hou.parm needs a full parameter path")
    parent, name = path.rstrip("/").rsplit("/", 1)
    if not parent:
        parent = "/"
    return Node(parent).parm(name)


def parmTuple(path):
    if not isinstance(path, str):
        raise OperationError("hou.parmTuple needs a parameter path string")
    if "/" not in path.strip("/"):
        raise OperationError("hou.parmTuple needs a full parameter path")
    parent, name = path.rstrip("/").rsplit("/", 1)
    if not parent:
        parent = "/"
    return Node(parent).parmTuple(name)


def _begin(state):
    global _nodes, _pwd, _geometry, _frame, _start, _end, _dirty, _frame_dirty
    _nodes = state.get("nodes", {})
    _pwd = state.get("pwd", "/obj/python1")
    _geometry = Geometry(state.get("geometry", {}))
    _frame = float(state.get("frame", 1.0))
    _start = float(state.get("start", 1.0))
    _end = float(state.get("end", 120.0))
    _dirty = {}
    _frame_dirty = False


def _take_changes():
    global _dirty, _frame_dirty
    changes = {
        "params": {path: dict(params) for path, params in _dirty.items()}
    }
    if _frame_dirty:
        changes["frame"] = float(_frame)
    _dirty = {}
    _frame_dirty = False
    return changes


def _finish():
    return _geometry._data()


def _run_sop(script, state):
    _begin(state)
    namespace = {"hou": sys.modules[__name__], "__name__": "__main__"}
    try:
        exec(compile(script, "<Python SOP>", "exec"), namespace)
        return ("ok", _finish())
    except Exception:
        return ("error", traceback.format_exc())
    finally:
        global _geometry
        _geometry = None


def _run_script(script, filename, state, key=None):
    """Run pythonrc, ready, uiready or a hython script in the shared HOM."""
    global _geometry
    _begin(state)
    if key is None:
        namespace = {
            "hou": sys.modules[__name__],
            "__name__": "__main__",
            "__file__": filename,
        }
    else:
        namespace = _script_namespaces.setdefault(
            key,
            {"hou": sys.modules[__name__], "__name__": "__main__"},
        )
        namespace["__file__"] = filename
    status = "ok"
    payload = ""
    try:
        exec(compile(script, filename, "exec"), namespace)
    except SystemExit as exc:
        if exc.code not in (None, 0):
            status = "error"
            payload = "SystemExit: %r" % (exc.code,)
    except BaseException:
        status = "error"
        payload = traceback.format_exc()
    try:
        sys.stdout.flush()
        sys.stderr.flush()
    except Exception:
        pass
    changes = _take_changes()
    _geometry = None
    return (status, payload, changes)


def _eval_expression(source, frame_value, spare):
    global _frame, _spare
    _frame = float(frame_value)
    _spare = dict(spare)
    text = source.replace("$F", str(_frame)).replace("$T", str(_frame / 24.0))

    def ch(name, default=0.0):
        return float(_spare.get(name, default))

    def chs(name, default=""):
        return str(_spare.get(name, default))

    namespace = {
        "hou": sys.modules[__name__],
        "ch": ch,
        "chs": chs,
        "math": math,
        "__builtins__": builtins,
    }
    return eval(compile(text, "<parameter expression>", "eval"), namespace)


def __getattr__(name):
    raise OperationError("hou.%s is not implemented in Stream" % name)
