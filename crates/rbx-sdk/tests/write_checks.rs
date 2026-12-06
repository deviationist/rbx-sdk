//! The write checks on fixture copies, for each of `add_track`, `edit_track`
//! and `delete_tracks`: the database's own sidecar files (tier 1), a program
//! running (tier 2, the process check stood in for), the override and what
//! it never lifts, a real connection holding the copy open, and the
//! read-back with the override. Feature `write`; every library and every
//! audio file is generated in a temp folder. The add's second check is in
//! `src/library/edit/add.rs`; the real process check is
//! `write_checks_apps.rs`.
#![cfg(feature = "write")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod edit_common;

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

use edit_common::{
    add_track, click_wav, delete_granted, delete_tracks, edit_granted, edit_track, library,
    row_only, set, Lib,
};
use rbx_sdk::testing::{with_apps_running, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{
    write_checks, AccessMode, AddOutcome, AddTrackOptions, DeleteOutcome, DeleteTracksOptions,
    EditField, EditOutcome, EditTrackOptions, ErrorInfo, LibraryError, RunningApp, WriteChecks,
};

/// The track the edits change.
const TRACK: &str = "10001";

#[derive(Debug, Clone, Copy)]
enum Write {
    Add,
    Edit,
    Delete,
}

const WRITES: [Write; 3] = [Write::Add, Write::Edit, Write::Delete];

/// What one call gave, alike for the three.
#[derive(Debug)]
enum Got {
    /// Written and read back (checked here through a fresh copy), with the
    /// outcome's `overridden_checks`.
    Written(Option<WriteChecks>),
    Refused {
        reason: String,
        message: String,
    },
    Failed {
        error: ErrorInfo,
        changed: bool,
    },
}

impl Got {
    fn written(self) -> Option<WriteChecks> {
        match self {
            Got::Written(found) => found,
            other => panic!("expected written, got {other:#?}"),
        }
    }

    fn refused(self, reason: &str) -> String {
        match self {
            Got::Refused { reason: r, message } if r == reason => message,
            other => panic!("expected refused {reason}, got {other:#?}"),
        }
    }
}

/// A fixture library and a count of the writes made to it, so each write
/// is a new one (a new file, a new value, another track).
struct Target {
    lib: Lib,
    n: Cell<u32>,
}

fn target() -> Target {
    Target {
        lib: library(&LibrarySpec::default()),
        n: Cell::new(0),
    }
}

impl Target {
    fn next(&self) -> u32 {
        self.n.set(self.n.get() + 1);
        self.n.get()
    }

    fn folder_has(&self, name: &str) -> bool {
        self.lib.folder().join(name).exists()
    }

    /// `master.db`'s bytes and modification time.
    fn master(&self) -> (Vec<u8>, SystemTime) {
        let meta = fs::metadata(&self.lib.master).unwrap();
        (
            fs::read(&self.lib.master).unwrap(),
            meta.modified().unwrap(),
        )
    }

    fn sidecars(&self, names: &[&str]) {
        for name in names {
            fs::write(self.lib.folder().join(name), b"").unwrap();
        }
    }
}

impl Write {
    /// The call as the edit tests make it: nothing running (the process
    /// check stood in for, `edit_common`).
    fn call(self, t: &Target, override_checks: bool) -> Got {
        self.call_with(
            t,
            override_checks,
            AccessMode::ReadWrite,
            &t.lib.master,
            true,
        )
    }

    /// The call straight to the SDK: inside `with_apps_running` the stand-in
    /// is the test's own.
    fn call_sdk(self, t: &Target, override_checks: bool) -> Got {
        self.call_with(
            t,
            override_checks,
            AccessMode::ReadWrite,
            &t.lib.master,
            false,
        )
    }

    fn call_with(
        self,
        t: &Target,
        override_checks: bool,
        access: AccessMode,
        master: &Path,
        nothing_running: bool,
    ) -> Got {
        let n = t.next();
        match self {
            Write::Add => {
                let local = click_wav(&t.lib.audio.join(format!("w{n}.wav")), 120.0, 4.0);
                let options = AddTrackOptions {
                    access,
                    override_write_checks: override_checks,
                    ..row_only(None)
                };
                let outcome = if nothing_running {
                    add_track(master, &local, &options)
                } else {
                    rbx_sdk::add_track(master, &local, &options)
                };
                match outcome {
                    AddOutcome::Added(a) => {
                        let copy = t.lib.copy();
                        assert_eq!(copy.track(&a.id).unwrap().summary.title, format!("w{n}"));
                        Got::Written(a.overridden_checks)
                    }
                    AddOutcome::Refused(r) => Got::Refused {
                        reason: r.reason.to_string(),
                        message: r.message,
                    },
                    AddOutcome::Failed(f) => Got::Failed {
                        error: f.error,
                        changed: f.library_changed,
                    },
                }
            }
            Write::Edit => {
                let genre = format!("Genre {n}");
                let options = EditTrackOptions {
                    access,
                    override_write_checks: override_checks,
                    ..edit_granted(None)
                };
                let edit = set(EditField::Genre, &genre);
                let outcome = if nothing_running {
                    edit_track(master, TRACK, &edit, &options)
                } else {
                    rbx_sdk::edit_track(master, TRACK, &edit, &options)
                };
                match outcome {
                    EditOutcome::Edited(e) => {
                        assert!(e.changed);
                        let copy = t.lib.copy();
                        assert_eq!(
                            copy.track(TRACK).unwrap().summary.genre.as_deref(),
                            Some(genre.as_str())
                        );
                        Got::Written(e.overridden_checks)
                    }
                    EditOutcome::Refused(r) => Got::Refused {
                        reason: r.reason.to_string(),
                        message: r.message,
                    },
                    EditOutcome::Failed(f) => Got::Failed {
                        error: f.error,
                        changed: f.library_changed,
                    },
                }
            }
            Write::Delete => {
                // Another live track each time (the fixture has 12).
                let id = format!("{}", 10_000 + n - 1);
                let options = DeleteTracksOptions {
                    access,
                    override_write_checks: override_checks,
                    ..delete_granted(None)
                };
                let given = vec![id.clone()];
                let outcome = if nothing_running {
                    delete_tracks(master, &given, &options)
                } else {
                    rbx_sdk::delete_tracks(master, &given, &options)
                };
                match outcome {
                    DeleteOutcome::Deleted(d) => {
                        assert_eq!(d.tracks.len(), 1, "{d:?}");
                        assert!(matches!(
                            t.lib.copy().track(&id),
                            Err(LibraryError::UnknownTrack(_))
                        ));
                        Got::Written(d.overridden_checks)
                    }
                    DeleteOutcome::Refused(r) => Got::Refused {
                        reason: r.reason.to_string(),
                        message: r.message,
                    },
                    DeleteOutcome::Failed(f) => Got::Failed {
                        error: f.error,
                        changed: f.library_changed,
                    },
                }
            }
        }
    }
}

fn sidecars(names: &[&str]) -> WriteChecks {
    WriteChecks {
        sidecars: names.iter().map(ToString::to_string).collect(),
        ..WriteChecks::default()
    }
}

/// Upstream's read-write open of the copy, kept: another program that has
/// the library open, as rekordbox holds its own. A read makes SQLite set up
/// its sidecar files. The test's own setup, never a write under test.
fn hold(lib: &Lib) -> rbl_db::Library {
    let location = rbl_db::LibraryLocation {
        master_db: lib.master.clone(),
        share_root: lib.share.clone(),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let held = rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite).unwrap();
    let tracks: String = held
        .connection()
        .query_row("SELECT CAST(count(*) AS TEXT) FROM djmdContent", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(tracks, "12");
    held
}

/// The copy in WAL mode, as rekordbox's own database is (the mode is kept
/// in the file): while any connection has it open, its `-wal` and `-shm`
/// are beside it. Closing the last one removes them.
fn wal_mode(t: &Target) {
    let held = hold(&t.lib);
    let mode: String = held
        .connection()
        .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    drop(held);
    assert!(!t.folder_has("master.db-wal") && !t.folder_has("master.db-shm"));
}

/// One text value from SQL on a connection.
fn text(held: &rbl_db::Library, sql: &str) -> Option<String> {
    held.connection()
        .query_row(sql, [], |r| r.get::<_, Option<String>>(0))
        .unwrap()
}

/// `master.db-wal` and `master.db-shm` beside the copy, nothing holding them
/// (a program that stopped without closing it): each write is refused
/// `not_at_rest` with nothing written, and the sidecar files left as they
/// were. With the override it writes, reads back, and records the two
/// names. `write_checks` finds what the refusal found.
#[test]
fn orphaned_sidecar_files_refuse_and_the_override_writes() {
    for write in WRITES {
        let t = target();
        t.sidecars(&["master.db-wal", "master.db-shm"]);
        let before = t.master();
        let message = write.call(&t, false).refused("not_at_rest");
        assert!(
            message.contains("holds master.db-shm, master.db-wal")
                && message.contains("override the write checks"),
            "{write:?}: {message}"
        );
        assert_eq!(t.master(), before, "{write:?}: nothing written");
        assert!(t.folder_has("master.db-wal") && t.folder_has("master.db-shm"));
        let found = with_apps_running(&[], || write_checks(&t.lib.master)).unwrap();
        assert_eq!(found, sidecars(&["master.db-shm", "master.db-wal"]));

        let found = write.call(&t, true).written();
        assert_eq!(
            found,
            Some(sidecars(&["master.db-shm", "master.db-wal"])),
            "{write:?}"
        );
    }
}

/// A program running: each write is refused `app_running`, naming it, with
/// nothing written; with the override it writes and records the program.
/// With nothing found the override records nothing.
#[test]
fn a_program_running_refuses_and_the_override_writes() {
    for write in WRITES {
        let t = target();
        let before = t.master();
        let agent = [RunningApp::RekordboxAgent];
        let message =
            with_apps_running(&agent, || write.call_sdk(&t, false)).refused("app_running");
        assert_eq!(
            message,
            "rekordbox's agent is running on this machine and may have this library open: quit \
             it, or override the write checks",
            "{write:?}"
        );
        assert_eq!(t.master(), before, "{write:?}: nothing written");
        let both = [RunningApp::Rekordbox, RunningApp::Rbxport];
        let message = with_apps_running(&both, || write.call_sdk(&t, false)).refused("app_running");
        assert!(
            message.starts_with("rekordbox and rbxport are running on this machine"),
            "{message}"
        );
        assert_eq!(t.master(), before, "{write:?}: nothing written");

        let found = with_apps_running(&agent, || write.call_sdk(&t, true)).written();
        assert_eq!(
            found,
            Some(WriteChecks {
                apps_running: agent.to_vec(),
                ..WriteChecks::default()
            }),
            "{write:?}"
        );
        // Nothing found: nothing recorded, with the override or without.
        assert_eq!(write.call(&t, true).written(), None, "{write:?}");
        assert_eq!(write.call(&t, false).written(), None, "{write:?}");
    }
}

/// The override lifts the two write checks and nothing else: with it, with
/// sidecar files beside the copy and a program running, read-only mode,
/// `target_unsafe` (a symlink, two hard links), the add's `share_missing`,
/// `not_absolute`, `unsupported_format` and `already_in_library`, the
/// edit's `not_found` and `invalid_value`, and a delete with no ids refuse
/// (or fail) exactly as without it, with nothing written.
#[test]
fn the_override_lifts_nothing_else() {
    let running = [RunningApp::Rbxport];
    for write in WRITES {
        let t = target();
        t.sidecars(&["master.db-wal", "master.db-shm"]);
        let before = t.master();
        let both = |override_checks: bool, access: AccessMode, master: &Path| {
            with_apps_running(&running, || {
                write.call_with(&t, override_checks, access, master, false)
            })
        };

        // Read-only mode first, before anything is looked at.
        for override_checks in [false, true] {
            let message = both(override_checks, AccessMode::ReadOnly, &t.lib.master)
                .refused("read_only_mode");
            assert!(message.starts_with("read-only mode"), "{message}");
        }

        // A symlink and a second hard link.
        let elsewhere = t.lib.root.path().join("elsewhere");
        fs::create_dir_all(elsewhere.join("share")).unwrap();
        let linked = elsewhere.join("master.db");
        std::os::unix::fs::symlink(&t.lib.master, &linked).unwrap();
        let message = both(true, AccessMode::ReadWrite, &linked).refused("target_unsafe");
        assert!(message.contains("symlink"), "{message}");
        let hard = t.lib.root.path().join("hard.db");
        fs::hard_link(&t.lib.master, &hard).unwrap();
        let message = both(true, AccessMode::ReadWrite, &t.lib.master).refused("target_unsafe");
        assert!(message.contains("2 hard links"), "{message}");
        fs::remove_file(&hard).unwrap();
        assert_eq!(t.master(), before, "{write:?}: nothing written");
    }

    // The add's own refusals.
    let t = target();
    t.sidecars(&["master.db-wal", "master.db-shm"]);
    let before = t.master();
    let options = AddTrackOptions {
        override_write_checks: true,
        ..row_only(None)
    };
    let add = |local: &Path| -> AddOutcome {
        with_apps_running(&running, || {
            rbx_sdk::add_track(&t.lib.master, local, &options)
        })
    };
    let reason = |outcome: AddOutcome| match outcome {
        AddOutcome::Refused(r) => r.reason.to_string(),
        other => panic!("expected refused, got {other:#?}"),
    };
    let wav = click_wav(&t.lib.audio.join("a.wav"), 120.0, 4.0);
    fs::write(t.lib.audio.join("notes.txt"), b"not audio").unwrap();
    assert_eq!(reason(add(Path::new("relative/a.wav"))), "not_absolute");
    assert_eq!(
        reason(add(&t.lib.audio.join("notes.txt"))),
        "unsupported_format"
    );
    let moved = t.lib.root.path().join("share-aside");
    fs::rename(&t.lib.share, &moved).unwrap();
    assert_eq!(reason(add(&wav)), "share_missing");
    fs::rename(&moved, &t.lib.share).unwrap();
    assert_eq!(t.master(), before, "nothing written");
    // Written once (the override), then refused as a duplicate.
    assert!(matches!(add(&wav), AddOutcome::Added(_)));
    t.sidecars(&["master.db-wal", "master.db-shm"]);
    assert_eq!(reason(add(&wav)), "already_in_library");

    // The edit's own refusals.
    let t = target();
    t.sidecars(&["master.db-wal", "master.db-shm"]);
    let before = t.master();
    let options = EditTrackOptions {
        override_write_checks: true,
        ..edit_granted(None)
    };
    for (id, edit, want) in [
        ("424242", set(EditField::Genre, "Techno"), "not_found"),
        ("x-1", set(EditField::Genre, "Techno"), "not_found"),
        (TRACK, set(EditField::Year, "abc"), "invalid_value"),
        (TRACK, set(EditField::Rating, "6"), "invalid_value"),
    ] {
        match with_apps_running(&running, || {
            rbx_sdk::edit_track(&t.lib.master, id, &edit, &options)
        }) {
            EditOutcome::Refused(r) => assert_eq!(r.reason.to_string(), want, "{}", r.message),
            other => panic!("expected refused {want}, got {other:#?}"),
        }
    }
    assert_eq!(t.master(), before, "nothing written");

    // A delete with no ids.
    let options = DeleteTracksOptions {
        override_write_checks: true,
        ..delete_granted(None)
    };
    match with_apps_running(&running, || {
        rbx_sdk::delete_tracks(&t.lib.master, &[], &options)
    }) {
        DeleteOutcome::Failed(f) => {
            assert_eq!(f.error.kind, rbx_sdk::ErrorKind::InvalidOptions);
            assert!(!f.library_changed);
        }
        other => panic!("expected failed, got {other:#?}"),
    }
    assert_eq!(t.master(), before, "nothing written");
}

/// A real connection holding the copy open, the copy in WAL mode as
/// rekordbox's is: refused `not_at_rest` without the override. With it the
/// write goes ahead and the held connection then reads the change; the
/// read-back records the sidecar files the held connection keeps, as a
/// note, not a failure.
#[test]
fn a_held_connection_refuses_and_the_override_writes_beside_it() {
    for write in WRITES {
        let t = target();
        wal_mode(&t);
        let held = hold(&t.lib);
        assert!(t.folder_has("master.db-wal") && t.folder_has("master.db-shm"));
        let message = write.call(&t, false).refused("not_at_rest");
        assert!(
            message.contains("master.db-shm, master.db-wal"),
            "{write:?}: {message}"
        );

        let found = write.call(&t, true).written();
        assert_eq!(
            found,
            Some(sidecars(&["master.db-shm", "master.db-wal"])),
            "{write:?}"
        );
        // The writer has closed; the held connection keeps the sidecar
        // files, and reads what the write committed.
        assert!(t.folder_has("master.db-wal") && t.folder_has("master.db-shm"));
        match write {
            Write::Add => assert_eq!(
                text(
                    &held,
                    "SELECT CAST(count(*) AS TEXT) FROM djmdContent \
                     WHERE FileNameL = 'w2.wav' AND rb_local_deleted = 0"
                )
                .as_deref(),
                Some("1")
            ),
            Write::Edit => assert_eq!(
                text(
                    &held,
                    "SELECT g.Name FROM djmdContent c JOIN djmdGenre g ON g.ID = c.GenreID \
                     WHERE c.ID = '10001'"
                )
                .as_deref(),
                Some("Genre 2")
            ),
            Write::Delete => assert_eq!(
                text(
                    &held,
                    "SELECT CAST(rb_local_deleted AS TEXT) FROM djmdContent WHERE ID = '10001'"
                )
                .as_deref(),
                Some("1")
            ),
        }
        drop(held);
        assert!(!t.folder_has("master.db-wal") && !t.folder_has("master.db-shm"));
        assert_eq!(t.lib.copy().quick_check().unwrap(), ["ok"]);
    }
}

/// A held connection in the middle of a write transaction: SQLite's lock
/// holds, so upstream's write fails with "database is locked" (upstream
/// sets no busy timeout). `failed`, and `library_changed: true`, since the
/// SDK cannot tell whether upstream's transaction began. Here it did not:
/// the library is as it was.
#[test]
fn a_held_write_transaction_fails_the_write() {
    for write in WRITES {
        let t = target();
        wal_mode(&t);
        let held = hold(&t.lib);
        held.connection().execute_batch("BEGIN IMMEDIATE").unwrap();
        let tables_before = text(&held, "SELECT CAST(count(*) AS TEXT) FROM djmdContent");
        match write.call(&t, true) {
            Got::Failed { error, changed } => {
                assert!(changed, "{write:?}: {error:?}");
                assert!(
                    error.message.contains("locked"),
                    "{write:?}: {}",
                    error.message
                );
            }
            other => panic!("{write:?}: expected failed, got {other:#?}"),
        }
        held.connection().execute_batch("ROLLBACK").unwrap();
        assert_eq!(
            text(&held, "SELECT CAST(count(*) AS TEXT) FROM djmdContent"),
            tables_before
        );
        drop(held);
        let copy = t.lib.copy();
        assert_eq!(copy.quick_check().unwrap(), ["ok"]);
        let details = copy.track(TRACK).unwrap();
        assert_eq!(details.summary.genre.as_deref(), Some("House"), "{write:?}");
        assert_eq!(copy.info().tracks, 12, "{write:?}");
    }
}
