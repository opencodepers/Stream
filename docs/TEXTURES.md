# Texture files in shaders and MaterialX

Stream materials now sample real image files. A **Texture VOP** reads PNG or JPG pixels, a **UV VOP** and the **UV Texture SOP** give the surface UV sets and a tangent frame, the renderer and both previews shade with the same image, and the material exports to MaterialX and to glTF/GLB with its textures embedded.

![Textured material network: UV Set to Checker File to Surface Colour, the checker thumbnail on the canvas, and the shaded sphere in the Scene View and preview](shots/textures/canvas-1440x900.png)

![Rendered textured sphere](shots/textures/surface-1440x900.png)

## Texture references

A texture reference is one of:

- a **file path** on desktop (`assets/wood.png`, `docs/shots/textures/checker.png`);
- a **data URI** (`data:image/png;base64,...`) that works in the desktop and browser builds;
- a **base64 reference** (`base64:...` or `b64:...`), or a bare base64 image string of 64 or more characters with no path separators.

PNG and JPEG decode through the shared `image` path. The browser build has no filesystem, so a file path there returns a clear error telling you to use a data URI or base64; the material still shades with the magenta placeholder instead of crashing or turning black.

## Texture VOP

The Texture node has the usual `uv` input and these parameters:

| Parameter | Values |
| --- | --- |
| File | path, data URI or base64 reference |
| Tiling U, Tiling V | UV scale (default 1, 1) |
| Offset U, Offset V | UV offset (default 0, 0) |
| UV Set | `uv` or `uv2` |
| Wrap | `Repeat`, `Clamp`, `Mirror` |
| Normal Map | off = colour image, on = tangent-space normal map |
| Strength | normal-map strength (default 1) |

With default settings the Texture node compiles to the legacy `texture(file, uv)` call. Any other tiling, offset, wrap, UV set, normal-map flag or strength compiles to `texture_wrap(...)` or `texture_normal(...)`. The normal-map form decodes the RGB image as a tangent-space vector, scales X and Y by Strength, keeps Z positive, and transforms it by the surface tangent, bitangent and normal into a world-space shading normal. Wiring it to an Output target `N` changes the normal the renderer lights with.

Sampling is bilinear with wrap applied inside tiling and offset: Repeat wraps modulo the image size, Clamp pins to the edge texel, and Mirror reflects at the edges.

## UV VOP and UV Texture SOP

The **UV VOP** has no inputs and a `UV Set` choice of `uv` or `uv2`; it outputs the selected two-component texture coordinate. The **UV Texture SOP** writes `uv` from the chosen axis projection and scale, writes `uv2` as a second swapped-axis set for the `uv2` choice, and writes per-point `tangent` and `bitangent` attributes computed from the UV derivatives and surface normals. The renderer's material mesh also builds a tangent frame from the triangle UV derivatives, so a UV VOP, a file texture and a normal map all share one consistent frame even on generated geometry.

## Previews and rendering

- The **Material Network preview** compiles and renders the same material as the headless renderer.
- The **Scene View CPU overlay** renders textured VOP materials and scene lights with the CPU material renderer.
- The **VOP Network canvas** draws a thumbnail of a Texture node's image on its card; a missing image uses the same magenta placeholder.
- `stream --scene scene.json --render out.png --width W --height H` renders a scene whose display chain contains the textured material, and prints a warning to stderr for a missing texture.

## Missing textures

`Texture::load_reference` validates and decodes the reference. On failure:

- the shader uses a magenta/dark checker placeholder (never black, never a panic);
- the VOP canvas card shows the placeholder image and marks the node;
- the Material pane and headless render print the readable error (`Texture '...': could not read file: ...`);
- `stream shader export` refuses to export with that error;
- glTF/GLB export refuses with the same error.

## MaterialX export

Export a scene's Material Network, or the default material when no scene is given:

```sh
stream shader export scene.json --mtlx material.mtlx
stream shader export scene.json --mtlx material.mtlx --gltf mesh.glb
stream shader export --gltf material.gltf --net textured --frame 1
```

The exporter walks the VOP graph from its Output targets (`Cd`, `N`, `rough`, `refl`, `emit`) and writes the nodes the graph uses: `<texcoord>` for a UV VOP (index 0 or 1), `<image>` for a Texture node with its `file`, address mode (`periodic`, `clamp`, `mirror`), `scale` tiling and `offset`, a `<normalmap>` for a normal-map Texture, math, constant and noise nodes, and a `<standard_surface>` under `<surfacematerial>` with the root `<output>`. Graph materials export their Principled inputs and connected nodes. Base64/data-URI images are written beside the `.mtlx` file as `texture_<id>.png` and referenced by file name.

`src/shader_export.rs` also contains `parse_mtlx`, a small validating XML reader that resolves every `nodename` and records images, nodes and the output; the MaterialX proof test parses the exported document with it and with an independent test parser.

The exporter supports Graph and VOP Network materials. A VEX Surface snippet is not a node graph and returns a clear error instead of an empty document. MaterialX **import** is not implemented.

## glTF and GLB export

```sh
stream export scene.json --gltf mesh.glb   # binary GLB with an embedded BIN chunk
stream export scene.json --gltf mesh.gltf  # JSON glTF with a data-URI buffer
stream shader export scene.json --gltf mesh.glb
```

The exported document carries:

- `POSITION`, `NORMAL`, `TEXCOORD_0` and, when the geometry has `uv2`, `TEXCOORD_1`;
- a PBR material with base colour factor/texture, metallic/roughness factors and a `normalTexture` when a normal-map Texture is wired to `N`;
- PNG image data embedded in the same buffer as the geometry (`images` with `bufferView` + `mimeType`, `textures`, `samplers`), so the GLB contains the image bytes;
- sampler wrap modes (repeat, clamp, mirror) and `KHR_texture_transform` scale/offset when tiling or offset differs from defaults;
- the texture's chosen UV set as `texCoord`.

The previous geometry-only glTF export (`gltf_json`) remains for callers that do not attach a material.

**UDIM tiles and UV bake:** when the geometry has a multi-tile `UdimTiles` layout, the exporter splits mesh primitives by triangle tile and gives each primitive the material of its tile. With a `UvBake` result it writes one PNG per used tile beside the model (`model_1001.png`, `model_1002.png`, ...), referenced by external `uri` in `.gltf` and embedded in `.glb`, and one texture and material per tile (`StreamMaterial_1001`, ...); without a bake the scene material's textures are replicated per tile. PNG row 0 is v = 0, the same convention as Stream textures. See [docs/UV.md](UV.md).

## Proof and files

- `tests/shader_textures.rs` covers real PNG and JPG pixels, base64 matching the file path, repeat/clamp/mirror sampling, a normal map changing shading, an embedded GLB with UV sets and normal texture, a MaterialX export parsed back, and missing-texture errors with the magenta placeholder.
- `docs/shots/textures/canvas-1440x900.png`, `canvas-1280x800.png`, `surface-1440x900.png`, `surface-1280x800.png`.
- `src/texture.rs` (loader, wrap, placeholder, base64), `src/shader_export.rs` (MaterialX writer/parser and glTF material summary), `src/geometry_types.rs` (glTF/GLB document and binary writer), `src/vop.rs` (Texture and UV VOPs), `src/vex/stdlib.rs` (`texture_wrap`, `texture_normal`), `src/sop_deform2.rs` (UV Texture SOP), `src/shader.rs`, `src/matrender.rs`.
