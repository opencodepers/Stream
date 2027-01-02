use super::*;
use crate::nodes::{NodeKind, Value};

fn params(mode: usize) -> Values {
    let mut values = crate::nodes::defaults(NodeKind::CurveSurfaceQuery);
    values.0[P_MODE] = Value::Enum(mode);
    values
}

fn run(inputs: &[Option<&Geometry>], values: &Values) -> Geometry {
    crate::nodes::evaluate(NodeKind::CurveSurfaceQuery, inputs, values)
}

fn line(points: &[Vec3]) -> Geometry {
    let mut geo = Geometry::with_capacity(points.len(), 0);
    for point in points {
        geo.add_point(*point, Vec3::Y, Vec3::ONE, 1.0);
    }
    let ring: Vec<u32> = (0..points.len() as u32).collect();
    geo.topology = Some(Topology {
        prims: vec![TopologyPrim {
            kind: "polyline".to_string(),
            points: ring,
            triangles: Vec::new(),
        }],
    });
    geo
}

fn point_set(points: &[Vec3]) -> Geometry {
    point_output(points)
}

fn nurbs_circle(radius: f32) -> SurfacePrim {
    // Exact rational quadratic circle: four quarter-circle Bezier spans with
    // alternating weights (1, sqrt(2)/2) and cyclic control points.
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let controls = [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(-1.0, 1.0, 0.0),
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(-1.0, -1.0, 0.0),
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(1.0, -1.0, 0.0),
    ]
    .map(|point| point * radius);
    let weights = [1.0, k, 1.0, k, 1.0, k, 1.0, k];
    SurfacePrim::curve("bezier", &controls, Some(&weights), 2, true, 0.002)
        .expect("rational circle")
}

fn plane_surface() -> SurfacePrim {
    let grid = vec![
        Vec3::new(-1.0, 0.0, -1.0),
        Vec3::new(-1.0, 0.0, 1.0),
        Vec3::new(1.0, 0.0, -1.0),
        Vec3::new(1.0, 0.0, 1.0),
    ];
    SurfacePrim::surface("nurbs", &grid, 2, 2, None, 1, 1, false, false, 0.01).expect("plane")
}

fn wavy_patch() -> SurfacePrim {
    let mut grid = Vec::new();
    for iu in 0..4 {
        for iv in 0..4 {
            let x = iu as f32 / 3.0 * 2.0 - 1.0;
            let z = iv as f32 / 3.0 * 2.0 - 1.0;
            let y = 0.35 * (x * 2.0).sin() * (z * 2.0).cos() + 0.2 * x;
            grid.push(Vec3::new(x, y, z));
        }
    }
    SurfacePrim::surface("bezier", &grid, 4, 4, None, 3, 3, false, false, 0.01)
        .expect("Bezier patch")
}

fn wavy_nurbs() -> SurfacePrim {
    let mut grid = Vec::new();
    for iu in 0..5 {
        for iv in 0..5 {
            let x = iu as f32 / 4.0 * 2.0 - 1.0;
            let z = iv as f32 / 4.0 * 2.0 - 1.0;
            let y = 0.3 * (x * 2.2).sin() * (z * 2.2).cos();
            grid.push(Vec3::new(x, y, z));
        }
    }
    SurfacePrim::surface("nurbs", &grid, 5, 5, None, 2, 2, false, false, 0.01)
        .expect("NURBS surface")
}

#[test]
fn closest_point_mode_answers_curve_and_surface_queries_from_position_and_input() {
    let curve_geo = line(&[Vec3::ZERO, Vec3::new(2.0, 0.0, 0.0)]);
    let mut values = params(0);
    values.0[P_POSITION] = Value::Vec3(Vec3::new(1.5, 1.0, 0.0));
    let out = run(&[Some(&curve_geo)], &values);
    assert_eq!(out.point_count(), 1);
    assert!((out.positions[0] - Vec3::new(1.5, 0.0, 0.0)).length() < 1e-4);
    assert!((out.attributes.floats["dist"][0] - 1.0).abs() < 1e-4);
    assert!((out.attributes.floats["u"][0] - 0.75).abs() < 1e-4);
    assert_eq!(out.detail_attributes.strings["target"][0], "curve");

    let queries = point_set(&[Vec3::new(0.5, 2.0, 0.0), Vec3::new(2.5, 0.0, 0.0)]);
    let out = run(&[Some(&curve_geo), Some(&queries)], &values);
    assert_eq!(out.point_count(), 2);
    let u = &out.attributes.floats["u"];
    let dist = &out.attributes.floats["dist"];
    assert!((u[0] - 0.25).abs() < 1e-4, "u {u:?}");
    assert!((u[1] - 1.0).abs() < 1e-4, "u clamps at the end: {u:?}");
    assert!((dist[0] - 2.0).abs() < 1e-4);
    assert!((dist[1] - 0.5).abs() < 1e-4);
    assert!((out.attributes.vectors["closest"][1] - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);

    let plane = plane_surface();
    let plane_geo = crate::nurbs::surface_to_geometry(&plane);
    let mut values = params(0);
    values.0[P_POSITION] = Value::Vec3(Vec3::new(0.2, 3.0, 0.3));
    let out = run(&[Some(&plane_geo)], &values);
    assert_eq!(out.point_count(), 1);
    assert_eq!(out.detail_attributes.strings["target"][0], "surface");
    assert!(
        (out.positions[0] - Vec3::new(0.2, 0.0, 0.3)).length() < 2e-3,
        "closest {:?}",
        out.positions[0]
    );
    assert!((out.attributes.floats["dist"][0] - 3.0).abs() < 2e-3);
    assert!(
        (out.attributes.floats["u"][0] - 0.6).abs() < 0.02,
        "u {}",
        out.attributes.floats["u"][0]
    );
    assert!(
        (out.attributes.floats["v"][0] - 0.65).abs() < 0.02,
        "v {}",
        out.attributes.floats["v"][0]
    );

    let wavy = wavy_patch();
    let wavy_geo = crate::nurbs::surface_to_geometry(&wavy);
    let sample = wavy.eval_surface(0.3, 0.7).unwrap();
    let query = sample.position + sample.normal * 0.15;
    values.0[P_POSITION] = Value::Vec3(query);
    let out = run(&[Some(&wavy_geo)], &values);
    let dist = out.attributes.floats["dist"][0];
    assert!(
        dist <= 0.16,
        "curved closest distance {dist}, position {:?} vs {:?}",
        out.positions[0],
        sample.position
    );
    let direction = (query - out.positions[0]).normalize_or_zero();
    assert!(
        direction.dot(sample.normal) > 0.95,
        "closest point lies along the surface normal: {direction:?} vs {:?}",
        sample.normal
    );
    assert!(
        (out.attributes.floats["u"][0] - 0.3).abs() < 0.1
            && (out.attributes.floats["v"][0] - 0.7).abs() < 0.1,
        "curved closest parameters u={} v={}",
        out.attributes.floats["u"][0],
        out.attributes.floats["v"][0]
    );
}

#[test]
fn straight_line_intersection_reports_parameters_and_flags() {
    let a = line(&[Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)]);
    let b = line(&[Vec3::new(0.2, -1.0, 0.0), Vec3::new(0.2, 1.0, 0.0)]);
    let out = run(&[Some(&a), Some(&b)], &params(1));
    assert_eq!(out.point_count(), 1, "one straight line crossing");
    assert!((out.positions[0] - Vec3::new(0.2, 0.0, 0.0)).length() < 1e-5);
    assert!((out.attributes.floats["u"][0] - 0.6).abs() < 1e-4);
    assert!((out.attributes.floats["v"][0] - 0.5).abs() < 1e-4);
    assert_eq!(out.attributes.floats["hit"][0], 1.0);
    assert_eq!(out.attributes.floats["off"][0], 0.0);
    assert_eq!(out.detail_attributes.floats["hit_count"][0], 1.0);
    assert_eq!(out.detail_attributes.floats["off_count"][0], 0.0);
}

#[test]
fn tangent_intersection_finds_the_touching_point() {
    // A horizontal line tangent to a NURBS circle of radius 2 at (0, 2).
    let circle = nurbs_circle(2.0);
    let circle_geo = crate::nurbs::curve_to_geometry(&circle);
    let tangent = line(&[Vec3::new(-3.0, 2.0, 0.0), Vec3::new(3.0, 2.0, 0.0)]);
    let out = run(&[Some(&tangent), Some(&circle_geo)], &params(1));
    assert!(!out.is_empty(), "tangent hit must be reported");
    let near: Vec<usize> = (0..out.point_count())
        .filter(|index| out.positions[*index].distance(Vec3::new(0.0, 2.0, 0.0)) < 0.05)
        .collect();
    assert_eq!(
        near.len(),
        1,
        "exactly one tangent point: {:?}",
        out.positions
    );
    let hit = near[0];
    assert!(out.positions[hit].y >= 2.0 - 0.01);
    assert_eq!(out.attributes.floats["off"][hit], 0.0);
    assert!(
        (out.attributes.floats["u"][hit] - 0.5).abs() < 0.02,
        "tangent on the straight line at u={}",
        out.attributes.floats["u"][hit]
    );
    let circle_u = out.attributes.floats["v"][hit];
    let on_circle = circle.eval_curve(circle_u).unwrap().position;
    assert!(
        on_circle.distance(Vec3::new(0.0, 2.0, 0.0)) < 0.02,
        "circle parameter {circle_u} gives {on_circle:?}"
    );
}

#[test]
fn parallel_and_no_hit_curves_are_clean_and_extensions_are_flagged_off() {
    let a = line(&[Vec3::new(-1.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)]);
    let parallel = line(&[Vec3::new(-1.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0)]);
    let out = run(&[Some(&a), Some(&parallel)], &params(1));
    assert!(out.is_empty());
    assert_eq!(out.detail_attributes.floats["hit_count"][0], 0.0);
    assert_eq!(out.detail_attributes.floats["intersection_count"][0], 0.0);

    let skew = line(&[Vec3::new(0.0, 2.0, 0.0), Vec3::new(0.0, 3.0, 1.0)]);
    let out = run(&[Some(&a), Some(&skew)], &params(1));
    assert!(out.is_empty(), "skew lines do not intersect");

    // A crossing that only exists on the extension beyond the end of A.
    let beyond = line(&[Vec3::new(2.0, -1.0, 0.0), Vec3::new(2.0, 1.0, 0.0)]);
    let out = run(&[Some(&a), Some(&beyond)], &params(1));
    assert_eq!(out.point_count(), 1, "one off-curve crossing");
    assert!((out.positions[0] - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-4);
    assert_eq!(
        out.attributes.floats["off"][0], 1.0,
        "flagged off the curve"
    );
    assert!(out.attributes.floats["u"][0] > 1.0);
    assert!((out.attributes.floats["v"][0] - 0.5).abs() < 1e-4);
    assert_eq!(out.detail_attributes.floats["hit_count"][0], 0.0);
    assert_eq!(out.detail_attributes.floats["off_count"][0], 1.0);
    assert!(out.positions.iter().all(|p| p.is_finite()));
}

#[test]
fn curve_surface_intersection_reports_curve_uv_and_off_flags() {
    let plane = plane_surface();
    let plane_geo = crate::nurbs::surface_to_geometry(&plane);
    // A vertical line crossing the plane at (0.2, 0, 0.3).
    let crossing = line(&[Vec3::new(0.2, -1.0, 0.3), Vec3::new(0.2, 1.0, 0.3)]);
    for (first, second) in [(&crossing, &plane_geo), (&plane_geo, &crossing)] {
        let out = run(&[Some(first), Some(second)], &params(2));
        assert_eq!(out.point_count(), 1, "one curve/surface crossing");
        assert!(
            (out.positions[0] - Vec3::new(0.2, 0.0, 0.3)).length() < 0.01,
            "crossing {:?}",
            out.positions[0]
        );
        assert!((out.attributes.floats["curveu"][0] - 0.5).abs() < 0.02);
        assert!((out.attributes.floats["u"][0] - 0.6).abs() < 0.03);
        assert!((out.attributes.floats["v"][0] - 0.65).abs() < 0.03);
        assert_eq!(out.attributes.floats["hit"][0], 1.0);
        assert_eq!(out.attributes.floats["off"][0], 0.0);
        assert_eq!(out.detail_attributes.strings["kind"][0], "curve/surface");
    }

    // A parabola that only touches the plane at its vertex (0, 0, 0.3).
    let parabola = line(&[
        Vec3::new(-0.5, 1.0, 0.3),
        Vec3::new(-0.25, 0.25, 0.3),
        Vec3::new(0.0, 0.0, 0.3),
        Vec3::new(0.25, 0.25, 0.3),
        Vec3::new(0.5, 1.0, 0.3),
    ]);
    let out = run(&[Some(&parabola), Some(&plane_geo)], &params(2));
    assert_eq!(out.point_count(), 1, "tangent contact: {:?}", out.positions);
    assert!(out.positions[0].distance(Vec3::new(0.0, 0.0, 0.3)) < 0.01);
    assert_eq!(out.attributes.floats["off"][0], 0.0);

    // A line hovering above the plane has no intersection.
    let above = line(&[Vec3::new(-1.0, 1.0, 0.3), Vec3::new(1.0, 1.0, 0.3)]);
    let out = run(&[Some(&above), Some(&plane_geo)], &params(2));
    assert!(out.is_empty());
    assert_eq!(out.detail_attributes.floats["hit_count"][0], 0.0);

    // Curve crossing a NURBS surface.
    let nurbs = wavy_nurbs();
    let nurbs_geo = crate::nurbs::surface_to_geometry(&nurbs);
    let target = nurbs.eval_surface(0.35, 0.65).unwrap().position;
    let probe = line(&[
        target + Vec3::new(0.0, -2.0, 0.0),
        target + Vec3::new(0.0, 2.0, 0.0),
    ]);
    let out = run(&[Some(&nurbs_geo), Some(&probe)], &params(2));
    assert!(!out.is_empty(), "probe crosses the NURBS surface");
    let best = out
        .positions
        .iter()
        .map(|p| p.distance(target))
        .fold(f32::INFINITY, f32::min);
    assert!(best < 0.05, "nearest hit {best} from {target:?}");
}

#[test]
fn arc_length_of_a_known_circle_and_carve_by_length() {
    let radius = 2.0f32;
    let circumference = TAU * radius;
    let circle = nurbs_circle(radius);
    let circle_geo = crate::nurbs::curve_to_geometry(&circle);
    let out = run(&[Some(&circle_geo)], &params(3));
    let total = out.detail_attributes.floats["curve_length"][0];
    assert!(
        (total - circumference).abs() / circumference < 0.005,
        "circle arc length {total} vs {circumference}"
    );
    assert_eq!(out.detail_attributes.floats["curve_count"][0], 1.0);
    let arclength = &out.attributes.floats["arclength"];
    assert_eq!(arclength.len(), out.point_count());
    let max_arc = arclength.iter().copied().fold(0.0f32, f32::max);
    assert!(
        (max_arc - circumference).abs() / circumference < 0.005,
        "max arclength {max_arc}"
    );
    for value in arclength {
        assert!(value.is_finite() && *value >= 0.0);
    }

    // A 720-segment polygon circle measures its real polyline length.
    let points: Vec<Vec3> = (0..720)
        .map(|index| {
            let angle = TAU * index as f32 / 720.0;
            Vec3::new(angle.cos() * radius, angle.sin() * radius, 0.0)
        })
        .collect();
    let poly_geo = line(&points);
    let poly_out = run(&[Some(&poly_geo)], &params(3));
    let poly_length = poly_out.detail_attributes.floats["curve_length"][0];
    assert!(
        (poly_length - circumference).abs() / circumference < 0.005,
        "polygon circle length {poly_length}"
    );

    // Carve the portion between arc length 1 and 3: exactly 2 units long.
    let mut values = params(4);
    values.0[P_START] = Value::Float(1.0);
    values.0[P_END] = Value::Float(3.0);
    let carved = run(&[Some(&circle_geo)], &values);
    assert_eq!(carved.detail_attributes.floats["carve_count"][0], 1.0);
    let carved_length = carved.detail_attributes.floats["carve_length"][0];
    assert!(
        (carved_length - 2.0).abs() < 0.02,
        "carved arc length {carved_length}"
    );
    let carved_arc = &carved.attributes.floats["arclength"];
    assert!((carved_arc[0]).abs() < 1e-4);
    assert!(
        (carved_arc[carved_arc.len() - 1] - 2.0).abs() < 0.02,
        "carved arclength column ends at 2: {carved_arc:?}"
    );
    for point in &carved.positions {
        assert!(
            (point.length() - radius).abs() < 0.02,
            "carved point off the circle: {point:?}"
        );
    }
    // Carving the same length from a polygon circle keeps its physical
    // length too (not an index fraction).
    let poly_carved = run(&[Some(&poly_geo)], &values);
    let poly_carve = poly_carved.detail_attributes.floats["carve_length"][0];
    assert!(
        (poly_carve - 2.0).abs() < 0.02,
        "polygon carve length {poly_carve}"
    );
    // End before Start reports a clear error instead of an empty mesh.
    values.0[P_START] = Value::Float(3.0);
    values.0[P_END] = Value::Float(1.0);
    crate::cook::begin("carve_error");
    let bad = run(&[Some(&circle_geo)], &values);
    crate::cook::end();
    assert!(bad.is_empty());
    assert!(
        crate::cook::error_for("carve_error")
            .unwrap_or_default()
            .contains("must be greater than Start")
    );
}

#[test]
fn frames_along_a_curve_do_not_flip_and_twist_rotates_them() {
    let controls = [
        Vec3::new(1.5, -1.2, 0.0),
        Vec3::new(1.2, -0.4, 0.9),
        Vec3::new(0.0, 0.3, 0.0),
        Vec3::new(-1.2, 0.9, -0.9),
        Vec3::new(-1.5, 1.6, 0.0),
    ];
    let prim = SurfacePrim::curve("nurbs", &controls, None, 3, false, 0.005).expect("3D curve");
    let curve = curve_from_analytic(&prim).expect("sampled curve");
    let up = Vec3::new(0.2, 0.4, 1.0);
    let frames = curve_frames(&curve, 64, up, 0.0);
    assert_eq!(frames.len(), 64);
    for pair in frames.windows(2) {
        assert!(
            pair[0].tangent.dot(pair[1].tangent) > 0.95,
            "tangents stay continuous"
        );
        assert!(
            pair[0].normal.dot(pair[1].normal) > 0.8,
            "frame normal flips: {}",
            pair[0].normal.dot(pair[1].normal)
        );
        assert!(
            pair[0].up.dot(pair[1].up) > 0.8,
            "frame up flips: {}",
            pair[0].up.dot(pair[1].up)
        );
    }
    for frame in &frames {
        assert!(frame.tangent.dot(frame.normal).abs() < 1e-3);
        assert!(frame.tangent.dot(frame.up).abs() < 1e-3);
        assert!(frame.normal.dot(frame.up).abs() < 1e-3);
        assert!((frame.normal.length() - 1.0).abs() < 1e-3);
        assert!((frame.up.length() - 1.0).abs() < 1e-3);
    }
    // Frames follow real arc length from the curve start to its end.
    assert!(frames[0].arclength.abs() < 1e-5);
    assert!((frames[63].arclength - curve.length).abs() < 1e-4);
    let start = prim.eval_curve(0.0).unwrap();
    assert!(frames[0].position.distance(start.position) < 1e-3);

    // A 90 degree twist rotates the tip frame around its tangent.
    let twisted = curve_frames(&curve, 64, up, 90.0);
    let last = 63;
    assert!(twisted[last].tangent.dot(frames[last].tangent) > 0.999);
    assert!(
        twisted[last].normal.dot(frames[last].normal).abs() < 0.1,
        "90 degree twist turns the normal: {}",
        twisted[last].normal.dot(frames[last].normal)
    );
    assert!(twisted[last].up.dot(frames[last].up).abs() < 0.1);
    assert!(twisted[0].normal.dot(frames[0].normal).abs() > 0.999);

    // SOP Frames mode writes the frame attributes as points.
    let geo = crate::nurbs::curve_to_geometry(&prim);
    let mut values = params(5);
    values.0[P_SAMPLES] = Value::Int(16);
    values.0[P_TWIST] = Value::Float(90.0);
    let out = run(&[Some(&geo)], &values);
    assert_eq!(out.point_count(), 16);
    assert_eq!(out.detail_attributes.floats["frame_count"][0], 16.0);
    assert_eq!(out.attributes.vectors["tangent"].len(), 16);
    assert_eq!(out.attributes.vectors["normal"].len(), 16);
    assert_eq!(out.attributes.vectors["up"].len(), 16);
    for pair in out.attributes.vectors["normal"].windows(2) {
        assert!(pair[0].dot(pair[1]) > 0.8);
    }
}

#[test]
fn curvature_matches_known_radius_curves_and_surfaces() {
    let radius = 2.0f32;
    // Polygon circle: Menger curvature along the polyline is 1 / radius.
    let points: Vec<Vec3> = (0..720)
        .map(|index| {
            let angle = TAU * index as f32 / 720.0;
            Vec3::new(angle.cos() * radius, angle.sin() * radius, 0.0)
        })
        .collect();
    let poly = polyline_curve(points, true).expect("polygon circle");
    let poly_k = curve_curvature(&poly, 0.25);
    assert!(
        (poly_k - 1.0 / radius).abs() < 5e-3,
        "polygon circle curvature {poly_k}"
    );

    // Analytic NURBS circle: derivative curvature is 1 / radius.
    let circle = nurbs_circle(radius);
    let analytic = curve_from_analytic(&circle).expect("analytic circle");
    for t in [0.1f32, 0.25, 0.4, 0.75] {
        let k = curve_curvature(&analytic, t);
        assert!(
            (k - 1.0 / radius).abs() < 0.02,
            "NURBS circle curvature at {t}: {k}"
        );
    }

    // Analytic surface: a cylinder of radius 0.6 has mean curvature
    // 1 / (2 r) and Gaussian curvature 0.
    let cylinder = crate::nurbs::revolve_surface(
        &[Vec3::new(0.6, -0.8, 0.0), Vec3::new(0.6, 0.8, 0.0)],
        1,
        360.0,
        0.01,
    )
    .expect("cylinder");
    let expected = 1.0 / 1.2;
    let (mean, gauss) = surface_curvature(&cylinder, 0.3, 0.4);
    assert!(
        (mean - expected).abs() < 0.05,
        "cylinder mean curvature {mean}"
    );
    assert!(gauss.abs() < 0.05, "cylinder Gaussian curvature {gauss}");

    // SOP Curvature mode writes attributes on the tessellated surface.
    let geo = crate::nurbs::surface_to_geometry(&cylinder);
    let out = run(&[Some(&geo)], &params(6));
    let curvature = &out.attributes.floats["curvature"];
    assert_eq!(curvature.len(), out.point_count());
    assert_eq!(out.attributes.floats["gaussian"].len(), out.point_count());
    let near = curvature
        .iter()
        .filter(|value| (**value - expected).abs() < 0.08)
        .count();
    assert!(
        near * 2 > curvature.len(),
        "most mesh points keep the analytic cylinder curvature: {near}/{}",
        curvature.len()
    );
    assert_eq!(
        out.detail_attributes.floats["curvature_points"][0] as usize,
        out.point_count()
    );

    // Attribute Visualise shows the curvature and Merge keeps its legend.
    let visual = crate::sop_attr::attribute_visualise(&out, "curvature", 0, 0, 0.0, 1.0, true);
    assert_eq!(
        visual.detail_attributes.strings["visualise_name"][0],
        "curvature"
    );
    assert!(
        visual.colors.iter().any(|color| color.x > 0.6),
        "heat colours reach the points"
    );
    let line_geo = line(&[Vec3::ZERO, Vec3::X]);
    let merged = Geometry::merged(&[&visual, &line_geo]);
    assert_eq!(
        merged.detail_attributes.strings["visualise_name"][0], "curvature",
        "Merge keeps the visualiser legend name"
    );

    // Discrete mesh curvature: a tessellated sphere has mean curvature 1/r.
    let sphere = crate::geometry::sphere_mesh(1.0, 24);
    let (mesh_mean, _mesh_gauss) = mesh_curvature(&sphere);
    let mut values: Vec<f32> = mesh_mean.iter().copied().filter(|v| *v > 0.0).collect();
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = values.get(values.len() / 2).copied().unwrap_or(0.0);
    assert!(
        (median - 1.0).abs() < 0.25,
        "sphere mesh median mean curvature {median} (samples {})",
        values.len()
    );
}

#[test]
fn evaluate_mode_matches_nurbs_and_bezier_parameter_evaluation() {
    // NURBS surface
    let nurbs = wavy_nurbs();
    let nurbs_geo = crate::nurbs::surface_to_geometry(&nurbs);
    let mut values = params(7);
    values.0[P_U] = Value::Float(0.3);
    values.0[P_V] = Value::Float(0.7);
    let out = run(&[Some(&nurbs_geo)], &values);
    assert_eq!(out.point_count(), 1);
    let expect = nurbs.eval_surface(0.3, 0.7).unwrap();
    assert!((out.positions[0] - expect.position).length() < 1e-4);
    assert!(out.attributes.vectors["normal"][0].dot(expect.normal).abs() > 0.999);
    assert!((out.attributes.vectors["tangent"][0] - expect.tangent_u).length() < 1e-4);
    assert!((out.attributes.vectors["tangentv"][0] - expect.tangent_v).length() < 1e-4);
    assert_eq!(out.attributes.floats["off"][0], 0.0);
    assert_eq!(out.detail_attributes.strings["surface_kind"][0], "nurbs");

    // Bezier patch with two query points carrying u and v attributes.
    let patch = wavy_patch();
    let patch_geo = crate::nurbs::surface_to_geometry(&patch);
    let mut queries = Geometry::with_capacity(2, 0);
    queries.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
    queries.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
    queries
        .attributes
        .floats
        .insert("u".to_string(), vec![0.2, 0.8]);
    queries
        .attributes
        .floats
        .insert("v".to_string(), vec![0.4, 0.6]);
    let out = run(&[Some(&patch_geo), Some(&queries)], &params(7));
    assert_eq!(out.point_count(), 2);
    for (index, (u, v)) in [(0.2f32, 0.4f32), (0.8, 0.6)].into_iter().enumerate() {
        let expect = patch.eval_surface(u, v).unwrap();
        assert!(
            out.positions[index].distance(expect.position) < 1e-4,
            "patch point {index}"
        );
        assert!((out.attributes.floats["u"][index] - u).abs() < 1e-6);
        assert!((out.attributes.floats["v"][index] - v).abs() < 1e-6);
        assert_eq!(out.attributes.floats["off"][index], 0.0);
    }
    assert_eq!(out.detail_attributes.strings["surface_kind"][0], "bezier");

    // Out-of-range parameters clamp and are flagged off.
    let mut values = params(7);
    values.0[P_U] = Value::Float(1.35);
    values.0[P_V] = Value::Float(-0.25);
    let out = run(&[Some(&patch_geo)], &values);
    let expect = patch.eval_surface(1.0, 0.0).unwrap();
    assert!(out.positions[0].distance(expect.position) < 1e-4);
    assert_eq!(out.attributes.floats["off"][0], 1.0);
    assert_eq!(out.detail_attributes.floats["off_count"][0], 1.0);

    // Curve parameter evaluation: NURBS circle at u = 0.25.
    let circle = nurbs_circle(1.0);
    let circle_geo = crate::nurbs::curve_to_geometry(&circle);
    let mut values = params(7);
    values.0[P_U] = Value::Float(0.25);
    let out = run(&[Some(&circle_geo)], &values);
    let expect = circle.eval_curve(0.25).unwrap();
    assert!(out.positions[0].distance(expect.position) < 1e-4);
    assert!(out.positions[0].distance(Vec3::new(0.0, 1.0, 0.0)) < 0.02);
    assert!(
        out.attributes.vectors["tangent"][0]
            .dot(expect.tangent)
            .abs()
            > 0.999
    );
}

#[test]
fn query_reports_missing_inputs_and_bad_targets() {
    crate::cook::begin("query_missing");
    let out = run(&[None], &params(0));
    crate::cook::end();
    assert!(out.is_empty());
    assert!(
        crate::cook::error_for("query_missing")
            .unwrap_or_default()
            .contains("input 1 is not connected")
    );

    let line_geo = line(&[Vec3::ZERO, Vec3::X]);
    crate::cook::begin("query_curve_surface");
    let out = run(&[Some(&line_geo)], &params(1));
    crate::cook::end();
    assert!(out.is_empty());
    assert!(
        crate::cook::error_for("query_curve_surface")
            .unwrap_or_default()
            .contains("input 2 is not connected")
    );

    let plane_geo = crate::nurbs::surface_to_geometry(&plane_surface());
    crate::cook::begin("query_arc");
    let out = run(&[Some(&plane_geo)], &params(3));
    crate::cook::end();
    assert!(out.is_empty());
    assert!(
        crate::cook::error_for("query_arc")
            .unwrap_or_default()
            .contains("no curves")
    );

    crate::cook::begin("query_eval");
    let out = run(&[Some(&plane_geo)], &params(7));
    crate::cook::end();
    assert!(crate::cook::error_for("query_eval").is_none());
    assert_eq!(out.point_count(), 1);

    crate::cook::begin("query_eval_bad");
    let out = run(&[Some(&line_geo)], &params(7));
    crate::cook::end();
    assert!(out.is_empty());
    assert!(
        crate::cook::error_for("query_eval_bad")
            .unwrap_or_default()
            .contains("NURBS or Bezier")
    );

    crate::cook::begin("query_intersect_missing");
    let out = run(&[Some(&line_geo)], &params(2));
    crate::cook::end();
    assert!(out.is_empty());
    assert!(
        crate::cook::error_for("query_intersect_missing")
            .unwrap_or_default()
            .contains("input 2 is not connected")
    );
}

#[test]
fn curve_surface_query_cooks_through_the_graph() {
    use crate::graph::Graph;

    let mut graph = Graph::new();
    let surface = graph.add_node(NodeKind::NurbsSurface, [0.0, 0.0]);
    let curve = graph.add_node(NodeKind::NurbsCurve, [0.0, 140.0]);
    if let Some(node) = graph.node_mut(curve) {
        node.params.0[0] =
            Value::Text("0, -2, 0.2; 0, -0.6, 0.2; 0, 0.6, 0.2; 0, 2, 0.2".to_string());
        node.params.0[1] = Value::Int(2);
        node.params.0[2] = Value::Bool(false);
        node.params.0[4] = Value::Float(0.004);
    }
    let query = graph.add_node(NodeKind::CurveSurfaceQuery, [220.0, 0.0]);
    graph.connect(surface, query, 0);
    graph.connect(curve, query, 1);
    if let Some(node) = graph.node_mut(query) {
        node.params.0[P_MODE] = Value::Enum(2);
    }
    graph.touch(query);
    graph.set_display(Some(query));
    let out = graph.evaluate().expect("query cooks");
    assert!(!out.is_empty(), "the line crosses the wavy NURBS sheet");
    assert!(
        out.detail_attributes.floats["hit_count"][0] >= 1.0,
        "hits: {:?}",
        out.detail_attributes
    );
    assert_eq!(out.detail_attributes.strings["kind"][0], "curve/surface");
    assert_eq!(out.attributes.floats["u"].len(), out.point_count());
    assert_eq!(out.attributes.floats["v"].len(), out.point_count());
    assert_eq!(out.attributes.floats["curveu"].len(), out.point_count());

    // Curvature mode through the graph on the same surface.
    let curvature = graph.add_node(NodeKind::CurveSurfaceQuery, [220.0, 140.0]);
    graph.connect(surface, curvature, 0);
    if let Some(node) = graph.node_mut(curvature) {
        node.params.0[P_MODE] = Value::Enum(6);
    }
    graph.touch(curvature);
    graph.set_display(Some(curvature));
    let out = graph.evaluate().expect("curvature cooks");
    assert!(out.attributes.floats.contains_key("curvature"));
    assert!(out.attributes.floats.contains_key("gaussian"));
    assert!(out.detail_attributes.floats["curvature_points"][0] > 10.0);
}
