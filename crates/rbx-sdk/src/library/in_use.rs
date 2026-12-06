//! The write checks' first tier and the in-use read: one listing of a
//! library's folder for the database's own SQLite sidecar files
//! (`docs/library.md`, *In use* and *Write checks*).
//!
//! One implementation for every caller, so they can never disagree: the
//! public reads [`library_in_use`] and [`write_checks`] (feature
//! `rekordbox`), [`check_library`](super::check_library)'s in-use answer,
//! and the edits' target guard, whose `not_at_rest` refusal is this listing,
//! and their read-backs (`edit/target.rs` and the edits, feature `write`).
//! Nothing here opens a file, stats one or writes anything: `fs::read_dir`
//! opens the folder for reading and the names come from its entries.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use unicode_normalization::UnicodeNormalization;

use super::apps::apps_running;
use super::holders;
use super::model::{InUse, WriteChecks};
use super::open::guard;
use crate::error::LibraryError;

/// What SQLite appends to a database's file name for its sidecar files: the
/// write-ahead log and its index (WAL mode, rekordbox's), and the rollback
/// journal (the other modes).
const SIDECAR_SUFFIXES: [&str; 3] = ["-wal", "-shm", "-journal"];

/// The folder a `master.db` sits in: its parent, or `.` for a bare name.
pub(super) fn folder_of(master_db: &Path) -> PathBuf {
    match master_db.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// A name as the listing compares it: NFC, then lowercase. So a name the
/// file system gives in NFD (as macOS can) and one given in NFC are one
/// name, as they are on a file system that normalises. The holders' look
/// on Linux compares the names of open files the same way.
pub(super) fn compared(name: &str) -> String {
    name.nfc().collect::<String>().to_lowercase()
}

/// `name` is a sidecar file of the database whose file name is `db_name`:
/// `db_name` plus `-wal`, `-shm` or `-journal`, compared in NFC and
/// ignoring case. Any other database's sidecar files, and anything else,
/// are not.
fn is_sidecar_of(name: &str, db_name: &str) -> bool {
    if db_name.is_empty() {
        return false;
    }
    let name = compared(name);
    let db_name = compared(db_name);
    SIDECAR_SUFFIXES
        .iter()
        .any(|suffix| name.strip_suffix(suffix) == Some(db_name.as_str()))
}

/// The sidecar files of `master_db` in its folder, sorted. A listing, not a
/// stat: a network file system can answer a stat from a stale cache. A path
/// with no file name has none (its folder is still listed, so a folder that
/// cannot be listed is still an error).
pub(super) fn sidecar_names(master_db: &Path) -> io::Result<Vec<String>> {
    let db_name = master_db
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut found: Vec<String> = fs::read_dir(folder_of(master_db))?
        .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<Vec<_>>>()?
        .into_iter()
        .filter(|name| is_sidecar_of(name, &db_name))
        .collect();
    found.sort();
    Ok(found)
}

/// [`sidecar_names`] as a library read's error: `not_found` when the folder
/// is not there, else `unreadable`.
fn listed(master_db: &Path) -> Result<Vec<String>, LibraryError> {
    sidecar_names(master_db).map_err(|e| {
        let message = format!("cannot list the folder of {}: {e}", master_db.display());
        if e.kind() == io::ErrorKind::NotFound {
            LibraryError::NotFound(message)
        } else {
            LibraryError::Unreadable(message)
        }
    })
}

/// Whether the library at `master_db` looks in use: its folder holds one of
/// the database's own SQLite sidecar files, the file name given plus
/// `-wal`, `-shm` or `-journal` (of any size; names compared in Unicode
/// NFC and ignoring case). Something has the database open (rekordbox, rbxport, an SQL
/// client, a script: rekordbox's database is in WAL mode, and so is a copy
/// of it, so any open connection shows its `-wal` and `-shm`), or a program
/// stopped without closing it and left them, orphaned. Nothing else in the
/// folder counts: not rekordbox's other library files, not another
/// database's sidecar files.
///
/// This is the listing behind the edits' `not_at_rest` refusal, the same
/// code: the edits refuse exactly the folders this calls in use (unless the
/// caller overrides the write checks). The names are
/// [`WriteChecks::sidecars`].
///
/// **A listing only.** The folder is listed once; nothing in it is opened,
/// read or stat'ed, `master_db` included, and nothing is written. So it
/// says nothing of whether `master_db` is there or is a library (open it
/// for that: [`LibraryCopy::open`](super::LibraryCopy::open)), and it does
/// not refuse the installed library: it opens no database. The answer is
/// the folder at the moment of the listing; a writer that starts after it
/// is not seen. A folder holding no sidecar file reads at rest whatever
/// else it holds, a live rekordbox library folder included: what protects
/// such a library is writing only to copies.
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
    let files = listed(master_db)?;
    Ok(InUse {
        in_use: !files.is_empty(),
        files,
    })
}

/// What the write checks find for the library at `master_db`, as a write
/// call would find it now: the database's own sidecar files in its folder
/// (tier 1, the listing of [`library_in_use`]) and rekordbox, its agent or
/// rbxport running on this machine (tier 2, [`apps_running`]). Either one
/// refuses `add_track`, `edit_track` and `delete_tracks` unless their
/// options override the write checks (`docs/library-edits.md`, *The target
/// and the write checks*); a caller that asks its user first calls this to
/// show what was found.
///
/// When either tier found something, it also looks for the programs that
/// have the database or one of its sidecar files open (`holders`: on Linux
/// from `/proc`, on macOS from `lsof`; this user's programs on this machine
/// only). A clear answer does not look: `holders` is then `None`. A look
/// that fails is `holders: None` with `holders_error`, never an error of
/// the call; a holder refuses nothing by itself.
///
/// A read: the folder is listed once, nothing in it is opened, and the
/// process list is read; looking for holders stats the database and its
/// sidecar files (Linux) or names them to `lsof` (macOS). The answer is the
/// moment of the call; a write checks again.
///
/// A folder that cannot be listed is `not_found` when it is not there, else
/// `unreadable`; a process check that panics is `internal`.
pub fn write_checks(master_db: &Path) -> Result<WriteChecks, LibraryError> {
    let sidecars = listed(master_db)?;
    let mut checks = WriteChecks {
        sidecars,
        apps_running: guard(PROCESS_CHECK, apps_running)?,
        ..WriteChecks::default()
    };
    holders::fill(&mut checks, master_db);
    Ok(checks)
}

/// What a panic in the process check is called.
pub(super) const PROCESS_CHECK: &str = "checking the programs running";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use crate::library::model::RunningApp;

    #[test]
    fn the_databases_own_sidecar_files_and_nothing_else() {
        for name in [
            "master.db-wal",
            "master.db-shm",
            "master.db-journal",
            "MASTER.DB-SHM",
            "master.db-WAL",
        ] {
            assert!(is_sidecar_of(name, "master.db"), "{name}");
        }
        for name in [
            "master.db",
            "share",
            "masterPlaylists6.xml",
            "automixPlaylist6.xml",
            "networkAnalyze6.db",
            "networkRecommend.db",
            "master.backup.db",
            "master.backup3.db",
            "other.db-wal",
            "copy.db-WAL",
            "networkAnalyze6.db-journal",
            "wal",
            "-wal",
            "master.db-wal.bak",
            "master.db.wal",
            "master.dbx-wal",
        ] {
            assert!(!is_sidecar_of(name, "master.db"), "{name}");
        }
        // Another file name given: its own sidecar files, not master.db's.
        assert!(is_sidecar_of("my copy.db-wal", "my copy.db"));
        assert!(!is_sidecar_of("master.db-wal", "my copy.db"));
        // No file name: nothing is a sidecar file.
        assert!(!is_sidecar_of("-wal", ""));
    }

    /// A name in NFD and one in NFC are one name, either way round, and
    /// with any letter case.
    #[test]
    fn names_are_compared_in_nfc() {
        assert!(is_sidecar_of("Cafe\u{301}.db-wal", "Caf\u{e9}.db"));
        assert!(is_sidecar_of("Caf\u{e9}.db-wal", "Cafe\u{301}.db"));
        assert!(is_sidecar_of("CAFE\u{301}.DB-SHM", "caf\u{e9}.db"));
        assert!(!is_sidecar_of("Cafe.db-wal", "Caf\u{e9}.db"));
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
        // rekordbox's other files and another database's sidecar files: at
        // rest all the same.
        for name in [
            "masterPlaylists6.xml",
            "networkAnalyze6.db",
            "master.backup3.db",
            "other.db-wal",
        ] {
            fs::write(dir.path().join(name), b"").unwrap();
        }
        assert!(!library_in_use(&master).unwrap().in_use);
        // Two of its own, sorted, whatever the order they were made in.
        fs::write(dir.path().join("master.db-wal"), b"").unwrap();
        fs::write(dir.path().join("MASTER.DB-SHM"), b"").unwrap();
        assert_eq!(
            library_in_use(&master).unwrap(),
            InUse {
                in_use: true,
                files: vec!["MASTER.DB-SHM".into(), "master.db-wal".into()],
            }
        );
        // Another file in the same folder has its own.
        assert!(
            !library_in_use(&dir.path().join("other.db-shm"))
                .unwrap()
                .in_use
        );
        assert_eq!(
            library_in_use(&dir.path().join("other.db")).unwrap().files,
            ["other.db-wal"]
        );
    }

    /// `write_checks`'s `sidecars` are the in-use read's `files`, and its
    /// programs are the process check's.
    #[test]
    fn write_checks_are_the_listing_and_the_process_check() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        for names in [
            &[][..],
            &["master.db-journal"][..],
            &["master.db-wal", "master.db-shm", "masterPlaylists6.xml"][..],
        ] {
            for name in names {
                fs::write(dir.path().join(name), b"").unwrap();
            }
            for apps in [
                vec![],
                vec![RunningApp::RekordboxAgent, RunningApp::Rbxport],
            ] {
                crate::library::apps::stand_in::replace(Some(apps.clone()));
                let checks = write_checks(&master).unwrap();
                crate::library::apps::stand_in::replace(None);
                assert_eq!(checks.sidecars, library_in_use(&master).unwrap().files);
                assert_eq!(checks.apps_running, apps);
                assert_eq!(
                    checks.is_clear(),
                    names.is_empty() && apps.is_empty(),
                    "{names:?} {apps:?}"
                );
                // Looked for only when something was found; nothing holds
                // these files.
                if checks.is_clear() {
                    assert_eq!(checks.holders, None);
                } else if cfg!(any(target_os = "linux", target_os = "macos")) {
                    assert_eq!(checks.holders, Some(vec![]), "{names:?} {apps:?}");
                }
                assert_eq!(checks.holders_error, None);
            }
            for name in names {
                fs::remove_file(dir.path().join(name)).unwrap();
            }
        }
    }

    #[test]
    fn a_folder_that_cannot_be_listed_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("none").join("master.db");
        for error in [
            library_in_use(&missing).unwrap_err(),
            write_checks(&missing).unwrap_err(),
        ] {
            assert_eq!(error.info().kind, ErrorKind::NotFound, "{error}");
            assert!(
                error.to_string().contains("cannot list the folder of"),
                "{error}"
            );
        }
        // A file where the folder should be.
        fs::write(dir.path().join("file"), b"").unwrap();
        let error = library_in_use(&dir.path().join("file").join("master.db")).unwrap_err();
        assert_eq!(error.info().kind, ErrorKind::Unreadable, "{error}");
    }

    /// The merge of two findings: each list sorted, each entry once.
    #[test]
    fn findings_merge_sorted_and_once() {
        let mut checks = WriteChecks {
            sidecars: vec!["master.db-wal".into()],
            apps_running: vec![RunningApp::Rbxport],
            ..WriteChecks::default()
        };
        checks.merge(WriteChecks {
            sidecars: vec!["master.db-wal".into(), "master.db-shm".into()],
            apps_running: vec![RunningApp::Rekordbox, RunningApp::Rbxport],
            ..WriteChecks::default()
        });
        assert_eq!(checks.sidecars, ["master.db-shm", "master.db-wal"]);
        assert_eq!(
            checks.apps_running,
            [RunningApp::Rekordbox, RunningApp::Rbxport]
        );
        assert_eq!(checks.holders, None);
        assert!(!checks.is_clear());
        assert!(WriteChecks::default().is_clear());
        let holder = |pid, name: &str| crate::library::model::Holder {
            pid,
            name: name.into(),
        };
        // A look that failed: its reason is kept while no holder is known.
        let failed = |message: &str| WriteChecks {
            holders_error: Some(crate::error::ErrorInfo {
                kind: crate::error::ErrorKind::Unreadable,
                message: message.into(),
            }),
            ..WriteChecks::default()
        };
        checks.merge(failed("first"));
        checks.merge(failed("second"));
        assert_eq!(checks.holders, None);
        assert_eq!(checks.holders_error.as_ref().unwrap().message, "first");
        checks.merge(WriteChecks {
            holders: Some(vec![holder(9, "b"), holder(3, "a")]),
            ..WriteChecks::default()
        });
        checks.merge(WriteChecks {
            holders: Some(vec![holder(3, "a")]),
            ..WriteChecks::default()
        });
        checks.merge(failed("later"));
        assert_eq!(checks.holders, Some(vec![holder(3, "a"), holder(9, "b")]));
        assert_eq!(checks.holders_error, None);
        // One that found none still counts as known.
        let mut none_found = failed("first");
        none_found.merge(WriteChecks {
            holders: Some(vec![]),
            ..WriteChecks::default()
        });
        assert_eq!(
            (none_found.holders, none_found.holders_error),
            (Some(vec![]), None)
        );
    }
}
