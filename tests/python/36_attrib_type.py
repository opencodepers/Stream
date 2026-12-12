import hou
geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, "count", 0)
point = geo.points()[0]
point.setAttribValue("count", 3)
assert point.attribValue("count") == 3
assert abs(point.attribValue("count") - 3.0) < 1e-6
