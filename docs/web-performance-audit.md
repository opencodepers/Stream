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

## After the size fix (same method, live site)

Measured again on 2026-12-25 after commit `751646f` deployed to the live site, 3 fresh runs in the same headless Chromium setup.

| Item | Before | After |
| --- | --- | --- |
| `stream_bg.wasm` raw size | 20,801,006 B (20.8 MB) | 6,471,589 B (6.47 MB) |
| `stream_bg.wasm` on the wire (gzip) | 9,544,071 B (9.54 MB) | 2,739,238 B (2.74 MB) |
| Total bytes transferred | 9,575,167–9,575,195 B (9.58 MB) | 2,766,491–2,766,518 B (2.77 MB) |
| `stream.js` on the wire (gzip) | 24,405 B | 24,368 B |
| First paint / first contentful paint | 76–164 ms | 84–196 ms |
| Wasm fetch time | 148–186 ms | 69–123 ms |
| Editor usable (first WebGL draw) | 613, 662, 848 ms; median 662 ms | 761, 715, 838 ms; median 761 ms |
| Wasm linear memory | 21,692,416 B (20.69 MiB) | 12,517,376 B (11.94 MiB) |
| JS heap after load | about 2.9 MB | about 2.9 MB |
| Idle redraws in 3 s | 0 | 0 |
| Orbit fps (SwiftShader) | median 3.36 fps | median 3.48 fps |

The download is 71% smaller (6.8 MB less on the wire), and wasm memory is 42% smaller. The editor-usable time did not drop on this VM: the fast link only saved about 40 ms on the wasm fetch, and `opt-level = "z"` trades code speed for size, so startup after the wasm arrives moved from about 370–504 ms to 444–525 ms. A real slower connection saves much more time on the download than this VM does. Run-to-run variance is about ±100 ms.

What changed:

- Bundled fonts were subset in place to printable ASCII, Latin-1, and the non-ASCII characters used in the source and demo scenes (`· – — • … ← → ✓ × ö`). The ten font files went from 8,535,656 B to 336,148 B. `tools/subset-fonts.py` rebuilds the subsets.
- `Cargo.toml`: removed the `default_fonts` feature from eframe and egui (this also drops `epaint_default_fonts` from `Cargo.lock`), and set `opt-level = "z"`, `lto = "fat"`, `panic = "abort"` on the release profile (`codegen-units = 1` and `strip = true` were already on). `src/theme.rs` clears the default font families.
- `tools/build-web.sh` runs `wasm-opt -Oz` when it is in PATH; `.github/workflows/pages.yml` installs Binaryen 134.a and runs the same script.
- Screenshots of the built site are in `docs/shots/web/1440x900.png` and `docs/shots/web/1280x800.png`. The 1280x800 shot is byte-identical to the old one; the 1440x900 shot now shows the live empty scene.
- `cargo check --locked --all-targets` and `cargo test --locked --all-targets` pass (400 bin unit tests and the integration tests). The test run needs a writable `TMPDIR` because `cop_scenarios` writes to a fixed name in the temp directory.

## Per-frame prep fix (before/after)

Problems 3, 4 and 5 were fixed after the audit:

- **MSAA**: the viewport sample count is now a `Msaa` setting (`Off (1x)`, `2x`, `4x`) in Display options. Browsers default to 2x, desktop keeps 4x. At 1x the pass renders straight to the resolve texture with no MSAA target. Changing the setting rebuilds the pipelines and targets.
- **Geometry and buffers**: `SceneGeometryCache` returns the same `Arc<Geometry>` while the graph epoch, displayed geometry, active camera and frame are unchanged; with no camera or light gizmos it reuses the evaluated display `Arc` with no mesh copy. `MeshPrep` builds vertex, index, wireframe and marker data once per geometry `Arc` and the GPU buffers are reused while that `Arc` is the same.
- **Graph evaluation and undo**: `Graph::evaluate` memoizes the whole display result per epoch/frame/apex; repeated calls in the same unchanged frame skip the traversal. `App::pane_viewer` evaluates once and `scene_view` uses that result. `App::workspace` keeps the undo baseline between clean frames and clones the graph only after a mutation.

The headless test `panes::tests::per_frame_prep_bench` (`cargo test --locked --bin stream per_frame_prep_bench -- --nocapture`) runs a 200-row Grid (40,401 points) plus a Light for 30 idle frames and 30 orbiting frames:

| Per-frame prep | Before | After |
| --- | --- | --- |
| Graph evaluate | 2 traversals/frame, 172.4 µs | 1 evaluation, then memo hits; 97.4 µs |
| Scene compose | full mesh clone + new `Arc` each frame, 966.7 µs | cache hit returning the same `Arc`, 21.7 µs |
| Mesh data / buffer rebuild | rebuild every frame, 52,995.8 µs | one build on frame 1, then reuse; 1,250.9 µs average incl. that build |
| Total prep | 54,134.9 µs/frame | 1,370.1 µs/frame average |
| Geometry clones | 1 per frame | 0 per frame |
| Buffer rebuilds, idle frames | 1 per frame | 1 total (first frame), 0 after |
| Buffer rebuilds, orbit frames | 1 per frame | 0 |

Over the 60 frames the after path reports 1 graph evaluation + 59 memo hits, 1 scene build, 1 mesh build and 59 mesh hits.

## Final live check (after the caching and MSAA work)

Measured once more on 2026-12-25 against the live site after commit `16db173` deployed, same method, 3 fresh runs:

| Item | Before caching/MSAA | Live today |
| --- | --- | --- |
| `stream_bg.wasm` raw size | 6,471,589 B | 6,475,663 B |
| `stream_bg.wasm` on the wire (gzip) | 2,739,238 B | 2,741,986 B |
| Total bytes transferred | 2,766,491–2,766,518 B | 2,769,234–2,769,240 B |
| `stream.js` on the wire (gzip) | 24,368 B | 24,073 B |
| First paint / first contentful paint | 84–196 ms | 108–156 ms |
| Editor usable (first WebGL draw) | 761, 715, 838 ms; median 761 ms | 1,096.6, 681.5, 781.0 ms; median 781 ms |
| Wasm linear memory | 12,517,376 B (11.94 MiB) | 12,517,376 B (11.94 MiB) |
| Idle redraws in 3 s | 0 | 0 |
| Orbit fps (SwiftShader) | 3.00, 3.36, 4.49; median 3.48 fps | 2.86, 2.95, 3.47; median 2.95 fps |
| Console errors | none | none (one egui Deprecated API warning) |

The site serves the new build: the file sizes are back to the size-fix numbers plus about 4 KB of code. Editor-usable time and orbit fps did not improve on this VM. The startup spread is ±200 ms run to run, and the live default scene is the empty grid network, so the orbit test cannot show the geometry or buffer cache (it has no mesh), and 2x MSAA does not separate from 4x in SwiftShader noise. The prep work is measured by the headless test above. Screenshots of the live site remain in `docs/shots/web/1440x900.png` and `docs/shots/web/1280x800.png`.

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
