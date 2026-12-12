import hou
hou.playbar.setFrame(7.0)
assert hou.frame() == 7.0
assert abs(hou.time() - 7.0 / 24.0) < 1e-6
