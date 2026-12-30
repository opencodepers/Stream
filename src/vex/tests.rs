//! VEX tests. Most snippets live as files under `tests/vex`; each file states
//! its run mode and expected values in comments so the snippet stays valid VEX.

use std::fs;
use std::path::{Path, PathBuf};

use glam::Vec3;

use super::{
    CvexProgram, LightInput, LightProgram, RunContext, RunMode, SurfaceInput, SurfaceProgram,
    VexError, run_cop, run_with,
};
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
        ramp: vec![(0.0, 0.0), (1.0, 1.0)],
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

/// Run a closure with a fixed engine choice on this thread.
fn with_engine<T>(bytecode: bool, run: impl FnOnce() -> T) -> T {
    super::set_bytecode_enabled(bytecode);
    let result = run();
    super::clear_bytecode_override();
    result
}

fn assert_geometry_matches(interp: &Geometry, bytecode: &Geometry, label: &str) {
    let interp_value = serde_json::to_value(interp).expect("geometry serializes");
    let bytecode_value = serde_json::to_value(bytecode).expect("geometry serializes");
    assert_eq!(
        interp_value, bytecode_value,
        "{label}: bytecode geometry differs from the interpreter"
    );
}

fn assert_same_result<T: std::fmt::Debug>(
    label: &str,
    interp: Result<T, VexError>,
    bytecode: Result<T, VexError>,
) {
    match (interp, bytecode) {
        (Ok(interp), Ok(bytecode)) => assert_eq!(
            format!("{interp:?}"),
            format!("{bytecode:?}"),
            "{label}: bytecode result differs from the interpreter"
        ),
        (Err(interp), Err(bytecode)) => {
            assert_eq!(interp, bytecode, "{label}: bytecode error differs")
        }
        (interp, bytecode) => {
            panic!("{label}: engines disagree: interpreter={interp:?}, bytecode={bytecode:?}")
        }
    }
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
    let context = context();
    let interpreter = with_engine(false, || run_with(&source, &geometry, mode, &context));
    let bytecode = with_engine(true, || run_with(&source, &geometry, mode, &context));
    let out = interpreter.unwrap_or_else(|error| {
        panic!("{} failed: {error}", path.display());
    });
    let byte_out = bytecode.unwrap_or_else(|error| {
        panic!("{} failed under bytecode: {error}", path.display());
    });
    assert_geometry_matches(&out, &byte_out, &path.display().to_string());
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

#[test]
fn disassembly_shows_register_instructions() {
    let source = "struct Pair { int count; }\nPair p = Pair(2);\nfloat total = 0;\nfor (int i = 0; i < 3; i++) {\n    total += p.count;\n}\n@P.y += total;";
    let text = super::disassemble(source).expect("snippet compiles");
    assert!(text.contains("function <main>"), "{text}");
    assert!(text.contains("tick"), "{text}");
    assert!(text.contains("jump_if_false"), "{text}");
    assert!(text.contains("store @P"), "{text}");
    assert!(text.contains("struct Pair"), "{text}");
    assert!(
        !text.contains("18446744073709551615"),
        "jump was not patched:\n{text}"
    );
    assert!(
        super::disassemble("int x = ;").is_err(),
        "a broken snippet has no disassembly"
    );
}

#[test]
fn bytecode_matches_interpreter_errors() {
    let cases: &[(&str, RunMode)] = &[
        ("float x = 1.0 / 0.0;\n@result = x;", RunMode::Points),
        ("float value = @missing;\n@result = value;", RunMode::Points),
        (
            "int a[] = {1, 2};\nint x = a[5];\n@result = x;",
            RunMode::Points,
        ),
        ("int x = missing + 1;\n@result = x;", RunMode::Points),
        ("int x = 1;\nbreak;\n@result = x;", RunMode::Points),
        ("continue;", RunMode::Points),
        (
            "foreach (int x : 3) {\n    @result = x;\n}",
            RunMode::Points,
        ),
        (
            "int f(int a) { return a; }\n@result = f();",
            RunMode::Points,
        ),
        (
            "int f(int a) { return a; }\n@result = f(1, 2, 3);",
            RunMode::Points,
        ),
        (
            "float x = point(0, \"P\", 99).x;\n@result = x;",
            RunMode::Points,
        ),
        (
            "int x = point(0, \"P\", 99);\n@result = x;",
            RunMode::Points,
        ),
        (
            "struct Pair { int x; }\nPair p = Pair(1);\n@result = p.missing;",
            RunMode::Points,
        ),
        (
            "struct Pair { int x; }\nPair p = Pair(1, 2);\n@result = p.x;",
            RunMode::Points,
        ),
        ("string s = \"abc\";\n@result = s[9];", RunMode::Points),
        ("@P = \"oops\";", RunMode::Points),
        ("vector v = {1, 2, 3};\n@result = v[7];", RunMode::Points),
        (
            "dict d = {\"a\": 1};\n@result = d[\"missing\"];",
            RunMode::Points,
        ),
        (
            "int a[] = {1, 2};\na[5] = 3;\n@result = a[0];",
            RunMode::Points,
        ),
        ("int x = ;", RunMode::Points),
        ("@result = 1.0 + ;", RunMode::Points),
        (
            "int x = 1;\nfloat y = @P.z;\n@result = y;\nint z = ;",
            RunMode::Detail,
        ),
    ];
    for (index, (source, mode)) in cases.iter().enumerate() {
        let geometry = fixture();
        let context = context();
        let interp = with_engine(false, || run_with(source, &geometry, *mode, &context));
        let bytecode = with_engine(true, || run_with(source, &geometry, *mode, &context));
        match (&interp, &bytecode) {
            (Err(_), Err(_)) => {}
            other => panic!("case {index} should be an error: {other:?}"),
        }
        assert_same_result(&format!("error case {index}: {source}"), interp, bytecode);
    }
}

#[test]
fn bytecode_matches_interpreter_for_cvex_points_and_surface() {
    let source = "struct Pair { int count; float scale; }\nfloat helper(float x) { return x * 2.0 + 0.25; }\nfloat total = 0;\nfor (int i = 0; i < 5; i++) { total += i; }\nPair p = Pair(3, helper(total * 0.01));\nstring tag = \"none\";\nstring keys[] = {\"a\", \"b\"};\nforeach (string key; keys) { tag = key; }\ndict d = {\"k\": 1.0, \"w\": 2.0};\n@P.y += p.scale * 0.1 + @P.x * 0.05;\n@Cd = {@P.y, p.count * 0.1, total * 0.01};\n@meta = total + d[\"k\"] + strlen(tag);";
    for surface in [false, true] {
        let geometry = fixture();
        let context = context();
        let interp = with_engine(false, || {
            let _ = &context;
            CvexProgram::compile(source)
                .unwrap()
                .run(&geometry, surface)
        });
        let bytecode = with_engine(true, || {
            CvexProgram::compile(source)
                .unwrap()
                .run(&geometry, surface)
        });
        assert_eq!(interp.error, bytecode.error, "CVEX surface={surface}");
        assert!(interp.error.is_none(), "{:?}", interp.error);
        assert_geometry_matches(
            &interp.geometry,
            &bytecode.geometry,
            &format!("CVEX surface={surface}"),
        );
    }
    let failing = "@P.y = 1.0 / 0.0;";
    let geometry = fixture();
    let interp = with_engine(false, || {
        CvexProgram::compile(failing).unwrap().run(&geometry, false)
    });
    let bytecode = with_engine(true, || {
        CvexProgram::compile(failing).unwrap().run(&geometry, false)
    });
    assert_eq!(interp.error, bytecode.error);
    assert!(interp.error.is_some(), "failing CVEX reports an error");
    assert_geometry_matches(&interp.geometry, &bytecode.geometry, "CVEX error rollback");
}

#[test]
fn bytecode_matches_interpreter_for_fur_cvex() {
    let entry_source = "void fur_shader() {\n    float total = 0;\n    for (int i = 0; i < 3; i++) { total += i; }\n    @P.y += total * 0.05;\n    @Cd = {total * 0.1, @Cd.g, @Cd.b};\n}";
    let statement_source = "@P.y += 0.1;\n@Cd = {0.2, 0.3, 0.4};\n@furscale = 0.75;";
    for (source, entry) in [(entry_source, "fur_shader"), (statement_source, "")] {
        let input = fixture();
        let out = fixture();
        let elements = [0usize, 2];
        let program = CvexProgram::compile(source).unwrap();
        let interp = with_engine(false, || {
            program.run_fur_prepared(&input, out.clone(), &elements, entry)
        });
        let bytecode = with_engine(true, || {
            program.run_fur_prepared(&input, out.clone(), &elements, entry)
        });
        assert_eq!(interp.error, bytecode.error, "fur entry {entry:?}");
        assert!(interp.error.is_none(), "{:?}", interp.error);
        assert_geometry_matches(&interp.geometry, &bytecode.geometry, "fur CVEX");
    }
    let input = fixture();
    let out = fixture();
    let program = CvexProgram::compile(entry_source).unwrap();
    let interp = with_engine(false, || {
        program.run_fur_prepared(&input, out.clone(), &[0], "missing_entry")
    });
    let bytecode = with_engine(true, || {
        program.run_fur_prepared(&input, out.clone(), &[0], "missing_entry")
    });
    assert_eq!(interp.error, bytecode.error);
    assert!(interp.error.unwrap().contains("missing_entry"));
    let failing = CvexProgram::compile("void fur_shader() { @P.x = 1.0 / 0.0; }").unwrap();
    let interp = with_engine(false, || {
        failing.run_fur_prepared(&input, out.clone(), &[0, 1], "fur_shader")
    });
    let bytecode = with_engine(true, || {
        failing.run_fur_prepared(&input, out.clone(), &[0, 1], "fur_shader")
    });
    assert_eq!(interp.error, bytecode.error);
    assert!(interp.error.is_some());
    assert_geometry_matches(&interp.geometry, &bytecode.geometry, "fur CVEX error");
}

#[test]
fn bytecode_matches_interpreter_for_surface_displacement_and_light() {
    let surface_source = "float wave = sin(@P.x * 2.0 + @uv.x) + @N.y;\n@P = @P + @N * (0.1 + wave * 0.01);\n@Cd = {@uv.x, @uv.y, @Cd.b};\n@refl = 0.25;\n@rough = 0.6;\n@emit = {0.1, 0.2, 0.3};\n@alpha = 0.5;";
    let input = SurfaceInput {
        position: Vec3::new(0.2, 0.5, 0.1),
        normal: Vec3::Y,
        uv: glam::Vec2::new(0.25, 0.75),
        uv2: glam::Vec2::ZERO,
        tangent: glam::Vec3::X,
        bitangent: glam::Vec3::Z,
        view: Vec3::Z,
        light: Vec3::X,
        color: Vec3::new(0.8, 0.7, 0.6),
    };
    let program = SurfaceProgram::compile(surface_source, "VEX Surface").unwrap();
    let interp = with_engine(false, || program.run(&input));
    let bytecode = with_engine(true, || program.run(&input));
    assert_same_result("VEX Surface", interp, bytecode);
    let displacement = SurfaceProgram::compile(
        "float total = 0;\nfor (int i = 0; i < 4; i++) { total += i; }\n@P += @N * (total * 0.01);",
        "VEX Displacement",
    )
    .unwrap();
    let interp = with_engine(false, || displacement.run(&input));
    let bytecode = with_engine(true, || displacement.run(&input));
    assert_same_result("VEX Displacement", interp, bytecode);
    let failing = SurfaceProgram::compile("@P.y = 1.0 / 0.0;", "VEX Displacement").unwrap();
    let interp = with_engine(false, || failing.run(&input));
    let bytecode = with_engine(true, || failing.run(&input));
    assert_same_result("VEX Displacement error", interp, bytecode);

    let light_source = "float facing = clamp(dot(@N, @L), 0.0, 1.0);\nfloat total = 0;\nfor (int i = 0; i < 4; i++) { total += i; }\n@intensity = @intensity * (0.5 + facing * 0.5);\n@Cd = @Cd * facing;\n@shadow = clamp(0.5 + total * 0.01, 0.0, 1.0);\n@alpha = @shadow;\n@cone = 0.75;";
    let light = LightInput {
        point: Vec3::new(0.1, 0.2, 0.3),
        normal: Vec3::Y,
        to_light: Vec3::new(0.0, 0.8, 0.6),
        distance: 2.5,
        light_position: Vec3::new(1.0, 2.0, 3.0),
        color: Vec3::new(1.0, 0.9, 0.8),
        intensity: 1.5,
        shadow: 0.25,
        cone: 1.0,
        ray_depth: 1.0,
    };
    let light_program = LightProgram::compile(light_source, "VEX Light").unwrap();
    let interp = with_engine(false, || light_program.run(&light));
    let bytecode = with_engine(true, || light_program.run(&light));
    assert_same_result("VEX Light", interp, bytecode);
    let shadow_program = LightProgram::compile(
        "float total = 0;\nfor (int i = 0; i < 3; i++) { total += i; }\n@shadow = clamp(@shadow + total * 0.05 + @raydepth * 0.1, 0.0, 1.0);\n@alpha = @shadow;",
        "VEX Shadow",
    )
    .unwrap();
    let interp = with_engine(false, || shadow_program.run(&light));
    let bytecode = with_engine(true, || shadow_program.run(&light));
    assert_same_result("VEX Shadow", interp, bytecode);
    let light_failing = LightProgram::compile("@shadow = 1.0 / 0.0;", "VEX Shadow").unwrap();
    let interp = with_engine(false, || light_failing.run(&light));
    let bytecode = with_engine(true, || light_failing.run(&light));
    assert_same_result("VEX Shadow error", interp, bytecode);
}

#[test]
fn bytecode_matches_interpreter_for_vex_generator_and_filter_cops() {
    let generator = "@Cd = { $U, $V, $U * 0.25 + $V * 0.5 }; @A = 0.5 + 0.5 * $V;";
    let interp_gen = with_engine(false, || {
        run_cop(generator, 4, 3, None, 1.0, "VEX Generator")
    });
    let byte_gen = with_engine(true, || {
        run_cop(generator, 4, 3, None, 1.0, "VEX Generator")
    });
    let pixels = interp_gen.as_ref().expect("generator runs").clone();
    assert_same_result("VEX Generator", interp_gen, byte_gen);
    let filter = "float total = 0;\nfor (int i = 0; i < 3; i++) { total += $U * i; }\nvector src = @input;\n@Cd = @Cd * 0.5 + src * 0.25 + { 0.1 * total, 0.05, 0.0 };\n@A = @A * 0.5 + @input.a * 0.25;";
    let interp_filter = with_engine(false, || {
        run_cop(filter, 4, 3, Some(&pixels), 1.0, "VEX Filter")
    });
    let byte_filter = with_engine(true, || {
        run_cop(filter, 4, 3, Some(&pixels), 1.0, "VEX Filter")
    });
    assert_same_result("VEX Filter", interp_filter, byte_filter);
    let failing = "@Cd = {1.0 / 0.0, 0.0, 0.0};";
    let interp_error = with_engine(false, || {
        run_cop(failing, 3, 2, Some(&pixels[..6]), 1.0, "VEX Filter")
    });
    let byte_error = with_engine(true, || {
        run_cop(failing, 3, 2, Some(&pixels[..6]), 1.0, "VEX Filter")
    });
    assert_same_result("VEX Filter error", interp_error, byte_error);
}

#[test]
fn engine_switch_defaults_to_interpreter_and_can_be_cleared() {
    super::clear_bytecode_override();
    let expected = std::env::var("STREAM_VEX_BYTECODE")
        .map(|value| !matches!(value.trim(), "" | "0" | "false" | "off" | "no"))
        .unwrap_or(false);
    if std::env::var_os("STREAM_VEX_BYTECODE").is_none() {
        assert_eq!(super::bytecode_enabled(), expected);
    }
    super::set_bytecode_enabled(true);
    assert!(super::bytecode_enabled());
    super::set_bytecode_enabled(false);
    assert!(!super::bytecode_enabled());
    super::clear_bytecode_override();
}

#[test]
fn bytecode_matches_interpreter_for_attribute_writes_and_geometry_creation() {
    let source = "@new_float = 2.5;\n@new_vec = {1, 2, 3};\n@Cd = {0.25, 0.5, 0.75};\nint p = addpoint(0, {5, 5, 5});\nint t = addprim(0, \"poly\", 0, 1, p);\n@tri = t;\n@prim = t;";
    let geometry = fixture();
    let context = context();
    let interp = with_engine(false, || {
        run_with(source, &geometry, RunMode::Detail, &context)
    });
    let bytecode = with_engine(true, || {
        run_with(source, &geometry, RunMode::Detail, &context)
    });
    let interp = interp.expect("interpreter creates geometry");
    let bytecode = bytecode.expect("bytecode creates geometry");
    assert_eq!(interp.point_count(), 4);
    assert_eq!(interp.tri_count(), 2);
    assert_geometry_matches(&interp, &bytecode, "attribute writes and addpoint/addprim");
    let categorical = "int a[] = {3, 1, 2};\n@arr = a;\n@sum = a[0] + a[1] + a[2];";
    let interp = with_engine(false, || {
        run_with(categorical, &geometry, RunMode::Points, &context)
    });
    let bytecode = with_engine(true, || {
        run_with(categorical, &geometry, RunMode::Points, &context)
    });
    assert_geometry_matches(
        &interp.expect("interpreter writes array"),
        &bytecode.expect("bytecode writes array"),
        "array attribute write",
    );
}

#[test]
fn struct_methods_run_in_both_engines_and_return_values() {
    let source = "struct Particle {\n    vector pos;\n    float mass;\n    float speed() { return length(pos) * mass; }\n    void boost(float k) {\n        pos = pos * k;\n        this.mass = mass + k;\n    }\n    float kinetic(float extra) { return 0.5 * mass * dot(pos, pos) + extra; }\n}\nParticle p = Particle({1, 0, 0}, 2);\np.boost(3);\nfloat s = p.speed();\nfloat k = p.kinetic(0.5);\n@result = s + k + p.mass + p.pos.x;";
    let geometry = fixture();
    let context = context();
    let interp = with_engine(false, || {
        run_with(source, &geometry, RunMode::Detail, &context)
    })
    .expect("interpreter runs struct methods");
    let bytecode = with_engine(true, || {
        run_with(source, &geometry, RunMode::Detail, &context)
    })
    .expect("bytecode runs struct methods");
    let result = interp
        .detail_attributes
        .floats
        .get("result")
        .and_then(|values| values.first())
        .copied()
        .expect("result detail attribute");
    assert!((result - 46.0).abs() < 1e-4, "method results: {result}");
    assert_geometry_matches(&interp, &bytecode, "struct methods");
}

#[test]
fn struct_method_errors_match_in_both_engines() {
    let cases = [
        (
            "struct A { float mass; float twice() { return mass * 2.0; } }\nA a = A(3.0);\n@result = a.twice();",
            RunMode::Detail,
        ),
        (
            "struct A { float mass; }\nA a = A(3.0);\n@result = a.twice();",
            RunMode::Detail,
        ),
        (
            "struct A { float mass; float twice() { return mass * 2.0; } }\nA a = A(3.0);\n@result = a.twice(1.0, 2.0);",
            RunMode::Detail,
        ),
        (
            "struct A { float mass; void bump() { mass += 1.0; } }\nint x = 2;\n@result = x.bump();",
            RunMode::Detail,
        ),
    ];
    for (index, (source, mode)) in cases.iter().enumerate() {
        let geometry = fixture();
        let context = context();
        let interp = with_engine(false, || run_with(source, &geometry, *mode, &context));
        let bytecode = with_engine(true, || run_with(source, &geometry, *mode, &context));
        assert_same_result(&format!("method error case {index}"), interp, bytecode);
    }
}

#[test]
fn volume_bindings_write_fields_and_match_in_both_engines() {
    let geometry = crate::geometry_types::volume_primitive(
        "Box",
        Vec3::splat(2.0),
        1.0,
        4,
        0.0,
        "density",
        "Slice",
    );
    let source = "if (@density > 0.0) { @density *= 0.5; } @heat = @density + 2.0;";
    let interp = with_engine(false, || super::run_volumes(source, &geometry));
    let bytecode = with_engine(true, || super::run_volumes(source, &geometry));
    let out = interp.expect("interpreter volume run");
    let vm = bytecode.expect("bytecode volume run");
    assert_eq!(out.volumes.len(), 2, "density plus the new heat field");
    assert_eq!(out.volumes[1].name, "heat");
    let original = &geometry.volumes[0];
    for (index, (before, after)) in original
        .values
        .iter()
        .zip(out.volumes[0].values.iter())
        .enumerate()
    {
        let expected = if *before > 0.0 { before * 0.5 } else { *before };
        assert!(
            (after - expected).abs() < 1e-6,
            "voxel {index}: {after} != {expected}"
        );
        let heat = out.volumes[1].values[index];
        assert!((heat - (after + 2.0)).abs() < 1e-5, "heat at {index}");
    }
    assert_eq!(
        serde_json::to_value(&out).expect("json"),
        serde_json::to_value(&vm).expect("json"),
        "bytecode volume result differs from the interpreter"
    );
    assert!(
        super::run_volumes(source, &Geometry::new()).is_err(),
        "a volume run without volumes reports an error"
    );
}
