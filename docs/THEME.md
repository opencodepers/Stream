# Stream theme and tokens

Stream's visual system is one token engine in `src/tokens.rs` and one thin
adapter in `src/theme.rs`. Every colour, radius, spacing step, z-layer, motion
duration and component measurement comes from those two files. Widgets in
`src/panes.rs`, `src/app.rs`, `src/nodes.rs`, `src/network.rs`, `src/panels.rs`
and `src/ui.rs` never hard-code a colour; a guard test fails the build if one
does.

The same engine drives the desktop build and the browser build. Light and dark
are the same tokens resolved for two modes; only the semantic colours change.
Spacing, radii, control heights and behaviour never differ by mode. Stream's
domain accents (node family, socket type, job state) use the Full Spectrum
hues; they do not change geometry or behaviour.

Screenshots of the themed workspace are in
`docs/shots/visual-system/`: desktop `tokens-main-{dark,light}-{1440x900,1280x800}.png`
and browser `tokens-main-browser-{dark,light}-{1440x900,1280x800}.png`.

## Three tiers

| Tier | Where | Who reads it | What it holds |
| --- | --- | --- | --- |
| 1. Core scales | `tokens.rs`: `NEUTRAL`, `Ramp`s (`VIOLET` … `RED`), `space`, `radius`, `z`, `motion`, `stroke`, `Dense`, `DensityScale` | Tier 2 only | Raw values with no meaning attached |
| 2. Semantic roles | `tokens.rs`: `Semantic` via `tokens(mode, density).semantic` | `theme.rs`, Tier 3, widgets that need a role | What a colour or size means: surface, ink, border, focus, status, spectrum, elevation, density |
| 3. Component tokens | `tokens.rs`: `Components` via `tokens(mode, density).components` | Primitives in `ui.rs`, kit adapters, the workbench | Per-primitive geometry and state colours derived from Tier 2 and the density scale |

Tier 1 may not be read by a widget for colour. Tier 3 may not invent a hex
value; every field is filled from Tier 2 in `components(&Semantic)`. To change
a shade, change the ramp or the role; to change a control's height, change the
density scale; to change one primitive, change its component group.

## Tier 1: core scales

### Neutral ramp

One neutral scale, dark step 0 to light step 17, shared by both modes.

| Step | Hex | Step | Hex | Step | Hex |
| --- | --- | --- | --- | --- | --- |
| 0 | `#08090B` | 6 | `#2A313A` | 12 | `#D8DCE2` |
| 1 | `#0D0F12` | 7 | `#333B46` | 13 | `#E1E4E8` |
| 2 | `#12151A` | 8 | `#46505D` | 14 | `#E8EAED` |
| 3 | `#171B21` | 9 | `#606C7C` | 15 | `#F1F2F4` |
| 4 | `#1D2229` | 10 | `#748192` | 16 | `#F8F9FA` |
| 5 | `#232930` | 11 | `#C9CFD6` | 17 | `#FFFFFF` |

Dark surfaces use steps 1–6 and border subtle 7; light surfaces use steps
12–17 and border subtle 12. Step 10 is the strong outline in both modes, so a
control edge keeps 3:1 on every surface in light and dark.

### Spacing, radii, z-layers, motion and strokes

| Scale | Values (px) |
| --- | --- |
| Space (`space::SCALE`) | 0, 2, 4, 6, 8, 12, 16, 20, 24, 32 |
| Radius | xs 2 (bars, keyframes), sm 4 (controls, tabs), md 6 (menus, nodes), lg 8 (drawers, dialogs) |
| Stroke | hairline 1.0, emphasis 1.5, focus ring 2.0 |
| Z layers | base 0, dock 10, sticky 20, drawer 30, flyout 40, dialog 50, toast 60, tooltip 70 |
| Motion | fast 0.08 s (hover, press, focus), base 0.14 s (popup, toggle), slow 0.24 s (drawer, dialog) |
| Motion curves | standard `cubic-bezier(0.2, 0, 0, 1)`, exit `cubic-bezier(0.4, 0, 1, 1)`, linear |

Reduced motion snaps hover and state changes to zero through the kit's
`reduced_motion` flag.

`Tokens.border` is the live hairline width: `Overrides.border_weight` clamps it
to 1–3 px (default `stroke::HAIRLINE`). Stream-drawn strokes read it — rules,
badges, pills, chips, inputs, table rules, overlay outlines, colour swatches,
the token action buttons (`ui::action_button`), and the Workbench and Settings
rules. Kit widgets keep the kit's own stroke widths; the kit's public API is
unchanged in this batch.

### Density

Two densities, both on integer pixels. Dense is the default editor rhythm;
comfortable is for dialogs, forms and the workbench comparison.

| Token | Dense | Comfortable |
| --- | --- | --- |
| Control height (buttons, inputs, selects, sliders, checkbox/radio hit, switch hit) | 22 | 28 |
| Row height / table row | 24 | 30 |
| Horizontal control padding | 8 | 10 |
| Gap between controls | 4 | 6 |
| Panel padding | 7 | 10 |
| Icon box | 13 | 14 |
| Tab height | 25 | 31 |
| Section header | 23 | 29 |
| Property label column | 92 | 104 |
| Toggle track | 24 × 13, thumb 11 | 28 × 15, thumb 13 |
| Checkbox / radio box | 14 | 16 |
| Table header | 22 | 28 |
| Menu row | 22 | 28 |
| Slider track / thumb | 4 / 12 | 4 / 14 |

These numbers mirror the shared OpenCodePers UI kit (`opencodepers-ui`, pinned
at commit `6c3377b`): Stream's dense step installs the kit's Compact metrics
and its comfortable step the kit's Comfortable metrics. A test checks every
shared metric so the two products cannot drift apart.

`components.toolbar` maps the shared spacing values for the workspace chrome
and the workbench: `gap` is the gap between controls (4 / 6), `pad` is the
equal padding on all sides of a pane, header or control group (7 / 10), and
`row` is the list row height (24 / 30), the same height the table uses.
`theme::apply_for(ctx, mode, density)` installs one mode and density for
offscreen renders and tests.

### Live settings (the Settings screen)

The Settings screen (`Pane::Settings`: File → Settings…, Windows → Settings,
the Settings button in the Workbench header, the `settings` shot, or
`?pane=settings` in the browser) shows the whole component workbench as the
settings view. A two-row settings band above the same four specimen columns
edits every setting live, with Reset to defaults in the header:

| Setting | Writes | Reaches |
| --- | --- | --- |
| Theme (System / Light / Dark) | `ThemeChoice`; System resolves through egui's `system_theme()` (OS scheme on desktop, `prefers-color-scheme` in the browser) and is rechecked each frame | The mode of every token tier, the kit theme and egui visuals |
| Density (Dense / Comfortable) | `tokens::Density` | The density scale, type scale and kit metrics |
| Toolbar gap | `Semantic.scale.gap` | `components.toolbar.gap` and the kit metrics `gap` |
| Toolbar pad | `Semantic.scale.panel_pad` | `components.toolbar.pad` and the kit metrics `panel_pad` |
| Row height | `Semantic.scale.row` and `table_row` | `toolbar.row`, `table.row` and `property.row` |
| Control height | `Semantic.scale.control` | Button, input, select, segmented, check, radio, switch, slider and colour swatch heights; kit metrics `control` |
| Corner radius | Tier 3 radius fields | Base radius for buttons, inputs, selects, steppers, segmented bars, tabs, colour fields, gradients, badges and checkboxes; kit controls read `components.kit.control` (= base) and kit overlays (modals, popup frames, egui windows) read `components.kit.overlay` (= base + 2); flyouts, tooltips and toasts add 2; drawers and dialogs add 4; pills, switches and progress bars stay fully rounded; egui visuals follow |
| Border weight (1–3 px, step 0.5) | `Tokens.border` | Every Stream-drawn hairline and outline: rules, badges, pills, chips, inputs, table rules, drawer, flyout, toast and dialog outlines, colour swatches and the token action buttons (`ui::action_button`); kit widgets keep kit strokes |
| Success, Warning, Danger, Info (`#RRGGBB`) | One status ramp in Tier 2 | The picked colour becomes `line`; `wash` mixes it into the surface (`mix(base, surface, 0.78)` dark, `mix(base, raised, 0.86)` light); `ink` stays the pick when it reads at 4.5:1 on every surface and on its own wash, else it steps towards white (dark) or black (light) until it does. Badges, pills, status swatches, toasts and nodes read the derived ramp |
| Button style (Solid / Outline / Soft) | Primary `ButtonTokens` | Solid (default) keeps the accent fill; Outline uses `raised` / `hover` / `pressed` with `accent_text` ink and draws an outline in `t.border`; Soft uses `accent_wash` with `accent_text` ink and mixed hover and pressed fills. Secondary, destructive and ghost buttons do not change |
| Toggle style (Switch / Checkbox) | `ui::switch` | Switch (default) draws the kit `Toggle`; Checkbox draws the kit `Checkbox`. Property rows, the Settings preview and the Workbench use the chosen form |
| Tag style (Soft / Solid / Outline) | `components.badge` and `components.pill` | Soft (default) keeps each tone's wash, line and ink; Solid fills the tone with its ink and prints `canvas` ink on it; Outline paints the plain `surface` with the tone ink and line. Pills restyle with badges |
| Panel header style (Bar / Rule / Plain) | `components.header` | Bar (default) fills the slim Settings and Workbench header with `sunken` and draws a `border_subtle` rule; Rule keeps the rule and drops the fill; Plain drops both |
| Accent colour | The accent family in Tier 2 | `accent`, `accent_hover`, `accent_pressed`, `accent_wash`, `selection`, `focus_ring`, `accent_text`, `on_accent` |
| Font scale | The `TypeScale` roles | All twelve roles (sizes snap to 0.5 px, line heights to whole pixels, never less than size + 2 px), the kit text and icon metrics, the raw `theme::regular` / `medium` / `semibold` / `mono` sizes, icons (`DensityScale.icon`), badge and pill heights/pad/dot, and the chrome bar heights (`components.bars`: menu, shelf tabs, shelf cell and icon, pane toolbar, status, timeline and its transport row). Each metric clamps against the content it holds (control height, icon, text line) so nothing clips at 75 % or 150 % |

`src/tokens.rs` keeps the defaults: `tokens_with(mode, density, &Overrides)`
applies an `Overrides` record on top, and `Overrides::default()` gives exactly
the same tokens as `tokens(mode, density)`. Overrides never touch widget code;
they write Tier 2 sizes and rebuild Tier 3 from them. A custom accent derives
hover and pressed shades, a wash mixed from the accent and the surface, an
`on_accent` that picks black or white (whichever reads better on the fill) and
an `accent_text` that steps towards white in dark mode or black in light mode
until it reaches 4.5:1 on every surface and on its own wash; the destructive
button label stays white on the fixed danger fill.

`src/settings.rs` stores the choices as version 1 JSON:
`{"version":1,"theme":"dark","density":"dense"}` plus only the overrides in
use (`toolbar_gap`, `toolbar_pad`, `row_height`, `control_height`,
`corner_radius`, `accent`, `success`, `warning`, `danger` and `info` as
`#RRGGBB`, `font_scale`, `border_weight`, `button_style`, `toggle_style`,
`tag_style`, `panel_header_style`). Every new key is optional and a default
style is skipped, so the default file is still
`{"version":1,"theme":"dark","density":"dense"}` and old files load unchanged.
Desktop writes
`STREAM_SETTINGS_DIR/settings.json`, else `~/.stream/settings.json`, through a
temp file and a rename; the browser writes the same JSON to `localStorage`
under `stream.settings`. `settings::load_startup` runs before the first frame
(desktop `main.rs`, browser `web.rs`); a missing file is the defaults with no
message. A file with no version, another version, invalid JSON, a damaged
shape or an out-of-range value falls back to the defaults and carries a clear
message shown as a status-bar warning and in a banner at the top of the
Settings band until the next successful save. A value equal to the active
density's default is stored as no override, so it follows the density again;
Reset clears every override, returns to dark and dense, saves, and applies.
`theme::tokens()`, `theme::tokens_for(ui)`, `kit_theme_for` and `apply_for`
read the active overrides, so the kit theme, egui styles and every Stream
primitive follow in the next frame. The workbench Theme button, the Display
menu and Ctrl+Shift+T flip to the opposite explicit theme and persist it.

The shared kit is vendored at `vendor/opencodepers-ui` (a copy of the pinned
commit `6c3377b`; see `vendor/opencodepers-ui/PATCHES.md`). Its theme carries
`radius` and `overlay_radius`, so every kit widget follows the Slider:
buttons, inputs, selects, checkboxes, segmented bars, tabs, menus, tooltips,
popup frames and modals paint the Tier 3 tokens instead of fixed 4 px / 6 px
constants. Radius 0 gives square controls; radius 16 rounds them. The modal and
other overlays use the derived overlay token (base + 2), so they are 2 px at
radius 0 and 18 px at radius 16. Key chips (`ui::kbd`) stay at 2 px
(`radius::XS`).

The chrome bar heights live in Tier 3 as `components.bars` (`BarTokens`):
the dense base plus the density control delta (menu 24, shelf tabs 26, shelf
44, pane toolbar 28, status 24, timeline 84, shelf cell 40, shelf icon 20,
timeline transport row 32 at dense 100 %; the comfortable menu is 30 px),
scaled by the font factor and clamped so each bar holds its tallest content:
controls in the menu bar, control-height tab and toolbar buttons, a shelf tool
cell, the caption line in the status bar, and the transport row plus ruler in
the timeline. The menu bar draws its workspace switch with
`theme::compact_segmented` at the bar's inner height instead of the kit
`Segmented`, so at 100 % the dense menu bar is 24 px tall (30 px comfortable)
and the switch no longer clips. At 150 % the bars grow by about 1.5x (menu 36,
shelf tabs 39, shelf 66, toolbar 42, status 36, timeline 126 at dense; 45 px
menu comfortable); at 75 % they clamp to the content floor instead of
shrinking under their buttons. Icons clamp to `control - 6` (16 px in a 22 px
dense control, 22 px in a 28 px comfortable control), badges clamp to the
micro line + 6 px (18 -> 27 px, 14 px at 75 %) and pills likewise (20 -> 30 px,
15 px at 75 %).

Settings layout: the screen follows a workstation Project Settings reference.
A slim title bar holds "Stream Settings" on the left and Reset to defaults on
the right, filled and ruled by `components.header`. A narrow sidebar (2.25 ×
`scale.label_col`) lists the five single-line categories (Appearance, Colour,
Shape, Spacing, Components) with a `selection` highlight on the active item.
The right column starts with the search field, which filters both the sidebar
categories and the rows below, then the selected category heading and its rows
in the shared collapsible section header (chevron plus heading, one thin rule,
open by default), then the Live preview section. At 150 % type with a live
preview open, the right column splits into the settings rows on the left
(about 40 % of the width) and the Live preview in a three-column grid on the
right, so a 1280x800 window needs no vertical scroll. Every row has its label and
one short caption help line on the left and its control in the shared control
column (2.5 × `scale.label_col`) on the right; all controls end on the same
right edge, and the control block pins right while laying its children left to
right so steppers keep their `- value +` order. The right column owns the only
`ScrollArea`; the title bar and sidebar stay fixed and the window frame never
scrolls (`workbench::settings_fit` records the right pane content and viewport
size). `tests/settings.rs::settings_frame_stays_fixed_while_the_right_pane_scrolls`
checks the title bar and sidebar at dense 1280x800 and comfortable 1440x900 at
100 % and 125 % type, and proves the right pane scrolls on its own in a short
pane while the title and sidebar stay at the top.
`changed_settings_reach_the_rendered_settings_pane_and_survive_a_restart`
checks that every changed setting (pad, gap, row, control, radius, border
weight, accent and status colours, button, tag and header styles, theme, font
scale) reaches painted shapes; `workbench::tests` covers sidebar switching,
collapsing a category and the preview, search filtering, the shared control
edge and the fixed title bar. The Live preview section shows real components
for the current tokens in the same three-column grid: buttons, a field with
toggle and check and select, tags and keys, colour swatches, three type roles
and a sample panel header.

The Workbench gallery uses the same collapsible section header and one even
three-column grid per group (cell width = (available width − 2 × gutter) / 3,
gutter = 2 × `toolbar.gap`): Colour (surfaces, ink and accent, status,
spectrum, gradient, colour field), Typography (four roles per cell), Inputs
(text, code, note), Controls (selection, flags, buttons), Data (property grid,
table, path and status) and Feedback (states, badges/pills/keys, overlays and
toasts). Cells separate by spacing and one thin rule per section instead of
boxes. The slim header keeps only the title and the Settings button.

Limits: no CSS export, and no high-contrast mode beyond the light and dark
palettes. Size overrides other than font scale (toolbar gap, pad, row and
control height) do not multiply with the font factor; the font scale grows
the bars that hold those controls and clamps so content stays inside. Border
weight and the button, toggle, tag and panel-header styles reach Stream tokens
and token-drawn widgets; kit widgets keep the kit's own strokes, borders and
button drawing (the kit public API is unchanged).

### Semantic ramps

Each hue is one ramp with a tuned dark trio and light trio (`ink`, `wash`,
`line` = text, soft background, outline).

| Hue | Dark ink / wash / line | Light ink / wash / line |
| --- | --- | --- |
| Success (green) | `#6FD39A` / `#122A1F` / `#2E8A57` | `#11603A` / `#DEF3E7` / `#2E8B57` |
| Warning (amber) | `#F0C26B` / `#2E2413` / `#A9791F` | `#7A4D05` / `#F8EBD2` / `#B7791F` |
| Danger (red) | `#FF9AA2` / `#351A1E` / `#D24A54` | `#A6222D` / `#FBE3E4` / `#C5303A` |
| Info (blue) | `#93BDF7` / `#15253B` / `#3E78CC` | `#1F559F` / `#E0ECFA` / `#2F6FC4` |
| Violet (accent hue) | `#C3C3FF` / `#25254A` / `#8A8AF0` | `#3A3AB8` / `#E8E8FB` / `#6A6ADF` |
| Cyan | `#7ED6E6` / `#0F2930` / `#2A93A8` | `#0C5F70` / `#DDF3F7` / `#1B8A9E` |
| Orange | `#F6A96F` / `#33200F` / `#C2712C` | `#8A3F0B` / `#F8EBD8` / `#C86A1F` |
| Rose | `#F59BB0` / `#341922` / `#C74A68` | `#A02548` / `#FBE2E9` / `#C53B60` |
| Magenta | `#DCA9F5` / `#2A1B38` / `#9A5BC8` | `#6E2A9A` / `#F2E6FA` / `#8E4BC0` |

The eight Full Spectrum categories are, in order: Violet, Blue, Cyan, Green,
Amber, Orange, Rose, Magenta. Status ramps reuse Green, Amber, Blue and Red.
Colour in Stream encodes state, category or data: job and chunk state use the
status ramps; node families use Blue (generator), Amber (modifier) and Green
(combiner); socket and data types use the spectrum; nothing decorative uses a
hue.

The accent fill is `#5C5CE0` in both modes. `on_accent` is white (5.17:1 on
the fill, more on hover and pressed). `accent_text` is the readable accent for
text and focus: `#C3C3FF` in dark, `#3A3AB8` in light. Hover and pressed are
the fill darkened by 12 % and 24 %.

## Tier 2: semantic roles

| Role | Dark | Light |
| --- | --- | --- |
| `canvas` | `#0D0F12` | `#E8EAED` |
| `sunken` (wells, inputs, slider tracks, logs) | `#12151A` | `#F1F2F4` |
| `surface` (panels) | `#171B21` | `#F8F9FA` |
| `raised` (controls, active tabs) | `#1D2229` | `#FFFFFF` |
| `overlay` (menus, flyouts, dialogs, toasts, tooltips) | `#232930` | `#FFFFFF` |
| `hover` | `#2A313A` | `#F1F2F4` |
| `pressed` | `#232930` | `#E1E4E8` |
| `selection` accent wash | `#27274A` | `#E7E7FA` |
| `ink` (primary text and values) | `#E9EDF1` | `#14181E` |
| `ink_secondary` (labels) | `#BFC7D1` | `#3D4652` |
| `ink_muted` (captions, metadata) | `#9AA5B2` | `#565F6C` |
| `ink_disabled` | `#707B89` | `#7C8694` |
| `on_accent` | `#FFFFFF` | `#FFFFFF` |
| `border_subtle` (hairlines, peer dividers) | `#333B46` | `#D8DCE2` |
| `border_strong` (control outlines, overlay edges) | `#748192` | `#748192` |
| `focus_ring` | `#C3C3FF` | `#3A3AB8` |
| `accent` / `accent_hover` / `accent_pressed` | `#5C5CE0` / `#5151C5` / `#4646AA` | same |
| `accent_text` | `#C3C3FF` | `#3A3AB8` |
| `accent_wash` | `#27274A` | `#E7E7FA` |
| `scrim` (dialog and drawer backdrop) | black 59 % | `#14181E` 31 % |

Status roles are `success`, `warning`, `danger`, `info` and `neutral`, each
with `ink`, `wash` and `line`. Neutral is `ink_secondary` on `raised` with a
`border_subtle` line.

Elevation is tokens, not a filter: `flyout` uses offset `[0, 6]`, blur 16;
`drawer` `[-4, 8]`, blur 22; `dialog` `[0, 10]`, blur 28; `toast` `[0, 8]`,
blur 20. Shadows are drawn only for overlays. Docked panels use hairlines.

## Tier 3: component tokens

Every primitive in the list below has a `*Tokens` group in `Components`:

| Primitive | Token group | Key fields |
| --- | --- | --- |
| Button | `button` | height, pad, gap, radius, primary / secondary / ghost / destructive rest-hover-active-ink, borders, disabled fill and ink, focus ring |
| Text input | `input` | height, pad, radius, fill / fill_hover / fill_disabled, border / hover / focus / error, ink, placeholder, disabled ink, selection, error ink and wash, message gap |
| Select and combobox | `select` | trigger geometry and states, menu fill / border / shadow, option row height and states, max height, focus ring |
| Checkbox | `checkbox` | hit height, box size, radius, fill states, border states, check ink, label gap, focus ring |
| Radio | `radio` | hit height, size, dot, fill states, border states, dot ink, label gap, focus ring |
| Switch | `switch` | hit width/height, track width/height, thumb, radius, track states, thumb ink, label gap, focus ring |
| Slider + value box | `slider` | height, track thickness, track rest/fill/hover, thumb and border, thumb size, value gap and width, disabled colours |
| Stepper | `stepper` | button size, gap, radius, ink, hover/pressed fill, disabled ink |
| Segmented control | `segmented` | height, inset pad, radius, track, border, segment ink/hover, selected fill/ink/border, disabled ink |
| Tabs | `tabs` | height, pad, radius, gap, ink / hover / active, fill hover / active, indicator, border |
| Table | `table` | header and row heights, pad, cell gap, header/cell/muted ink, zebra, hover, selected row and ink, selection bar, grid, sort ink, empty padding |
| Property grid | `property` | label column, row height, gap, label / disabled / help / error ink, control minimum, indent |
| Split pane | `split` | handle thickness, hit width, rest/hover/active handle, hairline, grip, minimum pane |
| Drawer | `drawer` | width, header height, pad, fill, border, shadow, scrim, title ink, radius |
| Flying panel (flyout) | `flyout` | width, pad, radius, fill, border, shadow, row height, gap |
| Badge | `badge` | height, pad, radius, gap, dot, neutral / accent / success / warning / danger / info ink-wash-line |
| Pill | `pill` | height, pad, full radius, gap, dot, neutral and accent pairs |
| Tooltip | `tooltip` | padding, radius, fill, border, ink, muted ink, shadow, max width |
| Toast | `toast` | width, pad, gap, radius, fill, border, shadow, title ink, ink, action ink, minimum height |
| Dialog | `dialog` | width, pad, gap, radius, fill, border, shadow, scrim, title ink, ink, error fill and ink |
| Colour editor | `color` | swatch size, radius, checker colours, popup width, track height, hex width, gap, label ink, stop border |
| Gradient editor | `gradient` | bar height, stop size, radius, stop/track borders, add ink, 2–8 stops |
| Progress | `progress` | height, track, fill, ink, full radius, gap |
| Toolbar and workbench spacing | `toolbar` | gap (between controls in a toolbar or button row), pad (equal on all sides), row (list row height) |
| Kit radius | `kit` | control (buttons, inputs, selects, checkboxes, segmented bars, tabs; the base radius) and overlay (modals, popup frames, egui windows; base + 2) |
| Chrome bars | `bars` | menu, shelf_tabs, shelf, shelf_cell, shelf_icon, toolbar, status, timeline, timeline_top (density delta plus font scale, clamped against content) |

`ui.rs` primitives read `tokens_for(ui)` so a density or mode scope set by the
kit's `scope` function changes them along with the kit widgets.

The compiled VEX panel (`vop_vex_panel` in `src/panes.rs`) adds no new tokens:
its read-only source frame uses the `semantic.sunken` fill, the
`border_subtle` hairline and the `code` role with `semantic.ink`; the Copied
note uses `semantic.success.ink`; a compile error uses
`semantic.danger.wash`, `semantic.danger.line` and `semantic.danger.ink`; its
corner radius is `components.kit.control` (so radius 0 makes it square and 16
rounds it), its inner margin is `components.toolbar.pad`, and its source frame
is at most 14 lines of the `code` role plus two pads tall. The Copy button is
the kit subtle button. Light and dark read the same roles; shots in
`docs/shots/vop-vex/`.

## Typography

Type lives in the same engine: Tier 1 is the bundled face list and the dense
and comfortable role tables (`TYPE_DENSE`, `TYPE_COMFORTABLE` in
`src/tokens.rs`); Tier 2 is the twelve roles; `src/type_scale.rs` maps families
to font files, installs them once per egui context and provides elision and
baseline snapping. Widgets ask `theme::` or `type_scale::font(Role)` for a
font; they never name a size or a family by hand.

### Bundled faces (all SIL OFL, `assets/fonts/`)

| Face | Files | Used for |
| --- | --- | --- |
| Source Sans 3 | `SourceSans3-Regular.ttf`, `-Medium.ttf`, `-Semibold.ttf` (OFL in `SourceSans3-OFL.md`) | UI, controls, copy, section labels |
| Inter 4.1 Tabular | `Inter-Tabular-Regular.ttf`, `-Medium.ttf`, `-SemiBold.ttf` (OFL in `Inter-OFL.txt`) | numbers, micro-UI, data tables |
| JetBrains Mono | `JetBrainsMono-Regular.ttf` (OFL in `JetBrainsMono-OFL.txt`) | code, paths, expressions |
| Pretendard | `assets/Pretendard-*.otf` | 3D Text SOP geometry (unchanged) |

egui shapes text without OpenType feature selection, so Inter's `tnum`
feature cannot be switched on at draw time. `tools/tabular-inter.py` takes
the upstream Inter 4.1 static faces and remaps U+0030..U+0039 in every cmap
subtable to the font's own `tnum` glyphs (`zero.tf` … `nine.tf`), so every
digit has one advance in the bundled faces. `tools/subset-fonts.py` keeps the
glyphs the editor uses (printable ASCII, Latin-1 and every non-ASCII character
in sources, demos and tests) so the wasm bundle stays small.

The installed families are `stream-sans` (Proportional), `ocp-medium`
(Source Sans 3 Medium), `ocp-semibold` (Source Sans 3 Semibold), `inter`,
`inter-medium`, `inter-semibold`, `stream-mono` (also Monospace). The kit's
own `font(TextRole)` calls `ocp-medium`, `ocp-semibold`, Proportional and
Monospace, so kit widgets draw Source Sans 3 as well. egui's `TextStyle`
table is re-pointed to the roles: Body and Button to the label/body roles,
Small to caption, Heading to title, Monospace to code.

### The twelve roles

Sizes are points; comfortable grows sizes by 0.5–2 px and line heights by
1–2 px, families and weights never change with density.

| Role | Dense size / line | Comfortable size / line | Face | Use |
| --- | --- | --- | --- | --- |
| `Display` | 20 / 26 | 22 / 28 | Source Sans 3 Semibold | Empty-state and specimen titles |
| `Title` | 15 / 20 | 16 / 22 | Source Sans 3 Semibold | Window, dialog, drawer, panel titles |
| `Heading` | 13 / 18 | 14 / 20 | Source Sans 3 Semibold | Section and card headings |
| `Section` | 11 / 15, +0.2 tracking | 12 / 16 | Source Sans 3 Semibold | Compact section labels, pane labels |
| `Overline` | 10.5 / 14, +0.6, upper case | 11 / 15 | Inter Medium | Group overlines, column groups |
| `Label` | 12.5 / 16 | 13 / 18 | Source Sans 3 Medium | Field labels, buttons, tabs, menu rows |
| `Body` | 12.5 / 18 | 13 / 19 | Source Sans 3 Regular | Paragraphs, help copy, values |
| `Caption` | 11.5 / 15 | 12 / 16 | Source Sans 3 Regular | Metadata, captions, tooltips |
| `Micro` | 10.5 / 13, +0.1 | 11 / 14 | Inter Medium | Badges, pills, shortcut keys, counts |
| `Data` | 12.5 / 16 | 13 / 18 | Inter Regular | Table cells, numbers, readouts (tabular) |
| `Data strong` | 12.5 / 16 | 13 / 18 | Inter SemiBold | Totals, emphasised numbers (tabular) |
| `Code` | 11.5 / 16 | 12 / 18 | JetBrains Mono | Code, paths, expressions, keys |

All line heights are whole pixels and all sizes sit on a 0.5 px step, so
line boxes stack on whole pixels at 1x and 2x. The font tweak hints
vertically only (smooth vertical hinting, light, symmetric, preserve linear
metrics), which keeps baselines and x-heights crisp without distorting glyph
shapes. `type_scale::baseline_y(top, role, pp)`, `snap_baseline` and the
`line_height(role)` helper give custom-drawn text a whole-device-pixel
baseline inside the role's line box; the workbench and list rows use them.

### Numbers and data

`Role::Data`, `Role::DataStrong`, `Role::Micro` and `Role::Overline` use the
Inter Tabular faces. A digit in any of these roles advances the same width as
"1111". Negative numbers, frame counters, chunk indices, spreadsheet cells,
primitive tables and attribute values use `theme::data()` or
`theme::data_strong()`. Code, paths, HScript/expressions and port labels use
`theme::mono(..)` / `theme::code()`.

### Truncation rules

Labels never wrap inside a control or a table cell, and never clip a glyph
mid-way:

- `type_scale::elide(ctx, text, font, max_width)` measures with the active
  role font and fits the longest char-boundary prefix that leaves room for a
  trailing `…`. It drops spaces before the ellipsis, returns the text
  unchanged when it already fits, and returns `…` when nothing else fits.
- `elide_end(text, max_chars)` is the fixed-slot character rule; used where a
  font is not available (menus, status strings, browser titles).
- `middle_elide(text, max_chars)` keeps the start and the leaf of paths and
  ids around a middle `…` (the node finder and dock breadcrumbs).
- Full text stays available through the tooltip/hover value that every
  primitive attaches with its elided label.

`docs/THEME.md` and `src/type_scale.rs` tests cover the role scale and
ordering, families/weights/tracking, comfortable growth, baseline snapping at
1x and 2x, elision width and character rules, equal digit advances in the
bundled Inter faces (via `ttf-parser` on `hmtx`) and equal egui layout widths
for `1111`, `0000`, `8888` in every Inter role plus fixed advance in mono.

## Primitives

`src/ui.rs` is Stream's primitive layer. It sits on top of the kit and the
tokens; panels call these helpers, never raw `egui::ComboBox`, `DragValue`,
`TextEdit`, `checkbox` or `selectable_value`.

Kit adapters (kit behaviour, Stream metrics):

| Helper | Control |
| --- | --- |
| `text_input`, `text_input_sized` | single-line kit `TextInput`, optional error state |
| `code_editor`, `prose_editor` | token-framed multiline editor, mono for code, body for notes, focus ring |
| `number_f64`, `number_f32` | kit `NumberInput` with decimals, step and width |
| `select` | kit `Dropdown` over strings; searchable above seven options |
| `check`, `switch` | kit `Checkbox` and `Toggle` |
| `radio_group`, `segmented` | kit `RadioGroup` and `Segmented` |
| `slider_value` | label, kit `Slider` and kit `NumberInput` value box, clamped together |
| `stepper` | minus button, kit `NumberInput`, plus button; typed values clamp |

Stream-owned primitives (kit has no equivalent):

- **Status and marks:** `badge`, `pill` (optional dot) in six semantic tones,
  `kbd`, `separator`, `separator_vertical`.
- **Property grid:** `property_row` (label column, stacks under
  `label_col + control_min`), `property_note`, `property_grid`.
- **Table:** `table` with `Column` (right-align for numbers), zebra rows,
  hover, selection bar, focus ring, header sort marks, empty state, elided
  tabular cells with tooltips. Keyboard: Tab/click focuses a row, Up/Down/Home/
  End move, Enter or Space activate. `column_widths` splits the available width.
- **Drawer:** `drawer` slides from the right over a scrim with title, close
  button and a scrolling body; Escape, backdrop click or close clears `open`.
- **Flying panel:** `flyout` anchors under a rect, clamps to the screen, closes
  on Escape or an outside click.
- **Dialog:** `dialog` wraps the kit `Modal` at the dialog tokens; `dialog_buttons`
  and `confirm_dialog` give the standard right-aligned footer (Enter/Space on
  the focused button, Escape cancels, backdrop or close returns `false`).
- **Toasts:** `Toasts` stack (newest first, four visible, hover pauses timers,
  focusable Dismiss, optional action, Danger 8 s / Warning 6 s / other 4 s).
- **Colour and gradient:** `color_field` is a swatch button that opens a
  flyout with hex entry (accepts `#RGB` and `#RRGGBB`), R/G/B slider rows and
  the twelve Full Spectrum presets; `gradient_editor` draws a preview bar,
  draggable stop handles, add/remove buttons and the selected stop's colour
  controls. Keyboard on the bar: Left/Right move 1 % (Shift 5 %), Home/End jump
  to the ends, Insert/Enter adds after the selected stop, Delete/Backspace
  removes it; stops stay sorted and never cross (2 to 8 stops).
- **States:** `empty_state`, `loading_state`, `path_label` (middle elision),
  `status_line`.

Where the panels use them:

- `nodes.rs` parameter inspector: Python/CVEX/VEX/light/material snippets use
  `code_editor`; light type uses `select`; enum values use `segmented`; float
  parameters use `slider_value`; integer parameters use `stepper`; colour
  parameters use `color_field`.
- `panes.rs`: every former combo box is `select`, text field is
  `text_input`/`text_input_sized`, drag value is `number_*`/`stepper`, checkbox
  is `check`/`switch`, separator is `separator`. Farm jobs show a `pill` with
  state and chunks show `badge`s. The POP particle list and DOP object list are
  `table`s. The COP Ramp node edits its two colours with `gradient_editor`.
- `app.rs`: Display options is a `drawer` (checks, AA `radio_group`, range/FPS
  `stepper`, kit buttons); file/render prompts are `dialog`s with
  `dialog_buttons`; the timeline frame/range/FPS fields are kit `NumberInput`s;
  notifications (`notify`) push to `Toasts`; shortcuts show `kbd` chips.
- `panels.rs`: Python panel `separator`, `slider`, `float_field`, `int_field`,
  `text_field`, `toggle` and `dropdown` widgets use the helpers above.
- `network.rs`: network notes use `prose_editor`.

Tests: `tokens::tests` keeps the no-colour-literal guard over every widget
module, including `src/ui.rs`. `ui::tests` drives the primitives through
`egui_kittest`: hex round trips, gradient stop add/move/remove/sample, toast
expiry/pause/dismiss, drawer Escape, confirm dialog Cancel/Escape/Confirm,
table row click and keyboard navigation, stepper typed clamping and stepping,
slider plus value box sync, colour flyout hex entry and closing, and gradient
editor keyboard editing.

The workbench gallery (`src/workbench.rs`: Windows → Workbench, the
`workbench` / `workbench-gallery` shots, or `?pane=workbench` in the browser)
groups every primitive and state under six collapsible sections (Colour,
Typography, Inputs, Controls, Data, Feedback) in one even three-column grid
per group, in light and dark at both density steps. Its spacing reads
`components.toolbar`: one gap in every toolbar and button row, one pad on all
sides of the pane, one gutter between cells and the table row height for the
type and swatch lists. Its audit is in `docs/AUDIT.md`; the working guide is
`docs/DESIGN_SYSTEM.md`. Shots:
`docs/shots/visual-system/workbench-{dark,light}-{1440x900,1280x800}.png` and
`workbench-browser-{dark,light}-{1440x900,1280x800}.png`. The Settings screen
(`src/workbench.rs` `settings_view` with `src/settings.rs` and the live
overrides above) shows the same token-driven primitives in its Live preview;
shots: `docs/shots/visual-system/settings-<state>-{dark,light}-{1440x900,1280x800}.png`
and `settings-<state>-browser-{dark,light}-{1440x900,1280x800}.png` where
`<state>` is `appearance`, `colour`, `shape`, `spacing`, `components`,
`search`, `collapsed`, `font125` or `font150`.

## Contrast and accessibility rules

The rule set, proved by `tokens::tests::contrast_pairs_meet_wcag_aa_in_both_themes`:

- Body text, labels and metadata: at least 4.5:1 on every surface they can sit
  on (canvas, sunken, surface, raised, overlay, hover, pressed, selection).
- Muted text: at least 4.5:1 on the same surfaces, including pressed controls.
- Accent text and focus ring on surfaces: at least 4.5:1 as text, and never
  below 3:1 as a ring.
- `on_accent` on accent, accent hover and accent pressed: at least 4.5:1.
- Status text on its wash, on surface, raised and canvas: at least 4.5:1.
  Status lines on wash and surface: at least 3:1.
- Full Spectrum hue text on its wash, surface and raised: at least 4.5:1.
  Hue lines on wash and surface: at least 3:1.
- Strong outlines, focus rings, selection bar, slider fill and progress fill
  against their surfaces: at least 3:1 (WCAG non-text contrast).
- Disabled ink is exempt under WCAG; Stream still keeps it at 3:1 on canvas,
  sunken, surface and raised so disabled controls stay legible.
- Tier 3 pairs are checked too: input text and placeholder on the input fill,
  select options, checkbox check, radio dot, switch thumb, segmented and tab
  states, table header/cell/muted text on surface, zebra, hover and selection,
  every badge and pill tone, tooltip, toast, dialog, drawer, property grid and
  progress.
- Status never relies on colour alone: text carries a label or value, job and
  chunk rows show their state word, and the selection bar has a text row.

The guard test `tokens::tests::widget_modules_hard_code_no_colours` scans
`theme.rs`, `type_scale.rs`, `ui.rs`, `panes.rs`, `app.rs`, `nodes.rs`,
`network.rs`, `panels.rs`, `icons.rs`, `uishot.rs` and `workbench.rs` for
colour constructors (`Color32::from_*`, named `Color32` constants,
`Rgba::from_*`) and `#RRGGBB` string literals. The only allowed colour builder
is `src/tokens.rs`; `Color32::TRANSPARENT` is allowed because it is the absence
of a colour. Scene-data colours pass through `tokens::srgb`.

## Light, dark and the shared kit

`src/theme.rs` keeps the runtime switch (`theme::set_dark`, `theme::toggle`,
`theme::dark`, `theme::set_density`), resolves the tokens with the live
settings overrides and installs the shared kit theme with Stream's palette.
The Settings screen is the normal way to change the theme; `theme::apply`
follows the mode, density and overrides the settings module installed:

| Kit palette field | Stream role |
| --- | --- |
| `canvas`, `surface`, `overlay`, `well` | `canvas`, `surface`, `overlay`, `sunken` |
| `control`, `control_hover`, `control_active` | `raised`, `hover`, `pressed` |
| `border`, `border_strong` | `border_subtle`, `border_strong` |
| `text`, `text_muted`, `text_faint` | `ink`, `ink_secondary`, `ink_muted` |
| `accent`, `accent_hover`, `accent_active` | `accent`, `accent_hover`, `accent_pressed` |
| `on_accent`, `accent_soft`, `accent_text` | `on_accent`, `accent_wash`, `accent_text` |
| `danger`, `danger_hover`, `danger_active`, `on_danger` | `#C9353F` darkened 0 / 12 / 24 %, white (fixed, so a light accent never puts dark text on the danger fill) |

Kit widgets (button, text input, number input, slider, toggle, dropdown, tabs,
section header, checkbox, radio, segmented, badge, progress, spinner, banner,
modal, context menu, list row, splitter, accent picker, tooltip) keep their
behaviour and read Stream's roles. Stream supplies what the kit does not:
tables, property grids, drawers, flying panels, toasts, dialogs, colour and
gradient editors, status pills and badges across the Full Spectrum, and the
workbench specimen.

In both builds Display → "Switch to light theme" toggles the theme. Desktop also
answers Ctrl+Shift+T; browser tabs reserve that chord, so use the menu there,
or the Theme button in the Workbench header. The Settings screen has a Theme
segmented control with System, Light and Dark; System follows the OS/browser
scheme live. Every route saves the choice in the settings file or
`localStorage`.

Rules for adding a screen or a primitive:

1. Pick roles and component tokens. Do not write a hex value or a `Color32`
   constructor outside `tokens.rs`.
2. Use the density scale for heights, padding and gaps; do not invent a row
   height.
3. Show hover, active, focus and disabled states. Focus is a 2 px ring in
   `focus_ring`; disabled uses `ink_disabled` and the disabled fill.
4. Use the shared type roles (see `docs/DESIGN_SYSTEM.md`); numbers and data
   use the tabular data face.
5. Add a contrast pair to the token test for any new text/background pair.

The older Ember tables in `docs/ember/` are kept as historical reference only;
this file and `src/tokens.rs` are the current source of truth.
