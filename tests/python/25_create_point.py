import hou
geo = hou.pwd().geometry()
point = geo.createPoint()
assert geo.numPoints() == 4
assert point.number() == 3
assert point.position() == (0.0, 0.0, 0.0)
point.setPosition((5.0, 6.0, 7.0))
assert geo.points()[3].position() == (5.0, 6.0, 7.0)
