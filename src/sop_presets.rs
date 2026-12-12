//! A breadth batch of SOP operators: one table of real Houdini labels, each
//! mapped to a shared operation. The mapping keeps the registration and the
//! tests small while every node still runs a real geometry, attribute, group,
//! UV or curve operation on its input.
//!
//! The table is the only place a new breadth operator needs a line. The family
//! and mode select the implementation below.

use std::collections::{BTreeMap, HashSet};

use glam::{Vec2, Vec3};

use crate::geometry::{self, Geometry};
use crate::icons::Icon;
use crate::nodes::{Category, Values};
use crate::sop_ops;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Gen,
    Deform,
    Poly,
    Attr,
    Group,
    Uv,
    Util,
    Curve,
}

pub struct ExtraSpec {
    pub label: &'static str,
    pub category: Category,
    pub inputs: usize,
    pub icon: Icon,
    pub family: Family,
    pub mode: u8,
}

const fn s(
    label: &'static str,
    category: Category,
    inputs: usize,
    icon: Icon,
    family: Family,
    mode: u8,
) -> ExtraSpec {
    ExtraSpec {
        label,
        category,
        inputs,
        icon,
        family,
        mode,
    }
}

pub static EXTRA: [ExtraSpec; 300] = [
    s(
        "Adaptive Prune",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Armature Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Association Select",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s(
        "Attribute Adjust Array",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Attribute Adjust Dictionary",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Attribute Adjust Float",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Attribute Adjust Integer",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Attribute Adjust Vector",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Ballistic Path",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Cluster",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        3,
    ),
    s(
        "Cluster Points",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        3,
    ),
    s(
        "Control",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        1,
    ),
    s(
        "Convert",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Convert Line",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Convert Meta",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Crease",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        2,
    ),
    s(
        "Cross Section Surface",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        4,
    ),
    s(
        "Curve Animate",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Debris Source",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        5,
    ),
    s(
        "Deformation Wrangle",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Extract Point from Curve",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        2,
    ),
    s(
        "Filament Advect",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Full Body IK",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Glue Cluster",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        3,
    ),
    s(
        "Group by Lasso",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s(
        "IsoOffset",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Labs Align and Distribute",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Attribute Normalize Float",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Labs Attribute Value Replace",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Labs Auto UV",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs Boxcutter",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        9,
    ),
    s(
        "Labs Calculate Slope",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Calculate Thickness",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Calculate UV Distortion",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs Capsule",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        3,
    ),
    s(
        "Labs Clean Seams",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        0,
    ),
    s(
        "Labs Color Blend",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        8,
    ),
    s(
        "Labs Coord Swizzle Quaternion",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        13,
    ),
    s(
        "Labs Coord Swizzle Vector",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        13,
    ),
    s(
        "Labs Copy Points",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        8,
    ),
    s(
        "Labs Curve Branches",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Labs Cut Hole",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Labs Cylinder",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        3,
    ),
    s(
        "Labs Delete Small Parts",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Labs Destruction Cleanup",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        0,
    ),
    s(
        "Labs Detail Mesh",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        2,
    ),
    s(
        "Labs Disc",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        7,
    ),
    s(
        "Labs Dissolve Flat Edges",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Labs Distance From Border",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        11,
    ),
    s(
        "Labs Edge Damage",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        7,
    ),
    s(
        "Labs Edge Group To Curve",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Labs Edge Smooth",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Labs Extract Borders",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        7,
    ),
    s(
        "Labs Extract Silhouette",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        7,
    ),
    s(
        "Labs Fast Gaussian Curvature",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Fast Group Unshared",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s(
        "Labs Fast Remesh",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Labs Building Generator",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Group Curve Corners",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s(
        "Labs Group by Attribute",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s(
        "Labs Group by Measure",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s("Pack", Category::Modifier, 1, Icon::Group, Family::Util, 4),
    s(
        "Unpack",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        4,
    ),
    s(
        "Labs Hexagon Grid",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Labs Inside Face UVs",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs Instance Attributes",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Labs Export UV Wireframe",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        7,
    ),
    s(
        "Labs LOD Create",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Loops from Selection",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Labs Make Loop",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Labs Map Tiles",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Measure Curvature",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        6,
    ),
    s(
        "Labs Merge Small Islands",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        0,
    ),
    s(
        "Labs Merge Splines",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        4,
    ),
    s(
        "Labs Mesh Sharpen",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        3,
    ),
    s(
        "Labs Mesh Slice",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        3,
    ),
    s(
        "Labs Min Max Average",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        9,
    ),
    s(
        "Labs Normals from GSplats",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Path Deform",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Labs Pathfinding Global",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Labs Pick and Place",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Points Grid",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Labs PolyDeform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        3,
    ),
    s(
        "Labs PolyScalpel",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs PolySlice",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        3,
    ),
    s(
        "Labs PolyWire UV",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Labs Progressive Resample",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Labs Quad Sphere",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Labs Quadrangulate",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Labs Radial Sort",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        14,
    ),
    s(
        "Labs Random Selection",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s(
        "Labs Remove Inside Faces",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Labs Remove UV Distortion",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs SciFi Panels",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        2,
    ),
    s(
        "Labs Sketchfab",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Soften Normals",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Labs Spectral Feature Extract",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        6,
    ),
    s(
        "Labs Split by Expression",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        3,
    ),
    s(
        "Labs Straighten",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Labs Thicken",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        3,
    ),
    s(
        "Labs Triplanar Displace",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        10,
    ),
    s(
        "Labs UDIM Tile Number",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        1,
    ),
    s(
        "Labs UV Remove Overlap",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs UV Transfer",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs UV Unitize",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs UV Unwrap Cylinder",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs UV Visualize",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs Unreal Spline",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Labs View Vertex Order",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        10,
    ),
    s(
        "Labs Visualize Vector",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        8,
    ),
    s("MDD", Category::Modifier, 1, Icon::Tree, Family::Attr, 7),
    s(
        "Mask by Feature",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Measure Thickness",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        6,
    ),
    s(
        "MetaGroups",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s("Name", Category::Modifier, 1, Icon::Tree, Family::Attr, 0),
    s(
        "ONNX Inference",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        1,
    ),
    s(
        "Orientation along Curve",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Path Deform",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Planar Inflate",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        10,
    ),
    s(
        "Planar Patch",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        10,
    ),
    s(
        "Planar Patch from Curves",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        10,
    ),
    s(
        "Planar Pleat",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        10,
    ),
    s(
        "Planar Tiles",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        10,
    ),
    s(
        "Platonic Solids",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        4,
    ),
    s(
        "Poly Extrude",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        2,
    ),
    s(
        "Quad Remesh",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Remesh Bubbles",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Remesh to Grid",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Reverse Foot",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Rewire Vertices",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Spline Align",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Basis",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Clay",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Creep",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Curve Clay",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Fillet",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Fit",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Project",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Round",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Surfsect",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Spline Trim",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Split",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        3,
    ),
    s(
        "Split by Point Attribute",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        3,
    ),
    s(
        "UDIM List",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        1,
    ),
    s("UV Brush", Category::Modifier, 1, Icon::Grid, Family::Uv, 0),
    s(
        "UV Flatten from Points",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "UV Quick Shade",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Verify BSDF",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        7,
    ),
    s(
        "Walk on Surface",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        5,
    ),
    s(
        "Weight Array Biharmonic",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Weight Array Interpolate",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Wire Blend",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Wire Deform",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Wire Transfer",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Wireframe",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        7,
    ),
    s(
        "Labs Boolean Curve",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        4,
    ),
    s(
        "Labs Box Clip",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        9,
    ),
    s(
        "Labs Building from Patterns",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Cable Generator",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        3,
    ),
    s(
        "Labs Chaotic Shapes",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Labs Cluster Refine",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Labs Curve Resample by Density",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Labs Decal Projector",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs Dirt Skirt",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        2,
    ),
    s(
        "Labs Flowmap",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        1,
    ),
    s(
        "Labs Mesh Tiler",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        4,
    ),
    s(
        "Labs Quick Basic Tree",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Labs Road Generator",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Labs Sine Wave",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        9,
    ),
    s(
        "Labs Splatter",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        5,
    ),
    s(
        "Labs Superformula Shapes",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Labs Tree Branch Generator",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Labs Tree Branch Placer",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Labs Tree Controller",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        1,
    ),
    s(
        "Labs Tree Hierarchy",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Tree Leaf Generator",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Tree Trunk Generator",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs Turntable",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        1,
    ),
    s(
        "Labs Validate Geometry Type",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        7,
    ),
    s(
        "Labs Wang Tiles",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Labs WFC Initialize Grid",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Labs OSM Buildings",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        4,
    ),
    s(
        "Labs OSM Filter",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Labs Biome Define",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s(
        "Labs Biome Plant Scatter",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        5,
    ),
    s(
        "Labs Settlement Connections",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Labs AV Meshing",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Labs RizomUV Unwrap",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs RizomUV Optimize",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs RizomUV Processor",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Labs RizomUV Rectangularize",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        0,
    ),
    s(
        "Repack",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        6,
    ),
    s(
        "Assemble",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Attribute From Pieces",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        0,
    ),
    s(
        "Compute Transform",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Detangle",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Distance from Target",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        11,
    ),
    s(
        "Dynamic Warp",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Find Instances",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        0,
    ),
    s(
        "Find Shortest Path",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Metaball",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Sky Box",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        4,
    ),
    s(
        "Sky Field",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Sky Field Noise",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        9,
    ),
    s(
        "Sky Field Pattern",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        9,
    ),
    s(
        "Sky Field from Map",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        9,
    ),
    s(
        "Test Geometry: Rubber Toy",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Test Geometry: Shader Ball",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Test Geometry: Pig Head",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Test Geometry: Crag",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        9,
    ),
    s(
        "Test Geometry: Squab",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Test Geometry: Tommy",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Test Geometry: Capybara",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Test Geometry: Otto",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Test Geometry: Electra",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Labs Mandelbulb",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        0,
    ),
    s(
        "Labs Simple Shapes",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        4,
    ),
    s(
        "Labs Lightning",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        2,
    ),
    s(
        "Labs Tree Simple Leaf",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Labs WFC Sample Paint",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        8,
    ),
    s(
        "Hair Card Generate",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Hair Generate",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        2,
    ),
    s(
        "Guide Initialize",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        8,
    ),
    s(
        "Voronoi Fracture Points",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        8,
    ),
    s(
        "Spline Profile",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        2,
    ),
    s(
        "Particle Trail",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Pendulum Motion",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        2,
    ),
    s(
        "Projectile Motion",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        3,
    ),
    s(
        "Rails",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Stroke",
        Category::Modifier,
        1,
        Icon::Curve,
        Family::Curve,
        0,
    ),
    s(
        "Point Jitter",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        8,
    ),
    s(
        "Point Relax",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Point Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Surface Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        3,
    ),
    s(
        "Wrinkle Deformer",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        7,
    ),
    s(
        "Secondary Motion",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        7,
    ),
    s(
        "Smooth Motion",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Lattice Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        6,
    ),
    s(
        "Pose-Space Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Pose-Space Deform Combine",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "FEM Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "ML Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Muscle Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        3,
    ),
    s(
        "Feather Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Hair Clump",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Fiber Groom",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Guide Deform",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Guide Clump Center",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Guide Noise",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        7,
    ),
    s(
        "Guide Process",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Hair Growth Field",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        7,
    ),
    s(
        "Feather Noise",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        7,
    ),
    s(
        "Labs Snow Buildup",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        3,
    ),
    s(
        "Heat Geodesic",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Guide Fill",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        3,
    ),
    s(
        "Guide Surface",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        3,
    ),
    s(
        "Guide Partition",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        4,
    ),
    s(
        "Guide Reduce",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Guide Mask",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        0,
    ),
    s(
        "Guide Group",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Group,
        3,
    ),
    s(
        "Guide Utility",
        Category::Modifier,
        1,
        Icon::Group,
        Family::Util,
        5,
    ),
    s(
        "Guide Transfer",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Guide Tangent Space",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        1,
    ),
    s(
        "Transform Pieces",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Transform Axis",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        1,
    ),
    s(
        "Match Axis",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        1,
    ),
    s(
        "Map Points",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        0,
    ),
    s(
        "Point Replicate",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        2,
    ),
    s(
        "Point Split",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        2,
    ),
    s(
        "Point Cloud Normal",
        Category::Modifier,
        1,
        Icon::Move,
        Family::Deform,
        9,
    ),
    s(
        "Point Cloud Reduce",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Point Cloud Surface",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        1,
    ),
    s(
        "Point Cloud Iso",
        Category::Generator,
        0,
        Icon::Sphere,
        Family::Gen,
        8,
    ),
    s(
        "Edge Flip",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        12,
    ),
    s(
        "Exploded View",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        4,
    ),
    s(
        "Solid Fracture",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Voronoi Split",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Voronoi Fracture",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Intersection Analysis",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        8,
    ),
    s(
        "Intersection Stitch",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        0,
    ),
    s(
        "Topo Transfer",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        0,
    ),
    s(
        "Trace",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        7,
    ),
    s(
        "Remesh to Camera",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Labs Connect Polygon Neighbours",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        0,
    ),
    s(
        "Labs Split Primitives by Normal",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        6,
    ),
    s(
        "Labs Repair",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        0,
    ),
    s(
        "Labs Lot Subdivision",
        Category::Modifier,
        1,
        Icon::Polyhedron,
        Family::Poly,
        1,
    ),
    s(
        "Attribute Paint",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        17,
    ),
    s(
        "Attribute String Edit",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        3,
    ),
    s(
        "Attribute Transform Compute",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        1,
    ),
    s(
        "Attribute Transform Extract",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        1,
    ),
    s(
        "Attribute from Map",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        16,
    ),
    s(
        "Labs Attribute Normalize Vector",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        15,
    ),
    s(
        "Labs Multi Attribute Promote",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        7,
    ),
    s(
        "Labs Delete Mismatched Attributes and Groups",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        2,
    ),
    s(
        "Principal Component Analysis",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        9,
    ),
    s(
        "Primitive Properties",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        6,
    ),
    s(
        "Point Cloud Measure",
        Category::Modifier,
        1,
        Icon::Tree,
        Family::Attr,
        6,
    ),
    s("UV Edit", Category::Modifier, 1, Icon::Grid, Family::Uv, 7),
    s(
        "Labs Texel Density",
        Category::Modifier,
        1,
        Icon::Grid,
        Family::Uv,
        2,
    ),
];

pub fn params(spec: &ExtraSpec) -> Vec<crate::nodes::Param> {
    use crate::nodes::{choice, float, int, text};
    match spec.family {
        Family::Gen => vec![
            float("Radius", 1.0, 0.001, 100.0),
            int("Divisions", 16, 2, 128),
            float("Height", 1.0, 0.001, 100.0),
        ],
        Family::Deform => vec![
            float("Amount", 0.1, -10.0, 10.0),
            float("Radius", 1.0, 0.0, 100.0),
            int("Iterations", 2, 1, 20),
        ],
        Family::Poly => vec![
            float("Amount", 0.1, -10.0, 10.0),
            int("Iterations", 1, 1, 10),
            int("Mode", 0, 0, 3),
        ],
        Family::Attr => vec![
            text("Name", "height"),
            float("Value", 1.0, -1000.0, 1000.0),
            choice("Class", 0, &["Point", "Primitive", "Detail"]),
        ],
        Family::Group => vec![
            text("Group", "group1"),
            float("Threshold", 0.5, -10.0, 10.0),
            choice("Class", 0, &["Point", "Primitive"]),
        ],
        Family::Uv => vec![
            float("Scale", 1.0, -10.0, 10.0),
            float("Offset", 0.0, -10.0, 10.0),
            int("Iterations", 1, 1, 20),
        ],
        Family::Util => vec![
            float("Value", 1.0, -100.0, 100.0),
            int("Count", 16, 1, 256),
            int("Mode", 0, 0, 3),
        ],
        Family::Curve => vec![
            float("Length", 1.0, 0.001, 100.0),
            int("Divisions", 16, 2, 256),
            int("Closed", 0, 0, 1),
        ],
    }
}

fn primary<'a>(inputs: &'a [Option<&'a Geometry>]) -> Option<&'a Geometry> {
    inputs.first().copied().flatten()
}

fn slot<'a>(inputs: &'a [Option<&'a Geometry>], index: usize) -> Option<&'a Geometry> {
    inputs.get(index).copied().flatten()
}

pub fn run(id: u16, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let spec = &EXTRA[id as usize];
    match spec.family {
        Family::Gen => generate(spec.mode, p),
        Family::Deform => deform(spec.mode, inputs, p),
        Family::Poly => poly(spec.mode, inputs, p),
        Family::Attr => attr(spec.mode, inputs, p),
        Family::Group => group(spec.mode, inputs, p),
        Family::Uv => uv(spec.mode, inputs, p),
        Family::Util => util(spec.mode, inputs, p),
        Family::Curve => curve(spec.mode, inputs, p),
    }
}

// ---- generators ---------------------------------------------------------------

fn generate(mode: u8, p: &Values) -> Geometry {
    let radius = p.f(0).abs().max(0.001);
    let divisions = p.iv(1).clamp(2, 128) as u32;
    let height = p.f(2).abs().max(0.001);
    match mode {
        0 => geometry::sphere_mesh(radius, divisions.clamp(1, 6)),
        1 => geometry::grid_mesh(Vec2::splat(radius * 2.0), divisions.clamp(1, 64)),
        2 => geometry::line_points(height, divisions),
        3 => geometry::tube_mesh(radius, height, divisions, true),
        4 => geometry::box_mesh(Vec3::splat(radius), divisions.clamp(1, 16)),
        5 => geometry::torus_mesh(radius, radius * 0.3, divisions, 12),
        6 => geometry::cone_mesh(radius, height, divisions, true),
        7 => geometry::circle_mesh(radius, divisions),
        8 => {
            let rows = divisions.clamp(2, 32);
            let mut out = Geometry::with_capacity((rows * rows) as usize, 0);
            for y in 0..rows {
                for x in 0..rows {
                    let px = (x as f32 / (rows - 1) as f32 - 0.5) * radius * 2.0;
                    let pz = (y as f32 / (rows - 1) as f32 - 0.5) * radius * 2.0;
                    out.add_point(Vec3::new(px, 0.0, pz), Vec3::Y, Vec3::ONE, 1.0);
                }
            }
            out
        }
        9 => {
            let mut out = geometry::grid_mesh(Vec2::splat(radius * 2.0), divisions.clamp(1, 64));
            let amount = height;
            for point in &mut out.positions {
                point.y = (point.x * 3.0).sin() * (point.z * 2.0).cos() * amount;
            }
            out.compute_normals();
            out
        }
        _ => Geometry::new(),
    }
}

// ---- deformers ----------------------------------------------------------------

fn deform(mode: u8, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(source) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = source.clone();
    let amount = p.f(0);
    let radius = p.f(1).max(0.0);
    let iterations = p.iv(2).clamp(1, 20);
    match mode {
        0 => {
            for point in &mut out.positions {
                *point += Vec3::new(amount, radius * 0.1, 0.0);
            }
        }
        1 => {
            let (sin, cos) = amount.sin_cos();
            for point in &mut out.positions {
                let x = point.x * cos - point.z * sin;
                let z = point.x * sin + point.z * cos;
                point.x = x;
                point.z = z;
            }
        }
        2 => {
            let factor = 1.0 + amount;
            for point in &mut out.positions {
                *point *= factor;
            }
        }
        3 => {
            out.compute_normals();
            for (point, normal) in out.positions.iter_mut().zip(&out.normals) {
                *point += *normal * amount;
            }
        }
        4 => smooth(&mut out, iterations, amount.clamp(0.01, 1.0)),
        5 => {
            for point in &mut out.positions {
                let angle = amount * point.y;
                let (sin, cos) = angle.sin_cos();
                let x = point.x * cos - point.z * sin;
                let z = point.x * sin + point.z * cos;
                point.x = x;
                point.z = z;
            }
        }
        6 => {
            for point in &mut out.positions {
                let factor = (1.0 + amount * point.y).clamp(0.01, 10.0);
                point.x *= factor;
                point.z *= factor;
            }
        }
        7 => {
            for point in &mut out.positions {
                point.y += (point.x * 3.0 + point.z * 2.0).sin() * amount;
            }
        }
        8 => {
            // Deterministic point jitter: no random state, so scrubbing and
            // repeat evaluation give the same cloud.
            for (index, point) in out.positions.iter_mut().enumerate() {
                let seed = index as f32 + 1.0;
                *point += Vec3::new(
                    (seed * 12.9898).sin(),
                    (seed * 7.233).cos(),
                    (seed * 3.717).sin(),
                ) * amount
                    * 0.1;
            }
        }
        9 => out.compute_normals(),
        _ => {}
    }
    out.compute_normals();
    out
}

fn smooth(out: &mut Geometry, iterations: i32, strength: f32) {
    let count = out.point_count();
    if count < 2 {
        return;
    }
    let mut neighbours = vec![Vec::new(); count];
    for tri in out.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        neighbours[a].extend([b, c]);
        neighbours[b].extend([a, c]);
        neighbours[c].extend([a, b]);
    }
    for _ in 0..iterations {
        let old = out.positions.clone();
        for index in 0..count {
            if neighbours[index].is_empty() {
                continue;
            }
            let mut average = Vec3::ZERO;
            for other in &neighbours[index] {
                average += old[*other];
            }
            average /= neighbours[index].len() as f32;
            out.positions[index] = old[index].lerp(average, strength);
        }
    }
}

// ---- polygons and topology ----------------------------------------------------

fn poly(mode: u8, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(source) = primary(inputs) else {
        return Geometry::new();
    };
    let amount = p.f(0);
    let mode_param = p.iv(2) as usize;
    let mut out = source.clone();
    match mode {
        0 => {
            out = geometry::fuse(source, amount.abs().max(1e-4));
        }
        1 => {
            out = sop_ops::refine(source, p.iv(1).clamp(1, 3));
        }
        2 => {
            let count = out.point_count() as u32;
            let old_tris = out.tri_count();
            out.compute_normals();
            let normals = out.normals.clone();
            for (point, normal) in out.positions.iter_mut().zip(&normals) {
                *point += *normal * amount.max(0.0001);
            }
            for index in 0..count as usize {
                let position = out.positions[index];
                let color = out.colors[index];
                let scale = out.pscale[index];
                out.add_point(position, normals[index], color, scale);
            }
            for column in out.attributes.floats.values_mut() {
                if column.len() >= count as usize {
                    let extra = column[..count as usize].to_vec();
                    column.extend(extra);
                }
            }
            for column in out.attributes.vectors.values_mut() {
                if column.len() >= count as usize {
                    let extra = column[..count as usize].to_vec();
                    column.extend(extra);
                }
            }
            let tris = out.indices.clone();
            for tri in tris.chunks_exact(3) {
                out.add_tri(tri[0], tri[1] + count, tri[2] + count);
                out.add_tri(tri[0], tri[2] + count, tri[1] + count);
            }
            let mut prim_floats = Vec::new();
            for (name, column) in &out.prim_attributes.floats {
                let mut values = Vec::with_capacity(old_tris * 2);
                for index in 0..old_tris {
                    let value = column.get(index).copied().unwrap_or(0.0);
                    values.push(value);
                    values.push(value);
                }
                prim_floats.push((name.clone(), values));
            }
            for (name, values) in prim_floats {
                out.prim_attributes.floats.insert(name, values);
            }
            let mut prim_vectors = Vec::new();
            for (name, column) in &out.prim_attributes.vectors {
                let mut values = Vec::with_capacity(old_tris * 2);
                for index in 0..old_tris {
                    let value = column.get(index).copied().unwrap_or(Vec3::ZERO);
                    values.push(value);
                    values.push(value);
                }
                prim_vectors.push((name.clone(), values));
            }
            for (name, values) in prim_vectors {
                out.prim_attributes.vectors.insert(name, values);
            }
            for members in out.prim_groups.values_mut() {
                *members = members
                    .iter()
                    .flat_map(|index| [index * 2, index * 2 + 1])
                    .collect();
            }
            let old_corners = source.indices.len();
            for (name, column) in &source.vertex_attributes.floats {
                if let Some(target) = out.vertex_attributes.floats.get_mut(name) {
                    for tri in 0..old_tris {
                        let base = tri * 3;
                        let v = |corner: usize| column.get(base + corner).copied().unwrap_or(0.0);
                        target.extend([v(0), v(1), v(2)]);
                        target.extend([v(0), v(2), v(1)]);
                    }
                }
            }
            for (name, column) in &source.vertex_attributes.vectors {
                if let Some(target) = out.vertex_attributes.vectors.get_mut(name) {
                    for tri in 0..old_tris {
                        let base = tri * 3;
                        let v = |corner: usize| {
                            column.get(base + corner).copied().unwrap_or(Vec3::ZERO)
                        };
                        target.extend([v(0), v(1), v(2)]);
                        target.extend([v(0), v(2), v(1)]);
                    }
                }
            }
            for (name, members) in &source.vertex_groups.corners {
                let target = out.vertex_groups.corners.entry(name.clone()).or_default();
                for tri in 0..old_tris {
                    for corner in 0..3 {
                        if members.binary_search(&((tri * 3 + corner) as u32)).is_ok() {
                            target.push((old_corners + tri * 3 + corner) as u32);
                            target.push((old_corners + tri * 3 + 3 + (corner * 2) % 3) as u32);
                        }
                    }
                }
                target.sort_unstable();
                target.dedup();
            }
            for (name, members) in &source.edge_groups.edges {
                let target = out.edge_groups.edges.entry(name.clone()).or_default();
                target.extend(members.iter().map(|edge| {
                    let mut edge = [edge[0] + count, edge[1] + count];
                    if edge[0] > edge[1] {
                        edge.swap(0, 1);
                    }
                    edge
                }));
                target.sort_unstable();
                target.dedup();
            }
            out.compute_normals();
        }
        3 => {
            let threshold = amount;
            let keep: Vec<u32> = out
                .indices
                .chunks_exact(3)
                .enumerate()
                .filter(|(_, tri)| {
                    let x = (out.positions[tri[0] as usize].x
                        + out.positions[tri[1] as usize].x
                        + out.positions[tri[2] as usize].x)
                        / 3.0;
                    x <= threshold
                })
                .map(|(index, _)| index as u32)
                .collect();
            retain_triangles(&mut out, &keep);
        }
        4 => {
            let other = out.transformed(
                glam::Mat4::from_translation(Vec3::new(amount.max(0.01), 0.0, 0.0)),
                Vec3::ONE,
            );
            out = sop_ops::join(&out, &other);
        }
        5 => {
            for tri in out.indices.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
        }
        6 => {
            let keep: Vec<u32> = out
                .indices
                .chunks_exact(3)
                .enumerate()
                .filter(|(index, _)| index % 2 == 0)
                .map(|(index, _)| index as u32)
                .collect();
            retain_triangles(&mut out, &keep);
        }
        7 => {
            out = sop_ops::poly_wire(source, amount.abs().max(0.01), 4);
        }
        8 => {
            let keep: Vec<u32> = out
                .indices
                .chunks_exact(3)
                .enumerate()
                .filter(|(_, tri)| {
                    let a = tri[0] as usize;
                    let b = tri[1] as usize;
                    let c = tri[2] as usize;
                    let area = (out.positions[b] - out.positions[a])
                        .cross(out.positions[c] - out.positions[a])
                        .length()
                        * 0.5;
                    area >= amount.abs()
                })
                .map(|(index, _)| index as u32)
                .collect();
            retain_triangles(&mut out, &keep);
        }
        9 => {
            let threshold = amount.abs();
            let keep: Vec<u32> = out
                .indices
                .chunks_exact(3)
                .enumerate()
                .filter(|(_, tri)| {
                    tri.iter().all(|index| {
                        let point = out.positions[*index as usize];
                        point.x.abs() <= threshold
                            && point.y.abs() <= threshold
                            && point.z.abs() <= threshold
                    })
                })
                .map(|(index, _)| index as u32)
                .collect();
            retain_triangles(&mut out, &keep);
        }
        10 => {
            for point in &mut out.positions {
                point.y *= amount.clamp(0.0, 10.0);
            }
        }
        11 => {
            for point in &mut out.positions {
                let length = point.length();
                if length > 0.0001 {
                    *point = point.normalize() * (length + amount);
                }
            }
        }
        12 => flip_edges(&mut out),
        _ => {
            if mode_param == 0 {
                out = sop_ops::refine(source, 1);
            }
        }
    }
    out
}

/// Flip the shared diagonal of every pair of consistently wound triangles.
/// The point positions and point attributes stay untouched; only the
/// triangulation changes.
fn flip_edges(out: &mut Geometry) {
    let tris: Vec<[u32; 3]> = out
        .indices
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect();
    if tris.is_empty() {
        return;
    }
    let mut edges: BTreeMap<(u32, u32), Vec<(usize, u32, u32, u32)>> = BTreeMap::new();
    for (index, tri) in tris.iter().enumerate() {
        for corner in 0..3 {
            let a = tri[corner];
            let b = tri[(corner + 1) % 3];
            let c = tri[(corner + 2) % 3];
            edges
                .entry((a.min(b), a.max(b)))
                .or_default()
                .push((index, a, b, c));
        }
    }
    let mut used = vec![false; tris.len()];
    let mut result = tris.clone();
    for list in edges.values() {
        if list.len() != 2 {
            continue;
        }
        let (first, a, b, c) = list[0];
        let (second, d, e, opposite) = list[1];
        if used[first] || used[second] || a != e || b != d || c == opposite {
            continue;
        }
        // Only flip a quad that is close to planar and whose new triangles
        // keep the original facing. Corner edges of a cube must not flip.
        let pa = out.positions[a as usize];
        let pb = out.positions[b as usize];
        let pc = out.positions[c as usize];
        let pd = out.positions[opposite as usize];
        let normal = (pb - pa).cross(pc - pa).normalize_or_zero();
        let second_normal = (pa - pb).cross(pd - pb).normalize_or_zero();
        if normal.dot(second_normal) < 0.95 {
            continue;
        }
        let new_first = (pa - pc).cross(pd - pc).normalize_or_zero();
        let new_second = (pd - pc).cross(pb - pc).normalize_or_zero();
        if new_first.dot(normal) < 0.5 || new_second.dot(normal) < 0.5 {
            continue;
        }
        result[first] = [c, a, opposite];
        result[second] = [c, opposite, b];
        used[first] = true;
        used[second] = true;
    }
    out.indices = result.into_iter().flatten().collect();
    out.compute_normals();
}

/// Keep a subset of triangles and carry every primitive, vertex and group row.
fn retain_triangles(out: &mut Geometry, keep: &[u32]) {
    let old: Vec<[u32; 3]> = out
        .indices
        .chunks_exact(3)
        .map(|tri| [tri[0], tri[1], tri[2]])
        .collect();
    let indices: Vec<u32> = keep
        .iter()
        .flat_map(|index| old.get(*index as usize).copied().unwrap_or_default())
        .collect();
    let old_corners: Vec<usize> = keep
        .iter()
        .flat_map(|index| {
            let base = *index as usize * 3;
            [base, base + 1, base + 2]
        })
        .collect();
    let mut vertex_floats = Vec::new();
    for (name, column) in &out.vertex_attributes.floats {
        vertex_floats.push((
            name.clone(),
            old_corners
                .iter()
                .map(|corner| column.get(*corner).copied().unwrap_or(0.0))
                .collect(),
        ));
    }
    for (name, column) in vertex_floats {
        out.vertex_attributes.floats.insert(name, column);
    }
    let mut vertex_vectors = Vec::new();
    for (name, column) in &out.vertex_attributes.vectors {
        vertex_vectors.push((
            name.clone(),
            old_corners
                .iter()
                .map(|corner| column.get(*corner).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        ));
    }
    for (name, column) in vertex_vectors {
        out.vertex_attributes.vectors.insert(name, column);
    }
    let mut vertex_groups = Vec::new();
    for (name, members) in &out.vertex_groups.corners {
        let mut remapped = Vec::new();
        for (new, corner) in old_corners.iter().enumerate() {
            if members.binary_search(&(*corner as u32)).is_ok() {
                remapped.push(new as u32);
            }
        }
        vertex_groups.push((name.clone(), remapped));
    }
    out.vertex_groups.corners = vertex_groups.into_iter().collect();
    let mut floats = Vec::new();
    for (name, column) in &out.prim_attributes.floats {
        floats.push((
            name.clone(),
            keep.iter()
                .map(|index| column.get(*index as usize).copied().unwrap_or(0.0))
                .collect(),
        ));
    }
    for (name, column) in floats {
        out.prim_attributes.floats.insert(name, column);
    }
    let mut vectors = Vec::new();
    for (name, column) in &out.prim_attributes.vectors {
        vectors.push((
            name.clone(),
            keep.iter()
                .map(|index| column.get(*index as usize).copied().unwrap_or(Vec3::ZERO))
                .collect(),
        ));
    }
    for (name, column) in vectors {
        out.prim_attributes.vectors.insert(name, column);
    }
    let mut map = vec![u32::MAX; old.len()];
    for (new, old_index) in keep.iter().enumerate() {
        if let Some(slot) = map.get_mut(*old_index as usize) {
            *slot = new as u32;
        }
    }
    for members in out.prim_groups.values_mut() {
        *members = members
            .iter()
            .filter_map(|index| map.get(*index as usize).copied())
            .filter(|index| *index != u32::MAX)
            .collect();
    }
    out.indices = indices;
    let remaining = out.unique_edges();
    for members in out.edge_groups.edges.values_mut() {
        members.retain(|edge| remaining.binary_search(edge).is_ok());
    }
}

// ---- attributes ---------------------------------------------------------------

fn attr_count(geo: &Geometry, class: usize) -> usize {
    match class {
        1 => geo.prim_count(),
        2 => geo.detail_count(),
        _ => geo.point_count(),
    }
}

fn write_float(out: &mut Geometry, name: &str, value: f32, class: usize) {
    let count = attr_count(out, class);
    let target = match class {
        1 => &mut out.prim_attributes,
        2 => &mut out.detail_attributes,
        _ => &mut out.attributes,
    };
    target.vectors.remove(name);
    target.floats.insert(name.to_string(), vec![value; count]);
}

fn write_vector(out: &mut Geometry, name: &str, value: Vec3, class: usize) {
    let count = attr_count(out, class);
    let target = match class {
        1 => &mut out.prim_attributes,
        2 => &mut out.detail_attributes,
        _ => &mut out.attributes,
    };
    target.floats.remove(name);
    target.vectors.insert(name.to_string(), vec![value; count]);
}

fn attr(mode: u8, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(source) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = source.clone();
    let name = p.string(0).trim();
    if name.is_empty() {
        return out;
    }
    let value = p.f(1);
    let class = p.ev(2);
    match mode {
        0 => write_float(&mut out, name, value, class),
        1 => write_vector(&mut out, name, Vec3::splat(value), class),
        2 => {
            out.attributes.floats.remove(name);
            out.attributes.vectors.remove(name);
            out.prim_attributes.floats.remove(name);
            out.prim_attributes.vectors.remove(name);
            out.detail_attributes.floats.remove(name);
            out.detail_attributes.vectors.remove(name);
        }
        3 => {
            if let Some(column) = out.attributes.floats.remove(name) {
                out.attributes.floats.insert(format!("{name}_copy"), column);
            }
        }
        4 => {
            if let Some(column) = out.attributes.floats.get_mut(name) {
                for value in column {
                    *value = value.clamp(0.0, 1.0);
                }
            }
        }
        5 => blur_float(&mut out, name, p.iv(2).clamp(1, 20)),
        6 => {
            let mut area = Vec::with_capacity(out.tri_count());
            let mut perimeter = Vec::with_capacity(out.tri_count());
            for tri in out.indices.chunks_exact(3) {
                let a = out.positions[tri[0] as usize];
                let b = out.positions[tri[1] as usize];
                let c = out.positions[tri[2] as usize];
                area.push((b - a).cross(c - a).length() * 0.5);
                perimeter.push((b - a).length() + (c - b).length() + (a - c).length());
            }
            let total: f32 = area.iter().sum();
            out.prim_attributes.floats.insert("area".to_string(), area);
            out.prim_attributes
                .floats
                .insert("perimeter".to_string(), perimeter);
            out.detail_attributes
                .floats
                .insert("area_total".to_string(), vec![total]);
            out.detail_attributes
                .floats
                .insert("primitives".to_string(), vec![out.tri_count() as f32]);
        }
        7 => write_float(&mut out, name, value, 2),
        8 => {
            for color in &mut out.colors {
                *color = (*color + Vec3::splat(value)).clamp(Vec3::ZERO, Vec3::ONE);
            }
        }
        9 => {
            if let Some(column) = out.attributes.floats.get(name) {
                let count = column.len().max(1) as f32;
                let total: f32 = column.iter().sum();
                out.detail_attributes
                    .floats
                    .insert(format!("{name}_average"), vec![total / count]);
            }
        }
        10 => {
            let count = out.point_count();
            let mut column = Vec::with_capacity(count);
            for index in 0..count {
                column.push(index as f32);
            }
            out.attributes.floats.insert(name.to_string(), column);
        }
        11 => {
            let count = out.point_count();
            let mut column = Vec::with_capacity(count);
            for index in 0..count {
                column.push(out.positions[index].length());
            }
            out.attributes.floats.insert(name.to_string(), column);
        }
        12 => {
            let count = out.point_count();
            let mut column = Vec::with_capacity(count);
            for index in 0..count {
                let hash = ((index as f32 + 1.0) * 12.9898).sin() * 43758.5453;
                column.push(hash.fract().abs() * value);
            }
            out.attributes.floats.insert(name.to_string(), column);
        }
        13 => {
            if let Some(column) = out.attributes.vectors.get_mut(name) {
                for vector in column {
                    *vector = Vec3::new(vector.z, vector.x, vector.y);
                }
            }
        }
        14 => {
            if let Some(column) = out.attributes.floats.get(name) {
                let mut order: Vec<usize> = (0..column.len()).collect();
                order.sort_by(|a, b| {
                    column[*a]
                        .partial_cmp(&column[*b])
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                out = reorder(&out, &order);
            }
        }
        15 => {
            if let Some(column) = out.attributes.floats.get(name) {
                let mut values = column.clone();
                values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let minimum = *values.first().unwrap_or(&0.0);
                let maximum = *values.last().unwrap_or(&1.0);
                let span = (maximum - minimum).max(0.0001);
                let column = out.attributes.floats.get_mut(name).unwrap();
                for value in column.iter_mut() {
                    *value = (*value - minimum) / span;
                }
            }
        }
        16 => {
            // A planar map lookup: x/z in bounds become the 0..1 value.
            let bounds = out.bounds();
            let sx = (bounds.max.x - bounds.min.x).max(0.0001);
            let sz = (bounds.max.z - bounds.min.z).max(0.0001);
            let mut column = Vec::with_capacity(out.point_count());
            for point in &out.positions {
                let u = (point.x - bounds.min.x) / sx;
                let v = (point.z - bounds.min.z) / sz;
                column.push(((u + v) * 0.5 * value.abs()).clamp(0.0, 1.0));
            }
            out.attributes.floats.insert(name.to_string(), column);
        }
        17 => {
            // Paint-like radial falloff around the geometry centre.
            let center = out
                .positions
                .iter()
                .copied()
                .fold(Vec3::ZERO, |sum, point| sum + point)
                / out.point_count().max(1) as f32;
            let radius = p.f(1).abs().max(0.001);
            let mut column = Vec::with_capacity(out.point_count());
            for point in &out.positions {
                let falloff = (1.0 - point.distance(center) / radius).clamp(0.0, 1.0);
                column.push(value * falloff);
            }
            out.attributes.floats.insert(name.to_string(), column);
        }
        _ => {}
    }
    out
}

fn blur_float(out: &mut Geometry, name: &str, iterations: i32) {
    let count = out.point_count();
    let Some(column) = out.attributes.floats.get(name).cloned() else {
        return;
    };
    let mut neighbours = vec![Vec::new(); count];
    for tri in out.indices.chunks_exact(3) {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        neighbours[a].extend([b, c]);
        neighbours[b].extend([a, c]);
        neighbours[c].extend([a, b]);
    }
    let mut values = column;
    for _ in 0..iterations {
        let old = values.clone();
        for index in 0..count.min(old.len()) {
            if neighbours[index].is_empty() {
                continue;
            }
            let mut total = 0.0;
            for other in &neighbours[index] {
                total += old[*other];
            }
            values[index] = total / neighbours[index].len() as f32;
        }
    }
    out.attributes.floats.insert(name.to_string(), values);
}

fn reorder(geo: &Geometry, order: &[usize]) -> Geometry {
    let mut out = Geometry::with_capacity(order.len(), geo.tri_count());
    let mut remap = vec![0u32; geo.point_count()];
    for (new, old) in order.iter().enumerate() {
        remap[*old] = new as u32;
        out.positions.push(geo.positions[*old]);
        out.normals.push(geo.normals[*old]);
        out.colors.push(geo.colors[*old]);
        out.pscale.push(geo.pscale[*old]);
    }
    for tri in geo.indices.chunks_exact(3) {
        out.add_tri(
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        );
    }
    for (name, column) in &geo.attributes.floats {
        out.attributes.floats.insert(
            name.clone(),
            order.iter().map(|index| column[*index]).collect(),
        );
    }
    for (name, column) in &geo.attributes.vectors {
        out.attributes.vectors.insert(
            name.clone(),
            order.iter().map(|index| column[*index]).collect(),
        );
    }
    for (name, members) in &geo.groups.points {
        out.groups.points.insert(
            name.clone(),
            members
                .iter()
                .map(|index| remap.get(*index as usize).copied().unwrap_or(0))
                .collect(),
        );
    }
    out.prim_attributes = geo.prim_attributes.clone();
    out.detail_attributes = geo.detail_attributes.clone();
    out.prim_groups = geo.prim_groups.clone();
    out
}

// ---- groups -------------------------------------------------------------------

fn group(mode: u8, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(source) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = source.clone();
    let name = p.string(0).trim();
    if name.is_empty() {
        return out;
    }
    let threshold = p.f(1);
    let class = p.ev(2);
    match mode {
        0 => {
            if class == 1 {
                let column = out
                    .prim_attributes
                    .floats
                    .get("area")
                    .or_else(|| out.prim_attributes.floats.values().next());
                if let Some(column) = column {
                    let members = column
                        .iter()
                        .enumerate()
                        .filter(|(_, value)| **value >= threshold)
                        .map(|(index, _)| index as u32)
                        .collect();
                    out.prim_groups.insert(name.to_string(), members);
                }
            } else {
                let mut members = Vec::new();
                for (attr_name, column) in &out.attributes.floats {
                    if attr_name == name {
                        continue;
                    }
                    for (index, value) in column.iter().enumerate() {
                        if *value >= threshold {
                            members.push(index as u32);
                        }
                    }
                }
                members.sort_unstable();
                members.dedup();
                if members.is_empty() {
                    members.extend(0..out.point_count() as u32);
                }
                out.groups.points.insert(name.to_string(), members);
            }
        }
        1 => {
            if let Some(members) = out.groups.points.get(name).cloned() {
                let set: HashSet<u32> = members.into_iter().collect();
                let inverted: Vec<u32> = (0..out.point_count() as u32)
                    .filter(|index| !set.contains(index))
                    .collect();
                out.groups.points.insert(name.to_string(), inverted);
            }
        }
        2 => {
            let count = out.prim_count() as u32;
            let members: Vec<u32> = (0..count)
                .filter(|index| *index < p.iv(1).max(1) as u32)
                .collect();
            out.prim_groups.insert(name.to_string(), members);
        }
        3 => {
            let members: Vec<u32> = (0..out.point_count() as u32).collect();
            out.groups.points.insert(name.to_string(), members);
        }
        _ => {}
    }
    out
}

// ---- UVs ----------------------------------------------------------------------

fn uv(mode: u8, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(source) = primary(inputs) else {
        return Geometry::new();
    };
    let mut out = source.clone();
    let scale = p.f(0);
    let offset = p.f(1);
    match mode {
        0 => out = geometry::uv_project(source, 0),
        1 => {
            if let Some(column) = out.attributes.vectors.get_mut("uv") {
                for value in column {
                    *value = Vec3::new(value.x * scale + offset, value.y * scale + offset, 0.0);
                }
            }
        }
        2 => {
            if let Some(column) = out.attributes.vectors.get("uv").cloned() {
                let mut out_column = column.clone();
                for _ in 0..p.iv(2).clamp(1, 20) {
                    for index in 1..out_column.len().saturating_sub(1) {
                        let a = out_column[index - 1];
                        let b = out_column[index + 1];
                        out_column[index] = out_column[index].lerp((a + b) * 0.5, 0.5);
                    }
                }
                out.attributes.vectors.insert("uv".to_string(), out_column);
            }
        }
        3 => {
            if let Some(column) = out.attributes.vectors.get("uv") {
                for (index, color) in out.colors.iter_mut().enumerate() {
                    if let Some(value) = column.get(index) {
                        *color = Vec3::new(value.x.fract().abs(), value.y.fract().abs(), 0.0);
                    }
                }
            }
        }
        4 => {
            if let Some(column) = out.attributes.vectors.get_mut("uv") {
                for value in column {
                    *value = Vec3::new(value.x.fract().abs(), value.y.fract().abs(), 0.0);
                }
            }
        }
        5 => {
            if let Some(target) = slot(inputs, 1) {
                if let Some(source_uv) = target.attributes.vectors.get("uv") {
                    let mut column = Vec::with_capacity(out.point_count());
                    for point in &out.positions {
                        let mut best = 0;
                        let mut distance = f32::MAX;
                        for (index, other) in target.positions.iter().enumerate() {
                            let d = point.distance_squared(*other);
                            if d < distance {
                                distance = d;
                                best = index;
                            }
                        }
                        column.push(*source_uv.get(best).unwrap_or(&Vec3::ZERO));
                    }
                    out.attributes.vectors.insert("uv".to_string(), column);
                }
            }
        }
        6 => {
            let mut column = Vec::with_capacity(out.point_count());
            for point in &out.positions {
                let u = point.z.atan2(point.x) / std::f32::consts::TAU + 0.5;
                let v = point.y;
                column.push(Vec3::new(u, v, 0.0));
            }
            out.attributes.vectors.insert("uv".to_string(), column);
        }
        7 => {
            // Edit existing UVs: scale, offset and a small rotation.
            if let Some(column) = out.attributes.vectors.get_mut("uv") {
                let angle = offset * std::f32::consts::PI;
                let (sin, cos) = angle.sin_cos();
                for value in column {
                    let u = value.x * scale + offset;
                    let v = value.y * scale + offset;
                    *value = Vec3::new(u * cos - v * sin, u * sin + v * cos, 0.0);
                }
            }
        }
        _ => {}
    }
    out
}

// ---- utilities ----------------------------------------------------------------

fn util(mode: u8, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    match mode {
        0 => {
            let parts: Vec<&Geometry> = inputs.iter().filter_map(|input| *input).collect();
            if parts.len() < 2 {
                return primary(inputs).cloned().unwrap_or_default();
            }
            let mut out = Geometry::new();
            for part in parts {
                out = sop_ops::join(&out, part);
            }
            out
        }
        1 => {
            let index = p.iv(2).max(0) as usize;
            slot(inputs, index).cloned().unwrap_or_default()
        }
        2 => primary(inputs)
            .map(|geo| sop_ops::bbox(geo, p.f(0).abs()))
            .unwrap_or_default(),
        3 => {
            let Some(source) = primary(inputs) else {
                return Geometry::new();
            };
            let mut out = Geometry::with_capacity(1, 0);
            let center = source
                .positions
                .iter()
                .copied()
                .fold(Vec3::ZERO, |sum, point| sum + point)
                / source.point_count().max(1) as f32;
            out.add_point(center, Vec3::Y, Vec3::ONE, 1.0);
            out
        }
        4 => {
            let Some(source) = primary(inputs) else {
                return Geometry::new();
            };
            if let Some(target) = slot(inputs, 1) {
                if !target.positions.is_empty() {
                    let mut out = Geometry::new();
                    for point in &target.positions {
                        let copy =
                            source.transformed(glam::Mat4::from_translation(*point), Vec3::ONE);
                        out = if out.is_empty() {
                            copy
                        } else {
                            sop_ops::join(&out, &copy)
                        };
                    }
                    return out;
                }
            }
            source.clone()
        }
        5 => {
            let Some(source) = primary(inputs) else {
                return Geometry::new();
            };
            let count = p.iv(1).clamp(1, 4096) as usize;
            let mut out = Geometry::with_capacity(count, 0);
            let bounds = source.bounds();
            for index in 0..count {
                let t = (index as f32 + 0.5) / count as f32;
                let x = bounds.min.x + (bounds.max.x - bounds.min.x) * t;
                let z = bounds.min.z
                    + (bounds.max.z - bounds.min.z) * ((index * 7919) % count) as f32
                        / count as f32;
                out.add_point(Vec3::new(x, bounds.max.y, z), Vec3::Y, Vec3::ONE, 1.0);
            }
            out
        }
        6 => {
            let Some(source) = primary(inputs) else {
                return Geometry::new();
            };
            let mut out = source.clone();
            let center = source
                .positions
                .iter()
                .copied()
                .fold(Vec3::ZERO, |sum, point| sum + point)
                / source.point_count().max(1) as f32;
            for point in &mut out.positions {
                *point -= center;
            }
            out
        }
        7 => {
            let Some(source) = primary(inputs) else {
                return Geometry::new();
            };
            let mut out = source.clone();
            for (index, tri) in out.indices.chunks_exact(3).enumerate() {
                let offset = Vec3::new(0.0, 0.0, index as f32 * p.f(0).abs());
                for vertex in tri {
                    out.positions[*vertex as usize] += offset;
                }
            }
            out
        }
        _ => primary(inputs).cloned().unwrap_or_default(),
    }
}

// ---- curves -------------------------------------------------------------------

fn curve(mode: u8, inputs: &[Option<&Geometry>], p: &Values) -> Geometry {
    let Some(source) = primary(inputs) else {
        return Geometry::new();
    };
    let divisions = p.iv(1).clamp(2, 256) as u32;
    match mode {
        0 => geometry::path_points(&source.positions, false, divisions, p.iv(2) == 1),
        1 => {
            if source.positions.len() < 3 {
                return source.clone();
            }
            let mut points = Vec::with_capacity(source.positions.len() * 2);
            for pair in source.positions.windows(2) {
                points.push(pair[0].lerp(pair[1], 0.25));
                points.push(pair[0].lerp(pair[1], 0.75));
            }
            geometry::path_points(&points, false, divisions, false)
        }
        2 => {
            let length = source.positions.len();
            let keep = (((length as f32) * p.f(0).abs().clamp(0.01, 0.99)) as usize).max(2);
            let mut out = source.clone();
            out.positions.truncate(keep);
            out.normals.truncate(keep);
            out.colors.truncate(keep);
            out.pscale.truncate(keep);
            for column in out.attributes.floats.values_mut() {
                column.truncate(keep);
            }
            for column in out.attributes.vectors.values_mut() {
                column.truncate(keep);
            }
            for members in out.groups.points.values_mut() {
                members.retain(|index| (*index as usize) < keep);
            }
            out.indices.clear();
            out
        }
        3 => {
            let mut out = source.clone();
            if let Some(last) = out.positions.last().copied() {
                let branch = Vec3::new(p.f(0), p.f(0) * 0.5, 0.0);
                out.positions.push(last + branch);
                out.normals.push(Vec3::Y);
                out.colors.push(Vec3::ONE);
                out.pscale.push(1.0);
            }
            out
        }
        4 => {
            let mut out = source.clone();
            let center = source
                .positions
                .iter()
                .copied()
                .fold(Vec3::ZERO, |sum, point| sum + point)
                / source.point_count().max(1) as f32;
            for point in &mut out.positions {
                *point -= center;
            }
            out
        }
        5 => {
            let mut out = source.clone();
            for point in &mut out.positions {
                point.y = 0.0;
            }
            out
        }
        _ => source.clone(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_flip_keeps_cube_faces_planar() {
        let mut mesh = Geometry::new();
        mesh.positions = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(1.0, 0.0, 1.0),
            Vec3::new(1.0, 1.0, 1.0),
            Vec3::new(0.0, 1.0, 1.0),
        ];
        mesh.indices = vec![
            0, 2, 1, 0, 3, 2, // bottom
            4, 5, 6, 4, 6, 7, // top
            0, 1, 5, 0, 5, 4, // front
            3, 7, 6, 3, 6, 2, // back
            0, 4, 7, 0, 7, 3, // left
            1, 2, 6, 1, 6, 5, // right
        ];
        let positions = mesh.positions.clone();
        flip_edges(&mut mesh);
        assert_eq!(mesh.positions, positions);
        assert_eq!(mesh.indices.len(), 36);
        for tri in mesh.indices.chunks_exact(3) {
            let a = positions[tri[0] as usize];
            let b = positions[tri[1] as usize];
            let c = positions[tri[2] as usize];
            let normal = (b - a).cross(c - a).normalize_or_zero();
            assert!(
                normal.x.abs() > 0.99 || normal.y.abs() > 0.99 || normal.z.abs() > 0.99,
                "edge flip crossed a cube corner: {normal:?}"
            );
        }
    }

    #[test]
    fn retaining_triangles_keeps_vertex_and_edge_classes_valid() {
        let mut mesh = geometry::box_mesh(Vec3::ONE, 1);
        mesh.vertex_attributes.floats.insert(
            "corner".to_string(),
            (0..mesh.indices.len()).map(|index| index as f32).collect(),
        );
        mesh.vertex_groups
            .corners
            .insert("corners".to_string(), vec![0, 4]);
        mesh.edge_groups
            .edges
            .insert("edges".to_string(), vec![[0, 1]]);
        mesh.prim_attributes
            .floats
            .insert("prim".to_string(), vec![0.5; mesh.tri_count()]);
        retain_triangles(&mut mesh, &[0, 1]);
        assert_eq!(mesh.indices.len(), 6);
        assert_eq!(mesh.vertex_attributes.floats["corner"].len(), 6);
        assert!(
            mesh.vertex_groups.corners["corners"]
                .iter()
                .all(|corner| (*corner as usize) < 6)
        );
        assert!(
            mesh.edge_groups.edges["edges"]
                .iter()
                .all(|edge| { mesh.unique_edges().binary_search(edge).is_ok() })
        );
        assert_eq!(mesh.prim_attributes.floats["prim"].len(), 2);
    }
}
