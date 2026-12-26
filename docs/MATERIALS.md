# Materials and shaders

A material in Stream is a graph of shading nodes or a VEX Surface snippet that
runs per pixel. The model lives in `src/shader.rs`, VEX Surface,
Displacement, VEX Light and VEX Shadow use the shared interpreter in
`src/vex/` with light evaluation in `src/light.rs`, the renderer that feeds it
points lives in `src/matrender.rs`, and the material is edited in a Material
Network SOP node and its pane. It is our own model: it does not borrow the COP
image model, and a material is not an image.

## The point and the answer

A material is evaluated at one `Surface`, and answers one `Shaded`:

```text
Surface                    Shaded
  position   Vec3            normal      Vec3   the shading normal
  normal     Vec3            base_color  Vec3
  view       Vec3            roughness   f32    0 mirror, 1 matte
  uv         Vec2            metallic    f32
  tangent    Vec3            specular    f32    dielectric reflectance scale
  bitangent  Vec3            emission    Vec3
                             opacity     f32
```

`Surface::facing` builds the tangent frame from the normal, so a normal map and a
bump both have a frame to work in without a UV layout.

A `SurfaceShader` is a compiled graph, a VEX Surface snippet with optional VEX
Displacement, or one fixed `Shaded` (`SurfaceShader::fixed`). The renderer takes
the same path for all of them, so a stage material with no graph, a graph with
one Output and a VEX Surface all shade through the same `Surface` to `Shaded`
step.

## The shading maths

Two directional lights are enough, so a `Light` is a direction towards the
light, a colour and an intensity. An intensity of one means "the value a white
surface returns when it faces the light":

```text
diffuse  = base * (1 - metallic) * max(n · l, 0) * intensity
f0       = lerp(0.04 * specular, base, metallic)
specular = D_GGX(h) * G_Smith(n, v, l) * F_Schlick(v · h, f0) / (4 (n·l) (n·v))
colour   = emission + base * ambient * (1 - metallic) + sum(diffuse + specular) * light colour
colour  *= opacity
```

The diffuse term has no divide by pi, which is what makes the numbers testable: a
half grey (0.5) surface facing one unit light gives exactly 0.5, a light sixty
degrees off gives exactly 0.25, and a white surface gives 1.0. The frame is held
in linear float and written to PNG clamped to 0..1 and multiplied by 255 with no
tone map, so 0.5 is byte 128.

`matrender::render` uses two directional preview lights with no shadows,
global illumination, environment light or multiple bounces. The scene-light
path `matrender::render_lights` and the direct still renderer `src/render.rs`
trace shadow rays for scene lights and apply VEX Light and VEX Shadow snippets
(see "VEX lights and shadows" below); there is no global illumination or
ambient occlusion.

## The node set

Seventeen kinds ship. Every one runs per pixel; `src/shader.rs` compiles the
graph into an ordered `Program` and evaluates only the nodes the Output reaches.

| Node | Inputs | Values | Maths |
| --- | --- | --- | --- |
| Constant | - | R, G, B | the colour |
| Parameter | - | Which | position, normal, view, uv or tangent of the surface |
| Dot | a, b | - | `a · b` as a float |
| Cross | a, b | - | `a × b` |
| Normalize | input | - | `a / \|a\|` |
| Mix | a, b, t | T | `lerp(a, b, t)`, a float or a vector |
| Multiply | a, b | B | `a * b`, with the second operand from values |
| Add | a, b | B | `a + b` |
| Pow | base, exponent | B | `a ^ b`, clamped to keep it finite |
| Noise | - | Scale, Seed, Amplitude | value noise on position and seed |
| Checker | - | Scale U, Scale V, two colours | parity of the cell under the UV |
| UV Lookup | - | Scale U, Scale V, four corners | bilinear 2x2 colour table, tiled |
| Fresnel | - | IOR | `0.04 + 0.96 (1 - cos)^5` with f0 from the IOR |
| Normal Map | color | - | a tangent-space normal from a colour |
| Bump | height | Scale | tilts the normal by re-evaluating the height at uv ± 0.001 |
| Principled | Base Colour, Roughness, Metallic, Specular, Emission, Opacity, Shading Normal | ten values | fills the `Shaded` |
| Output | surface | - | the root of the graph |

The Bump node is not a paint trick: it evaluates its height input's whole
subgraph at `uv + (0.001, 0)` and `uv + (0, 0.001)`, takes the difference and
tilts the normal along the tangent frame.

Nodes that are not there: Subnet, Group, Ramp, Spline, Switch and If, Texture
Sample, Triplanar, Light Path and Light Sample, AO, Curvature, Wireframe, UV
Project, Time, and every VEX code node. VEX Surface is a separate Material Type
on the Material Network node, not a graph node. There is no VOP-to-VEX
compilation.

## The graph format

A graph is JSON, stored in the `Material graph` parameter of a Material Network
node, and in the `string stream:shader` attribute of a stage shader prim:

```json
{
  "nodes": [
    { "id": 1, "kind": "Constant", "values": [0.2, 0.5, 0.9] },
    { "id": 2, "kind": "Principled", "inputs": [1, null, null, null, null, null, null] },
    { "id": 3, "kind": "Output", "inputs": [2] }
  ],
  "output": 3
}
```

`inputs` is a slot list: `null` means the slot uses the node's own value for that
slot, otherwise it names another node. `Graph::parse` rejects an unknown kind by
name, a wire to a node that is not there, and any loop; the error says which node
and why. `Graph::to_text` writes it back, so the pane and the stage share one
format.

## VEX Surface and VEX Displacement

The Material Network node has a **Material Type** choice, `Graph` or `VEX
Surface`. `Graph` is the default so old scenes open unchanged. Choosing `VEX
Surface` swaps the graph editor for one **VEXpression** field and an optional
**Displacement** choice (`None` or `VEX`) with a second VEXpression and a
**Displacement Scale** (0..1, default 0.25). The node parameters are, in order:
Name, Material graph, Material Type, VEXpression, Displacement, Displacement
VEXpression, Displacement Scale. All of them save and load with the scene.

The surface snippet runs once per shading point through the same VEX parser,
cache and interpreter as every other VEX node (`src/vex/`), with one point
geometry carrying `@P`, `@N`, `@uv` (z = 0), `@I` (view), `@L` (first light
direction), `@Cd` (initial 0.8 grey), `@refl` (0), `@rough` (1), `@emit`
(zero) and `@alpha` (1). It writes:

| Output | Maps to `Shaded` | Clamp |
| --- | --- | --- |
| `@Cd` | `base_color` | non-finite parts become 0 |
| `@refl` | `specular` | 0..1 |
| `@rough` | `roughness` | 0..1 |
| `@emit` | `emission` | non-finite parts become 0 |
| `@alpha` | `opacity` | 0..1 |

An empty snippet or a snippet that sets nothing is plain diffuse 0.8 grey with
specular 0, roughness 1, no emission and opacity 1. A compile error is reported
once (`line L, column C: ...`), runs nothing and falls back to that plain
diffuse; the material pane and the Parameters pane show `No error` or the error
line in the same flat style as the CHOP and COP panes. A runtime error also
falls back to plain diffuse for that point.

The Displacement snippet runs before shading on every triangle corner in
`matrender::render`. It sees the same inputs and writes `@P` (normally along
`@N`). The delta from the original point is clamped to Displacement Scale, and
the scale itself is hard-clamped to 1.0, so a bad snippet cannot blow a mesh
apart. Scale 0 disables the move; a runtime error or non-finite delta keeps the
original point. Normals are kept as authored, so displacement changes the
silhouette and intersection points, not the shading normal.

The material pane preview sphere, the Scene View (a CPU preview overlay in the
live window, and the `matrender` image used by screenshots), the headless
`--render` of a scene whose display chain contains an active VEX material and
`stream --vex-surface <out.png>` all use the same material values, the same
`matrender::render` and the same two-light preview rig, so the same material
gives the same picture in them. `--vex-surface` renders the default VEX Surface
plus Displacement snippet on a torus; `--width` and `--height` set the size.

The VEX Displacement option is on the Material Network node only; stage
`Material` prims still carry a shading graph, and there is no subdivision.

## VEX lights and shadows

The Light and Light Object nodes have a **Light Shader** choice (`Plain` or
`VEX Light`) with a `VEXpression`, and a **Shadow Shader** choice (`Default` or
`VEX Shadow`) with a shadow `VEXpression`. Both use the shared VEX parser,
cache and interpreter, not a second parser. All values are in `docs/VEX.md`.

For each shading point and light, the renderer first traces its normal shadow
ray to get the existing shadow test result. A Shadow snippet, when selected,
receives `@P`, `@N`, `@L`, `@Ldist`, `@raydepth` and starts `@shadow` at that
result; it writes `@shadow` (0 fully lit, 1 fully dark). A VEX Light snippet
runs next with `@P`, `@N`, `@L`, `@Ldist`, `@Lpos` (plus `@lightpos` and
`@lightP` aliases), `@Cd` and `@intensity` started at the light's colour and
intensity, `@alpha` at the shadow result and `@cone` at the spot cone falloff.
It writes `@Cd`, `@intensity`, `@alpha` and `@cone`. `@cone` applies to Spot
lights only; `@alpha` is the final shadow strength. The light contribution is
scaled by `(1 - shadow)`.

Both `src/render.rs` (direct and path-traced stills) and
`matrender::render_lights` (the material renderer used when a VEX Surface and
scene lights are active) call `light::evaluate` from `src/light.rs`, so the
Scene View preview and the headless render agree. In the live Scene View the
CPU overlay is used when a VEX Surface or VEX light/shadow is active; docs
shots and headless stills use the same graph, camera and light. An empty or
unchanged snippet matches the plain light and the default shadow test. A
compile error reports once, falls back to plain colour and intensity with
default shadows, and shows `No error` or the error line in the light's
Parameters pane in the same flat style as the material pane. Light type, VEX
choices, snippets and all light parameters save and load with the scene.

`stream --vex-light <out.png>` renders the docs demo scene (a floor, a torus and
a spot light with VEX light and shadow snippets) without a window. Screenshots
at 1440x900 and 1280x800, plus the matching headless render, are in
`docs/shots/vex-light/`.

## The renderer

`matrender::render` takes meshes, a camera, lights, an ambient colour and a
resolution, and returns a `Frame` of linear `Vec3` values and a `Stats`. It
applies any VEX Displacement to each triangle corner first, builds one flat
triangle list, one BVH over it (median split, four triangles per leaf), traces
one ray per pixel with Möller-Trumbore, interpolates the normal and UV from the
hit, and shades with the first light's direction passed as `@L`.
`matrender::render_lights` takes scene `LightData` instead of the preview rig,
builds a BVH for shadow rays, evaluates the VEX light and shadow snippets and
passes per-light shadow factors to `shader::shade_lit`.

Two ways in:

- `mesh_from_geometry` takes the SOP geometry Stream already makes, uses its
  `uv` attribute where it has one and a planar UV from the position where it does
  not;
- `scene_from_stage` walks a LOP stage: every `Cube` and `Sphere` prim becomes
  triangles using its own and its ancestors' `xformOp:transform`, and every prim
  takes the material its `material:binding` names, or the default. A `Mesh` prim
  has no points in our stage model, so it is reported in `StageStats::skipped`
  rather than shaded as something it is not.

## Materials on a stage

The `Material` LOP node writes the USD shape: a `def Material` prim at the path,
a `Shader` prim under it, and

```text
/root/materials/red                 def Material  outputs:surface -> /root/materials/red/Surface
/root/materials/red/Surface         def Shader    info:id = UsdPreviewSurface
                                                  inputs:diffuseColor, roughness, metallic, specular,
                                                  emissiveColor, opacity
                                                  string stream:shader = { the graph }
```

The `Assign Material` node writes `material:binding` as a relationship on the
prim it matches. `scene_from_stage` reads that relationship, compiles the
shader prim's graph when it has one, and otherwise builds a `Shaded` from the
`UsdPreviewSurface` inputs. So a stage in and a shaded image out is the whole
link.

## In the app and on the command line

- **Material Network** (`NodeKind::MatNetwork`) is a SOP node holding the graph.
- **Material Network pane** shows a 96 by 96 preview of the graph on a sphere,
  the node list with each node's wires, the selected node's type, name, inputs
  and values, and the value that node gives at a point on the preview sphere.
- `--mat-render <png>` shades a grid, a box and a sphere cooked by the SOP graph,
  each with its own material, and writes the PNG.
- `--mat-stage <png>` cooks a LOP graph, shades the stage prim by prim, prints
  every prim with its binding and three sample pixels, and writes the PNG.
- `--mat-bench` times a 512 by 512 frame of one quad with one Principled surface
  and a 50,000 triangle mesh at the same size, three runs each.

## Tests and scenarios

The unit tests in `src/shader.rs` and `src/matrender.rs` (including VEX surface
inputs and outputs, the plain-diffuse default, output clamping, compile-error
fallback, the displacement clamp and the renderer check) and fifteen scenario
files in `tests/mat/`, run by `every_mat_scenario_file_passes` in
`src/mat_scenarios.rs`. The numbers they prove:

| Scenario | Proves |
| --- | --- |
| `diffuse_head_on.json` | base 0.5 facing one unit light is 0.5 |
| `lambert_60.json` | the same surface lit sixty degrees off is 0.25 |
| `mix_ends.json` | Mix at t = 0, 0.5 and 1 is 0, 0.5 and 1 |
| `fresnel_ends.json` | Fresnel is 0.04 at 0 degrees and 0.919 at 89 degrees |
| `metallic_highlight.json` | roughness 0.02 keeps the lobe within 1% of 15 degrees, roughness 1 spreads it over 10%, and the sharp peak is over ten times the broad one |
| `checker_uvs.json` | two UVs give the two checker colours |
| `bump_tilt.json` | a bump from a linear height tilts the normal to 45 degrees |
| `normal_map.json` | a normal map colour (1, 0.5, 0.5) gives the tangent direction |
| `render_quad.json` | a quad filling 16 by 16 is 0.5, byte 128, in every pixel |
| `render_lambert.json` | the same quad at sixty degrees is 0.5 of white, byte 128 |
| `render_grid.json` | a 20 by 12 grid is 480 triangles and shades its colour |
| `stage_two_materials.json` | two bound materials and one unbound prim shade as red, green and the default, and the material prims carry `outputs:surface`, `info:id` and their inputs |
| `cycle_error.json` | a loop in the graph is refused with a message naming it |
| `bad_output.json` | an Output on a Constant is refused because it needs a Principled |
| `unknown_node.json` | an unknown node kind is refused by name |

## Speed

Release build, one CPU thread, this machine:

| Frame | Triangles | Time |
| --- | --- | --- |
| 512x512, one quad, one Principled | 2 | 60.4, 60.8, 62.4 ms |
| 512x512, one quad, 50,000 triangles | 50,000 | 123.0, 132.0, 133.7 ms |

The demo frames are `assets/demos/mat_sop.png` and
`assets/demos/mat_stage.png`, both 640 by 400, written by `--mat-render` and
`--mat-stage`.

## What materials cannot do

- No texture files: no image is sampled in a shader except the 2x2 table inside
  UV Lookup.
- No MaterialX file format and no MtlX node library.
- No UsdShade file read or write: we write the prims into our own stage model and
  flatten to ASCII `.usda`, but nothing reads a `.usda` `Material` prim back into
  a graph.
- No IOR glass, refraction or transmission; `specular` scales the dielectric
  reflectance but nothing bends a ray.
- No subsurface scattering, sheen, clearcoat or thin film.
- No layered materials, no masks, no material variants or overrides.
- No subdivision, and VEX Displacement exists only on the Material Network
  node, not on stage materials. Geometry is otherwise shaded as it arrives.
- No texture projection other than UV and the tangent frame.
- No GPU and no threads: one CPU thread, one ray per pixel.
- No ambient occlusion, motion blur or depth of field. Scene-light shadow rays
  and VEX shadows exist in the direct renderer and in `matrender::render_lights`;
  the preview sphere's two-light rig has no shadows.
- No separate VEX light asset, area-light VEX shape, light filter or photon
  shader; VEX Light and VEX Shadow are options on the existing lights.
- No Karma-class renderer: no path tracing, no light sampling, no importance
  sampling.
