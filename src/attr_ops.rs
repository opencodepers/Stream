//! Attribute Delete, Rename, Swap, Combine and Remap SOPs.
//!
//! The five operators share one pattern engine: whitespace or comma separated
//! tokens, `*`, `?` and `[abc]` / `[a-z]` / `[!abc]` wildcards, and a leading
//! `^` to remove matches from the selection. Rename and Swap substitute the
//! wildcard captures into the target pattern. Remap matches attribute names
//! with a full-string regular expression and expands `$1` / `${1}` captures in
//! the new name; numeric attributes are then mapped from the input range to the
//! output range on the selected rows of a group.
//!
//! Every operator keeps the exact column type of untouched attributes and
//! writes its result back to the attribute class table, so the Geometry
//! Spreadsheet, the Python panel and the headless export all see the same data.

use std::collections::HashSet;

use glam::Vec3;
use regex_lite::Regex;

use crate::geometry::Geometry;
use crate::nodes::{NodeKind, Values};
use crate::sop_attr::{Column, class_table, class_table_mut, row_count, row_mask, take_any};
use crate::sop_extra::slot;

const POINT: usize = 0;
const PRIM: usize = 1;
const DETAIL: usize = 2;
const VERTEX: usize = 3;

/// Run one of the attribute operators, or return `None` for every other kind.
pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Option<Geometry> {
    Some(match kind {
        NodeKind::AttributeDelete => attribute_delete(
            slot(inputs, 0)?,
            slot(inputs, 1),
            p.string(0),
            p.string(1),
            p.string(2),
            p.string(3),
            p.bv(4),
            p.bv(5),
        ),
        NodeKind::AttributeRename => attribute_rename(
            slot(inputs, 0)?,
            p.string(0),
            p.string(1),
            p.ev(2),
            p.ev(3),
            p.bv(4),
        ),
        NodeKind::AttributeSwap => {
            attribute_swap(slot(inputs, 0)?, p.ev(0), p.ev(1), p.string(2), p.string(3))
        }
        NodeKind::AttributeCombine => attribute_combine(
            slot(inputs, 0)?,
            p.ev(0),
            p.string(1),
            p.string(2),
            p.string(3),
            p.ev(4),
            p.f(5),
            p.f(6),
            p.f(7),
            p.string(8),
            p.bv(9),
        ),
        NodeKind::AttributeRemap => attribute_remap(
            slot(inputs, 0)?,
            p.ev(0),
            p.string(1),
            p.string(2),
            p.string(3),
            p.f(4),
            p.f(5),
            p.f(6),
            p.f(7),
            p.ev(8),
        ),
        _ => return None,
    })
}

// ---- pattern engine --------------------------------------------------------

fn escape_regex_char(out: &mut String, c: char) {
    if matches!(
        c,
        '.' | '+' | '(' | ')' | '|' | '^' | '$' | '?' | '*' | '[' | ']' | '{' | '}' | '\\'
    ) {
        out.push('\\');
    }
    out.push(c);
}

/// Translate one wildcard token into an anchored regular expression. Each `*`
/// and `?` becomes a capture group so targets can substitute the matched text.
fn wildcard_regex(pattern: &str) -> Option<Regex> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::from("^");
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        match c {
            '*' => out.push_str("(.*)"),
            '?' => out.push_str("(.)"),
            '\\' => {
                index += 1;
                if let Some(&next) = chars.get(index) {
                    escape_regex_char(&mut out, next);
                }
            }
            '[' => {
                // Take the class through the next closing bracket. A missing
                // bracket is a literal `[`.
                let Some(close) = chars[index + 1..].iter().position(|&ch| ch == ']') else {
                    out.push_str("\\[");
                    index += 1;
                    continue;
                };
                let content: String = chars[index + 1..index + 1 + close].iter().collect();
                if content.is_empty() {
                    out.push_str("\\[\\]");
                } else {
                    out.push('[');
                    let mut body = content.as_str();
                    if let Some(rest) = body.strip_prefix('!') {
                        out.push('^');
                        body = rest;
                    } else if let Some(rest) = body.strip_prefix('^') {
                        out.push('\\');
                        body = rest;
                        out.push_str(body);
                        out.push(']');
                        index += close + 2;
                        continue;
                    }
                    out.push_str(body);
                    out.push(']');
                }
                index += close + 2;
                continue;
            }
            other => escape_regex_char(&mut out, other),
        }
        index += 1;
    }
    out.push('$');
    Regex::new(&out).ok()
}

fn tokens(spec: &str) -> Vec<&str> {
    spec.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|token| !token.is_empty())
        .collect()
}

/// Select names from `candidates` with Houdini style pattern tokens: positive
/// tokens add matches and `^` tokens remove them, applied left to right.
fn select_names(candidates: &[String], spec: &str) -> Vec<String> {
    let mut chosen: Vec<String> = Vec::new();
    for token in tokens(spec) {
        let (negated, pattern) = match token.strip_prefix('^') {
            Some(rest) => (true, rest),
            None => (false, token),
        };
        if pattern.is_empty() {
            continue;
        }
        let Some(regex) = wildcard_regex(pattern) else {
            continue;
        };
        if negated {
            chosen.retain(|name| !regex.is_match(name));
        } else {
            for name in candidates {
                if regex.is_match(name) && !chosen.contains(name) {
                    chosen.push(name.clone());
                }
            }
        }
    }
    chosen
}

/// Capture groups of the first positive pattern token that matches `name`.
fn wildcard_captures(spec: &str, name: &str) -> Vec<String> {
    for token in tokens(spec) {
        if token.starts_with('^') {
            continue;
        }
        let Some(regex) = wildcard_regex(token) else {
            continue;
        };
        if let Some(captures) = regex.captures(name) {
            let mut groups = Vec::new();
            let mut index = 1;
            while let Some(group) = captures.get(index) {
                groups.push(group.as_str().to_string());
                index += 1;
            }
            return groups;
        }
    }
    Vec::new()
}

fn has_wildcards(pattern: &str) -> bool {
    pattern.contains('*') || pattern.contains('?')
}

/// Fill `*` (whole capture) and `?` (first character of a capture) in a target
/// pattern from left to right.
fn substitute_wildcards(template: &str, captures: &[String]) -> String {
    let mut out = String::new();
    let mut next = 0;
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(&literal) = chars.peek() {
                    out.push(literal);
                    chars.next();
                } else {
                    out.push('\\');
                }
            }
            '*' => {
                if let Some(capture) = captures.get(next) {
                    out.push_str(capture);
                    next += 1;
                }
            }
            '?' => {
                if let Some(capture) = captures.get(next) {
                    if let Some(first) = capture.chars().next() {
                        out.push(first);
                    }
                    next += 1;
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Compile a full-string regular expression for Attribute Remap. An invalid
/// expression falls back to the wildcard matcher so a plain name still works.
fn compile_full_regex(pattern: &str) -> Option<Regex> {
    let pattern = pattern.trim();
    if pattern.is_empty() {
        return None;
    }
    Regex::new(&format!("^(?:{pattern})$"))
        .ok()
        .or_else(|| wildcard_regex(pattern))
}

/// Expand `$1`, `${1}` and `$$` in a regex replacement template.
fn expand_regex(template: &str, captures: &regex_lite::Captures) -> String {
    let mut out = String::new();
    let chars: Vec<char> = template.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        if c != '$' {
            out.push(c);
            index += 1;
            continue;
        }
        match chars.get(index + 1).copied() {
            Some('$') => {
                out.push('$');
                index += 2;
            }
            Some('{') => {
                let mut end = index + 2;
                let mut digits = String::new();
                while end < chars.len() && chars[end].is_ascii_digit() {
                    digits.push(chars[end]);
                    end += 1;
                }
                if !digits.is_empty() && chars.get(end) == Some(&'}') {
                    if let Ok(group) = digits.parse::<usize>()
                        && let Some(matched) = captures.get(group)
                    {
                        out.push_str(matched.as_str());
                    }
                    index = end + 1;
                } else {
                    out.push('$');
                    index += 1;
                }
            }
            Some(next) if next.is_ascii_digit() => {
                let mut end = index + 1;
                let mut digits = String::new();
                // Take the longest group number that exists, so `$12` is group
                // 12 when present and group 1 followed by `2` otherwise.
                while end < chars.len() && chars[end].is_ascii_digit() {
                    digits.push(chars[end]);
                    end += 1;
                }
                let mut consumed = 0;
                let mut group = digits.parse::<usize>().ok();
                while let Some(number) = group {
                    if number <= captures.len().saturating_sub(1) && number > 0 {
                        break;
                    }
                    if digits.len() <= 1 {
                        group = None;
                        break;
                    }
                    digits.pop();
                    group = digits.parse::<usize>().ok();
                }
                if let Some(number) = group
                    && let Some(matched) = captures.get(number)
                {
                    out.push_str(matched.as_str());
                    consumed = digits.len();
                }
                index += 1 + consumed.max(1).min(chars.len().saturating_sub(index + 1));
            }
            _ => {
                out.push('$');
                index += 1;
            }
        }
    }
    out
}

// ---- column helpers --------------------------------------------------------

fn normalise_class(choice: usize) -> usize {
    choice.min(3)
}

/// Attribute names that can be selected on a class, including the point
/// built-ins `Cd` and `pscale`, sorted and duplicate free.
fn candidates(geo: &Geometry, class: usize) -> Vec<String> {
    let mut names = class_table(geo, class).names();
    if class == POINT {
        names.push("Cd".to_string());
        names.push("pscale".to_string());
    }
    names.sort();
    names.dedup();
    names
}

fn exists_in(geo: &Geometry, class: usize, name: &str) -> bool {
    if class == POINT && (name == "Cd" || name == "pscale") {
        return true;
    }
    Column::take(class_table(geo, class), name).is_some()
}

fn delete_column(geo: &mut Geometry, class: usize, name: &str) {
    class_table_mut(geo, class).remove(name);
    if class == POINT {
        if name == "Cd" {
            geo.colors.fill(Vec3::ONE);
        } else if name == "pscale" {
            geo.pscale.fill(1.0);
        }
    }
}

fn resize_column(column: Column, rows: usize) -> Column {
    match column {
        Column::Float(mut values) => {
            values.resize(rows, 0.0);
            Column::Float(values)
        }
        Column::Int(mut values) => {
            values.resize(rows, 0);
            Column::Int(values)
        }
        Column::Vector(mut values) => {
            values.resize(rows, Vec3::ZERO);
            Column::Vector(values)
        }
        Column::Array(mut values) => {
            values.resize(rows, Vec::new());
            Column::Array(values)
        }
        Column::VectorArray(mut values) => {
            values.resize(rows, Vec::new());
            Column::VectorArray(values)
        }
        Column::String(mut values) => {
            values.resize(rows, String::new());
            Column::String(values)
        }
        Column::Dict(mut values) => {
            values.resize(rows, Default::default());
            Column::Dict(values)
        }
        Column::StringArray(mut values) => {
            values.resize(rows, Vec::new());
            Column::StringArray(values)
        }
    }
}

fn write_column(geo: &mut Geometry, class: usize, name: &str, column: Column) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    let rows = row_count(geo, class);
    let column = resize_column(column, rows);
    if class == POINT && name == "Cd" {
        if let Column::Vector(values) = column {
            geo.colors = values;
            class_table_mut(geo, class).remove(name);
            return;
        }
        geo.colors.fill(Vec3::ONE);
    }
    if class == POINT && name == "pscale" {
        if let Column::Float(values) = column {
            geo.pscale = values;
            class_table_mut(geo, class).remove(name);
            return;
        }
        geo.pscale.fill(1.0);
    }
    column.write(class_table_mut(geo, class), name);
}

fn is_numeric(column: &Column) -> bool {
    matches!(
        column,
        Column::Float(_)
            | Column::Int(_)
            | Column::Vector(_)
            | Column::Array(_)
            | Column::VectorArray(_)
    )
}

fn scalar_at(column: &Column, row: usize) -> Option<f32> {
    match column {
        Column::Float(values) => Some(values.get(row).copied().unwrap_or(0.0)),
        Column::Int(values) => Some(values.get(row).copied().unwrap_or(0) as f32),
        Column::Vector(values) => Some(values.get(row).map_or(0.0, |value| value.length())),
        Column::Array(values) => Some(
            values
                .get(row)
                .map_or(0.0, |items| items.iter().map(|v| v * v).sum::<f32>().sqrt()),
        ),
        Column::VectorArray(values) => Some(values.get(row).map_or(0.0, |items| {
            items.iter().map(|v| v.length_squared()).sum::<f32>().sqrt()
        })),
        _ => None,
    }
}

fn vector_at(column: &Column, row: usize) -> Option<Vec3> {
    match column {
        Column::Vector(values) => Some(values.get(row).copied().unwrap_or(Vec3::ZERO)),
        Column::Float(values) => Some(Vec3::splat(values.get(row).copied().unwrap_or(0.0))),
        Column::Int(values) => Some(Vec3::splat(values.get(row).copied().unwrap_or(0) as f32)),
        Column::Array(values) => Some(values.get(row).map_or(Vec3::ZERO, |items| {
            Vec3::new(
                items.first().copied().unwrap_or(0.0),
                items.get(1).copied().unwrap_or(0.0),
                items.get(2).copied().unwrap_or(0.0),
            )
        })),
        Column::VectorArray(values) => Some(
            values
                .get(row)
                .and_then(|items| items.first().copied())
                .unwrap_or(Vec3::ZERO),
        ),
        _ => None,
    }
}

fn text_items(column: &Column, row: usize, separator: &str) -> Vec<String> {
    match column {
        Column::String(values) => values
            .get(row)
            .filter(|value| !value.is_empty())
            .map(|value| vec![value.clone()])
            .unwrap_or_default(),
        Column::StringArray(values) => values
            .get(row)
            .map(|items| {
                items
                    .iter()
                    .filter(|item| !item.is_empty())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default(),
        Column::Dict(values) => values
            .get(row)
            .map(|entries| {
                entries
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect()
            })
            .unwrap_or_default(),
        Column::Float(values) => values
            .get(row)
            .map(|value| vec![format_number(*value)])
            .unwrap_or_default(),
        Column::Int(values) => values
            .get(row)
            .map(|value| vec![value.to_string()])
            .unwrap_or_default(),
        Column::Vector(values) => values
            .get(row)
            .map(|value| {
                vec![
                    vec![
                        format_number(value.x),
                        format_number(value.y),
                        format_number(value.z),
                    ]
                    .join(separator),
                ]
            })
            .unwrap_or_default(),
        Column::Array(values) => values
            .get(row)
            .map(|items| items.iter().map(|value| format_number(*value)).collect())
            .unwrap_or_default(),
        Column::VectorArray(values) => values
            .get(row)
            .map(|items| {
                items
                    .iter()
                    .map(|value| {
                        vec![
                            format_number(value.x),
                            format_number(value.y),
                            format_number(value.z),
                        ]
                        .join(separator)
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn format_number(value: f32) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let text = format!("{value:.6}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

// ---- Attribute Delete ------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn attribute_delete(
    src: &Geometry,
    reference: Option<&Geometry>,
    point_spec: &str,
    vertex_spec: &str,
    prim_spec: &str,
    detail_spec: &str,
    delete_non_selected: bool,
    prepend_reference: bool,
) -> Geometry {
    let mut out = src.clone();
    let classes = [
        (POINT, point_spec),
        (VERTEX, vertex_spec),
        (PRIM, prim_spec),
        (DETAIL, detail_spec),
    ];
    for (class, spec) in classes {
        let mut full = spec.trim().to_string();
        if prepend_reference && let Some(reference) = reference {
            let names = candidates(reference, class);
            if !names.is_empty() {
                let prefix = names.join(" ");
                full = if full.is_empty() {
                    prefix
                } else {
                    format!("{prefix} {full}")
                };
            }
        }
        if tokens(&full).is_empty() {
            continue;
        }
        let names = candidates(&out, class);
        let selected: HashSet<String> = select_names(&names, &full).into_iter().collect();
        let doomed: Vec<String> = names
            .into_iter()
            .filter(|name| selected.contains(name) != delete_non_selected)
            .collect();
        for name in doomed {
            delete_column(&mut out, class, &name);
        }
    }
    out
}

// ---- Attribute Rename ------------------------------------------------------

fn attribute_rename(
    src: &Geometry,
    from_spec: &str,
    to: &str,
    mode: usize,
    class_choice: usize,
    overwrite: bool,
) -> Geometry {
    let mut out = src.clone();
    let from_spec = from_spec.trim();
    let to = to.trim();
    if from_spec.is_empty() || to.is_empty() {
        return out;
    }
    let classes: Vec<usize> = match class_choice {
        0 => vec![POINT, PRIM, DETAIL, VERTEX],
        1 => vec![POINT],
        2 => vec![PRIM],
        3 => vec![DETAIL],
        4 => vec![VERTEX],
        _ => vec![POINT, PRIM, DETAIL, VERTEX],
    };
    for class in classes {
        let names = candidates(&out, class);
        let matched = select_names(&names, from_spec);
        if matched.is_empty() {
            continue;
        }
        let multiple = matched.len() > 1;
        let mut pairs: Vec<(String, String)> = Vec::new();
        for (index, name) in matched.iter().enumerate() {
            let new_name = match mode {
                1 => format!("{to}{name}"),
                2 => format!("{name}{to}"),
                _ => {
                    if has_wildcards(to) {
                        // In the destination pattern `*` is the whole matched
                        // name, so `elev_*` renames `height` to `elev_height`.
                        let slots = to.chars().filter(|c| *c == '*' || *c == '?').count();
                        let captures = vec![name.clone(); slots];
                        substitute_wildcards(to, &captures)
                    } else if multiple {
                        format!("{to}_{}", index + 1)
                    } else {
                        to.to_string()
                    }
                }
            };
            let new_name = new_name.trim().to_string();
            if new_name.is_empty() || new_name == *name {
                continue;
            }
            pairs.push((name.clone(), new_name));
        }
        if pairs.is_empty() {
            continue;
        }
        let old_names: HashSet<String> = pairs.iter().map(|(old, _)| old.clone()).collect();
        let mut accepted: Vec<(String, String)> = Vec::new();
        for (old, new) in pairs {
            if !overwrite && !old_names.contains(&new) && exists_in(src, class, &new) {
                continue;
            }
            accepted.push((old, new));
        }
        if accepted.is_empty() {
            continue;
        }
        let rows = row_count(&out, class);
        let payload: Vec<(String, String, Column)> = accepted
            .iter()
            .filter_map(|(old, new)| {
                take_any(src, class, old)
                    .map(|column| (old.clone(), new.clone(), resize_column(column, rows)))
            })
            .collect();
        for (old, _) in &accepted {
            delete_column(&mut out, class, old);
        }
        for (_old, new, column) in payload {
            write_column(&mut out, class, &new, column);
        }
    }
    out
}

// ---- Attribute Swap --------------------------------------------------------

fn attribute_swap(
    src: &Geometry,
    method: usize,
    class_choice: usize,
    source_spec: &str,
    destination_spec: &str,
) -> Geometry {
    let mut out = src.clone();
    let class = normalise_class(class_choice);
    let source_spec = source_spec.trim();
    let destination_spec = destination_spec.trim();
    if source_spec.is_empty() || destination_spec.is_empty() {
        return out;
    }
    let names = candidates(&out, class);
    let source_names = select_names(&names, source_spec);
    if source_names.is_empty() {
        return out;
    }
    let multiple = source_names.len() > 1;
    let destination_wild = has_wildcards(destination_spec);
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (index, name) in source_names.iter().enumerate() {
        let destination = if destination_wild {
            let captures = wildcard_captures(source_spec, name);
            substitute_wildcards(destination_spec, &captures)
        } else if multiple {
            format!("{destination_spec}_{}", index + 1)
        } else {
            destination_spec.to_string()
        };
        let destination = destination.trim().to_string();
        if destination.is_empty() || destination == *name {
            continue;
        }
        pairs.push((name.clone(), destination));
    }
    for (a, b) in pairs {
        let ca = take_any(&out, class, &a);
        let cb = take_any(&out, class, &b);
        match method {
            1 => {
                // Move: source takes the destination name and replaces it.
                if let Some(column) = ca {
                    delete_column(&mut out, class, &a);
                    write_column(&mut out, class, &b, column);
                }
            }
            2 => {
                // Copy: source stays and destination is overwritten.
                if let Some(column) = ca {
                    write_column(&mut out, class, &b, column);
                }
            }
            _ => {
                // Swap: both columns exchange their names, preserving types.
                match (ca, cb) {
                    (Some(a_col), Some(b_col)) => {
                        write_column(&mut out, class, &a, b_col);
                        write_column(&mut out, class, &b, a_col);
                    }
                    (Some(a_col), None) => write_column(&mut out, class, &b, a_col),
                    (None, Some(b_col)) => write_column(&mut out, class, &a, b_col),
                    (None, None) => {}
                }
            }
        }
    }
    out
}

// ---- Attribute Combine -----------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn attribute_combine(
    src: &Geometry,
    class_choice: usize,
    group: &str,
    destination: &str,
    sources_spec: &str,
    operation: usize,
    scale: f32,
    offset: f32,
    blend: f32,
    separator: &str,
    delete_sources: bool,
) -> Geometry {
    let mut out = src.clone();
    let class = normalise_class(class_choice);
    let destination = destination.trim();
    if destination.is_empty() || sources_spec.trim().is_empty() {
        return out;
    }
    let names = candidates(&out, class);
    let source_names = select_names(&names, sources_spec);
    let destination_existing = take_any(src, class, destination);
    if source_names.is_empty() && destination_existing.is_none() {
        return out;
    }
    let rows = row_count(src, class);
    let mask = row_mask(src, class, group);
    let blend = blend.clamp(0.0, 1.0);
    let separator = if separator.is_empty() {
        ", "
    } else {
        separator
    };

    if operation == 8 {
        // Join Text / merge lists.
        let destination_is_list = matches!(destination_existing, Some(Column::StringArray(_)))
            || (destination_existing.is_none()
                && source_names.iter().any(|name| {
                    matches!(take_any(src, class, name), Some(Column::StringArray(_)))
                }));
        let destination_in_sources = source_names.iter().any(|name| name == destination);
        let mut strings = vec![String::new(); rows];
        let mut lists: Vec<Vec<String>> = vec![Vec::new(); rows];
        if !destination_in_sources && let Some(existing) = &destination_existing {
            let existing = resize_column(existing.clone(), rows);
            for row in 0..rows {
                let seed = text_items(&existing, row, separator);
                if destination_is_list {
                    lists[row] = seed;
                } else if !seed.is_empty() {
                    strings[row] = seed.join(separator);
                }
            }
        }
        for name in &source_names {
            let Some(column) = take_any(src, class, name).map(|c| resize_column(c, rows)) else {
                continue;
            };
            for row in 0..rows {
                if !mask.get(row).copied().unwrap_or(false) {
                    continue;
                }
                let items = text_items(&column, row, separator);
                if destination_is_list {
                    lists[row].extend(items);
                } else if !items.is_empty() {
                    if !strings[row].is_empty() {
                        strings[row].push_str(separator);
                    }
                    strings[row].push_str(&items.join(separator));
                }
            }
        }
        let column = if destination_is_list {
            Column::StringArray(lists)
        } else {
            Column::String(strings)
        };
        write_column(&mut out, class, destination, column);
    } else {
        let destination_in_sources = source_names.iter().any(|name| name == destination);
        let existing_numeric = if destination_in_sources {
            None
        } else {
            destination_existing
                .as_ref()
                .filter(|column| is_numeric(column))
                .cloned()
        };
        let first_numeric = source_names
            .iter()
            .find_map(|name| take_any(src, class, name).filter(is_numeric));
        let Some(sample) = existing_numeric.as_ref().or(first_numeric.as_ref()) else {
            if delete_sources {
                for name in &source_names {
                    if name != destination {
                        delete_column(&mut out, class, name);
                    }
                }
            }
            return out;
        };
        let as_vector = matches!(
            sample,
            Column::Vector(_) | Column::VectorArray(_) | Column::Array(_)
        ) && !matches!(
            existing_numeric,
            Some(Column::Float(_)) | Some(Column::Int(_))
        );
        let as_int = matches!(sample, Column::Int(_)) && !as_vector;
        if as_vector {
            let mut values = vec![Vec3::ZERO; rows];
            if let Some(existing) = &existing_numeric {
                let existing = resize_column(existing.clone(), rows);
                for (row, slot_value) in values.iter_mut().enumerate() {
                    *slot_value = vector_at(&existing, row).unwrap_or(Vec3::ZERO);
                }
            }
            for name in &source_names {
                let Some(column) = take_any(src, class, name).map(|c| resize_column(c, rows))
                else {
                    continue;
                };
                for (row, slot_value) in values.iter_mut().enumerate() {
                    if !mask.get(row).copied().unwrap_or(false) {
                        continue;
                    }
                    let Some(source) = vector_at(&column, row) else {
                        continue;
                    };
                    let source = source * scale + Vec3::splat(offset);
                    let current = *slot_value;
                    let candidate = match operation {
                        0 => source,
                        1 => current + source,
                        2 => current - source,
                        3 => current * source,
                        4 => Vec3::new(
                            divide(current.x, source.x),
                            divide(current.y, source.y),
                            divide(current.z, source.z),
                        ),
                        5 => (current + source) * 0.5,
                        6 => current.max(source),
                        7 => current.min(source),
                        _ => current + source,
                    };
                    *slot_value = current.lerp(candidate, blend);
                }
            }
            write_column(&mut out, class, destination, Column::Vector(values));
        } else {
            let mut values = vec![0.0_f32; rows];
            if let Some(existing) = &existing_numeric {
                let existing = resize_column(existing.clone(), rows);
                for (row, slot_value) in values.iter_mut().enumerate() {
                    *slot_value = scalar_at(&existing, row).unwrap_or(0.0);
                }
            }
            for name in &source_names {
                let Some(column) = take_any(src, class, name).map(|c| resize_column(c, rows))
                else {
                    continue;
                };
                for (row, slot_value) in values.iter_mut().enumerate() {
                    if !mask.get(row).copied().unwrap_or(false) {
                        continue;
                    }
                    let Some(source) = scalar_at(&column, row) else {
                        continue;
                    };
                    let source = source * scale + offset;
                    let current = *slot_value;
                    let candidate = match operation {
                        0 => source,
                        1 => current + source,
                        2 => current - source,
                        3 => current * source,
                        4 => divide(current, source),
                        5 => (current + source) * 0.5,
                        6 => current.max(source),
                        7 => current.min(source),
                        _ => current + source,
                    };
                    *slot_value = current + (candidate - current) * blend;
                }
            }
            let column = if as_int {
                Column::Int(values.iter().map(|value| value.round() as i32).collect())
            } else {
                Column::Float(values)
            };
            write_column(&mut out, class, destination, column);
        }
    }

    if delete_sources {
        for name in &source_names {
            if name != destination {
                delete_column(&mut out, class, name);
            }
        }
    }
    out
}

fn divide(a: f32, b: f32) -> f32 {
    if b.abs() < 1e-12 { 0.0 } else { a / b }
}

// ---- Attribute Remap -------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn attribute_remap(
    src: &Geometry,
    class_choice: usize,
    group: &str,
    original: &str,
    new_name: &str,
    in_min: f32,
    in_max: f32,
    out_min: f32,
    out_max: f32,
    out_of_range: usize,
) -> Geometry {
    let mut out = src.clone();
    let class = normalise_class(class_choice);
    let original = original.trim();
    if original.is_empty() {
        return out;
    }
    let Some(regex) = compile_full_regex(original) else {
        return out;
    };
    let names = candidates(&out, class);
    let matched: Vec<String> = names
        .iter()
        .filter(|name| regex.is_match(name))
        .cloned()
        .collect();
    if matched.is_empty() {
        return out;
    }
    let rows = row_count(&out, class);
    let mask = row_mask(&out, class, group);
    let multiple = matched.len() > 1;
    let template = new_name.trim();
    for (index, name) in matched.iter().enumerate() {
        let output_name = if template.is_empty() {
            name.clone()
        } else {
            let expanded = regex
                .captures(name)
                .map(|captures| expand_regex(template, &captures))
                .unwrap_or_else(|| template.to_string());
            if multiple && !template.contains('$') {
                format!("{template}_{}", index + 1)
            } else {
                expanded
            }
        };
        let output_name = output_name.trim().to_string();
        if output_name.is_empty() {
            continue;
        }
        let Some(column) = take_any(src, class, name) else {
            continue;
        };
        let mapped = remap_column(
            &column,
            rows,
            &mask,
            in_min,
            in_max,
            out_min,
            out_max,
            out_of_range,
        );
        write_column(&mut out, class, &output_name, mapped);
    }
    out
}

fn remap_value(
    value: f32,
    in_min: f32,
    in_max: f32,
    out_min: f32,
    out_max: f32,
    out_of_range: usize,
) -> f32 {
    let span = in_max - in_min;
    let span = if span.abs() < 1e-9 { 1e-9 } else { span };
    let t = (value - in_min) / span;
    let t = match out_of_range {
        0 => t.clamp(0.0, 1.0),
        1 => t.rem_euclid(1.0),
        _ => t,
    };
    let mapped = if out_of_range == 1 && span < 0.0 {
        // A reversed input range with repeat keeps the output direction.
        out_min + (out_max - out_min) * t
    } else {
        out_min + (out_max - out_min) * t
    };
    if mapped.is_finite() { mapped } else { out_min }
}

#[allow(clippy::too_many_arguments)]
fn remap_column(
    column: &Column,
    rows: usize,
    mask: &[bool],
    in_min: f32,
    in_max: f32,
    out_min: f32,
    out_max: f32,
    out_of_range: usize,
) -> Column {
    let remap = |value: f32| remap_value(value, in_min, in_max, out_min, out_max, out_of_range);
    match column {
        Column::Float(values) => Column::Float(
            (0..rows)
                .map(|row| {
                    let value = values.get(row).copied().unwrap_or(0.0);
                    if mask.get(row).copied().unwrap_or(false) {
                        remap(value)
                    } else {
                        value
                    }
                })
                .collect(),
        ),
        Column::Int(values) => Column::Int(
            (0..rows)
                .map(|row| {
                    let value = values.get(row).copied().unwrap_or(0);
                    if mask.get(row).copied().unwrap_or(false) {
                        remap(value as f32).round() as i32
                    } else {
                        value
                    }
                })
                .collect(),
        ),
        Column::Vector(values) => Column::Vector(
            (0..rows)
                .map(|row| {
                    let value = values.get(row).copied().unwrap_or(Vec3::ZERO);
                    if mask.get(row).copied().unwrap_or(false) {
                        Vec3::new(remap(value.x), remap(value.y), remap(value.z))
                    } else {
                        value
                    }
                })
                .collect(),
        ),
        Column::Array(values) => Column::Array(
            (0..rows)
                .map(|row| {
                    let items = values.get(row).cloned().unwrap_or_default();
                    if mask.get(row).copied().unwrap_or(false) {
                        items.into_iter().map(remap).collect()
                    } else {
                        items
                    }
                })
                .collect(),
        ),
        Column::VectorArray(values) => Column::VectorArray(
            (0..rows)
                .map(|row| {
                    let items = values.get(row).cloned().unwrap_or_default();
                    if mask.get(row).copied().unwrap_or(false) {
                        items
                            .into_iter()
                            .map(|value| Vec3::new(remap(value.x), remap(value.y), remap(value.z)))
                            .collect()
                    } else {
                        items
                    }
                })
                .collect(),
        ),
        other => resize_column(other.clone(), rows),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attributes::Attributes;

    fn grid() -> Geometry {
        let mut geo = crate::geometry::grid_mesh(glam::Vec2::new(2.0, 2.0), 2);
        let count = geo.point_count();
        let heights: Vec<f32> = (0..count).map(|index| index as f32 / 8.0).collect();
        geo.attributes
            .floats
            .insert("height".to_string(), heights.clone());
        geo.attributes.floats.insert(
            "height_bias".to_string(),
            heights.iter().map(|value| *value + 1.0).collect(),
        );
        geo.attributes.floats.insert(
            "width".to_string(),
            (0..count)
                .map(|index| if index % 2 == 0 { 2.0 } else { 4.0 })
                .collect(),
        );
        geo.attributes.strings.insert(
            "tag".to_string(),
            (0..count).map(|index| format!("p{index}")).collect(),
        );
        geo.attributes.vectors.insert(
            "left_dir".to_string(),
            vec![Vec3::new(1.0, 0.0, 0.0); count],
        );
        geo.attributes.vectors.insert(
            "right_dir".to_string(),
            vec![Vec3::new(0.0, 1.0, 0.0); count],
        );
        let mut prim = Attributes::default();
        prim.string_arrays.insert(
            "list_a".to_string(),
            vec![vec!["a".to_string(), "b".to_string()]; geo.tri_count()],
        );
        prim.string_arrays.insert(
            "list_b".to_string(),
            vec![vec!["c".to_string()]; geo.tri_count()],
        );
        geo.prim_attributes = prim;
        geo.groups.points.insert(
            "first".to_string(),
            (0..count / 2).map(|i| i as u32).collect(),
        );
        geo
    }

    #[test]
    fn delete_uses_wildcards_inversion_and_the_reference_input() {
        let geo = grid();
        let mut reference = Geometry::new();
        reference
            .attributes
            .floats
            .insert("width".to_string(), vec![0.0]);
        let out = attribute_delete(&geo, None, "height* ^height_bias", "", "", "", false, false);
        assert!(!out.attributes.floats.contains_key("height"));
        assert!(out.attributes.floats.contains_key("height_bias"));
        assert!(out.attributes.floats.contains_key("width"));

        let inverted = attribute_delete(&geo, None, "height*", "", "", "", true, false);
        assert!(inverted.attributes.floats.contains_key("height"));
        assert!(inverted.attributes.floats.contains_key("height_bias"));
        assert!(!inverted.attributes.floats.contains_key("width"));
        assert!(!inverted.attributes.strings.contains_key("tag"));

        // The prepended reference geometry contributes `width` to the pattern.
        let from_ref = attribute_delete(&geo, Some(&reference), "width", "", "", "", false, true);
        assert!(!from_ref.attributes.floats.contains_key("width"));
        assert!(from_ref.attributes.floats.contains_key("height"));

        // Deleting the built-in Cd resets the point colour to white.
        let mut coloured = geo.clone();
        coloured.colors.fill(Vec3::new(1.0, 0.0, 0.0));
        let cleared = attribute_delete(&coloured, None, "Cd", "", "", "", false, false);
        assert!(cleared.colors.iter().all(|c| *c == Vec3::ONE));

        // Primitive and detail classes use their own pattern fields.
        let prim = attribute_delete(&geo, None, "", "", "list_*", "", false, false);
        assert!(prim.prim_attributes.names().is_empty());
    }

    #[test]
    fn rename_handles_wildcards_prefix_suffix_class_and_overwrite() {
        let geo = grid();
        let out = attribute_rename(&geo, "height*", "elev_*", 0, 1, true);
        assert!(out.attributes.floats.contains_key("elev_height"));
        assert!(out.attributes.floats.contains_key("elev_height_bias"));
        assert!(!out.attributes.floats.contains_key("height"));
        // Other classes stay untouched in the Point class mode.
        assert!(out.prim_attributes.string_arrays.contains_key("list_a"));

        let single = attribute_rename(&geo, "height", "elevation", 0, 0, true);
        assert!(single.attributes.floats.contains_key("elevation"));

        let prefix = attribute_rename(&geo, "height", "old_", 1, 1, true);
        assert!(prefix.attributes.floats.contains_key("old_height"));
        let suffix = attribute_rename(&geo, "height", "_v2", 2, 1, true);
        assert!(suffix.attributes.floats.contains_key("height_v2"));

        // `width` exists, so overwrite off keeps the source attribute.
        let blocked = attribute_rename(&geo, "height", "width", 0, 1, false);
        assert!(blocked.attributes.floats.contains_key("height"));
        let original_width = blocked.attributes.floats["width"].clone();
        assert_eq!(original_width, geo.attributes.floats["width"]);
        let replaced = attribute_rename(&geo, "height", "width", 0, 1, true);
        assert!(!replaced.attributes.floats.contains_key("height"));
        assert_eq!(
            replaced.attributes.floats["width"],
            geo.attributes.floats["height"]
        );
    }

    #[test]
    fn swap_move_copy_exchange_names_and_keep_types() {
        let geo = grid();
        // Types differ between `height` (float) and `tag` (string): a Swap
        // must still exchange the columns and keep each type.
        let swapped = attribute_swap(&geo, 0, 0, "height", "tag");
        assert!(swapped.attributes.strings.contains_key("height"));
        assert!(swapped.attributes.floats.contains_key("tag"));
        assert_eq!(swapped.attributes.strings["height"][0], "p0");
        assert_eq!(swapped.attributes.floats["tag"][0], 0.0);

        let wild = attribute_swap(&geo, 0, 0, "left_*", "right_*");
        assert_eq!(wild.attributes.vectors["left_dir"][0], Vec3::Y);
        assert_eq!(wild.attributes.vectors["right_dir"][0], Vec3::X);

        let moved = attribute_swap(&geo, 1, 0, "height_bias", "height");
        assert!(!moved.attributes.floats.contains_key("height_bias"));
        assert_eq!(moved.attributes.floats["height"][0], 1.0);

        let copied = attribute_swap(&geo, 2, 0, "height", "width");
        assert!(copied.attributes.floats.contains_key("height"));
        assert_eq!(
            copied.attributes.floats["width"],
            geo.attributes.floats["height"]
        );

        // One missing side: Swap copies the existing attribute across.
        let one_sided = attribute_swap(&geo, 0, 0, "height", "missing");
        assert!(one_sided.attributes.floats.contains_key("height"));
        assert_eq!(
            one_sided.attributes.floats["missing"],
            geo.attributes.floats["height"]
        );
    }

    #[test]
    fn combine_adds_numeric_columns_and_joins_string_lists() {
        let geo = grid();
        let scaled = attribute_combine(
            &geo,
            0,
            "",
            "total",
            "height width",
            1,
            2.0,
            1.0,
            1.0,
            ", ",
            true,
        );
        assert!(scaled.attributes.floats.contains_key("total"));
        assert!(!scaled.attributes.floats.contains_key("height"));
        assert!(!scaled.attributes.floats.contains_key("width"));
        let expected = geo.attributes.floats["height"][0] * 2.0
            + 1.0
            + geo.attributes.floats["width"][0] * 2.0
            + 1.0;
        assert!((scaled.attributes.floats["total"][0] - expected).abs() < 1e-5);

        // Average/divide and blend behave per row and honor the group mask.
        let blended = attribute_combine(
            &geo,
            0,
            "first",
            "mixed",
            "height width",
            1,
            1.0,
            0.0,
            0.5,
            ", ",
            false,
        );
        let count = geo.point_count();
        let first = geo.groups.points["first"].len();
        assert!(
            (blended.attributes.floats["mixed"][0]
                - (geo.attributes.floats["height"][0] + geo.attributes.floats["width"][0]) * 0.5)
                .abs()
                < 1e-5
        );
        assert_eq!(blended.attributes.floats["mixed"][count - 1], 0.0);
        assert_eq!(first, count / 2);

        // Vector destination uses component-wise math.
        let vectors = attribute_combine(
            &geo,
            0,
            "",
            "dir",
            "left_dir right_dir",
            1,
            1.0,
            0.0,
            1.0,
            ", ",
            false,
        );
        assert_eq!(
            vectors.attributes.vectors["dir"][0],
            Vec3::new(1.0, 1.0, 0.0)
        );

        // Join Text merges two string-array primitive attributes into one list.
        let joined = attribute_combine(
            &geo,
            1,
            "",
            "list_all",
            "list_a list_b",
            8,
            1.0,
            0.0,
            1.0,
            ", ",
            true,
        );
        assert!(
            joined
                .prim_attributes
                .string_arrays
                .contains_key("list_all")
        );
        assert_eq!(
            joined.prim_attributes.string_arrays["list_all"][0],
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );
        assert!(!joined.prim_attributes.string_arrays.contains_key("list_a"));

        // Join Text into a String attribute uses the separator.
        let text = attribute_combine(
            &geo,
            0,
            "",
            "joined",
            "tag height",
            8,
            1.0,
            0.0,
            1.0,
            "|",
            false,
        );
        assert_eq!(text.attributes.strings["joined"][1], "p1|0.125");
    }

    #[test]
    fn remap_renames_with_regex_and_maps_ranges_with_groups() {
        let geo = grid();
        let out = attribute_remap(
            &geo,
            0,
            "",
            "(height)(_bias)?",
            "$1$2_v2",
            0.0,
            1.0,
            0.0,
            10.0,
            0,
        );
        // Two attributes match the regex; `$1$2` fills in the captures.
        assert!(out.attributes.floats.contains_key("height_v2"));
        assert!(out.attributes.floats.contains_key("height_bias_v2"));
        assert!(
            out.attributes.floats.contains_key("height"),
            "new-name mode keeps the source"
        );
        assert!((out.attributes.floats["height_v2"][2] - 2.5).abs() < 1e-4);

        // Group mask: only the first half of the rows is remapped.
        let grouped = attribute_remap(&geo, 0, "first", "height", "height", 0.0, 1.0, 0.0, 10.0, 0);
        let count = geo.point_count();
        assert!((grouped.attributes.floats["height"][0] - 0.0).abs() < 1e-5);
        assert!((grouped.attributes.floats["height"][2] - 2.5).abs() < 1e-4);
        assert_eq!(
            grouped.attributes.floats["height"][count - 1],
            geo.attributes.floats["height"][count - 1]
        );

        // Clamp, Repeat and Extrapolate: width is 2 on even points and 4 on
        // odd points, so t = 1 and t = 3 over the input range 1..2.
        let clamp = attribute_remap(&geo, 0, "", "width", "mapped", 1.0, 2.0, 0.0, 1.0, 0);
        assert_eq!(clamp.attributes.floats["mapped"][0], 1.0);
        assert_eq!(clamp.attributes.floats["mapped"][1], 1.0);
        let repeat = attribute_remap(&geo, 0, "", "width", "mapped", 1.0, 2.0, 0.0, 1.0, 1);
        // Repeat wraps on the half-open range: t = 1 and t = 3 both wrap to 0.
        assert_eq!(repeat.attributes.floats["mapped"][0], 0.0);
        assert_eq!(repeat.attributes.floats["mapped"][1], 0.0);
        let extrapolate = attribute_remap(&geo, 0, "", "width", "mapped", 1.0, 2.0, 0.0, 1.0, 2);
        assert_eq!(extrapolate.attributes.floats["mapped"][0], 1.0);
        assert_eq!(extrapolate.attributes.floats["mapped"][1], 3.0);

        // String attributes can be renamed by regex without numeric mapping.
        let renamed = attribute_remap(&geo, 0, "", "^tag$", "label", 0.0, 1.0, 0.0, 1.0, 0);
        assert!(renamed.attributes.strings.contains_key("label"));
        assert_eq!(renamed.attributes.strings["label"][0], "p0");
        assert!(renamed.attributes.strings.contains_key("tag"));
    }
}
