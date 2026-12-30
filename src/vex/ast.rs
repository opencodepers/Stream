//! AST and recursive-descent parser for VEX.
//!
//! The grammar follows Houdini closely enough for everyday snippets:
//! declarations, expressions, assignment, if/else, for, foreach, while, do,
//! break, continue, return, and functions with typed parameters and defaults.

use std::collections::HashMap;
use std::rc::Rc;

use super::lexer::{Lexer, Tok, Token};
use super::{Type, VexError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Clone, Debug)]
pub(crate) enum Expr {
    Int(i64),
    Float(f64),
    Str(String),
    Attr(u32),
    Var(String),
    Array(Vec<Expr>),
    Dict(Vec<(Expr, Expr)>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Index(Box<Expr>, Box<Expr>),
    Member(Box<Expr>, String),
    MethodCall(Box<Expr>, String, Vec<Expr>),
    Call(String, Vec<Expr>),
    IncDec(Box<Expr>, bool, bool),
}

#[derive(Clone, Debug)]
pub(crate) struct ParamDef {
    pub ty: Type,
    pub name: String,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug)]
pub(crate) struct Function {
    pub name: String,
    pub params: Vec<ParamDef>,
    pub body: Vec<Stmt>,
}

/// A method declared inside a struct body. Methods run with the receiver's
/// fields in scope and `this` bound to the receiver; changed fields are copied
/// back to the receiver after the call.
#[derive(Clone, Debug)]
pub(crate) struct Method {
    pub name: String,
    pub ret: Type,
    pub params: Vec<ParamDef>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub(crate) enum Stmt {
    VarDecl {
        ty: Type,
        name: String,
        init: Option<Expr>,
    },
    Assign {
        target: Expr,
        op: Option<BinOp>,
        value: Expr,
    },
    Expr(Expr),
    If {
        cond: Expr,
        then_body: Vec<Stmt>,
        else_body: Vec<Stmt>,
    },
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        step: Option<Expr>,
        body: Vec<Stmt>,
    },
    Foreach {
        ty: Option<Type>,
        name: String,
        iter: Expr,
        body: Vec<Stmt>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    DoWhile {
        body: Vec<Stmt>,
        cond: Expr,
    },
    Break,
    Continue,
    Return(Option<Expr>),
}

pub struct Program {
    pub(crate) functions: HashMap<String, Function>,
    pub(crate) statements: Vec<Stmt>,
    pub(crate) attrs: Vec<String>,
    /// User structs, with their fields in declaration order.
    pub(crate) structs: HashMap<String, Vec<(String, Type)>>,
    /// User struct methods, keyed by struct name and then method name.
    pub(crate) methods: HashMap<String, HashMap<String, Method>>,
    /// The compiled register bytecode for this program.
    pub(crate) bytecode: Option<Rc<super::vm::Bytecode>>,
}

pub fn compile(source: &str) -> Result<Program, VexError> {
    if source.trim().is_empty() {
        let mut program = Program {
            functions: HashMap::new(),
            statements: Vec::new(),
            attrs: Vec::new(),
            structs: HashMap::new(),
            methods: HashMap::new(),
            bytecode: None,
        };
        program.bytecode = Some(Rc::new(super::vm::compile_program(&program)));
        return Ok(program);
    }
    let (tokens, attrs) = Lexer::new(source).tokens()?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
        structs: HashMap::new(),
        methods: HashMap::new(),
    };
    let mut functions = HashMap::new();
    let mut statements = Vec::new();
    while !parser.check(&Tok::Eof) {
        if parser.struct_ahead() {
            let (name, fields, methods) = parser.struct_definition()?;
            parser.structs.insert(name.clone(), fields);
            parser.methods.insert(name, methods);
            continue;
        }
        if parser.function_ahead() {
            let function = parser.function()?;
            if functions.contains_key(&function.name) {
                return Err(parser.error(format!("function {} is defined twice", function.name)));
            }
            functions.insert(function.name.clone(), function);
        } else {
            statements.push(parser.statement()?);
        }
    }
    let mut program = Program {
        functions,
        statements,
        attrs,
        structs: parser.structs,
        methods: parser.methods,
        bytecode: None,
    };
    program.bytecode = Some(Rc::new(super::vm::compile_program(&program)));
    Ok(program)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
    structs: HashMap<String, Vec<(String, Type)>>,
    methods: HashMap<String, HashMap<String, Method>>,
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_at(&self, offset: usize) -> &Token {
        let index = (self.pos + offset).min(self.tokens.len() - 1);
        &self.tokens[index]
    }

    fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        token
    }

    fn check(&self, tok: &Tok) -> bool {
        &self.peek().tok == tok
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        if self.check(tok) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, tok: &Tok, what: &str) -> Result<Token, VexError> {
        if self.check(tok) {
            Ok(self.advance())
        } else {
            Err(self.error(format!("expected {what}")))
        }
    }

    fn error(&self, message: impl Into<String>) -> VexError {
        let token = self.peek();
        VexError::compile(message, token.line, token.column)
    }

    fn ident(&mut self, what: &str) -> Result<String, VexError> {
        match self.peek().tok.clone() {
            Tok::Ident(name) => {
                self.advance();
                Ok(name)
            }
            _ => Err(self.error(format!("expected {what}"))),
        }
    }

    fn type_of(&self, token: &Tok) -> Option<Type> {
        let Tok::Ident(name) = token else {
            return None;
        };
        let ty = match name.as_str() {
            "int" => Type::Int,
            "float" => Type::Float,
            "vector2" => Type::Vec2,
            "vector" | "vector3" => Type::Vec3,
            "vector4" => Type::Vec4,
            "matrix2" => Type::Mat2,
            "matrix3" => Type::Mat3,
            "string" => Type::Str,
            "dict" => Type::Dict,
            "void" => Type::Void,
            "auto" => Type::Auto,
            other if self.structs.contains_key(other) => Type::Struct(other.to_string()),
            _ => return None,
        };
        Some(ty)
    }

    fn type_start(&self) -> bool {
        self.type_of(&self.peek().tok).is_some()
    }

    fn parse_type(&mut self) -> Result<Type, VexError> {
        let Some(mut ty) = self.type_of(&self.peek().tok) else {
            return Err(self.error("expected a type"));
        };
        self.advance();
        while self.check(&Tok::LBracket) && self.peek_at(1).tok == Tok::RBracket {
            self.advance();
            self.advance();
            ty = Type::Array(Box::new(ty));
        }
        Ok(ty)
    }

    fn function_ahead(&self) -> bool {
        self.type_of(&self.peek().tok).is_some()
            && matches!(&self.peek_at(1).tok, Tok::Ident(_))
            && self.peek_at(2).tok == Tok::LParen
    }

    fn struct_ahead(&self) -> bool {
        matches!(&self.peek().tok, Tok::Ident(name) if name == "struct")
    }

    /// `struct Name { float mass; vector pos; float speed() { ... } }` with
    /// optional array fields, several fields on one line and methods.
    fn struct_definition(
        &mut self,
    ) -> Result<(String, Vec<(String, Type)>, HashMap<String, Method>), VexError> {
        self.advance();
        let name = self.ident("a struct name")?;
        if self.structs.contains_key(&name) {
            return Err(self.error(format!("struct {name} is defined twice")));
        }
        self.expect(&Tok::LBrace, "{")?;
        // Make the struct name visible to method signatures while parsing.
        self.structs.insert(name.clone(), Vec::new());
        let mut fields = Vec::new();
        let mut methods: HashMap<String, Method> = HashMap::new();
        while !self.check(&Tok::RBrace) && !self.check(&Tok::Eof) {
            let base = self.parse_type()?;
            let first = self.ident("a field or method name")?;
            if self.check(&Tok::LParen) {
                self.advance();
                let mut params = Vec::new();
                if !self.check(&Tok::RParen) {
                    loop {
                        if !self.type_start() {
                            return Err(self.error("a parameter needs a type"));
                        }
                        let ty = self.parse_type()?;
                        let param = self.ident("a parameter name")?;
                        let default = if self.eat(&Tok::Assign) {
                            Some(self.expr()?)
                        } else {
                            None
                        };
                        params.push(ParamDef {
                            ty,
                            name: param,
                            default,
                        });
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                }
                self.expect(&Tok::RParen, ")")?;
                if !self.check(&Tok::LBrace) {
                    return Err(self.error("expected a method body"));
                }
                self.advance();
                let body = self.block_body()?;
                self.eat(&Tok::Semicolon);
                if methods.contains_key(&first) {
                    return Err(self.error(format!("struct {name} has two methods named {first}")));
                }
                methods.insert(
                    first.clone(),
                    Method {
                        name: first,
                        ret: base,
                        params,
                        body,
                    },
                );
                continue;
            }
            let mut field = first;
            loop {
                let mut ty = base.clone();
                while self.check(&Tok::LBracket) && self.peek_at(1).tok == Tok::RBracket {
                    self.advance();
                    self.advance();
                    ty = Type::Array(Box::new(ty));
                }
                if fields.iter().any(|(found, _)| found == &field) {
                    return Err(self.error(format!("struct {name} has two fields named {field}")));
                }
                fields.push((field, ty));
                if !self.eat(&Tok::Comma) {
                    break;
                }
                field = self.ident("a field name")?;
            }
            self.expect(&Tok::Semicolon, ";")?;
        }
        self.expect(&Tok::RBrace, "}")?;
        self.eat(&Tok::Semicolon);
        if fields.is_empty() {
            return Err(self.error(format!("struct {name} has no fields")));
        }
        self.structs.insert(name.clone(), fields.clone());
        Ok((name, fields, methods))
    }

    fn statement(&mut self) -> Result<Stmt, VexError> {
        if self.eat(&Tok::LBrace) {
            let body = self.block_body()?;
            return Ok(Stmt::If {
                cond: Expr::Int(1),
                then_body: body,
                else_body: Vec::new(),
            });
        }
        if let Tok::Ident(keyword) = self.peek().tok.clone() {
            match keyword.as_str() {
                "if" => return self.if_statement(),
                "for" => return self.for_statement(),
                "foreach" => return self.foreach_statement(),
                "while" => return self.while_statement(),
                "do" => return self.do_statement(),
                "break" => {
                    self.advance();
                    self.eat(&Tok::Semicolon);
                    return Ok(Stmt::Break);
                }
                "continue" => {
                    self.advance();
                    self.eat(&Tok::Semicolon);
                    return Ok(Stmt::Continue);
                }
                "return" => {
                    self.advance();
                    let value = if self.check(&Tok::Semicolon) || self.check(&Tok::RBrace) {
                        None
                    } else {
                        Some(self.expr()?)
                    };
                    self.eat(&Tok::Semicolon);
                    return Ok(Stmt::Return(value));
                }
                _ => {}
            }
        }
        if self.function_ahead() {
            return Err(self.error("define functions at the top level, not inside a block"));
        }
        if self.type_start() && matches!(self.peek_at(1).tok, Tok::Ident(_)) {
            return self.var_decl(true);
        }
        let target = self.expr()?;
        if let Some(op) = self.assign_op() {
            let value = self.expr()?;
            self.eat(&Tok::Semicolon);
            return Ok(Stmt::Assign { target, op, value });
        }
        if self.check(&Tok::Inc) || self.check(&Tok::Dec) {
            let inc = self.check(&Tok::Inc);
            self.advance();
            self.eat(&Tok::Semicolon);
            return Ok(Stmt::Expr(Expr::IncDec(Box::new(target), inc, false)));
        }
        self.eat(&Tok::Semicolon);
        Ok(Stmt::Expr(target))
    }

    fn assign_op(&mut self) -> Option<Option<BinOp>> {
        let op = match self.peek().tok {
            Tok::Assign => None,
            Tok::PlusEq => Some(BinOp::Add),
            Tok::MinusEq => Some(BinOp::Sub),
            Tok::StarEq => Some(BinOp::Mul),
            Tok::SlashEq => Some(BinOp::Div),
            Tok::PercentEq => Some(BinOp::Mod),
            Tok::AmpEq => Some(BinOp::BitAnd),
            Tok::PipeEq => Some(BinOp::BitOr),
            Tok::CaretEq => Some(BinOp::BitXor),
            Tok::ShlEq => Some(BinOp::Shl),
            Tok::ShrEq => Some(BinOp::Shr),
            _ => return None,
        };
        self.advance();
        Some(op)
    }

    fn var_decl(&mut self, semicolon: bool) -> Result<Stmt, VexError> {
        let mut ty = self.parse_type()?;
        let name = self.ident("a variable name")?;
        if self.check(&Tok::LBracket) && self.peek_at(1).tok == Tok::RBracket {
            self.advance();
            self.advance();
            ty = Type::Array(Box::new(ty));
        }
        let init = if self.eat(&Tok::Assign) {
            Some(self.expr()?)
        } else {
            None
        };
        if semicolon {
            self.eat(&Tok::Semicolon);
        }
        Ok(Stmt::VarDecl { ty, name, init })
    }

    fn block_body(&mut self) -> Result<Vec<Stmt>, VexError> {
        let mut body = Vec::new();
        self.depth += 1;
        if self.depth > 64 {
            return Err(self.error("blocks are nested too deeply"));
        }
        while !self.check(&Tok::RBrace) && !self.check(&Tok::Eof) {
            body.push(self.statement()?);
        }
        self.depth -= 1;
        self.expect(&Tok::RBrace, "}")?;
        Ok(body)
    }

    fn body(&mut self) -> Result<Vec<Stmt>, VexError> {
        if self.eat(&Tok::LBrace) {
            self.block_body()
        } else {
            Ok(vec![self.statement()?])
        }
    }

    fn if_statement(&mut self) -> Result<Stmt, VexError> {
        self.advance();
        self.expect(&Tok::LParen, "(")?;
        let cond = self.expr()?;
        self.expect(&Tok::RParen, ")")?;
        let then_body = self.body()?;
        let else_body = if self.check_ident("else") {
            self.advance();
            if self.check_ident("if") {
                vec![self.if_statement()?]
            } else {
                self.body()?
            }
        } else {
            Vec::new()
        };
        Ok(Stmt::If {
            cond,
            then_body,
            else_body,
        })
    }

    fn check_ident(&self, name: &str) -> bool {
        matches!(&self.peek().tok, Tok::Ident(value) if value == name)
    }

    fn for_statement(&mut self) -> Result<Stmt, VexError> {
        self.advance();
        self.expect(&Tok::LParen, "(")?;
        let init = if self.check(&Tok::Semicolon) {
            None
        } else if self.type_start() {
            Some(Box::new(self.var_decl(false)?))
        } else {
            let target = self.expr()?;
            if let Some(op) = self.assign_op() {
                let value = self.expr()?;
                Some(Box::new(Stmt::Assign { target, op, value }))
            } else if self.check(&Tok::Inc) || self.check(&Tok::Dec) {
                let inc = self.check(&Tok::Inc);
                self.advance();
                Some(Box::new(Stmt::Expr(Expr::IncDec(
                    Box::new(target),
                    inc,
                    false,
                ))))
            } else {
                Some(Box::new(Stmt::Expr(target)))
            }
        };
        self.expect(&Tok::Semicolon, ";")?;
        let cond = if self.check(&Tok::Semicolon) {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect(&Tok::Semicolon, ";")?;
        let step = if self.check(&Tok::RParen) {
            None
        } else {
            Some(self.expr()?)
        };
        self.expect(&Tok::RParen, ")")?;
        let body = self.body()?;
        Ok(Stmt::For {
            init,
            cond,
            step,
            body,
        })
    }

    fn foreach_statement(&mut self) -> Result<Stmt, VexError> {
        self.advance();
        self.expect(&Tok::LParen, "(")?;
        let (ty, name) = if self.type_start() && matches!(self.peek_at(1).tok, Tok::Ident(_)) {
            (Some(self.parse_type()?), self.ident("a variable name")?)
        } else {
            (None, self.ident("a variable name")?)
        };
        self.expect(&Tok::Semicolon, ";")?;
        let iter = self.expr()?;
        self.expect(&Tok::RParen, ")")?;
        let body = self.body()?;
        Ok(Stmt::Foreach {
            ty,
            name,
            iter,
            body,
        })
    }

    fn while_statement(&mut self) -> Result<Stmt, VexError> {
        self.advance();
        self.expect(&Tok::LParen, "(")?;
        let cond = self.expr()?;
        self.expect(&Tok::RParen, ")")?;
        let body = self.body()?;
        Ok(Stmt::While { cond, body })
    }

    fn do_statement(&mut self) -> Result<Stmt, VexError> {
        self.advance();
        let body = self.body()?;
        if !self.check_ident("while") {
            return Err(self.error("expected while after a do block"));
        }
        self.advance();
        self.expect(&Tok::LParen, "(")?;
        let cond = self.expr()?;
        self.expect(&Tok::RParen, ")")?;
        self.eat(&Tok::Semicolon);
        Ok(Stmt::DoWhile { body, cond })
    }

    fn function(&mut self) -> Result<Function, VexError> {
        let return_ty = self.parse_type()?;
        let name = self.ident("a function name")?;
        self.expect(&Tok::LParen, "(")?;
        let mut params = Vec::new();
        if !self.check(&Tok::RParen) {
            loop {
                if !self.type_start() {
                    return Err(self.error("a parameter needs a type"));
                }
                let ty = self.parse_type()?;
                let name = self.ident("a parameter name")?;
                let default = if self.eat(&Tok::Assign) {
                    Some(self.expr()?)
                } else {
                    None
                };
                params.push(ParamDef { ty, name, default });
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
        }
        self.expect(&Tok::RParen, ")")?;
        if !self.check(&Tok::LBrace) {
            return Err(self.error("expected a function body"));
        }
        self.advance();
        let body = self.block_body()?;
        let _ = return_ty;
        Ok(Function { name, params, body })
    }

    fn expr(&mut self) -> Result<Expr, VexError> {
        self.ternary()
    }

    fn ternary(&mut self) -> Result<Expr, VexError> {
        let condition = self.binary(0)?;
        if self.eat(&Tok::Question) {
            let then_value = self.expr()?;
            self.expect(&Tok::Colon, ":")?;
            let else_value = self.ternary()?;
            return Ok(Expr::Ternary(
                Box::new(condition),
                Box::new(then_value),
                Box::new(else_value),
            ));
        }
        Ok(condition)
    }

    fn binary(&mut self, minimum: u8) -> Result<Expr, VexError> {
        let mut left = self.unary()?;
        loop {
            let Some((op, precedence, right_associative)) = binary_op(&self.peek().tok) else {
                break;
            };
            if precedence < minimum {
                break;
            }
            self.advance();
            let next = if right_associative {
                precedence
            } else {
                precedence + 1
            };
            let right = self.binary(next)?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, VexError> {
        let op = match self.peek().tok {
            Tok::Minus => Some(UnOp::Neg),
            Tok::Not => Some(UnOp::Not),
            Tok::Tilde => Some(UnOp::BitNot),
            Tok::Inc | Tok::Dec => {
                let inc = self.check(&Tok::Inc);
                self.advance();
                let target = self.unary()?;
                return Ok(Expr::IncDec(Box::new(target), inc, true));
            }
            _ => None,
        };
        if let Some(op) = op {
            self.advance();
            return Ok(Expr::Unary(op, Box::new(self.unary()?)));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Expr, VexError> {
        let mut value = self.primary()?;
        loop {
            if self.eat(&Tok::Dot) {
                let name = self.ident("an attribute or component")?;
                if self.eat(&Tok::LParen) {
                    let mut arguments = Vec::new();
                    if !self.check(&Tok::RParen) {
                        loop {
                            arguments.push(self.expr()?);
                            if !self.eat(&Tok::Comma) {
                                break;
                            }
                        }
                    }
                    self.expect(&Tok::RParen, ")")?;
                    value = Expr::MethodCall(Box::new(value), name, arguments);
                } else {
                    value = Expr::Member(Box::new(value), name);
                }
            } else if self.eat(&Tok::LBracket) {
                // `@name[]` marks an array attribute. The whole array is the
                // value here, so empty brackets do not change the expression.
                if self.eat(&Tok::RBracket) {
                    if !matches!(value, Expr::Attr(_)) {
                        return Err(VexError::compile(
                            "empty [] only follows an attribute name",
                            self.peek().line,
                            self.peek().column,
                        ));
                    }
                    continue;
                }
                let index = self.expr()?;
                self.expect(&Tok::RBracket, "]")?;
                value = Expr::Index(Box::new(value), Box::new(index));
            } else if self.check(&Tok::Inc) || self.check(&Tok::Dec) {
                let inc = self.check(&Tok::Inc);
                self.advance();
                value = Expr::IncDec(Box::new(value), inc, false);
            } else {
                break;
            }
        }
        Ok(value)
    }

    fn primary(&mut self) -> Result<Expr, VexError> {
        let token = self.peek().clone();
        match token.tok {
            Tok::Int(value) => {
                self.advance();
                Ok(Expr::Int(value))
            }
            Tok::Float(value) => {
                self.advance();
                Ok(Expr::Float(value))
            }
            Tok::Str(value) => {
                self.advance();
                Ok(Expr::Str(value))
            }
            Tok::Attr(index) => {
                self.advance();
                Ok(Expr::Attr(index))
            }
            Tok::Ident(name) => {
                self.advance();
                if self.eat(&Tok::LParen) {
                    let mut arguments = Vec::new();
                    if !self.check(&Tok::RParen) {
                        loop {
                            arguments.push(self.expr()?);
                            if !self.eat(&Tok::Comma) {
                                break;
                            }
                        }
                    }
                    self.expect(&Tok::RParen, ")")?;
                    Ok(Expr::Call(name, arguments))
                } else {
                    Ok(Expr::Var(name))
                }
            }
            Tok::LParen => {
                self.advance();
                let value = self.expr()?;
                self.expect(&Tok::RParen, ")")?;
                Ok(value)
            }
            Tok::LBrace => {
                self.advance();
                if self.eat(&Tok::RBrace) {
                    return Ok(Expr::Array(Vec::new()));
                }
                let first = self.expr()?;
                if self.eat(&Tok::Colon) {
                    let first_value = self.expr()?;
                    let mut entries = vec![(first, first_value)];
                    while self.eat(&Tok::Comma) {
                        if self.check(&Tok::RBrace) {
                            break;
                        }
                        let key = self.expr()?;
                        self.expect(&Tok::Colon, ":")?;
                        let value = self.expr()?;
                        entries.push((key, value));
                    }
                    self.expect(&Tok::RBrace, "}")?;
                    Ok(Expr::Dict(entries))
                } else {
                    let mut items = vec![first];
                    while self.eat(&Tok::Comma) {
                        if self.check(&Tok::RBrace) {
                            break;
                        }
                        items.push(self.expr()?);
                    }
                    self.expect(&Tok::RBrace, "}")?;
                    Ok(Expr::Array(items))
                }
            }
            other => Err(VexError::compile(
                format!("unexpected token {other:?}"),
                token.line,
                token.column,
            )),
        }
    }
}

fn binary_op(tok: &Tok) -> Option<(BinOp, u8, bool)> {
    let value = match tok {
        Tok::OrOr => (BinOp::Or, 1, false),
        Tok::AndAnd => (BinOp::And, 2, false),
        Tok::Pipe => (BinOp::BitOr, 3, false),
        Tok::Caret => (BinOp::BitXor, 4, false),
        Tok::Amp => (BinOp::BitAnd, 5, false),
        Tok::EqEq => (BinOp::Eq, 6, false),
        Tok::NotEq => (BinOp::Ne, 6, false),
        Tok::Lt => (BinOp::Lt, 7, false),
        Tok::Le => (BinOp::Le, 7, false),
        Tok::Gt => (BinOp::Gt, 7, false),
        Tok::Ge => (BinOp::Ge, 7, false),
        Tok::Shl => (BinOp::Shl, 8, false),
        Tok::Shr => (BinOp::Shr, 8, false),
        Tok::Plus => (BinOp::Add, 9, false),
        Tok::Minus => (BinOp::Sub, 9, false),
        Tok::Star => (BinOp::Mul, 10, false),
        Tok::Slash => (BinOp::Div, 10, false),
        Tok::Percent => (BinOp::Mod, 10, false),
        _ => return None,
    };
    Some(value)
}
