import hou
geo = hou.pwd().geometry()
attrib = geo.addAttrib(hou.attribType.Point, "height", 0.0)
assert attrib.name() == "height"
assert attrib.type() == "float"
point = geo.points()[1]
point.setAttribValue("height", 2.5)
assert abs(point.attribValue("height") - 2.5) < 1e-6
