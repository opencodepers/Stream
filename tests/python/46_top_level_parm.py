parm = hou.parm("/obj/python1/Amount")
assert parm.name() == "Amount"
assert parm.path() == "/obj/python1/Amount"
assert parm.eval() == 1.5
parm.set(3.0)
assert parm.eval() == 3.0
parm.set(1.5)

tuple_parm = hou.parmTuple("/obj/python1/Translate")
assert tuple(tuple_parm.eval()) == (1.0, 2.0, 3.0)