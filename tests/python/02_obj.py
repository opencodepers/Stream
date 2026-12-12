import hou
obj = hou.node("/obj")
assert obj.name() == "obj"
assert obj.path() == "/obj"
