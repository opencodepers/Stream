"""List the scene nodes in a tree; click a node to select it.

Load with:
    stream --python-panel-dir examples/python_panels

Open Window > Python panels > Scene Tree. Click an operator in the tree and
the network selection changes to that node.
"""

from stream import panels as p


def _scene_tree(ctx):
    nodes = list(ctx.nodes)
    items = {}
    for node in nodes:
        items[node.path] = {
            "label": "%s  (%s)" % (node.name, node.kind),
            "value": node.path,
            "children": [],
        }
    roots = []
    for node in nodes:
        parent = node.path.rsplit("/", 1)[0] or "/"
        if parent in items:
            items[parent]["children"].append(items[node.path])
        else:
            roots.append(items[node.path])
    return [{"label": "/obj", "value": None, "children": roots}]


def build(ctx):
    selected = ctx.selected_nodes[0].path if ctx.selected_nodes else None

    def on_select(path):
        ctx.select_node(path)
        ctx.set_status("Selected %s" % path)

    with p.column():
        p.label("Scene nodes")
        current = ctx.current_node.path if ctx.current_node is not None else "none"
        p.label("Current: %s" % current)
        p.separator()
        tree = p.tree(
            _scene_tree(ctx),
            selected=selected,
            on_select=on_select,
            key="scene_tree",
        )
        p.separator()
        p.log("Selected: %s" % (tree.value if tree.value else "none"))
p.register("scene_tree", "Scene Tree", build)
