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
- Rendered the Settings screen (`--ui-shot settings`, browser `?pane=settings`)
  at the same sizes and themes, and checked the live edits in the browser build
  (settings change, the page is reloaded, and the saved choices come back).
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
| 5 | Workbench specimen at 1280x800 and at comfortable density | The lowest rows were cut off at the pane bottom: Step segmented control, overlay/toast buttons, gradient R/G/B rows, path label. The pane had no scroll. | A three-column layout whose two tallest columns were taller than the dock body at 800 px height; comfortable controls add about a quarter to every row. | Rebalanced the specimen into four columns, put the two text fields on one row, shortened the overlay and toast button labels, gave the type and swatch lists the shared row height, moved the disabled check into the States section and wrapped the columns in a vertical `ScrollArea` (`src/workbench.rs`). | Dense fits fully in 1440x900 and 1280x800 in both themes; at comfortable density the 30 px list rows and 10 px pads make the specimen taller than the pane at 1440x900 and 1280x800, so it scrolls instead of clipping. |
| 6 | Workbench swatch grids (Ink and accent, Status, Spectrum) | The second swatch in each row printed its hex over the next column; long names such as `ink_secondary` and `accent_hover` collided with their hex value. | Each swatch computed its width from the remaining space in the row, so the second tile was sized smaller than the first and its right-aligned hex overflowed. | The tile width is computed once per row from half the column minus the toolbar gap token; names are elided with `type_scale::elide_end` (11 characters) and the grid stacks on the shared list-row token (24 px dense, 30 px comfortable) with no extra row gap (`src/workbench.rs`). | 3x zoomed crops of the swatch grids in dark dense, light dense and comfortable show no overlap in any row. |
| 7 | `tokens-main-browser-light-*.png` and `type-main-browser-light-*.png` (from items 1 and 2) | The browser shots named light had been rendered in the dark theme; the light browser shots were only sampled too late in the batch. | The early screenshot step switched theme with Ctrl+Shift+T. A browser tab reserves that chord (reopen closed tab), so the key can fail to reach the page. | Browser light shots are now taken through the UI: Display → Switch to light theme for the workspace, and the Workbench header's Theme button for the specimen. The four tokens and typography browser light shots were re-rendered in real light; the primitives and Workbench browser light shots follow the same menu route. README and `docs/THEME.md` note that Ctrl+Shift+T works on desktop and that the browser uses the menu or the Theme button. | Mean pixel value of the old tokens browser shot was (17, 19, 25) and is now (199, 202, 213); every light browser shot was re-opened and shows light surfaces, light ink and the "Light theme" toast (workspace) or "Theme: Light" button (workbench). |
| 8 | Workbench screen (header, four columns) and workspace chrome (top bar, shelf tabs, shelf tools, timeline, status bar, pane toolbars, dock tab bar) at dense and comfortable density | Gaps between icon buttons and controls were uneven: the top bar and shelf used 1 px item spacing with mixed `add_space(1/2/3/4/5/8)` values, the timeline used 2 px spacing with `add_space(3/4/5/6/8)` values, and the status bar used 6 px with 4 and 8 px gaps. The workbench body sat flush against the pane edge with 1–4 px gaps; type and swatch rows were 18–21 px against 24 px table rows; readable names in the swatch grid collided with hex values at comfortable density; comfortable swatch rows stayed 18 px, shelf tabs and icon buttons stayed 22 px, and the 24 px top bar clipped the 28 px kit controls. | One-off numbers instead of the token scale, and fixed heights that did not follow the density scale. | Added `Components.toolbar` (`gap` 4/6, `pad` 7/10, `row` 24/30) and read it everywhere: the workbench pane uses `Margin::same(pad)`, a shared header height (`theme::segmented_height`), one gap per column and a two-gap gutter, one gap in every control row, and the shared `row` for the type and swatch lists; column gutters and section gaps use the same tokens. The shell uses `gap`, `pad`, the density `control`/`pad_x`/`icon` values and the comfort delta (+6 px) on the fixed bars; shelf tab and tool cell padding and icon centres use spacing tokens. `theme::apply_for`, `theme::dark_for` and `theme::density_for` keep offscreen renders on one mode and density. | `tokens::tests::toolbar_spacing_matches_the_density_and_the_theme_does_not_change_it`, `workbench::tests::workbench_spacing_has_no_one_off_numbers` and `workbench::tests::workbench_padding_gaps_and_lists_are_even_in_every_theme_and_density` pass. Shots at the time showed one pad on all sides, equal chip and button gaps, one header centre line and even list pitches. Defect 15 supersedes the four-column layout and replaces the workbench shots. |
| 9 | Settings screen, first render (settings band above the workbench specimen) | The group overlines ran into the first setting label (`WORKSPACETHEME`, `COMPONENTSGAP`); with a custom 34 px control height the 30 px swatch rows grew to a 32 px pitch. | The group label was drawn in an inner layout that shrank to the text width instead of holding the label column, and egui `ui.horizontal` starts rows at `interact_size.y` (the kit metrics control height), so a taller custom control overrode the row token. | The group label allocates the label column exactly (`allocate_exact_size` + `scope_builder`); band rows use two gap tokens between settings; the swatch grid sets `interact_size.y = toolbar.row` inside its scope so the row token wins. The spacing guard still passes. | Rendered the Settings screen at 1440x900 and 1280x800 in dark and light; `tests/settings.rs` draws the real pane and checks pad 13, gap 9, row pitch 30, control height 34, badge radius 10, accent `#E8B84B`, light theme and font scale 15.5/23 all reach the painted shapes, and that a saved file restores them. |
| 10 | Settings screen at corner radius 0 and 16, and the workbench kit controls | The Radius slider changed Stream-drawn shapes but not the kit's buttons, inputs, selects, checkboxes, segmented bars and modals: they kept fixed 4 px control and overlay corners. | The shared kit painted `tokens::radius::CONTROL` / `OVERLAY` constants from its own crate, so Stream's Tier 3 radius never reached it. | The kit is vendored at `vendor/opencodepers-ui` (pinned `6c3377b`, patched; `PATCHES.md` documents the diff) and its `Theme` carries `radius` and `overlay_radius`; every kit component paints `theme.radius` and the modal paints `theme.overlay_radius`. Stream adds Tier 3 `Components.kit` (`control` = base, `overlay` = base + 2) and installs the kit theme with `with_radius(kit.control, kit.overlay)`; `theme::apply_with_overrides` lets tests paint explicit tokens. Checkboxes take the base radius; key chips stay at 2 px. | `tests/kit_radius.rs` paints a button, an input, a select, a checkbox, a segmented bar and a modal through the real kit at radius 0, 4, 8 and 16 in dark and light, checks the painted corner-radius field and probes the corner geometry (square at 0, cut away at 4 and up; modal uses the overlay radius); the Settings radius 0 and 16 shots in both themes and sizes show square and rounded kit controls. |
| 13 | VOP network to VEX source: "Compile to VEX" action, read-only source panel with Copy, compile errors, desktop and browser | The VOP pane compiled to VEX only inside the cook: there was no Compile to VEX action, no panel showing the generated VEX source and no Copy button; no test compared the compiled VEX with the cook on the same input, and the docs did not say which nodes are covered or whether any node falls back to another interpreter. | The compiled `Program` was only an internal value passed to `vex::run_mode` during the cook, with no UI state for a source panel, and the browser web entry had no VOP docs view. | `panes.rs::vop_vex_panel` compiles the selected node's graph every frame while open, with the same `compile_vex(Target::Geometry, bind)` the cook uses, and draws a read-only, selectable, unwrapped source frame (sunken fill, `border_subtle` hairline, `kit.control` radius, `toolbar.pad` margin, `code` role, 14-line max scroll) with a Copy button (`ctx.copy_text` -> CopyText command) and a 1.5 s Copied note; errors print `Node {id} ({kind}[ "name"]): message` in the danger wash without Copy. The VOP Network toolbar gets a Compile to VEX / Hide VEX toggle (`App::vop_vex_open`, `vop_vex_node`, `vop_vex_copied`); the panel closes when the selected node changes or the pane leaves VOP. `web.rs` maps `?pane=vop` and `?pane=vop-vex` to the same docs scene for the browser build. | `src/vop.rs::compiled_vex_matches_the_vop_cook_on_the_same_geometry` runs a 20-node network through `vop::run` and through `vex::run_mode(program.source(), ...)` on the same grid and bind and checks positions, colours, output vectors and the floats `wave` and `banded` within 1e-5; `compile_errors_name_the_node_that_cannot_compile`; `panes.rs::vop_vex_panel_shows_source_copies_it_and_names_a_failing_node`; `app.rs::compile_to_vex_button_opens_the_read_only_panel_and_copy_copies_the_source`; `uishot.rs::every_pane_draws_at_two_sizes` covers `vop-vex`. Shots `docs/shots/vop-vex/vop-vex[-browser]-{dark,light}-{1440x900,1280x800}.png` (desktop and browser, all opened). `docs/VOP.md` lists all 45 covered kinds and states that no VOP node falls back to a separate interpreter (the VEX engine itself is interpreted). |
| 12 | Settings screen at dense 1280x800 and comfortable 1440x900, type 100 % and 125 % | The settings band pushed the four specimen columns into a vertical scroll: measured pane content / viewport was 562 / 406 at dense 100 %, 581 / 345 at dense 125 %, 688 / 434 at comfortable 100 % and 704 / 365 at comfortable 125 % (the viewport shrank further at 125 % because the chrome bars grew). The full specimen cannot fit those panes even in five columns. | The Settings view reused the whole Workbench specimen (twelve type roles, empty-state block, four-row swatch grids, gradient editor, selection grid, three-row table, toast rows and status line) and the header and band used full gap tokens around two 9 px separators. | The Settings pane draws a compact four-column preview (`column_*` with `compact = true`): Surfaces, six type roles, States (loading + disabled check), Ink and accent, Status, a one-row Spectrum chip strip, Badges/pills/keys (Done, Paused, Failed, Info; Running, Blocked; Ctrl and S), Text and code (two inputs, error note, two-line VEX editor), Overlays and toasts (Drawer, Dialog, Confirm), Buttons, a three-row Property grid (Name, Colour, Mix) and a two-row Table. The Workbench keeps the full specimen. Header and band are separated by one hairline with an S1 space on each side, and `workbench::settings_fit` records the preview content and viewport each frame. | `tests/settings.rs::settings_fits_without_a_scroll_at_dense_1280x800_and_comfortable_1440x900` renders the pane at the height the app chrome leaves and checks `content.y <= viewport.y` and every setting label and section title inside the pane: measured content / viewport 259 / 406 (dense 100 %), 274 / 345 (dense 125 %), 319 / 434 (comfortable 100 %), 335 / 365 (comfortable 125 %). Shots at the time showed no scroll bar, all settings and all four preview sections. Defect 14 supersedes this band and preview layout and replaces the settings shots. |
| 11 | Chrome bars and specimen at font scale 75 %, 100 %, 125 % and 150 % (top bar, shelf tabs and tools, status bar, timeline, swatch grids) | Icons, badges, pills and every chrome bar kept their density sizes while the text grew. At 150 % the timeline's "Key All Channels" button clipped its label, the status bar's Auto Update toggle overlapped the Python status and swatch names printed over their hex values; the 24 px menu bar was shorter than the 32 px kit segmented workspace switch at 100 % (clipped) and at 75 % (clipped both sides). | Icon, badge, pill and bar heights were constants or density-only tokens; bar widths for the transport row were fixed numbers; the swatch name had a fixed 11-character elide; menu labels and shelf tabs used raw fixed-size fonts that ignored the override. | `tokens.rs` adds `BarTokens` (`components.bars`) and `scale_metrics`: icons clamp to 8..control - 6, badges and pills clamp to the micro line + 6 px, and menu/shelf tabs/shelf/toolbar/status/timeline scale from their base with floors for the kit segmented switch, control-height buttons, tool cell, caption line and transport row plus ruler. `theme.rs` installs the kit icon metric, scales the raw font helpers and reads explicit overrides stored on the context in `tokens_for`; `icons.rs` scales icon-button glyphs and tool cells; `app.rs` and `panes.rs` read `components.bars` and scale fixed widths with the font factor; the workbench swatch elides its name to the room left beside the hex value. | `tests/font_scale.rs` checks the token clamps at both densities and themes for 75/100/125/150 %, then paints a badge, an icon button, a pill and each of the six bars through the real primitives and checks every text, dot, line and kit control shape stays inside its widget or bar bounds; the font 75 % and 150 % shots (desktop and browser, both themes, both sizes) were opened. |
| 14 | Settings screen (reference layout) | The Settings screen was a flat two-row band of controls above a four-column specimen: no category grouping, no search, no label/control columns, and controls scattered across one wrapped row without a shared edge. | The band layout had no place for a control's label or help line and mixed settings with specimens. | Rebuilt the Settings view in the reference layout: slim title bar (Stream Settings and Reset to defaults), narrow single-line category sidebar (Appearance, Colour, Shape, Spacing, Components) with the active item highlighted, search field filtering sidebar and rows, collapsible category sections with disclosure arrows and one thin rule, label + one help line on the left and control on the right sharing one right edge, Live preview section below; the right column owns the only scroll area while the title bar and sidebar stay fixed. Added success/warning/danger/info colours, border weight, button, toggle, tag and panel-header styles as optional version-1 overrides. | `tests/settings.rs` (`changed_settings_reach_the_rendered_settings_pane_and_survive_a_restart`, `settings_frame_stays_fixed_while_the_right_pane_scrolls`), `workbench::tests` (sidebar switching, collapsing, search, shared edge), `tokens::style_tests`; desktop and browser shots `settings-{appearance,colour,shape,spacing,components,search,collapsed,font125,font150}-{dark,light}-{1440x900,1280x800}.png`. |
| 15 | Workbench gallery | Four independent columns of mixed-height specimens with per-column headings, no shared grid, and a header that repeated Theme, Dense/Comfortable and a px readout beside the Settings button. | No shared grouping or grid, and the repeated header controls had no unique job. | Regrouped every specimen under the shared collapsible section header (Colour, Typography, Inputs, Controls, Data, Feedback) in one even three-column grid per group with one cell width and one gutter (2 × toolbar gap); the slim header keeps only the title and the Settings button; heavy cell boxes removed in favour of spacing and one thin rule; specimen buttons are drawn by `ui::action_button` from tokens. | `workbench::tests` (`workbench_groups_share_one_even_grid`, spacing guard, structure tests); shots `workbench-{dark,light}-{1440x900,1280x800}.png` and browser. |
| 16 | Top menu bar at 100 % type | The menu bar measured 34 px dense and 42 px comfortable at 100 %, about 10 px taller than the 24 px / 30 px menu content, because the bar took a kit segmented-switch floor. | `BarTokens.menu` used the kit segmented height as its floor, and `top_bar` drew the workspace switch with the kit `Segmented` control. | `components.bars.menu` is `(BAR_DENSE.menu + extra).max(control + 2.0)` and `scale_metrics` uses `round(base.menu).max(control + 2.0)`; `theme::compact_segmented` draws the workspace switch at the bar's inner height and `app.rs::top_bar` uses it. | `tests/font_scale.rs` checks dense 24 / comfortable 30 at 100 % (36 / 45 at 150 %) and paints the compact switch inside the bar; desktop and browser workspace shots in `docs/shots/visual-system/` and the new feature shots. |
| 17 | Settings screen at 150 % type, 1280x800 | With a live preview open the scaled rows plus the preview needed more height than the right-pane viewport (493 px content against 389 px viewport at 1280x458 pane height), so the right column scrolled. | The settings rows and the preview were stacked vertically at every font scale. | At `font_scale >= 1.4` with a live preview, `workbench.rs::settings_view` splits the right column into the settings rows (40 % width) on the left and the Live preview in a three-column grid on the right; `tests/settings.rs` adds the `(Dense, 1280, 800, 1.5)` case and asserts content.x and content.y fit the viewport; `--ui-shot settings-font150` renders the state. | Desktop and browser `settings-font150-{dark,light}-{1440x900,1280x800}.png` opened; the fit test passes with no vertical scroll. |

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
- **Spacing:** the workbench pane has one pad on all four sides, its header
  controls share one centre line, its four columns share one pitch and gutter,
  every control row uses the toolbar gap token, and the type and swatch lists
  stack on the table row height; the shell bars, shelf tabs and tools, pane
  toolbars and dock tab bar use the same gap and pad tokens.

## Accepted behaviour (not defects)

- A toast is transient and draws in the top layer at the top right, so it can
  cover the shelf or the top of an open drawer for its 4 to 8 seconds. It is
  dismissable from the keyboard and never blocks input elsewhere.
- The Workbench gallery is taller than the pane at 1440x900 and 1280x800 and
  scrolls inside the pane; the scroll bar is the expected affordance. Its six
  groups keep one shared section style and one even three-column grid (defect
  15).
- The Settings right pane scrolls on its own when the selected category has
  more rows than fit or the type is at 125 %; the title bar and sidebar stay
  fixed and the window frame never scrolls (defect 14). Collapsing a category
  hides only its rows; the Live preview stays visible below them.
- Border weight and the button, toggle, tag and panel-header styles reach
  Stream tokens and token-drawn widgets (rules, badges, pills, chips, inputs,
  table rules, overlay outlines, `ui::action_button`, `ui::switch` and the slim
  header). Kit-rendered widgets keep the kit's own strokes, borders and button
  drawing because the kit public API is unchanged in this batch.
- Corner radius moves every Tier 3 radius field, the kit widgets (through the
  vendored kit's theme radii), overlays, popups and egui visuals. Controls take
  the base radius: 0 gives square corners and 16 rounds them. Overlays derive
  from it: kit modals and popup frames are base + 2 (2 px at radius 0, 18 px at
  radius 16), dialogs and drawers base + 4. Key chips keep their 2 px radius.
- Font scale scales the twelve type roles, the raw font helpers, kit text
  and icon metrics, icons, badge and pill geometry, and the chrome bar heights
  (`components.bars`). At 150 % the bars grow by about 1.5x (for example the
  dense menu bar 24 -> 36 px, comfortable 30 -> 45 px, and the timeline
  84 -> 126 px; defect 16 later lowered the 100 % menu bar); at 75 % they clamp
  to the content they hold (control-height buttons, the kit segmented switch, a
  shelf tool cell, the caption line and the timeline ruler) instead of
  clipping. The Settings rows and preview are 1:1 with the UI, so a large
  scale can wrap the longest tooltip text instead of resizing it.

## Shots

- Workbench gallery, pane only (`--ui-shot workbench-gallery`), desktop and
  browser: `docs/shots/visual-system/workbench-{dark,light}-{1440x900,1280x800}.png`
  and `workbench-browser-{dark,light}-{1440x900,1280x800}.png`. `--ui-shot
  workbench` still renders the full workspace window with the pane docked.
- Settings screen, desktop (`--ui-shot settings-<state>`) and browser
  (`?pane=settings` with the same state driven in the page):
  `docs/shots/visual-system/settings-<state>-{dark,light}-{1440x900,1280x800}.png`
  and `settings-<state>-browser-{dark,light}-{1440x900,1280x800}.png` for
  `state` in `appearance`, `colour`, `shape`, `spacing`, `components` (one
  category each), `search` (query `row` filters the sidebar to Spacing and the
  rows to Row height), `collapsed` (Appearance section folded, preview still
  below) and `font125` (saved `font_scale: 1.25`; desktop shot-only override).
- Corner radius and font-scale shots from the earlier batch were replaced by
  the state set above: radius, font scale, border weight and the component
  styles are still covered by `tests/settings.rs` and `tokens::style_tests`.
- Compiled VEX panel (defect 13): desktop `docs/shots/vop-vex/vop-vex-{dark,light}-{1440x900,1280x800}.png`
  and browser `vop-vex-browser-{dark,light}-{1440x900,1280x800}.png`, rendered
  with `--ui-shot vop-vex` or the browser URL `?pane=vop-vex`.
- Settings at 150 % type (defect 17): `docs/shots/visual-system/settings-font150-{dark,light}-{1440x900,1280x800}.png`
  and browser `settings-font150-browser-{dark,light}-{1440x900,1280x800}.png`
  from `--ui-shot settings-font150` / `?pane=settings` with `font_scale: 1.5`.
- Polygon tools: `docs/shots/poly-tools/poly-tools-{dark,light}-{1440x900,1280x800}.png`
  and browser `poly-tools-browser-{dark,light}-{1440x900,1280x800}.png`.
- UV tools and distortion: `docs/shots/uv-tools/uv-tools-*.png`,
  `docs/shots/uv-distortion/uv-distortion-*.png` and their `-browser-` sets.
- Attribute Visualise: `docs/shots/attributes/attributes-*.png` and its
  `-browser-` set.
- Attribute SOPs, unwrap, UV noise, UDIM tiles and UV bake:
  `docs/shots/{attribute-ops,uv-unwrap,uv-noise,udim,uv-bake}/<scene>-{dark,light}-{1440x900,1280x800}.png`
  and browser `<scene>-browser-{dark,light}-{1440x900,1280x800}.png` from
  `--ui-shot <scene>` or `?pane=<scene>`.

The earlier items in this batch (tokens, typography, primitives) kept their own
shots under `docs/shots/visual-system/`: `tokens-main-*`, `type-main-*` and
`primitives-main-*` (desktop and browser, light and dark, 1440x900 and
1280x800).
