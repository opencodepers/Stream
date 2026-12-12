import hou
children = [node.path() for node in hou.node("/").children()]
assert "/obj" in children
obj_children = [node.name() for node in hou.node("/obj").children()]
assert "grid" in obj_children
assert "python1" in obj_children
