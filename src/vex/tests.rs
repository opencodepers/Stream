//! VEX tests. Most snippets live as files under `tests/vex`; each file states
//! its run mode and expected values in comments so the snippet stays valid VEX.

use std::fs;
use std::path::{Path, PathBuf};

use glam::Vec3;

use super::{RunContext, RunMode, VexError, run_with};
use crate::geometry::Geometry;

fn fixture() -> Geometry {
    let mut geometry = Geometry::new();
    geometry.positions = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ];
    geometry.normals = vec![Vec3::Z, Vec3::Z, Vec3::Z];
    geometry.colors = vec![
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.0, 0.0, 1.0),
    ];
    geometry.pscale = vec![1.0, 2.0, 3.0];
    geometry.indices = vec![0, 1, 2];
    geometry
        .attributes
        .floats
        .insert("id".into(), vec![10.0, 20.0, 30.0]);
    geometry
        .attributes
        .vectors
        .insert("uv".into(), vec![Vec3::ZERO, Vec3::X, Vec3::Y]);
    geometry.attributes.vectors.insert(
        "v".into(),
        vec![
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::ZERO,
        ],
    );
    geometry
        .vertex_attributes
        .vectors
        .insert("Cd".into(), vec![Vec3::X, Vec3::Y, Vec3::Z]);
    geometry
        .prim_attributes
        .vectors
        .insert("Cd".into(), vec![Vec3::ONE]);
    geometry
}

fn context() -> RunContext {
    RunContext {
        frame: 25.0,
        time: 1.0,
        channels: vec![
            ("amount".to_string(), 2.5),
            ("count".to_string(), 4.0),
            ("ramp".to_string(), 1.0),
            ("ramp_end".to_string(), 3.0),
        ],
        chop: None,
        cop: None,
    }
}

#[derive(Debug)]
enum ExpectedValue {
    Scalar(f64),
    List(Vec<f64>),
}

#[derive(Debug)]
struct Expectation {
    name: String,
    element: usize,
    value: ExpectedValue,
}

fn parse_expectation(line: &str) -> Option<Expectation> {
    let (left, right) = line.split_once('=')?;
    let left = left.trim();
    let (name, element) = match left.split_once('@') {
        Some((name, index)) => (name.trim().to_string(), index.trim().parse().ok()?),
        None => (left.to_string(), 0),
    };
    let right = right.trim();
    let value = if right.starts_with('[') {
        let body = right.trim_start_matches('[').trim_end_matches(']');
        ExpectedValue::List(
            body.split(|character: char| character == ',' || character.is_whitespace())
                .filter(|part| !part.is_empty())
                .filter_map(|part| part.parse::<f64>().ok())
                .collect(),
        )
    } else {
        let parts: Vec<&str> = right
            .split(|character: char| character == ',' || character.is_whitespace())
            .filter(|part| !part.is_empty())
            .collect();
        if parts.len() > 1 {
            ExpectedValue::List(
                parts
                    .iter()
                    .filter_map(|part| part.parse::<f64>().ok())
                    .collect(),
            )
        } else {
            ExpectedValue::Scalar(right.split_whitespace().next()?.parse().ok()?)
        }
    };
    Some(Expectation {
        name,
        element,
        value,
    })
}

fn attribute_values(
    geometry: &Geometry,
    mode: RunMode,
    name: &str,
    element: usize,
) -> Option<Vec<f64>> {
    match (mode, name) {
        (_, "P") if mode != RunMode::Primitives => geometry
            .positions
            .get(element)
            .map(|value| vec![value.x as f64, value.y as f64, value.z as f64]),
        (RunMode::Primitives, "P") => {
            let base = element * 3;
            if base + 2 >= geometry.indices.len() {
                return None;
            }
            let mut center = Vec3::ZERO;
            for offset in 0..3 {
                center += geometry.positions[geometry.indices[base + offset] as usize];
            }
            let center = center / 3.0;
            Some(vec![center.x as f64, center.y as f64, center.z as f64])
        }
        (RunMode::Points, "Cd") | (RunMode::Points, "N") | (RunMode::Points, "pscale") => {
            let values = match name {
                "Cd" => geometry.colors.get(element).copied(),
                "N" => geometry.normals.get(element).copied(),
                _ => geometry
                    .pscale
                    .get(element)
                    .map(|value| Vec3::splat(*value)),
            }?;
            Some(if name == "pscale" {
                vec![values.x as f64]
            } else {
                vec![values.x as f64, values.y as f64, values.z as f64]
            })
        }
        _ => {
            let attributes = match mode {
                RunMode::Points => &geometry.attributes,
                RunMode::Vertices => &geometry.vertex_attributes,
                RunMode::Primitives => &geometry.prim_attributes,
                RunMode::Detail => &geometry.detail_attributes,
            };
            if let Some(value) = attributes
                .floats
                .get(name)
                .and_then(|column| column.get(element))
            {
                return Some(vec![*value as f64]);
            }
            if let Some(value) = attributes
                .vectors
                .get(name)
                .and_then(|column| column.get(element))
            {
                return Some(vec![value.x as f64, value.y as f64, value.z as f64]);
            }
            if let Some(values) = attributes.array(name, element) {
                return Some(values.iter().map(|value| *value as f64).collect());
            }
            if let Some(values) = attributes.vector_array(name, element) {
                let mut out = Vec::new();
                for value in values {
                    out.extend([value.x as f64, value.y as f64, value.z as f64]);
                }
                return Some(out);
            }
            None
        }
    }
}

fn run_snippet(path: &Path) {
    let source = fs::read_to_string(path).unwrap_or_else(|error| {
        panic!("could not read {}: {error}", path.display());
    });
    let mut mode = RunMode::Points;
    let mut expectations = Vec::new();
    for line in source.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("// @run ") {
            mode = match rest.trim() {
                "points" => RunMode::Points,
                "primitives" => RunMode::Primitives,
                "vertices" => RunMode::Vertices,
                "detail" => RunMode::Detail,
                other => panic!("{}: unknown run mode {other}", path.display()),
            };
        } else if let Some(rest) = line.strip_prefix("// @expect ") {
            if let Some(expectation) = parse_expectation(rest) {
                expectations.push(expectation);
            } else {
                panic!("{}: bad expectation {rest:?}", path.display());
            }
        }
    }
    assert!(
        !expectations.is_empty(),
        "{} has no @expect lines",
        path.display()
    );
    let geometry = fixture();
    let out = run_with(&source, &geometry, mode, &context()).unwrap_or_else(|error| {
        panic!("{} failed: {error}", path.display());
    });
    for expectation in expectations {
        let actual = attribute_values(&out, mode, &expectation.name, expectation.element)
            .unwrap_or_else(|| {
                panic!(
                    "{}: no output attribute {} at element {}",
                    path.display(),
                    expectation.name,
                    expectation.element
                )
            });
        match &expectation.value {
            ExpectedValue::Scalar(expected) => {
                assert_eq!(
                    actual.len(),
                    1,
                    "{}: {} is not a scalar",
                    path.display(),
                    expectation.name
                );
                assert!(
                    (actual[0] - expected).abs() < 1e-4,
                    "{}: {}@{} = {}, expected {}",
                    path.display(),
                    expectation.name,
                    expectation.element,
                    actual[0],
                    expected
                );
            }
            ExpectedValue::List(expected) => {
                assert_eq!(
                    actual.len(),
                    expected.len(),
                    "{}: {}@{} has {} values, expected {}",
                    path.display(),
                    expectation.name,
                    expectation.element,
                    actual.len(),
                    expected.len()
                );
                for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
                    assert!(
                        (actual - expected).abs() < 1e-4,
                        "{}: {}@{}[{index}] = {actual}, expected {expected}",
                        path.display(),
                        expectation.name,
                        expectation.element
                    );
                }
            }
        }
    }
}

#[test]
fn snippets() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/vex");
    let mut files: Vec<PathBuf> = fs::read_dir(&folder)
        .unwrap_or_else(|error| panic!("could not read {}: {error}", folder.display()))
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("vex"))
        .collect();
    files.sort();
    assert!(
        files.len() >= 40,
        "expected at least 40 VEX snippets, found {}",
        files.len()
    );
    for file in files {
        run_snippet(&file);
    }
}

#[test]
fn compile_error_has_line_and_column() {
    let error = run_with("int x = ;", &fixture(), RunMode::Points, &context()).unwrap_err();
    match error {
        VexError::Compile { line, column, .. } => {
            assert_eq!(line, 1);
            assert!(column >= 8, "column was {column}");
        }
        other => panic!("expected a compile error, got {other:?}"),
    }
}

#[test]
fn compile_error_on_later_line() {
    let error = run_with(
        "int x = 1;\nfloat y = @P.x;\nint z = ;",
        &fixture(),
        RunMode::Points,
        &context(),
    )
    .unwrap_err();
    match error {
        VexError::Compile { line, .. } => assert_eq!(line, 3),
        other => panic!("expected a compile error, got {other:?}"),
    }
}

#[test]
fn bad_attribute_is_a_runtime_error() {
    let error = run_with(
        "float value = @missing;",
        &fixture(),
        RunMode::Points,
        &context(),
    )
    .unwrap_err();
    assert!(error.message().contains("missing"), "{error}");
    match error {
        VexError::Runtime { element, .. } => assert_eq!(element, Some(0)),
        other => panic!("expected a runtime error, got {other:?}"),
    }
}

#[test]
fn division_by_zero_is_a_runtime_error() {
    let error = run_with(
        "float x = 1.0 / 0.0;",
        &fixture(),
        RunMode::Points,
        &context(),
    )
    .unwrap_err();
    assert!(error.message().contains("division by zero"), "{error}");
}

#[test]
fn array_bounds_is_a_runtime_error() {
    let error = run_with(
        "int a[] = {1, 2};\nint x = a[5];",
        &fixture(),
        RunMode::Points,
        &context(),
    )
    .unwrap_err();
    assert!(error.message().contains("out of range"), "{error}");
}

#[test]
fn addpoint_and_addprim_build_geometry() {
    let out = run_with(
        "int p = addpoint(0, {5, 5, 5});\nint t = addprim(0, \"poly\", 0, 1, p);\n@prim = t;",
        &fixture(),
        RunMode::Detail,
        &context(),
    )
    .unwrap();
    assert_eq!(out.point_count(), 4, "one new point");
    assert_eq!(out.tri_count(), 2, "one new triangle");
    assert_eq!(out.positions[3], Vec3::new(5.0, 5.0, 5.0));
    assert_eq!(&out.indices[3..], &[0, 1, 3]);
    assert_eq!(out.colors.len(), 4, "every point column keeps its length");
    assert_eq!(out.normals.len(), 4);
}

#[test]
fn addprim_refuses_a_quad_and_names_the_limit() {
    let error = run_with(
        "addprim(0, \"poly\", 0, 1, 2, 2);",
        &fixture(),
        RunMode::Detail,
        &context(),
    )
    .unwrap_err();
    assert!(
        error.message().contains("three points"),
        "{error}: the error should name the limit"
    );
}

#[test]
fn structs_keep_their_fields_and_types() {
    let source = "struct Pair { int count; vector pos; }\nPair p = Pair(3, {1, 2, 3});\np.pos.y = 9.0;\n@count = p.count;\n@pos = p.pos;";
    let out = run_with(source, &fixture(), RunMode::Points, &context()).unwrap();
    assert_eq!(out.attributes.floats["count"][0], 3.0);
    let pos = out.attributes.vectors["pos"][0];
    assert_eq!(pos, Vec3::new(1.0, 9.0, 3.0));
}

#[test]
fn a_struct_constructor_needs_every_field() {
    let error = run_with(
        "struct Pair { int count; vector pos; }\nPair p = Pair(1);",
        &fixture(),
        RunMode::Detail,
        &context(),
    )
    .unwrap_err();
    assert!(error.message().contains("takes 2 values"), "{error}");
}

#[test]
fn a_field_that_does_not_exist_is_a_runtime_error() {
    let error = run_with(
        "struct Pair { int count; }\nPair p = Pair(1);\n@value = p.missing;",
        &fixture(),
        RunMode::Detail,
        &context(),
    )
    .unwrap_err();
    assert!(error.message().contains("no field missing"), "{error}");
}

#[test]
fn a_snippet_is_parsed_once_per_source() {
    super::clear_compiled();
    let source = "@parsed = 1.0;";
    run_with(source, &fixture(), RunMode::Points, &context()).unwrap();
    run_with(source, &fixture(), RunMode::Points, &context()).unwrap();
    assert_eq!(super::parse_count(), 1, "the second cook reuses the tree");
    run_with("@parsed = 2.0;", &fixture(), RunMode::Points, &context()).unwrap();
    assert_eq!(super::parse_count(), 2, "a new source is parsed");
}

#[test]
fn a_broken_snippet_is_not_cached() {
    super::clear_compiled();
    let error = run_with("int x = ;", &fixture(), RunMode::Detail, &context()).unwrap_err();
    assert!(matches!(error, VexError::Compile { .. }));
    run_with("int x = ;", &fixture(), RunMode::Detail, &context()).unwrap_err();
    assert_eq!(super::parse_count(), 2, "a failed parse is tried again");
}

#[test]
fn empty_snippet_leaves_geometry_unchanged() {
    let geometry = fixture();
    let out = run_with("", &geometry, RunMode::Points, &context()).unwrap();
    assert_eq!(out.positions, geometry.positions);
    assert_eq!(out.colors, geometry.colors);
    assert_eq!(out.indices, geometry.indices);
}
