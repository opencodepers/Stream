"""Python panel API exposed to user scripts as ``stream.panels``.

A panel script registers a builder:

    from stream import panels as p

    def build(ctx):
        p.label("Selected: %s" % ctx.current_node.path)

    p.register("my_panel", "My Panel", build)

The builder runs on every UI frame.  Widget calls return handles whose
``value`` is read back from the panel's own state on the next build.  The Rust
side renders the returned widget tree with egui and reports changes back to
``_event``.
"""

import builtins
import inspect
import json
import os
import traceback

_ENTRIES = {}
_BUILDERS = {}
_STATES = {}
_ERRORS = {}
_CALLBACKS = {}
_CURRENT_SOURCE = None

_ACTIVE_SESSION = None
_ACTIVE_CONTEXT = None
_ACTIVE_EFFECTS = None

_MISSING = object()


# ---- small helpers -----------------------------------------------------------


def _json_value(value):
    if isinstance(value, Handle):
        value = value.value
    if isinstance(value, bool) or value is None:
        return value
    if isinstance(value, (int, float, str)):
        return value
    if isinstance(value, (list, tuple)):
        return [_json_value(item) for item in value]
    if isinstance(value, dict):
        return {str(key): _json_value(item) for key, item in value.items()}
    return str(value)


def _param_value(value):
    if isinstance(value, Handle):
        value = value.value
    if isinstance(value, bool):
        return value
    if isinstance(value, int):
        return int(value)
    if isinstance(value, float):
        return float(value)
    if isinstance(value, str):
        return value
    if isinstance(value, (list, tuple)):
        values = [_param_value(item) for item in value]
        if len(values) in (2, 3) and all(
            isinstance(item, (int, float)) and not isinstance(item, bool)
            for item in values
        ):
            if len(values) == 2:
                values = [float(values[0]), 0.0, float(values[1])]
            return [float(item) for item in values]
    raise TypeError("unsupported parameter value type: %s" % type(value).__name__)


def _node_path(node):
    if isinstance(node, NodeRef):
        node = node.get("path")
    elif isinstance(node, dict) and "path" in node:
        node = node["path"]
    elif node is not None and not isinstance(node, str) and hasattr(node, "path"):
        node = getattr(node, "path")
        if callable(node):
            node = node()
    if node is None:
        return None
    path = str(node)
    if not path:
        return None
    if not path.startswith("/"):
        path = "/obj/" + path
    return path


def _normalize_panel_name(name):
    if not isinstance(name, str):
        raise TypeError("panel name must be a string")
    if not name.strip():
        raise ValueError("panel name must not be empty")
    if name != name.strip():
        raise ValueError("panel name must not start or end with whitespace")
    for character in name:
        if not (character.isalnum() or character in "_-."):
            raise ValueError(
                "panel name %r has an invalid character %r" % (name, character)
            )
    return name


def _invoke(callback, value, ctx):
    try:
        signature = inspect.signature(callback)
    except (TypeError, ValueError):
        return callback(ctx)
    positional = [
        parameter
        for parameter in signature.parameters.values()
        if parameter.kind
        in (inspect.Parameter.POSITIONAL_ONLY, inspect.Parameter.POSITIONAL_OR_KEYWORD)
    ]
    varargs = any(
        parameter.kind == inspect.Parameter.VAR_POSITIONAL
        for parameter in signature.parameters.values()
    )
    if not positional and not varargs:
        return callback()
    if len(positional) == 1 and positional[0].name.lower() in ("ctx", "context", "panel_context"):
        return callback(ctx)
    if len(positional) >= 2 or varargs:
        return callback(value, ctx)
    return callback(value)


def _call_build(builder, ctx):
    try:
        signature = inspect.signature(builder)
    except (TypeError, ValueError):
        return builder(ctx)
    positional = [
        parameter
        for parameter in signature.parameters.values()
        if parameter.kind
        in (inspect.Parameter.POSITIONAL_ONLY, inspect.Parameter.POSITIONAL_OR_KEYWORD)
    ]
    varargs = any(
        parameter.kind == inspect.Parameter.VAR_POSITIONAL
        for parameter in signature.parameters.values()
    )
    if positional or varargs:
        return builder(ctx)
    return builder()


# ---- registry ----------------------------------------------------------------


def register(name, title, build_fn):
    """Register a Python panel.  Returns the panel type name."""
    name = _normalize_panel_name(name)
    if not isinstance(title, str) or not title.strip():
        raise ValueError("panel title must be a non-empty string")
    if not callable(build_fn):
        raise TypeError("build_fn must be callable")
    if name in _ENTRIES:
        raise ValueError("a Python panel named %r is already registered" % name)
    _ENTRIES[name] = {
        "name": name,
        "title": title.strip(),
        "source": _CURRENT_SOURCE or "<python>",
        "error": None,
    }
    _BUILDERS[name] = build_fn
    _STATES.setdefault(name, {})
    return name


def _entry_payload(name):
    entry = _ENTRIES[name]
    error = _ERRORS.get(name) or entry.get("error")
    return {
        "name": name,
        "title": entry["title"],
        "source": entry.get("source", ""),
        "error": error,
        "buildable": name in _BUILDERS,
    }


def _panel_list():
    return json.dumps([_entry_payload(name) for name in _ENTRIES])


def _unique_broken_name(base):
    cleaned = "".join(
        character if (character.isalnum() or character in "_-.") else "_"
        for character in base
    ).strip("_")
    if not cleaned:
        cleaned = "python_panel"
    name = cleaned
    suffix = 2
    while name in _ENTRIES:
        name = "%s_%d" % (cleaned, suffix)
        suffix += 1
    return name


def _load_source(source, filename, path=None, placeholder=True):
    """Execute one panel file.  Errors become a traceback on a broken panel."""
    global _CURRENT_SOURCE
    filename = str(filename)
    source_path = str(path) if path else filename
    before = set(_ENTRIES.keys())
    old_source = _CURRENT_SOURCE
    _CURRENT_SOURCE = source_path
    error = None
    namespace = {
        "__name__": "__main__",
        "__file__": filename,
        "stream": __import__("sys").modules.get("stream"),
        "panels": __import__("sys").modules.get("stream.panels"),
    }
    try:
        exec(compile(source, filename, "exec"), namespace)
    except BaseException:
        error = traceback.format_exc()
        if not error or error == "NoneType: None\n":
            error = "%s: panel script failed" % filename
    finally:
        _CURRENT_SOURCE = old_source
    added = [name for name in _ENTRIES if name not in before]
    if error:
        if added:
            for name in added:
                _ERRORS[name] = error
                _ENTRIES[name]["error"] = error
        elif placeholder:
            base = os.path.splitext(os.path.basename(filename))[0] or "python_panel"
            name = _unique_broken_name(base)
            title = base.replace("_", " ").replace("-", " ").strip().title()
            if not title:
                title = "Python Panel"
            _ENTRIES[name] = {
                "name": name,
                "title": title + " (error)",
                "source": source_path,
                "error": error,
            }
            _ERRORS[name] = error
            added = [name]
    payload = {
        "registered": added,
        "error": error or "",
        "entries": [_entry_payload(name) for name in added],
    }
    return json.dumps(payload)


def _retry(name):
    entry = _ENTRIES.get(name)
    if entry is None:
        return json.dumps({"ok": False, "error": "panel is not loaded"})
    if name in _BUILDERS:
        _ERRORS.pop(name, None)
        entry["error"] = None
        return json.dumps({"ok": True})
    return json.dumps({"ok": False})


def _clear_error_for_tests(name):
    _ERRORS.pop(name, None)
    if name in _ENTRIES:
        _ENTRIES[name]["error"] = None


# ---- building ----------------------------------------------------------------


class _Session:
    def __init__(self, panel, ctx):
        self.panel = panel
        self.ctx = ctx
        self.widgets = []
        self.stack = [self.widgets]
        self.counts = {}
        self.effects = {"params": [], "status": [], "select": []}

    def key(self, kind, key, label):
        base = kind + ":" + str(label if label is not None else "")
        if key is not None and str(key) != "":
            value = str(key)
            # Keep explicit keys stable, but do not let two widgets in one
            # build silently share a callback/state slot.
            existing = self.counts.get("key:" + value, 0) + 1
            self.counts["key:" + value] = existing
            self.counts[base] = self.counts.get(base, 0) + 1
            return value if existing == 1 else "%s#%d" % (value, existing)
        count = self.counts.get(base, 0) + 1
        self.counts[base] = count
        return base if count == 1 else "%s#%d" % (base, count)

    def add(self, widget):
        self.stack[-1].append(widget)


def _require_session():
    if _ACTIVE_SESSION is None:
        raise RuntimeError("a panel widget can only be created while build_fn runs")
    return _ACTIVE_SESSION


def _register_callback(panel, key, callback):
    slot = (panel, key)
    if callback is None:
        _CALLBACKS.pop(slot, None)
        return
    if not callable(callback):
        raise TypeError("widget callback must be callable")
    _CALLBACKS[slot] = callback


def _state(panel):
    return _STATES.setdefault(panel, {})


class Handle:
    """Returned by every widget call.  ``value`` reads the panel's state."""

    def __init__(self, panel, key, kind, default=None, persistent=True):
        self._panel = panel
        self._key = key
        self.kind = kind
        self._default = default
        self._persistent = persistent

    @property
    def key(self):
        return self._key

    @property
    def value(self):
        if self._persistent:
            state = _STATES.get(self._panel, {})
            if self._key in state:
                return state[self._key]
        return self._default

    @value.setter
    def value(self, new):
        new = _json_value(new)
        if self._persistent:
            _STATES.setdefault(self._panel, {})[self._key] = new
        self._default = new

    def set(self, new):
        self.value = new
        return self

    def __float__(self):
        return float(self.value)

    def __int__(self):
        return int(self.value)

    def __bool__(self):
        return bool(self.value)

    def __str__(self):
        return str(self.value)

    def __repr__(self):
        return "Handle(%s, %r)" % (self.kind, self.value)


class _Container(Handle):
    def __init__(self, session, node):
        Handle.__init__(self, session.panel, node["key"], node["type"], None, False)
        self._session = session
        self._node = node
        self._entered = False

    def __enter__(self):
        self._session.stack.append(self._node["children"])
        self._entered = True
        return self

    def __exit__(self, exc_type, exc_value, traceback_value):
        if self._entered:
            self._session.stack.pop()
            self._entered = False
        return False


def _widget(kind, label, initial, key=None, persistent=True, **extra):
    session = _require_session()
    widget_key = session.key(kind, key, label)
    state = _state(session.panel)
    if persistent:
        if widget_key not in state:
            state[widget_key] = _json_value(initial)
        current = state[widget_key]
    else:
        current = _json_value(initial)
    widget = {"type": kind, "key": widget_key, "value": current}
    widget.update(extra)
    session.add(widget)
    return Handle(session.panel, widget_key, kind, current, persistent)


def row(key=None):
    session = _require_session()
    widget_key = session.key("row", key, "")
    node = {"type": "row", "key": widget_key, "children": []}
    session.add(node)
    return _Container(session, node)


def column(key=None):
    session = _require_session()
    widget_key = session.key("column", key, "")
    node = {"type": "column", "key": widget_key, "children": []}
    session.add(node)
    return _Container(session, node)


def label(text, key=None):
    text = str(text)
    handle = _widget("label", text, text, key=key, persistent=False, text=text)
    return handle


def separator(key=None):
    return _widget("separator", "", None, key=key, persistent=False)


def log(text="", key=None):
    text = str(text)
    return _widget("log", text, text, key=key, persistent=False, text=text)


def button(text, on_click=None, key=None):
    text = str(text)
    session = _require_session()
    widget_key = session.key("button", key, text)
    state = _state(session.panel)
    if widget_key not in state:
        state[widget_key] = 0
    count = int(state[widget_key])
    _register_callback(session.panel, widget_key, on_click)
    widget = {
        "type": "button",
        "key": widget_key,
        "text": text,
        "label": text,
        "value": count,
    }
    session.add(widget)
    return Handle(session.panel, widget_key, "button", count, True)


def slider(label_text, min=0.0, max=1.0, value=0.0, on_change=None, key=None, step=None):
    minimum = float(min)
    maximum = float(max)
    if minimum > maximum:
        minimum, maximum = maximum, minimum
    initial = float(value)
    initial = builtins.min(builtins.max(initial, minimum), maximum)
    session = _require_session()
    widget_key = session.key("slider", key, label_text)
    state = _state(session.panel)
    if widget_key not in state:
        state[widget_key] = initial
    try:
        current = float(state[widget_key])
    except (TypeError, ValueError):
        current = initial
    current = builtins.min(builtins.max(current, minimum), maximum)
    state[widget_key] = current
    _register_callback(session.panel, widget_key, on_change)
    widget = {
        "type": "slider",
        "key": widget_key,
        "label": str(label_text),
        "min": minimum,
        "max": maximum,
        "value": current,
    }
    if step is not None:
        widget["step"] = float(step)
    session.add(widget)
    return Handle(session.panel, widget_key, "slider", current, True)


def _parse_field_args(value, args, kwargs, default_min=None, default_max=None):
    minimum = kwargs.pop("min", kwargs.pop("minimum", kwargs.pop("min_value", default_min)))
    maximum = kwargs.pop("max", kwargs.pop("maximum", kwargs.pop("max_value", default_max)))
    on_change = kwargs.pop("on_change", kwargs.pop("on_change_callback", None))
    step = kwargs.pop("step", None)
    key = kwargs.pop("key", None)
    if kwargs:
        unexpected = next(iter(kwargs))
        raise TypeError("unexpected keyword argument %r" % unexpected)
    rest = list(args)
    if rest and callable(rest[0]) and on_change is None:
        on_change = rest.pop(0)
    if rest and minimum is None:
        minimum = rest.pop(0)
    if rest and maximum is None:
        maximum = rest.pop(0)
    if rest and callable(rest[0]) and on_change is None:
        on_change = rest.pop(0)
    if rest:
        raise TypeError("too many positional arguments for field")
    return minimum, maximum, on_change, step, key


def float_field(label_text, value=0.0, *args, **kwargs):
    minimum, maximum, on_change, step, key = _parse_field_args(value, args, kwargs)
    initial = float(value)
    if minimum is not None:
        initial = max(initial, float(minimum))
    if maximum is not None:
        initial = min(initial, float(maximum))
    session = _require_session()
    widget_key = session.key("float_field", key, label_text)
    state = _state(session.panel)
    if widget_key not in state:
        state[widget_key] = initial
    try:
        current = float(state[widget_key])
    except (TypeError, ValueError):
        current = initial
    if minimum is not None:
        current = max(current, float(minimum))
    if maximum is not None:
        current = min(current, float(maximum))
    state[widget_key] = current
    _register_callback(session.panel, widget_key, on_change)
    widget = {
        "type": "float_field",
        "key": widget_key,
        "label": str(label_text),
        "value": current,
    }
    if minimum is not None:
        widget["min"] = float(minimum)
    if maximum is not None:
        widget["max"] = float(maximum)
    if step is not None:
        widget["step"] = float(step)
    session.add(widget)
    return Handle(session.panel, widget_key, "float_field", current, True)


def int_field(label_text, value=0, *args, **kwargs):
    minimum, maximum, on_change, step, key = _parse_field_args(value, args, kwargs)
    initial = int(round(float(value)))
    if minimum is not None:
        initial = max(initial, int(round(float(minimum))))
    if maximum is not None:
        initial = min(initial, int(round(float(maximum))))
    session = _require_session()
    widget_key = session.key("int_field", key, label_text)
    state = _state(session.panel)
    if widget_key not in state:
        state[widget_key] = initial
    try:
        current = int(round(float(state[widget_key])))
    except (TypeError, ValueError):
        current = initial
    if minimum is not None:
        current = max(current, int(round(float(minimum))))
    if maximum is not None:
        current = min(current, int(round(float(maximum))))
    state[widget_key] = current
    _register_callback(session.panel, widget_key, on_change)
    widget = {
        "type": "int_field",
        "key": widget_key,
        "label": str(label_text),
        "value": current,
    }
    if minimum is not None:
        widget["min"] = int(round(float(minimum)))
    if maximum is not None:
        widget["max"] = int(round(float(maximum)))
    if step is not None:
        widget["step"] = float(step)
    session.add(widget)
    return Handle(session.panel, widget_key, "int_field", current, True)


def text_field(label_text, value="", on_change=None, *args, **kwargs):
    key = kwargs.pop("key", None)
    if args:
        raise TypeError("too many positional arguments for text_field")
    if kwargs:
        unexpected = next(iter(kwargs))
        raise TypeError("unexpected keyword argument %r" % unexpected)
    if callable(value) and on_change is None:
        on_change = value
        value = ""
    initial = str(value)
    session = _require_session()
    widget_key = session.key("text_field", key, label_text)
    state = _state(session.panel)
    if widget_key not in state:
        state[widget_key] = initial
    current = str(state[widget_key])
    _register_callback(session.panel, widget_key, on_change)
    widget = {
        "type": "text_field",
        "key": widget_key,
        "label": str(label_text),
        "value": current,
    }
    session.add(widget)
    return Handle(session.panel, widget_key, "text_field", current, True)


def toggle(label_text, value=False, on_change=None, *args, **kwargs):
    key = kwargs.pop("key", None)
    if args:
        raise TypeError("too many positional arguments for toggle")
    if kwargs:
        unexpected = next(iter(kwargs))
        raise TypeError("unexpected keyword argument %r" % unexpected)
    if callable(value) and on_change is None:
        on_change = value
        value = False
    initial = bool(value)
    session = _require_session()
    widget_key = session.key("toggle", key, label_text)
    state = _state(session.panel)
    if widget_key not in state:
        state[widget_key] = initial
    current = bool(state[widget_key])
    state[widget_key] = current
    _register_callback(session.panel, widget_key, on_change)
    widget = {
        "type": "toggle",
        "key": widget_key,
        "label": str(label_text),
        "value": current,
    }
    session.add(widget)
    return Handle(session.panel, widget_key, "toggle", current, True)


def dropdown(label_text, items, value=None, on_change=None, *args, **kwargs):
    key = kwargs.pop("key", None)
    if args:
        raise TypeError("too many positional arguments for dropdown")
    if kwargs:
        unexpected = next(iter(kwargs))
        raise TypeError("unexpected keyword argument %r" % unexpected)
    if callable(value) and on_change is None:
        on_change = value
        value = None
    options = [str(item) for item in items]
    if value is None:
        initial = options[0] if options else ""
    elif isinstance(value, int) and not isinstance(value, bool):
        initial = options[value] if 0 <= value < len(options) else ""
    else:
        initial = str(value)
    session = _require_session()
    widget_key = session.key("dropdown", key, label_text)
    state = _state(session.panel)
    if widget_key not in state:
        state[widget_key] = initial
    current = str(state[widget_key])
    state[widget_key] = current
    _register_callback(session.panel, widget_key, on_change)
    widget = {
        "type": "dropdown",
        "key": widget_key,
        "label": str(label_text),
        "items": options,
        "value": current,
    }
    session.add(widget)
    return Handle(session.panel, widget_key, "dropdown", current, True)


def _tree_items(value):
    if value is None:
        return []
    if isinstance(value, dict):
        if any(key in value for key in ("label", "name", "text", "children", "path")):
            return [_tree_node(value)]
        return [
            {"label": str(key), "value": str(key), "children": _tree_items(children)}
            for key, children in value.items()
        ]
    if isinstance(value, (list, tuple)):
        result = []
        for item in value:
            if isinstance(item, str):
                result.append({"label": item, "value": item, "children": []})
            elif isinstance(item, dict):
                result.append(_tree_node(item))
            elif isinstance(item, (list, tuple)):
                label = str(item[0]) if item else ""
                if len(item) >= 3:
                    result.append(
                        {
                            "label": label,
                            "value": str(item[1]),
                            "children": _tree_items(item[2]),
                        }
                    )
                elif len(item) == 2:
                    if isinstance(item[1], (list, tuple, dict)):
                        result.append(
                            {"label": label, "value": label, "children": _tree_items(item[1])}
                        )
                    else:
                        result.append(
                            {"label": label, "value": str(item[1]), "children": []}
                        )
                else:
                    result.append({"label": label, "value": label, "children": []})
            else:
                result.append({"label": str(item), "value": str(item), "children": []})
        return result
    return [{"label": str(value), "value": str(value), "children": []}]


def _tree_node(item):
    label = item.get("label", item.get("name", item.get("text", item.get("path", ""))))
    label = str(label)
    value = item.get("value", item.get("path", label))
    value = None if value is None else str(value)
    return {
        "label": label,
        "value": value,
        "children": _tree_items(item.get("children", [])),
    }


def tree(*args, **kwargs):
    items = kwargs.pop("items", None)
    on_select = kwargs.pop("on_select", kwargs.pop("on_change", None))
    selected = kwargs.pop("selected", kwargs.pop("value", None))
    key = kwargs.pop("key", None)
    label_text = kwargs.pop("label", None)
    if args:
        first = args[0]
        if (
            isinstance(first, str)
            and len(args) >= 2
            and isinstance(args[1], (list, tuple, dict))
        ):
            label_text = first
            items = args[1]
            rest = list(args[2:])
        else:
            items = first
            rest = list(args[1:])
        for argument in rest:
            if callable(argument) and on_select is None:
                on_select = argument
            elif selected is None:
                selected = argument
    if kwargs:
        unexpected = next(iter(kwargs))
        raise TypeError("unexpected keyword argument %r" % unexpected)
    if label_text is None:
        label_text = ""
    normalized = _tree_items(items)
    initial = None if selected is None else str(selected)
    session = _require_session()
    widget_key = session.key("tree", key, label_text)
    state = _state(session.panel)
    if widget_key not in state:
        state[widget_key] = initial
    current = state[widget_key]
    if current is not None:
        current = str(current)
    _register_callback(session.panel, widget_key, on_select)
    widget = {
        "type": "tree",
        "key": widget_key,
        "label": str(label_text),
        "items": normalized,
        "value": current,
    }
    session.add(widget)
    return Handle(session.panel, widget_key, "tree", current, True)


# ---- panel context -----------------------------------------------------------


class NodeRef(dict):
    """A scene node exposed to panel code.

    Keys and attributes both work: ``node.path`` and ``node["path"]`` are the
    same value.  Comparing to a string compares the node path.
    """

    def __getattr__(self, name):
        if name in self:
            return self[name]
        raise AttributeError(name)

    def __eq__(self, other):
        if isinstance(other, str):
            return self.get("path") == other
        return dict.__eq__(self, other)

    def __ne__(self, other):
        return not self.__eq__(other)

    __hash__ = None

    def __str__(self):
        return str(self.get("path", ""))

    def __repr__(self):
        return "NodeRef(%r)" % self.get("path", "")


def _record(kind, value):
    global _ACTIVE_EFFECTS
    if _ACTIVE_EFFECTS is None:
        raise RuntimeError("panel context helpers run inside a panel build or callback")
    if kind == "select":
        _ACTIVE_EFFECTS["select"] = list(value)
    else:
        _ACTIVE_EFFECTS[kind].append(value)


def _require_context():
    if _ACTIVE_CONTEXT is None:
        raise RuntimeError("no Python panel context is active")
    return _ACTIVE_CONTEXT


class PanelContext:
    """The scene context handed to ``build_fn(ctx)`` and callbacks."""

    def __init__(self, data):
        data = data or {}
        self.scene_path = str(data.get("scene_path") or "")
        try:
            self.frame = float(data.get("frame", 1.0))
        except (TypeError, ValueError):
            self.frame = 1.0
        nodes = []
        for raw in data.get("nodes") or []:
            path = raw.get("path", "")
            if path in ("/", "/obj", ""):
                continue
            nodes.append(NodeRef(raw))
        self.nodes = nodes
        self._by_path = {node.path: node for node in nodes}
        current_path = data.get("current_node")
        self.current_node = self._node_for(current_path)
        selected = []
        for path in data.get("selected_nodes") or []:
            node = self._node_for(path)
            if node is not None:
                selected.append(node)
        self.selected_nodes = selected
        self._pending = {"params": [], "status": [], "select": []}

    def _node_for(self, path):
        if not path:
            return None
        path = str(path)
        if path in self._by_path:
            return self._by_path[path]
        if not path.startswith("/"):
            path = "/obj/" + path
            if path in self._by_path:
                return self._by_path[path]
        name = path.rstrip("/").rsplit("/", 1)[-1]
        return NodeRef({"path": path, "name": name, "kind": "", "type": "", "type_name": "", "params": {}, "display": False})

    @property
    def current_path(self):
        return self.current_node.path if self.current_node is not None else None

    @property
    def selected_paths(self):
        return [node.path for node in self.selected_nodes]

    def set_parameter(self, node, name=_MISSING, value=_MISSING):
        """Set a node parameter.  Accepts (node, name, value) or (name, value)."""
        if value is _MISSING and name is not _MISSING:
            value = name
            name = node
            node = self.current_node
        elif value is _MISSING:
            raise TypeError("set_parameter needs node, parameter name and value")
        path = _node_path(node)
        if not path:
            raise ValueError("no node is selected for set_parameter")
        if not isinstance(name, str) or not name:
            raise ValueError("parameter name must be a non-empty string")
        converted = _param_value(value)
        effect = {"path": path, "name": name, "value": converted}
        if _ACTIVE_EFFECTS is not None:
            _ACTIVE_EFFECTS["params"].append(effect)
        else:
            self._pending["params"].append(effect)
        return True

    def set_status(self, message):
        """Write a message to the Stream status bar."""
        effect = str(message)
        if _ACTIVE_EFFECTS is not None:
            _ACTIVE_EFFECTS["status"].append(effect)
        else:
            self._pending["status"].append(effect)
        return None

    status = set_status
    message = set_status
    show_status = set_status
    set_status_bar = set_status

    def select_node(self, node=None):
        path = _node_path(node if node is not None else self.current_node)
        if path is None:
            raise ValueError("select_node needs a node")
        _record("select", [path])
        return None

    def select_nodes(self, nodes):
        paths = []
        for node in nodes or []:
            path = _node_path(node)
            if path:
                paths.append(path)
        _record("select", paths)
        return None

    def clear_selection(self):
        _record("select", [])
        return None

    select = select_node
    set_selected = select_node


def context():
    """Return the context of the panel that is currently building."""
    return _ACTIVE_CONTEXT


current_context = context


def set_parameter(node, name, value):
    return _require_context().set_parameter(node, name, value)


def set_status(message):
    return _require_context().set_status(message)


def status(message):
    return _require_context().set_status(message)


def select_node(node):
    return _require_context().select_node(node)


# ---- Rust bridge -------------------------------------------------------------


def _build(panel_name, context_json):
    if panel_name not in _ENTRIES:
        return json.dumps(
            {"ok": False, "error": "Python panel %r is not loaded" % panel_name}
        )
    if panel_name in _ERRORS:
        return json.dumps({"ok": False, "error": _ERRORS[panel_name]})
    builder = _BUILDERS.get(panel_name)
    if builder is None:
        error = _ENTRIES[panel_name].get("error") or "Python panel %r has no build function" % panel_name
        return json.dumps({"ok": False, "error": error})
    try:
        context_data = json.loads(context_json or "{}")
    except (TypeError, ValueError):
        context_data = {}
    ctx = PanelContext(context_data)
    session = _Session(panel_name, ctx)
    global _ACTIVE_SESSION, _ACTIVE_CONTEXT, _ACTIVE_EFFECTS
    old_session, old_context, old_effects = _ACTIVE_SESSION, _ACTIVE_CONTEXT, _ACTIVE_EFFECTS
    _ACTIVE_SESSION = session
    _ACTIVE_CONTEXT = ctx
    _ACTIVE_EFFECTS = session.effects
    try:
        _call_build(builder, ctx)
    except BaseException:
        error = traceback.format_exc()
        if not error or error == "NoneType: None\n":
            error = "Python panel %r failed" % panel_name
        _ERRORS[panel_name] = error
        return json.dumps({"ok": False, "error": error})
    finally:
        _ACTIVE_SESSION = old_session
        _ACTIVE_CONTEXT = old_context
        _ACTIVE_EFFECTS = old_effects
    return json.dumps(
        {
            "ok": True,
            "widgets": session.widgets,
            "effects": session.effects,
            "error": None,
        }
    )


def _event(panel_name, key, value_json, context_json):
    if panel_name not in _ENTRIES:
        return json.dumps(
            {"ok": False, "error": "Python panel %r is not loaded" % panel_name}
        )
    if panel_name in _ERRORS:
        return json.dumps({"ok": False, "error": _ERRORS[panel_name]})
    try:
        value = json.loads(value_json)
    except (TypeError, ValueError):
        value = value_json
    try:
        context_data = json.loads(context_json or "{}")
    except (TypeError, ValueError):
        context_data = {}
    ctx = PanelContext(context_data)
    effects = {"params": [], "status": [], "select": []}
    global _ACTIVE_SESSION, _ACTIVE_CONTEXT, _ACTIVE_EFFECTS
    old_session, old_context, old_effects = _ACTIVE_SESSION, _ACTIVE_CONTEXT, _ACTIVE_EFFECTS
    _ACTIVE_SESSION = None
    _ACTIVE_CONTEXT = ctx
    _ACTIVE_EFFECTS = effects
    error = None
    try:
        _state(panel_name)[key] = value
        callback = _CALLBACKS.get((panel_name, key))
        if callback is not None:
            _invoke(callback, value, ctx)
    except BaseException:
        error = traceback.format_exc()
        if not error or error == "NoneType: None\n":
            error = "Python panel %r callback failed" % panel_name
        _ERRORS[panel_name] = error
    finally:
        _ACTIVE_SESSION = old_session
        _ACTIVE_CONTEXT = old_context
        _ACTIVE_EFFECTS = old_effects
    return json.dumps(
        {"ok": error is None, "error": error, "effects": effects}
    )
