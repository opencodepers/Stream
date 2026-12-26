"""Build the sop-polys documentation scene.

A Boolean subtract of two default Boxes (the second moved 0.8 on X) makes one
half-box of 6 quads. A default Box feeds a PolyWire, making 12 four-sided
wires with 4 side quads and 2 cap quads each (72 quads). Transforms place the
two results apart and a Merge combines them into the polys output.
"""

import hou

obj = hou.node("/obj")

first = obj.createNode("Box", "first")
second = obj.createNode("Box", "second")
move_second = obj.createNode("Transform", "move_second")
move_second.parm("Translate").set((0.8, 0.0, 0.0))
move_second.setInput(0, second)

boolean = obj.createNode("Boolean", "boolean")
boolean.parm("Operation").set(1)
boolean.setInput(0, first)
boolean.setInput(1, move_second)

boolean_move = obj.createNode("Transform", "boolean_move")
boolean_move.parm("Translate").set((-1.6, 0.0, 0.0))
boolean_move.setInput(0, boolean)

wire_box = obj.createNode("Box", "wire_box")
wire = obj.createNode("PolyWire", "wire")
wire.setInput(0, wire_box)

wire_move = obj.createNode("Transform", "wire_move")
wire_move.parm("Translate").set((1.6, 0.0, 0.0))
wire_move.setInput(0, wire)

polys = obj.createNode("Merge", "polys")
polys.setInput(0, boolean_move)
polys.setInput(1, wire_move)
polys.setDisplayFlag(True)

hou.hipFile.save(
    "/workspace/chats/66c9df1f6cfceb4057eacbe0/repo/docs/shots/sop-polys/scene.json"
)
