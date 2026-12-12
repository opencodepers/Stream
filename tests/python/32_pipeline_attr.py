import hou
geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, "height", 0.0)
for index, point in enumerate(geo.points()):
    p = point.position()
    point.setPosition((p[0], p[1] + 1.0, p[2]))
    point.setAttribValue("height", float(index) * 2.0)
assert geo.points()[0].attribValue("height") == 0.0
assert geo.points()[2].attribValue("height") == 4.0
