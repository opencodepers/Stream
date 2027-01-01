//! Shaded mesh pass: a fixed key light plus up to four scene lights from Light
//! SOPs, hemispheric ambient and a rim term. The wireframe overlay shares the
//! same vertex stage. Lighting is computed in linear HDR and ends with the same
//! filmic shoulder + gamma 2.2 curve as the CPU still renderer, written to a
//! non-sRGB target, so the live viewport matches a still render on every
//! platform (desktop surface and browser canvas alike).

struct Light {
    position: vec4<f32>,   // xyz position, w = area width
    direction: vec4<f32>,  // xyz travel direction, w = area height
    color: vec4<f32>,
    params: vec4<f32>,     // x = kind, y = intensity, z = spot cone cosine, w = area shape
    extra: vec4<f32>,      // x = spot penumbra, y = spot falloff
};

struct Camera {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    viewport: vec4<f32>,
    lights: array<Light, 4>,
    light_count: vec4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) mask: f32,
};

struct VertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) mask: f32,
};

@vertex
fn vs_mesh(input: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip_position = camera.view_proj * vec4<f32>(input.position, 1.0);
    out.world_position = input.position;
    out.normal = input.normal;
    out.color = input.color;
    out.mask = input.mask;
    return out;
}

@vertex
fn vs_wire(input: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip_position = camera.view_proj * vec4<f32>(input.position, 1.0);
    // Nudge the line slightly toward the camera so the overlay never
    // z-fights with the shaded surface it annotates.
    out.clip_position.z = out.clip_position.z - 0.00035 * out.clip_position.w;
    out.world_position = input.position;
    out.normal = input.normal;
    out.color = input.color;
    out.mask = input.mask;
    return out;
}

const SKY: vec3<f32> = vec3<f32>(0.42, 0.44, 0.48);
const GROUND: vec3<f32> = vec3<f32>(0.055, 0.058, 0.064);

fn attenuation(distance: f32) -> f32 {
    return 1.0 / (1.0 + 0.08 * distance + 0.025 * distance * distance);
}

// The mesh pass draws both sides so imported or hand-built geometry can never
// turn inside out or pop as the camera moves. Flip the shading normal toward
// the eye for back faces; this is stable for closed solids because the depth
// buffer still hides their far side.
fn two_sided_normal(normal: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let n = normalize(normal);
    return select(-n, n, dot(n, camera.eye.xyz - world) >= 0.0);
}

// Same transfer curve as render.rs::to_byte: filmic shoulder then gamma 2.2.
fn tonemap_byte(value: vec3<f32>) -> vec3<f32> {
    let mapped = vec3<f32>(1.0) - exp(-max(value, vec3<f32>(0.0)));
    return pow(mapped, vec3<f32>(1.0 / 2.2));
}

@fragment
fn fs_mesh(input: VertexOut) -> @location(0) vec4<f32> {
    let normal = two_sided_normal(input.normal, input.world_position);
    let to_eye = normalize(camera.eye.xyz - input.world_position);
    let key = normalize(camera.light.xyz);

    // Wrapped diffuse keeps the unlit side readable without a light map.
    let key_wrap = max((dot(normal, key) + 0.25) / 1.25, 0.0);
    let key_half = normalize(key + to_eye);
    let key_spec = pow(max(dot(normal, key_half), 0.0), 48.0) * 0.22;

    let hemisphere = mix(GROUND, SKY, normal.y * 0.5 + 0.5);
    let bounce = max(dot(normal, normalize(vec3<f32>(-0.45, 0.15, -0.85))), 0.0) * 0.08;

    var direct = vec3<f32>(0.0);
    var ambient = vec3<f32>(0.0);

    for (var i: i32 = 0; i < 4; i = i + 1) {
        if f32(i) >= camera.light_count.x {
            break;
        }
        if ((u32(input.mask) >> u32(i)) & 1u) == 0u {
            continue;
        }
        let light = camera.lights[i];
        let kind = i32(light.params.x);
        let intensity = light.params.y;

        if kind == 0 || kind == 1 {
            let to_light = light.position.xyz - input.world_position;
            let distance = max(length(to_light), 0.001);
            let l = to_light / distance;
            let atten = attenuation(distance);
            var spot = 1.0;
            if kind == 1 {
                let cone = dot(-l, normalize(light.direction.xyz));
                let outer = light.params.z;
                let penumbra = clamp(light.extra.x, 0.0, 0.99);
                if penumbra > 0.0 {
                    let inner = cos(acos(clamp(outer, -1.0, 1.0)) * (1.0 - penumbra));
                    spot = smoothstep(inner, outer, cone);
                } else {
                    spot = smoothstep(outer, outer + 0.12, cone);
                }
                let falloff = max(light.extra.y, 0.0);
                if falloff > 0.0 {
                    spot = pow(spot, falloff);
                }
            }
            let diff = max(dot(normal, l), 0.0);
            let half_vector = normalize(l + to_eye);
            let spec = pow(max(dot(normal, half_vector), 0.0), 64.0) * 0.16;
            direct += light.color.rgb * (diff + spec) * atten * intensity * spot;
        } else if kind == 2 {
            let l = normalize(-light.direction.xyz);
            let diff = max(dot(normal, l), 0.0);
            let half_vector = normalize(l + to_eye);
            let spec = pow(max(dot(normal, half_vector), 0.0), 64.0) * 0.16;
            direct += light.color.rgb * (diff + spec) * intensity * 0.8;
        } else if kind == 3 {
            let travel = normalize(light.direction.xyz);
            var right = cross(travel, vec3<f32>(0.0, 1.0, 0.0));
            if length(right) < 0.001 {
                right = vec3<f32>(1.0, 0.0, 0.0);
            }
            right = normalize(right);
            let up = normalize(cross(right, travel));
            let half_w = light.position.w * 0.5;
            let half_h = light.direction.w * 0.5;
            var area = vec3<f32>(0.0);
            if light.params.w > 0.5 {
                for (var sample_index: i32 = 0; sample_index < 8; sample_index = sample_index + 1) {
                    let fi = f32(sample_index);
                    let u = (fi + 0.5) / 8.0;
                    let angle = fi * 2.39996323;
                    let radius = sqrt(u);
                    let local = vec2<f32>(radius * cos(angle), radius * sin(angle));
                    let source = light.position.xyz + right * local.x * half_w + up * local.y * half_h;
                    let to_light = source - input.world_position;
                    let distance = max(length(to_light), 0.001);
                    let l = to_light / distance;
                    let diff = max(dot(normal, l), 0.0);
                    area += light.color.rgb * diff * attenuation(distance) * 0.125;
                }
            } else {
                for (var sample_index: i32 = 0; sample_index < 4; sample_index = sample_index + 1) {
                    let sx = select(-1.0, 1.0, (sample_index & 1) == 1);
                    let sy = select(-1.0, 1.0, (sample_index & 2) == 2);
                    let source = light.position.xyz + right * sx * half_w + up * sy * half_h;
                    let to_light = source - input.world_position;
                    let distance = max(length(to_light), 0.001);
                    let l = to_light / distance;
                    let diff = max(dot(normal, l), 0.0);
                    area += light.color.rgb * diff * attenuation(distance) * 0.25;
                }
            }
            direct += area * intensity;
        } else if kind == 4 {
            ambient += light.color.rgb * intensity * 0.22;
        } else if kind == 5 {
            if light.extra.z > 0.5 {
                let sun_dir = normalize(light.position.xyz);
                let sun = max(dot(normal, sun_dir), 0.0) * 0.5;
                direct += light.direction.rgb * sun;
                ambient += light.color.rgb * (0.35 + 0.5 * (normal.y * 0.5 + 0.5));
            } else {
                ambient += mix(light.color.rgb * 0.06, light.color.rgb * 0.26, normal.y * 0.5 + 0.5) * intensity;
            }
        }
    }

    let base = input.color;
    var lit = base * (hemisphere * 0.42 + key_wrap * 0.58 + bounce);
    lit = lit + base * direct;
    lit = lit + base * ambient;
    let rim = pow(1.0 - max(dot(normal, to_eye), 0.0), 3.0) * 0.04;
    lit = lit + vec3<f32>(key_spec) * (0.35 + 0.65 * base);
    lit = lit + vec3<f32>(rim) * base;
    return vec4<f32>(tonemap_byte(lit), 1.0);
}

@fragment
fn fs_wire(input: VertexOut) -> @location(0) vec4<f32> {
    let to_eye = normalize(camera.eye.xyz - input.world_position);
    let normal = two_sided_normal(input.normal, input.world_position);
    let facing = max(dot(normal, to_eye), 0.0);
    let tint = mix(vec3<f32>(0.16, 0.18, 0.21), vec3<f32>(0.55, 0.58, 0.64), facing);
    return vec4<f32>(pow(tint, vec3<f32>(1.0 / 2.2)), 0.42);
}
