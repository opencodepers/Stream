//! Houdini add-on compatibility.
//!
//! Stream reads real third-party Houdini `.hda` and `.otl` add-on files and
//! turns what it can read into operator definitions with parameter templates.
//! A full `.otl` reader is not realistic, so Stream reads the readable
//! sections, keeps the original file, and reports exactly what it could not
//! read. See `docs/ADDONS.md` for the scope and the limits.

pub mod container;
pub mod dialog;
pub mod operator;
pub mod run;
pub mod store;
pub mod ui;

#[cfg(test)]
pub mod fixture;

pub use operator::{AddonNode, AddonOperator, AddonParam, ParamKind};
pub use store::InstalledAsset;

/// Read an add-on file and build the operator definitions it holds.
pub fn read_operators(
    bytes: &[u8],
    fallback_name: &str,
) -> Result<(container::Container, Vec<AddonOperator>), container::AddonError> {
    let container = container::read(bytes)?;
    let operators = operator::operators_from_container(&container, fallback_name);
    Ok((container, operators))
}

/// Default values for an operator's parameters, in template order.
pub fn defaults(params: &[AddonParam]) -> crate::nodes::Values {
    crate::nodes::Values(params.iter().map(|param| param.default.clone()).collect())
}

/// Keep a saved value list aligned with its parameter templates: missing
/// values take the template default, and a value of the wrong kind is
/// replaced by the default. Extra trailing values are dropped.
pub fn sanitize(params: &[AddonParam], mut values: crate::nodes::Values) -> crate::nodes::Values {
    use crate::nodes::Value;
    let same_kind = |value: &Value, default: &Value| -> bool {
        matches!(
            (value, default),
            (Value::Float(_), Value::Float(_))
                | (Value::Int(_), Value::Int(_))
                | (Value::Bool(_), Value::Bool(_))
                | (Value::Vec3(_), Value::Vec3(_))
                | (Value::Color(_), Value::Color(_))
                | (Value::Enum(_), Value::Enum(_))
                | (Value::Text(_), Value::Text(_))
        )
    };
    let mut out = Vec::with_capacity(params.len());
    for (index, param) in params.iter().enumerate() {
        let value = match values.0.get_mut(index) {
            Some(value) if same_kind(value, &param.default) => {
                std::mem::replace(value, param.default.clone())
            }
            _ => param.default.clone(),
        };
        out.push(match (value, &param.default) {
            (Value::Enum(index), Value::Enum(_))
                if param.kind == ParamKind::Menu && index < param.menu.len() =>
            {
                Value::Enum(index)
            }
            (Value::Enum(_), _) if param.kind == ParamKind::Menu => Value::Enum(0),
            (other, _) => other,
        });
    }
    values.0 = out;
    values
}

/// Text description of one operator definition, used by `stream addons
/// params <file>`.
pub fn describe_operator(operator: &AddonOperator) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "operator {} \"{}\"  [{}]  inputs {}  outputs {}  child nodes {}  contents {}",
        operator.type_name,
        operator.label,
        operator.category,
        operator.inputs.len(),
        operator.outputs.len(),
        operator.child_nodes,
        operator.contents.label()
    );
    for (index, label) in operator.inputs.iter().enumerate() {
        let _ = writeln!(out, "  input  {}: {label}", index + 1);
    }
    for (index, label) in operator.outputs.iter().enumerate() {
        let _ = writeln!(out, "  output {}: {label}", index + 1);
    }
    let _ = writeln!(out, "  parameters ({}):", operator.params.len());
    for param in &operator.params {
        let mut line = format!(
            "    [{}] {:?} {} \"{}\" default {}",
            if param.tab.is_empty() {
                "Main"
            } else {
                &param.tab
            },
            param.kind,
            param.name,
            param.label,
            describe_value(&param.default, param)
        );
        match (param.min, param.max) {
            (Some(lo), Some(hi)) => {
                let _ = write!(
                    out,
                    "{line} range {lo}{}..{hi}{}",
                    if param.hard_min { "!" } else { "" },
                    if param.hard_max { "!" } else { "" }
                );
                line = String::new();
            }
            _ => {}
        }
        if !param.menu.is_empty() {
            let items: Vec<String> = param
                .menu
                .iter()
                .map(|item| format!("{}={}", item.value, item.label))
                .collect();
            let _ = write!(out, "{line} menu [{}]", items.join(", "));
            line = String::new();
        }
        if let Some(script) = &param.menu_script {
            let _ = write!(out, "{line} menu script [{script}]");
            line = String::new();
        }
        if param.promoted {
            let _ = write!(out, "{line} promoted");
            line = String::new();
        }
        if let Some(callback) = &param.callback {
            let _ = write!(
                out,
                "{line} callback ({}): {}",
                callback.language, callback.script
            );
            line = String::new();
        }
        if param.kind == ParamKind::Other {
            let _ = write!(out, "{line} type {}", param.houdini_type);
            line = String::new();
        }
        if !line.is_empty() {
            let _ = writeln!(out, "{line}");
        } else {
            out.push('\n');
        }
    }
    if operator.tabs.len() > 1 || operator.tabs.iter().any(|tab| !tab.label.is_empty()) {
        let tabs: Vec<&str> = operator
            .tabs
            .iter()
            .map(|tab| {
                if tab.label.is_empty() {
                    "Main"
                } else {
                    tab.label.as_str()
                }
            })
            .collect();
        let _ = writeln!(out, "  tabs: {}", tabs.join(", "));
    }
    if operator.module.is_some() {
        let _ = writeln!(out, "  python module: readable");
    }
    for handler in &operator.handlers {
        let _ = writeln!(out, "  handler {} ({})", handler.name, handler.language);
    }
    for issue in &operator.issues {
        let _ = writeln!(out, "  issue: {issue}");
    }
    out
}

/// One-line description of a parameter template for lists and panes.
pub fn describe_param(param: &AddonParam) -> String {
    let kind = match param.kind {
        ParamKind::Float => "float",
        ParamKind::Int => "int",
        ParamKind::Toggle => "toggle",
        ParamKind::Menu => "menu",
        ParamKind::String => "string",
        ParamKind::Ramp => "ramp",
        ParamKind::Vector => "vector",
        ParamKind::Other => param.houdini_type.as_str(),
    };
    let mut line = format!("{}  {kind}", param.name);
    line.push_str("  default ");
    line.push_str(&describe_value(&param.default, param));
    if let (Some(lo), Some(hi)) = (param.min, param.max) {
        line.push_str(&format!(
            "  range {lo}{}..{hi}{}",
            if param.hard_min { "!" } else { "" },
            if param.hard_max { "!" } else { "" }
        ));
    }
    if !param.menu.is_empty() {
        let items: Vec<&str> = param.menu.iter().map(|item| item.label.as_str()).collect();
        line.push_str(&format!("  menu [{}]", items.join(", ")));
    }
    if let Some(script) = &param.menu_script {
        line.push_str(&format!("  menu script [{script}]"));
    }
    if param.promoted {
        line.push_str("  promoted");
    }
    if param.callback.is_some() {
        line.push_str("  python callback");
    }
    line
}

fn describe_value(value: &crate::nodes::Value, param: &AddonParam) -> String {
    use crate::nodes::Value;
    match value {
        Value::Float(number) => format!("{number}"),
        Value::Int(number) => format!("{number}"),
        Value::Bool(on) => {
            if *on {
                "on".to_string()
            } else {
                "off".to_string()
            }
        }
        Value::Enum(index) => {
            let label = param
                .menu
                .get(*index)
                .map(|item| format!("{} ({})", index, item.label))
                .unwrap_or_else(|| index.to_string());
            label
        }
        Value::Text(text) => format!("{text:?}"),
        Value::Vec3(vector) => format!("{} {} {}", vector.x, vector.y, vector.z),
        Value::Color(color) => format!("{} {} {}", color.x, color.y, color.z),
        Value::Ramp(stops) => format!("{stops:?}"),
    }
}

/// Short description of an installed asset, for `stream addons list` and the
/// result of `install`.
pub fn describe_asset(asset: &store::InstalledAsset) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{}  {}  [{}]  {} bytes{}  {} operator(s)",
        asset.id,
        asset.file_name,
        asset.format,
        asset.bytes,
        if asset.installed_at > 0 {
            format!("  installed {}", asset.installed_at)
        } else {
            String::new()
        },
        asset.operators.len()
    );
    for operator in &asset.operators {
        let promoted: Vec<&str> = operator
            .params
            .iter()
            .filter(|param| param.promoted)
            .map(|param| param.name.as_str())
            .collect();
        let _ = writeln!(
            out,
            "  operator {} <{}>  [{}]  {} param(s), {} promoted{}",
            operator.type_name,
            operator.label,
            operator.category,
            operator.params.len(),
            promoted.len(),
            if promoted.is_empty() {
                String::new()
            } else {
                format!(": {}", promoted.join(", "))
            }
        );
        for issue in &operator.issues {
            let _ = writeln!(out, "    issue: {issue}");
        }
    }
    for issue in &asset.issues {
        let _ = writeln!(out, "  issue: {issue}");
    }
    out
}

/// Command line entry for `stream addons ...`.
pub fn cli(args: &[String]) -> Result<i32, String> {
    let Some(subcommand) = args.first().map(String::as_str) else {
        return Err(
            "usage: stream addons sections|params <file> | install <file> | list | remove <id|file|type>"
                .to_string(),
        );
    };
    match subcommand {
        #[cfg(not(target_arch = "wasm32"))]
        "install" => {
            let Some(path) = args.get(1) else {
                return Err("usage: stream addons install <file.hda|file.otl>".to_string());
            };
            let asset = store::install_file(std::path::Path::new(path))
                .map_err(|error| format!("install failed: {error}"))?;
            println!("Installed {}", asset.id);
            print!("{}", describe_asset(&asset));
            Ok(0)
        }
        "list" => {
            let assets = store::list();
            if assets.is_empty() {
                println!("No add-ons installed. Store: {}", store::dir_label());
                return Ok(0);
            }
            println!("{} add-on(s) in {}", assets.len(), store::dir_label());
            for asset in &assets {
                print!("{}", describe_asset(asset));
            }
            Ok(0)
        }
        "remove" => {
            let Some(target) = args.get(1) else {
                return Err("usage: stream addons remove <id|file name|operator type>".to_string());
            };
            let removed =
                store::remove(target).map_err(|error| format!("remove failed: {error}"))?;
            println!("Removed {} ({})", removed.id, removed.file_name);
            Ok(0)
        }
        "sections" => {
            let Some(path) = args.get(1) else {
                return Err("usage: stream addons sections <file.hda|file.otl>".to_string());
            };
            let container = container::read_file(std::path::Path::new(path))
                .map_err(|error| error.to_string())?;
            print!("{}", container::describe(&container));
            Ok(0)
        }
        "params" | "operators" => {
            let Some(path) = args.get(1) else {
                return Err("usage: stream addons params <file.hda|file.otl>".to_string());
            };
            let path = std::path::Path::new(path);
            let bytes =
                std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
            let fallback = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("operator");
            let (container, operators) =
                read_operators(&bytes, fallback).map_err(|error| error.to_string())?;
            if operators.is_empty() {
                print!("{}", container::describe(&container));
                println!("no readable operator definition was found");
                for issue in &container.issues {
                    println!("  issue: {issue}");
                }
                return Ok(1);
            }
            for operator in &operators {
                print!("{}", describe_operator(operator));
            }
            Ok(0)
        }
        other => Err(format!(
            "unknown addons command {other:?}; expected sections, params, install, list or remove"
        )),
    }
}
