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
import re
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
    if isinstance(default, dict):
        return "dict"
    if isinstance(default, str):
        return "string"
    if isinstance(default, tuple) or isinstance(default, list):
        if default and all(isinstance(item, str) for item in default):
            return "string_array"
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
    if isinstance(value, dict):
        return {str(key): _copy_value(item) for key, item in value.items()}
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


class Vertex:
    __slots__ = ("_geo", "_index")

    def __init__(self, geometry, index):
        self._geo = geometry
        self._index = index

    def number(self):
        return self._index

    def linearNumber(self):
        return self._index

    def _prim_number(self):
        return self._geo._vertex_prim(self._index)

    def _point_number(self):
        return self._geo._vertex_point(self._index)

    def prim(self):
        return Prim(self._geo, self._geo._vertex_prim(self._index))

    def point(self):
        return Point(self._geo, self._geo._vertex_point(self._index))

    def position(self):
        return self.point().position()

    def setPosition(self, position):
        self.point().setPosition(position)

    def attribValue(self, name):
        return self._geo._vertex_value(self._index, name)

    def setAttribValue(self, name, value):
        self._geo._set_vertex_value(self._index, name, value)

    def geometry(self):
        return self._geo

    def __getattr__(self, name):
        raise OperationError("hou.Vertex.%s is not implemented" % name)


class Prim:
    __slots__ = ("_geo", "_index")

    def __init__(self, geometry, index):
        self._geo = geometry
        self._index = index

    def number(self):
        return self._index

    def _point_numbers(self):
        return self._geo._prims[self._index]["points"]

    def points(self):
        return tuple(Point(self._geo, index) for index in self._point_numbers())

    def vertices(self):
        base = self._geo._vertex_base(self._index)
        return tuple(
            Vertex(self._geo, base + offset)
            for offset in range(len(self._point_numbers()))
        )

    def numVertices(self):
        return len(self._point_numbers())

    def isPolygon(self):
        return self._geo._prims[self._index]["kind"] in ("polygon", "poly")

    def isPolyline(self):
        return self._geo._prims[self._index]["kind"] == "polyline"

    def addVertex(self, point):
        index = self._geo._point_index(point)
        self._geo._prims[self._index]["points"].append(index)
        self._geo._sync_vertex_attrs()
        return None

    def setVertex(self, vertex, point):
        vertex = int(vertex)
        index = self._geo._point_index(point)
        points = self._geo._prims[self._index]["points"]
        if vertex < 0 or vertex > len(points):
            raise OperationError(
                "primitive %d has no vertex %d" % (self._index, vertex)
            )
        if vertex == len(points):
            points.append(index)
        else:
            points[vertex] = index
        self._geo._sync_vertex_attrs()
        return None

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
        self._prims = []
        if "prims" in data:
            for record in data.get("prims", []):
                prim = {
                    "kind": str(record.get("kind", "polygon")),
                    "points": [int(index) for index in record.get("points", [])],
                }
                triangles = record.get("triangles", [])
                if triangles:
                    prim["triangles"] = [
                        [int(index) for index in triangle] for triangle in triangles
                    ]
                self._prims.append(prim)
        else:
            indices = list(data.get("indices", []))
            for base in range(0, len(indices) - 2, 3):
                self._prims.append(
                    {
                        "kind": "polygon",
                        "points": [int(indices[base]), int(indices[base + 1]), int(indices[base + 2])],
                    }
                )
        self._attrs = {"point": {}, "prim": {}, "vertex": {}, "detail": {}}
        for owner, table in data.get("attrs", {}).items():
            for name, column in table.items():
                self._attrs[owner][name] = {
                    "kind": column["kind"],
                    "values": [_copy_value(value) for value in column["values"]],
                }
        self._groups = {"point": {}, "prim": {}, "vertex": {}, "edge": {}}
        for owner, table in data.get("groups", {}).items():
            if owner in self._groups:
                for name, members in table.items():
                    self._groups[owner][str(name)] = _copy_value(members)
        self._volumes = [_copy_value(record) for record in data.get("volumes", [])]

    # ---- attributes ---------------------------------------------------------

    def _count(self, owner):
        if owner == "point":
            return len(self._positions)
        if owner == "prim":
            return len(self._prims)
        if owner == "vertex":
            return sum(len(prim["points"]) for prim in self._prims)
        return 1

    def _default(self, kind):
        if kind == "vector":
            return [0.0, 0.0, 0.0]
        if kind in ("array", "string_array"):
            return []
        if kind == "dict":
            return {}
        if kind == "string":
            return ""
        if kind == "int":
            return 0
        return 0.0

    def _sync_prim_attrs(self):
        count = len(self._prims)
        for column in self._attrs["prim"].values():
            values = column["values"]
            while len(values) < count:
                values.append(self._default(column["kind"]))
            del values[count:]

    def _sync_vertex_attrs(self):
        count = self._count("vertex")
        for column in self._attrs["vertex"].values():
            values = column["values"]
            while len(values) < count:
                values.append(self._default(column["kind"]))
            del values[count:]

    def _sync_point_attrs(self):
        count = len(self._positions)
        for column in self._attrs["point"].values():
            values = column["values"]
            while len(values) < count:
                values.append(self._default(column["kind"]))
            del values[count:]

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
            for name, special in (("Cd", "vector"), ("N", "vector"), ("pscale", "float")):
                if name not in self._attrs[owner]:
                    result.append(Attrib(name, special, 3 if special == "vector" else 1))
        for name, column in self._attrs[owner].items():
            kind = column["kind"]
            size = 3 if kind == "vector" else 1
            result.append(Attrib(name, kind, size))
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
        kind = column["kind"]
        if kind == "vector":
            values = _vector3(value)
        elif kind in ("array", "string_array"):
            values = [_copy_value(item) for item in value]
        elif kind == "dict":
            if not isinstance(value, dict):
                raise OperationError("dict attribute needs a dict value")
            values = _copy_value(value)
        elif kind == "string":
            values = str(value)
        elif kind == "int":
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

    def _vertex_value(self, index, name):
        return self._get("vertex", index, name)

    def _set_vertex_value(self, index, name, value):
        self._set("vertex", index, name, value)

    # ---- topology -----------------------------------------------------------

    def _vertex_base(self, prim_index):
        return sum(len(self._prims[index]["points"]) for index in range(prim_index))

    def _vertex_prim(self, vertex_index):
        base = 0
        for prim_index, prim in enumerate(self._prims):
            count = len(prim["points"])
            if vertex_index < base + count:
                return prim_index
            base += count
        raise OperationError("no vertex %d" % vertex_index)

    def _vertex_point(self, vertex_index):
        base = 0
        for prim in self._prims:
            count = len(prim["points"])
            if vertex_index < base + count:
                return prim["points"][vertex_index - base]
            base += count
        raise OperationError("no vertex %d" % vertex_index)

    def _point_index(self, point):
        if isinstance(point, Point):
            index = point.number()
        elif isinstance(point, int) and not isinstance(point, bool):
            index = point
        else:
            raise OperationError("expected a Point or a point number")
        if index < 0 or index >= len(self._positions):
            raise OperationError("no point %d" % index)
        return index

    def points(self):
        return tuple(Point(self, index) for index in range(len(self._positions)))

    def prims(self):
        return tuple(Prim(self, index) for index in range(len(self._prims)))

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

    def createPoints(self, points):
        return tuple(self.addPoint(position) for position in points)

    def _new_prim(self, kind, points=None):
        prim = {"kind": kind, "points": []}
        self._prims.append(prim)
        self._sync_prim_attrs()
        result = Prim(self, len(self._prims) - 1)
        if points is not None:
            for point in points:
                prim["points"].append(self._point_index(point))
            self._sync_vertex_attrs()
        return result

    def _ensure_point_attr(self, name, kind="vector"):
        if name not in self._attrs["point"]:
            default = [0.0, 0.0, 0.0] if kind == "vector" else 0.0 if kind == "float" else 0
            self._attrs["point"][name] = {
                "kind": kind,
                "values": [_copy_value(default) for _ in self._positions],
            }
        column = self._attrs["point"][name]
        if column["kind"] == "vector":
            default = [0.0, 0.0, 0.0]
        elif column["kind"] == "float":
            default = 0.0
        else:
            default = 0
        while len(column["values"]) < len(self._positions):
            column["values"].append(_copy_value(default))
        del column["values"][len(self._positions):]
        return column

    def _set_shape_point_attrs(self, indices, normals, ngs=None, ups=None):
        if not indices:
            return
        for name in ("N", "Ng", "up"):
            self._ensure_point_attr(name, "vector")
        ngs = ngs if ngs is not None else normals
        if ups is None:
            ups = []
            for normal in normals:
                up = [0.0, 1.0, 0.0]
                dot = normal[0] * up[0] + normal[1] * up[1] + normal[2] * up[2]
                if abs(dot) > 0.95:
                    up = [0.0, 0.0, 1.0]
                    dot = normal[2]
                length = math.sqrt(sum(value * value for value in normal)) or 1.0
                unit = [value / length for value in normal]
                orth = [up[axis] - unit[axis] * dot for axis in range(3)]
                size = math.sqrt(sum(value * value for value in orth)) or 1.0
                ups.append([value / size for value in orth])
        for slot, point in enumerate(indices):
            if point < 0 or point >= len(self._positions):
                continue
            self._attrs["point"]["N"]["values"][point] = _copy_value(normals[slot])
            self._attrs["point"]["Ng"]["values"][point] = _copy_value(ngs[slot])
            self._attrs["point"]["up"]["values"][point] = _copy_value(ups[slot])

    @staticmethod
    def _normal_of(a, b, c):
        ux, uy, uz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
        vx, vy, vz = c[0] - a[0], c[1] - a[1], c[2] - a[2]
        n = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx]
        length = math.sqrt(sum(value * value for value in n))
        if length <= 1e-12:
            return [0.0, 1.0, 0.0]
        return [value / length for value in n]

    @staticmethod
    def _newell_normal(positions):
        nx = ny = nz = 0.0
        count = len(positions)
        if count < 3:
            return [0.0, 1.0, 0.0]
        for index in range(count):
            a = positions[index]
            b = positions[(index + 1) % count]
            nx += (a[1] - b[1]) * (a[2] + b[2])
            ny += (a[2] - b[2]) * (a[0] + b[0])
            nz += (a[0] - b[0]) * (a[1] + b[1])
        length = math.sqrt(nx * nx + ny * ny + nz * nz)
        if length <= 1e-12:
            return [0.0, 1.0, 0.0]
        return [nx / length, ny / length, nz / length]

    def _input_point_numbers(self, points):
        numbers = []
        for item in points or []:
            if isinstance(item, Point):
                numbers.append(item.number())
            elif isinstance(item, int) and not isinstance(item, bool):
                numbers.append(self._point_index(item))
            else:
                numbers.append(self.addPoint(item).number())
        return numbers

    def _shape_circle(self):
        segments = 64
        radius = 1.0
        positions = [[0.0, 0.0, 0.0]]
        normals = [[0.0, 1.0, 0.0]]
        for index in range(segments):
            angle = 2.0 * math.pi * index / segments
            positions.append([math.cos(angle) * radius, 0.0, math.sin(angle) * radius])
            normals.append([0.0, 1.0, 0.0])
        triangles = []
        for index in range(segments):
            a = 1 + index
            b = 1 + ((index + 1) % segments)
            triangles.append([0, b, a])
        return self._composite_prim("circle", positions, normals, triangles)

    def _shape_sphere(self):
        radius = 0.35
        rings = 20
        segments = 40
        positions = []
        normals = []
        for j in range(rings + 1):
            theta = math.pi * j / rings
            for i in range(segments + 1):
                phi = 2.0 * math.pi * i / segments
                direction = [
                    math.sin(theta) * math.cos(phi),
                    math.cos(theta),
                    math.sin(theta) * math.sin(phi),
                ]
                positions.append([value * radius for value in direction])
                normals.append(direction)
        stride = segments + 1
        triangles = []
        for j in range(rings):
            for i in range(segments):
                a = j * stride + i
                b = a + 1
                c = a + stride
                d = c + 1
                if j > 0:
                    triangles.append([a, b, d])
                if j + 1 < rings:
                    triangles.append([a, d, c])
        return self._composite_prim("sphere", positions, normals, triangles)

    def _shape_tube(self):
        radius = 0.6
        height = 2.0
        segments = 48
        half = height * 0.5
        positions = []
        normals = []
        for ring in range(2):
            y = -half if ring == 0 else half
            for index in range(segments):
                angle = 2.0 * math.pi * index / segments
                sin, cos = math.sin(angle), math.cos(angle)
                positions.append([cos * radius, y, sin * radius])
                normals.append([cos, 0.0, sin])
        triangles = []
        for index in range(segments):
            a = index
            b = (index + 1) % segments
            c = a + segments
            d = b + segments
            triangles.append([a, c, d])
            triangles.append([a, d, b])
        top = len(positions)
        positions.append([0.0, half, 0.0])
        normals.append([0.0, 1.0, 0.0])
        bottom = len(positions)
        positions.append([0.0, -half, 0.0])
        normals.append([0.0, -1.0, 0.0])
        top_base = len(positions)
        for index in range(segments):
            angle = 2.0 * math.pi * index / segments
            sin, cos = math.sin(angle), math.cos(angle)
            positions.append([cos * radius, half, sin * radius])
            normals.append([0.0, 1.0, 0.0])
        bottom_base = len(positions)
        for index in range(segments):
            angle = 2.0 * math.pi * index / segments
            sin, cos = math.sin(angle), math.cos(angle)
            positions.append([cos * radius, -half, sin * radius])
            normals.append([0.0, -1.0, 0.0])
        for index in range(segments):
            a = index
            b = (index + 1) % segments
            triangles.append([top, top_base + b, top_base + a])
            triangles.append([bottom, bottom_base + a, bottom_base + b])
        return self._composite_prim("tube", positions, normals, triangles)

    def _shape_mesh(self, points):
        if points is None:
            size = 14.0
            rows = 10
            positions = []
            for j in range(rows + 1):
                for i in range(rows + 1):
                    positions.append(
                        [(i / rows - 0.5) * size, 0.0, (j / rows - 0.5) * size]
                    )
            stride = rows + 1
            triangles = []
            for j in range(rows):
                for i in range(rows):
                    a = j * stride + i
                    b = a + 1
                    c = a + stride
                    d = c + 1
                    triangles.append([a, c, d])
                    triangles.append([a, d, b])
            normals = [[0.0, 1.0, 0.0] for _ in positions]
            return self._composite_prim("mesh", positions, normals, triangles)
        numbers = self._input_point_numbers(points)
        positions = [list(self._positions[index]) for index in numbers]
        count = len(positions)
        triangles = []
        side = int(round(math.sqrt(count))) if count > 0 else 0
        if count == 4:
            triangles = [[0, 1, 2], [0, 2, 3]]
        elif side >= 2 and side * side == count:
            for j in range(side - 1):
                for i in range(side - 1):
                    a = j * side + i
                    b = a + 1
                    c = a + side
                    d = c + 1
                    triangles.append([a, c, d])
                    triangles.append([a, d, b])
        elif count >= 3:
            for index in range(1, count - 1):
                triangles.append([0, index, index + 1])
        normal = self._newell_normal(positions)
        normals = [normal for _ in positions]
        return self._composite_prim("mesh", positions, normals, triangles)

    def _shape_tet(self, points):
        existing = None
        if points is None:
            charge = 1.0 / math.sqrt(3.0)
            positions = [
                [charge, charge, charge],
                [-charge, -charge, charge],
                [-charge, charge, -charge],
                [charge, -charge, -charge],
            ]
        else:
            existing = self._input_point_numbers(points)
            if len(existing) != 4:
                raise OperationError("createPrim('tet') needs exactly four points")
            positions = [list(self._positions[index]) for index in existing]
        center = [sum(row[axis] for row in positions) / 4.0 for axis in range(3)]
        faces = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]]
        triangles = []
        face_normals = []
        for face in faces:
            a, b, c = positions[face[0]], positions[face[1]], positions[face[2]]
            normal = Geometry._normal_of(a, b, c)
            mid = [(a[axis] + b[axis] + c[axis]) / 3.0 - center[axis] for axis in range(3)]
            if normal[0] * mid[0] + normal[1] * mid[1] + normal[2] * mid[2] < 0.0:
                face = [face[0], face[2], face[1]]
                normal = [-value for value in normal]
            triangles.append(face)
            face_normals.append(normal)
        normals = []
        ngs = []
        for index in range(4):
            offsets = [value - center[axis] for axis, value in enumerate(positions[index])]
            length = math.sqrt(sum(value * value for value in offsets)) or 1.0
            normals.append([value / length for value in offsets])
            adjacent = [
                face_normals[slot] for slot, face in enumerate(faces) if index in face
            ]
            total = [sum(normal[axis] for normal in adjacent) for axis in range(3)]
            size = math.sqrt(sum(value * value for value in total)) or 1.0
            ngs.append([value / size for value in total])
        if existing is None:
            base = len(self._positions)
            for position in positions:
                self.addPoint(position)
            points_list = list(range(base, base + 4))
        else:
            points_list = list(existing)
        self._prims.append(
            {
                "kind": "tet",
                "points": points_list,
                "triangles": [
                    [points_list[a], points_list[b], points_list[c]]
                    for a, b, c in triangles
                ],
            }
        )
        self._sync_prim_attrs()
        self._sync_vertex_attrs()
        self._set_shape_point_attrs(points_list, normals, ngs)
        return Prim(self, len(self._prims) - 1)

    def _composite_prim(self, kind, positions, normals, triangles):
        base = len(self._positions)
        for position in positions:
            self.addPoint(position)
        points = list(range(base, base + len(positions)))
        global_triangles = [
            [base + tri[0], base + tri[1], base + tri[2]] for tri in triangles
        ]
        record = {"kind": kind, "points": points, "triangles": global_triangles}
        self._prims.append(record)
        self._sync_prim_attrs()
        self._sync_vertex_attrs()
        self._set_shape_point_attrs(points, normals)
        return Prim(self, len(self._prims) - 1)

    def createPrim(self, prim_type, points=None, **kwargs):
        kind = str(prim_type).strip().lower().rsplit(".", 1)[-1]
        if kind in ("poly", "polygon"):
            numbers = self._input_point_numbers(points)
            prim = self._new_prim("polygon", numbers)
            positions = [self._positions[index] for index in numbers]
            normal = self._newell_normal(positions)
            if numbers:
                self._set_shape_point_attrs(
                    numbers, [normal for _ in numbers], [normal for _ in numbers]
                )
            return prim
        if kind in ("polyline", "line"):
            numbers = self._input_point_numbers(points)
            prim = self._new_prim("polyline", numbers)
            if numbers:
                normal = [0.0, 1.0, 0.0]
                self._set_shape_point_attrs(
                    numbers, [normal for _ in numbers], [normal for _ in numbers]
                )
            return prim
        if kind in ("mesh", "grid"):
            return self._shape_mesh(points)
        if kind in ("tet", "tetrahedron"):
            return self._shape_tet(points)
        if kind == "circle":
            return self._shape_circle()
        if kind == "sphere":
            return self._shape_sphere()
        if kind == "tube":
            return self._shape_tube()
        raise OperationError(
            "createPrim does not support primitive type %r; use poly, polyline, mesh, tet, circle, sphere or tube"
            % (prim_type,)
        )

    def addPrim(self, prim_type, points=None, **kwargs):
        return self.createPrim(prim_type, points, **kwargs)

    def addGroup(self, kind, name, points_or_prims=None):
        if isinstance(kind, _AttribKind):
            label = kind._name.lower()
        else:
            label = str(kind).strip().lower().rsplit(".", 1)[-1]
        owner = {
            "point": "point",
            "points": "point",
            "prim": "prim",
            "primitive": "prim",
            "prims": "prim",
            "vertex": "vertex",
            "vertices": "vertex",
            "edge": "edge",
            "edges": "edge",
        }.get(label)
        if owner is None:
            raise OperationError("addGroup kind must be point, prim, vertex or edge")
        name = str(name).strip()
        if not name:
            raise OperationError("addGroup needs a name")
        if owner == "edge":
            members = []
            if isinstance(points_or_prims, str):
                for token in points_or_prims.replace(",", " ").split():
                    if "-" not in token:
                        continue
                    first, second = token.split("-", 1)
                    try:
                        a, b = int(first), int(second)
                    except ValueError:
                        continue
                    if a != b:
                        members.append([min(a, b), max(a, b)])
            else:
                for item in points_or_prims or []:
                    if isinstance(item, (list, tuple)) and len(item) == 2:
                        a, b = int(item[0]), int(item[1])
                        if a != b:
                            members.append([min(a, b), max(a, b)])
            pairs = sorted(set(tuple(pair) for pair in members))
            self._groups["edge"][name] = [list(pair) for pair in pairs]
            return None
        if points_or_prims is None:
            members = list(range(self._count(owner)))
        elif isinstance(points_or_prims, str):
            spec = points_or_prims.strip()
            if spec in ("", "*"):
                members = list(range(self._count(owner)))
            else:
                members = []
                for token in spec.replace(",", " ").split():
                    if "-" in token:
                        first, second = token.split("-", 1)
                        try:
                            a, b = int(first), int(second)
                        except ValueError:
                            continue
                        members.extend(range(min(a, b), max(a, b) + 1))
                    else:
                        try:
                            members.append(int(token))
                        except ValueError:
                            continue
        else:
            members = []
            for item in points_or_prims:
                if isinstance(item, (Point, Prim)):
                    members.append(item.number())
                else:
                    members.append(int(item))
        limit = self._count(owner)
        members = sorted(set(int(index) for index in members if 0 <= int(index) < limit))
        self._groups[owner][name] = members
        return None

    def findPointAttrib(self, name):
        name = str(name)
        if name == "P":
            return Attrib("P", "vector", 3)
        if name in ("Cd", "N"):
            return Attrib(name, "vector", 3)
        if name == "pscale":
            return Attrib(name, "float", 1)
        column = self._attrs["point"].get(name)
        if column is None:
            return None
        kind = column["kind"]
        return Attrib(name, kind, 3 if kind == "vector" else 1)

    def createPolygon(self, points=None):
        return self._new_prim("polygon", points)

    def createPoly(self, points=None, as_curve=False):
        if as_curve:
            return self.createPolyline(points)
        return self.createPolygon(points)

    def createPolyline(self, points=None):
        return self._new_prim("polyline", points)

    def createBox(self, size=(1.0, 1.0, 1.0), center=(0.0, 0.0, 0.0)):
        if isinstance(size, (int, float)):
            size = (float(size), float(size), float(size))
        sx, sy, sz = _vector3(size)
        cx, cy, cz = _vector3(center)
        hx, hy, hz = sx * 0.5, sy * 0.5, sz * 0.5
        corners = [
            (-hx, -hy, -hz), (hx, -hy, -hz), (hx, hy, -hz), (-hx, hy, -hz),
            (-hx, -hy, hz), (hx, -hy, hz), (hx, hy, hz), (-hx, hy, hz),
        ]
        points = self.createPoints([(x + cx, y + cy, z + cz) for x, y, z in corners])
        faces = [
            (0, 3, 2, 1), (4, 5, 6, 7), (0, 1, 5, 4),
            (1, 2, 6, 5), (2, 3, 7, 6), (3, 0, 4, 7),
        ]
        prims = tuple(self.createPolygon([points[index] for index in face]) for face in faces)
        return points, prims

    def createSphere(self, radius=1.0, center=(0.0, 0.0, 0.0), rows=13, cols=24):
        radius = float(radius)
        rows = max(2, int(rows))
        cols = max(3, int(cols))
        cx, cy, cz = _vector3(center)
        points = [self.addPoint((cx, cy + radius, cz))]
        for row in range(1, rows):
            theta = math.pi * row / rows
            ring = radius * math.sin(theta)
            y = cy + radius * math.cos(theta)
            for col in range(cols):
                phi = 2.0 * math.pi * col / cols
                points.append(self.addPoint((cx + ring * math.cos(phi), y, cz + ring * math.sin(phi))))
        south = self.addPoint((cx, cy - radius, cz))

        def ring_point(row, col):
            # row 1 is the first ring below the north pole.
            return points[1 + (row - 1) * cols + (col % cols)]

        prims = []
        for col in range(cols):
            prims.append(self.createPolygon([points[0], ring_point(1, col + 1), ring_point(1, col)]))
        for row in range(1, rows - 1):
            for col in range(cols):
                prims.append(
                    self.createPolygon(
                        [
                            ring_point(row, col),
                            ring_point(row, col + 1),
                            ring_point(row + 1, col + 1),
                            ring_point(row + 1, col),
                        ]
                    )
                )
        for col in range(cols):
            prims.append(
                self.createPolygon([south, ring_point(rows - 1, col), ring_point(rows - 1, col + 1)])
            )
        return tuple(points), tuple(prims)

    def numPoints(self):
        return len(self._positions)

    def numPrims(self):
        return len(self._prims)

    def numVertices(self):
        return self._count("vertex")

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

    def _triangulation(self):
        indices = []
        prim_tri_counts = []
        vertex_corner_map = []
        vertex_base = 0
        for prim in self._prims:
            points = prim["points"]
            count = len(points)
            triangles = prim.get("triangles", [])
            tris = 0
            if triangles:
                tris = len(triangles)
                for tri in triangles:
                    indices.extend(tri)
                    for point in tri:
                        local = points.index(point) if point in points else 0
                        vertex_corner_map.append(vertex_base + local)
            elif prim["kind"] != "polyline" and count >= 3:
                tris = count - 2
                for index in range(1, count - 1):
                    indices.extend([points[0], points[index], points[index + 1]])
                    vertex_corner_map.extend(
                        [vertex_base, vertex_base + index, vertex_base + index + 1]
                    )
            prim_tri_counts.append(tris)
            vertex_base += count
        return indices, prim_tri_counts, vertex_corner_map

    def _data(self):
        indices, prim_tri_counts, vertex_corner_map = self._triangulation()
        attrs = {}
        for owner, table in self._attrs.items():
            out = {}
            for name, column in table.items():
                values = column["values"]
                if owner == "prim":
                    expanded = []
                    for row_index, value in enumerate(values):
                        count = prim_tri_counts[row_index] if row_index < len(prim_tri_counts) else 0
                        if count <= 0:
                            continue
                        for _ in range(count):
                            expanded.append(_copy_value(value))
                    for row_index, value in enumerate(values):
                        count = prim_tri_counts[row_index] if row_index < len(prim_tri_counts) else 1
                        if count > 0:
                            continue
                        expanded.append(_copy_value(value))
                    values = expanded
                elif owner == "vertex":
                    values = [
                        _copy_value(values[index]) if index < len(values) else self._default(column["kind"])
                        for index in vertex_corner_map
                    ]
                else:
                    values = [_copy_value(value) for value in values]
                kind = column["kind"]
                if kind == "array" and any(
                    isinstance(item, str)
                    for value in values
                    if isinstance(value, list)
                    for item in value
                ):
                    kind = "string_array"
                out[name] = {"kind": kind, "values": values}
            attrs[owner] = out
        return {
            "positions": [list(position) for position in self._positions],
            "indices": indices,
            "prims": [
                {
                    "kind": prim["kind"],
                    "points": list(prim["points"]),
                    **(
                        {"triangles": [list(tri) for tri in prim["triangles"]]}
                        if prim.get("triangles")
                        else {}
                    ),
                }
                for prim in self._prims
            ],
            "attrs": attrs,
            "groups": {
                owner: {name: _copy_value(members) for name, members in table.items()}
                for owner, table in self._groups.items()
            },
            "volumes": [_copy_value(record) for record in self._volumes],
        }

    # ---- point cloud queries ------------------------------------------------

    def _pc_query(self, kind, position, *args):
        bridge = globals().get("_hom_pc_query")
        if bridge is None:
            raise OperationError("point cloud queries need the Stream host")
        try:
            target = [float(position[0]), float(position[1]), float(position[2])]
        except (TypeError, IndexError, ValueError):
            raise OperationError("a query position needs three numbers")
        return bridge(self._positions, kind, target[0], target[1], target[2], *args)

    def nearestPoint(self, position):
        """Number of the point closest to position, or -1 for an empty geometry."""
        result = self._pc_query("nearest", position)
        return int(result[0]) if result else -1

    def nearestPoints(self, position, max_points=1, radius=None):
        """Up to max_points point numbers nearest to position, nearest first.

        With radius the search stops at that distance; without it the nearest
        points are returned whatever their distance.
        """
        count = int(max_points)
        if count < 1:
            return []
        limit = -1.0 if radius is None else float(radius)
        return [int(index) for index in self._pc_query("knearest", position, count, limit)]

    def pointsInRadius(self, position, radius):
        """Point numbers within radius of position, nearest first."""
        return [int(index) for index in self._pc_query("radius", position, float(radius))]

    def neighbourCount(self, position, radius):
        """Number of points within radius of position."""
        result = self._pc_query("count", position, float(radius))
        return int(result[0]) if result else 0

    neighborCount = neighbourCount

    def averagePosition(self, position, radius):
        """Mean position of the points within radius, or None when there are none."""
        result = self._pc_query("average", position, float(radius))
        return None if result is None else Vector3(result)

    def vex(self, snippet, run_over="points"):
        """Run a VEX snippet over this geometry and return a new Geometry."""
        return vex(snippet, self, run_over)

    def __getattr__(self, name):
        raise OperationError("hou.Geometry.%s is not implemented" % name)


class Color:
    """An RGB colour, as passed to hou.Node.setColor()."""

    def __init__(self, *values):
        if len(values) == 1 and isinstance(values[0], (Color, Vector3, tuple, list)):
            numbers = list(values[0])
        else:
            numbers = list(values)
        if len(numbers) < 3:
            numbers = numbers + [0.0] * (3 - len(numbers))
        self._rgb = [float(numbers[0]), float(numbers[1]), float(numbers[2])]

    def rgb(self):
        return tuple(self._rgb)

    def asTuple(self):
        return tuple(self._rgb)

    def r(self):
        return self._rgb[0]

    def g(self):
        return self._rgb[1]

    def b(self):
        return self._rgb[2]

    def __len__(self):
        return 3

    def __iter__(self):
        return iter(self._rgb)

    def __getitem__(self, index):
        return self._rgb[index]

    def __repr__(self):
        return "Color(%r, %r, %r)" % tuple(self._rgb)


def _color_rgb(value):
    if isinstance(value, Color):
        return list(value.rgb())
    if isinstance(value, (tuple, list, Vector3)):
        return _vector3(value)
    raise OperationError("hou.Color needs three numbers")


class _HDAModule:
    """The loaded PythonModule of one add-on operator, as hdaModule() returns."""

    def __init__(self, type_name):
        self._type_name = type_name

    def __getattr__(self, name):
        namespace = _addon_modules.get(self._type_name)
        if namespace is None or name not in namespace:
            raise AttributeError(
                "%s has no PythonModule attribute %r" % (self._type_name, name)
            )
        return namespace[name]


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

    def setColor(self, color):
        values = _color_rgb(color)
        _node_data(self._path)["color"] = list(values)
        _ops.append({"op": "set_color", "path": self._path, "color": list(values)})

    def color(self):
        data = _node_data(self._path)
        return Color(data.get("color", (0.8, 0.8, 0.8)))

    def hdaModule(self):
        type_name = _node_data(self._path).get("type", "")
        if type_name not in _addon_modules:
            raise OperationError(
                "node %s has no loaded PythonModule; create an add-on node first"
                % self._path
            )
        return _HDAModule(type_name)

    def hm(self):
        return self.hdaModule()

    def geometry(self):
        global _nodes, _pwd, _geometry, _frame, _start, _end, _dirty, _frame_dirty, _ops
        if self._path == _pwd and _geometry is not None:
            return _geometry
        bridge = globals().get("_hom_geometry")
        if bridge is not None:
            saved = (
                _nodes,
                _pwd,
                _geometry,
                _frame,
                _start,
                _end,
                _dirty,
                _frame_dirty,
                _ops,
            )
            try:
                data = bridge(self._path)
            finally:
                _nodes, _pwd, _geometry, _frame, _start, _end, _dirty, _frame_dirty, _ops = saved
            if data is not None:
                return Geometry(data)
        if self._path != _pwd:
            return None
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


def _bundle_glob(pattern, text):
    regex = "^" + "".join(
        ".*" if ch == "*" else "." if ch == "?" else re.escape(ch)
        for ch in pattern.lower()
    ) + "$"
    return re.match(regex, text.lower()) is not None


def _bundle_token_matches(token, title, record):
    lowered = token.lower()
    type_only = False
    name_only = False
    pattern = token
    for prefix in ("type:", "@type=", "@type:"):
        if lowered.startswith(prefix):
            type_only = True
            pattern = token[len(prefix):]
            break
    if not type_only:
        for prefix in ("name:", "title:"):
            if lowered.startswith(prefix):
                name_only = True
                pattern = token[len(prefix):]
                break
    if name_only:
        return _bundle_glob(pattern, title)
    kinds = [
        str(record.get("kind", "")),
        str(record.get("type", "")),
        str(record.get("label", "")),
    ]
    if type_only:
        return any(candidate and _bundle_glob(pattern, candidate) for candidate in kinds)
    return _bundle_glob(pattern, title) or any(
        candidate and _bundle_glob(pattern, candidate) for candidate in kinds
    )


def _bundle_pattern_matches(pattern, title, record):
    has_positive = False
    positive = False
    excluded = False
    for raw in re.split(r"[,\s]+", pattern or ""):
        token = raw.strip()
        if not token:
            continue
        if token.startswith("!"):
            rest = token[1:].strip()
            if rest and _bundle_token_matches(rest, title, record):
                excluded = True
        else:
            has_positive = True
            if _bundle_token_matches(token, title, record):
                positive = True
    if excluded:
        return False
    if has_positive:
        return positive
    return bool((pattern or "").strip())


def _bundle_normalise_title(value):
    if isinstance(value, Node):
        path = value.path()
        if _parent_path(path) != "/obj":
            raise OperationError("bundle nodes must be top-level nodes under /obj")
        return path.rsplit("/", 1)[-1]
    if isinstance(value, str):
        text = value.strip()
        if text.startswith("/obj/"):
            text = text[len("/obj/"):].strip("/")
        if not text or "/" in text:
            raise OperationError('bundle node needs a node or a top-level name, got "%s"' % value)
        path = "/obj/" + text
        if path not in _nodes:
            raise OperationError('No node found at path "%s"' % path)
        return text
    raise OperationError("bundle membership needs a Node or a node name")


def _bundle_title_exists(title):
    return ("/obj/" + title) in _nodes


class NodeBundle:
    """A named set of nodes, selected by patterns and explicit node names."""

    def __init__(self, name):
        self._name = str(name)

    def name(self):
        return self._name

    def _record(self):
        if self._name not in _bundles:
            raise OperationError('No node bundle named "%s"' % self._name)
        return _bundles[self._name]

    def _commit(self):
        record = self._record()
        _ops.append(
            {
                "op": "setBundle",
                "name": self._name,
                "pattern": record.get("pattern", ""),
                "nodes": list(record.get("nodes", [])),
            }
        )

    def pattern(self):
        return self._record().get("pattern", "")

    def setPattern(self, pattern):
        record = self._record()
        record["pattern"] = str(pattern)
        self._commit()
        return None

    def nodePaths(self):
        return tuple(
            "/obj/" + title for title in _bundle_member_titles(self._name)
        )

    def nodes(self):
        return tuple(Node("/obj/" + title) for title in _bundle_member_titles(self._name))

    def contains(self, node):
        title = _bundle_normalise_title(node)
        return title in _bundle_member_titles(self._name)

    def __contains__(self, node):
        try:
            return self.contains(node)
        except OperationError:
            return False

    def addNode(self, node):
        title = _bundle_normalise_title(node)
        record = self._record()
        explicit = list(record.get("nodes", []))
        if title not in explicit:
            explicit.append(title)
            record["nodes"] = explicit
            self._commit()
        return None

    def removeNode(self, node):
        title = _bundle_normalise_title(node)
        record = self._record()
        record["nodes"] = [name for name in record.get("nodes", []) if name != title]
        path = "/obj/" + title
        if path in _nodes and _bundle_pattern_matches(
            record.get("pattern", ""), title, _nodes[path]
        ):
            pattern = record.get("pattern", "").strip()
            token = "!" + title
            record["pattern"] = (pattern + " " + token).strip() if pattern else token
        self._commit()
        return None

    def destroy(self):
        _bundles.pop(self._name, None)
        _ops.append({"op": "destroyBundle", "name": self._name})
        return None

    def isPacked(self):
        return False

    def __repr__(self):
        return "NodeBundle(%r)" % self._name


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
class ChopChannel:
    """One CHOP channel with sample access and timeline evaluation."""

    def __init__(self, record):
        self._record = record

    def name(self):
        return self._record.get("name", "")

    def samples(self):
        return tuple(float(value) for value in self._record.get("samples", []))

    def numSamples(self):
        return len(self._record.get("samples", []))

    def eval(self, frame=None):
        chop = getattr(self, "_chop", None)
        if chop is None:
            return 0.0
        return chop.eval(self.name(), frame)


class ChopNet(Node):
    """A CHOP Network node with channel and export helpers."""

    def _snapshot(self):
        record = _chops.get(self._path)
        if record is None:
            raise OperationError("No cooked CHOP Network at %s" % self._path)
        return record

    def _channel_record(self, name):
        record = self._snapshot()
        channels = record.get("channels", {})
        if name in channels:
            return channels[name]
        lowered = str(name).lower()
        for key, value in channels.items():
            if key.lower() == lowered:
                return value
        raise OperationError('No channel named "%s" on %s' % (name, self._path))

    def channelNames(self):
        return tuple(self._snapshot().get("channels", {}).keys())

    def channels(self):
        return self.channelNames()

    def channel(self, name):
        entry = self._channel_record(name)
        channel = ChopChannel(entry)
        channel._chop = self
        return channel

    def samples(self, name):
        return self.channel(name).samples()

    def eval(self, name, frame=None):
        record = self._snapshot()
        entry = self._channel_record(name)
        values = entry.get("samples", [])
        if not values:
            return 0.0
        frame = _frame if frame is None else float(frame)
        rate = float(record.get("rate", 24.0))
        fps = max(float(record.get("fps", 24.0)), 1e-6)
        start = float(record.get("start", 1.0))
        index = round(((frame - start) / fps) * rate)
        index = max(0, min(len(values) - 1, int(index)))
        return float(values[index])

    def exports(self):
        return tuple(
            (str(item.get("target", "")), str(item.get("channel", "")))
            for item in self._snapshot().get("exports", [])
        )

    def cook(self, frame=None):
        return True

    def export(self, target, channel=None, name=None):
        target = str(target)
        if "." not in target:
            raise OperationError("CHOP export target needs node.parameter")
        data = _node_data(self._path)
        text = data["params"].get("CHOP graph", "")
        try:
            graph = json.loads(text) if str(text).strip() else {"nodes": [], "output": None}
        except Exception as error:
            raise OperationError("CHOP graph is not valid JSON: %s" % error)
        nodes = graph.setdefault("nodes", [])
        output = graph.get("output")
        if output is None and nodes:
            output = nodes[-1].get("id")
        next_id = max([int(item.get("id", 0)) for item in nodes] or [0]) + 1
        node = {
            "id": next_id,
            "kind": "Export",
            "name": "" if channel is None else str(channel),
            "inputs": [output],
            "values": [],
        }
        if name is not None:
            node["name"] = str(name)
        node["text"] = target
        nodes.append(node)
        graph["output"] = next_id
        self.parm("CHOP graph").set(json.dumps(graph, separators=(",", ":")))
        return True

    def clearExports(self):
        data = _node_data(self._path)
        text = data["params"].get("CHOP graph", "")
        try:
            graph = json.loads(text) if str(text).strip() else {"nodes": [], "output": None}
        except Exception as error:
            raise OperationError("CHOP graph is not valid JSON: %s" % error)
        nodes = graph.get("nodes", [])
        removed = [item for item in nodes if item.get("kind") == "Export"]
        graph["nodes"] = [item for item in nodes if item.get("kind") != "Export"]
        if graph.get("output") in [item.get("id") for item in removed]:
            graph["output"] = graph["nodes"][-1].get("id") if graph["nodes"] else None
        self.parm("CHOP graph").set(json.dumps(graph, separators=(",", ":")))
        return len(removed)


def chopNet(path):
    return ChopNet(path)


_bundles = {}
_pwd = "/obj/python1"
_geometry = None
_frame = 1.0
_start = 1.0
_end = 120.0
_spare = {}
_dirty = {}
_frame_dirty = False
_script_namespaces = {}
_addon_modules = {}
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


def _bundle_member_titles(name):
    record = _bundles.get(name)
    if record is None:
        return []
    explicit = set()
    for entry in record.get("nodes", []):
        text = str(entry).strip()
        if text.startswith("/obj/"):
            text = text[len("/obj/"):]
        explicit.add(text)
    pattern = record.get("pattern", "")
    members = []
    for path, node in _nodes.items():
        if _parent_path(path) != "/obj":
            continue
        title = node.get("name", path.rsplit("/", 1)[-1])
        if title in explicit or _bundle_pattern_matches(pattern, title, node):
            members.append(title)
    return members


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


def nodeBundle(name):
    if not isinstance(name, str):
        raise OperationError("hou.nodeBundle needs a bundle name string")
    name = name.strip()
    if name in _bundles:
        return NodeBundle(name)
    return None


def nodeBundles():
    return tuple(NodeBundle(name) for name in _bundles)


def addNodeBundle(name):
    if not isinstance(name, str):
        raise OperationError("hou.addNodeBundle needs a bundle name string")
    name = name.strip()
    if not name:
        raise OperationError("hou.addNodeBundle needs a non-empty bundle name")
    if name in _bundles:
        raise OperationError('A node bundle named "%s" already exists' % name)
    _bundles[name] = {"name": name, "pattern": "", "nodes": []}
    _ops.append({"op": "setBundle", "name": name, "pattern": "", "nodes": []})
    return NodeBundle(name)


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


_chops = {}

def _begin(state):
    global _nodes, _bundles, _chops, _pwd, _geometry, _frame, _start, _end, _dirty, _frame_dirty, _ops
    _nodes = state.get("nodes", {})
    _chops = state.get("chops", {})
    _bundles = {}
    for bundle_name, record in state.get("bundles", {}).items():
        _bundles[bundle_name] = {
            "name": bundle_name,
            "pattern": record.get("pattern", ""),
            "nodes": list(record.get("nodes", [])),
        }
    _pwd = state.get("pwd", "/obj/python1")
    if "geometry" in state:
        _geometry = Geometry(state.get("geometry", {}))
    else:
        _geometry = None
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


def vex(snippet, geometry=None, run_over="points"):
    """Run a VEX snippet on a Geometry (or geometry data dict) and return the
    cooked Geometry. `run_over` is points, vertices, primitives, detail or
    volumes."""
    bridge = globals().get("_hom_vex")
    if bridge is None:
        raise OperationError("VEX is not available because Python is not initialised")
    if geometry is None:
        geometry = _geometry
    if geometry is None:
        raise OperationError("vex() needs a Geometry to run on")
    if isinstance(geometry, Geometry):
        data = geometry._data()
    elif isinstance(geometry, dict):
        data = geometry
    else:
        raise OperationError("vex() expects a Geometry")
    try:
        result = bridge(str(snippet), data, str(run_over))
    except Exception as exc:
        raise OperationError(str(exc))
    return Geometry(result)


def _run_sop(script, state):
    global _geometry
    _begin(state)
    run_over = str(state.get("run_over", "detail")).lower()
    iterations = max(1, int(state.get("iterations", 1)))
    merge = bool(state.get("merge", True))
    base_data = state.get("geometry", {})
    code = compile(script, "<Python SOP>", "exec")

    def execute(prim=None, pt=None, vtx=None, num=None):
        namespace = {
            "hou": sys.modules[__name__],
            "__name__": "__main__",
            "geo": _geometry,
            "prim": prim,
            "pt": pt,
            "vtx": vtx,
            "num": num,
            "nprims": _geometry.numPrims(),
            "npoints": _geometry.numPoints(),
        }
        exec(code, namespace)

    try:
        if run_over == "numbers":
            for number in range(iterations):
                if number > 0 and not merge:
                    _geometry = Geometry(base_data)
                execute(num=number)
        else:
            for iteration in range(iterations):
                if iteration > 0 and not merge:
                    _geometry = Geometry(base_data)
                if run_over == "points":
                    count = _geometry.numPoints()
                    for index in range(count):
                        execute(pt=Point(_geometry, index))
                elif run_over == "primitives":
                    count = _geometry.numPrims()
                    for index in range(count):
                        execute(prim=Prim(_geometry, index))
                elif run_over == "vertices":
                    count = _geometry.numVertices()
                    for index in range(count):
                        execute(vtx=Vertex(_geometry, index))
                else:
                    execute()
        return ("ok", _finish())
    except Exception:
        return ("error", traceback.format_exc())
    finally:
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


def _run_addon_module(script, filename, state, type_name):
    """Run an add-on asset's PythonModule once and keep its namespace."""
    global _geometry
    _begin(state)
    namespace = {
        "hou": sys.modules[__name__],
        "__name__": "__hda__",
        "__file__": filename,
    }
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
    if status == "ok":
        _addon_modules[type_name] = namespace
    return (status, payload, changes)


def _run_addon_handler(script, filename, state, node_path, parm_name):
    """Run OnCreated, OnParmChanged or a parameter callback with kwargs."""
    global _geometry
    _begin(state)
    kwargs = {"node": Node(node_path)}
    if parm_name:
        data = _node_data(node_path)
        kwargs["parm"] = Parm(node_path, parm_name)
        kwargs["parm_name"] = parm_name
        kwargs["parm_value"] = _wrap_value(data["params"].get(parm_name))
    namespace = {
        "hou": sys.modules[__name__],
        "__name__": "__main__",
        "__file__": filename,
        "kwargs": kwargs,
    }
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
