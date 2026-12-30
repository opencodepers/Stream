//! Attribute data-depth operators: Attribute Expression, Attribute Cast and
//! Group Expression.
//!
//! Attribute Expression runs one VEX snippet per element of a class (or once
//! for Detail), restricted to an optional group, with the node's editable ramp
//! available through `chramp(t)`. Attribute Cast converts any attribute column
//! between all eight stored types on any class. Group Expression evaluates a
//! VEX predicate per point, primitive, vertex or edge and writes the matching
//! elements into a named group.

use std::collections::BTreeMap;

use glam::Vec3;

use crate::geometry::Geometry;
use crate::nodes::{NodeKind, Values};
use crate::sop_attr::{Column, class_table, class_table_mut, row_count, take_any};

const CLASS_NAMES: [&str; 4] = ["point", "primitive", "detail", "vertex"];

/// Run one of the data-depth operators, or return `None` for every other kind.
pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Option<Geometry> {
    let label = match kind {
        NodeKind::AttributeExpression => "Attribute Expression",
        NodeKind::AttributeCast => "Attribute Cast",
        NodeKind::GroupExpression => "Group Expression",
        _ => return None,
    };
    let Some(input) = inputs.first().copied().flatten() else {
        crate::cook::report_current(format!("{label}: input is not connected."));
        return Some(Geometry::new());
    };
    Some(match kind {
        NodeKind::AttributeExpression => attribute_expression(input, p),
        NodeKind::AttributeCast => attribute_cast(input, p),
        _ => group_expression(input, p),
    })
}

// ---- Attribute Expression ------------------------------------------------------

/// VEXpression, Class (Point, Primitive, Vertex, Detail), Group, Ramp.
fn attribute_expression(source: &Geometry, p: &Values) -> Geometry {
    let source_code = p.string(0);
    if source_code.trim().is_empty() {
        crate::cook::report_current("Attribute Expression: the VEXpression is empty.");
        return source.clone();
    }
    let mode = crate::vex::RunMode::from_index(p.ev(1).min(3));
    crate::vex::set_ramp(p.ramp(3));
    match crate::vex::run_mode_in_group(source_code, source, mode, p.string(2)) {
        Ok(out) => out,
        Err(error) => {
            crate::cook::report_current(format!("Attribute Expression: {error}"));
            source.clone()
        }
    }
}

// ---- Attribute Cast ------------------------------------------------------------

/// One attribute value lifted out of its column for conversion.
#[derive(Clone, Debug)]
enum Cell {
    Float(f32),
    Int(i32),
    Vector(Vec3),
    Array(Vec<f32>),
    VectorArray(Vec<Vec3>),
    String(String),
    Dict(BTreeMap<String, serde_json::Value>),
    StringArray(Vec<String>),
}

fn cell_at(column: &Column, row: usize) -> Cell {
    fn pick<T: Clone + Default>(values: &[T], row: usize) -> T {
        values.get(row).cloned().unwrap_or_default()
    }
    match column {
        Column::Float(values) => Cell::Float(values.get(row).copied().unwrap_or(0.0)),
        Column::Int(values) => Cell::Int(values.get(row).copied().unwrap_or(0)),
        Column::Vector(values) => Cell::Vector(pick(values, row)),
        Column::Array(values) => Cell::Array(pick(values, row)),
        Column::VectorArray(values) => Cell::VectorArray(pick(values, row)),
        Column::String(values) => Cell::String(pick(values, row)),
        Column::Dict(values) => Cell::Dict(pick(values, row)),
        Column::StringArray(values) => Cell::StringArray(pick(values, row)),
    }
}

fn format_number(value: f32) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    if (value - value.round()).abs() < 1e-6 && value.abs() < 1_000_000.0 {
        format!("{}", value.round() as i64)
    } else {
        let text = format!("{value:.6}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn format_vector(value: Vec3) -> String {
    format!(
        "{} {} {}",
        format_number(value.x),
        format_number(value.y),
        format_number(value.z)
    )
}

pub(crate) fn parse_vector(text: &str) -> Option<Vec3> {
    let cleaned = text
        .trim()
        .trim_matches(|c| c == '{' || c == '}' || c == '(' || c == ')');
    let numbers: Vec<f32> = cleaned
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<f32>())
        .collect::<Result<Vec<f32>, _>>()
        .ok()?;
    match numbers.len() {
        0 => None,
        1 => Some(Vec3::splat(numbers[0])),
        _ => Some(Vec3::new(
            numbers[0],
            numbers.get(1).copied().unwrap_or(0.0),
            numbers.get(2).copied().unwrap_or(0.0),
        )),
    }
}

fn parse_numbers(text: &str) -> Vec<f32> {
    text.trim()
        .trim_matches(|c| c == '[' || c == ']' || c == '{' || c == '}')
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<f32>().ok())
        .collect()
}

/// Result of one conversion, plus a readable reason when the text could not be
/// parsed (the converted value still falls back to zero so the cook continues).
type Converted<T> = (T, Option<String>);

fn to_float(cell: &Cell) -> Converted<f32> {
    match cell {
        Cell::Float(value) => (*value, None),
        Cell::Int(value) => (*value as f32, None),
        Cell::Vector(value) => (value.length(), None),
        Cell::Array(values) => (values.first().copied().unwrap_or(0.0), None),
        Cell::VectorArray(values) => (values.first().map_or(0.0, |v| v.length()), None),
        Cell::String(text) => match parse_numbers(text).first() {
            Some(value) => (*value, None),
            None if text.trim().is_empty() => (0.0, None),
            None => (0.0, Some(format!("`{text}` is not a number"))),
        },
        Cell::Dict(map) => (
            map.get("value")
                .and_then(serde_json::Value::as_f64)
                .map_or(0.0, |value| value as f32),
            None,
        ),
        Cell::StringArray(values) => match values
            .first()
            .map(|text| parse_numbers(text))
            .and_then(|numbers| numbers.first().copied())
        {
            Some(value) => (value, None),
            None => (0.0, None),
        },
    }
}

fn to_int(cell: &Cell) -> Converted<i32> {
    match cell {
        Cell::Int(value) => (*value, None),
        Cell::String(text) if !text.trim().is_empty() && text.trim().parse::<i32>().is_err() => {
            let (value, error) = to_float(cell);
            (value.round() as i32, error)
        }
        _ => {
            let (value, error) = to_float(cell);
            (value.round() as i32, error)
        }
    }
}

fn to_vector(cell: &Cell) -> Converted<Vec3> {
    match cell {
        Cell::Float(value) => (Vec3::splat(*value), None),
        Cell::Int(value) => (Vec3::splat(*value as f32), None),
        Cell::Vector(value) => (*value, None),
        Cell::Array(values) => (
            Vec3::new(
                values.first().copied().unwrap_or(0.0),
                values.get(1).copied().unwrap_or(0.0),
                values.get(2).copied().unwrap_or(0.0),
            ),
            None,
        ),
        Cell::VectorArray(values) => (values.first().copied().unwrap_or(Vec3::ZERO), None),
        Cell::String(text) => match parse_vector(text) {
            Some(value) => (value, None),
            None if text.trim().is_empty() => (Vec3::ZERO, None),
            None => (Vec3::ZERO, Some(format!("`{text}` is not a vector"))),
        },
        Cell::Dict(map) => {
            let axis = |key: &str| {
                map.get(key)
                    .and_then(serde_json::Value::as_f64)
                    .map_or(0.0, |value| value as f32)
            };
            if map.contains_key("x") || map.contains_key("y") || map.contains_key("z") {
                (Vec3::new(axis("x"), axis("y"), axis("z")), None)
            } else {
                (Vec3::splat(axis("value")), None)
            }
        }
        Cell::StringArray(values) => match values.first().and_then(|text| parse_vector(text)) {
            Some(value) => (value, None),
            None => (Vec3::ZERO, None),
        },
    }
}

fn to_array(cell: &Cell) -> Converted<Vec<f32>> {
    match cell {
        Cell::Float(value) => (vec![*value], None),
        Cell::Int(value) => (vec![*value as f32], None),
        Cell::Vector(value) => (vec![value.x, value.y, value.z], None),
        Cell::Array(values) => (values.clone(), None),
        Cell::VectorArray(values) => (values.iter().flat_map(|v| [v.x, v.y, v.z]).collect(), None),
        Cell::String(text) => (parse_numbers(text), None),
        Cell::Dict(map) => (
            map.values()
                .filter_map(serde_json::Value::as_f64)
                .map(|v| v as f32)
                .collect(),
            None,
        ),
        Cell::StringArray(values) => (
            values.iter().flat_map(|text| parse_numbers(text)).collect(),
            None,
        ),
    }
}

fn to_vector_array(cell: &Cell) -> Converted<Vec<Vec3>> {
    match cell {
        Cell::Float(value) => (vec![Vec3::splat(*value)], None),
        Cell::Int(value) => (vec![Vec3::splat(*value as f32)], None),
        Cell::Vector(value) => (vec![*value], None),
        Cell::Array(values) => (
            values
                .chunks(3)
                .map(|chunk| {
                    Vec3::new(
                        chunk.first().copied().unwrap_or(0.0),
                        chunk.get(1).copied().unwrap_or(0.0),
                        chunk.get(2).copied().unwrap_or(0.0),
                    )
                })
                .collect(),
            None,
        ),
        Cell::VectorArray(values) => (values.clone(), None),
        Cell::String(text) => (text.split(';').filter_map(parse_vector).collect(), None),
        Cell::Dict(map) => (
            map.get("values")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            let array = item.as_array()?;
                            Some(Vec3::new(
                                array.first()?.as_f64()? as f32,
                                array.get(1)?.as_f64()? as f32,
                                array.get(2)?.as_f64()? as f32,
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default(),
            None,
        ),
        Cell::StringArray(values) => (
            values
                .iter()
                .filter_map(|text| parse_vector(text))
                .collect(),
            None,
        ),
    }
}

fn to_string(cell: &Cell) -> Converted<String> {
    let text = match cell {
        Cell::Float(value) => format_number(*value),
        Cell::Int(value) => value.to_string(),
        Cell::Vector(value) => format_vector(*value),
        Cell::Array(values) => values
            .iter()
            .map(|value| format_number(*value))
            .collect::<Vec<_>>()
            .join(", "),
        Cell::VectorArray(values) => values
            .iter()
            .map(|value| format_vector(*value))
            .collect::<Vec<_>>()
            .join("; "),
        Cell::String(text) => text.clone(),
        Cell::Dict(map) => serde_json::to_string(map).unwrap_or_else(|_| "{}".to_string()),
        Cell::StringArray(values) => values.join(", "),
    };
    (text, None)
}

fn to_string_array(cell: &Cell) -> Converted<Vec<String>> {
    match cell {
        Cell::StringArray(values) => (values.clone(), None),
        Cell::String(text) => (vec![text.clone()], None),
        Cell::Array(values) => (
            values.iter().map(|value| format_number(*value)).collect(),
            None,
        ),
        Cell::VectorArray(values) => (
            values.iter().map(|value| format_vector(*value)).collect(),
            None,
        ),
        Cell::Dict(map) => (
            vec![serde_json::to_string(map).unwrap_or_else(|_| "{}".to_string())],
            None,
        ),
        _ => {
            let (text, error) = to_string(cell);
            (vec![text], error)
        }
    }
}

fn to_dict(cell: &Cell) -> Converted<BTreeMap<String, serde_json::Value>> {
    let mut map = BTreeMap::new();
    match cell {
        Cell::Dict(existing) => return (existing.clone(), None),
        Cell::Float(value) => {
            map.insert("value".to_string(), serde_json::Value::from(*value as f64));
        }
        Cell::Int(value) => {
            map.insert("value".to_string(), serde_json::Value::from(*value));
        }
        Cell::Vector(value) => {
            map.insert("x".to_string(), serde_json::Value::from(value.x as f64));
            map.insert("y".to_string(), serde_json::Value::from(value.y as f64));
            map.insert("z".to_string(), serde_json::Value::from(value.z as f64));
        }
        Cell::String(text) => {
            map.insert("value".to_string(), serde_json::Value::from(text.clone()));
        }
        Cell::Array(values) => {
            map.insert(
                "values".to_string(),
                serde_json::Value::from(values.iter().map(|v| *v as f64).collect::<Vec<_>>()),
            );
        }
        Cell::VectorArray(values) => {
            map.insert(
                "values".to_string(),
                serde_json::Value::from(
                    values
                        .iter()
                        .map(|v| vec![v.x as f64, v.y as f64, v.z as f64])
                        .collect::<Vec<_>>(),
                ),
            );
        }
        Cell::StringArray(values) => {
            map.insert(
                "values".to_string(),
                serde_json::Value::from(values.clone()),
            );
        }
    }
    (map, None)
}

/// Convert one column to the target type. `to_type` follows the Attribute
/// Create menu: Float, Vector, Integer, String, Dictionary, Array,
/// Vector Array, String Array.
fn convert_column(column: &Column, rows: usize, to_type: usize) -> (Column, Option<String>) {
    let mut error: Option<String> = None;
    let mut note = |reason: Option<String>| {
        if error.is_none() {
            error = reason;
        }
    };
    let converted = match to_type {
        1 => Column::Vector(
            (0..rows)
                .map(|row| {
                    let (value, reason) = to_vector(&cell_at(column, row));
                    note(reason);
                    value
                })
                .collect(),
        ),
        2 => Column::Int(
            (0..rows)
                .map(|row| {
                    let (value, reason) = to_int(&cell_at(column, row));
                    note(reason);
                    value
                })
                .collect(),
        ),
        3 => Column::String(
            (0..rows)
                .map(|row| {
                    let (value, reason) = to_string(&cell_at(column, row));
                    note(reason);
                    value
                })
                .collect(),
        ),
        4 => Column::Dict(
            (0..rows)
                .map(|row| {
                    let (value, reason) = to_dict(&cell_at(column, row));
                    note(reason);
                    value
                })
                .collect(),
        ),
        5 => Column::Array(
            (0..rows)
                .map(|row| {
                    let (value, reason) = to_array(&cell_at(column, row));
                    note(reason);
                    value
                })
                .collect(),
        ),
        6 => Column::VectorArray(
            (0..rows)
                .map(|row| {
                    let (value, reason) = to_vector_array(&cell_at(column, row));
                    note(reason);
                    value
                })
                .collect(),
        ),
        7 => Column::StringArray(
            (0..rows)
                .map(|row| {
                    let (value, reason) = to_string_array(&cell_at(column, row));
                    note(reason);
                    value
                })
                .collect(),
        ),
        _ => Column::Float(
            (0..rows)
                .map(|row| {
                    let (value, reason) = to_float(&cell_at(column, row));
                    note(reason);
                    value
                })
                .collect(),
        ),
    };
    (converted, error)
}

/// Attribute, To, To Type, Class.
fn attribute_cast(source: &Geometry, p: &Values) -> Geometry {
    let from = p.string(0).trim();
    if from.is_empty() {
        crate::cook::report_current("Attribute Cast: name the attribute to convert.");
        return source.clone();
    }
    let to = match p.string(1).trim() {
        "" => from,
        name => name,
    };
    let class = p.ev(3).min(3);
    let Some(column) = take_any(source, class, from) else {
        crate::cook::report_current(format!(
            "Attribute Cast: {} attribute `{from}` was not found.",
            CLASS_NAMES[class]
        ));
        return source.clone();
    };
    let rows = row_count(source, class).max(column.len());
    let (converted, error) = convert_column(&column, rows, p.ev(2).min(7));
    let mut out = source.clone();
    let description = class_table(source, class).meta_of(from).description;
    converted.write(class_table_mut(&mut out, class), to);
    if !description.is_empty() {
        class_table_mut(&mut out, class).set_description(to, &description);
    }
    if let Some(error) = error {
        crate::cook::report_current(format!("Attribute Cast: {error}."));
    }
    out
}

// ---- Group Expression ----------------------------------------------------------

/// Group, VEXpression, Class (Point, Primitive, Vertex, Edge), Merge, Invert.
fn group_expression(source: &Geometry, p: &Values) -> Geometry {
    let group = p.string(0).trim();
    if group.is_empty() {
        crate::cook::report_current("Group Expression: name the group to write.");
        return source.clone();
    }
    let code = p.string(1);
    if code.trim().is_empty() {
        crate::cook::report_current("Group Expression: the VEXpression is empty.");
        return source.clone();
    }
    let class = p.ev(2).min(3);
    let merge = p.bv(3);
    let invert = p.bv(4);
    let mut out = source.clone();
    let select = |truthy: bool| truthy != invert;
    match class {
        0 => {
            let flags =
                match crate::vex::group_expression(code, source, crate::vex::RunMode::Points) {
                    Ok(flags) => flags,
                    Err(error) => {
                        crate::cook::report_current(format!("Group Expression: {error}"));
                        return source.clone();
                    }
                };
            let mut members: Vec<u32> = if merge {
                out.groups.points.remove(group).unwrap_or_default()
            } else {
                Vec::new()
            };
            for (index, truthy) in flags.iter().enumerate() {
                if select(*truthy) {
                    members.push(index as u32);
                }
            }
            members.sort_unstable();
            members.dedup();
            out.groups.points.insert(group.to_string(), members);
        }
        1 => {
            let flags =
                match crate::vex::group_expression(code, source, crate::vex::RunMode::Primitives) {
                    Ok(flags) => flags,
                    Err(error) => {
                        crate::cook::report_current(format!("Group Expression: {error}"));
                        return source.clone();
                    }
                };
            let mut members: Vec<u32> = if merge {
                out.prim_groups.remove(group).unwrap_or_default()
            } else {
                Vec::new()
            };
            for (index, truthy) in flags.iter().enumerate() {
                if select(*truthy) {
                    members.push(index as u32);
                }
            }
            members.sort_unstable();
            members.dedup();
            out.prim_groups.insert(group.to_string(), members);
        }
        2 => {
            let flags =
                match crate::vex::group_expression(code, source, crate::vex::RunMode::Vertices) {
                    Ok(flags) => flags,
                    Err(error) => {
                        crate::cook::report_current(format!("Group Expression: {error}"));
                        return source.clone();
                    }
                };
            let mut members: Vec<u32> = if merge {
                out.vertex_groups.corners.remove(group).unwrap_or_default()
            } else {
                Vec::new()
            };
            for (logical, truthy) in flags.iter().enumerate() {
                if select(*truthy)
                    && let Some(corner) = vertex_corner_for_logical(source, logical)
                {
                    members.push(corner);
                }
            }
            members.sort_unstable();
            members.dedup();
            out.vertex_groups.corners.insert(group.to_string(), members);
        }
        _ => {
            // Edges have no VEX run mode: evaluate over one temporary point per
            // unique edge, placed at the edge midpoint with the first endpoint's
            // attributes, and map each true result back to its point pair.
            let edges = source.unique_edges();
            let probe = edge_probe_geometry(source, &edges);
            let flags =
                match crate::vex::group_expression(code, &probe, crate::vex::RunMode::Points) {
                    Ok(flags) => flags,
                    Err(error) => {
                        crate::cook::report_current(format!("Group Expression: {error}"));
                        return source.clone();
                    }
                };
            let mut members: Vec<[u32; 2]> = if merge {
                out.edge_groups.edges.remove(group).unwrap_or_default()
            } else {
                Vec::new()
            };
            for (index, edge) in edges.iter().enumerate() {
                if flags.get(index).copied().unwrap_or(false) != invert {
                    members.push(*edge);
                }
            }
            members.sort_unstable();
            members.dedup();
            out.edge_groups.edges.insert(group.to_string(), members);
        }
    }
    out
}

fn vertex_corner_for_logical(geo: &Geometry, logical: usize) -> Option<u32> {
    let topology = geo.active_topology();
    for corner in 0..geo.indices.len() {
        if let Some((prim, local)) = geo.render_corner_location(corner) {
            let base: usize = topology
                .map(|topology| {
                    topology.prims[..prim.min(topology.prims.len())]
                        .iter()
                        .map(|record| record.points.len())
                        .sum()
                })
                .unwrap_or(prim * 3);
            if base + local == logical {
                return Some(corner as u32);
            }
        }
    }
    None
}

/// One temporary point per edge: midpoint position, averaged normal and colour,
/// and every point attribute copied from the edge's lower-index endpoint so an
/// edge expression can read `@height`, `@material` and so on.
fn edge_probe_geometry(source: &Geometry, edges: &[[u32; 2]]) -> Geometry {
    let mut probe = Geometry::with_capacity(edges.len(), 0);
    for edge in edges {
        let a = edge[0] as usize;
        let b = edge[1] as usize;
        let (Some(pa), Some(pb)) = (source.positions.get(a), source.positions.get(b)) else {
            continue;
        };
        let normal = source.normals.get(a).copied().unwrap_or(Vec3::Y)
            + source.normals.get(b).copied().unwrap_or(Vec3::Y);
        let color = source.colors.get(a).copied().unwrap_or(Vec3::ONE)
            + source.colors.get(b).copied().unwrap_or(Vec3::ONE);
        probe.add_point(
            (*pa + *pb) * 0.5,
            normal.normalize_or_zero(),
            color * 0.5,
            source.pscale.get(a).copied().unwrap_or(1.0),
        );
    }
    let pick = |index: usize| edges.get(index).map_or(0, |edge| edge[0] as usize);
    let rows = probe.point_count();
    for (name, values) in &source.attributes.floats {
        probe.attributes.floats.insert(
            name.clone(),
            (0..rows)
                .map(|row| values.get(pick(row)).copied().unwrap_or(0.0))
                .collect(),
        );
    }
    for (name, values) in &source.attributes.ints {
        probe.attributes.ints.insert(
            name.clone(),
            (0..rows)
                .map(|row| values.get(pick(row)).copied().unwrap_or(0))
                .collect(),
        );
    }
    for (name, values) in &source.attributes.vectors {
        probe.attributes.vectors.insert(
            name.clone(),
            (0..rows)
                .map(|row| values.get(pick(row)).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        );
    }
    for (name, values) in &source.attributes.arrays {
        probe.attributes.arrays.insert(
            name.clone(),
            (0..rows)
                .map(|row| values.get(pick(row)).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, values) in &source.attributes.vector_arrays {
        probe.attributes.vector_arrays.insert(
            name.clone(),
            (0..rows)
                .map(|row| values.get(pick(row)).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, values) in &source.attributes.strings {
        probe.attributes.strings.insert(
            name.clone(),
            (0..rows)
                .map(|row| values.get(pick(row)).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, values) in &source.attributes.dicts {
        probe.attributes.dicts.insert(
            name.clone(),
            (0..rows)
                .map(|row| values.get(pick(row)).cloned().unwrap_or_default())
                .collect(),
        );
    }
    for (name, values) in &source.attributes.string_arrays {
        probe.attributes.string_arrays.insert(
            name.clone(),
            (0..rows)
                .map(|row| values.get(pick(row)).cloned().unwrap_or_default())
                .collect(),
        );
    }
    probe
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attributes::AttrMeta;
    use crate::nodes::{NodeKind, Value};

    fn grid() -> Geometry {
        let mut geo = crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), 2);
        let count = geo.point_count();
        geo.attributes.floats.insert(
            "height".to_string(),
            (0..count).map(|i| i as f32 / 8.0).collect(),
        );
        geo
    }

    fn eval(kind: NodeKind, geo: &Geometry, values: Vec<Value>) -> Geometry {
        // Operators report through the cook context the graph sets up.
        crate::cook::begin("t");
        let out = run(kind, &[Some(geo)], &Values(values)).expect("a data operator");
        crate::cook::end();
        out
    }

    #[test]
    fn attribute_expression_runs_per_point_and_uses_the_ramp() {
        let source = grid();
        let expr = eval(
            NodeKind::AttributeExpression,
            &source,
            vec![
                Value::Text("@height = chramp(@height);".to_string()),
                Value::Enum(0),
                Value::Text(String::new()),
                Value::Ramp(vec![(0.0, 0.0), (0.5, 2.0), (1.0, 1.0)]),
            ],
        );
        let heights = &expr.attributes.floats["height"];
        assert!((heights[0] - 0.0).abs() < 1e-5);
        assert!((heights[4] - 2.0).abs() < 1e-5);
        assert!((heights[8] - 1.0).abs() < 1e-5);
        assert!(crate::cook::error_for("t").is_none());
    }

    #[test]
    fn attribute_expression_writes_strings_dicts_and_arrays_from_vex() {
        let source = grid();
        let expr = eval(
            NodeKind::AttributeExpression,
            &source,
            vec![
                Value::Text(
                    "s@label = sprintf(\"p%d\", @ptnum);\nf[]@weights = { @height, 2.0 };\nd@info = {\"n\": @ptnum};"
                        .to_string(),
                ),
                Value::Enum(0),
                Value::Text(String::new()),
                Value::Ramp(vec![(0.0, 0.0), (1.0, 1.0)]),
            ],
        );
        assert_eq!(
            expr.attributes.string("label", 3),
            Some("p3"),
            "cook error: {:?}",
            crate::cook::error_for("t")
        );
        assert_eq!(
            expr.attributes.arrays.get("weights").map(|c| c[2].clone()),
            Some(vec![0.25, 2.0])
        );
        let info = expr.attributes.dict("info", 1).expect("dict written");
        assert_eq!(info.get("n").and_then(serde_json::Value::as_f64), Some(1.0));
    }

    #[test]
    fn attribute_expression_respects_point_groups_and_reports_compile_errors() {
        let mut source = grid();
        source
            .groups
            .points
            .insert("first_two".to_string(), vec![0, 1]);
        let out = eval(
            NodeKind::AttributeExpression,
            &source,
            vec![
                Value::Text("@height = 99.0;".to_string()),
                Value::Enum(0),
                Value::Text("first_two".to_string()),
                Value::Ramp(vec![(0.0, 0.0), (1.0, 1.0)]),
            ],
        );
        assert_eq!(out.attributes.floats["height"][0], 99.0);
        assert_eq!(out.attributes.floats["height"][1], 99.0);
        assert!(out.attributes.floats["height"][2] < 1.0);
        let broken = eval(
            NodeKind::AttributeExpression,
            &source,
            vec![
                Value::Text("@height = ;".to_string()),
                Value::Enum(0),
                Value::Text(String::new()),
                Value::Ramp(vec![(0.0, 0.0), (1.0, 1.0)]),
            ],
        );
        assert_eq!(
            broken.attributes.floats["height"],
            source.attributes.floats["height"]
        );
        assert!(
            crate::cook::error_for("t")
                .unwrap_or_default()
                .contains("Attribute Expression")
        );
    }

    #[test]
    fn attribute_cast_converts_every_type_on_any_class_and_keeps_metadata() {
        let mut source = grid();
        source.attributes.set_description("height", "wave height");
        // Float -> String
        let out = eval(
            NodeKind::AttributeCast,
            &source,
            vec![
                Value::Text("height".to_string()),
                Value::Text("height_text".to_string()),
                Value::Enum(3),
                Value::Enum(0),
            ],
        );
        assert_eq!(out.attributes.string("height_text", 4), Some("0.5"));
        assert_eq!(
            out.attributes.meta_of("height_text").description,
            "wave height"
        );
        assert!(out.attributes.floats.contains_key("height"));
        // String -> Vector, then Vector -> Float (length)
        let out = eval(
            NodeKind::AttributeCast,
            &out,
            vec![
                Value::Text("height_text".to_string()),
                Value::Text("v".to_string()),
                Value::Enum(1),
                Value::Enum(0),
            ],
        );
        assert_eq!(out.attributes.vectors["v"][4], Vec3::splat(0.5));
        // Float -> Dictionary
        let dict = eval(
            NodeKind::AttributeCast,
            &source,
            vec![
                Value::Text("height".to_string()),
                Value::Text("info".to_string()),
                Value::Enum(4),
                Value::Enum(0),
            ],
        );
        assert_eq!(
            dict.attributes
                .dict("info", 4)
                .unwrap()
                .get("value")
                .and_then(serde_json::Value::as_f64),
            Some(0.5)
        );
        // Float -> Array -> Vector Array -> String Array
        let array = eval(
            NodeKind::AttributeCast,
            &source,
            vec![
                Value::Text("height".to_string()),
                Value::Text("a".to_string()),
                Value::Enum(5),
                Value::Enum(0),
            ],
        );
        assert_eq!(array.attributes.arrays["a"][2], vec![0.25]);
        let varray = eval(
            NodeKind::AttributeCast,
            &array,
            vec![
                Value::Text("a".to_string()),
                Value::Text("va".to_string()),
                Value::Enum(6),
                Value::Enum(0),
            ],
        );
        assert_eq!(
            varray.attributes.vector_arrays["va"][2],
            vec![Vec3::new(0.25, 0.0, 0.0)]
        );
        let sarray = eval(
            NodeKind::AttributeCast,
            &varray,
            vec![
                Value::Text("va".to_string()),
                Value::Text("sa".to_string()),
                Value::Enum(7),
                Value::Enum(0),
            ],
        );
        assert_eq!(
            sarray.attributes.string_arrays["sa"][2],
            vec!["0.25 0 0".to_string()]
        );
        // Primitive class: promote a point attribute first, then cast it.
        let mut prim = source.clone();
        prim.prim_attributes
            .floats
            .insert("prim_h".to_string(), vec![0.25; prim.prim_storage_count()]);
        let cast = eval(
            NodeKind::AttributeCast,
            &prim,
            vec![
                Value::Text("prim_h".to_string()),
                Value::Text(String::new()),
                Value::Enum(2),
                Value::Enum(1),
            ],
        );
        assert!(cast.prim_attributes.ints.contains_key("prim_h"));
        assert_eq!(cast.prim_attributes.ints["prim_h"][0], 0);
        // Missing attribute is a reported error, not a silent no-op.
        let missing = eval(
            NodeKind::AttributeCast,
            &source,
            vec![
                Value::Text("nope".to_string()),
                Value::Text(String::new()),
                Value::Enum(0),
                Value::Enum(0),
            ],
        );
        assert!(missing.attributes.floats.contains_key("height"));
        assert!(
            crate::cook::error_for("t")
                .unwrap_or_default()
                .contains("nope")
        );
        let _ = AttrMeta::default();
    }

    #[test]
    fn group_expression_builds_point_prim_vertex_and_edge_groups() {
        let mut source = grid();
        let count = source.point_count();
        source
            .attributes
            .floats
            .insert("height".to_string(), (0..count).map(|i| i as f32).collect());
        let points = eval(
            NodeKind::GroupExpression,
            &source,
            vec![
                Value::Text("high".to_string()),
                Value::Text("@height >= 6".to_string()),
                Value::Enum(0),
                Value::Bool(false),
                Value::Bool(false),
            ],
        );
        assert_eq!(points.groups.points["high"], vec![6, 7, 8]);
        let merged = eval(
            NodeKind::GroupExpression,
            &points,
            vec![
                Value::Text("high".to_string()),
                Value::Text("@height < 2".to_string()),
                Value::Enum(0),
                Value::Bool(true),
                Value::Bool(false),
            ],
        );
        assert_eq!(merged.groups.points["high"], vec![0, 1, 6, 7, 8]);
        let inverted = eval(
            NodeKind::GroupExpression,
            &source,
            vec![
                Value::Text("low".to_string()),
                Value::Text("@group = 1; if (@height > 3) @group = 0;".to_string()),
                Value::Enum(0),
                Value::Bool(false),
                Value::Bool(false),
            ],
        );
        assert_eq!(inverted.groups.points["low"], vec![0, 1, 2, 3]);
        let prim = eval(
            NodeKind::GroupExpression,
            &source,
            vec![
                Value::Text("prim_mid".to_string()),
                Value::Text("@primnum % 2 == 0".to_string()),
                Value::Enum(1),
                Value::Bool(false),
                Value::Bool(false),
            ],
        );
        let expected: Vec<u32> = (0..source.logical_prim_count() as u32)
            .filter(|i| i % 2 == 0)
            .collect();
        assert_eq!(prim.prim_groups["prim_mid"], expected);
        let vertex = eval(
            NodeKind::GroupExpression,
            &source,
            vec![
                Value::Text("corner".to_string()),
                Value::Text("@vtxnum == 0".to_string()),
                Value::Enum(2),
                Value::Bool(false),
                Value::Bool(false),
            ],
        );
        // Logical vertex 0 is the first corner of the first triangle.
        assert_eq!(vertex.vertex_groups.corners["corner"], vec![0]);
        let edge = eval(
            NodeKind::GroupExpression,
            &source,
            vec![
                Value::Text("north".to_string()),
                Value::Text("@P.z > 0.6".to_string()),
                Value::Enum(3),
                Value::Bool(false),
                Value::Bool(false),
            ],
        );
        let edges = &edge.edge_groups.edges["north"];
        assert!(!edges.is_empty());
        assert!(edges.iter().all(|pair| {
            let mid =
                (source.positions[pair[0] as usize] + source.positions[pair[1] as usize]) * 0.5;
            mid.z > 0.6
        }));
        let broken = eval(
            NodeKind::GroupExpression,
            &source,
            vec![
                Value::Text("bad".to_string()),
                Value::Text("@height > ".to_string()),
                Value::Enum(0),
                Value::Bool(false),
                Value::Bool(false),
            ],
        );
        assert!(!broken.groups.points.contains_key("bad"));
        assert!(
            crate::cook::error_for("t")
                .unwrap_or_default()
                .contains("Group Expression")
        );
    }
}
