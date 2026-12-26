"""Demo ready.py used for docs/shots/python-runner.

Copy this file to $HOME/.stream/ready.py, then run:
    stream --ui-shot python-runner docs/shots/python-runner/1440x900.png --size 1440x900
"""
import hou

tilt = hou.node("/obj/tilt")
tilt.parm("Translate").set((2.4, 0.9, 0.0))
tilt.parm("Rotate").set((0.0, 35.0, 0.0))
hou.setFrame(42.0)
raise RuntimeError("ready.py demo warning")
