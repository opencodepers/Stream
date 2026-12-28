# Visual-system audit

This audit covers the workbench specimen (`src/workbench.rs`) and the real
panels that use the primitive layer (`src/ui.rs`). It lists every visual or
interaction defect found while rendering and inspecting the specimen, and
where each one was fixed. Defects are fixed in the tokens or the primitives
first; the workbench only changes when the defect is in the specimen layout
itself.

## How the audit was done

- Built the desktop binary and the browser build (`dist-web`) from the same
  commit; opened both.
- Rendered the workbench (`--ui-shot workbench`, browser `?pane=workbench`) at
  1440x900 and 1280x800, in the dark and light themes, at the dense and
  comfortable density steps (`--density comfortable`).
- Opened every overlay in both themes: drawer, flyout, dialog, destructive
  confirm dialog, colour flyout and toasts. Overlay shots were taken with the
  workbench state opened for the audit; the committed shots show the closed
  default state.
- Opened the real panes that use the new primitives (VEX Surface parameters,
  Queue, COP Network Ramp) to confirm the primitives behave the same outside
  the specimen.
- Zoomed into the screenshots (3x) for swatch grids, table rows, drawer and
  dialog text, and checked glyphs, clipping, overlap, contrast, focus rings and
  disabled states.
- Re-rendered the specimen after each fix and checked the same region again.

## Defects found and fixed

| # | Where found | Symptom | Cause | Fix | Verified by |
| --- | --- | --- | --- | --- | --- |
| 1 | VEX Surface float stepper and COP Ramp gradient remove button | The minus sign drew as an empty gap (missing glyph). | The minus was U+2212 (`−`), which the subset Source Sans 3 face does not carry. | Replaced with ASCII `-` (U+002D) in the stepper and gradient remove buttons (`src/ui.rs`). The subset tool keeps every non-ASCII character used in sources, so later additions cannot silently drop a glyph. | Re-rendered the panes; minus and plus draw on both buttons. |
| 2 | Table keyboard test (`ui::tests::table_keyboard_selects_moves_and_activates_rows`) | After ArrowUp, focus moved to another widget instead of staying on the row. | egui 0.38 cardinal arrow-key focus navigation took focus from the row. | The focused row sets `FocusLockFilter` for horizontal and vertical arrows on its id (`set_focus_lock_filter` in `ui::table`). Tab still leaves the table. | kittest test moves Up/Down/Home/End and activates with Enter/Space. |
| 3 | Console pane (`hscript_console_pane_takes_typed_input_from_pointer_and_keys`) | The pane froze and the egui lock panicked after 10 s. | The focus flag was stored inside `ui.data_mut(...)` while calling `response.has_focus()` in the same closure; that call takes the context input lock, which the same thread already held for writing. | Compute `has_focus` before entering `data_mut` (`src/panes.rs`). | The console test types, presses keys and passes again; drawer, flyout and dialog hosts were checked for the same pattern. |
| 4 | Colour flyout in the workbench | The 12 Full Spectrum presets wrapped as 11 swatches on the first row and one orphan on the second. | Fixed 16 px swatch plus 3 px gap did not fit 12 in the 204 px popup body. | `colour_controls` now lays out six swatches per row (two full rows); the swatch size is derived from the popup width (28 px at the default popup width, clamped 12 to 28) with a 4 px gap (`src/ui.rs`). | Re-rendered the open flyout in dark and light: two full rows of six. |
| 5 | Workbench specimen at 1280x800 and at comfortable density | The lowest rows were cut off at the pane bottom: Step segmented control, overlay/toast buttons, gradient R/G/B rows, path label. The pane had no scroll. | A three-column layout whose two tallest columns were taller than the dock body at 800 px height; comfortable controls add about a quarter to every row. | Rebalanced the specimen into four columns, put the two text fields on one row, shortened the overlay and toast button labels, tightened type and swatch spacing, moved the disabled check into the States section and wrapped the columns in a vertical `ScrollArea` (`src/workbench.rs`). | Dense fits fully in 1440x900 and 1280x800 in both themes; comfortable 1440x900 fits fully in both themes; comfortable 1280x800 scrolls instead of clipping. |
| 6 | Workbench swatch grids (Ink and accent, Status, Spectrum) | The second swatch in each row printed its hex over the next column; long names such as `ink_secondary` and `accent_hover` collided with their hex value. | Each swatch computed its width from the remaining space in the row, so the second tile was sized smaller than the first and its right-aligned hex overflowed. | The tile width is computed once per row before the row is laid out; names are elided with `type_scale::elide_end` (11 characters) and the grid uses 1 px row spacing (`src/workbench.rs`). | 3x zoomed crops of the swatch grids in dark dense, light dense and comfortable show no overlap in any row. |
| 7 | `tokens-main-browser-light-*.png` and `type-main-browser-light-*.png` (from items 1 and 2) | The browser shots named light had been rendered in the dark theme; the light browser shots were only sampled too late in the batch. | The early screenshot step switched theme with Ctrl+Shift+T. A browser tab reserves that chord (reopen closed tab), so the key can fail to reach the page. | Browser light shots are now taken through the UI: Display → Switch to light theme for the workspace, and the Workbench header's Theme button for the specimen. The four tokens and typography browser light shots were re-rendered in real light; the primitives and Workbench browser light shots follow the same menu route. README and `docs/THEME.md` note that Ctrl+Shift+T works on desktop and that the browser uses the menu or the Theme button. | Mean pixel value of the old tokens browser shot was (17, 19, 25) and is now (199, 202, 213); every light browser shot was re-opened and shows light surfaces, light ink and the "Light theme" toast (workspace) or "Theme: Light" button (workbench). |

## Checked and clean

- **Contrast:** every surface, ink, status, spectrum, badge, pill, input, table
  and overlay pair in the specimen matches `tokens::tests` WCAG AA checks in
  both themes; the rendered light and dark swatches show the hex values the
  table in `docs/THEME.md` lists.
- **Focus and keyboard:** the focused table row shows the 2 px focus ring and
  keeps focus through Up/Down/Home/End; Enter and Space activate. Stepper,
  slider, colour hex, gradient bar, drawer (Escape), flyout (Escape/outside
  click) and dialogs (Escape cancels) answer keys as documented.
- **Overlays:** drawer, flyout, confirm dialog, render dialog, colour flyout
  and toasts stack in the token layer order (drawer over scrim, flyout and
  colour popup above panels, dialog above the workspace scrim, toast above
  everything) in both themes. Labels stay legible on the scrim and on the
  overlay fills. The colour flyout and the drawer were also opened by clicks
  in the browser build; both answer and lay out the same as on the desktop.
- **Type:** all twelve roles render in their bundled faces; "1111", "0000" and
  "8888" share one advance in the data roles; the Overline and Micro roles
  stay upper case with tracking; no role clips in the specimen columns at
  1280x800.
- **Glyphs:** every character the specimen and the primitive layer set as
  text (ASCII, `·`, `…`) renders in the bundled faces; the missing U+2212
  minus is the only glyph gap found and is fixed.
- **States:** disabled button, input and check use the disabled fill and ink;
  the error input shows its error border and message; empty, loading and
  status line states show in every theme and density.
- **Density:** dense uses 22 px controls and comfortable 28 px; the workbench
  header switch rebuilds the kit theme and re-renders `ui.rs` primitives with
  the new tokens; `--density comfortable` starts the desktop shot on the
  comfortable step.

## Accepted behaviour (not defects)

- A toast is transient and draws in the top layer at the top right, so it can
  cover the shelf or the top of an open drawer for its 4 to 8 seconds. It is
  dismissable from the keyboard and never blocks input elsewhere.
- At comfortable density on a 1280x800 window the specimen is taller than the
  pane and scrolls; the scroll bar is the expected affordance there.

## Shots

- Desktop and browser, dense:
  `docs/shots/visual-system/workbench-{dark,light}-{1440x900,1280x800}.png` and
  `workbench-browser-{dark,light}-{1440x900,1280x800}.png`. The four
  `tokens-main-browser-light-*` and `type-main-browser-light-*` shots were
  replaced with real light renders in this item (defect 7).
- Desktop, comfortable:
  `docs/shots/visual-system/workbench-comfortable-{dark,light}-1440x900.png`.

The earlier items in this batch (tokens, typography, primitives) kept their own
shots under `docs/shots/visual-system/`: `tokens-main-*`, `type-main-*` and
`primitives-main-*` (desktop and browser, light and dark, 1440x900 and
1280x800).
