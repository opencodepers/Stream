# The CHOP network

A CHOP network in Houdini is a graph of channel operators: every node carries
channels, and a channel is a signal over time instead of one number. Stream now
has that as one SOP node, in `src/chop.rs`. It follows the same shape as the DOP,
POP, FEM and VOP networks: one node, its settings, a graph, and a pane.

The network is also the bridge between the timeline and a parameter. Its output
channels are published after every cook, and a parameter expression such as
`ch("wave")` reads the sample at the current frame. So a wave can move a
transform, and the timeline and the channel graph are one system.

## The node

**CHOP Network**, `NodeKind::ChopNetwork`, one input:

- input 0: geometry to pass through. A CHOP network makes channels, not geometry,
  so the input goes straight out unchanged. Connect it when the network sits in a
  chain and you want the chain to continue past it.

Parameters, in sheet order:

| Parameter | Meaning |
| --- | --- |
| Name | The network name; published channels carry it |
| Sample rate | Samples per second, 24 by default |
| Samples | How many samples the network covers, 240 by default |
| FPS | Frames per second of the timeline that reads the channels |
| Start frame | The frame of sample 0 |
| CHOP graph | The graph itself, as JSON |

240 samples at 24 Hz is ten seconds. The graph is one text parameter, so a scene
saves and reopens it with everything else.

## The channels

A channel is a name, a sample rate and an array of samples:

```json
{
  "nodes": [
    { "id": 1, "kind": "Wave", "name": "wave", "inputs": [], "values": [0, 2, 1, 0, 0] },
    { "id": 2, "kind": "Lag", "name": "", "inputs": [1], "values": [0.1, 1] }
  ],
  "output": 2
}
```

- `id` is the node number, unique in the graph.
- `kind` is the node type: `Wave`, `Lag`, and so on.
- `name` is the channel name the node gives its output. An empty name means a
  generator uses its kind's name and a filter keeps the name of the channel it
  filtered.
- `inputs` has one entry per input, in socket order: the id of the node that
  feeds it, or `null`.
- `values` holds the node's own numbers. What they mean depends on the kind.
- `text` is the keyframe source of an Animation node, written `node.parameter`.
- `vex` is the VEXpression of a VEX node, run once per sample.
- `channels` is the channel declaration line of a VEX node, for example
  `float out1 = sin($T * 6.2832);`.
- `output` is the node whose channels leave the network. The last node by
  default.

A channel rate belongs to the channel, not to the network, so a Resample node
gives its output a different rate. Sample `i` sits `i / rate` seconds after the
start frame, and frame `f` reads sample `round((f - start) / fps * rate)`.

The graph is compiled once per cook into a topological order and then run for
every node over the whole sample range. A wire that would make a loop is refused,
and the graph reports a loop instead of cooking.

## The nodes

| Node | Inputs | Values | What it does |
| --- | --- | --- | --- |
| Constant | none | Value | One channel that holds the value |
| Wave | none | Shape, Amplitude, Period, Phase, Offset | Sine, square, triangle, saw or sample-and-hold at the period in seconds |
| Noise | none | Amplitude, Frequency, Seed, Offset | Smooth deterministic noise from the seed |
| Math | input, b | Operation, A, B, Min, Max | Add, multiply, sine, clamp, or fit the input's own range to Min..Max |
| Lag | input | Lag (s), Gain, Order, Initial | First or second order filter that starts at rest (or Initial) |
| Spring | input | Spring constant, Damping, Mass, Initial value | Spring-damper chasing the input with stable substeps |
| Slope | input | Scale | Difference between neighbours times the rate |
| Trigger | input | Threshold, Hold, Hysteresis, Edge | 1.0 for Hold samples on a rising, falling or either threshold crossing, re-armed after leaving the hysteresis band |
| Expression | input (optional) | Channels | `name = expression` lines evaluated per sample over the expression language |
| Merge | a, b | none | Both inputs' channels, in order |
| Switch | a, b, index | none | Per sample, `b` when the index is 0.5 or more, else `a` |
| Resample | input | Rate, Samples | Linear interpolation onto a new rate and count |
| Animation | none | Keyframes | Samples from the app's own keyframes, eased |
| VEX | input (optional) | VEXpression, Channel declaration | Runs VEX once per sample with `$T`, `$FF`, `$C`, `$NC`, `$V`; reads input channels by name and modifies, adds or replaces channels |

Numbers worth knowing:

- A square wave is +1 when the sine is zero or more, and -1 below it.
- A triangle is `2/pi * asin(sin(2 pi t / period))`, so it peaks with the sine.
- Lag uses one step of `1/rate` seconds: `y += (x - y) * min(1, step / lag)`.
  It starts at rest, so a step input ramps up instead of jumping.
- A slope is in units per second, so `(x[i] - x[i-1]) * rate`.
- A trigger fires once per crossing, then holds for the given samples. Edge picks Rising, Falling or Both and Hysteresis widens the band the input must leave before it can fire again. See `docs/CHOP-ANIMATION.md` for the full expression language, Spring, sample-and-hold segments, export bindings and the Animation Editor.
- Fit Range maps the input channel's own lowest and highest sample onto Min and
  Max, so it normalises whatever it is given.
- VEX declares its output channels in the Channel declaration line, such as
  `float out1 = sin($T * 6.2832);`. The VEXpression runs once per sample. Input
  channels are read by bare name, `$name` or `ch("name")`; the output keeps
  input channels in order and appends declared channels, with a declared name
  that matches an input replacing it. See `docs/VEX.md` for the variables and a
  full example.

## Driving a parameter

Every channel of the output node is published after a cook, and a parameter
expression reads it with the channel reference that already existed:

```
ch("wave")
```

`ch("name")` reads a published channel first, then a spare parameter with that
name. A bare name works too: `wave * 2`. Only `hou.` and `chs()` still need the
Python runtime.

The graph cooks before any node resolves a parameter, so the cook order does not
matter: the CHOP node does not have to be upstream of the node it drives. The
channel is read at the frame of the cook, so two frames give two results.

A scalar expression fills every component of a vector parameter. To move a
transform in X only, write the channel into a spare parameter and use
`ch("px")` on a scalar field, or drive one component at a time.

## Keyframes

An Animation node takes a keyframe source written `node.parameter`, for example
`box1.Size`. The network reads that node's own animation curve, using the
parameter's label or its index, and samples it at the network's rate with the
app's smoothstep ease. So a channel graph and the playbar share one set of keys;
there is no second animation system to keep in step.

## The pane

The **CHOP Network** pane (`Pane::ChopNetwork`), beside the other network tabs in
the lower dock. A channel graph is play-free: it cooks over its whole range at
once, so there is no transport bar.

- the last cook as a line: nodes, steps, channels, samples, frame range, rate and
  time,
- one line per channel: its name, its sample count, its rate, whether it is
  constant, bipolar or rising, and its first three values,
- the first 32 samples of the first channel as numbers,
- the node list: one row per node with its wires and its channel name; click a
  row to select it,
- the selected node's type and channel name, a keyframe field for an Animation
  node, VEXpression and Channel declaration fields plus a `No error` or error
  line for a VEX node, one menu per input, and its own values as numbers or menus,
- an add node menu with all twelve types, and a delete button,
- the output node menu,
- every published channel, so you can see the exact names `ch()` will find.

Edits are written straight back into the node's graph parameter.

## Tests

Twelve unit tests in `src/chop.rs` and two tests in `src/chop_scenarios.rs` cover
the nodes, the graph, the wires, the export, the bind to the timeline, the VEX
node and the errors. The scenario runner reads every `tests/chop/*.json` file, so adding a case
is adding a file.

| File | Proves |
| --- | --- |
| `wave_shapes.json` | sine, square and triangle peaks, troughs and period |
| `math_fit.json` | add, multiply, clamp and fit range against hand values |
| `lag_slope_trigger.json` | the lag filter `1-(23/24)^n`, its slope `(23/24)^n`, and the trigger pulse at the crossing sample |
| `merge_switch.json` | merge order and a per sample switch |
| `resample.json` | a new rate of 12 Hz with 13 samples |
| `noise_seeded.json` | the same seed repeats bit for bit and the curve is smooth |
| `animation_keys.json` | samples of the app's own keyframes, at the hand computed ease |
| `export_channel.json` | `ch("wave")` returns the sample at the frame; a missing name is an error |
| `vex_chop.json` | VEX declares channels, reads `$T`, `$C`, `$NC`, modifies the input `wave`, reads `$wave` and `ch("wave")` |
| `two_frames.json` | a wave into a Transform's Translate, cooked at frames 1 and 12, moves the points by the hand computed sine |
| `cycle_error.json` | a loop is reported instead of cooked |
| `unknown_node.json` | an unknown node type is named in the error |

The two frame test is the real one: it builds a scene with a Grid, a Transform
whose Translate carries `ch("wave")` and a CHOP Network with a two unit wave, then
cooks at frame 1 and frame 12. At frame 1 the wave is 0, so nothing moves. At
frame 12 the wave is `2 sin(2 pi * 11/24) = 0.517638`, and the first point moves
by that amount on all three axes, which is what a scalar expression on a vector
parameter does. The two cooks give two different geometries.

## Measured numbers

Release build, this laptop, `--chop-bench`: a ten node graph with four channels
(`wave`, `rate`, `pulse`, `triangle`) at 240 samples, three runs.

| What | Time |
| --- | --- |
| One cook of the whole graph | 0.08-0.11 ms |
| 100 full cooks | 3.75-4.69 ms, 0.038-0.047 ms per cook |
| 100 frame lookups of a published channel | 0.08-0.10 ms, about 0.001 ms per frame |

A cook is a thousand times cheaper than a mesh cook of the same size, so reading
a channel per frame is free next to the geometry that follows it.

## What the CHOP network still cannot do

- Eighteen nodes. There is no Count, Shift, Trim, Cycle, Sequence, Sort,
  Record, Logic, Filter, Audio, Device, Keyboard, Mouse or subnetwork node,
  and no spreadsheet over whole channel collections. The Animation Editor edits
  one node's keys at a time (see `docs/CHOP-ANIMATION.md`).
- No audio, no MIDI or OSC input, and no device or mocap input.
- No animation layers: there is one set of channels, not weighted layers with
  their own keys.
- Published channels are keyed by the network's Name field. Two networks that
  publish the same channel name collide, and the first one in the table answers
  while the other is ignored without a warning.
- Exported parameters are rebuilt by the next cook and are not stored as scene
  state, though baked keys are. An Export node whose target disappears reports
  a cook error on its CHOP Network.
- A channel drives a parameter, and can be baked into keyframes, but there is
  no CHOP that records a parameter over time.
- No constraints, no CHOP for parents, blends or look-at.
- The graph is a JSON text parameter, not a wire canvas. The pane wires it with
  menus and rows.
- A network cooks over its whole sample range every cook. There is no partial
  update, no cache between frames and no lazy evaluation of one sample.
- Channels are scalar. There is no vector or matrix channel, so a CHOP cannot
  drive a whole vector parameter as one value; exports and bake apply one scalar
  to a whole vector when no `.x/.y/.z` suffix is given.
