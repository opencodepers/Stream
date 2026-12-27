# Render output, sequences, EXR and AOVs

Stream renders stills and frame sequences from the CPU renderer, the Render
pane and the Render ROP node. All formats are written by code in this repository
and work in the desktop and browser builds.

## Output formats

- **PNG**: 8-bit RGBA beauty. AOVs selected with PNG output are written as
  separate `<name>_<aov>.png` files.
- **JPG**: 8-bit RGB beauty at quality 90. AOVs are written as separate
  `<name>_<aov>.jpg` files.
- **EXR**: uncompressed scanline OpenEXR written by `src/exr.rs` in pure Rust.
  The writer has no native dependency, so it compiles for wasm32 and the browser
  build writes real EXR bytes. Precision is either **16-bit half** (pixel type
  1) or **32-bit float** (pixel type 2). Beauty is stored in `R`, `G` and `B`
  channels. Every file has the standard magic (`76 2f 31 01`), version 2,
  `channels`, `compression` (0, none), `dataWindow`, `displayWindow`,
  `lineOrder`, `pixelAspectRatio`, `screenWindowCenter` and `screenWindowWidth`
  header attributes followed by the scanline offset table and pixel blocks.

## Frame sequences and resume

The output path is a pattern. `$F4` expands to a zero-padded four-digit frame
number (`beauty.$F4.exr` gives `beauty.0001.exr`), `$F2` or `$F6` choose another
width, `$F` is unpadded, and the legacy `####` form still works.

A sequence is a start frame, end frame and step (for example `--frames 1-10`
with `--step 2` renders 1, 3, 5, 7, 9). Stream prints exactly one progress line
per frame:

```
frame 1/5: rendered beauty.0001.exr (960x540, 8 samples)
frame 2/5: skipped beauty.0003.exr (exists)
```

Existing frames are skipped unless overwrite is on. The skip check covers the
beauty file and every expected AOV or depth file for that frame.

## Render ROP node

The **Render ROP** node is a pass-through SOP in the network (Sphere -> Render
ROP) with these parameters:

| Parameter | Meaning |
| --- | --- |
| Output | Output pattern, e.g. `beauty.$F4.exr`; relative paths land beside the scene JSON |
| Start Frame / End Frame / Frame Step | Sequence range and step |
| Format | `png`, `exr` or `jpg` |
| EXR Precision | `16-bit half` or `32-bit float` |
| AOVs | Comma list from `normal, depth, position, object_id, albedo` (optionally `beauty`) |
| AOV Output | `EXR layers` (same beauty EXR) or `Own files` |
| Overwrite | Re-render existing frames |
| Width / Height / Samples / Path Trace / Bounces | Render quality and size |

`stream render scene.json` with no output flags uses the first Render ROP node's
settings in the scene.

## AOVs

Each AOV is a float plane with a layer-style channel prefix:

| AOV | Channels | Contents |
| --- | --- | --- |
| `normal` | `normal.X`, `normal.Y`, `normal.Z` | First-hit unit normal in world space |
| `depth` | `depth.Z` | First-hit distance from the camera along the ray |
| `position` | `position.X`, `position.Y`, `position.Z` | First-hit world position |
| `object_id` | `object_id.id` | Source node id (1-based graph order); 0 is background |
| `albedo` | `albedo.R`, `albedo.G`, `albedo.B` | Motion-free first-hit surface albedo |
| `beauty` | `beauty.R`, `beauty.G`, `beauty.B` | Beauty copy as a layer |

With **Same EXR layers** (default) the selected AOV channels are added to the
beauty EXR next to `R`, `G`, `B`. With **Own files** the beauty EXR contains
only `R`, `G`, `B` and each AOV is written to
`<pattern stem>.<aov>.exr` (for example `beauty.0001.normal.exr`), containing
its layer channels. Object ids are stamped on source nodes during graph
evaluation and survive transform, merge and copy nodes, so merged objects keep
distinct ids.

## CLI and MCP

```
stream render scene.json --frames 1-10 --format exr --aov normal,depth
stream render scene.json --frames 1-10:2 --out beauty.$F4.exr --float --aov-output files
stream render scene.json --frame 1 --format exr --aov normal,depth,position,object_id,albedo
```

`stream render` options: `--frames A-B[:step]`, `--frame N`, `--out`/`--output`
pattern, `--format png|exr|jpg`, `--aov` list, `--aov-output layers|files`
(`--aov-layers`, `--aov-files`), `--precision half|float` (`--half`,
`--float`), `--overwrite`, `--width`, `--height`, `--samples`, `--bounces`,
`--path-trace` and `--depth`. Options override Render ROP values.

MCP `stream_shot` and the alias `stream_render` take `path` (output pattern),
`frames`, `format`, `aov`, `aov_output`, `precision`, `overwrite`, `width`,
`height`, `frame`, `samples`, `path_trace` and `bounces`.

## Depth of field and motion blur

Camera effects run in the CPU renderer and the path tracer, on desktop and in the browser.

- **Depth of field:** thin-lens sampling with a jittered disk per sample. Set **Focus distance** (world units, `0` focuses on the camera target), **F-stop** (`0` keeps the pinhole camera), **Focal length** and **Sensor width**. The aperture radius comes from focal length, f-stop and sensor width; more samples converge the lens noise.
- **Motion blur:** set **Shutter** (frames, centred on the rendered frame) and **Motion samples**. The graph is evaluated at that many times inside the shutter; keyed Transform and other node parameters move geometry between samples, and the beauty pass averages them. A static scene or zero shutter costs no extra renders and stays byte-identical. AOVs come from the centre frame.
- **Camera node:** the Camera and Light Object camera nodes have **Focus distance** and **F-stop** parameters (0 = target / pinhole). The active camera node supplies the lens values when the request does not override them.
- **Render pane:** the **Camera Effects** group holds Focus distance, F-stop, Shutter and Motion samples. The Render ROP node has the same four fields. Scene JSON stores defaults under `"render": {"focus_distance", "f_stop", "focal_mm", "sensor_mm", "shutter", "motion_samples"}`.
- **CLI and MCP:** `stream render scene.json --focus-distance 4.5 --f-stop 2.8 --shutter 0.5 --motion-samples 8`. MCP `stream_shot` and `stream_render` accept `focus_distance`, `f_stop`, `shutter` and `motion_samples`.

![Camera node selected: Focus distance and F-stop in the Parameters pane](docs/shots/camera-effects/camera-1440x900.png)

![Render pane: Camera Effects focus distance, f-stop, shutter and motion samples](docs/shots/camera-effects/render-1440x900.png)

## Render pane

Open the **Render** pane from the pane menu. It shows the output pattern, Start /
End / Step, Format (PNG, EXR, JPG), EXR precision, the Normal / Depth (Z) /
Position / Object ID / Albedo AOV checkboxes, the AOV output mode, width, height,
samples, path trace and bounces, the Camera Effects controls, and a **Render Sequence** button. The button
runs the same sequence, resume and format code as the CLI: on desktop it writes
files, and in the browser it downloads each encoded file.

![Render pane: pattern, range, EXR half precision, AOV picks and output path](docs/shots/render-output/render-pane-1440x900.png)

## Environment lights in renders

An **Environment** light with an equirectangular `.hdr` or `.exr` map lights the
still renderer and the path tracer. The map's **Env map**, **Env intensity**,
**Env rotation** and **Env tint** parameters (on Light and Light Object nodes)
scale and rotate the radiance. The CPU path tracer builds a 2D luminance
importance table on load and combines environment next-event estimation with
diffuse BSDF sampling using MIS; escaped rays show the map as the background.
The direct renderer, wgpu viewport and material preview use simple sky/sun
shading from the average map radiance and the brightest texel. A missing or
broken map falls back to the light's Color/Intensity fill and `stream render`
prints a warning. See [LIGHTS.md](LIGHTS.md) for the parameter table and limits.

## Limits and what is left

- EXR output is uncompressed scanline only; there is no EXR input UI beyond the
  existing `read_exr` helper, no tiled/RIFF storage, no compression and no deep
  EXR.
- AOVs are first-hit only. Motion vectors and multi-layer shading passes beyond
  the listed set are not present.
- VEX material renders write beauty only; requesting extra AOVs for a VEX
  material frame returns a clear error.
