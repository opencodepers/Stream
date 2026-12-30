# VEX

Stream has a real VEX interpreter for the Attribute Wrangle SOP, the CVEX SOP
runner, the POP Wrangle and VOP nodes, the DOP VEX Microsolver, the VEX CHOP
and the VEX Generator and VEX Filter COPs. It parses a snippet once, then runs
it over points, primitives, vertices, the detail, DOP steps, CHOP samples, COP
pixels or CVEX runs. It also has an optional register bytecode compiler and
virtual machine (VCC), described in [VCC.md](VCC.md); the interpreter remains
the default. It is not a Houdini compiler, but it covers the language that
most wrangles use.

Source: `src/vex/lexer.rs`, `src/vex/ast.rs`, `src/vex/eval.rs`,
`src/vex/stdlib.rs`, `src/vex/vm.rs`. Tests: `tests/vex/` and
`src/vex/tests.rs`.

## Types

| Type | Literal | Notes |
| --- | --- | --- |
| `int` | `3`, `0x1f` | 64-bit inside VEX, 32-bit in attributes |
| `float` | `1.5`, `2.0` | stored as f64 inside VEX |
| `vector2` | `{1, 2}` | two components |
| `vector` / `vector3` | `{1, 2, 3}` | three components |
| `vector4` | `{1, 2, 3, 4}` | four components |
| `matrix2` | `matrix2(...)` | row major, 4 values |
| `matrix3` | `matrix3(...)` | row major, 9 values |
| `string` | `"text"` | UTF-8 |
| `dict` | `{"key": 1}` | string keys |
| arrays | `int a[] = {1, 2};` | arrays of any type, including vectors |

Casts happen where Houdini casts: `int` to `float`, `float` to `int`
(truncation), scalars to vectors (splat), vectors to smaller vectors
(truncation), and arrays of numbers to vectors. Assigning a vector to a float,
or a string to a number, is an error.

## Control flow

```vex
if (@P.y > 0) { ... } else if (@P.x > 0) { ... } else { ... }

for (int i = 0; i < 4; i++) { ... }
foreach (int value; values) { ... }
while (cond) { ... }
do { ... } while (cond);

break;
continue;
return value;
```

Functions have typed parameters, optional defaults, and may call each other or
recurse. Scopes nest, so an inner declaration shadows an outer one.

```vex
float wave(float x, float frequency = 2.0) {
    return sin(x * frequency);
}

float a = wave(@P.x);
float b = wave(@P.x, 4.0);
```

## Operators

Arithmetic `+ - * / %`; comparison `== != < <= > >=`; logical `&& || !`
(short-circuit); bitwise `& | ^ ~ << >>`; ternary `?:`; assignment `=` and
compound `+= -= *= /= %= &= |= ^= <<= >>=`; increment and decrement, prefix and
postfix.

Vectors use component-wise arithmetic and scalar broadcast. `matrix3 * vector`
is a matrix multiply. `vector * matrix3` treats the vector as a row.
Comparison and bitwise operators use numbers.

## Structs

A struct has named fields, in declaration order, and the same name builds a
value with the constructor:

```vex
struct Particle {
    float mass;
    vector pos;
    int ids[];
}

Particle p = Particle(2.5, {1, 2, 3}, {4, 5});
p.pos += {0, 1, 0};
@p_mass = p.mass;
```

A struct body can also declare methods after its fields. A method has a
return type, a name, typed parameters with optional defaults and a block body:

```vex
struct Particle {
    vector pos;
    float mass;

    float kinetic() {
        return 0.5 * mass * dot(pos, pos);
    }

    void push(vector delta) {
        pos += delta;
    }
}

Particle p = Particle({1, 2, 3}, 2.5);
p.push({0, 1, 0});
@P = p.pos;
```

Inside a method the fields and `this` are in scope; `field = value` and
`this.field = value` both write the field back to the receiver, so a `void`
method can change the value it was called on. `return` yields a value and
falling off the end returns zero. Calling a method on a non-struct, a missing
method, the wrong argument count or an error inside a method reports the same
runtime error in the interpreter and the bytecode VM, because the VM's
`MethodCall` instruction calls the same `call_method` implementation.

Field reads and writes work on any struct value, including one returned from a
user function. The constructor needs one value per field and casts each value
to the field type. A missing field, a repeated field name, a struct with no
fields, or a constructor with the wrong number of values is a compile or
runtime error.

## Standard library

72 built-in functions in `src/vex/stdlib.rs`:

- Casts and constructors: `float`, `int`, `string`, `vector`, `vector2`,
  `vector3`, `vector4`, `matrix2`, `matrix3`.
- Maths: `length`, `distance`, `normalize`, `dot`, `cross`, `lerp`, `fit`,
  `fit01`, `clamp`, `abs`, `floor`, `ceil`, `round`, `frac`, `min`, `max`,
  `pow`, `sqrt`, `exp`, `log`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`,
  `atan2`, `radians`, `degrees`.
- Noise and random: `noise`, `curlnoise`, `rand`.
- Channels: `ch`, `chf`, `chv`, `chi`, `chiramp`. In a SOP or POP they read the
  node's spare parameters; in a VEX CHOP they read the input channels (and
  geometry inputs).
- Strings and arrays: `sprintf`, `strlen`, `find`, `substr`, `split`, `join`,
  `tostring`, `atof`, `atoi`, `len`, `append`.
- Geometry: `point`, `prim`, `vertex`, `npoints`, `nprims`,
  `setpointattrib`, `setprimattrib`, `setvertexattrib`, `setdetailattrib`.
- Geometry queries: `neighbours`, `primuv`, `intersect`, `xyzdist`.
- Geometry creation: `addpoint`, `addprim`.

## Geometry queries

| Function | Returns |
| --- | --- |
| `neighbours(0, ptnum)` | point numbers that share an edge, sorted, once each |
| `primuv(0, "attrib", prim, uv)` | the point attribute at a uv position on a triangle |
| `intersect(0, origin, dir, pos, uv, dist)` | the first primitive a ray hits, or -1 |
| `xyzdist(0, origin, prim, uv)` | the distance to the closest point on the mesh |

`primuv` puts point 0 at uv (0, 0), point 1 at (1, 0) and point 2 at (0, 1).
Values outside the triangle extrapolate, as in Houdini.

`intersect` and `xyzdist` fill their last arguments, as Houdini's reference
arguments do, so the caller has to pass variables:

```vex
vector pos, uv;
float dist;
int prim = intersect(0, @P, {0, -1, 0}, pos, uv, dist);
if (prim >= 0) {
    @Cd = pos / 10.0;
}

int nearest = -1;
vector nearest_uv;
float gap = xyzdist(0, @P, nearest, nearest_uv);
```

Queries read the **input** geometry, as `point()` does. `neighbours` counts
shared edges from the triangle list, so a point that only shares a corner is
not a neighbour.

## Geometry creation

| Function | Returns |
| --- | --- |
| `addpoint(0, pos)` | the new point number |
| `addprim(0, "poly", a, b, c)` | the new primitive number |

A new point gets a white colour, a Y normal and a scale of one, so every point
column keeps the same length. `addprim` builds triangles: `"poly"`, `"tri"`
and `"triangle"` take exactly three points, and any other kind is an error
that names the limit. A new point or triangle can be used later in the same
snippet, for example in a detail run that builds a fan.

## Geometry access

| Variable | Meaning |
| --- | --- |
| `@P` | point position; in a primitive run, the centroid (read-only) |
| `@Cd` | colour, point, primitive, vertex or detail depending on the run |
| `@N` | normal; in a primitive run, the face normal (read-only) |
| `@uv` | point `uv` attribute |
| `@v` | point velocity attribute |
| `@id` | integer `id` attribute; 0 when absent |
| `@pscale` | point scale |
| `@ptnum` | current point number |
| `@numpt` | point count |
| `@primnum` | current primitive number, or -1 outside a primitive run |
| `@numprim` | primitive count |
| `@vtxnum` | current vertex number |
| `@elemnum` | current element number |
| `@Time` | current time in seconds |
| `@Frame` | current frame |

Any other `@name` reads a custom attribute. Reading an attribute that does not
exist is a runtime error, not zero. Writing creates a float, vector, array,
string, dict or string-array attribute, chosen from the assigned value.
Type-prefixed names work as in Houdini: `s@label` is a string, `d@info` is a
dict (read keys with `d@info.word`), and `s[]@tags` is a string-array
attribute; `f@`, `i@`, `v@` and the other type prefixes are accepted too.
Component writes such as `@P.y += 1` and `@Cd.r = 1` work, and dict member
assignment updates the dictionary and writes the column back.

`point(0, "P", index)` reads the **input** geometry, so a neighbour write in
the same run is not visible to `point()`. `setpointattrib(0, "P", index, value)`
writes a neighbour; like Houdini, the write may be overwritten later because
points run in order.

## Run modes

The Attribute Wrangle node has a **Run Over** parameter:

| Mode | Elements | Notes |
| --- | --- | --- |
| Points | every point | default; `@P`, `@Cd`, `@N`, `@pscale` are point data |
| Primitives | every triangle | `@P` and `@N` are read-only centroid and face normal |
| Vertices | every triangle corner | `@P` reads the corner's point; `@Cd` is a vertex attribute |
| Detail | once | `@P` and `@N` are unavailable; use detail attributes |

## VEX in DOPs

The DOP Network has a **VEX Microsolver** chain node. It runs once per step,
after Rigid Body and before Lifetime, with `VEXpression`, a **VEX run over**
choice (Points, Primitives, Volumes) and a **VEX group** filter (All, Rigid,
Wire, Ripple, Static). It uses the same interpreter and built-ins as the SOP
and POP contexts.

For each selected object the snippet runs over its geometry. Rigid and static
geometry is moved to world space first. These attributes are readable and
writable:

| Attribute | Type | Meaning |
| --- | --- | --- |
| `@P` | vector | world point position; writing it moves the object |
| `@v` | vector | object velocity |
| `@mass` | float | object mass |
| `@orient` | vector | orientation as Euler XYZ radians (Stream stores Euler angles; Houdini uses a vector4 quaternion) |
| `@w` | vector | angular velocity |
| `@force` | vector | extra force for the next Rigid Body step (`force / mass * dt`, then cleared) |
| `@dop_id` | float | object id |

Field values keep their own names: `@ripple` and `@wave_velocity` on a ripple
object, `@wire_tension`, `@wire_rest`, `@dop_prev` and `@dop_base` on a wire
object. Writing them stores the new values on the object geometry, and the
next step uses them. `@Cd`, `@N`, `@uv` and the other point attributes work
too.

```vex
// Hover a rigid body and push it sideways every step.
@force += {0, 9.5, 0};
@v.x += 0.4;
@w = {0, 1.2, 0};
```

A primitive run exposes the same object attributes on the primitive class
and copies point field attributes to each primitive for reading.

A volume run (VEX run over = Volumes) runs once per voxel over every
dense volume in the selected object's geometry. Each volume field binds as
`@<field>` (`@density` for a field named density), `@P` is the voxel centre
in volume space, and `@Cd`, `@N` and custom attributes work as usual. Writing
`@density = ...` stores the new sample back in the volume grid; writing a new
float attribute such as `@temperature = @density * 2.0;` creates a new volume
with the same shape, origin, voxel size and resolution. `volumesample("name",
@P)` still reads any field in the object's volumes. Objects without volumes
are skipped; if no selected object carries a volume, the run reports `no
volume data on the selected objects` as before. Edited volumes reach the next
step and are copied to the DOP SOP output. The proof is
`src/dop.rs::tests::the_vex_microsolver_runs_over_volumes_and_writes_fields`.

```vex
// Dissolve a gas field and create a matching temperature field.
@density *= 0.98;
@temperature = @density * 2.0;
```

A compile or runtime error discards the whole microsolver run for that step,
leaving the simulation identical to a cook without the microsolver. The DOP
pane shows `step N: <message>` under the VEX Microsolver heading and the error
also appears above the object table. The simulation keeps cooking later
steps. The proofs live in `src/dop.rs`: a force changes the next step and the
final position, an error leaves the state bit for bit equal, solver data and
primitive runs work, and the microsolver saves and reloads with the scene.
Screenshots are in `docs/shots/vex-dops/`.

## VEX in CHOPs

The CHOP Network has a **VEX** chain node. It has two text fields: a
**Channel declaration** line and a **VEXpression**. The declaration line
declares the output channels the way Houdini's VEX CHOP does, for example:

```vex
float out1 = sin($T * 6.2832);
```

Each declared channel becomes a CHOP channel at the network rate and sample
count. The declaration line may only hold scalar `float` or `int` channel
declarations, one per channel. The VEXpression runs once per sample across the
whole CHOP range, after the declarations, so it can assign declared channels
and input channels.

These variables are available in both fields:

| Variable | Meaning |
| --- | --- |
| `$T` | time in seconds from the start of the range, `$C / $V` |
| `$FF` | frame, starting at the CHOP Network Start frame |
| `$C` | sample index, 0 to `$NC - 1` |
| `$NC` | number of samples in the CHOP range |
| `$V` | sample rate in samples per second |

When the node has an input, every input channel is readable by its own name,
for example `wave`, or `$wave`, or `ch("wave")`. The input channel value at the
current sample is used. The output keeps all input channels in their original
order, with the snippet's changes, and then appends each declared channel that
does not replace an input. A declared channel with the same name as an input
replaces it in place, and an assignment such as `wave = wave * 0.6;` modifies
the input channel. Input channels are resampled onto the network's sample grid
when their rate or count differs.

```vex
// Channel declaration
float pulse = sin($T * 6.2832);
float lift = 0.5 + 0.5 * sin($FF / $V * 6.2832);

// VEXpression
wave = wave * 0.6;
pulse = pulse * (0.5 + $C / $NC);
```

With no input and no declarations, the node reports
`VEX CHOP declares no channels`. A compile or runtime error leaves the input
channels unchanged, stops the network cook and is shown in the CHOP pane under
the VEX node as `No error` or the error text (`sample N: <message>` for a
runtime error, `line L, column C: <message>` for a compile error). The error
also appears above the result list. The VEX node is a normal chain node and
saves and reloads with the scene. Its proofs live in `src/chop.rs` and
`tests/chop/vex_chop.json`; screenshots are in `docs/shots/vex-chops/`.

## VEX in COPs

The COP Network has two VEX nodes, both with one **VEXpression** field:

- **VEX Generator** has no input. It makes a new RGBA 32-bit float picture at
the network's Width and Height and runs the snippet once per pixel. The pixel
starts black and opaque (`@Cd = {0, 0, 0}`, `@A = 1`), and the snippet sets
`@Cd` (red, green, blue) and `@A` (alpha).
- **VEX Filter** takes one input image and runs the snippet once per pixel at
the input's resolution. The pixel starts with the input colour in `@Cd` and
the input alpha in `@A`; the snippet reads and writes those to form the result.
The original input pixel is always readable as `@input`, so a snippet can keep
the source after it changes `@Cd`. Input planes other than R, G, B and A pass
through unchanged.

These variables are available in both nodes:

| Variable | Meaning |
| --- | --- |
| `$X` | pixel column, 0 on the left |
| `$Y` | pixel row, 0 on the top |
| `$W` | image width in pixels |
| `$H` | image height in pixels |
| `$U` | normalised column, `$X / ($W - 1)`, 0 to 1 |
| `$V` | normalised row, `$Y / ($H - 1)`, 0 to 1 |
| `$T` | current time in seconds, scene frame / 24 |

These pixel values are readable and writable in both nodes:

| Name | Type | Meaning |
| --- | --- | --- |
| `@Cd` | vector | red, green and blue; starts at 0, 0, 0 in a generator and at the input colour in a filter |
| `@A` | float | alpha; starts at 1 in a generator and at the input alpha in a filter |
| `@input` | vector4 | original input pixel red, green, blue and alpha; filter only, read-only |

The pixel values are not clamped: they stay whatever float the snippet writes,
as the rest of the COP pipeline does. A filter reads a `vector` from `@input`
with a normal cast such as `vector src = @input;`, or reads one channel with
`@input.r`, `@input.g`, `@input.b` or `@input.a`. The generator has no input,
so reading `@input` there is a runtime error.

```vex
// VEX Generator: a moving colour gradient across U and V.
float w = 0.5 + 0.5 * sin($U * 8.0 + $T * 6.2832);
@Cd = { $U, $V, w };
@A = 1.0;
```

```vex
// VEX Filter: keep most of the source and warm the result.
vector src = @input;
@Cd = src * 0.6 + @Cd * 0.25 + { 0.15, 0.05, 0.0 };
@A = @A * 0.9;
```

A compile or runtime error leaves the input image unchanged and stops the
network cook. The COP pane shows `No error` or the error line under the selected
VEX node (`pixel (x, y): <message>` for a runtime error, `line L, column C:
<message>` for a compile error), and the error also appears above the preview.
Both nodes are normal COP chain nodes and save and reload with the scene. Their
proofs live in `src/cop.rs` and `tests/cop/vex_cops.json`; screenshots are in
`docs/shots/vex-cops/`.

## CVEX

The CVEX SOP is the snippet runner that other contexts can call. It has one
**VEXpression** field and a **Run Over** choice:

- **Points** (default) runs the snippet over every point of input 0 and outputs the same geometry with edits.
- **Surface** runs the snippet over every point of the second input, named
  `surface`. When that input is not wired, input 0 is used. The output is the
  surface geometry with its edits, so a snippet can read the surface point
  through `@P`, `@N` and `@uv` and write `@Cd` for each surface point.

The snippet is compiled once and then run once per point, so the per-run cost
is only the interpreter run. It uses the same lexer, parser and interpreter as
every other VEX node; there is no second parser.

These point values are readable and writable in both run modes:

| Name | Type | Meaning |
| --- | --- | --- |
| `@P` | vector | point position; writing it moves the point |
| `@N` | vector | point normal; starts at `{0, 0, 1}` when missing |
| `@Cd` | vector | point colour; starts at white when missing |
| `@A` | float | alpha attribute; starts at 1 |
| `@v` | vector | velocity attribute; starts at zero |
| `@up` | vector | up vector attribute; starts at `{0, 1, 0}` |
| `@uv` | vector | surface texture coordinate; surface run only, from the existing `uv` attribute or a planar X/Z projection of the bounds when missing |

The CVEX node also sees `@ptnum`, `@numpt`, `@Frame`, `@Time` and the node's
spare channels like a wrangle. `point()` and the other geometry queries read
the original input.

```vex
@P.y += 0.35 * sin(@P.x * 2.5);
@Cd = { 0.3 + 0.5 * @N.y, 0.62, 0.85 - 0.35 * @N.y };
@v = @up * 0.05;
@A = 1.0;
```

A compile error reports once as `line L, column C: <message>` and runs nothing:
the node returns its input unchanged. A runtime error reports the zero-based
point index as `run N: <message>`, restores that point to its values before the
run, and continues with the other points. The parameter pane shows `No error`
or the error line under the snippet. The node and its snippet save and reload
with the scene. Proofs live in `src/cvex.rs`; screenshots are in
`docs/shots/cvex/`.

## Fur CVEX

The **Fur CVEX** SOP runs one VEX snippet over fur or curve geometry from the
shared parser, cache and interpreter in `src/vex/`. It reads the ribbon hair
produced by Hair Guides (attributes `hair_id` and `hair_u`) and plain point
curves such as the Curve SOP (one curve in point order). The node has six
parameters:

| Parameter | Meaning |
| --- | --- |
| **VEXpression** | VEX snippet, compiled once per source |
| **Context** | `Point` runs once per selected point; `Curve` runs once per selected curve at its root point |
| **CVEX function** | Entry function name, default `cvex_begin`; `fur_shader`, `disp_shader` and `surface_shader` work the same way. An empty name, or `cvex_begin` when no such function exists, runs the top-level statements |
| **Group** | Point group name or numeric point list; empty or `*` selects all points. In Curve context a curve is selected when any of its points is selected |
| **Preserve Length** | After P edits, rescale each selected curve about its root so its original curve length is kept; `furscale` is applied after this |
| **Seed** | Seeds `@freq` per curve and gives deterministic results |

These values are readable in a Point run, and the curve names are also readable
in a Curve run:

| Name | Type | Meaning |
| --- | --- | --- |
| `@P` | vector | point position; writing it moves the point (Point) or the whole curve (Curve) |
| `@N` | vector | point normal, starts at `{0, 0, 1}` when missing |
| `@v` | vector | velocity attribute, starts at zero; writing it sets the curve velocity in Curve context |
| `@freq` | float | curve frequency: an existing `freq` value or a seeded value in 0.5..1.5 per curve |
| `@curveu` | float | position along the curve, 0 at the root and 1 at the tip (from `hair_u` or point order) |
| `@curveid` | float | curve id (from `hair_id` or `curveid`, else 0) |
| `@ptnum` | int | point number; equal to the input point index |
| `@npoints` | float | total point count of the geometry |
| `@curvenum` | float | curve index in order, 0-based |
| `@ncurves` | float | total curve count |
| `@curveLength` | float | length of this curve along its stations (ribbon middle line) |
| `@furscale` | float | output scale along the curve, starts at 1. Each point moves to `root + (P - root) * @furscale`, so a value below 1 shortens the curve |
| custom attributes | any | float or vector attributes can be read and written like a wrangle |

The node writes `curveu`, `curveid`, `curvenum`, `curveLength`, `freq`,
`furscale`, `ncurves` and `npoints` as point columns on its output, so they can
be inspected and travel downstream. In Curve context, writing `@P` translates
every point of the curve by the same delta, writing `@v` sets every point's
velocity, and a changed custom attribute is copied to every point of the curve.
A compile error reports once as `line L, column C: <message>`, runs nothing and
returns the input unchanged. The Parameters pane shows `No error` or the error
line. A runtime error puts the current point or curve back and continues.

```vex
void cvex_begin() {
    float wave = sin(@curveu * 3.14159) * 0.24;
    @P.x += wave;
    @P.z += wave * 0.5 * sin(@curveid * 1.3 + @freq);
    @v = { 0.0, 0.2 * @curveu, 0.0 };
    @furscale = 1.0 - 0.25 * @curveu;
    @fur_tip = @curveu;
}
```

The default snippet is a shorter form of this example: it bends every guide by
a sine of `@curveu`, tapers the tip with `@furscale`, writes `@v` and sets the
custom `@fur_tip` attribute. The unit tests in `src/cvex.rs` cover the sine bend,
one curve scaled by `@curveid`, `@furscale` shortening, Curve context with
`@curvenum`/`@curveLength`, named entry functions (`cvex_begin`, `fur_shader`,
`disp_shader`, `surface_shader`), group and seed filtering, scene save and load,
and compile errors with a line number. `tests/cvex_fur.rs` cooks a Hair Guides +
Fur CVEX scene through the real binary. Shots are in `docs/shots/cvex-fur/`
(1440x900, 1280x800 and `headless.png` with `scene.json` beside it).

## VEX surface and displacement shaders

The Material Network node has a **Material Type** choice. `Graph` (the default,
so old scenes stay unchanged) uses the shading graph. `VEX Surface` replaces the
graph with one VEX **VEXpression** field, compiled once through the same parser,
cache and interpreter as every other VEX node. There is no second parser and no
second renderer: the material still evaluates to the same `Shaded` answer and
draws through `src/matrender.rs`.

These values are available to a surface snippet:

| Name | Type | Meaning |
| --- | --- | --- |
| `@P` | vector | shading point position |
| `@N` | vector | surface normal |
| `@uv` | vector | texture coordinate; `z` is 0 |
| `@I` | vector | view direction, from the point to the eye |
| `@L` | vector | direction to the first light |
| `@Cd` | vector | surface colour; starts at `{0.8, 0.8, 0.8}` |
| `@refl` | float | specular strength output; starts at 0, clamped to 0..1 |
| `@rough` | float | roughness output; starts at 1, clamped to 0..1 |
| `@emit` | vector | emission output; starts at zero |
| `@alpha` | float | opacity output; starts at 1, clamped to 0..1 |

The standard noise, math, vector and other library functions are available.
`@refl` scales the dielectric reflectance, `@rough` sets the GGX roughness,
`@emit` adds emission and `@alpha` sets opacity. A snippet that sets nothing (or
an empty snippet) gives a plain diffuse surface of colour 0.8. Non-finite
outputs are clamped to safe defaults.

```vex
float n = noise(@P * 2.2);
float rim = pow(1.0 - clamp(dot(@N, @I), 0.0, 1.0), 2.0);
@Cd = { 0.18 + 0.35 * @uv.x, 0.3 + 0.4 * n, 0.72 - 0.3 * @N.y };
@refl = 0.75;
@rough = 0.2;
@emit = { 0.35, 0.12, 0.04 } * rim;
@alpha = 1.0;
```

A compile error reports once as `line L, column C: <message>`, runs nothing and
falls back to plain diffuse. The material pane shows `No error` or the error
line in the same flat style as the CHOP and COP panes. The material, its type,
snippet and parameters save and reload with the scene.

The **Displacement** choice adds a second VEXpression that runs over each
triangle corner before shading. It writes `@P` along `@N` using the same
inputs. The move is the difference between the returned and original `@P`,
clamped to the **Displacement Scale** parameter (0..1, default 0.25), so a bad
snippet cannot blow the mesh apart; a scale of 0 leaves the geometry unchanged
and a runtime error or non-finite result keeps the point where it was. Original
normals are kept. The pane and preview sphere, the Scene View and the headless
render all use `matrender`, the same material values and the same two-light
preview camera rig, so the same material gives the same picture in them.
`stream --vex-surface <out.png>` writes that default VEX Surface material on a
torus with no window (`--width` and `--height` choose the size).

Proofs live in `src/shader.rs` (inputs, outputs, plain diffuse default, output
clamping, compile-error fallback, displacement clamp), `src/matrender.rs`
(light direction and clamped displacement in the renderer), `src/graph.rs`
(scene round trip) and `docs/shots/vex-surface/` (screenshots at 1440x900 and
1280x800 plus `headless.png`).

## VEX light and shadow shaders

The Light and Light Object nodes have two VEX options. **Light Shader** is
`Plain` (the default, so old scenes stay unchanged) or `VEX Light` with a
**VEXpression** field. **Shadow Shader** is `Default` or `VEX Shadow` with a
**Shadow VEXpression** field. Both compile through the same parser, cache and
interpreter as every other VEX node (`src/vex/`); `src/light.rs` evaluates them
once per light sample for the direct renderer and the material renderer.

A VEX Light snippet runs at the shaded point and starts with the light's own
colour and intensity:

| Name | Type | Meaning |
| --- | --- | --- |
| `@P` | vector | shaded surface point |
| `@N` | vector | normal at that point |
| `@L` | vector | direction from the point to the light |
| `@Ldist` | float | distance from the point to the light (0 for a distant light) |
| `@Lpos` | vector | the light's own position; aliases `@lightpos` and `@lightP` |
| `@Cd` | vector | light colour, starting at the light's current colour |
| `@intensity` | float | light strength, starting at the light's current intensity |
| `@alpha` | float | shadow strength, starting at the default shadow test (0 lit, 1 blocked) |
| `@cone` | float | spot cone falloff, starting at the default cone factor (1 inside, 0 outside) |

The snippet writes:

- `@Cd`: the light colour.
- `@intensity`: the light strength; clamped to at least 0.
- `@alpha`: shadow strength, 0 no shadow and 1 full shadow, clamped to 0..1.
- `@cone`: spot cone falloff, clamped to 0..1. It is used for Spot lights only
  and ignored for Point, Distant, Area, Ambient and Environment lights. A
  snippet can widen a spot beyond its Cone angle by raising `@cone`.

```vex
// Rings of colour and a distance falloff.
float fall = 1.0 / (1.0 + 0.08 * @Ldist * @Ldist);
float rings = 0.5 + 0.5 * sin(@Ldist * 4.0);
@Cd = { 0.55 + 0.45 * rings, 0.25 + 0.65 * rings, 0.15 + 0.8 * (1.0 - rings) };
@intensity = @intensity * 5.0 * fall;
@alpha = clamp(@alpha * 0.9, 0.0, 1.0);
@cone = clamp(@cone * 1.35, 0.0, 1.0);
```

A VEX Shadow snippet runs on the same light for each shadow ray sample with
`@P`, `@N`, `@L`, `@Ldist`, `@raydepth` (0 for a camera-ray hit, the bounce
index in the path tracer) and `@shadow` starting at the existing shadow test
result (0 fully lit, 1 fully dark). It writes `@shadow`, clamped to 0..1. A
snippet that sets `@shadow = @shadow;` matches the default shadows exactly:

```vex
// Band the shadow and soften it with ray depth.
float band = 0.2 + 0.8 * (0.5 + 0.5 * sin(@P.x * 6.0 + @P.z * 5.0));
@shadow = clamp(@shadow * band + 0.12 * @raydepth, 0.0, 1.0);
```

The renderer multiplies each light by `(1 - @shadow)` after the shadow and
light snippets run. If both snippets are absent or change nothing, the light
behaves as its plain colour and intensity with the default shadow test. A
compile error reports once as `line L, column C: <message>`, runs nothing, falls
back to the plain colour and intensity with default shadows, and shows `No
error` or the error text in the light's Parameters pane in the same flat style
as the material pane. Runtime errors fall back the same way for that sample.

The light type, colour, intensity, position, target, cone angle, Light Shader
choice, VEXpression, Shadow Shader choice and Shadow VEXpression all save and
load with the scene. `src/render.rs` (the direct and path-traced still renderer)
and `matrender::render_lights` (the material renderer used when a VEX Surface
and scene lights are active) both call `light::evaluate`, so the Scene View
preview and the headless render agree. `stream --vex-light <out.png>` writes the
same floor-and-torus demo as the docs shot with no window.

Proofs live in `src/light.rs` (inputs, outputs, shadow start value, identity
shadow match, compile-error fallback, scene round trip, renderer checks in both
paths), `src/app.rs` (docs shot with and without an error) and
`docs/shots/vex-light/` (screenshots at 1440x900 and 1280x800 plus
`headless.png`).

## Compiled path (VCC)

Every parsed snippet also carries register bytecode compiled once at parse time
(`src/vex/vm.rs`). The interpreter is the default. To run the bytecode machine
instead, set `STREAM_VEX_BYTECODE=1` (or `STREAM_VEX_VM=1`), pass `--vex-vm` on
the command line, or call `vex::set_bytecode_enabled(true)` from Rust. The
switch covers the Attribute Wrangle, CVEX, Fur CVEX, VOP Network, VEX
Generator/Filter, VEX Surface/Displacement and VEX Light/Shadow paths, plus the
VOP wrangle and POP/DOP wrangles through `run_mode`. The VEX CHOP stays
interpreter-only. `clear_bytecode_override()` returns the thread to the
environment/default setting, and the Parameters pane shows **VEX engine:
Interpreter (default)** or **VEX engine: Bytecode (VCC)** for VEX nodes.

Inspect the generated instructions with `stream --vex-compile <snippet|file|->`.
The compiler covers the same language subset as the interpreter, and the
shared runtime helpers keep results, error messages and element indices
identical. Both engines return the same compile errors (line and column) and
runtime errors; the module has no warning channel. `--vex-compare` times a
4,096-point loop with a `point()` geometry query on both engines and verifies
that the outputs match; see [VCC.md](VCC.md) for the measured numbers, what
compiles, what stays interpreter-only, and the full command list.

## Errors

A compile error names the line and column and never panics:

```
line 3, column 9: unexpected token Semicolon
```

A runtime error names the node and the element, stops that node, and leaves
its input geometry unchanged:

```
Attribute Wrangle, element 12: no point attribute missing
```

Missing attributes, out-of-range indices, division by zero, wrong argument
counts and bad casts are runtime errors. The parameter pane shows the compile
error, and the last runtime error is available from the VEX module.

## Performance

Benchmark command (release build):

```
stream --vex-bench
```

It builds 1,000,000 points and runs:

```vex
float n = noise(@P * 0.25);
@P.y += n * 0.5;
@Cd = {n, @P.y * 0.1 + 0.5, 1.0 - n};
```

Measured on an 11th Gen Intel Core i5-1135G7 at 2.40 GHz, Windows 11, release
build, four runs:

```
VEX compile: 185, 115, 111, 182 us for the snippet
VEX benchmark: 1000000 points, 1221, 1151, 1165, 1113 ms (1113-1222 ns/point)
```

The laptop clock varies, so the range is 1.11-1.22 s. The same measurement
earlier in this project reported 1.99 s; no change in this pass alters the
per-point loop, so treat both figures as clock-dependent and rerun the command
on the machine in question.

That is about 1.2 seconds for one million points, including two attribute
reads, one attribute write and a Perlin noise call per point. The main cost
that was removed is attribute lookup: `@P`, `@Cd` and custom names are interned
to small integers at parse time, so the per-point loop does not hash strings.

A snippet is parsed once and the tree is kept by source text, so every later
cook of the same wrangle skips the parse. `src/vex/tests.rs` checks this: two
cooks of one source parse once, and a snippet that fails to parse is not kept.
The benchmark prints the parse time of its own snippet, which is the cost the
cache removes on the next cook.

## Example

`assets/demos/vex_noise.json` is a Grid (14 x 14, 120 rows) into an Attribute
Wrangle, then a Normal SOP and a camera. The snippet moves the points along a
noise field and writes a colour:

```vex
float n = noise(@P * 1.6 + {0, 0, @Time * 0.2});
float ridge = noise(@P * 5.0) * 0.12;
@P.y += n * 2.2 + ridge;
@Cd = {fit01(n, 0.15, 0.95), fit01(n, 0.35, 0.8), 1.0 - n * 0.6};
```

The rendered still is `site/assets/img/vex-noise.png` (1080 x 658, 8 samples,
path traced at frame 24).

## Tests

`tests/vex/` holds 66 snippet files. Each file starts with its run mode and
expected values:

```vex
// @run points
// @expect result@0 = 38
int a = 2 + 3 * 4;
...
```

`src/vex/tests.rs` runs every file on a three-point triangle through both the
interpreter and the bytecode machine, compares the full geometry between the
two, and checks each `name@index` against the output geometry. Additional
bytecode tests cover the error matrix, CVEX, Fur CVEX, surface/displacement,
light/shadow, VEX Generator/Filter COPs, geometry creation and disassembly. `src/cvex.rs` adds the CVEX runner:
all six attributes, the surface input and `@uv`, compile and runtime error
isolation, compile-once reuse and the scene save and load round trip. Shader
tests cover the surface inputs and outputs, the plain-diffuse default, output
clamping, compile-error fallback, the displacement clamp and the scene round
trip. `src/light.rs` adds the light and shadow inputs and outputs, the identity
shadow snippet, compile-error fallback, the scene round trip and the direct and
material renderer checks. The test fixture covers every type,
every control-flow form, functions and defaults, the library, attribute reads
and writes, all four run modes, the geometry queries, structs and the error
cases (line/column compile errors, missing attribute, division by zero, array
bounds, a struct field that does not exist). The same file adds geometry
creation (four points, two triangles) and the parse cache, because the snippet
runner compares attribute values and not point counts.

## VEX from Python and HOM

`hou.vex(snippet, geometry=None, run_over="points")` runs a VEX snippet from
Python or hython on a `Geometry` (or a geometry data dict) and returns a new
cooked `Geometry`; `Geometry.vex(snippet, run_over="points")` is the method
form. `run_over` is `points`, `vertices`, `primitives`, `detail` or
`volumes`. Volume records survive the Python geometry conversion, so a volume
Geometry from a Volume SOP can be edited with `run_over="volumes"`; `@density`
reads the voxel value and writes go back to the grid (a write to a new float
name adds a volume record). A VEX compile or runtime error raises
`hou.OperationError`. The proof is
`src/python.rs::tests::vex_runs_from_hom_and_updates_geometry`.

```python
import hou
geo = hou.pwd().geometry()
geo.addAttrib(hou.attribType.Point, "height", 0.0)
result = hou.vex("@height += 2.0; @P.y += @height * 0.05;", geo, "points")
```

POP Wrangle and POP VOP carry the source and collision volumes on the POP
state. Each volume field is sampled at the particle position as a read-only
float binding (`@density`) and is also available through
`volumesample("density", @P)`.

## What VEX still cannot do

- **DOP geometry creation:** the VEX Microsolver has a Volumes run over dense
  volumes, but DOP geometry creation and topology changes from VEX are not
  applied; only existing points, primitives and volume fields are updated.
- **VEX light builds:** light and shadow snippets work on the existing Light
  and Light Object nodes, but there is no separate VEX light asset, no light
  filter or photon shader, no sampled area-light VEX shape, and the VOP Network
  SOP still evaluates its graph directly rather than compiling to VEX.
- **Geometry queries:** only input 0 is wired to the queries in a SOP
  wrangle; DOP snippets have no geometry query input yet.
- **POP volume writes:** POP VEX binds carried volume fields for reading and
  `volumesample()`, but a particle snippet cannot write back into a volume
  grid; write volume fields from a DOP VEX Volumes run or `hou.vex` instead.
- No native machine code: the tree is cached and interpreted by default, and
  the optional VCC bytecode machine is a portable register VM, so VEX still
  runs slower than machine-code Houdini VEX on the same snippet.
- `primuv` reads a value only; writing a point through `primuv` is not
  supported, and `intersect` does not take the extra max-distance argument.
- `addprim` builds triangles only: no polyline, n-gon, sphere or curve
  primitives.
- Structs have fields and methods only: no inheritance, no field defaults and
  no struct attributes.
- No string attributes (strings exist as VEX values but not as attributes).
- `dict` values are not exposed as attributes.
