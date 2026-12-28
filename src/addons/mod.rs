//! Houdini add-on compatibility.
//!
//! Stream reads real third-party Houdini `.hda` and `.otl` add-on files and
//! turns what it can read into operator definitions with parameter templates.
//! A full `.otl` reader is not realistic, so Stream reads the readable
//! sections, keeps the original file, and reports exactly what it could not
//! read. See `docs/ADDONS.md` for the scope and the limits.

pub mod container;

#[cfg(test)]
pub mod fixture;

/// Command line entry for `stream addons ...`.
pub fn cli(args: &[String]) -> Result<i32, String> {
    let Some(subcommand) = args.first().map(String::as_str) else {
        return Err("usage: stream addons sections <file.hda|file.otl>".to_string());
    };
    match subcommand {
        "sections" => {
            let Some(path) = args.get(1) else {
                return Err("usage: stream addons sections <file.hda|file.otl>".to_string());
            };
            let container = container::read_file(std::path::Path::new(path))
                .map_err(|error| error.to_string())?;
            print!("{}", container::describe(&container));
            Ok(0)
        }
        other => Err(format!(
            "unknown addons command {other:?}; expected sections"
        )),
    }
}
