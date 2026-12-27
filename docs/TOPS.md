# TOPs and the local scheduler

A TOP (Task Operator) network is a PDG-style work-item graph. It drives real
work in Stream: building SOP geometry and writing OBJ files, rendering SOP
nodes to PNG with the CPU renderer, scanning files on disk, wedging parameters
and grouping items into partitions.

Open one from the TOP Network SOP node's `TOP graph`, or add a TOP Network with
the Tab menu and open its **TOP Network** pane. The graph is saved in scene
JSON inside the node's `TOP graph` parameter.

## Nodes

| Node | What it does |
| --- | --- |
| **Range** | Makes one item per value in `values` (start, end, step); each item gets a frame. |
| **File Pattern** | Makes one item per matching path from a glob or file list, with `file` and `filename` attributes. |
| **File** (`FileOnDisk`) | Scans a real directory or wildcard pattern and makes one work item per file on disk, with `file`, `filename` and `index` attributes and increasing frames. |
| **Geometry** | A work item per input item that builds a SOP node (`pattern`, for example `Box` or `Torus`), writes a real OBJ file (`attribute`, a file pattern), and carries `file`, `filename` and `soppath` attributes. A `wedge` attribute on the input changes the built size. |
| **Render** | A work item per input item that builds a SOP node (`pattern`) and renders it to a real PNG file with the CPU renderer at `values` = width, height. It carries `file`, `filename` and `soppath` attributes; a `wedge` attribute changes the shape. |
| **Wedge** | Makes one item per value per upstream item, sets `variable` to the value, and copies every upstream attribute so downstream nodes read them. |
| **Merge** | Collects every upstream item into one branch. |
| **Partition By Attribute** | Groups upstream items by an attribute (default `partition`), makes one item per group, copies the first item's attributes and records the group members. |
| **Wait for All** | Adds a dependency on every upstream item before downstream work starts. |
| **Split** | Copies upstream items, one branch per output. |
| **Filter By Expression** | Keeps items whose attribute satisfies a simple expression. |
| **Sort** | Orders items by an attribute. |
| **Command** | Runs a real shell command per item with attribute substitution, an exit code and files. |
| **ROP Fetch** | Runs a SOP or material render per item. |
| **Subnet** | Runs an inner TOP graph. |

Path, command and output patterns substitute `$F`, `$F2`, `$F3`, `$F4`,
`$OS` and `@name` for any item attribute. Attribute names can contain
underscores; use a delimiter that is not an identifier character after a
name (for example `@wedge-@filename.obj`).

## Work items and attributes

Every work item has an id, state, frame, partition, index, input ids, file
list, optional exit code and a dictionary of typed attributes (text, float and
int). The built-in metadata names are `os`, `frame`, `partition` and `index`.
TOP nodes add their own:

- **File** adds `file` (the full path) and `filename`.
- **Wedge** adds its `variable` (default `wedge`) as a float attribute.
- **Geometry** and **Render** add `soppath`, and set `file` to the output file
  made for that item (the file is also listed in the item's files).
- Downstream nodes read attributes from their upstream items; Wedge,
  Partition and Merge copy them along.

## Local scheduler and cache

`top::Options::run` cooks the graph with a worker count (`--workers`, the
pane's **Workers** field, or MCP `workers`). Dependency-ready items are split
into chunks and run on worker threads with `std::thread::scope`; the reported
state of every item is one of `waiting`, `cooking`, `done`, `failed` or
`cached` (plus `skipped` for filtered-out items and planned work).

Every graph has a cache folder (`Cache directory` or `--cache`). Each real
work item stores a cook key in `<cache>/<node>_<id>/cook.key`. The key hashes
the node kind, SOP path, command/pattern, output path, frame, wedge and
attributes; an item is **cached** when the key matches, its recorded output
files still exist and are not older than their inputs. Missing keys, changed
node parameters, changed attributes or deleted outputs run the item again.
The scheduler writes `<cache>/top.log` (or `--log <file>`): a header with the
graph and worker count, then `cooking item ...`, `done item ...`,
`cached item ...` and failure lines.

## TOPs pane

The **TOP Network** pane shows:

- the graph summary (work items, output items, nodes, cook time, cache);
- **Workers** (1-16), **Cook** and **Plan** buttons, and the log path;
- counts for every item state (waiting, cooking, done, failed, cached,
  skipped) and every output item's node, state, frame, partition, index and
  attributes, with the selected item's inputs, exit code, log and files below;
- the selected node's type, Name, SOP/pattern, output file, value list and
  input wires.

## CLI

```
stream top cook scene.json [--net <name>] [--workers <n>] [--cache <dir>] [--log <file>]
stream top plan scene.json [--net <name>] [--cache <dir>]
```

`--net` picks the TOP Network by node title or Name parameter (the first one
when omitted). `cook` runs work and prints the item table with
`TOP cook ...`, `TOP states: ...`, `TOP log: ...` and one `TOP item` line per
item. `plan` reports the states without running work or creating the cache.
`--cache` overrides the node's Cache directory; `--log` overrides
`<cache>/top.log`.

## MCP

- `stream_top_cook` (`net`, `workers`, `cache`, `log`, `frame`) cooks headless
  and returns the same item table with states.
- `stream_top_plan` (`net`, `cache`, `frame`) plans without running work.

Open a scene first with `stream_open`; the tools act on the open scene.

## Limits

- Local scheduler only: no HQueue, Deadline, Tractor or Python scheduler.
- No PDG Python API (`pdg` module) and no Python custom work items.
- No feedback loops, priorities, retries or distributed workers.
- One cache folder per graph; Geometry and Render write single files, not
  sequences. Render uses Stream's CPU renderer.
