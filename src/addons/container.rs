//! Reader for Houdini `.hda` and `.otl` add-on containers.
//!
//! Two layouts are read:
//!
//! - Modern HDA/OTL files are `INDX` index archives: a big-endian table of
//!   section names, offsets and sizes, with each operator definition stored
//!   as a nested `INDX` archive.
//! - Older HDA/OTL files are gzip-compressed `cpio` archives (odc or newc
//!   headers) that hold the section files.
//!
//! Gzip-deflated sections (`Contents.gz`, or any section whose bytes start
//! with the gzip magic) are inflated. Nothing panics on bad input: a corrupt
//! section is kept with an error that names the section, and an unknown
//! whole file returns an `AddonError`.

use std::fmt;
use std::path::Path;

/// Largest inflated section Stream keeps (bytes).
const GZIP_LIMIT: usize = 64 * 1024 * 1024;
/// Largest inflated whole archive Stream reads (bytes).
const ARCHIVE_LIMIT: usize = 256 * 1024 * 1024;
/// Deepest nested archive Stream follows.
const MAX_DEPTH: usize = 4;

/// Section names that belong to one operator definition.
pub const OPERATOR_SECTIONS: &[&str] = &[
    "DialogScript",
    "Contents",
    "Contents.gz",
    "CreateScript",
    "PythonModule",
    "OnCreated",
    "OnLoaded",
    "OnInputChanged",
    "OnNameChanged",
    "OnUpdated",
    "OnDeleted",
    "PostLastDelete",
    "PreFirstCreate",
    "OnInstall",
    "OnUninstall",
    "SyncNodeVersion",
    "OnCook",
    "OnParmTupleChanged",
    "OnParmChanged",
    "Help",
    "Tools.shelf",
    "IconSVG",
    "IconImage",
    "InternalFileOptions",
    "ExtraFileOptions",
    "TypePropertiesOptions",
    "Version",
    "Sections.list",
];

/// The archive layout that was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerFormat {
    /// A modern `INDX` index archive (with nested `INDX` operator archives).
    Indx,
    /// A plain `cpio` archive.
    Cpio,
    /// A gzip stream around a `cpio` archive.
    GzipCpio,
}

impl ContainerFormat {
    pub fn label(self) -> &'static str {
        match self {
            ContainerFormat::Indx => "INDX index",
            ContainerFormat::Cpio => "cpio archive",
            ContainerFormat::GzipCpio => "gzip/cpio archive",
        }
    }
}

/// Why a whole file could not be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddonError {
    /// The section the error is about, when the file itself was readable.
    pub section: Option<String>,
    /// The plain reason, without the section prefix.
    pub message: String,
}

impl AddonError {
    fn whole(message: impl Into<String>) -> Self {
        Self {
            section: None,
            message: message.into(),
        }
    }

    fn in_section(section: &str, message: impl Into<String>) -> Self {
        Self {
            section: Some(section.to_string()),
            message: message.into(),
        }
    }

    /// The plain reason.
    pub fn reason(&self) -> &str {
        &self.message
    }

    /// True when the error names a section.
    pub fn names_section(&self) -> bool {
        self.section.is_some()
    }
}

impl fmt::Display for AddonError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.section {
            Some(section) => write!(formatter, "section {section:?}: {}", self.message),
            None => write!(formatter, "{}", self.message),
        }
    }
}

impl std::error::Error for AddonError {}

/// One section file in an add-on archive.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// Section name inside its archive, for example `DialogScript`.
    pub name: String,
    /// Full path from the container root, for example `Sop/lgCarve/DialogScript`.
    pub path: String,
    /// Bytes the archive stores for this section.
    pub stored_size: usize,
    /// Bytes after gzip decompression (`stored_size` when not compressed).
    pub size: usize,
    /// True when the section was stored as a gzip stream.
    pub compressed: bool,
    /// The readable bytes; empty when the section could not be read.
    pub data: Vec<u8>,
    /// Why the section could not be read, when it could not.
    pub error: Option<String>,
}

impl Section {
    /// The plain error reason with the section path, ready to show or print.
    pub fn issue(&self) -> Option<String> {
        self.error
            .as_ref()
            .map(|reason| format!("section {:?}: {reason}", self.path))
    }

    /// The section text, when the bytes are UTF-8.
    pub fn text(&self) -> Option<String> {
        if self.error.is_some() {
            return None;
        }
        String::from_utf8(self.data.clone()).ok()
    }

    /// True when this section name is a known Python handler section.
    pub fn is_handler(&self) -> bool {
        self.name == "PythonModule" || is_handler_name(&self.name)
    }
}

/// True for operator event handler sections such as `OnCreated` or
/// `OnInputChanged`.
pub fn is_handler_name(name: &str) -> bool {
    let mut chars = name.chars();
    match (chars.next(), chars.next()) {
        (Some('O'), Some('n')) => chars.next().is_some_and(|ch| ch.is_ascii_uppercase()),
        _ => false,
    }
}

/// One operator definition lifted out of a container: a nested archive or a
/// group of prefixed section files.
#[derive(Clone, Debug, PartialEq)]
pub struct OperatorSections {
    /// Operator archive name, for example `Sop/lgCarve` or `Daniel_BRL::Sop/Resample::1.0`.
    pub name: String,
    pub format: ContainerFormat,
    pub sections: Vec<Section>,
    /// Problems found while reading this operator archive.
    pub issues: Vec<String>,
}

/// A read add-on container.
#[derive(Clone, Debug, PartialEq)]
pub struct Container {
    pub format: ContainerFormat,
    /// Sections of the outer archive.
    pub sections: Vec<Section>,
    /// Operator definitions inside the container.
    pub operators: Vec<OperatorSections>,
    /// Problems that did not stop the read; each names the section it is about.
    pub issues: Vec<String>,
}

impl Container {
    /// Every readable section issue plus the container issues, in order.
    pub fn all_issues(&self) -> Vec<String> {
        let mut issues = self.issues.clone();
        for operator in &self.operators {
            for issue in &operator.issues {
                if !issues.contains(issue) {
                    issues.push(issue.clone());
                }
            }
        }
        issues
    }

    /// Total sections listed: outer sections plus sections of every operator.
    pub fn section_count(&self) -> usize {
        self.sections.len()
            + self
                .operators
                .iter()
                .map(|op| op.sections.len())
                .sum::<usize>()
    }
}

/// Read a `.hda` or `.otl` file from disk.
pub fn read_file(path: &Path) -> Result<Container, AddonError> {
    let bytes = std::fs::read(path).map_err(|error| {
        AddonError::whole(format!("could not read {}: {error}", path.display()))
    })?;
    read(&bytes)
}

/// Read a `.hda` or `.otl` archive from bytes.
pub fn read(bytes: &[u8]) -> Result<Container, AddonError> {
    if bytes.is_empty() {
        return Err(AddonError::whole(
            "unknown add-on file format: the file is empty; expected a Houdini .hda or .otl archive (INDX index or gzip/cpio archive)",
        ));
    }
    if bytes.starts_with(b"INDX") {
        return parse_indx("", bytes, 0);
    }
    if gzip_magic(bytes) {
        let inflated = crate::bgeo::gzip_decompress(bytes, ARCHIVE_LIMIT).map_err(|error| {
            AddonError::whole(format!(
                "the gzip wrapper of the add-on archive could not be decompressed: {error}"
            ))
        })?;
        if inflated.starts_with(b"INDX") {
            let mut container = parse_indx("", &inflated, 0)?;
            container.issues.insert(
                0,
                "the file is a gzip stream around an INDX index; the inner sections were read"
                    .to_string(),
            );
            return Ok(container);
        }
        if cpio_magic(&inflated) {
            let entries = parse_cpio("archive", &inflated)?;
            return Ok(cpio_container(
                entries,
                ContainerFormat::GzipCpio,
                "archive",
            ));
        }
        return Err(AddonError::whole(format!(
            "unknown add-on file format: the gzip stream inflated to {}, which is not a cpio archive or an INDX index",
            describe_bytes(&inflated)
        )));
    }
    if cpio_magic(bytes) {
        let entries = parse_cpio("archive", bytes)?;
        return Ok(cpio_container(entries, ContainerFormat::Cpio, "archive"));
    }
    Err(AddonError::whole(format!(
        "unknown add-on file format: expected a Houdini .hda or .otl archive (INDX index or gzip/cpio archive), found {}",
        describe_bytes(bytes)
    )))
}

// ---- shared helpers ---------------------------------------------------------

fn gzip_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0x1f && bytes[1] == 0x8b
}

fn cpio_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(b"070707") || bytes.starts_with(b"070701") || bytes.starts_with(b"070702")
}

fn be_u32(bytes: &[u8], pos: usize) -> Option<u32> {
    let slice = bytes.get(pos..pos + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// A short description of unknown bytes, for an error message.
fn describe_bytes(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return "no bytes".to_string();
    }
    let shown: Vec<String> = bytes
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let text: String = bytes
        .iter()
        .take(12)
        .map(|&byte| {
            if byte.is_ascii_graphic() || byte == b' ' {
                byte as char
            } else {
                '.'
            }
        })
        .collect();
    format!("\"{text}\" ({})", shown.join(" "))
}

fn join_path(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}/{name}")
    }
}

fn is_known_operator_section(name: &str) -> bool {
    OPERATOR_SECTIONS.contains(&name) || is_handler_name(name)
}

// ---- INDX archives ----------------------------------------------------------

fn parse_indx(section: &str, bytes: &[u8], depth: usize) -> Result<Container, AddonError> {
    let label = if section.is_empty() {
        "archive"
    } else {
        section
    };
    if bytes.len() < 16 {
        return Err(AddonError::in_section(
            label,
            format!(
                "the INDX index header is truncated ({} bytes; 16 are needed)",
                bytes.len()
            ),
        ));
    }
    let count = be_u32(bytes, 12).unwrap_or(0) as usize;
    let mut pos = 16usize;
    let mut entries: Vec<(String, usize, usize)> = Vec::new();
    if count > 65_536 {
        return Err(AddonError::in_section(
            label,
            format!("the INDEX table claims {count} sections, which is not a Houdini archive"),
        ));
    }
    for index in 0..count {
        if pos + 4 > bytes.len() {
            return Err(AddonError::in_section(
                label,
                format!(
                    "INDEX table entry {} of {count} is truncated (the table ends at byte {pos}, the file has {})",
                    index + 1,
                    bytes.len()
                ),
            ));
        }
        let name_len = be_u32(bytes, pos).unwrap_or(0) as usize;
        if name_len == 0 || name_len > 2048 || pos + 4 + name_len + 12 > bytes.len() {
            return Err(AddonError::in_section(
                label,
                format!(
                    "INDEX table entry {} has an invalid name length ({name_len})",
                    index + 1
                ),
            ));
        }
        let raw_name = &bytes[pos + 4..pos + 4 + name_len];
        let entry_name = String::from_utf8_lossy(raw_name)
            .trim_end_matches('\0')
            .to_string();
        if entry_name.is_empty() {
            return Err(AddonError::in_section(
                label,
                format!("INDEX table entry {} has an empty section name", index + 1),
            ));
        }
        pos += 4 + name_len;
        let offset = be_u32(bytes, pos).unwrap_or(0) as usize;
        let size = be_u32(bytes, pos + 4).unwrap_or(0) as usize;
        pos += 12;
        entries.push((entry_name, offset, size));
    }

    let data_start = pos;
    let data_len = bytes.len() - data_start;
    let mut sections = Vec::new();
    let mut operators = Vec::new();
    let mut issues = Vec::new();

    for (entry_name, offset, size) in entries {
        let path = join_path(section, &entry_name);
        if offset > data_len || size > data_len - offset {
            let reason = format!(
                "the INDEX entry points outside the file ({size} bytes at offset {offset} from the {data_len} byte data area)"
            );
            issues.push(format!("section {path:?}: {reason}"));
            sections.push(Section {
                name: entry_name,
                path,
                stored_size: size,
                size: 0,
                compressed: false,
                data: Vec::new(),
                error: Some(reason),
            });
            continue;
        }
        let payload = &bytes[data_start + offset..data_start + offset + size];

        if payload.starts_with(b"INDX") && depth < MAX_DEPTH {
            match parse_indx(&path, payload, depth + 1) {
                Ok(inner) => {
                    sections.push(Section {
                        name: entry_name,
                        path: path.clone(),
                        stored_size: size,
                        size,
                        compressed: false,
                        data: payload.to_vec(),
                        error: None,
                    });
                    operators.push(OperatorSections {
                        name: path.clone(),
                        format: ContainerFormat::Indx,
                        sections: inner.sections,
                        issues: inner.issues,
                    });
                    operators.extend(inner.operators);
                }
                Err(error) => {
                    issues.push(error.to_string());
                    sections.push(Section {
                        name: entry_name,
                        path,
                        stored_size: size,
                        size,
                        compressed: false,
                        data: payload.to_vec(),
                        error: Some(error.reason().to_string()),
                    });
                }
            }
            continue;
        }

        let (data, compressed, readable_size, error) =
            read_payload(&path, &entry_name, payload, &mut issues);
        sections.push(Section {
            name: entry_name,
            path,
            stored_size: size,
            size: readable_size,
            compressed,
            data,
            error,
        });
    }

    Ok(Container {
        format: ContainerFormat::Indx,
        sections,
        operators,
        issues,
    })
}

/// Inflate a section payload when it is gzip (or named `.gz`). Returns the
/// data, whether it was compressed, the readable size, and the error reason.
fn read_payload(
    path: &str,
    name: &str,
    payload: &[u8],
    issues: &mut Vec<String>,
) -> (Vec<u8>, bool, usize, Option<String>) {
    let gzip_named = name.ends_with(".gz");
    if !gzip_magic(payload) && !gzip_named {
        return (payload.to_vec(), false, payload.len(), None);
    }
    if !gzip_magic(payload) {
        let reason = format!(
            "the section name ends with .gz but the bytes are not a gzip stream (found {})",
            describe_bytes(payload)
        );
        issues.push(format!("section {path:?}: {reason}"));
        return (Vec::new(), true, 0, Some(reason));
    }
    match crate::bgeo::gzip_decompress(payload, GZIP_LIMIT) {
        Ok(inflated) => {
            let size = inflated.len();
            (inflated, true, size, None)
        }
        Err(error) => {
            let reason = format!("gzip section could not be decompressed: {error}");
            issues.push(format!("section {path:?}: {reason}"));
            (Vec::new(), true, 0, Some(reason))
        }
    }
}

// ---- cpio archives ----------------------------------------------------------

/// Read the `(name, bytes)` files of a cpio archive. Public inside the crate
/// so the Contents reader uses the same parser as the container reader.
pub(crate) fn cpio_entries(
    archive: &str,
    bytes: &[u8],
) -> Result<Vec<(String, Vec<u8>)>, AddonError> {
    parse_cpio(archive, bytes)
}

fn parse_cpio(archive: &str, bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, AddonError> {
    let mut entries = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let rest = &bytes[pos..];
        if rest.starts_with(b"070707") {
            if rest.len() < 76 {
                return Err(AddonError::in_section(
                    archive,
                    format!("the cpio odc header at byte {pos} is truncated"),
                ));
            }
            let header = &rest[..76];
            let namesize = parse_octal(&header[59..65]).ok_or_else(|| {
                AddonError::in_section(
                    archive,
                    format!("the cpio odc header at byte {pos} has a non-octal name size"),
                )
            })?;
            let filesize = parse_octal(&header[65..76]).ok_or_else(|| {
                AddonError::in_section(
                    archive,
                    format!("the cpio odc header at byte {pos} has a non-octal file size"),
                )
            })?;
            if namesize == 0 || 76 + namesize > rest.len() || filesize > rest.len() - 76 - namesize
            {
                return Err(AddonError::in_section(
                    archive,
                    format!(
                        "the cpio odc entry at byte {pos} is truncated (name {namesize} bytes, body {filesize} bytes)"
                    ),
                ));
            }
            let raw_name = &rest[76..76 + namesize];
            let name = cpio_name(raw_name);
            let body = rest[76 + namesize..76 + namesize + filesize].to_vec();
            pos += 76 + namesize + filesize;
            if name == "TRAILER!!!" {
                break;
            }
            entries.push((name, body));
        } else if rest.starts_with(b"070701") || rest.starts_with(b"070702") {
            if rest.len() < 110 {
                return Err(AddonError::in_section(
                    archive,
                    format!("the cpio newc header at byte {pos} is truncated"),
                ));
            }
            let header = &rest[..110];
            let hex = |start: usize, end: usize| -> Option<usize> {
                let text = std::str::from_utf8(&header[start..end]).ok()?;
                usize::from_str_radix(text, 16).ok()
            };
            let filesize = hex(54, 62).ok_or_else(|| {
                AddonError::in_section(
                    archive,
                    format!("the cpio newc header at byte {pos} has a non-hex file size"),
                )
            })?;
            let namesize = hex(94, 102).ok_or_else(|| {
                AddonError::in_section(
                    archive,
                    format!("the cpio newc header at byte {pos} has a non-hex name size"),
                )
            })?;
            if namesize == 0 || 110 + namesize > rest.len() {
                return Err(AddonError::in_section(
                    archive,
                    format!(
                        "the cpio newc entry at byte {pos} is truncated (name {namesize} bytes)"
                    ),
                ));
            }
            let name = cpio_name(&rest[110..110 + namesize]);
            let body_start = pos + 110 + namesize + align4(pos + 110 + namesize);
            let body_end = body_start.saturating_add(filesize);
            if body_end > bytes.len() {
                return Err(AddonError::in_section(
                    archive,
                    format!("the cpio newc entry {name:?} at byte {pos} is truncated"),
                ));
            }
            let body = bytes[body_start..body_end].to_vec();
            pos = body_end + align4(body_end);
            if name == "TRAILER!!!" {
                break;
            }
            entries.push((name, body));
        } else if rest.starts_with(b"TRAILER!!!") {
            break;
        } else {
            return Err(AddonError::in_section(
                archive,
                format!(
                    "unexpected cpio header at byte {pos} (found {}); the archive is corrupt or uses an unsupported cpio variant",
                    describe_bytes(rest)
                ),
            ));
        }
    }
    if entries.is_empty() {
        return Err(AddonError::in_section(
            archive,
            "the cpio archive holds no section files",
        ));
    }
    Ok(entries)
}

fn cpio_name(raw: &[u8]) -> String {
    let end = raw.iter().position(|&byte| byte == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).into_owned()
}

fn parse_octal(text: &[u8]) -> Option<usize> {
    let text = std::str::from_utf8(text).ok()?.trim();
    if text.is_empty() {
        return None;
    }
    usize::from_str_radix(text, 8).ok()
}

fn align4(value: usize) -> usize {
    (4 - (value % 4)) % 4
}

/// Build a container from the `(name, bytes)` files of a legacy cpio archive.
fn cpio_container(
    entries: Vec<(String, Vec<u8>)>,
    format: ContainerFormat,
    archive_name: &str,
) -> Container {
    let mut sections = Vec::new();
    let mut operators: Vec<OperatorSections> = Vec::new();
    let mut issues = Vec::new();

    // Nested archives first: an entry that is itself an INDX or gzip/cpio
    // archive becomes an operator definition.
    let mut rest: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, body) in entries {
        if body.starts_with(b"INDX") {
            match parse_indx(&name, &body, 1) {
                Ok(inner) => {
                    operators.push(OperatorSections {
                        name: name.clone(),
                        format: ContainerFormat::Indx,
                        sections: inner.sections,
                        issues: inner.issues,
                    });
                    operators.extend(inner.operators);
                }
                Err(error) => {
                    issues.push(error.to_string());
                    sections.push(Section {
                        name: name.clone(),
                        path: name.clone(),
                        stored_size: body.len(),
                        size: body.len(),
                        compressed: false,
                        data: body,
                        error: Some(error.reason().to_string()),
                    });
                }
            }
            continue;
        }
        rest.push((name, body));
    }

    // Prefixed section files such as `Sop/op/DialogScript` group by prefix.
    let mut grouped = false;
    let mut groups: Vec<(String, Vec<Section>)> = Vec::new();
    let mut single: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, body) in rest {
        let split = name.rsplit_once('/');
        let belongs = split
            .is_some_and(|(prefix, last)| !prefix.is_empty() && is_known_operator_section(last));
        if let Some((prefix, last)) = split.filter(|_| belongs) {
            grouped = true;
            let path = name.clone();
            let (data, compressed, size, error) = read_payload(&path, last, &body, &mut issues);
            let section = Section {
                name: last.to_string(),
                path,
                stored_size: body.len(),
                size,
                compressed,
                data,
                error,
            };
            match groups.iter_mut().find(|(name, _)| name == prefix) {
                Some((_, list)) => list.push(section),
                None => groups.push((prefix.to_string(), vec![section])),
            }
        } else {
            single.push((name, body));
        }
    }
    for (prefix, sections) in groups {
        operators.push(OperatorSections {
            name: prefix,
            format,
            sections,
            issues: Vec::new(),
        });
    }

    // Flush the remaining files; plain top-level section files of one
    // operator become that operator when nothing else was grouped.
    let top_level_operator = !grouped
        && operators.is_empty()
        && !single.is_empty()
        && single
            .iter()
            .all(|(name, _)| is_known_operator_section(name));
    if top_level_operator {
        let mut operator_sections = Vec::new();
        for (name, body) in single {
            let path = name.clone();
            let (data, compressed, size, error) = read_payload(&path, &name, &body, &mut issues);
            operator_sections.push(Section {
                name,
                path,
                stored_size: body.len(),
                size,
                compressed,
                data,
                error,
            });
        }
        operators.push(OperatorSections {
            name: archive_name.to_string(),
            format,
            sections: operator_sections,
            issues: Vec::new(),
        });
    } else {
        for (name, body) in single {
            let path = name.clone();
            let (data, compressed, size, error) = read_payload(&path, &name, &body, &mut issues);
            sections.push(Section {
                name,
                path,
                stored_size: body.len(),
                size,
                compressed,
                data,
                error,
            });
        }
    }

    Container {
        format,
        sections,
        operators,
        issues,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::fixture;

    #[test]
    fn a_fixture_hda_lists_every_section_with_name_and_size() {
        let dialog = b"{\n    name fixture_op\n    label \"Fixture Op\"\n}\n";
        let python = b"def on_created(node):\n    pass\n";
        let inner = fixture::indx(&[
            ("DialogScript", dialog),
            ("Contents.gz", &fixture::gzip(b"contents bytes")),
            ("PythonModule", python),
        ]);
        let outer = fixture::indx(&[
            ("INDEX_SECTION", b"index"),
            ("houdini.hdalibrary", b""),
            ("Sop/fixture_op", &inner),
        ]);
        let container = read(&outer).expect("fixture HDA reads");
        assert_eq!(container.format, ContainerFormat::Indx);
        let names: Vec<(&str, usize)> = container
            .sections
            .iter()
            .map(|section| (section.name.as_str(), section.stored_size))
            .collect();
        assert_eq!(
            names,
            vec![
                ("INDEX_SECTION", 5),
                ("houdini.hdalibrary", 0),
                ("Sop/fixture_op", inner.len()),
            ]
        );
        assert_eq!(container.operators.len(), 1);
        let operator = &container.operators[0];
        assert_eq!(operator.name, "Sop/fixture_op");
        let sections: Vec<(&str, usize, usize, bool)> = operator
            .sections
            .iter()
            .map(|section| {
                (
                    section.name.as_str(),
                    section.stored_size,
                    section.size,
                    section.compressed,
                )
            })
            .collect();
        assert_eq!(
            sections,
            vec![
                ("DialogScript", dialog.len(), dialog.len(), false),
                (
                    "Contents.gz",
                    outer_contents_len(&operator.sections[1]),
                    14,
                    true
                ),
                ("PythonModule", python.len(), python.len(), false),
            ]
        );
        assert_eq!(operator.sections[0].path, "Sop/fixture_op/DialogScript");
        assert_eq!(
            operator.sections[0].text().as_deref(),
            Some(std::str::from_utf8(dialog).unwrap())
        );
        assert_eq!(
            operator.sections[1].text().as_deref(),
            Some("contents bytes")
        );
        assert!(operator.sections[2].is_handler());
        assert!(
            container.all_issues().is_empty(),
            "{:?}",
            container.all_issues()
        );
    }

    fn outer_contents_len(section: &Section) -> usize {
        // The gzip stream's stored size is what the inner archive holds.
        section.stored_size
    }

    #[test]
    fn a_legacy_gzip_cpio_hda_groups_prefixed_sections() {
        let dialog = b"{\n    name legacy_op\n    label \"Legacy Op\"\n}\n";
        let contents = fixture::gzip(b"legacy contents");
        let module = b"x = 1\n";
        let archive = fixture::gzip(&fixture::cpio_odc(&[
            ("Sop/legacy_op/DialogScript", dialog),
            ("Sop/legacy_op/Contents.gz", &contents),
            ("Sop/legacy_op/PythonModule", module),
            ("INDEX_SECTION", b"index"),
        ]));
        let container = read(&archive).expect("legacy gzip/cpio HDA reads");
        assert_eq!(container.format, ContainerFormat::GzipCpio);
        assert_eq!(container.sections.len(), 1);
        assert_eq!(container.sections[0].name, "INDEX_SECTION");
        assert_eq!(container.operators.len(), 1);
        let operator = &container.operators[0];
        assert_eq!(operator.name, "Sop/legacy_op");
        let names: Vec<&str> = operator
            .sections
            .iter()
            .map(|section| section.name.as_str())
            .collect();
        assert_eq!(names, vec!["DialogScript", "Contents.gz", "PythonModule"]);
        assert_eq!(operator.sections[1].size, "legacy contents".len());
        assert_eq!(
            operator.sections[1].text().as_deref(),
            Some("legacy contents")
        );
        assert!(
            container.all_issues().is_empty(),
            "{:?}",
            container.all_issues()
        );
    }

    #[test]
    fn a_plain_cpio_with_top_level_sections_is_one_operator() {
        let archive = fixture::cpio_odc(&[
            ("DialogScript", b"dialog"),
            ("Contents", b"contents"),
            ("OnCreated", b"print('created')"),
        ]);
        let container = read(&archive).expect("cpio HDA reads");
        assert_eq!(container.format, ContainerFormat::Cpio);
        assert_eq!(container.operators.len(), 1);
        let names: Vec<&str> = container.operators[0]
            .sections
            .iter()
            .map(|section| section.name.as_str())
            .collect();
        assert_eq!(names, vec!["DialogScript", "Contents", "OnCreated"]);
    }

    #[test]
    fn a_newc_cpio_archive_reads_its_sections() {
        let archive = fixture::gzip(&fixture::cpio_newc(&[
            ("Sop/newc_op/DialogScript", b"newc dialog"),
            ("Sop/newc_op/Help", b"newc help text"),
        ]));
        let container = read(&archive).expect("newc cpio HDA reads");
        assert_eq!(container.operators.len(), 1);
        let operator = &container.operators[0];
        assert_eq!(operator.name, "Sop/newc_op");
        assert_eq!(
            operator.sections[1].text().as_deref(),
            Some("newc help text")
        );
    }

    #[test]
    fn an_unknown_file_gives_a_clear_error_without_panicking() {
        let error = read(b"this is not a Houdini asset").expect_err("unknown format is an error");
        assert!(!error.names_section());
        let text = error.to_string();
        assert!(text.contains("unknown add-on file format"), "{text}");
        assert!(text.contains("this is not"), "{text}");

        let empty = read(b"").expect_err("an empty file is an error");
        assert!(empty.to_string().contains("empty"), "{empty}");
    }

    #[test]
    fn a_corrupt_indx_table_names_the_section() {
        let mut bytes = fixture::indx(&[("DialogScript", b"{}")]);
        // Truncate the table in the middle of the first entry.
        bytes.truncate(20);
        let error = read(&bytes).expect_err("a truncated table is an error");
        assert!(error.names_section(), "{error}");
        assert_eq!(error.section.as_deref(), Some("archive"));
        let text = error.to_string();
        assert!(text.contains("section \"archive\""), "{text}");
        assert!(
            text.contains("truncated") || text.contains("invalid"),
            "{text}"
        );

        // An entry whose offset points past the end of the file is an error
        // on that entry, named by its section path.
        let mut bad = fixture::indx(&[("DialogScript", b"{}")]);
        let name_len_pos = 16;
        let name_len = be_u32(&bad, name_len_pos).unwrap() as usize;
        let offset_pos = name_len_pos + 4 + name_len;
        bad[offset_pos..offset_pos + 4].copy_from_slice(&9999u32.to_be_bytes());
        let container = read(&bad).expect("the table still parses");
        assert!(container.sections[0].error.is_some());
        let issue = container.sections[0].issue().unwrap();
        assert!(issue.contains("section \"DialogScript\""), "{issue}");
        assert!(container.all_issues()[0].contains("DialogScript"));
    }

    #[test]
    fn a_corrupt_gzip_section_is_reported_with_its_name_and_the_rest_still_reads() {
        let good = b"module code\n";
        let inner = fixture::indx(&[
            ("DialogScript", b"{ name op }"),
            (
                "Contents.gz",
                &[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0, 0xff, 1, 2, 3, 4],
            ),
            ("PythonModule", good),
        ]);
        let outer = fixture::indx(&[("Sop/op", &inner)]);
        let container = read(&outer).expect("the container reads with a section error");
        let operator = &container.operators[0];
        let contents = &operator.sections[1];
        assert_eq!(contents.path, "Sop/op/Contents.gz");
        assert!(contents.compressed);
        let error = contents.error.as_ref().expect("gzip error recorded");
        assert!(error.contains("gzip"), "{error}");
        let issue = contents.issue().unwrap();
        assert!(issue.contains("section \"Sop/op/Contents.gz\""), "{issue}");
        // The other sections are still readable.
        assert_eq!(
            operator.sections[2].text().as_deref(),
            Some("module code\n")
        );
        let issues = container.all_issues();
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("Sop/op/Contents.gz")),
            "{issues:?}"
        );
    }

    #[test]
    fn a_corrupt_cpio_archive_names_the_section() {
        let mut archive = fixture::cpio_odc(&[("Sop/op/DialogScript", b"dialog")]);
        // Break the second header (the trailer) so the reader hits garbage.
        let trailer = archive
            .windows(6)
            .position(|window| window == b"070707")
            .and_then(|first| {
                archive[first + 6..]
                    .windows(6)
                    .position(|window| window == b"070707")
                    .map(|second| first + 6 + second)
            });
        let trailer = trailer.unwrap_or(archive.len());
        archive.truncate(trailer);
        archive.extend_from_slice(b"garbage bytes that are not cpio");
        let error = read(&archive).expect_err("corrupt cpio is an error");
        assert!(error.names_section(), "{error}");
        assert!(error.to_string().contains("section \"archive\""), "{error}");
        assert!(
            error.to_string().contains("unexpected cpio header"),
            "{error}"
        );
    }

    #[test]
    fn a_gzip_archive_that_is_not_cpio_or_indx_is_rejected() {
        let bytes = fixture::gzip(b"plain text inside a gzip stream");
        let error = read(&bytes).expect_err("not an add-on archive");
        assert!(!error.names_section());
        let text = error.to_string();
        assert!(text.contains("unknown add-on file format"), "{text}");
        assert!(text.contains("gzip stream inflated"), "{text}");
    }

    #[test]
    fn a_section_named_gz_must_hold_a_gzip_stream() {
        let inner = fixture::indx(&[("Contents.gz", b"plain, not gzip")]);
        let outer = fixture::indx(&[("Sop/op", &inner)]);
        let container = read(&outer).expect("container reads");
        let contents = &container.operators[0].sections[0];
        assert!(
            contents
                .error
                .as_ref()
                .is_some_and(|error| error.contains("not a gzip stream"))
        );
        assert!(contents.issue().unwrap().contains("Sop/op/Contents.gz"));
    }
}

/// A plain-text listing of every section with its name and size, for
/// `stream addons sections <file>`.
pub fn describe(container: &Container) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "{} · {} section(s)\n",
        container.format.label(),
        container.section_count()
    ));
    for section in &container.sections {
        out.push_str(&format!("  {}\n", describe_section(section)));
    }
    for operator in &container.operators {
        out.push_str(&format!(
            "operator {} · {} · {} section(s)\n",
            operator.name,
            operator.format.label(),
            operator.sections.len()
        ));
        for section in &operator.sections {
            out.push_str(&format!("  {}\n", describe_section(section)));
        }
    }
    let issues = container.all_issues();
    if !issues.is_empty() {
        out.push_str("errors:\n");
        for issue in &issues {
            out.push_str(&format!("  {issue}\n"));
        }
    }
    out
}

fn describe_section(section: &Section) -> String {
    let sizes = if section.compressed {
        format!(
            "{} ({}) stored · {} unpacked",
            format_size(section.stored_size),
            section.stored_size,
            format_size(section.size)
        )
    } else {
        format!(
            "{} ({} bytes)",
            format_size(section.size),
            section.stored_size
        )
    };
    match &section.error {
        Some(reason) => format!("{}  {sizes}  · unreadable: {reason}", section.name),
        None => format!("{}  {sizes}", section.name),
    }
}

fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}
