# FLIP fluids

Stream has a FLIP/PIC hybrid liquid solver on the SOP graph. Particles carry
position, velocity and whitewater flags, a staggered MAC grid projects the
velocity field to be divergence free, and a separate surface node builds a
narrow-band water mesh with foam, spray and bubbles. Frame states cache to
disk as compressed bgeo (`.bgeo.sc`) and play back or resume on the next cook.

Source: `src/flip.rs` (source, solver, surface, cache), `src/nodes.rs` (node
definitions and wiring). Docs scene: `flip-fluid` (`--ui-shot flip-fluid`,
browser `?pane=flip-fluid`).

## Nodes

| Node | Input | Output |
| --- | --- | --- |
| FLIP Source | none | A jittered lattice of emitter points with a `v` velocity attribute |
| FLIP | optional emitter geometry | Particles with `v`, `speed`, `foam`, `spray`, `bubble`, `whitewater`, `age` |
| FLIP Surface | FLIP particles | Water triangle mesh plus whitewater blobs |

The FLIP node uses its input as the emitter: the bounds of the input geometry
give the emitter box, and the mean of its `v` attribute (when present) gives
the emitter velocity. With no input, or an empty input, the emitter is a
default box near the top of the container. The **FLIP Source** node is the
ready-made way to produce that emitter.

## How the solver works

FLIP runs `Substeps` solver steps per frame. One substep does this:

1. **Reseed** (when `Reseeding` is on). Up to 64 emitter samples are visited
   in a rotating order and a particle is added wherever no particle is within
   0.8 of the particle separation. The particle count is capped at 6000.
2. **P2G**. Particle velocities and masses are splatted onto a staggered MAC
   grid. `Grid resolution` is the cell count along the longest container
   axis; the other axes scale with the container shape. The grid is capped at
   200000 cells. The container is a box centred on X and Z with its floor at
   y = 0.
3. **Forces**. Gravity, viscosity (a clamped diffusion pass), vorticity
   confinement (adds a force along the local curl to restore swirls) and
   surface tension (a curvature pull on the free surface).
4. **Projection**. A pressure solve makes the grid velocity divergence free.
   With `Open top` on, the top boundary is open and particles that leave the
   box are removed. With it off, particles are clamped inside the box.
5. **G2P**. Particles sample the new grid velocity. The particle velocity is

   ```text
   v' = (v + (grid_new - grid_old)) * FLIP ratio + grid_new * (1 - FLIP ratio)
   ```

   A ratio of 1 is pure FLIP (keeps particle energy and detail), 0 is pure
   PIC (smoother, more damped).

After all substeps the particle ages advance by one frame and the whitewater
pass updates the foam, spray and bubble flags. The reported `flip_divergence`
is the largest divergence left after the last projection.

`Frame` selects the target frame. The solver always starts at `Start frame`,
clamped to the `Start frame .. End frame` range. `Manual Time` holds `Frame`
at its parameter value instead of following the playbar.

## Parameters: FLIP

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Frame | 24 | Start .. End | Target frame to solve to |
| Particle separation | 0.11 | 0.03 .. 0.6 | Spacing of the emitter lattice and of reseeded particles |
| Grid resolution | 24 | 8 .. 96 | Cells along the longest container axis |
| Gravity | -9.8 | UI -100 .. 100 | Vertical acceleration in m/s^2 |
| Viscosity | 0.08 | 0 .. 1 | Strength of the viscosity diffusion pass |
| Surface tension | 0.12 | 0 .. 5 | Curvature pull toward a smoother surface |
| Substeps | 2 | 1 .. 8 | Solver steps per frame |
| Reseeding | on | on / off | Keep the emitter region filled to the set separation |
| Vorticity confinement | 0.3 | 0 .. 10 | Strength of the curl-restoring force |
| FLIP ratio | 0.95 | 0 .. 1 | FLIP (1) to PIC (0) velocity blend |
| Container | 2.4, 2.4, 2.4 | 0.3 .. 12 per axis | Domain size; non-positive axes fall back to 2.4 |
| Start frame | 1 | >= 1 | First simulated frame |
| End frame | 48 | >= Start frame | Last simulated frame |
| FPS | 24 | 1 .. 240 | Frames per second used for the step dt |
| Seed | 1 | >= 0 | Jitter, reseed and emitter noise |
| Cache path | stream_flip_cache | directory | Where `.bgeo.sc` frame files are written and read |
| Write cache | off | on / off | Save every frame the cook steps |
| Read cache | on | on / off | Play back or resume from saved frames |
| Open top | on | on / off | Open top boundary removes particles; off clamps them |
| Manual Time | off | on / off | Hold `Frame` instead of following the playbar |

## Parameters: FLIP Source

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Box size | 0.9, 0.5, 0.7 | >= 0.05 per axis | Size of the lattice box (absolute value) |
| Center | 0, 1, 0 | world position | Centre of the emitter box |
| Velocity | 0, -0.4, 0 | m/s | Initial velocity written to the `v` attribute |
| Separation | 0.11 | 0.03 .. 0.6 | Point spacing of the lattice |
| Seed | 1 | >= 0 | Jitter seed |

The node emits a jittered lattice of blue points, capped at 1500 points, with
`pscale = Separation * 0.45` and `flip_emitter_points` in the detail
attributes.

## Parameters: FLIP Surface

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Radius scale | 1.6 | 0.5 .. 4.0 | Particle radius as a multiple of the separation |
| Threshold | 0.45 | 0.01 .. 2.0 | Isosurface level of the density field |
| Smooth iterations | 1 | 0 .. 8 | Relaxation passes over the water mesh |
| Voxel size | 0.07 | 0.02 .. 0.4 | Narrow-band voxel size in world units |
| Narrow band | 2.0 | 1.0 .. 6.0 | Extra narrow-band layers beyond the splat radius |
| Whitewater | on | on / off | Add foam, spray and bubble blobs |
| Foam threshold | 0.25 | >= 0 | Minimum `foam` value for a foam blob |
| Spray threshold | 0.3 | >= 0 | Minimum `spray` value for a spray blob |
| Bubble threshold | 0.3 | >= 0 | Minimum `bubble` value for a bubble blob |

## Output attributes

FLIP particle attributes:

- `v` (vector): particle velocity.
- `speed` (float): velocity magnitude.
- `foam`, `spray`, `bubble` (float): 0..1 whitewater flags.
- `whitewater` (float): the largest of the three flags.
- `age` (float): seconds since the particle was injected.

FLIP detail attributes: `flip_frame`, `flip_particles`, `flip_separation`,
`flip_viscosity`, `flip_surface_tension`, `flip_vorticity`, `flip_flip_ratio`,
`flip_foam_count`, `flip_spray_count`, `flip_bubble_count`, `flip_divergence`,
`flip_resumed` (resumed frame, or -1), `flip_from_cache` (1 or 0) and
`flip_stepped` (frames stepped in this cook). A failed cook writes the message
to the `flip_error` string detail attribute.

FLIP Surface detail attributes: `flip_surface` (water triangle count),
`flip_foam`, `flip_spray`, `flip_bubbles` (blob counts), `flip_surface_volume`,
`flip_band_cells`, `flip_surface_points` and `flip_surface_separation`. The
mesh carries a `foam` vertex attribute and its colours blend from deep blue at
the bottom to light cyan at the top, whitening where foam is strong.

## Whitewater and surface

The whitewater pass counts neighbours within 1.35 particle separations around
each particle. Fast particles with few neighbours become spray; fast surface
particles become foam; slow particles with fluid above them become bubbles.
Each flag decays every frame and takes the larger of its decayed value and the
new target.

The surface node splats every particle as a Gaussian density into a sparse
hash of voxels within a narrow band (2.5 sigma around each particle plus
`Narrow band` voxels). Cells whose eight corners all exist are meshed with
marching tetrahedra at `Threshold`, smoothed, and coloured. When Whitewater is
on, particles above the three thresholds add small octahedron blobs: foam in
white, spray in pale blue and bubbles in a darker blue. An input without
points returns an empty geometry.

## Cache and playback

Frame files are `<Cache path>/flip.0001.bgeo.sc`: a gzip-compressed bgeo of
the particle state (points with `v`, `foam`, `spray`, `bubble` and `age`, plus
detail headers for frame, container, separation and max divergence). Frames
are numbered by the simulation frame with four digits.

- With `Read cache` on, a cook first looks for the target frame file. If it
  exists, that state is returned directly and `flip_from_cache` is 1.
- If the target file is missing, the cook resumes from the newest earlier
  cached frame whose container and separation match the current parameters,
  and steps from there. Otherwise it starts from `Start frame`.
- With `Write cache` on, the initial state and every stepped frame are
  written. Files are written to a temporary name and renamed into place.

Errors (empty path, unreadable file, damaged cache, write failure) are
reported in the geometry and through `flip::last_error()`; the parameter pane
shows the message. The cache uses `std::fs`, so it works in the desktop build
only. In the browser build there is no file system: leave `Write cache` off
(the default) and the solver runs from `Start frame`; `Read cache` simply
finds no files.

## CLI

`stream flip` runs the solver and prints a one-line readback.

```text
stream flip --frame 24 --separation 0.11 --grid 24 --viscosity 0.08 \
  --surface-tension 0.12 --substeps 2 --reseed on --vorticity 0.3 --flip 0.95 \
  --container 2.4,2.4,2.4 --start 1 --end 48 --fps 24 --seed 1 \
  --cache /tmp/flip_cache --write on --read off --open-top on
```

Points can be left out to keep the node defaults. `--input PATH` loads an
emitter geometry file instead of using the default emitter box.

## MCP

The MCP tool `stream_flip_sim` exposes the same controls as snake_case
properties: `frame`, `separation`, `grid`, `gravity`, `viscosity`,
`surface_tension`, `substeps`, `reseed`, `vorticity`, `flip`, `container`
("x,y,z"), `start`, `end`, `fps`, `seed`, `cache`, `write`, `read`,
`open_top` and `input` (path to an emitter geometry). It returns the same
one-line readback as the CLI.

## Browser and desktop

Both builds run the same Rust solver and node graph, so FLIP and its surface
render in the viewport and in the headless renderer on desktop and in the
browser. The solver is CPU code: particle count, grid resolution and substeps
all cost time, and the browser build runs it in WebAssembly, slower than the
native build. The disk cache is desktop only.

## Worked example

The docs scene `flip-fluid` is the in-app example: a FLIP Source feeds the
solver and a FLIP Surface turns the particles into a water mesh with
whitewater. Open it with `--ui-shot flip-fluid` or `?pane=flip-fluid`. The
same setup from the CLI is the `stream flip` command above.

## Tests

Unit tests in `src/flip.rs` cover the source lattice, fluid falling and
pooling inside the container, open top behaviour, FLIP keeping more kinetic
energy than PIC, the viscosity, surface tension, vorticity, reseeding, substep
and grid controls, projection lowering divergence, cache write, playback and
resume in `.bgeo.sc`, the narrow-band surface with whitewater, an empty
surface for empty input, and particle attributes and error reporting.

## Limitations

- The grid is at most 96 cells along the longest axis and 200000 cells in
  total. The particle count is capped at 6000 and the emitter lattice at 1200
  samples (1500 for the FLIP Source node).
- The container is a single axis-aligned box; there are no collision objects
  or obstacle geometry.
- Cache matching checks only the container and separation. Changing other
  parameters while `Read cache` is on can replay a stale state; turn Read off
  or use a new cache path after parameter changes.
- The browser build cannot read or write cache files.
- Surface extraction is marching tetrahedra on a narrow band around the
  particles, not a full-grid solver, so features thinner than the voxel size
  can drop out.
