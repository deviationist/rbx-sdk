//! The library check (`docs/library.md`, *Library check*): is a library
//! in use, does it open, and is its file consistent, in one call and one
//! serialisable outcome, with the programs running that a write would be
//! refused for and, for a library in use, the programs that have it open.
//! Read only: it lists the folder, opens a private copy as every library
//! read does, lists the folder again, reads the process list, and for a
//! library in use looks for its holders.

use std::fs;
use std::path::Path;

use super::apps::apps_running;
use super::copy::LibraryCopy;
use super::holders;
use super::in_use::{library_in_use, PROCESS_CHECK};
use super::model::{InUse, LibraryCheck, LibraryOptions, LibraryProvenance, RunningApp};
use super::open::guard;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::version::LIBRARY_SCHEMA_VERSION;

/// `in_use_error`'s message for a `master_db` that is a link.
const LINK_MESSAGE: &str =
    "a link: pass the file itself (the check would list the link's folder, not the file's)";

/// Checks the library at `master_db`, in this order, and says what each
/// step found:
///
/// 1. **In use**: [`library_in_use`], one listing of the folder. First, so
///    that it is taken before the open copies anything, and before any
///    stat (as the edits' guard does). A folder that cannot be listed is
///    reported (`in_use_error`) and the check goes on.
/// 2. **Not a link**: `master_db` is stat'ed without following it. A
///    symlink, or on unix a file with more than one hard link, is refused
///    for the in-use answer, as the edits' guard refuses it (`in_use`
///    `None`, `in_use_error` `refused`): the listing was of the link's
///    folder, not the file's. The check goes on, so the copy's integrity is
///    still reported.
/// 3. **Open**: [`LibraryCopy::open`] with `options` (its passphrase; the
///    path map plays no part): the private copy, decrypted and loaded,
///    which also gives the track counts. The installed library is refused
///    here, as every read refuses it (`opened` false, `error`).
/// 4. **In use, again**: the folder is listed a second time, after the
///    copy (whether or not it opened; not for a link). `in_use` is both
///    listings together: in use when either found a name, with the names
///    of both, sorted. So a writer is missed only when it comes and goes
///    within the copy itself.
/// 5. **Programs running**: [`apps_running`], the write checks' second
///    tier (rekordbox, its agent or rbxport on this machine). Reported
///    only: the verdict does not look at it, but a write is refused while
///    it is not empty, unless the caller overrides the write checks. A
///    panic in it is caught: `apps_running` empty, `apps_running_error`
///    says why, and the check goes on.
/// 6. **Holders**: when `in_use` found sidecar files, the programs of this
///    user on this machine that have the database or one of them open
///    (`holders`: `/proc` on Linux, `lsof` on macOS). Not looked for
///    otherwise (a program running alone does not look). A look that fails
///    is `holders` `None` with `holders_error`; it never stops the check.
///    Reported only, like the programs running.
/// 7. **Intact**: [`LibraryCopy::quick_check`] on that copy. `intact` is
///    whether it said `ok`; any SQLite error on the copy that stops the
///    check itself is `intact: false` with the `error` (a page that no
///    longer decrypts is the usual cause).
///
/// The open goes ahead for a library in use: reading one is safe (the
/// source is only ever read as bytes, `docs/library.md`, *The copy rule*),
/// but a copy taken while something writes may be torn. So a library in
/// use is reported beside the integrity result, never instead of it: a
/// failed open, or `quick_check` problems, on a library in use may be the
/// copy's, not the library's; a head says so and checks again at rest.
///
/// `at_rest_and_intact` is the one verdict: both listings ran and found
/// nothing, and `quick_check` said `ok`. A program running does not change
/// it, and neither do the holders.
///
/// Never fails as a call: every failure is in the outcome. Nothing is
/// written but the private copy's temp folder, removed before it returns.
#[must_use]
pub fn check_library(master_db: &Path, options: &LibraryOptions) -> LibraryCheck {
    check_with(
        master_db,
        || LibraryCopy::open(master_db, options),
        apps_running,
    )
}

/// [`check_library`] with the open and the process check given, so a test
/// can act between the two listings and name the programs running.
fn check_with(
    master_db: &Path,
    open: impl FnOnce() -> Result<LibraryCopy, LibraryError>,
    apps: impl FnOnce() -> Vec<RunningApp>,
) -> LibraryCheck {
    let first = library_in_use(master_db);
    let link = is_link(master_db);
    let opened = open();
    let (in_use, in_use_error) = if link {
        let refused = ErrorInfo {
            kind: ErrorKind::Refused,
            message: LINK_MESSAGE.to_string(),
        };
        (None, Some(refused))
    } else {
        both_listings(first, library_in_use(master_db))
    };
    let (apps_running, apps_running_error) = match guard(PROCESS_CHECK, apps) {
        Ok(apps) => (apps, None),
        Err(e) => (Vec::new(), Some(e.info())),
    };
    let (holders, holders_error) = match &in_use {
        Some(InUse {
            in_use: true,
            files,
        }) => match holders::look(master_db, files) {
            Ok(found) => (Some(found), None),
            Err(error) => (None, Some(error)),
        },
        _ => (None, None),
    };
    let mut check = LibraryCheck {
        schema_version: LIBRARY_SCHEMA_VERSION,
        source: master_db.display().to_string(),
        at_rest_and_intact: false,
        in_use,
        in_use_error,
        apps_running,
        apps_running_error,
        holders,
        holders_error,
        opened: false,
        error: None,
        tracks: None,
        unaddressable_tracks: None,
        quick_check: None,
        intact: None,
        provenance: LibraryProvenance::current(),
    };
    let copy = match opened {
        Ok(copy) => copy,
        Err(e) => {
            check.error = Some(e.info());
            return check;
        }
    };
    check.opened = true;
    check.tracks = Some(copy.info().tracks);
    check.unaddressable_tracks = Some(copy.unaddressable_tracks());
    match copy.quick_check() {
        Ok(lines) => {
            check.intact = Some(lines == ["ok"]);
            check.quick_check = Some(lines);
        }
        Err(e) => {
            // Any SQLite error on the copy (`Unreadable`) is `intact: false`:
            // it opened with this passphrase, so the usual cause is a page
            // that no longer decrypts. A panic caught in the call
            // (`Internal`) says nothing about the file.
            check.intact = matches!(e, LibraryError::Unreadable(_)).then_some(false);
            check.error = Some(e.info());
        }
    }
    check.at_rest_and_intact = matches!(check.in_use, Some(InUse { in_use: false, .. }))
        && check.in_use_error.is_none()
        && check.intact == Some(true);
    check
}

/// `master_db` is a symlink, or on unix a regular file with more than one
/// hard link: its folder is not (only) the file's. Not there, or not
/// readable, is not a link: the open says what it is.
fn is_link(master_db: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(master_db) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() > 1 {
            return true;
        }
    }
    false
}

/// The two listings together: the names either found, sorted, once each,
/// and the first failure. In use when any name was found, even if one
/// listing failed; at rest only when both ran and found nothing; `None`
/// when one failed and the other found nothing.
fn both_listings(
    first: Result<InUse, LibraryError>,
    second: Result<InUse, LibraryError>,
) -> (Option<InUse>, Option<ErrorInfo>) {
    let mut files = Vec::new();
    let mut error = None;
    for listing in [first, second] {
        match listing {
            Ok(found) => files.extend(found.files),
            Err(e) => {
                error.get_or_insert_with(|| e.info());
            }
        }
    }
    files.sort();
    files.dedup();
    let busy = !files.is_empty();
    let in_use = (error.is_none() || busy).then_some(InUse {
        in_use: busy,
        files,
    });
    (in_use, error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};

    fn options() -> LibraryOptions {
        LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        }
    }

    fn none() -> Vec<RunningApp> {
        Vec::new()
    }

    /// A writer that comes and goes during the copy: the first listing saw
    /// the database's `-shm`, which is gone by the second; the second sees
    /// a journal that came during the copy. Both are reported, sorted, and
    /// the copy's integrity beside them.
    #[test]
    fn the_second_listing_sees_what_came_during_the_copy() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        fs::write(dir.path().join("master.db-shm"), b"").unwrap();
        let check = check_with(
            &master,
            || {
                fs::remove_file(dir.path().join("master.db-shm")).unwrap();
                fs::write(dir.path().join("master.db-journal"), b"").unwrap();
                LibraryCopy::open_with(&master, &options(), &[])
            },
            none,
        );
        assert_eq!(
            check.in_use,
            Some(InUse {
                in_use: true,
                files: vec!["master.db-journal".into(), "master.db-shm".into()],
            })
        );
        assert_eq!(check.in_use_error, None);
        assert!(check.opened);
        assert_eq!(check.intact, Some(true));
        assert!(!check.at_rest_and_intact);
        // In use: the holders were looked for, and nothing holds the
        // files (the check's own copy is a private one).
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        assert_eq!((check.holders, check.holders_error), (Some(vec![]), None));

        // Nothing before the copy; a companion only after it.
        fs::remove_file(dir.path().join("master.db-journal")).unwrap();
        let check = check_with(
            &master,
            || {
                let copy = LibraryCopy::open_with(&master, &options(), &[]);
                fs::write(dir.path().join("master.db-wal"), b"").unwrap();
                copy
            },
            none,
        );
        assert_eq!(
            check.in_use.map(|u| u.files),
            Some(vec!["master.db-wal".to_string()])
        );
        assert!(!check.at_rest_and_intact);

        // At rest both times, rekordbox's other files and another
        // database's sidecar file beside it.
        fs::remove_file(dir.path().join("master.db-wal")).unwrap();
        for name in ["masterPlaylists6.xml", "networkAnalyze6.db-journal"] {
            fs::write(dir.path().join(name), b"").unwrap();
        }
        let check = check_with(
            &master,
            || LibraryCopy::open_with(&master, &options(), &[]),
            none,
        );
        assert!(check.at_rest_and_intact, "{check:?}");
        assert_eq!(check.apps_running, []);
        assert_eq!(check.holders, None);
    }

    /// A process check that panics is in the outcome, never an unwind; the
    /// rest of the check runs.
    #[test]
    fn a_panicking_process_check_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let check = check_with(
            &master,
            || LibraryCopy::open_with(&master, &options(), &[]),
            || -> Vec<RunningApp> { std::panic::panic_any("boom in the process list") },
        );
        assert_eq!(check.apps_running, []);
        let error = check.apps_running_error.as_ref().unwrap();
        assert_eq!(error.kind, ErrorKind::Internal);
        assert!(
            error.message.contains("boom in the process list"),
            "{}",
            error.message
        );
        assert!(check.at_rest_and_intact, "{check:?}");
    }

    /// A program running is reported; the verdict does not look at it.
    #[test]
    fn programs_running_are_reported_beside_the_verdict() {
        let dir = tempfile::tempdir().unwrap();
        let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
        let running = || vec![RunningApp::RekordboxAgent, RunningApp::Rbxport];
        let check = check_with(
            &master,
            || LibraryCopy::open_with(&master, &options(), &[]),
            running,
        );
        assert!(check.at_rest_and_intact, "{check:?}");
        assert_eq!(check.apps_running, running());
        assert_eq!(check.holders, None);
    }

    #[test]
    fn both_listings_together() {
        let found = |names: &[&str]| -> Result<InUse, LibraryError> {
            Ok(InUse {
                in_use: !names.is_empty(),
                files: names.iter().map(ToString::to_string).collect(),
            })
        };
        let failed = || -> Result<InUse, LibraryError> {
            Err(LibraryError::Unreadable("cannot list".into()))
        };
        let at_rest = InUse {
            in_use: false,
            files: vec![],
        };
        assert_eq!(both_listings(found(&[]), found(&[])), (Some(at_rest), None));
        // Union, sorted, once each.
        let (in_use, error) = both_listings(found(&["b-wal", "a-shm"]), found(&["b-wal"]));
        assert_eq!(in_use.unwrap().files, ["a-shm", "b-wal"]);
        assert_eq!(error, None);
        // A failed listing: at rest is not known, in use still is.
        let (in_use, error) = both_listings(found(&[]), failed());
        assert_eq!(in_use, None);
        assert_eq!(error.unwrap().kind, ErrorKind::Unreadable);
        let (in_use, error) = both_listings(failed(), found(&["x-journal"]));
        assert_eq!(in_use.unwrap().files, ["x-journal"]);
        assert!(error.is_some());
        let (in_use, error) = both_listings(failed(), failed());
        assert_eq!((in_use, error.is_some()), (None, true));
    }
}
