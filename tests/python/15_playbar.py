import hou
assert abs(hou.playbar.frame() - 25.0) < 1e-6
assert hou.playbar.fps() == 24.0
assert hou.playbar.playbackRange() == (1.0, 120.0)
