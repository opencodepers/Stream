//! A tiny parameter expression language.
//!
//! A parameter can carry an expression such as `$F * 0.5` or
//! `clamp(sin($F * 0.05), 0, 1) * height`. Expressions are evaluated at the
//! current frame and replace the keyframed value for that parameter
//! component. The language is deliberately small: numbers, frame and time
//! variables, spare parameter names, arithmetic, comparisons and a handful of
//! maths functions. An expression that does not parse is reported in the
//! parameter pane and leaves the ordinary value in place.

/// The frame rate used by `$T` when the expression has no timeline access.
const FPS: f64 = 24.0;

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
    let native = evaluate_native(source, frame, spare);
    if native.is_ok() {
        return native;
    }
    let uses_python = source.contains("hou.") || source.contains("chs(");
    if uses_python {
        let value = crate::python::eval_expression(source, frame, spare)?;
        if !value.is_finite() {
            return Err("the expression is not a finite number".to_string());
        }
        return Ok(value as f32);
    }
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        tokens,
        cursor: 0,
        frame: frame as f64,
        spare,
    };
    let value = parser.expression()?;
    if parser.cursor != parser.tokens.len() {
        return Err(format!(
            "unexpected token {:?}",
            parser.tokens[parser.cursor]
        ));
    }
    if !value.is_finite() {
        return Err("the expression is not a finite number".to_string());
    }
    Ok(value as f32)
}

fn evaluate_native(source: &str, frame: f32, spare: &[(String, f32)]) -> Result<f32, String> {
    let tokens = tokenize(source)?;
    let mut parser = Parser {
        tokens,
        cursor: 0,
        frame: frame as f64,
        spare,
    };
    let value = parser.expression()?;
    if parser.cursor != parser.tokens.len() {
        return Err(format!(
            "unexpected token {:?}",
            parser.tokens[parser.cursor]
        ));
    }
    if !value.is_finite() {
        return Err("the expression is not a finite number".to_string());
    }
    Ok(value as f32)
}

/// True when `source` parses and evaluates at frame 1. Used by the parameter
/// pane to mark a channel before the timeline moves.
#[cfg(test)]
pub fn is_valid(source: &str, spare: &[(String, f32)]) -> bool {
    evaluate(source, 1.0, spare).is_ok()
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Name(String),
    Frame,
    Time,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    Left,
    Right,
    Comma,
    Less,
    Greater,
    Equal,
    LessEqual,
    GreaterEqual,
    /// A quoted name, used by `ch("name")` and `chs("name")`.
    Text(String),
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = source.chars().peekable();
    while let Some(&ch) = chars.peek() {
        match ch {
            ' ' | '\t' | '\n' | '\r' => {
                chars.next();
            }
            '+' => {
                chars.next();
                tokens.push(Token::Plus);
            }
            '-' => {
                chars.next();
                tokens.push(Token::Minus);
            }
            '*' => {
                chars.next();
                tokens.push(Token::Star);
            }
            '/' => {
                chars.next();
                tokens.push(Token::Slash);
            }
            '%' => {
                chars.next();
                tokens.push(Token::Percent);
            }
            '^' => {
                chars.next();
                tokens.push(Token::Caret);
            }
            '(' => {
                chars.next();
                tokens.push(Token::Left);
            }
            ')' => {
                chars.next();
                tokens.push(Token::Right);
            }
            ',' => {
                chars.next();
                tokens.push(Token::Comma);
            }
            '<' => {
                chars.next();
                if chars.peek() == Some(&'=') {
                    chars.next();
                    tokens.push(Token::LessEqual);
                } else {
                    tokens.push(Token::Less);
                }
            }
            '>' => {
                chars.next();
                if chars.peek() == Some(&'=') {
                    chars.next();
                    tokens.push(Token::GreaterEqual);
                } else {
                    tokens.push(Token::Greater);
                }
            }
            '=' => {
                chars.next();
                if chars.peek() == Some(&'=') {
                    chars.next();
                }
                tokens.push(Token::Equal);
            }
            '"' => {
                chars.next();
                let mut text = String::new();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some(next) => text.push(next),
                        None => return Err("a quoted name needs a closing `\"`".to_string()),
                    }
                }
                tokens.push(Token::Text(text));
            }
            '$' => {
                chars.next();
                let mut name = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_alphanumeric() || next == '_' {
                        name.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                match name.to_ascii_uppercase().as_str() {
                    "F" => tokens.push(Token::Frame),
                    "T" | "TIME" => tokens.push(Token::Time),
                    "" => return Err("`$` needs a variable name such as `$F`".to_string()),
                    other => return Err(format!("unknown variable `${other}`")),
                }
            }
            '0'..='9' | '.' => {
                let mut text = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_digit() || next == '.' {
                        text.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let value = text
                    .parse::<f64>()
                    .map_err(|_| format!("`{text}` is not a number"))?;
                tokens.push(Token::Number(value));
            }
            _ if ch.is_alphabetic() || ch == '_' => {
                let mut name = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_alphanumeric() || next == '_' {
                        name.push(next);
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push(Token::Name(name));
            }
            other => return Err(format!("unexpected character `{other}`")),
        }
    }
    if tokens.is_empty() {
        return Err("the expression is empty".to_string());
    }
    Ok(tokens)
}

struct Parser<'a> {
    tokens: Vec<Token>,
    cursor: usize,
    frame: f64,
    spare: &'a [(String, f32)],
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.cursor)
    }

    fn take(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.cursor).cloned();
        if token.is_some() {
            self.cursor += 1;
        }
        token
    }

    /// comparison (`<`, `>`, `==`) is the lowest precedence.
    fn expression(&mut self) -> Result<f64, String> {
        let mut value = self.sum()?;
        while let Some(token) = self.peek() {
            let op = match token {
                Token::Less => 0,
                Token::LessEqual => 1,
                Token::Greater => 2,
                Token::GreaterEqual => 3,
                Token::Equal => 4,
                _ => break,
            };
            self.cursor += 1;
            let right = self.sum()?;
            value = match op {
                0 => (value < right) as u8 as f64,
                1 => (value <= right) as u8 as f64,
                2 => (value > right) as u8 as f64,
                3 => (value >= right) as u8 as f64,
                _ => (value == right) as u8 as f64,
            };
        }
        Ok(value)
    }

    fn sum(&mut self) -> Result<f64, String> {
        let mut value = self.term()?;
        loop {
            match self.peek() {
                Some(Token::Plus) => {
                    self.cursor += 1;
                    value += self.term()?;
                }
                Some(Token::Minus) => {
                    self.cursor += 1;
                    value -= self.term()?;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn term(&mut self) -> Result<f64, String> {
        let mut value = self.power()?;
        loop {
            match self.peek() {
                Some(Token::Star) => {
                    self.cursor += 1;
                    value *= self.power()?;
                }
                Some(Token::Slash) => {
                    self.cursor += 1;
                    let divisor = self.power()?;
                    if divisor == 0.0 {
                        return Err("division by zero".to_string());
                    }
                    value /= divisor;
                }
                Some(Token::Percent) => {
                    self.cursor += 1;
                    let divisor = self.power()?;
                    if divisor == 0.0 {
                        return Err("division by zero".to_string());
                    }
                    value %= divisor;
                }
                _ => break,
            }
        }
        Ok(value)
    }

    fn power(&mut self) -> Result<f64, String> {
        let base = self.unary()?;
        if self.peek() == Some(&Token::Caret) {
            self.cursor += 1;
            return Ok(base.powf(self.power()?));
        }
        Ok(base)
    }

    fn unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(Token::Minus) => {
                self.cursor += 1;
                Ok(-self.unary()?)
            }
            Some(Token::Plus) => {
                self.cursor += 1;
                self.unary()
            }
            _ => self.atom(),
        }
    }

    fn atom(&mut self) -> Result<f64, String> {
        match self.take() {
            Some(Token::Number(value)) => Ok(value),
            Some(Token::Frame) => Ok(self.frame),
            Some(Token::Time) => Ok(self.frame / FPS),
            Some(Token::Left) => {
                let value = self.expression()?;
                if self.take() != Some(Token::Right) {
                    return Err("missing `)`".to_string());
                }
                Ok(value)
            }
            Some(Token::Name(name)) => {
                if self.peek() == Some(&Token::Left) {
                    self.cursor += 1;
                    return self.call(&name);
                }
                match name.as_str() {
                    "pi" => Ok(std::f64::consts::PI),
                    "e" => Ok(std::f64::consts::E),
                    "frame" => Ok(self.frame),
                    "time" => Ok(self.frame / FPS),
                    _ => {
                        if let Some((_, value)) = self
                            .spare
                            .iter()
                            .find(|(key, _)| key.eq_ignore_ascii_case(&name))
                        {
                            return Ok(*value as f64);
                        }
                        crate::chop::channel_value(&name, self.frame as f32)
                            .map(|value| value as f64)
                            .ok_or_else(|| format!("unknown name `{name}`"))
                    }
                }
            }
            Some(Token::Text(text)) => Err(format!(
                "`\"{text}\"` is a name, not a number; use it as ch(\"{text}\")"
            )),
            Some(token) => Err(format!("unexpected token {token:?}")),
            None => Err("the expression ends early".to_string()),
        }
    }

    /// The channel reference: a published CHOP channel first, then a spare
    /// parameter.
    fn channel(&mut self, name: &str) -> Result<f64, String> {
        if let Some(value) = crate::chop::channel_value(name, self.frame as f32) {
            return Ok(value as f64);
        }
        self.spare
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name.trim()))
            .map(|(_, value)| *value as f64)
            .ok_or_else(|| format!("unknown channel `{name}`"))
    }

    fn call(&mut self, name: &str) -> Result<f64, String> {
        // `ch("wave")` and `chs("wave")` take a quoted name, not a number.
        if let Some(Token::Text(text)) = self.peek().cloned() {
            self.cursor += 1;
            if self.take() != Some(Token::Right) {
                return Err(format!("`{name}` takes one quoted name"));
            }
            return match name {
                "ch" | "chs" => self.channel(&text),
                other => Err(format!("`{other}` does not take a name")),
            };
        }
        let mut args = Vec::new();
        if self.peek() != Some(&Token::Right) {
            loop {
                args.push(self.expression()?);
                match self.take() {
                    Some(Token::Comma) => continue,
                    Some(Token::Right) => break,
                    _ => return Err(format!("missing `)` after `{name}`")),
                }
            }
        } else {
            self.cursor += 1;
        }
        let arity = |count: usize| {
            if args.len() != count {
                Err(format!(
                    "`{name}` takes {count} argument{}, got {}",
                    if count == 1 { "" } else { "s" },
                    args.len()
                ))
            } else {
                Ok(())
            }
        };
        match name {
            "sin" => {
                arity(1)?;
                Ok(args[0].sin())
            }
            "cos" => {
                arity(1)?;
                Ok(args[0].cos())
            }
            "tan" => {
                arity(1)?;
                Ok(args[0].tan())
            }
            "abs" => {
                arity(1)?;
                Ok(args[0].abs())
            }
            "floor" => {
                arity(1)?;
                Ok(args[0].floor())
            }
            "ceil" => {
                arity(1)?;
                Ok(args[0].ceil())
            }
            "round" => {
                arity(1)?;
                Ok(args[0].round())
            }
            "sqrt" => {
                arity(1)?;
                if args[0] < 0.0 {
                    return Err("`sqrt` needs a value of zero or more".to_string());
                }
                Ok(args[0].sqrt())
            }
            "exp" => {
                arity(1)?;
                Ok(args[0].exp())
            }
            "log" => {
                arity(1)?;
                if args[0] <= 0.0 {
                    return Err("`log` needs a value above zero".to_string());
                }
                Ok(args[0].ln())
            }
            "min" => {
                arity(2)?;
                Ok(args[0].min(args[1]))
            }
            "max" => {
                arity(2)?;
                Ok(args[0].max(args[1]))
            }
            "pow" => {
                arity(2)?;
                Ok(args[0].powf(args[1]))
            }
            "atan2" => {
                arity(2)?;
                Ok(args[0].atan2(args[1]))
            }
            "clamp" => {
                arity(3)?;
                Ok(args[0].clamp(args[1].min(args[2]), args[1].max(args[2])))
            }
            "lerp" => {
                arity(3)?;
                Ok(args[0] + (args[1] - args[0]) * args[2])
            }
            _ => Err(format!("unknown function `{name}`")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spare() -> Vec<(String, f32)> {
        vec![("height".to_string(), 2.5), ("phase".to_string(), 0.25)]
    }

    #[test]
    fn arithmetic_and_the_frame_variable_evaluate() {
        assert_eq!(evaluate("$F * 0.5 + 1", 24.0, &[]), Ok(13.0));
        assert_eq!(evaluate("2 + 3 * 4", 1.0, &[]), Ok(14.0));
        assert_eq!(evaluate("(2 + 3) * 4", 1.0, &[]), Ok(20.0));
        assert_eq!(evaluate("2 ^ 3 ^ 2", 1.0, &[]), Ok(512.0));
        assert_eq!(evaluate("-4 + 1", 1.0, &[]), Ok(-3.0));
    }

    #[test]
    fn functions_spare_names_and_time_work() {
        let result = evaluate("max(height, 1) + sin(0) + round($T)", 48.0, &spare()).unwrap();
        assert!((result - 4.5).abs() < 1e-6);
        assert_eq!(evaluate("clamp(12, 0, 4)", 1.0, &[]), Ok(4.0));
        assert_eq!(evaluate("lerp(0, 10, 0.25)", 1.0, &[]), Ok(2.5));
        assert_eq!(evaluate("1 < 2", 1.0, &[]), Ok(1.0));
        assert_eq!(evaluate("3 == 4", 1.0, &[]), Ok(0.0));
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
    }
}
