# Local patches

This is a copy of `opencodepers-ui` at commit `6c3377b` (v0.2.0), pinned by
Stream's `Cargo.toml`. Stream patches the copy through a Cargo `[patch]` entry
so the kit widgets read Stream's Tier 3 corner radius tokens.

Changes from upstream `6c3377b`:

- `src/theme.rs`: `Theme` gains `radius` (control corner radius) and
  `overlay_radius` (overlay corner radius) fields, both set from the tokens by
  `Theme::with_radius(control, overlay)`. `Theme::new` keeps the old 4 px
  defaults. `Theme::apply` writes `radius` and `overlay_radius` into the egui
  widget, menu and window corner radii.
- Every component and primitive that painted `tokens::radius::CONTROL` now
  paints `theme.radius`; the modal frame paints `theme.overlay_radius`.
  `primitives::focus_ring` follows `theme.radius + 2`, `Join::corners` takes
  the radius as an argument, and the checkbox and checkbox-style toggle use
  `theme.radius` instead of the fixed 3 px. The accent picker swatches use
  `theme.radius` and `theme.radius + 2` instead of 5 px and 6 px.

Stream installs the theme with `theme.with_radius(kit.control, kit.overlay)`
where `components.kit.control` is the base corner radius (0..16 from Settings)
and `components.kit.overlay` is the derived overlay radius (base + 2).
