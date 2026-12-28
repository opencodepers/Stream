# Stream design and visual-quality standard

This file is the working contract for every agent or contributor changing Stream's interface. It applies to the native Rust/egui editor and its browser build.

## Preserve Stream's existing visual system

Stream uses its own three-tier, token-driven design system. Its source of truth is `src/tokens.rs`, with `src/theme.rs` adapting semantic roles to egui and the shared `opencodepers-ui` kit. The Full Spectrum hues used for node families and data categories are part of Stream's palette; they are not permission to introduce unrelated styling.

**Do not replace Stream's existing system with another design system or rebuild it from scratch.** In particular:

- Widgets read semantic roles through `theme::tokens_for(ui)` and the helpers in `src/theme.rs`; only the token/theme layer defines colours and maps them to egui.
- Use the primitives in `src/ui.rs` and the shared `opencodepers-ui` kit. Do not use raw egui controls directly inside panels when a Stream primitive exists.
- Read `docs/THEME.md` for token values and `docs/DESIGN_SYSTEM.md` for component and layout patterns. These documents remain the detailed implementation references.
- Keep the existing type roles: Source Sans 3 for interface text, Inter Tabular for numeric data and JetBrains Mono for code, paths and expressions.
- Keep the existing dark/light themes, dense/comfortable densities, semantic status roles, Full Spectrum category hues, keyboard behavior and motion conventions.
- Never hard-code colours, spacing, radii, control heights or font sizes in widget code. Extend the token engine and component groups when a genuine new need appears.
- Do not introduce decorative gradients, glows, glass effects, arbitrary shadows or generic dashboard styling. Use Stream's established editor language.

If a future project decision explicitly migrates Stream to Adobe Spectrum 2, that migration must be separately designed, audited and recorded. Do not silently reinterpret this guide as authorisation to replace the current token system.

## Precision is part of correctness

A control is not finished merely because it renders and responds to input. Its geometry must look deliberate at normal viewing size and when inspected closely.

### Spacing and alignment

- Use `tokens_for(ui)`, the density scale and Tier 3 component tokens for all gaps, padding, row heights and control sizes.
- Equivalent controls must use equivalent padding and gaps. Repeated rows, buttons, tabs, fields, toolbar groups and panel headers must line up consistently.
- Align icons optically and geometrically inside their hit areas. Inspect the gap from the icon to all four edges of its container.
- An icon must never touch or nearly touch a border on one side while having visibly larger space on the others. Fix the primitive or component layout; do not add a one-off numeric offset.
- Keep icon-to-label spacing consistent and align icon-and-label groups as a unit.
- Check text baselines, icon optical centres, numeric readouts and adjacent controls together.
- Avoid unexplained 1 px/2 px drift between repeated controls, separators, panel edges and borders. Intentional differences must be token-backed and consistent.

### Borders, corners and surfaces

- Border colour, thickness, radius and inset come from the existing semantic and component tokens.
- Keep border-to-content distance consistent on all sides. No clipped glyphs, content touching outlines, uneven corner joins, doubled borders, stray seams or inconsistent stroke weights.
- Use the correct surface role for each layer. Status and selection must not rely on colour alone.
- Focus rings must remain visible and correctly offset. Hover, pressed, selected and disabled states must not cause accidental layout movement.

### Typography and data

- Use the type roles in `src/type_scale.rs`; do not select a font, size or weight independently for one panel.
- Keep Source Sans 3 interface text, Inter Tabular numeric data and JetBrains Mono code/path text in their intended roles.
- Check line height, baseline, weight, tracking, truncation and alignment between labels and controls.
- Counts, measurements, table values and readouts must use tabular numerals and align consistently.
- Truncation must use the established elision helpers and preserve the full value in a tooltip.
- Avoid clipping, awkward wraps, inconsistent labels, unexplained ellipses and icons that sit visibly too high or low beside text.

## Component and state requirements

Prefer the existing primitives and kit components for buttons, icon buttons, text and number inputs, selects, steppers, sliders, checkboxes, switches, radios, segmented controls, tabs, tables, property grids, badges, pills, tooltips, drawers, flyouts, dialogs, toasts, status lines and toolbars.

For each changed component, inspect every applicable state:

- Rest/default, hover, pressed, focus, disabled, selected and error.
- Empty, loading and populated states for data-driven components.
- Dark and light themes.
- Dense and comfortable density.
- Narrow and wide layouts, including overflow and truncation.

Keep keyboard navigation, visible focus, Escape behavior, accessible labels and reduced-motion behavior working. Do not communicate state through colour alone.

## Mandatory visual QA workflow

Compilation and tests are necessary, but they do not prove that an interface is visually correct.

For every UI change:

1. Build and open the real desktop application and browser build for the changed view. Do not rely only on code inspection or a mock-up.
2. Render the workbench and affected real panes in dark and light, dense and comfortable, at the established 1440×900 and 1280×800 sizes. Add a narrow viewport capture when the layout can appear in a narrow window.
3. Compare the captures with the existing workbench and visual-system screenshots. Check for regressions outside the exact control being changed.
4. Inspect the full screen at normal size, then zoom affected regions to at least 300%. Check icon-to-border gaps, padding on all four sides, baseline alignment, text clipping, corner joins, border weights and 1 px/2 px offsets.
5. Compare repeated controls side by side. Inspect the same primitive in the workbench and in a real editor pane.
6. Inspect desktop and browser rendering independently; do not assume shared Rust code guarantees pixel-identical output.
7. Fix every visible defect, recapture the screenshots and inspect the corrected result.
8. Record each new defect and its fix in `docs/AUDIT.md`.

Use screenshot automation, image comparison and pixel/layout measurements where available. Automated diffs are supporting evidence, not a substitute for inspecting the actual screenshots. If a tool is unavailable, state that limitation and perform the strongest manual inspection available; never claim a visual check was performed if it was not.

## Workbench and audit

The workbench is a real application pane and a browser specimen. Keep it useful as a visual test surface, not a decorative gallery.

- Add a workbench specimen for every new or materially changed primitive.
- Show the relevant interaction states and keep the theme and density controls working.
- Verify the primitive in a real pane that uses it.
- Save fresh screenshots alongside the existing visual-system evidence in `docs/shots/visual-system/`.
- Update `docs/AUDIT.md` with the symptom, cause, fix and verification evidence.
- Preserve the token guard tests, contrast tests, kittest interaction coverage and shared-kit metric checks.

## Desktop and browser consistency

Desktop and browser are two supported surfaces of the same product. Keep the same semantic roles, type roles, spacing rules, component behavior and information hierarchy in both. Adapt only where platform constraints require it, and document any intentional difference. Do not allow the web build to become a looser, separately styled version of the desktop editor.

## Definition of done

A visual change is complete only when:

- It uses Stream's current tokens, primitives and shared kit without arbitrary styling.
- Icon alignment, optical spacing, border insets, padding, typography and component geometry are consistent.
- All applicable states, themes, densities and viewport sizes have been checked.
- Fresh desktop and browser screenshots have been inspected at normal size and close-up; visible defects have been corrected.
- The workbench and audit contain the required cases and evidence.
- Formatting, clippy, tests, wasm check and web build pass for the affected scope.
- Desktop and browser remain coherent, and any known limitation is stated honestly.

When uncertain, inspect a neighboring, already-approved Stream component and follow its token and primitive usage. Do not invent a new visual rule to solve a local spacing problem.
