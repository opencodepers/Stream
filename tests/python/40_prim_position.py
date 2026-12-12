import hou
prim = hou.pwd().geometry().prims()[0]
center = prim.position()
assert abs(center[0] - 1.0 / 3.0) < 1e-5
assert abs(center[1] - 1.0 / 3.0) < 1e-5
