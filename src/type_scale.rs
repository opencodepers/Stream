//! Stream's typography layer: bundled fonts, the twelve type roles, text
//! elision and baseline snapping.
//!
//! The role table itself lives in the token engine (`tokens::TypeScale`,
//! Tier 1 sizes and Tier 2 roles). This module maps the families to bundled
//! font files, installs them once per egui context and provides the layout
//! rules every widget uses:
//!
//! - Source Sans 3 Regular, Medium and Semibold for UI, controls and copy.
//! - Inter Regular, Medium and SemiBold with **tabular digits** for numbers,
//!   micro-UI and data tables. The bundled Inter faces are remapped with
//!   `tools/tabular-inter.py` so U+0030..U+0039 use the font's `tnum` glyphs;
//!   egui cannot switch OpenType features at draw time.
//! - JetBrains Mono Regular for code, paths, keys and expressions.
//!
//! Labels elide with an ellipsis instead of wrapping: `elide` measures with
//! the active font and fits a char-boundary prefix plus `…` in the width;
//! `elide_end` and `middle_elide` are the char-count rules for compact
//! chrome and paths. Baselines are snapped to device pixels with
//! `baseline_y`; fonts are hinted vertically only so baselines stay crisp.

use std::sync::Arc;

use egui::{Color32, Context, FontFamily, FontId};

use crate::tokens::{self, TypeFamily, TypeRole, TypeRoleTokens};

/// The typography role name used by widgets and tests.
pub type Role = TypeRole;

/// Ellipsis character used by every truncation rule.
pub const ELLIPSIS: char = '…';

/// The egui font family name for a token family. `SansMedium` and
/// `SansSemibold` keep the kit's family names (`ocp-medium`, `ocp-semibold`)
/// so kit widgets draw Source Sans 3 too.
pub fn family_name(family: TypeFamily) -> &'static str {
    match family {
        TypeFamily::Sans => "stream-sans",
        TypeFamily::SansMedium => "ocp-medium",
        TypeFamily::SansSemibold => "ocp-semibold",
        TypeFamily::Inter => "inter",
        TypeFamily::InterMedium => "inter-medium",
        TypeFamily::InterSemibold => "inter-semibold",
        TypeFamily::Mono => "stream-mono",
    }
}

fn family(family: TypeFamily) -> FontFamily {
    FontFamily::Name(family_name(family).into())
}

/// Tokens of a role at the active density.
pub fn role_tokens(role: Role) -> TypeRoleTokens {
    crate::theme::tokens().type_scale.role(role)
}

/// The `FontId` for a resolved role.
pub fn font_for(role: &TypeRoleTokens) -> FontId {
    FontId::new(role.size, family(role.family))
}

/// The `FontId` for a role at the active density.
pub fn font(role: Role) -> FontId {
    font_for(&role_tokens(role))
}

/// `RichText` carrying a role's font, tracking and upper-casing. Callers add
/// colour.
pub fn rich(role: Role, text: impl Into<String>) -> egui::RichText {
    let t = role_tokens(role);
    let text = text.into();
    let text = if t.uppercase {
        text.to_uppercase()
    } else {
        text
    };
    let mut out = egui::RichText::new(text).font(font_for(&t));
    if t.tracking != 0.0 {
        out = out.extra_letter_spacing(t.tracking);
    }
    out
}

// ---- font installation -------------------------------------------------------

/// Vertical-only grid fitting, as in the shared kit: baselines and x-heights
/// snap to pixels while letter shapes and spacing keep the font's metrics.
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

fn chain(first: &str, then: &[&str], fallback: &[String]) -> Vec<String> {
    let mut out = vec![first.to_string()];
    out.extend(then.iter().map(|name| (*name).to_string()));
    out.extend(fallback.iter().cloned());
    out
}

/// Install Stream's bundled fonts once per egui context. Call it after the
/// kit's install (which installs the kit's own fonts) so the families below
/// take over; the kit's `ocp-medium` and `ocp-semibold` families are
/// re-pointed at Source Sans 3, and `Monospace` at JetBrains Mono.
pub fn install(ctx: &Context) {
    use egui::{FontData, FontDefinitions};
    let done = egui::Id::unique("stream/fonts");
    if ctx.data(|d| d.get_temp::<bool>(done)).is_some() {
        return;
    }
    let mut f = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        f.font_data.insert(
            name.to_owned(),
            Arc::new(FontData::from_static(bytes).tweak(tweak())),
        );
    };
    add(
        "stream-sans-regular",
        include_bytes!("../assets/fonts/SourceSans3-Regular.ttf"),
    );
    add(
        "stream-sans-medium",
        include_bytes!("../assets/fonts/SourceSans3-Medium.ttf"),
    );
    add(
        "stream-sans-semibold",
        include_bytes!("../assets/fonts/SourceSans3-Semibold.ttf"),
    );
    add(
        "stream-inter-regular",
        include_bytes!("../assets/fonts/Inter-Tabular-Regular.ttf"),
    );
    add(
        "stream-inter-medium",
        include_bytes!("../assets/fonts/Inter-Tabular-Medium.ttf"),
    );
    add(
        "stream-inter-semibold",
        include_bytes!("../assets/fonts/Inter-Tabular-SemiBold.ttf"),
    );
    add(
        "stream-mono-regular",
        include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    );

    // Default fallbacks for symbols and emoji come from the stock egui set.
    let proportional = f
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .clone();
    let monospace = f.families.entry(FontFamily::Monospace).or_default().clone();
    f.families
        .get_mut(&FontFamily::Proportional)
        .expect("proportional family always exists")
        .insert(0, "stream-sans-regular".to_owned());
    f.families
        .get_mut(&FontFamily::Monospace)
        .expect("monospace family always exists")
        .insert(0, "stream-mono-regular".to_owned());

    let named = |f: &mut FontDefinitions, name: &str, list: Vec<String>| {
        f.families.insert(FontFamily::Name(name.into()), list);
    };
    named(
        &mut f,
        "stream-sans",
        chain("stream-sans-regular", &[], &proportional),
    );
    named(
        &mut f,
        "ocp-medium",
        chain(
            "stream-sans-medium",
            &["stream-sans-regular"],
            &proportional,
        ),
    );
    named(
        &mut f,
        "ocp-semibold",
        chain(
            "stream-sans-semibold",
            &["stream-sans-medium", "stream-sans-regular"],
            &proportional,
        ),
    );
    named(
        &mut f,
        "inter",
        chain(
            "stream-inter-regular",
            &["stream-sans-regular"],
            &proportional,
        ),
    );
    named(
        &mut f,
        "inter-medium",
        chain(
            "stream-inter-medium",
            &["stream-inter-regular", "stream-sans-regular"],
            &proportional,
        ),
    );
    named(
        &mut f,
        "inter-semibold",
        chain(
            "stream-inter-semibold",
            &[
                "stream-inter-medium",
                "stream-inter-regular",
                "stream-sans-regular",
            ],
            &proportional,
        ),
    );
    named(
        &mut f,
        "stream-mono",
        chain("stream-mono-regular", &[], &monospace),
    );

    ctx.set_fonts(f);
    ctx.data_mut(|d| d.insert_temp(done, true));
}

// ---- truncation --------------------------------------------------------------

fn measure(ctx: &Context, text: &str, font: &FontId) -> f32 {
    ctx.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(text.to_owned(), font.clone(), Color32::TRANSPARENT)
            .size()
            .x
    })
}

/// Fit `text` into `max_width` measured in `font`. Text that fits is returned
/// unchanged; otherwise the longest char-boundary prefix that fits with a
/// trailing `…` is returned (trailing spaces before the ellipsis are dropped).
/// The result never wraps and never exceeds `max_width` unless even `…`
/// alone is wider, in which case `…` is returned.
pub fn elide(ctx: &Context, text: &str, font: &FontId, max_width: f32) -> String {
    if text.is_empty() || measure(ctx, text, font) <= max_width {
        return text.to_owned();
    }
    let ellipsis = ELLIPSIS.to_string();
    if measure(ctx, &ellipsis, font) > max_width {
        return ellipsis;
    }
    let chars: Vec<char> = text.chars().collect();
    let build = |count: usize| -> String {
        let mut out: String = chars[..count].iter().collect();
        let trimmed = out.trim_end().len();
        out.truncate(trimmed);
        out.push(ELLIPSIS);
        out
    };
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = lo + (hi - lo + 1) / 2;
        if measure(ctx, &build(mid), font) <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let out = build(lo);
    if measure(ctx, &out, font) > max_width {
        ellipsis
    } else {
        out
    }
}

/// Character rule for labels with a known slot: keep the text if it has at
/// most `max_chars` characters, otherwise cut to `max_chars - 1` characters
/// and append `…`.
pub fn elide_end(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 1 {
        return ELLIPSIS.to_string();
    }
    let mut out: String = chars[..max_chars - 1].iter().collect();
    let trimmed = out.trim_end().len();
    out.truncate(trimmed);
    out.push(ELLIPSIS);
    out
}

/// Character rule for paths and ids: keep the start and the end of the text
/// around a middle `…` so the leaf name stays readable.
pub fn middle_elide(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return text.to_owned();
    }
    if max_chars <= 1 {
        return ELLIPSIS.to_string();
    }
    let keep = max_chars - 1;
    let head = keep / 2;
    let tail = keep - head;
    let start: String = chars[..head].iter().collect();
    let end: String = chars[chars.len() - tail..].iter().collect();
    format!("{start}{ELLIPSIS}{end}")
}

// ---- pixel-snapped baselines ----------------------------------------------------

/// Round a y coordinate to a whole device pixel.
pub fn snap_baseline(y: f32, pixels_per_point: f32) -> f32 {
    (y * pixels_per_point).round() / pixels_per_point
}

/// Baseline y for a line of `role` whose box starts at `top`, snapped to a
/// whole device pixel. The glyph box (ascent plus descent, taken as 1.2 em)
/// is centred in the role's explicit line height, then the baseline sits
/// 0.94 em below the top of the glyph box (Source Sans 3, Inter and
/// JetBrains Mono all share that baseline ratio within 0.02 em).
pub fn baseline_y(top: f32, role: Role, pixels_per_point: f32) -> f32 {
    let t = role_tokens(role);
    let glyph_box = t.size * 1.2;
    let raw = top + (t.line_height - glyph_box) * 0.5 + t.size * 0.94;
    snap_baseline(raw, pixels_per_point.max(0.1))
}

/// Height of a role's line box.
pub fn line_height(role: Role) -> f32 {
    role_tokens(role).line_height
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::{Density, TYPE_COMFORTABLE, TYPE_DENSE};

    #[test]
    fn scale_has_twelve_ordered_roles_on_the_pixel_grid() {
        for (density, scale) in [
            (Density::Dense, TYPE_DENSE),
            (Density::Comfortable, TYPE_COMFORTABLE),
        ] {
            let all = scale.all();
            assert_eq!(all.len(), 12, "{density:?} has twelve roles");
            for (role, t) in all {
                let label = role.name();
                assert!(t.size >= 10.0, "{density:?}/{label} stays legible");
                assert!(
                    (t.size * 2.0 - (t.size * 2.0).round()).abs() < 1e-4,
                    "{density:?}/{label} size is on a half-pixel step: {}",
                    t.size
                );
                assert_eq!(
                    t.line_height,
                    t.line_height.round(),
                    "{density:?}/{label} line height is a whole pixel"
                );
                assert!(
                    t.line_height >= t.size * 1.15,
                    "{density:?}/{label} line height leaves room for descenders"
                );
                assert!(
                    t.line_height <= t.size * 1.6,
                    "{density:?}/{label} line height stays tight"
                );
                assert!(t.tracking >= 0.0 && t.tracking <= 1.0);
            }
            // Hierarchy: display > title > heading > section/label/body split.
            assert!(scale.display.size > scale.title.size);
            assert!(scale.title.size > scale.heading.size);
            assert!(scale.heading.size > scale.label.size);
            assert!(scale.label.size >= scale.body.size);
            assert!(scale.body.size > scale.caption.size);
            assert!(scale.label.size > scale.section.size);
            // Data roles share the body size so tables align with forms.
            assert_eq!(scale.data.size, scale.body.size);
            assert_eq!(scale.data_strong.size, scale.body.size);
            // Explicit line heights form a descending ladder too.
            assert!(scale.display.line_height > scale.title.line_height);
            assert!(scale.title.line_height > scale.heading.line_height);
            assert!(scale.body.line_height > scale.caption.line_height);
            assert!(scale.data.line_height < scale.body.line_height);
        }
    }

    #[test]
    fn families_weights_and_tracking_follow_the_roles() {
        for scale in [TYPE_DENSE, TYPE_COMFORTABLE] {
            use TypeFamily::*;
            let expected = [
                (Role::Display, SansSemibold, false, 0.0),
                (Role::Title, SansSemibold, false, 0.0),
                (Role::Heading, SansSemibold, false, 0.0),
                (Role::Section, SansSemibold, false, 0.2),
                (Role::Overline, InterMedium, true, 0.6),
                (Role::Label, SansMedium, false, 0.0),
                (Role::Body, Sans, false, 0.0),
                (Role::Caption, Sans, false, 0.0),
                (Role::Micro, InterMedium, false, 0.1),
                (Role::Data, Inter, false, 0.0),
                (Role::DataStrong, InterSemibold, false, 0.0),
                (Role::Code, Mono, false, 0.0),
            ];
            for (role, family, uppercase, tracking) in expected {
                let t = scale.role(role);
                assert_eq!(t.family, family, "{} family", role.name());
                assert_eq!(t.uppercase, uppercase, "{} case", role.name());
                assert!(
                    (t.tracking - tracking).abs() < 1e-6,
                    "{} tracking",
                    role.name()
                );
            }
            assert_eq!(family_name(Sans), "stream-sans");
            assert_eq!(family_name(SansMedium), "ocp-medium");
            assert_eq!(family_name(SansSemibold), "ocp-semibold");
            assert_eq!(family_name(Inter), "inter");
            assert_eq!(family_name(InterMedium), "inter-medium");
            assert_eq!(family_name(InterSemibold), "inter-semibold");
            assert_eq!(family_name(Mono), "stream-mono");
        }
    }

    #[test]
    fn comfortable_step_grows_sizes_and_line_heights() {
        for role in Role::ALL {
            let dense = TYPE_DENSE.role(role);
            let comfy = TYPE_COMFORTABLE.role(role);
            assert!(
                comfy.size >= dense.size,
                "{} grows or stays equal",
                role.name()
            );
            assert!(
                comfy.line_height >= dense.line_height,
                "{} line height grows or stays equal",
                role.name()
            );
            assert_eq!(dense.family, comfy.family, "families ignore density");
            assert_eq!(dense.uppercase, comfy.uppercase);
        }
        assert!(TYPE_COMFORTABLE.body.size > TYPE_DENSE.body.size);
        assert!(TYPE_COMFORTABLE.body.line_height > TYPE_DENSE.body.line_height);
        assert!(TYPE_COMFORTABLE.data.size > TYPE_DENSE.data.size);
    }

    #[test]
    fn baselines_snap_to_device_pixels_inside_the_line_box() {
        crate::theme::set_dark(true);
        for role in Role::ALL {
            let t = role_tokens(role);
            for ppp in [1.0_f32, 1.25, 2.0] {
                for top in [0.0_f32, 13.0, 21.5, 100.25] {
                    let y = baseline_y(top, role, ppp);
                    let device = y * ppp;
                    assert!(
                        (device - device.round()).abs() < 1e-3,
                        "{} baseline {y} at {ppp}x is on a device pixel",
                        role.name()
                    );
                    assert!(y > top, "{} baseline is below the line top", role.name());
                    assert!(
                        y < top + t.line_height,
                        "{} baseline stays inside the line box",
                        role.name()
                    );
                }
            }
            assert_eq!(line_height(role), t.line_height);
        }
        // A taller line box moves the baseline down by half the added height.
        assert!(baseline_y(0.0, Role::Title, 1.0) > baseline_y(0.0, Role::Caption, 1.0));
    }

    #[test]
    fn elision_rules_never_wrap_and_keep_head_and_tail() {
        let ctx = Context::default();
        install(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |_ui| {});
        out.textures_delta.clear();
        let ctx = &ctx;
        {
            let label_font = font(Role::Label);
            let full = "target/tmp/ui-shot-top";
            let natural = measure(ctx, full, &label_font);
            // Text that fits is untouched.
            assert_eq!(elide(ctx, full, &label_font, natural + 1.0), full);
            assert_eq!(elide(ctx, "top", &label_font, natural), "top");
            // Too long: ends in an ellipsis, fits the width and keeps a prefix.
            for max in [natural * 0.8, natural * 0.5, natural * 0.25] {
                let cut = elide(ctx, full, &label_font, max);
                assert!(cut.ends_with(ELLIPSIS), "{cut:?} ends with an ellipsis");
                assert!(
                    measure(ctx, &cut, &label_font) <= max + 0.01,
                    "{cut:?} fits in {max}"
                );
                assert!(!cut[..cut.len() - ELLIPSIS.len_utf8()].ends_with(' '));
            }
            // A width smaller than the ellipsis gives the ellipsis alone.
            assert_eq!(elide(ctx, full, &label_font, 0.5), "…");
            // Data and code roles measure the same digits to the same width:
            // 1111, 0000 and 8888 lay out identically in every Inter role.
            for role in [Role::Data, Role::DataStrong, Role::Micro, Role::Overline] {
                let f = font(role);
                let w1 = ctx.fonts_mut(|fonts| {
                    fonts
                        .layout_no_wrap("1111".to_owned(), f.clone(), Color32::TRANSPARENT)
                        .size()
                        .x
                });
                for digits in ["0000", "2222", "7777", "8888", "9999"] {
                    let w = ctx.fonts_mut(|fonts| {
                        fonts
                            .layout_no_wrap(digits.to_owned(), f.clone(), Color32::TRANSPARENT)
                            .size()
                            .x
                    });
                    assert!(
                        (w - w1).abs() < 0.01,
                        "{}: {digits} is as wide as 1111 ({w} vs {w1})",
                        role.name()
                    );
                }
            }
            // Mono lays every glyph on the same advance.
            let mono = font(Role::Code);
            let wi = ctx.fonts_mut(|fonts| {
                fonts
                    .layout_no_wrap("iiii".to_owned(), mono.clone(), Color32::TRANSPARENT)
                    .size()
                    .x
            });
            let wm = ctx.fonts_mut(|fonts| {
                fonts
                    .layout_no_wrap("MMMM".to_owned(), mono.clone(), Color32::TRANSPARENT)
                    .size()
                    .x
            });
            assert!(
                (wi - wm).abs() < 0.01,
                "mono advance is fixed: {wi} vs {wm}"
            );
            // Each role's font actually shapes text.
            for role in Role::ALL {
                let w = ctx.fonts_mut(|fonts| {
                    fonts
                        .layout_no_wrap("Stream 0123".to_owned(), font(role), Color32::TRANSPARENT)
                        .size()
                        .x
                });
                assert!(w > 0.0, "{} lays out text", role.name());
            }
        }
        // Character rules for fixed slots.
        assert_eq!(elide_end("soft_slab", 9), "soft_slab");
        assert_eq!(elide_end("soft_slab_high", 9), "soft_sla…");
        assert_eq!(elide_end("anything", 1), "…");
        assert_eq!(
            elide_end("a very long label that never fits", 12),
            "a very long…"
        );
        assert_eq!(elide_end("ab cd ef gh", 6), "ab cd…");
        assert_eq!(middle_elide("/obj/top_network", 16), "/obj/top_network");
        let cut = middle_elide("/very/long/path/to/top_network_final", 18);
        assert_eq!(cut.chars().count(), 18);
        assert!(cut.starts_with("/very"));
        assert!(cut.ends_with("final"));
        assert!(cut.contains(ELLIPSIS));
    }

    #[test]
    fn bundled_inter_faces_have_equal_digit_advances() {
        use ttf_parser::{Face, GlyphId};
        let faces: [&[u8]; 3] = [
            include_bytes!("../assets/fonts/Inter-Tabular-Regular.ttf"),
            include_bytes!("../assets/fonts/Inter-Tabular-Medium.ttf"),
            include_bytes!("../assets/fonts/Inter-Tabular-SemiBold.ttf"),
        ];
        for (index, bytes) in faces.into_iter().enumerate() {
            let face = Face::parse(bytes, 0).expect("bundled Inter parses");
            let mut advances = Vec::new();
            let mut glyphs = Vec::new();
            for digit in '0'..='9' {
                let id: GlyphId = face
                    .glyph_index(digit)
                    .unwrap_or_else(|| panic!("Inter face {index} has glyph {digit}"));
                glyphs.push(id);
                advances.push(
                    face.glyph_hor_advance(id)
                        .unwrap_or_else(|| panic!("Inter face {index} has advance for {digit}")),
                );
            }
            assert!(
                advances.windows(2).all(|pair| pair[0] == pair[1]),
                "Inter face {index} digits share one advance: {advances:?}"
            );
            assert!(advances[0] > 0);
            assert_eq!(face.units_per_em(), 2048);
        }
        // The data role selects the Inter family, not Source Sans 3 or mono.
        assert_eq!(TYPE_DENSE.data.family, TypeFamily::Inter);
        assert_eq!(TYPE_DENSE.data_strong.family, TypeFamily::InterSemibold);
        assert_eq!(TYPE_DENSE.micro.family, TypeFamily::InterMedium);
        assert_ne!(TYPE_DENSE.body.family, TYPE_DENSE.data.family);
    }
}
