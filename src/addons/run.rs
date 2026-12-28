//! Run the Python sections of an add-on operator in the shared Python runner.
//!
//! `PythonModule` loads once per operator type in a session, `OnCreated` runs
//! when a node is made, and parameter callbacks and `OnParmChanged` run when a
//! parameter value changes. Every handler section that exists but is not run
//! gets a report line, so the node's Parameters pane lists all of them.

use std::sync::Mutex;

use crate::python;

use super::operator::{AddonOperator, HandlerSection};

/// Module keys already loaded in this session: operator type plus a source
/// hash, so reinstalling an operator with a new module loads it again.
static LOADED_MODULES: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &byte in bytes {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

fn module_key(operator: &AddonOperator) -> Option<String> {
    operator
        .module
        .as_ref()
        .map(|source| format!("{}:{:08x}", operator.type_name, fnv1a(source.as_bytes())))
}

fn module_loaded(key: &str) -> bool {
    LOADED_MODULES
        .lock()
        .map(|list| list.iter().any(|entry| entry == key))
        .unwrap_or(false)
}

fn mark_loaded(key: &str) {
    if let Ok(mut list) = LOADED_MODULES.lock()
        && !list.iter().any(|entry| entry == key)
    {
        list.push(key.to_string());
    }
}

/// The last non-empty line of a Python traceback or error, shortened to one
/// line for the report list.
pub fn one_line(error: &str) -> String {
    let line = error
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("unknown error");
    if line.chars().count() > 160 {
        let mut shortened: String = line.chars().take(159).collect();
        shortened.push('…');
        shortened
    } else {
        line.to_string()
    }
}

/// Load the asset's `PythonModule` section in the shared Python runner once
/// per session. Returns the report line and the changes the module code made
/// through HOM. Returns an empty line and no changes when the asset has no
/// `PythonModule` section.
pub fn load_module(
    operator: &AddonOperator,
    asset_name: &str,
    context: &python::Context,
) -> (String, python::ScriptChanges) {
    let Some(source) = operator.module.as_ref() else {
        return (String::new(), python::ScriptChanges::default());
    };
    let Some(key) = module_key(operator) else {
        return (String::new(), python::ScriptChanges::default());
    };
    if module_loaded(&key) {
        return (
            "PythonModule: loaded earlier in this session".to_string(),
            python::ScriptChanges::default(),
        );
    }
    let filename = format!("{asset_name}:PythonModule");
    let run = python::run_addon_module(source, &filename, context, &operator.type_name);
    match run.result {
        Ok(()) => {
            mark_loaded(&key);
            ("PythonModule: ran (module loaded)".to_string(), run.changes)
        }
        Err(error) => (
            format!("PythonModule: not run ({})", one_line(&error)),
            run.changes,
        ),
    }
}

/// The report line for a handler section that exists but is not run.
pub fn not_run_line(handler: &HandlerSection) -> String {
    if !handler.language.eq_ignore_ascii_case("python") {
        return format!("{}: not run (HScript handlers do not run)", handler.name);
    }
    let reason = match handler.name.as_str() {
        "OnInputChanged" => "input changes are not run for add-on nodes",
        "OnParmChanged" => "no parameter change has triggered it",
        "OnCreated" => "only runs when a node is created",
        _ => "Stream does not run this handler",
    };
    format!("{}: not run ({reason})", handler.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_keeps_the_last_traceback_line_and_shortens_long_text() {
        let traceback =
            "Traceback (most recent call last):\n  File \"x\", line 1\nValueError: bad value\n";
        assert_eq!(one_line(traceback), "ValueError: bad value");
        assert_eq!(one_line("   "), "unknown error");
        let long = "x".repeat(300);
        let line = one_line(&long);
        assert_eq!(line.chars().count(), 160);
        assert!(line.ends_with('…'));
    }

    #[test]
    fn not_run_lines_name_the_handler_and_the_reason() {
        let make = |name: &str, language: &str| HandlerSection {
            name: name.to_string(),
            source: String::new(),
            language: language.to_string(),
        };
        assert_eq!(
            not_run_line(&make("OnInputChanged", "python")),
            "OnInputChanged: not run (input changes are not run for add-on nodes)"
        );
        assert_eq!(
            not_run_line(&make("OnParmChanged", "python")),
            "OnParmChanged: not run (no parameter change has triggered it)"
        );
        assert_eq!(
            not_run_line(&make("OnCreated", "hscript")),
            "OnCreated: not run (HScript handlers do not run)"
        );
        assert_eq!(
            not_run_line(&make("OnDeleted", "python")),
            "OnDeleted: not run (Stream does not run this handler)"
        );
    }
}
