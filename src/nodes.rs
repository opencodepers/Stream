//! The SOP node library: data driven definitions, parameters, keyframed
//! parameters and the pure geometry operator behind every node type.
//!
//! Each node type publishes a static `NodeDef`: a category, an input list, a
//! parameter schema (label, range, default) and an evaluation function. The
//! inspector builds itself from the schema, which means a new operator only
//! needs its parameters and its operator written once.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use glam::{Mat4, Vec2, Vec3};
use noise::NoiseFn;
use opencodepers_ui::{Segment, Segmented, TextInput, Toggle};
use serde::{Deserialize, Serialize};

use crate::anim::{self, Anim, Channel};
use crate::attributes;
use crate::geometry::{self, Geometry, MAX_POINTS};
use crate::sop_ops;
use crate::sop_presets;
use crate::text;
use crate::theme;
use crate::ui;

// ---- node kinds ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NodeKind {
    File,
    Box,
    Sphere,
    Grid,
    Torus,
    Tube,
    Cone,
    Circle,
    Line,
    Path,
    Font,
    Platonic,
    Camera,
    Light,
    Transform,
    Mountain,
    Noise,
    Twist,
    Bend,
    Taper,
    Color,
    Normal,
    Subdivide,
    /// Turn every logical polygon into independent triangle primitives.
    Triangulate,
    Smooth,
    Mirror,
    Attribute,
    AttributeAdjust,
    GroupCreate,
    Resample,
    Carve,
    Reverse,
    Delete,
    Fuse,
    Peak,
    CopyAndTransform,
    UvProject,
    AttributeDelete,
    AttributeRename,
    AttributeNoise,
    AttributeWrangle,
    /// A CVEX runner: compile one snippet and run it over input points or a
    /// second surface input.
    Cvex,
    /// Fur CVEX: run one VEX snippet over fur or curve geometry, per point or
    /// per curve, with curve attributes, `furscale`, length preservation and an
    /// entry function.
    CvexFur,
    /// A Python SOP: the script runs once and edits the geometry itself.
    PythonSop,
    /// A per-frame file cache for solver output.
    FileCache,
    /// A DOP network: solver objects, a microsolver chain and resumable state.
    DopNetwork,
    /// A POP network: a particle stream, an ordered POP chain and resumable state.
    PopNetwork,
    /// A FEM network: a tetrahedral body, an ordered FEM chain and resumable state.
    FemNetwork,
    /// A VOP network: a graph of typed nodes evaluated per point or primitive.
    VopNetwork,
    ChopNetwork,
    LopNetwork,
    /// A COP network: an ordered graph of image operators that cooks a picture.
    CopNetwork,
    /// A material network: a shading graph that answers the quantities a
    /// surface needs.
    MatNetwork,
    /// A TOP network: an ordered graph that cooks to a list of work items.
    TopNetwork,
    AttributeCopy,
    Measure,
    Sort,
    GroupCombine,
    AttributeTransfer,
    AttributeFrameOffset,
    Clip,
    GroupExpand,
    GroupShrink,
    Divide,
    PolyReduce,
    PolyCap,
    PolyExtrude,
    Capsule,
    Add,
    /// A time-driven particle simulation, evaluated from its Time parameter.
    ParticleSim,
    /// A Verlet cloth solver, Houdini's Vellum.
    Vellum,
    /// A rigid body solver with floor and body-body collisions.
    Rbd,
    /// A FLIP/PIC hybrid particle fluid with a sparse pressure grid.
    Flip,
    /// A sparse Eulerian smoke and fire solver.
    Pyro,
    /// A FLIP emitter lattice with velocity attributes.
    FlipSource,
    /// A narrow-band particle surface with whitewater for FLIP fluids.
    FlipSurface,
    /// Shades smoke, fire and temperature volumes for the viewport and renders.
    VolumeVisualize,
    /// A directional wind-sea wave spectrum for the Ocean Surface solver.
    OceanSpectrum,
    /// A FLIP-simulated ocean surface driven by an ocean spectrum, with fold foam.
    OceanSurface,
    /// Sparse VDB float volume built from polygons or points.
    VdbFromPolygons,
    /// CSG and arithmetic on two VDB grids.
    VdbCombine,
    /// Filter a VDB grid in its narrow band or active region.
    VdbSmooth,
    /// Resample a VDB grid onto a new voxel size.
    VdbResample,
    /// Activate the interior of a level set or a box of voxels.
    VdbActivate,
    /// Convert between VDB grids and polygon meshes.
    ConvertVdb,
    /// Blend sphere, ellipsoid, capsule, plane and box field elements into one
    /// polygonised iso-surface mesh.
    Metaball,
    Ripple,
    Clean,
    AttributeBlur,
    GroupRename,
    GroupDelete,
    GroupCopy,
    Enumerate,
    Boolean,
    Merge,
    CopyToPoints,
    Scatter,
    Switch,
    Null,
    /// Render ROP: holds sequence, format and AOV settings and passes geometry.
    RenderRop,
    Blast,
    Sweep,
    Extrude,
    /// Voxel remesh: rebuild the surface from an occupancy grid.
    Remesh,
    /// Chamfer every edge with an inset ring.
    PolyBevel,
    /// Collapse short selected edges to simplify the mesh.
    Dissolve,
    /// Harmonic UV unwrap into a vector attribute.
    UvUnwrap,
    /// Houdini's For-Each: run a child network once per point, primitive or
    /// connected piece and merge the results.
    ForEach,
    /// Start of a loop block inside a subnet or For-Each child network.
    BlockBegin,
    /// End of a loop block begun by Block Begin.
    BlockEnd,
    /// Re-evaluates its input at a shifted or fixed frame.
    TimeShift,
    /// Per-frame geometry cache that skips recooking upstream frames.
    Cache,
    /// Blend between two inputs by a mix factor or weight attribute.
    Blend,
    /// A node that owns a child SOP network, Houdini's Subnet.
    Subnet,
    /// The parent Subnet's input inside the child network.
    SubnetInput,
    // ---- curves and surfaces ---------------------------------------------------
    Curve,
    Revolve,
    Loft,
    Skin,
    /// Real rational NURBS curve from control points, degree 1 to 3.
    NurbsCurve,
    /// Real rational NURBS surface from a control net, degree 1 to 3.
    NurbsSurface,
    /// Piecewise Bezier curve.
    BezierCurve,
    /// Piecewise Bezier surface patch.
    BezierPatch,
    /// Convert a NURBS or Bezier primitive to NURBS, Bezier or polygons.
    ConvertSurface,
    /// Surface of revolution around an axis with exact rational arcs.
    SurfaceRevolve,
    /// Skin or loft a NURBS surface through input curves.
    SkinSurface,
    Join,
    Ends,
    // ---- bounds and cleanup ----------------------------------------------------
    Bbox,
    Bound,
    Align,
    Facet,
    EdgeCusp,
    Refine,
    Debride,
    PolyFill,
    /// Draw polygon outlines on the construction plane.
    PolyDraw,
    PolyWire,
    Hole,
    Wave,
    Magnet,
    EdgeCollapse,
    // ---- attributes, groups and UVs -------------------------------------------
    UvTransform,
    UvFlatten,
    AttributeCreate,
    /// Attribute Visualise: colour geometry by any attribute with a legend.
    AttributeVisualise,
    AttributeRandomize,
    Connectivity,
    Group,
    GroupTransfer,
    PolyFrame,
    AttributeInterpolate,
    // ---- second batch: curves, polygons and topology --------------------------
    Sprite,
    PointGenerate,
    Spiral,
    SuperQuad,
    Starburst,
    DrawCurve,
    LSystem,
    PolyPath,
    /// Knit curves and polylines into a surface of quads.
    PolyKnit,
    PolySpline,
    TriBezier,
    CircleFromEdges,
    CircleSpline,
    CopyToCurves,
    Instance,
    Stitch,
    PolySplit,
    PolyCut,
    PolyDoctor,
    Triangulate2D,
    TriDivide,
    PolySoup,
    PolyBridge,
    PolyExpand2D,
    PolyHinge,
    PolyPatch,
    PolyLoft,
    Unsubdivide,
    EdgeDivide,
    PointWeld,
    Chain,
    ConnectAdjacentPieces,
    EdgeFracture,
    SeparatePieces,
    LinearReduce,
    ExtractContours,
    ExtractCentroid,
    EnumeratePairs,
    // ---- second batch: attributes and groups ----------------------------------
    AttributePromote,
    AttributeSort,
    AttributeFade,
    AttributeMirror,
    AttributeCast,
    AttributeComposite,
    AttributeSwap,
    AttributeCombine,
    AttributeExpression,
    AttributeFill,
    AttributeRemap,
    AttributeReorient,
    AttributeAdjustColor,
    DistanceAlongGeometry,
    DistanceFromGeometry,
    Proximity,
    TransformByAttribute,
    RestPosition,
    BlastByAttribute,
    AttributeTransferByUV,
    ExtractTransform,
    GroupFindPath,
    GroupRange,
    GroupExpression,
    GroupInvert,
    GroupPromote,
    GroupFromAttributeBoundary,
    GroupsFromName,
    // ---- second batch: deformers, UVs and utility -----------------------------
    Inflate,
    Deflate,
    Bulge,
    Shrinkwrap,
    Ray,
    SoftPeak,
    SoftTransform,
    DeltaMush,
    EdgeRelax,
    EdgeStraighten,
    Laplacian,
    Comb,
    WindingNumber,
    Flatten,
    Fractal,
    Sculpt,
    Trail,
    SequenceBlend,
    BlendShapes,
    MatchSize,
    SwitchIf,
    AttributeFromParameters,
    SplineCap,
    EdgeEqualize,
    Visibility,
    UvLayout,
    UvTexture,
    UvFuse,
    UvRelax,
    UvPelt,
    UvAutoSeam,
    /// UV Smooth: Taubin smoothing of UVs inside islands.
    UvSmooth,
    /// UV Stitch: merge UV islands along seams.
    UvStitch,
    /// UV Transfer: copy UVs between meshes.
    UvTransfer,
    /// UV Noise: Perlin or Worley noise displacement of UVs.
    UvNoise,
    /// UDIM Tiles: pack UV islands into a 1001+ tile grid.
    UdimTiles,
    /// UV Bake: bake material colour, normal, AO or curvature into a texture.
    UvBake,
    /// Texture Border: extend UV islands into padding with border polygons.
    TextureBorder,
    /// Material Assign: per-face material, texture and UV set attributes.
    MaterialAssign,
    CurveIntersect,
    ObjectMerge,
    UnpackPoints,
    EdgeTransport,
    // ---- third batch: topology, subdivision, UVs and terrain ----------------
    Topology,
    Repair,
    CatmullClark,
    UvPack,
    Heightfield,
    Erode,
    /// A fractal noise heightfield with Perlin, Simplex or Worley patterns.
    HeightfieldNoise,
    /// A base terrain shape: cone, ridge, island falloff or ramp.
    HeightfieldPattern,
    /// A separable box blur on a heightfield.
    HeightfieldBlur,
    /// Remap, scale, offset, invert and clamp a heightfield.
    HeightfieldAdjust,
    /// Write a slope mask attribute on a heightfield.
    HeightfieldMaskSlope,
    /// Write a height mask attribute on a heightfield.
    HeightfieldMaskHeight,
    /// Write a curvature mask attribute on a heightfield.
    HeightfieldMaskCurvature,
    /// Droplet hydraulic erosion on a heightfield.
    HeightfieldHydraulicErosion,
    /// Talus-angle thermal erosion on a heightfield.
    HeightfieldThermalErosion,
    /// Talus-angle mass wasting on a heightfield.
    HeightfieldSlump,
    /// Convert a heightfield to a triangle mesh with optional LOD reduction.
    HeightfieldToMesh,
    /// Scatter points on a heightfield by a slope, height or curvature mask.
    ScatterOnHeightfield,
    /// Emitter box for a fluid solve.
    FluidSource,
    /// SPH fluid solver with container, viscosity and surface tension.
    FluidSolve,
    /// Convert fluid particles into readable water points.
    FluidToPoints,
    /// Mesh water points with a density isosurface.
    FluidSurface,
    /// A flat cloth grid in the XZ plane.
    ClothGrid,
    /// Mark a pin set on cloth points.
    ClothPin,
    /// Position-based cloth solver with wind and collisions.
    ClothSolve,
    /// Constant plus noise wind for cloth.
    Wind,
    /// Voronoi fracture of an input mesh into pieces.
    Fracture,
    /// One point at every fractured piece centroid.
    FracturePoints,
    /// Glue constraint geometry for fractured pieces with a breaking force.
    FractureConfigure,
    /// Impulse-based rigid body solver for fractured pieces.
    RbdSolve,
    /// Ground plane collider for the RBD solver.
    CollisionGround,
    /// Glue bonds between neighbouring fractured pieces.
    Glue,
    /// Constraint geometry for the RBD and cloth solvers.
    ConstraintNetwork,
    Ocean,
    Hair,
    /// Grows groomable guide curves with width and root UV from a surface.
    HairGrow,
    /// Bends hair guides toward a direction.
    HairComb,
    /// Pushes, pulls or smooths guide points inside a brush ball.
    HairBrush,
    /// Pulls guide tips together into clumps.
    HairClump,
    /// Adds seeded noise along the guides.
    HairFrizz,
    /// Sets the per-point strand width.
    HairWidth,
    /// Interpolates guide curves to the full hair count from root UV.
    HairInterp,
    /// Saves and loads a groom cache.
    HairCache,
    /// Adds seeded 3D noise displacement to hair guides.
    HairNoise,
    /// Skins groomed guides to a Capture so fur follows a posed rig.
    HairSkin,
    Wire,
    BezierSurface,
    AttributeConvert,
    Volume,
    /// Convert curve primitives to polygon or polyline geometry.
    Convert,
    /// Polygonize a dense scalar volume with marching tetrahedra.
    IsoSurface,
    /// Pack the input geometry into one transformable primitive.
    Pack,
    /// Expand packed primitives into ordinary geometry.
    Unpack,
    /// Edit the transform of one packed primitive.
    PackedTransform,
    /// A material point method snow and sand solver.
    Mpm,
    /// A tetrahedral finite element soft body.
    Fem,
    /// Steering crowd agents on an optional terrain.
    Crowd,
    /// An automatic bone chain with linear blend skinning.
    Rig,
    /// A joint hierarchy built from points, with bones as display geometry.
    Skeleton,
    /// Skin weights captured from a mesh to a skeleton.
    Capture,
    /// Forward and inverse kinematic posing of a skeleton.
    RigPose,
    /// Linear blend skinning of a captured mesh from a posed skeleton.
    PointDeform,
    /// An APEX graph that drives joint rotations on a skeleton.
    ApexRig,
    /// An object node that owns a SOP network at /obj/<name>/sopnet.
    ObjGeo,
    /// An object node that transforms its input object.
    ObjXform,
    /// An object node that merges several objects.
    ObjMerge,
    /// An object node that instances its input over a reference object.
    ObjInstance,
    /// An object node that is a named pass-through.
    ObjNull,
    /// An object node that is a camera.
    ObjCam,
    /// An object node that is a light.
    ObjLight,
    /// A spline-network version of a polygon primitive (closed or open
    /// spline curves through placed control points).
    SplinePrimitive,
    /// A spline network: placed control points and pen curves through them.
    SplineNetwork,
    /// Fills the 3, 4 and 5-sided loops of a spline network with patches and
    /// freezes them to logical polygons.
    SplinePatches,
    /// One curve toolset: draw, edit, append, extend, close, join, reverse,
    /// resample, smooth, refine, carve, trim, project and convert to polygons.
    CurveEdit,
    /// Catmull-Clark and Loop subdivision with creases, limit surface, cage
    /// display and interactive refinement.
    Subdivision,
    /// A first-class point cloud: generated points or points converted from
    /// the input geometry.
    PointCloud,
    /// Scatter a point cloud over the polygons of the input surface.
    PointCloudSurface,
    /// Thin a point cloud by density and by neighbour count inside a radius.
    PointCloudFilter,
    /// Combine two to eight point clouds into one.
    PointCloudMerge,
    /// Convert a point cloud into ordinary point geometry.
    PointCloudToPoints,
    /// Transfer attributes from a point cloud onto another geometry by proximity.
    AttributeFromPointCloud,
    /// Edit the shared geometry data model: typed attributes on any class and
    /// first-class point, vertex and primitive groups with promotion.
    GeoData,
    /// Query curves and surfaces: closest point, intersections, arc length,
    /// frames, curvature and NURBS/Bezier parameter evaluation.
    CurveSurfaceQuery,
    /// An operator created from an installed Houdini add-on. Its definition
    /// snapshot lives on the node (`Node.addon`), not in the static table.
    Addon,
    /// A breadth operator from `sop_presets::EXTRA`.
    Extra(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Generator,
    Modifier,
    Combiner,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Generator => "generator",
            Category::Modifier => "modifier",
            Category::Combiner => "combiner",
        }
    }
}

fn normalize_type_name(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

impl NodeKind {
    pub const PRIMARY: [NodeKind; 332] = [
        NodeKind::File,
        NodeKind::Box,
        NodeKind::Sphere,
        NodeKind::Grid,
        NodeKind::Torus,
        NodeKind::Tube,
        NodeKind::Cone,
        NodeKind::Circle,
        NodeKind::Line,
        NodeKind::Path,
        NodeKind::Font,
        NodeKind::Platonic,
        NodeKind::Camera,
        NodeKind::Light,
        NodeKind::Transform,
        NodeKind::Mountain,
        NodeKind::Noise,
        NodeKind::Twist,
        NodeKind::Bend,
        NodeKind::Taper,
        NodeKind::Color,
        NodeKind::Normal,
        NodeKind::Subdivide,
        NodeKind::Triangulate,
        NodeKind::Smooth,
        NodeKind::Mirror,
        NodeKind::Attribute,
        NodeKind::AttributeAdjust,
        NodeKind::GroupCreate,
        NodeKind::Resample,
        NodeKind::Carve,
        NodeKind::Reverse,
        NodeKind::Delete,
        NodeKind::Fuse,
        NodeKind::Peak,
        NodeKind::CopyAndTransform,
        NodeKind::UvProject,
        NodeKind::AttributeDelete,
        NodeKind::AttributeRename,
        NodeKind::AttributeNoise,
        NodeKind::AttributeWrangle,
        NodeKind::Cvex,
        NodeKind::CvexFur,
        NodeKind::PythonSop,
        NodeKind::AttributeCopy,
        NodeKind::Measure,
        NodeKind::Sort,
        NodeKind::GroupCombine,
        NodeKind::AttributeTransfer,
        NodeKind::Clip,
        NodeKind::GroupExpand,
        NodeKind::GroupShrink,
        NodeKind::Divide,
        NodeKind::PolyReduce,
        NodeKind::PolyCap,
        NodeKind::PolyExtrude,
        NodeKind::Capsule,
        NodeKind::Add,
        NodeKind::ParticleSim,
        NodeKind::Vellum,
        NodeKind::Rbd,
        NodeKind::Flip,
        NodeKind::Pyro,
        NodeKind::FlipSource,
        NodeKind::FlipSurface,
        NodeKind::VolumeVisualize,
        NodeKind::OceanSpectrum,
        NodeKind::OceanSurface,
        NodeKind::VdbFromPolygons,
        NodeKind::VdbCombine,
        NodeKind::VdbSmooth,
        NodeKind::VdbResample,
        NodeKind::VdbActivate,
        NodeKind::ConvertVdb,
        NodeKind::Metaball,
        NodeKind::Clean,
        NodeKind::AttributeBlur,
        NodeKind::GroupRename,
        NodeKind::GroupDelete,
        NodeKind::GroupCopy,
        NodeKind::Enumerate,
        NodeKind::Boolean,
        NodeKind::Merge,
        NodeKind::CopyToPoints,
        NodeKind::Scatter,
        NodeKind::Switch,
        NodeKind::Null,
        NodeKind::RenderRop,
        NodeKind::Blast,
        NodeKind::Sweep,
        NodeKind::Extrude,
        NodeKind::Remesh,
        NodeKind::PolyBevel,
        NodeKind::Dissolve,
        NodeKind::UvUnwrap,
        NodeKind::ForEach,
        NodeKind::BlockBegin,
        NodeKind::BlockEnd,
        NodeKind::TimeShift,
        NodeKind::Cache,
        NodeKind::Blend,
        NodeKind::Subnet,
        NodeKind::Curve,
        NodeKind::Revolve,
        NodeKind::Loft,
        NodeKind::Skin,
        NodeKind::Join,
        NodeKind::Ends,
        NodeKind::Bbox,
        NodeKind::Bound,
        NodeKind::Align,
        NodeKind::Facet,
        NodeKind::EdgeCusp,
        NodeKind::Refine,
        NodeKind::Debride,
        NodeKind::PolyFill,
        NodeKind::PolyDraw,
        NodeKind::PolyWire,
        NodeKind::Hole,
        NodeKind::Wave,
        NodeKind::Magnet,
        NodeKind::EdgeCollapse,
        NodeKind::UvTransform,
        NodeKind::UvFlatten,
        NodeKind::AttributeCreate,
        NodeKind::AttributeVisualise,
        NodeKind::AttributeRandomize,
        NodeKind::Connectivity,
        NodeKind::Group,
        NodeKind::GroupTransfer,
        NodeKind::PolyFrame,
        NodeKind::AttributeInterpolate,
        NodeKind::Sprite,
        NodeKind::PointGenerate,
        NodeKind::Spiral,
        NodeKind::SuperQuad,
        NodeKind::Starburst,
        NodeKind::DrawCurve,
        NodeKind::LSystem,
        NodeKind::PolyPath,
        NodeKind::PolyKnit,
        NodeKind::PolySpline,
        NodeKind::TriBezier,
        NodeKind::CircleFromEdges,
        NodeKind::CircleSpline,
        NodeKind::CopyToCurves,
        NodeKind::Instance,
        NodeKind::Stitch,
        NodeKind::PolySplit,
        NodeKind::PolyCut,
        NodeKind::PolyDoctor,
        NodeKind::Triangulate2D,
        NodeKind::TriDivide,
        NodeKind::PolySoup,
        NodeKind::PolyBridge,
        NodeKind::PolyExpand2D,
        NodeKind::PolyHinge,
        NodeKind::PolyPatch,
        NodeKind::PolyLoft,
        NodeKind::Unsubdivide,
        NodeKind::EdgeDivide,
        NodeKind::PointWeld,
        NodeKind::Chain,
        NodeKind::ConnectAdjacentPieces,
        NodeKind::EdgeFracture,
        NodeKind::SeparatePieces,
        NodeKind::LinearReduce,
        NodeKind::ExtractContours,
        NodeKind::ExtractCentroid,
        NodeKind::EnumeratePairs,
        NodeKind::AttributePromote,
        NodeKind::AttributeSort,
        NodeKind::AttributeFade,
        NodeKind::AttributeMirror,
        NodeKind::AttributeCast,
        NodeKind::AttributeComposite,
        NodeKind::AttributeSwap,
        NodeKind::AttributeCombine,
        NodeKind::AttributeExpression,
        NodeKind::AttributeFill,
        NodeKind::AttributeRemap,
        NodeKind::AttributeReorient,
        NodeKind::AttributeAdjustColor,
        NodeKind::DistanceAlongGeometry,
        NodeKind::DistanceFromGeometry,
        NodeKind::Proximity,
        NodeKind::TransformByAttribute,
        NodeKind::RestPosition,
        NodeKind::BlastByAttribute,
        NodeKind::AttributeTransferByUV,
        NodeKind::ExtractTransform,
        NodeKind::GroupFindPath,
        NodeKind::GroupRange,
        NodeKind::GroupExpression,
        NodeKind::GroupInvert,
        NodeKind::GroupPromote,
        NodeKind::GroupFromAttributeBoundary,
        NodeKind::GroupsFromName,
        NodeKind::Inflate,
        NodeKind::Deflate,
        NodeKind::Bulge,
        NodeKind::Shrinkwrap,
        NodeKind::Ray,
        NodeKind::SoftPeak,
        NodeKind::SoftTransform,
        NodeKind::DeltaMush,
        NodeKind::EdgeRelax,
        NodeKind::EdgeStraighten,
        NodeKind::Laplacian,
        NodeKind::Comb,
        NodeKind::WindingNumber,
        NodeKind::Flatten,
        NodeKind::Fractal,
        NodeKind::Sculpt,
        NodeKind::Trail,
        NodeKind::SequenceBlend,
        NodeKind::BlendShapes,
        NodeKind::MatchSize,
        NodeKind::SwitchIf,
        NodeKind::AttributeFromParameters,
        NodeKind::SplineCap,
        NodeKind::EdgeEqualize,
        NodeKind::Visibility,
        NodeKind::UvLayout,
        NodeKind::UvTexture,
        NodeKind::UvFuse,
        NodeKind::UvRelax,
        NodeKind::UvPelt,
        NodeKind::UvAutoSeam,
        NodeKind::UvSmooth,
        NodeKind::UvStitch,
        NodeKind::UvTransfer,
        NodeKind::UvNoise,
        NodeKind::UdimTiles,
        NodeKind::UvBake,
        NodeKind::TextureBorder,
        NodeKind::MaterialAssign,
        NodeKind::CurveIntersect,
        NodeKind::ObjectMerge,
        NodeKind::UnpackPoints,
        NodeKind::EdgeTransport,
        NodeKind::Topology,
        NodeKind::Repair,
        NodeKind::CatmullClark,
        NodeKind::UvPack,
        NodeKind::Heightfield,
        NodeKind::Erode,
        NodeKind::HeightfieldNoise,
        NodeKind::HeightfieldPattern,
        NodeKind::HeightfieldBlur,
        NodeKind::HeightfieldAdjust,
        NodeKind::HeightfieldMaskSlope,
        NodeKind::HeightfieldMaskHeight,
        NodeKind::HeightfieldMaskCurvature,
        NodeKind::HeightfieldHydraulicErosion,
        NodeKind::HeightfieldThermalErosion,
        NodeKind::HeightfieldSlump,
        NodeKind::HeightfieldToMesh,
        NodeKind::ScatterOnHeightfield,
        NodeKind::FluidSource,
        NodeKind::FluidSolve,
        NodeKind::FluidToPoints,
        NodeKind::FluidSurface,
        NodeKind::ClothGrid,
        NodeKind::ClothPin,
        NodeKind::ClothSolve,
        NodeKind::Wind,
        NodeKind::Fracture,
        NodeKind::FracturePoints,
        NodeKind::FractureConfigure,
        NodeKind::RbdSolve,
        NodeKind::CollisionGround,
        NodeKind::Glue,
        NodeKind::ConstraintNetwork,
        NodeKind::Ocean,
        NodeKind::Hair,
        NodeKind::HairGrow,
        NodeKind::HairComb,
        NodeKind::HairBrush,
        NodeKind::HairClump,
        NodeKind::HairFrizz,
        NodeKind::HairWidth,
        NodeKind::HairInterp,
        NodeKind::HairCache,
        NodeKind::HairNoise,
        NodeKind::HairSkin,
        NodeKind::Wire,
        NodeKind::BezierSurface,
        NodeKind::AttributeConvert,
        NodeKind::Volume,
        NodeKind::Convert,
        NodeKind::IsoSurface,
        NodeKind::Pack,
        NodeKind::Unpack,
        NodeKind::PackedTransform,
        NodeKind::Mpm,
        NodeKind::Fem,
        NodeKind::Crowd,
        NodeKind::Rig,
        NodeKind::ObjGeo,
        NodeKind::ObjXform,
        NodeKind::ObjMerge,
        NodeKind::ObjInstance,
        NodeKind::ObjNull,
        NodeKind::ObjCam,
        NodeKind::ObjLight,
        NodeKind::SplinePrimitive,
        NodeKind::SplineNetwork,
        NodeKind::SplinePatches,
        NodeKind::CurveEdit,
        NodeKind::NurbsCurve,
        NodeKind::NurbsSurface,
        NodeKind::BezierCurve,
        NodeKind::BezierPatch,
        NodeKind::ConvertSurface,
        NodeKind::SurfaceRevolve,
        NodeKind::SkinSurface,
        NodeKind::Subdivision,
        NodeKind::Skeleton,
        NodeKind::Capture,
        NodeKind::RigPose,
        NodeKind::PointDeform,
        NodeKind::ApexRig,
        NodeKind::PointCloud,
        NodeKind::PointCloudSurface,
        NodeKind::PointCloudFilter,
        NodeKind::PointCloudMerge,
        NodeKind::PointCloudToPoints,
        NodeKind::AttributeFromPointCloud,
        NodeKind::GeoData,
        NodeKind::CurveSurfaceQuery,
        NodeKind::AttributeFrameOffset,
    ];

    /// Every node kind: the primary kinds and the breadth batch.
    pub fn all() -> &'static [NodeKind] {
        static ALL: OnceLock<Vec<NodeKind>> = OnceLock::new();
        ALL.get_or_init(|| {
            let mut kinds = Self::PRIMARY.to_vec();
            kinds.extend((0..sop_presets::EXTRA.len() as u16).map(NodeKind::Extra));
            kinds
        })
    }

    /// Short tooltip note for nodes that intentionally differ from the
    /// polygon-preserving default, such as the two triangle makers.
    pub fn note(self) -> Option<&'static str> {
        match self {
            NodeKind::Triangulate2D => Some(
                "Triangulate 2D: deliberately makes triangles from flat polygon faces; it is a triangle maker on purpose",
            ),
            NodeKind::TriDivide => Some(
                "TriDivide: deliberately splits every polygon into triangles; it is a triangle maker on purpose",
            ),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NodeKind::File => "File",
            NodeKind::Box => "Box",
            NodeKind::Sphere => "Sphere",
            NodeKind::Grid => "Grid",
            NodeKind::Torus => "Torus",
            NodeKind::Tube => "Tube",
            NodeKind::Cone => "Cone",
            NodeKind::Circle => "Circle",
            NodeKind::Line => "Line",
            NodeKind::Path => "Path",
            NodeKind::Font => "Font",
            NodeKind::Platonic => "Platonic Solid",
            NodeKind::Camera => "Camera",
            NodeKind::Light => "Light",
            NodeKind::Transform => "Transform",
            NodeKind::Mountain => "Mountain",
            NodeKind::Noise => "Noise",
            NodeKind::Twist => "Twist",
            NodeKind::Bend => "Bend",
            NodeKind::Taper => "Taper",
            NodeKind::Color => "Color",
            NodeKind::Normal => "Normal",
            NodeKind::Subdivide => "Subdivide",
            NodeKind::Triangulate => "Triangulate",
            NodeKind::Smooth => "Smooth",
            NodeKind::Mirror => "Mirror",
            NodeKind::Attribute => "Attribute",
            NodeKind::AttributeAdjust => "Attribute Adjust",
            NodeKind::GroupCreate => "Group Create",
            NodeKind::Resample => "Resample",
            NodeKind::Carve => "Carve",
            NodeKind::Reverse => "Reverse",
            NodeKind::Delete => "Delete",
            NodeKind::Fuse => "Fuse",
            NodeKind::Peak => "Peak",
            NodeKind::CopyAndTransform => "Copy and Transform",
            NodeKind::UvProject => "UV Project",
            NodeKind::AttributeDelete => "Attribute Delete",
            NodeKind::AttributeRename => "Attribute Rename",
            NodeKind::AttributeNoise => "Attribute Noise",
            NodeKind::AttributeWrangle => "Attribute Wrangle",
            NodeKind::Cvex => "CVEX",
            NodeKind::CvexFur => "Fur CVEX",
            NodeKind::PythonSop => "Python",
            NodeKind::AttributeCopy => "Attribute Copy",
            NodeKind::Measure => "Measure",
            NodeKind::Sort => "Sort",
            NodeKind::GroupCombine => "Group Combine",
            NodeKind::AttributeTransfer => "Attribute Transfer",
            NodeKind::Clip => "Clip",
            NodeKind::GroupExpand => "Group Expand",
            NodeKind::GroupShrink => "Group Shrink",
            NodeKind::Divide => "Divide",
            NodeKind::PolyReduce => "PolyReduce",
            NodeKind::PolyCap => "PolyCap",
            NodeKind::PolyExtrude => "PolyExtrude",
            NodeKind::Capsule => "Capsule",
            NodeKind::Add => "Add",
            NodeKind::ParticleSim => "Particle Sim",
            NodeKind::Vellum => "Vellum",
            NodeKind::Rbd => "RBD",
            NodeKind::Ripple => "Ripple",
            NodeKind::FileCache => "File Cache",
            NodeKind::DopNetwork => "DOP Network",
            NodeKind::PopNetwork => "POP Network",
            NodeKind::FemNetwork => "FEM Network",
            NodeKind::VopNetwork => "VOP Network",
            NodeKind::ChopNetwork => "CHOP Network",
            NodeKind::LopNetwork => "LOP Network",
            NodeKind::CopNetwork => "COP Network",
            NodeKind::MatNetwork => "Material Network",
            NodeKind::TopNetwork => "TOP Network",
            NodeKind::Flip => "FLIP",
            NodeKind::Pyro => "Pyro",
            NodeKind::FlipSource => "FLIP Source",
            NodeKind::FlipSurface => "FLIP Surface",
            NodeKind::VolumeVisualize => "Volume Visualize",
            NodeKind::OceanSpectrum => "Ocean Spectrum",
            NodeKind::OceanSurface => "Ocean Surface",
            NodeKind::VdbFromPolygons => "VDB from Polygons",
            NodeKind::VdbCombine => "VDB Combine",
            NodeKind::VdbSmooth => "VDB Smooth",
            NodeKind::VdbResample => "VDB Resample",
            NodeKind::VdbActivate => "VDB Activate",
            NodeKind::ConvertVdb => "Convert VDB",
            NodeKind::Metaball => "Metaballs",
            NodeKind::Clean => "Clean",
            NodeKind::AttributeBlur => "Attribute Blur",
            NodeKind::GroupRename => "Group Rename",
            NodeKind::GroupDelete => "Group Delete",
            NodeKind::GroupCopy => "Group Copy",
            NodeKind::Enumerate => "Enumerate",
            NodeKind::Boolean => "Boolean",
            NodeKind::Merge => "Merge",
            NodeKind::CopyToPoints => "Copy to Points",
            NodeKind::Scatter => "Scatter",
            NodeKind::Switch => "Switch",
            NodeKind::Null => "Null",
            NodeKind::RenderRop => "Render ROP",
            NodeKind::Blast => "Blast",
            NodeKind::Sweep => "Sweep",
            NodeKind::Extrude => "Extrude",
            NodeKind::Remesh => "Remesh",
            NodeKind::PolyBevel => "PolyBevel",
            NodeKind::Dissolve => "Dissolve",
            NodeKind::UvUnwrap => "UV Unwrap",
            NodeKind::ForEach => "For-Each",
            NodeKind::BlockBegin => "Block Begin",
            NodeKind::BlockEnd => "Block End",
            NodeKind::TimeShift => "Time Shift",
            NodeKind::Cache => "Cache",
            NodeKind::Blend => "Blend",
            NodeKind::Subnet => "Subnet",
            NodeKind::SubnetInput => "Subnet Input",
            NodeKind::Curve => "Curve",
            NodeKind::Revolve => "Revolve",
            NodeKind::Loft => "Loft",
            NodeKind::Skin => "Skin",
            NodeKind::NurbsCurve => "NURBS Curve",
            NodeKind::NurbsSurface => "NURBS Surface",
            NodeKind::BezierCurve => "Bezier Curve",
            NodeKind::BezierPatch => "Bezier Patch",
            NodeKind::ConvertSurface => "Convert Surface",
            NodeKind::SurfaceRevolve => "Surface of Revolution",
            NodeKind::SkinSurface => "Skin Loft",
            NodeKind::Join => "Join",
            NodeKind::Ends => "Ends",
            NodeKind::Bbox => "Bbox",
            NodeKind::Bound => "Bound",
            NodeKind::Align => "Align",
            NodeKind::Facet => "Facet",
            NodeKind::EdgeCusp => "Edge Cusp",
            NodeKind::Refine => "Refine",
            NodeKind::Debride => "Debride",
            NodeKind::PolyFill => "PolyFill",
            NodeKind::PolyDraw => "PolyDraw",
            NodeKind::PolyWire => "PolyWire",
            NodeKind::Hole => "Hole",
            NodeKind::Wave => "Wave",
            NodeKind::Magnet => "Magnet",
            NodeKind::EdgeCollapse => "Edge Collapse",
            NodeKind::UvTransform => "UV Transform",
            NodeKind::UvFlatten => "UV Flatten",
            NodeKind::AttributeCreate => "Attribute Create",
            NodeKind::AttributeVisualise => "Attribute Visualise",
            NodeKind::AttributeRandomize => "Attribute Randomize",
            NodeKind::Connectivity => "Connectivity",
            NodeKind::Group => "Group",
            NodeKind::GroupTransfer => "Group Transfer",
            NodeKind::PolyFrame => "PolyFrame",
            NodeKind::AttributeInterpolate => "Attribute Interpolate",
            NodeKind::Sprite => "Sprite",
            NodeKind::PointGenerate => "Point Generate",
            NodeKind::Spiral => "Spiral",
            NodeKind::SuperQuad => "Super Quad",
            NodeKind::Starburst => "Starburst",
            NodeKind::DrawCurve => "Draw Curve",
            NodeKind::LSystem => "L-System",
            NodeKind::PolyPath => "PolyPath",
            NodeKind::PolyKnit => "PolyKnit",
            NodeKind::PolySpline => "PolySpline",
            NodeKind::TriBezier => "Tri Bezier",
            NodeKind::CircleFromEdges => "Circle from Edges",
            NodeKind::CircleSpline => "Circle Spline",
            NodeKind::CopyToCurves => "Copy to Curves",
            NodeKind::Instance => "Instance",
            NodeKind::Stitch => "Stitch",
            NodeKind::PolySplit => "PolySplit",
            NodeKind::PolyCut => "PolyCut",
            NodeKind::PolyDoctor => "PolyDoctor",
            NodeKind::Triangulate2D => "Triangulate 2D",
            NodeKind::TriDivide => "TriDivide",
            NodeKind::PolySoup => "PolySoup",
            NodeKind::PolyBridge => "Poly Bridge",
            NodeKind::PolyExpand2D => "Poly Expand 2D",
            NodeKind::PolyHinge => "PolyHinge",
            NodeKind::PolyPatch => "PolyPatch",
            NodeKind::PolyLoft => "PolyLoft",
            NodeKind::Unsubdivide => "Unsubdivide",
            NodeKind::EdgeDivide => "Edge Divide",
            NodeKind::PointWeld => "Point Weld",
            NodeKind::Chain => "Chain",
            NodeKind::ConnectAdjacentPieces => "Connect Adjacent Pieces",
            NodeKind::EdgeFracture => "Edge Fracture",
            NodeKind::SeparatePieces => "Separate Pieces",
            NodeKind::LinearReduce => "Linear Reduce",
            NodeKind::ExtractContours => "Extract Contours",
            NodeKind::ExtractCentroid => "Extract Centroid",
            NodeKind::EnumeratePairs => "Enumerate Pairs",
            NodeKind::AttributePromote => "Attribute Promote",
            NodeKind::AttributeSort => "Attribute Sort",
            NodeKind::AttributeFade => "Attribute Fade",
            NodeKind::AttributeMirror => "Attribute Mirror",
            NodeKind::AttributeCast => "Attribute Cast",
            NodeKind::AttributeComposite => "Attribute Composite",
            NodeKind::AttributeSwap => "Attribute Swap",
            NodeKind::AttributeCombine => "Attribute Combine",
            NodeKind::AttributeExpression => "Attribute Expression",
            NodeKind::AttributeFill => "Attribute Fill",
            NodeKind::AttributeRemap => "Attribute Remap",
            NodeKind::AttributeReorient => "Attribute Reorient",
            NodeKind::AttributeAdjustColor => "Attribute Adjust Color",
            NodeKind::DistanceAlongGeometry => "Distance along Geometry",
            NodeKind::DistanceFromGeometry => "Distance from Geometry",
            NodeKind::Proximity => "Proximity",
            NodeKind::TransformByAttribute => "Transform By Attribute",
            NodeKind::RestPosition => "Rest Position",
            NodeKind::BlastByAttribute => "Blast by Attribute",
            NodeKind::AttributeTransferByUV => "Attribute Transfer by UV",
            NodeKind::ExtractTransform => "Extract Transform",
            NodeKind::GroupFindPath => "Group Find Path",
            NodeKind::GroupRange => "Group Range",
            NodeKind::GroupExpression => "Group Expression",
            NodeKind::GroupInvert => "Group Invert",
            NodeKind::GroupPromote => "Group Promote",
            NodeKind::GroupFromAttributeBoundary => "Group from Attribute Boundary",
            NodeKind::GroupsFromName => "Groups from Name",
            NodeKind::Inflate => "Inflate",
            NodeKind::Deflate => "Deflate",
            NodeKind::Bulge => "Bulge",
            NodeKind::Shrinkwrap => "Shrinkwrap",
            NodeKind::Ray => "Ray",
            NodeKind::SoftPeak => "Soft Peak",
            NodeKind::SoftTransform => "Soft Transform",
            NodeKind::DeltaMush => "DeltaMush",
            NodeKind::EdgeRelax => "Edge Relax",
            NodeKind::EdgeStraighten => "Edge Straighten",
            NodeKind::Laplacian => "Laplacian",
            NodeKind::Comb => "Comb",
            NodeKind::WindingNumber => "Winding Number",
            NodeKind::Flatten => "Flatten",
            NodeKind::Fractal => "Fractal",
            NodeKind::Sculpt => "Sculpt",
            NodeKind::Trail => "Trail",
            NodeKind::SequenceBlend => "Sequence Blend",
            NodeKind::BlendShapes => "Blend Shapes",
            NodeKind::MatchSize => "Match Size",
            NodeKind::SwitchIf => "Switch-If",
            NodeKind::AttributeFromParameters => "Attribute from Parameters",
            NodeKind::SplineCap => "Spline Cap",
            NodeKind::EdgeEqualize => "Edge Equalize",
            NodeKind::Visibility => "Visibility",
            NodeKind::UvLayout => "UV Layout",
            NodeKind::UvTexture => "UV Texture",
            NodeKind::UvFuse => "UV Fuse",
            NodeKind::UvRelax => "UV Relax",
            NodeKind::UvPelt => "UV Pelt",
            NodeKind::UvAutoSeam => "UV Auto Seam",
            NodeKind::UvSmooth => "UV Smooth",
            NodeKind::UvStitch => "UV Stitch",
            NodeKind::UvTransfer => "UV Transfer",
            NodeKind::UvNoise => "UV Noise",
            NodeKind::UdimTiles => "UDIM Tiles",
            NodeKind::UvBake => "UV Bake",
            NodeKind::TextureBorder => "Texture Border",
            NodeKind::MaterialAssign => "Material Assign",
            NodeKind::CurveIntersect => "Curve Intersect",
            NodeKind::ObjectMerge => "Object Merge",
            NodeKind::UnpackPoints => "Unpack Points",
            NodeKind::EdgeTransport => "Edge Transport",
            NodeKind::Topology => "Topology",
            NodeKind::Repair => "Repair",
            NodeKind::CatmullClark => "Catmull-Clark",
            NodeKind::SplinePrimitive => "Spline Primitives",
            NodeKind::SplineNetwork => "Spline Network",
            NodeKind::SplinePatches => "Spline Patches",
            NodeKind::CurveEdit => "Curve Edit",
            NodeKind::Subdivision => "Subdivision",
            NodeKind::UvPack => "UV Pack",
            NodeKind::Heightfield => "Heightfield",
            NodeKind::Erode => "Erode",
            NodeKind::HeightfieldNoise => "Heightfield Noise",
            NodeKind::HeightfieldPattern => "Heightfield Pattern",
            NodeKind::HeightfieldBlur => "Heightfield Blur",
            NodeKind::HeightfieldAdjust => "Heightfield Adjust",
            NodeKind::HeightfieldMaskSlope => "Heightfield Mask by Slope",
            NodeKind::HeightfieldMaskHeight => "Heightfield Mask by Height",
            NodeKind::HeightfieldMaskCurvature => "Heightfield Mask by Curvature",
            NodeKind::HeightfieldHydraulicErosion => "Heightfield Hydraulic Erosion",
            NodeKind::HeightfieldThermalErosion => "Heightfield Thermal Erosion",
            NodeKind::HeightfieldSlump => "Heightfield Slump",
            NodeKind::HeightfieldToMesh => "Heightfield to Mesh",
            NodeKind::ScatterOnHeightfield => "Scatter on Heightfield",
            NodeKind::FluidSource => "Fluid Source",
            NodeKind::FluidSolve => "Fluid Solve",
            NodeKind::FluidToPoints => "Fluid to Points",
            NodeKind::FluidSurface => "Fluid Surface",
            NodeKind::ClothGrid => "Cloth Grid",
            NodeKind::ClothPin => "Cloth Pin",
            NodeKind::ClothSolve => "Cloth Solve",
            NodeKind::Wind => "Wind",
            NodeKind::Fracture => "Fracture",
            NodeKind::FracturePoints => "Fracture Points",
            NodeKind::FractureConfigure => "Fracture Configure",
            NodeKind::RbdSolve => "RBD Solve",
            NodeKind::CollisionGround => "Collision Ground",
            NodeKind::Glue => "Glue",
            NodeKind::ConstraintNetwork => "Constraint Network",
            NodeKind::Ocean => "Ocean",
            NodeKind::Hair => "Hair Guides",
            NodeKind::HairGrow => "Hair Grow",
            NodeKind::HairComb => "Hair Comb",
            NodeKind::HairBrush => "Hair Brush",
            NodeKind::HairClump => "Hair Clump",
            NodeKind::HairFrizz => "Hair Frizz",
            NodeKind::HairWidth => "Hair Width",
            NodeKind::HairInterp => "Hair Interpolation",
            NodeKind::HairCache => "Hair Cache",
            NodeKind::HairNoise => "Hair Noise",
            NodeKind::HairSkin => "Hair Skin",
            NodeKind::Wire => "Wire",
            NodeKind::BezierSurface => "Bezier Surface",
            NodeKind::AttributeConvert => "Attribute Convert",
            NodeKind::Volume => "Volume",
            NodeKind::Convert => "Convert Curves",
            NodeKind::IsoSurface => "Volume IsoSurface",
            NodeKind::Pack => "Pack Geometry",
            NodeKind::Unpack => "Unpack Geometry",
            NodeKind::PackedTransform => "Packed Transform",
            NodeKind::Mpm => "MPM",
            NodeKind::Fem => "FEM",
            NodeKind::Crowd => "Crowd",
            NodeKind::Rig => "Rig",
            NodeKind::Skeleton => "Skeleton",
            NodeKind::Capture => "Capture",
            NodeKind::RigPose => "Rig Pose",
            NodeKind::PointDeform => "Point Deform",
            NodeKind::ApexRig => "APEX Rig",
            NodeKind::PointCloud => "Point Cloud",
            NodeKind::PointCloudSurface => "Point Cloud Scatter",
            NodeKind::PointCloudFilter => "Point Cloud Filter",
            NodeKind::PointCloudMerge => "Point Cloud Merge",
            NodeKind::PointCloudToPoints => "Point Cloud to Points",
            NodeKind::AttributeFromPointCloud => "Attribute from Point Cloud",
            NodeKind::GeoData => "Geometry Data",
            NodeKind::CurveSurfaceQuery => "Curve/Surface Query",
            NodeKind::AttributeFrameOffset => "Attribute Frame Offset",
            NodeKind::ObjGeo => "Geo",
            NodeKind::ObjXform => "Xform",
            NodeKind::ObjMerge => "Merge Object",
            NodeKind::ObjInstance => "Instance Object",
            NodeKind::ObjNull => "Null Object",
            NodeKind::ObjCam => "Cam",
            NodeKind::ObjLight => "Light Object",
            NodeKind::Addon => "Add-on",
            NodeKind::Extra(id) => sop_presets::EXTRA
                .get(id as usize)
                .map_or("Unknown", |spec| spec.label),
        }
    }

    /// Cameras and lights are scene objects: they contribute viewport state
    /// and guides, not a replacement for the displayed geometry.
    pub fn is_scene_object(self) -> bool {
        matches!(
            self,
            NodeKind::Camera | NodeKind::Light | NodeKind::ObjCam | NodeKind::ObjLight
        )
    }

    /// True for nodes that output a heightfield grid.
    pub fn is_heightfield(self) -> bool {
        matches!(
            self,
            NodeKind::Heightfield
                | NodeKind::HeightfieldNoise
                | NodeKind::HeightfieldPattern
                | NodeKind::HeightfieldBlur
                | NodeKind::HeightfieldAdjust
                | NodeKind::HeightfieldMaskSlope
                | NodeKind::HeightfieldMaskHeight
                | NodeKind::HeightfieldMaskCurvature
                | NodeKind::HeightfieldHydraulicErosion
                | NodeKind::HeightfieldThermalErosion
                | NodeKind::HeightfieldSlump
                | NodeKind::HeightfieldToMesh
        )
    }

    /// The stable type name stored in HOM snapshots and accepted by
    /// `createNode(type)`. Labels are unique among the tab-menu kinds.
    pub fn type_name(self) -> &'static str {
        self.label()
    }

    /// Resolve a HOM node type name. Accepts the tab-menu label, its lower-
    /// case/underscored form, and common Houdini type aliases.
    pub fn from_type_name(name: &str) -> Option<NodeKind> {
        let trimmed = name.trim();
        let wanted = normalize_type_name(name);
        if wanted.is_empty() {
            return None;
        }
        // Tab-menu labels win over Houdini aliases when both share a spelling
        // (for example Xform is the object node, while Transform is the SOP).
        if let Some(kind) = Self::all()
            .iter()
            .copied()
            .find(|kind| kind.label() == trimmed)
        {
            return Some(kind);
        }
        if let Some(kind) = Self::all()
            .iter()
            .copied()
            .find(|kind| normalize_type_name(kind.label()) == wanted)
        {
            return Some(kind);
        }
        let alias = match wanted.as_str() {
            "geo" | "geometry" | "object_geo" | "objgeo" => Some(NodeKind::ObjGeo),
            "object_xform" | "obj_xform" | "objxform" => Some(NodeKind::ObjXform),
            "object_merge" | "obj_merge" | "objmerge" => Some(NodeKind::ObjMerge),
            "object_instance" | "obj_instance" | "objinstance" => Some(NodeKind::ObjInstance),
            "null_object" | "obj_null" | "objnull" => Some(NodeKind::ObjNull),
            "obj_cam" | "objcam" => Some(NodeKind::ObjCam),
            "obj_light" | "objlight" => Some(NodeKind::ObjLight),
            "transform_sop" => Some(NodeKind::Transform),
            "wrangle" | "attribwrangle" | "attribute_wrangle" => Some(NodeKind::AttributeWrangle),
            "attribcreate" | "attribute_create" => Some(NodeKind::AttributeCreate),
            "attribdelete" | "attribute_delete" => Some(NodeKind::AttributeDelete),
            "attribtransfer" | "attribute_transfer" => Some(NodeKind::AttributeTransfer),
            "attributeframeoffset"
            | "attribute_frame_offset"
            | "attribframeoffset"
            | "attribute_frameoffset" => Some(NodeKind::AttributeFrameOffset),
            "attribcopy" | "attribute_copy" => Some(NodeKind::AttributeCopy),
            "attribnoise" | "attribute_noise" => Some(NodeKind::AttributeNoise),
            "attribrename" | "attribute_rename" => Some(NodeKind::AttributeRename),
            "attribswap" | "attribute_swap" => Some(NodeKind::AttributeSwap),
            "attribcombine" | "attribute_combine" => Some(NodeKind::AttributeCombine),
            "attribremap" | "attribute_remap" => Some(NodeKind::AttributeRemap),
            "attribadjust" | "attribute_adjust" => Some(NodeKind::AttributeAdjust),
            "attribvisualize"
            | "attribvisualise"
            | "attribute_visualize"
            | "attribute_visualise" => Some(NodeKind::AttributeVisualise),
            "uv_smooth" | "uvsmooth" => Some(NodeKind::UvSmooth),
            "uv_stitch" | "uvstitch" => Some(NodeKind::UvStitch),
            "uv_transfer" | "uvtransfer" => Some(NodeKind::UvTransfer),
            "uvnoise" | "uv_noise" => Some(NodeKind::UvNoise),
            "udimtiles" | "udim_tiles" | "udim" => Some(NodeKind::UdimTiles),
            "uvbake" | "uv_bake" | "bake" => Some(NodeKind::UvBake),
            "textureborder" | "texture_border" => Some(NodeKind::TextureBorder),
            "materialassign" | "material_assign" | "assignmaterial" | "material" => {
                Some(NodeKind::MaterialAssign)
            }
            "attribblur" | "attribute_blur" => Some(NodeKind::AttributeBlur),
            "geodata" | "geometry_data" | "geomodel" | "geometry_model" => Some(NodeKind::GeoData),
            "curvesurfacequery"
            | "curve_surface_query"
            | "curvequery"
            | "curve_query"
            | "surfacequery"
            | "surface_query" => Some(NodeKind::CurveSurfaceQuery),
            "groupexpression" | "group_expression" => Some(NodeKind::GroupExpression),
            "grouprange" | "group_range" => Some(NodeKind::GroupRange),
            "groupcreate" | "group_create" => Some(NodeKind::GroupCreate),
            "groupshrink" | "group_shrink" => Some(NodeKind::GroupShrink),
            "copy" | "copy_to_points" | "copytopoints" => Some(NodeKind::CopyToPoints),
            "transform_by_attribute" => Some(NodeKind::TransformByAttribute),
            "transformbyattribute" => Some(NodeKind::TransformByAttribute),
            "python_sop" | "pythonsop" => Some(NodeKind::PythonSop),
            "furcvex" | "fur_cvex_sop" => Some(NodeKind::CvexFur),
            "hairgrow" | "hair_grow" => Some(NodeKind::HairGrow),
            "haircomb" | "hair_comb" => Some(NodeKind::HairComb),
            "hairbrush" | "hair_brush" => Some(NodeKind::HairBrush),
            "hairclump" | "hair_clump" => Some(NodeKind::HairClump),
            "hairfrizz" | "hair_frizz" => Some(NodeKind::HairFrizz),
            "hairwidth" | "hair_width" => Some(NodeKind::HairWidth),
            "hairinterpolation" | "hair_interpolation" | "hairinterp" | "hair_interp" => {
                Some(NodeKind::HairInterp)
            }
            "haircache" | "hair_cache" | "groom_cache" | "groomcache" => Some(NodeKind::HairCache),
            "hairnoise" | "hair_noise" => Some(NodeKind::HairNoise),
            "hairskin" | "hair_skin" | "groom_skin" => Some(NodeKind::HairSkin),
            "filecache" | "file_cache" => Some(NodeKind::FileCache),
            "dopnetwork" | "dop_network" => Some(NodeKind::DopNetwork),
            "popnetwork" | "pop_network" => Some(NodeKind::PopNetwork),
            "femnetwork" | "fem_network" => Some(NodeKind::FemNetwork),
            "vopnetwork" | "vop_network" => Some(NodeKind::VopNetwork),
            "chopnetwork" | "chop_network" => Some(NodeKind::ChopNetwork),
            "lopnetwork" | "lop_network" => Some(NodeKind::LopNetwork),
            "copnetwork" | "cop_network" => Some(NodeKind::CopNetwork),
            "matnetwork" | "mat_network" | "material_network" => Some(NodeKind::MatNetwork),
            "topnetwork" | "top_network" => Some(NodeKind::TopNetwork),
            "renderrop" | "render_rop" | "renderop" | "render rop" => Some(NodeKind::RenderRop),
            "foreach" | "for_each" => Some(NodeKind::ForEach),
            "block_begin" | "blockbegin" | "blockbegin_foreach" => Some(NodeKind::BlockBegin),
            "block_end" | "blockend" | "blockend_foreach" => Some(NodeKind::BlockEnd),
            "timeshift" | "time_shift" => Some(NodeKind::TimeShift),
            "cache_sop" | "cache_data" => Some(NodeKind::Cache),
            "blend_sop" | "blend_inputs" => Some(NodeKind::Blend),
            "subnet_input" | "subnetinput" => Some(NodeKind::SubnetInput),
            "objectnull" | "nullobject" => Some(NodeKind::ObjNull),
            "pointcloud" | "point_cloud" => Some(NodeKind::PointCloud),
            "pointcloudscatter"
            | "point_cloud_scatter"
            | "scatterpoints"
            | "pointcloudfromsurface" => Some(NodeKind::PointCloudSurface),
            "pointcloudfilter" | "point_cloud_filter" => Some(NodeKind::PointCloudFilter),
            "pointcloudmerge" | "point_cloud_merge" => Some(NodeKind::PointCloudMerge),
            "pointcloudtopoints" | "point_cloud_to_points" | "pointcloudpoints" => {
                Some(NodeKind::PointCloudToPoints)
            }
            "attribfrompointcloud"
            | "attribute_from_point_cloud"
            | "attribfrompoints"
            | "pointcloudattribute" => Some(NodeKind::AttributeFromPointCloud),
            "addon" | "add_on" | "add-on" => Some(NodeKind::Addon),
            _ => None,
        };
        if let Some(kind) = alias {
            return Some(kind);
        }
        Self::all().iter().copied().find(|kind| {
            let label = kind.label();
            normalize_type_name(label) == wanted || label.eq_ignore_ascii_case(name.trim())
        })
    }

    pub fn category(self) -> Category {
        match self {
            NodeKind::Addon => Category::Modifier,
            NodeKind::Extra(id) => sop_presets::EXTRA
                .get(id as usize)
                .map_or(Category::Modifier, |spec| spec.category),
            NodeKind::PointCloud | NodeKind::PointCloudSurface => Category::Generator,
            NodeKind::PointCloudMerge => Category::Combiner,
            NodeKind::PointCloudFilter
            | NodeKind::PointCloudToPoints
            | NodeKind::AttributeFromPointCloud
            | NodeKind::GeoData => Category::Modifier,
            NodeKind::File
            | NodeKind::Box
            | NodeKind::Sphere
            | NodeKind::Grid
            | NodeKind::Torus
            | NodeKind::Tube
            | NodeKind::Cone
            | NodeKind::Circle
            | NodeKind::Line
            | NodeKind::Path
            | NodeKind::Font
            | NodeKind::Platonic
            | NodeKind::Capsule
            | NodeKind::Add
            | NodeKind::ParticleSim
            | NodeKind::Vellum
            | NodeKind::Rbd
            | NodeKind::Flip
            | NodeKind::Pyro
            | NodeKind::OceanSpectrum
            | NodeKind::VdbFromPolygons
            | NodeKind::Metaball
            | NodeKind::Ripple => Category::Generator,
            NodeKind::Camera | NodeKind::Light => Category::Generator,
            NodeKind::Transform
            | NodeKind::Mountain
            | NodeKind::Noise
            | NodeKind::Twist
            | NodeKind::Bend
            | NodeKind::Taper
            | NodeKind::Color
            | NodeKind::Normal
            | NodeKind::Subdivide
            | NodeKind::Triangulate
            | NodeKind::Smooth
            | NodeKind::Mirror
            | NodeKind::Attribute
            | NodeKind::AttributeAdjust
            | NodeKind::GroupCreate
            | NodeKind::Resample
            | NodeKind::Carve
            | NodeKind::Reverse
            | NodeKind::Delete
            | NodeKind::Fuse
            | NodeKind::Peak
            | NodeKind::CopyAndTransform
            | NodeKind::UvProject
            | NodeKind::AttributeDelete
            | NodeKind::AttributeRename
            | NodeKind::AttributeNoise
            | NodeKind::AttributeWrangle
            | NodeKind::Cvex
            | NodeKind::CvexFur
            | NodeKind::PythonSop
            | NodeKind::AttributeCopy
            | NodeKind::Measure
            | NodeKind::Sort
            | NodeKind::GroupCombine
            | NodeKind::GroupExpand
            | NodeKind::GroupShrink
            | NodeKind::Divide
            | NodeKind::PolyReduce
            | NodeKind::PolyCap
            | NodeKind::PolyExtrude
            | NodeKind::Clean
            | NodeKind::AttributeBlur
            | NodeKind::GroupRename
            | NodeKind::GroupDelete
            | NodeKind::GroupCopy
            | NodeKind::Enumerate
            | NodeKind::FlipSurface
            | NodeKind::VolumeVisualize
            | NodeKind::OceanSurface
            | NodeKind::VdbCombine
            | NodeKind::VdbSmooth
            | NodeKind::VdbResample
            | NodeKind::VdbActivate
            | NodeKind::ConvertVdb => Category::Modifier,
            NodeKind::Clip | NodeKind::AttributeTransfer => Category::Modifier,
            NodeKind::Merge
            | NodeKind::CopyToPoints
            | NodeKind::Scatter
            | NodeKind::Switch
            | NodeKind::Null
            | NodeKind::RenderRop
            | NodeKind::Blast
            | NodeKind::Sweep
            | NodeKind::Extrude
            | NodeKind::Remesh
            | NodeKind::PolyBevel
            | NodeKind::Dissolve
            | NodeKind::UvUnwrap
            | NodeKind::ForEach
            | NodeKind::BlockBegin
            | NodeKind::BlockEnd
            | NodeKind::TimeShift
            | NodeKind::Cache
            | NodeKind::Blend
            | NodeKind::Subnet
            | NodeKind::Boolean => Category::Combiner,
            NodeKind::CurveSurfaceQuery => Category::Combiner,
            NodeKind::SubnetInput
            | NodeKind::Heightfield
            | NodeKind::HeightfieldNoise
            | NodeKind::HeightfieldPattern
            | NodeKind::Ocean
            | NodeKind::BezierSurface
            | NodeKind::Mpm
            | NodeKind::Crowd
            | NodeKind::FluidSource
            | NodeKind::ClothGrid
            | NodeKind::Wind
            | NodeKind::FlipSource
            | NodeKind::CollisionGround
            | NodeKind::Skeleton
            | NodeKind::HairGrow => Category::Generator,
            NodeKind::Curve => Category::Generator,
            NodeKind::Topology
            | NodeKind::Repair
            | NodeKind::CatmullClark
            | NodeKind::UvPack
            | NodeKind::TextureBorder
            | NodeKind::MaterialAssign
            | NodeKind::Erode
            | NodeKind::HeightfieldBlur
            | NodeKind::HeightfieldAdjust
            | NodeKind::HeightfieldMaskSlope
            | NodeKind::HeightfieldMaskHeight
            | NodeKind::HeightfieldMaskCurvature
            | NodeKind::HeightfieldHydraulicErosion
            | NodeKind::HeightfieldThermalErosion
            | NodeKind::HeightfieldSlump
            | NodeKind::HeightfieldToMesh
            | NodeKind::ScatterOnHeightfield
            | NodeKind::Hair
            | NodeKind::Wire
            | NodeKind::AttributeConvert
            | NodeKind::Volume
            | NodeKind::Convert
            | NodeKind::IsoSurface
            | NodeKind::Pack
            | NodeKind::Unpack
            | NodeKind::PackedTransform
            | NodeKind::Fem
            | NodeKind::Rig
            | NodeKind::Capture
            | NodeKind::RigPose
            | NodeKind::PointDeform
            | NodeKind::ApexRig
            | NodeKind::Fracture
            | NodeKind::FracturePoints
            | NodeKind::FractureConfigure
            | NodeKind::RbdSolve
            | NodeKind::Glue
            | NodeKind::ConstraintNetwork => Category::Modifier,
            NodeKind::Loft | NodeKind::Skin | NodeKind::Join | NodeKind::SkinSurface => {
                Category::Combiner
            }
            NodeKind::NurbsCurve
            | NodeKind::NurbsSurface
            | NodeKind::BezierCurve
            | NodeKind::BezierPatch
            | NodeKind::SurfaceRevolve => Category::Generator,
            NodeKind::ConvertSurface => Category::Modifier,
            NodeKind::GroupTransfer | NodeKind::AttributeInterpolate => Category::Combiner,
            NodeKind::Revolve
            | NodeKind::Ends
            | NodeKind::Bbox
            | NodeKind::Bound
            | NodeKind::Align
            | NodeKind::Facet
            | NodeKind::EdgeCusp
            | NodeKind::Refine
            | NodeKind::Debride
            | NodeKind::PolyFill
            | NodeKind::PolyDraw
            | NodeKind::PolyWire
            | NodeKind::Hole
            | NodeKind::Wave
            | NodeKind::Magnet
            | NodeKind::EdgeCollapse
            | NodeKind::UvTransform
            | NodeKind::UvFlatten
            | NodeKind::AttributeCreate
            | NodeKind::AttributeRandomize
            | NodeKind::Connectivity
            | NodeKind::Group
            | NodeKind::PolyFrame => Category::Modifier,
            NodeKind::Sprite
            | NodeKind::PointGenerate
            | NodeKind::Spiral
            | NodeKind::SuperQuad
            | NodeKind::Starburst
            | NodeKind::DrawCurve
            | NodeKind::LSystem
            | NodeKind::TriBezier
            | NodeKind::CircleSpline => Category::Generator,
            NodeKind::CopyToCurves
            | NodeKind::Instance
            | NodeKind::PolyBridge
            | NodeKind::PolyLoft
            | NodeKind::ConnectAdjacentPieces
            | NodeKind::AttributeCombine
            | NodeKind::DistanceFromGeometry
            | NodeKind::Proximity
            | NodeKind::AttributeTransferByUV
            | NodeKind::UvTransfer
            | NodeKind::Shrinkwrap
            | NodeKind::Ray
            | NodeKind::SequenceBlend
            | NodeKind::BlendShapes
            | NodeKind::MatchSize
            | NodeKind::SwitchIf
            | NodeKind::ObjectMerge => Category::Combiner,
            _ => Category::Modifier,
        }
    }
}

// ---- parameters ---------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Float(f32),
    Int(i32),
    Bool(bool),
    Vec3(Vec3),
    Color(Vec3),
    Enum(usize),
    Text(String),
    /// An editable scalar ramp: stops of (position, value) from 0 to 1.
    Ramp(Vec<(f32, f32)>),
}

impl Value {
    fn float(&self) -> f32 {
        match self {
            Value::Float(value) => *value,
            Value::Int(value) => *value as f32,
            _ => 0.0,
        }
    }

    fn int(&self) -> i32 {
        match self {
            Value::Int(value) => *value,
            Value::Float(value) => value.round() as i32,
            Value::Enum(value) => *value as i32,
            _ => 0,
        }
    }

    fn boolean(&self) -> bool {
        match self {
            Value::Bool(value) => *value,
            _ => false,
        }
    }

    fn vector(&self) -> Vec3 {
        match self {
            Value::Vec3(value) | Value::Color(value) => *value,
            _ => Vec3::ZERO,
        }
    }

    fn enumeration(&self) -> usize {
        match self {
            Value::Enum(value) => *value,
            _ => 0,
        }
    }
}

/// Every parameter value on a node, in schema order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Values(pub Vec<Value>);

impl Values {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn f(&self, index: usize) -> f32 {
        self.0.get(index).map_or(0.0, Value::float)
    }

    pub fn iv(&self, index: usize) -> i32 {
        self.0.get(index).map_or(0, Value::int)
    }

    pub fn bv(&self, index: usize) -> bool {
        self.0.get(index).is_some_and(Value::boolean)
    }

    pub fn v(&self, index: usize) -> Vec3 {
        self.0.get(index).map_or(Vec3::ZERO, Value::vector)
    }

    pub fn ev(&self, index: usize) -> usize {
        self.0.get(index).map_or(0, Value::enumeration)
    }

    pub fn string(&self, index: usize) -> &str {
        match self.0.get(index) {
            Some(Value::Text(value)) => value.as_str(),
            _ => "",
        }
    }

    /// Ramp stops of parameter `index`, or an empty slice when it is not a
    /// ramp.
    pub fn ramp(&self, index: usize) -> &[(f32, f32)] {
        match self.0.get(index) {
            Some(Value::Ramp(stops)) => stops.as_slice(),
            _ => &[],
        }
    }
}

/// A parameter's metadata and default value.
pub struct Param {
    pub label: &'static str,
    pub default: Value,
    pub min: f32,
    pub max: f32,
    pub step: f32,
    pub options: &'static [&'static str],
    pub components: usize,
}

const AXES: [&str; 3] = ["X", "Y", "Z"];
const UV_PROJECTION_MODES: [&str; 5] = ["Planar", "Cylindrical", "Spherical", "Camera", "Box"];
const UV_UNWRAP_METHODS: [&str; 4] = [
    "LSCM (angle fallback)",
    "LSCM",
    "Angle based",
    "Geodesic sphere",
];
const UV_NOISE_TYPES: [&str; 2] = ["Perlin", "Worley"];
const UV_BAKE_MATERIALS: [&str; 2] = ["Scene material", "Constant colour"];
const UV_BAKE_RESOLUTIONS: [&str; 5] = ["256", "512", "1024", "2048", "4096"];
const UV_BAKE_MAPS: [&str; 4] = ["Base Colour", "Normal", "Ambient Occlusion", "Curvature"];
const UV_TRANSFER_MODES: [&str; 5] = [
    "Nearest Point",
    "Nearest Surface",
    "By Distance",
    "By UV",
    "By Parameter",
];
const GEO_DATA_OPERATIONS: [&str; 4] = [
    "Add Attribute",
    "Add to Group",
    "Remove from Group",
    "Promote Group",
];
const GEO_DATA_CLASSES: [&str; 4] = ["Point", "Vertex", "Primitive", "Detail"];
const GEO_DATA_PROMOTE: [&str; 3] = ["Point", "Vertex", "Primitive"];
const ATTRIBUTE_TYPES: [&str; 8] = [
    "Float",
    "Vector",
    "Integer",
    "String",
    "Dictionary",
    "Array",
    "Vector Array",
    "String Array",
];
const ATTRIBUTE_CLASSES: [&str; 4] = ["Point", "Primitive", "Detail", "Vertex"];
const ATTRIBUTE_ADJUST_MODES: [&str; 4] = ["Set", "Add", "Multiply", "Subtract"];
const ATTRIBUTE_PROMOTE_METHODS: [&str; 5] = ["Average", "Min", "Max", "Sum", "First"];
const ATTRIBUTE_PALETTES: [&str; 4] = ["Heat", "Viridis", "Grayscale", "Hue"];
const POLY_SPLIT_MODES: [&str; 2] = ["Point Cuts", "Edge Cuts"];
const POLY_CAP_MODES: [&str; 2] = ["N-gon", "Triangles"];
const COLOR_MODES: [&str; 2] = ["Gradient", "Constant"];
const NORMAL_MODES: [&str; 2] = ["Recalculate", "Reverse"];
const ATTRIBUTE_MODES: [&str; 2] = ["Constant", "Random"];
const PLATONIC_SHAPES: [&str; 5] = [
    "Tetrahedron",
    "Cube",
    "Octahedron",
    "Dodecahedron",
    "Icosahedron",
];
const LIGHT_TYPES: [&str; 6] = ["Point", "Spot", "Distant", "Area", "Ambient", "Environment"];
const GROUP_MODES: [&str; 3] = ["Union", "Intersection", "Subtract"];
const BOOLEAN_MODES: [&str; 3] = ["Union", "Subtract", "Intersect"];
const FOREACH_MODES: [&str; 5] = [
    "Points",
    "Primitives",
    "Connected Pieces",
    "Iterations",
    "Feedback",
];
const BLOCK_TYPES: [&str; 3] = ["For-Each", "Feedback", "Compile Block"];
const BLOCK_ITERATE: [&str; 4] = ["Points", "Primitives", "Connected Pieces", "Iterations"];
const BLOCK_GATHER: [&str; 3] = ["Merge Results", "Feedback Loop", "Keep Last"];
const GROUP_EXPRESSION_CLASSES: [&str; 4] = ["Point", "Primitive", "Vertex", "Edge"];
const TIME_SHIFT_MODES: [&str; 2] = ["Offset", "Set Frame"];
const CACHE_STORAGE: [&str; 2] = ["Memory", "Disk"];
const CACHE_MODES: [&str; 3] = ["Read and Write", "Write Only", "Read Only"];
const OBJECT_MERGE_TRANSFORM: [&str; 2] = ["As Is", "Offset"];

pub(crate) fn float(label: &'static str, value: f32, min: f32, max: f32) -> Param {
    Param {
        label,
        default: Value::Float(value),
        min,
        max,
        step: ((max - min) / 200.0).max(0.0001),
        options: &[],
        components: 1,
    }
}

pub(crate) fn int(label: &'static str, value: i32, min: i32, max: i32) -> Param {
    Param {
        label,
        default: Value::Int(value),
        min: min as f32,
        max: max as f32,
        step: 0.2,
        options: &[],
        components: 1,
    }
}

fn boolean(label: &'static str, value: bool) -> Param {
    Param {
        label,
        default: Value::Bool(value),
        min: 0.0,
        max: 1.0,
        step: 1.0,
        options: &[],
        components: 1,
    }
}

fn vector(label: &'static str, value: Vec3) -> Param {
    Param {
        label,
        default: Value::Vec3(value),
        min: -10.0,
        max: 10.0,
        step: 0.01,
        options: &[],
        components: 3,
    }
}

fn vec2(label: &'static str, value: Vec2) -> Param {
    Param {
        label,
        default: Value::Vec3(Vec3::new(value.x, 0.0, value.y)),
        min: 0.01,
        max: 100.0,
        step: 0.05,
        options: &[],
        components: 2,
    }
}

fn color(label: &'static str, value: Vec3) -> Param {
    Param {
        label,
        default: Value::Color(value),
        min: 0.0,
        max: 1.0,
        step: 0.01,
        options: &[],
        components: 3,
    }
}

pub(crate) fn text(label: &'static str, value: &str) -> Param {
    Param {
        label,
        default: Value::Text(value.to_string()),
        min: 0.0,
        max: 0.0,
        step: 0.0,
        options: &[],
        components: 1,
    }
}

/// A scalar ramp parameter with default stops.
pub(crate) fn ramp_param(label: &'static str) -> Param {
    Param {
        label,
        default: Value::Ramp(vec![(0.0, 0.0), (1.0, 1.0)]),
        min: 0.0,
        max: 1.0,
        step: 0.01,
        options: &[],
        components: 1,
    }
}

pub(crate) fn choice(label: &'static str, index: usize, options: &'static [&'static str]) -> Param {
    Param {
        label,
        default: Value::Enum(index.min(options.len().saturating_sub(1))),
        min: 0.0,
        max: options.len().saturating_sub(1) as f32,
        step: 1.0,
        options,
        components: 1,
    }
}

/// The static definition of one node type.
pub struct NodeDef {
    pub kind: NodeKind,
    pub label: &'static str,
    pub category: Category,
    pub params: Vec<Param>,
    pub eval: fn(&[Option<&Geometry>], &Values) -> Geometry,
}

static DEFS: OnceLock<Vec<NodeDef>> = OnceLock::new();

/// Look up a node type's definition.
pub fn def(kind: NodeKind) -> &'static NodeDef {
    if kind == NodeKind::Addon {
        return addon_def();
    }
    if let NodeKind::Extra(id) = kind {
        let id = (id as usize).min(extra_defs().len().saturating_sub(1));
        return &extra_defs()[id];
    }
    DEFS.get_or_init(build_defs)
        .iter()
        .find(|def| def.kind == kind)
        .expect("every node kind has a definition")
}

/// The static description of an add-on node: no built-in parameters, because
/// its parameters come from the operator snapshot on the node.
fn addon_def() -> &'static NodeDef {
    static ADDON: OnceLock<NodeDef> = OnceLock::new();
    ADDON.get_or_init(|| NodeDef {
        kind: NodeKind::Addon,
        label: "Add-on",
        category: Category::Modifier,
        params: Vec::new(),
        eval: eval_addon,
    })
}

/// An add-on node passes its first input through: the asset's Contents
/// network is not a Stream graph, so Stream does not cook it.
fn eval_addon(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    inputs
        .first()
        .copied()
        .flatten()
        .cloned()
        .unwrap_or_default()
}

fn extra_defs() -> &'static Vec<NodeDef> {
    static EXTRA_DEFS: OnceLock<Vec<NodeDef>> = OnceLock::new();
    EXTRA_DEFS.get_or_init(|| {
        sop_presets::EXTRA
            .iter()
            .enumerate()
            .map(|(id, spec)| NodeDef {
                kind: NodeKind::Extra(id as u16),
                label: spec.label,
                category: spec.category,
                params: sop_presets::params(spec),
                eval: eval_extra_unused,
            })
            .collect()
    })
}

fn eval_extra_unused(_inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    Geometry::new()
}

/// Simulation nodes follow the timeline through parameter 0, unless their
/// Manual Time switch is on or parameter 0 is keyed.
pub fn follows_frame(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::ParticleSim
            | NodeKind::Vellum
            | NodeKind::Rbd
            | NodeKind::Flip
            | NodeKind::Pyro
            | NodeKind::OceanSurface
            | NodeKind::Wire
            | NodeKind::Mpm
            | NodeKind::Fem
            | NodeKind::Crowd
            | NodeKind::FluidSolve
            | NodeKind::ClothSolve
            | NodeKind::RbdSolve
            | NodeKind::RigPose
            | NodeKind::ApexRig
    )
}

/// True when a frame-following node holds its simulation at one time.
///
/// Most simulation nodes keep Manual Time at parameter 7. FLIP and Pyro have
/// their solver parameters in slots 0 to 18, so their Manual Time switch is
/// parameter 19, the last one.
pub fn manual_time(kind: NodeKind, params: &Values) -> bool {
    match kind {
        NodeKind::Flip | NodeKind::Pyro => params.bv(19),
        NodeKind::OceanSurface => params.bv(crate::ocean::SU_MANUAL_TIME),
        NodeKind::RigPose => params.bv(crate::rigging::R_MANUAL),
        NodeKind::ApexRig => params.bv(crate::rigging::A_MANUAL),
        NodeKind::Mpm => params.bv(crate::softbody::M_MANUAL),
        NodeKind::Fem => params.bv(crate::softbody::F_MANUAL),
        _ => params.bv(7),
    }
}

/// The default parameter values for a node type.
/// Parse a CLI or MCP parameter string according to the parameter default.
pub fn parse_param_value(default: &Value, value: &str) -> Value {
    match default {
        Value::Bool(_) => Value::Bool(matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "on" | "yes"
        )),
        Value::Int(_) => Value::Int(value.trim().parse().unwrap_or(0)),
        Value::Float(_) => Value::Float(value.trim().parse().unwrap_or(0.0)),
        Value::Vec3(_) | Value::Color(_) => {
            let numbers: Vec<f32> = value
                .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
                .filter(|part| !part.is_empty())
                .filter_map(|part| part.parse().ok())
                .collect();
            let vector = match numbers.len() {
                0 => Vec3::ZERO,
                1 => Vec3::splat(numbers[0]),
                _ => Vec3::new(
                    numbers[0],
                    numbers.get(1).copied().unwrap_or(numbers[0]),
                    numbers.get(2).copied().unwrap_or(numbers[0]),
                ),
            };
            if matches!(default, Value::Color(_)) {
                Value::Color(vector)
            } else {
                Value::Vec3(vector)
            }
        }
        Value::Enum(_) => Value::Enum(value.trim().parse::<usize>().unwrap_or(0)),
        Value::Text(_) => Value::Text(value.to_string()),
        Value::Ramp(fallback) => {
            // Stops are written as `position:value` pairs separated by spaces.
            let stops: Vec<(f32, f32)> = value
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|part| !part.is_empty())
                .filter_map(|pair| {
                    let (position, amount) = pair.split_once(':')?;
                    Some((position.parse().ok()?, amount.parse().ok()?))
                })
                .collect();
            if stops.len() >= 2 {
                Value::Ramp(stops)
            } else {
                Value::Ramp(fallback.clone())
            }
        }
    }
}

/// Parse a text value for a specific parameter. Choice parameters accept
/// either the numeric index or the option label (for example `Watts` or
/// `Disk`); other types follow `parse_param_value`.
pub fn parse_param(def: &NodeDef, index: usize, value: &str) -> Value {
    let Some(param) = def.params.get(index) else {
        return Value::Float(0.0);
    };
    if matches!(param.default, Value::Enum(_)) {
        let trimmed = value.trim();
        if let Ok(number) = trimmed.parse::<usize>() {
            return Value::Enum(number.min(param.options.len().saturating_sub(1)));
        }
        if let Some(choice) = param
            .options
            .iter()
            .position(|option| option.eq_ignore_ascii_case(trimmed))
        {
            return Value::Enum(choice);
        }
    }
    parse_param_value(&param.default, value)
}

pub fn defaults(kind: NodeKind) -> Values {
    Values(def(kind).params.iter().map(|p| p.default.clone()).collect())
}

/// Validate a File SOP path once per file modification. Returns a readable
/// diagnostic when the file is missing, unreadable, or contains no faces.
/// The inspector and the node card use this to make asset failures visible.
fn file_cache() -> &'static Mutex<HashMap<String, (SystemTime, Option<String>)>> {
    static CACHE: OnceLock<Mutex<HashMap<String, (SystemTime, Option<String>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn file_status(path: &str) -> Option<String> {
    let path = path.trim();
    if path.starts_with("data:") {
        let cache = file_cache();
        if let Ok(cache) = cache.lock()
            && let Some((_, status)) = cache.get(path)
        {
            return status.clone();
        }
        let status = match crate::import::load_path(path) {
            Ok(geometry)
                if !geometry.is_empty()
                    && (geometry.tri_count() > 0 || geometry.pointcloud.is_some()) =>
            {
                None
            }
            Ok(_) => Some("no drawable triangles in the file".to_string()),
            Err(error) => Some(error),
        };
        if let Ok(mut cache) = cache.lock() {
            cache.insert(path.to_string(), (SystemTime::UNIX_EPOCH, status.clone()));
        }
        return status;
    }
    let modified = match std::fs::metadata(path) {
        Ok(metadata) => metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        Err(_) => return Some("file not found · check the path".to_string()),
    };
    let cache = file_cache();
    if let Ok(cache) = cache.lock() {
        if let Some((stamp, status)) = cache.get(path) {
            if *stamp == modified {
                return status.clone();
            }
        }
    }
    let status = match crate::import::load_path(path) {
        Ok(geometry)
            if !geometry.is_empty()
                && (geometry.tri_count() > 0 || geometry.pointcloud.is_some()) =>
        {
            None
        }
        Ok(_) => Some("no drawable triangles in the file".to_string()),
        Err(error) => Some(error),
    };
    if let Ok(mut cache) = cache.lock() {
        cache.insert(path.to_string(), (modified, status.clone()));
    }
    status
}

/// Record a path that an import just evaluated successfully, so the parameter
/// pane does not parse the same large asset a second time on its first frame.
pub fn remember_file_ok(path: &str) {
    let path = path.trim();
    if path.starts_with("data:") {
        if let Ok(mut cache) = file_cache().lock() {
            cache.insert(path.to_string(), (SystemTime::UNIX_EPOCH, None));
        }
        return;
    }
    let Ok(metadata) = std::fs::metadata(path) else {
        return;
    };
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    if let Ok(mut cache) = file_cache().lock() {
        cache.insert(path.to_string(), (modified, None));
    }
}

/// Replace a scene's parameter list with defaults when its shape does not
/// match the current schema (an older saved scene, for instance).
pub fn sanitize(kind: NodeKind, values: Values) -> Values {
    if kind == NodeKind::Addon {
        // Add-on nodes sanitize against their own operator templates in
        // `Graph::from_body`.
        return values;
    }
    let schema = &def(kind).params;
    let mut values = values;
    while values.len() < schema.len() {
        values.0.push(schema[values.len()].default.clone());
    }
    values.0.truncate(schema.len());
    for (index, param) in schema.iter().enumerate() {
        let matches = matches!(
            (&values.0[index], &param.default),
            (Value::Float(_), Value::Float(_))
                | (Value::Int(_), Value::Int(_))
                | (Value::Bool(_), Value::Bool(_))
                | (Value::Vec3(_), Value::Vec3(_))
                | (Value::Color(_), Value::Color(_))
                | (Value::Enum(_), Value::Enum(_))
                | (Value::Text(_), Value::Text(_))
                | (Value::Ramp(_), Value::Ramp(_))
        );
        if !matches {
            values.0[index] = param.default.clone();
        }
    }
    values
}

/// Input connector count, including the animated input count of Merge and
/// Switch nodes.
pub fn max_inputs(kind: NodeKind, values: &Values) -> usize {
    if kind == NodeKind::Addon {
        return 1;
    }
    if let NodeKind::Extra(id) = kind {
        return sop_presets::EXTRA
            .get(id as usize)
            .map_or(1, |spec| spec.inputs);
    }
    match kind {
        NodeKind::DopNetwork
        | NodeKind::PopNetwork
        | NodeKind::FemNetwork
        | NodeKind::Cvex
        | NodeKind::AttributeDelete => 2,
        NodeKind::ParticleSim | NodeKind::Vellum | NodeKind::Rbd => 1,
        NodeKind::Flip | NodeKind::Pyro | NodeKind::FlipSurface | NodeKind::VolumeVisualize => 1,
        NodeKind::FlipSource | NodeKind::OceanSpectrum => 0,
        NodeKind::OceanSurface => 1,
        NodeKind::VdbFromPolygons | NodeKind::ConvertVdb | NodeKind::Metaball => 1,
        NodeKind::VdbCombine => 2,
        NodeKind::VdbSmooth | NodeKind::VdbResample | NodeKind::VdbActivate => 1,
        NodeKind::Mpm | NodeKind::Fem => 2,
        NodeKind::PointCloud
        | NodeKind::PointCloudSurface
        | NodeKind::PointCloudFilter
        | NodeKind::PointCloudToPoints => 1,
        NodeKind::PointCloudMerge => values.iv(crate::pointcloud::PCM_INPUTS).clamp(2, 8) as usize,
        NodeKind::AttributeFromPointCloud => 2,
        NodeKind::HairGrow | NodeKind::HairNoise => 1,
        NodeKind::HairSkin => 3,
        NodeKind::Crowd => 1,
        NodeKind::Capture => 2,
        NodeKind::PointDeform => 3,
        NodeKind::ClothSolve | NodeKind::RbdSolve => 3,
        NodeKind::Merge | NodeKind::Switch => values.iv(0).clamp(1, 8) as usize,
        NodeKind::BlockBegin | NodeKind::BlockEnd | NodeKind::TimeShift | NodeKind::Cache => 1,
        NodeKind::Blend => 2,
        NodeKind::Skin | NodeKind::SkinSurface => values.iv(0).clamp(2, 8) as usize,
        NodeKind::NurbsCurve
        | NodeKind::NurbsSurface
        | NodeKind::BezierCurve
        | NodeKind::BezierPatch
        | NodeKind::ConvertSurface
        | NodeKind::SurfaceRevolve => 1,
        NodeKind::CopyToPoints
        | NodeKind::AttributeTransfer
        | NodeKind::AttributeCopy
        | NodeKind::UvTransfer
        | NodeKind::Boolean
        | NodeKind::Loft
        | NodeKind::Join
        | NodeKind::GroupTransfer
        | NodeKind::AttributeInterpolate
        | NodeKind::CopyToCurves
        | NodeKind::Instance
        | NodeKind::PolyBridge
        | NodeKind::PolyLoft
        | NodeKind::ConnectAdjacentPieces
        | NodeKind::AttributeCombine
        | NodeKind::AttributeComposite
        | NodeKind::AttributeFade
        | NodeKind::DistanceFromGeometry
        | NodeKind::Proximity
        | NodeKind::AttributeTransferByUV
        | NodeKind::Shrinkwrap
        | NodeKind::Ray
        | NodeKind::SequenceBlend
        | NodeKind::BlendShapes
        | NodeKind::MatchSize
        | NodeKind::SwitchIf
        | NodeKind::CurveSurfaceQuery => 2,
        NodeKind::ObjectMerge => 8,
        NodeKind::ObjXform => 1,
        NodeKind::ObjInstance => 2,
        NodeKind::ObjNull => 1,
        NodeKind::ObjMerge => values.iv(6).clamp(1, 8) as usize,
        _ => match kind.category() {
            Category::Generator => 0,
            _ => 1,
        },
    }
}

/// Resolve every animated channel at `frame`, returning a new parameter list.
pub fn resolve(values: &Values, anim: &Anim, frame: f32) -> Values {
    let mut out = values.clone();
    for (channel, curve) in anim {
        let Some(animated) = curve.value(frame) else {
            continue;
        };
        let index = (*channel / 4) as usize;
        let component = (*channel % 4) as usize;
        let Some(value) = out.0.get_mut(index) else {
            continue;
        };
        match value {
            Value::Float(value) if component == 0 => *value = animated,
            Value::Int(value) if component == 0 => *value = animated.round() as i32,
            Value::Vec3(value) | Value::Color(value) => {
                let field = match component {
                    0 => &mut value.x,
                    1 => &mut value.y,
                    _ => &mut value.z,
                };
                *field = animated;
            }
            _ => {}
        }
    }
    out
}

fn primary<'a>(inputs: &'a [Option<&'a Geometry>]) -> Option<&'a Geometry> {
    inputs.first().copied().flatten()
}

fn slot<'a>(inputs: &'a [Option<&'a Geometry>], index: usize) -> Option<&'a Geometry> {
    inputs.get(index).copied().flatten()
}

fn clamp_index(value: i32, count: usize) -> usize {
    value.clamp(0, count.max(1) as i32 - 1) as usize
}

/// Run the operator behind `kind`.
pub fn evaluate(kind: NodeKind, inputs: &[Option<&Geometry>], values: &Values) -> Geometry {
    if kind == NodeKind::Addon {
        return eval_addon(inputs, values);
    }
    if let NodeKind::Extra(id) = kind {
        let id = (id as usize).min(sop_presets::EXTRA.len().saturating_sub(1)) as u16;
        return sop_presets::run(id, inputs, values);
    }
    if let Some(out) = crate::attr_ops::run(kind, inputs, values) {
        return out;
    }
    if let Some(out) = crate::uv_bake::run(kind, inputs, values) {
        return out;
    }
    if let Some(out) = crate::sop_data::run(kind, inputs, values) {
        return out;
    }
    if let Some(out) = crate::sop_flow::run(kind, inputs, values) {
        return out;
    }
    (def(kind).eval)(inputs, values)
}

// ---- generators ---------------------------------------------------------------

fn eval_file(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 file path, 1 missing file mode (0 Error, 1 Empty Geometry)
    let Some(Value::Text(path)) = p.0.first() else {
        return Geometry::new();
    };
    let path = path.trim();
    let report = p.ev(1) == 0;
    if path.is_empty() {
        if report {
            crate::cook::report_current("File: no file path set.");
        }
        return Geometry::new();
    }
    match crate::import::load_path(path) {
        Ok(geometry) => {
            if report && geometry.is_empty() {
                crate::cook::report_current("File: the file contains no geometry.");
            }
            geometry
        }
        Err(error) => {
            if report {
                crate::cook::report_current(format!("File: {error}"));
            }
            Geometry::new()
        }
    }
}

fn eval_box(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 size, 1 divisions
    geometry::box_mesh(p.v(0), p.iv(1).max(1) as u32)
}

fn eval_sphere(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 subdivisions
    geometry::sphere_mesh(p.f(0), p.iv(1).max(2) as u32)
}

fn eval_grid(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 size (Vec2 in x/z), 1 rows
    let size = p.v(0);
    geometry::grid_mesh(Vec2::new(size.x, size.z), p.iv(1).max(1) as u32)
}

fn eval_torus(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 tube, 2 segments, 3 sides
    geometry::torus_mesh(p.f(0), p.f(1), p.iv(2).max(3) as u32, p.iv(3).max(3) as u32)
}

fn eval_tube(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 height, 2 segments, 3 caps
    geometry::tube_mesh(p.f(0), p.f(1), p.iv(2).max(3) as u32, p.bv(3))
}

fn eval_cone(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 height, 2 segments, 3 caps
    geometry::cone_mesh(p.f(0), p.f(1), p.iv(2).max(3) as u32, p.bv(3))
}

fn eval_circle(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 segments
    geometry::circle_mesh(p.f(0), p.iv(1).max(3) as u32)
}

fn eval_line(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 length, 1 points
    geometry::line_points(p.f(0), p.iv(1).max(2) as u32)
}

fn eval_path(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 points text, 1 smooth, 2 divisions, 3 closed
    geometry::path_points(
        &geometry::control_points(p.string(0)),
        p.bv(1),
        p.iv(2).max(1) as u32,
        p.bv(3),
    )
}

fn eval_attribute_adjust(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute name, 1 value, 2 group, 3 mode, 4 vector value, 5 class
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_attr::attribute_adjust(
        geometry,
        p.string(0),
        p.ev(3),
        p.f(1),
        p.v(4),
        p.ev(5),
        p.string(2),
    )
}

fn eval_peak(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::peak(geometry, p.f(0))
}

fn eval_copy_and_transform(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 copies, 1 translate, 2 rotate, 3 scale step
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::copy_and_transform(geometry, p.iv(0).max(1) as u32, p.v(1), p.v(2), p.f(3))
}

fn eval_uv_project(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::uv_project(geometry, p.ev(0))
}

fn eval_delete(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::delete_points(geometry, p.string(0))
}

fn eval_fuse(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::fuse(geometry, p.f(0))
}

fn eval_attribute_copy(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 from, 1 to, 2 from class, 3 to class
    let Some(target) = primary(inputs) else {
        return Geometry::new();
    };
    let source = slot(inputs, 1).unwrap_or(target);
    crate::sop_attr::attribute_copy(target, source, p.string(0), p.string(1), p.ev(2), p.ev(3))
}

fn eval_attribute_transfer(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 distance, 2 mode, 3 falloff, 4 target attribute, 5 class,
    // 6 UV attribute, 7 U attribute, 8 V attribute, 9 source UV attribute.
    let Some(target) = slot(inputs, 0) else {
        crate::cook::report_current("Attribute Transfer: input 1 is not connected.");
        return Geometry::new();
    };
    let Some(source) = slot(inputs, 1) else {
        crate::cook::report_current("Attribute Transfer: input 2 is not connected.");
        return target.clone();
    };
    let name = p.string(0).trim();
    let class = p.ev(5).min(3);
    let target_name = p.string(4).trim();
    let mode = p.ev(2);
    match mode {
        3 => {
            let uv = p.string(6);
            let source_uv = {
                let value = p.string(9).trim();
                if value.is_empty() { uv } else { value }
            };
            crate::sop_attr::attribute_transfer_by_uv(
                target,
                source,
                name,
                target_name,
                uv,
                source_uv,
                class,
            )
        }
        4 => crate::sop_attr::attribute_transfer_by_parameter(
            target,
            source,
            name,
            target_name,
            p.string(7),
            p.string(8),
            class,
        ),
        _ => {
            let out = crate::sop_attr::attribute_transfer(
                target,
                source,
                name,
                mode,
                p.f(1),
                p.f(3),
                class,
            );
            if target_name.is_empty() || target_name == name {
                out
            } else {
                crate::sop_attr::attribute_copy(&out, &out, name, target_name, class, class)
            }
        }
    }
}

fn eval_clip(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 axis, 1 position, 2 keep the positive side
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let axis = AXES
        .iter()
        .position(|name| *name == p.string(0).trim())
        .unwrap_or(1);
    geometry::clip(geometry, axis, p.f(1), p.bv(2))
}

fn eval_group_expand(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 spec, 1 group, 2 steps, 3 class (0 Guess, 1 Point, 2 Prim, 3 Vertex, 4 Edge)
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_groups::group_expand(geometry, p.string(0), p.string(1), p.iv(2), p.ev(3), false)
}

fn eval_group_shrink(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 spec, 1 group, 2 steps, 3 class
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_groups::group_shrink(geometry, p.string(0), p.string(1), p.iv(2), p.ev(3))
}

fn eval_capsule(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 height, 2 segments
    geometry::capsule_mesh(p.f(0), p.f(1), p.iv(2).max(0) as usize)
}

fn eval_add(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 points, 1 polygon
    geometry::add_mesh(p.string(0), p.bv(1))
}

fn eval_particle_sim(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sim::particles(primary(inputs), p)
}

fn eval_vellum(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sim::vellum(primary(inputs), p)
}

fn eval_rbd(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sim::rbd(primary(inputs), p)
}

fn eval_flip(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::flip::solve_geometry(primary(inputs), p)
}

fn eval_pyro(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pyro::solve_geometry(primary(inputs), p)
}

fn eval_flip_source(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::flip::source_geometry(p)
}

fn eval_flip_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::flip::surface_geometry(primary(inputs), p)
}

fn eval_volume_visualize(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pyro::visualize_geometry(primary(inputs), p)
}

fn eval_ocean_spectrum(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::ocean::spectrum_geometry(p)
}

fn eval_ocean_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::ocean::surface_geometry(primary(inputs), p)
}

fn eval_vdb_from_polygons(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::vdb::from_polygons_geometry(inputs, p)
}

fn eval_vdb_combine(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::vdb::combine_geometry(inputs, p)
}

fn eval_vdb_smooth(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::vdb::smooth_geometry(inputs, p)
}

fn eval_vdb_resample(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::vdb::resample_geometry(inputs, p)
}

fn eval_vdb_activate(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::vdb::activate_geometry(inputs, p)
}

fn eval_convert_vdb(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::vdb::convert_geometry(inputs, p)
}

fn eval_metaball(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let params = crate::metaball::MetaballParams {
        kernel: p.ev(crate::metaball::MB_KERNEL),
        threshold: p.f(crate::metaball::MB_THRESHOLD),
        resolution: p.iv(crate::metaball::MB_RESOLUTION).max(0) as usize,
        radius_scale: p.f(crate::metaball::MB_RADIUS_SCALE),
        weight: p.f(crate::metaball::MB_WEIGHT),
        padding: p.f(crate::metaball::MB_PADDING),
    };
    match crate::metaball::metaball(primary(inputs), params) {
        Ok(geometry) => geometry,
        Err(error) => {
            crate::cook::report_current(format!("Metaballs: {error}"));
            Geometry::new()
        }
    }
}

fn eval_remesh(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sop_remesh::remesh(inputs, p)
}

fn eval_poly_bevel(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance, 1 group, 2 segments, 3 profile, 4 limit angle, 5 hard corners
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_poly::poly_bevel(
        geometry,
        p.string(1),
        p.f(0),
        p.iv(2),
        p.f(3),
        p.f(4),
        p.bv(5),
    )
}

fn eval_dissolve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::dissolve(geometry, p.string(0), p.f(1))
}

fn eval_uv_unwrap(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 uv attribute name, 1 seam group, 2 method
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::uv_unwrap(geometry, p.string(0), p.string(1), p.ev(2))
}

fn eval_clean(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 tolerance, 1 delete unused points
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::clean(geometry, p.f(0), p.bv(1))
}

fn eval_poly_extrude(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 distance, 2 inset, 3 divisions, 4 twist, 5-7 front transform,
    // 8 side group, 9 front group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_poly::poly_extrude(
        geometry,
        p.string(0),
        p.f(1),
        p.f(2),
        p.iv(3),
        p.f(4),
        p.v(5),
        p.v(6),
        p.v(7),
        p.string(8),
        p.string(9),
    )
}

fn eval_attribute_blur(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 iterations, 2 strength, 3 class, 4 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_attr::attribute_blur(geometry, p.string(0), p.ev(3), p.iv(1), p.f(2), p.string(4))
}

fn eval_group_rename(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 from, 1 to
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.rename_group_everywhere(p.string(0), p.string(1));
    out
}

fn eval_boolean(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 operation, with the first input and the second input next to it
    let Some(first) = slot(inputs, 0) else {
        return Geometry::new();
    };
    let Some(second) = slot(inputs, 1) else {
        return first.clone();
    };
    geometry::boolean_mesh(first, second, p.ev(0))
}

fn eval_group_copy(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 from, 1 to
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    out.copy_group_everywhere(p.string(0), p.string(1));
    out
}

fn eval_enumerate(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 start, 2 step
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let name = p.string(0).trim();
    if name.is_empty() {
        return geometry.clone();
    }
    let (start, step) = (p.f(1), p.f(2));
    let mut out = geometry.clone();
    let column: Vec<f32> = (0..out.point_count())
        .map(|point| start + step * point as f32)
        .collect();
    out.attributes.floats.insert(name.to_string(), column);
    out
}

fn eval_group_delete(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_groups::group_delete(geometry, p.string(0))
}

fn eval_divide(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 cuts
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::divide(geometry, p.iv(0))
}

fn eval_poly_reduce(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 percent
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::poly_reduce(geometry, p.f(0))
}

fn eval_poly_cap(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 mode, 2 min area
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_poly::poly_cap(geometry, p.string(0), p.ev(1), p.f(2))
}

fn eval_measure(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::measure_area(geometry)
}

fn eval_sort(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 descending
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::sort_by_attribute(geometry, p.string(0).trim(), p.bv(1))
}

fn eval_group_combine(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 first, 1 second, 2 group, 3 mode
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_groups::group_combine(geometry, p.string(0), p.string(1), p.string(2), p.ev(3))
}

fn eval_attribute_wrangle(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 expression
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mode = crate::vex::RunMode::from_index(p.iv(1).max(0) as usize);
    match crate::vex::run_mode(p.string(0), geometry, mode) {
        Ok(out) => out,
        // A runtime error stops this node cleanly and leaves its input alone.
        Err(_) => geometry.clone(),
    }
}

fn eval_cvex_fur(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 VEXpression, 1 Context (0 Point, 1 Curve), 2 CVEX function, 3 Group,
    // 4 Preserve Length, 5 Seed.
    let Some(geometry) = primary(inputs) else {
        crate::cvex::clear_error();
        return Geometry::new();
    };
    let mode = crate::cvex::FurMode::from_index(p.iv(1).max(0) as usize);
    crate::cvex::run_fur(
        p.string(0),
        geometry,
        mode,
        p.string(2),
        p.string(3),
        p.bv(4),
        p.iv(5).max(1) as u32,
    )
}

fn eval_cvex(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 VEXpression, 1 Run Over (0 Points, 1 Surface)
    let surface = p.iv(1) == 1;
    let target = if surface {
        inputs
            .get(1)
            .and_then(|input| *input)
            .or_else(|| primary(inputs))
    } else {
        primary(inputs)
    };
    let Some(target) = target else {
        crate::cvex::clear_error();
        return Geometry::new();
    };
    crate::cvex::run(p.string(0), target, surface)
}

fn eval_python_sop(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let empty = Geometry::new();
    let geometry = primary(inputs).unwrap_or(&empty);
    let script = p.string(0);
    let mode = match p.iv(1) {
        1 => "primitives",
        2 => "points",
        3 => "vertices",
        4 => "numbers",
        _ => "detail",
    };
    let iterations = p.iv(2).max(1) as u32;
    let merge = p.bv(3);
    match crate::python::run_sop_mode(script, geometry, mode, iterations, merge) {
        Ok(out) => {
            crate::python::clear_last_error();
            out
        }
        Err(error) => {
            crate::python::record_last_error(&error);
            geometry.clone()
        }
    }
}

fn eval_attribute_delete(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::attr_ops::run(NodeKind::AttributeDelete, inputs, p).unwrap_or_default()
}

fn eval_attribute_rename(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::attr_ops::run(NodeKind::AttributeRename, inputs, p).unwrap_or_default()
}

fn eval_attribute_noise(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 amplitude, 2 frequency, 3 seed, 4 class, 5 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    if !p.string(0).trim().is_empty() {
        return crate::sop_attr::attribute_noise(
            geometry,
            p.string(0),
            p.ev(4),
            p.f(1),
            p.f(2),
            p.iv(3),
            p.string(5),
        );
    }
    let name = p.string(0).trim();
    let mut out = geometry.clone();
    if name.is_empty() {
        return out;
    }
    let points = out.point_count();
    let amplitude = p.f(1);
    let frequency = p.f(2).max(0.01);
    let seed = p.iv(3) as f32 * 37.0;
    let mut column = Vec::with_capacity(points);
    for point in 0..points {
        let value = out.attributes.float(name, point).unwrap_or(0.0);
        let phase = point as f32 * frequency + seed;
        column.push(value + amplitude * phase.sin());
    }
    out.attributes.floats.insert(name.to_string(), column);
    out
}

fn eval_resample(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 points
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::resample(geometry, p.iv(0).max(2) as u32)
}

fn eval_carve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 first, 1 last
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::carve(geometry, p.f(0), p.f(1))
}

fn eval_reverse(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::reverse(geometry)
}

fn eval_group_create(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group name, 1 member list, 2 class (0 point, 1 primitive, 2 vertex, 3 edge)
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_groups::group_create(geometry, p.string(0), p.string(1), p.ev(2))
}

fn eval_font(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 text, 1 size, 2 depth, 3 tracking, 4 weight, 5 alignment
    text::text_mesh(p.string(0), p.f(1), p.f(2), p.f(3), p.ev(4), p.ev(5))
}

fn eval_platonic(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 shape, 1 radius
    geometry::platonic_mesh(p.ev(0), p.f(1))
}

/// Camera transform shared by the viewport and the scene view's look-through
/// menu. Cameras point from `Position` at `Target`, with a focal length and a
/// 36 mm-style sensor width.
#[derive(Clone, Copy, Debug)]
pub struct CameraPose {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub fov_x: f32,
}

/// Transform matrix for an object node: scale, rotate, translate around pivot.
pub fn obj_local_transform(p: &Values) -> glam::Mat4 {
    let translate = p.v(1);
    let rotate = p.v(2);
    let scale = p.v(3) * p.f(4);
    let pivot = p.v(5);
    let rotation = glam::Quat::from_euler(
        glam::EulerRot::XYZ,
        rotate.x.to_radians(),
        rotate.y.to_radians(),
        rotate.z.to_radians(),
    );
    glam::Mat4::from_translation(translate + pivot)
        * glam::Mat4::from_quat(rotation)
        * glam::Mat4::from_scale(scale)
        * glam::Mat4::from_translation(-pivot)
}

pub fn obj_camera_pose(p: &Values) -> CameraPose {
    let translate = p.v(1);
    let rotate = p.v(2);
    let rotation = glam::Quat::from_euler(
        glam::EulerRot::XYZ,
        rotate.x.to_radians(),
        rotate.y.to_radians(),
        rotate.z.to_radians(),
    );
    let forward = rotation * Vec3::NEG_Z;
    let up = rotation * Vec3::Y;
    let focal = p.f(6).max(1.0);
    let sensor = p.f(7).max(1.0);
    CameraPose {
        eye: translate,
        target: translate + forward,
        up,
        fov_x: 2.0 * (sensor / (2.0 * focal)).atan(),
    }
}

pub fn obj_light_data(p: &Values) -> LightData {
    let translate = p.v(1);
    let rotate = p.v(2);
    let rotation = glam::Quat::from_euler(
        glam::EulerRot::XYZ,
        rotate.x.to_radians(),
        rotate.y.to_radians(),
        rotate.z.to_radians(),
    );
    let forward = rotation * Vec3::NEG_Z;
    LightData {
        kind: p.ev(6) as u32,
        position: translate,
        direction: forward,
        color: p.v(7),
        intensity: p.f(8).max(0.0),
        cone: p.f(9).clamp(1.0, 89.0).to_radians().cos(),
        width: p.f(OBJ_LIGHT_P_AREA_WIDTH).max(0.01),
        height: p.f(OBJ_LIGHT_P_AREA_HEIGHT).max(0.01),
        units: p.ev(OBJ_LIGHT_P_UNITS) as u32,
        shape: p.ev(OBJ_LIGHT_P_SHAPE) as u32,
        penumbra: p.f(OBJ_LIGHT_P_PENUMBRA).clamp(0.0, 1.0),
        falloff: p.f(OBJ_LIGHT_P_FALLOFF).max(0.0),
        include: p.string(OBJ_LIGHT_P_INCLUDE).trim().to_string(),
        exclude: p.string(OBJ_LIGHT_P_EXCLUDE).trim().to_string(),
        light_source: if p.iv(OBJ_LIGHT_P_SHADER) == 1 {
            Some(p.string(OBJ_LIGHT_P_VEX).to_string())
        } else {
            None
        },
        shadow_source: if p.iv(OBJ_LIGHT_P_SHADOW) == 1 {
            Some(p.string(OBJ_LIGHT_P_SHADOW_VEX).to_string())
        } else {
            None
        },
        env_map: p.string(OBJ_LIGHT_P_ENV_MAP).trim().to_string(),
        env_intensity: p.f(OBJ_LIGHT_P_ENV_INTENSITY).max(0.0),
        env_rotation: p.f(OBJ_LIGHT_P_ENV_ROTATION),
        env_tint: p.v(OBJ_LIGHT_P_ENV_TINT).max(Vec3::ZERO),
    }
}

/// Instance `source` once per point of `reference`, reading orient and scale
/// point attributes when present and honouring `cap`.
pub fn instance_object(source: &Geometry, reference: &Geometry, cap: i32) -> Geometry {
    let cap = cap.clamp(1, 100_000) as usize;
    let count = reference.point_count().min(cap);
    if source.point_count() == 0 || count == 0 {
        return Geometry::new();
    }
    if source.point_count().saturating_mul(count) > MAX_POINTS {
        return source.clone();
    }
    let mut out = Geometry::new();
    for target_index in 0..count {
        let position = reference.positions[target_index];
        // Scale: vector attribute "scale", float attribute "scale", or pscale.
        let mut scale =
            glam::Vec3::splat(reference.pscale.get(target_index).copied().unwrap_or(1.0));
        if let Some(value) = reference.attributes.float("scale", target_index) {
            scale = glam::Vec3::splat(value);
        }
        if let Some(value) = reference.attributes.vector("scale", target_index) {
            scale = value;
        }
        // Orient: quaternion from a float array "orient" (x,y,z,w), or a
        // vector attribute treated as Euler degrees.
        let mut rotation = glam::Quat::IDENTITY;
        if let Some(row) = reference.attributes.array("orient", target_index) {
            if row.len() >= 4 {
                let q = glam::Quat::from_xyzw(row[0], row[1], row[2], row[3]);
                rotation = if q.length_squared() > 1e-12 {
                    q.normalize()
                } else {
                    glam::Quat::IDENTITY
                };
            }
        } else if let Some(value) = reference.attributes.vector("orient", target_index) {
            rotation = glam::Quat::from_euler(
                glam::EulerRot::XYZ,
                value.x.to_radians(),
                value.y.to_radians(),
                value.z.to_radians(),
            );
        }
        let matrix = glam::Mat4::from_translation(position)
            * glam::Mat4::from_quat(rotation)
            * glam::Mat4::from_scale(scale);
        let transformed = source.transformed(matrix, glam::Vec3::ONE);
        out.append(&transformed);
    }
    out
}

pub fn camera_pose(p: &Values) -> CameraPose {
    let eye = p.v(0);
    let target = p.v(1);
    let focal = p.f(2).max(1.0);
    let sensor = p.f(3).max(1.0);
    let forward = (target - eye).normalize_or(Vec3::NEG_Z);
    let up = if forward.dot(Vec3::Y).abs() > 0.98 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    CameraPose {
        eye,
        target: eye + forward,
        up,
        fov_x: 2.0 * (sensor / (2.0 * focal)).atan(),
    }
}

fn camera_gizmo(p: &Values) -> Geometry {
    if !p.bv(4) {
        return Geometry::new();
    }
    let pose = camera_pose(p);
    let forward = (pose.target - pose.eye).normalize_or(Vec3::NEG_Z);
    let body_color = Vec3::new(0.24, 0.32, 0.43);
    let lens_color = Vec3::new(0.42, 0.65, 0.95);
    let frame_color = Vec3::new(0.32, 0.50, 0.76);

    let body = geometry::box_mesh(Vec3::new(0.46, 0.30, 0.52), 1).transformed(
        Mat4::from_translation(pose.eye - forward * 0.34),
        body_color,
    );
    let lens = geometry::segment_mesh(
        pose.eye - forward * 0.04,
        pose.eye + forward * 0.20,
        0.055,
        8,
    )
    .transformed(Mat4::IDENTITY, lens_color);
    let mut out = body;
    out.append(&lens);

    let right = forward.cross(pose.up).normalize_or(Vec3::X);
    let up = right.cross(forward).normalize_or(Vec3::Y);
    let far = 2.9;
    let half_h = (pose.fov_x * 0.5).tan() * far;
    let half_w = half_h;
    let center = pose.eye + forward * far;
    let corners = [
        center - right * half_w - up * half_h,
        center + right * half_w - up * half_h,
        center + right * half_w + up * half_h,
        center - right * half_w + up * half_h,
    ];
    for corner in corners {
        out.append(
            &geometry::segment_mesh(pose.eye, corner, 0.007, 3)
                .transformed(Mat4::IDENTITY, frame_color),
        );
    }
    for i in 0..4 {
        out.append(
            &geometry::segment_mesh(corners[i], corners[(i + 1) % 4], 0.007, 3)
                .transformed(Mat4::IDENTITY, frame_color),
        );
    }
    out
}

fn eval_camera(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    camera_gizmo(p)
}

fn eval_obj_null(_inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    Geometry::new()
}

fn eval_obj_cam(_inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    Geometry::new()
}

/// Light parameters resolved for the renderers. `kind` matches the order in
/// `LIGHT_TYPES`; ambient/environment lights use no position. The VEX sources
/// are `Some` only when the VEX Light or VEX Shadow option is selected.
#[derive(Clone, Debug)]
pub struct LightData {
    pub kind: u32,
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
    /// Spot outer cone cosine (cos of the half angle).
    pub cone: f32,
    /// Area light width and height (diameter for a disk).
    pub width: f32,
    pub height: f32,
    /// Intensity unit: 0 legacy intensity, 1 watts, 2 lumens.
    pub units: u32,
    /// Area shape: 0 rectangle, 1 disk.
    pub shape: u32,
    /// Spot penumbra as a fraction of the cone half angle, 0..1. Zero keeps
    /// the legacy soft edge.
    pub penumbra: f32,
    /// Spot beam falloff exponent. One keeps the legacy linear falloff.
    pub falloff: f32,
    /// Node patterns that receive this light. Empty includes every object.
    pub include: String,
    /// Node patterns that do not receive this light.
    pub exclude: String,
    pub light_source: Option<String>,
    pub shadow_source: Option<String>,
    /// Environment light map path (or inline data URI in the browser).
    pub env_map: String,
    /// Environment map radiance multiplier.
    pub env_intensity: f32,
    /// Environment map heading around +Y in degrees.
    pub env_rotation: f32,
    /// Environment map tint, multiplied with the map radiance.
    pub env_tint: Vec3,
}

impl Default for LightData {
    fn default() -> Self {
        Self {
            kind: 0,
            position: Vec3::ZERO,
            direction: Vec3::NEG_Y,
            color: Vec3::ONE,
            intensity: 0.0,
            cone: 0.0,
            width: 0.0,
            height: 0.0,
            units: 0,
            shape: 0,
            penumbra: 0.0,
            falloff: 1.0,
            include: String::new(),
            exclude: String::new(),
            light_source: None,
            shadow_source: None,
            env_map: String::new(),
            env_intensity: 1.0,
            env_rotation: 0.0,
            env_tint: Vec3::ONE,
        }
    }
}

/// Parameter indices shared by the Light and Light Object nodes for the VEX
/// light and shadow options.
pub const LIGHT_SHADER_CHOICES: [&str; 2] = ["Plain", "VEX Light"];
pub const LIGHT_SHADOW_CHOICES: [&str; 2] = ["Default", "VEX Shadow"];
pub const LIGHT_P_SHADER: usize = 8;
pub const LIGHT_P_VEX: usize = 9;
pub const LIGHT_P_SHADOW: usize = 10;
pub const LIGHT_P_SHADOW_VEX: usize = 11;
pub const OBJ_LIGHT_P_SHADER: usize = 11;
pub const OBJ_LIGHT_P_VEX: usize = 12;
pub const OBJ_LIGHT_P_SHADOW: usize = 13;
pub const OBJ_LIGHT_P_SHADOW_VEX: usize = 14;
pub const LIGHT_INTENSITY_UNITS: [&str; 3] = ["Intensity", "Watts", "Lumens"];
pub const LIGHT_AREA_SHAPES: [&str; 2] = ["Rect", "Disk"];
pub const LIGHT_P_UNITS: usize = 12;
pub const LIGHT_P_SHAPE: usize = 13;
pub const LIGHT_P_PENUMBRA: usize = 14;
pub const LIGHT_P_FALLOFF: usize = 15;
pub const LIGHT_P_INCLUDE: usize = 16;
pub const LIGHT_P_EXCLUDE: usize = 17;
pub const LIGHT_P_ENV_MAP: usize = 18;
pub const LIGHT_P_ENV_INTENSITY: usize = 19;
pub const LIGHT_P_ENV_ROTATION: usize = 20;
pub const LIGHT_P_ENV_TINT: usize = 21;
pub const OBJ_LIGHT_P_AREA_WIDTH: usize = 15;
pub const OBJ_LIGHT_P_AREA_HEIGHT: usize = 16;
pub const OBJ_LIGHT_P_UNITS: usize = 17;
pub const OBJ_LIGHT_P_SHAPE: usize = 18;
pub const OBJ_LIGHT_P_PENUMBRA: usize = 19;
pub const OBJ_LIGHT_P_FALLOFF: usize = 10;
pub const OBJ_LIGHT_P_INCLUDE: usize = 20;
pub const OBJ_LIGHT_P_EXCLUDE: usize = 21;
pub const OBJ_LIGHT_P_ENV_MAP: usize = 22;
pub const OBJ_LIGHT_P_ENV_INTENSITY: usize = 23;
pub const OBJ_LIGHT_P_ENV_ROTATION: usize = 24;
pub const OBJ_LIGHT_P_ENV_TINT: usize = 25;

pub fn light_data(p: &Values) -> LightData {
    let position = p.v(3);
    let direction = (p.v(4) - position).normalize_or(Vec3::NEG_Y);
    LightData {
        kind: p.ev(0) as u32,
        position,
        direction,
        color: p.v(1),
        intensity: p.f(2).max(0.0),
        cone: p.f(5).clamp(1.0, 89.0).to_radians().cos(),
        width: p.f(6).max(0.01),
        height: p.f(7).max(0.01),
        units: p.ev(LIGHT_P_UNITS) as u32,
        shape: p.ev(LIGHT_P_SHAPE) as u32,
        penumbra: p.f(LIGHT_P_PENUMBRA).clamp(0.0, 1.0),
        falloff: p.f(LIGHT_P_FALLOFF).max(0.0),
        include: p.string(LIGHT_P_INCLUDE).trim().to_string(),
        exclude: p.string(LIGHT_P_EXCLUDE).trim().to_string(),
        light_source: if p.iv(LIGHT_P_SHADER) == 1 {
            Some(p.string(LIGHT_P_VEX).to_string())
        } else {
            None
        },
        shadow_source: if p.iv(LIGHT_P_SHADOW) == 1 {
            Some(p.string(LIGHT_P_SHADOW_VEX).to_string())
        } else {
            None
        },
        env_map: p.string(LIGHT_P_ENV_MAP).trim().to_string(),
        env_intensity: p.f(LIGHT_P_ENV_INTENSITY).max(0.0),
        env_rotation: p.f(LIGHT_P_ENV_ROTATION),
        env_tint: p.v(LIGHT_P_ENV_TINT).max(Vec3::ZERO),
    }
}

fn push_gizmo_segment(out: &mut Geometry, a: Vec3, b: Vec3, color: Vec3) {
    out.append(&geometry::segment_mesh(a, b, 0.012, 3).transformed(Mat4::IDENTITY, color));
}

fn light_gizmo(p: &Values) -> Geometry {
    let light = light_data(p);
    let tint = (light.color * 0.72 + Vec3::splat(0.18)).clamp(Vec3::ZERO, Vec3::ONE);
    let mut out = Geometry::new();
    match light.kind {
        0 => {
            out.append(
                &geometry::sphere_mesh(0.085, 6)
                    .transformed(Mat4::from_translation(light.position), tint),
            );
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                push_gizmo_segment(
                    &mut out,
                    light.position - axis * 0.24,
                    light.position + axis * 0.24,
                    tint,
                );
            }
        }
        1 => {
            out.append(
                &geometry::sphere_mesh(0.085, 6)
                    .transformed(Mat4::from_translation(light.position), tint),
            );
            let right = light.direction.cross(Vec3::Y).normalize_or(Vec3::X);
            let up = right.cross(light.direction).normalize_or(Vec3::Y);
            let target = light.position + light.direction * 1.25;
            for i in 0..4 {
                let angle = std::f32::consts::TAU * i as f32 / 4.0;
                let rim = target + right * angle.cos() * 0.24 + up * angle.sin() * 0.24;
                push_gizmo_segment(&mut out, light.position, rim, tint);
            }
        }
        2 => {
            let right = light.direction.cross(Vec3::Y).normalize_or(Vec3::X);
            let up = right.cross(light.direction).normalize_or(Vec3::Y);
            for i in 0..4 {
                let offset = right * ((i as f32 - 1.5) * 0.18) + up * 0.45;
                push_gizmo_segment(
                    &mut out,
                    light.position + offset - light.direction * 0.7,
                    light.position + offset + light.direction * 0.7,
                    tint,
                );
            }
        }
        3 => {
            let right = light.direction.cross(Vec3::Y).normalize_or(Vec3::X);
            let up = right.cross(light.direction).normalize_or(Vec3::Y);
            let half_w = light.width * 0.5;
            let half_h = light.height * 0.5;
            let corners = [
                light.position - right * half_w - up * half_h,
                light.position + right * half_w - up * half_h,
                light.position + right * half_w + up * half_h,
                light.position - right * half_w + up * half_h,
            ];
            for i in 0..4 {
                push_gizmo_segment(&mut out, corners[i], corners[(i + 1) % 4], tint);
            }
            push_gizmo_segment(&mut out, light.position, target_of(&light), tint);
        }
        _ => {
            // Ambient and environment lights are scene-wide; a small ring at
            // their position still gives them a selectable gizmo.
            out.append(
                &geometry::sphere_mesh(0.09, 6)
                    .transformed(Mat4::from_translation(light.position), tint),
            );
            for i in 0..12 {
                let a = std::f32::consts::TAU * i as f32 / 12.0;
                let b = std::f32::consts::TAU * (i + 1) as f32 / 12.0;
                push_gizmo_segment(
                    &mut out,
                    light.position + Vec3::new(a.cos(), 0.0, a.sin()) * 0.25,
                    light.position + Vec3::new(b.cos(), 0.0, b.sin()) * 0.25,
                    tint,
                );
            }
        }
    }
    out
}

fn target_of(light: &LightData) -> Vec3 {
    light.position + light.direction * 1.25
}

fn eval_light(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    light_gizmo(p)
}

// ---- modifiers -----------------------------------------------------------------

fn eval_transform(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 translate, 1 rotate (degrees), 2 scale, 3 uniform
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let rotate = p.v(1);
    let rotation = glam::Quat::from_euler(
        glam::EulerRot::XYZ,
        rotate.x.to_radians(),
        rotate.y.to_radians(),
        rotate.z.to_radians(),
    );
    let matrix = glam::Mat4::from_scale_rotation_translation(p.v(2) * p.f(3), rotation, p.v(0));
    geometry.transformed(matrix, Vec3::ONE)
}

fn eval_mountain(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 amplitude, 1 frequency, 2 octaves, 3 lacunarity, 4 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    displace_mountain(
        &mut out,
        p.f(0),
        p.f(1),
        p.iv(2).clamp(1, 8) as u32,
        p.f(3),
        p.iv(4).max(0) as u32,
    );
    out
}

fn eval_noise(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 amplitude, 1 frequency, 2 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::displace_vector(&mut out, p.f(0), p.f(1), p.iv(2).max(0) as u32);
    out
}

fn eval_twist(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 angle, 1 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    twist(&mut out, p.f(0), p.ev(1));
    out
}

fn eval_bend(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 angle, 1 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::bend(&mut out, p.f(0), p.ev(1));
    out
}

fn eval_taper(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 end scale, 1 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::taper(&mut out, p.f(0), p.ev(1));
    out
}

fn eval_color(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 colour A, 1 colour B, 2 mode, 3 axis
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    apply_color(&mut out, p.v(0), p.v(1), p.ev(2) == 0, p.ev(3));
    out
}

fn eval_normal(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 mode (0 recalculate, 1 reverse)
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    if p.ev(0) == 1 {
        out.normals.iter_mut().for_each(|normal| *normal = -*normal);
    } else {
        out.compute_normals();
    }
    out
}

fn eval_triangulate(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::triangulate(geometry)
}

fn eval_subdivide(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 iterations, 1 smooth
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::subdivide(&mut out, p.iv(0).max(1) as u32);
    if p.bv(1) {
        out.compute_normals();
    } else {
        geometry::faceted(&mut out);
    }
    out
}

fn eval_smooth(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 iterations, 1 strength
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    geometry::smooth(&mut out, p.iv(0).max(1) as u32, p.f(1));
    out
}

fn eval_mirror(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 axis, 1 offset, 2 merge
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let reflected = geometry.reflected(p.ev(0), p.f(1));
    if p.bv(2) {
        Geometry::merged(&[geometry, &reflected])
    } else {
        reflected
    }
}

fn eval_attribute(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 mode (0 constant, 1 random), 1 value, 2 min, 3 max, 4 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = geometry.clone();
    let value = p.f(1);
    let (min, max) = (p.f(2), p.f(3));
    let seed = p.iv(4).max(0) as u32;
    for (i, pscale) in out.pscale.iter_mut().enumerate() {
        if p.ev(0) == 1 {
            let t = ((i as f32 * 12.9898 + seed as f32 * 78.233).sin() * 43_758.547)
                .fract()
                .abs();
            *pscale = min + (max - min) * t;
        } else {
            *pscale = value;
        }
    }
    out
}

// ---- combiners -----------------------------------------------------------------

fn eval_merge(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 inputs
    let count = p.iv(0).clamp(1, 8) as usize;
    let parts: Vec<&Geometry> = (0..count).filter_map(|index| slot(inputs, index)).collect();
    if parts.is_empty() {
        crate::cook::report_current("Merge: connect at least one input.");
        Geometry::new()
    } else if parts.len() > 1 && parts.iter().all(|part| part.heightfield.is_some()) {
        crate::heightfield::merge_layers(&parts).unwrap_or_else(|| Geometry::merged(&parts))
    } else {
        Geometry::merged(&parts)
    }
}

fn eval_copy(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 align to normal, 1 scale by pscale, 2 scale
    copy_to_points(slot(inputs, 0), slot(inputs, 1), p.bv(0), p.bv(1), p.f(2))
}

fn eval_scatter(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 count, 1 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::scatter(geometry, p.iv(0).max(1) as usize, p.iv(1).max(0) as u32)
}

fn eval_switch(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 inputs, 1 index (Select By and Expression are resolved by the graph)
    let count = p.iv(0).clamp(1, 8) as usize;
    let index = clamp_index(p.iv(1), count);
    match slot(inputs, index) {
        Some(geometry) => geometry.clone(),
        None => {
            crate::cook::report_current(format!("Switch: input {} is not connected.", index + 1));
            Geometry::new()
        }
    }
}

fn eval_null(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    match primary(inputs) {
        Some(geometry) => geometry.clone(),
        None => {
            crate::cook::report_current("Null: input is not connected.");
            Geometry::new()
        }
    }
}

fn eval_blast(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 center, 1 size, 2 invert
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::blast(geometry, p.v(0), p.v(1), p.bv(2))
}

fn eval_sweep(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 sides, 2 caps
    let Some(path) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::sweep(path, p.f(0), p.iv(1).max(3) as u32, p.bv(2))
}

fn eval_extrude(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    geometry::extrude(geometry, p.f(0))
}

fn parse_control_points(text: &str) -> Vec<glam::Vec3> {
    let mut points = Vec::new();
    for chunk in text.split(|c| c == ';' || c == '\n') {
        let numbers: Vec<f32> = chunk
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.parse::<f32>().ok())
            .collect();
        for triple in numbers.chunks_exact(3) {
            points.push(glam::Vec3::new(triple[0], triple[1], triple[2]));
        }
    }
    points
}

fn eval_curve(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 points, 1 closed, 2 type, 3 order, 4 divisions
    let controls = parse_control_points(p.string(0));
    match p.ev(2) {
        0 => crate::geometry_types::curve_geometry(
            "nurbs",
            &controls,
            p.iv(3).max(2) as usize,
            p.bv(1),
            p.iv(4).max(4) as usize,
        ),
        1 => crate::geometry_types::curve_geometry(
            "bezier",
            &controls,
            p.iv(3).max(2) as usize,
            p.bv(1),
            p.iv(4).max(4) as usize,
        ),
        _ => sop_ops::curve(p.string(0), p.bv(1)),
    }
}

fn eval_convert(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(input) = primary(inputs) else {
        return Geometry::new();
    };
    crate::geometry_types::convert_curves(input, p.ev(0) == 0)
}

fn eval_iso_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(input) = primary(inputs) else {
        return Geometry::new();
    };
    crate::geometry_types::iso_surface(input, p.string(0), p.f(1))
}

fn eval_pack(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(input) = primary(inputs) else {
        return Geometry::new();
    };
    crate::geometry_types::pack_geometry_instances(
        input,
        p.string(0),
        p.v(1),
        p.v(2),
        p.v(3),
        p.iv(4).max(1) as usize,
    )
}

fn eval_unpack(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    let Some(input) = primary(inputs) else {
        return Geometry::new();
    };
    crate::geometry_types::unpack_geometry(input)
}

fn eval_packed_transform(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(input) = primary(inputs) else {
        return Geometry::new();
    };
    crate::geometry_types::transform_packed(input, p.iv(0).max(0) as usize, p.v(1), p.v(2), p.v(3))
}

fn eval_revolve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 segments, 1 angle
    let Some(profile) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::revolve(profile, p.iv(0).max(3) as u32, p.f(1))
}

fn eval_loft(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 points per span
    sop_ops::loft(slot(inputs, 0), slot(inputs, 1), p.iv(0).max(2) as u32)
}

fn eval_skin(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 inputs, 1 points per span
    sop_ops::skin(inputs, p.iv(0).clamp(2, 8) as usize, p.iv(1).max(2) as u32)
}

fn parse_weights_text(text: &str) -> Result<Option<Vec<f32>>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut weights = Vec::new();
    for part in trimmed.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        if part.is_empty() {
            continue;
        }
        let value: f32 = part
            .parse()
            .map_err(|_| format!("`{part}` is not a number; enter comma separated weights"))?;
        weights.push(value);
    }
    if weights.is_empty() {
        Ok(None)
    } else {
        Ok(Some(weights))
    }
}

fn controls_from_input(inputs: &[Option<&Geometry>], fallback: &str) -> Vec<Vec3> {
    if let Some(geometry) = primary(inputs)
        && geometry.point_count() >= 2
    {
        return geometry.positions.clone();
    }
    parse_control_points(fallback)
}

fn eval_nurbs_curve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 Points, 1 Order, 2 Closed, 3 Weights, 4 Tolerance
    let controls = controls_from_input(inputs, p.string(0));
    if controls.len() < 2 {
        crate::cook::report_current(
            "NURBS Curve: needs at least 2 control points. Enter them in Points or connect a point source.",
        );
        return Geometry::new();
    }
    let weights = match parse_weights_text(p.string(3)) {
        Ok(weights) => weights,
        Err(error) => {
            crate::cook::report_current(format!("NURBS Curve: Weights: {error}."));
            return Geometry::new();
        }
    };
    let degree = (p.iv(1).clamp(2, 4) - 1) as u32;
    match crate::nurbs::SurfacePrim::curve(
        "nurbs",
        &controls,
        weights.as_deref(),
        degree,
        p.bv(2),
        p.f(4),
    ) {
        Ok(prim) => crate::nurbs::curve_to_geometry(&prim),
        Err(error) => {
            crate::cook::report_current(format!("NURBS Curve: {error}."));
            Geometry::new()
        }
    }
}

fn eval_nurbs_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 Rows, 1 Columns, 2 Order U, 3 Order V, 4 Closed U, 5 Closed V,
    // 6 Weights, 7 Tolerance
    let columns = p.iv(1).clamp(2, 10) as usize;
    let (rows, grid) = if let Some(geometry) = primary(inputs)
        && geometry.point_count() >= 4
    {
        if geometry.point_count() % columns != 0 {
            crate::cook::report_current(format!(
                "NURBS Surface: input has {} points, which is not a multiple of Columns {columns}.",
                geometry.point_count()
            ));
            return Geometry::new();
        }
        let rows = geometry.point_count() / columns;
        (rows, geometry.positions.clone())
    } else {
        let rows = p.iv(0).clamp(2, 10) as usize;
        let mut grid = Vec::with_capacity(rows * columns);
        for iu in 0..rows {
            let fu = if rows > 1 {
                iu as f32 / (rows - 1) as f32 * 2.0 - 1.0
            } else {
                0.0
            };
            for iv in 0..columns {
                let fv = if columns > 1 {
                    iv as f32 / (columns - 1) as f32 * 2.0 - 1.0
                } else {
                    0.0
                };
                let x = fu * 1.35;
                let z = fv * 1.35;
                let y = 0.34 * (x * 2.1).sin() * (z * 2.1).cos() + 0.22 * (x * 1.3 + z * 1.5).cos();
                grid.push(Vec3::new(x, y, z));
            }
        }
        (rows, grid)
    };
    if rows < 2 || rows * columns < 4 {
        crate::cook::report_current(
            "NURBS Surface: needs at least 2 rows and 2 columns of control points.",
        );
        return Geometry::new();
    }
    let weights = match parse_weights_text(p.string(6)) {
        Ok(weights) => weights,
        Err(error) => {
            crate::cook::report_current(format!("NURBS Surface: Weights: {error}."));
            return Geometry::new();
        }
    };
    let degree_u = (p.iv(2).clamp(2, 4) - 1) as u32;
    let degree_v = (p.iv(3).clamp(2, 4) - 1) as u32;
    match crate::nurbs::SurfacePrim::surface(
        "nurbs",
        &grid,
        rows,
        columns,
        weights.as_deref(),
        degree_u,
        degree_v,
        p.bv(4),
        p.bv(5),
        p.f(7),
    ) {
        Ok(prim) => crate::nurbs::surface_to_geometry(&prim),
        Err(error) => {
            crate::cook::report_current(format!("NURBS Surface: {error}."));
            Geometry::new()
        }
    }
}

fn eval_bezier_curve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 Points, 1 Degree, 2 Closed, 3 Weights, 4 Tolerance
    let controls = controls_from_input(inputs, p.string(0));
    if controls.len() < 2 {
        crate::cook::report_current(
            "Bezier Curve: needs at least 2 control points. Enter them in Points or connect a point source.",
        );
        return Geometry::new();
    }
    let weights = match parse_weights_text(p.string(3)) {
        Ok(weights) => weights,
        Err(error) => {
            crate::cook::report_current(format!("Bezier Curve: Weights: {error}."));
            return Geometry::new();
        }
    };
    match crate::nurbs::SurfacePrim::curve(
        "bezier",
        &controls,
        weights.as_deref(),
        p.iv(1).clamp(1, 3) as u32,
        p.bv(2),
        p.f(4),
    ) {
        Ok(prim) => crate::nurbs::curve_to_geometry(&prim),
        Err(error) => {
            crate::cook::report_current(format!("Bezier Curve: {error}."));
            Geometry::new()
        }
    }
}

fn eval_bezier_patch(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 Rows, 1 Columns, 2 Degree U, 3 Degree V, 4 Closed U, 5 Closed V,
    // 6 Weights, 7 Tolerance
    let columns = p.iv(1).clamp(2, 10) as usize;
    let (rows, grid) = if let Some(geometry) = primary(inputs)
        && geometry.point_count() >= 4
    {
        if geometry.point_count() % columns != 0 {
            crate::cook::report_current(format!(
                "Bezier Patch: input has {} points, which is not a multiple of Columns {columns}.",
                geometry.point_count()
            ));
            return Geometry::new();
        }
        (geometry.point_count() / columns, geometry.positions.clone())
    } else {
        let rows = p.iv(0).clamp(2, 10) as usize;
        let mut grid = Vec::with_capacity(rows * columns);
        for iu in 0..rows {
            let fu = if rows > 1 {
                iu as f32 / (rows - 1) as f32 * 2.0 - 1.0
            } else {
                0.0
            };
            for iv in 0..columns {
                let fv = if columns > 1 {
                    iv as f32 / (columns - 1) as f32 * 2.0 - 1.0
                } else {
                    0.0
                };
                let x = fu * 1.25;
                let z = fv * 1.25;
                let y = 0.55 * (1.0 - (z / 1.25) * (z / 1.25)) + 0.15 * x;
                grid.push(Vec3::new(x, y, z));
            }
        }
        (rows, grid)
    };
    if rows < 2 || rows * columns < 4 {
        crate::cook::report_current(
            "Bezier Patch: needs at least 2 rows and 2 columns of control points.",
        );
        return Geometry::new();
    }
    let weights = match parse_weights_text(p.string(6)) {
        Ok(weights) => weights,
        Err(error) => {
            crate::cook::report_current(format!("Bezier Patch: Weights: {error}."));
            return Geometry::new();
        }
    };
    match crate::nurbs::SurfacePrim::surface(
        "bezier",
        &grid,
        rows,
        columns,
        weights.as_deref(),
        p.iv(2).clamp(1, 3) as u32,
        p.iv(3).clamp(1, 3) as u32,
        p.bv(4),
        p.bv(5),
        p.f(7),
    ) {
        Ok(prim) => crate::nurbs::surface_to_geometry(&prim),
        Err(error) => {
            crate::cook::report_current(format!("Bezier Patch: {error}."));
            Geometry::new()
        }
    }
}

fn eval_convert_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 Mode (NURBS, Bezier, Polygon), 1 Tolerance
    let Some(input) = primary(inputs) else {
        crate::cook::report_current(
            "Convert Surface: input is not connected. Connect a NURBS or Bezier SOP.",
        );
        return Geometry::new();
    };
    match crate::nurbs::convert_surfaces(input, p.ev(0), p.f(1)) {
        Ok((geometry, _note)) => geometry,
        Err(error) => {
            crate::cook::report_current(format!("Convert Surface: {error}"));
            Geometry::new()
        }
    }
}

fn default_revolve_profile() -> Vec<Vec3> {
    [
        (0.54, -1.20),
        (0.62, -1.10),
        (0.74, -0.62),
        (0.50, -0.05),
        (0.30, 0.38),
        (0.40, 0.86),
        (0.56, 1.04),
        (0.58, 1.18),
    ]
    .into_iter()
    .map(|(x, y)| Vec3::new(x, y, 0.0))
    .collect()
}

fn eval_surface_revolve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 Axis (X, Y, Z), 1 Angle, 2 Tolerance
    let profile = match primary(inputs) {
        Some(geometry) => crate::nurbs::profile_points(geometry),
        None => default_revolve_profile(),
    };
    if profile.len() < 2 {
        crate::cook::report_current(
            "Surface of Revolution: the profile needs at least 2 points. Connect a curve or point source.",
        );
        return Geometry::new();
    }
    match crate::nurbs::revolve_surface(&profile, p.ev(0), p.f(1), p.f(2)) {
        Ok(prim) => crate::nurbs::surface_to_geometry(&prim),
        Err(error) => {
            crate::cook::report_current(format!("Surface of Revolution: {error}"));
            Geometry::new()
        }
    }
}

fn eval_skin_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 Inputs, 1 Closed, 2 Degree, 3 Tolerance
    let slots = p.iv(0).clamp(2, 8) as usize;
    let mut rows: Vec<Vec<Vec3>> = Vec::new();
    let mut connected = 0usize;
    for index in 0..slots {
        if let Some(geometry) = slot(inputs, index) {
            connected += 1;
            let points = crate::nurbs::profile_points(geometry);
            if points.len() >= 2 {
                rows.push(points);
            }
        }
    }
    if connected == 0 {
        rows = default_skin_rows();
    } else if rows.len() < 2 {
        crate::cook::report_current(
            "Skin Loft: connect at least 2 curves or point rows with 2 or more points each.",
        );
        return Geometry::new();
    }
    match crate::nurbs::skin_surface(&rows, p.bv(1), p.iv(2).clamp(1, 3) as u32, p.f(3)) {
        Ok(prim) => crate::nurbs::surface_to_geometry(&prim),
        Err(error) => {
            crate::cook::report_current(format!("Skin Loft: {error}"));
            Geometry::new()
        }
    }
}

fn default_skin_rows() -> Vec<Vec<Vec3>> {
    let spans = [
        (-1.25f32, 0.0f32, 0.0f32, 0.35f32),
        (-1.1, 0.52, 0.12, 0.45),
        (-1.15, 1.04, 0.02, 0.32),
    ];
    spans
        .iter()
        .map(|(_, y, bulge, depth)| {
            (-3..=3)
                .map(|i| {
                    let t = i as f32 / 3.0;
                    let x = t * 1.25;
                    let z = bulge - depth * t * t;
                    Vec3::new(x, *y + 0.12 * (t * 2.4).sin(), z)
                })
                .collect()
        })
        .collect()
}

fn eval_join(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    let (Some(first), Some(second)) = (slot(inputs, 0), slot(inputs, 1)) else {
        return slot(inputs, 0)
            .or_else(|| slot(inputs, 1))
            .cloned()
            .unwrap_or_default();
    };
    sop_ops::join(first, second)
}

fn eval_ends(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 close
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::ends(geometry, p.bv(0))
}

fn eval_bbox(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 padding
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::bbox(geometry, p.f(0))
}

fn eval_bound(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 shape, 1 padding
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::bound(geometry, p.ev(0), p.f(1))
}

fn eval_align(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 axis, 1 mode
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::align(geometry, p.ev(0), p.ev(1))
}

fn eval_facet(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::facet(geometry)
}

fn eval_edge_cusp(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 angle
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::edge_cusp(geometry, p.f(0))
}

fn eval_refine(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 iterations
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::refine(geometry, p.iv(0))
}

fn eval_debride(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::debride(geometry, p.f(0))
}

fn eval_poly_fill(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 mode, 2 keep original, 3 reverse
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_polyedit::poly_fill(geometry, p.string(0), p.ev(1), p.bv(2), p.bv(3))
}

fn eval_poly_wire(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 radius, 1 sides
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::poly_wire(geometry, p.f(0), p.iv(1).max(3) as u32)
}

fn eval_hole(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 face list
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::hole(geometry, p.string(0))
}

fn eval_wave(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 axis, 1 amplitude, 2 frequency, 3 phase
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::wave(geometry, p.ev(0), p.f(1), p.f(2), p.f(3))
}

fn eval_magnet(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 center, 1 radius, 2 translate, 3 falloff
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::magnet(geometry, p.v(0), p.f(1), p.v(2), p.f(3))
}

fn eval_edge_collapse(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 distance
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::edge_collapse(geometry, p.f(0))
}

fn eval_uv_project_v2(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::uv_project_with(
        geometry,
        p.string(9),
        p.ev(1),
        p.ev(0),
        p.v(2),
        Vec2::new(p.f(3), p.f(4)),
        p.f(5),
        p.v(6),
        p.v(7),
        p.f(8),
        p.bv(10),
        p.f(11),
        p.string(12),
        p.f(13),
    )
}

fn eval_uv_transform(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1-2 offset, 3-4 scale, 5 rotate, 6-7 pivot
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::uv_transform(
        geometry,
        p.string(0),
        Vec2::new(p.f(1), p.f(2)),
        Vec2::new(p.f(3), p.f(4)),
        p.f(5),
        Vec2::new(p.f(6), p.f(7)),
    )
}

fn eval_uv_flatten(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 axis, 2 scale u, 3 scale v, 4 rotate, 5 seam group, 6 iterations
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let name = p.string(0);
    let out = crate::sop_uv::uv_flatten(geometry, name, p.string(5), p.iv(6));
    let scale = Vec2::new(p.f(2), p.f(3));
    if (scale.x - 1.0).abs() > 1e-4 || (scale.y - 1.0).abs() > 1e-4 || p.f(4).abs() > 1e-4 {
        crate::sop_ops::uv_transform(&out, name, Vec2::ZERO, scale, p.f(4), Vec2::splat(0.5))
    } else {
        out
    }
}

fn eval_attribute_create(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 name, 1 type, 2 float value, 3 vector value, 4 class, 5 text, 6 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = crate::sop_attr::attribute_create(
        geometry,
        p.string(0),
        p.ev(1),
        p.f(2),
        p.v(3),
        p.ev(4),
        p.string(5),
        p.string(6),
    );
    let description = p.string(7);
    if !description.trim().is_empty() {
        let name = p.string(0).trim();
        let table = match p.ev(4) {
            1 => &mut out.prim_attributes,
            2 => &mut out.detail_attributes,
            3 => &mut out.vertex_attributes,
            _ => &mut out.attributes,
        };
        table.set_description(name, description);
    }
    out
}

/// Geometry Data: edit the shared `GeoModel` and write it back through the
/// primitive library, keeping the shared handle for the next model-aware SOP.
fn eval_geo_data(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return geo_data_fail("input is not connected.");
    };
    let mut shared = geometry
        .shared_model()
        .unwrap_or_else(|| std::sync::Arc::new(crate::geodata::GeoModel::from_geometry(geometry)));
    if let Err(error) = apply_geo_data(std::sync::Arc::make_mut(&mut shared), p) {
        return geo_data_fail(&error);
    }
    let info = shared.info_attribute();
    match shared.to_geometry_arc(&crate::geodata::PrimitiveLib::builtin()) {
        Ok(mut out) => {
            out.detail_attributes.set_string("model_info", 1, 0, info);
            out
        }
        Err(error) => geo_data_fail(&error),
    }
}

fn geo_data_fail(message: &str) -> Geometry {
    crate::cook::report_current(format!("Geometry Data: {message}"));
    Geometry::new()
}

fn geo_data_class(index: usize) -> crate::geodata::AttrClass {
    match index {
        1 => crate::geodata::AttrClass::Vertex,
        2 => crate::geodata::AttrClass::Prim,
        3 => crate::geodata::AttrClass::Detail,
        _ => crate::geodata::AttrClass::Point,
    }
}

fn geo_data_group_class(
    class: crate::geodata::AttrClass,
) -> Result<crate::geodata::GroupClass, String> {
    match class {
        crate::geodata::AttrClass::Point => Ok(crate::geodata::GroupClass::Point),
        crate::geodata::AttrClass::Vertex => Ok(crate::geodata::GroupClass::Vertex),
        crate::geodata::AttrClass::Prim => Ok(crate::geodata::GroupClass::Prim),
        crate::geodata::AttrClass::Detail => Err(
            "groups live on points, vertices and primitives; detail is not a group class"
                .to_string(),
        ),
    }
}

fn geo_data_type(index: usize) -> crate::geodata::AttrType {
    use crate::geodata::AttrType;
    match index {
        1 => AttrType::Vector,
        2 => AttrType::Int,
        3 => AttrType::String,
        4 => AttrType::Dict,
        5 => AttrType::FloatArray,
        6 => AttrType::VectorArray,
        7 => AttrType::StringArray,
        _ => AttrType::Float,
    }
}

fn apply_geo_data(model: &mut crate::geodata::GeoModel, p: &Values) -> Result<(), String> {
    use crate::geodata::{AttrValue, GroupClass};
    let operation = p.ev(0);
    let class = geo_data_class(p.ev(1));
    let name = p.string(2).trim();
    if name.is_empty() {
        return Err("the name is empty.".to_string());
    }
    match operation {
        0 => {
            // Add Attribute: define with a typed default, then optionally set
            // one typed value on the rows matched by Pattern.
            let ty = geo_data_type(p.ev(3));
            let default = AttrValue::from_text(ty, p.string(4))
                .map_err(|error| format!("default value: {error}"))?;
            let rows = model.rows(class);
            model
                .attrs_mut(class)
                .define(name, ty, Some(default.clone()), rows, "")?;
            let value_text = p.string(6);
            if !value_text.trim().is_empty() {
                let value = AttrValue::from_text(ty, value_text)
                    .map_err(|error| format!("value: {error}"))?;
                let pattern = p.string(5);
                let selected: Vec<u32> = if pattern.trim().is_empty() {
                    (0..rows as u32).collect()
                } else {
                    crate::attributes::parse_group(pattern.trim(), rows)
                };
                if rows > 0 && selected.is_empty() {
                    return Err(format!(
                        "pattern `{}` matched no {} rows.",
                        pattern.trim(),
                        class.label()
                    ));
                }
                model.attrs_mut(class).set_all(name, &selected, value)?;
            }
            Ok(())
        }
        1 | 2 => {
            let group_class = geo_data_group_class(class)?;
            let pattern = p.string(5).trim();
            if pattern.is_empty() {
                return Err(
                    "a group pattern is required, for example 0-5 or a group name.".to_string(),
                );
            }
            let rows = model.rows(class);
            let selected = crate::attributes::parse_group(pattern, rows);
            if rows > 0 && selected.is_empty() {
                return Err(format!(
                    "pattern `{pattern}` matched no {} rows.",
                    class.label()
                ));
            }
            if operation == 1 {
                model.group_add_many(group_class, name, &selected)?;
            } else {
                if model.group_members(group_class, name).is_none() {
                    return Err(format!(
                        "{} group `{name}` does not exist.",
                        group_class.label()
                    ));
                }
                for member in selected {
                    model.group_remove(group_class, name, member)?;
                }
            }
            Ok(())
        }
        3 => {
            let from = geo_data_group_class(class)?;
            let to = match p.ev(7) {
                1 => GroupClass::Vertex,
                2 => GroupClass::Prim,
                _ => GroupClass::Point,
            };
            model.promote_group(from, to, name, p.string(8))?;
            Ok(())
        }
        _ => Err("unknown operation.".to_string()),
    }
}

fn eval_attribute_randomize(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 name, 1 minimum, 2 maximum, 3 seed
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::attribute_randomize(geometry, p.string(0), p.f(1), p.f(2), p.iv(3))
}

fn eval_connectivity(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::connectivity(geometry, p.string(0))
}

fn eval_group_bounds(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 minimum, 2 maximum, 3 invert
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    sop_ops::group_by_bounds(geometry, p.string(0), p.v(1), p.v(2), p.bv(3))
}

fn eval_group_transfer(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 distance, 2 class (0 Guess, 1 Point, 2 Prim, 3 Vertex, 4 Edge)
    let (Some(target), Some(source)) = (slot(inputs, 0), slot(inputs, 1)) else {
        return slot(inputs, 0).cloned().unwrap_or_default();
    };
    crate::sop_groups::group_transfer(target, source, p.string(0), p.f(1), p.ev(2))
}

fn eval_poly_frame(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 normal name, 1 tangent name, 2 bitangent name, 3 normal source,
    // 4 edge mode, 5 orthogonal
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_polyedit::poly_frame(
        geometry,
        p.string(0),
        p.string(1),
        p.string(2),
        p.ev(3),
        p.ev(4),
        p.bv(5),
    )
}

fn eval_attribute_interpolate(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 attribute, 1 distance
    let (Some(target), Some(source)) = (slot(inputs, 0), slot(inputs, 1)) else {
        return slot(inputs, 0).cloned().unwrap_or_default();
    };
    sop_ops::attribute_interpolate(target, source, p.string(0), p.f(1))
}

fn eval_topology(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_labs::topology(geometry, p.string(0), p.string(1))
}

fn eval_repair(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_labs::repair(geometry, p.f(0), p.bv(1), p.bv(2))
}

fn eval_catmull_clark(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_labs::catmull_clark(geometry, p.iv(0).max(1) as u32, p.string(1))
}

fn eval_spline_primitive(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    const SHAPES: [&str; 7] = [
        "Square", "Circle", "Triangle", "Pentagon", "Grid", "Star", "Line",
    ];
    let shape = SHAPES.get(p.ev(0)).copied().unwrap_or("Square");
    crate::sop_spline::primitive(shape, p.f(1))
}

fn eval_spline_network(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let points = crate::sop_spline::parse_points(p.string(0));
    let curves = crate::sop_spline::parse_curves(p.string(1));
    crate::sop_spline::network(&points, &curves)
}

fn eval_spline_patches(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let divisions = p.iv(0).clamp(2, 16) as usize;
    if p.bv(1) {
        crate::sop_spline::freeze(geometry, divisions)
    } else {
        crate::sop_spline::preview(geometry, divisions)
    }
}

fn eval_curve_edit(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let empty = Geometry::new();
    let geometry = primary(inputs).unwrap_or(&empty);
    let request = crate::sop_curve_tools::Request {
        operation: p.ev(0),
        curve: p.iv(1),
        points: p.string(2),
        closed: p.bv(3),
        segments: p.iv(4),
        first: p.f(5),
        last: p.f(6),
        iterations: p.iv(7),
        strength: p.f(8),
        tolerance: p.f(9),
        length: p.f(10),
        axis: p.ev(11),
        plane: p.f(12),
    };
    crate::sop_curve_tools::apply(geometry, &request)
}

fn eval_subdivision(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    if p.ev(7) == 1 {
        return crate::sop_subdiv::cage(geometry);
    }
    let options = crate::sop_subdiv::Options {
        scheme: if p.ev(0) == 1 {
            crate::sop_subdiv::Scheme::Loop
        } else {
            crate::sop_subdiv::Scheme::CatmullClark
        },
        iterations: p.iv(1).clamp(1, 6) as u32,
        edge_crease_group: p.string(3).to_string(),
        edge_crease_weight: p.f(4),
        vertex_crease_group: p.string(5).to_string(),
        vertex_crease_weight: p.f(6),
        output: if p.ev(2) == 1 {
            crate::sop_subdiv::Output::Limit
        } else {
            crate::sop_subdiv::Output::Subdivided
        },
    };
    crate::sop_subdiv::subdivide(geometry, &options)
}

fn eval_uv_pack(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_labs::uv_pack(
        geometry,
        p.string(0),
        p.f(1),
        p.iv(2).max(0) as u32,
        p.iv(3).max(0) as u32,
    )
}

fn field_input(inputs: &[Option<&Geometry>]) -> Option<crate::heightfield::Heightfield> {
    primary(inputs).and_then(|geometry| geometry.heightfield.clone())
}

fn eval_heightfield(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // A sculpted layer stack replaces the plain noise base and cooks the
    // baked grid with its height attribute and heightfield.
    if !p.string(crate::sculpt::P_SCULPT).trim().is_empty()
        && let Some(doc) = crate::sculpt::SculptDoc::decode(p.string(crate::sculpt::P_SCULPT))
    {
        return doc.to_geometry();
    }
    let size = p.f(0).max(0.01);
    let resolution = p.iv(1).max(1) as u32;
    let mut geometry = crate::sop_labs::heightfield(
        size,
        resolution,
        p.f(2),
        p.f(3),
        p.iv(4).max(1) as u32,
        p.iv(5).max(0) as u32,
        p.bv(6),
    );
    let samples = resolution.min(256) + 1;
    let mut field = crate::heightfield::Heightfield::new(samples, glam::Vec2::splat(size), 1.0);
    field.heights = geometry.positions.iter().map(|point| point.y).collect();
    geometry.heightfield = Some(field);
    geometry
}

fn eval_erode(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_labs::erode(geometry, p.iv(0).max(1) as u32, p.f(1), p.f(2))
}

fn eval_heightfield_noise(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let offset = p.v(9);
    let field = crate::heightfield::noise_field(
        p.iv(1).max(2) as u32,
        glam::Vec2::splat(p.f(2).max(0.001)),
        p.f(3),
        crate::heightfield::NoisePattern::from_index(p.ev(0)),
        p.f(4),
        p.iv(5).max(1) as u32,
        p.f(6),
        p.f(7),
        p.iv(8).max(0) as u32,
        glam::Vec2::new(offset.x, offset.z),
    );
    field.to_geometry(0)
}

fn eval_heightfield_pattern(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let center = p.v(4);
    let field = crate::heightfield::shape_field(
        p.iv(1).max(2) as u32,
        glam::Vec2::splat(p.f(2).max(0.001)),
        p.f(3),
        crate::heightfield::ShapeKind::from_index(p.ev(0)),
        glam::Vec2::new(center.x, center.z),
        p.f(5),
        p.f(6),
        p.f(7),
    );
    field.to_geometry(0)
}

fn eval_heightfield_blur(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    crate::heightfield::blur(&field, p.iv(0).max(1) as u32, p.iv(1).max(1) as u32, p.f(2))
        .to_geometry(0)
}

fn eval_heightfield_adjust(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    crate::heightfield::adjust(
        &field,
        p.f(0),
        p.f(1),
        p.f(2),
        p.f(3),
        p.f(4),
        p.f(5),
        p.f(6),
        p.f(7),
        p.bv(8),
    )
    .to_geometry(0)
}

fn eval_heightfield_mask_slope(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    let mut mask = field.slope_mask();
    if p.bv(1) {
        for value in &mut mask {
            *value = 1.0 - *value;
        }
    }
    field.geometry_with_mask(p.string(0), &mask)
}

fn eval_heightfield_mask_height(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    let mut mask = field.height_mask(p.f(0), p.f(1));
    if p.bv(2) {
        for value in &mut mask {
            *value = 1.0 - *value;
        }
    }
    field.geometry_with_mask(p.string(3), &mask)
}

fn eval_heightfield_mask_curvature(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    let mut mask = field.curvature_mask(p.f(0));
    if p.bv(1) {
        for value in &mut mask {
            *value = 1.0 - *value;
        }
    }
    field.geometry_with_mask(p.string(2), &mask)
}

fn eval_heightfield_hydraulic(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    crate::heightfield::hydraulic_erode(
        &field,
        p.iv(0).max(1) as u32,
        p.iv(1).max(1) as u32,
        p.f(2),
        p.f(3),
        p.f(4),
        p.f(5),
        p.f(6),
        p.f(7),
        p.f(8),
        p.iv(9).max(0) as u32,
    )
    .to_geometry(0)
}

fn eval_heightfield_thermal(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    crate::heightfield::thermal_erode(&field, p.f(0), p.iv(1).max(1) as u32, p.f(2)).to_geometry(0)
}

fn eval_heightfield_slump(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    crate::heightfield::slump(&field, p.f(0), p.iv(1).max(1) as u32, p.f(2)).to_geometry(0)
}

fn eval_heightfield_to_mesh(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(field) = field_input(inputs) else {
        return Geometry::new();
    };
    field.to_geometry(p.iv(0).max(0) as u32)
}

fn eval_scatter_heightfield(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let Some(field) = geometry.heightfield.clone() else {
        return Geometry::new();
    };
    let mask = match p.ev(0) {
        1 => {
            let (low, high) = field.range();
            let span = (high - low).max(1e-6);
            field
                .heights
                .iter()
                .map(|height| ((height - low) / span).clamp(0.0, 1.0))
                .collect()
        }
        2 => field.curvature_mask(4.0),
        3 => match geometry.attributes.floats.get(p.string(7)) {
            Some(values) if values.len() == field.sample_count() => values.clone(),
            _ => return Geometry::new(),
        },
        _ => field.slope_mask(),
    };
    crate::heightfield::scatter_points(
        &field,
        &mask,
        p.f(1),
        p.f(2),
        p.iv(3).max(1) as usize,
        p.f(4),
        p.iv(5).max(0) as u32,
        p.f(6),
    )
}

fn eval_fluid_source(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::fluid::source_geometry(p)
}

fn eval_fluid_solve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let source = primary(inputs).and_then(|geometry| geometry.fluid_source.clone());
    let config = crate::fluid::FluidConfig::from_values(p);
    let cache = p.string(13);
    let resume = p.bv(14);
    let write = p.bv(15);
    match crate::fluid::cook(&config, source.as_ref(), p.f(0), cache, resume, write) {
        Ok(result) => {
            crate::fluid::solve_geometry(&result.state, result.resumed_from, result.stepped)
        }
        Err(_) => Geometry::new(),
    }
}

fn eval_fluid_to_points(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::fluid::to_points_geometry(primary(inputs), p.f(0), p.bv(1))
}

fn eval_fluid_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::fluid::surface_geometry(primary(inputs), p.iv(0).max(8) as u32, p.f(1), p.f(2))
}

fn eval_cloth_grid(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::cloth::grid_geometry(p)
}

fn eval_cloth_pin(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::cloth::pin_geometry(primary(inputs), p.ev(0), p.string(1))
}

fn eval_cloth_solve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::cloth::solve(inputs, p)
}

fn eval_wind(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::cloth::wind_geometry(p)
}

fn eval_fracture(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sop_fracture::fracture_geometry(primary(inputs), p)
}

fn eval_fracture_points(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::fracture::centroids_geometry(primary(inputs), p)
}

fn eval_fracture_configure(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sop_fracture::configure_geometry(primary(inputs), p)
}

fn eval_rbd_solve(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::rigid::solve(inputs, p)
}

fn eval_collision_ground(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::rigid::ground_geometry(p)
}

fn eval_glue(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::rigid::glue_geometry(primary(inputs), p)
}

fn eval_constraint_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::constraints::constraint_geometry(primary(inputs), p)
}

fn eval_ocean(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sop_labs::ocean(
        p.f(0),
        p.iv(1).max(1) as u32,
        p.f(2),
        p.f(3),
        p.f(4),
        p.f(5),
        p.iv(6).max(0) as u32,
    )
}

fn eval_hair(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_labs::hair(
        geometry,
        p.iv(0).max(1) as u32,
        p.iv(1).max(2) as u32,
        p.f(2),
        p.f(3),
        p.f(4),
        p.f(5),
        p.iv(6).max(0) as u32,
    )
}

fn eval_ripple(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sim::ripple(primary(inputs), p)
}

fn eval_file_cache(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    match crate::cache::file_cache(geometry, p.string(0), p.iv(1), p.iv(2), p.bv(3)) {
        Ok(out) => {
            crate::cache::clear_last_error();
            out
        }
        Err(error) => {
            crate::cache::record_last_error(&error);
            geometry.clone()
        }
    }
}

fn eval_dop_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::dop::evaluate(inputs, p)
}

fn eval_pop_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pop::evaluate(inputs, p)
}

fn eval_fem_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::fem::evaluate(inputs, p)
}

fn eval_vop_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::vop::evaluate(inputs, p)
}

/// A CHOP network makes channels, not geometry: it passes its input straight
/// on. The graph cooks it before any node resolves a parameter, so its
/// channels are ready when an expression reads them.
fn eval_chop_network(inputs: &[Option<&Geometry>], _p: &Values) -> Geometry {
    match primary(inputs) {
        Some(geometry) => geometry.clone(),
        None => Geometry::new(),
    }
}

/// A LOP network describes a stage, not geometry: it passes its input straight
/// on. The cook runs here so the pane always prints a fresh stage.
fn eval_lop_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let _ = crate::lop::cook(p);
    match primary(inputs) {
        Some(geometry) => geometry.clone(),
        None => Geometry::new(),
    }
}

/// A COP network makes a picture, not geometry: it passes its input straight
/// on. The cook runs here so the pane always has a fresh image.
fn eval_cop_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let _ = crate::cop::cook(p);
    match primary(inputs) {
        Some(geometry) => geometry.clone(),
        None => Geometry::new(),
    }
}

/// A material network describes a surface, not geometry: it passes its input
/// straight on. The graph is compiled so a broken material says so at cook time.
fn eval_mat_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let _ = crate::shader::compile(p);
    match primary(inputs) {
        Some(geometry) => geometry.clone(),
        None => Geometry::new(),
    }
}

/// A TOP network schedules work, not geometry: it passes its input straight on
/// and reads its graph so a broken graph says so at cook time.
fn eval_top_network(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let _ = crate::top::Graph::parse(p.string(crate::top::P_GRAPH));
    match primary(inputs) {
        Some(geometry) => geometry.clone(),
        None => Geometry::new(),
    }
}

fn eval_wire(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let colliders: Vec<(Vec3, f32)> = inputs
        .get(1)
        .and_then(|input| *input)
        .map(|geometry| {
            geometry
                .positions
                .iter()
                .enumerate()
                .map(|(index, position)| {
                    let radius = geometry
                        .attributes
                        .floats
                        .get("radius")
                        .and_then(|values| values.get(index))
                        .copied()
                        .or_else(|| geometry.pscale.get(index).copied())
                        .unwrap_or(0.1);
                    (*position, radius)
                })
                .collect()
        })
        .unwrap_or_default();
    crate::sop_labs::wire(
        geometry,
        p.f(0),
        p.iv(1).max(2) as u32,
        p.f(2),
        p.f(3),
        p.iv(4).max(1) as u32,
        p.bv(5),
        p.bv(6),
        p.f(8),
        p.f(9),
        p.f(10),
        p.v(11),
        &colliders,
    )
}

fn eval_bezier_surface(_inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sop_labs::bezier_surface(
        p.f(0),
        p.iv(1).max(1) as u32,
        p.iv(2).max(1) as u32,
        p.f(3),
        p.f(4),
    )
}

fn eval_attribute_convert(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_labs::attribute_convert(
        geometry,
        p.string(0),
        p.ev(1),
        p.ev(2),
        p.string(3),
        p.bv(4),
    )
}

fn eval_volume(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 resolution, 1 blob radius, 2 threshold, 3 source, 4 size,
    // 5 field, 6 voxel size, 7 display.
    if p.ev(3) == 2 {
        let Some(geometry) = primary(inputs) else {
            return Geometry::new();
        };
        return crate::sop_labs::volume(geometry, p.iv(0).max(4) as u32, p.f(1), p.f(2));
    }
    let shape = if p.ev(3) == 1 { "Sphere" } else { "Box" };
    let display = if p.ev(7) == 1 { "Box" } else { "Slice" };
    crate::geometry_types::volume_primitive(
        shape,
        p.v(4),
        p.f(1),
        p.iv(0).max(2) as u32,
        p.f(6),
        p.string(5),
        display,
    )
}

fn eval_mpm(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::softbody::mpm_geometry(inputs, p)
}

fn eval_fem(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::softbody::fem_geometry(inputs, p)
}

fn eval_crowd(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sop_fx::crowd(
        primary(inputs),
        p.f(0),
        p.iv(1).max(1) as u32,
        p.f(2),
        p.v(3),
        p.f(4),
        p.f(5),
        p.iv(6).max(0) as u32,
    )
}

fn eval_rig(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::sop_fx::rig(
        primary(inputs),
        p.iv(0).max(1) as u32,
        p.f(1),
        p.f(2),
        p.v(3),
        p.f(4),
    )
}

fn eval_skeleton(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::rigging::eval_skeleton(primary(inputs), p)
}

fn eval_capture(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::rigging::eval_capture(inputs, p)
}

fn eval_rig_pose(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::rigging::eval_rig_pose(inputs, p)
}

fn eval_point_deform(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::rigging::eval_point_deform(inputs, p)
}

fn eval_apex_rig(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::apex::eval_apex_rig(inputs, p)
}

fn eval_point_cloud(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pointcloud::eval_point_cloud(inputs, p)
}

fn eval_point_cloud_surface(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pointcloud::eval_point_cloud_surface(inputs, p)
}

fn eval_point_cloud_filter(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pointcloud::eval_point_cloud_filter(inputs, p)
}

fn eval_point_cloud_merge(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pointcloud::eval_point_cloud_merge(inputs, p)
}

fn eval_point_cloud_to_points(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pointcloud::eval_point_cloud_to_points(inputs, p)
}

fn eval_attribute_from_point_cloud(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    crate::pointcloud::eval_attribute_from_point_cloud(inputs, p)
}

macro_rules! extra_def {
    ($kind:ident, $label:literal, $category:ident, $params:expr) => {{
        fn eval(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
            crate::sop_extra::run(NodeKind::$kind, inputs, p)
        }
        NodeDef {
            kind: NodeKind::$kind,
            label: $label,
            category: Category::$category,
            params: $params,
            eval,
        }
    }};
}

fn build_defs() -> Vec<NodeDef> {
    vec![
        NodeDef {
            kind: NodeKind::File,
            label: "File",
            category: Category::Generator,
            params: vec![
                text("File", ""),
                choice("Missing File", 0, &["Error", "Empty Geometry"]),
            ],
            eval: eval_file,
        },
        NodeDef {
            kind: NodeKind::Box,
            label: "Box",
            category: Category::Generator,
            params: vec![
                vector("Size", Vec3::new(1.6, 1.6, 1.6)),
                int("Divisions", 1, 1, 64),
            ],
            eval: eval_box,
        },
        NodeDef {
            kind: NodeKind::Sphere,
            label: "Sphere",
            category: Category::Generator,
            params: vec![
                float("Radius", 0.35, 0.01, 20.0),
                int("Subdivisions", 20, 2, 128),
            ],
            eval: eval_sphere,
        },
        NodeDef {
            kind: NodeKind::Grid,
            label: "Grid",
            category: Category::Generator,
            params: vec![vec2("Size", Vec2::new(14.0, 14.0)), int("Rows", 10, 1, 256)],
            eval: eval_grid,
        },
        NodeDef {
            kind: NodeKind::Torus,
            label: "Torus",
            category: Category::Generator,
            params: vec![
                float("Radius", 1.4, 0.05, 20.0),
                float("Tube", 0.45, 0.01, 5.0),
                int("Segments", 64, 3, 256),
                int("Sides", 24, 3, 128),
            ],
            eval: eval_torus,
        },
        NodeDef {
            kind: NodeKind::Tube,
            label: "Tube",
            category: Category::Generator,
            params: vec![
                float("Radius", 0.6, 0.001, 20.0),
                float("Height", 2.0, 0.001, 50.0),
                int("Segments", 48, 3, 256),
                boolean("Caps", true),
            ],
            eval: eval_tube,
        },
        NodeDef {
            kind: NodeKind::Cone,
            label: "Cone",
            category: Category::Generator,
            params: vec![
                float("Radius", 0.7, 0.001, 20.0),
                float("Height", 1.8, 0.001, 50.0),
                int("Segments", 48, 3, 256),
                boolean("Caps", true),
            ],
            eval: eval_cone,
        },
        NodeDef {
            kind: NodeKind::Circle,
            label: "Circle",
            category: Category::Generator,
            params: vec![
                float("Radius", 1.0, 0.001, 20.0),
                int("Segments", 64, 3, 512),
            ],
            eval: eval_circle,
        },
        NodeDef {
            kind: NodeKind::Line,
            label: "Line",
            category: Category::Generator,
            params: vec![float("Length", 6.0, 0.01, 100.0), int("Points", 24, 2, 512)],
            eval: eval_line,
        },
        NodeDef {
            kind: NodeKind::Path,
            label: "Path",
            category: Category::Generator,
            params: vec![
                text("Points", "-2, 0, 0; 0, 1.4, 0; 2, 0, 0"),
                boolean("Smooth", true),
                int("Divisions", 8, 1, 64),
                boolean("Closed", false),
            ],
            eval: eval_path,
        },
        NodeDef {
            kind: NodeKind::AttributeAdjust,
            label: "Attribute Adjust",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                float("Value", 1.0, -100.0, 100.0),
                text("Group", ""),
                choice("Mode", 0, &ATTRIBUTE_ADJUST_MODES),
                vector("Vector value", Vec3::ONE),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
            ],
            eval: eval_attribute_adjust,
        },
        NodeDef {
            kind: NodeKind::GroupCreate,
            label: "Group Create",
            category: Category::Modifier,
            params: vec![
                text("Group", "group1"),
                text("Members", "0-24"),
                choice("Class", 0, &["Point", "Primitive", "Vertex", "Edge"]),
            ],
            eval: eval_group_create,
        },
        NodeDef {
            kind: NodeKind::Resample,
            label: "Resample",
            category: Category::Modifier,
            params: vec![int("Points", 32, 2, 512)],
            eval: eval_resample,
        },
        NodeDef {
            kind: NodeKind::Carve,
            label: "Carve",
            category: Category::Modifier,
            params: vec![float("First", 0.0, 0.0, 1.0), float("Last", 1.0, 0.0, 1.0)],
            eval: eval_carve,
        },
        NodeDef {
            kind: NodeKind::Reverse,
            label: "Reverse",
            category: Category::Modifier,
            params: vec![],
            eval: eval_reverse,
        },
        NodeDef {
            kind: NodeKind::Peak,
            label: "Peak",
            category: Category::Modifier,
            params: vec![float("Distance", 0.1, -10.0, 10.0)],
            eval: eval_peak,
        },
        NodeDef {
            kind: NodeKind::CopyAndTransform,
            label: "Copy and Transform",
            category: Category::Modifier,
            params: vec![
                int("Copies", 3, 1, 64),
                vector("Translate", Vec3::new(2.0, 0.0, 0.0)),
                vector("Rotate", Vec3::ZERO),
                float("Scale step", 1.0, 0.1, 2.0),
            ],
            eval: eval_copy_and_transform,
        },
        NodeDef {
            kind: NodeKind::UvProject,
            label: "UV Project",
            category: Category::Modifier,
            params: vec![
                choice("Axis", 1, &AXES),
                choice("Projection", 0, &UV_PROJECTION_MODES),
                vector("Center", Vec3::ZERO),
                float("Scale U", 1.0, 0.001, 100.0),
                float("Scale V", 1.0, 0.001, 100.0),
                float("Rotate", 0.0, -360.0, 360.0),
                vector("Camera position", Vec3::new(0.0, 0.0, 5.0)),
                vector("Camera target", Vec3::ZERO),
                float("Camera FOV", 45.0, 1.0, 170.0),
                text("UV Attribute", "uv"),
                boolean("Cut seam", true),
                float("Seam angle", 180.0, -180.0, 180.0),
                text("Seam group", "seams"),
                float("Seam cutoff", 45.0, 0.0, 180.0),
            ],
            eval: eval_uv_project_v2,
        },
        NodeDef {
            kind: NodeKind::Delete,
            label: "Delete",
            category: Category::Modifier,
            params: vec![text("Group", "")],
            eval: eval_delete,
        },
        NodeDef {
            kind: NodeKind::Fuse,
            label: "Fuse",
            category: Category::Modifier,
            params: vec![float("Distance", 0.0001, 0.0, 1.0)],
            eval: eval_fuse,
        },
        NodeDef {
            kind: NodeKind::AttributeWrangle,
            label: "Attribute Wrangle",
            category: Category::Modifier,
            params: vec![
                text("VEXpression", "@height = @P.y + 1;"),
                choice(
                    "Run Over",
                    0,
                    &["Points", "Primitives", "Vertices", "Detail"],
                ),
            ],
            eval: eval_attribute_wrangle,
        },
        NodeDef {
            kind: NodeKind::Cvex,
            label: "CVEX",
            category: Category::Modifier,
            params: vec![
                text("VEXpression", crate::cvex::DEFAULT_SNIPPET),
                choice("Run Over", 0, &["Points", "Surface"]),
            ],
            eval: eval_cvex,
        },
        NodeDef {
            kind: NodeKind::CvexFur,
            label: "Fur CVEX",
            category: Category::Modifier,
            params: vec![
                text("VEXpression", crate::cvex::DEFAULT_FUR_SNIPPET),
                choice("Context", 0, &["Point", "Curve"]),
                text("CVEX function", "cvex_begin"),
                text("Group", ""),
                boolean("Preserve Length", true),
                int("Seed", 1, 0, 9999),
            ],
            eval: eval_cvex_fur,
        },
        NodeDef {
            kind: NodeKind::PythonSop,
            label: "Python",
            category: Category::Modifier,
            params: vec![
                text(
                    "Python",
                    "geo = hou.pwd().geometry()
for point in geo.points():
    p = point.position()
    point.setPosition((p[0], p[1] + 1.0, p[2]))
",
                ),
                choice(
                    "Run over",
                    0,
                    &["Detail", "Primitives", "Points", "Vertices", "Numbers"],
                ),
                int("Number of iterations", 1, 1, 1000),
                boolean("Merge", true),
            ],
            eval: eval_python_sop,
        },
        NodeDef {
            kind: NodeKind::FileCache,
            label: "File Cache",
            category: Category::Modifier,
            params: vec![
                text("Cache path", "stream_cache"),
                int("Frame", 1, 0, 10000),
                int("Retime", 0, -1000, 1000),
                boolean("Write", true),
            ],
            eval: eval_file_cache,
        },
        NodeDef {
            kind: NodeKind::DopNetwork,
            label: "DOP Network",
            category: Category::Modifier,
            params: vec![
                text("Object name", "sim"),
                choice("Objects", 0, &["Rigid", "Wire", "Ripple", "Static"]),
                float("Mass", 1.0, 0.001, 1000.0),
                float("Lifetime", 0.0, 0.0, 600.0),
                float("Radius", 0.5, 0.0, 100.0),
                float("FPS", 24.0, 1.0, 240.0),
                boolean("Gravity", true),
                vector("Gravity force", Vec3::new(0.0, -9.8, 0.0)),
                boolean("Wind", false),
                vector("Wind force", Vec3::ZERO),
                float("Drag", 0.0, 0.0, 20.0),
                boolean("Ripple", false),
                float("Ripple speed", 4.0, 0.1, 30.0),
                float("Ripple damping", 0.985, 0.8, 1.0),
                float("Ripple amplitude", 1.0, 0.0, 10.0),
                int("Ripple resolution", 64, 16, 256),
                float("Ripple size", 4.0, 0.5, 20.0),
                boolean("Wire", false),
                int("Wire segments", 16, 2, 256),
                float("Wire stiffness", 0.8, 0.0, 1.0),
                float("Wire elasticity", 0.8, 0.0, 1.0),
                float("Wire plasticity", 0.0, 0.0, 1.0),
                int("Wire iterations", 8, 1, 32),
                boolean("Rigid body", true),
                float("Restitution", 0.2, 0.0, 0.95),
                float("Friction", 0.6, 0.0, 1.0),
                float("Floor", 0.0, -100.0, 100.0),
                int("Iterations", 4, 1, 32),
                boolean("Spawn", false),
                int("Spawn frame", 5, 1, 10000),
                int("Spawn count", 1, 1, 64),
                vector("Spawn position", Vec3::new(0.0, 4.0, 0.0)),
                float("Spawn radius", 0.3, 0.01, 20.0),
                float("Spawn mass", 1.0, 0.001, 1000.0),
                float("Spawn lifetime", 0.0, 0.0, 600.0),
                boolean("Lifetime", false),
                float("Lifetime rate", 1.0, 0.0, 10.0),
                text("Cache path", "stream_dop"),
                boolean("Resume", false),
                boolean("Write", false),
                int("Frame", 1, 1, 100000),
                boolean("VEX microsolver", false),
                text("VEXpression", "@force += {0, 9.5, 0}; @v.x += 0.4;"),
                choice("VEX run over", 0, &["Points", "Primitives", "Volumes"]),
                choice(
                    "VEX group",
                    0,
                    &["All", "Rigid", "Wire", "Ripple", "Static"],
                ),
            ],
            eval: eval_dop_network,
        },
        NodeDef {
            kind: NodeKind::PopNetwork,
            label: "POP Network",
            category: Category::Modifier,
            params: vec![
                text("Name", "pop"),
                float("FPS", 24.0, 1.0, 240.0),
                boolean("Birth", true),
                float("Birth rate", 24.0, 0.0, 100000.0),
                float("Birth life", 1.0, 0.01, 600.0),
                float("Life variance", 0.0, 0.0, 1.0),
                choice("Birth from", 0, &["Surface", "Volume"]),
                choice("Birth group", 0, &["Group 0", "Group 1", "Alternate"]),
                float("Particle radius", 0.05, 0.001, 100.0),
                boolean("Emit velocity", true),
                choice("Emit mode", 0, &["Normal", "Cone", "Inherit"]),
                float("Emit speed", 2.0, -100.0, 100.0),
                float("Cone angle", 30.0, 0.0, 180.0),
                boolean("Force", true),
                vector("Gravity", Vec3::new(0.0, -9.8, 0.0)),
                vector("Wind", Vec3::ZERO),
                float("Drag", 0.0, 0.0, 20.0),
                choice("Force group", 0, &["All", "Group 0", "Group 1"]),
                boolean("Collision", false),
                choice("Collision mode", 0, &["Kill", "Slide"]),
                float("Bounce", 0.2, 0.0, 0.95),
                float("Friction", 0.5, 0.0, 1.0),
                choice("Collision group", 0, &["All", "Group 0", "Group 1"]),
                boolean("Age", true),
                boolean("Kill at end of life", true),
                choice("Age group", 0, &["All", "Group 0", "Group 1"]),
                boolean("Group", false),
                choice("Group from", 0, &["All", "Group 0", "Group 1"]),
                int("Group to", 1, 0, 1),
                text("Cache path", "stream_pop"),
                boolean("Resume", false),
                boolean("Write", false),
                int("Frame", 1, 1, 100000),
                boolean("Wrangle", false),
                text("VEXpression", "@P.y += 0.5; @v = @v * 0.96;"),
                choice("Wrangle group", 0, &["All", "Group 0", "Group 1"]),
                boolean("VOP network", false),
                text("VOP graph", &crate::pop_vop::default_graph_text()),
                choice("VOP group", 0, &["All", "Group 0", "Group 1"]),
                boolean("POP Source", false),
                float("Source rate", 20.0, 0.0, 100000.0),
                float("Source impulse", 2.5, -100.0, 100.0),
                float("Source life", 1.5, 0.01, 600.0),
                float("Source variance", 0.2, 0.0, 1.0),
                int("Source seed", 1, 0, 9999),
                choice("Source group", 0, &["All", "Group 0", "Group 1"]),
                float("Wind noise", 0.0, 0.0, 100.0),
                float("Wind noise scale", 0.8, 0.001, 20.0),
                int("Wind seed", 3, 0, 9999),
                float("Vortex", 0.0, -100.0, 100.0),
                vector("Vortex axis", Vec3::Y),
                vector("Vortex center", Vec3::ZERO),
                boolean("POP Attractor", false),
                float("Attractor strength", 4.0, -100.0, 100.0),
                float("Attractor falloff", 0.35, 0.0, 100.0),
                float("Attractor kill radius", 0.0, 0.0, 100.0),
                choice("Attractor group", 0, &["All", "Group 0", "Group 1"]),
                boolean("Collision ground", false),
                float("Ground height", 0.0, -100.0, 100.0),
                boolean("Stick on hit", false),
                boolean("POP Replicate", false),
                int("Replicate count", 2, 1, 16),
                vector("Replicate offset", Vec3::new(0.15, 0.0, 0.0)),
                float("Replicate jitter", 0.05, 0.0, 100.0),
                choice("Replicate group", 0, &["All", "Group 0", "Group 1"]),
                boolean("POP Color", false),
                vector("POP color", Vec3::new(0.95, 0.42, 0.18)),
                choice("Color mode", 0, &["Set", "Add", "Multiply"]),
                choice("Color group", 0, &["All", "Group 0", "Group 1"]),
                boolean("POP Sprite", false),
                float("Sprite size", 0.16, 0.001, 100.0),
                float("Sprite alpha", 0.85, 0.0, 1.0),
                choice("Sprite group", 0, &["All", "Group 0", "Group 1"]),
                boolean("POP Kill", false),
                choice("Kill mode", 0, &["Group", "Life", "Expression"]),
                choice("Kill group", 0, &["All", "Group 0", "Group 1"]),
                text("Kill expression", "@kill = @age > 0.5;"),
            ],
            eval: eval_pop_network,
        },
        NodeDef {
            kind: NodeKind::FemNetwork,
            label: "FEM Network",
            category: Category::Modifier,
            params: vec![
                text("Name", "fem"),
                float("FPS", 24.0, 1.0, 240.0),
                boolean("Tetrahedralize", true),
                int("Resolution", 4, 1, 12),
                choice("Fill", 0, &["Surface", "Box"]),
                float("Box size", 1.0, 0.05, 50.0),
                float("Mass", 1.0, 0.001, 1000.0),
                boolean("Pin", false),
                text("Pin group", "pin"),
                float("Pin radius", 0.2, 0.0, 20.0),
                boolean("Gravity", true),
                vector("Gravity force", Vec3::new(0.0, -9.8, 0.0)),
                boolean("Elastic", true),
                float("Stiffness", 100.0, 0.0, 100000.0),
                float("Damping", 0.05, 0.0, 1.0),
                boolean("Integrate", true),
                int("Max substeps", 64, 1, 512),
                boolean("Collide", true),
                float("Floor", 0.0, -100.0, 100.0),
                float("Restitution", 0.1, 0.0, 0.95),
                float("Friction", 0.5, 0.0, 1.0),
                text("Cache path", "stream_fem"),
                boolean("Resume", false),
                boolean("Write", false),
                int("Frame", 1, 1, 100000),
            ],
            eval: eval_fem_network,
        },
        NodeDef {
            kind: NodeKind::VopNetwork,
            label: "VOP Network",
            category: Category::Modifier,
            params: vec![
                text("Name", "vop"),
                text("Input attribute", "amount"),
                choice("Run on", 0, &["Points", "Primitives"]),
                text("VOP graph", ""),
            ],
            eval: eval_vop_network,
        },
        NodeDef {
            kind: NodeKind::ChopNetwork,
            label: "CHOP Network",
            category: Category::Modifier,
            params: vec![
                text("Name", "chop"),
                float("Sample rate", 24.0, 1.0, 1000.0),
                int("Samples", 240, 1, 48000),
                float("FPS", 24.0, 1.0, 240.0),
                int("Start frame", 1, 0, 100000),
                text("CHOP graph", ""),
            ],
            eval: eval_chop_network,
        },
        NodeDef {
            kind: NodeKind::LopNetwork,
            label: "LOP Network",
            category: Category::Modifier,
            params: vec![text("Name", "lop"), text("LOP graph", "")],
            eval: eval_lop_network,
        },
        NodeDef {
            kind: NodeKind::MatNetwork,
            label: "Material Network",
            category: Category::Modifier,
            params: vec![
                text("Name", "mat"),
                text("Material graph", ""),
                choice("Material Type", 0, &["Graph", "VEX Surface", "VOP Network"]),
                text("VEXpression", crate::shader::DEFAULT_VEX_SURFACE),
                choice("Displacement", 0, &["None", "VEX"]),
                text(
                    "Displacement VEXpression",
                    crate::shader::DEFAULT_VEX_DISPLACEMENT,
                ),
                float(
                    "Displacement Scale",
                    crate::shader::DEFAULT_DISPLACEMENT_SCALE,
                    0.0,
                    crate::shader::MAX_DISPLACEMENT_SCALE,
                ),
            ],
            eval: eval_mat_network,
        },
        NodeDef {
            kind: NodeKind::TopNetwork,
            label: "TOP Network",
            category: Category::Modifier,
            params: vec![
                text("Name", "top"),
                text("TOP graph", ""),
                text("Cache directory", "cache/top"),
            ],
            eval: eval_top_network,
        },
        NodeDef {
            kind: NodeKind::CopNetwork,
            label: "COP Network",
            category: Category::Modifier,
            params: vec![
                text("Name", "cop"),
                int("Width", 512, 1, 8192),
                int("Height", 512, 1, 8192),
                text("COP graph", ""),
            ],
            eval: eval_cop_network,
        },
        NodeDef {
            kind: NodeKind::Capsule,
            label: "Capsule",
            category: Category::Generator,
            params: vec![
                float("Radius", 0.5, 0.001, 100.0),
                float("Height", 1.0, 0.0, 100.0),
                int("Segments", 16, 4, 128),
            ],
            eval: eval_capsule,
        },
        NodeDef {
            kind: NodeKind::Add,
            label: "Add",
            category: Category::Generator,
            params: vec![
                text("Points", "0 0 0 1 0 0 0 1 0"),
                boolean("Polygon", true),
            ],
            eval: eval_add,
        },
        NodeDef {
            kind: NodeKind::ParticleSim,
            label: "Particle Sim",
            category: Category::Generator,
            params: vec![
                float("Time", 0.5, 0.0, 20.0),
                int("Count", 128, 1, 4096),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Lifetime", 2.0, 0.05, 20.0),
                float("Bounce", 0.4, 0.0, 1.0),
                float("Speed", 3.0, 0.0, 50.0),
                int("Seed", 1, 0, 1000),
                boolean("Manual Time", false),
            ],
            eval: eval_particle_sim,
        },
        NodeDef {
            kind: NodeKind::Vellum,
            label: "Vellum",
            category: Category::Generator,
            params: vec![
                float("Time", 0.5, 0.0, 20.0),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Stiffness", 0.8, 0.02, 1.0),
                int("Iterations", 4, 1, 8),
                text("Pin group", "border"),
                float("Floor", 0.0, -20.0, 20.0),
                float("Damping", 0.02, 0.0, 0.99),
                boolean("Manual Time", false),
                text("Stitch group A", ""),
                text("Stitch group B", ""),
                float("Stitch strength", 0.8, 0.0, 1.0),
                float("Stitch distance", 0.15, 0.0, 100.0),
                float("Tear threshold", 0.0, 0.0, 1000.0),
                float("Plasticity", 0.0, 0.0, 1.0),
                float("Plastic falloff", 0.5, 0.0, 1.0),
                boolean("Self collision", false),
                float("Self thickness", 0.03, 0.0, 10.0),
                float("Self skip distance", 0.02, 0.0, 100.0),
                int("Substeps", 4, 1, 8),
            ],
            eval: eval_vellum,
        },
        NodeDef {
            kind: NodeKind::Rbd,
            label: "RBD",
            category: Category::Generator,
            params: vec![
                float("Time", 0.6, 0.0, 20.0),
                float("Gravity", -9.8, -100.0, 100.0),
                int("Count", 8, 1, 64),
                float("Restitution", 0.35, 0.0, 1.0),
                float("Spin", 2.0, 0.0, 20.0),
                float("Floor", 0.0, -20.0, 20.0),
                int("Iterations", 4, 1, 8),
                boolean("Manual Time", false),
            ],
            eval: eval_rbd,
        },
        NodeDef {
            kind: NodeKind::Flip,
            label: "FLIP",
            category: Category::Generator,
            params: vec![
                float("Frame", 24.0, 1.0, 10000.0),
                float("Particle separation", 0.11, 0.03, 0.6),
                int("Grid resolution", 24, 8, 96),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Viscosity", 0.08, 0.0, 1.0),
                float("Surface tension", 0.12, 0.0, 5.0),
                int("Substeps", 2, 1, 8),
                boolean("Reseeding", true),
                float("Vorticity confinement", 0.3, 0.0, 10.0),
                float("FLIP ratio", 0.95, 0.0, 1.0),
                vector("Container", Vec3::new(2.4, 2.4, 2.4)),
                int("Start frame", 1, 1, 10000),
                int("End frame", 48, 1, 10000),
                float("FPS", 24.0, 1.0, 240.0),
                int("Seed", 1, 0, 100000),
                text("Cache path", "stream_flip_cache"),
                boolean("Write cache", false),
                boolean("Read cache", true),
                boolean("Open top", true),
                boolean("Manual Time", false),
            ],
            eval: eval_flip,
        },
        NodeDef {
            kind: NodeKind::FlipSource,
            label: "FLIP Source",
            category: Category::Generator,
            params: vec![
                vector("Box size", Vec3::new(0.9, 0.5, 0.7)),
                vector("Center", Vec3::new(0.0, 1.0, 0.0)),
                vector("Velocity", Vec3::new(0.0, -0.4, 0.0)),
                float("Separation", 0.11, 0.03, 0.6),
                int("Seed", 1, 0, 100000),
            ],
            eval: eval_flip_source,
        },
        NodeDef {
            kind: NodeKind::FlipSurface,
            label: "FLIP Surface",
            category: Category::Modifier,
            params: vec![
                float("Radius scale", 1.6, 0.5, 4.0),
                float("Threshold", 0.45, 0.01, 2.0),
                int("Smooth iterations", 1, 0, 8),
                float("Voxel size", 0.07, 0.02, 0.4),
                float("Narrow band", 2.0, 1.0, 6.0),
                boolean("Whitewater", true),
                float("Foam threshold", 0.25, 0.0, 1.0),
                float("Spray threshold", 0.3, 0.0, 1.0),
                float("Bubble threshold", 0.3, 0.0, 1.0),
            ],
            eval: eval_flip_surface,
        },
        NodeDef {
            kind: NodeKind::Pyro,
            label: "Pyro",
            category: Category::Generator,
            params: vec![
                float("Frame", 24.0, 1.0, 10000.0),
                float("Voxel size", 0.14, 0.05, 0.6),
                vector("Container", Vec3::new(2.0, 3.0, 2.0)),
                float("Buoyancy", 4.0, 0.0, 30.0),
                float("Dissipation", 0.4, 0.0, 5.0),
                float("Cooling", 1.2, 0.0, 20.0),
                float("Turbulence", 1.0, 0.0, 10.0),
                float("Turbulence frequency", 1.6, 0.1, 10.0),
                float("Fuel", 1.0, 0.0, 10.0),
                float("Burn temperature", 1.2, 0.1, 10.0),
                float("Burn rate", 2.0, 0.0, 20.0),
                int("Divergence iterations", 12, 1, 64),
                vector("Wind", Vec3::new(0.0, 0.0, 0.0)),
                float("Source radius", 0.35, 0.05, 2.0),
                int("Start frame", 1, 1, 10000),
                int("End frame", 48, 1, 10000),
                float("FPS", 24.0, 1.0, 240.0),
                int("Substeps", 2, 1, 4),
                int("Seed", 1, 0, 100000),
                boolean("Manual Time", false),
            ],
            eval: eval_pyro,
        },
        NodeDef {
            kind: NodeKind::VolumeVisualize,
            label: "Volume Visualize",
            category: Category::Modifier,
            params: vec![
                choice(
                    "Field",
                    0,
                    &["Fire", "Smoke", "Density", "Temperature", "Fuel"],
                ),
                float("Opacity", 0.6, 0.0, 10.0),
                float("Density scale", 1.0, 0.0, 10.0),
                float("Temperature scale", 1.0, 0.0, 10.0),
                float("Fire intensity", 2.0, 0.0, 20.0),
                choice("Display", 0, &["Volume", "Box", "Slice"]),
            ],
            eval: eval_volume_visualize,
        },
        NodeDef {
            kind: NodeKind::OceanSpectrum,
            label: "Ocean Spectrum",
            category: Category::Generator,
            params: vec![
                choice("Preset", 1, &["Calm", "Swell", "Storm", "Custom"]),
                float("Wind speed", 8.0, 1.0, 25.0),
                float("Wind direction", 30.0, -180.0, 180.0),
                float("Wave scale", 1.0, 0.25, 4.0),
                float("Choppiness", 0.6, 0.0, 1.5),
                int("Seed", 1, 0, 100000),
                int("Resolution", 128, 8, 512),
                float("Foam threshold", 0.35, 0.0, 1.0),
                float("Gravity", 9.81, 1.0, 30.0),
                float("Directional spread", 45.0, 5.0, 90.0),
            ],
            eval: eval_ocean_spectrum,
        },
        NodeDef {
            kind: NodeKind::OceanSurface,
            label: "Ocean Surface",
            category: Category::Modifier,
            params: vec![
                float("Frame", 24.0, 1.0, 10000.0),
                int("Start frame", 1, 1, 10000),
                int("End frame", 40, 1, 10000),
                float("FPS", 24.0, 1.0, 120.0),
                vector("Container", Vec3::new(4.6, 2.0, 3.0)),
                float("Fill depth", 1.0, 0.2, 8.0),
                float("Particle separation", 0.17, 0.06, 0.5),
                int("Grid resolution", 24, 10, 48),
                int("Substeps", 2, 1, 4),
                float("Gravity", -9.8, -30.0, 0.0),
                float("Wave height", 1.0, 0.0, 2.5),
                float("Wind forcing", 1.0, 0.0, 4.0),
                float("Foam amount", 1.0, 0.0, 3.0),
                float("Voxel size", 0.12, 0.04, 0.35),
                float("Threshold", 0.25, 0.05, 2.0),
                int("Smooth iterations", 2, 0, 6),
                float("Viscosity", 0.03, 0.0, 1.0),
                int("Seed", 1, 0, 100000),
                boolean("Manual Time", false),
                float("Absorbing layer", 0.16, 0.0, 0.4),
            ],
            eval: eval_ocean_surface,
        },
        NodeDef {
            kind: NodeKind::VdbFromPolygons,
            label: "VDB from Polygons",
            category: Category::Generator,
            params: vec![
                choice("Class", 0, &crate::vdb::CLASS_OPTIONS),
                text("Grid name", "surface"),
                float("Voxel size", 0.1, 0.02, 1.0),
                int("Band voxels", 3, 1, 16),
                float("Falloff", 2.0, 0.25, 16.0),
                float("Point radius", 0.0, 0.0, 5.0),
            ],
            eval: eval_vdb_from_polygons,
        },
        NodeDef {
            kind: NodeKind::VdbCombine,
            label: "VDB Combine",
            category: Category::Modifier,
            params: vec![choice("Operation", 0, &crate::vdb::COMBINE_OPTIONS)],
            eval: eval_vdb_combine,
        },
        NodeDef {
            kind: NodeKind::VdbSmooth,
            label: "VDB Smooth",
            category: Category::Modifier,
            params: vec![
                int("Iterations", 2, 1, 16),
                float("Strength", 0.5, 0.05, 1.0),
            ],
            eval: eval_vdb_smooth,
        },
        NodeDef {
            kind: NodeKind::VdbResample,
            label: "VDB Resample",
            category: Category::Modifier,
            params: vec![float("Voxel size", 0.12, 0.02, 1.0)],
            eval: eval_vdb_resample,
        },
        NodeDef {
            kind: NodeKind::VdbActivate,
            label: "VDB Activate",
            category: Category::Modifier,
            params: vec![
                choice("Mode", 0, &crate::vdb::ACTIVATE_OPTIONS),
                float("Iso value", 0.0, -10.0, 10.0),
                vector("Box center", Vec3::ZERO),
                vector("Box size", Vec3::new(2.0, 2.0, 2.0)),
            ],
            eval: eval_vdb_activate,
        },
        NodeDef {
            kind: NodeKind::ConvertVdb,
            label: "Convert VDB",
            category: Category::Modifier,
            params: vec![
                choice("Mode", 0, &crate::vdb::CONVERT_OPTIONS),
                text("Grid name", "surface"),
                float("Iso value", 0.0, -10.0, 10.0),
                float("Voxel size", 0.1, 0.02, 1.0),
                choice("Class", 0, &crate::vdb::CLASS_OPTIONS),
            ],
            eval: eval_convert_vdb,
        },
        NodeDef {
            kind: NodeKind::Metaball,
            label: "Metaballs",
            category: Category::Generator,
            params: vec![
                choice("Kernel", 0, crate::metaball::KERNEL_OPTIONS),
                float("Threshold", crate::metaball::DEFAULT_THRESHOLD, 0.01, 4.0),
                int("Resolution", crate::metaball::DEFAULT_RESOLUTION, 8, 128),
                float(
                    "Radius scale",
                    crate::metaball::DEFAULT_RADIUS_SCALE,
                    0.05,
                    4.0,
                ),
                float("Weight", crate::metaball::DEFAULT_WEIGHT, -4.0, 4.0),
                float("Padding", crate::metaball::DEFAULT_PADDING, 0.0, 1.0),
            ],
            eval: eval_metaball,
        },
        NodeDef {
            kind: NodeKind::Ripple,
            label: "Ripple",
            category: Category::Generator,
            params: vec![
                float("Time", 0.8, 0.0, 20.0),
                int("Resolution", 64, 16, 256),
                float("Size", 4.0, 0.5, 20.0),
                float("Wave speed", 4.0, 0.1, 30.0),
                float("Damping", 0.985, 0.8, 1.0),
                float("Source radius", 0.25, 0.05, 2.0),
                float("Amplitude", 1.0, 0.0, 10.0),
                boolean("Manual Time", false),
            ],
            eval: eval_ripple,
        },
        NodeDef {
            kind: NodeKind::Clean,
            label: "Clean",
            category: Category::Modifier,
            params: vec![
                float("Tolerance", 0.001, 0.0, 10.0),
                boolean("Delete unused points", true),
            ],
            eval: eval_clean,
        },
        NodeDef {
            kind: NodeKind::PolyExtrude,
            label: "PolyExtrude",
            category: Category::Modifier,
            params: vec![
                text("Group", ""),
                float("Distance", 0.3, -10.0, 10.0),
                float("Inset", 0.0, -10.0, 10.0),
                int("Divisions", 1, 1, 16),
                float("Twist", 0.0, -720.0, 720.0),
                vector("Front translate", Vec3::ZERO),
                vector("Front rotate", Vec3::ZERO),
                vector("Front scale", Vec3::ONE),
                text("Side group", "side"),
                text("Front group", "front"),
            ],
            eval: eval_poly_extrude,
        },
        NodeDef {
            kind: NodeKind::AttributeBlur,
            label: "Attribute Blur",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                int("Iterations", 1, 0, 64),
                float("Strength", 0.5, 0.0, 1.0),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                text("Group", ""),
            ],
            eval: eval_attribute_blur,
        },
        NodeDef {
            kind: NodeKind::Boolean,
            label: "Boolean",
            category: Category::Combiner,
            params: vec![choice("Operation", 0, &BOOLEAN_MODES)],
            eval: eval_boolean,
        },
        NodeDef {
            kind: NodeKind::GroupCopy,
            label: "Group Copy",
            category: Category::Modifier,
            params: vec![text("From", "group1"), text("To", "group2")],
            eval: eval_group_copy,
        },
        NodeDef {
            kind: NodeKind::Enumerate,
            label: "Enumerate",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "index"),
                float("Start at", 0.0, -1e6, 1e6),
                float("Step", 1.0, -1e6, 1e6),
            ],
            eval: eval_enumerate,
        },
        NodeDef {
            kind: NodeKind::GroupRename,
            label: "Group Rename",
            category: Category::Modifier,
            params: vec![text("From", "group1"), text("To", "group2")],
            eval: eval_group_rename,
        },
        NodeDef {
            kind: NodeKind::GroupDelete,
            label: "Group Delete",
            category: Category::Modifier,
            params: vec![text("Group", "group1")],
            eval: eval_group_delete,
        },
        NodeDef {
            kind: NodeKind::Divide,
            label: "Divide",
            category: Category::Modifier,
            params: vec![int("Cuts", 1, 0, 8)],
            eval: eval_divide,
        },
        NodeDef {
            kind: NodeKind::PolyReduce,
            label: "PolyReduce",
            category: Category::Modifier,
            params: vec![float("Percent", 50.0, 1.0, 100.0)],
            eval: eval_poly_reduce,
        },
        NodeDef {
            kind: NodeKind::PolyCap,
            label: "PolyCap",
            category: Category::Modifier,
            params: vec![
                text("Group", ""),
                choice("Mode", 0, &POLY_CAP_MODES),
                float("Min area", 0.0, 0.0, 1000.0),
            ],
            eval: eval_poly_cap,
        },
        NodeDef {
            kind: NodeKind::AttributeTransfer,
            label: "Attribute Transfer",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                float("Distance", 0.0, 0.0, 1000.0),
                choice("Mode", 0, &UV_TRANSFER_MODES),
                float("Falloff", 1.0, 0.1, 8.0),
                text("Target attribute", ""),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                text("UV attribute", "uv"),
                text("U attribute", "u"),
                text("V attribute", "v"),
                text("Source UV attribute", ""),
            ],
            eval: eval_attribute_transfer,
        },
        NodeDef {
            kind: NodeKind::AttributeFrameOffset,
            label: "Attribute Frame Offset",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                float("Offset", -1.0, -10000.0, 10000.0),
                boolean("Clamp", true),
                int("Start", 1, 1, 100000),
                int("End", 240, 1, 100000),
                text("Output", ""),
            ],
            eval: crate::sop_attr3::eval_attribute_frame_offset,
        },
        NodeDef {
            kind: NodeKind::Clip,
            label: "Clip",
            category: Category::Modifier,
            params: vec![
                choice("Axis", 1, &AXES),
                float("Position", 0.0, -1000.0, 1000.0),
                boolean("Keep positive side", true),
            ],
            eval: eval_clip,
        },
        NodeDef {
            kind: NodeKind::GroupExpand,
            label: "Group Expand",
            category: Category::Modifier,
            params: vec![
                text("Group", "group1"),
                text("Name", "expanded"),
                int("Steps", 1, -16, 16),
                choice("Class", 0, &crate::sop_groups::GROUP_CLASSES_GUESS),
            ],
            eval: eval_group_expand,
        },
        NodeDef {
            kind: NodeKind::GroupShrink,
            label: "Group Shrink",
            category: Category::Modifier,
            params: vec![
                text("Group", "group1"),
                text("Name", "shrunk"),
                int("Steps", 1, 1, 16),
                choice("Class", 0, &crate::sop_groups::GROUP_CLASSES_GUESS),
            ],
            eval: eval_group_shrink,
        },
        NodeDef {
            kind: NodeKind::AttributeCopy,
            label: "Attribute Copy",
            category: Category::Modifier,
            params: vec![
                text("From", "height"),
                text("To", "elevation"),
                choice("From class", 0, &ATTRIBUTE_CLASSES),
                choice("To class", 0, &ATTRIBUTE_CLASSES),
            ],
            eval: eval_attribute_copy,
        },
        NodeDef {
            kind: NodeKind::Measure,
            label: "Measure",
            category: Category::Modifier,
            params: vec![],
            eval: eval_measure,
        },
        NodeDef {
            kind: NodeKind::Sort,
            label: "Sort",
            category: Category::Modifier,
            params: vec![text("Attribute", "area"), boolean("Descending", false)],
            eval: eval_sort,
        },
        NodeDef {
            kind: NodeKind::GroupCombine,
            label: "Group Combine",
            category: Category::Modifier,
            params: vec![
                text("First", "group1"),
                text("Second", "group2"),
                text("Group", "combined"),
                choice("Mode", 0, &GROUP_MODES),
            ],
            eval: eval_group_combine,
        },
        NodeDef {
            kind: NodeKind::AttributeDelete,
            label: "Attribute Delete",
            category: Category::Modifier,
            params: vec![
                text("Point Attributes", "height"),
                text("Vertex Attributes", ""),
                text("Primitive Attributes", ""),
                text("Detail Attributes", ""),
                boolean("Delete Non Selected", false),
                boolean("Prepend Reference", false),
            ],
            eval: eval_attribute_delete,
        },
        NodeDef {
            kind: NodeKind::AttributeRename,
            label: "Attribute Rename",
            category: Category::Modifier,
            params: vec![
                text("From", "height"),
                text("To", "elevation"),
                choice("Mode", 0, &["To Name", "Add Prefix", "Add Suffix"]),
                choice(
                    "Class",
                    0,
                    &["All classes", "Point", "Primitive", "Detail", "Vertex"],
                ),
                boolean("Overwrite Existing", true),
            ],
            eval: eval_attribute_rename,
        },
        NodeDef {
            kind: NodeKind::AttributeNoise,
            label: "Attribute Noise",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                float("Amplitude", 0.5, -10.0, 10.0),
                float("Frequency", 1.0, 0.01, 20.0),
                int("Seed", 3, 0, 9999),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                text("Group", ""),
            ],
            eval: eval_attribute_noise,
        },
        NodeDef {
            kind: NodeKind::ForEach,
            label: "For-Each",
            category: Category::Combiner,
            params: vec![
                choice("Iterate", 2, &FOREACH_MODES),
                text("Group", ""),
                boolean("Merge Results", true),
                int("Iterations", 3, 1, 64),
                int("Start", 0, 0, 64),
                text("Piece Attribute", "piece"),
            ],
            eval: |_, _| Geometry::new(),
        },
        NodeDef {
            kind: NodeKind::BlockBegin,
            label: "Block Begin",
            category: Category::Combiner,
            params: vec![
                choice("Type", 0, &BLOCK_TYPES),
                choice("Iterate", 2, &BLOCK_ITERATE),
                int("Iterations", 4, 1, 64),
                int("Start", 0, 0, 64),
                text("Group", ""),
                text("Piece Attribute", "piece"),
                text("Metadata", ""),
                boolean("Enable", true),
            ],
            eval: |inputs, _| {
                inputs
                    .first()
                    .copied()
                    .flatten()
                    .cloned()
                    .unwrap_or_default()
            },
        },
        NodeDef {
            kind: NodeKind::BlockEnd,
            label: "Block End",
            category: Category::Combiner,
            params: vec![choice("Gather", 0, &BLOCK_GATHER), text("Metadata", "")],
            eval: |inputs, _| {
                inputs
                    .first()
                    .copied()
                    .flatten()
                    .cloned()
                    .unwrap_or_default()
            },
        },
        NodeDef {
            kind: NodeKind::TimeShift,
            label: "Time Shift",
            category: Category::Combiner,
            params: vec![
                choice("Mode", 0, &TIME_SHIFT_MODES),
                float("Offset", -1.0, -1000.0, 1000.0),
                float("Frame", 1.0, 0.0, 100000.0),
                boolean("Clamp", false),
                int("Start", 1, 1, 100000),
                int("End", 240, 1, 100000),
            ],
            eval: |inputs, _| {
                inputs
                    .first()
                    .copied()
                    .flatten()
                    .cloned()
                    .unwrap_or_default()
            },
        },
        NodeDef {
            kind: NodeKind::Cache,
            label: "Cache",
            category: Category::Combiner,
            params: vec![
                choice("Storage", 0, &CACHE_STORAGE),
                text("Directory", "stream_cache"),
                choice("Mode", 0, &CACHE_MODES),
                int("Retime", 0, -1000, 1000),
                int("Frame", 0, 0, 100000),
            ],
            eval: |inputs, _| {
                inputs
                    .first()
                    .copied()
                    .flatten()
                    .cloned()
                    .unwrap_or_default()
            },
        },
        NodeDef {
            kind: NodeKind::Blend,
            label: "Blend",
            category: Category::Combiner,
            params: vec![
                float("Mix", 0.5, 0.0, 1.0),
                text("Attribute", ""),
                boolean("Blend Normals", true),
            ],
            eval: |_, _| Geometry::new(),
        },
        NodeDef {
            kind: NodeKind::Subnet,
            label: "Subnet",
            category: Category::Combiner,
            params: Vec::new(),
            eval: |_, _| Geometry::new(),
        },
        NodeDef {
            kind: NodeKind::SubnetInput,
            label: "Subnet Input",
            category: Category::Generator,
            params: Vec::new(),
            eval: |_, _| Geometry::new(),
        },
        NodeDef {
            kind: NodeKind::Font,
            label: "Font",
            category: Category::Generator,
            params: vec![
                text("Text", "STREAM"),
                float("Size", 1.0, 0.02, 12.0),
                float("Extrude", 0.14, 0.0, 2.0),
                float("Tracking", 0.02, -0.2, 1.0),
                choice("Weight", 2, &text::WEIGHTS),
                choice("Align", 1, &text::ALIGNMENTS),
            ],
            eval: eval_font,
        },
        NodeDef {
            kind: NodeKind::Platonic,
            label: "Platonic Solid",
            category: Category::Generator,
            params: vec![
                choice("Shape", 0, &PLATONIC_SHAPES),
                float("Radius", 1.0, 0.01, 20.0),
            ],
            eval: eval_platonic,
        },
        NodeDef {
            kind: NodeKind::Camera,
            label: "Camera",
            category: Category::Generator,
            params: vec![
                vector("Position", Vec3::new(4.0, 2.6, 7.0)),
                vector("Target", Vec3::ZERO),
                float("Focal length", 50.0, 8.0, 300.0),
                float("Sensor width", 36.0, 4.0, 70.0),
                boolean("Show frustum", true),
                float("Focus distance", 0.0, 0.0, 1000.0),
                float("F-stop", 0.0, 0.0, 64.0),
            ],
            eval: eval_camera,
        },
        NodeDef {
            kind: NodeKind::Light,
            label: "Light",
            category: Category::Generator,
            params: vec![
                choice("Type", 0, &LIGHT_TYPES),
                color("Color", Vec3::new(1.0, 0.94, 0.82)),
                float("Intensity", 1.4, 0.0, 8.0),
                vector("Position", Vec3::new(2.5, 4.0, 3.0)),
                vector("Target", Vec3::ZERO),
                float("Cone angle", 35.0, 1.0, 89.0),
                float("Area width", 1.5, 0.01, 20.0),
                float("Area height", 1.0, 0.01, 20.0),
                choice("Light Shader", 0, &LIGHT_SHADER_CHOICES),
                text("VEXpression", crate::light::DEFAULT_VEX_LIGHT),
                choice("Shadow Shader", 0, &LIGHT_SHADOW_CHOICES),
                text("Shadow VEXpression", crate::light::DEFAULT_VEX_SHADOW),
                choice("Intensity units", 0, &LIGHT_INTENSITY_UNITS),
                choice("Area shape", 0, &LIGHT_AREA_SHAPES),
                float("Penumbra", 0.0, 0.0, 1.0),
                float("Falloff", 1.0, 0.0, 8.0),
                text("Include", ""),
                text("Exclude", ""),
                text("Env map", ""),
                float("Env intensity", 1.0, 0.0, 16.0),
                float("Env rotation", 0.0, -360.0, 360.0),
                color("Env tint", Vec3::ONE),
            ],
            eval: eval_light,
        },
        NodeDef {
            kind: NodeKind::ObjGeo,
            label: "Geo",
            category: Category::Generator,
            params: vec![
                text("Parent", ""),
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
                vector("Pivot", Vec3::ZERO),
            ],
            eval: eval_obj_null,
        },
        NodeDef {
            kind: NodeKind::ObjXform,
            label: "Xform",
            category: Category::Modifier,
            params: vec![
                text("Parent", ""),
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
                vector("Pivot", Vec3::ZERO),
            ],
            eval: eval_obj_null,
        },
        NodeDef {
            kind: NodeKind::ObjMerge,
            label: "Merge Object",
            category: Category::Combiner,
            params: vec![
                text("Parent", ""),
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
                vector("Pivot", Vec3::ZERO),
                int("Inputs", 2, 1, 8),
            ],
            eval: eval_obj_null,
        },
        NodeDef {
            kind: NodeKind::ObjInstance,
            label: "Instance Object",
            category: Category::Combiner,
            params: vec![
                text("Parent", ""),
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
                vector("Pivot", Vec3::ZERO),
                int("Cap", 10000, 1, 100000),
            ],
            eval: eval_obj_null,
        },
        NodeDef {
            kind: NodeKind::ObjNull,
            label: "Null Object",
            category: Category::Modifier,
            params: vec![
                text("Parent", ""),
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
                vector("Pivot", Vec3::ZERO),
            ],
            eval: eval_obj_null,
        },
        NodeDef {
            kind: NodeKind::ObjCam,
            label: "Cam",
            category: Category::Generator,
            params: vec![
                text("Parent", ""),
                vector("Translate", Vec3::new(4.0, 2.6, 7.0)),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
                vector("Pivot", Vec3::ZERO),
                float("Focal length", 50.0, 8.0, 300.0),
                float("Sensor width", 36.0, 4.0, 70.0),
                float("Near", 0.1, 0.01, 100.0),
                float("Far", 1000.0, 1.0, 100000.0),
                boolean("Show frustum", true),
                float("Focus distance", 0.0, 0.0, 1000.0),
                float("F-stop", 0.0, 0.0, 64.0),
            ],
            eval: eval_obj_cam,
        },
        NodeDef {
            kind: NodeKind::ObjLight,
            label: "Light Object",
            category: Category::Generator,
            params: vec![
                text("Parent", ""),
                vector("Translate", Vec3::new(2.5, 4.0, 3.0)),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
                vector("Pivot", Vec3::ZERO),
                choice("Type", 0, &LIGHT_TYPES),
                color("Color", Vec3::new(1.0, 0.94, 0.82)),
                float("Intensity", 1.4, 0.0, 8.0),
                float("Cone angle", 35.0, 1.0, 89.0),
                float("Falloff", 1.0, 0.0, 8.0),
                choice("Light Shader", 0, &LIGHT_SHADER_CHOICES),
                text("VEXpression", crate::light::DEFAULT_VEX_LIGHT),
                choice("Shadow Shader", 0, &LIGHT_SHADOW_CHOICES),
                text("Shadow VEXpression", crate::light::DEFAULT_VEX_SHADOW),
                float("Area width", 1.5, 0.01, 20.0),
                float("Area height", 1.0, 0.01, 20.0),
                choice("Intensity units", 0, &LIGHT_INTENSITY_UNITS),
                choice("Area shape", 0, &LIGHT_AREA_SHAPES),
                float("Penumbra", 0.0, 0.0, 1.0),
                text("Include", ""),
                text("Exclude", ""),
                text("Env map", ""),
                float("Env intensity", 1.0, 0.0, 16.0),
                float("Env rotation", 0.0, -360.0, 360.0),
                color("Env tint", Vec3::ONE),
            ],
            eval: eval_obj_null,
        },
        NodeDef {
            kind: NodeKind::Transform,
            label: "Transform",
            category: Category::Modifier,
            params: vec![
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                float("Uniform scale", 1.0, 0.01, 10.0),
            ],
            eval: eval_transform,
        },
        NodeDef {
            kind: NodeKind::Mountain,
            label: "Mountain",
            category: Category::Modifier,
            params: vec![
                float("Amplitude", 0.85, 0.0, 6.0),
                float("Frequency", 0.55, 0.02, 6.0),
                int("Octaves", 4, 1, 8),
                float("Lacunarity", 2.0, 1.0, 4.0),
                int("Seed", 7, 0, 9999),
            ],
            eval: eval_mountain,
        },
        NodeDef {
            kind: NodeKind::Noise,
            label: "Noise",
            category: Category::Modifier,
            params: vec![
                float("Amplitude", 0.35, 0.0, 6.0),
                float("Frequency", 1.3, 0.02, 8.0),
                int("Seed", 5, 0, 9999),
            ],
            eval: eval_noise,
        },
        NodeDef {
            kind: NodeKind::Twist,
            label: "Twist",
            category: Category::Modifier,
            params: vec![
                float("Angle", 90.0, -720.0, 720.0),
                choice("Axis", 1, &AXES),
            ],
            eval: eval_twist,
        },
        NodeDef {
            kind: NodeKind::Bend,
            label: "Bend",
            category: Category::Modifier,
            params: vec![
                float("Angle", 90.0, -720.0, 720.0),
                choice("Axis", 1, &AXES),
            ],
            eval: eval_bend,
        },
        NodeDef {
            kind: NodeKind::Taper,
            label: "Taper",
            category: Category::Modifier,
            params: vec![float("End scale", 0.2, 0.01, 4.0), choice("Axis", 1, &AXES)],
            eval: eval_taper,
        },
        NodeDef {
            kind: NodeKind::Color,
            label: "Color",
            category: Category::Modifier,
            params: vec![
                color("Color A", Vec3::new(0.16, 0.42, 0.62)),
                color("Color B", Vec3::new(0.92, 0.66, 0.34)),
                choice("Mode", 0, &COLOR_MODES),
                choice("Gradient axis", 1, &AXES),
            ],
            eval: eval_color,
        },
        NodeDef {
            kind: NodeKind::Normal,
            label: "Normal",
            category: Category::Modifier,
            params: vec![choice("Mode", 0, &NORMAL_MODES)],
            eval: eval_normal,
        },
        NodeDef {
            kind: NodeKind::Subdivide,
            label: "Subdivide",
            category: Category::Modifier,
            params: vec![int("Iterations", 1, 1, 3), boolean("Smooth normals", true)],
            eval: eval_subdivide,
        },
        NodeDef {
            kind: NodeKind::Triangulate,
            label: "Triangulate",
            category: Category::Modifier,
            params: Vec::new(),
            eval: eval_triangulate,
        },
        NodeDef {
            kind: NodeKind::Smooth,
            label: "Smooth",
            category: Category::Modifier,
            params: vec![
                int("Iterations", 3, 1, 32),
                float("Strength", 0.5, 0.0, 1.0),
            ],
            eval: eval_smooth,
        },
        NodeDef {
            kind: NodeKind::Mirror,
            label: "Mirror",
            category: Category::Modifier,
            params: vec![
                choice("Axis", 0, &AXES),
                float("Offset", 1.0, -20.0, 20.0),
                boolean("Merge with input", true),
            ],
            eval: eval_mirror,
        },
        NodeDef {
            kind: NodeKind::Attribute,
            label: "Attribute",
            category: Category::Modifier,
            params: vec![
                choice("Mode", 0, &ATTRIBUTE_MODES),
                float("pscale", 0.6, 0.0, 10.0),
                float("Minimum", 0.2, 0.0, 10.0),
                float("Maximum", 1.4, 0.0, 10.0),
                int("Seed", 3, 0, 9999),
            ],
            eval: eval_attribute,
        },
        NodeDef {
            kind: NodeKind::Merge,
            label: "Merge",
            category: Category::Combiner,
            params: vec![int("Inputs", 2, 1, 8)],
            eval: eval_merge,
        },
        NodeDef {
            kind: NodeKind::ObjectMerge,
            label: "Object Merge",
            category: Category::Combiner,
            params: vec![
                text("Objects", ""),
                boolean("Use Input", true),
                choice("Transform", 0, &OBJECT_MERGE_TRANSFORM),
                vector("Offset", Vec3::ZERO),
            ],
            eval: |inputs, p| {
                let count = inputs.len();
                let parts: Vec<&Geometry> = if p.bv(1) {
                    (0..count).filter_map(|index| slot(inputs, index)).collect()
                } else {
                    Vec::new()
                };
                if parts.is_empty() {
                    Geometry::new()
                } else {
                    Geometry::merged(&parts)
                }
            },
        },
        NodeDef {
            kind: NodeKind::CopyToPoints,
            label: "Copy to Points",
            category: Category::Combiner,
            params: vec![
                boolean("Align to normal", true),
                boolean("Scale by pscale", true),
                float("Scale", 1.0, 0.01, 8.0),
            ],
            eval: eval_copy,
        },
        NodeDef {
            kind: NodeKind::Scatter,
            label: "Scatter",
            category: Category::Combiner,
            params: vec![int("Count", 120, 1, 20_000), int("Seed", 1, 0, 9999)],
            eval: eval_scatter,
        },
        NodeDef {
            kind: NodeKind::Switch,
            label: "Switch",
            category: Category::Combiner,
            params: vec![
                int("Inputs", 2, 1, 8),
                int("Index", 0, 0, 8),
                choice("Select By", 0, &["Index", "Expression"]),
                text("Expression", "0"),
            ],
            eval: eval_switch,
        },
        NodeDef {
            kind: NodeKind::Null,
            label: "Null",
            category: Category::Combiner,
            params: vec![],
            eval: eval_null,
        },
        NodeDef {
            kind: NodeKind::RenderRop,
            label: "Render ROP",
            category: Category::Combiner,
            params: vec![
                text("Output", "beauty.$F4.png"),
                int("Start Frame", 1, 1, 100000),
                int("End Frame", 1, 1, 100000),
                int("Frame Step", 1, 1, 1000),
                choice("Format", 0, &["png", "exr", "jpg"]),
                choice("EXR Precision", 0, &["16-bit half", "32-bit float"]),
                text("AOVs", ""),
                choice("AOV Output", 0, &["EXR layers", "Own files"]),
                boolean("Overwrite", false),
                int("Width", 960, 64, 4096),
                int("Height", 540, 64, 4096),
                int("Samples", 8, 1, 64),
                boolean("Path Trace", false),
                int("Bounces", 4, 1, 16),
                float("Focus distance", 0.0, 0.0, 1000.0),
                float("F-stop", 0.0, 0.0, 64.0),
                float("Shutter", 0.0, 0.0, 4.0),
                int("Motion samples", 4, 1, 32),
            ],
            eval: eval_null,
        },
        NodeDef {
            kind: NodeKind::Blast,
            label: "Blast",
            category: Category::Combiner,
            params: vec![
                vector("Center", Vec3::ZERO),
                vector("Size", Vec3::new(2.0, 2.0, 2.0)),
                boolean("Keep inside", false),
            ],
            eval: eval_blast,
        },
        NodeDef {
            kind: NodeKind::Sweep,
            label: "Sweep",
            category: Category::Combiner,
            params: vec![
                float("Radius", 0.25, 0.001, 10.0),
                int("Sides", 12, 3, 64),
                boolean("Caps", true),
            ],
            eval: eval_sweep,
        },
        NodeDef {
            kind: NodeKind::Extrude,
            label: "Extrude",
            category: Category::Combiner,
            params: vec![float("Distance", 0.3, -10.0, 10.0)],
            eval: eval_extrude,
        },
        NodeDef {
            kind: NodeKind::Remesh,
            label: "Remesh",
            category: Category::Modifier,
            params: vec![
                choice("Mode", 0, crate::sop_remesh::MODES),
                float("Voxel Size", 0.12, 0.001, 10.0),
                boolean("Adaptive", false),
                float("Curvature Threshold", 0.35, 0.05, std::f32::consts::PI),
                int("Target Count", 200, 4, 2000000),
                float("Target Edge Length", 0.12, 0.001, 10.0),
                int("Iterations", 3, 1, 8),
                float("Feature Angle", 35.0, 0.0, 180.0),
                float("Hard Edge Preservation", 1.0, 0.0, 1.0),
                choice("Symmetry", 0, crate::sop_remesh::SYMMETRY),
                boolean("Adaptive Density", false),
                float("Curvature Scale", 0.5, 0.0, 2.0),
            ],
            eval: eval_remesh,
        },
        NodeDef {
            kind: NodeKind::PolyBevel,
            label: "PolyBevel",
            category: Category::Modifier,
            params: vec![
                float("Distance", 0.02, 0.0, 2.0),
                text("Group", ""),
                int("Segments", 1, 1, 8),
                float("Profile", 0.5, 0.1, 1.0),
                float("Limit angle", 0.0, 0.0, 180.0),
                boolean("Hard corners", false),
            ],
            eval: eval_poly_bevel,
        },
        NodeDef {
            kind: NodeKind::Dissolve,
            label: "Dissolve",
            category: Category::Modifier,
            params: vec![text("Group", ""), float("Distance", 0.05, 0.0, 10.0)],
            eval: eval_dissolve,
        },
        NodeDef {
            kind: NodeKind::UvUnwrap,
            label: "UV Unwrap",
            category: Category::Modifier,
            params: vec![
                text("UV Attribute", "uv"),
                text("Seam group", "seams"),
                choice("Method", 0, &UV_UNWRAP_METHODS),
            ],
            eval: eval_uv_unwrap,
        },
        NodeDef {
            kind: NodeKind::Curve,
            label: "Curve",
            category: Category::Generator,
            params: vec![
                text("Points", "-2, 0, 0; -1, 0, 1.2; 1, 0, 1.2; 2, 0, 0"),
                boolean("Closed", false),
                choice("Type", 0, &["NURBS", "Bezier", "Polyline"]),
                int("Order", 4, 2, 12),
                int("Divisions", 24, 4, 128),
            ],
            eval: eval_curve,
        },
        NodeDef {
            kind: NodeKind::Convert,
            label: "Convert Curves",
            category: Category::Modifier,
            params: vec![choice("Output", 0, &["Polygons", "Polyline"])],
            eval: eval_convert,
        },
        NodeDef {
            kind: NodeKind::IsoSurface,
            label: "Volume IsoSurface",
            category: Category::Modifier,
            params: vec![text("Field", ""), float("Iso Value", 0.5, -10.0, 10.0)],
            eval: eval_iso_surface,
        },
        NodeDef {
            kind: NodeKind::Pack,
            label: "Pack Geometry",
            category: Category::Modifier,
            params: vec![
                text("Name", "packed"),
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
                int("Copies", 1, 1, 64),
            ],
            eval: eval_pack,
        },
        NodeDef {
            kind: NodeKind::Unpack,
            label: "Unpack Geometry",
            category: Category::Modifier,
            params: vec![],
            eval: eval_unpack,
        },
        NodeDef {
            kind: NodeKind::PackedTransform,
            label: "Packed Transform",
            category: Category::Modifier,
            params: vec![
                int("Primitive", 0, 0, 100),
                vector("Translate", Vec3::ZERO),
                vector("Rotate", Vec3::ZERO),
                vector("Scale", Vec3::ONE),
            ],
            eval: eval_packed_transform,
        },
        NodeDef {
            kind: NodeKind::Revolve,
            label: "Revolve",
            category: Category::Modifier,
            params: vec![
                int("Segments", 24, 3, 256),
                float("Angle", 360.0, -360.0, 360.0),
            ],
            eval: eval_revolve,
        },
        NodeDef {
            kind: NodeKind::Loft,
            label: "Loft",
            category: Category::Combiner,
            params: vec![int("Points", 24, 2, 256)],
            eval: eval_loft,
        },
        NodeDef {
            kind: NodeKind::Skin,
            label: "Skin",
            category: Category::Combiner,
            params: vec![int("Inputs", 3, 2, 8), int("Points", 24, 2, 256)],
            eval: eval_skin,
        },
        NodeDef {
            kind: NodeKind::NurbsCurve,
            label: "NURBS Curve",
            category: Category::Generator,
            params: vec![
                text(
                    "Points",
                    "0, 0, -1.3; -0.9, 0.5, -0.8; -0.7, 1.0, 0.2; 0.2, 0.9, 0.9; 1.0, 0.2, 0.5; 0.7, -0.7, -0.4; -0.2, -0.8, -0.9",
                ),
                int("Order", 4, 2, 4),
                boolean("Closed", false),
                text("Weights", ""),
                float("Tolerance", 0.02, 0.001, 0.5),
            ],
            eval: eval_nurbs_curve,
        },
        NodeDef {
            kind: NodeKind::NurbsSurface,
            label: "NURBS Surface",
            category: Category::Generator,
            params: vec![
                int("Rows", 5, 2, 10),
                int("Columns", 5, 2, 10),
                int("Order U", 3, 2, 4),
                int("Order V", 3, 2, 4),
                boolean("Closed U", false),
                boolean("Closed V", false),
                text("Weights", ""),
                float("Tolerance", 0.02, 0.001, 0.5),
            ],
            eval: eval_nurbs_surface,
        },
        NodeDef {
            kind: NodeKind::BezierCurve,
            label: "Bezier Curve",
            category: Category::Generator,
            params: vec![
                text(
                    "Points",
                    "-1.2, 0, 0; -0.6, 1.1, 0.4; 0.6, 1.1, -0.4; 1.2, 0, 0",
                ),
                int("Degree", 3, 1, 3),
                boolean("Closed", false),
                text("Weights", ""),
                float("Tolerance", 0.02, 0.001, 0.5),
            ],
            eval: eval_bezier_curve,
        },
        NodeDef {
            kind: NodeKind::BezierPatch,
            label: "Bezier Patch",
            category: Category::Generator,
            params: vec![
                int("Rows", 4, 2, 10),
                int("Columns", 4, 2, 10),
                int("Degree U", 3, 1, 3),
                int("Degree V", 3, 1, 3),
                boolean("Closed U", false),
                boolean("Closed V", false),
                text("Weights", ""),
                float("Tolerance", 0.02, 0.001, 0.5),
            ],
            eval: eval_bezier_patch,
        },
        NodeDef {
            kind: NodeKind::ConvertSurface,
            label: "Convert Surface",
            category: Category::Modifier,
            params: vec![
                choice("Mode", 0, &["NURBS", "Bezier", "Polygon"]),
                float("Tolerance", 0.02, 0.001, 0.5),
            ],
            eval: eval_convert_surface,
        },
        NodeDef {
            kind: NodeKind::SurfaceRevolve,
            label: "Surface of Revolution",
            category: Category::Generator,
            params: vec![
                choice("Axis", 1, &["X", "Y", "Z"]),
                float("Angle", 360.0, 1.0, 360.0),
                float("Tolerance", 0.02, 0.001, 0.5),
            ],
            eval: eval_surface_revolve,
        },
        NodeDef {
            kind: NodeKind::SkinSurface,
            label: "Skin Loft",
            category: Category::Combiner,
            params: vec![
                int("Inputs", 3, 2, 8),
                boolean("Closed", false),
                int("Degree", 3, 1, 3),
                float("Tolerance", 0.02, 0.001, 0.5),
            ],
            eval: eval_skin_surface,
        },
        NodeDef {
            kind: NodeKind::Join,
            label: "Join",
            category: Category::Combiner,
            params: Vec::new(),
            eval: eval_join,
        },
        NodeDef {
            kind: NodeKind::Ends,
            label: "Ends",
            category: Category::Modifier,
            params: vec![boolean("Close", true)],
            eval: eval_ends,
        },
        NodeDef {
            kind: NodeKind::Bbox,
            label: "Bbox",
            category: Category::Modifier,
            params: vec![float("Padding", 0.0, 0.0, 100.0)],
            eval: eval_bbox,
        },
        NodeDef {
            kind: NodeKind::Bound,
            label: "Bound",
            category: Category::Modifier,
            params: vec![
                choice("Shape", 0, &["Box", "Sphere"]),
                float("Padding", 0.0, 0.0, 100.0),
            ],
            eval: eval_bound,
        },
        NodeDef {
            kind: NodeKind::Align,
            label: "Align",
            category: Category::Modifier,
            params: vec![
                choice("Axis", 1, &AXES),
                choice("Mode", 0, &["Minimum", "Center", "Maximum"]),
            ],
            eval: eval_align,
        },
        NodeDef {
            kind: NodeKind::Facet,
            label: "Facet",
            category: Category::Modifier,
            params: Vec::new(),
            eval: eval_facet,
        },
        NodeDef {
            kind: NodeKind::EdgeCusp,
            label: "Edge Cusp",
            category: Category::Modifier,
            params: vec![float("Angle", 60.0, 0.0, 180.0)],
            eval: eval_edge_cusp,
        },
        NodeDef {
            kind: NodeKind::Refine,
            label: "Refine",
            category: Category::Modifier,
            params: vec![int("Iterations", 1, 1, 2)],
            eval: eval_refine,
        },
        NodeDef {
            kind: NodeKind::Debride,
            label: "Debride",
            category: Category::Modifier,
            params: vec![float("Distance", 0.0001, 0.0, 1.0)],
            eval: eval_debride,
        },
        NodeDef {
            kind: NodeKind::PolyFill,
            label: "PolyFill",
            category: Category::Modifier,
            params: vec![
                text("Group", ""),
                choice("Mode", 0, &["Polygon", "Triangle fan"]),
                boolean("Keep Original", true),
                boolean("Reverse", false),
            ],
            eval: eval_poly_fill,
        },
        extra_def!(
            PolyDraw,
            "PolyDraw",
            Modifier,
            vec![
                choice("Plane", 0, &["XZ (ground)", "XY", "YZ"]),
                float("Height", 0.0, -1000.0, 1000.0),
                text("Points", "-1, -1; 1, -1; 1, 1; -1, 1"),
                boolean("Closed", true),
                boolean("Fill", true),
                int("Divisions", 1, 1, 64),
                text("Group", "drawn")
            ]
        ),
        NodeDef {
            kind: NodeKind::PolyWire,
            label: "PolyWire",
            category: Category::Modifier,
            params: vec![float("Radius", 0.01, 0.0005, 1.0), int("Sides", 4, 3, 12)],
            eval: eval_poly_wire,
        },
        NodeDef {
            kind: NodeKind::Hole,
            label: "Hole",
            category: Category::Modifier,
            params: vec![text("Faces", "0")],
            eval: eval_hole,
        },
        NodeDef {
            kind: NodeKind::Wave,
            label: "Wave",
            category: Category::Modifier,
            params: vec![
                choice("Axis", 1, &AXES),
                float("Amplitude", 0.2, -10.0, 10.0),
                float("Frequency", 1.0, 0.01, 20.0),
                float("Phase", 0.0, -360.0, 360.0),
            ],
            eval: eval_wave,
        },
        NodeDef {
            kind: NodeKind::Magnet,
            label: "Magnet",
            category: Category::Modifier,
            params: vec![
                vector("Center", Vec3::ZERO),
                float("Radius", 2.0, 0.001, 100.0),
                vector("Translate", Vec3::Y),
                float("Falloff", 1.0, 0.1, 8.0),
            ],
            eval: eval_magnet,
        },
        NodeDef {
            kind: NodeKind::EdgeCollapse,
            label: "Edge Collapse",
            category: Category::Modifier,
            params: vec![float("Distance", 0.01, 0.0, 10.0)],
            eval: eval_edge_collapse,
        },
        NodeDef {
            kind: NodeKind::UvTransform,
            label: "UV Transform",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "uv"),
                float("Offset U", 0.0, -10.0, 10.0),
                float("Offset V", 0.0, -10.0, 10.0),
                float("Scale U", 1.0, 0.001, 10.0),
                float("Scale V", 1.0, 0.001, 10.0),
                float("Rotate", 0.0, -360.0, 360.0),
                float("Pivot U", 0.5, -10.0, 10.0),
                float("Pivot V", 0.5, -10.0, 10.0),
            ],
            eval: eval_uv_transform,
        },
        NodeDef {
            kind: NodeKind::UvFlatten,
            label: "UV Flatten",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "uv"),
                choice("Axis", 1, &AXES),
                float("Scale U", 1.0, 0.001, 10.0),
                float("Scale V", 1.0, 0.001, 10.0),
                float("Rotate", 0.0, -360.0, 360.0),
                text("Seam group", "seams"),
                int("Iterations", 2, 1, 64),
            ],
            eval: eval_uv_flatten,
        },
        NodeDef {
            kind: NodeKind::AttributeCreate,
            label: "Attribute Create",
            category: Category::Modifier,
            params: vec![
                text("Name", "height"),
                choice("Type", 0, &ATTRIBUTE_TYPES),
                float("Value", 1.0, -1000.0, 1000.0),
                vector("Vector value", Vec3::ONE),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                text("Text / values", "1"),
                text("Group", ""),
                text("Description", ""),
            ],
            eval: eval_attribute_create,
        },
        NodeDef {
            kind: NodeKind::AttributeRandomize,
            label: "Attribute Randomize",
            category: Category::Modifier,
            params: vec![
                text("Name", "height"),
                float("Minimum", 0.0, -1000.0, 1000.0),
                float("Maximum", 1.0, -1000.0, 1000.0),
                int("Seed", 1, 0, 9999),
            ],
            eval: eval_attribute_randomize,
        },
        NodeDef {
            kind: NodeKind::Connectivity,
            label: "Connectivity",
            category: Category::Modifier,
            params: vec![text("Attribute", "class")],
            eval: eval_connectivity,
        },
        NodeDef {
            kind: NodeKind::Group,
            label: "Group",
            category: Category::Modifier,
            params: vec![
                text("Group", "group1"),
                vector("Bounds min", Vec3::splat(-1.0)),
                vector("Bounds max", Vec3::ONE),
                boolean("Invert", false),
            ],
            eval: eval_group_bounds,
        },
        NodeDef {
            kind: NodeKind::GroupTransfer,
            label: "Group Transfer",
            category: Category::Combiner,
            params: vec![
                text("Group", "group1"),
                float("Distance", 0.0, 0.0, 1000.0),
                choice("Class", 0, &crate::sop_groups::GROUP_CLASSES_GUESS),
            ],
            eval: eval_group_transfer,
        },
        NodeDef {
            kind: NodeKind::PolyFrame,
            label: "PolyFrame",
            category: Category::Modifier,
            params: vec![
                text("Normal", "N"),
                text("Tangent", "tangentu"),
                text("Bitangent", "tangentv"),
                choice("Normal Source", 0, &["Point normals", "Face normals"]),
                choice("Edge", 0, &["Longest edge", "First edge", "Shortest edge"]),
                boolean("Orthogonal", true),
            ],
            eval: eval_poly_frame,
        },
        NodeDef {
            kind: NodeKind::AttributeInterpolate,
            label: "Attribute Interpolate",
            category: Category::Combiner,
            params: vec![
                text("Attribute", "height"),
                float("Distance", 0.0, 0.0, 1000.0),
            ],
            eval: eval_attribute_interpolate,
        },
        // ---- second batch: curves, polygons and topology ----------------------
        extra_def!(
            Sprite,
            "Sprite",
            Generator,
            vec![float("Size", 1.0, 0.01, 100.0)]
        ),
        extra_def!(
            PointGenerate,
            "Point Generate",
            Generator,
            vec![
                int("Count", 64, 1, 100_000),
                float("Radius", 1.0, 0.0, 100.0)
            ]
        ),
        extra_def!(
            Spiral,
            "Spiral",
            Generator,
            vec![
                float("Turns", 3.0, 0.1, 100.0),
                float("Radius", 1.0, 0.0, 100.0),
                int("Points", 128, 4, 4096)
            ]
        ),
        extra_def!(
            SuperQuad,
            "Super Quad",
            Generator,
            vec![
                int("Segments", 24, 4, 96),
                float("Exponent", 0.5, 0.05, 4.0)
            ]
        ),
        extra_def!(
            Starburst,
            "Starburst",
            Generator,
            vec![int("Points", 12, 3, 512), float("Radius", 1.0, 0.01, 100.0)]
        ),
        extra_def!(
            DrawCurve,
            "Draw Curve",
            Generator,
            vec![
                text("Points", "-1, 0, 0; 0, 0.5, 1; 1, 0, 0"),
                boolean("Closed", false)
            ]
        ),
        extra_def!(
            LSystem,
            "L-System",
            Generator,
            vec![
                int("Depth", 3, 1, 4),
                float("Angle", 25.0, 1.0, 90.0),
                float("Length", 0.5, 0.01, 10.0)
            ]
        ),
        extra_def!(
            PolyPath,
            "PolyPath",
            Modifier,
            vec![
                int("Start", 0, 0, 1_000_000),
                int("End", -1, -1, 1_000_000),
                boolean("Follow Edges", true),
                int("Divisions", 1, 1, 64),
                boolean("Closed", false),
                boolean("Reverse", false)
            ]
        ),
        extra_def!(
            PolyKnit,
            "PolyKnit",
            Modifier,
            vec![
                text("Group", ""),
                boolean("Close", false),
                boolean("Flip Alternate", false),
                int("Divisions", 1, 1, 16),
                boolean("Keep Curves", false)
            ]
        ),
        extra_def!(
            PolySpline,
            "PolySpline",
            Modifier,
            vec![int("Divisions", 4, 1, 16), boolean("Closed", false)]
        ),
        extra_def!(
            TriBezier,
            "Tri Bezier",
            Generator,
            vec![int("Divisions", 8, 1, 48)]
        ),
        extra_def!(
            CircleFromEdges,
            "Circle from Edges",
            Modifier,
            vec![float("Radius", 1.0, 0.01, 100.0)]
        ),
        extra_def!(
            CircleSpline,
            "Circle Spline",
            Generator,
            vec![float("Radius", 1.0, 0.01, 100.0), int("Points", 48, 3, 512)]
        ),
        extra_def!(
            CopyToCurves,
            "Copy to Curves",
            Combiner,
            vec![float("Scale", 0.2, 0.001, 100.0)]
        ),
        extra_def!(
            Instance,
            "Instance",
            Combiner,
            vec![float("Scale", 1.0, 0.001, 100.0)]
        ),
        extra_def!(
            Stitch,
            "Stitch",
            Modifier,
            vec![float("Distance", 0.01, 0.0001, 10.0)]
        ),
        NodeDef {
            kind: NodeKind::PolySplit,
            label: "PolySplit",
            category: Category::Modifier,
            params: vec![
                float("Position", 0.0, -1000.0, 1000.0),
                choice("Axis", 1, &AXES),
                choice("Mode", 0, &POLY_SPLIT_MODES),
                text("Group", ""),
            ],
            eval: eval_poly_split,
        },
        NodeDef {
            kind: NodeKind::PolyCut,
            label: "PolyCut",
            category: Category::Modifier,
            params: vec![
                float("Position", 0.0, -1000.0, 1000.0),
                choice("Axis", 1, &AXES),
                text("Group", ""),
            ],
            eval: eval_poly_cut,
        },
        NodeDef {
            kind: NodeKind::PolyDoctor,
            label: "PolyDoctor",
            category: Category::Modifier,
            params: vec![
                float("Distance", 0.0001, 0.000001, 1.0),
                boolean("Check normals", true),
                boolean("Fix", true),
            ],
            eval: eval_poly_doctor,
        },
        extra_def!(Triangulate2D, "Triangulate 2D", Modifier, Vec::new()),
        extra_def!(
            TriDivide,
            "TriDivide",
            Modifier,
            vec![int("Iterations", 1, 1, 3)]
        ),
        extra_def!(PolySoup, "PolySoup", Modifier, Vec::new()),
        NodeDef {
            kind: NodeKind::PolyBridge,
            label: "Poly Bridge",
            category: Category::Combiner,
            params: vec![
                text("Group A", ""),
                text("Group B", ""),
                int("Divisions", 1, 1, 64),
                float("Smoothness", 0.5, 0.0, 1.0),
                float("Twist", 0.0, -360.0, 360.0),
            ],
            eval: eval_poly_bridge,
        },
        extra_def!(
            PolyExpand2D,
            "Poly Expand 2D",
            Modifier,
            vec![
                text("Group", ""),
                float("Distance", 0.05, -10.0, 10.0),
                choice("Plane", 0, &["XZ (ground)", "XY", "YZ"]),
                boolean("Walls", true),
                boolean("Keep Original", true),
                text("Output Group", "border")
            ]
        ),
        extra_def!(
            PolyHinge,
            "PolyHinge",
            Modifier,
            vec![float("Angle", 20.0, -180.0, 180.0), text("Group", "")]
        ),
        extra_def!(PolyPatch, "PolyPatch", Modifier, Vec::new()),
        extra_def!(
            PolyLoft,
            "PolyLoft",
            Combiner,
            vec![int("Segments", 16, 2, 256)]
        ),
        extra_def!(
            Unsubdivide,
            "Unsubdivide",
            Modifier,
            vec![float("Distance", 0.01, 0.00001, 10.0)]
        ),
        extra_def!(
            EdgeDivide,
            "Edge Divide",
            Modifier,
            vec![int("Iterations", 1, 1, 3)]
        ),
        extra_def!(
            PointWeld,
            "Point Weld",
            Modifier,
            vec![float("Distance", 0.001, 0.000001, 10.0)]
        ),
        extra_def!(Chain, "Chain", Modifier, Vec::new()),
        extra_def!(
            ConnectAdjacentPieces,
            "Connect Adjacent Pieces",
            Combiner,
            vec![float("Distance", 0.5, 0.001, 100.0)]
        ),
        extra_def!(
            EdgeFracture,
            "Edge Fracture",
            Modifier,
            vec![text("Group", "")]
        ),
        extra_def!(SeparatePieces, "Separate Pieces", Modifier, Vec::new()),
        extra_def!(
            LinearReduce,
            "Linear Reduce",
            Modifier,
            vec![float("Tolerance", 0.001, 0.000001, 10.0)]
        ),
        extra_def!(ExtractContours, "Extract Contours", Modifier, Vec::new()),
        extra_def!(ExtractCentroid, "Extract Centroid", Modifier, Vec::new()),
        extra_def!(EnumeratePairs, "Enumerate Pairs", Modifier, Vec::new()),
        // ---- second batch: attributes and groups -------------------------------
        NodeDef {
            kind: NodeKind::AttributePromote,
            label: "Attribute Promote",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                text("To", "promoted"),
                choice("From class", 0, &ATTRIBUTE_CLASSES),
                choice("To class", 1, &ATTRIBUTE_CLASSES),
                choice("Method", 0, &ATTRIBUTE_PROMOTE_METHODS),
            ],
            eval: eval_attribute_promote,
        },
        extra_def!(
            AttributeSort,
            "Attribute Sort",
            Modifier,
            vec![text("Attribute", "height"), boolean("Descending", false)]
        ),
        extra_def!(
            AttributeFade,
            "Attribute Fade",
            Modifier,
            vec![
                text("Attribute", "height"),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                choice("Target", 0, &crate::sop_attr3::FADE_TARGETS),
                float("Constant", 0.0, -100000.0, 100000.0),
                vector("Constant vector", Vec3::ZERO),
                text("Second attribute", "height_b"),
                choice("Falloff", 0, &crate::sop_attr3::FADE_FALLOFFS),
                choice("Axis", 1, &AXES),
                vector("Point", Vec3::ZERO),
                float("Start", 0.0, -10000.0, 10000.0),
                float("End", 1.0, -10000.0, 10000.0),
                ramp_param("Ramp"),
                text("Output", ""),
                text("Group", ""),
            ]
        ),
        extra_def!(
            AttributeMirror,
            "Attribute Mirror",
            Modifier,
            vec![text("Attribute", "v"), choice("Axis", 0, &AXES)]
        ),
        extra_def!(
            AttributeCast,
            "Attribute Cast",
            Modifier,
            vec![
                text("Attribute", "height"),
                text("To", ""),
                choice("To Type", 0, &ATTRIBUTE_TYPES),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
            ]
        ),
        extra_def!(
            AttributeComposite,
            "Attribute Composite",
            Combiner,
            vec![
                choice("Operation", 0, &crate::sop_attr3::COMPOSITE_OPS),
                text("Attribute A", "height"),
                text("Attribute B", "height"),
                text("Attribute C", "z"),
                text("Output", "height_out"),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                float("Default A", 0.0, -100000.0, 100000.0),
                float("Default B", 0.0, -100000.0, 100000.0),
            ]
        ),
        extra_def!(
            AttributeSwap,
            "Attribute Swap",
            Modifier,
            vec![
                choice("Method", 0, &["Swap", "Move", "Copy"]),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                text("Source", "left_*"),
                text("Destination", "right_*")
            ]
        ),
        extra_def!(
            AttributeCombine,
            "Attribute Combine",
            Combiner,
            vec![
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                text("Group", ""),
                text("Destination", "combined"),
                text("Sources", "height width"),
                choice(
                    "Operation",
                    1,
                    &[
                        "Copy",
                        "Add",
                        "Subtract",
                        "Multiply",
                        "Divide",
                        "Average",
                        "Maximum",
                        "Minimum",
                        "Join Text"
                    ]
                ),
                float("Scale", 1.0, -100.0, 100.0),
                float("Add", 0.0, -100.0, 100.0),
                float("Blend", 1.0, 0.0, 1.0),
                text("Separator", ", "),
                boolean("Delete Sources", false)
            ]
        ),
        extra_def!(
            AttributeExpression,
            "Attribute Expression",
            Modifier,
            vec![
                text("VEXpression", "@height = @height * 1.0 + 0.0;"),
                choice("Class", 0, &["Point", "Primitive", "Vertex", "Detail"]),
                text("Group", ""),
                ramp_param("Ramp"),
            ]
        ),
        extra_def!(
            AttributeFill,
            "Attribute Fill",
            Modifier,
            vec![
                text("Attribute", "mask"),
                float("Value", 1.0, -10_000.0, 10_000.0),
                text("Group", "")
            ]
        ),
        extra_def!(
            AttributeRemap,
            "Attribute Remap",
            Modifier,
            vec![
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                text("Group", ""),
                text("Original Name", "height"),
                text("New Name", ""),
                float("Input Min", 0.0, -100.0, 100.0),
                float("Input Max", 1.0, -100.0, 100.0),
                float("Output Min", 0.0, -100.0, 100.0),
                float("Output Max", 1.0, -100.0, 100.0),
                choice("Out of Range", 0, &["Clamp", "Repeat", "Extrapolate"])
            ]
        ),
        extra_def!(
            AttributeReorient,
            "Attribute Reorient",
            Modifier,
            vec![text("Attribute", "v"), vector("Angles", Vec3::ZERO)]
        ),
        extra_def!(
            AttributeAdjustColor,
            "Attribute Adjust Color",
            Modifier,
            vec![
                float("Gain", 1.0, -10.0, 10.0),
                float("Offset", 0.0, -1.0, 1.0)
            ]
        ),
        extra_def!(
            DistanceAlongGeometry,
            "Distance along Geometry",
            Modifier,
            vec![int("Start", 0, 0, 100_000), text("Attribute", "dist")]
        ),
        extra_def!(
            DistanceFromGeometry,
            "Distance from Geometry",
            Combiner,
            vec![text("Attribute", "distance")]
        ),
        extra_def!(
            Proximity,
            "Proximity",
            Combiner,
            vec![text("Attribute", "proximity")]
        ),
        extra_def!(
            TransformByAttribute,
            "Transform By Attribute",
            Modifier,
            vec![text("Attribute", "v"), float("Scale", 1.0, -100.0, 100.0)]
        ),
        extra_def!(
            RestPosition,
            "Rest Position",
            Modifier,
            vec![text("Attribute", "rest")]
        ),
        extra_def!(
            BlastByAttribute,
            "Blast by Attribute",
            Modifier,
            vec![
                text("Attribute", "height"),
                float("Threshold", 1.0, -10_000.0, 10_000.0)
            ]
        ),
        extra_def!(
            AttributeTransferByUV,
            "Attribute Transfer by UV",
            Combiner,
            vec![
                text("Attribute", "height"),
                text("UV", "uv"),
                text("Target attribute", ""),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                text("Source UV", ""),
            ]
        ),
        extra_def!(ExtractTransform, "Extract Transform", Modifier, Vec::new()),
        extra_def!(
            GroupFindPath,
            "Group Find Path",
            Modifier,
            vec![
                int("Start", 0, 0, 100_000),
                int("End", 1, 0, 100_000),
                text("Group", "path")
            ]
        ),
        extra_def!(
            GroupRange,
            "Group Range",
            Modifier,
            vec![
                int("Start", 0, 0, 1_000_000),
                int("End", 10, 0, 1_000_000),
                text("Group", "range")
            ]
        ),
        extra_def!(
            GroupExpression,
            "Group Expression",
            Modifier,
            vec![
                text("Group", "selected"),
                text("VEXpression", "@height > 0.5"),
                choice("Class", 0, &GROUP_EXPRESSION_CLASSES),
                boolean("Merge", false),
                boolean("Invert", false),
            ]
        ),
        extra_def!(
            GroupInvert,
            "Group Invert",
            Modifier,
            vec![text("Group", "group1")]
        ),
        extra_def!(
            GroupPromote,
            "Group Promote",
            Modifier,
            vec![
                text("From", "group1"),
                text("To", "group2"),
                choice("From Class", 0, &crate::sop_groups::GROUP_CLASSES_GUESS),
                choice("To Class", 0, &crate::sop_groups::GROUP_CLASSES)
            ]
        ),
        extra_def!(
            GroupFromAttributeBoundary,
            "Group from Attribute Boundary",
            Modifier,
            vec![
                text("Attribute", "height"),
                float("Threshold", 0.5, -10_000.0, 10_000.0),
                text("Group", "boundary")
            ]
        ),
        extra_def!(
            GroupsFromName,
            "Groups from Name",
            Modifier,
            vec![text("Attribute", "height")]
        ),
        // ---- second batch: deformers, UVs and utility --------------------------
        extra_def!(
            Inflate,
            "Inflate",
            Modifier,
            vec![float("Distance", 0.05, -10.0, 10.0)]
        ),
        extra_def!(
            Deflate,
            "Deflate",
            Modifier,
            vec![float("Distance", 0.05, 0.0, 10.0)]
        ),
        extra_def!(
            Bulge,
            "Bulge",
            Modifier,
            vec![
                vector("Center", Vec3::ZERO),
                float("Radius", 1.0, 0.001, 100.0),
                float("Strength", 0.3, -10.0, 10.0)
            ]
        ),
        extra_def!(Shrinkwrap, "Shrinkwrap", Combiner, Vec::new()),
        extra_def!(Ray, "Ray", Combiner, vec![vector("Direction", Vec3::Y)]),
        extra_def!(
            SoftPeak,
            "Soft Peak",
            Modifier,
            vec![
                float("Distance", 0.2, -10.0, 10.0),
                float("Radius", 1.5, 0.001, 100.0),
                vector("Center", Vec3::ZERO)
            ]
        ),
        extra_def!(
            SoftTransform,
            "Soft Transform",
            Modifier,
            vec![
                vector("Translate", Vec3::new(0.0, 0.2, 0.0)),
                float("Radius", 2.0, 0.001, 100.0)
            ]
        ),
        extra_def!(
            DeltaMush,
            "DeltaMush",
            Modifier,
            vec![
                int("Iterations", 2, 1, 32),
                float("Strength", 0.5, 0.0, 1.0)
            ]
        ),
        extra_def!(
            EdgeRelax,
            "Edge Relax",
            Modifier,
            vec![
                int("Iterations", 2, 1, 64),
                float("Strength", 0.5, 0.0, 1.0)
            ]
        ),
        extra_def!(EdgeStraighten, "Edge Straighten", Modifier, Vec::new()),
        extra_def!(
            Laplacian,
            "Laplacian",
            Modifier,
            vec![
                int("Iterations", 2, 1, 64),
                float("Strength", 0.5, 0.0, 1.0)
            ]
        ),
        extra_def!(
            Comb,
            "Comb",
            Modifier,
            vec![
                vector("Direction", Vec3::Y),
                float("Frequency", 4.0, 0.0, 100.0),
                float("Amplitude", 0.1, -10.0, 10.0)
            ]
        ),
        extra_def!(
            WindingNumber,
            "Winding Number",
            Modifier,
            vec![text("Attribute", "inside")]
        ),
        extra_def!(
            Flatten,
            "Flatten",
            Modifier,
            vec![
                choice("Axis", 1, &AXES),
                float("Offset", 0.0, -100.0, 100.0)
            ]
        ),
        extra_def!(
            Fractal,
            "Fractal",
            Modifier,
            vec![
                float("Scale", 2.0, 0.001, 100.0),
                int("Octaves", 3, 1, 6),
                float("Amplitude", 0.2, -10.0, 10.0)
            ]
        ),
        extra_def!(
            Sculpt,
            "Sculpt",
            Modifier,
            vec![
                vector("Center", Vec3::ZERO),
                float("Radius", 1.0, 0.001, 100.0),
                float("Strength", 0.2, -10.0, 10.0)
            ]
        ),
        extra_def!(
            Trail,
            "Trail",
            Modifier,
            vec![float("Distance", 0.5, 0.001, 100.0)]
        ),
        extra_def!(
            SequenceBlend,
            "Sequence Blend",
            Combiner,
            vec![float("Blend", 0.5, 0.0, 1.0)]
        ),
        extra_def!(
            BlendShapes,
            "Blend Shapes",
            Combiner,
            vec![float("Blend", 0.5, 0.0, 1.0)]
        ),
        extra_def!(MatchSize, "Match Size", Combiner, Vec::new()),
        extra_def!(
            SwitchIf,
            "Switch-If",
            Combiner,
            vec![
                float("Value", 1.0, -1000.0, 1000.0),
                float("Threshold", 0.5, -1000.0, 1000.0)
            ]
        ),
        extra_def!(
            AttributeFromParameters,
            "Attribute from Parameters",
            Modifier,
            vec![
                text("Attribute", "value"),
                float("Value", 1.0, -1000.0, 1000.0)
            ]
        ),
        extra_def!(SplineCap, "Spline Cap", Modifier, Vec::new()),
        extra_def!(
            EdgeEqualize,
            "Edge Equalize",
            Modifier,
            vec![int("Iterations", 2, 1, 64)]
        ),
        extra_def!(
            Visibility,
            "Visibility",
            Modifier,
            vec![text("Group", ""), float("Value", 1.0, 0.0, 1.0)]
        ),
        NodeDef {
            kind: NodeKind::UvLayout,
            label: "UV Layout",
            category: Category::Modifier,
            params: vec![
                float("Padding", 0.01, 0.0, 0.45),
                text("Attribute", "uv"),
                text("Seam group", "seams"),
                boolean("Pack", true),
                boolean("Rotate to fit", true),
                choice(
                    "Texel density",
                    0,
                    &["Even texel density", "Normalize islands"],
                ),
            ],
            eval: eval_uv_layout,
        },
        NodeDef {
            kind: NodeKind::UvNoise,
            label: "UV Noise",
            category: Category::Modifier,
            params: vec![
                text("UV Attribute", "uv"),
                choice("Noise", 0, &UV_NOISE_TYPES),
                float("Amplitude", 0.05, 0.0, 0.5),
                float("Frequency", 4.0, 0.01, 100.0),
                int("Seed", 1, 0, 9999),
                boolean("Move U", true),
                boolean("Move V", true),
            ],
            eval: eval_uv_noise,
        },
        NodeDef {
            kind: NodeKind::UdimTiles,
            label: "UDIM Tiles",
            category: Category::Modifier,
            params: vec![
                text("UV Attribute", "uv"),
                text("Seam group", "seams"),
                int("Tiles U", 2, 1, 10),
                int("Tiles V", 1, 1, 10),
                float("Padding", 0.02, 0.0, 0.45),
            ],
            eval: eval_udim_tiles,
        },
        NodeDef {
            kind: NodeKind::UvBake,
            label: "UV Bake",
            category: Category::Modifier,
            params: vec![
                choice("Material", 0, &UV_BAKE_MATERIALS),
                color("Colour", Vec3::new(0.86, 0.42, 0.18)),
                choice("Resolution", 2, &UV_BAKE_RESOLUTIONS),
                int("Padding", 2, 0, 32),
                text("UV Attribute", "uv"),
                choice("Map", 0, &UV_BAKE_MAPS),
                int("Samples", 16, 1, 64),
                float("Distance", 1.0, 0.01, 1000.0),
                float("Strength", 1.0, 0.0, 10.0),
            ],
            eval: eval_uv_bake,
        },
        NodeDef {
            kind: NodeKind::TextureBorder,
            label: "Texture Border",
            category: Category::Modifier,
            params: vec![
                text("UV Attribute", "uv"),
                float("Width", 0.02, 0.0, 0.5),
                int("Segments", 1, 1, 8),
                text("Group", ""),
            ],
            eval: eval_texture_border,
        },
        NodeDef {
            kind: NodeKind::MaterialAssign,
            label: "Material Assign",
            category: Category::Modifier,
            params: vec![
                text("Group", ""),
                text("Material", ""),
                text("Texture", ""),
                text("UV Set", "uv"),
            ],
            eval: eval_material_assign,
        },
        extra_def!(
            UvTexture,
            "UV Texture",
            Modifier,
            vec![
                choice("Axis", 1, &AXES),
                float("Scale", 1.0, -100.0, 100.0),
                text("UV Attribute", "uv"),
                text("Second UV Attribute", "uv2")
            ]
        ),
        extra_def!(UvFuse, "UV Fuse", Modifier, vec![text("Attribute", "uv")]),
        NodeDef {
            kind: NodeKind::UvRelax,
            label: "UV Relax",
            category: Category::Modifier,
            params: vec![
                int("Iterations", 2, 1, 64),
                text("Attribute", "uv"),
                text("Seam group", "seams"),
                float("Strength", 0.5, 0.0, 1.0),
            ],
            eval: eval_uv_relax,
        },
        extra_def!(
            UvPelt,
            "UV Pelt",
            Modifier,
            vec![
                vector("Center", Vec3::ZERO),
                float("Radius", 2.0, 0.001, 100.0),
                text("UV Attribute", "uv")
            ]
        ),
        NodeDef {
            kind: NodeKind::UvAutoSeam,
            label: "UV Auto Seam",
            category: Category::Modifier,
            params: vec![
                float("Angle", 60.0, 0.0, 180.0),
                text("Seam group", "seams"),
            ],
            eval: eval_uv_auto_seam,
        },
        extra_def!(CurveIntersect, "Curve Intersect", Modifier, Vec::new()),
        extra_def!(UnpackPoints, "Unpack Points", Modifier, Vec::new()),
        extra_def!(
            EdgeTransport,
            "Edge Transport",
            Modifier,
            vec![text("Attribute", "height")]
        ),
        // ---- third batch: topology, subdivision, UVs and terrain ----------------
        NodeDef {
            kind: NodeKind::Topology,
            label: "Topology",
            category: Category::Modifier,
            params: vec![text("Group prefix", "topo"), text("Seed edge", "0-1")],
            eval: eval_topology,
        },
        NodeDef {
            kind: NodeKind::Repair,
            label: "Repair",
            category: Category::Modifier,
            params: vec![
                float("Weld distance", 0.001, 0.0, 1.0),
                boolean("Weld points", true),
                boolean("Fix winding", true),
            ],
            eval: eval_repair,
        },
        NodeDef {
            kind: NodeKind::CatmullClark,
            label: "Catmull-Clark",
            category: Category::Modifier,
            params: vec![int("Iterations", 1, 1, 2), text("Crease edge group", "")],
            eval: eval_catmull_clark,
        },
        NodeDef {
            kind: NodeKind::SplinePrimitive,
            label: "Spline Primitives",
            category: Category::Generator,
            params: vec![
                choice(
                    "Shape",
                    0,
                    &[
                        "Square", "Circle", "Triangle", "Pentagon", "Grid", "Star", "Line",
                    ],
                ),
                float("Size", 1.5, 0.01, 100.0),
            ],
            eval: eval_spline_primitive,
        },
        NodeDef {
            kind: NodeKind::SplineNetwork,
            label: "Spline Network",
            category: Category::Generator,
            params: vec![
                text(
                    "Points",
                    "0.0, 0.0, 0.0; 1.6, 0.0, 0.3; 3.2, 0.0, 0.0; 3.4, 0.0, 1.6; 3.2, 0.0, 3.2; 1.6, 0.0, 2.8; 0.0, 0.0, 3.2; 0.1, 0.0, 1.5",
                ),
                text("Curves", "0, 1, 2; 2, 3, 4; 4, 5, 6; 6, 7, 0"),
            ],
            eval: eval_spline_network,
        },
        NodeDef {
            kind: NodeKind::SplinePatches,
            label: "Spline Patches",
            category: Category::Modifier,
            params: vec![int("Divisions", 4, 2, 16), boolean("Freeze", false)],
            eval: eval_spline_patches,
        },
        NodeDef {
            kind: NodeKind::CurveEdit,
            label: "Curve Edit",
            category: Category::Modifier,
            params: vec![
                choice("Operation", 1, &crate::sop_curve_tools::OPERATIONS),
                int("Curve", -1, -1, 999),
                text("Points", ""),
                boolean("Closed", false),
                int("Segments", 8, 1, 256),
                float("First", 0.0, 0.0, 1.0),
                float("Last", 1.0, 0.0, 1.0),
                int("Iterations", 2, 1, 64),
                float("Strength", 0.5, 0.0, 1.0),
                float("Tolerance", 0.1, 0.0, 10.0),
                float("Length", 1.0, -100.0, 100.0),
                choice("Axis", 1, &AXES),
                float("Plane", 0.0, -1000.0, 1000.0),
            ],
            eval: eval_curve_edit,
        },
        NodeDef {
            kind: NodeKind::Subdivision,
            label: "Subdivision",
            category: Category::Modifier,
            params: vec![
                choice("Scheme", 0, &["Catmull-Clark", "Loop"]),
                int("Iterations", 2, 1, 6),
                choice("Output", 0, &["Subdivided", "Limit"]),
                text("Edge Creases", ""),
                float("Crease Weight", 1.0, 0.0, 1.0),
                text("Vertex Creases", ""),
                float("Vertex Weight", 1.0, 0.0, 1.0),
                choice("Display", 0, &["Smooth", "Cage", "Smooth + Cage"]),
            ],
            eval: eval_subdivision,
        },
        NodeDef {
            kind: NodeKind::UvPack,
            label: "UV Pack",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "uv"),
                float("Margin", 0.02, 0.0, 0.45),
                int("UDIM U", 0, 0, 9),
                int("UDIM V", 0, 0, 9),
            ],
            eval: eval_uv_pack,
        },
        NodeDef {
            kind: NodeKind::Heightfield,
            label: "Heightfield",
            category: Category::Generator,
            params: vec![
                float("Size", 10.0, 0.1, 100.0),
                int("Resolution", 64, 1, 256),
                float("Height", 1.5, 0.0, 100.0),
                float("Frequency", 1.0, 0.01, 20.0),
                int("Octaves", 4, 1, 8),
                int("Seed", 1, 0, 9999),
                boolean("Ridged", false),
                text("Sculpt layers", ""),
                choice("Brush", 0, &crate::sculpt::BRUSH_NAMES),
                float("Brush radius", 1.5, 0.05, 50.0),
                float("Brush strength", 0.6, 0.0, 1.0),
                float("Brush falloff", 0.7, 0.0, 1.0),
                choice("Symmetry", 0, &crate::sculpt::SYMMETRY_NAMES),
                int("Terrace steps", 5, 1, 32),
            ],
            eval: eval_heightfield,
        },
        NodeDef {
            kind: NodeKind::Erode,
            label: "Erode",
            category: Category::Modifier,
            params: vec![
                int("Iterations", 8, 1, 128),
                float("Strength", 0.5, 0.0, 1.0),
                float("Talus", 0.01, 0.0, 10.0),
            ],
            eval: eval_erode,
        },
        NodeDef {
            kind: NodeKind::HeightfieldNoise,
            label: "Heightfield Noise",
            category: Category::Generator,
            params: vec![
                choice("Pattern", 0, &["Perlin", "Simplex", "Worley"]),
                int("Resolution", 65, 2, 1024),
                float("World size", 10.0, 0.1, 200.0),
                float("Height scale", 1.0, 0.0, 100.0),
                float("Frequency", 1.0, 0.001, 20.0),
                int("Octaves", 4, 1, 8),
                float("Lacunarity", 2.0, 1.0, 4.0),
                float("Gain", 0.5, 0.0, 1.0),
                int("Seed", 1, 0, 9999),
                vec2("Offset", glam::Vec2::ZERO),
            ],
            eval: eval_heightfield_noise,
        },
        NodeDef {
            kind: NodeKind::HeightfieldPattern,
            label: "Heightfield Pattern",
            category: Category::Generator,
            params: vec![
                choice("Shape", 0, &["Cone", "Ridge", "Island", "Ramp"]),
                int("Resolution", 65, 2, 1024),
                float("World size", 10.0, 0.1, 200.0),
                float("Height scale", 1.0, 0.0, 100.0),
                vec2("Center", glam::Vec2::ZERO),
                float("Radius", 4.0, 0.01, 100.0),
                float("Falloff", 1.0, 0.1, 4.0),
                float("Angle", 0.0, -180.0, 180.0),
            ],
            eval: eval_heightfield_pattern,
        },
        NodeDef {
            kind: NodeKind::HeightfieldBlur,
            label: "Heightfield Blur",
            category: Category::Modifier,
            params: vec![
                int("Radius", 2, 1, 64),
                int("Iterations", 1, 1, 32),
                float("Strength", 0.6, 0.0, 1.0),
            ],
            eval: eval_heightfield_blur,
        },
        NodeDef {
            kind: NodeKind::HeightfieldAdjust,
            label: "Heightfield Adjust",
            category: Category::Modifier,
            params: vec![
                float("From min", 0.0, -1000.0, 1000.0),
                float("From max", 1.0, -1000.0, 1000.0),
                float("To min", 0.0, -1000.0, 1000.0),
                float("To max", 1.0, -1000.0, 1000.0),
                float("Multiply", 1.0, -100.0, 100.0),
                float("Add", 0.0, -100.0, 100.0),
                float("Clamp min", 0.0, -1000.0, 1000.0),
                float("Clamp max", 1.0, -1000.0, 1000.0),
                boolean("Invert", false),
            ],
            eval: eval_heightfield_adjust,
        },
        NodeDef {
            kind: NodeKind::HeightfieldMaskSlope,
            label: "Heightfield Mask by Slope",
            category: Category::Modifier,
            params: vec![text("Attribute", "mask"), boolean("Invert", false)],
            eval: eval_heightfield_mask_slope,
        },
        NodeDef {
            kind: NodeKind::HeightfieldMaskHeight,
            label: "Heightfield Mask by Height",
            category: Category::Modifier,
            params: vec![
                float("Min height", 0.0, -1000.0, 1000.0),
                float("Max height", 1.0, -1000.0, 1000.0),
                boolean("Invert", false),
                text("Attribute", "mask"),
            ],
            eval: eval_heightfield_mask_height,
        },
        NodeDef {
            kind: NodeKind::HeightfieldMaskCurvature,
            label: "Heightfield Mask by Curvature",
            category: Category::Modifier,
            params: vec![
                float("Scale", 1.0, 0.0, 100.0),
                boolean("Invert", false),
                text("Attribute", "mask"),
            ],
            eval: eval_heightfield_mask_curvature,
        },
        NodeDef {
            kind: NodeKind::HeightfieldHydraulicErosion,
            label: "Heightfield Hydraulic Erosion",
            category: Category::Modifier,
            params: vec![
                int("Particles", 20000, 1, 500_000),
                int("Max steps", 32, 1, 256),
                float("Inertia", 0.05, 0.0, 1.0),
                float("Sediment capacity", 4.0, 0.0, 50.0),
                float("Erode rate", 0.3, 0.0, 1.0),
                float("Deposit rate", 0.3, 0.0, 1.0),
                float("Evaporation", 0.01, 0.0, 1.0),
                float("Gravity", 4.0, 0.0, 50.0),
                float("Brush radius", 3.0, 0.5, 16.0),
                int("Seed", 1, 0, 9999),
            ],
            eval: eval_heightfield_hydraulic,
        },
        NodeDef {
            kind: NodeKind::HeightfieldThermalErosion,
            label: "Heightfield Thermal Erosion",
            category: Category::Modifier,
            params: vec![
                float("Talus angle", 35.0, 0.1, 89.0),
                int("Iterations", 32, 1, 512),
                float("Rate", 0.5, 0.0, 1.0),
            ],
            eval: eval_heightfield_thermal,
        },
        NodeDef {
            kind: NodeKind::HeightfieldSlump,
            label: "Heightfield Slump",
            category: Category::Modifier,
            params: vec![
                float("Talus angle", 30.0, 0.1, 89.0),
                int("Iterations", 48, 1, 512),
                float("Rate", 0.5, 0.0, 1.0),
            ],
            eval: eval_heightfield_slump,
        },
        NodeDef {
            kind: NodeKind::HeightfieldToMesh,
            label: "Heightfield to Mesh",
            category: Category::Modifier,
            params: vec![int("Resolution reduction", 0, 0, 4)],
            eval: eval_heightfield_to_mesh,
        },
        NodeDef {
            kind: NodeKind::ScatterOnHeightfield,
            label: "Scatter on Heightfield",
            category: Category::Modifier,
            params: vec![
                choice(
                    "Density mask",
                    0,
                    &["Slope", "Height", "Curvature", "Attribute"],
                ),
                float("Min mask", 0.0, 0.0, 1.0),
                float("Max mask", 1.0, 0.0, 1.0),
                int("Count", 400, 1, 100_000),
                float("Min spacing", 0.2, 0.0, 100.0),
                int("Seed", 1, 0, 9999),
                float("Point scale", 1.0, 0.01, 100.0),
                text("Attribute", "mask"),
            ],
            eval: eval_scatter_heightfield,
        },
        NodeDef {
            kind: NodeKind::FluidSource,
            label: "Fluid Source",
            category: Category::Generator,
            params: vec![
                vector("Box size", Vec3::new(1.4, 1.2, 1.4)),
                vector("Center", Vec3::new(0.0, 1.7, 0.0)),
                int("Preview points", 5, 1, 12),
                int("Seed", 2, 0, 9999),
            ],
            eval: eval_fluid_source,
        },
        NodeDef {
            kind: NodeKind::FluidSolve,
            label: "Fluid Solve",
            category: Category::Modifier,
            params: vec![
                float("Frame", 24.0, 0.0, 10000.0),
                int("Particle count", 700, 8, 4096),
                vector("Container size", Vec3::new(3.2, 3.2, 3.2)),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Viscosity", 0.06, 0.0, 1.0),
                float("Surface tension", 0.25, 0.0, 5.0),
                int("Substeps", 2, 1, 4),
                boolean("Manual Time", false),
                int("Start frame", 1, 1, 10000),
                int("End frame", 36, 1, 10000),
                float("FPS", 24.0, 1.0, 240.0),
                int("Seed", 5, 0, 9999),
                int("Pressure iterations", 3, 1, 8),
                text("Cache path", "stream_fluid"),
                boolean("Resume", false),
                boolean("Write", false),
            ],
            eval: eval_fluid_solve,
        },
        NodeDef {
            kind: NodeKind::FluidToPoints,
            label: "Fluid to Points",
            category: Category::Modifier,
            params: vec![
                float("Radius scale", 1.0, 0.1, 10.0),
                boolean("Speed color", true),
            ],
            eval: eval_fluid_to_points,
        },
        NodeDef {
            kind: NodeKind::FluidSurface,
            label: "Fluid Surface",
            category: Category::Modifier,
            params: vec![
                int("Resolution", 26, 8, 48),
                float("Blob radius", 0.32, 0.001, 100.0),
                float("Threshold", 0.12, 0.001, 10.0),
            ],
            eval: eval_fluid_surface,
        },
        NodeDef {
            kind: NodeKind::ClothGrid,
            label: "Cloth Grid",
            category: Category::Generator,
            params: vec![
                float("Width", 2.4, 0.05, 100.0),
                float("Depth", 2.4, 0.05, 100.0),
                int("Columns", 24, 2, 128),
                int("Rows", 24, 2, 128),
                vector("Center", Vec3::new(0.0, 1.9, 0.0)),
            ],
            eval: eval_cloth_grid,
        },
        NodeDef {
            kind: NodeKind::ClothPin,
            label: "Cloth Pin",
            category: Category::Modifier,
            params: vec![
                choice(
                    "Pin set",
                    0,
                    &["Corners", "Border", "Centre", "Row", "Column"],
                ),
                text("Group", "pin"),
            ],
            eval: eval_cloth_pin,
        },
        NodeDef {
            kind: NodeKind::ClothSolve,
            label: "Cloth Solve",
            category: Category::Modifier,
            params: vec![
                float("Frame", 30.0, 0.0, 10000.0),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Stiffness", 0.9, 0.02, 1.0),
                int("Iterations", 8, 1, 32),
                float("Damping", 0.03, 0.0, 0.99),
                int("Substeps", 2, 1, 4),
                float("FPS", 24.0, 1.0, 240.0),
                boolean("Manual Time", false),
                int("Start frame", 1, 1, 10000),
                int("End frame", 48, 1, 10000),
                float("Ground", 0.0, -100.0, 100.0),
                vector("Sphere center", Vec3::new(0.0, 0.8, 0.0)),
                float("Sphere radius", 0.8, 0.0, 100.0),
                float("Friction", 0.35, 0.0, 1.0),
                text("Cache path", "stream_cloth"),
                boolean("Resume", false),
                boolean("Write", false),
            ],
            eval: eval_cloth_solve,
        },
        NodeDef {
            kind: NodeKind::Wind,
            label: "Wind",
            category: Category::Generator,
            params: vec![
                vector("Wind force", Vec3::new(1.2, 0.0, 0.6)),
                float("Turbulence", 0.8, 0.0, 20.0),
                float("Noise scale", 1.6, 0.01, 20.0),
                float("Noise speed", 1.2, 0.0, 20.0),
                int("Seed", 7, 0, 9999),
            ],
            eval: eval_wind,
        },
        NodeDef {
            kind: NodeKind::Fracture,
            label: "Fracture",
            category: Category::Modifier,
            params: vec![
                int("Piece count", 12, 1, 128),
                int("Seed", 3, 0, 9999),
                float("Jitter", 0.35, 0.0, 1.0),
                float("Clustering", 0.35, 0.0, 1.0),
                vector("Impact point", Vec3::ZERO),
                float("Impact radius", 0.8, 0.0, 100.0),
                float("Impact bias", 0.0, 0.0, 1.0),
                float("Min piece volume", 0.0002, 0.0, 100.0),
                boolean("Color pieces", true),
                choice("Output", 0, &["Merged mesh", "Packed fragments"]),
                boolean("Cut plane", false),
                vector("Plane origin", Vec3::ZERO),
                vector("Plane normal", Vec3::Y),
                text("Interior material", "interior"),
                boolean("Repair cells", true),
            ],
            eval: eval_fracture,
        },
        NodeDef {
            kind: NodeKind::FracturePoints,
            label: "Fracture Points",
            category: Category::Modifier,
            params: vec![
                float("Radius scale", 1.0, 0.05, 10.0),
                boolean("Color by piece", true),
            ],
            eval: eval_fracture_points,
        },
        NodeDef {
            kind: NodeKind::FractureConfigure,
            label: "Fracture Configure",
            category: Category::Modifier,
            params: vec![
                float("Breaking force", 3.0, 0.0, 100000.0),
                float("Bond radius", 0.12, 0.001, 100.0),
                float("Stiffness", 0.9, 0.0, 10.0),
                float("Damping", 0.15, 0.0, 10.0),
                float("Breaking distance", 0.0, 0.0, 1000.0),
                float("Max distance", 0.0, 0.0, 1000.0),
            ],
            eval: eval_fracture_configure,
        },
        NodeDef {
            kind: NodeKind::Glue,
            label: "Glue",
            category: Category::Modifier,
            params: vec![
                float("Break impulse", 3.0, 0.0, 1000.0),
                float("Bond radius", 0.12, 0.001, 100.0),
            ],
            eval: eval_glue,
        },
        NodeDef {
            kind: NodeKind::ConstraintNetwork,
            label: "Constraint Network",
            category: Category::Modifier,
            params: vec![
                choice(
                    "Constraint type",
                    0,
                    &["Pin", "Hinge", "Spring", "Glue", "Soft"],
                ),
                text("Group", ""),
                float("Max distance", 1.0, 0.0, 1000.0),
                float("Stiffness", 0.9, 0.0, 10.0),
                float("Damping", 0.15, 0.0, 10.0),
                float("Breaking impulse", 2.0, 0.0, 10000.0),
                float("Breaking distance", 0.35, 0.0, 1000.0),
                vector("Hinge axis", Vec3::Y),
                float("Angle min", -45.0, -360.0, 360.0),
                float("Angle max", 45.0, -360.0, 360.0),
                int("Target point", -1, -1, 1000000),
                float("Falloff", 0.0, 0.0, 1000.0),
            ],
            eval: eval_constraint_network,
        },
        NodeDef {
            kind: NodeKind::CollisionGround,
            label: "Collision Ground",
            category: Category::Generator,
            params: vec![
                float("Height", 0.0, -100.0, 100.0),
                float("Friction", 0.45, 0.0, 1.0),
                float("Restitution", 0.2, 0.0, 1.0),
                boolean("Preview", true),
            ],
            eval: eval_collision_ground,
        },
        NodeDef {
            kind: NodeKind::RbdSolve,
            label: "RBD Solve",
            category: Category::Modifier,
            params: vec![
                float("Frame", 24.0, 0.0, 10000.0),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Ground", 0.0, -100.0, 100.0),
                vector("Sphere center", Vec3::new(0.0, 0.8, 0.0)),
                float("Sphere radius", 0.0, 0.0, 100.0),
                float("Restitution", 0.2, 0.0, 1.0),
                float("Friction", 0.45, 0.0, 1.0),
                boolean("Manual Time", false),
                float("Damping", 0.08, 0.0, 0.99),
                int("Substeps", 3, 1, 4),
                float("FPS", 24.0, 1.0, 240.0),
                int("Start frame", 1, 1, 10000),
                int("End frame", 60, 1, 10000),
                int("Seed", 5, 0, 9999),
                text("Cache path", "stream_rbd"),
                boolean("Resume", false),
                boolean("Write", false),
                choice("Piece collision", 0, &["Convex hull", "Mesh"]),
                boolean("Show glue", true),
            ],
            eval: eval_rbd_solve,
        },
        NodeDef {
            kind: NodeKind::Ocean,
            label: "Ocean",
            category: Category::Generator,
            params: vec![
                float("Size", 20.0, 0.1, 200.0),
                int("Resolution", 64, 1, 256),
                float("Amplitude", 0.5, 0.0, 10.0),
                float("Choppiness", 0.6, 0.0, 1.0),
                float("Speed", 1.0, 0.0, 10.0),
                float("Time", 0.0, 0.0, 1000.0),
                int("Seed", 1, 0, 9999),
            ],
            eval: eval_ocean,
        },
        NodeDef {
            kind: NodeKind::Hair,
            label: "Hair Generate",
            category: Category::Modifier,
            params: vec![
                int("Guides", 200, 1, 2000),
                int("Segments", 8, 2, 64),
                float("Length", 0.4, 0.001, 10.0),
                float("Clump", 0.2, 0.0, 1.0),
                float("Frizz", 0.05, 0.0, 1.0),
                float("Thickness", 0.005, 0.0001, 0.2),
                int("Seed", 1, 0, 9999),
            ],
            eval: eval_hair,
        },
        NodeDef {
            kind: NodeKind::HairGrow,
            label: "Hair Grow",
            category: Category::Generator,
            params: vec![
                float("Density", 220.0, 1.0, 20000.0),
                int("Segments", 8, 2, 64),
                float("Length", 0.45, 0.001, 10.0),
                float("Length variance", 0.3, 0.0, 0.9),
                float("Width", 0.008, 0.0001, 0.5),
                float("Tip width", 0.001, 0.0, 0.5),
                float("Lift", 1.0, 0.0, 4.0),
                float("Droop", 0.35, 0.0, 2.0),
                int("Seed", 1, 0, 99999),
                float("Clump", 0.0, 0.0, 1.0),
                int("Clumps", 12, 1, 256),
                int("Curve ID offset", 0, 0, 1000000),
            ],
            eval: crate::groom::eval_hair_grow,
        },
        NodeDef {
            kind: NodeKind::HairComb,
            label: "Hair Comb",
            category: Category::Modifier,
            params: vec![
                vector("Direction", Vec3::new(1.0, 0.15, 0.0)),
                float("Strength", 45.0, 0.0, 180.0),
                float("Falloff", 1.2, 0.1, 4.0),
                text("Mask", "mask"),
                text("Group", ""),
                choice("Mode", 0, &["Bend", "Move", "Rotate"]),
                float("Distance", 0.15, 0.0, 10.0),
                float("Angle", 45.0, -360.0, 360.0),
            ],
            eval: crate::groom::eval_hair_comb,
        },
        NodeDef {
            kind: NodeKind::HairBrush,
            label: "Hair Brush",
            category: Category::Modifier,
            params: vec![
                choice("Mode", 0, &["Push", "Pull", "Smooth"]),
                vector("Center", Vec3::ZERO),
                float("Radius", 0.35, 0.01, 10.0),
                float("Strength", 0.5, 0.0, 1.0),
                float("Falloff", 1.0, 0.1, 4.0),
                text("Mask", "mask"),
                text("Group", ""),
            ],
            eval: crate::groom::eval_hair_brush,
        },
        NodeDef {
            kind: NodeKind::HairClump,
            label: "Hair Clump",
            category: Category::Modifier,
            params: vec![
                int("Clumps", 24, 1, 256),
                float("Strength", 0.65, 0.0, 1.0),
                float("Falloff", 2.0, 0.1, 8.0),
                float("Shape", 0.5, 0.0, 1.0),
                text("Mask", "mask"),
                text("Group", ""),
            ],
            eval: crate::groom::eval_hair_clump,
        },
        NodeDef {
            kind: NodeKind::HairFrizz,
            label: "Hair Frizz",
            category: Category::Modifier,
            params: vec![
                float("Amplitude", 0.03, 0.0, 2.0),
                float("Frequency", 7.0, 0.1, 50.0),
                float("Falloff", 1.5, 0.1, 4.0),
                int("Seed", 1, 0, 99999),
                text("Mask", "mask"),
                text("Group", ""),
            ],
            eval: crate::groom::eval_hair_frizz,
        },
        NodeDef {
            kind: NodeKind::HairNoise,
            label: "Hair Noise",
            category: Category::Modifier,
            params: vec![
                float("Amplitude", 0.03, 0.0, 2.0),
                float("Frequency", 5.0, 0.1, 50.0),
                float("Strength", 1.0, 0.0, 1.0),
                float("Falloff", 1.5, 0.1, 4.0),
                int("Seed", 1, 0, 99999),
                text("Mask", "mask"),
                text("Group", ""),
            ],
            eval: crate::groom::eval_hair_noise,
        },
        NodeDef {
            kind: NodeKind::HairWidth,
            label: "Hair Width",
            category: Category::Modifier,
            params: vec![
                float("Width", 0.008, 0.0001, 0.5),
                float("Tip width", 0.001, 0.0, 0.5),
                text("Mask", "mask"),
                text("Group", ""),
            ],
            eval: crate::groom::eval_hair_width,
        },
        NodeDef {
            kind: NodeKind::HairInterp,
            label: "Hair Interpolation",
            category: Category::Modifier,
            params: vec![
                int("Hair count", 2000, 1, 50000),
                int("Segments", 8, 2, 64),
                int("Seed", 1, 0, 99999),
                text("Mask", "mask"),
                text("Group", ""),
                float("Strand density", 1.0, 0.1, 4.0),
                float("Width scale", 1.0, 0.05, 4.0),
                float("Width", 0.0, 0.0, 0.5),
                float("Tip width", 0.0, 0.0, 0.5),
                int("Curve ID offset", 0, 0, 1000000),
            ],
            eval: crate::groom::eval_hair_interp,
        },
        NodeDef {
            kind: NodeKind::HairCache,
            label: "Hair Cache",
            category: Category::Modifier,
            params: vec![
                choice("Mode", 0, &["Save", "Load"]),
                text("File", "groom.groom"),
                choice("Storage", 0, &["Single file", "Per frame"]),
                int("Frame", -1, -1, 100000),
            ],
            eval: crate::groom::eval_hair_cache,
        },
        NodeDef {
            kind: NodeKind::HairSkin,
            label: "Hair Skin",
            category: Category::Modifier,
            params: vec![
                text("Group", ""),
                text("Mask", "mask"),
                float("Blend", 1.0, 0.0, 1.0),
                int("Skin samples", 3, 1, 8),
            ],
            eval: crate::groom::eval_hair_skin,
        },
        NodeDef {
            kind: NodeKind::Wire,
            label: "Wire",
            category: Category::Modifier,
            params: vec![
                float("Time", 0.0, 0.0, 1000.0),
                int("Segments", 16, 2, 256),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Stiffness", 0.8, 0.0, 1.0),
                int("Iterations", 8, 1, 32),
                boolean("Pin start", true),
                boolean("Pin end", true),
                boolean("Manual Time", false),
                float("Elasticity", 0.8, 0.0, 1.0),
                float("Plasticity", 0.0, 0.0, 1.0),
                float("Collider radius", 0.0, 0.0, 20.0),
                vector("Collider center", Vec3::new(0.0, 1.0, 0.0)),
            ],
            eval: eval_wire,
        },
        NodeDef {
            kind: NodeKind::BezierSurface,
            label: "Bezier Surface",
            category: Category::Generator,
            params: vec![
                float("Size", 4.0, 0.01, 100.0),
                int("Rows", 16, 1, 128),
                int("Columns", 16, 1, 128),
                float("Curvature", 0.25, -10.0, 10.0),
                float("Twist", 0.0, -10.0, 10.0),
            ],
            eval: eval_bezier_surface,
        },
        NodeDef {
            kind: NodeKind::AttributeConvert,
            label: "Attribute Convert",
            category: Category::Modifier,
            params: vec![
                text("Name", "mask"),
                choice("From", 0, &["Point", "Vertex", "Primitive", "Detail"]),
                choice("To", 2, &["Point", "Vertex", "Primitive", "Detail"]),
                text("To name", "mask"),
                boolean("Keep original", true),
            ],
            eval: eval_attribute_convert,
        },
        NodeDef {
            kind: NodeKind::Volume,
            label: "Volume",
            category: Category::Modifier,
            params: vec![
                int("Resolution", 16, 4, 48),
                float("Blob radius", 0.6, 0.001, 100.0),
                float("Threshold", 0.2, 0.001, 10.0),
                choice("Source", 0, &["Box", "Sphere", "Input"]),
                vector("Size", Vec3::ONE),
                text("Field", "density"),
                float("Voxel Size", 0.0, 0.0, 10.0),
                choice("Display", 0, &["Slice", "Box"]),
            ],
            eval: eval_volume,
        },
        NodeDef {
            kind: NodeKind::Mpm,
            label: "MPM",
            category: Category::Generator,
            params: vec![
                float("Frame", 24.0, 1.0, 10000.0),
                choice("Material", 0, &crate::softbody::MATERIALS),
                int("Particles", 1200, 16, 12000),
                int("Grid resolution", 24, 8, 48),
                float("Domain size", 2.0, 0.2, 20.0),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Friction", 0.55, 0.0, 1.0),
                float("Cohesion", 0.0, 0.0, 5000.0),
                float("Hardening", 10.0, 0.0, 20.0),
                float("Young's modulus", 30000.0, 100.0, 200000.0),
                float("Poisson ratio", 0.2, 0.0, 0.49),
                float("Plasticity", 0.025, 0.0, 0.5),
                float("Viscosity", 0.05, 0.0, 2.0),
                float("Density", 300.0, 1.0, 5000.0),
                text("Group", ""),
                int("Substeps", 2, 1, 32),
                float("CFL", 0.8, 0.05, 2.0),
                float("Floor", 0.0, -100.0, 100.0),
                int("Start frame", 1, 1, 10000),
                int("End frame", 48, 1, 10000),
                float("FPS", 24.0, 1.0, 240.0),
                int("Seed", 1, 0, 100000),
                boolean("Manual Time", false),
            ],
            eval: eval_mpm,
        },
        NodeDef {
            kind: NodeKind::Fem,
            label: "FEM",
            category: Category::Modifier,
            params: vec![
                float("Frame", 24.0, 1.0, 10000.0),
                choice("Material", 0, &crate::softbody::FEM_MATERIALS),
                int("Resolution", 5, 2, 10),
                float("Gravity", -9.8, -100.0, 100.0),
                float("Young's modulus", 2500.0, 100.0, 200000.0),
                float("Poisson ratio", 0.42, 0.0, 0.49),
                float("Density", 1000.0, 1.0, 20000.0),
                float("Damping", 0.12, 0.0, 1.0),
                float("Plasticity", 0.0, 0.0, 0.5),
                float("Friction", 0.35, 0.0, 1.0),
                float("Floor", 0.0, -100.0, 100.0),
                text("Pin group", ""),
                int("Substeps", 2, 1, 32),
                float("CFL", 0.8, 0.05, 2.0),
                int("Start frame", 1, 1, 10000),
                int("End frame", 48, 1, 10000),
                float("FPS", 24.0, 1.0, 240.0),
                boolean("Manual Time", false),
            ],
            eval: eval_fem,
        },
        NodeDef {
            kind: NodeKind::Crowd,
            label: "Crowd",
            category: Category::Generator,
            params: vec![
                float("Time", 0.0, 0.0, 1000.0),
                int("Agents", 40, 1, 2000),
                float("Ring radius", 6.0, 0.1, 100.0),
                vector("Goal", Vec3::ZERO),
                float("Speed", 1.6, 0.0, 20.0),
                float("Separation", 0.8, 0.0, 10.0),
                int("Seed", 1, 0, 9999),
                boolean("Manual Time", false),
            ],
            eval: eval_crowd,
        },
        NodeDef {
            kind: NodeKind::Rig,
            label: "Rig",
            category: Category::Modifier,
            params: vec![
                int("Bones", 6, 1, 32),
                float("Bend", 0.0, -180.0, 180.0),
                float("Twist", 0.0, -180.0, 180.0),
                vector("Offset", Vec3::ZERO),
                float("Falloff", 3.0, 1.0, 12.0),
            ],
            eval: eval_rig,
        },
        NodeDef {
            kind: NodeKind::Skeleton,
            label: "Skeleton",
            category: Category::Generator,
            params: vec![
                int("Joints", 4, 1, 64),
                float("Spacing", 0.8, 0.05, 10.0),
                choice(
                    "Parent",
                    0,
                    &["Chain", "Parent attribute", "Nearest earlier"],
                ),
                vector("Root", Vec3::new(0.0, 0.0, 0.0)),
                text("Name prefix", "joint"),
                float("Joint radius", 0.07, 0.005, 1.0),
            ],
            eval: eval_skeleton,
        },
        NodeDef {
            kind: NodeKind::Capture,
            label: "Capture",
            category: Category::Modifier,
            params: vec![
                choice("Method", 0, &["Distance", "Nearest bone"]),
                int("Max influences", 4, 1, 8),
                float("Falloff", 2.0, 0.1, 16.0),
                float("Reach", 0.0, 0.0, 20.0),
                text("Group", ""),
            ],
            eval: eval_capture,
        },
        NodeDef {
            kind: NodeKind::RigPose,
            label: "Rig Pose",
            category: Category::Modifier,
            params: vec![
                float("Frame", 24.0, 1.0, 10000.0),
                text("Clip", ""),
                int("FK joint", 1, 0, 63),
                vector("FK rotate", Vec3::ZERO),
                vector("FK translate", Vec3::ZERO),
                boolean("IK", false),
                int("IK joint", 3, 0, 63),
                vector("IK target", Vec3::new(1.0, 1.5, 0.0)),
                int("IK chain", 3, 1, 64),
                int("IK iterations", 24, 1, 128),
                float("IK tolerance", 0.001, 0.0001, 1.0),
                float("IK weight", 1.0, 0.0, 1.0),
                boolean("Show handles", true),
                boolean("Manual Time", false),
            ],
            eval: eval_rig_pose,
        },
        NodeDef {
            kind: NodeKind::PointDeform,
            label: "Point Deform",
            category: Category::Modifier,
            params: vec![
                text("Group", ""),
                float("Blend", 1.0, 0.0, 1.0),
                choice("Rest skeleton", 0, &["From capture", "Input 3"]),
            ],
            eval: eval_point_deform,
        },
        NodeDef {
            kind: NodeKind::ApexRig,
            label: "APEX Rig",
            category: Category::Modifier,
            params: vec![
                float("Frame", 24.0, 1.0, 10000.0),
                text("Graph", ""),
                boolean("Manual Time", false),
            ],
            eval: eval_apex_rig,
        },
        NodeDef {
            kind: NodeKind::UvSmooth,
            label: "UV Smooth",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "uv"),
                int("Iterations", 4, 1, 64),
                float("Strength", 0.5, 0.0, 1.0),
            ],
            eval: eval_uv_smooth,
        },
        NodeDef {
            kind: NodeKind::UvStitch,
            label: "UV Stitch",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "uv"),
                text("Seam group", "seams"),
                float("Threshold", 0.05, 0.0, 2.0),
            ],
            eval: eval_uv_stitch,
        },
        NodeDef {
            kind: NodeKind::UvTransfer,
            label: "UV Transfer",
            category: Category::Combiner,
            params: vec![
                text("Attribute", "uv"),
                choice("Mode", 0, &UV_TRANSFER_MODES),
                float("Distance", 0.0, 0.0, 1000.0),
            ],
            eval: eval_uv_transfer,
        },
        NodeDef {
            kind: NodeKind::AttributeVisualise,
            label: "Attribute Visualise",
            category: Category::Modifier,
            params: vec![
                text("Attribute", "height"),
                choice("Class", 0, &ATTRIBUTE_CLASSES),
                choice("Palette", 0, &ATTRIBUTE_PALETTES),
                float("Range min", 0.0, -1000.0, 1000.0),
                float("Range max", 1.0, -1000.0, 1000.0),
                boolean("Auto range", true),
            ],
            eval: eval_attribute_visualise,
        },
        // ---- batch 16: point clouds ---------------------------------------------
        NodeDef {
            kind: NodeKind::PointCloud,
            label: "Point Cloud",
            category: Category::Generator,
            params: vec![
                int("Count", 1024, 1, 1_000_000),
                choice("Shape", 0, crate::pointcloud::SHAPES),
                float("Radius", 1.0, 0.01, 100.0),
                int("Seed", 1, 0, 100_000),
                float("Point size", 0.03, 0.001, 5.0),
                choice("Colour", 1, crate::pointcloud::COLOURS),
            ],
            eval: eval_point_cloud,
        },
        NodeDef {
            kind: NodeKind::PointCloudSurface,
            label: "Point Cloud Scatter",
            category: Category::Generator,
            params: vec![
                int("Count", 2048, 1, 500_000),
                int("Seed", 1, 0, 100_000),
                float("Point size", 0.025, 0.001, 5.0),
                choice("Colour", 1, crate::pointcloud::COLOURS),
            ],
            eval: eval_point_cloud_surface,
        },
        NodeDef {
            kind: NodeKind::PointCloudFilter,
            label: "Point Cloud Filter",
            category: Category::Modifier,
            params: vec![
                float("Density", 1.0, 0.0, 1.0),
                float("Radius", 0.2, 0.0, 100.0),
                int("Min neighbours", 0, 0, 10_000),
                int("Max neighbours", 0, 0, 100_000),
                int("Seed", 1, 0, 100_000),
            ],
            eval: eval_point_cloud_filter,
        },
        NodeDef {
            kind: NodeKind::PointCloudMerge,
            label: "Point Cloud Merge",
            category: Category::Combiner,
            params: vec![int("Inputs", 2, 2, 8)],
            eval: eval_point_cloud_merge,
        },
        NodeDef {
            kind: NodeKind::PointCloudToPoints,
            label: "Point Cloud to Points",
            category: Category::Modifier,
            params: vec![boolean("Add ID", true)],
            eval: eval_point_cloud_to_points,
        },
        NodeDef {
            kind: NodeKind::AttributeFromPointCloud,
            label: "Attribute from Point Cloud",
            category: Category::Modifier,
            params: vec![
                text("Attributes", "*"),
                choice("Transfer", 0, crate::pointcloud::TRANSFERS),
                float("Radius", 0.35, 0.001, 100.0),
                float("Falloff", 2.0, 0.05, 16.0),
                int("Max points", 16, 1, 256),
            ],
            eval: eval_attribute_from_point_cloud,
        },
        NodeDef {
            kind: NodeKind::GeoData,
            label: "Geometry Data",
            category: Category::Modifier,
            params: vec![
                choice("Operation", 0, &GEO_DATA_OPERATIONS),
                choice("Class", 0, &GEO_DATA_CLASSES),
                text("Name", "mass"),
                choice("Type", 0, &ATTRIBUTE_TYPES),
                text("Default", "0"),
                text("Pattern", ""),
                text("Value", ""),
                choice("To Class", 0, &GEO_DATA_PROMOTE),
                text("New name", ""),
            ],
            eval: eval_geo_data,
        },
        NodeDef {
            kind: NodeKind::CurveSurfaceQuery,
            label: "Curve/Surface Query",
            category: Category::Combiner,
            params: vec![
                choice("Mode", 0, &crate::curve_query::MODES),
                vector("Position", Vec3::ZERO),
                float("Start", 0.0, 0.0, 10000.0),
                float("End", 1.0, 0.0, 10000.0),
                vector("Up", Vec3::Y),
                float("Twist", 0.0, -720.0, 720.0),
                float("U", 0.5, 0.0, 1.0),
                float("V", 0.5, 0.0, 1.0),
                int("Samples", 48, 2, 512),
            ],
            eval: crate::curve_query::eval_query,
        },
    ]
}

// ---- inspector ----------------------------------------------------------------

/// Draw the parameter editor for a node. Returns `true` when a value or a key
/// changed. Editing an animated channel keys it at `frame`.
pub fn params_ui(
    ui: &mut egui::Ui,
    kind: NodeKind,
    values: &mut Values,
    anim: &mut Anim,
    frame: f32,
) -> bool {
    params_ui_subset(ui, kind, values, anim, frame, None)
}

/// One group of parameters, in sheet order. The DOP pane uses this to show
/// each microsolver with only the parameters that solver owns; the Parameters
/// pane passes `None` and gets every row.
pub fn params_ui_subset(
    ui: &mut egui::Ui,
    kind: NodeKind,
    values: &mut Values,
    anim: &mut Anim,
    frame: f32,
    keep: Option<&[usize]>,
) -> bool {
    params_ui_inner(ui, kind, values, anim, frame, None, &[], keep, false)
}

/// Parameter editor with parameter expressions. A parameter that carries an
/// expression shows the expression field in place of its ordinary control, so
/// the field accepts expressions that re-evaluate on every cook. `spare` holds
/// the node's spare channels, which expressions can read by name. With
/// `keep` only those parameter indices are shown. Every row's label carries the
/// searchable parameter help as a tooltip.
#[allow(clippy::too_many_arguments)]
pub fn params_ui_expr(
    ui: &mut egui::Ui,
    kind: NodeKind,
    values: &mut Values,
    anim: &mut Anim,
    frame: f32,
    expr: &mut Vec<(u32, String)>,
    spare: &[(String, f32)],
    keep: Option<&[usize]>,
) -> bool {
    params_ui_inner(ui, kind, values, anim, frame, Some(expr), spare, keep, true)
}

#[allow(clippy::too_many_arguments)]
fn params_ui_inner(
    ui: &mut egui::Ui,
    kind: NodeKind,
    values: &mut Values,
    anim: &mut Anim,
    frame: f32,
    mut expr: Option<&mut Vec<(u32, String)>>,
    spare: &[(String, f32)],
    keep: Option<&[usize]>,
    show_help: bool,
) -> bool {
    let def = def(kind);
    let mut changed = false;
    for (index, schema) in def.params.iter().enumerate() {
        if keep.is_some_and(|keep| !keep.contains(&index)) {
            continue;
        }
        if index >= values.0.len() {
            values.0 = defaults(kind).0;
        }
        let base = anim::channel(index, 0);
        let mut value_changed = false;
        let mut anim_changed = false;
        let help_text = if show_help {
            crate::help::param_help(kind, index)
        } else {
            None
        };

        // The Heightfield "Sculpt layers" parameter stores the encoded layer
        // stack, a long data blob. Never show that blob as a text field: show
        // a readable summary of the real layer stack instead (the Sculpt
        // Layers window and the Scene View HUD edit and show the layers).
        if kind == NodeKind::Heightfield && index == crate::sculpt::P_SCULPT {
            let summary = match crate::sculpt::SculptDoc::decode(values.string(index)) {
                Some(doc) => {
                    let names: Vec<String> = doc
                        .layers
                        .iter()
                        .rev()
                        .map(|layer| {
                            if layer.mask {
                                format!("[mask] {}", layer.name)
                            } else {
                                layer.name.clone()
                            }
                        })
                        .collect();
                    format!(
                        "{} layers, {}x{} grid, top to bottom: {}",
                        doc.layers.len(),
                        doc.samples(),
                        doc.samples(),
                        names.join(" / ")
                    )
                }
                None => "No sculpt layers yet. Paint in the Scene View with the Sculpt tool."
                    .to_string(),
            };
            param_row(ui, schema.label, help_text.as_deref(), |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(summary)
                            .font(theme::micro())
                            .color(theme::text_muted()),
                    )
                    .wrap(),
                );
            });
            continue;
        }

        // A parameter with an expression edits that expression in place of its
        // ordinary control: the field accepts the expression and the cook
        // re-evaluates it on every frame.
        if let Some(list) = expr.as_deref_mut()
            && let Some(position) = list
                .iter()
                .position(|(channel, _)| *channel as usize == index)
        {
            let mut remove = false;
            let mut dirty = false;
            param_row(ui, schema.label, help_text.as_deref(), |ui| {
                if ui
                    .add(
                        TextInput::new(&mut list[position].1)
                            .hint("expression, e.g. sin($F * 0.1) * 2"),
                    )
                    .changed()
                {
                    dirty = true;
                }
                if ui
                    .add(opencodepers_ui::Button::subtle("x"))
                    .on_hover_text("Remove the expression and use the stored value again")
                    .clicked()
                {
                    remove = true;
                }
            });
            if let Err(error) = crate::expr::evaluate(&list[position].1, frame, spare) {
                ui.label(
                    egui::RichText::new(format!("{error} · the stored value is used"))
                        .font(theme::micro())
                        .color(theme::down()),
                );
            }
            if remove {
                list.remove(position);
                dirty = true;
            }
            if dirty {
                changed = true;
            }
            continue;
        }

        // The Python SOP script uses the same wrapped editor as a VEX snippet.
        if kind == NodeKind::PythonSop && index == 0 {
            if let Value::Text(value) = &mut values.0[index] {
                value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    ui::code_editor(ui, value, 6, "Python").changed()
                });
            }
            changed |= value_changed;
            continue;
        }

        if kind == NodeKind::PythonSop && index == 2 {
            ui.label(
                egui::RichText::new("ITERATION")
                    .font(theme::body_small())
                    .color(theme::text_muted()),
            );
        }

        // The CVEX snippet gets a wrapped editor and a status line, like the
        // error lines of the CHOP and COP VEX nodes.
        if matches!(kind, NodeKind::Cvex | NodeKind::CvexFur) && index == 0 {
            if let Value::Text(value) = &mut values.0[index] {
                value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    ui::code_editor(ui, value, 4, "VEXpression").changed()
                });
                let (status, color) = match crate::cvex::last_error() {
                    Some(error) => (error, theme::down()),
                    None => ("No error".to_string(), theme::text_muted()),
                };
                ui.label(
                    egui::RichText::new(status)
                        .font(theme::body_small())
                        .color(color),
                );
            }
            changed |= value_changed;
            continue;
        }

        // The light type has six choices, which is wider than the inspector;
        // a compact drop-down keeps the snippet editors inside the pane.
        if matches!(kind, NodeKind::Light | NodeKind::ObjLight) && index == 0 {
            let options = schema.options;
            let selected = values.ev(0).min(options.len().saturating_sub(1));
            value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                let mut chosen = selected;
                let width = (ui.available_width() - 6.0).clamp(80.0, 150.0);
                if ui::select(
                    ui,
                    &format!("light-type-{index}"),
                    &mut chosen,
                    options,
                    width,
                ) {
                    if let Value::Enum(value) = &mut values.0[index] {
                        *value = chosen;
                    }
                    true
                } else {
                    false
                }
            });
            changed |= value_changed;
            continue;
        }

        // Lights and light objects get wrapped VEX light and shadow editors,
        // each with the same flat status line as the material pane.
        if matches!(kind, NodeKind::Light | NodeKind::ObjLight) {
            let (shader_index, vex_index, shadow_index, shadow_vex_index) =
                if kind == NodeKind::Light {
                    (
                        LIGHT_P_SHADER,
                        LIGHT_P_VEX,
                        LIGHT_P_SHADOW,
                        LIGHT_P_SHADOW_VEX,
                    )
                } else {
                    (
                        OBJ_LIGHT_P_SHADER,
                        OBJ_LIGHT_P_VEX,
                        OBJ_LIGHT_P_SHADOW,
                        OBJ_LIGHT_P_SHADOW_VEX,
                    )
                };
            if index == vex_index || index == shadow_vex_index {
                if let Value::Text(value) = &mut values.0[index] {
                    value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                        let rows = if index == vex_index { 5 } else { 3 };
                        ui::code_editor(ui, value, rows, "VEXpression").changed()
                    });
                }
                let selected = if index == vex_index {
                    values.iv(shader_index) == 1
                } else {
                    values.iv(shadow_index) == 1
                };
                let (status, color) = if selected {
                    let (source, label) = if index == vex_index {
                        (values.string(vex_index).to_string(), "VEX Light")
                    } else {
                        (values.string(shadow_vex_index).to_string(), "VEX Shadow")
                    };
                    match crate::light::status(&source, label) {
                        Some(error) => (error, theme::down()),
                        None => ("No error".to_string(), theme::text_muted()),
                    }
                } else {
                    ("No error".to_string(), theme::text_muted())
                };
                ui.label(
                    egui::RichText::new(status)
                        .font(theme::body_small())
                        .color(color),
                );
                changed |= value_changed;
                continue;
            }
        }

        // Material VEX snippets get a wrapped editor; the surface row also
        // carries the flat status line shown by the material pane.
        if kind == NodeKind::MatNetwork
            && (index == crate::shader::P_VEXPRESSION || index == crate::shader::P_DISPLACEMENT)
        {
            if let Value::Text(value) = &mut values.0[index] {
                value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    let rows = if index == crate::shader::P_VEXPRESSION {
                        5
                    } else {
                        4
                    };
                    ui::code_editor(ui, value, rows, "VEXpression").changed()
                });
            }
            if index == crate::shader::P_VEXPRESSION {
                let (status, color) = if values.iv(crate::shader::P_TYPE) == 1 {
                    match crate::shader::compile_values(values) {
                        Err(error) => (error, theme::down()),
                        Ok(_) => ("No error".to_string(), theme::text_muted()),
                    }
                } else {
                    ("No error".to_string(), theme::text_muted())
                };
                ui.label(
                    egui::RichText::new(status)
                        .font(theme::body_small())
                        .color(color),
                );
            }
            changed |= value_changed;
            continue;
        }

        match &mut values.0[index] {
            Value::Float(value) => {
                let animated = anim.contains_key(&base);
                // Show the evaluated value at the current frame, not the raw
                // base value stored underneath the animation.
                let mut shown = anim
                    .get(&base)
                    .and_then(|curve| curve.value(frame))
                    .unwrap_or(*value);
                let (edited, keyed) = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    let lo = f64::from(schema.min);
                    let hi = f64::from(schema.max);
                    let step = ((hi - lo) / 100.0).clamp(0.001, 1.0);
                    let mut shown64 = f64::from(shown);
                    // Reserve room for the key diamond after the value box so
                    // the number box and diamond are never clipped by the pane.
                    let key_width = 22.0;
                    let width = (ui.available_width() - key_width).max(120.0);
                    let edited = ui
                        .allocate_ui_with_layout(
                            egui::Vec2::new(width, ui.spacing().interact_size.y),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| ui::slider_value(ui, "", &mut shown64, lo..=hi, step, 2),
                        )
                        .inner;
                    shown = shown64 as f32;
                    let keyed = key_editor(ui, anim, base, frame, shown);
                    (edited, keyed)
                });
                if edited {
                    *value = shown;
                    if animated {
                        let _ = anim
                            .entry(base)
                            .or_insert_with(Channel::default)
                            .set(frame, shown);
                        anim_changed = true;
                    }
                }
                if keyed && !anim.contains_key(&base) {
                    *value = shown;
                }
                value_changed = edited;
                anim_changed |= keyed;
            }
            Value::Int(value) => {
                let animated = anim.contains_key(&base);
                let mut shown = anim
                    .get(&base)
                    .and_then(|curve| curve.value(frame))
                    .map(|value| value.round() as i32)
                    .unwrap_or(*value);
                let (edited, keyed) = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    let mut shown64 = f64::from(shown);
                    let lo = f64::from(schema.min);
                    let hi = f64::from(schema.max);
                    let edited = ui::stepper(ui, &mut shown64, lo..=hi, 1.0, 0, 78.0);
                    shown = shown64.round() as i32;
                    let keyed = key_editor(ui, anim, base, frame, shown as f32);
                    (edited, keyed)
                });
                if edited {
                    *value = shown;
                    if animated {
                        let _ = anim
                            .entry(base)
                            .or_insert_with(Channel::default)
                            .set(frame, shown as f32);
                        anim_changed = true;
                    }
                }
                if keyed && !anim.contains_key(&base) {
                    *value = shown;
                }
                value_changed = edited;
                anim_changed |= keyed;
            }
            Value::Bool(value) => {
                value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    ui.add(Toggle::new(value).label("")).changed()
                });
            }
            Value::Enum(value) => {
                value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    let options = schema.options;
                    if options.is_empty() {
                        return false;
                    }
                    let mut selected = (*value).min(options.len() - 1);
                    // Short option lists stay a segmented bar. Long lists such
                    // as the Curve Edit Operation menu use the searchable
                    // dropdown, because a segmented bar clips them in the
                    // narrow Parameters pane.
                    let changed = if options.len() > 6 {
                        ui::select(
                            ui,
                            &format!("node-enum-{index}"),
                            &mut selected,
                            options,
                            (ui.available_width() - 4.0).clamp(100.0, 180.0),
                        )
                    } else {
                        let segments: Vec<Segment> =
                            options.iter().map(|label| Segment::new(label)).collect();
                        ui.add(Segmented::new(&mut selected, &segments)).changed()
                    };
                    if changed {
                        *value = selected;
                    }
                    changed
                });
            }
            Value::Color(value) => {
                value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    color_editor(ui, &format!("node-colour-{index}"), value)
                });
            }
            Value::Text(value) => {
                value_changed = param_row(ui, schema.label, help_text.as_deref(), |ui| {
                    ui.add(TextInput::new(value).hint("Text")).changed()
                });
                // Visible failure for the file asset: missing, unreadable and
                // malformed files all render empty, so say which one happened.
                if kind == NodeKind::File && !value.trim().is_empty() {
                    if let Some(error) = file_status(value.trim()) {
                        ui.label(
                            egui::RichText::new(format!(
                                "{error} · this node renders empty geometry"
                            ))
                            .font(theme::body_small())
                            .color(theme::down()),
                        );
                    }
                }
                if kind == NodeKind::PythonSop {
                    ui.label(
                        egui::RichText::new(crate::python::status_text())
                            .font(theme::body_small())
                            .color(if crate::python::available() {
                                theme::text_muted()
                            } else {
                                theme::down()
                            }),
                    );
                    if let Some(error) = crate::python::last_error() {
                        ui.label(
                            egui::RichText::new(error)
                                .font(theme::body_small())
                                .color(theme::down()),
                        );
                    }
                }
                if kind == NodeKind::FileCache {
                    if let Some(error) = crate::cache::last_error() {
                        ui.label(
                            egui::RichText::new(format!(
                                "{error} · this node returns its input unchanged"
                            ))
                            .font(theme::body_small())
                            .color(theme::down()),
                        );
                    }
                }
                if kind == NodeKind::AttributeWrangle && !value.trim().is_empty() {
                    if let Err(error) = crate::vex::compile(value) {
                        ui.label(
                            egui::RichText::new(format!(
                                "{error} · this node returns its input unchanged"
                            ))
                            .font(theme::body_small())
                            .color(theme::down()),
                        );
                    } else if let Some(error) = crate::vex::last_error() {
                        ui.label(
                            egui::RichText::new(format!(
                                "{error} · this node returns its input unchanged"
                            ))
                            .font(theme::body_small())
                            .color(theme::down()),
                        );
                    }
                }
            }
            Value::Vec3(value) => {
                let components = schema.components.clamp(1, 3);
                let mut shown = [value.x, value.y, value.z];
                for component in 0..components {
                    let channel = anim::channel(index, component);
                    if let Some(resolved) = anim.get(&channel).and_then(|curve| curve.value(frame))
                    {
                        shown[component] = resolved;
                    }
                }
                let mut edits = [false; 3];
                let mut keyed = false;
                if ui.available_width() < 420.0 {
                    // Narrow inspector: the caption sits above three compact
                    // axis rows, one field and one key diamond each.
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.label(
                            egui::RichText::new(schema.label)
                                .font(theme::body_small())
                                .color(theme::text_muted()),
                        );
                        for component in 0..components {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(["X", "Y", "Z"][component])
                                        .font(theme::label_medium())
                                        .color(theme::text_muted()),
                                );
                                edits[component] = theme::number_field_sized(
                                    ui,
                                    &mut shown[component],
                                    schema.step,
                                    88.0,
                                );
                                let channel = anim::channel(index, component);
                                keyed |= key_editor(ui, anim, channel, frame, shown[component]);
                            });
                        }
                    });
                } else {
                    param_row(ui, schema.label, help_text.as_deref(), |ui| {
                        ui.horizontal(|ui| {
                            for component in 0..components {
                                edits[component] =
                                    theme::number_field(ui, &mut shown[component], schema.step);
                                let axis = ["X", "Y", "Z"][component];
                                ui.label(
                                    egui::RichText::new(axis)
                                        .font(theme::label_small())
                                        .color(theme::text_muted()),
                                );
                                let channel = anim::channel(index, component);
                                keyed |= key_editor(ui, anim, channel, frame, shown[component]);
                            }
                        });
                    });
                }
                for component in 0..components {
                    let channel = anim::channel(index, component);
                    if edits[component] {
                        value_changed = true;
                        match component {
                            0 => value.x = shown[component],
                            1 => value.y = shown[component],
                            _ => value.z = shown[component],
                        }
                        if anim.contains_key(&channel) {
                            let _ = anim
                                .entry(channel)
                                .or_insert_with(Channel::default)
                                .set(frame, shown[component]);
                            anim_changed = true;
                        }
                    }
                    if keyed && !anim.contains_key(&channel) {
                        match component {
                            0 => value.x = shown[component],
                            1 => value.y = shown[component],
                            _ => value.z = shown[component],
                        }
                        value_changed = true;
                    }
                }
                anim_changed |= keyed;
            }
            Value::Ramp(stops) => {
                value_changed = ramp_editor(ui, schema.label, help_text.as_deref(), stops);
            }
        }

        changed |= value_changed || anim_changed;
    }
    changed
}

/// A settings row: quiet label on the left, control filling the rest.
fn param_row<R>(
    ui: &mut egui::Ui,
    label: &str,
    help: Option<&str>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let tooltip = help.unwrap_or(label);
    // Narrow inspector: stack the caption above full-width controls so vectors
    // and key diamonds never overflow the pane.
    if ui.available_width() < theme::COMPACT_INSPECTOR_WIDTH {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                egui::RichText::new(label.to_uppercase())
                    .font(theme::label_small())
                    .extra_letter_spacing(0.5)
                    .color(theme::text_muted()),
            )
            .on_hover_text(tooltip);
            ui.horizontal(|ui| add(ui)).inner
        })
        .inner
    } else {
        ui.horizontal(|ui| {
            ui.set_min_height(theme::ROW_DENSE);
            // A wide docs inspector has room for full parameter names; the
            // compact 84 px column would cut labels such as "Hard Edge
            // Preservation" short inside a 500+ px pane.
            let label_width = if ui.available_width() > 400.0 {
                140.0
            } else {
                84.0
            };
            ui.add_sized(
                [label_width, 20.0],
                egui::Label::new(
                    egui::RichText::new(label)
                        .font(theme::body_small())
                        .color(theme::text_muted()),
                )
                .truncate(),
            )
            .on_hover_text(tooltip);
            add(ui)
        })
        .inner
    }
}

/// Index of the ramp stop nearest to `pos` within the handle radius.
fn nearest_ramp_stop(stops: &[(f32, f32)], plot: egui::Rect, pos: egui::Pos2) -> Option<usize> {
    stops
        .iter()
        .enumerate()
        .map(|(index, (t, value))| {
            let center = egui::pos2(
                plot.left() + plot.width() * t.clamp(0.0, 1.0),
                plot.bottom() - plot.height() * value.clamp(0.0, 1.0),
            );
            (index, center.distance(pos))
        })
        .filter(|(_, distance)| *distance <= 12.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// Editable ramp curve. Drag a stop to move it, double-click the graph to add
/// a stop at that point, and use the fields or the x buttons to set or remove
/// stops. The curve uses Full Spectrum tokens so it reads in light and dark.
fn ramp_editor(
    ui: &mut egui::Ui,
    label: &str,
    help: Option<&str>,
    stops: &mut Vec<(f32, f32)>,
) -> bool {
    let mut changed = false;
    if stops.len() < 2 {
        *stops = vec![(0.0, 0.0), (1.0, 1.0)];
        changed = true;
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    param_row(ui, label, help, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            let width = (ui.available_width() - 8.0).clamp(120.0, 280.0);
            let height = 62.0;
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::click_and_drag());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, egui::CornerRadius::same(3), theme::bg_canvas());
            painter.rect_stroke(
                rect,
                egui::CornerRadius::same(3),
                egui::Stroke::new(1.0, theme::border_subtle()),
                egui::StrokeKind::Inside,
            );
            let pad = 7.0_f32;
            let plot = egui::Rect::from_min_max(
                rect.min + egui::vec2(pad, pad),
                rect.max - egui::vec2(pad, pad),
            );
            for step in 1..4 {
                let x = plot.left() + plot.width() * step as f32 / 4.0;
                painter.line_segment(
                    [egui::pos2(x, plot.top()), egui::pos2(x, plot.bottom())],
                    egui::Stroke::new(1.0, theme::border_subtle().gamma_multiply(0.6)),
                );
            }
            let point = |t: f32, value: f32| {
                egui::pos2(
                    plot.left() + plot.width() * t.clamp(0.0, 1.0),
                    plot.bottom() - plot.height() * value.clamp(0.0, 1.0),
                )
            };
            let mut line: Vec<egui::Pos2> = Vec::with_capacity(41);
            for step in 0..=40 {
                let t = step as f32 / 40.0;
                line.push(point(t, crate::vex::sample_ramp(stops, t)));
            }
            painter.add(egui::Shape::line(
                line,
                egui::Stroke::new(1.5, theme::accent()),
            ));
            let mut drag_stop = if response.dragged() || response.clicked() {
                response
                    .interact_pointer_pos()
                    .and_then(|pos| nearest_ramp_stop(stops, plot, pos))
            } else {
                None
            };
            if response.dragged()
                && let Some(index) = drag_stop
                && let Some(pos) = response.interact_pointer_pos()
                && index < stops.len()
            {
                let t = ((pos.x - plot.left()) / plot.width().max(1.0)).clamp(0.0, 1.0);
                let value = ((plot.bottom() - pos.y) / plot.height().max(1.0)).clamp(0.0, 1.0);
                stops[index] = (t, value);
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                drag_stop = stops.iter().position(|(s, _)| (*s - t).abs() < 1e-6);
                changed = true;
            }
            if response.double_clicked()
                && let Some(pos) = response.interact_pointer_pos()
                && nearest_ramp_stop(stops, plot, pos).is_none()
                && stops.len() < 16
            {
                let t = ((pos.x - plot.left()) / plot.width().max(1.0)).clamp(0.0, 1.0);
                stops.push((t, crate::vex::sample_ramp(stops, t).clamp(0.0, 1.0)));
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                changed = true;
            }
            for (index, (t, value)) in stops.iter().enumerate() {
                let center = point(*t, *value);
                let radius = if drag_stop == Some(index) { 5.0 } else { 4.0 };
                painter.circle_filled(center, radius, theme::accent());
                painter.circle_stroke(center, 5.5, egui::Stroke::new(1.0, theme::bg_canvas()));
            }
            let _ = response.on_hover_text(
                "Drag a stop to shape the ramp. Double-click the graph to add a stop.",
            );
            let count = stops.len();
            let mut remove: Option<usize> = None;
            ui.horizontal_wrapped(|ui| {
                for (index, (t, value)) in stops.iter_mut().enumerate() {
                    let mut position = *t;
                    let mut amount = *value;
                    if theme::number_field_sized(ui, &mut position, 0.05, 44.0) {
                        *t = position.clamp(0.0, 1.0);
                        changed = true;
                    }
                    if theme::number_field_sized(ui, &mut amount, 0.05, 44.0) {
                        *value = amount.clamp(0.0, 1.0);
                        changed = true;
                    }
                    if count > 2
                        && ui
                            .add(opencodepers_ui::Button::subtle("x"))
                            .on_hover_text("Remove this stop")
                            .clicked()
                    {
                        remove = Some(index);
                    }
                }
            });
            if let Some(index) = remove {
                stops.remove(index);
                changed = true;
            }
            if stops.len() < 16 && ui.add(opencodepers_ui::Button::subtle("+ Stop")).clicked() {
                let last = stops.last().copied().unwrap_or((0.0, 0.0));
                let t = (last.0 + 0.25).min(1.0);
                stops.push((t, crate::vex::sample_ramp(stops, t)));
                stops.sort_by(|a, b| a.0.total_cmp(&b.0));
                changed = true;
            }
        });
    });
    if changed {
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    changed
}

/// A small diamond that sets a key at `frame` (Alt-click removes it).
pub(crate) fn key_editor(
    ui: &mut egui::Ui,
    anim: &mut Anim,
    channel: u32,
    frame: f32,
    value: f32,
) -> bool {
    let has_key = anim.get(&channel).is_some_and(|curve| curve.has_key(frame));
    let has_any = anim.get(&channel).is_some_and(|curve| !curve.is_empty());
    let (rect, response) = ui.allocate_exact_size(egui::vec2(18.0, 22.0), egui::Sense::click());
    let center = rect.center();
    let radius = 4.2;
    let points = vec![
        egui::pos2(center.x, center.y - radius),
        egui::pos2(center.x + radius, center.y),
        egui::pos2(center.x, center.y + radius),
        egui::pos2(center.x - radius, center.y),
    ];
    let painter = ui.painter();
    if response.hovered() {
        painter.circle_filled(center, 8.0, theme::accent().gamma_multiply(0.12));
    }
    match (has_key, has_any) {
        (true, _) => {
            painter.add(egui::Shape::convex_polygon(
                points,
                theme::accent(),
                egui::Stroke::NONE,
            ));
        }
        (false, true) => {
            painter.add(egui::Shape::closed_line(
                points,
                egui::Stroke::new(1.4, theme::accent()),
            ));
        }
        (false, false) => {
            painter.add(egui::Shape::closed_line(
                points,
                egui::Stroke::new(1.0, theme::border_strong().gamma_multiply(0.85)),
            ));
        }
    }

    let mut changed = false;
    if response.clicked() {
        let alt = ui.input(|input| input.modifiers.alt);
        if alt {
            if let Some(curve) = anim.get_mut(&channel) {
                curve.remove(frame);
                if curve.is_empty() {
                    anim.remove(&channel);
                }
                changed = true;
            }
        } else {
            let curve = anim.entry(channel).or_insert_with(Channel::default);
            curve.set(frame, value);
            changed = true;
        }
    }
    response.on_hover_text(format!(
        "Key at frame {:.0} (Alt-click removes)\nValue {:.2}",
        frame, value
    ));
    changed
}

fn color_editor(ui: &mut egui::Ui, id_salt: &str, color: &mut Vec3) -> bool {
    let mut rgb = [color.x, color.y, color.z];
    let changed = crate::ui::color_field(ui, id_salt, &mut rgb);
    if changed {
        *color = Vec3::new(rgb[0], rgb[1], rgb[2]);
    }
    changed
}

// ---- operators ----------------------------------------------------------------

/// Noise displacement along the vertex normal, in the spirit of a Mountain SOP.
pub fn displace_mountain(
    geo: &mut Geometry,
    amplitude: f32,
    frequency: f32,
    octaves: u32,
    lacunarity: f32,
    seed: u32,
) {
    if geo.is_empty() || amplitude == 0.0 {
        return;
    }
    geo.compute_normals();
    let perlin = noise::Perlin::new(seed);
    let octaves = octaves.clamp(1, 8);
    let mut normalization: f32 = 0.0;
    let mut weight = 1.0;
    for _ in 0..octaves {
        normalization += weight;
        weight *= 0.5;
    }

    for i in 0..geo.point_count() {
        let point = geo.positions[i];
        let mut sum = 0.0;
        let mut weight = 1.0;
        let mut scale = frequency;
        for _ in 0..octaves {
            sum += weight
                * perlin.get([
                    (point.x * scale) as f64,
                    (point.y * scale) as f64,
                    (point.z * scale) as f64,
                ]) as f32;
            weight *= 0.5;
            scale *= lacunarity;
        }
        let displacement = sum / normalization.max(f32::EPSILON) * amplitude;
        geo.positions[i] = point + geo.normals[i] * displacement;
    }
    geo.compute_normals();
}

/// Rotate points around the object centre on `axis`, spiralling along it.
pub fn twist(geo: &mut Geometry, angle_degrees: f32, axis: usize) {
    if geo.is_empty() {
        return;
    }
    let bounds = geo.bounds();
    let center = bounds.center();
    let axis_vector = match axis {
        0 => Vec3::X,
        1 => Vec3::Y,
        _ => Vec3::Z,
    };
    let extent = match axis {
        0 => bounds.size().x,
        1 => bounds.size().y,
        _ => bounds.size().z,
    }
    .max(0.0001);

    for i in 0..geo.point_count() {
        let local = geo.positions[i] - center;
        let t = local.dot(axis_vector) / extent + 0.5;
        let rotation = glam::Quat::from_axis_angle(axis_vector, angle_degrees.to_radians() * t);
        geo.positions[i] = center + rotation * local;
        geo.normals[i] = (rotation * geo.normals[i]).normalize_or_zero();
    }
    if geo.tri_count() > 0 {
        geo.compute_normals();
    }
}

/// Write `Cd`, either flat or as a gradient across the object bounds.
pub fn apply_color(geo: &mut Geometry, a: Vec3, b: Vec3, gradient: bool, axis: usize) {
    if geo.is_empty() {
        return;
    }
    if !gradient {
        for color in &mut geo.colors {
            *color = a;
        }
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
    for i in 0..geo.point_count() {
        let local = geo.positions[i] - center;
        let value = match axis {
            0 => local.x,
            1 => local.y,
            _ => local.z,
        };
        let t = (value / extent + 0.5).clamp(0.0, 1.0);
        geo.colors[i] = a.lerp(b, t);
    }
}

/// Instance `source` onto every point of `target`.
pub fn copy_to_points(
    source: Option<&Geometry>,
    target: Option<&Geometry>,
    align_to_normal: bool,
    scale_by_pscale: bool,
    scale: f32,
) -> Geometry {
    let (Some(source), Some(target)) = (source, target) else {
        return Geometry::new();
    };
    if source.is_empty() || target.is_empty() || source.tri_count() == 0 {
        return Geometry::new();
    }

    let mut out = Geometry::new();
    let instances = target
        .point_count()
        .min(MAX_POINTS / source.point_count().max(1));

    for i in 0..instances {
        let position = target.positions[i];
        let mut instance_scale = scale;
        if scale_by_pscale {
            instance_scale *= target.pscale[i];
        }
        let rotation = if align_to_normal {
            let normal = target.normals[i].normalize_or(Vec3::Y);
            glam::Quat::from_rotation_arc(Vec3::Y, normal)
        } else {
            glam::Quat::IDENTITY
        };
        let matrix = glam::Mat4::from_scale_rotation_translation(
            Vec3::splat(instance_scale),
            rotation,
            position,
        );
        let copy = source.transformed(matrix, target.colors[i]);
        out.append(&copy);
    }
    out
}

/// Serialise the current detail as Wavefront OBJ (points carry `Cd` as
/// extended vertex colours and normals as `vn`).
pub fn to_obj(geo: &Geometry, name: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(geo.point_count() * 64);
    let _ = writeln!(out, "# stream procedural export");
    let _ = writeln!(out, "o {}", name);
    for i in 0..geo.point_count() {
        let p = geo.positions[i];
        let c = geo.colors[i];
        let _ = writeln!(
            out,
            "v {:.6} {:.6} {:.6} {:.4} {:.4} {:.4}",
            p.x, p.y, p.z, c.x, c.y, c.z
        );
    }
    for normal in &geo.normals {
        let _ = writeln!(out, "vn {:.6} {:.6} {:.6}", normal.x, normal.y, normal.z);
    }
    for tri in geo.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] + 1, tri[1] + 1, tri[2] + 1);
        let _ = writeln!(out, "f {a}//{a} {b}//{b} {c}//{c}");
    }
    out
}

/// Serialise the detail as ASCII USD (`.usda`) with one static mesh prim,
/// vertex normals and a preview material. The stage writer owns the format;
/// this wrapper keeps the mesh-only path for callers without a camera or lights.
#[cfg(test)]
pub fn to_usda(geo: &Geometry, name: &str) -> String {
    crate::stage::export(geo, name, None, &[])
}

fn eval_poly_split(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_poly::poly_split(geometry, p.string(3), p.f(0), p.ev(1), p.ev(2))
}

fn eval_poly_cut(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_poly::poly_cut(geometry, p.string(2), p.f(0), p.ev(1))
}

fn eval_poly_doctor(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_poly::poly_doctor(geometry, p.f(0), p.bv(1), p.bv(2))
}

fn eval_poly_bridge(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let (Some(first), Some(second)) = (slot(inputs, 0), slot(inputs, 1)) else {
        return slot(inputs, 0).cloned().unwrap_or_default();
    };
    crate::sop_poly::poly_bridge(
        first,
        second,
        p.string(0),
        p.string(1),
        p.iv(2),
        p.f(3),
        p.f(4),
    )
}

fn eval_attribute_promote(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_attr::attribute_promote(
        geometry,
        p.string(0),
        p.string(1),
        p.ev(2),
        p.ev(3),
        p.ev(4),
    )
}

fn eval_attribute_visualise(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_attr::attribute_visualise(
        geometry,
        p.string(0),
        p.ev(1),
        p.ev(2),
        p.f(3),
        p.f(4),
        p.bv(5),
    )
}

fn eval_uv_relax(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::uv_relax(geometry, p.string(1), p.string(2), p.iv(0), p.f(3))
}

fn eval_uv_smooth(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::uv_smooth(geometry, p.string(0), p.iv(1), p.f(2))
}

fn eval_uv_stitch(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::uv_stitch(geometry, p.string(0), p.string(1), p.f(2))
}

fn eval_uv_transfer(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let (Some(target), Some(source)) = (slot(inputs, 0), slot(inputs, 1)) else {
        return slot(inputs, 0).cloned().unwrap_or_default();
    };
    crate::sop_uv::uv_transfer(target, source, p.string(0), p.f(2), p.ev(1))
}

fn eval_uv_layout(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::uv_layout_density(
        geometry,
        p.string(1),
        p.string(2),
        p.f(0),
        p.bv(3),
        p.bv(4),
        p.ev(5) == 0,
    )
}

fn eval_uv_noise(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::uv_noise(
        geometry,
        p.string(0),
        p.ev(1),
        p.f(2),
        p.f(3),
        p.iv(4).max(0) as u32,
        p.bv(5),
        p.bv(6),
    )
}

fn eval_udim_tiles(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::udim_tiles(geometry, p.string(0), p.string(1), p.iv(2), p.iv(3), p.f(4))
}

fn eval_uv_bake(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::uv_bake::run(NodeKind::UvBake, &[Some(geometry)], p).unwrap_or_else(|| geometry.clone())
}

fn eval_texture_border(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 UV attribute, 1 width, 2 segments, 3 group
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::texture_border(geometry, p.string(0), p.f(1), p.iv(2), p.string(3))
}

fn eval_material_assign(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    // 0 group, 1 material, 2 texture, 3 UV set
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    crate::sop_uv::material_assign(geometry, p.string(0), p.string(1), p.string(2), p.string(3))
}

fn eval_uv_auto_seam(inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(geometry) = primary(inputs) else {
        return Geometry::new();
    };
    let seams = crate::sop_uv::auto_seams(geometry, p.f(0));
    crate::sop_uv::set_seams(geometry, p.string(1), &seams)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usd_export_round_trips_through_the_importer() {
        let grid = crate::geometry::grid_mesh(Vec2::splat(2.0), 3);
        let text = to_usda(&grid, "my grid");
        assert!(text.starts_with("#usda 1.0"));
        assert!(text.contains("def Mesh \"my_grid\""));
        assert!(text.contains("def Material \"StreamPreview\""));
        assert!(text.contains("UsdPreviewSurface"));
        assert!(text.contains("normal3f[] primvars:normals"));
        assert!(text.contains("rel material:binding = </Root/StreamPreview>"));
        assert!(text.contains("subdivisionScheme = \"none\""));
        let restored = crate::import::load(text.as_bytes(), crate::import::Format::Usd, None)
            .expect("import the exported USDA");
        assert_eq!(restored.point_count(), grid.point_count());
        assert_eq!(restored.tri_count(), grid.tri_count());
        for (left, right) in restored.positions.iter().zip(&grid.positions) {
            assert!((*left - *right).length() < 1e-5, "{left:?} vs {right:?}");
        }
    }

    #[test]
    fn material_color_reaches_every_vertex() {
        let amber = Vec3::new(0.84, 0.55, 0.18);
        let values = Values(vec![
            Value::Color(amber),
            Value::Color(amber),
            Value::Enum(1),
            Value::Enum(1),
        ]);
        let source = geometry::box_mesh(Vec3::splat(1.0), 2);
        let colored = evaluate(NodeKind::Color, &[Some(&source)], &values);
        assert_eq!(colored.colors.len(), colored.positions.len());
        assert!(colored.colors.iter().all(|color| *color == amber));
    }

    #[test]
    fn obj_export_round_trips_through_the_parser() {
        let source = geometry::box_mesh(Vec3::splat(1.0), 2);
        let text = to_obj(&source, "box");
        let parsed = geometry::parse_obj(&text).expect("re-import exported OBJ");
        assert_eq!(parsed.point_count(), source.point_count());
        assert_eq!(parsed.tri_count(), source.tri_count());
        assert!(!parsed.normals.is_empty());
    }

    #[test]
    fn file_sop_imports_every_supported_model_format() {
        let dir = std::env::temp_dir().join(format!(
            "stream-file-sop-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");

        let mut buffer = Vec::new();
        for value in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            buffer.extend_from_slice(&value.to_le_bytes());
        }
        for index in [0u16, 1, 2] {
            buffer.extend_from_slice(&index.to_le_bytes());
        }
        std::fs::write(dir.join("tri.bin"), &buffer).expect("gltf buffer");
        let gltf = r#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
            "nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1}]}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},
                         {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],
            "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},
                           {"buffer":0,"byteOffset":36,"byteLength":6}],
            "buffers":[{"byteLength":42,"uri":"tri.bin"}]}"#;
        std::fs::write(dir.join("tri.gltf"), gltf).expect("gltf file");

        let stl = "solid t\nfacet normal 0 0 1\n outer loop\n  vertex 0 0 0\n  vertex 1 0 0\n  vertex 0 1 0\n endloop\nendfacet\nendsolid t\n";
        std::fs::write(dir.join("tri.stl"), stl).expect("stl file");
        std::fs::write(dir.join("tri.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
            .expect("obj file");

        for file in ["tri.obj", "tri.stl", "tri.gltf"] {
            let path = dir.join(file);
            let path_text = path.to_string_lossy().to_string();
            let mut values = defaults(NodeKind::File);
            values.0[0] = Value::Text(path_text.clone());
            let geometry = evaluate(NodeKind::File, &[], &values);
            assert_eq!(geometry.tri_count(), 1, "importing {file}");
            assert!(geometry.point_count() >= 3, "importing {file}");
            assert_eq!(file_status(&path_text), None, "importing {file}");
        }

        let missing = dir.join("missing.glb");
        let mut values = defaults(NodeKind::File);
        values.0[0] = Value::Text(missing.to_string_lossy().to_string());
        assert!(evaluate(NodeKind::File, &[], &values).is_empty());
        assert!(file_status(&missing.to_string_lossy()).is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_input_operators_pass_the_first_input_through_alone() {
        let grid = geometry::grid_mesh(glam::Vec2::splat(2.0), 3);
        for kind in [
            NodeKind::Loft,
            NodeKind::Skin,
            NodeKind::Join,
            NodeKind::GroupTransfer,
            NodeKind::AttributeInterpolate,
        ] {
            let out = evaluate(kind, &[Some(&grid), None], &defaults(kind));
            assert_eq!(out.point_count(), grid.point_count(), "{}", kind.label());
            assert_eq!(out.tri_count(), grid.tri_count(), "{}", kind.label());
        }
        // Join is symmetric, so the second input alone must also come through.
        let joined = evaluate(
            NodeKind::Join,
            &[None, Some(&grid)],
            &defaults(NodeKind::Join),
        );
        assert_eq!(joined.point_count(), grid.point_count());
        assert_eq!(joined.tri_count(), grid.tri_count());
    }

    #[test]
    fn every_second_batch_operator_evaluates_with_defaults() {
        let cube = geometry::box_mesh(Vec3::ONE, 1);
        for kind in NodeKind::all()[102..].iter().copied() {
            let values = defaults(kind);
            let count = max_inputs(kind, &values).max(1);
            let inputs: Vec<Option<&Geometry>> = (0..count)
                .map(|index| if index < 2 { Some(&cube) } else { None })
                .collect();
            let out = evaluate(kind, &inputs, &values);
            assert!(
                out.positions.iter().all(|point| point.is_finite()),
                "{} produced a non-finite point",
                kind.label()
            );
            for (name, column) in &out.attributes.floats {
                assert_eq!(
                    column.len(),
                    out.point_count(),
                    "{} float column {name}",
                    kind.label()
                );
            }
            for (name, column) in &out.attributes.vectors {
                assert_eq!(
                    column.len(),
                    out.point_count(),
                    "{} vector column {name}",
                    kind.label()
                );
            }
            for tri in out.indices.chunks_exact(3) {
                assert!(
                    tri.iter()
                        .all(|index| (*index as usize) < out.point_count()),
                    "{} has an out-of-range index",
                    kind.label()
                );
            }
            for (name, members) in &out.groups.points {
                assert!(
                    members
                        .iter()
                        .all(|index| (*index as usize) < out.point_count()),
                    "{} group {name} has an out-of-range member",
                    kind.label()
                );
            }
        }
    }

    #[test]
    fn second_batch_parameters_change_the_result() {
        let cube = geometry::box_mesh(Vec3::ONE, 1);
        let sprite = evaluate(NodeKind::Sprite, &[], &defaults(NodeKind::Sprite));
        assert_eq!(sprite.point_count(), 4);
        assert_eq!(sprite.tri_count(), 2);

        let welded = evaluate(
            NodeKind::PointWeld,
            &[Some(&cube)],
            &defaults(NodeKind::PointWeld),
        );
        assert_eq!(welded.point_count(), 8);

        let split = evaluate(
            NodeKind::PolySplit,
            &[Some(&cube)],
            &defaults(NodeKind::PolySplit),
        );
        assert_eq!(split.logical_prim_count(), 10);
        assert!(split.logical_prim_count() > cube.logical_prim_count());

        let filled = evaluate(
            NodeKind::AttributeFill,
            &[Some(&cube)],
            &defaults(NodeKind::AttributeFill),
        );
        assert_eq!(filled.attributes.float("mask", 0), Some(1.0));
        assert_eq!(filled.attributes.floats["mask"].len(), cube.point_count());

        let textured = evaluate(
            NodeKind::UvTexture,
            &[Some(&cube)],
            &defaults(NodeKind::UvTexture),
        );
        assert_eq!(
            textured.attributes.vectors.get("uv").map(Vec::len),
            Some(cube.point_count())
        );

        let lsystem = evaluate(NodeKind::LSystem, &[], &defaults(NodeKind::LSystem));
        assert!(lsystem.point_count() > 100);

        let translated =
            cube.transformed(Mat4::from_translation(Vec3::new(0.0, 4.0, 0.0)), Vec3::ONE);
        let blended = evaluate(
            NodeKind::BlendShapes,
            &[Some(&cube), Some(&translated)],
            &Values(vec![Value::Float(0.5)]),
        );
        let expected = (cube.positions[0].y + translated.positions[0].y) * 0.5;
        assert!((blended.positions[0].y - expected).abs() < 1e-4);
    }

    #[test]
    fn point_only_paths_survive_cleanup_operators() {
        let curve = sop_ops::curve("0, 0, 0; 1, 0, 0; 2, 0, 0", false);
        assert_eq!(curve.point_count(), 3);
        for kind in [
            NodeKind::PointWeld,
            NodeKind::Unsubdivide,
            NodeKind::SeparatePieces,
            NodeKind::PolyDoctor,
        ] {
            let out = evaluate(kind, &[Some(&curve)], &defaults(kind));
            assert_eq!(out.point_count(), 3, "{}", kind.label());
        }
        let mut masked = curve;
        masked
            .attributes
            .floats
            .insert("mask".to_string(), vec![0.0, 1.0, 0.0]);
        let out = evaluate(
            NodeKind::BlastByAttribute,
            &[Some(&masked)],
            &Values(vec![Value::Text("mask".to_string()), Value::Float(0.5)]),
        );
        assert_eq!(out.point_count(), 2);
    }

    #[test]
    fn old_parameter_lists_are_padded_not_reset() {
        let old = Values(vec![
            Value::Text("keep".to_string()),
            Value::Enum(0),
            Value::Float(2.5),
            Value::Vec3(Vec3::X),
        ]);
        let padded = sanitize(NodeKind::AttributeCreate, old);
        // Attribute Create gained a Description (metadata) parameter.
        assert_eq!(padded.len(), 8);
        assert_eq!(padded.string(0), "keep");
        assert!((padded.f(2) - 2.5).abs() < 1e-6);

        let old = Values(vec![
            Value::Text("prims".to_string()),
            Value::Text("0-2".to_string()),
        ]);
        let padded = sanitize(NodeKind::GroupCreate, old);
        assert_eq!(padded.len(), 3);
        assert_eq!(padded.string(0), "prims");
    }

    #[test]
    fn new_attribute_classes_survive_transform_merge_and_subdivide() {
        let mut geo = geometry::grid_mesh(Vec2::splat(2.0), 4);
        geo.prim_attributes
            .floats
            .insert("mask".to_string(), vec![0.5; geo.tri_count()]);
        geo.detail_attributes
            .floats
            .insert("total".to_string(), vec![1.0]);
        geo.prim_groups.insert("prims".to_string(), vec![0, 1]);

        let moved = geo.transformed(Mat4::from_translation(Vec3::Y), Vec3::ONE);
        assert_eq!(
            moved.prim_attributes.floats["mask"].len(),
            moved.tri_count()
        );
        assert_eq!(moved.detail_attributes.floats["total"], vec![1.0]);
        assert_eq!(moved.prim_groups["prims"], vec![0, 1]);

        let tris = geo.tri_count() as u32;
        let merged = Geometry::merged(&[&geo, &geo]);
        assert_eq!(
            merged.prim_attributes.floats["mask"].len(),
            merged.tri_count()
        );
        assert_eq!(merged.prim_groups["prims"], vec![0, 1, tris, tris + 1]);

        let refined = sop_ops::refine(&geo, 1);
        assert_eq!(
            refined.prim_attributes.floats["mask"].len(),
            refined.tri_count()
        );
        assert_eq!(refined.detail_attributes.floats["total"], vec![1.0]);
        assert_eq!(refined.prim_groups["prims"], vec![0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn extra_kinds_and_new_classes_round_trip_through_json() {
        let kind = NodeKind::Extra(7);
        let json = serde_json::to_string(&kind).unwrap();
        assert_eq!(serde_json::from_str::<NodeKind>(&json).unwrap(), kind);

        let mut geo = geometry::grid_mesh(Vec2::splat(2.0), 2);
        geo.prim_attributes
            .floats
            .insert("mask".to_string(), vec![0.5; geo.tri_count()]);
        geo.detail_attributes
            .floats
            .insert("total".to_string(), vec![1.0]);
        geo.prim_groups.insert("prims".to_string(), vec![0]);
        geo.vertex_attributes
            .floats
            .insert("corner".to_string(), vec![0.25; geo.indices.len()]);
        geo.vertex_groups
            .corners
            .insert("corners".to_string(), vec![0, 1]);
        geo.edge_groups
            .edges
            .insert("edges".to_string(), vec![[0, 1]]);
        let json = serde_json::to_string(&geo).unwrap();
        let back: Geometry = serde_json::from_str(&json).unwrap();
        assert_eq!(back.prim_attributes.floats["mask"].len(), back.tri_count());
        assert_eq!(back.detail_attributes.floats["total"], vec![1.0]);
        assert_eq!(back.prim_groups["prims"], vec![0]);
        assert_eq!(
            back.vertex_attributes.floats["corner"].len(),
            back.indices.len()
        );
        assert_eq!(back.vertex_groups.corners["corners"], vec![0, 1]);
        assert_eq!(back.edge_groups.edges["edges"], vec![[0, 1]]);
    }

    #[test]
    fn spline_curve_edit_and_subdivision_nodes_work_end_to_end() {
        // Spline Primitives (Grid, four 4 sided patches) -> Spline Patches.
        let mut grid_values = defaults(NodeKind::SplinePrimitive);
        grid_values.0[0] = Value::Enum(4);
        grid_values.0[1] = Value::Float(2.0);
        let grid = evaluate(NodeKind::SplinePrimitive, &[None], &grid_values);
        assert_eq!(crate::sop_spline::find_patches(&grid).len(), 4);
        let mut patch_values = defaults(NodeKind::SplinePatches);
        patch_values.0[0] = Value::Int(4);
        let preview = evaluate(NodeKind::SplinePatches, &[Some(&grid)], &patch_values);
        assert!(preview.active_topology().is_some());
        assert_eq!(preview.logical_polygons().len(), 64);
        assert!(
            preview
                .topology
                .as_ref()
                .unwrap()
                .prims
                .iter()
                .any(|prim| prim.kind == "spline"),
            "the live preview keeps the editable splines"
        );
        patch_values.0[1] = Value::Bool(true);
        let frozen = evaluate(NodeKind::SplinePatches, &[Some(&grid)], &patch_values);
        assert!(frozen.active_topology().is_some());
        let faces = frozen.logical_polygons();
        assert_eq!(faces.len(), 64);
        assert!(
            faces.iter().all(|face| face.len() == 4),
            "frozen patches are logical quads"
        );
        let prims = &frozen.topology.as_ref().unwrap().prims;
        assert!(prims.iter().all(|prim| prim.kind != "spline"));
        assert!(
            prims.iter().any(|prim| prim.kind == "polyline"),
            "splines become edges"
        );
        assert_eq!(frozen.prim_storage_count(), frozen.tri_count() + 12);

        // Curve Edit Resample and Convert to Polygons on a square spline loop.
        let square = evaluate(
            NodeKind::SplinePrimitive,
            &[None],
            &defaults(NodeKind::SplinePrimitive),
        );
        let mut curve_values = defaults(NodeKind::CurveEdit);
        curve_values.0[0] = Value::Enum(7);
        curve_values.0[4] = Value::Int(12);
        let resampled = evaluate(NodeKind::CurveEdit, &[Some(&square)], &curve_values);
        let curves = crate::sop_spline::curve_controls(&resampled);
        assert_eq!(curves.len(), 1);
        assert_eq!(curves[0].0.len(), 12);
        assert!(curves[0].1);
        curve_values.0[0] = Value::Enum(13);
        curve_values.0[4] = Value::Int(8);
        let converted = evaluate(NodeKind::CurveEdit, &[Some(&square)], &curve_values);
        let faces = converted.logical_polygons();
        assert_eq!(faces.len(), 1);
        assert_eq!(
            faces[0].len(),
            32,
            "a closed 4 point spline sampled 8 times per span"
        );
        assert!(converted.active_topology().is_some());

        // Subdivision: display modes, limit, Loop and creases.
        let cube = geometry::box_mesh(Vec3::splat(2.0), 1);
        let mut sub_values = defaults(NodeKind::Subdivision);
        sub_values.0[1] = Value::Int(1);
        let smooth = evaluate(NodeKind::Subdivision, &[Some(&cube)], &sub_values);
        assert!(smooth.active_topology().is_some());
        assert_eq!(smooth.logical_polygons().len(), 24);
        assert!(smooth.logical_polygons().iter().all(|face| face.len() == 4));
        let mut cage_values = defaults(NodeKind::Subdivision);
        cage_values.0[7] = Value::Enum(1);
        let cage = evaluate(NodeKind::Subdivision, &[Some(&cube)], &cage_values);
        assert_eq!(cage.logical_polygons().len(), 6);
        assert_eq!(cage.point_count(), 8);
        sub_values.0[7] = Value::Enum(2);
        let both = evaluate(NodeKind::Subdivision, &[Some(&cube)], &sub_values);
        assert_eq!(both.logical_polygons().len(), 24);
        let mut loop_values = defaults(NodeKind::Subdivision);
        loop_values.0[0] = Value::Enum(1);
        loop_values.0[1] = Value::Int(1);
        let looped = evaluate(NodeKind::Subdivision, &[Some(&cube)], &loop_values);
        assert_eq!(looped.logical_polygons().len(), 48);
        assert!(looped.logical_polygons().iter().all(|face| face.len() == 3));
        // Vertex creases from a point group pin cage corners on the limit surface.
        let mut crease_values = defaults(NodeKind::Subdivision);
        crease_values.0[1] = Value::Int(3);
        crease_values.0[2] = Value::Enum(1);
        crease_values.0[5] = Value::Text("corners".to_string());
        let mut corners = cube.clone();
        corners
            .groups
            .points
            .insert("corners".to_string(), (0..24).collect());
        let limit = evaluate(NodeKind::Subdivision, &[Some(&corners)], &crease_values);
        assert!(limit.positions.iter().all(|p| p.is_finite()));
        // 6 welded cage quads, 4 children per quad per level, 3 levels.
        assert_eq!(limit.logical_polygons().len(), 6 * 4 * 4 * 4);
        for corner in [
            Vec3::new(-1.0, -1.0, -1.0),
            Vec3::new(1.0, -1.0, -1.0),
            Vec3::new(-1.0, 1.0, -1.0),
            Vec3::new(1.0, 1.0, -1.0),
            Vec3::new(-1.0, -1.0, 1.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(-1.0, 1.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
        ] {
            assert!(
                limit.positions.iter().any(|p| p.distance(corner) < 1e-4),
                "pinned corner {corner:?} stays on the limit surface"
            );
        }
    }

    #[test]
    fn the_library_has_632_kinds_and_628_geometry_sops() {
        let all = NodeKind::all();
        assert_eq!(all.len(), 632);
        assert_eq!(NodeKind::PRIMARY.len(), 332);
        assert_eq!(sop_presets::EXTRA.len(), 300);
        assert_eq!(
            all.iter().filter(|kind| !kind.is_scene_object()).count(),
            628
        );
        let labels: std::collections::HashSet<&str> = all.iter().map(|kind| kind.label()).collect();
        assert_eq!(labels.len(), 632, "node labels must be unique");
    }

    #[test]
    fn every_tab_menu_node_type_resolves_from_its_type_name() {
        for kind in NodeKind::all() {
            let label = kind.label();
            assert_eq!(
                NodeKind::from_type_name(label),
                Some(*kind),
                "label {label:?} must resolve"
            );
            let lower = label.to_lowercase().replace(' ', "_");
            assert!(
                NodeKind::from_type_name(&lower).is_some(),
                "normalised name {lower:?} must resolve"
            );
        }
        assert_eq!(NodeKind::from_type_name("box"), Some(NodeKind::Box));
        assert_eq!(
            NodeKind::from_type_name("Transform"),
            Some(NodeKind::Transform)
        );
        assert_eq!(NodeKind::from_type_name("Xform"), Some(NodeKind::ObjXform));
        assert_eq!(NodeKind::from_type_name("geo"), Some(NodeKind::ObjGeo));
        assert_eq!(
            NodeKind::from_type_name("attribwrangle"),
            Some(NodeKind::AttributeWrangle)
        );
        assert_eq!(NodeKind::from_type_name("not_a_node"), None);
    }

    #[test]
    fn primitive_and_detail_attribute_classes_are_written() {
        let grid = geometry::grid_mesh(Vec2::splat(2.0), 4);

        let mut values = defaults(NodeKind::AttributeCreate);
        values.0[0] = Value::Text("prim_mask".to_string());
        values.0[4] = Value::Enum(1);
        let prim = evaluate(NodeKind::AttributeCreate, &[Some(&grid)], &values);
        assert_eq!(
            prim.prim_attributes.floats["prim_mask"].len(),
            prim.tri_count()
        );
        assert!(prim.attributes.floats.is_empty());

        let mut values = defaults(NodeKind::AttributeCreate);
        values.0[0] = Value::Text("total".to_string());
        values.0[4] = Value::Enum(2);
        let detail = evaluate(NodeKind::AttributeCreate, &[Some(&grid)], &values);
        assert_eq!(detail.detail_attributes.floats["total"], vec![1.0]);

        let group = evaluate(
            NodeKind::GroupCreate,
            &[Some(&grid)],
            &Values(vec![
                Value::Text("prims".to_string()),
                Value::Text("0-2".to_string()),
                Value::Enum(1),
            ]),
        );
        assert_eq!(group.prim_groups["prims"], vec![0, 1, 2]);

        let mut values = defaults(NodeKind::AttributeCreate);
        values.0[0] = Value::Text("corner_mask".to_string());
        values.0[4] = Value::Enum(3);
        let vertex = evaluate(NodeKind::AttributeCreate, &[Some(&grid)], &values);
        assert_eq!(
            vertex.vertex_attributes.floats["corner_mask"].len(),
            vertex.indices.len()
        );
        assert!(vertex.attributes.floats.is_empty());

        let corners = evaluate(
            NodeKind::GroupCreate,
            &[Some(&grid)],
            &Values(vec![
                Value::Text("corners".to_string()),
                Value::Text("0-2".to_string()),
                Value::Enum(2),
            ]),
        );
        assert_eq!(corners.vertex_groups.corners["corners"], vec![0, 1, 2]);
        assert!(corners.vertex_groups.is_member("corners", 2));

        let edges = evaluate(
            NodeKind::GroupCreate,
            &[Some(&grid)],
            &Values(vec![
                Value::Text("edges".to_string()),
                Value::Text("0-1".to_string()),
                Value::Enum(3),
            ]),
        );
        let members = &edges.edge_groups.edges["edges"];
        assert_eq!(members.len(), 1);
        assert_eq!(members[0], [0, 1]);
        assert!(edges.edge_groups.is_member("edges", [1, 0]));

        let renamed = evaluate(
            NodeKind::GroupRename,
            &[Some(&edges)],
            &Values(vec![
                Value::Text("edges".to_string()),
                Value::Text("renamed".to_string()),
            ]),
        );
        assert!(renamed.edge_groups.edges.contains_key("renamed"));
        assert!(!renamed.edge_groups.edges.contains_key("edges"));
        let copied = evaluate(
            NodeKind::GroupCopy,
            &[Some(&renamed)],
            &Values(vec![
                Value::Text("renamed".to_string()),
                Value::Text("copy".to_string()),
            ]),
        );
        assert_eq!(
            copied.edge_groups.edges["copy"],
            copied.edge_groups.edges["renamed"]
        );
        let deleted = evaluate(
            NodeKind::GroupDelete,
            &[Some(&copied)],
            &Values(vec![Value::Text("copy".to_string())]),
        );
        assert!(!deleted.edge_groups.edges.contains_key("copy"));
    }

    #[test]
    fn camera_focal_length_and_light_direction_are_resolved() {
        let camera = camera_pose(&Values(vec![
            Value::Vec3(Vec3::new(1.0, 2.0, 3.0)),
            Value::Vec3(Vec3::ZERO),
            Value::Float(50.0),
            Value::Float(36.0),
        ]));
        let expected = 2.0 * (36.0f32 / 100.0).atan();
        assert!((camera.fov_x - expected).abs() < 1e-5);
        assert!((camera.target - camera.eye).length() > 0.99);

        let light = light_data(&Values(vec![
            Value::Enum(2),
            Value::Color(Vec3::ONE),
            Value::Float(2.0),
            Value::Vec3(Vec3::new(0.0, 5.0, 0.0)),
            Value::Vec3(Vec3::ZERO),
            Value::Float(35.0),
            Value::Float(1.5),
            Value::Float(1.0),
        ]));
        assert_eq!(light.kind, 2);
        assert!((light.direction - Vec3::NEG_Y).length() < 1e-5);
        assert!((light.intensity - 2.0).abs() < 1e-5);
    }
    fn param_labels(kind: NodeKind) -> Vec<&'static str> {
        crate::nodes::def(kind)
            .params
            .iter()
            .map(|param| param.label)
            .collect()
    }

    #[test]
    fn poly_edit_sops_are_wired_with_full_parameters_and_cook() {
        assert_eq!(
            param_labels(NodeKind::PolyDraw),
            [
                "Plane",
                "Height",
                "Points",
                "Closed",
                "Fill",
                "Divisions",
                "Group"
            ]
        );
        assert_eq!(
            param_labels(NodeKind::PolyFill),
            ["Group", "Mode", "Keep Original", "Reverse"]
        );
        assert_eq!(
            param_labels(NodeKind::PolyFrame),
            [
                "Normal",
                "Tangent",
                "Bitangent",
                "Normal Source",
                "Edge",
                "Orthogonal"
            ]
        );
        assert_eq!(
            param_labels(NodeKind::PolyExpand2D),
            [
                "Group",
                "Distance",
                "Plane",
                "Walls",
                "Keep Original",
                "Output Group"
            ]
        );
        assert_eq!(
            param_labels(NodeKind::PolyPath),
            [
                "Start",
                "End",
                "Follow Edges",
                "Divisions",
                "Closed",
                "Reverse"
            ]
        );
        assert_eq!(
            param_labels(NodeKind::PolyKnit),
            [
                "Group",
                "Close",
                "Flip Alternate",
                "Divisions",
                "Keep Curves"
            ]
        );

        let drawn = evaluate(
            NodeKind::PolyDraw,
            &[],
            &Values(vec![
                Value::Enum(0),
                Value::Float(0.0),
                Value::Text("-1, -1; 1, -1; 1, 1; -1, 1".to_string()),
                Value::Bool(true),
                Value::Bool(true),
                Value::Int(1),
                Value::Text("drawn".to_string()),
            ]),
        );
        assert_eq!(drawn.logical_prim_count(), 1);
        assert!(drawn.prim_groups.get("drawn").is_some_and(|g| g == &[0]));

        let grid = geometry::grid_mesh(Vec2::splat(2.0), 2);
        let fill = evaluate(
            NodeKind::PolyFill,
            &[Some(&grid)],
            &defaults(NodeKind::PolyFill),
        );
        assert_eq!(fill.logical_prim_count(), grid.logical_prim_count() + 1);
        let mut fan_values = defaults(NodeKind::PolyFill);
        fan_values.0[1] = Value::Enum(1);
        fan_values.0[2] = Value::Bool(false);
        let fan = evaluate(NodeKind::PolyFill, &[Some(&grid)], &fan_values);
        assert_eq!(
            fan.logical_prim_count(),
            1,
            "fan mode keeps one logical polygon"
        );
        assert_eq!(
            fan.tri_count(),
            8,
            "the eight-sided boundary fans from the hub"
        );

        let filled_grid = geometry::grid_mesh(Vec2::new(1.0, 1.0), 2);
        let framed = evaluate(
            NodeKind::PolyFrame,
            &[Some(&filled_grid)],
            &defaults(NodeKind::PolyFrame),
        );
        assert!(framed.attributes.vectors.contains_key("tangentu"));
        assert!(framed.attributes.vectors.contains_key("tangentv"));

        let expanded = evaluate(
            NodeKind::PolyExpand2D,
            &[Some(&filled_grid)],
            &defaults(NodeKind::PolyExpand2D),
        );
        assert_eq!(
            expanded.logical_prim_count(),
            filled_grid.logical_prim_count() + 9,
            "eight walls around the 2 x 2 grid plus the offset face"
        );
        assert_eq!(expanded.prim_groups["border"].len(), 9);

        let mut path_values = defaults(NodeKind::PolyPath);
        path_values.0[1] = Value::Int(1);
        path_values.0[2] = Value::Bool(false);
        path_values.0[3] = Value::Int(2);
        let path = evaluate(NodeKind::PolyPath, &[Some(&grid)], &path_values);
        assert_eq!(path.point_count(), 3);

        let rail_a = evaluate(
            NodeKind::PolyDraw,
            &[],
            &Values(vec![
                Value::Enum(0),
                Value::Float(0.0),
                Value::Text("0, 0; 1, 0; 2, 0".to_string()),
                Value::Bool(false),
                Value::Bool(false),
                Value::Int(1),
                Value::Text(String::new()),
            ]),
        );
        let rail_b = evaluate(
            NodeKind::PolyDraw,
            &[],
            &Values(vec![
                Value::Enum(0),
                Value::Float(0.6),
                Value::Text("0, 0; 1, 0; 2, 0".to_string()),
                Value::Bool(false),
                Value::Bool(false),
                Value::Int(1),
                Value::Text(String::new()),
            ]),
        );
        let mut rails = rail_a;
        rails.append(&rail_b);
        let knitted = evaluate(
            NodeKind::PolyKnit,
            &[Some(&rails)],
            &defaults(NodeKind::PolyKnit),
        );
        assert_eq!(knitted.logical_prim_count(), 2);
        assert_eq!(knitted.point_count(), 6);
    }

    #[test]
    fn new_polygon_sops_are_wired_with_full_parameters_and_cook() {
        assert_eq!(
            param_labels(NodeKind::PolyExtrude),
            [
                "Group",
                "Distance",
                "Inset",
                "Divisions",
                "Twist",
                "Front translate",
                "Front rotate",
                "Front scale",
                "Side group",
                "Front group",
            ]
        );
        assert_eq!(
            param_labels(NodeKind::PolyBevel),
            [
                "Distance",
                "Group",
                "Segments",
                "Profile",
                "Limit angle",
                "Hard corners",
            ]
        );
        assert_eq!(
            param_labels(NodeKind::PolyBridge),
            ["Group A", "Group B", "Divisions", "Smoothness", "Twist"]
        );
        assert_eq!(
            param_labels(NodeKind::PolySplit),
            ["Position", "Axis", "Mode", "Group"]
        );
        assert_eq!(
            param_labels(NodeKind::PolyCut),
            ["Position", "Axis", "Group"]
        );
        assert_eq!(
            param_labels(NodeKind::PolyCap),
            ["Group", "Mode", "Min area"]
        );
        assert_eq!(
            param_labels(NodeKind::PolyDoctor),
            ["Distance", "Check normals", "Fix"]
        );

        let grid = geometry::grid_mesh(Vec2::splat(2.0), 2);

        let extruded = evaluate(
            NodeKind::PolyExtrude,
            &[Some(&grid)],
            &defaults(NodeKind::PolyExtrude),
        );
        assert!(extruded.tri_count() > grid.tri_count());
        assert!(!extruded.prim_groups.get("side").is_none_or(Vec::is_empty));
        assert!(!extruded.prim_groups.get("front").is_none_or(Vec::is_empty));

        let beveled = evaluate(
            NodeKind::PolyBevel,
            &[Some(&grid)],
            &defaults(NodeKind::PolyBevel),
        );
        assert!(beveled.tri_count() > grid.tri_count());

        let mut split_values = defaults(NodeKind::PolySplit);
        split_values.0[0] = Value::Float(0.5);
        split_values.0[1] = Value::Enum(2);
        let split = evaluate(NodeKind::PolySplit, &[Some(&grid)], &split_values);
        assert!(split.point_count() > grid.point_count());
        let mut edge_values = split_values.clone();
        edge_values.0[2] = Value::Enum(1);
        let edge_split = evaluate(NodeKind::PolySplit, &[Some(&grid)], &edge_values);
        assert!(edge_split.point_count() >= split.point_count());

        let mut cut_values = defaults(NodeKind::PolyCut);
        cut_values.0[0] = Value::Float(0.5);
        cut_values.0[1] = Value::Enum(2);
        let cut = evaluate(NodeKind::PolyCut, &[Some(&grid)], &cut_values);
        assert!(
            cut.edge_groups
                .edges
                .get("cut")
                .is_some_and(|edges| !edges.is_empty())
        );

        let capped = evaluate(
            NodeKind::PolyCap,
            &[Some(&grid)],
            &defaults(NodeKind::PolyCap),
        );
        assert!(capped.tri_count() > grid.tri_count());
        assert!(
            capped
                .prim_groups
                .get("cap")
                .is_some_and(|prims| !prims.is_empty())
        );

        let report = evaluate(
            NodeKind::PolyDoctor,
            &[Some(&grid)],
            &defaults(NodeKind::PolyDoctor),
        );
        for name in [
            "doctor_points",
            "doctor_points_after",
            "doctor_prims",
            "doctor_open_edges",
            "doctor_non_manifold_edges",
            "doctor_degenerate",
            "doctor_repaired",
            "doctor_manifold",
        ] {
            assert!(
                report.detail_attributes.floats.contains_key(name),
                "PolyDoctor report is missing {name}"
            );
        }

        let plane = geometry::grid_mesh(Vec2::splat(1.0), 1);
        let lifted = plane.transformed(Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)), Vec3::ONE);
        let bridged = evaluate(
            NodeKind::PolyBridge,
            &[Some(&plane), Some(&lifted)],
            &defaults(NodeKind::PolyBridge),
        );
        assert!(
            bridged.tri_count() > 0,
            "PolyBridge must connect the two loops"
        );
    }

    fn typed_grid() -> Geometry {
        let mut geo = geometry::grid_mesh(Vec2::splat(2.0), 2);
        let points = geo.point_count();
        geo.attributes.floats.insert(
            "height".to_string(),
            (0..points).map(|i| i as f32).collect(),
        );
        geo.attributes
            .arrays
            .insert("weights".to_string(), vec![vec![1.0, 2.0]; points]);
        let mut tag = std::collections::BTreeMap::new();
        tag.insert("id".to_string(), serde_json::Value::from(1.0));
        geo.attributes
            .dicts
            .insert("tags".to_string(), vec![tag; points]);
        geo.attributes
            .string_arrays
            .insert("labels".to_string(), vec![vec!["a".to_string()]; points]);
        geo
    }

    #[test]
    fn uv_and_attribute_sops_are_wired_and_keep_typed_attributes() {
        assert_eq!(
            param_labels(NodeKind::UvProject),
            [
                "Axis",
                "Projection",
                "Center",
                "Scale U",
                "Scale V",
                "Rotate",
                "Camera position",
                "Camera target",
                "Camera FOV",
                "UV Attribute",
                "Cut seam",
                "Seam angle",
                "Seam group",
                "Seam cutoff",
            ]
        );
        assert_eq!(
            param_labels(NodeKind::UvUnwrap),
            ["UV Attribute", "Seam group", "Method"]
        );
        assert_eq!(
            param_labels(NodeKind::UvSmooth),
            ["Attribute", "Iterations", "Strength"]
        );
        assert_eq!(
            param_labels(NodeKind::UvStitch),
            ["Attribute", "Seam group", "Threshold"]
        );
        assert_eq!(
            param_labels(NodeKind::UvTransfer),
            ["Attribute", "Mode", "Distance"]
        );
        assert_eq!(
            param_labels(NodeKind::AttributeVisualise),
            [
                "Attribute",
                "Class",
                "Palette",
                "Range min",
                "Range max",
                "Auto range",
            ]
        );
        assert_eq!(ATTRIBUTE_TYPES.len(), 8);
        for mode in UV_PROJECTION_MODES {
            let mut values = defaults(NodeKind::UvProject);
            values.0[1] = Value::Enum(UV_PROJECTION_MODES.iter().position(|m| *m == mode).unwrap());
            let out = evaluate(
                NodeKind::UvProject,
                &[Some(&geometry::box_mesh(Vec3::ONE, 1))],
                &values,
            );
            assert!(
                out.attributes
                    .vectors
                    .get("uv")
                    .is_some_and(|uvs| !uvs.is_empty()),
                "UV Project mode {mode} must write UVs"
            );
        }

        let grid = geometry::grid_mesh(Vec2::splat(2.0), 2);
        let mut seam_geo = grid.clone();
        seam_geo.edge_groups.edges.insert(
            "seams".to_string(),
            vec![[0, grid.point_count() as u32 - 1]],
        );
        let unwrapped = evaluate(
            NodeKind::UvUnwrap,
            &[Some(&seam_geo)],
            &defaults(NodeKind::UvUnwrap),
        );
        assert!(unwrapped.attributes.vectors.contains_key("uv"));
        assert!(unwrapped.edge_groups.edges.contains_key("seams"));
        for kind in [
            NodeKind::UvFlatten,
            NodeKind::UvRelax,
            NodeKind::UvSmooth,
            NodeKind::UvStitch,
            NodeKind::UvLayout,
        ] {
            let out = evaluate(kind, &[Some(&unwrapped)], &defaults(kind));
            assert!(
                out.attributes.vectors.contains_key("uv"),
                "{} must keep the uv attribute",
                kind.label()
            );
            assert!(
                out.edge_groups.edges.contains_key("seams"),
                "{} must keep the persistent seams edge group",
                kind.label()
            );
        }
        let cube = geometry::box_mesh(Vec3::ONE, 1);
        let auto = evaluate(
            NodeKind::UvAutoSeam,
            &[Some(&cube)],
            &defaults(NodeKind::UvAutoSeam),
        );
        assert_eq!(
            auto.edge_groups.edges.get("seams").map_or(0, Vec::len),
            24,
            "UvAutoSeam marks both sides of the 12 sharp cube edges"
        );
        let source = evaluate(
            NodeKind::UvProject,
            &[Some(&geometry::grid_mesh(Vec2::splat(2.0), 2))],
            &defaults(NodeKind::UvProject),
        );
        let transferred = evaluate(
            NodeKind::UvTransfer,
            &[Some(&grid), Some(&source)],
            &defaults(NodeKind::UvTransfer),
        );
        assert!(
            transferred
                .attributes
                .vectors
                .get("uv")
                .is_some_and(|uvs| !uvs.is_empty())
        );

        let geo = typed_grid();
        let points = geo.point_count();
        let mut adjust = defaults(NodeKind::AttributeAdjust);
        adjust.0[1] = Value::Float(2.0);
        adjust.0[3] = Value::Enum(1);
        let adjusted = evaluate(NodeKind::AttributeAdjust, &[Some(&geo)], &adjust);
        assert_ne!(
            adjusted.attributes.floats["height"][0],
            geo.attributes.floats["height"][0]
        );
        assert!(adjusted.attributes.arrays["weights"][0].len() == 2);
        assert!(adjusted.attributes.dicts["tags"][0].contains_key("id"));
        assert!(adjusted.attributes.string_arrays["labels"][0][0] == "a");

        let copied = evaluate(
            NodeKind::AttributeCopy,
            &[Some(&geo), Some(&geo)],
            &Values(vec![
                Value::Text("height".to_string()),
                Value::Text("elevation".to_string()),
                Value::Enum(0),
                Value::Enum(0),
            ]),
        );
        assert!(copied.attributes.floats.contains_key("elevation"));
        assert_eq!(copied.attributes.arrays["weights"].len(), points);
        assert!(copied.attributes.dicts["tags"][0].contains_key("id"));

        let mut transfer = defaults(NodeKind::AttributeTransfer);
        transfer.0[0] = Value::Text("tags".to_string());
        let shifted = geo.transformed(Mat4::from_translation(Vec3::new(0.25, 0.0, 0.0)), Vec3::ONE);
        let moved = evaluate(
            NodeKind::AttributeTransfer,
            &[Some(&geo), Some(&shifted)],
            &transfer,
        );
        assert!(moved.attributes.arrays["weights"][0].len() == 2);
        assert!(moved.attributes.dicts.contains_key("tags"));
        assert!(moved.attributes.string_arrays.contains_key("labels"));
        let mut surface = transfer.clone();
        surface.0[2] = Value::Enum(1);
        let moved_surface = evaluate(
            NodeKind::AttributeTransfer,
            &[Some(&geo), Some(&shifted)],
            &surface,
        );
        assert!(moved_surface.attributes.dicts.contains_key("tags"));
        let mut by_distance = transfer.clone();
        by_distance.0[2] = Value::Enum(2);
        by_distance.0[1] = Value::Float(10.0);
        let moved_distance = evaluate(
            NodeKind::AttributeTransfer,
            &[Some(&geo), Some(&shifted)],
            &by_distance,
        );
        assert!(moved_distance.attributes.arrays["weights"][0].len() == 2);

        let promoted = evaluate(
            NodeKind::AttributePromote,
            &[Some(&geo)],
            &Values(vec![
                Value::Text("tags".to_string()),
                Value::Text("ptags".to_string()),
                Value::Enum(0),
                Value::Enum(1),
                Value::Enum(0),
            ]),
        );
        assert!(promoted.prim_attributes.dicts["ptags"][0].contains_key("id"));
        assert!(promoted.attributes.arrays["weights"][0].len() == 2);

        let blurred = evaluate(
            NodeKind::AttributeBlur,
            &[Some(&geo)],
            &Values(vec![
                Value::Text("tags".to_string()),
                Value::Int(1),
                Value::Float(0.5),
                Value::Enum(0),
                Value::Text(String::new()),
            ]),
        );
        assert!(blurred.attributes.dicts["tags"][0].contains_key("id"));
        assert_eq!(blurred.attributes.arrays["weights"][0].len(), 2);

        let noised = evaluate(
            NodeKind::AttributeNoise,
            &[Some(&geo)],
            &Values(vec![
                Value::Text("weights".to_string()),
                Value::Float(0.2),
                Value::Float(2.0),
                Value::Int(3),
                Value::Enum(0),
                Value::Text(String::new()),
            ]),
        );
        assert_eq!(noised.attributes.arrays["weights"].len(), points);
        assert_eq!(noised.attributes.arrays["weights"][0].len(), 2);
        assert!(noised.attributes.dicts["tags"][0].contains_key("id"));
        assert!(noised.attributes.string_arrays["labels"][0][0] == "a");

        let visualised = evaluate(
            NodeKind::AttributeVisualise,
            &[Some(&geo)],
            &Values(vec![
                Value::Text("height".to_string()),
                Value::Enum(0),
                Value::Enum(0),
                Value::Float(0.0),
                Value::Float(1.0),
                Value::Bool(true),
            ]),
        );
        assert_eq!(
            visualised.detail_attributes.strings["visualise_name"][0],
            "height"
        );
        assert_eq!(
            visualised.detail_attributes.floats["visualise_has_range"][0],
            1.0
        );
        assert_eq!(visualised.colors.len(), points);
        assert_eq!(
            visualised.detail_attributes.floats["visualise_max"][0],
            (points - 1) as f32
        );
        assert!(visualised.attributes.dicts["tags"][0].contains_key("id"));
        assert_eq!(visualised.attributes.arrays["weights"][0].len(), 2);
        assert_eq!(visualised.attributes.string_arrays["labels"][0][0], "a");

        let created = evaluate(
            NodeKind::AttributeCreate,
            &[Some(&geo)],
            &Values(vec![
                Value::Text("meta".to_string()),
                Value::Enum(4),
                Value::Float(0.0),
                Value::Vec3(Vec3::ZERO),
                Value::Enum(0),
                Value::Text("a=1,b=two".to_string()),
                Value::Text(String::new()),
            ]),
        );
        assert!(created.attributes.dicts["meta"][0].contains_key("a"));
        let created_array = evaluate(
            NodeKind::AttributeCreate,
            &[Some(&geo)],
            &Values(vec![
                Value::Text("grid_weights".to_string()),
                Value::Enum(5),
                Value::Float(0.0),
                Value::Vec3(Vec3::ZERO),
                Value::Enum(1),
                Value::Text("0.25, 0.75".to_string()),
                Value::Text(String::new()),
            ]),
        );
        assert_eq!(
            created_array.prim_attributes.arrays["grid_weights"][0].len(),
            2
        );
    }
}
