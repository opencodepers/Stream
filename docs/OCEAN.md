# Ocean: spectrum and FLIP-driven surface

Stream has an ocean spectrum and a simulated ocean surface on the SOP graph.
**Ocean Spectrum** evaluates a directional wind-sea spectrum: Pierson-Moskowitz
frequencies, deep-water dispersion, a spread around the wind direction and
calm, swell and storm presets. **Ocean Surface** reads that spectrum, fills a
tank of FLIP particles with the spectrum's elevation and orbital velocity,
drives the free surface with the spectrum's wave pressure and wind drag, steps
the FLIP solver in `src/flip.rs`, and meshes the simulated water with a foam
mask where the surface folds.

Source: `src/ocean.rs` (spectrum, tank, fold foam, surface), `src/flip.rs`
(`ocean_step_frame` and the free-surface force hook), `src/nodes.rs` (node
definitions and wiring). Docs scene: `ocean-waves` (`--ui-shot ocean-waves`,
browser `?pane=ocean-waves`). The older analytic **Ocean** SOP is unchanged.

## Nodes

| Node | Input | Output |
| --- | --- | --- |
| Ocean Spectrum | none | One point per wave component on a wave rose, with `ocean_amplitude`, `ocean_wavelength`, `ocean_frequency`, `ocean_period`, `ocean_wave_number`, `ocean_steepness`, `ocean_energy`, `ocean_phase`, `ocean_direction` and spectrum detail attributes |
| Ocean Surface | Ocean Spectrum geometry (required) | Water triangle mesh with a `foam` point attribute, vertex colours, normals and ocean detail attributes |

Ocean Surface needs an Ocean Spectrum on input 1. A missing, empty or damaged
input returns an empty geometry, records the reason in `ocean::last_error()`
and writes it to the `ocean_error` string detail attribute so the parameter
pane shows it.

## How the spectrum works

`Resolution` wave components (`N`, 8 to 512) sample the wind sea:

- **Peak wavelength** `λp = 0.055 · Wind speed^1.5 · Wave scale` metres, a
  tank-scaled wind-sea relation (clamped to 0.12 .. 40 m). `kp = 2π / λp`,
  `ωp = sqrt(g kp)` and the peak period is `2π / ωp`.
- **Significant wave height** `H_s = 0.0018 · Wind speed² · sqrt(Wave scale) ·
  (1 + 0.15 · Choppiness)` metres (clamped to 0.005 .. 0.5 m).
- **Frequencies** come from the Pierson-Moskowitz spectrum
  `S(ω) ~ ω^-5 exp(-1.25 (ωp/ω)^4)`, whose cumulative distribution
  `exp(-1.25 (ωp/ω)^4)` is sampled directly: for `u = (i + 0.5) / N`,
  `ω_i = ωp (1.25 / -ln u)^(1/4)`, clamped to 0.55 .. 2.6 `ωp`.
- **Dispersion** is deep water: `k_i = ω_i² / g`, `λ_i = 2π / k_i`.
- **Directions** sit inside the directional spread around the wind direction:
  each component takes a deterministic offset from the seed in
  `[-spread, +spread]` with weight `0.25 + 0.75 cos²(offset / spread · π/2)`
  plus a small seeded jitter, and its phase is a seeded uniform angle in
  `0 .. 2π`.
- **Amplitudes** are normalised so the components reproduce the significant
  wave height exactly: `4 sqrt(Σ a_i² / 2) = H_s`.

Because the components are seeded, the same seed repeats exactly and a new
seed gives new phases and directions.

## Presets

`Preset` chooses Calm, Swell, Storm or Custom. Calm, Swell and Storm set these
five shaping controls; Custom uses the node's own sliders. Wind direction,
Seed and Resolution always come from their own controls.

| Preset | Wind speed | Wave scale | Choppiness | Directional spread | Foam threshold |
| --- | --- | --- | --- | --- | --- |
| Calm | 5.0 m/s | 0.8 | 0.25 | 65° | 0.42 |
| Swell | 8.0 m/s | 1.0 | 0.6 | 45° | 0.36 |
| Storm | 14.0 m/s | 1.0 | 1.0 | 25° | 0.30 |
| Custom | sliders | sliders | sliders | sliders | sliders |

With the default gravity, the significant wave height is about 0.04 m (Calm),
0.11 m (Swell) and 0.41 m (Storm); the peak wavelength is about 0.49 m, 1.24 m
and 2.88 m. The `stream ocean` CLI and the `stream_ocean_sim` MCP tool accept
the preset by name; passing any shaping control with no preset selects Custom,
so the control counts.

## Parameters: Ocean Spectrum

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Preset | Swell | Calm, Swell, Storm, Custom | Preset shaping controls, or Custom to use the sliders |
| Wind speed | 8.0 | 1 .. 25 m/s | Wind speed; raises the peak wavelength and significant height |
| Wind direction | 30 | -180 .. 180° | Direction the wind blows toward in the XZ plane (0 = +X, 90 = +Z) |
| Wave scale | 1.0 | 0.25 .. 4.0 | Multiplies every wavelength; periods stretch with its square root |
| Choppiness | 0.6 | 0 .. 1.5 | Gerstner horizontal crest displacement and a small height rise |
| Seed | 1 | 0 .. 100000 | Seed for wave phases, directions and jitter |
| Resolution | 128 | 8 .. 512 | Number of wave components |
| Foam threshold | 0.35 | 0 .. 1 | Surface fold value above which Ocean Surface writes foam |
| Gravity | 9.81 | 1 .. 30 m/s² | Gravity used by deep-water dispersion |
| Directional spread | 45 | 5 .. 90° | Angular spread of the wave directions around the wind |

## Parameters: Ocean Surface

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Frame | 24 | Start .. End | Simulation frame to cook to; follows the playhead unless Manual Time is on |
| Start frame | 1 | >= 1 | First simulated frame (frame 1 is the initial spectrum state) |
| End frame | 40 | >= Start | Last frame Frame can reach |
| FPS | 24 | 1 .. 120 | Frames per second of the FLIP time step |
| Container | 4.6, 2.0, 3.0 | 0.8 .. 12 per axis | Tank size in metres (X width, Y height, Z depth); non-positive axes fall back to the defaults |
| Fill depth | 1.0 | 0.2 .. Container height - 0.25 | Water depth at rest |
| Particle separation | 0.17 | 0.06 .. 0.5 | FLIP particle spacing in metres |
| Grid resolution | 24 | 10 .. 48 | FLIP pressure grid cells along the longest tank axis |
| Substeps | 2 | 1 .. 4 | FLIP solver steps per frame |
| Gravity | -9.8 | -30 .. 0 m/s² | Downward gravity on the water |
| Wave height | 1.0 | 0 .. 2.5 | Multiplier on the spectrum amplitudes; crests are capped at 55 % of the fill depth |
| Wind forcing | 1.0 | 0 .. 4 | Strength of the spectrum's wave pressure and wind drag on the free surface |
| Foam amount | 1.0 | 0 .. 3 | Scale of the foam mask |
| Voxel size | 0.12 | 0.04 .. 0.35 | Narrow-band voxel size of the marching-tetrahedra surface extraction |
| Threshold | 0.25 | 0.05 .. 2.0 | Density isovalue of the water surface |
| Smooth iterations | 2 | 0 .. 6 | Laplacian smoothing passes on the water mesh |
| Viscosity | 0.03 | 0 .. 1 | FLIP viscosity diffusion strength |
| Seed | 1 | 0 .. 100000 | Solver seed |
| Manual Time | off | on / off | Hold Frame at its parameter value instead of following the playhead |
| Absorbing layer | 0.16 | 0 .. 0.4 | Fraction of the smaller tank half extent used as a wave absorbing band along the four vertical walls; 0 turns it off |

## How Ocean Surface drives FLIP

1. **Tank.** A regular lattice of FLIP particles fills the container from the
   floor to the fill depth at the particle separation (capped at 5200
   particles). If a finer separation would exceed the cap, the separation
   grows until it fits and `ocean_capped` is 1.
2. **Spectrum state.** Every particle at depth `d` below the mean surface gets
   the spectrum's linear surface elevation, the Gerstner horizontal
   displacement scaled by Choppiness (decayed with depth as `exp(-k d)`) and
   the deep-water orbital velocity (`u = a ω cos θ e^{-k d}` along the wave
   direction, `w = a ω sin θ e^{-k d}` vertically). The wave height multiplier
   is capped so `H_s <= 55 %` of the fill depth.
3. **FLIP solve.** For each frame from Start to Frame (or from the cached
   frame when resuming) the solver runs
   `flip::ocean_step_frame`: P2G onto the MAC grid, gravity, the ocean force,
   viscosity, vorticity confinement, surface tension, pressure projection, G2P
   with the FLIP/PIC blend, wall collisions and the absorbing layer. There is
   no emitter and no reseeding: this is a closed tank of water.
3. **Absorbing layer.** After G2P, particles within the band
   `Absorbing layer · min(Container X, Container Z) / 2` of the four vertical
   walls have their velocity scaled by `1 - 0.8 · (1 - depth / band)²`, from
   full speed at the inner edge to 0.2 at the wall. Wave crests lose their
   energy in the band instead of bouncing off the walls; 0 turns the layer off.
   The mesh is still trimmed to the walls.
4. **Resume cache.** `cook_ocean_resumed` keeps the last tank state and its
   config/spectrum fingerprint in memory on the thread. Cooking a later frame
   of the same ocean steps only the frames in between (`ocean_stepped` counts
   those frames, `ocean_resumed` is 1); the same frame returns the cached state
   with no steps. An earlier frame, a changed tank, solver, forcing or spectrum
   restarts from Start frame. `cook_ocean` always cooks fresh.
4. **Ocean force.** On every fluid cell that touches the free surface (no
   fluid directly above it) the solver adds an acceleration:
   - the **wave pressure** of the spectrum, `Wind forcing · 0.16 · Σ g a_i k_i
     d_i sin(k_i d_i·x - ω_i t + φ_i)`, a travelling pressure gradient that
     pushes the water in the wave direction; and
   - **wind drag** along the wind direction, `0.0014 · Wind speed² · Wind
     forcing` m/s².
   The force is added to the faces of the surface cells before projection, so
   the pressure solve turns it into real water motion. With Wind forcing 0 the
   initial waves simply decay under gravity and viscosity.
5. **Surface.** Only the free-surface particles (nothing directly above them)
   feed the narrow-band density field of `flip::surface_geometry`; its
   marching-tetrahedra isosurface is the water surface. The result is trimmed
   to the tank walls, smoothed and coloured from deep blue at the troughs to
   lighter blue at the crests, blending to white with foam. Because only the
   free surface is meshed, the output is an ocean surface sheet rather than the
   sides and floor of the water volume.

## Fold foam

Foam is measured from the simulated water, not from the spectrum. For every
free-surface particle in the simulated state, `ocean::fold_masks` computes:

- **compression**: the number of particles within 1.6 particle separations of
  the particle, divided by the count of a flat lattice in the same radius (13:
  eight in its layer and five in the layer below). A surface that folds
  crowds its particles together, so the count rises.
  `compressed = clamp((compression - 1) / 0.9, 0, 1)`.
- **crest steepness**: the slope of the least-squares plane through the same
  neighbours. `steep = clamp((1 - normal_y) · 2, 0, 1)`.

`fold = clamp(0.75 · compressed + 0.55 · steep, 0, 1)` and the foam mask is
`foam = clamp((fold - Foam threshold) / (1 - Foam threshold), 0, 1) · Foam
amount`, clamped to 0 .. 1. Below the threshold the foam is zero. The particle
foam is splatted with the density field, so every mesh vertex carries the
`foam` attribute (0 .. 1) and its colour is blended toward white by
`foam^0.8 · 0.95`.

The preset foam thresholds fall from Calm (0.42) to Swell (0.36) to Storm
(0.30), so a rougher sea needs less folding before foam appears. With the docs
scene sea (Storm, Wave height 1.25, frame 24) the surface has 23092 triangles,
a 0.68 m crest-to-trough range and 46 % of its vertices carry foam (mean 0.08);
the default Calm sea on the same tank has about 3 % foam (mean 0.004).

## Output attributes

Ocean Spectrum point attributes: `ocean_amplitude` (m), `ocean_wavelength` (m),
`ocean_frequency` (rad/s), `ocean_period` (s), `ocean_wave_number` (rad/m),
`ocean_steepness` (`a k`), `ocean_energy` (`a² / 2`), `ocean_phase` (rad) and
`ocean_direction` (unit vector in XZ). Detail floats: `ocean_components`,
`ocean_wind_speed`, `ocean_wind_direction`, `ocean_wave_scale`,
`ocean_choppiness`, `ocean_seed`, `ocean_resolution`, `ocean_foam_threshold`,
`ocean_gravity`, `ocean_spread`, `ocean_preset`, `ocean_significant_height`,
`ocean_peak_period`, `ocean_peak_wavelength`, `ocean_total_energy`; detail
string `ocean_preset_name`.

Ocean Surface mesh point attributes: `foam` (the 0 .. 1 foam mask splatted from
the free-surface particles). The intermediate free-surface particle geometry
also carries `v` (particle velocity). Detail floats: `ocean_frame`, `ocean_particles`,
`ocean_surface_particles`, `ocean_triangles`, `ocean_surface_points`,
`ocean_stepped`, `ocean_separation`, `ocean_fill`, `ocean_grid`,
`ocean_substeps`, `ocean_wind_speed`, `ocean_wind_direction`,
`ocean_wave_scale`, `ocean_choppiness`, `ocean_wave_height_scale`,
`ocean_significant_height`, `ocean_peak_period`, `ocean_peak_wavelength`,
`ocean_foam_threshold`, `ocean_foam_amount`, `ocean_foam_particles`,
`ocean_foam_vertices`, `ocean_foam_coverage`, `ocean_foam_mean`,
`ocean_foam_max`, `ocean_wave_top`, `ocean_wave_bottom`, `ocean_wave_range`,
`ocean_surface_volume`, `ocean_divergence`, `ocean_preset`, `ocean_capped`,
`ocean_sponge`, `ocean_resumed`;
detail strings `ocean_preset_name` and, on error, `ocean_error`. The mesh also
keeps `flip_surface_volume` from the surface extractor.

## Viewport, HUD and headless render

The Scene View draws the water mesh with its vertex colours and normals, lit
by the shared studio lights, on desktop and in the browser. When the displayed
geometry comes from Ocean Surface the Scene View shows an Ocean badge at the
bottom left with the preset and wind, significant height, peak period and
wave range, the FLIP particle, triangle and frame counts, and the foam
percentage, mean and threshold.

The headless renderer renders the same mesh. `stream ocean --save-scene PATH`
writes the Ocean Spectrum and Ocean Surface nodes as a scene file, so the same
setup renders offline:

```text
stream ocean --preset storm --frame 24 --save-scene /tmp/ocean-waves.json
stream --render /tmp/ocean-headless.png --scene /tmp/ocean-waves.json \
  --width 960 --height 540 --samples 8 --frame 24
```

The render uses the ocean scene's timeline frame: pass the same `--frame` you
solved. The ocean force and the surface follow the playhead, so frame 1 is the
initial spectrum state and later frames are the simulated water.

## CLI

`stream ocean` evaluates the spectrum, solves the surface and prints a one-line
readback shared with the MCP tool:

```text
stream ocean --preset storm --frame 24
ocean: preset Storm components 128 wind 14.0 m/s direction 30 deg wave_scale 1.00
choppiness 1.00 significant_height 0.406 m peak_period 1.36 s peak_wavelength 2.88 m
foam_threshold 0.30 frame 24 particles 2080 triangles 25288 foam_vertices 5784
foam_coverage 0.457 foam_mean 0.083 stepped 23
```

(The real output is one line.) Flags, all optional:

| Flag | Meaning |
| --- | --- |
| `--preset calm\|swell\|storm\|custom` | Preset; shaping flags without a preset select Custom |
| `--wind-speed`, `--wind-direction`, `--wave-scale`, `--choppiness`, `--seed`, `--resolution`, `--foam-threshold`, `--gravity`, `--spread` | Spectrum controls |
| `--frame`, `--start`, `--end`, `--fps` | Surface timeline |
| `--container X,Y,Z`, `--fill`, `--separation`, `--grid`, `--substeps` | Tank and FLIP controls |
| `--tank-gravity`, `--wave-height`, `--forcing`, `--foam`, `--voxel`, `--threshold`, `--smooth`, `--viscosity`, `--solver-seed` | Surface controls (`--gravity` is the spectrum's dispersion gravity, `--tank-gravity` is the water gravity) |
| `--save-scene PATH` | Write the two-node ocean graph as a scene JSON |

Bad numbers, unknown flags, missing values and unknown presets exit with code 1
and name the flag.

## MCP

The MCP tool `stream_ocean_sim` exposes the same controls as snake_case
properties: `preset`, `wind_speed`, `wind_direction`, `wave_scale`,
`choppiness`, `seed`, `resolution`, `foam_threshold`, `gravity`, `spread`,
`frame`, `start`, `end`, `fps`, `container` ("x,y,z"), `fill`, `separation`,
`grid`, `substeps`, `tank_gravity`, `wave_height`, `forcing`, `foam`, `voxel`,
`threshold`, `smooth`, `viscosity`, `solver_seed` and `manual_time`. It returns
the same one-line readback as the CLI, or an error result (`isError: true`)
for an unknown preset.

## Browser and desktop

Both builds run the same Rust spectrum and FLIP code, so the ocean renders in
the viewport and the headless renderer on desktop, and in the browser Scene
View. Ocean Surface writes no disk cache, so it behaves the same on both. The
solver is CPU code in WebAssembly in the browser: the default Storm at frame 24
takes about 1.2 s in the native debug build on the build machine and longer in
the browser; lower Resolution, Particle separation, Grid resolution or Frame
to make it interactive.

## Worked example

The docs scene `ocean-waves` is the in-app example: Ocean Spectrum is set to
Storm (wind 14 m/s, direction 28°, wave scale 1.0, choppiness 1.0, seed 3,
resolution 96, foam threshold 0.30, spread 25°) and feeds Ocean Surface
(container 4.6 × 2.0 × 3.2 m, fill 1.05 m, separation 0.17, grid 24, substeps
2, wave height 1.25, voxel size 0.11, threshold 0.22, smooth 2, viscosity
0.03) at frame 24. Open it with `--ui-shot ocean-waves` or
`?pane=ocean-waves`. The same graph comes from
`stream ocean --preset storm --frame 24 --save-scene ocean.json`.

## Tests

- `ocean::tests::spectrum_geometry_has_one_point_per_component_with_its_numbers`
  checks the component count, attributes, deep-water dispersion `w = sqrt(g k)`,
  `λ = 2π/k`, the exact significant wave height `4 sqrt(Σ a²/2)`, the wind-side
  rose, determinism and seed changes.
- `ocean::tests::spectrum_controls_change_waves_and_directions` checks wind
  speed, wave scale (wavelength doubles, period times sqrt 2), choppiness,
  resolution, wind direction and gravity.
- `ocean::tests::presets_are_ordered_calm_swell_storm_and_custom_uses_sliders`
  checks the preset table, the calm < swell < storm height order, Custom, and
  range clamping.
- `ocean::tests::surface_rejects_missing_damaged_and_empty_spectrum_input`
  checks the error paths and a valid solve after them.
- `ocean::tests::ocean_surface_comes_from_the_simulated_water_and_changes_over_frames`
  checks the mesh comes from the FLIP tank (triangles, particles, foam per
  vertex, container bounds, surface height) and evolves from frame 1 to 8.
- `ocean::tests::storm_folds_more_foam_than_calm_and_threshold_controls_the_mask`
  checks storm foam beats calm foam, foam stays a 0 .. 1 mask, a higher foam
  threshold leaves less foam and Foam amount 0 turns the mask off.
- `ocean::tests::fold_masks_measure_crowding_on_a_flat_and_a_compressed_lattice`
  checks the fold measure itself: flat lattice folds none, a compressed
  surface folds into foam, threshold and amount scale the mask.
- `ocean::tests::surface_clamps_controls_and_caps_the_tank` checks control
  clamps, the wall trim and the 5200-particle tank cap.
- `app::tests::ocean_waves_docs_scene_simulates_a_flipping_sea_with_fold_foam`
  checks the docs scene result and the Ocean Spectrum output.
- `tests/ocean_cli.rs` checks `stream ocean` (preset, Custom, errors,
  `--save-scene`) and the MCP `stream_ocean_sim` tool.

## Limitations

- The tank is closed. Waves are absorbed in the 0.16 band along the four
  vertical walls instead of reflecting, but there is no open ocean domain,
  no beach or sloping bathymetry, and waves that cross the tank still meet
  and interfere in the open middle.
- The surface is the narrow-band density isosurface of the free-surface
  particles, so edges are rounded at the splat radius and features thinner
  than the voxel size can drop out. The mesh is a single free-surface sheet,
  not the closed water volume.
- Fold foam is measured from simulated particle crowding and crest steepness.
  It is not a topological Jacobian of the surface mesh, and there is no
  separate whitecap spray, bubble or aeration simulation.
- The spectrum is a seeded statistical sampling of the Pierson-Moskowitz
  distribution, not an FFT spectrum; `Resolution` components are fewer than a
  spectral grid and change the sea slightly.
- Incremental resume is an in-memory cache of one tank per thread: it is not
  saved to disk, it is lost on scene reload or app restart, and scrubbing back
  to an earlier frame restarts from Start frame. The particle count is capped
  at 5200.
- There is no coupling from the simulated ocean back into other objects
  (floating bodies, boats or RBD), and no shallow-water or flat-tank solver.
- The peak-wavelength and significant-height relations are tank-scaled
  formulas (documented above), not a full wind-fetch oceanographic model.
