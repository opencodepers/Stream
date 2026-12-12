import hou
names = [attrib.name() for attrib in hou.pwd().geometry().primAttribs()]
assert "Cd" in names
