geo = hou.pwd().geometry()
node = hou.node("/obj/python1")
assert node.name() == "python1"
assert node.path() == "/obj/python1"
assert node.type().name() == "Python"
parm = node.parm("Amount")
assert parm.name() == "Amount"
assert parm.path() == "/obj/python1/Amount"
assert parm.type().name() == "float" or parm.type().name() == "vector"
before = parm.eval()
parm.set(2.5)
assert abs(parm.eval() - 2.5) < 1e-6
tuple_parm = node.parmTuple("Translate")
assert tuple(tuple_parm.eval()) == (1.0, 2.0, 3.0)
hou.parm("/obj/python1/Amount").set(before)