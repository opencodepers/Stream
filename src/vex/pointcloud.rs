//! VEX point-cloud queries: `pcfind`, `pcfind_radius`, `nearpoints`, `pcopen`,
//! `pcnumfound`, `pcimport` and `pcclose`.
//!
//! Every query runs over the input geometry of the VEX program (input 0). The
//! geometry's points are indexed once by a k-d tree that is cached per thread
//! for the current input buffer, so a query inside a loop over the points does
//! not rebuild the index for every point.

use std::cell::RefCell;

use glam::Vec3;

use super::eval::Interp;
use super::{Value, VexError};
use crate::pointcloud::SpatialIndex;

/// One open `pcopen` handle: the found point numbers sorted nearest first and
/// their distances.
struct OpenCloud {
    id: i64,
    hits: Vec<(usize, f32)>,
}

struct OpenState {
    next: i64,
    open: Vec<OpenCloud>,
}

thread_local! {
    static OPEN: RefCell<OpenState> = const {
        RefCell::new(OpenState {
            next: 1,
            open: Vec::new(),
        })
    };
}

struct CachedIndex {
    key: usize,
    len: usize,
    stamp: u64,
    index: SpatialIndex,
}

thread_local! {
    static INDEX_CACHE: RefCell<Option<CachedIndex>> = const { RefCell::new(None) };
}

/// A cheap fingerprint of the positions so a recycled buffer with different
/// points does not reuse a stale index.
fn fingerprint(positions: &[Vec3]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bits: u32| {
        hash ^= u64::from(bits);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    mix(positions.len() as u32);
    let step = (positions.len() / 16).max(1);
    for position in positions.iter().step_by(step).take(16) {
        mix(position.x.to_bits());
        mix(position.y.to_bits());
        mix(position.z.to_bits());
    }
    if let Some(last) = positions.last() {
        mix(last.x.to_bits());
        mix(last.y.to_bits());
        mix(last.z.to_bits());
    }
    hash
}

/// Run `f` with a k-d tree over `positions`, reusing the cached tree while the
/// same input buffer keeps the same positions.
fn with_index<R>(positions: &[Vec3], f: impl FnOnce(&SpatialIndex) -> R) -> R {
    let key = positions.as_ptr() as usize;
    let len = positions.len();
    let stamp = fingerprint(positions);
    INDEX_CACHE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let fresh = slot
            .as_ref()
            .is_some_and(|cache| cache.key == key && cache.len == len && cache.stamp == stamp);
        if !fresh {
            *slot = Some(CachedIndex {
                key,
                len,
                stamp,
                index: SpatialIndex::build(positions),
            });
        }
        f(&slot.as_ref().expect("index cache filled").index)
    })
}

fn number(args: &[Value], index: usize, message: &str) -> Result<f64, String> {
    args.get(index).ok_or_else(|| message.to_string())?.as_f64()
}

fn text(args: &[Value], index: usize, message: &str) -> Result<String, String> {
    args.get(index)
        .ok_or_else(|| message.to_string())?
        .as_str()
        .map(str::to_string)
}

fn position(args: &[Value], index: usize, message: &str) -> Result<Vec3, String> {
    args.get(index)
        .ok_or_else(|| message.to_string())?
        .as_vec3()
}

impl<'a> Interp<'a> {
    /// Point-cloud functions, or `None` when `name` is not one of them.
    pub(super) fn pointcloud_builtin(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Option<Result<Value, VexError>> {
        let result = match name {
            "pcfind" => self.pc_find(args),
            "pcfind_radius" => self.pc_find_radius(args),
            "nearpoints" => self.pc_nearpoints(args),
            "pcopen" => self.pc_open(args),
            "pcnumfound" => self.pc_numfound(args),
            "pcimport" | "pcimportbyidx" => self.pc_import(args),
            "pcclose" => self.pc_close(args),
            _ => return None,
        };
        Some(result)
    }

    fn pc_input(&self, args: &[Value], function: &str) -> Result<(), VexError> {
        let input = number(args, 0, &format!("{function} needs an input index"))
            .map_err(|message| self.rt(message))?;
        if input != 0.0 {
            return Err(self.rt(format!(
                "{function}: input {input} does not exist; only input 0 is wired"
            )));
        }
        Ok(())
    }

    fn pc_position_name(&self, args: &[Value], function: &str) -> Result<(), VexError> {
        let name = text(
            args,
            1,
            &format!("{function} needs a position attribute name"),
        )
        .map_err(|message| self.rt(message))?;
        if name != "P" {
            return Err(self.rt(format!(
                "{function}: only the built-in position attribute \"P\" can be searched, not {name:?}"
            )));
        }
        let _ = self.input;
        Ok(())
    }

    fn pc_search(
        &mut self,
        function: &str,
        args: &[Value],
        position_index: usize,
        radius: f32,
        max_points: usize,
    ) -> Result<Vec<(usize, f32)>, VexError> {
        if radius <= 0.0 || !radius.is_finite() {
            return Err(self.rt(format!("{function} needs a positive radius")));
        }
        let target = position(
            args,
            position_index,
            &format!("{function} needs a search position"),
        )
        .map_err(|message| self.rt(message))?;
        Ok(with_index(&self.input.positions, |index| {
            let mut hits = index.radius(&self.input.positions, target, radius);
            if max_points > 0 && hits.len() > max_points {
                hits.truncate(max_points);
            }
            hits
        }))
    }

    /// `int[] pcfind(int input, string P, vector pos, float radius, int maxpoints)`
    fn pc_find(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.pc_input(args, "pcfind")?;
        self.pc_position_name(args, "pcfind")?;
        let radius =
            number(args, 3, "pcfind needs a radius").map_err(|message| self.rt(message))? as f32;
        let max_points = number(args, 4, "pcfind needs a maximum point count")
            .map_err(|message| self.rt(message))?
            .max(0.0) as usize;
        let hits = self.pc_search("pcfind", args, 2, radius, max_points)?;
        Ok(Value::Array(
            hits.into_iter()
                .map(|(index, _)| Value::Int(index as i64))
                .collect(),
        ))
    }

    /// `int[] nearpoints(int input, string P, vector pos, int maxpoints, float radius)`
    /// with the radius optional (omitted or zero means nearest first).
    fn pc_nearpoints(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.pc_input(args, "nearpoints")?;
        self.pc_position_name(args, "nearpoints")?;
        let target = position(args, 2, "nearpoints needs a search position")
            .map_err(|message| self.rt(message))?;
        let max_points = number(args, 3, "nearpoints needs a maximum point count")
            .map_err(|message| self.rt(message))?
            .max(0.0) as usize;
        let radius = if args.len() > 4 {
            number(args, 4, "nearpoints needs a radius").map_err(|message| self.rt(message))? as f32
        } else {
            0.0
        };
        if max_points == 0 {
            return Ok(Value::Array(Vec::new()));
        }
        let hits = if radius > 0.0 {
            self.pc_search("nearpoints", args, 2, radius, max_points)?
        } else {
            with_index(&self.input.positions, |index| {
                index.k_nearest(&self.input.positions, target, max_points)
            })
        };
        let limited = hits.into_iter().take(max_points);
        Ok(Value::Array(
            limited.map(|(index, _)| Value::Int(index as i64)).collect(),
        ))
    }

    /// `float radius_at(int input, string attribute, int point)` — the
    /// per-point radius column used by `pcfind_radius`.
    fn pc_radius_at(&self, name: &str, index: usize) -> Option<f32> {
        if name == "pscale" {
            return self.input.pscale.get(index).copied().or(Some(0.05));
        }
        self.input
            .attributes
            .floats
            .get(name)
            .and_then(|column| column.get(index))
            .copied()
    }

    /// `int[] pcfind_radius(int input, string P, string radius_attr, vector pos, float radius_scale, int maxpoints)`
    /// — a point is a hit when its distance is at most
    /// `radius_attr[i] * radius_scale`.
    fn pc_find_radius(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.pc_input(args, "pcfind_radius")?;
        self.pc_position_name(args, "pcfind_radius")?;
        let attribute = text(args, 2, "pcfind_radius needs a point radius attribute name")
            .map_err(|message| self.rt(message))?;
        let target = position(args, 3, "pcfind_radius needs a search position")
            .map_err(|message| self.rt(message))?;
        let scale = number(args, 4, "pcfind_radius needs a radius scale")
            .map_err(|message| self.rt(message))? as f32;
        if scale <= 0.0 || !scale.is_finite() {
            return Err(self.rt("pcfind_radius needs a positive radius scale"));
        }
        let max_points = number(args, 5, "pcfind_radius needs a maximum point count")
            .map_err(|message| self.rt(message))?
            .max(0.0) as usize;
        let count = self.input.positions.len();
        let column = self.input.attributes.floats.get(&attribute);
        if attribute != "pscale" && !(attribute == "P") && column.is_none() {
            return Err(self.rt(format!(
                "pcfind_radius: the input has no point radius attribute {attribute:?}"
            )));
        }
        if attribute == "P" {
            return Err(self.rt(
                "pcfind_radius needs a per-point radius attribute, not the position attribute \"P\"",
            ));
        }
        if attribute != "pscale" && column.is_some_and(|values| values.len() != count) {
            return Err(self.rt(format!(
                "pcfind_radius: radius attribute {attribute:?} has {} rows for {count} points",
                column.map_or(0, Vec::len)
            )));
        }
        let mut max_radius = 0.0f32;
        for i in 0..count {
            if let Some(radius) = self.pc_radius_at(&attribute, i) {
                if radius.is_finite() && radius > 0.0 {
                    max_radius = max_radius.max(radius);
                }
            }
        }
        if max_radius <= 0.0 {
            return Ok(Value::Array(Vec::new()));
        }
        let search = max_radius * scale;
        let mut hits = with_index(&self.input.positions, |index| {
            index.radius(&self.input.positions, target, search)
        });
        hits.retain(|(index, distance)| {
            self.pc_radius_at(&attribute, *index)
                .is_some_and(|radius| radius > 0.0 && *distance <= radius * scale)
        });
        if max_points > 0 {
            hits.truncate(max_points);
        }
        Ok(Value::Array(
            hits.into_iter()
                .map(|(index, _)| Value::Int(index as i64))
                .collect(),
        ))
    }

    /// `int pcopen(int input, string P, vector pos, float radius, int maxpoints)`
    fn pc_open(&mut self, args: &[Value]) -> Result<Value, VexError> {
        self.pc_input(args, "pcopen")?;
        self.pc_position_name(args, "pcopen")?;
        let radius =
            number(args, 3, "pcopen needs a radius").map_err(|message| self.rt(message))? as f32;
        let max_points = number(args, 4, "pcopen needs a maximum point count")
            .map_err(|message| self.rt(message))?
            .max(0.0) as usize;
        let hits = self.pc_search("pcopen", args, 2, radius, max_points)?;
        let handle = OPEN.with(|slot| {
            let mut state = slot.borrow_mut();
            let id = state.next;
            state.next += 1;
            if state.open.len() >= 64 {
                state.open.remove(0);
            }
            state.open.push(OpenCloud { id, hits });
            id
        });
        Ok(Value::Int(handle))
    }

    fn pc_lookup(&self, handle: i64, function: &str) -> Result<Vec<(usize, f32)>, VexError> {
        OPEN.with(|slot| {
            let state = slot.borrow();
            state
                .open
                .iter()
                .find(|open| open.id == handle)
                .map(|open| open.hits.clone())
                .ok_or_else(|| {
                    self.rt(format!(
                        "{function}: unknown point cloud handle {handle}; call pcopen first"
                    ))
                })
        })
    }

    /// `int pcnumfound(int handle)`
    fn pc_numfound(&mut self, args: &[Value]) -> Result<Value, VexError> {
        let handle = number(args, 0, "pcnumfound needs a handle")
            .map_err(|message| self.rt(message))? as i64;
        let hits = self.pc_lookup(handle, "pcnumfound")?;
        Ok(Value::Int(hits.len() as i64))
    }

    /// `pcimport(int handle, string attribute, int index)` — the attribute
    /// value of the `index`-th found point (found points are nearest first).
    fn pc_import(&mut self, args: &[Value]) -> Result<Value, VexError> {
        let handle =
            number(args, 0, "pcimport needs a handle").map_err(|message| self.rt(message))? as i64;
        let attribute = text(args, 1, "pcimport needs an attribute name")
            .map_err(|message| self.rt(message))?;
        let index =
            number(args, 2, "pcimport needs a point index").map_err(|message| self.rt(message))?;
        let hits = self.pc_lookup(handle, "pcimport")?;
        if index < 0.0 || index as usize >= hits.len() {
            return Err(self.rt(format!(
                "pcimport: point index {index} is outside the {} found points",
                hits.len()
            )));
        }
        let slot = index as usize;
        let (point, distance) = hits[slot];
        match attribute.as_str() {
            "P" => Ok(Value::Vec3(self.input.positions[point])),
            "Cd" => Ok(Value::Vec3(
                self.input.colors.get(point).copied().unwrap_or(Vec3::ONE),
            )),
            "N" => Ok(Value::Vec3(
                self.input.normals.get(point).copied().unwrap_or(Vec3::Y),
            )),
            "pscale" => Ok(Value::Float(
                self.input.pscale.get(point).copied().unwrap_or(0.05) as f64,
            )),
            "point.number" => Ok(Value::Int(point as i64)),
            "point.distance" => Ok(Value::Float(distance as f64)),
            _ => {
                if let Some(value) = self
                    .input
                    .attributes
                    .floats
                    .get(&attribute)
                    .and_then(|column| column.get(point))
                {
                    return Ok(Value::Float(*value as f64));
                }
                if let Some(value) = self
                    .input
                    .attributes
                    .ints
                    .get(&attribute)
                    .and_then(|column| column.get(point))
                {
                    return Ok(Value::Int(i64::from(*value)));
                }
                if let Some(value) = self
                    .input
                    .attributes
                    .vectors
                    .get(&attribute)
                    .and_then(|column| column.get(point))
                {
                    return Ok(Value::Vec3(*value));
                }
                if let Some(value) = self
                    .input
                    .attributes
                    .strings
                    .get(&attribute)
                    .and_then(|column| column.get(point))
                {
                    return Ok(Value::Str(value.clone()));
                }
                Err(self.rt(format!(
                    "pcimport: the input has no point attribute {attribute:?}"
                )))
            }
        }
    }

    /// `int pcclose(int handle)` — releases a handle; returns 1 when it existed.
    fn pc_close(&mut self, args: &[Value]) -> Result<Value, VexError> {
        let handle =
            number(args, 0, "pcclose needs a handle").map_err(|message| self.rt(message))? as i64;
        let closed = OPEN.with(|slot| {
            let mut state = slot.borrow_mut();
            let before = state.open.len();
            state.open.retain(|open| open.id != handle);
            before != state.open.len()
        });
        Ok(Value::Int(i64::from(closed)))
    }
}
