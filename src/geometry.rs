//! Data-oriented, GPU-ready geometry buffers and the procedural operators
//! that build and mutate them.
//!
//! Every generator in this module writes into the same contiguous, flat layout
//! (parallel `Vec`s plus a triangle index list) so that upload to the vertex /
//! index buffers in `viewport` is a straight `bytemuck::cast_slice`.

use std::collections::{BTreeSet, HashMap};

use glam::{Mat3, Mat4, Vec2, Vec3};
use noise::NoiseFn;
use serde::{Deserialize, Serialize};

use crate::attributes::{Attributes, EdgeGroups, Groups, VertexGroups};

/// Hard ceiling for point generation, so a pathological network cannot
/// exhaust memory while the UI thread is inside an evaluation.
pub const MAX_POINTS: usize = 2_000_000;

/// Axis aligned bounds of a point cloud.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    pub fn center(&self) -> Vec3 {
        (self.max + self.min) * 0.5
    }

    pub fn radius(&self) -> f32 {
        self.size().length() * 0.5
    }

    pub fn is_valid(&self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min.cmple(self.max).all()
    }
}

/// One HOM-visible primitive: a polygon or a polyline with its point indices.
/// The triangle `indices` stream stays the render and SOP representation; this
/// sidecar keeps the logical topology a Python SOP created.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TopologyPrim {
    pub kind: String,
    pub points: Vec<u32>,
    /// Explicit render triangles for composite primitives (tet, mesh, circle,
    /// sphere, tube). Empty for a polygon, whose triangles are a fan of its
    /// points, and for a polyline, which has no triangles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triangles: Vec<[u32; 3]>,
}

impl TopologyPrim {
    pub fn is_polyline(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "polyline" | "line" | "nurbs" | "bezier" | "curve" | "spline"
        )
    }

    pub fn triangle_count(&self) -> usize {
        if !self.triangles.is_empty() {
            return self.triangles.len();
        }
        if self.is_polyline()
            || self.kind == "point"
            || self.kind == "volume"
            || self.kind == "vdb"
            || self.points.len() < 3
        {
            return 0;
        }
        self.points.len() - 2
    }

    /// The triangles this primitive contributes to the render stream.
    pub fn render_triangles(&self) -> Vec<[u32; 3]> {
        if !self.triangles.is_empty() {
            return self.triangles.clone();
        }
        if self.is_polyline()
            || self.kind == "point"
            || self.kind == "volume"
            || self.kind == "vdb"
            || self.points.len() < 3
        {
            return Vec::new();
        }
        (1..self.points.len() - 1)
            .map(|index| [self.points[0], self.points[index], self.points[index + 1]])
            .collect()
    }

    /// Boundary edges of a polygon or segments of a polyline. Composite
    /// primitives use the edges of their explicit triangles instead.
    pub fn edges(&self) -> Vec<(u32, u32)> {
        let mut edges = Vec::new();
        let mut add = |a: u32, b: u32| {
            if a != b {
                edges.push((a.min(b), a.max(b)));
            }
        };
        if !self.triangles.is_empty() {
            for tri in &self.triangles {
                add(tri[0], tri[1]);
                add(tri[1], tri[2]);
                add(tri[2], tri[0]);
            }
        } else if self.kind == "volume" && self.points.len() >= 8 {
            for (a, b) in crate::geometry_types::VOLUME_BOX_EDGES {
                add(self.points[a as usize], self.points[b as usize]);
            }
        } else if self.is_polyline() {
            for pair in self.points.windows(2) {
                add(pair[0], pair[1]);
            }
        } else if self.points.len() >= 2 {
            for index in 0..self.points.len() {
                let next = (index + 1) % self.points.len();
                add(self.points[index], self.points[next]);
            }
        }
        edges
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Topology {
    pub prims: Vec<TopologyPrim>,
}

/// A single geometry stream: the equivalent of a Houdini detail.
/// One baked UDIM tile: UDIM number (1001 and up), size and row-major RGBA.
#[derive(Clone, Debug)]
pub struct BakedTile {
    pub number: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The complete result of one bake: one tile per used UDIM number.
#[derive(Clone, Debug)]
pub struct BakedTexture {
    pub resolution: u32,
    pub padding: u32,
    pub source: String,
    pub tiles: Vec<BakedTile>,
    pub elapsed_ms: f32,
    pub key: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Geometry {
    /// Point positions in object space.
    pub positions: Vec<Vec3>,
    /// Point normals (unit length where meaningful).
    pub normals: Vec<Vec3>,
    /// Point colour attribute, `Cd`.
    pub colors: Vec<Vec3>,
    /// Triangle soup, three indices per face.
    pub indices: Vec<u32>,
    /// Point scale attribute, used by Copy to Points.
    pub pscale: Vec<f32>,
    /// Named point attributes beyond the built-in `Cd` and `pscale`. Defaulted
    /// so a 0.1.1 scene without attributes still opens.
    #[serde(default)]
    pub attributes: Attributes,
    /// Named point groups. Defaulted for the same reason.
    #[serde(default)]
    pub groups: Groups,
    /// Named vertex attributes. One value per triangle corner, so the column
    /// length is `indices.len()`. Defaulted so older scenes open without them.
    #[serde(default)]
    pub vertex_attributes: Attributes,
    /// Named vertex groups, keyed by triangle-corner index.
    #[serde(default)]
    pub vertex_groups: VertexGroups,
    /// Named edge groups, keyed by sorted point-index pairs.
    #[serde(default)]
    pub edge_groups: EdgeGroups,
    /// Named primitive attributes. One value per triangle. Defaulted so older
    /// scenes open without them.
    #[serde(default)]
    pub prim_attributes: Attributes,
    /// Detail attributes. One value for the whole geometry.
    #[serde(default)]
    pub detail_attributes: Attributes,
    /// Named primitive groups, keyed by triangle index.
    #[serde(default)]
    pub prim_groups: std::collections::BTreeMap<String, Vec<u32>>,
    /// Heightfield payload when this geometry came from a terrain node.
    #[serde(default)]
    pub heightfield: Option<crate::heightfield::Heightfield>,
    /// Fluid state payload from a Fluid Solve node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fluid: Option<crate::fluid::FluidState>,
    /// Emitter box payload from a Fluid Source node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fluid_source: Option<crate::fluid::FluidSource>,
    /// Wind payload from a Wind node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind: Option<crate::cloth::Wind>,
    /// Fracture layout payload from a Fracture node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fracture: Option<crate::fracture::FractureInfo>,
    /// Glue bonds payload from a Glue node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glue: Option<crate::rigid::GlueInfo>,
    /// Ground plane payload from a Collision Ground node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<crate::rigid::GroundPlane>,
    /// Logical polygons or polylines made by a Python SOP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<Topology>,
    /// NURBS and Bezier curve payloads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curves: Vec<crate::geometry_types::CurvePrim>,
    /// NURBS and Bezier curve and surface primitives: knots, rational
    /// weights, control nets and tessellation tolerance.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub surfaces: Vec<crate::nurbs::SurfacePrim>,
    /// Dense scalar volume payloads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<crate::geometry_types::VolumeData>,
    /// Sparse VDB float grids: fog volumes and level sets with their
    /// transforms and active masks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vdbs: Vec<crate::vdb::VdbGrid>,
    /// Packed primitive payloads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packed: Vec<crate::geometry_types::PackedPrim>,
    /// First-class point cloud payload: positions with named attribute
    /// columns and no polygon topology, from the point-cloud SOPs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pointcloud: Option<crate::pointcloud::PointCloud>,
    /// Baked UV texture from a UV Bake node. Transient: recomputed by the
    /// node, so it is not stored in scene files.
    #[serde(skip)]
    pub baked: Option<std::sync::Arc<BakedTexture>>,
    /// Shared logical model attached by the Geometry Data SOP. Transient: the
    /// flat arrays above always hold the same data, and cloned geometry drops
    /// the handle so a legacy edit can never leave a stale model behind.
    #[serde(skip)]
    pub model: Option<std::sync::Arc<crate::geodata::GeoModel>>,
}

impl Clone for Geometry {
    fn clone(&self) -> Self {
        Self {
            positions: self.positions.clone(),
            normals: self.normals.clone(),
            colors: self.colors.clone(),
            indices: self.indices.clone(),
            pscale: self.pscale.clone(),
            attributes: self.attributes.clone(),
            groups: self.groups.clone(),
            vertex_attributes: self.vertex_attributes.clone(),
            vertex_groups: self.vertex_groups.clone(),
            edge_groups: self.edge_groups.clone(),
            prim_attributes: self.prim_attributes.clone(),
            detail_attributes: self.detail_attributes.clone(),
            prim_groups: self.prim_groups.clone(),
            heightfield: self.heightfield.clone(),
            fluid: self.fluid.clone(),
            fluid_source: self.fluid_source.clone(),
            wind: self.wind.clone(),
            fracture: self.fracture.clone(),
            glue: self.glue.clone(),
            ground: self.ground.clone(),
            topology: self.topology.clone(),
            curves: self.curves.clone(),
            volumes: self.volumes.clone(),
            surfaces: self.surfaces.clone(),
            vdbs: self.vdbs.clone(),
            packed: self.packed.clone(),
            pointcloud: self.pointcloud.clone(),
            baked: self.baked.clone(),
            model: None,
        }
    }
}

impl Geometry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(points: usize, tris: usize) -> Self {
        Self {
            positions: Vec::with_capacity(points),
            normals: Vec::with_capacity(points),
            colors: Vec::with_capacity(points),
            indices: Vec::with_capacity(tris * 3),
            pscale: Vec::with_capacity(points),
            attributes: Attributes::default(),
            groups: Groups::default(),
            vertex_attributes: Attributes::default(),
            vertex_groups: VertexGroups::default(),
            edge_groups: EdgeGroups::default(),
            prim_attributes: Attributes::default(),
            detail_attributes: Attributes::default(),
            prim_groups: std::collections::BTreeMap::new(),
            heightfield: None,
            fluid: None,
            fluid_source: None,
            wind: None,
            fracture: None,
            glue: None,
            ground: None,
            topology: None,
            curves: Vec::new(),
            surfaces: Vec::new(),
            volumes: Vec::new(),
            vdbs: Vec::new(),
            packed: Vec::new(),
            pointcloud: None,
            baked: None,
            model: None,
        }
    }

    /// The shared geometry model attached by a model-aware SOP, when present.
    pub fn shared_model(&self) -> Option<std::sync::Arc<crate::geodata::GeoModel>> {
        self.model.clone()
    }

    /// Read this geometry as the logical model: reuses the attached shared
    /// handle when one is present, otherwise converts the flat arrays.
    pub fn to_model(&self) -> crate::geodata::GeoModel {
        match &self.model {
            Some(model) => (**model).clone(),
            None => crate::geodata::GeoModel::from_geometry(self),
        }
    }

    pub fn point_count(&self) -> usize {
        self.positions.len()
    }

    pub fn tri_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Logical primitives: polygons and polylines from a Python SOP, or one
    /// triangle per primitive for triangle soup.
    pub fn logical_prim_count(&self) -> usize {
        self.active_topology()
            .map(|topology| topology.prims.len())
            .unwrap_or_else(|| self.tri_count())
    }

    /// The topology sidecar, only while its triangles still describe the
    /// render stream. Geometry edits that rebuild `indices` fall back to
    /// triangle primitives instead of reporting stale polygons.
    pub fn active_topology(&self) -> Option<&Topology> {
        let topology = self.topology.as_ref()?;
        let triangles: usize = topology
            .prims
            .iter()
            .map(TopologyPrim::triangle_count)
            .sum();
        (triangles == self.tri_count()).then_some(topology)
    }

    /// Number of primitive attribute rows: render triangles plus one
    /// placeholder row for each logical primitive with no triangles (a
    /// polyline or point primitive).
    pub fn prim_storage_count(&self) -> usize {
        let triangles = self.tri_count();
        let mut placeholders = 0usize;
        if let Some(topology) = self.active_topology() {
            for record in &topology.prims {
                if record.is_polyline() || record.kind == "point" || record.triangle_count() == 0 {
                    placeholders += 1;
                }
            }
        }
        triangles + placeholders
    }

    /// Primitive attribute rows for one logical primitive.
    pub fn prim_storage_rows(&self, prim: usize) -> Option<Vec<usize>> {
        if let Some(topology) = self.active_topology() {
            if prim >= topology.prims.len() {
                return None;
            }
            let (start, count) = self.prim_triangle_span(prim)?;
            if count > 0 {
                return Some((start..start + count).collect());
            }
            let mut placeholder = self.tri_count();
            for record in &topology.prims[..prim] {
                if record.triangle_count() == 0 {
                    placeholder += 1;
                }
            }
            return Some(vec![placeholder]);
        }
        (prim < self.tri_count()).then_some(vec![prim])
    }

    /// First storage row for a logical primitive's attributes.
    pub fn prim_storage_row(&self, prim: usize) -> Option<usize> {
        self.prim_storage_rows(prim)?.first().copied()
    }

    /// First triangle and triangle count for a logical primitive.
    pub fn prim_triangle_span(&self, prim: usize) -> Option<(usize, usize)> {
        if let Some(topology) = self.active_topology() {
            if prim >= topology.prims.len() {
                return None;
            }
            let start: usize = topology.prims[..prim]
                .iter()
                .map(TopologyPrim::triangle_count)
                .sum();
            Some((start, topology.prims[prim].triangle_count()))
        } else if prim < self.tri_count() {
            Some((prim, 1))
        } else {
            None
        }
    }

    /// Point indices of a logical primitive, or of one render triangle.
    pub fn logical_prim_points(&self, prim: usize) -> Option<Vec<u32>> {
        if let Some(topology) = self.active_topology() {
            return topology.prims.get(prim).map(|record| record.points.clone());
        }
        let start = prim.checked_mul(3)?;
        self.indices.get(start..start + 3).map(|tri| tri.to_vec())
    }

    /// Triangle index for each render triangle's logical primitive.
    pub fn triangle_to_prim(&self) -> Vec<usize> {
        let mut map = Vec::with_capacity(self.tri_count());
        if let Some(topology) = self.active_topology() {
            for (prim, record) in topology.prims.iter().enumerate() {
                for _ in 0..record.triangle_count() {
                    map.push(prim);
                }
            }
        }
        if map.len() != self.tri_count() {
            return (0..self.tri_count()).collect();
        }
        map
    }

    pub fn logical_prim_centroid(&self, prim: usize) -> Option<Vec3> {
        let points = self.logical_prim_points(prim)?;
        if points.is_empty() {
            return None;
        }
        let mut center = Vec3::ZERO;
        let mut count = 0usize;
        for point in points {
            if let Some(position) = self.positions.get(point as usize) {
                center += *position;
                count += 1;
            }
        }
        (count > 0).then(|| center / count as f32)
    }

    /// Newell normal of the primitive's point ring, or the summed render
    /// triangle normal for a composite primitive with no point ring.
    pub fn logical_prim_normal(&self, prim: usize) -> Option<Vec3> {
        let topology = self.active_topology();
        let record = topology.and_then(|topology| topology.prims.get(prim));
        if let Some(record) = record {
            if record.kind == "polygon" || record.kind == "poly" {
                let points = &record.points;
                let mut normal = Vec3::ZERO;
                for index in 0..points.len() {
                    let a = self.positions.get(points[index] as usize).copied()?;
                    let b = self
                        .positions
                        .get(points[(index + 1) % points.len()] as usize)
                        .copied()?;
                    normal += Vec3::new(
                        (a.y - b.y) * (a.z + b.z),
                        (a.z - b.z) * (a.x + b.x),
                        (a.x - b.x) * (a.y + b.y),
                    );
                }
                if normal.length_squared() > 0.0 {
                    return Some(normal.normalize_or_zero());
                }
            }
            let mut normal = Vec3::ZERO;
            for tri in record.render_triangles() {
                let a = self.positions.get(tri[0] as usize).copied()?;
                let b = self.positions.get(tri[1] as usize).copied()?;
                let c = self.positions.get(tri[2] as usize).copied()?;
                normal += (b - a).cross(c - a);
            }
            return Some(normal.normalize_or_zero());
        }
        let (start, _) = self.prim_triangle_span(prim)?;
        let base = start * 3;
        let a = self
            .positions
            .get(*self.indices.get(base)? as usize)
            .copied()?;
        let b = self
            .positions
            .get(*self.indices.get(base + 1)? as usize)
            .copied()?;
        let c = self
            .positions
            .get(*self.indices.get(base + 2)? as usize)
            .copied()?;
        Some((b - a).cross(c - a).normalize_or_zero())
    }

    /// Number of logical vertices: polygon corners, polyline points, or
    /// triangle corners when there is no topology sidecar.
    pub fn logical_vertex_count(&self) -> usize {
        self.active_topology()
            .map(|topology| topology.prims.iter().map(|prim| prim.points.len()).sum())
            .unwrap_or(self.indices.len())
    }

    /// The primitive and local corner of a logical vertex.
    pub fn logical_vertex_location(&self, vertex: usize) -> Option<(usize, usize)> {
        if let Some(topology) = self.active_topology() {
            let mut base = 0;
            for (prim, record) in topology.prims.iter().enumerate() {
                let count = record.points.len();
                if vertex < base + count {
                    return Some((prim, vertex - base));
                }
                base += count;
            }
            return None;
        }
        (vertex < self.indices.len()).then_some((vertex / 3, vertex % 3))
    }

    /// Index into the render stream for a logical vertex.
    pub fn logical_vertex_point(&self, vertex: usize) -> Option<u32> {
        if let Some(topology) = self.active_topology() {
            let (prim, corner) = self.logical_vertex_location(vertex)?;
            topology
                .prims
                .get(prim)
                .and_then(|record| record.points.get(corner))
                .copied()
        } else {
            self.indices.get(vertex).copied()
        }
    }

    /// First triangle-corner index for a logical vertex, so vertex
    /// attributes stored on render corners keep working.
    pub fn logical_vertex_corner(&self, vertex: usize) -> Option<usize> {
        let topology = self.active_topology()?;
        let (prim, corner) = self.logical_vertex_location(vertex)?;
        let record = topology.prims.get(prim)?;
        if !record.triangles.is_empty() {
            let point = *record.points.get(corner)?;
            let base = self.prim_triangle_span(prim)?.0;
            for (offset, tri) in record.triangles.iter().enumerate() {
                if let Some(slot) = tri.iter().position(|index| *index == point) {
                    return Some((base + offset) * 3 + slot);
                }
            }
            return None;
        }
        if record.points.len() < 3 {
            return None;
        }
        let base = self.prim_triangle_span(prim)?.0;
        if corner == 0 {
            Some(base * 3)
        } else if corner < record.points.len() - 1 {
            Some(base * 3 + corner)
        } else {
            let last = base + record.points.len() - 3;
            Some(last * 3 + 2)
        }
    }

    /// Logical vertex from a primitive and local corner.
    pub fn logical_vertex_index(&self, prim: usize, corner: usize) -> Option<usize> {
        if let Some(topology) = self.active_topology() {
            let record = topology.prims.get(prim)?;
            if corner >= record.points.len() {
                return None;
            }
            let base: usize = topology.prims[..prim]
                .iter()
                .map(|record| record.points.len())
                .sum();
            Some(base + corner)
        } else if prim * 3 + corner < self.indices.len() {
            Some(prim * 3 + corner)
        } else {
            None
        }
    }

    /// Logical primitive and corner for a render triangle corner.
    pub fn render_corner_location(&self, corner: usize) -> Option<(usize, usize)> {
        let topology = self.active_topology()?;
        let tri = corner / 3;
        let slot = corner % 3;
        let mut base = 0;
        for (prim, record) in topology.prims.iter().enumerate() {
            let count = record.triangle_count();
            if tri < base + count {
                let local_tri = tri - base;
                let point = *record.render_triangles().get(local_tri)?.get(slot)?;
                let local_corner = record
                    .points
                    .iter()
                    .position(|index| *index == point)
                    .unwrap_or(0);
                return Some((prim, local_corner));
            }
            base += count;
        }
        None
    }

    /// Unique undirected edges of the logical primitives.
    pub fn logical_edges(&self) -> Vec<(u32, u32)> {
        let mut edges = Vec::new();
        if let Some(topology) = self.active_topology() {
            for record in &topology.prims {
                edges.extend(record.edges());
            }
        } else {
            for tri in self.indices.chunks_exact(3) {
                for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                    if a != b {
                        edges.push((a.min(b), a.max(b)));
                    }
                }
            }
        }
        edges.sort_unstable();
        edges.dedup();
        edges
    }

    /// Number of primitive attribute rows.
    pub fn prim_count(&self) -> usize {
        self.logical_prim_count()
    }

    /// Resolve a group field saved on the geometry: a named point group,
    /// otherwise the usual numeric Houdini range syntax.
    pub fn point_group(&self, spec: &str) -> Vec<u32> {
        crate::attributes::resolve_group(spec, self.point_count(), &self.groups.points)
    }

    pub fn prim_group(&self, spec: &str) -> Vec<u32> {
        crate::attributes::resolve_group(spec, self.logical_prim_count(), &self.prim_groups)
    }

    pub fn vertex_group(&self, spec: &str) -> Vec<u32> {
        let groups: std::collections::BTreeMap<String, Vec<u32>> = self
            .vertex_groups
            .corners
            .iter()
            .map(|(name, members)| {
                (
                    name.clone(),
                    members
                        .iter()
                        .filter_map(|corner| {
                            self.render_corner_location(*corner as usize)
                                .map(|(prim, corner)| {
                                    let base: usize = self
                                        .active_topology()
                                        .map(|topology| {
                                            topology.prims[..prim]
                                                .iter()
                                                .map(|record| record.points.len())
                                                .sum()
                                        })
                                        .unwrap_or(prim * 3);
                                    (base + corner) as u32
                                })
                        })
                        .collect(),
                )
            })
            .collect();
        crate::attributes::resolve_group(spec, self.logical_vertex_count(), &groups)
    }

    pub fn edge_group(&self, spec: &str) -> Vec<[u32; 2]> {
        let edges = self.unique_edges();
        crate::attributes::resolve_edge_group(
            spec,
            &edges,
            self.point_count(),
            &self.edge_groups.edges,
        )
    }

    /// Number of detail attribute rows: one for a non-empty geometry.
    pub fn detail_count(&self) -> usize {
        usize::from(!self.is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.vdbs.is_empty() && self.volumes.is_empty()
    }

    pub fn add_point(&mut self, position: Vec3, normal: Vec3, color: Vec3, scale: f32) -> u32 {
        let index = self.positions.len() as u32;
        self.positions.push(position);
        self.normals.push(normal);
        self.colors.push(color);
        self.pscale.push(scale);
        index
    }

    pub fn add_tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }

    /// Make sure the topology sidecar describes every triangle already in the
    /// stream. Existing triangle soup becomes one polygon primitive per
    /// triangle; a valid polygon topology is left alone.
    pub fn ensure_topology(&mut self) {
        if self.topology.is_some() && self.active_topology().is_some() {
            return;
        }
        let mut prims = Vec::with_capacity(self.tri_count());
        for tri in self.indices.chunks_exact(3) {
            prims.push(TopologyPrim {
                kind: "polygon".to_string(),
                points: vec![tri[0], tri[1], tri[2]],
                triangles: Vec::new(),
            });
        }
        self.topology = Some(Topology { prims });
    }

    /// Logical polygon point rings for the whole stream. Composite
    /// primitives and triangle soup contribute one triangle face per render
    /// triangle.
    pub fn logical_polygons(&self) -> Vec<Vec<u32>> {
        if let Some(topology) = self.active_topology() {
            let mut faces = Vec::new();
            for record in &topology.prims {
                if record.triangles.is_empty()
                    && !record.is_polyline()
                    && record.kind != "point"
                    && record.points.len() >= 3
                {
                    faces.push(record.points.clone());
                } else {
                    for tri in record.render_triangles() {
                        faces.push(tri.to_vec());
                    }
                }
            }
            return faces;
        }
        self.indices
            .chunks_exact(3)
            .map(|tri| tri.to_vec())
            .collect()
    }

    /// Append one logical polygon, fanning its points into render triangles in
    /// the same order and recording the point ring in the topology sidecar.
    pub fn add_polygon(&mut self, points: &[u32]) {
        if points.len() < 3 {
            return;
        }
        self.ensure_topology();
        for corner in 1..points.len() - 1 {
            self.add_tri(points[0], points[corner], points[corner + 1]);
        }
        if let Some(topology) = self.topology.as_mut() {
            topology.prims.push(TopologyPrim {
                kind: "polygon".to_string(),
                points: points.to_vec(),
                triangles: Vec::new(),
            });
        }
    }

    /// Append one logical polygon whose render triangles are explicit, such
    /// as an n-gon cap fanned from a centre point that is not a rim corner.
    pub fn add_polygon_with_triangles(&mut self, points: &[u32], triangles: &[[u32; 3]]) {
        if points.len() < 3 {
            return;
        }
        self.ensure_topology();
        for tri in triangles {
            self.add_tri(tri[0], tri[1], tri[2]);
        }
        if let Some(topology) = self.topology.as_mut() {
            topology.prims.push(TopologyPrim {
                kind: "polygon".to_string(),
                points: points.to_vec(),
                triangles: triangles.to_vec(),
            });
        }
    }

    /// Replace the topology sidecar with a polygon per point ring. The render
    /// triangles must already be the fan of each ring in the same order.
    pub fn set_polygon_topology(&mut self, polygons: &[Vec<u32>]) {
        self.topology = Some(Topology {
            prims: polygons
                .iter()
                .filter(|points| points.len() >= 3)
                .map(|points| TopologyPrim {
                    kind: "polygon".to_string(),
                    points: points.clone(),
                    triangles: Vec::new(),
                })
                .collect(),
        });
    }

    /// A renderable display proxy for volume primitives (slice or box).
    pub fn display_proxy(&self) -> Option<Geometry> {
        if !self.vdbs.is_empty() {
            return crate::vdb::preview_geometry(self);
        }
        if self.volumes.is_empty() {
            return None;
        }
        crate::geometry_types::volume_preview(self)
    }

    /// Axis aligned bounds of all points.
    pub fn bounds(&self) -> Bounds {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for p in &self.positions {
            min = min.min(*p);
            max = max.max(*p);
        }
        Bounds { min, max }
    }

    /// Area weighted smooth vertex normals from the current topology.
    pub fn compute_normals(&mut self) {
        let count = self.positions.len();
        self.normals.clear();
        self.normals.resize(count, Vec3::ZERO);
        for tri in self.indices.chunks_exact(3) {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if a >= count || b >= count || c >= count {
                continue;
            }
            let pa = self.positions[a];
            let pb = self.positions[b];
            let pc = self.positions[c];
            // Un-normalised normal is proportional to twice the triangle area,
            // which gives the usual area weighted smoothing for free.
            let face = (pb - pa).cross(pc - pa);
            self.normals[a] += face;
            self.normals[b] += face;
            self.normals[c] += face;
        }
        for normal in &mut self.normals {
            *normal = normal.normalize_or_zero();
        }
    }

    /// Unique undirected edges as sorted point-index pairs. Edge groups use
    /// this order, so an edge group is stable across triangle order.
    pub fn unique_edges(&self) -> Vec<[u32; 2]> {
        let mut edges = BTreeSet::new();
        for (a, b) in self.logical_edges() {
            if a as usize >= self.point_count() || b as usize >= self.point_count() {
                continue;
            }
            edges.insert([a, b]);
        }
        edges.into_iter().collect()
    }

    /// Smooth display curves of the geometry: every `spline` primitive of the
    /// active topology sampled through its control points, and every other
    /// curve primitive as its point chain. Polygon and point primitives are
    /// skipped. The viewport and the still renderer draw these even when
    /// shading is on, so spline networks and frozen spline edges stay visible.
    pub fn display_curves(&self) -> Vec<Vec<Vec3>> {
        let Some(topology) = self.active_topology() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for prim in &topology.prims {
            let chain = |indices: &[u32]| -> Vec<Vec3> {
                indices
                    .iter()
                    .filter_map(|&index| self.positions.get(index as usize).copied())
                    .collect()
            };
            if prim.triangles.is_empty() && prim.kind == "spline" {
                let controls = chain(&prim.points);
                if controls.len() < 2 {
                    continue;
                }
                let closed = prim.points.len() > 2 && prim.points.first() == prim.points.last();
                let sampled = crate::sop_spline::sample_spline(&controls, closed, 8);
                if sampled.len() >= 2 {
                    out.push(sampled);
                }
            } else if prim.triangles.is_empty()
                && prim.is_polyline()
                && !matches!(prim.kind.as_str(), "nurbs" | "bezier")
            {
                let points = chain(&prim.points);
                if points.len() >= 2 {
                    out.push(points);
                }
            }
        }
        out
    }

    pub fn wireframe_indices(&self) -> Vec<u32> {
        if self.indices.is_empty() && self.active_topology().is_none() {
            return Vec::new();
        }
        let mut edges = Vec::new();
        for (a, b) in self.logical_edges() {
            edges.push(a);
            edges.push(b);
        }
        edges
    }

    /// Bake a matrix into positions and normals, returning a new stream.
    pub fn transformed(&self, matrix: Mat4, tint: Vec3) -> Geometry {
        let normal_matrix = Mat3::from_mat4(matrix).inverse().transpose();
        let flip_winding = matrix.determinant() < 0.0;

        let mut out = Geometry::with_capacity(self.point_count(), self.tri_count());
        for i in 0..self.point_count() {
            out.positions
                .push(matrix.transform_point3(self.positions[i]));
            out.normals.push(
                (normal_matrix * self.normals[i])
                    .normalize_or_zero()
                    .max(Vec3::splat(-1.0)),
            );
            out.colors.push(self.colors[i] * tint);
            out.pscale.push(self.pscale[i]);
        }

        out.indices = self.indices.clone();
        if flip_winding {
            for tri in out.indices.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
        }
        crate::geometry_types::transform_payload(self, &mut out, matrix);
        out.attributes = self.attributes.clone();
        out.groups = self.groups.clone();
        out.vertex_attributes = self.vertex_attributes.clone();
        out.vertex_groups = self.vertex_groups.clone();
        out.edge_groups = self.edge_groups.clone();
        out.prim_attributes = self.prim_attributes.clone();
        out.detail_attributes = self.detail_attributes.clone();
        out.prim_groups = self.prim_groups.clone();
        out.topology = self.topology.clone();
        if flip_winding {
            if let Some(topology) = out.topology.as_mut() {
                for prim in &mut topology.prims {
                    prim.points.reverse();
                    for tri in &mut prim.triangles {
                        tri.swap(1, 2);
                    }
                }
            }
            out.reverse_vertex_corners();
        }
        out
    }

    /// Swap the second and third vertex of every triangle in vertex columns and
    /// vertex groups, keeping them attached to the same geometric corner when
    /// the winding is reversed.
    fn reverse_vertex_corners(&mut self) {
        let mut remap: Vec<u32> = (0..self.indices.len() as u32).collect();
        for tri in 0..self.tri_count() {
            remap.swap(tri * 3 + 1, tri * 3 + 2);
        }
        for column in self.vertex_attributes.floats.values_mut() {
            let old = column.clone();
            for (corner, target) in column.iter_mut().enumerate() {
                *target = old.get(remap[corner] as usize).copied().unwrap_or(0.0);
            }
        }
        for column in self.vertex_attributes.vectors.values_mut() {
            let old = column.clone();
            for (corner, target) in column.iter_mut().enumerate() {
                *target = old
                    .get(remap[corner] as usize)
                    .copied()
                    .unwrap_or(Vec3::ZERO);
            }
        }
        for members in self.vertex_groups.corners.values_mut() {
            for member in members.iter_mut() {
                if let Some(new) = remap.get(*member as usize) {
                    *member = *new;
                }
            }
            members.sort_unstable();
        }
    }

    /// Reverse every triangle's winding, including the vertex columns and
    /// vertex groups that follow each corner.
    pub fn reverse_winding(&mut self) {
        for tri in self.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        self.reverse_vertex_corners();
    }

    /// Append another stream, offsetting its indices and carrying every point,
    /// vertex, primitive and detail column so attributes survive Merge and Join.
    pub fn append(&mut self, other: &Geometry) {
        let point_offset = self.positions.len() as u32;
        let tri_offset = self.tri_count() as u32;
        crate::geometry_types::append_payload(self, other, point_offset);
        self.ensure_topology();
        let mut own_topology = self.topology.take().unwrap_or_default();
        let mut other_topology = other.topology.clone().unwrap_or_default();
        if other
            .topology
            .as_ref()
            .and_then(|_| other.active_topology())
            .is_none()
        {
            other_topology = Topology {
                prims: other
                    .indices
                    .chunks_exact(3)
                    .map(|tri| TopologyPrim {
                        kind: "polygon".to_string(),
                        points: vec![tri[0], tri[1], tri[2]],
                        triangles: Vec::new(),
                    })
                    .collect(),
            };
        }
        for prim in &mut other_topology.prims {
            for point in &mut prim.points {
                *point += point_offset;
            }
            for tri in &mut prim.triangles {
                for point in tri.iter_mut() {
                    *point += point_offset;
                }
            }
        }
        own_topology.prims.extend(other_topology.prims);
        self.topology = Some(own_topology);
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.colors.extend_from_slice(&other.colors);
        self.pscale.extend_from_slice(&other.pscale);
        self.indices
            .extend(other.indices.iter().map(|i| i + point_offset));
        let total_points = self.positions.len();
        let total_tris = self.tri_count();
        let corner_offset = self.indices.len() - other.indices.len();
        let total_corners = self.indices.len();

        for (name, column) in &other.attributes.floats {
            self.attributes
                .floats
                .entry(name.clone())
                .or_insert_with(|| vec![0.0; point_offset as usize])
                .extend_from_slice(column);
        }
        for (name, column) in &mut self.attributes.floats {
            if !other.attributes.floats.contains_key(name) {
                column.resize(total_points, 0.0);
            }
        }
        for (name, column) in &other.attributes.vectors {
            self.attributes
                .vectors
                .entry(name.clone())
                .or_insert_with(|| vec![Vec3::ZERO; point_offset as usize])
                .extend_from_slice(column);
        }
        for (name, column) in &mut self.attributes.vectors {
            if !other.attributes.vectors.contains_key(name) {
                column.resize(total_points, Vec3::ZERO);
            }
        }
        for (name, members) in &other.groups.points {
            self.groups
                .points
                .entry(name.clone())
                .or_default()
                .extend(members.iter().map(|index| index + point_offset));
        }

        for (name, column) in &other.vertex_attributes.floats {
            self.vertex_attributes
                .floats
                .entry(name.clone())
                .or_insert_with(|| vec![0.0; corner_offset])
                .extend_from_slice(column);
        }
        for (name, column) in &mut self.vertex_attributes.floats {
            if !other.vertex_attributes.floats.contains_key(name) {
                column.resize(total_corners, 0.0);
            }
        }
        for (name, column) in &other.vertex_attributes.vectors {
            self.vertex_attributes
                .vectors
                .entry(name.clone())
                .or_insert_with(|| vec![Vec3::ZERO; corner_offset])
                .extend_from_slice(column);
        }
        for (name, column) in &mut self.vertex_attributes.vectors {
            if !other.vertex_attributes.vectors.contains_key(name) {
                column.resize(total_corners, Vec3::ZERO);
            }
        }
        for (name, members) in &other.vertex_groups.corners {
            let target = self.vertex_groups.corners.entry(name.clone()).or_default();
            target.extend(
                members
                    .iter()
                    .map(|corner| corner.saturating_add(corner_offset as u32)),
            );
            target.sort_unstable();
            target.dedup();
        }
        for (name, members) in &other.edge_groups.edges {
            let target = self.edge_groups.edges.entry(name.clone()).or_default();
            target.extend(members.iter().map(|edge| {
                let mut edge = [edge[0] + point_offset, edge[1] + point_offset];
                if edge[0] > edge[1] {
                    edge.swap(0, 1);
                }
                edge
            }));
            target.sort_unstable();
            target.dedup();
        }

        for (name, column) in &other.prim_attributes.floats {
            self.prim_attributes
                .floats
                .entry(name.clone())
                .or_insert_with(|| vec![0.0; tri_offset as usize])
                .extend_from_slice(column);
        }
        for (name, column) in &mut self.prim_attributes.floats {
            if !other.prim_attributes.floats.contains_key(name) {
                column.resize(total_tris, 0.0);
            }
        }
        for (name, column) in &other.prim_attributes.vectors {
            self.prim_attributes
                .vectors
                .entry(name.clone())
                .or_insert_with(|| vec![Vec3::ZERO; tri_offset as usize])
                .extend_from_slice(column);
        }
        for (name, column) in &mut self.prim_attributes.vectors {
            if !other.prim_attributes.vectors.contains_key(name) {
                column.resize(total_tris, Vec3::ZERO);
            }
        }
        for (name, members) in &other.prim_groups {
            self.prim_groups
                .entry(name.clone())
                .or_default()
                .extend(members.iter().map(|index| index + tri_offset));
        }
        for (name, column) in &other.detail_attributes.floats {
            self.detail_attributes
                .floats
                .entry(name.clone())
                .or_insert_with(|| column.clone());
        }
        for (name, column) in &other.detail_attributes.vectors {
            self.detail_attributes
                .vectors
                .entry(name.clone())
                .or_insert_with(|| column.clone());
        }
        // Detail string columns (for example the Attribute Visualise legend
        // name) survive Merge so the viewport legend follows the geometry.
        for (name, column) in &other.detail_attributes.strings {
            self.detail_attributes
                .strings
                .entry(name.clone())
                .or_insert_with(|| column.clone());
        }
    }

    /// Combine several streams into one.
    pub fn merged(parts: &[&Geometry]) -> Geometry {
        let points: usize = parts.iter().map(|g| g.point_count()).sum();
        let tris: usize = parts.iter().map(|g| g.tri_count()).sum();
        let mut out = Geometry::with_capacity(points, tris);
        for part in parts {
            out.append(part);
        }
        out
    }

    /// Crosses that make a point-only stream (a Line SOP, a Scatter result)
    /// visible, as a standalone line geometry stream.
    pub fn marker_geometry(&self) -> Geometry {
        if self.positions.len() > 50_000 {
            return Geometry::new();
        }
        let scale = (self.bounds().radius().max(0.001) * 0.015).clamp(0.002, 0.06);
        let mut out = Geometry::with_capacity(self.point_count() * 6, 0);
        let handles: Vec<usize> = if self.curves.is_empty() {
            (0..self.positions.len()).collect()
        } else {
            let mut set = std::collections::BTreeSet::new();
            for curve in &self.curves {
                for handle in &curve.handles {
                    set.insert(*handle as usize);
                }
            }
            set.into_iter()
                .filter(|i| *i < self.positions.len())
                .collect()
        };
        for i in handles {
            let point = &self.positions[i];
            let color = if self.curves.is_empty() {
                self.colors.get(i).copied().unwrap_or(Vec3::ONE)
            } else {
                Vec3::new(1.0, 0.72, 0.28)
            };
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                let base = out.positions.len() as u32;
                out.add_point(*point - axis * scale, axis, color, 1.0);
                out.add_point(*point + axis * scale, axis, color, 1.0);
                out.indices.extend_from_slice(&[base, base + 1]);
            }
        }
        out
    }

    /// A reflected copy across the `axis` plane at `offset`. Winding and
    /// normals are flipped so the mirrored surface still faces outward.
    /// Rename a group on every class that holds the name.
    pub fn rename_group_everywhere(&mut self, from: &str, to: &str) {
        self.groups.rename_group(from, to);
        self.vertex_groups.rename_group(from, to);
        self.edge_groups.rename_group(from, to);
        let (from, to) = (from.trim(), to.trim());
        if !from.is_empty() && !to.is_empty() && from != to {
            if let Some(members) = self.prim_groups.remove(from) {
                self.prim_groups.insert(to.to_string(), members);
            }
        }
    }

    /// Remove a group from every class that holds the name.
    pub fn delete_group_everywhere(&mut self, name: &str) {
        self.groups.delete_group(name);
        self.vertex_groups.delete_group(name);
        self.edge_groups.delete_group(name);
        self.prim_groups.remove(name.trim());
    }

    /// Copy a group on every class that holds the name.
    pub fn copy_group_everywhere(&mut self, from: &str, to: &str) {
        self.groups.copy_group(from, to);
        self.vertex_groups.copy_group(from, to);
        self.edge_groups.copy_group(from, to);
        let (from, to) = (from.trim(), to.trim());
        if !from.is_empty() && !to.is_empty() && from != to {
            if let Some(members) = self.prim_groups.get(from).cloned() {
                self.prim_groups.insert(to.to_string(), members);
            }
        }
    }

    /// Remove a named attribute from every class.
    pub fn remove_attribute_everywhere(&mut self, name: &str) {
        self.attributes.remove(name);
        self.vertex_attributes.remove(name);
        self.prim_attributes.remove(name);
        self.detail_attributes.remove(name);
    }

    /// Rename a named attribute on every class.
    pub fn rename_attribute_everywhere(&mut self, from: &str, to: &str) {
        self.attributes.rename(from, to);
        self.vertex_attributes.rename(from, to);
        self.prim_attributes.rename(from, to);
        self.detail_attributes.rename(from, to);
    }

    pub fn reflected(&self, axis: usize, offset: f32) -> Geometry {
        let mut out = self.clone();
        if out.normals.len() != out.positions.len() {
            out.compute_normals();
        }
        for point in &mut out.positions {
            let component = match axis {
                0 => &mut point.x,
                1 => &mut point.y,
                _ => &mut point.z,
            };
            *component = 2.0 * offset - *component;
        }
        for normal in &mut out.normals {
            match axis {
                0 => normal.x = -normal.x,
                1 => normal.y = -normal.y,
                _ => normal.z = -normal.z,
            }
        }
        for tri in out.indices.chunks_exact_mut(3) {
            tri.swap(1, 2);
        }
        out.reverse_vertex_corners();
        out
    }
}

/// Axis aligned box, optionally subdivided so that displacement can bend it.
pub fn box_mesh(size: Vec3, divisions: u32) -> Geometry {
    let steps = divisions.clamp(1, 64) as usize;
    let size = size.max(Vec3::splat(0.001));
    let mut geo = Geometry::new();

    // (face normal, u axis, v axis) with `u x v == normal`, which guarantees
    // counter-clockwise (front facing in wgpu) winding for every quad.
    let faces: [(Vec3, Vec3, Vec3); 6] = [
        (Vec3::X, -Vec3::Z, Vec3::Y),
        (-Vec3::X, Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, -Vec3::Z),
        (-Vec3::Y, Vec3::X, Vec3::Z),
        (Vec3::Z, Vec3::X, Vec3::Y),
        (-Vec3::Z, -Vec3::X, Vec3::Y),
    ];

    for (normal, u, v) in faces {
        let center = normal * (size * 0.5).dot(normal.abs());
        let u_extent = (size * 0.5).dot(u.abs());
        let v_extent = (size * 0.5).dot(v.abs());
        let base = geo.positions.len() as u32;

        for j in 0..=steps {
            for i in 0..=steps {
                let fu = i as f32 / steps as f32 - 0.5;
                let fv = j as f32 / steps as f32 - 0.5;
                let point = center + u * (fu * u_extent * 2.0) + v * (fv * v_extent * 2.0);
                geo.add_point(point, normal, Vec3::ONE, 1.0);
            }
        }

        let stride = (steps + 1) as u32;
        for j in 0..steps as u32 {
            for i in 0..steps as u32 {
                let a = base + j * stride + i;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                geo.add_polygon(&[a, b, d, c]);
            }
        }
    }
    geo
}

/// UV sphere. Normals are analytic, so it shades smoothly.
pub fn sphere_mesh(radius: f32, subdivisions: u32) -> Geometry {
    let rings = subdivisions.clamp(2, 128) as usize;
    let segments = (rings * 2).clamp(3, 256);
    let radius = radius.max(0.001);
    let mut geo = Geometry::with_capacity((rings + 1) * (segments + 1), rings * segments * 2);

    for j in 0..=rings {
        let theta = std::f32::consts::PI * j as f32 / rings as f32;
        for i in 0..=segments {
            let phi = std::f32::consts::TAU * i as f32 / segments as f32;
            let dir = Vec3::new(
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            );
            geo.add_point(dir * radius, dir, Vec3::ONE, 1.0);
        }
    }

    let stride = (segments + 1) as u32;
    for j in 0..rings as u32 {
        for i in 0..segments as u32 {
            let a = j * stride + i;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            // Counter-clockwise seen from outside the sphere. The pole rings
            // collapse to a point, so skip the degenerate half of each quad
            // there instead of feeding zero-area triangles to the GPU.
            if j == 0 {
                geo.add_polygon(&[a, d, c]);
            } else if j + 1 == rings as u32 {
                geo.add_polygon(&[a, b, d]);
            } else {
                geo.add_polygon(&[a, b, d, c]);
            }
        }
    }
    geo
}

/// Ground plane in XZ, facing +Y.
pub fn grid_mesh(size: Vec2, rows: u32) -> Geometry {
    let steps = rows.clamp(1, 256) as usize;
    let size = size.max(Vec2::splat(0.001));
    let mut geo = Geometry::with_capacity((steps + 1) * (steps + 1), steps * steps * 2);

    for j in 0..=steps {
        for i in 0..=steps {
            let x = (i as f32 / steps as f32 - 0.5) * size.x;
            let z = (j as f32 / steps as f32 - 0.5) * size.y;
            geo.add_point(Vec3::new(x, 0.0, z), Vec3::Y, Vec3::ONE, 1.0);
        }
    }

    let stride = (steps + 1) as u32;
    for j in 0..steps as u32 {
        for i in 0..steps as u32 {
            let a = j * stride + i;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            geo.add_polygon(&[a, c, d, b]);
        }
    }
    geo
}

/// Torus around the Y axis with analytic normals.
pub fn torus_mesh(radius: f32, tube: f32, segments: u32, sides: u32) -> Geometry {
    let major = segments.clamp(3, 256) as usize;
    let minor = sides.clamp(3, 128) as usize;
    let radius = radius.max(0.001);
    let tube = tube.clamp(0.001, radius.max(0.001) * 4.0);
    let mut geo = Geometry::with_capacity((major + 1) * (minor + 1), major * minor * 2);

    for i in 0..=major {
        let u = std::f32::consts::TAU * i as f32 / major as f32;
        let (su, cu) = u.sin_cos();
        for j in 0..=minor {
            let v = std::f32::consts::TAU * j as f32 / minor as f32;
            let (sv, cv) = v.sin_cos();
            let normal = Vec3::new(cv * cu, sv, cv * su);
            let point = Vec3::new(
                (radius + tube * cv) * cu,
                tube * sv,
                (radius + tube * cv) * su,
            );
            geo.add_point(point, normal, Vec3::ONE, 1.0);
        }
    }

    let stride = (minor + 1) as u32;
    for i in 0..major as u32 {
        for j in 0..minor as u32 {
            let a = i * stride + j;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            // The surface normal points away from the tube centre, which is
            // the `a -> b -> d -> c` winding (the old order faced inward).
            geo.add_polygon(&[a, b, d, c]);
        }
    }
    geo
}

/// Open or capped cylinder around Y.
pub fn tube_mesh(radius: f32, height: f32, segments: u32, caps: bool) -> Geometry {
    let segments = segments.clamp(3, 256) as usize;
    let radius = radius.max(0.0005);
    let half = height.max(0.001) * 0.5;
    let ring_points = segments * 2 + if caps { segments * 2 + 2 } else { 0 };
    let mut geo = Geometry::with_capacity(ring_points, segments * 4);

    for ring in 0..2 {
        let y = if ring == 0 { -half } else { half };
        for i in 0..segments {
            let angle = std::f32::consts::TAU * i as f32 / segments as f32;
            let (sin, cos) = angle.sin_cos();
            let normal = Vec3::new(cos, 0.0, sin);
            geo.add_point(
                Vec3::new(cos * radius, y, sin * radius),
                normal,
                Vec3::ONE,
                1.0,
            );
        }
    }

    for i in 0..segments {
        let a = i as u32;
        let b = ((i + 1) % segments) as u32;
        let c = a + segments as u32;
        let d = b + segments as u32;
        geo.add_polygon(&[a, c, d, b]);
    }

    if caps {
        let top = geo.add_point(Vec3::new(0.0, half, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        let bottom = geo.add_point(Vec3::new(0.0, -half, 0.0), Vec3::NEG_Y, Vec3::ONE, 1.0);
        let top_base = geo.positions.len() as u32;
        for i in 0..segments {
            let angle = std::f32::consts::TAU * i as f32 / segments as f32;
            let (sin, cos) = angle.sin_cos();
            geo.add_point(
                Vec3::new(cos * radius, half, sin * radius),
                Vec3::Y,
                Vec3::ONE,
                1.0,
            );
        }
        let bottom_base = geo.positions.len() as u32;
        for i in 0..segments {
            let angle = std::f32::consts::TAU * i as f32 / segments as f32;
            let (sin, cos) = angle.sin_cos();
            geo.add_point(
                Vec3::new(cos * radius, -half, sin * radius),
                Vec3::NEG_Y,
                Vec3::ONE,
                1.0,
            );
        }
        let top_rim: Vec<u32> = (top_base..top_base + segments as u32).collect();
        let top_tris: Vec<[u32; 3]> = (0..segments)
            .map(|i| {
                let a = i as u32;
                let b = ((i + 1) % segments) as u32;
                [top, top_base + b, top_base + a]
            })
            .collect();
        geo.add_polygon_with_triangles(&top_rim, &top_tris);
        let bottom_rim: Vec<u32> = (bottom_base..bottom_base + segments as u32).collect();
        let bottom_tris: Vec<[u32; 3]> = (0..segments)
            .map(|i| {
                let a = i as u32;
                let b = ((i + 1) % segments) as u32;
                [bottom, bottom_base + a, bottom_base + b]
            })
            .collect();
        geo.add_polygon_with_triangles(&bottom_rim, &bottom_tris);
    }
    geo
}

/// Cone with its tip at +Y and its base at -Y.
pub fn cone_mesh(radius: f32, height: f32, segments: u32, caps: bool) -> Geometry {
    let segments = segments.clamp(3, 256) as usize;
    let radius = radius.max(0.0005);
    let half = height.max(0.001) * 0.5;
    let mut geo = Geometry::with_capacity(segments + 3, segments * 2);

    let apex = geo.add_point(Vec3::new(0.0, half, 0.0), Vec3::Y, Vec3::ONE, 1.0);
    let slope = height.max(0.001);
    let base = geo.positions.len() as u32;
    for i in 0..segments {
        let angle = std::f32::consts::TAU * i as f32 / segments as f32;
        let (sin, cos) = angle.sin_cos();
        let normal = Vec3::new(cos * slope, radius, sin * slope).normalize_or(Vec3::Y);
        geo.add_point(
            Vec3::new(cos * radius, -half, sin * radius),
            normal,
            Vec3::ONE,
            1.0,
        );
    }

    for i in 0..segments {
        let a = base + i as u32;
        let b = base + ((i + 1) % segments) as u32;
        geo.add_polygon(&[apex, b, a]);
    }

    if caps {
        let center = geo.add_point(Vec3::new(0.0, -half, 0.0), Vec3::NEG_Y, Vec3::ONE, 1.0);
        let cap_base = geo.positions.len() as u32;
        for i in 0..segments {
            let angle = std::f32::consts::TAU * i as f32 / segments as f32;
            let (sin, cos) = angle.sin_cos();
            geo.add_point(
                Vec3::new(cos * radius, -half, sin * radius),
                Vec3::NEG_Y,
                Vec3::ONE,
                1.0,
            );
        }
        let rim: Vec<u32> = (cap_base..cap_base + segments as u32).collect();
        let tris: Vec<[u32; 3]> = (0..segments)
            .map(|i| {
                let a = cap_base + i as u32;
                let b = cap_base + ((i + 1) % segments) as u32;
                [center, a, b]
            })
            .collect();
        geo.add_polygon_with_triangles(&rim, &tris);
    }
    geo
}

/// Filled disc in the XZ plane, facing +Y.
pub fn circle_mesh(radius: f32, segments: u32) -> Geometry {
    let segments = segments.clamp(3, 512) as usize;
    let radius = radius.max(0.0005);
    let mut geo = Geometry::with_capacity(segments + 1, segments);

    let center = geo.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
    for i in 0..segments {
        let angle = std::f32::consts::TAU * i as f32 / segments as f32;
        let (sin, cos) = angle.sin_cos();
        geo.add_point(
            Vec3::new(cos * radius, 0.0, sin * radius),
            Vec3::Y,
            Vec3::ONE,
            1.0,
        );
    }
    let rim: Vec<u32> = (1..=segments as u32).collect();
    let tris: Vec<[u32; 3]> = (0..segments)
        .map(|i| {
            let a = 1 + i as u32;
            let b = 1 + ((i + 1) % segments) as u32;
            [center, b, a]
        })
        .collect();
    geo.add_polygon_with_triangles(&rim, &tris);
    geo
}

/// A straight point-only line centred on the origin along X, the template that
/// Sweep turns into a tube and Copy to Points instances on. The viewport draws
/// a small cross per point in wireframe mode.
pub fn line_points(length: f32, points: u32) -> Geometry {
    let count = points.clamp(2, 512) as usize;
    let length = length.max(0.01);
    let mut geo = Geometry::with_capacity(count, 0);
    for i in 0..count {
        let x = (i as f32 / (count - 1) as f32 - 0.5) * length;
        geo.add_point(Vec3::new(x, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
    }
    geo.topology = Some(Topology {
        prims: vec![TopologyPrim {
            kind: "polyline".to_string(),
            points: (0..count as u32).collect(),
            triangles: Vec::new(),
        }],
    });
    geo
}

/// Ceiling for a Path SOP's control points, so a pasted list cannot make the
/// curve sampler walk for minutes.
pub const MAX_CONTROL_POINTS: usize = 512;

/// Parse a Path SOP's `Points` text: each point is three numbers separated by
/// commas or spaces, and points are separated by semicolons or newlines, for
/// example `-2, 0, 0; 0, 1.4, 0; 2, 0, 0`. Tokens that do not form a full
/// triple are ignored.
pub fn control_points(list: &str) -> Vec<Vec3> {
    let mut points = Vec::with_capacity(16);
    for group in list.split([';', '\n']) {
        let numbers = group
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|token| !token.is_empty())
            .filter_map(|token| token.parse::<f32>().ok());
        let mut triple = [0.0_f32; 3];
        for (index, number) in numbers.enumerate() {
            triple[index % 3] = number;
            if index % 3 == 2 {
                points.push(Vec3::new(triple[0], triple[1], triple[2]));
                if points.len() >= MAX_CONTROL_POINTS {
                    return points;
                }
            }
        }
    }
    points
}

/// Cubic Catmull-Rom interpolation between `p1` and `p2`, with `p0` and `p3`
/// as the neighbouring controls.
fn catmull_rom(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    (p1 * 2.0
        + (p2 - p0) * t
        + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
        + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
        * 0.5
}

/// A point-only polyline through `points`, the Path SOP's operator: straight
/// segments when `smooth` is off, otherwise a Catmull-Rom curve sampled
/// `divisions` times per span. Sweep, Copy to Points and the wireframe point
/// crosses consume the point list without a special case.
pub fn path_points(points: &[Vec3], smooth: bool, divisions: u32, closed: bool) -> Geometry {
    let count = points.len();
    let Some(&first) = points.first() else {
        return Geometry::new();
    };
    if count == 1 {
        let mut geo = Geometry::with_capacity(1, 0);
        geo.add_point(first, Vec3::Y, Vec3::ONE, 1.0);
        return geo;
    }
    let samples = if smooth {
        divisions.clamp(1, 64) as usize
    } else {
        1
    };
    let spans = if closed { count } else { count - 1 };
    if spans.saturating_mul(samples).saturating_add(1) > MAX_POINTS {
        return Geometry::new();
    }
    let mut geo = Geometry::with_capacity(spans * samples + 1, 0);
    for span in 0..spans {
        let p1 = points[span];
        let p2 = points[(span + 1) % count];
        if samples == 1 {
            geo.add_point(p1, Vec3::Y, Vec3::ONE, 1.0);
            continue;
        }
        let p0 = if span == 0 {
            if closed { points[count - 1] } else { points[0] }
        } else {
            points[span - 1]
        };
        let p3 = if span + 2 < count {
            points[span + 2]
        } else if closed {
            points[(span + 2) % count]
        } else {
            points[count - 1]
        };
        for step in 0..samples {
            let t = step as f32 / samples as f32;
            geo.add_point(catmull_rom(p0, p1, p2, p3, t), Vec3::Y, Vec3::ONE, 1.0);
        }
    }
    // Finish the curve: the closing point for a closed path, the last control
    // for an open one. Skip it when the final span already landed there.
    let last = if closed { first } else { points[count - 1] };
    let duplicate = geo
        .positions
        .last()
        .is_some_and(|position| position.distance_squared(last) < 1e-12);
    if !duplicate {
        geo.add_point(last, Vec3::Y, Vec3::ONE, 1.0);
    }
    geo.topology = Some(Topology {
        prims: vec![TopologyPrim {
            kind: "polyline".to_string(),
            points: (0..geo.point_count() as u32).collect(),
            triangles: Vec::new(),
        }],
    });
    geo
}

/// Add `position` unless it repeats the previous point, so a walk that visits a
/// shared segment end does not create a double point.
fn push_point(out: &mut Geometry, position: Vec3) {
    let duplicate = out
        .positions
        .last()
        .is_some_and(|last| last.distance_squared(position) < 1e-12);
    if !duplicate {
        out.add_point(position, Vec3::Y, Vec3::ONE, 1.0);
    }
}

/// Total arc length of a point path.
fn path_length(path: &Geometry) -> f32 {
    let mut length = 0.0;
    for pair in path.positions.windows(2) {
        length += pair[0].distance(pair[1]);
    }
    length
}

/// Resample a point path at `points` even arc lengths, the Resample SOP.
pub fn resample(path: &Geometry, points: u32) -> Geometry {
    let positions = &path.positions;
    if positions.len() < 2 {
        return path.clone();
    }
    let count = points.clamp(2, 512) as usize;
    let total = path_length(path);
    if total <= f32::EPSILON {
        return path.clone();
    }
    let mut out = Geometry::with_capacity(count, 0);
    let mut index = 0;
    let mut walked = 0.0;
    for step in 0..count {
        let target = total * step as f32 / (count - 1) as f32;
        while index + 2 < positions.len() {
            let segment = positions[index].distance(positions[index + 1]);
            if walked + segment >= target {
                break;
            }
            walked += segment;
            index += 1;
        }
        let segment = positions[index].distance(positions[index + 1]);
        let t = if segment > f32::EPSILON {
            ((target - walked) / segment).clamp(0.0, 1.0)
        } else {
            0.0
        };
        out.add_point(
            positions[index].lerp(positions[index + 1], t),
            Vec3::Y,
            Vec3::ONE,
            1.0,
        );
    }
    out
}

/// Keep the part of a point path between two arc-length fractions, the Carve
/// SOP: `0..0.5` keeps the first half of the path.
pub fn carve(path: &Geometry, first: f32, last: f32) -> Geometry {
    if !path.curves.is_empty() {
        if let Some(carved) = crate::geometry_types::carve_curve(path, first, last) {
            return carved;
        }
    }
    carve_points(path, first, last)
}

/// Carve an ordinary point path by arc-length fraction, without curve payloads.
pub fn carve_points(path: &Geometry, first: f32, last: f32) -> Geometry {
    let positions = &path.positions;
    if positions.len() < 2 {
        return path.clone();
    }
    let total = path_length(path);
    if total <= f32::EPSILON {
        return path.clone();
    }
    let low = first.min(last).clamp(0.0, 1.0) * total;
    let high = first.max(last).clamp(0.0, 1.0) * total;
    let mut out = Geometry::with_capacity(positions.len() + 2, 0);
    let mut walked = 0.0;
    for pair in positions.windows(2) {
        let segment = pair[0].distance(pair[1]);
        let start = walked;
        let end = walked + segment;
        walked = end;
        if end < low || start > high {
            continue;
        }
        let t = |value: f32| {
            if segment > f32::EPSILON {
                ((value - start) / segment).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let first_point = if start < low {
            pair[0].lerp(pair[1], t(low))
        } else {
            pair[0]
        };
        let last_point = if end > high {
            pair[0].lerp(pair[1], t(high))
        } else {
            pair[1]
        };
        push_point(&mut out, first_point);
        push_point(&mut out, last_point);
    }
    out
}

/// Reverse the point order of a path, the Reverse SOP. Attribute columns and
/// point group indices are reversed too, so a group still names the same points.
pub fn reverse(path: &Geometry) -> Geometry {
    let mut out = path.clone();
    out.positions.reverse();
    out.normals.reverse();
    out.colors.reverse();
    out.pscale.reverse();
    for column in out.attributes.floats.values_mut() {
        column.reverse();
    }
    for column in out.attributes.vectors.values_mut() {
        column.reverse();
    }
    let count = out.point_count() as u32;
    for members in out.groups.points.values_mut() {
        for index in members.iter_mut() {
            *index = count.saturating_sub(1).saturating_sub(*index);
        }
        members.reverse();
    }
    out
}

fn vertex(geo: &Geometry, index: usize) -> (Vec3, Vec3, Vec3) {
    (
        geo.positions[index],
        geo.normals.get(index).copied().unwrap_or(Vec3::Y),
        geo.colors.get(index).copied().unwrap_or(Vec3::ONE),
    )
}

fn interpolate(geo: &Geometry, a: usize, b: usize, t: f32) -> (Vec3, Vec3, Vec3) {
    let (pa, na, ca) = vertex(geo, a);
    let (pb, nb, cb) = vertex(geo, b);
    (
        pa.lerp(pb, t),
        na.lerp(nb, t).normalize_or(Vec3::Y),
        ca.lerp(cb, t),
    )
}

/// Cut the geometry against the plane `axis = value`, keeping the positive or
/// negative side, the Clip SOP. A triangle that crosses the plane is split
/// through its edges, so the cut edge is flat instead of jagged.
pub fn clip(geo: &Geometry, axis: usize, value: f32, positive: bool) -> Geometry {
    let points = geo.point_count();
    let mut out = Geometry::with_capacity(points, geo.tri_count() * 2);
    if points == 0 {
        return out;
    }
    let signed = |index: usize| -> f32 {
        let position = geo.positions[index];
        let coordinate = match axis {
            1 => position.y,
            2 => position.z,
            _ => position.x,
        };
        let distance = coordinate - value;
        if positive { distance } else { -distance }
    };
    for tri in geo.indices.chunks_exact(3) {
        let indices = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        if indices.iter().any(|index| *index >= points) {
            continue;
        }
        let distances = [signed(indices[0]), signed(indices[1]), signed(indices[2])];
        let inside = distances
            .iter()
            .filter(|distance| **distance >= 0.0)
            .count();
        if inside == 3 {
            let a = vertex(geo, indices[0]);
            let b = vertex(geo, indices[1]);
            let c = vertex(geo, indices[2]);
            let (a, b, c) = (
                out.add_point(a.0, a.1, a.2, 1.0),
                out.add_point(b.0, b.1, b.2, 1.0),
                out.add_point(c.0, c.1, c.2, 1.0),
            );
            out.add_tri(a, b, c);
            continue;
        }
        if inside == 0 {
            continue;
        }
        let mut ring: Vec<(Vec3, Vec3, Vec3)> = Vec::with_capacity(4);
        for edge in 0..3 {
            let next = (edge + 1) % 3;
            let (current_index, next_index) = (indices[edge], indices[next]);
            let (current, following) = (distances[edge], distances[next]);
            if current >= 0.0 {
                ring.push(vertex(geo, current_index));
            }
            if (current >= 0.0) != (following >= 0.0) {
                let t = (current / (current - following)).clamp(0.0, 1.0);
                ring.push(interpolate(geo, current_index, next_index, t));
            }
        }
        let mut fan: Vec<u32> = Vec::with_capacity(ring.len());
        for (position, normal, color) in &ring {
            fan.push(out.add_point(*position, *normal, *color, 1.0));
        }
        for corner in 1..fan.len().saturating_sub(1) {
            out.add_tri(fan[0], fan[corner], fan[corner + 1]);
        }
    }
    out
}

/// Grow or shrink a point group across triangle edges, the Group Expand and
/// Group Shrink SOP: a positive count grows the group, a negative count
/// shrinks it, and the result is stored under `name`.
pub fn group_expand(geo: &Geometry, spec: &str, name: &str, steps: i32) -> Geometry {
    let points = geo.point_count();
    let mut out = geo.clone();
    let name = name.trim();
    if points == 0 || name.is_empty() {
        return out;
    }
    let mut members = vec![false; points];
    for index in geo.point_group(spec) {
        if let Some(slot) = members.get_mut(index as usize) {
            *slot = true;
        }
    }
    let mut neighbours: Vec<Vec<u32>> = vec![Vec::new(); points];
    for tri in geo.indices.chunks_exact(3) {
        for edge in 0..3 {
            let a = tri[edge] as usize;
            let b = tri[(edge + 1) % 3] as usize;
            if a >= points || b >= points {
                continue;
            }
            neighbours[a].push(b as u32);
            neighbours[b].push(a as u32);
        }
    }
    let steps = steps.clamp(-16, 16);
    if steps >= 0 {
        for _ in 0..steps {
            let mut grown = members.clone();
            for point in 0..points {
                if !members[point] {
                    continue;
                }
                for neighbour in &neighbours[point] {
                    if let Some(slot) = grown.get_mut(*neighbour as usize) {
                        *slot = true;
                    }
                }
            }
            members = grown;
        }
    } else {
        for _ in 0..(-steps) {
            let mut shrunk = members.clone();
            for point in 0..points {
                if !members[point] {
                    continue;
                }
                if neighbours[point]
                    .iter()
                    .any(|neighbour| members[*neighbour as usize])
                {
                    shrunk[point] = false;
                }
            }
            members = shrunk;
        }
    }
    let result: Vec<u32> = members
        .iter()
        .enumerate()
        .filter(|(_, member)| **member)
        .map(|(index, _)| index as u32)
        .collect();
    out.groups.points.insert(name.to_string(), result);
    out
}

/// Copy a float attribute from the nearest point of `source` onto every point
/// of `target`, the Attribute Transfer SOP. Points further than `distance`
/// keep their value, and a zero distance copies from the nearest point
/// whatever its distance.
pub fn attribute_transfer(
    target: &Geometry,
    source: &Geometry,
    name: &str,
    distance: f32,
) -> Geometry {
    let points = target.point_count();
    let sources = source.point_count();
    let mut out = target.clone();
    if points == 0 || sources == 0 || name.trim().is_empty() {
        return out;
    }
    // The nearest-point search is quadratic, so a large pair of meshes keeps
    // its input rather than stalling the UI thread.
    if points.saturating_mul(sources) > 4_000_000 {
        return out;
    }
    let limit = distance.max(0.0);
    let limit_squared = limit * limit;
    let mut column = Vec::with_capacity(points);
    for point in 0..points {
        let position = target.positions[point];
        let mut nearest = None;
        let mut best = f32::INFINITY;
        for candidate in 0..sources {
            let squared = (position - source.positions[candidate]).length_squared();
            if squared < best {
                best = squared;
                nearest = Some(candidate);
            }
        }
        let value = match nearest {
            Some(candidate) if limit <= f32::EPSILON || best <= limit_squared => {
                source.attributes.float(name, candidate).unwrap_or(0.0)
            }
            _ => target.attributes.float(name, point).unwrap_or(0.0),
        };
        column.push(value);
    }
    out.attributes.floats.insert(name.to_string(), column);
    out
}

/// A capsule around the origin: a cylinder of `height` with hemispherical
/// caps of `radius`, the Capsule SOP.
pub fn capsule_mesh(radius: f32, height: f32, segments: usize) -> Geometry {
    let radius = radius.abs().max(1e-4);
    let half = height.abs() * 0.5;
    let segments = segments.clamp(4, 128);
    let rings = (segments / 2).max(2);
    let mut geo = Geometry::new();
    let mut latitudes: Vec<Vec<u32>> = Vec::with_capacity(rings * 2);
    for step in 0..=rings * 2 {
        let angle =
            -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * step as f32 / (rings * 2) as f32;
        let (sin, cos) = angle.sin_cos();
        let ring_radius = radius * cos;
        // The poles are single points, added after the rings.
        if ring_radius.abs() < 1e-4 {
            continue;
        }
        let y = if sin < 0.0 {
            -half + radius * sin
        } else {
            half + radius * sin
        };
        let mut ring = Vec::with_capacity(segments);
        for around in 0..segments {
            let theta = std::f32::consts::TAU * around as f32 / segments as f32;
            let (sin_theta, cos_theta) = theta.sin_cos();
            let position = Vec3::new(ring_radius * cos_theta, y, ring_radius * sin_theta);
            let normal = Vec3::new(cos * cos_theta, sin, cos * sin_theta).normalize_or(Vec3::Y);
            ring.push(geo.add_point(position, normal, Vec3::ONE, 1.0));
        }
        latitudes.push(ring);
    }
    for pair in latitudes.windows(2) {
        let (bottom, top) = (&pair[0], &pair[1]);
        for step in 0..segments {
            let next = (step + 1) % segments;
            geo.add_polygon(&[bottom[step], top[step], top[next], bottom[next]]);
        }
    }
    let first = latitudes.first().cloned().unwrap_or_default();
    let last = latitudes.last().cloned().unwrap_or_default();
    let bottom = geo.add_point(
        Vec3::new(0.0, -half - radius, 0.0),
        -Vec3::Y,
        Vec3::ONE,
        1.0,
    );
    for step in 0..first.len() {
        let next = (step + 1) % first.len();
        geo.add_polygon(&[bottom, first[step], first[next]]);
    }
    let top = geo.add_point(Vec3::new(0.0, half + radius, 0.0), Vec3::Y, Vec3::ONE, 1.0);
    for step in 0..last.len() {
        let next = (step + 1) % last.len();
        geo.add_polygon(&[top, last[next], last[step]]);
    }
    geo
}

/// Points read from a list of `x y z` triples, the Add SOP. With `polygon`
/// set and at least three points, they form one polygon fanned into
/// triangles.
pub fn add_mesh(text: &str, polygon: bool) -> Geometry {
    let mut geo = Geometry::new();
    let numbers: Vec<f32> = text
        .split(|character: char| {
            !(character.is_ascii_digit()
                || character == '.'
                || character == '-'
                || character == '+')
        })
        .filter(|piece| !piece.is_empty())
        .filter_map(|piece| piece.parse::<f32>().ok())
        .collect();
    let mut points = Vec::with_capacity(numbers.len() / 3);
    for triple in numbers.chunks_exact(3) {
        points.push(geo.add_point(Vec3::from_slice(triple), Vec3::Y, Vec3::ONE, 1.0));
    }
    if polygon && points.len() >= 3 {
        geo.add_polygon(&points);
        geo.compute_normals();
    }
    geo
}

/// Remove degenerate and duplicate triangles, and with `unused` the points
/// no triangle uses, the Clean SOP.
pub fn clean(geo: &Geometry, tolerance: f32, unused: bool) -> Geometry {
    let fused = if tolerance > f32::EPSILON {
        fuse(geo, tolerance)
    } else {
        geo.clone()
    };
    let points = fused.point_count();
    let mut kept: Vec<[u32; 3]> = Vec::with_capacity(fused.tri_count());
    for tri in fused.indices.chunks_exact(3) {
        let indices = [tri[0], tri[1], tri[2]];
        if indices.iter().any(|index| *index as usize >= points) {
            continue;
        }
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
            continue;
        }
        let (pa, _, _) = vertex(&fused, tri[0] as usize);
        let (pb, _, _) = vertex(&fused, tri[1] as usize);
        let (pc, _, _) = vertex(&fused, tri[2] as usize);
        if (pb - pa).cross(pc - pa).length_squared() < 1e-14 {
            continue;
        }
        kept.push(indices);
    }
    if !unused {
        let mut out = fused;
        out.indices.clear();
        for tri in &kept {
            out.add_tri(tri[0], tri[1], tri[2]);
        }
        return out;
    }
    let mut remap = vec![u32::MAX; points];
    let mut out = Geometry::with_capacity(points, kept.len());
    for tri in &kept {
        let mut mapped = [0_u32; 3];
        for (slot, index) in tri.iter().enumerate() {
            if remap[*index as usize] == u32::MAX {
                let (position, normal, color) = vertex(&fused, *index as usize);
                let scale = fused.pscale.get(*index as usize).copied().unwrap_or(1.0);
                remap[*index as usize] = out.add_point(position, normal, color, scale);
            }
            mapped[slot] = remap[*index as usize];
        }
        out.add_tri(mapped[0], mapped[1], mapped[2]);
    }
    out
}

/// Extrude the logical polygons whose points are all in `spec` along their
/// normals by `distance`, the PolyExtrude SOP. Selected faces are lifted and
/// keep their polygon shape; each boundary edge of the selection gets a quad
/// side wall, and unselected faces pass through unchanged.
pub fn poly_extrude(geo: &Geometry, spec: &str, distance: f32) -> Geometry {
    use std::collections::{HashMap, HashSet};

    let points = geo.point_count();
    if points == 0 || geo.tri_count() == 0 || distance.abs() < 1e-8 {
        return geo.clone();
    }
    let member = if spec.trim().is_empty() {
        vec![true; points]
    } else {
        let mut member = vec![false; points];
        for index in geo.point_group(spec) {
            if let Some(slot) = member.get_mut(index as usize) {
                *slot = true;
            }
        }
        member
    };
    let mut source = geo.clone();
    if source.normals.len() != source.positions.len() {
        source.compute_normals();
    }
    let faces = source.logical_polygons();
    let selected: Vec<usize> = faces
        .iter()
        .enumerate()
        .filter(|(_, face)| {
            face.len() >= 3
                && face
                    .iter()
                    .all(|index| (*index as usize) < points && member[*index as usize])
        })
        .map(|(index, _)| index)
        .collect();
    if selected.is_empty() {
        return source;
    }
    let selected_set: HashSet<usize> = selected.iter().copied().collect();
    let mut shared: HashMap<(u32, u32), u32> = HashMap::new();
    for &face_index in &selected {
        let face = &faces[face_index];
        for corner in 0..face.len() {
            let a = face[corner];
            let b = face[(corner + 1) % face.len()];
            *shared.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }

    let mut out = Geometry::with_capacity(points * 2, source.tri_count() * 2);
    for point in 0..points {
        let (position, normal, color) = vertex(&source, point);
        let scale = source.pscale.get(point).copied().unwrap_or(1.0);
        out.add_point(position, normal, color, scale);
    }
    // Lift points in selected faces along their point normal, sharing the
    // lifted point between every selected face that uses it.
    let mut lifted: HashMap<u32, u32> = HashMap::new();
    for &face_index in &selected {
        for &point in &faces[face_index] {
            if lifted.contains_key(&point) {
                continue;
            }
            let normal = source
                .normals
                .get(point as usize)
                .copied()
                .unwrap_or(Vec3::Y);
            let position = source.positions[point as usize] + normal * distance;
            let color = source
                .colors
                .get(point as usize)
                .copied()
                .unwrap_or(Vec3::ONE);
            let scale = source.pscale.get(point as usize).copied().unwrap_or(1.0);
            lifted.insert(point, out.add_point(position, normal, color, scale));
        }
    }
    for (face_index, face) in faces.iter().enumerate() {
        if selected_set.contains(&face_index) {
            let top: Vec<u32> = face.iter().map(|point| lifted[point]).collect();
            out.add_polygon(&top);
        } else {
            out.add_polygon(face);
        }
    }
    for &face_index in &selected {
        let face = &faces[face_index];
        for corner in 0..face.len() {
            let first = face[corner];
            let second = face[(corner + 1) % face.len()];
            if shared
                .get(&(first.min(second), first.max(second)))
                .copied()
                .unwrap_or(0)
                > 1
            {
                continue;
            }
            let (first_top, second_top) = (lifted[&first], lifted[&second]);
            if distance >= 0.0 {
                out.add_polygon(&[first, second, second_top, first_top]);
            } else {
                out.add_polygon(&[second, first, first_top, second_top]);
            }
        }
    }
    out
}

/// Average a float attribute across triangle edges for `iterations`, the
/// Attribute Blur SOP.
pub fn attrib_blur(geo: &Geometry, name: &str, iterations: i32) -> Geometry {
    let points = geo.point_count();
    let mut out = geo.clone();
    let iterations = iterations.clamp(0, 64);
    let name = name.trim();
    if points == 0 || iterations == 0 || name.is_empty() {
        return out;
    }
    let Some(values) = geo.attributes.floats.get(name).cloned() else {
        return out;
    };
    let mut neighbours: Vec<Vec<u32>> = vec![Vec::new(); points];
    for tri in geo.indices.chunks_exact(3) {
        for edge in 0..3 {
            let a = tri[edge] as usize;
            let b = tri[(edge + 1) % 3] as usize;
            if a >= points || b >= points {
                continue;
            }
            neighbours[a].push(b as u32);
            neighbours[b].push(a as u32);
        }
    }
    let mut current = values;
    for _ in 0..iterations {
        let mut next = current.clone();
        for point in 0..points {
            if neighbours[point].is_empty() {
                continue;
            }
            let sum: f32 = neighbours[point]
                .iter()
                .map(|neighbour| current[*neighbour as usize])
                .sum();
            next[point] = (current[point] + sum) / (neighbours[point].len() as f32 + 1.0);
        }
        current = next;
    }
    out.attributes.floats.insert(name.to_string(), current);
    out
}

/// Split polygons into smaller polygons, the Divide SOP. Triangles use the
/// barycentric bricker grid; quads use a bilinear grid of quads; larger
/// n-gons fan from their centre into smaller polygons.
pub fn divide(geo: &Geometry, cuts: i32) -> Geometry {
    let cuts = cuts.clamp(0, 8) as usize;
    let points = geo.point_count();
    if points == 0 || cuts == 0 {
        return geo.clone();
    }
    let steps = cuts + 1;
    let mut out = Geometry::with_capacity(points, geo.tri_count() * steps * steps);
    out.normals = geo.normals.clone();
    out.colors = geo.colors.clone();
    out.pscale = geo.pscale.clone();
    out.attributes = geo.attributes.clone();
    out.groups = geo.groups.clone();
    out.detail_attributes = geo.detail_attributes.clone();
    for face in geo.logical_polygons() {
        if face.iter().any(|index| *index as usize >= points) {
            continue;
        }
        if face.len() == 3 {
            let indices = [face[0] as usize, face[1] as usize, face[2] as usize];
            let (origin, normal, color) = vertex(geo, indices[0]);
            let (to_b, normal_b, color_b) = vertex(geo, indices[1]);
            let (to_c, normal_c, color_c) = vertex(geo, indices[2]);
            let mut grid: Vec<Vec<u32>> = Vec::with_capacity(steps + 1);
            for row in 0..=steps {
                let mut line = Vec::with_capacity(steps + 1 - row);
                for column in 0..=(steps - row) {
                    let i = row as f32 / steps as f32;
                    let j = column as f32 / steps as f32;
                    let a = 1.0 - i - j;
                    let position = origin * a + to_b * i + to_c * j;
                    let normal = (normal * a + normal_b * i + normal_c * j).normalize_or(Vec3::Y);
                    let color = color * a + color_b * i + color_c * j;
                    line.push(out.add_point(position, normal, color, 1.0));
                }
                grid.push(line);
            }
            for row in 0..steps {
                for column in 0..grid[row + 1].len().saturating_sub(1) {
                    out.add_polygon(&[
                        grid[row][column],
                        grid[row + 1][column],
                        grid[row][column + 1],
                    ]);
                    out.add_polygon(&[
                        grid[row + 1][column],
                        grid[row + 1][column + 1],
                        grid[row][column + 1],
                    ]);
                }
                let last = grid[row].len() - 2;
                out.add_polygon(&[grid[row][last], grid[row + 1][last], grid[row][last + 1]]);
            }
        } else if face.len() == 4 {
            let corners = [
                vertex(geo, face[0] as usize),
                vertex(geo, face[1] as usize),
                vertex(geo, face[2] as usize),
                vertex(geo, face[3] as usize),
            ];
            let mut grid: Vec<Vec<u32>> = Vec::with_capacity(steps + 1);
            for row in 0..=steps {
                let mut line = Vec::with_capacity(steps + 1);
                let v = row as f32 / steps as f32;
                for column in 0..=steps {
                    let u = column as f32 / steps as f32;
                    let bottom = corners[0].0.lerp(corners[1].0, u);
                    let top = corners[3].0.lerp(corners[2].0, u);
                    let position = bottom.lerp(top, v);
                    let bottom_n = corners[0].1.lerp(corners[1].1, u);
                    let top_n = corners[3].1.lerp(corners[2].1, u);
                    let normal = bottom_n.lerp(top_n, v).normalize_or(Vec3::Y);
                    let bottom_c = corners[0].2.lerp(corners[1].2, u);
                    let top_c = corners[3].2.lerp(corners[2].2, u);
                    let color = bottom_c.lerp(top_c, v);
                    line.push(out.add_point(position, normal, color, 1.0));
                }
                grid.push(line);
            }
            for row in 0..steps {
                for column in 0..steps {
                    out.add_polygon(&[
                        grid[row][column],
                        grid[row][column + 1],
                        grid[row + 1][column + 1],
                        grid[row + 1][column],
                    ]);
                }
            }
        } else {
            let mut center = Vec3::ZERO;
            let mut normal = Vec3::ZERO;
            let mut color = Vec3::ZERO;
            for point in &face {
                let (position, point_normal, point_color) = vertex(geo, *point as usize);
                center += position;
                normal += point_normal;
                color += point_color;
            }
            let count = face.len() as f32;
            let center = out.add_point(
                center / count,
                normal.normalize_or(Vec3::Y),
                color / count,
                1.0,
            );
            for corner in 0..face.len() {
                let a = face[corner];
                let b = face[(corner + 1) % face.len()];
                out.add_polygon(&[a, b, center]);
            }
        }
    }
    out
}

/// Drop whole polygons until the logical primitive count falls to `percent`
/// of the input, the PolyReduce SOP in its percentage mode. A quad is never
/// split into triangles: the surviving polygons keep their point rings.
pub fn poly_reduce(geo: &Geometry, percent: f32) -> Geometry {
    let faces = geo.logical_polygons();
    if faces.is_empty() || geo.point_count() > 1500 {
        return geo.clone();
    }
    let percent = percent.clamp(1.0, 100.0);
    let target = ((faces.len() as f32) * percent / 100.0).round().max(1.0) as usize;
    if target >= faces.len() {
        return geo.clone();
    }
    // Spread the dropped polygons through the input so a grid keeps an even
    // pattern instead of only its first corner.
    let mut kept_indices = Vec::with_capacity(target);
    for slot in 0..target {
        let index = slot * faces.len() / target;
        if kept_indices.last() != Some(&index) {
            kept_indices.push(index);
        }
    }
    let mut remap = vec![u32::MAX; geo.point_count()];
    let mut sources: Vec<usize> = Vec::new();
    let mut out = Geometry::with_capacity(geo.point_count(), geo.tri_count());
    for index in kept_indices {
        let face = &faces[index];
        let mut ring = Vec::with_capacity(face.len());
        let mut valid = true;
        for point in face {
            let point = *point as usize;
            if point >= geo.point_count() {
                valid = false;
                break;
            }
            if remap[point] == u32::MAX {
                remap[point] = sources.len() as u32;
                sources.push(point);
                out.add_point(
                    geo.positions[point],
                    geo.normals.get(point).copied().unwrap_or(Vec3::Y),
                    geo.colors.get(point).copied().unwrap_or(Vec3::ONE),
                    geo.pscale.get(point).copied().unwrap_or(1.0),
                );
            }
            ring.push(remap[point]);
        }
        if valid && ring.len() >= 3 {
            out.add_polygon(&ring);
        }
    }
    for (name, column) in &geo.attributes.floats {
        out.attributes.floats.insert(
            name.clone(),
            sources
                .iter()
                .map(|source| column.get(*source).copied().unwrap_or(0.0))
                .collect(),
        );
    }
    for (name, column) in &geo.attributes.vectors {
        out.attributes.vectors.insert(
            name.clone(),
            sources
                .iter()
                .map(|source| column.get(*source).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        );
    }
    for (name, members) in &geo.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .filter_map(|member| {
                remap
                    .get(*member as usize)
                    .copied()
                    .filter(|index| *index != u32::MAX)
            })
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        out.groups.points.insert(name.clone(), mapped);
    }
    out.detail_attributes = geo.detail_attributes.clone();
    out
}

/// Close every open boundary loop with a fan around its centroid, the
/// PolyCap SOP. An empty `spec` caps every loop; a group spec caps only the
/// loops whose points are in the group.
pub fn poly_cap(geo: &Geometry, spec: &str) -> Geometry {
    use std::collections::{HashMap, HashSet};

    let points = geo.point_count();
    let mut out = geo.clone();
    if points == 0 {
        return out;
    }
    let mut member = vec![true; points];
    if !spec.trim().is_empty() {
        member = vec![false; points];
        for index in geo.point_group(spec) {
            if let Some(slot) = member.get_mut(index as usize) {
                *slot = true;
            }
        }
    }
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for tri in geo.indices.chunks_exact(3) {
        for edge in 0..3 {
            let a = tri[edge];
            let b = tri[(edge + 1) % 3];
            if a as usize >= points || b as usize >= points {
                continue;
            }
            *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
        }
    }
    let mut boundary: HashMap<u32, Vec<u32>> = HashMap::new();
    for ((a, b), used) in &edges {
        if *used != 1 || !member[*a as usize] || !member[*b as usize] {
            continue;
        }
        boundary.entry(*a).or_default().push(*b);
        boundary.entry(*b).or_default().push(*a);
    }
    let mut visited: HashSet<(u32, u32)> = HashSet::new();
    for start in boundary.keys().copied().collect::<Vec<_>>() {
        let Some(first) = boundary
            .get(&start)
            .and_then(|neighbours| neighbours.first().copied())
        else {
            continue;
        };
        if visited.contains(&(start.min(first), start.max(first))) {
            continue;
        }
        let mut loop_points = vec![start];
        let mut previous = start;
        let mut current = first;
        while current != start && loop_points.len() <= points {
            visited.insert((previous.min(current), previous.max(current)));
            loop_points.push(current);
            let Some(neighbours) = boundary.get(&current) else {
                break;
            };
            let Some(next) = neighbours.iter().copied().find(|next| *next != previous) else {
                break;
            };
            previous = current;
            current = next;
        }
        visited.insert((previous.min(current), previous.max(current)));
        if loop_points.len() < 3 {
            continue;
        }
        let mut centroid = Vec3::ZERO;
        let mut normal = Vec3::ZERO;
        let mut color = Vec3::ZERO;
        for point in &loop_points {
            let (position, point_normal, point_color) = vertex(geo, *point as usize);
            centroid += position;
            normal += point_normal;
            color += point_color;
        }
        let count = loop_points.len() as f32;
        let centroid = centroid / count;
        let normal = normal.normalize_or(Vec3::Y);
        let color = color / count;
        // Order the loop counter-clockwise around the centroid so every fan
        // triangle faces the same way as the surface it closes.
        let axis = {
            let first = geo.positions[loop_points[0] as usize] - centroid;
            let mut axis = first - normal * first.dot(normal);
            if axis.length_squared() < 1e-12 {
                axis = if normal.x.abs() < 0.9 {
                    normal.cross(Vec3::X)
                } else {
                    normal.cross(Vec3::Y)
                };
            }
            axis.normalize()
        };
        let side = normal.cross(axis);
        loop_points.sort_by(|left, right| {
            let left = geo.positions[*left as usize] - centroid;
            let right = geo.positions[*right as usize] - centroid;
            let left = left.dot(side).atan2(left.dot(axis));
            let right = right.dot(side).atan2(right.dot(axis));
            left.partial_cmp(&right)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let center = out.add_point(centroid, normal, color, 1.0);
        let tris: Vec<[u32; 3]> = (0..loop_points.len())
            .map(|corner| {
                let next = (corner + 1) % loop_points.len();
                [center, loop_points[corner], loop_points[next]]
            })
            .collect();
        out.add_polygon_with_triangles(&loop_points, &tris);
    }
    out
}

/// Write a per-point `area` attribute: a third of the summed area of the
/// triangles that use each point, the Measure SOP in its area mode.
pub fn measure_area(geo: &Geometry) -> Geometry {
    let mut out = geo.clone();
    let points = out.point_count();
    if points == 0 {
        return out;
    }
    let mut areas = vec![0.0_f32; points];
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= points) {
            continue;
        }
        let a = geo.positions[tri[0] as usize];
        let b = geo.positions[tri[1] as usize];
        let c = geo.positions[tri[2] as usize];
        let area = (b - a).cross(c - a).length() * 0.5;
        for index in tri {
            areas[*index as usize] += area / 3.0;
        }
    }
    out.attributes.floats.insert("area".to_string(), areas);
    out
}

/// Sort points by a float attribute and renumber everything that names a
/// point, the Sort SOP in its attribute mode.
pub fn sort_by_attribute(geo: &Geometry, name: &str, descending: bool) -> Geometry {
    let points = geo.point_count();
    if points == 0 {
        return geo.clone();
    }
    let values: Vec<f32> = (0..points)
        .map(|point| geo.attributes.float(name, point).unwrap_or(0.0))
        .collect();
    let mut order: Vec<usize> = (0..points).collect();
    order.sort_by(|left, right| {
        let ordering = values[*left]
            .partial_cmp(&values[*right])
            .unwrap_or(std::cmp::Ordering::Equal);
        if descending {
            ordering.reverse()
        } else {
            ordering
        }
    });
    let mut remap = vec![0_u32; points];
    for (new, old) in order.iter().enumerate() {
        remap[*old] = new as u32;
    }
    let mut out = Geometry::with_capacity(points, geo.tri_count());
    for old in &order {
        let normal = geo.normals.get(*old).copied().unwrap_or(Vec3::Y);
        let color = geo.colors.get(*old).copied().unwrap_or(Vec3::ONE);
        let scale = geo.pscale.get(*old).copied().unwrap_or(1.0);
        out.add_point(geo.positions[*old], normal, color, scale);
    }
    for tri in geo.indices.chunks_exact(3) {
        if tri.iter().any(|index| *index as usize >= points) {
            continue;
        }
        out.add_tri(
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        );
    }
    for (attribute, column) in &geo.attributes.floats {
        let mut sorted = Vec::with_capacity(points);
        for old in &order {
            sorted.push(column.get(*old).copied().unwrap_or(0.0));
        }
        out.attributes.floats.insert(attribute.clone(), sorted);
    }
    for (attribute, column) in &geo.attributes.vectors {
        let mut sorted = Vec::with_capacity(points);
        for old in &order {
            sorted.push(column.get(*old).copied().unwrap_or(Vec3::ZERO));
        }
        out.attributes.vectors.insert(attribute.clone(), sorted);
    }
    for (group, members) in &geo.groups.points {
        let mut mapped: Vec<u32> = members
            .iter()
            .filter(|index| (**index as usize) < points)
            .map(|index| remap[*index as usize])
            .collect();
        mapped.sort_unstable();
        mapped.dedup();
        out.groups.points.insert(group.clone(), mapped);
    }
    out
}

/// Push every point along its normal by `distance`, the Peak SOP. A negative
/// distance peaks inward.
pub fn peak(geo: &Geometry, distance: f32) -> Geometry {
    let mut out = geo.clone();
    for index in 0..out.positions.len() {
        let normal = out.normals.get(index).copied().unwrap_or(Vec3::Y);
        out.positions[index] += normal * distance;
    }
    out
}

/// Copy the geometry `copies` times, stepping the translate, rotate and scale
/// for every copy, the Copy and Transform SOP.
pub fn copy_and_transform(
    geo: &Geometry,
    copies: u32,
    translate: Vec3,
    rotate: Vec3,
    scale: f32,
) -> Geometry {
    let copies = copies.clamp(1, 64) as usize;
    let step = scale.max(0.0001);
    let mut parts: Vec<Geometry> = Vec::with_capacity(copies);
    let mut offset = Vec3::ZERO;
    let mut angle = Vec3::ZERO;
    let mut size = 1.0_f32;
    for _ in 0..copies {
        let rotation = glam::Quat::from_euler(
            glam::EulerRot::XYZ,
            angle.x.to_radians(),
            angle.y.to_radians(),
            angle.z.to_radians(),
        );
        let matrix = Mat4::from_scale_rotation_translation(Vec3::splat(size), rotation, offset);
        parts.push(geo.transformed(matrix, Vec3::ONE));
        offset += translate;
        angle += rotate;
        size *= step;
    }
    let refs: Vec<&Geometry> = parts.iter().collect();
    Geometry::merged(&refs)
}

/// Project a planar UV set along an axis, the UV Project SOP in its planar
/// mode: the result is the `uv` vector attribute, `u` and `v` normalised to
/// the geometry bounds.
pub fn uv_project(geo: &Geometry, axis: usize) -> Geometry {
    let points = geo.point_count();
    let mut out = geo.clone();
    if points == 0 {
        return out;
    }
    let bounds = geo.bounds();
    let size = bounds.size().max(Vec3::splat(0.0001));
    let mut column = Vec::with_capacity(points);
    for point in 0..points {
        let position = geo.positions[point] - bounds.min;
        let uv = match axis {
            1 => Vec3::new(position.z / size.z, position.y / size.y, 0.0),
            2 => Vec3::new(position.x / size.x, position.y / size.y, 0.0),
            _ => Vec3::new(position.x / size.x, position.z / size.z, 0.0),
        };
        column.push(uv);
    }
    out.attributes.vectors.insert("uv".to_string(), column);
    out
}

/// Delete the points a group spec names, keeping the triangles that survive
/// with their remaining corners renumbered, the Delete SOP. Attribute columns
/// shrink with the point list either way.
pub fn delete_points(geo: &Geometry, spec: &str) -> Geometry {
    let count = geo.point_count();
    if count == 0 {
        return Geometry::new();
    }
    // An empty pattern deletes nothing, which is what Delete does with an
    // empty group field, unlike a group field elsewhere where empty means all.
    if spec.trim().is_empty() {
        return geo.clone();
    }
    let doomed = geo.point_group(spec);
    if doomed.is_empty() {
        return geo.clone();
    }
    let mut keep = vec![true; count];
    for index in &doomed {
        if let Some(slot) = keep.get_mut(*index as usize) {
            *slot = false;
        }
    }
    let mut remap = vec![u32::MAX; count];
    let mut out = Geometry::with_capacity(count.saturating_sub(doomed.len()), geo.tri_count());
    for point in 0..count {
        if !keep[point] {
            continue;
        }
        let normal = geo.normals.get(point).copied().unwrap_or(Vec3::Y);
        let color = geo.colors.get(point).copied().unwrap_or(Vec3::ONE);
        let scale = geo.pscale.get(point).copied().unwrap_or(1.0);
        remap[point] = out.add_point(geo.positions[point], normal, color, scale);
    }
    for tri in geo.indices.chunks_exact(3) {
        let (a, b, c) = (
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        );
        if a != u32::MAX && b != u32::MAX && c != u32::MAX {
            out.add_tri(a, b, c);
        }
    }
    for (name, column) in &geo.attributes.floats {
        for point in 0..count {
            if keep[point] {
                let value = column.get(point).copied().unwrap_or(0.0);
                let name = name.as_str();
                out.attributes
                    .floats
                    .entry(name.to_string())
                    .or_default()
                    .push(value);
            }
        }
    }
    for (name, column) in &geo.attributes.vectors {
        for point in 0..count {
            if keep[point] {
                let value = column.get(point).copied().unwrap_or(Vec3::ZERO);
                out.attributes
                    .vectors
                    .entry(name.clone())
                    .or_default()
                    .push(value);
            }
        }
    }
    for (name, members) in &geo.groups.points {
        let mut kept = Vec::with_capacity(members.len());
        for index in members {
            if let Some(mapped) = remap.get(*index as usize) {
                if *mapped != u32::MAX {
                    kept.push(*mapped);
                }
            }
        }
        kept.sort_unstable();
        kept.dedup();
        out.groups.points.insert(name.clone(), kept);
    }
    if let Some(topology) = geo.active_topology().cloned() {
        let mut prims = Vec::new();
        for prim in topology.prims {
            if !prim.triangles.is_empty() {
                let mut triangles = Vec::new();
                for tri in &prim.triangles {
                    let mapped = [
                        remap.get(tri[0] as usize).copied().unwrap_or(u32::MAX),
                        remap.get(tri[1] as usize).copied().unwrap_or(u32::MAX),
                        remap.get(tri[2] as usize).copied().unwrap_or(u32::MAX),
                    ];
                    if mapped.iter().all(|index| *index != u32::MAX) {
                        triangles.push(mapped);
                    }
                }
                if !triangles.is_empty() {
                    let mut points = Vec::new();
                    for point in &prim.points {
                        let mapped = remap.get(*point as usize).copied().unwrap_or(u32::MAX);
                        if mapped != u32::MAX && !points.contains(&mapped) {
                            points.push(mapped);
                        }
                    }
                    prims.push(TopologyPrim {
                        kind: prim.kind,
                        points,
                        triangles,
                    });
                }
            } else if prim.is_polyline() {
                let points: Vec<u32> = prim
                    .points
                    .iter()
                    .filter_map(|point| {
                        remap
                            .get(*point as usize)
                            .copied()
                            .filter(|mapped| *mapped != u32::MAX)
                    })
                    .collect();
                if points.len() >= 2 {
                    prims.push(TopologyPrim {
                        kind: prim.kind,
                        points,
                        triangles: Vec::new(),
                    });
                }
            } else {
                let mapped: Option<Vec<u32>> = prim
                    .points
                    .iter()
                    .map(|point| {
                        remap
                            .get(*point as usize)
                            .copied()
                            .filter(|mapped| *mapped != u32::MAX)
                    })
                    .collect();
                if let Some(points) = mapped {
                    if points.len() >= 3 {
                        prims.push(TopologyPrim {
                            kind: prim.kind,
                            points,
                            triangles: Vec::new(),
                        });
                    }
                }
            }
        }
        out.topology = Some(Topology { prims });
    }
    out
}

/// Weld points closer than `distance` into one point with averaged position
/// and normals, the Fuse SOP with its unique-points mode.
pub fn fuse(geo: &Geometry, distance: f32) -> Geometry {
    let count = geo.point_count();
    if count == 0 {
        return Geometry::new();
    }
    let tolerance = distance.max(0.0);
    if tolerance <= f32::EPSILON {
        return geo.clone();
    }
    // Greedy welding: the first point keeps the merged value, later points
    // within tolerance join it.
    let mut target = vec![usize::MAX; count];
    let mut positions: Vec<Vec3> = Vec::with_capacity(count);
    let mut totals: Vec<(Vec3, Vec3, usize)> = Vec::with_capacity(count);
    for point in 0..count {
        let position = geo.positions[point];
        let mut merged = None;
        for (index, existing) in positions.iter().enumerate() {
            if existing.distance(position) <= tolerance {
                merged = Some(index);
                break;
            }
        }
        let index = match merged {
            Some(index) => index,
            None => {
                positions.push(position);
                totals.push((Vec3::ZERO, Vec3::ZERO, 0));
                positions.len() - 1
            }
        };
        target[point] = index;
        let normal = geo.normals.get(point).copied().unwrap_or(Vec3::Y);
        let entry = &mut totals[index];
        entry.0 += position;
        entry.1 += normal;
        entry.2 += 1;
    }
    let mut out = Geometry::with_capacity(positions.len(), geo.tri_count());
    for (position, normal, weight) in &totals {
        let weight = (*weight).max(1) as f32;
        out.add_point(
            *position / weight,
            normal.normalize_or(Vec3::Y),
            Vec3::ONE,
            1.0,
        );
    }
    for tri in geo.indices.chunks_exact(3) {
        let (a, b, c) = (
            target[tri[0] as usize] as u32,
            target[tri[1] as usize] as u32,
            target[tri[2] as usize] as u32,
        );
        if a != b && b != c && a != c {
            out.add_tri(a, b, c);
        }
    }
    out
}

/// Voxel remesh: sample the surface into an occupancy grid and rebuild a
/// watertight quad shell along the occupied cell boundaries. A smaller voxel
/// size keeps more detail; the blocky silhouette is the volume's.
pub fn remesh(geo: &Geometry, voxel: f32) -> Geometry {
    if geo.indices.is_empty() || voxel <= f32::EPSILON {
        return geo.clone();
    }
    let bounds = geo.bounds();
    if !bounds.is_valid() {
        return geo.clone();
    }
    let mut voxel = voxel.max(1e-4);
    let dims_for = |voxel: f32| -> [usize; 3] {
        let size = bounds.max - bounds.min;
        [
            (size.x / voxel).ceil() as usize + 1,
            (size.y / voxel).ceil() as usize + 1,
            (size.z / voxel).ceil() as usize + 1,
        ]
    };
    while dims_for(voxel).iter().product::<usize>() > 2_000_000 {
        voxel *= 1.5;
    }
    let dims = dims_for(voxel);
    let cell = |index: [usize; 3]| (index[2] * dims[1] + index[1]) * dims[0] + index[0];
    let mut occupied = vec![false; dims[0] * dims[1] * dims[2]];
    let min = bounds.min;
    let mark = |point: Vec3, occupied: &mut Vec<bool>| {
        let local = (point - min) / voxel;
        let index = [
            (local.x.floor().max(0.0) as usize).min(dims[0] - 1),
            (local.y.floor().max(0.0) as usize).min(dims[1] - 1),
            (local.z.floor().max(0.0) as usize).min(dims[2] - 1),
        ];
        occupied[cell(index)] = true;
    };
    for tri in geo.indices.chunks_exact(3) {
        let a = geo.positions[tri[0] as usize];
        let b = geo.positions[tri[1] as usize];
        let c = geo.positions[tri[2] as usize];
        let longest = (a - b).length().max((b - c).length()).max((c - a).length());
        let steps = ((longest / (voxel * 0.5)).ceil() as usize).clamp(1, 64);
        for row in 0..=steps {
            for column in 0..=(steps - row) {
                let u = row as f32 / steps as f32;
                let v = column as f32 / steps as f32;
                let w = 1.0 - u - v;
                mark(a * u + b * v + c * w, &mut occupied);
            }
        }
    }

    let mut out = Geometry::new();
    let mut corners: std::collections::HashMap<[i32; 3], u32> = Default::default();
    let mut corner_point = |out: &mut Geometry, corner: [i32; 3]| -> u32 {
        *corners.entry(corner).or_insert_with(|| {
            out.add_point(
                min + Vec3::new(corner[0] as f32, corner[1] as f32, corner[2] as f32) * voxel,
                Vec3::Y,
                Vec3::ONE,
                1.0,
            )
        })
    };
    // Each of the six cell faces, as the four corners of a quad.
    let faces: [([i32; 3], [[i32; 3]; 4]); 6] = [
        ([1, 0, 0], [[1, 0, 0], [1, 1, 0], [1, 1, 1], [1, 0, 1]]),
        ([-1, 0, 0], [[0, 0, 0], [0, 0, 1], [0, 1, 1], [0, 1, 0]]),
        ([0, 1, 0], [[0, 1, 0], [0, 1, 1], [1, 1, 1], [1, 1, 0]]),
        ([0, -1, 0], [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]]),
        ([0, 0, 1], [[0, 0, 1], [1, 0, 1], [1, 1, 1], [0, 1, 1]]),
        ([0, 0, -1], [[0, 0, 0], [0, 1, 0], [1, 1, 0], [1, 0, 0]]),
    ];
    for x in 0..dims[0] {
        for y in 0..dims[1] {
            for z in 0..dims[2] {
                let index = [x, y, z];
                if !occupied[cell(index)] {
                    continue;
                }
                for (direction, offsets) in &faces {
                    let neighbour = [
                        x as i32 + direction[0],
                        y as i32 + direction[1],
                        z as i32 + direction[2],
                    ];
                    let filled = neighbour[0] >= 0
                        && neighbour[1] >= 0
                        && neighbour[2] >= 0
                        && (neighbour[0] as usize) < dims[0]
                        && (neighbour[1] as usize) < dims[1]
                        && (neighbour[2] as usize) < dims[2]
                        && occupied[cell([
                            neighbour[0] as usize,
                            neighbour[1] as usize,
                            neighbour[2] as usize,
                        ])];
                    if filled {
                        continue;
                    }
                    let quad = offsets.map(|offset| {
                        corner_point(
                            &mut out,
                            [
                                x as i32 + offset[0],
                                y as i32 + offset[1],
                                z as i32 + offset[2],
                            ],
                        )
                    });
                    let normal = (out.positions[quad[1] as usize]
                        - out.positions[quad[0] as usize])
                        .cross(out.positions[quad[2] as usize] - out.positions[quad[0] as usize]);
                    let facing = Vec3::new(
                        direction[0] as f32,
                        direction[1] as f32,
                        direction[2] as f32,
                    );
                    let quad = if normal.dot(facing) < 0.0 {
                        [quad[0], quad[3], quad[2], quad[1]]
                    } else {
                        quad
                    };
                    out.add_polygon(&quad);
                }
            }
        }
    }
    out.compute_normals();
    out
}

/// Bevel every hard corner with an inset ring: each triangle shrinks toward
/// its centroid by `distance`, a quad bridges each shared edge between the two
/// insets, and boundary edges get a closing strip. The triangle-only model
/// gets Houdini's chamfered silhouette even though the result stays triangles.
pub fn poly_bevel(geo: &Geometry, distance: f32) -> Geometry {
    let distance = distance.max(0.0);
    if geo.tri_count() == 0 || distance <= f32::EPSILON {
        return geo.clone();
    }
    let faces = geo.logical_polygons();
    if faces.is_empty() {
        return geo.clone();
    }
    let mut out = Geometry::new();
    out.positions = geo.positions.clone();
    out.normals = geo.normals.clone();
    out.colors = geo.colors.clone();
    out.pscale = geo.pscale.clone();

    // Inset ring per face, plus the edge each face contributes.
    let mut lookup: HashMap<(usize, u32), u32> = HashMap::new();
    let mut edges: HashMap<(u32, u32), Vec<(usize, u32, u32)>> = Default::default();
    for (face_index, face) in faces.iter().enumerate() {
        if face.len() < 3
            || face
                .iter()
                .any(|index| *index as usize >= geo.point_count())
        {
            continue;
        }
        let centroid = face
            .iter()
            .map(|index| geo.positions[*index as usize])
            .sum::<Vec3>()
            / face.len() as f32;
        let mut ring = Vec::with_capacity(face.len());
        for &index in face {
            let position = geo.positions[index as usize];
            let to_center = centroid - position;
            let length = to_center.length();
            let factor = if length > f32::EPSILON {
                (distance / length).min(0.9)
            } else {
                0.0
            };
            let point = out.add_point(
                position + to_center * factor,
                geo.normals.get(index as usize).copied().unwrap_or(Vec3::Y),
                geo.colors.get(index as usize).copied().unwrap_or(Vec3::ONE),
                geo.pscale.get(index as usize).copied().unwrap_or(1.0),
            );
            ring.push(point);
            lookup.insert((face_index, index), point);
        }
        for corner in 0..face.len() {
            let a = face[corner];
            let b = face[(corner + 1) % face.len()];
            let key = if a < b { (a, b) } else { (b, a) };
            edges.entry(key).or_default().push((face_index, a, b));
        }
        out.add_polygon(&ring);
    }

    for list in edges.values() {
        let Some(&(face, a, b)) = list.first() else {
            continue;
        };
        let Some(own_a) = lookup.get(&(face, a)).copied() else {
            continue;
        };
        let Some(own_b) = lookup.get(&(face, b)).copied() else {
            continue;
        };
        if let Some(&(other, other_a, other_b)) = list.get(1) {
            let (Some(other_a), Some(other_b)) = (
                lookup.get(&(other, other_a)).copied(),
                lookup.get(&(other, other_b)).copied(),
            ) else {
                continue;
            };
            out.add_polygon(&[own_a, own_b, other_b, other_a]);
        } else {
            out.add_polygon(&[a, b, own_b, own_a]);
        }
    }

    // New points default their attributes; keep the original columns aligned.
    let points = out.point_count();
    for (name, column) in &geo.attributes.floats {
        let mut column = column.clone();
        column.resize(points, 0.0);
        out.attributes.floats.insert(name.clone(), column);
    }
    for (name, column) in &geo.attributes.vectors {
        let mut column = column.clone();
        column.resize(points, Vec3::ZERO);
        out.attributes.vectors.insert(name.clone(), column);
    }
    out.groups = geo.groups.clone();
    out.compute_normals();
    out
}

/// Dissolve collapses edges shorter than `distance` whose endpoints are in the
/// group, welding them to their midpoint. On a dense mesh this removes the
/// points the short edges introduced, Houdini's edge dissolve at our
/// triangle-only level.
pub fn dissolve(geo: &Geometry, group: &str, distance: f32) -> Geometry {
    let count = geo.point_count();
    let distance = distance.max(0.0);
    if count == 0 || geo.indices.is_empty() || distance <= f32::EPSILON {
        return geo.clone();
    }
    let members = geo.point_group(group);
    let selected = |index: u32| members.binary_search(&index).is_ok();
    let mut parent: Vec<u32> = (0..count as u32).collect();
    fn find(parent: &mut [u32], mut index: u32) -> u32 {
        while parent[index as usize] != index {
            parent[index as usize] = parent[parent[index as usize] as usize];
            index = parent[index as usize];
        }
        index
    }
    let mut collapsed = 0;
    for tri in geo.indices.chunks_exact(3) {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if !selected(a) || !selected(b) {
                continue;
            }
            if geo.positions[a as usize].distance(geo.positions[b as usize]) > distance {
                continue;
            }
            let root_a = find(&mut parent, a);
            let root_b = find(&mut parent, b);
            if root_a != root_b {
                parent[root_a as usize] = root_b;
                collapsed += 1;
            }
        }
    }
    if collapsed == 0 {
        return geo.clone();
    }
    let mut roots: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    for point in 0..count as u32 {
        roots
            .entry(find(&mut parent, point))
            .or_default()
            .push(point);
    }
    let mut remap = vec![u32::MAX; count];
    let mut sources: Vec<u32> = Vec::with_capacity(roots.len());
    let mut out = Geometry::new();
    for (root, points) in &roots {
        sources.push(*root);
        let mut position = Vec3::ZERO;
        let mut normal = Vec3::ZERO;
        for point in points {
            position += geo.positions[*point as usize];
            normal += geo.normals[*point as usize];
        }
        let weight = points.len() as f32;
        let index = out.add_point(
            position / weight,
            normal.normalize_or(Vec3::Y),
            geo.colors[*root as usize],
            geo.pscale[*root as usize],
        );
        for point in points {
            remap[*point as usize] = index;
        }
    }
    for tri in geo.indices.chunks_exact(3) {
        let (a, b, c) = (
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        );
        if a != b && b != c && a != c {
            out.add_tri(a, b, c);
        }
    }
    for (name, column) in &geo.attributes.floats {
        out.attributes.floats.insert(
            name.clone(),
            sources
                .iter()
                .map(|source| column.get(*source as usize).copied().unwrap_or(0.0))
                .collect(),
        );
    }
    for (name, column) in &geo.attributes.vectors {
        out.attributes.vectors.insert(
            name.clone(),
            sources
                .iter()
                .map(|source| column.get(*source as usize).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        );
    }
    for (name, points) in &geo.groups.points {
        let mut mapped: Vec<u32> = points.iter().map(|point| remap[*point as usize]).collect();
        mapped.sort_unstable();
        mapped.dedup();
        if !mapped.is_empty() {
            out.groups.points.insert(name.clone(), mapped);
        }
    }
    out
}

/// UV Unwrap: a Tutte embedding per connected island. Boundary points go on a
/// unit circle by arc length and interior points settle at the average of
/// their neighbours, which is Houdini's unwrap without the LSCM optimisation.
/// Closed islands fall back to a planar projection along their thinnest axis.
pub fn uv_unwrap(geo: &Geometry, name: &str) -> Geometry {
    let name = name.trim();
    let count = geo.point_count();
    if name.is_empty() || count == 0 || geo.indices.is_empty() {
        return geo.clone();
    }
    let mut adjacency: Vec<Vec<u32>> = vec![Vec::new(); count];
    let mut edge_count: std::collections::HashMap<(u32, u32), usize> = Default::default();
    for tri in geo.indices.chunks_exact(3) {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            adjacency[a as usize].push(b);
            adjacency[b as usize].push(a);
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_count.entry(key).or_default() += 1;
        }
    }
    for neighbours in &mut adjacency {
        neighbours.sort_unstable();
        neighbours.dedup();
    }

    let mut component = vec![usize::MAX; count];
    let mut islands = 0;
    for start in 0..count {
        if component[start] != usize::MAX {
            continue;
        }
        let mut stack = vec![start as u32];
        component[start] = islands;
        while let Some(point) = stack.pop() {
            for &neighbour in &adjacency[point as usize] {
                if component[neighbour as usize] == usize::MAX {
                    component[neighbour as usize] = islands;
                    stack.push(neighbour);
                }
            }
        }
        islands += 1;
    }

    let mut uv = vec![glam::Vec2::ZERO; count];
    for island in 0..islands {
        let members: Vec<u32> = (0..count as u32)
            .filter(|point| component[*point as usize] == island)
            .collect();
        let boundary: Vec<u32> = members
            .iter()
            .copied()
            .filter(|point| {
                adjacency[*point as usize].iter().any(|neighbour| {
                    let key = if *point < *neighbour {
                        (*point, *neighbour)
                    } else {
                        (*neighbour, *point)
                    };
                    edge_count.get(&key).copied().unwrap_or(0) == 1
                })
            })
            .collect();
        if boundary.len() >= 3 {
            // Put the boundary on a circle in perimeter order.
            let ordered = boundary_loop(&boundary, &adjacency, &edge_count)
                .unwrap_or_else(|| boundary.clone());
            let total = ordered.len().max(1) as f32;
            for (index, point) in ordered.iter().enumerate() {
                let angle = index as f32 / total * std::f32::consts::TAU;
                uv[*point as usize] =
                    glam::Vec2::new(0.5 + 0.5 * angle.cos(), 0.5 + 0.5 * angle.sin());
            }
            for _ in 0..200 {
                for &point in &members {
                    if boundary.contains(&point) {
                        continue;
                    }
                    let neighbours = &adjacency[point as usize];
                    if neighbours.is_empty() {
                        continue;
                    }
                    let mut sum = glam::Vec2::ZERO;
                    for &neighbour in neighbours {
                        sum += uv[neighbour as usize];
                    }
                    uv[point as usize] = sum / neighbours.len() as f32;
                }
            }
        } else {
            // Closed island: project along the axis it is thinnest on.
            let mut low = Vec3::splat(f32::INFINITY);
            let mut high = Vec3::splat(f32::NEG_INFINITY);
            for &point in &members {
                let position = geo.positions[point as usize];
                low = low.min(position);
                high = high.max(position);
            }
            let size = high - low;
            let drop = if size.x <= size.y && size.x <= size.z {
                0
            } else if size.y <= size.z {
                1
            } else {
                2
            };
            let span = size.max_element().max(f32::EPSILON);
            for &point in &members {
                let local = (geo.positions[point as usize] - low) / span;
                uv[point as usize] = match drop {
                    0 => glam::Vec2::new(local.z, local.y),
                    1 => glam::Vec2::new(local.x, local.z),
                    _ => glam::Vec2::new(local.x, local.y),
                };
            }
        }
    }

    let mut out = geo.clone();
    let column: Vec<Vec3> = uv
        .iter()
        .map(|value| Vec3::new(value.x, value.y, 0.0))
        .collect();
    out.attributes.vectors.insert(name.to_string(), column);
    out
}

/// Follow boundary edges from `start`, visiting each boundary point once.
fn boundary_loop(
    boundary: &[u32],
    adjacency: &[Vec<u32>],
    edge_count: &std::collections::HashMap<(u32, u32), usize>,
) -> Option<Vec<u32>> {
    let is_boundary = |a: u32, b: u32| {
        let key = if a < b { (a, b) } else { (b, a) };
        edge_count.get(&key).copied().unwrap_or(0) == 1
    };
    let mut visited = std::collections::HashSet::new();
    let mut order = Vec::with_capacity(boundary.len());
    let mut current = boundary[0];
    loop {
        if !visited.insert(current) {
            break;
        }
        order.push(current);
        let Some(next) = adjacency[current as usize]
            .iter()
            .copied()
            .find(|neighbour| is_boundary(current, *neighbour) && !visited.contains(neighbour))
        else {
            break;
        };
        current = next;
    }
    if order.len() < 3 {
        return None;
    }
    Some(order)
}

/// A thin, three-sided tube between two points. Camera frustums and light
/// gizmos use this instead of unbounded screen-space lines, so they depth-sort
/// and shade like the rest of the scene.
pub fn segment_mesh(a: Vec3, b: Vec3, radius: f32, sides: u32) -> Geometry {
    let direction = (b - a).normalize_or_zero();
    if direction == Vec3::ZERO {
        return Geometry::new();
    }
    let sides = sides.clamp(3, 16) as usize;
    let radius = radius.max(0.0005);
    let reference = if direction.dot(Vec3::Y).abs() > 0.95 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let right = direction.cross(reference).normalize_or(Vec3::X);
    let up = right.cross(direction).normalize_or(Vec3::Z);
    let mut geo = Geometry::with_capacity(sides * 2 + 2, sides * 2);

    let ring = |center: Vec3, geo: &mut Geometry| {
        let mut first = 0;
        for i in 0..sides {
            let angle = std::f32::consts::TAU * i as f32 / sides as f32;
            let normal = right * angle.cos() + up * angle.sin();
            let index = geo.add_point(center + normal * radius, normal, Vec3::ONE, 1.0);
            if i == 0 {
                first = index;
            }
        }
        first
    };
    let start = ring(a, &mut geo);
    let end = ring(b, &mut geo);
    for i in 0..sides as u32 {
        let next = (i + 1) % sides as u32;
        let a0 = start + i;
        let b0 = start + next;
        let a1 = end + i;
        let b1 = end + next;
        geo.add_polygon(&[a0, b0, b1, a1]);
    }
    // Proper end caps: one n-gon per ring (a quad when Sides is four).
    let start_cap: Vec<u32> = (start..start + sides as u32).collect();
    geo.add_polygon(&start_cap);
    let mut end_cap: Vec<u32> = (end..end + sides as u32).collect();
    end_cap.reverse();
    geo.add_polygon(&end_cap);
    geo
}

/// The five Platonic solids, flat shaded and oriented outward.
pub fn platonic_mesh(shape: usize, radius: f32) -> Geometry {
    let radius = radius.max(0.001);
    let (vertices, faces): (Vec<Vec3>, Vec<[u32; 3]>) = match shape {
        1 => {
            let side = radius * 2.0 / 3.0_f32.sqrt();
            return box_mesh(Vec3::splat(side), 1);
        }
        2 => (
            vec![
                Vec3::X,
                Vec3::NEG_X,
                Vec3::Y,
                Vec3::NEG_Y,
                Vec3::Z,
                Vec3::NEG_Z,
            ],
            vec![
                [0, 2, 4],
                [2, 1, 4],
                [1, 3, 4],
                [3, 0, 4],
                [2, 0, 5],
                [1, 2, 5],
                [3, 1, 5],
                [0, 3, 5],
            ],
        ),
        3 => {
            let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
            let r = 1.0 / t;
            (
                vec![
                    Vec3::new(-1.0, -1.0, -1.0),
                    Vec3::new(-1.0, -1.0, 1.0),
                    Vec3::new(-1.0, 1.0, -1.0),
                    Vec3::new(-1.0, 1.0, 1.0),
                    Vec3::new(1.0, -1.0, -1.0),
                    Vec3::new(1.0, -1.0, 1.0),
                    Vec3::new(1.0, 1.0, -1.0),
                    Vec3::new(1.0, 1.0, 1.0),
                    Vec3::new(0.0, -r, -t),
                    Vec3::new(0.0, -r, t),
                    Vec3::new(0.0, r, -t),
                    Vec3::new(0.0, r, t),
                    Vec3::new(-r, -t, 0.0),
                    Vec3::new(-r, t, 0.0),
                    Vec3::new(r, -t, 0.0),
                    Vec3::new(r, t, 0.0),
                    Vec3::new(-t, 0.0, -r),
                    Vec3::new(t, 0.0, -r),
                    Vec3::new(-t, 0.0, r),
                    Vec3::new(t, 0.0, r),
                ],
                vec![
                    [3, 11, 7],
                    [3, 7, 15],
                    [3, 15, 13],
                    [7, 19, 17],
                    [7, 17, 6],
                    [7, 6, 15],
                    [17, 4, 8],
                    [17, 8, 10],
                    [17, 10, 6],
                    [8, 0, 16],
                    [8, 16, 2],
                    [8, 2, 10],
                    [0, 12, 1],
                    [0, 1, 18],
                    [0, 18, 16],
                    [6, 10, 2],
                    [6, 2, 13],
                    [6, 13, 15],
                    [2, 16, 18],
                    [2, 18, 3],
                    [2, 3, 13],
                    [18, 1, 9],
                    [18, 9, 11],
                    [18, 11, 3],
                    [4, 14, 12],
                    [4, 12, 0],
                    [4, 0, 8],
                    [11, 9, 5],
                    [11, 5, 19],
                    [11, 19, 7],
                    [19, 5, 14],
                    [19, 14, 4],
                    [19, 4, 17],
                    [1, 12, 14],
                    [1, 14, 5],
                    [1, 5, 9],
                ],
            )
        }
        4 => {
            let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
            (
                vec![
                    Vec3::new(-1.0, t, 0.0),
                    Vec3::new(1.0, t, 0.0),
                    Vec3::new(-1.0, -t, 0.0),
                    Vec3::new(1.0, -t, 0.0),
                    Vec3::new(0.0, -1.0, t),
                    Vec3::new(0.0, 1.0, t),
                    Vec3::new(0.0, -1.0, -t),
                    Vec3::new(0.0, 1.0, -t),
                    Vec3::new(t, 0.0, -1.0),
                    Vec3::new(t, 0.0, 1.0),
                    Vec3::new(-t, 0.0, -1.0),
                    Vec3::new(-t, 0.0, 1.0),
                ],
                vec![
                    [0, 11, 5],
                    [0, 5, 1],
                    [0, 1, 7],
                    [0, 7, 10],
                    [0, 10, 11],
                    [1, 5, 9],
                    [5, 11, 4],
                    [11, 10, 2],
                    [10, 7, 6],
                    [7, 1, 8],
                    [3, 9, 4],
                    [3, 4, 2],
                    [3, 2, 6],
                    [3, 6, 8],
                    [3, 8, 9],
                    [4, 9, 5],
                    [2, 4, 11],
                    [6, 2, 10],
                    [8, 6, 7],
                    [9, 8, 1],
                ],
            )
        }
        _ => (
            vec![
                Vec3::new(1.0, 1.0, 1.0),
                Vec3::new(-1.0, -1.0, 1.0),
                Vec3::new(-1.0, 1.0, -1.0),
                Vec3::new(1.0, -1.0, -1.0),
            ],
            vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        ),
    };

    // The dodecahedron's 36 triangle faces group into 12 pentagons. Each
    // pentagon becomes one logical polygon with flat face normal points.
    if shape == 3 {
        let points: Vec<Vec3> = vertices
            .iter()
            .map(|vertex| vertex.normalize_or_zero() * radius)
            .collect();
        let mut groups: Vec<(Vec3, Vec<[u32; 3]>)> = Vec::new();
        for face in &faces {
            let (mut a, mut b, mut c) = (face[0], face[1], face[2]);
            let pa = points[a as usize];
            let pb = points[b as usize];
            let pc = points[c as usize];
            let mut normal = (pb - pa).cross(pc - pa).normalize_or_zero();
            if normal.dot((pa + pb + pc) / 3.0) < 0.0 {
                std::mem::swap(&mut b, &mut c);
                normal = -normal;
            }
            if let Some(group) = groups.iter_mut().find(|group| group.0.dot(normal) > 0.999) {
                group.1.push([a, b, c]);
            } else {
                groups.push((normal, vec![[a, b, c]]));
            }
        }
        let mut geo = Geometry::with_capacity(points.len() * 3, faces.len());
        for (normal, tris) in groups {
            let mut counts: HashMap<(u32, u32), u32> = HashMap::new();
            for tri in &tris {
                for corner in 0..3 {
                    let a = tri[corner];
                    let b = tri[(corner + 1) % 3];
                    *counts.entry((a.min(b), a.max(b))).or_insert(0) += 1;
                }
            }
            let mut next: HashMap<u32, u32> = HashMap::new();
            let mut starts: Vec<u32> = Vec::new();
            for tri in &tris {
                for corner in 0..3 {
                    let a = tri[corner];
                    let b = tri[(corner + 1) % 3];
                    if counts.get(&(a.min(b), a.max(b))).copied().unwrap_or(0) == 1 {
                        next.insert(a, b);
                        starts.push(a);
                    }
                }
            }
            let Some(&start) = starts.iter().min() else {
                continue;
            };
            let mut ring = vec![start];
            let mut current = start;
            while let Some(&following) = next.get(&current) {
                if following == start || ring.len() > 8 {
                    break;
                }
                ring.push(following);
                current = following;
            }
            if ring.len() < 5 {
                continue;
            }
            let base = geo.point_count() as u32;
            for point in &ring {
                geo.add_point(points[*point as usize], normal, Vec3::ONE, 1.0);
            }
            let corners: Vec<u32> = (base..base + ring.len() as u32).collect();
            geo.add_polygon(&corners);
        }
        return geo;
    }

    let mut geo = Geometry::with_capacity(faces.len() * 3, faces.len());
    for face in faces {
        let a = vertices[face[0] as usize].normalize_or_zero() * radius;
        let mut b = vertices[face[1] as usize].normalize_or_zero() * radius;
        let mut c = vertices[face[2] as usize].normalize_or_zero() * radius;
        let mut normal = (b - a).cross(c - a).normalize_or_zero();
        if normal.dot((a + b + c) / 3.0) < 0.0 {
            std::mem::swap(&mut b, &mut c);
            normal = -normal;
        }
        if normal == Vec3::ZERO {
            continue;
        }
        let base = geo.point_count() as u32;
        geo.add_point(a, normal, Vec3::ONE, 1.0);
        geo.add_point(b, normal, Vec3::ONE, 1.0);
        geo.add_point(c, normal, Vec3::ONE, 1.0);
        geo.add_polygon(&[base, base + 1, base + 2]);
    }
    geo
}

/// Linear (midpoint) subdivision, sharing edge midpoints so the surface has no
/// cracks. Quads and larger polygons stay polygons: each n-gon becomes n
/// quads around its centre. Triangles keep the existing four-triangle rule.
/// Used to add detail before displacement.
pub fn subdivide(geo: &mut Geometry, iterations: u32) {
    for _ in 0..iterations.clamp(1, 3) {
        if geo.tri_count() == 0 {
            break;
        }
        if geo.positions.len() + geo.tri_count() * 3 > MAX_POINTS || geo.tri_count() * 4 > 1_500_000
        {
            break;
        }
        let old_faces = geo.logical_polygons();
        let old_tris = geo.tri_count();
        let mut cache: HashMap<(u32, u32), u32> = HashMap::new();
        let mut next_indices: Vec<u32> = Vec::with_capacity(old_tris * 4 * 3);
        let mut next_faces: Vec<Vec<u32>> = Vec::new();
        for face in &old_faces {
            if face.len() < 3 {
                continue;
            }
            if face.len() == 3 {
                let (a, b, c) = (face[0], face[1], face[2]);
                let ab = midpoint(geo, &mut cache, a, b);
                let bc = midpoint(geo, &mut cache, b, c);
                let ca = midpoint(geo, &mut cache, c, a);
                for tri in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
                    next_indices.extend_from_slice(&tri);
                    next_faces.push(tri.to_vec());
                }
            } else {
                let mut center = Vec3::ZERO;
                for point in face {
                    center += geo.positions[*point as usize];
                }
                let normal = geo
                    .normals
                    .get(face[0] as usize)
                    .copied()
                    .unwrap_or(Vec3::Y);
                let color = geo
                    .colors
                    .get(face[0] as usize)
                    .copied()
                    .unwrap_or(Vec3::ONE);
                let scale = geo.pscale.get(face[0] as usize).copied().unwrap_or(1.0);
                let center_index = geo.add_point(center / face.len() as f32, normal, color, scale);
                for corner in 0..face.len() {
                    let point = face[corner];
                    let next = face[(corner + 1) % face.len()];
                    let previous = face[(corner + face.len() - 1) % face.len()];
                    let next_mid = midpoint(geo, &mut cache, point, next);
                    let previous_mid = midpoint(geo, &mut cache, previous, point);
                    let quad = [point, next_mid, center_index, previous_mid];
                    next_indices.extend_from_slice(&quad[0..3]);
                    next_indices.extend_from_slice(&[quad[0], quad[2], quad[3]]);
                    next_faces.push(quad.to_vec());
                }
            }
        }
        geo.indices = next_indices;
        geo.set_polygon_topology(&next_faces);
        geo.compute_normals();
    }
}

fn midpoint(geo: &mut Geometry, cache: &mut HashMap<(u32, u32), u32>, a: u32, b: u32) -> u32 {
    let key = if a < b { (a, b) } else { (b, a) };
    if let Some(index) = cache.get(&key) {
        return *index;
    }
    let position = (geo.positions[a as usize] + geo.positions[b as usize]) * 0.5;
    let color = (geo.colors[a as usize] + geo.colors[b as usize]) * 0.5;
    let pscale = (geo.pscale[a as usize] + geo.pscale[b as usize]) * 0.5;
    let index = geo.add_point(position, Vec3::Y, color, pscale);
    cache.insert(key, index);
    index
}

/// Turn every polygon corner into its own point with the face normal, giving
/// hard/faceted shading. Used by the Subdivide SOP when smooth normals are off.
pub fn faceted(geo: &mut Geometry) {
    if geo.tri_count() == 0 || geo.tri_count() * 3 > MAX_POINTS {
        return;
    }
    let faces = geo.logical_polygons();
    if faces.is_empty() {
        return;
    }
    let source_faces = geo.logical_polygons();
    let mut out = Geometry::with_capacity(
        source_faces.iter().map(|face| face.len()).sum::<usize>(),
        geo.tri_count(),
    );
    for (face_index, face) in source_faces.into_iter().enumerate() {
        if face.len() < 3
            || face
                .iter()
                .any(|index| *index as usize >= geo.positions.len())
        {
            continue;
        }
        let a = geo.positions[face[0] as usize];
        let b = geo.positions[face[1] as usize];
        let n = geo.logical_prim_normal(face_index).unwrap_or(Vec3::ZERO);
        let normal = if n == Vec3::ZERO { a.cross(b) } else { n };
        let normal = normal.normalize_or(Vec3::Y);
        let mut ring = Vec::with_capacity(face.len());
        for index in &face {
            let index = *index as usize;
            ring.push(out.add_point(
                geo.positions[index],
                normal,
                geo.colors.get(index).copied().unwrap_or(Vec3::ONE),
                geo.pscale.get(index).copied().unwrap_or(1.0),
            ));
        }
        out.add_polygon(&ring);
    }
    *geo = out;
}

/// Turn every logical polygon into independent triangle primitives, the
/// Triangulate SOP. This is the one SOP that deliberately changes logical
/// polygons into triangles.
pub fn triangulate(geo: &Geometry) -> Geometry {
    let faces = geo.logical_polygons();
    let mut out = geo.clone();
    out.indices.clear();
    out.topology = Some(Topology { prims: Vec::new() });
    for face in faces {
        if face.len() < 3 {
            continue;
        }
        for corner in 1..face.len() - 1 {
            out.add_polygon(&[face[0], face[corner], face[corner + 1]]);
        }
    }
    out
}

/// Laplacian smoothing of the point positions.
pub fn smooth(geo: &mut Geometry, iterations: u32, strength: f32) {
    let strength = strength.clamp(0.0, 1.0);
    if geo.is_empty() || strength <= 0.0 || geo.tri_count() == 0 {
        return;
    }
    let count = geo.positions.len();
    let mut neighbors: Vec<Vec<u32>> = vec![Vec::new(); count];
    for tri in geo.indices.chunks_exact(3) {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            if (a as usize) < count && (b as usize) < count {
                neighbors[a as usize].push(b);
                neighbors[b as usize].push(a);
            }
        }
    }
    for _ in 0..iterations.clamp(1, 32) {
        let mut next = geo.positions.clone();
        for i in 0..count {
            if neighbors[i].is_empty() {
                continue;
            }
            let mut average = Vec3::ZERO;
            for neighbor in &neighbors[i] {
                average += geo.positions[*neighbor as usize];
            }
            average /= neighbors[i].len() as f32;
            next[i] = geo.positions[i].lerp(average, strength);
        }
        geo.positions = next;
    }
    geo.compute_normals();
}

/// Taper the cross section along an axis.
pub fn taper(geo: &mut Geometry, end_scale: f32, axis: usize) {
    if geo.is_empty() {
        return;
    }
    let end_scale = end_scale.max(0.001);
    let bounds = geo.bounds();
    let center = bounds.center();
    let extent = match axis {
        0 => bounds.size().x,
        1 => bounds.size().y,
        _ => bounds.size().z,
    }
    .max(0.0001);

    for point in &mut geo.positions {
        let t = ((axis_value(*point - center, axis)) / extent + 0.5).clamp(0.0, 1.0);
        let factor = 1.0 + (end_scale - 1.0) * t;
        match axis {
            0 => {
                point.y = center.y + (point.y - center.y) * factor;
                point.z = center.z + (point.z - center.z) * factor;
            }
            1 => {
                point.x = center.x + (point.x - center.x) * factor;
                point.z = center.z + (point.z - center.z) * factor;
            }
            _ => {
                point.x = center.x + (point.x - center.x) * factor;
                point.y = center.y + (point.y - center.y) * factor;
            }
        }
    }
    geo.compute_normals();
}

/// Bend around the axis perpendicular to `axis`, more toward the ends.
pub fn bend(geo: &mut Geometry, angle_degrees: f32, axis: usize) {
    if geo.is_empty() || angle_degrees.abs() < 0.001 {
        return;
    }
    let bounds = geo.bounds();
    let center = bounds.center();
    let extent = match axis {
        0 => bounds.size().x,
        1 => bounds.size().y,
        _ => bounds.size().z,
    }
    .max(0.0001);
    let (rotation_axis, axis_vector) = match axis {
        0 => (Vec3::Z, Vec3::X),
        1 => (Vec3::Z, Vec3::Y),
        _ => (Vec3::X, Vec3::Z),
    };

    for i in 0..geo.point_count() {
        let local = geo.positions[i] - center;
        let t = local.dot(axis_vector) / extent;
        let rotation = glam::Quat::from_axis_angle(rotation_axis, angle_degrees.to_radians() * t);
        geo.positions[i] = center + rotation * local;
        geo.normals[i] = (rotation * geo.normals[i]).normalize_or_zero();
    }
}

fn axis_value(v: Vec3, axis: usize) -> f32 {
    match axis {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    }
}

/// Vector noise displacement, with three decorrelated Perlin fields.
pub fn displace_vector(geo: &mut Geometry, amplitude: f32, frequency: f32, seed: u32) {
    if geo.is_empty() || amplitude.abs() < 0.0001 {
        return;
    }
    let x = noise::Perlin::new(seed);
    let y = noise::Perlin::new(seed.wrapping_add(61));
    let z = noise::Perlin::new(seed.wrapping_add(143));
    for i in 0..geo.point_count() {
        let p = geo.positions[i] * frequency;
        let coords = [p.x as f64, p.y as f64, p.z as f64];
        let offset = Vec3::new(
            x.get(coords) as f32,
            y.get(coords) as f32,
            z.get(coords) as f32,
        );
        geo.positions[i] += offset * amplitude;
    }
    if geo.tri_count() > 0 {
        geo.compute_normals();
    }
}

/// Remove points (and their triangles) inside or outside a box.
pub fn blast(geo: &Geometry, center: Vec3, size: Vec3, invert: bool) -> Geometry {
    let half = (size.abs() * 0.5).max(Vec3::splat(0.0005));
    let count = geo.positions.len();
    let mut remap = vec![u32::MAX; count];
    let mut out = Geometry::with_capacity(count, geo.tri_count());
    for i in 0..count {
        let inside = (geo.positions[i] - center).abs().cmple(half).all();
        let keep = if invert { inside } else { !inside };
        if keep {
            remap[i] = out.add_point(
                geo.positions[i],
                geo.normals.get(i).copied().unwrap_or(Vec3::Y),
                geo.colors.get(i).copied().unwrap_or(Vec3::ONE),
                geo.pscale.get(i).copied().unwrap_or(1.0),
            );
        }
    }
    for tri in geo.indices.chunks_exact(3) {
        let (a, b, c) = (
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        );
        if a != u32::MAX && b != u32::MAX && c != u32::MAX {
            out.add_tri(a, b, c);
        }
    }
    out
}

/// Sample random points on the surface of `geo` with their face normals.
pub fn scatter(geo: &Geometry, count: usize, seed: u32) -> Geometry {
    let tris = geo.tri_count();
    if tris == 0 {
        return Geometry::new();
    }
    let count = count.clamp(1, 100_000).min(MAX_POINTS);
    let mut cdf = Vec::with_capacity(tris);
    let mut total = 0.0f32;
    for tri in geo.indices.chunks_exact(3) {
        let a = geo.positions[tri[0] as usize];
        let b = geo.positions[tri[1] as usize];
        let c = geo.positions[tri[2] as usize];
        total += (b - a).cross(c - a).length() * 0.5;
        cdf.push(total);
    }
    if total <= 1e-9 {
        return Geometry::new();
    }

    let mut rng = Rng::new(seed as u64);
    let mut out = Geometry::with_capacity(count, 0);
    for _ in 0..count {
        let target = rng.next_f32() * total;
        let index = cdf.partition_point(|value| *value < target).min(tris - 1);
        let tri = &geo.indices[index * 3..index * 3 + 3];
        let a = geo.positions[tri[0] as usize];
        let b = geo.positions[tri[1] as usize];
        let c = geo.positions[tri[2] as usize];
        let r = rng.next_f32().sqrt();
        let s = rng.next_f32();
        let w0 = 1.0 - r;
        let w1 = r * (1.0 - s);
        let w2 = r * s;
        let position = a * w0 + b * w1 + c * w2;
        let normal = (b - a).cross(c - a).normalize_or(Vec3::Y);
        let color = geo.colors[tri[0] as usize] * w0
            + geo.colors[tri[1] as usize] * w1
            + geo.colors[tri[2] as usize] * w2;
        out.add_point(position, normal, color, 1.0);
    }
    out
}

/// Sweep a circle along an ordered path of points, the Tube-along-a-path
/// operator: draw a Line and Sweep it into a curved tube.
pub fn sweep(path: &Geometry, radius: f32, sides: u32, caps: bool) -> Geometry {
    let path_points = path.point_count();
    if path_points < 2 {
        return Geometry::new();
    }
    let sides = sides.clamp(3, 64) as usize;
    let radius = radius.max(0.0005);
    if path_points.saturating_mul(sides) > MAX_POINTS {
        return Geometry::new();
    }
    let mut geo = Geometry::with_capacity(path_points * sides + sides * 2, path_points * sides * 2);

    for i in 0..path_points {
        let tangent = if i == 0 {
            path.positions[1] - path.positions[0]
        } else if i + 1 == path_points {
            path.positions[i] - path.positions[i - 1]
        } else {
            path.positions[i + 1] - path.positions[i - 1]
        }
        .normalize_or(Vec3::Y);
        let rotation = glam::Quat::from_rotation_arc(Vec3::Y, tangent);
        for j in 0..sides {
            let angle = std::f32::consts::TAU * j as f32 / sides as f32;
            let (sin, cos) = angle.sin_cos();
            let local = Vec3::new(cos * radius, 0.0, sin * radius);
            let normal = Vec3::new(cos, 0.0, sin);
            geo.add_point(
                path.positions[i] + rotation * local,
                (rotation * normal).normalize_or_zero(),
                path.colors[i],
                path.pscale[i],
            );
        }
    }

    for i in 0..path_points - 1 {
        for j in 0..sides {
            let a = (i * sides + j) as u32;
            let b = (i * sides + (j + 1) % sides) as u32;
            let c = ((i + 1) * sides + j) as u32;
            let d = ((i + 1) * sides + (j + 1) % sides) as u32;
            geo.add_polygon(&[a, c, d, b]);
        }
    }

    if caps {
        let start_tangent = (path.positions[1] - path.positions[0]).normalize_or(Vec3::Y);
        let end_tangent = (path.positions[path_points - 1] - path.positions[path_points - 2])
            .normalize_or(Vec3::Y);
        let start_rotation = glam::Quat::from_rotation_arc(Vec3::Y, start_tangent);
        let end_rotation = glam::Quat::from_rotation_arc(Vec3::Y, end_tangent);

        let start_center = geo.add_point(path.positions[0], -start_tangent, path.colors[0], 1.0);
        let start_base = geo.positions.len() as u32;
        for j in 0..sides {
            let angle = std::f32::consts::TAU * j as f32 / sides as f32;
            let (sin, cos) = angle.sin_cos();
            let local = Vec3::new(cos * radius, 0.0, sin * radius);
            geo.add_point(
                path.positions[0] + start_rotation * local,
                -start_tangent,
                path.colors[0],
                1.0,
            );
        }
        let start_rim: Vec<u32> = (start_base..start_base + sides as u32).collect();
        let start_tris: Vec<[u32; 3]> = (0..sides)
            .map(|j| {
                let a = start_base + j as u32;
                let b = start_base + ((j + 1) % sides) as u32;
                [start_center, a, b]
            })
            .collect();
        geo.add_polygon_with_triangles(&start_rim, &start_tris);

        let end_center = geo.add_point(
            path.positions[path_points - 1],
            end_tangent,
            path.colors[path_points - 1],
            1.0,
        );
        let end_base = geo.positions.len() as u32;
        for j in 0..sides {
            let angle = std::f32::consts::TAU * j as f32 / sides as f32;
            let (sin, cos) = angle.sin_cos();
            let local = Vec3::new(cos * radius, 0.0, sin * radius);
            geo.add_point(
                path.positions[path_points - 1] + end_rotation * local,
                end_tangent,
                path.colors[path_points - 1],
                1.0,
            );
        }
        let end_rim: Vec<u32> = (end_base..end_base + sides as u32).collect();
        let end_tris: Vec<[u32; 3]> = (0..sides)
            .map(|j| {
                let a = end_base + j as u32;
                let b = end_base + ((j + 1) % sides) as u32;
                [end_center, b, a]
            })
            .collect();
        geo.add_polygon_with_triangles(&end_rim, &end_tris);
    }
    geo
}

/// PolyExtrude-style offset surface: move the surface along its normals and
/// bridge the boundary with side walls, making a solid shell from an open
/// surface (a grid or a disc) and an inflated shell from a closed one.
pub fn extrude(geo: &Geometry, distance: f32) -> Geometry {
    if geo.is_empty() || geo.tri_count() == 0 || distance.abs() < 1e-8 {
        return geo.clone();
    }
    let mut source = geo.clone();
    if source.normals.len() != source.positions.len() {
        source.compute_normals();
    }
    let count = source.point_count();
    let offset = count as u32;
    let old_corners = source.indices.len();
    let old_tris = source.tri_count();
    let sign = if distance >= 0.0 { 1.0 } else { -1.0 };
    let source_faces = source.logical_polygons();
    let mut wall_rings: Vec<Vec<u32>> = Vec::new();

    // Closed shell: the authored surface becomes the back face (facing
    // against the extrusion direction) and the offset surface the front.
    // The offset is `position + normal * distance`, so `sign` describes which
    // way that offset actually travels.
    let mut out = source.clone();
    for normal in &mut out.normals {
        *normal *= -sign;
    }
    if sign > 0.0 {
        out.reverse_winding();
    }
    for i in 0..count {
        out.add_point(
            source.positions[i] + source.normals[i] * distance,
            source.normals[i] * sign,
            source.colors[i],
            source.pscale[i],
        );
    }
    for tri in source.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] + offset, tri[1] + offset, tri[2] + offset);
        if sign > 0.0 {
            out.add_tri(a, b, c);
        } else {
            out.add_tri(a, c, b);
        }
    }

    // The offset surface copies the source corner data. A positive distance
    // keeps the source corner order; a negative one swaps the last two
    // corners to match the reversed winding.
    let corner_order = if sign > 0.0 { [0, 1, 2] } else { [0, 2, 1] };
    for (name, column) in &source.vertex_attributes.floats {
        if let Some(target) = out.vertex_attributes.floats.get_mut(name) {
            for (tri, _) in source.indices.chunks_exact(3).enumerate() {
                for corner in corner_order {
                    target.push(column.get(tri * 3 + corner).copied().unwrap_or(0.0));
                }
            }
        }
    }
    for (name, column) in &source.vertex_attributes.vectors {
        if let Some(target) = out.vertex_attributes.vectors.get_mut(name) {
            for (tri, _) in source.indices.chunks_exact(3).enumerate() {
                for corner in corner_order {
                    target.push(column.get(tri * 3 + corner).copied().unwrap_or(Vec3::ZERO));
                }
            }
        }
    }
    for (name, members) in &source.vertex_groups.corners {
        let target = out.vertex_groups.corners.entry(name.clone()).or_default();
        for (tri, _) in source.indices.chunks_exact(3).enumerate() {
            for (new_corner, old_corner) in corner_order.iter().enumerate() {
                if members
                    .binary_search(&((tri * 3 + old_corner) as u32))
                    .is_ok()
                {
                    target.push((old_corners + tri * 3 + new_corner) as u32);
                }
            }
        }
        target.sort_unstable();
        target.dedup();
    }
    for (name, members) in &source.edge_groups.edges {
        let target = out.edge_groups.edges.entry(name.clone()).or_default();
        target.extend(members.iter().map(|edge| {
            let mut edge = [edge[0] + offset, edge[1] + offset];
            if edge[0] > edge[1] {
                edge.swap(0, 1);
            }
            edge
        }));
        target.sort_unstable();
        target.dedup();
    }
    for (name, column) in &source.prim_attributes.floats {
        if let Some(target) = out.prim_attributes.floats.get_mut(name) {
            for value in column.iter().take(old_tris) {
                target.push(*value);
            }
        }
    }
    for (name, column) in &source.prim_attributes.vectors {
        if let Some(target) = out.prim_attributes.vectors.get_mut(name) {
            for value in column.iter().take(old_tris) {
                target.push(*value);
            }
        }
    }
    for (name, members) in &source.prim_groups {
        let target = out.prim_groups.entry(name.clone()).or_default();
        target.extend(
            members
                .iter()
                .filter(|index| (**index as usize) < old_tris)
                .map(|index| index + old_tris as u32),
        );
        target.sort_unstable();
        target.dedup();
    }

    // Directed edges that appear exactly once are the boundary of the surface.
    let mut counts: HashMap<(u32, u32), u8> = HashMap::new();
    for tri in source.indices.chunks_exact(3) {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            *counts
                .entry(if a < b { (a, b) } else { (b, a) })
                .or_insert(0) += 1;
        }
    }
    for tri in source.indices.chunks_exact(3) {
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let key = if a < b { (a, b) } else { (b, a) };
            if counts.get(&key).copied().unwrap_or(0) != 1 {
                continue;
            }
            let pa = source.positions[a as usize];
            let pb = source.positions[b as usize];
            let na = source.normals[a as usize];
            let nb = source.normals[b as usize];
            // The side wall faces out of the surface: along a boundary edge
            // the interior of a front-facing polygon lies to the left, so the
            // outward side is the edge direction cross the surface normal.
            // That stays outward for a negative distance too; only the bridge
            // winding changes because the offset surface is then below the
            // original.
            let wall = (pb - pa).cross((na + nb) * 0.5).normalize_or_zero();
            let base = out.point_count() as u32;
            out.add_point(pa, wall, source.colors[a as usize], 1.0);
            out.add_point(pb, wall, source.colors[b as usize], 1.0);
            out.add_point(pb + nb * distance, wall, source.colors[b as usize], 1.0);
            out.add_point(pa + na * distance, wall, source.colors[a as usize], 1.0);
            if sign > 0.0 {
                out.add_tri(base, base + 1, base + 2);
                out.add_tri(base, base + 2, base + 3);
                wall_rings.push(vec![base, base + 1, base + 2, base + 3]);
            } else {
                out.add_tri(base, base + 2, base + 1);
                out.add_tri(base, base + 3, base + 2);
                wall_rings.push(vec![base, base + 3, base + 2, base + 1]);
            }
        }
    }

    // Side-wall corners are new geometry, so they get zero values and stay out
    // of every authored vertex group. Padding keeps every column exactly as
    // long as the corner list.
    let corners = out.indices.len();
    for column in out.vertex_attributes.floats.values_mut() {
        column.resize(corners, 0.0);
    }
    for column in out.vertex_attributes.vectors.values_mut() {
        column.resize(corners, Vec3::ZERO);
    }
    let prims = out.tri_count();
    for column in out.prim_attributes.floats.values_mut() {
        column.resize(prims, 0.0);
    }
    for column in out.prim_attributes.vectors.values_mut() {
        column.resize(prims, Vec3::ZERO);
    }
    let mut polygons: Vec<Vec<u32>> = Vec::with_capacity(source_faces.len() * 2 + wall_rings.len());
    for face in &source_faces {
        let mut ring = face.clone();
        if sign > 0.0 {
            ring.reverse();
        }
        polygons.push(ring);
    }
    for face in &source_faces {
        let mut ring: Vec<u32> = face.iter().map(|point| point + offset).collect();
        if sign < 0.0 {
            ring.reverse();
        }
        polygons.push(ring);
    }
    polygons.extend(wall_rings);
    out.set_polygon_topology(&polygons);
    out
}

/// Parse Wavefront OBJ text into a triangle stream. The parser handles
/// positions (with optional per-vertex colour), normals, faces of any size
/// (fanned into triangles) and negative indices.
pub fn parse_obj(text: &str) -> Result<Geometry, String> {
    let mut positions: Vec<Vec3> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();
    let mut colors: Vec<Vec3> = Vec::new();
    let mut geo = Geometry::with_capacity(256, 256);
    let mut map: HashMap<(usize, usize), u32> = HashMap::new();
    let mut faces = 0usize;
    let mut needs_normals = false;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("v") => {
                let values: Vec<f32> = parts.filter_map(|value| value.parse().ok()).collect();
                if values.len() >= 3 {
                    positions.push(Vec3::new(values[0], values[1], values[2]));
                    colors.push(if values.len() >= 6 {
                        Vec3::new(values[3], values[4], values[5])
                    } else {
                        Vec3::ONE
                    });
                }
            }
            Some("vn") => {
                let values: Vec<f32> = parts.filter_map(|value| value.parse().ok()).collect();
                if values.len() >= 3 {
                    normals.push(Vec3::new(values[0], values[1], values[2]));
                }
            }
            Some("f") => {
                let mut corners = Vec::new();
                for corner in parts {
                    let mut split = corner.split('/');
                    let position = split.next().and_then(|value| value.parse::<i64>().ok());
                    let _texture = split.next();
                    let normal = split.next().and_then(|value| value.parse::<i64>().ok());
                    let Some(position) = position else {
                        continue;
                    };
                    corners.push((position, normal.unwrap_or(0)));
                }
                if corners.len() < 3 {
                    continue;
                }
                let mut indices = Vec::with_capacity(corners.len());
                for (position, normal) in corners {
                    let position = resolve_index(position, positions.len());
                    let normal = resolve_index(normal, normals.len());
                    let Some(position) = position else {
                        continue;
                    };
                    let normal_index = normal.filter(|normal| *normal < normals.len());
                    let normal = normal_index
                        .and_then(|normal| normals.get(normal).copied())
                        .filter(|normal| normal.length_squared() > 1e-8);
                    if normal.is_none() {
                        needs_normals = true;
                    }
                    let key = (position, normal_index.unwrap_or(usize::MAX));
                    let index = if let Some(index) = map.get(&key) {
                        *index
                    } else {
                        let point = positions[position];
                        let color = colors.get(position).copied().unwrap_or(Vec3::ONE);
                        let index = geo.add_point(point, normal.unwrap_or(Vec3::Y), color, 1.0);
                        map.insert(key, index);
                        index
                    };
                    indices.push(index);
                }
                if indices.len() < 3 {
                    continue;
                }
                for i in 1..indices.len() - 1 {
                    geo.add_tri(indices[0], indices[i], indices[i + 1]);
                }
                faces += 1;
            }
            _ => {}
        }
    }

    if faces == 0 || geo.is_empty() {
        return Err("no faces in the OBJ file".to_string());
    }
    if needs_normals
        || geo
            .normals
            .iter()
            .all(|normal| normal.length_squared() < 1e-8)
    {
        geo.compute_normals();
    }
    Ok(geo)
}

fn resolve_index(index: i64, count: usize) -> Option<usize> {
    if count == 0 || index == 0 {
        return None;
    }
    let resolved = if index < 0 {
        count as i64 + index
    } else {
        index - 1
    };
    if resolved < 0 || resolved as usize >= count {
        return None;
    }
    Some(resolved as usize)
}

/// Small deterministic PRNG (PCG style), used by Scatter.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(6364136223846793005).wrapping_add(1))
    }

    fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn next_f32(&mut self) -> f32 {
        self.next_u32() as f32 / u32::MAX as f32
    }
}

/// BSP-tree clipping behind the Boolean SOP. Every input polygon is kept
/// whole (a quad stays a quad), a plane splits it into convex polygon pieces,
/// and the two trees discard the pieces buried inside the other mesh. A cut
/// only leaves a triangle when the cut itself clips a corner off.
mod bsp {
    use super::{Geometry, Vec3, vertex};

    const EPSILON: f32 = 1e-5;
    const MAX_DEPTH: usize = 32;

    #[derive(Clone)]
    struct Vertex {
        position: Vec3,
        normal: Vec3,
        color: Vec3,
    }

    #[derive(Clone)]
    struct Polygon {
        vertices: Vec<Vertex>,
        normal: Vec3,
        offset: f32,
    }

    impl Polygon {
        fn flip(&mut self) {
            self.vertices.reverse();
            for vertex in &mut self.vertices {
                vertex.normal = -vertex.normal;
            }
            self.normal = -self.normal;
            self.offset = -self.offset;
        }
    }

    /// Split one polygon across a plane into the front and back lists, the
    /// core of every CSG operation.
    #[derive(Default)]
    struct Split {
        coplanar_front: Vec<Polygon>,
        coplanar_back: Vec<Polygon>,
        front: Vec<Polygon>,
        back: Vec<Polygon>,
    }

    fn split(normal: Vec3, offset: f32, polygon: &Polygon) -> Split {
        let mut split = Split::default();
        const COPLANAR: u8 = 0;
        const FRONT: u8 = 1;
        const BACK: u8 = 2;
        const SPANNING: u8 = 3;
        let mut kind = COPLANAR;
        let mut sides = Vec::with_capacity(polygon.vertices.len());
        for vertex in &polygon.vertices {
            let distance = normal.dot(vertex.position) - offset;
            let side = if distance < -EPSILON {
                BACK
            } else if distance > EPSILON {
                FRONT
            } else {
                COPLANAR
            };
            kind |= side;
            sides.push(side);
        }
        match kind {
            COPLANAR => {
                if normal.dot(polygon.normal) > 0.0 {
                    split.coplanar_front.push(polygon.clone());
                } else {
                    split.coplanar_back.push(polygon.clone());
                }
            }
            FRONT => split.front.push(polygon.clone()),
            BACK => split.back.push(polygon.clone()),
            _ => {
                let mut front_vertices: Vec<Vertex> = Vec::new();
                let mut back_vertices: Vec<Vertex> = Vec::new();
                let count = polygon.vertices.len();
                for index in 0..count {
                    let next = (index + 1) % count;
                    let (side, next_side) = (sides[index], sides[next]);
                    let (vertex, following) = (&polygon.vertices[index], &polygon.vertices[next]);
                    if side != BACK {
                        front_vertices.push(vertex.clone());
                    }
                    if side != FRONT {
                        back_vertices.push(vertex.clone());
                    }
                    if (side | next_side) == SPANNING {
                        let direction = following.position - vertex.position;
                        let denominator = normal.dot(direction);
                        let ratio = if denominator.abs() < 1e-9 {
                            0.5
                        } else {
                            (offset - normal.dot(vertex.position)) / denominator
                        };
                        let ratio = ratio.clamp(0.0, 1.0);
                        let crossing = Vertex {
                            position: vertex.position.lerp(following.position, ratio),
                            normal: vertex
                                .normal
                                .lerp(following.normal, ratio)
                                .normalize_or(Vec3::Y),
                            color: vertex.color.lerp(following.color, ratio),
                        };
                        front_vertices.push(crossing.clone());
                        back_vertices.push(crossing);
                    }
                }
                if front_vertices.len() >= 3 {
                    split.front.push(Polygon {
                        vertices: front_vertices,
                        normal: polygon.normal,
                        offset: polygon.offset,
                    });
                }
                if back_vertices.len() >= 3 {
                    split.back.push(Polygon {
                        vertices: back_vertices,
                        normal: polygon.normal,
                        offset: polygon.offset,
                    });
                }
            }
        }
        split
    }

    #[derive(Default)]
    struct Node {
        plane: Option<(Vec3, f32)>,
        front: Option<Box<Node>>,
        back: Option<Box<Node>>,
        polygons: Vec<Polygon>,
    }

    impl Node {
        fn build(&mut self, polygons: Vec<Polygon>, depth: usize) {
            if polygons.is_empty() || depth >= MAX_DEPTH {
                self.polygons.extend(polygons);
                return;
            }
            if self.plane.is_none() {
                self.plane = Some((polygons[0].normal, polygons[0].offset));
            }
            let (normal, offset) = self.plane.unwrap_or((Vec3::Y, 0.0));
            let mut front = Vec::new();
            let mut back = Vec::new();
            for polygon in polygons {
                let mut split = split(normal, offset, &polygon);
                self.polygons.append(&mut split.coplanar_front);
                self.polygons.append(&mut split.coplanar_back);
                front.append(&mut split.front);
                back.append(&mut split.back);
            }
            if !front.is_empty() {
                self.front
                    .get_or_insert_with(Default::default)
                    .build(front, depth + 1);
            }
            if !back.is_empty() {
                self.back
                    .get_or_insert_with(Default::default)
                    .build(back, depth + 1);
            }
        }

        fn clip(&self, polygons: Vec<Polygon>, depth: usize) -> Vec<Polygon> {
            let Some((normal, offset)) = self.plane else {
                return polygons;
            };
            if depth >= MAX_DEPTH {
                return polygons;
            }
            let mut front = Vec::new();
            let mut back = Vec::new();
            for polygon in polygons {
                let mut split = split(normal, offset, &polygon);
                front.append(&mut split.front);
                front.append(&mut split.coplanar_front);
                back.append(&mut split.back);
                back.append(&mut split.coplanar_back);
            }
            let mut result = match &self.front {
                Some(node) => node.clip(front, depth + 1),
                None => front,
            };
            if let Some(node) = &self.back {
                result.extend(node.clip(back, depth + 1));
            }
            result
        }

        fn clip_to(&mut self, other: &Node) {
            self.polygons = other.clip(self.polygons.clone(), 0);
            if let Some(front) = &mut self.front {
                front.clip_to(other);
            }
            if let Some(back) = &mut self.back {
                back.clip_to(other);
            }
        }

        fn invert(&mut self) {
            for polygon in &mut self.polygons {
                polygon.flip();
            }
            if let Some((normal, offset)) = &mut self.plane {
                *normal = -*normal;
                *offset = -*offset;
            }
            if let Some(front) = &mut self.front {
                front.invert();
            }
            if let Some(back) = &mut self.back {
                back.invert();
            }
            std::mem::swap(&mut self.front, &mut self.back);
        }

        fn all_polygons(&self) -> Vec<Polygon> {
            let mut polygons = Vec::new();
            self.collect(&mut polygons);
            polygons
        }

        fn collect(&self, polygons: &mut Vec<Polygon>) {
            polygons.extend(self.polygons.iter().cloned());
            if let Some(front) = &self.front {
                front.collect(polygons);
            }
            if let Some(back) = &self.back {
                back.collect(polygons);
            }
        }
    }

    fn polygons(geo: &Geometry) -> Vec<Polygon> {
        let points = geo.point_count();
        let faces = geo.logical_polygons();
        let mut out = Vec::with_capacity(faces.len());
        for face in faces {
            if face.len() < 3 || face.iter().any(|index| *index as usize >= points) {
                continue;
            }
            let mut vertices = Vec::with_capacity(face.len());
            let mut normal = Vec3::ZERO;
            for corner in 0..face.len() {
                let index = face[corner] as usize;
                let next = face[(corner + 1) % face.len()] as usize;
                let a = vertex(geo, index);
                let b = vertex(geo, next);
                // Newell's method keeps the normal right for n-gons.
                normal += Vec3::new(
                    (a.0.y - b.0.y) * (a.0.z + b.0.z),
                    (a.0.z - b.0.z) * (a.0.x + b.0.x),
                    (a.0.x - b.0.x) * (a.0.y + b.0.y),
                );
                vertices.push(Vertex {
                    position: a.0,
                    normal: a.1,
                    color: a.2,
                });
            }
            let normal = normal.normalize_or_zero();
            if normal == Vec3::ZERO {
                continue;
            }
            let offset = normal.dot(vertices[0].position);
            out.push(Polygon {
                vertices,
                normal,
                offset,
            });
        }
        out
    }

    fn to_geometry(polygons: &[Polygon]) -> Geometry {
        let mut geo = Geometry::new();
        for polygon in polygons {
            if polygon.vertices.len() < 3 {
                continue;
            }
            let base = geo.point_count() as u32;
            for vertex in &polygon.vertices {
                geo.add_point(vertex.position, vertex.normal, vertex.color, 1.0);
            }
            let ring: Vec<u32> = (base..base + polygon.vertices.len() as u32).collect();
            geo.add_polygon(&ring);
        }
        geo
    }

    pub(super) fn boolean(first: &Geometry, second: &Geometry, mode: usize) -> Geometry {
        let mut a = Node::default();
        a.build(polygons(first), 0);
        let mut b = Node::default();
        b.build(polygons(second), 0);
        match mode {
            // Difference: the first minus the second.
            1 => {
                a.invert();
                a.clip_to(&b);
                b.clip_to(&a);
                b.invert();
                b.clip_to(&a);
                b.invert();
                a.build(b.all_polygons(), 0);
                a.invert();
            }
            // Intersection: the pieces inside both.
            2 => {
                a.invert();
                b.clip_to(&a);
                b.invert();
                a.clip_to(&b);
                b.clip_to(&a);
                a.build(b.all_polygons(), 0);
                a.invert();
            }
            // Union: the pieces outside either.
            _ => {
                a.clip_to(&b);
                b.clip_to(&a);
                b.invert();
                b.clip_to(&a);
                b.invert();
                a.build(b.all_polygons(), 0);
            }
        }
        to_geometry(&a.all_polygons())
    }
}

/// Combine two closed meshes with a BSP tree, the Boolean SOP: `0` unions
/// them, `1` subtracts the second from the first and `2` keeps the pieces
/// inside both. Polygons stay logical polygons and are never fanned into
/// render triangles; triangles appear only where an input was a triangle or
/// where a plane clips off a three-corner piece. A pair over four thousand
/// render triangles keeps its first input.
pub fn boolean_mesh(first: &Geometry, second: &Geometry, mode: usize) -> Geometry {
    if first.tri_count() == 0
        || second.tri_count() == 0
        || first.tri_count() + second.tri_count() > 4000
    {
        return first.clone();
    }
    bsp::boolean(first, second, mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signed volume of a closed triangle mesh, used to prove the boolean
    /// results against the boxes they cut.
    fn volume(geometry: &Geometry) -> f32 {
        let mut total = 0.0;
        for tri in geometry.indices.chunks_exact(3) {
            let a = geometry.positions[tri[0] as usize];
            let b = geometry.positions[tri[1] as usize];
            let c = geometry.positions[tri[2] as usize];
            total += a.dot(b.cross(c)) / 6.0;
        }
        total
    }

    #[test]
    fn remesh_rebuilds_a_box_as_a_closed_voxel_shell() {
        let cube = box_mesh(Vec3::ONE, 1);
        let remeshed = remesh(&cube, 0.3);
        assert!(!remeshed.is_empty());
        assert_eq!(remeshed.tri_count() % 2, 0, "quads arrive as two triangles");
        let before = cube.bounds();
        let after = remeshed.bounds();
        // Cells snap outward to the voxel grid, at most a cell per side.
        assert!((after.min - before.min).length() <= 0.61);
        assert!((after.max - before.max).length() <= 0.61);
        assert!(volume(&remeshed).abs() > 0.1, "the shell encloses volume");
        // A coarser voxel produces fewer faces than a fine one.
        assert!(remesh(&cube, 0.5).tri_count() < remesh(&cube, 0.2).tri_count());
    }

    #[test]
    fn poly_bevel_insets_every_face_and_bridges_each_edge() {
        let cube = box_mesh(Vec3::ONE, 1);
        let beveled = poly_bevel(&cube, 0.05);
        assert!(!beveled.is_empty());
        assert!(beveled.tri_count() > cube.tri_count());
        assert!(
            beveled
                .positions
                .iter()
                .all(|position| position.is_finite())
        );
        assert!(
            beveled
                .indices
                .iter()
                .all(|index| (*index as usize) < beveled.point_count()),
            "every index points at a real point"
        );
        // A zero distance is a pass-through.
        assert_eq!(poly_bevel(&cube, 0.0).tri_count(), cube.tri_count());
    }

    #[test]
    fn dissolve_collapses_short_selected_edges() {
        let sphere = sphere_mesh(1.0, 24);
        let dissolved = dissolve(&sphere, "", 0.25);
        assert!(dissolved.point_count() < sphere.point_count());
        assert!(dissolved.point_count() > 0);
        assert!(
            dissolved
                .indices
                .iter()
                .all(|index| (*index as usize) < dissolved.point_count())
        );
        // Nothing selected means nothing collapses.
        assert_eq!(
            dissolve(&sphere, "0", 100.0).point_count(),
            sphere.point_count()
        );
    }

    #[test]
    fn uv_unwrap_lays_an_open_grid_out_in_unit_space() {
        let grid = grid_mesh(glam::Vec2::new(1.0, 1.0), 3);
        let unwrapped = uv_unwrap(&grid, "uv");
        let uv = unwrapped.attributes.vectors.get("uv").expect("uv column");
        assert_eq!(uv.len(), grid.point_count());
        assert!(
            uv.iter()
                .all(|value| (-1e-3..=1.0 + 1e-3).contains(&value.x)
                    && (-1e-3..=1.0 + 1e-3).contains(&value.y)),
            "boundary points land on the unit circle"
        );
        let spread = uv
            .iter()
            .map(|value| value.x)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
                (low.min(value), high.max(value))
            });
        assert!(spread.1 - spread.0 > 0.5, "the chart is not degenerate");
        // A closed mesh still gets a planar chart instead of nothing.
        let sphere = sphere_mesh(1.0, 16);
        assert_eq!(
            uv_unwrap(&sphere, "uv").attributes.vectors["uv"].len(),
            sphere.point_count()
        );
    }

    #[test]
    fn boolean_unions_subtracts_and_intersects_two_boxes() {
        let first = box_mesh(Vec3::ONE, 1);
        let mut second = box_mesh(Vec3::ONE, 1);
        for position in &mut second.positions {
            position.x += 0.5;
        }
        second.compute_normals();

        let union = boolean_mesh(&first, &second, 0);
        assert!(
            (volume(&union) - 1.5).abs() < 1e-3,
            "union {}",
            volume(&union)
        );
        let difference = boolean_mesh(&first, &second, 1);
        assert!(
            (volume(&difference) - 0.5).abs() < 1e-3,
            "difference {}",
            volume(&difference)
        );
        let intersection = boolean_mesh(&first, &second, 2);
        assert!(
            (volume(&intersection) - 0.5).abs() < 1e-3,
            "intersection {}",
            volume(&intersection)
        );

        // A cube shifted by a whole edge keeps a quarter of either inside.
        let mut quarter = box_mesh(Vec3::splat(2.0), 1);
        for position in &mut quarter.positions {
            position.x += 1.0;
        }
        quarter.compute_normals();
        let union = boolean_mesh(&first, &quarter, 0);
        // A unit cube and a cube of size two overlapping on half a cube: the
        // union adds 7.5, the difference and the intersection keep 0.5.
        assert!(
            (volume(&union) - 8.5).abs() < 1e-2,
            "union {}",
            volume(&union)
        );
        let difference = boolean_mesh(&first, &quarter, 1);
        assert!(
            (volume(&difference) - 0.5).abs() < 1e-2,
            "difference {}",
            volume(&difference)
        );
        let intersection = boolean_mesh(&first, &quarter, 2);
        assert!(
            (volume(&intersection) - 0.5).abs() < 1e-2,
            "intersection {}",
            volume(&intersection)
        );
        // Every result is wound with its normals, so the shading stays right.
        assert_eq!(winding_errors(&union), 0, "union winding");
        assert_eq!(winding_errors(&difference), 0, "difference winding");
        assert_eq!(winding_errors(&intersection), 0, "intersection winding");
    }

    /// Count triangles whose winding disagrees with the normals stored on
    /// their corners. Outward-facing geometry must produce a geometric
    /// normal in the same hemisphere as the vertex normals, otherwise
    /// backface culling makes solids look hollow and the shaded side
    /// flickers as the camera orbits.
    fn winding_errors(geometry: &Geometry) -> usize {
        geometry
            .indices
            .chunks_exact(3)
            .filter(|tri| {
                let a = geometry.positions[tri[0] as usize];
                let b = geometry.positions[tri[1] as usize];
                let c = geometry.positions[tri[2] as usize];
                let face = (b - a).cross(c - a);
                let normal = (geometry.normals[tri[0] as usize]
                    + geometry.normals[tri[1] as usize]
                    + geometry.normals[tri[2] as usize])
                    .normalize_or_zero();
                face.dot(normal) <= 0.0
            })
            .count()
    }

    #[test]
    fn every_generator_winds_outward() {
        let generators = [
            ("box", box_mesh(Vec3::splat(2.0), 4)),
            ("sphere", sphere_mesh(1.0, 16)),
            ("grid", grid_mesh(Vec2::splat(2.0), 6)),
            ("torus", torus_mesh(1.4, 0.45, 24, 12)),
            ("tube", tube_mesh(0.6, 2.0, 16, true)),
            ("cone", cone_mesh(0.7, 1.8, 16, true)),
            ("circle", circle_mesh(1.0, 24)),
            ("platonic icosahedron", platonic_mesh(2, 1.0)),
            ("capsule", capsule_mesh(0.5, 1.2, 16)),
            ("add polygon", add_mesh("0 0 0 1 0 0 0 1 0", true)),
        ];
        for (name, geometry) in generators {
            assert_eq!(
                winding_errors(&geometry),
                0,
                "{name} has triangles wound against their normals"
            );
        }
    }

    #[test]
    fn a_path_samples_its_control_points() {
        let points = control_points("-2, 0, 0; 0, 1.4, 0; 2, 0, 0");
        assert_eq!(points.len(), 3);
        assert_eq!(points[1], Vec3::new(0.0, 1.4, 0.0));
        // Empty text, junk tokens and partial triples are ignored.
        assert!(control_points("").is_empty());
        assert_eq!(control_points("1, 2, 3; 4, 5, 6\n7 8 9").len(), 3);
        assert_eq!(control_points("1, 2; nope; 3, 4, 5").len(), 1);

        // Straight: one point per control, no triangles.
        let straight = path_points(&points, false, 8, false);
        assert_eq!(straight.point_count(), 3);
        assert_eq!(straight.tri_count(), 0);
        assert_eq!(straight.positions[0], points[0]);
        assert_eq!(straight.positions[2], points[2]);

        // Smooth: `divisions` samples per span, then the last control.
        let smooth = path_points(&points, true, 4, false);
        assert_eq!(smooth.point_count(), 2 * 4 + 1);
        assert!(smooth.bounds().is_valid());
        let end = smooth.positions[smooth.point_count() - 1];
        assert!(
            end.distance(points[2]) < 1e-4,
            "an open path must end on its last control"
        );

        // Closed: the curve comes back to its first control.
        let closed = path_points(&points, true, 4, true);
        let end = closed.positions[closed.point_count() - 1];
        assert!(
            end.distance(points[0]) < 1e-4,
            "a closed path must end on its first control"
        );

        // One control is one point, and Sweep still accepts the path.
        let single = path_points(&points[..1], true, 8, false);
        assert_eq!(single.point_count(), 1);
        assert!(!sweep(&smooth, 0.1, 6, false).is_empty(), "sweep a path");
    }

    #[test]
    fn curve_operators_resample_carve_and_reverse_a_path() {
        let points = control_points("-2, 0, 0; 0, 0, 0; 2, 0, 0");
        let path = path_points(&points, false, 1, false);
        assert_eq!(path.point_count(), 3);

        // Resample keeps both ends and lands on even spacing.
        let resampled = resample(&path, 5);
        assert_eq!(resampled.point_count(), 5);
        assert!(resampled.positions[0].distance(path.positions[0]) < 1e-4);
        assert!(resampled.positions[4].distance(path.positions[2]) < 1e-4);
        assert!(resampled.positions[1].distance(Vec3::new(-1.0, 0.0, 0.0)) < 1e-4);

        // Carve keeps the first half, then a middle window.
        let first_half = carve(&path, 0.0, 0.5);
        assert!(first_half.positions[0].distance(Vec3::new(-2.0, 0.0, 0.0)) < 1e-4);
        let end = first_half.positions[first_half.point_count() - 1];
        assert!(end.distance(Vec3::ZERO) < 1e-4);
        let middle = carve(&path, 0.25, 0.75);
        assert!(middle.positions[0].distance(Vec3::new(-1.0, 0.0, 0.0)) < 1e-4);
        assert!(middle.bounds().is_valid());

        // Reverse keeps the shape and moves groups to the same points.
        let mut grouped = path.clone();
        grouped.groups.points.insert(
            "group1".to_string(),
            crate::attributes::parse_group("0", path.point_count()),
        );
        let reversed = reverse(&grouped);
        assert!(reversed.positions[0].distance(path.positions[2]) < 1e-4);
        assert!(reversed.positions[2].distance(path.positions[0]) < 1e-4);
        assert!(reversed.groups.is_member("group1", 2));
        assert!(!reversed.groups.is_member("group1", 0));
    }

    #[test]
    fn delete_and_fuse_keep_the_surviving_triangles() {
        let grid = grid_mesh(Vec2::splat(2.0), 3);
        let triangles = grid.tri_count();
        let deleted = delete_points(&grid, "0-1");
        assert!(deleted.point_count() < grid.point_count());
        assert!(deleted.tri_count() < triangles);
        // Delete with an empty group spec is a no-op, not a delete-everything.
        assert_eq!(delete_points(&grid, "   ").tri_count(), triangles);

        // Two copies of a box share every position, so Fuse welds them in half.
        let block = box_mesh(Vec3::splat(2.0), 1);
        let both = Geometry::merged(&[&block, &block]);
        let fused = fuse(&both, 0.01);
        assert!(fused.point_count() < both.point_count());
        assert!(fused.tri_count() > 0);
        // A zero distance leaves the geometry alone.
        assert_eq!(fuse(&both, 0.0).point_count(), both.point_count());
    }

    #[test]
    fn clip_splits_a_triangle_that_crosses_the_plane() {
        let mut geo = Geometry::new();
        let a = geo.add_point(Vec3::new(-1.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        let b = geo.add_point(Vec3::new(1.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        let c = geo.add_point(Vec3::new(0.0, 1.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        geo.add_tri(a, b, c);

        let clipped = clip(&geo, 0, 0.0, true);
        assert_eq!(clipped.point_count(), 4);
        assert_eq!(clipped.tri_count(), 2);
        assert!(clipped.positions.iter().all(|position| position.x >= -1e-4));

        // Keeping the other side leaves the same two triangles sewn the other way.
        let negative = clip(&geo, 0, 0.0, false);
        assert_eq!(negative.tri_count(), 2);
        assert!(negative.positions.iter().all(|position| position.x <= 1e-4));
    }

    #[test]
    fn measure_writes_a_third_of_each_using_triangle() {
        let mut geo = Geometry::new();
        let a = geo.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        let b = geo.add_point(Vec3::X, Vec3::Y, Vec3::ONE, 1.0);
        let c = geo.add_point(Vec3::Y, Vec3::Y, Vec3::ONE, 1.0);
        geo.add_tri(a, b, c);

        let measured = measure_area(&geo);
        let area = measured.attributes.float("area", 0).unwrap_or(0.0);
        assert!(
            (area - 0.5 / 3.0).abs() < 1e-6,
            "half a unit triangle, shared"
        );
    }

    #[test]
    fn sort_orders_points_and_their_attributes() {
        let mut geo = Geometry::new();
        geo.add_point(Vec3::new(2.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        geo.add_point(Vec3::new(0.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        geo.add_tri(0, 1, 0);
        geo.attributes
            .floats
            .insert("height".to_string(), vec![2.0, 0.0]);

        let sorted = sort_by_attribute(&geo, "height", false);
        assert_eq!(sorted.positions[0].x, 0.0);
        assert_eq!(sorted.attributes.float("height", 0), Some(0.0));
        assert_eq!(sorted.tri_count(), 1);
    }

    #[test]
    fn group_expand_grows_across_shared_edges() {
        let mut geo = Geometry::new();
        for x in [0.0, 1.0, 0.0, 1.0] {
            geo.add_point(Vec3::new(x, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        }
        geo.add_tri(0, 1, 2);
        geo.add_tri(1, 3, 2);

        let grown = group_expand(&geo, "0", "grown", 1);
        assert_eq!(
            grown.groups.points.get("grown"),
            Some(&vec![0, 1, 2]),
            "one step reaches the points that share an edge with 0"
        );
    }

    #[test]
    fn attribute_transfer_reads_the_nearest_point() {
        let mut target = Geometry::new();
        target.add_point(Vec3::new(0.5, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        let mut source = Geometry::new();
        source.add_point(Vec3::new(0.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        source.add_point(Vec3::new(10.0, 0.0, 0.0), Vec3::Y, Vec3::ONE, 1.0);
        source
            .attributes
            .floats
            .insert("height".to_string(), vec![1.0, 9.0]);

        let transferred = attribute_transfer(&target, &source, "height", 0.0);
        assert_eq!(transferred.attributes.float("height", 0), Some(1.0));
        // A distance shorter than the nearest point keeps the target value.
        let mut far = target.clone();
        far.attributes
            .floats
            .insert("height".to_string(), vec![7.0]);
        let kept = attribute_transfer(&far, &source, "height", 0.1);
        assert_eq!(kept.attributes.float("height", 0), Some(7.0));
    }

    #[test]
    fn capsule_is_a_closed_shell() {
        let capsule = capsule_mesh(0.5, 1.0, 16);
        assert!(capsule.tri_count() > 0);
        assert_eq!(capsule.indices.len() % 3, 0);
        let bounds = capsule.bounds();
        assert!((bounds.max.y - 1.0).abs() < 0.01);
        assert!((bounds.min.y + 1.0).abs() < 0.01);
        assert!((bounds.max.x - 0.5).abs() < 0.01);
        // Every edge is shared by two triangles, so the shell is closed.
        let mut edges = std::collections::HashMap::new();
        for tri in capsule.indices.chunks_exact(3) {
            for edge in 0..3 {
                let a = tri[edge];
                let b = tri[(edge + 1) % 3];
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        assert!(edges.values().all(|used| *used == 2), "capsule is closed");
    }

    #[test]
    fn add_reads_points_and_cleans_degenerate_triangles() {
        let added = add_mesh("0 0 0; 1 0 0; 0 1 0", true);
        assert_eq!(added.point_count(), 3);
        assert_eq!(added.tri_count(), 1);
        let points = add_mesh("0 0 0 1 0 0 0 1 0 1 1 0", false);
        assert_eq!(points.point_count(), 4);
        assert_eq!(points.tri_count(), 0);

        let mut duplicated = added.clone();
        duplicated.add_tri(0, 0, 1);
        let cleaned = clean(&duplicated, 0.0, true);
        assert_eq!(cleaned.tri_count(), 1);
        assert_eq!(cleaned.point_count(), 3);
    }

    #[test]
    fn poly_extrude_lifts_a_face_and_walls_its_edges() {
        let mut geo = Geometry::new();
        let a = geo.add_point(Vec3::ZERO, Vec3::Z, Vec3::ONE, 1.0);
        let b = geo.add_point(Vec3::X, Vec3::Z, Vec3::ONE, 1.0);
        let c = geo.add_point(Vec3::Y, Vec3::Z, Vec3::ONE, 1.0);
        geo.add_tri(a, b, c);

        let extruded = poly_extrude(&geo, "", 0.5);
        assert_eq!(extruded.point_count(), 6);
        // One cap and two walls for each of the three boundary edges.
        assert_eq!(extruded.tri_count(), 7);
        assert!(extruded.positions.iter().any(|position| position.z > 0.49));

        // A group outside the mesh selects nothing, so nothing moves.
        assert_eq!(poly_extrude(&geo, "9", 0.5).tri_count(), 1);
    }

    #[test]
    fn divide_splits_each_triangle_into_smaller_ones() {
        let mut geo = Geometry::new();
        let a = geo.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        let b = geo.add_point(Vec3::X, Vec3::Y, Vec3::ONE, 1.0);
        let c = geo.add_point(Vec3::Y, Vec3::Y, Vec3::ONE, 1.0);
        geo.add_tri(a, b, c);

        let divided = divide(&geo, 1);
        assert_eq!(divided.point_count(), 6);
        assert_eq!(divided.tri_count(), 4);
        // Every smaller triangle still faces the original way.
        for tri in divided.indices.chunks_exact(3) {
            let a = divided.positions[tri[0] as usize];
            let b = divided.positions[tri[1] as usize];
            let c = divided.positions[tri[2] as usize];
            assert!((b - a).cross(c - a).dot(Vec3::Z) > 0.0, "winding");
        }
    }

    #[test]
    fn poly_reduce_welds_down_to_the_percentage() {
        let grid = grid_mesh(Vec2::splat(2.0), 4);
        let reduced = poly_reduce(&grid, 50.0);
        assert!(reduced.tri_count() < grid.tri_count());
        assert!(reduced.tri_count() > 0);
        // A hundred percent keeps the mesh alone.
        assert_eq!(poly_reduce(&grid, 100.0).tri_count(), grid.tri_count());
    }

    #[test]
    fn poly_cap_closes_the_open_boundary_of_a_triangle() {
        let mut open = Geometry::new();
        let a = open.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        let b = open.add_point(Vec3::X, Vec3::Y, Vec3::ONE, 1.0);
        let c = open.add_point(Vec3::Y, Vec3::Y, Vec3::ONE, 1.0);
        open.add_tri(a, b, c);

        // One triangle has a single boundary loop, capped into three more.
        let capped = poly_cap(&open, "");
        assert_eq!(capped.tri_count(), 4);
        assert_eq!(capped.point_count(), 4);

        // Capping a welded closed box adds nothing.
        let block = fuse(&box_mesh(Vec3::splat(2.0), 1), 1e-4);
        assert_eq!(poly_cap(&block, "").tri_count(), block.tri_count());
    }

    #[test]
    fn swept_and_extruded_surfaces_wind_outward() {
        let path = line_points(4.0, 8);
        let sweep = sweep(&path, 0.3, 10, true);
        assert_eq!(winding_errors(&sweep), 0, "sweep winding");

        for distance in [-0.5, 0.5] {
            let shell = extrude(&grid_mesh(Vec2::splat(2.0), 3), distance);
            assert_eq!(winding_errors(&shell), 0, "extrude winding {distance}");
            assert!(shell.bounds().is_valid());
            // A grid extruded into a slab is convex: every face, including the
            // side walls, must point away from the slab centre. Checking the
            // geometry rather than the stored normals catches a wall that is
            // wound inward for a negative distance.
            let centre = shell.bounds().center();
            for tri in shell.indices.chunks_exact(3) {
                let a = shell.positions[tri[0] as usize];
                let b = shell.positions[tri[1] as usize];
                let c = shell.positions[tri[2] as usize];
                let face = (b - a).cross(c - a).normalize_or_zero();
                let out = (a + b + c) / 3.0 - centre;
                assert!(
                    face.dot(out) > -1e-4,
                    "extrude {distance} has an inward face at {a:?}"
                );
            }
        }
    }

    #[test]
    fn every_platonic_solid_has_closed_flat_faces() {
        for (shape, triangles, points) in [
            (0, 4, 12),
            (1, 12, 24),
            (2, 8, 24),
            (3, 36, 60),
            (4, 20, 60),
        ] {
            let geo = platonic_mesh(shape, 1.0);
            assert_eq!(geo.tri_count(), triangles, "shape {shape}");
            assert_eq!(geo.point_count(), points, "shape {shape}");
            let bounds = geo.bounds();
            assert!(bounds.is_valid(), "shape {shape}");
            assert!(bounds.radius() > 0.5, "shape {shape}");
        }
    }

    #[test]
    fn segment_mesh_has_end_rings() {
        let geo = segment_mesh(Vec3::ZERO, Vec3::X * 2.0, 0.05, 4);
        assert_eq!(geo.point_count(), 8);
        // Four side quads plus two four-sided caps: six quads, twelve render
        // triangles and no triangle primitives.
        assert_eq!(geo.tri_count(), 12);
        assert_eq!(geo.logical_prim_count(), 6);
        assert!(geo.logical_polygons().iter().all(|face| face.len() == 4));
        assert!(geo.bounds().is_valid());
    }

    fn assert_class_integrity(geo: &Geometry) {
        for (name, column) in &geo.vertex_attributes.floats {
            assert_eq!(column.len(), geo.indices.len(), "vertex float {name}");
        }
        for (name, column) in &geo.vertex_attributes.vectors {
            assert_eq!(column.len(), geo.indices.len(), "vertex vector {name}");
        }
        for (name, members) in &geo.vertex_groups.corners {
            assert!(
                members
                    .iter()
                    .all(|corner| (*corner as usize) < geo.indices.len()),
                "vertex group {name} points at a real corner"
            );
        }
        let edges = geo.unique_edges();
        for (name, members) in &geo.edge_groups.edges {
            assert!(
                members.iter().all(|edge| edges.binary_search(edge).is_ok()),
                "edge group {name} points at a real edge"
            );
        }
        for (name, column) in &geo.prim_attributes.floats {
            assert_eq!(column.len(), geo.tri_count(), "primitive float {name}");
        }
        for (name, column) in &geo.prim_attributes.vectors {
            assert_eq!(column.len(), geo.tri_count(), "primitive vector {name}");
        }
        for (name, members) in &geo.prim_groups {
            assert!(
                members
                    .iter()
                    .all(|index| (*index as usize) < geo.tri_count()),
                "primitive group {name} points at a real triangle"
            );
        }
    }

    #[test]
    fn extrusion_keeps_vertex_and_edge_classes_valid() {
        let mut cube = box_mesh(Vec3::ONE, 1);
        cube.vertex_attributes.floats.insert(
            "corner".to_string(),
            (0..cube.indices.len()).map(|index| index as f32).collect(),
        );
        cube.vertex_groups
            .corners
            .insert("corners".to_string(), vec![0, 2, 5]);
        cube.edge_groups
            .edges
            .insert("edges".to_string(), vec![[0, 1]]);
        cube.prim_attributes
            .floats
            .insert("prim".to_string(), vec![0.5; cube.tri_count()]);
        cube.prim_groups.insert("prims".to_string(), vec![0, 2]);
        let shell = extrude(&cube, 0.2);
        assert!(shell.tri_count() > cube.tri_count());
        assert_class_integrity(&shell);
        assert_eq!(
            shell.vertex_attributes.floats["corner"].len(),
            shell.indices.len()
        );
        assert_eq!(
            shell.prim_attributes.floats["prim"].len(),
            shell.tri_count()
        );
    }

    #[test]
    fn reverse_winding_keeps_vertex_data_on_the_same_corner() {
        let mut mesh = box_mesh(Vec3::ONE, 1);
        mesh.vertex_attributes.floats.insert(
            "tag".to_string(),
            (0..mesh.indices.len()).map(|index| index as f32).collect(),
        );
        mesh.vertex_groups
            .corners
            .insert("corner".to_string(), vec![1]);
        let old_value = mesh.vertex_attributes.floats["tag"][1];
        mesh.reverse_winding();
        let new_corner = mesh.vertex_groups.corners["corner"][0] as usize;
        assert_eq!(mesh.vertex_attributes.floats["tag"][new_corner], old_value);
        assert_eq!(new_corner, 2);
    }

    #[test]
    fn old_geometry_json_gets_empty_new_classes() {
        let json = r#"{"positions":[],"normals":[],"colors":[],"indices":[],"pscale":[]}"#;
        let geo: Geometry = serde_json::from_str(json).expect("old geometry");
        assert!(geo.vertex_attributes.floats.is_empty());
        assert!(geo.vertex_attributes.vectors.is_empty());
        assert!(geo.vertex_groups.corners.is_empty());
        assert!(geo.edge_groups.edges.is_empty());
    }

    #[test]
    fn vertex_and_edge_data_survive_a_merge() {
        let mut first = box_mesh(Vec3::ONE, 1);
        first.vertex_attributes.floats.insert(
            "corner".to_string(),
            (0..first.indices.len()).map(|i| i as f32).collect(),
        );
        first
            .vertex_groups
            .corners
            .insert("corners".to_string(), vec![0, 2]);
        first
            .edge_groups
            .edges
            .insert("edges".to_string(), vec![[0, 1]]);
        let second = first.transformed(Mat4::IDENTITY, Vec3::ONE);
        let merged = Geometry::merged(&[&first, &second]);
        let corner_offset = first.indices.len() as u32;
        assert_eq!(
            merged.vertex_attributes.floats["corner"].len(),
            merged.indices.len()
        );
        assert_eq!(
            merged.vertex_groups.corners["corners"],
            vec![0, 2, corner_offset, corner_offset + 2]
        );
        let point_offset = first.point_count() as u32;
        assert_eq!(
            merged.edge_groups.edges["edges"],
            vec![[0, 1], [point_offset, point_offset + 1]]
        );
        assert_eq!(
            merged.unique_edges().len(),
            48,
            "two boxes of 24 quad edges"
        );
    }
}
