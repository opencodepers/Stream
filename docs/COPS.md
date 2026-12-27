# COPs (compositing networks)

A COP Network finishes renders inside Stream. Images flow as real RGBA float
buffers with a resolution, a sample depth and a list of planes; every node
cooks into the network's own output image, which the **COP Network** pane
previews and writes to a PNG file.

Open a COP Network SOP node's `COP graph` or add a COP Network with the Tab
menu and open its **COP Network** pane. The graph saves in scene JSON inside
the node's `COP graph` parameter, with `Name`, `Width` and `Height`.

## Nodes

| Node | Inputs | What it does |
| --- | --- | --- |
| **File** | — | Loads an 8-bit PNG (grey, RGB and alpha forms, every filter type) as an RGBA image at the file's resolution. |
| **Ramp** | — | Makes a gradient across U or V (`Linear` or `Smooth`) between two colours at the network size. |
| **Noise** | — | Seeded value noise with amplitude, frequency, seed and `Mono` or `RGB` output. |
| **Constant** | — | Fills the network size with a colour, optional depth value and `RGB`, `RGBA`, `RGBA + depth` or `RGBA + mask` planes. |
| **Render** | — | Renders a SOP node type (for example `Torus`, `Box`, `Grid`) with Stream's CPU material renderer into the network at its `Width` and `Height` values. |
| **Color** (`Color Correct`) | `input` | Brightness, contrast, gamma and saturation. The graph kind `Color` is an alias for `Color Correct`. |
| **Blur** | `input` | Separable Gaussian blur with a radius in pixels and clamped edges. |
| **Sharpen** | `input` | Unsharp mask: `original + amount * (original - blur(original))`, clamped to 0..1, with `Amount` and `Radius (px)`. Extra planes and alpha sharpen with RGB. |
| **Composite** | `bg`, `fg`, `mask` | `Over`, `Add`, `Multiply` or `Screen` with straight alpha, `Opacity`, and an optional `mask` image. The mask's luma times its alpha scales the foreground alpha (black hides, white shows); with no mask input the foreground is unmasked. Output keeps the background resolution. |
| **Transform** (`Transform 2D`) | `input` | Translate X/Y in pixels, rotate in degrees, scale and `Bilinear` or `Nearest` filtering. The graph kind `Transform` is an alias for `Transform 2D`. |
| **Crop** | `input` | Copies a pixel rectangle (`X0`, `Y0`, `X1`, `Y1`; zero edge means the input edge) into a new resolution. |
| **Resize** | `input` | Bilinear resample to `Width` and `Height`. |
| **Merge** | `a`, `b`, `c`, `d` | Keeps the first input's pixels and resolution and adds missing planes from later inputs (for example `depth` or `mask`), resampling later inputs to that resolution. |
| **Switch** | `a`, `b` | Passes the input selected by `Input`. |
| **Subnet** | `input` | Runs a nested COP graph in JSON. |
| **VEX Generator** | — | Runs a VEX snippet once per pixel at the network size (`@Cd`, `@A` writable). |
| **VEX Filter** | `input` | Runs a VEX snippet once per pixel on the input image (`@input`, `@Cd`, `@A` writable), keeping the input resolution and extra planes. |
| **ROP File Output** | `input` | Writes its input image to the `Path` PNG during the cook. |

## Images and resolutions

Every image has `width`, `height`, a depth (`8-bit` for PNG files, `32-bit
float` for cooked values) and planes. Normal images have `R`, `G`, `B` and
`A`; generators and Merge can add `depth` or `mask`. Filters keep the input
resolution, generators use the network's `Width` x `Height` (Render uses its
own values), Crop and Resize set a new resolution, and Composite uses the
background resolution. The report lists every plane's minimum, maximum and
mean, and the pane preview reads pixel values under the cursor.

## COPs pane

- **Preview** shows the network's output image at its cooked resolution and
  depth with plane names, hover pixel readout and the min/max/mean of every
  plane.
- **Output PNG** takes a file path and **Write PNG** cooks the network and
  writes the output image to that file.
- **Graph** lists every node with a **live preview thumbnail** of that node's
  own cooked image, its kind, name, wires and inputs. Select a node to edit
  its Name, text field (PNG path, SOP node, VEXpression or nested graph),
  wires, values and choices; the selected node's errors appear in the preview.
- **Add node** adds any of the 18 COP kinds and wires it after the previous
  node; **Output** picks the node whose image leaves the network.

## Graph JSON

A graph is `{"nodes": [...], "output": <id>}`. Each node has `id`, `kind`,
optional `name`, `inputs` (ids or null per input slot), `values` (floats in
the order of the node's value labels) and `text`. For example a Render node
composited with a VEX ring and a Constant mask:

```json
{
  "nodes": [
    {"id": 1, "kind": "Render", "name": "torus", "text": "Torus", "values": [160, 120]},
    {"id": 2, "kind": "VEX Generator", "name": "ring", "text": "@Cd = { $U, $V, 0.4 }; @A = 0.7;"},
    {"id": 3, "kind": "Constant", "name": "mask", "values": [1, 1, 1, 1, 0, 1]},
    {"id": 4, "kind": "Composite", "name": "over", "inputs": [1, 2, 3], "values": [0, 1]},
    {"id": 5, "kind": "Sharpen", "name": "crisp", "inputs": [4], "values": [0.45, 1]},
    {"id": 6, "kind": "Color", "name": "grade", "inputs": [5], "values": [1.1, 1, 1, 1]}
  ],
  "output": 6
}
```

`Composite` operation values are `0` Over, `1` Add, `2` Multiply, `3` Screen.
`Color` takes brightness, contrast, gamma and saturation; `Transform` takes
translate X, translate Y, rotate degrees, scale and filter (`0` Bilinear,
`1` Nearest); `Sharpen` takes amount and radius pixels; `Render` takes width
and height.

## CLI

```
stream cop cook scene.json [--net <title>] [--out <file.png>] [--frame <frame>]
```

`--net` selects the COP Network by node title or Name parameter (the first
one when omitted). The command cooks the network and prints `COP <title>:
WxH <depth> <n> nodes, <steps> steps, <ms> ms`, one `COP plane` line per
plane and `COP wrote <file>` when `--out` is given. `--frame` sets the frame
used by `$T` in VEX snippets. `--out` writes the output image as an 8-bit
RGBA PNG, making its folder when needed.

## MCP

Open a scene with `stream_open`, then:

- `stream_cop_cook` (`net`, `out`, `frame`) cooks the COP Network, writes the
  PNG when `out` is given, and reports resolution, planes and nodes.
- `stream_cop_info` (`net`, `frame`) cooks and reports the same plus every
  graph node's kind, name and wires, without writing a file.

## Limits

- 8-bit PNG input/output only; no EXR, 16-bit PNG or frame sequences.
- CPU only: no GPU Copernicus, 3D layers, ONNX or deep images.
- Composite mask is a single image multiplied into the foreground alpha; there
  is no separate mask plane chaining beyond Merge's extra planes.
- Render renders a SOP node type with the CPU material renderer; it does not
  take a SOP network input or render a full scene/camera.
- VEX COPs use the shared VEX interpreter and built-in functions; `$X`, `$Y`,
  `$W`, `$H`, `$U`, `$V` and `$T` are available.
