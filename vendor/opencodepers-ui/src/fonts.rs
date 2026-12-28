//! Inter for interface text and values, Source Code Pro for code. Both are
//! SIL OFL 1.1; licences are in `assets/`.

#[cfg(feature = "bundled-fonts")]
use egui::Id;
use egui::{Context, FontFamily, FontId};

const MEDIUM: &str = "ocp-medium";
const SEMIBOLD: &str = "ocp-semibold";

/// Grid-fit vertically only: baselines and x-heights stay sharp while letter
/// shapes and spacing stay true to the font, even at small sizes.
#[cfg(feature = "bundled-fonts")]
fn tweak() -> egui::FontTweak {
    egui::FontTweak {
        hinting_target: egui::epaint::text::HintingTarget::Smooth(
            egui::epaint::text::SmoothHinting {
                light: true,
                symmetric_rendering: true,
                preserve_linear_metrics: true,
            },
        ),
        ..Default::default()
    }
}

#[cfg(feature = "bundled-fonts")]
pub fn install(ctx: &Context) {
    use egui::{FontData, FontDefinitions};
    use std::sync::Arc;
    let done = Id::unique("opencodepers-ui/fonts");
    if ctx.data(|d| d.get_temp::<bool>(done)).is_some() {
        return;
    }
    let mut f = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        f.font_data.insert(
            name.into(),
            Arc::new(FontData::from_static(bytes).tweak(tweak())),
        );
    };
    add("Sans", include_bytes!("../assets/Inter-Regular.otf"));
    add(
        "Sans-Semibold",
        include_bytes!("../assets/Inter-SemiBold.otf"),
    );
    add(
        "Code",
        include_bytes!("../assets/SourceCodePro-Regular.ttf"),
    );
    f.families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "Sans".into());
    f.families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "Code".into());
    let fallback = f.families[&FontFamily::Proportional].clone();
    for (family, face) in [(MEDIUM, "Sans-Semibold"), (SEMIBOLD, "Sans-Semibold")] {
        let mut chain = vec![face.to_string()];
        chain.extend(fallback.iter().cloned());
        f.families.insert(FontFamily::Name(family.into()), chain);
    }
    ctx.set_fonts(f);
    ctx.data_mut(|d| d.insert_temp(done, true));
}

/// Without bundled fonts the host's font set is left untouched, and every
/// weight uses its proportional family.
#[cfg(not(feature = "bundled-fonts"))]
pub fn install(_ctx: &Context) {}

#[cfg(feature = "bundled-fonts")]
fn family(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}
#[cfg(not(feature = "bundled-fonts"))]
fn family(_name: &str) -> FontFamily {
    FontFamily::Proportional
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, family(MEDIUM))
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, family(SEMIBOLD))
}
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}
