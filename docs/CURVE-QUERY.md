# Curve and surface queries

The **Curve/Surface Query** SOP (`CurveSurfaceQuery`, `src/curve_query.rs`) answers
geometric questions about curves and surfaces in one node. It reads polygon
polylines, splines, NURBS and Bezier curves, and polygon meshes, NURBS surfaces
and Bezier patches. Input 1 is the curve or surface target; input 2 is optional
(a second curve geometry, a surface for intersections, or query points carrying
`u` and `v`). All code is pure geometry, so the desktop and browser builds give
the same result.

## Parameters

| Parameter | Purpose |
| --- | --- |
| **Mode** | Closest Point, Curve/Curve Intersect, Curve/Surface Intersect, Arc Length, Carve by Length, Frames, Curvature or Evaluate. |
| **Position** | Query position for Closest Point when input 2 is not connected. |
| **Start**, **End** | Real arc-length distances in world units for Carve by Length. |
| **Up** | Reference vector that seeds the first frame normal perpendicular to the tangent. |
| **Twist** | Total twist in degrees from the root (0) to the tip of each curve, added to the rotation-minimising frame. |
| **U**, **V** | Parameter or UV evaluated by Evaluate, or the fallback when query points carry no `u` / `v` attribute. |
| **Samples** | Number of frames placed along each curve by Frames, evenly spaced by real arc length. |

Curve parameters are the native parameter in `[0, 1]` for NURBS and Bezier
curves and the normalised arc length for polygon and spline curves. Surface
parameters are the UV parameter in `[0, 1]²` for NURBS and Bezier surfaces, the
interpolated `u`/`v` point attributes when a polygon surface carries them, and
triangle barycentric weights otherwise.

## Modes

### Closest Point

Finds the closest point on a curve or surface from **Position** or from every
point of input 2. A geometry with curve primitives and no surface triangles is
queried as curves; anything else with analytic NURBS/Bezier surfaces or
triangles is queried as a surface. Output points carry:

- `closest` (vector): the closest position.
- `query` (vector): the query position.
- `dist` (float): distance to the closest point.
- `u` (float): curve parameter, or surface U.
- `v` (float, surfaces only): surface V.
- `curve` (float, curves only): index of the closest curve.

Analytic curves use a golden-section refinement over the NURBS/Bezier
derivative; analytic surfaces sample a 24 x 24 grid and refine with a pattern
search. Polygon surfaces use exact closest-point-on-triangle tests.

### Curve/Curve Intersect

Intersects every curve on input 1 with every curve on input 2. Segment pairs are
tested for a closest approach within a tolerance of `max(1e-4, 1e-3 * scale)`
where `scale` is the diagonal of the combined bounds; parallel and collinear
segments are skipped (no isolated crossing), so parallel lines and collinear
overlaps produce no points and no NaN. Candidate crossings are refined with a
pattern search over both curve parameters, which places straight-line crossings
exactly and converges tangent contacts to the touching point. Open curves also
extend their first and last segments by one segment length; a crossing that
lies only on such an extension is output with `off = 1`.

Output points carry `u` (parameter on the curve from input 1), `v` (parameter on
the curve from input 2), `hit = 1` and `off` (0 on both curves, 1 on an extended
end). Detail attributes: `hit_count`, `off_count`, `intersection_count`, `kind`.

### Curve/Surface Intersect

One input holds curves and the other a surface (NURBS/Bezier surface or polygon
mesh); the node detects which is which. Curve segments are tested against the
surface triangles (two-sided Moller-Trumbore), then curve samples are tested for
contact with the surface so a curve that only touches or stays tangent to a
surface still reports a hit. Output points carry `curveu`, `u`, `v`, `hit` and
`off` (0 on the surface, 1 when flagged by the contact test). Analytic surfaces
are tessellated at a fine tolerance that carries the parametric UV grid.
Detail attributes: `hit_count`, `off_count`, `intersection_count`, `kind`.

### Arc Length

Measures the real arc length of every curve. Output is the input geometry with
point float attributes `arclength` (distance along the curve at that point) and
`curve_length` (length of that point's curve). Detail attributes: `curve_length`
(total), `curve_count`, `arclength_max`. NURBS and Bezier curves are sampled
from their analytic evaluation; polygon curves measure their own polyline
length, so a 720-segment circle of radius 2 measures 4 pi within half a
percent.

### Carve by Length

Keeps the portion of every curve between **Start** and **End** real arc-length
distances (world units), clamping to the curve ends. The result is a geometry of
polyline primitives with point `arclength`, `curve_length`, `curveid` and
detail `carve_count`, `carve_length`, `source_length`. An `End` that is not
greater than `Start` reports a cook error.

### Frames

Places **Samples** points along each curve evenly by real arc length and writes
an orthonormal frame at each point: `tangent`, `normal`, `up` vector attributes
plus `u`, `arclength`, `curveid` and `frame`. The first normal is the **Up**
vector projected perpendicular to the tangent (with a fallback axis when they
are parallel). Later normals follow the double-reflection rotation-minimising
frame transport of Wang et al., so frames turn with the curve and never flip;
**Twist** rotates the normal and up around the tangent from 0 at the root to the
given degrees at the tip. `up = tangent x normal`.

### Curvature

Writes point float `curvature` and `gaussian` attributes. Curves use analytic
derivative curvature `|r' x r''| / |r'|^3` for NURBS/Bezier curves and Menger
curvature through three consecutive vertices for polygon curves. Analytic
surfaces use the first and second fundamental forms (finite differences of the
analytic evaluation) for mean curvature (unsigned) and Gaussian curvature.
Polygon mesh surfaces use the cotangent Laplace-Beltrami mean curvature and the
angle-defect Gaussian curvature over the barycentric vertex area. Feed the
output into **Attribute Visualise** with the `curvature` attribute to colour
the surface and show its legend. Detail attributes: `curvature_points`,
`curvature_max`, `curvature_domain`.

### Evaluate

Evaluates NURBS and Bezier curves and surfaces at **U** and **V** (parameters in
`[0, 1]`, clamped) and writes points with `u`, `v`, `normal`, `tangent`
(tangent U for surfaces), `tangentv`, `hit` and `off` (1 when the requested
parameter was outside `[0, 1]`). When input 2 is connected, each of its points
is a query: point `u` and `v` attributes, when present, override the parameter
fields, so a grid of UV points evaluates to a point-at-UV sheet. An input with
no NURBS/Bezier primitives reports a cook error naming the needed SOPs.
Detail attributes: `eval_count`, `off_count`, `surface_kind`.

## Tests

`src/curve_query_tests.rs` covers:

- closest point on a curve and on analytic NURBS/Bezier/polygon surfaces from a
  position and from a second input;
- a straight-line crossing with exact parameters and hit/off flags;
- a tangent line touching a NURBS circle at one refined point;
- parallel, skew and no-hit cases, plus an extension crossing flagged `off = 1`;
- curve/surface crossing in both input orders, a tangent contact, a miss, and a
  crossing of a wavy NURBS surface;
- arc length of a known NURBS circle and a 720-segment polygon circle near
  2 pi r, carving exactly 2 units of arc length and the bad-range error;
- frames along a 3D NURBS curve that stay orthonormal and never flip, the 90
  degree twist and the SOP Frames output;
- curvature of a polygon and NURBS circle of radius 2 (1 / r), a revolved
  cylinder of radius 0.6 (mean 1 / (2 r), Gaussian 0), the Attribute Visualise
  palette and legend surviving Merge, and a tessellated sphere (median mean
  curvature near 1);
- Evaluate against `SurfacePrim::eval_surface` / `eval_curve` for a NURBS
  surface, a Bezier patch, UV query points, out-of-range off flags and a curve;
- error messages for missing inputs, non-curve inputs and non-parametric
  geometry;
- the SOP cooking through the graph for curve/surface intersection and
  curvature.

`app::history_tests::curve_query_docs_scene_intersects_colours_curvature_and_evaluates_uv`
checks the `curve-query` docs scene.

## Docs scene and shots

`curve-query` (desktop `--ui-shot curve-query`, browser `?pane=curve-query`)
shows a wavy NURBS sheet coloured by its mean curvature through Attribute
Visualise, a closed NURBS loop and a Bezier curve crossing each other and the
sheet, a point evaluated at UV, and the intersection points copied as warm
beads. The selected **Curve/Surface Query** node is the curve/surface
intersection. Shots live in `docs/shots/curve-query/` at 1440x900 and 1280x800,
dark and light, plus browser dark.

## Limits

- Intersection tolerance is relative to the scene scale (1e-3 of the bounding
  diagonal, minimum 2e-4); curves closer than that are treated as touching and
  collinear overlapping curves report no isolated hits.
- Curve/curve off-intersections only come from extending the first and last
  segment of an open curve by one segment length. There is no arbitrary
  extension length control.
- Closest-point queries on analytic surfaces can settle in a local minimum on
  strongly folded surfaces; the search starts from a 24 x 24 sample grid over
  the whole domain.
- Curvature of polygon meshes is a discrete estimate (barycentric area, not
  mixed Voronoi area) and is approximate near open boundaries and high-valence
  poles.
- Frames are double-reflection rotation-minimising frames along the sampled
  curve; a discontinuous tangent (a sharp polyline corner) still turns smoothly
  between the two segment tangents rather than snapping.
- Evaluate works on NURBS/Bezier primitives; polygon meshes have no parametric
  evaluation and report a cook error.
- Surface intersections tessellate analytic surfaces at a fine tolerance, so
  reported UV values are accurate to that tessellation rather than Newton-solved
  on the exact surface.
