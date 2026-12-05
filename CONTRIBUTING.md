# Contributing to Stream

Stream is a pre-1.0 Rust desktop application, and small, focused changes are the
easiest to review. Bug reports and pull requests are welcome.

## Before you start

- Check the [open issues](../../issues) and the current limits in the
  [README](README.md#status). Solver contexts and a few shelf tools are reference
  entries by design.
- For a large change, open an issue first so the design can be discussed.

## Prerequisites

- Stable Rust with edition 2024 support (Rust 1.95 or newer).
- A GPU that wgpu can use through Vulkan, Metal or DirectX 12. On Linux you also
  need X11 or Wayland and the usual windowing libraries.
- Git. The Windows build embeds its icon and version resource through `build.rs`.

## Build and run

```sh
cargo run --release
```

Cargo names the binary `stream`; release packaging renames it to `Stream`
(`Stream.exe` on Windows) so Explorer and the taskbar show the product name.

## Checks

Run the same checks as CI before opening a pull request:

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets
cargo test --locked
cargo check --locked --all-targets
```

`cargo clippy` is not warning-free on every toolchain; correctness lints are
deny-by-default, so a clippy failure is a real problem. Do not add new warnings
in code you touch.

The unit tests cover mesh generation and winding, import parsing and transforms,
scene JSON, shader validation, the theme and the icon. Shelf click/drag
(including a context shelf and its snackbar message) and the Network shelf-drop
path have headless egui tests; the rest of the UI is checked manually.

## Where things live

| Area | Files |
| --- | --- |
| Shell, menus, shelf, timeline, actions | `src/app.rs` |
| Scene View, Parameters, Network, Tree View | `src/panes.rs` |
| Node canvas and add menu | `src/network.rs` |
| Graph, display flag, revision cache, scene JSON | `src/graph.rs` |
| Operators, parameter UI, evaluation, OBJ export | `src/nodes.rs` |
| Mesh generation, bounds, winding, OBJ parsing | `src/geometry.rs` |
| Model importers | `src/import.rs` |
| Renderer, camera, grid, mesh and wire passes | `src/viewport.rs` |
| Theme, icons and logo | `src/theme.rs`, `src/icons.rs`, `src/lucide.rs`, `src/logo.rs` |
| Headless shelf/network gesture harness (tests) | `src/test_harness.rs` |
| Product site and reference | `site/` |

When you add an operator, keep its definition, parameter UI, shelf entry and
tests in step. When you change a shortcut or a file format, update the README,
the site reference and `CHANGELOG.md`.

## Importers

Import code parses untrusted files. Keep allocation bounded by the existing size
and row limits, validate offsets before slicing, and add a small synthetic test
for every format or transform rule you change. Do not add a new parser dependency
without discussing it first.

## Commits and pull requests

- Keep each commit focused and describe why the change is needed.
- Fill in the pull request template, including what you ran and what you could
  not test.
- Do not commit build output, `target/`, packaged release archives, or model
  files you do not have the rights to redistribute.
- By contributing you agree that your contribution is licensed under the MIT
  License in [LICENSE](LICENSE).

## Releases

Maintainers cut releases by pushing a `v*` tag; see
[docs/RELEASING.md](docs/RELEASING.md).
