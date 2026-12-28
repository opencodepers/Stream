//! Installed add-on store.
//!
//! On desktop the store is `~/.stream/addons` (override with
//! `STREAM_ADDONS_DIR`). Each install copies the original `.hda` / `.otl` file
//! into `files/` and writes the operator definitions read from it into
//! `registry.json`, so `list` and the panes work without re-reading the file.
//! The browser build keeps the same list in memory for the session only.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::operator::AddonOperator;

pub const REGISTRY_FILE: &str = "registry.json";
pub const FILES_DIR: &str = "files";

/// One installed add-on asset: the original file plus what Stream read of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstalledAsset {
    /// Stable id: operator slug plus a short hash of the file.
    pub id: String,
    /// Original file name, for example `dannis_resample.hda`.
    pub file_name: String,
    /// Container format label, for example `INDX index`.
    pub format: String,
    /// Size of the original file in bytes.
    pub bytes: usize,
    /// Unix seconds when the asset was installed (0 in the browser).
    pub installed_at: u64,
    /// Operator definitions read from the asset.
    pub operators: Vec<AddonOperator>,
    /// Container-level issues (sections that could not be read).
    #[serde(default)]
    pub issues: Vec<String>,
    /// Where the file came from when installed from a path.
    #[serde(default)]
    pub source: String,
}

impl InstalledAsset {
    /// The first operator, or the one with the given type name.
    pub fn operator(&self, type_name: &str) -> Option<&AddonOperator> {
        self.operators
            .iter()
            .find(|operator| operator.type_name == type_name)
            .or_else(|| self.operators.first())
    }

    /// How many parameters the asset's operators promote.
    pub fn promoted_count(&self) -> usize {
        self.operators
            .iter()
            .map(|operator| {
                operator
                    .params
                    .iter()
                    .filter(|param| param.promoted)
                    .count()
            })
            .sum()
    }
}

/// The store folder (`STREAM_ADDONS_DIR`, else `~/.stream/addons`). None in the
/// browser build, which has no file system.
pub fn store_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("STREAM_ADDONS_DIR") {
        let dir = dir.trim().to_string();
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    platform_dir()
}

#[cfg(not(target_arch = "wasm32"))]
fn platform_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))?;
    Some(home.join(".stream").join("addons"))
}

#[cfg(target_arch = "wasm32")]
fn platform_dir() -> Option<PathBuf> {
    None
}

/// True when installs survive a reload (desktop file store).
pub fn is_persistent() -> bool {
    cfg!(not(target_arch = "wasm32"))
}

/// Where the store lives, for panes and CLI output.
pub fn dir_label() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        "browser memory (this session only)".to_string()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        store_dir()
            .map(|dir| dir.display().to_string())
            .unwrap_or_else(|| "~/.stream/addons".to_string())
    }
}

fn extension(file_name: &str) -> String {
    match Path::new(file_name)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| extension.to_ascii_lowercase())
        .as_deref()
    {
        Some("otl") => ".otl".to_string(),
        _ => ".hda".to_string(),
    }
}

fn stored_file_name(asset: &InstalledAsset) -> String {
    format!("{}{}", asset.id, extension(&asset.file_name))
}

/// A file-system safe slug such as `dannis-resample-10` for an operator type.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(32).collect();
    if out.is_empty() {
        "addon".to_string()
    } else {
        out
    }
}

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut hash = 0x811c_9dc5u32;
    for &byte in bytes {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0191);
    }
    hash
}

fn asset_id(type_name: &str, file_name: &str, bytes: &[u8]) -> String {
    let mut seed = Vec::with_capacity(bytes.len() + file_name.len());
    seed.extend_from_slice(file_name.as_bytes());
    seed.extend_from_slice(bytes);
    format!("{}-{:08x}", slug(type_name), fnv1a(&seed))
}

#[cfg(not(target_arch = "wasm32"))]
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(target_arch = "wasm32")]
fn now_secs() -> u64 {
    0
}

/// Read the operators out of a file's bytes and build the asset record.
fn build_asset(file_name: &str, bytes: &[u8]) -> Result<InstalledAsset, String> {
    if bytes.is_empty() {
        return Err(format!("{file_name}: the file is empty"));
    }
    let (container, operators) =
        super::read_operators(bytes, file_name).map_err(|error| format!("{file_name}: {error}"))?;
    if operators.is_empty() {
        return Err(format!(
            "{file_name}: no operator definition was found ({} section(s) were read, none holds a readable operator)",
            container.sections.len()
        ));
    }
    let first = &operators[0];
    Ok(InstalledAsset {
        id: asset_id(&first.type_name, file_name, bytes),
        file_name: file_name.to_string(),
        format: container.format.label().to_string(),
        bytes: bytes.len(),
        installed_at: now_secs(),
        operators,
        issues: container.issues.clone(),
        source: String::new(),
    })
}

/// The installed asset that already provides one of `operators`' type names.
fn duplicate_of<'a>(
    installed: &'a [InstalledAsset],
    operators: &[AddonOperator],
) -> Option<(&'a InstalledAsset, String)> {
    for asset in installed {
        for existing in &asset.operators {
            if operators
                .iter()
                .any(|operator| operator.type_name == existing.type_name)
            {
                return Some((asset, existing.type_name.clone()));
            }
        }
    }
    None
}

fn duplicate_error(file_name: &str, existing: &InstalledAsset, type_name: &str) -> String {
    format!(
        "{file_name}: operator '{type_name}' is already installed as {} ({}); remove it first",
        existing.id, existing.file_name
    )
}

fn matches_target(asset: &InstalledAsset, target: &str) -> bool {
    asset.id == target
        || asset.file_name == target
        || asset
            .operators
            .iter()
            .any(|operator| operator.type_name == target || operator.script_name == target)
}

#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::*;

    pub(super) fn registry_path(dir: &Path) -> PathBuf {
        dir.join(REGISTRY_FILE)
    }

    pub(super) fn stored_path(dir: &Path, asset: &InstalledAsset) -> PathBuf {
        dir.join(FILES_DIR).join(stored_file_name(asset))
    }

    /// Read `registry.json` in `dir`. A missing registry is an empty list; a
    /// corrupt one is reported, never silently discarded.
    pub(super) fn list_in(dir: &Path) -> Result<Vec<InstalledAsset>, String> {
        let path = registry_path(dir);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(format!("could not read {}: {error}", path.display())),
        };
        serde_json::from_str::<Vec<InstalledAsset>>(&text)
            .map_err(|error| format!("{} is not a valid add-on registry: {error}", path.display()))
    }

    pub(super) fn save_in(dir: &Path, assets: &[InstalledAsset]) -> Result<(), String> {
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("could not make {}: {error}", dir.display()))?;
        let path = registry_path(dir);
        let text = serde_json::to_string_pretty(assets).map_err(|error| error.to_string())?;
        let temp = dir.join("registry.json.tmp");
        std::fs::write(&temp, text)
            .map_err(|error| format!("could not write {}: {error}", temp.display()))?;
        std::fs::rename(&temp, &path)
            .map_err(|error| format!("could not write {}: {error}", path.display()))
    }

    pub(super) fn list() -> Vec<InstalledAsset> {
        store_dir()
            .and_then(|dir| list_in(&dir).ok())
            .unwrap_or_default()
    }

    pub(super) fn install_in(
        dir: &Path,
        file_name: &str,
        bytes: &[u8],
        source: &str,
    ) -> Result<InstalledAsset, String> {
        let mut asset = build_asset(file_name, bytes)?;
        let mut installed = list_in(dir)?;
        if let Some((existing, type_name)) = duplicate_of(&installed, &asset.operators) {
            return Err(duplicate_error(file_name, existing, &type_name));
        }
        let files = dir.join(FILES_DIR);
        std::fs::create_dir_all(&files)
            .map_err(|error| format!("could not make {}: {error}", files.display()))?;
        let stored = stored_path(dir, &asset);
        std::fs::write(&stored, bytes)
            .map_err(|error| format!("could not write {}: {error}", stored.display()))?;
        asset.source = source.to_string();
        installed.push(asset.clone());
        save_in(dir, &installed)?;
        Ok(asset)
    }

    pub(super) fn remove_in(dir: &Path, target: &str) -> Result<InstalledAsset, String> {
        let mut installed = list_in(dir)?;
        let Some(position) = installed
            .iter()
            .position(|asset| matches_target(asset, target))
        else {
            return Err(format!(
                "no installed add-on matches {target:?}; use an id, file name or operator type from 'stream addons list'"
            ));
        };
        let removed = installed.remove(position);
        let stored = stored_path(dir, &removed);
        match std::fs::remove_file(&stored) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!("could not remove {}: {error}", stored.display()));
            }
        }
        save_in(dir, &installed)?;
        Ok(removed)
    }

    pub(super) fn dir_label() -> String {
        store_dir()
            .map(|dir| dir.display().to_string())
            .unwrap_or_else(|| "~/.stream/addons".to_string())
    }

    pub(super) fn stored_path_for(asset: &InstalledAsset) -> Option<PathBuf> {
        store_dir().map(|dir| stored_path(&dir, asset))
    }
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::*;

    static MEMORY: std::sync::Mutex<Vec<InstalledAsset>> = std::sync::Mutex::new(Vec::new());

    pub(super) fn list() -> Vec<InstalledAsset> {
        MEMORY.lock().map(|guard| guard.clone()).unwrap_or_default()
    }

    pub(super) fn install_bytes(file_name: &str, bytes: &[u8]) -> Result<InstalledAsset, String> {
        let asset = build_asset(file_name, bytes)?;
        let mut installed = MEMORY
            .lock()
            .map_err(|_| "add-on store is busy".to_string())?;
        if let Some((existing, type_name)) = duplicate_of(&installed, &asset.operators) {
            return Err(duplicate_error(file_name, existing, &type_name));
        }
        installed.push(asset.clone());
        Ok(asset)
    }

    pub(super) fn remove(target: &str) -> Result<InstalledAsset, String> {
        let mut installed = MEMORY
            .lock()
            .map_err(|_| "add-on store is busy".to_string())?;
        let Some(position) = installed
            .iter()
            .position(|asset| matches_target(asset, target))
        else {
            return Err(format!(
                "no installed add-on matches {target:?}; use an id, file name or operator type from 'stream addons list'"
            ));
        };
        Ok(installed.remove(position))
    }

    pub(super) fn dir_label() -> String {
        "browser memory (this session only)".to_string()
    }

    pub(super) fn stored_path_for(_asset: &InstalledAsset) -> Option<PathBuf> {
        None
    }
}

/// Build the asset record for file bytes without installing anything. Used by
/// the browser upload flow and by in-memory demo and docs shots.
pub fn asset_from_bytes(file_name: &str, bytes: &[u8]) -> Result<InstalledAsset, String> {
    build_asset(file_name, bytes)
}

/// Every installed asset in install order.
pub fn list() -> Vec<InstalledAsset> {
    imp::list()
}

/// The path of the stored copy of the original file, when the store is on disk.
pub fn stored_path(asset: &InstalledAsset) -> Option<PathBuf> {
    imp::stored_path_for(asset)
}

/// Install an add-on from file bytes. The original file is kept in the store;
/// the registry records the operator definitions read from it.
#[cfg(not(target_arch = "wasm32"))]
pub fn install_bytes(file_name: &str, bytes: &[u8]) -> Result<InstalledAsset, String> {
    let dir = store_dir().ok_or_else(|| "no add-on store folder is available".to_string())?;
    imp::install_in(&dir, file_name, bytes, "")
}

/// Install an add-on from file bytes into the in-memory browser store.
#[cfg(target_arch = "wasm32")]
pub fn install_bytes(file_name: &str, bytes: &[u8]) -> Result<InstalledAsset, String> {
    imp::install_bytes(file_name, bytes)
}

/// Install an add-on from a file path (desktop only).
#[cfg(not(target_arch = "wasm32"))]
pub fn install_file(path: &Path) -> Result<InstalledAsset, String> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{}: the path has no file name", path.display()))?;
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let dir = store_dir().ok_or_else(|| "no add-on store folder is available".to_string())?;
    let asset = imp::install_in(&dir, file_name, &bytes, &path.display().to_string())?;
    Ok(asset)
}

/// Remove an installed asset by id, file name or operator type name. Returns
/// the removed record and deletes the stored copy of the original file.
pub fn remove(target: &str) -> Result<InstalledAsset, String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("usage: stream addons remove <id|file name|operator type>".to_string());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let dir = store_dir().ok_or_else(|| "no add-on store folder is available".to_string())?;
        imp::remove_in(&dir, target)
    }
    #[cfg(target_arch = "wasm32")]
    {
        imp::remove(target)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::addons::fixture;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("stream-addons-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn install_copies_the_original_file_keeps_definitions_and_removes_cleanly() {
        let dir = temp_dir("install");
        let hda = fixture::indx(&[
            (
                "DialogScript",
                fixture::sample_dialog().as_bytes(),
            ),
            (
                "Contents.gz",
                &fixture::contents_gz(&[
                    ("node_type", b"Sop\n"),
                    ("hdaroot.init", b"type = fixture::sop::1.0\n"),
                    (
                        "hdaroot.def",
                        b"outputsNamed3\n{\n0 \"output1\"\n}\ninputsNamed3\n{\n0 \tnull1 0 1 \"input1\"\n}\n",
                    ),
                    (
                        "hdaroot/child.chn",
                        b"channel width {\n  segment { length = 0 value = 1 2.5 expr = ch(\\\"../width\\\") }\n}\n",
                    ),
                ]),
            ),
        ]);
        let asset = imp::install_in(&dir, "fixture.hda", &hda, "/tmp/fixture.hda").unwrap();
        assert!(asset.id.starts_with("fixture-sop-1-0-"), "{}", asset.id);
        assert_eq!(asset.file_name, "fixture.hda");
        assert_eq!(asset.bytes, hda.len());
        assert_eq!(asset.source, "/tmp/fixture.hda");
        assert_eq!(asset.format, "INDX index");
        assert_eq!(asset.operators.len(), 1);
        assert_eq!(asset.operators[0].label, "Fixture Operator");
        assert!(asset.operators[0].params.iter().any(|param| param.promoted));

        // The original file is kept byte for byte and the registry is on disk.
        let stored = imp::stored_path(&dir, &asset);
        assert_eq!(std::fs::read(&stored).unwrap(), hda);
        assert!(stored.extension().and_then(|ext| ext.to_str()) == Some("hda"));
        let listed = imp::list_in(&dir).unwrap();
        assert_eq!(listed, vec![asset.clone()]);
        assert!(
            !std::fs::read_to_string(dir.join(REGISTRY_FILE))
                .unwrap()
                .is_empty()
        );

        // Installing the same operator again is refused and names the holder.
        let again = imp::install_in(&dir, "copy.hda", &hda, "").unwrap_err();
        assert!(again.contains("already installed as"), "{again}");
        assert!(again.contains(&asset.id), "{again}");

        // Removing by operator type deletes both the record and the stored file.
        let removed = imp::remove_in(&dir, "fixture::sop::1.0").unwrap();
        assert_eq!(removed.id, asset.id);
        assert!(imp::list_in(&dir).unwrap().is_empty());
        assert!(!stored.exists());
        let missing = imp::remove_in(&dir, "fixture::sop::1.0").unwrap_err();
        assert!(missing.contains("no installed add-on matches"), "{missing}");
    }

    #[test]
    fn an_unreadable_file_or_a_corrupt_registry_gives_a_clear_error() {
        let dir = temp_dir("errors");
        let error = imp::install_in(&dir, "notes.txt", b"just some text", "").unwrap_err();
        assert!(error.contains("notes.txt"), "{error}");
        let error = imp::install_in(&dir, "empty.hda", b"", "").unwrap_err();
        assert!(
            error.contains("empty.hda") && error.contains("empty"),
            "{error}"
        );
        // A plain archive with no operator sections is not installable.
        let plain = fixture::indx(&[("Help", b"nothing here")]);
        let error = imp::install_in(&dir, "plain.hda", &plain, "").unwrap_err();
        assert!(
            error.contains("no operator definition was found"),
            "{error}"
        );
        // A corrupt registry is reported, not treated as empty.
        std::fs::write(dir.join(REGISTRY_FILE), b"{not json").unwrap();
        let error = imp::list_in(&dir).unwrap_err();
        assert!(error.contains("not a valid add-on registry"), "{error}");
        let error = imp::install_in(&dir, "fixture.hda", &fixture::trial_hda(), "").unwrap_err();
        assert!(error.contains("not a valid add-on registry"), "{error}");
    }

    #[test]
    fn the_trial_asset_installs_with_promoted_parameters() {
        let dir = temp_dir("trial");
        let asset = imp::install_in(&dir, "stream_trial.hda", &fixture::trial_hda(), "").unwrap();
        assert!(asset.id.starts_with("stream-trial-1-0-"), "{}", asset.id);
        let operator = &asset.operators[0];
        assert_eq!(operator.type_name, "stream::trial::1.0");
        assert_eq!(operator.label, "Trial Operator");
        let promoted: Vec<&str> = operator
            .params
            .iter()
            .filter(|param| param.promoted)
            .map(|param| param.name.as_str())
            .collect();
        assert_eq!(promoted, vec!["amount", "segments", "twist"]);
        // The committed example is the same asset a user installs.
        let example = include_bytes!("../../examples/addons/stream_trial.hda");
        assert_eq!(example.as_slice(), fixture::trial_hda().as_slice());
    }
}
