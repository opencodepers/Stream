//! Spline network modelling and spline patch filling.
//!
//! A spline network is ordinary Stream geometry. Its points are the shared
//! control points (the lone vertices placed first); its topology sidecar holds
//! one `spline` primitive per pen curve, whose `points` are control point
//! indices in order. A closed curve repeats its first control point index at
//! the end of the ring. Loose control points are simply points no curve uses.
//!
//! Patches are the closed loops of 3, 4 or 5 spline sides. Filling a patch
//! samples its boundary curves and builds a smooth surface that follows them:
//! a bilinear Coons grid for 4 sides, a barycentric fairing grid for 3 sides
//! and concentric rings for 5 sides. Every filled cell is a logical polygon
//! (`Geometry::add_polygon`), so a frozen patch is a real n-gon surface.

use std::collections::{BTreeMap, BTreeSet};

use glam::Vec3;

use crate::geometry::{Geometry, Topology, TopologyPrim};

/// Topology primitive kind of a spline curve. `TopologyPrim::is_polyline` must
/// list this kind so a spline primitive counts as a curve primitive and not as
/// a polygon fan.
pub const SPLINE_KIND: &str = "spline";

/// Most control points one curve samples; past this a pasted network could
/// make one sample call walk for a long time.
const MAX_CURVE_CONTROLS: usize = 4096;
/// Samples per control span used when a curve is baked to a polyline.
const BAKE_SEGMENTS: usize = 8;

/// One closed loop of spline sides that bounds a patch.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// Number of boundary sides: 3, 4 or 5.
    pub sides: usize,
    /// Curve indices around the boundary, in side order. For a loop of open
    /// curves there is one curve per side; for a single closed curve the same
    /// curve index repeats once per span between consecutive control points.
    pub curves: Vec<usize>,
    /// Boundary control point indices around the loop (corners, in order, no
    /// repeated first point). For a loop of open curves it holds one corner
    /// per side; for a single closed curve it holds its control points.
    pub ring: Vec<u32>,
}

/// Parse control point text: `"x, y, z; x, y, z"`. Blank pieces are skipped.
pub fn parse_points(text: &str) -> Vec<Vec3> {
    crate::geometry::control_points(text)
}

/// Format control points as `"x, y, z; x, y, z"`.
pub fn format_points(points: &[Vec3]) -> String {
    points
        .iter()
        .map(|point| {
            format!(
                "{}, {}, {}",
                format_number(point.x),
                format_number(point.y),
                format_number(point.z)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_number(value: f32) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let rounded = (value as f64 * 10_000.0).round() / 10_000.0;
    if rounded == 0.0 {
        "0".to_string()
    } else {
        format!("{rounded}")
    }
}

/// Parse curve text: `"0, 1, 2; 2, 3, 0"`. Each `;` separated piece is one
/// curve of control point indices; invalid numbers are skipped.
pub fn parse_curves(text: &str) -> Vec<Vec<u32>> {
    let mut curves = Vec::new();
    for group in text.split([';', '\n']) {
        let mut curve: Vec<u32> = Vec::new();
        for token in group
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|token| !token.is_empty())
        {
            if let Ok(index) = token.parse::<u32>()
                && curve.len() < MAX_CURVE_CONTROLS
            {
                curve.push(index);
            }
        }
        if curve.len() >= 2 && curves.len() < MAX_CURVE_CONTROLS {
            curves.push(curve);
        }
    }
    curves
}

/// Format curves as `"0, 1, 2; 2, 3, 0"`.
pub fn format_curves(curves: &[Vec<u32>]) -> String {
    curves
        .iter()
        .map(|curve| {
            curve
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Cubic Catmull-Rom interpolation between `p1` and `p2`, with `p0` and `p3`
/// as the neighbouring controls; `t` runs from 0 (at `p1`) to 1 (at `p2`).
fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    (p1 * 2.0
        + (p2 - p0) * t
        + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
        + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
        * 0.5
}

fn push_unique(out: &mut Vec<Vec3>, point: Vec3) {
    let duplicate = out
        .last()
        .is_some_and(|last| last.distance_squared(point) <= 1e-12);
    if !duplicate {
        out.push(point);
    }
}

fn same_position(a: Vec3, b: Vec3) -> bool {
    a.distance_squared(b) <= 1e-12
}

/// Sample one Catmull-Rom span `p1` -> `p2` at `segments + 1` uniform steps,
/// including both end points.
fn span_samples(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, segments: usize) -> Vec<Vec3> {
    let segments = segments.max(1);
    (0..=segments)
        .map(|step| catmull_rom(p0, p1, p2, p3, step as f32 / segments as f32))
        .collect()
}

/// Every control point passed through, with exact duplicates for end points.
fn prepare_controls(control: &[Vec3], closed: bool) -> (Vec<Vec3>, bool) {
    let mut points: Vec<Vec3> = Vec::new();
    for &point in control.iter().take(MAX_CURVE_CONTROLS) {
        let point = if point.is_finite() { point } else { Vec3::ZERO };
        if !points
            .last()
            .is_some_and(|last| same_position(*last, point))
        {
            points.push(point);
        }
    }
    let mut closed = closed && points.len() >= 3;
    if points.len() >= 4 && same_position(points[0], points[points.len() - 1]) {
        points.pop();
        closed = true;
    } else if points.len() == 3 && same_position(points[0], points[2]) {
        // A two-point loop cannot enclose a curve; drop the repeated end.
        points.pop();
        closed = false;
    }
    (points, closed)
}

/// Sample a smooth cubic curve through every control point (it passes
/// through each one, so pen curves through placed vertices touch them).
/// `closed` (or a first point equal to the last) closes the loop smoothly.
/// `segments_per_span` is clamped to 1..=32. Consecutive duplicate samples
/// are removed.
pub fn sample_spline(control: &[Vec3], closed: bool, segments_per_span: usize) -> Vec<Vec3> {
    let segments = segments_per_span.clamp(1, 32);
    let (points, closed) = prepare_controls(control, closed);
    let count = points.len();
    if count == 0 {
        return Vec::new();
    }
    if count <= 2 {
        return points;
    }
    let spans = if closed { count } else { count - 1 };
    let mut out: Vec<Vec3> = Vec::with_capacity(spans * segments + 1);
    for span in 0..spans {
        let p1 = points[span];
        let p2 = points[(span + 1) % count];
        let p0 = if closed {
            points[(span + count - 1) % count]
        } else if span == 0 {
            points[0]
        } else {
            points[span - 1]
        };
        let p3 = if closed {
            points[(span + 2) % count]
        } else if span + 2 < count {
            points[span + 2]
        } else {
            points[count - 1]
        };
        for step in 0..segments {
            let t = step as f32 / segments as f32;
            push_unique(&mut out, catmull_rom(p0, p1, p2, p3, t));
        }
    }
    push_unique(&mut out, if closed { points[0] } else { points[count - 1] });
    out
}

/// Evaluate an open spline (same curve as `sample_spline(.., false, ..)`) at
/// the global parameter `u` in 0..=1.
fn eval_open_spline(points: &[Vec3], u: f32) -> Vec3 {
    let count = points.len();
    if count == 0 {
        return Vec3::ZERO;
    }
    if count == 1 {
        return points[0];
    }
    if count == 2 {
        return points[0].lerp(points[1], u.clamp(0.0, 1.0));
    }
    let spans = count - 1;
    let scaled = u.clamp(0.0, 1.0) * spans as f32;
    let span = (scaled.floor() as usize).min(spans - 1);
    let t = scaled - span as f32;
    let p1 = points[span];
    let p2 = points[span + 1];
    let p0 = if span == 0 {
        points[0]
    } else {
        points[span - 1]
    };
    let p3 = if span + 2 < count {
        points[span + 2]
    } else {
        points[count - 1]
    };
    catmull_rom(p0, p1, p2, p3, t)
}

/// Clean one curve ring: drop consecutive duplicate indices, detect a closed
/// ring (first index repeated at the end) and reject rings with fewer than two
/// distinct control points or any out-of-range index.
fn clean_controls(seq: &[u32], point_count: usize) -> Option<(Vec<u32>, bool)> {
    let mut clean: Vec<u32> = Vec::new();
    for &index in seq {
        if index as usize >= point_count {
            return None;
        }
        if clean.last() == Some(&index) {
            continue;
        }
        if clean.len() >= MAX_CURVE_CONTROLS {
            break;
        }
        clean.push(index);
    }
    if clean.len() >= 4 && clean.first() == clean.last() {
        clean.pop();
        if clean.len() >= 3 {
            return Some((clean, true));
        }
        return None;
    }
    if clean.len() < 2 || clean.first() == clean.last() {
        return None;
    }
    Some((clean, false))
}

fn spline_ring(controls: &[u32], closed: bool) -> Vec<u32> {
    let mut ring = controls.to_vec();
    if closed && !controls.is_empty() {
        ring.push(controls[0]);
    }
    ring
}

/// The spline curves of a network geometry as `(control point indices, closed)`.
/// Only valid `spline` topology primitives with at least two points are read;
/// a ring whose last index equals its first is closed and the repeat is dropped
/// from the returned control indices.
pub fn curve_controls(geo: &Geometry) -> Vec<(Vec<u32>, bool)> {
    let Some(topology) = geo.topology.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for prim in &topology.prims {
        if prim.kind != SPLINE_KIND || !prim.triangles.is_empty() {
            continue;
        }
        if let Some(entry) = clean_controls(&prim.points, geo.positions.len()) {
            out.push(entry);
        }
    }
    out
}

/// Build a spline network geometry: one point per control point and one
/// `spline` topology primitive per curve with at least two distinct valid
/// control point indices. Consecutive duplicate indices are dropped, and a
/// closed curve repeats its first index at the end of the primitive ring.
pub fn network(points: &[Vec3], curves: &[Vec<u32>]) -> Geometry {
    let mut geo = Geometry::with_capacity(points.len(), 0);
    for point in points {
        let point = if point.is_finite() {
            *point
        } else {
            Vec3::ZERO
        };
        geo.add_point(point, Vec3::Y, Vec3::ONE, 1.0);
    }
    let mut prims = Vec::new();
    for curve in curves {
        let Some((controls, closed)) = clean_controls(curve, geo.positions.len()) else {
            continue;
        };
        prims.push(TopologyPrim {
            kind: SPLINE_KIND.to_string(),
            points: spline_ring(&controls, closed),
            triangles: Vec::new(),
        });
    }
    geo.topology = Some(Topology { prims });
    geo
}

/// A spline-network version of a polygon primitive.
///
/// `shape` is one of `Circle`, `Triangle`, `Square`, `Pentagon`, `Grid`,
/// `Star` or `Line` (matched case-insensitively; anything else makes a
/// square). `size` is the radius or half extent and is clamped to 0.01..=100.
///
/// `Circle`, `Triangle`, `Square`, `Pentagon` and `Star` are single closed
/// curves (a 3, 4 or 5 control point closed curve is directly a filled patch
/// loop). `Grid` is a 3 x 3 control point lattice with twelve two-point
/// curves, so filling it makes four 4-sided patches. `Line` is a single open
/// two-point curve.
pub fn primitive(shape: &str, size: f32) -> Geometry {
    let size = if size.is_finite() {
        size.clamp(0.01, 100.0)
    } else {
        1.0
    };
    let on_ring = |turn: f32| Vec3::new(size * turn.cos(), 0.0, -size * turn.sin());
    let mut points = Vec::new();
    let mut curves: Vec<Vec<u32>> = Vec::new();
    let shape = shape.trim().to_ascii_lowercase();
    match shape.as_str() {
        "circle" => {
            let count = 8usize;
            for i in 0..count {
                let theta = std::f32::consts::TAU * i as f32 / count as f32;
                points.push(on_ring(theta));
            }
            curves.push(closed_ring(count));
        }
        "triangle" => {
            let count = 3usize;
            for i in 0..count {
                let theta = 210f32.to_radians() + std::f32::consts::TAU * i as f32 / count as f32;
                points.push(on_ring(theta));
            }
            curves.push(closed_ring(count));
        }
        "pentagon" => {
            let count = 5usize;
            for i in 0..count {
                let theta = 90f32.to_radians() + std::f32::consts::TAU * i as f32 / count as f32;
                points.push(on_ring(theta));
            }
            curves.push(closed_ring(count));
        }
        "star" => {
            // A five point star: five outer tips in pentagram order, so the
            // closed spline is one 5-sided patch loop.
            let count = 5usize;
            for i in 0..count {
                let theta = 90f32.to_radians() + i as f32 * 144f32.to_radians();
                points.push(on_ring(theta));
            }
            curves.push(closed_ring(count));
        }
        "grid" => {
            for row in 0..3 {
                for col in 0..3 {
                    let x = (col as f32 - 1.0) * size;
                    let z = (row as f32 - 1.0) * size;
                    points.push(Vec3::new(x, 0.0, z));
                }
            }
            for row in 0..3u32 {
                for col in 0..2u32 {
                    curves.push(vec![row * 3 + col, row * 3 + col + 1]);
                }
            }
            for col in 0..3u32 {
                for row in 0..2u32 {
                    curves.push(vec![row * 3 + col, (row + 1) * 3 + col]);
                }
            }
        }
        "line" => {
            points.push(Vec3::new(-size, 0.0, 0.0));
            points.push(Vec3::new(size, 0.0, 0.0));
            curves.push(vec![0, 1]);
        }
        _ => {
            // Square: half extent `size` on both axes, counter-clockwise seen
            // from +Y so filled patches face up.
            points.push(Vec3::new(-size, 0.0, -size));
            points.push(Vec3::new(-size, 0.0, size));
            points.push(Vec3::new(size, 0.0, size));
            points.push(Vec3::new(size, 0.0, -size));
            curves.push(closed_ring(4));
        }
    }
    network(&points, &curves)
}

fn closed_ring(count: usize) -> Vec<u32> {
    let mut ring: Vec<u32> = (0..count as u32).collect();
    ring.push(0);
    ring
}

/// Signed area vector of the corner ring (fan around the first corner), used
/// to reject collinear or collapsed loops.
fn ring_area(geo: &Geometry, ring: &[u32]) -> Option<Vec3> {
    let first = *geo.positions.get(*ring.first()? as usize)?;
    let mut area = Vec3::ZERO;
    for pair in ring.windows(2) {
        let a = *geo.positions.get(pair[0] as usize)?;
        let b = *geo.positions.get(pair[1] as usize)?;
        area += (a - first).cross(b - first);
    }
    Some(area)
}

fn degenerate_ring(geo: &Geometry, ring: &[u32]) -> bool {
    match ring_area(geo, ring) {
        Some(area) => area.length() <= 1e-12,
        None => true,
    }
}

#[allow(clippy::too_many_arguments)]
fn walk_cycles(
    start: u32,
    current: u32,
    adjacency: &BTreeMap<u32, Vec<(u32, usize)>>,
    ring: &mut Vec<u32>,
    curves: &mut Vec<usize>,
    visited: &mut BTreeSet<u32>,
    found: &mut Vec<(Vec<u32>, Vec<usize>)>,
) {
    let Some(neighbors) = adjacency.get(&current) else {
        return;
    };
    for &(next, curve) in neighbors {
        if next == start {
            if (3..=5).contains(&ring.len()) {
                let mut loop_curves = curves.clone();
                loop_curves.push(curve);
                found.push((ring.clone(), loop_curves));
            }
            continue;
        }
        if ring.len() >= 5 || visited.contains(&next) {
            continue;
        }
        visited.insert(next);
        ring.push(next);
        curves.push(curve);
        walk_cycles(start, next, adjacency, ring, curves, visited, found);
        curves.pop();
        ring.pop();
        visited.remove(&next);
    }
}

/// Rotate and orient a cycle so equal loops have one canonical `(ring, curves)`
/// form: the lexicographically smallest vertex order, with `curves[i]` joining
/// `ring[i]` to `ring[(i + 1) % n]`.
fn canonicalize(ring: &[u32], curves: &[usize]) -> (Vec<u32>, Vec<usize>) {
    let n = ring.len();
    let mut best: Option<(Vec<u32>, Vec<usize>)> = None;
    for direction in [1i32, -1i32] {
        for shift in 0..n {
            let mut r = Vec::with_capacity(n);
            let mut c = Vec::with_capacity(n);
            for step in 0..n {
                let pos = if direction == 1 {
                    (shift + step) % n
                } else {
                    (shift + n - (step % n)) % n
                };
                r.push(ring[pos]);
                let edge = if direction == 1 {
                    curves[(shift + step) % n]
                } else {
                    curves[(shift + n - (step % n) + n - 1) % n]
                };
                c.push(edge);
            }
            if best
                .as_ref()
                .is_none_or(|(best_ring, best_curves)| (&r, &c) < (best_ring, best_curves))
            {
                best = Some((r, c));
            }
        }
    }
    best.unwrap_or_default()
}

/// Turn a cycle around when its corner ring faces down, so flat networks in
/// the XZ plane fill to patches whose normals point up (+Y).
fn orient_up(geo: &Geometry, ring: Vec<u32>, curves: Vec<usize>) -> (Vec<u32>, Vec<usize>) {
    let n = ring.len();
    let Some(area) = ring_area(geo, &ring) else {
        return (ring, curves);
    };
    if n < 3 || area.y >= 0.0 {
        return (ring, curves);
    }
    let mut new_ring = Vec::with_capacity(n);
    new_ring.push(ring[0]);
    new_ring.extend(ring[1..].iter().rev().copied());
    let new_curves = curves.into_iter().rev().collect();
    (new_ring, new_curves)
}

/// Every closed loop of 3, 4 or 5 spline sides in the network.
///
/// A loop is either one closed curve with 3..=5 control points, or a simple
/// cycle of 3..=5 open curves that meet at their endpoint control points.
/// Each loop is reported once, with its curves in boundary order.
pub fn find_patches(geo: &Geometry) -> Vec<Patch> {
    let curves = curve_controls(geo);
    let mut patches: Vec<Patch> = Vec::new();
    let mut seen: BTreeSet<Vec<u32>> = BTreeSet::new();

    // Single closed curves with 3, 4 or 5 control points.
    for (index, (controls, closed)) in curves.iter().enumerate() {
        if *closed && (3..=5).contains(&controls.len()) && !degenerate_ring(geo, controls) {
            let repeated = vec![index; controls.len()];
            let (key, _) = canonicalize(controls, &repeated);
            if seen.insert(key) {
                patches.push(Patch {
                    sides: controls.len(),
                    curves: repeated,
                    ring: controls.clone(),
                });
            }
        }
    }

    // Simple cycles of open curves that meet end to end.
    let mut adjacency: BTreeMap<u32, Vec<(u32, usize)>> = BTreeMap::new();
    for (index, (controls, closed)) in curves.iter().enumerate() {
        if *closed || controls.len() < 2 {
            continue;
        }
        let start = controls[0];
        let end = controls[controls.len() - 1];
        if start == end {
            continue;
        }
        adjacency.entry(start).or_default().push((end, index));
        adjacency.entry(end).or_default().push((start, index));
    }
    let starts: Vec<u32> = adjacency.keys().copied().collect();
    for start in starts {
        let mut ring = vec![start];
        let mut used_curves = Vec::new();
        let mut visited = BTreeSet::new();
        visited.insert(start);
        let mut found = Vec::new();
        walk_cycles(
            start,
            start,
            &adjacency,
            &mut ring,
            &mut used_curves,
            &mut visited,
            &mut found,
        );
        for (loop_ring, loop_curves) in found {
            if degenerate_ring(geo, &loop_ring) {
                continue;
            }
            let (key_ring, key_curves) = canonicalize(&loop_ring, &loop_curves);
            if seen.insert(key_ring.clone()) {
                let (ring, curves) = orient_up(geo, key_ring, key_curves);
                patches.push(Patch {
                    sides: ring.len(),
                    curves,
                    ring,
                });
            }
        }
    }
    patches
}

fn point_at(geo: &Geometry, index: u32) -> Option<Vec3> {
    geo.positions.get(index as usize).copied()
}

/// Sample the boundary of one patch: `patch.sides` groups of
/// `divisions + 1` points each, in boundary order. The first point of one
/// side equals the last point of the previous side.
pub fn patch_boundary(geo: &Geometry, patch: &Patch, divisions: usize) -> Vec<Vec<Vec3>> {
    let n = divisions.clamp(1, 32);
    let sides = patch.sides;
    if sides == 0 || patch.ring.len() != sides || patch.curves.len() != sides {
        return Vec::new();
    }
    let curves = curve_controls(geo);
    let single = patch.curves.iter().all(|&c| c == patch.curves[0])
        && curves
            .get(patch.curves[0])
            .is_some_and(|(_, closed)| *closed);
    let mut out = Vec::with_capacity(sides);
    if single {
        let (controls, _) = &curves[patch.curves[0]];
        let positions: Vec<Vec3> = controls.iter().filter_map(|c| point_at(geo, *c)).collect();
        if positions.len() != controls.len() || controls.len() < 3 {
            return Vec::new();
        }
        let count = controls.len();
        for side in 0..sides {
            let from = patch.ring[side];
            let to = patch.ring[(side + 1) % sides];
            let Some(k) = controls.iter().position(|c| *c == from) else {
                return Vec::new();
            };
            if controls[(k + 1) % count] != to {
                return Vec::new();
            }
            let p0 = positions[(k + count - 1) % count];
            let p1 = positions[k];
            let p2 = positions[(k + 1) % count];
            let p3 = positions[(k + 2) % count];
            out.push(span_samples(p0, p1, p2, p3, n));
        }
        return out;
    }
    for side in 0..sides {
        let from = patch.ring[side];
        let to = patch.ring[(side + 1) % sides];
        let (Some(a), Some(b)) = (point_at(geo, from), point_at(geo, to)) else {
            return Vec::new();
        };
        let straight = || -> Vec<Vec3> {
            (0..=n)
                .map(|step| a.lerp(b, step as f32 / n as f32))
                .collect()
        };
        let Some((controls, closed)) = curves.get(patch.curves[side]) else {
            out.push(straight());
            continue;
        };
        if *closed {
            out.push(straight());
            continue;
        }
        let mut oriented: Vec<u32> = if controls.first() == Some(&from) {
            controls.clone()
        } else if controls.last() == Some(&from) {
            controls.iter().rev().copied().collect()
        } else {
            out.push(straight());
            continue;
        };
        if oriented.last() != Some(&to) {
            let Some(start) = oriented.iter().position(|c| *c == from) else {
                out.push(straight());
                continue;
            };
            let Some(end) = oriented.iter().position(|c| *c == to) else {
                out.push(straight());
                continue;
            };
            if start < end {
                oriented = oriented[start..=end].to_vec();
            } else {
                oriented = oriented[end..=start].iter().rev().copied().collect();
            }
        }
        let positions: Vec<Vec3> = oriented.iter().filter_map(|c| point_at(geo, *c)).collect();
        if positions.len() != oriented.len() || positions.len() < 2 {
            out.push(straight());
            continue;
        }
        let samples: Vec<Vec3> = (0..=n)
            .map(|step| {
                if positions.len() == 2 {
                    positions[0].lerp(positions[1], step as f32 / n as f32)
                } else {
                    eval_open_spline(&positions, step as f32 / n as f32)
                }
            })
            .collect();
        out.push(samples);
    }
    out
}

fn safe(point: Vec3) -> Vec3 {
    if point.is_finite() { point } else { Vec3::ZERO }
}

/// 4-sided patch: bilinear Coons grid of logical quads. Side 0 runs corner
/// 0 -> 1, side 1 corner 1 -> 2, side 2 corner 2 -> 3 and side 3 corner 3 -> 0.
fn fill_coons(out: &mut Geometry, sides: &[Vec<Vec3>], n: usize) {
    let (s0, s1, s2, s3) = (&sides[0], &sides[1], &sides[2], &sides[3]);
    let p00 = s0[0];
    let p10 = s0[n];
    let p01 = s2[n];
    let p11 = s2[0];
    let stride = n + 1;
    let mut grid = vec![Vec3::ZERO; stride * stride];
    for j in 0..=n {
        let v = j as f32 / n as f32;
        for i in 0..=n {
            let u = i as f32 / n as f32;
            let cu = s0[i].lerp(s2[n - i], v);
            let dv = s3[n - j].lerp(s1[j], u);
            let bilinear = p00 * ((1.0 - u) * (1.0 - v))
                + p10 * (u * (1.0 - v))
                + p01 * ((1.0 - u) * v)
                + p11 * (u * v);
            grid[j * stride + i] = safe(cu + dv - bilinear);
        }
    }
    let base = out.positions.len() as u32;
    for point in &grid {
        out.add_point(*point, Vec3::Y, Vec3::ONE, 1.0);
    }
    for j in 0..n {
        for i in 0..n {
            let a = base + (j * stride + i) as u32;
            let b = base + (j * stride + i + 1) as u32;
            let c = base + ((j + 1) * stride + i + 1) as u32;
            let d = base + ((j + 1) * stride + i) as u32;
            out.add_polygon(&[a, b, c, d]);
        }
    }
}

/// 3-sided patch: barycentric lattice with the three boundary sides fixed to
/// the curve samples and the interior faired by repeated neighbour averaging.
/// Cells are logical triangles.
fn fill_triangle(out: &mut Geometry, sides: &[Vec<Vec3>], n: usize) {
    let corner_a = sides[0][0];
    let corner_b = sides[1][0];
    let corner_c = sides[2][0];
    let stride = n + 1;
    let mut index = vec![u32::MAX; stride * stride];
    for j in 0..=n {
        for k in 0..=(n - j) {
            let point = if k == 0 {
                sides[0][j]
            } else if j == 0 {
                sides[2][n - k]
            } else if j + k == n {
                sides[1][k]
            } else {
                let i = n - j - k;
                (corner_a * i as f32 + corner_b * j as f32 + corner_c * k as f32) / n as f32
            };
            let slot = j * stride + k;
            index[slot] = out.add_point(safe(point), Vec3::Y, Vec3::ONE, 1.0);
        }
    }
    let iterations = (12 * n * n).clamp(120, 800);
    for _ in 0..iterations {
        for j in 1..n {
            for k in 1..(n - j) {
                let mut sum = Vec3::ZERO;
                let mut count = 0.0f32;
                for (dj, dk) in [(1i32, 0i32), (-1, 0), (0, 1), (0, -1), (1, -1), (-1, 1)] {
                    let nj = j as i32 + dj;
                    let nk = k as i32 + dk;
                    if nj < 0 || nk < 0 || (nj + nk) as usize > n {
                        continue;
                    }
                    let neighbor = index[nj as usize * stride + nk as usize];
                    sum += out.positions[neighbor as usize];
                    count += 1.0;
                }
                if count > 0.0 {
                    let slot = index[j * stride + k] as usize;
                    out.positions[slot] = safe(sum / count);
                }
            }
        }
    }
    for j in 0..n {
        for k in 0..(n - j) {
            let i = n - 1 - j - k;
            let up = index[j * stride + k];
            let right = index[(j + 1) * stride + k];
            let left = index[j * stride + k + 1];
            out.add_polygon(&[up, right, left]);
            if i >= 1 {
                let down = index[(j + 1) * stride + k + 1];
                out.add_polygon(&[right, down, left]);
            }
        }
    }
}

/// 5-sided patch (or any single loop): concentric rings from the boundary to
/// a centre point, faired by neighbour averaging. Cells are logical quads in
/// the outer bands and logical triangles around the centre.
fn fill_radial(out: &mut Geometry, sides: &[Vec<Vec3>], n: usize) {
    let side_count = sides.len();
    let boundary: Vec<Vec3> = (0..side_count)
        .flat_map(|side| sides[side][..n].iter().copied())
        .collect();
    let count = boundary.len();
    if count == 0 {
        return;
    }
    let center = boundary.iter().copied().sum::<Vec3>() / count as f32;
    let rings = (n / 2).max(1);
    let mut ring: Vec<Vec<u32>> = Vec::with_capacity(rings + 1);
    let outer: Vec<u32> = boundary
        .iter()
        .map(|point| out.add_point(safe(*point), Vec3::Y, Vec3::ONE, 1.0))
        .collect();
    ring.push(outer);
    for r in 1..=rings {
        let scale = (rings + 1 - r) as f32 / (rings + 1) as f32;
        let mut indices = Vec::with_capacity(count);
        for i in 0..count {
            let point = center + (boundary[i] - center) * scale;
            indices.push(out.add_point(safe(point), Vec3::Y, Vec3::ONE, 1.0));
        }
        ring.push(indices);
    }
    let center_index = out.add_point(safe(center), Vec3::Y, Vec3::ONE, 1.0);
    let iterations = (20 * n * n).clamp(120, 600);
    for _ in 0..iterations {
        for r in 1..=rings {
            for i in 0..count {
                let outward = ring[r - 1][i];
                let left = ring[r][(i + count - 1) % count];
                let right = ring[r][(i + 1) % count];
                let inward = if r < rings {
                    ring[r + 1][i]
                } else {
                    center_index
                };
                let average = (out.positions[outward as usize]
                    + out.positions[left as usize]
                    + out.positions[right as usize]
                    + out.positions[inward as usize])
                    * 0.25;
                let slot = ring[r][i] as usize;
                out.positions[slot] = safe(average);
            }
        }
        let average = ring[rings]
            .iter()
            .map(|index| out.positions[*index as usize])
            .sum::<Vec3>()
            / count as f32;
        out.positions[center_index as usize] = safe(average);
    }
    for r in 1..=rings {
        for i in 0..count {
            let next = (i + 1) % count;
            let a = ring[r - 1][i];
            let b = ring[r - 1][next];
            let c = ring[r][next];
            let d = ring[r][i];
            out.add_polygon(&[a, b, c, d]);
        }
    }
    for i in 0..count {
        let next = (i + 1) % count;
        let a = ring[rings][i];
        let b = ring[rings][next];
        out.add_polygon(&[a, b, center_index]);
    }
}

/// Filled patch surfaces for every 3, 4 or 5-sided patch, as logical polygons:
/// 4-sided patches are a Coons grid of logical quads, 3-sided patches a
/// barycentric fairing grid of logical triangles, and 5-sided patches
/// concentric rings of logical polygons. `divisions` (clamped 2..=16) is the
/// number of cells along each side. Smooth normals are computed and the detail
/// attribute `patch_count` counts the filled patches. Curves that are not
/// part of a patch are ignored here.
pub fn patch_fill(geo: &Geometry, divisions: usize) -> Geometry {
    let divisions = divisions.clamp(2, 16);
    let patches = find_patches(geo);
    let mut out = Geometry::new();
    let mut filled = 0u32;
    for patch in &patches {
        let sides = patch_boundary(geo, patch, divisions);
        let valid = sides.len() == patch.sides
            && sides.iter().all(|side| side.len() == divisions + 1)
            && (3..=5).contains(&sides.len());
        if !valid {
            continue;
        }
        match sides.len() {
            4 => fill_coons(&mut out, &sides, divisions),
            3 => fill_triangle(&mut out, &sides, divisions),
            5 => fill_radial(&mut out, &sides, divisions),
            _ => continue,
        }
        filled += 1;
    }
    out.compute_normals();
    out.detail_attributes
        .floats
        .insert("patch_count".to_string(), vec![filled as f32]);
    out
}

fn detail_float(geo: &Geometry, name: &str) -> Option<f32> {
    geo.detail_attributes
        .floats
        .get(name)
        .and_then(|column| column.first())
        .copied()
}

/// Pad one column so its first `point_offset` rows exist, then append
/// `extra` default rows.
fn pad_column<T: Clone>(column: &mut Vec<T>, point_offset: usize, extra: usize, default: T) {
    if column.len() < point_offset {
        column.resize(point_offset, default.clone());
    }
    column.extend(std::iter::repeat_n(default, extra));
}

fn extend_point_columns(
    attributes: &mut crate::attributes::Attributes,
    point_offset: usize,
    extra: usize,
) {
    for column in attributes.floats.values_mut() {
        pad_column(column, point_offset, extra, 0.0);
    }
    for column in attributes.ints.values_mut() {
        pad_column(column, point_offset, extra, 0);
    }
    for column in attributes.vectors.values_mut() {
        pad_column(column, point_offset, extra, Vec3::ZERO);
    }
    for column in attributes.arrays.values_mut() {
        pad_column(column, point_offset, extra, Vec::new());
    }
    for column in attributes.vector_arrays.values_mut() {
        pad_column(column, point_offset, extra, Vec::new());
    }
    for column in attributes.strings.values_mut() {
        pad_column(column, point_offset, extra, String::new());
    }
    for column in attributes.dicts.values_mut() {
        pad_column(column, point_offset, extra, BTreeMap::new());
    }
    for column in attributes.string_arrays.values_mut() {
        pad_column(column, point_offset, extra, Vec::new());
    }
}

/// Append the patch polygons of `fill` after the points already in `out`,
/// keeping `out`'s curve primitives first and the polygon primitives in the
/// same order as the triangle stream.
fn append_fill(out: &mut Geometry, fill: &Geometry) {
    let point_offset = out.positions.len() as u32;
    extend_point_columns(
        &mut out.attributes,
        point_offset as usize,
        fill.positions.len(),
    );
    out.positions.extend_from_slice(&fill.positions);
    for i in 0..fill.positions.len() {
        out.normals
            .push(fill.normals.get(i).copied().unwrap_or(Vec3::Y));
        out.colors
            .push(fill.colors.get(i).copied().unwrap_or(Vec3::ONE));
        out.pscale.push(fill.pscale.get(i).copied().unwrap_or(1.0));
    }
    out.indices
        .extend(fill.indices.iter().map(|index| index + point_offset));
    let fill_prims = fill
        .active_topology()
        .map(|topology| topology.prims.clone())
        .unwrap_or_else(|| {
            fill.indices
                .chunks_exact(3)
                .map(|tri| TopologyPrim {
                    kind: "polygon".to_string(),
                    points: vec![tri[0], tri[1], tri[2]],
                    triangles: Vec::new(),
                })
                .collect()
        });
    let own = out
        .topology
        .get_or_insert_with(|| Topology { prims: Vec::new() });
    for prim in fill_prims {
        own.prims.push(TopologyPrim {
            kind: prim.kind,
            points: prim
                .points
                .into_iter()
                .map(|index| index + point_offset)
                .collect(),
            triangles: prim
                .triangles
                .into_iter()
                .map(|tri| {
                    [
                        tri[0] + point_offset,
                        tri[1] + point_offset,
                        tri[2] + point_offset,
                    ]
                })
                .collect(),
        });
    }
}

/// Copy the source stream's control points, point attributes and point groups
/// into `out` without touching its topology.
fn copy_control_points(out: &mut Geometry, geo: &Geometry) {
    let count = geo.positions.len();
    out.positions = geo.positions.clone();
    out.normals = if geo.normals.len() == count {
        geo.normals.clone()
    } else {
        vec![Vec3::Y; count]
    };
    out.colors = if geo.colors.len() == count {
        geo.colors.clone()
    } else {
        vec![Vec3::ONE; count]
    };
    out.pscale = if geo.pscale.len() == count {
        geo.pscale.clone()
    } else {
        vec![1.0; count]
    };
    out.attributes = geo.attributes.clone();
    out.groups = geo.groups.clone();
    out.edge_groups = geo.edge_groups.clone();
    out.detail_attributes = geo.detail_attributes.clone();
}

/// Live preview result: the filled patch surfaces of `patch_fill` plus the
/// original spline curves (as `spline` arc primitives and their control
/// points), so moving a control point moves both the curves and the patches.
/// Points keep their order: first the source control points with their
/// attributes and groups, then the patch points.
pub fn preview(geo: &Geometry, divisions: usize) -> Geometry {
    let divisions = divisions.clamp(2, 16);
    let fill = patch_fill(geo, divisions);
    let mut out = Geometry::new();
    copy_control_points(&mut out, geo);
    let curves = curve_controls(geo);
    let prims: Vec<TopologyPrim> = curves
        .iter()
        .map(|(controls, closed)| TopologyPrim {
            kind: SPLINE_KIND.to_string(),
            points: spline_ring(controls, *closed),
            triangles: Vec::new(),
        })
        .collect();
    out.topology = Some(Topology { prims });
    append_fill(&mut out, &fill);
    out.detail_attributes.floats.insert(
        "patch_count".to_string(),
        vec![detail_float(&fill, "patch_count").unwrap_or(0.0)],
    );
    out.detail_attributes
        .floats
        .insert("preview".to_string(), vec![1.0]);
    out
}

/// Freeze the shape to polygons: patched surfaces as logical polygons, every
/// spline curve baked to a smooth `polyline` primitive (3, 4 or 5-sided patch
/// boundary curves included; curves that bound a patch are still emitted as
/// edges), and loose control points no curve uses kept as points. Returns the
/// detail attribute `frozen` = 1 and `patch_count`.
pub fn freeze(geo: &Geometry, divisions: usize) -> Geometry {
    let divisions = divisions.clamp(2, 16);
    let fill = patch_fill(geo, divisions);
    let mut out = Geometry::with_capacity(fill.point_count(), fill.tri_count());
    for i in 0..fill.point_count() {
        out.add_point(
            fill.positions[i],
            fill.normals.get(i).copied().unwrap_or(Vec3::Y),
            fill.colors.get(i).copied().unwrap_or(Vec3::ONE),
            fill.pscale.get(i).copied().unwrap_or(1.0),
        );
    }
    out.indices = fill.indices.clone();
    out.topology = Some(Topology {
        prims: fill
            .active_topology()
            .map(|topology| topology.prims.clone())
            .unwrap_or_default(),
    });

    let curves = curve_controls(geo);
    let mut used = vec![false; geo.positions.len()];
    for (controls, closed) in &curves {
        let mut positions = Vec::with_capacity(controls.len());
        let mut complete = true;
        for &index in controls {
            match point_at(geo, index) {
                Some(point) => positions.push(point),
                None => {
                    complete = false;
                    break;
                }
            }
        }
        if !complete || positions.len() < 2 {
            continue;
        }
        for &index in controls {
            if let Some(slot) = used.get_mut(index as usize) {
                *slot = true;
            }
        }
        let samples = sample_spline(&positions, *closed, BAKE_SEGMENTS);
        if samples.len() < 2 {
            continue;
        }
        let base = out.positions.len() as u32;
        for point in &samples {
            out.add_point(safe(*point), Vec3::Y, Vec3::ONE, 1.0);
        }
        let ring: Vec<u32> = (0..samples.len() as u32).map(|i| base + i).collect();
        if let Some(topology) = out.topology.as_mut() {
            topology.prims.push(TopologyPrim {
                kind: "polyline".to_string(),
                points: ring,
                triangles: Vec::new(),
            });
        }
    }

    let loose: Vec<u32> = (0..geo.positions.len() as u32)
        .filter(|index| !used.get(*index as usize).copied().unwrap_or(true))
        .collect();
    if !loose.is_empty() {
        let base = out.positions.len() as u32;
        for &index in &loose {
            let point = safe(geo.positions[index as usize]);
            let color = geo.colors.get(index as usize).copied().unwrap_or(Vec3::ONE);
            out.add_point(point, Vec3::Y, color, 1.0);
        }
        let ring: Vec<u32> = (0..loose.len() as u32).map(|i| base + i).collect();
        if let Some(topology) = out.topology.as_mut() {
            topology.prims.push(TopologyPrim {
                kind: "point".to_string(),
                points: ring,
                triangles: Vec::new(),
            });
        }
    }

    out.detail_attributes = geo.detail_attributes.clone();
    out.detail_attributes
        .floats
        .insert("frozen".to_string(), vec![1.0]);
    out.detail_attributes.floats.insert(
        "patch_count".to_string(),
        vec![detail_float(&fill, "patch_count").unwrap_or(0.0)],
    );
    out
}

/// Sampled smooth points of every spline curve in a network (control point
/// indices resolved to positions), `segments_per_span` samples per span. Used
/// to draw spline curves in the viewport and the still renderer.
pub fn curve_samples(geo: &Geometry, segments_per_span: usize) -> Vec<Vec<Vec3>> {
    curve_controls(geo)
        .into_iter()
        .filter_map(|(controls, closed)| {
            let positions: Vec<Vec3> = controls
                .iter()
                .filter_map(|index| point_at(geo, *index))
                .collect();
            if positions.len() != controls.len() || positions.len() < 2 {
                return None;
            }
            Some(sample_spline(&positions, closed, segments_per_span))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Geometry::active_topology`, but counting `spline` primitives as curve
    /// primitives even before `TopologyPrim::is_polyline` lists `"spline"`.
    /// Once `is_polyline` lists it this is identical to
    /// `geo.active_topology().is_some()`.
    fn topology_active(geo: &Geometry) -> bool {
        let Some(topology) = geo.topology.as_ref() else {
            return false;
        };
        let probe = TopologyPrim {
            kind: SPLINE_KIND.to_string(),
            points: vec![0, 1, 2],
            triangles: Vec::new(),
        };
        if probe.is_polyline() {
            return geo.active_topology().is_some();
        }
        let triangles: usize = topology
            .prims
            .iter()
            .map(|prim| {
                if prim.kind == SPLINE_KIND {
                    0
                } else {
                    prim.triangle_count()
                }
            })
            .sum();
        triangles == geo.tri_count()
    }

    fn polygon_sides(geo: &Geometry) -> Vec<usize> {
        geo.logical_polygons().iter().map(Vec::len).collect()
    }

    fn prims_of_kind<'a>(geo: &'a Geometry, kind: &'a str) -> Vec<&'a TopologyPrim> {
        geo.topology
            .as_ref()
            .map(|topology| {
                topology
                    .prims
                    .iter()
                    .filter(|prim| prim.kind == kind)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn has_point(points: &[Vec3], target: Vec3, tolerance: f32) -> bool {
        points
            .iter()
            .any(|point| point.distance(target) <= tolerance)
    }

    #[test]
    fn point_and_curve_text_round_trip() {
        let points = vec![
            Vec3::new(-1.0, 0.0, 0.5),
            Vec3::new(0.25, 1.5, -2.0),
            Vec3::new(3.0, 0.0, 0.0),
        ];
        let text = format_points(&points);
        assert_eq!(text, "-1, 0, 0.5; 0.25, 1.5, -2; 3, 0, 0");
        let parsed = parse_points(&text);
        assert_eq!(parsed.len(), points.len());
        for (a, b) in parsed.iter().zip(&points) {
            assert!(a.distance(*b) < 1e-4, "{a} vs {b}");
        }
        // Malformed tokens and blank pieces are skipped.
        let parsed = parse_points("bad; 1, 2, 3; ; 4 5 6 x");
        assert_eq!(
            parsed,
            vec![Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)]
        );

        let curves = vec![vec![0, 1, 2], vec![2, 3, 0]];
        let text = format_curves(&curves);
        assert_eq!(text, "0, 1, 2; 2, 3, 0");
        assert_eq!(parse_curves(&text), curves);
        assert_eq!(
            parse_curves("0,1; x, 2, 3; ; 4"),
            vec![vec![0, 1], vec![2, 3]]
        );
    }

    #[test]
    fn sampled_spline_passes_through_every_control_point() {
        let open = vec![
            Vec3::new(-2.0, 0.0, 0.0),
            Vec3::new(-1.0, 1.5, 0.0),
            Vec3::new(0.5, -0.5, 0.5),
            Vec3::new(2.0, 0.5, 0.0),
        ];
        let samples = sample_spline(&open, false, 6);
        assert!(samples.len() > open.len());
        for control in &open {
            assert!(has_point(&samples, *control, 1e-4), "missing {control}");
        }
        assert!(samples[0].distance(open[0]) < 1e-5);
        assert!(samples[samples.len() - 1].distance(open[3]) < 1e-5);
        // Consecutive samples are distinct.
        for pair in samples.windows(2) {
            assert!(pair[0].distance(pair[1]) > 1e-6);
        }

        let closed = vec![
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(-1.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, -1.0),
        ];
        let samples = sample_spline(&closed, true, 5);
        for control in &closed {
            assert!(has_point(&samples, *control, 1e-4));
        }
        // Closed: the last sample lands on the first control point.
        assert!(samples[0].distance(samples[samples.len() - 1]) < 1e-5);
        // Repeating the first control at the end closes the curve too.
        let mut repeated = closed.clone();
        repeated.push(closed[0]);
        let via_repeat = sample_spline(&repeated, false, 5);
        assert_eq!(via_repeat.len(), samples.len());
        assert!(via_repeat[0].distance(via_repeat[via_repeat.len() - 1]) < 1e-5);

        // Degenerate inputs stay safe.
        assert!(sample_spline(&[], false, 4).is_empty());
        assert_eq!(sample_spline(&[Vec3::X], false, 4), vec![Vec3::X]);
        assert_eq!(
            sample_spline(&[Vec3::ZERO, Vec3::X], false, 4),
            vec![Vec3::ZERO, Vec3::X]
        );
        let duplicated = vec![Vec3::ZERO, Vec3::ZERO, Vec3::X, Vec3::X, Vec3::Z];
        assert!(has_point(
            &sample_spline(&duplicated, false, 3),
            Vec3::Z,
            1e-5
        ));
    }

    #[test]
    fn network_builds_spline_primitives_and_ignores_bad_curves() {
        let points = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];
        let curves = vec![
            vec![0, 1, 1, 2, 3, 0], // closed square, duplicate dropped
            vec![1, 4],             // open tail
            vec![0, 99],            // out of range: dropped
            vec![2, 2],             // one distinct point: dropped
        ];
        let geo = network(&points, &curves);
        assert_eq!(geo.point_count(), 5);
        assert!(geo.indices.is_empty());
        assert!(topology_active(&geo));
        let topology = geo.topology.as_ref().expect("topology");
        assert_eq!(topology.prims.len(), 2);
        assert_eq!(topology.prims[0].kind, SPLINE_KIND);
        assert_eq!(topology.prims[0].points, vec![0, 1, 2, 3, 0]);
        assert!(topology.prims[0].triangles.is_empty());
        assert_eq!(topology.prims[1].points, vec![1, 4]);
        // Reading them back gives closed curves without the repeated index.
        let read = curve_controls(&geo);
        assert_eq!(read[0], (vec![0, 1, 2, 3], true));
        assert_eq!(read[1], (vec![1, 4], false));
        assert!(geo.logical_polygons().is_empty());
    }

    #[test]
    fn primitives_find_their_patch_loops() {
        let triangle = primitive("Triangle", 1.0);
        let patches = find_patches(&triangle);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].sides, 3);
        assert_eq!(patches[0].ring.len(), 3);

        let square = primitive("Square", 1.0);
        let patches = find_patches(&square);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].sides, 4);
        assert_eq!(patches[0].ring.len(), 4);
        // Square corners at -+1 on both axes, counter-clockwise from +Y.
        let positions: Vec<Vec3> = patches[0]
            .ring
            .iter()
            .map(|index| square.positions[*index as usize])
            .collect();
        assert_eq!(positions[0], Vec3::new(-1.0, 0.0, -1.0));
        assert_eq!(positions[1], Vec3::new(-1.0, 0.0, 1.0));
        assert_eq!(positions[2], Vec3::new(1.0, 0.0, 1.0));
        assert_eq!(positions[3], Vec3::new(1.0, 0.0, -1.0));

        let pentagon = primitive("Pentagon", 1.0);
        let patches = find_patches(&pentagon);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].sides, 5);

        let star = primitive("star", 1.0);
        let patches = find_patches(&star);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].sides, 5);

        let grid = primitive("Grid", 2.0);
        let patches = find_patches(&grid);
        assert_eq!(patches.len(), 4);
        assert!(patches.iter().all(|patch| patch.sides == 4));
        assert!(patches.iter().all(|patch| patch.ring.len() == 4));
        let mut cells: Vec<Vec<(f32, f32)>> = patches
            .iter()
            .map(|patch| {
                patch
                    .ring
                    .iter()
                    .map(|index| {
                        let p = grid.positions[*index as usize];
                        (p.x, p.z)
                    })
                    .collect()
            })
            .collect();
        cells.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(cells.len(), 4);

        // Circle has 8 control points: a curve, not a 3..5 sided patch loop.
        assert!(find_patches(&primitive("Circle", 1.0)).is_empty());
        // Line is open.
        let line = primitive("Line", 1.0);
        assert!(find_patches(&line).is_empty());
        assert_eq!(line.point_count(), 2);
        // Unknown shapes fall back to a square.
        assert_eq!(find_patches(&primitive("blob", 1.0))[0].sides, 4);
        // Size is clamped to a usable range.
        let tiny = primitive("Square", -5.0);
        assert!(tiny.bounds().max.x <= 0.011 && tiny.bounds().max.x >= 0.009);
        let huge = primitive("Square", 1e9);
        assert!(huge.bounds().max.x <= 100.01);
    }

    #[test]
    fn find_patches_handles_open_shared_and_degenerate_curves() {
        // Two squares sharing one vertical curve (a 2 x 3 point lattice).
        let points = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(2.0, 0.0, 1.0),
        ];
        let curves = vec![
            vec![0, 1],
            vec![1, 2],
            vec![3, 4],
            vec![4, 5],
            vec![0, 3],
            vec![1, 4], // shared
            vec![2, 5],
        ];
        let geo = network(&points, &curves);
        let patches = find_patches(&geo);
        assert_eq!(patches.len(), 2);
        let shared_curve = 5usize;
        assert_eq!(
            patches
                .iter()
                .filter(|patch| patch.curves.contains(&shared_curve))
                .count(),
            2
        );
        for patch in &patches {
            assert_eq!(patch.sides, 4);
            // Curves stay aligned with the ring: curve i joins ring i -> ring i+1.
            for side in 0..4 {
                let read = curve_controls(&geo);
                let (controls, _) = &read[patch.curves[side]];
                let from = patch.ring[side];
                let to = patch.ring[(side + 1) % 4];
                assert!(
                    (controls[0] == from && controls[controls.len() - 1] == to)
                        || (controls[0] == to && controls[controls.len() - 1] == from)
                );
            }
        }
        // Open chains do not close a patch.
        let geo = network(&points[..3], &[vec![0, 1], vec![1, 2]]);
        assert!(find_patches(&geo).is_empty());
        // A six curve loop is more than 5 sides and is ignored.
        let hexagon: Vec<Vec3> = (0..6)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 6.0;
                Vec3::new(a.cos(), 0.0, a.sin())
            })
            .collect();
        let curves: Vec<Vec<u32>> = (0..6u32).map(|i| vec![i, (i + 1) % 6]).collect();
        assert!(find_patches(&network(&hexagon, &curves)).is_empty());
        // Collinear corner ring has no area: degenerate, ignored.
        let flat = network(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            &[vec![0, 1, 2, 0]],
        );
        assert!(find_patches(&flat).is_empty());
        // Empty geometry and bad rings never panic.
        assert!(find_patches(&Geometry::new()).is_empty());
        let corners = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        ];
        let mut broken = network(&corners, &[vec![0, 1], vec![1, 2], vec![2, 0]]);
        broken.topology.as_mut().unwrap().prims.push(TopologyPrim {
            kind: SPLINE_KIND.to_string(),
            points: vec![0, 7, 8, 0],
            triangles: Vec::new(),
        });
        assert_eq!(find_patches(&broken).len(), 1);
    }

    #[test]
    fn coons_patch_grid_follows_the_boundary_curves() {
        let square = primitive("Square", 1.0);
        let fill = patch_fill(&square, 4);
        assert!(topology_active(&square));
        assert_eq!(fill.positions.len(), 25);
        let polygons = fill.logical_polygons();
        assert_eq!(polygons.len(), 16);
        assert!(polygons.iter().all(|polygon| polygon.len() == 4));
        assert_eq!(
            fill.active_topology().expect("active topology").prims.len(),
            16
        );
        assert_eq!(fill.indices.len(), 16 * 6);
        assert_eq!(detail_float(&fill, "patch_count"), Some(1.0));
        // Smooth normals point up for a counter-clockwise loop seen from +Y.
        assert!(fill.normals.iter().all(|normal| normal.y > 0.9));
        // Every corner of the square is a grid vertex.
        for corner in [
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(-1.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, -1.0),
        ] {
            assert!(has_point(&fill.positions, corner, 1e-5));
        }
        // The grid boundary equals the sampled patch boundary exactly: the
        // patch follows the curves.
        let patches = find_patches(&square);
        let boundary = patch_boundary(&square, &patches[0], 4);
        assert_eq!(boundary.len(), 4);
        for side in &boundary {
            assert_eq!(side.len(), 5);
        }
        for side in 0..4 {
            for step in 0..=4 {
                assert!(
                    has_point(&fill.positions, boundary[side][step], 1e-4),
                    "boundary sample {step} of side {side} is not a grid vertex"
                );
            }
            // Sides meet at shared corners.
            assert!(boundary[side][4].distance(boundary[(side + 1) % 4][0]) < 1e-5);
        }
        // The boundary lies on the closed spline through the square corners.
        let curve = sample_spline(&square.positions, true, 4);
        for side in 0..4 {
            let basis = [square.positions[side], square.positions[(side + 1) % 4]];
            for step in 0..=4 {
                let point = boundary[side][step];
                if step == 0 || step == 4 {
                    assert!(point.distance(basis[1]).min(point.distance(basis[0])) < 1e-4);
                }
                assert!(
                    curve.iter().any(|sample| sample.distance(point) < 1e-3),
                    "boundary sample is not on the closed spline"
                );
            }
        }
        // Smaller divisions: 3 x 3 grid, 9 quads.
        let coarse = patch_fill(&square, 2);
        assert_eq!(coarse.positions.len(), 9);
        assert_eq!(coarse.logical_polygons().len(), 4);
        // divisions is clamped: 1 behaves like 2, 99 like 16.
        assert_eq!(patch_fill(&square, 1).logical_polygons().len(), 4);
        assert_eq!(patch_fill(&square, 999).positions.len(), 17 * 17);
    }

    #[test]
    fn coons_patch_interior_follows_a_bulging_side_curve() {
        // A square loop whose top side (ring 1 -> ring 2) bulges out to z = 2.4
        // through one extra control point.
        let points = vec![
            Vec3::new(-1.0, 0.0, -1.0),
            Vec3::new(-1.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, -1.0),
            Vec3::new(0.0, 0.0, 2.4), // bulge control on the top side
        ];
        let curves = vec![vec![0, 1], vec![1, 4, 2], vec![2, 3], vec![3, 0]];
        let geo = network(&points, &curves);
        let patches = find_patches(&geo);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].sides, 4);
        let divisions = 4;
        let boundary = patch_boundary(&geo, &patches[0], divisions);
        assert_eq!(boundary[1].len(), divisions + 1);
        // The interior samples of the bulging side lie on the open spline and
        // reach well past z = 1.
        let spline = sample_spline(&[points[1], points[4], points[2]], false, divisions);
        assert!(boundary[1].iter().any(|point| point.z > 2.0));
        for point in &boundary[1] {
            assert!(
                spline.iter().any(|sample| sample.distance(*point) < 1e-4),
                "bulge side sample {point} is not on the sampled curve"
            );
        }
        // Coons corners stay exact.
        assert!(boundary[1][0].distance(points[1]) < 1e-5);
        assert!(boundary[1][divisions].distance(points[2]) < 1e-5);
        assert!(boundary[3][divisions].distance(points[0]) < 1e-5);

        let fill = patch_fill(&geo, divisions);
        assert_eq!(fill.logical_polygons().len(), divisions * divisions);
        // Every fill point lies inside the patch bounds and the patch reaches
        // out along the bulge.
        let bounds = fill.bounds();
        assert!(bounds.max.z > 2.0, "patch does not follow the bulge");
        assert!(bounds.min.z >= -1.0001);
        assert!(bounds.min.x >= -1.0001 && bounds.max.x <= 1.0001);
        // Boundary vertices of the fill equal the sampled boundary.
        for side in &boundary {
            for point in side {
                assert!(has_point(&fill.positions, *point, 1e-4));
            }
        }
    }

    #[test]
    fn three_sided_patch_fills_with_logical_triangles() {
        let triangle = primitive("Triangle", 1.0);
        let patches = find_patches(&triangle);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].sides, 3);
        let fill = patch_fill(&triangle, 4);
        assert!(topology_active(&fill));
        let polygons = fill.logical_polygons();
        assert_eq!(polygons.len(), 16);
        assert!(polygons.iter().all(|polygon| polygon.len() == 3));
        assert_eq!(
            fill.active_topology().expect("active topology").prims.len(),
            16
        );
        assert_eq!(fill.positions.len(), 15);
        assert_eq!(fill.indices.len(), 16 * 3);
        assert_eq!(detail_float(&fill, "patch_count"), Some(1.0));
        assert!(fill.normals.iter().all(|normal| normal.y > 0.9));
        let corners: Vec<Vec3> = patches[0]
            .ring
            .iter()
            .map(|index| triangle.positions[*index as usize])
            .collect();
        for corner in &corners {
            assert!(has_point(&fill.positions, *corner, 1e-5));
        }
        // Boundary grid vertices are the patch boundary samples. The closed
        // spline through three corners is a rounded loop, so the boundary
        // bulges past the straight triangle chords; the faired fill is a
        // membrane, so every fill point stays in the boundary's bounding box.
        let boundary = patch_boundary(&triangle, &patches[0], 4);
        let (mut min_x, mut max_x, mut min_z, mut max_z) = (
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
        );
        for side in &boundary {
            for point in side {
                assert!(has_point(&fill.positions, *point, 1e-4));
                min_x = min_x.min(point.x);
                max_x = max_x.max(point.x);
                min_z = min_z.min(point.z);
                max_z = max_z.max(point.z);
            }
        }
        for point in &fill.positions {
            assert!(
                point.x >= min_x - 1e-4 && point.x <= max_x + 1e-4,
                "{point}"
            );
            assert!(
                point.z >= min_z - 1e-4 && point.z <= max_z + 1e-4,
                "{point}"
            );
        }
        // Coarse: 2 divisions -> 4 triangles, 6 points.
        let coarse = patch_fill(&triangle, 2);
        assert_eq!(coarse.logical_polygons().len(), 4);
        assert_eq!(coarse.positions.len(), 6);
        // Clamping works like the quad patch.
        assert_eq!(patch_fill(&triangle, 1).logical_polygons().len(), 4);
        assert_eq!(patch_fill(&triangle, 99).logical_polygons().len(), 16 * 16);
    }

    #[test]
    fn three_sided_patch_fairs_a_non_planar_boundary() {
        // Three open curves between three placed points, with apex heights so
        // the patch cannot be flat.
        let points = vec![
            Vec3::new(-1.0, 0.0, -0.6),
            Vec3::new(1.0, 0.0, -0.6),
            Vec3::new(0.0, 1.2, 0.8),
        ];
        let geo = network(&points, &[vec![0, 1], vec![1, 2], vec![2, 0]]);
        let patches = find_patches(&geo);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].sides, 3);
        let fill = patch_fill(&geo, 4);
        assert_eq!(fill.logical_polygons().len(), 16);
        assert_eq!(fill.positions.len(), 15);
        // The boundary is followed exactly: all three control points appear.
        for point in &points {
            assert!(has_point(&fill.positions, *point, 1e-5));
        }
        // Interior points are a blend: not the flat corner plane (which has
        // y = 0 along the base). The centroid of the three corners is
        // (0, 0.4, -0.133); an interior sample close to the centroid rises
        // towards the apex in y but stays below the apex.
        let interior: Vec<&Vec3> = fill
            .positions
            .iter()
            .filter(|p| !points.iter().any(|corner| corner.distance(**p) < 1e-5))
            .filter(|p| {
                // not on an edge between two corners
                let on_edge = |a: Vec3, b: Vec3| {
                    let ab = b - a;
                    let t = (**p - a).dot(ab) / ab.length_squared();
                    (0.001..0.999).contains(&t) && (a + ab * t).distance(**p) < 1e-4
                };
                !on_edge(points[0], points[1])
                    && !on_edge(points[1], points[2])
                    && !on_edge(points[2], points[0])
            })
            .collect();
        assert!(!interior.is_empty());
        assert!(interior.iter().all(|p| p.y >= -1e-4 && p.y < 1.2));
        // All points are finite and inside the corner bounds in X/Z.
        for point in &fill.positions {
            assert!(point.is_finite());
            assert!(point.x >= -1.0001 && point.x <= 1.0001);
        }
    }

    #[test]
    fn five_sided_patch_fills_with_rings_of_logical_polygons() {
        let pentagon = primitive("Pentagon", 1.0);
        let patches = find_patches(&pentagon);
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].sides, 5);
        let fill = patch_fill(&pentagon, 4);
        assert!(topology_active(&fill));
        let polygons = fill.logical_polygons();
        // divisions = 4: 10 boundary samples per... 5 sides x 4 = 20 boundary
        // points; two interior rings and a centre -> 40 quads + 20 triangles.
        assert_eq!(polygons.len(), 60);
        let quads = polygons.iter().filter(|polygon| polygon.len() == 4).count();
        let tris = polygons.iter().filter(|polygon| polygon.len() == 3).count();
        assert_eq!((quads, tris), (40, 20));
        assert_eq!(fill.positions.len(), 61);
        assert_eq!(fill.indices.len(), 40 * 6 + 20 * 3);
        assert_eq!(detail_float(&fill, "patch_count"), Some(1.0));
        assert!(fill.normals.iter().all(|normal| normal.y > 0.9));
        // The centre point (last vertex) sits at the middle and the fill
        // radius stays inside the unit pentagon.
        let center = fill.positions[fill.positions.len() - 1];
        assert!(center.length() < 1e-3, "centre {center}");
        assert!(fill.positions.iter().all(|p| p.x.hypot(p.z) <= 1.0 + 1e-3));
        let boundary = patch_boundary(&pentagon, &patches[0], 4);
        for side in &boundary {
            assert_eq!(side.len(), 5);
            for point in side {
                assert!(has_point(&fill.positions, *point, 1e-4));
            }
        }
        for corner in &pentagon.positions {
            assert!(has_point(&fill.positions, *corner, 1e-5));
        }
        // Coarse: divisions 2 -> 10 boundary points, one interior ring and a
        // centre: 10 quads + 10 triangles.
        let coarse = patch_fill(&pentagon, 2);
        let polygons = coarse.logical_polygons();
        assert_eq!(polygons.len(), 20);
        assert_eq!(polygons.iter().filter(|p| p.len() == 4).count(), 10);
        assert_eq!(polygons.iter().filter(|p| p.len() == 3).count(), 10);
        assert_eq!(coarse.positions.len(), 21);
        // Clamping.
        assert_eq!(patch_fill(&pentagon, 1).logical_polygons().len(), 20);
        assert_eq!(
            patch_fill(&pentagon, 99).logical_polygons().len(),
            5 * 16 * 9
        );
    }

    fn grid_with_tail() -> Geometry {
        let grid = primitive("Grid", 1.0);
        let mut points = grid.positions.clone();
        let mut curves: Vec<Vec<u32>> = curve_controls(&grid)
            .into_iter()
            .map(|(controls, _)| controls)
            .collect();
        // A loose point nobody uses and an open 3-control tail curve.
        points.push(Vec3::new(4.0, 0.0, 4.0)); // index 9: loose
        points.push(Vec3::new(2.5, 1.0, -0.5)); // index 10
        points.push(Vec3::new(3.0, 0.0, 1.0)); // index 11
        curves.push(vec![8, 10, 11]); // from grid corner 8 (1, 0, 1)
        network(&points, &curves)
    }

    #[test]
    fn freeze_bakes_patches_to_polygons_and_splines_to_polylines() {
        let geo = grid_with_tail();
        let frozen = freeze(&geo, 4);
        // Frozen output is real logical polygons: 4 patches x 16 quads.
        assert!(frozen.active_topology().is_some());
        let polygons = frozen.logical_polygons();
        assert_eq!(polygons.len(), 64);
        assert!(polygons.iter().all(|polygon| polygon.len() == 4));
        assert_eq!(frozen.indices.len(), 64 * 6);
        // Splines became polyline edges; no spline primitives remain.
        assert!(prims_of_kind(&frozen, SPLINE_KIND).is_empty());
        // 12 grid curves + 1 tail curve.
        let polylines = prims_of_kind(&frozen, "polyline");
        assert_eq!(polylines.len(), 13);
        for polyline in &polylines {
            assert!(polyline.points.len() >= 2);
            for pair in polyline.points.windows(2) {
                let a = frozen.positions[pair[0] as usize];
                let b = frozen.positions[pair[1] as usize];
                assert!(a.distance(b) > 1e-6);
                assert!(a.is_finite() && b.is_finite());
            }
            // Polylines have no triangles.
            assert!(polyline.render_triangles().is_empty());
        }
        // The open 3-control tail is baked with 8 samples per control span:
        // 16 segments -> 17 points; it starts and ends at its end controls.
        let tail = polylines
            .iter()
            .find(|polyline| polyline.points.len() == 17)
            .expect("tail polyline");
        let start = frozen.positions[tail.points[0] as usize];
        let end = frozen.positions[tail.points[tail.points.len() - 1] as usize];
        assert!(start.distance(Vec3::new(1.0, 0.0, 1.0)) < 1e-5);
        assert!(end.distance(Vec3::new(3.0, 0.0, 1.0)) < 1e-5);
        // The loose point is kept as a point primitive.
        let loose = prims_of_kind(&frozen, "point");
        assert_eq!(loose.len(), 1);
        assert_eq!(loose[0].points.len(), 1);
        let loose_position = frozen.positions[loose[0].points[0] as usize];
        assert!(loose_position.distance(Vec3::new(4.0, 0.0, 4.0)) < 1e-5);
        // Detail attributes.
        assert_eq!(detail_float(&frozen, "frozen"), Some(1.0));
        assert_eq!(detail_float(&frozen, "patch_count"), Some(4.0));
        // Point columns stay parallel.
        assert_eq!(frozen.normals.len(), frozen.point_count());
        assert_eq!(frozen.colors.len(), frozen.point_count());
        assert_eq!(frozen.pscale.len(), frozen.point_count());
        // The filled quads have up normals; polyline/point normals are Y.
        assert!(frozen.normals[..100].iter().all(|normal| normal.y > 0.9));
    }

    #[test]
    fn freeze_bakes_a_closed_curve_to_a_closed_polyline() {
        let square = primitive("Square", 1.0);
        let frozen = freeze(&square, 4);
        assert!(frozen.active_topology().is_some());
        let polygons = frozen.logical_polygons();
        assert_eq!(polygons.len(), 16);
        assert!(polygons.iter().all(|polygon| polygon.len() == 4));
        let polylines = prims_of_kind(&frozen, "polyline");
        assert_eq!(polylines.len(), 1);
        // Closed 4-control curve: 4 spans x 8 segments = 32 segments -> 33
        // points, the last landing back on the first.
        assert_eq!(polylines[0].points.len(), 33);
        let first = frozen.positions[polylines[0].points[0] as usize];
        let last = frozen.positions[polylines[0].points[32] as usize];
        assert!(first.distance(last) < 1e-5);
        // No loose points: every control point is used by the curve.
        assert!(prims_of_kind(&frozen, "point").is_empty());
        assert_eq!(frozen.topology.as_ref().unwrap().prims.len(), 17);
        // Single patch surface, divisions 2: 4 quads.
        let coarse = freeze(&square, 2);
        assert_eq!(coarse.logical_polygons().len(), 4);
        assert_eq!(prims_of_kind(&coarse, "polyline").len(), 1);
    }

    #[test]
    fn preview_keeps_editable_spline_curves_and_control_points() {
        let geo = grid_with_tail();
        let live = preview(&geo, 4);
        assert!(topology_active(&live));
        // Control points first, unchanged, then the 4 x 25 patch points.
        assert_eq!(live.point_count(), 12 + 100);
        for (index, point) in geo.positions.iter().enumerate() {
            assert!(live.positions[index].distance(*point) < 1e-6);
        }
        let splines = prims_of_kind(&live, SPLINE_KIND);
        assert_eq!(splines.len(), 13);
        // The spline prims still describe the same editable curves.
        let read = curve_controls(&live);
        assert_eq!(read.len(), 13);
        assert_eq!(read[12], (vec![8, 10, 11], false));
        assert_eq!(detail_float(&live, "preview"), Some(1.0));
        assert_eq!(detail_float(&live, "patch_count"), Some(4.0));
        // The patch prims are logical quads. (Once `TopologyPrim::is_polyline`
        // lists "spline", `live.logical_polygons()` reports these same 64
        // quads; until then it falls back to the 128 render triangles.)
        let patch_prims = prims_of_kind(&live, "polygon");
        assert_eq!(patch_prims.len(), 64);
        assert!(patch_prims.iter().all(|prim| prim.points.len() == 4));
        // Polygon indices point past the control points.
        assert!(
            patch_prims
                .iter()
                .all(|prim| prim.points.iter().all(|index| *index >= 12))
        );
        assert_eq!(live.indices.len(), 64 * 6);
        // Point groups and attributes of the control points survive.
        let mut coloured = geo.clone();
        coloured.colors[0] = Vec3::new(1.0, 0.0, 0.0);
        coloured
            .groups
            .points
            .insert("pins".to_string(), vec![0, 9]);
        coloured
            .attributes
            .floats
            .insert("weight".to_string(), (0..12).map(|i| i as f32).collect());
        let live = preview(&coloured, 2);
        assert_eq!(live.colors[0], Vec3::new(1.0, 0.0, 0.0));
        assert_eq!(live.groups.points.get("pins"), Some(&vec![0, 9]));
        let weights = live.attributes.floats.get("weight").expect("weight");
        assert_eq!(weights.len(), live.point_count());
        assert_eq!(weights[5], 5.0);
        assert_eq!(weights[12], 0.0);
    }

    #[test]
    fn curve_samples_follow_the_network_and_survive_bad_data() {
        let geo = grid_with_tail();
        let samples = curve_samples(&geo, 8);
        assert_eq!(samples.len(), 13);
        assert_eq!(samples[12].len(), 17);
        assert!(samples[12][0].distance(Vec3::new(1.0, 0.0, 1.0)) < 1e-5);
        // Straight two-point grid curves sample to their two end points.
        assert_eq!(samples[0], vec![geo.positions[0], geo.positions[1]]);
        assert!(curve_samples(&Geometry::new(), 8).is_empty());
        // A network with curves that point nowhere yields no samples.
        let mut broken = geo.clone();
        broken.positions.truncate(2);
        let samples = curve_samples(&broken, 8);
        assert!(samples.len() <= 13);
        assert!(samples.iter().all(|curve| curve.len() >= 2));
    }

    #[test]
    fn empty_and_degenerate_geometries_do_not_panic() {
        let empty = Geometry::new();
        assert!(find_patches(&empty).is_empty());
        let fill = patch_fill(&empty, 4);
        assert_eq!(fill.point_count(), 0);
        assert_eq!(detail_float(&fill, "patch_count"), Some(0.0));
        let live = preview(&empty, 4);
        assert_eq!(live.point_count(), 0);
        let frozen = freeze(&empty, 4);
        assert_eq!(frozen.point_count(), 0);
        assert_eq!(detail_float(&frozen, "frozen"), Some(1.0));
        assert!(frozen.active_topology().is_some());

        // A lone vertex network: one loose point, no curves.
        let lone = network(&[Vec3::new(1.0, 2.0, 3.0)], &[]);
        assert!(topology_active(&lone));
        assert!(find_patches(&lone).is_empty());
        let frozen = freeze(&lone, 4);
        assert!(frozen.active_topology().is_some());
        assert_eq!(frozen.point_count(), 1);
        assert_eq!(prims_of_kind(&frozen, "point").len(), 1);
        let live = preview(&lone, 4);
        assert_eq!(live.point_count(), 1);

        // Curves with NaN or non-finite points never panic.
        let mut nan = primitive("Square", 1.0);
        nan.positions[0] = Vec3::new(f32::NAN, 0.0, 0.0);
        let fill = patch_fill(&nan, 4);
        assert!(fill.positions.iter().all(|point| point.is_finite()));
        let frozen = freeze(&nan, 4);
        assert!(frozen.positions.iter().all(|point| point.is_finite()));

        // A triangle patch with divisions far outside the range is clamped.
        let triangle = primitive("Triangle", 1.0);
        assert_eq!(patch_fill(&triangle, 0).logical_polygons().len(), 4);
    }
}
