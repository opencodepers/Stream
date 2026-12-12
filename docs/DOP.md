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
6. **Rigid Body** integrates position and rotation, resolves the floor, then
   the static colliders, then body-body contacts, with restitution and
   friction. A rebound slower than two gravity steps is dropped, so a body
   rests on the floor instead of jittering.
7. **Lifetime** subtracts `rate * dt` from every finite lifetime and removes
   the objects that reach zero.

Steps 1 to 3 are forces; 4 to 6 are the object solvers; 7 is cleanup. The
order is fixed so two cooks of the same frame agree.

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
  same parameter widgets as the Parameters pane.

The pane reads `dop::last_state()`, the state of the most recent DOP cook on
that thread, so it always shows what the node actually produced.

## Tests

Ten unit tests in `src/dop.rs` and one scenario runner in
`src/dop_scenarios.rs` cover the settle, the resume, the sphere and box
colliders, spawn, lifetime, the bridge and a damaged state file. The runner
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
- No VEX or Python microsolver; parameters are the only input.
- No subdata, no data bindings between objects, no simulation groups or
  takes.
- State files are JSON, not Houdini's binary `.sim`, and a resume needs the
  whole state of the frame, not just a partial object stream.
