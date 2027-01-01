# CHOPs — channel operators

A CHOP Network is a node graph that cooks **channels**: named float curves
sampled at a fixed rate over the scene's frame range. Channels evaluate on the
timeline, graph in the CHOPs pane, save in the scene JSON, and can drive node
parameters through Export nodes.

Source: `src/chop.rs` (engine), `src/graph.rs` (scene scene helpers),
`src/panes.rs` (`chop_network` pane), `src/main.rs` (`stream chop`, MCP tools),
`src/hou.py` (`hou.ChopNet`), `tests/chops.rs`.

## Nodes

| Node | Parameters | What it does |
| --- | --- | --- |
| Constant | Value | A flat channel with one value. |
| Wave | Shape (Sine, Square, Triangle, Saw, Sample & Hold), Amplitude, Period (s), Phase, Offset | A periodic waveform across the network sample range. Phase is in turns; period is in seconds. Sample & Hold repeats one random value per period. |
| Noise | Amplitude, Frequency, Seed, Offset | Seeded smooth 1D noise. |
| LFO | Shape (Sine, Square, Triangle, Saw), Frequency (Hz), Amplitude, Offset, Phase | A low frequency oscillator; frequency is in hertz rather than period in seconds. |
| Math | Operation (Add, Multiply, Sine, Clamp, Fit Range), A, B, Min, Max | Channel math. Add/Multiply use the second input or B; Clamp uses Min/Max; Fit Range remaps the input range to Min..Max. |
| Lag | Lag (s), Gain, Order (First order, Second order), Initial | One or two pole lag filter starting at rest or at Initial. |
| Spring | Spring constant, Damping, Mass, Initial value | A spring-damper that chases its input, integrated with enough substeps to stay stable. |
| Trigger | Threshold, Hold, Hysteresis, Edge (Rising, Falling, Both) | Fires for Hold samples on a threshold crossing and re-arms after the input leaves the hysteresis band. |
| Expression | Channels (`name = expression` lines) | Channels from the expression language; input channels are read by name or ch("name") and $I, $C, $NC, $V, $FF, $T describe the sample. See `docs/CHOP-ANIMATION.md`. |
| Limit | Min, Max | Clamps every sample. |
| Channel Merge | (two inputs) | Concatenates the channels of both inputs. |
| Channel Rename | Node name | Renames the input channel (or every channel as name, name2, ...). |
| Export | Node name (optional channel), Text target `node.parameter[.x/.y/.z]` | Feeds an input channel to a parameter export and passes the channel through. |

The older channel operators are still in the same library: Slope, Trigger,
Switch, Resample, Animation, VEX and the plain Merge.

## Timeline evaluation and the pane

Samples are stored at the network's **Sample rate** (Hz) over **Samples**
samples starting at **Start frame**, mapped onto frames with **FPS**. A channel
returns the sample nearest a frame, holding the first and last sample outside
the range.

The CHOPs pane shows:
- the network graph and add-node menu,
- the selected node's parameters,
- a **Channels** viewer that graphs every output channel as a coloured curve
  with a frame cursor, a legend with the current sample value, and the sample
  range,
- the channel list (name, sample count, rate, range, value) and any parameter
  exports published by the last cook.

The Channels snapshot is written to scene JSON under `channels`:

```json
{
  "channels": {
    "motion": {
      "name": "chop",
      "rate": 24.0,
      "fps": 24.0,
      "start": 1.0,
      "channels": [{"name": "sine", "rate": 24.0, "samples": [0.0, 0.2588]}],
      "exports": [{"target": "ring.radius", "channel": "sine"}]
    }
  }
}
```

A network's graph itself (nodes, wires, values and targets) lives in the
`CHOP graph` parameter of its CHOP Network node.

## Exporting to parameters

An Export node has an optional **channel name** (node name field) and a target
in its `text` field, written `node.parameter` or `node.parameter.x`/`.y`/`.z`.
A target can also be qualified with a network path: `/obj/object.parameter`
names a top level object node (ObjXform, ObjMerge, ObjGeo and the rest) and
`/obj/group/node.parameter` names a node inside a subnet, so two objects with
the same child title do not collide. Targets are validated when the Export node
is added: a missing node, unknown parameter or `.x/.y/.z` on a non-vector
parameter is refused with a message naming the problem.
At each cook every Export node collects its channel into a binding. When the
graph evaluates a node at a frame, the binding takes over the target parameter
on a resolved copy of the node's values:

- the stored parameter value is never changed;
- removing the Export node (or `--unexport`) immediately gives the parameter
  back its own value;
- a component suffix drives just that x/y/z component of a vector or colour;
- the Parameters pane shows a **CHOP Exports** card naming the channel and its
  value each frame, so you can see the parameter is exported.

## CLI

```
stream chop scene.json --list
stream chop scene.json --net motion --eval 7
stream chop scene.json --net motion --eval 7 --channel sine
stream chop scene.json --export box1.size.x --channel sine --save
stream chop scene.json --unexport box1.size.x --save
```

`--net` selects a CHOP Network by node title or Name parameter (the first
network with no `--net`). `--list` prints channels with sample count, range and
current value. `--eval <frame>` prints `channel = value`; `--channel` filters.
`--export` validates the target node and parameter, appends an Export node
wired to the current output, and `--unexport` removes matching Export nodes
(omit the target or use `--unexport all` to remove every Export in the network).
`--save` writes the scene including its `channels` snapshot.

## MCP

| Tool | Arguments | Result |
| --- | --- | --- |
| `stream_chop_list` / `stream_chop_cook` | `net`, `frame` | Channel lines with sample count, rate, range, value and exports. |
| `stream_chop_eval` | `net`, `frame`, `channel` | `name = value` at the frame. |
| `stream_chop_export` | `net`, `target` or `node` + `param`, `channel`, `frame` | Appends an Export node and returns each export's value. |
| `stream_chop_unexport` | `net`, `target` (or omit for all) | Removes matching Export nodes. |

Open a scene with `stream_open`, call the tools, then `stream_save` to persist
the graph and channel snapshot.

## Python: `hou.ChopNet`

```python
import hou

chop = hou.ChopNet('/obj/motion')
chop.channelNames()              # ('sine', 'pulse', 'offset')
chop.channels()                  # same tuple
chop.channel('sine').samples()   # tuple of floats
chop.channel('sine').eval(7)     # value at frame 7
chop.eval('sine', 7)
chop.exports()                   # (('ring.radius', 'sine'),)
chop.export('box1.size.x', channel='sine')
chop.clearExports()
chop.cook()                      # True; channels come from the saved cook
```

`hou.chopNet(path)` is a shorthand for `hou.ChopNet(path)`. `export()` appends
an Export node to the `CHOP graph` parameter (saved with the normal scene
save), and `clearExports()` removes every Export node in that network.

## Tests

`tests/chops.rs` covers the CLI channel list and evaluation for each wave
shape, LFO, Limit, Channel Rename, Math add/multiply/clamp/fit, Lag and Noise;
parameter export driving a Box size, removal restoring the Box's own value and
re-export from CLI; MCP list/eval/export/unexport/save; `hou.ChopNet` channel
access, export and clearExports; scene JSON channels; and the CHOP pane shot.

Screenshots: `docs/shots/chops/1440x900.png` and `docs/shots/chops/1280x800.png`.

## Baking and the Animation Editor

A channel can be written into keyframes on a target parameter with
`stream chop scene.json --bake TARGET --channel NAME --interp hold|linear|smooth|bezier --save`,
the MCP tool `stream_chop_bake`, or the **Bake to keys** section of the CHOP
Network pane. The Animation Editor edits keys, tangents and the timeline
range. Both are described in `docs/CHOP-ANIMATION.md`.

## Limits

- No Clip, Sequence, Trim, Count, Shift, Sort, Filter, Cycle or Audio
  operator, and no MIDI/OSC/mocap input. The Animation Editor edits one node's
  channels at a time; there is no multi-node dope sheet.
- Multiple CHOP Networks can each export parameters, but channels published to
  parameter expressions (`ch("...")`) are keyed by the network's Name field;
  two networks with the same Name replace each other's published channels.
- Export validation covers scalar, vector/colour and enum parameters; text
  parameters receive the numeric string. Qualified targets resolve top-level
  objects and nodes inside subnets; a target on a missing node or parameter
  reports a cook error on the CHOP Network.
