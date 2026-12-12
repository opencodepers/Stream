import hou
inputs = hou.node("/obj/python1").inputs()
assert len(inputs) == 1
assert inputs[0].name() == "grid"
