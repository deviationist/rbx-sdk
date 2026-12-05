//! The target guard every library edit shares (feature `write`): the copy
//! a write may go to, checked before anything is written
//! (`docs/library-edits.md`, *The target*). It only lists, stats and
//! compares paths; it writes nothing.
//!
//! `add_track` adds its own share-folder checks after it; `edit_track`
//! writes no share folder and takes the guard as it is.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::library::open;

/// The refusal message of a read-only call (`docs/access.md`).
pub(super) const READ_ONLY_MESSAGE: &str =
    "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)";

/// Files rekordbox keeps beside its own `master.db` (compared ignoring
/// case): its playlist selections (`masterPlaylists6.xml`,
/// `automixPlaylist6.xml`) and its other databases. Beside a target they
/// mean a library in use, not a copy. Its rotating backups
/// (`master.backup*.db`) are matched by pattern.
const LIBRARY_FILES: [&str; 4] = [
    "masterplaylists6.xml",
    "automixplaylist6.xml",
    "networkanalyze6.db",
    "networkrecommend.db",
];

/// Why a target is refused. Each edit gives it its own refusal reason of
/// the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    /// `not_at_rest`: the folder shows a library in use.
    NotAtRest,
    /// `target_unsafe`: not a plain copy the caller owns.
    Unsafe,
}

/// A target refused, and why in words.
#[derive(Debug)]
pub(super) struct Refusal {
    pub problem: Problem,
    pub message: String,
}

fn unsafe_target(message: impl Into<String>) -> Refusal {
    Refusal {
        problem: Problem::Unsafe,
        message: message.into(),
    }
}

/// The folder a `master.db` sits in.
pub(super) fn folder_of(master_db: &Path) -> PathBuf {
    match master_db.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// A file name that says the folder's library is in use: an SQLite
/// companion of any database, or one of rekordbox's own library files.
fn in_use_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    ["-wal", "-shm", "-journal"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
        || LIBRARY_FILES.contains(&lower.as_str())
        || matches!(lower.rsplit_once('.'), Some((stem, "db")) if stem.starts_with("master.backup"))
}

/// The names in `folder` that say its library is in use, sorted. A listing,
/// not a stat: a network file system can answer a stat from a stale cache.
pub(super) fn in_use_names(folder: &Path) -> io::Result<Vec<String>> {
    let mut found: Vec<String> = fs::read_dir(folder)?
        .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .filter(|name| in_use_name(name))
        .collect();
    found.sort();
    Ok(found)
}

/// The target is a plain copy at rest: its folder shows no library in use
/// (a listing taken before any stat), and `master_db` is there, not a
/// symlink, a regular file with one hard link, and not the installed
/// library (`installed`, as the library reads find it).
pub(super) fn check(master_db: &Path, installed: &[PathBuf]) -> Result<(), Refusal> {
    let folder = folder_of(master_db);
    let shown = master_db.display();
    let busy = in_use_names(&folder)
        .map_err(|e| unsafe_target(format!("cannot list the folder of {shown}: {e}")))?;
    if !busy.is_empty() {
        return Err(Refusal {
            problem: Problem::NotAtRest,
            message: format!(
                "the folder of {shown} holds {}: a library in use, not a copy at rest",
                busy.join(", ")
            ),
        });
    }
    let meta = fs::symlink_metadata(master_db)
        .map_err(|e| unsafe_target(format!("{shown} cannot be read: {e}")))?;
    if meta.file_type().is_symlink() {
        return Err(unsafe_target(format!(
            "{shown} is a symlink: pass the copy itself"
        )));
    }
    if !meta.is_file() {
        return Err(unsafe_target(format!("{shown} is not a regular file")));
    }
    one_link(&meta, master_db)?;
    open::refuse_installed(master_db, installed).map_err(|e| unsafe_target(e.to_string()))
}

/// The target has one hard link: a write through it would otherwise change
/// the file under its other names too.
#[cfg(unix)]
fn one_link(meta: &fs::Metadata, master_db: &Path) -> Result<(), Refusal> {
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() == 1 {
        return Ok(());
    }
    Err(unsafe_target(format!(
        "{} has {} hard links: a write would change the other names too",
        master_db.display(),
        meta.nlink()
    )))
}

/// Where hard links cannot be counted, every target is refused.
#[cfg(not(unix))]
fn one_link(_meta: &fs::Metadata, _master_db: &Path) -> Result<(), Refusal> {
    Err(unsafe_target(
        "hard links cannot be checked on this platform",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_mean_a_library_in_use() {
        for name in [
            "master.db-wal",
            "master.db-shm",
            "master.db-journal",
            "copy.db-WAL",
            "masterPlaylists6.xml",
            "AUTOMIXPLAYLIST6.XML",
            "networkAnalyze6.db",
            "networkRecommend.db",
            "master.backup.db",
            "master.backup3.db",
        ] {
            assert!(in_use_name(name), "{name}");
        }
        for name in [
            "master.db",
            "share",
            "copy.db",
            "master.backup.txt",
            "wal",
            "notes.xml",
        ] {
            assert!(!in_use_name(name), "{name}");
        }
    }

    #[test]
    fn the_folder_of_a_bare_name_is_the_working_directory() {
        assert_eq!(folder_of(Path::new("master.db")), PathBuf::from("."));
        assert_eq!(
            folder_of(Path::new("/a/b/master.db")),
            PathBuf::from("/a/b")
        );
    }
}
