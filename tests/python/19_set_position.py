import hou
geo = hou.pwd().geometry()
point = geo.points()[0]
point.setPosition((2.0, 3.0, 4.0))
assert point.position() == (2.0, 3.0, 4.0)
