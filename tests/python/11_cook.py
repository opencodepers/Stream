import hou
node = hou.node("/obj/grid")
assert node.cook() is None
assert node.cook(force=True) is None
