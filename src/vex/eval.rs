//! The interpreter. One `Interp` runs every element of a geometry stream and
//! keeps the input immutable so `point()` still sees the original geometry.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::{Vec2, Vec3, Vec4};

use super::ast::{BinOp, Expr, Function, Program, Stmt, UnOp};
use super::{RunContext, RunMode, Type, Value, VexError};
use crate::attributes::Attributes;
use crate::geometry::Geometry;

pub(super) const MAX_ITERATIONS: u64 = 20_000_000;
pub(super) const MAX_CALL_DEPTH: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Point,
    Vertex,
    Prim,
    Detail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AttrKind {
    Float,
    Vec,
    Array,
    VecArray,
    Str,
    Dict,
    StrArray,
    Missing,
}

#[derive(Clone, Debug)]
enum Binding {
    P,
    Cd,
    N,
    Pscale,
    Uv,
    Vel,
    Id,
    Ptnum,
    Numpt,
    Primnum,
    Numprim,
    Vtxnum,
    Elemnum,
    Frame,
    Time,
    PrimP,
    PrimN,
    Missing(String),
    Custom(Class, String, AttrKind),
}

#[derive(Clone)]
struct Var {
    ty: Type,
    value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Flow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

pub(super) struct Interp<'a> {
    pub(super) input: &'a Geometry,
    pub(super) out: Geometry,
    pub(super) mode: RunMode,
    pub(super) elem: usize,
    pub(super) context: RunContext,
    pub(super) node: String,
    bindings: Vec<Binding>,
    functions: &'a HashMap<String, Function>,
    structs: &'a HashMap<String, Vec<(String, Type)>>,
    methods: &'a HashMap<String, HashMap<String, super::ast::Method>>,
    scopes: Vec<HashMap<String, Var>>,
    depth: usize,
    pub(super) iterations: u64,
    rand_state: u64,
}

/// Run a program's top-level statements with the selected engine.
pub(super) fn exec_top(
    interp: &mut Interp<'_>,
    program: &super::ast::Program,
) -> Result<(), VexError> {
    if super::bytecode_enabled() {
        if let Some(bytecode) = program.bytecode.as_ref() {
            return super::vm::run(interp, bytecode);
        }
    }
    let flow = interp.exec_block(&program.statements)?;
    match flow {
        Flow::Normal | Flow::Return(_) => Ok(()),
        Flow::Break | Flow::Continue => Err(interp.rt("break or continue outside a loop")),
    }
}

/// Run a named entry function with the selected engine.
pub(super) fn exec_named(
    interp: &mut Interp<'_>,
    program: &super::ast::Program,
    name: &str,
    function: Option<super::ast::Function>,
) -> Result<(), VexError> {
    if super::bytecode_enabled() {
        if let Some(bytecode) = program.bytecode.as_ref() {
            return super::vm::run_entry(interp, bytecode, name);
        }
    }
    match function {
        Some(function) => interp.call_user(function, Vec::new()).map(|_| ()),
        None => Err(interp.rt(format!("entry function {name} is not defined"))),
    }
}

pub(super) fn run_program(
    program: &Program,
    geometry: &Geometry,
    mode: RunMode,
    context: &RunContext,
    node: &str,
) -> Result<Geometry, VexError> {
    run_program_selected(program, geometry, mode, None, context, node)
}

/// Run a snippet over only the elements named by `group`. An empty group runs
/// every element; a group whose name matches nothing runs no elements.
pub(super) fn run_program_group(
    program: &Program,
    geometry: &Geometry,
    mode: RunMode,
    group: &str,
    context: &RunContext,
    node: &str,
) -> Result<Geometry, VexError> {
    let count = element_count(mode, geometry);
    let group = group.trim();
    if group.is_empty() {
        return run_program_selected(program, geometry, mode, None, context, node);
    }
    let selected: Vec<usize> = match mode {
        RunMode::Points => geometry
            .point_group(group)
            .into_iter()
            .map(|index| index as usize)
            .filter(|index| *index < count)
            .collect(),
        RunMode::Primitives => geometry
            .prim_group(group)
            .into_iter()
            .map(|index| index as usize)
            .filter(|index| *index < count)
            .collect(),
        RunMode::Vertices => geometry
            .vertex_group(group)
            .into_iter()
            .map(|index| index as usize)
            .filter(|index| *index < count)
            .collect(),
        RunMode::Detail => {
            if geometry.point_group(group).is_empty() && !geometry.groups.points.contains_key(group)
            {
                Vec::new()
            } else {
                vec![0]
            }
        }
    };
    run_program_selected(program, geometry, mode, Some(&selected), context, node)
}

/// Shared body of [`run_program`] and [`run_program_group`]. `selected` None
/// visits every element; Some visits only the listed element indices.
fn run_program_selected(
    program: &Program,
    geometry: &Geometry,
    mode: RunMode,
    selected: Option<&[usize]>,
    context: &RunContext,
    node: &str,
) -> Result<Geometry, VexError> {
    let out = geometry.clone();
    let bindings = bind_names(&program.attrs, &out, mode);
    let count = element_count(mode, &out);
    let mut interp = Interp {
        input: geometry,
        out,
        mode,
        elem: 0,
        context: context.clone(),
        node: node.to_string(),
        bindings,
        functions: &program.functions,
        structs: &program.structs,
        methods: &program.methods,
        scopes: Vec::new(),
        depth: 0,
        iterations: 0,
        rand_state: 0x9E37_79B9_7F4A_7C15,
    };
    for element in 0..count {
        if let Some(selected) = selected
            && !selected.contains(&element)
        {
            continue;
        }
        interp.elem = element;
        interp.iterations = 0;
        interp.scopes.clear();
        interp.scopes.push(HashMap::new());
        exec_top(&mut interp, &program)?;
    }
    Ok(interp.out)
}

/// Evaluate a group predicate over every element of `mode`. Each element is
/// true when a top-level expression statement evaluates to a non-zero value
/// or when the snippet writes a non-zero `@group` attribute for the element.
/// Statements run in order so `if (...) @group = 1;` and bare predicates such
/// as `@height > 0.5` both work.
pub(super) fn run_group_predicate(
    program: &Program,
    geometry: &Geometry,
    mode: RunMode,
    context: &RunContext,
    node: &str,
) -> Result<Vec<bool>, VexError> {
    let count = element_count(mode, geometry);
    let out = geometry.clone();
    let bindings = bind_names(&program.attrs, &out, mode);
    let mut interp = Interp {
        input: geometry,
        out,
        mode,
        elem: 0,
        context: context.clone(),
        node: node.to_string(),
        bindings,
        functions: &program.functions,
        structs: &program.structs,
        methods: &program.methods,
        scopes: Vec::new(),
        depth: 0,
        iterations: 0,
        rand_state: 0x9E37_79B9_7F4A_7C15,
    };
    let mut result = Vec::with_capacity(count);
    for element in 0..count {
        interp.elem = element;
        interp.iterations = 0;
        interp.depth = 0;
        interp.scopes.clear();
        interp.scopes.push(HashMap::new());
        let mut truthy = false;
        let mut failed: Option<VexError> = None;
        for statement in &program.statements {
            let flow = match statement {
                Stmt::Expr(expression) => match interp.eval_expr(expression) {
                    Ok(value) => {
                        if value.truthy() {
                            truthy = true;
                        }
                        Flow::Normal
                    }
                    Err(error) => {
                        failed = Some(error);
                        break;
                    }
                },
                other => match interp.exec_stmt(other) {
                    Ok(flow) => flow,
                    Err(error) => {
                        failed = Some(error);
                        break;
                    }
                },
            };
            match flow {
                Flow::Normal | Flow::Return(_) => {}
                Flow::Break | Flow::Continue => {
                    failed = Some(interp.rt("break or continue outside a loop"));
                    break;
                }
            }
        }
        if let Some(error) = failed {
            // Put the element back so a failed expression cannot leak a
            // partial `@group = 1` write into the group.
            interp.out = geometry.clone();
            return Err(error);
        }
        let group_value = attributes_for(&interp.out, class_for(mode))
            .floats
            .get("group")
            .and_then(|column| column.get(element).copied())
            .unwrap_or(0.0);
        result.push(truthy || group_value != 0.0);
    }
    Ok(result)
}

/// Run a snippet once per voxel over every dense volume in `geometry`.
/// `@<field>` reads the voxel value of that field at the current grid point,
/// `@P` is the voxel centre in volume space, and writes to `@<field>` go back
/// into the volume samples. A write to a field that does not exist yet creates
/// a new volume with the same grid.
pub(super) fn run_volume_program(
    program: &Program,
    geometry: &Geometry,
    context: &RunContext,
    node: &str,
) -> Result<Geometry, VexError> {
    if geometry.volumes.is_empty() {
        return Err(VexError::Runtime {
            message: "no volume data on the selected objects".to_string(),
            node: node.to_string(),
            element: None,
        });
    }
    let mut out = geometry.clone();
    let original = geometry.volumes.clone();
    let mut created: Vec<crate::geometry_types::VolumeData> = Vec::new();
    for (volume_index, volume) in original.iter().enumerate() {
        let [nx, ny, nz] = volume.node_count();
        let count = nx.saturating_mul(ny).saturating_mul(nz);
        if count == 0 || volume.values.len() < count {
            continue;
        }
        let mut grid = Geometry::with_capacity(count, 0);
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let position = volume.origin
                        + Vec3::new(
                            x as f32 * volume.voxel_size.x,
                            y as f32 * volume.voxel_size.y,
                            z as f32 * volume.voxel_size.z,
                        );
                    grid.add_point(position, Vec3::Y, Vec3::ONE, 1.0);
                }
            }
        }
        for field in &original {
            let column: Vec<f32> = if field.name == volume.name && field.values.len() >= count {
                field.values[..count].to_vec()
            } else {
                grid.positions
                    .iter()
                    .map(|position| field.sample(*position))
                    .collect()
            };
            grid.attributes.floats.insert(field.name.clone(), column);
        }
        let evaluated = run_program(program, &grid, RunMode::Points, context, node)?;
        if let Some(column) = evaluated.attributes.floats.get(&volume.name)
            && column.len() >= count
        {
            out.volumes[volume_index].values = column[..count].to_vec();
        }
        for (name, column) in &evaluated.attributes.floats {
            if column.len() < count {
                continue;
            }
            let exists = out.volumes.iter().any(|field| &field.name == name)
                || created.iter().any(|field| &field.name == name);
            if !exists {
                created.push(crate::geometry_types::VolumeData {
                    name: name.clone(),
                    shape: volume.shape.clone(),
                    origin: volume.origin,
                    voxel_size: volume.voxel_size,
                    resolution: volume.resolution,
                    values: column[..count].to_vec(),
                    display: volume.display.clone(),
                });
            }
        }
    }
    out.volumes.extend(created);
    Ok(out)
}

/// Values of one point before a CVEX run, so a failed run can put every column
/// back without cloning the whole geometry for each point.
struct CvexBackup {
    position: Vec3,
    normal: Vec3,
    color: Vec3,
    pscale: f32,
    floats: Vec<(String, Option<f32>)>,
    vectors: Vec<(String, Option<Vec3>)>,
    arrays: Vec<(String, Option<Vec<f32>>)>,
    vector_arrays: Vec<(String, Option<Vec<Vec3>>)>,
}

fn cvex_backup(out: &Geometry, index: usize) -> CvexBackup {
    let floats = out
        .attributes
        .floats
        .iter()
        .map(|(name, column)| (name.clone(), column.get(index).copied()))
        .collect();
    let vectors = out
        .attributes
        .vectors
        .iter()
        .map(|(name, column)| (name.clone(), column.get(index).copied()))
        .collect();
    let arrays = out
        .attributes
        .arrays
        .iter()
        .map(|(name, column)| (name.clone(), column.get(index).cloned()))
        .collect();
    let vector_arrays = out
        .attributes
        .vector_arrays
        .iter()
        .map(|(name, column)| (name.clone(), column.get(index).cloned()))
        .collect();
    CvexBackup {
        position: out.positions.get(index).copied().unwrap_or(Vec3::ZERO),
        normal: out
            .normals
            .get(index)
            .copied()
            .unwrap_or(Vec3::new(0.0, 0.0, 1.0)),
        color: out.colors.get(index).copied().unwrap_or(Vec3::ONE),
        pscale: out.pscale.get(index).copied().unwrap_or(1.0),
        floats,
        vectors,
        arrays,
        vector_arrays,
    }
}

fn cvex_restore(out: &mut Geometry, index: usize, backup: CvexBackup) {
    if let Some(slot) = out.positions.get_mut(index) {
        *slot = backup.position;
    }
    if let Some(slot) = out.normals.get_mut(index) {
        *slot = backup.normal;
    }
    if let Some(slot) = out.colors.get_mut(index) {
        *slot = backup.color;
    }
    if let Some(slot) = out.pscale.get_mut(index) {
        *slot = backup.pscale;
    }
    // Drop columns created by the failed point and put existing columns back.
    let floats_keep: HashSet<&str> = backup
        .floats
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    out.attributes
        .floats
        .retain(|name, _| floats_keep.contains(name.as_str()));
    for (name, value) in backup.floats {
        if let Some(value) = value
            && let Some(column) = out.attributes.floats.get_mut(&name)
        {
            if column.len() <= index {
                column.resize(index + 1, 0.0);
            }
            column[index] = value;
        }
    }
    let vectors_keep: HashSet<&str> = backup
        .vectors
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    out.attributes
        .vectors
        .retain(|name, _| vectors_keep.contains(name.as_str()));
    for (name, value) in backup.vectors {
        if let Some(value) = value
            && let Some(column) = out.attributes.vectors.get_mut(&name)
        {
            if column.len() <= index {
                column.resize(index + 1, Vec3::ZERO);
            }
            column[index] = value;
        }
    }
    let arrays_keep: HashSet<&str> = backup
        .arrays
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    out.attributes
        .arrays
        .retain(|name, _| arrays_keep.contains(name.as_str()));
    for (name, value) in backup.arrays {
        if let Some(value) = value
            && let Some(column) = out.attributes.arrays.get_mut(&name)
        {
            if column.len() <= index {
                column.resize(index + 1, Vec::new());
            }
            column[index] = value;
        }
    }
    let vector_arrays_keep: HashSet<&str> = backup
        .vector_arrays
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    out.attributes
        .vector_arrays
        .retain(|name, _| vector_arrays_keep.contains(name.as_str()));
    for (name, value) in backup.vector_arrays {
        if let Some(value) = value
            && let Some(column) = out.attributes.vector_arrays.get_mut(&name)
        {
            if column.len() <= index {
                column.resize(index + 1, Vec::new());
            }
            column[index] = value;
        }
    }
}

fn ensure_float(out: &mut Geometry, name: &str, count: usize, default: f32) {
    match out.attributes.floats.get_mut(name) {
        Some(column) => {
            if column.len() < count {
                column.resize(count, default);
            }
        }
        None => {
            out.attributes
                .floats
                .insert(name.to_string(), vec![default; count]);
        }
    }
}

fn ensure_vector(out: &mut Geometry, name: &str, count: usize, default: Vec3) {
    match out.attributes.vectors.get_mut(name) {
        Some(column) => {
            if column.len() < count {
                column.resize(count, default);
            }
        }
        None => {
            out.attributes
                .vectors
                .insert(name.to_string(), vec![default; count]);
        }
    }
}

/// Give a CVEX run the six readable and writable attributes: `@P`, `@N`, `@Cd`
/// live on the geometry itself; `@A`, `@v` and `@up` are point attributes.
/// A surface run also supplies `@uv`, from the existing column or as a planar
/// projection of the bounds when the geometry has none.
fn cvex_prepare(geometry: &Geometry, surface: bool) -> Geometry {
    let mut out = geometry.clone();
    let count = out.positions.len();
    if out.normals.len() < count {
        out.normals.resize(count, Vec3::new(0.0, 0.0, 1.0));
    }
    if out.colors.len() < count {
        out.colors.resize(count, Vec3::ONE);
    }
    if out.pscale.len() < count {
        out.pscale.resize(count, 1.0);
    }
    ensure_float(&mut out, "A", count, 1.0);
    ensure_vector(&mut out, "v", count, Vec3::ZERO);
    ensure_vector(&mut out, "up", count, Vec3::Y);
    if surface
        && out
            .attributes
            .vectors
            .get("uv")
            .map_or(true, |uv| uv.len() < count)
    {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for position in &out.positions {
            min = min.min(*position);
            max = max.max(*position);
        }
        let size = max - min;
        let uv: Vec<Vec3> = out
            .positions
            .iter()
            .map(|position| {
                let u = if size.x > 1e-6 {
                    (position.x - min.x) / size.x
                } else {
                    0.0
                };
                let v = if size.z > 1e-6 {
                    (position.z - min.z) / size.z
                } else if size.y > 1e-6 {
                    (position.y - min.y) / size.y
                } else {
                    0.0
                };
                Vec3::new(u, v, 0.0)
            })
            .collect();
        out.attributes.vectors.insert("uv".to_string(), uv);
    }
    out
}

/// Run one compiled CVEX program over every point. A compile error never gets
/// here and runs nothing. A runtime error puts that point back and continues;
/// the first failure is returned as `run N: <message>` with a zero-based N.
pub(super) fn run_cvex_program(
    program: &Program,
    geometry: &Geometry,
    surface: bool,
    context: &RunContext,
    node: &str,
) -> super::CvexRun {
    let out = cvex_prepare(geometry, surface);
    let count = out.positions.len();
    let bindings = bind_names(&program.attrs, &out, RunMode::Points);
    let mut interp = Interp {
        input: geometry,
        out,
        mode: RunMode::Points,
        elem: 0,
        context: context.clone(),
        node: node.to_string(),
        bindings,
        functions: &program.functions,
        structs: &program.structs,
        methods: &program.methods,
        scopes: Vec::new(),
        depth: 0,
        iterations: 0,
        rand_state: 0x9E37_79B9_7F4A_7C15,
    };
    let mut error: Option<String> = None;
    for point in 0..count {
        let backup = cvex_backup(&interp.out, point);
        interp.elem = point;
        interp.iterations = 0;
        interp.depth = 0;
        interp.scopes.clear();
        interp.scopes.push(HashMap::new());
        let result = exec_top(&mut interp, &program);
        if let Err(failure) = result {
            cvex_restore(&mut interp.out, point, backup);
            if error.is_none() {
                let message = match failure {
                    VexError::Runtime { message, .. } => message,
                    other => other.to_string(),
                };
                error = Some(format!("run {point}: {message}"));
            }
        }
    }
    super::CvexRun {
        geometry: interp.out,
        error,
    }
}

/// Run one compiled CVEX program at the chosen element indices. Each entry in
/// `elements` is a point index that the snippet treats as its current element.
/// The fur runner uses this for point runs and for one representative point
/// per curve. When `entry` names a user function, that function is called
/// instead of the top-level statements. A runtime error puts that element back
/// and continues; the first failure is returned as `run N: <message>`.
pub(super) fn run_cvex_fur_program(
    program: &Program,
    input: &Geometry,
    out: Geometry,
    elements: &[usize],
    entry: &str,
    context: &RunContext,
    node: &str,
) -> super::CvexRun {
    let bindings = bind_names(&program.attrs, &out, RunMode::Points);
    let mut interp = Interp {
        input,
        out,
        mode: RunMode::Points,
        elem: 0,
        context: context.clone(),
        node: node.to_string(),
        bindings,
        functions: &program.functions,
        structs: &program.structs,
        methods: &program.methods,
        scopes: Vec::new(),
        depth: 0,
        iterations: 0,
        rand_state: 0x9E37_79B9_7F4A_7C15,
    };
    let entry = entry.trim();
    let entry_function = (!entry.is_empty())
        .then(|| program.functions.get(entry).cloned())
        .flatten();
    let use_statements = entry.is_empty()
        || (entry_function.is_none() && entry == "cvex_begin" && !program.statements.is_empty());
    let mut error: Option<String> = None;
    for &point in elements {
        if point >= interp.out.positions.len() {
            continue;
        }
        let backup = cvex_backup(&interp.out, point);
        interp.elem = point;
        interp.iterations = 0;
        interp.depth = 0;
        interp.scopes.clear();
        interp.scopes.push(HashMap::new());
        let result = if use_statements {
            exec_top(&mut interp, &program)
        } else {
            exec_named(&mut interp, &program, entry, entry_function.clone())
        };
        if let Err(failure) = result {
            cvex_restore(&mut interp.out, point, backup);
            if error.is_none() {
                let message = match failure {
                    VexError::Runtime { message, .. } => message,
                    other => other.to_string(),
                };
                error = Some(format!("run {point}: {message}"));
            }
        }
    }
    super::CvexRun {
        geometry: interp.out,
        error,
    }
}

/// Run one compiled surface or displacement snippet on a single shading
/// point. The geometry carries the inputs as the standard attributes, plus
/// `emit` and the float outputs `refl`, `rough` and `alpha` with their defaults.
pub(super) fn run_surface_program(
    program: &Program,
    input: &super::SurfaceInput,
    context: &RunContext,
    node: &str,
) -> Result<super::SurfaceSample, VexError> {
    let mut geometry = Geometry::default();
    geometry.positions.push(input.position);
    geometry.normals.push(input.normal.normalize_or(Vec3::Y));
    geometry.colors.push(input.color);
    geometry.pscale.push(1.0);
    geometry.attributes.vectors.insert(
        "uv".to_string(),
        vec![Vec3::new(input.uv.x, input.uv.y, 0.0)],
    );
    geometry.attributes.vectors.insert(
        "uv2".to_string(),
        vec![Vec3::new(input.uv2.x, input.uv2.y, 0.0)],
    );
    geometry
        .attributes
        .vectors
        .insert("tangent".to_string(), vec![input.tangent]);
    geometry
        .attributes
        .vectors
        .insert("bitangent".to_string(), vec![input.bitangent]);
    geometry
        .attributes
        .vectors
        .insert("I".to_string(), vec![input.view]);
    geometry
        .attributes
        .vectors
        .insert("L".to_string(), vec![input.light]);
    geometry
        .attributes
        .vectors
        .insert("emit".to_string(), vec![Vec3::ZERO]);
    geometry
        .attributes
        .floats
        .insert("refl".to_string(), vec![0.0]);
    geometry
        .attributes
        .floats
        .insert("rough".to_string(), vec![1.0]);
    geometry
        .attributes
        .floats
        .insert("alpha".to_string(), vec![1.0]);
    let bindings = bind_names(&program.attrs, &geometry, RunMode::Points);
    let mut interp = Interp {
        input: &geometry,
        out: geometry.clone(),
        mode: RunMode::Points,
        elem: 0,
        context: context.clone(),
        node: node.to_string(),
        bindings,
        functions: &program.functions,
        structs: &program.structs,
        methods: &program.methods,
        scopes: vec![HashMap::new()],
        depth: 0,
        iterations: 0,
        rand_state: 0x9E37_79B9_7F4A_7C15,
    };
    exec_top(&mut interp, &program)?;
    let out = &interp.out;
    Ok(super::SurfaceSample {
        position: out.positions.first().copied().unwrap_or(input.position),
        normal: out
            .normals
            .first()
            .copied()
            .unwrap_or(input.normal)
            .normalize_or(input.normal),
        color: out.colors.first().copied().unwrap_or(input.color),
        refl: out
            .attributes
            .floats
            .get("refl")
            .and_then(|column| column.first())
            .copied()
            .unwrap_or(0.0),
        rough: out
            .attributes
            .floats
            .get("rough")
            .and_then(|column| column.first())
            .copied()
            .unwrap_or(1.0),
        emit: out
            .attributes
            .vectors
            .get("emit")
            .and_then(|column| column.first())
            .copied()
            .unwrap_or(Vec3::ZERO),
        alpha: out
            .attributes
            .floats
            .get("alpha")
            .and_then(|column| column.first())
            .copied()
            .unwrap_or(1.0),
    })
}

/// Run one compiled VEX light or shadow snippet on a single sample. The
/// light colour is `@Cd`; the other inputs and outputs are point attributes
/// with their defaults seeded so a snippet that changes nothing matches the
/// plain light and the default shadow test.
pub(super) fn run_light_program(
    program: &Program,
    input: &super::LightInput,
    context: &RunContext,
    node: &str,
) -> Result<super::LightSample, VexError> {
    let mut geometry = Geometry::default();
    geometry.positions.push(input.point);
    geometry.normals.push(input.normal.normalize_or(Vec3::Y));
    geometry.colors.push(input.color);
    geometry.pscale.push(1.0);
    for name in ["Lpos", "lightpos", "lightP"] {
        geometry
            .attributes
            .vectors
            .insert(name.to_string(), vec![input.light_position]);
    }
    geometry
        .attributes
        .vectors
        .insert("L".to_string(), vec![input.to_light.normalize_or(Vec3::Y)]);
    geometry
        .attributes
        .floats
        .insert("Ldist".to_string(), vec![input.distance]);
    geometry
        .attributes
        .floats
        .insert("intensity".to_string(), vec![input.intensity]);
    geometry
        .attributes
        .floats
        .insert("alpha".to_string(), vec![input.shadow]);
    geometry
        .attributes
        .floats
        .insert("cone".to_string(), vec![input.cone]);
    geometry
        .attributes
        .floats
        .insert("shadow".to_string(), vec![input.shadow]);
    geometry
        .attributes
        .floats
        .insert("raydepth".to_string(), vec![input.ray_depth]);
    let bindings = bind_names(&program.attrs, &geometry, RunMode::Points);
    let mut interp = Interp {
        input: &geometry,
        out: geometry.clone(),
        mode: RunMode::Points,
        elem: 0,
        context: context.clone(),
        node: node.to_string(),
        bindings,
        functions: &program.functions,
        structs: &program.structs,
        methods: &program.methods,
        scopes: vec![HashMap::new()],
        depth: 0,
        iterations: 0,
        rand_state: 0x9E37_79B9_7F4A_7C15,
    };
    exec_top(&mut interp, &program)?;
    let out = &interp.out;
    let float = |name: &str, fallback: f32| {
        out.attributes
            .floats
            .get(name)
            .and_then(|column| column.first())
            .copied()
            .unwrap_or(fallback)
    };
    Ok(super::LightSample {
        color: out.colors.first().copied().unwrap_or(input.color),
        intensity: float("intensity", input.intensity),
        alpha: float("alpha", input.shadow),
        cone: float("cone", input.cone),
        shadow: float("shadow", input.shadow),
    })
}

/// Run one compiled COP program over every pixel. Each pixel gets a one point
/// geometry so `@Cd` and `@A` use the normal VEX attribute path; `@input` is
/// read from the COP sample instead. Pixels are collected only after every
/// sample succeeds, so a runtime error leaves the caller's input untouched.
pub(super) fn run_cop_program(
    program: &Program,
    width: u32,
    height: u32,
    input: Option<&[[f32; 4]]>,
    time: f32,
    node: &str,
) -> Result<Vec<[f32; 4]>, VexError> {
    let width = width.max(1);
    let height = height.max(1);
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            let source = input
                .and_then(|pixels| pixels.get(index).copied())
                .unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let mut geometry = Geometry::default();
            geometry.positions.push(Vec3::ZERO);
            geometry
                .colors
                .push(Vec3::new(source[0], source[1], source[2]));
            geometry
                .attributes
                .floats
                .insert("A".to_string(), vec![source[3]]);
            let bindings = bind_names(&program.attrs, &geometry, RunMode::Points);
            let mut interp = Interp {
                input: &geometry,
                out: geometry.clone(),
                mode: RunMode::Points,
                elem: 0,
                context: RunContext {
                    frame: time * 24.0,
                    time,
                    channels: Vec::new(),
                    chop: None,
                    cop: Some(super::CopSample {
                        x,
                        y,
                        width,
                        height,
                        input: input.map(|_| source),
                    }),
                    ramp: Vec::new(),
                },
                node: node.to_string(),
                bindings,
                functions: &program.functions,
                structs: &program.structs,
                methods: &program.methods,
                scopes: vec![HashMap::new()],
                depth: 0,
                iterations: 0,
                rand_state: 0x9E37_79B9_7F4A_7C15,
            };
            // The geometry has one point, so the interpreter works on element
            // 0; a runtime error still names the pixel that failed.
            match exec_top(&mut interp, &program) {
                Ok(()) => {}
                Err(VexError::Runtime {
                    message,
                    node: error_node,
                    ..
                }) => {
                    return Err(VexError::Runtime {
                        message,
                        node: error_node,
                        element: Some(index),
                    });
                }
                Err(other) => return Err(other),
            }
            let color = interp.out.colors.first().copied().unwrap_or(Vec3::ZERO);
            let alpha = interp
                .out
                .attributes
                .floats
                .get("A")
                .and_then(|column| column.first())
                .copied()
                .unwrap_or(1.0);
            pixels.push([color.x, color.y, color.z, alpha]);
        }
    }
    Ok(pixels)
}

fn is_channel_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(first) if first.is_ascii_alphabetic() || first == '_')
        && chars.all(|character| character.is_ascii_alphanumeric() || character == '_')
}

/// Run one compiled CHOP program over every sample. Input channels are placed
/// in scope under their own names and in `context.channels` for `ch()`; after
/// the statements run, every output channel is read from the scope.
pub(super) fn run_chop_program(
    program: &Program,
    inputs: &[(String, Vec<f32>)],
    outputs: &[String],
    settings: &super::ChopRun,
) -> Result<Vec<(String, Vec<f32>)>, VexError> {
    let geometry = Geometry::new();
    let bindings = bind_names(&program.attrs, &geometry, RunMode::Detail);
    let mut interp = Interp {
        input: &geometry,
        out: geometry.clone(),
        mode: RunMode::Detail,
        elem: 0,
        context: RunContext::default(),
        node: settings.node.to_string(),
        bindings,
        functions: &program.functions,
        structs: &program.structs,
        methods: &program.methods,
        scopes: Vec::new(),
        depth: 0,
        iterations: 0,
        rand_state: 0x9E37_79B9_7F4A_7C15,
    };
    let count = settings.count.max(1);
    let mut samples: Vec<Vec<f32>> = outputs.iter().map(|_| Vec::with_capacity(count)).collect();
    for sample in 0..count {
        let time = sample as f32 / settings.rate.max(1e-6);
        let frame = settings.start + time * settings.fps;
        let mut channels = Vec::with_capacity(inputs.len());
        let mut scope = HashMap::new();
        for (name, values) in inputs {
            let value = values.get(sample).copied().unwrap_or(0.0) as f64;
            channels.push((name.clone(), value));
            if is_channel_identifier(name) {
                scope.insert(
                    name.clone(),
                    Var {
                        ty: Type::Float,
                        value: Value::Float(value),
                    },
                );
            }
        }
        interp.context = RunContext {
            frame,
            time,
            channels,
            chop: Some(super::ChopSample {
                index: sample,
                count,
                rate: settings.rate,
            }),
            cop: None,
            ramp: Vec::new(),
        };
        interp.elem = sample;
        interp.iterations = 0;
        interp.scopes.clear();
        interp.scopes.push(scope);
        let flow = interp.exec_block(&program.statements)?;
        match flow {
            Flow::Normal | Flow::Return(_) => {}
            Flow::Break | Flow::Continue => {
                return Err(interp.rt("break or continue outside a loop"));
            }
        }
        for (slot, name) in outputs.iter().enumerate() {
            let value = interp.lookup(name).map(|var| var.value.clone());
            let number = match value {
                Some(Value::Float(value)) => value as f32,
                Some(Value::Int(value)) => value as f32,
                Some(other) => {
                    return Err(interp.rt(format!(
                        "channel {name} must be a float or int, found {}",
                        other.type_name()
                    )));
                }
                None => inputs
                    .iter()
                    .find(|(input, _)| input == name)
                    .and_then(|(_, values)| values.get(sample).copied())
                    .ok_or_else(|| interp.rt(format!("channel {name} is not defined")))?,
            };
            samples[slot].push(number);
        }
    }
    Ok(outputs
        .iter()
        .cloned()
        .zip(samples)
        .collect::<Vec<(String, Vec<f32>)>>())
}

fn element_count(mode: RunMode, geometry: &Geometry) -> usize {
    match mode {
        RunMode::Points => geometry.positions.len(),
        RunMode::Primitives => geometry.logical_prim_count(),
        RunMode::Vertices => geometry.logical_vertex_count(),
        RunMode::Detail => {
            usize::from(!geometry.positions.is_empty() || !geometry.indices.is_empty())
        }
    }
}

fn bind_names(names: &[String], out: &Geometry, mode: RunMode) -> Vec<Binding> {
    names
        .iter()
        .map(|name| bind_name(name, out, mode))
        .collect()
}

fn bind_name(raw_name: &str, out: &Geometry, mode: RunMode) -> Binding {
    let (prefix, name) = match raw_name.split_once('@') {
        Some((prefix, name)) => (Some(prefix), name),
        None => (None, raw_name),
    };
    if let Some(prefix) = prefix {
        let kind = match prefix {
            "s" | "string" => Some(AttrKind::Str),
            "d" | "dict" => Some(AttrKind::Dict),
            "s[]" | "string[]" => Some(AttrKind::StrArray),
            "f" | "float" | "i" | "int" | "p" | "n" | "u" | "e" => Some(AttrKind::Float),
            "v" | "vector" => Some(AttrKind::Vec),
            "f[]" | "float[]" | "i[]" | "int[]" => Some(AttrKind::Array),
            "v[]" | "vector[]" => Some(AttrKind::VecArray),
            _ => None,
        };
        if let Some(kind) = kind {
            return Binding::Custom(class_for(mode), name.to_string(), kind);
        }
    }
    match name {
        "P" => match mode {
            RunMode::Points | RunMode::Vertices => Binding::P,
            RunMode::Primitives => Binding::PrimP,
            RunMode::Detail => Binding::Missing("P is not available in a detail run".to_string()),
        },
        "N" => match mode {
            RunMode::Points | RunMode::Vertices => Binding::N,
            RunMode::Primitives => Binding::PrimN,
            RunMode::Detail => Binding::Missing("N is not available in a detail run".to_string()),
        },
        "Cd" => {
            if mode == RunMode::Points {
                Binding::Cd
            } else {
                Binding::Custom(
                    class_for(mode),
                    "Cd".to_string(),
                    typed_attr(out, class_for(mode), "Cd"),
                )
            }
        }
        "pscale" => {
            if mode == RunMode::Points {
                Binding::Pscale
            } else {
                Binding::Custom(
                    class_for(mode),
                    "pscale".to_string(),
                    typed_attr(out, class_for(mode), "pscale"),
                )
            }
        }
        "uv" => {
            if mode == RunMode::Points {
                Binding::Uv
            } else {
                Binding::Custom(
                    class_for(mode),
                    "uv".to_string(),
                    typed_attr(out, class_for(mode), "uv"),
                )
            }
        }
        "v" => {
            if mode == RunMode::Points {
                Binding::Vel
            } else {
                Binding::Custom(
                    class_for(mode),
                    "v".to_string(),
                    typed_attr(out, class_for(mode), "v"),
                )
            }
        }
        "id" => Binding::Id,
        "ptnum" => Binding::Ptnum,
        "numpt" => Binding::Numpt,
        "primnum" => Binding::Primnum,
        "numprim" => Binding::Numprim,
        "vtxnum" | "vtx" => Binding::Vtxnum,
        "elemnum" => Binding::Elemnum,
        "Frame" => Binding::Frame,
        "Time" => Binding::Time,
        other => Binding::Custom(
            class_for(mode),
            other.to_string(),
            typed_attr(out, class_for(mode), other),
        ),
    }
}

fn class_for(mode: RunMode) -> Class {
    match mode {
        RunMode::Points => Class::Point,
        RunMode::Primitives => Class::Prim,
        RunMode::Vertices => Class::Vertex,
        RunMode::Detail => Class::Detail,
    }
}

fn typed_attr(out: &Geometry, class: Class, name: &str) -> AttrKind {
    let attributes = attributes_for(out, class);
    if attributes.floats.contains_key(name) {
        AttrKind::Float
    } else if attributes.vectors.contains_key(name) {
        AttrKind::Vec
    } else if attributes.arrays.contains_key(name) {
        AttrKind::Array
    } else if attributes.vector_arrays.contains_key(name) {
        AttrKind::VecArray
    } else if attributes.strings.contains_key(name) {
        AttrKind::Str
    } else if attributes.dicts.contains_key(name) {
        AttrKind::Dict
    } else if attributes.string_arrays.contains_key(name) {
        AttrKind::StrArray
    } else {
        AttrKind::Missing
    }
}

/// Convert a VEX value to JSON for a dictionary attribute column.
pub(super) fn value_to_json(value: &Value) -> Result<serde_json::Value, String> {
    Ok(match value {
        Value::Int(value) => serde_json::Value::from(*value),
        Value::Float(value) => serde_json::Value::from(*value),
        Value::Str(value) => serde_json::Value::from(value.clone()),
        Value::Vec2(value) => serde_json::json!([value.x, value.y]),
        Value::Vec3(value) => serde_json::json!([value.x, value.y, value.z]),
        Value::Vec4(value) => serde_json::json!([value.x, value.y, value.z, value.w]),
        Value::Array(items) => serde_json::Value::Array(
            items
                .iter()
                .map(value_to_json)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        Value::Dict(entries) => {
            let mut object = serde_json::Map::new();
            for (key, item) in entries {
                object.insert(key.clone(), value_to_json(item)?);
            }
            serde_json::Value::Object(object)
        }
        Value::Struct(_, fields) => {
            let mut object = serde_json::Map::new();
            for (key, item) in fields {
                object.insert(key.clone(), value_to_json(item)?);
            }
            serde_json::Value::Object(object)
        }
        other => {
            return Err(format!(
                "cannot store a {} in a dict attribute",
                other.type_name()
            ));
        }
    })
}

/// Convert a JSON dictionary attribute value back to a VEX value.
pub(super) fn json_to_value(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Int(0),
        serde_json::Value::Bool(value) => Value::Int(i64::from(*value)),
        serde_json::Value::Number(number) => match number.as_i64() {
            Some(value) => Value::Int(value),
            None => Value::Float(number.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(value) => Value::Str(value.clone()),
        serde_json::Value::Array(items) => Value::Array(items.iter().map(json_to_value).collect()),
        serde_json::Value::Object(entries) => Value::Dict(
            entries
                .iter()
                .map(|(key, item)| (key.clone(), json_to_value(item)))
                .collect(),
        ),
    }
}

pub(super) fn attributes_for(geometry: &Geometry, class: Class) -> &Attributes {
    match class {
        Class::Point => &geometry.attributes,
        Class::Vertex => &geometry.vertex_attributes,
        Class::Prim => &geometry.prim_attributes,
        Class::Detail => &geometry.detail_attributes,
    }
}

pub(super) fn attributes_for_mut(geometry: &mut Geometry, class: Class) -> &mut Attributes {
    match class {
        Class::Point => &mut geometry.attributes,
        Class::Vertex => &mut geometry.vertex_attributes,
        Class::Prim => &mut geometry.prim_attributes,
        Class::Detail => &mut geometry.detail_attributes,
    }
}

impl<'a> Interp<'a> {
    pub(super) fn rt(&self, message: impl Into<String>) -> VexError {
        VexError::Runtime {
            message: message.into(),
            node: self.node.clone(),
            element: Some(self.elem),
        }
    }

    fn exec_block(&mut self, statements: &[Stmt]) -> Result<Flow, VexError> {
        for statement in statements {
            let flow = self.exec_stmt(statement)?;
            if flow != Flow::Normal {
                return Ok(flow);
            }
        }
        Ok(Flow::Normal)
    }

    fn exec_scoped(&mut self, statements: &[Stmt]) -> Result<Flow, VexError> {
        self.scopes.push(HashMap::new());
        let flow = self.exec_block(statements);
        self.scopes.pop();
        flow
    }

    fn tick(&mut self) -> Result<(), VexError> {
        self.iterations += 1;
        if self.iterations > MAX_ITERATIONS {
            return Err(self.rt("loop ran more than 20 million iterations"));
        }
        Ok(())
    }

    fn exec_stmt(&mut self, statement: &Stmt) -> Result<Flow, VexError> {
        match statement {
            Stmt::VarDecl { ty, name, init } => {
                let value = match init {
                    Some(expression) => self.eval_expr(expression)?,
                    None => default_value(ty),
                };
                let value = value
                    .coerce(ty)
                    .map_err(|message| self.rt(format!("{name}: {message}")))?;
                let ty = if *ty == Type::Auto {
                    Type::from_value(&value)
                } else {
                    ty.clone()
                };
                self.declare(name, ty, value);
                Ok(Flow::Normal)
            }
            Stmt::Assign { target, op, value } => {
                let new_value = self.eval_expr(value)?;
                let new_value = if let Some(op) = op {
                    let old = self.eval_expr(target)?;
                    self.apply_binary(*op, old, new_value)?
                } else {
                    new_value
                };
                self.assign_target(target, new_value)?;
                Ok(Flow::Normal)
            }
            Stmt::Expr(expression) => {
                self.eval_expr(expression)?;
                Ok(Flow::Normal)
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                if self.eval_expr(cond)?.truthy() {
                    self.exec_scoped(then_body)
                } else if else_body.is_empty() {
                    Ok(Flow::Normal)
                } else {
                    self.exec_scoped(else_body)
                }
            }
            Stmt::For {
                init,
                cond,
                step,
                body,
            } => {
                self.scopes.push(HashMap::new());
                if let Some(init) = init {
                    self.exec_stmt(init)?;
                }
                let mut flow = Flow::Normal;
                loop {
                    self.tick()?;
                    if let Some(cond) = cond {
                        if !self.eval_expr(cond)?.truthy() {
                            break;
                        }
                    }
                    flow = self.exec_scoped(body)?;
                    if flow == Flow::Break {
                        flow = Flow::Normal;
                        break;
                    }
                    if matches!(flow, Flow::Return(_)) {
                        break;
                    }
                    if let Some(step) = step {
                        self.eval_expr(step)?;
                    }
                }
                self.scopes.pop();
                Ok(flow)
            }
            Stmt::Foreach {
                ty,
                name,
                iter,
                body,
            } => {
                let iterable = self.eval_expr(iter)?;
                let items = match iterable {
                    Value::Array(items) => items,
                    Value::Str(text) => text
                        .chars()
                        .map(|character| Value::Str(character.to_string()))
                        .collect(),
                    Value::Dict(entries) => entries.keys().cloned().map(Value::Str).collect(),
                    other => {
                        return Err(self.rt(format!(
                            "foreach needs an array, string or dict, found {}",
                            other.type_name()
                        )));
                    }
                };
                let mut flow = Flow::Normal;
                for item in items {
                    self.tick()?;
                    let value = match ty {
                        Some(ty) => item
                            .clone()
                            .coerce(ty)
                            .map_err(|message| self.rt(format!("{name}: {message}")))?,
                        None => item.clone(),
                    };
                    self.scopes.push(HashMap::new());
                    let inferred = ty.clone().unwrap_or_else(|| Type::from_value(&value));
                    self.declare(name, inferred, value);
                    let result = self.exec_block(body)?;
                    self.scopes.pop();
                    // Break ends the loop and Continue goes to the next item;
                    // both leave the last value at Normal. A return leaves now.
                    if result == Flow::Break {
                        break;
                    }
                    if matches!(result, Flow::Return(_)) {
                        flow = result;
                        break;
                    }
                }
                Ok(flow)
            }
            Stmt::While { cond, body } => {
                let mut flow = Flow::Normal;
                loop {
                    self.tick()?;
                    if !self.eval_expr(cond)?.truthy() {
                        break;
                    }
                    let result = self.exec_scoped(body)?;
                    if result == Flow::Break {
                        break;
                    }
                    if matches!(result, Flow::Return(_)) {
                        flow = result;
                        break;
                    }
                    // Continue goes back to the condition, as in VEX.
                }
                Ok(flow)
            }
            Stmt::DoWhile { body, cond } => {
                let mut flow = Flow::Normal;
                loop {
                    self.tick()?;
                    let result = self.exec_scoped(body)?;
                    if result == Flow::Break {
                        break;
                    }
                    if matches!(result, Flow::Return(_)) {
                        flow = result;
                        break;
                    }
                    if !self.eval_expr(cond)?.truthy() {
                        break;
                    }
                }
                Ok(flow)
            }
            Stmt::Break => Ok(Flow::Break),
            Stmt::Continue => Ok(Flow::Continue),
            Stmt::Return(value) => {
                let value = match value {
                    Some(value) => self.eval_expr(value)?,
                    None => Value::Int(0),
                };
                Ok(Flow::Return(value))
            }
        }
    }

    fn declare(&mut self, name: &str, ty: Type, value: Value) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), Var { ty, value });
        }
    }

    fn lookup(&self, name: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn set_var(&mut self, name: &str, value: Value) -> Result<(), VexError> {
        if name.starts_with('$') {
            return Err(self.rt(format!("{name} is read-only")));
        }
        let node = self.node.clone();
        let element = self.elem;
        for scope in self.scopes.iter_mut().rev() {
            if let Some(var) = scope.get_mut(name) {
                let value = value.coerce(&var.ty).map_err(|message| VexError::Runtime {
                    message: format!("{name}: {message}"),
                    node: node.clone(),
                    element: Some(element),
                })?;
                var.value = value;
                return Ok(());
            }
        }
        Err(VexError::Runtime {
            message: format!("undefined variable {name}"),
            node,
            element: Some(element),
        })
    }

    pub(super) fn read_name(&self, name: &str) -> Result<Value, VexError> {
        if let Some(var) = self.lookup(name) {
            return Ok(var.value.clone());
        }
        match name {
            "ptnum" => return Ok(Value::Int(self.elem as i64)),
            "numpt" => return Ok(Value::Int(self.out.positions.len() as i64)),
            "numprim" => return Ok(Value::Int(self.out.logical_prim_count() as i64)),
            "primnum" => {
                let value = match self.mode {
                    RunMode::Primitives => self.elem as i64,
                    RunMode::Vertices => self
                        .out
                        .logical_vertex_location(self.elem)
                        .map(|(prim, _)| prim as i64)
                        .unwrap_or(-1),
                    _ => -1,
                };
                return Ok(Value::Int(value));
            }
            "vtxnum" | "vtx" | "elemnum" => return Ok(Value::Int(self.elem as i64)),
            _ => {}
        }
        match name {
            "PI" | "M_PI" => Ok(Value::Float(std::f64::consts::PI)),
            "E" => Ok(Value::Float(std::f64::consts::E)),
            "TAU" => Ok(Value::Float(std::f64::consts::TAU)),
            "$T" => Ok(Value::Float(self.context.time as f64)),
            "$FF" => Ok(Value::Float(self.context.frame as f64)),
            "$C" => self
                .context
                .chop
                .map(|sample| Value::Float(sample.index as f64))
                .ok_or_else(|| self.rt("$C is only available in a CHOP")),
            "$NC" => self
                .context
                .chop
                .map(|sample| Value::Float(sample.count as f64))
                .ok_or_else(|| self.rt("$NC is only available in a CHOP")),
            "$V" => {
                if let Some(cop) = self.context.cop {
                    let span = cop.height.saturating_sub(1).max(1);
                    return Ok(Value::Float(cop.y as f64 / span as f64));
                }
                self.context
                    .chop
                    .map(|sample| Value::Float(sample.rate as f64))
                    .ok_or_else(|| self.rt("$V is only available in a CHOP"))
            }
            "$X" => self
                .context
                .cop
                .map(|cop| Value::Float(cop.x as f64))
                .ok_or_else(|| self.rt("$X is only available in a COP")),
            "$Y" => self
                .context
                .cop
                .map(|cop| Value::Float(cop.y as f64))
                .ok_or_else(|| self.rt("$Y is only available in a COP")),
            "$W" => self
                .context
                .cop
                .map(|cop| Value::Float(cop.width as f64))
                .ok_or_else(|| self.rt("$W is only available in a COP")),
            "$H" => self
                .context
                .cop
                .map(|cop| Value::Float(cop.height as f64))
                .ok_or_else(|| self.rt("$H is only available in a COP")),
            "$U" => self
                .context
                .cop
                .map(|cop| {
                    let span = cop.width.saturating_sub(1).max(1);
                    Value::Float(cop.x as f64 / span as f64)
                })
                .ok_or_else(|| self.rt("$U is only available in a COP")),
            other if other.starts_with('$') => {
                let channel = &other[1..];
                self.context
                    .channels
                    .iter()
                    .find(|(name, _)| name == channel)
                    .map(|(_, value)| Value::Float(*value))
                    .ok_or_else(|| self.rt(format!("undefined channel variable {other}")))
            }
            _ => Err(self.rt(format!("undefined variable {name}"))),
        }
    }

    pub(super) fn eval_expr(&mut self, expression: &Expr) -> Result<Value, VexError> {
        match expression {
            Expr::Int(value) => Ok(Value::Int(*value)),
            Expr::Float(value) => Ok(Value::Float(*value)),
            Expr::Str(value) => Ok(Value::Str(value.clone())),
            Expr::Attr(index) => self.read_attr(*index),
            Expr::Var(name) => self.read_name(name),
            Expr::Array(items) => Ok(Value::Array(
                items
                    .iter()
                    .map(|item| self.eval_expr(item))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            Expr::Dict(entries) => {
                let mut values = std::collections::BTreeMap::new();
                for (key, value) in entries {
                    let key = self.eval_expr(key)?;
                    let key = key
                        .as_str()
                        .map_err(|message| self.rt(message))?
                        .to_string();
                    values.insert(key, self.eval_expr(value)?);
                }
                Ok(Value::Dict(values))
            }
            Expr::Unary(op, value) => {
                let value = self.eval_expr(value)?;
                self.apply_unary(*op, value)
            }
            Expr::Binary(op, left, right) => match op {
                BinOp::And => {
                    if !self.eval_expr(left)?.truthy() {
                        return Ok(Value::Int(0));
                    }
                    Ok(Value::Int(i64::from(self.eval_expr(right)?.truthy())))
                }
                BinOp::Or => {
                    if self.eval_expr(left)?.truthy() {
                        return Ok(Value::Int(1));
                    }
                    Ok(Value::Int(i64::from(self.eval_expr(right)?.truthy())))
                }
                _ => {
                    let left = self.eval_expr(left)?;
                    let right = self.eval_expr(right)?;
                    self.apply_binary(*op, left, right)
                }
            },
            Expr::Ternary(cond, then_value, else_value) => {
                if self.eval_expr(cond)?.truthy() {
                    self.eval_expr(then_value)
                } else {
                    self.eval_expr(else_value)
                }
            }
            Expr::Index(base, index) => {
                let base = self.eval_expr(base)?;
                let index = self.eval_expr(index)?;
                self.index_value(&base, &index)
            }
            Expr::Member(base, name) => {
                let base = self.eval_expr(base)?;
                self.component(&base, name)
            }
            Expr::MethodCall(base, name, arguments) => {
                let mut receiver = self.eval_expr(base)?;
                let values = arguments
                    .iter()
                    .map(|argument| self.eval_expr(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                let result = self.call_method(&mut receiver, name, values)?;
                if matches!(
                    base.as_ref(),
                    Expr::Var(_) | Expr::Attr(_) | Expr::Member(_, _) | Expr::Index(_, _)
                ) {
                    self.assign_target(base, receiver)?;
                }
                Ok(result)
            }
            Expr::Call(name, arguments) if name == "intersect" || name == "xyzdist" => {
                self.call_with_references(name, arguments)
            }
            Expr::Call(name, arguments) => {
                let values = arguments
                    .iter()
                    .map(|argument| self.eval_expr(argument))
                    .collect::<Result<Vec<_>, _>>()?;
                self.call(name, values)
            }
            Expr::IncDec(target, inc, prefix) => {
                let old = self.eval_expr(target)?;
                let one = if *inc { 1.0 } else { -1.0 };
                let new = self.add_scalar(old.clone(), one)?;
                self.assign_target(target, new.clone())?;
                Ok(if *prefix { new } else { old })
            }
        }
    }

    fn add_scalar(&self, value: Value, amount: f64) -> Result<Value, VexError> {
        self.apply_binary(BinOp::Add, value, Value::Float(amount))
    }

    pub(super) fn component(&self, value: &Value, name: &str) -> Result<Value, VexError> {
        if let Value::Struct(_, fields) = value {
            return fields
                .get(name)
                .cloned()
                .ok_or_else(|| self.rt(format!("this struct has no field {name}")));
        }
        if let Value::Dict(entries) = value {
            return entries
                .get(name)
                .cloned()
                .ok_or_else(|| self.rt(format!("this dict has no key {name:?}")));
        }
        if let Some(rest) = name.strip_prefix('m') {
            let bytes = rest.as_bytes();
            if bytes.len() == 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit() {
                let row = (bytes[0] - b'0') as usize;
                let column = (bytes[1] - b'0') as usize;
                match value {
                    Value::Mat2(matrix) if row < 2 && column < 2 => {
                        return Ok(Value::Float(matrix[row * 2 + column]));
                    }
                    Value::Mat3(matrix) if row < 3 && column < 3 => {
                        return Ok(Value::Float(matrix[row * 3 + column]));
                    }
                    _ => {}
                }
            }
        }
        let index = match name {
            "x" | "r" | "u" => 0,
            "y" | "g" | "v" => 1,
            "z" | "b" => 2,
            "w" | "a" => 3,
            _ => return Err(self.rt(format!("unknown component .{name}"))),
        };
        match value {
            Value::Vec2(vector) => Ok(Value::Float(match index {
                0 => vector.x,
                1 => vector.y,
                _ => return Err(self.rt(format!("vector2 has no .{name}"))),
            } as f64)),
            Value::Vec3(vector) => Ok(Value::Float(match index {
                0 => vector.x,
                1 => vector.y,
                2 => vector.z,
                _ => return Err(self.rt(format!("vector has no .{name}"))),
            } as f64)),
            Value::Vec4(vector) => Ok(Value::Float(match index {
                0 => vector.x,
                1 => vector.y,
                2 => vector.z,
                _ => vector.w,
            } as f64)),
            other => Err(self.rt(format!("cannot read .{name} from {}", other.type_name()))),
        }
    }

    pub(super) fn index_value(&self, base: &Value, index: &Value) -> Result<Value, VexError> {
        match base {
            Value::Array(items) => {
                let index = index.as_i64().map_err(|message| self.rt(message))?;
                if index < 0 || index as usize >= items.len() {
                    return Err(self.rt(format!(
                        "array index {index} is out of range (length {})",
                        items.len()
                    )));
                }
                Ok(items[index as usize].clone())
            }
            Value::Str(text) => {
                let index = index.as_i64().map_err(|message| self.rt(message))?;
                if index < 0 {
                    return Err(self.rt("string index cannot be negative"));
                }
                text.chars()
                    .nth(index as usize)
                    .map(|character| Value::Str(character.to_string()))
                    .ok_or_else(|| self.rt(format!("string index {index} is out of range")))
            }
            Value::Dict(entries) => {
                let key = index.as_str().map_err(|message| self.rt(message))?;
                entries
                    .get(key)
                    .cloned()
                    .ok_or_else(|| self.rt(format!("dict has no key {key:?}")))
            }
            other => Err(self.rt(format!("cannot index {}", other.type_name()))),
        }
    }

    fn assign_target(&mut self, target: &Expr, value: Value) -> Result<(), VexError> {
        match target {
            Expr::Var(name) => self.set_var(name, value),
            Expr::Attr(index) => self.write_attr(*index, value),
            Expr::Member(base, name) => {
                let mut base_value = self.eval_expr(base)?;
                set_component(&mut base_value, name, value).map_err(|message| self.rt(message))?;
                self.assign_target(base, base_value)
            }
            Expr::Index(base, index) => {
                let mut base_value = self.eval_expr(base)?;
                let index = self.eval_expr(index)?;
                match &mut base_value {
                    Value::Array(items) => {
                        let position = index.as_i64().map_err(|message| self.rt(message))?;
                        if position < 0 || position as usize >= items.len() {
                            return Err(self.rt(format!(
                                "array index {position} is out of range (length {})",
                                items.len()
                            )));
                        }
                        items[position as usize] = value;
                    }
                    Value::Dict(entries) => {
                        let key = index
                            .as_str()
                            .map_err(|message| self.rt(message))?
                            .to_string();
                        entries.insert(key, value);
                    }
                    other => return Err(self.rt(format!("cannot index {}", other.type_name()))),
                }
                self.assign_target(base, base_value)
            }
            _ => Err(self.rt("this expression cannot be assigned to")),
        }
    }

    pub(super) fn read_attr(&self, index: u32) -> Result<Value, VexError> {
        let binding = self
            .bindings
            .get(index as usize)
            .ok_or_else(|| self.rt("bad attribute reference"))?;
        if let Binding::Custom(_, name, _) = binding {
            if name == "input" && self.context.cop.is_some() {
                let pixel = self
                    .context
                    .cop
                    .and_then(|cop| cop.input)
                    .ok_or_else(|| self.rt("@input is only available in a VEX Filter COP"))?;
                return Ok(Value::Vec4(Vec4::new(
                    pixel[0], pixel[1], pixel[2], pixel[3],
                )));
            }
        }
        let element = self.elem;
        let point_element = if self.mode == RunMode::Vertices {
            self.out
                .logical_vertex_point(element)
                .map(|point| point as usize)
                .unwrap_or(element)
        } else {
            element
        };
        match binding {
            Binding::P => self.point_position(point_element).map(Value::Vec3),
            Binding::Cd => self
                .out
                .colors
                .get(point_element)
                .copied()
                .map(Value::Vec3)
                .ok_or_else(|| self.rt("Cd is missing on this point")),
            Binding::N => self
                .out
                .normals
                .get(point_element)
                .copied()
                .map(Value::Vec3)
                .ok_or_else(|| self.rt("N is missing on this point")),
            Binding::Pscale => Ok(Value::Float(
                self.out.pscale.get(point_element).copied().unwrap_or(0.0) as f64,
            )),
            Binding::Uv => self
                .out
                .attributes
                .vectors
                .get("uv")
                .and_then(|column| column.get(point_element))
                .copied()
                .map(Value::Vec3)
                .ok_or_else(|| self.rt("no uv point attribute")),
            Binding::Vel => self
                .out
                .attributes
                .vectors
                .get("v")
                .and_then(|column| column.get(element))
                .copied()
                .map(Value::Vec3)
                .ok_or_else(|| self.rt("no v point attribute")),
            Binding::Id => Ok(Value::Int(
                self.out
                    .attributes
                    .floats
                    .get("id")
                    .and_then(|column| column.get(element))
                    .copied()
                    .unwrap_or(0.0) as i64,
            )),
            Binding::Ptnum => Ok(Value::Int(element as i64)),
            Binding::Numpt => Ok(Value::Int(self.out.positions.len() as i64)),
            Binding::Primnum => Ok(Value::Int(match self.mode {
                RunMode::Primitives => element as i64,
                RunMode::Vertices => self
                    .out
                    .logical_vertex_location(element)
                    .map(|(prim, _)| prim as i64)
                    .unwrap_or(-1),
                _ => -1,
            })),
            Binding::Numprim => Ok(Value::Int(self.out.logical_prim_count() as i64)),
            Binding::Vtxnum => Ok(Value::Int(element as i64)),
            Binding::Elemnum => Ok(Value::Int(element as i64)),
            Binding::Frame => Ok(Value::Float(self.context.frame as f64)),
            Binding::Time => Ok(Value::Float(self.context.time as f64)),
            Binding::PrimP => self.prim_centroid(element).map(Value::Vec3),
            Binding::PrimN => self.prim_normal(element).map(Value::Vec3),
            Binding::Missing(message) => Err(self.rt(message.clone())),
            Binding::Custom(class, name, kind) => self.read_custom(*class, name, *kind),
        }
    }

    fn read_custom(&self, class: Class, name: &str, kind: AttrKind) -> Result<Value, VexError> {
        let attributes = attributes_for(&self.out, class);
        let element = match class {
            Class::Prim => self.out.prim_storage_row(self.elem).unwrap_or(self.elem),
            Class::Vertex => self
                .out
                .logical_vertex_corner(self.elem)
                .unwrap_or(self.elem),
            _ => self.elem,
        };
        let missing = || {
            self.rt(format!(
                "no {class_name} attribute {name}",
                class_name = class_name(class)
            ))
        };
        match kind {
            AttrKind::Float => attributes
                .floats
                .get(name)
                .and_then(|column| column.get(element))
                .map(|value| Value::Float(*value as f64))
                .ok_or_else(missing),
            AttrKind::Vec => attributes
                .vectors
                .get(name)
                .and_then(|column| column.get(element))
                .map(|value| Value::Vec3(*value))
                .ok_or_else(missing),
            AttrKind::Array => attributes
                .array(name, element)
                .map(|values| {
                    Value::Array(
                        values
                            .iter()
                            .map(|value| Value::Float(*value as f64))
                            .collect(),
                    )
                })
                .ok_or_else(missing),
            AttrKind::VecArray => attributes
                .vector_array(name, element)
                .map(|values| Value::Array(values.iter().copied().map(Value::Vec3).collect()))
                .ok_or_else(missing),
            AttrKind::Str => attributes
                .string(name, element)
                .map(|value| Value::Str(value.to_string()))
                .ok_or_else(missing),
            AttrKind::Dict => attributes
                .dict(name, element)
                .map(|value| {
                    Value::Dict(
                        value
                            .iter()
                            .map(|(key, item)| (key.clone(), json_to_value(item)))
                            .collect(),
                    )
                })
                .ok_or_else(missing),
            AttrKind::StrArray => attributes
                .string_array(name, element)
                .map(|values| Value::Array(values.iter().cloned().map(Value::Str).collect()))
                .ok_or_else(missing),
            AttrKind::Missing => Err(self.rt(format!(
                "no {class_name} attribute {name}",
                class_name = class_name(class)
            ))),
        }
    }

    pub(super) fn write_attr(&mut self, index: u32, value: Value) -> Result<(), VexError> {
        let binding = self
            .bindings
            .get(index as usize)
            .cloned()
            .ok_or_else(|| self.rt("bad attribute reference"))?;
        if let Binding::Custom(_, name, _) = &binding {
            if name == "input" && self.context.cop.is_some() {
                return Err(self.rt("@input is read-only"));
            }
        }
        let element = self.elem;
        match binding {
            Binding::P => {
                let position = value.as_vec3().map_err(|message| self.rt(message))?;
                match self.mode {
                    RunMode::Points => {
                        if let Some(slot) = self.out.positions.get_mut(element) {
                            *slot = position;
                        }
                    }
                    RunMode::Vertices => {
                        if let Some(point) = self.out.logical_vertex_point(element) {
                            if let Some(slot) = self.out.positions.get_mut(point as usize) {
                                *slot = position;
                            }
                        }
                    }
                    _ => {
                        return Err(self.rt("@P is read-only in this run mode"));
                    }
                }
                Ok(())
            }
            Binding::Cd => {
                let color = value.as_vec3().map_err(|message| self.rt(message))?;
                match self.mode {
                    RunMode::Points => {
                        if let Some(slot) = self.out.colors.get_mut(element) {
                            *slot = color;
                        }
                        Ok(())
                    }
                    mode => self.write_custom(
                        class_for(mode),
                        "Cd",
                        AttrKind::Missing,
                        Value::Vec3(color),
                    ),
                }
            }
            Binding::N => {
                let normal = value.as_vec3().map_err(|message| self.rt(message))?;
                let point = if self.mode == RunMode::Vertices {
                    self.out
                        .logical_vertex_point(element)
                        .map(|point| point as usize)
                        .unwrap_or(element)
                } else {
                    element
                };
                if let Some(slot) = self.out.normals.get_mut(point) {
                    *slot = normal;
                }
                Ok(())
            }
            Binding::Pscale => {
                let scale = value.as_f64().map_err(|message| self.rt(message))? as f32;
                if self.out.pscale.len() < self.out.positions.len() {
                    self.out.pscale.resize(self.out.positions.len(), 1.0);
                }
                if let Some(slot) = self.out.pscale.get_mut(element) {
                    *slot = scale;
                }
                Ok(())
            }
            Binding::Uv => {
                let uv = value.as_vec3().map_err(|message| self.rt(message))?;
                set_vector_column(
                    &mut self.out.attributes.vectors,
                    "uv",
                    self.out.positions.len(),
                    element,
                    uv,
                );
                Ok(())
            }
            Binding::Vel => {
                let velocity = value.as_vec3().map_err(|message| self.rt(message))?;
                set_vector_column(
                    &mut self.out.attributes.vectors,
                    "v",
                    self.out.positions.len(),
                    element,
                    velocity,
                );
                Ok(())
            }
            Binding::Id => {
                let id = value.as_i64().map_err(|message| self.rt(message))? as f32;
                set_float_column(
                    &mut self.out.attributes.floats,
                    "id",
                    self.out.positions.len(),
                    element,
                    id,
                );
                Ok(())
            }
            Binding::PrimP
            | Binding::PrimN
            | Binding::Ptnum
            | Binding::Numpt
            | Binding::Primnum
            | Binding::Numprim
            | Binding::Vtxnum
            | Binding::Elemnum
            | Binding::Frame
            | Binding::Time => Err(self.rt("this variable is read-only")),
            Binding::Missing(message) => Err(self.rt(message)),
            Binding::Custom(class, name, kind) => self.write_custom(class, &name, kind, value),
        }
    }

    fn write_custom(
        &mut self,
        class: Class,
        name: &str,
        kind: AttrKind,
        value: Value,
    ) -> Result<(), VexError> {
        let count = match class {
            Class::Point => self.out.positions.len(),
            Class::Vertex => self.out.logical_vertex_count(),
            Class::Prim => self.out.logical_prim_count(),
            Class::Detail => 1,
        };
        let element = if class == Class::Detail { 0 } else { self.elem };
        let targets: Vec<usize> = match class {
            Class::Prim => self
                .out
                .prim_storage_rows(element)
                .unwrap_or_else(|| vec![element]),
            Class::Vertex => self
                .out
                .logical_vertex_corner(element)
                .map(|corner| vec![corner])
                .unwrap_or_else(|| vec![element]),
            _ => vec![element],
        };
        enum Prepared {
            Float(f32),
            Vec(Vec3),
            Array(Vec<f32>),
            VecArray(Vec<Vec3>),
            Str(String),
            Dict(BTreeMap<String, serde_json::Value>),
            StrArray(Vec<String>),
        }
        let prepared = match kind {
            AttrKind::Float => {
                Prepared::Float(value.as_f64().map_err(|message| self.rt(message))? as f32)
            }
            AttrKind::Vec => Prepared::Vec(value.as_vec3().map_err(|message| self.rt(message))?),
            AttrKind::Array => {
                let values = value.as_array().map_err(|message| self.rt(message))?;
                let mut row = Vec::with_capacity(values.len());
                for item in values {
                    row.push(item.as_f64().map_err(|message| self.rt(message))? as f32);
                }
                Prepared::Array(row)
            }
            AttrKind::VecArray => {
                let values = value.as_array().map_err(|message| self.rt(message))?;
                let mut row = Vec::with_capacity(values.len());
                for item in values {
                    row.push(item.as_vec3().map_err(|message| self.rt(message))?);
                }
                Prepared::VecArray(row)
            }
            AttrKind::Str => Prepared::Str(
                value
                    .as_str()
                    .map_err(|message| self.rt(message))?
                    .to_string(),
            ),
            AttrKind::Dict => match value {
                Value::Dict(entries) => {
                    let mut map = BTreeMap::new();
                    for (key, item) in entries {
                        map.insert(
                            key,
                            value_to_json(&item).map_err(|message| self.rt(message))?,
                        );
                    }
                    Prepared::Dict(map)
                }
                other => {
                    return Err(self.rt(format!(
                        "dict attribute needs a dict, found {}",
                        other.type_name()
                    )));
                }
            },
            AttrKind::StrArray => match value {
                Value::Array(items) => {
                    let mut row = Vec::with_capacity(items.len());
                    for item in items {
                        row.push(
                            item.as_str()
                                .map_err(|message| self.rt(message))?
                                .to_string(),
                        );
                    }
                    Prepared::StrArray(row)
                }
                Value::Str(text) => Prepared::StrArray(vec![text]),
                other => {
                    return Err(self.rt(format!(
                        "string array attribute needs strings, found {}",
                        other.type_name()
                    )));
                }
            },
            AttrKind::Missing => match &value {
                Value::Array(items) if items.iter().any(|item| matches!(item, Value::Vec3(_))) => {
                    let mut row = Vec::with_capacity(items.len());
                    for item in items {
                        row.push(item.as_vec3().map_err(|message| self.rt(message))?);
                    }
                    Prepared::VecArray(row)
                }
                Value::Array(items) if !items.iter().all(|item| matches!(item, Value::Str(_))) => {
                    let mut row = Vec::with_capacity(items.len());
                    for item in items {
                        row.push(item.as_f64().map_err(|message| self.rt(message))? as f32);
                    }
                    Prepared::Array(row)
                }
                Value::Vec3(vector) => Prepared::Vec(*vector),
                Value::Vec2(vector) => Prepared::Vec(Vec3::new(vector.x, vector.y, 0.0)),
                Value::Str(text) => Prepared::Str(text.clone()),
                Value::Dict(entries) => {
                    let mut map = BTreeMap::new();
                    for (key, item) in entries {
                        map.insert(
                            key.clone(),
                            value_to_json(item).map_err(|message| self.rt(message))?,
                        );
                    }
                    Prepared::Dict(map)
                }
                Value::Array(items) if items.iter().all(|item| matches!(item, Value::Str(_))) => {
                    let mut row = Vec::with_capacity(items.len());
                    for item in items {
                        row.push(
                            item.as_str()
                                .map_err(|message| self.rt(message))?
                                .to_string(),
                        );
                    }
                    Prepared::StrArray(row)
                }
                other => {
                    Prepared::Float(other.as_f64().map_err(|message| self.rt(message))? as f32)
                }
            },
        };
        let storage_count = match class {
            Class::Prim => self.out.prim_storage_count(),
            Class::Vertex => self.out.indices.len(),
            _ => count,
        };
        let attributes = attributes_for_mut(&mut self.out, class);
        for target in targets {
            match &prepared {
                Prepared::Float(value) => {
                    set_float_column(&mut attributes.floats, name, storage_count, target, *value)
                }
                Prepared::Vec(value) => {
                    set_vector_column(&mut attributes.vectors, name, storage_count, target, *value)
                }
                Prepared::Array(row) => {
                    attributes.set_array(name, storage_count, target, row.clone())
                }
                Prepared::VecArray(row) => {
                    attributes.set_vector_array(name, storage_count, target, row.clone())
                }
                Prepared::Str(value) => {
                    attributes.set_string(name, storage_count, target, value.clone())
                }
                Prepared::Dict(value) => {
                    attributes.set_dict(name, storage_count, target, value.clone())
                }
                Prepared::StrArray(value) => {
                    attributes.set_string_array(name, storage_count, target, value.clone())
                }
            }
        }
        Ok(())
    }

    fn call(&mut self, name: &str, arguments: Vec<Value>) -> Result<Value, VexError> {
        if let Some(fields) = self.structs.get(name).cloned() {
            return self.build_struct(name, &fields, arguments);
        }
        if let Some(function) = self.functions.get(name).cloned() {
            return self.call_user(function, arguments);
        }
        self.builtin(name, arguments)
    }

    /// `Particle(1.5, {0, 1, 0})` builds a struct in field declaration order.
    pub(super) fn build_struct(
        &mut self,
        name: &str,
        fields: &[(String, Type)],
        arguments: Vec<Value>,
    ) -> Result<Value, VexError> {
        if arguments.len() != fields.len() {
            return Err(self.rt(format!(
                "{name} takes {} values, got {}",
                fields.len(),
                arguments.len()
            )));
        }
        let mut values = std::collections::BTreeMap::new();
        for ((field, ty), argument) in fields.iter().zip(arguments) {
            let value = argument
                .coerce(ty)
                .map_err(|message| self.rt(format!("{name}.{field}: {message}")))?;
            values.insert(field.clone(), value);
        }
        Ok(Value::Struct(name.to_string(), values))
    }

    /// `intersect` and `xyzdist` fill their trailing arguments, as in Houdini.
    /// The arguments are `&` references there, so a literal in that slot has
    /// nowhere to go and is an error.
    fn call_with_references(&mut self, name: &str, arguments: &[Expr]) -> Result<Value, VexError> {
        let values = arguments
            .iter()
            .map(|argument| self.eval_expr(argument))
            .collect::<Result<Vec<_>, _>>()?;
        self.input_index(&values)?;
        let origin = self.vec3(
            values
                .get(1)
                .ok_or_else(|| self.rt(format!("{name} needs an origin vector")))?,
        )?;
        if name == "intersect" {
            let direction = self.vec3(
                values
                    .get(2)
                    .ok_or_else(|| self.rt("intersect needs a direction vector"))?,
            )?;
            let hit = super::stdlib::intersect_mesh(self.input, origin, direction);
            let (prim, point, uv, distance) = match hit {
                Some(hit) => (hit.prim as i64, hit.point, hit.uv, hit.distance as f64),
                None => (-1, origin, glam::Vec2::ZERO, -1.0),
            };
            self.write_reference(arguments.get(3), Value::Vec3(point))?;
            self.write_reference(arguments.get(4), Value::Vec3(Vec3::new(uv.x, uv.y, 0.0)))?;
            self.write_reference(arguments.get(5), Value::Float(distance))?;
            return Ok(Value::Int(prim));
        }
        let hit = super::stdlib::closest_point(self.input, origin);
        let (prim, uv, distance) = match hit {
            Some(hit) => (hit.prim as i64, hit.uv, hit.distance as f64),
            None => (-1, glam::Vec2::ZERO, -1.0),
        };
        self.write_reference(arguments.get(2), Value::Int(prim))?;
        self.write_reference(arguments.get(3), Value::Vec3(Vec3::new(uv.x, uv.y, 0.0)))?;
        Ok(Value::Float(distance))
    }

    fn write_reference(&mut self, target: Option<&Expr>, value: Value) -> Result<(), VexError> {
        match target {
            Some(target) => self.assign_target(target, value),
            None => Ok(()),
        }
    }

    fn call_user(&mut self, function: Function, arguments: Vec<Value>) -> Result<Value, VexError> {
        if arguments.len() > function.params.len() {
            return Err(self.rt(format!(
                "{} takes {} arguments, got {}",
                function.name,
                function.params.len(),
                arguments.len()
            )));
        }
        self.depth += 1;
        if self.depth > MAX_CALL_DEPTH {
            self.depth -= 1;
            return Err(self.rt(format!("{} recursed too deeply", function.name)));
        }
        let mut scope = HashMap::new();
        for (index, param) in function.params.iter().enumerate() {
            let value = if let Some(value) = arguments.get(index) {
                value.clone()
            } else if let Some(default) = &param.default {
                self.eval_expr(default)?
            } else {
                self.depth -= 1;
                return Err(self.rt(format!(
                    "{} is missing argument {}",
                    function.name, param.name
                )));
            };
            let value = value
                .coerce(&param.ty)
                .map_err(|message| self.rt(format!("{}: {message}", param.name)))?;
            scope.insert(
                param.name.clone(),
                Var {
                    ty: param.ty.clone(),
                    value,
                },
            );
        }
        let saved = std::mem::replace(&mut self.scopes, vec![scope]);
        let flow = self.exec_block(&function.body);
        self.scopes = saved;
        self.depth -= 1;
        match flow? {
            Flow::Return(value) => Ok(value),
            _ => Ok(Value::Int(0)),
        }
    }

    /// Call a struct method on `receiver`. Fields and `this` are in scope in
    /// the body; both `this.field = ...` and `field = ...` write back to the
    /// receiver. This one path serves the interpreter and the bytecode VM.
    pub(super) fn call_method(
        &mut self,
        receiver: &mut Value,
        name: &str,
        arguments: Vec<Value>,
    ) -> Result<Value, VexError> {
        let struct_name = match &*receiver {
            Value::Struct(struct_name, _) => struct_name.clone(),
            other => {
                return Err(self.rt(format!(
                    "cannot call method {name} on {}",
                    other.type_name()
                )));
            }
        };
        let method = self
            .methods
            .get(&struct_name)
            .and_then(|methods| methods.get(name))
            .cloned()
            .ok_or_else(|| self.rt(format!("struct {struct_name} has no method {name}")))?;
        if arguments.len() > method.params.len() {
            return Err(self.rt(format!(
                "{struct_name}.{name} takes {} arguments, got {}",
                method.params.len(),
                arguments.len()
            )));
        }
        self.depth += 1;
        if self.depth > MAX_CALL_DEPTH {
            self.depth -= 1;
            return Err(self.rt(format!("{struct_name}.{name} recursed too deeply")));
        }
        let original = match &*receiver {
            Value::Struct(_, fields) => fields.clone(),
            _ => std::collections::BTreeMap::new(),
        };
        let mut scope = HashMap::new();
        for (field, value) in &original {
            scope.insert(
                field.clone(),
                Var {
                    ty: Type::from_value(value),
                    value: value.clone(),
                },
            );
        }
        scope.insert(
            "this".to_string(),
            Var {
                ty: Type::Struct(struct_name.clone()),
                value: receiver.clone(),
            },
        );
        // Defaults evaluate in the caller scope, like free function calls.
        let mut bound = Vec::with_capacity(method.params.len());
        for (index, param) in method.params.iter().enumerate() {
            let value = if let Some(value) = arguments.get(index) {
                value.clone()
            } else if let Some(default) = &param.default {
                self.eval_expr(default)?
            } else {
                self.depth -= 1;
                return Err(self.rt(format!(
                    "{struct_name}.{name} is missing argument {}",
                    param.name
                )));
            };
            let value = value
                .coerce(&param.ty)
                .map_err(|message| self.rt(format!("{struct_name}.{name}: {message}")))?;
            bound.push((param.name.clone(), param.ty.clone(), value));
        }
        for (param, ty, value) in bound {
            scope.insert(param, Var { ty, value });
        }
        let saved = std::mem::replace(&mut self.scopes, vec![scope]);
        let flow = self.exec_block(&method.body);
        let scope_after = self.scopes.first().cloned().unwrap_or_default();
        self.scopes = saved;
        self.depth -= 1;
        let flow = flow?;
        if let Value::Struct(_, fields) = receiver {
            let this_fields = scope_after.get("this").and_then(|var| match &var.value {
                Value::Struct(_, fields) => Some(fields.clone()),
                _ => None,
            });
            for (field, original_value) in &original {
                if let Some(updated) = this_fields
                    .as_ref()
                    .and_then(|fields| fields.get(field))
                    .filter(|updated| *updated != original_value)
                {
                    fields.insert(field.clone(), updated.clone());
                } else if let Some(var) = scope_after.get(field)
                    && &var.value != original_value
                {
                    fields.insert(field.clone(), var.value.clone());
                }
            }
        }
        match flow {
            Flow::Return(value) => Ok(value),
            _ => Ok(Value::Int(0)),
        }
    }

    pub(super) fn apply_unary(&self, op: UnOp, value: Value) -> Result<Value, VexError> {
        match op {
            UnOp::Neg => match value {
                Value::Int(value) => Ok(Value::Int(-value)),
                Value::Float(value) => Ok(Value::Float(-value)),
                Value::Vec2(value) => Ok(Value::Vec2(-value)),
                Value::Vec3(value) => Ok(Value::Vec3(-value)),
                Value::Vec4(value) => Ok(Value::Vec4(-value)),
                Value::Mat3(mut value) => {
                    for item in value.iter_mut() {
                        *item = -*item;
                    }
                    Ok(Value::Mat3(value))
                }
                other => Err(self.rt(format!("cannot negate {}", other.type_name()))),
            },
            UnOp::Not => Ok(Value::Int(i64::from(!value.truthy()))),
            UnOp::BitNot => Ok(Value::Int(!value.as_i64().map_err(|m| self.rt(m))?)),
        }
    }

    pub(super) fn apply_binary(
        &self,
        op: BinOp,
        left: Value,
        mut right: Value,
    ) -> Result<Value, VexError> {
        if let Value::Mat3(_) = left {
            if matches!(right, Value::Array(_)) {
                right = Value::Vec3(right.as_vec3().map_err(|m| self.rt(m))?);
            }
        }
        match op {
            BinOp::Eq | BinOp::Ne => {
                let equal = values_equal(&left, &right);
                Ok(Value::Int(i64::from(if op == BinOp::Eq {
                    equal
                } else {
                    !equal
                })))
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let left = left.as_f64().map_err(|message| self.rt(message))?;
                let right = right.as_f64().map_err(|message| self.rt(message))?;
                let result = match op {
                    BinOp::Lt => left < right,
                    BinOp::Le => left <= right,
                    BinOp::Gt => left > right,
                    _ => left >= right,
                };
                Ok(Value::Int(i64::from(result)))
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => {
                let left = left.as_i64().map_err(|message| self.rt(message))?;
                let right = right.as_i64().map_err(|message| self.rt(message))?;
                let value = match op {
                    BinOp::BitAnd => left & right,
                    BinOp::BitOr => left | right,
                    BinOp::BitXor => left ^ right,
                    BinOp::Shl => left.checked_shl((right & 63) as u32).unwrap_or(0),
                    _ => left.checked_shr((right & 63) as u32).unwrap_or(0),
                };
                Ok(Value::Int(value))
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                if let (Value::Mat3(a), Value::Mat3(b)) = (&left, &right) {
                    return Ok(Value::Mat3(match op {
                        BinOp::Add => add_matrices(a, b),
                        BinOp::Sub => sub_matrices(a, b),
                        BinOp::Mul => mul_matrices(a, b),
                        _ => return Err(self.rt("matrices only support +, - and *")),
                    }));
                }
                if let (Value::Mat2(a), Value::Mat2(b)) = (&left, &right) {
                    return Ok(Value::Mat2(match op {
                        BinOp::Add => [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]],
                        BinOp::Sub => [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]],
                        BinOp::Mul => [
                            a[0] * b[0] + a[1] * b[2],
                            a[0] * b[1] + a[1] * b[3],
                            a[2] * b[0] + a[3] * b[2],
                            a[2] * b[1] + a[3] * b[3],
                        ],
                        _ => return Err(self.rt("matrices only support +, - and *")),
                    }));
                }
                if op == BinOp::Mul {
                    if let (Value::Mat3(matrix), Value::Vec3(vector)) = (&left, &right) {
                        return Ok(Value::Vec3(mat3_mul_vec3(matrix, *vector)));
                    }
                    if let (Value::Vec3(vector), Value::Mat3(matrix)) = (&left, &right) {
                        return Ok(Value::Vec3(vec3_mul_mat3(*vector, matrix)));
                    }
                    if let (Value::Mat3(matrix), Value::Float(scale)) = (&left, &right) {
                        let mut out = *matrix;
                        for item in out.iter_mut() {
                            *item *= scale;
                        }
                        return Ok(Value::Mat3(out));
                    }
                    if let (Value::Float(scale), Value::Mat3(matrix)) = (&left, &right) {
                        let mut out = *matrix;
                        for item in out.iter_mut() {
                            *item *= scale;
                        }
                        return Ok(Value::Mat3(out));
                    }
                }
                if let Some(result) = vector_math(op, &left, &right) {
                    return Ok(result);
                }
                match (&left, &right) {
                    (Value::Str(a), Value::Str(b)) if op == BinOp::Add => {
                        return Ok(Value::Str(format!("{a}{b}")));
                    }
                    _ => {}
                }
                let a = left.as_f64().map_err(|message| self.rt(message))?;
                let b = right.as_f64().map_err(|message| self.rt(message))?;
                if matches!(op, BinOp::Div | BinOp::Mod) && b == 0.0 {
                    return Err(self.rt("division by zero"));
                }
                let both_int = matches!(left, Value::Int(_)) && matches!(right, Value::Int(_));
                if both_int {
                    let a = a as i64;
                    let b = b as i64;
                    return Ok(Value::Int(match op {
                        BinOp::Add => a + b,
                        BinOp::Sub => a - b,
                        BinOp::Mul => a * b,
                        BinOp::Div => a / b,
                        _ => a % b,
                    }));
                }
                Ok(Value::Float(match op {
                    BinOp::Add => a + b,
                    BinOp::Sub => a - b,
                    BinOp::Mul => a * b,
                    BinOp::Div => a / b,
                    _ => a % b,
                }))
            }
            BinOp::And | BinOp::Or => unreachable!("short circuited earlier"),
        }
    }

    pub(super) fn point_position(&self, point: usize) -> Result<Vec3, VexError> {
        self.out
            .positions
            .get(point)
            .copied()
            .ok_or_else(|| self.rt(format!("point {point} does not exist")))
    }

    pub(super) fn prim_points(&self, prim: usize) -> Result<Vec<usize>, VexError> {
        if let Some(points) = self.out.logical_prim_points(prim) {
            if prim < self.out.logical_prim_count() {
                return Ok(points.into_iter().map(|point| point as usize).collect());
            }
        }
        Err(self.rt(format!("primitive {prim} does not exist")))
    }

    pub(super) fn prim_centroid(&self, prim: usize) -> Result<Vec3, VexError> {
        self.out
            .logical_prim_centroid(prim)
            .ok_or_else(|| self.rt(format!("primitive {prim} does not exist")))
    }

    pub(super) fn prim_normal(&self, prim: usize) -> Result<Vec3, VexError> {
        self.out
            .logical_prim_normal(prim)
            .ok_or_else(|| self.rt(format!("primitive {prim} does not exist")))
    }

    pub(super) fn random(&mut self) -> f64 {
        self.rand_state = splitmix64(self.rand_state);
        (self.rand_state >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn class_name(class: Class) -> &'static str {
    match class {
        Class::Point => "point",
        Class::Vertex => "vertex",
        Class::Prim => "primitive",
        Class::Detail => "detail",
    }
}

fn set_float_column(
    columns: &mut std::collections::BTreeMap<String, Vec<f32>>,
    name: &str,
    count: usize,
    index: usize,
    value: f32,
) {
    if index >= count {
        return;
    }
    let column = columns.entry(name.to_string()).or_default();
    column.resize(count, 0.0);
    column[index] = value;
}

fn set_vector_column(
    columns: &mut std::collections::BTreeMap<String, Vec<Vec3>>,
    name: &str,
    count: usize,
    index: usize,
    value: Vec3,
) {
    if index >= count {
        return;
    }
    let column = columns
        .entry(name.to_string())
        .or_insert_with(|| vec![Vec3::ZERO; count]);
    column.resize(count, Vec3::ZERO);
    column[index] = value;
}

pub(super) fn default_value(ty: &Type) -> Value {
    match ty {
        Type::Int => Value::Int(0),
        Type::Float => Value::Float(0.0),
        Type::Vec2 => Value::Vec2(Vec2::ZERO),
        Type::Vec3 => Value::Vec3(Vec3::ZERO),
        Type::Vec4 => Value::Vec4(Vec4::ZERO),
        Type::Mat2 => Value::Mat2([0.0; 4]),
        Type::Mat3 => Value::Mat3([0.0; 9]),
        Type::Str => Value::Str(String::new()),
        Type::Dict => Value::Dict(std::collections::BTreeMap::new()),
        Type::Struct(name) => Value::Struct(name.clone(), std::collections::BTreeMap::new()),
        Type::Array(_) => Value::Array(Vec::new()),
        Type::Auto => Value::Int(0),
        Type::Void => Value::Int(0),
    }
}

impl Type {
    pub(super) fn from_value(value: &Value) -> Type {
        match value {
            Value::Int(_) => Type::Int,
            Value::Float(_) => Type::Float,
            Value::Vec2(_) => Type::Vec2,
            Value::Vec3(_) => Type::Vec3,
            Value::Vec4(_) => Type::Vec4,
            Value::Mat2(_) => Type::Mat2,
            Value::Mat3(_) => Type::Mat3,
            Value::Str(_) => Type::Str,
            Value::Dict(_) => Type::Dict,
            Value::Struct(name, _) => Type::Struct(name.clone()),
            Value::Array(items) => Type::Array(Box::new(
                items.first().map(Type::from_value).unwrap_or(Type::Auto),
            )),
        }
    }
}

fn values_equal(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::Float(a), Value::Float(b)) => a == b,
        (Value::Int(a), Value::Float(b)) => (*a as f64) == *b,
        (Value::Float(a), Value::Int(b)) => *a == (*b as f64),
        (Value::Str(a), Value::Str(b)) => a == b,
        (Value::Vec2(a), Value::Vec2(b)) => a == b,
        (Value::Vec3(a), Value::Vec3(b)) => a == b,
        (Value::Vec4(a), Value::Vec4(b)) => a == b,
        (Value::Struct(an, a), Value::Struct(bn, b)) => an == bn && a == b,
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| values_equal(a, b))
        }
        _ => false,
    }
}

fn vector_components(value: &Value) -> Option<(Vec<f64>, usize)> {
    match value {
        Value::Vec2(value) => Some((vec![value.x as f64, value.y as f64], 2)),
        Value::Vec3(value) => Some((vec![value.x as f64, value.y as f64, value.z as f64], 3)),
        Value::Vec4(value) => Some((
            vec![
                value.x as f64,
                value.y as f64,
                value.z as f64,
                value.w as f64,
            ],
            4,
        )),
        Value::Array(items) => {
            let vector = value.as_vec3().ok()?;
            let _ = items;
            Some((vec![vector.x as f64, vector.y as f64, vector.z as f64], 3))
        }
        _ => None,
    }
}

fn vector_math(op: BinOp, left: &Value, right: &Value) -> Option<Value> {
    let (left_values, left_dim) = vector_components(left)?;
    let (right_values, right_dim) = match vector_components(right) {
        Some(value) => value,
        None => {
            let scalar = right.as_f64().ok()?;
            (vec![scalar], 1)
        }
    };
    let dimension = left_dim.max(right_dim);
    let mut out = Vec::with_capacity(dimension);
    for index in 0..dimension {
        let a = left_values[index.min(left_values.len() - 1)];
        let b = right_values[index.min(right_values.len() - 1)];
        let value = match op {
            BinOp::Add => a + b,
            BinOp::Sub => a - b,
            BinOp::Mul => a * b,
            BinOp::Div => {
                if b == 0.0 {
                    return None;
                }
                a / b
            }
            BinOp::Mod => {
                if b == 0.0 {
                    return None;
                }
                a % b
            }
            _ => return None,
        };
        out.push(value);
    }
    Some(match left_dim {
        2 => Value::Vec2(Vec2::new(out[0] as f32, out[1] as f32)),
        3 => Value::Vec3(Vec3::new(out[0] as f32, out[1] as f32, out[2] as f32)),
        _ => Value::Vec4(Vec4::new(
            out[0] as f32,
            out[1] as f32,
            out[2] as f32,
            out.get(3).copied().unwrap_or(0.0) as f32,
        )),
    })
}

fn mat3_mul_vec3(matrix: &[f64; 9], vector: Vec3) -> Vec3 {
    Vec3::new(
        (matrix[0] * vector.x as f64 + matrix[1] * vector.y as f64 + matrix[2] * vector.z as f64)
            as f32,
        (matrix[3] * vector.x as f64 + matrix[4] * vector.y as f64 + matrix[5] * vector.z as f64)
            as f32,
        (matrix[6] * vector.x as f64 + matrix[7] * vector.y as f64 + matrix[8] * vector.z as f64)
            as f32,
    )
}

fn vec3_mul_mat3(vector: Vec3, matrix: &[f64; 9]) -> Vec3 {
    Vec3::new(
        (vector.x as f64 * matrix[0] + vector.y as f64 * matrix[3] + vector.z as f64 * matrix[6])
            as f32,
        (vector.x as f64 * matrix[1] + vector.y as f64 * matrix[4] + vector.z as f64 * matrix[7])
            as f32,
        (vector.x as f64 * matrix[2] + vector.y as f64 * matrix[5] + vector.z as f64 * matrix[8])
            as f32,
    )
}

fn add_matrices(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    let mut out = [0.0; 9];
    for index in 0..9 {
        out[index] = a[index] + b[index];
    }
    out
}

fn sub_matrices(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    let mut out = [0.0; 9];
    for index in 0..9 {
        out[index] = a[index] - b[index];
    }
    out
}

fn mul_matrices(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    let mut out = [0.0; 9];
    for row in 0..3 {
        for column in 0..3 {
            let mut value = 0.0;
            for index in 0..3 {
                value += a[row * 3 + index] * b[index * 3 + column];
            }
            out[row * 3 + column] = value;
        }
    }
    out
}

pub(super) fn set_component(value: &mut Value, name: &str, new_value: Value) -> Result<(), String> {
    if let Value::Struct(_, fields) = value {
        return match fields.get_mut(name) {
            Some(field) => {
                let ty = Type::from_value(field);
                *field = new_value.coerce(&ty)?;
                Ok(())
            }
            None => Err(format!("this struct has no field {name}")),
        };
    }
    let index = match name {
        "x" | "r" | "u" => 0,
        "y" | "g" | "v" => 1,
        "z" | "b" => 2,
        "w" | "a" => 3,
        _ => return Err(format!("unknown component .{name}")),
    };
    let scalar = new_value.as_f64()? as f32;
    match value {
        Value::Vec2(vector) => match index {
            0 => vector.x = scalar,
            1 => vector.y = scalar,
            _ => return Err(format!("vector2 has no .{name}")),
        },
        Value::Vec3(vector) => match index {
            0 => vector.x = scalar,
            1 => vector.y = scalar,
            2 => vector.z = scalar,
            _ => return Err(format!("vector has no .{name}")),
        },
        Value::Vec4(vector) => match index {
            0 => vector.x = scalar,
            1 => vector.y = scalar,
            2 => vector.z = scalar,
            _ => vector.w = scalar,
        },
        other => return Err(format!("cannot write .{name} on {}", other.type_name())),
    }
    Ok(())
}

fn splitmix64(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = value;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
