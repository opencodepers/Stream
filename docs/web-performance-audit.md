# Stream web app: performance audit

Date: 2026-12-25. Site: https://opencodepers.github.io/Stream/ (repo `opencodepers/Stream`, `main` at `baac7cb`).

## How the numbers were measured

- Headless Chromium 161 (Playwright headless shell) at 1440 x 900, device scale factor 1, fresh browser context and no cache for each run. 3 runs.
- WebGL2 through ANGLE + SwiftShader (CPU software rendering). The cloud VM has no GPU (4 vCPU Intel Xeon E-2386G, 8 GB RAM). Frame rates below are software-rendered and will be higher on a real GPU.
- `stream_bg.wasm` was fetched from this VM; total bytes come from CDP `Network.loadingFinished` (gzip on the wire) and from `curl -I`.
- First paint and first contentful paint come from `PerformancePaintTiming` (these are the "Loading Stream…" text). "Editor usable" is the timestamp of the first WebGL draw call, injected by wrapping `WebGL2RenderingContext.prototype.draw*` and `clear`; the loading label is removed about 3 ms after that.
- Orbit: hold Alt, primary-button drag in Scene View for about 5 s (60 mouse moves). Frame rate is the `requestAnimationFrame` callback rate during the drag; the camera moved (checked in before/after screenshots).
- Memory: wasm linear memory is the size of the exported `WebAssembly.Memory.buffer`, captured by wrapping `WebAssembly.instantiateStreaming`. JS heap is `performance.memory.usedJSHeapSize` (Chrome flags `--enable-precise-memory-info`).
- Wasm section sizes were read from the downloaded file with a section parser. Font byte counts are file sizes in `assets/`.
- Default scene on the live site is an empty network (`obj`) with only the grid; the live entry point builds `App::base()`, not `App::demo()`.

## Measured numbers

| Item | Result (3 runs) |
| --- | --- |
| First paint / first contentful paint | 76–164 ms (the loading label) |
| Editor usable (first WebGL draw) | 613, 662, 848 ms; median 662 ms |
| Wasm fetch done | 240–344 ms; wasm transfer itself 148–186 ms |
| Time from wasm fetched to first draw | about 370–510 ms (compile, instantiate, startup, first frame) |
| Total bytes transferred | 9,575,167–9,575,195 bytes (9.58 MB) |
| HTML / `stream.js` / `stream_bg.wasm` | 1,243 B / 24,405 B (gzip) / 9,544,371 B (gzip) |
| `stream_bg.wasm` raw size | 20,801,006 bytes (20.8 MB) |
| Wasm linear memory | 21,692,416 bytes (20.69 MiB) |
| JS heap after load | about 2.9 MB |
| DOM nodes | 53 |
| Idle (3 s) | 0 WebGL draw calls; rAF ticks at 60 Hz only because the app does not redraw when idle |
| Orbit (about 5 s, default grid scene) | 4.49, 3.36, 3.00 fps; median 3.36 fps |
| Orbit frame gap | median 233 / 317 / 350 ms; p95 467 / 733 / 800 ms |
| Draw calls during orbit | 555–851 over about 5 s (about 110–170 calls/s) |
| Console errors | none (one egui "Deprecated API" warning) |

Server headers: `stream_bg.wasm` is served with gzip (`content-encoding: gzip`) and `cache-control: max-age=600`. `index.html` has no preload hint for the wasm. The build is already `strip = true`, so there is no DWARF debug data; the only name data is a 24 KB `name` custom section. It is not a size problem.

Wasm layout (raw 20.8 MB): code section 10.14 MB, data section 9.61 MB, name section 0.02 MB, everything else 0.05 MB. The six font files included in the wasm (`src/theme.rs` `install_fonts` and `src/text.rs`) total 8,535,656 bytes: four Pretendard OTFs (6.32 MB), four Inter TTFs (registered: Regular, Medium, SemiBold, Bold, 1.67 MB), and two JetBrains Mono TTFs (0.55 MB). So at least 8.5 MB of the 9.61 MB data section is fonts. egui's `default_fonts` feature is also on (Cargo.toml), adding unused fonts.

What could not be measured: GPU frame time and VRAM (no GPU; SwiftShader only), process RSS breakdown, and frame rate on real hardware. Wasm compile time is not separated from module startup and first-frame time. The default scene has no mesh, so orbit numbers show UI and viewport cost only, not geometry cooking or upload.

## Top 5 problems, ranked by user impact

1. **Large download and compile: 20.8 MB wasm, 9.54 MB compressed, on every cold load.**
   8.5 MB of the binary is bundled font files. GitHub Pages caches it for only 10 minutes (`max-age=600`), so returning users download 9.5 MB again.
   Fix: disable egui/eframe `default_fonts` in `Cargo.toml` and subset the six bundled fonts (Latin + UI symbols) before `include_bytes!` in `src/theme.rs` (`install_fonts`) and `src/text.rs`; or load Pretendard from `assets/` at runtime instead of embedding it.

2. **No size optimization step in the web build.**
   `tools/build-web.sh` runs `cargo build --release` and calls `wasm-bindgen` only. `Cargo.toml` has thin LTO and `strip = true`, but no `opt-level = "z"`/`"s"`, no `panic = "abort"`, and no `wasm-opt`. The code section alone is 10.14 MB.
   Fix: add `opt-level = "z"` and `panic = "abort"` to `[profile.release]` in `Cargo.toml`, and run `wasm-opt -Oz` on `stream_bg.wasm` in `tools/build-web.sh`. Measure the new size and load time after the change.

3. **Slow orbit in the WebGL2 path: about 3–4 fps in software rendering (median 317 ms per frame).**
   `src/viewport.rs` uses `SAMPLE_COUNT = 4` for the colour and `Depth32Float` targets, then resolves to a second texture and blits it into egui (`ensure_target`, `prepare`, `paint`). On WebGL2 that is 4x fill cost plus a resolve copy and a full-screen blit each frame. The whole egui UI is also rebuilt every frame during a drag.
   Fix: use `SAMPLE_COUNT = 1` on `wasm32` (or when the backend is WebGL/software) in `src/viewport.rs`; native builds can keep 4x MSAA. Re-measure orbit fps before and after.

4. **Per-frame deep copy of geometry and GPU buffer rebuilds once a scene has objects.**
   `scene_geometry` (`src/panes.rs`) does `graph.evaluate().as_deref().cloned()` every frame and returns a new `Arc`. `ViewportResources::prepare`/`upload` (`src/viewport.rs`) compares with `Arc::ptr_eq`, so every frame it allocates and writes new vertex, index, wireframe and marker buffers. The measured default scene is empty, so this cost was not in the fps numbers above; real scenes pay it on every orbit frame.
   Fix: in `src/panes.rs` `scene_geometry`, return the cached `Arc<Geometry>` directly when there are no scene objects, and cache the assembled scene keyed by the display geometry `Arc` pointer plus node revisions so the `Arc` stays stable while nothing changes.

5. **Full graph clone every frame for undo, and two evaluations per frame.**
   `App::workspace` (`src/app.rs`) runs `let before = self.graph.clone()` on every frame, even when nothing changes. `App::pane_viewer` (`src/app.rs`) calls `self.graph.evaluate()`, and `scene_geometry` (`src/panes.rs`) calls it again; each `Graph::evaluate` builds new `HashMap`s and an evaluation order, hashes every node signature, and `publish_chop_channels` cooks every CHOP network. `scene_view` also walks all nodes and resolves lights again.
   Fix: in `src/app.rs` keep the undo snapshot lazy (`Option<Graph>`, clone only before the first mutation) and evaluate once per frame, passing the result to both `pane_viewer` and `scene_view`.

Minor code findings (not in the top 5): `icons::paint` (`src/icons.rs`) allocates a `Vec<Pos2>` per icon subpath every frame for the shelf and rails; `ViewportResources::upload` writes buffers with `create_buffer` + `write_buffer` instead of reusing them; `index.html` does not preload `stream_bg.wasm` (the fetch starts only after `stream.js` runs).
