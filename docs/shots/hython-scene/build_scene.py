import hou

obj = hou.node("/obj")
box = obj.createNode("Box", "box1")
xform = obj.createNode("Transform", "transform1")
tint = obj.createNode("Color", "color1")
xform.setInput(0, box)
tint.setInput(0, xform)
xform.parm("Translate").set(hou.Vector3(2.0, 1.5, 0.5))
tint.setDisplayFlag(True)
hou.hipFile.save("docs/shots/hython-scene/scene.json")
