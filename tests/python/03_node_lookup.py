import hou
grid = hou.node("/obj/grid")
assert grid.name() == "grid"
assert grid.path() == "/obj/grid"
assert grid.type() == "Grid"
