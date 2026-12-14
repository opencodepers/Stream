geo = hou.pwd().geometry()
pt = geo.addPoint((1.0, 2.0, 3.0))
assert pt.position() == (1.0, 2.0, 3.0)
created = geo.createPoint()
assert created.position() == (0.0, 0.0, 0.0)
assert geo.numPoints() >= 2

geo.addAttrib(hou.attribType.Point, "count", 0)
geo.points()[0].setAttribValue("count", 5)
assert geo.pointIntAttribValues("count")[0] == 5

geo.addAttrib(hou.attribType.Point, "height", 0.0)
geo.points()[1].setAttribValue("height", 1.25)
values = geo.pointFloatAttribValues("height")
assert abs(values[1] - 1.25) < 1e-6

node = hou.node("/obj/python1")
node.cook()
node.setDisplayFlag(True)