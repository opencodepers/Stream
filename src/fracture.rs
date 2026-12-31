//! Voronoi fracture: seeded points inside a closed input mesh become Voronoi
//! cells. Every cell is cut from the input triangles with half-space clipping
//! and capped so each piece is a closed solid with a volume and a centroid.
//!
//! Pieces are kept together in one geometry: points and triangles are laid out
//! piece by piece, a `piece` float attribute and a `centroid` vector attribute
//! describe each point, and one point group `piece_N` holds each piece.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::geometry::Geometry;
use crate::nodes::Values;

/// Layout and mass properties of one fractured piece inside the output mesh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PieceInfo {
    pub id: u32,
    pub start: u32,
    pub count: u32,
    pub tri_start: u32,
    pub tri_count: u32,
    pub centroid: Vec3,
    pub volume: f32,
    pub radius: f32,
}

/// Fracture payload carried on the output geometry.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FractureInfo {
    pub pieces: Vec<PieceInfo>,
}

/// Fracture controls read from the Fracture node.
#[derive(Clone, Debug, PartialEq)]
pub struct FractureConfig {
    pub pieces: usize,
    pub seed: u32,
    pub jitter: f32,
    pub clustering: f32,
    pub impact_point: Vec3,
    pub impact_radius: f32,
    pub impact_bias: f32,
    pub min_volume: f32,
    pub color_pieces: bool,
}

impl FractureConfig {
    pub fn from_values(p: &Values) -> Self {
        Self {
            pieces: p.iv(0).clamp(1, 128) as usize,
            seed: p.iv(1).max(0) as u32,
            jitter: p.f(2).clamp(0.0, 1.0),
            clustering: p.f(3).clamp(0.0, 1.0),
            impact_point: p.v(4),
            impact_radius: p.f(5).clamp(0.0, 100.0),
            impact_bias: p.f(6).clamp(0.0, 1.0),
            min_volume: p.f(7).clamp(0.0, 100.0),
            color_pieces: p.bv(8),
        }
    }
}

pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        let state = seed
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(0xda3e_39cb_94b9_5bdb);
        Self(state | 1)
    }

    pub(crate) fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 32) as u32
    }

    pub(crate) fn unit(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 / 16_777_216.0
    }

    pub(crate) fn range(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * self.unit()
    }

    /// Uniform point in the unit ball by rejection.
    pub(crate) fn in_ball(&mut self) -> Vec3 {
        for _ in 0..64 {
            let p = Vec3::new(
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            );
            if p.length_squared() <= 1.0 {
                return p;
            }
        }
        Vec3::ZERO
    }
}

pub fn piece_color(id: u32, seed: u32) -> Vec3 {
    const PALETTE: [Vec3; 6] = [
        Vec3::new(0.62, 0.52, 0.40),
        Vec3::new(0.40, 0.36, 0.33),
        Vec3::new(0.55, 0.40, 0.28),
        Vec3::new(0.46, 0.47, 0.44),
        Vec3::new(0.70, 0.60, 0.45),
        Vec3::new(0.35, 0.32, 0.30),
    ];
    let t = ((id as f32 * 0.618_034 + (seed % 29) as f32 * 0.071).fract()).abs();
    let index = ((t * PALETTE.len() as f32) as usize).min(PALETTE.len() - 1);
    let shade = 0.90 + 0.10 * (((id.wrapping_mul(13).wrapping_add(seed)) % 7) as f32 / 6.0);
    PALETTE[index] * shade
}

pub(crate) fn triangle_inside(point: Vec3, tris: &[[Vec3; 3]]) -> bool {
    let direction = Vec3::new(0.937, 0.321, 0.148).normalize();
    let mut hits = 0usize;
    for tri in tris {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        let e1 = b - a;
        let e2 = c - a;
        let p = direction.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-8 {
            continue;
        }
        let inv = 1.0 / det;
        let tvec = point - a;
        let u = tvec.dot(p) * inv;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let q = tvec.cross(e1);
        let v = direction.dot(q) * inv;
        if v < 0.0 || u + v > 1.0 {
            continue;
        }
        let t = e2.dot(q) * inv;
        if t > 1e-5 {
            hits += 1;
        }
    }
    hits % 2 == 1
}

pub(crate) fn sample_inside(rng: &mut Rng, min: Vec3, max: Vec3, tris: &[[Vec3; 3]]) -> Vec3 {
    for _ in 0..2048 {
        let candidate = Vec3::new(
            rng.range(min.x, max.x),
            rng.range(min.y, max.y),
            rng.range(min.z, max.z),
        );
        if triangle_inside(candidate, tris) {
            return candidate;
        }
    }
    (min + max) * 0.5
}

pub(crate) fn generate_seeds(
    cfg: &FractureConfig,
    min: Vec3,
    max: Vec3,
    tris: &[[Vec3; 3]],
) -> Vec<Vec3> {
    let count = cfg.pieces.max(1);
    let mut rng = Rng::new(u64::from(cfg.seed) ^ 0x51ed_270b_9a3c_7f11);
    let size = max - min;
    let spacing = (size.x * size.y * size.z / count as f32).max(1e-6).cbrt();
    let cluster_count = ((count as f32).sqrt() * 0.75).ceil().max(1.0) as usize;
    let cluster_centers: Vec<Vec3> = (0..cluster_count)
        .map(|_| sample_inside(&mut rng, min, max, tris))
        .collect();
    let spread = size.x.min(size.y).min(size.z) * 0.22;
    let mut seeds = Vec::with_capacity(count);
    for index in 0..count {
        let mut chosen = None;
        if cfg.impact_bias > 0.0 && cfg.impact_radius > 1e-4 && rng.unit() < cfg.impact_bias {
            for _ in 0..64 {
                let direction = rng.in_ball();
                let radius = cfg.impact_radius * rng.unit().powf(0.62);
                let candidate = cfg.impact_point + direction * radius;
                if triangle_inside(candidate, tris) {
                    chosen = Some(candidate);
                    break;
                }
            }
        }
        if chosen.is_none() && rng.unit() < cfg.clustering {
            let center = cluster_centers[index % cluster_count];
            for _ in 0..64 {
                let candidate = center + rng.in_ball() * spread;
                if triangle_inside(candidate, tris) {
                    chosen = Some(candidate);
                    break;
                }
            }
        }
        let mut seed = chosen.unwrap_or_else(|| sample_inside(&mut rng, min, max, tris));
        if cfg.jitter > 0.0 {
            let offset = Vec3::new(
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
            ) * (cfg.jitter * spacing * 0.45);
            let moved = seed + offset;
            if triangle_inside(moved, tris) {
                seed = moved;
            }
        }
        seeds.push(seed);
    }
    seeds
}

pub(crate) fn point_key(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 4096.0).round() as i64,
        (p.y * 4096.0).round() as i64,
        (p.z * 4096.0).round() as i64,
    )
}

pub(crate) fn cap_segments(out: &mut Vec<[Vec3; 3]>, segments: &[(Vec3, Vec3)], normal: Vec3) {
    let mut adjacency: HashMap<(i64, i64, i64), Vec<(usize, Vec3)>> = HashMap::new();
    for (index, &(a, b)) in segments.iter().enumerate() {
        adjacency.entry(point_key(a)).or_default().push((index, b));
        adjacency.entry(point_key(b)).or_default().push((index, a));
    }
    let mut used = vec![false; segments.len()];
    for start in 0..segments.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let (a0, b0) = segments[start];
        let first_key = point_key(a0);
        let mut points = vec![a0];
        let mut current = b0;
        let mut guard = 0usize;
        loop {
            if point_key(current) == first_key {
                break;
            }
            let Some(list) = adjacency.get(&point_key(current)) else {
                break;
            };
            let mut next = None;
            for &(index, other) in list {
                if !used[index] {
                    used[index] = true;
                    next = Some(other);
                    break;
                }
            }
            let Some(other) = next else {
                break;
            };
            points.push(current);
            current = other;
            guard += 1;
            if guard > segments.len() + 2 {
                break;
            }
        }
        if point_key(current) != first_key || points.len() < 3 {
            continue;
        }
        let mut clean: Vec<Vec3> = Vec::new();
        for point in points {
            if clean
                .last()
                .is_none_or(|last| (*last - point).length_squared() > 1e-10)
            {
                clean.push(point);
            }
        }
        if clean.len() >= 2 && (clean[0] - *clean.last().unwrap()).length_squared() <= 1e-10 {
            clean.pop();
        }
        if clean.len() < 3 {
            continue;
        }
        let center = clean.iter().copied().sum::<Vec3>() / clean.len() as f32;
        let u = normal
            .cross(if normal.x.abs() < 0.9 {
                Vec3::X
            } else {
                Vec3::Y
            })
            .normalize_or(Vec3::X);
        let v = normal.cross(u);
        clean.sort_by(|a, b| {
            let da = *a - center;
            let db = *b - center;
            da.dot(v)
                .atan2(da.dot(u))
                .partial_cmp(&db.dot(v).atan2(db.dot(u)))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut polygon_normal = Vec3::ZERO;
        for index in 0..clean.len() {
            let a = clean[index] - center;
            let b = clean[(index + 1) % clean.len()] - center;
            polygon_normal += a.cross(b);
        }
        if polygon_normal.dot(normal) < 0.0 {
            clean.reverse();
        }
        for index in 1..clean.len() - 1 {
            let tri = [clean[0], clean[index], clean[index + 1]];
            if (tri[1] - tri[0]).cross(tri[2] - tri[0]).length_squared() > 1e-16 {
                out.push(tri);
            }
        }
    }
}

pub(crate) fn clip_against(tris: Vec<[Vec3; 3]>, normal: Vec3, plane_d: f32) -> Vec<[Vec3; 3]> {
    let mut out = Vec::with_capacity(tris.len() + 8);
    let mut segments: Vec<(Vec3, Vec3)> = Vec::new();
    for tri in tris {
        let mut dist = [0.0f32; 3];
        let mut inside = [false; 3];
        for k in 0..3 {
            dist[k] = normal.dot(tri[k]) - plane_d;
            inside[k] = dist[k] <= 1e-6;
        }
        if inside[0] && inside[1] && inside[2] {
            out.push(tri);
            continue;
        }
        if !inside[0] && !inside[1] && !inside[2] {
            continue;
        }
        let mut poly: Vec<Vec3> = Vec::with_capacity(4);
        let mut crossings: Vec<Vec3> = Vec::new();
        for k in 0..3 {
            let a = tri[k];
            let b = tri[(k + 1) % 3];
            let da = dist[k];
            let db = dist[(k + 1) % 3];
            if inside[k] {
                poly.push(a);
            }
            if (da < -1e-6 && db > 1e-6) || (da > 1e-6 && db < -1e-6) {
                let t = (da / (da - db)).clamp(0.0, 1.0);
                let point = a.lerp(b, t);
                poly.push(point);
                crossings.push(point);
            }
        }
        let mut clean: Vec<Vec3> = Vec::new();
        for point in poly {
            if clean
                .last()
                .is_none_or(|last| (*last - point).length_squared() > 1e-12)
            {
                clean.push(point);
            }
        }
        if clean.len() >= 2 && (clean[0] - *clean.last().unwrap()).length_squared() <= 1e-12 {
            clean.pop();
        }
        if clean.len() >= 3 {
            for index in 1..clean.len() - 1 {
                let tri = [clean[0], clean[index], clean[index + 1]];
                if (tri[1] - tri[0]).cross(tri[2] - tri[0]).length_squared() > 1e-16 {
                    out.push(tri);
                }
            }
        }
        if crossings.len() == 2 && (crossings[0] - crossings[1]).length_squared() > 1e-12 {
            segments.push((crossings[0], crossings[1]));
        }
    }
    if !segments.is_empty() {
        cap_segments(&mut out, &segments, normal);
    }
    out
}

pub(crate) fn mesh_properties(tris: &[[Vec3; 3]]) -> (f32, Vec3) {
    let mut volume = 0.0f32;
    let mut centroid_sum = Vec3::ZERO;
    for tri in tris {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        let tet = a.dot(b.cross(c)) / 6.0;
        volume += tet;
        centroid_sum += (a + b + c) * 0.25 * tet;
    }
    if volume.abs() < 1e-12 {
        return (0.0, Vec3::ZERO);
    }
    (volume, centroid_sum / volume)
}

struct RawPiece {
    tris: Vec<[Vec3; 3]>,
    centroid: Vec3,
    volume: f32,
    radius: f32,
}

fn build_pieces(tris: &[[Vec3; 3]], seeds: &[Vec3], min_volume: f32) -> (Vec<RawPiece>, usize) {
    let mut pieces = Vec::new();
    let mut dropped = 0usize;
    for (i, &seed) in seeds.iter().enumerate() {
        let mut cell = tris.to_vec();
        for (j, &other) in seeds.iter().enumerate() {
            if i == j || cell.is_empty() {
                continue;
            }
            let normal = other - seed;
            if normal.length_squared() < 1e-10 {
                continue;
            }
            let plane_d = (other.length_squared() - seed.length_squared()) * 0.5;
            cell = clip_against(cell, normal, plane_d);
        }
        if cell.len() < 4 {
            dropped += 1;
            continue;
        }
        let (signed_volume, centroid) = mesh_properties(&cell);
        let volume = signed_volume.abs();
        if !centroid.is_finite() || volume < 1e-9 || volume < min_volume {
            dropped += 1;
            continue;
        }
        if signed_volume < 0.0 {
            for tri in &mut cell {
                tri.swap(1, 2);
            }
        }
        let mut radius = 0.0f32;
        for tri in &cell {
            for point in tri {
                radius = radius.max((*point - centroid).length());
            }
        }
        if !radius.is_finite() || radius < 1e-5 {
            dropped += 1;
            continue;
        }
        pieces.push(RawPiece {
            tris: cell,
            centroid,
            volume,
            radius,
        });
    }
    // Keep a stable order from the seed order, which is deterministic.
    (pieces, dropped)
}

/// Fracture node: split the input triangles into Voronoi pieces.
pub fn fracture_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    if geometry.tri_count() == 0 || geometry.point_count() < 3 {
        return Geometry::new();
    }
    let cfg = FractureConfig::from_values(p);
    let mut tris = Vec::with_capacity(geometry.tri_count());
    for tri in geometry.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if let (Some(&pa), Some(&pb), Some(&pc)) = (
            geometry.positions.get(a),
            geometry.positions.get(b),
            geometry.positions.get(c),
        ) {
            let normal = (pb - pa).cross(pc - pa);
            if normal.length_squared() > 1e-16 {
                tris.push([pa, pb, pc]);
            }
        }
    }
    if tris.is_empty() {
        return Geometry::new();
    }
    let bounds = geometry.bounds();
    if !bounds.is_valid() {
        return Geometry::new();
    }
    let seeds = generate_seeds(&cfg, bounds.min, bounds.max, &tris);
    let (raw_pieces, dropped) = build_pieces(&tris, &seeds, cfg.min_volume);

    let mut out = Geometry::new();
    let mut infos: Vec<PieceInfo> = Vec::with_capacity(raw_pieces.len());
    let mut piece_ids: Vec<f32> = Vec::new();
    let mut centroids: Vec<Vec3> = Vec::new();
    let mut volumes: Vec<f32> = Vec::new();
    for (index, piece) in raw_pieces.iter().enumerate() {
        let id = index as u32;
        let color = if cfg.color_pieces {
            piece_color(id, cfg.seed)
        } else {
            Vec3::new(0.62, 0.58, 0.52)
        };
        let start = out.positions.len() as u32;
        let tri_start = out.tri_count() as u32;
        for tri in &piece.tris {
            let normal = (tri[1] - tri[0])
                .cross(tri[2] - tri[0])
                .normalize_or(Vec3::Y);
            for point in tri {
                out.add_point(*point, normal, color, 1.0);
                piece_ids.push(id as f32);
                centroids.push(piece.centroid);
                volumes.push(piece.volume);
            }
            let base = out.positions.len() as u32 - 3;
            out.add_tri(base, base + 1, base + 2);
        }
        let count = out.positions.len() as u32 - start;
        let tri_count = out.tri_count() as u32 - tri_start;
        let mut members = Vec::with_capacity(count as usize);
        members.extend(start..start + count);
        out.groups.points.insert(format!("piece_{id}"), members);
        infos.push(PieceInfo {
            id,
            start,
            count,
            tri_start,
            tri_count,
            centroid: piece.centroid,
            volume: piece.volume,
            radius: piece.radius,
        });
    }
    out.attributes.floats.insert("piece".to_string(), piece_ids);
    out.attributes
        .vectors
        .insert("centroid".to_string(), centroids);
    out.attributes.floats.insert("volume".to_string(), volumes);
    out.detail_attributes
        .floats
        .insert("piece_count".to_string(), vec![infos.len() as f32]);
    out.detail_attributes
        .floats
        .insert("pieces_dropped".to_string(), vec![dropped as f32]);
    out.detail_attributes
        .floats
        .insert("fracture_seed".to_string(), vec![cfg.seed as f32]);
    out.detail_attributes.floats.insert(
        "fracture_total_volume".to_string(),
        vec![infos.iter().map(|piece| piece.volume).sum()],
    );
    out.fracture = Some(FractureInfo { pieces: infos });
    out
}

/// Fracture Points node: one point at every piece centroid.
pub fn centroids_geometry(input: Option<&Geometry>, p: &Values) -> Geometry {
    let Some(geometry) = input else {
        return Geometry::new();
    };
    let scale = p.f(0).clamp(0.05, 10.0);
    let color_by_piece = p.bv(1);
    let Some(info) = &geometry.fracture else {
        return Geometry::new();
    };
    let mut out = Geometry::new();
    let mut pieces = Vec::new();
    let mut volumes = Vec::new();
    for piece in &info.pieces {
        let color = if color_by_piece {
            geometry
                .colors
                .get(piece.start as usize)
                .copied()
                .unwrap_or_else(|| piece_color(piece.id, 0))
        } else {
            Vec3::new(0.25, 0.55, 0.92)
        };
        out.add_point(
            piece.centroid,
            Vec3::Y,
            color,
            (piece.radius * 0.32 * scale).max(0.01),
        );
        pieces.push(piece.id as f32);
        volumes.push(piece.volume);
    }
    out.attributes.floats.insert("piece".to_string(), pieces);
    out.attributes.floats.insert("volume".to_string(), volumes);
    out.attributes.vectors.insert(
        "centroid".to_string(),
        info.pieces.iter().map(|piece| piece.centroid).collect(),
    );
    out.detail_attributes
        .floats
        .insert("piece_count".to_string(), vec![out.point_count() as f32]);
    out.fracture = Some(info.clone());
    out
}

/// Point ranges for every piece in a fractured geometry. Falls back to the
/// `piece` attribute, then to one piece holding the whole mesh.
pub fn piece_ranges(geometry: &Geometry) -> Vec<(u32, Vec<u32>)> {
    if let Some(info) = &geometry.fracture {
        return info
            .pieces
            .iter()
            .map(|piece| {
                (
                    piece.id,
                    (piece.start..piece.start + piece.count).collect::<Vec<u32>>(),
                )
            })
            .collect();
    }
    if let Some(column) = geometry.attributes.floats.get("piece") {
        let mut map: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (index, value) in column.iter().enumerate() {
            map.entry(value.round().max(0.0) as u32)
                .or_default()
                .push(index as u32);
        }
        return map.into_iter().collect();
    }
    if geometry.point_count() == 0 {
        return Vec::new();
    }
    vec![(0, (0..geometry.point_count() as u32).collect())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nodes::{NodeDef, NodeKind};

    fn box_scene(size: Vec3, divisions: i32) -> Geometry {
        let kind = NodeKind::Box;
        let mut values = crate::nodes::defaults(kind);
        values.0[0] = crate::nodes::Value::Vec3(size);
        values.0[1] = crate::nodes::Value::Int(divisions);
        crate::nodes::evaluate(kind, &[], &values)
    }

    fn fracture_values(
        pieces: i32,
        seed: i32,
        jitter: f32,
        clustering: f32,
        impact: Vec3,
        radius: f32,
        bias: f32,
        min_volume: f32,
    ) -> Values {
        let kind = NodeKind::Fracture;
        let mut values = crate::nodes::defaults(kind);
        values.0[0] = crate::nodes::Value::Int(pieces);
        values.0[1] = crate::nodes::Value::Int(seed);
        values.0[2] = crate::nodes::Value::Float(jitter);
        values.0[3] = crate::nodes::Value::Float(clustering);
        values.0[4] = crate::nodes::Value::Vec3(impact);
        values.0[5] = crate::nodes::Value::Float(radius);
        values.0[6] = crate::nodes::Value::Float(bias);
        values.0[7] = crate::nodes::Value::Float(min_volume);
        values
    }

    #[test]
    fn fracture_splits_a_box_into_connected_pieces() {
        let source = box_scene(Vec3::new(1.6, 2.0, 1.2), 1);
        let params = fracture_values(12, 3, 0.3, 0.35, Vec3::ZERO, 1.0, 0.0, 0.0);
        let fractured = nodes_eval(&source, &params);
        let info = fractured.fracture.as_ref().expect("fracture payload");
        assert!(info.pieces.len() >= 8, "pieces: {}", info.pieces.len());
        assert_eq!(
            info.pieces.len() as f32,
            fractured.detail_attributes.floats["piece_count"][0]
        );
        assert_eq!(fractured.groups.points.len(), info.pieces.len());
        assert_eq!(
            fractured.attributes.floats["piece"].len(),
            fractured.point_count()
        );
        assert_eq!(
            fractured.attributes.vectors["centroid"].len(),
            fractured.point_count()
        );

        let bounds = source.bounds();
        let mut total_volume = 0.0f32;
        for piece in &info.pieces {
            assert!(piece.volume > 0.0);
            total_volume += piece.volume;
            assert!(piece.centroid.cmple(bounds.max).all());
            assert!(piece.centroid.cmpge(bounds.min).all());
            let members = &fractured.groups.points[&format!("piece_{}", piece.id)];
            assert_eq!(members.len(), piece.count as usize);
            assert_eq!(piece.count, piece.tri_count * 3);
            for index in members {
                let point = *index as usize;
                assert_eq!(fractured.attributes.floats["piece"][point] as u32, piece.id);
                assert_eq!(
                    fractured.attributes.vectors["centroid"][point],
                    piece.centroid
                );
                assert!(fractured.positions[point].distance(piece.centroid) <= piece.radius + 1e-4);
            }
        }
        let box_volume = 1.6 * 2.0 * 1.2;
        assert!(
            (total_volume - box_volume).abs() < box_volume * 0.02,
            "piece volumes must add up to the box: {total_volume} vs {box_volume}"
        );
        // Every triangle sits inside exactly one piece group.
        for tri in fractured.indices.chunks_exact(3) {
            let p = fractured.attributes.floats["piece"][tri[0] as usize];
            assert_eq!(fractured.attributes.floats["piece"][tri[1] as usize], p);
            assert_eq!(fractured.attributes.floats["piece"][tri[2] as usize], p);
        }
        assert_eq!(crate::nodes::def(NodeKind::Fracture).label, "Fracture");
    }

    fn nodes_eval(source: &Geometry, params: &Values) -> Geometry {
        crate::nodes::evaluate(NodeKind::Fracture, &[Some(source)], params)
    }

    #[test]
    fn fracture_is_deterministic_and_seed_changes_pieces() {
        let source = box_scene(Vec3::new(1.5, 1.5, 1.5), 1);
        let params = fracture_values(10, 5, 0.4, 0.3, Vec3::ZERO, 1.0, 0.0, 0.0);
        let first = nodes_eval(&source, &params);
        let repeat = nodes_eval(&source, &params);
        assert_eq!(first.positions, repeat.positions);
        let mut other = params.clone();
        other.0[1] = crate::nodes::Value::Int(9);
        let changed = nodes_eval(&source, &other);
        assert_ne!(
            first.positions, changed.positions,
            "seed changes the pieces"
        );
    }

    #[test]
    fn impact_bias_clustering_jitter_and_min_volume_change_the_break() {
        let source = box_scene(Vec3::new(2.0, 2.0, 2.0), 1);
        let base = fracture_values(24, 7, 0.3, 0.2, Vec3::new(0.65, 0.65, 0.65), 0.8, 0.0, 0.0);
        let biased = {
            let mut params = base.clone();
            params.0[6] = crate::nodes::Value::Float(0.85);
            nodes_eval(&source, &params)
        };
        let base_geo = nodes_eval(&source, &base);
        let base_info = base_geo.fracture.as_ref().expect("base pieces");
        let biased_info = biased.fracture.as_ref().expect("biased pieces");
        let impact = Vec3::new(0.65, 0.65, 0.65);
        let mut near = Vec::new();
        let mut far = Vec::new();
        for piece in &biased_info.pieces {
            if piece.centroid.distance(impact) <= 0.8 {
                near.push(piece.volume);
            } else {
                far.push(piece.volume);
            }
        }
        assert!(!near.is_empty() && !far.is_empty());
        let near_avg = near.iter().sum::<f32>() / near.len() as f32;
        let far_avg = far.iter().sum::<f32>() / far.len() as f32;
        assert!(
            near_avg < far_avg,
            "pieces near the impact must be smaller: {near_avg} vs {far_avg}"
        );
        assert_ne!(base_geo.positions, biased.positions);

        let mut clustered = base.clone();
        clustered.0[3] = crate::nodes::Value::Float(0.9);
        let clustered_geo = nodes_eval(&source, &clustered);
        let mut jittered = base.clone();
        jittered.0[2] = crate::nodes::Value::Float(0.95);
        let jittered_geo = nodes_eval(&source, &jittered);
        let clustered_base = nodes_eval(&source, &{
            let mut params = base.clone();
            params.0[3] = crate::nodes::Value::Float(0.2);
            params
        });
        let jitter_base = nodes_eval(&source, &{
            let mut params = base.clone();
            params.0[2] = crate::nodes::Value::Float(0.3);
            params
        });
        assert_ne!(clustered_geo.positions, clustered_base.positions);
        assert_ne!(jittered_geo.positions, jitter_base.positions);

        let mut thresh = base.clone();
        thresh.0[7] = crate::nodes::Value::Float(0.25);
        let filtered = nodes_eval(&source, &thresh);
        let filtered_info = filtered.fracture.as_ref().expect("filtered pieces");
        assert!(filtered_info.pieces.len() < base_info.pieces.len());
        assert!(filtered.detail_attributes.floats["pieces_dropped"][0] > 0.0);
        assert!(
            filtered_info
                .pieces
                .iter()
                .all(|piece| piece.volume >= 0.25)
        );
    }

    #[test]
    fn fracture_works_on_a_sphere_and_handles_empty_input() {
        let kind = NodeKind::Sphere;
        let mut sphere_values = crate::nodes::defaults(kind);
        sphere_values.0[0] = crate::nodes::Value::Float(1.0);
        sphere_values.0[1] = crate::nodes::Value::Int(14);
        let sphere = crate::nodes::evaluate(kind, &[], &sphere_values);
        let params = fracture_values(14, 2, 0.3, 0.25, Vec3::ZERO, 1.0, 0.0, 0.0);
        let fractured = nodes_eval(&sphere, &params);
        let info = fractured.fracture.as_ref().expect("sphere pieces");
        assert!(info.pieces.len() >= 8);
        let volume: f32 = info.pieces.iter().map(|piece| piece.volume).sum();
        let expected = 4.0 / 3.0 * std::f32::consts::PI;
        assert!(
            (volume - expected).abs() < expected * 0.15,
            "sphere volume {volume} vs {expected}"
        );
        let empty = nodes_eval(&Geometry::new(), &params);
        assert_eq!(empty.point_count(), 0);
    }

    #[test]
    fn fracture_points_puts_one_point_at_each_centroid() {
        let source = box_scene(Vec3::new(1.4, 1.4, 1.4), 1);
        let params = fracture_values(9, 4, 0.3, 0.3, Vec3::ZERO, 1.0, 0.0, 0.0);
        let fractured = nodes_eval(&source, &params);
        let kind = NodeKind::FracturePoints;
        let points =
            crate::nodes::evaluate(kind, &[Some(&fractured)], &crate::nodes::defaults(kind));
        let info = fractured.fracture.as_ref().expect("pieces");
        assert_eq!(points.point_count(), info.pieces.len());
        assert_eq!(points.tri_count(), 0);
        for (index, piece) in info.pieces.iter().enumerate() {
            assert!((points.positions[index] - piece.centroid).length() < 1e-5);
            assert_eq!(points.attributes.floats["piece"][index] as u32, piece.id);
            assert!((points.attributes.floats["volume"][index] - piece.volume).abs() < 1e-6);
            assert!(points.pscale[index] > 0.0);
        }
        assert_eq!(
            crate::nodes::def(NodeKind::FracturePoints).label,
            "Fracture Points"
        );
        let _: NodeDef = *crate::nodes::def(NodeKind::Fracture);
    }

    #[test]
    fn a_scene_file_parses_and_evaluates_fracture_nodes() {
        let text = r#"{
            "app": "stream",
            "version": 2,
            "nodes": [
                {"title": "box", "kind": "Box", "params": [
                    {"Vec3": [1.4, 1.8, 1.2]}, {"Int": 1}
                ], "pos": [0.0, 0.0]},
                {"title": "fracture", "kind": "Fracture", "params": [
                    {"Int": 8}, {"Int": 2}, {"Float": 0.3}, {"Float": 0.3},
                    {"Vec3": [0.0, 0.0, 0.0]}, {"Float": 0.8}, {"Float": 0.0},
                    {"Float": 0.0}, {"Bool": true}
                ], "pos": [220.0, 0.0]},
                {"title": "points", "kind": "FracturePoints", "params": [
                    {"Float": 1.0}, {"Bool": true}
                ], "pos": [440.0, 0.0]}
            ],
            "edges": [
                {"from": 0, "to": 1, "slot": 0},
                {"from": 1, "to": 2, "slot": 0}
            ],
            "display": 2
        }"#;
        let (mut graph, _) = crate::graph::Graph::from_scene_json(text).expect("scene parses");
        graph.set_frame(1.0);
        let points = graph.evaluate().expect("evaluate");
        let fractured = crate::nodes::evaluate(
            NodeKind::Fracture,
            &[Some(&box_scene(Vec3::new(1.4, 1.8, 1.2), 1))],
            &{
                let kind = NodeKind::Fracture;
                let mut values = crate::nodes::defaults(kind);
                values.0[0] = crate::nodes::Value::Int(8);
                values.0[1] = crate::nodes::Value::Int(2);
                values
            },
        );
        assert_eq!(
            points.point_count(),
            fractured.fracture.as_ref().unwrap().pieces.len()
        );
        assert_eq!(points.tri_count(), 0);
        assert!(points.pscale.iter().all(|scale| *scale > 0.0));
    }
}
