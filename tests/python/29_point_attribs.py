import hou
names = [attrib.name() for attrib in hou.pwd().geometry().pointAttribs()]
for expected in ("P", "Cd", "N", "pscale", "id"):
    assert expected in names, expected
