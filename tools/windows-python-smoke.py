# Tiny Python SOP smoke test for the packaged Windows executable.
# It imports the standard library from python312.zip and uses the embedded hou
# module, then lifts every point by one unit.
import json
import math
import os

import hou

assert math.sqrt(16.0) == 4.0
assert json.loads(json.dumps({"stream": "ok"}))["stream"] == "ok"
assert os.path.basename("stream/smoke.py") == "smoke.py"

geo = hou.pwd().geometry()
for point in geo.points():
    p = point.position()
    point.setPosition((p[0], p[1] + 1.0, p[2]))
