# Pyro

Stream has a sparse pyro solver for smoke and fire on the SOP graph. Density,
temperature, fuel and velocity live in 8 x 8 x 8 cell blocks that are allocated
only where smoke exists. A **Pyro** node solves the plume and outputs three
volume fields; a **Volume Visualize** node turns those fields into a render
contract that the viewport and the headless renderer read.

Source: `src/pyro.rs` (solver, source, volumes, visualizer), `src/render.rs`
(volume ray-march), `src/geometry_types.rs` (viewport voxel proxy). Docs scene:
`pyro-fire` (`--ui-shot pyro-fire`, browser `?pane=pyro-fire`).

## How the solver works

The domain is a box centred on X and Z that rests on the floor y = 0. Cell
counts are `Container / Voxel size` per axis, rounded and clamped to 8 .. 48
cells per axis, so the voxel grid never exceeds 48^3 cells. The solver runs
`Substeps` steps per frame; the state starts empty just before `Start frame`
and is stepped up to `Frame`.

One substep:

1. **Inject**. Source cells add fuel and a little smoke, and heat toward a
   flame temperature. With `Fuel` at 0 nothing is injected.
2. **Advect**. Density, temperature, fuel and velocity are advected with a
   semi-Lagrangian step. Blocks that touch a live block are included, so smoke
   crosses block borders.
3. **Forces and combustion**. Where fuel is above 0 and temperature is at or
   above `Burn temperature`, fuel burns at a rate set by `Burn rate`: burning
   fuel adds heat and smoke density. Temperature cools, and density and fuel
   dissipate, all by exponential decay. Buoyancy adds an upward acceleration
   proportional to temperature; `Wind` adds a constant acceleration; curl
   noise scaled by `Turbulence` and `Turbulence frequency` stirs the smoke.
   Speed is clamped below the advection limit so the semi-Lagrangian step
   stays stable.
4. **Velocity halo**. Empty cells within 2 cells of the smoke take a share of
   its velocity so the pressure solve has room to move air out of the way.
5. **Projection**. A successive over-relaxation (omega 1.7) pressure solve
   runs `Divergence iterations` sweeps and subtracts the pressure gradient,
   making the velocity field divergence free.
6. **Prune**. Cells below the density, temperature, fuel and velocity
   thresholds are cleared, and empty blocks are freed.

The output geometry holds three volume fields on the node grid of the domain
(`resolution + 1` samples per axis): `density`, `temperature` and `fuel`.

## Parameters: Pyro

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Frame | 24 | Start .. End | Target frame to solve to |
| Voxel size | 0.14 | 0.05 .. 0.6 | World size of one grid cell |
| Container | 2, 3, 2 | 0.4 .. 6 per axis | Domain size (absolute value) |
| Buoyancy | 4.0 | 0 .. 30 | Upward acceleration per unit of temperature |
| Dissipation | 0.4 | 0 .. 5 | Exponential decay rate of density (and half of it for fuel) |
| Cooling | 1.2 | 0 .. 20 | Exponential decay rate of temperature |
| Turbulence | 1.0 | 0 .. 10 | Strength of the curl-noise force |
| Turbulence frequency | 1.6 | 0.1 .. 10 | Spatial frequency of the turbulence |
| Fuel | 1.0 | 0 .. 10 | Fuel injected per second at full source strength |
| Burn temperature | 1.2 | 0.1 .. 10 | Ignition temperature for fuel |
| Burn rate | 2.0 | 0 .. 20 | Fraction of remaining fuel burned per second |
| Divergence iterations | 12 | 1 .. 64 | Pressure solve sweeps |
| Wind | 0, 0, 0 | m/s^2 | Constant wind acceleration |
| Source radius | 0.35 | 0.05 .. 2.0 | Radius of the sphere emitter and of the soft SDF falloff |
| Start frame | 1 | >= 1 | First simulated frame |
| End frame | 48 | >= Start frame | Last simulated frame |
| FPS | 24 | 1 .. 240 | Frames per second used for the step dt |
| Substeps | 2 | 1 .. 4 | Solver steps per frame |
| Seed | 1 | >= 0 | Turbulence phase seed |
| Manual Time | off | on / off | Hold `Frame` instead of following the playbar |

## Source

The optional input geometry selects the emitter. The `pyro_source` detail
attribute names the chosen kind:

| Source | Input | Behaviour |
| --- | --- | --- |
| Sphere | none, or an input with no triangles or volumes | A soft sphere near the floor, radius from `Source radius` |
| Geometry SDF | triangle geometry | Cells inside the mesh get full strength; cells within `Source radius` of the surface fade out with distance |
| Volume | geometry with volumes | The `source` or `density` volume (else the first volume) is sampled; values are normalised by its peak |

## Output attributes

- Volumes: `density`, `temperature`, `fuel` (`VolumeData`, box shape).
- Detail floats: `pyro_frame`, `pyro_density` (sum of density), `pyro_temperature`
  (peak temperature), `pyro_fuel` (sum of fuel), `pyro_burning_cells`,
  `pyro_active_blocks`, `pyro_active_cells`, `pyro_dense_cells` (cells a dense
  grid of the same domain would have) and `pyro_peak_y` (height of the density
  centre of mass).
- Detail string: `pyro_source` (`Sphere`, `Geometry SDF` or `Volume`).

## Volume Visualize

The **Volume Visualize** SOP keeps the volume payloads from its input and
writes the render contract:

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Field | Fire | Fire, Smoke, Density, Temperature, Fuel | Which field the renderer shows |
| Opacity | 0.6 | 0 .. 10 | Overall volume absorption |
| Density scale | 1.0 | 0 .. 10 | Density contribution to absorption |
| Temperature scale | 1.0 | 0 .. 10 | Temperature contribution to emission |
| Fire intensity | 2.0 | 0 .. 20 | Emissive brightness of the fire |
| Display | Volume | Volume, Box, Slice | Viewport and render display mode |

Detail attributes written by the node: `volume_render` (1 when the display is
Volume and volumes are present), `volume_field` (the Field name),
`volume_opacity`, `volume_density_scale`, `volume_temperature_scale`,
`volume_fire_intensity` and `volume_display` (1 when the input had volumes).

Display modes:

- **Volume**: the headless renderer ray-marches the volume fields per camera
  ray: it samples density, temperature and fuel trilinearly, accumulates
  emission (fire colour from temperature, grey smoke, scaled by the
  Temperature, Density and Fire parameters) and absorption (Opacity times
  Density scale times density), and composites the result over the shaded
  scene. The viewport draws a voxel proxy built from the dense cells of the
  volume, coloured by the selected field, so the 3D shape is visible without
  a GPU volume pass.
- **Box**: shows the domain as a wireframe box.
- **Slice**: shows a coloured slice through the middle of the volume, taken
  from the first volume payload.

The first volume's `display` field is set to the chosen mode; the others stay
on Box so the preview picks one display.

## CLI

`stream pyro` runs the solver and prints a one-line readback.

```text
stream pyro --frame 24 --voxel 0.14 --container 2,3,2 --buoyancy 4.0 \
  --dissipation 0.4 --cooling 1.2 --turbulence 1.0 --turbulence-freq 1.6 \
  --fuel 1.0 --burn-temp 1.2 --burn-rate 2.0 --divergence 12 \
  --wind 0,0,0 --source-radius 0.35 --start 1 --end 48 --fps 24 --substeps 2 --seed 1
```

Flags left out keep the node defaults. `--source PATH` loads a geometry file
to use as the emitter (a triangle mesh is used as a signed distance source, a
volume geometry as a volume source).

## MCP

The MCP tool `stream_pyro_sim` exposes the same controls as snake_case
properties: `frame`, `voxel`, `container` ("x,y,z"), `buoyancy`,
`dissipation`, `cooling`, `turbulence`, `turbulence_freq`, `fuel`,
`burn_temp`, `burn_rate`, `divergence`, `wind` ("x,y,z"), `source_radius`,
`start`, `end`, `fps`, `substeps`, `seed` and `source` (path to an emitter
geometry). It returns the same one-line readback as the CLI.

## Browser and desktop

Pyro is pure Rust on the CPU, so it runs in the desktop app and in the browser
build (WebAssembly) with the same nodes, attributes and render contract. The
headless still renderer ray-marches volumes in both builds; the viewport uses
the voxel proxy in both builds. The browser is slower per frame.

## Worked example

The docs scene `pyro-fire` is the in-app example: a Pyro node feeds a Volume
Visualize node set to show the fire in the viewport. Open it with
`--ui-shot pyro-fire` or `?pane=pyro-fire`. From the CLI, the `stream pyro`
command above with `--frame 12` gives an early plume; raise `--frame` to 24 or
36 to watch the fire grow and rise.

## Tests

Unit tests in `src/pyro.rs` cover: smoke density growing and the plume rising
over frames, determinism per seed and seed-sensitive turbulence; the geometry
SDF source lighting fire where the shape is and leaving the rest empty; the
volume source injecting from an existing volume; buoyancy, cooling,
dissipation and fuel controls acting on the result; divergence dropping after
projection; sparse blocks using far fewer blocks than a dense grid; the
Volume Visualize contract; and a full run staying finite, bounded and
non-negative.

## Limitations

- The grid is clamped to 8 .. 48 cells per axis. Setting a voxel size or
  container outside that range silently changes the effective cell size.
- Output volumes are dense node grids: three fields of `(nx + 1)(ny + 1)(nz +
  1)` floats are gathered from the sparse grid for every cook, even when only
  a few blocks are live.
- Pyro has no disk cache. Every cook solves from `Start frame` to `Frame`, so
  scrubbing to a late frame costs the full simulation up to that frame.
- The container is one axis-aligned domain on the floor; there are no
  collision objects and no open boundary controls beyond the domain walls.
- The viewport voxel proxy is built on the CPU from dense cells; it is a
  shape preview, not the final look. The headless renderer does the
  ray-march.
- Only the `source` or `density` volume (or the first volume) is used as a
  volume source, and the volume's peak value normalises the source strength.
