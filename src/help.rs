//! Operator and parameter documentation for every node kind.
//!
//! The text is the single source for the Parameters pane help card, the
//! hover help on parameter rows and the searchable help browser. Tests guard
//! that every kind in `NodeKind::all()` has operator help and help for each of
//! its parameters, so a new node cannot ship without documentation.

use crate::nodes::{self, NodeKind, Value};
use crate::sop_presets::{EXTRA, Family};

/// One searchable help entry: an operator summary or one parameter's help.
#[derive(Clone, Debug, PartialEq)]
pub struct HelpHit {
    pub kind: NodeKind,
    pub operator: String,
    pub param: Option<String>,
    pub text: String,
}

/// Operator summary help. Returns `None` only when a kind has no help.
pub fn operator_help(kind: NodeKind) -> Option<String> {
    if let NodeKind::Extra(id) = kind {
        let spec = EXTRA.get(id as usize)?;
        return Some(format!(
            "{} is a breadth {} operator: it {}.",
            spec.label,
            family_name(spec.family),
            extra_mode_help(spec.family, spec.mode)
        ));
    }
    let label = nodes::def(kind).label;
    OP_HELP
        .iter()
        .find(|(name, _)| *name == label)
        .map(|(_, text)| (*text).to_string())
}

/// Help for parameter `index` of `kind`. Returns `None` when the index is out
/// of range.
pub fn param_help(kind: NodeKind, index: usize) -> Option<String> {
    let def = nodes::def(kind);
    let param = def.params.get(index)?;
    let operator = def.label;
    let label = param.label;
    if let Some((_, _, text)) = PARAM_OVERRIDES
        .iter()
        .find(|(op, name, _)| *op == operator && *name == label)
    {
        return Some((*text).to_string());
    }
    let base = PARAM_HELP
        .iter()
        .find(|(name, _)| *name == label)
        .map(|(_, text)| *text)
        .unwrap_or("This parameter controls a setting of the operator.");
    let mut detail = match &param.default {
        Value::Enum(_) if !param.options.is_empty() => {
            let selected = match &param.default {
                Value::Enum(value) => param.options.get(*value).copied().unwrap_or(""),
                _ => "",
            };
            format!("Options: {}; default {selected}.", param.options.join(", "))
        }
        Value::Float(_) => format!(
            "Range {} to {}; default {}.",
            number(param.min),
            number(param.max),
            default_text(&param.default)
        ),
        Value::Int(_) => format!(
            "Range {} to {}; default {}.",
            number(param.min),
            number(param.max),
            default_text(&param.default)
        ),
        Value::Bool(_) => format!("Default {}.", default_text(&param.default)),
        Value::Text(_) => format!("Default {}.", default_text(&param.default)),
        _ => format!("Default {}.", default_text(&param.default)),
    };
    if base.ends_with('.') {
        detail = format!(" {detail}");
    } else {
        detail = format!(". {detail}");
    }
    Some(format!("{base}{detail}"))
}

/// Version of the node type. Most nodes are version 1. A node whose
/// parameters changed meaning gets a higher version so old scenes can be
/// migrated when they load.
pub fn operator_version(kind: NodeKind) -> u32 {
    match nodes::def(kind).label {
        "Attribute Cast"
        | "Attribute Fade"
        | "Attribute Composite"
        | "Attribute Transfer"
        | "Attribute Transfer by UV"
        | "Group Expression"
        | "Attribute Expression"
        | "For-Each"
        | "For Each"
        | "Object Merge"
        | "Switch"
        | "Time Shift"
        | "Blend"
        | "Cache"
        | "Remesh" => 2,
        _ => 1,
    }
}

/// Case-insensitive search over operator help and every parameter's help.
/// Matches operator label, parameter label or help text. An empty query
/// returns one hit per operator. Deterministic order: `NodeKind::all()` order,
/// then parameters in index order.
pub fn search(query: &str, limit: usize) -> Vec<HelpHit> {
    let needle = query.trim().to_lowercase();
    let mut hits = Vec::new();
    for &kind in NodeKind::all() {
        if hits.len() >= limit {
            break;
        }
        let label = nodes::def(kind).label.to_string();
        let help = operator_help(kind);
        let op_text = help.clone().unwrap_or_default();
        if needle.is_empty() {
            if let Some(text) = help {
                hits.push(HelpHit {
                    kind,
                    operator: label,
                    param: None,
                    text,
                });
            }
            continue;
        }
        let op_matches =
            label.to_lowercase().contains(&needle) || op_text.to_lowercase().contains(&needle);
        if op_matches {
            hits.push(HelpHit {
                kind,
                operator: label.clone(),
                param: None,
                text: op_text,
            });
            if hits.len() >= limit {
                break;
            }
        }
        for index in 0..nodes::def(kind).params.len() {
            if hits.len() >= limit {
                break;
            }
            let Some(text) = param_help(kind, index) else {
                continue;
            };
            let pname = nodes::def(kind).params[index].label.to_string();
            if pname.to_lowercase().contains(&needle) || text.to_lowercase().contains(&needle) {
                hits.push(HelpHit {
                    kind,
                    operator: label.clone(),
                    param: Some(pname),
                    text,
                });
            }
        }
    }
    hits.truncate(limit);
    hits
}

/// Lists every kind in `NodeKind::all()` that lacks operator help or help for
/// one of its parameters. Empty when every node is documented.
pub fn missing_help() -> Vec<String> {
    missing_for(NodeKind::all())
}

/// The guard behind `missing_help`, split out so a test can feed a single
/// kind or a short list without iterating every node.
fn missing_for(kinds: &[NodeKind]) -> Vec<String> {
    let mut missing = Vec::new();
    for &kind in kinds {
        let label = nodes::def(kind).label;
        match operator_help(kind) {
            Some(text) if useful(&label, &text) => {}
            Some(text) => missing.push(format!("{label}: operator help is too short: {text:?}")),
            None => missing.push(format!("{label}: missing operator help")),
        }
        for (index, param) in nodes::def(kind).params.iter().enumerate() {
            match param_help(kind, index) {
                Some(text) if useful(param.label, &text) => {}
                Some(text) => missing.push(format!(
                    "{label}: help for parameter {index} ({}) is too short: {text:?}",
                    param.label
                )),
                None => missing.push(format!(
                    "{label}: missing help for parameter {index} ({})",
                    param.label
                )),
            }
        }
    }
    missing
}

/// True when help text says more than repeating its own label.
fn useful(label: &str, text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.len() >= 12 && trimmed != label.trim()
}

fn number(value: f32) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-" {
        "0".to_string()
    } else {
        text.to_string()
    }
}

fn default_text(value: &Value) -> String {
    match value {
        Value::Float(v) => number(*v),
        Value::Int(v) => v.to_string(),
        Value::Bool(v) => if *v { "on" } else { "off" }.to_string(),
        Value::Vec3(v) | Value::Color(v) => {
            format!("{}, {}, {}", number(v.x), number(v.y), number(v.z))
        }
        Value::Enum(v) => v.to_string(),
        Value::Text(v) => {
            if v.is_empty() {
                "empty".to_string()
            } else {
                format!("'{v}'")
            }
        }
        _ => "the operator default".to_string(),
    }
}

fn family_name(family: Family) -> &'static str {
    match family {
        Family::Gen => "geometry generator",
        Family::Deform => "deformer",
        Family::Poly => "polygon",
        Family::Attr => "attribute",
        Family::Group => "group",
        Family::Uv => "UV",
        Family::Util => "utility",
        Family::Curve => "curve",
    }
}

fn extra_mode_help(family: Family, mode: u8) -> &'static str {
    match (family, mode) {
        (Family::Gen, 0) => "generates primitive geometry from radius, divisions and height",
        (Family::Gen, 1) => "generates a grid or field of points",
        (Family::Gen, 2) => "generates line or curve geometry",
        (Family::Gen, 3) => "generates tube or capsule geometry",
        (Family::Gen, 4) => "generates box or solid shape geometry",
        (Family::Gen, 7) => "generates disc or circle geometry",
        (Family::Gen, 8) => "samples points from an input or point cloud",
        (Family::Gen, 9) => "generates a noise-displaced grid",
        (Family::Gen, _) => "generates procedural geometry",
        (Family::Deform, 0) => "translates points with a radius falloff",
        (Family::Deform, 1) => "rotates or transforms the input around an axis",
        (Family::Deform, 2) => "scales the input geometry",
        (Family::Deform, 3) => "displaces points along their normals",
        (Family::Deform, 4) => "relaxes or smooths points over neighbour rings",
        (Family::Deform, 5) => "twists the input around an axis",
        (Family::Deform, 6) => "tapers the input along an axis",
        (Family::Deform, 7) => "adds wave displacement to points",
        (Family::Deform, 8) => "jitters points deterministically",
        (Family::Deform, 9) => "recomputes normals",
        (Family::Deform, _) => "deforms the input geometry",
        (Family::Poly, 0) => "cleans, welds or merges the input topology",
        (Family::Poly, 1) => "refines or subdivides the mesh",
        (Family::Poly, 2) => "extrudes, splits or duplicates faces",
        (Family::Poly, 3) => "splits or cuts the mesh",
        (Family::Poly, 4) => "measures or sections the mesh",
        (Family::Poly, 6) => "prunes or dissolves polygons",
        (Family::Poly, 7) => "turns edges into wireframe geometry",
        (Family::Poly, 8) => "analyses intersections",
        (Family::Poly, 9) => "clips the mesh with a box",
        (Family::Poly, 10) => "displaces points along normals",
        (Family::Poly, 12) => "flips triangle edges",
        (Family::Poly, _) => "edits polygon topology",
        (Family::Attr, 0) => "writes a named numeric attribute on a class",
        (Family::Attr, 1) => "writes a vector attribute",
        (Family::Attr, 2) => "removes an attribute",
        (Family::Attr, 3) => "renames or copies an attribute",
        (Family::Attr, 4) => "clamps a float attribute to 0..1",
        (Family::Attr, 5) => "blurs a float attribute over neighbours",
        (Family::Attr, 6) => "measures area, perimeter and totals",
        (Family::Attr, 7) => "writes a detail attribute",
        (Family::Attr, 8) => "offsets the point colour",
        (Family::Attr, 9) => "reports the attribute average",
        (Family::Attr, 10) => "writes running element numbers",
        (Family::Attr, 11) => "writes values along a gradient",
        (Family::Attr, 13) => "swizzles vector components",
        (Family::Attr, 14) => "sorts elements radially",
        (Family::Attr, 15) => "normalises a vector attribute",
        (Family::Attr, 16) => "paints an attribute from a map",
        (Family::Attr, 17) => "paints attribute values",
        (Family::Attr, _) => "edits attributes",
        (Family::Group, 0) => "writes a group from attribute values or classes",
        (Family::Group, 1) => "inverts an existing group",
        (Family::Group, 2) => "creates a group from an index range",
        (Family::Group, 3) => "creates a group containing every element",
        (Family::Group, _) => "edits groups",
        (Family::Uv, 0) => "projects UV coordinates",
        (Family::Uv, 1) => "offsets or scales UV coordinates",
        (Family::Uv, 2) => "smooths UV coordinates",
        (Family::Uv, 3) => "writes UVs into point colour",
        (Family::Uv, 4) => "wraps UV coordinates into 0..1",
        (Family::Uv, 5) => "transfers UVs from a second input",
        (Family::Uv, _) => "edits UV coordinates",
        (Family::Util, 0) => "joins the inputs into one stream",
        (Family::Util, 1) => "selects one input by index",
        (Family::Util, 2) => "wraps the input in a bounding box",
        (Family::Util, 3) => "collapses the input to its centre point",
        (Family::Util, 4) => "packs or copies the input onto points",
        (Family::Util, 5) => "scatters points on the input",
        (Family::Util, 6) => "recentres the input on the origin",
        (Family::Util, 7) => "offsets primitives along Z",
        (Family::Util, _) => "runs a utility operation on the input",
        (Family::Curve, 0) => "builds or resamples a curve through the points",
        (Family::Curve, 1) => "adds midpoints to smooth the curve",
        (Family::Curve, 2) => "trims the curve to a fraction of its length",
        (Family::Curve, 3) => "extends the curve with a new branch point",
        (Family::Curve, 4) => "recentres the curve",
        (Family::Curve, 5) => "flattens the curve to the XZ plane",
        (Family::Curve, _) => "edits curves",
    }
}

const OP_HELP: &[(&str, &str)] = &[
    (
        "Spline Primitives",
        "Makes spline-network versions of the polygon primitives: closed spline loops (Square, Circle, Triangle, Pentagon, Star), a Grid of four 4 sided patches, or an open Line, ready to edit and patch.",
    ),
    (
        "Spline Network",
        "Holds lone control points and the pen curves drawn through them. Use the Pen tool in the Scene View to draw curves and the Curve tool to drag points, then feed the network into Spline Patches.",
    ),
    (
        "Spline Patches",
        "Fills every closed loop of 3, 4 or 5 curves with a smooth patch that follows the curves live while the network is edited. Freeze turns the patches into logical polygon surfaces and bakes the splines to edges.",
    ),
    (
        "Curve Edit",
        "One curve toolset: draw, edit, append, extend, close, join, reverse, resample, smooth, refine, carve, trim, project and convert to polygons. Closed curves stay closed where the operation makes sense, and point groups and attributes follow the curve.",
    ),
    (
        "Subdivision",
        "Subdivides polygon meshes with Catmull-Clark quads or Loop triangles, with edge and vertex creases, limit surface output, cage display and interactive refinement. Logical polygons, point and prim attributes are kept.",
    ),
    (
        "File",
        "Loads geometry from a file path on disk, or returns an empty stream when no path is set. OBJ, STL, GLB, glTF, FBX, .bgeo and .bgeo.sc inputs are read through the shared importer.",
    ),
    (
        "Box",
        "Creates a box mesh centred on the origin with the given size and per-axis divisions.",
    ),
    (
        "Sphere",
        "Creates a UV sphere with the given radius and latitude and longitude subdivisions.",
    ),
    (
        "Grid",
        "Creates a flat quad grid in the XZ plane with the given width, depth and row count.",
    ),
    (
        "Torus",
        "Creates a torus with the given ring radius, tube radius, ring segments and side count.",
    ),
    (
        "Tube",
        "Creates an open or capped tube along the Y axis from radius, height and radial segments.",
    ),
    (
        "Cone",
        "Creates a cone along the Y axis with the given base radius, height, segments and optional cap.",
    ),
    (
        "Circle",
        "Creates a flat circle outline in the XZ plane from radius and segment count.",
    ),
    (
        "Line",
        "Creates a straight row of equally spaced points along the X axis.",
    ),
    (
        "Path",
        "Builds a polyline or smoothed curve through the semicolon-separated control points you type.",
    ),
    (
        "Font",
        "Converts a text string into extruded letter geometry using the built-in vector font.",
    ),
    (
        "Platonic Solid",
        "Creates one of the five regular polyhedra: tetrahedron, cube, octahedron, dodecahedron or icosahedron.",
    ),
    (
        "Camera",
        "Places a scene camera with lens, sensor and focus settings for the viewport and renderer.",
    ),
    (
        "Light",
        "Places a scene light (point, spot, distant, area, ambient or environment) with colour, intensity, shadows and optional VEX or environment map.",
    ),
    (
        "Transform",
        "Moves, rotates and scales the input geometry around a pivot.",
    ),
    (
        "Mountain",
        "Displaces points along their normals with layered fractal noise to make terrain.",
    ),
    (
        "Noise",
        "Offsets points with animated vector noise for wobble and roughening.",
    ),
    (
        "Twist",
        "Twists the input around an axis by an angle that grows along the axis.",
    ),
    (
        "Bend",
        "Bends geometry around an axis by a total angle with an adjustable radius and origin.",
    ),
    (
        "Taper",
        "Scales two axes linearly along a third axis to taper or flare the shape.",
    ),
    (
        "Color",
        "Writes the point colour Cd from a constant colour or a two-colour gradient along an axis.",
    ),
    (
        "Normal",
        "Recalculates vertex normals from the faces, or reverses their direction.",
    ),
    (
        "Subdivide",
        "Subdivides every triangle into smaller triangles at the given iteration count.",
    ),
    (
        "Triangulate",
        "Turns each logical polygon into independent triangle primitives.",
    ),
    (
        "Smooth",
        "Laplacian-smooths point positions over neighbour rings to relax the surface.",
    ),
    (
        "Mirror",
        "Reflects the input across a plane on the chosen axis and optionally merges it with the original.",
    ),
    (
        "Attribute",
        "Writes a constant or seeded random pscale and simple per-point values on the input.",
    ),
    (
        "Attribute Adjust",
        "Sets, adds to, subtracts from or multiplies an attribute on a group, with separate float and vector operands.",
    ),
    (
        "Group Create",
        "Creates a point, primitive, vertex or edge group from group-name references, wildcards, index ranges or an explicit member list.",
    ),
    (
        "Resample",
        "Resamples curves and polylines to an even point count or spacing while keeping the shape.",
    ),
    (
        "Carve",
        "Trims a curve or polyline to the first-to-last fraction of its length.",
    ),
    (
        "Reverse",
        "Reverses the point order and winding of the input geometry.",
    ),
    (
        "Delete",
        "Removes the points, primitives or edges selected by a group pattern.",
    ),
    (
        "Fuse",
        "Welds points that lie within the given distance into one point.",
    ),
    (
        "Peak",
        "Moves points outward along their normals by a distance to inflate the surface.",
    ),
    (
        "Copy and Transform",
        "Makes repeated copies of the input, each offset by translation, rotation and scale steps.",
    ),
    (
        "UV Project",
        "Writes a planar, cylindrical, spherical, camera or box UV projection into the uv attribute.",
    ),
    (
        "Attribute Delete",
        "Deletes attributes selected by point, vertex, primitive and detail pattern fields, with an optional second input as a reference.",
    ),
    (
        "Attribute Rename",
        "Renames attributes using exact names or wildcards, with class filters and optional overwrite.",
    ),
    (
        "Attribute Noise",
        "Adds seeded noise to a float attribute to vary it across the geometry.",
    ),
    (
        "Attribute Wrangle",
        "Runs a VEX snippet over points, vertices, primitives or detail and writes attribute and position edits back.",
    ),
    (
        "CVEX",
        "Compiles one VEX snippet once and runs it over input points, or a second surface input, with @P, @N, @Cd, @A, @v and @up.",
    ),
    (
        "Fur CVEX",
        "Runs one VEX snippet over hair or curve ribbons per point or per curve with curve attributes, furscale and length preservation.",
    ),
    (
        "Python",
        "Runs a Python script over the input geometry once, per point, per primitive or per detail.",
    ),
    (
        "Attribute Copy",
        "Copies attributes from a second input geometry onto the first by nearest point, distance or point index.",
    ),
    (
        "Measure",
        "Measures the input mesh and writes area, perimeter and bounds attributes.",
    ),
    (
        "Sort",
        "Reorders points, vertices or primitives by an attribute value, optionally descending.",
    ),
    (
        "Group Combine",
        "Combines two group names with union, intersection or subtraction and writes the result to a new group.",
    ),
    (
        "Attribute Transfer",
        "Transfers attributes from a second input to the first by nearest point, nearest surface, distance falloff, UV coordinates or surface parameters, interpolating inside the source polygons for the UV and parameter modes.",
    ),
    (
        "Attribute Frame Offset",
        "Reads an upstream frame by an offset from the current frame, clamps it to the Start to End range, and copies the chosen attribute (or every attribute of the class) from that frame onto the current geometry, with detail readbacks of the source frame.",
    ),
    (
        "Clip",
        "Cuts the geometry with a plane on an axis and keeps either side.",
    ),
    (
        "Group Expand",
        "Grows a group by a number of neighbour rings, optionally by flood-fill connectivity.",
    ),
    (
        "Group Shrink",
        "Shrinks a group by removing border elements for a number of steps.",
    ),
    (
        "Divide",
        "Splits every triangle into a regular grid of smaller quads or triangles.",
    ),
    (
        "PolyReduce",
        "Reduces the triangle count by collapsing edges down to a target percentage.",
    ),
    (
        "PolyCap",
        "Closes open polygon boundaries with a single n-gon or a fan of triangles.",
    ),
    (
        "PolyExtrude",
        "Extrudes selected faces with inset, divisions, twist, front translate, rotate and scale, preserving logical polygons.",
    ),
    (
        "Capsule",
        "Creates a capsule with the given radius and height.",
    ),
    (
        "Add",
        "Adds points at the typed positions and connects them as a polyline.",
    ),
    (
        "Particle Sim",
        "Runs a time-driven particle simulation with emitter, forces and lifetime; it follows the timeline by default.",
    ),
    (
        "Vellum",
        "Solves a position-based cloth simulation over the input mesh: stitches two point groups together, tears links past a strain threshold (writing the broken attribute and the tear group), keeps plastic rest-length stretch with a stiffness falloff, and resolves self-collision with a spatial hash broad phase.",
    ),
    (
        "RBD",
        "Solves a rigid-body simulation with gravity, floor collisions and body-to-body contacts.",
    ),
    (
        "FLIP",
        "Solves a FLIP and PIC hybrid particle fluid: particles carry the resolution, a sparse grid projects pressure, and velocity, speed and whitewater attributes are written with optional disk cache playback.",
    ),
    (
        "FLIP Source",
        "Emits a jittered lattice of fluid particles with a velocity attribute, as an optional emitter for FLIP.",
    ),
    (
        "FLIP Surface",
        "Meshes FLIP particles into a narrow-band density isosurface and adds whitewater blobs for foam, spray and bubbles.",
    ),
    (
        "Pyro",
        "Solves sparse smoke and fire with density, temperature and fuel fields, buoyancy, cooling, dissipation, turbulence and a pressure projection.",
    ),
    (
        "Volume Visualize",
        "Selects a field from volume input and writes the render settings the viewport and still renderer use for volume, box or slice display.",
    ),
    (
        "Ocean Spectrum",
        "Evaluates a directional wind-sea wave spectrum: Pierson-Moskowitz frequencies, deep-water dispersion and a spread around the wind direction, with calm, swell and storm presets; the output is one point per wave component.",
    ),
    (
        "Ocean Surface",
        "Fills a FLIP tank from an Ocean Spectrum, drives the water with the spectrum's wave pressure and wind, and meshes the simulated surface with foam where the surface folds.",
    ),
    (
        "VDB from Polygons",
        "Builds a sparse OpenVDB float grid from an input mesh or point cloud: a signed-distance level set or a fog density volume stored as 8x8x8 leaves and constant tiles.",
    ),
    (
        "VDB Combine",
        "Combines two VDB grids with union, intersection, difference, sum or max; level sets use signed-distance CSG and fog volumes use density arithmetic.",
    ),
    (
        "VDB Smooth",
        "Smooths a VDB grid by averaging neighbouring voxels for several iterations, keeping the level set sign and the grid class.",
    ),
    (
        "VDB Resample",
        "Resamples a VDB grid onto a new voxel size by trilinear world-space sampling, keeping the class and the world bounds.",
    ),
    (
        "VDB Activate",
        "Activates voxels of a VDB grid: the interior of a level set found by a flood fill, or every voxel inside a world-space box.",
    ),
    (
        "Convert VDB",
        "Converts between VDB grids and polygons: a level set to a polygon mesh at an iso value (or a fog volume to its iso surface), or a polygon mesh or point cloud to a VDB grid.",
    ),
    (
        "Metaballs",
        "Blends spheres, ellipsoids, capsules, planes and boxes from the input geometry into one implicit field and polygonises it with marching cubes into a welded quad iso-surface mesh; a negative weight attribute subtracts field to cut holes.",
    ),
    (
        "Clean",
        "Removes degenerate and duplicate primitives to the given tolerance.",
    ),
    (
        "Attribute Blur",
        "Smooths a point attribute by averaging over topological neighbours for several iterations.",
    ),
    (
        "Group Rename",
        "Renames a group on all classes, optionally keeping the original.",
    ),
    ("Group Delete", "Deletes a named group from every class."),
    (
        "Group Copy",
        "Copies an existing group to a new name on every class.",
    ),
    (
        "Enumerate",
        "Writes a running point or primitive number into an attribute.",
    ),
    (
        "Boolean",
        "Combines two closed meshes with union, subtraction or intersection.",
    ),
    (
        "Merge",
        "Merges several input geometry streams into one, combining points, primitives, attributes and groups.",
    ),
    (
        "Copy to Points",
        "Copies the first input onto every point of the second input, aligning to normals and scaling by pscale.",
    ),
    (
        "Scatter",
        "Scatters a count of random points over the input surface with a seed.",
    ),
    (
        "Switch",
        "Passes through the input selected by the Inputs count and Index parameters, and reports an error when that input is not connected.",
    ),
    (
        "Null",
        "A named pass-through node that keeps the geometry stream readable in the network.",
    ),
    (
        "Render ROP",
        "Holds render settings (output, frame range, format, AOVs, camera effects) and passes geometry through for the render queue.",
    ),
    (
        "Blast",
        "Deletes everything inside a box volume, or everything outside it when Invert is on.",
    ),
    (
        "Sweep",
        "Sweeps a round tube along a curve or polyline with the given radius and sides.",
    ),
    (
        "Extrude",
        "Extrudes faces along their normals by a straight distance.",
    ),
    (
        "Remesh",
        "Rebuilds or simplifies a surface: Voxel makes a closed quad shell from a voxel grid (optionally refined near curvature), Decimate collapses edges with quadric error to a target count, and Isotropic remeshes to a target edge length while keeping UVs, point attributes, boundaries and hard edges.",
    ),
    (
        "PolyBevel",
        "Chamfers selected polygon edges with a width, segments, profile and angle limit.",
    ),
    (
        "Dissolve",
        "Collapses short selected edges to simplify the mesh.",
    ),
    (
        "UV Unwrap",
        "Computes UV coordinates with LSCM, angle-based or geodesic sphere unwrap and packs the islands.",
    ),
    (
        "For-Each",
        "Runs its child network once per point, primitive, connected piece, iteration or feedback step, and merges or collects the results.",
    ),
    (
        "Subnet",
        "A container node that owns a child SOP network and passes its input in and its displayed result out.",
    ),
    (
        "Curve",
        "Builds a NURBS or Bezier curve from control points with order, closed state and divisions.",
    ),
    (
        "Revolve",
        "Revolves a curve or profile around an axis to build a surface of revolution.",
    ),
    ("Loft", "Lofts a surface through several input curves."),
    ("Skin", "Skins a surface across a set of input curves."),
    (
        "NURBS Curve",
        "Builds a rational NURBS curve from control points (Points text or connected points) with order, closed state, weights and a tessellation tolerance.",
    ),
    (
        "NURBS Surface",
        "Builds a rational NURBS surface from a Rows by Columns control net with orders, closed directions, weights and a tessellation tolerance.",
    ),
    (
        "Bezier Curve",
        "Builds a piecewise Bezier curve of degree 1 to 3 from control points, closed state, weights and a tessellation tolerance.",
    ),
    (
        "Bezier Patch",
        "Builds a piecewise Bezier surface patch of degree 1 to 3 from a Rows by Columns control net with closed directions and a tessellation tolerance.",
    ),
    (
        "Curve/Surface Query",
        "Answers geometric queries on polygon, NURBS and Bezier curves and surfaces: closest point, curve/curve and curve/surface intersections, real arc length, carving by length, stable curve frames, curvature and parameter or UV evaluation. Mode picks the query; input 1 is the curve or surface target and input 2 is the optional query points, second curve or second surface.",
    ),
    (
        "Convert Surface",
        "Converts NURBS and Bezier curves and surfaces to NURBS, Bezier or tessellated polygons at the given tolerance.",
    ),
    (
        "Surface of Revolution",
        "Revolves a profile curve or default silhouette around the X, Y or Z axis with exact rational quadratic arcs and a tessellation tolerance.",
    ),
    (
        "Skin Loft",
        "Skins or lofts a NURBS surface through the connected input curves with a degree, optional closed section and a tessellation tolerance.",
    ),
    (
        "Join",
        "Joins curves or polylines into longer connected curves.",
    ),
    (
        "Ends",
        "Extracts the end points or open boundaries of curves and polylines.",
    ),
    (
        "Bbox",
        "Wraps the input in a bounding box of the given padding.",
    ),
    (
        "Bound",
        "Computes the bounding box as a new mesh or attribute report.",
    ),
    (
        "Align",
        "Aligns or moves the input geometry against a target bounding box.",
    ),
    (
        "Facet",
        "Flattens facet shading by splitting vertices, or merges them for smooth shading.",
    ),
    (
        "Edge Cusp",
        "Cusps edges selected by a group or angle limit so normals split there.",
    ),
    (
        "Refine",
        "Inserts midpoints on edges to refine the topology.",
    ),
    (
        "Debride",
        "Removes tiny disconnected pieces below an edge length threshold.",
    ),
    (
        "PolyFill",
        "Fills the interior of a closed boundary with a logical n-gon or a triangle fan.",
    ),
    (
        "PolyDraw",
        "Draws polygon outlines on the construction plane, interactively or from typed points.",
    ),
    (
        "PolyWire",
        "Turns every edge into a tube of the given radius.",
    ),
    (
        "Hole",
        "Cuts holes in faces selected by a group and a centre and radius.",
    ),
    (
        "Wave",
        "Applies a travelling sine wave deformation to points.",
    ),
    (
        "Magnet",
        "Pulls points toward a magnet sphere with a falloff radius.",
    ),
    (
        "Edge Collapse",
        "Collapses selected edges by a percentage to simplify the mesh.",
    ),
    (
        "UV Transform",
        "Transforms UV coordinates with translate, rotate and scale.",
    ),
    (
        "UV Flatten",
        "Projects UV islands flat around their boundaries to remove distortion.",
    ),
    (
        "Attribute Create",
        "Writes a constant float, vector, integer, string, dictionary, array or string-array attribute on a class and group, with optional metadata description.",
    ),
    (
        "Attribute Visualise",
        "Colours the geometry by an attribute and shows a legend with palette and range.",
    ),
    (
        "Attribute Randomize",
        "Writes seeded random values into an attribute over a range.",
    ),
    (
        "Connectivity",
        "Finds connected pieces and writes a piece id attribute per point or primitive.",
    ),
    (
        "Group",
        "Creates a group from an attribute threshold, an index range or a named selection.",
    ),
    (
        "Group Transfer",
        "Transfers group membership between two geometries by nearest point or surface.",
    ),
    (
        "PolyFrame",
        "Computes tangent, bitangent and normal frames from normals or an edge and writes them as attributes.",
    ),
    (
        "Attribute Interpolate",
        "Interpolates attribute values from the second input onto the first input points.",
    ),
    (
        "Sprite",
        "Creates camera-facing sprite geometry from a point set.",
    ),
    (
        "Point Generate",
        "Generates a number of seeded random points inside a box or on the input surface.",
    ),
    (
        "Spiral",
        "Creates a spiral curve with the given radius, height and turns.",
    ),
    (
        "Super Quad",
        "Creates a superquadric shape from exponent and size parameters.",
    ),
    (
        "Starburst",
        "Creates a radial starburst of lines from the centre.",
    ),
    (
        "Draw Curve",
        "Creates a smooth curve from typed control points.",
    ),
    (
        "L-System",
        "Grows a curve or branch structure from an L-system rewriting rule.",
    ),
    (
        "PolyPath",
        "Walks points or edges to build a polygon path with divisions, closed and reverse options.",
    ),
    (
        "PolyKnit",
        "Bridges curves or polylines into quads with optional close, alternate flip and divisions.",
    ),
    (
        "PolySpline",
        "Fits a smooth spline curve through the input points.",
    ),
    (
        "Tri Bezier",
        "Builds a Bezier triangle patch from three corner points and a subdivision level.",
    ),
    (
        "Circle from Edges",
        "Builds a circle that passes through the points of the selected edges.",
    ),
    (
        "Circle Spline",
        "Creates a smooth closed spline circle from radius and divisions.",
    ),
    (
        "Copy to Curves",
        "Copies the first input along the curves of the second input.",
    ),
    (
        "Instance",
        "Places instances of the first input on the points of the second input.",
    ),
    (
        "Stitch",
        "Stitches curves together into a continuous surface or closed curve.",
    ),
    (
        "PolySplit",
        "Splits polygons by point cuts or edge cuts into separate pieces.",
    ),
    (
        "PolyCut",
        "Cuts polygons with a viewport plane gizmo or typed plane and keeps the selected side.",
    ),
    (
        "PolyDoctor",
        "Checks and reports mesh problems and can fix winding, degenerate faces and holes.",
    ),
    (
        "Triangulate 2D",
        "Triangulates flat 2D polygons into triangles.",
    ),
    (
        "TriDivide",
        "Divides triangles into a regular grid of smaller triangles.",
    ),
    (
        "PolySoup",
        "Rebuilds polygon topology from an unordered triangle soup.",
    ),
    ("Poly Bridge", "Bridges two boundary loops with quads."),
    (
        "Poly Expand 2D",
        "Offsets a 2D region inward or outward with an optional plane, walls and output group.",
    ),
    ("PolyHinge", "Hinges selected polygons around an edge axis."),
    (
        "PolyPatch",
        "Fills a boundary loop with a grid patch of quads.",
    ),
    ("PolyLoft", "Lofts polygon strips between curves as quads."),
    (
        "Unsubdivide",
        "Reverses subdivision to coarsen a mesh by removing alternating edge loops.",
    ),
    (
        "Edge Divide",
        "Adds points along selected edges at the given number of cuts.",
    ),
    (
        "Point Weld",
        "Welds nearby points within a distance tolerance.",
    ),
    (
        "Chain",
        "Chains connected segments or curves into ordered chains.",
    ),
    (
        "Connect Adjacent Pieces",
        "Connects fractured pieces within a distance with line segments.",
    ),
    (
        "Edge Fracture",
        "Fractures the mesh along selected edges into separate pieces.",
    ),
    (
        "Separate Pieces",
        "Splits disconnected pieces of the mesh into independent geometry.",
    ),
    (
        "Linear Reduce",
        "Simplifies collinear points within a tolerance.",
    ),
    (
        "Extract Contours",
        "Extracts iso-contour curves from a scalar attribute.",
    ),
    (
        "Extract Centroid",
        "Replaces each primitive with a point at its centroid.",
    ),
    (
        "Enumerate Pairs",
        "Enumerates adjacent point or primitive pairs into an attribute.",
    ),
    (
        "Attribute Promote",
        "Promotes an attribute between point, primitive, detail and vertex classes or renames its class.",
    ),
    (
        "Attribute Sort",
        "Reorders points by an attribute value ascending or descending.",
    ),
    (
        "Attribute Fade",
        "Blends a float, int or vector attribute toward a constant or a second attribute with a distance falloff along an axis or from a point, shaped by an editable ramp, on any class.",
    ),
    (
        "Attribute Mirror",
        "Mirrors an attribute vector across an axis.",
    ),
    (
        "Attribute Cast",
        "Converts an attribute between float, int, vector, string, dictionary, array and string-array types on a chosen class, with a target name. Lossy or invalid conversions such as arrays to scalars, vectors to floats or text to numbers write a readable warning instead of silently using zero.",
    ),
    (
        "Attribute Composite",
        "Combines an attribute of the first input with an attribute of the second input by add, subtract, multiply, max, min, average, replace or missing-only on point, primitive, detail or vertex class, with a default for missing attributes; Compose XYZ builds a vector from three scalars.",
    ),
    (
        "Attribute Swap",
        "Swaps, moves or copies attribute names and values, optionally with wildcard capture.",
    ),
    (
        "Attribute Combine",
        "Combines several numeric or string attributes into one with add, subtract, multiply, divide, average, min, max or join operations.",
    ),
    (
        "Attribute Expression",
        "Evaluates a VEX expression for every element of a class and group (or once for detail) and writes attribute edits back, with an editable ramp sampled by chramp(t).",
    ),
    (
        "Attribute Fill",
        "Fills a float attribute with a constant value on a group.",
    ),
    (
        "Attribute Remap",
        "Renames attributes by regular expression and remaps a numeric range to a new range.",
    ),
    (
        "Attribute Reorient",
        "Rotates an attribute vector by Euler angles.",
    ),
    (
        "Attribute Adjust Color",
        "Applies gain and offset to the point colour.",
    ),
    (
        "Distance along Geometry",
        "Writes the distance along connected edges from a start point into an attribute.",
    ),
    (
        "Distance from Geometry",
        "Writes the distance from each point to the nearest point of the second input.",
    ),
    (
        "Proximity",
        "Writes the index of the nearest point on the second input.",
    ),
    (
        "Transform By Attribute",
        "Translates each point by a vector attribute, scaled by a factor.",
    ),
    (
        "Rest Position",
        "Stores the current point positions in a rest attribute.",
    ),
    (
        "Blast by Attribute",
        "Deletes points whose attribute value is above a threshold.",
    ),
    (
        "Attribute Transfer by UV",
        "Transfers a point attribute from a second input by matching UV coordinates and barycentric-blending inside the source polygons, with class, target name and source UV options.",
    ),
    (
        "Extract Transform",
        "Extracts the rigid transform of the input geometry into detail attributes.",
    ),
    (
        "Group Find Path",
        "Finds the shortest edge path between two point numbers and writes it to a group.",
    ),
    (
        "Group Range",
        "Creates a group from a start-to-end element range.",
    ),
    (
        "Group Expression",
        "Evaluates a VEX expression per element and writes the matching elements to a point, primitive, vertex or edge group.",
    ),
    ("Group Invert", "Inverts membership of a named group."),
    (
        "Group Promote",
        "Promotes a group from one class to another (point, primitive, vertex or edge).",
    ),
    (
        "Group from Attribute Boundary",
        "Finds the boundary where an attribute crosses a threshold and writes it to a group.",
    ),
    (
        "Groups from Name",
        "Creates one group for every distinct value of a string attribute.",
    ),
    (
        "Inflate",
        "Moves points along normals away from the centre to inflate the surface.",
    ),
    (
        "Deflate",
        "Moves points along normals toward the centre to deflate the surface.",
    ),
    (
        "Bulge",
        "Bulges the surface around a point with a falloff radius.",
    ),
    (
        "Shrinkwrap",
        "Projects the input points onto the surface of a second input.",
    ),
    (
        "Ray",
        "Projects each point along a direction onto the second input by ray casting.",
    ),
    (
        "Soft Peak",
        "Peaks points with a soft radial falloff around a centre.",
    ),
    (
        "Soft Transform",
        "Moves, rotates and scales points with a soft radial falloff.",
    ),
    (
        "DeltaMush",
        "Smooths the surface while preserving detail by diffusing only delta offsets.",
    ),
    ("Edge Relax", "Relaxes edge loops to equalise edge lengths."),
    (
        "Edge Straighten",
        "Straightens selected edge chains into lines.",
    ),
    (
        "Laplacian",
        "Laplacian-smooths point positions with a stiffness and iteration count.",
    ),
    (
        "Comb",
        "Combs hair or curve guides along a direction with noise or falloff.",
    ),
    (
        "Winding Number",
        "Computes the winding number of closed meshes to test inside and outside.",
    ),
    ("Flatten", "Flattens geometry onto a plane."),
    (
        "Fractal",
        "Applies fractal noise displacement for terrain-style roughness.",
    ),
    (
        "Sculpt",
        "Sculpts the surface with brush-like pulls, inflate and smooth.",
    ),
    (
        "Trail",
        "Creates a trail ribbon or polyline behind moving points.",
    ),
    (
        "Sequence Blend",
        "Blends between two inputs by a blend factor for morphing between frames.",
    ),
    (
        "Blend Shapes",
        "Blends between two inputs by a blend factor to morph between shapes.",
    ),
    (
        "Match Size",
        "Moves, rotates and scales the input to match the size and centre of a second input.",
    ),
    (
        "Switch-If",
        "Passes input A or input B depending on a condition expression.",
    ),
    (
        "Attribute from Parameters",
        "Writes node spare parameter values into detail attributes.",
    ),
    (
        "Spline Cap",
        "Caps open spline boundaries with a filled surface.",
    ),
    (
        "Edge Equalize",
        "Equalises selected edge lengths toward the average.",
    ),
    (
        "Visibility",
        "Sets visibility or camera frustum attributes on the geometry.",
    ),
    (
        "UV Layout",
        "Packs UV islands into the 0-1 square with rotation and padding.",
    ),
    (
        "UV Texture",
        "Generates UV coordinates from a texture projection or planar mapping.",
    ),
    (
        "UV Fuse",
        "Fuses UV seams so shared points get continuous UVs.",
    ),
    (
        "UV Relax",
        "Relaxes UV coordinates by smoothing the UV triangulation.",
    ),
    (
        "UV Pelt",
        "Unwraps UV islands by stretching them flat from boundary seams.",
    ),
    (
        "UV Auto Seam",
        "Creates seams automatically from crease angle and assigns them to a seam group.",
    ),
    (
        "UV Smooth",
        "Smooths UV coordinates without changing the 3D shape.",
    ),
    (
        "UV Stitch",
        "Stitches UV islands together along matching seams.",
    ),
    (
        "UV Transfer",
        "Transfers UV coordinates from a second input by matching positions.",
    ),
    (
        "UV Noise",
        "Adds Perlin or Worley noise to UV coordinates with axis masks.",
    ),
    (
        "UDIM Tiles",
        "Lays the UVs out across UDIM tiles 1001 and above and records per-tile metadata.",
    ),
    (
        "UV Bake",
        "Bakes the scene material into a texture map (base colour, normal, ambient occlusion or curvature) with padding and export.",
    ),
    (
        "Texture Border",
        "Adds border quads around UV islands for texture dilation.",
    ),
    (
        "Material Assign",
        "Assigns a material path, texture and UV set per primitive.",
    ),
    (
        "Curve Intersect",
        "Finds intersections between curves and writes the intersection points.",
    ),
    (
        "Object Merge",
        "Merges geometry referenced by object paths or connected inputs into this network.",
    ),
    (
        "Unpack Points",
        "Replaces each packed primitive or point instance with its unpacked geometry.",
    ),
    (
        "Edge Transport",
        "Transports attributes along edges in a direction.",
    ),
    (
        "Topology",
        "Builds topology attributes (point and primitive neighbours) from the mesh.",
    ),
    (
        "Repair",
        "Repairs mesh watertightness, winding and degenerate faces.",
    ),
    (
        "Catmull-Clark",
        "Subdivides a polygon mesh with Catmull-Clark smoothing.",
    ),
    (
        "UV Pack",
        "Packs UV islands into the unit square with texel density and rotation options.",
    ),
    (
        "Heightfield",
        "Creates a flat heightfield from width, depth and resolution.",
    ),
    (
        "Erode",
        "Erodes a heightfield with combined hydraulic and thermal erosion.",
    ),
    (
        "Heightfield Noise",
        "Generates a heightfield from Perlin, simplex or Worley noise.",
    ),
    (
        "Heightfield Pattern",
        "Creates a heightfield pattern such as a cone, ridge, island or ramp.",
    ),
    (
        "Heightfield Blur",
        "Blurs height samples to smooth the terrain.",
    ),
    ("Heightfield Adjust", "Scales and offsets height samples."),
    (
        "Heightfield Mask by Slope",
        "Writes a mask attribute from terrain slope.",
    ),
    (
        "Heightfield Mask by Height",
        "Writes a mask attribute from height above a range.",
    ),
    (
        "Heightfield Mask by Curvature",
        "Writes a mask attribute from terrain curvature.",
    ),
    (
        "Heightfield Hydraulic Erosion",
        "Runs droplet hydraulic erosion on a heightfield, carving channels and depositing sediment.",
    ),
    (
        "Heightfield Thermal Erosion",
        "Runs talus-angle thermal erosion on a heightfield.",
    ),
    (
        "Heightfield Slump",
        "Slumps material downslope where the talus angle is exceeded.",
    ),
    (
        "Heightfield to Mesh",
        "Converts a heightfield into a triangle mesh at an optional LOD reduction.",
    ),
    (
        "Scatter on Heightfield",
        "Scatters points on a heightfield using slope, height or curvature masks.",
    ),
    (
        "Fluid Source",
        "Defines an emitter box and spawns particles for the fluid solve.",
    ),
    (
        "Fluid Solve",
        "Runs the SPH fluid solver with container, viscosity and surface tension, caching per frame.",
    ),
    (
        "Fluid to Points",
        "Converts fluid particles into renderable point geometry.",
    ),
    (
        "Fluid Surface",
        "Builds an isosurface mesh from fluid particles at a resolution.",
    ),
    (
        "Cloth Grid",
        "Creates a flat cloth grid in the XZ plane for the cloth solver.",
    ),
    (
        "Cloth Pin",
        "Marks a pin set on cloth points by group or selection.",
    ),
    (
        "Cloth Solve",
        "Solves position-based cloth with wind, gravity and collisions, caching per frame.",
    ),
    ("Wind", "Adds constant and noise wind to the cloth solver."),
    (
        "Fracture",
        "Cuts a closed mesh into seeded Voronoi cells with clustering, an optional cut plane, interior material, cell repair and merged or packed fragment output.",
    ),
    (
        "Fracture Points",
        "Places one point at every fractured piece centroid.",
    ),
    (
        "Fracture Configure",
        "Writes glue constraint geometry for fractured pieces with a breaking force, read directly by RBD Solve and in the Constraint Network format.",
    ),
    (
        "RBD Solve",
        "Solves fractured pieces with gravity, contacts, collisions, glue and constraints.",
    ),
    (
        "Collision Ground",
        "Adds a ground plane collider to the rigid body solver.",
    ),
    (
        "Glue",
        "Bonds neighbouring fractured pieces with breakable glue constraints.",
    ),
    (
        "Constraint Network",
        "Writes pin, hinge, spring, glue and soft constraints as attributes read by the solvers.",
    ),
    (
        "Ocean",
        "Generates an ocean spectrum and evaluates a wave-height surface.",
    ),
    (
        "Hair Guides",
        "Generates hair guide curves on the input surface from guide count, length and clump parameters.",
    ),
    (
        "Hair Generate",
        "Generates hair guide curves on the input surface from guide count, length and clump parameters.",
    ),
    (
        "Hair Grow",
        "Grows groomable guide curves from the input surface or points with a density per unit area, strand length, droop, clumping, taper width and root UV.",
    ),
    (
        "Hair Comb",
        "Moves, rotates or bends the selected guides with a direction and a root-to-tip falloff while keeping the roots pinned and the segment lengths.",
    ),
    (
        "Hair Brush",
        "Pushes points away from, pulls points toward, or smooths points around a brush sphere; points outside the radius and the roots stay put.",
    ),
    (
        "Hair Clump",
        "Pulls guide tips together toward the nearest of a number of clump guides, with a root-to-tip falloff and a shape blend from a cone to the clump guide curve.",
    ),
    (
        "Hair Frizz",
        "Adds coherent seeded noise along each selected guide, growing from zero at the root to the amplitude at the tip.",
    ),
    (
        "Hair Noise",
        "Adds seeded 3D Perlin noise displacement to the selected guides in world space so neighbouring guides move together in waves, scaled by strength, mask and group.",
    ),
    (
        "Hair Skin",
        "Skins groomed guides to a Capture so the fur follows a posed rig: guide roots take their skin weights from the nearest captured skin points and every strand point is deformed with linear blend skinning.",
    ),
    (
        "Hair Width",
        "Sets the per-point width attribute of the selected guides, tapering from the root width to the tip width.",
    ),
    (
        "Hair Interpolation",
        "Keeps the input guides and additively interpolates strands up to the hair count scaled by strand density, scattering new roots around the guide roots in root UV space, blending each with its nearest guides and scaling or tapering their width.",
    ),
    (
        "Hair Cache",
        "Saves the input guides and interpolated strands to a groom cache file or per-frame cache (desktop disk, browser storage), or loads a saved cache back into the graph with a version and checksum and reports a clear miss message.",
    ),
    (
        "Wire",
        "Solves a wire or filament simulation with stiffness, plasticity and collisions.",
    ),
    (
        "Bezier Surface",
        "Builds a Bezier surface patch from corner points and divisions.",
    ),
    (
        "Attribute Convert",
        "Converts an attribute to another type or promotes it between classes.",
    ),
    (
        "Volume",
        "Builds a dense scalar volume from a box or sphere with a named field, resolution and display mode.",
    ),
    (
        "Convert Curves",
        "Converts curve primitives to polygons or polylines.",
    ),
    (
        "Volume IsoSurface",
        "Polygonises a dense scalar volume with marching tetrahedra into a mesh.",
    ),
    (
        "Pack Geometry",
        "Packs the input geometry into one transformable packed primitive.",
    ),
    (
        "Unpack Geometry",
        "Expands packed primitives back into ordinary geometry.",
    ),
    (
        "Packed Transform",
        "Edits the transform of one packed primitive.",
    ),
    (
        "MPM",
        "Solves a material point method soft body: snow with plastic hardening, sand with friction and cohesion, or mud with cohesive plastic flow. Input 1 is an optional point or closed-mesh source (a default block falls onto the floor), input 2 optional static sphere, box or ground colliders. Writes coloured blob geometry with velocity, stress, plastic strain and readback detail attributes.",
    ),
    (
        "FEM",
        "Solves a tetrahedral finite-element soft body with corotated elasticity and plastic yield. Input 1 is an optional closed surface (a default soft block when absent), input 2 optional static sphere, box or ground colliders. Writes the deformed surface with normals, stress colour, velocity and readback detail attributes.",
    ),
    (
        "Crowd",
        "Steers crowd agents over terrain with separation, attraction and avoidance.",
    ),
    (
        "Rig",
        "Builds an automatic bone chain with linear blend skinning over the input.",
    ),
    (
        "Skeleton",
        "Builds a joint hierarchy from input points, or a straight chain when there is no input, and draws joints and bones as geometry with the hierarchy in the skeleton detail attribute.",
    ),
    (
        "Capture",
        "Computes normalised skin weights from a mesh to a skeleton on input 2 and stores the weights, bone indices and rest positions as point attributes ready for Point Deform.",
    ),
    (
        "Rig Pose",
        "Poses a skeleton with FK rotation and translation on one joint, optional IK with a target and chain, and an optional animation clip stored with the scene, drawing FK and IK handles.",
    ),
    (
        "Point Deform",
        "Deforms a captured mesh with linear blend skinning from a posed skeleton on input 2, keeping points outside the group or without weights where they are.",
    ),
    (
        "APEX Rig",
        "Evaluates an APEX graph of joint, wave, constant, math, rotate, IK and output nodes on the input skeleton and outputs the posed skeleton.",
    ),
    (
        "Geo",
        "An object-level geometry node that owns a SOP network and cooks it.",
    ),
    (
        "Xform",
        "An object-level transform node that moves its input object.",
    ),
    (
        "Merge Object",
        "An object-level node that merges several child objects.",
    ),
    (
        "Instance Object",
        "An object-level node that instances one object over the points of a reference object.",
    ),
    ("Null Object", "An object-level named pass-through node."),
    ("Cam", "An object-level camera node."),
    (
        "Light Object",
        "An object-level light node with colour, intensity and optional VEX or environment map.",
    ),
    (
        "Ripple",
        "Runs a wave or ripple heightfield simulation driven by seismic sources.",
    ),
    (
        "File Cache",
        "Reads or writes the input geometry as per-frame cache files in a directory, with optional retime.",
    ),
    (
        "DOP Network",
        "A DOP solver network with objects, a microsolver chain and resumable state.",
    ),
    (
        "POP Network",
        "A particle operator network with an ordered POP chain, sources, forces and resumable state.",
    ),
    (
        "FEM Network",
        "A tetrahedral finite-element body with an ordered FEM solver chain.",
    ),
    (
        "VOP Network",
        "A graph of typed VOP nodes evaluated per point or primitive and compiled to VEX.",
    ),
    (
        "CHOP Network",
        "A channel operator network that cooks channels from a graph and can export them to parameters.",
    ),
    (
        "LOP Network",
        "A USD stage composition network for layers, references, variants and scene graph work.",
    ),
    (
        "COP Network",
        "An image operator network that cooks a 2D image through colour, filter and composite nodes.",
    ),
    (
        "Material Network",
        "A shading graph that answers surface, displacement and light quantities through a VEX material.",
    ),
    (
        "TOP Network",
        "A work-item graph that cooks tasks into a list of PDG work items.",
    ),
    (
        "Subnet Input",
        "Inside a Subnet or For-Each child network, receives the parent input geometry.",
    ),
    (
        "Add-on",
        "An operator created from an installed Houdini add-on asset; shows the asset parameters and reports and passes its input through.",
    ),
    (
        "Block Begin",
        "Starts an iterative block inside a subnet or For-Each network: For-Each pieces, Feedback steps or a Compile Block. Takes the input stream and drives each iteration of the block body.",
    ),
    (
        "Block End",
        "Closes a loop block begun by Block Begin. Chooses the gather method (merge results, feedback loop or keep last) and stamps block metadata.",
    ),
    (
        "Time Shift",
        "Re-evaluates its input at a shifted or fixed frame, with optional clamping to a frame range, so animation can be offset or retimed.",
    ),
    (
        "Cache",
        "Caches its input geometry per frame in memory or on disk so scrubbing and playback reuse cooked frames instead of recooking upstream nodes.",
    ),
    (
        "Blend",
        "Blends between two inputs by a mix factor or a per-point weight attribute, interpolating positions, normals, colours and matching attributes.",
    ),
    (
        "Point Cloud",
        "Creates a first-class point cloud: with no input it generates Count points in a Sphere, Box or Grid, sized by Point size and coloured Uniform, Height or Random; with an input it converts the input geometry's points, colours, sizes and attributes into a point cloud and keeps at most Count points.",
    ),
    (
        "Point Cloud Scatter",
        "Scatters Count seeded, area-weighted points over the polygons of the input surface. Each point carries the interpolated surface normal, Point size and a colour from the surface, by height or random.",
    ),
    (
        "Point Cloud Filter",
        "Thins a point cloud: Density keeps a seeded uniform fraction of the points and the Radius bounds keep only points whose neighbour count inside Radius lies between Min neighbours and Max neighbours (0 turns a bound off).",
    ),
    (
        "Point Cloud Merge",
        "Combines Inputs point clouds into one. Positions and points stay in input order; float, int, vector and string columns become the union of every input's columns with zero or empty defaults.",
    ),
    (
        "Point Cloud to Points",
        "Converts a point cloud into ordinary point geometry without the cloud payload. Add ID writes a 0-based id integer column; small clouds also get one point primitive per point.",
    ),
    (
        "Attribute from Point Cloud",
        "For every point of input 1, samples attributes from the point cloud on input 2 by nearest point or by a falloff-weighted average of the points within Radius. Attributes is a comma or space separated list; an empty list or * transfers every column.",
    ),
    (
        "Geometry Data",
        "Edits the shared geometry data model: adds a typed attribute with a default on the point, vertex, primitive or detail class, adds or removes first-class point, vertex and primitive group members, or promotes a group to another class through ownership. The result keeps its logical model handle for the next model-aware SOP.",
    ),
];

const PARAM_OVERRIDES: &[(&str, &str, &str)] = &[
    (
        "Hair Grow",
        "Curve ID offset",
        "Added to every guide curve id so merged grooms keep their curves apart when they flow into one display geometry.",
    ),
    (
        "Hair Interpolation",
        "Curve ID offset",
        "Added to every output curve id, guides and interpolated strands alike, so merged grooms keep their curves apart.",
    ),
    (
        "Hair Grow",
        "Clump",
        "How strongly the fresh guides gather into clumps while growing; 0 grows straight individual guides and 1 pulls the tips fully into the clump centres.",
    ),
    (
        "Hair Grow",
        "Clumps",
        "Number of clump centres spread over the guide roots by farthest point sampling when Clump is above zero.",
    ),
    (
        "Hair Comb",
        "Mode",
        "Bend rotates the tail toward Direction by Strength degrees; Move offsets points along Direction by Distance; Rotate twists each guide about its root around the Direction axis by Angle degrees.",
    ),
    (
        "Hair Comb",
        "Distance",
        "Move mode displacement along Direction at the tip, scaled by the root-to-tip Falloff, the mask and the group.",
    ),
    (
        "Hair Comb",
        "Angle",
        "Rotate mode twist in degrees around the Direction axis, ramped from zero at the root to the full angle at the tip.",
    ),
    (
        "Hair Noise",
        "Amplitude",
        "Largest displacement in world units that the 3D noise can add to a guide tip; the root stays pinned.",
    ),
    (
        "Hair Noise",
        "Frequency",
        "Spatial frequency of the world-space noise field: higher values make shorter, tighter waves across neighbouring guides.",
    ),
    (
        "Hair Noise",
        "Strength",
        "Scales the noise displacement between no effect at 0 and the full Amplitude at 1, on top of the mask and group weight.",
    ),
    (
        "Hair Noise",
        "Falloff",
        "Root-to-tip ramp exponent: 1 ramps linearly along the strand and larger values keep the noise nearer the tip.",
    ),
    (
        "Hair Noise",
        "Seed",
        "Random seed of the three noise channels; the same seed gives the same displacement on desktop and in the browser.",
    ),
    (
        "Hair Noise",
        "Mask",
        "Float attribute read at each guide root (0 to 1) that scales the noise; an empty name applies full strength to every guide.",
    ),
    (
        "Hair Noise",
        "Group",
        "Point group that selects guides; a guide is affected when any of its points is in the group and an empty group selects every guide.",
    ),
    (
        "Hair Interpolation",
        "Strand density",
        "Multiplies Hair count before strands are added, so 2 requests twice the strands and the guides are always kept.",
    ),
    (
        "Hair Interpolation",
        "Width scale",
        "Multiplies the width of every interpolated strand relative to the guide widths; guides keep their own width.",
    ),
    (
        "Hair Interpolation",
        "Width",
        "Optional root width for interpolated strands; above zero it overrides the blended guide width at the root.",
    ),
    (
        "Hair Interpolation",
        "Tip width",
        "Optional tip width for interpolated strands; above zero the strand tapers from its root width to this value at the tip.",
    ),
    (
        "Hair Skin",
        "Group",
        "Point group that selects guides to skin; a guide is affected when any of its points is in the group and an empty group skins every guide.",
    ),
    (
        "Hair Skin",
        "Mask",
        "Float attribute read at each guide root (0 to 1) that scales the skinning blend; an empty name skins every guide at full strength.",
    ),
    (
        "Hair Skin",
        "Blend",
        "0 keeps the guides in rest space and 1 applies the full linear blend skinning of the posed rig; values between blend the two.",
    ),
    (
        "Hair Skin",
        "Skin samples",
        "Number of nearest captured skin points whose skin weights are inverse-distance blended for each guide root; more samples give a smoother weight change across the skin.",
    ),
    (
        "Hair Cache",
        "Storage",
        "Single file writes one cache file per groom; Per frame writes and reads one cache per scene frame named with a four-digit frame number, on desktop disk and in browser storage.",
    ),
    (
        "Hair Cache",
        "Frame",
        "Frame used by Per frame storage; -1 follows the current scene frame and 0 or more reads or writes that exact frame.",
    ),
    (
        "Geometry Data",
        "Operation",
        "What to change on the model: Add Attribute defines a typed attribute, Add to Group and Remove from Group edit membership, and Promote Group converts membership to another class through ownership.",
    ),
    (
        "Geometry Data",
        "Class",
        "Ownership level the operation acts on: Point, Vertex, Primitive or Detail. Group operations accept points, vertices and primitives, not detail.",
    ),
    (
        "Geometry Data",
        "Name",
        "Attribute name for Add Attribute, or group name for the group operations. Names are trimmed and cannot be empty.",
    ),
    (
        "Geometry Data",
        "Type",
        "Storage type of the new attribute: Float, Vector, Integer, String, Dictionary, Array (float array), Vector Array or String Array. An existing attribute of another type is an error.",
    ),
    (
        "Geometry Data",
        "Default",
        "Default value for every row of the new attribute, written as text in its type: a number, three numbers like 1,2,3 for a vector, JSON for a dictionary, or a comma separated list for arrays.",
    ),
    (
        "Geometry Data",
        "Pattern",
        "Optional row selection: a comma separated list or range like 0-5,10 for attributes, and the member pattern for group operations. A group operation requires a pattern; an attribute without a Value keeps its default on every row.",
    ),
    (
        "Geometry Data",
        "Value",
        "Optional typed value written to the rows matched by Pattern after the attribute is defined; leave it empty to keep the default on every row.",
    ),
    (
        "Geometry Data",
        "To Class",
        "Target class for Promote Group: Point, Vertex or Primitive. Points promote to the vertices that use them and their primitives; primitives promote to their vertices and points.",
    ),
    (
        "Geometry Data",
        "New name",
        "Optional new group name for Promote Group; empty keeps the source group name.",
    ),
    (
        "Remesh",
        "Mode",
        "Remesh method: Voxel rebuilds a quad shell from a voxel grid, Decimate runs quadric edge collapse toward Target Count, Isotropic remeshes toward Target Edge Length, and Quad remeshes toward Target Edge Length and pairs triangles into an all-quad mesh.",
    ),
    (
        "Remesh",
        "Voxel Size",
        "World size of one voxel in the voxel grid; smaller values keep more detail and make more faces.",
    ),
    (
        "Remesh",
        "Adaptive",
        "Voxel mode: splits grid lines along each axis near vertices whose angle defect exceeds the curvature threshold, so high-curvature regions get half-size voxels.",
    ),
    (
        "Remesh",
        "Curvature Threshold",
        "Voxel mode with Adaptive on: angle defect in radians above which a vertex marks grid lines for refinement; lower values refine more of the surface.",
    ),
    (
        "Remesh",
        "Target Count",
        "Decimate mode: target number of output triangles (primitives), at least 4; the mesh stops just above the target.",
    ),
    (
        "Remesh",
        "Target Edge Length",
        "Isotropic and Quad mode: desired world length of every edge; long edges split, short edges collapse and flips and smoothing even out the rest.",
    ),
    (
        "Remesh",
        "Iterations",
        "Isotropic and Quad mode: number of split, collapse, flip and smooth passes.",
    ),
    (
        "Remesh",
        "Feature Angle",
        "Dihedral angle in degrees above which an edge counts as a hard edge; hard edges and open boundaries keep their shape in Decimate, Isotropic and Quad mode.",
    ),
    (
        "Remesh",
        "Hard Edge Preservation",
        "Quad mode: 1 keeps hard edges at Feature Angle and 0 treats every interior edge as smooth, rounding creases; values between interpolate the sharp-edge threshold.",
    ),
    (
        "Remesh",
        "Symmetry",
        "Remesh one side of the plane through the origin on X, Y or Z and mirror it so the output point set is mirrored; Off disables symmetry.",
    ),
    (
        "Remesh",
        "Adaptive Density",
        "Quad and Isotropic mode: shorten edges in curved regions and lengthen them on flat areas so curves keep detail and flat areas get fewer polygons.",
    ),
    (
        "Remesh",
        "Curvature Scale",
        "Quad and Isotropic mode with Adaptive Density on: how strongly edge length follows surface curvature; 0 keeps the uniform target edge length.",
    ),
    (
        "Skeleton",
        "Joints",
        "Number of joints of the default chain built when the input has no points; ignored when points are connected.",
    ),
    (
        "Skeleton",
        "Parent",
        "How points become a hierarchy: a chain in input order, the point's parent integer attribute, or each point under its nearest earlier point.",
    ),
    (
        "Skeleton",
        "Name prefix",
        "Prefix for joint names when the input points carry no name attribute; names are prefix plus the one-based joint number.",
    ),
    (
        "Capture",
        "Max influences",
        "How many joints may influence one point; the strongest weights are kept and normalised to sum to one.",
    ),
    (
        "Capture",
        "Falloff",
        "Exponent on the inverse distance to a bone: higher values bind each point more tightly to its nearest bone.",
    ),
    (
        "Capture",
        "Reach",
        "Maximum distance from a bone for an influence; zero means no limit and every point still follows its nearest joint.",
    ),
    (
        "Rig Pose",
        "Clip",
        "Name of a scene clip to play at Frame; the clip is stored with the scene and its joint keys add to the FK and IK pose below.",
    ),
    (
        "Rig Pose",
        "FK joint",
        "Joint that the FK rotate and translate controls act on; its children follow.",
    ),
    (
        "Rig Pose",
        "FK rotate",
        "Euler XYZ rotation in degrees applied to the FK joint.",
    ),
    (
        "Rig Pose",
        "FK translate",
        "Offset in metres applied to the FK joint and everything under it, before its rotation.",
    ),
    (
        "Rig Pose",
        "IK joint",
        "End effector joint for the IK solve; the chain is walked up from this joint.",
    ),
    (
        "Rig Pose",
        "IK target",
        "World position the IK end joint should reach.",
    ),
    (
        "Rig Pose",
        "IK chain",
        "How many joints from the end effector upward may rotate; the end effector is counted and a value of 1 cannot rotate a parent.",
    ),
    (
        "Rig Pose",
        "IK iterations",
        "Maximum cyclic coordinate descent sweeps over the chain; the solve stops early when the end joint is within tolerance.",
    ),
    (
        "Rig Pose",
        "IK weight",
        "Blend from the FK pose at 0 to the solved IK pose at 1 for the joints in the IK chain.",
    ),
    (
        "Rig Pose",
        "Show handles",
        "Draw the cyan FK handle on the selected joint and the red IK target handle in the posed skeleton geometry.",
    ),
    (
        "Point Deform",
        "Blend",
        "Blend from the input positions at 0 to the fully skinned positions at 1.",
    ),
    (
        "Point Deform",
        "Rest skeleton",
        "Where the bind pose comes from: the skeleton stored by Capture, or the skeleton connected on input 3.",
    ),
    (
        "APEX Rig",
        "Graph",
        "APEX graph JSON as saved by the APEX pane: nodes with kind, canvas position, input wires and values.",
    ),
    (
        "Spline Primitives",
        "Shape",
        "Which spline-network primitive to build: Square, Circle, Triangle, Pentagon, Grid (four 4 sided patches), Star or Line.",
    ),
    (
        "Spline Primitives",
        "Size",
        "Radius or half extent of the primitive, in world units.",
    ),
    (
        "Spline Network",
        "Points",
        "Control points as x, y, z triples separated by semicolons. Every point is a shared vertex for the curves; points no curve uses stay as lone vertices.",
    ),
    (
        "Spline Network",
        "Curves",
        "Curves as lists of control point indices separated by commas, with curves separated by semicolons. Repeat the first index at the end to close a curve.",
    ),
    (
        "Spline Patches",
        "Divisions",
        "Cells per side of every patch. Higher values follow the curves with a smoother surface and make more polygons when frozen.",
    ),
    (
        "Spline Patches",
        "Freeze",
        "Off keeps the live preview of patches plus editable spline curves. On freezes the patches to logical polygon surfaces and bakes every spline to polyline edges.",
    ),
    (
        "Curve Edit",
        "Operation",
        "The curve tool to run: Draw, Edit, Append, Extend, Close, Join, Reverse, Resample, Smooth, Refine, Carve, Trim, Project or Convert to Polygons.",
    ),
    (
        "Curve Edit",
        "Curve",
        "Which curve the operation targets, counted from 0. -1 targets every curve; Edit and Append then use the first or last curve.",
    ),
    (
        "Curve Edit",
        "Points",
        "Control points for Draw, Edit and Append as x, y, z triples separated by semicolons.",
    ),
    (
        "Curve Edit",
        "Closed",
        "Draw closes the new curve into a loop.",
    ),
    (
        "Curve Edit",
        "Segments",
        "Resample point count, Refine segments per span, or Convert to Polygons samples per span.",
    ),
    (
        "Curve Edit",
        "First",
        "Start of the Carve or Trim range: 0 is the start of the curve and 1 is its end.",
    ),
    (
        "Curve Edit",
        "Last",
        "End of the Carve or Trim range: 0 is the start of the curve and 1 is its end.",
    ),
    (
        "Curve Edit",
        "Iterations",
        "Number of Smooth passes over the control points.",
    ),
    (
        "Curve Edit",
        "Strength",
        "How far each Smooth pass moves a point toward the average of its neighbours, from 0 to 1.",
    ),
    (
        "Curve Edit",
        "Tolerance",
        "Join welds curve endpoints that are closer together than this distance.",
    ),
    (
        "Curve Edit",
        "Length",
        "Extend distance along the end tangent of open curves in world units; a negative value pulls the end back.",
    ),
    (
        "Curve Edit",
        "Axis",
        "Axis of the plane that Project flattens the selected curves onto.",
    ),
    (
        "Curve Edit",
        "Plane",
        "Coordinate of the projection plane along the chosen axis.",
    ),
    (
        "Subdivision",
        "Scheme",
        "Subdivision scheme: Catmull-Clark makes quads from any polygon; Loop makes triangles and triangulates other faces first.",
    ),
    (
        "Subdivision",
        "Iterations",
        "Subdivision levels from 1 to 6. Both Subdivided and Limit output use this count.",
    ),
    (
        "Subdivision",
        "Output",
        "Subdivided outputs the subdivided control mesh; Limit moves its points onto the limit surface.",
    ),
    (
        "Subdivision",
        "Edge Creases",
        "Edge group of the input whose edges stay sharp, blended by Crease Weight. Open borders are always sharp.",
    ),
    (
        "Subdivision",
        "Crease Weight",
        "How sharp the edge crease group is: 0 smooths like ordinary edges and 1 keeps every crease fully sharp.",
    ),
    (
        "Subdivision",
        "Vertex Creases",
        "Point group of the input whose vertices stay pinned, blended by Vertex Weight.",
    ),
    (
        "Subdivision",
        "Vertex Weight",
        "How strongly vertex creases hold their original point: 0 smooths like any vertex and 1 pins the corner.",
    ),
    (
        "Subdivision",
        "Display",
        "Smooth shows the subdivided surface only; Cage shows the control cage only; Smooth + Cage draws the cage edges over the smooth surface in the Scene View.",
    ),
    (
        "Attribute Expression",
        "Attribute",
        "Legacy attribute name kept for scenes from before 0.10.0; new nodes write attributes directly from the VEXpression.",
    ),
    (
        "Attribute Expression",
        "Gain",
        "Legacy gain multiplier kept for scenes from before 0.10.0; use the VEXpression instead.",
    ),
    (
        "Attribute Expression",
        "Bias",
        "Legacy bias offset kept for scenes from before 0.10.0; use the VEXpression instead.",
    ),
    (
        "Attribute Expression",
        "VEXpression",
        "VEX statements run for every element (or once for Detail). Read and write attributes with @name, use @P, @ptnum and @primnum, and call chramp(t) to sample the Ramp parameter.",
    ),
    (
        "Attribute Expression",
        "Class",
        "Element class the expression runs over: Point, Primitive, Vertex or Detail.",
    ),
    (
        "Attribute Expression",
        "Group",
        "Run the expression only on elements in this point, primitive or vertex group; empty runs on every element.",
    ),
    (
        "Attribute Expression",
        "Ramp",
        "Editable scalar ramp from t = 0 to t = 1, sampled inside the VEXpression with chramp(t). Drag the stops to change position and value, or add and remove stops.",
    ),
    (
        "Attribute Cast",
        "Attribute",
        "Name of the source attribute to convert.",
    ),
    (
        "Attribute Cast",
        "From",
        "Name of the source attribute to convert.",
    ),
    (
        "Attribute Cast",
        "To",
        "Name of the converted attribute. Leave it empty to write the result back over the source name.",
    ),
    (
        "Attribute Cast",
        "To Type",
        "Target attribute type: Float, Vector, Integer, String, Dictionary, Array, Vector Array or String Array.",
    ),
    (
        "Attribute Cast",
        "Class",
        "Class that holds the attribute to convert: Point, Primitive, Detail or Vertex.",
    ),
    (
        "Attribute Cast",
        "Mode",
        "Legacy conversion mode kept for scenes from before 0.10.0; new nodes use To Type.",
    ),
    (
        "Group Expression",
        "Group",
        "Name of the group to create or edit.",
    ),
    (
        "Group Expression",
        "VEXpression",
        "VEX predicate evaluated for every element. A non-zero result or @group = 1 adds the element; @P, @N, @ptnum, @primnum and the element attributes are bound.",
    ),
    (
        "Group Expression",
        "Class",
        "Element class the expression runs over: Point, Primitive, Vertex or Edge.",
    ),
    (
        "Group Expression",
        "Merge",
        "Add matches to an existing group instead of replacing it.",
    ),
    (
        "Group Expression",
        "Invert",
        "Flip membership after evaluating the expression.",
    ),
    (
        "Group Expression",
        "Attribute",
        "Legacy attribute name kept for scenes from before 0.10.0; use the VEXpression instead.",
    ),
    (
        "Group Expression",
        "Threshold",
        "Legacy threshold kept for scenes from before 0.10.0; use the VEXpression instead.",
    ),
    (
        "For-Each",
        "Iterate",
        "What each loop iteration receives: Points, Primitives, Connected Pieces, Iterations or Feedback.",
    ),
    (
        "For-Each",
        "Group",
        "Only iterate over points or primitives in this group; empty means everything.",
    ),
    (
        "For-Each",
        "Merge Results",
        "Merge every iteration result into one output geometry; off keeps only the final iteration.",
    ),
    (
        "For-Each",
        "Iterations",
        "Number of iterations used by the Iterations and Feedback modes.",
    ),
    (
        "For-Each",
        "Start",
        "First iteration number written to the iteration metadata.",
    ),
    (
        "For-Each",
        "Piece Attribute",
        "Name of the point attribute that records the piece or iteration index.",
    ),
    (
        "Block Begin",
        "Type",
        "Block kind: For-Each loops over pieces or iterations, Feedback feeds each result into the next step, and Compile Block evaluates the body once in a compiled loop.",
    ),
    (
        "Block Begin",
        "Iterate",
        "What each block iteration receives: Points, Primitives, Connected Pieces or Iterations.",
    ),
    (
        "Block Begin",
        "Iterations",
        "Number of iterations for Iterations mode and for Feedback or Compile blocks.",
    ),
    (
        "Block Begin",
        "Start",
        "First iteration number written to the block metadata.",
    ),
    (
        "Block Begin",
        "Group",
        "Only iterate over elements in this group; empty means everything.",
    ),
    (
        "Block Begin",
        "Piece Attribute",
        "Point attribute that records the piece or iteration index on every output element.",
    ),
    (
        "Block Begin",
        "Metadata",
        "Prefix of the block metadata attributes written on every result, such as iteration and count; leave empty to write the default iteration attributes.",
    ),
    (
        "Block Begin",
        "Enable",
        "Turn the block loop off to pass the input through without iterating.",
    ),
    (
        "Block End",
        "Gather",
        "How results are collected: Merge Results joins every iteration, Feedback Loop passes each result to the next step, and Keep Last returns the final result.",
    ),
    (
        "Block End",
        "Metadata",
        "Prefix of the block metadata attributes written by this end node; empty uses the attributes from Block Begin.",
    ),
    (
        "Time Shift",
        "Mode",
        "Offset evaluates the input at the current frame plus Offset; Set Frame evaluates it at the fixed Frame value.",
    ),
    (
        "Time Shift",
        "Offset",
        "Frame offset added to the current frame when Mode is Offset; negative values look back in time.",
    ),
    (
        "Time Shift",
        "Frame",
        "Fixed frame to evaluate the input at when Mode is Set Frame.",
    ),
    (
        "Time Shift",
        "Clamp",
        "Clamp the target frame to the Start to End range before cooking the input.",
    ),
    (
        "Time Shift",
        "Clamp to Range",
        "Clamp the target frame to the Start to End range before cooking the input.",
    ),
    (
        "Time Shift",
        "Start",
        "Start of the frame range used when clamping the shifted frame.",
    ),
    (
        "Time Shift",
        "End",
        "End of the frame range used when clamping the shifted frame.",
    ),
    (
        "Cache",
        "Storage",
        "Where cached frames are kept: Memory lasts for the session and is invalidated by edits; Disk writes per-frame files that survive restarts.",
    ),
    (
        "Cache",
        "Directory",
        "Folder for disk cache files; each frame is one cache file named after the frame.",
    ),
    (
        "Cache",
        "Mode",
        "Read and Write fills missing frames and reuses stored ones, Write Only always cooks and stores, Read Only requires an existing cached frame.",
    ),
    (
        "Cache",
        "Retime",
        "Frame offset applied before reading or writing the cache, so a cached range can be reused at another time.",
    ),
    (
        "Cache",
        "Frame",
        "Frame number used to look up or store the cached geometry.",
    ),
    (
        "Blend",
        "Mix",
        "Blend weight from 0 (input A only) to 1 (input B only); values between mix the two geometries.",
    ),
    (
        "Blend",
        "Blend",
        "Blend weight from 0 (input A only) to 1 (input B only).",
    ),
    (
        "Blend",
        "Attribute",
        "Optional point attribute on input B that overrides Mix per point; values are clamped to 0 to 1.",
    ),
    (
        "Blend",
        "Weight Attribute",
        "Optional point attribute on input B that overrides Mix per point; values are clamped to 0 to 1.",
    ),
    (
        "Blend",
        "Blend Normals",
        "Interpolate and renormalise normals between the two inputs instead of keeping input A normals.",
    ),
    (
        "Switch",
        "Inputs",
        "Number of input connectors the Switch exposes (1 to 8).",
    ),
    (
        "Switch",
        "Index",
        "Zero-based input to pass through. The index can carry a parameter expression so it changes during playback.",
    ),
    (
        "Switch",
        "Select By",
        "Choose the input by its Index or by evaluating an expression that returns the input index.",
    ),
    (
        "Merge",
        "Inputs",
        "Number of input connectors the Merge exposes (1 to 8).",
    ),
    (
        "File",
        "File",
        "Path to the geometry file to load. Missing or unreadable files report an error and render empty geometry.",
    ),
    (
        "File",
        "Missing File",
        "What happens when the file is missing: report an error and render empty geometry, or render empty geometry silently.",
    ),
    (
        "Object Merge",
        "Objects",
        "Space or comma separated object paths to merge: node titles, wildcard patterns, nested paths such as subnet/peak, or /obj/<name> for an object.",
    ),
    (
        "Object Merge",
        "Use Input",
        "Also merge the geometry wired into this node's input connectors.",
    ),
    (
        "Object Merge",
        "Transform",
        "How referenced geometry is placed: As Is keeps its coordinates, Into This Object applies this network's transform.",
    ),
    (
        "Attribute Create",
        "Description",
        "Optional documentation note stored as attribute metadata and shown in the spreadsheet header and help tooltips.",
    ),
    (
        "Attribute Create",
        "Type",
        "Attribute type to create: Float, Vector, Integer, String, Dictionary, Array, Vector Array or String Array.",
    ),
    (
        "Attribute Wrangle",
        "VEXpression",
        "VEX snippet run over the chosen elements; @P, @N, @Cd and custom attributes are readable and writable.",
    ),
    (
        "Attribute Wrangle",
        "Run over",
        "Which elements the VEX snippet runs over: Points, Primitives, Vertices or Detail.",
    ),
    (
        "Attribute Wrangle",
        "Run Over",
        "Which elements the VEX snippet runs over: Points, Primitives, Vertices or Detail.",
    ),
    // FLIP, Pyro and volume rendering.
    (
        "FLIP",
        "Frame",
        "Simulation frame the solver cooks to, counted from the start frame; with Manual Time off the timeline drives it.",
    ),
    (
        "FLIP",
        "Particle separation",
        "Rest spacing between fluid particles in world units. Smaller values give a finer and heavier simulation.",
    ),
    (
        "FLIP",
        "Grid resolution",
        "Pressure grid cells along the container axes, from 8 to 96.",
    ),
    (
        "FLIP",
        "Gravity",
        "Downward acceleration applied to the fluid in world units per second squared.",
    ),
    (
        "FLIP",
        "Viscosity",
        "How strongly neighbouring velocities are smoothed, from 0 for water to 1 for thick fluid.",
    ),
    (
        "FLIP",
        "Surface tension",
        "Cohesion strength that pulls nearby particles together and rounds droplets.",
    ),
    (
        "FLIP",
        "Substeps",
        "Solver substeps per frame; more substeps keep fast splashes stable.",
    ),
    (
        "FLIP",
        "Reseeding",
        "Adds new particles into sparse regions each frame so the surface stays filled.",
    ),
    (
        "FLIP",
        "Vorticity confinement",
        "Adds rotational energy back into the velocity field to restore small curls and eddies.",
    ),
    (
        "FLIP",
        "FLIP ratio",
        "Blend between PIC transfer at 0 for stability and FLIP transfer at 1 for lively motion.",
    ),
    (
        "FLIP",
        "Container",
        "Interior size of the simulation box along X, Y and Z in world units.",
    ),
    (
        "FLIP",
        "Start frame",
        "First frame in the cache range where the simulation begins.",
    ),
    (
        "FLIP",
        "End frame",
        "Last frame in the cache range the solver may cook to.",
    ),
    (
        "FLIP",
        "FPS",
        "Frames per second used to turn frame numbers into simulation time.",
    ),
    (
        "FLIP",
        "Seed",
        "Random seed for the initial particle lattice and reseeding.",
    ),
    (
        "FLIP",
        "Cache path",
        "Directory where the per-frame particle cache files are written and played back.",
    ),
    (
        "FLIP",
        "Write cache",
        "Saves the particle state of every stepped frame into the cache directory.",
    ),
    (
        "FLIP",
        "Read cache",
        "Plays back a cached frame when present, or resumes from the newest earlier cached frame.",
    ),
    (
        "FLIP",
        "Open top",
        "Leaves the top of the container open so fluid can splash out instead of hitting a lid.",
    ),
    (
        "FLIP",
        "Manual Time",
        "Holds the fluid at the Frame parameter instead of following the timeline.",
    ),
    (
        "FLIP Source",
        "Box size",
        "Width, height and depth of the emitter box filled with fluid particles.",
    ),
    (
        "FLIP Source",
        "Center",
        "World position of the centre of the emitter box.",
    ),
    (
        "FLIP Source",
        "Velocity",
        "Initial velocity along X, Y and Z given to every emitted particle.",
    ),
    (
        "FLIP Source",
        "Separation",
        "Spacing between emitted particles in world units.",
    ),
    (
        "FLIP Source",
        "Seed",
        "Random seed for the jittered lattice positions.",
    ),
    (
        "FLIP Surface",
        "Radius scale",
        "Splat radius as a multiple of particle separation; larger values thicken and smooth the surface.",
    ),
    (
        "FLIP Surface",
        "Threshold",
        "Density isovalue extracted as the surface; lower values give a fuller, puffier mesh.",
    ),
    (
        "FLIP Surface",
        "Smooth iterations",
        "Laplacian smoothing passes over the extracted surface vertices.",
    ),
    (
        "FLIP Surface",
        "Voxel size",
        "Grid cell size for the narrow-band density field and the whitewater blobs.",
    ),
    (
        "FLIP Surface",
        "Narrow band",
        "Band width in voxels around the surface that stays resident while extracting.",
    ),
    (
        "FLIP Surface",
        "Whitewater",
        "Adds foam, spray and bubble blobs on top of the surface mesh.",
    ),
    (
        "FLIP Surface",
        "Foam threshold",
        "Minimum foam attribute value before a foam blob is emitted.",
    ),
    (
        "FLIP Surface",
        "Spray threshold",
        "Minimum spray attribute value before a spray blob is emitted.",
    ),
    (
        "FLIP Surface",
        "Bubble threshold",
        "Minimum bubble attribute value before a bubble blob is emitted.",
    ),
    (
        "Pyro",
        "Frame",
        "Simulation frame the sparse solver cooks to; with Manual Time off the timeline drives it.",
    ),
    (
        "Pyro",
        "Voxel size",
        "Size of one simulation cell in world units; smaller values resolve finer smoke and fire.",
    ),
    (
        "Pyro",
        "Container",
        "Domain size along X, Y and Z in world units, with the fire source near the bottom.",
    ),
    (
        "Pyro",
        "Buoyancy",
        "Upward acceleration applied to hot gas; higher values lift smoke and fire faster.",
    ),
    (
        "Pyro",
        "Dissipation",
        "Rate at which smoke density fades out over time.",
    ),
    (
        "Pyro",
        "Cooling",
        "Rate at which temperature falls toward ambient, limiting the burn and lift.",
    ),
    (
        "Pyro",
        "Turbulence",
        "Strength of procedural curl noise stirred into the velocity field each step.",
    ),
    (
        "Pyro",
        "Turbulence frequency",
        "Spatial frequency of the turbulence noise; higher values make finer eddies.",
    ),
    (
        "Pyro",
        "Fuel",
        "Amount of fuel injected at the source each step for combustion.",
    ),
    (
        "Pyro",
        "Burn temperature",
        "Temperature above which fuel ignites and drives the fire.",
    ),
    (
        "Pyro",
        "Burn rate",
        "How quickly fuel is consumed by combustion into heat and smoke.",
    ),
    (
        "Pyro",
        "Divergence iterations",
        "Projection iterations that remove divergence from the velocity field.",
    ),
    (
        "Pyro",
        "Wind",
        "Constant wind velocity added to the domain along X, Y and Z.",
    ),
    (
        "Pyro",
        "Source radius",
        "Radius of the spherical emitter blob near the base of the container.",
    ),
    (
        "Pyro",
        "Start frame",
        "First frame simulated by the sparse smoke and fire solver.",
    ),
    (
        "Pyro",
        "End frame",
        "Last frame the sparse solver may cook to.",
    ),
    (
        "Pyro",
        "FPS",
        "Frames per second used to convert frame numbers into simulation time.",
    ),
    (
        "Pyro",
        "Substeps",
        "Solver substeps per frame for faster motion and sharper combustion.",
    ),
    (
        "Pyro",
        "Seed",
        "Random seed for the turbulence noise field.",
    ),
    (
        "Pyro",
        "Manual Time",
        "Holds the combustion solve at the Frame parameter instead of following the timeline.",
    ),
    (
        "Volume Visualize",
        "Field",
        "Which field to shade: Fire, Smoke, Density, Temperature or Fuel.",
    ),
    (
        "Volume Visualize",
        "Opacity",
        "Overall opacity multiplier used when ray-marching the volume.",
    ),
    (
        "Volume Visualize",
        "Density scale",
        "Multiplier on the density field for smoke absorption.",
    ),
    (
        "Volume Visualize",
        "Temperature scale",
        "Multiplier on the temperature field that drives fire emission.",
    ),
    (
        "Volume Visualize",
        "Fire intensity",
        "Brightness of the emissive flame colour in the viewport and in renders.",
    ),
    (
        "Volume Visualize",
        "Display",
        "How the volume is drawn: Volume ray-marches it, Box draws its bounds and Slice shows a cross-section.",
    ),
    (
        "RBD Solve",
        "Piece collision",
        "Collision shape used between rigid pieces: Convex hull is fast, Mesh follows the exact piece triangles.",
    ),
    (
        "RBD Solve",
        "Show glue",
        "Draws magenta glue beads between intact glue bonds and writes them into the render.",
    ),
    // Ocean spectrum and FLIP-driven ocean surface.
    (
        "Ocean Spectrum",
        "Preset",
        "Calm, Swell or Storm sets the wind speed, wave scale, choppiness, directional spread and foam threshold to that preset; Custom uses the node's own sliders.",
    ),
    (
        "Ocean Spectrum",
        "Wind speed",
        "Wind speed in metres per second; stronger wind raises both the peak wavelength and the significant wave height.",
    ),
    (
        "Ocean Spectrum",
        "Wind direction",
        "Direction the wind blows toward in degrees in the XZ plane: 0 is +X and 90 is +Z.",
    ),
    (
        "Ocean Spectrum",
        "Wave scale",
        "Multiplies every wavelength; periods stretch with the square root of the scale, as deep-water dispersion requires.",
    ),
    (
        "Ocean Spectrum",
        "Choppiness",
        "Gerstner horizontal displacement of the crests; higher values pinch crests until the surface folds and makes foam.",
    ),
    (
        "Ocean Spectrum",
        "Seed",
        "Random seed for the wave phases and direction jitter; the same seed repeats exactly.",
    ),
    (
        "Ocean Spectrum",
        "Resolution",
        "Number of wave components in the spectrum, from 8 to 512; more components resolve finer seas.",
    ),
    (
        "Ocean Spectrum",
        "Foam threshold",
        "Surface fold value above which Ocean Surface writes foam; lower values give more white water.",
    ),
    (
        "Ocean Spectrum",
        "Gravity",
        "Gravity in m/s^2 used by deep-water dispersion; lower gravity gives slower waves.",
    ),
    (
        "Ocean Spectrum",
        "Directional spread",
        "Angular spread of the wave directions around the wind direction, in degrees.",
    ),
    (
        "Ocean Surface",
        "Frame",
        "Simulation frame the FLIP tank cooks to; with Manual Time off the timeline drives it.",
    ),
    (
        "Ocean Surface",
        "Start frame",
        "First simulated frame; frame 1 starts from the spectrum's initial displacement and orbital velocity.",
    ),
    (
        "Ocean Surface",
        "End frame",
        "Last simulated frame the Frame control can reach.",
    ),
    (
        "Ocean Surface",
        "FPS",
        "Frames per second used for the FLIP time step.",
    ),
    (
        "Ocean Surface",
        "Container",
        "Tank size in metres: width X, height Y and depth Z; the water rests on the tank floor.",
    ),
    (
        "Ocean Surface",
        "Fill depth",
        "Depth of the water at rest in metres, measured from the tank floor.",
    ),
    (
        "Ocean Surface",
        "Particle separation",
        "Spacing of the FLIP water particles in metres; smaller values resolve finer waves and cost more time.",
    ),
    (
        "Ocean Surface",
        "Grid resolution",
        "FLIP pressure grid cells along the longest tank axis, from 10 to 48.",
    ),
    (
        "Ocean Surface",
        "Substeps",
        "FLIP solver steps per frame; more substeps keep fast choppy crests stable.",
    ),
    (
        "Ocean Surface",
        "Gravity",
        "Downward acceleration in m/s^2 applied to the simulated water.",
    ),
    (
        "Ocean Surface",
        "Wave height",
        "Multiplies the spectrum amplitudes in the tank; crests are capped at 55 percent of the fill depth.",
    ),
    (
        "Ocean Surface",
        "Wind forcing",
        "Strength of the spectrum's wave pressure and wind drag on the FLIP free surface; 0 lets the initial waves decay.",
    ),
    (
        "Ocean Surface",
        "Foam amount",
        "Scale of the fold foam mask written to the surface and blended into its white water colour.",
    ),
    (
        "Ocean Surface",
        "Voxel size",
        "Narrow-band voxel size of the marching-tetrahedra surface extraction in metres.",
    ),
    (
        "Ocean Surface",
        "Threshold",
        "Density isovalue of the water surface, 0.25 by default; lower values give a fuller, puffier mesh and higher values thin it out.",
    ),
    (
        "Ocean Surface",
        "Smooth iterations",
        "Laplacian smoothing passes over the water mesh.",
    ),
    (
        "Ocean Surface",
        "Viscosity",
        "FLIP viscosity diffusion strength; a little viscosity damps tiny ripples.",
    ),
    (
        "Ocean Surface",
        "Seed",
        "Random seed for the solver jitter; the spectrum carries its own seed.",
    ),
    (
        "Ocean Surface",
        "Manual Time",
        "Hold Frame at its parameter value instead of following the playhead.",
    ),
    (
        "Ocean Surface",
        "Absorbing layer",
        "Width of the wave absorbing band along the four vertical tank walls as a fraction of the smaller half extent, from 0 to 0.4. Inside the band particle speed decays to rest at the wall, so waves are absorbed instead of reflecting back into the tank; 0 turns the layer off.",
    ),
    (
        "MPM",
        "Frame",
        "Target frame to solve to. The solver always starts from Start frame and steps forward, so scrubbing is deterministic.",
    ),
    (
        "MPM",
        "Material",
        "Constitutive model: Snow (fixed corotated with plastic singular-value clamp and exponential hardening), Sand (Hencky elastoplastic with friction and pressure-dependent yield) or Mud (cohesive, low-friction elastoplastic flow with viscosity).",
    ),
    (
        "MPM",
        "Particles",
        "Number of particles to fill the default block or sample a closed source mesh with, up to 12000. An input point cloud keeps one particle per point.",
    ),
    (
        "MPM",
        "Grid resolution",
        "Grid cells along each axis of the domain, 8 to 48. The cell size is Domain size divided by this number.",
    ),
    (
        "MPM",
        "Domain size",
        "Width, height and depth of the cubic simulation domain in metres, 0.2 to 20. The floor is the bottom face.",
    ),
    (
        "MPM",
        "Gravity",
        "Vertical acceleration in metres per second squared, negative downward.",
    ),
    (
        "MPM",
        "Friction",
        "Internal friction coefficient used as tan(phi) in the granular yield surface, and the floor and collider friction.",
    ),
    (
        "MPM",
        "Cohesion",
        "Cohesive stress in pascals that sand and mud can carry before yielding; also the tensile cutoff. Snow ignores it.",
    ),
    (
        "MPM",
        "Hardening",
        "Snow hardening rate in exp(Hardening * (1 - Jp)), 0 disables it. On sand and mud it adds a small strain hardening of the cohesion.",
    ),
    (
        "MPM",
        "Young's modulus",
        "Young's modulus in pascals. The Lamé constants and the elastic wave speed come from this and the Poisson ratio.",
    ),
    (
        "MPM",
        "Poisson ratio",
        "Poisson ratio, 0 to 0.49, which sets the shear to bulk stiffness ratio.",
    ),
    (
        "MPM",
        "Plasticity",
        "Plastic strain limit. On snow it clamps the singular values of the elastic deformation gradient to 1 - Plasticity .. 1 + 0.3 Plasticity per step; on sand and mud it is stored as the soft-body plastic rate scale.",
    ),
    (
        "MPM",
        "Viscosity",
        "Velocity damping applied to particles every substep, 0 to 2. Mud uses it to creep instead of splash.",
    ),
    (
        "MPM",
        "Density",
        "Material density in kilograms per cubic metre. Particle mass is density times particle volume.",
    ),
    (
        "MPM",
        "Group",
        "Point group name of the source cloud, or a point index range such as 0-99, to simulate. Particles outside the group stay still.",
    ),
    (
        "MPM",
        "Substeps",
        "Minimum solver substeps per frame. The CFL rule raises it when the elastic wave would otherwise cross more than CFL cells in one step.",
    ),
    (
        "MPM",
        "CFL",
        "Courant number limiting the wave travel per substep, 0.05 to 2. At the 32 substep cap the modulus is scaled down and reported as mpm_stiffness_scale.",
    ),
    (
        "MPM",
        "Floor",
        "Floor height in metres. A Collision Ground payload on input 2 overrides this height and the floor friction.",
    ),
    (
        "MPM",
        "Start frame",
        "First simulated frame; frame 1 is the rest block or source.",
    ),
    (
        "MPM",
        "End frame",
        "Last simulated frame the Frame parameter clamps to.",
    ),
    (
        "MPM",
        "FPS",
        "Frames per second used for the frame time step.",
    ),
    (
        "MPM",
        "Seed",
        "Deterministic random seed for the jitter of the default block and the mesh sampling.",
    ),
    (
        "MPM",
        "Manual Time",
        "Hold Frame at its parameter value instead of following the playbar.",
    ),
    (
        "FEM",
        "Frame",
        "Target frame to solve to. The solver always starts from Start frame and steps forward.",
    ),
    (
        "FEM",
        "Material",
        "Display material: Jelly (rose), Rubber (charcoal) or Soft (pale blue). The physics comes from the parameters and the Jelly, Rubber and Soft presets.",
    ),
    (
        "FEM",
        "Resolution",
        "Tetrahedra per axis of the surface bounding box, 2 to 10. Higher values give a finer lattice and more accurate deformation.",
    ),
    (
        "FEM",
        "Gravity",
        "Vertical acceleration in metres per second squared, negative downward.",
    ),
    (
        "FEM",
        "Young's modulus",
        "Young's modulus in pascals, 100 to 200000. Higher values make the body stiffer and raise the elastic wave speed.",
    ),
    (
        "FEM",
        "Poisson ratio",
        "Poisson ratio, 0 to 0.49. Near 0.5 the material is nearly incompressible.",
    ),
    (
        "FEM",
        "Density",
        "Density in kilograms per cubic metre; total mass is density times the tetrahedral volume.",
    ),
    (
        "FEM",
        "Damping",
        "Velocity damping per second, 0 to 1. Higher values settle the body sooner after impact.",
    ),
    (
        "FEM",
        "Plasticity",
        "Yield strain limit, 0 to 0.5. When a singular value of the elastic deformation leaves 1 - Plasticity .. 1 + Plasticity, the excess becomes plastic deformation and stays after unloading.",
    ),
    (
        "FEM",
        "Friction",
        "Contact friction with the floor and static colliders.",
    ),
    (
        "FEM",
        "Floor",
        "Floor height in metres. A Collision Ground payload on input 2 overrides this height and the floor friction.",
    ),
    (
        "FEM",
        "Pin group",
        "Point group name on the input surface whose points stay fixed at rest. The tetrahedron nodes those points are embedded in are pinned.",
    ),
    (
        "FEM",
        "Substeps",
        "Minimum solver substeps per frame. The CFL rule raises it from the elastic wave speed and shortest rest edge.",
    ),
    (
        "FEM",
        "CFL",
        "Courant number limiting the wave travel per substep, 0.05 to 2. At the 32 substep cap the modulus is scaled down and reported as fem_stiffness_scale.",
    ),
    (
        "FEM",
        "Start frame",
        "First simulated frame; frame 1 is the rest surface.",
    ),
    (
        "FEM",
        "End frame",
        "Last simulated frame the Frame parameter clamps to.",
    ),
    (
        "FEM",
        "FPS",
        "Frames per second used for the frame time step.",
    ),
    (
        "FEM",
        "Manual Time",
        "Hold Frame at its parameter value instead of following the playbar.",
    ),
    (
        "VDB from Polygons",
        "Class",
        "Grid class: Level Set stores a signed distance in a narrow band with negative values inside; Fog Volume stores a density that is solid inside the surface and falls off outside.",
    ),
    (
        "VDB from Polygons",
        "Grid name",
        "Name of the output grid, stored in the VDB metadata and used by VDB Combine, Convert VDB and the VEX volume functions.",
    ),
    (
        "VDB from Polygons",
        "Voxel size",
        "World size of one voxel in metres; smaller values resolve finer surface detail and cost more memory and time.",
    ),
    (
        "VDB from Polygons",
        "Band voxels",
        "Half width of the active narrow band in voxels; voxels further inside than this become an inactive interior tile.",
    ),
    (
        "VDB from Polygons",
        "Falloff",
        "Width of the fog density falloff outside the surface, in voxels.",
    ),
    (
        "VDB from Polygons",
        "Point radius",
        "Radius of the sphere placed at each input point when the input has no polygons; zero uses two voxels.",
    ),
    (
        "VDB Combine",
        "Operation",
        "Union takes the minimum of level sets (or the larger density), Intersection the maximum, Difference subtracts input 2 from input 1, Sum adds values and Max takes the largest value.",
    ),
    (
        "VDB Smooth",
        "Iterations",
        "Number of averaging passes over the neighbourhood of every active voxel.",
    ),
    (
        "VDB Smooth",
        "Strength",
        "How much of each filtered value replaces the original, from 0.05 to 1.",
    ),
    (
        "VDB Resample",
        "Voxel size",
        "New voxel size in world units; the grid is rebuilt by trilinear sampling at the new resolution.",
    ),
    (
        "VDB Activate",
        "Mode",
        "Level Set Interior fills the inside of a level set with active -background voxels; Bounding Box activates every voxel inside the box.",
    ),
    (
        "VDB Activate",
        "Box center",
        "World-space centre of the activation box in Bounding Box mode.",
    ),
    (
        "VDB Activate",
        "Box size",
        "World-space extents of the activation box in Bounding Box mode.",
    ),
    (
        "Convert VDB",
        "Mode",
        "VDB to Polygons meshes a grid at the iso value; Polygons to VDB builds a level set or fog grid from the input mesh or points.",
    ),
    (
        "Convert VDB",
        "Grid name",
        "Which grid to mesh in VDB to Polygons mode, or the name of the new grid in Polygons to VDB mode.",
    ),
    (
        "Metaballs",
        "Kernel",
        "Falloff shape of each element: Wyvill 6-4-3, Blinn (1 - x^2)^3, Quadratic (1 - x^2)^2 or Inverse distance; all fall to zero at the element support edge.",
    ),
    (
        "Metaballs",
        "Threshold",
        "Iso value of the surface. The solid is where the summed field is at or above this value; a higher threshold shrinks every blob and separates shapes earlier.",
    ),
    (
        "Metaballs",
        "Resolution",
        "Number of marching cube cells along the longest axis of the field bounds, from 8 to 128. Higher values resolve finer detail and cost more time and memory.",
    ),
    (
        "Metaballs",
        "Radius scale",
        "Multiplies the radius or support of every element. Sphere and capsule radii scale directly; plane and box falloff reach scales with it too.",
    ),
    (
        "Metaballs",
        "Weight",
        "Multiplies every element weight. Negative values subtract the whole field; the per-element weight attribute (default 1) multiplies this value.",
    ),
    (
        "Metaballs",
        "Padding",
        "Extra empty space around the field bounds as a fraction of the field extent. At least two voxels are always added so the iso-surface closes inside the grid.",
    ),
    (
        "Point Cloud",
        "Count",
        "Number of points to generate, or the maximum number of points kept when an input geometry is connected.",
    ),
    (
        "Point Cloud",
        "Shape",
        "Generated cloud shape: Sphere fills a ball of Radius, Box fills a cube of side 2 * Radius, Grid lays out a cubic lattice and rounds Count to the nearest cube.",
    ),
    (
        "Point Cloud",
        "Point size",
        "Point radius written as pscale on every generated point; ignored when an input geometry is connected.",
    ),
    (
        "Point Cloud",
        "Colour",
        "Point colour: Uniform uses the default light blue, Height maps the point height through the blue-to-orange ramp, Random picks a seeded ramp colour.",
    ),
    (
        "Point Cloud Filter",
        "Density",
        "Fraction of points kept by a seeded uniform random test: 1 keeps every point, 0 keeps none.",
    ),
    (
        "Point Cloud Filter",
        "Min neighbours",
        "Minimum number of other points within Radius for a point to be kept; 0 turns the lower bound off.",
    ),
    (
        "Point Cloud Filter",
        "Max neighbours",
        "Maximum number of other points within Radius for a point to be kept; 0 turns the upper bound off, so isolated outliers can be removed with Min neighbours instead.",
    ),
    (
        "Point Cloud Merge",
        "Inputs",
        "Number of input connectors to merge, from 2 to 8.",
    ),
    (
        "Point Cloud to Points",
        "Add ID",
        "Write a 0-based id integer attribute on the output points.",
    ),
    (
        "Attribute from Point Cloud",
        "Attributes",
        "Comma or space separated attribute names to sample from input 2. An empty list or * transfers every column: Cd, N, pscale, float, vector, int and string attributes.",
    ),
    (
        "Attribute from Point Cloud",
        "Transfer",
        "Nearest copies the closest source point's value. Weighted Average blends every source point within Radius, weighted by (1 - distance / Radius) raised to Falloff, using at most Max points.",
    ),
    (
        "Attribute from Point Cloud",
        "Falloff",
        "Exponent applied to the radial weight (1 - distance / Radius) for Weighted Average: 1 is linear, 2 is smooth, larger values favour the nearest points.",
    ),
    (
        "Attribute from Point Cloud",
        "Max points",
        "Largest number of source points blended for one target point in Weighted Average mode.",
    ),
    // Hair Grow
    (
        "Hair Grow",
        "Density",
        "Guides per unit area of the input triangles. The guide count is surface area times density, clamped to 1 to 20,000.",
    ),
    (
        "Hair Grow",
        "Segments",
        "Number of segments along each guide: Segments + 1 points per strand, from 2 to 64.",
    ),
    (
        "Hair Grow",
        "Length",
        "Average guide length in world units; each guide varies around it by Length variance.",
    ),
    (
        "Hair Grow",
        "Length variance",
        "Fraction of the length each guide may vary up or down, 0 for equal lengths and 0.9 for the widest spread.",
    ),
    (
        "Hair Grow",
        "Width",
        "Strand width at the root, written to the width attribute and used for ribbon display and clump falloff.",
    ),
    (
        "Hair Grow",
        "Tip width",
        "Strand width at the tip; width tapers linearly from Width at the root to this value at the tip.",
    ),
    (
        "Hair Grow",
        "Lift",
        "How far the strand rises along the surface normal; 1 is a straight strand at Length, 0 lays it flat.",
    ),
    (
        "Hair Grow",
        "Droop",
        "How strongly gravity bends the guide toward -Y along its length; 0 leaves the strands straight.",
    ),
    (
        "Hair Grow",
        "Seed",
        "Random seed for root placement, length variation and bow direction; the same seed gives the same groom.",
    ),
    // Hair Comb
    (
        "Hair Comb",
        "Direction",
        "Direction the guides bend toward, normalised before use; a zero vector leaves every guide unchanged.",
    ),
    (
        "Hair Comb",
        "Strength",
        "Tip bend angle in degrees. Each station turns the rest of the guide toward Direction so segment lengths are kept.",
    ),
    (
        "Hair Comb",
        "Falloff",
        "Root-to-tip ramp exponent: 1 ramps evenly, higher values keep the lower strand straight and bend the tip more.",
    ),
    (
        "Hair Comb",
        "Mask",
        "Name of a float point attribute (read at each guide root, 0 to 1) that scales the effect; leave empty for full effect.",
    ),
    (
        "Hair Comb",
        "Group",
        "Point group of guides to comb; a guide is affected when any of its points is in the group. Empty means all guides.",
    ),
    // Hair Brush
    (
        "Hair Brush",
        "Mode",
        "Push moves points away from the brush centre, Pull moves them toward it, Smooth averages each point with its two neighbours along the guide.",
    ),
    (
        "Hair Brush",
        "Radius",
        "Radius of the brush sphere in world units; points farther from Center than this are not touched.",
    ),
    (
        "Hair Brush",
        "Center",
        "Centre of the brush sphere in object space.",
    ),
    (
        "Hair Brush",
        "Mask",
        "Name of a float point attribute at each guide root (0 to 1) that scales the brush effect; leave empty for full effect.",
    ),
    // Hair Clump
    (
        "Hair Clump",
        "Clumps",
        "Number of clump centres spread over the guide roots by farthest point sampling; each guide is pulled toward its nearest centre.",
    ),
    (
        "Hair Clump",
        "Strength",
        "How far each guide moves toward its clump target at the tip, 0 to 1.",
    ),
    (
        "Hair Clump",
        "Falloff",
        "Root-to-tip ramp exponent of the clump pull; roots stay pinned and the tips move the most.",
    ),
    (
        "Hair Clump",
        "Shape",
        "0 pulls toward a straight cone from the guide root to the clump tip, 1 follows the clump guide's own curve, values between blend the two.",
    ),
    // Hair Frizz
    (
        "Hair Frizz",
        "Amplitude",
        "Maximum noise displacement at the tip in world units; roots do not move.",
    ),
    (
        "Hair Frizz",
        "Frequency",
        "Spatial frequency of the Perlin noise; higher values give tighter curls.",
    ),
    (
        "Hair Frizz",
        "Seed",
        "Random seed for the frizz noise; the same seed gives the same curls.",
    ),
    // Hair Width
    (
        "Hair Width",
        "Width",
        "Root strand width written to the width attribute of the selected guides.",
    ),
    (
        "Hair Width",
        "Tip width",
        "Tip strand width; the width attribute tapers linearly from Width at the root to this value at the tip.",
    ),
    // Hair Interpolation
    (
        "Hair Interpolation",
        "Hair count",
        "Total strand count after interpolation, including the input guides; extra strands are added until this count is reached.",
    ),
    (
        "Hair Interpolation",
        "Mask",
        "Name of a float point attribute at each guide root that scales that guide's influence as an interpolation source; leave empty for equal influence.",
    ),
    // Hair Cache
    (
        "Hair Cache",
        "Mode",
        "Save writes the input guides and strands to the cache file and passes them through; Load replaces the output with the saved cache.",
    ),
    (
        "Hair Cache",
        "File",
        "Groom cache file path. The desktop build reads and writes this file; the browser build keeps caches in memory for the session.",
    ),
    // Curve/Surface Query
    (
        "Curve/Surface Query",
        "Mode",
        "Which query to run: Closest Point, Curve/Curve Intersect, Curve/Surface Intersect, Arc Length, Carve by Length, Frames, Curvature or Evaluate (point at UV or parameter).",
    ),
    (
        "Curve/Surface Query",
        "Position",
        "Query position for Closest Point when input 2 is not connected; a point on the curve, surface or second input takes priority when connected.",
    ),
    (
        "Curve/Surface Query",
        "Start",
        "Start distance along each curve for Carve by Length, measured as real arc length in world units from the curve start.",
    ),
    (
        "Curve/Surface Query",
        "End",
        "End distance along each curve for Carve by Length, measured as real arc length in world units; values past the curve end clamp to the whole curve.",
    ),
    (
        "Curve/Surface Query",
        "Up",
        "Reference up vector that seeds the first frame normal perpendicular to the tangent; later frames turn with the curve without flipping.",
    ),
    (
        "Curve/Surface Query",
        "Twist",
        "Total twist in degrees applied around the tangent from the root (0) to the tip of each curve, added to the rotation-minimising frame.",
    ),
    (
        "Curve/Surface Query",
        "U",
        "Curve or surface U parameter evaluated by Evaluate, or the U used when input query points carry no u attribute; 0 to 1 along the parametric domain.",
    ),
    (
        "Curve/Surface Query",
        "V",
        "Surface V parameter evaluated by Evaluate, or the V used when input query points carry no v attribute; 0 to 1 along the parametric domain.",
    ),
    (
        "Curve/Surface Query",
        "Samples",
        "Number of frames placed along each curve by Frames, evenly spaced by real arc length from root to tip.",
    ),
    // Attribute Composite
    (
        "Attribute Composite",
        "Operation",
        "How the two attributes combine: Add, Subtract, Multiply, Max, Min, Average, Replace (B onto A), Missing Only (fill rows where A is absent from B) or Compose XYZ (three scalars of input 1 to one vector).",
    ),
    (
        "Attribute Composite",
        "Attribute A",
        "Attribute name on input 1; float, int and vector columns are supported and the output keeps the promoted numeric type.",
    ),
    (
        "Attribute Composite",
        "Attribute B",
        "Attribute name on input 2 (or on input 1 for Compose XYZ); rows past the end of the column and missing columns use Default B.",
    ),
    (
        "Attribute Composite",
        "Attribute C",
        "Third scalar attribute on input 1 used by Compose XYZ as the Z component; missing values use zero.",
    ),
    (
        "Attribute Composite",
        "Output",
        "Name of the written attribute column; empty keeps Attribute A.",
    ),
    (
        "Attribute Composite",
        "Class",
        "Class that holds the attributes and receives the result: Point, Primitive, Detail or Vertex.",
    ),
    (
        "Attribute Composite",
        "Default A",
        "Value used for every row of Attribute A when input 1 has no such column, or for rows past the end of the column.",
    ),
    (
        "Attribute Composite",
        "Default B",
        "Value used for every row of Attribute B when input 2 has no such column, for rows past its end, and as the fallback of Missing Only.",
    ),
    // Attribute Fade
    (
        "Attribute Fade",
        "Target",
        "Where the attribute fades toward: Constant (the Constant or Constant vector value) or Second Attribute (the named column of input 2, or of input 1 when input 2 is not connected).",
    ),
    (
        "Attribute Fade",
        "Constant",
        "Target value for float and int attributes; vector attributes fade toward Constant vector instead.",
    ),
    (
        "Attribute Fade",
        "Constant vector",
        "Target vector for vector attributes when Target is Constant.",
    ),
    (
        "Attribute Fade",
        "Second attribute",
        "Column to blend toward when Target is Second Attribute; a missing column warns and fades toward the constant instead.",
    ),
    (
        "Attribute Fade",
        "Falloff",
        "Distance measure that drives the blend: Along Axis uses the point position on Axis and From Point uses the distance from Point.",
    ),
    (
        "Attribute Fade",
        "Point",
        "Origin used by the From Point falloff; the fade progress is the distance from this point between Start and End.",
    ),
    (
        "Attribute Fade",
        "Start",
        "Distance or axis coordinate where the fade starts (ramp t = 0, the attribute keeps its value).",
    ),
    (
        "Attribute Fade",
        "End",
        "Distance or axis coordinate where the fade ends (ramp t = 1, the attribute reaches the target by the ramp value).",
    ),
    (
        "Attribute Fade",
        "Output",
        "Name of the faded attribute column; empty overwrites the source attribute.",
    ),
    // Attribute Transfer
    (
        "Attribute Transfer",
        "Mode",
        "How the source is sampled: Nearest Point, Nearest Surface (barycentric), By Distance (weighted falloff), By UV (interpolated in UV space) or By Parameter (interpolated in U/V surface parameter space).",
    ),
    (
        "Attribute Transfer",
        "UV attribute",
        "Name of the vector UV attribute matched on input 1 when Mode is By UV; the source uses Source UV attribute when set.",
    ),
    (
        "Attribute Transfer",
        "U attribute",
        "Name of the float U parameter attribute on both inputs when Mode is By Parameter, as written by the NURBS and Bezier surface tessellator.",
    ),
    (
        "Attribute Transfer",
        "V attribute",
        "Name of the float V parameter attribute on both inputs when Mode is By Parameter, as written by the NURBS and Bezier surface tessellator.",
    ),
    (
        "Attribute Transfer",
        "Source UV attribute",
        "UV attribute name on input 2 when Mode is By UV; empty uses the same name as UV attribute.",
    ),
    // Attribute Transfer by UV
    (
        "Attribute Transfer by UV",
        "UV",
        "Name of the vector UV attribute on input 1 matched against the source polygons' UV coordinates.",
    ),
    (
        "Attribute Transfer by UV",
        "Target attribute",
        "Name written on input 1; empty keeps the source attribute name.",
    ),
    (
        "Attribute Transfer by UV",
        "Source UV",
        "UV attribute name on input 2 when it differs from the target UV attribute; empty uses the same name.",
    ),
    // Attribute Frame Offset
    (
        "Attribute Frame Offset",
        "Attribute",
        "Attribute to copy from the offset frame; empty copies every attribute column of the chosen class.",
    ),
    (
        "Attribute Frame Offset",
        "Offset",
        "Frames added to the current frame to find the upstream frame; negative values read earlier frames and positive values read later frames.",
    ),
    (
        "Attribute Frame Offset",
        "Clamp",
        "Clamp the offset frame to the Start to End range before cooking the upstream input.",
    ),
    (
        "Attribute Frame Offset",
        "Start",
        "First frame of the clamp range used when Clamp is on.",
    ),
    (
        "Attribute Frame Offset",
        "End",
        "Last frame of the clamp range used when Clamp is on.",
    ),
    (
        "Attribute Frame Offset",
        "Output",
        "Name written for the copied attribute; empty keeps the source attribute name.",
    ),
];

const PARAM_HELP: &[(&str, &str)] = &[
    (
        "Tolerance",
        "Chord deviation limit for adaptive tessellation; smaller values follow the curve or surface more closely with more polygons and a larger tessellation cost.",
    ),
    (
        "Weights",
        "Optional rational weights: one number, or one positive number per control point in row-major order separated by commas or semicolons. Leave empty for unit weights.",
    ),
    (
        "Points",
        "Control points as x, y, z triples separated by semicolons. Connected input points replace this text when at least two points are connected.",
    ),
    (
        "Order U",
        "NURBS order in U: 2 gives degree 1 (linear), 3 gives degree 2, 4 gives degree 3 (cubic); clamped to the U control point count minus one.",
    ),
    (
        "Order V",
        "NURBS order in V: 2 gives degree 1 (linear), 3 gives degree 2, 4 gives degree 3 (cubic); clamped to the V control point count minus one.",
    ),
    (
        "Closed U",
        "Close the surface in U as a periodic ring with C(degree minus one) continuity across the seam.",
    ),
    (
        "Closed V",
        "Close the surface in V as a periodic ring with C(degree minus one) continuity across the seam.",
    ),
    (
        "Degree",
        "Polynomial degree of every Bezier span or NURBS skin direction: 1 linear, 2 quadratic or 3 cubic.",
    ),
    (
        "Degree U",
        "Polynomial degree along U of every Bezier span: 1 linear, 2 quadratic or 3 cubic.",
    ),
    (
        "Degree V",
        "Polynomial degree along V of every Bezier span: 1 linear, 2 quadratic or 3 cubic.",
    ),
    (
        "Axis",
        "Axis of revolution: X, Y or Z. Profile points rotate around this axis at constant distance from it.",
    ),
    (
        "AOV Output",
        "Write AOVs as named EXR layers in one beauty file, or as separate files per AOV.",
    ),
    (
        "AOVs",
        "Space separated AOV names to write beside the beauty pass, for example normal depth object_id.",
    ),
    ("Add", "Value added after scaling."),
    (
        "Age",
        "Particle age in seconds used by the source at the current frame.",
    ),
    (
        "Age group",
        "Point group that receives particles older than the age limit.",
    ),
    ("Agents", "Number of crowd agents to simulate."),
    (
        "Align",
        "Alignment of the generated text relative to its origin.",
    ),
    (
        "Align to normal",
        "Rotate each copy so its Y axis follows the target point normal.",
    ),
    ("Amplitude", "Peak height of the displacement or noise."),
    ("Angle", "Rotation or bend angle in degrees."),
    (
        "Angle max",
        "Largest dihedral angle in degrees to bevel or cusp.",
    ),
    (
        "Angle min",
        "Smallest dihedral angle in degrees to bevel or cusp.",
    ),
    (
        "Angles",
        "Euler rotation angles in degrees around the X, Y and Z axes.",
    ),
    (
        "Area height",
        "Depth of the rectangular emission area along Z.",
    ),
    (
        "Area shape",
        "Shape of the emitter area: rectangle, disc or sphere surface.",
    ),
    (
        "Area width",
        "Width of the rectangular emission area along X.",
    ),
    (
        "Attractor falloff",
        "Distance over which an attractor force fades out.",
    ),
    ("Attractor group", "Only attract particles in this group."),
    (
        "Attractor kill radius",
        "Particles closer than this radius to the attractor are removed.",
    ),
    (
        "Attractor strength",
        "Strength of the pull toward the attractor point.",
    ),
    (
        "Attribute",
        "Name of the attribute the operator reads or writes.",
    ),
    (
        "Auto range",
        "Remap values using the attribute minimum and maximum instead of the typed range.",
    ),
    (
        "Axis",
        "Axis that the operation is aligned to or rotates around.",
    ),
    ("Bend", "Total bend angle in degrees."),
    ("Bias", "Offset applied after the gain multiplier."),
    (
        "Birth",
        "Frame at which the source starts emitting particles.",
    ),
    (
        "Birth from",
        "Where new particles are born: an emitter shape or previously emitted points.",
    ),
    (
        "Birth group",
        "Point group assigned to newly born particles.",
    ),
    (
        "Birth life",
        "Lifetime in seconds given to newly born particles.",
    ),
    ("Birth rate", "Number of particles emitted per second."),
    (
        "Bitangent",
        "Name of the vector attribute that receives the bitangent.",
    ),
    ("Blend", "Blend weight between the two inputs, from 0 to 1."),
    (
        "Blob radius",
        "Radius of the blobby influence around each fluid particle.",
    ),
    (
        "Bond radius",
        "Distance within which neighbouring pieces are bonded by glue.",
    ),
    ("Bones", "Number of bones in the generated rig chain."),
    (
        "Bounce",
        "Restitution used when particles bounce off colliders.",
    ),
    (
        "Bounces",
        "Maximum number of light bounces in the path tracer.",
    ),
    ("Bounds max", "Upper corner of the box volume."),
    ("Bounds min", "Lower corner of the box volume."),
    (
        "Box size",
        "Width, height and depth of the box or emitter volume.",
    ),
    (
        "Break impulse",
        "Impulse above which a glue or constraint bond breaks.",
    ),
    (
        "Breaking distance",
        "Stretch distance above which a glue bond breaks.",
    ),
    (
        "Breaking impulse",
        "Impulse threshold above which a constraint breaks.",
    ),
    (
        "Brush radius",
        "Radius of influence of the sculpt or paint brush.",
    ),
    (
        "Buoyancy",
        "Upward force per unit of heating or density in the smoke solver.",
    ),
    (
        "CHOP graph",
        "Serialized channel operator graph cooked by this CHOP Network.",
    ),
    (
        "CVEX function",
        "Name of the entry function the CVEX program calls; empty runs the top level statements.",
    ),
    (
        "Cache directory",
        "Folder where the per-frame cache files are written and read.",
    ),
    (
        "Cache path",
        "Folder where the per-frame cache files are written and read.",
    ),
    ("Camera FOV", "Horizontal field of view in degrees."),
    ("Camera position", "World position of the camera."),
    ("Camera target", "World point the camera looks at."),
    ("Cap", "Close the open ends with cap faces."),
    (
        "Caps",
        "Add cap faces at the ends of the generated tube or cone.",
    ),
    ("Center", "Centre point of the sphere, box or falloff."),
    (
        "Check normals",
        "Validate and fix face normals before running the operation.",
    ),
    (
        "Choppiness",
        "Amount of high-frequency noise added to the wave.",
    ),
    ("Clamp max", "Upper limit applied to the result."),
    ("Clamp min", "Lower limit applied to the result."),
    (
        "Class",
        "Element class the operator works on: Point, Primitive, Detail or Vertex.",
    ),
    (
        "Close",
        "Join the first and last points into a closed loop.",
    ),
    ("Closed", "Whether the curve or polygon is closed."),
    (
        "Clump",
        "Pull guides toward their clump neighbour at the tips.",
    ),
    (
        "Clustering",
        "Group nearby fracture cells into larger pieces.",
    ),
    ("Collide", "Resolve contacts with collider geometry."),
    ("Collider center", "Centre of the spherical collider."),
    ("Collider radius", "Radius of the spherical collider."),
    ("Collision", "Enable collision handling in the solver."),
    (
        "Collision ground",
        "Ground plane height used for collisions.",
    ),
    (
        "Collision group",
        "Only collide with geometry in this group.",
    ),
    (
        "Collision mode",
        "How collisions are detected: sphere, box or mesh surface.",
    ),
    (
        "Color",
        "Colour value applied to the attribute or geometry.",
    ),
    ("Color A", "Colour at the start of the gradient."),
    ("Color B", "Colour at the end of the gradient."),
    (
        "Color by piece",
        "Colour each fractured piece with its own seeded colour.",
    ),
    ("Color group", "Group of points to colour."),
    (
        "Color mode",
        "Write a constant colour or a gradient along an axis.",
    ),
    ("Color pieces", "Give every piece a different colour."),
    (
        "Colour",
        "Constant colour written to the visualisation or attribute.",
    ),
    ("Columns", "Number of columns in the generated grid."),
    (
        "Cone angle",
        "Half angle of the spot light cone in degrees.",
    ),
    (
        "Constraint type",
        "Constraint to write: Pin, Hinge, Spring, Glue or Soft.",
    ),
    (
        "Container",
        "Container shape or boundary that holds the simulation.",
    ),
    (
        "Container size",
        "Width, height and depth of the simulation container.",
    ),
    ("Context", "Execution context for the script."),
    ("Copies", "Number of copies generated in a line."),
    ("Count", "Number of elements to generate or scatter."),
    (
        "Crease edge group",
        "Edge group whose edges are creased at full weight.",
    ),
    (
        "Curvature",
        "Strength of the curvature response in the operation.",
    ),
    ("Cut seam", "Split the mesh along seams before relaxing."),
    (
        "Cuts",
        "Number of cuts made on each selected edge or primitive.",
    ),
    (
        "Damping",
        "Rate at which velocity or oscillation dies down.",
    ),
    (
        "Delete Non Selected",
        "Remove everything that is not selected instead of the selection.",
    ),
    (
        "Delete Sources",
        "Remove the source attributes after combining them.",
    ),
    (
        "Delete unused points",
        "Remove points left without any primitive after the edit.",
    ),
    (
        "Density mask",
        "Attribute used to scale deposit or erosion where it is high.",
    ),
    (
        "Deposit rate",
        "Fraction of carried sediment dropped when water slows down.",
    ),
    ("Depth", "Depth of the generated shape or colour ramp."),
    (
        "Descending",
        "Sort from largest to smallest instead of ascending.",
    ),
    (
        "Destination",
        "Name of the attribute or group written by the operation.",
    ),
    (
        "Detail Attributes",
        "Space separated detail attributes to copy or operate on.",
    ),
    (
        "Direction",
        "Vector direction used by the deformation or projection.",
    ),
    (
        "Displacement",
        "Amount of displacement applied along the normal.",
    ),
    (
        "Displacement Scale",
        "Scale of the displacement shader effect.",
    ),
    (
        "Displacement VEXpression",
        "VEX snippet for the displacement shader.",
    ),
    (
        "Display",
        "Viewport preview mode for the generated data, such as Slice or Box.",
    ),
    (
        "Dissipation",
        "Rate at which smoke density fades over time.",
    ),
    ("Distance", "Distance used by the falloff, offset or weld."),
    (
        "Divisions",
        "Number of divisions along each axis or segment.",
    ),
    ("Drag", "Air drag that slows particles down each step."),
    (
        "EXR Precision",
        "Bit depth of the EXR output: 16-bit half or 32-bit float.",
    ),
    (
        "Edge",
        "Edge selection or edge length used by the operation.",
    ),
    ("Elastic", "Elastic response of the solver or constraint."),
    (
        "Elasticity",
        "How strongly the body springs back to its rest shape.",
    ),
    (
        "Emit mode",
        "How particles are emitted: continuously, in a burst or on a frame range.",
    ),
    ("Emit speed", "Initial speed of emitted particles."),
    (
        "Emit velocity",
        "Initial velocity vector given to emitted particles.",
    ),
    ("End", "End of the range."),
    ("End Frame", "Last frame of the render or simulation range."),
    ("End frame", "Last frame of the range."),
    (
        "End scale",
        "Scale at the end of the taper or copy sequence.",
    ),
    (
        "Env intensity",
        "Brightness multiplier for the environment map.",
    ),
    (
        "Env map",
        "Path to an .hdr or .exr equirectangular environment map.",
    ),
    (
        "Env rotation",
        "Rotation of the environment map in degrees around Y.",
    ),
    (
        "Env tint",
        "Colour tint multiplied into the environment light.",
    ),
    ("Erode rate", "How quickly terrain erodes per step."),
    (
        "Evaporation",
        "Rate at which water evaporates during erosion.",
    ),
    (
        "Exclude",
        "Remove elements whose names match this list from the selection.",
    ),
    (
        "Exponent",
        "Power applied to the profile or superquadric shape.",
    ),
    ("Extrude", "Extrusion distance along the face normal."),
    (
        "F-stop",
        "Lens aperture; smaller values give shallower depth of field.",
    ),
    ("FPS", "Playback frame rate used for time conversion."),
    ("Faces", "Faces or primitives selected for the operation."),
    (
        "Falloff",
        "How influence decreases with distance from the centre.",
    ),
    ("Far", "Far clipping distance of the camera."),
    ("Field", "Name of the volume field to read or write."),
    ("File", "Path to the input or output file."),
    ("Fill", "Value written into the attribute."),
    (
        "First",
        "First element or first input used by the operation.",
    ),
    ("Fix", "Apply the repairs instead of only reporting them."),
    ("Fix winding", "Reverse faces whose normals point inward."),
    (
        "Flip Alternate",
        "Reverse every second strip when bridging curves.",
    ),
    ("Floor", "Height of the floor plane."),
    ("Focal length", "Lens focal length in millimetres."),
    (
        "Focus distance",
        "Distance from the camera to the focal plane.",
    ),
    (
        "Follow Edges",
        "Constrain the operation to follow mesh edges.",
    ),
    (
        "Force",
        "Force vector or strength applied to the simulation.",
    ),
    (
        "Force group",
        "Only apply the force to objects or points in this group.",
    ),
    ("Format", "Output file format: PNG, EXR or JPG."),
    ("Frame", "Frame number used for the cook, cache or render."),
    ("Frame Step", "Number of frames between rendered frames."),
    ("Frequency", "Spatial frequency of the noise or wave."),
    ("Friction", "Surface friction at contacts."),
    ("Frizz", "Amount of random frizz added to hair guides."),
    (
        "From",
        "Source name, class or value the operation starts from.",
    ),
    (
        "From Class",
        "Class the source group or attribute belongs to.",
    ),
    (
        "From class",
        "Class the source group or attribute belongs to.",
    ),
    ("From max", "Upper bound of the input range."),
    ("From min", "Lower bound of the input range."),
    ("Front group", "Group assigned to the extruded front faces."),
    (
        "Front rotate",
        "Rotation in degrees applied to extruded front faces.",
    ),
    ("Front scale", "Scale applied to extruded front faces."),
    ("Front translate", "Offset applied to extruded front faces."),
    ("Gain", "Multiplier applied before the bias offset."),
    (
        "Goal",
        "Target rest distance or goal value for the constraint.",
    ),
    (
        "Gradient axis",
        "Axis along which the colour gradient runs.",
    ),
    ("Gravity", "Gravity vector applied to the simulation."),
    (
        "Gravity force",
        "Strength of gravity along the chosen axis.",
    ),
    ("Ground", "Height of the ground plane collider."),
    ("Ground height", "Height of the collision ground plane."),
    (
        "Group",
        "Group name or pattern that limits which elements are affected; empty means all elements.",
    ),
    (
        "Group A",
        "First group used by the combine or boolean operation.",
    ),
    (
        "Group B",
        "Second group used by the combine or boolean operation.",
    ),
    ("Group from", "Source group name."),
    ("Group prefix", "Prefix added to generated group names."),
    ("Group to", "Destination group name."),
    ("Guides", "Number of hair guide curves to generate."),
    (
        "Hard corners",
        "Keep sharp corners sharp instead of rounding them.",
    ),
    ("Height", "Height of the generated shape or noise range."),
    (
        "Height scale",
        "Vertical scale applied to the heightfield or wave.",
    ),
    ("Hinge axis", "Axis the hinge rotates around."),
    (
        "Impact bias",
        "Bias fracture cell placement toward the impact point.",
    ),
    (
        "Impact point",
        "World position where the impact hits the mesh.",
    ),
    (
        "Impact radius",
        "Radius around the impact point that is affected.",
    ),
    (
        "Include",
        "Restrict the selection to elements whose names match this list.",
    ),
    ("Index", "Zero-based index selecting the element or input."),
    (
        "Inertia",
        "Resistance of particles or bodies to changes in velocity.",
    ),
    (
        "Input Max",
        "Upper bound of the input range before remapping.",
    ),
    (
        "Input Min",
        "Lower bound of the input range before remapping.",
    ),
    (
        "Input attribute",
        "Name of the attribute copied from the input.",
    ),
    ("Inputs", "Number of input connectors exposed by the node."),
    (
        "Inset",
        "Inset distance applied to each face before extrusion.",
    ),
    (
        "Integrate",
        "Integrate forces into velocity and position over time.",
    ),
    (
        "Intensity",
        "Brightness multiplier for the light or visualisation.",
    ),
    (
        "Intensity units",
        "Physical units used for the light intensity, such as unitless or lumens.",
    ),
    ("Invert", "Swap what is kept and what is removed."),
    (
        "Iso Value",
        "Field value at which the isosurface is extracted.",
    ),
    (
        "Iterate",
        "What the loop iterates over: points, primitives, connected pieces, iterations or feedback steps.",
    ),
    ("Iterations", "Number of repeated passes or iterations."),
    ("Jitter", "Random variation applied to positions or values."),
    (
        "Keep Curves",
        "Keep the original curves beside the generated surface.",
    ),
    (
        "Keep Original",
        "Keep the unmodified input geometry beside the result.",
    ),
    (
        "Keep inside",
        "Keep geometry inside the volume instead of outside.",
    ),
    (
        "Keep original",
        "Keep the unmodified input geometry beside the result.",
    ),
    (
        "Keep positive side",
        "Keep the side of the plane where the axis is positive.",
    ),
    (
        "Kill at end of life",
        "Remove particles once their life reaches zero.",
    ),
    (
        "Kill expression",
        "VEX expression evaluated per particle; a non-zero result removes the particle.",
    ),
    ("Kill group", "Only remove particles in this group."),
    (
        "Kill mode",
        "How particles are removed: by group, by life or by expression.",
    ),
    (
        "LOP graph",
        "Serialized USD stage graph cooked by this LOP Network.",
    ),
    ("Lacunarity", "Frequency multiplier between noise octaves."),
    ("Last", "Last element or last input used by the operation."),
    ("Length", "Length of the generated line, curve or segment."),
    ("Life variance", "Random variation in particle lifetime."),
    (
        "Lifetime",
        "Lifetime of a particle or constraint in seconds.",
    ),
    ("Lifetime rate", "Rate at which lifetime decreases."),
    (
        "Light Shader",
        "Shading mode for the light: built-in light or a VEX light shader.",
    ),
    (
        "Limit angle",
        "Dihedral angle limit in degrees above which edges are beveled.",
    ),
    (
        "Manual Time",
        "Use the Time parameter instead of following the timeline.",
    ),
    ("Map", "Image or texture reference used by the operation."),
    (
        "Margin",
        "Empty border kept around packed UV islands or shapes.",
    ),
    ("Mass", "Mass of the particle or rigid body."),
    (
        "Material",
        "Material path or material definition assigned to the geometry.",
    ),
    (
        "Material Type",
        "Which material model the network computes.",
    ),
    ("Material graph", "Serialized material network graph."),
    (
        "Max distance",
        "Maximum distance over which the effect applies.",
    ),
    ("Max height", "Upper height limit of the effect or mask."),
    ("Max mask", "Upper mask limit mapped to full effect."),
    ("Max steps", "Maximum number of solver steps per frame."),
    ("Max substeps", "Maximum number of substeps per frame."),
    ("Maximum", "Largest value used in the range or remap."),
    (
        "Members",
        "Explicit member list or group references used to build the group.",
    ),
    (
        "Merge",
        "Merge the generated result with the existing geometry or outputs.",
    ),
    (
        "Merge Results",
        "Combine every iteration result into one output geometry.",
    ),
    (
        "Merge with input",
        "Keep the input geometry and add the generated result to it.",
    ),
    ("Method", "Algorithm or mode used to compute the result."),
    ("Min area", "Smallest primitive area kept by the cleanup."),
    ("Min height", "Lower height limit of the effect or mask."),
    ("Min mask", "Lower mask limit mapped to zero effect."),
    (
        "Min piece volume",
        "Smallest volume a fractured piece may have before it is merged.",
    ),
    (
        "Min spacing",
        "Minimum distance between scattered points or packed islands.",
    ),
    ("Minimum", "Smallest value used in the range or remap."),
    ("Mode", "Operating mode of the operator."),
    (
        "Motion samples",
        "Number of time samples per frame used for motion blur.",
    ),
    ("Move U", "Shift along the U texture axis."),
    ("Move V", "Shift along the V texture axis."),
    ("Multiply", "Factor multiplied into the value."),
    (
        "Name",
        "Name of the generated attribute, group, field or object.",
    ),
    ("Near", "Near clipping distance of the camera."),
    ("New Name", "Replacement name for the renamed attribute."),
    ("Noise", "Amount of random noise added."),
    ("Noise scale", "Spatial scale of the noise pattern."),
    ("Noise speed", "Speed at which noise changes over time."),
    ("Normal", "Normal vector or normal attribute name."),
    (
        "Normal Source",
        "Where normals are taken from: existing normals or a recomputed source.",
    ),
    ("Number of iterations", "How many times the loop body runs."),
    ("Object name", "Name of the simulation object."),
    (
        "Objects",
        "Paths or wildcard patterns of objects or nodes to reference.",
    ),
    ("Octaves", "Number of noise layers summed together."),
    ("Offset", "Offset added to positions, UVs or values."),
    ("Offset U", "Shift along the U texture axis."),
    ("Offset V", "Shift along the V texture axis."),
    (
        "Operation",
        "Operation applied by the combine or boolean node.",
    ),
    ("Order", "Curve order or sort order used by the operation."),
    (
        "Original Name",
        "Existing attribute name matched before remapping or renaming.",
    ),
    (
        "Orthogonal",
        "Make the frame tangents perpendicular to each other.",
    ),
    (
        "Out of Range",
        "How values outside the input range are handled: Clamp, Repeat or Extrapolate.",
    ),
    ("Output", "Name of the output attribute or output path."),
    (
        "Output Group",
        "Name of the group that receives the result.",
    ),
    ("Output Max", "Upper bound of the output range."),
    ("Output Min", "Lower bound of the output range."),
    ("Overwrite", "Replace existing output files or attributes."),
    (
        "Overwrite Existing",
        "Replace an existing attribute or group with the new value.",
    ),
    (
        "COP graph",
        "Serialized image operator graph cooked by this COP Network.",
    ),
    (
        "POP Attractor",
        "Strength of the attractor force in the POP chain.",
    ),
    (
        "POP Color",
        "Colour applied to particles by the POP colour node.",
    ),
    ("POP Kill", "Removal mode for particles in the POP chain."),
    (
        "POP Replicate",
        "Number of copies each particle spawns in the POP chain.",
    ),
    (
        "POP Source",
        "Birth rate of the particle source in the POP chain.",
    ),
    ("POP Sprite", "Sprite size used by the POP sprite node."),
    (
        "POP color",
        "Colour applied to particles by the POP colour node.",
    ),
    (
        "Pack",
        "Pack the input into packed primitives instead of plain geometry.",
    ),
    (
        "Padding",
        "Extra space kept around baked or packed regions.",
    ),
    ("Palette", "Colour palette used by the visualisation."),
    ("Parent", "Parent object or joint name."),
    ("Particle count", "Total number of particles in the stream."),
    (
        "Particle radius",
        "Radius of each particle used for rendering and collisions.",
    ),
    ("Particles", "Number of particles to simulate."),
    (
        "Path Trace",
        "Use the CPU path tracer instead of the direct renderer.",
    ),
    ("Pattern", "Shape pattern generated on the heightfield."),
    ("Penumbra", "Softness of the spot light edge in degrees."),
    ("Percent", "Target percentage of primitives or edges kept."),
    ("Phase", "Phase offset of the wave or noise."),
    ("Piece count", "Number of fracture pieces to generate."),
    (
        "Output",
        "Merged mesh keeps every piece in one surface primitive; Packed fragments writes one packed prim per piece.",
    ),
    (
        "Cut plane",
        "Restrict the fracture to the positive side of the cut plane; no cell crosses the plane.",
    ),
    (
        "Plane origin",
        "A point on the cut plane. Geometry on the negative side of Plane normal is removed.",
    ),
    (
        "Plane normal",
        "Normal direction of the cut plane; the side the normal points to is kept.",
    ),
    (
        "Interior material",
        "Value written to the shop_materialpath primitive attribute on interior cut faces.",
    ),
    (
        "Repair cells",
        "Remove degenerate triangles and close open cell boundaries so every piece stays a closed solid.",
    ),
    (
        "Breaking force",
        "Contact impulse a glue bond holds before it breaks; 0 makes the bond permanent.",
    ),
    (
        "Bond radius",
        "Search distance between piece vertices that creates a glue bond between two pieces.",
    ),
    ("Pin", "Pin the selected points so they do not move."),
    ("Pin end", "Pin the end of the curve or chain."),
    ("Pin group", "Group of points that are pinned."),
    (
        "Stitch group A",
        "First point group of the seam; every point of it is sewn to the nearest point of group B within the stitch distance.",
    ),
    (
        "Stitch group B",
        "Second point group of the seam; every point of it is sewn to the nearest point of group A within the stitch distance.",
    ),
    (
        "Stitch strength",
        "Constraint stiffness of the stitch links.",
    ),
    (
        "Stitch distance",
        "Search radius between the two stitch groups; a point with no partner inside it stays unsewn.",
    ),
    (
        "Tear threshold",
        "Strain past which a cloth or stitch link snaps and stays broken; zero disables tearing.",
    ),
    (
        "Plasticity",
        "How much of each stretched link's excess length becomes its new rest length; zero keeps the cloth elastic.",
    ),
    (
        "Plastic falloff",
        "How much each plastic step softens the stretched links' stiffness.",
    ),
    (
        "Self collision",
        "Resolve cloth points that come closer than the self thickness.",
    ),
    (
        "Self thickness",
        "Minimum distance kept between cloth points that are not neighbours.",
    ),
    (
        "Self skip distance",
        "Points closer than this in the rest shape are neighbours and never collide with each other.",
    ),
    (
        "Substeps",
        "Solver substeps per frame; more substeps make the cloth stiffer at the same iteration count.",
    ),
    (
        "Sculpt layers",
        "Layer stack written by the Scene View sculpt tool: the base noise plus named layers with opacity and blend mode, and the mask layer.",
    ),
    (
        "Brush",
        "Heightfield sculpt brush: Draw, Smooth, Flatten, Erase, Terrace, Noise or Mask.",
    ),
    ("Brush radius", "Radius of the sculpt brush in world units."),
    (
        "Brush strength",
        "How strongly one dab of the sculpt brush changes the layer.",
    ),
    (
        "Brush falloff",
        "Softness of the brush edge: zero is a hard disc, one fades smoothly to the radius.",
    ),
    (
        "Symmetry",
        "Mirror the sculpt brush across the X axis, the Z axis, or both.",
    ),
    (
        "Terrace steps",
        "Number of height steps the Terrace brush quantises the surface to.",
    ),
    (
        "Pin radius",
        "Radius around pinned points that stays fixed.",
    ),
    (
        "Pin set",
        "Pin set number or name used by the cloth solver.",
    ),
    ("Pin start", "Pin the start of the curve or chain."),
    (
        "Pivot",
        "Pivot point around which the transform or rotation happens.",
    ),
    ("Pivot U", "Horizontal pivot of the UV transform."),
    ("Pivot V", "Vertical pivot of the UV transform."),
    ("Plane", "Plane orientation used by the cut or projection."),
    (
        "Plasticity",
        "Amount of permanent deformation the solver allows.",
    ),
    (
        "Point Attributes",
        "Space separated point attributes to copy or operate on.",
    ),
    (
        "Point scale",
        "Scale written into the pscale point attribute.",
    ),
    (
        "Points",
        "Point list or number of points used by the generator.",
    ),
    (
        "Polygon",
        "Polygon mode or polygon group used by the conversion.",
    ),
    (
        "Position",
        "World position of the point, light or sound source.",
    ),
    (
        "Prepend Reference",
        "Store the reference data inline so the result stays self-contained.",
    ),
    (
        "Preserve Length",
        "Keep the original curve length after applying the VEX deformation.",
    ),
    (
        "Pressure iterations",
        "Number of pressure projection passes in the fluid solver.",
    ),
    ("Preview", "Show a viewport preview of the generated data."),
    (
        "Preview points",
        "Number of points sampled into the preview.",
    ),
    (
        "Primitive",
        "Primitive selection or primitive mode used by the operation.",
    ),
    (
        "Primitive Attributes",
        "Space separated primitive attributes to copy or operate on.",
    ),
    (
        "Profile",
        "Bevel or sweep profile shape, from round to square.",
    ),
    ("Projection", "Texture or UV projection type."),
    ("Python", "Python script text run by the node."),
    ("Radius", "Radius of the generated shape, falloff or brush."),
    (
        "Radius scale",
        "Multiplier applied to the radius per copy or per point.",
    ),
    ("Range max", "Upper limit of the value or mask range."),
    ("Range min", "Lower limit of the value or mask range."),
    ("Rate", "Rate per second or per frame."),
    ("Replicate count", "Number of copies each particle spawns."),
    ("Replicate group", "Group assigned to replicated particles."),
    (
        "Replicate jitter",
        "Random position spread of replicated particles.",
    ),
    (
        "Replicate offset",
        "Offset applied to each replicated particle.",
    ),
    ("Resolution", "Grid, voxel or image resolution."),
    (
        "Resolution reduction",
        "Level of detail reduction applied when converting.",
    ),
    (
        "Restitution",
        "Bounciness of contacts from 0 (no bounce) to 1.",
    ),
    (
        "Resume",
        "Continue from the cached simulation state when one exists.",
    ),
    (
        "Retime",
        "Frame offset applied to the cached or simulated time.",
    ),
    (
        "Reverse",
        "Reverse the direction of the curve, row or sequence.",
    ),
    ("Ridged", "Use ridged noise for sharp mountain crests."),
    (
        "Rigid body",
        "Treat the input as rigid bodies in the rigid solver.",
    ),
    ("Ring radius", "Radius of the ring or fibre cross-section."),
    ("Ripple", "Ripple amplitude scale in the ripple solver."),
    ("Ripple amplitude", "Initial height of the ripple wave."),
    ("Ripple damping", "Rate at which ripples fade over time."),
    (
        "Ripple resolution",
        "Grid resolution of the ripple heightfield.",
    ),
    ("Ripple size", "Spatial size of the ripple solver grid."),
    (
        "Ripple speed",
        "Wave propagation speed in the ripple solver.",
    ),
    (
        "Rotate",
        "Euler rotation in degrees applied to the geometry.",
    ),
    (
        "Rotate to fit",
        "Rotate each packed island so it fits the square better.",
    ),
    ("Rows", "Number of rows in the generated grid."),
    (
        "Run Over",
        "Which elements the VEX snippet runs over: Points, Primitives, Vertices or Detail.",
    ),
    ("Run on", "Which elements the script runs on."),
    (
        "Run over",
        "Which elements the VEX snippet runs over: Points, Primitives, Vertices or Detail.",
    ),
    ("Sample rate", "Samples per second of the channel data."),
    (
        "Samples",
        "Number of samples used by the solver, bake or render.",
    ),
    (
        "Scale",
        "Uniform scale factor applied to the geometry or values.",
    ),
    ("Scale U", "Scale along the U texture axis."),
    ("Scale V", "Scale along the V texture axis."),
    (
        "Scale by pscale",
        "Multiply each copy by the target point pscale attribute.",
    ),
    (
        "Scale step",
        "Scale change applied to each successive copy.",
    ),
    (
        "Seam angle",
        "Crease angle in degrees above which an edge becomes a seam.",
    ),
    (
        "Seam cutoff",
        "Angle threshold in degrees used to pick seam edges.",
    ),
    ("Seam group", "Edge group that stores the UV seams."),
    (
        "Second",
        "Second input or second value used by the operation.",
    ),
    (
        "Second UV Attribute",
        "Name of the second UV attribute set to write.",
    ),
    (
        "Sediment capacity",
        "Maximum sediment the water can carry before depositing.",
    ),
    ("Seed", "Random seed that makes the result repeatable."),
    ("Seed edge", "Seed edge used to grow the edge selection."),
    ("Segments", "Number of segments or sides around the shape."),
    ("Sensor width", "Camera sensor width in millimetres."),
    ("Separation", "Minimum spacing kept between crowd agents."),
    ("Separator", "Text placed between joined string values."),
    (
        "Shadow Shader",
        "Shading mode for shadow rays: built-in or VEX shadow shader.",
    ),
    ("Shadow VEXpression", "VEX snippet for the shadow shader."),
    (
        "Shape",
        "Shape of the generated primitive, pattern or volume.",
    ),
    ("Show frustum", "Draw the camera frustum in the viewport."),
    ("Shutter", "Shutter open time in frames for motion blur."),
    (
        "Side group",
        "Group that receives the side wall faces or points.",
    ),
    (
        "Sides",
        "Number of sides around the generated tube or cone.",
    ),
    (
        "Size",
        "Width, height and depth or uniform size of the generated shape.",
    ),
    ("Smooth", "Smooth the result instead of keeping facets."),
    (
        "Smooth normals",
        "Average normals across faces so the surface shades smoothly.",
    ),
    ("Smoothness", "Smoothing strength applied to the result."),
    ("Source", "Source attribute, group or input geometry name."),
    ("Source group", "Only read source values from this group."),
    (
        "Source impulse",
        "Impulse given to the source body or particle.",
    ),
    ("Source life", "Lifetime given to newly sourced particles."),
    ("Source radius", "Radius of the source sphere or emitter."),
    ("Source rate", "Particles sourced per second."),
    ("Source seed", "Seed for the source emission pattern."),
    (
        "Source variance",
        "Random variation applied to sourced values.",
    ),
    (
        "Sources",
        "Source attributes combined into the destination attribute.",
    ),
    (
        "Spawn",
        "Spawn new particles from the input points each step.",
    ),
    (
        "Spawn count",
        "Number of particles spawned per input point.",
    ),
    ("Spawn frame", "Frame at which the spawn starts."),
    ("Spawn lifetime", "Lifetime of spawned particles."),
    ("Spawn mass", "Mass of spawned particles."),
    ("Spawn position", "World position where particles spawn."),
    ("Spawn radius", "Radius of the spawn area."),
    ("Speed", "Movement speed or wave speed."),
    ("Speed color", "Colour points by their speed."),
    ("Sphere center", "Centre of the sphere volume or collider."),
    ("Sphere radius", "Radius of the sphere volume or collider."),
    (
        "Spin",
        "Spin angle or angular velocity applied to copies or particles.",
    ),
    ("Sprite alpha", "Opacity of the rendered sprite."),
    ("Sprite group", "Only draw or affect sprites in this group."),
    (
        "Sprite size",
        "Screen size of each sprite in pixels or world units.",
    ),
    ("Start", "Start of the range or first frame."),
    (
        "Start Frame",
        "First frame of the render or simulation range.",
    ),
    (
        "Start at",
        "Frame at which the animation or simulation starts.",
    ),
    ("Start frame", "First frame of the range."),
    ("Step", "Step size or phase increment."),
    ("Steps", "Number of steps or passes performed."),
    (
        "Stick on hit",
        "Stop particles at the first surface they collide with.",
    ),
    (
        "Stiffness",
        "Stiffness of the spring, wire or soft constraint.",
    ),
    ("Strength", "Strength of the effect, force or field."),
    (
        "Subdivisions",
        "Number of subdivisions used to build the shape.",
    ),
    ("Substeps", "Number of solver substeps per frame."),
    (
        "Surface tension",
        "Cohesion force that pulls fluid particles together.",
    ),
    (
        "TOP graph",
        "Serialized work-item graph cooked by this TOP Network.",
    ),
    (
        "Talus",
        "Talus angle in degrees above which material slides.",
    ),
    (
        "Talus angle",
        "Slope angle in degrees at which material slides down.",
    ),
    (
        "Tangent",
        "Name of the vector attribute that receives the tangent.",
    ),
    ("Target", "Target object, group or value for the operation."),
    (
        "Target attribute",
        "Attribute that receives the generated or transferred values.",
    ),
    (
        "Target point",
        "Target point index or position used by the operation.",
    ),
    (
        "Tetrahedralize",
        "Tetrahedralise the input mesh before the FEM solve.",
    ),
    (
        "Texel density",
        "Target texel density used when packing UV islands.",
    ),
    ("Text", "Text string or value written into the attribute."),
    (
        "Text / values",
        "Constant text or list of values written into the attribute.",
    ),
    ("Texture", "Texture image path or texture name."),
    (
        "Thickness",
        "Wall thickness or layer thickness applied to the geometry.",
    ),
    (
        "Threshold",
        "Value above or below which elements are included or combined.",
    ),
    ("Tiles U", "Number of UDIM tiles across U (1 to 10)."),
    ("Tiles V", "Number of UDIM tiles across V (1 to 10)."),
    ("Time", "Simulation or cache time in seconds or frames."),
    ("To", "Destination name or class the operation writes to."),
    (
        "To Class",
        "Class the promoted or converted group or attribute is written to.",
    ),
    (
        "To class",
        "Class the promoted or converted group or attribute is written to.",
    ),
    ("To max", "Upper bound of the output range."),
    ("To min", "Lower bound of the output range."),
    (
        "To name",
        "Name of the renamed or promoted attribute or group.",
    ),
    (
        "Tolerance",
        "Distance tolerance under which elements are treated as equal.",
    ),
    (
        "Tracking",
        "Extra letter spacing applied between characters.",
    ),
    ("Translate", "Translation offset along X, Y and Z."),
    ("Tube", "Radius of the tube around each curve or wire."),
    (
        "Turbulence",
        "Amount of turbulent noise in the smoke velocity field.",
    ),
    ("Turns", "Number of complete turns in the spiral or twist."),
    (
        "Twist",
        "Twist angle in degrees along the extrusion or axis.",
    ),
    (
        "Type",
        "Kind of item to create, such as the constraint or block type.",
    ),
    ("UDIM U", "UDIM tile column counted from 0."),
    ("UDIM V", "UDIM tile row counted from 0."),
    ("UV", "UV attribute or projection used by the operation."),
    (
        "UV Attribute",
        "Name of the UV attribute the operation reads or writes.",
    ),
    (
        "UV Set",
        "UV set name, such as uv or uv2, that the operation uses.",
    ),
    ("Uniform scale", "Single scale factor applied to all axes."),
    (
        "VEX group",
        "Only run the VEX snippet on elements in this group.",
    ),
    (
        "VEX microsolver",
        "VEX snippet run by the microsolver over points, primitives or volumes.",
    ),
    (
        "VEX run over",
        "Which elements the VEX microsolver runs over: Points, Primitives or Volumes.",
    ),
    (
        "VEXpression",
        "VEX snippet compiled by the node; assignments and attribute writes are applied to the geometry.",
    ),
    ("VOP graph", "Serialized VOP node graph."),
    (
        "VOP group",
        "Only run the VOP graph on elements in this group.",
    ),
    ("VOP network", "Serialized VOP network graph."),
    (
        "Value",
        "Value written, added or used as the constant result.",
    ),
    (
        "Vector value",
        "Vector written when the attribute type is Vector.",
    ),
    (
        "Vertex Attributes",
        "Space separated vertex attributes to copy or operate on.",
    ),
    (
        "Viscosity",
        "Thickness of the fluid; higher values flow more slowly.",
    ),
    ("Vortex", "Strength of the vortex swirl force."),
    ("Vortex axis", "Axis around which the vortex swirls."),
    ("Vortex center", "Centre point of the vortex force."),
    ("Voxel Size", "World size of one volume voxel."),
    (
        "Walls",
        "Generate side wall polygons around the expanded region.",
    ),
    (
        "Wave speed",
        "Speed at which the wave travels in the wave deformer.",
    ),
    (
        "Weight",
        "Weight or strength of the contribution, from 0 to 1.",
    ),
    (
        "Weld distance",
        "Points closer than this distance are welded together.",
    ),
    ("Weld points", "Weld nearby points before the operation."),
    ("Width", "Width of the generated shape, grid or line."),
    ("Wind", "Wind vector applied to the simulation."),
    ("Wind force", "Strength of the wind force."),
    ("Wind noise", "Amount of varying noise in the wind."),
    ("Wind noise scale", "Spatial scale of the wind noise."),
    ("Wind seed", "Seed for the wind noise pattern."),
    ("Wire", "Wire or fibre radius in the wire solver."),
    ("Wire elasticity", "Elastic stiffness of the wire."),
    (
        "Wire iterations",
        "Solver iterations used for the wire constraints.",
    ),
    ("Wire plasticity", "Plasticity of the wire under stretch."),
    ("Wire segments", "Number of segments along each wire."),
    ("Wire stiffness", "Bend stiffness of the wire."),
    (
        "World size",
        "Size of the generated world or terrain in world units.",
    ),
    ("Wrangle", "VEX snippet evaluated by the wrangle."),
    (
        "Wrangle group",
        "Only run the VEX snippet on elements in this group.",
    ),
    (
        "Write",
        "Write the result to the cache or output instead of only reading it.",
    ),
    ("X", "First source attribute or X component."),
    ("Y", "Second source attribute or Y component."),
    ("Z", "Third source attribute or Z component."),
    ("pscale", "Uniform scale written into the pscale attribute."),
    (
        "Ramp",
        "Editable scalar ramp sampled with chramp(t) from t = 0 to t = 1. Drag the stops to change position and value, or add and remove stops.",
    ),
    (
        "Group",
        "Group name or pattern that limits which elements are affected; empty means all elements.",
    ),
    (
        "Description",
        "Optional documentation note stored as attribute metadata and shown in headers and help.",
    ),
    ("To Type", "Target attribute type for the conversion."),
    (
        "From",
        "Source attribute, group or name the operation reads.",
    ),
    (
        "Metadata",
        "Prefix of the block metadata attributes written on results.",
    ),
    (
        "Enable",
        "Turn the block loop off to pass the input through without iterating.",
    ),
    (
        "Gather",
        "How a block collects its iteration results: merge, feedback loop or keep last.",
    ),
    (
        "Storage",
        "Where cached frames are kept: memory for the session or disk for files that survive restarts.",
    ),
    ("Directory", "Folder used for cache files."),
    ("Mix", "Blend weight from 0 (input A) to 1 (input B)."),
    (
        "Blend Normals",
        "Interpolate and renormalise normals between the two inputs.",
    ),
    (
        "Select By",
        "Choose the switch input by Index or by an expression that returns the index.",
    ),
    (
        "Use Input",
        "Also merge geometry wired into the input connectors.",
    ),
    (
        "Transform",
        "How referenced geometry is placed relative to this network.",
    ),
    ("Clamp", "Clamp the target frame to the Start to End range."),
    (
        "Clamp to Range",
        "Clamp the target frame to the Start to End range.",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_node_kind_and_parameter_has_help() {
        let missing = missing_help();
        assert!(
            missing.is_empty(),
            "nodes without help (add them to OP_HELP / PARAM_OVERRIDES / PARAM_HELP):\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn the_guard_fails_when_help_is_missing_or_only_repeats_the_label() {
        assert!(!useful("Box", "Box"));
        assert!(useful("Box", "Creates a box mesh centred on the origin."));
        assert!(!useful("Mystery Node", "Mystery Node"));
        assert!(!useful("Mystery Node", ""));
        assert!(missing_for(&[NodeKind::Box]).is_empty());
        let unknown = OP_HELP.iter().find(|(name, _)| *name == "Mystery Node");
        assert!(unknown.is_none(), "a new kind with no help must not match");
        assert!(param_help(NodeKind::Box, 999).is_none());
    }

    #[test]
    fn every_help_text_is_useful_and_not_just_the_label() {
        for &kind in NodeKind::all() {
            let label = nodes::def(kind).label;
            let text = operator_help(kind).expect("operator help");
            assert!(useful(label, &text), "{label}: {text}");
            for (index, param) in nodes::def(kind).params.iter().enumerate() {
                let help = param_help(kind, index).expect("parameter help");
                assert!(
                    useful(param.label, &help),
                    "{label}.{}: {help}",
                    param.label
                );
            }
        }
    }

    #[test]
    fn search_finds_ramps_blend_and_parameters() {
        let ramp = search("ramp", 100);
        assert!(
            ramp.iter().any(|hit| {
                hit.operator == "Attribute Expression" && hit.param.as_deref() == Some("Ramp")
            }),
            "search('ramp') must document the Attribute Expression Ramp parameter"
        );
        let blend = search("blend", 100);
        assert!(
            blend
                .iter()
                .any(|hit| hit.operator == "Blend" && hit.param.is_none()),
            "search('blend') must find the Blend operator"
        );
        let all = search("", 25);
        assert_eq!(all.len(), 25);
        assert!(all.iter().all(|hit| hit.param.is_none()));
        let tex = search("VEXpression", 100);
        assert!(tex.iter().any(|hit| hit.param.is_some()));
    }

    #[test]
    fn operator_versions_are_one_or_two() {
        assert_eq!(operator_version(NodeKind::AttributeCast), 2);
        assert_eq!(operator_version(NodeKind::AttributeExpression), 2);
        assert_eq!(operator_version(NodeKind::GroupExpression), 2);
        assert_eq!(operator_version(NodeKind::ForEach), 2);
        assert_eq!(operator_version(NodeKind::ObjectMerge), 2);
        assert_eq!(operator_version(NodeKind::Switch), 2);
        assert_eq!(operator_version(NodeKind::Box), 1);
        for &kind in NodeKind::all() {
            let version = operator_version(kind);
            assert!(
                (1..=2).contains(&version),
                "{}: v{version}",
                nodes::def(kind).label
            );
        }
    }
}
