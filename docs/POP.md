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
| Wrangle | on/off, VEXpression, group filter |
| Cache | Cache path, Resume, Write, Frame |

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

## The pane

The **POP Network** pane (`Pane::PopNetwork`), beside the DOP Network tab in
the lower dock:

- play, pause and step, which drive the normal timeline,
- the frame number and the selected network's title and cache,
- the particle count and a table of id, group, age, life, speed and position,
- each POP node in chain order with only the parameters it owns, using the
  same parameter widgets as the Parameters pane.

## Tests

Twelve unit tests in `src/pop.rs` and one scenario runner in
`src/pop_scenarios.rs` cover birth rate, emit modes, gravity and wind, kill and
slide collision, age, both group features, the resume, the bridge and a
damaged state file. The runner reads every `tests/pop/*.json` file, so adding a
case is adding a file.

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

- Seven POP nodes only. There are no streams, events, instances, sprites,
  curve or volume rendering, no split, no drag, no turbulence and no pop
  replicate.
- The POP Wrangle runs VEX over particles; there is no VOP network in POPs and
  no Python POP node.
- Particles do not collide with each other, and they do not collide with the
  DOP objects.
- No per-particle groups beyond one index 0 or 1, and no named group set.
- Birth is a rate only: no impulse births, no per-point `birthprobability`, no
  accumulated emission from a moving source.
- Life variance is uniform, not a distribution choice.
- No trail, no `up`, no orientation, and no per-particle scale over life
  except the ones listed above.
- The cache is JSON, not Houdini's binary format.
