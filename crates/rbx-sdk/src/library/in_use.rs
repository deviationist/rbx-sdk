//! Whether a library's folder shows it in use: one listing of the folder,
//! nothing else (`docs/library.md`, *Library check*).
//!
//! One implementation for two callers, so they can never disagree: the
//! public read [`library_in_use`] (feature `rekordbox`) and the edits'
//! target guard, whose `not_at_rest` refusal is this listing
//! (`edit/target.rs`, feature `write`). Nothing here opens a file, stats
//! one or writes anything: `fs::read_dir` opens the folder for reading and
//! the names come from its entries.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::model::InUse;
use crate::error::LibraryError;

/// Files rekordbox keeps beside its own `master.db` (compared ignoring
/// case): its playlist selections (`masterPlaylists6.xml`,
/// `automixPlaylist6.xml`) and its other databases. Beside a `master.db`
/// they mean a library in use, not a copy. Its rotating backups
/// (`master.backup*.db`) are matched by pattern.
const LIBRARY_FILES: [&str; 4] = [
    "masterplaylists6.xml",
    "automixplaylist6.xml",
    "networkanalyze6.db",
    "networkrecommend.db",
];

/// The folder a `master.db` sits in: its parent, or `.` for a bare name.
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

/// Whether the library at `master_db` is in use: its folder holds an
/// SQLite companion (`-wal`, `-shm` or `-journal`, of any size, of any
/// database) or one of rekordbox's own working files
/// (`masterPlaylists6.xml`, `automixPlaylist6.xml`, `networkAnalyze6.db`,
/// `networkRecommend.db`, `master.backup*.db`; names compared ignoring
/// case). Either means a library rekordbox (or another writer) is using,
/// not a copy at rest.
///
/// This is the listing behind the edits' `not_at_rest` refusal, the same
/// code: the edits refuse exactly the folders this calls in use.
///
/// **A listing only.** The folder is listed once; nothing in it is opened,
/// read or stat'ed, `master_db` included, and nothing is written. So it
/// says nothing of whether `master_db` is there or is a library (open it
/// for that: [`LibraryCopy::open`](super::LibraryCopy::open)), and it does
/// not refuse the installed library: it opens no database. The answer is
/// the folder at the moment of the listing; a writer that starts after it
/// is not seen.
///
/// It answers for **the folder of the path as given**: for a symlink, the
/// link's own folder, not the folder of the file it points at (and a file
/// with other hard links has other folders too).
/// [`check_library`](super::check_library) refuses both for its in-use
/// answer, as the edits' guard refuses them.
///
/// A folder that cannot be listed is `not_found` when it is not there, else
/// `unreadable`.
pub fn library_in_use(master_db: &Path) -> Result<InUse, LibraryError> {
    let files = in_use_names(&folder_of(master_db)).map_err(|e| {
        let message = format!("cannot list the folder of {}: {e}", master_db.display());
        if e.kind() == io::ErrorKind::NotFound {
            LibraryError::NotFound(message)
        } else {
            LibraryError::Unreadable(message)
        }
    })?;
    Ok(InUse {
        in_use: !files.is_empty(),
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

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

    #[test]
    fn the_read_lists_the_folder_of_the_file_given() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        // Nothing there at all, then a plain copy: at rest. The file itself
        // need not exist: only the folder is listed.
        assert_eq!(
            library_in_use(&master).unwrap(),
            InUse {
                in_use: false,
                files: vec![],
            }
        );
        fs::write(&master, b"db").unwrap();
        fs::create_dir(dir.path().join("share")).unwrap();
        assert!(!library_in_use(&master).unwrap().in_use);
        // Two names, sorted, whatever the order they were made in.
        fs::write(dir.path().join("masterPlaylists6.xml"), b"").unwrap();
        fs::write(dir.path().join("master.db-wal"), b"").unwrap();
        assert_eq!(
            library_in_use(&master).unwrap(),
            InUse {
                in_use: true,
                files: vec!["master.db-wal".into(), "masterPlaylists6.xml".into()],
            }
        );
    }

    #[test]
    fn a_folder_that_cannot_be_listed_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("none").join("master.db");
        let error = library_in_use(&missing).unwrap_err();
        assert_eq!(error.info().kind, ErrorKind::NotFound, "{error}");
        assert!(
            error.to_string().contains("cannot list the folder of"),
            "{error}"
        );
        // A file where the folder should be.
        fs::write(dir.path().join("file"), b"").unwrap();
        let error = library_in_use(&dir.path().join("file").join("master.db")).unwrap_err();
        assert_eq!(error.info().kind, ErrorKind::Unreadable, "{error}");
    }
}
