//! The write checks on fixture copies, for each of `add_track`, `edit_track`
//! (a field, and an artwork set, which writes into the share),
//! `delete_tracks`, `edit_my_tags`, `reload_tags` (a track pointed at a
//! tagged file in the temp folder), `edit_playlist` (the tree, and the
//! members: add, reorder, remove in turn) and `edit_cue` (a cue's comment):
//! the database's own
//! sidecar files (tier 1), a program running (tier 2, the process check
//! stood in for), the override and what
//! it never lifts, a real connection holding the copy open, and the
//! read-back with the override. The held connection is tried in this
//! process and in another one (this test binary run again as
//! `helper_holds_a_copy_open`), so SQLite's locks across processes are
//! proved too, and the holders: the program that has the copy open named,
//! with its pid, in `write_checks`, the refusals and `overridden_checks`.
//! Feature `write`; every library and every audio file is generated in a
//! temp folder. The add's second check is in `src/library/edit/add.rs`; the
//! real process check is `write_checks_apps.rs`; the holders' sources are
//! tested in `src/library/holders/`.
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
use std::io::{BufRead, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::SystemTime;

use edit_common::{
    add_track, click_wav, delete_granted, delete_tracks, edit_granted, edit_my_tags, edit_track,
    library, point_at, reload_tags, row_only, set, tag_edit, tagged_aiff, Lib,
};
use edit_common::{
    add_tracks, create, edit_playlist, playlist_granted, remove_tracks, rename, reorder,
};
use edit_common::{cue_granted, edit_cue};
use rbx_sdk::testing::{with_apps_running, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{
    write_checks, AccessMode, AddOutcome, AddTrackOptions, DeleteOutcome, DeleteTracksOptions,
    EditField, EditOutcome, EditTrackOptions, ErrorInfo, Holder, LibraryError, RunningApp,
    WriteChecks,
};
use rbx_sdk::{CueChange, CueOutcome, EditCueOptions};
use rbx_sdk::{EditPlaylistOptions, NewPlaylistKind, PlaylistOutcome};
use rbx_sdk::{MyTagOp, MyTagsOutcome, ReloadOutcome, TagField};

/// The track the edits change.
const TRACK: &str = "10001";

/// The track a reload reads again: pointed at a tagged file titled
/// [`RELOADED`] (`target`).
const RELOAD: &str = "10002";
/// The title of [`RELOAD`]'s file.
const RELOADED: &str = "Reloaded Title";

#[derive(Debug, Clone, Copy)]
enum Write {
    Add,
    Edit,
    Delete,
    MyTags,
    Playlist,
    Members,
    Artwork,
    Reload,
    Cue,
}

const WRITES: [Write; 9] = [
    Write::Add,
    Write::Edit,
    Write::Delete,
    Write::MyTags,
    Write::Playlist,
    Write::Members,
    Write::Artwork,
    Write::Reload,
    Write::Cue,
];

/// The track the member writes move: added to `Loose` (duplicates
/// allowed, so always a new entry), put first, taken out, in turn.
const MEMBER: &str = "10009";

/// The cue a cue write names: track 10000's hot cue A, whose comment each
/// write sets to `c<n>`.
const CUE: &str = "9001";

/// The tag a My Tag write `n` puts on the track, alone (a Replace): Peak
/// for an odd `n`, Warm-up for an even one, so the next write is a new set.
fn my_tag(n: u32) -> &'static str {
    if n % 2 == 1 {
        rbl_db::fixture::MY_TAG_PEAK
    } else {
        rbl_db::fixture::MY_TAG_WARM_UP
    }
}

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
    let lib = library(&LibrarySpec::default());
    let file = tagged_aiff(
        &lib,
        "reload.aiff",
        &[(TagField::Title, RELOADED), (TagField::Artist, "Bravo")],
        None,
    );
    point_at(&lib, RELOAD, &file);
    Target {
        lib,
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
            Write::Artwork => {
                // A new image each time, `w<n>.png`, filed for the track.
                let image = t.lib.audio.join(format!("w{n}.png"));
                fs::write(&image, rbx_sdk::testing::png_image(20 + n, 10)).unwrap();
                let options = EditTrackOptions {
                    access,
                    override_write_checks: override_checks,
                    ..edit_granted(None)
                };
                let edit = set(EditField::Artwork, &image.to_string_lossy());
                let outcome = if nothing_running {
                    edit_track(master, TRACK, &edit, &options)
                } else {
                    rbx_sdk::edit_track(master, TRACK, &edit, &options)
                };
                match outcome {
                    EditOutcome::Edited(e) => {
                        assert!(e.changed);
                        assert_eq!(e.artwork_files.as_ref().map(Vec::len), Some(3));
                        let shown = t.lib.copy().track(TRACK).unwrap().artwork_path;
                        assert_eq!(shown.map(rbx_sdk::FieldValue::Text), e.after);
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
            Write::Reload => {
                // The same file each time: the row written again.
                let options = EditTrackOptions {
                    access,
                    override_write_checks: override_checks,
                    ..edit_granted(None)
                };
                let outcome = if nothing_running {
                    reload_tags(master, RELOAD, &options)
                } else {
                    rbx_sdk::reload_tags(master, RELOAD, &options)
                };
                match outcome {
                    ReloadOutcome::Reloaded(r) => {
                        assert!(r.columns_written > 0);
                        let shown = t.lib.copy().track(RELOAD).unwrap().summary.title;
                        assert_eq!(shown, RELOADED);
                        Got::Written(r.overridden_checks)
                    }
                    ReloadOutcome::Refused(r) => Got::Refused {
                        reason: r.reason.to_string(),
                        message: r.message,
                    },
                    ReloadOutcome::Failed(f) => Got::Failed {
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
            Write::MyTags => {
                let tag = my_tag(n);
                let options = EditTrackOptions {
                    access,
                    override_write_checks: override_checks,
                    ..edit_granted(None)
                };
                let edit = tag_edit(MyTagOp::Replace, &[tag]);
                let outcome = if nothing_running {
                    edit_my_tags(master, TRACK, &edit, &options)
                } else {
                    rbx_sdk::edit_my_tags(master, TRACK, &edit, &options)
                };
                match outcome {
                    MyTagsOutcome::Edited(e) => {
                        assert_eq!(e.after.len(), 1, "{e:?}");
                        let shown = t.lib.copy().track(TRACK).unwrap().my_tags;
                        assert_eq!(shown.len(), 1, "{shown:?}");
                        assert_eq!(shown[0].id, tag);
                        Got::Written(e.overridden_checks)
                    }
                    MyTagsOutcome::Refused(r) => Got::Refused {
                        reason: r.reason.to_string(),
                        message: r.message,
                    },
                    MyTagsOutcome::Failed(f) => Got::Failed {
                        error: f.error,
                        changed: f.library_changed,
                    },
                }
            }
            Write::Playlist => {
                // A new playlist at the top each time, `w<n>`, first.
                let name = format!("w{n}");
                let options = EditPlaylistOptions {
                    access,
                    override_write_checks: override_checks,
                    ..playlist_granted()
                };
                let change = create(&name, None, NewPlaylistKind::Playlist, Some(0));
                let outcome = if nothing_running {
                    edit_playlist(master, &change, &options)
                } else {
                    rbx_sdk::edit_playlist(master, &change, &options)
                };
                match outcome {
                    PlaylistOutcome::Edited(e) => {
                        assert_eq!(e.playlist.name, name);
                        let copy = t.lib.copy();
                        assert!(copy
                            .playlists(false)
                            .iter()
                            .any(|p| p.id == e.playlist.id && p.name == name));
                        Got::Written(e.overridden_checks)
                    }
                    PlaylistOutcome::Refused(r) => Got::Refused {
                        reason: r.reason.to_string(),
                        message: r.message,
                    },
                    PlaylistOutcome::Failed(f) => Got::Failed {
                        error: f.error,
                        changed: f.library_changed,
                    },
                }
            }
            Write::Cue => {
                let comment = format!("c{n}");
                let options = EditCueOptions {
                    access,
                    override_write_checks: override_checks,
                    ..cue_granted()
                };
                let change = CueChange::Comment {
                    cue: CUE.into(),
                    comment: comment.clone(),
                };
                let outcome = if nothing_running {
                    edit_cue(master, &change, &options)
                } else {
                    rbx_sdk::edit_cue(master, &change, &options)
                };
                match outcome {
                    CueOutcome::Edited(e) => {
                        assert_eq!(
                            e.after.as_ref().map(|c| c.comment.as_str()),
                            Some(&*comment)
                        );
                        let shown = t.lib.copy().cues("10000").unwrap();
                        assert!(shown.iter().any(|c| c.id == CUE && c.comment == comment));
                        Got::Written(e.overridden_checks)
                    }
                    CueOutcome::Refused(r) => Got::Refused {
                        reason: r.reason.to_string(),
                        message: r.message,
                    },
                    CueOutcome::Failed(f) => Got::Failed {
                        error: f.error,
                        changed: f.library_changed,
                    },
                }
            }
            Write::Members => {
                // Each a write: an add (duplicates allowed), a reorder
                // (every entry written), a remove of the track added.
                let loose = rbx_sdk::testing::ids::LOOSE;
                let change = match n % 3 {
                    1 => add_tracks(loose, &[MEMBER], true),
                    2 => reorder(loose, &[MEMBER]),
                    _ => remove_tracks(loose, &[MEMBER]),
                };
                let options = EditPlaylistOptions {
                    access,
                    override_write_checks: override_checks,
                    ..playlist_granted()
                };
                let outcome = if nothing_running {
                    edit_playlist(master, &change, &options)
                } else {
                    rbx_sdk::edit_playlist(master, &change, &options)
                };
                match outcome {
                    PlaylistOutcome::Edited(e) => {
                        assert_eq!(e.op, change.op());
                        let shown = t
                            .lib
                            .copy()
                            .playlists(true)
                            .into_iter()
                            .find(|p| p.id == loose)
                            .unwrap()
                            .track_ids
                            .unwrap();
                        assert_eq!(
                            e.after,
                            Some(rbx_sdk::PlaylistValue::Members(shown)),
                            "{change:?}"
                        );
                        Got::Written(e.overridden_checks)
                    }
                    PlaylistOutcome::Refused(r) => Got::Refused {
                        reason: r.reason.to_string(),
                        message: r.message,
                    },
                    PlaylistOutcome::Failed(f) => Got::Failed {
                        error: f.error,
                        changed: f.library_changed,
                    },
                }
            }
        }
    }
}

/// What the checks find for sidecar files `names` that `holders` have open
/// (none: orphaned): the holders are looked for, since the files were
/// found.
fn sidecars(names: &[&str], holders: Vec<Holder>) -> WriteChecks {
    WriteChecks {
        sidecars: names.iter().map(ToString::to_string).collect(),
        holders: Some(holders),
        ..WriteChecks::default()
    }
}

/// This test binary's file name: a process's name as the system gives it
/// is this, or the start of it (Linux keeps 15 bytes).
fn binary_name() -> String {
    std::env::current_exe()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// The one holder `found` names: `pid`, under this test binary's name.
fn one_holder(found: &WriteChecks, pid: u32) -> Holder {
    let holders = found.holders.clone().expect("holders looked for");
    assert_eq!(found.holders_error, None);
    assert_eq!(holders.len(), 1, "{holders:?}");
    let holder = holders[0].clone();
    assert_eq!(holder.pid, pid, "{holders:?}");
    assert!(
        !holder.name.is_empty() && binary_name().starts_with(&holder.name),
        "{holder:?} is not {}",
        binary_name()
    );
    holder
}

/// Upstream's read-write open of the copy, kept: another program that has
/// the library open, as rekordbox holds its own. A read makes SQLite set up
/// its sidecar files. The test's own setup, never a write under test.
fn hold(lib: &Lib) -> rbl_db::Library {
    hold_path(&lib.master)
}

/// [`hold`] by the `master.db`'s path.
fn hold_path(master: &Path) -> rbl_db::Library {
    let location = rbl_db::LibraryLocation {
        master_db: master.to_path_buf(),
        share_root: master.with_file_name("share"),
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
    let _: u32 = tracks.parse().unwrap();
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
                && message.contains("no program of yours on this machine has it open")
                && message.contains("override the write checks"),
            "{write:?}: {message}"
        );
        assert_eq!(t.master(), before, "{write:?}: nothing written");
        assert!(t.folder_has("master.db-wal") && t.folder_has("master.db-shm"));
        let found = with_apps_running(&[], || write_checks(&t.lib.master)).unwrap();
        assert_eq!(found, sidecars(&["master.db-shm", "master.db-wal"], vec![]));

        let found = write.call(&t, true).written();
        assert_eq!(
            found,
            Some(sidecars(&["master.db-shm", "master.db-wal"], vec![])),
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
            "rekordbox's agent is running on this machine and may have this library open, though \
             no program of yours on this machine has it open now: quit it, or override the write \
             checks",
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
                holders: Some(vec![]),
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
/// edit's and the My Tag edit's `not_found` and `invalid_value`, the
/// playlist edit's `not_found`, `wrong_kind` and `invalid_value`, the cue
/// edit's `not_found`, `pad_taken`, `wrong_kind` and `invalid_value`, and a
/// delete with no ids, a member edit with no track and a cue edit's loop
/// add refuse (or fail) exactly as without it, with nothing written.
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

    // The My Tag edit's own refusals.
    for (id, tag, want) in [
        ("424242", rbl_db::fixture::MY_TAG_PEAK, "not_found"),
        ("x-1", rbl_db::fixture::MY_TAG_PEAK, "not_found"),
        (TRACK, "424242", "invalid_value"),
        (TRACK, rbl_db::fixture::MY_TAG_CATEGORY, "invalid_value"),
    ] {
        let edit = tag_edit(MyTagOp::Add, &[tag]);
        match with_apps_running(&running, || {
            rbx_sdk::edit_my_tags(&t.lib.master, id, &edit, &options)
        }) {
            MyTagsOutcome::Refused(r) => assert_eq!(r.reason.to_string(), want, "{}", r.message),
            other => panic!("expected refused {want}, got {other:#?}"),
        }
    }
    assert_eq!(t.master(), before, "nothing written");

    // The playlist edit's own refusals.
    let options = EditPlaylistOptions {
        override_write_checks: true,
        ..playlist_granted()
    };
    for (change, want) in [
        (
            create("x", Some("424242"), NewPlaylistKind::Playlist, None),
            "not_found",
        ),
        (rename("x-1", "x"), "not_found"),
        (
            create("x", Some("900002"), NewPlaylistKind::Folder, Some(0)),
            "wrong_kind",
        ),
        (add_tracks("900001", &["10009"], false), "wrong_kind"),
        (add_tracks("900005", &["424242"], true), "not_found"),
        (reorder("900002", &["10001"]), "invalid_value"),
        (
            remove_tracks("900005", &["10003", "10003"]),
            "invalid_value",
        ),
    ] {
        match with_apps_running(&running, || {
            rbx_sdk::edit_playlist(&t.lib.master, &change, &options)
        }) {
            PlaylistOutcome::Refused(r) => {
                assert_eq!(r.reason.to_string(), want, "{}", r.message);
            }
            other => panic!("expected refused {want}, got {other:#?}"),
        }
    }
    assert_eq!(t.master(), before, "nothing written");
    // A member edit with no track.
    match with_apps_running(&running, || {
        rbx_sdk::edit_playlist(&t.lib.master, &reorder("900005", &[]), &options)
    }) {
        PlaylistOutcome::Failed(f) => {
            assert_eq!(f.error.kind, rbx_sdk::ErrorKind::InvalidOptions);
            assert!(!f.library_changed);
        }
        other => panic!("expected failed, got {other:#?}"),
    }
    assert_eq!(t.master(), before, "nothing written");

    // The reload's own refusals: ids no track has, and a track whose
    // stored path is not a file here.
    let options = EditTrackOptions {
        override_write_checks: true,
        ..edit_granted(None)
    };
    for (id, want) in [
        ("424242", "not_found"),
        ("x-1", "not_found"),
        (TRACK, "file_unreachable"),
    ] {
        match with_apps_running(&running, || {
            rbx_sdk::reload_tags(&t.lib.master, id, &options)
        }) {
            ReloadOutcome::Refused(r) => assert_eq!(r.reason.to_string(), want, "{}", r.message),
            other => panic!("expected refused {want}, got {other:#?}"),
        }
    }
    assert_eq!(t.master(), before, "nothing written");

    // The cue edit's own refusals: a cue no row has, a taken pad (for a
    // cue and for a loop), a memory cue moved to a pad, a colour outside
    // the cue's list, a beat length upstream's app does not make.
    let options = EditCueOptions {
        override_write_checks: true,
        ..cue_granted()
    };
    for (change, want) in [
        (
            CueChange::Delete {
                cue: "424242".into(),
            },
            "not_found",
        ),
        (
            CueChange::Add {
                track: "10000".into(),
                pad: rbx_sdk::CuePad::Hot('A'),
                position_ms: 3000,
            },
            "pad_taken",
        ),
        (
            CueChange::AddLoop {
                track: "10000".into(),
                pad: rbx_sdk::CuePad::Hot('B'),
                in_ms: 3000,
                out_ms: 4000,
                beats: None,
            },
            "pad_taken",
        ),
        (
            CueChange::AddLoop {
                track: "10000".into(),
                pad: rbx_sdk::CuePad::Memory,
                in_ms: 3000,
                out_ms: 4000,
                beats: Some(rbx_sdk::BeatLoop {
                    numerator: 3,
                    denominator: 2,
                }),
            },
            "invalid_value",
        ),
        (
            CueChange::Pad {
                cue: "9004".into(),
                pad: 'C',
            },
            "wrong_kind",
        ),
        (
            CueChange::Color {
                cue: CUE.into(),
                color: Some(21),
            },
            "invalid_value",
        ),
    ] {
        match with_apps_running(&running, || {
            rbx_sdk::edit_cue(&t.lib.master, &change, &options)
        }) {
            CueOutcome::Refused(r) => assert_eq!(r.reason.to_string(), want, "{}", r.message),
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
/// rekordbox's is: refused `not_at_rest` without the override, naming this
/// process. With it the write goes ahead and the held connection then reads
/// the change; the read-back records the sidecar files the held connection
/// keeps, as a note, not a failure, and the checks name this process.
#[test]
fn a_held_connection_refuses_and_the_override_writes_beside_it() {
    for write in WRITES {
        let t = target();
        wal_mode(&t);
        let held = hold(&t.lib);
        assert!(t.folder_has("master.db-wal") && t.folder_has("master.db-shm"));
        let me = std::process::id();
        let message = write.call(&t, false).refused("not_at_rest");
        assert!(
            message.contains("master.db-shm, master.db-wal")
                && message.contains(&format!("(pid {me})")),
            "{write:?}: {message}"
        );

        let found = write.call(&t, true).written().unwrap();
        let holder = one_holder(&found, me);
        assert_eq!(
            found,
            sidecars(&["master.db-shm", "master.db-wal"], vec![holder]),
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
            Write::MyTags => assert_eq!(
                text(
                    &held,
                    "SELECT group_concat(MyTagID) FROM djmdSongMyTag \
                     WHERE ContentID = '10001' AND rb_local_deleted = 0"
                )
                .as_deref(),
                Some(my_tag(2))
            ),
            Write::Playlist => assert_eq!(
                text(
                    &held,
                    "SELECT CAST(count(*) AS TEXT) FROM djmdPlaylist \
                     WHERE Name = 'w2' AND rb_local_deleted = 0"
                )
                .as_deref(),
                Some("1")
            ),
            // The second write's image, filed under the share.
            Write::Artwork => assert_eq!(
                text(
                    &held,
                    "SELECT CAST(ImagePath LIKE '/PIONEER/Artwork/%/artwork.png' AS TEXT) \
                     FROM djmdContent WHERE ID = '10001'"
                )
                .as_deref(),
                Some("1")
            ),
            // The second reload: the file's title, the row written again.
            Write::Reload => assert_eq!(
                text(
                    &held,
                    "SELECT Title || ' ' || CAST(rb_local_usn > 1000 AS TEXT) FROM djmdContent \
                     WHERE ID = '10002'"
                )
                .as_deref(),
                Some("Reloaded Title 1")
            ),
            // The second write's comment.
            Write::Cue => assert_eq!(
                text(&held, "SELECT Comment FROM djmdCue WHERE ID = '9001'").as_deref(),
                Some("c2")
            ),
            // The second write, a reorder: both of Loose's entries written.
            Write::Members => assert_eq!(
                text(
                    &held,
                    "SELECT CAST(count(*) AS TEXT) FROM djmdSongPlaylist \
                     WHERE PlaylistID = '900005' AND rb_local_deleted = 0 AND rb_local_usn > 1000"
                )
                .as_deref(),
                Some("2")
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

/// The variables that make `helper_holds_a_copy_open` hold a copy: the
/// `master.db`'s path, and `write` to hold a write transaction too. Read
/// by this test binary only.
const HOLD_DB: &str = "RBX_SDK_TEST_HOLD_DB";
const HOLD_MODE: &str = "RBX_SDK_TEST_HOLD_MODE";
/// What the helper prints once it holds the copy.
const HOLDING: &str = "rbx-sdk-test: holding the copy";

/// Not a test of its own: [`held_in_another_process`] runs this test
/// binary again with this test only, so another process holds the copy
/// open, as rekordbox would. It holds it until its stdin closes. Without
/// the variable it does nothing.
#[test]
#[ignore = "a helper: the tests here run it in another process"]
fn helper_holds_a_copy_open() {
    let Some(master) = std::env::var_os(HOLD_DB) else {
        return;
    };
    let held = hold_path(&PathBuf::from(master));
    let write = std::env::var(HOLD_MODE).is_ok_and(|mode| mode == "write");
    if write {
        held.connection().execute_batch("BEGIN IMMEDIATE").unwrap();
    }
    let mut out = std::io::stdout();
    writeln!(out, "{HOLDING}").unwrap();
    out.flush().unwrap();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    if write {
        held.connection().execute_batch("ROLLBACK").unwrap();
    }
}

/// Another process holding the copy open. Killed and reaped on drop, a
/// failed assert included; it also ends by itself when its stdin closes.
struct OtherProcess {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl Drop for OtherProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl OtherProcess {
    /// Closes its stdin: it lets the copy go and ends.
    fn release(mut self) {
        drop(self.child.stdin.take());
        let status = self.child.wait().unwrap();
        assert!(status.success(), "the other process ended with {status}");
    }
}

/// Starts this test binary again as `helper_holds_a_copy_open` on the
/// copy, and waits until it holds it.
fn held_in_another_process(lib: &Lib, write: bool) -> OtherProcess {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "helper_holds_a_copy_open",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HOLD_DB, &lib.master)
        .env(HOLD_MODE, if write { "write" } else { "read" })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let mut other = OtherProcess {
        child,
        out: BufReader::new(out),
    };
    let mut line = String::new();
    loop {
        line.clear();
        let read = other.out.read_line(&mut line).unwrap();
        assert!(read > 0, "the other process ended before it held the copy");
        if line.contains(HOLDING) {
            return other;
        }
    }
}

/// A connection in another process, the copy in WAL mode: refused
/// `not_at_rest` without the override; with it, written beside it, and
/// the sidecar files it keeps recorded. The same process in a write
/// transaction: SQLite's lock holds across processes, so the write is
/// `failed`, "database is locked", `library_changed: true`, and the
/// library is as it was.
#[test]
fn another_process_holding_the_copy() {
    for write in WRITES {
        let t = target();
        wal_mode(&t);
        let other = held_in_another_process(&t.lib, false);
        assert!(t.folder_has("master.db-wal") && t.folder_has("master.db-shm"));
        let pid = other.child.id();
        let message = write.call(&t, false).refused("not_at_rest");
        assert!(
            message.contains("master.db-shm, master.db-wal")
                && message.contains(&format!("(pid {pid})")),
            "{write:?}: {message}"
        );
        let found = write.call(&t, true).written().unwrap();
        let holder = one_holder(&found, pid);
        assert_eq!(
            found,
            sidecars(&["master.db-shm", "master.db-wal"], vec![holder]),
            "{write:?}"
        );
        assert!(t.folder_has("master.db-wal") && t.folder_has("master.db-shm"));
        other.release();
        assert!(!t.folder_has("master.db-wal") && !t.folder_has("master.db-shm"));

        let copy = t.lib.copy();
        let tracks = copy.info().tracks;
        let genre = copy.track(TRACK).ok().and_then(|d| d.summary.genre);
        drop(copy);
        let other = held_in_another_process(&t.lib, true);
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
        other.release();
        let copy = t.lib.copy();
        assert_eq!(copy.quick_check().unwrap(), ["ok"]);
        assert_eq!(copy.info().tracks, tracks, "{write:?}");
        assert_eq!(
            copy.track(TRACK).ok().and_then(|d| d.summary.genre),
            genre,
            "{write:?}"
        );
    }
}

/// The holders, end to end: another process holding the copy open (the
/// helper above) is named with its pid by `write_checks`, in each write's
/// `not_at_rest` refusal and, with the override, in `overridden_checks`.
/// This process, holding the copy beside it, is named too. Once both let
/// go, neither is: with the sidecar files gone the checks are clear and do
/// not look; with a program running they look and find none. A holder
/// never refuses by itself: with the override the write goes ahead.
#[test]
fn the_programs_holding_the_copy_are_named() {
    let t = target();
    wal_mode(&t);
    let other = held_in_another_process(&t.lib, false);
    let pid = other.child.id();
    let found = with_apps_running(&[], || write_checks(&t.lib.master)).unwrap();
    assert_eq!(found.sidecars, ["master.db-shm", "master.db-wal"]);
    assert_eq!(found.apps_running, []);
    let holder = one_holder(&found, pid);
    for write in WRITES {
        let message = write.call(&t, false).refused("not_at_rest");
        assert!(
            message.contains(&format!(
                "the database's SQLite sidecar files, and it is open by {} (pid {pid}): close the \
                 program that has it open, or override the write checks",
                holder.name
            )),
            "{write:?}: {message}"
        );
        // With the override and a program running too: written, and both
        // recorded, the holder with them.
        let found = with_apps_running(&[RunningApp::Rbxport], || write.call_sdk(&t, true))
            .written()
            .unwrap();
        assert_eq!(found.apps_running, [RunningApp::Rbxport]);
        assert_eq!(one_holder(&found, pid), holder, "{write:?}");
    }

    // This process holding it as well: both, sorted by pid.
    let held = hold(&t.lib);
    let me = std::process::id();
    let found = with_apps_running(&[], || write_checks(&t.lib.master)).unwrap();
    let mut pids = vec![pid, me];
    pids.sort_unstable();
    assert_eq!(
        found
            .holders
            .as_ref()
            .map(|h| h.iter().map(|h| h.pid).collect::<Vec<_>>()),
        Some(pids)
    );
    drop(held);

    other.release();
    assert!(!t.folder_has("master.db-wal") && !t.folder_has("master.db-shm"));
    let found = with_apps_running(&[], || write_checks(&t.lib.master)).unwrap();
    assert_eq!(found, WriteChecks::default(), "clear: not looked for");
    let found = with_apps_running(&[RunningApp::Rbxport], || write_checks(&t.lib.master)).unwrap();
    assert_eq!(found.holders, Some(vec![]), "{found:?}");
}
