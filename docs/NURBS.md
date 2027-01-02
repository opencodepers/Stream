# NURBS and Bezier curves and surfaces

Stream stores real parametric NURBS and Bezier curves and surfaces in
`src/nurbs.rs`. A parametric primitive keeps its control net, rational
weights, knot vectors, degrees, closed flags and tessellation tolerance in a
`SurfacePrim` on `Geometry::surfaces`, so it survives scene save and load.
The tessellated quad mesh and its analytical normals and tangents sit beside
the payload and drive the Scene View, the browser view, `--render`, glTF/GLB,
OBJ and `.bgeo`.

## Mathematics

- **NURBS basis.** The B-spline basis functions are evaluated with the
  Cox–de Boor recursion (Piegl and Tiller, *The NURBS Book*, algorithm A2.2)
  and their first derivatives with the degree `p - 1` basis identity
  `N'ᵢ,ₚ = p (Nᵢ,ₚ₋₁ / (Uᵢ₊ₚ - Uᵢ) - Nᵢ₊₁,ₚ₋₁ / (Uᵢ₊ₚ₊₁ - Uᵢ₊₁))`.
  Degrees are clamped to 1 to 3 (linear, quadratic, cubic) and to
  `control points - 1`.
- **Knots.** Open NURBS axes use a clamped uniform knot vector with `p + 1`
  copies of the end knots and `spans - 1` interior knots; the domain is
  `[0, 1]`. Closed axes are periodic: the evaluator wraps the control ring to
  `n + p` control points on the uniform integer knot vector `0 ..= n + 2p`,
  so the seam has `C^(p - 1)` continuity. Conversions and the rational circle
  store their real knot vectors, including interior knots with multiplicity 2
  for quadratic rational circle arcs and multiplicity `p` at composite Bezier
  junctions.
- **Rational weights.** Every control point has a positive weight (1 by
  default). Curves and surfaces evaluate in homogeneous coordinates and divide
  by the weight. The `Weights` parameter accepts one value or one value per
  control point. For example a 9-point quadratic NURBS circle with weights
  `1, 0.7071, 1, 0.7071, ...` and double knots at the quarter turns reproduces
  an exact unit circle (tested to 2e-4 radius error).
- **Analytical tangents and normals.** Surface evaluation computes the
  partial derivatives `S(u, v)`, `∂S/∂u` and `∂S/∂v` analytically from the
  basis derivatives (for Bezier, the derivative control nets passed through de
  Casteljau). The unit normal is `(∂S/∂v × ∂S/∂u) / |∂S/∂v × ∂S/∂u|`.
  Degenerate parameter points such as poles fall back to a normal estimated
  from nearby positions. Curves return the analytical tangent and a stable
  frame normal. The tessellator never derives normals from the triangles.
- **Curves** store one control point per U index (`cv_v = 1`); **surfaces**
  store a row-major `cv_u × cv_v` control net (`points[iu * cv_v + iv]`).
- **Bezier** primitives are piecewise: every span stores `degree + 1` control
  points along each axis, shared at span boundaries. Open Bezier axes have
  `spans * degree + 1` control points; closed axes are cyclic with
  `spans * degree` control points. Evaluation uses de Casteljau on the
  homogeneous control net, with analytical derivatives from the derivative
  nets.

## SOPs

| SOP | Input | Parameters (in order) | Result |
| --- | --- | --- | --- |
| **NURBS Curve** | Optional points (connected points replace the text) | Points, Order (2–4 → degree 1–3), Closed, Weights, Tolerance | A rational NURBS curve: control handles, adaptive sampled curve points, analytic tangent (`tangent` vector attribute and `curveu` float attribute), a `nurbs` curve primitive and the `SurfacePrim` payload. |
| **NURBS Surface** | Optional grid of points | Rows, Columns, Order U, Order V, Closed U, Closed V, Weights, Tolerance | A rational NURBS surface from a `Rows × Columns` control net (default: wavy 5 × 5 sheet), tessellated into logical quads with analytic normals and `tangentu`, `tangentv`, `u`, `v` point attributes. |
| **Bezier Curve** | Optional points | Points, Degree (1–3), Closed, Weights, Tolerance | A piecewise Bezier curve; control point counts must be `spans * degree + 1` (open) or a multiple of `degree` with a seam (closed). |
| **Bezier Patch** | Optional grid of points | Rows, Columns, Degree U, Degree V, Closed U, Closed V, Weights, Tolerance | A piecewise Bezier surface patch with the same validity rules per axis, tessellated to quads with analytic normals and tangents. |
| **Convert Surface** | NURBS or Bezier primitive | Mode: NURBS, Bezier or Polygon; Tolerance | NURBS→Bezier (exact per knot span, including periodic closed axes), Bezier→NURBS, or tessellation to a plain polygon mesh (no `SurfacePrim` payload). Polygon output keeps logical quads and analytic normals. |
| **Surface of Revolution** | Optional profile curve or points (default vase profile) | Axis: X, Y, Z; Angle (1–360°); Tolerance | A NURBS surface of revolution. Full and partial circles use exact rational quadratic arcs: the angular control polygon stores circle points with weight 1 and tangent intersections at radius `r / cos(Δ/2)` with weight `cos(Δ/2)`, with double interior knots, so every arc is an exact rational Bezier conic. The profile points are used as the V control polygon. |
| **Skin Loft** | Two or more curves or point rows (up to 8 inputs; default three rows) | Inputs, Closed, Degree, Tolerance | A NURBS surface lofted through the input curves. Rows with different point counts are resampled to the longest row by arc length. `Closed` wraps the section direction periodically. |

Every SOP checks its input and reports a readable error on the node when the
input is missing, a weight is not a finite positive number, or a Bezier
control count does not match its degree. Tessellation stops at the same
`MAX_POINTS` ceiling as the rest of Stream.

## Tessellation

The tessellator is adaptive in chord error, not a fixed grid:

1. Each axis starts with eight uniform intervals across `[0, 1]`.
2. An interval is split in half while the midpoint is farther than
   `Tolerance` from the chord between its ends (up to depth 6, capped at 160
   parameters per axis). For surfaces, the U parameters are refined against
   five V rows and the V parameters against five U columns, then merged.
3. The grid is sampled at every `(u, v)` pair, storing position, analytical
   normal, `u` and `v`. Normals at poles fall back to finite differences.
4. Each grid cell becomes one logical quad, in winding order so the triangle
   face normal agrees with the stored normal. Closed axes include both ends
   of `[0, 1]`, which duplicates the seam column with identical positions and
   normals and closes the mesh.

Detail attributes record `surface_kind`, `surface_degree_u`,
`surface_degree_v`, `surface_cvs_u`, `surface_cvs_v`, `surface_spans_u`,
`surface_spans_v` and `surface_tolerance`.

## Exports and round trips

- **glTF/GLB** writes the tessellated mesh with the `NORMAL` accessor carrying
  the analytical normals and the triangle indices from the quads.
- **OBJ** writes `v`, `vn` (one per point from the analytical normals) and
  `f a//a ...` faces.
- **.bgeo** writes the mesh with its `N` attribute and logical quads; readers
  get the same positions, normals and quad topology back.
- **Scene JSON**: `Geometry::surfaces` is serialized with `SurfacePrim`
  (control net, weights, knots, degrees, flags, tolerance). Saving and
  reopening a scene evaluates to the same tessellated surface. Transforming a
  surface with a Transform SOP or merging surfaces through Merge transforms
  and concatenates the payload points; other topology SOS that rebuild the
  mesh keep the mesh but do not edit the parametric payload.
- **Headless render**: `--render` and `--ui-shot` use the same tessellated
  geometry and analytic normals through the CPU renderer.

## Docs scene and shots

The `nurbs-surfaces` scene (`--ui-shot nurbs-surfaces`, browser
`?pane=nurbs-surfaces`) builds three forms side by side: a rational NURBS
vase from **Surface of Revolution** (exact rational arcs), a wavy NURBS sheet
from **NURBS Surface** (5 × 5 control net, order 3 × 3) and a Bezier arch
patch from **Bezier Patch** converted to polygons by **Convert Surface**
(Polygon mode). Each branch gets a constant **Color** and the three merge in
a **Merge** node; the **NURBS Surface** node is selected so its orders,
control net size, closed flags, weights and tolerance show in the Parameters
pane. Shots are in `docs/shots/nurbs-surfaces/` at 1440x900 and 1280x800 in
dark and light themes, plus browser-dark at both sizes.

## Tests

`src/nurbs.rs` tests (11):

- `nurbs_basis_partitions_unity_and_derivatives_match_finite_differences`
- `nurbs_circle_weights_reproduce_an_exact_unit_circle`
- `degrees_one_to_three_and_continuity_hold_across_spans`
- `surface_normals_are_analytic_and_not_tessellation_only`
- `surface_of_revolution_is_a_closed_exact_cylinder_with_quads`
- `skin_loft_builds_a_smooth_surface_through_curves`
- `bezier_evaluation_and_conversion_round_trip_through_nurbs`
- `nurbs_surface_converts_to_bezier_spans_and_keeps_analytic_normals`
- `tessellation_tolerance_controls_detail_and_tangents_are_stored`
- `scene_json_round_trip_keeps_the_surface_payload_and_result`
- `convert_surface_builds_polygons_with_normals_and_validates_input`

`src/app.rs` integration and scene tests (3):

- `nurbs_surfaces_docs_scene_builds_nurbs_and_bezier_surfaces`
- `nurbs_sops_cook_real_geometry_and_report_bad_input`
- `obj_gltf_and_bgeo_exports_carry_surface_normals_and_quads`

`help::tests` guards that every new node and parameter has operator and
parameter help.

## Limits

- Degrees above 3 are clamped to 3. Stream does not implement rational
  degree elevation, knot editing UI, trim curves, curve-on-surface, birail,
  boundary, stitch, trim, detach, extend or fillet; the open roadmap items
  stay open.
- Curve and surface tessellation parameterises the whole domain uniformly per
  axis before adaptive refinement; it does not build T-spline or locally
  refined quad meshes. Surfaces become regular quad grids, not arbitrary
  quad-dominant meshes.
- Closed Bezier control rings converted to NURBS become clamped composite
  NURBS with the seam control point repeated at the end, so the loop closes
  geometrically at the seam with C0 there instead of keeping periodic
  continuity. Closed NURBS converted to Bezier keeps its periodic spans.
- Only the first surface payload is used by Convert Surface's result if
  several are present; each payload is converted in turn, but a curve
  payload tessellates to a polyline, not a closed polygon.
- The profile of Surface of Revolution is treated as a control polygon (or
  takes the sampled points of a connected curve), and the default vase is a
  control polygon, not a spline interpolating those points. Skin Loft
  resamples differing input rows by arc length instead of solving a
  compatibility condition.
- Exporters write the tessellated mesh. glTF/OBJ/bgeo do not write the
  parametric `SurfacePrim` payload itself; only scene JSON does. The `u`/`v`
  point attributes are parameters, not a UV layout: exporters do not turn
  them into a `TEXCOORD_0` attribute.
- The viewport draws NURBS and Bezier curve primitives as gold polylines
  through their sampled points with control handles as markers; surfaces are
  shaded from their analytic normals.
