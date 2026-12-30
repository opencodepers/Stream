# The DOP network

A DOP network in Houdini holds solver objects and a stack of microsolvers that
act on them in order, and it can save the state of a frame and continue from
it. Stream now has that as one SOP node with two inputs, in `src/dop.rs`.

This page covers what it does, how the state is stored, the resume proof, the
bridge to SOPs, each solver, the pane, and what is still missing.

## The node

**DOP Network**, `NodeKind::DopNetwork`, two inputs:

- input 0: the objects. Each non-empty input geometry becomes one solver
  object.
- input 1: static colliders. Each point is a sphere with a `radius` or
  `pscale` attribute (0.25 when neither is present), or a box when the point
  carries an `extent` vector of half sizes.

Parameters, in sheet order:

| Group | Parameters |
| --- | --- |
| Object | Object name, Objects (Rigid, Wire, Ripple, Static), Mass, Lifetime, Radius, FPS |
| Gravity | Gravity on/off, Gravity force |
| Wind | Wind on/off, Wind force, Drag |
| Ripple | Ripple on/off, speed, damping, amplitude, resolution, size |
| Wire | Wire on/off, segments, stiffness, elasticity, plasticity, iterations |
| Rigid Body | Rigid on/off, Restitution, Friction, Floor, Iterations |
| Spawn | Spawn on/off, frame, count, position, radius, mass, lifetime |
| Lifetime | Lifetime on/off, rate |
| VEX Microsolver | VEX microsolver on/off, VEXpression, VEX run over (Points, Primitives, Volumes), VEX group (All, Rigid, Wire, Ripple, Static) |
| Cache | Cache path, Resume, Write, Frame |

`Radius` 0 takes the radius from the object's own points. `Lifetime` 0 means
the object never expires.

## Objects and state

```rust
pub struct DopObject {
    pub id: u32,
    pub name: String,
    pub kind: ObjectKind,
    pub position: Vec3,
    pub rotation: Vec3,
    pub velocity: Vec3,
    pub angular_velocity: Vec3,
    pub mass: f32,
    pub lifetime: Option<f32>,
    pub radius: f32,
    pub geometry: Geometry,
}

pub struct DopState {
    pub frame: i32,
    pub next_id: u32,
    pub objects: Vec<DopObject>,
}
```

The object geometry is local to `position` and `rotation`. A rigid or static
object is re-centred on its centroid when it is created, so the object
transform is the only thing that moves it. Wire and ripple objects simulate in
world space and keep their transform at zero; their state lives in their own
attributes (`dop_prev`, `dop_base`, `wire_rest`, `ripple`, `wave_velocity`,
`dop_resolution`, `dop_size`).

Objects are created by the input or by the Spawn microsolver, and removed by
the Lifetime microsolver or by the input having no points. Ids come from
`next_id` and never repeat.

## The chain

The chain always runs in this order, and each solver only touches the object
kinds it owns:

1. **Spawn** creates `count` balls at `frame`, on a small ring around the
   spawn position.
2. **Gravity** adds `force * dt` to the velocity of every rigid object with
   mass above zero.
3. **Wind** adds `force * dt` and then scales the velocity by
   `1 - drag * dt`.
4. **Ripple** rebuilds a `RippleField` from the stored height and velocity,
   advances it one frame with the input points as sources, and stores the
   result back.
5. **Wire** rebuilds a `WireCable` from `dop_base`, the current points,
   `dop_prev` and `wire_rest`, steps it one frame, and stores the result.
6. **Rigid Body** applies any extra force left by the VEX microsolver from the
   previous step, then integrates position and rotation, resolves the floor,
   then the static colliders, then body-body contacts, with restitution and
   friction. A rebound slower than two gravity steps is dropped, so a body
   rests on the floor instead of jittering.
7. **VEX Microsolver** runs one VEX snippet once over the selected objects,
   in the same chain order as the other solvers (see below).
8. **Lifetime** subtracts `rate * dt` from every finite lifetime and removes
   the objects that reach zero.

Steps 1 to 3 are forces; 4 to 6 are the object solvers; 7 is the VEX
microsolver; 8 is cleanup. The order is fixed so two cooks of the same frame
agree.

## The VEX microsolver

The **VEX Microsolver** is a normal chain node, turned on with `VEX
microsolver`. It runs once per step, after Rigid Body and before Lifetime, and
uses the same VEX interpreter as the Attribute Wrangle SOP and the POP nodes.

- **VEXpression** holds the snippet.
- **VEX run over** selects **Points**, **Primitives** or **Volumes**. Points
  and Primitives read the object geometry that the solver already has. Volumes
  runs once per voxel over every dense volume in each selected object: each
  field binds as `@<field>` (`@density`), `@P` is the voxel centre, writes go
  back to the grid and a write to a new float name creates a new volume field.
  Objects without volumes are skipped; when no selected object has a volume
  the run reports `no volume data on the selected objects` and changes
  nothing.
- **VEX group** filters the objects: **All**, **Rigid**, **Wire**, **Ripple** or
  **Static**.

The solver state is exposed on every point (and copied to the primitive class
in a primitive run) as readable and writable attributes:

| Attribute | Meaning |
| --- | --- |
| `@P` | world position of the point; writing it moves the object. A rigid or static object is re-centred on the new centroid, so a position write reaches the next step. |
| `@v` | object velocity; writing it changes the next Rigid Body integration |
| `@mass` | object mass; writing it changes body-body contact response |
| `@orient` | object orientation as Euler XYZ radians (Houdini uses a vector4 quaternion; Stream stores Euler angles here) |
| `@w` | angular velocity |
| `@force` | extra force for the rigid solver. It is added to velocity on the next step as `force / mass * dt`, then cleared |
| `@dop_id` | object id, read-only in practice |

The object's own field attributes stay available by name. A ripple object
exposes `@ripple` (height) and `@wave_velocity`; a wire object exposes
`@wire_tension`, `@wire_rest`, `@dop_prev` and `@dop_base`; every object keeps
`@Cd`, `@N`, `@uv` and any custom attribute. Writing a field attribute stores
it back on the object geometry, so the next Ripple or Wire step uses the new
values.

The snippet runs on a copy of the state. A compile error, a runtime error or
a call on a missing attribute discards the copy and leaves the step exactly as
it would be without the microsolver. The DOP pane shows the error under the
VEX Microsolver heading with the step number, for example `step 12: ...`, and
shows `No error` when the last run was clean. The error does not stop the
simulation; later steps still cook.

## Saving and resuming

The whole state of a frame is one JSON file, `dop.0001.dop`, `dop.0002.dop`,
... under the Cache path. `Write` saves the initial state and then every
frame. `Resume` looks for the newest file at or before the requested frame,
loads it, and steps from there; `initial_state` is not rebuilt in that case,
so ids and object order continue.

The resume proof is a test and a scenario file:

- `dop::tests::a_resumed_cook_matches_a_fresh_one_bit_for_bit`
- `tests/dop/resume.json`: 40 frames, resume from the saved frame 20.

Both cook frames 1 to 40 in one run and frames 21 to 40 from the state of
frame 20 in a second run, and compare the two states as serialised JSON. They
are equal byte for byte: positions, velocities, rotation, lifetime, ids,
geometry, every attribute and every detail value. The second run reports
`resumed_from = Some(20)` and `stepped = 20`.

A damaged state file is reported with the file name and the frame is not
silently restarted; `dop::tests::a_damaged_state_file_names_the_file` holds
that.

## The SOP bridge

Both directions are the node's inputs and output:

- SOP to DOP: input 0 geometry becomes objects, input 1 points become
  colliders.
- DOP to SOP: the node returns one geometry with every object in world space,
  with its point and primitive attributes, plus:
  - `dop_id`, `dop_mass`, `dop_lifetime`, `dop_speed` per point,
  - `dop_id` per primitive,
  - `dop_frame`, `dop_objects`, `dop_resumed` in the detail,
  - the object's own attributes (`ripple`, `wire_rest`, `wire_tension`,
    `dop_prev`, ...) copied per point.

So a DOP result is ordinary SOP geometry: it renders, it goes into a File
Cache or a SAP, and every point knows which object it came from.

## The solvers on top

- **Rigid**: gravity, a ground plane at `Floor`, sphere and box colliders
  from input 1, body-body sphere contacts split by mass, restitution,
  friction, and rolling spin from floor contact. `tests/dop/rigid_settles.json`
  drops a ball from y = 4 and checks that it rests one radius above the floor
  with speed under 0.001. `sphere_collider.json` and `box_collider.json` check
  that the body stays outside a sphere and rests on a box.
- **Ripple**: the same `RippleField` the Ripple SOP uses, stepped one frame per
  cook. `tests/dop/ripple_object.json` checks a wave rises above 0.01 m and the
  field edge stays at rest.
- **Wire**: the same `WireCable` the Wire SOP uses, stepped one frame per cook.
  `tests/dop/wire_object.json` checks the middle sags and both pins hold.
- **Static**: a collider object that is never moved.

## The pane

The **DOP Network** pane (`Pane::DopNetwork`), in the lower dock of the Build
workspace:

- play, pause and step, which drive the normal timeline,
- the frame number and the selected network's title, kind and cache,
- the object table of the last cook: id, name, kind, mass, speed, lifetime and
  position,
- each microsolver in chain order with only the parameters it owns, using the
  same parameter widgets as the Parameters pane,
- the VEX Microsolver VEX field, run-over and group controls, with its error
  line underneath (the step number and message, or `No error`).

The pane reads `dop::last_state()`, the state of the most recent DOP cook on
that thread, so it always shows what the node actually produced.

## Tests

Thirteen unit tests in `src/dop.rs` and one scenario runner in
`src/dop_scenarios.rs` cover the settle, the resume, the sphere and box
colliders, spawn, lifetime, the bridge, a damaged state file, the VEX
microsolver force and error cases, its solver data attributes, primitive runs
and its scene round trip. The runner
reads every `tests/dop/*.json` file, so adding a case is adding a file.

## Measured numbers

Release build, this laptop, `--dop-bench`, three runs:

| Case | Time |
| --- | --- |
| 4 rigid objects, 120 frames, floor and body contacts | 0.07-0.14 ms total |
| Ripple object at 128 x 128, 60 frames, 16384 points | 92.6-109.5 ms (1.54-1.82 ms per frame) |
| 120 state files, 4 rigid objects | 421-449 ms, 5.23 MB, 0.044 MB per file |

The rigid case is small because it is 4 bodies of 96 points each. The ripple
case is the real cost of the network: the state is rebuilt into a heightfield
and back on every frame.

## What the network still cannot do

- No constraints: no pin, spring, glue, angular or hard constraints between
  objects. Bodies collide, they do not link.
- One solver per object kind and no per-object overrides: every rigid object
  in the network shares the same restitution, friction and floor.
- Rotation is driven by floor contact only; there is no inertia tensor and no
  angular collision response.
- Body-body contacts are sphere against sphere. Boxes collide with bodies, not
  with each other.
- No gas fields, no volume collision, no SDF colliders.
- No POPs: the chain has objects, not particles. There is no birth, event or
  stream operator.
- Dense Volume SOP volumes only: no sparse VDB or gas simulation fields, no
  volume collision and no Python microsolver.
- No subdata, no data bindings between objects, no simulation groups or
  takes.
- State files are JSON, not Houdini's binary `.sim`, and a resume needs the
  whole state of the frame, not just a partial object stream.

## Constraint Network and solver constraints

**Constraint Network** (`NodeKind::ConstraintNetwork`, `src/constraints.rs`)
reads its input geometry and a point group, and outputs one constraint point per
constraint with its settings as point attributes: `constraint_type` (Pin=0,
Hinge=1, Spring=2, Glue=3, Soft=4), `constraint_a`, `constraint_b`,
`constraint_target`, `constraint_rest_length`, `constraint_stiffness`,
`constraint_damping`, `constraint_breaking_impulse`,
`constraint_breaking_distance`, `constraint_angle_min`, `constraint_angle_max`,
`constraint_axis`, `constraint_falloff` and `broken` (0 initially).

The SOP parameters (all editable in the Parameters pane and saved with the
scene) are: Constraint type, Group, Max distance, Stiffness, Damping, Breaking
impulse, Breaking distance, Hinge axis, Angle min, Angle max, Target point and
Falloff. When the input is fractured pieces, targets are piece ids: Pin, Hinge
and Soft make one constraint per selected piece, and Spring and Glue make pairs
of pieces within Max distance. When the input is a point mesh (cloth), targets
are point indices and Spring/Glue follow mesh edges within Max distance.

The constraints feed the existing solvers through input 2:

- **RBD Solve** reads constraint geometry in slot 2 next to the pieces in slot
  0 and Collision Ground in slot 1. Pin locks a piece to its target position;
  Hinge keeps rotation on one axis and clamps its angle to the range; Spring
  applies stiffness and damping along the pair direction toward rest length;
  Glue adds glue bonds that break above the breaking impulse or when the pair
  separates past rest length plus breaking distance; Soft pulls toward the
  goal with stiffness and damping. A broken glue bond sets the `broken` point
  attribute written back on the RBD Solve result (plus the `rbd_broken`,
  `constraint_broken` and `constraint_count` detail values).
- **Cloth Solve** reads constraint geometry in slot 2 next to the cloth mesh in
  slot 0 and Wind in slot 1. Pin holds points at their target, Spring and Glue
  add distance goals (Glue breaks past its distance threshold and writes
  `broken` back), and Soft pulls the grabbed point or the points inside the
  Falloff radius toward their rest positions with per-point falloff stiffness.

The proof tests cover a glued RBD pair that holds under a small impulse and
breaks above threshold with `broken` set, a hinge that clamps rotation to its
range, a spring that returns to rest length, and Constraint Network pins and
soft grabs on cloth (`src/rigid.rs`, `src/cloth.rs`, `src/constraints.rs`,
`tests/sim_constraints.rs`). Shots are in `docs/shots/sim-constraints/`.
