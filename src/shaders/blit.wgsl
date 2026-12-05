//! Blits the offscreen 3D target into egui's render pass, adding a soft
//! vignette so the viewport reads as a framed render rather than a raw texture.

@group(0) @binding(0) var scene_texture: texture_2d<f32>;
@group(0) @binding(1) var scene_sampler: sampler;

struct BlitOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(@builtin(vertex_index) vertex_index: u32) -> BlitOut {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let corner = corners[vertex_index];
    var out: BlitOut;
    out.clip_position = vec4<f32>(corner, 0.0, 1.0);
    out.uv = vec2<f32>((corner.x + 1.0) * 0.5, 1.0 - (corner.y + 1.0) * 0.5);
    return out;
}

@fragment
fn fs_blit(input: BlitOut) -> @location(0) vec4<f32> {
    let scene = textureSample(scene_texture, scene_sampler, input.uv);
    let offset = input.uv - vec2<f32>(0.5, 0.5);
    let vignette = 1.0 - smoothstep(0.42, 0.86, length(offset) * 1.28) * 0.42;
    return vec4<f32>(scene.rgb * vignette, 1.0);
}
