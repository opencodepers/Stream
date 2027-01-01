//! Studio sky backdrop: a fullscreen triangle that reconstructs the view ray
//! and paints the same vertical gradient as the CPU still renderer (`sky()` in
//! render.rs), tone mapped and gamma encoded so the viewport matches a still.

struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    viewport: vec4<f32>, // z = 1 in the dark theme, 0 in the light theme
};

@group(0) @binding(0) var<uniform> camera: Camera;

struct SkyOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vertex_index: u32) -> SkyOut {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let ndc = corners[vertex_index];
    var out: SkyOut;
    out.clip_position = vec4<f32>(ndc, 1.0, 1.0);
    out.ndc = ndc;
    return out;
}

// Same transfer curve as render.rs::to_byte: filmic shoulder then gamma 2.2.
fn tonemap_byte(value: vec3<f32>) -> vec3<f32> {
    let mapped = vec3<f32>(1.0) - exp(-max(value, vec3<f32>(0.0)));
    return pow(mapped, vec3<f32>(1.0 / 2.2));
}

@fragment
fn fs_sky(input: SkyOut) -> @location(0) vec4<f32> {
    let near_clip = vec4<f32>(input.ndc, 0.0, 1.0);
    let far_clip = vec4<f32>(input.ndc, 1.0, 1.0);
    let near_world = camera.inv_view_proj * near_clip;
    let far_world = camera.inv_view_proj * far_clip;
    let direction = normalize(far_world.xyz / far_world.w - near_world.xyz / near_world.w);
    let t = clamp(direction.y * 0.5 + 0.5, 0.0, 1.0);
    var color: vec3<f32>;
    if camera.viewport.z > 0.5 {
        color = mix(vec3<f32>(0.08, 0.11, 0.16), vec3<f32>(0.35, 0.45, 0.60), t);
    } else {
        color = mix(vec3<f32>(1.456, 1.632, 1.960), vec3<f32>(0.822, 1.037, 1.394), t);
    }
    return vec4<f32>(tonemap_byte(color), 1.0);
}
