"""Set the resolution parameter of the selected operator.

Load with:
    stream --python-panel-dir examples/python_panels

Open Window > Python panels > Resolution, select a Grid, Sphere, Box,
Torus or another operator, choose a resolution and press Apply.
"""

from stream import panels as p

# Parameter names that mean "resolution" on the built-in operators.
RESOLUTION_NAMES = (
    "resolution",
    "rows",
    "subdivisions",
    "segments",
    "divisions",
    "points",
)


def _resolution_param(node):
    if node is None:
        return None
    for candidate in RESOLUTION_NAMES:
        for name in node.params:
            if name.lower() == candidate:
                return name
    for name in node.params:
        if "resolution" in name.lower():
            return name
    return None


def build(ctx):
    node = ctx.current_node
    with p.column():
        p.label("Set the resolution on the selected operator.")
        if node is None:
            p.separator()
            p.label("Select an operator in the network to begin.")
            p.log("No current node.")
            return

        param = _resolution_param(node)
        p.label("Operator: %s (%s)" % (node.path, node.kind))
        p.separator()
        if param is None:
            p.label("This operator has no resolution parameter.")
            p.log("Available parameters: %s" % ", ".join(sorted(node.params.keys())[:10]))
            return

        try:
            current = int(node.params.get(param, 10))
        except (TypeError, ValueError):
            current = 10

        target = p.int_field("Resolution", current, 1, 256, key="resolution")

        def apply_resolution():
            value = int(target.value)
            ctx.set_parameter(node.path, param, value)
            ctx.set_status("Set %s on %s to %d" % (param, node.path, value))

        p.button("Apply to Selected", on_click=apply_resolution, key="apply")
        p.separator()
        p.log("Target parameter: %s" % param)
        p.log("Pending value: %d" % int(target.value))
p.register("resolution", "Resolution", build)
