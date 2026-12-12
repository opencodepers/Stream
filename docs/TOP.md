# The TOP network

A TOP network in Houdini schedules work: nodes make *work items*, dependencies
between items say what must run first, and a queue runs them. Stream now has
that as one SOP node, in `src/top.rs`, with its own work item model in Rust.

The node follows the same shape as the DOP, POP, FEM, VOP, CHOP, LOP, COP and
MAT networks: one node, its settings, a graph, and a pane.

## The node

**TOP Network**, `NodeKind::TopNetwork`, one input:

- input 0: geometry to pass through. A TOP network schedules work, not geometry,
  so the input goes straight out unchanged.

Parameters, in sheet order:

| Parameter | Meaning |
| --- | --- |
| Name | The network name |
| TOP graph | The graph itself, as JSON |
| Cache directory | The folder every item writes its files into |

## The work item

The centre of the model is the work item, not the node. One item is one unit of
work:

```text
WorkItem
  id            u32          unique in the cook
  frame         u32          the first frame
  frame_end     u32          the last frame; equal to frame for one frame
  partition     u32          which partition it belongs to (a wedge value)
  index         u32          its place inside that partition
  inputs        Vec<u32>     the ids of the items it depends on
  attributes    BTreeMap<String, Attr>   text, float or int values
  state         Waiting, Running, Done, Failed, Cached or Skipped
  files         Vec<String>  the files it writes, or for a source item the files it names
  exit          Option<i32>  the exit code of its command
  log           String       what the command printed, or why it failed
  node          String       the node that made it
  task          None, Command, Render or SopCook
```

Every item starts with an `os` attribute (the node name, for `$OS`) and a
`frame` attribute, so a filter or a sort can read them.

## The node set

Twelve nodes ship, and each one does real work:

| Node | Inputs | What it does |
| --- | --- | --- |
| File Pattern | - | One item per frame of a range, with `file` = the pattern substituted: `$F`, `$F2`, `$F3`, `$F4` and `$OS` |
| Range | - | One item per frame of a range, with no files |
| Wedge | items | One branch per value of a variable: for each value and each input item, one item with the variable set and the partition set to the value's index |
| Split | items | Each input item becomes `count` items, each with a `split` attribute |
| Wait for All | a, b | Every item of `b` gains a dependency on every item of `a` |
| Merge | a, b, c, d | The items of every input, in slot order |
| Partition By Attribute | items | One item per distinct value of an attribute, depending on the whole group |
| Filter By Expression | items | Drops items whose attributes fail `@name op value` terms joined by `&&` |
| Sort | items | Orders the items by an attribute, ascending or descending |
| Command | items | Runs one shell command per item with `$F` and `@attribute` substituted, and reads its exit code |
| ROP Fetch | items | Renders a small scene with the material renderer, or cooks a Stream SOP, into a file per item |
| Subnet | items | Cooks an inner graph and takes its items |

`$F` and its zero-padded forms, `$OS` for the node name, and `@name` for any
attribute work in a pattern, a command and an output name:

```text
out_$F4.txt        out_0007.txt
amount_@amount.txt amount_2.txt
$OS_$F3.exr        files_007.exr
```

Not there: a VEX or Python code node, a partitioner that makes one item per
attribute *value* from a list of lists, a feedback loop, a frame-range crease,
a PDG attribute *dictionary* type beyond text, float and int, and any node that
talks to a farm.

## Order, states and failures

A cook makes every item first, then orders them by dependency, then runs them
one at a time. The order is a topological sort over the items: an item always
runs after every item it depends on, and ties go by id, so the same list always
sorts the same way. The recorded order is kept in `Cook.order`.

The queue runs an item like this:

1. If any input is `Failed` or `Skipped`, the item becomes `Skipped` with the
   log "not run: an input did not finish". It does not run and is not `Done`.
2. If the item has no task, it is `Done`. A node that only makes or filters
   items did its work when it made them.
3. If every output file exists and is newer than every file of every input, the
   item is `Cached` and nothing runs.
4. Otherwise the task runs. A command that exits non-zero, or does not write its
   declared output file, makes the item `Failed` with the exit code and the log.

An item id that depends on itself is a loop and the cook refuses it.

## The cache on disk

Every item that writes files gets its own folder, `<cache>/<node>_<id>/`, and
its files live inside it. The cache test is the file system itself: an item's
outputs must exist and must be newer than every input file it depends on. So a
second cook of the same graph runs nothing, and touching one input re-runs
exactly the items that read it.

## In the app and on the command line

- **TOP Network** (`NodeKind::TopNetwork`) holds the graph.
- **TOP Network pane** lists the work items with their state, frame, partition
  and index, shows counts of waiting, running, done, failed, cached and skipped
  at the top, and shows the selected item's attributes, inputs, exit code, log
  and files. It also lists the nodes, edits the selected node's name, text and
  values, and cooks on demand: **Cook** runs the items, **Plan** only makes and
  orders them.
- `--top-cook <graph.json>` cooks a graph, runs every item, prints the counts,
  the order and every item, and writes the files under `cache/top`.
- `--top-bench` times a ten node graph that makes 1,000 output items, and a
  dependency sort over the same items, three runs each.

## Tests and numbers

Eighteen unit tests in `src/top.rs`. The numbers they prove:

| Test | Proves |
| --- | --- |
| `a_chain_of_five_items_runs_in_the_chain_order` | five items created last to first run as 1, 2, 3, 4, 5 |
| `a_diamond_runs_both_middles_after_the_start_and_before_the_end` | the start runs first, the end last, and both middles in between |
| `the_recorded_order_respects_every_dependency` | every one of 60 cooked items runs after all of its inputs |
| `a_loop_in_the_items_is_refused` | mutual dependencies are an error |
| `ten_items_write_ten_real_files` | ten items run ten commands that write `out_0001.txt` to `out_0010.txt`, each file holding its frame |
| `a_second_cook_runs_nothing_and_makes_the_same_items` | ten commands the first time, zero the second, ten cached, and the same id, frame and file list |
| `touching_one_input_runs_exactly_that_item` | after one input file is rewritten, one item re-runs and nine are cached |
| `a_failing_item_blocks_everything_downstream` | a command that exits 3 makes its own item failed and the item after it skipped, while frames four and five finish |
| `a_merge_of_three_branches_writes_thirty_files` | thirty items, thirty files, thirty different names |
| `a_wedge_writes_one_file_per_value` | three wedge values give three files named after the value |
| `a_filter_drops_exactly_the_items_it_should` | `@frame >= 6 && @frame <= 8` keeps frames 6, 7 and 8 and nothing else |
| `a_partition_makes_one_item_per_attribute_value` | two seeds give two items, each depending on six frames |
| `a_rop_fetch_writes_a_real_render_and_a_real_cook` | two rendered PNGs that start with the PNG signature, and two SOP cooks |
| `a_subnet_cooks_its_inner_graph` | a subnet returns the items of the graph inside it |
| `file_pattern_substitutes_every_frame_form` | `$F`, `$F2`, `$F3`, `$F4`, `$OS` and `@name` |

## Speed

Release build, one thread, this machine, `--top-bench`:

| Run | Items | Time |
| --- | --- | --- |
| Cook, ten nodes | 1,000 output, 2,150 in the list | 32.0, 32.6, 32.7 ms |
| Dependency sort | 2,150 | 9.3, 9.3, 9.7 ms |

The cook number is a plan with no work run. A real command costs a process: the
demo graph `assets/demos/top_example.json` runs 20 commands in 5.8 s, because
each `cmd /C` start on Windows costs about a quarter of a second.

## What TOPs cannot do

- No farm: no workers, no scheduler across machines, no HQueue, no Deadline, no
  Tractor, no Python scheduler.
- No parallel work: one item at a time, on one thread, in one process. There is
  no process pool and no priority, retry or item limit.
- No PDG Python API and no Python-defined node or scheduler.
- No Houdini Engine, no HDA work items and no PDG path map or data layer.
- No render gallery and no thumbnails: a ROP Fetch writes a PNG, nothing shows
  it in a grid.
- No feedback loops, no dependency graph view, no work item state on disk: the
  cache holds files only, so a fresh process recooks the list and finds it
  cached, but it cannot resume a partially run cook.
- No attribute types beyond text, float and int, and no expression language
  beyond `@name op value` joined by `&&`.
