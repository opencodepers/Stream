import hou
geo = hou.pwd().geometry()
for index, point in enumerate(geo.points()):
    p = point.position()
    point.setPosition((p[0], p[1] + index * 0.5, p[2]))
assert geo.points()[1].position() == (1.0, 0.5, 0.0)
assert geo.points()[2].position() == (0.0, 2.0, 0.0)
