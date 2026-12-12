import hou
point = hou.pwd().geometry().points()[0]
assert point.attribValue("Cd") == (1.0, 0.0, 0.0)
