# VCC — compiled VEX

Stream compiles each VEX snippet to register bytecode once, beside the parsed
tree, and runs that bytecode on a small register machine. The interpreter is
still the default; the bytecode path is an opt-in second engine with the same
language results and errors.

Source: `src/vex/vm.rs` (compiler, disassembler and machine), `src/vex/ast.rs`
(compilation at parse time), `src/vex/eval.rs` (shared runtime semantics and
engine selection), `src/vex/mod.rs` (switch and disassembly API).

## What the compiler compiles

The compiler covers the whole VEX subset that the interpreter supports:

- **Types and values:** `int`, `float`, `vector2`, `vector`/`vector3`,
  `vector4`, `matrix2`, `matrix3`, `string`, `dict`, typed arrays and arrays of
  vectors, automatic typing (`auto`) and implicit casts.
- **Structs:** declarations, constructors, field reads, field writes, nested
  struct values and missing-field errors.
- **Control flow:** `if`/`else`, ternary `?:`, `for`, `while`, `do`/`while`,
  `foreach` over arrays, strings and dictionaries, `break`, `continue` and
  `return`.
- **Functions:** typed parameters, default arguments, recursion, shadowing,
  named entry functions and arity/missing-argument errors. Default arguments
  are evaluated at the call site in the caller scope, matching the interpreter.
- **Operators:** arithmetic, comparison, boolean short-circuit `&&`/`||`,
  bitwise and shift operators, unary operators, compound assignments, `++`/`--`,
  swizzles and member access.
- **Built-ins:** every function in `src/vex/stdlib.rs` (math, noise, string,
  array, attribute and geometry built-ins). `intersect` and `xyzdist` compile
  as reference calls with output registers written back to their target
  lvalues.
- **Attributes:** `@P`, `@Cd`, `@uv` and custom float/vector/array/string/dict
  attributes, attribute reads and writes, and the six shader attributes used by
  CVEX and the surface/light profiles.
- **Geometry queries and creation:** `point`, `prim`, `vertex`, `npoints`,
  `nprims`, `neighbours`, `primuv`, `primpoints`, `primverts`, `intersect`,
  `xyzdist`, `setpointattrib`/`setprimattrib`/`setvertexattrib`/`setdetailattrib`
  and `addpoint`/`addprim`.
- **Dictionary literals and indexing**, array literals and indexing, string
  indexing, and `foreach` iteration in all three forms.

The parser still produces the same AST and compile errors with the same line
and column. Bytecode compilation adds no new user-facing compile error for
valid VEX. Runtime errors are produced by the same shared helpers, so messages,
node names and element indices match. The engine has no warning channel, so
neither path emits warnings.

## What stays interpreter-only

- **The VEX CHOP runner** (`run_chop_program` in `src/vex/eval.rs`). A VEX CHOP
  keeps input and output channels in the interpreter's lexical scopes and needs
  channel-name lookup per sample, so it always uses the interpreter. The
  engine switch is ignored there.
- **Parse-time work:** lexing, parsing and the per-thread source cache are
  shared by both engines. The bytecode is compiled once when a snippet is
  parsed and cached in the same program tree.
- **Entry-function default arguments** are evaluated with the interpreter
  expression evaluator when a named entry function is called with no arguments
  and a parameter has a default. All regular function defaults are compiled at
  the call site.
- **No machine code / JIT:** VCC emits portable register instructions and runs
  them on a virtual machine in Rust. There is no native code generation.

## Running each path

The interpreter is the default for every VEX node:

```sh
stream --vex-surface out.png      # interpreter
```

Run the bytecode engine instead with the environment variable or CLI switch:

```sh
STREAM_VEX_BYTECODE=1 stream --vex-surface out.png
STREAM_VEX_VM=1 stream --vex-surface out.png
stream --vex-vm --vex-surface out.png
```

`STREAM_VEX_BYTECODE` and `STREAM_VEX_VM` accept `1`, `true`, `on` or `yes`
(and any other non-empty value except `0`, `false`, `off` or `no`) to enable;
unset or false values keep the interpreter. `--vex-vm` forces bytecode on for
that process. From Rust call `vex::set_bytecode_enabled(true)`,
`vex::set_bytecode_enabled(false)` or `vex::clear_bytecode_override()`; use
`vex::bytecode_enabled()` to query the active engine.

The switch applies to the VEX-family paths wired through `exec_top` and
`exec_named`:

- Attribute Wrangle SOP, CVEX SOP, Fur CVEX SOP (top-level statements and named
  entry functions), VOP Network SOP and VOP material networks
- VEX Generator and VEX Filter COPs
- VEX Surface and VEX Displacement shaders
- VEX Light and VEX Shadow shaders
- VOP wrangles, POP Wrangle and the DOP VEX Microsolver (through the shared
  `run_mode` path)

The Parameters pane shows a **VEX engine** line for these nodes:
`Interpreter (default)` or `Bytecode (VCC)`.

### Disassembly

`--vex-compile` prints the register bytecode for a snippet, a file path, or
`-` for stdin:

```sh
stream --vex-compile 'float total = 0; for (int i = 0; i < 3; i++) { total += point(0, "P", i).x; } @Cd = {total, 0, 1};'
stream --vex-compile tests/vex/16_for.vex
stream --vex-compile - < my_snippet.vex
```

Output is one block per function:

```text
function <main> (22 registers, 0 params) [main]
  0000  r0 = const Int(0)
  0001  declare local[1] total: Float = r0
  ...
  0004  tick
  ...
  0008  jump_if_false r6 -> 0023
  ...
  0012  r10 = builtin point(r7, r8, r9)
  ...
  0027  store @Cd = r21
```

From Rust, `vex::disassemble(source)` returns the same text. The same
disassembly is available in the test suite
(`disassembly_shows_register_instructions`).

## Performance measurement

Build in release and run the built-in comparison. It runs the same input
geometry through both engines and checks that the output positions and colours
are identical:

```sh
cargo build --release --locked --bin stream
./target/release/stream --vex-compare
```

The comparison uses 4,096 points (a 64×64 grid) and 128 loop iterations per
point. Each iteration computes a point index and queries `point(0, "P", j)`,
then accumulates its distance to `@P`; the result writes `@Cd`. Both engines
get one warm-up run, then three timed runs; the best time is reported:

```text
VEX compare: 4096 points, 128 loop iterations, point(0, "P", j) query each iteration
  interpreter: 759.68 ms (best of 3)
  bytecode:    458.53 ms (best of 3)
  speedup:     1.66x
  outputs match: positions=yes, colors=yes
```

Numbers depend on the machine and load; rerun `--vex-compare` on your own
machine for a local measurement. The bytecode path is faster on loop-heavy
snippets because loop control, local variable slots, constants and operator
dispatch become linear register instructions; geometry queries and built-ins
still call the same shared Rust helpers as the interpreter.

## Tests

`src/vex/tests.rs` runs every `tests/vex/*.vex` snippet through both engines and
compares the complete geometry, not only the expected values. It also checks:

- identical errors for division by zero, missing attributes, array/string/dict
  bounds, undefined variables, top-level `break`/`continue`, bad `foreach`
  input, wrong function arity, struct field errors, geometry-query errors,
  coercion errors and compile errors with the same line and column;
- CVEX points and surface runs, Fur CVEX (statements, named entry and error
  rollback), VEX Surface/Displacement, VEX Light/Shadow, and VEX Generator/Filter
  COPs;
- attribute writes, array attributes and `addpoint`/`addprim` geometry
  creation;
- the disassembly output and the engine switch default/clear behaviour.

## Screenshots

`docs/shots/vcc-1440x900.png` and `docs/shots/vcc-1280x800.png` show the real
editor with a Grid cooked by an Attribute Wrangle that runs the loop and
geometry query snippet with `STREAM_VEX_BYTECODE=1`; the Parameters pane shows
the active **VEX engine: Bytecode (VCC)** path.

## Limits

- VEX CHOP remains interpreter-only (see above).
- VCC is a bytecode VM, not native machine code; it does not replace the
  interpreter as the default.
- The language subset, node contexts, geometry query scope and built-in library
  are exactly the interpreter's. Gaps in `docs/VEX.md` ("What VEX still cannot
  do") apply to both engines.
