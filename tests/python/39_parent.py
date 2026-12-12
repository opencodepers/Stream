import hou
assert hou.pwd().parent().path() == "/obj"
assert hou.node("/obj/grid").parent().path() == "/obj"
