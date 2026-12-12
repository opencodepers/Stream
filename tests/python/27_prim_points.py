import hou
prim = hou.pwd().geometry().prims()[0]
assert len(prim.points()) == 3
assert [point.number() for point in prim.points()] == [0, 1, 2]
