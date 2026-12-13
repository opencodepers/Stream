# UI sweep: faults found in the real Stream window

Run: `target/release/stream.exe`, real window, Windows 11 on Skyray's PC.
Input: `tools/ui-sweep/sweep.ps1` (real `SendInput` moves, presses and wheel
events) with one window activation per run. Pictures: this folder.

Method note: the first clicks were wrong, not the app. The window was behind
another window area and my click coordinates came from a screen grab that
started at the desktop corner, so the clicks hit a title bar and another app.
That is fixed in `sweep.ps1`, which measures the visible frame with
`DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` and reads the cursor back
after every move.

## Faults

| # | Pane | Control | What happens | Picture | Fixed |
|---|------|---------|--------------|---------|-------|
| 1 | Shelf, tool row | tool captions at 1280 px wide | captions were cut with an ellipsis: `Geometry...`, `Volume Li..`, `Distant Li..` | `02-file-menu.png`, `03-windows-menu.png`, fixed in `fault-1-shelf-1280.png`, `fault-1-shelf-1600.png` | Yes: `src/icons.rs:190` tries the full name at 10, 9 and 8.5 px, then the written first word (`Geometry`, `Volume`, `Distant`), never an ellipsis; the hover text keeps the full name |
| 2 | Shelf, context tab row | context tabs at 1280 px wide | tab names were dotted abbreviations in the table itself: `Rig...`, `Visc...`, `Oce...`, `SOP...`, `Cro...`, so every width read as a cut word | `03-windows-menu.png`, fixed in `fault-1-shelf-1280.png` | Yes: `src/shelf.rs:70` now spells whole names (`Rigging`, `Viscous`, `Ocean`, `Crowd`, `Driven`), and the row shows a scroll bar when it does not fit (`src/app.rs:2009`, tools row `src/app.rs:3540`) |
| 3 | Parameters | floating Parameters pane | the pane opened over the top-left corner and covered the menu bar, so File, Edit and Render could not be read or clicked | `02-file-menu.png`, fixed in `fault-3-floating-parms-1280.png` | Yes: `src/app.rs:1570` clamps the window with `constrain_to` to the area below the menu bar |
| 4 | Timeline | play state | the timeline ran from frame 1 to 14 to 48 with no Play press and the window behind another application | `01-start.png`, `02-file-menu.png`, `fault-4-paused-1280.png` | Yes: `src/app.rs:1695` advances frames only while the window has focus. A scene load already set `playing = false` (`src/app.rs:2525`), so a loaded scene stays paused |

A test covers each row in `tests/ui_sweep.rs`:
`shelf_captions_are_whole_names_at_1280_and_1600`,
`context_tabs_paint_whole_labels_at_1280_and_1600`,
`the_floating_parameters_pane_stays_below_the_menu_bar`,
`an_unfocused_window_does_not_advance_the_timeline`.
The four pictures come from `cargo test --test ui_sweep -- --ignored
write_the_fix_renders`.

## Still open

- The tool row at 1280 px still clips its last visible cell at the pane edge
  (`fault-1-shelf-1280.png`, the `Environ...` cell at x = 1240). The caption is
  whole and the row has a scroll bar setting, but the static render shows no bar
  inside the 60 px shelf strip, so the last cell has no visible way to reach it.

## What is not a fault

- **No pinning in the app; it was the driver.** A search of the tree for
  `with_window_level`, `AlwaysOnTop`, `WindowLevel`, `SetWindowPos`, `TOPMOST`
  and `always_on_top` gives 0 matches. `src/main.rs:502-506` sets only size,
  min size, title, app id and icon. My first driver called `SetForegroundWindow`
  and `BringWindowToTop` before every click, which pulled the window forward.
  `sweep.ps1` activates once per run and never raises the window again.
- **No menu bug.** `top_menu` (`src/app.rs:3109-3135`) is the standard
  `ui.menu_button`; the two early grabs that showed no menu were taken after a
  click that landed on the title bar or another window.
