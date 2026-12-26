import hou

grid = hou.node("/obj/grid")
assert grid.nodeType().category() == "Sop"
assert grid.type().category() == "Sop"
assert hou.node("/obj").nodeType().category() == "Object"
assert hou.node("/").nodeType().category() == "Manager"

assert abs(hou.node("/obj/python1").parm("Amount").eval() - 1.5) < 1e-6
hou.parm("/obj/python1/Amount").set(3.25)
assert abs(hou.node("/obj/python1").parm("Amount").eval() - 3.25) < 1e-6

assert hou.playbar.playbackRange() == (1.0, 120.0)
hou.setFrame(12.0)
assert abs(hou.frame() - 12.0) < 1e-6
assert abs(hou.playbar.frame() - 12.0) < 1e-6
