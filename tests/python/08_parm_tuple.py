import hou
value = hou.node("/obj/xform").parmTuple("Translate")
assert value.name() == "Translate"
assert value.eval() == (4.0, 5.0, 6.0)
