//! Houdini-style shared geometry data model: ownership levels, typed
//! attributes with defaults, first-class groups and a pluggable primitive
//! library.
//!
//! `Geometry` keeps flat render arrays for the viewport and the renderer. This
//! module is the logical model those arrays describe: points, vertices (a
//! corner of one primitive that owns one point), primitives and the single
//! detail. Every level has its own typed attribute table; groups belong to the
//! point, vertex or primitive class; and primitive tessellation goes through
//! [`PrimitiveLib`], so a new primitive type is a value registered in the
//! library, with no SOP code change.
//!
//! The bridge is explicit: [`GeoModel::from_geometry`] reads a `Geometry` into
//! the model, and [`GeoModel::to_geometry_with`] writes it back through a
//! primitive library. Attribute defaults and descriptions travel in
//! `Attributes::meta`, so a scene save keeps them. A model produced by
//! [`GeoModel::to_geometry_arc`] carries its `Arc<GeoModel>` on the geometry;
//! model-aware SOPs share that handle without a second conversion.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use glam::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::attributes::{AttrMeta, Attributes, EdgeGroups};
use crate::geometry::{Geometry, Topology, TopologyPrim};

/// Ownership level of points, vertices, primitives, attributes and groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AttrClass {
    Point,
    Vertex,
    Prim,
    Detail,
}

impl AttrClass {
    pub fn label(self) -> &'static str {
        match self {
            AttrClass::Point => "point",
            AttrClass::Vertex => "vertex",
            AttrClass::Prim => "primitive",
            AttrClass::Detail => "detail",
        }
    }
}

/// Group classes: groups belong to points, vertices or primitives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupClass {
    Point,
    Vertex,
    Prim,
}

impl GroupClass {
    pub fn label(self) -> &'static str {
        match self {
            GroupClass::Point => "point",
            GroupClass::Vertex => "vertex",
            GroupClass::Prim => "primitive",
        }
    }
}

/// Attribute storage type. The same set exists on every class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AttrType {
    Int,
    Float,
    Vector,
    String,
    Dict,
    FloatArray,
    VectorArray,
    StringArray,
}

impl AttrType {
    pub fn label(self) -> &'static str {
        match self {
            AttrType::Int => "int",
            AttrType::Float => "float",
            AttrType::Vector => "vector",
            AttrType::String => "string",
            AttrType::Dict => "dict",
            AttrType::FloatArray => "float[]",
            AttrType::VectorArray => "vector[]",
            AttrType::StringArray => "string[]",
        }
    }

    pub fn parse(label: &str) -> Option<AttrType> {
        match label.trim().to_ascii_lowercase().as_str() {
            "int" | "integer" => Some(AttrType::Int),
            "float" => Some(AttrType::Float),
            "vector" | "vec3" => Some(AttrType::Vector),
            "string" | "str" => Some(AttrType::String),
            "dict" | "dictionary" => Some(AttrType::Dict),
            "float[]" | "array" | "float array" => Some(AttrType::FloatArray),
            "vector[]" | "vector array" => Some(AttrType::VectorArray),
            "string[]" | "string array" => Some(AttrType::StringArray),
            _ => None,
        }
    }
}

/// One attribute value or default. The variant is always the column type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AttrValue {
    Int(i32),
    Float(f32),
    Vector(Vec3),
    String(String),
    Dict(BTreeMap<String, Json>),
    FloatArray(Vec<f32>),
    VectorArray(Vec<Vec3>),
    StringArray(Vec<String>),
}

impl AttrValue {
    pub fn ty(&self) -> AttrType {
        match self {
            AttrValue::Int(_) => AttrType::Int,
            AttrValue::Float(_) => AttrType::Float,
            AttrValue::Vector(_) => AttrType::Vector,
            AttrValue::String(_) => AttrType::String,
            AttrValue::Dict(_) => AttrType::Dict,
            AttrValue::FloatArray(_) => AttrType::FloatArray,
            AttrValue::VectorArray(_) => AttrType::VectorArray,
            AttrValue::StringArray(_) => AttrType::StringArray,
        }
    }

    /// The natural zero value for a type.
    pub fn default_for(ty: AttrType) -> AttrValue {
        match ty {
            AttrType::Int => AttrValue::Int(0),
            AttrType::Float => AttrValue::Float(0.0),
            AttrType::Vector => AttrValue::Vector(Vec3::ZERO),
            AttrType::String => AttrValue::String(String::new()),
            AttrType::Dict => AttrValue::Dict(BTreeMap::new()),
            AttrType::FloatArray => AttrValue::FloatArray(Vec::new()),
            AttrType::VectorArray => AttrValue::VectorArray(Vec::new()),
            AttrType::StringArray => AttrValue::StringArray(Vec::new()),
        }
    }

    /// Parse a written parameter value into a typed default.
    pub fn from_text(ty: AttrType, text: &str) -> Result<AttrValue, String> {
        let text = text.trim();
        match ty {
            AttrType::Int => text
                .parse::<i32>()
                .map(AttrValue::Int)
                .map_err(|_| format!("`{text}` is not an integer")),
            AttrType::Float => text
                .parse::<f32>()
                .map(AttrValue::Float)
                .map_err(|_| format!("`{text}` is not a number")),
            AttrType::Vector => {
                let values = parse_numbers(text)?;
                if values.len() != 3 {
                    return Err(format!(
                        "`{text}` is not a vector; write 3 numbers like 1,2,3"
                    ));
                }
                Ok(AttrValue::Vector(Vec3::new(
                    values[0], values[1], values[2],
                )))
            }
            AttrType::String => Ok(AttrValue::String(text.to_string())),
            AttrType::Dict => serde_json::from_str::<BTreeMap<String, Json>>(text)
                .map(AttrValue::Dict)
                .map_err(|_| format!("`{text}` is not a JSON object like {{\"a\": 1}}")),
            AttrType::FloatArray => Ok(AttrValue::FloatArray(parse_numbers(text)?)),
            AttrType::VectorArray => {
                let mut vectors = Vec::new();
                for part in text.split(';') {
                    let part = part.trim();
                    if part.is_empty() {
                        continue;
                    }
                    let values = parse_numbers(part)?;
                    if values.len() != 3 {
                        return Err(format!("`{part}` is not a vector like 1,2,3"));
                    }
                    vectors.push(Vec3::new(values[0], values[1], values[2]));
                }
                Ok(AttrValue::VectorArray(vectors))
            }
            AttrType::StringArray => Ok(AttrValue::StringArray(if text.is_empty() {
                Vec::new()
            } else {
                text.split(',')
                    .map(|part| part.trim().to_string())
                    .collect()
            })),
        }
    }

    /// A short readable form for info cards and tests.
    pub fn to_text(&self) -> String {
        match self {
            AttrValue::Int(value) => value.to_string(),
            AttrValue::Float(value) => format!("{value}"),
            AttrValue::Vector(value) => format!("{}, {}, {}", value.x, value.y, value.z),
            AttrValue::String(value) => value.clone(),
            AttrValue::Dict(value) => serde_json::to_string(value).unwrap_or_default(),
            AttrValue::FloatArray(values) => values
                .iter()
                .map(|value| format!("{value}"))
                .collect::<Vec<_>>()
                .join(", "),
            AttrValue::VectorArray(values) => values
                .iter()
                .map(|value| format!("{}, {}, {}", value.x, value.y, value.z))
                .collect::<Vec<_>>()
                .join("; "),
            AttrValue::StringArray(values) => values.join(", "),
        }
    }
}

fn parse_numbers(text: &str) -> Result<Vec<f32>, String> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    text.split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.parse::<f32>()
                .map_err(|_| format!("`{part}` is not a number"))
        })
        .collect()
}

/// Dense typed values of one attribute column.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum ColumnData {
    Int(Vec<i32>),
    Float(Vec<f32>),
    Vector(Vec<Vec3>),
    String(Vec<String>),
    Dict(Vec<BTreeMap<String, Json>>),
    FloatArray(Vec<Vec<f32>>),
    VectorArray(Vec<Vec<Vec3>>),
    StringArray(Vec<Vec<String>>),
}

impl ColumnData {
    fn ty(&self) -> AttrType {
        match self {
            ColumnData::Int(_) => AttrType::Int,
            ColumnData::Float(_) => AttrType::Float,
            ColumnData::Vector(_) => AttrType::Vector,
            ColumnData::String(_) => AttrType::String,
            ColumnData::Dict(_) => AttrType::Dict,
            ColumnData::FloatArray(_) => AttrType::FloatArray,
            ColumnData::VectorArray(_) => AttrType::VectorArray,
            ColumnData::StringArray(_) => AttrType::StringArray,
        }
    }

    fn len(&self) -> usize {
        match self {
            ColumnData::Int(values) => values.len(),
            ColumnData::Float(values) => values.len(),
            ColumnData::Vector(values) => values.len(),
            ColumnData::String(values) => values.len(),
            ColumnData::Dict(values) => values.len(),
            ColumnData::FloatArray(values) => values.len(),
            ColumnData::VectorArray(values) => values.len(),
            ColumnData::StringArray(values) => values.len(),
        }
    }

    fn resize(&mut self, rows: usize, default: &AttrValue) {
        match (self, default) {
            (ColumnData::Int(values), AttrValue::Int(value)) => values.resize(rows, *value),
            (ColumnData::Float(values), AttrValue::Float(value)) => values.resize(rows, *value),
            (ColumnData::Vector(values), AttrValue::Vector(value)) => values.resize(rows, *value),
            (ColumnData::String(values), AttrValue::String(value)) => {
                values.resize(rows, value.clone());
            }
            (ColumnData::Dict(values), AttrValue::Dict(value)) => {
                values.resize(rows, value.clone());
            }
            (ColumnData::FloatArray(values), AttrValue::FloatArray(value)) => {
                values.resize(rows, value.clone());
            }
            (ColumnData::VectorArray(values), AttrValue::VectorArray(value)) => {
                values.resize(rows, value.clone());
            }
            (ColumnData::StringArray(values), AttrValue::StringArray(value)) => {
                values.resize(rows, value.clone());
            }
            _ => {}
        }
    }

    fn get(&self, row: usize) -> Option<AttrValue> {
        Some(match self {
            ColumnData::Int(values) => AttrValue::Int(*values.get(row)?),
            ColumnData::Float(values) => AttrValue::Float(*values.get(row)?),
            ColumnData::Vector(values) => AttrValue::Vector(*values.get(row)?),
            ColumnData::String(values) => AttrValue::String(values.get(row)?.clone()),
            ColumnData::Dict(values) => AttrValue::Dict(values.get(row)?.clone()),
            ColumnData::FloatArray(values) => AttrValue::FloatArray(values.get(row)?.clone()),
            ColumnData::VectorArray(values) => AttrValue::VectorArray(values.get(row)?.clone()),
            ColumnData::StringArray(values) => AttrValue::StringArray(values.get(row)?.clone()),
        })
    }

    fn set(&mut self, row: usize, value: &AttrValue) -> bool {
        match (self, value) {
            (ColumnData::Int(values), AttrValue::Int(value)) => values[row] = *value,
            (ColumnData::Float(values), AttrValue::Float(value)) => values[row] = *value,
            (ColumnData::Vector(values), AttrValue::Vector(value)) => values[row] = *value,
            (ColumnData::String(values), AttrValue::String(value)) => values[row] = value.clone(),
            (ColumnData::Dict(values), AttrValue::Dict(value)) => values[row] = value.clone(),
            (ColumnData::FloatArray(values), AttrValue::FloatArray(value)) => {
                values[row] = value.clone()
            }
            (ColumnData::VectorArray(values), AttrValue::VectorArray(value)) => {
                values[row] = value.clone()
            }
            (ColumnData::StringArray(values), AttrValue::StringArray(value)) => {
                values[row] = value.clone()
            }
            _ => return false,
        }
        true
    }

    fn push(&mut self, value: &AttrValue) -> bool {
        match (self, value) {
            (ColumnData::Int(values), AttrValue::Int(value)) => values.push(*value),
            (ColumnData::Float(values), AttrValue::Float(value)) => values.push(*value),
            (ColumnData::Vector(values), AttrValue::Vector(value)) => values.push(*value),
            (ColumnData::String(values), AttrValue::String(value)) => values.push(value.clone()),
            (ColumnData::Dict(values), AttrValue::Dict(value)) => values.push(value.clone()),
            (ColumnData::FloatArray(values), AttrValue::FloatArray(value)) => {
                values.push(value.clone())
            }
            (ColumnData::VectorArray(values), AttrValue::VectorArray(value)) => {
                values.push(value.clone())
            }
            (ColumnData::StringArray(values), AttrValue::StringArray(value)) => {
                values.push(value.clone())
            }
            _ => return false,
        }
        true
    }

    fn empty(ty: AttrType, rows: usize, default: &AttrValue) -> ColumnData {
        let mut data = match ty {
            AttrType::Int => ColumnData::Int(Vec::new()),
            AttrType::Float => ColumnData::Float(Vec::new()),
            AttrType::Vector => ColumnData::Vector(Vec::new()),
            AttrType::String => ColumnData::String(Vec::new()),
            AttrType::Dict => ColumnData::Dict(Vec::new()),
            AttrType::FloatArray => ColumnData::FloatArray(Vec::new()),
            AttrType::VectorArray => ColumnData::VectorArray(Vec::new()),
            AttrType::StringArray => ColumnData::StringArray(Vec::new()),
        };
        data.resize(rows, default);
        data
    }

    fn from_values(ty: AttrType, values: &[AttrValue]) -> ColumnData {
        let mut data = ColumnData::empty(ty, 0, &AttrValue::default_for(ty));
        for value in values {
            data.push(value);
        }
        data
    }
}

/// One typed attribute column with its default value and description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AttrColumn {
    ty: AttrType,
    default: AttrValue,
    data: ColumnData,
    description: String,
}

impl AttrColumn {
    fn new(ty: AttrType, default: AttrValue, data: ColumnData, description: String) -> AttrColumn {
        AttrColumn {
            ty,
            default,
            data,
            description,
        }
    }

    fn len(&self) -> usize {
        self.data.len()
    }
}

/// Typed attribute table for one geometry class.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AttrTable {
    columns: BTreeMap<String, AttrColumn>,
}

impl AttrTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.columns.len()
    }

    pub fn is_empty(&self) -> bool {
        self.columns.is_empty()
    }

    pub fn names(&self) -> Vec<String> {
        self.columns.keys().cloned().collect()
    }

    pub fn has(&self, name: &str) -> bool {
        self.columns.contains_key(name.trim())
    }

    pub fn ty(&self, name: &str) -> Option<AttrType> {
        self.columns.get(name.trim()).map(|column| column.ty)
    }

    pub fn description(&self, name: &str) -> Option<&str> {
        self.columns
            .get(name.trim())
            .map(|column| column.description.as_str())
    }

    pub fn set_description(&mut self, name: &str, description: &str) -> Result<(), String> {
        let column = self
            .columns
            .get_mut(name.trim())
            .ok_or_else(|| format!("no attribute named `{}`", name.trim()))?;
        column.description = description.trim().to_string();
        Ok(())
    }

    pub fn default_of(&self, name: &str) -> Option<&AttrValue> {
        self.columns.get(name.trim()).map(|column| &column.default)
    }

    pub fn set_default(&mut self, name: &str, default: AttrValue) -> Result<(), String> {
        let name = name.trim();
        let column = self
            .columns
            .get_mut(name)
            .ok_or_else(|| format!("no attribute named `{name}`"))?;
        if default.ty() != column.ty {
            return Err(format!(
                "attribute `{name}` is {}; default was {}",
                column.ty.label(),
                default.ty().label()
            ));
        }
        column.default = default;
        Ok(())
    }

    /// Define an attribute or update the default of an existing one. An
    /// existing column of another type is an error, never a silent retype.
    pub fn define(
        &mut self,
        name: &str,
        ty: AttrType,
        default: Option<AttrValue>,
        rows: usize,
        description: &str,
    ) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("attribute name is empty".to_string());
        }
        let default = default.unwrap_or_else(|| AttrValue::default_for(ty));
        if default.ty() != ty {
            return Err(format!(
                "attribute `{name}` is {}; default was {}",
                ty.label(),
                default.ty().label()
            ));
        }
        if let Some(column) = self.columns.get_mut(name) {
            if column.ty != ty {
                return Err(format!(
                    "attribute `{name}` already exists with type {}",
                    column.ty.label()
                ));
            }
            column.default = default.clone();
            column.data.resize(rows, &default);
            if !description.trim().is_empty() {
                column.description = description.trim().to_string();
            }
            return Ok(());
        }
        let data = ColumnData::empty(ty, rows, &default);
        self.columns.insert(
            name.to_string(),
            AttrColumn::new(ty, default, data, description.trim().to_string()),
        );
        Ok(())
    }

    /// Insert a whole typed column at once. The column type must match `ty`
    /// and the default type; an existing attribute of another type is an error.
    fn insert_data(
        &mut self,
        name: &str,
        ty: AttrType,
        default: AttrValue,
        data: ColumnData,
        description: &str,
    ) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("attribute name is empty".to_string());
        }
        if default.ty() != ty || data.ty() != ty {
            return Err(format!(
                "attribute `{name}` is {}; data or default was another type",
                ty.label()
            ));
        }
        if let Some(column) = self.columns.get(name)
            && column.ty != ty
        {
            return Err(format!(
                "attribute `{name}` already exists with type {}",
                column.ty.label()
            ));
        }
        self.columns.insert(
            name.to_string(),
            AttrColumn::new(ty, default, data, description.trim().to_string()),
        );
        Ok(())
    }

    fn insert_values(
        &mut self,
        name: &str,
        ty: AttrType,
        default: AttrValue,
        description: &str,
        values: &[AttrValue],
    ) -> Result<(), String> {
        self.insert_data(
            name,
            ty,
            default,
            ColumnData::from_values(ty, values),
            description,
        )
    }

    /// Grow or shrink every column to `rows`, filling new rows with each
    /// column's default.
    pub fn resize(&mut self, rows: usize) {
        for column in self.columns.values_mut() {
            let default = column.default.clone();
            column.data.resize(rows, &default);
        }
    }

    /// Explicit typed bulk inserts used by the geometry bridge.
    fn insert_floats(
        &mut self,
        name: &str,
        default: f32,
        values: Vec<f32>,
        description: &str,
    ) -> Result<(), String> {
        self.insert_data(
            name,
            AttrType::Float,
            AttrValue::Float(default),
            ColumnData::Float(values),
            description,
        )
    }

    fn insert_ints(
        &mut self,
        name: &str,
        default: i32,
        values: Vec<i32>,
        description: &str,
    ) -> Result<(), String> {
        self.insert_data(
            name,
            AttrType::Int,
            AttrValue::Int(default),
            ColumnData::Int(values),
            description,
        )
    }

    fn insert_vectors(
        &mut self,
        name: &str,
        default: Vec3,
        values: Vec<Vec3>,
        description: &str,
    ) -> Result<(), String> {
        self.insert_data(
            name,
            AttrType::Vector,
            AttrValue::Vector(default),
            ColumnData::Vector(values),
            description,
        )
    }

    /// Read one row. `None` when the attribute does not exist or the row is
    /// outside the column.
    pub fn get(&self, name: &str, row: usize) -> Option<AttrValue> {
        self.columns.get(name.trim())?.data.get(row)
    }

    pub fn get_f32(&self, name: &str, row: usize) -> Option<f32> {
        match self.get(name, row)? {
            AttrValue::Float(value) => Some(value),
            AttrValue::Int(value) => Some(value as f32),
            _ => None,
        }
    }

    pub fn get_i32(&self, name: &str, row: usize) -> Option<i32> {
        match self.get(name, row)? {
            AttrValue::Int(value) => Some(value),
            _ => None,
        }
    }

    pub fn get_vec3(&self, name: &str, row: usize) -> Option<Vec3> {
        match self.get(name, row)? {
            AttrValue::Vector(value) => Some(value),
            _ => None,
        }
    }

    pub fn get_string(&self, name: &str, row: usize) -> Option<String> {
        match self.get(name, row)? {
            AttrValue::String(value) => Some(value),
            _ => None,
        }
    }

    /// Set one row. The column grows to fit the row with its default first.
    /// A missing attribute or a value of the wrong type is an error.
    pub fn set(&mut self, name: &str, row: usize, value: AttrValue) -> Result<(), String> {
        let name = name.trim();
        let column = self
            .columns
            .get_mut(name)
            .ok_or_else(|| format!("no attribute named `{name}`"))?;
        if value.ty() != column.ty {
            return Err(format!(
                "attribute `{name}` is {}; got {}",
                column.ty.label(),
                value.ty().label()
            ));
        }
        if row >= column.len() {
            let default = column.default.clone();
            column.data.resize(row + 1, &default);
        }
        column.data.set(row, &value);
        Ok(())
    }

    /// Set the same value on several rows.
    pub fn set_all(&mut self, name: &str, rows: &[u32], value: AttrValue) -> Result<(), String> {
        for &row in rows {
            self.set(name, row as usize, value.clone())?;
        }
        Ok(())
    }

    pub fn remove(&mut self, name: &str) {
        self.columns.remove(name.trim());
    }

    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() {
            return Err("attribute name is empty".to_string());
        }
        if from == to {
            return Ok(());
        }
        if self.columns.contains_key(to) {
            return Err(format!("attribute `{to}` already exists"));
        }
        let column = self
            .columns
            .remove(from)
            .ok_or_else(|| format!("no attribute named `{from}`"))?;
        self.columns.insert(to.to_string(), column);
        Ok(())
    }

    pub fn column_len(&self, name: &str) -> Option<usize> {
        self.columns.get(name.trim()).map(AttrColumn::len)
    }

    pub fn default_rows(&self) -> usize {
        self.columns
            .values()
            .next()
            .map(AttrColumn::len)
            .unwrap_or(0)
    }

    /// Read an existing `Attributes` block into typed columns. Natural
    /// defaults apply unless metadata records a stored custom default.
    pub fn from_attributes(attrs: &Attributes, rows: usize) -> AttrTable {
        let mut table = AttrTable::default();
        let meta_default = |name: &str, ty: AttrType| -> AttrValue {
            attrs
                .meta
                .get(name)
                .and_then(|meta| meta.default.clone())
                .filter(|value| value.ty() == ty)
                .unwrap_or_else(|| AttrValue::default_for(ty))
        };
        let description = |name: &str| -> String {
            attrs
                .meta
                .get(name)
                .map(|meta| meta.description.clone())
                .unwrap_or_default()
        };
        let mut insert = |name: &str, ty: AttrType, mut data: ColumnData| {
            let default = meta_default(name, ty);
            data.resize(rows, &default);
            let _ = table.insert_data(name, ty, default, data, &description(name));
        };
        for (name, values) in &attrs.floats {
            insert(name, AttrType::Float, ColumnData::Float(values.clone()));
        }
        for (name, values) in &attrs.ints {
            insert(name, AttrType::Int, ColumnData::Int(values.clone()));
        }
        for (name, values) in &attrs.vectors {
            insert(name, AttrType::Vector, ColumnData::Vector(values.clone()));
        }
        for (name, values) in &attrs.arrays {
            insert(
                name,
                AttrType::FloatArray,
                ColumnData::FloatArray(values.clone()),
            );
        }
        for (name, values) in &attrs.vector_arrays {
            insert(
                name,
                AttrType::VectorArray,
                ColumnData::VectorArray(values.clone()),
            );
        }
        for (name, values) in &attrs.strings {
            insert(name, AttrType::String, ColumnData::String(values.clone()));
        }
        for (name, values) in &attrs.dicts {
            insert(name, AttrType::Dict, ColumnData::Dict(values.clone()));
        }
        for (name, values) in &attrs.string_arrays {
            insert(
                name,
                AttrType::StringArray,
                ColumnData::StringArray(values.clone()),
            );
        }
        table
    }

    /// Write the columns back to the flat `Attributes` block, keeping
    /// descriptions and custom defaults in metadata.
    pub fn to_attributes(&self) -> Attributes {
        self.to_attributes_excluding(&[])
    }

    pub fn to_attributes_excluding(&self, excluded: &[&str]) -> Attributes {
        let mut attrs = Attributes::default();
        for (name, column) in &self.columns {
            if excluded.contains(&name.as_str()) {
                continue;
            }
            let mut meta = AttrMeta::default();
            meta.description = column.description.clone();
            if column.default != AttrValue::default_for(column.ty) {
                meta.default = Some(column.default.clone());
            }
            if !meta.description.is_empty() || meta.default.is_some() {
                attrs.meta.insert(name.clone(), meta);
            }
            match &column.data {
                ColumnData::Int(values) => {
                    attrs.ints.insert(name.clone(), values.clone());
                }
                ColumnData::Float(values) => {
                    attrs.floats.insert(name.clone(), values.clone());
                }
                ColumnData::Vector(values) => {
                    attrs.vectors.insert(name.clone(), values.clone());
                }
                ColumnData::String(values) => {
                    attrs.strings.insert(name.clone(), values.clone());
                }
                ColumnData::Dict(values) => {
                    attrs.dicts.insert(name.clone(), values.clone());
                }
                ColumnData::FloatArray(values) => {
                    attrs.arrays.insert(name.clone(), values.clone());
                }
                ColumnData::VectorArray(values) => {
                    attrs.vector_arrays.insert(name.clone(), values.clone());
                }
                ColumnData::StringArray(values) => {
                    attrs.string_arrays.insert(name.clone(), values.clone());
                }
            }
        }
        attrs
    }
}

/// One geometry vertex: a corner of one primitive, owned by one point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vertex {
    pub point: u32,
}

/// One logical primitive. It owns a contiguous range of vertices; each vertex
/// names its point. `triangles`, when non-empty, are explicit render triangles
/// over point indices (composite primitives); polygon prims leave it empty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prim {
    pub kind: String,
    pub first_vertex: u32,
    pub vertex_count: u32,
    pub closed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triangles: Vec<[u32; 3]>,
}

impl Prim {
    pub fn vertex_range(&self) -> Range<usize> {
        let start = self.first_vertex as usize;
        start..start + self.vertex_count as usize
    }
}

/// Non-model payloads that travel with a `Geometry` through the bridge.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    pub curves: Vec<crate::geometry_types::CurvePrim>,
    pub volumes: Vec<crate::geometry_types::VolumeData>,
    pub vdbs: Vec<crate::vdb::VdbGrid>,
    pub packed: Vec<crate::geometry_types::PackedPrim>,
    pub pointcloud: Option<crate::pointcloud::PointCloud>,
    pub heightfield: Option<crate::heightfield::Heightfield>,
    pub fluid: Option<crate::fluid::FluidState>,
    pub fluid_source: Option<crate::fluid::FluidSource>,
    pub wind: Option<crate::cloth::Wind>,
    pub fracture: Option<crate::fracture::FractureInfo>,
    pub glue: Option<crate::rigid::GlueInfo>,
    pub ground: Option<crate::rigid::GroundPlane>,
    pub edge_groups: EdgeGroups,
    pub baked: Option<Arc<crate::geometry::BakedTexture>>,
}

/// One first-class group: a named member set on one class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeoGroup {
    pub class: GroupClass,
    pub name: String,
    pub members: BTreeSet<u32>,
}

/// Counts and attribute types of a model, for SOP info cards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelSummary {
    pub points: usize,
    pub vertices: usize,
    pub prims: usize,
    pub point_attrs: usize,
    pub vertex_attrs: usize,
    pub prim_attrs: usize,
    pub detail_attrs: usize,
    pub groups: usize,
}

/// The logical geometry model shared by SOPs.
#[derive(Clone, Debug, Default)]
pub struct GeoModel {
    pub points: Vec<Vec3>,
    pub vertices: Vec<Vertex>,
    pub prims: Vec<Prim>,
    pub point_attrs: AttrTable,
    pub vertex_attrs: AttrTable,
    pub prim_attrs: AttrTable,
    pub detail_attrs: AttrTable,
    pub groups: BTreeMap<(GroupClass, String), GeoGroup>,
    pub extras: Extras,
}

impl GeoModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn rows(&self, class: AttrClass) -> usize {
        match class {
            AttrClass::Point => self.points.len(),
            AttrClass::Vertex => self.vertices.len(),
            AttrClass::Prim => self.prims.len(),
            AttrClass::Detail => 1,
        }
    }

    pub fn attrs(&self, class: AttrClass) -> &AttrTable {
        match class {
            AttrClass::Point => &self.point_attrs,
            AttrClass::Vertex => &self.vertex_attrs,
            AttrClass::Prim => &self.prim_attrs,
            AttrClass::Detail => &self.detail_attrs,
        }
    }

    pub fn attrs_mut(&mut self, class: AttrClass) -> &mut AttrTable {
        match class {
            AttrClass::Point => &mut self.point_attrs,
            AttrClass::Vertex => &mut self.vertex_attrs,
            AttrClass::Prim => &mut self.prim_attrs,
            AttrClass::Detail => &mut self.detail_attrs,
        }
    }

    pub fn point_count(&self) -> usize {
        self.points.len()
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    pub fn prim_count(&self) -> usize {
        self.prims.len()
    }

    pub fn summary(&self) -> ModelSummary {
        ModelSummary {
            points: self.points.len(),
            vertices: self.vertices.len(),
            prims: self.prims.len(),
            point_attrs: self.point_attrs.len(),
            vertex_attrs: self.vertex_attrs.len(),
            prim_attrs: self.prim_attrs.len(),
            detail_attrs: self.detail_attrs.len(),
            groups: self.groups.len(),
        }
    }

    /// One-line model description shown in the SOP info and spreadsheets.
    pub fn describe(&self) -> String {
        let summary = self.summary();
        format!(
            "Points {} · Vertices {} · Prims {} · Groups {} · Attrs {}/{}/{}/{}",
            summary.points,
            summary.vertices,
            summary.prims,
            summary.groups,
            summary.point_attrs,
            summary.vertex_attrs,
            summary.prim_attrs,
            summary.detail_attrs
        )
    }

    /// Detail attribute describing the model levels, written by the Geometry
    /// Data SOP.
    pub fn info_attribute(&self) -> String {
        let summary = self.summary();
        let group_list: Vec<String> = self
            .groups
            .values()
            .map(|group| {
                format!(
                    "{} {} ({})",
                    group.class.label(),
                    group.name,
                    group.members.len()
                )
            })
            .collect();
        let groups = if group_list.is_empty() {
            "none".to_string()
        } else {
            group_list.join(", ")
        };
        format!(
            "{} points · {} vertices · {} prims · attrs {}/{}/{}/{} · groups: {}",
            summary.points,
            summary.vertices,
            summary.prims,
            summary.point_attrs,
            summary.vertex_attrs,
            summary.prim_attrs,
            summary.detail_attrs,
            groups
        )
    }

    pub fn add_point(&mut self, position: Vec3) -> u32 {
        let index = self.points.len() as u32;
        self.points.push(position);
        self.point_attrs.resize(self.points.len());
        index
    }

    /// Append one primitive that owns a vertex per point in `points`.
    pub fn add_prim(
        &mut self,
        kind: &str,
        points: &[u32],
        triangles: &[[u32; 3]],
        closed: bool,
    ) -> Result<usize, String> {
        let kind = kind.trim();
        if kind.is_empty() {
            return Err("primitive kind is empty".to_string());
        }
        for &point in points {
            if point as usize >= self.points.len() {
                return Err(format!(
                    "primitive point {point} is out of range (0..{})",
                    self.points.len()
                ));
            }
        }
        for tri in triangles {
            for &point in tri {
                if point as usize >= self.points.len() {
                    return Err(format!(
                        "primitive triangle point {point} is out of range (0..{})",
                        self.points.len()
                    ));
                }
            }
        }
        let first_vertex = self.vertices.len() as u32;
        for &point in points {
            self.vertices.push(Vertex { point });
        }
        self.vertex_attrs.resize(self.vertices.len());
        let index = self.prims.len();
        self.prims.push(Prim {
            kind: kind.to_string(),
            first_vertex,
            vertex_count: points.len() as u32,
            closed,
            triangles: triangles.to_vec(),
        });
        self.prim_attrs.resize(self.prims.len());
        Ok(index)
    }

    pub fn add_polygon(&mut self, points: &[u32]) -> Result<usize, String> {
        self.add_prim("polygon", points, &[], true)
    }

    pub fn add_polyline(&mut self, points: &[u32], closed: bool) -> Result<usize, String> {
        self.add_prim("polyline", points, &[], closed)
    }

    /// Point index of a vertex.
    pub fn vertex_point(&self, vertex: usize) -> Option<u32> {
        self.vertices.get(vertex).map(|vertex| vertex.point)
    }

    /// The primitive that owns a vertex and the local corner index.
    pub fn vertex_owner(&self, vertex: usize) -> Option<(usize, usize)> {
        self.prims.iter().enumerate().find_map(|(prim, record)| {
            let range = record.vertex_range();
            range
                .contains(&vertex)
                .then_some((prim, vertex - range.start))
        })
    }

    pub fn prim_vertices(&self, prim: usize) -> Option<&[Vertex]> {
        let record = self.prims.get(prim)?;
        self.vertices.get(record.vertex_range())
    }

    /// Point indices of one primitive's vertex ring, in order.
    pub fn prim_points(&self, prim: usize) -> Vec<u32> {
        self.prim_vertices(prim)
            .map(|vertices| vertices.iter().map(|vertex| vertex.point).collect())
            .unwrap_or_default()
    }

    // ---- groups ---------------------------------------------------------------

    pub fn group_members(&self, class: GroupClass, name: &str) -> Option<&BTreeSet<u32>> {
        self.groups
            .get(&(class, name.trim().to_string()))
            .map(|group| &group.members)
    }

    pub fn group_contains(&self, class: GroupClass, name: &str, member: u32) -> bool {
        self.group_members(class, name)
            .is_some_and(|members| members.contains(&member))
    }

    /// Add one member to a group, creating the group when it is new. The
    /// member must exist on that class.
    pub fn group_add(
        &mut self,
        class: GroupClass,
        name: &str,
        member: u32,
    ) -> Result<bool, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("group name is empty".to_string());
        }
        let rows = self.rows(match class {
            GroupClass::Point => AttrClass::Point,
            GroupClass::Vertex => AttrClass::Vertex,
            GroupClass::Prim => AttrClass::Prim,
        });
        if member as usize >= rows {
            return Err(format!(
                "{} index {member} is out of range (0..{rows})",
                class.label()
            ));
        }
        let group = self
            .groups
            .entry((class, name.to_string()))
            .or_insert_with(|| GeoGroup {
                class,
                name: name.to_string(),
                members: BTreeSet::new(),
            });
        Ok(group.members.insert(member))
    }

    pub fn group_add_many(
        &mut self,
        class: GroupClass,
        name: &str,
        members: &[u32],
    ) -> Result<usize, String> {
        let mut added = 0;
        for &member in members {
            if self.group_add(class, name, member)? {
                added += 1;
            }
        }
        Ok(added)
    }

    /// Remove one member from a group. Returns true when it was a member.
    pub fn group_remove(
        &mut self,
        class: GroupClass,
        name: &str,
        member: u32,
    ) -> Result<bool, String> {
        let key = (class, name.trim().to_string());
        let Some(group) = self.groups.get_mut(&key) else {
            return Ok(false);
        };
        Ok(group.members.remove(&member))
    }

    pub fn group_delete(&mut self, class: GroupClass, name: &str) -> bool {
        self.groups
            .remove(&(class, name.trim().to_string()))
            .is_some()
    }

    pub fn group_rename(&mut self, class: GroupClass, from: &str, to: &str) -> Result<(), String> {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || to.is_empty() {
            return Err("group name is empty".to_string());
        }
        if from == to {
            return Ok(());
        }
        let group = self
            .groups
            .remove(&(class, from.to_string()))
            .ok_or_else(|| format!("{} group `{from}` does not exist", class.label()))?;
        let mut renamed = group;
        renamed.name = to.to_string();
        self.groups.insert((class, to.to_string()), renamed);
        Ok(())
    }

    pub fn groups_of(&self, class: GroupClass) -> Vec<&GeoGroup> {
        self.groups
            .values()
            .filter(|group| group.class == class)
            .collect()
    }

    /// Promote a group from one class to another through ownership:
    /// points to the vertices that use them, vertices to their points and
    /// owning primitives, primitives to their vertices and points. Returns
    /// the number of members in the promoted group.
    pub fn promote_group(
        &mut self,
        from: GroupClass,
        to: GroupClass,
        name: &str,
        new_name: &str,
    ) -> Result<usize, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("group name is empty".to_string());
        }
        let source = self
            .group_members(from, name)
            .cloned()
            .ok_or_else(|| format!("{} group `{name}` does not exist", from.label()))?;
        let target_name = if new_name.trim().is_empty() {
            name.to_string()
        } else {
            new_name.trim().to_string()
        };
        let mut members = BTreeSet::new();
        match (from, to) {
            (GroupClass::Point, GroupClass::Vertex) => {
                for (index, vertex) in self.vertices.iter().enumerate() {
                    if source.contains(&vertex.point) {
                        members.insert(index as u32);
                    }
                }
            }
            (GroupClass::Point, GroupClass::Prim) => {
                for (index, prim) in self.prims.iter().enumerate() {
                    let range = prim.vertex_range();
                    if self.vertices[range]
                        .iter()
                        .any(|vertex| source.contains(&vertex.point))
                    {
                        members.insert(index as u32);
                    }
                }
            }
            (GroupClass::Vertex, GroupClass::Point) => {
                for &vertex in &source {
                    if let Some(owner) = self.vertices.get(vertex as usize) {
                        members.insert(owner.point);
                    }
                }
            }
            (GroupClass::Vertex, GroupClass::Prim) => {
                for &vertex in &source {
                    if let Some((prim, _)) = self.vertex_owner(vertex as usize) {
                        members.insert(prim as u32);
                    }
                }
            }
            (GroupClass::Prim, GroupClass::Point) => {
                for &prim in &source {
                    for point in self.prim_points(prim as usize) {
                        members.insert(point);
                    }
                }
            }
            (GroupClass::Prim, GroupClass::Vertex) => {
                for &prim in &source {
                    if let Some(record) = self.prims.get(prim as usize) {
                        for vertex in record.vertex_range() {
                            members.insert(vertex as u32);
                        }
                    }
                }
            }
            (same_from, same_to) if same_from == same_to => {
                members = source;
            }
            _ => return Err("unsupported group promotion".to_string()),
        }
        let count = members.len();
        self.groups.insert(
            (to, target_name.clone()),
            GeoGroup {
                class: to,
                name: target_name,
                members,
            },
        );
        Ok(count)
    }

    // ---- validation and bridge ------------------------------------------------

    /// Check every ownership link, column length and group member.
    pub fn validate(&self) -> Result<(), String> {
        for (index, vertex) in self.vertices.iter().enumerate() {
            if vertex.point as usize >= self.points.len() {
                return Err(format!(
                    "vertex {index} owns point {} but there are {} points",
                    vertex.point,
                    self.points.len()
                ));
            }
        }
        let mut expected_vertex = 0usize;
        for (index, prim) in self.prims.iter().enumerate() {
            if prim.kind.trim().is_empty() {
                return Err(format!("primitive {index} has an empty kind"));
            }
            if prim.first_vertex as usize != expected_vertex {
                return Err(format!(
                    "primitive {index} starts at vertex {} but {expected_vertex} were expected",
                    prim.first_vertex
                ));
            }
            expected_vertex += prim.vertex_count as usize;
            if expected_vertex > self.vertices.len() {
                return Err(format!(
                    "primitive {index} ends at vertex {expected_vertex} but there are {} vertices",
                    self.vertices.len()
                ));
            }
            for tri in &prim.triangles {
                for &point in tri {
                    if point as usize >= self.points.len() {
                        return Err(format!(
                            "primitive {index} triangle uses point {point} of {}",
                            self.points.len()
                        ));
                    }
                }
            }
        }
        if expected_vertex != self.vertices.len() {
            return Err(format!(
                "{} vertices are owned by primitives; {} exist",
                expected_vertex,
                self.vertices.len()
            ));
        }
        for class in [
            AttrClass::Point,
            AttrClass::Vertex,
            AttrClass::Prim,
            AttrClass::Detail,
        ] {
            let rows = self.rows(class);
            let table = self.attrs(class);
            for (name, column) in &table.columns {
                let valid_rows = if class == AttrClass::Detail {
                    rows
                } else {
                    rows
                };
                if column.len() != valid_rows {
                    return Err(format!(
                        "{} attribute `{name}` has {} rows; {valid_rows} were expected",
                        class.label(),
                        column.len()
                    ));
                }
                if column.ty != column.data.ty() || column.ty != column.default.ty() {
                    return Err(format!("{} attribute `{name}` mixes types", class.label()));
                }
            }
        }
        for group in self.groups.values() {
            let rows = match group.class {
                GroupClass::Point => self.points.len(),
                GroupClass::Vertex => self.vertices.len(),
                GroupClass::Prim => self.prims.len(),
            };
            if let Some(&member) = group.members.last()
                && member as usize >= rows
            {
                return Err(format!(
                    "{} group `{}` has member {member} of {rows}",
                    group.class.label(),
                    group.name
                ));
            }
        }
        Ok(())
    }

    /// Read a flat `Geometry` into the logical model.
    pub fn from_geometry(geo: &Geometry) -> GeoModel {
        let mut model = GeoModel::new();
        model.points = geo.positions.clone();
        let points = model.points.len();

        model.point_attrs = AttrTable::from_attributes(&geo.attributes, points);
        let mut normals = geo.normals.clone();
        normals.resize(points, Vec3::ZERO);
        let mut colors = geo.colors.clone();
        colors.resize(points, Vec3::ONE);
        let mut pscale = geo.pscale.clone();
        pscale.resize(points, 1.0);
        let _ = model
            .point_attrs
            .insert_vectors("N", Vec3::ZERO, normals, "");
        let _ = model
            .point_attrs
            .insert_vectors("Cd", Vec3::ONE, colors, "");
        let _ = model.point_attrs.insert_floats("pscale", 1.0, pscale, "");

        let active_topology = geo.active_topology();
        let has_topology = active_topology.is_some();
        if let Some(topology) = active_topology {
            for record in &topology.prims {
                if record.points.iter().any(|point| *point as usize >= points) {
                    continue;
                }
                if record
                    .triangles
                    .iter()
                    .flatten()
                    .any(|point| *point as usize >= points)
                {
                    continue;
                }
                let _ = model.add_prim(&record.kind, &record.points, &record.triangles, false);
            }
        } else {
            for tri in geo.indices.chunks_exact(3) {
                if tri.iter().all(|point| (*point as usize) < points) {
                    let _ = model.add_polygon(&[tri[0], tri[1], tri[2]]);
                }
            }
        }

        // Vertex attributes and groups use logical vertices in the model and
        // render corners in the flat geometry.
        let source_vertices = AttrTable::from_attributes(&geo.vertex_attributes, geo.indices.len());
        let vertex_rows = model.vertices.len();
        let mut vertex_attrs = AttrTable::new();
        for (name, column) in &source_vertices.columns {
            let mut values = Vec::with_capacity(vertex_rows);
            for logical in 0..vertex_rows {
                let source_row = if has_topology {
                    geo.logical_vertex_corner(logical)
                } else {
                    Some(logical)
                };
                let value = source_row
                    .and_then(|row| source_vertices.get(name, row))
                    .unwrap_or_else(|| column.default.clone());
                values.push(value);
            }
            let _ = vertex_attrs.insert_values(
                name,
                column.ty,
                column.default.clone(),
                &column.description,
                &values,
            );
        }
        model.vertex_attrs = vertex_attrs;

        // Primitive attributes: the flat geometry stores them per render
        // triangle (plus placeholders); the model stores one row per logical
        // primitive.
        let source_prims =
            AttrTable::from_attributes(&geo.prim_attributes, geo.prim_storage_count());
        let prim_rows = model.prims.len();
        let mut prim_attrs = AttrTable::new();
        for (name, column) in &source_prims.columns {
            let mut values = Vec::with_capacity(prim_rows);
            for prim in 0..prim_rows {
                let row = geo.prim_storage_row(prim).unwrap_or(prim);
                let value = source_prims
                    .get(name, row)
                    .unwrap_or_else(|| column.default.clone());
                values.push(value);
            }
            let _ = prim_attrs.insert_values(
                name,
                column.ty,
                column.default.clone(),
                &column.description,
                &values,
            );
        }
        model.prim_attrs = prim_attrs;

        model.detail_attrs = AttrTable::from_attributes(&geo.detail_attributes, 1);

        for (name, members) in &geo.groups.points {
            for &member in members {
                if (member as usize) < points {
                    let _ = model.group_add(GroupClass::Point, name, member);
                }
            }
        }
        for (name, members) in &geo.prim_groups {
            for &member in members {
                if (member as usize) < prim_rows {
                    let _ = model.group_add(GroupClass::Prim, name, member);
                }
            }
        }
        for (name, corners) in &geo.vertex_groups.corners {
            for &corner in corners {
                let logical = if has_topology {
                    geo.render_corner_location(corner as usize)
                        .and_then(|(prim, local_corner)| {
                            model.prims.get(prim).and_then(|record| {
                                let vertex = record.first_vertex as usize + local_corner;
                                (vertex < model.vertices.len()).then_some(vertex as u32)
                            })
                        })
                } else {
                    ((corner as usize) < vertex_rows).then_some(corner)
                };
                if let Some(logical) = logical {
                    let _ = model.group_add(GroupClass::Vertex, name, logical);
                }
            }
        }

        model.extras = Extras {
            curves: geo.curves.clone(),
            volumes: geo.volumes.clone(),
            vdbs: geo.vdbs.clone(),
            packed: geo.packed.clone(),
            pointcloud: geo.pointcloud.clone(),
            heightfield: geo.heightfield.clone(),
            fluid: geo.fluid.clone(),
            fluid_source: geo.fluid_source.clone(),
            wind: geo.wind.clone(),
            fracture: geo.fracture.clone(),
            glue: geo.glue.clone(),
            ground: geo.ground.clone(),
            edge_groups: geo.edge_groups.clone(),
            baked: geo.baked.clone(),
        };
        model
    }

    /// Tessellate every primitive through `lib` into render triangles. The
    /// returned spans give each primitive's slice of the triangle list.
    pub fn tessellate(&self, lib: &PrimitiveLib) -> Result<Tessellation, String> {
        lib.tessellate(self)
    }

    /// Write the model to a flat `Geometry` through the built-in library.
    /// Tessellation errors produce an empty geometry; use
    /// [`GeoModel::to_geometry_with`] when the error text is needed.
    pub fn to_geometry(&self) -> Geometry {
        self.to_geometry_with(&PrimitiveLib::builtin())
            .unwrap_or_default()
    }

    pub fn to_geometry_with(&self, lib: &PrimitiveLib) -> Result<Geometry, String> {
        self.build_geometry(lib, None)
    }

    /// Write the model to a `Geometry` that keeps this `Arc<GeoModel>` as its
    /// shared handle, so model-aware SOPs reuse it without converting again.
    pub fn to_geometry_arc(self: Arc<Self>, lib: &PrimitiveLib) -> Result<Geometry, String> {
        self.build_geometry(lib, Some(Arc::clone(&self)))
    }

    fn build_geometry(
        &self,
        lib: &PrimitiveLib,
        handle: Option<Arc<GeoModel>>,
    ) -> Result<Geometry, String> {
        let tessellation = lib.tessellate(self)?;
        let mut out = Geometry::with_capacity(self.points.len(), tessellation.triangles.len());
        out.positions = self.points.clone();
        for tri in &tessellation.triangles {
            out.add_tri(tri[0], tri[1], tri[2]);
        }

        // Logical topology, including explicit triangles for custom kinds.
        let mut topology_prims = Vec::with_capacity(self.prims.len());
        for (index, prim) in self.prims.iter().enumerate() {
            let points = self.prim_points(index);
            let (start, count) = tessellation.prim_spans[index];
            let triangles = &tessellation.triangles[start..start + count];
            let fan: Vec<[u32; 3]> = if points.len() >= 3 {
                (1..points.len() - 1)
                    .map(|corner| [points[0], points[corner], points[corner + 1]])
                    .collect()
            } else {
                Vec::new()
            };
            let explicit = if triangles.is_empty() || triangles == fan.as_slice() {
                Vec::new()
            } else {
                triangles.to_vec()
            };
            topology_prims.push(TopologyPrim {
                kind: prim.kind.clone(),
                points,
                triangles: explicit,
            });
        }
        if !topology_prims.is_empty() {
            out.topology = Some(Topology {
                prims: topology_prims,
            });
        }

        // Render corners mapped back to logical vertices.
        let mut corner_logical: Vec<Option<usize>> = Vec::with_capacity(out.indices.len());
        for (index, prim) in self.prims.iter().enumerate() {
            let ring = self.prim_points(index);
            let (start, count) = tessellation.prim_spans[index];
            for tri in &tessellation.triangles[start..start + count] {
                for &point in tri {
                    let logical = ring
                        .iter()
                        .position(|ring_point| *ring_point == point)
                        .map(|corner| prim.first_vertex as usize + corner);
                    corner_logical.push(logical);
                }
            }
        }

        // Normals: the stored N attribute, or area-weighted from tessellation.
        let mut computed = vec![Vec3::ZERO; self.points.len()];
        for tri in &tessellation.triangles {
            let a = self.points[tri[0] as usize];
            let b = self.points[tri[1] as usize];
            let c = self.points[tri[2] as usize];
            let normal = (b - a).cross(c - a);
            computed[tri[0] as usize] += normal;
            computed[tri[1] as usize] += normal;
            computed[tri[2] as usize] += normal;
        }
        for normal in &mut computed {
            *normal = normal.normalize_or_zero();
        }
        let mut normals = vec![Vec3::ZERO; self.points.len()];
        for index in 0..self.points.len() {
            let stored = self.point_attrs.get_vec3("N", index).unwrap_or(Vec3::ZERO);
            normals[index] = if stored.length_squared() > 1e-12 {
                stored.normalize()
            } else {
                computed[index]
            };
        }
        out.normals = normals;
        out.colors = (0..self.points.len())
            .map(|index| self.point_attrs.get_vec3("Cd", index).unwrap_or(Vec3::ONE))
            .collect();
        out.pscale = (0..self.points.len())
            .map(|index| self.point_attrs.get_f32("pscale", index).unwrap_or(1.0))
            .collect();
        out.attributes = self
            .point_attrs
            .to_attributes_excluding(&["N", "Cd", "pscale"]);

        // Vertex attributes: one value per render corner from its logical vertex.
        if !self.vertex_attrs.is_empty() {
            let mut corners = AttrTable::default();
            for name in self.vertex_attrs.names() {
                let ty = self.vertex_attrs.ty(&name).unwrap_or(AttrType::Float);
                let default = self
                    .vertex_attrs
                    .default_of(&name)
                    .cloned()
                    .unwrap_or_else(|| AttrValue::default_for(ty));
                let description = self
                    .vertex_attrs
                    .description(&name)
                    .unwrap_or("")
                    .to_string();
                let values: Vec<AttrValue> = corner_logical
                    .iter()
                    .map(|logical| {
                        logical
                            .and_then(|vertex| self.vertex_attrs.get(&name, vertex))
                            .unwrap_or_else(|| default.clone())
                    })
                    .collect();
                corners
                    .insert_values(&name, ty, default, &description, &values)
                    .expect("vertex column types agree");
            }
            out.vertex_attributes = corners.to_attributes();
        }

        // Primitive attributes: replicate each logical primitive's value over
        // its render rows, including placeholder rows for curves and points.
        if !self.prim_attrs.is_empty() {
            let rows = out.prim_storage_count();
            let mut storage = AttrTable::default();
            for name in self.prim_attrs.names() {
                let ty = self.prim_attrs.ty(&name).unwrap_or(AttrType::Float);
                let default = self
                    .prim_attrs
                    .default_of(&name)
                    .cloned()
                    .unwrap_or_else(|| AttrValue::default_for(ty));
                let description = self.prim_attrs.description(&name).unwrap_or("").to_string();
                let values: Vec<AttrValue> = (0..rows).map(|row| default.clone()).collect();
                storage
                    .insert_values(&name, ty, default.clone(), &description, &values)
                    .expect("prim column types agree");
                for prim in 0..self.prims.len() {
                    let value = self
                        .prim_attrs
                        .get(&name, prim)
                        .unwrap_or_else(|| default.clone());
                    for row in out.prim_storage_rows(prim).unwrap_or_default() {
                        if row < rows {
                            let _ = storage.set(&name, row, value.clone());
                        }
                    }
                }
            }
            out.prim_attributes = storage.to_attributes();
        }
        out.detail_attributes = self.detail_attrs.to_attributes();

        // Groups.
        for group in self.groups.values() {
            match group.class {
                GroupClass::Point => {
                    out.groups
                        .points
                        .insert(group.name.clone(), group.members.iter().copied().collect());
                }
                GroupClass::Prim => {
                    out.prim_groups
                        .insert(group.name.clone(), group.members.iter().copied().collect());
                }
                GroupClass::Vertex => {
                    let mut corners: Vec<u32> = Vec::new();
                    for &member in &group.members {
                        for (corner, logical) in corner_logical.iter().enumerate() {
                            if *logical == Some(member as usize) {
                                corners.push(corner as u32);
                            }
                        }
                    }
                    corners.sort_unstable();
                    corners.dedup();
                    out.vertex_groups
                        .corners
                        .insert(group.name.clone(), corners);
                }
            }
        }

        // Payloads that are not part of the model travel through untouched.
        out.edge_groups = self.extras.edge_groups.clone();
        out.curves = self.extras.curves.clone();
        out.volumes = self.extras.volumes.clone();
        out.vdbs = self.extras.vdbs.clone();
        out.packed = self.extras.packed.clone();
        out.pointcloud = self.extras.pointcloud.clone();
        out.heightfield = self.extras.heightfield.clone();
        out.fluid = self.extras.fluid.clone();
        out.fluid_source = self.extras.fluid_source.clone();
        out.wind = self.extras.wind.clone();
        out.fracture = self.extras.fracture.clone();
        out.glue = self.extras.glue.clone();
        out.ground = self.extras.ground.clone();
        out.baked = self.extras.baked.clone();
        out.model = handle;
        Ok(out)
    }
}

// ---- primitive library -------------------------------------------------------

/// What one primitive library call sees: the model, the primitive record and
/// its index.
pub struct PrimitiveContext<'a> {
    pub model: &'a GeoModel,
    pub prim: &'a Prim,
    pub index: usize,
}

impl PrimitiveContext<'_> {
    /// Point indices of this primitive's vertex ring.
    pub fn ring(&self) -> Vec<u32> {
        self.prim
            .vertex_range()
            .filter_map(|vertex| self.model.vertices.get(vertex))
            .map(|vertex| vertex.point)
            .collect()
    }

    pub fn positions(&self) -> Vec<Vec3> {
        self.ring()
            .into_iter()
            .filter_map(|point| self.model.points.get(point as usize).copied())
            .collect()
    }
}

/// A primitive type in the library: it turns its owned vertices into render
/// triangles over model point indices.
pub trait PrimitiveType: Send + Sync {
    fn kind(&self) -> &str;
    fn description(&self) -> &str {
        "Primitive"
    }
    /// Curves and points have no surface triangles.
    fn is_curve(&self) -> bool {
        false
    }
    fn tessellate(&self, context: &PrimitiveContext<'_>) -> Result<Vec<[u32; 3]>, String>;
}

/// Polygon primitive: an n-gon fan of the vertex ring, or explicit triangles
/// for composite primitives (tets, spheres, tubes and Python-made meshes).
pub struct PolygonPrimitive {
    kind: String,
}

impl PolygonPrimitive {
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.to_string(),
        }
    }
}

impl PrimitiveType for PolygonPrimitive {
    fn kind(&self) -> &str {
        &self.kind
    }

    fn description(&self) -> &str {
        "Polygon face over an ordered vertex ring"
    }

    fn tessellate(&self, context: &PrimitiveContext<'_>) -> Result<Vec<[u32; 3]>, String> {
        if !context.prim.triangles.is_empty() {
            return Ok(context.prim.triangles.clone());
        }
        let ring = context.ring();
        if ring.len() < 3 {
            return Ok(Vec::new());
        }
        Ok((1..ring.len() - 1)
            .map(|corner| [ring[0], ring[corner], ring[corner + 1]])
            .collect())
    }
}

/// Curve, point and volume primitives: no render triangles.
pub struct EmptyPrimitive {
    kind: String,
    curve: bool,
}

impl EmptyPrimitive {
    pub fn new(kind: &str, curve: bool) -> Self {
        Self {
            kind: kind.to_string(),
            curve,
        }
    }
}

impl PrimitiveType for EmptyPrimitive {
    fn kind(&self) -> &str {
        &self.kind
    }

    fn description(&self) -> &str {
        if self.curve {
            "Curve primitive over its control vertices"
        } else {
            "Non-surface primitive"
        }
    }

    fn is_curve(&self) -> bool {
        self.curve
    }

    fn tessellate(&self, _context: &PrimitiveContext<'_>) -> Result<Vec<[u32; 3]>, String> {
        Ok(Vec::new())
    }
}

/// Result of tessellating a whole model: triangles over point indices and each
/// primitive's slice in that list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tessellation {
    pub triangles: Vec<[u32; 3]>,
    pub prim_spans: Vec<(usize, usize)>,
}

/// Registry of primitive types. Registering a type by kind replaces the
/// built-in handler for that kind; SOPs ask the library to tessellate a model
/// and never match primitive kinds themselves.
#[derive(Clone)]
pub struct PrimitiveLib {
    types: BTreeMap<String, Arc<dyn PrimitiveType>>,
}

impl Default for PrimitiveLib {
    fn default() -> Self {
        Self::builtin()
    }
}

impl PrimitiveLib {
    pub fn empty() -> Self {
        Self {
            types: BTreeMap::new(),
        }
    }

    /// The built-in library: polygons, polygons with explicit triangles,
    /// curves, points and non-surface payload primitives.
    pub fn builtin() -> Self {
        let mut lib = Self::empty();
        for kind in [
            "polygon", "poly", "face", "mesh", "tri", "triangle", "quad", "tet", "circle",
            "sphere", "tube", "grid", "box", "diamond", "star",
        ] {
            lib.register(Arc::new(PolygonPrimitive::new(kind)));
        }
        for kind in [
            "polyline", "line", "curve", "nurbs", "bezier", "spline", "surface",
        ] {
            lib.register(Arc::new(EmptyPrimitive::new(kind, true)));
        }
        for kind in ["point", "volume", "vdb", "packed"] {
            lib.register(Arc::new(EmptyPrimitive::new(kind, false)));
        }
        lib
    }

    /// Add a primitive type. Returns the handler it replaced, if any.
    pub fn register(
        &mut self,
        primitive: Arc<dyn PrimitiveType>,
    ) -> Option<Arc<dyn PrimitiveType>> {
        self.types.insert(primitive.kind().to_string(), primitive)
    }

    pub fn get(&self, kind: &str) -> Option<Arc<dyn PrimitiveType>> {
        self.types.get(kind).cloned()
    }

    pub fn kinds(&self) -> Vec<String> {
        self.types.keys().cloned().collect()
    }

    /// Tessellate every primitive. Registered types own their kind; a kind
    /// that is not registered falls back to the generic polygon fan (or its
    /// explicit triangles), so hand-built geometry never fails to draw.
    pub fn tessellate(&self, model: &GeoModel) -> Result<Tessellation, String> {
        let mut result = Tessellation {
            triangles: Vec::new(),
            prim_spans: Vec::with_capacity(model.prims.len()),
        };
        let fallback = PolygonPrimitive::new("polygon");
        for (index, prim) in model.prims.iter().enumerate() {
            let start = result.triangles.len();
            let context = PrimitiveContext { model, prim, index };
            let triangles = match self.types.get(&prim.kind) {
                Some(primitive) => primitive.tessellate(&context)?,
                None => fallback.tessellate(&context)?,
            };
            for tri in &triangles {
                for &point in tri {
                    if point as usize >= model.points.len() {
                        return Err(format!(
                            "primitive {index} (`{}`) returned point {point} of {}",
                            prim.kind,
                            model.points.len()
                        ));
                    }
                }
            }
            result.triangles.extend(triangles);
            result
                .prim_spans
                .push((start, result.triangles.len() - start));
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad_model() -> GeoModel {
        let mut model = GeoModel::new();
        for (x, z) in [
            (0.0, 0.0),
            (1.0, 0.0),
            (1.0, 1.0),
            (0.0, 1.0),
            (2.0, 0.0),
            (2.0, 1.0),
        ] {
            model.add_point(Vec3::new(x, 0.0, z));
        }
        model.add_polygon(&[0, 1, 2, 3]).unwrap();
        model.add_polygon(&[1, 4, 5, 2]).unwrap();
        model
    }

    #[test]
    fn typed_attributes_cover_every_class_and_reject_wrong_types() {
        let mut model = quad_model();
        let classes = [
            AttrClass::Point,
            AttrClass::Vertex,
            AttrClass::Prim,
            AttrClass::Detail,
        ];
        let types = [
            AttrType::Int,
            AttrType::Float,
            AttrType::Vector,
            AttrType::String,
            AttrType::Dict,
            AttrType::FloatArray,
            AttrType::VectorArray,
            AttrType::StringArray,
        ];
        for class in classes {
            let rows = model.rows(class);
            for (index, ty) in types.iter().enumerate() {
                let name = format!("{}_{}", class.label(), ty.label().replace(['[', ']'], "a"));
                let default = match ty {
                    AttrType::Int => AttrValue::Int(7),
                    AttrType::Float => AttrValue::Float(2.5),
                    AttrType::Vector => AttrValue::Vector(Vec3::new(1.0, 2.0, 3.0)),
                    AttrType::String => AttrValue::String("wood".to_string()),
                    AttrType::Dict => {
                        let mut dict = BTreeMap::new();
                        dict.insert("k".to_string(), serde_json::json!(1));
                        AttrValue::Dict(dict)
                    }
                    AttrType::FloatArray => AttrValue::FloatArray(vec![1.0, 2.0]),
                    AttrType::VectorArray => AttrValue::VectorArray(vec![Vec3::X, Vec3::Y]),
                    AttrType::StringArray => {
                        AttrValue::StringArray(vec!["a".to_string(), "b".to_string()])
                    }
                };
                model
                    .attrs_mut(class)
                    .define(&name, *ty, Some(default.clone()), rows, "test column")
                    .unwrap_or_else(|error| panic!("define {name}: {error}"));
                assert_eq!(model.attrs(class).ty(&name), Some(*ty));
                assert_eq!(model.attrs(class).default_of(&name), Some(&default));
                if rows > 0 {
                    assert_eq!(model.attrs(class).get(&name, 0), Some(default.clone()));
                }
                // A typed value of another type is rejected, never coerced.
                let wrong = AttrValue::Int(1);
                if *ty != AttrType::Int && rows > 0 {
                    assert!(model.attrs_mut(class).set(&name, 0, wrong).is_err());
                }
                let _ = index;
            }
        }
        // Setting one row keeps the column default everywhere else.
        model
            .point_attrs
            .set("point_float", 2, AttrValue::Float(9.5))
            .unwrap();
        assert_eq!(model.point_attrs.get_f32("point_float", 1), Some(2.5));
        assert_eq!(model.point_attrs.get_f32("point_float", 2), Some(9.5));
        // A second definition with another type fails.
        assert!(
            model
                .point_attrs
                .define("point_int", AttrType::Float, None, 6, "")
                .is_err()
        );
        // Updating a default keeps existing values and fills new rows.
        model
            .point_attrs
            .set_default("point_float", AttrValue::Float(4.0))
            .unwrap();
        model.add_point(Vec3::ZERO);
        assert_eq!(model.point_attrs.get_f32("point_float", 6), Some(4.0));
        assert_eq!(model.point_attrs.get_f32("point_float", 2), Some(9.5));
        model.validate().unwrap();
    }

    #[test]
    fn attribute_text_round_trips_every_type() {
        let cases = [
            (AttrType::Int, "42"),
            (AttrType::Float, "1.5"),
            (AttrType::Vector, "1, 2, 3"),
            (AttrType::String, "hello world"),
            (AttrType::Dict, "{\"a\": 1}"),
            (AttrType::FloatArray, "1, 2, 3"),
            (AttrType::VectorArray, "1,0,0; 0,1,0"),
            (AttrType::StringArray, "a, b, c"),
        ];
        for (ty, text) in cases {
            let value = AttrValue::from_text(ty, text).unwrap_or_else(|error| {
                panic!("{} from {text}: {error}", ty.label());
            });
            assert_eq!(value.ty(), ty);
        }
        assert!(AttrValue::from_text(AttrType::Int, "x").is_err());
        assert!(AttrValue::from_text(AttrType::Vector, "1,2").is_err());
        assert!(AttrValue::from_text(AttrType::Dict, "[1,2]").is_err());
    }

    #[test]
    fn groups_add_remove_and_promote_between_point_prim_and_vertex_classes() {
        let mut model = quad_model();
        // prim 0 = points 0..3 (vertices 0..3), prim 1 = points 1,4,5,2 (vertices 4..7)
        assert!(model.group_add(GroupClass::Point, "pins", 0).unwrap());
        assert!(!model.group_add(GroupClass::Point, "pins", 0).unwrap());
        model
            .group_add_many(GroupClass::Point, "pins", &[4, 5])
            .unwrap();
        assert_eq!(
            model
                .group_members(GroupClass::Point, "pins")
                .unwrap()
                .len(),
            3
        );
        assert!(model.group_contains(GroupClass::Point, "pins", 4));
        assert!(model.group_add(GroupClass::Point, "pins", 99).is_err());
        assert!(model.group_add(GroupClass::Vertex, "bad", 0).is_ok());
        assert!(model.group_add(GroupClass::Vertex, "bad", 99).is_err());

        // Point -> Vertex: vertices owned by points 0, 4 and 5.
        assert_eq!(
            model
                .promote_group(GroupClass::Point, GroupClass::Vertex, "pins", "pin_verts")
                .unwrap(),
            3
        );
        let verts = model
            .group_members(GroupClass::Vertex, "pin_verts")
            .unwrap();
        assert_eq!(verts.iter().copied().collect::<Vec<_>>(), vec![0, 5, 6]);

        // Vertex -> Primitive: prims owning vertices 0, 5 and 6.
        assert_eq!(
            model
                .promote_group(
                    GroupClass::Vertex,
                    GroupClass::Prim,
                    "pin_verts",
                    "pin_prims"
                )
                .unwrap(),
            2
        );
        // Point -> Primitive directly.
        assert_eq!(
            model
                .promote_group(
                    GroupClass::Point,
                    GroupClass::Prim,
                    "pins",
                    "pins_from_points"
                )
                .unwrap(),
            2
        );

        // Primitive -> Point and Primitive -> Vertex.
        model.group_delete(GroupClass::Prim, "pins_from_points");
        model.group_add(GroupClass::Prim, "one", 1).unwrap();
        assert_eq!(
            model
                .promote_group(GroupClass::Prim, GroupClass::Point, "one", "one_points")
                .unwrap(),
            4
        );
        let points = model
            .group_members(GroupClass::Point, "one_points")
            .unwrap();
        assert_eq!(points.iter().copied().collect::<Vec<_>>(), vec![1, 2, 4, 5]);
        assert_eq!(
            model
                .promote_group(GroupClass::Prim, GroupClass::Vertex, "one", "one_verts")
                .unwrap(),
            4
        );

        // Removal and rename keep membership first-class.
        assert!(model.group_remove(GroupClass::Point, "pins", 0).unwrap());
        assert!(!model.group_remove(GroupClass::Point, "pins", 0).unwrap());
        assert!(!model.group_contains(GroupClass::Point, "pins", 0));
        model
            .group_rename(GroupClass::Point, "pins", "held")
            .unwrap();
        assert!(model.group_members(GroupClass::Point, "pins").is_none());
        assert_eq!(
            model
                .group_members(GroupClass::Point, "held")
                .unwrap()
                .len(),
            2
        );
        assert!(
            model
                .promote_group(GroupClass::Point, GroupClass::Prim, "missing", "")
                .is_err()
        );
        model.validate().unwrap();
    }

    struct FlagPrimitive;

    impl PrimitiveType for FlagPrimitive {
        fn kind(&self) -> &str {
            "flag"
        }

        fn tessellate(&self, context: &PrimitiveContext<'_>) -> Result<Vec<[u32; 3]>, String> {
            // A custom kind of its own: two triangles stitched across the ring
            // instead of the polygon fan.
            let ring = context.ring();
            if ring.len() < 4 {
                return Ok(Vec::new());
            }
            Ok(vec![
                [ring[0], ring[2], ring[1]],
                [ring[0], ring[3], ring[2]],
            ])
        }
    }

    #[test]
    fn primitive_library_plugs_in_a_new_type_without_sop_changes() {
        let mut model = GeoModel::new();
        for position in [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
        ] {
            model.add_point(position);
        }
        model.add_prim("flag", &[0, 1, 2, 3], &[], false).unwrap();

        // Without a registered type the generic polygon fallback renders it.
        let generic = GeoModel::to_geometry(&model);
        assert_eq!(generic.tri_count(), 2);
        assert_eq!(generic.indices, vec![0, 1, 2, 0, 2, 3]);

        // Registering the type changes tessellation with no SOP or bridge edit.
        let mut lib = PrimitiveLib::builtin();
        assert!(lib.register(Arc::new(FlagPrimitive)).is_none());
        assert!(lib.kinds().iter().any(|kind| kind == "flag"));
        let tessellated = model.tessellate(&lib).unwrap();
        assert_eq!(tessellated.triangles, vec![[0, 2, 1], [0, 3, 2]]);
        let geometry = model.to_geometry_with(&lib).unwrap();
        assert_eq!(geometry.indices, vec![0, 2, 1, 0, 3, 2]);
        assert_eq!(geometry.tri_count(), 2);
        assert_eq!(geometry.active_topology().unwrap().prims[0].kind, "flag");
        // A second registration replaces the handler.
        lib.register(Arc::new(FlagPrimitive));
        assert_eq!(lib.kinds().iter().filter(|kind| *kind == "flag").count(), 1);
    }

    #[test]
    fn model_round_trips_typed_data_groups_and_topology_through_geometry() {
        let mut model = quad_model();
        model
            .point_attrs
            .insert_floats(
                "mass",
                3.0,
                vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
                "point mass",
            )
            .unwrap();
        model
            .point_attrs
            .insert_vectors(
                "Cd",
                Vec3::ONE,
                vec![Vec3::X, Vec3::Y, Vec3::Z, Vec3::ONE, Vec3::X, Vec3::Y],
                "",
            )
            .unwrap();
        model
            .vertex_attrs
            .insert_ints("corner", 9, vec![0, 1, 2, 3, 4, 5, 6, 7], "")
            .unwrap();
        model
            .prim_attrs
            .insert_values(
                "panel",
                AttrType::String,
                AttrValue::String("wood".to_string()),
                "",
                &[
                    AttrValue::String("metal".to_string()),
                    AttrValue::String("wood".to_string()),
                ],
            )
            .unwrap();
        model
            .detail_attrs
            .define(
                "source",
                AttrType::String,
                Some(AttrValue::String("procedural".to_string())),
                1,
                "where it came from",
            )
            .unwrap();
        model
            .group_add_many(GroupClass::Point, "pins", &[0, 4])
            .unwrap();
        model.group_add(GroupClass::Prim, "wood", 1).unwrap();
        model
            .group_add_many(GroupClass::Vertex, "edges", &[0, 5])
            .unwrap();

        let geometry = model.to_geometry_with(&PrimitiveLib::builtin()).unwrap();
        assert_eq!(geometry.point_count(), 6);
        assert_eq!(geometry.logical_prim_count(), 2);
        assert_eq!(geometry.logical_vertex_count(), 8);
        assert_eq!(
            geometry.attributes.floats["mass"],
            vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0]
        );
        assert_eq!(geometry.vertex_attributes.ints["corner"][0], 0);
        // Prim attribute is replicated over the two triangles of the quad.
        assert_eq!(geometry.prim_storage_count(), 4);
        assert_eq!(geometry.prim_attributes.strings["panel"][0], "metal");
        assert_eq!(geometry.prim_attributes.strings["panel"][2], "wood");
        assert_eq!(
            geometry.detail_attributes.strings["source"][0],
            "procedural"
        );
        assert_eq!(geometry.point_group("pins"), vec![0, 4]);
        assert_eq!(geometry.prim_group("wood"), vec![1]);

        let back = GeoModel::from_geometry(&geometry);
        assert_eq!(back.points, model.points);
        assert_eq!(back.vertex_count(), model.vertex_count());
        assert_eq!(back.prim_count(), model.prim_count());
        assert_eq!(back.groups.len(), model.groups.len());
        // The bridge materialises the standard N and pscale point columns.
        assert_eq!(back.point_attrs.ty("N"), Some(AttrType::Vector));
        assert_eq!(back.point_attrs.ty("pscale"), Some(AttrType::Float));
        back.validate().unwrap();
        assert_eq!(back.point_attrs.get_f32("mass", 2), Some(5.0));
        assert_eq!(
            back.point_attrs.default_of("mass"),
            Some(&AttrValue::Float(3.0))
        );
        assert_eq!(back.point_attrs.description("mass"), Some("point mass"));
        assert_eq!(back.vertex_attrs.get_i32("corner", 3), Some(3));
        assert_eq!(
            back.vertex_attrs.default_of("corner"),
            Some(&AttrValue::Int(9))
        );
        assert_eq!(
            back.prim_attrs.get_string("panel", 0).as_deref(),
            Some("metal")
        );
        assert_eq!(
            back.prim_attrs.get_string("panel", 1).as_deref(),
            Some("wood")
        );
        assert_eq!(
            back.detail_attrs.get_string("source", 0).as_deref(),
            Some("procedural")
        );
        assert_eq!(
            back.detail_attrs.default_of("source"),
            Some(&AttrValue::String("procedural".to_string()))
        );
        assert_eq!(
            back.group_members(GroupClass::Point, "pins")
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![0, 4]
        );
        assert_eq!(
            back.group_members(GroupClass::Prim, "wood")
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![1]
        );
        assert_eq!(
            back.group_members(GroupClass::Vertex, "edges")
                .unwrap()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            vec![0, 5]
        );
        assert_eq!(back.prims[0].kind, "polygon");
        assert_eq!(back.prims[1].kind, "polygon");
        assert_eq!(back.prim_points(1), vec![1, 4, 5, 2]);
    }

    #[test]
    fn custom_primitive_kind_survives_geometry_serialization() {
        let mut model = quad_model();
        model.add_prim("flag", &[0, 1, 2, 3], &[], false).unwrap();
        let geometry = model.to_geometry();
        let json = serde_json::to_string(&geometry).expect("serialize geometry");
        let restored: Geometry = serde_json::from_str(&json).expect("deserialize geometry");
        let back = GeoModel::from_geometry(&restored);
        assert!(back.prims.iter().any(|prim| prim.kind == "flag"));
        assert_eq!(back.points, model.points);
    }

    #[test]
    fn geometry_from_existing_generators_converts_without_loss() {
        let grid = crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), 3);
        let model = GeoModel::from_geometry(&grid);
        model.validate().unwrap();
        assert_eq!(model.points.len(), grid.point_count());
        assert_eq!(model.prims.len(), grid.logical_prim_count());
        let back = model.to_geometry();
        assert_eq!(back.point_count(), grid.point_count());
        assert_eq!(back.tri_count(), grid.tri_count());
        assert_eq!(back.logical_prim_count(), grid.logical_prim_count());
        assert_eq!(back.logical_polygons(), grid.logical_polygons());
        // Re-reading the rebuilt geometry gives the same model counts.
        let again = GeoModel::from_geometry(&back);
        assert_eq!(again.summary(), model.summary());
        again.validate().unwrap();
    }
}
