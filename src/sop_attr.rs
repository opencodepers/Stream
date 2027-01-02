//! Attribute operators for the third SOP batch.
//!
//! The functions here back Attribute Create, Attribute Adjust, Attribute Copy,
//! Attribute Transfer, Attribute Promote, Attribute Blur, Attribute Noise and
//! Attribute Visualise. Attributes live in four classes: point (`attributes`),
//! primitive (`prim_attributes`), detail (`detail_attributes`) and vertex
//! (`vertex_attributes`, one row per triangle corner). Every operation keeps
//! the exact column type of the data it touches: integers, floats, vectors,
//! arrays, vector arrays, strings, dictionaries and string arrays all travel
//! through unchanged, so a dictionary or array attribute is never flattened to
//! a float or dropped.

use std::collections::{BTreeMap, HashMap};

use glam::{Vec2, Vec3};

use crate::attributes::{Attributes, parse_group};
use crate::geometry::Geometry;
use crate::sop_extra::weld;

const POINT: usize = 0;
const PRIM: usize = 1;
const DETAIL: usize = 2;
const VERTEX: usize = 3;

pub(crate) fn class_table(geo: &Geometry, class: usize) -> &Attributes {
    match class {
        PRIM => &geo.prim_attributes,
        DETAIL => &geo.detail_attributes,
        VERTEX => &geo.vertex_attributes,
        _ => &geo.attributes,
    }
}

pub(crate) fn class_table_mut(geo: &mut Geometry, class: usize) -> &mut Attributes {
    match class {
        PRIM => &mut geo.prim_attributes,
        DETAIL => &mut geo.detail_attributes,
        VERTEX => &mut geo.vertex_attributes,
        _ => &mut geo.attributes,
    }
}

/// Row count of one attribute class. Primitive rows follow the storage count
/// (render triangles plus placeholder rows for primitive records without
/// triangles), vertex rows are triangle corners and detail has one row for a
/// non-empty geometry.
pub(crate) fn row_count(geo: &Geometry, class: usize) -> usize {
    match class {
        PRIM => geo.prim_storage_count(),
        DETAIL => geo.detail_count(),
        VERTEX => geo.indices.len(),
        _ => geo.point_count(),
    }
}

/// Selected rows for a group field. An empty group or `*` selects every row.
pub(crate) fn row_mask(geo: &Geometry, class: usize, group: &str) -> Vec<bool> {
    let rows = row_count(geo, class);
    let mut mask = vec![false; rows];
    let group = group.trim();
    if group.is_empty() || group == "*" {
        mask.fill(true);
        return mask;
    }
    match class {
        PRIM => {
            if let Some(members) = geo.prim_groups.get(group) {
                for prim in members {
                    if let Some(indices) = geo.prim_storage_rows(*prim as usize) {
                        for row in indices {
                            if row < rows {
                                mask[row] = true;
                            }
                        }
                    } else if (*prim as usize) < rows {
                        mask[*prim as usize] = true;
                    }
                }
            } else {
                for index in parse_group(group, rows) {
                    if (index as usize) < rows {
                        mask[index as usize] = true;
                    }
                }
            }
        }
        VERTEX => {
            if let Some(members) = geo.vertex_groups.corners.get(group) {
                for corner in members {
                    if (*corner as usize) < rows {
                        mask[*corner as usize] = true;
                    }
                }
            } else {
                for index in parse_group(group, rows) {
                    if (index as usize) < rows {
                        mask[index as usize] = true;
                    }
                }
            }
        }
        _ => {
            for index in geo.point_group(group) {
                if (index as usize) < rows {
                    mask[index as usize] = true;
                }
            }
        }
    }
    mask
}

// ---- typed columns ------------------------------------------------------------

/// One attribute column with its exact storage type.
#[derive(Clone, Debug)]
pub(crate) enum Column {
    Float(Vec<f32>),
    Int(Vec<i32>),
    Vector(Vec<Vec3>),
    Array(Vec<Vec<f32>>),
    VectorArray(Vec<Vec<Vec3>>),
    String(Vec<String>),
    Dict(Vec<BTreeMap<String, serde_json::Value>>),
    StringArray(Vec<Vec<String>>),
}

impl Column {
    pub(crate) fn take(table: &Attributes, name: &str) -> Option<Column> {
        if let Some(values) = table.floats.get(name) {
            return Some(Column::Float(values.clone()));
        }
        if let Some(values) = table.ints.get(name) {
            return Some(Column::Int(values.clone()));
        }
        if let Some(values) = table.vectors.get(name) {
            return Some(Column::Vector(values.clone()));
        }
        if let Some(values) = table.arrays.get(name) {
            return Some(Column::Array(values.clone()));
        }
        if let Some(values) = table.vector_arrays.get(name) {
            return Some(Column::VectorArray(values.clone()));
        }
        if let Some(values) = table.strings.get(name) {
            return Some(Column::String(values.clone()));
        }
        if let Some(values) = table.dicts.get(name) {
            return Some(Column::Dict(values.clone()));
        }
        if let Some(values) = table.string_arrays.get(name) {
            return Some(Column::StringArray(values.clone()));
        }
        None
    }

    /// Store this column under `name`, replacing any column of another type
    /// that already used the name.
    pub(crate) fn write(self, table: &mut Attributes, name: &str) {
        table.remove(name);
        match self {
            Column::Float(values) => {
                table.floats.insert(name.to_string(), values);
            }
            Column::Int(values) => {
                table.ints.insert(name.to_string(), values);
            }
            Column::Vector(values) => {
                table.vectors.insert(name.to_string(), values);
            }
            Column::Array(values) => {
                table.arrays.insert(name.to_string(), values);
            }
            Column::VectorArray(values) => {
                table.vector_arrays.insert(name.to_string(), values);
            }
            Column::String(values) => {
                table.strings.insert(name.to_string(), values);
            }
            Column::Dict(values) => {
                table.dicts.insert(name.to_string(), values);
            }
            Column::StringArray(values) => {
                table.string_arrays.insert(name.to_string(), values);
            }
        }
    }

    pub(crate) fn len(&self) -> usize {
        match self {
            Column::Float(values) => values.len(),
            Column::Int(values) => values.len(),
            Column::Vector(values) => values.len(),
            Column::Array(values) => values.len(),
            Column::VectorArray(values) => values.len(),
            Column::String(values) => values.len(),
            Column::Dict(values) => values.len(),
            Column::StringArray(values) => values.len(),
        }
    }

    /// Rebuild the column with `rows` rows, reading source row `map(i)` and
    /// filling missing rows with the type's zero value.
    fn remap(&self, rows: usize, map: &dyn Fn(usize) -> usize) -> Column {
        let pick = |i: usize| map(i);
        match self {
            Column::Float(values) => Column::Float(
                (0..rows)
                    .map(|i| values.get(pick(i)).copied().unwrap_or(0.0))
                    .collect(),
            ),
            Column::Int(values) => Column::Int(
                (0..rows)
                    .map(|i| values.get(pick(i)).copied().unwrap_or(0))
                    .collect(),
            ),
            Column::Vector(values) => Column::Vector(
                (0..rows)
                    .map(|i| values.get(pick(i)).copied().unwrap_or(Vec3::ZERO))
                    .collect(),
            ),
            Column::Array(values) => Column::Array(
                (0..rows)
                    .map(|i| values.get(pick(i)).cloned().unwrap_or_default())
                    .collect(),
            ),
            Column::VectorArray(values) => Column::VectorArray(
                (0..rows)
                    .map(|i| values.get(pick(i)).cloned().unwrap_or_default())
                    .collect(),
            ),
            Column::String(values) => Column::String(
                (0..rows)
                    .map(|i| values.get(pick(i)).cloned().unwrap_or_default())
                    .collect(),
            ),
            Column::Dict(values) => Column::Dict(
                (0..rows)
                    .map(|i| values.get(pick(i)).cloned().unwrap_or_default())
                    .collect(),
            ),
            Column::StringArray(values) => Column::StringArray(
                (0..rows)
                    .map(|i| values.get(pick(i)).cloned().unwrap_or_default())
                    .collect(),
            ),
        }
    }
}

/// Copy a named attribute out of a class table, falling back to the built-in
/// `Cd` (point colour) and `pscale` columns on the point class.
pub(crate) fn take_any(geo: &Geometry, class: usize, name: &str) -> Option<Column> {
    if let Some(column) = Column::take(class_table(geo, class), name) {
        return Some(column);
    }
    if class == POINT {
        if name == "Cd" {
            return Some(Column::Vector(geo.colors.clone()));
        }
        if name == "pscale" {
            return Some(Column::Float(geo.pscale.clone()));
        }
    }
    None
}

// ---- Attribute Create ---------------------------------------------------------

fn parse_floats(text: &str) -> Vec<f32> {
    text.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter_map(|token| token.trim().parse::<f32>().ok())
        .collect()
}

fn parse_vec3s(text: &str) -> Vec<Vec3> {
    let numbers = parse_floats(text);
    numbers
        .chunks_exact(3)
        .map(|chunk| Vec3::new(chunk[0], chunk[1], chunk[2]))
        .collect()
}

fn parse_strings(text: &str) -> Vec<String> {
    text.split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty())
        .collect()
}

fn parse_dict(text: &str) -> BTreeMap<String, serde_json::Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return BTreeMap::new();
    }
    if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(trimmed) {
        return map.into_iter().collect();
    }
    let mut dict = BTreeMap::new();
    for part in trimmed.split([',', ';', '\n']) {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        let value = value.trim();
        let parsed = if let Ok(number) = value.parse::<f64>() {
            serde_json::Value::from(number)
        } else if value.eq_ignore_ascii_case("true") {
            serde_json::Value::Bool(true)
        } else if value.eq_ignore_ascii_case("false") {
            serde_json::Value::Bool(false)
        } else {
            serde_json::Value::String(value.to_string())
        };
        dict.insert(key.to_string(), parsed);
    }
    dict
}

/// Attribute Create: write a constant of one type on a class, optionally
/// limited to a group. `kind` is 0 Float, 1 Vector, 2 Integer, 3 String,
/// 4 Dictionary, 5 Float array, 6 Vector array, 7 String array. `class` is
/// 0 Point, 1 Primitive, 2 Detail, 3 Vertex.
pub fn attribute_create(
    src: &Geometry,
    name: &str,
    kind: usize,
    value: f32,
    vec_value: Vec3,
    class: usize,
    text: &str,
    group: &str,
) -> Geometry {
    let mut out = src.clone();
    let name = name.trim();
    if name.is_empty() {
        return out;
    }
    let class = class.min(VERTEX);
    let rows = row_count(&out, class);
    if rows == 0 {
        return out;
    }
    let selected = row_mask(&out, class, group);
    let existing = Column::take(class_table(&out, class), name);
    let column = match kind {
        1 => {
            let mut values = match existing {
                Some(Column::Vector(values)) => values,
                _ => Vec::new(),
            };
            values.resize(rows, Vec3::ZERO);
            for row in 0..rows {
                if selected[row] {
                    values[row] = vec_value;
                }
            }
            Column::Vector(values)
        }
        2 => {
            let mut values = match existing {
                Some(Column::Int(values)) => values,
                _ => Vec::new(),
            };
            values.resize(rows, 0);
            let constant = value.round() as i32;
            for row in 0..rows {
                if selected[row] {
                    values[row] = constant;
                }
            }
            Column::Int(values)
        }
        3 => {
            let mut values = match existing {
                Some(Column::String(values)) => values,
                _ => Vec::new(),
            };
            values.resize(rows, String::new());
            for row in 0..rows {
                if selected[row] {
                    values[row] = text.to_string();
                }
            }
            Column::String(values)
        }
        4 => {
            let mut values = match existing {
                Some(Column::Dict(values)) => values,
                _ => Vec::new(),
            };
            values.resize_with(rows, BTreeMap::new);
            let constant = parse_dict(text);
            for row in 0..rows {
                if selected[row] {
                    values[row] = constant.clone();
                }
            }
            Column::Dict(values)
        }
        5 => {
            let mut values = match existing {
                Some(Column::Array(values)) => values,
                _ => Vec::new(),
            };
            values.resize_with(rows, Vec::new);
            let parsed = parse_floats(text);
            let constant = if parsed.is_empty() {
                vec![value]
            } else {
                parsed
            };
            for row in 0..rows {
                if selected[row] {
                    values[row] = constant.clone();
                }
            }
            Column::Array(values)
        }
        6 => {
            let mut values = match existing {
                Some(Column::VectorArray(values)) => values,
                _ => Vec::new(),
            };
            values.resize_with(rows, Vec::new);
            let parsed = parse_vec3s(text);
            let constant = if parsed.is_empty() {
                vec![vec_value]
            } else {
                parsed
            };
            for row in 0..rows {
                if selected[row] {
                    values[row] = constant.clone();
                }
            }
            Column::VectorArray(values)
        }
        7 => {
            let mut values = match existing {
                Some(Column::StringArray(values)) => values,
                _ => Vec::new(),
            };
            values.resize_with(rows, Vec::new);
            let constant = parse_strings(text);
            for row in 0..rows {
                if selected[row] {
                    values[row] = constant.clone();
                }
            }
            Column::StringArray(values)
        }
        _ => {
            let mut values = match existing {
                Some(Column::Float(values)) => values,
                _ => Vec::new(),
            };
            values.resize(rows, 0.0);
            for row in 0..rows {
                if selected[row] {
                    values[row] = value;
                }
            }
            Column::Float(values)
        }
    };
    column.write(class_table_mut(&mut out, class), name);
    out
}

// ---- Attribute Adjust ---------------------------------------------------------

fn adjust(value: f32, mode: usize, operand: f32) -> f32 {
    match mode.min(3) {
        0 => operand,
        1 => value + operand,
        2 => value * operand,
        _ => value - operand,
    }
}

/// Attribute Adjust: set, add, subtract or multiply a numeric attribute of any
/// class, limited to a group. Floats, vectors, integers, float arrays and
/// vector arrays are adjusted in place; strings, dictionaries and string
/// arrays are left unchanged with their type intact.
pub fn attribute_adjust(
    src: &Geometry,
    name: &str,
    mode: usize,
    value: f32,
    vec_value: Vec3,
    class: usize,
    group: &str,
) -> Geometry {
    let mut out = src.clone();
    let name = name.trim();
    if name.is_empty() {
        return out;
    }
    let class = class.min(VERTEX);
    let rows = row_count(&out, class);
    if rows == 0 {
        return out;
    }
    let selected = row_mask(&out, class, group);
    let Some(mut column) = Column::take(class_table(&out, class), name) else {
        return out;
    };
    match &mut column {
        Column::Float(values) => {
            values.resize(rows, 0.0);
            for row in 0..rows {
                if selected[row] {
                    values[row] = adjust(values[row], mode, value);
                }
            }
        }
        Column::Int(values) => {
            values.resize(rows, 0);
            let operand = value.round() as i32;
            for row in 0..rows {
                if selected[row] {
                    values[row] = match mode.min(3) {
                        0 => operand,
                        1 => values[row].saturating_add(operand),
                        2 => values[row].saturating_mul(operand),
                        _ => values[row].saturating_sub(operand),
                    };
                }
            }
        }
        Column::Vector(values) => {
            values.resize(rows, Vec3::ZERO);
            for row in 0..rows {
                if selected[row] {
                    let current = values[row];
                    values[row] = match mode.min(3) {
                        0 => vec_value,
                        1 => current + vec_value,
                        2 => current * vec_value,
                        _ => current - vec_value,
                    };
                }
            }
        }
        Column::Array(values) => {
            values.resize_with(rows, Vec::new);
            for row in 0..rows {
                if selected[row] {
                    for element in &mut values[row] {
                        *element = adjust(*element, mode, value);
                    }
                }
            }
        }
        Column::VectorArray(values) => {
            values.resize_with(rows, Vec::new);
            for row in 0..rows {
                if selected[row] {
                    for element in &mut values[row] {
                        let current = *element;
                        *element = match mode.min(3) {
                            0 => vec_value,
                            1 => current + vec_value,
                            2 => current * vec_value,
                            _ => current - vec_value,
                        };
                    }
                }
            }
        }
        Column::String(_) | Column::Dict(_) | Column::StringArray(_) => {}
    }
    column.write(class_table_mut(&mut out, class), name);
    out
}

// ---- Attribute Copy -----------------------------------------------------------

/// Attribute Copy: copy one attribute, with its exact type, from `from` in
/// `from_class` to `to` in `to_class`. Missing source rows repeat the last
/// source row (detail repeats its single row). Built-in `Cd` and `pscale`
/// participate on the point class.
pub fn attribute_copy(
    target: &Geometry,
    source: &Geometry,
    from: &str,
    to: &str,
    from_class: usize,
    to_class: usize,
) -> Geometry {
    let mut out = target.clone();
    let (from, to) = (from.trim(), to.trim());
    if from.is_empty() || to.is_empty() {
        return out;
    }
    let from_class = from_class.min(VERTEX);
    let to_class = to_class.min(VERTEX);
    if from == to && from_class == to_class {
        return out;
    }
    let Some(column) = take_any(source, from_class, from) else {
        return out;
    };
    let dest_rows = row_count(&out, to_class);
    let source_rows = column.len();
    if dest_rows == 0 {
        return out;
    }
    let last = source_rows.saturating_sub(1);
    let remapped = if source_rows == 0 {
        column.remap(dest_rows, &|_| 0)
    } else if from_class == POINT && to_class == VERTEX {
        column.remap(dest_rows, &|row| {
            out.indices
                .get(row)
                .map(|index| *index as usize)
                .filter(|index| *index < source_rows)
                .unwrap_or(row.min(last))
        })
    } else if from_class == PRIM && to_class == VERTEX {
        column.remap(dest_rows, &|row| (row / 3).min(last))
    } else if from_class == VERTEX && to_class == PRIM {
        column.remap(dest_rows, &|row| (row * 3).min(last))
    } else if from_class == POINT && to_class == PRIM {
        column.remap(dest_rows, &|row| {
            out.prim_storage_rows(row)
                .and_then(|rows| rows.first().copied())
                .or_else(|| out.indices.get(row * 3).map(|index| *index as usize))
                .filter(|index| *index < source_rows)
                .unwrap_or(row.min(last))
        })
    } else if from_class == DETAIL {
        column.remap(dest_rows, &|_| 0)
    } else {
        column.remap(dest_rows, &|row| row.min(last))
    };
    match (to_class, to, remapped) {
        (POINT, "Cd", Column::Vector(mut values)) => {
            let points = out.point_count();
            values.resize(points, Vec3::ONE);
            out.colors = values;
        }
        (POINT, "pscale", Column::Float(mut values)) => {
            let points = out.point_count();
            values.resize(points, 1.0);
            out.pscale = values;
        }
        (_, _, column) => column.write(class_table_mut(&mut out, to_class), to),
    }
    out
}

// ---- Attribute Transfer -------------------------------------------------------

/// One sample of a transferred attribute, ready to be blended.
#[derive(Clone)]
enum Plan {
    /// Keep the target's old value (or the fallback source row when the target
    /// has no column of this type).
    Keep,
    Copy(usize),
    Blend(Vec<(usize, f32)>),
}

trait RowValue: Clone + Default {
    fn blend(values: &[(Self, f32)]) -> Self;
}

impl RowValue for f32 {
    fn blend(values: &[(Self, f32)]) -> Self {
        let total: f32 = values.iter().map(|(_, weight)| *weight).sum();
        if total <= 1e-12 {
            return 0.0;
        }
        values
            .iter()
            .map(|(value, weight)| value * weight)
            .sum::<f32>()
            / total
    }
}

impl RowValue for i32 {
    fn blend(values: &[(Self, f32)]) -> Self {
        RowValue::blend(
            &values
                .iter()
                .map(|(value, weight)| (*value as f32, *weight))
                .collect::<Vec<_>>(),
        )
        .round() as i32
    }
}

impl RowValue for Vec3 {
    fn blend(values: &[(Self, f32)]) -> Self {
        let total: f32 = values.iter().map(|(_, weight)| *weight).sum();
        if total <= 1e-12 {
            return Vec3::ZERO;
        }
        let mut sum = Vec3::ZERO;
        for (value, weight) in values {
            sum += *value * *weight;
        }
        sum / total
    }
}

impl RowValue for Vec<f32> {
    fn blend(values: &[(Self, f32)]) -> Self {
        let total: f32 = values.iter().map(|(_, weight)| *weight).sum();
        if total <= 1e-12 {
            return Vec::new();
        }
        let longest = values.iter().map(|(row, _)| row.len()).max().unwrap_or(0);
        let mut out = vec![0.0; longest];
        for index in 0..longest {
            let mut weight_sum = 0.0;
            for (row, weight) in values {
                if let Some(element) = row.get(index) {
                    out[index] += element * *weight;
                    weight_sum += *weight;
                }
            }
            if weight_sum > 1e-12 {
                out[index] /= weight_sum;
            }
        }
        out
    }
}

impl RowValue for Vec<Vec3> {
    fn blend(values: &[(Self, f32)]) -> Self {
        let total: f32 = values.iter().map(|(_, weight)| *weight).sum();
        if total <= 1e-12 {
            return Vec::new();
        }
        let longest = values.iter().map(|(row, _)| row.len()).max().unwrap_or(0);
        let mut out = vec![Vec3::ZERO; longest];
        for index in 0..longest {
            let mut weight_sum = 0.0;
            for (row, weight) in values {
                if let Some(element) = row.get(index) {
                    out[index] += *element * *weight;
                    weight_sum += *weight;
                }
            }
            if weight_sum > 1e-12 {
                out[index] /= weight_sum;
            }
        }
        out
    }
}

fn strongest<T: Clone>(values: &[(T, f32)]) -> Option<T> {
    let mut best: Option<&(T, f32)> = None;
    for item in values {
        if best.is_none_or(|current| item.1 > current.1) {
            best = Some(item);
        }
    }
    best.map(|(value, _)| value.clone())
}

impl RowValue for String {
    fn blend(values: &[(Self, f32)]) -> Self {
        strongest(values).unwrap_or_default()
    }
}

impl RowValue for BTreeMap<String, serde_json::Value> {
    fn blend(values: &[(Self, f32)]) -> Self {
        strongest(values).unwrap_or_default()
    }
}

impl RowValue for Vec<String> {
    fn blend(values: &[(Self, f32)]) -> Self {
        strongest(values).unwrap_or_default()
    }
}

fn apply_plans<C: RowValue>(
    source: &[C],
    old: Option<&[C]>,
    rows: usize,
    plans: &[Plan],
    fallbacks: &[Option<usize>],
) -> Vec<C> {
    let mut out = Vec::with_capacity(rows);
    for row in 0..rows {
        let value = match plans.get(row).unwrap_or(&Plan::Keep) {
            Plan::Keep => {
                if let Some(value) = old.and_then(|values| values.get(row)) {
                    value.clone()
                } else if let Some(Some(index)) = fallbacks.get(row) {
                    source.get(*index).cloned().unwrap_or_default()
                } else {
                    C::default()
                }
            }
            Plan::Copy(index) => source.get(*index).cloned().unwrap_or_default(),
            Plan::Blend(items) => {
                let samples: Vec<(C, f32)> = items
                    .iter()
                    .filter_map(|(index, weight)| {
                        source.get(*index).map(|value| (value.clone(), *weight))
                    })
                    .collect();
                if samples.is_empty() {
                    old.and_then(|values| values.get(row).cloned())
                        .unwrap_or_default()
                } else {
                    C::blend(&samples)
                }
            }
        };
        out.push(value);
    }
    out
}

fn resolve_transfer(
    source: &Column,
    old: Option<&Column>,
    rows: usize,
    plans: &[Plan],
    fallbacks: &[Option<usize>],
) -> Column {
    macro_rules! variant {
        ($variant:ident, $values:expr) => {{
            let old_slice = match old {
                Some(Column::$variant(values)) => Some(values.as_slice()),
                _ => None,
            };
            Column::$variant(apply_plans($values, old_slice, rows, plans, fallbacks))
        }};
    }
    match source {
        Column::Float(values) => variant!(Float, values),
        Column::Int(values) => variant!(Int, values),
        Column::Vector(values) => variant!(Vector, values),
        Column::Array(values) => variant!(Array, values),
        Column::VectorArray(values) => variant!(VectorArray, values),
        Column::String(values) => variant!(String, values),
        Column::Dict(values) => variant!(Dict, values),
        Column::StringArray(values) => variant!(StringArray, values),
    }
}

fn closest_on_triangle(point: Vec3, a: Vec3, b: Vec3, c: Vec3) -> (f32, [f32; 3]) {
    let ab = b - a;
    let ac = c - a;
    let ap = point - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (point.distance_squared(a), [1.0, 0.0, 0.0]);
    }
    let bp = point - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (point.distance_squared(b), [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = a + ab * v;
        return (point.distance_squared(q), [1.0 - v, v, 0.0]);
    }
    let cp = point - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (point.distance_squared(c), [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = a + ac * w;
        return (point.distance_squared(q), [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let q = b + (c - b) * w;
        return (point.distance_squared(q), [0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = a + ab * v + ac * w;
    (point.distance_squared(q), [1.0 - v - w, v, w])
}

/// Triangle centroid positions for every primitive storage row.
fn prim_positions(geo: &Geometry) -> Vec<Vec3> {
    let rows = row_count(geo, PRIM);
    (0..rows)
        .map(|row| {
            if row >= geo.tri_count() {
                return Vec3::ZERO;
            }
            let tri = &geo.indices[row * 3..row * 3 + 3];
            let mut sum = Vec3::ZERO;
            let mut count = 0.0;
            for index in tri {
                if let Some(position) = geo.positions.get(*index as usize) {
                    sum += *position;
                    count += 1.0;
                }
            }
            if count > 0.0 { sum / count } else { Vec3::ZERO }
        })
        .collect()
}

/// A representative position for each row of a class, used to look up the
/// source geometry.
pub(crate) fn row_positions(geo: &Geometry, class: usize) -> Vec<Vec3> {
    let rows = row_count(geo, class);
    match class {
        POINT => (0..rows)
            .map(|row| geo.positions.get(row).copied().unwrap_or(Vec3::ZERO))
            .collect(),
        PRIM => prim_positions(geo),
        DETAIL => {
            let center = if geo.positions.is_empty() {
                Vec3::ZERO
            } else {
                geo.positions.iter().copied().sum::<Vec3>() / geo.positions.len() as f32
            };
            vec![center; rows]
        }
        VERTEX => (0..rows)
            .map(|corner| {
                geo.indices
                    .get(corner)
                    .and_then(|index| geo.positions.get(*index as usize).copied())
                    .unwrap_or(Vec3::ZERO)
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn nearest_point(source: &Geometry, position: Vec3) -> (Option<usize>, f32) {
    let mut best = f32::INFINITY;
    let mut nearest = None;
    for (index, candidate) in source.positions.iter().enumerate() {
        let squared = position.distance_squared(*candidate);
        if squared < best {
            best = squared;
            nearest = Some(index);
        }
    }
    (nearest, best.sqrt())
}

struct SurfaceHit {
    distance: f32,
    vertices: [usize; 3],
    barycentric: [f32; 3],
}

fn nearest_surface(source: &Geometry, position: Vec3) -> Option<SurfaceHit> {
    let points = source.positions.len();
    let mut best = f32::INFINITY;
    let mut hit = None;
    for tri in source.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= points || b >= points || c >= points {
            continue;
        }
        let (squared, barycentric) = closest_on_triangle(
            position,
            source.positions[a],
            source.positions[b],
            source.positions[c],
        );
        if squared < best {
            best = squared;
            hit = Some(SurfaceHit {
                distance: squared.sqrt(),
                vertices: [a, b, c],
                barycentric,
            });
        }
    }
    hit
}

/// Attribute Transfer: copy `name` from the point attributes of `source` onto
/// a class of `target`. `mode` 0 is nearest point, 1 nearest surface (barycentric
/// blend for numeric types) and 2 by distance with a falloff `(1 - d/distance)^falloff`
/// (falloff <= 0 acts as 1, distance <= 0 is unlimited). Non-numeric values pick
/// the nearest or strongest sample and keep their type.
pub fn attribute_transfer(
    target: &Geometry,
    source: &Geometry,
    name: &str,
    mode: usize,
    distance: f32,
    falloff: f32,
    class: usize,
) -> Geometry {
    let mut out = target.clone();
    let name = name.trim();
    if name.is_empty() || target.is_empty() || source.is_empty() {
        return out;
    }
    let class = class.min(VERTEX);
    let rows = row_count(&out, class);
    if rows == 0 {
        return out;
    }
    let Some(column) = take_any(source, POINT, name) else {
        return out;
    };
    if rows.saturating_mul(source.point_count()) > 16_000_000 {
        return out;
    }
    let old = take_any(&out, class, name);
    let positions = row_positions(&out, class);
    let limit = distance.max(0.0);
    let exponent = if falloff <= 0.0 { 1.0 } else { falloff };
    let mut plans = vec![Plan::Keep; rows];
    let mut fallbacks: Vec<Option<usize>> = vec![None; rows];

    for row in 0..rows {
        let position = positions.get(row).copied().unwrap_or(Vec3::ZERO);
        match mode {
            1 => match nearest_surface(source, position) {
                Some(hit) => {
                    let corner = (0..3)
                        .max_by(|a, b| {
                            hit.barycentric[*a]
                                .partial_cmp(&hit.barycentric[*b])
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .unwrap_or(0);
                    let vertex = hit.vertices[corner];
                    if limit <= 0.0 || hit.distance <= limit {
                        let samples: Vec<(usize, f32)> = hit
                            .vertices
                            .iter()
                            .zip(hit.barycentric.iter())
                            .filter(|(_, weight)| **weight > 1e-6)
                            .map(|(index, weight)| (*index, *weight))
                            .collect();
                        plans[row] = if samples.is_empty() {
                            Plan::Copy(vertex)
                        } else {
                            Plan::Blend(samples)
                        };
                    }
                }
                None => {
                    let (nearest, point_distance) = nearest_point(source, position);
                    if let Some(index) = nearest {
                        if limit <= 0.0 || point_distance <= limit {
                            plans[row] = Plan::Copy(index);
                        }
                    }
                }
            },
            2 if limit > 0.0 => {
                let (nearest, _) = nearest_point(source, position);
                fallbacks[row] = nearest;
                let mut samples: Vec<(usize, f32)> = Vec::new();
                let mut total = 0.0;
                for (index, candidate) in source.positions.iter().enumerate() {
                    let d = position.distance(*candidate);
                    if d <= limit {
                        let weight = (1.0 - d / limit).max(0.0).powf(exponent);
                        if weight > 1e-9 {
                            samples.push((index, weight));
                            total += weight;
                        }
                    }
                }
                if total > 1e-9 {
                    plans[row] = Plan::Blend(samples);
                }
            }
            _ => {
                let (nearest, point_distance) = nearest_point(source, position);
                if let Some(index) = nearest {
                    if limit <= 0.0 || point_distance <= limit {
                        plans[row] = Plan::Copy(index);
                    }
                }
            }
        }
    }

    let resolved = resolve_transfer(&column, old.as_ref(), rows, &plans, &fallbacks);
    resolved.write(class_table_mut(&mut out, class), name);
    out
}

/// Attribute Transfer by UV: copy a point attribute from `source` onto a class
/// of `target` by matching UV coordinates. Each target row's 2D coordinate is
/// matched to the closest point of the source triangles in UV space and the
/// source attribute is barycentric-blended from that triangle's three point
/// values, so fractional UVs interpolate instead of snapping to a vertex.
pub fn attribute_transfer_by_uv(
    target: &Geometry,
    source: &Geometry,
    name: &str,
    out_name: &str,
    uv: &str,
    source_uv: &str,
    class: usize,
) -> Geometry {
    let target_points = point_coords(target, &CoordKind::Vector(uv.to_string()));
    let source_name = if source_uv.trim().is_empty() {
        uv
    } else {
        source_uv
    };
    let source_points = point_coords(source, &CoordKind::Vector(source_name.to_string()));
    transfer_by_coords(
        target,
        source,
        name,
        out_name,
        class,
        "Attribute Transfer by UV",
        target_points,
        source_points,
        &format!("UV attribute `{}`", uv.trim()),
        &format!("UV attribute `{source_name}`"),
    )
}

/// Attribute Transfer by Parameter: the same barycentric transfer in a surface
/// parameter space given by two float point attributes (`u` and `v` by
/// default), as written by the NURBS and Bezier tessellator.
pub fn attribute_transfer_by_parameter(
    target: &Geometry,
    source: &Geometry,
    name: &str,
    out_name: &str,
    u_attr: &str,
    v_attr: &str,
    class: usize,
) -> Geometry {
    let target_points = point_coords(
        target,
        &CoordKind::Pair(u_attr.to_string(), v_attr.to_string()),
    );
    let source_points = point_coords(
        source,
        &CoordKind::Pair(u_attr.to_string(), v_attr.to_string()),
    );
    transfer_by_coords(
        target,
        source,
        name,
        out_name,
        class,
        "Attribute Transfer",
        target_points,
        source_points,
        &format!(
            "parameter attributes `{}`/`{}`",
            u_attr.trim(),
            v_attr.trim()
        ),
        &format!(
            "parameter attributes `{}`/`{}`",
            u_attr.trim(),
            v_attr.trim()
        ),
    )
}

enum CoordKind {
    Vector(String),
    Pair(String, String),
}

fn point_coords(geo: &Geometry, kind: &CoordKind) -> Option<Vec<Vec2>> {
    match kind {
        CoordKind::Vector(name) => {
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            let column = geo.attributes.vectors.get(name)?;
            Some(
                (0..geo.point_count())
                    .map(|row| {
                        column
                            .get(row)
                            .map(|value| Vec2::new(value.x, value.y))
                            .unwrap_or(Vec2::ZERO)
                    })
                    .collect(),
            )
        }
        CoordKind::Pair(u, v) => {
            let u = u.trim();
            let v = v.trim();
            if u.is_empty() || v.is_empty() {
                return None;
            }
            let u_column = geo.attributes.floats.get(u)?;
            let v_column = geo.attributes.floats.get(v)?;
            Some(
                (0..geo.point_count())
                    .map(|row| {
                        Vec2::new(
                            u_column.get(row).copied().unwrap_or(0.0),
                            v_column.get(row).copied().unwrap_or(0.0),
                        )
                    })
                    .collect(),
            )
        }
    }
}

/// One 2D coordinate per row of a class: points use their own coordinate,
/// vertices their corner point's, triangles the average of their three corners
/// and detail the average of every point.
fn row_coords(geo: &Geometry, class: usize, coords: &[Vec2]) -> Vec<Option<Vec2>> {
    let rows = row_count(geo, class);
    let point = |index: u32| coords.get(index as usize).copied();
    match class {
        POINT => (0..rows).map(|row| point(row as u32)).collect(),
        VERTEX => (0..rows)
            .map(|corner| geo.indices.get(corner).and_then(|index| point(*index)))
            .collect(),
        PRIM => (0..rows)
            .map(|row| {
                if row >= geo.tri_count() {
                    return None;
                }
                let tri = &geo.indices[row * 3..row * 3 + 3];
                let mut sum = Vec2::ZERO;
                let mut count = 0.0;
                for index in tri {
                    if let Some(coord) = point(*index) {
                        sum += coord;
                        count += 1.0;
                    }
                }
                (count > 0.0).then(|| sum / count)
            })
            .collect(),
        DETAIL => {
            let mut sum = Vec2::ZERO;
            let mut count = 0.0;
            for coord in coords {
                sum += *coord;
                count += 1.0;
            }
            let average = (count > 0.0).then(|| sum / count);
            vec![average; rows]
        }
        _ => Vec::new(),
    }
}

/// Barycentric weights of the point of the 2D triangle closest to `p`.
fn closest_bary_2d(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> Option<[f32; 3]> {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return Some([1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return Some([0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return Some([1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return Some([0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return Some([1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return Some([0.0, 1.0 - w, w]);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    if !v.is_finite() || !w.is_finite() {
        return None;
    }
    Some([1.0 - v - w, v, w])
}

#[allow(clippy::too_many_arguments)]
fn transfer_by_coords(
    target: &Geometry,
    source: &Geometry,
    name: &str,
    out_name: &str,
    class: usize,
    label: &str,
    target_points: Option<Vec<Vec2>>,
    source_points: Option<Vec<Vec2>>,
    target_kind: &str,
    source_kind: &str,
) -> Geometry {
    let mut out = target.clone();
    let name = name.trim();
    let class = class.min(VERTEX);
    if name.is_empty() {
        crate::cook::warn_current(format!("{label}: name the attribute to transfer."));
        return out;
    }
    if target.is_empty() || source.is_empty() {
        return out;
    }
    let Some(target_points) = target_points else {
        crate::cook::warn_current(format!(
            "{label}: target has no {target_kind}; nothing was transferred."
        ));
        return out;
    };
    let Some(source_points) = source_points else {
        crate::cook::warn_current(format!(
            "{label}: source has no {source_kind}; nothing was transferred."
        ));
        return out;
    };
    let rows = row_count(target, class);
    if rows == 0 {
        return out;
    }
    let Some(column) = take_any(source, POINT, name) else {
        crate::cook::warn_current(format!(
            "{label}: source attribute `{name}` was not found; nothing was transferred."
        ));
        return out;
    };
    let triangles: Vec<[usize; 3]> = source
        .indices
        .chunks_exact(3)
        .filter(|tri| {
            tri.iter()
                .all(|index| (*index as usize) < source_points.len())
        })
        .map(|tri| [tri[0] as usize, tri[1] as usize, tri[2] as usize])
        .collect();
    if triangles.is_empty() {
        crate::cook::warn_current(format!(
            "{label}: source has no polygons to interpolate across; nothing was transferred."
        ));
        return out;
    }
    let row_points = row_coords(target, class, &target_points);
    let old = take_any(&out, class, name);
    let mut plans = vec![Plan::Keep; rows];
    let fallbacks: Vec<Option<usize>> = vec![None; rows];
    for row in 0..rows {
        let Some(point) = row_points.get(row).copied().flatten() else {
            continue;
        };
        let mut best = f32::INFINITY;
        let mut best_weights = [1.0_f32, 0.0, 0.0];
        let mut best_vertices = [0_usize; 3];
        for tri in &triangles {
            let a = source_points[tri[0]];
            let b = source_points[tri[1]];
            let c = source_points[tri[2]];
            let Some(weights) = closest_bary_2d(point, a, b, c) else {
                continue;
            };
            let q = a * weights[0] + b * weights[1] + c * weights[2];
            let distance = point.distance_squared(q);
            if distance < best - 1e-12 {
                best = distance;
                best_weights = weights;
                best_vertices = *tri;
            }
        }
        if !best.is_finite() {
            continue;
        }
        let samples: Vec<(usize, f32)> = best_vertices
            .iter()
            .zip(best_weights.iter())
            .filter(|(_, weight)| **weight > 1e-6)
            .map(|(vertex, weight)| (*vertex, *weight))
            .collect();
        plans[row] = match samples.len() {
            0 => Plan::Copy(best_vertices[0]),
            1 => Plan::Copy(samples[0].0),
            _ => Plan::Blend(samples),
        };
    }
    let resolved = resolve_transfer(&column, old.as_ref(), rows, &plans, &fallbacks);
    let write_name = if out_name.trim().is_empty() {
        name
    } else {
        out_name.trim()
    };
    let description = class_table(source, POINT).meta_of(name).description;
    resolved.write(class_table_mut(&mut out, class), write_name);
    if !description.is_empty() {
        class_table_mut(&mut out, class).set_description(write_name, &description);
    }
    out
}

// ---- Attribute Promote --------------------------------------------------------

fn aggregate_numbers(values: &[f32], method: usize) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    match method.min(4) {
        1 => values.iter().copied().fold(f32::INFINITY, f32::min),
        2 => values.iter().copied().fold(f32::NEG_INFINITY, f32::max),
        3 => values.iter().sum(),
        4 => values[0],
        _ => values.iter().sum::<f32>() / values.len() as f32,
    }
}

fn aggregate_ints(values: &[i32], method: usize) -> i32 {
    if values.is_empty() {
        return 0;
    }
    match method.min(4) {
        1 => values.iter().copied().fold(i32::MAX, i32::min),
        2 => values.iter().copied().fold(i32::MIN, i32::max),
        3 => values
            .iter()
            .fold(0_i64, |sum, value| sum + *value as i64)
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        4 => values[0],
        _ => {
            let sum: f64 = values.iter().map(|value| *value as f64).sum();
            (sum / values.len() as f64).round() as i32
        }
    }
}

fn pick_common<T: Clone + PartialEq>(values: &[T], method: usize) -> T
where
    T: Default,
{
    if values.is_empty() {
        return T::default();
    }
    if method.min(4) == 4 {
        return values[0].clone();
    }
    let mut best = &values[0];
    let mut best_count = 0usize;
    for candidate in values {
        let count = values.iter().filter(|other| *other == candidate).count();
        if count > best_count {
            best_count = count;
            best = candidate;
        }
    }
    best.clone()
}

impl Column {
    fn aggregate(&self, groups: &[Vec<usize>], method: usize) -> Column {
        let method = method.min(4);
        match self {
            Column::Float(values) => Column::Float(
                groups
                    .iter()
                    .map(|group| {
                        let samples: Vec<f32> = group
                            .iter()
                            .filter_map(|index| values.get(*index).copied())
                            .collect();
                        aggregate_numbers(&samples, method)
                    })
                    .collect(),
            ),
            Column::Int(values) => Column::Int(
                groups
                    .iter()
                    .map(|group| {
                        let samples: Vec<i32> = group
                            .iter()
                            .filter_map(|index| values.get(*index).copied())
                            .collect();
                        aggregate_ints(&samples, method)
                    })
                    .collect(),
            ),
            Column::Vector(values) => Column::Vector(
                groups
                    .iter()
                    .map(|group| {
                        let mut result = Vec3::ZERO;
                        for component in 0..3 {
                            let samples: Vec<f32> = group
                                .iter()
                                .filter_map(|index| values.get(*index))
                                .map(|value| value[component])
                                .collect();
                            result[component] = aggregate_numbers(&samples, method);
                        }
                        result
                    })
                    .collect(),
            ),
            Column::Array(values) => Column::Array(
                groups
                    .iter()
                    .map(|group| {
                        let rows: Vec<&Vec<f32>> = group
                            .iter()
                            .filter_map(|index| values.get(*index))
                            .collect();
                        let longest = rows.iter().map(|row| row.len()).max().unwrap_or(0);
                        let mut result = vec![0.0; longest];
                        for position in 0..longest {
                            let samples: Vec<f32> = rows
                                .iter()
                                .filter_map(|row| row.get(position).copied())
                                .collect();
                            result[position] = aggregate_numbers(&samples, method);
                        }
                        result
                    })
                    .collect(),
            ),
            Column::VectorArray(values) => Column::VectorArray(
                groups
                    .iter()
                    .map(|group| {
                        let rows: Vec<&Vec<Vec3>> = group
                            .iter()
                            .filter_map(|index| values.get(*index))
                            .collect();
                        let longest = rows.iter().map(|row| row.len()).max().unwrap_or(0);
                        let mut result = vec![Vec3::ZERO; longest];
                        for position in 0..longest {
                            for component in 0..3 {
                                let samples: Vec<f32> = rows
                                    .iter()
                                    .filter_map(|row| row.get(position))
                                    .map(|value| value[component])
                                    .collect();
                                result[position][component] = aggregate_numbers(&samples, method);
                            }
                        }
                        result
                    })
                    .collect(),
            ),
            Column::String(values) => Column::String(
                groups
                    .iter()
                    .map(|group| {
                        let samples: Vec<String> = group
                            .iter()
                            .filter_map(|index| values.get(*index).cloned())
                            .collect();
                        pick_common(&samples, method)
                    })
                    .collect(),
            ),
            Column::Dict(values) => Column::Dict(
                groups
                    .iter()
                    .map(|group| {
                        let samples: Vec<BTreeMap<String, serde_json::Value>> = group
                            .iter()
                            .filter_map(|index| values.get(*index).cloned())
                            .collect();
                        pick_common(&samples, method)
                    })
                    .collect(),
            ),
            Column::StringArray(values) => Column::StringArray(
                groups
                    .iter()
                    .map(|group| {
                        let samples: Vec<Vec<String>> = group
                            .iter()
                            .filter_map(|index| values.get(*index).cloned())
                            .collect();
                        pick_common(&samples, method)
                    })
                    .collect(),
            ),
        }
    }
}

/// Source rows that feed each destination row when promoting from one class to
/// another. Same-class promotion copies each row; point/primitive/vertex
/// mappings follow mesh connectivity; detail reads or feeds every row.
fn promotion_sources(geo: &Geometry, from_class: usize, to_class: usize) -> Vec<Vec<usize>> {
    let from_rows = row_count(geo, from_class);
    let to_rows = row_count(geo, to_class);
    let mut groups = vec![Vec::new(); to_rows];
    if from_rows == 0 || to_rows == 0 {
        return groups;
    }
    if from_class == to_class {
        for (row, group) in groups.iter_mut().enumerate() {
            group.push(row.min(from_rows - 1));
        }
        return groups;
    }
    match (from_class, to_class) {
        (DETAIL, _) => {
            for group in &mut groups {
                group.push(0);
            }
        }
        (_, DETAIL) => {
            groups[0] = (0..from_rows).collect();
        }
        (POINT, PRIM) => {
            for prim in 0..to_rows.min(geo.tri_count()) {
                if let Some(rows) = geo.prim_storage_rows(prim) {
                    for row in rows {
                        if row < to_rows && (row as usize) < geo.tri_count() {
                            for corner in 0..3 {
                                if let Some(index) = geo.indices.get(row * 3 + corner) {
                                    let point = *index as usize;
                                    if point < from_rows && !groups[row].contains(&point) {
                                        groups[row].push(point);
                                    }
                                }
                            }
                        }
                    }
                } else {
                    for corner in 0..3 {
                        if let Some(index) = geo.indices.get(prim * 3 + corner) {
                            let point = *index as usize;
                            if point < from_rows && !groups[prim].contains(&point) {
                                groups[prim].push(point);
                            }
                        }
                    }
                }
            }
        }
        (PRIM, POINT) => {
            for prim in 0..from_rows.min(geo.tri_count()) {
                for corner in 0..3 {
                    if let Some(index) = geo.indices.get(prim * 3 + corner) {
                        let point = *index as usize;
                        if point < to_rows && !groups[point].contains(&prim) {
                            groups[point].push(prim);
                        }
                    }
                }
            }
        }
        (POINT, VERTEX) => {
            for corner in 0..to_rows.min(geo.indices.len()) {
                let point = geo.indices[corner] as usize;
                if point < from_rows {
                    groups[corner].push(point);
                }
            }
        }
        (VERTEX, POINT) => {
            for corner in 0..from_rows.min(geo.indices.len()) {
                let point = geo.indices[corner] as usize;
                if point < to_rows && !groups[point].contains(&corner) {
                    groups[point].push(corner);
                }
            }
        }
        (PRIM, VERTEX) => {
            for (corner, group) in groups.iter_mut().enumerate() {
                let prim = (corner / 3).min(from_rows - 1);
                group.push(prim);
            }
        }
        (VERTEX, PRIM) => {
            for (prim, group) in groups.iter_mut().enumerate() {
                for corner in prim * 3..(prim * 3 + 3).min(from_rows) {
                    group.push(corner);
                }
            }
        }
        _ => {
            for (row, group) in groups.iter_mut().enumerate() {
                group.push(row.min(from_rows - 1));
            }
        }
    }
    groups
}

/// Attribute Promote: move or copy an attribute between point, primitive,
/// detail and vertex classes. `method` is 0 average, 1 min, 2 max, 3 sum and
/// 4 first/pick. Numeric values aggregate; strings, dictionaries, string
/// arrays and string array attributes pick the most common value (method 4
/// picks the first). `name` is removed only when `to_name == name` and the
/// class changes.
pub fn attribute_promote(
    src: &Geometry,
    name: &str,
    to_name: &str,
    from_class: usize,
    to_class: usize,
    method: usize,
) -> Geometry {
    let mut out = src.clone();
    let (name, to_name) = (name.trim(), to_name.trim());
    if name.is_empty() || to_name.is_empty() {
        return out;
    }
    let from_class = from_class.min(VERTEX);
    let to_class = to_class.min(VERTEX);
    let Some(column) = take_any(&out, from_class, name) else {
        return out;
    };
    let sources = promotion_sources(&out, from_class, to_class);
    let promoted = column.aggregate(&sources, method);
    if from_class != to_class && name == to_name {
        class_table_mut(&mut out, from_class).remove(name);
    }
    if row_count(&out, to_class) > 0 {
        promoted.write(class_table_mut(&mut out, to_class), to_name);
    }
    out
}

// ---- Attribute Blur -----------------------------------------------------------

fn triangle_points(geo: &Geometry, prim: usize) -> Option<[usize; 3]> {
    let tri = geo.indices.get(prim * 3..prim * 3 + 3)?;
    let points = geo.positions.len();
    let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
    (a < points && b < points && c < points).then_some([a, b, c])
}

fn rep_adjacency(geo: &Geometry, reps: &[u32]) -> HashMap<u32, Vec<u32>> {
    let mut adjacency: HashMap<u32, Vec<u32>> = HashMap::new();
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= reps.len()) {
            continue;
        }
        let points = [
            reps[tri[0] as usize],
            reps[tri[1] as usize],
            reps[tri[2] as usize],
        ];
        for edge in 0..3 {
            let a = points[edge];
            let b = points[(edge + 1) % 3];
            if a != b {
                adjacency.entry(a).or_default().push(b);
                adjacency.entry(b).or_default().push(a);
            }
        }
    }
    for list in adjacency.values_mut() {
        list.sort_unstable();
        list.dedup();
    }
    adjacency
}

/// Neighbour rows for the blur: mesh adjacency across welded positions, so
/// flat-shaded generators with split points still blur across their seams.
/// Detail has no neighbours.
fn blur_neighbours(geo: &Geometry, class: usize) -> Vec<Vec<usize>> {
    let rows = row_count(geo, class);
    let mut neighbours = vec![Vec::new(); rows];
    if rows == 0 || class == DETAIL {
        return neighbours;
    }
    let reps = weld(geo, 1e-5);
    let point_rows = geo.point_count();
    match class {
        POINT => {
            let adjacency = rep_adjacency(geo, &reps);
            let mut by_rep: HashMap<u32, Vec<usize>> = HashMap::new();
            for row in 0..rows {
                let rep = reps.get(row).copied().unwrap_or(row as u32);
                by_rep.entry(rep).or_default().push(row);
            }
            for (row, list) in neighbours.iter_mut().enumerate() {
                let rep = reps.get(row).copied().unwrap_or(row as u32);
                if let Some(others) = adjacency.get(&rep) {
                    for other in others {
                        if let Some(members) = by_rep.get(other) {
                            for member in members {
                                if *member != row {
                                    list.push(*member);
                                }
                            }
                        }
                    }
                }
            }
        }
        PRIM => {
            let mut by_edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
            for prim in 0..rows.min(geo.tri_count()) {
                let Some(points) = triangle_points(geo, prim) else {
                    continue;
                };
                let welded = [reps[points[0]], reps[points[1]], reps[points[2]]];
                for edge in 0..3 {
                    let a = welded[edge];
                    let b = welded[(edge + 1) % 3];
                    if a == b {
                        continue;
                    }
                    let key = if a < b { (a, b) } else { (b, a) };
                    by_edge.entry(key).or_default().push(prim);
                }
            }
            for members in by_edge.values() {
                for &a in members {
                    for &b in members {
                        if a != b && !neighbours[a].contains(&b) {
                            neighbours[a].push(b);
                        }
                    }
                }
            }
        }
        VERTEX => {
            let adjacency = rep_adjacency(geo, &reps);
            let mut corners_by_rep: HashMap<u32, Vec<usize>> = HashMap::new();
            for corner in 0..rows.min(geo.indices.len()) {
                let point = geo.indices[corner] as usize;
                if point < point_rows {
                    let rep = reps[point];
                    corners_by_rep.entry(rep).or_default().push(corner);
                }
            }
            for corner in 0..rows.min(geo.indices.len()) {
                let list = &mut neighbours[corner];
                let prim = corner / 3;
                for other in prim * 3..(prim * 3 + 3).min(rows) {
                    if other != corner {
                        list.push(other);
                    }
                }
                let point = geo.indices[corner] as usize;
                if point < point_rows {
                    let rep = reps[point];
                    if let Some(others) = adjacency.get(&rep) {
                        for other in others {
                            if let Some(members) = corners_by_rep.get(other) {
                                for member in members {
                                    if *member != corner {
                                        list.push(*member);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {}
    }
    for list in &mut neighbours {
        list.sort_unstable();
        list.dedup();
    }
    neighbours
}

fn blur_numeric(
    column: &Column,
    neighbours: &[Vec<usize>],
    iterations: i32,
    strength: f32,
    selected: &[bool],
) -> Column {
    let iterations = iterations.clamp(0, 64);
    let strength = strength.clamp(0.0, 1.0);
    if iterations == 0 || strength <= 0.0 {
        return column.clone();
    }
    match column {
        Column::Float(values) => {
            let mut current = values.clone();
            for _ in 0..iterations {
                let mut next = current.clone();
                for row in 0..current.len() {
                    if !selected.get(row).copied().unwrap_or(false) {
                        continue;
                    }
                    let Some(list) = neighbours.get(row) else {
                        continue;
                    };
                    let mut sum = 0.0;
                    let mut count = 0usize;
                    for other in list {
                        if let Some(value) = current.get(*other) {
                            sum += *value;
                            count += 1;
                        }
                    }
                    if count > 0 {
                        let average = sum / count as f32;
                        next[row] = current[row] * (1.0 - strength) + average * strength;
                    }
                }
                current = next;
            }
            Column::Float(current)
        }
        Column::Vector(values) => {
            let mut current = values.clone();
            for _ in 0..iterations {
                let mut next = current.clone();
                for row in 0..current.len() {
                    if !selected.get(row).copied().unwrap_or(false) {
                        continue;
                    }
                    let Some(list) = neighbours.get(row) else {
                        continue;
                    };
                    let mut sum = Vec3::ZERO;
                    let mut count = 0usize;
                    for other in list {
                        if let Some(value) = current.get(*other) {
                            sum += *value;
                            count += 1;
                        }
                    }
                    if count > 0 {
                        let average = sum / count as f32;
                        next[row] = current[row] * (1.0 - strength) + average * strength;
                    }
                }
                current = next;
            }
            Column::Vector(current)
        }
        Column::Array(values) => {
            let mut current = values.clone();
            for _ in 0..iterations {
                let mut next = current.clone();
                for row in 0..current.len() {
                    if !selected.get(row).copied().unwrap_or(false) {
                        continue;
                    }
                    let Some(list) = neighbours.get(row) else {
                        continue;
                    };
                    let longest = list
                        .iter()
                        .filter_map(|other| current.get(*other))
                        .map(Vec::len)
                        .max()
                        .unwrap_or(0)
                        .max(current[row].len());
                    next[row].resize(longest, 0.0);
                    for position in 0..longest {
                        let mut sum = 0.0;
                        let mut count = 0usize;
                        for other in list {
                            if let Some(value) = current.get(*other).and_then(|r| r.get(position)) {
                                sum += *value;
                                count += 1;
                            }
                        }
                        if count > 0 {
                            let average = sum / count as f32;
                            let old = current[row].get(position).copied().unwrap_or(0.0);
                            next[row][position] = old * (1.0 - strength) + average * strength;
                        }
                    }
                }
                current = next;
            }
            Column::Array(current)
        }
        Column::VectorArray(values) => {
            let mut current = values.clone();
            for _ in 0..iterations {
                let mut next = current.clone();
                for row in 0..current.len() {
                    if !selected.get(row).copied().unwrap_or(false) {
                        continue;
                    }
                    let Some(list) = neighbours.get(row) else {
                        continue;
                    };
                    let longest = list
                        .iter()
                        .filter_map(|other| current.get(*other))
                        .map(Vec::len)
                        .max()
                        .unwrap_or(0)
                        .max(current[row].len());
                    next[row].resize(longest, Vec3::ZERO);
                    for position in 0..longest {
                        let mut sum = Vec3::ZERO;
                        let mut count = 0usize;
                        for other in list {
                            if let Some(value) = current.get(*other).and_then(|r| r.get(position)) {
                                sum += *value;
                                count += 1;
                            }
                        }
                        if count > 0 {
                            let average = sum / count as f32;
                            let old = current[row].get(position).copied().unwrap_or(Vec3::ZERO);
                            next[row][position] = old * (1.0 - strength) + average * strength;
                        }
                    }
                }
                current = next;
            }
            Column::VectorArray(current)
        }
        _ => column.clone(),
    }
}

/// Attribute Blur: smooth a numeric attribute over mesh neighbours for
/// `iterations` (clamped 0..=64) with `strength` (0..=1). Adjacency is welded
/// by position so split points still blur across hard edges. Integers,
/// strings, dictionaries and string arrays are kept untouched with their
/// type intact. `class` is 0 Point, 1 Primitive, 2 Detail, 3 Vertex.
pub fn attribute_blur(
    src: &Geometry,
    name: &str,
    class: usize,
    iterations: i32,
    strength: f32,
    group: &str,
) -> Geometry {
    let mut out = src.clone();
    let name = name.trim();
    if name.is_empty() {
        return out;
    }
    let class = class.min(VERTEX);
    let rows = row_count(&out, class);
    if rows == 0 || class == DETAIL {
        return out;
    }
    let Some(column) = Column::take(class_table(&out, class), name) else {
        return out;
    };
    let selected = row_mask(&out, class, group);
    let neighbours = blur_neighbours(&out, class);
    let blurred = blur_numeric(&column, &neighbours, iterations, strength, &selected);
    blurred.write(class_table_mut(&mut out, class), name);
    out
}

// ---- Attribute Noise ----------------------------------------------------------

fn lattice_hash(x: i32, y: i32, z: i32, seed: i32) -> f32 {
    let mut hash = (x as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z as u32 as u64).wrapping_mul(0x1656_67B1_9E37_79F9)
        ^ (seed as i64 as u64).wrapping_mul(0x27D4_EB2F_1656_67C5);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xff51_afd7_ed55_8ccd);
    hash ^= hash >> 33;
    hash = hash.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    hash ^= hash >> 33;
    let unit = ((hash >> 40) as f32) / 16_777_216.0;
    unit * 2.0 - 1.0
}

/// Smooth value noise on a unit lattice in `-1..1`.
fn value_noise(point: Vec3, seed: i32) -> f32 {
    let point = if point.is_finite() { point } else { Vec3::ZERO };
    let base = point.floor();
    let fraction = point - base;
    let (x, y, z) = (base.x as i32, base.y as i32, base.z as i32);
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v, w) = (fade(fraction.x), fade(fraction.y), fade(fraction.z));
    let corner = |dx: i32, dy: i32, dz: i32| lattice_hash(x + dx, y + dy, z + dz, seed);
    let c00 = corner(0, 0, 0) * (1.0 - u) + corner(1, 0, 0) * u;
    let c10 = corner(0, 1, 0) * (1.0 - u) + corner(1, 1, 0) * u;
    let c01 = corner(0, 0, 1) * (1.0 - u) + corner(1, 0, 1) * u;
    let c11 = corner(0, 1, 1) * (1.0 - u) + corner(1, 1, 1) * u;
    let c0 = c00 * (1.0 - v) + c10 * v;
    let c1 = c01 * (1.0 - v) + c11 * v;
    c0 * (1.0 - w) + c1 * w
}

/// Attribute Noise: add deterministic value noise to a float, vector, float
/// array or vector array attribute. A missing attribute is created as a float
/// column. Non-numeric types stay unchanged. `group` limits the rows touched.
pub fn attribute_noise(
    src: &Geometry,
    name: &str,
    class: usize,
    amplitude: f32,
    frequency: f32,
    seed: i32,
    group: &str,
) -> Geometry {
    let mut out = src.clone();
    let name = name.trim();
    if name.is_empty() {
        return out;
    }
    let class = class.min(VERTEX);
    let rows = row_count(&out, class);
    if rows == 0 {
        return out;
    }
    let selected = row_mask(&out, class, group);
    let positions = row_positions(&out, class);
    let frequency = frequency.abs().max(1e-4);
    let sample = |row: usize, salt: f32| -> f32 {
        let position = positions.get(row).copied().unwrap_or(Vec3::ZERO) * frequency;
        value_noise(position + Vec3::splat(salt), seed)
    };
    let mut column = Column::take(class_table(&out, class), name)
        .unwrap_or_else(|| Column::Float(vec![0.0; rows]));
    match &mut column {
        Column::Float(values) => {
            values.resize(rows, 0.0);
            for row in 0..rows {
                if selected[row] {
                    values[row] += amplitude * sample(row, 0.0);
                }
            }
        }
        Column::Vector(values) => {
            values.resize(rows, Vec3::ZERO);
            for row in 0..rows {
                if selected[row] {
                    values[row] +=
                        Vec3::new(sample(row, 0.0), sample(row, 31.7), sample(row, 67.3))
                            * amplitude;
                }
            }
        }
        Column::Array(values) => {
            values.resize_with(rows, Vec::new);
            for row in 0..rows {
                if selected[row] {
                    for (index, element) in values[row].iter_mut().enumerate() {
                        *element += amplitude * sample(row, 13.0 + index as f32 * 7.9);
                    }
                }
            }
        }
        Column::VectorArray(values) => {
            values.resize_with(rows, Vec::new);
            for row in 0..rows {
                if selected[row] {
                    for (index, element) in values[row].iter_mut().enumerate() {
                        *element += Vec3::new(
                            sample(row, 11.0 + index as f32 * 5.1),
                            sample(row, 43.0 + index as f32 * 5.1),
                            sample(row, 79.0 + index as f32 * 5.1),
                        ) * amplitude;
                    }
                }
            }
        }
        Column::Int(_) | Column::String(_) | Column::Dict(_) | Column::StringArray(_) => {}
    }
    column.write(class_table_mut(&mut out, class), name);
    out
}

// ---- Attribute Visualise ------------------------------------------------------

fn hsv(hue: f32, saturation: f32, value: f32) -> Vec3 {
    let hue = hue.rem_euclid(1.0) * 6.0;
    let sector = hue.floor() as i32;
    let fraction = hue - sector as f32;
    let p = value * (1.0 - saturation);
    let q = value * (1.0 - saturation * fraction);
    let u = value * (1.0 - saturation * (1.0 - fraction));
    match sector.rem_euclid(6) {
        0 => Vec3::new(value, u, p),
        1 => Vec3::new(q, value, p),
        2 => Vec3::new(p, value, u),
        3 => Vec3::new(p, q, value),
        4 => Vec3::new(u, p, value),
        _ => Vec3::new(value, p, q),
    }
}

fn gradient(stops: &[(f32, [f32; 3])], t: f32) -> Vec3 {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    for pair in stops.windows(2) {
        let (start, first) = pair[0];
        let (end, second) = pair[1];
        if t <= end {
            let span = (end - start).max(1e-6);
            let factor = ((t - start) / span).clamp(0.0, 1.0);
            let a = Vec3::from_array(first);
            let b = Vec3::from_array(second);
            return a.lerp(b, factor);
        }
    }
    Vec3::from_array(stops.last().map(|(_, colour)| *colour).unwrap_or([0.0; 3]))
}

/// Colour ramp for the viewport heat map and the Attribute Visualise legend.
/// `palette` is 0 cool-warm heat, 1 viridis-like, 2 grayscale and 3 hue wheel;
/// `t` is clamped to 0..1 (non-finite values read as 0).
pub fn ramp(palette: usize, t: f32) -> Vec3 {
    match palette % 4 {
        1 => gradient(
            &[
                (0.0, [0.267, 0.005, 0.329]),
                (0.25, [0.229, 0.322, 0.546]),
                (0.5, [0.128, 0.567, 0.551]),
                (0.75, [0.369, 0.788, 0.383]),
                (1.0, [0.993, 0.906, 0.144]),
            ],
            t,
        ),
        2 => {
            let t = if t.is_finite() {
                t.clamp(0.0, 1.0)
            } else {
                0.0
            };
            Vec3::splat(0.05 + 0.9 * t)
        }
        3 => hsv(t, 0.78, 0.95),
        _ => gradient(
            &[
                (0.0, [0.192, 0.071, 0.232]),
                (0.25, [0.090, 0.545, 0.749]),
                (0.5, [0.180, 0.776, 0.420]),
                (0.75, [0.980, 0.824, 0.200]),
                (1.0, [0.839, 0.153, 0.102]),
            ],
            t,
        ),
    }
}

fn hash_unit(bytes: &[u8]) -> f32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    ((hash >> 40) as f32) / 16_777_216.0
}

#[derive(Clone, Copy)]
enum Visual {
    Scalar(f32),
    Rgb(Vec3),
    Hue(f32),
}

fn dict_visual(dict: &BTreeMap<String, serde_json::Value>) -> Visual {
    for key in ["value", "v", "height"] {
        if let Some(number) = dict.get(key).and_then(|value| value.as_f64()) {
            return Visual::Scalar(number as f32);
        }
    }
    if let (Some(r), Some(g), Some(b)) = (
        dict.get("r").and_then(|value| value.as_f64()),
        dict.get("g").and_then(|value| value.as_f64()),
        dict.get("b").and_then(|value| value.as_f64()),
    ) {
        return Visual::Rgb(Vec3::new(r as f32, g as f32, b as f32));
    }
    Visual::Hue(hash_unit(format!("{dict:?}").as_bytes()))
}

fn visual_rows(column: &Column, name: &str) -> Vec<Visual> {
    let lower = name.to_ascii_lowercase();
    let as_rgb = lower.contains("color") || lower.contains("colour") || lower == "cd";
    let mut out = Vec::with_capacity(column.len());
    match column {
        Column::Float(values) => out.extend(values.iter().map(|value| Visual::Scalar(*value))),
        Column::Int(values) => out.extend(values.iter().map(|value| Visual::Scalar(*value as f32))),
        Column::Vector(values) => {
            for value in values {
                if as_rgb {
                    out.push(Visual::Rgb(*value));
                } else {
                    out.push(Visual::Scalar(value.length()));
                }
            }
        }
        Column::Array(values) => {
            for row in values {
                if as_rgb && row.len() >= 3 {
                    out.push(Visual::Rgb(Vec3::new(row[0], row[1], row[2])));
                } else {
                    out.push(Visual::Scalar(
                        row.iter().map(|value| value * value).sum::<f32>().sqrt(),
                    ));
                }
            }
        }
        Column::VectorArray(values) => {
            for row in values {
                let magnitude = row
                    .iter()
                    .map(|value| value.length_squared())
                    .sum::<f32>()
                    .sqrt();
                out.push(Visual::Scalar(magnitude));
            }
        }
        Column::String(values) => out.extend(
            values
                .iter()
                .map(|value| Visual::Hue(hash_unit(value.as_bytes()))),
        ),
        Column::Dict(values) => out.extend(values.iter().map(dict_visual)),
        Column::StringArray(values) => out.extend(
            values
                .iter()
                .map(|row| Visual::Hue(hash_unit(row.join(",").as_bytes()))),
        ),
    }
    out
}

fn point_visuals(geo: &Geometry, class: usize, visuals: &[Visual]) -> Vec<Option<Visual>> {
    let points = geo.point_count();
    let mut mapped = vec![None; points];
    match class {
        POINT => {
            for (point, slot) in mapped.iter_mut().enumerate() {
                *slot = visuals.get(point).copied();
            }
        }
        PRIM => {
            for prim in 0..geo.tri_count() {
                let Some(value) = visuals.get(prim).copied() else {
                    continue;
                };
                for corner in 0..3 {
                    if let Some(index) = geo.indices.get(prim * 3 + corner) {
                        let point = *index as usize;
                        if point < points && mapped[point].is_none() {
                            mapped[point] = Some(value);
                        }
                    }
                }
            }
        }
        DETAIL => {
            if let Some(value) = visuals.first().copied() {
                mapped.fill(Some(value));
            }
        }
        VERTEX => {
            for corner in 0..geo.indices.len() {
                let Some(value) = visuals.get(corner).copied() else {
                    continue;
                };
                let point = geo.indices[corner] as usize;
                if point < points && mapped[point].is_none() {
                    mapped[point] = Some(value);
                }
            }
        }
        _ => {}
    }
    mapped
}

/// Attribute Visualise: colour the geometry (`Cd`) from any attribute on any
/// class and store the legend range in detail attributes `visualise_min`,
/// `visualise_max`, `visualise_has_range` and `visualise_name`. `palette`
/// selects the [`ramp`] (0..=3); `auto_range` computes the range from the data,
/// otherwise `range_min..range_max` clamps it. Vectors and arrays reduce to
/// their magnitude (or read as RGB when the name contains colour/color or is
/// `Cd`); strings and dictionaries hash to a hue (or read a numeric `value`).
pub fn attribute_visualise(
    src: &Geometry,
    name: &str,
    class: usize,
    palette: usize,
    range_min: f32,
    range_max: f32,
    auto_range: bool,
) -> Geometry {
    let mut out = src.clone();
    let name = name.trim();
    let class = class.min(VERTEX);
    let column = if name.is_empty() {
        None
    } else {
        take_any(src, class, name)
    };
    let visuals = column
        .as_ref()
        .map(|column| visual_rows(column, name))
        .unwrap_or_default();
    let has_range = !visuals.is_empty();

    let (mut low, mut high) = (range_min, range_max);
    if has_range {
        let scalars: Vec<f32> = visuals
            .iter()
            .filter_map(|value| match value {
                Visual::Scalar(scalar) if scalar.is_finite() => Some(*scalar),
                _ => None,
            })
            .collect();
        if auto_range && !scalars.is_empty() {
            low = scalars.iter().copied().fold(f32::INFINITY, f32::min);
            high = scalars.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        } else if auto_range {
            low = 0.0;
            high = 1.0;
        }
        if !low.is_finite() {
            low = 0.0;
        }
        if !high.is_finite() {
            high = 1.0;
        }
        let span = if high > low { high - low } else { 1.0 };
        if !out.is_empty() {
            let mapped = point_visuals(&out, class, &visuals);
            let points = out.point_count();
            out.colors.resize(points, Vec3::ONE);
            for point in 0..points {
                let Some(value) = mapped[point] else {
                    continue;
                };
                out.colors[point] = match value {
                    Visual::Scalar(scalar) => {
                        let t = ((scalar - low) / span).clamp(0.0, 1.0);
                        ramp(palette, t)
                    }
                    Visual::Rgb(colour) => Vec3::new(
                        colour.x.clamp(0.0, 1.0),
                        colour.y.clamp(0.0, 1.0),
                        colour.z.clamp(0.0, 1.0),
                    ),
                    Visual::Hue(hue) => hsv(hue, 0.78, 0.95),
                };
            }
        }
    }

    if !out.is_empty() {
        out.detail_attributes
            .floats
            .insert("visualise_min".to_string(), vec![low]);
        out.detail_attributes
            .floats
            .insert("visualise_max".to_string(), vec![high]);
        out.detail_attributes.floats.insert(
            "visualise_has_range".to_string(),
            vec![if has_range { 1.0 } else { 0.0 }],
        );
        out.detail_attributes
            .floats
            .insert("visualise_palette".to_string(), vec![palette as f32]);
        out.detail_attributes
            .strings
            .insert("visualise_name".to_string(), vec![name.to_string()]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::grid_mesh;

    fn grid() -> Geometry {
        grid_mesh(glam::Vec2::new(2.0, 2.0), 2)
    }

    fn dict(key: &str, value: f64) -> BTreeMap<String, serde_json::Value> {
        let mut map = BTreeMap::new();
        map.insert(key.to_string(), serde_json::Value::from(value));
        map
    }

    #[test]
    fn create_writes_every_type_in_every_class() {
        let geo = grid();
        let points = geo.point_count();
        let prims = geo.prim_storage_count();
        let corners = geo.indices.len();

        let created = attribute_create(&geo, "height", 0, 2.5, Vec3::ZERO, 0, "", "");
        assert_eq!(created.attributes.floats["height"], vec![2.5; points]);
        let created = attribute_create(&geo, "rest", 1, 0.0, Vec3::X, 1, "", "");
        assert_eq!(
            created.prim_attributes.vectors["rest"],
            vec![Vec3::X; prims]
        );
        let created = attribute_create(&geo, "id", 2, 3.6, Vec3::ZERO, 3, "", "");
        assert_eq!(created.vertex_attributes.ints["id"], vec![4; corners]);
        let created = attribute_create(&geo, "note", 3, 0.0, Vec3::ZERO, 2, "hello", "");
        assert_eq!(
            created.detail_attributes.strings["note"],
            vec!["hello".to_string()]
        );
        let created = attribute_create(&geo, "tags", 4, 0.0, Vec3::ZERO, 0, "a=1,b=two", "");
        assert_eq!(
            created.attributes.dicts["tags"][0]["a"],
            serde_json::json!(1.0)
        );
        assert_eq!(
            created.attributes.dicts["tags"][0]["b"],
            serde_json::json!("two")
        );
        let created = attribute_create(&geo, "weights", 5, 0.0, Vec3::ZERO, 1, "0.25, 0.75", "");
        assert_eq!(
            created.prim_attributes.arrays["weights"][0],
            vec![0.25, 0.75]
        );
        let created =
            attribute_create(&geo, "directions", 6, 0.0, Vec3::ZERO, 0, "1 0 0 0 1 0", "");
        assert_eq!(
            created.attributes.vector_arrays["directions"][0],
            vec![Vec3::X, Vec3::Y]
        );
        let created = attribute_create(&geo, "names", 7, 0.0, Vec3::ZERO, 0, "a, b, c", "");
        assert_eq!(
            created.attributes.string_arrays["names"][0],
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );

        // Group selection keeps non-members at their previous value.
        let created = attribute_create(&geo, "id", 2, 9.0, Vec3::ZERO, 0, "", "0-1");
        assert_eq!(created.attributes.ints["id"][0], 9);
        assert_eq!(created.attributes.ints["id"][1], 9);
        assert_eq!(created.attributes.ints["id"][2], 0);
    }

    #[test]
    fn adjust_handles_numeric_types_and_keeps_the_rest() {
        let mut geo = grid();
        geo.attributes
            .floats
            .insert("height".into(), vec![1.0; geo.point_count()]);
        geo.attributes
            .vectors
            .insert("rest".into(), vec![Vec3::X; geo.point_count()]);
        geo.attributes
            .arrays
            .insert("weights".into(), vec![vec![1.0, 2.0]; geo.point_count()]);
        geo.attributes
            .ints
            .insert("id".into(), vec![2; geo.point_count()]);
        geo.attributes
            .dicts
            .insert("tags".into(), vec![dict("a", 1.0); geo.point_count()]);
        geo.attributes
            .strings
            .insert("note".into(), vec!["x".into(); geo.point_count()]);

        let added = attribute_adjust(&geo, "height", 1, 0.5, Vec3::ZERO, 0, "");
        assert!(
            added.attributes.floats["height"]
                .iter()
                .all(|v| (*v - 1.5).abs() < 1e-6)
        );
        let multiplied = attribute_adjust(&geo, "height", 2, 3.0, Vec3::ZERO, 0, "0-3");
        assert_eq!(multiplied.attributes.floats["height"][0], 3.0);
        assert_eq!(multiplied.attributes.floats["height"][4], 1.0);
        let moved = attribute_adjust(&geo, "rest", 1, 0.0, Vec3::Y, 0, "");
        assert_eq!(moved.attributes.vectors["rest"][0], Vec3::X + Vec3::Y);
        let array = attribute_adjust(&geo, "weights", 1, 2.0, Vec3::ZERO, 0, "");
        assert_eq!(array.attributes.arrays["weights"][0], vec![3.0, 4.0]);
        let ints = attribute_adjust(&geo, "id", 2, 3.0, Vec3::ZERO, 0, "");
        assert_eq!(ints.attributes.ints["id"][0], 6);
        // Non-numeric types survive untouched.
        let kept = attribute_adjust(&geo, "tags", 1, 2.0, Vec3::ZERO, 0, "");
        assert_eq!(
            kept.attributes.dicts["tags"][0]["a"],
            serde_json::json!(1.0)
        );
        let kept = attribute_adjust(&geo, "note", 1, 2.0, Vec3::ZERO, 0, "");
        assert_eq!(kept.attributes.strings["note"][0], "x");
    }

    #[test]
    fn copy_preserves_every_type_between_classes() {
        let target = grid();
        let mut source = grid();
        for row in 0..source.point_count() {
            source
                .attributes
                .dicts
                .entry("tags".into())
                .or_default()
                .push(dict("n", row as f64));
            source
                .attributes
                .arrays
                .entry("weights".into())
                .or_default()
                .push(vec![row as f32, 1.0]);
            source
                .attributes
                .strings
                .entry("note".into())
                .or_default()
                .push(format!("p{row}"));
            source
                .attributes
                .string_arrays
                .entry("names".into())
                .or_default()
                .push(vec![format!("p{row}")]);
            source
                .prim_attributes
                .string_arrays
                .entry("names".into())
                .or_default()
                .push(vec![format!("p{row}")]);
            source
                .attributes
                .vector_arrays
                .entry("dirs".into())
                .or_default()
                .push(vec![Vec3::X * row as f32]);
            source
                .attributes
                .ints
                .entry("id".into())
                .or_default()
                .push(row as i32);
            source
                .attributes
                .vectors
                .entry("rest".into())
                .or_default()
                .push(Vec3::Y);
            source
                .attributes
                .floats
                .entry("height".into())
                .or_default()
                .push(row as f32);
        }

        let to_prim = attribute_copy(&target, &source, "tags", "ptags", POINT, PRIM);
        assert_eq!(
            to_prim.prim_attributes.dicts["ptags"][0]["n"],
            serde_json::json!(0.0)
        );
        // Point to primitive reads the first corner point of the primitive.
        assert_eq!(
            to_prim.prim_attributes.dicts["ptags"][3]["n"],
            serde_json::json!(6.0)
        );
        let to_detail = attribute_copy(&target, &source, "weights", "w", POINT, DETAIL);
        assert_eq!(to_detail.detail_attributes.arrays["w"][0], vec![0.0, 1.0]);
        let to_vertex = attribute_copy(&target, &source, "note", "vnote", POINT, VERTEX);
        assert_eq!(
            to_vertex.vertex_attributes.strings["vnote"].len(),
            source.indices.len()
        );
        let to_point = attribute_copy(&target, &source, "names", "pnames", PRIM, POINT);
        assert_eq!(
            to_point.attributes.string_arrays["pnames"][0],
            vec!["p0".to_string()]
        );
        let dirs = attribute_copy(&target, &source, "dirs", "dirs2", POINT, POINT);
        assert_eq!(
            dirs.attributes.vector_arrays["dirs2"][3],
            vec![Vec3::X * 3.0]
        );
        let ids = attribute_copy(&target, &source, "id", "id2", POINT, POINT);
        assert_eq!(ids.attributes.ints["id2"][2], 2);
        let rest = attribute_copy(&target, &source, "rest", "rest2", POINT, PRIM);
        assert_eq!(rest.prim_attributes.vectors["rest2"][0], Vec3::Y);
        let height = attribute_copy(&target, &source, "height", "h2", POINT, POINT);
        assert_eq!(height.attributes.floats["h2"][4], 4.0);
        // Built-in Cd copies into and out of the colour column.
        let cd = attribute_copy(&target, &source, "Cd", "Cd", POINT, POINT);
        assert_eq!(cd.colors.len(), source.point_count());
    }

    #[test]
    fn transfer_modes_keep_types_and_falloff() {
        let mut source = grid();
        let mut target = grid();
        for row in 0..source.point_count() {
            source
                .attributes
                .floats
                .insert("height".into(), vec![1.0; source.point_count()]);
            source.attributes.floats.get_mut("height").unwrap()[row] = row as f32;
            source
                .attributes
                .dicts
                .entry("tags".into())
                .or_default()
                .push(dict("n", row as f64));
            source
                .attributes
                .arrays
                .entry("weights".into())
                .or_default()
                .push(vec![row as f32]);
            source
                .attributes
                .strings
                .entry("note".into())
                .or_default()
                .push(format!("p{row}"));
        }
        // Offset the source so target points do not sit on top of it.
        for position in &mut source.positions {
            *position += Vec3::new(0.3, 0.0, 0.0);
        }
        // Nearest point copies floats, dicts, arrays and strings.
        let nearest = attribute_transfer(&target, &source, "height", 0, 0.0, 0.0, POINT);
        assert_eq!(
            nearest.attributes.floats["height"].len(),
            target.point_count()
        );
        let dicts = attribute_transfer(&target, &source, "tags", 0, 0.0, 0.0, POINT);
        assert!(dicts.attributes.dicts["tags"][0].contains_key("n"));
        let arrays = attribute_transfer(&target, &source, "weights", 0, 0.0, 0.0, POINT);
        assert_eq!(arrays.attributes.arrays["weights"][0].len(), 1);
        let strings = attribute_transfer(&target, &source, "note", 0, 0.0, 0.0, POINT);
        assert!(strings.attributes.strings["note"][0].starts_with('p'));

        // Nearest surface blends barycentrically for numeric data.
        let surface = attribute_transfer(&target, &source, "height", 1, 0.0, 0.0, POINT);
        assert!(
            surface.attributes.floats["height"]
                .iter()
                .all(|v| v.is_finite())
        );
        let surface_dict = attribute_transfer(&target, &source, "tags", 1, 0.0, 0.0, POINT);
        assert!(surface_dict.attributes.dicts["tags"][0].contains_key("n"));

        // By distance with falloff blends, and beyond the radius keeps the old
        // value (here the target already owns a height column).
        target
            .attributes
            .floats
            .insert("height".into(), vec![-5.0; target.point_count()]);
        for row in 0..target.point_count() {
            target.attributes.floats.get_mut("height").unwrap()[row] = -5.0;
        }
        let near = attribute_transfer(&target, &source, "height", 2, 0.6, 2.0, POINT);
        let far = attribute_transfer(&target, &source, "height", 2, 0.1, 2.0, POINT);
        assert!(near.attributes.floats["height"].iter().any(|v| *v != -5.0));
        assert!(
            far.attributes.floats["height"]
                .iter()
                .any(|v| (*v + 5.0).abs() < 1e-6)
        );
        // A missing target column falls back to the nearest sample even
        // outside the radius, with the source type intact.
        let fallback = attribute_transfer(&target, &source, "tags", 2, 0.01, 2.0, POINT);
        assert!(fallback.attributes.dicts["tags"][0].contains_key("n"));

        // Primitive destination gets one row per primitive, nearest point.
        let prims = attribute_transfer(&target, &source, "weights", 0, 0.0, 0.0, PRIM);
        assert_eq!(
            prims.prim_attributes.arrays["weights"].len(),
            target.prim_storage_count()
        );
    }

    #[test]
    fn promote_maps_between_all_classes_and_keeps_dicts() {
        let mut geo = grid();
        let points = geo.point_count();
        for row in 0..points {
            geo.attributes.floats.insert(
                "height".into(),
                (0..points).map(|i| i as f32 + 1.0).collect(),
            );
            geo.attributes.floats.get_mut("height").unwrap()[row] = row as f32 + 1.0;
            geo.attributes
                .dicts
                .entry("tags".into())
                .or_default()
                .push(dict("id", row as f64));
            geo.attributes
                .arrays
                .entry("weights".into())
                .or_default()
                .push(vec![row as f32, 2.0]);
        }

        // Point to primitive: average of the three corners, dict picks one.
        let prim = attribute_promote(&geo, "height", "pheight", POINT, PRIM, 0);
        assert_eq!(
            prim.prim_attributes.floats["pheight"].len(),
            geo.prim_storage_count()
        );
        assert!(prim.prim_attributes.floats["pheight"][0] > 0.0);
        assert!(prim.attributes.floats.contains_key("height"));
        let prim_tags = attribute_promote(&geo, "tags", "ptags", POINT, PRIM, 4);
        assert!(prim_tags.prim_attributes.dicts["ptags"][0].contains_key("id"));
        let prim_arrays = attribute_promote(&geo, "weights", "pweights", POINT, PRIM, 0);
        assert_eq!(prim_arrays.prim_attributes.arrays["pweights"][0].len(), 2);

        // Primitive to detail: sum across all primitives, and the source is
        // removed when the name stays the same.
        let detail = attribute_promote(&prim, "pheight", "pheight", PRIM, DETAIL, 3);
        assert_eq!(detail.detail_attributes.floats["pheight"].len(), 1);
        assert!(!detail.prim_attributes.floats.contains_key("pheight"));
        assert!(detail.detail_attributes.floats["pheight"][0] > 0.0);

        // Point to vertex: each corner carries its point value.
        let vertex = attribute_promote(&geo, "height", "vheight", POINT, VERTEX, 4);
        assert_eq!(
            vertex.vertex_attributes.floats["vheight"].len(),
            geo.indices.len()
        );
        let corner_point = geo.indices[0] as usize;
        assert_eq!(
            vertex.vertex_attributes.floats["vheight"][0],
            corner_point as f32 + 1.0
        );

        // Vertex to point: average the corners around each point.
        let back = attribute_promote(&vertex, "vheight", "bheight", VERTEX, POINT, 0);
        assert_eq!(back.attributes.floats["bheight"].len(), points);
        assert!(
            back.attributes.floats["bheight"]
                .iter()
                .all(|v| v.is_finite())
        );

        // Detail to point broadcasts the single row.
        let spread = attribute_promote(&detail, "pheight", "spread", DETAIL, POINT, 4);
        assert_eq!(spread.attributes.floats["spread"].len(), points);
        assert!(
            spread.attributes.floats["spread"]
                .iter()
                .all(|v| *v == detail.detail_attributes.floats["pheight"][0])
        );
    }

    #[test]
    fn blur_smooths_numeric_types_and_keeps_other_types() {
        let mut geo = grid();
        let points = geo.point_count();
        let mut height = vec![0.0; points];
        height[0] = 10.0;
        geo.attributes.floats.insert("height".into(), height);
        geo.attributes
            .vectors
            .insert("rest".into(), vec![Vec3::ZERO; points]);
        geo.attributes.vectors.get_mut("rest").unwrap()[0] = Vec3::X * 10.0;
        geo.attributes
            .arrays
            .insert("weights".into(), vec![vec![0.0, 4.0]; points]);
        geo.attributes.arrays.get_mut("weights").unwrap()[0] = vec![10.0, 0.0];
        geo.attributes
            .ints
            .insert("id".into(), (0..points as i32).collect());
        geo.attributes
            .dicts
            .insert("tags".into(), vec![dict("a", 1.0); points]);
        geo.attributes
            .strings
            .insert("note".into(), vec!["keep".into(); points]);

        let blurred = attribute_blur(&geo, "height", POINT, 1, 0.5, "");
        let values = &blurred.attributes.floats["height"];
        assert!(values[0] < 10.0 && values[0] > 0.0);
        assert!(values[1] > 0.0);
        // Nothing else moved.
        assert_eq!(blurred.attributes.floats["height"].len(), points);

        let vectors = attribute_blur(&geo, "rest", POINT, 1, 0.5, "");
        let rest = &vectors.attributes.vectors["rest"];
        assert!(rest[0].x < 10.0 && rest[0].x > 0.0);
        let arrays = attribute_blur(&geo, "weights", POINT, 1, 0.5, "");
        assert!(arrays.attributes.arrays["weights"][0][0] < 10.0);
        assert_eq!(arrays.attributes.arrays["weights"][0].len(), 2);

        // Non-numeric types are unchanged, with their tables intact.
        let ints = attribute_blur(&geo, "id", POINT, 2, 1.0, "");
        assert_eq!(ints.attributes.ints["id"], geo.attributes.ints["id"]);
        let dicts = attribute_blur(&geo, "tags", POINT, 2, 1.0, "");
        assert_eq!(
            dicts.attributes.dicts["tags"][0]["a"],
            serde_json::json!(1.0)
        );
        let strings = attribute_blur(&geo, "note", POINT, 2, 1.0, "");
        assert_eq!(strings.attributes.strings["note"][0], "keep");

        // Primitive blur runs over shared edges and respects a group.
        let mut prim_geo = grid();
        let prims = prim_geo.prim_storage_count();
        let mut weights = vec![0.0; prims];
        weights[0] = 8.0;
        prim_geo.prim_attributes.floats.insert("w".into(), weights);
        let prim_blur = attribute_blur(&prim_geo, "w", PRIM, 1, 1.0, "");
        assert!(prim_blur.prim_attributes.floats["w"][0] < 8.0);
        let prim_group = attribute_blur(&prim_geo, "w", PRIM, 1, 1.0, "1");
        assert_eq!(prim_group.prim_attributes.floats["w"][0], 8.0);
    }

    #[test]
    fn noise_is_deterministic_and_typed() {
        let mut geo = grid();
        let points = geo.point_count();
        geo.attributes
            .vectors
            .insert("rest".into(), vec![Vec3::ZERO; points]);
        geo.attributes
            .arrays
            .insert("weights".into(), vec![vec![0.0, 0.0]; points]);
        geo.attributes
            .dicts
            .insert("tags".into(), vec![dict("a", 1.0); points]);
        geo.attributes
            .strings
            .insert("note".into(), vec!["same".into(); points]);

        let noisy = attribute_noise(&geo, "height", POINT, 1.0, 1.5, 7, "");
        assert_eq!(noisy.attributes.floats["height"].len(), points);
        let again = attribute_noise(&geo, "height", POINT, 1.0, 1.5, 7, "");
        assert_eq!(
            noisy.attributes.floats["height"],
            again.attributes.floats["height"]
        );
        let other_seed = attribute_noise(&geo, "height", POINT, 1.0, 1.5, 8, "");
        assert_ne!(
            noisy.attributes.floats["height"],
            other_seed.attributes.floats["height"]
        );
        assert!(
            noisy.attributes.floats["height"]
                .iter()
                .any(|v| v.abs() > 1e-4)
        );
        assert!(
            noisy.attributes.floats["height"]
                .iter()
                .all(|v| v.abs() <= 1.0 + 1e-4)
        );

        // Additive on an existing float column and grouped.
        let added = attribute_noise(&noisy, "height", POINT, 0.5, 1.5, 7, "0-3");
        assert!(
            (added.attributes.floats["height"][0] - noisy.attributes.floats["height"][0] * 1.5)
                .abs()
                < 1e-4
        );
        assert_eq!(
            added.attributes.floats["height"][4],
            noisy.attributes.floats["height"][4]
        );

        let vectors = attribute_noise(&geo, "rest", POINT, 0.5, 2.0, 3, "");
        assert!(
            vectors.attributes.vectors["rest"]
                .iter()
                .any(|v| v.length() > 1e-4)
        );
        let arrays = attribute_noise(&geo, "weights", POINT, 0.5, 2.0, 3, "");
        assert!(
            arrays.attributes.arrays["weights"][0]
                .iter()
                .any(|v| v.abs() > 1e-4)
        );
        // Non-numeric types stay untouched.
        let kept = attribute_noise(&geo, "tags", POINT, 1.0, 1.0, 3, "");
        assert_eq!(
            kept.attributes.dicts["tags"][0]["a"],
            serde_json::json!(1.0)
        );
        let kept = attribute_noise(&geo, "note", POINT, 1.0, 1.0, 3, "");
        assert_eq!(kept.attributes.strings["note"][0], "same");

        // Noise on a primitive class writes a column per primitive.
        let prim = attribute_noise(&geo, "w", PRIM, 1.0, 1.0, 1, "");
        assert_eq!(
            prim.prim_attributes.floats["w"].len(),
            geo.prim_storage_count()
        );
    }

    #[test]
    fn visualise_writes_colours_and_reports_the_legend_range() {
        let mut geo = grid();
        let points = geo.point_count();
        let heights: Vec<f32> = (0..points).map(|i| i as f32).collect();
        geo.attributes
            .floats
            .insert("height".into(), heights.clone());

        let visual = attribute_visualise(&geo, "height", POINT, 0, 0.0, 1.0, true);
        assert_eq!(visual.colors.len(), points);
        assert_eq!(visual.detail_attributes.floats["visualise_min"], vec![0.0]);
        assert_eq!(
            visual.detail_attributes.floats["visualise_max"],
            vec![(points - 1) as f32]
        );
        assert_eq!(
            visual.detail_attributes.floats["visualise_has_range"],
            vec![1.0]
        );
        assert_eq!(
            visual.detail_attributes.strings["visualise_name"],
            vec!["height".to_string()]
        );
        // The low and high rows land on different ends of the ramp.
        assert_ne!(visual.colors[0], visual.colors[points - 1]);
        assert!(visual.colors[0].x < visual.colors[points - 1].x);

        // Fixed range clamps, and the palettes differ.
        let clamped = attribute_visualise(&geo, "height", POINT, 2, 0.0, 1.0, false);
        assert_eq!(clamped.detail_attributes.floats["visualise_min"], vec![0.0]);
        assert_eq!(clamped.detail_attributes.floats["visualise_max"], vec![1.0]);
        assert_eq!(clamped.colors[points - 1], ramp(2, 1.0));
        assert_ne!(ramp(0, 0.5), ramp(1, 0.5));
        assert_ne!(ramp(1, 0.5), ramp(2, 0.5));
        assert_ne!(ramp(2, 0.5), ramp(3, 0.5));
        assert_eq!(ramp(0, 0.5), ramp(4, 0.5));

        // Vectors reduce to magnitude, colour-named vectors pass through as RGB.
        let mut vectors = geo.clone();
        let mut rest = vec![Vec3::ZERO; points];
        rest[points - 1] = Vec3::new(2.0, 0.0, 0.0);
        vectors.attributes.vectors.insert("rest".into(), rest);
        let magnitude = attribute_visualise(&vectors, "rest", POINT, 0, 0.0, 1.0, true);
        assert_eq!(
            magnitude.detail_attributes.floats["visualise_max"],
            vec![2.0]
        );
        let mut rgb = geo.clone();
        let mut colours = vec![Vec3::new(0.2, 0.4, 0.6); points];
        colours[0] = Vec3::new(1.0, 0.0, 0.0);
        rgb.attributes
            .vectors
            .insert("vertex_color".into(), colours);
        let passthrough = attribute_visualise(&rgb, "vertex_color", POINT, 0, 0.0, 1.0, true);
        assert_eq!(passthrough.colors[0], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(passthrough.colors[1], Vec3::new(0.2, 0.4, 0.6));

        // Arrays, strings, dicts and other classes map without panicking.
        let mut arrays = geo.clone();
        arrays
            .attributes
            .arrays
            .insert("weights".into(), vec![vec![3.0, 4.0]; points]);
        let array = attribute_visualise(&arrays, "weights", POINT, 0, 0.0, 1.0, true);
        assert_eq!(array.detail_attributes.floats["visualise_max"], vec![5.0]);
        let mut strings = geo.clone();
        strings.attributes.strings.insert(
            "name".into(),
            vec!["a".into(), "b".into(), "c".into(), "a".into(), "a".into()],
        );
        let string = attribute_visualise(&strings, "name", POINT, 3, 0.0, 1.0, true);
        assert!(string.colors.iter().all(|c| c.is_finite()));
        assert_eq!(
            string.detail_attributes.floats["visualise_has_range"],
            vec![1.0]
        );
        let mut dicts = geo.clone();
        dicts
            .attributes
            .dicts
            .insert("tags".into(), vec![dict("value", 4.0); points]);
        let dict_vis = attribute_visualise(&dicts, "tags", POINT, 0, 0.0, 10.0, false);
        assert_eq!(
            dict_vis.detail_attributes.floats["visualise_max"],
            vec![10.0]
        );
        let mut prim_geo = geo.clone();
        prim_geo.prim_attributes.floats.insert(
            "w".into(),
            (0..geo.prim_storage_count()).map(|i| i as f32).collect(),
        );
        let prim = attribute_visualise(&prim_geo, "w", PRIM, 0, 0.0, 1.0, true);
        assert!(prim.detail_attributes.floats["visualise_has_range"][0] == 1.0);
        let detail = attribute_visualise(&geo, "height", DETAIL, 0, 0.0, 1.0, true);
        assert_eq!(
            detail.detail_attributes.floats["visualise_has_range"],
            vec![0.0]
        );
        // Missing attribute leaves Cd alone and reports no range.
        let missing = attribute_visualise(&geo, "nope", POINT, 0, 0.0, 1.0, true);
        assert_eq!(missing.colors, geo.colors);
        assert_eq!(
            missing.detail_attributes.floats["visualise_has_range"],
            vec![0.0]
        );
        assert_eq!(
            missing.detail_attributes.strings["visualise_name"],
            vec!["nope".to_string()]
        );
    }

    #[test]
    fn attribute_transfer_by_uv_and_parameter_interpolate_across_triangles() {
        let mut source = grid();
        let uv: Vec<Vec3> = source
            .positions
            .iter()
            .map(|p| Vec3::new(p.x * 0.5 + 0.5, p.z * 0.5 + 0.5, 0.0))
            .collect();
        source.attributes.vectors.insert("uv".into(), uv.clone());
        source
            .attributes
            .floats
            .insert("u".into(), uv.iter().map(|c| c.x).collect());
        source
            .attributes
            .floats
            .insert("v".into(), uv.iter().map(|c| c.y).collect());
        source.attributes.floats.insert(
            "h".into(),
            uv.iter().map(|c| c.x * 2.0 + c.y * 3.0).collect(),
        );
        let mut target = Geometry::with_capacity(2, 0);
        target.add_point(Vec3::new(0.25, 0.0, 0.5), Vec3::Y, Vec3::ONE, 1.0);
        target.add_point(Vec3::new(0.5, 0.0, 0.25), Vec3::Y, Vec3::ONE, 1.0);
        target.attributes.vectors.insert(
            "uv".into(),
            vec![Vec3::new(0.25, 0.5, 0.0), Vec3::new(0.5, 0.25, 0.0)],
        );
        target.attributes.floats.insert("u".into(), vec![0.25, 0.5]);
        target.attributes.floats.insert("v".into(), vec![0.5, 0.25]);

        let by_uv = attribute_transfer_by_uv(&target, &source, "h", "height", "uv", "", POINT);
        assert!((by_uv.attributes.floats["height"][0] - 2.0).abs() < 1e-4);
        assert!((by_uv.attributes.floats["height"][1] - 1.75).abs() < 1e-4);
        assert_eq!(
            by_uv.attributes.meta_of("height").description,
            source.attributes.meta_of("h").description
        );
        // Parameter transfer reads the float u and v attributes instead of one
        // vector UV attribute.
        let by_param = attribute_transfer_by_parameter(&target, &source, "h", "", "u", "v", POINT);
        assert!((by_param.attributes.floats["h"][0] - 2.0).abs() < 1e-4);
        assert!((by_param.attributes.floats["h"][1] - 1.75).abs() < 1e-4);

        // A target without UV or parameter attributes is left unchanged and
        // reports a readable warning.
        let mut plain = target.clone();
        plain.attributes.vectors.remove("uv");
        plain.attributes.floats.remove("u");
        crate::cook::begin("transfer");
        let missing = attribute_transfer_by_uv(&plain, &source, "h", "height", "uv", "", POINT);
        assert!(!missing.attributes.floats.contains_key("height"));
        assert!(
            crate::cook::warnings_for("transfer")
                .iter()
                .any(|warning| warning.contains("UV attribute `uv`")),
            "missing target UV must warn: {:?}",
            crate::cook::warnings_for("transfer")
        );
        crate::cook::end();
        crate::cook::begin("transfer");
        let missing_param =
            attribute_transfer_by_parameter(&plain, &source, "h", "", "u", "v", POINT);
        assert!(!missing_param.attributes.floats.contains_key("h"));
        assert!(
            crate::cook::warnings_for("transfer")
                .iter()
                .any(|warning| warning.contains("parameter attributes `u`/`v`")),
            "missing parameter attributes must warn: {:?}",
            crate::cook::warnings_for("transfer")
        );
        crate::cook::end();
    }
}
