//! Everything that differs between operating systems. Each file provides the
//! same items; nothing outside this module may use `cfg(target_os)`.

use std::fs;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod unix;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// `s` in the system's legacy code page (the "ANSI" one on Windows), or
/// `None` when that is the same as UTF-8 or some character has no exact
/// form there. 7-Zip on Windows decrypts ZIP entries with a password in it.
#[cfg(not(windows))]
pub fn ansi_bytes(_s: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
compile_error!("HatchZip has no platform module for this system yet; add one in src/platform/");

/// Path bytes for record hashing and comparison; folds case only when the
/// folder ignores it. The path is resolved against what is on disk first,
/// so two spellings of one archive, through a symlink or a shortened form,
/// give one key and a run started through one resumes through the other.
pub fn path_key(path: &Path) -> Vec<u8> {
    let resolved = resolved(path);
    let dir = resolved
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(crate::fsutil::existing_ancestor)
        .unwrap_or_else(|| crate::fsutil::existing_ancestor(&resolved));
    path_key_with(&resolved, ignores_case(&dir))
}

/// The same without resolving, which is what records written before paths
/// were resolved are keyed on, so they are still found and removed.
pub(crate) fn lexical_path_key(path: &Path) -> Vec<u8> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(crate::fsutil::existing_ancestor)
        .unwrap_or_else(|| crate::fsutil::existing_ancestor(path));
    path_key_with(path, ignores_case(&dir))
}

/// `path` with its symlinked and shortened parts resolved against what is
/// on disk: the nearest part that exists is canonicalized and the rest,
/// which may not, is appended as it is written. What cannot be resolved
/// keeps the plain absolute form.
fn resolved(path: &Path) -> PathBuf {
    use std::path::Component;

    let Ok(plain) = std::path::absolute(path) else {
        return path.to_path_buf();
    };
    if let Ok(c) = fs::canonicalize(&plain) {
        return c;
    }
    // A `..` over a part that is not there cannot be resolved from what
    // is on disk; comparing the plain form is the honest answer.
    if plain
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return plain;
    }
    let mut existing = plain.clone();
    let mut missing = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name().map(|n| n.to_os_string()) else {
            break;
        };
        if !existing.pop() {
            break;
        }
        missing.push(name);
    }
    match fs::canonicalize(&existing) {
        Ok(mut c) => {
            for name in missing.iter().rev() {
                c.push(name);
            }
            c
        }
        Err(_) => plain,
    }
}

fn path_key_with(path: &Path, fold: bool) -> Vec<u8> {
    if fold {
        path.to_string_lossy().to_lowercase().into_bytes()
    } else {
        path.as_os_str().as_encoded_bytes().to_vec()
    }
}

/// The overlap is what the next punch steps back to free the block the last
/// one kept, so it can never exceed the margin the space estimate reserves.
#[cfg(test)]
mod punch_tests {
    #[test]
    fn the_overlap_fits_inside_the_margin() {
        let dir = std::env::temp_dir();
        let margin = super::punch_margin(&dir);
        let overlap = super::punch_overlap(&dir);
        assert!(overlap > 0, "the overlap is {overlap}");
        assert!(overlap <= margin, "overlap {overlap} > margin {margin}");
    }

    #[test]
    fn path_key_folds_only_when_asked() {
        let p = super::Path::new("/tmp/Game.zip");
        assert_eq!(super::path_key_with(p, true), b"/tmp/game.zip");
        assert_eq!(super::path_key_with(p, false), b"/tmp/Game.zip");
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// Every filesystem a Linux test run lands on (ext4, XFS, btrfs, tmpfs)
    /// can punch holes, so a probe that says otherwise is broken.
    #[test]
    fn linux_temp_dirs_can_punch() {
        assert!(crate::fsutil::can_punch(&std::env::temp_dir()));
    }

    /// CI runs on ext4, so there a no would be a bug, and the tests that
    /// extract names that differ only in case would quietly test the refusal
    /// instead. A build root on overlayfs or ZFS is rightly unknown.
    #[test]
    fn ci_temp_dirs_keep_case_apart() {
        if std::env::var_os("HATCHZIP_EXPECT_PUNCH").is_some() {
            assert!(super::case_sensitive(&std::env::temp_dir()));
            assert!(!super::ignores_case(&std::env::temp_dir()));
        }
    }
}
