# The FEM network

A FEM network in Houdini is a finite element simulation: a solid body split into
tetrahedra, a chain of solver nodes that act on it in order, and state that can
be saved and resumed. Stream now has that as one SOP node with two inputs, in
`src/fem.rs`. It sits beside the DOP network (`docs/DOP.md`) and the POP network
(`docs/POP.md`) and uses the same state-file idea.

## The node

**FEM Network**, `NodeKind::FemNetwork`, two inputs:

- input 0: the surface to simulate. It must be closed; a surface with no
  triangles fills the whole grid, which is what a box wants.
- input 1: static colliders. Every point is a sphere with `radius` or `pscale`,
  or a box when it carries an `extent` vector. The same collider code as the DOP
  and POP networks.

Parameters, in sheet order:

| Group | Parameters |
| --- | --- |
| Network | Name, FPS |
| Tetrahedralize | on/off, Resolution, Fill (Surface or Box), Box size, Mass |
| Pin | on/off, Pin group, Pin radius |
| Gravity | on/off, Gravity force |
| Elastic | on/off, Stiffness, Damping |
| Integrate | on/off, Max substeps |
| Collide | on/off, Floor, Restitution, Friction |
| Cache | Cache path, Resume, Write, Frame |

## The tetrahedral body

```rust
pub struct TetBody {
    pub id: u32,
    pub name: String,
    pub rest: Vec<Vec3>,
    pub positions: Vec<Vec3>,
    pub velocities: Vec<Vec3>,
    pub masses: Vec<f32>,
    pub tets: Vec<[u32; 4]>,
    pub pinned: Vec<bool>,
    pub surface: Geometry,
    pub embed_tet: Vec<u32>,
    pub embed_weights: Vec<[f32; 4]>,
    pub min_edge: f32,
    pub volume: f32,
    pub mass: f32,
}

pub struct FemState {
    pub frame: i32,
    pub next_id: u32,
    pub substeps: u32,
    pub bodies: Vec<TetBody>,
}
```

The physics state is the rest pose, the current pose, the velocities, the lumped
masses and the tetrahedra. The display surface and its embedding travel with the
body, so a resume needs nothing from the input.

## Making the tetrahedra

`fem::tetrahedralize(surface, resolution)` fills the bounds of the surface with
a grid of `resolution` cells per axis:

1. A cell is filled when its centre is inside the surface, found by casting a
   ray along +X and counting crossings, or when it holds a surface point, so the
   surface always stays inside the mesh.
2. A filled cell becomes six tetrahedra around its 0-7 diagonal, the
   Freudenthal split, so neighbouring cells share faces exactly.
3. Mass lumps onto the nodes: each tetrahedron gives a quarter of its volume,
   times the density, to each corner.
4. Every surface point is embedded in the tetrahedron that holds it: the tet
   index and four barycentric weights. A point outside every tetrahedron takes
   the tetrahedron it is nearest to, with its weights clamped.

The grid approximation is the main limit of the mesher: a curved surface gets a
shell of about one cell, so raise the resolution to tighten it. The shortest
rest edge and the total volume are measured at build time and travel with the
body.

## The chain

The chain runs in this order every frame, and each step runs once per substep:

1. **Tetrahedralize** builds the body where the state starts: the tet mesh, the
   masses, and the pins.
2. **Pin** finds the nodes within `Pin radius` of a point in the point group
   named by `Pin group`. When the radius reaches no node, the nearest node to
   each group point is pinned instead. A pinned node is held at its rest
   position with zero velocity after every substep.
3. **Gravity** adds `gravity * dt` to every node velocity.
4. **Elastic** adds the internal force of linear (small strain) elasticity and
   damps the velocities. With `mu = Stiffness` and `lambda = 2 * mu`:
   - the deformation gradient `F` of each tetrahedron,
   - the strain `(F + Fᵀ) / 2 - I`,
   - the stress `2 mu strain + lambda tr(strain) I`,
   - the node force `-volume * stress * gradient`.
5. **Integrate** moves the nodes: `position += velocity * dt`.
6. **Collide** keeps the nodes above the floor and outside the colliders, with
   restitution on the inward part and friction on the tangential part.

## The stable time step

An explicit solve is only stable below about `h / c`, where `h` is the shortest
rest edge and `c = sqrt((lambda + 2 mu) / rho)` is the wave speed of the
material. The network measures `h` and the density once per body and divides the
frame into substeps of at most half that step:

```text
substeps = ceil(frame_dt / (0.5 * h / c)),  clamped to Max substeps
```

So a stiffer body, or a finer mesh, takes more substeps. It never silently
explodes: measured on a one unit box at resolution 6 and 24 fps, the default
stiffness of 100 takes 10 substeps per frame and 1000 takes 32.

## Saving and resuming

The whole state of a frame is one JSON file, `fem.0001.fem`, `fem.0002.fem`,
... under the Cache path. `Write` saves the starting state and then every
frame. `Resume` loads the newest file at or before the requested frame and steps
from there.

The proof is a test and a scenario file:

- `fem::tests::a_resumed_cook_matches_a_fresh_one_bit_for_bit`
- `tests/fem/resume_20.json`: 40 frames, resume from the saved frame 20.

Both cook frames 1 to 40 in one run and frames 21 to 40 from the state of frame
20 in a second run, and compare the serialised states. They are equal byte for
byte: every node's rest position, position, velocity and mass, every
tetrahedron, every pin, the display surface and the embedding that ties it to
the tetrahedra. The second run reports `resumed_from = Some(20)` and
`stepped = 20`.

## Result to SOP

The node returns the deformed display surface: the same points and triangles as
the input, moved by the embedding. The attributes are:

- `fem_id`, `fem_pin`, `fem_speed` (floats),
- `v` (velocity, a vector),
- `N` (one normal per vertex, recomputed from the deformed triangles),
- `Cd` and `pscale`, and any attribute the input surface carried,
- `fem_frame`, `fem_bodies`, `fem_tets`, `fem_nodes`, `fem_pinned`,
  `fem_substeps` and `fem_resumed` in the detail.

So a FEM result is ordinary SOP geometry: it renders, it goes through a File
Cache per frame, and every vertex knows its body and whether it is pinned.

## The pane

The **FEM Network** pane (`Pane::FemNetwork`), beside the DOP and POP Network
tabs in the lower dock:

- play, pause and step, which drive the normal timeline,
- the frame number and the selected network's title and cache,
- the tet, node, pinned node and substep counts,
- a table of id, body name, tet count, pin count, speed, largest displacement
  and lowest point,
- each FEM node in chain order with only the parameters it owns, using the same
  parameter widgets as the Parameters pane.

## Tests

Twelve unit tests in `src/fem.rs` and one scenario runner in
`src/fem_scenarios.rs` cover the tet mesh of a box and of a sphere, the
embedding, the masses, a soft body that falls and settles on the floor, a pinned
body that stays put, the resume, the substep count of a stiffer body, a very
stiff body that stays finite, a box collider, the bridge, the cache files and a
missing point group. The runner reads every `tests/fem/*.json` file, so adding a
case is adding a file.

| File | Proves |
| --- | --- |
| `box_build.json` | a box fills with tetrahedra, weights and masses |
| `sphere_build.json` | a sphere fills inside its skin |
| `settle_floor.json` | a soft body falls, stops on the floor and comes to rest |
| `pin_group.json` | a point group holds its nodes at rest |
| `resume_20.json` | frames 21-40 from the saved frame 20 match a fresh 1-40 |
| `bridge_attrs.json` | one normal per vertex and the FEM attributes |
| `stiff_compare.json` | a stiffer body sags less and takes more substeps |
| `collider_box.json` | no node rests inside a box collider |

## Measured numbers

Release build, this laptop (Intel i5-1135G7), `--fem-bench`, three runs. The
network is a one unit box as a surface, resolution 6, mass 1, stiffness 100 at
24 fps:

| Case | Result |
| --- | --- |
| Tet build, box 1x1x1 | 343 nodes, 1296 tets, 96 surface points, 0.63-0.66 ms |
| Tet build, sphere radius 0.5 | 299 nodes, 936 tets, 153 surface points, 0.76-0.81 ms |
| 60 frames, dropped from 1.5 units above the floor | 33.1-34.9 ms, 0.55-0.58 ms per frame, 10 substeps per frame |
| Settling | comes to rest after 39 frames, 1.62 s at 24 fps, in all three runs |
| Substeps per frame | 10 at stiffness 100, 32 at stiffness 1000 |
| State files | 61 files, 4.41 MB, 213-234 ms, 0.072 MB per file |

The build cost is about a millisecond for a thousand tetrahedra, so the tet
mesh is cheap next to the solve. The solve is the cheap part too: 1296
tetrahedra at ten substeps cost about half a millisecond per frame. The state
files dominate when Write is on, because the whole body, its display surface and
its embedding are in every file.

The clock on this laptop varies, so a rerun of the same command can move the
times by a few tens of percent; the settle frame and the substep count do not
move at all.

## What the FEM network still cannot do

- No attach, fuse, target or self-collision. There is one constraint, the pin
  group, and bodies do not touch each other.
- The tet mesh follows an axis aligned grid, so a curved surface gets a shell of
  about one cell and its volume is a little over the true volume. There is no
  boundary conforming mesher, no tet refinement and no tet decimation.
- Linear elasticity only: no St. Venant-Kirchhoff, no corotational update, no
  neo-Hookean or plastic material, and no per-tet stiffness.
- No fracture, no tearing, no cloth or membrane elements, no rod elements.
- Collision is node against a floor and against sphere and box points. There is
  no triangle or SDF collider, no friction model beyond a velocity scale, and no
  collision against the DOP objects or the POP particles.
- One body per cook: several input pieces become one surface, not several
  bodies.
- The cache is JSON, not Houdini's binary format, and a body of a few thousand
  tetrahedra makes a large file per frame.
