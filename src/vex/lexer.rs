//! Tokens with line and column spans, so every error names a place.

use super::VexError;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Tok {
    Int(i64),
    Float(f64),
    Str(String),
    Ident(String),
    Attr(u32),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Not,
    Amp,
    Pipe,
    Tilde,
    Shl,
    Shr,
    Assign,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Inc,
    Dec,
    Question,
    Colon,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semicolon,
    Dot,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Token {
    pub tok: Tok,
    pub line: usize,
    pub column: usize,
}

pub(crate) struct Lexer {
    chars: Vec<char>,
    index: usize,
    line: usize,
    column: usize,
    pub attrs: Vec<String>,
}

impl Lexer {
    pub fn new(source: &str) -> Self {
        Self {
            chars: source.chars().collect(),
            index: 0,
            line: 1,
            column: 1,
            attrs: Vec::new(),
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.index + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let character = self.chars.get(self.index).copied()?;
        self.index += 1;
        if character == '\n' {
            self.line += 1;
            self.column = 1;
        } else {
            self.column += 1;
        }
        Some(character)
    }

    fn skip_space(&mut self) {
        loop {
            match self.peek() {
                Some(' ' | '\t' | '\r' | '\n') => {
                    self.bump();
                }
                Some('/') if self.peek_at(1) == Some('/') => {
                    while let Some(character) = self.peek() {
                        if character == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some('/') if self.peek_at(1) == Some('*') => {
                    self.bump();
                    self.bump();
                    while self.peek().is_some() {
                        if self.peek() == Some('*') && self.peek_at(1) == Some('/') {
                            self.bump();
                            self.bump();
                            break;
                        }
                        self.bump();
                    }
                }
                _ => break,
            }
        }
    }

    fn err(&self, message: impl Into<String>, line: usize, column: usize) -> VexError {
        VexError::compile(message, line, column)
    }

    fn intern_attr(&mut self, name: &str) -> Result<u32, VexError> {
        if let Some(index) = self.attrs.iter().position(|item| item == name) {
            return Ok(index as u32);
        }
        self.attrs.push(name.to_string());
        Ok((self.attrs.len() - 1) as u32)
    }

    pub fn tokens(mut self) -> Result<(Vec<Token>, Vec<String>), VexError> {
        let mut tokens = Vec::new();
        loop {
            self.skip_space();
            let line = self.line;
            let column = self.column;
            let Some(character) = self.peek() else {
                tokens.push(Token {
                    tok: Tok::Eof,
                    line,
                    column,
                });
                break;
            };
            let tok = match character {
                '0'..='9' => self.number()?,
                '"' => self.string()?,
                '@' => self.attribute()?,
                '$' => self.chop_variable()?,
                character if character.is_alphabetic() || character == '_' => {
                    if let Some((prefix, length)) = self.typed_attribute_prefix() {
                        for _ in 0..length {
                            self.bump();
                        }
                        self.attribute_name(Some(&prefix))?
                    } else {
                        let mut text = String::new();
                        while let Some(next) = self.peek() {
                            if next.is_alphanumeric() || next == '_' {
                                text.push(next);
                                self.bump();
                            } else {
                                break;
                            }
                        }
                        Tok::Ident(text)
                    }
                }
                _ => {
                    self.bump();
                    match character {
                        '+' => {
                            if self.peek() == Some('+') {
                                self.bump();
                                Tok::Inc
                            } else if self.peek() == Some('=') {
                                self.bump();
                                Tok::PlusEq
                            } else {
                                Tok::Plus
                            }
                        }
                        '-' => {
                            if self.peek() == Some('-') {
                                self.bump();
                                Tok::Dec
                            } else if self.peek() == Some('=') {
                                self.bump();
                                Tok::MinusEq
                            } else {
                                Tok::Minus
                            }
                        }
                        '*' => {
                            if self.peek() == Some('=') {
                                self.bump();
                                Tok::StarEq
                            } else {
                                Tok::Star
                            }
                        }
                        '/' => {
                            if self.peek() == Some('=') {
                                self.bump();
                                Tok::SlashEq
                            } else {
                                Tok::Slash
                            }
                        }
                        '%' => {
                            if self.peek() == Some('=') {
                                self.bump();
                                Tok::PercentEq
                            } else {
                                Tok::Percent
                            }
                        }
                        '^' => {
                            if self.peek() == Some('=') {
                                self.bump();
                                Tok::CaretEq
                            } else {
                                Tok::Caret
                            }
                        }
                        '=' => {
                            if self.peek() == Some('=') {
                                self.bump();
                                Tok::EqEq
                            } else {
                                Tok::Assign
                            }
                        }
                        '!' => {
                            if self.peek() == Some('=') {
                                self.bump();
                                Tok::NotEq
                            } else {
                                Tok::Not
                            }
                        }
                        '<' => {
                            if self.peek() == Some('=') {
                                self.bump();
                                Tok::Le
                            } else if self.peek() == Some('<') {
                                self.bump();
                                if self.peek() == Some('=') {
                                    self.bump();
                                    Tok::ShlEq
                                } else {
                                    Tok::Shl
                                }
                            } else {
                                Tok::Lt
                            }
                        }
                        '>' => {
                            if self.peek() == Some('=') {
                                self.bump();
                                Tok::Ge
                            } else if self.peek() == Some('>') {
                                self.bump();
                                if self.peek() == Some('=') {
                                    self.bump();
                                    Tok::ShrEq
                                } else {
                                    Tok::Shr
                                }
                            } else {
                                Tok::Gt
                            }
                        }
                        '&' => {
                            if self.peek() == Some('&') {
                                self.bump();
                                Tok::AndAnd
                            } else if self.peek() == Some('=') {
                                self.bump();
                                Tok::AmpEq
                            } else {
                                Tok::Amp
                            }
                        }
                        '|' => {
                            if self.peek() == Some('|') {
                                self.bump();
                                Tok::OrOr
                            } else if self.peek() == Some('=') {
                                self.bump();
                                Tok::PipeEq
                            } else {
                                Tok::Pipe
                            }
                        }
                        '~' => Tok::Tilde,
                        '?' => Tok::Question,
                        ':' => Tok::Colon,
                        '(' => Tok::LParen,
                        ')' => Tok::RParen,
                        '{' => Tok::LBrace,
                        '}' => Tok::RBrace,
                        '[' => Tok::LBracket,
                        ']' => Tok::RBracket,
                        ',' => Tok::Comma,
                        ';' => Tok::Semicolon,
                        '.' => Tok::Dot,
                        other => {
                            return Err(self.err(
                                format!("unexpected character {other:?}"),
                                line,
                                column,
                            ));
                        }
                    }
                }
            };
            tokens.push(Token { tok, line, column });
        }
        Ok((tokens, self.attrs))
    }

    fn number(&mut self) -> Result<Tok, VexError> {
        let line = self.line;
        let column = self.column;
        if self.peek() == Some('0') && matches!(self.peek_at(1), Some('x' | 'X')) {
            self.bump();
            self.bump();
            let mut text = String::new();
            while let Some(next) = self.peek() {
                if next.is_ascii_hexdigit() {
                    text.push(next);
                    self.bump();
                } else {
                    break;
                }
            }
            let value = i64::from_str_radix(&text, 16)
                .map_err(|_| self.err("bad hexadecimal int", line, column))?;
            return Ok(Tok::Int(value));
        }
        let mut text = String::new();
        let mut float = false;
        while let Some(next) = self.peek() {
            if next.is_ascii_digit() {
                text.push(next);
                self.bump();
            } else if next == '.' && !float {
                float = true;
                text.push(next);
                self.bump();
            } else {
                break;
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            float = true;
            text.push(self.bump().unwrap_or('e'));
            if let Some(sign @ ('+' | '-')) = self.peek() {
                text.push(sign);
                self.bump();
            }
            while let Some(next) = self.peek() {
                if next.is_ascii_digit() {
                    text.push(next);
                    self.bump();
                } else {
                    break;
                }
            }
        }
        if text.is_empty() || text == "." {
            return Err(self.err("bad number", line, column));
        }
        if float {
            text.parse::<f64>()
                .map(Tok::Float)
                .map_err(|_| self.err(format!("bad float {text}"), line, column))
        } else {
            text.parse::<i64>()
                .map(Tok::Int)
                .map_err(|_| self.err(format!("bad int {text}"), line, column))
        }
    }

    fn string(&mut self) -> Result<Tok, VexError> {
        let line = self.line;
        let column = self.column;
        self.bump();
        let mut text = String::new();
        loop {
            let Some(character) = self.bump() else {
                return Err(self.err("unterminated string", line, column));
            };
            match character {
                '"' => break,
                '\\' => {
                    let Some(escaped) = self.bump() else {
                        return Err(self.err("unterminated string escape", line, column));
                    };
                    text.push(match escaped {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '\\' => '\\',
                        '"' => '"',
                        '0' => '\0',
                        other => other,
                    });
                }
                other => text.push(other),
            }
        }
        Ok(Tok::Str(text))
    }

    /// `$T`, `$FF`, `$C`, `$NC`, `$V` and input channel names such as `$wave`.
    /// They become ordinary variable names so one parser handles every context.
    fn chop_variable(&mut self) -> Result<Tok, VexError> {
        let line = self.line;
        let column = self.column;
        self.bump();
        let mut name = String::new();
        while let Some(next) = self.peek() {
            if next.is_alphanumeric() || next == '_' {
                name.push(next);
                self.bump();
            } else {
                break;
            }
        }
        if name.is_empty() {
            return Err(self.err("a $ variable needs a name after $", line, column));
        }
        Ok(Tok::Ident(format!("${name}")))
    }

    fn attribute(&mut self) -> Result<Tok, VexError> {
        self.attribute_name(None)
    }

    /// Recognise VEX type prefixes such as `s@name`, `d@name` and `s[]@name`.
    /// Returns the prefix without `@` and the number of characters to consume
    /// (including the `@`).
    fn typed_attribute_prefix(&self) -> Option<(String, usize)> {
        let mut prefix = String::new();
        let mut offset = 0;
        while let Some(character) = self.peek_at(offset) {
            if character.is_ascii_alphanumeric() || character == '_' {
                prefix.push(character);
                offset += 1;
            } else {
                break;
            }
        }
        if prefix.is_empty() {
            return None;
        }
        let mut consumed = offset;
        if self.peek_at(consumed) == Some('[') && self.peek_at(consumed + 1) == Some(']') {
            prefix.push_str("[]");
            consumed += 2;
        }
        if self.peek_at(consumed) != Some('@') {
            return None;
        }
        let base = prefix.trim_end_matches("[]");
        let known = matches!(
            base,
            "s" | "d"
                | "f"
                | "i"
                | "v"
                | "p"
                | "n"
                | "u"
                | "e"
                | "string"
                | "dict"
                | "float"
                | "int"
                | "vector"
                | "vector2"
                | "vector3"
                | "vector4"
                | "matrix2"
                | "matrix3"
        );
        known.then_some((prefix, consumed + 1))
    }

    fn attribute_name(&mut self, prefix: Option<&str>) -> Result<Tok, VexError> {
        let line = self.line;
        let column = self.column;
        if prefix.is_none() {
            self.bump();
        }
        let mut name = String::new();
        while let Some(next) = self.peek() {
            if next.is_alphanumeric() || next == '_' {
                name.push(next);
                self.bump();
            } else {
                break;
            }
        }
        if name.is_empty() {
            return Err(self.err("an attribute needs a name after @", line, column));
        }
        let key = match prefix {
            Some(prefix) => format!("{prefix}@{name}"),
            None => name,
        };
        Ok(Tok::Attr(self.intern_attr(&key)?))
    }
}
