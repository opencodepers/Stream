# Metaballs

The **Metaballs** SOP blends implicit field elements built from ordinary input
geometry into one smooth polygon mesh. It sits in the `Create` node family and
is available from the **New Node** shelf, the network **Add** menu, the CLI and
the browser build. The docs scene `metaballs` (`--ui-shot metaballs`,
`?pane=metaballs`) shows five positive element shapes and one negative cutter
blended into a single mesh with a hole through its plate.

## Element shapes

The SOP reads input geometry (input 1) and splits it into connected pieces by
spatially welding coincident points, so a box made of six separate faces or a
sphere with a seam still counts as one element. Each piece is recognised as
one of five shapes:

| Input geometry | Element | Field distance |
| --- | --- | --- |
| `Sphere` mesh, or a uniformly scaled `Sphere` translated anywhere | **Sphere** | `distance / radius` |
| A `Sphere` scaled unevenly on X, Y and Z (an axis-aligned ellipsoid) | **Ellipsoid** | `length((p - center) / axes)` |
| `Capsule` mesh translated anywhere (axis-aligned) | **Capsule** | distance to the segment, divided by the radius |
| `Grid` or another flat planar sheet | **Plane** (finite rounded rectangle) | distance to the rectangle, divided by the falloff reach |
| `Box` mesh (one face per side, any divisions) | **Box** | distance outside the box, divided by the falloff reach |
| A geometry with points and no polygons | one **Sphere** per point | `distance / radius`; a point `radius` attribute overrides the default `0.5` radius |

A translated shape keeps its type, and a sphere stays a sphere under rotation.
Ellipsoids, capsules, boxes and planes are recognised when they are aligned to
the world axes (translation and axis scaling are fine; rotation is not).
Any other component, such as a torus, reports a readable cook error that names
the component and its centre position instead of silently making a wrong
shape.

The default falloff reach of a plane is `0.35 * min(half_u, half_v)` and of a
box `0.25 * min(half_x, half_y, half_z)`. A float `radius` attribute on the
piece's primitives or points overrides that reach and the radius of point
spheres. **Radius scale** multiplies every sphere radius, capsule radius,
ellipsoid axis and plane or box reach.

## Parameters

| Parameter | Range | Default | Meaning |
| --- | --- | --- | --- |
| **Kernel** | Wyvill 6-4-3, Blinn, Quadratic, Inverse distance | Wyvill 6-4-3 | Falloff shape of every element |
| **Threshold** | 0.01 to 4.0 | 0.5 | Iso value of the surface |
| **Resolution** | 8 to 128 | 44 | Marching cube cells along the longest field axis |
| **Radius scale** | 0.05 to 4.0 | 1.0 | Multiplies all element radii and reaches |
| **Weight** | -4.0 to 4.0 | 1.0 | Multiplies all element weights |
| **Padding** | 0.0 to 1.0 | 0.12 | Extra empty space around the field bounds as a fraction of the extent |

### Kernels

Each kernel is compact: it is `1` at the element centre (`x = 0`), falls
monotonically and reaches `0` at the support edge (`x = 1`). Nothing outside
`x = 1` contributes.

- **Wyvill 6-4-3:** `1 - 22/9 x^2 + 17/9 x^4 - 4/9 x^6`
- **Blinn:** `(1 - x^2)^3`
- **Quadratic:** `(1 - x^2)^2`
- **Inverse distance:** `(1 / (x + 1/4) - 0.8) / 3.2`

The field is the weighted sum of the kernels:

```
F(p) = sum over elements i of  weight_i * kernel(kernel_i, x_i(p))
```

The solid is `F(p) >= Threshold`; the mesh is the `F(p) = Threshold` surface.
For one element of weight `w`, the surface sits at the normalised distance
`x` where `kernel(x) = Threshold / w`. With the Wyvill kernel at the default
threshold `0.5` and weight `1`, the surface is at `x = 0.5`, so a sphere of
radius `r` and Radius scale `1` shows a blob of radius `0.5 r`.

### Negative fields and per-element weights

A float `weight` attribute on the piece's primitives (the natural target of an
**Attribute Wrangle** with **Run Over: Primitives**, for example
`@weight = -2.2;`) or on its points scales that element. Negative weights
subtract field, which cuts holes and dents: the cutter in the `metaballs`
scene punches a round hole through the plate. Every element weight is then
multiplied by the SOP **Weight** parameter.

`Merge` pads a float column that only one branch carries with zeros, so a
weight of `0` means *unset* and falls back to `1.0`. Use a negative weight to
subtract an element, a small positive weight to make it weak, or delete the
piece to remove it. A SOP **Weight** of `0` switches every element off and
reports that no element has weight.

### Resolution and bounds

The field bounds are the union of every element's support bounds expanded by
`Padding * extent` plus at least two voxels on every side, so the surface
closes inside the grid. The grid has `Resolution` cells along its longest axis
and a square cell size along the other axes. A cook that would need more than
400,000 field samples is refused with a message that asks for a lower
**Resolution** or **Radius scale**. Invalid settings (zero or non-finite
threshold, resolution outside 4 to 128, non-positive radius scale, non-finite
weight, negative padding, unknown kernel) report clear cook errors. If the
field never reaches the threshold (for example a threshold of 3 on a lone unit
sphere) the node returns empty geometry and reports the threshold in the error.

## Polygonisation and mesh

1. The field is sampled at every grid corner.
2. Marching cubes visits every cell. Each cell edge whose corners lie on
   opposite sides of the threshold gets one intersection vertex, placed by
   linear interpolation and then moved toward the true iso-surface with two
   clamped Newton steps along the field gradient.
3. Each cube face with two crossings gives a segment. An ambiguous face with
   four crossings uses the average of its four corner values to decide which
   diagonal corners are isolated; the neighbouring cell sees the same values,
   so both cells choose the same pairing and no cracks open.
4. Segments inside the cell are chained into closed loops. A three-vertex loop
   is a triangle, a **four-vertex loop is stored as one logical quad**, and
   larger loops stay as logical polygons (fanned to triangles for rendering).
5. Crossing vertices are cached by grid edge, so neighbouring cells share them
   and the output is one welded, closed manifold mesh: every undirected edge
   is shared by exactly two faces. Loops are oriented so their normal points
   out of the solid (`-gradient`).
6. Vertex normals are the normalised negative field gradient, which gives
   smooth shading straight from the field. Vertices where the gradient vanishes
   fall back to the area-weighted face normal.
7. Each vertex also gets a `Cd` colour from a smooth blue-teal-amber height
   gradient, so the mesh is readable in the viewport, the browser view and
   exported files without a material.

Detail attributes on the output report `metaball_elements`,
`metaball_samples` (grid corner count), `metaball_quads` and
`metaball_threshold`; the Geometry Spreadsheet shows them in the Detail view.

## Rendering, export and tests

The viewport, browser view, `--render` headless renderer, OBJ (`v`, `vn`,
faces), glTF and GLB (`POSITION`, `NORMAL` and UV-less primitives), and `.bgeo`
(logical quads, point normals and `Cd`) all carry the polygonised mesh and its
normals. The parametric element list is not stored in the output geometry: the
SOP emits a polygon mesh like any other.

Tests live in `src/metaball.rs` (`metaball::tests`, eight unit tests) and
`src/app.rs` (`metaballs_docs_scene_polygonises_a_blended_manifold_mesh`, the
docs-scene test): kernel normalisation, compact support and monotonic falloff;
analytic sphere radius for all four kernels; manifold edge counts and quad
topology; recognition and blending of all five shapes; individual shape size
against the analytic surface; negative-weight dent and cavity tests; weight
scale; resolution and triangle count; every invalid parameter path; point
spheres and zero-weight behaviour; the SOP through `nodes::evaluate`; OBJ,
glTF, GLB and `.bgeo` exports; and the `metaballs` docs scene (six elements,
quads, manifold edges, crater rim and bounds).

## Limits

- Only the five element shapes are supported, and ellipsoids, capsules, boxes
  and planes must be world-axis aligned. Rotated ellipsoids, capsules or boxes
  and arbitrary meshes report an error rather than being fitted.
- A plane is a finite rounded rectangle, not an infinite half-space. A box's
  field is solid inside the box with falloff only outside, so a box smaller
  than a voxel can be missed.
- Quads appear where a marching cube loop has four vertices; the output is not
  an all-quad remesh, and triangles and larger n-gons remain.
- The field is a single scalar grid. There are no vector fields, colours per
  element, groups or attributes carried from the source elements onto the
  output mesh, and no UVs.
- The default output material has no texture; the `Cd` gradient is display
  colour only. Materials can be assigned downstream as for any polygon mesh.
- A cook is single-threaded and capped at 400,000 field samples; the browser
  build runs the same code and has the same limits.
- The SOP is a static mesh generator: there is no animation, blend shape or
  dynamics on the elements.
