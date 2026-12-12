import hou
amount = hou.node("/obj/python1").parm("Amount")
assert amount.name() == "Amount"
assert abs(amount.eval() - 1.5) < 1e-6
assert abs(amount.evalAsFloat() - 1.5) < 1e-6
