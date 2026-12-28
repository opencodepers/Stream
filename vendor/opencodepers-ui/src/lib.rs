//! OpenCodePers UI: a shared design system for professional desktop apps.
//!
//! Three layers:
//! * **Core** — [`tokens`], [`theme`], [`fonts`], [`icons`], [`primitives`]
//! * **Components** — [`components`], built only from Core
//! * **Themes** — [`Accent`] presets that change tokens, never component code
//!
//! ```no_run
//! # fn setup(ctx: &egui::Context) {
//! use opencodepers_ui::{Density, Mode, Theme};
//! opencodepers_ui::install(ctx, &Theme::new(opencodepers_ui::GROVE, Mode::Dark, Density::Compact));
//! # }
//! ```

pub mod components;
pub mod fonts;
pub mod icons;
pub mod primitives;
pub mod theme;
pub mod tokens;

pub use components::*;
pub use icons::Icon;
pub use theme::{Theme, ThemeExt, install, scope};
pub use tokens::{Accent, CORE, Density, GROVE, MUSLIN, Metrics, Mode, Palette, STREAM, TextRole};
