import hou
geo = hou.pwd().geometry()
assert len(geo.points()) == 3
assert geo.numPoints() == 3
