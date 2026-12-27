# Controls

The controls, command line options and Python helpers for Stream's contexts.
Each section names the pane controls and the scripts that drive the same data.

## CHOPs

### CHOPs pane

- **Network** — click a node to edit it; the add-node menu adds any of the 16
  CHOP kinds and wires the new node after the previous one. Input slots can be
  re-wired from the node editor.
- **Node editor** — changes the selected node's name, shape, amplitude, period
  or frequency, offset, phase, min/max, gain, math operation, VEX snippet or
  Export target; `CHOP graph` stores the whole graph as JSON.
- **Channels viewer** — graphs every output channel of the selected network
  with a frame cursor; the legend shows each channel's value at the current
  frame. The channel list prints sample count, rate, min/max range and value.
- **Cook** runs the network at the current frame and updates the channel list
  and **Exported channels** section.
- **Export target** (in the Export node editor) takes `node.parameter`,
  optionally with `.x`, `.y` or `.z`; the node's Name field picks an input
  channel by name (empty picks the first).

### Parameters pane

When a parameter is driven by a CHOP Export, a **CHOP Exports** card lists the
target parameter, the driving channel and its value at the current frame.
Removing the Export node gives the parameter back its stored value.

### CLI (`stream chop`)

| Option | Meaning |
| --- | --- |
| `--net <title>` | Select the CHOP Network by node title or Name parameter. |
| `--list` | Print the channel list with sample counts, range and value. |
| `--eval <frame>` | Evaluate and print `channel = value` at the frame. |
| `--frame <frame>` | Same as `--eval`. |
| `--channel <name>` | Filter `--eval` to one channel. |
| `--export <node.param[.x/y/z]>` | Append an Export node wired to the current output. |
| `--unexport <node.param>` | Remove Export nodes aimed at the target. |
| `--save` | Write the scene back, including the `channels` snapshot. |

### MCP

`stream_chop_list` (alias `stream_chop_cook`), `stream_chop_eval`,
`stream_chop_export`, `stream_chop_unexport`.

### Python

`hou.ChopNet(path)` / `hou.chopNet(path)`: `channelNames()`, `channels()`,
`channel(name)`, `samples(name)`, `eval(name, frame=None)`, `exports()`,
`export(target, channel=None, name=None)`, `clearExports()`, `cook()`.

See `docs/CHOPS.md` for node behaviour, data format and limits.

## TOPs

### TOPs pane

- **Cook** runs the graph with the selected **Workers** count (1-16) and the
  node's Cache directory; **Plan** reports states without running work.
- The item list shows every item's state (`waiting`, `cooking`, `done`,
  `failed`, `cached`, `skipped`), frame, partition, index and attributes
  (`file`, `filename`, `wedge`, `soppath`). Select an item for its inputs, exit
  code, log and files.
- The node editor changes the selected node's Name, SOP node/pattern, output
  file, values and variable, with input wires shown below.
- The header shows the item and output counts, cook time, cache folder, and
  the scheduler log path after a cook.

### CLI (`stream top`)

| Option | Meaning |
| --- | --- |
| `--net <title>` | Select the TOP Network by node title or Name parameter. |
| `--workers <n>` | Number of local worker threads (default 4, at least 1). |
| `--cache <dir>` | Cook-key cache and output folder; overrides Cache directory. |
| `--log <file>` | Scheduler log file; defaults to `<cache>/top.log`. |
| `--frame <frame>` | Frame for the cook. |

`stream top cook scene.json ...` runs the graph and prints the item table;
`stream top plan scene.json ...` reports states without running work.

### MCP

`stream_top_cook` (`net`, `workers`, `cache`, `log`, `frame`) and
`stream_top_plan` (`net`, `cache`, `frame`). Both report the `TOP states:`
counts and `TOP item` lines.

See `docs/TOPS.md` for nodes, attributes, cook keys and limits.

## COPs

### COPs pane

- **Preview** shows the output image at its cooked resolution and depth, the
  plane list and hover pixel values; **Planes** lists every plane's min, max
  and mean.
- **Graph** lists every node with a live thumbnail of that node's cooked
  image, its kind, name, wires and inputs. Select a node to edit its Name,
  text field (PNG path, SOP node, VEXpression or nested graph), wires, values
  and choices, or remove it.
- **Output PNG** holds the destination path; **Write PNG** cooks the network
  and writes its output image there.
- **Add node** adds any of the 18 COP kinds (including Render and Sharpen)
  wired after the previous node; **Output** picks the node whose image leaves
  the network. `Composite` has `bg`, `fg` and optional `mask` inputs and
  `Over`/`Add`/`Multiply`/`Screen` operations. `Color` and `Transform` are
  accepted graph kinds for Color Correct and Transform 2D.

### CLI (`stream cop`)

```
stream cop cook scene.json [--net <title>] [--out <file.png>] [--frame <frame>]
```

| Option | Meaning |
| --- | --- |
| `--net <title>` | Select the COP Network by node title or Name parameter. |
| `--out <file.png>` | Cook and write the output image as an 8-bit RGBA PNG. |
| `--frame <frame>` | Frame used by `$T` in VEX COPs. |

The command prints `COP <title>: WxH <depth> <n> nodes, <steps> steps, <ms>
ms`, `COP plane <name> <min> - <max> mean <mean>` lines and `COP wrote
<file>` when `--out` is given.

### MCP

- `stream_cop_cook` (`net`, `out`, `frame`) cooks a COP Network and writes the
  PNG when `out` is given.
- `stream_cop_info` (`net`, `frame`) cooks and lists every graph node's kind,
  name and wires without writing a file.

See `docs/COPS.md` for node parameters, graph JSON, resolutions and limits.
