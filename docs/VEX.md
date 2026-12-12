# VEX

Stream has a real VEX interpreter for the Attribute Wrangle SOP. It parses a
snippet once, then runs it over points, primitives, vertices or the detail. It
is not a Houdini compiler, but it covers the language that most wrangles use.

Source: `src/vex/lexer.rs`, `src/vex/ast.rs`, `src/vex/eval.rs`,
`src/vex/stdlib.rs`. Tests: `tests/vex/` and `src/vex/tests.rs`.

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

## Standard library

64 built-in functions in `src/vex/stdlib.rs`:

- Casts and constructors: `float`, `int`, `string`, `vector`, `vector2`,
  `vector3`, `vector4`, `matrix2`, `matrix3`.
- Maths: `length`, `distance`, `normalize`, `dot`, `cross`, `lerp`, `fit`,
  `fit01`, `clamp`, `abs`, `floor`, `ceil`, `round`, `frac`, `min`, `max`,
  `pow`, `sqrt`, `exp`, `log`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`,
  `atan2`, `radians`, `degrees`.
- Noise and random: `noise`, `curlnoise`, `rand`.
- Channels: `ch`, `chf`, `chv`, `chi`, `chiramp`. Channels read the node's
  spare parameters.
- Strings: `sprintf`, `strlen`, `find`, `substr`, `split`, `join`,
  `tostring`, `atof`, `atoi`.
- Geometry: `point`, `prim`, `vertex`, `npoints`, `nprims`,
  `setpointattrib`, `setprimattrib`, `setvertexattrib`, `setdetailattrib`.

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
exist is a runtime error, not zero. Writing creates a float, vector or array
attribute, chosen from the assigned value. Component writes such as
`@P.y += 1` and `@Cd.r = 1` work.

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
build:

```
VEX benchmark: 1000000 points, 1990 ms (1990.0 ns/point)
```

That is about 2 seconds for one million points, including two attribute reads,
one attribute write and a Perlin noise call per point. The main cost that was
removed is attribute lookup: `@P`, `@Cd` and custom names are interned to
small integers at parse time, so the per-point loop does not hash strings.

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

`tests/vex/` holds 61 snippet files. Each file starts with its run mode and
expected values:

```vex
// @run points
// @expect result@0 = 38
int a = 2 + 3 * 4;
...
```

`src/vex/tests.rs` runs every file on a three-point triangle and compares each
`name@index` against the output geometry. The test fixture covers every type,
every control-flow form, functions and defaults, the library, attribute reads
and writes, all four run modes, and the error cases (line/column compile
errors, missing attribute, division by zero, array bounds).

## What VEX still cannot do

- No `struct` definitions.
- No POP, DOP, CHOP, COP, CVEX or shader contexts; only SOP wrangles.
- No VOP networks or compiled shaders.
- No `neighbours`, `primuv`, `intersect`, `xyzdist`, `addpoint` or `addprim`.
- No compiled code cache between cooks; the snippet is parsed once per cook
  and interpreted for each element.
- No string attributes (strings exist as VEX values but not as attributes).
- `dict` values are not exposed as attributes.
