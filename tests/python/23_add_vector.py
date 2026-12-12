import hou
geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, "vel", (0.0, 0.0, 0.0))
point = geo.points()[0]
point.setAttribValue("vel", (1.0, 2.0, 3.0))
assert point.attribValue("vel") == (1.0, 2.0, 3.0)
