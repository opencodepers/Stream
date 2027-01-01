# Soft bodies: MPM and FEM

Stream has two soft-body solvers on the SOP graph. **MPM** is a material point
method with snow, sand and mud plasticity. **FEM** is a tetrahedral finite
element solver with corotated elasticity and plastic yield. Both take an
optional source in input 1 and static colliders in input 2, the same way RBD
Solve and the FEM Network read their second and third inputs. Both rebuild the
state from the start frame with fixed steps, so playback is deterministic for a
given seed and parameter set. Neither solver adds a hidden force: a block left
in free space only moves under Gravity and its own elastic or plastic forces.

Source: `src/softbody.rs` (both solvers, presets, geometry, tests),
`src/nodes.rs` (node definitions and wiring), `src/fem.rs` (tetrahedralisation
borrowed by FEM), `src/dop.rs` (collider parsing). Docs scenes:
`mpm-softbody` and `fem-softbody` (`--ui-shot mpm-softbody`,
`--ui-shot fem-softbody`, browser `?pane=mpm-softbody`, `?pane=fem-softbody`).

## Nodes

| Node | Input 1 (source) | Input 2 (colliders) | Output |
| --- | --- | --- | --- |
| MPM | Optional points or a closed triangle mesh; no input = a default falling block | Optional colliders | One deformed material cube per particle (a rest cube of side `mpm_spacing` transported by the particle deformation gradient F) with `v`, `speed`, `stress`, `plastic`, `material`, `active` and `mpm_center` |
| FEM | Optional closed triangle surface; no input = a default block | Optional colliders | Deformed surface mesh with `v`, `fem_stress`, `fem_plastic`, `fem_pin` and normals |

The Material parameter chooses the model and the display colour: Snow, Sand
and Mud for MPM (`MPM_COLOURS`); Jelly, Rubber and Soft for FEM
(`FEM_COLOURS`). The **Presets** list in the Parameters pane, the CLI
`--preset` flag and the MCP `preset` property all read the same tables
(`MPM_PRESETS`, `FEM_PRESETS`), which write every material parameter at once.

## Colliders

Input 2 is read with the same `dop::colliders_from_geometry` convention the
RBD, Vellum and FEM Network nodes use:

- A point is a sphere; its radius comes from the float point attribute
  `radius`, then `pscale`, then `extent`, default 0.1.
- A `Collision Ground` node writes a ground plane with its height and friction
  (and optional walls).
- Boxes and other closed colliders push bodies out along their face normals.

The node's own **Floor** stays active in addition to any collider geometry. A
collider is static: nothing in these solvers moves it. Missing or empty
collider input is not an error; the floor still holds the bodies.

## MPM: how the solver works

MPM discretises a body as particles that carry position, velocity, an affine
velocity gradient, a deformation gradient `F`, a plastic Jacobian `Jp` and the
particle volume. Every frame runs the target frame minus start frame steps.
Each step does:

1. **P2G.** Particles splat mass and momentum (with the affine term) onto a
   regular grid of `Grid resolution` cells over `Domain size`. The grid has one
   extra layer of nodes on each side of the domain.
2. **Grid update.** Gravity is added; every grid node inside the floor or a
   collider is projected out and its normal velocity clipped by Friction.
3. **G2P.** Grid velocities and affine gradients are interpolated back to the
   particles. A particle that leaves the domain is clamped at its wall.
4. **Constitutive model.** The deformation gradient gives the small-strain
   energy with the Lamé parameters from Young's modulus and Poisson ratio
   (`lame`). The model depends on Material:
   - **Snow**: `Jp` is clamped to the compression and tension limits, `F` is
     rescaled by `Jp`, and the Lamé parameters are multiplied by the hardening
     factor (`exp(hardening * (1 - Jp))`), so snow gets stiffer as it packs.
     Compressive stress is never allowed to pull a hard snow ball apart.
   - **Sand**: `F` is pushed back to the plasticity yield surface with the
     Drucker-Prager style friction angle derived from Friction, so sand flows
     when the shear stress exceeds its friction and stops at its angle of
     repose.
   - **Mud**: cohesion adds a yield offset on top of the friction surface and
     Viscosity adds a viscous stress so mud flows as a thick cohesive fluid.
     Higher cohesion keeps a mud lump together longer; it still spreads
     farther than sand under its own weight.

The stress projection runs a few fixed-point iterations per substep and
`mpm_max_stress` reports the largest remaining yield excess so the truncation
is measurable.

### CFL and substeps

The elastic wave speed is `sqrt((lambda + 2 mu) / density)` scaled by the snow
hardening factor. The solver computes the substeps needed for the CFL number:

```text
needed = ceil( dt_frame * wave_speed / (CFL * cell) )
substeps = max(Substeps, needed)
```

`Substeps` is a floor, not a cap: raising it makes the solve stiffer and more
accurate. `CFL` from 0.05 to 2.0 sets the explicit stability target; the usual
choice is 0.5 to 0.9. When the CFL would need more than 32 substeps the solver
caps the substep count at 32 and scales the stiffness down so the explicit
step stays stable. `mpm_substeps`, `mpm_cfl` and `mpm_stiffness_scale` report
what actually ran, and the node clamps the inputs to the documented ranges.

### Source geometry and groups

- **No input:** a default block of `Particles` points that falls under gravity
  onto the floor.
- **Points (no triangles):** each point becomes a particle. A `v` vector
  attribute on the input, when present, gives the initial velocity. The point
  volume is estimated from the point cloud bounds.
- **Closed triangle mesh:** the bounds are filled with a lattice of about
  `Particles` samples, and only samples inside the mesh (ray parity test)
  become particles, so a bowl or a letter shape keeps its form. A mesh that
  encloses no volume reports an error.

`Group` selects the particles to simulate. For a point-cloud source it is a
point group on the input; for the default block or a mesh it is a group
expression over the particle indices. Particles outside the group stay in the
output with `active = 0` and do not move. A group that matches nothing is an
error and leaves the message in `mpm_error` and `softbody::last_error()`.

## FEM: how the solver works

FEM takes a closed triangle surface, tetrahedralises it with the same lattice
filler the FEM Network uses (`fem::tetrahedralize` at `Resolution` cells per
axis; 4 = coarse, 5 = the default, 10 = the finest practical), and simulates
the tetrahedra with explicit corotated elasticity:

1. Each tetrahedron stores its rest shape inverse and volume. Lumped nodal
   masses give a quarter of the tetrahedron mass to each of its four nodes.
2. Every substep computes, per tetrahedron, the deformation gradient from the
   current node positions, applies the polar rotation, forms the corotated
   Piola stress with the Lamé parameters from Young's modulus and Poisson
   ratio, and accumulates internal forces on the nodes.
3. Gravity is added; nodes below the floor or inside a collider are projected
   out with Friction, and their velocity is damped by Damping.
4. Plastic yield: when the stress exceeds the yield limit implied by
   Plasticity, the rest shape relaxes toward the current shape and the plastic
   strain grows, so the block keeps a permanent dent. `fem_max_plastic`
   reports the largest plastic strain reached.

`Pin group` names a point group on the source surface; the tetrahedron nodes
inside those surface points are held at rest, so a block can hang from a
pinned face. The output is the source surface (embedded barycentrically into
the tetrahedra and moved with them), with recomputed normals, colour by
Material and a colour shift toward the material colour where plastic strain is
large.

### CFL and substeps

The longitudinal wave speed is `sqrt((lambda + 2 mu) / density)`. The solver
takes `max(Substeps, ceil(dt_frame * wave_speed / (CFL * cell)))` substeps,
where `cell` is the tetrahedral lattice spacing, capped at 32 with the same
honest stiffness scaling as MPM. `fem_substeps`, `fem_cfl` and
`fem_stiffness_scale` report the values used.

## Parameters: MPM

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Frame | 24 | Start .. End | Target frame to solve to |
| Material | Snow | Snow / Sand / Mud | Constitutive model and colour |
| Particles | 1200 | 16 .. 12000 | Particle count for the default block or a mesh fill; a point source keeps its own points (capped) |
| Grid resolution | 24 | 8 .. 48 | Grid cells per axis |
| Domain size | 2.0 | 0.2 .. 20 | Width of the square simulation domain in metres; floor at Floor, centred on X and Z |
| Gravity | -9.8 | -100 .. 100 | Vertical acceleration in m/s^2 |
| Friction | 0.55 | 0 .. 1 | Collider and plasticity friction |
| Cohesion | 0.0 | 0 .. 5000 | Yield offset of the mud model in pascals |
| Hardening | 10.0 | 0 .. 20 | Snow hardening exponent |
| Young's modulus | 30000 | 100 .. 200000 | Elastic modulus in pascals |
| Poisson ratio | 0.2 | 0 .. 0.49 | Lateral contraction ratio |
| Plasticity | 0.025 | 0 .. 0.5 | Plastic flow rate multiplier |
| Viscosity | 0.05 | 0 .. 2 | Viscous stress multiplier (mud) |
| Density | 300 | 1 .. 5000 | Particle density in kg/m^3 |
| Group | (empty) | point group or index expression | Particles to simulate |
| Substeps | 2 | 1 .. 32 | Minimum solver substeps per frame |
| CFL | 0.8 | 0.05 .. 2.0 | Explicit stability target |
| Floor | 0.0 | -100 .. 100 | Floor height in metres |
| Start frame | 1 | >= 1 | First simulated frame |
| End frame | 48 | >= Start frame | Last simulated frame |
| FPS | 24 | 1 .. 240 | Frames per second |
| Seed | 1 | >= 0 | Jitter and source fill seed |
| Manual Time | off | on / off | Hold `Frame` instead of following the playbar |

## Parameters: FEM

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Frame | 24 | Start .. End | Target frame to solve to |
| Material | Jelly | Jelly / Rubber / Soft | Display colour and preset identity |
| Resolution | 5 | 2 .. 10 | Tetrahedral lattice cells per axis |
| Gravity | -9.8 | -100 .. 100 | Vertical acceleration in m/s^2 |
| Young's modulus | 2500 | 100 .. 200000 | Elastic modulus in pascals |
| Poisson ratio | 0.42 | 0 .. 0.49 | Lateral contraction ratio |
| Density | 1000 | 1 .. 20000 | Density in kg/m^3 |
| Damping | 0.12 | 0 .. 1 | Velocity damping per substep |
| Plasticity | 0.0 | 0 .. 0.5 | Plastic flow rate at yield |
| Friction | 0.35 | 0 .. 1 | Floor and collider friction |
| Floor | 0.0 | -100 .. 100 | Floor height in metres |
| Pin group | (empty) | point group on the surface | Points held at rest |
| Substeps | 2 | 1 .. 32 | Minimum solver substeps per frame |
| CFL | 0.8 | 0.05 .. 2.0 | Explicit stability target |
| Start frame | 1 | >= 1 | First simulated frame |
| End frame | 48 | >= Start frame | Last simulated frame |
| FPS | 24 | 1 .. 240 | Frames per second |
| Manual Time | off | on / off | Hold `Frame` instead of following the playbar |

## Material presets

MPM presets (`MPM_PRESETS`):

| Preset | Material | Friction | Cohesion | Hardening | Young's | Poisson | Plasticity | Viscosity | Density |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Snow | Snow | 0.55 | 0.0 | 10.0 | 60000 | 0.20 | 0.025 | 0.05 | 300 |
| Sand | Sand | 0.75 | 0.0 | 0.0 | 100000 | 0.30 | 0.02 | 0.05 | 1500 |
| Mud | Mud | 0.15 | 1200 | 0.0 | 4000 | 0.35 | 0.05 | 0.20 | 1600 |

FEM presets (`FEM_PRESETS`):

| Preset | Material | Young's | Poisson | Density | Damping | Plasticity | Friction |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Jelly | Jelly | 30000 | 0.42 | 1000 | 0.18 | 0.0 | 0.35 |
| Rubber | Rubber | 150000 | 0.40 | 1100 | 0.10 | 0.08 | 0.60 |
| Soft | Soft | 30000 | 0.30 | 300 | 0.25 | 0.10 | 0.50 |

The presets write the parameters; editing a parameter afterwards does not
change the preset identity, and the Presets list applies a whole row again.
The node's Material parameter has a matching set of built-in presets in the
Presets list (`recipes::builtin_presets`).

## Output attributes

MPM, per point (24 points and 12 triangles per particle cube: six quad faces split into two triangles):

- `v` (vector), `speed` (float): particle velocity.
- `stress` (float): von Mises stress of the particle at the end of the solve.
- `plastic` (float): accumulated plastic strain.
- `material` (float): 0 snow, 1 sand, 2 mud.
- `active` (float): 1 when the particle was simulated, 0 when a group
  excluded it.
- `mpm_center` (vector): the particle centre repeated on its 24 cube points.

The cube corners are `centre + F * (corner * spacing / 2)`, so stretch, squash,
shear and rigid rotation of F show as the real shape of each block. Face
normals transform by the inverse transpose of F and fall back to the rest
normal when F is singular.

MPM detail attributes: `mpm_frame`, `mpm_material`, `mpm_material_name`,
`mpm_particles`, `mpm_active`, `mpm_resolution`, `mpm_spacing`, `mpm_substeps`,
`mpm_cfl`, `mpm_stiffness_scale`, `mpm_steps`, `mpm_max_speed`,
`mpm_max_stress`, `mpm_max_plastic`, `mpm_min_det` and `mpm_error`.

FEM, per point: `v` (vector), `fem_stress` (float von Mises stress),
`fem_plastic` (float plastic strain), `fem_pin` (float 1 when pinned).

FEM detail attributes: `fem_frame`, `fem_material`, `fem_material_name`,
`fem_nodes`, `fem_tets`, `fem_surface_points`, `fem_pinned`, `fem_substeps`,
`fem_cfl`, `fem_stiffness_scale`, `fem_youngs`, `fem_steps`,
`fem_max_displacement`, `fem_max_speed`, `fem_max_plastic`, `fem_stress` and
`fem_error`.

On an error the node returns an empty geometry that carries the message in
`mpm_error` or `fem_error`; `softbody::last_error()` returns the same message
for the pane and the CLI.

## Errors and validation

- Non-finite numbers, Young's modulus <= 0, Poisson ratio outside 0 .. 0.49,
  density <= 0, CFL <= 0 and FPS <= 0 are rejected with the parameter name and
  the value in the message.
- `Frame` is clamped to `Start frame .. End frame`; `End frame` is clamped to
  be at least `Start frame`.
- MPM: a source mesh that encloses no volume, a point cloud that produces no
  particles, or a group that matches nothing are errors.
- FEM: a non-triangle input in the source socket, a surface over 40000 points,
  or a surface that tetrahedralises to no tetrahedra are errors.
- Unknown CLI presets and unknown MCP preset names return the valid names.

## CLI

```text
stream mpm --preset snow --frame 24 --particles 1200 --grid 24 --size 2.0 \
  --gravity -9.8 --friction 0.55 --cohesion 0 --hardening 10 --youngs 60000 \
  --poisson 0.2 --plasticity 0.025 --viscosity 0.05 --density 300 \
  --group "" --substeps 2 --cfl 0.8 --floor 0 --start 1 --end 48 --fps 24 \
  --seed 1 [--source file.bgeo] [--collider collider.bgeo]
stream fem --preset jelly --frame 24 --resolution 5 --gravity -9.8 \
  --youngs 30000 --poisson 0.42 --density 1000 --damping 0.12 \
  --plasticity 0 --friction 0.35 --floor 0 --pin "" --substeps 2 --cfl 0.8 \
  --start 1 --end 48 --fps 24 [--source file.bgeo] [--collider collider.bgeo]
```

`--preset` loads Snow, Sand or Mud for MPM and Jelly, Rubber or Soft for FEM;
any other flag overrides one parameter after the preset. `--material` is an
alias for `--preset`. `--input` and `--source` load the source geometry file
and `--collider` loads collider geometry. The command prints one line:

```text
mpm: frame 24 material Snow particles 512 active 512 substeps 2 cfl 0.80 stiffness_scale 1.000 max_speed 0.310 max_plastic 0.021 low_y 0.030 top_y 0.322 blobs 512 tris 4096
fem: frame 36 material Jelly nodes 216 tets 625 surface 150 pinned 0 substeps 2 cfl 0.80 stiffness_scale 1.000 max_displacement 0.213 max_speed 0.050 max_plastic 0.000 low_y 0.000 top_y 0.880
```

## MCP

- `stream_mpm_sim`: `preset` (`snow`, `sand`, `mud`), `material`, `frame`,
  `particles`, `grid` / `resolution`, `size`, `gravity`, `friction`,
  `cohesion`, `hardening`, `youngs`, `poisson`, `plasticity`, `viscosity`,
  `density`, `group`, `substeps`, `cfl`, `floor`, `start`, `end`, `fps`,
  `seed`, `source` (path), `collider` (path). Returns the same readback as the
  CLI.
- `stream_fem_sim`: `preset` (`jelly`, `rubber`, `soft`), `material`, `frame`,
  `resolution`, `gravity`, `youngs`, `poisson`, `density`, `damping`,
  `plasticity`, `friction`, `floor`, `pin`, `substeps`, `cfl`, `start`, `end`,
  `fps`, `source` (path), `collider` (path). Returns the same readback as the
  CLI.

Both return an error text for an unknown preset or a bad number.

## Browser and desktop

Both builds run the same Rust solvers in `src/softbody.rs`, so the MPM cubes
and FEM surfaces draw in the viewport and render in the headless renderer on
desktop and in the browser. Both are CPU code and run in WebAssembly in the
browser, slower than native. There is no disk cache for soft bodies; every
cook starts at the start frame. `tests/ocean_cli.rs`-style file paths in the
CLI and MCP tools are desktop only.

## Worked examples

- **`mpm-softbody`** (`--ui-shot mpm-softbody`, `?pane=mpm-softbody`): three MPM
  nodes drop a snow block, a sand pile and a mud pile at frame 24 of a 40 frame
  range, moved into three columns by Transforms and merged. A Collision Ground
  at height 0.65 sits under the sand node as its input 2 collider. The sand
  node is selected so its material, friction, cohesion and CFL controls are in
  view. The shot shows the white snow block holding its shape and the tan sand
  and brown mud heaps spread on the floor.
- **`fem-softbody`** (`--ui-shot fem-softbody`, `?pane=fem-softbody`): a rose
  Jelly block and a pale blue Soft block drop onto the floor and settle at
  frame 36 of 48 frames with Manual Time on; the Soft node reads a Collision
  Ground on its input 2. The Jelly node is selected.

The same setups from the CLI are `stream mpm --preset snow --frame 24` and
`stream fem --preset jelly --frame 36 --end 48`. The headless renderer renders
both docs scenes (`stream --render out.png --scene scene.json --width 960
--height 540 --samples 8 --frame 24`).

## Tests

Unit tests in `src/softbody.rs` cover the Lamé parameters and the Jacobi
eigendecomposition, the Kirchhoff stress symmetry and zero net torque, the
material presets and built-in node presets, the CFL and substep control and
parameter validation, snow falling and settling inside the domain, the sand
pile keeping a compact shape while mud spreads farther, snow hardening
changing the result, MPM colliders read from input 2, MPM point/mesh/group
sources, determinism and seeding, FEM plastic return mapping, the falling FEM
block deforming and settling, FEM presets and the pin group, FEM colliders and
error paths, and FEM determinism and frame clamping.

`src/app.rs` adds `mpm_softbody_docs_scene_settles_snow_sand_and_mud_on_the_floor`,
`fem_softbody_docs_scene_deforms_two_blocks_on_the_floor` and
`softbody_docs_scenes_render_headless`, which renders both docs scenes through
`headless::render_scene` and checks the PNG has content.

## Limitations

- MPM is a single material per node with three models (snow, sand, mud). There
  is no soil, concrete, metal, rubber, jello, water or honey preset, no mixing
  of materials in one run, and no GPU path.
- MPM draws one deformed cube per particle (the material element transported by
  F); the cubes are not welded into a single meshed surface, and surfaces inside
  the material (self-contact) are not resolved.
- MPM grid and particle caps: 48 cells per axis, 12000 particles, 32 substeps.
  When the CFL needs more substeps than 32 the stiffness is scaled down and
  `mpm_stiffness_scale` reports it; very stiff materials therefore behave
  softer than their stated modulus at large time steps.
- FEM uses the lattice tetrahedraliser in `src/fem.rs`, so a curved surface
  gets a shell of about one cell and a resolution above 10 is not offered.
  There is no fracture, fuse, target shape, self-collision or attachment beyond
  the pin group, and plasticity is a scalar relaxation, not a full plastic
  flow rule.
- Colliders are static spheres, boxes and ground planes from input 2. There
  are no deforming or moving colliders, and no soft-body-to-soft-body
  collisions.
- No disk cache and no partial resume: each cook re-simulates from the start
  frame, which costs time for long ranges, especially in the browser.
