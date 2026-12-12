import hou
outputs = hou.node("/obj/grid").outputs()
assert len(outputs) == 1
assert outputs[0].path() == "/obj/python1"
