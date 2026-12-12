import hou
geo = hou.pwd().geometry()
assert len(geo.prims()) == 1
assert geo.numPrims() == 1
