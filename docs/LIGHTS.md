# Light types and light linking

Stream lights live on **Light** (SOP) and **Light Object** (OBJ) nodes. The CPU
renderer, the CPU path tracer, the VEX material renderer / Scene View preview
and the wgpu Scene View mesh shader read the same light data. Up to four lights
in scene order light a frame.

## Light types

| Type | What it does | Main parameters |
| --- | --- | --- |
| `Point` | Omnidirectional light at `Position`, falling off with distance | Color, Intensity, Intensity units, Include/Exclude |
| `Spot` | Point light limited by a cone aimed at `Target` | Cone angle, Penumbra, Falloff |
| `Distant` | Directional light, no distance falloff | Color, Intensity, Intensity units |
| `Area` | Rectangular or disk emitter with `Area width` and `Area height` | Area shape, Area width, Area height |
| `Ambient` | Constant ambient fill | Color, Intensity, Intensity units |
| `Environment` | HDR map lighting with importance sampling, or constant two-colour sky/ground fill when no valid map is set | Color, Intensity, Intensity units, Env map, Env intensity, Env rotation, Env tint |

Light units and types save in the node parameter array, so scene JSON written
before these fields existed still loads. Missing trailing parameters take
their defaults: Intensity units `Intensity`, Area shape `Rect`, Penumbra `0`,
Falloff `1`, and empty Include/Exclude.

## Area lights: rectangle and disk

An area light samples its emitter surface for direct lighting and shadow rays,
giving soft area shadows and width/height-dependent shading.

- **Rect** (the legacy shape) samples four uniform points across the
  `Area width` by `Area height` rectangle. The legacy hash samples keep their
  old positions, so old area-light scenes render the same.
- **Disk** samples a uniform concentric disk whose horizontal and vertical
  diameters are `Area width` and `Area height`. Changing either size changes
  the lit footprint and penumbra.

Rect and disk use the same `Area width`/`Area height` on both Light and Light
Object nodes. ObjLight area width and height are editable parameters and feed
the same sampler.

## Spot lights: cone angle, penumbra and falloff

- **Cone angle** (degrees, 1 to 89) is the outer half-angle of the beam.
- **Penumbra** (0 to 1) softens the edge inward from the outer cone. At `0`
  the historical edge is kept: `smoothstep(cos(cone), cos(cone) + 0.12, alignment)`.
  Above `0`, the inner full-intensity angle is `cone * (1 - penumbra)` and the
  beam ramps between inner and outer angles.
- **Falloff** is the exponent applied to the spot factor. `1` keeps the
  linear falloff, larger values concentrate light toward the centre, and `0`
  is treated as `1` for compatibility with default-constructed light data.

## Intensity units

`Intensity units` selects the unit of the Intensity value:

| Choice | Scale applied | Meaning |
| --- | --- | --- |
| `Intensity` | 1 | Legacy arbitrary units (default) |
| `Watts` | 12 | Scalar Watts |
| `Lumens` | 12 / 683 | Luminous flux; `683 lm` equals `1 W` |

The scale is applied before VEX light snippets run, so `@intensity` starts at
the unit-converted value. The same conversion runs in both CPU renderers, the
material preview and the viewport uniform.

## Light linking

Every light has **Include** and **Exclude** node-pattern fields. Patterns are
comma-, semicolon- or whitespace-separated and support `*` and `?` wildcards,
case-insensitively. A pattern matches the source node title, `/obj/<title>`,
`/<title>` or the node kind label (for example `Sphere`, `Grid`).

Linking rules:

1. An excluded match always wins, even when Include is `*`.
2. An empty Include means every object.
3. Otherwise an object is linked when any Include pattern matches it.

During graph evaluation, Stream bakes the result into a float point attribute
named `light_link_mask`. Bit `i` is set when scene light `i` reaches that
point's source node. Source `object_id` values survive Transform, Color,
Merge, Copy and other geometry nodes, so masks stay per source object through
the network. Adding, removing or editing a light pattern refreshes the column
without a graph rebuild.

The CPU direct renderer and path tracer skip a light when its bit is clear in
both `shade` and next-event estimation. The VEX material renderer does the
same in its lit preview, and the wgpu Scene View passes the mask as a vertex
attribute and skips unlinked lights per fragment. Lights without any linking
patterns keep lighting every object exactly as before.

## HDR environment maps

Set **Type** to `Environment` and fill **Env map** with an equirectangular
`.hdr` (Radiance RGBE) or `.exr` (uncompressed, RLE, ZIPS or ZIP float RGB)
file. **Load map…** asks for a path on desktop and opens the file picker in the
browser build, where the chosen file is stored as an inline base64 reference.
**Clear** removes the map and returns to the Color/Intensity environment fill.
The four parameters are appended after Include/Exclude on both Light and Light
Object nodes, so old scenes and the light linker keep working:

| Parameter | Meaning |
| --- | --- |
| `Env map` | File path or inline browser data reference; empty means no map |
| `Env intensity` | Multiplier on map radiance (default `1.0`) |
| `Env rotation` | Heading around +Y in degrees, -360 to 360 (default `0`) |
| `Env tint` | Colour multiplier on map radiance (default white) |

**Importance sampling and MIS:** on load Stream builds a luminance importance
table from the map: the marginal row CDF weights each latitude row by
`luminance * cos(latitude)` (solid angle), and each row stores its own column
CDF. The CPU path tracer samples environment directions from that 2D CDF for
next-event estimation, evaluates the map radiance at the sampled direction and
uses the balance heuristic to combine it with diffuse BSDF sampling. Escaped
primary and secondary rays show the map radiance instead of the sky gradient.
Only the first Environment light with a valid map is importance sampled.

**Viewport and preview:** the wgpu Scene View, the material preview and the
direct CPU renderer use a simple sky/sun shading from the map. The average map
radiance lights the sky term and the brightest texel gives the sun direction
and hue; its magnitude is calibrated from the average sky level so a very
bright HDR sun does not blow out the preview. Rotating the light rotates the
preview sun and the path-traced map together.

**Fallback and errors:** a missing, unreadable, unsupported or malformed map
shows a clear error under the Env map field. The light keeps its Color and
Intensity constant two-colour fallback in every renderer, and headless
`stream render` prints a warning before rendering.

![Environment light parameters and sky/sun viewport shading, 1440x900](shots/env-light/env-light-1440x900.png)

![Environment light parameters and sky/sun viewport shading, 1280x800](shots/env-light/env-light-1280x800.png)

![Path-traced environment-lit sphere and floor](shots/env-light/render.png)

## Scene JSON, CLI and MCP

- **Scene JSON:** Light and Light Object nodes store the new fields as their
  normal parameter array entries. Old scenes load with legacy defaults.
- **CLI list and edit:**
  `stream lights scene.json` lists each light.
  `stream lights scene.json --node key --include "ball_*,floor" --exclude ball_right --shape Disk --units Watts --intensity 0.12 --width 3 --height 2 --penumbra 0.45 --falloff 1.6 --save`
  edits one light and writes the scene. `--env-map sky.hdr --env-intensity 1.5 --env-rotation 45 --env-tint 1,0.9,0.8` edits the environment map fields.
- **CLI parm:** `stream parm scene.json --node key --set "Intensity units=Watts" --save`
  accepts choice labels (`Watts`, `Disk`, `Spot`, ...) as well as indexes.
- **MCP:** `stream_light_link` sets `include` and/or `exclude` on a Light or
  Light Object node; `stream_set_parm` accepts the same fields and choice
  labels; `stream_shot` and `stream_render` carry the scene's lights and masks.

## Where it shows up

- **Parameters pane:** Light nodes expose Type, Area width/height, Intensity
  units, Area shape, Penumbra, Falloff, Include and Exclude, plus Env map,
  Env intensity, Env rotation and Env tint for Environment lights. Light Object
  nodes expose the same under their OBJ parameters.
- **Scene View and Render pane:** the wgpu viewport and the VEX overlay / CPU
  renderer both use units, area shape/size, spot penumbra/falloff and linking.
- **Screenshots:** `docs/shots/env-light/` shows the selected Environment
  light with its map path, intensity, rotation, tint and fallback color, the
  sky/sun viewport shading, and the path-traced still. `docs/shots/lights/`
  keeps the area/spot light linking shot.

## Limits

- Four lights per frame, in scene order.
- Include/Exclude match source node names and paths, not material or group
  membership.
- Only the first Environment light with a valid map is importance sampled.
- The OpenEXR reader accepts uncompressed, RLE, ZIPS and ZIP float RGB files;
  PIZ, PXR24, B44 and DWA compression return an unsupported-compression error.
  EXR maps are read only (the writer stays in `src/exr.rs`).
- The viewport and preview use a simple sky/sun approximation from the average
  and brightest texel, not a full environment-map convolution or shadows.
- Environment maps are read from disk on desktop and from an inline base64
  reference in the browser build; the browser cannot read arbitrary paths.

## Proofs

`tests/lights.rs` covers area width, height, rectangle vs disk soft shadows,
spot cone angle, penumbra edge width, falloff, Watts/Lumens conversion
(`683 lm == 1 W` byte-identical), Include/Exclude linking in the direct
renderer and path tracer, two linked lights, legacy scene defaults, the CLI
`lights`/`parm` commands and the MCP `stream_light_link` / `stream_set_parm`
tools. Unit tests in `src/light.rs` check the area samplers, unit scales, spot
falloff/penumbra and pattern matching; `src/graph.rs` checks the baked
`light_link_mask` column and live updates when a pattern changes.
`src/envmap.rs` tests the HDR and EXR round trips, the importance table (bright
half samples and energy), rotation/tint/intensity, inline base64 references and
missing/broken-file errors. `render::environment_map_path_trace_matches_the_analytic_plane_and_bright_side`
renders a sphere on a plane under a temp `.hdr` and checks the plane radiance
against the analytic value (2.0 within tolerance), the brighter side on the
sphere, and the Color/Intensity fallback after the map is removed.
`tests/env_light.rs` checks the CLI parameter round trip, a path-traced `.hdr`
render, and the warnings for missing and broken maps.
