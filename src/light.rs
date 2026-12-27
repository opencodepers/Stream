//! VEX light and shadow snippets on the existing scene lights.
//!
//! Both renderers (the offline direct/path renderer and the material renderer
//! used by VEX surfaces) call [`evaluate`] after their own shadow ray test, so
//! the viewport preview and the headless render agree.

use glam::Vec3;

use crate::nodes::LightData;
use crate::vex::{LightInput, LightProgram};

/// Default VEX Light snippet: a distance falloff, a facing-colour pattern and
/// a slightly wider spot cone.
pub const DEFAULT_VEX_LIGHT: &str = "// Rings of colour and a distance falloff.
float fall = 1.0 / (1.0 + 0.08 * @Ldist * @Ldist);
float rings = 0.5 + 0.5 * sin(@Ldist * 4.0);
@Cd = { 0.55 + 0.45 * rings, 0.25 + 0.65 * rings, 0.15 + 0.8 * (1.0 - rings) };
@intensity = @intensity * 5.0 * fall;
@alpha = clamp(@alpha * 0.9, 0.0, 1.0);
@cone = clamp(@cone * 1.35, 0.0, 1.0);";

/// Default VEX Shadow snippet: bands the shadow across the surface and keeps
/// the existing shadow test result as its start value.
pub const DEFAULT_VEX_SHADOW: &str = "// Band the shadow and soften it with ray depth.
float band = 0.2 + 0.8 * (0.5 + 0.5 * sin(@P.x * 6.0 + @P.z * 5.0));
@shadow = clamp(@shadow * band + 0.12 * @raydepth, 0.0, 1.0);";

/// A scene light with its optional compiled snippets. A snippet that fails to
/// compile is left as `None`, so the light falls back to its plain colour and
/// intensity and default shadows.
#[derive(Clone, Debug)]
pub struct CompiledLight {
    pub data: LightData,
    pub program: Option<LightProgram>,
    pub shadow_program: Option<LightProgram>,
}

/// Compile the selected snippets once for a render.
pub fn compile_lights(lights: &[LightData]) -> Vec<CompiledLight> {
    lights
        .iter()
        .map(|data| CompiledLight {
            data: data.clone(),
            program: compile_optional(data.light_source.as_deref(), "VEX Light"),
            shadow_program: compile_optional(data.shadow_source.as_deref(), "VEX Shadow"),
        })
        .collect()
}

fn compile_optional(source: Option<&str>, label: &str) -> Option<LightProgram> {
    let source = source?;
    if source.trim().is_empty() {
        return None;
    }
    LightProgram::compile(source, label).ok()
}

/// The compile result shown in the light pane: `None` means no error.
pub fn status(source: &str, label: &str) -> Option<String> {
    if source.trim().is_empty() {
        return None;
    }
    LightProgram::compile(source, label)
        .err()
        .map(|error| error.to_string())
}

/// Internal intensity per unit: legacy intensity, watts (683 lm/W style
/// visible-light efficacy) and lumens.
pub fn intensity_scale(units: u32) -> f32 {
    match units {
        1 => 12.0,
        2 => 12.0 / 683.0,
        _ => 1.0,
    }
}

/// Sample point on an area light. `u` and `v` are in 0..1. Rectangle samples
/// keep the legacy corners; a disk uses a uniform concentric mapping with
/// width and height as the two diameters.
pub fn area_sample_point(light: &LightData, u: f32, v: f32, right: Vec3, up: Vec3) -> Vec3 {
    if light.shape == 1 {
        let radius = u.clamp(0.0, 1.0).sqrt();
        let angle = std::f32::consts::TAU * v;
        light.position
            + right * (radius * angle.cos() * light.width * 0.5)
            + up * (radius * angle.sin() * light.height * 0.5)
    } else {
        let sx = u.clamp(0.0, 1.0) * 2.0 - 1.0;
        let sy = v.clamp(0.0, 1.0) * 2.0 - 1.0;
        light.position + right * (sx * light.width * 0.5) + up * (sy * light.height * 0.5)
    }
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let span = edge1 - edge0;
    let t = if span.abs() < 1e-6 {
        if value >= edge0 { 1.0 } else { 0.0 }
    } else {
        ((value - edge0) / span).clamp(0.0, 1.0)
    };
    t * t * (3.0 - 2.0 * t)
}

/// Spot cone factor from the cosine of the angle between the light axis and
/// the direction to the shading point. Zero penumbra keeps the legacy edge;
/// positive penumbra softens from the outer angle inward. Falloff is the
/// exponent on the resulting factor, so 1 keeps the legacy linear result.
pub fn spot_cone(light: &LightData, alignment: f32) -> f32 {
    let mut cone = if light.penumbra > 0.0 {
        let outer_angle = light.cone.clamp(-1.0, 1.0).acos();
        let inner_angle = (outer_angle * (1.0 - light.penumbra.clamp(0.0, 1.0))).max(0.0);
        let inner = inner_angle.cos().max(light.cone + 0.0001);
        smoothstep(light.cone, inner, alignment)
    } else {
        smoothstep(light.cone, light.cone + 0.12, alignment)
    };
    let falloff = if light.falloff > 0.0 {
        light.falloff
    } else {
        1.0
    };
    if falloff != 1.0 {
        cone = cone.max(0.0).powf(falloff);
    }
    cone
}

/// Match one glob pattern with `*` and `?` wildcards, ignoring ASCII case.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let text: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut p, mut t) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            mark = t;
            p += 1;
        } else if let Some(star_index) = star {
            p = star_index + 1;
            mark += 1;
            t = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

fn any_pattern(patterns: &str, title: &str, kind_label: &str) -> bool {
    let candidates = [
        title.to_string(),
        format!("/obj/{title}"),
        format!("/{title}"),
        kind_label.to_string(),
    ];
    patterns
        .split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace())
        .filter(|pattern| !pattern.is_empty())
        .any(|pattern| {
            candidates
                .iter()
                .any(|candidate| glob_match(pattern, candidate))
        })
}

/// True when a light with these include and exclude patterns affects a source
/// node. An empty include list means every object; exclude always wins.
pub fn light_links_to(include: &str, exclude: &str, title: &str, kind_label: &str) -> bool {
    if any_pattern(exclude, title, kind_label) {
        return false;
    }
    if include.trim().is_empty() {
        return true;
    }
    any_pattern(include, title, kind_label)
}

/// The values a renderer uses for one light sample.
#[derive(Clone, Copy, Debug)]
pub struct LightTerms {
    pub color: Vec3,
    pub intensity: f32,
    /// Spot cone falloff factor: 0 none, 1 full.
    pub cone: f32,
    /// Final shadow strength: 0 fully lit, 1 fully dark.
    pub shadow: f32,
}

/// Evaluate the shadow snippet, then the light snippet, for one shading point.
///
/// `default_shadow` is the result of the renderer's shadow ray test (0 lit, 1
/// blocked) and seeds both `@shadow` and `@alpha`. `default_cone` is the spot
/// cone falloff. The returned cone and shadow are clamped to 0..1.
pub fn evaluate(
    light: &CompiledLight,
    point: Vec3,
    normal: Vec3,
    to_light: Vec3,
    distance: f32,
    default_shadow: f32,
    default_cone: f32,
    ray_depth: f32,
) -> LightTerms {
    let data = &light.data;
    let base_color = clean_color(data.color);
    let base_intensity = clean_float(data.intensity).max(0.0) * intensity_scale(data.units);
    let default_shadow = clean_float(default_shadow).clamp(0.0, 1.0);
    let default_cone = clean_float(default_cone).clamp(0.0, 1.0);
    let to_light = to_light.try_normalize().unwrap_or(Vec3::Y);
    let normal = normal.try_normalize().unwrap_or(Vec3::Y);
    let mut input = LightInput {
        point,
        normal,
        to_light,
        distance: clean_float(distance),
        light_position: data.position,
        color: base_color,
        intensity: base_intensity,
        shadow: default_shadow,
        cone: default_cone,
        ray_depth: clean_float(ray_depth),
    };

    let mut shadow = default_shadow;
    if let Some(program) = &light.shadow_program {
        if let Ok(sample) = program.run(&input) {
            shadow = clean_float(sample.shadow).clamp(0.0, 1.0);
        }
    }
    input.shadow = shadow;

    let mut color = base_color;
    let mut intensity = base_intensity;
    let mut cone = default_cone;
    let mut alpha = shadow;
    if let Some(program) = &light.program {
        if let Ok(sample) = program.run(&input) {
            color = clean_color(sample.color);
            intensity = clean_float(sample.intensity).max(0.0);
            alpha = clean_float(sample.alpha).clamp(0.0, 1.0);
            cone = clean_float(sample.cone).clamp(0.0, 1.0);
        }
    }

    LightTerms {
        color,
        intensity,
        cone,
        shadow: alpha,
    }
}

fn clean_float(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

fn clean_color(color: Vec3) -> Vec3 {
    Vec3::new(
        clean_float(color.x).max(0.0),
        clean_float(color.y).max(0.0),
        clean_float(color.z).max(0.0),
    )
}

/// The small scene used by the VEX light docs shot and the headless render:
/// a lit floor, a torus above it and a spot light with VEX light and shadow
/// snippets. Both paths build the same graph so the pictures agree.
pub fn demo_graph() -> crate::graph::Graph {
    use crate::graph::Graph;
    use crate::nodes::{
        LIGHT_P_SHADER, LIGHT_P_SHADOW, LIGHT_P_SHADOW_VEX, LIGHT_P_VEX, NodeKind, Value,
    };

    fn add(graph: &mut Graph, title: &str, kind: NodeKind, pos: [f32; 2]) -> crate::graph::NodeId {
        let id = graph.add_node(kind, pos);
        if let Some(node) = graph.node_mut(id) {
            node.title = title.to_string();
        }
        id
    }

    let mut graph = Graph::new();
    let floor = add(&mut graph, "floor", NodeKind::Box, [0.0, 140.0]);
    if let Some(node) = graph.node_mut(floor) {
        node.params.0[0] = Value::Vec3(Vec3::new(5.2, 0.15, 5.2));
        node.params.0[1] = Value::Int(8);
    }
    let drop = add(&mut graph, "drop", NodeKind::Transform, [240.0, 140.0]);
    if let Some(node) = graph.node_mut(drop) {
        node.params.0[0] = Value::Vec3(Vec3::new(0.0, -0.075, 0.0));
    }
    let floor_tint = add(&mut graph, "floor_tint", NodeKind::Color, [480.0, 140.0]);
    if let Some(node) = graph.node_mut(floor_tint) {
        node.params.0[0] = Value::Color(Vec3::new(0.52, 0.56, 0.62));
        node.params.0[1] = Value::Color(Vec3::new(0.58, 0.6, 0.64));
    }
    graph.connect(floor, drop, 0);
    graph.connect(drop, floor_tint, 0);

    let ring = add(&mut graph, "ring", NodeKind::Torus, [0.0, 0.0]);
    if let Some(node) = graph.node_mut(ring) {
        node.params.0[0] = Value::Float(1.22);
        node.params.0[1] = Value::Float(0.42);
        node.params.0[2] = Value::Int(96);
        node.params.0[3] = Value::Int(40);
    }
    let lift = add(&mut graph, "lift", NodeKind::Transform, [240.0, 0.0]);
    if let Some(node) = graph.node_mut(lift) {
        node.params.0[0] = Value::Vec3(Vec3::new(0.0, 1.0, 0.0));
    }
    let ring_tint = add(&mut graph, "ring_tint", NodeKind::Color, [480.0, 0.0]);
    if let Some(node) = graph.node_mut(ring_tint) {
        node.params.0[0] = Value::Color(Vec3::new(0.78, 0.34, 0.16));
        node.params.0[1] = Value::Color(Vec3::new(0.98, 0.72, 0.38));
    }
    graph.connect(ring, lift, 0);
    graph.connect(lift, ring_tint, 0);

    let merge = add(&mut graph, "merge", NodeKind::Merge, [730.0, 70.0]);
    graph.connect(floor_tint, merge, 0);
    graph.connect(ring_tint, merge, 1);
    graph.set_display(Some(merge));

    let light = add(&mut graph, "vex_light", NodeKind::Light, [990.0, 70.0]);
    if let Some(node) = graph.node_mut(light) {
        node.params.0[0] = Value::Enum(1);
        node.params.0[1] = Value::Color(Vec3::new(1.0, 0.92, 0.8));
        node.params.0[2] = Value::Float(3.2);
        node.params.0[3] = Value::Vec3(Vec3::new(3.0, 4.6, 2.8));
        node.params.0[4] = Value::Vec3(Vec3::new(0.0, 0.35, 0.0));
        node.params.0[5] = Value::Float(56.0);
        node.params.0[LIGHT_P_SHADER] = Value::Enum(1);
        node.params.0[LIGHT_P_VEX] = Value::Text(DEFAULT_VEX_LIGHT.to_string());
        node.params.0[LIGHT_P_SHADOW] = Value::Enum(1);
        node.params.0[LIGHT_P_SHADOW_VEX] = Value::Text(DEFAULT_VEX_SHADOW.to_string());
    }
    graph.set_frame(24.0);
    graph
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::LightData;

    fn spot() -> LightData {
        LightData {
            kind: 1,
            position: Vec3::new(2.0, 4.0, 3.0),
            direction: Vec3::new(-0.4, -0.8, -0.6).normalize(),
            color: Vec3::new(1.0, 0.9, 0.8),
            intensity: 1.5,
            cone: 0.7,
            width: 1.0,
            height: 1.0,
            ..LightData::default()
        }
    }

    #[test]
    fn empty_snippets_keep_the_plain_light_and_default_shadow() {
        let compiled = compile_lights(&[spot()]);
        let terms = evaluate(
            &compiled[0],
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::Y,
            Vec3::new(0.5, 0.5, 0.0).normalize(),
            2.0,
            0.75,
            0.6,
            0.0,
        );
        assert_eq!(terms.color, spot().color);
        assert_eq!(terms.intensity, spot().intensity);
        assert_eq!(terms.shadow, 0.75);
        assert_eq!(terms.cone, 0.6);
    }

    #[test]
    fn light_snippet_reads_inputs_and_writes_all_outputs() {
        let mut light = spot();
        light.light_source = Some(
            "@Cd = { @P.x, @N.y, @Ldist * 0.1 };\n\
             @intensity = @intensity * 2.0 + @Lpos.x + @L.y;\n\
             @alpha = 0.25;\n\
             @cone = 0.5;\n"
                .to_string(),
        );
        let compiled = compile_lights(&[light]);
        let point = Vec3::new(0.5, 0.25, -0.75);
        let normal = Vec3::new(0.0, 0.8, 0.6).normalize();
        let to_light = Vec3::new(0.0, 1.0, 0.0);
        let terms = evaluate(&compiled[0], point, normal, to_light, 3.0, 1.0, 0.9, 0.0);
        assert!((terms.color.x - 0.5).abs() < 1e-5);
        assert!((terms.color.y - normal.y).abs() < 1e-5);
        assert!((terms.color.z - 0.3).abs() < 1e-5);
        assert!((terms.intensity - (1.5 * 2.0 + 2.0 + 1.0)).abs() < 1e-5);
        assert!((terms.shadow - 0.25).abs() < 1e-5);
        assert!((terms.cone - 0.5).abs() < 1e-5);
        // @Cd starts at the light's own colour.
        assert_eq!(compiled[0].data.color, spot().color);
    }

    #[test]
    fn shadow_snippet_starts_at_the_existing_shadow_result() {
        let mut light = spot();
        light.shadow_source = Some("@shadow = @shadow;".to_string());
        let compiled = compile_lights(&[light]);
        for blocked in [0.0, 1.0] {
            let terms = evaluate(
                &compiled[0],
                Vec3::ZERO,
                Vec3::Y,
                Vec3::Y,
                2.0,
                blocked,
                1.0,
                0.0,
            );
            assert_eq!(terms.shadow, blocked);
        }
        let mut light = spot();
        light.shadow_source =
            Some("@shadow = clamp(@shadow * 0.5 + 0.1 * @raydepth, 0.0, 1.0);".to_string());
        let compiled = compile_lights(&[light]);
        let blocked = evaluate(
            &compiled[0],
            Vec3::ZERO,
            Vec3::Y,
            Vec3::Y,
            2.0,
            1.0,
            1.0,
            2.0,
        );
        assert!((blocked.shadow - 0.7).abs() < 1e-5);
        let lit = evaluate(
            &compiled[0],
            Vec3::ZERO,
            Vec3::Y,
            Vec3::Y,
            2.0,
            0.0,
            1.0,
            2.0,
        );
        assert!((lit.shadow - 0.2).abs() < 1e-5);
    }

    #[test]
    fn compile_error_reports_and_falls_back_to_the_plain_light() {
        let mut light = spot();
        light.light_source = Some("@Cd = ;".to_string());
        let error = status(light.light_source.as_deref().unwrap(), "VEX Light")
            .expect("the bad snippet reports an error");
        assert!(!error.is_empty());
        let compiled = compile_lights(&[light]);
        assert!(compiled[0].program.is_none());
        let terms = evaluate(
            &compiled[0],
            Vec3::ZERO,
            Vec3::Y,
            Vec3::Y,
            2.0,
            0.4,
            0.8,
            0.0,
        );
        assert_eq!(terms.color, spot().color);
        assert_eq!(terms.intensity, spot().intensity);
        assert_eq!(terms.shadow, 0.4);
        assert_eq!(terms.cone, 0.8);
    }

    #[test]
    fn light_params_save_and_load_with_the_scene() {
        let graph = demo_graph();
        let playback = crate::anim::Playback::default();
        let text = graph.to_scene_json(&playback).expect("scene json");
        let (loaded, _) = crate::graph::Graph::from_scene_json(&text).expect("load scene");
        let before = graph.scene_lights(24.0);
        let after = loaded.scene_lights(24.0);
        assert_eq!(before.len(), 1);
        assert_eq!(after.len(), 1);
        assert_eq!(before[0].kind, 1);
        assert_eq!(after[0].kind, before[0].kind);
        assert_eq!(after[0].light_source, before[0].light_source);
        assert_eq!(after[0].shadow_source, before[0].shadow_source);
        assert_eq!(after[0].color, before[0].color);
        assert_eq!(after[0].intensity, before[0].intensity);
        assert_eq!(after[0].position, before[0].position);
        assert_eq!(after[0].cone, before[0].cone);
    }

    fn render_demo(lights: &[LightData], width: u32, height: u32) -> Vec<u8> {
        let mut graph = demo_graph();
        graph.set_frame(24.0);
        let geometry = graph.evaluate().expect("demo geometry");
        let mut viewport = crate::viewport::Camera::default();
        viewport.frame(&geometry);
        let camera = crate::render::RenderCamera {
            eye: viewport.eye(),
            target: viewport.target,
            up: Vec3::Y,
            fov_y: viewport.fov_y,
            ortho: false,
        };
        let settings = crate::render::RenderSettings {
            width,
            height,
            samples: 1,
            denoise: false,
            texture: None,
            path_trace: false,
            bounces: 1,
            ..crate::render::RenderSettings::default()
        };
        crate::render::render_outputs(&geometry, &camera, lights, &settings).beauty
    }

    #[test]
    fn direct_renderer_uses_vex_light_and_shadow() {
        let lights = demo_graph().scene_lights(24.0);
        let mut plain = lights.clone();
        plain[0].light_source = None;
        plain[0].shadow_source = None;
        let mut identity = plain.clone();
        identity[0].shadow_source = Some("@shadow = @shadow;".to_string());

        let plain_pixels = render_demo(&plain, 48, 32);
        let identity_pixels = render_demo(&identity, 48, 32);
        assert_eq!(
            plain_pixels, identity_pixels,
            "a shadow snippet that changes nothing matches default shadows"
        );

        let vex_pixels = render_demo(&lights, 48, 32);
        assert_ne!(
            vex_pixels, plain_pixels,
            "the VEX light changes the picture"
        );

        let mut no_shadow = lights.clone();
        no_shadow[0].light_source = None;
        no_shadow[0].shadow_source = Some("@shadow = 0.0;".to_string());
        let no_shadow_pixels = render_demo(&no_shadow, 48, 32);
        assert_ne!(
            no_shadow_pixels, plain_pixels,
            "the shadow snippet changes the shadow"
        );
    }

    #[test]
    fn material_renderer_uses_vex_light_and_shadow() {
        let mut graph = demo_graph();
        graph.set_frame(24.0);
        let geometry = graph.evaluate().expect("demo geometry");
        let lights = graph.scene_lights(24.0);
        let mut plain = lights.clone();
        plain[0].light_source = None;
        plain[0].shadow_source = None;
        let mut identity = plain.clone();
        identity[0].shadow_source = Some("@shadow = @shadow;".to_string());
        let material = crate::shader::SurfaceShader::fixed(crate::shader::Shaded::diffuse(
            Vec3::new(0.7, 0.7, 0.7),
        ));
        let camera = crate::matrender::Camera {
            eye: Vec3::new(5.5, 4.2, 6.0),
            target: Vec3::new(0.0, 0.3, 0.0),
            up: Vec3::Y,
            fov_y: 45f32.to_radians(),
        };
        let render = |lights: &[LightData]| {
            let mesh = crate::matrender::mesh_from_geometry(&geometry, material.clone());
            crate::matrender::render_lights(&[mesh], &camera, lights, Vec3::splat(0.04), 48, 32)
                .0
                .to_rgba8()
        };
        let plain_pixels = render(&plain);
        let identity_pixels = render(&identity);
        assert_eq!(plain_pixels, identity_pixels);
        let vex_pixels = render(&lights);
        assert_ne!(vex_pixels, plain_pixels);
        let mut no_shadow = lights.clone();
        no_shadow[0].light_source = None;
        no_shadow[0].shadow_source = Some("@shadow = 0.0;".to_string());
        assert_ne!(render(&no_shadow), plain_pixels);
    }
}

#[cfg(test)]
mod lighting_tests {
    use super::*;

    #[test]
    fn area_rect_and_disk_samples_differ() {
        let mut light = LightData::default();
        light.kind = 3;
        light.width = 4.0;
        light.height = 2.0;
        light.position = Vec3::ZERO;
        let (right, up) = (Vec3::X, Vec3::Z);
        light.shape = 0;
        let rect = area_sample_point(&light, 0.25, 0.75, right, up);
        assert!((rect - Vec3::new(-1.0, 0.0, 0.5)).length() < 1e-5);
        light.shape = 1;
        let disk = area_sample_point(&light, 0.25, 0.0, right, up);
        assert!((disk - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);
        assert!((rect - disk).length() > 0.1);
        let corner = area_sample_point(&light, 1.0, 0.25, right, up);
        assert!((corner - Vec3::new(0.0, 0.0, 1.0)).length() < 1e-5);
    }

    #[test]
    fn units_scale_intensity_and_link_patterns() {
        assert_eq!(intensity_scale(0), 1.0);
        assert_eq!(intensity_scale(1), 12.0);
        assert!((intensity_scale(2) * 683.0 - 12.0).abs() < 1e-4);
        assert!(light_links_to("ball_*", "", "ball_left", "Sphere"));
        assert!(!light_links_to(
            "ball_*",
            "ball_right",
            "ball_right",
            "Sphere"
        ));
        assert!(light_links_to("", "", "anything", "Sphere"));
        assert!(light_links_to("/obj/ball_left", "", "ball_left", "Sphere"));
        assert!(!light_links_to("light_?", "", "light_", "Sphere"));
    }

    #[test]
    fn spot_penumbra_and_falloff_soften_and_darken_the_edge() {
        let mut light = LightData::default();
        light.kind = 1;
        light.cone = 40.0f32.to_radians().cos();
        light.falloff = 1.0;
        let midway = (light.cone + 1.0) * 0.5;
        light.penumbra = 0.0;
        let hard = spot_cone(&light, midway);
        light.penumbra = 0.8;
        let soft = spot_cone(&light, midway);
        assert!(soft < hard, "penumbra must soften the spot edge");
        assert!((spot_cone(&light, 1.0) - 1.0).abs() < 1e-5);
        light.penumbra = 0.0;
        light.falloff = 3.0;
        let dim = spot_cone(&light, midway);
        assert!(dim < hard, "higher falloff must darken the spot edge");
    }
}
