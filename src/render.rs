//! An offline CPU still renderer.
//!
//! The viewport is a real-time rasterizer. This module is the offline path: it
//! traces camera rays against the display geometry, shades with the scene
//! lights, tests shadows and supersamples each pixel. It maps image textures
//! through the `uv` attribute, writes beauty and utility AOVs, and filters
//! sampling noise with an edge-aware denoiser guided by the normal and depth
//! buffers.

use glam::{Vec2, Vec3};

use crate::geometry::Geometry;
use crate::light::CompiledLight;
use crate::nodes::LightData;

#[derive(Clone, Copy, Debug)]
pub struct RenderCamera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    /// Parallel rays at the Scene View scale, matching an orthographic view.
    pub ortho: bool,
}

/// An image texture used by the offline renderer.
#[derive(Clone, Debug)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    /// Row-major linear colours, one entry per pixel.
    pub rgb: Vec<Vec3>,
}

impl Texture {
    /// Load a PNG, JPEG or binary/ASCII PPM file.
    pub fn load(path: &std::path::Path) -> Result<Texture, String> {
        let data = std::fs::read(path).map_err(|error| {
            format!("Texture '{}': could not read file: {error}", path.display())
        })?;
        if data.starts_with(b"P6") || data.starts_with(b"P3") {
            return load_ppm(&data);
        }
        let texture = crate::texture::Texture::from_bytes(&data, &path.display().to_string())?;
        Ok(Texture {
            width: texture.width,
            height: texture.height,
            rgb: texture.rgb,
        })
    }

    /// Load any texture reference (path or inline base64).
    pub fn load_reference(reference: &str) -> Result<Texture, String> {
        let texture = crate::texture::Texture::load_reference(reference)?;
        Ok(Texture {
            width: texture.width,
            height: texture.height,
            rgb: texture.rgb,
        })
    }

    /// A magenta placeholder used when a texture is missing or bad.
    pub fn placeholder() -> Texture {
        let texture = crate::texture::Texture::placeholder();
        Texture {
            width: texture.width,
            height: texture.height,
            rgb: texture.rgb,
        }
    }

    /// A test pattern with `size` / 8 square cells.
    #[allow(dead_code)]
    pub fn checker(size: u32, a: Vec3, b: Vec3) -> Texture {
        let size = size.clamp(2, 1024);
        let cell = (size / 8).max(1);
        let mut rgb = Vec::with_capacity((size * size) as usize);
        for y in 0..size {
            for x in 0..size {
                let odd = (x / cell + y / cell) % 2 == 1;
                rgb.push(if odd { b } else { a });
            }
        }
        Texture {
            width: size,
            height: size,
            rgb,
        }
    }

    /// Bilinear sample with repeat wrapping.
    pub(crate) fn sample(&self, uv: Vec2) -> Vec3 {
        self.sample_wrapped(uv, Vec2::ONE, Vec2::ZERO, crate::texture::WrapMode::Repeat)
    }

    /// Bilinear sample with a wrap mode, tiling and offset.
    pub(crate) fn sample_wrapped(
        &self,
        uv: Vec2,
        tiling: Vec2,
        offset: Vec2,
        wrap: crate::texture::WrapMode,
    ) -> Vec3 {
        if self.width == 0 || self.height == 0 || self.rgb.is_empty() {
            return Vec3::ONE;
        }
        let coord = Vec2::new(uv.x * tiling.x + offset.x, uv.y * tiling.y + offset.y);
        let wrap_coord = |value: f32| match wrap {
            crate::texture::WrapMode::Repeat => value.rem_euclid(1.0),
            crate::texture::WrapMode::Clamp => value.clamp(0.0, 1.0),
            crate::texture::WrapMode::Mirror => {
                let t = value.rem_euclid(2.0);
                if t > 1.0 { 2.0 - t } else { t }
            }
        };
        let u = wrap_coord(coord.x) * self.width as f32 - 0.5;
        let v = wrap_coord(coord.y) * self.height as f32 - 0.5;
        let x0 = u.floor() as i32;
        let y0 = v.floor() as i32;
        let tx = u - u.floor();
        let ty = v - v.floor();
        let at = |x: i32, y: i32| {
            let index = |value: i32, size: i32| match wrap {
                crate::texture::WrapMode::Repeat => value.rem_euclid(size),
                crate::texture::WrapMode::Clamp => value.clamp(0, size - 1),
                crate::texture::WrapMode::Mirror => {
                    let period = size * 2;
                    let m = value.rem_euclid(period);
                    if m >= size { period - 1 - m } else { m }
                }
            };
            let x = index(x, self.width as i32) as usize;
            let y = index(y, self.height as i32) as usize;
            self.rgb[y * self.width as usize + x]
        };
        let top = at(x0, y0).lerp(at(x0 + 1, y0), tx);
        let bottom = at(x0, y0 + 1).lerp(at(x0 + 1, y0 + 1), tx);
        top.lerp(bottom, ty)
    }
}

#[derive(Clone, Debug)]
pub struct RenderSettings {
    pub width: u32,
    pub height: u32,
    /// Rays per pixel: 1 is fast, 4 is a clean still.
    pub samples: u32,
    /// Filter sampling noise with the normal and depth guides.
    pub denoise: bool,
    /// Optional image texture, sampled through `uv`.
    pub texture: Option<Texture>,
    /// Trace secondary bounces instead of shading a single camera hit.
    pub path_trace: bool,
    /// Maximum path length when `path_trace` is on.
    pub bounces: u32,
    /// Focus distance in world units. 0 focuses on the camera target.
    pub focus_distance: f32,
    /// Lens f-stop. 0 keeps the pinhole camera.
    pub f_stop: f32,
    /// Focal length in millimetres, used for the aperture radius.
    pub focal_mm: f32,
    /// Sensor width in millimetres, used for the aperture radius.
    pub sensor_mm: f32,
    /// Shutter interval in frames, centred on the rendered frame. 0 is off.
    pub shutter: f32,
    /// Geometry time samples inside the shutter.
    pub motion_samples: u32,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            width: 800,
            height: 450,
            samples: 2,
            denoise: true,
            texture: None,
            path_trace: false,
            bounces: 3,
            focus_distance: 0.0,
            f_stop: 0.0,
            focal_mm: 50.0,
            sensor_mm: 36.0,
            shutter: 0.0,
            motion_samples: 4,
        }
    }
}

/// Tone-map linear colour into RGBA bytes, the same way the beauty pass does.
pub fn encode_beauty(color: &[Vec3]) -> Vec<u8> {
    let mut out = vec![0u8; color.len() * 4];
    for (pixel, value) in color.iter().enumerate() {
        let index = pixel * 4;
        out[index] = to_byte(value.x);
        out[index + 1] = to_byte(value.y);
        out[index + 2] = to_byte(value.z);
        out[index + 3] = 255;
    }
    out
}

/// Beauty and utility buffers, each row-major RGBA at the render size.
pub struct RenderOutput {
    pub beauty: Vec<u8>,
    pub beauty_f32: Vec<Vec3>,
    pub normal: Vec<u8>,
    pub depth: Vec<u8>,
    pub depth_f32: Vec<f32>,
    pub albedo: Vec<u8>,
    pub uv: Vec<u8>,
    /// Raw float utility passes for EXR layers.
    pub normal_f32: Vec<Vec3>,
    pub albedo_f32: Vec<Vec3>,
    pub uv_f32: Vec<Vec2>,
    pub position_f32: Vec<Vec3>,
    pub object_id_f32: Vec<f32>,
}

struct Triangle {
    a: Vec3,
    b: Vec3,
    c: Vec3,
    na: Vec3,
    nb: Vec3,
    nc: Vec3,
    color: Vec3,
    uv_a: Vec2,
    uv_b: Vec2,
    uv_c: Vec2,
    has_uv: bool,
    object_id: f32,
    light_link_mask: u32,
}

enum Bvh {
    Leaf {
        min: Vec3,
        max: Vec3,
        triangles: Vec<usize>,
    },
    Branch {
        min: Vec3,
        max: Vec3,
        left: Box<Bvh>,
        right: Box<Bvh>,
    },
}

struct Hit {
    t: f32,
    normal: Vec3,
    color: Vec3,
    uv: Vec2,
    has_uv: bool,
    object_id: f32,
    light_link_mask: u32,
}

struct Shaded {
    color: Vec3,
    normal: Vec3,
    albedo: Vec3,
    uv: Vec2,
    depth: f32,
    hit: bool,
    position: Vec3,
    object_id: f32,
}

/// The environment light that the CPU renderers trace with importance
/// sampling: the first Environment light in scene order with a valid map.
struct EnvironmentBinding {
    light_index: usize,
    env: crate::envmap::ResolvedEnv,
}

/// Render the geometry and return the beauty pass as row-major RGBA bytes.
#[allow(dead_code)]
pub fn render(
    geometry: &Geometry,
    camera: &RenderCamera,
    lights: &[LightData],
    settings: &RenderSettings,
) -> Vec<u8> {
    render_outputs(geometry, camera, lights, settings).beauty
}

/// Render beauty, normal, depth, albedo and UV buffers.
/// Render at `frame` with motion blur. A static scene or a zero shutter
/// costs exactly one render. A moving scene averages sub-frame renders
/// sampled inside the shutter and keeps the centre-frame AOVs.
pub fn render_motion_blur(
    graph: &mut crate::graph::Graph,
    geometry: &Geometry,
    camera: &RenderCamera,
    lights: &[LightData],
    settings: &RenderSettings,
    frame: f32,
) -> RenderOutput {
    let shutter = settings.shutter.max(0.0);
    let motion_samples = settings.motion_samples.clamp(1, 32);
    if shutter <= 0.0 || motion_samples <= 1 || !graph.has_animated_geometry() {
        return render_outputs(geometry, camera, lights, settings);
    }
    let mut base = render_outputs(geometry, camera, lights, settings);
    let sub_samples = settings.samples.div_ceil(motion_samples).max(1);
    let mut sub = settings.clone();
    sub.samples = sub_samples;
    sub.denoise = false;
    let mut sum = vec![Vec3::ZERO; base.beauty_f32.len()];
    let mut weight = 0u32;
    for index in 0..motion_samples {
        let t = frame + shutter * ((index as f32 + 0.5) / motion_samples as f32 - 0.5);
        let Some(sample) = graph.evaluate_at(t) else {
            continue;
        };
        let output = render_outputs(&sample, camera, lights, &sub);
        for (total, value) in sum.iter_mut().zip(&output.beauty_f32) {
            *total += *value;
        }
        weight += 1;
    }
    if weight > 0 {
        let inv = 1.0 / weight as f32;
        for value in &mut sum {
            *value *= inv;
        }
        base.beauty = encode_beauty(&sum);
        base.beauty_f32 = sum;
    }
    base
}

fn volume_fields(
    geometry: &Geometry,
) -> (
    Option<&crate::geometry_types::VolumeData>,
    Option<&crate::geometry_types::VolumeData>,
    Option<&crate::geometry_types::VolumeData>,
) {
    let find = |name: &str| {
        geometry
            .volumes
            .iter()
            .find(|volume| volume.name.eq_ignore_ascii_case(name))
    };
    (find("density"), find("temperature"), find("fuel"))
}

/// Slab test of a ray against an axis aligned box. Returns the entry and exit
/// distances along `dir` when the ray hits.
fn ray_aabb(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<(f32, f32)> {
    let o = [origin.x, origin.y, origin.z];
    let d = [dir.x, dir.y, dir.z];
    let lo = [min.x, min.y, min.z];
    let hi = [max.x, max.y, max.z];
    let mut t_min = 0.0f32;
    let mut t_max = f32::INFINITY;
    for axis in 0..3 {
        if d[axis].abs() < 1e-8 {
            if o[axis] < lo[axis] || o[axis] > hi[axis] {
                return None;
            }
        } else {
            let mut t0 = (lo[axis] - o[axis]) / d[axis];
            let mut t1 = (hi[axis] - o[axis]) / d[axis];
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            t_min = t_min.max(t0);
            t_max = t_max.min(t1);
            if t_min > t_max {
                return None;
            }
        }
    }
    Some((t_min, t_max))
}

/// Front-to-back ray-march of the volume payloads, composited over the shaded
/// image. Runs only when the first volume asks for the "Volume" display.
fn composite_volume(
    color: &mut [Vec3],
    geometry: &Geometry,
    camera: &RenderCamera,
    settings: &RenderSettings,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    tan: f32,
    ortho_half: f32,
    aspect: f32,
) {
    let Some(volume_settings) = crate::geometry_types::volume_settings(geometry) else {
        return;
    };
    if !crate::geometry_types::volume_is_volume_display(geometry) {
        return;
    }
    let width = settings.width as usize;
    let height = settings.height as usize;
    if width == 0 || height == 0 || color.len() < width * height {
        return;
    }
    let (density_volume, temperature_volume, fuel_volume) = volume_fields(geometry);
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for volume in &geometry.volumes {
        min = min.min(volume.world_min());
        max = max.max(volume.world_max());
    }
    let min_step = geometry
        .volumes
        .iter()
        .map(|volume| volume.voxel_size.min_element())
        .fold(f32::INFINITY, f32::min);
    if !min_step.is_finite() || min_step <= 1e-5 {
        return;
    }
    let field = volume_settings.field.as_str();
    let opacity = volume_settings.opacity;
    let density_scale = volume_settings.density_scale;
    let temperature_scale = volume_settings.temperature_scale;
    let fire_intensity = volume_settings.fire_intensity;
    if opacity <= 0.0 && fire_intensity <= 0.0 {
        return;
    }
    for y in 0..height {
        for x in 0..width {
            let pixel = y * width + x;
            let px = (x as f32 + 0.5) / width as f32 * 2.0 - 1.0;
            let py = 1.0 - (y as f32 + 0.5) / height as f32 * 2.0;
            let (origin, dir) = if camera.ortho {
                (
                    camera.eye + right * px * ortho_half * aspect + up * py * ortho_half,
                    forward,
                )
            } else {
                (
                    camera.eye,
                    (forward + right * px * tan * aspect + up * py * tan).normalize_or(forward),
                )
            };
            let Some((t_enter, t_exit)) = ray_aabb(origin, dir, min, max) else {
                continue;
            };
            let span = t_exit - t_enter;
            if span <= 1e-5 {
                continue;
            }
            let steps = ((span / (min_step * 0.45)).ceil() as usize).clamp(48, 192);
            let dt = span / steps as f32;
            let mut trans = 1.0f32;
            let mut acc = Vec3::ZERO;
            for step in 0..steps {
                let t = t_enter + (step as f32 + 0.5) * dt;
                let position = origin + dir * t;
                let density = density_volume.map_or(0.0, |v| v.sample(position).max(0.0));
                let temperature = temperature_volume.map_or(0.0, |v| v.sample(position).max(0.0));
                let fuel = fuel_volume.map_or(0.0, |v| v.sample(position).max(0.0));
                let t_scaled = (temperature * temperature_scale * 0.62).clamp(0.0, 1.6);
                let density_amount = (density * density_scale).max(0.0);
                let (emission, sigma) = match field {
                    "Smoke" | "Density" => (
                        Vec3::new(0.46, 0.50, 0.56) * (density_amount * 7.0),
                        opacity * density_amount * 18.0,
                    ),
                    "Temperature" => (
                        crate::geometry_types::fire_ramp(t_scaled)
                            * (t_scaled * fire_intensity * 1.1 * density_amount * 7.0),
                        opacity * density_amount * 18.0 + opacity * 0.01,
                    ),
                    "Fuel" => (
                        Vec3::new(0.10, 0.62, 0.55) * (fuel * 6.0),
                        opacity * density_amount * 18.0 + opacity * 0.02,
                    ),
                    // Fire: emission and absorption both follow the smoke
                    // density so the hot core stays bright behind the cool
                    // rim instead of being eaten by its own absorption.
                    _ => {
                        // Cool smoke at the rim of a flame is nearly
                        // transparent; the hot core absorbs and glows, so the
                        // bright centre is not hidden behind a dark shell.
                        let hot = (t_scaled * 1.3).clamp(0.0, 1.0);
                        (
                            crate::geometry_types::fire_ramp(t_scaled)
                                * (t_scaled.powf(1.1) * fire_intensity * 27.0 * density_amount)
                                + Vec3::new(0.30, 0.32, 0.36) * (density_amount * 1.5),
                            opacity * density_amount * 72.0 * (0.15 + 0.85 * hot * hot),
                        )
                    }
                };
                if sigma > 1e-6 || emission.max_element() > 1e-6 {
                    acc += trans * emission * dt;
                    trans *= (-sigma * dt).exp();
                    if trans < 0.01 {
                        break;
                    }
                }
            }
            let acc = acc.clamp(Vec3::ZERO, Vec3::splat(8.0));
            color[pixel] = acc + trans * color[pixel];
        }
    }
}

pub fn render_outputs(
    geometry: &Geometry,
    camera: &RenderCamera,
    lights: &[LightData],
    settings: &RenderSettings,
) -> RenderOutput {
    let width = settings.width.max(1) as usize;
    let height = settings.height.max(1) as usize;
    let samples = settings.samples.clamp(1, 64);
    let forward = (camera.target - camera.eye)
        .try_normalize()
        .unwrap_or(Vec3::NEG_Z);
    let right = forward.cross(camera.up).try_normalize().unwrap_or(Vec3::X);
    let up = right.cross(forward);
    let aspect = width as f32 / height as f32;
    let tan = (camera.fov_y * 0.5).tan();
    let ortho_half = camera.eye.distance(camera.target) * tan;
    // Thin lens: aperture radius comes from the focal length, f-stop and
    // sensor width. A zero f-stop keeps the pinhole camera.
    let lens_radius = if settings.f_stop > 0.0 && !camera.ortho {
        (settings.focal_mm.max(1.0) / 1000.0) / (2.0 * settings.f_stop)
            * (settings.sensor_mm.max(1.0) / 36.0)
    } else {
        0.0
    };
    let target_distance = camera.eye.distance(camera.target).max(0.001);
    let focus_distance = if settings.focus_distance > 0.0 {
        settings.focus_distance
    } else {
        target_distance
    };
    let focus_point = camera.eye + forward * focus_distance;
    let triangles = triangles(geometry, forward, right, up);
    let bvh = build_bvh(&triangles);
    let compiled = crate::light::compile_lights(lights);
    let environment = lights
        .iter()
        .take(4)
        .enumerate()
        .find_map(|(light_index, light)| {
            (light.kind == 5).then(|| {
                crate::envmap::resolve(light)
                    .ok()
                    .map(|env| EnvironmentBinding { light_index, env })
            })?
        });

    let pixels = width * height;
    let mut color = vec![Vec3::ZERO; pixels];
    let mut normals = vec![Vec3::ZERO; pixels];
    let mut albedo = vec![Vec3::ZERO; pixels];
    let mut uvs = vec![Vec2::ZERO; pixels];
    let mut depth_sum = vec![0.0f32; pixels];
    let mut positions = vec![Vec3::ZERO; pixels];
    let mut object_ids = vec![0.0f32; pixels];
    let mut hits = vec![0u32; pixels];

    for y in 0..height {
        for x in 0..width {
            let pixel = y * width + x;
            for sample in 0..samples {
                let jx = hash01(x as u32, y as u32, sample * 2 + 1);
                let jy = hash01(x as u32, y as u32, sample * 2 + 2);
                let px = (x as f32 + jx) / width as f32 * 2.0 - 1.0;
                let py = 1.0 - (y as f32 + jy) / height as f32 * 2.0;
                let (origin, direction) = if camera.ortho {
                    (
                        camera.eye + right * px * ortho_half * aspect + up * py * ortho_half,
                        forward,
                    )
                } else if lens_radius > 0.0 {
                    let radius =
                        lens_radius * hash01(x as u32, y as u32, 0x1000 + sample * 2 + 1).sqrt();
                    let angle =
                        std::f32::consts::TAU * hash01(x as u32, y as u32, 0x2000 + sample * 2 + 1);
                    let lens = right * (radius * angle.cos()) + up * (radius * angle.sin());
                    let origin = camera.eye + lens;
                    let goal = focus_point
                        + right * (px * tan * aspect * focus_distance)
                        + up * (py * tan * focus_distance);
                    (origin, (goal - origin).normalize_or(forward))
                } else {
                    (
                        camera.eye,
                        (forward + right * px * tan * aspect + up * py * tan).normalize_or(forward),
                    )
                };
                let seed = pixel_seed(x as u32, y as u32, sample);
                let shaded = if settings.path_trace {
                    trace_path(
                        origin,
                        direction,
                        bvh.as_ref(),
                        &triangles,
                        &compiled,
                        settings,
                        seed,
                        environment.as_ref(),
                    )
                } else {
                    shade(
                        origin,
                        direction,
                        bvh.as_ref(),
                        &triangles,
                        &compiled,
                        settings,
                        seed,
                        environment.as_ref(),
                    )
                };
                color[pixel] += shaded.color;
                normals[pixel] += shaded.normal;
                albedo[pixel] += shaded.albedo;
                uvs[pixel] += shaded.uv;
                if shaded.hit {
                    depth_sum[pixel] += shaded.depth;
                    positions[pixel] += shaded.position;
                    object_ids[pixel] += shaded.object_id;
                    hits[pixel] += 1;
                }
            }
        }
    }

    let inv = 1.0 / samples as f32;
    for pixel in 0..pixels {
        color[pixel] *= inv;
        normals[pixel] *= inv;
        albedo[pixel] *= inv;
        uvs[pixel] *= inv;
        if hits[pixel] > 0 {
            let count = hits[pixel] as f32;
            depth_sum[pixel] /= count;
            positions[pixel] /= count;
            object_ids[pixel] /= count;
        }
    }
    let hit_flags: Vec<bool> = hits.iter().map(|count| *count > 0).collect();
    if settings.denoise {
        color = denoise(&color, &normals, &depth_sum, &hit_flags, width, height);
    }
    // Volume payloads in Volume display are ray-marched and composited over
    // the shaded image before the beauty tone map runs.
    if !geometry.volumes.is_empty() {
        composite_volume(
            &mut color, geometry, camera, settings, forward, right, up, tan, ortho_half, aspect,
        );
    }

    let max_depth = depth_sum
        .iter()
        .enumerate()
        .filter(|(pixel, _)| hit_flags[*pixel])
        .map(|(_, depth)| *depth)
        .fold(0.0f32, f32::max)
        .max(0.001);

    let mut beauty = vec![0u8; pixels * 4];
    let mut normal_bytes = vec![0u8; pixels * 4];
    let mut depth_bytes = vec![0u8; pixels * 4];
    let mut albedo_bytes = vec![0u8; pixels * 4];
    let mut uv_bytes = vec![0u8; pixels * 4];
    for pixel in 0..pixels {
        let index = pixel * 4;
        beauty[index] = to_byte(color[pixel].x);
        beauty[index + 1] = to_byte(color[pixel].y);
        beauty[index + 2] = to_byte(color[pixel].z);
        beauty[index + 3] = 255;

        // Data AOVs store their linear value. Tone mapping belongs to beauty
        // only, otherwise a normal of 1.0 would not reach 255.
        let normal = normals[pixel].normalize_or(Vec3::splat(0.5)) * 0.5 + Vec3::splat(0.5);
        normal_bytes[index] = aov_byte(normal.x);
        normal_bytes[index + 1] = aov_byte(normal.y);
        normal_bytes[index + 2] = aov_byte(normal.z);
        normal_bytes[index + 3] = 255;

        let depth = if hit_flags[pixel] {
            (depth_sum[pixel] / max_depth).clamp(0.0, 1.0)
        } else {
            1.0
        };
        depth_bytes[index] = (depth * 255.0) as u8;
        depth_bytes[index + 1] = depth_bytes[index];
        depth_bytes[index + 2] = depth_bytes[index];
        depth_bytes[index + 3] = 255;

        albedo_bytes[index] = aov_byte(albedo[pixel].x);
        albedo_bytes[index + 1] = aov_byte(albedo[pixel].y);
        albedo_bytes[index + 2] = aov_byte(albedo[pixel].z);
        albedo_bytes[index + 3] = 255;

        // Encode UV in the -1..1 range so signs survive. Values outside that
        // range clamp, as with any 8-bit AOV.
        uv_bytes[index] = aov_byte(uvs[pixel].x * 0.5 + 0.5);
        uv_bytes[index + 1] = aov_byte(uvs[pixel].y * 0.5 + 0.5);
        uv_bytes[index + 2] = 0;
        uv_bytes[index + 3] = 255;
    }

    let beauty_f32 = color.clone();
    let normal_f32: Vec<Vec3> = normals
        .iter()
        .zip(hit_flags.iter())
        .map(|(normal, hit)| {
            if *hit {
                normal.normalize_or(Vec3::Y)
            } else {
                Vec3::ZERO
            }
        })
        .collect();
    let albedo_f32 = albedo.clone();
    let uv_f32 = uvs.clone();
    let position_f32 = positions;
    let object_id_f32 = object_ids;
    let depth_f32 = (0..pixels)
        .map(|pixel| {
            if hit_flags[pixel] {
                (depth_sum[pixel] / max_depth).clamp(0.0, 1.0)
            } else {
                1.0
            }
        })
        .collect();
    RenderOutput {
        beauty,
        beauty_f32,
        normal: normal_bytes,
        depth: depth_bytes,
        depth_f32,
        albedo: albedo_bytes,
        uv: uv_bytes,
        normal_f32,
        albedo_f32,
        uv_f32,
        position_f32,
        object_id_f32,
    }
}

/// Encode and write a render to a PNG.
#[allow(dead_code)]
pub fn write_png(
    path: &std::path::Path,
    geometry: &Geometry,
    camera: &RenderCamera,
    lights: &[LightData],
    settings: &RenderSettings,
) -> std::io::Result<()> {
    let output = render_outputs(geometry, camera, lights, settings);
    crate::png::write(
        path,
        settings.width.max(1),
        settings.height.max(1),
        &output.beauty,
    )
}

/// Add thin unlit ribbons for every display curve of the geometry (spline
/// networks, curve edits, frozen spline edges). The ribbon is lifted a little
/// toward the camera so it stays readable where it lies on a patch surface.
fn push_display_curves(out: &mut Vec<Triangle>, geometry: &Geometry, forward: Vec3, right: Vec3) {
    let chains = geometry.display_curves();
    if chains.is_empty() {
        return;
    }
    let normal = -forward;
    let radius = geometry.bounds().radius();
    let width = (radius * 0.012).clamp(0.006, 0.05);
    let lift = -forward * (radius * 0.004).clamp(0.002, 0.02);
    let color = Vec3::new(0.96, 0.62, 0.22);
    let tri = |a: Vec3, b: Vec3, c: Vec3| Triangle {
        a,
        b,
        c,
        na: normal,
        nb: normal,
        nc: normal,
        color,
        uv_a: Vec2::ZERO,
        uv_b: Vec2::ZERO,
        uv_c: Vec2::ZERO,
        has_uv: false,
        object_id: 0.0,
        light_link_mask: 0b1111,
    };
    for chain in chains {
        for pair in chain.windows(2) {
            let dir = pair[1] - pair[0];
            if dir.length_squared() < 1e-12 {
                continue;
            }
            let side = dir.cross(normal).normalize_or(right) * width;
            let a0 = pair[0] - side + lift;
            let a1 = pair[0] + side + lift;
            let b0 = pair[1] - side + lift;
            let b1 = pair[1] + side + lift;
            out.push(tri(a0, b0, b1));
            out.push(tri(a0, b1, a1));
        }
    }
}

/// NURBS and Bezier curve primitives draw as thin ribbons with square
/// handles, the same display the wgpu viewport draws.
fn curve_geometry_triangles(
    geometry: &Geometry,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
) -> Vec<Triangle> {
    let mut out: Vec<Triangle> = Vec::new();
    let normal = -forward;
    let width = (geometry.bounds().radius() * 0.012).clamp(0.006, 0.05);
    let push_quad = |out: &mut Vec<Triangle>, a: Vec3, b: Vec3, c: Vec3, color: Vec3| {
        let tri = |a: Vec3, b: Vec3, c: Vec3| Triangle {
            a,
            b,
            c,
            na: normal,
            nb: normal,
            nc: normal,
            color,
            uv_a: Vec2::ZERO,
            uv_b: Vec2::ZERO,
            uv_c: Vec2::ZERO,
            has_uv: false,
            object_id: 0.0,
            light_link_mask: 0b1111,
        };
        out.push(tri(a, b, c));
    };
    for curve in &geometry.curves {
        let line = Vec3::new(0.95, 0.74, 0.30);
        for pair in curve.points.windows(2) {
            let (Some(&a), Some(&b)) = (
                geometry.positions.get(pair[0] as usize),
                geometry.positions.get(pair[1] as usize),
            ) else {
                continue;
            };
            let dir = b - a;
            if dir.length_squared() < 1e-10 {
                continue;
            }
            let side = dir.cross(normal).normalize_or(right) * width;
            let a0 = a - side;
            let a1 = a + side;
            let b0 = b - side;
            let b1 = b + side;
            push_quad(&mut out, a0, b0, b1, line);
            push_quad(&mut out, a0, b1, a1, line);
        }
        for handle in &curve.handles {
            let Some(&p) = geometry.positions.get(*handle as usize) else {
                continue;
            };
            let s = width * 2.6;
            let corners = [
                p - right * s - up * s,
                p + right * s - up * s,
                p + right * s + up * s,
                p - right * s + up * s,
            ];
            let color = Vec3::new(1.0, 0.56, 0.16);
            push_quad(&mut out, corners[0], corners[1], corners[2], color);
            push_quad(&mut out, corners[0], corners[2], corners[3], color);
        }
    }
    out
}

fn triangles(geometry: &Geometry, forward: Vec3, right: Vec3, up: Vec3) -> Vec<Triangle> {
    // A VDB grid and a Volume display is ray-marched in composite_volume below,
    // so the still renderer draws the VDB preview proxy (iso-surface plus slice
    // planes) here, and must not draw the slice or box proxy of a ray-marched
    // dense volume on top of it.
    if !geometry.vdbs.is_empty() {
        if let Some(proxy) = geometry.display_proxy() {
            return triangles(&proxy, forward, right, up);
        }
    }
    // Hair curves render as thin ribbons, the same display proxy the viewport
    // uses, so the fur shader colours shade as real strands.
    if let Some(proxy) = crate::groom::ribbon_geometry(geometry) {
        return triangles(&proxy, forward, right, up);
    }
    // A Volume display is ray-marched in composite_volume below, so the still
    // renderer must not draw the slice or box proxy on top of it.
    if !geometry.volumes.is_empty() && !crate::geometry_types::volume_is_volume_display(geometry) {
        if let Some(proxy) = geometry.display_proxy() {
            return triangles(&proxy, forward, right, up);
        }
    }
    if !geometry.curves.is_empty() && geometry.indices.is_empty() {
        return curve_geometry_triangles(geometry, forward, right, up);
    }
    if geometry.indices.is_empty() && !geometry.positions.is_empty() {
        let normal = -forward;
        // A point cloud payload draws as one small lit octahedron per point
        // (the same size and colour as the Scene View glyphs) so the CPU
        // renderer and the wgpu viewport show the same cloud. Above 60,000
        // points the cloud is stride-sampled, as in the viewport.
        if let Some(cloud) = geometry.pointcloud.as_ref() {
            let mut out: Vec<Triangle> = Vec::with_capacity(cloud.len().min(60_000) * 8);
            let axes = [
                Vec3::X,
                Vec3::NEG_X,
                Vec3::Y,
                Vec3::NEG_Y,
                Vec3::Z,
                Vec3::NEG_Z,
            ];
            let faces: [[usize; 3]; 8] = [
                [0, 2, 4],
                [2, 1, 4],
                [1, 3, 4],
                [3, 0, 4],
                [2, 0, 5],
                [1, 2, 5],
                [3, 1, 5],
                [0, 3, 5],
            ];
            let stride = cloud.len().div_ceil(60_000).max(1);
            for index in (0..cloud.len()).step_by(stride) {
                let center = cloud.positions[index];
                let radius = cloud.size_at(index);
                if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
                    continue;
                }
                let color = cloud.color_at(index);
                let corners: [Vec3; 6] = axes.map(|axis| center + axis * radius);
                for face in faces {
                    out.push(Triangle {
                        a: corners[face[0]],
                        b: corners[face[1]],
                        c: corners[face[2]],
                        na: axes[face[0]],
                        nb: axes[face[1]],
                        nc: axes[face[2]],
                        color,
                        uv_a: Vec2::ZERO,
                        uv_b: Vec2::ZERO,
                        uv_c: Vec2::ZERO,
                        has_uv: false,
                        object_id: 0.0,
                        light_link_mask: 0b1111,
                    });
                }
            }
            push_display_curves(&mut out, geometry, forward, right);
            return out;
        }
        let mut out = Vec::with_capacity(geometry.point_count() * 2);
        // Spline networks are point-only geometry whose points are control
        // vertices, so draw them at a small fixed size relative to the
        // network instead of the point-cloud pscale (which is 1.0 for them).
        let curve_handles = geometry
            .topology
            .as_ref()
            .is_some_and(|topology| topology.prims.iter().any(|prim| prim.kind == "spline"));
        let handle_size = (geometry.bounds().radius() * 0.022).clamp(0.01, 0.08);
        for (index, position) in geometry.positions.iter().enumerate() {
            let size = if curve_handles {
                handle_size
            } else {
                geometry
                    .pscale
                    .get(index)
                    .copied()
                    .unwrap_or(0.05)
                    .max(0.01)
                    * 1.5
            };
            let color = geometry.colors.get(index).copied().unwrap_or(Vec3::ONE);
            let corners = [
                *position - right * size - up * size,
                *position + right * size - up * size,
                *position + right * size + up * size,
                *position - right * size + up * size,
            ];
            for triangle in [[0, 1, 2], [0, 2, 3]] {
                out.push(Triangle {
                    a: corners[triangle[0]],
                    b: corners[triangle[1]],
                    c: corners[triangle[2]],
                    na: normal,
                    nb: normal,
                    nc: normal,
                    color,
                    uv_a: Vec2::ZERO,
                    uv_b: Vec2::ZERO,
                    uv_c: Vec2::ZERO,
                    has_uv: false,
                    object_id: 0.0,
                    light_link_mask: 0b1111,
                });
            }
        }
        // A spline network has no triangles: draw its curves as well as the
        // point crosses so curves are visible without polygons.
        push_display_curves(&mut out, geometry, forward, right);
        return out;
    }
    let uv_column = geometry.attributes.vectors.get("uv");
    let uv_at = |index: u32| {
        uv_column
            .and_then(|column| column.get(index as usize))
            .map(|uv| Vec2::new(uv.x, uv.y))
            .unwrap_or(Vec2::ZERO)
    };
    let id_column = geometry.attributes.floats.get("object_id");
    let id_at = |index: u32| {
        id_column
            .and_then(|column| column.get(index as usize))
            .copied()
            .unwrap_or(0.0)
    };
    let mask_column = geometry.attributes.floats.get("light_link_mask");
    let mask_at = |index: u32| {
        mask_column
            .and_then(|column| column.get(index as usize))
            .copied()
            .map(|value| value.round() as u32)
            .unwrap_or(0b1111)
    };
    let mut out: Vec<Triangle> = geometry
        .indices
        .chunks_exact(3)
        .filter_map(|tri| {
            let (a, b, c) = (
                *geometry.positions.get(tri[0] as usize)?,
                *geometry.positions.get(tri[1] as usize)?,
                *geometry.positions.get(tri[2] as usize)?,
            );
            let face = (b - a).cross(c - a).normalize_or(Vec3::Y);
            Some(Triangle {
                a,
                b,
                c,
                na: geometry
                    .normals
                    .get(tri[0] as usize)
                    .copied()
                    .unwrap_or(face),
                nb: geometry
                    .normals
                    .get(tri[1] as usize)
                    .copied()
                    .unwrap_or(face),
                nc: geometry
                    .normals
                    .get(tri[2] as usize)
                    .copied()
                    .unwrap_or(face),
                color: (geometry
                    .colors
                    .get(tri[0] as usize)
                    .copied()
                    .unwrap_or(Vec3::ONE)
                    + geometry
                        .colors
                        .get(tri[1] as usize)
                        .copied()
                        .unwrap_or(Vec3::ONE)
                    + geometry
                        .colors
                        .get(tri[2] as usize)
                        .copied()
                        .unwrap_or(Vec3::ONE))
                    / 3.0,
                uv_a: uv_at(tri[0]),
                uv_b: uv_at(tri[1]),
                uv_c: uv_at(tri[2]),
                has_uv: uv_column.is_some_and(|column| column.len() > tri[2] as usize),
                object_id: id_at(tri[0]),
                light_link_mask: mask_at(tri[0]),
            })
        })
        .collect();
    // Curve primitives draw over the polygons, so a spline network on its
    // patches and frozen spline edges stay visible in stills.
    push_display_curves(&mut out, geometry, forward, right);
    // A mesh merged with NURBS or Bezier curves keeps both the shaded surface
    // and the curve ribbons and handles in stills, as in the wgpu viewport.
    if !geometry.curves.is_empty() {
        out.extend(curve_geometry_triangles(geometry, forward, right, up));
    }
    out
}

fn build_bvh(triangles: &[Triangle]) -> Option<Bvh> {
    if triangles.is_empty() {
        return None;
    }
    let indices: Vec<usize> = (0..triangles.len()).collect();
    Some(build_node(triangles, indices))
}

fn build_node(triangles: &[Triangle], indices: Vec<usize>) -> Bvh {
    let (min, max) = bounds(triangles, &indices);
    if indices.len() <= 4 {
        return Bvh::Leaf {
            min,
            max,
            triangles: indices,
        };
    }
    let extent = max - min;
    let axis = if extent.x >= extent.y && extent.x >= extent.z {
        0
    } else if extent.y >= extent.z {
        1
    } else {
        2
    };
    let mut sorted = indices;
    sorted.sort_by(|a, b| {
        centroid(&triangles[*a])[axis]
            .partial_cmp(&centroid(&triangles[*b])[axis])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mid = sorted.len() / 2;
    let right = sorted.split_off(mid);
    Bvh::Branch {
        min,
        max,
        left: Box::new(build_node(triangles, sorted)),
        right: Box::new(build_node(triangles, right)),
    }
}

fn centroid(triangle: &Triangle) -> Vec3 {
    (triangle.a + triangle.b + triangle.c) / 3.0
}

fn bounds(triangles: &[Triangle], indices: &[usize]) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for index in indices {
        let triangle = &triangles[*index];
        for point in [triangle.a, triangle.b, triangle.c] {
            min = min.min(point);
            max = max.max(point);
        }
    }
    (min, max)
}

fn shade(
    origin: Vec3,
    direction: Vec3,
    bvh: Option<&Bvh>,
    triangles: &[Triangle],
    lights: &[CompiledLight],
    settings: &RenderSettings,
    seed: u32,
    environment: Option<&EnvironmentBinding>,
) -> Shaded {
    let Some(hit) = bvh.and_then(|bvh| trace(bvh, triangles, origin, direction, 0.0005, f32::MAX))
    else {
        return Shaded {
            color: environment
                .map(|binding| binding.env.radiance(direction))
                .unwrap_or_else(|| sky(direction)),
            normal: Vec3::ZERO,
            albedo: Vec3::ZERO,
            uv: Vec2::ZERO,
            depth: 0.0,
            hit: false,
            position: Vec3::ZERO,
            object_id: 0.0,
        };
    };
    let normal = if hit.normal.dot(direction) > 0.0 {
        -hit.normal
    } else {
        hit.normal
    };
    let point = origin + direction * hit.t;
    let to_eye = (-direction).normalize_or(Vec3::Y);
    let uv = if hit.has_uv {
        hit.uv
    } else {
        planar_uv(point, normal)
    };
    let base = if let Some(texture) = &settings.texture {
        hit.color * texture.sample(uv)
    } else {
        hit.color
    };

    // Match the viewport mesh shader: a fixed key light, a hemisphere fill and
    // a small bounce term, then up to four scene lights on top.
    let key = Vec3::new(0.4, 0.8, 0.5).normalize();
    let key_wrap = ((normal.dot(key) + 0.25) / 1.25).max(0.0);
    let key_half = (key + to_eye).normalize_or(Vec3::Y);
    let key_spec = normal.dot(key_half).max(0.0).powf(48.0) * 0.22;
    let hemisphere =
        Vec3::new(0.055, 0.058, 0.064).lerp(Vec3::new(0.42, 0.44, 0.48), normal.y * 0.5 + 0.5);
    let bounce = normal
        .dot(Vec3::new(-0.45, 0.15, -0.85).normalize())
        .max(0.0)
        * 0.08;
    let mut direct = Vec3::ZERO;
    let mut ambient = Vec3::ZERO;
    for (light_index, compiled_light) in lights.iter().take(4).enumerate() {
        // LIGHT_TYPES: 0 Point, 1 Spot, 2 Distant, 3 Area, 4 Ambient,
        // 5 Environment. Ambient and environment light every surface.
        let light = &compiled_light.data;
        if hit.light_link_mask & (1 << light_index) == 0 {
            continue;
        }
        let light_seed = seed.wrapping_add((light_index as u32).wrapping_mul(0x9e37_79b9));
        match light.kind {
            0 | 1 => {
                let offset = light.position - point;
                let distance = offset.length().max(0.001);
                let to_light = offset / distance;
                let default_cone = if light.kind == 1 {
                    crate::light::spot_cone(light, (-to_light).dot(light.direction))
                } else {
                    1.0
                };
                let blocked = !visible(bvh, triangles, point, normal, light.position, distance);
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    to_light,
                    distance,
                    if blocked { 1.0 } else { 0.0 },
                    default_cone,
                    0.0,
                );
                let cone = if light.kind == 1 { terms.cone } else { 1.0 };
                if terms.intensity <= 0.0 || cone <= 0.0 {
                    continue;
                }
                let diffuse = normal.dot(to_light).max(0.0);
                let half_vector = (to_light + to_eye).normalize_or(Vec3::Y);
                let specular = normal.dot(half_vector).max(0.0).powf(64.0) * 0.16;
                if diffuse <= 0.0 && specular <= 0.0 {
                    continue;
                }
                direct += terms.color
                    * (diffuse + specular)
                    * attenuation(distance)
                    * terms.intensity
                    * cone
                    * (1.0 - terms.shadow);
            }
            2 => {
                let to_light = (-light.direction).normalize_or(Vec3::NEG_Y);
                let blocked = !unblocked(bvh, triangles, point, normal, to_light);
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    to_light,
                    0.0,
                    if blocked { 1.0 } else { 0.0 },
                    1.0,
                    0.0,
                );
                let diffuse = normal.dot(to_light).max(0.0);
                let half_vector = (to_light + to_eye).normalize_or(Vec3::Y);
                let specular = normal.dot(half_vector).max(0.0).powf(64.0) * 0.16;
                if terms.intensity > 0.0 && (diffuse > 0.0 || specular > 0.0) {
                    direct += terms.color
                        * (diffuse + specular)
                        * terms.intensity
                        * 0.8
                        * (1.0 - terms.shadow);
                }
            }
            3 => {
                // Four stochastic area samples. Their variation between camera
                // samples is real sampling noise, which the denoiser removes.
                let travel = light.direction.normalize_or(Vec3::NEG_Y);
                let mut right = travel.cross(Vec3::Y);
                if right.length() < 0.001 {
                    right = Vec3::X;
                }
                let right = right.normalize();
                let up = right.cross(travel).normalize_or(Vec3::Y);
                for sample in 0..4u32 {
                    let source = crate::light::area_sample_point(
                        light,
                        hash01(light_seed, sample, 11),
                        hash01(light_seed, sample, 29),
                        right,
                        up,
                    );
                    let offset = source - point;
                    let distance = offset.length().max(0.001);
                    let to_light = offset / distance;
                    let diffuse = normal.dot(to_light).max(0.0);
                    if diffuse <= 0.0 {
                        continue;
                    }
                    let blocked = !visible(bvh, triangles, point, normal, source, distance);
                    let terms = crate::light::evaluate(
                        compiled_light,
                        point,
                        normal,
                        to_light,
                        distance,
                        if blocked { 1.0 } else { 0.0 },
                        1.0,
                        0.0,
                    );
                    if terms.intensity <= 0.0 {
                        continue;
                    }
                    direct += terms.color
                        * diffuse
                        * attenuation(distance)
                        * 0.25
                        * terms.intensity
                        * (1.0 - terms.shadow);
                }
            }
            4 => {
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    Vec3::Y,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                );
                ambient += terms.color * terms.intensity * 0.22;
            }
            5 => {
                if let Some(binding) = environment
                    && binding.light_index == light_index
                {
                    ambient += binding.env.sky_term(normal);
                    direct += binding.env.sun_term(normal);
                    continue;
                }
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    Vec3::Y,
                    1.0,
                    0.0,
                    1.0,
                    0.0,
                );
                let horizon = terms.color * 0.06;
                let zenith = terms.color * 0.26;
                ambient += horizon.lerp(zenith, normal.y * 0.5 + 0.5) * terms.intensity;
            }
            _ => {}
        }
    }

    let mut color = base * (hemisphere * 0.42 + key_wrap * 0.58 + bounce);
    color += base * direct;
    color += base * ambient;
    color += Vec3::splat(key_spec) * (Vec3::splat(0.35) + base * 0.65);
    let rim = (1.0 - normal.dot(to_eye).max(0.0)).powf(3.0) * 0.04;
    color += base * rim;

    Shaded {
        color,
        normal,
        albedo: base,
        uv,
        depth: hit.t,
        hit: true,
        position: point,
        object_id: hit.object_id,
    }
}

/// A CPU path tracer: camera ray, next-event estimation at each hit, cosine
/// diffuse bounces with a small specular lobe, Russian roulette after two
/// bounces, and environment lighting with MIS. It writes the same AOVs from
/// the first hit as the direct renderer.
struct EscapeMis {
    pdf_bsdf: f32,
    /// False for the jittered specular lobe, which skips diffuse MIS.
    diffuse: bool,
    linked: bool,
}

fn trace_path(
    origin: Vec3,
    direction: Vec3,
    bvh: Option<&Bvh>,
    triangles: &[Triangle],
    lights: &[CompiledLight],
    settings: &RenderSettings,
    seed: u32,
    environment: Option<&EnvironmentBinding>,
) -> Shaded {
    let max_bounces = settings.bounces.clamp(1, 16);
    let mut radiance = Vec3::ZERO;
    let mut throughput = Vec3::ONE;
    let mut ray_origin = origin;
    let mut ray_direction = direction;
    let mut primary: Option<Shaded> = None;
    let mut escape: Option<EscapeMis> = None;
    let env_index = environment.map(|binding| binding.light_index);
    for bounce in 0..=max_bounces {
        let Some(hit) =
            bvh.and_then(|bvh| trace(bvh, triangles, ray_origin, ray_direction, 0.0005, f32::MAX))
        else {
            match &escape {
                Some(info) => {
                    let env_linked = info.linked && environment.is_some();
                    if let Some(binding) = environment
                        && env_linked
                    {
                        let radiance_env = binding.env.radiance(ray_direction);
                        let weight = if info.diffuse {
                            let pdf_env = binding.env.pdf(ray_direction);
                            info.pdf_bsdf / (info.pdf_bsdf + pdf_env).max(1.0e-8)
                        } else {
                            1.0
                        };
                        radiance += throughput * radiance_env * weight;
                    } else {
                        radiance += throughput * sky(ray_direction);
                    }
                }
                None => {
                    radiance += throughput
                        * environment
                            .map(|binding| binding.env.radiance(ray_direction))
                            .unwrap_or_else(|| sky(ray_direction));
                }
            }
            break;
        };
        let mut normal = hit.normal;
        if normal.dot(ray_direction) > 0.0 {
            normal = -normal;
        }
        let point = ray_origin + ray_direction * hit.t;
        let uv = if hit.has_uv {
            hit.uv
        } else {
            planar_uv(point, normal)
        };
        let base = if let Some(texture) = &settings.texture {
            hit.color * texture.sample(uv)
        } else {
            hit.color
        };
        if primary.is_none() {
            primary = Some(Shaded {
                color: Vec3::ZERO,
                normal,
                albedo: base,
                uv,
                depth: hit.t,
                hit: true,
                position: point,
                object_id: hit.object_id,
            });
        }
        if bounce == max_bounces {
            break;
        }
        let light_seed = seed.wrapping_add((bounce as u32).wrapping_mul(0x9e37_79b9));
        radiance += direct_light(
            point,
            normal,
            base,
            bvh,
            triangles,
            lights,
            light_seed,
            bounce as f32,
            hit.light_link_mask,
            env_index,
        ) * throughput;

        // Environment light next-event estimation, paired with the diffuse
        // BSDF sample by MIS so diffuse surfaces converge cleanly.
        if let Some(binding) = environment
            && hit.light_link_mask & (1 << binding.light_index) != 0
        {
            let (to_light, pdf_env, radiance_light) = binding.env.sample_importance(
                hash01(light_seed, 11, 211),
                hash01(light_seed, 13, 223),
                hash01(light_seed, 17, 227),
                hash01(light_seed, 19, 229),
            );
            let cosine = normal.dot(to_light).max(0.0);
            if cosine > 0.0 && radiance_light.max_element() > 0.0 {
                let pdf_bsdf = 0.92 * cosine / std::f32::consts::PI;
                let weight = pdf_env / (pdf_env + pdf_bsdf).max(1.0e-8);
                let visible_env = unblocked(bvh, triangles, point, normal, to_light);
                if visible_env && weight > 0.0 {
                    let f = base / std::f32::consts::PI;
                    radiance += throughput * radiance_light * f * cosine / pdf_env * weight;
                }
            }
        }

        // Russian roulette keeps long paths unbiased and bounded.
        if bounce >= 2 {
            let survive = throughput.max(Vec3::ZERO).max_element().clamp(0.0, 0.95);
            let roll = hash01(seed, bounce * 2 + 1, 71);
            if roll > survive {
                break;
            }
            if survive > 0.001 {
                throughput /= survive;
            }
        }
        // A small mirror lobe plus a cosine diffuse lobe. The fixed 8%
        // specular share gives highlights without a material system.
        let specular = hash01(seed, bounce * 2 + 1, 13) < 0.08;
        let linked = hit.light_link_mask & env_index.map_or(0, |index| 1 << index) != 0;
        if specular {
            let roughness = 0.08 + hash01(seed, bounce, 37) * 0.18;
            let reflected = ray_direction - normal * (2.0 * ray_direction.dot(normal));
            let jitter = Vec3::new(
                hash01(seed, bounce, 41) * 2.0 - 1.0,
                hash01(seed, bounce, 43) * 2.0 - 1.0,
                hash01(seed, bounce, 47) * 2.0 - 1.0,
            ) * roughness;
            ray_direction = (reflected + jitter).normalize_or(normal);
            // Divide by the 8% lobe probability so the estimator stays
            // unbiased; without this the mirror lobe is far too dark.
            throughput *= (base * 0.55 + Vec3::splat(0.04)) / 0.08;
            escape = Some(EscapeMis {
                pdf_bsdf: 0.0,
                diffuse: false,
                linked,
            });
        } else {
            ray_direction =
                cosine_hemisphere(normal, hash01(seed, bounce, 53), hash01(seed, bounce, 59));
            let cosine = normal.dot(ray_direction).max(0.0);
            // The 92% branch share is part of the effective BSDF PDF.
            let pdf_bsdf = 0.92 * cosine / std::f32::consts::PI;
            throughput *= base / 0.92;
            escape = Some(EscapeMis {
                pdf_bsdf,
                diffuse: true,
                linked,
            });
        }
        ray_origin = point + normal * 0.001;
        throughput = throughput.clamp(Vec3::ZERO, Vec3::splat(4.0));
        if !radiance.is_finite() || !throughput.is_finite() {
            break;
        }
    }
    match primary {
        Some(mut shaded) => {
            shaded.color = radiance.max(Vec3::ZERO);
            shaded
        }
        None => Shaded {
            color: radiance,
            normal: Vec3::ZERO,
            albedo: Vec3::ZERO,
            uv: Vec2::ZERO,
            depth: 0.0,
            hit: false,
            position: Vec3::ZERO,
            object_id: 0.0,
        },
    }
}

/// Direct light at one path vertex, including a shadow ray. Ambient and
/// environment lights are not added here because the escaped rays already
/// carry the sky.
fn direct_light(
    point: Vec3,
    normal: Vec3,
    base: Vec3,
    bvh: Option<&Bvh>,
    triangles: &[Triangle],
    lights: &[CompiledLight],
    seed: u32,
    ray_depth: f32,
    light_link_mask: u32,
    env_index: Option<usize>,
) -> Vec3 {
    let mut direct = Vec3::ZERO;
    for (index, compiled_light) in lights.iter().take(4).enumerate() {
        let light = &compiled_light.data;
        if light_link_mask & (1 << index) == 0 {
            continue;
        }
        let light_seed = seed.wrapping_add((index as u32).wrapping_mul(0x85eb_ca6b));
        match light.kind {
            0 | 1 => {
                let offset = light.position - point;
                let distance = offset.length().max(0.001);
                let to_light = offset / distance;
                let default_cone = if light.kind == 1 {
                    crate::light::spot_cone(light, (-to_light).dot(light.direction))
                } else {
                    1.0
                };
                let blocked = !visible(bvh, triangles, point, normal, light.position, distance);
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    to_light,
                    distance,
                    if blocked { 1.0 } else { 0.0 },
                    default_cone,
                    ray_depth,
                );
                let cone = if light.kind == 1 { terms.cone } else { 1.0 };
                let cosine = normal.dot(to_light).max(0.0);
                if terms.intensity <= 0.0 || cone <= 0.0 || cosine <= 0.0 {
                    continue;
                }
                direct += terms.color
                    * terms.intensity
                    * attenuation(distance)
                    * cosine
                    * cone
                    * 0.35
                    * (1.0 - terms.shadow);
            }
            2 => {
                let to_light = (-light.direction).normalize_or(Vec3::NEG_Y);
                let blocked = !unblocked(bvh, triangles, point, normal, to_light);
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    to_light,
                    0.0,
                    if blocked { 1.0 } else { 0.0 },
                    1.0,
                    ray_depth,
                );
                let cosine = normal.dot(to_light).max(0.0);
                if terms.intensity > 0.0 && cosine > 0.0 {
                    direct += terms.color * terms.intensity * cosine * 0.35 * (1.0 - terms.shadow);
                }
            }
            3 => {
                let travel = light.direction.normalize_or(Vec3::NEG_Y);
                let mut right = travel.cross(Vec3::Y);
                if right.length() < 0.001 {
                    right = Vec3::X;
                }
                let right = right.normalize();
                let up = right.cross(travel).normalize_or(Vec3::Y);
                let source = crate::light::area_sample_point(
                    light,
                    hash01(light_seed, 1, 11),
                    hash01(light_seed, 2, 29),
                    right,
                    up,
                );
                let offset = source - point;
                let distance = offset.length().max(0.001);
                let to_light = offset / distance;
                let cosine = normal.dot(to_light).max(0.0);
                if cosine <= 0.0 {
                    continue;
                }
                let blocked = !visible(bvh, triangles, point, normal, source, distance);
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    to_light,
                    distance,
                    if blocked { 1.0 } else { 0.0 },
                    1.0,
                    ray_depth,
                );
                if terms.intensity <= 0.0 {
                    continue;
                }
                direct += terms.color
                    * terms.intensity
                    * attenuation(distance)
                    * cosine
                    * 0.35
                    * (1.0 - terms.shadow);
            }
            4 => {
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    Vec3::Y,
                    1.0,
                    0.0,
                    1.0,
                    ray_depth,
                );
                direct += terms.color * terms.intensity * 0.05;
            }
            5 => {
                // A mapped Environment light is handled by MIS above. Without
                // a map, its Color and Intensity remain the fallback fill.
                if env_index == Some(index) {
                    continue;
                }
                let terms = crate::light::evaluate(
                    compiled_light,
                    point,
                    normal,
                    Vec3::Y,
                    1.0,
                    0.0,
                    1.0,
                    ray_depth,
                );
                direct += terms.color * terms.intensity * 0.15;
            }
            _ => {}
        }
    }
    base * direct
}

fn cosine_hemisphere(normal: Vec3, u1: f32, u2: f32) -> Vec3 {
    let helper = if normal.y.abs() < 0.99 {
        Vec3::Y
    } else {
        Vec3::X
    };
    let tangent = normal.cross(helper).normalize_or(Vec3::X);
    let bitangent = normal.cross(tangent);
    let radius = u1.clamp(0.0, 1.0).sqrt();
    let angle = u2 * std::f32::consts::TAU;
    (tangent * (radius * angle.cos())
        + bitangent * (radius * angle.sin())
        + normal * (1.0 - u1).max(0.0).sqrt())
    .normalize_or(normal)
}

fn attenuation(distance: f32) -> f32 {
    1.0 / (1.0 + 0.08 * distance + 0.025 * distance * distance)
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A shadow ray from the surface toward a point light or area sample.
fn visible(
    bvh: Option<&Bvh>,
    triangles: &[Triangle],
    point: Vec3,
    normal: Vec3,
    target: Vec3,
    distance: f32,
) -> bool {
    if distance <= 0.01 {
        return true;
    }
    let direction = (target - point) / distance;
    let origin = point + normal * 0.002;
    bvh.and_then(|bvh| trace(bvh, triangles, origin, direction, 0.001, distance - 0.01))
        .is_none()
}

/// A shadow ray for a distant light, which has no finite target.
fn unblocked(
    bvh: Option<&Bvh>,
    triangles: &[Triangle],
    point: Vec3,
    normal: Vec3,
    direction: Vec3,
) -> bool {
    let origin = point + normal * 0.002;
    bvh.and_then(|bvh| trace(bvh, triangles, origin, direction, 0.001, f32::MAX))
        .is_none()
}

fn trace(
    node: &Bvh,
    triangles: &[Triangle],
    origin: Vec3,
    direction: Vec3,
    t_min: f32,
    t_max: f32,
) -> Option<Hit> {
    let (min, max) = match node {
        Bvh::Leaf { min, max, .. } | Bvh::Branch { min, max, .. } => (*min, *max),
    };
    if !hit_bounds(origin, direction, min, max, t_min, t_max) {
        return None;
    }
    match node {
        Bvh::Leaf {
            triangles: list, ..
        } => {
            let mut best: Option<Hit> = None;
            for index in list {
                let triangle = &triangles[*index];
                if let Some((t, u, v)) = intersect(origin, direction, triangle, t_min, t_max)
                    && best.as_ref().is_none_or(|hit| t < hit.t)
                {
                    let w = 1.0 - u - v;
                    best = Some(Hit {
                        t,
                        normal: (triangle.na * w + triangle.nb * u + triangle.nc * v)
                            .normalize_or(Vec3::Y),
                        color: triangle.color,
                        uv: triangle.uv_a * w + triangle.uv_b * u + triangle.uv_c * v,
                        has_uv: triangle.has_uv,
                        object_id: triangle.object_id,
                        light_link_mask: triangle.light_link_mask,
                    });
                }
            }
            best
        }
        Bvh::Branch { left, right, .. } => {
            let a = trace(left, triangles, origin, direction, t_min, t_max);
            let b = trace(right, triangles, origin, direction, t_min, t_max);
            match (a, b) {
                (Some(a), Some(b)) => Some(if a.t <= b.t { a } else { b }),
                (Some(hit), None) | (None, Some(hit)) => Some(hit),
                (None, None) => None,
            }
        }
    }
}

fn intersect(
    origin: Vec3,
    direction: Vec3,
    triangle: &Triangle,
    t_min: f32,
    t_max: f32,
) -> Option<(f32, f32, f32)> {
    let edge1 = triangle.b - triangle.a;
    let edge2 = triangle.c - triangle.a;
    let p = direction.cross(edge2);
    let det = edge1.dot(p);
    if det.abs() < 1e-8 {
        return None;
    }
    let inv = 1.0 / det;
    let s = origin - triangle.a;
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(edge1);
    let v = direction.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = edge2.dot(q) * inv;
    (t > t_min && t < t_max).then_some((t, u, v))
}

fn hit_bounds(origin: Vec3, direction: Vec3, min: Vec3, max: Vec3, t_min: f32, t_max: f32) -> bool {
    let mut near = t_min;
    let mut far = t_max;
    for axis in 0..3 {
        let o = origin[axis];
        let d = direction[axis];
        if d.abs() < 1e-9 {
            if o < min[axis] || o > max[axis] {
                return false;
            }
            continue;
        }
        let inv = 1.0 / d;
        let mut t0 = (min[axis] - o) * inv;
        let mut t1 = (max[axis] - o) * inv;
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        near = near.max(t0);
        far = far.min(t1);
        if near > far {
            return false;
        }
    }
    true
}

fn sky(direction: Vec3) -> Vec3 {
    let t = (direction.y * 0.5 + 0.5).clamp(0.0, 1.0);
    if crate::theme::dark() {
        Vec3::new(0.08, 0.11, 0.16).lerp(Vec3::new(0.35, 0.45, 0.60), t)
    } else {
        // Light theme: a pale blue-grey sky that sits above the white shell.
        // The horizon is about sRGB (211, 220, 231); the top is a little deeper.
        Vec3::new(1.456, 1.632, 1.960).lerp(Vec3::new(0.822, 1.037, 1.394), t)
    }
}

/// Planar UV for geometry without a `uv` attribute: project on the plane of
/// the normal's dominant axis, with one world unit per tile.
fn planar_uv(point: Vec3, normal: Vec3) -> Vec2 {
    let n = normal.abs();
    if n.y >= n.x && n.y >= n.z {
        Vec2::new(point.x, point.z)
    } else if n.x >= n.z {
        Vec2::new(point.z, point.y)
    } else {
        Vec2::new(point.x, point.y)
    }
}

/// Edge-aware filter of the HDR beauty buffer. Depth and normal discontinuities
/// keep their hard edges; flat surfaces average away sampling noise.
fn denoise(
    color: &[Vec3],
    normal: &[Vec3],
    depth: &[f32],
    hit: &[bool],
    width: usize,
    height: usize,
) -> Vec<Vec3> {
    const RADIUS: i32 = 2;
    let mut out = vec![Vec3::ZERO; color.len()];
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let mut sum = Vec3::ZERO;
            let mut weight_sum = 0.0f32;
            for dy in -RADIUS..=RADIUS {
                for dx in -RADIUS..=RADIUS {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                        continue;
                    }
                    let other = ny as usize * width + nx as usize;
                    if hit[index] != hit[other] {
                        continue;
                    }
                    let spatial = (-((dx * dx + dy * dy) as f32) / (2.0 * 1.6 * 1.6)).exp();
                    let weight = if hit[index] {
                        let delta = (depth[index] - depth[other]).abs();
                        let scale = 0.02 * depth[index].max(depth[other]).max(1.0);
                        let depth_weight = (-(delta / scale).powi(2)).exp();
                        let dot = normal[index].dot(normal[other]).clamp(-1.0, 1.0);
                        let normal_weight = (-((1.0 - dot).max(0.0)) / 0.02).exp();
                        spatial * depth_weight * normal_weight
                    } else {
                        spatial
                    };
                    if weight <= 1e-4 {
                        continue;
                    }
                    sum += color[other] * weight;
                    weight_sum += weight;
                }
            }
            out[index] = if weight_sum > 0.0 {
                sum / weight_sum
            } else {
                color[index]
            };
        }
    }
    out
}

fn pixel_seed(x: u32, y: u32, sample: u32) -> u32 {
    hash_u32(
        x.wrapping_mul(0x9e37_79b9)
            ^ y.wrapping_mul(0x85eb_ca6b)
            ^ sample.wrapping_mul(0xc2b2_ae35),
    )
}

fn hash_u32(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^= value >> 16;
    value
}

fn hash01(x: u32, y: u32, z: u32) -> f32 {
    let value = hash_u32(x ^ y.wrapping_mul(0x9e37_79b9) ^ z.wrapping_mul(0x85eb_ca6b));
    (value & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
}

fn to_byte(value: f32) -> u8 {
    let mapped = 1.0 - (-value.max(0.0)).exp();
    (mapped.powf(1.0 / 2.2) * 255.0).clamp(0.0, 255.0) as u8
}

/// A linear 0..1 data value for normal, albedo and UV AOVs.
fn aov_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn load_png(data: &[u8]) -> Result<Texture, String> {
    let mut offset = 8;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut color_type = 0u8;
    let mut bit_depth = 0u8;
    let mut interlace = 0u8;
    let mut idat = Vec::new();
    while offset + 8 <= data.len() {
        let length = u32::from_be_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]) as usize;
        let kind = &data[offset + 4..offset + 8];
        let body = data
            .get(offset + 8..offset + 8 + length)
            .ok_or_else(|| "truncated PNG chunk".to_string())?;
        match kind {
            b"IHDR" if body.len() >= 13 => {
                width = u32::from_be_bytes([body[0], body[1], body[2], body[3]]);
                height = u32::from_be_bytes([body[4], body[5], body[6], body[7]]);
                bit_depth = body[8];
                color_type = body[9];
                interlace = body[12];
            }
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        offset += 12 + length;
    }
    if width == 0 || height == 0 {
        return Err("PNG has no image header".to_string());
    }
    if bit_depth != 8 || !matches!(color_type, 2 | 6) || interlace != 0 {
        return Err("texture needs an 8-bit, non-interlaced RGB or RGBA PNG".to_string());
    }
    let channels = if color_type == 6 { 4 } else { 3 };
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&idat)
        .map_err(|error| format!("PNG data: {error:?}"))?;
    let stride = width as usize * channels;
    if raw.len() < (stride + 1) * height as usize {
        return Err("PNG image data is truncated".to_string());
    }
    let mut rgb = Vec::with_capacity((width * height) as usize);
    let mut previous = vec![0u8; stride];
    for y in 0..height as usize {
        let start = y * (stride + 1);
        let filter = raw[start];
        let row = &raw[start + 1..start + 1 + stride];
        let mut current = vec![0u8; stride];
        for x in 0..stride {
            let left = if x >= channels {
                current[x - channels]
            } else {
                0
            };
            let above = previous[x];
            let upper_left = if x >= channels {
                previous[x - channels]
            } else {
                0
            };
            current[x] = match filter {
                0 => row[x],
                1 => row[x].wrapping_add(left),
                2 => row[x].wrapping_add(above),
                3 => row[x].wrapping_add(((left as u16 + above as u16) / 2) as u8),
                4 => {
                    let p = left as i16 + above as i16 - upper_left as i16;
                    let pa = (p - left as i16).abs();
                    let pb = (p - above as i16).abs();
                    let pc = (p - upper_left as i16).abs();
                    let predictor = if pa <= pb && pa <= pc {
                        left
                    } else if pb <= pc {
                        above
                    } else {
                        upper_left
                    };
                    row[x].wrapping_add(predictor)
                }
                _ => return Err(format!("PNG uses unknown filter {filter}")),
            };
        }
        for x in 0..width as usize {
            let i = x * channels;
            rgb.push(Vec3::new(
                current[i] as f32 / 255.0,
                current[i + 1] as f32 / 255.0,
                current[i + 2] as f32 / 255.0,
            ));
        }
        previous = current;
    }
    Ok(Texture { width, height, rgb })
}

fn load_ppm(data: &[u8]) -> Result<Texture, String> {
    let mut offset = 0usize;
    let magic = ppm_token(data, &mut offset)?;
    let binary = match magic {
        b"P6" => true,
        b"P3" => false,
        _ => return Err("unsupported PPM type".to_string()),
    };
    let width: u32 = ppm_token(data, &mut offset)?
        .iter()
        .fold(0u32, |value, byte| value * 10 + (byte - b'0') as u32);
    let height: u32 = ppm_token(data, &mut offset)?
        .iter()
        .fold(0u32, |value, byte| value * 10 + (byte - b'0') as u32);
    let max: u32 = ppm_token(data, &mut offset)?
        .iter()
        .fold(0u32, |value, byte| value * 10 + (byte - b'0') as u32);
    if width == 0 || height == 0 || max == 0 {
        return Err("PPM has an invalid header".to_string());
    }
    let scale = 1.0 / max as f32;
    let mut rgb = Vec::with_capacity((width * height) as usize);
    if binary {
        if offset < data.len() && data[offset] == b'\r' {
            offset += 1;
        }
        if offset < data.len() && data[offset].is_ascii_whitespace() {
            offset += 1;
        }
        let bytes = (width * height * 3) as usize;
        let body = data
            .get(offset..offset + bytes)
            .ok_or_else(|| "PPM image data is truncated".to_string())?;
        for pixel in body.chunks_exact(3) {
            rgb.push(Vec3::new(
                pixel[0] as f32 * scale,
                pixel[1] as f32 * scale,
                pixel[2] as f32 * scale,
            ));
        }
    } else {
        for _ in 0..width * height {
            let mut channel = [0f32; 3];
            for value in &mut channel {
                let token = ppm_token(data, &mut offset)?;
                let number = token
                    .iter()
                    .fold(0u32, |value, byte| value * 10 + (byte - b'0') as u32);
                *value = number as f32 * scale;
            }
            rgb.push(Vec3::from(channel));
        }
    }
    Ok(Texture { width, height, rgb })
}

fn ppm_token<'a>(data: &'a [u8], offset: &mut usize) -> Result<&'a [u8], String> {
    loop {
        while *offset < data.len() && data[*offset].is_ascii_whitespace() {
            *offset += 1;
        }
        if *offset < data.len() && data[*offset] == b'#' {
            while *offset < data.len() && data[*offset] != b'\n' {
                *offset += 1;
            }
            continue;
        }
        break;
    }
    let start = *offset;
    while *offset < data.len() && !data[*offset].is_ascii_whitespace() {
        *offset += 1;
    }
    if start == *offset {
        return Err("PPM header is truncated".to_string());
    }
    Ok(&data[start..*offset])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_settings(width: u32, height: u32) -> RenderSettings {
        RenderSettings {
            width,
            height,
            samples: 1,
            denoise: false,
            texture: None,
            path_trace: false,
            bounces: 3,
            ..RenderSettings::default()
        }
    }

    #[test]
    fn data_aovs_store_linear_values_not_tone_mapped_beauty() {
        assert_eq!(aov_byte(1.0), 255);
        assert_eq!(aov_byte(0.0), 0);
        assert_eq!(aov_byte(0.5), 128);
        assert_eq!(aov_byte(-3.0), 0);
        assert_eq!(aov_byte(9.0), 255);
    }

    #[test]
    fn a_lit_box_reaches_the_image_and_the_png_encodes() {
        let mut geo = crate::geometry::box_mesh(Vec3::ONE, 1);
        for color in &mut geo.colors {
            *color = Vec3::new(0.9, 0.5, 0.2);
        }
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let lights = [LightData {
            kind: 2,
            direction: Vec3::new(-0.4, 0.8, 0.6).normalize(),
            color: Vec3::ONE,
            intensity: 2.0,
            ..LightData::default()
        }];
        let settings = base_settings(48, 32);
        let rgba = render(&geo, &camera, &lights, &settings);
        assert_eq!(rgba.len(), 48 * 32 * 4);
        assert!(
            rgba.chunks_exact(4)
                .any(|pixel| pixel[3] == 255 && pixel[0] > 20)
        );
        let png = crate::png::encode(48, 32, &rgba);
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn three_lights_render_without_a_seed_overflow() {
        let geo = crate::geometry::box_mesh(Vec3::ONE, 1);
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let lights = [
            LightData {
                kind: 2,
                direction: Vec3::new(-0.4, 0.8, 0.6).normalize(),
                color: Vec3::ONE,
                intensity: 2.0,
                ..LightData::default()
            },
            LightData {
                kind: 0,
                position: Vec3::new(2.0, 3.0, 3.0),
                color: Vec3::new(0.6, 0.7, 1.0),
                intensity: 8.0,
                ..LightData::default()
            },
            LightData {
                kind: 4,
                color: Vec3::new(0.4, 0.5, 0.7),
                intensity: 0.5,
                ..LightData::default()
            },
        ];
        for path_trace in [false, true] {
            let mut settings = base_settings(32, 24);
            settings.path_trace = path_trace;
            let rgba = render(&geo, &camera, &lights, &settings);
            assert_eq!(rgba.len(), 32 * 24 * 4);
        }
    }

    #[test]
    fn a_distant_light_lights_the_face_that_points_at_it() {
        let mut geo = crate::geometry::box_mesh(Vec3::ONE, 1);
        for color in &mut geo.colors {
            *color = Vec3::ONE;
        }
        let mut values = crate::nodes::defaults(crate::nodes::NodeKind::Light);
        values.0[0] = crate::nodes::Value::Enum(2);
        values.0[1] = crate::nodes::Value::Color(Vec3::ONE);
        values.0[2] = crate::nodes::Value::Float(4.0);
        values.0[3] = crate::nodes::Value::Vec3(Vec3::new(0.0, 0.0, 5.0));
        values.0[4] = crate::nodes::Value::Vec3(Vec3::ZERO);
        let light = crate::nodes::light_data(&values);
        assert!(light.direction.z < -0.9, "the light aims at the target");

        let camera = RenderCamera {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let settings = base_settings(32, 32);
        let rgba = render(&geo, &camera, &[light], &settings);
        let center = ((16 * 32 + 16) * 4) as usize;
        assert!(
            rgba[center] > 150,
            "the camera-facing side is lit, got {}",
            rgba[center]
        );
    }

    #[test]
    fn a_spot_light_only_lights_inside_its_cone() {
        let mut geo = crate::geometry::box_mesh(Vec3::ONE, 1);
        for color in &mut geo.colors {
            *color = Vec3::ONE;
        }
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let aimed = LightData {
            kind: 1,
            position: Vec3::new(0.0, 0.0, 5.0),
            direction: Vec3::NEG_Z,
            color: Vec3::ONE,
            intensity: 4.0,
            cone: 30.0f32.to_radians().cos(),
            ..LightData::default()
        };
        let away = LightData {
            direction: Vec3::Z,
            ..aimed.clone()
        };
        let settings = base_settings(32, 32);
        let lit = render(&geo, &camera, &[aimed], &settings);
        let dark = render(&geo, &camera, &[away], &settings);
        let center = ((16 * 32 + 16) * 4) as usize;
        assert!(
            lit[center] > dark[center] + 30,
            "the cone lights the face: aimed {}, away {}",
            lit[center],
            dark[center]
        );
    }

    #[test]
    fn a_point_light_lights_from_its_own_position() {
        let mut geo = crate::geometry::box_mesh(Vec3::ONE, 1);
        for color in &mut geo.colors {
            *color = Vec3::ONE;
        }
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 4.0, 0.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let lights = [LightData {
            kind: 0,
            position: Vec3::new(0.0, 3.0, 0.0),
            color: Vec3::ONE,
            intensity: 8.0,
            ..LightData::default()
        }];
        let settings = base_settings(32, 32);
        let rgba = render(&geo, &camera, &lights, &settings);
        let center = ((16 * 32 + 16) * 4) as usize;
        assert!(
            rgba[center] > 230,
            "the top face is lit from the point light, got {}",
            rgba[center]
        );
    }

    #[test]
    fn a_scene_light_shadow_reaches_the_render() {
        let mut floor = crate::geometry::Geometry::with_capacity(4, 6);
        for (x, z) in [(-4.0, -4.0), (4.0, -4.0), (4.0, 4.0), (-4.0, 4.0)] {
            floor.add_point(Vec3::new(x, 0.0, z), Vec3::Y, Vec3::ONE, 0.05);
        }
        floor.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        let blocker = crate::geometry::box_mesh(Vec3::splat(1.0), 1);
        let offset = floor.positions.len() as u32;
        floor.positions.extend(
            blocker
                .positions
                .iter()
                .map(|position| *position + Vec3::new(0.0, 1.5, 0.0)),
        );
        floor.normals.extend(blocker.normals.iter().copied());
        floor.colors.extend(blocker.colors.iter().copied());
        floor
            .indices
            .extend(blocker.indices.iter().map(|index| index + offset));

        let camera = RenderCamera {
            eye: Vec3::new(0.0, 5.0, 3.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let lights = [LightData {
            kind: 0,
            position: Vec3::new(0.0, 3.0, 0.0),
            color: Vec3::ONE,
            intensity: 6.0,
            ..LightData::default()
        }];
        let settings = base_settings(64, 48);
        let rgba = render(&floor, &camera, &lights, &settings);
        let center = ((24 * 64 + 32) * 4) as usize;
        let side = ((24 * 64 + 58) * 4) as usize;
        assert!(
            rgba[side] > rgba[center] + 40,
            "the blocker shadows the centre: centre {}, side {}",
            rgba[center],
            rgba[side]
        );
    }

    #[test]
    fn point_only_geometry_becomes_visible_splats() {
        let mut geo = crate::geometry::Geometry::with_capacity(3, 0);
        for position in [
            Vec3::new(-0.5, 0.0, 0.0),
            Vec3::new(0.0, 0.5, 0.0),
            Vec3::new(0.5, 0.0, 0.0),
        ] {
            geo.add_point(position, Vec3::Y, Vec3::new(1.0, 0.1, 0.1), 0.25);
        }
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let settings = base_settings(40, 30);
        let rgba = render(&geo, &camera, &[], &settings);
        assert!(
            rgba.chunks_exact(4).any(|pixel| pixel[0] > pixel[1] + 20),
            "a red splat reaches the image"
        );
    }

    fn textured_plane() -> Geometry {
        let mut geo = Geometry::with_capacity(4, 6);
        for (position, uv) in [
            (Vec3::new(-2.0, 0.0, -2.0), Vec2::new(0.0, 0.0)),
            (Vec3::new(2.0, 0.0, -2.0), Vec2::new(1.0, 0.0)),
            (Vec3::new(2.0, 0.0, 2.0), Vec2::new(1.0, 1.0)),
            (Vec3::new(-2.0, 0.0, 2.0), Vec2::new(0.0, 1.0)),
        ] {
            geo.add_point(position, Vec3::Y, Vec3::ONE, 0.05);
            geo.attributes
                .vectors
                .entry("uv".to_string())
                .or_default()
                .push(Vec3::new(uv.x, uv.y, 0.0));
        }
        geo.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        geo
    }

    #[test]
    fn a_texture_changes_the_shaded_surface_through_uvs() {
        let geo = textured_plane();
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 6.0, 0.0),
            target: Vec3::ZERO,
            up: Vec3::NEG_Z,
            fov_y: 60.0f32.to_radians(),
            ortho: false,
        };
        let mut settings = base_settings(96, 96);
        settings.samples = 2;
        let plain = render(&geo, &camera, &[], &settings);
        settings.texture = Some(Texture::checker(
            64,
            Vec3::new(1.0, 0.05, 0.05),
            Vec3::new(0.05, 1.0, 0.05),
        ));
        let textured = render(&geo, &camera, &[], &settings);
        let left = ((36 * 96 + 24) * 4) as usize;
        let right = ((36 * 96 + 72) * 4) as usize;
        assert_ne!(
            &plain[left..left + 4],
            &textured[left..left + 4],
            "the texture reaches the beauty pass"
        );
        assert!(
            textured[left] > textured[left + 1] + 40,
            "the left side shows the red cell: {:?}",
            &textured[left..left + 4]
        );
        assert!(
            textured[right + 1] > textured[right] + 40,
            "the right side shows the green cell: {:?}",
            &textured[right..right + 4]
        );
    }

    #[test]
    fn normal_depth_albedo_and_uv_aovs_are_distinct() {
        let mut geo = crate::geometry::box_mesh(Vec3::ONE, 1);
        for color in &mut geo.colors {
            *color = Vec3::new(0.8, 0.3, 0.1);
        }
        let camera = RenderCamera {
            eye: Vec3::new(2.0, 2.0, 3.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let settings = base_settings(40, 30);
        let output = render_outputs(&geo, &camera, &[], &settings);
        assert_eq!(output.beauty.len(), 40 * 30 * 4);
        assert_eq!(output.normal.len(), output.beauty.len());
        assert_ne!(output.normal, output.beauty);
        assert_ne!(output.depth, output.beauty);
        assert_ne!(output.normal, output.depth);
        assert_ne!(output.albedo, output.beauty);
        assert!(
            output.uv.chunks_exact(4).all(|pixel| pixel[2] == 0),
            "the UV AOV keeps blue at zero"
        );
    }

    #[test]
    fn the_denoiser_reduces_noise_and_keeps_edges() {
        let width = 48;
        let height = 48;
        let normal = vec![Vec3::Y; width * height];
        let depth = vec![4.0f32; width * height];
        let hit = vec![true; width * height];
        let mut seed = 7u32;
        let noisy: Vec<Vec3> = (0..width * height)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let value = ((seed >> 8) & 0xff) as f32 / 255.0 - 0.5;
                Vec3::splat(0.5 + value * 0.5)
            })
            .collect();
        let variance = |colors: &[Vec3]| {
            let mean = colors.iter().copied().sum::<Vec3>() / colors.len() as f32;
            colors
                .iter()
                .map(|color| (*color - mean).length_squared())
                .sum::<f32>()
                / colors.len() as f32
        };
        let filtered = denoise(&noisy, &normal, &depth, &hit, width, height);
        assert!(
            variance(&filtered) < variance(&noisy) * 0.5,
            "flat noise is smoothed: before {}, after {}",
            variance(&noisy),
            variance(&filtered)
        );

        let mut split = vec![Vec3::ZERO; width * height];
        let mut split_normal = vec![Vec3::Y; width * height];
        for y in 0..height {
            for x in 0..width {
                let index = y * width + x;
                if x >= width / 2 {
                    split[index] = Vec3::ONE;
                    split_normal[index] = Vec3::X;
                }
            }
        }
        let filtered = denoise(&split, &split_normal, &depth, &hit, width, height);
        let left = (height / 2) * width + width / 2 - 3;
        let right = (height / 2) * width + width / 2 + 3;
        assert!(filtered[left].x < 0.1, "the dark side stays dark");
        assert!(filtered[right].x > 0.9, "the bright side stays bright");
    }

    #[test]
    fn a_png_and_a_checker_texture_load() {
        let texture = Texture::checker(32, Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO);
        assert_eq!(texture.width, 32);
        assert_eq!(texture.rgb.len(), 32 * 32);
        assert_ne!(texture.rgb[0], texture.rgb[4]);

        let mut rgba = Vec::new();
        for _ in 0..8 * 8 {
            rgba.extend_from_slice(&[255, 0, 0, 255]);
        }
        let png = crate::png::encode(8, 8, &rgba);
        let path = std::env::temp_dir().join(format!(
            "stream_texture_{}_{}.png",
            std::process::id(),
            hash01(1, 2, 3).to_bits()
        ));
        std::fs::write(&path, png).expect("write the test png");
        let loaded = Texture::load(&path).expect("load the encoded png");
        std::fs::remove_file(&path).ok();
        assert_eq!((loaded.width, loaded.height), (8, 8));
        assert_eq!(loaded.rgb.len(), 64);
        assert!((loaded.rgb[0].x - 1.0).abs() < 0.01);
    }

    #[test]
    fn the_denoiser_is_on_by_default() {
        let settings = RenderSettings::default();
        assert!(settings.denoise);
        assert!(settings.texture.is_none());
        assert!(!settings.path_trace);
        assert!(settings.bounces >= 2);
    }

    #[test]
    fn the_path_tracer_is_lit_deterministic_and_writes_aovs() {
        let mut geo = crate::geometry::box_mesh(Vec3::ONE, 1);
        for color in &mut geo.colors {
            *color = Vec3::new(0.9, 0.6, 0.3);
        }
        let camera = RenderCamera {
            eye: Vec3::new(1.5, 1.5, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let lights = [LightData {
            kind: 2,
            direction: Vec3::new(-0.4, 0.8, 0.6).normalize(),
            color: Vec3::ONE,
            intensity: 2.0,
            ..LightData::default()
        }];
        let mut settings = base_settings(32, 24);
        settings.samples = 2;
        settings.path_trace = true;
        settings.bounces = 3;
        let first = render_outputs(&geo, &camera, &lights, &settings);
        let second = render_outputs(&geo, &camera, &lights, &settings);
        assert_eq!(first.beauty, second.beauty, "path tracing is deterministic");
        assert_eq!(first.beauty.len(), 32 * 24 * 4);
        assert!(
            first
                .beauty
                .chunks_exact(4)
                .any(|pixel| pixel[0] > 20 && pixel[3] == 255),
            "the lit box reaches the path-traced image"
        );
        assert_eq!(first.normal.len(), first.beauty.len());
        assert_eq!(first.depth.len(), first.beauty.len());
    }

    #[test]
    fn path_traced_sky_pixels_carry_the_environment() {
        let geo = crate::geometry::box_mesh(Vec3::ONE, 1);
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::new(0.0, 0.0, 4.1),
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let mut settings = base_settings(16, 16);
        settings.path_trace = true;
        settings.bounces = 2;
        let output = render_outputs(&geo, &camera, &[], &settings);
        assert!(
            output
                .beauty
                .chunks_exact(4)
                .all(|pixel| pixel[0] > 0 || pixel[1] > 0 || pixel[2] > 0),
            "the sky gradient fills an empty view"
        );
    }

    #[test]
    fn different_fovs_give_different_images() {
        let geo = crate::geometry::box_mesh(glam::Vec3::ONE, 1);
        let lights = [crate::nodes::LightData {
            kind: 2,
            direction: glam::Vec3::new(-0.4, 0.8, 0.6).normalize(),
            color: glam::Vec3::ONE,
            intensity: 2.0,
            ..crate::nodes::LightData::default()
        }];
        let mut camera = RenderCamera {
            eye: glam::Vec3::new(0.0, 0.0, 4.0),
            target: glam::Vec3::ZERO,
            up: glam::Vec3::Y,
            fov_y: 30.0f32.to_radians(),
            ortho: false,
        };
        let settings = base_settings(32, 32);
        let narrow = render(&geo, &camera, &lights, &settings);
        camera.fov_y = 70.0f32.to_radians();
        let wide = render(&geo, &camera, &lights, &settings);
        assert_ne!(narrow, wide);
    }

    #[test]
    fn more_samples_changes_the_image() {
        let geo = crate::geometry::box_mesh(glam::Vec3::ONE, 1);
        let lights = [crate::nodes::LightData {
            kind: 2,
            direction: glam::Vec3::new(-0.4, 0.8, 0.6).normalize(),
            color: glam::Vec3::ONE,
            intensity: 2.0,
            ..crate::nodes::LightData::default()
        }];
        let camera = RenderCamera {
            eye: glam::Vec3::new(0.0, 0.0, 4.0),
            target: glam::Vec3::ZERO,
            up: glam::Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let mut one = base_settings(32, 32);
        one.samples = 1;
        one.denoise = false;
        let mut four = one.clone();
        four.samples = 4;
        let a = render(&geo, &camera, &lights, &one);
        let b = render(&geo, &camera, &lights, &four);
        assert_ne!(a, b);
    }

    #[test]
    fn environment_map_path_trace_matches_the_analytic_plane_and_bright_side() {
        // A 64x32 equirectangular map: the upper hemisphere is white with
        // radiance 4 on the +X longitude half and 0 on the -X half. For a
        // white upward-facing Lambertian plane the analytic outgoing radiance
        // is base * average(L) = 1 * (4 + 0) / 2 = 2. The right half of a sphere
        // sees the bright half, so the right side must be brighter.
        let width = 64usize;
        let height = 32usize;
        let mut pixels = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let value = if y < height / 2 && x >= width / 2 {
                    4.0
                } else {
                    0.0
                };
                pixels.push(Vec3::splat(value));
            }
        }
        let bytes = crate::envmap::encode_hdr(width as u32, height as u32, &pixels)
            .expect("encode temp hdr");
        let path = std::env::temp_dir().join(format!(
            "stream-env-analytic-{}-{}.hdr",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |time| time.subsec_nanos())
        ));
        std::fs::write(&path, &bytes).expect("write temp hdr");
        crate::envmap::clear_cache();

        let mut geo = crate::geometry::grid_mesh(Vec2::new(16.0, 16.0), 2);
        let mut sphere = crate::geometry::sphere_mesh(0.8, 16);
        for position in &mut sphere.positions {
            *position += Vec3::new(0.0, 0.9, 0.0);
        }
        geo.append(&sphere);
        for color in &mut geo.colors {
            *color = Vec3::ONE;
        }
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 2.2, 5.5),
            target: Vec3::new(0.0, 0.7, 0.0),
            up: Vec3::Y,
            fov_y: 40.0f32.to_radians(),
            ortho: false,
        };
        let lights = [crate::nodes::LightData {
            kind: 5,
            color: Vec3::new(1.0, 0.25, 0.1),
            intensity: 6.0,
            env_map: path.to_string_lossy().into_owned(),
            env_intensity: 1.0,
            env_rotation: 0.0,
            env_tint: Vec3::ONE,
            ..crate::nodes::LightData::default()
        }];
        let mut settings = base_settings(64, 48);
        settings.path_trace = true;
        settings.bounces = 1;
        settings.samples = 96;
        settings.denoise = false;
        let output = render_outputs(&geo, &camera, &lights, &settings);
        let width = settings.width as usize;
        let height = settings.height as usize;

        // Bottom corner patch of the plane, away from the sphere.
        let mut plane = Vec::new();
        for y in height - 12..height - 2 {
            for x in 2..14 {
                let index = y * width + x;
                if output.depth_f32[index] > 0.0 {
                    plane.push(output.beauty_f32[index].x);
                }
            }
        }
        assert!(!plane.is_empty(), "the camera sees the plane");
        let plane_mean = plane.iter().sum::<f32>() / plane.len() as f32;
        assert!(
            (plane_mean - 2.0).abs() < 0.30,
            "plane radiance {plane_mean:.3} should be within 0.30 of analytic 2.0"
        );

        let mut left = (0.0f32, 0usize);
        let mut right = (0.0f32, 0usize);
        for y in 10..height - 8 {
            for x in 0..width {
                let index = y * width + x;
                if output.depth_f32[index] <= 0.0 {
                    continue;
                }
                let lum = output.beauty_f32[index].x;
                if x < width / 2 {
                    left.0 += lum;
                    left.1 += 1;
                } else {
                    right.0 += lum;
                    right.1 += 1;
                }
            }
        }
        let left_mean = left.0 / left.1.max(1) as f32;
        let right_mean = right.0 / right.1.max(1) as f32;
        assert!(
            right_mean > left_mean * 1.15,
            "bright map half must make the right side brighter: left {left_mean:.3}, right {right_mean:.3}"
        );

        // Remove the map: the checker stays clean and the light falls back to
        // its Color/Intensity instead of failing the render.
        std::fs::remove_file(&path).ok();
        crate::envmap::clear_cache();
        let fallback = render_outputs(&geo, &camera, &lights, &settings);
        assert!(
            fallback
                .beauty_f32
                .iter()
                .any(|pixel| pixel.x > 0.01 && pixel.x.is_finite()),
            "the Color/Intensity fallback still lights the scene"
        );
        assert_eq!(fallback.beauty_f32.len(), output.beauty_f32.len());
    }

    #[test]
    fn depth_is_normalised_and_linear() {
        let mut geo = crate::geometry::box_mesh(glam::Vec3::ONE, 1);
        for position in &mut geo.positions {
            *position += glam::Vec3::new(-1.5, 0.0, 0.0);
        }
        for color in &mut geo.colors {
            *color = glam::Vec3::ONE;
        }
        let mut far = crate::geometry::box_mesh(glam::Vec3::ONE, 1);
        for position in &mut far.positions {
            *position += glam::Vec3::new(1.5, 0.0, -4.0);
        }
        for color in &mut far.colors {
            *color = glam::Vec3::ONE;
        }
        // Combine geometries.
        let offset = geo.positions.len() as u32;
        geo.positions.extend(far.positions);
        geo.normals.extend(far.normals);
        geo.colors.extend(far.colors);
        for index in far.indices {
            geo.indices.push(index + offset);
        }
        let camera = RenderCamera {
            eye: glam::Vec3::new(0.0, 0.0, 4.0),
            target: glam::Vec3::ZERO,
            up: glam::Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let lights = [];
        let settings = base_settings(32, 32);
        let output = render_outputs(&geo, &camera, &lights, &settings);
        let surfaces: Vec<f32> = output
            .depth_f32
            .iter()
            .copied()
            .filter(|value| *value > 0.0 && *value < 0.99)
            .collect();
        let min = surfaces.iter().copied().fold(f32::INFINITY, f32::min);
        let max = surfaces.iter().copied().fold(0.0f32, f32::max);
        assert!(max > min);
        let ratio = max / min;
        assert!(ratio > 1.5 && ratio < 2.5, "depth ratio {ratio}");
    }

    /// A small three-field volume: a hot, dense sphere in the middle of a
    /// 12 x 12 x 12 cell box covering -1..1 on every axis.
    fn pyro_volume(display: &str) -> Geometry {
        let cells = 12u32;
        let nodes = cells as usize + 1;
        let total = nodes * nodes * nodes;
        let mut density = vec![0.0f32; total];
        let mut temperature = vec![0.0f32; total];
        let mut fuel = vec![0.0f32; total];
        for z in 0..nodes {
            for y in 0..nodes {
                for x in 0..nodes {
                    let p = Vec3::new(x as f32, y as f32, z as f32) / cells as f32 * 2.0 - 1.0;
                    let r = p.length();
                    let index = (z * nodes + y) * nodes + x;
                    let falloff = (1.0 - r / 0.7).clamp(0.0, 1.0);
                    density[index] = falloff;
                    temperature[index] = falloff * 1.4;
                    fuel[index] = (falloff - 0.4).clamp(0.0, 1.0);
                }
            }
        }
        let make = |name: &str, values: Vec<f32>| crate::geometry_types::VolumeData {
            name: name.to_string(),
            shape: "Box".to_string(),
            origin: Vec3::splat(-1.0),
            voxel_size: Vec3::splat(2.0 / cells as f32),
            resolution: [cells, cells, cells],
            values,
            display: display.to_string(),
        };
        let mut geometry = Geometry::new();
        geometry.volumes = vec![
            make("density", density),
            make("temperature", temperature),
            make("fuel", fuel),
        ];
        let floats = &mut geometry.detail_attributes.floats;
        floats.insert("volume_display".to_string(), vec![1.0]);
        floats.insert(
            "volume_render".to_string(),
            vec![if display.eq_ignore_ascii_case("volume") {
                1.0
            } else {
                0.0
            }],
        );
        floats.insert("volume_opacity".to_string(), vec![0.8]);
        floats.insert("volume_density_scale".to_string(), vec![1.0]);
        floats.insert("volume_temperature_scale".to_string(), vec![1.0]);
        floats.insert("volume_fire_intensity".to_string(), vec![3.0]);
        geometry
            .detail_attributes
            .strings
            .insert("volume_field".to_string(), vec!["Fire".to_string()]);
        geometry
    }

    fn centre_pixel(output: &RenderOutput, width: usize) -> [u8; 4] {
        let height = output.beauty.len() / 4 / width;
        let index = ((height / 2) * width + width / 2) * 4;
        [
            output.beauty[index],
            output.beauty[index + 1],
            output.beauty[index + 2],
            output.beauty[index + 3],
        ]
    }

    #[test]
    fn volume_display_ray_marches_fire_over_the_background() {
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let settings = base_settings(64, 64);
        let fire = render_outputs(&pyro_volume("Volume"), &camera, &[], &settings);
        let empty = render_outputs(&Geometry::new(), &camera, &[], &settings);
        let warm = centre_pixel(&fire, 64);
        let sky = centre_pixel(&empty, 64);
        assert!(
            warm[0] > 40 && warm[0] > warm[2] + 10,
            "the hot core renders warm fire pixels, got {warm:?}"
        );
        assert!(
            warm[0] as i32 > sky[0] as i32 + 20,
            "the volume adds light over the sky: {warm:?} vs {sky:?}"
        );
    }

    #[test]
    fn smoke_and_box_display_stay_distinct() {
        let camera = RenderCamera {
            eye: Vec3::new(0.0, 0.0, 4.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45.0f32.to_radians(),
            ortho: false,
        };
        let settings = base_settings(48, 48);
        let mut smoke = pyro_volume("Volume");
        smoke
            .detail_attributes
            .strings
            .insert("volume_field".to_string(), vec!["Smoke".to_string()]);
        let output = render_outputs(&smoke, &camera, &[], &settings);
        let pixel = centre_pixel(&output, 48);
        assert!(
            pixel[2] >= pixel[0] && pixel[2] > 60,
            "smoke reads as cool grey, got {pixel:?}"
        );
        // With the Box display the payload is not ray-marched.
        let boxed = render_outputs(&pyro_volume("Box"), &camera, &[], &settings);
        let empty = render_outputs(&Geometry::new(), &camera, &[], &settings);
        let boxed_pixel = centre_pixel(&boxed, 48);
        let sky = centre_pixel(&empty, 48);
        assert!(
            (boxed_pixel[0] as i32 - sky[0] as i32).abs() < 12
                && (boxed_pixel[2] as i32 - sky[2] as i32).abs() < 12,
            "Box display is not ray-marched: {boxed_pixel:?} vs {sky:?}"
        );
    }
}
