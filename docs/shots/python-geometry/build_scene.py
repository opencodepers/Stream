import hou

obj = hou.node("/obj")

build = obj.createNode("Python", "build")
build.parm("Python").set(
    r'''import math
geo = hou.pwd().geometry()
size = 9
geo.addAttrib(hou.attribType.Point, "Cd", hou.Vector3(0.2, 0.5, 0.8))
points = []
for iz in range(size):
    for ix in range(size):
        u = (ix - (size - 1) / 2.0) / 4.0
        v = (iz - (size - 1) / 2.0) / 4.0
        x = u * 2.2
        z = v * 2.2
        r = min(1.0, math.sqrt(u * u + v * v))
        y = 0.85 * max(0.0, 1.0 - r) ** 1.4 + 0.22 * math.sin(u * 4.2) * math.cos(v * 3.4)
        point = geo.addPoint((x, y, z))
        t = min(1.0, max(0.0, y / 0.85))
        point.setAttribValue("Cd", hou.Vector3(0.12 + 0.22 * t, 0.36 + 0.34 * t, 0.66 - 0.28 * t))
        points.append(point)
for iz in range(size - 1):
    for ix in range(size - 1):
        a = iz * size + ix
        b = a + 1
        c = a + size + 1
        d = a + size
        geo.createPolygon([points[a], points[b], points[c], points[d]])
'''
)
build.parm("Run over").set(0)

move = obj.createNode("Python", "move")
move.parm("Python").set(
    r'''p = pt.position()
lift = 0.05 + 0.16 * pt.number() / max(1, npoints - 1)
pt.setPosition((p[0], p[1] + lift, p[2]))
'''
)
move.parm("Run over").set(2)
move.parm("Number of iterations").set(1)
move.parm("Merge").set(True)
move.setInput(0, build)
move.setDisplayFlag(True)

hou.hipFile.save("docs/shots/python-geometry/scene.json")
