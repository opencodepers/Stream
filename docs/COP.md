# The COP network

A COP network in Houdini makes and filters 2D pictures. Stream now has that as
one SOP node, in `src/cop.rs`, with its own image model in Rust.

The node follows the same shape as the DOP, POP, FEM, VOP, CHOP and LOP
networks: one node, its settings, a graph, a pane, and a cook.

## The node

**COP Network**, `NodeKind::CopNetwork`, one input:

- input 0: geometry to pass through. A COP network describes a picture, not
  geometry, so the input goes straight out unchanged.

| Parameter | Meaning |
| --- | --- |
| Name | The network name |
| Width | The picture width a generator makes, 1 to 8192 |
| Height | The picture height a generator makes, 1 to 8192 |
| COP graph | The graph itself, as JSON |

The width and height are the cook size: a `Constant`, `Ramp` or `Noise` fills
that resolution. A filter keeps the resolution of its input, so only `Crop` and
`Resize` change it.

## The image model

An image is a resolution, a sample depth and a list of planes.

```text
Image
  width, height
  depth          Eight or Float
  planes: [Plane]
Plane
  name     "R", "G", "B", "A", "depth", "mask"
  samples  one f32 per pixel, row major, top row first
```

The three levels are real: a plane is one named list of samples, a picture is a
list of planes, and a network is a graph that makes one picture.

**Depth.** The network supports two depths.

- `Float` keeps a sample exactly as a node made it. **The cook runs in 32-bit
  float**: every operator reads and writes `f32` samples.
- `Eight` is an 8-bit picture: a sample sits on the `k / 255` grid. A `File`
  node gives this depth, because a PNG holds 8-bit data, and `ROP File Output`
  snaps back to the grid when it writes.

So an 8-bit PNG is read into floats, filtered in float, and quantised only on
write. A sample therefore survives a round trip within half a level, `1/510`.

**Planes.** `R`, `G`, `B` and `A` are the colour planes. `depth` and `mask` are
extra planes. A `Constant` writes `depth` or `mask` when its `Planes` value asks
for one, a filter touches every plane it is given, and `Merge` fills in a plane
the first input does not have.

## The nodes

| Node | Inputs | Fields | What it does |
| --- | --- | --- | --- |
| Constant | none | R, G, B, A, Depth, Planes | Fills the cook size with one colour, and writes the `depth` or the `mask` plane |
| Ramp | none | Axis, Interpolation, From R/G/B, To R/G/B | A gradient along U or V |
| Noise | none | Amplitude, Frequency, Seed, Type | Deterministic value noise, mono or one noise per channel |
| File | none | Path | Reads an 8-bit PNG as an 8-bit picture |
| ROP File Output | input | Path | Writes the picture as an 8-bit PNG and passes it on |
| Color Correct | input | Brightness, Contrast, Gamma, Saturation | Brightness, then contrast about 0.5, then gamma, then saturation about the luma |
| Blur | input | Radius (px) | A separable Gaussian blur |
| Composite | bg, fg | Operation, Opacity | Over, Add, Multiply or Screen with a straight alpha |
| Transform 2D | input | Translate X, Translate Y, Rotate, Scale, Filter | Moves, turns and scales the picture with bilinear or nearest filtering |
| Crop | input | X0, Y0, X1, Y1 | Copies a pixel rectangle |
| Resize | input | Width, Height | Resamples to a new size with bilinear filtering |
| Switch | a, b | Input | Passes one input |
| Merge | a, b, c, d | none | Takes the planes a later input has and an earlier one does not |
| Subnet | input | Nested graph | Runs a nested COP graph on its input |
| VEX Generator | none | VEXpression | Runs VEX once per pixel to set `@Cd` and `@A` and makes a new RGBA float image at the cook size |
| VEX Filter | input | VEXpression | Runs VEX once per pixel to read and write `@Cd` and `@A`, with the original pixel in read-only `@input`; keeps the input resolution and extra planes |

Every node does real work on real samples: a node whose input is missing is an
error, and a wire that would close a loop is reported instead of cooked.

### The arithmetic, written down

- **Ramp** uses `u = x / (width - 1)` along U, so `u = 0` is the first pixel and
  `u = 1` the last. Linear, or `t * t * (3 - 2t)` for smooth.
- **Blur** has `sigma = radius / 3` and the weight `w(d) = exp(-d² / (2 sigma²))`
  for `d` from 0 to `radius`, normalised so a row of weights adds to one. It runs
  across and then down, with the edge pixel repeated. The weights add to one, so
  a single white pixel keeps its energy.
- **Composite** uses `k = fg.a * opacity` and straight alpha: `Over` is
  `bg * (1 - k) + fg * k` with `a = bg.a * (1 - k) + k`; `Add` is `bg + fg * k`;
  `Multiply` is `bg * ((1 - k) + fg * k)`; `Screen` is `bg + k * (1 - bg)`.
- **Transform 2D** maps an output pixel back to the source,
  `p = rotate(-angle) * ((out - centre - translate) / scale) + centre`, and reads
  it with bilinear filtering. A half pixel move is the average of the two pixels
  it lands between.
- **Resize** maps output pixel `x` to source `(x + 0.5) * in / out - 0.5`.

## VEX Generator and VEX Filter

Both VEX nodes use the shared VEX interpreter and one `VEXpression` field. They
run once per pixel:

- **VEX Generator** makes an RGBA `Float` picture at the network Width and
  Height. `@Cd` starts at `{0, 0, 0}` and `@A` starts at `1`. The snippet sets
  `@Cd` (red, green, blue) and `@A` (alpha).
- **VEX Filter** takes its input image at the input's resolution. `@Cd` and
  `@A` start with that pixel's colour and alpha, and the snippet reads and
  writes them to make the result. `@input` holds the original pixel as a
  read-only `vector4` (red, green, blue, alpha), so the snippet can keep the
  source after changing `@Cd`. Planes other than R, G, B and A pass through
  unchanged.

The available variables are `$X`, `$Y` (pixel column and row, top row first),
`$W`, `$H` (image width and height), `$U = $X / ($W - 1)`, `$V = $Y / ($H - 1)`
and `$T` (scene frame / 24 seconds).

```vex
// VEX Generator
float w = 0.5 + 0.5 * sin($U * 8.0 + $T * 6.2832);
@Cd = { $U, $V, w };
@A = 1.0;
```

```vex
// VEX Filter
vector src = @input;
@Cd = src * 0.6 + @Cd * 0.25 + { 0.15, 0.05, 0.0 };
@A = @A * 0.9;
```

A bad snippet leaves the input image unchanged. The COP pane shows `No error`
or the error line under the selected VEX node, and an error also appears above
the preview (`pixel (x, y): <message>` for a runtime error, `line L, column C:
<message>` for a compile error). Both nodes save and reload with the scene.

## What the PNG reader and writer cover

- **Written:** 8-bit RGBA PNG, deflate stored blocks, one file per node.
- **Read:** 8-bit, non-interlaced PNG of colour type 0 (grey), 2 (RGB), 4 (grey
  and alpha) and 6 (RGBA), with every filter type, inflated with `miniz_oxide`.
- **Not read or written:** `.exr`, `.rat`, `.tif`, 16-bit PNG, palette PNG,
  interlaced PNG, image sequences such as `foo.$F4.png`, and any metadata.

## The pane

`Pane::CopNetwork` shows:

- the summary: size, depth, node count, plane count and cook time;
- the cooked picture as a preview, with the value under the cursor for R, G, B,
  A and any extra plane;
- every plane's min, max and mean, and the files a ROP node wrote;
- the node list with its wires, the selected node's name, path, values and
  inputs, VEXpression and a `No error` or error line for a VEX node, an add node
  menu and the output node.

## Tests

Sixteen tests, and 23 scenario files in `tests/cop/`. The scenario runner reads
every file, cooks the graph in it, and compares samples with hand numbers.

| File | Proves |
| --- | --- |
| `constant.json`, `constant_rgba.json` | a `Constant` of (1, 0.5, 0) gives those exact samples in every pixel, and the plane list and depth |
| `blur_pixel.json` | a blur of a single white pixel spreads with the hand kernel weights and keeps its energy |
| `composite_over.json`, `composite_add.json`, `composite_multiply.json`, `composite_screen.json`, `composite_opacity.json` | each composite operation, with half alpha red over blue |
| `ramp_ends.json`, `ramp_down.json` | a ramp at u = 0 and u = 1 gives the two ends, across and down |
| `transform_half.json` | a half pixel move is the filter's average of the two neighbours |
| `crop_resize.json`, `resize.json` | `Crop` and `Resize` change the resolution and the samples start at the right place |
| `merge_planes.json` | `Merge` keeps the first colour and takes the later `mask` plane |
| `switch.json`, `subnet.json` | a switch picks one input, and a subnet runs its nested graph |
| `noise.json` | the same seed gives the same pixels, a new seed gives new ones, and the samples stay inside the amplitude |
| `color_correct.json` | brightness, contrast and gamma give the hand numbers, and alpha is untouched |
| `file.json` | a `File` node reads a real PNG, so 255 becomes 1.0 |
| `png_round_trip.json` | a ROP writes a PNG, a `File` node reads it, and every sample comes back within half a level |
| `vex_cops.json` | a VEX Generator and a VEX Filter match hand numbers for `$U`, `$V`, `$X`, `$Y`, `$W`, `$H`, `@Cd`, `@A` and `@input` |
| `cycle_error.json`, `unknown_node.json` | a loop is reported, and an unknown node is named |

The unit tests in `src/cop.rs` check the same arithmetic directly: the kernel
weights of a blur of one interior pixel, the four composite operations, the ramp
ends, the half pixel transform, the PNG round trip, the VEX pixel variables,
filter input and output, a bad VEX snippet leaving the input unchanged, the VEX
scene round trip, and that every node kind cooks a non-empty picture.

## Measured numbers

Release build, this laptop, one CPU thread, `--cop-bench`, three runs.

A ten node graph at 1024 x 1024: a ramp, a noise, a colour correction of the
noise, a radius 2 blur of the ramp, a composite, a transform, a colour
correction, a radius 3 blur, a crop and a switch. The picture has four planes.

| Run | Whole cook | Cook time in the report |
| --- | --- | --- |
| 1 | 436.0 ms | 424.5 ms |
| 2 | 453.9 ms | 443.1 ms |
| 3 | 415.4 ms | 405.1 ms |

A radius 20 blur of a 1024 x 1024 ramp, four planes:

| Run | Whole cook | Cook time in the report |
| --- | --- | --- |
| 1 | 561.5 ms | 551.2 ms |
| 2 | 548.5 ms | 538.7 ms |
| 3 | 545.3 ms | 534.1 ms |

So a picture at 1024 x 1024 costs about half a second: the blur is a 41 tap pass
across and down over every plane, which is 336 million multiply-adds, and it runs
on one thread with no vectorisation beyond what the compiler finds.

## What COPs still cannot do

- No GPU: every operator runs on the CPU in one thread.
- No 3D layer, no geometry rasterizer, no camera, no depth compositing.
- No keyer, no LUT, no HSV, no level, no clamp or fit, no sharpen, no defocus,
  no dilate or erode, no convolve, no pattern or shape, no text, no sprite, no
  texture, no warp or corner pin, no lens distort, no denoise, no tile or
  environment node, no ONNX.
- No slap comp: the Composite View pane is still a placeholder.
- Only 8-bit PNG, no EXR, no image sequence and no frame substitution.
- No render delegate and no Hydra or Karma hand off.
