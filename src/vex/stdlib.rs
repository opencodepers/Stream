//! The VEX standard library: maths, noise, strings, channels and geometry.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use glam::{Vec2, Vec3, Vec4};
use noise::{NoiseFn, Perlin};

use super::eval::Interp;
use super::{Type, Value, VexError};
use crate::attributes::Attributes;
use crate::geometry::Geometry;

thread_local! {
    static PERLIN: Perlin = Perlin::new(1337);
    static TEXTURE_CACHE: RefCell<HashMap<String, Result<crate::render::Texture, String>>> =
        RefCell::new(HashMap::new());
    static TEXTURE_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn cached_texture(reference: &str) -> crate::render::Texture {
    let loaded = TEXTURE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if !cache.contains_key(reference) {
            let result = crate::render::Texture::load_reference(reference);
            cache.insert(reference.to_string(), result);
        }
        cache
            .get(reference)
            .cloned()
            .unwrap_or_else(|| Err(format!("Texture '{reference}': cache entry missing")))
    });
    match loaded {
        Ok(texture) => texture,
        Err(message) => {
            TEXTURE_ERROR.with(|slot| *slot.borrow_mut() = Some(message));
            crate::render::Texture::placeholder()
        }
    }
}

/// Take the latest missing or bad texture error recorded by VEX texture calls.
pub fn take_texture_error() -> Option<String> {
    TEXTURE_ERROR.with(|slot| slot.borrow_mut().take())
}

fn clear_texture_error() {
    TEXTURE_ERROR.with(|slot| *slot.borrow_mut() = None);
}

fn noise3(point: Vec3) -> f64 {
    PERLIN.with(|noise| {
        let value = noise.get([point.x as f64, point.y as f64, point.z as f64]);
        (value + 1.0) * 0.5
    })
}

/// Pick the VDB grid `name` from a geometry, or the first grid when the name
/// is empty.
fn vdb_grid_for<'a>(
    grids: &'a [crate::vdb::VdbGrid],
    name: &str,
) -> Option<&'a crate::vdb::VdbGrid> {
    let wanted = name.trim();
    if wanted.is_empty() {
        return grids.first();
    }
    grids
        .iter()
        .find(|grid| grid.name.eq_ignore_ascii_case(wanted))
}

impl<'a> Interp<'a> {
    pub(super) fn builtin(&mut self, name: &str, args: Vec<Value>) -> Result<Value, VexError> {
        if let Some(result) = self.pointcloud_builtin(name, &args) {
            return result;
        }
        match name {
            "float" => {
                let value = args.first().cloned().unwrap_or(Value::Float(0.0));
                value.coerce(&Type::Float).map_err(|m| self.rt(m))
            }
            "int" => {
                let value = args.first().cloned().unwrap_or(Value::Int(0));
                value.coerce(&Type::Int).map_err(|m| self.rt(m))
            }
            "string" => {
                let value = args.first().cloned().unwrap_or(Value::Str(String::new()));
                Ok(Value::Str(display_value(&value)))
            }
            "vector" | "vector3" => match args.len() {
                0 => Ok(Value::Vec3(Vec3::ZERO)),
                1 => Ok(Value::Vec3(self.vec3(&args[0])?)),
                3 => Ok(Value::Vec3(Vec3::new(
                    self.num(&args[0])? as f32,
                    self.num(&args[1])? as f32,
                    self.num(&args[2])? as f32,
                ))),
                _ => Err(self.rt("vector() takes 0, 1 or 3 arguments")),
            },
            "vector2" => match args.len() {
                0 => Ok(Value::Vec2(Vec2::ZERO)),
                1 => Ok(Value::Vec2(self.vec2(&args[0])?)),
                2 => Ok(Value::Vec2(Vec2::new(
                    self.num(&args[0])? as f32,
                    self.num(&args[1])? as f32,
                ))),
                _ => Err(self.rt("vector2() takes 0, 1 or 2 arguments")),
            },
            "vector4" => match args.len() {
                0 => Ok(Value::Vec4(Vec4::ZERO)),
                1 => Ok(Value::Vec4(self.vec4(&args[0])?)),
                4 => Ok(Value::Vec4(Vec4::new(
                    self.num(&args[0])? as f32,
                    self.num(&args[1])? as f32,
                    self.num(&args[2])? as f32,
                    self.num(&args[3])? as f32,
                ))),
                _ => Err(self.rt("vector4() takes 0, 1 or 4 arguments")),
            },
            "matrix3" => {
                if args.is_empty() {
                    return Ok(Value::Mat3([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]));
                }
                if args.len() == 9 {
                    let mut matrix = [0.0; 9];
                    for (slot, value) in matrix.iter_mut().zip(&args) {
                        *slot = self.num(value)?;
                    }
                    return Ok(Value::Mat3(matrix));
                }
                Err(self.rt("matrix3() takes 0 or 9 arguments"))
            }
            "matrix2" => {
                if args.is_empty() {
                    return Ok(Value::Mat2([1.0, 0.0, 0.0, 1.0]));
                }
                if args.len() == 4 {
                    let mut matrix = [0.0; 4];
                    for (slot, value) in matrix.iter_mut().zip(&args) {
                        *slot = self.num(value)?;
                    }
                    return Ok(Value::Mat2(matrix));
                }
                Err(self.rt("matrix2() takes 0 or 4 arguments"))
            }
            "length" => {
                let value = args
                    .first()
                    .ok_or_else(|| self.rt("length needs a value"))?;
                Ok(Value::Float(match value {
                    Value::Vec2(v) => v.length() as f64,
                    Value::Vec3(v) => v.length() as f64,
                    Value::Vec4(v) => v.length() as f64,
                    other => self.num(other)?.abs(),
                }))
            }
            "distance" => {
                let a = self.arg(&args, 0, "distance needs two values")?;
                let b = self.arg(&args, 1, "distance needs two values")?;
                Ok(Value::Float((self.vec3(a)? - self.vec3(b)?).length() as f64))
            }
            "normalize" => {
                let value = self.vec3(self.arg(&args, 0, "normalize needs a vector")?)?;
                let length = value.length();
                Ok(Value::Vec3(if length > 0.0 {
                    value / length
                } else {
                    Vec3::ZERO
                }))
            }
            "dot" => {
                let a = self.vec3(self.arg(&args, 0, "dot needs two vectors")?)?;
                let b = self.vec3(self.arg(&args, 1, "dot needs two vectors")?)?;
                Ok(Value::Float(a.dot(b) as f64))
            }
            "cross" => {
                let a = self.vec3(self.arg(&args, 0, "cross needs two vectors")?)?;
                let b = self.vec3(self.arg(&args, 1, "cross needs two vectors")?)?;
                Ok(Value::Vec3(a.cross(b)))
            }
            "lerp" => {
                let a = self.arg(&args, 0, "lerp needs three values")?;
                let b = self.arg(&args, 1, "lerp needs three values")?;
                let t = self.num(self.arg(&args, 2, "lerp needs three values")?)?;
                Ok(
                    if matches!(a, Value::Vec3(_) | Value::Array(_))
                        || matches!(b, Value::Vec3(_) | Value::Array(_))
                    {
                        let a = self.vec3(a)?;
                        let b = self.vec3(b)?;
                        Value::Vec3(a + (b - a) * t as f32)
                    } else {
                        Value::Float(self.num(a)? + (self.num(b)? - self.num(a)?) * t)
                    },
                )
            }
            "fit" => {
                let value = self.num(self.arg(&args, 0, "fit needs five values")?)?;
                let old_min = self.num(self.arg(&args, 1, "fit needs five values")?)?;
                let old_max = self.num(self.arg(&args, 2, "fit needs five values")?)?;
                let new_min = self.num(self.arg(&args, 3, "fit needs five values")?)?;
                let new_max = self.num(self.arg(&args, 4, "fit needs five values")?)?;
                let t = if old_max == old_min {
                    0.0
                } else {
                    (value - old_min) / (old_max - old_min)
                };
                Ok(Value::Float(new_min + (new_max - new_min) * t))
            }
            "fit01" => {
                let value = self.num(self.arg(&args, 0, "fit01 needs three values")?)?;
                let new_min = self.num(self.arg(&args, 1, "fit01 needs three values")?)?;
                let new_max = self.num(self.arg(&args, 2, "fit01 needs three values")?)?;
                Ok(Value::Float(new_min + (new_max - new_min) * value))
            }
            "clamp" => {
                let value = self.arg(&args, 0, "clamp needs three values")?.clone();
                let low = self.num(self.arg(&args, 1, "clamp needs three values")?)?;
                let high = self.num(self.arg(&args, 2, "clamp needs three values")?)?;
                Ok(map_value(&value, |v| v.clamp(low, high)))
            }
            "abs" => {
                let value = self.arg(&args, 0, "abs needs a value")?;
                if let Value::Int(value) = value {
                    Ok(Value::Int(value.abs()))
                } else {
                    Ok(map_value(value, f64::abs))
                }
            }
            "floor" => Ok(map_value(
                self.arg(&args, 0, "floor needs a value")?,
                f64::floor,
            )),
            "ceil" => Ok(map_value(
                self.arg(&args, 0, "ceil needs a value")?,
                f64::ceil,
            )),
            "round" => Ok(map_value(
                self.arg(&args, 0, "round needs a value")?,
                f64::round,
            )),
            "frac" => Ok(map_value(self.arg(&args, 0, "frac needs a value")?, |v| {
                v - v.floor()
            })),
            "sqrt" => Ok(map_value(
                self.arg(&args, 0, "sqrt needs a value")?,
                f64::sqrt,
            )),
            "sin" => Ok(map_value(
                self.arg(&args, 0, "sin needs a value")?,
                f64::sin,
            )),
            "cos" => Ok(map_value(
                self.arg(&args, 0, "cos needs a value")?,
                f64::cos,
            )),
            "tan" => Ok(map_value(
                self.arg(&args, 0, "tan needs a value")?,
                f64::tan,
            )),
            "asin" => Ok(map_value(
                self.arg(&args, 0, "asin needs a value")?,
                f64::asin,
            )),
            "acos" => Ok(map_value(
                self.arg(&args, 0, "acos needs a value")?,
                f64::acos,
            )),
            "atan" => Ok(map_value(
                self.arg(&args, 0, "atan needs a value")?,
                f64::atan,
            )),
            "atan2" => {
                let y = self.num(self.arg(&args, 0, "atan2 needs two values")?)?;
                let x = self.num(self.arg(&args, 1, "atan2 needs two values")?)?;
                Ok(Value::Float(y.atan2(x)))
            }
            "pow" => {
                let base = self.arg(&args, 0, "pow needs two values")?;
                let exponent = self.num(self.arg(&args, 1, "pow needs two values")?)?;
                Ok(map_value(base, |v| v.powf(exponent)))
            }
            "min" => self.min_max(&args, true),
            "max" => self.min_max(&args, false),
            "exp" => Ok(map_value(
                self.arg(&args, 0, "exp needs a value")?,
                f64::exp,
            )),
            "log" => Ok(map_value(self.arg(&args, 0, "log needs a value")?, f64::ln)),
            "radians" => Ok(map_value(
                self.arg(&args, 0, "radians needs a value")?,
                f64::to_radians,
            )),
            "degrees" => Ok(map_value(
                self.arg(&args, 0, "degrees needs a value")?,
                f64::to_degrees,
            )),
            "noise" => {
                if args.len() < 3 {
                    let point = self.vec3(self.arg(&args, 0, "noise needs a vector")?)?;
                    Ok(Value::Float(noise3(point)))
                } else {
                    let point = Vec3::new(
                        self.num(&args[0])? as f32,
                        self.num(&args[1])? as f32,
                        self.num(&args[2])? as f32,
                    );
                    Ok(Value::Float(noise3(point)))
                }
            }
            "curlnoise" => {
                let point = self.vec3(self.arg(&args, 0, "curlnoise needs a vector")?)?;
                Ok(Value::Vec3(curl_noise(point)))
            }
            "rand" => {
                if let Some(seed) = args.first() {
                    Ok(Value::Float(seed_random(seed)))
                } else {
                    Ok(Value::Float(self.random()))
                }
            }
            "ch" | "chf" => {
                let name = self.str(&args, 0)?;
                Ok(Value::Float(self.channel(name).unwrap_or(0.0)))
            }
            "chi" => {
                let name = self.str(&args, 0)?;
                Ok(Value::Int(self.channel(name).unwrap_or(0.0) as i64))
            }
            "chv" => {
                let name = self.str(&args, 0)?;
                let value = self.channel(name).unwrap_or(0.0) as f32;
                Ok(Value::Vec3(Vec3::splat(value)))
            }
            "chiramp" => {
                let name = self.str(&args, 0)?.to_string();
                let position =
                    self.num(self.arg(&args, 1, "chiramp needs a name and a position")?)?;
                let end_name = format!("{name}_end");
                let start = self.channel(&name).unwrap_or(0.0);
                let end = self.channel(&end_name).unwrap_or(start);
                let position = position.clamp(0.0, 1.0);
                Ok(Value::Float(start + (end - start) * position))
            }
            "chramp" => {
                let position = self.num(self.arg(&args, 0, "chramp needs a position")?)?;
                if self.context.ramp.is_empty() {
                    return Err(self.rt("chramp needs a Ramp parameter on this node"));
                }
                Ok(Value::Float(
                    super::sample_ramp(&self.context.ramp, position as f32) as f64,
                ))
            }
            "sprintf" => self.sprintf(&args),
            "strlen" => Ok(Value::Int(self.str(&args, 0)?.chars().count() as i64)),
            "find" => {
                let haystack = self.str(&args, 0)?;
                let needle = self.str(&args, 1)?;
                let start = match args.get(2) {
                    Some(value) => self.num(value)?.max(0.0) as usize,
                    None => 0,
                };
                let from_byte = haystack
                    .char_indices()
                    .nth(start)
                    .map(|(index, _)| index)
                    .unwrap_or(haystack.len());
                match haystack[from_byte..].find(needle) {
                    Some(index) => Ok(Value::Int(
                        haystack[..from_byte + index].chars().count() as i64
                    )),
                    None => Ok(Value::Int(-1)),
                }
            }
            "substr" => {
                let text = self.str(&args, 0)?;
                let start =
                    self.num(self.arg(&args, 1, "substr needs a string and start")?)? as usize;
                let length = match args.get(2) {
                    Some(value) => Some(self.num(value)?.max(0.0) as usize),
                    None => None,
                };
                let result: String = text
                    .chars()
                    .skip(start)
                    .take(length.unwrap_or(usize::MAX))
                    .collect();
                Ok(Value::Str(result))
            }
            "split" => {
                let text = self.str(&args, 0)?;
                let separator = self.str(&args, 1)?;
                let parts: Vec<Value> = if separator.is_empty() {
                    text.chars().map(|c| Value::Str(c.to_string())).collect()
                } else {
                    text.split(separator)
                        .map(|part| Value::Str(part.to_string()))
                        .collect()
                };
                Ok(Value::Array(parts))
            }
            "join" => {
                let values = self.arg(&args, 0, "join needs an array and a separator")?;
                let values = values.as_array().map_err(|m| self.rt(m))?;
                let separator = self.str(&args, 1)?;
                Ok(Value::Str(
                    values
                        .iter()
                        .map(display_value)
                        .collect::<Vec<_>>()
                        .join(separator),
                ))
            }
            "tostring" => Ok(Value::Str(display_value(self.arg(
                &args,
                0,
                "tostring needs a value",
            )?))),
            "atof" => Ok(Value::Float(
                self.str(&args, 0)?.trim().parse::<f64>().unwrap_or(0.0),
            )),
            "atoi" => Ok(Value::Int(
                self.str(&args, 0)?.trim().parse::<i64>().unwrap_or(0),
            )),
            "len" => {
                let value = self.arg(&args, 0, "len needs an array or a string")?;
                Ok(Value::Int(match value {
                    Value::Array(items) => items.len() as i64,
                    Value::Str(text) => text.chars().count() as i64,
                    Value::Dict(entries) => entries.len() as i64,
                    other => {
                        return Err(self.rt(format!(
                            "len needs an array or a string, found {}",
                            other.type_name()
                        )));
                    }
                }))
            }
            "append" => {
                let mut items = self
                    .arg(&args, 0, "append needs an array and a value")?
                    .as_array()
                    .map_err(|message| self.rt(message))?
                    .to_vec();
                items.push(
                    self.arg(&args, 1, "append needs an array and a value")?
                        .clone(),
                );
                Ok(Value::Array(items))
            }
            "neighbours" | "neighbors" => self.neighbours(&args),
            "primuv" => self.primuv(&args),
            "addpoint" => self.add_point(&args),
            "addprim" => self.add_prim(&args),
            "point" => self.read_geometry_point(&args),
            "prim" => self.read_geometry_prim(&args),
            "vertex" => self.read_geometry_vertex(&args),
            "primpoints" => self.prim_points_fn(&args),
            "primverts" => self.prim_verts_fn(&args),
            "npoints" => {
                let input = self.input_index(&args)?;
                let _ = input;
                Ok(Value::Int(self.input.positions.len() as i64))
            }
            "nprims" => {
                let input = self.input_index(&args)?;
                let _ = input;
                Ok(Value::Int(self.input.logical_prim_count() as i64))
            }
            "nearpoint" => {
                self.input_index(&args)?;
                let target = self.vec3(self.arg(&args, 1, "nearpoint needs a position")?)?;
                let mut best: Option<(f32, usize)> = None;
                for (index, position) in self.input.positions.iter().enumerate() {
                    let distance = (*position - target).length_squared();
                    if best.is_none_or(|(closest, _)| distance < closest) {
                        best = Some((distance, index));
                    }
                }
                Ok(Value::Int(best.map_or(-1, |(_, index)| index as i64)))
            }
            "volumesample" => {
                let name = self.str(&args, 0)?.to_string();
                let position = self.vec3(self.arg(&args, 1, "volumesample needs a position")?)?;
                let volume = self
                    .input
                    .volumes
                    .iter()
                    .find(|volume| {
                        volume.name == name || (name.trim().is_empty() && volume.name.is_empty())
                    })
                    .or_else(|| {
                        if name.trim().is_empty() {
                            self.input.volumes.first()
                        } else {
                            None
                        }
                    });
                if let Some(volume) = volume {
                    return Ok(Value::Float(volume.sample(position) as f64));
                }
                // Sparse VDB grids carry their own trilinear sampler.
                if let Some(grid) = vdb_grid_for(&self.input.vdbs, &name) {
                    return Ok(Value::Float(grid.sample_world(position) as f64));
                }
                Ok(Value::Float(0.0))
            }
            "volumegradient" => {
                let name = self.str(&args, 0)?.to_string();
                let position =
                    self.vec3(self.arg(&args, 1, "volumegradient needs a position")?)?;
                if let Some(grid) = vdb_grid_for(&self.input.vdbs, &name) {
                    return Ok(Value::Vec3(grid.gradient_world(position)));
                }
                let volume = self
                    .input
                    .volumes
                    .iter()
                    .find(|volume| {
                        volume.name == name || (name.trim().is_empty() && volume.name.is_empty())
                    })
                    .or_else(|| {
                        if name.trim().is_empty() {
                            self.input.volumes.first()
                        } else {
                            None
                        }
                    });
                let Some(volume) = volume else {
                    return Ok(Value::Vec3(Vec3::ZERO));
                };
                let h = volume.voxel_size * 0.5;
                if h.min_element() <= 1e-9 {
                    return Ok(Value::Vec3(Vec3::ZERO));
                }
                let dx = (volume.sample(position + Vec3::X * h.x)
                    - volume.sample(position - Vec3::X * h.x))
                    / (2.0 * h.x);
                let dy = (volume.sample(position + Vec3::Y * h.y)
                    - volume.sample(position - Vec3::Y * h.y))
                    / (2.0 * h.y);
                let dz = (volume.sample(position + Vec3::Z * h.z)
                    - volume.sample(position - Vec3::Z * h.z))
                    / (2.0 * h.z);
                Ok(Value::Vec3(Vec3::new(dx, dy, dz)))
            }
            "texture" => {
                let path = self.str(&args, 0)?.to_string();
                let uv = self.vec2(self.arg(&args, 1, "texture needs a uv vector")?)?;
                clear_texture_error();
                let texture = cached_texture(&path);
                Ok(Value::Vec3(texture.sample(uv)))
            }
            "texture_wrap" => {
                let path = self.str(&args, 0)?.to_string();
                let uv = self.vec2(self.arg(&args, 1, "texture_wrap needs a uv vector")?)?;
                let wrap = self.num(self.arg(&args, 2, "texture_wrap needs a wrap mode")?)? as i32;
                let tiling_u = self.num(self.arg(&args, 3, "texture_wrap needs tiling u")?)? as f32;
                let tiling_v = self.num(self.arg(&args, 4, "texture_wrap needs tiling v")?)? as f32;
                let offset_u = self.num(self.arg(&args, 5, "texture_wrap needs offset u")?)? as f32;
                let offset_v = self.num(self.arg(&args, 6, "texture_wrap needs offset v")?)? as f32;
                clear_texture_error();
                let texture = cached_texture(&path);
                Ok(Value::Vec3(texture.sample_wrapped(
                    uv,
                    Vec2::new(tiling_u, tiling_v),
                    Vec2::new(offset_u, offset_v),
                    crate::texture::WrapMode::from_u8(wrap.clamp(0, 2) as u8),
                )))
            }
            "texture_normal" => {
                let path = self.str(&args, 0)?.to_string();
                let uv = self.vec2(self.arg(&args, 1, "texture_normal needs a uv vector")?)?;
                let wrap =
                    self.num(self.arg(&args, 2, "texture_normal needs a wrap mode")?)? as i32;
                let tiling_u =
                    self.num(self.arg(&args, 3, "texture_normal needs tiling u")?)? as f32;
                let tiling_v =
                    self.num(self.arg(&args, 4, "texture_normal needs tiling v")?)? as f32;
                let offset_u =
                    self.num(self.arg(&args, 5, "texture_normal needs offset u")?)? as f32;
                let offset_v =
                    self.num(self.arg(&args, 6, "texture_normal needs offset v")?)? as f32;
                let strength =
                    self.num(self.arg(&args, 7, "texture_normal needs strength")?)? as f32;
                clear_texture_error();
                let texture = cached_texture(&path);
                let tangent_space = texture.sample_wrapped(
                    uv,
                    Vec2::new(tiling_u, tiling_v),
                    Vec2::new(offset_u, offset_v),
                    crate::texture::WrapMode::from_u8(wrap.clamp(0, 2) as u8),
                ) * 2.0
                    - Vec3::ONE;
                let normal = self
                    .input
                    .normals
                    .get(self.elem)
                    .copied()
                    .filter(|value| value.length_squared() > 1e-8)
                    .unwrap_or(Vec3::Y)
                    .normalize_or(Vec3::Y);
                let tangent = self
                    .input
                    .attributes
                    .vectors
                    .get("tangent")
                    .and_then(|column| column.get(self.elem))
                    .copied()
                    .filter(|value| value.length_squared() > 1e-8)
                    .unwrap_or_else(|| {
                        if normal.x.abs() < 0.9 {
                            normal.cross(Vec3::X)
                        } else {
                            normal.cross(Vec3::Z)
                        }
                        .normalize_or(Vec3::X)
                    });
                let bitangent = self
                    .input
                    .attributes
                    .vectors
                    .get("bitangent")
                    .and_then(|column| column.get(self.elem))
                    .copied()
                    .filter(|value| value.length_squared() > 1e-8)
                    .unwrap_or_else(|| normal.cross(tangent).normalize_or(Vec3::Z));
                let decoded = Vec3::new(
                    tangent_space.x * strength,
                    tangent_space.y * strength,
                    tangent_space.z.max(0.001),
                );
                let world = (tangent * decoded.x + bitangent * decoded.y + normal * decoded.z)
                    .normalize_or(normal);
                Ok(Value::Vec3(world))
            }
            "light_color" | "lightcolor" => {
                let channel = |index: usize| -> Result<f64, VexError> {
                    match args.get(index) {
                        Some(value) => self.num(value),
                        None => Ok(1.0),
                    }
                };
                Ok(Value::Vec3(Vec3::new(
                    channel(0)? as f32,
                    channel(1)? as f32,
                    channel(2)? as f32,
                )))
            }
            "light_intensity" | "lightintensity" => {
                let value = match args.first() {
                    Some(value) => self.num(value)?,
                    None => 1.0,
                };
                Ok(Value::Float(value))
            }
            "light_position" | "lightposition" => {
                let channel = |index: usize| -> Result<f64, VexError> {
                    match args.get(index) {
                        Some(value) => self.num(value),
                        None => Ok(0.0),
                    }
                };
                Ok(Value::Vec3(Vec3::new(
                    channel(0)? as f32,
                    channel(1)? as f32,
                    channel(2)? as f32,
                )))
            }
            "light_direction" | "lightdirection" => {
                let channel = |index: usize, default: f64| -> Result<f64, VexError> {
                    match args.get(index) {
                        Some(value) => self.num(value),
                        None => Ok(default),
                    }
                };
                let direction = Vec3::new(
                    channel(0, 0.0)? as f32,
                    channel(1, -1.0)? as f32,
                    channel(2, 0.0)? as f32,
                );
                let direction = if direction.length_squared() < 1e-12 {
                    Vec3::NEG_Y
                } else {
                    direction.normalize()
                };
                Ok(Value::Vec3(direction))
            }
            "light_shadow" | "lightshadow" => {
                let origin = self.vec3(self.arg(&args, 0, "light_shadow needs a position")?)?;
                let raw = self.vec3(self.arg(&args, 1, "light_shadow needs a direction")?)?;
                if !origin.is_finite() || !raw.is_finite() || raw.length_squared() < 1e-12 {
                    return Ok(Value::Float(1.0));
                }
                let direction = raw.normalize();
                let blocked =
                    intersect_mesh(self.input, origin + direction * 0.001, direction).is_some();
                Ok(Value::Float(if blocked { 0.0 } else { 1.0 }))
            }
            "lambert" => {
                let normal = self.vec3(self.arg(&args, 0, "lambert needs a normal")?)?;
                let light = self.vec3(self.arg(&args, 1, "lambert needs a light direction")?)?;
                let value = normal
                    .normalize_or(Vec3::Y)
                    .dot(light.normalize_or(Vec3::ZERO))
                    .clamp(0.0, 1.0);
                Ok(Value::Float(value as f64))
            }
            "specular" => {
                let normal = self.vec3(self.arg(&args, 0, "specular needs a normal")?)?;
                let light = self.vec3(self.arg(&args, 1, "specular needs a light direction")?)?;
                let view = self.vec3(self.arg(&args, 2, "specular needs a view direction")?)?;
                let roughness = match args.get(3) {
                    Some(value) => self.num(value)? as f32,
                    None => 0.25,
                };
                let half = (light.normalize_or(Vec3::ZERO) + view.normalize_or(Vec3::ZERO))
                    .normalize_or(Vec3::Y);
                let cosine = normal.normalize_or(Vec3::Y).dot(half).clamp(0.0, 1.0);
                let power = (1.0 / roughness.clamp(0.01, 1.0)).min(256.0);
                Ok(Value::Float(cosine.powf(power) as f64))
            }
            "fresnel" => {
                let normal = self.vec3(self.arg(&args, 0, "fresnel needs a normal")?)?;
                let view = self.vec3(self.arg(&args, 1, "fresnel needs a view direction")?)?;
                let ior = match args.get(2) {
                    Some(value) => self.num(value)? as f32,
                    None => 1.5,
                };
                let f0 = ((ior - 1.0) / (ior + 1.0)).powi(2);
                let cosine = normal
                    .normalize_or(Vec3::Y)
                    .dot(view.normalize_or(Vec3::ZERO))
                    .abs()
                    .clamp(0.0, 1.0);
                let value = f0 + (1.0 - f0) * (1.0 - cosine).powi(5);
                Ok(Value::Float(value.clamp(0.0, 1.0) as f64))
            }
            "bump" => {
                let normal = self.vec3(self.arg(&args, 0, "bump needs a normal")?)?;
                let height = match args.get(1) {
                    Some(value) => self.num(value)? as f32,
                    None => 0.0,
                };
                let scale = match args.get(2) {
                    Some(value) => self.num(value)? as f32,
                    None => 1.0,
                };
                let n = normal.normalize_or(Vec3::Y);
                let slope = ((height * 9.0).sin() * 0.5 + (height * 17.0).cos() * 0.35) * scale;
                let helper = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
                let tangent = n.cross(helper).normalize_or(Vec3::X);
                Ok(Value::Vec3((n + tangent * slope).normalize_or(n)))
            }
            "displace_surface" | "displaceonsurface" => {
                let position =
                    self.vec3(self.arg(&args, 0, "displace_surface needs a position")?)?;
                let normal = self.vec3(self.arg(&args, 1, "displace_surface needs a normal")?)?;
                let amount = match args.get(2) {
                    Some(value) => self.num(value)? as f32,
                    None => 0.0,
                };
                Ok(Value::Vec3(
                    position + normal.normalize_or(Vec3::Y) * amount,
                ))
            }
            "illum_loop" | "illumloop" => {
                let base = self.vec3(self.arg(&args, 0, "illum_loop needs a base colour")?)?;
                let normal = self.vec3(self.arg(&args, 1, "illum_loop needs a normal")?)?;
                let light = self.vec3(self.arg(&args, 2, "illum_loop needs a light colour")?)?;
                let direction =
                    self.vec3(self.arg(&args, 3, "illum_loop needs a light direction")?)?;
                let intensity = match args.get(4) {
                    Some(value) => self.num(value)? as f32,
                    None => 1.0,
                };
                let lit = normal
                    .normalize_or(Vec3::Y)
                    .dot(direction.normalize_or(Vec3::ZERO))
                    .clamp(0.0, 1.0);
                let light_term = Vec3::splat(0.08) + light * intensity * lit;
                Ok(Value::Vec3(base * light_term))
            }
            "setpointattrib" => self.set_point_attrib(&args),
            "setprimattrib" => self.set_prim_attrib(&args),
            "setvertexattrib" => self.set_vertex_attrib(&args),
            "setdetailattrib" => self.set_detail_attrib(&args),
            _ => Err(self.rt(format!("unknown function {name}"))),
        }
    }

    fn arg<'b>(
        &self,
        args: &'b [Value],
        index: usize,
        message: &str,
    ) -> Result<&'b Value, VexError> {
        args.get(index).ok_or_else(|| self.rt(message))
    }

    fn num(&self, value: &Value) -> Result<f64, VexError> {
        value.as_f64().map_err(|m| self.rt(m))
    }

    fn vec2(&self, value: &Value) -> Result<Vec2, VexError> {
        value.as_vec2().map_err(|m| self.rt(m))
    }

    pub(super) fn vec3(&self, value: &Value) -> Result<Vec3, VexError> {
        value.as_vec3().map_err(|m| self.rt(m))
    }

    fn vec4(&self, value: &Value) -> Result<Vec4, VexError> {
        value.as_vec4().map_err(|m| self.rt(m))
    }

    fn str<'b>(&self, args: &'b [Value], index: usize) -> Result<&'b str, VexError> {
        args.get(index)
            .ok_or_else(|| self.rt("missing string argument"))?
            .as_str()
            .map_err(|m| self.rt(m))
    }

    fn min_max(&self, args: &[Value], minimum: bool) -> Result<Value, VexError> {
        let a = self.arg(args, 0, "min/max need two values")?;
        let b = self.arg(args, 1, "min/max need two values")?;
        if let (Value::Int(a), Value::Int(b)) = (a, b) {
            return Ok(Value::Int(if minimum { *a.min(b) } else { *a.max(b) }));
        }
        Ok(map_value(a, |v| {
            if minimum {
                v.min(self.num(b).unwrap_or(v))
            } else {
                v.max(self.num(b).unwrap_or(v))
            }
        }))
    }

    fn channel(&self, name: &str) -> Option<f64> {
        self.context
            .channels
            .iter()
            .find(|(channel, _)| channel == name)
            .map(|(_, value)| *value)
    }

    pub(super) fn input_index(&self, args: &[Value]) -> Result<i64, VexError> {
        let input = self.num(self.arg(args, 0, "the input index is missing")?)?;
        if input != 0.0 {
            return Err(self.rt(format!(
                "input {input} does not exist; only input 0 is wired"
            )));
        }
        Ok(0)
    }

    /// Point numbers that share an edge with `point`.
    fn neighbours(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let point = self.num(self.arg(args, 1, "neighbours needs a point number")?)?;
        if point < 0.0 || point as usize >= self.input.positions.len() {
            return Err(self.rt(format!("point {point} does not exist")));
        }
        Ok(Value::Array(
            neighbour_points(self.input, point as usize)
                .into_iter()
                .map(Value::Int)
                .collect(),
        ))
    }

    /// The value of a point attribute at a uv position on a primitive. Point 0
    /// sits at uv (0, 0), point 1 at (1, 0) and point 2 at (0, 1). Values
    /// outside the triangle extrapolate, as Houdini does.
    fn primuv(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let name = self.str(args, 1)?.to_string();
        let index = self.num(self.arg(args, 2, "primuv needs a primitive number")?)? as usize;
        if index >= self.input.logical_prim_count() {
            return Err(self.rt(format!("primitive {index} does not exist")));
        }
        let uv = self.vec2(self.arg(args, 3, "primuv needs a uv position")?)?;
        if args.len() > 4 {
            return Err(
                self.rt("primuv reads a value only; writing through primuv is not supported")
            );
        }
        let corners = prim_point_indices(self.input, index);
        if corners.len() < 3 {
            return Err(self.rt(format!("primitive {index} has no surface to sample")));
        }
        let corners = [corners[0], corners[1], corners[2]];
        let weights = [1.0 - uv.x - uv.y, uv.x, uv.y];
        let sample_vectors = |values: &[Vec3]| -> Result<Vec3, VexError> {
            if values.len() <= corners.iter().copied().max().unwrap_or(0) {
                return Err(self.rt(format!("no point attribute {name}")));
            }
            Ok(values[corners[0]] * weights[0]
                + values[corners[1]] * weights[1]
                + values[corners[2]] * weights[2])
        };
        match name.as_str() {
            "P" => Ok(Value::Vec3(sample_vectors(&self.input.positions)?)),
            "Cd" => {
                let mut colors = self.input.colors.clone();
                colors.resize(self.input.positions.len(), Vec3::ONE);
                Ok(Value::Vec3(sample_vectors(&colors)?))
            }
            "N" => {
                let mut normals = self.input.normals.clone();
                normals.resize(self.input.positions.len(), Vec3::Y);
                Ok(Value::Vec3(sample_vectors(&normals)?))
            }
            other => {
                if let Some(values) = self.input.attributes.vectors.get(other) {
                    return Ok(Value::Vec3(sample_vectors(values)?));
                }
                if let Some(values) = self.input.attributes.floats.get(other) {
                    if values.len() <= corners.iter().copied().max().unwrap_or(0) {
                        return Err(self.rt(format!("no point attribute {other}")));
                    }
                    return Ok(Value::Float(
                        values[corners[0]] as f64 * weights[0] as f64
                            + values[corners[1]] as f64 * weights[1] as f64
                            + values[corners[2]] as f64 * weights[2] as f64,
                    ));
                }
                Err(self.rt(format!("no point attribute {name}")))
            }
        }
    }

    /// Add one point and return its number. New points get a white colour, a
    /// Y normal and a scale of one, so every column keeps the same length.
    fn add_point(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let position = self.vec3(self.arg(args, 1, "addpoint needs a position")?)?;
        let index = self.out.positions.len();
        self.out.positions.push(position);
        grow_column(&mut self.out.colors, index, Vec3::ONE);
        grow_column(&mut self.out.normals, index, Vec3::Y);
        grow_column(&mut self.out.pscale, index, 1.0);
        Ok(Value::Int(index as i64))
    }

    /// Add one triangle and return its number. The geometry is a triangle
    /// mesh, so "poly" takes exactly three points and other kinds are an
    /// error that names the limit.
    fn add_prim(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let kind = self.str(args, 1)?.to_string();
        if !matches!(kind.as_str(), "poly" | "polygon" | "tri" | "triangle") {
            return Err(self.rt(format!(
                "addprim builds a triangle mesh only: use \"poly\" with three points, not {kind:?}"
            )));
        }
        if args.len() > 5 {
            return Err(
                self.rt("addprim builds a triangle from three points; n-gons are not supported")
            );
        }
        let mut corners = [0u32; 3];
        for (slot, corner) in corners.iter_mut().enumerate() {
            let point =
                self.num(self.arg(args, 2 + slot, "addprim needs three point numbers")?)?;
            if point < 0.0 || point as usize >= self.out.positions.len() {
                return Err(self.rt(format!("point {point} does not exist")));
            }
            *corner = point as u32;
        }
        let index = self.out.tri_count();
        self.out.indices.extend(corners);
        Ok(Value::Int(index as i64))
    }

    fn prim_points_fn(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let index = self.num(self.arg(args, 1, "primpoints needs a primitive number")?)?;
        if index < 0.0 || index as usize >= self.input.logical_prim_count() {
            return Err(self.rt(format!("primitive {index} does not exist")));
        }
        let points = self
            .input
            .logical_prim_points(index as usize)
            .unwrap_or_default();
        Ok(Value::Array(
            points
                .into_iter()
                .map(|point| Value::Int(point as i64))
                .collect(),
        ))
    }

    fn prim_verts_fn(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let index = self.num(self.arg(args, 1, "primverts needs a primitive number")?)?;
        if index < 0.0 || index as usize >= self.input.logical_prim_count() {
            return Err(self.rt(format!("primitive {index} does not exist")));
        }
        let prim = index as usize;
        let mut base = 0usize;
        let count = if let Some(topology) = self.input.active_topology() {
            for record in &topology.prims[..prim] {
                base += record.points.len();
            }
            topology.prims[prim].points.len()
        } else {
            base = prim * 3;
            3
        };
        Ok(Value::Array(
            (base..base + count)
                .map(|vertex| Value::Int(vertex as i64))
                .collect(),
        ))
    }

    fn read_geometry_point(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let name = self.str(args, 1)?.to_string();
        let index = self.num(self.arg(args, 2, "point() needs an index")?)? as usize;
        let value = read_point_named(&self.input, &name, index).map_err(|m| self.rt(m))?;
        match args.get(3) {
            Some(component) => {
                let component = self.num(component)? as usize;
                component_of(&value, component).map_err(|m| self.rt(m))
            }
            None => Ok(value),
        }
    }

    fn read_geometry_prim(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let name = self.str(args, 1)?.to_string();
        let index = self.num(self.arg(args, 2, "prim() needs an index")?)? as usize;
        if index >= self.input.logical_prim_count() {
            return Err(self.rt(format!("primitive {index} does not exist")));
        }
        let row = self.input.prim_storage_row(index).unwrap_or(index);
        let value = match name.as_str() {
            "P" => Value::Vec3(
                self.input
                    .logical_prim_centroid(index)
                    .ok_or_else(|| self.rt(format!("primitive {index} does not exist")))?,
            ),
            "N" => Value::Vec3(
                self.input
                    .logical_prim_normal(index)
                    .ok_or_else(|| self.rt(format!("primitive {index} does not exist")))?,
            ),
            "Cd" => read_custom(&self.input.prim_attributes, &name, row).map_err(|m| self.rt(m))?,
            other => {
                read_custom(&self.input.prim_attributes, other, row).map_err(|m| self.rt(m))?
            }
        };
        match args.get(3) {
            Some(component) => {
                let component = self.num(component)? as usize;
                component_of(&value, component).map_err(|m| self.rt(m))
            }
            None => Ok(value),
        }
    }

    fn read_geometry_vertex(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let name = self.str(args, 1)?.to_string();
        let index = self.num(self.arg(args, 2, "vertex() needs an index")?)? as usize;
        if index >= self.input.logical_vertex_count() {
            return Err(self.rt(format!("vertex {index} does not exist")));
        }
        let point = self
            .input
            .logical_vertex_point(index)
            .map(|point| point as usize)
            .unwrap_or(index);
        let corner = self.input.logical_vertex_corner(index).unwrap_or(index);
        let value = match name.as_str() {
            "P" => Value::Vec3(
                self.input
                    .positions
                    .get(point)
                    .copied()
                    .ok_or_else(|| self.rt(format!("point {point} does not exist")))?,
            ),
            "Cd" | "N" | "uv" => read_custom(&self.input.vertex_attributes, &name, corner)
                .or_else(|_| read_point_named(&self.input, &name, point))
                .map_err(|m| self.rt(m))?,
            other => {
                read_custom(&self.input.vertex_attributes, other, corner).map_err(|m| self.rt(m))?
            }
        };
        match args.get(3) {
            Some(component) => {
                let component = self.num(component)? as usize;
                component_of(&value, component).map_err(|m| self.rt(m))
            }
            None => Ok(value),
        }
    }

    fn set_point_attrib(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let name = self.str(args, 1)?.to_string();
        let index = self.num(self.arg(args, 2, "setpointattrib needs an index")?)? as usize;
        let value = self.arg(args, 3, "setpointattrib needs a value")?.clone();
        let count = self.out.positions.len();
        if index >= count {
            return Err(self.rt(format!("point {index} does not exist")));
        }
        match name.as_str() {
            "P" => {
                let position = self.vec3(&value)?;
                self.out.positions[index] = position;
            }
            "Cd" => {
                let color = self.vec3(&value)?;
                if self.out.colors.len() < count {
                    self.out.colors.resize(count, Vec3::ONE);
                }
                self.out.colors[index] = color;
            }
            "N" => {
                let normal = self.vec3(&value)?;
                if self.out.normals.len() < count {
                    self.out.normals.resize(count, Vec3::Y);
                }
                self.out.normals[index] = normal;
            }
            "pscale" => {
                if self.out.pscale.len() < count {
                    self.out.pscale.resize(count, 1.0);
                }
                self.out.pscale[index] = self.num(&value)? as f32;
            }
            other => write_custom_at(&mut self.out.attributes, other, index, count, &value)
                .map_err(|m| self.rt(m))?,
        }
        Ok(Value::Int(1))
    }

    fn set_prim_attrib(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let name = self.str(args, 1)?.to_string();
        let index = self.num(self.arg(args, 2, "setprimattrib needs an index")?)? as usize;
        let value = self.arg(args, 3, "setprimattrib needs a value")?.clone();
        let count = self.out.logical_prim_count();
        if index >= count {
            return Err(self.rt(format!("primitive {index} does not exist")));
        }
        if name == "P" || name == "N" {
            return Err(self.rt(format!("{name} is read-only on a primitive")));
        }
        let rows = self
            .out
            .prim_storage_rows(index)
            .unwrap_or_else(|| vec![index]);
        let storage_count = self.out.prim_storage_count();
        for row in rows {
            write_custom_at(
                &mut self.out.prim_attributes,
                &name,
                row,
                storage_count,
                &value,
            )
            .map_err(|m| self.rt(m))?;
        }
        Ok(Value::Int(1))
    }

    fn set_vertex_attrib(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let name = self.str(args, 1)?.to_string();
        let index = self.num(self.arg(args, 2, "setvertexattrib needs an index")?)? as usize;
        let value = self.arg(args, 3, "setvertexattrib needs a value")?.clone();
        let count = self.out.logical_vertex_count();
        if index >= count {
            return Err(self.rt(format!("vertex {index} does not exist")));
        }
        if name == "P" {
            return Err(self.rt("P is read-only on a vertex; set it on the point"));
        }
        let corner = self.out.logical_vertex_corner(index).unwrap_or(index);
        let storage_count = self.out.indices.len();
        write_custom_at(
            &mut self.out.vertex_attributes,
            &name,
            corner,
            storage_count,
            &value,
        )
        .map_err(|m| self.rt(m))?;
        Ok(Value::Int(1))
    }

    fn set_detail_attrib(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.input_index(args)?;
        let name = self.str(args, 1)?.to_string();
        let value = if args.len() >= 4 {
            self.arg(args, 3, "setdetailattrib needs a value")?.clone()
        } else {
            self.arg(args, 2, "setdetailattrib needs a value")?.clone()
        };
        write_custom_at(&mut self.out.detail_attributes, &name, 0, 1, &value)
            .map_err(|m| self.rt(m))?;
        Ok(Value::Int(1))
    }

    fn sprintf(&mut self, args: &[Value]) -> Result<Value, VexError> {
        let format = self.str(args, 0)?.to_string();
        let mut output = String::new();
        let mut chars = format.chars().peekable();
        let mut argument = 1;
        while let Some(character) = chars.next() {
            if character != '%' {
                output.push(character);
                continue;
            }
            if chars.peek() == Some(&'%') {
                chars.next();
                output.push('%');
                continue;
            }
            let mut left = false;
            let mut zero = false;
            loop {
                match chars.peek() {
                    Some('-') => {
                        left = true;
                        chars.next();
                    }
                    Some('0') => {
                        zero = true;
                        chars.next();
                    }
                    Some('+') | Some(' ') => {
                        chars.next();
                    }
                    _ => break,
                }
            }
            let mut width = String::new();
            while let Some(next) = chars.peek() {
                if next.is_ascii_digit() {
                    width.push(*next);
                    chars.next();
                } else {
                    break;
                }
            }
            let mut precision = None;
            if chars.peek() == Some(&'.') {
                chars.next();
                let mut digits = String::new();
                while let Some(next) = chars.peek() {
                    if next.is_ascii_digit() {
                        digits.push(*next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                precision = Some(digits.parse::<usize>().unwrap_or(0));
            }
            let specifier = chars
                .next()
                .ok_or_else(|| self.rt("sprintf format ends with %"))?;
            let value = args
                .get(argument)
                .ok_or_else(|| self.rt("sprintf has too few arguments"))?;
            argument += 1;
            let text = match specifier {
                'd' | 'i' => format!("{}", self.num(value)? as i64),
                'f' => format!("{:.*}", precision.unwrap_or(6), self.num(value)?),
                'g' => {
                    let number = self.num(value)?;
                    let mut text = format!("{number}");
                    if let Some(precision) = precision {
                        text = format!("{number:.precision$}");
                    }
                    text
                }
                'x' => format!("{:x}", self.num(value)? as i64),
                'X' => format!("{:X}", self.num(value)? as i64),
                'c' => char::from_u32(self.num(value)? as u32)
                    .unwrap_or('?')
                    .to_string(),
                's' => display_value(value),
                other => {
                    return Err(self.rt(format!("unsupported sprintf conversion %{other}")));
                }
            };
            let width = width.parse::<usize>().unwrap_or(0);
            if text.len() >= width {
                output.push_str(&text);
            } else {
                let pad = width - text.len();
                if left {
                    output.push_str(&text);
                    output.extend(std::iter::repeat(' ').take(pad));
                } else {
                    let fill = if zero && matches!(specifier, 'd' | 'i' | 'f' | 'g' | 'x' | 'X') {
                        '0'
                    } else {
                        ' '
                    };
                    output.extend(std::iter::repeat(fill).take(pad));
                    output.push_str(&text);
                }
            }
        }
        Ok(Value::Str(output))
    }
}

fn map_value(value: &Value, function: impl Fn(f64) -> f64) -> Value {
    match value {
        Value::Int(value) => Value::Float(function(*value as f64)),
        Value::Float(value) => Value::Float(function(*value)),
        Value::Vec2(value) => Value::Vec2(Vec2::new(
            function(value.x as f64) as f32,
            function(value.y as f64) as f32,
        )),
        Value::Vec3(value) => Value::Vec3(Vec3::new(
            function(value.x as f64) as f32,
            function(value.y as f64) as f32,
            function(value.z as f64) as f32,
        )),
        Value::Vec4(value) => Value::Vec4(Vec4::new(
            function(value.x as f64) as f32,
            function(value.y as f64) as f32,
            function(value.z as f64) as f32,
            function(value.w as f64) as f32,
        )),
        other => Value::Float(function(other.as_f64().unwrap_or(0.0))),
    }
}

fn component_of(value: &Value, index: usize) -> Result<Value, String> {
    match value {
        Value::Vec2(value) => match index {
            0 => Ok(Value::Float(value.x as f64)),
            1 => Ok(Value::Float(value.y as f64)),
            _ => Err(format!("vector2 has no component {index}")),
        },
        Value::Vec3(value) => match index {
            0 => Ok(Value::Float(value.x as f64)),
            1 => Ok(Value::Float(value.y as f64)),
            2 => Ok(Value::Float(value.z as f64)),
            _ => Err(format!("vector has no component {index}")),
        },
        Value::Vec4(value) => match index {
            0 => Ok(Value::Float(value.x as f64)),
            1 => Ok(Value::Float(value.y as f64)),
            2 => Ok(Value::Float(value.z as f64)),
            3 => Ok(Value::Float(value.w as f64)),
            _ => Err(format!("vector4 has no component {index}")),
        },
        Value::Float(value) if index == 0 => Ok(Value::Float(*value)),
        Value::Int(value) if index == 0 => Ok(Value::Int(*value)),
        other => Err(format!("{} has no component {index}", other.type_name())),
    }
}

fn display_value(value: &Value) -> String {
    match value {
        Value::Int(value) => value.to_string(),
        Value::Float(value) => {
            if value.fract() == 0.0 && value.abs() < 1e15 {
                format!("{value:.1}")
            } else {
                format!("{value}")
            }
        }
        Value::Vec2(value) => format!(
            "{{{}, {}}}",
            format_number(value.x as f64),
            format_number(value.y as f64)
        ),
        Value::Vec3(value) => format!(
            "{{{}, {}, {}}}",
            format_number(value.x as f64),
            format_number(value.y as f64),
            format_number(value.z as f64)
        ),
        Value::Vec4(value) => format!(
            "{{{}, {}, {}, {}}}",
            format_number(value.x as f64),
            format_number(value.y as f64),
            format_number(value.z as f64),
            format_number(value.w as f64)
        ),
        Value::Mat2(value) => format!("{:?}", value),
        Value::Mat3(value) => format!("{:?}", value),
        Value::Str(value) => value.clone(),
        Value::Struct(name, fields) => {
            let body = fields
                .iter()
                .map(|(key, value)| format!("{key}: {}", display_value(value)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{name}({body})")
        }
        Value::Dict(entries) => {
            let body = entries
                .iter()
                .map(|(key, value)| format!("{key}: {}", display_value(value)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{body}}}")
        }
        Value::Array(items) => format!(
            "{{{}}}",
            items
                .iter()
                .map(display_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        format!("{value}")
    }
}

fn seed_random(value: &Value) -> f64 {
    let seed = match value {
        Value::Int(value) => *value as u64,
        Value::Float(value) => value.to_bits(),
        Value::Vec3(value) => {
            value.x.to_bits() as u64
                ^ (value.y.to_bits() as u64) << 21
                ^ (value.z.to_bits() as u64) << 42
        }
        other => other.as_f64().unwrap_or(0.0).to_bits(),
    };
    let mut state = seed ^ 0x9E37_79B9_7F4A_7C15;
    state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (state ^ (state >> 31)) as f64 / u64::MAX as f64
}

fn curl_noise(point: Vec3) -> Vec3 {
    fn potential(point: Vec3) -> Vec3 {
        Vec3::new(
            noise3(point + Vec3::new(11.3, 0.0, 0.0)) as f32,
            noise3(point + Vec3::new(0.0, 17.1, 0.0)) as f32,
            noise3(point + Vec3::new(0.0, 0.0, 23.7)) as f32,
        )
    }
    let step = 0.01;
    let dx = (potential(point + Vec3::X * step) - potential(point - Vec3::X * step)) / (2.0 * step);
    let dy = (potential(point + Vec3::Y * step) - potential(point - Vec3::Y * step)) / (2.0 * step);
    let dz = (potential(point + Vec3::Z * step) - potential(point - Vec3::Z * step)) / (2.0 * step);
    let curl = Vec3::new(dy.z - dz.y, dz.x - dx.z, dx.y - dy.x);
    curl.normalize_or_zero()
}

fn read_custom(attributes: &Attributes, name: &str, index: usize) -> Result<Value, String> {
    if let Some(value) = attributes
        .floats
        .get(name)
        .and_then(|column| column.get(index))
    {
        return Ok(Value::Float(*value as f64));
    }
    if let Some(value) = attributes
        .vectors
        .get(name)
        .and_then(|column| column.get(index))
    {
        return Ok(Value::Vec3(*value));
    }
    if let Some(values) = attributes.array(name, index) {
        return Ok(Value::Array(
            values
                .iter()
                .map(|value| Value::Float(*value as f64))
                .collect(),
        ));
    }
    if let Some(values) = attributes.vector_array(name, index) {
        return Ok(Value::Array(
            values.iter().copied().map(Value::Vec3).collect(),
        ));
    }
    if let Some(value) = attributes.string(name, index) {
        return Ok(Value::Str(value.to_string()));
    }
    if let Some(value) = attributes.dict(name, index) {
        let mut object = serde_json::Map::new();
        for (key, item) in value {
            object.insert(key.clone(), item.clone());
        }
        return Ok(super::eval::json_to_value(&serde_json::Value::Object(
            object,
        )));
    }
    if let Some(values) = attributes.string_array(name, index) {
        return Ok(Value::Array(
            values.iter().cloned().map(Value::Str).collect(),
        ));
    }
    Err(format!("no attribute {name}"))
}

fn read_point_named(geometry: &Geometry, name: &str, index: usize) -> Result<Value, String> {
    if index >= geometry.positions.len() {
        return Err(format!("point {index} does not exist"));
    }
    match name {
        "P" => Ok(Value::Vec3(geometry.positions[index])),
        "Cd" => Ok(Value::Vec3(
            geometry.colors.get(index).copied().unwrap_or(Vec3::ONE),
        )),
        "N" => Ok(Value::Vec3(
            geometry.normals.get(index).copied().unwrap_or(Vec3::Y),
        )),
        "pscale" => Ok(Value::Float(
            geometry.pscale.get(index).copied().unwrap_or(1.0) as f64,
        )),
        "uv" | "v" => {
            read_custom(&geometry.attributes, name, index).or_else(|_| Ok(Value::Vec3(Vec3::ZERO)))
        }
        "id" => Ok(Value::Int(
            geometry
                .attributes
                .floats
                .get("id")
                .and_then(|column| column.get(index))
                .copied()
                .unwrap_or(0.0) as i64,
        )),
        other => read_custom(&geometry.attributes, other, index),
    }
}

fn prim_point_indices(geometry: &Geometry, index: usize) -> Vec<usize> {
    geometry
        .logical_prim_points(index)
        .unwrap_or_default()
        .into_iter()
        .map(|point| point as usize)
        .collect()
}

fn write_custom_at(
    attributes: &mut Attributes,
    name: &str,
    index: usize,
    count: usize,
    value: &Value,
) -> Result<(), String> {
    if attributes.floats.contains_key(name) {
        let value = value.as_f64()? as f32;
        attributes
            .floats
            .entry(name.to_string())
            .or_default()
            .resize(count, 0.0);
        attributes.floats.get_mut(name).unwrap()[index] = value;
        return Ok(());
    }
    if attributes.vectors.contains_key(name) {
        let value = value.as_vec3()?;
        attributes
            .vectors
            .entry(name.to_string())
            .or_insert_with(|| vec![Vec3::ZERO; count]);
        attributes.vectors.get_mut(name).unwrap()[index] = value;
        return Ok(());
    }
    if attributes.arrays.contains_key(name) {
        let values = value.as_array()?;
        let mut row = Vec::with_capacity(values.len());
        for item in values {
            row.push(item.as_f64()? as f32);
        }
        attributes.set_array(name, count, index, row);
        return Ok(());
    }
    if attributes.vector_arrays.contains_key(name) {
        let values = value.as_array()?;
        let mut row = Vec::with_capacity(values.len());
        for item in values {
            row.push(item.as_vec3()?);
        }
        attributes.set_vector_array(name, count, index, row);
        return Ok(());
    }
    if attributes.strings.contains_key(name) {
        attributes.set_string(name, count, index, value.as_str()?.to_string());
        return Ok(());
    }
    if attributes.dicts.contains_key(name) {
        match value {
            Value::Dict(entries) => {
                let mut map = std::collections::BTreeMap::new();
                for (key, item) in entries {
                    map.insert(key.clone(), super::eval::value_to_json(item)?);
                }
                attributes.set_dict(name, count, index, map);
            }
            other => return Err(format!("expected a dict, found {}", other.type_name())),
        }
        return Ok(());
    }
    if attributes.string_arrays.contains_key(name) {
        let values = value.as_array()?;
        let mut row = Vec::with_capacity(values.len());
        for item in values {
            row.push(item.as_str()?.to_string());
        }
        attributes.set_string_array(name, count, index, row);
        return Ok(());
    }
    match value {
        Value::Str(text) => {
            attributes.set_string(name, count, index, text.clone());
        }
        Value::Dict(entries) => {
            let mut map = std::collections::BTreeMap::new();
            for (key, item) in entries {
                map.insert(key.clone(), super::eval::value_to_json(item)?);
            }
            attributes.set_dict(name, count, index, map);
        }
        Value::Array(items) if items.iter().any(|item| matches!(item, Value::Vec3(_))) => {
            let mut row = Vec::with_capacity(items.len());
            for item in items {
                row.push(item.as_vec3()?);
            }
            attributes.set_vector_array(name, count, index, row);
        }
        Value::Array(items) if items.iter().all(|item| matches!(item, Value::Str(_))) => {
            let mut row = Vec::with_capacity(items.len());
            for item in items {
                row.push(item.as_str()?.to_string());
            }
            attributes.set_string_array(name, count, index, row);
        }
        Value::Array(items) => {
            let mut row = Vec::with_capacity(items.len());
            for item in items {
                row.push(item.as_f64()? as f32);
            }
            attributes.set_array(name, count, index, row);
        }
        Value::Vec3(value) => {
            let column = attributes
                .vectors
                .entry(name.to_string())
                .or_insert_with(|| vec![Vec3::ZERO; count]);
            column.resize(count, Vec3::ZERO);
            column[index] = *value;
        }
        Value::Vec2(value) => {
            let column = attributes
                .vectors
                .entry(name.to_string())
                .or_insert_with(|| vec![Vec3::ZERO; count]);
            column.resize(count, Vec3::ZERO);
            column[index] = Vec3::new(value.x, value.y, 0.0);
        }
        other => {
            let value = other.as_f64()? as f32;
            let column = attributes.floats.entry(name.to_string()).or_default();
            column.resize(count, 0.0);
            column[index] = value;
        }
    }
    Ok(())
}

/// A ray hit or a closest point on the triangle mesh.
pub(super) struct Hit {
    pub prim: usize,
    pub point: Vec3,
    pub uv: Vec2,
    pub distance: f32,
}

fn triangle(geometry: &Geometry, prim: usize) -> (Vec3, Vec3, Vec3) {
    let base = prim * 3;
    (
        geometry.positions[geometry.indices[base] as usize],
        geometry.positions[geometry.indices[base + 1] as usize],
        geometry.positions[geometry.indices[base + 2] as usize],
    )
}

/// The nearest forward hit of a ray, with the barycentric uv of the point.
/// Only triangles are tested, because every primitive here is a triangle.
pub(super) fn intersect_mesh(geometry: &Geometry, origin: Vec3, direction: Vec3) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for prim in 0..geometry.tri_count() {
        let (a, b, c) = triangle(geometry, prim);
        let edge1 = b - a;
        let edge2 = c - a;
        let pvec = direction.cross(edge2);
        let det = edge1.dot(pvec);
        if det.abs() < 1e-12 {
            continue;
        }
        let inv = 1.0 / det;
        let tvec = origin - a;
        let u = tvec.dot(pvec) * inv;
        if !(-1e-6..=1.0 + 1e-6).contains(&u) {
            continue;
        }
        let qvec = tvec.cross(edge1);
        let v = direction.dot(qvec) * inv;
        if v < -1e-6 || u + v > 1.0 + 1e-6 {
            continue;
        }
        let distance = edge2.dot(qvec) * inv;
        if distance < 1e-6 {
            continue;
        }
        if best
            .as_ref()
            .map(|hit| distance < hit.distance)
            .unwrap_or(true)
        {
            let logical = geometry
                .triangle_to_prim()
                .get(prim)
                .copied()
                .unwrap_or(prim);
            best = Some(Hit {
                prim: logical,
                point: origin + direction * distance,
                uv: Vec2::new(u, v),
                distance,
            });
        }
    }
    best
}

/// The closest point on the mesh to `origin`, with its primitive and uv.
pub(super) fn closest_point(geometry: &Geometry, origin: Vec3) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for prim in 0..geometry.tri_count() {
        let (a, b, c) = triangle(geometry, prim);
        let (point, u, v) = closest_on_triangle(a, b, c, origin);
        let distance = (point - origin).length();
        if best
            .as_ref()
            .map(|hit| distance < hit.distance)
            .unwrap_or(true)
        {
            let logical = geometry
                .triangle_to_prim()
                .get(prim)
                .copied()
                .unwrap_or(prim);
            best = Some(Hit {
                prim: logical,
                point,
                uv: Vec2::new(u, v),
                distance,
            });
        }
    }
    best
}

/// Closest point on one triangle, as a point and the barycentric weights of
/// the second and third corners (the primuv convention).
fn closest_on_triangle(a: Vec3, b: Vec3, c: Vec3, point: Vec3) -> (Vec3, f32, f32) {
    let ab = b - a;
    let ac = c - a;
    let ap = point - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, 0.0, 0.0);
    }
    let bp = point - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, 1.0, 0.0);
    }
    let cp = point - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, 0.0, 1.0);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, v, 0.0);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, 0.0, w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, 1.0 - w, w);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    (a + ab * v + ac * w, v, w)
}

/// Points on the other end of an edge from `point`, once each, in order.
pub(super) fn neighbour_points(geometry: &Geometry, point: usize) -> Vec<i64> {
    let mut found = Vec::new();
    for (a, b) in geometry.logical_edges() {
        if a as usize == point {
            found.push(b as i64);
        } else if b as usize == point {
            found.push(a as i64);
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

fn grow_column<T: Clone>(column: &mut Vec<T>, index: usize, value: T) {
    if column.len() == index {
        column.push(value);
    } else if !column.is_empty() {
        column.resize(index + 1, value);
    }
}

#[allow(dead_code)]
fn unused_type(_: Type, _: BTreeMap<String, Value>) {}
