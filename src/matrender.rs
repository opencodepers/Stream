//! Shade real geometry with the material model: triangles, a camera, a small
//! BVH and one ray per pixel.
//!
//! Two ways in:
//!
//! - [`mesh_from_geometry`] takes the SOP geometry Stream already makes and
//!   shades it with one [`SurfaceShader`];
//! - [`scene_from_stage`] walks a LOP [`Stage`](crate::lop::Stage): every prim
//!   with a shape gets its own triangles, its own `xformOp:transform` and the
//!   material its `material:binding` relationship names. A prim with no binding
//!   gets the default material.
//!
//! The shading itself is [`crate::shader::shade`]: this module only finds the
//! point, builds its [`Surface`] and writes the colour.
//!
//! A frame is held in linear float values. When it is written as a PNG the
//! values are clamped to 0..1 and multiplied by 255, with no tone map and no
//! sRGB curve, so a pixel of 0.5 is exactly 128.
//!
//! There is no GPU and no thread: one CPU thread traces one ray per pixel.

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Copy)]
struct Instant(f64);
#[cfg(target_arch = "wasm32")]
impl Instant {
    fn now() -> Self {
        Self(js_sys::Date::now())
    }
    fn elapsed(&self) -> std::time::Duration {
        std::time::Duration::from_secs_f64(((js_sys::Date::now() - self.0) / 1000.0).max(0.0))
    }
}

use glam::{Mat4, Vec2, Vec3};

use crate::geometry::Geometry;
use crate::lop::{AttrValue, Prim, Stage};
use crate::shader::{Light, Shaded, Surface, SurfaceShader, shade};
use crate::vex::SurfaceInput;

// ---- the camera and the frame -------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    /// Vertical field of view in radians.
    pub fov_y: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Camera {
            eye: Vec3::new(0.0, 0.0, 6.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 45f32.to_radians(),
        }
    }
}

impl Camera {
    /// A ray through the middle of a pixel.
    fn ray(&self, x: u32, y: u32, width: u32, height: u32) -> (Vec3, Vec3) {
        let forward = (self.target - self.eye).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(self.up).normalize_or(Vec3::X);
        let up = right.cross(forward);
        let aspect = width as f32 / height.max(1) as f32;
        let tan = (self.fov_y * 0.5).tan();
        let px = (x as f32 + 0.5) / width as f32 * 2.0 - 1.0;
        let py = 1.0 - (y as f32 + 0.5) / height as f32 * 2.0;
        let direction = forward + right * (px * tan * aspect) + up * (py * tan);
        (self.eye, direction.normalize_or(forward))
    }
}

/// A shaded frame, held in linear float colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub values: Vec<Vec3>,
}

impl Frame {
    pub fn new(width: u32, height: u32) -> Frame {
        Frame {
            width: width.max(1),
            height: height.max(1),
            values: vec![Vec3::ZERO; width.max(1) as usize * height.max(1) as usize],
        }
    }

    pub fn at(&self, x: u32, y: u32) -> Vec3 {
        if x >= self.width || y >= self.height {
            return Vec3::ZERO;
        }
        self.values[y as usize * self.width as usize + x as usize]
    }

    /// One channel of a pixel as the byte a PNG would hold.
    pub fn byte(&self, x: u32, y: u32, channel: usize) -> u8 {
        let value = self.at(x, y)[channel].clamp(0.0, 1.0);
        (value * 255.0).round() as u8
    }

    /// The frame as RGBA bytes, clamped and multiplied by 255.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut bytes = vec![255u8; self.values.len() * 4];
        for (index, value) in self.values.iter().enumerate() {
            for channel in 0..3 {
                bytes[index * 4 + channel] = (value[channel].clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        bytes
    }

    pub fn write_png(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("could not make {}: {error}", parent.display()))?;
            }
        }
        std::fs::write(
            path,
            crate::png::encode(self.width, self.height, &self.to_rgba8()),
        )
        .map_err(|error| format!("could not write {}: {error}", path.display()))
    }
}

// ---- triangles and the BVH ----------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct Triangle {
    a: Vec3,
    b: Vec3,
    c: Vec3,
    na: Vec3,
    nb: Vec3,
    nc: Vec3,
    uv_a: Vec2,
    uv_b: Vec2,
    uv_c: Vec2,
    uv2_a: Vec2,
    uv2_b: Vec2,
    uv2_c: Vec2,
    /// Which material the primitive is bound to.
    material: usize,
    /// Bit per scene light that reaches this primitive.
    light_mask: u32,
}

/// Geometry with one material bound to it.
#[derive(Clone, Debug)]
pub struct Mesh {
    triangles: Vec<Triangle>,
    pub material: SurfaceShader,
}

impl Mesh {
    pub fn triangles(&self) -> usize {
        self.triangles.len()
    }

    /// The same mesh moved by a matrix, normals and all.
    pub fn transformed(self, matrix: Mat4) -> Mesh {
        Mesh {
            triangles: self
                .triangles
                .iter()
                .map(|triangle| Triangle {
                    a: matrix.transform_point3(triangle.a),
                    b: matrix.transform_point3(triangle.b),
                    c: matrix.transform_point3(triangle.c),
                    na: matrix
                        .transform_vector3(triangle.na)
                        .normalize_or(triangle.na),
                    nb: matrix
                        .transform_vector3(triangle.nb)
                        .normalize_or(triangle.nb),
                    nc: matrix
                        .transform_vector3(triangle.nc)
                        .normalize_or(triangle.nc),
                    ..*triangle
                })
                .collect(),
            material: self.material,
        }
    }
}

enum Node {
    Leaf {
        min: Vec3,
        max: Vec3,
        triangles: Vec<u32>,
    },
    Branch {
        min: Vec3,
        max: Vec3,
        left: Box<Node>,
        right: Box<Node>,
    },
}

fn bounds_of(triangles: &[Triangle], indices: &[u32]) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for index in indices {
        let triangle = &triangles[*index as usize];
        for point in [triangle.a, triangle.b, triangle.c] {
            min = min.min(point);
            max = max.max(point);
        }
    }
    (min, max)
}

fn build_node(triangles: &[Triangle], indices: Vec<u32>) -> Node {
    let (min, max) = bounds_of(triangles, &indices);
    if indices.len() <= 4 {
        return Node::Leaf {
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
        let a = triangles[*a as usize];
        let b = triangles[*b as usize];
        let a = (a.a + a.b + a.c)[axis] / 3.0;
        let b = (b.a + b.b + b.c)[axis] / 3.0;
        a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
    });
    let right = sorted.split_off(sorted.len() / 2);
    Node::Branch {
        min,
        max,
        left: Box::new(build_node(triangles, sorted)),
        right: Box::new(build_node(triangles, right)),
    }
}

fn build_bvh(triangles: &[Triangle]) -> Option<Node> {
    if triangles.is_empty() {
        return None;
    }
    Some(build_node(triangles, (0..triangles.len() as u32).collect()))
}

/// Möller and Trumbore: the distance and the barycentric weights of a hit.
fn intersect_triangle(
    triangle: &Triangle,
    origin: Vec3,
    direction: Vec3,
) -> Option<(f32, f32, f32)> {
    let edge1 = triangle.b - triangle.a;
    let edge2 = triangle.c - triangle.a;
    let p = direction.cross(edge2);
    let determinant = edge1.dot(p);
    if determinant.abs() < 1e-9 {
        return None;
    }
    let inverse = 1.0 / determinant;
    let t = origin - triangle.a;
    let u = t.dot(p) * inverse;
    if !(-1e-5..=1.000_01).contains(&u) {
        return None;
    }
    let q = t.cross(edge1);
    let v = direction.dot(q) * inverse;
    if v < -1e-5 || u + v > 1.000_01 {
        return None;
    }
    let distance = edge2.dot(q) * inverse;
    if distance <= 1e-4 {
        return None;
    }
    Some((distance, u, v))
}

fn intersect_node(
    node: &Node,
    triangles: &[Triangle],
    origin: Vec3,
    direction: Vec3,
    best: &mut f32,
    hit: &mut Option<(u32, f32, f32, f32)>,
) {
    let (min, max) = match node {
        Node::Leaf { min, max, .. } => (*min, *max),
        Node::Branch { min, max, .. } => (*min, *max),
    };
    if !hits_box(origin, direction, min, max, 0.0, *best) {
        return;
    }
    match node {
        Node::Leaf {
            triangles: list, ..
        } => {
            for index in list {
                if let Some((distance, u, v)) =
                    intersect_triangle(&triangles[*index as usize], origin, direction)
                {
                    if distance < *best {
                        *best = distance;
                        *hit = Some((*index, distance, u, v));
                    }
                }
            }
        }
        Node::Branch { left, right, .. } => {
            intersect_node(left, triangles, origin, direction, best, hit);
            intersect_node(right, triangles, origin, direction, best, hit);
        }
    }
}

fn safe_inverse(value: f32) -> f32 {
    if value.abs() < 1e-9 {
        1.0 / 1e-9
    } else {
        1.0 / value
    }
}

fn hits_box(origin: Vec3, direction: Vec3, min: Vec3, max: Vec3, t_min: f32, t_max: f32) -> bool {
    let inverse = Vec3::new(
        safe_inverse(direction.x),
        safe_inverse(direction.y),
        safe_inverse(direction.z),
    );
    let t0 = (min - origin) * inverse;
    let t1 = (max - origin) * inverse;
    let low = t0.min(t1);
    let high = t0.max(t1);
    let enter = low.max_element().max(t_min);
    let exit = high.min_element().min(t_max);
    enter <= exit
}

// ---- the render ---------------------------------------------------------------

/// Build the shading surface with a real tangent frame from the triangle's
/// UV derivatives. A flat or degenerate UV layout falls back to the normal's
/// own frame.
fn surface_at(
    triangle: &Triangle,
    position: Vec3,
    normal: Vec3,
    view: Vec3,
    uv: Vec2,
    uv2: Vec2,
) -> Surface {
    let base = Surface::facing(position, normal, view, uv).with_uv2(uv2);
    let edge1 = triangle.b - triangle.a;
    let edge2 = triangle.c - triangle.a;
    let duv1 = triangle.uv_b - triangle.uv_a;
    let duv2 = triangle.uv_c - triangle.uv_a;
    let det = duv1.x * duv2.y - duv2.x * duv1.y;
    if det.abs() < 1e-8 {
        return base;
    }
    let tangent = (edge1 * duv2.y - edge2 * duv1.y) / det;
    let bitangent = (edge2 * duv1.x - edge1 * duv2.x) / det;
    let n = normal.normalize_or(Vec3::Y);
    let t = (tangent - n * n.dot(tangent)).normalize_or(base.tangent);
    let b = (bitangent - n * n.dot(bitangent) - t * t.dot(bitangent)).normalize_or(n.cross(t));
    base.with_tangent(t, b)
}

/// What a render did, for the log and the pane.
#[derive(Clone, Debug, PartialEq)]
pub struct Stats {
    pub width: u32,
    pub height: u32,
    pub materials: usize,
    pub triangles: usize,
    pub milliseconds: f32,
}

/// Shade every pixel of a frame.
pub fn render(
    meshes: &[Mesh],
    camera: &Camera,
    lights: &[Light],
    ambient: Vec3,
    width: u32,
    height: u32,
) -> (Frame, Stats) {
    let started = Instant::now();
    let mut triangles = Vec::new();
    let mut materials: Vec<SurfaceShader> = Vec::new();
    let light_dir = lights
        .first()
        .map(|light| light.direction.normalize_or(Vec3::new(0.45, 0.75, 0.55)))
        .unwrap_or(Vec3::new(0.45, 0.75, 0.55));
    for mesh in meshes {
        let index = materials.len();
        materials.push(mesh.material.clone());
        let displaced = mesh.material.has_displacement();
        let point = |position: Vec3, normal: Vec3, uv: Vec2| {
            if !displaced {
                return position;
            }
            let input = SurfaceInput {
                position,
                normal: normal.normalize_or(Vec3::Y),
                uv,
                uv2: uv,
                tangent: Vec3::X,
                bitangent: Vec3::Z,
                view: (camera.eye - position).normalize_or(Vec3::Z),
                light: light_dir,
                color: Vec3::splat(0.8),
            };
            mesh.material.displace(&input)
        };
        for triangle in &mesh.triangles {
            triangles.push(Triangle {
                a: point(triangle.a, triangle.na, triangle.uv_a),
                b: point(triangle.b, triangle.nb, triangle.uv_b),
                c: point(triangle.c, triangle.nc, triangle.uv_c),
                material: index,
                ..*triangle
            });
        }
    }
    let bvh = build_bvh(&triangles);
    let mut frame = Frame::new(width, height);
    for y in 0..frame.height {
        for x in 0..frame.width {
            let (origin, direction) = camera.ray(x, y, frame.width, frame.height);
            let mut best = f32::MAX;
            let mut hit = None;
            if let Some(bvh) = &bvh {
                intersect_node(bvh, &triangles, origin, direction, &mut best, &mut hit);
            }
            let color = match hit {
                Some((index, distance, u, v)) => {
                    let triangle = &triangles[index as usize];
                    let w = 1.0 - u - v;
                    let normal =
                        (triangle.na * w + triangle.nb * u + triangle.nc * v).normalize_or(Vec3::Y);
                    let uv = triangle.uv_a * w + triangle.uv_b * u + triangle.uv_c * v;
                    let uv2 = triangle.uv2_a * w + triangle.uv2_b * u + triangle.uv2_c * v;
                    let position = origin + direction * distance;
                    let surface = surface_at(triangle, position, normal, -direction, uv, uv2);
                    let shaded = materials[triangle.material].eval_with_light(&surface, light_dir);
                    shade(&shaded, &surface, lights, ambient)
                }
                None => Vec3::ZERO,
            };
            frame.values[y as usize * frame.width as usize + x as usize] = color;
        }
    }
    let stats = Stats {
        width: frame.width,
        height: frame.height,
        materials: materials.len(),
        triangles: triangles.len(),
        milliseconds: started.elapsed().as_secs_f32() * 1000.0,
    };
    (frame, stats)
}

/// Shade every pixel with scene lights, including their VEX light and shadow
/// snippets and shadow rays. This is the material-renderer path used when a
/// VEX surface and scene lights are active, so the viewport and the headless
/// render agree.
pub fn render_lights(
    meshes: &[Mesh],
    camera: &Camera,
    lights: &[crate::nodes::LightData],
    ambient: Vec3,
    width: u32,
    height: u32,
) -> (Frame, Stats) {
    let started = Instant::now();
    let compiled = crate::light::compile_lights(lights);
    let first_dir = |point: Vec3| {
        compiled
            .first()
            .map(|light| direction_to_light(&light.data, point))
            .unwrap_or(Vec3::new(0.45, 0.75, 0.55).normalize())
    };
    let mut triangles = Vec::new();
    let mut materials: Vec<SurfaceShader> = Vec::new();
    for mesh in meshes {
        let index = materials.len();
        materials.push(mesh.material.clone());
        let displaced = mesh.material.has_displacement();
        let point = |position: Vec3, normal: Vec3, uv: Vec2| {
            if !displaced {
                return position;
            }
            let input = SurfaceInput {
                position,
                normal: normal.normalize_or(Vec3::Y),
                uv,
                uv2: uv,
                tangent: Vec3::X,
                bitangent: Vec3::Z,
                view: (camera.eye - position).normalize_or(Vec3::Z),
                light: first_dir(position),
                color: Vec3::splat(0.8),
            };
            mesh.material.displace(&input)
        };
        for triangle in &mesh.triangles {
            triangles.push(Triangle {
                a: point(triangle.a, triangle.na, triangle.uv_a),
                b: point(triangle.b, triangle.nb, triangle.uv_b),
                c: point(triangle.c, triangle.nc, triangle.uv_c),
                material: index,
                ..*triangle
            });
        }
    }
    let bvh = build_bvh(&triangles);
    let mut frame = Frame::new(width, height);
    for y in 0..frame.height {
        for x in 0..frame.width {
            let (origin, direction) = camera.ray(x, y, frame.width, frame.height);
            let mut best = f32::MAX;
            let mut hit = None;
            if let Some(bvh) = &bvh {
                intersect_node(bvh, &triangles, origin, direction, &mut best, &mut hit);
            }
            let color = match hit {
                Some((index, distance, u, v)) => {
                    let triangle = &triangles[index as usize];
                    let w = 1.0 - u - v;
                    let normal =
                        (triangle.na * w + triangle.nb * u + triangle.nc * v).normalize_or(Vec3::Y);
                    let uv = triangle.uv_a * w + triangle.uv_b * u + triangle.uv_c * v;
                    let uv2 = triangle.uv2_a * w + triangle.uv2_b * u + triangle.uv2_c * v;
                    let position = origin + direction * distance;
                    let surface = surface_at(triangle, position, normal, -direction, uv, uv2);
                    let shaded =
                        materials[triangle.material].eval_with_light(&surface, first_dir(position));
                    shade_scene_lit(
                        &shaded,
                        &surface,
                        &compiled,
                        bvh.as_ref(),
                        &triangles,
                        ambient,
                        0.0,
                        triangle.light_mask,
                    )
                }
                None => Vec3::ZERO,
            };
            frame.values[y as usize * frame.width as usize + x as usize] = color;
        }
    }
    let stats = Stats {
        width: frame.width,
        height: frame.height,
        materials: materials.len(),
        triangles: triangles.len(),
        milliseconds: started.elapsed().as_secs_f32() * 1000.0,
    };
    (frame, stats)
}

fn direction_to_light(light: &crate::nodes::LightData, point: Vec3) -> Vec3 {
    match light.kind {
        0 | 1 | 3 => (light.position - point).try_normalize().unwrap_or(Vec3::Y),
        2 => (-light.direction).try_normalize().unwrap_or(Vec3::NEG_Y),
        5 => crate::envmap::resolve_optional(light)
            .map(|env| env.sun_direction)
            .unwrap_or(Vec3::Y),
        _ => Vec3::Y,
    }
}

fn occluded(
    bvh: Option<&Node>,
    triangles: &[Triangle],
    origin: Vec3,
    direction: Vec3,
    max_distance: f32,
) -> bool {
    let Some(node) = bvh else {
        return false;
    };
    let mut best = max_distance;
    let mut hit = None;
    intersect_node(node, triangles, origin, direction, &mut best, &mut hit);
    hit.is_some_and(|(_, distance, _, _)| distance > 0.001)
}

fn scene_attenuation(distance: f32) -> f32 {
    1.0 / (1.0 + 0.08 * distance + 0.025 * distance * distance)
}

fn scene_smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash01(x: u32, y: u32, z: u32) -> f32 {
    let mut value = x ^ y.wrapping_mul(0x9e37_79b9) ^ z.wrapping_mul(0x85eb_ca6b);
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    ((value & 0x00ff_ffff) as f32) / 0x0100_0000 as f32
}

fn shade_scene_lit(
    shaded: &Shaded,
    surface: &Surface,
    lights: &[crate::light::CompiledLight],
    bvh: Option<&Node>,
    triangles: &[Triangle],
    ambient: Vec3,
    ray_depth: f32,
    light_mask: u32,
) -> Vec3 {
    let point = surface.position;
    let normal = surface.normal;
    let shadow_origin = point + normal * 0.002;
    let mut shade_lights: Vec<crate::shader::ShadeLight> = Vec::new();
    let mut scene_ambient = ambient;
    for (light_index, compiled) in lights.iter().take(4).enumerate() {
        let light = &compiled.data;
        if light_mask & (1 << light_index) == 0 {
            continue;
        }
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
                let blocked = occluded(bvh, triangles, shadow_origin, to_light, distance);
                let terms = crate::light::evaluate(
                    compiled,
                    point,
                    normal,
                    to_light,
                    distance,
                    if blocked { 1.0 } else { 0.0 },
                    default_cone,
                    ray_depth,
                );
                let cone = if light.kind == 1 { terms.cone } else { 1.0 };
                if terms.intensity > 0.0 && cone > 0.0 {
                    shade_lights.push(crate::shader::ShadeLight {
                        direction: to_light,
                        color: terms.color,
                        intensity: terms.intensity * scene_attenuation(distance) * cone,
                        shadow: terms.shadow,
                    });
                }
            }
            2 => {
                let to_light = (-light.direction).try_normalize().unwrap_or(Vec3::NEG_Y);
                let blocked = occluded(bvh, triangles, shadow_origin, to_light, f32::MAX);
                let terms = crate::light::evaluate(
                    compiled,
                    point,
                    normal,
                    to_light,
                    0.0,
                    if blocked { 1.0 } else { 0.0 },
                    1.0,
                    ray_depth,
                );
                if terms.intensity > 0.0 {
                    shade_lights.push(crate::shader::ShadeLight {
                        direction: to_light,
                        color: terms.color,
                        intensity: terms.intensity,
                        shadow: terms.shadow,
                    });
                }
            }
            3 => {
                let travel = light.direction.try_normalize().unwrap_or(Vec3::NEG_Y);
                let mut right = travel.cross(Vec3::Y);
                if right.length() < 0.001 {
                    right = Vec3::X;
                }
                let right = right.normalize();
                let up = right.cross(travel).normalize_or(Vec3::Y);
                for sample in 0..4u32 {
                    let u = hash01(light_index as u32 + 1, sample, 11);
                    let v = hash01(light_index as u32 + 1, sample, 29);
                    let source = crate::light::area_sample_point(light, u, v, right, up);
                    let offset = source - point;
                    let distance = offset.length().max(0.001);
                    let to_light = offset / distance;
                    let blocked = occluded(bvh, triangles, shadow_origin, to_light, distance);
                    let terms = crate::light::evaluate(
                        compiled,
                        point,
                        normal,
                        to_light,
                        distance,
                        if blocked { 1.0 } else { 0.0 },
                        1.0,
                        ray_depth,
                    );
                    if terms.intensity > 0.0 {
                        shade_lights.push(crate::shader::ShadeLight {
                            direction: to_light,
                            color: terms.color,
                            intensity: terms.intensity * scene_attenuation(distance) * 0.25,
                            shadow: terms.shadow,
                        });
                    }
                }
            }
            4 => {
                let terms = crate::light::evaluate(
                    compiled,
                    point,
                    normal,
                    Vec3::Y,
                    1.0,
                    0.0,
                    1.0,
                    ray_depth,
                );
                scene_ambient += terms.color * terms.intensity * 0.22;
            }
            5 => {
                if let Ok(env) = crate::envmap::resolve(light) {
                    scene_ambient += env.sky_term(normal);
                    let blocked =
                        occluded(bvh, triangles, shadow_origin, env.sun_direction, f32::MAX);
                    shade_lights.push(crate::shader::ShadeLight {
                        direction: env.sun_direction,
                        color: env.sun_color,
                        intensity: 0.5,
                        shadow: if blocked { 1.0 } else { 0.0 },
                    });
                    continue;
                }
                let terms = crate::light::evaluate(
                    compiled,
                    point,
                    normal,
                    Vec3::Y,
                    1.0,
                    0.0,
                    1.0,
                    ray_depth,
                );
                let horizon = terms.color * 0.06;
                let zenith = terms.color * 0.26;
                scene_ambient += horizon.lerp(zenith, normal.y * 0.5 + 0.5) * terms.intensity;
            }
            _ => {}
        }
    }
    crate::shader::shade_lit(shaded, surface, &shade_lights, scene_ambient)
}

// ---- geometry from the SOP side -----------------------------------------------

/// The triangles of a SOP geometry, with its UVs where it has them and a planar
/// UV from the position where it does not.
pub fn mesh_from_geometry(geometry: &Geometry, material: SurfaceShader) -> Mesh {
    // Hair curves are drawn as thin ribbons, the same proxy the viewport uses.
    let ribbon = crate::groom::ribbon_geometry(geometry);
    let geometry = ribbon.as_ref().unwrap_or(geometry);
    let uv_column = geometry.attributes.vectors.get("uv");
    let uv2_column = geometry.attributes.vectors.get("uv2");
    let uv_at = |index: u32, point: Vec3| {
        uv_column
            .and_then(|column| column.get(index as usize))
            .map(|uv| Vec2::new(uv.x, uv.y))
            .unwrap_or_else(|| Vec2::new(point.x * 0.5 + 0.5, point.z * 0.5 + 0.5))
    };
    let mask_column = geometry.attributes.floats.get("light_link_mask");
    let mask_at = |index: u32| {
        mask_column
            .and_then(|column| column.get(index as usize))
            .copied()
            .map(|value| value.round() as u32)
            .unwrap_or(0b1111)
    };
    let uv2_at = |index: u32, fallback: Vec2| {
        uv2_column
            .and_then(|column| column.get(index as usize))
            .map(|uv| Vec2::new(uv.x, uv.y))
            .unwrap_or(fallback)
    };
    let mut triangles = Vec::with_capacity(geometry.indices.len() / 3);
    for tri in geometry.indices.chunks_exact(3) {
        let (Some(a), Some(b), Some(c)) = (
            geometry.positions.get(tri[0] as usize).copied(),
            geometry.positions.get(tri[1] as usize).copied(),
            geometry.positions.get(tri[2] as usize).copied(),
        ) else {
            continue;
        };
        let face = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let normal = |index: u32| {
            geometry
                .normals
                .get(index as usize)
                .copied()
                .filter(|value| value.length_squared() > 1e-8)
                .unwrap_or(face)
        };
        triangles.push(Triangle {
            a,
            b,
            c,
            na: normal(tri[0]),
            nb: normal(tri[1]),
            nc: normal(tri[2]),
            uv_a: uv_at(tri[0], a),
            uv_b: uv_at(tri[1], b),
            uv_c: uv_at(tri[2], c),
            uv2_a: uv2_at(tri[0], uv_at(tri[0], a)),
            uv2_b: uv2_at(tri[1], uv_at(tri[1], b)),
            uv2_c: uv2_at(tri[2], uv_at(tri[2], c)),
            material: 0,
            light_mask: mask_at(tri[0]),
        });
    }
    Mesh {
        triangles,
        material,
    }
}

/// A flat grid in the XY plane facing +z, with `columns * rows * 2` triangles.
/// The bench builds a 50,000 triangle mesh with it.
pub fn grid_mesh(
    columns: u32,
    rows: u32,
    half_width: f32,
    half_height: f32,
    material: SurfaceShader,
) -> Mesh {
    let columns = columns.max(1);
    let rows = rows.max(1);
    let mut triangles = Vec::with_capacity((columns * rows * 2) as usize);
    for row in 0..rows {
        for column in 0..columns {
            let uv0 = Vec2::new(column as f32 / columns as f32, row as f32 / rows as f32);
            let uv1 = Vec2::new(
                (column + 1) as f32 / columns as f32,
                (row + 1) as f32 / rows as f32,
            );
            let corner = |u: f32, v: f32| {
                Vec3::new(
                    (u * 2.0 - 1.0) * half_width,
                    (v * 2.0 - 1.0) * half_height,
                    0.0,
                )
            };
            let corners = [
                (uv0, corner(uv0.x, uv0.y)),
                (Vec2::new(uv1.x, uv0.y), corner(uv1.x, uv0.y)),
                (uv1, corner(uv1.x, uv1.y)),
                (Vec2::new(uv0.x, uv1.y), corner(uv0.x, uv1.y)),
            ];
            for (first, second, third) in [(0usize, 1, 2), (0, 2, 3)] {
                triangles.push(Triangle {
                    a: corners[first].1,
                    b: corners[second].1,
                    c: corners[third].1,
                    na: Vec3::Z,
                    nb: Vec3::Z,
                    nc: Vec3::Z,
                    uv_a: corners[first].0,
                    uv_b: corners[second].0,
                    uv_c: corners[third].0,
                    uv2_a: corners[first].0,
                    uv2_b: corners[second].0,
                    uv2_c: corners[third].0,
                    material: 0,
                    light_mask: 0b1111,
                });
            }
        }
    }
    Mesh {
        triangles,
        material,
    }
}

// ---- geometry from the LOP stage ----------------------------------------------

/// What a stage render found.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct StageStats {
    pub prims: usize,
    pub shaded: usize,
    /// Prims with a shape the renderer does not build, by path.
    pub skipped: Vec<String>,
    pub materials: usize,
    pub triangles: usize,
}

/// The material a stage prim names, with its shader prim read for its inputs.
pub fn material_at(stage: &Stage, path: &str) -> Option<SurfaceShader> {
    let composed = stage.compose();
    let prim = composed.get(path)?;
    if prim.kind != "Material" {
        return None;
    }
    let shader_path = composed
        .iter()
        .filter(|(child, child_prim)| {
            child.starts_with(&format!("{path}/")) && child_prim.kind == "Shader"
        })
        .map(|(child, _)| child.clone())
        .next()?;
    let shader = composed.get(&shader_path)?;
    // A graph on the shader prim wins: it is the whole material.
    if let Some(AttrValue::Text(graph)) = shader.attributes.get("string stream:shader") {
        if !graph.trim().is_empty() {
            let parsed = crate::shader::Graph::parse(graph).ok()?;
            return SurfaceShader::compile(&parsed).ok();
        }
    }
    let color = |name: &str, fallback: Vec3| match shader.attributes.get(name) {
        Some(AttrValue::Color3f(r, g, b)) => Vec3::new(*r, *g, *b),
        Some(AttrValue::Float3(x, y, z)) => Vec3::new(*x, *y, *z),
        _ => fallback,
    };
    let number = |name: &str, fallback: f32| match shader.attributes.get(name) {
        Some(AttrValue::Float(value)) => *value,
        Some(AttrValue::Double(value)) => *value as f32,
        _ => fallback,
    };
    let shaded = Shaded {
        normal: Vec3::Y,
        base_color: color("inputs:diffuseColor", Vec3::splat(0.8)),
        roughness: number("inputs:roughness", 0.5),
        metallic: number("inputs:metallic", 0.0),
        specular: number("inputs:specular", 1.0),
        emission: color("inputs:emissiveColor", Vec3::ZERO),
        opacity: number("inputs:opacity", 1.0),
    };
    Some(SurfaceShader::fixed(shaded))
}

/// Every material prim in a stage: its path and its shader.
pub fn materials_of(stage: &Stage) -> Vec<(String, SurfaceShader)> {
    let composed = stage.compose();
    let paths: Vec<String> = composed
        .iter()
        .filter(|(_, prim)| prim.kind == "Material")
        .map(|(path, _)| path.clone())
        .collect();
    paths
        .into_iter()
        .filter_map(|path| material_at(stage, &path).map(|shader| (path, shader)))
        .collect()
}

/// The world matrix of a prim: its own transform times every ancestor's.
fn world_matrix(composed: &std::collections::BTreeMap<String, Prim>, path: &str) -> Mat4 {
    let mut chain = Vec::new();
    let mut current = Some(path.to_string());
    while let Some(item) = current {
        if let Some(prim) = composed.get(&item) {
            if let Some(matrix) = prim.transform() {
                chain.push(matrix);
            }
        }
        if item == "/" {
            break;
        }
        current = item
            .rfind('/')
            .filter(|index| *index > 0)
            .map(|index| item[..index].to_string());
    }
    let mut world = Mat4::IDENTITY;
    for matrix in chain.iter().rev() {
        world = world * *matrix;
    }
    world
}

/// A cube of the prim's `size`, the way a USD Cube prim is a cube.
fn cube_triangles(size: f32, material: usize, world: Mat4) -> Vec<Triangle> {
    let half = size * 0.5;
    let point = |x: f32, y: f32, z: f32| world.transform_point3(Vec3::new(x, y, z));
    let normal = |x: f32, y: f32, z: f32| {
        world
            .transform_vector3(Vec3::new(x, y, z))
            .normalize_or(Vec3::new(x, y, z))
    };
    // Six faces, each with its own normal and its own 0..1 UVs.
    let faces: [(Vec3, Vec3, Vec3, Vec3); 6] = [
        // front (+z)
        (
            Vec3::new(-1.0, -1.0, 1.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(-1.0, 1.0, 1.0),
        ),
        // back (-z)
        (
            Vec3::new(1.0, -1.0, -1.0),
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(-1.0, 1.0, -1.0),
            Vec3::new(1.0, 1.0, -1.0),
        ),
        // right (+x)
        (
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(1.0, -1.0, -1.0),
            Vec3::new(1.0, 1.0, -1.0),
            Vec3::new(1.0, 1.0, 1.0),
        ),
        // left (-x)
        (
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(-1.0, -1.0, 1.0),
            Vec3::new(-1.0, 1.0, 1.0),
            Vec3::new(-1.0, 1.0, -1.0),
        ),
        // top (+y)
        (
            Vec3::new(-1.0, 1.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(1.0, 1.0, -1.0),
            Vec3::new(-1.0, 1.0, -1.0),
        ),
        // bottom (-y)
        (
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(1.0, -1.0, -1.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(-1.0, -1.0, 1.0),
        ),
    ];
    let mut triangles = Vec::with_capacity(12);
    for (a, b, c, d) in faces {
        // The face normal is the cross product of the edge, not a sum of
        // corners: a sum tilts the normal to the middle of the face.
        let face = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let face_normal = normal(face.x, face.y, face.z);
        let corners = [a * half, b * half, c * half, d * half];
        let points = corners.map(|corner| point(corner.x, corner.y, corner.z));
        let uvs = [
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ];
        for (first, second, third) in [(0usize, 1, 2), (0, 2, 3)] {
            triangles.push(Triangle {
                a: points[first],
                b: points[second],
                c: points[third],
                na: face_normal,
                nb: face_normal,
                nc: face_normal,
                uv_a: uvs[first],
                uv_b: uvs[second],
                uv_c: uvs[third],
                uv2_a: uvs[first],
                uv2_b: uvs[second],
                uv2_c: uvs[third],
                material,
                light_mask: 0b1111,
            });
        }
    }
    triangles
}

/// A sphere of the prim's `radius`, the way a USD Sphere prim is a sphere.
fn sphere_triangles(radius: f32, material: usize, world: Mat4) -> Vec<Triangle> {
    let segments = 32usize;
    let rings = 16usize;
    let point = |u: f32, v: f32| {
        let theta = u * std::f32::consts::TAU;
        let phi = v * std::f32::consts::PI;
        let local = Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin()) * radius;
        world.transform_point3(local)
    };
    let normal = |u: f32, v: f32| {
        let theta = u * std::f32::consts::TAU;
        let phi = v * std::f32::consts::PI;
        let local = Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin());
        world.transform_vector3(local).normalize_or(local)
    };
    let mut triangles = Vec::with_capacity(segments * rings * 2);
    for ring in 0..rings {
        for segment in 0..segments {
            let u0 = segment as f32 / segments as f32;
            let u1 = (segment + 1) as f32 / segments as f32;
            let v0 = ring as f32 / rings as f32;
            let v1 = (ring + 1) as f32 / rings as f32;
            if v1 - v0 <= 1e-6 {
                continue;
            }
            let corners = [(u0, v0), (u1, v0), (u1, v1), (u0, v1)];
            let points = corners.map(|(u, v)| point(u, v));
            let normals = corners.map(|(u, v)| normal(u, v));
            let uvs = corners.map(|(u, v)| Vec2::new(u, v));
            for (first, second, third) in [(0usize, 1, 2), (0, 2, 3)] {
                triangles.push(Triangle {
                    a: points[first],
                    b: points[second],
                    c: points[third],
                    na: normals[first],
                    nb: normals[second],
                    nc: normals[third],
                    uv_a: uvs[first],
                    uv_b: uvs[second],
                    uv_c: uvs[third],
                    uv2_a: uvs[first],
                    uv2_b: uvs[second],
                    uv2_c: uvs[third],
                    material,
                    light_mask: 0b1111,
                });
            }
        }
    }
    triangles
}

/// Build the meshes of a stage: every Cube and Sphere prim, with the material
/// its `material:binding` names, or the default material when it names none.
pub fn scene_from_stage(stage: &Stage, default: &SurfaceShader) -> (Vec<Mesh>, StageStats) {
    let composed = stage.compose();
    let mut stats = StageStats::default();
    let mut by_material: Vec<(String, SurfaceShader, Vec<Triangle>)> = Vec::new();
    let mut default_triangles = Vec::new();
    for (path, prim) in &composed {
        if matches!(
            prim.kind.as_str(),
            "Material" | "Shader" | "Scope" | "Xform" | ""
        ) {
            continue;
        }
        let size = match prim.attributes.get("size") {
            Some(AttrValue::Float(value)) => *value,
            _ => 2.0,
        };
        let radius = match prim.attributes.get("radius") {
            Some(AttrValue::Float(value)) => *value,
            _ => 1.0,
        };
        let has_shape = matches!(prim.kind.as_str(), "Cube" | "Sphere");
        if !has_shape {
            // A Mesh prim holds no points in this stage model, so it cannot be
            // shaded until a stage carries geometry.
            if !matches!(prim.kind.as_str(), "Material") {
                stats.skipped.push(path.clone());
            }
            continue;
        }
        stats.prims += 1;
        let world = world_matrix(&composed, path);
        let binding = match prim.attributes.get("material:binding") {
            Some(AttrValue::Rel(targets)) => targets.first().cloned(),
            Some(AttrValue::Token(target)) => Some(target.clone()),
            _ => None,
        };
        let material = binding
            .as_deref()
            .and_then(|target| material_at(stage, target));
        let triangles = if prim.kind == "Cube" {
            cube_triangles(size, 0, world)
        } else {
            sphere_triangles(radius, 0, world)
        };
        match material {
            Some(shader) => {
                let key = binding.unwrap_or_default();
                match by_material.iter_mut().find(|entry| entry.0 == key) {
                    Some(entry) => entry.2.extend(triangles),
                    None => by_material.push((key, shader, triangles)),
                }
            }
            None => default_triangles.extend(triangles),
        }
        stats.shaded += 1;
    }
    let mut meshes = Vec::new();
    for (_, shader, triangles) in by_material {
        meshes.push(Mesh {
            triangles,
            material: shader,
        });
    }
    if !default_triangles.is_empty() {
        meshes.push(Mesh {
            triangles: default_triangles,
            material: default.clone(),
        });
    }
    stats.materials = meshes.len();
    stats.triangles = meshes.iter().map(|mesh| mesh.triangles()).sum();
    (meshes, stats)
}

/// A plane facing +z, from -half to +half, used by the tests and the demos.
pub fn quad(half: f32, material: SurfaceShader) -> Mesh {
    let corners = [
        Vec3::new(-half, -half, 0.0),
        Vec3::new(half, -half, 0.0),
        Vec3::new(half, half, 0.0),
        Vec3::new(-half, half, 0.0),
    ];
    let uvs = [
        Vec2::new(0.0, 0.0),
        Vec2::new(1.0, 0.0),
        Vec2::new(1.0, 1.0),
        Vec2::new(0.0, 1.0),
    ];
    let mut triangles = Vec::with_capacity(2);
    for (first, second, third) in [(0usize, 1, 2), (0, 2, 3)] {
        triangles.push(Triangle {
            a: corners[first],
            b: corners[second],
            c: corners[third],
            na: Vec3::Z,
            nb: Vec3::Z,
            nc: Vec3::Z,
            uv_a: uvs[first],
            uv_b: uvs[second],
            uv_c: uvs[third],
            uv2_a: uvs[first],
            uv2_b: uvs[second],
            uv2_c: uvs[third],
            material: 0,
            light_mask: 0b1111,
        });
    }
    Mesh {
        triangles,
        material,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lop::Layer;
    use crate::shader::Graph;

    /// A camera that looks straight at the origin from `distance` away, with a
    /// 90 degree field of view, so a quad of `distance` fills the frame.
    fn flat_camera(distance: f32) -> Camera {
        Camera {
            eye: Vec3::new(0.0, 0.0, distance),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 90f32.to_radians(),
        }
    }

    fn stage_of(layer: Layer) -> Stage {
        Stage::new(layer)
    }

    fn material_prim(path: &str, color: Vec3, roughness: f32, metallic: f32) -> (Prim, Prim) {
        let mut material = Prim::new(path, "Material");
        material.attributes.insert(
            "outputs:surface".to_string(),
            AttrValue::Rel(vec![format!("{path}/Surface")]),
        );
        let mut shader = Prim::new(&format!("{path}/Surface"), "Shader");
        shader.attributes.insert(
            "info:id".to_string(),
            AttrValue::Token("UsdPreviewSurface".to_string()),
        );
        shader.attributes.insert(
            "inputs:diffuseColor".to_string(),
            AttrValue::Color3f(color.x, color.y, color.z),
        );
        shader
            .attributes
            .insert("inputs:roughness".to_string(), AttrValue::Float(roughness));
        shader
            .attributes
            .insert("inputs:metallic".to_string(), AttrValue::Float(metallic));
        shader
            .attributes
            .insert("inputs:specular".to_string(), AttrValue::Float(0.0));
        (material, shader)
    }

    #[test]
    fn vex_surface_shades_and_displaces_inside_the_renderer() {
        // @L comes from the renderer's first light: a head-on light gives 0.5.
        let light_material =
            SurfaceShader::compile_vex("@Cd = @L * 0.5;", "", 0.25).expect("compile");
        let mesh = quad(2.0, light_material);
        let (frame, _) = render(
            &[mesh],
            &flat_camera(2.0),
            &[Light::white(Vec3::Z, 1.0)],
            Vec3::ZERO,
            8,
            8,
        );
        assert!(
            (frame.at(4, 4).z - 0.5).abs() < 1e-4,
            "{:?}",
            frame.at(4, 4)
        );

        // A huge displacement is clamped to the same 1.0 move as a 1.0 move.
        let moved =
            SurfaceShader::compile_vex("", "@P += { 1.0, 0.0, 0.0 };", 1.0).expect("compile");
        let huge =
            SurfaceShader::compile_vex("", "@P += { 100.0, 0.0, 0.0 };", 1.0).expect("compile");
        let still = SurfaceShader::compile_vex("", "", 1.0).expect("compile");
        let lights = [Light::white(Vec3::Z, 1.0)];
        let (base, _) = render(
            &[quad(2.0, still)],
            &flat_camera(2.0),
            &lights,
            Vec3::ZERO,
            64,
            64,
        );
        let (one, _) = render(
            &[quad(2.0, moved)],
            &flat_camera(2.0),
            &lights,
            Vec3::ZERO,
            64,
            64,
        );
        let (big, _) = render(
            &[quad(2.0, huge)],
            &flat_camera(2.0),
            &lights,
            Vec3::ZERO,
            64,
            64,
        );
        assert_eq!(one.values, big.values);
        let lit = |frame: &Frame| {
            frame
                .values
                .iter()
                .filter(|pixel| pixel.length() > 1e-5)
                .count()
        };
        assert_eq!(lit(&base), 64 * 64);
        assert!(
            lit(&one) < lit(&base),
            "the quad should move off the left edge"
        );
        assert!(
            lit(&one) > 64 * 32,
            "the quad should still cover the right side"
        );

        // Scale zero keeps the geometry in place even with a moving snippet.
        let zero =
            SurfaceShader::compile_vex("", "@P += { 2.0, 0.0, 0.0 };", 0.0).expect("compile");
        let (none, _) = render(
            &[quad(2.0, zero)],
            &flat_camera(2.0),
            &lights,
            Vec3::ZERO,
            64,
            64,
        );
        assert_eq!(none.values, base.values);
    }

    #[test]
    fn a_flat_quad_fills_the_frame_with_one_value() {
        // A half value grey, one light of unit intensity head on: every pixel
        // is 0.5, and 0.5 is byte 128.
        let mesh = quad(2.0, SurfaceShader::fixed(Shaded::diffuse(Vec3::splat(0.5))));
        let lights = [Light::white(Vec3::Z, 1.0)];
        let (frame, stats) = render(&[mesh], &flat_camera(2.0), &lights, Vec3::ZERO, 32, 32);
        assert_eq!(stats.triangles, 2);
        for y in 0..32 {
            for x in 0..32 {
                let value = frame.at(x, y);
                assert!(
                    (value - Vec3::splat(0.5)).abs().max_element() < 1e-5,
                    "pixel {x},{y} is {value:?}"
                );
                assert_eq!(frame.byte(x, y, 0), 128, "pixel {x},{y} byte");
            }
        }
        // The same quad with the light sixty degrees off is exactly half as lit.
        // The tolerance is 1e-4 because the f32 sine and cosine of sixty degrees
        // are a hair off unit length, which costs the last two digits.
        let corner = Vec3::new(60f32.to_radians().sin(), 0.0, 60f32.to_radians().cos())
            .normalize_or(Vec3::Y);
        let (frame, _) = render(
            &[quad(2.0, SurfaceShader::fixed(Shaded::diffuse(Vec3::ONE)))],
            &flat_camera(2.0),
            &[Light::white(corner, 1.0)],
            Vec3::ZERO,
            8,
            8,
        );
        assert!(
            (frame.at(4, 4).x - 0.5).abs() < 1e-4,
            "{:?}",
            frame.at(4, 4)
        );
        assert_eq!(frame.byte(4, 4, 0), 128);
    }

    #[test]
    fn a_stage_with_two_bindings_shades_each_prim_at_once() {
        let mut layer = Layer::new("test");
        layer.set_prim(Prim::new("/root", "Xform"));
        let (red, red_shader) = material_prim("/root/materials/red", Vec3::X, 0.5, 0.0);
        layer.set_prim(red);
        layer.set_prim(red_shader);
        let (blue, blue_shader) = material_prim("/root/materials/blue", Vec3::Z, 0.5, 0.0);
        layer.set_prim(blue);
        layer.set_prim(blue_shader);
        for (path, x, binding) in [
            ("/root/geo/left", -2.0f32, Some("/root/materials/red")),
            ("/root/geo/middle", 0.0, None),
            ("/root/geo/right", 2.0, Some("/root/materials/blue")),
        ] {
            let mut cube = Prim::new(path, "Cube");
            cube.set_transform(Mat4::from_translation(Vec3::new(x, 0.0, 0.0)));
            if let Some(binding) = binding {
                cube.attributes.insert(
                    "material:binding".to_string(),
                    AttrValue::Rel(vec![binding.to_string()]),
                );
            }
            layer.set_prim(cube);
        }
        let stage = stage_of(layer);
        let default = SurfaceShader::fixed(Shaded::diffuse(Vec3::new(0.0, 0.5, 0.0)));
        let (meshes, stats) = scene_from_stage(&stage, &default);
        assert_eq!(stats.prims, 3);
        assert_eq!(stats.shaded, 3);
        assert_eq!(stats.materials, 3, "two bound materials and the default");
        // The camera sees the three cubes side by side.
        let camera = Camera {
            eye: Vec3::new(0.0, 0.0, 6.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            fov_y: 60f32.to_radians(),
        };
        let (frame, _) = render(
            &meshes,
            &camera,
            &[Light::white(Vec3::Z, 1.0)],
            Vec3::ZERO,
            512,
            512,
        );
        let left = frame.at(100, 256);
        let middle = frame.at(256, 256);
        let right = frame.at(420, 256);
        assert!(
            (left - Vec3::X).abs().max_element() < 1e-4,
            "left is {left:?}"
        );
        assert!(
            (middle - Vec3::new(0.0, 0.5, 0.0)).abs().max_element() < 1e-4,
            "the unbound prim is {middle:?}"
        );
        assert!(
            (right - Vec3::Z).abs().max_element() < 1e-4,
            "right is {right:?}"
        );
        // The three materials are the ones the prims name.
        assert_eq!(meshes.len(), 3);
    }

    #[test]
    fn a_graph_material_on_the_shader_prim_shades_the_stage() {
        // The same stage, but the red material carries a graph: a Constant of
        // (0, 1, 0) into the surface, so the bound prim turns green.
        let mut layer = Layer::new("test");
        layer.set_prim(Prim::new("/root", "Xform"));
        let (mut material, mut shader) = material_prim("/root/materials/graph", Vec3::X, 0.5, 0.0);
        material.attributes.insert(
            "outputs:surface".to_string(),
            AttrValue::Rel(vec!["/root/materials/graph/Surface".to_string()]),
        );
        let graph = Graph {
            nodes: vec![
                serde_json::from_str::<crate::shader::ShaderNode>(
                    r#"{"id":1,"kind":"Constant","values":[0.0,1.0,0.0]}"#,
                )
                .expect("a constant"),
                // Roughness one with the specular lobe off, so the pixel is
                // the graph's base colour and nothing else.
                serde_json::from_str::<crate::shader::ShaderNode>(
                    r#"{"id":2,"kind":"Principled","inputs":[1,null,null,null,null,null,null],"values":[0.8,0.8,0.8,1.0,0.0,0.0,0.0,0.0,0.0,1.0]}"#,
                )
                .expect("a surface"),
                serde_json::from_str::<crate::shader::ShaderNode>(
                    r#"{"id":3,"kind":"Output","inputs":[2]}"#,
                )
                .expect("an output"),
            ],
            output: Some(3),
        };
        shader.attributes.insert(
            "string stream:shader".to_string(),
            AttrValue::Text(graph.to_text()),
        );
        layer.set_prim(material);
        layer.set_prim(shader);
        let mut cube = Prim::new("/root/geo/box", "Cube");
        cube.attributes.insert(
            "material:binding".to_string(),
            AttrValue::Rel(vec!["/root/materials/graph".to_string()]),
        );
        layer.set_prim(cube);
        let stage = stage_of(layer);
        let default = SurfaceShader::fixed(Shaded::diffuse(Vec3::splat(0.1)));
        let (meshes, _) = scene_from_stage(&stage, &default);
        let (frame, _) = render(
            &meshes,
            &Camera {
                eye: Vec3::new(0.0, 0.0, 5.0),
                target: Vec3::ZERO,
                up: Vec3::Y,
                fov_y: 45f32.to_radians(),
            },
            &[Light::white(Vec3::Z, 1.0)],
            Vec3::ZERO,
            16,
            16,
        );
        let middle = frame.at(8, 8);
        assert!((middle - Vec3::Y).abs().max_element() < 1e-4, "{middle:?}");
    }

    #[test]
    fn a_mesh_prim_is_reported_as_unshaded() {
        let mut layer = Layer::new("test");
        layer.set_prim(Prim::new("/root", "Xform"));
        layer.set_prim(Prim::new("/root/geo/points", "Mesh"));
        let stage = stage_of(layer);
        let default = SurfaceShader::fixed(Shaded::diffuse(Vec3::ONE));
        let (meshes, stats) = scene_from_stage(&stage, &default);
        assert!(meshes.is_empty());
        assert_eq!(stats.shaded, 0);
        assert_eq!(stats.skipped, vec!["/root/geo/points".to_string()]);
    }

    #[test]
    fn sop_geometry_turns_into_shaded_triangles() {
        let mut geometry = Geometry::with_capacity(4, 2);
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            geometry.add_point(Vec3::new(x, y, 0.0), Vec3::Z, Vec3::ONE, 1.0);
        }
        geometry.indices = vec![0, 1, 2, 0, 2, 3];
        let mesh = mesh_from_geometry(
            &geometry,
            SurfaceShader::fixed(Shaded::diffuse(Vec3::splat(0.25))),
        );
        assert_eq!(mesh.triangles(), 2);
        let (frame, stats) = render(
            &[mesh],
            &flat_camera(1.0),
            &[Light::white(Vec3::Z, 1.0)],
            Vec3::ZERO,
            8,
            8,
        );
        assert_eq!(stats.triangles, 2);
        assert!((frame.at(4, 4).x - 0.25).abs() < 1e-5);
        assert_eq!(frame.byte(4, 4, 0), 64);
    }
}
