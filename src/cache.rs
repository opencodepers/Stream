//! A per-frame geometry cache on disk.
//!
//! Each frame is one JSON `.sim` file. A cache write fills a missing frame; a
//! later cook reads the same file back, so scrubbing resumes instead of
//! rebuilding from frame 1. A retime offset selects another cached frame.
//! Errors are kept in a thread-local slot for the parameter pane.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use crate::geometry::Geometry;

thread_local! {
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn last_error() -> Option<String> {
    LAST_ERROR.with(|error| error.borrow().clone())
}

pub fn clear_last_error() {
    LAST_ERROR.with(|error| *error.borrow_mut() = None);
}

fn record(error: String) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = Some(error));
}

/// The file for one frame: `<directory>/sim.0001.sim`.
pub fn cache_path(directory: &str, frame: i32) -> Result<PathBuf, String> {
    let directory = directory.trim();
    if directory.is_empty() {
        return Err("File Cache needs a cache directory; the path is empty".to_string());
    }
    Ok(Path::new(directory).join(format!("sim.{frame:04}.sim")))
}

/// Read a cached frame without writing anything. `Ok(None)` means the file
/// does not exist yet.
pub fn read_cached(directory: &str, frame: i32) -> Result<Option<Geometry>, String> {
    let path = cache_path(directory, frame)?;
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("File Cache could not read {}: {error}", path.display()))?;
    let geometry = serde_json::from_str(&text).map_err(|error| {
        format!(
            "File Cache found a damaged cache file {}: {error}",
            path.display()
        )
    })?;
    Ok(Some(geometry))
}

/// Read the cached geometry for `frame`, or write the input there when the file
/// is absent. `write` false means read only and a missing file is an error.
pub fn file_cache(
    geometry: &Geometry,
    directory: &str,
    frame: i32,
    retime: i32,
    write: bool,
) -> Result<Geometry, String> {
    let frame = frame.saturating_add(retime);
    let path = cache_path(directory, frame)?;
    if path.exists() {
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("File Cache could not read {}: {error}", path.display()))?;
        let geometry = serde_json::from_str(&text).map_err(|error| {
            format!(
                "File Cache found a damaged cache file {}: {error}",
                path.display()
            )
        })?;
        clear_last_error();
        return Ok(geometry);
    }
    if !write {
        return Err(format!(
            "File Cache has no cache for frame {frame} at {}; turn Write on to fill it",
            path.display()
        ));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("File Cache could not make {}: {error}", parent.display()))?;
    }
    let text = serde_json::to_string(geometry)
        .map_err(|error| format!("File Cache could not encode frame {frame}: {error}"))?;
    std::fs::write(&path, text)
        .map_err(|error| format!("File Cache could not write {}: {error}", path.display()))?;
    clear_last_error();
    Ok(geometry.clone())
}

pub fn record_last_error(error: &str) {
    record(error.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    fn scratch(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("stream-cache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn a_frame_is_written_then_read_back() {
        let directory = scratch("roundtrip");
        let mut first = Geometry::new();
        first.add_point(Vec3::new(1.0, 2.0, 3.0), Vec3::Y, Vec3::ONE, 1.0);
        let written =
            file_cache(&first, directory.to_str().unwrap(), 12, 0, true).expect("write frame");
        assert_eq!(written.positions[0], Vec3::new(1.0, 2.0, 3.0));
        assert!(directory.join("sim.0012.sim").exists());

        first.positions[0] = Vec3::new(9.0, 9.0, 9.0);
        let read = file_cache(&first, directory.to_str().unwrap(), 12, 0, true)
            .expect("read cached frame");
        assert_eq!(read.positions[0], Vec3::new(1.0, 2.0, 3.0));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn retime_reads_another_frame() {
        let directory = scratch("retime");
        let mut geometry = Geometry::new();
        geometry.add_point(Vec3::ZERO, Vec3::Y, Vec3::ONE, 1.0);
        file_cache(&geometry, directory.to_str().unwrap(), 20, 0, true).expect("frame 20");
        geometry.positions[0] = Vec3::X;
        file_cache(&geometry, directory.to_str().unwrap(), 24, 0, true).expect("frame 24");

        let cached = file_cache(&geometry, directory.to_str().unwrap(), 20, 4, false)
            .expect("retime to frame 24");
        assert_eq!(cached.positions[0], Vec3::X);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_missing_read_names_the_file() {
        let directory = scratch("missing");
        let geometry = Geometry::new();
        let error = file_cache(&geometry, directory.to_str().unwrap(), 3, 0, false)
            .expect_err("missing cache");
        assert!(error.contains("sim.0003.sim"), "{error}");
        assert!(error.contains("frame 3"), "{error}");
        assert!(!directory.exists());
    }

    #[test]
    fn an_empty_path_is_an_error() {
        let error = file_cache(&Geometry::new(), "  ", 1, 0, true).expect_err("empty path");
        assert!(error.contains("empty"), "{error}");
    }
}
