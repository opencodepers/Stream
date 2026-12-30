//! UV Bake: rasterise a material or a constant colour into UV textures.
//!
//! The bake node takes the geometry UVs, splits triangles by UDIM tile, fills
//! one square RGBA texture per used tile at the requested resolution (256 to
//! 4096), dilates the islands by the padding amount and stores the result on
//! `Geometry::baked`. The Scene View then samples that texture on the model
//! through `SurfaceShader::baked`, and the glTF exporter writes one PNG per
//! tile beside the model and references each one from its own material, image
//! and texture entry.
//!
//! The material source comes from the display network's active MatNetwork.
//! `Graph::evaluate_branch` publishes its values for the duration of the
//! cook, so the viewport, the headless CLI and Python panels all bake the same
//! shader; with no active material the node falls back to the constant colour.

use std::collections::{BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use glam::{Vec2, Vec3};

use crate::geometry::Geometry;
use crate::nodes::{NodeKind, Values};
use crate::shader::{Shaded, Surface, SurfaceShader};
use crate::sop_extra::slot;

// ---- progress and status ---------------------------------------------------

static ACTIVE: AtomicBool = AtomicBool::new(false);
static DONE_ROWS: AtomicUsize = AtomicUsize::new(0);
static TOTAL_ROWS: AtomicUsize = AtomicUsize::new(0);
static STATUS: Mutex<String> = Mutex::new(String::new());

/// The progress and result line shown in the Parameters pane and the Scene
/// View while a bake runs and after it finishes.
#[derive(Clone, Debug, PartialEq)]
pub struct BakeStatus {
    pub fraction: f32,
    pub text: String,
    pub running: bool,
}

pub fn bake_status() -> Option<BakeStatus> {
    let text = STATUS.lock().map(|value| value.clone()).unwrap_or_default();
    if text.is_empty() {
        return None;
    }
    let total = TOTAL_ROWS.load(Ordering::Relaxed);
    let done = DONE_ROWS.load(Ordering::Relaxed);
    let fraction = if total == 0 {
        0.0
    } else {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    };
    Some(BakeStatus {
        fraction,
        text,
        running: ACTIVE.load(Ordering::Relaxed),
    })
}

fn set_status(text: impl Into<String>, active: bool) {
    if let Ok(mut status) = STATUS.lock() {
        *status = text.into();
    }
    ACTIVE.store(active, Ordering::Relaxed);
}

// ---- scene material context ------------------------------------------------

static SCENE_MATERIAL: Mutex<Option<Values>> = Mutex::new(None);

/// Publish the active MatNetwork values for the next nodes to cook. Called by
/// `Graph::evaluate_branch` and cleared when the branch finishes.
pub fn set_scene_material(values: Option<Values>) {
    if let Ok(mut slot) = SCENE_MATERIAL.lock() {
        *slot = values;
    }
}

fn scene_material() -> Option<Values> {
    SCENE_MATERIAL.lock().ok().and_then(|slot| slot.clone())
}

// ---- baked texture ---------------------------------------------------------

pub use crate::geometry::{BakedTexture, BakedTile};

impl BakedTile {
    pub fn png_bytes(&self) -> Vec<u8> {
        crate::png::encode(self.width, self.height, &self.rgba)
    }

    fn texel(&self, x: i32, y: i32) -> Vec3 {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        let index = (y * self.width as usize + x) * 4;
        Vec3::new(
            self.rgba[index] as f32 / 255.0,
            self.rgba[index + 1] as f32 / 255.0,
            self.rgba[index + 2] as f32 / 255.0,
        )
    }

    /// Bilinear sample inside the tile, with u and v repeating when they leave
    /// 0..1. Row 0 of the PNG is v = 0, the same convention as `Texture`.
    pub fn sample(&self, local: Vec2) -> Vec3 {
        if self.width == 0
            || self.height == 0
            || self.rgba.len() < (self.width as usize * self.height as usize * 4)
        {
            return Vec3::ONE;
        }
        let u = local.x.rem_euclid(1.0) * self.width as f32 - 0.5;
        let v = local.y.rem_euclid(1.0) * self.height as f32 - 0.5;
        let x0 = u.floor() as i32;
        let y0 = v.floor() as i32;
        let tx = u - u.floor();
        let ty = v - v.floor();
        let top = self.texel(x0, y0).lerp(self.texel(x0 + 1, y0), tx);
        let bottom = self.texel(x0, y0 + 1).lerp(self.texel(x0 + 1, y0 + 1), tx);
        top.lerp(bottom, ty)
    }

    /// The colour at a pixel, or black outside the image.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0, 0, 0, 0];
        }
        let index = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[index],
            self.rgba[index + 1],
            self.rgba[index + 2],
            self.rgba[index + 3],
        ]
    }
}

impl BakedTexture {
    pub fn tile(&self, number: u32) -> Option<&BakedTile> {
        self.tiles.iter().find(|tile| tile.number == number)
    }

    /// Tile numbers in increasing order.
    pub fn tile_numbers(&self) -> Vec<u32> {
        self.tiles.iter().map(|tile| tile.number).collect()
    }

    /// Sample the baked texture at a global UV. A single 1001 tile repeats
    /// over any UV; a UDIM layout picks the tile that owns the UV cell.
    pub fn sample(&self, uv: Vec2) -> Vec3 {
        let Some(first) = self.tiles.first() else {
            return Vec3::ONE;
        };
        if self.tiles.len() == 1 && first.number == 1001 {
            return first.sample(uv);
        }
        let number = uv_tile_number(uv);
        if let Some(tile) = self.tile(number) {
            return tile.sample(tile_local_uv(uv, number));
        }
        // UVs outside the baked tiles show the first tile so the model never
        // turns black when a stray island sits outside the layout.
        first.sample(uv)
    }
}

// ---- UDIM helpers ----------------------------------------------------------

/// UDIM number for a global UV: 1001 + tile_u + 10 * tile_v.
pub fn uv_tile_number(uv: Vec2) -> u32 {
    let u = uv.x.floor();
    let v = uv.y.floor();
    if !u.is_finite() || !v.is_finite() {
        return 1001;
    }
    let u = u.clamp(0.0, 9.0) as u32;
    let v = v.clamp(0.0, 9.0) as u32;
    1001 + u + 10 * v
}

/// Tile origin (tile_u, tile_v) for a UDIM number.
pub fn tile_origin(number: u32) -> (u32, u32) {
    let offset = number.saturating_sub(1001);
    (offset % 10, offset / 10)
}

/// Local 0..1 UV inside a UDIM tile from a global UV.
pub fn tile_local_uv(uv: Vec2, number: u32) -> Vec2 {
    let (u, v) = tile_origin(number);
    Vec2::new(uv.x - u as f32, uv.y - v as f32)
}

/// UDIM tiles used by the triangles of a geometry, sorted. Triangles are
/// assigned by their UV centroid.
pub fn mesh_uv_tiles(geometry: &Geometry, uv_name: &str) -> Vec<u32> {
    let Some(uvs) = geometry.attributes.vectors.get(uv_name.trim()) else {
        return Vec::new();
    };
    let mut tiles: BTreeSet<u32> = BTreeSet::new();
    for triangle in geometry.indices.chunks_exact(3) {
        let get = |point: u32| uvs.get(point as usize).copied().unwrap_or(Vec3::ZERO);
        let center = (get(triangle[0]) + get(triangle[1]) + get(triangle[2])) / 3.0;
        tiles.insert(uv_tile_number(Vec2::new(center.x, center.y)));
    }
    tiles.into_iter().collect()
}

/// Write one PNG per baked tile beside `model_path` and return `(number,
/// file name)` pairs. Returns `None` when the geometry has no bake.
pub fn write_baked_pngs(
    geometry: &Geometry,
    model_path: &std::path::Path,
) -> Result<Option<Vec<(u32, String)>>, String> {
    let Some(baked) = &geometry.baked else {
        return Ok(None);
    };
    let parent = model_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let stem = model_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("model");
    let mut names = Vec::new();
    for tile in &baked.tiles {
        let name = format!("{stem}_{}.png", tile.number);
        let path = parent.join(&name);
        let bytes = tile.png_bytes();
        std::fs::write(&path, bytes)
            .map_err(|error| format!("export: could not write {}: {error}", path.display()))?;
        names.push((tile.number, name));
    }
    Ok(Some(names))
}

/// Build a tiled glTF material from a bake. With `names`, the images are
/// external URIs and carry no embedded PNG bytes; without, PNG bytes are
/// embedded in the glTF buffer (the browser and in-memory export path).
pub fn tiled_material(
    baked: &BakedTexture,
    names: Option<&[(u32, String)]>,
    base: Option<&crate::geometry_types::GltfMaterial>,
) -> crate::geometry_types::GltfMaterial {
    let tiles = baked
        .tiles
        .iter()
        .map(|tile| {
            let uri = names.and_then(|list| {
                list.iter()
                    .find(|(number, _)| *number == tile.number)
                    .map(|(_, name)| name.clone())
            });
            let png = if uri.is_some() {
                Vec::new()
            } else {
                tile.png_bytes()
            };
            crate::geometry_types::GltfTile {
                number: tile.number,
                base: Some(crate::geometry_types::GltfTexture {
                    png,
                    uri,
                    tiling: Vec2::ONE,
                    offset: Vec2::ZERO,
                    uv_set: 0,
                    wrap: 0,
                    strength: 1.0,
                }),
                normal: None,
            }
        })
        .collect();
    crate::geometry_types::GltfMaterial {
        base_color: base.map_or(Vec3::splat(0.8), |material| material.base_color),
        roughness: base.map_or(0.5, |material| material.roughness),
        metallic: base.map_or(0.0, |material| material.metallic),
        base: None,
        normal: None,
        tiles,
    }
}

/// Replicate an existing material once per UDIM tile so a multi-tile layout
/// exports one texture set per tile even without a bake.
pub fn tiled_material_from_base(
    existing: &crate::geometry_types::GltfMaterial,
    tiles: &[u32],
) -> crate::geometry_types::GltfMaterial {
    crate::geometry_types::GltfMaterial {
        base_color: existing.base_color,
        roughness: existing.roughness,
        metallic: existing.metallic,
        base: None,
        normal: None,
        tiles: tiles
            .iter()
            .map(|number| crate::geometry_types::GltfTile {
                number: *number,
                base: existing.base.clone(),
                normal: existing.normal.clone(),
            })
            .collect(),
    }
}

// ---- the bake node ---------------------------------------------------------

const RESOLUTIONS: [u32; 5] = [256, 512, 1024, 2048, 4096];

/// Node entry point for UV Bake. Other kinds return `None`.
pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Option<Geometry> {
    if kind != NodeKind::UvBake {
        return None;
    }
    let src = slot(inputs, 0).cloned().unwrap_or_default();
    Some(bake_with_map(
        &src,
        p.ev(0),
        p.v(1),
        p.ev(2),
        p.iv(3),
        p.string(4),
        p.ev(5),
        p.iv(6),
        p.f(7),
        p.f(8),
    ))
}

fn now_ms() -> f64 {
    #[cfg(target_arch = "wasm32")]
    {
        js_sys::Date::now()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as f64)
            .unwrap_or(0.0)
    }
}

struct BakeTriangle {
    uv: [Vec2; 3],
    pos: [Vec3; 3],
    normal: [Vec3; 3],
    tangent: [Vec3; 3],
    bitangent: [Vec3; 3],
    /// Baked colour at each corner, evaluated before the row threads start.
    color: [[f32; 3]; 3],
}

fn hash_f32(hasher: &mut std::collections::hash_map::DefaultHasher, value: f32) {
    value.to_bits().hash(hasher);
}

fn bake(
    src: &Geometry,
    material_mode: usize,
    color: Vec3,
    resolution_choice: usize,
    padding: i32,
    uv_name: &str,
) -> Geometry {
    bake_with_map(
        src,
        material_mode,
        color,
        resolution_choice,
        padding,
        uv_name,
        0,
        16,
        1.0,
        1.0,
    )
}

const BAKE_MAPS: [&str; 4] = ["Base Colour", "Normal", "Ambient Occlusion", "Curvature"];

#[allow(clippy::too_many_arguments)]
fn bake_with_map(
    src: &Geometry,
    material_mode: usize,
    color: Vec3,
    resolution_choice: usize,
    padding: i32,
    uv_name: &str,
    map_choice: usize,
    samples: i32,
    distance: f32,
    strength: f32,
) -> Geometry {
    let mut out = src.clone();
    let map = map_choice.min(BAKE_MAPS.len() - 1);
    let samples = samples.clamp(1, 64) as usize;
    let distance = distance.clamp(0.01, 1000.0);
    let strength = strength.clamp(0.0, 10.0);
    let uv_name = if uv_name.trim().is_empty() {
        "uv"
    } else {
        uv_name.trim()
    };
    let Some(uvs) = src.attributes.vectors.get(uv_name) else {
        set_status("UV Bake: no UV attribute", false);
        return out;
    };
    if src.indices.len() < 3 {
        set_status("UV Bake: no triangles", false);
        return out;
    }
    let resolution = RESOLUTIONS[resolution_choice.min(RESOLUTIONS.len() - 1)];
    let padding = padding.clamp(0, 32) as usize;

    let scene = scene_material();
    let (shader, source_label) = if material_mode == 0 {
        match &scene {
            Some(values) => {
                let (shader, error) = crate::shader::compile_material(values);
                if error.is_some() {
                    (
                        SurfaceShader::fixed(Shaded::diffuse(color)),
                        "Constant colour (material error)".to_string(),
                    )
                } else {
                    (shader, "Scene material".to_string())
                }
            }
            None => (
                SurfaceShader::fixed(Shaded::diffuse(color)),
                "Constant colour".to_string(),
            ),
        }
    } else {
        (
            SurfaceShader::fixed(Shaded::diffuse(color)),
            "Constant colour".to_string(),
        )
    };

    let tiles = mesh_uv_tiles(src, uv_name);
    if tiles.is_empty() {
        set_status("UV Bake: no UV triangles", false);
        return out;
    }
    let source_label = if map == 0 {
        source_label
    } else {
        format!("{} · {source_label}", BAKE_MAPS[map])
    };
    let vertex_ao = if map == 2 {
        compute_ao(src, samples, distance)
    } else {
        Vec::new()
    };
    let vertex_curvature = if map == 3 {
        compute_curvature(src)
    } else {
        Vec::new()
    };

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    resolution.hash(&mut hasher);
    padding.hash(&mut hasher);
    source_label.hash(&mut hasher);
    uv_name.hash(&mut hasher);
    map.hash(&mut hasher);
    samples.hash(&mut hasher);
    hash_f32(&mut hasher, distance);
    hash_f32(&mut hasher, strength);
    for value in [color.x, color.y, color.z] {
        hash_f32(&mut hasher, value);
    }
    if material_mode == 0
        && let Some(values) = &scene
    {
        crate::shader::material_key(values).hash(&mut hasher);
    }
    for triangle in src.indices.chunks_exact(3) {
        for &point in triangle {
            if let Some(position) = src.positions.get(point as usize) {
                for value in position.to_array() {
                    hash_f32(&mut hasher, value);
                }
            }
            if let Some(uv) = uvs.get(point as usize) {
                hash_f32(&mut hasher, uv.x);
                hash_f32(&mut hasher, uv.y);
            }
        }
    }
    let key = hasher.finish();

    let started = now_ms();
    ACTIVE.store(true, Ordering::Relaxed);
    DONE_ROWS.store(0, Ordering::Relaxed);
    TOTAL_ROWS.store(tiles.len() * resolution as usize, Ordering::Relaxed);
    set_status(
        format!(
            "Baking {}×{} · {} tile{}…",
            resolution,
            resolution,
            tiles.len(),
            if tiles.len() == 1 { "" } else { "s" }
        ),
        true,
    );

    let mut baked_tiles = Vec::new();
    for (tile_index, &number) in tiles.iter().enumerate() {
        let (origin_u, origin_v) = tile_origin(number);
        let origin = Vec2::new(origin_u as f32, origin_v as f32);
        let mut triangles = Vec::new();
        for triangle in src.indices.chunks_exact(3) {
            let get_uv = |point: u32| uvs.get(point as usize).copied().unwrap_or(Vec3::ZERO);
            let global = [
                Vec2::new(get_uv(triangle[0]).x, get_uv(triangle[0]).y),
                Vec2::new(get_uv(triangle[1]).x, get_uv(triangle[1]).y),
                Vec2::new(get_uv(triangle[2]).x, get_uv(triangle[2]).y),
            ];
            let center = (global[0] + global[1] + global[2]) / 3.0;
            if uv_tile_number(center) != number {
                continue;
            }
            let (Some(p0), Some(p1), Some(p2)) = (
                src.positions.get(triangle[0] as usize).copied(),
                src.positions.get(triangle[1] as usize).copied(),
                src.positions.get(triangle[2] as usize).copied(),
            ) else {
                continue;
            };
            let pos = [p0, p1, p2];
            let local = [global[0] - origin, global[1] - origin, global[2] - origin];
            let face = (p1 - p0).cross(p2 - p0).normalize_or(Vec3::Y);
            let vertex_normal = |index: u32| {
                src.normals
                    .get(index as usize)
                    .copied()
                    .filter(|value| value.length_squared() > 1e-8)
                    .unwrap_or(face)
            };
            let normal = [
                vertex_normal(triangle[0]),
                vertex_normal(triangle[1]),
                vertex_normal(triangle[2]),
            ];
            let dp1 = p1 - p0;
            let dp2 = p2 - p0;
            let duv1 = local[1] - local[0];
            let duv2 = local[2] - local[0];
            let det = duv1.x * duv2.y - duv2.x * duv1.y;
            let (mut tangent, mut bitangent) = if det.abs() > 1e-14 {
                (
                    (dp1 * duv2.y - dp2 * duv1.y) / det,
                    (dp2 * duv1.x - dp1 * duv2.x) / det,
                )
            } else {
                let tangent = if face.x.abs() < 0.9 {
                    face.cross(Vec3::X)
                } else {
                    face.cross(Vec3::Z)
                }
                .normalize_or(Vec3::X);
                (tangent, face.cross(tangent).normalize_or(Vec3::Z))
            };
            // Gram-Schmidt against the first vertex normal.
            tangent = (tangent - normal[0] * normal[0].dot(tangent)).normalize_or(Vec3::X);
            bitangent = bitangent.normalize_or(normal[0].cross(tangent));
            // Face tangent frame for the tangent-space normal map.
            let fallback_tangent = if face.x.abs() < 0.9 {
                face.cross(Vec3::X)
            } else {
                face.cross(Vec3::Z)
            }
            .normalize_or(Vec3::X);
            let face_tangent = (tangent - face * face.dot(tangent)).normalize_or(fallback_tangent);
            let mut face_bitangent = face.cross(face_tangent).normalize_or(Vec3::Z);
            if face_bitangent.dot(bitangent) < 0.0 {
                face_bitangent = -face_bitangent;
            }
            let mut corner_color = [[0.0_f32; 3]; 3];
            for corner in 0..3 {
                let uv = Vec2::new(local[corner].x, local[corner].y);
                corner_color[corner] = match map {
                    1 => {
                        let n = normal[corner].normalize_or(face);
                        [
                            (0.5 + 0.5 * n.dot(face_tangent) * strength).clamp(0.0, 1.0),
                            (0.5 + 0.5 * n.dot(face_bitangent) * strength).clamp(0.0, 1.0),
                            (0.5 + 0.5 * n.dot(face) * strength).clamp(0.0, 1.0),
                        ]
                    }
                    2 => {
                        let ao = vertex_ao
                            .get(triangle[corner] as usize)
                            .copied()
                            .unwrap_or(1.0);
                        [ao, ao, ao]
                    }
                    3 => {
                        let k = vertex_curvature
                            .get(triangle[corner] as usize)
                            .copied()
                            .unwrap_or(0.0);
                        let value = (0.5 + 0.5 * k * strength).clamp(0.0, 1.0);
                        [value, value, value]
                    }
                    _ => {
                        let surface = Surface {
                            position: pos[corner],
                            normal: normal[corner],
                            view: Vec3::Z,
                            uv,
                            uv2: uv,
                            tangent,
                            bitangent,
                        };
                        shader.eval(&surface).base_color.to_array()
                    }
                };
            }
            triangles.push(BakeTriangle {
                uv: local,
                pos,
                normal,
                tangent: [tangent; 3],
                bitangent: [bitangent; 3],
                color: corner_color,
            });
        }
        let mut rgba = rasterize_tile(&triangles, resolution as usize);
        pad_and_fill(&mut rgba, resolution as usize, padding);
        baked_tiles.push(BakedTile {
            number,
            width: resolution,
            height: resolution,
            rgba,
        });
        // Keep the row counter in step even when a tile had no triangles.
        DONE_ROWS.store((tile_index + 1) * resolution as usize, Ordering::Relaxed);
    }

    let elapsed_ms = (now_ms() - started).max(0.0) as f32;
    let baked = Arc::new(BakedTexture {
        resolution,
        padding: padding as u32,
        source: source_label.clone(),
        tiles: baked_tiles,
        elapsed_ms,
        key,
    });
    let text = format!(
        "Baked {}×{} · {} tile{} · {} · {:.0} ms",
        resolution,
        resolution,
        baked.tiles.len(),
        if baked.tiles.len() == 1 { "" } else { "s" },
        source_label,
        elapsed_ms
    );
    out.baked = Some(baked);
    DONE_ROWS.store(TOTAL_ROWS.load(Ordering::Relaxed), Ordering::Relaxed);
    set_status(text, false);
    out
}

/// Baked per-vertex ambient occlusion: fraction of a cosine-weighted
/// hemisphere around the point normal that escapes the mesh within
/// `distance`. One on open planes and convex shapes, darker in corners.
fn compute_ao(src: &Geometry, samples: usize, distance: f32) -> Vec<f32> {
    let count = src.point_count();
    let mut out = vec![1.0_f32; count];
    let mut fallback = vec![Vec3::ZERO; count];
    let mut triangles: Vec<[Vec3; 3]> = Vec::new();
    for tri in src.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= count || b >= count || c >= count {
            continue;
        }
        let (pa, pb, pc) = (src.positions[a], src.positions[b], src.positions[c]);
        let cross = (pb - pa).cross(pc - pa);
        fallback[a] += cross;
        fallback[b] += cross;
        fallback[c] += cross;
        triangles.push([pa, pb, pc]);
    }
    let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
    for point in 0..count {
        let position = src.positions[point];
        let mut normal = src
            .normals
            .get(point)
            .copied()
            .filter(|normal| normal.length_squared() > 1e-8)
            .unwrap_or_else(|| fallback[point]);
        if normal.length_squared() < 1e-12 {
            normal = Vec3::Y;
        } else {
            normal = normal.normalize();
        }
        let helper = if normal.x.abs() < 0.9 {
            Vec3::X
        } else {
            Vec3::Z
        };
        let tangent = (helper - normal * helper.dot(normal)).normalize_or(Vec3::X);
        let bitangent = normal.cross(tangent).normalize_or(Vec3::Z);
        let origin = position + normal * 1e-3;
        let mut blocked = 0usize;
        for sample in 0..samples {
            let radius = ((sample as f32 + 0.5) / samples as f32).sqrt();
            let angle = sample as f32 * golden;
            let (sin, cos) = angle.sin_cos();
            let direction = (tangent * (radius * cos)
                + bitangent * (radius * sin)
                + normal * (1.0 - radius * radius).max(0.0).sqrt())
            .normalize_or(normal);
            if triangles
                .iter()
                .any(|tri| ray_hits_triangle(origin, direction, tri, distance))
            {
                blocked += 1;
            }
        }
        out[point] = 1.0 - blocked as f32 / samples.max(1) as f32;
    }
    out
}

fn ray_hits_triangle(origin: Vec3, direction: Vec3, tri: &[Vec3; 3], max_t: f32) -> bool {
    let [a, b, c] = *tri;
    let e1 = b - a;
    let e2 = c - a;
    let p = direction.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return false;
    }
    let inv = 1.0 / det;
    let tvec = origin - a;
    let u = tvec.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = tvec.cross(e1);
    let v = direction.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = e2.dot(q) * inv;
    t > 1e-4 && t < max_t
}

/// Signed mean curvature per point from the Laplacian: positive on convex
/// edges and domes, negative in concave corners, zero on flat faces.
fn compute_curvature(src: &Geometry) -> Vec<f32> {
    let count = src.point_count();
    let mut sum = vec![Vec3::ZERO; count];
    let mut length = vec![0.0_f32; count];
    let mut neighbours = vec![0_u32; count];
    let mut add = |a: usize, b: usize| {
        if a < count && b < count && a != b {
            let delta = src.positions[b] - src.positions[a];
            sum[a] += delta;
            length[a] += delta.length();
            neighbours[a] += 1;
        }
    };
    for tri in src.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        add(a, b);
        add(b, a);
        add(b, c);
        add(c, b);
        add(c, a);
        add(a, c);
    }
    let mut out = vec![0.0_f32; count];
    for point in 0..count {
        if neighbours[point] == 0 {
            continue;
        }
        let lap = sum[point] / neighbours[point] as f32;
        let mean_edge = (length[point] / neighbours[point] as f32).max(1e-5);
        let mut normal = src
            .normals
            .get(point)
            .copied()
            .filter(|normal| normal.length_squared() > 1e-8)
            .unwrap_or(Vec3::Y);
        if normal.length_squared() < 1e-12 {
            normal = Vec3::Y;
        } else {
            normal = normal.normalize();
        }
        out[point] = (-lap.dot(normal) / mean_edge).clamp(-1.0, 1.0);
    }
    out
}

fn rasterize_tile(triangles: &[BakeTriangle], res: usize) -> Vec<u8> {
    if res == 0 {
        return Vec::new();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
            .clamp(1, 8)
            .min(res);
        let band = res.div_ceil(threads);
        let bands: Vec<Vec<u8>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|thread| {
                    let start = thread * band;
                    let end = ((thread + 1) * band).min(res);
                    scope.spawn(move || rasterize_rows(triangles, res, start, end))
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().unwrap_or_default())
                .collect()
        });
        let mut out = Vec::with_capacity(res * res * 4);
        for band in bands {
            out.extend_from_slice(&band);
        }
        out
    }
    #[cfg(target_arch = "wasm32")]
    {
        rasterize_rows(triangles, res, 0, res)
    }
}

fn rasterize_rows(triangles: &[BakeTriangle], res: usize, start: usize, end: usize) -> Vec<u8> {
    let mut out = vec![0u8; (end.saturating_sub(start)) * res * 4];
    let inv = 1.0 / res as f32;
    for y in start..end {
        let v = (y as f32 + 0.5) * inv;
        let row = (y - start) * res * 4;
        for tri in triangles {
            let min_v = tri.uv[0].y.min(tri.uv[1].y).min(tri.uv[2].y);
            let max_v = tri.uv[0].y.max(tri.uv[1].y).max(tri.uv[2].y);
            if v < min_v - inv || v > max_v + inv {
                continue;
            }
            let min_u = tri.uv[0].x.min(tri.uv[1].x).min(tri.uv[2].x);
            let max_u = tri.uv[0].x.max(tri.uv[1].x).max(tri.uv[2].x);
            let x_start = (((min_u * res as f32) - 1.0).floor()).max(0.0) as usize;
            let x_end = (((max_u * res as f32) + 1.0).ceil()).min(res as f32) as usize;
            let a = tri.uv[0];
            let b = tri.uv[1];
            let c = tri.uv[2];
            let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
            if area.abs() < 1e-14 {
                continue;
            }
            for x in x_start..x_end.min(res) {
                let u = (x as f32 + 0.5) * inv;
                let w0 = ((b.x - u) * (c.y - v) - (c.x - u) * (b.y - v)) / area;
                let w1 = ((c.x - u) * (a.y - v) - (a.x - u) * (c.y - v)) / area;
                let w2 = 1.0 - w0 - w1;
                if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                    continue;
                }
                let (w0, w1, w2) = (w0.max(0.0), w1.max(0.0), w2.max(0.0));
                let sum = (w0 + w1 + w2).max(1e-9);
                let (w0, w1, w2) = (w0 / sum, w1 / sum, w2 / sum);
                let color = [
                    tri.color[0][0] * w0 + tri.color[1][0] * w1 + tri.color[2][0] * w2,
                    tri.color[0][1] * w0 + tri.color[1][1] * w1 + tri.color[2][1] * w2,
                    tri.color[0][2] * w0 + tri.color[1][2] * w1 + tri.color[2][2] * w2,
                ];
                let index = row + x * 4;
                for channel in 0..3 {
                    let value = color[channel];
                    out[index + channel] = if value.is_finite() {
                        (value.clamp(0.0, 1.0) * 255.0).round() as u8
                    } else {
                        0
                    };
                }
                out[index + 3] = 255;
            }
        }
    }
    DONE_ROWS.fetch_add(end.saturating_sub(start), Ordering::Relaxed);
    out
}

/// Dilate covered pixels by `padding` pixels and fill the remaining background
/// with the average covered colour, so the PNG is opaque and seams survive
/// mipmapping.
fn pad_and_fill(rgba: &mut [u8], res: usize, padding: usize) {
    let total = res * res;
    if rgba.len() < total * 4 {
        return;
    }
    let mut dist = vec![-1_i32; total];
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut sum = [0.0_f64; 3];
    let mut count = 0usize;
    for index in 0..total {
        if rgba[index * 4 + 3] > 0 {
            dist[index] = 0;
            queue.push_back(index);
            for channel in 0..3 {
                sum[channel] += rgba[index * 4 + channel] as f64;
            }
            count += 1;
        }
    }
    let average = if count > 0 {
        [
            (sum[0] / count as f64).round().clamp(0.0, 255.0) as u8,
            (sum[1] / count as f64).round().clamp(0.0, 255.0) as u8,
            (sum[2] / count as f64).round().clamp(0.0, 255.0) as u8,
        ]
    } else {
        [48, 48, 48]
    };
    if padding > 0 {
        while let Some(index) = queue.pop_front() {
            let distance = dist[index];
            if distance as usize >= padding {
                continue;
            }
            let x = index % res;
            let y = index / res;
            for dy in -1_i32..=1 {
                for dx in -1_i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx < 0 || ny < 0 || nx >= res as i32 || ny >= res as i32 {
                        continue;
                    }
                    let neighbor = ny as usize * res + nx as usize;
                    if dist[neighbor] != -1 {
                        continue;
                    }
                    dist[neighbor] = distance + 1;
                    let pixel = [
                        rgba[index * 4],
                        rgba[index * 4 + 1],
                        rgba[index * 4 + 2],
                        rgba[index * 4 + 3],
                    ];
                    rgba[neighbor * 4..neighbor * 4 + 4].copy_from_slice(&pixel);
                    queue.push_back(neighbor);
                }
            }
        }
    }
    for index in 0..total {
        if dist[index] == -1 {
            rgba[index * 4] = average[0];
            rgba[index * 4 + 1] = average[1];
            rgba[index * 4 + 2] = average[2];
            rgba[index * 4 + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_with_uvs(rows: u32) -> Geometry {
        let mut geo = crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), rows);
        let count = geo.point_count();
        let n = rows + 1;
        let uvs: Vec<Vec3> = (0..count)
            .map(|index| {
                let x = (index as u32) % n;
                let z = (index as u32) / n;
                Vec3::new(x as f32 / rows as f32, z as f32 / rows as f32, 0.0)
            })
            .collect();
        geo.attributes.vectors.insert("uv".to_string(), uvs);
        geo
    }

    #[test]
    fn constant_bake_writes_a_tile_with_padding_and_samples_back() {
        let geo = grid_with_uvs(4);
        let color = Vec3::new(0.8, 0.4, 0.2);
        let out = bake(&geo, 1, color, 0, 2, "uv");
        let baked = out.baked.as_ref().expect("baked texture");
        assert_eq!(baked.resolution, 256);
        assert_eq!(baked.padding, 2);
        assert_eq!(baked.source, "Constant colour");
        assert_eq!(baked.tile_numbers(), vec![1001]);
        assert_eq!(
            baked.key,
            bake(&geo, 1, color, 0, 2, "uv").baked.unwrap().key
        );
        let tile = baked.tile(1001).expect("tile 1001");
        assert_eq!(tile.width, 256);
        assert_eq!(tile.height, 256);
        assert_eq!(tile.rgba.len(), 256 * 256 * 4);
        // The interior of the grid's UV square is the constant colour.
        let inside = tile.pixel(128, 128);
        assert_eq!(inside[0], (0.8f32 * 255.0).round() as u8);
        assert_eq!(inside[1], (0.4f32 * 255.0).round() as u8);
        assert_eq!(inside[2], (0.2f32 * 255.0).round() as u8);
        assert_eq!(inside[3], 255);
        // Every pixel is opaque after the background fill.
        assert!(tile.rgba.chunks_exact(4).all(|pixel| pixel[3] == 255));
        // Sampling at the centre returns the colour.
        assert!((baked.sample(Vec2::new(0.5, 0.5)) - color).length() < 0.02);
        // No UV attribute keeps the geometry and publishes a clear status.
        let mut plain = geo.clone();
        plain.attributes.vectors.remove("uv");
        assert!(bake(&plain, 1, color, 0, 2, "uv").baked.is_none());
        assert!(bake_status().is_some_and(|status| status.text.contains("no UV attribute")));
    }

    #[test]
    fn bake_uses_the_published_scene_material() {
        let geo = grid_with_uvs(3);
        // A VEX Surface material writing a constant green base colour.
        let mut full = crate::nodes::defaults(NodeKind::MatNetwork);
        full.0[2] = crate::nodes::Value::Enum(1);
        full.0[3] = crate::nodes::Value::Text("@Cd = {0.1, 0.9, 0.3};".to_string());
        set_scene_material(Some(full));
        let out = bake(&geo, 0, Vec3::ZERO, 0, 1, "uv");
        set_scene_material(None);
        let baked = out.baked.expect("baked");
        assert_eq!(baked.source, "Scene material");
        let inside = baked.tile(1001).unwrap().pixel(128, 128);
        assert!(inside[0] < 80, "expected a material colour, got {inside:?}");
        assert!(
            inside[1] > 100,
            "expected the material's green base, got {inside:?}"
        );
    }

    #[test]
    fn udim_numbers_and_local_uvs_follow_the_1001_layout() {
        assert_eq!(uv_tile_number(Vec2::new(0.2, 0.3)), 1001);
        assert_eq!(uv_tile_number(Vec2::new(1.2, 0.3)), 1002);
        assert_eq!(uv_tile_number(Vec2::new(0.2, 1.3)), 1011);
        assert_eq!(uv_tile_number(Vec2::new(9.5, 9.5)), 1010 + 90);
        assert_eq!(tile_origin(1001), (0, 0));
        assert_eq!(tile_origin(1002), (1, 0));
        assert_eq!(tile_origin(1011), (0, 1));
        let local = tile_local_uv(Vec2::new(1.25, 0.75), 1002);
        assert!((local.x - 0.25).abs() < 1e-6);
        assert!((local.y - 0.75).abs() < 1e-6);
    }

    #[test]
    fn normal_bake_writes_a_tangent_space_normal_map() {
        let mut geo = grid_with_uvs(4);
        for normal in &mut geo.normals {
            *normal = Vec3::new(0.4, 1.0, 0.0).normalize();
        }
        let out = bake_with_map(&geo, 1, Vec3::ONE, 0, 2, "uv", 1, 16, 1.0, 1.0);
        let baked = out.baked.expect("baked normal map");
        assert!(baked.source.contains("Normal"), "{}", baked.source);
        let pixel = baked.tile(1001).unwrap().pixel(128, 128);
        assert_eq!(pixel[3], 255);
        assert!(pixel[2] > 180, "tangent-space Z is mostly blue: {pixel:?}");
        assert!(
            (pixel[0] as i32 - 128).abs() > 10,
            "tilted normals give tangent-space X detail: {pixel:?}"
        );
    }

    fn corner_geometry() -> Geometry {
        let mut geo = Geometry::new();
        let floor = [
            geo.add_point(Vec3::new(-1.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0),
            geo.add_point(Vec3::new(-1.0, 0.0, 1.0), Vec3::Y, Vec3::ONE, 1.0),
            geo.add_point(Vec3::new(1.0, 0.0, 1.0), Vec3::Y, Vec3::ONE, 1.0),
            geo.add_point(Vec3::new(1.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0),
        ];
        let wall = [
            geo.add_point(Vec3::new(-1.0, 0.0, 0.0), Vec3::Z, Vec3::ONE, 1.0),
            geo.add_point(Vec3::new(1.0, 0.0, 0.0), Vec3::Z, Vec3::ONE, 1.0),
            geo.add_point(Vec3::new(1.0, 1.0, 0.0), Vec3::Z, Vec3::ONE, 1.0),
            geo.add_point(Vec3::new(-1.0, 1.0, 0.0), Vec3::Z, Vec3::ONE, 1.0),
        ];
        geo.add_polygon(&floor);
        geo.add_polygon(&wall);
        let uvs = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        geo.attributes.vectors.insert("uv".to_string(), uvs);
        geo.compute_normals();
        geo
    }

    #[test]
    fn ambient_occlusion_bake_is_white_on_a_plane_and_darker_in_a_corner() {
        let flat = grid_with_uvs(4);
        let flat_baked = bake_with_map(&flat, 1, Vec3::ONE, 0, 2, "uv", 2, 24, 2.0, 1.0);
        let flat_texture = flat_baked.baked.expect("plane AO");
        assert!(flat_texture.source.contains("Ambient Occlusion"));
        let open = flat_texture.tile(1001).unwrap().pixel(128, 128);
        assert_eq!(open[0], open[1]);
        assert_eq!(open[1], open[2]);
        assert!(open[0] > 245, "an open plane is unoccluded: {open:?}");

        let corner = corner_geometry();
        let corner_baked = bake_with_map(&corner, 1, Vec3::ONE, 0, 2, "uv", 2, 32, 2.0, 1.0);
        let texture = corner_baked.baked.expect("corner AO");
        let tile = texture.tile(1001).unwrap();
        let mut minimum = 255_u8;
        let mut maximum = 0_u8;
        for y in 0..tile.height {
            for x in 0..tile.width {
                let pixel = tile.pixel(x, y);
                assert_eq!(pixel[0], pixel[1]);
                assert_eq!(pixel[1], pixel[2]);
                minimum = minimum.min(pixel[0]);
                maximum = maximum.max(pixel[0]);
            }
        }
        assert!(minimum < 245, "the corner must darken AO, min {minimum}");
        assert!(maximum > 200, "open directions stay bright, max {maximum}");
    }

    #[test]
    fn curvature_bake_is_mid_grey_on_flat_and_bright_on_convex_surfaces() {
        let flat = grid_with_uvs(4);
        let flat_baked = bake_with_map(&flat, 1, Vec3::ONE, 0, 2, "uv", 3, 16, 1.0, 1.0);
        let flat_texture = flat_baked.baked.expect("flat curvature");
        assert!(flat_texture.source.contains("Curvature"));
        let flat_pixel = flat_texture.tile(1001).unwrap().pixel(128, 128);
        assert_eq!(flat_pixel[0], flat_pixel[1]);
        assert_eq!(flat_pixel[1], flat_pixel[2]);
        assert!(
            (100..=156).contains(&flat_pixel[0]),
            "flat faces are mid grey: {flat_pixel:?}"
        );

        let mut dome = grid_with_uvs(8);
        for point in &mut dome.positions {
            point.y = 1.0 - (point.x * point.x + point.z * point.z);
        }
        dome.compute_normals();
        let dome_baked = bake_with_map(&dome, 1, Vec3::ONE, 0, 2, "uv", 3, 16, 1.0, 1.0);
        let texture = dome_baked.baked.expect("dome curvature");
        let tile = texture.tile(1001).unwrap();
        let mut maximum = 0_u8;
        for y in 0..tile.height {
            for x in 0..tile.width {
                let pixel = tile.pixel(x, y);
                assert_eq!(pixel[0], pixel[1]);
                assert_eq!(pixel[1], pixel[2]);
                maximum = maximum.max(pixel[0]);
            }
        }
        assert!(maximum > 160, "convex curvature is bright, max {maximum}");
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn normal_ao_and_curvature_maps_export_pngs() {
        let geo = grid_with_uvs(4);
        let dir = std::env::temp_dir().join(format!("stream-bake-maps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let maps = [
            (0usize, "Constant colour"),
            (1, "Normal"),
            (2, "Ambient Occlusion"),
            (3, "Curvature"),
        ];
        let mut signatures: Vec<Vec<u8>> = Vec::new();
        for (map, label) in maps {
            let out = bake_with_map(
                &geo,
                1,
                Vec3::new(0.8, 0.4, 0.2),
                0,
                2,
                "uv",
                map,
                8,
                2.0,
                1.0,
            );
            let baked = out.baked.clone().expect("baked map");
            assert!(baked.source.contains(label), "map {map}: {}", baked.source);
            let model = dir.join(format!("model_{map}.glb"));
            let names = write_baked_pngs(&out, &model).unwrap().expect("baked pngs");
            assert_eq!(names.len(), 1);
            let bytes = std::fs::read(dir.join(&names[0].1)).unwrap();
            assert!(
                bytes.starts_with(&[137, 80, 78, 71, 13, 10, 26, 10]),
                "map {map} is not a PNG"
            );
            assert_eq!(baked.tile(1001).unwrap().png_bytes(), bytes);
            signatures.push(bytes);
        }
        assert_ne!(signatures[0], signatures[1], "base and normal maps differ");
        assert_ne!(signatures[0], signatures[2], "base and AO maps differ");
        assert_ne!(
            signatures[0], signatures[3],
            "base and curvature maps differ"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
