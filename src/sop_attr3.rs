//! Attribute finishing operators: Attribute Composite, Attribute Fade, the
//! interpolating Attribute Transfer by UV node and the graph-cooked Attribute
//! Frame Offset.
//!
//! Composite combines an attribute of the first input with an attribute of the
//! second input by add, subtract, multiply, max, min, average, replace or
//! missing-only on any class, with a default for missing attributes. Fade
//! blends an attribute toward a constant or a second attribute with a distance
//! falloff along an axis or from a point, shaped by an editable ramp. The frame
//! offset copies an attribute (or every attribute of a class) from the frame
//! `current + Offset` clamped to a range; the graph evaluates that upstream
//! frame for the node and this module applies the copy.

use glam::Vec3;

use crate::attributes::Attributes;
use crate::geometry::Geometry;
use crate::nodes::{NodeKind, Values};
use crate::sop_attr::{
    Column, class_table, class_table_mut, row_count, row_mask, row_positions, take_any,
};

/// Operations of Attribute Composite. The last entry keeps the old three
/// scalar attributes to vector behaviour for scenes saved before batch 18.
pub(crate) const COMPOSITE_OPS: [&str; 9] = [
    "Add",
    "Subtract",
    "Multiply",
    "Max",
    "Min",
    "Average",
    "Replace",
    "Missing Only",
    "Compose XYZ",
];
pub(crate) const FADE_TARGETS: [&str; 2] = ["Constant", "Second Attribute"];
pub(crate) const FADE_FALLOFFS: [&str; 2] = ["Along Axis", "From Point"];

/// Parameter indices of Attribute Frame Offset, shared by the node definition,
/// the graph cook and the evaluator.
pub(crate) const P_FRAME_ATTRIBUTE: usize = 0;
pub(crate) const P_FRAME_CLASS: usize = 1;
pub(crate) const P_FRAME_OFFSET: usize = 2;
pub(crate) const P_FRAME_CLAMP: usize = 3;
pub(crate) const P_FRAME_START: usize = 4;
pub(crate) const P_FRAME_END: usize = 5;
pub(crate) const P_FRAME_OUTPUT: usize = 6;

const CLASS_NAMES: [&str; 4] = ["point", "primitive", "detail", "vertex"];

pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Option<Geometry> {
    match kind {
        NodeKind::AttributeFade => Some(attribute_fade_node(inputs, p)),
        NodeKind::AttributeComposite => Some(attribute_composite_node(inputs, p)),
        NodeKind::AttributeTransferByUV => Some(attribute_transfer_by_uv_node(inputs, p)),
        _ => None,
    }
}

// ---- Attribute Composite -------------------------------------------------------

fn attribute_composite_node(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(base) = inputs.first().copied().flatten() else {
        crate::cook::report_current("Attribute Composite: input 1 is not connected.");
        return Geometry::new();
    };
    let other = inputs.get(1).copied().flatten();
    if other.is_none() && p.ev(0) != 8 {
        crate::cook::report_current("Attribute Composite: input 2 is not connected.");
        return base.clone();
    }
    attribute_composite(base, other, p)
}

#[derive(Clone, Copy)]
enum Numeric {
    Float(f32),
    Int(i32),
    Vector(Vec3),
}

fn numeric_kind(column: &Column) -> Option<u8> {
    match column {
        Column::Float(_) => Some(0),
        Column::Int(_) => Some(1),
        Column::Vector(_) => Some(2),
        _ => None,
    }
}

fn column_type_name(column: &Column) -> &'static str {
    match column {
        Column::Float(_) => "float",
        Column::Int(_) => "int",
        Column::Vector(_) => "vector",
        Column::Array(_) => "float array",
        Column::VectorArray(_) => "vector array",
        Column::String(_) => "string",
        Column::Dict(_) => "dictionary",
        Column::StringArray(_) => "string array",
    }
}

/// Result kind of combining two attribute kind indices: a vector with
/// anything stays a vector, two integers stay integers and every other numeric
/// pair becomes a float.
fn promote_kind(a: Option<u8>, b: Option<u8>) -> u8 {
    match (a, b) {
        (Some(2), _) | (_, Some(2)) => 2,
        (Some(1), Some(1)) => 1,
        _ => 0,
    }
}

fn has_row(column: Option<&Column>, row: usize) -> bool {
    match column {
        Some(Column::Float(values)) => row < values.len(),
        Some(Column::Int(values)) => row < values.len(),
        Some(Column::Vector(values)) => row < values.len(),
        _ => false,
    }
}

fn promoted_value(column: Option<&Column>, row: usize, kind: u8, default: f32) -> Numeric {
    match kind {
        1 => Numeric::Int(match column {
            Some(Column::Int(values)) => values.get(row).copied().unwrap_or(default.round() as i32),
            Some(Column::Float(values)) => {
                values.get(row).copied().unwrap_or(default).round() as i32
            }
            _ => default.round() as i32,
        }),
        2 => Numeric::Vector(match column {
            Some(Column::Vector(values)) => {
                values.get(row).copied().unwrap_or(Vec3::splat(default))
            }
            Some(Column::Float(values)) => Vec3::splat(values.get(row).copied().unwrap_or(default)),
            Some(Column::Int(values)) => {
                Vec3::splat(values.get(row).copied().unwrap_or(default.round() as i32) as f32)
            }
            _ => Vec3::splat(default),
        }),
        _ => Numeric::Float(match column {
            Some(Column::Float(values)) => values.get(row).copied().unwrap_or(default),
            Some(Column::Int(values)) => {
                values.get(row).copied().unwrap_or(default.round() as i32) as f32
            }
            _ => default,
        }),
    }
}

fn combine_values(op: usize, a: Numeric, b: Numeric) -> Numeric {
    match (a, b) {
        (Numeric::Float(x), Numeric::Float(y)) => Numeric::Float(match op {
            0 => x + y,
            1 => x - y,
            2 => x * y,
            3 => x.max(y),
            4 => x.min(y),
            5 => (x + y) * 0.5,
            6 => y,
            _ => x,
        }),
        (Numeric::Int(x), Numeric::Int(y)) => Numeric::Int(match op {
            0 => x.saturating_add(y),
            1 => x.saturating_sub(y),
            2 => x.saturating_mul(y),
            3 => x.max(y),
            4 => x.min(y),
            5 => ((x as f64 + y as f64) * 0.5).round() as i32,
            6 => y,
            _ => x,
        }),
        (Numeric::Vector(x), Numeric::Vector(y)) => Numeric::Vector(match op {
            0 => x + y,
            1 => x - y,
            2 => x * y,
            3 => x.max(y),
            4 => x.min(y),
            5 => (x + y) * 0.5,
            6 => y,
            _ => x,
        }),
        (a, _) => a,
    }
}

fn numeric_column(values: Vec<Numeric>) -> Column {
    if values.is_empty() {
        return Column::Float(Vec::new());
    }
    match values[0] {
        Numeric::Float(_) => Column::Float(
            values
                .into_iter()
                .map(|value| match value {
                    Numeric::Float(v) => v,
                    Numeric::Int(v) => v as f32,
                    Numeric::Vector(v) => v.x,
                })
                .collect(),
        ),
        Numeric::Int(_) => Column::Int(
            values
                .into_iter()
                .map(|value| match value {
                    Numeric::Int(v) => v,
                    Numeric::Float(v) => v.round() as i32,
                    Numeric::Vector(v) => v.x.round() as i32,
                })
                .collect(),
        ),
        Numeric::Vector(_) => Column::Vector(
            values
                .into_iter()
                .map(|value| match value {
                    Numeric::Vector(v) => v,
                    Numeric::Float(v) => Vec3::splat(v),
                    Numeric::Int(v) => Vec3::splat(v as f32),
                })
                .collect(),
        ),
    }
}

fn column_scalar_at(column: &Column, row: usize, fallback: f32) -> f32 {
    match column {
        Column::Float(values) => values.get(row).copied().unwrap_or(fallback),
        Column::Int(values) => values
            .get(row)
            .map(|value| *value as f32)
            .unwrap_or(fallback),
        Column::Vector(values) => values.get(row).map(|value| value.x).unwrap_or(fallback),
        _ => fallback,
    }
}

fn attribute_composite(base: &Geometry, other: Option<&Geometry>, p: &Values) -> Geometry {
    let op = p.ev(0).min(COMPOSITE_OPS.len() - 1);
    let a_name = p.string(1).trim();
    let b_name = p.string(2).trim();
    let c_name = p.string(3).trim();
    let out_param = p.string(4).trim();
    let class = p.ev(5).min(3);
    let default_a = p.f(6);
    let default_b = p.f(7);

    if a_name.is_empty() {
        crate::cook::report_current("Attribute Composite: name the first attribute.");
        return base.clone();
    }
    let out_name = if out_param.is_empty() {
        a_name
    } else {
        out_param
    };
    let rows = row_count(base, class);
    let mut out = base.clone();
    if rows == 0 {
        return out;
    }
    let column_a = take_any(base, class, a_name);
    let source_b = other.unwrap_or(base);
    let column_b = if b_name.is_empty() {
        None
    } else {
        take_any(source_b, class, b_name)
    };

    // Compose XYZ keeps the old three scalars to one vector operation.
    if op == 8 {
        let column_c = if c_name.is_empty() {
            None
        } else {
            take_any(base, class, c_name)
        };
        for (label, column) in [
            (a_name, column_a.as_ref()),
            (b_name, column_b.as_ref()),
            (c_name, column_c.as_ref()),
        ] {
            if let Some(column) = column
                && numeric_kind(column).is_none()
            {
                crate::cook::warn_current(format!(
                    "Attribute Composite: `{label}` is a {}, not a number; Compose XYZ keeps the defaults.",
                    column_type_name(column)
                ));
                return out;
            }
        }
        let mut vectors = Vec::with_capacity(rows);
        for row in 0..rows {
            let x = column_a
                .as_ref()
                .map_or(default_a, |column| column_scalar_at(column, row, default_a));
            let y = column_b
                .as_ref()
                .map_or(default_b, |column| column_scalar_at(column, row, default_b));
            let z = column_c
                .as_ref()
                .map_or(0.0, |column| column_scalar_at(column, row, 0.0));
            vectors.push(Vec3::new(x, y, z));
        }
        Column::Vector(vectors).write(class_table_mut(&mut out, class), out_name);
        copy_description(base, class, a_name, &mut out, out_name);
        return out;
    }

    for (label, column) in [(a_name, column_a.as_ref()), (b_name, column_b.as_ref())] {
        if let Some(column) = column
            && numeric_kind(column).is_none()
        {
            crate::cook::warn_current(format!(
                "Attribute Composite: `{label}` is a {}, not a number; nothing was combined.",
                column_type_name(column)
            ));
            return out;
        }
    }
    if column_a.is_none() {
        crate::cook::warn_current(format!(
            "Attribute Composite: attribute `{a_name}` is not on input 1; using the default {default_a}."
        ));
    }
    if column_b.is_none() && op != 7 {
        crate::cook::warn_current(format!(
            "Attribute Composite: attribute `{b_name}` is not on input 2; using the default {default_b}."
        ));
    }

    let kind_a = column_a.as_ref().and_then(numeric_kind);
    let kind_b = column_b.as_ref().and_then(numeric_kind);
    let target_kind = promote_kind(kind_a, kind_b);
    let mut values = Vec::with_capacity(rows);
    if op == 7 {
        // Missing Only keeps A where A has a value and fills missing rows
        // from B, falling back to the default for B.
        for row in 0..rows {
            let value = if has_row(column_a.as_ref(), row) {
                promoted_value(column_a.as_ref(), row, target_kind, default_a)
            } else if has_row(column_b.as_ref(), row) {
                promoted_value(column_b.as_ref(), row, target_kind, default_b)
            } else {
                promoted_value(None, row, target_kind, default_b)
            };
            values.push(value);
        }
    } else {
        for row in 0..rows {
            let a = promoted_value(column_a.as_ref(), row, target_kind, default_a);
            let b = promoted_value(column_b.as_ref(), row, target_kind, default_b);
            values.push(combine_values(op, a, b));
        }
    }
    numeric_column(values).write(class_table_mut(&mut out, class), out_name);
    copy_description(base, class, a_name, &mut out, out_name);
    out
}

fn copy_description(source: &Geometry, class: usize, from: &str, out: &mut Geometry, to: &str) {
    let description = class_table(source, class).meta_of(from).description;
    if !description.is_empty() {
        class_table_mut(out, class).set_description(to, &description);
    }
}

// ---- Attribute Fade -----------------------------------------------------------

fn attribute_fade_node(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(base) = inputs.first().copied().flatten() else {
        crate::cook::report_current("Attribute Fade: input is not connected.");
        return Geometry::new();
    };
    let other = inputs.get(1).copied().flatten();
    attribute_fade(base, other, p)
}

/// Sample an editable ramp at `t` (clamped to 0..=1). Stops are sorted by
/// position and the value is clamped to 0..=1 so the result is a blend.
pub(crate) fn sample_ramp(stops: &[(f32, f32)], t: f32) -> f32 {
    if stops.is_empty() {
        return t.clamp(0.0, 1.0);
    }
    let mut sorted: Vec<(f32, f32)> = stops.to_vec();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let t = t.clamp(0.0, 1.0);
    let value = if t <= sorted[0].0 {
        sorted[0].1
    } else if t >= sorted[sorted.len() - 1].0 {
        sorted[sorted.len() - 1].1
    } else {
        let mut value = sorted[sorted.len() - 1].1;
        for pair in sorted.windows(2) {
            let (p0, v0) = pair[0];
            let (p1, v1) = pair[1];
            if t >= p0 && t <= p1 {
                let span = p1 - p0;
                value = if span.abs() < 1e-9 {
                    v1
                } else {
                    v0 + (v1 - v0) * ((t - p0) / span)
                };
                break;
            }
        }
        value
    };
    value.clamp(0.0, 1.0)
}

fn attribute_fade(base: &Geometry, other: Option<&Geometry>, p: &Values) -> Geometry {
    let name = p.string(0).trim();
    if name.is_empty() {
        crate::cook::report_current("Attribute Fade: name the attribute to fade.");
        return base.clone();
    }
    let class = p.ev(1).min(3);
    let target_mode = p.ev(2); // 0 Constant, 1 Second Attribute
    let constant = p.f(3);
    let constant_vector = p.v(4);
    let second = p.string(5).trim();
    let falloff = p.ev(6); // 0 Along Axis, 1 From Point
    let axis = p.ev(7).min(2);
    let origin = p.v(8);
    let start = p.f(9);
    let end = p.f(10);
    let ramp = p.ramp(11);
    let out_param = p.string(12).trim();
    let group = p.string(13).trim();
    let out_name = if out_param.is_empty() {
        name
    } else {
        out_param
    };
    let rows = row_count(base, class);
    let mut out = base.clone();
    if rows == 0 {
        return out;
    }
    let Some(column) = take_any(base, class, name) else {
        crate::cook::report_current(format!(
            "Attribute Fade: {} attribute `{name}` was not found.",
            CLASS_NAMES[class]
        ));
        return out;
    };
    if numeric_kind(&column).is_none() {
        crate::cook::warn_current(format!(
            "Attribute Fade: `{name}` is a {}, not a number; nothing was faded.",
            column_type_name(&column)
        ));
        return out;
    }
    let target_column = if target_mode == 1 {
        if second.is_empty() {
            crate::cook::warn_current(
                "Attribute Fade: name the second attribute; fading toward the constant instead.",
            );
            None
        } else {
            let source = other.unwrap_or(base);
            let column = take_any(source, class, second);
            if column.is_none() {
                crate::cook::warn_current(format!(
                    "Attribute Fade: second attribute `{second}` was not found; fading toward the constant instead."
                ));
            }
            column.filter(|column| numeric_kind(column).is_some())
        }
    } else {
        None
    };
    let positions = row_positions(base, class);
    let selected = if group.is_empty() {
        vec![true; rows]
    } else {
        let mask = row_mask(base, class, group);
        mask.into_iter()
            .chain(std::iter::repeat(false))
            .take(rows)
            .collect()
    };
    let span = end - start;
    let factor_at = |row: usize| -> f32 {
        let position = positions.get(row).copied().unwrap_or(Vec3::ZERO);
        let coordinate = if falloff == 0 {
            position[axis]
        } else {
            (position - origin).length()
        };
        let t = if span.abs() < 1e-6 {
            if coordinate >= end { 1.0 } else { 0.0 }
        } else {
            ((coordinate - start) / span).clamp(0.0, 1.0)
        };
        sample_ramp(ramp, t)
    };

    let faded = match &column {
        Column::Float(values) => {
            let mut result = vec![0.0_f32; rows];
            for row in 0..rows {
                let value = values.get(row).copied().unwrap_or(0.0);
                if !selected.get(row).copied().unwrap_or(false) {
                    result[row] = value;
                    continue;
                }
                let target = target_column
                    .as_ref()
                    .map_or(constant, |column| column_scalar_at(column, row, constant));
                let factor = factor_at(row);
                result[row] = value + (target - value) * factor;
            }
            Column::Float(result)
        }
        Column::Int(values) => {
            let mut result = vec![0_i32; rows];
            for row in 0..rows {
                let value = values.get(row).copied().unwrap_or(0);
                if !selected.get(row).copied().unwrap_or(false) {
                    result[row] = value;
                    continue;
                }
                let target = target_column
                    .as_ref()
                    .map_or(constant, |column| column_scalar_at(column, row, constant));
                let factor = factor_at(row);
                result[row] = (value as f32 + (target - value as f32) * factor).round() as i32;
            }
            Column::Int(result)
        }
        Column::Vector(values) => {
            let mut result = vec![Vec3::ZERO; rows];
            for row in 0..rows {
                let value = values.get(row).copied().unwrap_or(Vec3::ZERO);
                if !selected.get(row).copied().unwrap_or(false) {
                    result[row] = value;
                    continue;
                }
                let target = match target_column.as_ref() {
                    Some(Column::Vector(other_values)) => {
                        other_values.get(row).copied().unwrap_or(constant_vector)
                    }
                    Some(Column::Float(other_values)) => {
                        Vec3::splat(other_values.get(row).copied().unwrap_or(constant))
                    }
                    Some(Column::Int(other_values)) => {
                        Vec3::splat(other_values.get(row).copied().unwrap_or(0) as f32)
                    }
                    _ => constant_vector,
                };
                let factor = factor_at(row);
                result[row] = value + (target - value) * factor;
            }
            Column::Vector(result)
        }
        _ => column.clone(),
    };
    faded.write(class_table_mut(&mut out, class), out_name);
    copy_description(base, class, name, &mut out, out_name);
    out
}

// ---- Attribute Transfer by UV --------------------------------------------------

fn attribute_transfer_by_uv_node(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(target) = inputs.first().copied().flatten() else {
        crate::cook::report_current("Attribute Transfer by UV: input 1 is not connected.");
        return Geometry::new();
    };
    let Some(source) = inputs.get(1).copied().flatten() else {
        crate::cook::report_current("Attribute Transfer by UV: input 2 is not connected.");
        return target.clone();
    };
    let name = p.string(0);
    let uv = p.string(1);
    let out_name = p.string(2);
    let class = p.ev(3);
    let source_uv = p.string(4);
    crate::sop_attr::attribute_transfer_by_uv(target, source, name, out_name, uv, source_uv, class)
}

// ---- Attribute Frame Offset ----------------------------------------------------

/// Fallback evaluator used only when the node is evaluated outside the graph
/// (the graph intercepts the node so it can cook its input at the offset
/// frame). It passes the first input through and reports a warning.
pub(crate) fn eval_attribute_frame_offset(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    crate::cook::warn_current(
        "Attribute Frame Offset: the graph cook is needed to read the upstream frame; input passed through.",
    );
    inputs
        .first()
        .copied()
        .flatten()
        .cloned()
        .unwrap_or_default()
}

fn copy_class_columns(source: &Attributes, target: &mut Attributes) {
    for (name, values) in &source.floats {
        target.floats.insert(name.clone(), values.clone());
    }
    for (name, values) in &source.ints {
        target.ints.insert(name.clone(), values.clone());
    }
    for (name, values) in &source.vectors {
        target.vectors.insert(name.clone(), values.clone());
    }
    for (name, values) in &source.arrays {
        target.arrays.insert(name.clone(), values.clone());
    }
    for (name, values) in &source.vector_arrays {
        target.vector_arrays.insert(name.clone(), values.clone());
    }
    for (name, values) in &source.strings {
        target.strings.insert(name.clone(), values.clone());
    }
    for (name, values) in &source.dicts {
        target.dicts.insert(name.clone(), values.clone());
    }
    for (name, values) in &source.string_arrays {
        target.string_arrays.insert(name.clone(), values.clone());
    }
    for (name, meta) in &source.meta {
        target.meta.insert(name.clone(), meta.clone());
    }
}

/// Copy the chosen attribute (or every attribute of the class when Attribute is
/// empty) from `upstream`, cooked at the offset frame, onto `current`, and
/// write the frame readbacks as detail attributes.
pub(crate) fn apply_frame_offset(
    current: &Geometry,
    upstream: &Geometry,
    p: &Values,
    frame: f32,
    source_frame: f32,
    clamped: bool,
) -> Geometry {
    let name = p.string(P_FRAME_ATTRIBUTE).trim();
    let class = p.ev(P_FRAME_CLASS).min(3);
    let out_param = p.string(P_FRAME_OUTPUT).trim();
    let mut out = current.clone();
    if name.is_empty() {
        let source = class_table(upstream, class).clone();
        copy_class_columns(&source, class_table_mut(&mut out, class));
    } else {
        let out_name = if out_param.is_empty() {
            name
        } else {
            out_param
        };
        match take_any(upstream, class, name) {
            Some(column) => {
                let description = class_table(upstream, class).meta_of(name).description;
                column.write(class_table_mut(&mut out, class), out_name);
                if !description.is_empty() {
                    class_table_mut(&mut out, class).set_description(out_name, &description);
                }
            }
            None => {
                crate::cook::warn_current(format!(
                    "Attribute Frame Offset: {} attribute `{name}` is not present at frame {source_frame}.",
                    CLASS_NAMES[class]
                ));
            }
        }
    }
    out.detail_attributes
        .floats
        .insert("frame_offset_source".to_string(), vec![source_frame]);
    out.detail_attributes
        .floats
        .insert("frame_offset_current".to_string(), vec![frame]);
    out.detail_attributes.floats.insert(
        "frame_offset_offset".to_string(),
        vec![source_frame - frame],
    );
    out.detail_attributes.floats.insert(
        "frame_offset_clamped".to_string(),
        vec![if clamped { 1.0 } else { 0.0 }],
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Value;

    fn grid() -> Geometry {
        crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), 2)
    }

    fn eval(kind: NodeKind, inputs: &[Option<&Geometry>], values: Vec<Value>) -> Geometry {
        crate::cook::begin("t");
        let out = run(kind, inputs, &Values(values)).expect("a finishing operator");
        crate::cook::end();
        out
    }

    fn composite_values(op: usize, a: &str, b: &str, out: &str, class: usize) -> Vec<Value> {
        vec![
            Value::Enum(op),
            Value::Text(a.to_string()),
            Value::Text(b.to_string()),
            Value::Text("z".to_string()),
            Value::Text(out.to_string()),
            Value::Enum(class),
            Value::Float(0.0),
            Value::Float(0.0),
        ]
    }

    #[test]
    fn attribute_composite_runs_every_operation_on_point_attributes() {
        let count = grid().point_count();
        let mut base = grid();
        base.attributes
            .floats
            .insert("a".to_string(), (0..count).map(|i| i as f32).collect());
        let mut other = grid();
        other.attributes.floats.insert(
            "b".to_string(),
            (0..count).map(|i| (i as f32) * 2.0 + 1.0).collect(),
        );
        let inputs = [Some(&base), Some(&other)];
        let expected = |f: &dyn Fn(f32, f32) -> f32| -> Vec<f32> {
            (0..count)
                .map(|i| f(i as f32, i as f32 * 2.0 + 1.0))
                .collect()
        };
        let cases: [(usize, Vec<f32>); 7] = [
            (0, expected(&|a, b| a + b)),
            (1, expected(&|a, b| a - b)),
            (2, expected(&|a, b| a * b)),
            (3, expected(&|a, b| a.max(b))),
            (4, expected(&|a, b| a.min(b))),
            (5, expected(&|a, b| (a + b) * 0.5)),
            (6, expected(&|_, b| b)),
        ];
        for (op, values) in cases {
            let out = eval(
                NodeKind::AttributeComposite,
                &inputs,
                composite_values(op, "a", "b", "result", 0),
            );
            let column = &out.attributes.floats["result"];
            for (index, want) in values.iter().enumerate() {
                assert!(
                    (column[index] - want).abs() < 1e-5,
                    "op {op} row {index}: {} != {want}",
                    column[index]
                );
            }
            assert!(crate::cook::warnings_for("t").is_empty());
        }
    }

    #[test]
    fn attribute_composite_keeps_types_and_handles_vectors_and_integers() {
        let count = grid().point_count();
        let mut base = grid();
        base.attributes
            .vectors
            .insert("dir".to_string(), vec![Vec3::X; count]);
        base.attributes
            .ints
            .insert("count".to_string(), vec![3; count]);
        let mut other = grid();
        other
            .attributes
            .vectors
            .insert("wind".to_string(), vec![Vec3::new(0.0, 2.0, 4.0); count]);
        other
            .attributes
            .ints
            .insert("extra".to_string(), vec![4; count]);
        let inputs = [Some(&base), Some(&other)];
        let out = eval(
            NodeKind::AttributeComposite,
            &inputs,
            composite_values(0, "dir", "wind", "sum", 0),
        );
        assert_eq!(out.attributes.vectors["sum"][0], Vec3::new(1.0, 2.0, 4.0));
        let out = eval(
            NodeKind::AttributeComposite,
            &inputs,
            composite_values(3, "count", "extra", "most", 0),
        );
        assert_eq!(out.attributes.ints["most"], vec![4; count]);
        // Average of integers rounds and stays an integer column.
        let out = eval(
            NodeKind::AttributeComposite,
            &inputs,
            composite_values(5, "count", "extra", "mean", 0),
        );
        assert_eq!(out.attributes.ints["mean"], vec![4; count]);
        // A vector combined with a float is splatted to a vector.
        let mut scalar = grid();
        scalar
            .attributes
            .floats
            .insert("gain".to_string(), vec![2.0; count]);
        let out = eval(
            NodeKind::AttributeComposite,
            &[Some(&base), Some(&scalar)],
            composite_values(2, "dir", "gain", "scaled", 0),
        );
        assert_eq!(
            out.attributes.vectors["scaled"][0],
            Vec3::new(2.0, 0.0, 0.0)
        );
    }

    #[test]
    fn attribute_composite_uses_defaults_and_missing_only_on_every_class() {
        let count = grid().point_count();
        let mut base = grid();
        let rows = [
            count,
            base.prim_storage_count(),
            base.detail_count(),
            base.indices.len(),
        ];
        for (class, rows) in rows.iter().enumerate() {
            class_table_mut(&mut base, class).floats.insert(
                "a".to_string(),
                (0..*rows).map(|i| i as f32 + 1.0).collect(),
            );
        }
        let mut other = grid();
        for (class, rows) in rows.iter().enumerate() {
            class_table_mut(&mut other, class).floats.insert(
                "b".to_string(),
                (0..*rows).map(|i| (i as f32 + 1.0) * 10.0).collect(),
            );
        }
        for (class, rows) in rows.iter().enumerate() {
            let out = eval(
                NodeKind::AttributeComposite,
                &[Some(&base), Some(&other)],
                composite_values(0, "a", "b", "sum", class),
            );
            let column = match class {
                0 => &out.attributes.floats["sum"],
                1 => &out.prim_attributes.floats["sum"],
                2 => &out.detail_attributes.floats["sum"],
                _ => &out.vertex_attributes.floats["sum"],
            };
            assert_eq!(column.len(), *rows, "class {class}");
            assert!((column[0] - 11.0).abs() < 1e-5, "class {class}");
            if *rows > 1 {
                assert!((column[1] - 22.0).abs() < 1e-5, "class {class}");
            }
        }
        // Missing B on the second input uses Default B.
        let mut other_b = grid();
        other_b
            .attributes
            .floats
            .insert("other".to_string(), vec![0.0; count]);
        let out = eval(
            NodeKind::AttributeComposite,
            &[Some(&base), Some(&other_b)],
            vec![
                Value::Enum(0),
                Value::Text("a".to_string()),
                Value::Text("b".to_string()),
                Value::Text(String::new()),
                Value::Text("sum".to_string()),
                Value::Enum(0),
                Value::Float(0.0),
                Value::Float(10.0),
            ],
        );
        assert!((out.attributes.floats["sum"][0] - 11.0).abs() < 1e-5);
        assert!(
            crate::cook::warnings_for("t")
                .iter()
                .any(|warning| warning.contains("default 10")),
            "missing input attribute must warn: {:?}",
            crate::cook::warnings_for("t")
        );
        // Missing Only fills rows where A is absent from B and leaves A alone.
        let mut partial = base.clone();
        partial
            .attributes
            .floats
            .insert("a".to_string(), vec![5.0, 6.0]);
        let out = eval(
            NodeKind::AttributeComposite,
            &[Some(&partial), Some(&other)],
            composite_values(7, "a", "b", "filled", 0),
        );
        assert_eq!(out.attributes.floats["filled"][0], 5.0);
        assert_eq!(out.attributes.floats["filled"][1], 6.0);
        assert_eq!(out.attributes.floats["filled"][2], 30.0);
        assert_eq!(out.attributes.floats["filled"][8], 90.0);
        // Missing A entirely: every row comes from B.
        let mut no_a = base.clone();
        no_a.attributes.floats.remove("a");
        let out = eval(
            NodeKind::AttributeComposite,
            &[Some(&no_a), Some(&other)],
            composite_values(7, "a", "b", "filled", 0),
        );
        assert_eq!(out.attributes.floats["filled"][0], 10.0);
        assert_eq!(out.attributes.floats["filled"][3], 40.0);
    }

    #[test]
    fn attribute_composite_composes_xyz_and_reports_missing_input() {
        let count = grid().point_count();
        let mut base = grid();
        base.attributes
            .floats
            .insert("x".to_string(), vec![1.0; count]);
        base.attributes
            .floats
            .insert("y".to_string(), vec![2.0; count]);
        base.attributes
            .floats
            .insert("z".to_string(), vec![3.0; count]);
        let out = eval(
            NodeKind::AttributeComposite,
            &[Some(&base)],
            vec![
                Value::Enum(8),
                Value::Text("x".to_string()),
                Value::Text("y".to_string()),
                Value::Text("z".to_string()),
                Value::Text("v".to_string()),
                Value::Enum(0),
                Value::Float(0.0),
                Value::Float(0.0),
            ],
        );
        assert_eq!(out.attributes.vectors["v"][0], Vec3::new(1.0, 2.0, 3.0));
        let empty = eval(
            NodeKind::AttributeComposite,
            &[Some(&base)],
            composite_values(0, "x", "y", "sum", 0),
        );
        assert!(!empty.attributes.floats.contains_key("sum"));
        assert!(
            crate::cook::error_for("t")
                .unwrap_or_default()
                .contains("input 2 is not connected")
        );
        let none = eval(
            NodeKind::AttributeComposite,
            &[],
            composite_values(0, "x", "y", "sum", 0),
        );
        assert!(none.is_empty());
        assert!(
            crate::cook::error_for("t")
                .unwrap_or_default()
                .contains("input 1 is not connected")
        );
    }

    fn fade_values() -> Vec<Value> {
        vec![
            Value::Text("h".to_string()),
            Value::Enum(0),
            Value::Enum(0),
            Value::Float(0.0),
            Value::Vec3(Vec3::ZERO),
            Value::Text(String::new()),
            Value::Enum(0),
            Value::Enum(0),
            Value::Vec3(Vec3::ZERO),
            Value::Float(-1.0),
            Value::Float(1.0),
            Value::Ramp(vec![(0.0, 0.0), (1.0, 1.0)]),
            Value::Text(String::new()),
            Value::Text(String::new()),
        ]
    }

    #[test]
    fn attribute_fade_blends_along_an_axis_with_a_ramp() {
        let count = grid().point_count();
        let mut base = grid();
        base.attributes
            .floats
            .insert("h".to_string(), vec![10.0; count]);
        let values = fade_values();
        let out = eval(NodeKind::AttributeFade, &[Some(&base)], values.clone());
        // Grid X coordinates are -1, 0 and 1.
        for (index, position) in base.positions.iter().enumerate() {
            let want = match position.x {
                x if x < -0.5 => 10.0,
                x if x > 0.5 => 0.0,
                _ => 5.0,
            };
            assert!(
                (out.attributes.floats["h"][index] - want).abs() < 1e-4,
                "row {index} x {} got {} want {want}",
                position.x,
                out.attributes.floats["h"][index]
            );
        }
        // A tent ramp (0,0), (0.5,1), (1,0) fades the middle fully and keeps
        // both ends.
        let mut centered = values.clone();
        centered[11] = Value::Ramp(vec![(0.0, 0.0), (0.5, 1.0), (1.0, 0.0)]);
        let out = eval(NodeKind::AttributeFade, &[Some(&base)], centered);
        for (index, position) in base.positions.iter().enumerate() {
            let want = if position.x.abs() < 0.5 { 0.0 } else { 10.0 };
            assert!(
                (out.attributes.floats["h"][index] - want).abs() < 1e-4,
                "tent ramp row {index}: {} != {want}",
                out.attributes.floats["h"][index]
            );
        }
        assert!(crate::cook::warnings_for("t").is_empty());
    }

    #[test]
    fn attribute_fade_uses_a_point_falloff_and_a_second_attribute() {
        let count = grid().point_count();
        let mut base = grid();
        base.attributes
            .floats
            .insert("h".to_string(), vec![10.0; count]);
        let mut other = grid();
        other
            .attributes
            .floats
            .insert("low".to_string(), vec![4.0; count]);
        // From point: origin, Start 0, End 2, constant 0.
        let mut values = fade_values();
        values[6] = Value::Enum(1);
        values[9] = Value::Float(0.0);
        values[10] = Value::Float(2.0);
        let out = eval(NodeKind::AttributeFade, &[Some(&base)], values);
        for (index, position) in base.positions.iter().enumerate() {
            let t = (position.length() / 2.0).clamp(0.0, 1.0);
            let want = 10.0 * (1.0 - t);
            assert!(
                (out.attributes.floats["h"][index] - want).abs() < 1e-4,
                "point falloff row {index}: {} != {want}",
                out.attributes.floats["h"][index]
            );
        }
        // Second attribute: blend from 10 toward 4 along X.
        let mut second = fade_values();
        second[2] = Value::Enum(1);
        second[5] = Value::Text("low".to_string());
        let out = eval(
            NodeKind::AttributeFade,
            &[Some(&base), Some(&other)],
            second,
        );
        for (index, position) in base.positions.iter().enumerate() {
            let want = if position.x < -0.5 {
                10.0
            } else if position.x > 0.5 {
                4.0
            } else {
                7.0
            };
            assert!(
                (out.attributes.floats["h"][index] - want).abs() < 1e-4,
                "second attribute row {index}: {} != {want}",
                out.attributes.floats["h"][index]
            );
        }
        // A vector attribute fades to the constant vector.
        let mut vectors = grid();
        vectors
            .attributes
            .vectors
            .insert("v".to_string(), vec![Vec3::new(10.0, 0.0, 0.0); count]);
        let mut vec_values = fade_values();
        vec_values[0] = Value::Text("v".to_string());
        vec_values[4] = Value::Vec3(Vec3::new(0.0, 10.0, 0.0));
        let out = eval(NodeKind::AttributeFade, &[Some(&vectors)], vec_values);
        for (index, position) in vectors.positions.iter().enumerate() {
            if position.x > 0.5 {
                assert_eq!(
                    out.attributes.vectors["v"][index],
                    Vec3::new(0.0, 10.0, 0.0)
                );
            }
            if position.x < -0.5 {
                assert_eq!(
                    out.attributes.vectors["v"][index],
                    Vec3::new(10.0, 0.0, 0.0)
                );
            }
        }
        // A missing second attribute warns and fades toward the constant.
        let mut broken = fade_values();
        broken[2] = Value::Enum(1);
        broken[5] = Value::Text("nope".to_string());
        let out = eval(
            NodeKind::AttributeFade,
            &[Some(&base), Some(&other)],
            broken,
        );
        assert!(out.attributes.floats.contains_key("h"));
        assert!(
            crate::cook::warnings_for("t")
                .iter()
                .any(|warning| warning.contains("second attribute `nope`")),
            "missing second attribute must warn"
        );
        // Missing input attribute is a reported error.
        let none = eval(NodeKind::AttributeFade, &[Some(&other)], {
            let mut v = fade_values();
            v[0] = Value::Text("h".to_string());
            v
        });
        assert!(none.attributes.floats.contains_key("low"));
        assert!(
            crate::cook::error_for("t")
                .unwrap_or_default()
                .contains("`h` was not found")
        );
    }

    #[test]
    fn attribute_fade_works_on_primitive_vertex_and_detail_classes() {
        let mut base = grid();
        let prims = base.prim_storage_count();
        let corners = base.indices.len();
        base.prim_attributes
            .floats
            .insert("ph".to_string(), vec![8.0; prims]);
        base.vertex_attributes
            .floats
            .insert("vh".to_string(), vec![8.0; corners]);
        base.detail_attributes
            .floats
            .insert("dh".to_string(), vec![8.0]);
        base.positions.iter_mut().for_each(|p| p.x = 0.0);
        // Primitive centroids sit at x = -0.5 and 0.5; fade from -1 to 1.
        let prim = eval(NodeKind::AttributeFade, &[Some(&base)], {
            let mut v = fade_values();
            v[0] = Value::Text("ph".to_string());
            v[1] = Value::Enum(1);
            v
        });
        let values = &prim.prim_attributes.floats["ph"];
        assert!(values.iter().all(|v| *v > 0.0 && *v <= 8.0));
        assert!(values.iter().any(|v| *v < 8.0));
        let vertex = eval(NodeKind::AttributeFade, &[Some(&base)], {
            let mut v = fade_values();
            v[0] = Value::Text("vh".to_string());
            v[1] = Value::Enum(3);
            v
        });
        assert_eq!(vertex.vertex_attributes.floats["vh"].len(), corners);
        let detail = eval(NodeKind::AttributeFade, &[Some(&base)], {
            let mut v = fade_values();
            v[0] = Value::Text("dh".to_string());
            v[1] = Value::Enum(2);
            v
        });
        assert_eq!(detail.detail_attributes.floats["dh"].len(), 1);
    }

    #[test]
    fn attribute_frame_offset_copies_the_attribute_and_writes_readbacks() {
        let mut current = grid();
        current
            .attributes
            .floats
            .insert("height".to_string(), vec![1.0; current.point_count()]);
        let mut upstream = grid();
        upstream.attributes.floats.insert(
            "height".to_string(),
            (0..upstream.point_count())
                .map(|i| i as f32 * 2.0)
                .collect(),
        );
        upstream
            .attributes
            .floats
            .insert("other".to_string(), vec![9.0; upstream.point_count()]);
        let values = Values(vec![
            Value::Text("height".to_string()),
            Value::Enum(0),
            Value::Float(-2.0),
            Value::Bool(true),
            Value::Int(1),
            Value::Int(10),
            Value::Text(String::new()),
        ]);
        let out = apply_frame_offset(&current, &upstream, &values, 5.0, 3.0, false);
        assert_eq!(out.attributes.floats["height"][1], 2.0);
        assert!(
            !out.attributes.floats.contains_key("other"),
            "only the chosen attribute is copied"
        );
        assert_eq!(out.detail_attributes.floats["frame_offset_source"][0], 3.0);
        assert_eq!(out.detail_attributes.floats["frame_offset_current"][0], 5.0);
        assert_eq!(out.detail_attributes.floats["frame_offset_offset"][0], -2.0);
        assert_eq!(out.detail_attributes.floats["frame_offset_clamped"][0], 0.0);

        // Empty Attribute copies every point column of the class, and a clamped
        // read sets the clamp readback.
        let all = Values(vec![
            Value::Text(String::new()),
            Value::Enum(0),
            Value::Float(100.0),
            Value::Bool(true),
            Value::Int(1),
            Value::Int(6),
            Value::Text(String::new()),
        ]);
        let out = apply_frame_offset(&current, &upstream, &all, 5.0, 6.0, true);
        assert_eq!(out.attributes.floats["height"][1], 2.0);
        assert_eq!(out.attributes.floats["other"][0], 9.0);
        assert_eq!(out.detail_attributes.floats["frame_offset_clamped"][0], 1.0);

        // A missing attribute reports a warning and leaves the current value.
        let missing = Values(vec![
            Value::Text("nope".to_string()),
            Value::Enum(0),
            Value::Float(-1.0),
            Value::Bool(true),
            Value::Int(1),
            Value::Int(10),
            Value::Text(String::new()),
        ]);
        crate::cook::begin("t");
        let out = apply_frame_offset(&current, &upstream, &missing, 5.0, 4.0, false);
        crate::cook::end();
        assert_eq!(out.attributes.floats["height"][0], 1.0);
        assert!(
            crate::cook::warnings_for("t")
                .iter()
                .any(|warning| warning.contains("`nope`") && warning.contains("frame 4")),
            "missing frame attribute must warn: {:?}",
            crate::cook::warnings_for("t")
        );
    }

    #[test]
    fn attribute_transfer_by_uv_interpolates_and_warns_when_uv_is_missing() {
        // Source quad in UV space: uv (0,0), (1,0), (0,1), (1,1) with a linear
        // attribute h = 2u + 3v. A target point at (0.25, 0.5) must read 2.0.
        let mut source = grid();
        let uv_for = |p: Vec3| Vec3::new(p.x * 0.5 + 0.5, p.z * 0.5 + 0.5, 0.0);
        let source_uv: Vec<Vec3> = source.positions.iter().map(|p| uv_for(*p)).collect();
        source
            .attributes
            .vectors
            .insert("uv".to_string(), source_uv.clone());
        source.attributes.floats.insert(
            "h".to_string(),
            source_uv.iter().map(|uv| uv.x * 2.0 + uv.y * 3.0).collect(),
        );
        let mut target = Geometry::with_capacity(2, 0);
        target.add_point(Vec3::new(0.25, 0.0, 0.5), Vec3::Y, Vec3::ONE, 1.0);
        target.add_point(Vec3::new(0.5, 0.0, 0.25), Vec3::Y, Vec3::ONE, 1.0);
        target.attributes.vectors.insert(
            "uv".to_string(),
            vec![Vec3::new(0.25, 0.5, 0.0), Vec3::new(0.5, 0.25, 0.0)],
        );
        let values = vec![
            Value::Text("h".to_string()),
            Value::Text("uv".to_string()),
            Value::Text("height".to_string()),
            Value::Enum(0),
            Value::Text(String::new()),
        ];
        let out = eval(
            NodeKind::AttributeTransferByUV,
            &[Some(&target), Some(&source)],
            values.clone(),
        );
        assert!((out.attributes.floats["height"][0] - 2.0).abs() < 1e-4);
        assert!((out.attributes.floats["height"][1] - 1.75).abs() < 1e-4);
        assert!(crate::cook::warnings_for("t").is_empty());

        // A target without the UV attribute is left unchanged and warned about.
        let mut missing_uv = target.clone();
        missing_uv.attributes.vectors.remove("uv");
        let out = eval(
            NodeKind::AttributeTransferByUV,
            &[Some(&missing_uv), Some(&source)],
            values,
        );
        assert!(!out.attributes.floats.contains_key("height"));
        assert!(
            crate::cook::warnings_for("t")
                .iter()
                .any(|warning| warning.contains("UV attribute `uv`")),
            "missing UV attribute must warn: {:?}",
            crate::cook::warnings_for("t")
        );
    }

    #[test]
    fn attribute_frame_offset_fallback_warns_and_passes_through() {
        let base = grid();
        crate::cook::begin("t");
        let out = eval_attribute_frame_offset(
            &[Some(&base)],
            &Values(vec![Value::Text("height".to_string())]),
        );
        crate::cook::end();
        assert_eq!(out.point_count(), base.point_count());
        assert!(
            crate::cook::warnings_for("t")
                .iter()
                .any(|warning| warning.contains("upstream frame"))
        );
    }
}
