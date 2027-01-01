# Rigging, KineFX and APEX

Stream has a KineFX-style rigging toolset on the SOP graph and an APEX graph
that poses rigs. A **Skeleton** node builds a joint hierarchy from points, a
**Capture** node binds a mesh to it with skin weights, a **Rig Pose** node
poses the skeleton with FK, IK or a stored animation clip, and a **Point
Deform** node skins the captured mesh from the posed skeleton. An **APEX Rig**
node evaluates a small node graph, drawn and edited on the APEX Graph canvas,
to drive the same skeleton.

Each skeleton is one ordered joint hierarchy with at most 64 joints. Every
joint has a name, a parent index, a rest position and a rest rotation in
Euler XYZ degrees. Posing gives each joint a local rotation and translation
delta; the world transform of a joint is its parent's world transform times
its own local translation and rotation, so rotating a joint swings every joint
below it.

Source: `src/rigging.rs` (skeleton, capture, FK/IK, point deform, clips),
`src/apex.rs` (APEX graph, evaluation, save and load), `src/graph.rs`
(`ApexState` and `ApexClip` scene storage and clip sampling), `src/panes.rs`
(the APEX Graph pane). Docs scenes: `rigging-pose` and `rigging-apex`
(`--ui-shot rigging-pose`, browser `?pane=rigging-pose`; the bare APEX canvas
shot is `--ui-shot apex`).

## Nodes

| Node | Input 1 | Input 2 | Input 3 | Output |
| --- | --- | --- | --- | --- |
| Skeleton | optional points | none | none | Skeleton geometry: joint points, bone meshes, handle shapes |
| Capture | mesh to skin | skeleton geometry | none | The mesh with skin weights and rest positions stored on its points |
| Rig Pose | skeleton geometry | none | none | Posed skeleton geometry with FK and IK handles |
| Point Deform | captured mesh | posed skeleton | optional rest skeleton | The skinned mesh with new normals |
| APEX Rig | skeleton geometry | none | none | Skeleton geometry posed by the APEX graph outputs |

Skeletons are carried between nodes in the `skeleton` detail attribute as
JSON. Every node that reads a skeleton also accepts plain skeleton geometry
with `name`, `parent` and `rot` point attributes, so a skeleton built by hand
or loaded from a file works too. Skeleton, Capture, Rig Pose and Point Deform
report failures through `rigging::last_error()` and the `rigging_error` string
detail attribute; APEX Rig also sets the cook error and the APEX pane report.

## How the rig works

**Skeleton.** With input points the Skeleton node makes one joint per point
and uses the point's `name` and `rot` attributes when they exist. The Parent
choice says how the hierarchy is built:

- **Chain**: point `i` is a child of point `i - 1`.
- **Parent attribute**: each point's integer `parent` attribute names an
  earlier point; a negative value makes a root, and a missing or later index
  becomes a root and is counted in the cook error.
- **Nearest earlier**: each point becomes a child of the closest point before
  it in the list.

Without input points the node builds a straight chain of `Joints` joints
along +Y from `Root`, one `Spacing` apart. The output carries the joint points
(radius `Joint radius`, a cyan-blue colour, `name`, `parent`, `rest` and
`bone_length` point attributes), one tapered four-sided bone mesh from each
joint to each child and a short bone stub on a leaf joint, and the `skeleton`
detail JSON plus `skeleton_joints`, `skeleton_roots` and `skeleton_mode`
detail floats.

**Capture.** Each point receives a weight for every bone segment (a joint to
each of its children; a leaf joint uses a short tail away from its parent,
half the parent bone length and at least 0.3; a root with no children uses
0.5 along +Y). With Method **Distance** the weight is

```text
w = 1 / (distance + 0.05) ^ Falloff
```

Clamped to zero when `Reach` is above zero and the point is farther away.
Method **Nearest bone** gives the nearest joint a weight of 1.0. The strongest
`Max influences` weights are kept, sorted by weight then joint index, and
normalised to sum to 1. A point that reaches no joint inside Reach still
follows its nearest joint, so no captured point is left behind. A non-empty
Group limits capture to the named point group; other points keep empty
weight lists. A missing or empty skeleton input reports an error and returns
the mesh unchanged.

**Rig Pose: FK.** `FK rotate` adds an Euler XYZ rotation in degrees to
`FK joint` and `FK translate` adds an offset in metres before that rotation;
children follow because their world matrices multiply the parent's.

**Rig Pose: IK.** With `IK` on, `IK joint` is the end effector and the chain
is walked up through parents for `IK chain` joints (the end joint is counted,
so 1 cannot rotate a parent). Each sweep of cyclic coordinate descent rotates
each chain joint, from the parent of the end joint up to the top of the chain,
so the end joint moves toward `IK target`; the solve stops early when the end
joint is within `IK tolerance` or after `IK iterations` sweeps. Chains of
three or more joints finish with an analytic two-bone polish (law of cosines
in the plane of the current bend) that lands a reachable target exactly. An
unreachable target leaves the chain pointing at it and `rig_ik_reached` reads
0. `IK weight` blends the chain rotations from the FK pose (0) to the solved
pose (1). With `Show handles` on, a cyan octahedron marks the FK joint and a
red octahedron marks the IK target in the output geometry.

**Point Deform.** The bind skeleton is the one Capture stored in the captured
mesh's `capture_skeleton` detail attribute, or the skeleton on input 3 when
`Rest skeleton` is **Input 3**. Each point is skinned with linear blend
skinning:

```text
p' = sum_i w_i * (posed_world_i * inverse(rest_world_i) * p)
```

`Blend` mixes the input position (0) with the skinned position (1) and a
non-empty Group leaves other points untouched. Normals are recomputed after
the deform. The rest and posed skeletons must have the same joint count.

**Clips.** Animation clips live in the scene (`Graph::apex.clips`), are
published before a cook like CHOP channels, and are saved, loaded and
fingerprinted with the scene. A clip is a name, a set of joint tracks with
rotation and translation keys, a frame range, a frame rate and a loop flag.
Keys are linear in time; between two keys rotation and translation are
interpolated linearly, outside the first and last key they hold, and a looped
clip wraps the frame into its range (for example frame 25 of a 1 to 24 clip
samples frame 1). A Rig Pose node plays a clip by name from its `Clip`
parameter at the node's `Frame` and adds the sampled keys to its FK and IK
pose. An unknown clip name is an error and returns the rest pose with the
error attribute. See [Animation clips](#animation-clips).

## Parameters: Skeleton

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Joints | 4 | 1 .. 64 | Joints of the default chain when the input has no points |
| Spacing | 0.8 | 0.05 .. 10 | Distance between joints of the default chain |
| Parent | Chain | Chain, Parent attribute, Nearest earlier | How input points become a hierarchy |
| Root | 0, 0, 0 | world position | First joint of the default chain |
| Name prefix | joint | text | Prefix for joint names when input points carry no name; names are prefix plus the one-based number |
| Joint radius | 0.07 | 0.005 .. 1 | Radius of joint points and the thickness of bones and handles |

## Parameters: Capture

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Method | Distance | Distance, Nearest bone | Inverse-distance weights from all bones, or the single nearest joint |
| Max influences | 4 | 1 .. 8 | Strongest joints kept per point before normalising |
| Falloff | 2.0 | 0.1 .. 16 | Exponent on 1 / (distance + 0.05); higher binds points more tightly |
| Reach | 0.0 | 0 .. 20 | Maximum bone distance for an influence; 0 is no limit |
| Group | empty | point group name | Limit capture to this point group; empty is every point |

## Parameters: Rig Pose

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Frame | 24 | 1 .. 10000 | Frame used to sample the clip |
| Clip | empty | clip name | Scene clip to play at Frame; empty is no clip |
| FK joint | 1 | 0 .. 63 | Joint the FK controls act on; clamped to the skeleton's joint count |
| FK rotate | 0, 0, 0 | degrees | Euler XYZ rotation added to the FK joint |
| FK translate | 0, 0, 0 | metres | Offset added to the FK joint |
| IK | off | on / off | Enable the IK solve |
| IK joint | 3 | 0 .. 63 | End effector joint; clamped to the skeleton |
| IK target | 1.0, 1.5, 0.0 | world position | Point the end effector should reach |
| IK chain | 3 | 1 .. 64 | Joints from the end effector upward that may rotate, end joint counted |
| IK iterations | 24 | 1 .. 128 | Maximum cyclic coordinate descent sweeps |
| IK tolerance | 0.001 | 0.0001 .. 1.0 | Distance at which the end joint counts as reached |
| IK weight | 1.0 | 0 .. 1 | Blend from the FK pose (0) to the solved IK pose (1) |
| Show handles | on | on / off | Draw the cyan FK handle and the red IK target handle |
| Manual Time | off | on / off | Hold `Frame` instead of following the playbar |

## Parameters: Point Deform

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Group | empty | point group name | Only skin points in this group; empty is every point |
| Blend | 1.0 | 0 .. 1 | Blend from the input position (0) to the skinned position (1) |
| Rest skeleton | From capture | From capture, Input 3 | Bind pose from the capture attributes or from the skeleton on input 3 |

## Parameters: APEX Rig

| Parameter | Default | Range | Meaning |
| --- | --- | --- | --- |
| Frame | 24 | 1 .. 10000 | Frame the graph evaluates at (seconds = frame / 24) |
| Graph | empty | APEX graph JSON | The graph saved by the APEX pane; empty is an empty pose |
| Manual Time | off | on / off | Hold `Frame` instead of following the playbar |

## Output attributes

Skeleton geometry (Skeleton, Rig Pose and APEX Rig):

- `name` (string, point): joint name, empty on bone and handle vertices.
- `parent` (int, point): parent joint index, -1 for roots and non-joint vertices.
- `bone_length` (float, point): length to the first child, 0 on non-joint vertices.
- `rest` (vector, point): rest position of the joint.
- `skeleton` (string, detail): the hierarchy as JSON, read by every rig node.
- `skeleton_joints`, `skeleton_roots` (float, detail) and `skeleton_mode`
  (Skeleton only): joint count, root count and the Parent choice used.

Rig Pose adds `rig_joints`, `rig_fk_joint`, `rig_ik_iterations`,
`rig_ik_rotations`, `rig_ik_error`, `rig_ik_reached` (1 or 0), `rig_ik_weight`
and `rig_frame` detail floats, `rig_clip` (the clip name played, empty when
none) and `rig_pose` (the local pose deltas as JSON) detail strings.

Capture output geometry:

- `capture_joint` (int, point): index of the strongest joint, -1 when not captured.
- `capture_weight` (float, point): weight of the strongest joint.
- `capture_joints` (float array, point): influenced joint indices, strongest first.
- `capture_weights` (float array, point): matching weights that sum to 1.
- `rest` (vector, point): the bind position of the point.
- `capture_skeleton` (string, detail): the bind skeleton as JSON.
- `capture_points`, `capture_influenced`, `capture_bones`,
  `capture_max_influences` (float, detail).

Point Deform adds `deform_points`, `deform_moved` (points that moved) and
`deform_max_move` (largest distance moved) detail floats, and `deform_bones`.

APEX Rig adds `apex_nodes`, `apex_steps`, `apex_outputs`, `apex_frame` and
`rig_joints` detail floats plus `rig_pose` detail JSON.

## Animation clips

Clips are stored with the scene, not in a node: `Graph::apex.clips` is saved
in the `apex` block of the scene JSON and travels with the file. The scene
format keeps older files readable: `fps`, `start`, `end` and `looped` on a
clip and `translation` on a key all default to zero or false, a missing `apex`
block loads as an empty state, and a scene with no clips loads with none.

One clip in JSON:

```json
{
  "name": "sway",
  "fps": 24.0,
  "start": 1.0,
  "end": 48.0,
  "looped": true,
  "tracks": [
    {
      "joint": 0,
      "keys": [
        { "frame": 1.0, "rotation": [0.0, 0.0, 0.0], "translation": [0.0, 0.0, 0.0] },
        { "frame": 24.0, "rotation": [0.0, 0.0, 8.0], "translation": [0.0, 0.0, 0.0] }
      ]
    }
  ]
}
```

- `joint` is the joint index, `frame` the scene frame. Rotations are Euler XYZ
  degrees and translations are metres; both are local deltas added to the
  joint's rest pose.
- A clip with `start` and `end` at zero takes its range from the lowest and
  highest key frame. An `fps` of zero means 24.
- A frame outside the range holds the first or last key. With `looped` on,
  the frame wraps into the range with a positive remainder.

Clips are authored by key text in the CLI, the MCP tools and the APEX pane.
Key text is a list of `joint:frame:rx:ry:rz` entries separated by `;` or new
lines; optional extra values add a translation: `joint:frame:rx:ry:rz:tx:ty:tz`.
For example:

```text
0:1:0,0,0; 0:24:0,0,8; 0:48:0,0,0; 1:1:0,0,0; 1:24:0,0,-12
```

Bad keys (wrong number of values, non-numeric or non-finite numbers, empty
text, an empty clip name) are refused with a message naming the key.

The **Scene clips** section of the APEX Graph pane lists the scene clips. It
has New clip and Delete clip buttons; Name, FPS, Start, End and Loop fields
for the selected clip; Joint, Frame, Rotate X/Y/Z and Move X/Y/Z fields; Set
key and Delete key buttons; the clip's key frame and keyed-joint summary; and
the key lines of the clip. Set key replaces a key within 0.001 frames of the
same frame or adds a new one, keeping keys sorted. Edits write straight back
into the scene's clip list.

## APEX graph and canvas

An APEX graph is a small data-flow graph. Every wire carries a vector
(`Vec3`) and every node either makes a vector, combines vectors or writes one
as a joint rotation. The graph is JSON stored in the APEX Rig node's `Graph`
parameter, so it saves and loads with the scene:

```json
{
  "nodes": [
    { "id": 1, "kind": "Wave", "name": "", "pos": [0.0, 0.0],
      "inputs": [], "values": [26.0, 0.35, 0.0, 2.0] },
    { "id": 2, "kind": "Output", "name": "", "pos": [336.0, 28.0],
      "inputs": [1], "values": [0.0] }
  ]
}
```

`id` is unique in the graph, `kind` is one of the node kinds below, `pos` is
the canvas position in graph units, `inputs` has one entry per input port (a
node id or `null`) and `values` holds the node's own numbers. A node `name`
is optional and only labels the card.

| Kind | Inputs | Values | Result |
| --- | --- | --- | --- |
| Joint | 0 | Joint | The rest rotation (Euler XYZ degrees) of that joint |
| Wave | 0 | Amplitude, Frequency (Hz), Phase (degrees), Axis | `Amplitude * sin(2 pi Frequency t + Phase)` on the X (0), Y (1) or Z (2) axis, with `t = frame / 24` seconds |
| Constant | 0 | X, Y, Z | The vector `(X, Y, Z)` |
| Add | 2 | none | Input 1 plus input 2 |
| Multiply | 2 | none | Input 1 times input 2, component by component |
| Scale | 1 | X, Y, Z | Input times `(X, Y, Z)` |
| Rotate | 1 | X, Y, Z | Input rotated by Euler XYZ degrees |
| IK | 1 | Joint, End joint | Local Euler delta (degrees) that aims `Joint`'s rest direction at the input target vector. `End joint` names the joint that defines the direction; at -1 or out of range the first child is used |
| Output | 1 | Joint | Writes the input as that joint's local rotation delta and passes it on |

Evaluation is lazy and memoised per node. Every node is evaluated, so an
unreachable bad joint or missing wire is still reported. A wire that makes a
loop is refused when it is made, a cycle in saved JSON is reported, an unknown
kind, a missing input, a missing wire target, a duplicate id or a joint index
outside the skeleton all fail with a message that names the node. Evaluation
stops after 4096 node steps. Outputs on the same joint run in node order and
the last one wins.

The **APEX Graph** pane (`Pane::ApexRig`, tab name "APEX Graph", pane shot
name `apex`) draws the selected APEX Rig node's graph, or the first APEX Rig
node when another node is selected. The pane has two parts:

- **Canvas**: cards for each node with its kind, name, number and a short
  value summary; coloured input and output ports; wires behind the cards.
  Drag empty canvas to pan, drag a node to move it, drag from an output port
  onto a node (or click the output port and then click the target) to connect
  it. Clicking an input port with no wire pending disconnects it. Clicking a
  card selects it. The canvas fits the graph in the pane (zoom 0.3 to 1.05)
  and keeps the pan once the canvas is dragged.
- **Side column**: the selected node's kind, name and value fields (Axis is a
  menu, joint indices are integers), Delete node; an Add node menu with all
  nine kinds and an Add button; Demo graph (and Reset to demo graph when the
  graph does not parse); a File field with Save and Load; and the Scene clips
  editor described above. The toolbar reads `evaluated · N nodes · N steps ·
  N outputs`, or shows the graph parse error.

Save and Load write and read the graph JSON in the File field (default
`stream_rig.apex.json`) through a temporary file and a rename, and report
bad paths or bad JSON in the pane. Every other edit writes straight back
into the node's Graph parameter.

## CLI

`stream rig` poses a straight joint chain with FK, IK and an optional clip
and prints one line:

```text
stream rig --joints 4 --spacing 0.8 --root 0,0,0 --frame 1 \
  --fk-joint 1 --rotate 0,0,20 --translate 0,0,0 \
  --ik on --ik-joint 3 --target 1.0,1.5,0.0 --chain 3 \
  --iterations 24 --tolerance 0.001 --weight 1.0 \
  --clip-name swing --clip-keys "1:1:0,0,0; 1:13:0,0,60" \
  --clip-start 1 --clip-end 13 --clip-fps 24 --clip-loop off
```

```text
rig joints 4 frame 1 clip - fk_joint 1 ik_iterations 12 ik_rotations 24 ik_error 0.00000 ik_reached on tip 1.000,1.500,0.000
rig joints 4 frame 13 clip swing fk_joint 1 ik_iterations 0 ik_rotations 0 ik_error 0.00000 ik_reached on tip -1.386,1.600,0.000
```

Points can be left out to keep the defaults. `--clip-keys` without
`--clip-name` is refused, and bad numbers or flags return an error naming the
flag.

`stream apex` evaluates an APEX graph against a joint chain and prints the
written rotations:

```text
stream apex --joints 5 --spacing 0.8 --frame 24 --graph rig.apex.json
stream apex --joints 5 --graph-text '{"nodes":[...]}'
```

```text
apex nodes 2 steps 2 outputs 1 frame 24 rotations [0:0.000,0.000,11.756]
```

Give either `--graph FILE` or `--graph-text JSON`; with neither the command
says so.

## MCP

Three MCP tools expose the same controls with snake_case properties:

- `stream_rig_pose`: `joints`, `spacing`, `frame`, `fk_joint`, `rotate`
  ("x,y,z"), `translate`, `ik`, `ik_joint`, `target`, `chain`, `iterations`,
  `tolerance`, `weight`, plus the clip fields `clip_name`, `clip_keys`,
  `clip_start`, `clip_end`, `clip_fps`, `clip_looped`. Returns the same line
  as `stream rig`.
- `stream_rig_clip`: `name`, `keys`, `start`, `end`, `fps`, `looped`,
  `frames` (comma separated, default `1,13,25`) and `joint` (default the
  first keyed joint). Returns the clip summary and one line per frame with the
  sampled rotation and translation.
- `stream_apex_eval`: `graph` (JSON text, or a path to a `.apex.json` file),
  `joints`, `spacing`, `frame`. Returns the same line as `stream apex`.

Errors are returned as tool errors with the message the CLI would print.

## Browser and desktop

Both builds compile the same Rust modules, so Skeleton, Capture, Rig Pose,
Point Deform, APEX Rig, clips and the APEX Graph canvas work on desktop and in
the browser. The one difference is the File Save and Load buttons of the APEX
pane and `stream apex --graph FILE`: they use the file system, so on the
browser build they report that saving or loading a file needs the desktop
build; the graph still saves and loads with the scene and the CLI is not part
of the browser build. `stream rig`, `stream apex` and the MCP tools are
desktop and command-line entry points. The browser build has no `std::fs`
calls in `src/rigging.rs` or `src/apex.rs`.

## Worked examples

The docs scene `rigging-pose` is the in-app example:

- A 6 by 6 subdivided box (`body`, coloured blue) is captured to a five-joint
  chain (`skeleton`) with four influences and falloff 2.4 (`capture`).
- `rig_pose` plays the `sway` clip (root joint from 0 to 8 degrees on Z and
  back over 48 frames, looped at 24 fps), rotates FK joint 1 by 22 degrees on
  Z and runs IK on joint 4 toward `0.45, 0.35, 0.0` with a three-joint chain
  and 32 iterations.
- `point_deform` skins the box from the posed skeleton; `rig_view` shifts the
  posed skeleton and its handles beside the box and `result` merges both, so
  the Scene View shows the bent body, the bones, the cyan FK handle and the
  pink-red IK handle together. Rig Pose is selected, so its controls are in
  the Parameters pane.

Open it with `--ui-shot rigging-pose` or `?pane=rigging-pose`. From the CLI
the same pose is the `stream rig` command above.

The docs scene `rigging-apex` builds the same chain and capture, drives the
skeleton with an APEX Rig node holding `apex::demo_graph()` (nine nodes: two
waves, a constant bias, an add, an IK node and three outputs, six wires),
skins the box with Point Deform, stores a `walk` clip (24 frames, looped, 3
joints keyed) and opens the APEX Graph pane as the main pane beside the
Parameters. Open it with `--ui-shot rigging-apex`, `?pane=rigging-apex` or
`--ui-shot apex` for the bare canvas pane.

![Rigging pose: the skinned box bends with the posed skeleton and its FK and IK handles](shots/rigging-pose/rigging-pose-dark-1440x900.png)

![APEX Graph: the nine-node rig graph on the canvas with the scene clip editor](shots/rigging-apex/rigging-apex-dark-1440x900.png)

## Tests

Unit tests in `src/rigging.rs` (12) cover:

- the default chain, joints, parents, bones and the hierarchy JSON round trip;
- a skeleton built from points with a chain, a `parent` attribute and a
  missing parent attribute reported as an error with a chain fallback;
- capture weights normalised, bounded, deterministic, with max influences,
  reach, nearest bone, group masking, a missing skeleton and a bad group;
- FK rotation swinging the children around their parent joint;
- IK reaching a reachable target and reporting an unreachable one;
- Rig Pose FK and IK geometry and readbacks;
- an unknown clip name reported as an error with the rest pose returned;
- Point Deform skinning the captured points and recomputing normals;
- clip key text, linear sampling, holding outside keys, looping, range from
  keys, set and remove key, and bad key text;
- a published clip played by Rig Pose frame by frame.

Unit tests in `src/apex.rs` (7) cover the demo graph on a skeleton, parse and
round trip, kind defaults, loop and self-wire refusal, missing inputs, cycles
and bad joints, every node kind's value, the APEX Rig node output and
readbacks, and desktop save and load with bad paths.

`src/graph.rs` has `scene_clips_save_load_and_play_frame_by_frame_through_
rig_pose`: a scene with a Skeleton, a Rig Pose playing a `swing` clip and the
clip stored in `Graph::apex.clips` gives a different tip at frames 1 and 13,
survives a scene JSON round trip with the same clip and the same frame-13
result, and an older scene with `clips` removed loads with no clips.

`src/app.rs` has `rigging_docs_scenes_pose_a_captured_mesh_and_run_an_apex_graph`: both docs scenes evaluate with finite points, the Rig Pose scene
deforms at least 20 points, the `sway` clip moves the root joint between
frames 1, 13 and 24, the APEX scene reports 9 nodes and 3 outputs, all three
output joints rotate, Point Deform moves the box, the `walk` clip is stored
and the APEX pane shot name resolves. `rigging_docs_scene_renders_in_the_headless_renderer` renders the pose scene with the CPU
renderer and checks the picture is not one flat colour and that the blue
skinned body is in it.

## Limitations

- A skeleton has at most 64 joints. Skinning is linear blend skinning, so a
  twisted joint can lose volume; there is no dual quaternion skinning.
- Capture weights come from distance to bone segments. There is no bone heat
  diffusion, voxel binding, weight painting, smoothing brush or weight
  normalisation node; weights are edited only by changing the Capture
  parameters and re-capturing.
- IK is cyclic coordinate descent with a two-bone analytic polish on the last
  three joints. There are no pole targets, joint limits, angle constraints or
  twist bones, and a single-joint chain cannot rotate toward its target.
- Clips are linearly interpolated keys with hold outside the range and an
  optional loop. There are no tangents or eased interpolation in clips, no
  clip layers, blending or retiming, and clip keys are edited in the APEX
  pane or by key text, not on the timeline.
- The clip list is one scene-wide list shared by every rig; two clips cannot
  have different meanings for the same name, and deleting a clip does not
  change a Rig Pose node that still names it (the next cook reports the
  missing clip).
- APEX nodes are vector (three float) only. There are no strings, arrays,
  matrices, conditions, loops, subgraphs, state machines, physics or solver
  nodes, and no compiled graph cache. The IK node aims one joint at a target
  in its rest frame; it is not a full IK solver like the Rig Pose node.
- The APEX canvas saves and loads files on desktop only. The pane has no
  undo history of its own; graph edits write the node parameter directly and
  rely on the scene's normal saving. The graph JSON is edited on the canvas or
  in the parameter text, with no schema diagnostics beyond the parse and
  evaluation errors.
- There is no retargeting, no motion matching, no motion blur on clips, no
  mirroring or pose library, no facial rig, no blend shapes, and no USD
  skeleton or animation export. `stream rig` and `stream apex` pose a
  straight chain from flags, not a scene file.
