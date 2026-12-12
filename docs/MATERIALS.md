# Materials and shaders

A material in Stream is a graph of shading nodes that runs per pixel. The model
lives in `src/shader.rs`, the renderer that feeds it points lives in
`src/matrender.rs`, and the graph is edited in a Material Network SOP node and
its pane. It is our own model: it does not borrow the COP image model, and a
material is not an image.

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

A `SurfaceShader` is either a compiled graph or one fixed `Shaded`
(`SurfaceShader::fixed`). The renderer takes the same path for both, so a stage
material with no graph and a graph with one Output cost the same to shade.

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

There are no shadows, no global illumination, no environment light and no
multiple bounces: two directional lights, one ray per pixel.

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
Project, Time, and every VEX code node. There is no VOP-to-VEX compilation.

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

## The renderer

`matrender::render` takes meshes, a camera, lights, an ambient colour and a
resolution, and returns a `Frame` of linear `Vec3` values and a `Stats`. It
builds one flat triangle list, one BVH over it (median split, four triangles per
leaf), traces one ray per pixel with Möller-Trumbore, interpolates the normal and
UV from the hit, and shades.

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

Twelve unit tests in `src/shader.rs` and five in `src/matrender.rs`, and fifteen
scenario files in `tests/mat/`, run by `every_mat_scenario_file_passes` in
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
- No displacement and no subdivision: the geometry is shaded as it arrives.
- No texture projection other than UV and the tangent frame.
- No GPU and no threads: one CPU thread, one ray per pixel.
- No shadows, ambient occlusion, environment light, motion blur or depth of
  field.
- No Karma-class renderer: no path tracing, no light sampling, no importance
  sampling.
