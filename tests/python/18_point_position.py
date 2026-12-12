import hou
geo = hou.pwd().geometry()
assert geo.points()[0].position() == (0.0, 0.0, 0.0)
assert geo.points()[1].position() == (1.0, 0.0, 0.0)
