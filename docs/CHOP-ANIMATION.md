# CHOPs and animation depth

Stream's CHOP network now carries animation work: sample-and-hold segments,
a first or second order Lag, a Spring and a Trigger, Expression channels over
a complete expression language, exported channels that drive SOP node
parameters and `/obj` object parameters, a bake-to-keys path, and an
Animation Editor with key lists, tangents and timeline range controls.

Source: `src/chop.rs` (engine, nodes, exports, bake), `src/expr.rs`
(expression language), `src/anim.rs` (keys, tangents, interpolation),
`src/panes.rs` (Animation Editor and CHOP Network pane), `src/graph.rs`
(export targets, bake, key lookup), `src/main.rs` (`stream chop` flags and
MCP tools). Docs scene: `chop-animation` (`--ui-shot chop-animation`, browser
`?pane=chop-animation`).

## CHOP nodes added and extended

| Node | Inputs | Values | What it does |
| --- | --- | --- | --- |
| Wave | none | Shape, Amplitude, Period (s), Phase, Offset | New Shape **Sample & Hold**: one deterministic random value in -1..1 per period, held flat until the next period starts. |
| Lag | input | Lag (s), Gain, Order (First/Second), Initial | First order is the classic `y += (x - y) * min(1, dt / lag)` filter. Second order runs two first order poles in series for a smoother, S shaped response. `Initial` starts the filter at that value instead of 0. |
| Spring (new) | input | Spring constant, Damping, Mass, Initial value | A real spring-damper that chases its input: `m x'' = k (input - x) - c x'`. Semi-implicit Euler with enough substeps that `h * sqrt(k / m) <= 1/16`, so every allowed stiffness and damping is stable. A light spring overshoots and rings; heavy damping settles without overshoot; zero stiffness holds its initial value. |
| Trigger | input | Threshold, Hold, Hysteresis, Edge | Edge is Rising (default), Falling or Both. The node fires when the input crosses the threshold in that direction and holds the output at 1 for `Hold` samples. After firing it must leave the band `Threshold +/- Hysteresis` before it can fire again. Zero hysteresis keeps the original crossing rule. |
| Expression (new) | input (optional) | Channels (expression text) | One `name = expression` line per output channel. Every line is evaluated at every sample with the input channels available by name or `ch("name")` and the sample variables below. Input channels are resampled onto the network grid first. A syntax or evaluation error names the line, the channel and the sample. |
| Animation | none | Keyframes (`node.parameter`) | Samples the node's own keyframes, now with the key's optional tangent slopes and the Hold, Smooth, Linear and Bezier modes. |

All older nodes (Constant, Noise, LFO, Math, Slope, Limit, Merge, Channel
Rename, Switch, Resample, VEX, Export) work as before. New values are appended
after the old ones, so a saved graph with a two value Trigger or a two value
Lag keeps its old behaviour (Rising edge, zero hysteresis, first order, zero
initial value).

### Sample and hold

A **Hold** segment keeps a value flat until the next key or sample. Two places
hold values:

- `Interpolation::Constant` (labelled **Hold** in the Animation Editor) on a
  key: the curve returns the left key's value for the whole segment and steps
  exactly at the next key's frame. Keys after it are unaffected.
- The Wave and LFO **Sample & Hold** shape: the generator picks one value per
  period and holds it for the whole period, so the output is a staircase of
  flat random steps.

## The expression language

`src/expr.rs` is shared by parameter expressions and the Expression CHOP. It
tokenizes, parses into a small tree and then evaluates the tree, so errors
carry the column of the mistake and `?:`, `&&` and `||` evaluate lazily.

- **Numbers:** integers, decimals, `1.5e-3`.
- **Operators:** `+ - * / % ^` (also `**`), unary `- + !`, comparisons
  `< <= > >= == !=`, logic `&& ||`, and `cond ? a : b`. `^` binds tighter than
  unary minus, so `-2 ^ 2` is -4; `2 ^ 3 ^ 2` is 512.
- **Constants and names:** `pi`, `e`, and any spare parameter or CHOP channel
  name. A bare name is looked up in the CHOP inputs (inside an Expression
  node), then spare parameters, then published channels.
- **Variables:** `$F` and `$FF` (timeline frame), `$T` and `$TIME` (seconds;
  parameter expressions use frame / 24, CHOP expressions use sample time),
  `$I` and `$C` (sample index), `$NC` (sample count), `$V` (sample rate in
  samples per second).
- **Channel reference:** `ch("name")` and `chs("name")` read an input channel,
  a spare parameter or a published CHOP channel.
- **Functions:** `sin cos tan asin acos atan atan2 sinh cosh tanh abs floor
  ceil round trunc fract sign sqrt cbrt exp log log10 log2 min max pow mod
  hypot clamp lerp mix smoothstep step fit radians degrees noise random rand`.
  `noise(x)` or `noise(x, y)` is smooth Perlin noise in -1..1; `random(seed)`
  is a deterministic value in 0..1; `fit(x, oldMin, oldMax, newMin, newMax)`
  remaps and clamps; `smoothstep(edge0, edge1, x)` clamps to 0..1.
- **Diagnostics:** an empty expression, an unknown variable or function, a bad
  argument count, a missing `)` or `:`, division by zero, a non-finite result
  and an unused trailing token are all reported with a readable message and
  column. `validate(source)` checks syntax without evaluating.

Parameter expressions keep the old behaviour: `hou.` and `chs(` expressions
still fall back to the Python runtime, and `python:` is still stripped.

## Exporting channels to SOP and OBJ parameters

An Export CHOP node has an optional **channel name** (the node's name field)
and a **target** in its text field. The target is:

```text
node.parameter            any node by title, in this network or a subnet
node.parameter.x          one component of a vector or colour parameter
/obj/object.parameter     a top level object node (ObjXform, ObjMerge, ObjGeo...)
/obj/object.parameter.y
/obj/group/node.parameter a node inside a subnet at /obj/group
```

The target is validated before it is written: the node must exist, the
parameter must exist on its definition (by label, ignoring case and spaces, or
by index) and a `.x`, `.y` or `.z` suffix is only accepted on a vector or
colour parameter. Exporting does not change the stored parameter: at cook time
the graph resolves the node's values, then applies every matching binding for
the current frame. Deleting the Export node or running `--unexport` restores
the parameter immediately. A baked export that names a node or parameter that
later disappears reports a cook error (`CHOP Export ...`) on the CHOP Network
node instead of failing silently.

Two objects with the same child node title no longer collide when the target
is qualified with `/obj/object`: the graph tracks each network's object path
and only applies the binding in the matching network. Unqualified
`node.parameter` targets keep their old "match by title anywhere" meaning.

## Baking channels to keys

`stream chop --bake`, the MCP tool `stream_chop_bake` and the CHOP Network
pane's **Bake to keys** section write a channel into keyframes on a target
parameter:

- one key is written for every timeline frame from the network's Start frame
  to its last sample frame;
- the value at each frame is the channel's own sample at that frame, so the
  baked curve evaluates back to the channel at every frame;
- the interpolation mode (`hold`, `linear`, `smooth` or `bezier`) is written
  on every key;
- without `.x/.y/.z` a vector parameter receives the curve on all three
  components, matching the scalar export;
- existing keys on that parameter channel are replaced; other channels are
  untouched.

The keys live on the target node in the scene (`node.anim`), so they save,
reopen and export with the scene.

## The Animation Editor pane

The **Animation Editor** pane (`Pane::AnimationEditor`) now edits keys as well
as drawing them:

- **Timeline range:** Start and End fields set the playbar range; **Fit** sets
  the range to the selected node's keys plus two frames of padding.
- **Channel list:** every animated channel of the selected node, with its
  key count and colour. Click a channel to select it. A vector parameter
  (Translate, Scale, a colour, any parameter with X, Y and Z components) whose
  components are animated appears as one **Label (vector)** channel: its
  vector keys are the frames where any component has a key.
- **Key list:** every key of the channel with its frame and value; a vector
  key shows its X Y Z value. Click a key to select it. **+ Key** adds a key at
  the playhead (a vector key for a vector channel), **Delete key** removes the
  selected key (all three components of a vector key), and **◀ Key** /
  **Key ▶** step between keys.
- **Key editor:** Frame (moves the key, refusing to land on another key),
  Value, interpolation mode chips (**Smooth**, **Hold**, **Linear**,
  **Bezier**), and In/Out tangents. Each tangent has an **Auto** checkbox:
  Auto uses the Catmull-Rom slope of the neighbouring keys; unchecking stores
  an explicit slope in value units per frame. A vector key edits X, Y and Z
  in three value fields, applies the interpolation mode to every component
  key at that frame, and has **X Y Z** axis chips that choose which component
  the In/Out tangents (and the canvas tangent handles) edit; a component with
  no key at the frame can be keyed with **Key axis**.
- **Curve canvas:** draws every channel's curve with the playhead, keys as
  diamonds and the selected key highlighted. A selected vector channel draws
  its three component curves (X red, Y green, Z blue) with the shared key
  frames as diamonds. Click a key to select it, drag a key to change its frame
  (snapped to whole frames; a vector key drags all three components) and the
  grabbed component's value, click empty space to move the playhead. For a
  selected **Bezier** key the incoming and outgoing tangent handles are drawn
  on the canvas; dragging a handle sets that tangent's slope, and dragging a
  handle on a non-Bezier key switches the key to Bezier.
- Edits write straight back into the node's keys and mark the scene changed, so
  undo/redo and scene save treat an animation edit like any other edit.

The **CHOP Network** pane keeps its channel viewer, node editor and export
list, and adds the **Bake to keys** section (target, channel name, mode, Bake
button, status line).

## CLI

`stream chop` keeps its existing flags and adds:

```text
stream chop scene.json --net motion --bake sway.Translate.x --channel sway_x --interp linear --save
stream chop scene.json --net motion --bake /obj/boom.Translate.y --channel lift --interp hold --save
```

- `--bake TARGET` bakes a channel into keys on `TARGET` (`node.parameter`,
  `node.parameter.x`, or `/obj/object.parameter[.x]`); it needs the CHOP
  network to have an output channel and a valid target.
- `--channel NAME` selects the output channel to bake (default: the first).
- `--interp smooth|linear|hold|bezier` selects the key mode (default linear).
- `--save` writes the scene back with the baked keys and the channel snapshot.

Every error (no CHOP Network, unknown channel, bad target, unknown
interpolation) is reported with a non-zero exit and a message naming the
problem.

## MCP

| Tool | Arguments | Result |
| --- | --- | --- |
| `stream_chop_bake` | `net`, `channel`, `target` (or `node` + `param`), `interp`, optional `frame` | Bakes the channel into keys on the target and reports how many keys and channels were written. Use `stream_save` to persist the scene. |

The existing `stream_chop_list`, `stream_chop_cook`, `stream_chop_eval`,
`stream_chop_export` and `stream_chop_unexport` tools keep their contracts;
export targets now also accept the qualified `/obj/object.parameter` form.

## Browser and desktop

The CHOP engine, expression language, keyframe curves, export bindings and the
Animation Editor are the same Rust code on desktop and in the browser build.
The browser has no local file system, so `stream chop --save` and the MCP
tools are desktop entry points; in the browser the scene export/import uses the
normal browser save dialog and the keys and graph travel inside the scene JSON.

## Worked example

The docs scene `chop-animation` builds:

- a Torus `ring` feeding a Transform `sway`. `sway` has three **Bezier** keys
  on Translate Y (frames 1, 12 and 24) with explicit tangents, and its
  Translate X is exported from a CHOP channel;
- a Box `cube` feeding an ObjXform `boom`. The object's Translate Y is exported
  from a second CHOP channel;
- a CHOP Network `motion`: Wave (sine, 1 s) -> Lag (second order, 0.14 s) ->
  Expression (`sway_x = lagged * 0.62` and `lift = 0.22 + 0.22 * (0.5 + 0.5 *
  sin($T * 6.2832))`) -> two Export nodes (`sway.Translate.x` and
  `/obj/boom.Translate.y`);
- a Merge `show` combining the ring and the cube for display.

Selecting `sway` puts its Bezier keys and tangent handles in the Animation
Editor and its exported X in the Parameters pane's CHOP Exports card. At frame
7 the ring has moved +0.36 in X and the cube has risen from Y 0.33 to 0.44,
while the stored parameters (`sway` Translate X = 0, `boom` Translate Y = 0.2)
stay untouched.

## Tests

- `src/expr.rs`: arithmetic and precedence, the whole function set, logical
  and conditional evaluation (including lazy branches), `$I/$C/$NC/$V` and
  input channel reads in a CHOP sample context, error messages with columns.
- `src/anim.rs`: smooth/linear/hold, Hermite Bezier with auto and manual
  tangents, tangent editing and reset, key move/retime/neighbour lookup.
- `src/chop.rs`: Sample & Hold wave, Spring overshoot/settle/damping,
  second-order Lag and initial value, Trigger edges/hysteresis/hold,
  Expression channels and errors, keyframe interpolation modes, `bake_keys`
  round trip.
- `src/chop_scenarios.rs`: every CHOP node (now 18) makes finite samples;
  existing scenario files still pass; new `spring_expression.json`.
- `src/app.rs`: the `chop-animation` docs scene test checks the Translate
  vector channel (three shared vector keys, nine component keys) and Bezier
  tangents, the exported channels at frames 1 and 7 on the SOP Transform and
  the ObjXform, and that the stored parameters stay untouched.
- `tests/chops.rs`: CLI bake, MCP `stream_chop_bake`, and export of a qualified
  `/obj/...` target.

## Limits

- Vector keys group the three component keys of one vector parameter for
  editing; the scene still stores three scalar channels (`index * 4 + 0..2`),
  and a vector key exists at every frame where any component has a key. CHOP
  network channels, Expression channels, VEX CHOP channels and bake output
  stay scalar per channel; there is no vector-valued CHOP channel in a
  network.
- The Animation Editor edits one node's channels at a time; there is no
  multi-node dope sheet, key copy/paste between nodes, or animation layer
  stack yet.
- Bake writes one key per timeline frame; subframe channels and very long
  ranges (more than 100,000 frames) are not sampled.
- The baked curve's samples match the channel at whole frames. When the
  channel rate differs from the timeline FPS, fractional frames interpolate
  between the baked keys.
- Expression channels and VEX CHOP channels are scalar per line; there are no
  array or string channels.
- Export validation happens against the graph it is set in and again at cook
  time with a cook error; it does not scan Python-defined parameters.
