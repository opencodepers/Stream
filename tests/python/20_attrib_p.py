import hou
point = hou.pwd().geometry().points()[1]
assert point.attribValue("P") == (1.0, 0.0, 0.0)
