import hou
geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Prim, "mat", 1.0)
prim = geo.prims()[0]
prim.setAttribValue("mat", 7.0)
assert abs(prim.attribValue("mat") - 7.0) < 1e-6
