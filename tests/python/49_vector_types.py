import hou

node = hou.pwd()
assert isinstance(node.parm("Translate").eval(), hou.Vector3)
node.parm("Translate").set(hou.Vector3(2.0, 4.0, 6.0))
assert node.parm("Translate").eval() == hou.Vector3(2.0, 4.0, 6.0)

geo = node.geometry()
geo.addAttrib(hou.attribType.Point, "offset", hou.Vector3(0.0, 0.0, 0.0))
point = geo.points()[0]
point.setAttribValue("offset", hou.Vector3(1.0, 2.0, 3.0))
value = point.attribValue("offset")
assert isinstance(value, hou.Vector3)
assert value == hou.Vector3(1.0, 2.0, 3.0)
point.setPosition(hou.Vector3(0.5, 1.0, 1.5))
assert point.position() == hou.Vector3(0.5, 1.0, 1.5)
