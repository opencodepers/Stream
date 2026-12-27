# Local render farm and Queue pane

Stream can queue render jobs on a small local render farm. One desktop process
runs the **farm server**, any number of `stream worker` processes claim chunks
from it over TCP, render them with the headless CPU renderer, and report the
output files back. The **Queue pane** shows the queue, submits the current
scene and sends job actions.

The server, worker and HTTP client are desktop-only. The browser build has a
local, in-browser queue for the same job/chunk/priority/dependency model: the
Queue pane can submit and pause/resume/cancel/retry jobs there, but it does not
run the TCP server or render chunks. Workers run in the desktop build.

## Quick start

```sh
# Terminal 1: start the server (default bind 127.0.0.1, default port 8765)
stream farm serve --port 8765

# Terminals 2 and 3: join workers
stream worker --server 127.0.0.1:8765 --name render-01
stream worker --server 127.0.0.1:8765 --name render-02

# Submit the open scene's saved JSON, then watch the queue
stream farm submit scene.json --name hero --frames 1-10 --chunk-size 2 \
  --priority 5 --output renders/hero.$F4.png \
  --width 640 --height 360 --samples 4 --server 127.0.0.1:8765
stream farm list --server 127.0.0.1:8765
stream farm status 1 --server 127.0.0.1:8765
```

`stream farm serve` prints `farm server listening on <address>` and flushes
stdout, so scripts can start it with `--port 0` and read the OS-chosen port.
The default server address for every client command is `127.0.0.1:8765`.

## Jobs, chunks and states

A job request embeds the whole scene JSON as text (`scene`). Workers write it
to a temporary scene file, render the chunk's frames with `headless::render_scene`
and delete the temporary file, so workers do not need a shared scene file.

| Field | Meaning |
| --- | --- |
| `scene` | Scene JSON text (required; empty is rejected) |
| `name` | Job name; defaults to `job` |
| `start`, `end`, `step` | Frame range inclusive, default `1`, `1`, `1`; `--frames A-B[:step]` sets all three |
| `chunk_size` | Frames per chunk, default `1`, clamped to at least `1` |
| `priority` | Higher runs first, default `0` |
| `depends_on` | Job ids that must be `done` first, default empty |
| `output` | Output pattern, default `renders/farm.$F4.png`; `$F4`, `$F` and `####` expand per frame |
| `format` | `png`, `exr` or `jpg`, default `png`; when `output` ends in `.exr` or `.jpg`/`.jpeg` and no format is given, the extension wins |
| `width`, `height` | Resolution, clamped to `16..=4096`, default `640x360` |
| `samples` | Samples per pixel, clamped to `1..=64`, default `2` |
| `bounces` | Path-trace bounces, clamped to `1..=16`, default `3` |
| `path_trace` | Use the path tracer instead of the direct renderer |
| `exr_half`, `aovs`, `aov_layers` | EXR precision and AOV settings, same as `stream render` |
| `overwrite` | Overwrite existing frames; default skips frames that already exist |

Frames are split into contiguous chunks of at most `chunk_size` frames. A
chunk is `pending`, `running`, `done`, `failed` or `cancelled`, and keeps its
worker name, attempt count, output files and error text.

A job's state is computed from its chunks and flags:

- `done`: every chunk is done.
- `cancelled`: the job was cancelled (pending chunks become cancelled; a
  running chunk may still report).
- `paused`: Pause stops new chunks from starting; running chunks finish.
- `failed`: any chunk failed. The job stops claiming new chunks until Retry.
- `blocked`: a `depends_on` job is not done yet.
- `running`: a chunk is running.
- `queued`: runnable, no chunk running yet.

Claiming picks the highest-priority runnable job, then the earliest submitted
job, then its first pending chunk. A worker claims one chunk at a time.

- **Pause / Resume:** clear or set the job's paused flag. Pausing a done or
  cancelled job returns an error.
- **Cancel:** sets the cancelled flag and cancels its pending chunks. A
  cancelled job cannot resume; Retry reopens it.
- **Retry:** clears pause and cancel, reopens failed and cancelled chunks as
  pending (clearing their worker, error and files), and keeps done chunks. The
  next attempt increments the chunk's attempt count.
- **Complete / Fail:** accepted only from the worker that owns the running
  chunk. A failure stores the error text and clears the chunk's files.

The queue is in memory on the server, so restarting the server loses all jobs
and workers.

## Queue pane

Open **Queue** from the pane menu or the dock's add-tab menu. It has:

- **Toolbar:** server address, **Refresh**, **Auto** polling every 0.75 s and
  a summary of jobs, running, done, failed and workers.
- **Submit Current Scene:** output pattern, start/end/step, chunk size,
  priority, dependency ids, width/height, samples and **Submit Scene**. It
  serializes the open graph to scene JSON and submits it under the scene file
  stem.
- **Jobs table:** id, state badge, priority, done/total chunks, name,
  dependencies and resolution/samples/format. Click a row to select it.
- **Selected job:** Pause, Resume, Cancel and Retry buttons, the frame range,
  chunk size, priority, output pattern, dependencies, and a chunk table with
  frame range, state, worker, attempts, output files or error text.
- **Workers:** each registered worker with its current job/chunk or idle
  state and its done/failed chunk counts.

On desktop the pane talks to the HTTP server. If no server answers it shows
the connection error and keeps the last snapshot. In the browser build the
same form and buttons edit the in-browser local queue and the message line
says the server and workers run in the desktop build.

## HTTP JSON API

The server speaks HTTP/1.1 with one JSON document per request over TCP. It
answers `OPTIONS` with `204` and sets permissive CORS headers. Errors return
`400` (bad JSON or rejected action), `404` (unknown job or endpoint) or `405`
(method) with `{"error": "..."}`.

| Method and path | Body | Result |
| --- | --- | --- |
| `GET /health` | - | `{"ok": true, "jobs": N, "workers": M}` |
| `GET /queue` | - | Full snapshot: `jobs`, `chunks` and `workers` |
| `GET /jobs/{id}` | - | Job detail: `job` and its `chunks` |
| `POST /jobs` | `JobRequest` | New job detail |
| `POST /jobs/{id}/pause` | - | Updated job detail |
| `POST /jobs/{id}/resume` | - | Updated job detail |
| `POST /jobs/{id}/cancel` | - | Updated job detail |
| `POST /jobs/{id}/retry` | - | Updated job detail |
| `POST /worker/claim` | `{"worker": "name"}` | `{"chunk": {...} \| null, "job": {...} \| null}` |
| `POST /chunks/{job}/{index}/complete` | `{"worker": "name", "files": [...]}` | Updated job detail |
| `POST /chunks/{job}/{index}/fail` | `{"worker": "name", "error": "..."}` | Updated job detail |

## CLI and MCP

`stream farm` subcommands:

- `serve [--port N] [--bind ADDR]`
- `submit <scene.json> [--name NAME] [--frames A-B[:step]] [--start N] [--end N]
  [--step N] [--chunk-size N] [--priority N] [--depends ID,ID]
  [--output PATTERN] [--format png|exr|jpg] [--width N] [--height N]
  [--samples N] [--bounces N] [--path-trace] [--overwrite] [--exr-half|--float]
  [--aov LIST] [--aov-files|--aov-layers] [--server HOST:PORT]`
- `list [--json]`
- `status <id> [--json]`
- `pause|resume|cancel|retry <id>`

`stream worker` options: `--server HOST:PORT`, `--name NAME`, `--once`
(one chunk), `--max-chunks N`, `--poll-ms MS` (default 80, minimum 10) and
`--idle-exit-ms MS` (exit with an idle message after this long with nothing
to claim; 0 waits forever). Without `--name` a worker uses `worker-<pid>`.
Workers print a line for each claimed, completed and failed chunk. A render
failure reports the chunk as failed and the worker keeps polling; a transport
error ends the worker with a non-zero exit.

MCP adds `stream_farm_submit` (takes a scene file path and the job fields),
`stream_farm_list`, `stream_farm_status`, `stream_farm_pause`,
`stream_farm_resume`, `stream_farm_cancel` and `stream_farm_retry`. All take
an optional `server`.

## Limits

- Output paths are interpreted by the worker process relative to its working
  directory unless absolute. Separate machines need a shared output folder
  or absolute paths; the same applies to external scene assets such as texture
  and environment map paths.
- There is no authentication or TLS; bind to loopback or a trusted network.
- There are no heartbeats, chunk leases, timeouts or automatic reclaim. If a
  worker dies while a chunk is running, the chunk stays running until the
  server restarts (the queue is in memory); there is no requeue command yet.
- Retrying a failed job can fail again on the same chunk; failures do not
  retry automatically.
- One worker renders one chunk at a time, and each job's chunks render frames
  with the CPU headless renderer. This is not HQueue, Deadline or Tractor and
  has no PDG TOP integration.
