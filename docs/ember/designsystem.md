# Ember DS v1.0.0 — Agent & Implementation Specification

> **Purpose:** Authoritative design-system specification for **Ember DS**, built for technical desktop & web tooling (**Stream**, **Grove**, **Tickerbar**, **OpenEmber**).
> Accompanying bundle files:
> - `tokens.json` — W3C Design Tokens (Dark & Light hex values, spacing, radii, typography, icons, motion, elevation)
> - `ember-ds.css` — CSS Custom Properties (`oklch()` Dark & Light themes + metrics)
> - `ember-tokens.rs` — 1:1 Rust / `egui` (`eframe`) palette constants, metrics, and `apply_ember_style(ctx, dark)`

> **Stream implementation note (current):** Stream no longer carries its own
> copy of the tokens or widgets. It depends on the
> [OpenCodePers UI kit](https://github.com/opencodepers/opencodepers-ui) at tag
> `v0.2.0` (commit `f01f0e1`, egui 0.38):
> `opencodepers-ui = { git = "https://github.com/opencodepers/opencodepers-ui", tag = "v0.2.0" }`.
> `src/theme.rs` is an adapter that installs kit theme `STREAM` through
> `opencodepers_ui::install`, and maps Stream's palette, dense spacing, type
> helpers and widgets onto the kit. The kit provides the font families, theme
> setter, buttons, menu items, text inputs, segmented controls, toggles,
> sliders and number fields. Only where the kit has no equivalent does
> Stream keep its own code: chips, overlines, dividers, floating menu frames,
> transport icons, node-category colours and status colour pairs.
> `src/ember_tokens.rs` is removed; the Ember tables below, `tokens.json` and
> `ember-ds.css` remain as the design reference for the palette and rules.

---

## 1. Non-Negotiable Rules for Implementing Agents

Follow these invariants across every screen, widget, and state:

1. **Data has highest contrast; chrome recedes.** Primary values (`color.text.primary`) lead; frames (`border.subtle`), labels (`text.secondary`), and metadata (`text.muted`) step back.
2. **Borders before shadows.** Separate docked panes and cards with `1px` hairline borders (`color.border.subtle` / `color.border.strong`). Reserve shadows strictly for overlays, menus, detail cards, and modals (`elevation.overlay`+). Never add gradients, drop-shadow cards inside panels, or decorative glow.
3. **One accent, one job.** High-contrast monochrome accent (`#E2E5EA` platinum in dark / `#1B1D20` obsidian in light) is strictly reserved for keyboard focus, selected items, active mode, playhead/progress fill, and at most **one** primary action per region. Never use it for logos inside workspaces, multi-button emphasis, or decoration.
4. **Never fake zero or hide last good state.** Missing values render as `—` (`color.text.muted`). Stale/refreshing/failed live values keep the last good number visible with a timestamp and semantic indicator (`stale` dot or `Retry` action). Never replace live data with a full-area spinner.
5. **Fixed geometry & tabular numbers.** Numeric columns, prices, counters, and timers MUST use `JetBrains Mono` with `font-variant-numeric: tabular-nums lining-nums` and right alignment. Value updates flash background (`160ms`) if needed, **never** widen or shift neighboring controls.
6. **Zero browser-default widgets.** Do not render unstyled native `<select>` dropdowns or raw browser `<input type="range">` sliders. Use styled custom dropdowns (`color.bg.overlay`, `28px` rows) and Ember sliders (`4px` track, `12px` thumb inside `24px` target).
7. **Status always has a redundant cue.** Market up/down uses `+`/`−` or arrows; warnings/errors include icon + plain-language text; disabled elements use disabled semantics plus `text.disabled`.
8. **Keyboard & focus are first-class.** Every pointer action has a keyboard path. Every interactive target is at least `24 × 24 px`. Never strip `:focus-visible`; focus is a `2px` outer ring (`color.focus`).
9. **Respect reduced motion.** When `prefers-reduced-motion: reduce` (or app reduced-motion flag) is active, snap transitions immediately and pause any auto-scrolling ticker strips.

---

## 2. Core Principles & Application Archetypes

| ID | Principle | Operational Rule |
|---|---|---|
| **P01** | The data is the interface | Give values strongest contrast; let frames, labels, and dividers recede. |
| **P02** | Dense, never crowded | Compact rows (`28px` / `36px`) with crisp edges and `12px` label-to-control gaps. |
| **P03** | One accent, one job | Accent marks focus, selection, active tool mode, playhead, and primary button only. |
| **P04** | Motion confirms | Animate state confirmation (`90ms` / `160ms`), never idle ambience; preserve layout geometry. |
| **P05** | State survives failure | Keep last good data visible with timestamp and recovery path; distinguish loading, empty, stale, error. |
| **P06** | Keyboard is a first path | Tab order, arrow roving inside toolbars/tabs/trees, `Ctrl+K` command search, visible `2px` focus ring. |

### Target Applications

- **Stream:** Node-based 3D simulation editor. Maximum density; graph and viewport share center; property inspector (`240–360px`) + bottom transport timeline.
- **Grove:** Procedural botanical studio. Viewport wins (`>= 36%` width below `1,280px`); generation sliders and material swatches dock cleanly around it.
- **Tickerbar:** Always-on-top floating market strip (`40px` tall). Single-row density, pinned vs scrolling symbols, fixed column widths (`58 / 72 / 66 / 58 / 64 px`), **click-through empty regions**.
- **OpenEmber:** CLI / MCP simulation job runner. Monospace logs (`bg.sunken`) lead; viewport & VRAM budget telemetry stay subordinate (`~216px` sidebar).

---

## 3. Colour & Surface Tokens

### Dark Theme (`class="dark"` / `ember_tokens::DARK`)

| Token | Hex | OKLCH | Role |
|---|---|---|---|
| `color.bg.canvas` | `#111214` | `oklch(0.1820 0.0044 264.46)` | Workspace & graph backdrop (`elevation 0`) |
| `color.bg.surface` | `#17191c` | `oklch(0.2126 0.0067 258.37)` | Docked panels & cards |
| `color.bg.raised` | `#1d2024` | `oklch(0.2421 0.0089 255.59)` | Headers, toolbars, tabs, active controls (`elevation 1`) |
| `color.bg.overlay` | `#24272c` | `oklch(0.2718 0.0102 260.70)` | Menus, popovers, dropdowns, modals (`elevation 2–3`) |
| `color.bg.sunken` | `#0c0d0f` | `oklch(0.1588 0.0045 264.44)` | Inputs, segmented wells, log consoles, timeline rulers |
| `color.bg.hover` | `#2b2f35` | `oklch(0.3037 0.0122 258.37)` | Pointer hover surface & slider tracks |
| `color.border.subtle` | `#2a2e34` | `oklch(0.2997 0.0123 258.37)` | Peer dividers & panel edges (`1px`) |
| `color.border.strong` | `#40464f` | `oklch(0.3921 0.0172 258.37)` | Input outlines, floating edges, window borders |
| `color.text.primary` | `#f2f3f5` | `oklch(0.9640 0.0029 264.54)` | Primary values, headings, active labels |
| `color.text.secondary` | `#c5c9cf` | `oklch(0.8346 0.0094 258.34)` | Property labels, body copy, tree items |
| `color.text.muted` | `#aab0b8` | `oklch(0.7549 0.0133 255.52)` | Captions, timestamps, shortcuts, secondary meta |
| `color.text.disabled` | `#969da7` | `oklch(0.6935 0.0167 257.22)` | Disabled text (still meets >= 4.5:1 AA contrast) |
| `color.accent.default` | `#e2e5ea` | `oklch(0.9210 0.0075 260.73)` | Focus, selection borders, playhead, primary fill |
| `color.accent.text` | `#111214` | `oklch(0.1820 0.0044 264.46)` | Text on `accent.default` fill |
| `color.accent.faint` | `#26292f` | `oklch(0.2804 0.0119 264.36)` | Selected icon-button / active nav fill |
| `color.focus` | `#f2f3f5` | `oklch(0.9640 0.0029 264.54)` | `2px` outer focus ring |
| `color.selection` | `#30343c` | `oklch(0.3244 0.0153 264.34)` | Selected list/tree/table/menu row fill |
| `color.pressed` | `#343941` | `oklch(0.3430 0.0156 259.81)` | Active press surface |

### Light Theme (`class="light"` / `:root` / `ember_tokens::LIGHT`)

| Token | Hex | OKLCH | Role |
|---|---|---|---|
| `color.bg.canvas` | `#f4f3f0` | `oklch(0.9641 0.0041 91.45)` | Workspace backdrop |
| `color.bg.surface` | `#ffffff` | `oklch(1.0000 0.0000 89.88)` | Docked panels & cards |
| `color.bg.raised` | `#faf9f7` | `oklch(0.9823 0.0029 84.56)` | Headers & controls |
| `color.bg.overlay` | `#ffffff` | `oklch(1.0000 0.0000 89.88)` | Menus, popovers, detail cards |
| `color.bg.sunken` | `#e9e8e4` | `oklch(0.9307 0.0055 95.10)` | Inputs, wells, log output |
| `color.bg.hover` | `#efeeea` | `oklch(0.9488 0.0054 95.10)` | Pointer hover |
| `color.border.subtle` | `#dcdad4` | `oklch(0.8883 0.0084 91.49)` | Peer dividers |
| `color.border.strong` | `#b9b7b0` | `oklch(0.7790 0.0100 93.60)` | Fields & floating edges |
| `color.text.primary` | `#1b1d20` | `oklch(0.2299 0.0065 258.36)` | Primary text |
| `color.text.secondary` | `#3d434b` | `oklch(0.3804 0.0158 255.61)` | Labels & body copy |
| `color.text.muted` | `#4d555f` | `oklch(0.4461 0.0193 254.04)` | Captions & metadata |
| `color.text.disabled` | `#5d6570` | `oklch(0.5038 0.0201 256.34)` | Disabled text |
| `color.accent.default` | `#1b1d20` | `oklch(0.2299 0.0065 258.36)` | Accent fill & active border |
| `color.accent.text` | `#ffffff` | `oklch(1.0000 0.0000 89.88)` | Text on `accent.default` fill |
| `color.accent.faint` | `#e9e8e4` | `oklch(0.9307 0.0055 95.10)` | Selected subtle tint |
| `color.focus` | `#1b1d20` | `oklch(0.2299 0.0065 258.36)` | `2px` outer focus ring |
| `color.selection` | `#dfddd7` | `oklch(0.8974 0.0084 91.49)` | Selected row fill |
| `color.pressed` | `#dfddd7` | `oklch(0.8974 0.0084 91.49)` | Pressed surface |

### Semantic Status Pairs (Dark / Light)

Always pair `text` on matching `faint` background; never place body copy directly on saturated `fill`:

- **Up** (positive market move, pair with `+`/`↑`): Dark text `#8dd8a9` / faint `#173326` · Light text `#14643b` / faint `#e0f0e6`
- **Down** (negative move or error/danger, pair with `−`/`↓` or error copy): Dark text `#f3a0a5` / faint `#3a2025` · Light text `#a12d36` / faint `#f6e3e4`
- **Warning** (stale data, clamping, limits): Dark text `#ebc788` / faint `#382d1b` · Light text `#754e06` / faint `#f5ead5`
- **Info** (neutral live status, geometry wires): Dark text `#9dbeeb` / faint `#1c2b3d` · Light text `#28578f` / faint `#e1eaf5`

---

## 4. Typography & Numeric Discipline

- **UI Sans (`font.family.sans`):** `"Inter", sans-serif` (enable `cv05`, `cv08` where available).
- **Monospace (`font.family.mono`):** `"JetBrains Mono", monospace` with `font-variant-numeric: tabular-nums slashed-zero` (`lining-nums` for right-aligned `.numeric` values).

| Role | Size / Line Height | Weight | Usage |
|---|---|---|---|
| `font.size.display` | `28px / 34px` | `650` | Rare workspace summaries |
| `font.size.title` | `20px / 28px` | `600` | Dialogs & major views |
| `font.size.heading` | `15px / 22px` | `600` | Panel & group titles |
| `font.size.body` | `13px / 20px` | `400` | Default interface copy |
| `font.size.small` | `12px / 18px` | `400` | Dense labels, table cells, metadata |
| `font.size.caption` | `11px / 16px` | `500` | Short tags & annotations (`AUTO UPDATED`) |
| `font.size.mono` | `12px / 18px` | `400` | Numbers, counters, code, logs |

### Precision & Copy Rules
- **Sentence case** everywhere. Uppercase is strictly limited to short tags (`LIVE`, `GPU`, `USD`, `BYP`).
- **Decimal precision:** Prices = 2 decimals (or instrument tick size); Percent = 2 decimals for quotes, 1 decimal `< 10%`, integer above; Physics = 2–3 significant decimals in fields, space before units (`0.25 m`, `24 fps`), thousands separators above `9,999` (`1,048,576`).
- **Truncation:** Single-line labels truncate with ellipsis and MUST expose full value in a tooltip. Never wrap a property label onto its control.

---

## 5. Icons

- **Single family:** **Lucide** (`lucide-react`), `1.5px` stroke, rounded joins, `16px` small / `20px` default boxes.
- **Rules:** Never mix icon packs; never use unlabelled icon buttons without both an accessible name (`aria-label`) and a tooltip naming the verb + shortcut.

---

## 6. Spacing, Layout, Docking & Elevation

### Scale (`4px` Base Unit)
`space.0 = 0px`, `space.1 = 4px`, `space.2 = 8px`, `space.3 = 12px`, `space.4 = 16px`, `space.5 = 20px`, `space.6 = 24px`, `space.8 = 32px`, `space.10 = 40px`.

### Control & Row Sizing
- **Minimum hit target:** `24 × 24 px` (`size.target`).
- **Dense row:** `28px` (`size.row.dense` — outliner, logs, toolbar controls, dense buttons/inputs).
- **Comfortable row:** `36px` (`size.row.comfortable` — property rows, forms, ticker blocks).
- **Radii:** `xs = 2px` (keyframes/bars), `sm = 4px` (buttons, inputs, tabs, pills), `md = 6px` (nodes, menus, code blocks), `lg = 8px` (panels, cards, dialogs).
- **Borders:** `1px` structural hairline; `2px` reserved for `:focus-visible`.

### Docking Contract
- **Icon rail:** `38px` fixed width (`28px` square buttons, `4px` gaps).
- **Docked side panels:** `200px` min, `480px` max (`240–360px` preferred inspector), `12px` body padding, internal scroll.
- **Responsive breakpoints:**
  - `< 1,280px`: Keep `>= 36%` width for center viewport/graph.
  - `< 1,000px`: Collapse right inspector into an overlay panel.
  - `< 720px`: Docked panels collapse into tabs; bottom timeline collapses to transport only; Tickerbar drops sparklines first, then percent change.

### Elevation Stack
`00` Canvas (no shadow) → `01` Raised (border only) → `02` Overlay (`--shadow-overlay`) → `03` Modal (backdrop + overlay border & shadow) → `04` Toast.

---

## 7. Motion

- `fast = 90ms` (`cubic-bezier(0.2, 0, 0, 1)`) — hover, pressed, focus, toggle switch.
- `base = 160ms` (`cubic-bezier(0.2, 0, 0, 1)`) — popup entry, value update flash.
- `slow = 240ms` (`cubic-bezier(0.4, 0, 1, 1)` on exit) — panel resize release, dock transition.
- **Never animate:** viewport camera idle loops, numeric counting rollups, live graph wire drags, playheads with easing, or control width/height on value update.

---

## 8. 13 Writing & Layout Guidelines

1. **Name actions with verbs** (`Bake simulation`, `Cancel`, never `Simulation bake` or `Abort`/`OK`).
2. **Keep labels short and sentence case** (`Random seed`, never `RANDOM SEED GENERATOR CONFIGURATION`).
3. **Format values and units consistently** (`0.25 m`, `1,048,576`, never `0.250000m`).
4. **Never invent zero for missing data** (use `—` for missing; keep value + stale dot + timestamp).
5. **Align numeric columns** (right-aligned, tabular mono, consistent decimals).
6. **Choose density by task** (`28px` tree/outliner rows vs `36px` form settings).
7. **Keep chrome quiet and labels separate** (max 1 overflow action in panel header; `12px` label-to-control gap).
8. **Reserve accent & direction colours** (green/red only with `+`/`−` or `↑`/`↓` for market direction).
9. **Build badges from paired tokens** (`status-pill` uses `text` on matching `faint` + border).
10. **Keep last good data after failure** (preserve value, show timestamp + `Retry`).
11. **Distinguish loading, empty, and error** (never use a generic spinner for all three).
12. **Truncate with access to the whole value** (ellipsis + tooltip; scrolling strips apply `.edge-fade`).
13. **Confirm only irreversible destruction** (name object & consequence; destructive verb last; safe button receives initial focus; no `Yes/No`).

---

## 9. Component Library Inventory (`C01`–`C27`)

| ID | Component | Key Dimensions & Contract |
|---|---|---|
| **C01** | Window chrome and menu bar | `30px` title bar (dirty dot/asterisk + native controls) → `26px` menu bar → `24px` menu items. |
| **C02** | Toolbar | `36px` height, `28px` icon buttons, `4px` gaps, `20px` vertical separators; single Tab stop + Left/Right arrows. |
| **C03** | Icon rail | `38px` fixed width, `28px` targets, max 7 top-level workspace modes (`aria-current`). |
| **C04** | Side panel & overflow menu | `200–480px` wide, `36–40px` header with <= 1 overflow menu, `12px` body padding, internal scroll. |
| **C05** | Tab strip | `32px` raised strip, `26px` attached active tab, 2–6 mutually exclusive views. |
| **C06** | Segmented control | `28px` height, `2px` inset sunken track, `24px` active raised segment, 2–4 immediate choices. |
| **C07** | Breadcrumb and path bar | `28px` row, `16px` chevrons, `24px` copy-path action; truncate middle ancestors first. |
| **C08** | Tree and outliner row | `28px` dense / `36px` comfortable, `16px` indent per level, disclosure + type icon + label + optional tag. |
| **C09** | Table row (numeric) | `28px` dense / `36px` comfortable, left text + right-aligned tabular numeric columns. |
| **C10** | Property row | `32–36px` row, `40%` (`>= 90px`) label left, `12px` gap, `60%` (`28px`) control right + unit suffix. |
| **C11** | Text field | `28px` dense / `32px` comfortable, `bg.sunken`, `border.strong`, inline error copy below (`text.down`). |
| **C12** | Number field (drag-to-scrub) | `28px` field, `24px` scrub affordance, `Shift` fine (`0.1x`) / `Ctrl` coarse (`10x`), commits on Enter. |
| **C13** | Dropdown | `28px` closed trigger → `bg.overlay` list (`28px` options, max `240px` height); use for 5+ items. |
| **C14** | Checkbox and toggle | Checkbox `16px`, toggle `30 × 18px`, both inside `>= 24px` target; positive labels only. |
| **C15** | Slider | `24px` hit height, `4px` track, `12px` bordered thumb, paired numeric readout. |
| **C16** | Colour swatch | `28px` row, `24px` color square + uppercase 6-digit hex input (authoring only, never status). |
| **C17** | Buttons & button groups | `28px` dense / `32px` comfortable, `primary` (max 1 per region), `secondary`, `ghost`, `danger`, `icon` (`28×28`). |
| **C18** | Node graph nodes | `148–220px` wide, `26px` header, `18px` port rows, `7px` typed sockets; selected/error/bypassed (`BYP`) states. |
| **C19** | Node graph edges | `1.5–2px` curved paths (`24px` hit zone); solid geometry/info wires vs dashed scalar links; dashed danger preview on invalid connect. |
| **C20** | Status pill | `>= 22px` height, `12px` icon + state label + optional timing on paired faint fill + border. |
| **C21** | Progress bar | `4px` determinate track, `>= 120px` wide, operation label + right-aligned percent or `current / total`. |
| **C22** | Toast | `280–420px` wide, `12px` padding, status icon + message + optional action + `24px` dismiss; non-blocking. |
| **C23** | Tooltip and context menu | Tooltip max `320px` (`5px 8px` pad); context menu min `160px` (`4px` pad, `28px` items, destructive last). |
| **C24** | Empty state | `>= 160px` tall, `16–20px` functional icon, short title, one-line explanation, verb primary CTA. |
| **C25** | Timeline, playhead & keyframes | `28px` ruler & tracks, `1px` direct-positioned accent playhead, `8px` rotated-square keyframes. |
| **C26** | Transport buttons | `28px` icon buttons (`Start → Prev → Play/Pause → Next → End`) + `>= 72px` fixed monospace frame readout. |
| **C27** | Ticker block & scrolling ticker bar | Block: `38px` tall, `58px / 72px / 66px / 58px / 64px` columns. Bar: `40px` tall, pinned + `.edge-fade` strip + click-through void + `LIVE`/`PAUSED`. |

---

## 10. Six Composed Application Patterns

1. **Pattern 01 · Stream:** Title header + GPU status pill, `38px` icon rail, dot-grid node canvas (`min-w` protected from clipping), `240px` inspector with property rows & bypass switch, bottom transport + determinate frame progress.
2. **Pattern 02 · Grove:** Header with shading mode segment (`Solid | Wireframe | Points`), dominant viewport (`bg.sunken`), `240px` generation panel with custom Ember sliders (`Branch depth`, `Crown spread`) & foliage swatch selector.
3. **Pattern 03 · Tickerbar:** `40px` floating market strip (`Pin` block + `.edge-fade` scrolling region + `Click-through` void + `Pause` & `LIVE` pill) paired with `<= 380px` detail overlay card + sparkline.
4. **Pattern 04 · OpenEmber:** Job console header + log filter (`ALL | INFO | WARN | ERR`), scrollable `bg.sunken` monospace log stream (`word-wrap`), subordinate `216px` telemetry column (preview slab + `VRAM budget` bar).
5. **Pattern 05 · Command Palette (`Ctrl+K`):** Modal overlay (`<= 580px`), search input + `Esc` badge, `36px` dense category-tagged action rows with right-aligned shortcut keys and empty-filter state.
6. **Pattern 06 · Resilient State Board:** Interactive demonstration of `Live`, `Refreshing` (last value retained), `Stale` (timestamped warning), `Error` (`Refresh failed` + `Retry` keeping last good price), and `Empty` (actionable CTA).

---

## 11. Rust / `egui` (`eframe`) Porting Reference

1. Depend on `opencodepers-ui` at tag `v0.2.0` and install the theme with `opencodepers_ui::install(ctx, &Theme::new(STREAM, mode, Density::Dense))` during update/theme switch. Stream's `src/theme.rs` does this and adds its editor-specific layout values.
2. Use the kit's font families and type helpers (`opencodepers_ui::fonts`) instead of loading separate font files.
3. Map `egui::Visuals`:
   - `panel_fill` -> `bg_surface`, `window_fill` -> `bg_overlay`, `faint_bg_color` -> `bg_raised`, `extreme_bg_color` -> `bg_sunken`
   - `selection.bg_fill` -> `selection`, `selection.stroke` -> `1.0` `accent_default`
   - Draw `2.0` outer stroke in `p.focus` whenever `res.has_focus()`.
4. Use `egui::DragValue::new(&mut val).speed(0.01).max_decimals(2)` for native Shift-fine scrubbing (`C12`).
5. For `egui_dock`: `tab_bar.height = 32.0`, `separator.width = 1.0`, `bg_raised` inactive vs `bg_surface` active tab.
6. For click-through overlays (Tickerbar): set `.with_decorations(false).with_always_on_top().with_transparent(true)` and sync `ViewportCommand::MousePassthrough(!over_interactive_rect)` per frame.
7. Motion: use `ctx.animate_bool_with_time(id, changed, ember_tokens::metrics::MOTION_BASE)`, snapping directly to `0.0` / `1.0` when reduced motion is enabled.
