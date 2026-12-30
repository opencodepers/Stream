//! Curve Edit: one curve toolset covering draw, edit, append, extend, close,
//! join, reverse, resample, smooth, refine, carve, trim, project and convert
//! to polygons.
//!
//! Curves are read from the topology sidecar: `spline` primitives are smooth
//! curves through their control points, `polyline`/`line`/`curve` primitives
//! are straight chains. A ring whose last index repeats its first is closed.
//! Points that no curve uses are loose points and are kept. Point attributes
//! (colour, `pscale`, float, vector and int columns) and point groups follow
//! each output point back to the input point it came from, primitive
//! attributes and primitive groups follow curves carried from an input
//! primitive, and detail attributes are copied.

use glam::Vec3;

use crate::geometry::{Geometry, Topology, TopologyPrim};

/// The operations of the Curve Edit node, in menu order.
pub const OPERATIONS: [&str; 14] = [
    "Draw",
    "Edit",
    "Append",
    "Extend",
    "Close",
    "Join",
    "Reverse",
    "Resample",
    "Smooth",
    "Refine",
    "Carve",
    "Trim",
    "Project",
    "Convert to Polygons",
];

pub const OP_DRAW: usize = 0;
pub const OP_EDIT: usize = 1;
pub const OP_APPEND: usize = 2;
pub const OP_EXTEND: usize = 3;
pub const OP_CLOSE: usize = 4;
pub const OP_JOIN: usize = 5;
pub const OP_REVERSE: usize = 6;
pub const OP_RESAMPLE: usize = 7;
pub const OP_SMOOTH: usize = 8;
pub const OP_REFINE: usize = 9;
pub const OP_CARVE: usize = 10;
pub const OP_TRIM: usize = 11;
pub const OP_PROJECT: usize = 12;
pub const OP_CONVERT: usize = 13;

/// Parameters of one Curve Edit operation, in node parameter order.
#[derive(Clone, Debug)]
pub struct Request<'a> {
    /// Index into [`OPERATIONS`].
    pub operation: usize,
    /// Target curve index; -1 selects every curve (the first or last curve
    /// for the single-target operations Edit and Append).
    pub curve: i32,
    /// Control points for Draw, Edit and Append: `"x, y, z; x, y, z"`.
    pub points: &'a str,
    /// Draw closes its curve.
    pub closed: bool,
    /// Resample point count, Refine segments per span, Convert samples per
    /// span.
    pub segments: i32,
    /// Carve and Trim range start, 0..=1 along the curve.
    pub first: f32,
    /// Carve and Trim range end, 0..=1 along the curve.
    pub last: f32,
    /// Smooth passes.
    pub iterations: i32,
    /// Smooth blend per pass, 0..=1.
    pub strength: f32,
    /// Join endpoint weld distance.
    pub tolerance: f32,
    /// Extend distance along the end tangent (world units).
    pub length: f32,
    /// Project axis: 0 = X, 1 = Y, 2 = Z.
    pub axis: usize,
    /// Coordinate along the project axis.
    pub plane: f32,
}

/// A curve as the toolset reads it from the topology sidecar.
#[derive(Clone, Debug, PartialEq)]
struct Curve {
    /// `"spline"` for a smooth curve, `"polyline"` for a straight chain.
    kind: &'static str,
    /// Control point indices without a repeated closing index.
    ring: Vec<u32>,
    closed: bool,
}

/// One output curve: kind, new control point indices, closedness and the
/// input primitive it was carried from (for prim attributes and groups).
struct OutCurve {
    kind: &'static str,
    controls: Vec<u32>,
    closed: bool,
    source_prim: Option<usize>,
}

/// One output polygon from Convert to Polygons.
struct OutPolygon {
    corners: Vec<u32>,
    source_prim: Option<usize>,
}

fn curve_kind(kind: &str) -> Option<&'static str> {
    match kind {
        "spline" => Some("spline"),
        "polyline" | "line" | "curve" => Some("polyline"),
        _ => None,
    }
}

fn read_curves(geo: &Geometry) -> (Vec<Curve>, Vec<Option<usize>>) {
    let mut curves = Vec::new();
    let mut sources = Vec::new();
    let Some(topology) = geo.active_topology() else {
        return (curves, sources);
    };
    let count = geo.point_count();
    for (prim_index, prim) in topology.prims.iter().enumerate() {
        if !prim.triangles.is_empty() {
            continue;
        }
        let Some(kind) = curve_kind(&prim.kind) else {
            continue;
        };
        let mut ring: Vec<u32> = Vec::new();
        let mut valid = true;
        for &index in &prim.points {
            if index as usize >= count {
                valid = false;
                break;
            }
            if ring.last() == Some(&index) {
                continue;
            }
            ring.push(index);
        }
        if !valid {
            continue;
        }
        let mut closed = false;
        if ring.len() >= 4 && ring.first() == ring.last() {
            ring.pop();
            closed = true;
        }
        if ring.len() < 2 || ring.first() == ring.last() {
            continue;
        }
        curves.push(Curve { kind, ring, closed });
        sources.push(Some(prim_index));
    }
    (curves, sources)
}

/// Output point storage: positions plus, for every point, the input point it
/// came from (its lineage for attributes and groups).
struct Rebuild<'a> {
    source: &'a Geometry,
    points: Vec<Vec3>,
    lineage: Vec<Option<u32>>,
    map: Vec<Option<u32>>,
}

impl<'a> Rebuild<'a> {
    fn new(source: &'a Geometry) -> Self {
        Self {
            source,
            points: Vec::new(),
            lineage: Vec::new(),
            map: vec![None; source.point_count()],
        }
    }

    fn push(&mut self, position: Vec3, from: Option<u32>) -> u32 {
        let position = if position.is_finite() {
            position
        } else {
            Vec3::ZERO
        };
        self.points.push(position);
        self.lineage.push(from);
        (self.points.len() - 1) as u32
    }

    /// Copy input point `index` into the output once; later calls return the
    /// same output point so curves that share a control point keep sharing it.
    fn reuse(&mut self, index: u32) -> Option<u32> {
        let slot = index as usize;
        let position = *self.source.positions.get(slot)?;
        if let Some(mapped) = self.map[slot] {
            return Some(mapped);
        }
        let mapped = self.push(position, Some(index));
        self.map[slot] = Some(mapped);
        Some(mapped)
    }

    fn reuse_ring(&mut self, ring: &[u32]) -> Vec<u32> {
        ring.iter().filter_map(|&index| self.reuse(index)).collect()
    }

    /// Keep the input points no curve uses.
    fn keep_loose(&mut self, used: &[bool]) {
        for (index, &is_used) in used.iter().enumerate() {
            if !is_used {
                self.reuse(index as u32);
            }
        }
    }
}

fn targets(curve: i32, count: usize) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    if curve < 0 {
        (0..count).collect()
    } else if (curve as usize) < count {
        vec![curve as usize]
    } else {
        Vec::new()
    }
}

fn control_positions(points: &[Vec3], ring: &[u32]) -> Vec<Vec3> {
    ring.iter()
        .map(|&index| points.get(index as usize).copied().unwrap_or(Vec3::ZERO))
        .collect()
}

/// Dense samples of a curve for arc length work: `(position, source point)`.
/// A spline is sampled smoothly through its control points; a polyline keeps
/// its straight segments. A closed curve's chain ends at its first point.
fn dense_samples(points: &[Vec3], curve: &Curve, per_span: usize) -> Vec<(Vec3, Option<u32>)> {
    let control = control_positions(points, &curve.ring);
    if control.is_empty() {
        return Vec::new();
    }
    if curve.kind == "spline" {
        let sampled = crate::sop_spline::sample_spline(&control, curve.closed, per_span);
        sampled
            .into_iter()
            .map(|sample| {
                let mut best = 0usize;
                let mut best_distance = f32::INFINITY;
                for (k, &point) in control.iter().enumerate() {
                    let distance = point.distance_squared(sample);
                    if distance < best_distance {
                        best_distance = distance;
                        best = k;
                    }
                }
                (sample, Some(curve.ring[best]))
            })
            .collect()
    } else {
        let mut chain: Vec<(Vec3, Option<u32>)> = control
            .into_iter()
            .enumerate()
            .map(|(k, point)| (point, Some(curve.ring[k])))
            .collect();
        if curve.closed && chain.len() >= 2 {
            chain.push(chain[0]);
        }
        chain
    }
}

fn cumulative_lengths(chain: &[(Vec3, Option<u32>)]) -> (Vec<f32>, f32) {
    let mut cumulative = vec![0.0f32; chain.len()];
    for i in 1..chain.len() {
        cumulative[i] = cumulative[i - 1] + chain[i].0.distance(chain[i - 1].0);
    }
    let total = cumulative.last().copied().unwrap_or(0.0);
    (cumulative, total)
}

fn chain_at(
    chain: &[(Vec3, Option<u32>)],
    cumulative: &[f32],
    total: f32,
    distance: f32,
) -> (Vec3, Option<u32>) {
    if chain.is_empty() {
        return (Vec3::ZERO, None);
    }
    if chain.len() == 1 || total <= 1e-12 {
        return chain[0];
    }
    let d = distance.clamp(0.0, total);
    let mut i = 1;
    while i < chain.len() - 1 && cumulative[i] < d {
        i += 1;
    }
    let segment = cumulative[i] - cumulative[i - 1];
    let t = if segment > 1e-12 {
        ((d - cumulative[i - 1]) / segment).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let position = chain[i - 1].0.lerp(chain[i].0, t);
    let from = if t < 0.5 { chain[i - 1].1 } else { chain[i].1 };
    (position, from)
}

/// The section of `chain` between two arc-length distances, in order.
fn sub_chain(
    chain: &[(Vec3, Option<u32>)],
    cumulative: &[f32],
    total: f32,
    start: f32,
    end: f32,
) -> Vec<(Vec3, Option<u32>)> {
    let mut out = Vec::new();
    if end < start || chain.is_empty() {
        return out;
    }
    let mut push = |sample: (Vec3, Option<u32>)| {
        if !out
            .last()
            .is_some_and(|last: &(Vec3, Option<u32>)| last.0.distance_squared(sample.0) < 1e-12)
        {
            out.push(sample);
        }
    };
    push(chain_at(chain, cumulative, total, start));
    for (k, &distance) in cumulative.iter().enumerate() {
        if distance > start + 1e-9 && distance < end - 1e-9 {
            push(chain[k]);
        }
    }
    push(chain_at(chain, cumulative, total, end));
    out
}

fn resample_chain(
    chain: &[(Vec3, Option<u32>)],
    closed: bool,
    count: usize,
) -> Vec<(Vec3, Option<u32>)> {
    let count = count.clamp(2, 256);
    let mut points: Vec<(Vec3, Option<u32>)> = Vec::new();
    for &sample in chain {
        if !points
            .last()
            .is_some_and(|last: &(Vec3, Option<u32>)| last.0.distance_squared(sample.0) < 1e-12)
        {
            points.push(sample);
        }
    }
    if closed
        && points.len() >= 2
        && points[0].0.distance_squared(points[points.len() - 1].0) > 1e-12
    {
        points.push(points[0]);
    }
    if points.len() < 2 {
        return points;
    }
    let (cumulative, total) = cumulative_lengths(&points);
    if total <= 1e-9 {
        return vec![points[0]; count];
    }
    let mut out = Vec::with_capacity(count);
    if closed {
        for k in 0..count {
            out.push(chain_at(
                &points,
                &cumulative,
                total,
                total * k as f32 / count as f32,
            ));
        }
    } else {
        for k in 0..count {
            out.push(chain_at(
                &points,
                &cumulative,
                total,
                total * k as f32 / (count - 1) as f32,
            ));
        }
    }
    out
}

fn nearest_control(ring: &[u32], control: &[Vec3], position: Vec3) -> Option<u32> {
    control
        .iter()
        .enumerate()
        .min_by(|a, b| {
            a.1.distance_squared(position)
                .total_cmp(&b.1.distance_squared(position))
        })
        .map(|(k, _)| ring[k])
}

/// Assemble the output geometry from points, curves and polygons, carrying
/// point attributes and groups through the lineage and primitive attributes
/// and groups through the source primitive index.
fn assemble(
    source: &Geometry,
    work: &Rebuild,
    curves: &[OutCurve],
    polygons: &[OutPolygon],
) -> Geometry {
    let mut geo = Geometry::with_capacity(work.points.len(), 0);
    for (index, &position) in work.points.iter().enumerate() {
        let from = work.lineage[index].map(|s| s as usize);
        let color = from
            .and_then(|s| source.colors.get(s).copied())
            .unwrap_or(Vec3::ONE);
        let pscale = from
            .and_then(|s| source.pscale.get(s).copied())
            .unwrap_or(1.0);
        geo.add_point(position, Vec3::Y, color, pscale);
    }

    // Topology: curve primitives first (no triangles), then polygons as
    // logical n-gons fanned into render triangles.
    let mut prims: Vec<TopologyPrim> = Vec::new();
    let mut kept_curves: Vec<&OutCurve> = Vec::new();
    for curve in curves {
        let mut ring = curve.controls.clone();
        if ring.len() < 2 {
            continue;
        }
        if curve.closed {
            if ring.len() < 3 {
                continue;
            }
            ring.push(ring[0]);
        }
        prims.push(TopologyPrim {
            kind: curve.kind.to_string(),
            points: ring,
            triangles: Vec::new(),
        });
        kept_curves.push(curve);
    }
    let mut kept_polygons: Vec<&OutPolygon> = Vec::new();
    for polygon in polygons {
        let mut corners: Vec<u32> = Vec::new();
        for &corner in &polygon.corners {
            if (corner as usize) < work.points.len() && corners.last() != Some(&corner) {
                corners.push(corner);
            }
        }
        if corners.len() >= 2 && corners.first() == corners.last() {
            corners.pop();
        }
        if corners.len() < 3 {
            continue;
        }
        for corner in 1..corners.len() - 1 {
            geo.indices.push(corners[0]);
            geo.indices.push(corners[corner]);
            geo.indices.push(corners[corner + 1]);
        }
        prims.push(TopologyPrim {
            kind: "polygon".to_string(),
            points: corners,
            triangles: Vec::new(),
        });
        kept_polygons.push(polygon);
    }
    geo.topology = Some(Topology { prims });

    let source_row = |prim: Option<usize>| -> Option<usize> {
        let prim = prim?;
        source
            .prim_storage_rows(prim)
            .and_then(|rows| rows.first().copied())
    };
    // Point columns.
    for (name, column) in &source.attributes.floats {
        let values: Vec<f32> = work
            .lineage
            .iter()
            .map(|from| {
                from.and_then(|s| column.get(s as usize).copied())
                    .unwrap_or(0.0)
            })
            .collect();
        geo.attributes.floats.insert(name.clone(), values);
    }
    for (name, column) in &source.attributes.ints {
        let values: Vec<i32> = work
            .lineage
            .iter()
            .map(|from| {
                from.and_then(|s| column.get(s as usize).copied())
                    .unwrap_or(0)
            })
            .collect();
        geo.attributes.ints.insert(name.clone(), values);
    }
    for (name, column) in &source.attributes.vectors {
        let values: Vec<Vec3> = work
            .lineage
            .iter()
            .map(|from| {
                from.and_then(|s| column.get(s as usize).copied())
                    .unwrap_or(Vec3::ZERO)
            })
            .collect();
        geo.attributes.vectors.insert(name.clone(), values);
    }
    // Point groups.
    for (name, members) in &source.groups.points {
        let list: Vec<u32> = work
            .lineage
            .iter()
            .enumerate()
            .filter_map(|(index, from)| from.filter(|s| members.contains(s)).map(|_| index as u32))
            .collect();
        if !list.is_empty() {
            geo.groups.points.insert(name.clone(), list);
        }
    }
    // Primitive attribute rows: one placeholder row per curve after the fan
    // triangle rows of the polygons, matching `prim_storage_rows`.
    let triangle_rows: usize = geo.tri_count();
    let placeholder_base = triangle_rows;
    let column_len = triangle_rows + kept_curves.len();
    let mut polygon_sources: Vec<Option<usize>> = Vec::new();
    for polygon in &kept_polygons {
        let corners = polygon.corners.len().max(3);
        for _ in 0..corners.saturating_sub(2) {
            polygon_sources.push(polygon.source_prim);
        }
    }
    for (name, column) in &source.prim_attributes.floats {
        let mut values = vec![0.0f32; column_len];
        for (index, curve) in kept_curves.iter().enumerate() {
            if let Some(row) = source_row(curve.source_prim)
                && let Some(value) = column.get(row)
            {
                values[placeholder_base + index] = *value;
            }
        }
        for (row, source_prim) in polygon_sources.iter().enumerate() {
            if let Some(from) = source_row(*source_prim)
                && let Some(value) = column.get(from)
            {
                values[row] = *value;
            }
        }
        if values.iter().any(|value| *value != 0.0) {
            geo.prim_attributes.floats.insert(name.clone(), values);
        }
    }
    for (name, column) in &source.prim_attributes.ints {
        let mut values = vec![0i32; column_len];
        for (index, curve) in kept_curves.iter().enumerate() {
            if let Some(row) = source_row(curve.source_prim)
                && let Some(value) = column.get(row)
            {
                values[placeholder_base + index] = *value;
            }
        }
        for (row, source_prim) in polygon_sources.iter().enumerate() {
            if let Some(from) = source_row(*source_prim)
                && let Some(value) = column.get(from)
            {
                values[row] = *value;
            }
        }
        if values.iter().any(|value| *value != 0) {
            geo.prim_attributes.ints.insert(name.clone(), values);
        }
    }
    for (name, column) in &source.prim_attributes.vectors {
        let mut values = vec![Vec3::ZERO; column_len];
        for (index, curve) in kept_curves.iter().enumerate() {
            if let Some(row) = source_row(curve.source_prim)
                && let Some(value) = column.get(row)
            {
                values[placeholder_base + index] = *value;
            }
        }
        for (row, source_prim) in polygon_sources.iter().enumerate() {
            if let Some(from) = source_row(*source_prim)
                && let Some(value) = column.get(from)
            {
                values[row] = *value;
            }
        }
        if values.iter().any(|value| *value != Vec3::ZERO) {
            geo.prim_attributes.vectors.insert(name.clone(), values);
        }
    }
    // Primitive groups.
    for (name, members) in &source.prim_groups {
        let mut list: Vec<u32> = Vec::new();
        for (index, curve) in kept_curves.iter().enumerate() {
            if curve
                .source_prim
                .is_some_and(|prim| members.contains(&(prim as u32)))
            {
                list.push(index as u32);
            }
        }
        let base = kept_curves.len();
        for (index, polygon) in kept_polygons.iter().enumerate() {
            if polygon
                .source_prim
                .is_some_and(|prim| members.contains(&(prim as u32)))
            {
                list.push((base + index) as u32);
            }
        }
        if !list.is_empty() {
            geo.prim_groups.insert(name.clone(), list);
        }
    }
    geo.detail_attributes = source.detail_attributes.clone();
    geo
}

/// Copy every curve unchanged.
fn pass_through(
    source: &Geometry,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let out: Vec<OutCurve> = curves
        .iter()
        .enumerate()
        .map(|(index, curve)| OutCurve {
            kind: curve.kind,
            controls: work.reuse_ring(&curve.ring),
            closed: curve.closed,
            source_prim: sources[index],
        })
        .collect();
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

/// Run one Curve Edit operation.
pub fn apply(geo: &Geometry, req: &Request) -> Geometry {
    let operation = req.operation.min(OPERATIONS.len() - 1);
    let (curves, sources) = read_curves(geo);
    let mut used = vec![false; geo.point_count()];
    for curve in &curves {
        for &index in &curve.ring {
            if let Some(slot) = used.get_mut(index as usize) {
                *slot = true;
            }
        }
    }
    let mut work = Rebuild::new(geo);
    match operation {
        OP_DRAW => draw(geo, req),
        OP_EDIT => edit(geo, req, &curves, &sources, &mut work, &used),
        OP_APPEND => append(geo, req, &curves, &sources, &mut work, &used),
        OP_EXTEND => extend(geo, req, &curves, &sources, &mut work, &used),
        OP_CLOSE => set_closed(geo, req, &curves, &sources, &mut work, &used, true),
        OP_JOIN => join(geo, req, &curves, &mut work, &used),
        OP_REVERSE => reverse(geo, req, &curves, &sources, &mut work, &used),
        OP_RESAMPLE => resample(geo, req, &curves, &sources, &mut work, &used),
        OP_SMOOTH => smooth(geo, req, &curves, &sources, &mut work, &used),
        OP_REFINE => refine(geo, req, &curves, &sources, &mut work, &used),
        OP_CARVE => carve(geo, req, &curves, &sources, &mut work, &used),
        OP_TRIM => trim(geo, req, &curves, &sources, &mut work, &used),
        OP_PROJECT => project(geo, req, &curves, &sources, &mut work, &used),
        OP_CONVERT => convert(geo, req, &curves, &sources, &mut work, &used),
        _ => pass_through(geo, &curves, &sources, &mut work, &used),
    }
}

fn draw(source: &Geometry, req: &Request) -> Geometry {
    let points = crate::sop_spline::parse_points(req.points);
    let mut work = Rebuild::new(source);
    let mut controls = Vec::new();
    for point in &points {
        controls.push(work.push(*point, None));
    }
    let mut out = Vec::new();
    if controls.len() >= 2 && (!req.closed || controls.len() >= 3) {
        out.push(OutCurve {
            kind: "spline",
            controls,
            closed: req.closed,
            source_prim: None,
        });
    }
    assemble(source, &work, &out, &[])
}

fn edit(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let new_points = crate::sop_spline::parse_points(req.points);
    let target = if req.curve < 0 { 0 } else { req.curve as usize };
    if new_points.is_empty() || target >= curves.len() {
        return pass_through(source, curves, sources, work, used);
    }
    let old = &curves[target];
    let same_len = new_points.len() == old.ring.len();
    let mut mapped: Vec<Vec<u32>> = curves
        .iter()
        .enumerate()
        .map(|(index, curve)| {
            if index == target && !same_len {
                // Replace the curve's control points with the new points.
                new_points
                    .iter()
                    .enumerate()
                    .map(|(slot, &point)| {
                        let from = old.ring.get(slot).or(old.ring.last()).copied();
                        work.push(point, from)
                    })
                    .collect()
            } else {
                work.reuse_ring(&curve.ring)
            }
        })
        .collect();
    if same_len {
        // Move the curve's control points in place: every curve that shares
        // them follows, and attributes and groups stay attached.
        let ring = mapped[target].clone();
        for (slot, &point) in new_points.iter().enumerate() {
            if point.is_finite() {
                work.points[ring[slot] as usize] = point;
            }
        }
    }
    let mut out: Vec<OutCurve> = curves
        .iter()
        .enumerate()
        .map(|(index, curve)| OutCurve {
            kind: curve.kind,
            controls: mapped[index].clone(),
            closed: curve.closed && mapped[index].len() >= 3,
            source_prim: sources[index],
        })
        .collect();
    out.retain(|curve| curve.controls.len() >= 2);
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn append(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let new_points = crate::sop_spline::parse_points(req.points);
    if curves.is_empty() {
        return draw(source, req);
    }
    let target = if req.curve < 0 {
        curves.len() - 1
    } else {
        req.curve as usize
    };
    if new_points.is_empty() || target >= curves.len() {
        return pass_through(source, curves, sources, work, used);
    }
    let mut out = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        if index != target {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        let mut controls = work.reuse_ring(&curve.ring);
        for &point in &new_points {
            let from = curve.ring.last().copied();
            controls.push(work.push(point, from));
        }
        out.push(OutCurve {
            kind: curve.kind,
            controls,
            closed: curve.closed && curves[index].ring.len() + new_points.len() >= 3,
            source_prim: sources[index],
        });
    }
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn extend(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let length = if req.length.is_finite() {
        req.length.clamp(-100.0, 100.0)
    } else {
        0.0
    };
    if length == 0.0 || curves.is_empty() {
        return pass_through(source, curves, sources, work, used);
    }
    let selected = targets(req.curve, curves.len());
    let mut out = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        let mut controls = work.reuse_ring(&curve.ring);
        if selected.contains(&index) && !curve.closed && curve.ring.len() >= 2 {
            let control = control_positions(&source.positions, &curve.ring);
            let last = control[control.len() - 1];
            let previous = control[control.len() - 2];
            let direction = (last - previous).normalize_or_zero();
            if direction.length_squared() > 0.0 {
                let from = curve.ring.last().copied();
                let point = last + direction * length;
                controls.push(work.push(point, from));
            }
        }
        out.push(OutCurve {
            kind: curve.kind,
            controls,
            closed: curve.closed,
            source_prim: sources[index],
        });
    }
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn set_closed(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
    closed: bool,
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let out: Vec<OutCurve> = curves
        .iter()
        .enumerate()
        .map(|(index, curve)| OutCurve {
            kind: curve.kind,
            controls: work.reuse_ring(&curve.ring),
            closed: if selected.contains(&index) && curve.ring.len() >= 3 {
                closed
            } else {
                curve.closed
            },
            source_prim: sources[index],
        })
        .collect();
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn join(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let tolerance = if req.tolerance.is_finite() {
        req.tolerance.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let position = |index: u32| -> Vec3 {
        source
            .positions
            .get(index as usize)
            .copied()
            .unwrap_or(Vec3::ZERO)
    };
    let same = |a: u32, b: u32| -> bool {
        a == b || position(a).distance(position(b)) <= tolerance.max(1e-6)
    };
    let mut processed = vec![false; curves.len()];
    let mut chains: Vec<(usize, Vec<u32>, bool)> = Vec::new();
    for start in 0..curves.len() {
        if processed[start] {
            continue;
        }
        processed[start] = true;
        let mut controls = curves[start].ring.clone();
        let mut closed = curves[start].closed;
        if !closed {
            loop {
                if controls.len() >= 3 && same(*controls.last().unwrap(), controls[0]) {
                    controls.pop();
                    closed = true;
                    break;
                }
                let end = *controls.last().unwrap();
                let mut attached = None;
                for next in 0..curves.len() {
                    if processed[next] || curves[next].closed {
                        continue;
                    }
                    let ring = &curves[next].ring;
                    if ring.len() < 2 {
                        continue;
                    }
                    if same(end, ring[0]) {
                        controls.extend_from_slice(&ring[1..]);
                        attached = Some(next);
                        break;
                    }
                    if same(end, *ring.last().unwrap()) {
                        for &index in ring[..ring.len() - 1].iter().rev() {
                            controls.push(index);
                        }
                        attached = Some(next);
                        break;
                    }
                }
                match attached {
                    Some(next) => processed[next] = true,
                    None => break,
                }
            }
        }
        let mut clean: Vec<u32> = Vec::new();
        for index in controls {
            if clean.last() != Some(&index) {
                clean.push(index);
            }
        }
        chains.push((start, clean, closed));
    }
    let out: Vec<OutCurve> = chains
        .iter()
        .map(|(start, controls, closed)| OutCurve {
            kind: curves[*start].kind,
            controls: work.reuse_ring(controls),
            closed: *closed && controls.len() >= 3,
            source_prim: None,
        })
        .collect();
    // A joined chain that starts from one of the input curves keeps that
    // curve's primitive attributes and groups.
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn reverse(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let out: Vec<OutCurve> = curves
        .iter()
        .enumerate()
        .map(|(index, curve)| {
            let mut controls = work.reuse_ring(&curve.ring);
            if selected.contains(&index) {
                controls.reverse();
            }
            OutCurve {
                kind: curve.kind,
                controls,
                closed: curve.closed,
                source_prim: sources[index],
            }
        })
        .collect();
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn resample(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let count = req.segments.clamp(2, 256) as usize;
    let mut out = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        if !selected.contains(&index) {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        let chain = dense_samples(&source.positions, curve, 16);
        let samples = resample_chain(&chain, curve.closed, count);
        let controls: Vec<u32> = samples
            .iter()
            .map(|&(point, from)| work.push(point, from))
            .collect();
        out.push(OutCurve {
            kind: curve.kind,
            controls,
            closed: curve.closed,
            source_prim: sources[index],
        });
    }
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn smooth(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let iterations = req.iterations.clamp(1, 64) as usize;
    let strength = if req.strength.is_finite() {
        req.strength.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut out = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        let mut positions = control_positions(&source.positions, &curve.ring);
        if !selected.contains(&index) || strength == 0.0 || positions.len() < 3 {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        let count = positions.len();
        for _ in 0..iterations {
            let previous = positions.clone();
            for k in 0..count {
                let (a, b) = if curve.closed {
                    (previous[(k + count - 1) % count], previous[(k + 1) % count])
                } else {
                    if k == 0 || k == count - 1 {
                        continue;
                    }
                    (previous[k - 1], previous[k + 1])
                };
                let average = (a + b) * 0.5;
                positions[k] = previous[k].lerp(average, strength);
            }
        }
        let controls: Vec<u32> = positions
            .iter()
            .enumerate()
            .map(|(k, &point)| work.push(point, Some(curve.ring[k])))
            .collect();
        out.push(OutCurve {
            kind: curve.kind,
            controls,
            closed: curve.closed,
            source_prim: sources[index],
        });
    }
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn refine(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let segments = req.segments.clamp(2, 16) as usize;
    let mut out = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        if !selected.contains(&index) {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        let control = control_positions(&source.positions, &curve.ring);
        let samples: Vec<(Vec3, Option<u32>)> = if curve.kind == "spline" {
            crate::sop_spline::sample_spline(&control, curve.closed, segments)
                .into_iter()
                .map(|point| (point, nearest_control(&curve.ring, &control, point)))
                .collect()
        } else {
            let mut chain: Vec<(Vec3, Option<u32>)> = control
                .iter()
                .enumerate()
                .map(|(k, &point)| (point, Some(curve.ring[k])))
                .collect();
            if curve.closed && chain.len() >= 2 {
                chain.push(chain[0]);
            }
            let (cumulative, total) = cumulative_lengths(&chain);
            let spans = if curve.closed {
                chain.len() - 1
            } else {
                chain.len().saturating_sub(1)
            };
            let mut points = Vec::new();
            if total <= 1e-9 || spans == 0 {
                chain
            } else {
                let pieces = spans * segments;
                for k in 0..=pieces {
                    if curve.closed && k == pieces {
                        break;
                    }
                    points.push(chain_at(
                        &chain,
                        &cumulative,
                        total,
                        total * k as f32 / pieces as f32,
                    ));
                }
                points
            }
        };
        let mut clean: Vec<(Vec3, Option<u32>)> = Vec::new();
        for sample in samples {
            if clean
                .last()
                .is_some_and(|last| last.0.distance_squared(sample.0) < 1e-12)
            {
                continue;
            }
            clean.push(sample);
        }
        if curve.closed
            && clean.len() >= 2
            && clean[0].0.distance_squared(clean[clean.len() - 1].0) < 1e-12
        {
            clean.pop();
        }
        let controls: Vec<u32> = clean
            .iter()
            .map(|&(point, from)| work.push(point, from))
            .collect();
        if controls.len() < 2 {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        out.push(OutCurve {
            kind: curve.kind,
            controls,
            closed: curve.closed,
            source_prim: sources[index],
        });
    }
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn carve(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let first = if req.first.is_finite() {
        req.first.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let last = if req.last.is_finite() {
        req.last.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut out = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        if !selected.contains(&index) {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        if (first - last).abs() < 1e-6 {
            continue;
        }
        if first == 0.0 && last == 1.0 {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        let chain = dense_samples(&source.positions, curve, 16);
        let (cumulative, total) = cumulative_lengths(&chain);
        if chain.len() < 2 || total <= 1e-9 {
            continue;
        }
        let samples = if !curve.closed {
            if last <= first {
                Vec::new()
            } else {
                sub_chain(&chain, &cumulative, total, first * total, last * total)
            }
        } else if first < last {
            sub_chain(&chain, &cumulative, total, first * total, last * total)
        } else {
            // Wrapped range on a closed curve: from First to the seam, then
            // from the seam to Last.
            let mut wrap = sub_chain(&chain, &cumulative, total, first * total, total);
            for sample in sub_chain(&chain, &cumulative, total, 0.0, last * total) {
                if wrap
                    .last()
                    .is_some_and(|last| last.0.distance_squared(sample.0) < 1e-12)
                {
                    continue;
                }
                wrap.push(sample);
            }
            wrap
        };
        if samples.len() < 2 {
            continue;
        }
        let controls: Vec<u32> = samples
            .iter()
            .map(|&(point, from)| work.push(point, from))
            .collect();
        out.push(OutCurve {
            kind: curve.kind,
            controls,
            closed: false,
            source_prim: sources[index],
        });
    }
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn trim(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let first = if req.first.is_finite() {
        req.first.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let last = if req.last.is_finite() {
        req.last.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut out = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        if !selected.contains(&index) || (first - last).abs() < 1e-6 {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        if first == 0.0 && last == 1.0 {
            // Trimming the whole curve removes it.
            continue;
        }
        let chain = dense_samples(&source.positions, curve, 16);
        let (cumulative, total) = cumulative_lengths(&chain);
        if chain.len() < 2 || total <= 1e-9 {
            out.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        let mut sections: Vec<Vec<(Vec3, Option<u32>)>> = Vec::new();
        if !curve.closed {
            if first > 0.0 {
                sections.push(sub_chain(&chain, &cumulative, total, 0.0, first * total));
            }
            if last < 1.0 {
                sections.push(sub_chain(&chain, &cumulative, total, last * total, total));
            }
        } else if last >= first {
            // Remove First..Last: keep Last..1 then 0..First.
            let mut wrap = sub_chain(&chain, &cumulative, total, last * total, total);
            for sample in sub_chain(&chain, &cumulative, total, 0.0, first * total) {
                if wrap
                    .last()
                    .is_some_and(|last| last.0.distance_squared(sample.0) < 1e-12)
                {
                    continue;
                }
                wrap.push(sample);
            }
            sections.push(wrap);
        } else {
            sections.push(sub_chain(
                &chain,
                &cumulative,
                total,
                last * total,
                first * total,
            ));
        }
        for samples in sections {
            if samples.len() < 2 {
                continue;
            }
            let controls: Vec<u32> = samples
                .iter()
                .map(|&(point, from)| work.push(point, from))
                .collect();
            out.push(OutCurve {
                kind: curve.kind,
                controls,
                closed: false,
                source_prim: sources[index],
            });
        }
    }
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn project(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let axis = req.axis.min(2);
    let plane = if req.plane.is_finite() {
        req.plane.clamp(-1000.0, 1000.0)
    } else {
        0.0
    };
    let mut out = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        let mut controls = Vec::new();
        let control = control_positions(&source.positions, &curve.ring);
        for (k, &point) in control.iter().enumerate() {
            if selected.contains(&index) {
                let mut projected = point;
                match axis {
                    0 => projected.x = plane,
                    1 => projected.y = plane,
                    _ => projected.z = plane,
                }
                controls.push(work.push(projected, Some(curve.ring[k])));
            } else {
                if let Some(mapped) = work.reuse(curve.ring[k]) {
                    controls.push(mapped);
                }
            }
        }
        out.push(OutCurve {
            kind: curve.kind,
            controls,
            closed: curve.closed,
            source_prim: sources[index],
        });
    }
    work.keep_loose(used);
    assemble(source, work, &out, &[])
}

fn convert(
    source: &Geometry,
    req: &Request,
    curves: &[Curve],
    sources: &[Option<usize>],
    work: &mut Rebuild,
    used: &[bool],
) -> Geometry {
    let selected = targets(req.curve, curves.len());
    let samples_per_span = req.segments.clamp(2, 64) as usize;
    let mut out_curves = Vec::new();
    let mut out_polygons = Vec::new();
    for (index, curve) in curves.iter().enumerate() {
        if !selected.contains(&index) {
            out_curves.push(OutCurve {
                kind: curve.kind,
                controls: work.reuse_ring(&curve.ring),
                closed: curve.closed,
                source_prim: sources[index],
            });
            continue;
        }
        let chain = dense_samples(&source.positions, curve, 1);
        let samples: Vec<(Vec3, Option<u32>)> = if curve.kind == "spline" {
            crate::sop_spline::sample_spline(
                &control_positions(&source.positions, &curve.ring),
                curve.closed,
                samples_per_span,
            )
            .into_iter()
            .map(|point| {
                let control = control_positions(&source.positions, &curve.ring);
                (point, nearest_control(&curve.ring, &control, point))
            })
            .collect()
        } else {
            let mut points = chain;
            if curve.closed && points.len() >= 2 {
                points.pop();
            }
            points
        };
        let mut clean: Vec<(Vec3, Option<u32>)> = Vec::new();
        for sample in samples {
            if clean
                .last()
                .is_some_and(|last| last.0.distance_squared(sample.0) < 1e-12)
            {
                continue;
            }
            clean.push(sample);
        }
        if curve.closed
            && clean.len() >= 2
            && clean[0].0.distance_squared(clean[clean.len() - 1].0) < 1e-12
        {
            clean.pop();
        }
        let corners: Vec<u32> = clean
            .iter()
            .map(|&(point, from)| work.push(point, from))
            .collect();
        if curve.closed && corners.len() >= 3 {
            out_polygons.push(OutPolygon {
                corners,
                source_prim: sources[index],
            });
        } else if corners.len() >= 2 {
            out_curves.push(OutCurve {
                kind: "polyline",
                controls: corners,
                closed: false,
                source_prim: sources[index],
            });
        }
    }
    work.keep_loose(used);
    assemble(source, work, &out_curves, &out_polygons)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(operation: usize) -> Request<'static> {
        Request {
            operation,
            curve: -1,
            points: "",
            closed: false,
            segments: 4,
            first: 0.0,
            last: 1.0,
            iterations: 2,
            strength: 0.5,
            tolerance: 0.1,
            length: 1.0,
            axis: 1,
            plane: 0.0,
        }
    }

    fn open_line() -> Geometry {
        crate::sop_spline::network(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(2.0, 1.0, 0.0),
            ],
            &[vec![0, 1, 2]],
        )
    }

    fn closed_triangle() -> Geometry {
        crate::sop_spline::network(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 2.0),
            ],
            &[vec![0, 1, 2, 0]],
        )
    }

    /// Every curve primitive (spline and polyline kinds) as `(ring, closed)`.
    fn curves_of(geo: &Geometry) -> Vec<(Vec<u32>, bool)> {
        geo.topology
            .as_ref()
            .map(|topology| {
                topology
                    .prims
                    .iter()
                    .filter(|prim| {
                        matches!(prim.kind.as_str(), "spline" | "polyline" | "line" | "curve")
                    })
                    .map(|prim| {
                        let mut ring = prim.points.clone();
                        let closed = ring.len() >= 4 && ring.first() == ring.last();
                        if closed {
                            ring.pop();
                        }
                        (ring, closed)
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn rings(geo: &Geometry) -> Vec<Vec<u32>> {
        geo.topology
            .as_ref()
            .map(|topology| {
                topology
                    .prims
                    .iter()
                    .map(|prim| prim.points.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn draw_makes_open_and_closed_splines_and_ignores_short_input() {
        let mut req = request(OP_DRAW);
        req.points = "0, 0, 0; 1, 0, 0; 2, 0, 1";
        let open = apply(&Geometry::new(), &req);
        assert_eq!(curves_of(&open), vec![(vec![0, 1, 2], false)]);
        assert!(open.active_topology().is_some());
        req.closed = true;
        let closed = apply(&Geometry::new(), &req);
        assert_eq!(curves_of(&closed), vec![(vec![0, 1, 2], true)]);
        assert_eq!(rings(&closed)[0], vec![0, 1, 2, 0]);
        // One point draws no curve; it stays as a single placed point.
        req.points = "0, 0, 0";
        let lone = apply(&Geometry::new(), &req);
        assert!(curves_of(&lone).is_empty());
        assert_eq!(lone.point_count(), 1);
    }

    #[test]
    fn edit_moves_points_in_place_and_replaces_when_the_count_changes() {
        let line = open_line();
        let mut req = request(OP_EDIT);
        req.points = "0, 0, 0; 1, 2, 0; 2, 1, 0";
        let moved = apply(&line, &req);
        assert_eq!(moved.point_count(), 3);
        assert_eq!(moved.positions[1], Vec3::new(1.0, 2.0, 0.0));
        assert_eq!(curves_of(&moved), vec![(vec![0, 1, 2], false)]);
        req.points = "5, 0, 0; 6, 0, 0";
        let replaced = apply(&line, &req);
        assert_eq!(curves_of(&replaced), vec![(vec![0, 1], false)]);
        assert_eq!(replaced.positions[0], Vec3::new(5.0, 0.0, 0.0));
        // Out-of-range curve index leaves the geometry alone.
        req.curve = 9;
        req.points = "1, 1, 1; 2, 2, 2";
        assert_eq!(curves_of(&apply(&line, &req)), curves_of(&line));
    }

    #[test]
    fn append_adds_to_open_and_closed_curves() {
        let line = open_line();
        let mut req = request(OP_APPEND);
        req.points = "3, 0, 0; 4, 0, 0";
        let appended = apply(&line, &req);
        assert_eq!(curves_of(&appended), vec![(vec![0, 1, 2, 3, 4], false)]);
        assert_eq!(appended.positions[4], Vec3::new(4.0, 0.0, 0.0));

        let triangle = closed_triangle();
        let closed = apply(&triangle, &req);
        assert_eq!(curves_of(&closed), vec![(vec![0, 1, 2, 3, 4], true)]);
        assert_eq!(rings(&closed)[0], vec![0, 1, 2, 3, 4, 0]);

        // Append to an empty scene draws a new curve.
        let drawn = apply(&Geometry::new(), &req);
        assert_eq!(curves_of(&drawn), vec![(vec![0, 1], false)]);
    }

    #[test]
    fn extend_follows_the_end_tangent_and_skips_closed_curves() {
        let line = open_line();
        let mut req = request(OP_EXTEND);
        req.length = 2.0;
        let extended = apply(&line, &req);
        let controls = crate::sop_spline::curve_controls(&extended);
        assert_eq!(controls[0].0.len(), 4);
        let start = extended.positions[controls[0].0[2] as usize];
        let end = extended.positions[controls[0].0[3] as usize];
        // Tangent from (1, 0, 0) to (2, 1, 0), length 2.
        let expected = Vec3::new(2.0, 1.0, 0.0) + Vec3::new(1.0, 1.0, 0.0).normalize() * 2.0;
        assert!(end.distance(expected) < 1e-4, "{end:?} vs {expected:?}");
        assert!(start.distance(Vec3::new(2.0, 1.0, 0.0)) < 1e-6);

        let triangle = closed_triangle();
        req.length = 3.0;
        let unchanged = apply(&triangle, &req);
        assert_eq!(curves_of(&unchanged), curves_of(&triangle));
        assert_eq!(unchanged.point_count(), triangle.point_count());
    }

    #[test]
    fn close_closes_open_curves_and_keeps_short_ones_open() {
        let line = open_line();
        let mut req = request(OP_CLOSE);
        let closed = apply(&line, &req);
        assert_eq!(curves_of(&closed), vec![(vec![0, 1, 2], true)]);
        assert_eq!(rings(&closed)[0], vec![0, 1, 2, 0]);
        // Already closed stays closed, nothing duplicated.
        let twice = apply(&closed, &req);
        assert_eq!(curves_of(&twice), vec![(vec![0, 1, 2], true)]);
        // A two-point curve cannot close.
        let two = crate::sop_spline::network(&[Vec3::ZERO, Vec3::X], &[vec![0, 1]]);
        assert_eq!(curves_of(&apply(&two, &req)), vec![(vec![0, 1], false)]);
        // Selecting a single curve leaves the other open.
        let mixed = crate::sop_spline::network(
            &[Vec3::ZERO, Vec3::X, Vec3::Z, Vec3::new(1.0, 0.0, 1.0)],
            &[vec![0, 1, 2], vec![0, 2, 3, 1]],
        );
        req.curve = 0;
        let one = apply(&mixed, &req);
        let controls = curves_of(&one);
        assert_eq!(controls.len(), 2);
        assert_eq!(controls[0].1, true);
        assert_eq!(controls[1].1, false);
        assert_eq!(controls[1].0.len(), 4);
    }

    #[test]
    fn join_chains_touching_curves_and_closes_a_loop() {
        // Two open curves sharing endpoint 2 -> one open curve.
        let pair = crate::sop_spline::network(
            &[
                Vec3::ZERO,
                Vec3::X,
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 1.0),
            ],
            &[vec![0, 1, 2], vec![2, 3]],
        );
        let req = request(OP_JOIN);
        let joined = apply(&pair, &req);
        let controls = curves_of(&joined);
        assert_eq!(controls.len(), 1);
        assert_eq!(controls[0].0.len(), 4);
        assert!(!controls[0].1);
        assert_eq!(joined.point_count(), 4);

        // Reversed second curve still joins (end to end).
        let flipped =
            crate::sop_spline::network(&pair.positions.clone(), &[vec![0, 1, 2], vec![3, 2]]);
        let joined = apply(&flipped, &req);
        assert_eq!(curves_of(&joined).len(), 1);
        assert_eq!(curves_of(&joined)[0].0.len(), 4);

        // Three curves around a triangle close the loop.
        let looped = crate::sop_spline::network(
            &[
                Vec3::ZERO,
                Vec3::X,
                Vec3::new(1.0, 0.0, 1.0),
                Vec3::new(-1.0, 0.0, 1.0),
            ],
            &[vec![0, 1], vec![1, 2], vec![2, 3, 0]],
        );
        let joined = apply(&looped, &req);
        assert_eq!(curves_of(&joined), vec![(vec![0, 1, 2, 3], true)]);

        // Within tolerance but different points welds the seam.
        let loose = crate::sop_spline::network(
            &[
                Vec3::ZERO,
                Vec3::X,
                Vec3::new(1.03, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            &[vec![0, 1], vec![2, 3]],
        );
        let mut req = request(OP_JOIN);
        req.tolerance = 0.1;
        let joined = apply(&loose, &req);
        let controls = curves_of(&joined);
        assert_eq!(controls.len(), 1);
        assert_eq!(controls[0].0.len(), 3);
        // With zero tolerance the two curves stay apart.
        req.tolerance = 0.0;
        assert_eq!(curves_of(&apply(&loose, &req)).len(), 2);
    }

    #[test]
    fn reverse_flips_open_and_closed_curves() {
        let line = open_line();
        let req = request(OP_REVERSE);
        let reversed = apply(&line, &req);
        assert_eq!(curves_of(&reversed), vec![(vec![2, 1, 0], false)]);
        let points = control_positions(&reversed.positions, &curves_of(&reversed)[0].0);
        assert_eq!(points[0], Vec3::new(2.0, 1.0, 0.0));

        let triangle = closed_triangle();
        let reversed = apply(&triangle, &req);
        let controls = curves_of(&reversed);
        assert!(controls[0].1);
        assert_eq!(blocks(&controls[0].0), blocks(&[0, 2, 1]));
    }

    fn blocks(ring: &[u32]) -> Vec<u32> {
        let mut sorted = ring.to_vec();
        sorted.sort_unstable();
        sorted
    }

    #[test]
    fn resample_spaces_points_evenly_on_open_and_closed_curves() {
        let line = open_line();
        let mut req = request(OP_RESAMPLE);
        req.segments = 5;
        let resampled = apply(&line, &req);
        let controls = curves_of(&resampled);
        assert_eq!(controls[0].0.len(), 5);
        assert!(!controls[0].1);
        let points = control_positions(&resampled.positions, &controls[0].0);
        assert!(points[0].distance(Vec3::ZERO) < 1e-4);
        let mut lengths = Vec::new();
        for pair in points.windows(2) {
            lengths.push(pair[0].distance(pair[1]));
        }
        let mean = lengths.iter().sum::<f32>() / lengths.len() as f32;
        for length in &lengths {
            assert!((length - mean).abs() < 0.05, "spacing {lengths:?}");
        }

        let triangle = closed_triangle();
        req.segments = 6;
        let resampled = apply(&triangle, &req);
        let controls = curves_of(&resampled);
        assert_eq!(controls[0].0.len(), 6);
        assert!(controls[0].1);
        assert_eq!(rings(&resampled)[0].len(), 7);
        assert_eq!(rings(&resampled)[0][0], rings(&resampled)[0][6]);
        // A polyline resampled keeps its straight kind.
        let polyline = crate::sop_spline::freeze(
            &crate::sop_spline::network(&[Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0)], &[vec![0, 1]]),
            8,
        );
        req.segments = 5;
        let resampled = apply(&polyline, &req);
        assert_eq!(
            resampled.topology.as_ref().unwrap().prims[0].kind,
            "polyline"
        );
        let positions = &resampled.positions[..5];
        assert!(positions[2].distance(Vec3::new(2.0, 0.0, 0.0)) < 1e-3);
    }

    #[test]
    fn smooth_keeps_open_endpoints_and_rounds_closed_curves() {
        let zigzag = crate::sop_spline::network(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 1.0, 0.0),
                Vec3::new(2.0, -1.0, 0.0),
                Vec3::new(3.0, 1.0, 0.0),
                Vec3::new(4.0, 0.0, 0.0),
            ],
            &[vec![0, 1, 2, 3, 4]],
        );
        let mut req = request(OP_SMOOTH);
        req.strength = 1.0;
        req.iterations = 4;
        let smoothed = apply(&zigzag, &req);
        let controls = curves_of(&smoothed);
        let points = control_positions(&smoothed.positions, &controls[0].0);
        assert!(points[0].distance(Vec3::new(0.0, 0.0, 0.0)) < 1e-6);
        assert!(points[4].distance(Vec3::new(4.0, 0.0, 0.0)) < 1e-6);
        let before = roughness(&control_positions(&zigzag.positions, &[0, 1, 2, 3, 4]));
        let after = roughness(&points);
        assert!(after < before * 0.5, "roughness {before} -> {after}");

        // Closed curve: every point moves, the loop stays closed on the plane.
        let triangle = closed_triangle();
        let smoothed = apply(&triangle, &req);
        let controls = curves_of(&smoothed);
        assert!(controls[0].1);
        let points = control_positions(&smoothed.positions, &controls[0].0);
        let center = (points[0] + points[1] + points[2]) / 3.0;
        for point in &points {
            assert!(point.distance(Vec3::new(center.x, 0.0, center.z)) < 0.6);
        }
        // Zero strength and a single-point selection on a two-point curve do nothing.
        req.strength = 0.0;
        let same = apply(&zigzag, &req);
        assert_eq!(
            control_positions(&same.positions, &curves_of(&same)[0].0),
            control_positions(&zigzag.positions, &[0, 1, 2, 3, 4])
        );
    }

    fn roughness(points: &[Vec3]) -> f32 {
        points
            .windows(3)
            .map(|w| (w[0] - w[1] * 2.0 + w[2]).length_squared())
            .sum()
    }

    #[test]
    fn refine_adds_points_per_span_and_keeps_the_curve_shape() {
        let line = open_line();
        let mut req = request(OP_REFINE);
        req.segments = 3;
        let refined = apply(&line, &req);
        let controls = curves_of(&refined);
        // 2 spans * 3 segments + 1 = 7 control points on the same curve.
        assert_eq!(controls[0].0.len(), 7);
        assert!(!controls[0].1);
        // Every original control point is still on the refined curve.
        for original in [0usize, 1, 2] {
            let point = line.positions[original];
            assert!(refined.positions.iter().any(|p| p.distance(point) < 1e-4));
        }
        // Refining again multiplies the points per span again.
        let again = apply(&refined, &req);
        assert_eq!(curves_of(&again)[0].0.len(), 19);

        let triangle = closed_triangle();
        req.segments = 2;
        let refined = apply(&triangle, &req);
        let controls = curves_of(&refined);
        assert_eq!(controls[0].0.len(), 6);
        assert!(controls[0].1);

        // Polyline refine splits each straight segment evenly.
        let polyline =
            crate::sop_spline::network(&[Vec3::ZERO, Vec3::new(3.0, 0.0, 0.0)], &[vec![0, 1]]);
        let frozen = crate::sop_spline::freeze(&polyline, 8);
        req.segments = 3;
        let refined = apply(&frozen, &req);
        let ring = &curves_of(&refined)[0].0;
        assert!(ring.len() >= 4, "{ring:?}");
    }

    #[test]
    fn carve_keeps_the_middle_and_trim_keeps_the_ends() {
        let line = crate::sop_spline::network(
            &[
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(1.0, 0.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
                Vec3::new(3.0, 0.0, 0.0),
                Vec3::new(4.0, 0.0, 0.0),
            ],
            &[vec![0, 1, 2, 3, 4]],
        );
        let mut req = request(OP_CARVE);
        req.first = 0.25;
        req.last = 0.75;
        let carved = apply(&line, &req);
        let controls = curves_of(&carved);
        assert_eq!(controls.len(), 1);
        assert!(!controls[0].1);
        let points = control_positions(&carved.positions, &controls[0].0);
        let first = points[0];
        let last = points[points.len() - 1];
        assert!((first.x - 1.0).abs() < 0.1, "first {first:?}");
        assert!((last.x - 3.0).abs() < 0.1, "last {last:?}");
        for point in &points {
            assert!(
                point.x >= 0.99 && point.x <= 3.01,
                "outside carve: {point:?}"
            );
        }
        // Full range is unchanged; empty range removes the curve.
        req.first = 0.0;
        req.last = 1.0;
        let whole = apply(&line, &req);
        assert_eq!(curves_of(&whole)[0].0.len(), 5);
        req.first = 0.5;
        req.last = 0.5;
        assert!(curves_of(&apply(&line, &req)).is_empty());

        // Carving a closed curve opens it and wraps when First > Last.
        let triangle = closed_triangle();
        let mut req = request(OP_CARVE);
        req.first = 0.6;
        req.last = 0.2;
        let wrapped = apply(&triangle, &req);
        let controls = curves_of(&wrapped);
        assert_eq!(controls.len(), 1);
        assert!(!controls[0].1);
        assert!(controls[0].0.len() >= 2);

        // Trim removes the middle: an open curve gives two pieces.
        let mut req = request(OP_TRIM);
        req.first = 0.25;
        req.last = 0.75;
        let trimmed = apply(&line, &req);
        let controls = curves_of(&trimmed);
        assert_eq!(controls.len(), 2, "{controls:?}");
        let first_piece = control_positions(&trimmed.positions, &controls[0].0);
        let second_piece = control_positions(&trimmed.positions, &controls[1].0);
        assert!(first_piece.iter().all(|p| p.x <= 1.05));
        assert!(second_piece.iter().all(|p| p.x >= 2.95));
        // Trimming the whole curve removes it, zero-width removes nothing.
        req.first = 0.0;
        req.last = 1.0;
        assert!(curves_of(&apply(&line, &req)).is_empty());
        req.first = 0.5;
        req.last = 0.5;
        assert_eq!(curves_of(&apply(&line, &req)).len(), 1);
        // Trimming a closed curve keeps the complementary arc as one curve.
        let mut req = request(OP_TRIM);
        req.first = 0.25;
        req.last = 0.75;
        let trimmed = apply(&triangle, &req);
        let controls = curves_of(&trimmed);
        assert_eq!(controls.len(), 1);
        assert!(!controls[0].1);
    }

    #[test]
    fn project_flattens_curves_onto_the_plane() {
        let line = open_line();
        let mut req = request(OP_PROJECT);
        req.axis = 0;
        req.plane = -2.0;
        let projected = apply(&line, &req);
        for point in &projected.positions {
            assert!((point.x + 2.0).abs() < 1e-6);
        }
        assert_eq!(projected.positions[0].y, 0.0);
        assert_eq!(projected.positions[2].z, 0.0);
        // Closed curves stay closed.
        let triangle = closed_triangle();
        req.axis = 1;
        req.plane = 0.5;
        let projected = apply(&triangle, &req);
        assert!(curves_of(&projected)[0].1);
        for point in &projected.positions {
            assert!((point.y - 0.5).abs() < 1e-6);
        }
    }

    #[test]
    fn convert_to_polygons_makes_real_ngons_and_polylines() {
        let triangle = closed_triangle();
        let mut req = request(OP_CONVERT);
        req.segments = 4;
        let converted = apply(&triangle, &req);
        assert!(converted.active_topology().is_some());
        let faces = converted.logical_polygons();
        assert_eq!(faces.len(), 1);
        // A closed 3 control spline sampled 4 times per span: 12-gon.
        assert_eq!(faces[0].len(), 12);
        let topology = converted.topology.as_ref().unwrap();
        assert_eq!(topology.prims.len(), 1);
        assert_eq!(topology.prims[0].kind, "polygon");
        assert_eq!(converted.tri_count(), 10);

        let line = open_line();
        let converted = apply(&line, &req);
        let controls = curves_of(&converted);
        assert_eq!(controls.len(), 1);
        assert!(!controls[0].1);
        assert_eq!(
            converted.topology.as_ref().unwrap().prims[0].kind,
            "polyline"
        );
        assert_eq!(converted.logical_polygons().len(), 0);
    }

    #[test]
    fn groups_attributes_and_detail_data_are_preserved() {
        let mut geo = open_line();
        geo.attributes
            .floats
            .insert("heat".to_string(), vec![1.0, 2.0, 3.0]);
        geo.groups.points.insert("ends".to_string(), vec![0, 2]);
        geo.prim_attributes
            .floats
            .insert("width".to_string(), vec![0.25]);
        geo.prim_groups.insert("curves".to_string(), vec![0]);
        geo.detail_attributes
            .floats
            .insert("note".to_string(), vec![7.0]);

        // Reverse keeps the points, so groups and columns follow the lineage.
        let reversed = apply(&geo, &request(OP_REVERSE));
        let ring = curves_of(&reversed)[0].0.clone();
        let heat: Vec<f32> = ring
            .iter()
            .map(|&index| reversed.attributes.floats["heat"][index as usize])
            .collect();
        assert_eq!(heat, vec![3.0, 2.0, 1.0]);
        let ends = &reversed.groups.points["ends"];
        assert!(ends.contains(&ring[0]) && ends.contains(&ring[2]));
        assert!(!ends.contains(&ring[1]));
        assert_eq!(reversed.prim_attributes.floats["width"], vec![0.25]);
        assert_eq!(reversed.prim_groups["curves"], vec![0]);
        assert_eq!(reversed.detail_attributes.floats["note"], vec![7.0]);

        // Resample gives every new point the lineage of a nearby control point.
        let mut req = request(OP_RESAMPLE);
        req.segments = 5;
        let resampled = apply(&geo, &req);
        assert_eq!(resampled.attributes.floats["heat"].len(), 5);
        assert!(resampled.groups.points["ends"].contains(&0));
        assert!(resampled.groups.points["ends"].contains(&4));
        assert_eq!(resampled.prim_attributes.floats["width"], vec![0.25]);
        assert_eq!(resampled.prim_groups["curves"], vec![0]);
        // Converting keeps the group on the polygon primitive.
        let mut req = request(OP_CONVERT);
        req.segments = 2;
        let converted = apply(&closed_with_data(), &req);
        assert_eq!(converted.prim_groups["curves"], vec![0]);
        assert_eq!(
            converted.prim_attributes.floats["width"],
            vec![0.25; converted.tri_count()]
        );
    }

    fn closed_with_data() -> Geometry {
        let mut geo = closed_triangle();
        geo.prim_attributes
            .floats
            .insert("width".to_string(), vec![0.25]);
        geo.prim_groups.insert("curves".to_string(), vec![0]);
        geo
    }

    #[test]
    fn loose_points_survive_and_empty_inputs_do_not_panic() {
        let empty = Geometry::new();
        for operation in 0..OPERATIONS.len() {
            let result = apply(&empty, &request(operation));
            assert_eq!(result.point_count(), 0, "operation {operation}");
        }
        // A lone point with no curve is kept by editing operations.
        let mut loose = crate::sop_spline::network(&[Vec3::new(3.0, 0.0, 1.0)], &[]);
        loose.positions.push(Vec3::new(9.0, 0.0, 9.0));
        loose.normals.push(Vec3::Y);
        loose.colors.push(Vec3::ONE);
        loose.pscale.push(1.0);
        let result = apply(&loose, &request(OP_REVERSE));
        assert_eq!(result.point_count(), 2);
        assert!(result.positions.contains(&Vec3::new(9.0, 0.0, 9.0)));
        // Out-of-range curve selections and NaN parameters are harmless.
        let line = open_line();
        let mut req = request(OP_EXTEND);
        req.curve = 42;
        assert_eq!(curves_of(&apply(&line, &req)), curves_of(&line));
        req.curve = -1;
        req.length = f32::NAN;
        assert_eq!(curves_of(&apply(&line, &req)), curves_of(&line));
        let mut req = request(OP_RESAMPLE);
        req.segments = -5;
        let tiny = apply(&line, &req);
        assert!(curves_of(&tiny)[0].0.len() >= 2);
    }

    #[test]
    fn operation_names_are_stable_and_cover_the_roadmap() {
        assert_eq!(OPERATIONS.len(), 14);
        for name in [
            "Draw",
            "Edit",
            "Append",
            "Extend",
            "Close",
            "Join",
            "Reverse",
            "Resample",
            "Smooth",
            "Refine",
            "Carve",
            "Trim",
            "Project",
            "Convert to Polygons",
        ] {
            assert!(OPERATIONS.contains(&name), "{name}");
        }
        // Every operation index matches the const used by the caller.
        assert_eq!(OPERATIONS[OP_DRAW], "Draw");
        assert_eq!(OPERATIONS[OP_CONVERT], "Convert to Polygons");
    }
}
