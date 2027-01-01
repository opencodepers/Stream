//! Infinite shader ground grid.
//!
//! A fullscreen triangle is rasterised, each fragment casts a ray through the
//! inverse view projection, intersects the y = 0 plane and writes the correct
//! depth for that intersection, so the grid occludes and is occluded exactly
//! like real geometry.

struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    viewport: vec4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;

struct GridOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

struct GridFrag {
    @location(0) color: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@vertex
fn vs_grid(@builtin(vertex_index) vertex_index: u32) -> GridOut {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let ndc = corners[vertex_index];
    var out: GridOut;
    out.clip_position = vec4<f32>(ndc, 0.0, 1.0);
    out.ndc = ndc;
    return out;
}

fn line_mask(xz: vec2<f32>, spacing: f32) -> f32 {
    let coordinates = xz / spacing;
    let width = fwidth(coordinates);
    let cell = abs(fract(coordinates - 0.5) - 0.5) / max(width, vec2<f32>(1e-6));
    return 1.0 - min(min(cell.x, cell.y), 1.0);
}

@fragment
fn fs_grid(input: GridOut) -> GridFrag {
    var out: GridFrag;

    let near_clip = vec4<f32>(input.ndc, 0.0, 1.0);
    let far_clip = vec4<f32>(input.ndc, 1.0, 1.0);
    let near_world = camera.inv_view_proj * near_clip;
    let far_world = camera.inv_view_proj * far_clip;
    let origin = near_world.xyz / near_world.w;
    let ray = far_world.xyz / far_world.w - origin;

    if (abs(ray.y) < 1e-6) {
        discard;
    }
    let t = -origin.y / ray.y;
    if (t <= 0.0) {
        discard;
    }
    let hit = origin + ray * t;

    let distance = length(hit - camera.eye.xyz);
    let fade = exp(-distance * 0.021);

    let minor = line_mask(hit.xz, 1.0);
    let major = line_mask(hit.xz, 10.0);

    let width = fwidth(hit.xz);
    let axis_x = 1.0 - smoothstep(0.0, max(width.y, 1e-6) * 1.5, abs(hit.z));
    let axis_z = 1.0 - smoothstep(0.0, max(width.x, 1e-6) * 1.5, abs(hit.x));

    var color = vec3<f32>(0.34, 0.35, 0.38);
    var alpha = minor * 0.10 + major * 0.30;

    if (axis_x > 0.0) {
        color = mix(color, vec3<f32>(0.55, 0.22, 0.24), axis_x);
        alpha = max(alpha, axis_x * 0.62);
    }
    if (axis_z > 0.0) {
        color = mix(color, vec3<f32>(0.24, 0.36, 0.62), axis_z);
        alpha = max(alpha, axis_z * 0.62);
    }

    alpha = alpha * fade;
    if (alpha < 0.004) {
        discard;
    }

    let clip = camera.view_proj * vec4<f32>(hit, 1.0);
    out.depth = clip.z / clip.w;
    // The target holds display-encoded bytes (see mesh.wgsl), so encode here.
    out.color = vec4<f32>(pow(color, vec3<f32>(1.0 / 2.2)), alpha);
    return out;
}
