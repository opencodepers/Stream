assert hou.frame() == 25.0
hou.setFrame(7.0)
assert hou.frame() == 7.0
assert abs(hou.time() - 7.0 / 24.0) < 1e-6
hou.appendSessionModule()
try:
    hou.error("boom")
except Exception as exc:
    assert "boom" in str(exc)