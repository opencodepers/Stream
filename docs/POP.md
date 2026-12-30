# The POP network

A POP network in Houdini is a particle network: a stream of particles, a chain
of POP nodes that act on it in order, and state that can be saved and resumed.
Stream now has that as one SOP node with two inputs, in `src/pop.rs`. It sits
beside the DOP network (`docs/DOP.md`) and uses the same state-file idea.

## The node

**POP Network**, `NodeKind::PopNetwork`, two inputs:

- input 0: the birth source. Surface mode scatters over its points along their
  normals; Volume mode fills its `radius` spheres, or its bounding box when no
  `radius` attribute is present.
- input 1: the collision geometry. Every point is a sphere with `radius` or
  `pscale`, or a box when it carries an `extent` vector.

Parameters, in sheet order:

| Group | Parameters |
| --- | --- |
| Network | Name, FPS |
| Birth | Birth on/off, rate, life, life variance, from (Surface or Volume), group, particle radius |
| Emit Velocity | on/off, mode (Normal, Cone, Inherit), speed, cone angle |
| Force | on/off, gravity, wind, drag, group filter |
| Collision | on/off, mode (Kill, Slide), bounce, friction, group filter |
| Age | on/off, kill at end of life, group filter |
| Group | on/off, from, to |
| Cache | Cache path, Resume, Write, Frame |
| Wrangle | on/off, VEXpression, group filter |
| VOP | on/off, graph (edited in the POP pane), group filter |

## Particles and state

```rust
pub struct Particle {
    pub id: u32,
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub life: f32,
    pub group: u8,
    pub mass: f32,
    pub radius: f32,
    pub color: Vec3,
    pub normal: Vec3,
    pub source_velocity: Vec3,
    pub emitted: bool,
}

pub struct PopState {
    pub frame: i32,
    pub next_id: u32,
    pub birth_remainder: f32,
    pub particles: Vec<Particle>,
}
```

`birth_remainder` keeps the fractional part of a birth rate, so 30 particles
per second at 24 fps gives 30 per second and not 24 or 48. Ids never repeat.

The stream is a different type from `crate::dop::DopObject` on purpose: an
object has a transform, a mass and a simulation body; a particle has a birth
point, an age and a life.

## The chain

The chain runs in this order every frame:

1. **Birth** adds `rate * dt` particles from the source. Life is `life` plus
   or minus half the variance. The particle keeps the source normal and the
   source `v` attribute.
2. **Emit Velocity** gives each particle that has not been emitted its first
   velocity:
   - Normal: `normal * speed`,
   - Cone: a random direction inside `cone_angle` around the normal at `speed`,
   - Inherit: the source point's `v` attribute.
3. **Force** adds `(gravity + wind) * dt` and scales the velocity by
   `1 - drag * dt`, for the particles its group filter accepts.
4. The solver integrates: `position += velocity * dt`.
5. **Collision** tests each accepted particle against the collision geometry.
   Kill removes it; Slide pushes it to the surface, reflects the inward part
   with `bounce` and damps the tangential part with `friction`.
6. **Age** adds `dt` to the age, then removes every accepted particle with
   `age >= life`.
7. **Group** sets the group of every accepted particle to `to`.
8. **Wrangle** runs a VEX snippet over every accepted particle. The particle
   stream is exposed as point geometry: `@P`, `@v`, `@N`, `@Cd`, `@age`,
   `@life`, `@group`, `@mass` and `@radius` can be read and written. Edits go
   back to the accepted particles; a compile or runtime error leaves the
   particles unchanged and is shown in the POP pane.
9. **VOP** compiles its node network to VEX and runs that snippet through the
   same particle path as the Wrangle. Edits go back to the accepted particles;
   a graph error, VEX error or runtime error leaves the particles unchanged and
   is shown in the POP pane with the same `Wrangle:` prefix as the Wrangle.

Every node except Birth and Emit Velocity has a **group filter** (All, Group 0,
Group 1). Birth can put particles in Group 0, Group 1, or alternate by id.
That is how one chain treats two groups differently.

## Saving and resuming

The whole stream of a frame is one JSON file, `pop.0001.pop`, `pop.0002.pop`,
... under the Cache path. `Write` saves the empty state and then every frame.
`Resume` loads the newest file at or before the requested frame and steps from
there.

The proof is a test and a scenario file:

- `pop::tests::a_resumed_cook_matches_a_fresh_one_bit_for_bit`
- `tests/pop/resume.json`: 40 frames, resume from the saved frame 20.

Both cook frames 1 to 40 in one run and frames 21 to 40 from the state of
frame 20 in a second run, and compare the serialised states. They are equal
byte for byte: every particle's id, position, velocity, age, life, group,
mass, radius, colour, normal, source velocity and emitted flag. The second run
reports `resumed_from = Some(20)` and `stepped = 20`.

## Result to SOP

The node returns one point per particle. The attributes are:

- `age`, `life`, `id`, `group`, `mass`, `radius` (floats),
- `v` (velocity) and `N` (birth normal) (vectors),
- `Cd` (colour), `pscale` (radius),
- `pop_frame`, `pop_particles`, `pop_resumed` in the detail.

So a POP result is ordinary SOP geometry: it renders, it goes through a File
Cache per frame, and every point knows its id and age.

## The VOP network in the chain

The VOP node is a small node graph stored as JSON in the `VOP graph` text
parameter of the POP Network node, so it saves and loads with the scene. Its
nodes are in `src/pop_vop.rs`:

| Node | Inputs | Output | Values |
| --- | --- | --- | --- |
| P, v, N, Cd | none | vector | reads `@P`, `@v`, `@N`, `@Cd` |
| age, life, mass | none | float | reads `@age`, `@life`, `@mass` |
| Math | a, b (float or vector) | float or vector | Add, Subtract, Multiply, Divide |
| Noise | p (vector, optional; `@P` when open) | float | Frequency, Amplitude, Offset X, Y, Z |
| Mix | a, b (vector), t (float) | vector | none |
| Ramp | t (float) | vector (colour) | Stop 0-3, Colour 0-3 |
| Output P, Output v, Output N, Output Cd | value (vector) | writes back | none |

Noise is VEX `noise()` at `p * frequency + offset`, times amplitude, in 0 to 1.
Math works on floats and vectors; a disconnected input is 0. Mix is
`lerp(a, b, clamp(t, 0, 1))`. Ramp interpolates the four stops and colours.
Every link is typed (float or vector), and a wire that does not fit or would
make a loop is refused. Each node becomes one local VEX variable and each
output node becomes `@P = ...`, `@v = ...`, `@N = ...` or `@Cd = ...`.

The default graph is P into Noise into Ramp into Output Cd, so turning the VOP
node on changes the particle colours at once. The tests build a second graph:
P into Noise, Math adds the noise to P, Mix blends that sum with the input P
by the same noise, and P is written back; a Ramp also writes Cd.

## The pane

The **POP Network** pane (`Pane::PopNetwork`), beside the DOP Network tab in
the lower dock:

- play, pause and step, which drive the normal timeline,
- the frame number and the selected network's title and cache,
- the particle count and a table of id, group, age, life, speed and position,
- each POP node in chain order with only the parameters it owns, using the
  same parameter widgets as the Parameters pane,
- for the VOP node, the graph editor: the node list with wires, the selected
  node's input menus and values, a delete button, an add node menu for all
  fifteen node types, and the write-back outputs.

## Tests

Fifteen unit tests in `src/pop.rs`, three in `src/pop_vop.rs` and one scenario
runner in `src/pop_scenarios.rs` cover birth rate, emit modes, gravity and
wind, kill and slide collision, age, both group features, the resume, the
bridge, a damaged state file, the Wrangle, and the VOP network. The VOP tests
check that a network moves particles the expected way, matches the same VEX
through the Wrangle, reports the same error text, and saves and reloads with
the scene. The runner reads every `tests/pop/*.json` file, so adding a case is
adding a file.

## Measured numbers

Release build, this laptop, `--pop-bench`, three runs. The source is a 64 x 64
surface (4096 points), birth is 240 particles per second with a 3 second life:

| Case | Time |
| --- | --- |
| 600 particles, 60 frames, no collision | 0.20-0.25 ms total (0.003-0.004 ms per frame) |
| 600 particles, 60 frames, sliding on a box | 0.81-0.97 ms total |
| 60 state files of 600 particles | 178-202 ms, 4.84 MB, 0.081 MB per file |

The stream is small because birth limits it: the chain itself is cheap, and the
state files dominate the cost when Write is on. A larger cook grows with the
particle count, not with the source size.

## What the POP network still cannot do

- Eight POP nodes only. There are no streams, events, instances, sprites,
  curve or volume rendering, no split, no drag, no turbulence and no pop
  replicate.
- The POP Wrangle and POP VOP run VEX over particles; there is no Python POP
  node. Source and collision volumes are carried on the POP state and exposed
  to particle VEX as read-only float bindings (`@density`) and through
  `volumesample("density", @P)`; POP snippets cannot write back into a volume. The VOP network has fifteen node types only, no subnetwork and no
  Constant node.
- Particles do not collide with each other, and they do not collide with the
  DOP objects.
- No per-particle groups beyond one index 0 or 1, and no named group set.
- Birth is a rate only: no impulse births, no per-point `birthprobability`, no
  accumulated emission from a moving source.
- Life variance is uniform, not a distribution choice.
- No trail, no `up`, no orientation, and no per-particle scale over life
  except the ones listed above.
- The cache is JSON, not Houdini's binary format.

## POP library nodes

The POP Network node now carries a real POP library. Each node is a `PopNode`
variant in `src/pop.rs`, owns a parameter block in the POP Network node (so it
saves and loads with the scene), appears in the POP pane **Add node** menu
(`pop::LIBRARY`) and runs in the per-frame chain. Group filters are All,
Group 0 and Group 1.

| Node | Parameters and behaviour |
| --- | --- |
| **POP Source** | On/off, rate, impulse, life, life variance, seed, group filter. Emits particles from the source surface, launches them along the normal with impulse, varies life with seed, groups them and writes their velocity. |
| **POP Force** | On/off, gravity, wind, drag, group filter, plus wind noise amplitude/scale/seed (time-varying wind), vortex strength/axis/center, drag. Replaces the old plain gravity+wind Force with the full set. |
| **POP Attractor** | On/off, strength, falloff, kill radius, group filter. Pulls particles toward the origin with `strength / (1 + falloff * distance^2)` and removes particles inside the kill radius. |
| **POP Collision** | On/off, mode (Kill, Slide), bounce, friction, group filter, ground plane on/off and height, Stick on hit. Tests collider geometry in slot 1 and the ground plane; Slide keeps particles, and Stick on hit zeroes velocity, stops further motion and writes `stuck = 1`. |
| **POP Replicate** | On/off, count, offset, jitter, group filter. Copies each particle up to count copies spaced by offset with seeded jitter, once per particle (`replicated` attribute). |
| **POP Color** | On/off, colour, mode (Set, Add, Multiply), group filter. Writes `Cd`. |
| **POP Sprite** | On/off, size, alpha, group filter. Sets billboard size (`pscale` and `radius`), writes `alpha` and `sprite = 1`. |
| **POP Kill** | On/off, mode (Group, Life, Expression), group filter, VEX expression. Group removes accepted particles; Life removes particles past their life; Expression runs VEX over the particle geometry and removes accepted particles whose `@kill` is 1. |

Result attributes also include `stuck`, `alpha`, `sprite` and `replicated`.
The per-frame chain order is Source, Birth, Emit Velocity, Force, Attractor,
Replicate, integrate, Collision, Age, Kill, Color, Sprite, Group, Wrangle,
VOP. Unit tests in `src/pop.rs` cover one effect per new node (point counts,
positions, velocity, `stuck`, colours, `pscale`/`alpha`, replication and kill),
and `tests/pop_library.rs` cooks new library nodes through the real binary.
Shots are in `docs/shots/pop-library/`.
