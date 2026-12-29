//! Shared helpers and dispatch for the second SOP batch.
//!
//! The batch is split by family: `sop_curves2` (curves, polygons, topology),
//! `sop_attrs2` (attributes and groups) and `sop_deform2` (deformers, UVs and
//! utility nodes). This module owns the helpers they share.

use std::collections::{HashMap, HashSet};

use glam::Vec3;

use crate::geometry::Geometry;
use crate::nodes::{NodeKind, Values};
use crate::{sop_attrs2, sop_curves2, sop_deform2};

pub(crate) fn run(kind: NodeKind, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    if let Some(out) = crate::attr_ops::run(kind, inputs, p) {
        return out;
    }
    if let Some(out) = sop_curves2::run(kind, inputs, p) {
        return out;
    }
    if let Some(out) = sop_attrs2::run(kind, inputs, p) {
        return out;
    }
    sop_deform2::run(kind, inputs, p).unwrap_or_default()
}

pub(crate) fn primary<'a>(inputs: &'a [Option<&'a Geometry>]) -> Option<&'a Geometry> {
    inputs.first().copied().flatten()
}

pub(crate) fn slot<'a>(inputs: &'a [Option<&'a Geometry>], index: usize) -> Option<&'a Geometry> {
    inputs.get(index).copied().flatten()
}

pub(crate) fn bounds(geo: &Geometry) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for point in &geo.positions {
        min = min.min(*point);
        max = max.max(*point);
    }
    if min.is_finite() && max.is_finite() {
        (min, max)
    } else {
        (Vec3::ZERO, Vec3::ZERO)
    }
}

/// Map every point to the first point at the same position. Flat-shaded
/// generators store one point per face, so topology tools weld by position.
pub(crate) fn weld(geo: &Geometry, epsilon: f32) -> Vec<u32> {
    let scale = 1.0 / epsilon.max(1e-6);
    let mut seen: HashMap<(i64, i64, i64), u32> = HashMap::with_capacity(geo.point_count());
    let mut reps = Vec::with_capacity(geo.point_count());
    for (index, position) in geo.positions.iter().enumerate() {
        let key = (
            (position.x * scale).round() as i64,
            (position.y * scale).round() as i64,
            (position.z * scale).round() as i64,
        );
        reps.push(*seen.entry(key).or_insert(index as u32));
    }
    reps
}

pub(crate) fn face_normal(geo: &Geometry, a: usize, b: usize, c: usize) -> Vec3 {
    (geo.positions[b] - geo.positions[a])
        .cross(geo.positions[c] - geo.positions[a])
        .normalize_or_zero()
}

/// Copy a detail into a new point set. Each new point remembers its source so
/// every attribute column and group follows it.
pub(crate) struct Builder<'a> {
    src: &'a Geometry,
    pub out: Geometry,
    sources: Vec<usize>,
}

impl<'a> Builder<'a> {
    pub(crate) fn new(src: &'a Geometry, points: usize, tris: usize) -> Self {
        let mut out = Geometry::with_capacity(points, tris);
        for name in src.attributes.floats.keys() {
            out.attributes.floats.insert(name.clone(), Vec::new());
        }
        for name in src.attributes.vectors.keys() {
            out.attributes.vectors.insert(name.clone(), Vec::new());
        }
        Self {
            src,
            out,
            sources: Vec::new(),
        }
    }

    pub(crate) fn point(
        &mut self,
        position: Vec3,
        normal: Vec3,
        color: Vec3,
        pscale: f32,
        source: usize,
    ) -> u32 {
        let index = self.out.add_point(position, normal, color, pscale);
        self.sources.push(source);
        for (name, column) in &self.src.attributes.floats {
            let value = column.get(source).copied().unwrap_or(0.0);
            if let Some(target) = self.out.attributes.floats.get_mut(name) {
                target.push(value);
            }
        }
        for (name, column) in &self.src.attributes.vectors {
            let value = column.get(source).copied().unwrap_or(Vec3::ZERO);
            if let Some(target) = self.out.attributes.vectors.get_mut(name) {
                target.push(value);
            }
        }
        index
    }

    pub(crate) fn finish(mut self) -> Geometry {
        let mut map: Vec<Vec<u32>> = vec![Vec::new(); self.src.point_count()];
        for (new, old) in self.sources.iter().enumerate() {
            if let Some(slot) = map.get_mut(*old) {
                slot.push(new as u32);
            }
        }
        for (name, members) in &self.src.groups.points {
            let mut mapped: Vec<u32> = members
                .iter()
                .flat_map(|member| map.get(*member as usize).cloned().unwrap_or_default())
                .collect();
            mapped.sort_unstable();
            mapped.dedup();
            self.out.groups.points.insert(name.clone(), mapped);
        }
        self.out.detail_attributes = self.src.detail_attributes.clone();
        // Primitive data is safe when the triangle count is unchanged. Vertex
        // data needs the exact same corner order, so it is only carried over
        // when the rebuilt index list is identical to the source.
        if self.out.tri_count() == self.src.tri_count() {
            self.out.prim_attributes = self.src.prim_attributes.clone();
            self.out.prim_groups = self.src.prim_groups.clone();
        }
        if self.out.indices == self.src.indices {
            self.out.vertex_attributes = self.src.vertex_attributes.clone();
            self.out.vertex_groups = self.src.vertex_groups.clone();
            self.out.edge_groups = self.src.edge_groups.clone();
        }
        self.out
    }
}

/// Rebuild a triangle list with a point remap table (`old -> representative`).
/// Triangles that become degenerate are dropped.
pub(crate) fn rebuild(src: &Geometry, triangles: &[[u32; 3]], reps: &[u32]) -> Geometry {
    let mut remap = vec![u32::MAX; src.point_count()];
    let mut builder = Builder::new(src, 0, triangles.len());
    for triangle in triangles {
        let mut mapped = [0_u32; 3];
        for (corner, old) in triangle.iter().enumerate() {
            let rep = reps.get(*old as usize).copied().unwrap_or(*old) as usize;
            if rep >= src.point_count() {
                mapped[corner] = u32::MAX;
                continue;
            }
            if remap[rep] == u32::MAX {
                remap[rep] = builder.point(
                    src.positions[rep],
                    src.normals.get(rep).copied().unwrap_or(Vec3::Y),
                    src.colors.get(rep).copied().unwrap_or(Vec3::ONE),
                    src.pscale.get(rep).copied().unwrap_or(1.0),
                    rep,
                );
            }
            mapped[corner] = remap[rep];
        }
        if mapped.contains(&u32::MAX) {
            continue;
        }
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[2] != mapped[0] {
            builder.out.add_tri(mapped[0], mapped[1], mapped[2]);
        }
    }
    builder.finish()
}

/// Unique undirected edges, welded by position.
pub(crate) fn edges(geo: &Geometry) -> Vec<(u32, u32)> {
    let reps = weld(geo, 1e-5);
    let mut seen = HashSet::with_capacity(geo.tri_count() * 2);
    let mut edges = Vec::with_capacity(geo.tri_count() * 3 / 2);
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= geo.point_count()) {
            continue;
        }
        for edge in 0..3 {
            let a = reps[tri[edge] as usize];
            let b = reps[tri[(edge + 1) % 3] as usize];
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            if seen.insert(key) {
                edges.push(key);
            }
        }
    }
    edges
}

/// Boundary edges: unique edges with exactly one adjacent triangle.
pub(crate) fn boundary_edges(geo: &Geometry) -> Vec<(u32, u32)> {
    let reps = weld(geo, 1e-5);
    let mut counts: HashMap<(u32, u32), u32> = HashMap::new();
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= geo.point_count()) {
            continue;
        }
        for edge in 0..3 {
            let a = reps[tri[edge] as usize];
            let b = reps[tri[(edge + 1) % 3] as usize];
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            *counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut out: Vec<(u32, u32)> = counts
        .into_iter()
        .filter_map(|(edge, count)| (count == 1).then_some(edge))
        .collect();
    out.sort_unstable();
    out
}

/// Linked boundary loops in point order.
pub(crate) fn boundary_loops(geo: &Geometry) -> Vec<Vec<u32>> {
    let edges = boundary_edges(geo);
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    for (a, b) in &edges {
        next.entry(*a).or_default().push(*b);
        next.entry(*b).or_default().push(*a);
    }
    let mut used: HashSet<(u32, u32)> = HashSet::new();
    let mut loops = Vec::new();
    for (start, _) in edges.iter() {
        for first in next.get(start).into_iter().flatten() {
            let key = (*start, *first);
            let key = if key.0 < key.1 { key } else { (key.1, key.0) };
            if !used.insert(key) {
                continue;
            }
            let mut loop_points = vec![*start];
            let mut previous = *start;
            let mut current = *first;
            while current != *start && loop_points.len() < geo.point_count() + 1 {
                loop_points.push(current);
                let candidates = next.get(&current).cloned().unwrap_or_default();
                let mut advanced = false;
                for candidate in candidates {
                    if candidate == previous {
                        continue;
                    }
                    let edge = if candidate < current {
                        (candidate, current)
                    } else {
                        (current, candidate)
                    };
                    if used.insert(edge) {
                        previous = current;
                        current = candidate;
                        advanced = true;
                        break;
                    }
                }
                if !advanced {
                    break;
                }
            }
            if loop_points.len() > 2 {
                loops.push(loop_points);
            }
        }
    }
    loops
}

/// A point-only polyline. A closed path repeats its first point at the end so
/// the seam is an explicit segment.
pub(crate) fn point_path(points: &[Vec3], closed: bool) -> Geometry {
    let mut list = points.to_vec();
    if closed && list.len() > 2 && list.first() != list.last() {
        list.push(list[0]);
    }
    let mut out = Geometry::with_capacity(list.len(), 0);
    for position in list {
        out.add_point(position, Vec3::Y, Vec3::ONE, 1.0);
    }
    out
}

/// Point pairs for each segment, suitable for PolyWire or Extract Contours.
pub(crate) fn segments(pairs: &[(Vec3, Vec3)]) -> Geometry {
    let mut out = Geometry::with_capacity(pairs.len() * 2, 0);
    for (a, b) in pairs {
        out.add_point(*a, Vec3::Y, Vec3::ONE, 1.0);
        out.add_point(*b, Vec3::Y, Vec3::ONE, 1.0);
    }
    out
}

pub(crate) fn circle_points(center: Vec3, radius: f32, count: u32, closed: bool) -> Geometry {
    let count = count.clamp(3, 512) as usize;
    let mut points = Vec::with_capacity(count + usize::from(closed));
    for index in 0..count {
        let angle = std::f32::consts::TAU * index as f32 / count as f32;
        points.push(center + Vec3::new(angle.cos(), 0.0, angle.sin()) * radius);
    }
    point_path(&points, closed)
}

pub(crate) fn float_column(geo: &Geometry, name: &str) -> Vec<f32> {
    geo.attributes
        .floats
        .get(name)
        .cloned()
        .unwrap_or_else(|| vec![0.0; geo.point_count()])
}

pub(crate) fn vector_column(geo: &Geometry, name: &str) -> Vec<Vec3> {
    geo.attributes
        .vectors
        .get(name)
        .cloned()
        .unwrap_or_else(|| vec![Vec3::ZERO; geo.point_count()])
}
