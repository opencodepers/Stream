//! VEX bytecode compiler and register virtual machine.
//!
//! The compiler lowers the parsed AST into a linear register program. Every
//! function becomes one instruction stream with its own register file. The VM
//! runs the same shared VEX helpers as the interpreter (attributes, builtins,
//! coercion and geometry access), so both engines agree on values and errors.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use super::ast::{BinOp, Expr, Program, Stmt, UnOp};
use super::eval::{Interp, MAX_CALL_DEPTH, MAX_ITERATIONS};
use super::{Type, Value, VexError};

#[derive(Clone, Debug)]
pub(crate) enum Const {
    Int(i64),
    Float(f64),
    Str(String),
}

impl Const {
    fn value(&self) -> Value {
        match self {
            Const::Int(value) => Value::Int(*value),
            Const::Float(value) => Value::Float(*value),
            Const::Str(value) => Value::Str(value.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CallArg {
    Reg(u32),
    Missing,
}

#[derive(Debug)]
pub(crate) struct ParamInfo {
    pub name: String,
    pub ty: Type,
    pub default: Option<Expr>,
}

#[derive(Debug)]
pub(crate) enum Instr {
    Const {
        dst: u32,
        value: Const,
    },
    LoadSlot {
        dst: u32,
        slot: u32,
    },
    StoreSlot {
        slot: u32,
        src: u32,
        name: String,
    },
    Declare {
        slot: u32,
        src: u32,
        ty: Type,
        name: String,
    },
    DeclareDefault {
        slot: u32,
        ty: Type,
        name: String,
    },
    DeclareLoop {
        slot: u32,
        src: u32,
        ty: Option<Type>,
        name: String,
    },
    LoadAttr {
        dst: u32,
        index: u32,
    },
    StoreAttr {
        index: u32,
        src: u32,
    },
    LoadGlobal {
        dst: u32,
        name: String,
    },
    StoreGlobal {
        name: String,
        src: u32,
    },
    Move {
        dst: u32,
        src: u32,
    },
    Unary {
        dst: u32,
        op: UnOp,
        src: u32,
    },
    Binary {
        dst: u32,
        op: BinOp,
        left: u32,
        right: u32,
    },
    TruthyToInt {
        dst: u32,
        src: u32,
    },
    Jump {
        target: usize,
    },
    JumpIfFalse {
        cond: u32,
        target: usize,
    },
    JumpIfTrue {
        cond: u32,
        target: usize,
    },
    Tick,
    CallBuiltin {
        dst: u32,
        name: String,
        args: Vec<u32>,
    },
    CallUser {
        dst: u32,
        function: usize,
        args: Vec<CallArg>,
    },
    CallReference {
        dst: u32,
        name: String,
        args: Vec<u32>,
        outputs: Vec<u32>,
    },
    MakeArray {
        dst: u32,
        items: Vec<u32>,
    },
    MakeDict {
        dst: u32,
    },
    MakeIterable {
        dst: u32,
        src: u32,
    },
    DictKey {
        dst: u32,
        key: u32,
    },
    DictSet {
        dict: u32,
        key: u32,
        value: u32,
    },
    IterCheck {
        iterable: u32,
        index: u32,
        item: u32,
        end: usize,
    },
    IndexGet {
        dst: u32,
        base: u32,
        index: u32,
    },
    IndexSet {
        dst: u32,
        base: u32,
        index: u32,
        value: u32,
    },
    MemberGet {
        dst: u32,
        base: u32,
        name: String,
    },
    MemberSet {
        dst: u32,
        base: u32,
        name: String,
        value: u32,
    },
    StructNew {
        dst: u32,
        name: String,
        args: Vec<u32>,
    },
    MethodCall {
        dst: u32,
        receiver: u32,
        name: String,
        args: Vec<u32>,
    },
    Error {
        message: String,
    },
    Return {
        src: Option<u32>,
    },
}

impl Instr {
    fn disasm(&self, attrs: &[String]) -> String {
        let attr = |index: u32| {
            attrs
                .get(index as usize)
                .map(|name| format!("@{name}"))
                .unwrap_or_else(|| format!("attr[{index}]"))
        };
        let list = |regs: &[u32]| {
            regs.iter()
                .map(|reg| format!("r{reg}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match self {
            Instr::Const { dst, value } => format!("r{dst} = const {value:?}"),
            Instr::LoadSlot { dst, slot } => format!("r{dst} = local[{slot}]"),
            Instr::StoreSlot { slot, src, name } => {
                format!("local[{slot}] ({name}) = r{src}")
            }
            Instr::Declare {
                slot,
                src,
                ty,
                name,
            } => format!("declare local[{slot}] {name}: {ty:?} = r{src}"),
            Instr::DeclareDefault { slot, ty, name } => {
                format!("declare local[{slot}] {name}: {ty:?} = default")
            }
            Instr::DeclareLoop {
                slot,
                src,
                ty,
                name,
            } => format!("foreach declare local[{slot}] {name}: {ty:?} = r{src}"),
            Instr::LoadAttr { dst, index } => format!("r{dst} = load {}", attr(*index)),
            Instr::StoreAttr { index, src } => format!("store {} = r{src}", attr(*index)),
            Instr::LoadGlobal { dst, name } => format!("r{dst} = load global {name}"),
            Instr::StoreGlobal { name, src } => format!("store global {name} = r{src}"),
            Instr::Move { dst, src } => format!("r{dst} = r{src}"),
            Instr::Unary { dst, op, src } => format!("r{dst} = {op:?} r{src}"),
            Instr::Binary {
                dst,
                op,
                left,
                right,
            } => format!("r{dst} = r{left} {op:?} r{right}"),
            Instr::TruthyToInt { dst, src } => format!("r{dst} = bool_to_int r{src}"),
            Instr::Jump { target } => format!("jump {target:04}"),
            Instr::JumpIfFalse { cond, target } => {
                format!("jump_if_false r{cond} -> {target:04}")
            }
            Instr::JumpIfTrue { cond, target } => {
                format!("jump_if_true r{cond} -> {target:04}")
            }
            Instr::Tick => "tick".to_string(),
            Instr::CallBuiltin { dst, name, args } => {
                format!("r{dst} = builtin {name}({})", list(args))
            }
            Instr::CallUser {
                dst,
                function,
                args,
            } => {
                let args = args
                    .iter()
                    .map(|arg| match arg {
                        CallArg::Reg(reg) => format!("r{reg}"),
                        CallArg::Missing => "missing".to_string(),
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("r{dst} = call function[{function}]({args})")
            }
            Instr::CallReference {
                dst,
                name,
                args,
                outputs,
            } => format!(
                "r{dst} = refcall {name}({}) outputs [{}]",
                list(args),
                list(outputs)
            ),
            Instr::MakeArray { dst, items } => format!("r{dst} = array [{}]", list(items)),
            Instr::MakeDict { dst } => format!("r{dst} = dict {{}}"),
            Instr::MakeIterable { dst, src } => {
                format!("r{dst} = iterable r{src}")
            }
            Instr::DictKey { dst, key } => format!("r{dst} = dict_key r{key}"),
            Instr::DictSet { dict, key, value } => {
                format!("dict r{dict}[r{key}] = r{value}")
            }
            Instr::IterCheck {
                iterable,
                index,
                item,
                end,
            } => format!("iter_check r{iterable} r{index} -> r{item} else {end:04}"),
            Instr::IndexGet { dst, base, index } => {
                format!("r{dst} = index r{base}[r{index}]")
            }
            Instr::IndexSet {
                dst,
                base,
                index,
                value,
            } => format!("r{dst} = index_set r{base}[r{index}] = r{value}"),
            Instr::MemberGet { dst, base, name } => {
                format!("r{dst} = member r{base}.{name}")
            }
            Instr::MemberSet {
                dst,
                base,
                name,
                value,
            } => format!("r{dst} = member_set r{base}.{name} = r{value}"),
            Instr::StructNew { dst, name, args } => {
                format!("r{dst} = struct {name}({})", list(args))
            }
            Instr::MethodCall {
                dst,
                receiver,
                name,
                args,
            } => format!("r{dst} = r{receiver}.{name}({})", list(args)),
            Instr::Error { message } => format!("error {message:?}"),
            Instr::Return { src } => match src {
                Some(src) => format!("return r{src}"),
                None => "return 0".to_string(),
            },
        }
    }
}

pub(crate) struct FunctionBytecode {
    pub name: String,
    pub params: Vec<ParamInfo>,
    pub registers: u32,
    pub code: Vec<Instr>,
}

pub(crate) struct Bytecode {
    pub functions: Vec<FunctionBytecode>,
    pub indices: HashMap<String, usize>,
    pub attrs: Vec<String>,
    pub structs: HashMap<String, Vec<(String, Type)>>,
}

impl Bytecode {
    pub fn disassemble(&self) -> String {
        let mut out = String::new();
        for (index, function) in self.functions.iter().enumerate() {
            let _ = writeln!(
                out,
                "function {} ({} registers, {} params) [{}]",
                function.name,
                function.registers,
                function.params.len(),
                if index == 0 { "main" } else { "user" }
            );
            for (pc, instr) in function.code.iter().enumerate() {
                let _ = writeln!(out, "  {pc:04}  {}", instr.disasm(&self.attrs));
            }
        }
        out
    }
}

struct LoopCtx {
    breaks: Vec<usize>,
    continues: Vec<usize>,
}

struct Compiler<'a> {
    program: &'a Program,
    indices: &'a HashMap<String, usize>,
    code: Vec<Instr>,
    next_reg: u32,
    scopes: Vec<HashMap<String, u32>>,
    loops: Vec<LoopCtx>,
}

fn compile_function_with_program(
    program: &Program,
    name: &str,
    params: &[super::ast::ParamDef],
    body: &[Stmt],
    indices: &HashMap<String, usize>,
) -> FunctionBytecode {
    let mut compiler = Compiler {
        program,
        indices,
        code: Vec::new(),
        next_reg: 0,
        scopes: vec![HashMap::new()],
        loops: Vec::new(),
    };
    let mut param_info = Vec::with_capacity(params.len());
    for (slot, param) in params.iter().enumerate() {
        let reg = compiler.next_reg;
        compiler.next_reg += 1;
        compiler
            .scopes
            .last_mut()
            .expect("scope exists")
            .insert(param.name.clone(), reg);
        debug_assert_eq!(reg as usize, slot);
        param_info.push(ParamInfo {
            name: param.name.clone(),
            ty: param.ty.clone(),
            default: param.default.clone(),
        });
    }
    compiler.compile_statements(body);
    FunctionBytecode {
        name: name.to_string(),
        params: param_info,
        registers: compiler.next_reg.max(1),
        code: compiler.code,
    }
}

impl<'a> Compiler<'a> {
    fn temp(&mut self) -> u32 {
        let reg = self.next_reg;
        self.next_reg += 1;
        reg
    }

    fn slot(&mut self, name: &str) -> u32 {
        let reg = self.next_reg;
        self.next_reg += 1;
        self.scopes
            .last_mut()
            .expect("scope exists")
            .insert(name.to_string(), reg);
        reg
    }

    fn lookup(&self, name: &str) -> Option<u32> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    fn emit(&mut self, instr: Instr) -> usize {
        let index = self.code.len();
        self.code.push(instr);
        index
    }

    fn patch(&mut self, index: usize) {
        let target = self.code.len();
        match &mut self.code[index] {
            Instr::Jump { target: slot }
            | Instr::JumpIfFalse { target: slot, .. }
            | Instr::JumpIfTrue { target: slot, .. }
            | Instr::IterCheck { end: slot, .. } => *slot = target,
            _ => {}
        }
    }

    fn patch_to(&mut self, jumps: &[usize], target: usize) {
        for index in jumps {
            match &mut self.code[*index] {
                Instr::Jump { target: slot }
                | Instr::JumpIfFalse { target: slot, .. }
                | Instr::JumpIfTrue { target: slot, .. }
                | Instr::IterCheck { end: slot, .. } => *slot = target,
                _ => {}
            }
        }
    }

    fn compile_statements(&mut self, statements: &[Stmt]) {
        for statement in statements {
            self.compile_stmt(statement);
        }
    }

    fn compile_scoped(&mut self, statements: &[Stmt]) {
        self.scopes.push(HashMap::new());
        self.compile_statements(statements);
        self.scopes.pop();
    }

    fn compile_stmt(&mut self, statement: &Stmt) {
        match statement {
            Stmt::VarDecl { ty, name, init } => {
                if let Some(init) = init {
                    let value = self.compile_expr(init);
                    let slot = self.slot(name);
                    self.emit(Instr::Declare {
                        slot,
                        src: value,
                        ty: ty.clone(),
                        name: name.clone(),
                    });
                } else {
                    let slot = self.slot(name);
                    self.emit(Instr::DeclareDefault {
                        slot,
                        ty: ty.clone(),
                        name: name.clone(),
                    });
                }
            }
            Stmt::Assign { target, op, value } => {
                let value_reg = self.compile_expr(value);
                let value_reg = if let Some(op) = op {
                    let old = self.compile_expr(target);
                    let result = self.temp();
                    self.emit(Instr::Binary {
                        dst: result,
                        op: *op,
                        left: old,
                        right: value_reg,
                    });
                    result
                } else {
                    value_reg
                };
                self.store_lvalue(target, value_reg);
            }
            Stmt::Expr(expression) => {
                self.compile_expr(expression);
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                let cond = self.compile_expr(cond);
                let skip_then = self.emit(Instr::JumpIfFalse {
                    cond,
                    target: usize::MAX,
                });
                self.compile_scoped(then_body);
                if else_body.is_empty() {
                    self.patch(skip_then);
                } else {
                    let skip_else = self.emit(Instr::Jump { target: usize::MAX });
                    self.patch(skip_then);
                    self.compile_scoped(else_body);
                    self.patch(skip_else);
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
                    self.compile_stmt(init);
                }
                let loop_start = self.code.len();
                self.emit(Instr::Tick);
                let exit = cond.as_ref().map(|cond| {
                    let cond = self.compile_expr(cond);
                    self.emit(Instr::JumpIfFalse {
                        cond,
                        target: usize::MAX,
                    })
                });
                self.loops.push(LoopCtx {
                    breaks: Vec::new(),
                    continues: Vec::new(),
                });
                self.compile_scoped(body);
                let continue_target = self.code.len();
                let continues =
                    std::mem::take(&mut self.loops.last_mut().expect("loop context").continues);
                self.patch_to(&continues, continue_target);
                if let Some(step) = step {
                    self.compile_expr(step);
                }
                self.emit(Instr::Jump { target: loop_start });
                let end = self.code.len();
                if let Some(exit) = exit {
                    self.patch_to(&[exit], end);
                }
                let context = self.loops.pop().expect("loop context");
                self.patch_to(&context.breaks, end);
                self.scopes.pop();
            }
            Stmt::Foreach {
                ty,
                name,
                iter,
                body,
            } => {
                let source = self.compile_expr(iter);
                let iterable = self.temp();
                self.emit(Instr::MakeIterable {
                    dst: iterable,
                    src: source,
                });
                let index = self.temp();
                self.emit(Instr::Const {
                    dst: index,
                    value: Const::Int(0),
                });
                let loop_start = self.code.len();
                let item = self.temp();
                let check = self.emit(Instr::IterCheck {
                    iterable,
                    index,
                    item,
                    end: usize::MAX,
                });
                self.emit(Instr::Tick);
                self.scopes.push(HashMap::new());
                let slot = self.slot(name);
                self.emit(Instr::DeclareLoop {
                    slot,
                    src: item,
                    ty: ty.clone(),
                    name: name.clone(),
                });
                self.loops.push(LoopCtx {
                    breaks: Vec::new(),
                    continues: Vec::new(),
                });
                self.compile_statements(body);
                let context = self.loops.pop().expect("loop context");
                self.patch_to(&context.continues, loop_start);
                self.emit(Instr::Jump { target: loop_start });
                self.scopes.pop();
                let end = self.code.len();
                self.patch_to(&[check], end);
                self.patch_to(&context.breaks, end);
            }
            Stmt::While { cond, body } => {
                let loop_start = self.code.len();
                self.emit(Instr::Tick);
                let cond = self.compile_expr(cond);
                let exit = self.emit(Instr::JumpIfFalse {
                    cond,
                    target: usize::MAX,
                });
                self.loops.push(LoopCtx {
                    breaks: Vec::new(),
                    continues: Vec::new(),
                });
                self.compile_scoped(body);
                let context = self.loops.pop().expect("loop context");
                self.patch_to(&context.continues, loop_start);
                self.emit(Instr::Jump { target: loop_start });
                let end = self.code.len();
                self.patch_to(&[exit], end);
                self.patch_to(&context.breaks, end);
            }
            Stmt::DoWhile { body, cond } => {
                let loop_start = self.code.len();
                self.emit(Instr::Tick);
                self.loops.push(LoopCtx {
                    breaks: Vec::new(),
                    continues: Vec::new(),
                });
                self.compile_scoped(body);
                let continue_target = self.code.len();
                let cond = self.compile_expr(cond);
                self.emit(Instr::JumpIfTrue {
                    cond,
                    target: loop_start,
                });
                let context = self.loops.pop().expect("loop context");
                self.patch_to(&context.continues, continue_target);
                let end = self.code.len();
                self.patch_to(&context.breaks, end);
            }
            Stmt::Break => {
                if self.loops.is_empty() {
                    self.emit(Instr::Error {
                        message: "break or continue outside a loop".to_string(),
                    });
                } else {
                    let jump = self.emit(Instr::Jump { target: usize::MAX });
                    self.loops
                        .last_mut()
                        .expect("loop context")
                        .breaks
                        .push(jump);
                }
            }
            Stmt::Continue => {
                if self.loops.is_empty() {
                    self.emit(Instr::Error {
                        message: "break or continue outside a loop".to_string(),
                    });
                } else {
                    let jump = self.emit(Instr::Jump { target: usize::MAX });
                    self.loops
                        .last_mut()
                        .expect("loop context")
                        .continues
                        .push(jump);
                }
            }
            Stmt::Return(value) => {
                let src = value.as_ref().map(|value| self.compile_expr(value));
                self.emit(Instr::Return { src });
            }
        }
    }

    fn store_lvalue(&mut self, target: &Expr, value: u32) {
        match target {
            Expr::Var(name) => {
                if let Some(slot) = self.lookup(name) {
                    self.emit(Instr::StoreSlot {
                        slot,
                        src: value,
                        name: name.clone(),
                    });
                } else {
                    self.emit(Instr::StoreGlobal {
                        name: name.clone(),
                        src: value,
                    });
                }
            }
            Expr::Attr(index) => {
                self.emit(Instr::StoreAttr {
                    index: *index,
                    src: value,
                });
            }
            Expr::Member(base, name) => {
                let base_value = self.compile_expr(base);
                let modified = self.temp();
                self.emit(Instr::MemberSet {
                    dst: modified,
                    base: base_value,
                    name: name.clone(),
                    value,
                });
                self.store_lvalue(base, modified);
            }
            Expr::Index(base, index) => {
                let base_value = self.compile_expr(base);
                let index_value = self.compile_expr(index);
                let modified = self.temp();
                self.emit(Instr::IndexSet {
                    dst: modified,
                    base: base_value,
                    index: index_value,
                    value,
                });
                self.store_lvalue(base, modified);
            }
            _ => {
                self.emit(Instr::Error {
                    message: "this expression cannot be assigned to".to_string(),
                });
            }
        }
    }

    fn compile_expr(&mut self, expression: &Expr) -> u32 {
        match expression {
            Expr::Int(value) => {
                let dst = self.temp();
                self.emit(Instr::Const {
                    dst,
                    value: Const::Int(*value),
                });
                dst
            }
            Expr::Float(value) => {
                let dst = self.temp();
                self.emit(Instr::Const {
                    dst,
                    value: Const::Float(*value),
                });
                dst
            }
            Expr::Str(value) => {
                let dst = self.temp();
                self.emit(Instr::Const {
                    dst,
                    value: Const::Str(value.clone()),
                });
                dst
            }
            Expr::Attr(index) => {
                let dst = self.temp();
                self.emit(Instr::LoadAttr { dst, index: *index });
                dst
            }
            Expr::Var(name) => {
                let dst = self.temp();
                if let Some(slot) = self.lookup(name) {
                    self.emit(Instr::LoadSlot { dst, slot });
                } else {
                    self.emit(Instr::LoadGlobal {
                        dst,
                        name: name.clone(),
                    });
                }
                dst
            }
            Expr::Array(items) => {
                let regs: Vec<u32> = items.iter().map(|item| self.compile_expr(item)).collect();
                let dst = self.temp();
                self.emit(Instr::MakeArray { dst, items: regs });
                dst
            }
            Expr::Dict(entries) => {
                let dict = self.temp();
                self.emit(Instr::MakeDict { dst: dict });
                for (key, value) in entries {
                    let key_reg = self.compile_expr(key);
                    let key_text = self.temp();
                    self.emit(Instr::DictKey {
                        dst: key_text,
                        key: key_reg,
                    });
                    let value_reg = self.compile_expr(value);
                    self.emit(Instr::DictSet {
                        dict,
                        key: key_text,
                        value: value_reg,
                    });
                }
                dict
            }
            Expr::Unary(op, value) => {
                let src = self.compile_expr(value);
                let dst = self.temp();
                self.emit(Instr::Unary { dst, op: *op, src });
                dst
            }
            Expr::Binary(op, left, right) => match op {
                BinOp::And => {
                    let left = self.compile_expr(left);
                    let dst = self.temp();
                    let false_jump = self.emit(Instr::JumpIfFalse {
                        cond: left,
                        target: usize::MAX,
                    });
                    let right = self.compile_expr(right);
                    self.emit(Instr::TruthyToInt { dst, src: right });
                    let end_jump = self.emit(Instr::Jump { target: usize::MAX });
                    self.patch(false_jump);
                    self.emit(Instr::Const {
                        dst,
                        value: Const::Int(0),
                    });
                    self.patch(end_jump);
                    dst
                }
                BinOp::Or => {
                    let left = self.compile_expr(left);
                    let dst = self.temp();
                    let true_jump = self.emit(Instr::JumpIfTrue {
                        cond: left,
                        target: usize::MAX,
                    });
                    let right = self.compile_expr(right);
                    self.emit(Instr::TruthyToInt { dst, src: right });
                    let end_jump = self.emit(Instr::Jump { target: usize::MAX });
                    self.patch(true_jump);
                    self.emit(Instr::Const {
                        dst,
                        value: Const::Int(1),
                    });
                    self.patch(end_jump);
                    dst
                }
                _ => {
                    let left = self.compile_expr(left);
                    let right = self.compile_expr(right);
                    let dst = self.temp();
                    self.emit(Instr::Binary {
                        dst,
                        op: *op,
                        left,
                        right,
                    });
                    dst
                }
            },
            Expr::Ternary(cond, then_value, else_value) => {
                let cond = self.compile_expr(cond);
                let dst = self.temp();
                let else_jump = self.emit(Instr::JumpIfFalse {
                    cond,
                    target: usize::MAX,
                });
                let then_reg = self.compile_expr(then_value);
                self.emit(Instr::Move { dst, src: then_reg });
                let end_jump = self.emit(Instr::Jump { target: usize::MAX });
                self.patch(else_jump);
                let else_reg = self.compile_expr(else_value);
                self.emit(Instr::Move { dst, src: else_reg });
                self.patch(end_jump);
                dst
            }
            Expr::Index(base, index) => {
                let base = self.compile_expr(base);
                let index = self.compile_expr(index);
                let dst = self.temp();
                self.emit(Instr::IndexGet { dst, base, index });
                dst
            }
            Expr::Member(base, name) => {
                let base = self.compile_expr(base);
                let dst = self.temp();
                self.emit(Instr::MemberGet {
                    dst,
                    base,
                    name: name.clone(),
                });
                dst
            }
            Expr::MethodCall(base, name, arguments) => {
                let receiver = self.compile_expr(base);
                let args: Vec<u32> = arguments
                    .iter()
                    .map(|argument| self.compile_expr(argument))
                    .collect();
                let dst = self.temp();
                self.emit(Instr::MethodCall {
                    dst,
                    receiver,
                    name: name.clone(),
                    args,
                });
                if matches!(
                    base.as_ref(),
                    Expr::Var(_) | Expr::Attr(_) | Expr::Member(_, _) | Expr::Index(_, _)
                ) {
                    self.store_lvalue(base, receiver);
                }
                dst
            }
            Expr::Call(name, arguments) => self.compile_call(name, arguments),
            Expr::IncDec(target, inc, prefix) => {
                let old = self.compile_expr(target);
                let one = self.temp();
                self.emit(Instr::Const {
                    dst: one,
                    value: Const::Float(if *inc { 1.0 } else { -1.0 }),
                });
                let new = self.temp();
                self.emit(Instr::Binary {
                    dst: new,
                    op: BinOp::Add,
                    left: old,
                    right: one,
                });
                self.store_lvalue(target, new);
                let dst = self.temp();
                self.emit(Instr::Move {
                    dst,
                    src: if *prefix { new } else { old },
                });
                dst
            }
        }
    }

    fn compile_call(&mut self, name: &str, arguments: &[Expr]) -> u32 {
        if name == "intersect" || name == "xyzdist" {
            let args: Vec<u32> = arguments
                .iter()
                .map(|argument| self.compile_expr(argument))
                .collect();
            let outputs = if name == "intersect" {
                vec![self.temp(), self.temp(), self.temp()]
            } else {
                vec![self.temp(), self.temp()]
            };
            let dst = self.temp();
            self.emit(Instr::CallReference {
                dst,
                name: name.to_string(),
                args,
                outputs: outputs.clone(),
            });
            let first_ref = if name == "intersect" { 3 } else { 2 };
            for (offset, target) in arguments.iter().enumerate().skip(first_ref) {
                let output = offset - first_ref;
                if let Some(reg) = outputs.get(output).copied() {
                    self.store_lvalue(target, reg);
                }
            }
            return dst;
        }
        if self.program.structs.contains_key(name) {
            let args: Vec<u32> = arguments
                .iter()
                .map(|argument| self.compile_expr(argument))
                .collect();
            let dst = self.temp();
            self.emit(Instr::StructNew {
                dst,
                name: name.to_string(),
                args,
            });
            return dst;
        }
        if let Some(function_index) = self.indices.get(name).copied() {
            let params = &self.program.functions[name].params;
            let mut args = Vec::new();
            for (index, argument) in arguments.iter().enumerate() {
                if index < params.len() {
                    let reg = self.compile_expr(argument);
                    args.push(CallArg::Reg(reg));
                } else {
                    // Extra arguments are evaluated, then the call reports the
                    // arity error, matching the interpreter.
                    let reg = self.compile_expr(argument);
                    args.push(CallArg::Reg(reg));
                }
            }
            if arguments.len() <= params.len() {
                let mut missing = false;
                for param in params.iter().skip(arguments.len()) {
                    if missing {
                        args.push(CallArg::Missing);
                    } else if let Some(default) = &param.default {
                        let reg = self.compile_expr(default);
                        args.push(CallArg::Reg(reg));
                    } else {
                        args.push(CallArg::Missing);
                        missing = true;
                    }
                }
            }
            let dst = self.temp();
            self.emit(Instr::CallUser {
                dst,
                function: function_index,
                args,
            });
            return dst;
        }
        let args: Vec<u32> = arguments
            .iter()
            .map(|argument| self.compile_expr(argument))
            .collect();
        let dst = self.temp();
        self.emit(Instr::CallBuiltin {
            dst,
            name: name.to_string(),
            args,
        });
        dst
    }
}

struct Frame {
    function: usize,
    regs: Vec<Value>,
    types: Vec<Type>,
    pc: usize,
    return_to: Option<u32>,
}

fn make_frame(
    interp: &mut Interp<'_>,
    bytecode: &Bytecode,
    function: usize,
    args: &[Option<Value>],
) -> Result<Frame, VexError> {
    let info = &bytecode.functions[function];
    let mut regs = vec![Value::Int(0); info.registers as usize];
    let mut types = vec![Type::Auto; info.registers as usize];
    for (index, param) in info.params.iter().enumerate() {
        let value = match args.get(index) {
            Some(Some(value)) => value.clone(),
            Some(None) => {
                return Err(interp.rt(format!("{} is missing argument {}", info.name, param.name)));
            }
            None => {
                if let Some(default) = &param.default {
                    interp.eval_expr(default)?
                } else {
                    return Err(
                        interp.rt(format!("{} is missing argument {}", info.name, param.name))
                    );
                }
            }
        };
        let value = value
            .coerce(&param.ty)
            .map_err(|message| interp.rt(format!("{}: {message}", param.name)))?;
        regs[index] = value;
        types[index] = param.ty.clone();
    }
    Ok(Frame {
        function,
        regs,
        types,
        pc: 0,
        return_to: None,
    })
}

pub(crate) fn run(interp: &mut Interp<'_>, bytecode: &Bytecode) -> Result<(), VexError> {
    execute(interp, bytecode, 0, &[])
}

pub(crate) fn run_entry(
    interp: &mut Interp<'_>,
    bytecode: &Bytecode,
    name: &str,
) -> Result<(), VexError> {
    let function = *bytecode
        .indices
        .get(name)
        .ok_or_else(|| interp.rt(format!("entry function {name} is not defined")))?;
    execute(interp, bytecode, function, &[])
}

fn fast_binary(op: BinOp, left: &Value, right: &Value) -> Option<Value> {
    match (left, right) {
        (Value::Int(a), Value::Int(b)) => {
            let a = *a;
            let b = *b;
            Some(match op {
                BinOp::Add => Value::Int(a.wrapping_add(b)),
                BinOp::Sub => Value::Int(a.wrapping_sub(b)),
                BinOp::Mul => Value::Int(a.wrapping_mul(b)),
                BinOp::Div if b != 0 => Value::Int(a.wrapping_div(b)),
                BinOp::Mod if b != 0 => Value::Int(a.wrapping_rem(b)),
                BinOp::Eq => Value::Int(i64::from(a == b)),
                BinOp::Ne => Value::Int(i64::from(a != b)),
                BinOp::Lt => Value::Int(i64::from(a < b)),
                BinOp::Le => Value::Int(i64::from(a <= b)),
                BinOp::Gt => Value::Int(i64::from(a > b)),
                BinOp::Ge => Value::Int(i64::from(a >= b)),
                BinOp::BitAnd => Value::Int(a & b),
                BinOp::BitOr => Value::Int(a | b),
                BinOp::BitXor => Value::Int(a ^ b),
                BinOp::Shl => Value::Int(a.checked_shl((b & 63) as u32).unwrap_or(0)),
                BinOp::Shr => Value::Int(a.checked_shr((b & 63) as u32).unwrap_or(0)),
                _ => return None,
            })
        }
        (Value::Float(a), Value::Float(b)) => {
            let a = *a;
            let b = *b;
            Some(match op {
                BinOp::Add => Value::Float(a + b),
                BinOp::Sub => Value::Float(a - b),
                BinOp::Mul => Value::Float(a * b),
                BinOp::Div if b != 0.0 => Value::Float(a / b),
                BinOp::Mod if b != 0.0 => Value::Float(a % b),
                BinOp::Eq => Value::Int(i64::from(a == b)),
                BinOp::Ne => Value::Int(i64::from(a != b)),
                BinOp::Lt => Value::Int(i64::from(a < b)),
                BinOp::Le => Value::Int(i64::from(a <= b)),
                BinOp::Gt => Value::Int(i64::from(a > b)),
                BinOp::Ge => Value::Int(i64::from(a >= b)),
                _ => return None,
            })
        }
        (Value::Int(a), Value::Float(b)) => {
            let a = *a as f64;
            let b = *b;
            Some(match op {
                BinOp::Add => Value::Float(a + b),
                BinOp::Sub => Value::Float(a - b),
                BinOp::Mul => Value::Float(a * b),
                BinOp::Div if b != 0.0 => Value::Float(a / b),
                BinOp::Mod if b != 0.0 => Value::Float(a % b),
                BinOp::Eq => Value::Int(i64::from(a == b)),
                BinOp::Ne => Value::Int(i64::from(a != b)),
                BinOp::Lt => Value::Int(i64::from(a < b)),
                BinOp::Le => Value::Int(i64::from(a <= b)),
                BinOp::Gt => Value::Int(i64::from(a > b)),
                BinOp::Ge => Value::Int(i64::from(a >= b)),
                _ => return None,
            })
        }
        (Value::Float(a), Value::Int(b)) => {
            let a = *a;
            let b = *b as f64;
            Some(match op {
                BinOp::Add => Value::Float(a + b),
                BinOp::Sub => Value::Float(a - b),
                BinOp::Mul => Value::Float(a * b),
                BinOp::Div if b != 0.0 => Value::Float(a / b),
                BinOp::Mod if b != 0.0 => Value::Float(a % b),
                BinOp::Eq => Value::Int(i64::from(a == b)),
                BinOp::Ne => Value::Int(i64::from(a != b)),
                BinOp::Lt => Value::Int(i64::from(a < b)),
                BinOp::Le => Value::Int(i64::from(a <= b)),
                BinOp::Gt => Value::Int(i64::from(a > b)),
                BinOp::Ge => Value::Int(i64::from(a >= b)),
                _ => return None,
            })
        }
        _ => None,
    }
}

fn fast_unary(op: UnOp, value: &Value) -> Option<Value> {
    match (op, value) {
        (UnOp::Neg, Value::Int(value)) => Some(Value::Int(value.wrapping_neg())),
        (UnOp::Neg, Value::Float(value)) => Some(Value::Float(-*value)),
        (UnOp::Not, Value::Int(value)) => Some(Value::Int(i64::from(*value == 0))),
        (UnOp::Not, Value::Float(value)) => {
            Some(Value::Int(i64::from(!(*value != 0.0 && value.is_finite()))))
        }
        (UnOp::BitNot, Value::Int(value)) => Some(Value::Int(!*value)),
        _ => None,
    }
}

fn index_set(
    interp: &Interp<'_>,
    mut base: Value,
    index: Value,
    value: Value,
) -> Result<Value, VexError> {
    match &mut base {
        Value::Array(items) => {
            let position = index.as_i64().map_err(|message| interp.rt(message))?;
            if position < 0 || position as usize >= items.len() {
                return Err(interp.rt(format!(
                    "array index {position} is out of range (length {})",
                    items.len()
                )));
            }
            items[position as usize] = value;
        }
        Value::Dict(entries) => {
            let key = index
                .as_str()
                .map_err(|message| interp.rt(message))?
                .to_string();
            entries.insert(key, value);
        }
        other => return Err(interp.rt(format!("cannot index {}", other.type_name()))),
    }
    Ok(base)
}

fn reference_call(
    interp: &mut Interp<'_>,
    name: &str,
    values: &[Value],
) -> Result<(Value, Vec<Value>), VexError> {
    interp.input_index(values)?;
    let origin = interp.vec3(
        values
            .get(1)
            .ok_or_else(|| interp.rt(format!("{name} needs an origin vector")))?,
    )?;
    if name == "intersect" {
        let direction = interp.vec3(
            values
                .get(2)
                .ok_or_else(|| interp.rt("intersect needs a direction vector"))?,
        )?;
        let hit = super::stdlib::intersect_mesh(interp.input, origin, direction);
        let (prim, point, uv, distance) = match hit {
            Some(hit) => (hit.prim as i64, hit.point, hit.uv, hit.distance as f64),
            None => (-1, origin, glam::Vec2::ZERO, -1.0),
        };
        Ok((
            Value::Int(prim),
            vec![
                Value::Vec3(point),
                Value::Vec3(glam::Vec3::new(uv.x, uv.y, 0.0)),
                Value::Float(distance),
            ],
        ))
    } else {
        let hit = super::stdlib::closest_point(interp.input, origin);
        let (prim, uv, distance) = match hit {
            Some(hit) => (hit.prim as i64, hit.uv, hit.distance as f64),
            None => (-1, glam::Vec2::ZERO, -1.0),
        };
        Ok((
            Value::Float(distance),
            vec![
                Value::Int(prim),
                Value::Vec3(glam::Vec3::new(uv.x, uv.y, 0.0)),
            ],
        ))
    }
}

fn execute(
    interp: &mut Interp<'_>,
    bytecode: &Bytecode,
    start: usize,
    args: &[Option<Value>],
) -> Result<(), VexError> {
    let start_frame = make_frame(interp, bytecode, start, args)?;
    let mut frames = vec![start_frame];
    loop {
        let function = frames.last().expect("frame exists").function;
        let pc = frames.last().expect("frame exists").pc;
        let code = &bytecode.functions[function].code;
        if pc >= code.len() {
            let finished = frames.pop().expect("frame exists");
            let value = Value::Int(0);
            if let Some(dst) = finished.return_to {
                frames.last_mut().expect("caller frame exists").regs[dst as usize] = value;
                continue;
            }
            return Ok(());
        }
        frames.last_mut().expect("frame exists").pc = pc + 1;
        match &code[pc] {
            Instr::Const { dst, value } => {
                frames.last_mut().expect("frame").regs[*dst as usize] = value.value();
            }
            Instr::LoadSlot { dst, slot } => {
                let value = frames.last().expect("frame").regs[*slot as usize].clone();
                frames.last_mut().expect("frame").regs[*dst as usize] = value;
            }
            Instr::StoreSlot { slot, src, name } => {
                let frame = frames.last().expect("frame");
                let value = frame.regs[*src as usize].clone();
                let ty = frame.types[*slot as usize].clone();
                let value = value
                    .coerce(&ty)
                    .map_err(|message| interp.rt(format!("{name}: {message}")))?;
                frames.last_mut().expect("frame").regs[*slot as usize] = value;
            }
            Instr::Declare {
                slot,
                src,
                ty,
                name,
            } => {
                let value = frames.last().expect("frame").regs[*src as usize].clone();
                let value = value
                    .coerce(ty)
                    .map_err(|message| interp.rt(format!("{name}: {message}")))?;
                let stored_type = if *ty == Type::Auto {
                    Type::from_value(&value)
                } else {
                    ty.clone()
                };
                let frame = frames.last_mut().expect("frame");
                frame.regs[*slot as usize] = value;
                frame.types[*slot as usize] = stored_type;
            }
            Instr::DeclareDefault { slot, ty, name } => {
                let value = super::eval::default_value(ty);
                let value = value
                    .coerce(ty)
                    .map_err(|message| interp.rt(format!("{name}: {message}")))?;
                let stored_type = if *ty == Type::Auto {
                    Type::from_value(&value)
                } else {
                    ty.clone()
                };
                let frame = frames.last_mut().expect("frame");
                frame.regs[*slot as usize] = value;
                frame.types[*slot as usize] = stored_type;
            }
            Instr::DeclareLoop {
                slot,
                src,
                ty,
                name,
            } => {
                let value = frames.last().expect("frame").regs[*src as usize].clone();
                let (value, stored_type) = match ty {
                    Some(ty) => {
                        let value = value
                            .coerce(ty)
                            .map_err(|message| interp.rt(format!("{name}: {message}")))?;
                        (value, ty.clone())
                    }
                    None => {
                        let stored_type = Type::from_value(&value);
                        (value, stored_type)
                    }
                };
                let frame = frames.last_mut().expect("frame");
                frame.regs[*slot as usize] = value;
                frame.types[*slot as usize] = stored_type;
            }
            Instr::LoadAttr { dst, index } => {
                let value = interp.read_attr(*index)?;
                frames.last_mut().expect("frame").regs[*dst as usize] = value;
            }
            Instr::StoreAttr { index, src } => {
                let value = frames.last().expect("frame").regs[*src as usize].clone();
                interp.write_attr(*index, value)?;
            }
            Instr::LoadGlobal { dst, name } => {
                let value = interp.read_name(name)?;
                frames.last_mut().expect("frame").regs[*dst as usize] = value;
            }
            Instr::StoreGlobal { name, src: _ } => {
                if name.starts_with('$') {
                    return Err(interp.rt(format!("{name} is read-only")));
                }
                return Err(interp.rt(format!("undefined variable {name}")));
            }
            Instr::Move { dst, src } => {
                let value = frames.last().expect("frame").regs[*src as usize].clone();
                frames.last_mut().expect("frame").regs[*dst as usize] = value;
            }
            Instr::Unary { dst, op, src } => {
                let value = frames.last().expect("frame").regs[*src as usize].clone();
                let result = if let Some(result) = fast_unary(*op, &value) {
                    result
                } else {
                    interp.apply_unary(*op, value)?
                };
                frames.last_mut().expect("frame").regs[*dst as usize] = result;
            }
            Instr::Binary {
                dst,
                op,
                left,
                right,
            } => {
                let frame = frames.last().expect("frame");
                let left_value = frame.regs[*left as usize].clone();
                let right_value = frame.regs[*right as usize].clone();
                let result = if let Some(result) = fast_binary(*op, &left_value, &right_value) {
                    result
                } else {
                    interp.apply_binary(*op, left_value, right_value)?
                };
                frames.last_mut().expect("frame").regs[*dst as usize] = result;
            }
            Instr::TruthyToInt { dst, src } => {
                let value = frames.last().expect("frame").regs[*src as usize].truthy();
                frames.last_mut().expect("frame").regs[*dst as usize] =
                    Value::Int(i64::from(value));
            }
            Instr::Jump { target } => {
                frames.last_mut().expect("frame").pc = *target;
            }
            Instr::JumpIfFalse { cond, target } => {
                let value = frames.last().expect("frame").regs[*cond as usize].truthy();
                if !value {
                    frames.last_mut().expect("frame").pc = *target;
                }
            }
            Instr::JumpIfTrue { cond, target } => {
                let value = frames.last().expect("frame").regs[*cond as usize].truthy();
                if value {
                    frames.last_mut().expect("frame").pc = *target;
                }
            }
            Instr::Tick => {
                interp.iterations += 1;
                if interp.iterations > MAX_ITERATIONS {
                    return Err(interp.rt("loop ran more than 20 million iterations"));
                }
            }
            Instr::CallBuiltin { dst, name, args } => {
                let frame = frames.last().expect("frame");
                let values: Vec<Value> = args
                    .iter()
                    .map(|reg| frame.regs[*reg as usize].clone())
                    .collect();
                let result = interp.builtin(name, values)?;
                frames.last_mut().expect("frame").regs[*dst as usize] = result;
            }
            Instr::CallUser {
                dst,
                function,
                args,
            } => {
                let info = &bytecode.functions[*function];
                if args.len() > info.params.len() {
                    return Err(interp.rt(format!(
                        "{name} takes {expected} arguments, got {got}",
                        name = info.name,
                        expected = info.params.len(),
                        got = args.len()
                    )));
                }
                if frames.len() > MAX_CALL_DEPTH {
                    return Err(interp.rt(format!("{} recursed too deeply", info.name)));
                }
                let mut values = Vec::with_capacity(args.len());
                {
                    let frame = frames.last().expect("frame");
                    for arg in args {
                        match arg {
                            CallArg::Reg(reg) => {
                                values.push(Some(frame.regs[*reg as usize].clone()))
                            }
                            CallArg::Missing => values.push(None),
                        }
                    }
                }
                let mut callee = make_frame(interp, bytecode, *function, &values)?;
                callee.return_to = Some(*dst);
                frames.push(callee);
            }
            Instr::CallReference {
                dst,
                name,
                args,
                outputs,
            } => {
                let frame = frames.last().expect("frame");
                let values: Vec<Value> = args
                    .iter()
                    .map(|reg| frame.regs[*reg as usize].clone())
                    .collect();
                let (result, ref_outputs) = reference_call(interp, name, &values)?;
                let frame = frames.last_mut().expect("frame");
                frame.regs[*dst as usize] = result;
                for (reg, value) in outputs.iter().zip(ref_outputs) {
                    frame.regs[*reg as usize] = value;
                }
            }
            Instr::MakeArray { dst, items } => {
                let frame = frames.last().expect("frame");
                let values: Vec<Value> = items
                    .iter()
                    .map(|reg| frame.regs[*reg as usize].clone())
                    .collect();
                frames.last_mut().expect("frame").regs[*dst as usize] = Value::Array(values);
            }
            Instr::MakeDict { dst } => {
                frames.last_mut().expect("frame").regs[*dst as usize] =
                    Value::Dict(BTreeMap::new());
            }
            Instr::MakeIterable { dst, src } => {
                let value = frames.last().expect("frame").regs[*src as usize].clone();
                let items = match value {
                    Value::Array(items) => items,
                    Value::Str(text) => text
                        .chars()
                        .map(|character| Value::Str(character.to_string()))
                        .collect(),
                    Value::Dict(entries) => entries.keys().cloned().map(Value::Str).collect(),
                    other => {
                        return Err(interp.rt(format!(
                            "foreach needs an array, string or dict, found {}",
                            other.type_name()
                        )));
                    }
                };
                frames.last_mut().expect("frame").regs[*dst as usize] = Value::Array(items);
            }
            Instr::DictKey { dst, key } => {
                let key = frames.last().expect("frame").regs[*key as usize].clone();
                let key = key
                    .as_str()
                    .map_err(|message| interp.rt(message))?
                    .to_string();
                frames.last_mut().expect("frame").regs[*dst as usize] = Value::Str(key);
            }
            Instr::DictSet { dict, key, value } => {
                let frame = frames.last().expect("frame");
                let key = frame.regs[*key as usize]
                    .as_str()
                    .map_err(|message| interp.rt(message))?
                    .to_string();
                let value = frame.regs[*value as usize].clone();
                if let Value::Dict(entries) =
                    &mut frames.last_mut().expect("frame").regs[*dict as usize]
                {
                    entries.insert(key, value);
                }
            }
            Instr::IterCheck {
                iterable,
                index,
                item,
                end,
            } => {
                let frame = frames.last().expect("frame");
                let length = match &frame.regs[*iterable as usize] {
                    Value::Array(items) => items.len(),
                    _ => 0,
                };
                let position = match frame.regs[*index as usize] {
                    Value::Int(value) => value.max(0) as usize,
                    _ => 0,
                };
                if position >= length {
                    frames.last_mut().expect("frame").pc = *end;
                } else {
                    let value = match &frame.regs[*iterable as usize] {
                        Value::Array(items) => items[position].clone(),
                        _ => Value::Int(0),
                    };
                    let frame = frames.last_mut().expect("frame");
                    frame.regs[*item as usize] = value;
                    frame.regs[*index as usize] = Value::Int(position as i64 + 1);
                }
            }
            Instr::IndexGet { dst, base, index } => {
                let frame = frames.last().expect("frame");
                let base = frame.regs[*base as usize].clone();
                let index = frame.regs[*index as usize].clone();
                let value = interp.index_value(&base, &index)?;
                frames.last_mut().expect("frame").regs[*dst as usize] = value;
            }
            Instr::IndexSet {
                dst,
                base,
                index,
                value,
            } => {
                let frame = frames.last().expect("frame");
                let base = frame.regs[*base as usize].clone();
                let index = frame.regs[*index as usize].clone();
                let value = frame.regs[*value as usize].clone();
                let modified = index_set(interp, base, index, value)?;
                frames.last_mut().expect("frame").regs[*dst as usize] = modified;
            }
            Instr::MemberGet { dst, base, name } => {
                let base = frames.last().expect("frame").regs[*base as usize].clone();
                let value = interp.component(&base, name)?;
                frames.last_mut().expect("frame").regs[*dst as usize] = value;
            }
            Instr::MemberSet {
                dst,
                base,
                name,
                value,
            } => {
                let frame = frames.last().expect("frame");
                let mut base = frame.regs[*base as usize].clone();
                let value = frame.regs[*value as usize].clone();
                super::eval::set_component(&mut base, name, value)
                    .map_err(|message| interp.rt(message))?;
                frames.last_mut().expect("frame").regs[*dst as usize] = base;
            }
            Instr::StructNew { dst, name, args } => {
                let frame = frames.last().expect("frame");
                let values: Vec<Value> = args
                    .iter()
                    .map(|reg| frame.regs[*reg as usize].clone())
                    .collect();
                let fields = bytecode.structs.get(name).cloned().unwrap_or_default();
                let value = interp.build_struct(name, &fields, values)?;
                frames.last_mut().expect("frame").regs[*dst as usize] = value;
            }
            Instr::MethodCall {
                dst,
                receiver,
                name,
                args,
            } => {
                let (mut receiver_value, values) = {
                    let frame = frames.last().expect("frame");
                    (
                        frame.regs[*receiver as usize].clone(),
                        args.iter()
                            .map(|reg| frame.regs[*reg as usize].clone())
                            .collect::<Vec<_>>(),
                    )
                };
                let result = interp.call_method(&mut receiver_value, name, values)?;
                let frame = frames.last_mut().expect("frame");
                frame.regs[*receiver as usize] = receiver_value;
                frame.regs[*dst as usize] = result;
            }
            Instr::Error { message } => {
                return Err(interp.rt(message.clone()));
            }
            Instr::Return { src } => {
                let value = src
                    .map(|reg| frames.last().expect("frame").regs[reg as usize].clone())
                    .unwrap_or(Value::Int(0));
                let finished = frames.pop().expect("frame exists");
                if let Some(dst) = finished.return_to {
                    frames.last_mut().expect("caller frame exists").regs[dst as usize] = value;
                    continue;
                }
                return Ok(());
            }
        }
    }
}

pub(crate) fn compile_program(program: &Program) -> Bytecode {
    let mut names: Vec<String> = program.functions.keys().cloned().collect();
    names.sort();
    let mut indices = HashMap::new();
    for (slot, name) in names.iter().enumerate() {
        indices.insert(name.clone(), slot + 1);
    }
    let mut functions = Vec::with_capacity(names.len() + 1);
    functions.push(compile_function_with_program(
        program,
        "<main>",
        &[],
        &program.statements,
        &indices,
    ));
    for name in &names {
        if let Some(function) = program.functions.get(name) {
            functions.push(compile_function_with_program(
                program,
                &function.name,
                &function.params,
                &function.body,
                &indices,
            ));
        }
    }
    Bytecode {
        functions,
        indices,
        attrs: program.attrs.clone(),
        structs: program.structs.clone(),
    }
}
