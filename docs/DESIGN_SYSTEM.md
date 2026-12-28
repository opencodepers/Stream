# Stream design system

How to build a screen or a control in Stream so it matches the rest of the
editor. `docs/THEME.md` is the reference for the token values; this file is
the working guide.

## The rules

1. **Read roles, never values.** Widgets read `theme::tokens_for(ui)` (or the
   `theme::` helpers). Only `src/tokens.rs` builds a colour; only `src/theme.rs`
   maps roles to egui and the kit. A guard test fails if any widget module
   contains a colour constructor or a six-digit hex literal.
2. **Use the primitive layer.** Panels call the helpers in `src/ui.rs`. Raw
   `egui::ComboBox`, `DragValue`, `TextEdit`, `checkbox` and
   `selectable_value` are not allowed in panels.
3. **Every control has every state.** Rest, hover, pressed, focus, disabled,
   selected and error where it applies. Focus is a 2 px `focus_ring`; disabled
   uses the disabled fill and `ink_disabled`.
4. **Density is a token, not a constant.** Heights, paddings and gaps come from
   the density scale or a Tier 3 token; never invent a row height.
5. **Numbers are tabular.** Counts, rows, values and readouts use the data
   roles (Inter Tabular); code, paths and expressions use the code role
   (JetBrains Mono).
6. **State never depends on colour alone.** Status shows a word or a value, a
   job pill carries its state label, and the selected table row has a leading
   bar and its text.
7. **Keyboard first.** Every action is reachable from the keyboard, focus is
   visible, Escape closes overlays, Enter or Space activates the focused
   button and table row.
8. **Prove it.** A new token pair goes into the contrast test; a new primitive
   gets a `ui::tests` kittest case and a row in the workbench.

## Type roles

Twelve roles cover every surface (values in `docs/THEME.md`):

| Use | Role | Face |
| --- | --- | --- |
| Specimen and empty-state titles | `Display` | Source Sans 3 Semibold |
| Window, dialog, drawer and panel titles | `Title` | Source Sans 3 Semibold |
| Card and section headings, pane header | `Heading` | Source Sans 3 Semibold |
| Compact section labels | `Section` | Source Sans 3 Semibold |
| Group overlines (`theme::overline`) | `Overline` | Inter Medium, upper case |
| Field labels, buttons, tabs, menu rows | `Label` | Source Sans 3 Medium |
| Paragraphs, help copy, values | `Body` | Source Sans 3 Regular |
| Metadata, captions, tooltips | `Caption` | Source Sans 3 Regular |
| Badges, pills, key chips, counts | `Micro` | Inter Medium |
| Table cells, numbers, readouts | `Data` | Inter Regular, tabular |
| Totals and emphasised numbers | `DataStrong` | Inter SemiBold, tabular |
| Code, paths, expressions | `Code` | JetBrains Mono |

- Ask `type_scale::rich(role, text)` for a `RichText` and add the colour, or
  `type_scale::font(role)` / `theme::data()` / `theme::code()` for a `FontId`.
- Truncate with `type_scale::elide(ctx, text, font, width)` inside controls and
  table cells, `elide_end` for fixed character slots, `middle_elide` for
  paths. Keep the full text in a tooltip.
- Sizes grow by 0.5 to 2 px from dense to comfortable; families and weights
  never change with density.

## Colour roles

- **Surfaces:** `canvas` (behind everything), `sunken` (wells, inputs, tracks,
  logs), `surface` (panels), `raised` (controls, active tabs), `overlay`
  (menus, flyouts, dialogs, toasts, tooltips), `hover`, `pressed`,
  `selection`. Pick the surface by level, not by taste.
- **Ink:** `ink` for data and values, `ink_secondary` for labels,
  `ink_muted` for metadata, `ink_disabled`, `on_accent` on filled accent.
- **Lines:** `border_subtle` for hairlines and dividers, `border_strong` for
  control outlines and overlay edges, `focus_ring` for focus.
- **Accent:** one primary action per region. `accent` is the fill;
  `accent_text` is the readable accent for text and focus; `accent_wash` for
  selection washes.
- **Status:** `success`, `warning`, `danger`, `info`, `neutral`, each with
  `ink`, `wash` and `line`. Use them for state, never for decoration.
- **Spectrum:** eight category hues (Violet, Blue, Cyan, Green, Amber, Orange,
  Rose, Magenta) for node families, socket types and data groups. The
  twelve colour-field presets use them.
- **Elevation:** overlays get the `flyout`, `drawer`, `dialog` or `toast`
  shadow; docked panels use hairlines and no shadow.

## Density

| Step | Control | Row | Use |
| --- | --- | --- | --- |
| Dense | 22 px | 24 px | The editor workspace (default): panels, tables, forms in docks |
| Comfortable | 28 px | 30 px | Dialog-sized forms, touch-leaning layouts, the workbench comparison |

Stream's dense step installs the kit's Compact metrics. Set the whole app with
`theme::set_density(Density::Comfortable)`; the desktop `--density comfortable`
flag does this before the shot. Primitives read the density from
`tokens_for(ui)`, so a kit theme scope (`opencodepers_ui::scope`) changes them
together with the kit widgets.

## Picking a primitive

| Need | Use | Tier 3 group |
| --- | --- | --- |
| Single-line text | `ui::text_input`, `ui::text_input_sized` (hint, width, error) | `input` |
| Code or notes | `ui::code_editor`, `ui::prose_editor` | `input` |
| A number, fixed width | `ui::number_f64`, `ui::number_f32` | kit `NumberInput` |
| A bounded number with minus/plus | `ui::stepper` | `stepper` |
| A value with a track and value box | `ui::slider_value` | `slider` |
| One of a list | `ui::select` (searchable above seven options) | `select` |
| On/off | `ui::check` for forms, `ui::switch` for settings that apply at once | `checkbox`, `switch` |
| One of a few, all visible | `ui::radio_group` (vertical or horizontal) | `radio` |
| One of a few, compact mode switch | `ui::segmented` | `segmented` |
| Label plus control | `ui::property_grid` + `ui::property_row` + `ui::property_note` | `property` |
| Tabular records | `ui::table` with `ui::Column`, `TableOut`; `ui::column_widths` | `table` |
| State word | `ui::badge` (six tones) | `badge` |
| State word with a dot, longer runs | `ui::pill` | `pill` |
| Shortcut | `ui::kbd` | `micro` role |
| Dividers | `ui::separator`, `ui::separator_vertical` | `border_subtle` |
| Colour | `ui::color_field` (swatch, hex, R/G/B, presets) | `color` |
| Multi-stop colour ramp | `ui::gradient_editor` (2 to 8 stops, keyboard) | `gradient` |
| Nothing selected | `ui::empty_state` (title, caption, optional action) | `display`, `body`, `button` |
| Busy | `ui::loading_state` (spinner and label) | kit spinner |
| Path | `ui::path_label` (middle elision) | `code` role |
| Summary row | `ui::status_line` | `caption`, `data` |
| Slide-over form | `ui::drawer` (right, scrim, Escape) | `drawer` |
| Anchored panel | `ui::flyout` | `flyout` |
| Modal form | `ui::dialog` + `ui::dialog_buttons` | `dialog` |
| Destructive yes/no | `ui::confirm_dialog` | `dialog` |
| Notification | `Toasts::push` from the app; optional action and timer | `toast` |
| Tooltip | `.tooltip("…")` from the kit extension | `tooltip` |
| Read-only generated code | `panes.rs::vop_vex_panel` (VOP "Compile to VEX": sunken frame, `code` role, Copy) | `kit.control`, `toolbar.pad`, `semantic` |

Kit widgets (buttons, tabs, progress, spinner, banner, splitter, menu rows,
context menus, icon buttons) keep their behaviour and read the Stream palette.

## Layout patterns

- **Panel header:** `Heading` title on the left, `Body` muted subtitle, dense
  controls on the right; then `ui::separator`. The pane keeps
  `components.toolbar.pad` on all four sides, and the title, subtitle and
  right-hand controls share one centre line (the segmented bar sets the row
  height through `theme::segmented_height`).
- **Property form:** `ui::property_grid` with `ui::property_row` per setting.
  Rows stack the label above the control when the pane is narrower than
  `label_col + control_min` (92 + 140 px at dense).
- **List or table:** header row uses the micro role, cells the data role;
  numbers right-align (`Column::right()`). The table fills the pane width and
  scrolls inside a fixed `max_height`.
- **Toolbar:** `ui::pill` for state, `ui::badge` for chunk or item state,
  `Button::primary` for the one main action, `Button::subtle` for the rest,
  `Button::destructive` only for delete or cancel that loses work. Every
  toolbar and button row uses `components.toolbar.gap` between items; no
  one-off gaps.
- **Empty, loading, error:** show `ui::empty_state` when there is nothing to
  list; `ui::loading_state` while work runs; `ui::property_note(.., true)` under
  the failing field. A failed action pushes a Danger toast.

## Overlays and layers

Layers follow `tokens::z`: dock 10, sticky 20, drawer 30, flyout 40, dialog 50,
toast 60, tooltip 70. Drawer, dialog and confirm dim the workspace with
`scrim`; a flyout does not. Escape, a click outside, the close button or a
backdrop click closes them and clears the `open` flag the caller passes in.

`ui::dialog` wraps the kit `Modal`, takes the dialog tokens and returns the
body's result; `ui::dialog_buttons` gives the right-aligned footer with the
confirm button on the right and Cancel on the left. `ui::confirm_dialog`
returns `Some(true)` on confirm and `Some(false)` on cancel, Escape or close.

## Motion

Hover and press: `motion::FAST` (0.08 s). Popups and toggles: `motion::BASE`
(0.14 s). Drawer and dialog: `motion::SLOW` (0.24 s). Curves are `STANDARD`,
`EXIT` and `LINEAR` in `tokens::motion`. With reduced motion on, state changes
snap.

## Keyboard map for the primitives

| Primitive | Keys |
| --- | --- |
| Buttons, checks, radios, switches | Tab to focus, Enter or Space to activate |
| Text, number, select, code editors | Tab in, Tab out; Escape closes select menus |
| Slider value box | Click or focus the box, type a value, Enter commits |
| Stepper | Focus the value box and type; minus and plus step by the token step and clamp to the range |
| Table | Tab or click focuses a row; Up/Down/Home/End move; Enter or Space activate; Tab leaves; header click sorts |
| Colour hex field | Type `#RGB` or `#RRGGBB`; a complete value applies at once; Escape closes the popup |
| Gradient bar | Left/Right move the selected stop 1 % (Shift 5 %), Home/End jump to the ends, Insert or Enter adds a stop after the selected one, Delete or Backspace removes it |
| Drawer, flyout, dialogs | Escape closes or cancels; Enter or Space presses the focused button |
| Toasts | Tab to Dismiss or the action button; hover pauses the timer |

## Adding a control or a screen

1. Pick the existing primitive. If none fits, add a Tier 3 token group in
   `src/tokens.rs` for the new primitive and fill it from Tier 2 in
   `components()`; add its contrast pairs to `tokens::tests`.
2. Implement the primitive in `src/ui.rs` using `tokens_for(ui)` and the
   `type_scale` roles. Add a `ui::tests` kittest case for its interaction and
   keyboard behaviour.
3. Add a row to the workbench specimen (`src/workbench.rs`) with its states:
   rest, hover is checked by eye, focus, disabled and error where it applies.
4. Render the workbench in light and dark at dense and comfortable, add the
   matching contrast pairs if the primitive has new text/background pairs, and
   record any defect and its fix in `docs/AUDIT.md`.
5. Run `cargo fmt --all --check`, `cargo clippy --locked --all-targets`,
   `cargo test --locked --all-targets`, the wasm check and the web build.

## Workbench

The component workbench is a real pane (Windows → Workbench) and a docs shot:

```
stream --ui-shot workbench docs/shots/visual-system/workbench-dark-1440x900.png \
  --size 1440x900 --theme dark
stream --ui-shot workbench workbench-comfortable-dark-1440x900.png \
  --size 1440x900 --theme dark --density comfortable
```

In the browser, `index.html?pane=workbench` opens the same specimen. The
workbench header switches theme (Dark/Light) and density (Dense/Comfortable);
every control in it is live. It shows the twelve type roles, surface chips, ink
and accent swatches with hex values, status and spectrum swatches, buttons,
badges, pills and key chips, single-line, error, code and prose editors, the
select, number, stepper, slider, check, switch, radio, segmented and disabled
states, the property grid, the table, the gradient editor, the drawer, flyout,
dialog, confirm dialog and toast triggers, the colour field, and the empty,
loading and status states. Its spacing comes from `components.toolbar`: `gap`
between items in every toolbar and button row, `pad` on all sides of the pane
and its control groups, and `row` for the type and swatch lists so they match
the table rows; a guard test refuses numeric spacing literals in
`src/workbench.rs`. Its audit is in `docs/AUDIT.md`.

## Settings screen

The Settings screen (`Pane::Settings`: File → Settings…, Windows → Settings,
the Settings button in the Workbench header, `--ui-shot settings`, browser
`?pane=settings`) shows a live two-row settings band above a compact preview
of the component workbench. The band edits the settings live:

- **Workspace:** Theme (System / Light / Dark), Density (Dense / Comfortable),
  Font scale (75–150 %, step 5) and Accent colour (the shared colour field:
  hex, RGB and the Full Spectrum presets).
- **Components:** Gap (1–12), Pad (2–16), Row (18–40, step 2), Control
  (18–40, step 2) and Radius (0–16).

Every control writes the token overrides (`components.toolbar`, the density
scale, Tier 3 radii, the derived accent family and the type scale), saves, and
reinstalls the theme at once; Reset to defaults clears every override and
returns to dark, dense. The accent derives its own hover, pressed, wash,
`on_accent` and `accent_text` shades with WCAG AA on every surface. Desktop
saves version 1 JSON to `STREAM_SETTINGS_DIR/settings.json`, else
`~/.stream/settings.json`; the browser saves the same JSON in `localStorage`
under `stream.settings`. An older, newer, broken or out-of-range file falls
back to the defaults with a message in the status bar and in the Settings band.
Do not add a one-off setting in a pane: add the override to `tokens::Overrides`
and a control to the band so the tokens stay the source of truth. Keep the
band to two rows and every setting visible; tighten the spacing around it
(the hairline uses an S1 space on each side) rather than dropping a control.
The Settings preview is the compact form of the Workbench specimen so the
whole screen fits without a scroll at dense 1280x800 and comfortable
1440x900 at 100 % and 125 % type: Surfaces, six type roles (display, title,
heading, body, caption, code), States (loading and disabled check), Ink and
accent, Status, a one-row Spectrum strip, Badges, pills and keys (Done,
Paused, Failed, Info; Running, Blocked; Ctrl and S keys), Text and code (two
inputs, error note, two-line VEX editor), Overlays and toasts (Drawer, Dialog,
Confirm), Buttons, a three-row Property grid and a two-row Table. The full
specimen (twelve type roles, empty state, gradient editor, prose editor,
Selection block, three-row table, full overlay rows with path and status
line) stays on the Workbench screen. Corner
radius reaches every kit widget too: Stream vendors the pinned kit
(`vendor/opencodepers-ui`, patched from `6c3377b`) and installs it with the
Tier 3 control radius and the derived overlay radius (base + 2), so buttons,
inputs, selects, checkboxes, segmented bars, modals and other kit widgets
reshape with the slider; radius 0 gives square controls, radius 16 rounds
them, and key chips stay at 2 px. Font scale reaches everything that carries
text: the twelve type roles, kit text and icon metrics, the raw font helpers,
icons, badge and pill geometry, and the chrome bar heights
(`components.bars`); each metric is clamped against the control height and
text line so nothing clips at 75 % or 150 %. Limits of the theme layer: no
CSS export, and no high-contrast mode beyond the light and dark palettes.
Shots: `docs/shots/visual-system/settings-{dark,light}-{1440x900,1280x800}.png`,
`settings-browser-{dark,light}-{1440x900,1280x800}.png`,
`settings-comfortable[-browser]-{dark,light}-1440x900.png`,
`settings-dense125[-browser]-{dark,light}-1280x800.png`,
`settings-comfortable125[-browser]-{dark,light}-1440x900.png`,
`settings-radius{0,16}[-browser]-{dark,light}-{1440x900,1280x800}.png` and
`settings-font{75,150}[-browser]-{dark,light}-{1440x900,1280x800}.png`. Tests: `settings::tests` (JSON
round trip, ranges, old/broken fallback, atomic file save),
`tokens::tests` (`default_overrides_equal_the_plain_tokens`,
`overrides_write_tier_two_and_tier_three_values`,
`custom_accents_stay_legible_in_both_themes`) and `tests/settings.rs` (the
rendered pane proves every changed setting reaches the painted shapes, and
`settings_fits_without_a_scroll_at_dense_1280x800_and_comfortable_1440x900`
measures the preview content, viewport and every setting and section at the
four size, density and type combinations).

## VOP compiled source panel

The VOP Network pane's **Compile to VEX** toolbar button toggles a read-only
panel above the Result section. It compiles the selected node's graph with the
same `Graph::compile_vex(Target::Geometry, bind)` call the cook uses and draws
the source in the `code` type role inside a `semantic.sunken` frame with a
`border_subtle` hairline, a `components.kit.control` corner radius, a
`components.toolbar.pad` inner margin and a scroll area capped at 14 code lines.
A summary line under the header shows the node count, output names, bind and
line count (truncated with a tooltip in a narrow dock); **Copy**
(the kit subtle button) puts the exact source on the clipboard and shows a
`Copied` note for 1.5 seconds. A compile error replaces the frame with a
`semantic.danger.wash` frame and prints `Node {id} ({kind}): {message}` (with
the node name in quotes when set), without a Copy button. The button reads
**Hide VEX** while open; selecting another node or leaving the pane closes the
panel. No new tokens were added: light and dark both read the existing semantic
and component roles.

All 45 VOP node kinds compile to VEX; no node falls back to a separate
interpreter, and the VOP cook runs the compiled VEX through the shared VEX
engine. Errors name the node: unknown kind, unwired Output, cycle, Subnetwork
without an inner graph or Sub Output, and Texture with an empty path.

Tests: `vop::tests::compiled_vex_matches_the_vop_cook_on_the_same_geometry`
(20-node network, `vop::run` against `vex::run_mode(program.source(), ...)`
within 1e-5), `vop::tests::compile_errors_name_the_node_that_cannot_compile`,
`panes::tests::vop_vex_panel_shows_source_copies_it_and_names_a_failing_node`
(CopyText command and error line), `app::tests::compile_to_vex_button_opens_the_read_only_panel_and_copy_copies_the_source`
(toolbar button in the full workspace), and `uishot`'s
`every_pane_draws_at_two_sizes` includes `vop-vex`. Shots:
`docs/shots/vop-vex/vop-vex-{dark,light}-{1440x900,1280x800}.png` and
`vop-vex-browser-{dark,light}-{1440x900,1280x800}.png`; in the browser
`?pane=vop` opens the scene with the panel closed and `?pane=vop-vex` with it
open.
