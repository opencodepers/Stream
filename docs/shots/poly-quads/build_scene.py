import math
import hou

obj = hou.node("/obj")
quads = obj.createNode("Python", "quads")
quads.parm("Python").set(
    r'''import math
geo = hou.pwd().geometry()
count = 5
step = 1.2
half = 0.72
for iz in range(count):
    for ix in range(count):
        cx = (ix - (count - 1) / 2.0) * step
        cz = (iz - (count - 1) / 2.0) * step
        base = 0.38 * math.sin(cx * 0.9) * math.cos(cz * 0.85) + 0.16 * math.cos(cx * 0.6 + cz * 0.4)
        sx = 0.38 * 0.9 * math.cos(cx * 0.9) * math.cos(cz * 0.85) - 0.16 * 0.6 * math.sin(cx * 0.6 + cz * 0.4)
        sz = -0.38 * 0.85 * math.sin(cx * 0.9) * math.sin(cz * 0.85) - 0.16 * 0.4 * math.sin(cx * 0.6 + cz * 0.4)
        corners = []
        for dx, dz in ((-half, -half), (-half, half), (half, half), (half, -half)):
            x = cx + dx
            z = cz + dz
            y = base + sx * dx + sz * dz
            corners.append((x, y, z))
        prim = geo.createPrim("poly", corners)
        tone = 0.5 + 0.5 * math.sin(cx * 0.7 + cz * 0.5)
        color = hou.Vector3(0.16 + 0.28 * tone, 0.42 + 0.26 * tone, 0.72 - 0.18 * tone)
        for point in prim.points():
            point.setAttribValue("Cd", color)
if geo.numPoints() != 100 or geo.numPrims() != 25:
    raise RuntimeError("expected 25 quads, got %d points and %d prims" % (geo.numPoints(), geo.numPrims()))
'''
)
quads.parm("Run over").set(0)
quads.setDisplayFlag(True)
hou.hipFile.save("docs/shots/poly-quads/scene.json")
