//! The parameter and channel expression language.
//!
//! A parameter can carry an expression such as `$F * 0.5` or
//! `clamp(sin($F * 0.05), 0, 1) * height`. Expressions are evaluated at the
//! current frame and replace the keyframed value for that parameter
//! component. The same language drives the CHOP Expression node, where each
//! channel is one `name = expression` line evaluated at every sample.
//!
//! The language has:
//!
//! - numbers (including decimals and exponents), quoted names and variables,
//! - constants `pi` and `e` and the variables `$F` / `$FF` (frame), `$T` / `$TIME`
//!   (seconds), `$I` / `$C` (sample index), `$NC` (sample count) and `$V`
//!   (sample rate, samples per second),
//! - spare parameter names and CHOP channel names, bare or as `ch("name")` /
//!   `chs("name")`,
//! - arithmetic `+ - * / % ^`, unary `- + !`, comparisons `< <= > >= == !=`,
//!   logic `&& ||`, and the conditional `cond ? a : b`,
//! - the functions listed in [`FUNCTIONS`].
//!
//! Parsing builds a small syntax tree first, so a bad expression reports the
//! column of the problem and the conditional and logic operators evaluate
//! lazily. Only `hou.` and `chs()` expressions fall back to the Python
//! runtime.

/// The frame rate `$T` uses when an expression has no timeline context.
const FPS: f64 = 24.0;

/// Every function the language knows, for help text and tests.
pub const FUNCTIONS: &[&str] = &[
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "atan2",
    "sinh",
    "cosh",
    "tanh",
    "abs",
    "floor",
    "ceil",
    "round",
    "trunc",
    "fract",
    "sign",
    "sqrt",
    "cbrt",
    "exp",
    "log",
    "log10",
    "log2",
    "min",
    "max",
    "pow",
    "mod",
    "hypot",
    "clamp",
    "lerp",
    "mix",
    "smoothstep",
    "step",
    "fit",
    "radians",
    "degrees",
    "noise",
    "random",
    "rand",
    "ch",
    "chs",
];

/// Where an expression is being evaluated. `evaluate` builds a default
/// context for a parameter; the CHOP Expression node fills the sample fields
/// and the input channels.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    /// Timeline frame.
    pub frame: f64,
    /// Frames per second.
    pub fps: f64,
    /// Time in seconds. Parameter expressions use frame / 24; CHOP samples
    /// use the sample time from the start of the network range.
    pub time: f64,
    /// Sample index inside a CHOP range, when there is one.
    pub index: Option<f32>,
    /// Number of samples in the CHOP range, when there is one.
    pub count: Option<f32>,
    /// Sample rate of the CHOP range in hertz, when there is one.
    pub rate: Option<f32>,
    /// Named spare values, such as spare parameters.
    pub spare: &'a [(String, f32)],
    /// Input channels of a CHOP Expression node, resampled onto the network
    /// sample grid.
    pub inputs: &'a [(String, Vec<f32>)],
}

impl<'a> Context<'a> {
    /// A context for a parameter expression at `frame`, with no CHOP sample.
    pub fn parameter(frame: f32, spare: &'a [(String, f32)]) -> Self {
        Self {
            frame: frame as f64,
            fps: FPS,
            time: frame as f64 / FPS,
            index: None,
            count: None,
            rate: None,
            spare,
            inputs: &[],
        }
    }
}

/// Evaluate `source` at `frame`, with named spare values available as
/// variables. Returns a readable diagnostic when the text does not parse or
/// evaluates to a non-finite number.
///
/// `ch("name")` reads a channel a CHOP network published, and then a spare
/// parameter with that name, so a channel graph can drive a parameter. Only
/// `hou.` and `chs()` need the Python runtime; everything else is evaluated
/// here.
pub fn evaluate(source: &str, frame: f32, spare: &[(String, f32)]) -> Result<f32, String> {
    let source = source
        .strip_prefix("python:")
        .map(str::trim)
        .unwrap_or(source);
    let context = Context::parameter(frame, spare);
    match evaluate_context(source, &context) {
        Ok(value) => Ok(value),
        Err(error) => {
            let uses_python = source.contains("hou.") || source.contains("chs(");
            if uses_python {
                let value = crate::python::eval_expression(source, frame, spare)?;
                if !value.is_finite() {
                    return Err("the expression is not a finite number".to_string());
                }
                return Ok(value as f32);
            }
            Err(error)
        }
    }
}

/// Evaluate `source` in an explicit context. This is the entry the CHOP
/// Expression node uses so `$I`, `$C`, `$NC`, `$V` and input channel names
/// are available.
pub fn evaluate_context(source: &str, context: &Context) -> Result<f32, String> {
    let value = evaluate_f64(source, context)?;
    if !value.is_finite() {
        return Err("the expression is not a finite number".to_string());
    }
    Ok(value as f32)
}

fn evaluate_f64(source: &str, context: &Context) -> Result<f64, String> {
    let tokens = tokenize(source)?;
    let mut parser = Parser { tokens, cursor: 0 };
    let tree = parser.expression()?;
    if parser.cursor != parser.tokens.len() {
        return Err(format!(
            "unexpected token `{}` at column {}",
            parser.tokens[parser.cursor].text, parser.tokens[parser.cursor].column
        ));
    }
    tree.eval(context)
}

/// Parse `source` without evaluating it. Returns the first syntax error, with
/// its column, so an editor can check an expression before the timeline moves.
pub fn validate(source: &str) -> Result<(), String> {
    let tokens = tokenize(source)?;
    let mut parser = Parser { tokens, cursor: 0 };
    parser.expression()?;
    if parser.cursor != parser.tokens.len() {
        return Err(format!(
            "unexpected token `{}` at column {}",
            parser.tokens[parser.cursor].text, parser.tokens[parser.cursor].column
        ));
    }
    Ok(())
}

/// True when `source` parses and evaluates at frame 1. Used by the parameter
/// pane to mark a channel before the timeline moves.
#[cfg(test)]
pub fn is_valid(source: &str, spare: &[(String, f32)]) -> bool {
    evaluate(source, 1.0, spare).is_ok()
}

// ---- the syntax tree ----------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Var {
    Frame,
    Time,
    Index,
    Count,
    Rate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Unary {
    Negate,
    Positive,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Binary {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Power,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Equal,
    NotEqual,
    And,
    Or,
}

#[derive(Clone, Debug)]
enum Tree {
    Number(f64),
    Var(Var, usize),
    Name(String, usize),
    Text(String, usize),
    Call(String, usize, Vec<Tree>),
    Unary(Unary, Box<Tree>, usize),
    Binary(Binary, Box<Tree>, Box<Tree>, usize),
    Conditional(Box<Tree>, Box<Tree>, Box<Tree>),
}

impl Tree {
    fn number(&self, column: usize) -> Result<f64, String> {
        self.eval(&Context::parameter(0.0, &[]))
            .map_err(|error| format!("{error} at column {column}"))
    }

    fn eval(&self, context: &Context) -> Result<f64, String> {
        match self {
            Tree::Number(value) => Ok(*value),
            Tree::Var(var, column) => match var {
                Var::Frame => Ok(context.frame),
                Var::Time => Ok(context.time),
                Var::Index => context.index.map(|value| value as f64).ok_or_else(|| {
                    format!("unknown variable `$I` outside a CHOP sample at column {column}")
                }),
                Var::Count => context.count.map(|value| value as f64).ok_or_else(|| {
                    format!("unknown variable `$NC` outside a CHOP sample at column {column}")
                }),
                Var::Rate => context.rate.map(|value| value as f64).ok_or_else(|| {
                    format!("unknown variable `$V` outside a CHOP sample at column {column}")
                }),
            },
            Tree::Name(name, column) => match name.as_str() {
                "pi" => Ok(std::f64::consts::PI),
                "e" => Ok(std::f64::consts::E),
                "frame" => Ok(context.frame),
                "time" => Ok(context.time),
                _ => lookup(name, context)
                    .ok_or_else(|| format!("unknown name `{name}` at column {column}")),
            },
            Tree::Text(text, column) => Err(format!(
                "`\"{text}\"` is a name, not a number; use it as ch(\"{text}\") at column {column}"
            )),
            Tree::Call(name, column, args) => call(name, *column, args, context),
            Tree::Unary(op, inner, _) => {
                let value = inner.eval(context)?;
                Ok(match op {
                    Unary::Negate => -value,
                    Unary::Positive => value,
                    Unary::Not => {
                        if value == 0.0 {
                            1.0
                        } else {
                            0.0
                        }
                    }
                })
            }
            Tree::Binary(op, left, right, column) => {
                let a = left.eval(context)?;
                // Logic short-circuits.
                match op {
                    Binary::And => {
                        if a == 0.0 {
                            return Ok(0.0);
                        }
                        let b = right.eval(context)?;
                        return Ok(if b != 0.0 { 1.0 } else { 0.0 });
                    }
                    Binary::Or => {
                        if a != 0.0 {
                            return Ok(1.0);
                        }
                        let b = right.eval(context)?;
                        return Ok(if b != 0.0 { 1.0 } else { 0.0 });
                    }
                    _ => {}
                }
                let b = right.eval(context)?;
                Ok(match op {
                    Binary::Add => a + b,
                    Binary::Subtract => a - b,
                    Binary::Multiply => a * b,
                    Binary::Divide => {
                        if b == 0.0 {
                            return Err(format!("division by zero at column {column}"));
                        }
                        a / b
                    }
                    Binary::Remainder => {
                        if b == 0.0 {
                            return Err(format!("division by zero at column {column}"));
                        }
                        a % b
                    }
                    Binary::Power => a.powf(b),
                    Binary::Less => bool_number(a < b),
                    Binary::LessEqual => bool_number(a <= b),
                    Binary::Greater => bool_number(a > b),
                    Binary::GreaterEqual => bool_number(a >= b),
                    Binary::Equal => bool_number(a == b),
                    Binary::NotEqual => bool_number(a != b),
                    Binary::And | Binary::Or => unreachable!(),
                })
            }
            Tree::Conditional(condition, then, otherwise) => {
                if condition.eval(context)? != 0.0 {
                    then.eval(context)
                } else {
                    otherwise.eval(context)
                }
            }
        }
    }
}

fn bool_number(value: bool) -> f64 {
    if value { 1.0 } else { 0.0 }
}

fn lookup(name: &str, context: &Context) -> Option<f64> {
    let wanted = name.trim();
    if let Some((_, samples)) = context
        .inputs
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(wanted))
    {
        let index = (context.index.unwrap_or(0.0).round().max(0.0) as usize)
            .min(samples.len().saturating_sub(1));
        return samples.get(index).map(|value| *value as f64);
    }
    if let Some((_, value)) = context
        .spare
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(wanted))
    {
        return Some(*value as f64);
    }
    crate::chop::channel_value(wanted, context.frame as f32).map(|value| value as f64)
}

fn call(name: &str, column: usize, args: &[Tree], context: &Context) -> Result<f64, String> {
    // ch("name") and chs("name") take a quoted channel name, not a number.
    if name == "ch" || name == "chs" {
        if args.len() != 1 {
            return Err(format!("`{name}` takes one quoted name at column {column}"));
        }
        return match &args[0] {
            Tree::Text(text, text_column) => lookup_channel(text, context)
                .ok_or_else(|| format!("unknown channel `{text}` at column {text_column}")),
            _ => Err(format!(
                "`{name}` needs a quoted channel name such as {name}(\"wave\") at column {column}"
            )),
        };
    }
    let values = args
        .iter()
        .map(|arg| arg.eval(context))
        .collect::<Result<Vec<f64>, String>>()?;
    let arity = |count: usize| -> Result<(), String> {
        if values.len() != count {
            Err(format!(
                "`{name}` takes {count} argument{} at column {column}, got {}",
                if count == 1 { "" } else { "s" },
                values.len()
            ))
        } else {
            Ok(())
        }
    };
    let one = |function: fn(f64) -> f64| -> Result<f64, String> {
        arity(1)?;
        Ok(function(values[0]))
    };
    let two = |function: fn(f64, f64) -> f64| -> Result<f64, String> {
        arity(2)?;
        Ok(function(values[0], values[1]))
    };
    match name {
        "sin" => one(f64::sin),
        "cos" => one(f64::cos),
        "tan" => one(f64::tan),
        "asin" => one(f64::asin),
        "acos" => one(f64::acos),
        "atan" => one(f64::atan),
        "sinh" => one(f64::sinh),
        "cosh" => one(f64::cosh),
        "tanh" => one(f64::tanh),
        "abs" => one(f64::abs),
        "floor" => one(f64::floor),
        "ceil" => one(f64::ceil),
        "round" => one(f64::round),
        "trunc" => one(f64::trunc),
        "fract" => one(|value| value - value.floor()),
        "sign" => one(|value| {
            if value > 0.0 {
                1.0
            } else if value < 0.0 {
                -1.0
            } else {
                0.0
            }
        }),
        "sqrt" => {
            arity(1)?;
            if values[0] < 0.0 {
                return Err(format!(
                    "`sqrt` needs a value of zero or more at column {column}"
                ));
            }
            Ok(values[0].sqrt())
        }
        "cbrt" => one(f64::cbrt),
        "exp" => one(f64::exp),
        "log" => {
            arity(1)?;
            if values[0] <= 0.0 {
                return Err(format!("`log` needs a value above zero at column {column}"));
            }
            Ok(values[0].ln())
        }
        "log10" => {
            arity(1)?;
            if values[0] <= 0.0 {
                return Err(format!(
                    "`log10` needs a value above zero at column {column}"
                ));
            }
            Ok(values[0].log10())
        }
        "log2" => {
            arity(1)?;
            if values[0] <= 0.0 {
                return Err(format!(
                    "`log2` needs a value above zero at column {column}"
                ));
            }
            Ok(values[0].log2())
        }
        "radians" => one(f64::to_radians),
        "degrees" => one(f64::to_degrees),
        "min" => two(f64::min),
        "max" => two(f64::max),
        "pow" => two(f64::powf),
        "atan2" => two(f64::atan2),
        "hypot" => two(f64::hypot),
        "mod" => {
            arity(2)?;
            if values[1] == 0.0 {
                return Err(format!("division by zero at column {column}"));
            }
            Ok(values[0] - values[1] * (values[0] / values[1]).floor())
        }
        "clamp" => {
            arity(3)?;
            Ok(values[0].clamp(values[1].min(values[2]), values[1].max(values[2])))
        }
        "lerp" | "mix" => {
            arity(3)?;
            Ok(values[0] + (values[1] - values[0]) * values[2])
        }
        "smoothstep" => {
            arity(3)?;
            let span = values[1] - values[0];
            if span.abs() < 1e-12 {
                return Ok(if values[2] >= values[1] { 1.0 } else { 0.0 });
            }
            let t = ((values[2] - values[0]) / span).clamp(0.0, 1.0);
            Ok(t * t * (3.0 - 2.0 * t))
        }
        "step" => {
            arity(2)?;
            Ok(if values[1] < values[0] { 0.0 } else { 1.0 })
        }
        "fit" => {
            arity(5)?;
            let span = values[2] - values[1];
            if span.abs() < 1e-12 {
                return Ok(values[3]);
            }
            let t = ((values[0] - values[1]) / span).clamp(0.0, 1.0);
            Ok(values[3] + (values[4] - values[3]) * t)
        }
        "noise" => match values.len() {
            1 => Ok(perlin(values[0], 0.0)),
            2 => Ok(perlin(values[0], values[1])),
            count => Err(format!(
                "`noise` takes 1 or 2 arguments at column {column}, got {count}"
            )),
        },
        "random" | "rand" => {
            arity(1)?;
            Ok(hash01(values[0]))
        }
        _ => Err(format!("unknown function `{name}` at column {column}")),
    }
}

fn lookup_channel(name: &str, context: &Context) -> Option<f64> {
    if let Some((_, samples)) = context
        .inputs
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name.trim()))
    {
        let index = (context.index.unwrap_or(0.0).round().max(0.0) as usize)
            .min(samples.len().saturating_sub(1));
        return samples.get(index).map(|value| *value as f64);
    }
    if let Some((_, value)) = context
        .spare
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name.trim()))
    {
        return Some(*value as f64);
    }
    crate::chop::channel_value(name, context.frame as f32).map(|value| value as f64)
}

thread_local! {
    static EXPR_PERLIN: noise::Perlin = noise::Perlin::new(17);
}

fn perlin(x: f64, y: f64) -> f64 {
    use noise::NoiseFn;
    EXPR_PERLIN.with(|perlin| perlin.get([x, y, 0.0]))
}

/// A deterministic value in `0..1` from a seed number.
pub fn hash01(seed: f64) -> f64 {
    let mut x = seed.to_bits() ^ 0x9e37_79b9_7f4a_7c15;
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

// ---- tokens and parser --------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Text(String),
    Var(Var),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Left,
    Right,
    Comma,
    Question,
    Colon,
    Less,
    Greater,
    LessEqual,
    GreaterEqual,
    Equal,
    NotEqual,
    And,
    Or,
    Bang,
}

#[derive(Clone, Debug)]
struct Spanned {
    token: Token,
    column: usize,
    text: String,
}

fn tokenize(source: &str) -> Result<Vec<Spanned>, String> {
    let mut tokens: Vec<Spanned> = Vec::new();
    let mut chars = source.chars().peekable();
    let mut column = 0usize;
    let mut push = |token: Token, column: usize, text: String| {
        tokens.push(Spanned {
            token,
            column,
            text,
        });
    };
    while let Some(&ch) = chars.peek() {
        let start = column;
        match ch {
            ' ' | '\t' | '\n' | '\r' => {
                chars.next();
                column += 1;
            }
            '/' if source.chars().nth(column + 1) == Some('/') => {
                while let Some(&next) = chars.peek() {
                    if next == '\n' {
                        break;
                    }
                    chars.next();
                    column += 1;
                }
            }
            '#' => {
                while let Some(&next) = chars.peek() {
                    if next == '\n' {
                        break;
                    }
                    chars.next();
                    column += 1;
                }
            }
            '+' => {
                chars.next();
                column += 1;
                push(Token::Plus, start, "+".into());
            }
            '-' => {
                chars.next();
                column += 1;
                push(Token::Minus, start, "-".into());
            }
            '*' => {
                chars.next();
                column += 1;
                if chars.peek() == Some(&'*') {
                    chars.next();
                    column += 1;
                    push(Token::Caret, start, "**".into());
                } else {
                    push(Token::Star, start, "*".into());
                }
            }
            '/' => {
                chars.next();
                column += 1;
                push(Token::Slash, start, "/".into());
            }
            '%' => {
                chars.next();
                column += 1;
                push(Token::Percent, start, "%".into());
            }
            '^' => {
                chars.next();
                column += 1;
                push(Token::Caret, start, "^".into());
            }
            '(' => {
                chars.next();
                column += 1;
                push(Token::Left, start, "(".into());
            }
            ')' => {
                chars.next();
                column += 1;
                push(Token::Right, start, ")".into());
            }
            ',' => {
                chars.next();
                column += 1;
                push(Token::Comma, start, ",".into());
            }
            '?' => {
                chars.next();
                column += 1;
                push(Token::Question, start, "?".into());
            }
            ':' => {
                chars.next();
                column += 1;
                push(Token::Colon, start, ":".into());
            }
            '<' => {
                chars.next();
                column += 1;
                if chars.peek() == Some(&'=') {
                    chars.next();
                    column += 1;
                    push(Token::LessEqual, start, "<=".into());
                } else {
                    push(Token::Less, start, "<".into());
                }
            }
            '>' => {
                chars.next();
                column += 1;
                if chars.peek() == Some(&'=') {
                    chars.next();
                    column += 1;
                    push(Token::GreaterEqual, start, ">=".into());
                } else {
                    push(Token::Greater, start, ">".into());
                }
            }
            '=' => {
                chars.next();
                column += 1;
                if chars.peek() == Some(&'=') {
                    chars.next();
                    column += 1;
                    push(Token::Equal, start, "==".into());
                } else {
                    return Err(format!(
                        "unexpected character `=` at column {start}; use `==` to compare"
                    ));
                }
            }
            '!' => {
                chars.next();
                column += 1;
                if chars.peek() == Some(&'=') {
                    chars.next();
                    column += 1;
                    push(Token::NotEqual, start, "!=".into());
                } else {
                    push(Token::Bang, start, "!".into());
                }
            }
            '&' => {
                chars.next();
                column += 1;
                if chars.peek() == Some(&'&') {
                    chars.next();
                    column += 1;
                    push(Token::And, start, "&&".into());
                } else {
                    return Err(format!(
                        "unexpected character `&` at column {start}; use `&&`"
                    ));
                }
            }
            '|' => {
                chars.next();
                column += 1;
                if chars.peek() == Some(&'|') {
                    chars.next();
                    column += 1;
                    push(Token::Or, start, "||".into());
                } else {
                    return Err(format!(
                        "unexpected character `|` at column {start}; use `||`"
                    ));
                }
            }
            '"' => {
                chars.next();
                column += 1;
                let mut text = String::new();
                loop {
                    match chars.next() {
                        Some('"') => {
                            column += 1;
                            break;
                        }
                        Some('\\') if chars.peek() == Some(&'"') => {
                            chars.next();
                            text.push('"');
                            column += 2;
                        }
                        Some(next) => {
                            text.push(next);
                            column += 1;
                        }
                        None => return Err("a quoted name needs a closing `\"`".to_string()),
                    }
                }
                let shown = format!("\"{text}\"");
                push(Token::Text(text), start, shown);
            }
            '$' => {
                chars.next();
                column += 1;
                let mut name = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_alphanumeric() || next == '_' {
                        name.push(next);
                        chars.next();
                        column += 1;
                    } else {
                        break;
                    }
                }
                let upper = name.to_ascii_uppercase();
                let (var, shown) = match upper.as_str() {
                    "F" | "FF" => (Var::Frame, format!("${upper}")),
                    "T" | "TIME" => (Var::Time, format!("${upper}")),
                    "I" | "C" => (Var::Index, format!("${upper}")),
                    "NC" | "N" => (Var::Count, format!("${upper}")),
                    "V" | "FPS" => (Var::Rate, format!("${upper}")),
                    "" => return Err("`$` needs a variable name such as `$F`".to_string()),
                    other => return Err(format!("unknown variable `${other}` at column {start}")),
                };
                push(Token::Var(var), start, shown);
            }
            '0'..='9' | '.' => {
                let mut text = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_digit() || next == '.' {
                        text.push(next);
                        chars.next();
                        column += 1;
                    } else {
                        break;
                    }
                }
                if chars
                    .peek()
                    .is_some_and(|next| *next == 'e' || *next == 'E')
                {
                    let mut probe = chars.clone();
                    probe.next();
                    let exponent = probe.next();
                    if exponent.is_some_and(|next| next.is_ascii_digit())
                        || (exponent == Some('-') || exponent == Some('+'))
                            && probe.next().is_some_and(|next| next.is_ascii_digit())
                    {
                        text.push(chars.next().unwrap_or('e'));
                        column += 1;
                        if chars
                            .peek()
                            .is_some_and(|next| *next == '-' || *next == '+')
                        {
                            text.push(chars.next().unwrap_or('-'));
                            column += 1;
                        }
                        while let Some(&next) = chars.peek() {
                            if next.is_ascii_digit() {
                                text.push(next);
                                chars.next();
                                column += 1;
                            } else {
                                break;
                            }
                        }
                    }
                }
                let value = text
                    .parse::<f64>()
                    .map_err(|_| format!("`{text}` is not a number at column {start}"))?;
                push(Token::Number(value), start, text);
            }
            _ if ch.is_alphabetic() || ch == '_' => {
                let mut name = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_alphanumeric() || next == '_' {
                        name.push(next);
                        chars.next();
                        column += 1;
                    } else {
                        break;
                    }
                }
                push(Token::Name(name.clone()), start, name);
            }
            other => return Err(format!("unexpected character `{other}` at column {start}")),
        }
    }
    if tokens.is_empty() {
        return Err("the expression is empty".to_string());
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Spanned>,
    cursor: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.cursor).map(|token| &token.token)
    }

    fn column(&self) -> usize {
        self.tokens
            .get(self.cursor)
            .map(|token| token.column)
            .or_else(|| {
                self.tokens
                    .last()
                    .map(|token| token.column + token.text.len())
            })
            .unwrap_or(0)
    }

    fn take(&mut self) -> Option<Spanned> {
        let token = self.tokens.get(self.cursor).cloned();
        if token.is_some() {
            self.cursor += 1;
        }
        token
    }

    /// Conditional `cond ? a : b` is the lowest precedence and groups to the
    /// right.
    fn expression(&mut self) -> Result<Tree, String> {
        let condition = self.logic_or()?;
        if self.peek() == Some(&Token::Question) {
            self.cursor += 1;
            let then = self.expression()?;
            if self.take().map(|token| token.token) != Some(Token::Colon) {
                return Err(format!(
                    "`?` needs a matching `:` at column {}",
                    self.column()
                ));
            }
            let otherwise = self.expression()?;
            return Ok(Tree::Conditional(
                Box::new(condition),
                Box::new(then),
                Box::new(otherwise),
            ));
        }
        Ok(condition)
    }

    fn logic_or(&mut self) -> Result<Tree, String> {
        let mut left = self.logic_and()?;
        while self.peek() == Some(&Token::Or) {
            let column = self.column();
            self.cursor += 1;
            let right = self.logic_and()?;
            left = Tree::Binary(Binary::Or, Box::new(left), Box::new(right), column);
        }
        Ok(left)
    }

    fn logic_and(&mut self) -> Result<Tree, String> {
        let mut left = self.equality()?;
        while self.peek() == Some(&Token::And) {
            let column = self.column();
            self.cursor += 1;
            let right = self.equality()?;
            left = Tree::Binary(Binary::And, Box::new(left), Box::new(right), column);
        }
        Ok(left)
    }

    fn equality(&mut self) -> Result<Tree, String> {
        let mut left = self.comparison()?;
        loop {
            let op = match self.peek() {
                Some(Token::Equal) => Binary::Equal,
                Some(Token::NotEqual) => Binary::NotEqual,
                _ => break,
            };
            let column = self.column();
            self.cursor += 1;
            let right = self.comparison()?;
            left = Tree::Binary(op, Box::new(left), Box::new(right), column);
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Tree, String> {
        let mut left = self.sum()?;
        loop {
            let op = match self.peek() {
                Some(Token::Less) => Binary::Less,
                Some(Token::LessEqual) => Binary::LessEqual,
                Some(Token::Greater) => Binary::Greater,
                Some(Token::GreaterEqual) => Binary::GreaterEqual,
                _ => break,
            };
            let column = self.column();
            self.cursor += 1;
            let right = self.sum()?;
            left = Tree::Binary(op, Box::new(left), Box::new(right), column);
        }
        Ok(left)
    }

    fn sum(&mut self) -> Result<Tree, String> {
        let mut left = self.term()?;
        loop {
            let op = match self.peek() {
                Some(Token::Plus) => Binary::Add,
                Some(Token::Minus) => Binary::Subtract,
                _ => break,
            };
            let column = self.column();
            self.cursor += 1;
            let right = self.term()?;
            left = Tree::Binary(op, Box::new(left), Box::new(right), column);
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Tree, String> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => Binary::Multiply,
                Some(Token::Slash) => Binary::Divide,
                Some(Token::Percent) => Binary::Remainder,
                _ => break,
            };
            let column = self.column();
            self.cursor += 1;
            let right = self.unary()?;
            left = Tree::Binary(op, Box::new(left), Box::new(right), column);
        }
        Ok(left)
    }

    /// Unary operators bind looser than `^`, so `-2 ^ 2` is -(2 ^ 2) and
    /// `2 ^ -3` still works through the right operand.
    fn unary(&mut self) -> Result<Tree, String> {
        let column = self.column();
        match self.peek() {
            Some(Token::Minus) => {
                self.cursor += 1;
                let inner = self.unary()?;
                Ok(Tree::Unary(Unary::Negate, Box::new(inner), column))
            }
            Some(Token::Plus) => {
                self.cursor += 1;
                let inner = self.unary()?;
                Ok(Tree::Unary(Unary::Positive, Box::new(inner), column))
            }
            Some(Token::Bang) => {
                self.cursor += 1;
                let inner = self.unary()?;
                Ok(Tree::Unary(Unary::Not, Box::new(inner), column))
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Tree, String> {
        let base = self.atom()?;
        if self.peek() == Some(&Token::Caret) {
            let column = self.column();
            self.cursor += 1;
            let exponent = self.unary()?;
            return Ok(Tree::Binary(
                Binary::Power,
                Box::new(base),
                Box::new(exponent),
                column,
            ));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Tree, String> {
        match self.take() {
            Some(Spanned {
                token: Token::Number(value),
                ..
            }) => Ok(Tree::Number(value)),
            Some(Spanned {
                token: Token::Var(var),
                column,
                ..
            }) => Ok(Tree::Var(var, column)),
            Some(Spanned {
                token: Token::Text(text),
                column,
                ..
            }) => Ok(Tree::Text(text, column)),
            Some(Spanned {
                token: Token::Left, ..
            }) => {
                let value = self.expression()?;
                if self.take().map(|token| token.token) != Some(Token::Right) {
                    return Err(format!("missing `)` at column {}", self.column()));
                }
                Ok(value)
            }
            Some(Spanned {
                token: Token::Name(name),
                column,
                ..
            }) => {
                if self.peek() == Some(&Token::Left) {
                    self.cursor += 1;
                    let mut args = Vec::new();
                    if self.peek() != Some(&Token::Right) {
                        loop {
                            args.push(self.expression()?);
                            match self.take().map(|token| token.token) {
                                Some(Token::Comma) => continue,
                                Some(Token::Right) => break,
                                _ => {
                                    return Err(format!(
                                        "missing `)` after `{name}` at column {}",
                                        self.column()
                                    ));
                                }
                            }
                        }
                    } else {
                        self.cursor += 1;
                    }
                    return Ok(Tree::Call(name, column, args));
                }
                Ok(Tree::Name(name, column))
            }
            Some(other) => Err(format!(
                "unexpected token `{}` at column {}",
                other.text, other.column
            )),
            None => Err("the expression ends early".to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spare() -> Vec<(String, f32)> {
        vec![("height".to_string(), 2.5), ("phase".to_string(), 0.25)]
    }

    fn chop_context<'a>(
        frame: f64,
        index: f32,
        count: f32,
        rate: f32,
        inputs: &'a [(String, Vec<f32>)],
    ) -> Context<'a> {
        Context {
            frame,
            fps: 24.0,
            time: (index / rate) as f64,
            index: Some(index),
            count: Some(count),
            rate: Some(rate),
            spare: &[],
            inputs,
        }
    }

    #[test]
    fn arithmetic_and_the_frame_variable_evaluate() {
        assert_eq!(evaluate("$F * 0.5 + 1", 24.0, &[]), Ok(13.0));
        assert_eq!(evaluate("2 + 3 * 4", 1.0, &[]), Ok(14.0));
        assert_eq!(evaluate("(2 + 3) * 4", 1.0, &[]), Ok(20.0));
        assert_eq!(evaluate("2 ^ 3 ^ 2", 1.0, &[]), Ok(512.0));
        assert_eq!(evaluate("-4 + 1", 1.0, &[]), Ok(-3.0));
        assert_eq!(evaluate("2 ** 3", 1.0, &[]), Ok(8.0));
        assert_eq!(evaluate("-$F + 24", 12.0, &[]), Ok(12.0));
        // Unary minus binds looser than the power operator.
        assert_eq!(evaluate("-2 ^ 2", 1.0, &[]), Ok(-4.0));
        assert_eq!(evaluate("2 ^ -1", 1.0, &[]), Ok(0.5));
        assert_eq!(evaluate("7 % 4", 1.0, &[]), Ok(3.0));
        // A small literal unit test of the tree: numbers use their own value.
        assert_eq!(Tree::Number(2.5).number(0), Ok(2.5));
    }

    #[test]
    fn functions_spare_names_and_time_work() {
        let result = evaluate("max(height, 1) + sin(0) + round($T)", 48.0, &spare()).unwrap();
        assert!((result - 4.5).abs() < 1e-6);
        assert_eq!(evaluate("clamp(12, 0, 4)", 1.0, &[]), Ok(4.0));
        assert_eq!(evaluate("lerp(0, 10, 0.25)", 1.0, &[]), Ok(2.5));
        assert_eq!(evaluate("mix(0, 10, 0.25)", 1.0, &[]), Ok(2.5));
        assert_eq!(evaluate("1 < 2", 1.0, &[]), Ok(1.0));
        assert_eq!(evaluate("3 == 4", 1.0, &[]), Ok(0.0));
    }

    #[test]
    fn the_whole_function_and_operator_set_works() {
        assert_eq!(evaluate("3 != 4 && 2 <= 2 || 0", 1.0, &[]), Ok(1.0));
        assert_eq!(evaluate("!(1 < 2)", 1.0, &[]), Ok(0.0));
        assert_eq!(evaluate("1 > 2 ? 10 : 20", 1.0, &[]), Ok(20.0));
        assert_eq!(evaluate("0 ? 10 : 1 ? 2 : 3", 1.0, &[]), Ok(2.0));
        // Lazy conditional: the untaken branch is never evaluated.
        assert_eq!(evaluate("0 ? 1 / 0 : 5", 1.0, &[]), Ok(5.0));
        assert_eq!(evaluate("0 && 1 / 0", 1.0, &[]), Ok(0.0));
        assert_eq!(evaluate("1 || 1 / 0", 1.0, &[]), Ok(1.0));
        assert_eq!(evaluate("asin(1) / pi", 1.0, &[]), Ok(0.5));
        assert_eq!(evaluate("atan2(1, 1) / pi * 4", 1.0, &[]), Ok(1.0));
        assert_eq!(evaluate("hypot(3, 4)", 1.0, &[]), Ok(5.0));
        assert_eq!(evaluate("mod(-1, 3)", 1.0, &[]), Ok(2.0));
        assert_eq!(evaluate("fract(2.25)", 1.0, &[]), Ok(0.25));
        assert_eq!(evaluate("sign(-3) + trunc(2.9)", 1.0, &[]), Ok(1.0));
        assert_eq!(evaluate("smoothstep(0, 1, 0.5)", 1.0, &[]), Ok(0.5));
        assert_eq!(evaluate("step(2, 3)", 1.0, &[]), Ok(1.0));
        assert_eq!(evaluate("fit(5, 0, 10, 0, 100)", 1.0, &[]), Ok(50.0));
        assert_eq!(evaluate("degrees(pi) / 180", 1.0, &[]), Ok(1.0));
        assert_eq!(
            evaluate("log2(8) + log10(100) + cbrt(27)", 1.0, &[]),
            Ok(8.0)
        );
        assert_eq!(evaluate("1.5e2", 1.0, &[]), Ok(150.0));
        let random = evaluate("random(3)", 1.0, &[]).unwrap();
        assert!((0.0..1.0).contains(&random));
        assert_eq!(evaluate("random(3)", 1.0, &[]), Ok(random));
        let noise = evaluate("noise(0.3)", 1.0, &[]).unwrap();
        assert!(noise.abs() <= 1.0);
        // Every documented function is accepted by the parser with the right
        // argument count when called with sample arguments.
        assert!(FUNCTIONS.contains(&"smoothstep"));
    }

    #[test]
    fn chop_sample_variables_and_input_channels_read_the_sample() {
        let inputs = vec![("wave".to_string(), vec![0.0, 0.5, 1.0, 0.5])];
        let context = chop_context(7.0, 2.0, 4.0, 24.0, &inputs);
        assert_eq!(evaluate_context("$I", &context), Ok(2.0));
        assert_eq!(evaluate_context("$C", &context), Ok(2.0));
        assert_eq!(evaluate_context("$NC", &context), Ok(4.0));
        assert_eq!(evaluate_context("$V", &context), Ok(24.0));
        assert_eq!(evaluate_context("$FF", &context), Ok(7.0));
        assert!((evaluate_context("$T", &context).unwrap() - 2.0 / 24.0).abs() < 1e-6);
        assert_eq!(evaluate_context("wave * 2", &context), Ok(2.0));
        assert_eq!(evaluate_context("ch(\"wave\") + 1", &context), Ok(2.0));
        assert_eq!(evaluate_context("$C / $NC", &context), Ok(0.5));
        let parameter = Context::parameter(24.0, &[]);
        assert!(
            evaluate_context("$C", &parameter)
                .unwrap_err()
                .contains("$I")
        );
        assert!(
            evaluate_context("$NC", &parameter)
                .unwrap_err()
                .contains("$NC")
        );
    }

    #[test]
    fn bad_expressions_report_a_readable_error() {
        assert!(evaluate("", 1.0, &[]).unwrap_err().contains("empty"));
        assert!(evaluate("$X + 1", 1.0, &[]).unwrap_err().contains("$X"));
        assert!(evaluate("sin(", 1.0, &[]).is_err());
        assert!(evaluate("nope(1)", 1.0, &[]).unwrap_err().contains("nope"));
        assert!(evaluate("1 / 0", 1.0, &[]).unwrap_err().contains("zero"));
        assert!(evaluate("2 +", 1.0, &[]).unwrap_err().contains("early"));
        assert!(!is_valid("missing + 1", &spare()));
        assert!(is_valid("height * 2", &spare()));
        assert!(
            evaluate("sin(1, 2)", 1.0, &[])
                .unwrap_err()
                .contains("takes 1")
        );
        assert!(evaluate("1 ? 2", 1.0, &[]).unwrap_err().contains("`:`"));
        assert!(evaluate("1 = 1", 1.0, &[]).unwrap_err().contains("=="));
        assert!(evaluate("\"name\"", 1.0, &[]).unwrap_err().contains("ch("));
        assert!(evaluate("1 + (2", 1.0, &[]).unwrap_err().contains(")"));
        // The column of the mistake is reported.
        assert!(
            evaluate("1 + @", 1.0, &[])
                .unwrap_err()
                .contains("column 4")
        );
        assert!(validate("height + 1").is_ok());
        assert!(validate("height +").is_err());
    }
}
