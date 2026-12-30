//! Data-flow operators: Blend.
//!
//! Switch, Merge, Null and File live in the shared evaluator; Object Merge,
//! Time Shift and Cache need the graph and run in `graph.rs`. Blend is a pure
//! two-input operator: it keeps input A's topology and blends positions,
//! normals, colours and any attribute that both inputs carry by the Mix amount
//! or by a per-point weight attribute.

use crate::geometry::Geometry;
use crate::nodes::{NodeKind, Values};

/// Run Blend, or return `None` for every other kind.
pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Option<Geometry> {
    if kind != NodeKind::Blend {
        return None;
    }
    let a = inputs.first().copied().flatten();
    let b = inputs.get(1).copied().flatten();
    let mix = p.f(0);
    let attribute = p.string(1);
    let normals = p.bv(2);
    match (a, b) {
        (None, _) => {
            crate::cook::report_current("Blend: input A is not connected.");
            Some(Geometry::new())
        }
        (Some(a), None) => {
            crate::cook::report_current("Blend: input B is not connected.");
            Some(a.clone())
        }
        (Some(a), Some(b)) => Some(blend(a, b, mix, attribute.trim(), normals)),
    }
}

pub(crate) fn blend(
    a: &Geometry,
    b: &Geometry,
    mix: f32,
    attribute: &str,
    blend_normals: bool,
) -> Geometry {
    let count = a.point_count();
    if count != b.point_count() {
        crate::cook::report_current(format!(
            "Blend: inputs need the same point count (A has {count}, B has {}).",
            b.point_count()
        ));
        return a.clone();
    }
    let attribute_weights = if attribute.is_empty() {
        None
    } else {
        match b.attributes.floats.get(attribute) {
            Some(column) if column.len() >= count => Some(column),
            _ => {
                crate::cook::report_current(format!(
                    "Blend: weight attribute `{attribute}` was not found on input B."
                ));
                None
            }
        }
    };
    let base = mix.clamp(0.0, 1.0);
    let weight = |index: usize| -> f32 {
        match attribute_weights {
            Some(column) => column[index].clamp(0.0, 1.0),
            None => base,
        }
    };
    let mut out = a.clone();
    for index in 0..count {
        let t = weight(index);
        out.positions[index] = a.positions[index].lerp(b.positions[index], t);
        if let (Some(an), Some(bn)) = (a.normals.get(index), b.normals.get(index)) {
            if blend_normals {
                out.normals[index] = an.lerp(*bn, t).normalize_or_zero();
            } else {
                out.normals[index] = an.normalize_or_zero();
            }
        }
        if let (Some(ac), Some(bc)) = (a.colors.get(index), b.colors.get(index)) {
            out.colors[index] = ac.lerp(*bc, t);
        }
        if let (Some(ap), Some(bp)) = (a.pscale.get(index), b.pscale.get(index)) {
            out.pscale[index] = ap + (bp - ap) * t;
        }
    }
    for (name, a_column) in &a.attributes.floats {
        if let Some(b_column) = b.attributes.floats.get(name)
            && a_column.len() >= count
            && b_column.len() >= count
        {
            let mixed: Vec<f32> = (0..count)
                .map(|index| a_column[index] + (b_column[index] - a_column[index]) * weight(index))
                .collect();
            out.attributes.floats.insert(name.clone(), mixed);
        }
    }
    for (name, a_column) in &a.attributes.vectors {
        if let Some(b_column) = b.attributes.vectors.get(name)
            && a_column.len() >= count
            && b_column.len() >= count
        {
            let mixed: Vec<glam::Vec3> = (0..count)
                .map(|index| a_column[index].lerp(b_column[index], weight(index)))
                .collect();
            out.attributes.vectors.insert(name.clone(), mixed);
        }
    }
    // Attributes only present on B come along untouched so downstream nodes
    // see the full B field.
    for (name, column) in &b.attributes.floats {
        out.attributes
            .floats
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    for (name, column) in &b.attributes.vectors {
        out.attributes
            .vectors
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    for (name, column) in &b.attributes.ints {
        out.attributes
            .ints
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    for (name, column) in &b.attributes.arrays {
        out.attributes
            .arrays
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    for (name, column) in &b.attributes.vector_arrays {
        out.attributes
            .vector_arrays
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    for (name, column) in &b.attributes.strings {
        out.attributes
            .strings
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    for (name, column) in &b.attributes.dicts {
        out.attributes
            .dicts
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    for (name, column) in &b.attributes.string_arrays {
        out.attributes
            .string_arrays
            .entry(name.clone())
            .or_insert_with(|| column.clone());
    }
    // Group membership is the union of both inputs, so a group built on either
    // branch survives the blend.
    for (name, members) in &b.groups.points {
        let entry = out.groups.points.entry(name.clone()).or_default();
        entry.extend(members.iter().copied());
        entry.sort_unstable();
        entry.dedup();
    }
    for (name, members) in &b.prim_groups {
        let entry = out.prim_groups.entry(name.clone()).or_default();
        entry.extend(members.iter().copied());
        entry.sort_unstable();
        entry.dedup();
    }
    for (name, column) in &b.edge_groups.edges {
        let entry = out.edge_groups.edges.entry(name.clone()).or_default();
        entry.extend(column.iter().copied());
        entry.sort_unstable();
        entry.dedup();
    }
    for (name, meta) in &b.attributes.meta {
        out.attributes
            .meta
            .entry(name.clone())
            .or_insert_with(|| meta.clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::Value;

    fn pair() -> (Geometry, Geometry) {
        let mut a = crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), 2);
        let mut b = a.clone();
        for position in &mut b.positions {
            position.y += 4.0;
        }
        let count = a.point_count();
        // Blend reads the weight attribute from input B.
        a.attributes
            .floats
            .insert("weight".to_string(), vec![1.0; count]);
        b.attributes.floats.insert(
            "weight".to_string(),
            (0..count).map(|i| i as f32 / (count - 1) as f32).collect(),
        );
        (a, b)
    }

    fn eval(inputs: &[Option<&Geometry>], values: Vec<Value>, title: &str) -> Geometry {
        crate::cook::clear(title);
        crate::cook::begin(title);
        let out = run(NodeKind::Blend, inputs, &Values(values)).expect("Blend runs");
        crate::cook::end();
        out
    }

    #[test]
    fn blend_mixes_positions_and_attributes_by_mix_and_weight() {
        let (a, b) = pair();
        let half = eval(
            &[Some(&a), Some(&b)],
            vec![
                Value::Float(0.5),
                Value::Text(String::new()),
                Value::Bool(true),
            ],
            "blend1",
        );
        let count = a.point_count();
        for index in 0..count {
            assert!((half.positions[index].y - (a.positions[index].y + 2.0)).abs() < 1e-5);
            assert!((half.pscale[index] - 1.0).abs() < 1e-5);
        }
        let weighted = eval(
            &[Some(&a), Some(&b)],
            vec![
                Value::Float(0.0),
                Value::Text("weight".to_string()),
                Value::Bool(true),
            ],
            "blend2",
        );
        assert!((weighted.positions[0].y - a.positions[0].y).abs() < 1e-5);
        assert!((weighted.positions[count - 1].y - (a.positions[count - 1].y + 4.0)).abs() < 1e-5);
        assert_eq!(
            weighted.attributes.floats["weight"].last().copied(),
            Some(1.0)
        );
    }

    #[test]
    fn blend_reports_missing_inputs_and_mismatched_counts() {
        let (a, b) = pair();
        let missing = eval(
            &[Some(&a), None],
            vec![
                Value::Float(0.5),
                Value::Text(String::new()),
                Value::Bool(false),
            ],
            "blend3",
        );
        assert_eq!(missing.positions, a.positions);
        assert!(
            crate::cook::error_for("blend3")
                .unwrap_or_default()
                .contains("input B is not connected")
        );
        let none = eval(
            &[None, Some(&b)],
            vec![
                Value::Float(0.5),
                Value::Text(String::new()),
                Value::Bool(false),
            ],
            "blend4",
        );
        assert!(none.is_empty());
        assert!(
            crate::cook::error_for("blend4")
                .unwrap_or_default()
                .contains("input A")
        );
        let mut smaller = b.clone();
        smaller.positions.pop();
        let mismatch = eval(
            &[Some(&a), Some(&smaller)],
            vec![
                Value::Float(0.5),
                Value::Text(String::new()),
                Value::Bool(false),
            ],
            "blend5",
        );
        assert_eq!(mismatch.positions, a.positions);
        assert!(
            crate::cook::error_for("blend5")
                .unwrap_or_default()
                .contains("same point count")
        );
        let bad_weight = eval(
            &[Some(&a), Some(&b)],
            vec![
                Value::Float(0.25),
                Value::Text("nope".to_string()),
                Value::Bool(false),
            ],
            "blend6",
        );
        assert!((bad_weight.positions[0].y - (a.positions[0].y + 1.0)).abs() < 1e-5);
        assert!(
            crate::cook::error_for("blend6")
                .unwrap_or_default()
                .contains("nope")
        );
    }
}
