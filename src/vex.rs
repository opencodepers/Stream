//! A small VEX-style expression language for the Attribute Wrangle SOP.
//!
//! Supported today: a sequence of `@name = expression;` assignments with
//! `+ - * /`, parentheses, unary minus, numbers and references to the
//! geometry (`@P.x`, `@Cd.r`, `@uv.u`) or to a named attribute (`@height`).
//! A plain name writes a float attribute; `@P`, `@Cd` and any other vector
//! name need a component. A parse error leaves the geometry untouched, so a
//! half-written expression never empties the network.

use glam::Vec3;

use crate::geometry::Geometry;

/// One parsed assignment: the attribute it writes and the expression.
pub struct Statement {
    attribute: String,
    component: Option<usize>,
    expression: Expr,
}

enum Expr {
    Number(f32),
    Reference(String, Option<usize>),
    Negate(Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Subtract(Box<Expr>, Box<Expr>),
    Multiply(Box<Expr>, Box<Expr>),
    Divide(Box<Expr>, Box<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f32),
    Reference(String, Option<usize>),
    Assign,
    Semicolon,
    Plus,
    Minus,
    Star,
    Slash,
    Open,
    Close,
}

/// Compile the expression, returning a readable diagnostic on a bad token,
/// a missing `=`, an unbalanced parenthesis or a vector without a component.
pub fn compile(source: &str) -> Result<Vec<Statement>, String> {
    let tokens = tokenize(source)?;
    let mut parser = Parser { tokens, index: 0 };
    let mut statements = Vec::new();
    while !parser.done() {
        let statement = parser.statement()?;
        validate(&statement.expression)?;
        if statement.component.is_none() && matches!(statement.attribute.as_str(), "P" | "Cd") {
            return Err(format!(
                "@{} is a vector: write @{}.x, .y or .z",
                statement.attribute, statement.attribute
            ));
        }
        statements.push(statement);
    }
    Ok(statements)
}

/// Run the program over every point. The error is `Some` only when the
/// expression did not compile, in which case the input comes back unchanged.
pub fn run(source: &str, geometry: &Geometry) -> (Geometry, Option<String>) {
    let statements = match compile(source) {
        Ok(statements) => statements,
        Err(error) => return (geometry.clone(), Some(error)),
    };
    let mut out = geometry.clone();
    let points = out.point_count();
    if points == 0 {
        return (out, None);
    }
    for statement in &statements {
        let mut column = Vec::with_capacity(points);
        for point in 0..points {
            column.push(evaluate(&statement.expression, &out, point));
        }
        apply(statement, column, &mut out);
    }
    (out, None)
}

fn validate(expression: &Expr) -> Result<(), String> {
    match expression {
        Expr::Number(_) => Ok(()),
        Expr::Reference(name, component) => {
            if component.is_none() && matches!(name.as_str(), "P" | "Cd" | "uv" | "rest") {
                Err(format!("@{name} is a vector: use @{name}.x, .y or .z"))
            } else {
                Ok(())
            }
        }
        Expr::Negate(inner) => validate(inner),
        Expr::Add(a, b) | Expr::Subtract(a, b) | Expr::Multiply(a, b) | Expr::Divide(a, b) => {
            validate(a)?;
            validate(b)
        }
    }
}

fn evaluate(expression: &Expr, geometry: &Geometry, point: usize) -> f32 {
    match expression {
        Expr::Number(value) => *value,
        Expr::Reference(name, component) => read(geometry, name, *component, point),
        Expr::Negate(inner) => -evaluate(inner, geometry, point),
        Expr::Add(a, b) => evaluate(a, geometry, point) + evaluate(b, geometry, point),
        Expr::Subtract(a, b) => evaluate(a, geometry, point) - evaluate(b, geometry, point),
        Expr::Multiply(a, b) => evaluate(a, geometry, point) * evaluate(b, geometry, point),
        Expr::Divide(a, b) => {
            let divisor = evaluate(b, geometry, point);
            if divisor.abs() <= f32::EPSILON {
                0.0
            } else {
                evaluate(a, geometry, point) / divisor
            }
        }
    }
}

fn component_of(vector: Vec3, component: usize) -> f32 {
    match component {
        0 => vector.x,
        1 => vector.y,
        _ => vector.z,
    }
}

fn read(geometry: &Geometry, name: &str, component: Option<usize>, point: usize) -> f32 {
    let Some(component) = component else {
        return geometry.attributes.float(name, point).unwrap_or(0.0);
    };
    match name {
        "P" => geometry
            .positions
            .get(point)
            .map_or(0.0, |value| component_of(*value, component)),
        "Cd" => geometry
            .colors
            .get(point)
            .map_or(1.0, |value| component_of(*value, component)),
        "N" => geometry
            .normals
            .get(point)
            .map_or(0.0, |value| component_of(*value, component)),
        "uv" | "rest" => geometry
            .attributes
            .vector(name, point)
            .map_or(0.0, |value| component_of(value, component)),
        name => geometry.attributes.float(name, point).unwrap_or(0.0),
    }
}

fn apply(statement: &Statement, column: Vec<f32>, out: &mut Geometry) {
    let points = out.point_count();
    match (statement.attribute.as_str(), statement.component) {
        ("P", Some(component)) => {
            for (point, value) in column.iter().enumerate().take(points) {
                let slot = match component {
                    0 => &mut out.positions[point].x,
                    1 => &mut out.positions[point].y,
                    _ => &mut out.positions[point].z,
                };
                *slot = *value;
            }
        }
        ("Cd", Some(component)) => {
            for (point, value) in column.iter().enumerate().take(points) {
                let slot = match component {
                    0 => &mut out.colors[point].x,
                    1 => &mut out.colors[point].y,
                    _ => &mut out.colors[point].z,
                };
                *slot = *value;
            }
        }
        (name, Some(component)) => {
            let mut values = vec![Vec3::ZERO; points];
            if let Some(existing) = out.attributes.vectors.get(name) {
                let take = existing.len().min(points);
                values[..take].copy_from_slice(&existing[..take]);
            }
            for (point, value) in column.iter().enumerate().take(points) {
                let slot = match component {
                    0 => &mut values[point].x,
                    1 => &mut values[point].y,
                    _ => &mut values[point].z,
                };
                *slot = *value;
            }
            out.attributes.vectors.insert(name.to_string(), values);
        }
        (name, None) => {
            out.attributes.floats.insert(name.to_string(), column);
        }
    }
}

fn tokenize(source: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let character = chars[index];
        match character {
            ' ' | '\t' | '\r' | '\n' => index += 1,
            ';' => {
                tokens.push(Token::Semicolon);
                index += 1;
            }
            '+' => {
                tokens.push(Token::Plus);
                index += 1;
            }
            '-' => {
                tokens.push(Token::Minus);
                index += 1;
            }
            '*' => {
                tokens.push(Token::Star);
                index += 1;
            }
            '/' => {
                tokens.push(Token::Slash);
                index += 1;
            }
            '(' => {
                tokens.push(Token::Open);
                index += 1;
            }
            ')' => {
                tokens.push(Token::Close);
                index += 1;
            }
            '=' => {
                tokens.push(Token::Assign);
                index += 1;
            }
            '@' => {
                let mut end = index + 1;
                while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
                    end += 1;
                }
                if end == index + 1 {
                    return Err("an attribute needs a name after @".to_string());
                }
                let name: String = chars[index + 1..end].iter().collect();
                let mut component = None;
                if end + 1 < chars.len() && chars[end] == '.' {
                    component = match chars[end + 1] {
                        'x' | 'r' | 'u' | '0' => Some(0),
                        'y' | 'g' | 'v' | '1' => Some(1),
                        'z' | 'b' | 'w' | '2' => Some(2),
                        axis => return Err(format!("unknown component: .{axis}")),
                    };
                    end += 2;
                }
                tokens.push(Token::Reference(name, component));
                index = end;
            }
            character if character.is_ascii_digit() || character == '.' => {
                let mut end = index;
                while end < chars.len() && (chars[end].is_ascii_digit() || chars[end] == '.') {
                    end += 1;
                }
                let text: String = chars[index..end].iter().collect();
                let value = text
                    .parse::<f32>()
                    .map_err(|_| format!("not a number: {text}"))?;
                tokens.push(Token::Number(value));
                index = end;
            }
            character => return Err(format!("unexpected character: {character}")),
        }
    }
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    index: usize,
}

impl Parser {
    fn done(&self) -> bool {
        self.index >= self.tokens.len()
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.index)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.index).cloned();
        if token.is_some() {
            self.index += 1;
        }
        token
    }

    fn statement(&mut self) -> Result<Statement, String> {
        let (attribute, component) = match self.next() {
            Some(Token::Reference(name, component)) => (name, component),
            _ => return Err("a statement starts with @attribute = expression".to_string()),
        };
        match self.next() {
            Some(Token::Assign) => {}
            _ => return Err(format!("expected = after @{attribute}")),
        }
        let expression = self.expression()?;
        match self.peek() {
            Some(Token::Semicolon) => self.index += 1,
            None => {}
            _ => {
                return Err(format!(
                    "unexpected token after the @{attribute} expression"
                ));
            }
        }
        Ok(Statement {
            attribute,
            component,
            expression,
        })
    }

    fn expression(&mut self) -> Result<Expr, String> {
        let mut left = self.term()?;
        loop {
            match self.peek() {
                Some(Token::Plus) => {
                    self.index += 1;
                    left = Expr::Add(Box::new(left), Box::new(self.term()?));
                }
                Some(Token::Minus) => {
                    self.index += 1;
                    left = Expr::Subtract(Box::new(left), Box::new(self.term()?));
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            match self.peek() {
                Some(Token::Star) => {
                    self.index += 1;
                    left = Expr::Multiply(Box::new(left), Box::new(self.unary()?));
                }
                Some(Token::Slash) => {
                    self.index += 1;
                    left = Expr::Divide(Box::new(left), Box::new(self.unary()?));
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if let Some(Token::Minus) = self.peek() {
            self.index += 1;
            return Ok(Expr::Negate(Box::new(self.unary()?)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Token::Number(value)) => Ok(Expr::Number(value)),
            Some(Token::Reference(name, component)) => Ok(Expr::Reference(name, component)),
            Some(Token::Open) => {
                let expression = self.expression()?;
                match self.next() {
                    Some(Token::Close) => Ok(expression),
                    _ => Err("missing )".to_string()),
                }
            }
            other => Err(format!("unexpected token in the expression: {other:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::box_mesh;

    #[test]
    fn a_wrangle_moves_points_and_writes_attributes() {
        let geometry = box_mesh(Vec3::splat(2.0), 1);
        let (out, error) = run("@P.x = @P.x * 2; @height = @P.y + 1;", &geometry);
        assert!(error.is_none(), "{error:?}");
        assert!((out.positions[0].x - geometry.positions[0].x * 2.0).abs() < 1e-5);
        let height = out.attributes.float("height", 0).unwrap_or(0.0);
        assert!((height - (geometry.positions[0].y + 1.0)).abs() < 1e-5);
        // A later statement sees the earlier one.
        let (chained, error) = run("@height = 2; @height = @height * 3;", &geometry);
        assert!(error.is_none());
        assert_eq!(chained.attributes.float("height", 0), Some(6.0));
    }

    #[test]
    fn parentheses_and_division_follow_the_usual_precedence() {
        let geometry = box_mesh(Vec3::splat(2.0), 1);
        let (out, error) = run("@scale = (1 + 2) * 3 / 2;", &geometry);
        assert!(error.is_none(), "{error:?}");
        assert_eq!(out.attributes.float("scale", 0), Some(4.5));
        // A division by zero contributes zero instead of an infinity.
        let (zero, error) = run("@scale = 1 / 0;", &geometry);
        assert!(error.is_none());
        assert_eq!(zero.attributes.float("scale", 0), Some(0.0));
    }

    #[test]
    fn a_bad_expression_leaves_the_geometry_alone() {
        let geometry = box_mesh(Vec3::splat(2.0), 1);
        let (out, error) = run("@P.x = @P.y * ;", &geometry);
        assert!(error.is_some());
        assert_eq!(out.positions, geometry.positions);
        assert!(out.attributes.floats.is_empty());

        assert!(compile("@P = 1;").is_err(), "a vector needs a component");
        assert!(compile("@height = @P.x + 1").is_ok(), "semicolon optional");
        assert!(compile("@height = ").is_err(), "missing expression");
        assert!(compile("height = 1;").is_err(), "a statement needs @");
        assert!(compile("@height = (1 + 2;").is_err(), "missing )");
        assert!(compile("@height = 1 $ 2;").is_err(), "bad character");
    }
}
