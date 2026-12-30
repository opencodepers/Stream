# Loops, blocks and data flow (v0.10.0)

## For-Each

`ForEach` runs its child network once per piece or iteration and returns the
merged result, the last result or a feedback chain. Its parameters are:

- **Iterate**: Points, Primitives, Connected Pieces, Iterations or Feedback.
- **Group**: optional mask for the piece modes.
- **Merge Results**: on merges every iteration; off keeps the last one.
- **Iterations** and **Start**: count and first iteration number for
  Iterations and Feedback modes.
- **Piece Attribute**: name of the per-piece attribute written on each copy
  (`piece` by default).

Every iteration's geometry carries `iteration`, `iteration_count` and the piece
attribute. The child network receives the piece on its Subnet Input node; a
child node can read `@iteration` (as the `loops` docs scene does) to change
each copy.

## Block Begin and Block End

Inside a Subnet, a `BlockBegin` ... `BlockEnd` pair turns the subnet into a
loop:

- **Block Begin**: Type (For-Each, Feedback, Compile Block), Iterate (Points,
  Primitives, Connected Pieces, Iterations), Iterations, Start, Group, Piece
  Attribute, **Metadata** prefix and **Enable**. A disabled Block Begin makes
  the subnet a plain pass-through.
- **Block End**: Gather (Merge Results, Feedback Loop, Keep Last) and
  **Metadata**, which overrides the prefix for results leaving the block.

An empty metadata prefix writes `iteration` and `iteration_count`; a prefix
such as `outer` writes `outer_iteration` and `outer_iteration_count`, so
nested subnets keep each level's counters apart. A Compile Block evaluates the
child order once and reuses it for every iteration, and marks its result with
`compiled = 1`.

Proof: `graph::flow_tests::foreach_modes_metadata_piece_attribute_and_missing_input`,
`blocks_in_a_subnet_run_for_each_feedback_and_compile_with_metadata`,
`nested_blocks_keep_each_levels_metadata_apart`, `loops::tests`.

## Determinism, progress and cancel

Loops are deterministic: the same graph, frame and seed give the same result.
In the app, `Graph::incremental_loops` runs at most `loop_budget` (8)
iterations per cook and resumes on the next frame. The status bar shows
`<title> · done/total` while the loop is pending with a **Cancel** button; a
cancelled loop shows `<title> cancelled`. The workspace repaints while a loop
is pending. The docs scene `loops` (`--ui-shot loops`, `?pane=loops`) shows a
For-Each over three iterations with its child network.

Proof: `graph::flow_tests::incremental_loops_report_progress_resume_and_cancel`,
`loops::tests::incremental_loop_pauses_and_resumes_until_done`,
`feedback_chains_the_previous_result_and_cancel_stops_early`.

## Data flow nodes

| Node | Behaviour | Missing input / error state |
| --- | --- | --- |
| **Switch** | Picks input 1..N by Index, or by Expression that may use `$F`, `$T` and spares (rounded to the nearest input). | Reports `Switch: input N is not connected.` and returns empty geometry. A bad expression reports the parse error and keeps the stored index. |
| **Blend** | Mixes input A and input B point by point with Mix (0..1), per-point weight from **Attribute** read on input B, and optional normal interpolation. Positions, colours and matching attributes blend. | Reports both point counts when they differ (`Blend: inputs need the same point count (A has N, B has M).`); reports a missing input by name. |
| **Merge** | Joins any number of inputs and keeps attributes and groups. | Reports a message asking to connect at least one input when empty. |
| **Null** | Pass-through with a name and a display flag for reference workflows. | Reports when no input is connected. |
| **File** | Reads geometry from a file path on disk; the browser build reports that disk files are unavailable instead of pretending to read one. | Clear `File: ...` message for a missing path, a missing file or the browser build. |
| **Time Shift** | Cooks its input at another frame: Offset mode adds Offset to the current frame; Set Frame picks Frame, clamped to Start..End when Clamp is on. | Reports a missing input. |
| **Cache** | Memory storage keeps cooked frames per (node, frame) and survives scrubbing; Disk storage writes and reads `<dir>/sim.NNNN.sim` frames in `stream_cache` (desktop). Mode Read and Write, Write Only or Read Only; Retime and Frame choose the cache key (`frame + Retime`, or Frame when non-zero). Edits clear the memory cache; disk files stay. | Read Only on a missing frame reports `not in the memory cache` (or the missing disk frame) and returns empty geometry. The browser reports `Cache: disk storage is not available in the browser; use Memory.` |
| **Object Merge** | **Objects** takes titles, `*` wildcards, `/obj/...` paths and `sub/node` paths inside subnets; Use Input merges the first input; Transform keeps the source transform (As Is) or applies Offset. | Reports a missing object, a missing nested path, a self reference or a cycle. With nothing named and no input it reports `name an object or connect an input`. |

Proof: `graph::flow_tests::time_shift_cooks_upstream_at_another_frame_and_clamps`,
`cache_keeps_memory_frames_and_read_only_misses_report`,
`object_merge_references_titles_wildcards_nested_paths_and_reports_errors`,
`switch_expression_selects_by_frame_and_reports_missing_inputs`,
`merge_null_file_and_blend_report_missing_inputs_clearly`, and
`sop_flow::tests` for Blend. The docs scene `data-flow` (`--ui-shot data-flow`,
`?pane=data-flow`) wires Grid and tile -> Transform -> Null -> Blend -> Time Shift
-> Cache -> Switch -> Null.
