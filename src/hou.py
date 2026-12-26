"""A small Houdini Object Model for Stream's Python SOP.

The module is executed inside the embedded CPython interpreter. Rust sets the
current node, a node snapshot and the input geometry for each script. Anything
outside this file is not implemented, and asking for it raises an error that
names the missing call.
"""

import builtins
import codeop
import json
import math
import os
import sys
import traceback


class OperationError(Exception):
    """A HOM call failed the way Houdini would report it."""


class _MissingAttribute(OperationError):
    pass


class Vector2:
    __slots__ = ("x", "y")

    def __init__(self, x=0.0, y=0.0):
        if isinstance(x, (Vector2, Vector3, tuple, list)):
            values = list(x)
            if len(values) < 2:
                raise OperationError("Vector2 needs two numbers")
            x, y = values[0], values[1]
        self.x = float(x)
        self.y = float(y)

    def __len__(self):
        return 2

    def __iter__(self):
        return iter((self.x, self.y))

    def __getitem__(self, index):
        return (self.x, self.y)[index]

    def __add__(self, other):
        other = Vector2(other) if isinstance(other, (tuple, list, Vector2)) else other
        return Vector2(self.x + other.x, self.y + other.y)

    def __sub__(self, other):
        other = Vector2(other) if isinstance(other, (tuple, list, Vector2)) else other
        return Vector2(self.x - other.x, self.y - other.y)

    def __mul__(self, other):
        if isinstance(other, (Vector2, tuple, list)):
            other = Vector2(other)
            return Vector2(self.x * other.x, self.y * other.y)
        return Vector2(self.x * other, self.y * other)

    def __rmul__(self, other):
        return self * other

    def __truediv__(self, other):
        return Vector2(self.x / other, self.y / other)

    def __neg__(self):
        return Vector2(-self.x, -self.y)

    def dot(self, other):
        other = Vector2(other)
        return self.x * other.x + self.y * other.y

    def length(self):
        return math.sqrt(self.x * self.x + self.y * self.y)

    def normalized(self):
        length = self.length()
        if length == 0.0:
            return Vector2(0.0, 0.0)
        return Vector2(self.x / length, self.y / length)

    def __eq__(self, other):
        if isinstance(other, Vector2):
            return self.x == other.x and self.y == other.y
        if isinstance(other, (tuple, list)):
            return len(other) == 2 and all(self[i] == other[i] for i in range(2))
        return False

    def __repr__(self):
        return "Vector2(%r, %r)" % (self.x, self.y)


class Vector3:
    __slots__ = ("x", "y", "z")

    def __init__(self, x=0.0, y=0.0, z=0.0):
        if isinstance(x, (Vector2, Vector3, tuple, list)):
            values = list(x)
            if len(values) < 3:
                if len(values) == 2:
                    values.append(0.0)
                else:
                    raise OperationError("Vector3 needs three numbers")
            x, y, z = values[0], values[1], values[2]
        self.x = float(x)
        self.y = float(y)
        self.z = float(z)

    def __len__(self):
        return 3

    def __iter__(self):
        return iter((self.x, self.y, self.z))

    def __getitem__(self, index):
        return (self.x, self.y, self.z)[index]

    def __add__(self, other):
        other = Vector3(other) if isinstance(other, (tuple, list, Vector3, Vector2)) else other
        return Vector3(self.x + other.x, self.y + other.y, self.z + other.z)

    def __sub__(self, other):
        other = Vector3(other) if isinstance(other, (tuple, list, Vector3, Vector2)) else other
        return Vector3(self.x - other.x, self.y - other.y, self.z - other.z)

    def __mul__(self, other):
        if isinstance(other, (Vector3, tuple, list)):
            other = Vector3(other)
            return Vector3(self.x * other.x, self.y * other.y, self.z * other.z)
        return Vector3(self.x * other, self.y * other, self.z * other)

    def __rmul__(self, other):
        return self * other

    def __truediv__(self, other):
        return Vector3(self.x / other, self.y / other, self.z / other)

    def __neg__(self):
        return Vector3(-self.x, -self.y, -self.z)

    def dot(self, other):
        other = Vector3(other)
        return self.x * other.x + self.y * other.y + self.z * other.z

    def cross(self, other):
        other = Vector3(other)
        return Vector3(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )

    def length(self):
        return math.sqrt(self.x * self.x + self.y * self.y + self.z * self.z)

    def normalized(self):
        length = self.length()
        if length == 0.0:
            return Vector3(0.0, 0.0, 0.0)
        return Vector3(self.x / length, self.y / length, self.z / length)

    def __eq__(self, other):
        if isinstance(other, Vector3):
            return self.x == other.x and self.y == other.y and self.z == other.z
        if isinstance(other, (tuple, list)):
            return len(other) == 3 and all(self[i] == other[i] for i in range(3))
        return False

    def __repr__(self):
        return "Vector3(%r, %r, %r)" % (self.x, self.y, self.z)


class Matrix4:
    """A 4x4 row-major matrix that transforms row vectors, like Houdini."""

    __slots__ = ("_m",)

    def __init__(self, values=None):
        if values is None:
            self._m = [
                1.0, 0.0, 0.0, 0.0,
                0.0, 1.0, 0.0, 0.0,
                0.0, 0.0, 1.0, 0.0,
                0.0, 0.0, 0.0, 1.0,
            ]
        elif isinstance(values, Matrix4):
            self._m = list(values._m)
        elif isinstance(values, (tuple, list)) and len(values) == 4 and all(
            isinstance(row, (tuple, list)) for row in values
        ):
            self._m = [float(item) for row in values for item in row]
        else:
            flat = list(values)
            if len(flat) != 16:
                raise OperationError("Matrix4 needs 16 numbers or four rows of four")
            self._m = [float(item) for item in flat]
        if len(self._m) != 16:
            raise OperationError("Matrix4 needs 16 numbers or four rows of four")

    def identity(self=None):
        return Matrix4()

    @staticmethod
    def translation(vector):
        v = Vector3(vector)
        return Matrix4((
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            v.x, v.y, v.z, 1.0,
        ))

    def at(self, row, column):
        return self._m[row * 4 + column]

    def setAt(self, row, column, value):
        self._m[row * 4 + column] = float(value)

    def asTuple(self):
        return tuple(self._m)

    def multiply(self, other):
        return self * other

    def __mul__(self, other):
        if isinstance(other, Matrix4):
            a, b = self._m, other._m
            result = [0.0] * 16
            for row in range(4):
                for column in range(4):
                    result[row * 4 + column] = sum(
                        a[row * 4 + k] * b[k * 4 + column] for k in range(4)
                    )
            return Matrix4(result)
        if isinstance(other, (Vector3, Vector2, tuple, list)):
            return self.transform(Vector3(other))
        raise OperationError("Matrix4 multiplies a Matrix4 or a Vector3")

    def transform(self, vector):
        v = Vector3(vector)
        m = self._m
        x = v.x * m[0] + v.y * m[4] + v.z * m[8] + m[12]
        y = v.x * m[1] + v.y * m[5] + v.z * m[9] + m[13]
        z = v.x * m[2] + v.y * m[6] + v.z * m[10] + m[14]
        w = v.x * m[3] + v.y * m[7] + v.z * m[11] + m[15]
        if w != 0.0 and w != 1.0:
            x, y, z = x / w, y / w, z / w
        return Vector3(x, y, z)

    def __eq__(self, other):
        if isinstance(other, Matrix4):
            return self._m == other._m
        if isinstance(other, (tuple, list)):
            return self.asTuple() == tuple(other)
        return False

    def __repr__(self):
        return "Matrix4(%r)" % (self.asTuple(),)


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
        if kind in (
            "Geo",
            "Xform",
            "Merge Object",
            "Instance Object",
            "Null Object",
            "Cam",
            "Light Object",
        ):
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
    if isinstance(default, (Vector2, Vector3)):
        return "vector"
    if isinstance(default, tuple) or isinstance(default, list):
        if len(default) == 3 and all(isinstance(item, (int, float)) for item in default):
            return "vector"
        return "array"
    if isinstance(default, int) and not isinstance(default, bool):
        return "int"
    return "float"


def _copy_value(value):
    if isinstance(value, Vector3):
        return [value.x, value.y, value.z]
    if isinstance(value, Vector2):
        return [value.x, value.y, 0.0]
    if isinstance(value, (list, tuple)):
        return [_copy_value(item) for item in value]
    return value


def _vector3(value):
    if isinstance(value, Vector2):
        return [float(value.x), float(value.y), 0.0]
    if isinstance(value, Vector3):
        return [value.x, value.y, value.z]
    values = list(value)
    if len(values) != 3:
        raise OperationError("expected three numbers")
    return [float(values[0]), float(values[1]), float(values[2])]


def _param_value(value):
    if isinstance(value, Vector2):
        return [value.x, value.y]
    if isinstance(value, Vector3):
        return [value.x, value.y, value.z]
    if isinstance(value, Matrix4):
        return list(value.asTuple())
    if isinstance(value, (list, tuple)):
        return list(value)
    return value


def _wrap_value(value):
    if isinstance(value, (list, tuple)):
        if len(value) == 3 and all(isinstance(item, (int, float)) for item in value):
            return Vector3(value)
        if len(value) == 2 and all(isinstance(item, (int, float)) for item in value):
            return Vector2(value)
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
        return Vector3(self._geo._positions[self._index])

    def setPosition(self, position):
        self._geo._positions[self._index] = _vector3(position)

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
        return Vector3([total[axis] / len(points) for axis in range(3)])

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
            return Vector3(self._positions[index])
        if name not in self._attrs[owner]:
            raise _MissingAttribute("no %s attribute named %s" % (owner, name))
        column = self._attrs[owner][name]
        value = _copy_value(column["values"][index])
        if column["kind"] == "vector":
            return Vector3(value)
        return value

    def _set(self, owner, index, name, value):
        if owner == "point" and name == "P":
            self._positions[index] = _vector3(value)
            return
        if name not in self._attrs[owner]:
            raise _MissingAttribute(
                "no %s attribute named %s; call geo.addAttrib() first" % (owner, name)
            )
        column = self._attrs[owner][name]
        if column["kind"] == "vector":
            values = _vector3(value)
        elif column["kind"] == "array":
            values = [_copy_value(item) for item in value]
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
        self._positions.append(_vector3(position))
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
        return _wrap_value(_node_data(self._path)["params"].get(self._name))

    def evalAsFloat(self):
        value = self.eval()
        if isinstance(value, (list, tuple)):
            if not value:
                raise OperationError("parameter %s is empty" % self._name)
            return float(value[0])
        return float(value)

    def set(self, value):
        value = _param_value(value)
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
        value = _param_value(value)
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
        return _wrap_value(_node_data(self._path)["params"].get(self._name))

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
        data = _node_data(self._path)
        slots = data.get("slots")
        if slots is not None:
            return tuple(Node(path) for path in slots if path is not None)
        return tuple(Node(path) for path in data.get("inputs", []))

    def outputs(self):
        return tuple(Node(path) for path in _node_data(self._path).get("outputs", []))

    def input(self, index):
        data = _node_data(self._path)
        slots = data.get("slots", [])
        if index < 0 or index >= len(slots):
            return None
        path = slots[index]
        return None if path is None else Node(path)

    def setInput(self, index, node):
        index = int(index)
        data = _node_data(self._path)
        slots = data.get("slots")
        if slots is None:
            slots = []
            data["slots"] = slots
        if index < 0 or index >= len(slots):
            raise OperationError(
                "%s has no input %d; it accepts %d"
                % (self._path, index, len(slots))
            )
        if node is None:
            source = None
        else:
            if not isinstance(node, Node):
                raise OperationError("setInput needs a Node or None")
            source = node.path()
            if _parent_path(source) != _parent_path(self._path):
                raise OperationError("cannot wire nodes in different networks")
            if source == self._path:
                raise OperationError("cannot connect a node to itself")
        slots[index] = source
        data["inputs"] = [path for path in slots if path is not None]
        _ops.append({"op": "set_input", "dest": self._path, "index": index, "source": source})
        _refresh_outputs()
        return None

    def createNode(self, nodeType, name=None):
        parent = self._path
        parent_data = _node_data(parent) if parent in _nodes else None
        if parent == "/":
            raise OperationError("createNode needs /obj or a subnetwork node as its parent")
        if parent != "/obj":
            if parent_data is None:
                raise OperationError('No node found at path "%s"' % parent)
            if not parent_data.get("hasChildren", False) and parent_data.get("kind") not in (
                "Geo",
                "Subnet",
                "For-Each",
                "DOP Network",
                "POP Network",
                "FEM Network",
                "VOP Network",
                "CHOP Network",
                "LOP Network",
                "COP Network",
                "Material Network",
                "TOP Network",
            ):
                raise OperationError("%s cannot contain child nodes" % parent)
        type_name = nodeType.name() if isinstance(nodeType, _NodeType) else str(nodeType)
        if parent != "/obj" and type_name.strip().lower() == "xform":
            type_name = "Transform"
        try:
            defaults = _hom_defaults(type_name)
        except Exception as error:
            raise OperationError(str(error))
        if name is None or str(name) == "":
            base = defaults["kind"]
            title = base
            suffix = 1
            while (parent.rstrip("/") + "/" + title) in _nodes:
                title = "%s%d" % (base, suffix)
                suffix += 1
        else:
            title = str(name)
            if "/" in title:
                raise OperationError("node names cannot contain a slash")
            if (parent.rstrip("/") + "/" + title) in _nodes:
                raise OperationError(
                    'A node named "%s" already exists in %s' % (title, parent)
                )
        path = parent.rstrip("/") + "/" + title
        siblings = [
            p for p in _nodes if _parent_path(p) == parent and p not in ("/", "/obj")
        ]
        index = len(siblings)
        position = [
            float((index % 3) * 230.0),
            float((index // 3) * 110.0),
        ]
        params = {key: _copy_value(value) for key, value in defaults["params"].items()}
        _nodes[path] = {
            "name": title,
            "path": path,
            "kind": defaults["kind"],
            "type": defaults["type"],
            "params": params,
            "inputs": [],
            "slots": [None] * int(defaults["max_inputs"]),
            "outputs": [],
            "displayFlag": False,
            "hasChildren": parent_data is not None and parent_data.get("hasChildren", False),
            "errors": [],
        }
        # A node that can hold a network (Geo, Subnet, For-Each…) is a parent.
        if defaults["type"] in (
            "Geo",
            "Subnet",
            "For-Each",
            "DOP Network",
            "POP Network",
            "FEM Network",
            "VOP Network",
            "CHOP Network",
            "LOP Network",
            "COP Network",
            "Material Network",
            "TOP Network",
        ):
            _nodes[path]["hasChildren"] = True
        _ops.append(
            {
                "op": "create",
                "parent": parent,
                "type": defaults["type"],
                "name": title,
                "pos": position,
            }
        )
        _refresh_outputs()
        return Node(path)

    def destroy(self):
        data = _node_data(self._path)
        path = data["path"]
        prefix = path + "/"
        for other in [p for p in list(_nodes) if p == path or p.startswith(prefix)]:
            del _nodes[other]
            _dirty.pop(other, None)
        for other, record in _nodes.items():
            slots = record.get("slots", [])
            for index, source in enumerate(slots):
                if source == path or (source is not None and source.startswith(prefix)):
                    slots[index] = None
            record["inputs"] = [source for source in slots if source is not None]
        _ops.append({"op": "destroy", "path": path})
        _refresh_outputs()
        return None

    def moveTo(self, parent, name=None):
        if not isinstance(parent, Node):
            raise OperationError("moveTo needs a parent Node")
        target_parent = parent.path()
        if target_parent != "/obj" and target_parent not in _nodes:
            raise OperationError('No node found at path "%s"' % target_parent)
        old_path = self._path
        new_name = self.name() if name is None else str(name)
        if not new_name or "/" in new_name:
            raise OperationError("moveTo needs a valid node name")
        new_path = target_parent.rstrip("/") + "/" + new_name
        if new_path == old_path:
            return None
        if new_path in _nodes:
            raise OperationError('A node already exists at "%s"' % new_path)
        prefix = old_path + "/"
        moved = [
            (path, path[len(old_path):])
            for path in list(_nodes)
            if path == old_path or path.startswith(prefix)
        ]
        moved.sort(key=lambda item: len(item[0]))
        for old, suffix in moved:
            record = _nodes.pop(old)
            record["path"] = new_path + suffix
            record["name"] = new_name if old == old_path else record.get("name")
            _nodes[new_path + suffix] = record
        for other, suffix in moved:
            replacement = new_path + suffix
            for record in _nodes.values():
                slots = record.get("slots", [])
                for index, source in enumerate(slots):
                    if source == other:
                        slots[index] = replacement
                record["inputs"] = [source for source in slots if source is not None]
        if old_path in _dirty:
            _dirty[new_path] = _dirty.pop(old_path)
        _ops.append(
            {"op": "move", "path": old_path, "parent": target_parent, "name": new_name}
        )
        self._path = new_path
        _refresh_outputs()
        return None

    def cook(self, force=False):
        _node_data(self._path)
        return None

    def setDisplayFlag(self, value):
        value = bool(value)
        parent = _parent_path(self._path)
        if value:
            for path, record in _nodes.items():
                if _parent_path(path) == parent:
                    record["displayFlag"] = False
        _node_data(self._path)["displayFlag"] = value
        _ops.append({"op": "display", "path": self._path, "value": value})
        return None

    def isDisplayFlagSet(self):
        return bool(_node_data(self._path).get("displayFlag", False))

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
        result = []
        for path in _nodes:
            if path == self._path or path == "/":
                continue
            if path.startswith(prefix) and "/" not in path[len(prefix):]:
                record = _nodes[path]
                if record.get("kind") != "Subnet Input":
                    result.append(Node(path))
        return tuple(result)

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
_ops = []
_history = []
_repl_namespace = None


def _parent_path(path):
    path = path.rstrip("/")
    if "/" not in path[1:]:
        return "/"
    return path.rsplit("/", 1)[0]


def _refresh_outputs():
    for record in _nodes.values():
        record["outputs"] = []
    for path, record in _nodes.items():
        for source in record.get("slots", []):
            if source is not None and source in _nodes and path not in _nodes[source]["outputs"]:
                _nodes[source]["outputs"].append(path)


def _pending_payload():
    changes = {
        "params": {path: dict(params) for path, params in _dirty.items()},
        "ops": list(_ops),
    }
    if _frame_dirty:
        changes["frame"] = float(_frame)
    return changes


def _clear_pending():
    global _dirty, _frame_dirty, _ops
    _dirty = {}
    _frame_dirty = False
    _ops = []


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
    global _nodes, _pwd, _geometry, _frame, _start, _end, _dirty, _frame_dirty, _ops
    _nodes = state.get("nodes", {})
    _pwd = state.get("pwd", "/obj/python1")
    _geometry = Geometry(state.get("geometry", {}))
    _frame = float(state.get("frame", 1.0))
    _start = float(state.get("start", 1.0))
    _end = float(state.get("end", 120.0))
    _dirty = {}
    _frame_dirty = False
    _ops = []
    for record in _nodes.values():
        if "slots" not in record:
            record["slots"] = [None] * len(record.get("inputs", []))
            for index, source in enumerate(record.get("inputs", [])):
                record["slots"][index] = source
    _refresh_outputs()


def _take_changes():
    changes = _pending_payload()
    _clear_pending()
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


class _HipFile:
    def save(self, file_name, save_frames=False):
        payload = _pending_payload()
        try:
            _hom_flush(payload, os.fspath(file_name))
        except Exception as error:
            raise OperationError(str(error))
        _clear_pending()
        return None

    def load(self, file_name, *args, **kwargs):
        _clear_pending()
        try:
            state = _hom_load_scene(os.fspath(file_name))
        except Exception as error:
            raise OperationError(str(error))
        _begin(state)
        return None

    def name(self):
        return ""

    def __getattr__(self, name):
        raise OperationError("hou.hipFile.%s is not implemented" % name)


hipFile = _HipFile()


def _repl_begin(state):
    global _repl_namespace, _history
    _begin(state)
    _repl_namespace = {
        "hou": sys.modules[__name__],
        "__name__": "__main__",
    }
    _history = []


def _repl_incomplete(source):
    try:
        code = codeop.compile_command(source, "<stdin>", "single")
    except (SyntaxError, OverflowError, ValueError):
        return False
    return code is None


def _repl_line(source):
    global _repl_namespace
    if _repl_namespace is None:
        _repl_namespace = {
            "hou": sys.modules[__name__],
            "__name__": "__main__",
        }
    _history.append(source.rstrip("\n"))
    status = "ok"
    payload = ""
    try:
        code = compile(source, "<stdin>", "single")
        exec(code, _repl_namespace)
    except BaseException:
        status = "error"
        payload = traceback.format_exc()
        traceback.print_exc()
    try:
        sys.stdout.flush()
        sys.stderr.flush()
    except Exception:
        pass
    changes = _take_changes()
    return (status, payload, changes)


def replHistory():
    return tuple(_history)


def history():
    return replHistory()


def __getattr__(name):
    if name.startswith("__") and name.endswith("__"):
        raise AttributeError(name)
    raise OperationError("hou.%s is not implemented in Stream" % name)
