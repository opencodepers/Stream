//! DialogScript parser: the parameter template source of a Houdini add-on.
//!
//! The DialogScript is a small braced language. Each statement is a keyword
//! followed by words or strings on the same line, and optionally by `{ ... }`
//! or `[ ... ]` blocks. Blocks after `default`, `range`, `menu` and `parmtag`
//! hold values; blocks after `parm`, `group*`, `multiparm*` and the root hold
//! statements. This parser keeps that distinction and never guesses: every
//! construct it does not understand is reported in the issue list.

use glam::Vec3;

use crate::nodes::Value;

use super::container::Section;
use super::operator::{AddonParam, AddonRow, AddonTab, MenuEntry, ParamCallback, ParamKind};

/// What a readable DialogScript says about one operator.
#[derive(Clone, Debug, Default)]
pub struct DialogInfo {
    pub type_name: String,
    pub script_name: String,
    pub label: String,
    pub input_labels: Vec<(usize, String)>,
    pub output_labels: Vec<(usize, String)>,
    pub params: Vec<AddonParam>,
    pub tabs: Vec<AddonTab>,
}

// ---- lexer ------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    LBrace,
    RBrace,
    LBracket,
    RBracket,
}

#[derive(Clone, Debug)]
struct SpannedTok {
    tok: Tok,
    line: usize,
}

fn lex(text: &str) -> Result<Vec<SpannedTok>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut index = 0usize;
    let mut line = 1usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\n' {
            line += 1;
            index += 1;
            continue;
        }
        if ch.is_whitespace() {
            index += 1;
            continue;
        }
        if ch == '#' {
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        match ch {
            '{' => {
                out.push(SpannedTok {
                    tok: Tok::LBrace,
                    line,
                });
                index += 1;
            }
            '}' => {
                out.push(SpannedTok {
                    tok: Tok::RBrace,
                    line,
                });
                index += 1;
            }
            '[' => {
                out.push(SpannedTok {
                    tok: Tok::LBracket,
                    line,
                });
                index += 1;
            }
            ']' => {
                out.push(SpannedTok {
                    tok: Tok::RBracket,
                    line,
                });
                index += 1;
            }
            '"' => {
                let start_line = line;
                index += 1;
                let mut value = String::new();
                let mut closed = false;
                while index < chars.len() {
                    let current = chars[index];
                    if current == '\\' && index + 1 < chars.len() {
                        let next = chars[index + 1];
                        match next {
                            '"' | '\\' => {
                                value.push(next);
                                index += 2;
                                continue;
                            }
                            'n' => {
                                value.push('\n');
                                index += 2;
                                continue;
                            }
                            't' => {
                                value.push('\t');
                                index += 2;
                                continue;
                            }
                            _ => {}
                        }
                        value.push(current);
                        index += 1;
                        continue;
                    }
                    if current == '"' {
                        closed = true;
                        index += 1;
                        break;
                    }
                    if current == '\n' {
                        line += 1;
                    }
                    value.push(current);
                    index += 1;
                }
                if !closed {
                    return Err(format!("unterminated string on line {start_line}"));
                }
                out.push(SpannedTok {
                    tok: Tok::Str(value),
                    line: start_line,
                });
            }
            _ => {
                let mut word = String::new();
                while index < chars.len() {
                    let current = chars[index];
                    if current.is_whitespace()
                        || matches!(current, '{' | '}' | '[' | ']' | '"' | '#')
                    {
                        break;
                    }
                    word.push(current);
                    index += 1;
                }
                out.push(SpannedTok {
                    tok: Tok::Word(word),
                    line,
                });
            }
        }
    }
    Ok(out)
}

// ---- statement tree ---------------------------------------------------------

#[derive(Clone, Debug)]
struct Stmt {
    keyword: String,
    line: usize,
    args: Vec<Tok>,
    blocks: Vec<Vec<SpannedTok>>,
    brackets: Vec<Vec<SpannedTok>>,
}

fn parse_statements(
    tokens: &[SpannedTok],
    pos: &mut usize,
    closing: bool,
) -> Result<Vec<Stmt>, String> {
    let mut out = Vec::new();
    loop {
        let Some(current) = tokens.get(*pos) else {
            if closing {
                return Err("a { block is not closed".to_string());
            }
            return Ok(out);
        };
        match &current.tok {
            Tok::RBrace => {
                if closing {
                    *pos += 1;
                    return Ok(out);
                }
                return Err(format!("unexpected }} on line {}", current.line));
            }
            Tok::RBracket => {
                return Err(format!("unexpected ] on line {}", current.line));
            }
            Tok::LBrace => {
                return Err(format!("unexpected {{ on line {}", current.line));
            }
            Tok::LBracket => {
                return Err(format!("unexpected [ on line {}", current.line));
            }
            Tok::Word(keyword) => {
                let start_line = current.line;
                let mut last_line = start_line;
                let keyword = keyword.clone();
                let mut args = Vec::new();
                let mut blocks = Vec::new();
                let mut brackets = Vec::new();
                *pos += 1;
                loop {
                    let Some(next) = tokens.get(*pos) else {
                        break;
                    };
                    match &next.tok {
                        Tok::LBrace => {
                            *pos += 1;
                            let block = take_balanced(tokens, pos, Tok::RBrace, start_line)?;
                            blocks.push(block);
                        }
                        Tok::LBracket => {
                            *pos += 1;
                            let block = take_balanced(tokens, pos, Tok::RBracket, start_line)?;
                            brackets.push(block);
                        }
                        Tok::RBrace => break,
                        Tok::RBracket => {
                            return Err(format!("unexpected ] on line {}", next.line));
                        }
                        Tok::Word(_) | Tok::Str(_) => {
                            if next.line != last_line {
                                break;
                            }
                            last_line = next.line;
                            args.push(next.tok.clone());
                            *pos += 1;
                        }
                    }
                }
                out.push(Stmt {
                    keyword,
                    line: start_line,
                    args,
                    blocks,
                    brackets,
                });
            }
            Tok::Str(_) => {
                return Err(format!(
                    "expected a DialogScript keyword on line {}, found a string",
                    current.line
                ));
            }
        }
    }
}

fn take_balanced(
    tokens: &[SpannedTok],
    pos: &mut usize,
    closing: Tok,
    opener_line: usize,
) -> Result<Vec<SpannedTok>, String> {
    let mut depth = 0usize;
    let mut out = Vec::new();
    while let Some(current) = tokens.get(*pos) {
        match (&current.tok, &closing) {
            (Tok::LBrace, Tok::RBrace) | (Tok::LBracket, Tok::RBracket) => depth += 1,
            (Tok::RBrace, Tok::RBrace) | (Tok::RBracket, Tok::RBracket) if depth == 0 => {
                *pos += 1;
                return Ok(out);
            }
            (Tok::RBrace, Tok::RBrace) | (Tok::RBracket, Tok::RBracket) => depth -= 1,
            _ => {}
        }
        out.push(current.clone());
        *pos += 1;
    }
    Err(format!(
        "the block on line {opener_line} is not closed (missing {} or {})",
        if closing == Tok::RBrace { "}" } else { "]" },
        if closing == Tok::RBrace { "}" } else { "]" }
    ))
}

fn block_values(tokens: &[SpannedTok]) -> Vec<String> {
    tokens
        .iter()
        .filter_map(|token| match &token.tok {
            Tok::Word(word) => Some(word.clone()),
            Tok::Str(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn parse_block(tokens: &[SpannedTok], what: &str, line: usize) -> Result<Vec<Stmt>, String> {
    let mut pos = 0usize;
    parse_statements(tokens, &mut pos, false)
        .map_err(|error| format!("{what} on line {line}: {error}"))
}

/// Extract statements of a brace block held in a statement (its first block).
fn statement_block(stmt: &Stmt, what: &str) -> Result<Vec<Stmt>, String> {
    let Some(block) = stmt.blocks.first() else {
        return Err(format!("{what} on line {} has no {{ block", stmt.line));
    };
    parse_block(block, what, stmt.line)
}

fn text_arg(stmt: &Stmt) -> Option<String> {
    match stmt.args.first() {
        Some(Tok::Str(text)) | Some(Tok::Word(text)) => Some(text.clone()),
        _ => None,
    }
}

fn is_string_arg(stmt: &Stmt) -> bool {
    matches!(stmt.args.first(), Some(Tok::Str(_)))
}

// ---- menu blocks ------------------------------------------------------------

struct MenuParse {
    items: Vec<MenuEntry>,
    script: Option<String>,
    problem: Option<String>,
}

fn parse_menu(tokens: &[SpannedTok]) -> MenuParse {
    let mut items = Vec::new();
    let mut script = None;
    let mut problem = None;
    let mut index = 0usize;
    while index < tokens.len() {
        match &tokens[index].tok {
            Tok::LBracket => {
                let mut parts = Vec::new();
                index += 1;
                while index < tokens.len() {
                    match &tokens[index].tok {
                        Tok::RBracket => {
                            index += 1;
                            break;
                        }
                        Tok::Str(text) | Tok::Word(text) => {
                            parts.push(text.clone());
                            index += 1;
                        }
                        _ => {
                            index += 1;
                        }
                    }
                }
                let joined = parts.join(" ");
                if !joined.trim().is_empty() {
                    script = Some(joined.trim().to_string());
                }
            }
            Tok::RBracket => {
                index += 1;
            }
            Tok::Str(value) | Tok::Word(value) => {
                let value = value.clone();
                index += 1;
                let label = match tokens.get(index).map(|token| &token.tok) {
                    Some(Tok::Str(text)) | Some(Tok::Word(text)) => {
                        index += 1;
                        Some(text.clone())
                    }
                    _ => None,
                };
                match label {
                    Some(label) => items.push(MenuEntry { value, label }),
                    None => {
                        problem = Some(format!("menu item {value:?} has no label"));
                    }
                }
            }
            Tok::LBrace | Tok::RBrace => {
                index += 1;
            }
        }
    }
    MenuParse {
        items,
        script,
        problem,
    }
}

// ---- parameter parsing ------------------------------------------------------

fn parse_float(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    trimmed.parse::<f64>().ok()
}

fn parse_bound(text: &str) -> Option<(f64, bool)> {
    let trimmed = text.trim();
    let (digits, hard) = match trimmed.strip_suffix('!') {
        Some(rest) => (rest, true),
        None => (trimmed, false),
    };
    let digits = digits.trim();
    parse_float(digits).map(|value| (value, hard))
}

fn parse_toggle(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" | "yes" => Some(true),
        "0" | "off" | "false" | "no" | "" => Some(false),
        _ => None,
    }
}

struct ParsedParam {
    param: AddonParam,
    notes: Vec<String>,
}

fn parse_param(stmt: &Stmt, tab: &str, group: &[String]) -> Result<Option<ParsedParam>, String> {
    let statements = statement_block(stmt, "parm")?;
    let line = stmt.line;
    let mut name = String::new();
    let mut label = String::new();
    let mut raw_type = String::new();
    let mut size: Option<usize> = None;
    let mut default_raw: Vec<String> = Vec::new();
    let mut range_raw: Vec<String> = Vec::new();
    let mut menu_items: Vec<MenuEntry> = Vec::new();
    let mut menu_script: Option<String> = None;
    let mut has_menu_block = false;
    let mut tags: Vec<(String, String)> = Vec::new();
    let mut baseparm = false;
    let mut notes: Vec<String> = Vec::new();

    for item in &statements {
        match item.keyword.as_str() {
            "name" => {
                if let Some(value) = text_arg(item) {
                    name = value;
                }
            }
            "label" => {
                if let Some(value) = text_arg(item) {
                    label = value;
                }
            }
            "type" => {
                if let Some(value) = text_arg(item) {
                    raw_type = value;
                }
            }
            "size" => {
                if let Some(value) = text_arg(item).and_then(|text| text.parse::<usize>().ok()) {
                    size = Some(value);
                } else {
                    notes.push(format!(
                        "size on line {} is not a number and was ignored",
                        item.line
                    ));
                }
            }
            "default" => {
                if let Some(block) = item.blocks.first() {
                    default_raw = block_values(block);
                }
            }
            "range" => {
                if let Some(block) = item.blocks.first() {
                    range_raw = block_values(block);
                }
            }
            "menu" | "menutoggle" | "menureplace" | "menuminim" => {
                has_menu_block = true;
                if let Some(block) = item.blocks.first() {
                    let parsed = parse_menu(block);
                    if let Some(problem) = parsed.problem {
                        notes.push(problem);
                    }
                    if item.keyword == "menu" {
                        menu_items.extend(parsed.items);
                    }
                    if let Some(script) = parsed.script {
                        menu_script = Some(script);
                    }
                }
            }
            "parmtag" => {
                if let Some(block) = item.blocks.first() {
                    let values = block_values(block);
                    match values.split_first() {
                        Some((key, rest)) => {
                            tags.push((key.clone(), rest.join(" ")));
                        }
                        None => notes.push(format!("empty parmtag on line {}", item.line)),
                    }
                }
            }
            "baseparm" => baseparm = true,
            // Readable presentation statements that do not change the template.
            "help" | "export" | "joinnext" | "nolabel" | "hidewhen" | "disablewhen" | "hidetab"
            | "units" | "oprelative" | "tags" => {}
            other => notes.push(format!(
                "DialogScript line {}: unknown parameter statement '{other}' was not read",
                item.line
            )),
        }
    }

    if name.trim().is_empty() {
        return Err(format!(
            "DialogScript line {line}: a parm has no name and was skipped"
        ));
    }
    if label.trim().is_empty() {
        label = name.clone();
    }
    let lookup_tag = |key: &str| -> Option<&str> {
        tags.iter()
            .find(|(tag, _)| tag == key)
            .map(|(_, value)| value.as_str())
    };
    let mut callback = None;
    if let Some(script) = lookup_tag("script_callback").filter(|script| !script.trim().is_empty()) {
        let language = lookup_tag("script_callback_language")
            .unwrap_or("python")
            .to_string();
        if language.eq_ignore_ascii_case("python") {
            callback = Some(ParamCallback {
                script: script.to_string(),
                language,
            });
        } else {
            notes.push(format!(
                "script_callback uses language '{language}', not Python, and will not run"
            ));
        }
    }

    let mut raw_type_trimmed = raw_type.trim().to_lowercase();
    if raw_type_trimmed.is_empty() {
        raw_type_trimmed = if baseparm {
            "baseparm".to_string()
        } else {
            "unknown".to_string()
        };
    }
    if baseparm {
        notes.push(
            "baseparm has no type, label, default or range in this asset (the base parameter definition is not included)"
                .to_string(),
        );
    }

    // Range.
    let mut min = None;
    let mut max = None;
    let mut hard_min = false;
    let mut hard_max = false;
    if !range_raw.is_empty() && !matches!(raw_type_trimmed.as_str(), "button" | "separator") {
        match (
            parse_bound(&range_raw[0]),
            range_raw.get(1).and_then(|text| parse_bound(text)),
        ) {
            (Some((lo, hi_lo)), Some((hi, hi_hi))) => {
                min = Some(lo);
                max = Some(hi);
                hard_min = hi_lo;
                hard_max = hi_hi;
            }
            (Some((lo, hi_lo)), None) => {
                min = Some(lo);
                max = Some(lo);
                hard_min = hi_lo;
                hard_max = hi_lo;
                notes.push(format!(
                    "range on line {line} has one value ({}); it was used as both minimum and maximum",
                    range_raw[0]
                ));
            }
            _ => {
                notes.push(format!(
                    "range on line {line} ({}) is not numeric and was ignored",
                    range_raw.join(" ")
                ));
            }
        }
    }

    // Type and kind.
    let mut kind = match raw_type_trimmed.as_str() {
        "float" | "real" => {
            if has_menu_block {
                ParamKind::Menu
            } else {
                ParamKind::Float
            }
        }
        "integer" | "int" => {
            if has_menu_block {
                ParamKind::Menu
            } else {
                ParamKind::Int
            }
        }
        "toggle" | "boolean" => ParamKind::Toggle,
        "ordinal" | "menu" => ParamKind::Menu,
        "string" | "str" => ParamKind::String,
        "ramp_flt" | "ramp_rgb" | "ramp" | "colorramp" | "floatramp" | "fltramp" | "rgbramp" => {
            ParamKind::Ramp
        }
        "vector" | "vec3" | "vector3" | "vec2" | "vector2" | "vector4" | "color" => {
            ParamKind::Vector
        }
        "file" | "oppath" | "button" | "separator" | "baseparm" => ParamKind::Other,
        other => {
            notes.push(format!(
                "unknown parameter type '{other}'; the parameter is kept as other and drawn as text"
            ));
            ParamKind::Other
        }
    };
    if baseparm && kind != ParamKind::Other {
        kind = ParamKind::Other;
    }
    if menu_script.is_some() && matches!(kind, ParamKind::Float | ParamKind::Int) {
        kind = ParamKind::Menu;
    }
    if let Some(script) = &menu_script {
        notes.push(format!(
            "dynamic menu script '{script}' was not resolved; the menu items are empty"
        ));
    }
    if has_menu_block && menu_items.is_empty() && menu_script.is_none() && kind == ParamKind::Menu {
        notes.push("menu block has no items".to_string());
    }

    // Default value.
    let default = match kind {
        ParamKind::Float => match default_raw.first() {
            Some(text) => match parse_float(text) {
                Some(value) => Value::Float(value as f32),
                None => {
                    notes.push(format!(
                        "default '{text}' is not a number; 0 was used. The default is an expression and is not evaluated"
                    ));
                    Value::Float(0.0)
                }
            },
            None => Value::Float(0.0),
        },
        ParamKind::Int => match default_raw.first() {
            Some(text) => match parse_float(text) {
                Some(value) => Value::Int(value.round() as i32),
                None => {
                    notes.push(format!(
                        "default '{text}' is not a number; 0 was used. The default is an expression and is not evaluated"
                    ));
                    Value::Int(0)
                }
            },
            None => Value::Int(0),
        },
        ParamKind::Toggle => match default_raw.first() {
            Some(text) => match parse_toggle(text) {
                Some(value) => Value::Bool(value),
                None => {
                    notes.push(format!(
                        "toggle default '{text}' is not on/off; false was used"
                    ));
                    Value::Bool(false)
                }
            },
            None => Value::Bool(false),
        },
        ParamKind::Menu => {
            let wanted = default_raw.first().cloned().unwrap_or_default();
            let index = menu_items
                .iter()
                .position(|item| item.value == wanted || item.label == wanted);
            let chosen = match index {
                Some(index) => index,
                None => {
                    if !menu_items.is_empty() {
                        notes.push(format!(
                            "default '{wanted}' is not one of the menu items; item 0 was used"
                        ));
                    }
                    0
                }
            };
            Value::Enum(chosen)
        }
        ParamKind::String => Value::Text(default_raw.first().cloned().unwrap_or_default()),
        ParamKind::Ramp => Value::Text(default_raw.join(" ")),
        ParamKind::Vector => {
            let mut values = [0.0f32; 3];
            if default_raw.len() == 1 {
                let value = parse_float(&default_raw[0]).unwrap_or(0.0) as f32;
                values = [value, value, value];
            } else {
                for (component, text) in default_raw.iter().take(3).enumerate() {
                    match parse_float(text) {
                        Some(value) => values[component] = value as f32,
                        None => {
                            notes.push(format!(
                                "vector default component '{text}' is not a number; 0 was used"
                            ));
                        }
                    }
                }
                if default_raw.len() > 3 {
                    notes.push(format!(
                        "vector default has {} values; only X, Y and Z were read",
                        default_raw.len()
                    ));
                }
            }
            Value::Vec3(Vec3::new(values[0], values[1], values[2]))
        }
        ParamKind::Other => Value::Text(default_raw.join(" ")),
    };

    let components = match kind {
        ParamKind::Vector => size.unwrap_or(3).clamp(2, 3),
        _ => 1,
    };

    Ok(Some(ParsedParam {
        param: AddonParam {
            name,
            label,
            kind,
            houdini_type: if raw_type.trim().is_empty() {
                raw_type_trimmed
            } else {
                raw_type.trim().to_string()
            },
            default,
            min,
            max,
            hard_min,
            hard_max,
            menu: menu_items,
            menu_script,
            promoted: false,
            tab: tab.to_string(),
            group: group.to_vec(),
            components,
            callback,
            notes: Vec::new(),
        },
        notes,
    }))
}

// ---- builder ----------------------------------------------------------------

struct Builder {
    params: Vec<AddonParam>,
    issues: Vec<String>,
}

impl Builder {
    fn add_param(
        &mut self,
        stmt: &Stmt,
        tab: &str,
        group: &[String],
    ) -> Result<Option<usize>, String> {
        let Some(parsed) = parse_param(stmt, tab, group)? else {
            return Ok(None);
        };
        let mut param = parsed.param;
        for note in parsed.notes {
            let entry = format!("parameter '{}': {note}", param.name);
            param.notes.push(note);
            if !self.issues.contains(&entry) {
                self.issues.push(entry);
            }
        }
        let index = self.params.len();
        self.params.push(param);
        Ok(Some(index))
    }

    /// Parse the body of a group block into rows. `tab` is the tab label the
    /// rows belong to, used on each parameter's `tab` field.
    fn parse_group_body(
        &mut self,
        statements: &[Stmt],
        tab: &str,
        group_path: &mut Vec<String>,
        rows: &mut Vec<AddonRow>,
    ) {
        for item in statements {
            match item.keyword.as_str() {
                "parm" => match self.add_param(item, tab, group_path) {
                    Ok(Some(index)) => rows.push(AddonRow::Param(index)),
                    Ok(None) => {}
                    Err(error) => self.issues.push(error),
                },
                "group" | "groupcollapsible" | "groupsimple" | "groupradio" => {
                    match self.parse_folder(item, tab, group_path) {
                        Ok((row, _)) => rows.push(row),
                        Err(error) => self.issues.push(error),
                    }
                }
                "multiparm" | "multiscroll" | "multiswitcher" => {
                    match self.parse_folder(item, tab, group_path) {
                        Ok((row, _)) => rows.push(row),
                        Err(error) => self.issues.push(error),
                    }
                }
                // Presentation statements at group level.
                "hidewhen" | "disablewhen" | "hidewhentab" | "grouptag" | "help" => {}
                other => {
                    self.issues.push(format!(
                        "DialogScript line {}: unknown statement '{other}' in a group was not read",
                        item.line
                    ));
                }
            }
        }
    }

    /// Parse a group, collapsible, radio or multiparm block into a folder row.
    fn parse_folder(
        &mut self,
        stmt: &Stmt,
        tab: &str,
        group_path: &mut Vec<String>,
    ) -> Result<(AddonRow, Option<AddonTab>), String> {
        let statements = statement_block(stmt, &stmt.keyword)?;
        let mut name = String::new();
        let mut label = String::new();
        let mut body: Vec<Stmt> = Vec::new();
        for item in statements {
            match item.keyword.as_str() {
                "name" => {
                    if let Some(value) = text_arg(&item) {
                        name = value;
                    }
                }
                "label" => {
                    if let Some(value) = text_arg(&item) {
                        label = value;
                    }
                }
                _ => body.push(item),
            }
        }
        if label.trim().is_empty() {
            label = name.clone();
        }
        let mut folder_notes = Vec::new();
        let is_multiparm = matches!(
            stmt.keyword.as_str(),
            "multiparm" | "multiscroll" | "multiswitcher"
        );
        if is_multiparm {
            folder_notes.push(format!(
                "{} '{}' is shown once: multiparm instances are not expanded",
                stmt.keyword, name
            ));
            self.issues
                .push(folder_notes.last().cloned().unwrap_or_default());
        }
        group_path.push(label.clone());
        let mut rows = Vec::new();
        self.parse_group_body(&body, tab, group_path, &mut rows);
        group_path.pop();
        let folder = AddonRow::Folder {
            name,
            label,
            collapsible: stmt.keyword == "groupcollapsible",
            radio: stmt.keyword == "groupradio",
            rows,
            notes: folder_notes,
        };
        Ok((folder, None))
    }
}

fn set_rows_tab(rows: &[AddonRow], params: &mut [AddonParam], tab: &str) {
    for row in rows {
        match row {
            AddonRow::Param(index) => {
                if let Some(param) = params.get_mut(*index) {
                    param.tab = tab.to_string();
                }
            }
            AddonRow::Folder { rows, .. } => set_rows_tab(rows, params, tab),
        }
    }
}

/// Parse the readable DialogScript of an operator. Returns empty defaults plus
/// an issue when the section is missing or unreadable.
pub fn parse(sections: &[Section]) -> (DialogInfo, Vec<String>) {
    let mut info = DialogInfo::default();
    let mut issues = Vec::new();
    let Some(section) = sections
        .iter()
        .find(|section| section.name == "DialogScript")
    else {
        issues
            .push("DialogScript section is missing; parameter templates were not read".to_string());
        return (info, issues);
    };
    if let Some(reason) = &section.error {
        issues.push(format!(
            "DialogScript could not be read ({reason}); parameter templates were not read"
        ));
        return (info, issues);
    }
    let Ok(text) = std::str::from_utf8(&section.data) else {
        issues.push(
            "DialogScript: section is not UTF-8 text; parameter templates were not read"
                .to_string(),
        );
        return (info, issues);
    };
    let tokens = match lex(text) {
        Ok(tokens) => tokens,
        Err(error) => {
            issues.push(format!(
                "DialogScript: {error}; parameter templates were not read"
            ));
            return (info, issues);
        }
    };
    if !matches!(tokens.first().map(|token| &token.tok), Some(Tok::LBrace)) {
        issues.push(
            "DialogScript: expected a { block at the start; parameter templates were not read"
                .to_string(),
        );
        return (info, issues);
    }
    let mut pos = 1usize;
    let statements = match parse_statements(&tokens, &mut pos, true) {
        Ok(statements) => statements,
        Err(error) => {
            issues.push(format!(
                "DialogScript: {error}; parameter templates were not read"
            ));
            return (info, issues);
        }
    };
    if pos < tokens.len() {
        issues.push(format!(
            "DialogScript line {}: text after the closing }} was not read",
            tokens[pos].line
        ));
    }

    let mut builder = Builder {
        params: Vec::new(),
        issues: Vec::new(),
    };
    let mut tabs: Vec<AddonTab> = Vec::new();
    let mut main_rows: Vec<AddonRow> = Vec::new();
    // Top-level loose parameters belong to the main tab. They are given the
    // final label ("Main") below when named tabs follow.
    let mut group_path: Vec<String> = Vec::new();

    for stmt in &statements {
        match stmt.keyword.as_str() {
            "name" => {
                if let Some(value) = text_arg(stmt) {
                    info.type_name = value;
                }
            }
            "script" => {
                if let Some(value) = text_arg(stmt) {
                    info.script_name = value;
                }
            }
            "label" => {
                if let Some(value) = text_arg(stmt) {
                    info.label = value;
                }
            }
            "help" => {}
            "inputlabel" | "outputlabel" => {
                let index = match stmt.args.first() {
                    Some(Tok::Word(word)) => word.parse::<usize>().ok(),
                    _ => None,
                };
                let label = match stmt.args.get(1) {
                    Some(Tok::Str(text)) | Some(Tok::Word(text)) => Some(text.clone()),
                    _ => None,
                };
                match (index, label) {
                    (Some(index), Some(label)) => {
                        if stmt.keyword == "inputlabel" {
                            info.input_labels.push((index, label));
                        } else {
                            info.output_labels.push((index, label));
                        }
                    }
                    _ => issues.push(format!(
                        "DialogScript line {}: {} needs a number and a label",
                        stmt.line, stmt.keyword
                    )),
                }
            }
            "parm" => match builder.add_param(stmt, "", &group_path) {
                Ok(Some(index)) => main_rows.push(AddonRow::Param(index)),
                Ok(None) => {}
                Err(error) => builder.issues.push(error),
            },
            "group" | "groupcollapsible" | "groupsimple" | "groupradio" => {
                if stmt.keyword == "group" {
                    // A top-level group is a tab in Houdini.
                    match statement_block(stmt, "group").and_then(|block| {
                        let mut name = String::new();
                        let mut label = String::new();
                        let mut body = Vec::new();
                        for item in block {
                            match item.keyword.as_str() {
                                "name" => {
                                    if let Some(value) = text_arg(&item) {
                                        name = value;
                                    }
                                }
                                "label" => {
                                    if let Some(value) = text_arg(&item) {
                                        label = value;
                                    }
                                }
                                _ => body.push(item),
                            }
                        }
                        Ok((name, label, body))
                    }) {
                        Ok((name, label, body)) => {
                            let label = if label.trim().is_empty() {
                                name.clone()
                            } else {
                                label
                            };
                            let tab_name = name.clone();
                            let mut rows = Vec::new();
                            let mut path = Vec::new();
                            builder.parse_group_body(&body, &label, &mut path, &mut rows);
                            tabs.push(AddonTab {
                                name: tab_name,
                                label,
                                rows,
                            });
                        }
                        Err(error) => builder.issues.push(error),
                    }
                } else {
                    match builder.parse_folder(stmt, "", &mut group_path) {
                        Ok((row, _)) => main_rows.push(row),
                        Err(error) => builder.issues.push(error),
                    }
                }
            }
            "multiparm" | "multiscroll" | "multiswitcher" => {
                match builder.parse_folder(stmt, "", &mut group_path) {
                    Ok((row, _)) => main_rows.push(row),
                    Err(error) => builder.issues.push(error),
                }
            }
            "hidewhentab" | "disablewhen" | "hidewhen" => {}
            other => builder.issues.push(format!(
                "DialogScript line {}: unknown statement '{other}' was not read",
                stmt.line
            )),
        }
    }

    if !main_rows.is_empty() {
        let label = if tabs.is_empty() {
            String::new()
        } else {
            "Main".to_string()
        };
        if !label.is_empty() {
            set_rows_tab(&main_rows, &mut builder.params, &label);
        }
        tabs.insert(
            0,
            AddonTab {
                name: String::new(),
                label,
                rows: main_rows,
            },
        );
    }
    info.params = builder.params;
    info.tabs = tabs;
    issues.extend(builder.issues);
    (info, issues)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(name: &str, data: &[u8]) -> Section {
        Section {
            name: name.to_string(),
            path: format!("Sop/op/{name}"),
            stored_size: data.len(),
            size: data.len(),
            compressed: false,
            data: data.to_vec(),
            error: None,
        }
    }

    #[test]
    fn dialog_script_parses_types_defaults_ranges_and_menus() {
        let text = crate::addons::fixture::sample_dialog();
        let (info, issues) = parse(&[section("DialogScript", text.as_bytes())]);
        assert_eq!(info.type_name, "fixture::sop::1.0");
        assert_eq!(info.script_name, "fixture::sop");
        assert_eq!(info.label, "Fixture Operator");
        assert_eq!(info.input_labels[0], (1, "Geometry Input".to_string()));
        assert_eq!(info.output_labels[0], (1, "Geometry Output".to_string()));
        assert_eq!(info.params.len(), 13);
        assert_eq!(info.tabs.len(), 2);
        assert_eq!(info.tabs[0].label, "Main");
        assert_eq!(info.tabs[1].name, "shape_tab");
        assert_eq!(info.tabs[1].label, "Shape");
        let gain = info
            .params
            .iter()
            .find(|param| param.name == "gain")
            .unwrap();
        assert_eq!(gain.kind, ParamKind::Float);
        assert_eq!(gain.default, Value::Float(1.0));
        assert_eq!(gain.tab, "Shape");
        assert_eq!(gain.group, vec!["Extra".to_string()]);
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("dynamic menu script")),
            "{issues:?}"
        );
        assert!(
            issues.iter().any(|issue| issue.contains("baseparm")),
            "{issues:?}"
        );
    }

    #[test]
    fn an_unterminated_string_is_reported_with_the_line() {
        let (info, issues) = parse(&[section("DialogScript", b"{\n name op\n label \"oops\n}\n")]);
        assert!(info.params.is_empty());
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("unterminated string on line 3")),
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("parameter templates were not read")),
            "{issues:?}"
        );
    }

    #[test]
    fn a_parm_with_an_expression_default_is_reported() {
        let text =
            "{\n name op\n parm {\n name \"f\"\n type float\n default { \"$FSTART\" }\n }\n}\n";
        let (info, issues) = parse(&[section("DialogScript", text.as_bytes())]);
        assert_eq!(info.params[0].default, Value::Float(0.0));
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("f") && issue.contains("$FSTART")),
            "{issues:?}"
        );
    }

    #[test]
    fn multiparms_are_listed_once_and_reported() {
        let text = "{\n name op\n multiparm {\n name \"pieces\"\n label \"Pieces\"\n parm {\n name \"radius#\"\n label \"Radius\"\n type float\n default { \"1\" }\n }\n }\n}\n";
        let (info, issues) = parse(&[section("DialogScript", text.as_bytes())]);
        assert_eq!(info.params.len(), 1);
        assert_eq!(info.params[0].name, "radius#");
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("multiparm") && issue.contains("pieces")),
            "{issues:?}"
        );
    }
}
