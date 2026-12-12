import hou
parm = hou.node("/obj/python1").parm("Amount")
parm.set(4.5)
assert abs(parm.eval() - 4.5) < 1e-6
