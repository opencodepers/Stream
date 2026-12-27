//! HScript: Houdini's text command language, shared by the CLI
//! (`stream hscript`) and the in-app console pane.
//!
//! The engine is pure Rust and has no desktop dependencies, so the same
//! interpreter runs in the browser build. File commands (`source`, `exread`)
//! read files through `std::fs` where the platform has one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::anim::Playback;
use crate::graph::Graph;
use crate::python::{NodeSnapshot, ParamValue};

/// The highest number of statements one script may run before the engine
/// stops it, as a guard against runaway `foreach` loops.
const MAX_STEPS: usize = 200_000;
const MAX_DEPTH: usize = 24;
const MAX_EXPR_DEPTH: usize = 32;

/// A line-numbered HScript error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HscriptError {
    pub source: String,
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for HscriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: line {}: {}", self.source, self.line, self.message)
    }
}

/// What one `run` call wrote and reported.
#[derive(Clone, Debug, Default)]
pub struct RunReport {
    pub stdout: String,
    pub errors: Vec<HscriptError>,
    /// Set by `exit [code]`.
    pub exit_status: Option<i32>,
    /// True when the script stopped early through `exit`.
    pub stopped: bool,
    /// Number of commands executed.
    pub commands: usize,
    /// Number of `opset` calls that changed a parameter and re-cooked.
    pub mutations: usize,
    /// True when `frame` or `faketime` changed the current frame.
    pub frame_changed: bool,
}

impl RunReport {
    /// The process exit code for this run: a non-zero `exit` code wins, then
    /// any recorded error gives 1, otherwise 0.
    pub fn exit_code(&self) -> i32 {
        if let Some(status) = self.exit_status
            && status != 0
        {
            return status.clamp(1, 255);
        }
        if self.errors.is_empty() { 0 } else { 1 }
    }

    pub fn error_text(&self) -> String {
        self.errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// A user expression function loaded with `exread`.
#[derive(Clone, Debug, PartialEq)]
pub struct UserFunction {
    pub params: Vec<String>,
    pub body: String,
}

/// True when a source text ends inside an `if` or `foreach` block, so the
/// interactive console should wait for more lines.
pub fn needs_more_lines(source: &str) -> bool {
    let (_, errors) = parse_script(source, "<stdin>");
    errors.iter().any(|error| {
        error.message.starts_with("missing endif")
            || error.message.starts_with("missing end for foreach")
    })
}

/// Persistent HScript state: working operator, variables, user functions and
/// the current frame.
#[derive(Clone, Debug)]
pub struct HscriptSession {
    /// The current operator path (`/obj` at start).
    pub cwd: String,
    previous_cwd: String,
    vars: BTreeMap<String, String>,
    funcs: BTreeMap<String, UserFunction>,
    pub frame: f32,
    pub fps: f32,
    pub range_start: f32,
    pub range_end: f32,
    pub hip: String,
    pub home: String,
    last_status: i32,
}

impl Default for HscriptSession {
    fn default() -> Self {
        Self::new()
    }
}

impl HscriptSession {
    pub fn new() -> Self {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_default();
        let hip = current_dir_text();
        Self {
            cwd: "/obj".to_string(),
            previous_cwd: "/obj".to_string(),
            vars: BTreeMap::new(),
            funcs: BTreeMap::new(),
            frame: 1.0,
            fps: 24.0,
            range_start: 1.0,
            range_end: 240.0,
            hip,
            home,
            last_status: 0,
        }
    }

    pub fn set_playback(&mut self, playback: &Playback) {
        if playback.fps > 0.0 {
            self.fps = playback.fps;
        }
        self.range_start = playback.start;
        self.range_end = playback.end;
    }

    pub fn set_frame(&mut self, frame: f32) {
        self.frame = frame;
    }

    pub fn variable(&self, name: &str) -> Option<&str> {
        self.vars.get(name).map(String::as_str)
    }

    pub fn functions(&self) -> Vec<String> {
        self.funcs.keys().cloned().collect()
    }

    /// Run a script with a fresh execution state. State (working operator,
    /// variables, functions, frame) persists across calls.
    pub fn run(&mut self, graph: &mut Graph, source: &str, filename: &str) -> RunReport {
        let base_dir = Path::new(filename)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf);
        let (statements, parse_errors) = parse_script(source, filename);
        let mut exec = Exec::new(self, graph, filename.to_string(), base_dir);
        exec.report.errors.extend(parse_errors);
        exec.run_block(&statements);
        exec.report
    }

    fn lookup_var(&self, name: &str) -> String {
        if let Some(value) = self.vars.get(name) {
            return value.clone();
        }
        let frame = self.frame;
        let fps = if self.fps > 0.0 { self.fps } else { 24.0 };
        match name {
            "F" => format_number(frame.round() as f64),
            "FF" => format_number(frame as f64),
            "T" => format_number(((frame - 1.0) / fps) as f64),
            "FPS" => format_number(fps as f64),
            "FSTART" | "RFSTART" => format_number(self.range_start as f64),
            "FEND" | "RFEND" => format_number(self.range_end as f64),
            "NFRAMES" => format_number((self.range_end - self.range_start + 1.0).max(0.0) as f64),
            "HIP" | "JOB" => self.hip.clone(),
            "HIPFILE" => self.hip.clone(),
            "HIPNAME" => Path::new(&self.hip)
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_default(),
            "HOME" => self.home.clone(),
            "OS" | "CH" => {
                if self.cwd == "/" {
                    "/".to_string()
                } else {
                    self.cwd
                        .rsplit('/')
                        .next()
                        .unwrap_or(self.cwd.as_str())
                        .to_string()
                }
            }
            "PI" => format_number(std::f64::consts::PI),
            "E" => format_number(std::f64::consts::E),
            "status" => self.last_status.to_string(),
            _ => String::new(),
        }
    }
}

/// Read a script or exread file. In the browser build there is no local
/// file system, so the bundled examples resolve from the wasm binary.
fn read_script_file(raw: &str, path: &Path) -> Result<String, String> {
    #[cfg(target_arch = "wasm32")]
    {
        let normalized = raw.replace('\\', "/");
        if normalized.ends_with("demo.hscript") {
            return Ok(include_str!("../examples/hscript/demo.hscript").to_string());
        }
        if normalized.ends_with("funcs.hscript") {
            return Ok(include_str!("../examples/hscript/funcs.hscript").to_string());
        }
    }
    std::fs::read_to_string(path).map_err(|error| error.to_string())
}

/// True when `raw` is one of the example files embedded for the browser.
fn embedded_example(raw: &str) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let normalized = raw.replace('\\', "/");
        return normalized.ends_with("demo.hscript") || normalized.ends_with("funcs.hscript");
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = raw;
        false
    }
}

fn current_dir_text() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::current_dir()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|_| ".".to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        String::new()
    }
}

// ---- console state ---------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleLineKind {
    Input,
    Output,
    Error,
    Info,
}

#[derive(Clone, Debug)]
pub struct ConsoleLine {
    pub kind: ConsoleLineKind,
    pub text: String,
}

/// The transcript and input line of the in-app HScript Console pane.
#[derive(Clone, Debug)]
pub struct ConsoleState {
    pub session: HscriptSession,
    pub lines: Vec<ConsoleLine>,
    pub input: String,
    pub history: Vec<String>,
    pub history_at: Option<usize>,
    pub scroll_to_end: bool,
    pub focus_input: bool,
}

impl Default for ConsoleState {
    fn default() -> Self {
        Self {
            session: HscriptSession::new(),
            lines: vec![ConsoleLine {
                kind: ConsoleLineKind::Info,
                text: "HScript console — try `ls`, `frame 24`, `opset /obj/grid/Rows 20`, or `source examples/hscript/demo.hscript`".to_string(),
            }],
            input: String::new(),
            history: Vec::new(),
            history_at: None,
            scroll_to_end: true,
            focus_input: true,
        }
    }
}

impl ConsoleState {
    /// Run one console line. The session syncs with the timeline before the
    /// run, and a `frame`/`faketime` command moves the timeline frame too.
    pub fn submit(&mut self, graph: &mut Graph, playback: &mut Playback, text: &str) -> RunReport {
        let line = text.trim();
        if line.is_empty() {
            return RunReport::default();
        }
        self.history.push(line.to_string());
        self.history_at = None;
        self.lines.push(ConsoleLine {
            kind: ConsoleLineKind::Input,
            text: line.to_string(),
        });
        self.session.set_playback(playback);
        self.session.frame = playback.frame;
        let report = self.session.run(graph, line, "<console>");
        self.record(&report);
        if report.frame_changed {
            playback.frame = self.session.frame;
            graph.set_frame(self.session.frame);
        }
        self.scroll_to_end = true;
        report
    }

    fn record(&mut self, report: &RunReport) {
        if !report.stdout.is_empty() {
            for line in report.stdout.trim_end_matches('\n').split('\n') {
                self.lines.push(ConsoleLine {
                    kind: ConsoleLineKind::Output,
                    text: line.to_string(),
                });
            }
        }
        for error in &report.errors {
            self.lines.push(ConsoleLine {
                kind: ConsoleLineKind::Error,
                text: error.to_string(),
            });
        }
    }

    /// Fill the transcript with a real demo session for the docs shot.
    pub fn prepare_docs(&mut self, graph: &mut Graph, playback: &mut Playback) {
        self.lines.clear();
        self.session = HscriptSession::new();
        self.session.set_playback(playback);
        self.session.frame = playback.frame;
        let commands = [
            "set rows = `ch(\"/obj/grid/Rows\")`",
            "echo \"Grid has $rows rows at frame $F (time $T s)\"",
            "opset /obj/grid/Rows 24",
            "echo \"Rows now `ch(\"/obj/grid/Rows\")` at `opfullpath(\"grid\")`\"",
            "foreach n (`run(\"ls\")`) echo \"operator: $n\"",
            "echo \"grid exists: `opexist(\"/obj/grid\")`\"",
        ];
        for command in commands {
            self.submit(graph, playback, command);
        }
    }
}

// ---- parsing ---------------------------------------------------------------

#[derive(Clone, Debug)]
struct LogicalLine {
    line: usize,
    text: String,
}

#[derive(Clone, Debug)]
enum Stmt {
    Cmd {
        text: String,
        line: usize,
    },
    If {
        branches: Vec<(String, usize, Vec<Stmt>)>,
        else_body: Option<Vec<Stmt>>,
        line: usize,
    },
    Foreach {
        var: String,
        list: String,
        body: Vec<Stmt>,
        line: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    If,
    Loop,
}

fn first_word(text: &str) -> &str {
    text.split(|ch: char| ch.is_whitespace() || ch == '(')
        .next()
        .unwrap_or("")
}

fn starts_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(word)?;
    if rest.is_empty()
        || rest
            .chars()
            .next()
            .is_some_and(|ch| ch.is_whitespace() || ch == '(')
    {
        Some(rest.trim_start())
    } else {
        None
    }
}

/// Remove an unquoted `#` comment.
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut backtick = false;
    let mut previous = '\0';
    for (index, ch) in line.char_indices() {
        if ch == '`' && quote != Some('\'') && previous != '\\' {
            backtick = !backtick;
        } else if !backtick && previous != '\\' {
            if let Some(active) = quote {
                if ch == active {
                    quote = None;
                }
            } else if ch == '\'' || ch == '"' {
                quote = Some(ch);
            } else if ch == '#' {
                return &line[..index];
            }
        }
        previous = ch;
    }
    line
}

/// Split a physical line on `;` outside quotes and backticks.
fn split_statements(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut backtick = false;
    let mut previous = '\0';
    for ch in line.chars() {
        if ch == '`' && quote != Some('\'') && previous != '\\' {
            backtick = !backtick;
            current.push(ch);
        } else if backtick {
            current.push(ch);
        } else if let Some(active) = quote {
            if ch == active && previous != '\\' {
                quote = None;
            }
            current.push(ch);
        } else if (ch == '\'' || ch == '"') && previous != '\\' {
            quote = Some(ch);
            current.push(ch);
        } else if ch == ';' {
            out.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
        previous = ch;
    }
    out.push(current);
    out
}

fn logical_lines(source: &str) -> Vec<LogicalLine> {
    let mut out = Vec::new();
    for (index, physical) in source.lines().enumerate() {
        let line = index + 1;
        let trimmed = strip_comment(physical);
        for part in split_statements(trimmed) {
            let text = part.trim();
            if !text.is_empty() {
                out.push(LogicalLine {
                    line,
                    text: text.to_string(),
                });
            }
        }
    }
    out
}

fn parse_script(source: &str, filename: &str) -> (Vec<Stmt>, Vec<HscriptError>) {
    let lines = logical_lines(source);
    let mut parser = Parser {
        lines,
        pos: 0,
        source: filename.to_string(),
        errors: Vec::new(),
    };
    let statements = parser.parse_block(Stop::If);
    if parser.pos < parser.lines.len() {
        let stray = parser.lines[parser.pos].clone();
        parser.error(
            stray.line,
            format!("unexpected '{}'", first_word(&stray.text)),
        );
    }
    (statements, parser.errors)
}

struct Parser {
    lines: Vec<LogicalLine>,
    pos: usize,
    source: String,
    errors: Vec<HscriptError>,
}

impl Parser {
    fn error(&mut self, line: usize, message: impl Into<String>) {
        self.errors.push(HscriptError {
            source: self.source.clone(),
            line,
            message: message.into(),
        });
    }

    fn peek(&self) -> Option<&LogicalLine> {
        self.lines.get(self.pos)
    }

    fn term_at(&self) -> Option<Term> {
        let line = self.peek()?;
        let text = line.text.as_str();
        if let Some(rest) = starts_word(text, "else") {
            if let Some(condition) = rest.strip_prefix("if") {
                if condition.is_empty()
                    || condition
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_whitespace() || ch == '(')
                {
                    return Some(Term::ElseIf(condition.trim().to_string()));
                }
            }
            return Some(Term::Else(rest.to_string()));
        }
        if let Some(rest) = starts_word(text, "elseif") {
            return Some(Term::ElseIf(rest.to_string()));
        }
        if starts_word(text, "endif").is_some() {
            return Some(Term::EndIf);
        }
        if starts_word(text, "end").is_some() || starts_word(text, "endforeach").is_some() {
            return Some(Term::End);
        }
        None
    }

    fn is_stop(&self, stop: Stop) -> bool {
        match self.term_at() {
            Some(Term::EndIf) | Some(Term::Else(_)) | Some(Term::ElseIf(_)) => stop == Stop::If,
            Some(Term::End) => stop == Stop::Loop,
            None => false,
        }
    }

    fn parse_block(&mut self, stop: Stop) -> Vec<Stmt> {
        let mut out = Vec::new();
        while self.pos < self.lines.len() {
            if self.is_stop(stop) {
                break;
            }
            let line = self.lines[self.pos].clone();
            let keyword = first_word(&line.text).to_string();
            match keyword.as_str() {
                "if" => {
                    self.pos += 1;
                    out.push(self.parse_if(&line));
                }
                "foreach" => {
                    self.pos += 1;
                    out.push(self.parse_foreach(&line));
                }
                "else" | "elseif" | "endif" | "end" | "endforeach" => {
                    self.pos += 1;
                    self.error(line.line, format!("unexpected '{keyword}'"));
                }
                _ => {
                    self.pos += 1;
                    out.push(Stmt::Cmd {
                        text: line.text,
                        line: line.line,
                    });
                }
            }
        }
        out
    }

    /// Parse the condition of `if (...) [then] [single-line statement]`.
    fn parse_condition(&mut self, rest: &str, line: usize) -> (String, Option<String>) {
        let rest = rest.trim();
        let rest = if let Some(after) = rest.strip_prefix('(') {
            match matching_paren(after) {
                Some(close) => {
                    let condition = after[..close].trim().to_string();
                    let tail = after[close + 1..].trim();
                    (condition, tail.to_string())
                }
                None => {
                    self.error(line, "missing ')' in condition");
                    (rest.to_string(), String::new())
                }
            }
        } else {
            // Condition without parentheses: everything up to `then`.
            (rest.to_string(), String::new())
        };
        let (condition, mut tail) = rest;
        if let Some(after) = tail.strip_prefix("then")
            && (after.is_empty() || after.chars().next().is_some_and(|ch| ch.is_whitespace()))
        {
            tail = after.trim().to_string();
        }
        if condition.is_empty() {
            self.error(line, "if needs a condition");
        }
        let single = if tail.is_empty() { None } else { Some(tail) };
        (condition, single)
    }

    fn parse_if(&mut self, header: &LogicalLine) -> Stmt {
        let rest = header.text.strip_prefix("if").unwrap_or("").trim_start();
        let (condition, single) = self.parse_condition(rest, header.line);
        if let Some(tail) = single {
            if first_word(&tail) == "then" {
                // `if (cond) then command` is not HScript; keep it as a command.
                let tail = tail[4..].trim_start().to_string();
                let body = if tail.is_empty() {
                    Vec::new()
                } else {
                    vec![Stmt::Cmd {
                        text: tail,
                        line: header.line,
                    }]
                };
                return Stmt::If {
                    branches: vec![(condition, header.line, body)],
                    else_body: None,
                    line: header.line,
                };
            }
            return Stmt::If {
                branches: vec![(
                    condition,
                    header.line,
                    vec![Stmt::Cmd {
                        text: tail,
                        line: header.line,
                    }],
                )],
                else_body: None,
                line: header.line,
            };
        }
        let mut branches = Vec::new();
        let body = self.parse_block(Stop::If);
        branches.push((condition, header.line, body));
        loop {
            match self.term_at() {
                Some(Term::ElseIf(rest)) => {
                    let line = self.lines[self.pos].line;
                    self.pos += 1;
                    let (condition, single) = self.parse_condition(&rest, line);
                    let body = if let Some(tail) = single {
                        if tail.is_empty() {
                            Vec::new()
                        } else {
                            vec![Stmt::Cmd { text: tail, line }]
                        }
                    } else {
                        self.parse_block(Stop::If)
                    };
                    branches.push((condition, line, body));
                    if !self.is_stop(Stop::If) && self.pos < self.lines.len() {
                        // A single-line branch body does not consume the block
                        // terminator; continue looking for else/endif.
                        continue;
                    }
                }
                Some(Term::Else(text)) => {
                    let line = self.lines[self.pos].line;
                    self.pos += 1;
                    if !text.is_empty() {
                        self.error(line, "unexpected text after else");
                    }
                    let else_body = self.parse_block(Stop::If);
                    let else_body = Some(else_body);
                    if matches!(self.term_at(), Some(Term::EndIf)) {
                        self.pos += 1;
                    } else {
                        self.error(header.line, "missing endif");
                    }
                    return Stmt::If {
                        branches,
                        else_body,
                        line: header.line,
                    };
                }
                Some(Term::EndIf) => {
                    self.pos += 1;
                    return Stmt::If {
                        branches,
                        else_body: None,
                        line: header.line,
                    };
                }
                _ => {
                    self.error(header.line, "missing endif");
                    return Stmt::If {
                        branches,
                        else_body: None,
                        line: header.line,
                    };
                }
            }
        }
    }

    fn parse_foreach(&mut self, header: &LogicalLine) -> Stmt {
        let rest = header.text.strip_prefix("foreach").unwrap_or("").trim();
        let (var, remainder) = match rest.split_once(|ch: char| ch.is_whitespace()) {
            Some((var, remainder)) => (var.trim().to_string(), remainder.trim_start()),
            None => (rest.to_string(), ""),
        };
        if var.is_empty() {
            self.error(header.line, "foreach needs a variable name");
        }
        let mut remainder = remainder;
        if let Some(after) = remainder.strip_prefix("in")
            && after
                .chars()
                .next()
                .is_some_and(|ch| ch.is_whitespace() || ch == '(')
        {
            remainder = after.trim_start();
        }
        let (list, after_list) = if let Some(after) = remainder.strip_prefix('(') {
            match matching_paren(after) {
                Some(close) => (
                    after[..close].trim().to_string(),
                    after[close + 1..].trim().to_string(),
                ),
                None => {
                    self.error(header.line, "missing ')' in foreach list");
                    (after.to_string(), String::new())
                }
            }
        } else {
            (remainder.to_string(), String::new())
        };
        if let Some(tail) = (!after_list.is_empty()).then_some(after_list) {
            return Stmt::Foreach {
                var,
                list,
                body: vec![Stmt::Cmd {
                    text: tail,
                    line: header.line,
                }],
                line: header.line,
            };
        }
        let body = self.parse_block(Stop::Loop);
        if matches!(self.term_at(), Some(Term::End)) {
            self.pos += 1;
        } else {
            self.error(header.line, "missing end for foreach");
        }
        Stmt::Foreach {
            var,
            list,
            body,
            line: header.line,
        }
    }
}

#[derive(Clone, Debug)]
enum Term {
    ElseIf(String),
    Else(String),
    EndIf,
    End,
}

fn matching_paren(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut backtick = false;
    let mut previous = '\0';
    for (index, ch) in text.char_indices() {
        if ch == '`' && quote != Some('\'') && previous != '\\' {
            backtick = !backtick;
        } else if !backtick {
            if let Some(active) = quote {
                if ch == active && previous != '\\' {
                    quote = None;
                }
            } else if (ch == '"' || ch == '\'') && previous != '\\' {
                quote = Some(ch);
            } else if ch == '(' {
                depth += 1;
            } else if ch == ')' {
                if depth == 0 {
                    return Some(index);
                }
                depth -= 1;
            }
        }
        previous = ch;
    }
    None
}

// ---- expressions -----------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Num(f64),
    Str(String),
}

impl Value {
    fn truthy(&self) -> bool {
        match self {
            Value::Num(number) => *number != 0.0 && !number.is_nan(),
            Value::Str(text) => match text.trim().parse::<f64>() {
                Ok(number) => number != 0.0,
                Err(_) => !text.is_empty() && !text.eq_ignore_ascii_case("false"),
            },
        }
    }

    fn to_display(&self) -> String {
        match self {
            Value::Num(number) => format_number(*number),
            Value::Str(text) => text.clone(),
        }
    }

    fn as_number(&self) -> Option<f64> {
        match self {
            Value::Num(number) => Some(*number),
            Value::Str(text) => text.trim().parse::<f64>().ok(),
        }
    }
}

pub fn format_number(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    let value = if value == 0.0 { 0.0 } else { value };
    if value.fract() == 0.0 && value.abs() < 1e15 {
        return format!("{value:.0}");
    }
    let mut text = format!("{value:.6}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

#[derive(Clone, Debug)]
enum Expr {
    Num(f64),
    Str(String, bool),
    Var(String),
    Ident(String),
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String, bool),
    Var(String),
    Ident(String),
    Op(String),
    LParen,
    RParen,
    Comma,
    Question,
    Colon,
}

impl Tok {
    fn describe(&self) -> String {
        match self {
            Tok::Num(number) => format_number(*number),
            Tok::Str(text, _) => format!("\"{text}\""),
            Tok::Var(name) => format!("${name}"),
            Tok::Ident(name) => name.clone(),
            Tok::Op(op) => op.clone(),
            Tok::LParen => "(".to_string(),
            Tok::RParen => ")".to_string(),
            Tok::Comma => ",".to_string(),
            Tok::Question => "?".to_string(),
            Tok::Colon => ":".to_string(),
        }
    }
}

fn lex_expr(text: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        match ch {
            '(' => {
                tokens.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Tok::RParen);
                i += 1;
            }
            ',' => {
                tokens.push(Tok::Comma);
                i += 1;
            }
            '?' => {
                tokens.push(Tok::Question);
                i += 1;
            }
            ':' => {
                tokens.push(Tok::Colon);
                i += 1;
            }
            '\'' | '"' => {
                let quote = ch;
                i += 1;
                let mut content = String::new();
                let mut closed = false;
                while i < chars.len() {
                    let current = chars[i];
                    if current == quote {
                        closed = true;
                        i += 1;
                        break;
                    }
                    if current == '\\' && quote == '"' && i + 1 < chars.len() {
                        content.push(chars[i + 1]);
                        i += 2;
                        continue;
                    }
                    content.push(current);
                    i += 1;
                }
                if !closed {
                    return Err("unterminated string".to_string());
                }
                tokens.push(Tok::Str(content, quote == '"'));
            }
            '$' => {
                i += 1;
                if i < chars.len() && chars[i] == '{' {
                    let mut depth = 1usize;
                    i += 1;
                    let start = i;
                    while i < chars.len() && depth > 0 {
                        if chars[i] == '{' {
                            depth += 1;
                        } else if chars[i] == '}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        i += 1;
                    }
                    if depth != 0 {
                        return Err("unterminated ${...}".to_string());
                    }
                    let name: String = chars[start..i].iter().collect();
                    i += 1;
                    tokens.push(Tok::Var(name));
                } else {
                    let start = i;
                    while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                        i += 1;
                    }
                    if start == i {
                        return Err("expected a variable name after '$'".to_string());
                    }
                    let name: String = chars[start..i].iter().collect();
                    tokens.push(Tok::Var(name));
                }
            }
            '0'..='9' | '.' => {
                let start = i;
                let mut seen_dot = false;
                while i < chars.len() {
                    let current = chars[i];
                    if current.is_ascii_digit() {
                        i += 1;
                    } else if current == '.' && !seen_dot {
                        seen_dot = true;
                        i += 1;
                    } else if (current == 'e' || current == 'E')
                        && i + 1 < chars.len()
                        && (chars[i + 1].is_ascii_digit()
                            || ((chars[i + 1] == '+' || chars[i + 1] == '-')
                                && i + 2 < chars.len()
                                && chars[i + 2].is_ascii_digit()))
                    {
                        i += 1;
                        if i < chars.len() && (chars[i] == '+' || chars[i] == '-') {
                            i += 1;
                        }
                    } else {
                        break;
                    }
                }
                let raw: String = chars[start..i].iter().collect();
                let number = raw
                    .parse::<f64>()
                    .map_err(|_| format!("bad number '{raw}'"))?;
                tokens.push(Tok::Num(number));
            }
            'a'..='z' | 'A'..='Z' | '_' => {
                let start = i;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                tokens.push(Tok::Ident(chars[start..i].iter().collect()));
            }
            '=' | '!' | '<' | '>' | '&' | '|' => {
                let next = chars.get(i + 1).copied();
                let pair = match (ch, next) {
                    ('=', Some('=')) => Some("=="),
                    ('!', Some('=')) => Some("!="),
                    ('<', Some('=')) => Some("<="),
                    ('>', Some('=')) => Some(">="),
                    ('&', Some('&')) => Some("&&"),
                    ('|', Some('|')) => Some("||"),
                    ('*', Some('*')) => Some("**"),
                    _ => None,
                };
                if let Some(op) = pair {
                    tokens.push(Tok::Op(op.to_string()));
                    i += 2;
                } else if ch == '!' || ch == '<' || ch == '>' {
                    tokens.push(Tok::Op(ch.to_string()));
                    i += 1;
                } else {
                    return Err(format!("unexpected character '{ch}'"));
                }
            }
            '+' | '-' | '*' | '/' | '%' | '^' => {
                if ch == '*' && chars.get(i + 1) == Some(&'*') {
                    tokens.push(Tok::Op("**".to_string()));
                    i += 2;
                } else {
                    tokens.push(Tok::Op(ch.to_string()));
                    i += 1;
                }
            }
            _ => return Err(format!("unexpected character '{ch}'")),
        }
    }
    Ok(tokens)
}

struct ExprParser {
    toks: Vec<Tok>,
    pos: usize,
}

impl ExprParser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let tok = self.toks.get(self.pos).cloned();
        if tok.is_some() {
            self.pos += 1;
        }
        tok
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(found)) if found == op)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        if self.is_op(op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, tok: &Tok) -> Result<(), String> {
        if self.peek() == Some(tok) {
            self.pos += 1;
            Ok(())
        } else {
            Err(format!("expected {}", tok.describe()))
        }
    }

    fn parse(mut self) -> Result<Expr, String> {
        if self.toks.is_empty() {
            return Err("empty expression".to_string());
        }
        let expr = self.ternary()?;
        if let Some(tok) = self.peek() {
            return Err(format!("unexpected '{}'", tok.describe()));
        }
        Ok(expr)
    }

    fn ternary(&mut self) -> Result<Expr, String> {
        let condition = self.or()?;
        if self.peek() == Some(&Tok::Question) {
            self.pos += 1;
            let then = self.ternary()?;
            self.expect(&Tok::Colon)?;
            let otherwise = self.ternary()?;
            Ok(Expr::Ternary(
                Box::new(condition),
                Box::new(then),
                Box::new(otherwise),
            ))
        } else {
            Ok(condition)
        }
    }

    fn or(&mut self) -> Result<Expr, String> {
        let mut left = self.and()?;
        while self.eat_op("||") {
            let right = self.and()?;
            left = Expr::Binary("||".to_string(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut left = self.equality()?;
        while self.eat_op("&&") {
            let right = self.equality()?;
            left = Expr::Binary("&&".to_string(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn equality(&mut self) -> Result<Expr, String> {
        let mut left = self.comparison()?;
        loop {
            let op = if self.eat_op("==") {
                "=="
            } else if self.eat_op("!=") {
                "!="
            } else {
                break;
            };
            let right = self.comparison()?;
            left = Expr::Binary(op.to_string(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Expr, String> {
        let mut left = self.additive()?;
        loop {
            let op = if self.eat_op("<=") {
                "<="
            } else if self.eat_op(">=") {
                ">="
            } else if self.eat_op("<") {
                "<"
            } else if self.eat_op(">") {
                ">"
            } else {
                break;
            };
            let right = self.additive()?;
            left = Expr::Binary(op.to_string(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Expr, String> {
        let mut left = self.multiplicative()?;
        loop {
            let op = if self.eat_op("+") {
                "+"
            } else if self.eat_op("-") {
                "-"
            } else {
                break;
            };
            let right = self.multiplicative()?;
            left = Expr::Binary(op.to_string(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn multiplicative(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            let op = if self.eat_op("*") {
                "*"
            } else if self.eat_op("/") {
                "/"
            } else if self.eat_op("%") {
                "%"
            } else {
                break;
            };
            let right = self.unary()?;
            left = Expr::Binary(op.to_string(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat_op("!") {
            return Ok(Expr::Unary("!".to_string(), Box::new(self.unary()?)));
        }
        if self.eat_op("-") {
            return Ok(Expr::Unary("-".to_string(), Box::new(self.unary()?)));
        }
        if self.eat_op("+") {
            return Ok(Expr::Unary("+".to_string(), Box::new(self.unary()?)));
        }
        self.power()
    }

    fn power(&mut self) -> Result<Expr, String> {
        let base = self.primary()?;
        if self.eat_op("**") || self.eat_op("^") {
            let exponent = self.unary()?;
            return Ok(Expr::Binary(
                "**".to_string(),
                Box::new(base),
                Box::new(exponent),
            ));
        }
        Ok(base)
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let Some(tok) = self.next() else {
            return Err("expression ends early".to_string());
        };
        match tok {
            Tok::Num(number) => Ok(Expr::Num(number)),
            Tok::Str(text, expand) => Ok(Expr::Str(text, expand)),
            Tok::Var(name) => Ok(Expr::Var(name)),
            Tok::Ident(name) => {
                if self.peek() == Some(&Tok::LParen) {
                    self.pos += 1;
                    let mut args = Vec::new();
                    if self.peek() != Some(&Tok::RParen) {
                        loop {
                            args.push(self.ternary()?);
                            if self.peek() == Some(&Tok::Comma) {
                                self.pos += 1;
                                continue;
                            }
                            break;
                        }
                    }
                    self.expect(&Tok::RParen)?;
                    Ok(Expr::Call(name, args))
                } else {
                    Ok(Expr::Ident(name))
                }
            }
            Tok::LParen => {
                let inner = self.ternary()?;
                self.expect(&Tok::RParen)?;
                Ok(inner)
            }
            other => Err(format!("unexpected '{}'", other.describe())),
        }
    }
}

// ---- operators -------------------------------------------------------------

fn normalize_param(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

/// Resolve an absolute or relative operator path against `cwd`.
pub fn resolve_op_path(cwd: &str, raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return cwd.to_string();
    }
    let joined = if raw.starts_with('/') {
        raw.to_string()
    } else {
        format!("{}/{}", cwd.trim_end_matches('/'), raw)
    };
    let mut stack: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            name => stack.push(name),
        }
    }
    if stack.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", stack.join("/"))
    }
}

fn node_exists(nodes: &[NodeSnapshot], path: &str) -> bool {
    path == "/" || nodes.iter().any(|node| node.path == path)
}

fn node_snapshot<'a>(nodes: &'a [NodeSnapshot], path: &str) -> Option<&'a NodeSnapshot> {
    nodes.iter().find(|node| node.path == path)
}

fn child_entries(nodes: &[NodeSnapshot], path: &str) -> Vec<(String, String)> {
    if path == "/" {
        return vec![("obj".to_string(), "/obj".to_string())];
    }
    let mut out = Vec::new();
    for node in nodes {
        if node.path == "/" || node.path == "/obj" {
            continue;
        }
        let parent = match node.path.rsplit_once('/') {
            Some(("", _)) => "/",
            Some((parent, _)) => parent,
            None => "/",
        };
        if parent == path {
            out.push((node.name.clone(), node.path.clone()));
        }
    }
    if path == "/obj" {
        // `/obj` can also hold child networks without snapshots; the entries
        // above already cover every top-level node.
    }
    out
}

fn find_param<'a>(node: &'a NodeSnapshot, name: &str) -> Option<(&'a str, &'a ParamValue)> {
    let wanted = normalize_param(name);
    node.params
        .iter()
        .find(|(label, _)| normalize_param(label) == wanted)
        .map(|(label, value)| (label.as_str(), value))
}

fn param_value_to_string(value: &ParamValue) -> String {
    match value {
        ParamValue::Float(number) => format_number(*number),
        ParamValue::Int(number) => number.to_string(),
        ParamValue::Bool(value) => {
            if *value {
                "1".to_string()
            } else {
                "0".to_string()
            }
        }
        ParamValue::Text(text) => text.clone(),
        ParamValue::Vec3(values) => values
            .iter()
            .map(|value| format_number(*value as f64))
            .collect::<Vec<_>>()
            .join(" "),
    }
}

fn parse_bool(text: &str) -> Result<bool, String> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Ok(true),
        "0" | "off" | "false" | "no" => Ok(false),
        other => other
            .parse::<f64>()
            .map(|number| number != 0.0)
            .map_err(|_| format!("expected on/off or 0/1, got '{text}'")),
    }
}

fn parse_vec3(text: &str) -> Result<[f32; 3], String> {
    let cleaned = text
        .trim()
        .trim_start_matches('(')
        .trim_end_matches(')')
        .replace([',', '\t'], " ");
    let parts: Vec<f64> = cleaned
        .split_whitespace()
        .map(|part| {
            part.parse::<f64>()
                .map_err(|_| format!("expected 2 or 3 numbers, got '{text}'"))
        })
        .collect::<Result<_, _>>()?;
    match parts.as_slice() {
        [x, y, z] => Ok([*x as f32, *y as f32, *z as f32]),
        [x, z] => Ok([*x as f32, 0.0, *z as f32]),
        _ => Err(format!("expected 2 or 3 numbers, got '{text}'")),
    }
}

fn strip_type_prefix<'a>(line: &'a str, prefixes: &[&str]) -> &'a str {
    let trimmed = line.trim_start();
    for prefix in prefixes {
        if let Some(rest) = trimmed.strip_prefix(prefix)
            && (rest.is_empty() || rest.chars().next().is_some_and(|ch| ch.is_whitespace()))
        {
            return rest.trim_start();
        }
    }
    trimmed
}

/// Parse one `exread` definition: `name(args) = expr`, `func name(args) = expr`
/// or a C-like `float name(args) { return expr; }`.
fn parse_function_line(line: &str) -> Result<(String, UserFunction), String> {
    let line = line.trim().trim_end_matches(';').trim();
    let body_start = strip_type_prefix(line, &["func", "def"]);
    if let Some(open) = body_start.find('(') {
        let head = body_start[..open].trim();
        let name = head.split_whitespace().last().unwrap_or("");
        let after = &body_start[open + 1..];
        let Some(close) = matching_paren(after) else {
            return Err("missing ')' in function definition".to_string());
        };
        let params_raw = after[..close].trim();
        let rest = after[close + 1..].trim();
        let valid_name = !name.is_empty()
            && !name.contains(char::is_whitespace)
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if !valid_name {
            return Err("bad function name".to_string());
        }
        let params: Vec<String> = if params_raw.is_empty() {
            Vec::new()
        } else {
            params_raw
                .split(',')
                .map(|part| {
                    // C-like `float x` keeps the last word as the name.
                    part.split_whitespace()
                        .last()
                        .unwrap_or("")
                        .trim()
                        .to_string()
                })
                .collect()
        };
        if params.iter().any(String::is_empty) {
            return Err("bad parameter list".to_string());
        }
        let body = if let Some(eq) = rest.strip_prefix('=') {
            let body = eq.trim().to_string();
            if body.is_empty() {
                return Err("function has an empty body".to_string());
            }
            body
        } else if let Some(block) = rest.strip_prefix('{') {
            let Some(inner) = block.trim_end().strip_suffix('}') else {
                return Err("missing '}' after function body".to_string());
            };
            let inner = inner.trim().trim_end_matches(';').trim();
            let inner = inner.strip_prefix("return").map(str::trim).unwrap_or(inner);
            let inner = inner.trim_end_matches(';').trim();
            if inner.is_empty() {
                return Err("function has an empty body".to_string());
            }
            inner.to_string()
        } else {
            return Err("expected '=' or '{' after function parameters".to_string());
        };
        return Ok((name.to_string(), UserFunction { params, body }));
    }
    Err("expected name(args) = expression".to_string())
}

// ---- executor --------------------------------------------------------------

struct Exec<'a> {
    session: &'a mut HscriptSession,
    graph: &'a mut Graph,
    report: RunReport,
    filename: String,
    base_dir: Option<PathBuf>,
    loop_depth: usize,
    expr_depth: usize,
    steps: usize,
    stop: bool,
    break_loop: bool,
    continue_loop: bool,
    verbose: bool,
}

impl<'a> Exec<'a> {
    fn new(
        session: &'a mut HscriptSession,
        graph: &'a mut Graph,
        filename: String,
        base_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            session,
            graph,
            report: RunReport::default(),
            filename,
            base_dir,
            loop_depth: 0,
            expr_depth: 0,
            steps: 0,
            stop: false,
            break_loop: false,
            continue_loop: false,
            verbose: false,
        }
    }

    fn error(&mut self, line: usize, message: impl Into<String>) {
        self.session.last_status = 1;
        self.report.errors.push(HscriptError {
            source: self.filename.clone(),
            line,
            message: message.into(),
        });
    }

    fn error_at(&mut self, source: &str, line: usize, message: impl Into<String>) {
        self.session.last_status = 1;
        self.report.errors.push(HscriptError {
            source: source.to_string(),
            line,
            message: message.into(),
        });
    }

    fn out(&mut self, text: &str) {
        self.report.stdout.push_str(text);
    }

    fn out_line(&mut self, text: &str) {
        self.report.stdout.push_str(text);
        self.report.stdout.push('\n');
    }

    fn run_block(&mut self, statements: &[Stmt]) {
        for statement in statements {
            if self.stop || self.break_loop || self.continue_loop {
                break;
            }
            self.steps += 1;
            if self.steps > MAX_STEPS {
                self.error(0, "too many commands (possible endless loop)");
                self.stop = true;
                break;
            }
            self.exec_stmt(statement);
        }
    }

    fn exec_stmt(&mut self, statement: &Stmt) {
        match statement {
            Stmt::Cmd { text, line } => {
                self.exec_command(text, *line);
            }
            Stmt::If {
                branches,
                else_body,
                line,
            } => {
                let mut matched = false;
                let mut failed = false;
                for (condition, cond_line, body) in branches {
                    match self.eval_expression(condition, *cond_line) {
                        Ok(value) => {
                            if value.truthy() {
                                self.run_block(body);
                                matched = true;
                                break;
                            }
                        }
                        Err(message) => {
                            self.error(*cond_line, format!("bad expression: {message}"));
                            failed = true;
                            break;
                        }
                    }
                }
                if !matched
                    && !failed
                    && let Some(body) = else_body
                {
                    self.run_block(body);
                }
                let _ = line;
            }
            Stmt::Foreach {
                var,
                list,
                body,
                line,
            } => {
                let items = match self.expand_foreach_list(list, *line) {
                    Ok(items) => items,
                    Err(message) => {
                        self.error(*line, format!("bad expression: {message}"));
                        return;
                    }
                };
                self.loop_depth += 1;
                for item in items {
                    if self.stop {
                        break;
                    }
                    if !var.is_empty() {
                        self.session.vars.insert(var.clone(), item);
                    }
                    self.run_block(body);
                    if self.break_loop {
                        self.break_loop = false;
                        break;
                    }
                    if self.continue_loop {
                        self.continue_loop = false;
                        continue;
                    }
                }
                self.loop_depth -= 1;
            }
        }
    }

    fn expand_foreach_list(&mut self, list: &str, line: usize) -> Result<Vec<String>, String> {
        let expanded = self.expand_text(list, line)?;
        let mut items = Vec::new();
        let mut words = expand_words_simple(&expanded);
        items.append(&mut words);
        Ok(items)
    }

    /// Expand variables and backticks in text outside quotes, returning plain
    /// words. Used by `foreach` lists after expression expansion.
    fn expand_text(&mut self, text: &str, line: usize) -> Result<String, String> {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '`' => {
                    let Some(close) = find_closing_backtick(&chars, i) else {
                        return Err("unterminated backtick".to_string());
                    };
                    let inner: String = chars[i + 1..close].iter().collect();
                    if inner.trim().is_empty() {
                        return Err("empty expression in backticks".to_string());
                    }
                    let value = self.eval_expression(&inner, line)?;
                    out.push_str(&value.to_display());
                    i = close + 1;
                }
                '$' => {
                    let (value, next) = self.expand_dollar(&chars, i, line)?;
                    out.push_str(&value);
                    i = next;
                }
                '\\' if i + 1 < chars.len() => {
                    out.push(chars[i + 1]);
                    i += 2;
                }
                ch => {
                    out.push(ch);
                    i += 1;
                }
            }
        }
        Ok(out)
    }

    // ---- command dispatch --------------------------------------------------

    fn exec_command(&mut self, raw: &str, line: usize) {
        self.session.last_status = 0;
        let words = match self.parse_words(raw, line) {
            Ok(words) => words,
            Err(message) => {
                self.error(line, message);
                return;
            }
        };
        if words.is_empty() {
            return;
        }
        self.report.commands += 1;
        let command = words[0].to_ascii_lowercase();
        let args = &words[1..];
        if self.verbose && command != "echo" {
            let text = raw.trim();
            self.out_line(&format!("+ {text}"));
        }
        match command.as_str() {
            "echo" | "print" => {
                let mut no_newline = false;
                let mut start = 0;
                if args.first().is_some_and(|arg| arg == "-n") {
                    no_newline = true;
                    start = 1;
                }
                let text = args[start..].join(" ");
                self.report.stdout.push_str(&text);
                if !no_newline {
                    self.report.stdout.push('\n');
                }
            }
            "set" => self.cmd_set(args, line, false),
            "setenv" => self.cmd_set(args, line, true),
            "opcd" | "opcf" | "cd" => self.cmd_opcd(args, line),
            "ls" | "opls" => self.cmd_ls(args, line),
            "opexist" => self.cmd_opexist(args, line),
            "opset" | "opparm" => self.cmd_opset(args, line),
            "faketime" | "frame" | "fcur" | "setframe" => self.cmd_frame(args, line),
            "source" => self.cmd_source(args, line),
            "exread" => self.cmd_exread(args, line),
            "exls" => {
                let names = self.session.functions();
                if !names.is_empty() {
                    let text = names.join(" ");
                    self.out_line(&text);
                }
            }
            "exit" | "quit" => self.cmd_exit(args, line),
            "break" => {
                if self.loop_depth == 0 {
                    self.error(line, "break is only valid inside foreach");
                } else {
                    self.break_loop = true;
                }
            }
            "continue" => {
                if self.loop_depth == 0 {
                    self.error(line, "continue is only valid inside foreach");
                } else {
                    self.continue_loop = true;
                }
            }
            "pwd" => {
                let cwd = self.session.cwd.clone();
                self.out_line(&cwd);
            }
            "help" => {
                self.out_line("commands: opcd ls opexist opset set setenv exread echo faketime frame source exit");
            }
            other => {
                self.error(line, format!("unknown command '{}'", words[0]));
                let _ = other;
            }
        }
    }

    fn cmd_set(&mut self, args: &[String], line: usize, env: bool) {
        let mut global_flag = false;
        let mut unset = false;
        let mut shell_format = false;
        let mut local: Vec<String> = Vec::new();
        let mut index = 0;
        while index < args.len() {
            let arg = &args[index];
            if arg.starts_with('-') && arg.len() > 1 && arg != "-" {
                let mut known = true;
                for flag in arg.chars().skip(1) {
                    match flag {
                        'g' => global_flag = true,
                        'u' => unset = true,
                        's' => shell_format = true,
                        'l' => {}
                        'p' => {}
                        _ => known = false,
                    }
                }
                if known {
                    index += 1;
                    continue;
                }
                if *arg == "--" {
                    index += 1;
                    break;
                }
            }
            break;
        }
        local.extend_from_slice(&args[index..]);
        if local.is_empty() {
            let mut names: Vec<String> = self.session.vars.keys().cloned().collect();
            names.sort();
            for name in names {
                let value = self.session.vars.get(&name).cloned().unwrap_or_default();
                if shell_format || env {
                    let escaped = value.replace('\\', "\\\\").replace('"', "\\\"");
                    self.out_line(&format!("set {name} = \"{escaped}\""));
                } else {
                    self.out_line(&format!("{name} = {value}"));
                }
            }
            return;
        }
        if unset {
            if local.len() == 1 && local[0].contains('=') {
                let name = local[0].split('=').next().unwrap_or("").trim();
                self.session.vars.remove(name);
            } else {
                for name in &local {
                    self.session.vars.remove(name.trim());
                }
            }
            return;
        }
        // `set /obj/grid rows 20` and `set /obj/grid/Rows 20` write parameters.
        if !env
            && (local[0].starts_with('/') || local[0].contains('/') || local[0].starts_with('@'))
        {
            self.cmd_opset(&local, line);
            return;
        }
        let (name, value) = if local.len() >= 3 && local[1] == "=" {
            (local[0].clone(), local[2..].join(" "))
        } else if let Some((name, value)) = local[0].split_once('=') {
            let mut joined = value.to_string();
            if local.len() > 1 {
                if !joined.is_empty() {
                    joined.push(' ');
                }
                joined.push_str(&local[1..].join(" "));
            }
            (name.to_string(), joined)
        } else if local.len() == 1 {
            // `set name` prints one variable.
            let value = self.session.lookup_var(&local[0]);
            self.out_line(&format!("{} = {value}", local[0]));
            return;
        } else {
            (local[0].clone(), local[1..].join(" "))
        };
        let name = name.trim().to_string();
        if name.is_empty() {
            self.error(line, "set needs a variable name");
            return;
        }
        let _ = global_flag;
        self.session.vars.insert(name, value);
    }

    fn cmd_opcd(&mut self, args: &[String], line: usize) {
        let target = match args.first().map(String::as_str) {
            None => "/obj".to_string(),
            Some("-") => self.session.previous_cwd.clone(),
            Some(raw) => resolve_op_path(&self.session.cwd, raw),
        };
        let nodes = self.graph.hom_context().nodes;
        if !node_exists(&nodes, &target) {
            self.error(line, format!("operator not found: {target}"));
            return;
        }
        self.session.previous_cwd = std::mem::replace(&mut self.session.cwd, target);
    }

    fn cmd_ls(&mut self, args: &[String], line: usize) {
        let mut full = false;
        let mut long = false;
        let mut target: Option<String> = None;
        for arg in args {
            if arg.starts_with('-') && arg.len() > 1 {
                for flag in arg.chars().skip(1) {
                    match flag {
                        'f' => full = true,
                        'l' => long = true,
                        'd' | 'p' | 'q' => {}
                        other => {
                            self.error(line, format!("ls: unknown option -{other}"));
                            return;
                        }
                    }
                }
            } else if target.is_none() {
                target = Some(arg.clone());
            } else {
                self.error(line, "ls: too many arguments");
                return;
            }
        }
        let path = target
            .map(|raw| resolve_op_path(&self.session.cwd, &raw))
            .unwrap_or_else(|| self.session.cwd.clone());
        let nodes = self.graph.hom_context().nodes;
        if !node_exists(&nodes, &path) {
            self.error(line, format!("operator not found: {path}"));
            return;
        }
        let entries = child_entries(&nodes, &path);
        if entries.is_empty() {
            return;
        }
        let mut lines = Vec::new();
        for (name, full_path) in entries {
            let shown = if full { full_path } else { name };
            if long {
                lines.push(format!("{shown}  (operator)"));
            } else {
                lines.push(shown);
            }
        }
        if long {
            let text = lines.join("\n");
            self.out_line(&text);
        } else {
            let text = lines.join(" ");
            self.out_line(&text);
        }
    }

    fn cmd_opexist(&mut self, args: &[String], line: usize) {
        let Some(raw) = args.first() else {
            self.error(line, "opexist needs an operator path");
            return;
        };
        let path = resolve_op_path(&self.session.cwd, raw);
        let nodes = self.graph.hom_context().nodes;
        let exists = node_exists(&nodes, &path);
        self.out_line(if exists { "1" } else { "0" });
    }

    fn cmd_frame(&mut self, args: &[String], line: usize) {
        let Some(raw) = args.first() else {
            let text = format_number(self.session.frame as f64);
            self.out_line(&text);
            return;
        };
        let value = match raw.trim().parse::<f64>() {
            Ok(value) => value,
            Err(_) => match self.eval_expression(raw, line) {
                Ok(value) => match value.as_number() {
                    Some(number) => number,
                    None => {
                        self.error(line, format!("frame needs a number, got '{raw}'"));
                        return;
                    }
                },
                Err(message) => {
                    self.error(line, format!("bad expression: {message}"));
                    return;
                }
            },
        };
        if !value.is_finite() {
            self.error(line, "frame needs a finite number");
            return;
        }
        let frame = value as f32;
        if self.session.frame.to_bits() != frame.to_bits() {
            self.report.frame_changed = true;
        }
        self.session.frame = frame;
        self.graph.set_frame(frame);
    }

    fn cmd_exit(&mut self, args: &[String], line: usize) {
        let status = if let Some(raw) = args.first() {
            match raw.trim().parse::<i32>() {
                Ok(code) => code,
                Err(_) => match self.eval_expression(raw, line) {
                    Ok(value) => value
                        .as_number()
                        .map(|number| number.round() as i32)
                        .unwrap_or(0),
                    Err(message) => {
                        self.error(line, format!("bad expression: {message}"));
                        return;
                    }
                },
            }
        } else {
            if !self.report.errors.is_empty() { 1 } else { 0 }
        };
        self.report.exit_status = Some(status);
        self.report.stopped = true;
        self.session.last_status = status;
        self.stop = true;
    }

    fn cmd_source(&mut self, args: &[String], line: usize) {
        let mut quiet = false;
        let mut verbose = false;
        let mut rest: Vec<String> = Vec::new();
        for arg in args {
            match arg.as_str() {
                "-q" => quiet = true,
                "-v" => verbose = true,
                _ => rest.push(arg.clone()),
            }
        }
        let _ = quiet;
        let Some(raw_file) = rest.first() else {
            self.error(line, "source needs a file name");
            return;
        };
        let Some(path) = self.resolve_file(raw_file) else {
            self.error(line, format!("source: could not read {raw_file}"));
            return;
        };
        let text = match read_script_file(raw_file, &path) {
            Ok(text) => text,
            Err(error) => {
                self.error(
                    line,
                    format!("source: could not read {}: {error}", path.display()),
                );
                return;
            }
        };
        let display = raw_file.clone();
        let saved = save_arg_vars(&mut self.session.vars, &display, &rest[1..]);
        let child_dir = path.parent().map(Path::to_path_buf);
        let child_verbose = self.verbose || verbose;
        let (child_report, stopped) = {
            let mut child = Exec::new(self.session, self.graph, display, child_dir);
            child.verbose = child_verbose;
            let (statements, parse_errors) = parse_script(&text, &child.filename);
            child.report.errors.extend(parse_errors);
            child.run_block(&statements);
            let stopped = child.report.stopped;
            (child.report, stopped)
        };
        restore_arg_vars(&mut self.session.vars, saved);
        self.report.stdout.push_str(&child_report.stdout);
        self.report.errors.extend(child_report.errors);
        self.report.commands += child_report.commands;
        self.report.mutations += child_report.mutations;
        if child_report.frame_changed {
            self.report.frame_changed = true;
        }
        if let Some(code) = child_report.exit_status {
            self.session.last_status = code;
            let _ = stopped;
        }
    }

    fn cmd_exread(&mut self, args: &[String], line: usize) {
        let mut verbose = self.verbose;
        let mut files = Vec::new();
        for arg in args {
            match arg.as_str() {
                "-v" => verbose = true,
                "-q" => {}
                other => files.push(other.to_string()),
            }
        }
        if files.is_empty() {
            self.error(line, "exread needs a file name");
            return;
        }
        let mut loaded_total = 0usize;
        for raw_file in files {
            let Some(path) = self.resolve_file(&raw_file) else {
                self.error(line, format!("exread: could not read {raw_file}"));
                continue;
            };
            let text = match read_script_file(&raw_file, &path) {
                Ok(text) => text,
                Err(error) => {
                    self.error(
                        line,
                        format!("exread: could not read {}: {error}", path.display()),
                    );
                    continue;
                }
            };
            let mut loaded = 0usize;
            for (index, physical) in text.lines().enumerate() {
                let number = index + 1;
                let cleaned = strip_comment(physical).trim();
                if cleaned.is_empty() {
                    continue;
                }
                match parse_function_line(cleaned) {
                    Ok((name, function)) => {
                        if verbose {
                            self.out_line(&format!("defining function {name}"));
                        }
                        self.session.funcs.insert(name, function);
                        loaded += 1;
                    }
                    Err(message) => {
                        self.error_at(&raw_file, number, format!("exread: {message}"));
                    }
                }
            }
            loaded_total += loaded;
        }
        if verbose && loaded_total == 0 {
            self.out_line("exread: no functions loaded");
        }
    }

    fn resolve_file(&self, raw: &str) -> Option<PathBuf> {
        let path = Path::new(raw);
        if path.is_absolute() {
            return Some(path.to_path_buf());
        }
        if embedded_example(raw) {
            return Some(path.to_path_buf());
        }
        let mut candidates = Vec::new();
        if let Some(base) = &self.base_dir {
            candidates.push(base.join(path));
        }
        candidates.push(path.to_path_buf());
        if !self.session.hip.is_empty() {
            candidates.push(Path::new(&self.session.hip).join(path));
        }
        candidates.into_iter().find(|candidate| candidate.is_file())
    }

    fn cmd_opset(&mut self, args: &[String], line: usize) {
        let mut tokens: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut index = 0;
        while index < tokens.len() {
            match tokens[index] {
                "-q" | "-p" | "-a" | "-l" | "--" => index += 1,
                _ => break,
            }
        }
        tokens.drain(..index);
        let resolved_first = tokens
            .first()
            .map(|raw| resolve_op_path(&self.session.cwd, raw));
        let first_is_operator = {
            let nodes = self.graph.hom_context().nodes;
            resolved_first
                .as_deref()
                .is_some_and(|path| node_snapshot(&nodes, path).is_some())
        };
        let (node_raw, parm, value) = match tokens.as_slice() {
            [node, parm, values @ ..] if !values.is_empty() && first_is_operator => {
                (node.to_string(), parm.to_string(), values.join(" "))
            }
            [path, values @ ..] if !values.is_empty() => match path.rsplit_once('/') {
                Some((prefix, parm)) if !prefix.is_empty() && !parm.is_empty() => {
                    (prefix.to_string(), parm.to_string(), values.join(" "))
                }
                _ => {
                    self.error(line, "opset needs <operator> <parameter> <value>");
                    return;
                }
            },
            _ => {
                self.error(line, "opset needs <operator> <parameter> <value>");
                return;
            }
        };
        let path = resolve_op_path(&self.session.cwd, &node_raw);
        let nodes = self.graph.hom_context().nodes;
        let Some(snapshot) = node_snapshot(&nodes, &path) else {
            self.error(line, format!("operator not found: {node_raw}"));
            return;
        };
        let Some((label, existing)) = find_param(snapshot, &parm) else {
            self.error(line, format!("operator {path} has no parameter '{parm}'"));
            return;
        };
        let label = label.to_string();
        let converted = match existing {
            ParamValue::Bool(_) => match parse_bool(&value) {
                Ok(value) => ParamValue::Bool(value),
                Err(message) => {
                    self.error(line, format!("opset {path} {parm}: {message}"));
                    return;
                }
            },
            ParamValue::Int(_) => {
                let cleaned = value.trim();
                let number = cleaned
                    .parse::<i64>()
                    .ok()
                    .or_else(|| {
                        cleaned
                            .parse::<f64>()
                            .ok()
                            .map(|number| number.round() as i64)
                    })
                    .or_else(|| {
                        self.eval_expression(cleaned, line)
                            .ok()
                            .and_then(|value| value.as_number())
                            .map(|number| number.round() as i64)
                    });
                match number {
                    Some(number) => ParamValue::Int(number),
                    None => {
                        self.error(
                            line,
                            format!("opset {path} {parm}: expected an integer, got '{value}'"),
                        );
                        return;
                    }
                }
            }
            ParamValue::Float(_) => {
                let cleaned = value.trim();
                let number = cleaned.parse::<f64>().ok().or_else(|| {
                    self.eval_expression(cleaned, line)
                        .ok()
                        .and_then(|value| value.as_number())
                });
                match number {
                    Some(number) => ParamValue::Float(number),
                    None => {
                        self.error(
                            line,
                            format!("opset {path} {parm}: expected a number, got '{value}'"),
                        );
                        return;
                    }
                }
            }
            ParamValue::Vec3(_) => match parse_vec3(&value) {
                Ok(values) => ParamValue::Vec3(values),
                Err(message) => {
                    self.error(line, format!("opset {path} {parm}: {message}"));
                    return;
                }
            },
            ParamValue::Text(_) => ParamValue::Text(value),
        };
        let changed = self.graph.panel_set_parameter(&path, &label, &converted);
        if changed {
            self.report.mutations += 1;
        }
        // Re-cook the graph so the viewport and downstream nodes see the new
        // value, like Houdini's opparm.
        let _ = self.graph.evaluate();
    }

    // ---- words and variables -----------------------------------------------

    /// Split a command line into words, expanding `$VAR` and `` `expr` `` in
    /// unquoted text and double quotes. Single quotes stay literal.
    fn parse_words(&mut self, raw: &str, line: usize) -> Result<Vec<String>, String> {
        let chars: Vec<char> = raw.chars().collect();
        let mut words = Vec::new();
        let mut current = String::new();
        let mut has_word = false;
        let mut i = 0;
        while i < chars.len() {
            let ch = chars[i];
            if ch.is_whitespace() {
                if has_word {
                    words.push(std::mem::take(&mut current));
                    has_word = false;
                }
                i += 1;
                continue;
            }
            has_word = true;
            match ch {
                '\'' => {
                    i += 1;
                    let mut closed = false;
                    while i < chars.len() {
                        if chars[i] == '\'' {
                            closed = true;
                            i += 1;
                            break;
                        }
                        current.push(chars[i]);
                        i += 1;
                    }
                    if !closed {
                        return Err("unterminated single quote".to_string());
                    }
                }
                '"' => {
                    i += 1;
                    let mut closed = false;
                    while i < chars.len() {
                        let inner = chars[i];
                        if inner == '"' {
                            closed = true;
                            i += 1;
                            break;
                        }
                        if inner == '\\' && i + 1 < chars.len() {
                            current.push(chars[i + 1]);
                            i += 2;
                            continue;
                        }
                        if inner == '`' {
                            let Some(close) = find_closing_backtick(&chars, i) else {
                                return Err("unterminated backtick".to_string());
                            };
                            let expression: String = chars[i + 1..close].iter().collect();
                            if expression.trim().is_empty() {
                                return Err("empty expression in backticks".to_string());
                            }
                            let value = self.eval_expression(&expression, line)?;
                            current.push_str(&value.to_display());
                            i = close + 1;
                            continue;
                        }
                        if inner == '$' {
                            let (value, next) = self.expand_dollar(&chars, i, line)?;
                            current.push_str(&value);
                            i = next;
                            continue;
                        }
                        current.push(inner);
                        i += 1;
                    }
                    if !closed {
                        return Err("unterminated double quote".to_string());
                    }
                }
                '`' => {
                    let Some(close) = find_closing_backtick(&chars, i) else {
                        return Err("unterminated backtick".to_string());
                    };
                    let expression: String = chars[i + 1..close].iter().collect();
                    if expression.trim().is_empty() {
                        return Err("empty expression in backticks".to_string());
                    }
                    let value = self.eval_expression(&expression, line)?;
                    current.push_str(&value.to_display());
                    i = close + 1;
                }
                '$' => {
                    let (value, next) = self.expand_dollar(&chars, i, line)?;
                    current.push_str(&value);
                    i = next;
                }
                '\\' if i + 1 < chars.len() => {
                    current.push(chars[i + 1]);
                    i += 2;
                }
                _ => {
                    current.push(ch);
                    i += 1;
                }
            }
        }
        if has_word {
            words.push(current);
        }
        Ok(words)
    }

    /// Expand a `$` reference at `at`. Returns the replacement and the index
    /// just past the reference.
    fn expand_dollar(
        &mut self,
        chars: &[char],
        at: usize,
        line: usize,
    ) -> Result<(String, usize), String> {
        if at + 1 >= chars.len() {
            return Ok(("$".to_string(), at + 1));
        }
        if chars[at + 1] == '{' {
            let mut depth = 1usize;
            let mut j = at + 2;
            while j < chars.len() && depth > 0 {
                if chars[j] == '{' {
                    depth += 1;
                } else if chars[j] == '}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                j += 1;
            }
            if j >= chars.len() {
                return Err("unterminated ${...}".to_string());
            }
            let inner: String = chars[at + 2..j].iter().collect();
            let inner = self.expand_inline_vars(&inner, line)?;
            let (name, modifiers) = match inner.find(':') {
                Some(index) => (&inner[..index], &inner[index..]),
                None => (inner.as_str(), ""),
            };
            let value = self.session.lookup_var(name.trim());
            return Ok((apply_modifiers(&value, modifiers), j + 1));
        }
        let next = chars[at + 1];
        if !(next.is_ascii_alphabetic() || next == '_') {
            return Ok(("$".to_string(), at + 1));
        }
        let start = at + 1;
        let mut end = start;
        while end < chars.len() && (chars[end].is_ascii_alphanumeric() || chars[end] == '_') {
            end += 1;
        }
        let rest: String = chars[start..end].iter().collect();
        // `$F4`, `$FF3`: the trailing digits are a zero-pad width.
        for prefix in ["FF", "F"] {
            if let Some(tail) = rest.strip_prefix(prefix)
                && !tail.is_empty()
                && tail.chars().all(|ch| ch.is_ascii_digit())
            {
                let width = tail.parse::<usize>().unwrap_or(0).min(32);
                let value = self.session.lookup_var(prefix);
                return Ok((pad_number(&value, width), end));
            }
        }
        Ok((self.session.lookup_var(&rest), end))
    }

    fn expand_inline_vars(&mut self, text: &str, line: usize) -> Result<String, String> {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '$' {
                let (value, next) = self.expand_dollar(&chars, i, line)?;
                out.push_str(&value);
                i = next;
            } else {
                out.push(chars[i]);
                i += 1;
            }
        }
        Ok(out)
    }

    // ---- expression evaluation ---------------------------------------------

    fn eval_expression(&mut self, raw: &str, line: usize) -> Result<Value, String> {
        if self.expr_depth >= MAX_EXPR_DEPTH {
            return Err("expression recursion too deep".to_string());
        }
        self.expr_depth += 1;
        let result = self.eval_expression_inner(raw, line);
        self.expr_depth -= 1;
        result
    }

    fn eval_expression_inner(&mut self, raw: &str, line: usize) -> Result<Value, String> {
        let expanded = self.expand_backticks_in_expr(raw, line)?;
        let tokens = lex_expr(&expanded)?;
        let parser = ExprParser {
            toks: tokens,
            pos: 0,
        };
        let expr = parser.parse()?;
        self.eval_expr(&expr, line)
    }

    fn expand_backticks_in_expr(&mut self, raw: &str, line: usize) -> Result<String, String> {
        let chars: Vec<char> = raw.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        let mut in_single = false;
        let mut in_double = false;
        while i < chars.len() {
            let ch = chars[i];
            if ch == '\\' && !in_single && i + 1 < chars.len() {
                out.push(ch);
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if ch == '\'' && !in_double {
                in_single = !in_single;
                out.push(ch);
                i += 1;
                continue;
            }
            if ch == '"' && !in_single {
                in_double = !in_double;
                out.push(ch);
                i += 1;
                continue;
            }
            if ch == '`' && !in_single {
                let Some(close) = find_closing_backtick(&chars, i) else {
                    return Err("unterminated backtick".to_string());
                };
                let inner: String = chars[i + 1..close].iter().collect();
                if inner.trim().is_empty() {
                    return Err("empty expression in backticks".to_string());
                }
                let value = self.eval_expression(&inner, line)?;
                let mut text = value.to_display();
                if in_double {
                    text = text.replace('\\', "\\\\").replace('"', "\\\"");
                }
                out.push_str(&text);
                i = close + 1;
                continue;
            }
            out.push(ch);
            i += 1;
        }
        Ok(out)
    }

    fn interpolate_string(&mut self, raw: &str, line: usize) -> Result<String, String> {
        self.expand_inline_vars(raw, line)
    }

    fn eval_expr(&mut self, expr: &Expr, line: usize) -> Result<Value, String> {
        match expr {
            Expr::Num(number) => Ok(Value::Num(*number)),
            Expr::Str(text, expand) => {
                if *expand {
                    Ok(Value::Str(self.interpolate_string(text, line)?))
                } else {
                    Ok(Value::Str(text.clone()))
                }
            }
            Expr::Var(name) => Ok(Value::Str(self.lookup_expr_var(name))),
            Expr::Ident(name) => match name.to_ascii_lowercase().as_str() {
                "true" => Ok(Value::Num(1.0)),
                "false" => Ok(Value::Num(0.0)),
                "pi" => Ok(Value::Num(std::f64::consts::PI)),
                "e" => Ok(Value::Num(std::f64::consts::E)),
                _ => {
                    if let Some(value) = self.session.vars.get(name) {
                        Ok(Value::Str(value.clone()))
                    } else {
                        Err(format!("unknown identifier '{name}'"))
                    }
                }
            },
            Expr::Unary(op, inner) => {
                let value = self.eval_expr(inner, line)?;
                match op.as_str() {
                    "!" => Ok(Value::Num(if value.truthy() { 0.0 } else { 1.0 })),
                    "-" => match value.as_number() {
                        Some(number) => Ok(Value::Num(-number)),
                        None => Err(format!("expected a number, got '{}'", value.to_display())),
                    },
                    "+" => match value.as_number() {
                        Some(number) => Ok(Value::Num(number)),
                        None => Err(format!("expected a number, got '{}'", value.to_display())),
                    },
                    _ => Err(format!("unknown unary operator '{op}'")),
                }
            }
            Expr::Binary(op, left, right) => {
                if op == "&&" {
                    let left = self.eval_expr(left, line)?;
                    if !left.truthy() {
                        return Ok(Value::Num(0.0));
                    }
                    let right = self.eval_expr(right, line)?;
                    return Ok(Value::Num(if right.truthy() { 1.0 } else { 0.0 }));
                }
                if op == "||" {
                    let left = self.eval_expr(left, line)?;
                    if left.truthy() {
                        return Ok(Value::Num(1.0));
                    }
                    let right = self.eval_expr(right, line)?;
                    return Ok(Value::Num(if right.truthy() { 1.0 } else { 0.0 }));
                }
                let left = self.eval_expr(left, line)?;
                let right = self.eval_expr(right, line)?;
                self.eval_binary(op, left, right)
            }
            Expr::Ternary(condition, then, otherwise) => {
                let condition = self.eval_expr(condition, line)?;
                if condition.truthy() {
                    self.eval_expr(then, line)
                } else {
                    self.eval_expr(otherwise, line)
                }
            }
            Expr::Call(name, args) => {
                let mut values = Vec::new();
                for arg in args {
                    values.push(self.eval_expr(arg, line)?);
                }
                self.call_function(name, values, line)
            }
        }
    }

    fn lookup_expr_var(&mut self, name: &str) -> String {
        let expanded = if name.contains('$') {
            self.expand_inline_vars(name, 0)
                .unwrap_or_else(|_| name.to_string())
        } else {
            name.to_string()
        };
        let (base, modifiers) = match expanded.find(':') {
            Some(index) => (&expanded[..index], &expanded[index..]),
            None => (expanded.as_str(), ""),
        };
        let value = self.session.lookup_var(base.trim());
        apply_modifiers(&value, modifiers)
    }

    fn eval_binary(&self, op: &str, left: Value, right: Value) -> Result<Value, String> {
        match op {
            "+" | "-" | "*" | "/" | "%" | "**" => {
                let a = left
                    .as_number()
                    .ok_or_else(|| format!("expected a number, got '{}'", left.to_display()))?;
                let b = right
                    .as_number()
                    .ok_or_else(|| format!("expected a number, got '{}'", right.to_display()))?;
                let result = match op {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => {
                        if b == 0.0 {
                            return Err("division by zero".to_string());
                        }
                        a / b
                    }
                    "%" => {
                        if b == 0.0 {
                            return Err("division by zero".to_string());
                        }
                        a % b
                    }
                    "**" => a.powf(b),
                    _ => unreachable!(),
                };
                Ok(Value::Num(result))
            }
            "==" | "!=" | "<" | "<=" | ">" | ">=" => {
                let result = match (op, left.as_number(), right.as_number()) {
                    ("==", Some(a), Some(b)) => a == b,
                    ("!=", Some(a), Some(b)) => a != b,
                    ("<", Some(a), Some(b)) => a < b,
                    ("<=", Some(a), Some(b)) => a <= b,
                    (">", Some(a), Some(b)) => a > b,
                    (">=", Some(a), Some(b)) => a >= b,
                    _ => {
                        let a = left.to_display();
                        let b = right.to_display();
                        match op {
                            "==" => a == b,
                            "!=" => a != b,
                            "<" => a < b,
                            "<=" => a <= b,
                            ">" => a > b,
                            ">=" => a >= b,
                            _ => false,
                        }
                    }
                };
                Ok(Value::Num(if result { 1.0 } else { 0.0 }))
            }
            _ => Err(format!("unknown operator '{op}'")),
        }
    }

    fn call_function(
        &mut self,
        name: &str,
        args: Vec<Value>,
        line: usize,
    ) -> Result<Value, String> {
        if let Some(prefix) = name.strip_prefix("__ident_") {
            return Err(format!("unknown identifier '{prefix}'"));
        }
        let lower = name.to_ascii_lowercase();
        if let Some(function) = self
            .session
            .funcs
            .get(name)
            .cloned()
            .or_else(|| self.session.funcs.get(&lower).cloned())
        {
            if args.len() != function.params.len() {
                return Err(format!(
                    "{name} expects {} argument(s), got {}",
                    function.params.len(),
                    args.len()
                ));
            }
            let mut saved = Vec::new();
            for (param, value) in function.params.iter().zip(args.iter()) {
                let previous = self.session.vars.insert(param.clone(), value.to_display());
                saved.push((param.clone(), previous));
            }
            let result = self.eval_expression(&function.body, line);
            for (param, previous) in saved.into_iter().rev() {
                match previous {
                    Some(value) => {
                        self.session.vars.insert(param, value);
                    }
                    None => {
                        self.session.vars.remove(&param);
                    }
                }
            }
            return result;
        }
        let number = |index: usize, args: &[Value]| -> Result<f64, String> {
            args.get(index)
                .ok_or_else(|| format!("{name}: missing argument {}", index + 1))?
                .as_number()
                .ok_or_else(|| format!("{name}: argument {} is not a number", index + 1))
        };
        let text_arg = |index: usize, args: &[Value]| -> Result<String, String> {
            args.get(index)
                .map(Value::to_display)
                .ok_or_else(|| format!("{name}: missing argument {}", index + 1))
        };
        match lower.as_str() {
            "ch" | "chf" | "chi" => {
                let raw = text_arg(0, &args)?;
                let fallback = if args.len() > 1 {
                    Some(number(1, &args)?)
                } else {
                    None
                };
                let (node_path, parm) = if let Some((prefix, parm)) = raw.rsplit_once('/') {
                    (resolve_op_path(&self.session.cwd, prefix), parm.to_string())
                } else {
                    (self.session.cwd.clone(), raw.clone())
                };
                let nodes = self.graph.hom_context().nodes;
                let value = node_snapshot(&nodes, &node_path)
                    .and_then(|node| find_param(node, &parm))
                    .map(|(_, value)| match value {
                        ParamValue::Float(number) => Value::Num(*number),
                        ParamValue::Int(number) => Value::Num(*number as f64),
                        ParamValue::Bool(flag) => Value::Num(if *flag { 1.0 } else { 0.0 }),
                        ParamValue::Text(text) => Value::Str(text.clone()),
                        ParamValue::Vec3(values) => Value::Str(
                            values
                                .iter()
                                .map(|value| format_number(*value as f64))
                                .collect::<Vec<_>>()
                                .join(" "),
                        ),
                    });
                let value = match value {
                    Some(value) => value,
                    None => match fallback {
                        Some(value) => Value::Num(value),
                        None => {
                            return Err(format!("ch: unknown parameter '{raw}' on {node_path}"));
                        }
                    },
                };
                if lower == "chi" {
                    Ok(Value::Num(value.as_number().unwrap_or(0.0).round()))
                } else {
                    Ok(value)
                }
            }
            "opexist" => {
                let raw = text_arg(0, &args)?;
                let path = resolve_op_path(&self.session.cwd, &raw);
                let nodes = self.graph.hom_context().nodes;
                Ok(Value::Num(if node_exists(&nodes, &path) {
                    1.0
                } else {
                    0.0
                }))
            }
            "opfullpath" => {
                let raw = text_arg(0, &args)?;
                Ok(Value::Str(resolve_op_path(&self.session.cwd, &raw)))
            }
            "opdigits" => {
                let raw = text_arg(0, &args)?;
                let digits: String = raw
                    .chars()
                    .rev()
                    .take_while(|ch| ch.is_ascii_digit())
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                Ok(Value::Num(digits.parse::<f64>().unwrap_or(0.0)))
            }
            "run" | "execute" => {
                let command = args
                    .iter()
                    .map(Value::to_display)
                    .collect::<Vec<_>>()
                    .join(" ");
                let (child_report, _) = {
                    let mut child = Exec::new(
                        self.session,
                        self.graph,
                        "<run>".to_string(),
                        self.base_dir.clone(),
                    );
                    let (statements, parse_errors) = parse_script(&command, "<run>");
                    child.report.errors.extend(parse_errors);
                    child.run_block(&statements);
                    (child.report, ())
                };
                self.report.errors.extend(child_report.errors);
                if child_report.frame_changed {
                    self.report.frame_changed = true;
                }
                self.report.mutations += child_report.mutations;
                Ok(Value::Str(
                    child_report.stdout.trim_end_matches('\n').to_string(),
                ))
            }
            "if" => {
                if args.len() != 3 {
                    return Err("if() expects 3 arguments".to_string());
                }
                Ok(if args[0].truthy() {
                    args[1].clone()
                } else {
                    args[2].clone()
                })
            }
            "abs" => Ok(Value::Num(number(0, &args)?.abs())),
            "ceil" => Ok(Value::Num(number(0, &args)?.ceil())),
            "floor" => Ok(Value::Num(number(0, &args)?.floor())),
            "round" => Ok(Value::Num(number(0, &args)?.round())),
            "int" => Ok(Value::Num(number(0, &args)?.trunc())),
            "float" => Ok(Value::Num(number(0, &args)?)),
            "frac" => Ok(Value::Num(number(0, &args)?.fract())),
            "sqrt" => Ok(Value::Num(number(0, &args)?.sqrt())),
            "exp" => Ok(Value::Num(number(0, &args)?.exp())),
            "log" => Ok(Value::Num(number(0, &args)?.ln())),
            "log10" => Ok(Value::Num(number(0, &args)?.log10())),
            "sin" => Ok(Value::Num(number(0, &args)?.sin())),
            "cos" => Ok(Value::Num(number(0, &args)?.cos())),
            "tan" => Ok(Value::Num(number(0, &args)?.tan())),
            "asin" => Ok(Value::Num(number(0, &args)?.asin())),
            "acos" => Ok(Value::Num(number(0, &args)?.acos())),
            "atan" => Ok(Value::Num(number(0, &args)?.atan())),
            "atan2" => Ok(Value::Num(number(0, &args)?.atan2(number(1, &args)?))),
            "pow" => Ok(Value::Num(number(0, &args)?.powf(number(1, &args)?))),
            "min" => Ok(Value::Num(number(0, &args)?.min(number(1, &args)?))),
            "max" => Ok(Value::Num(number(0, &args)?.max(number(1, &args)?))),
            "clamp" => {
                let value = number(0, &args)?;
                let low = number(1, &args)?;
                let high = number(2, &args)?;
                Ok(Value::Num(value.clamp(low.min(high), low.max(high))))
            }
            "fit" => {
                let value = number(0, &args)?;
                let old_min = number(1, &args)?;
                let old_max = number(2, &args)?;
                let new_min = number(3, &args)?;
                let new_max = number(4, &args)?;
                if old_max == old_min {
                    Ok(Value::Num(new_min))
                } else {
                    let t = (value - old_min) / (old_max - old_min);
                    Ok(Value::Num(new_min + t * (new_max - new_min)))
                }
            }
            "fit01" => {
                let value = number(0, &args)?;
                let new_min = number(1, &args)?;
                let new_max = number(2, &args)?;
                Ok(Value::Num(new_min + value * (new_max - new_min)))
            }
            "len" | "strlen" => Ok(Value::Num(text_arg(0, &args)?.chars().count() as f64)),
            "toupper" => Ok(Value::Str(text_arg(0, &args)?.to_uppercase())),
            "tolower" => Ok(Value::Str(text_arg(0, &args)?.to_lowercase())),
            "strip" => Ok(Value::Str(text_arg(0, &args)?.trim().to_string())),
            "itoa" => Ok(Value::Str(format_number(number(0, &args)?.round()))),
            "atof" => Ok(Value::Num(
                text_arg(0, &args)?.trim().parse::<f64>().unwrap_or(0.0),
            )),
            "atoi" => Ok(Value::Num(
                text_arg(0, &args)?
                    .trim()
                    .parse::<f64>()
                    .map(|number| number.trunc())
                    .unwrap_or(0.0),
            )),
            "substr" => {
                let text = text_arg(0, &args)?;
                let start = number(1, &args)?.max(0.0) as usize;
                let chars: Vec<char> = text.chars().collect();
                let result = if args.len() > 2 {
                    let length = number(2, &args)?.max(0.0) as usize;
                    chars.into_iter().skip(start).take(length).collect()
                } else {
                    chars.into_iter().skip(start).collect()
                };
                Ok(Value::Str(result))
            }
            "sprintf" => {
                let format = text_arg(0, &args)?;
                let mut out = String::new();
                let mut args_iter = args.iter().skip(1);
                let chars: Vec<char> = format.chars().collect();
                let mut i = 0;
                while i < chars.len() {
                    if chars[i] == '%' && i + 1 < chars.len() {
                        let mut j = i + 1;
                        while j < chars.len() && !chars[j].is_ascii_alphabetic() && chars[j] != '%'
                        {
                            j += 1;
                        }
                        if j < chars.len() {
                            match chars[j] {
                                '%' => out.push('%'),
                                'd' | 'i' => {
                                    let value =
                                        args_iter.next().and_then(Value::as_number).unwrap_or(0.0);
                                    out.push_str(&format_number(value.round()));
                                }
                                'f' | 'g' => {
                                    let value =
                                        args_iter.next().and_then(Value::as_number).unwrap_or(0.0);
                                    out.push_str(&format_number(value));
                                }
                                's' => {
                                    let value =
                                        args_iter.next().map(Value::to_display).unwrap_or_default();
                                    out.push_str(&value);
                                }
                                _ => out.push(chars[j]),
                            }
                            i = j + 1;
                            continue;
                        }
                    }
                    out.push(chars[i]);
                    i += 1;
                }
                Ok(Value::Str(out))
            }
            "rand" => {
                let seed = number(0, &args)?;
                let value = (seed * 12.9898 + 78.233).sin() * 43758.5453;
                Ok(Value::Num(value - value.floor()))
            }
            _ => Err(format!("unknown function '{name}'")),
        }
    }
}

fn save_arg_vars(
    vars: &mut BTreeMap<String, String>,
    filename: &str,
    args: &[String],
) -> Vec<(String, Option<String>)> {
    let mut saved = Vec::new();
    for (key, _) in vars.iter() {
        if key == "argc" || key.starts_with("arg") && key[3..].chars().all(|ch| ch.is_ascii_digit())
        {
            saved.push((key.clone(), None));
        }
    }
    let previous: Vec<(String, String)> = saved
        .iter()
        .filter_map(|(key, _)| vars.get(key).map(|value| (key.clone(), value.clone())))
        .collect();
    for (key, value) in previous {
        if let Some(slot) = saved.iter_mut().find(|(name, _)| *name == key) {
            slot.1 = Some(value);
        }
    }
    vars.retain(|key, _| {
        !(key == "argc" || key.starts_with("arg") && key[3..].chars().all(|ch| ch.is_ascii_digit()))
    });
    vars.insert("arg0".to_string(), filename.to_string());
    for (index, arg) in args.iter().enumerate() {
        vars.insert(format!("arg{}", index + 1), arg.clone());
    }
    vars.insert("argc".to_string(), args.len().to_string());
    saved
}

fn restore_arg_vars(vars: &mut BTreeMap<String, String>, saved: Vec<(String, Option<String>)>) {
    vars.retain(|key, _| {
        !(key == "argc" || key.starts_with("arg") && key[3..].chars().all(|ch| ch.is_ascii_digit()))
    });
    for (key, value) in saved {
        if let Some(value) = value {
            vars.insert(key, value);
        }
    }
}

fn find_closing_backtick(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            i += 2;
            continue;
        }
        if chars[i] == '`' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn expand_words_simple(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut has_word = false;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            if has_word {
                words.push(std::mem::take(&mut current));
                has_word = false;
            }
            i += 1;
            continue;
        }
        has_word = true;
        if ch == '"' || ch == '\'' {
            let quote = ch;
            i += 1;
            while i < chars.len() && chars[i] != quote {
                current.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
        } else {
            current.push(ch);
            i += 1;
        }
    }
    if has_word {
        words.push(current);
    }
    words
}

fn pad_number(value: &str, width: usize) -> String {
    let (integer, fraction) = match value.split_once('.') {
        Some((integer, fraction)) => (integer, Some(fraction)),
        None => (value, None),
    };
    let sign = if integer.starts_with('-') { "-" } else { "" };
    let digits = integer.trim_start_matches('-');
    let padded = if digits.len() < width {
        format!("{sign}{}{digits}", "0".repeat(width - digits.len()))
    } else {
        integer.to_string()
    };
    match fraction {
        Some(fraction) => format!("{padded}.{fraction}"),
        None => padded,
    }
}

/// Apply `${name:modifier}` suffixes: `u`, `l`, `t`, `h`, `e`, `r` and
/// `s<delim>from<delim>to<delim>`. Unknown modifiers leave the value as is.
fn apply_modifiers(value: &str, modifiers: &str) -> String {
    let chars: Vec<char> = modifiers.chars().collect();
    let mut result = value.to_string();
    let mut per_word = false;
    let mut i = 0;
    let apply_one = |input: &str, code: char, extra: Option<&str>| -> String {
        match code {
            'u' => input.to_uppercase(),
            'l' => input.to_lowercase(),
            't' => input
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(input)
                .to_string(),
            'h' => match input.rfind(['/', '\\']) {
                Some(index) if index > 0 => input[..index].to_string(),
                Some(_) => "/".to_string(),
                None => ".".to_string(),
            },
            'e' => input
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(input)
                .rsplit_once('.')
                .map(|(_, extension)| extension.to_string())
                .unwrap_or_default(),
            'r' => {
                let tail = input.rsplit(['/', '\\']).next().unwrap_or(input);
                let root = match tail.rsplit_once('.') {
                    Some((root, _)) if !root.is_empty() => root,
                    _ => tail,
                };
                let dir_len = input.len() - tail.len();
                format!("{}{root}", &input[..dir_len])
            }
            's' => {
                if let Some(spec) = extra {
                    let parts: Vec<&str> = spec.split('/').collect();
                    if parts.len() >= 2 {
                        input.replacen(parts[0], parts[1], 1)
                    } else {
                        input.to_string()
                    }
                } else {
                    input.to_string()
                }
            }
            _ => input.to_string(),
        }
    };
    while i < chars.len() {
        let code = chars[i];
        if code == ':' {
            i += 1;
            continue;
        }
        if code == 'g' || code == 'a' {
            per_word = true;
            i += 1;
            continue;
        }
        if code == 's' {
            i += 1;
            let Some(&delim) = chars.get(i) else {
                break;
            };
            i += 1;
            let mut parts = Vec::new();
            let mut current = String::new();
            while i < chars.len() {
                if chars[i] == delim && parts.len() < 2 {
                    parts.push(std::mem::take(&mut current));
                    i += 1;
                } else {
                    current.push(chars[i]);
                    i += 1;
                }
            }
            parts.push(current);
            if parts.len() >= 2 {
                let spec = format!("{}/{}", parts[0], parts[1]);
                if per_word {
                    result = result
                        .split_whitespace()
                        .map(|word| apply_one(word, 's', Some(&spec)))
                        .collect::<Vec<_>>()
                        .join(" ");
                } else {
                    result = apply_one(&result, 's', Some(&spec));
                }
            }
            per_word = false;
            continue;
        }
        if per_word {
            result = result
                .split_whitespace()
                .map(|word| apply_one(word, code, None))
                .collect::<Vec<_>>()
                .join(" ");
            per_word = false;
        } else {
            result = apply_one(&result, code, None);
        }
        i += 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::nodes::NodeKind;

    fn add_named(graph: &mut Graph, name: &str, kind: NodeKind) -> crate::graph::NodeId {
        let id = graph.add_node(kind, [0.0, 0.0]);
        if let Some(node) = graph.node_mut(id) {
            node.title = name.to_string();
        }
        id
    }

    fn run(graph: &mut Graph, source: &str) -> (HscriptSession, RunReport) {
        let mut session = HscriptSession::new();
        let report = session.run(graph, source, "test.hscript");
        (session, report)
    }

    #[test]
    fn echo_expands_variables_and_backticks() {
        let mut graph = Graph::new();
        let (_, report) = run(
            &mut graph,
            "set name = world\nset n = `2 + 3 * 4`\necho \"hello $name\"\necho `$n` and $n\n",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.stdout, "hello world\n14 and 14\n");
    }

    #[test]
    fn single_quotes_stay_literal() {
        let mut graph = Graph::new();
        let (_, report) = run(&mut graph, "set x = 7\necho '$x `1+1`'\n");
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.stdout, "$x `1+1`\n");
    }

    #[test]
    fn comments_and_semicolons_and_echo_n() {
        let mut graph = Graph::new();
        let (_, report) = run(
            &mut graph,
            "# a comment\necho -n one; echo two # trailing\necho '# not a comment'\n",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.stdout, "onetwo\n# not a comment\n");
    }

    #[test]
    fn arithmetic_and_functions_in_expressions() {
        let mut graph = Graph::new();
        let (_, report) = run(
            &mut graph,
            "echo `(2 + 3) * 4`\necho `10 / 4`\necho `min(3, 8) + max(1, 2)`\necho `if(1, \"yes\", \"no\")`\necho `\"a\" == \"a\" && 2 >= 2`\n",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.stdout, "20\n2.5\n5\nyes\n1\n");
    }

    #[test]
    fn if_else_and_nested_blocks() {
        let mut graph = Graph::new();
        let source = "set x = 2\nif ($x == 1) then\n  echo one\nelse if ($x == 2) then\n  echo two\n  if (1) then\n    echo nested\n  endif\nelse\n  echo other\nendif\n";
        let (_, report) = run(&mut graph, source);
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.stdout, "two\nnested\n");
    }

    #[test]
    fn single_line_if_and_foreach() {
        let mut graph = Graph::new();
        let (_, report) = run(
            &mut graph,
            "if (2 > 1) echo yes\nforeach n (one two three) echo item:$n\n",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.stdout, "yes\nitem:one\nitem:two\nitem:three\n");
    }

    #[test]
    fn foreach_block_with_computed_list_and_break() {
        let mut graph = Graph::new();
        let source = "set list = 1 2 3 4\nforeach i ($list)\n  echo seen:$i\n  if ($i == \"2\") then\n    break\n  endif\nend\nforeach i (a b c d)\n  if ($i == \"c\") then\n    break\n  endif\n  echo $i\nend\necho done $i\n";
        let (_, report) = run(&mut graph, source);
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.stdout, "seen:1\nseen:2\na\nb\ndone c\n");
    }

    #[test]
    fn unknown_command_and_bad_expression_are_line_numbered() {
        let mut graph = Graph::new();
        let (_, report) = run(
            &mut graph,
            "echo first\nbogus thing\necho `1 / 0`\necho last\n",
        );
        assert_eq!(report.stdout, "first\nlast\n");
        assert_eq!(report.errors.len(), 2);
        assert_eq!(report.errors[0].line, 2);
        assert!(report.errors[0].message.contains("unknown command"));
        assert_eq!(report.errors[1].line, 3);
        assert!(report.errors[1].message.contains("division by zero"));
        assert_eq!(report.exit_code(), 1);
    }

    #[test]
    fn missing_endif_is_an_error() {
        let mut graph = Graph::new();
        let (_, report) = run(&mut graph, "if (1) then\n  echo ok\n");
        assert_eq!(report.errors.len(), 1);
        assert_eq!(report.errors[0].line, 1);
        assert!(report.errors[0].message.contains("missing endif"));
    }

    #[test]
    fn exit_stops_the_script_with_its_code() {
        let mut graph = Graph::new();
        let (_, report) = run(
            &mut graph,
            "echo before\nforeach x (a b c)\n  if ($x == \"b\") then\n    exit 3\n  endif\n  echo $x\nend\necho after\n",
        );
        assert_eq!(report.stdout, "before\na\n");
        assert_eq!(report.exit_status, Some(3));
        assert_eq!(report.exit_code(), 3);
        assert!(report.stopped);
    }

    #[test]
    fn opset_writes_parameter_and_recooks() {
        let mut graph = Graph::new();
        let grid = add_named(&mut graph, "grid", NodeKind::Grid);
        graph.set_display(Some(grid));
        let before = graph
            .hom_context()
            .nodes
            .iter()
            .find(|node| node.path == "/obj/grid")
            .and_then(|node| {
                find_param(node, "Rows").map(|(_, value)| param_value_to_string(value))
            })
            .expect("grid rows");
        let mut session = HscriptSession::new();
        let report = session.run(
            &mut graph,
            "opcd /obj\nls\nopexist /obj/grid\nopexist /obj/nope\nopset /obj/grid Rows 24\necho `ch(\"/obj/grid/Rows\")`\n",
            "test.hscript",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert!(report.stdout.contains("grid"), "{}", report.stdout);
        assert!(report.stdout.contains("\n1\n0\n"), "{}", report.stdout);
        assert!(report.stdout.trim_end().ends_with("24"));
        assert_eq!(report.mutations, 1);
        assert_ne!(before, "24");
        let snapshots = graph.hom_context().nodes;
        let after = snapshots
            .iter()
            .find(|node| node.path == "/obj/grid")
            .and_then(|node| {
                find_param(node, "Rows").map(|(_, value)| param_value_to_string(value))
            })
            .expect("grid rows");
        assert_eq!(after, "24");
        // Other parameter types: vector and text.
        let report = session.run(
            &mut graph,
            "opset /obj/grid Size 3 2\nopset /obj/grid/Size 4 2\n",
            "test.hscript",
        );
        let _ = report;
        let snapshots = graph.hom_context().nodes;
        let size = snapshots
            .iter()
            .find(|node| node.path == "/obj/grid")
            .and_then(|node| find_param(node, "Size").map(|(_, value)| value.clone()))
            .expect("grid size");
        match size {
            ParamValue::Vec3(values) => assert_eq!((values[0], values[2]), (4.0, 2.0)),
            other => panic!("expected a Vec3, got {other:?}"),
        }
    }

    #[test]
    fn set_path_form_writes_parameter() {
        let mut graph = Graph::new();
        add_named(&mut graph, "grid", NodeKind::Grid);
        let (_, report) = run(&mut graph, "set /obj/grid Rows 8\nset x = 5\necho $x\n");
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.stdout.trim_end(), "5");
        let snapshots = graph.hom_context().nodes;
        let rows = snapshots
            .iter()
            .find(|node| node.path == "/obj/grid")
            .and_then(|node| {
                find_param(node, "Rows").map(|(_, value)| param_value_to_string(value))
            })
            .expect("rows");
        assert_eq!(rows, "8");
    }

    #[test]
    fn opcd_ls_and_relative_paths() {
        let mut graph = Graph::new();
        add_named(&mut graph, "grid", NodeKind::Grid);
        add_named(&mut graph, "xform", NodeKind::Transform);
        add_named(&mut graph, "color", NodeKind::Color);
        let (session, report) = run(
            &mut graph,
            "ls\nls -f\nopexist grid\nopcd grid\npwd\nopcd ..\npwd\nopcd /nope\npwd\n",
        );
        assert!(report.stdout.contains("grid xform color") || report.stdout.contains("grid xform"));
        assert!(report.stdout.contains("/obj/grid"));
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(lines[0], "grid xform color");
        assert!(lines.contains(&"1"));
        assert!(lines.contains(&"/obj/grid"));
        assert!(lines.contains(&"/obj"));
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].message.contains("operator not found"));
        assert_eq!(session.cwd, "/obj");
    }

    #[test]
    fn setenv_variables_and_builtins() {
        let mut graph = Graph::new();
        let (session, report) = run(
            &mut graph,
            "setenv COLOR = red\nset -g GLOBAL = `2 + 2`\necho $COLOR ${GLOBAL}\necho $F $FPS $NFRAMES\nframe 25\necho `$F + 0` $T\n",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(report.errors.len(), 0);
        assert!(report.stdout.contains("red 4"));
        assert!(report.stdout.contains("25"), "{}", report.stdout);
        assert_eq!(session.variable("COLOR"), Some("red"));
        assert_eq!(session.frame, 25.0);
        assert!(report.frame_changed);
    }

    #[test]
    fn frame_command_prints_and_sets_frame() {
        let mut graph = Graph::new();
        let (session, report) = run(
            &mut graph,
            "frame\nframe 10\necho $F\nframe\nframe `5 + 1`\nframe\n",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(lines, vec!["1", "10", "10", "6"]);
        assert_eq!(session.frame, 6.0);
        assert_eq!(graph.hom_context().frame, 6.0);
    }

    #[test]
    fn source_runs_relative_file_with_arguments() {
        let mut graph = Graph::new();
        add_named(&mut graph, "grid", NodeKind::Grid);
        let dir = std::env::temp_dir().join(format!("stream-hscript-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("helper.hscript");
        std::fs::write(
            &path,
            "echo \"argc=$argc arg0=$arg0 arg1=$arg1\"\nset from_source = yes\nopset /obj/grid Rows 7\n",
        )
        .expect("write helper");
        let source = format!(
            "source {} alpha\necho \"$from_source\"\nsource missing_file.hscript\necho done\n",
            path.display()
        );
        let (session, report) = run(&mut graph, &source);
        assert!(report.stdout.contains("argc=1"), "{}", report.stdout);
        assert!(report.stdout.contains("yes"));
        assert!(report.stdout.contains("done"));
        assert_eq!(report.mutations, 1);
        assert_eq!(session.variable("from_source"), Some("yes"));
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].message.contains("could not read"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_with_relative_path_and_args() {
        let mut graph = Graph::new();
        let dir = std::env::temp_dir().join(format!("stream-hscript-rel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(
            dir.join("main.hscript"),
            "source inner.hscript alpha beta\necho $argc\n",
        )
        .expect("main");
        std::fs::write(dir.join("inner.hscript"), "echo \"$argc $arg1 $arg2\"\n").expect("inner");
        let mut session = HscriptSession::new();
        let report = session.run(
            &mut graph,
            &std::fs::read_to_string(dir.join("main.hscript")).unwrap(),
            &dir.join("main.hscript").display().to_string(),
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert!(report.stdout.contains("2 alpha beta"), "{}", report.stdout);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exread_expression_functions() {
        let mut graph = Graph::new();
        let dir = std::env::temp_dir().join(format!("stream-hscript-ex-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let file = dir.join("funcs.hscript");
        std::fs::write(
            &file,
            "# custom functions\ndouble(x) = x * 2\nfunc add(a, b) = a + b\nfloat triple(float x) { return x * 3; }\nbad line\n",
        )
        .expect("write funcs");
        let source = format!(
            "exread {}\necho `double(4)` `add(2, 3)` `triple(5)`\n",
            file.display()
        );
        let (session, report) = run(&mut graph, &source);
        assert!(
            report.stdout.trim_end() == "8 5 15",
            "stdout: {:?}",
            report.stdout
        );
        assert!(report.stdout.contains("8 5 15"));
        assert_eq!(session.functions(), vec!["add", "double", "triple"]);
        assert_eq!(report.errors.len(), 1);
        assert!(report.errors[0].message.contains("exread"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exit_code_and_string_modifiers() {
        let mut graph = Graph::new();
        let (_, report) = run(
            &mut graph,
            "set path = /a/b/thing.exr\necho ${path:t} ${path:e} ${path:r} ${path:u}\necho `opdigits(\"thing12\")`\n",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        assert_eq!(
            report.stdout,
            "thing.exr exr /a/b/thing /A/B/THING.EXR\n12\n"
        );
    }

    #[test]
    fn demo_example_runs_on_a_grid_scene() {
        let mut graph = Graph::new();
        let grid = add_named(&mut graph, "grid", NodeKind::Grid);
        graph.set_display(Some(grid));
        let mut session = HscriptSession::new();
        session.set_frame(24.0);
        let report = session.run(
            &mut graph,
            include_str!("../examples/hscript/demo.hscript"),
            "examples/hscript/demo.hscript",
        );
        assert!(report.errors.is_empty(), "{}", report.error_text());
        let out = &report.stdout;
        assert!(out.contains("Grid has 10 rows at frame 24"), "{out}");
        assert!(out.contains("Rows now 24 at /obj/grid"), "{out}");
        assert!(out.contains("Found /obj/grid"), "{out}");
        assert!(out.contains("operator: grid"), "{out}");
        assert!(out.contains("sum 1..4 = 10"), "{out}");
        assert_eq!(report.mutations, 2);
        assert_eq!(session.cwd, "/obj");
    }

    #[test]
    fn console_state_keeps_session_and_updates_playback() {
        let mut graph = Graph::new();
        add_named(&mut graph, "grid", NodeKind::Grid);
        let mut console = ConsoleState::default();
        console.lines.clear();
        let mut playback = Playback::default();
        let report = console.submit(&mut graph, &mut playback, "set x = 41");
        assert!(report.errors.is_empty());
        let report = console.submit(&mut graph, &mut playback, "echo `$x + 1`");
        assert_eq!(report.stdout.trim_end(), "42");
        let report = console.submit(&mut graph, &mut playback, "frame 12");
        assert!(report.frame_changed);
        assert_eq!(playback.frame, 12.0);
        assert_eq!(graph.hom_context().frame, 12.0);
        let report = console.submit(&mut graph, &mut playback, "opset /obj/grid Rows 6");
        assert_eq!(report.mutations, 1);
        let report = console.submit(&mut graph, &mut playback, "nope");
        assert_eq!(report.errors.len(), 1);
        assert!(
            console
                .lines
                .iter()
                .any(|line| line.kind == ConsoleLineKind::Error)
        );
    }
}
