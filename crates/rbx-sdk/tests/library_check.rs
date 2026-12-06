//! The library check on fixture libraries (`testing::fixture_library`),
//! each in its own temp folder: `LibraryCopy::quick_check` on an intact
//! copy and on damaged ones, `unaddressable_tracks`, the in-use read
//! (`library_in_use`) and the whole check (`check_library`). Needs the
//! feature `rekordbox`.
//!
//! Elsewhere: the check refusing the installed library is in
//! `tests/library_installed.rs` (it sets `RBXPORT_OPTIONS`); that the in-use
//! read opens nothing but the folder, and that the check lists the folder
//! before it copies anything, is `tests/library_check_no_open.rs`; the JSON
//! is locked in `tests/schema_library.rs`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::testing::{
    fixture_library, fixture_sql, with_apps_running, LibrarySpec, FIXTURE_PASSPHRASE,
};
use rbx_sdk::{
    check_library, library_in_use, ErrorKind, InUse, LibraryCopy, LibraryError, LibraryOptions,
    RunningApp, LIBRARY_SCHEMA_VERSION,
};

fn options() -> LibraryOptions {
    LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        ..LibraryOptions::default()
    }
}

/// A fixture library alone in a temp folder (with its `share` folder).
fn fixture(spec: &LibrarySpec) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), spec).unwrap();
    (dir, master)
}

/// Upstream's read-write open of the fixture, to damage it on purpose.
fn writer(master: &Path) -> rbl_db::Library {
    let location = rbl_db::LibraryLocation {
        master_db: master.to_path_buf(),
        share_root: master.parent().unwrap().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite).unwrap()
}

/// One number from SQL, read as text (`SQLCipher`'s pragmas give odd types).
fn number(library: &rbl_db::Library, sql: &str) -> usize {
    let text: String = library
        .connection()
        .query_row(sql, [], |r| r.get(0))
        .unwrap();
    text.parse().unwrap()
}

/// Changes 16 bytes in the middle of page `page` (1-based) of the file:
/// encrypted, so that page no longer decrypts.
fn damage_page(master: &Path, page: usize, page_size: usize) {
    let mut bytes = fs::read(master).unwrap();
    let at = (page - 1) * page_size + page_size / 2;
    for b in &mut bytes[at..at + 16] {
        *b ^= 0xff;
    }
    fs::write(master, &bytes).unwrap();
}

fn page_size(master: &Path) -> usize {
    number(
        &writer(master),
        "SELECT CAST(page_size AS TEXT) FROM pragma_page_size",
    )
}

#[test]
fn quick_check_says_ok_on_the_fixtures() {
    for spec in [LibrarySpec::default(), LibrarySpec::odd_paths()] {
        let (_dir, master) = fixture(&spec);
        let copy = LibraryCopy::open(&master, &options()).unwrap();
        assert_eq!(copy.quick_check().unwrap(), ["ok"]);
        assert_eq!(copy.unaddressable_tracks(), 0);
    }
}

/// The testing helper's own guards: a library in use is refused before
/// anything is opened (SQLite would replay a hot journal on its first lock),
/// and a library with another key fails without a change.
#[test]
fn fixture_sql_refuses_a_library_in_use_and_another_key() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    let folder = master.parent().unwrap().to_path_buf();
    let state = |path: &Path| {
        let meta = fs::metadata(path).unwrap();
        (fs::read(path).unwrap(), meta.modified().unwrap())
    };
    let names = || {
        let mut names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };

    let journal = folder.join("master.db-journal");
    fs::write(&journal, b"").unwrap();
    let before = state(&master);
    let err = fixture_sql(&master, "CREATE TABLE never(x);").unwrap_err();
    assert!(err.to_string().contains("in use"), "{err}");
    assert_eq!(state(&master), before);
    assert_eq!(fs::read(&journal).unwrap(), b"");
    fs::remove_file(&journal).unwrap();

    fixture_sql(&master, "PRAGMA rekey = 'another-key';").unwrap();
    let rekeyed = state(&master);
    let listing = names();
    assert!(fixture_sql(&master, "CREATE TABLE never(x);").is_err());
    assert_eq!(state(&master), rekeyed);
    assert_eq!(names(), listing);
}

/// A table whose pages no tree reaches any more (its schema row removed):
/// SQLite's own complaint, from a copy that still opens and reads.
#[test]
fn lost_pages_are_quick_check_problems() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    // Through the testing module's helper, as a consumer's tests do it.
    fixture_sql(
        &master,
        "CREATE TABLE scratch(x);
         INSERT INTO scratch VALUES (randomblob(3000)), (randomblob(3000)), (randomblob(3000));
         PRAGMA writable_schema = ON;
         DELETE FROM sqlite_master WHERE name = 'scratch';
         PRAGMA writable_schema = OFF;",
    )
    .unwrap();
    let before = fs::read(&master).unwrap();

    let copy = LibraryCopy::open(&master, &options()).unwrap();
    let lines = copy.quick_check().unwrap();
    assert_eq!(copy.info().tracks, 12, "the reads still work");
    drop(copy);
    // One line per entry: the heading, then each page.
    assert_eq!(lines[0], "*** in database main ***", "{lines:?}");
    assert!(lines.len() >= 3, "{lines:?}");
    for line in &lines[1..] {
        assert!(
            line.starts_with("Page ") && line.ends_with(": never used"),
            "{lines:?}"
        );
    }

    let check = check_library(&master, &options());
    assert!(check.opened);
    assert_eq!(check.error, None);
    assert_eq!(check.quick_check.as_deref(), Some(&lines[..]));
    assert_eq!(check.intact, Some(false));
    assert!(!check.at_rest_and_intact, "at rest, but not intact");
    assert_eq!(check.tracks, Some(12));
    assert_eq!(check.unaddressable_tracks, Some(0));
    assert_eq!(
        fs::read(&master).unwrap(),
        before,
        "the source is only read"
    );
}

/// A NULL where the schema says `NOT NULL` (the constraint added behind
/// SQLite's back): a row-level problem, its own line.
#[test]
fn a_null_in_a_not_null_column_is_a_problem() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    writer(&master)
        .connection()
        .execute_batch(
            "CREATE TABLE scratch(x);
             INSERT INTO scratch VALUES (NULL);
             PRAGMA writable_schema = ON;
             UPDATE sqlite_master SET sql = 'CREATE TABLE scratch(x NOT NULL)'
               WHERE name = 'scratch';
             PRAGMA writable_schema = OFF;",
        )
        .unwrap();
    let copy = LibraryCopy::open(&master, &options()).unwrap();
    assert_eq!(copy.quick_check().unwrap(), ["NULL value in scratch.x"]);
    let check = check_library(&master, &options());
    assert_eq!(check.intact, Some(false));
    assert_eq!(
        check.quick_check,
        Some(vec!["NULL value in scratch.x".to_string()])
    );
}

/// The limits the docs name: a broken `CHECK` constraint (not loaded on a
/// read-only open) and a track id that is not a number (rekordbox's rule,
/// not SQLite's) both leave `quick_check` at `ok`; the second is counted.
#[test]
fn what_quick_check_does_not_see() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    writer(&master)
        .connection()
        .execute_batch(
            "CREATE TABLE scratch(x CHECK (x > 0));
             PRAGMA ignore_check_constraints = ON;
             INSERT INTO scratch VALUES (-1);
             UPDATE djmdContent SET ID = 'x-1' WHERE ID = '10011';",
        )
        .unwrap();
    let copy = LibraryCopy::open(&master, &options()).unwrap();
    assert_eq!(copy.quick_check().unwrap(), ["ok"]);
    assert_eq!(copy.unaddressable_tracks(), 1);
    // The old name still answers (deprecated).
    #[allow(deprecated)]
    let old = copy.unparsed_ids();
    assert_eq!(old, 1);
    drop(copy);
    let check = check_library(&master, &options());
    assert_eq!(check.intact, Some(true));
    assert!(check.at_rest_and_intact, "SQLite sees nothing wrong");
    assert_eq!(check.unaddressable_tracks, Some(1));
    assert_eq!(check.tracks, Some(12));
}

/// Bytes changed inside an encrypted page: that page no longer decrypts.
/// A page no read uses (a scratch index) lets the copy open and stops
/// `quick_check` itself; a page of the track table stops the open. A file
/// cut short stops the open too. The outcome says which, and the source is
/// only read.
#[test]
fn a_damaged_file_stops_the_check_or_the_open() {
    // An index page nothing but quick_check reads.
    let (_dir, master) = fixture(&LibrarySpec::default());
    writer(&master)
        .connection()
        .execute_batch(
            "CREATE TABLE scratch(x);
             CREATE INDEX scratch_x ON scratch(x);
             INSERT INTO scratch VALUES (1), (2), (3);",
        )
        .unwrap();
    let size = page_size(&master);
    let page = number(
        &writer(&master),
        "SELECT CAST(pageno AS TEXT) FROM dbstat WHERE name = 'scratch_x' LIMIT 1",
    );
    damage_page(&master, page, size);
    let before = fs::read(&master).unwrap();
    let copy = LibraryCopy::open(&master, &options()).unwrap();
    let error = copy.quick_check().unwrap_err();
    assert!(matches!(error, LibraryError::Unreadable(_)), "{error}");
    drop(copy);
    let check = check_library(&master, &options());
    assert!(check.opened);
    assert_eq!(check.tracks, Some(12));
    assert_eq!(check.quick_check, None);
    assert_eq!(check.intact, Some(false));
    let error = check.error.unwrap();
    assert_eq!(error.kind, ErrorKind::Unreadable, "{}", error.message);
    assert_eq!(fs::read(&master).unwrap(), before);

    // A page of the track table: the open cannot load the library.
    let (_dir, master) = fixture(&LibrarySpec::default());
    let size = page_size(&master);
    let page = number(
        &writer(&master),
        "SELECT CAST(pageno AS TEXT) FROM dbstat \
         WHERE name = 'djmdContent' AND pagetype = 'leaf' ORDER BY pageno DESC LIMIT 1",
    );
    damage_page(&master, page, size);
    let before = fs::read(&master).unwrap();
    let error = LibraryCopy::open(&master, &options()).unwrap_err();
    assert_eq!(error.info().kind, ErrorKind::Unreadable, "{error}");
    let check = check_library(&master, &options());
    assert!(!check.opened);
    assert_eq!(check.error.as_ref().unwrap().kind, ErrorKind::Unreadable);
    assert_eq!(
        (check.tracks, check.unaddressable_tracks),
        (None, None),
        "nothing read"
    );
    assert_eq!((check.quick_check, check.intact), (None, None));
    assert!(!check.in_use.unwrap().in_use, "listed all the same");
    assert_eq!(fs::read(&master).unwrap(), before);

    // Cut short by one page.
    let (_dir, master) = fixture(&LibrarySpec::default());
    let size = page_size(&master);
    let mut bytes = fs::read(&master).unwrap();
    bytes.truncate(bytes.len() - size);
    fs::write(&master, &bytes).unwrap();
    let check = check_library(&master, &options());
    assert!(!check.opened);
    assert_eq!(check.error.as_ref().unwrap().kind, ErrorKind::Unreadable);
    assert_eq!(check.intact, None);
    assert_eq!(fs::read(&master).unwrap(), bytes);
}

/// The names the edits' `not_at_rest` refuses (their tests list the same):
/// the database's own sidecar files, each alone, empty or not, any letter
/// case: the read names it, and only it. Nothing else counts: rekordbox's
/// other library files, another database's sidecar files, names that only
/// look alike. The folder at rest (the fixture's `master.db` and `share`)
/// and a folder with nothing in it are not in use.
#[test]
fn the_in_use_read_names_each_file() {
    let (dir, master) = fixture(&LibrarySpec::default());
    let folder = dir.path();
    let at_rest = InUse {
        in_use: false,
        files: vec![],
    };
    assert_eq!(library_in_use(&master).unwrap(), at_rest);
    for name in [
        "master.db-wal",
        "master.db-shm",
        "master.db-journal",
        "Master.db-WAL",
        "MASTER.DB-SHM",
    ] {
        for bytes in [&b""[..], b"not empty"] {
            fs::write(folder.join(name), bytes).unwrap();
            assert_eq!(
                library_in_use(&master).unwrap(),
                InUse {
                    in_use: true,
                    files: vec![name.to_string()],
                },
                "{name}"
            );
            fs::remove_file(folder.join(name)).unwrap();
        }
    }
    // rekordbox's other library files, another database's sidecar files,
    // and names that only look alike: all at once, at rest.
    for name in [
        "other.db-WAL",
        "networkAnalyze6.db-journal",
        "masterPlaylists6.xml",
        "automixPlaylist6.xml",
        "networkAnalyze6.db",
        "networkRecommend.db",
        "master.backup.db",
        "master.backup2.db",
        "master.db.bak",
        "wal",
        "notes.xml",
        "master.backup.txt",
        "master.db-wal.old",
    ] {
        fs::write(folder.join(name), b"").unwrap();
    }
    assert_eq!(library_in_use(&master).unwrap(), at_rest);

    // Several of its own: sorted by name.
    for name in ["master.db-wal", "master.db-journal", "master.db-shm"] {
        fs::write(folder.join(name), b"").unwrap();
    }
    assert_eq!(
        library_in_use(&master).unwrap().files,
        ["master.db-journal", "master.db-shm", "master.db-wal"]
    );

    // Nothing at all in the folder, not even the file.
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(
        library_in_use(&empty.path().join("master.db")).unwrap(),
        at_rest
    );
}

/// A library in use is reported beside the integrity result, not instead
/// of it: the copy (with the sidecar file) still opens and is checked, and
/// the source folder is as it was. rekordbox's playlist file beside it is
/// not in the answer.
#[test]
fn the_check_reports_a_library_in_use_beside_its_integrity() {
    let (dir, master) = fixture(&LibrarySpec::default());
    fs::write(dir.path().join("master.db-wal"), b"").unwrap();
    fs::write(dir.path().join("masterPlaylists6.xml"), b"<xml/>").unwrap();
    let before = fs::read(&master).unwrap();
    let check = check_library(&master, &options());
    assert_eq!(check.schema_version, LIBRARY_SCHEMA_VERSION);
    assert_eq!(check.source, master.display().to_string());
    assert_eq!(
        check.in_use,
        Some(InUse {
            in_use: true,
            files: vec!["master.db-wal".into()],
        })
    );
    assert_eq!(check.in_use_error, None);
    assert!(check.opened);
    assert_eq!(check.error, None);
    assert_eq!(check.quick_check, Some(vec!["ok".to_string()]));
    assert_eq!(check.intact, Some(true));
    assert!(!check.at_rest_and_intact, "intact, but in use");
    // In use: the holders were looked for, and nothing holds the file.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    assert_eq!(
        (check.holders.clone(), check.holders_error.clone()),
        (Some(vec![]), None)
    );
    assert_eq!(fs::read(&master).unwrap(), before);
    assert_eq!(
        fs::read(dir.path().join("master.db-wal")).unwrap(),
        b"",
        "the sidecar file is only read"
    );
}

/// The holders of a library in use: this process holding its sidecar file
/// is named with its pid. At rest they are not looked for, even with a
/// file held open or a program running.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn the_check_names_the_programs_holding_a_library_in_use() {
    let (dir, master) = fixture(&LibrarySpec::default());
    let wal = dir.path().join("master.db-wal");
    fs::write(&wal, b"").unwrap();
    let me = std::process::id();
    let held = fs::File::open(&wal).unwrap();
    let check = with_apps_running(&[], || check_library(&master, &options()));
    let holders = check.holders.unwrap();
    assert!(
        holders.iter().any(|h| h.pid == me && !h.name.is_empty()),
        "{holders:?}"
    );
    assert_eq!(check.holders_error, None);
    assert!(!check.at_rest_and_intact);
    drop(held);
    fs::remove_file(&wal).unwrap();

    let held = fs::File::open(&master).unwrap();
    let check = with_apps_running(&[RunningApp::Rbxport], || {
        check_library(&master, &options())
    });
    assert!(check.at_rest_and_intact, "{check:?}");
    assert_eq!((check.holders, check.holders_error), (None, None));
    drop(held);
}

/// A folder laid out as rekordbox's own (its playlist files, its other
/// databases, its backups) with no sidecar file of the database is at rest
/// and intact. The programs running are reported beside the verdict, which
/// does not look at them; `holders` is not looked for.
#[test]
fn rekordbox_files_alone_are_at_rest_and_programs_are_reported() {
    let (dir, master) = fixture(&LibrarySpec::default());
    for name in [
        "masterPlaylists6.xml",
        "automixPlaylist6.xml",
        "networkAnalyze6.db",
        "networkRecommend.db",
        "master.backup.db",
        "networkAnalyze6.db-wal",
    ] {
        fs::write(dir.path().join(name), b"").unwrap();
    }
    let check = with_apps_running(&[], || check_library(&master, &options()));
    assert!(check.at_rest_and_intact, "{check:?}");
    assert_eq!(check.apps_running, []);
    assert_eq!(check.holders, None);
    for apps in [
        &[RunningApp::Rbxport][..],
        &[RunningApp::RekordboxAgent, RunningApp::Rbxport][..],
        &[RunningApp::Rekordbox][..],
    ] {
        let check = with_apps_running(apps, || check_library(&master, &options()));
        assert!(check.at_rest_and_intact, "{apps:?}: {check:?}");
        assert_eq!(check.apps_running, apps);
        assert_eq!(check.holders, None);
    }
}

#[test]
fn the_check_at_rest() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    let check = check_library(&master, &options());
    assert_eq!(
        check.in_use,
        Some(InUse {
            in_use: false,
            files: vec![],
        })
    );
    assert!(check.opened);
    assert_eq!(check.error, None);
    assert_eq!(check.tracks, Some(12));
    assert_eq!(check.unaddressable_tracks, Some(0));
    assert_eq!(check.quick_check, Some(vec!["ok".to_string()]));
    assert_eq!(check.intact, Some(true));
    assert!(check.at_rest_and_intact);
    assert_eq!(check.provenance.sdk_version, rbx_sdk::SDK_VERSION);
}

/// A copy that does not open: a wrong passphrase, a file that is not
/// there, a folder that cannot be listed. Every failure is in the outcome.
#[test]
fn a_check_that_cannot_open() {
    let (dir, master) = fixture(&LibrarySpec::default());
    let wrong = LibraryOptions {
        passphrase: Some("not the passphrase".into()),
        ..LibraryOptions::default()
    };
    let check = check_library(&master, &wrong);
    assert_eq!(check.in_use.as_ref().map(|u| u.in_use), Some(false));
    assert!(!check.opened);
    assert_eq!(check.error.as_ref().unwrap().kind, ErrorKind::Unreadable);
    assert_eq!((check.tracks, check.intact), (None, None));
    assert!(!check.at_rest_and_intact, "at rest, but not opened");

    // The file is not there; its folder is.
    let check = check_library(&dir.path().join("none.db"), &options());
    assert_eq!(check.in_use.as_ref().map(|u| u.in_use), Some(false));
    assert_eq!(check.error.as_ref().unwrap().kind, ErrorKind::NotFound);
    assert!(!check.opened);

    // Neither is the folder: the listing fails, and the check goes on to
    // the open, which fails too.
    let check = check_library(&dir.path().join("gone").join("master.db"), &options());
    assert_eq!(check.in_use, None);
    let listing = check.in_use_error.unwrap();
    assert_eq!(listing.kind, ErrorKind::NotFound);
    assert!(
        listing.message.contains("cannot list the folder of"),
        "{}",
        listing.message
    );
    assert!(!check.opened);
    assert_eq!(check.error.unwrap().kind, ErrorKind::NotFound);

    // A folder given as the file.
    let check = check_library(&dir.path().join("share"), &options());
    assert!(!check.opened);
    assert_eq!(check.error.unwrap().kind, ErrorKind::Unreadable);
}

/// A link is refused for the in-use answer, as the edits' guard refuses
/// it: a symlink in an empty folder, pointing at a library whose own folder
/// holds a companion, would otherwise read at rest. The copy (through the
/// link) is still opened and checked. A hard link is refused the same way,
/// and so is the file it shares, which now has two links.
#[cfg(unix)]
#[test]
fn a_link_is_refused_for_the_in_use_answer() {
    let refused = |check: &rbx_sdk::LibraryCheck, what: &str| {
        assert_eq!(check.in_use, None, "{what}");
        let error = check.in_use_error.as_ref().unwrap();
        assert_eq!(error.kind, ErrorKind::Refused, "{what}");
        assert_eq!(
            error.message,
            "a link: pass the file itself (the check would list the link's folder, not the file's)"
        );
        assert!(check.opened, "{what}");
        assert_eq!(check.intact, Some(true), "{what}");
        assert!(!check.at_rest_and_intact, "{what}");
    };
    let (dir, master) = fixture(&LibrarySpec::default());
    fs::write(dir.path().join("master.db-wal"), b"").unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let link = elsewhere.path().join("master.db");
    std::os::unix::fs::symlink(&master, &link).unwrap();
    // The read alone answers for the folder of the path as given.
    assert!(!library_in_use(&link).unwrap().in_use);
    refused(&check_library(&link, &options()), "a symlink");

    let hard = elsewhere.path().join("hard.db");
    fs::hard_link(&master, &hard).unwrap();
    refused(&check_library(&hard, &options()), "a hard link");
    refused(&check_library(&master, &options()), "a file with two links");
}

/// A folder that can be passed through but not listed (mode 0311): the
/// copy opens and is intact, but at rest is not known, so the verdict is
/// false. Skipped as root, who lists any folder.
#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_listed_is_not_at_rest() {
    use std::os::unix::fs::PermissionsExt;
    if rustix::process::geteuid().is_root() {
        return;
    }
    let (dir, master) = fixture(&LibrarySpec::default());
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o311)).unwrap();
    let check = check_library(&master, &options());
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(check.in_use, None);
    let error = check.in_use_error.unwrap();
    assert_eq!(error.kind, ErrorKind::Unreadable, "{}", error.message);
    assert!(check.opened);
    assert_eq!(check.intact, Some(true));
    assert!(!check.at_rest_and_intact);
}
