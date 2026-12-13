<img src="assets/stream-icon.png" width="64" height="64" alt="Stream logo">

# Stream

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust edition 2024](https://img.shields.io/badge/rust-edition%202024-orange.svg)](#build-from-source)
[![Platforms: Windows, Linux, macOS](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey.svg)](#install-and-run)

Stream is a desktop application for building geometry in a node network. It is one Rust process with an immediate-mode egui interface, a wgpu viewport, and a playbar. It is not Houdini, but its networks, nodes and parameters are named the same way, so a Houdini user can find their way around.

Stream has ten networks today: SOP, DOP, POP, FEM, VOP, CHOP, LOP, COP, MAT and TOP. Each network is a node graph that cooks a different kind of data; the SOP graph is the one that makes geometry.

## Networks

### SOP (Surface Operators)

Builds geometry. Generators (box, sphere, grid, torus, tube, cone, circle, line, font, platonic) feed modifiers (transform, mountain, noise, twist, bend, taper, color, normal, subdivide, smooth, mirror) and combiners (merge, copy to points, boolean, fuse, peak, carve). Geometry is points, primitives and attributes, exported as OBJ or saved as JSON.

Cannot do: volumes, polygon soup repair, or instancing beyond copy-to-points.

![SOP network: a box bent by a Rig SOP with the Color output selected](docs/shots/sop.png)

### DOP (Dynamic Operators)

A rigid-body and particle simulation network. Objects fall under gravity, collide with colliders, and settle. Microsolvers run in order. State can be resumed from a cached frame.

Cannot do: soft bodies, fluids, cloth, or a real solver farm.

![DOP network: one rigid body under gravity, mass 1.00, speed 0.41](docs/shots/dop.png)

### POP (Particle Operators)

A particle system. Birth, emit velocity, forces (gravity, wind, drag) and collision run as a chain in order. Particles carry age, life, group and position.

Cannot do: POP groups driven by VEX, or POP networks inside DOPs as full solvers.

![POP network: one particle, birth rate 24, emit speed 2.00, gravity -9.80](docs/shots/pop.png)

### FEM (Finite Elements)

Tetrahedralizes a mesh, then applies pin, gravity, elastic and integrate solvers over substeps. Reports tets, nodes, pinned count and displacement.

Cannot do: fracture, plasticity, or tet mesh import from an external mesher.

![FEM network: 384 tets, 125 nodes, 0 pinned, 7 substeps](docs/shots/fem.png)

### VOP (VEX Operators)

A visual dataflow network that compiles to VEX. Built-in nodes cover math, noise, ramps, attribute reads and writes. The compiled kernel runs over points, primitives or vertices.

Cannot do: arbitrary VEX snippets beyond the node set, or VEX in every context.

![VOP network: a compiled kernel with an attribute write](docs/shots/vop.png)

### CHOP (Channel Operators)

Builds channels (wave, noise, audio, LFO, math, filter, lag, resample) and exports them to a CSV or WAV file. Channels can be read by expressions in other networks.

Cannot do: CHOPs that drive SOP geometry directly, or MIDI input.

![CHOP network: a wave feeding a filter, exported to CSV](docs/shots/chop.png)

### LOP (Lighting Operators)

A USD stage description. Primitives, lights, cameras, materials and variants are authored and flattened to a USDA file. A small prim list and property editor sit beside the graph.

Cannot do: binary USD, variants beyond simple ones, or a full Solaris-style context.

![LOP network: a stage with a camera, light and mesh](docs/shots/lop.png)

### COP (Compositing Operators)

An image network. Generators, filters, transforms, blends and colour corrections cook into an RGBA image, read and written as PNG.

Cannot do: GPU COPs, deep images, or time-dependent compositing beyond frames.

![COP network: a generated image through a filter](docs/shots/cop.png)

### MAT (Material Operators)

Compiles a material description (principled BSDF, texture, emission, alpha) to a shader record the viewport and the renderer consume.

Cannot do: node-based shader graphs beyond the fixed slots, or OSL.

![MAT network: a principled material with a texture](docs/shots/mat.png)

### TOP (Task Operators)

A small task graph. Each node makes work items that cook in order, with caching and dependency tracking. Outputs are written to disk.

Cannot do: PDG Python, a farm, or scheduler integration.

![TOP network: a wedge writing one file per value](docs/shots/top.png)

## What it does today

- 308 parity audit rows, 133 Done and 175 Missing.
- 341 tests passing.
- 20 panes.
- 383 shelf tools.
- One cook of the whole graph: 0.08-0.11 ms (CHOP bench).
- COP image cook: about 405-561 ms for a 4K image.
- DOP: 4 rigid objects, 120 frames: 0.07-0.14 ms total.
- LOP: a 10 node graph and a flatten of 100 prims.
- Every shot in `docs/shots/` is 1440x900 and under 500 KB.

## What it cannot do yet

No farm, no PDG Python, no OBJ context, no APEX, no binary USD, no Python or HOM, no GPU COP, no Houdini Engine, no plugin SDK. The viewport shot is the CPU view, not the GPU view. Materials are fixed-slot, not full shader graphs. FEM does not fracture.

## Install and run

Build from source with Rust edition 2024:

```sh
cargo build --release
```

Run the GUI:

```sh
./target/release/stream
```

Open a scene file:

```sh
./target/release/stream scene.json
```

Take a still of a scene:

```sh
./target/release/stream --shot scene.json --frame 24 --out shot.png --size 1440x900
```

Other flags that exist: `--ui-shot <name> <png>`, `--lop-bench`.

## Drive it from a script

Stream has no window in these modes. They all use the same cook and export code as the GUI.

Cook the display node and print point and primitive counts:

```sh
stream cook scene.json --frame 24
```

Export as OBJ or USDA:

```sh
stream export scene.json --frame 24 --obj out.obj
stream export scene.json --frame 24 --usda out.usda
```

Set a parameter (add `--save` to write the file back):

```sh
stream parm scene.json --node "Box" --set size=2.0
stream parm scene.json --node "Box" --set size=2.0 --save
```

Describe a scene:

```sh
stream info scene.json
```

Render a still:

```sh
stream shot scene.json --frame 24 --out shot.png --size 1440x900
```

### MCP

Run `stream --mcp` and it speaks MCP over stdio, one JSON-RPC 2.0 message per line, no port, no network. Paste this into an MCP client, with the real binary path:

```json
{
  "mcpServers": {
    "stream": {
      "command": "C:/Users/sophi/stream/target/release/stream.exe",
      "args": ["--mcp"]
    }
  }
}
```

Tools: `stream_open`, `stream_info`, `stream_add_node`, `stream_connect`, `stream_set_parm`, `stream_cook`, `stream_export`, `stream_shot`, `stream_list_node_types`. Each returns text with real numbers. A bad tool name or bad argument comes back as a tool error.

Example session:

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"stream_list_node_types","arguments":{}}}
```

## Build from source

```sh
cargo build --release
cargo fmt --check
cargo test
```

The binary is `target/release/stream` (or `stream.exe` on Windows).