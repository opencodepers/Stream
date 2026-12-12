"""Headless example: lift every point of the display geometry by 0.5.

    stream --python-script assets/demos/python_wave.py
    stream --python-script assets/demos/python_wave.py --scene assets/demos/vex_noise.json
"""
import hou

geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, "lifted", 1.0)
for point in geo.points():
    p = point.position()
    point.setPosition((p[0], p[1] + 0.5, p[2]))
