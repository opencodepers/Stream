# Simulation depth

Phase 3 adds three production pieces to the simulation rows: a ripple solver, a
wire with plasticity and collider objects, and a per-frame file cache that
resumes and retimes. Phase 3b adds the DOP network itself: solver objects, an
ordered microsolver chain and resumable per-frame state, in `docs/DOP.md`. A
POP network sits on the same base: a particle stream, six POP nodes and
resumable per-frame state, in `docs/POP.md`. A FEM network completes the set: a
tetrahedral body, six FEM nodes and resumable per-frame state, in
`docs/FEM.md`. The rest of the POP node library, the FEM attach and
self-collision, Pyro extras and GPU solvers are still missing; see the end of
this page.

Source: `src/sim.rs` (ripple), `src/sop_labs.rs` (wire), `src/cache.rs` (file
cache), `src/dop.rs` (DOP network), `src/pop.rs` (POP network), `src/fem.rs`
(FEM network). Cases: `tests/sim/*.json`, `tests/dop/*.json`,
`tests/pop/*.json`, `tests/fem/*.json`.

## Ripple solver

The **Ripple** SOP is a damped 2D wave equation on a square heightfield.

```text
v' = (v + c² dt² ∇²h) * damping
h' = h + v'
```

- The field is a 256 × 256 grid at most. Size is the world width in metres.
- Input points are wave sources. With no input, one source sits at the centre.
- Each source adds a Gaussian bump every step (`Source radius`, `Amplitude`).
- Edges are fixed at zero height, so waves reflect back.
- The solver sub-steps until `c·dt / spacing ≤ 0.5`. This keeps every
  resolution stable; a single 60 Hz step would blow up at high wave speed.
- `height`, `ripple` and `wave_velocity` are point attributes. Normals are
  rebuilt for shading.

Parameters: Time, Resolution, Size, Wave speed, Damping, Source radius,
Amplitude, Manual Time.

The source centre was wrong in the first draft: it used world coordinates
without the grid offset, so the source loop was empty. `tests/sim/ripple_wave.json`
covers the fixed mapping and the centre height.

## Wire constraints and collision

The **Wire** SOP keeps its Verlet cable and gains four parameters:

| Parameter | Meaning |
| --- | --- |
| Elasticity | Multiplies the distance-constraint stiffness (0 disables the wire) |
| Plasticity | A stretch past 10% slowly becomes the new rest length |
| Collider radius | Sphere collider radius around the centre; 0 is off |
| Collider centre | Sphere collider position |

A second input adds collider objects. Each point is a sphere; its radius comes
from a float point attribute `radius` or from `pscale`, default 0.1. The wire
pushes points out of every sphere after each step. Floor collision stays.

`wire_rest` is a float point attribute with the current rest length per
segment and a trailing pad, so it has one value per point; a plastic
deformation is visible and testable. `wire_tension`
stays as before.

Parameters are appended, so old scenes keep their first eight values. Scenes
made before this change get the default elasticity 0.8 and no plasticity.

## File Cache

The **File Cache** SOP stores one geometry per frame on disk and reads it back
on the next cook.

| Parameter | Meaning |
| --- | --- |
| Cache path | Directory; created when missing |
| Frame | Frame number; use the expression `$F` to follow the playbar |
| Retime | Integer offset added to Frame |
| Write | On: write a missing frame; Off: read only |

Files are `<path>/sim.0001.sim`. They contain the geometry as JSON, including
attributes, groups and vertex data. A cook at a frame with a file reads the
file; it does not recompute the input. A cook at a missing frame with Write on
evaluates the input and writes it. This gives resume while scrubbing and a
retime offset.

Errors return the input unchanged, name the file, and show in the parameter
pane:

- empty path
- missing file in read-only mode
- damaged JSON
- a directory or write failure

The cache is per frame and per node. Two File Cache nodes with different paths
do not share data. A `.sim` file made by a solver can be large: JSON is not
compressed. See the numbers below.

## Test cases as files

`tests/sim/` holds the cases. A JSON file names the operation and its
parameters; the runner asserts the result.

| File | Proves |
| --- | --- |
| `ripple_wave.json` | grid size, wave leaves the source, fixed edge |
| `ripple_damping.json` | damping reduces wave energy |
| `wire_collider.json` | no wire point enters the sphere |
| `wire_plasticity.json` | rest lengths grow past the original |
| `cache_roundtrip.json` | a frame writes, then reads back the old geometry |
| `cache_retime.json` | a retime offset reads a different frame |
| `cache_missing.json` | the error names the file and says to enable Write |

The runner is `src/sim_scenarios.rs` and runs as one test. Unit tests in
`src/sim.rs`, `src/sop_labs.rs` and `src/cache.rs` cover the same code paths.

## Performance

`stream --sim-bench` on an Intel i5-1135G7, release build. The laptop's clock
varies, so the range is shown beside the representative run:

```text
Ripple 256x256: 65536 points, 101 ms (64-186 ms across runs)
Cache write: 12.5 MB in 62 ms; read: 61 ms (38-225 ms across runs)
VEX point pass over the same 65536 points: 29 ms (reference only)
```

The VEX line is a point pass over the same grid, not the same algorithm; it is
a reference for the per-point boundary cost. The ripple is a full 2D solve
with 120 steps and several sub-steps each.

## What this phase still cannot do

- No POP node library beyond Birth, Emit Velocity, Force, Collision, Age and
  Group, and no VEX or Python POP node.
- Particles do not collide with each other or with DOP objects.
- No Pyro temperature, fuel, combustion or sparse grids.
- No FLIP whitewater, foam, spray, surface tension or viscosity extras beyond
  the existing particle-grid solver.
- No RBD pin, spring, glue, angular or hard constraints.
- No Vellum stitch, plastic, attach or self-collision.
- No FEM attach, fuse, target or self-collision. The FEM pin constraint is a
  point group held at rest, not a weld, a fuse or a target shape.
- The FEM tet mesh follows a grid, so a curved surface gets a shell of about
  one cell; raise the resolution to tighten it.
- No MPM multiple materials, colliders or GPU path.
- No ocean spectrum, flat tank or FLIP coupling; no hair dynamics.
- No filament, SDF fluid, gas microsolver or GPU/OpenCL solver.
- The cache format is JSON, not Houdini `.sim` or bgeo, and it does not
  compress.
