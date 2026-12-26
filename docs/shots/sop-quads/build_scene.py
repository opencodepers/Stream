"""Build the sop-quads documentation scene.

A default Grid (100 quads, 121 points) feeds a Subdivide (400 quads, 441
points). A default Box (6 quads) sits beside it. Transform nodes lay the three
surfaces out, and two Merge nodes combine them into one quads output.
"""

import hou

obj = hou.node("/obj")

grid = obj.createNode("Grid", "grid")
subdivide = obj.createNode("Subdivide", "subdivide")
subdivide.setInput(0, grid)

box = obj.createNode("Box", "box")

grid_move = obj.createNode("Transform", "grid_move")
grid_move.parm("Translate").set((-4.5, 0.0, 0.0))
grid_move.parm("Scale").set((0.3, 0.3, 0.3))
grid_move.setInput(0, grid)

sub_move = obj.createNode("Transform", "sub_move")
sub_move.parm("Translate").set((4.5, 0.0, 0.0))
sub_move.parm("Scale").set((0.3, 0.3, 0.3))
sub_move.setInput(0, subdivide)

box_move = obj.createNode("Transform", "box_move")
box_move.parm("Translate").set((0.0, 1.1, 0.0))
box_move.parm("Scale").set((1.8, 1.8, 1.8))
box_move.setInput(0, box)

grid_box = obj.createNode("Merge", "grid_box")
grid_box.setInput(0, grid_move)
grid_box.setInput(1, box_move)

quads = obj.createNode("Merge", "quads")
quads.setInput(0, grid_box)
quads.setInput(1, sub_move)
quads.setDisplayFlag(True)

hou.hipFile.save("/workspace/chats/66c9df1f6cfceb4057eacbe0/repo/docs/shots/sop-quads/scene.json")
