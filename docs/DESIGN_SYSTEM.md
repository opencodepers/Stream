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
stream --ui-shot workbench-gallery docs/shots/visual-system/workbench-dark-1440x900.png \
  --size 1440x900 --theme dark
stream --ui-shot workbench gallery-window.png \
  --size 1440x900 --theme dark
```

`--ui-shot workbench` still renders the full workspace window with the
Workbench pane docked; `--ui-shot workbench-gallery` renders the pane alone,
which is how the docs gallery shots are made. In the browser,
`index.html?pane=workbench` opens the same pane.

The pane has the same slim header as Settings: the title "Workbench" and one
Settings button. Nothing else belongs in that header: theme, density, control
size and component styles are edited in Settings, not duplicated here. The
gallery groups every specimen under shared collapsible section headers (chevron
plus heading, one thin rule, open by default; click the header to fold it):

- **Colour** — Surfaces chips; Ink and accent swatches; Status swatches;
  Spectrum swatches; the gradient editor; the colour field.
- **Typography** — all twelve roles, four per cell.
- **Inputs** — text and error inputs with the error note; VEX code editor;
  prose note editor.
- **Controls** — selection property grid (select, number, stepper, slider);
  flags (check, switch, radio, segmented, disabled check); token action
  buttons (Apply, Reset, Delete, Disabled).
- **Data** — property grid; table; path label and status line.
- **Feedback** — empty and loading states; badges, pills and key chips;
  overlay triggers (drawer, flyout, dialog, confirm) and toast triggers.

Each group is one even three-column grid: every cell has the same width,
`(available width − 2 × gutter) / 3`, with one gutter token (two
`components.toolbar.gap`) between cells and between rows. Cells separate by
spacing and the section rule; there are no boxes or outlines around them.
Colours, sizes and radii come only from the Full Spectrum tokens, and a guard
test refuses numeric spacing literals in `src/workbench.rs`. The action
buttons are drawn by `ui::action_button` from `components.button`, `t.border`,
`semantic.accent_text` and the active button style, so a Settings change to
control height, radius, border weight, accent or button style shows here.

## Settings screen

The Settings screen (`Pane::Settings`: File → Settings…, Windows → Settings,
the Settings button in the Workbench header, `--ui-shot settings`, browser
`?pane=settings`) follows the layout of a workstation Project Settings dialog:

- **Title bar:** slim, with "Stream Settings" on the left and Reset to
  defaults on the right. Fill and rule come from `components.header` (the
  Panel header style setting).
- **Sidebar:** narrow, single-line categories, active item highlighted with
  `semantic.selection`: Appearance, Colour, Shape, Spacing, Components.
- **Right column:** search field at the top (filters the sidebar categories
  and the rows below), the selected category as a collapsible heading, its
  rows, then the Live preview section (also collapsible). Only this column
  scrolls; the title bar and sidebar stay fixed and the window frame never
  scrolls.
- **Rows:** label and one short help line on the left, control on the right
  in the shared control column, so every control ends on the same right edge.
  One help line only where it helps; a row without a control has no job and
  is removed.

| Category | Rows |
| --- | --- |
| Appearance | Theme (System / Light / Dark), Density (Dense / Comfortable), Font scale (75–150 %, step 5) |
| Colour | Accent, Success, Warning, Danger, Info (the shared colour field: hex, RGB and Full Spectrum presets, with the resolved hex shown beside it) |
| Shape | Corner radius (0–16), Border weight (1–3 px, step 0.5) |
| Spacing | Toolbar gap (1–12), Toolbar pad (2–16), Row height (18–40, step 2), Control height (18–40, step 2) |
| Components | Button (Solid / Outline / Soft), Toggle (Switch / Checkbox), Tag (Soft / Solid / Outline), Panel header (Bar / Rule / Plain) |

Every control writes the token overrides, saves, and reinstalls the theme at
once; Reset to defaults clears every override and returns to dark, dense. A
custom accent derives its hover, pressed, wash, `on_accent` and `accent_text`
shades, and a custom status colour derives its legible ink and wash while
keeping the picked hue as the line, all with WCAG AA on every surface. Desktop
saves version 1 JSON to `STREAM_SETTINGS_DIR/settings.json`, else
`~/.stream/settings.json`; the browser saves the same JSON in `localStorage`
under `stream.settings`. Default values are left out of the file (the default
JSON is still `{"version":1,"theme":"dark","density":"dense"}`) and old files
load unchanged. An older, newer, broken or out-of-range file falls back to the
defaults with a message in the status bar and in the Settings status row at
the top of the right column.

Do not add a one-off setting in a pane, and do not add a label or a control
without a job: add the override to `tokens::Overrides`, a row to the category
that owns it, and a real component to the Live preview when the change needs
to be visible there. Keep all controls on the shared right edge and the
layout free of scattered decoration. Corner radius reaches every kit widget
too: Stream vendors the pinned kit (`vendor/opencodepers-ui`, patched from
`6c3377b`) and installs it with the Tier 3 control radius and the derived
overlay radius (base + 2), so buttons, inputs, selects, checkboxes, segmented
bars, modals and other kit widgets reshape with the setting; radius 0 gives
square controls, radius 16 rounds them, and key chips stay at 2 px. Border
weight and the button, toggle, tag and panel-header styles reach Stream tokens
and token-drawn widgets (`ui::action_button`, `ui::switch`, badges, pills and
the slim header); the kit public API is unchanged. Font scale reaches
everything that carries text: the twelve type roles, kit text and icon
metrics, the raw font helpers, icons, badge and pill geometry, and the chrome
bar heights (`components.bars`); each metric is clamped against the control
height and text line so nothing clips at 75 % or 150 %. Limits of the theme
layer: no CSS export, and no high-contrast mode beyond the light and dark
palettes.

Shots: `docs/shots/visual-system/settings-<state>-<theme>-<WxH>.png` and
`settings-<state>-browser-<theme>-<WxH>.png` for `state` in `appearance`,
`colour`, `shape`, `spacing`, `components`, `search`, `collapsed` and
`font125` (`font125` is saved settings with `font_scale: 1.25`), at
`1440x900` and `1280x800` in `dark` and `light`. Workbench:
`workbench-{dark,light}-{1440x900,1280x800}.png` and
`workbench-browser-{dark,light}-{1440x900,1280x800}.png`. Tests:
`settings::tests` (JSON round trip, ranges, old/broken fallback, atomic file
save), `tokens::tests` and `tokens::style_tests` (default overrides equal the
plain tokens, status derivation legibility, button, tag and header styles,
border clamp), `workbench::tests` (sidebar switching, collapsing, search
filtering, the shared control edge, the even gallery grid, the spacing guard)
and `tests/settings.rs` (`changed_settings_reach_the_rendered_settings_pane_and_survive_a_restart`,
`settings_frame_stays_fixed_while_the_right_pane_scrolls`).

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
