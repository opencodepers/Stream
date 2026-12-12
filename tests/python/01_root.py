import hou
root = hou.node("/")
assert root.name() == "/"
assert root.path() == "/"
assert root.type() == "root"
