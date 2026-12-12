# @error no point attribute named
import hou
hou.pwd().geometry().points()[0].attribValue("nope")
