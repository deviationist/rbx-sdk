//! `edit_cue` (feature `write`): one change to one track's cues in a
//! library copy (a hot cue or a memory cue added, a cue point or a loop; a
//! hot cue to another pad; a cue's colour or comment; a memory loop made
//! the Active Loop, or no longer; a cue deleted), through the call
//! upstream's app makes for it, read back.
//!
//! The steps are `docs/library-edits.md` (*Cues*), numbered as there. The
//! library does not change before step 7, and every refusal is made before
//! it; from step 7 on a failure is `failed` with `library_changed: true`.
//!
//! The checks before the call are `library/cues.rs`'s ([`cues::check`]):
//! upstream's app's rules, which live in its command layer, restated with
//! their sources, run here in the writer's session on the writer's own
//! connection, so a dry run (`LibraryCopy::check_cue_change`) and the edit
//! answer the same. They find the cue live by upstream's own predicate
//! before any call: four of upstream's calls (`set_cue_comment`,
//! `delete_cue`, the update of `set_cue_colour`, and `move_cue`, which is
//! not taken) write the update counter even when they match no row.
//!
//! The writes are upstream's: `Writer::add_cue`, `move_hot_cue`,
//! `set_cue_colour`, `set_cue_comment`, `set_active_loop` and
//! `delete_cue`, each one transaction, and `add_beat_loop`, two: the
//! loop's start (`add_cue`'s row, committed), then its end (`OutMsec`,
//! `BeatLoopSize`, a second update number). A failure in the second leaves
//! a cue with no end: the same session reads the track's rows again and the
//! failure names the new row shaped as that start, with the update number
//! foreseen (`partial_cue`), as a create at an index names the node it left
//! (`edit_playlist`); another new row is listed, never named. A memory add within 20 ms of a
//! MEMORY entry is not called (the app's `apply_recorded` answers it with
//! the entry). A pad move to the cue's own pad is not called either: the
//! app's `apply` would call `move_hot_cue` for it (upstream answers one row
//! and writes nothing), but the app's interface never sends it, and the SDK
//! skips the call so that what it reports (`rows: 0`) is what was written.
//! An Active Loop set to the state it has is called, as the app calls it,
//! and upstream writes nothing; a colour or a comment the cue holds already
//! is called and written again, as the app does. A write upstream could not
//! number (its `next_usn` would fail) is refused by the cue check first.
//! With no call made (a match, a pad move to its own pad) a failure after
//! step 5 says `library_changed: false`. Upstream's refusals the SDK tells
//! apart are told by their messages, pinned against upstream's source
//! (`messages_are_upstreams`), and are `refused` only when the same session
//! reads the track's cue rows and the update counter as they were. The SDK
//! writes no SQL of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use rbl_db::write::Writer;

use super::model::{
    CueChange, CueCheck, CueEdited, CueFailure, CueOp, CueOutcome, CuePad, CueRefusal,
    CueRefusalReason, CueTrack, EditCueOptions, PadShift,
};
use super::read::{self, OtherCues, TableMark, TypedRow};
use super::target::{self, folder_of, sidecar_names, Checks, READ_ONLY_MESSAGE};
use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::library::apps::apps_running;
use crate::library::copy::LibraryCopy;
use crate::library::cues;
use crate::library::model::{CueInfo, LibraryOptions, RunningApp, WriteChecks};
use crate::library::open::{self, guard};
use crate::version::EDIT_SCHEMA_VERSION;

// Upstream's refusals the SDK tells apart (`crates/rbl-db/src/write.rs` at
// `v1.11.0`), each pinned against upstream's source
// (`messages_are_upstreams`) and by behaviour
// (`tests/edit_upstream_pins.rs`). After step 5's checks none comes but in
// a race, or a library another program changed meanwhile.
/// `add_cue`'s `no track <id>`: the track not live, or its `UUID` not
/// text; inside its transaction, before it writes.
const NO_TRACK: &str = "no track ";
/// `move_hot_cue`'s and `set_active_loop`'s `no cue <id>`: no live row with
/// the id; inside their transactions, before they write.
const NO_CUE: &str = "no cue ";
/// `add_cue`'s `<kind> is not a cue kind rekordbox uses`, before anything.
const NOT_A_KIND: &str = " is not a cue kind rekordbox uses";
/// `move_hot_cue`'s `<kind> is not a hot cue slot rekordbox has`, before
/// anything.
const NOT_A_SLOT: &str = " is not a hot cue slot rekordbox has";
/// `move_hot_cue`'s refusal of a memory cue (`Kind` 0).
const MEMORY_NO_SLOT: &str = "a memory cue has no hot cue slot";
/// `move_hot_cue`'s `cue <id> is not in a hot cue slot`.
const NOT_IN_A_SLOT: (&str, &str) = ("cue ", " is not in a hot cue slot");
/// `set_active_loop`'s refusal of a cue that is not a memory loop.
const NOT_A_MEMORY_LOOP: &str = "only a memory loop can be the Active Loop";
/// `set_cue_colour`'s refusal of a value past its kind's range.
const OUTSIDE_THE_PALETTE: &str = "cue colour is outside rekordbox's palette";
/// `add_beat_loop`'s refusal of an end at or before the start, before
/// anything.
const LOOP_ENDS: &str = "a loop has to end after it starts";
/// `add_beat_loop`'s refusal of a beat length with a zero half, before
/// anything.
const BEATS_NEED_A_LENGTH: &str = "a beat loop needs a length";

/// The tables upstream's cue calls write: the cues and the update
/// counter's. Every other table must be as it was (the read-back's
/// `tables_moved`); so must the other tracks' cue rows (`other_cues`).
const TABLES_WRITTEN: &[&str] = &["djmdCue", "agentRegistry"];

/// Why the edit stopped.
#[derive(Debug)]
enum Stop {
    Refused {
        reason: CueRefusalReason,
        message: String,
    },
    Failed {
        error: ErrorInfo,
        library_changed: bool,
        /// A loop add whose start was written and whose end was not: the
        /// cue it left.
        partial_cue: Option<String>,
    },
}

fn refuse(reason: CueRefusalReason, message: impl Into<String>) -> Stop {
    Stop::Refused {
        reason,
        message: message.into(),
    }
}

fn fail(kind: ErrorKind, message: impl Into<String>, library_changed: bool) -> Stop {
    Stop::Failed {
        error: ErrorInfo {
            kind,
            message: message.into(),
        },
        library_changed,
        partial_cue: None,
    }
}

fn fail_library(e: &LibraryError, library_changed: bool) -> Stop {
    Stop::Failed {
        error: e.info(),
        library_changed,
        partial_cue: None,
    }
}

/// The kind of failure an upstream database error is.
fn db_error_kind(e: &rbl_db::DbError) -> ErrorKind {
    match e {
        rbl_db::DbError::Io(io) if io.kind() == io::ErrorKind::NotFound => ErrorKind::NotFound,
        rbl_db::DbError::Io(_) | rbl_db::DbError::Open(_) | rbl_db::DbError::KeyDerivation(_) => {
            ErrorKind::Unreadable
        }
        _ => ErrorKind::Internal,
    }
}

/// An upstream database error as a failure.
fn fail_db(what: &str, e: &rbl_db::DbError, library_changed: bool) -> Stop {
    fail(db_error_kind(e), format!("{what}: {e}"), library_changed)
}

/// The library-changed failure of a step after upstream's call.
fn broken(message: impl Into<String>) -> Stop {
    fail(ErrorKind::Internal, message, true)
}

/// Makes one change to one track's cues in the library copy `master_db`,
/// through the call upstream's app makes for it, and reads the copy back
/// through a fresh private copy before it answers.
///
/// An add names its track by id, every other change its cue by the id
/// `LibraryCopy::cues` gives. Before anything is written the change goes
/// through the checks `LibraryCopy::check_cue_change` makes, upstream's
/// app's rules (`docs/library.md`, *Cues*), on the copy as the writer
/// opened it: a hot cue add on a pad that holds one is `pad_taken`; a
/// memory add within 20 ms of a MEMORY entry is that entry (`matched`,
/// nothing written), and with ten entries `memory_full`; a colour outside
/// the cue's list, a comment the app's one-line field cannot send and a
/// position past the track's end are `invalid_value`; a pad move of a cue
/// that is not a hot cue and an Active Loop of a cue that is not a memory
/// loop are `wrong_kind`; a cue or track that is not live is `not_found`.
/// A pad move to the cue's own pad writes nothing (`changed: false`,
/// `rows: 0`); so does an Active Loop set to the state it has. A colour or
/// a comment the cue holds already is written again (`changed: false`,
/// `rows: 1`), as upstream's app writes it. A pad move shifts the hot cues
/// between the two pads one pad toward the pad the cue left (`shifted`);
/// turning an Active Loop on puts the track's Active Loop back to a memory
/// loop (`active_loop_cleared`). A loop add (`CueChange::AddLoop`) is
/// upstream's two transactions, the loop's start, then its end: when the
/// second fails, the outcome is `failed`, `library_changed: true`, and
/// `partial_cue` names the cue left with no end. There is no Undo: the way
/// back is the copy the caller keeps.
///
/// The target is a copy the caller owns, never the installed library. With
/// `options.access` read-only (the default) the answer is `refused`
/// (`read_only_mode`) before anything is looked at. The write checks refuse
/// a library whose folder holds the database's sidecar files
/// (`not_at_rest`) and any write while rekordbox, its agent or rbxport runs
/// on this machine (`app_running`), unless `options.override_write_checks`
/// is set. Every refusal is made before the library's content changes. See
/// `docs/library-edits.md`, *Cues*.
#[must_use]
pub fn edit_cue(master_db: &Path, change: &CueChange, options: &EditCueOptions) -> CueOutcome {
    if options.access == AccessMode::ReadOnly {
        return outcome(
            change,
            Err(refuse(CueRefusalReason::ReadOnlyMode, READ_ONLY_MESSAGE)),
        );
    }
    let installed = match open::detect_installed() {
        Ok(found) => found,
        Err(e) => return outcome(change, Err(fail_library(&e, false))),
    };
    edit_with(master_db, change, options, &installed, &apps_running)
}

/// [`edit_cue`] past the access check, with the installed library's paths
/// and the process check given (a test names them without touching the
/// environment or the machine's processes).
///
/// Every upstream call is guarded at its step, so a panic there is `failed`
/// with what the step knows of the library. A panic anywhere else is caught
/// here too: `failed`, `internal`, and `library_changed: true`, since where
/// it happened is not known. Nothing unwinds out of `edit_cue`.
pub(crate) fn edit_with(
    master_db: &Path,
    change: &CueChange,
    options: &EditCueOptions,
    installed: &[PathBuf],
    apps: &dyn Fn() -> Vec<RunningApp>,
) -> CueOutcome {
    let checks = Checks {
        installed,
        apps,
        overriding: options.override_write_checks,
    };
    outcome(change, caught(|| run(master_db, change, options, &checks)))
}

/// Runs an edit; a panic that escaped every step's own guard is `failed`
/// (`internal`) with `library_changed: true`.
fn caught(edit: impl FnOnce() -> Result<CueEdited, Stop>) -> Result<CueEdited, Stop> {
    guard("editing the cues", edit).unwrap_or_else(|e| Err(fail_library(&e, true)))
}

/// What a change names, as given: an add's track, an edit's cue.
fn named(change: &CueChange) -> (Option<String>, Option<String>) {
    match change {
        CueChange::Add { track, .. } | CueChange::AddLoop { track, .. } => {
            (Some(track.clone()), None)
        }
        CueChange::Pad { cue, .. }
        | CueChange::Color { cue, .. }
        | CueChange::Comment { cue, .. }
        | CueChange::ActiveLoop { cue, .. }
        | CueChange::Delete { cue } => (None, Some(cue.clone())),
    }
}

fn outcome(change: &CueChange, result: Result<CueEdited, Stop>) -> CueOutcome {
    let op = change.op();
    let (track, cue) = named(change);
    match result {
        Ok(edited) => CueOutcome::Edited(edited),
        Err(Stop::Refused { reason, message }) => CueOutcome::Refused(CueRefusal {
            schema_version: EDIT_SCHEMA_VERSION,
            op,
            track,
            cue,
            reason,
            message,
        }),
        Err(Stop::Failed {
            error,
            library_changed,
            partial_cue,
        }) => CueOutcome::Failed(CueFailure {
            schema_version: EDIT_SCHEMA_VERSION,
            op,
            track,
            cue,
            error,
            library_changed,
            partial_cue,
        }),
    }
}

/// Step 2, the shared target guard and the write checks. Gives what the
/// checks found.
fn check_target(master_db: &Path, checks: &Checks<'_>) -> Result<WriteChecks, Stop> {
    target::check(master_db, checks).map_err(|r| {
        let reason = match r.problem {
            target::Problem::NotAtRest => CueRefusalReason::NotAtRest,
            target::Problem::Unsafe => CueRefusalReason::TargetUnsafe,
            target::Problem::AppRunning => CueRefusalReason::AppRunning,
            // The process check panicked: fail closed, nothing written.
            target::Problem::CheckFailed => {
                return fail(ErrorKind::Internal, r.message, false);
            }
        };
        refuse(reason, r.message)
    })
}

/// Step 3: what needs no library (the ids, the letter, the colour, the
/// comment), refused before upstream's writer opens the copy: the cue
/// check's own first part ([`cues::arguments`]).
fn check_input(change: &CueChange) -> Result<(), Stop> {
    match cues::arguments(change) {
        None => Ok(()),
        Some(CueCheck::WouldRefuse { reason, message }) => Err(refuse(reason, message)),
        Some(other) => Err(fail(
            ErrorKind::Internal,
            format!("the cue check's arguments gave {other:?}, not a refusal"),
            false,
        )),
    }
}

/// The `Kind` an add's pad is stored as: 0 for the MEMORY list, a hot
/// cue's by its letter (upstream's app's `CueKind::number`, `cues.rs:44`,
/// through `rbl_index::Cue::kind_of_letter`). A letter past `P` was refused
/// at step 3.
fn kind_of(pad: CuePad) -> Option<u8> {
    match pad {
        CuePad::Memory => Some(rbl_index::Cue::MEMORY),
        CuePad::Hot(letter) => rbl_index::Cue::kind_of_letter(letter),
    }
}

/// Whether upstream's refusal `message` is one the SDK tells apart for
/// `change`, and as what: the pinned message, for exactly that track or
/// cue (or kind).
fn upstream_refusal(change: &CueChange, message: &str) -> Option<CueRefusalReason> {
    let is_for = |prefix: &str, id: &str| message.strip_prefix(prefix) == Some(id);
    let kind_said = |suffix: &str, kind: Option<u8>| {
        kind.is_some_and(|kind| message.strip_suffix(suffix) == Some(kind.to_string().as_str()))
    };
    match change {
        CueChange::Add { track, pad, .. } => {
            if is_for(NO_TRACK, track) {
                Some(CueRefusalReason::NotFound)
            } else if kind_said(NOT_A_KIND, kind_of(*pad)) {
                Some(CueRefusalReason::InvalidValue)
            } else {
                None
            }
        }
        CueChange::Pad { cue, pad } => {
            if is_for(NO_CUE, cue) {
                Some(CueRefusalReason::NotFound)
            } else if message == MEMORY_NO_SLOT
                || message
                    .strip_prefix(NOT_IN_A_SLOT.0)
                    .and_then(|rest| rest.strip_suffix(NOT_IN_A_SLOT.1))
                    == Some(cue.as_str())
            {
                Some(CueRefusalReason::WrongKind)
            } else if kind_said(NOT_A_SLOT, kind_of(CuePad::Hot(*pad))) {
                Some(CueRefusalReason::InvalidValue)
            } else {
                None
            }
        }
        CueChange::Color { .. } => {
            (message == OUTSIDE_THE_PALETTE).then_some(CueRefusalReason::InvalidValue)
        }
        CueChange::ActiveLoop { cue, .. } => {
            if is_for(NO_CUE, cue) {
                Some(CueRefusalReason::NotFound)
            } else if message == NOT_A_MEMORY_LOOP {
                Some(CueRefusalReason::WrongKind)
            } else {
                None
            }
        }
        CueChange::AddLoop { track, pad, .. } => {
            if is_for(NO_TRACK, track) {
                Some(CueRefusalReason::NotFound)
            } else if kind_said(NOT_A_KIND, kind_of(*pad))
                || message == LOOP_ENDS
                || message == BEATS_NEED_A_LENGTH
            {
                Some(CueRefusalReason::InvalidValue)
            } else {
                None
            }
        }
        CueChange::Comment { .. } | CueChange::Delete { .. } => None,
    }
}

/// What step 5's check said the call is.
#[derive(Debug, Clone)]
enum Plan {
    /// Upstream's call is made and writes.
    Write {
        shifted: Vec<PadShift>,
        active_loop_cleared: Option<String>,
        written_again: bool,
    },
    /// A memory add within 20 ms of this entry: not called.
    Matched { cue: String },
    /// A pad move to the cue's own pad (not called), or an Active Loop set
    /// to the state it has (called; upstream writes nothing).
    Unchanged { cue: String },
}

/// What upstream's call did, as the writer's session saw it.
#[derive(Debug, Clone)]
struct Done {
    /// The cue: an add's new one, a match's entry, the one edited.
    cue: String,
    /// Whether upstream's call was made: not for a match and a pad move to
    /// the cue's own pad. A failure after a call says the library may have
    /// changed; one with no call, that it has not.
    called: bool,
    /// Upstream's count of the rows it wrote (an add: 1), 0 when not
    /// called.
    rows: usize,
    /// The update number upstream gave the rows; `None` for an add (it
    /// gives none) and when not called.
    usn: Option<i64>,
}

/// What the writer's session read around upstream's call.
#[derive(Debug, Clone)]
struct Written {
    track: String,
    title: String,
    plan: Plan,
    done: Done,
    /// The track's `djmdCue` rows, every column as stored, before and after
    /// the call.
    rows_before: BTreeMap<i64, TypedRow>,
    rows_after: BTreeMap<i64, TypedRow>,
    /// The track's live cues before, as the reads give them, each with its
    /// row's `ID` as stored.
    cues_before: Vec<(String, CueInfo)>,
    /// The track's `UUID` as stored: an add's `ContentUUID`.
    track_uuid: Option<String>,
    /// The update counter before the call, and the update number upstream's
    /// next write takes.
    counter: Option<i64>,
    next_usn: Option<i64>,
    /// The other tracks' cue rows, before the call.
    other_cues: OtherCues,
    /// A mark of every table the call is not expected to change
    /// (`TABLES_WRITTEN`), before the call.
    others: BTreeMap<String, TableMark>,
}

/// Opens upstream's writer on the copy, automatic backups off (step 4).
fn open_writer(master_db: &Path, passphrase: Option<&String>) -> Result<Writer, Stop> {
    let passphrase = match passphrase {
        Some(p) => p.clone(),
        None => guard("deriving the passphrase", || {
            rbl_db::key::derive_password(rbl_db::key::REKORDBOX_DP)
        })
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db("deriving the library passphrase", &e, false))?,
    };
    let folder = folder_of(master_db);
    let location = rbl_db::LibraryLocation {
        master_db: master_db.to_path_buf(),
        // Upstream's location needs one; a cue edit never writes it.
        share_root: folder.join("share"),
        passphrase,
        // A copy the caller owns: refused above when it is the installed one.
        is_real_install: false,
    };
    // Never made: automatic backups are off before the first write (the
    // copy is the backup).
    let backups = folder.join("rbx-sdk-backups-off");
    let mut writer = guard("opening the library copy for writing", || {
        Writer::open(location, backups)
    })
    .map_err(|e| fail_library(&e, false))?
    .map_err(|e| fail_db("opening the library copy for writing", &e, false))?;
    writer.disable_automatic_backups();
    Ok(writer)
}

/// Step 5's check, in the writer's session: the cue check's answer as a
/// plan, the track whose cues change, or its refusal.
fn plan(lib: &rbl_db::Library, change: &CueChange) -> Result<(String, Plan), Stop> {
    let check = guard("checking the cue change", || cues::check(lib, change))
        .and_then(|checked| checked)
        .map_err(|e| fail_library(&e, false))?;
    Ok(match check {
        CueCheck::WouldRefuse { reason, message } => return Err(refuse(reason, message)),
        CueCheck::WouldWrite {
            track,
            shifted,
            active_loop_cleared,
            written_again,
            ..
        } => (
            track,
            Plan::Write {
                shifted,
                active_loop_cleared,
                written_again,
            },
        ),
        CueCheck::Unchanged { track, cue, .. } => (track, Plan::Unchanged { cue }),
        CueCheck::Matches { cue } => {
            let (CueChange::Add { track, .. } | CueChange::AddLoop { track, .. }) = change else {
                return Err(fail(
                    ErrorKind::Internal,
                    format!("the cue check matched a MEMORY entry for {change:?}, not an add"),
                    false,
                ));
            };
            (track.clone(), Plan::Matched { cue })
        }
    })
}

/// Whether the track's cue rows and the update counter read, in the
/// writer's session, as they did before the call: what makes an upstream
/// refusal one that wrote nothing.
fn nothing_written(
    lib: &rbl_db::Library,
    track: &str,
    rows_before: &BTreeMap<i64, TypedRow>,
    counter: Option<i64>,
) -> bool {
    matches!(read::cue_rows(lib, track), Ok(rows) if rows == *rows_before)
        && matches!(read::update_counter(lib), Ok(now) if now == counter)
}

/// What step 6 read of the track in the writer's session, which step 7
/// compares with after a failure.
#[derive(Debug, Clone, Copy)]
struct Before<'a> {
    track: &'a str,
    /// The track's `djmdCue` rows, every column as stored, by `rowid`.
    rows: &'a BTreeMap<i64, TypedRow>,
    /// The update counter.
    counter: Option<i64>,
    /// The update number upstream's next write takes (its `next_usn`).
    next_usn: Option<i64>,
}

/// Step 7: upstream's call for the change. Gives the cue, upstream's count
/// of the rows it wrote and the update number it gave them. Its refusals
/// the SDK tells apart ([`upstream_refusal`]) are `refused` when the same
/// session reads that nothing was written; any other error is `failed`,
/// with `library_changed: true`.
fn call(writer: &mut Writer, change: &CueChange, before: Before<'_>) -> Result<Done, Stop> {
    let Before {
        track,
        rows: rows_before,
        counter,
        ..
    } = before;
    let changed = |c: rbl_db::write::Changed, cue: &str| Done {
        cue: cue.to_string(),
        called: true,
        rows: c.rows,
        usn: Some(c.usn),
    };
    let (what, result) = match change {
        CueChange::Add {
            track,
            pad,
            position_ms,
            ..
        } => {
            let Some(kind) = kind_of(*pad) else {
                return Err(fail(
                    ErrorKind::Internal,
                    format!("{pad:?} has no Kind, past the checks"),
                    false,
                ));
            };
            let what = "adding the cue";
            let result = guard(what, || writer.add_cue(track, kind, *position_ms)).map(|r| {
                r.map(|cue| Done {
                    cue,
                    called: true,
                    rows: 1,
                    usn: None,
                })
            });
            (what, result)
        }
        CueChange::Pad { cue, pad } => {
            let Some(kind) = kind_of(CuePad::Hot(*pad)) else {
                return Err(fail(
                    ErrorKind::Internal,
                    format!("{pad:?} has no Kind, past the checks"),
                    false,
                ));
            };
            let what = "moving the hot cue to another pad";
            let result =
                guard(what, || writer.move_hot_cue(cue, kind)).map(|r| r.map(|c| changed(c, cue)));
            (what, result)
        }
        CueChange::Color { cue, color } => {
            let what = "setting the cue's colour";
            let result = guard(what, || writer.set_cue_colour(cue, *color))
                .map(|r| r.map(|c| changed(c, cue)));
            (what, result)
        }
        CueChange::Comment { cue, comment } => {
            let what = "setting the cue's comment";
            let result = guard(what, || writer.set_cue_comment(cue, comment))
                .map(|r| r.map(|c| changed(c, cue)));
            (what, result)
        }
        CueChange::ActiveLoop { cue, on } => {
            let what = "setting the Active Loop";
            let result = guard(what, || writer.set_active_loop(cue, *on))
                .map(|r| r.map(|c| changed(c, cue)));
            (what, result)
        }
        CueChange::Delete { cue } => {
            let what = "deleting the cue";
            let result = guard(what, || writer.delete_cue(cue)).map(|r| r.map(|c| changed(c, cue)));
            (what, result)
        }
        CueChange::AddLoop { .. } => return add_loop(writer, change, before),
    };
    match result.map_err(|e| fail_library(&e, true))? {
        Ok(done) => Ok(done),
        Err(rbl_db::DbError::WriteRefused(message)) => match upstream_refusal(change, &message) {
            Some(reason) if nothing_written(writer.library(), track, rows_before, counter) => {
                Err(refuse(reason, message))
            }
            Some(_) => Err(broken(format!(
                "{what}: upstream refused: {message}; the track's cue rows or the update counter \
                 no longer read as they did before the call"
            ))),
            None => Err(broken(format!("{what}: upstream refused: {message}"))),
        },
        Err(e) => Err(fail_db(what, &e, true)),
    }
}

/// Step 7 for a loop add: upstream's `add_beat_loop` (`write.rs:3351`), two
/// transactions, the loop's start (`add_cue`'s row, committed), then its
/// end (`OutMsec`, `BeatLoopSize`, a second update number). When the call
/// fails, or panics, the same session looks at what it left
/// ([`loop_failed`]).
fn add_loop(writer: &mut Writer, change: &CueChange, before: Before<'_>) -> Result<Done, Stop> {
    let track = before.track;
    let CueChange::AddLoop {
        pad,
        in_ms,
        out_ms,
        beats,
        ..
    } = change
    else {
        return Err(fail(
            ErrorKind::Internal,
            format!("{change:?} is not a loop add"),
            false,
        ));
    };
    let Some(kind) = kind_of(*pad) else {
        return Err(fail(
            ErrorKind::Internal,
            format!("{pad:?} has no Kind, past the checks"),
            false,
        ));
    };
    let what = "adding the loop";
    let beat_loop = beats.map(|b| (b.numerator, b.denominator));
    let failure = match guard(what, || {
        writer.add_beat_loop(track, kind, *in_ms, *out_ms, beat_loop)
    }) {
        Ok(Ok(cue)) => {
            return Ok(Done {
                cue,
                called: true,
                rows: 1,
                usn: None,
            })
        }
        Ok(Err(e)) => Ok(e),
        Err(panicked) => Err(panicked),
    };
    Err(loop_failed(
        writer.library(),
        change,
        &failure,
        what,
        before,
    ))
}

/// Whether `row`, new since step 6, is the loop's start as upstream's first
/// transaction writes it (`add_cue`, `write.rs:3212`) and its second has not
/// touched it: the track's, the `Kind` and start asked, no end and no beat
/// length, live, one stamp for `created_at` and `updated_at`, and the update
/// number step 6 foresaw, which the update counter (`counter_now`, read
/// again) holds. A row another program wrote meanwhile (with the write
/// checks overridden) has its own update number, so it is not taken for
/// the loop's start.
fn is_loop_start(
    row: &TypedRow,
    change: &CueChange,
    before: Before<'_>,
    counter_now: Option<i64>,
) -> bool {
    let CueChange::AddLoop { pad, in_ms, .. } = change else {
        return false;
    };
    let (Some(kind), Some(usn)) = (kind_of(*pad), before.next_usn) else {
        return false;
    };
    let stamp = value(row, "created_at");
    value(row, "ID").is_some_and(|id| id.starts_with("text:"))
        && value(row, "ContentID") == Some(text(before.track).as_str())
        && value(row, "Kind") == Some(integer(i64::from(kind)).as_str())
        && value(row, "InMsec") == Some(integer(i64::from(*in_ms)).as_str())
        && value(row, "OutMsec").is_none()
        && value(row, "BeatLoopSize").is_none()
        && value(row, "rb_local_deleted") == Some("integer:0")
        && stamp.is_some_and(|s| s.starts_with("text:"))
        && value(row, "updated_at") == stamp
        && value(row, "rb_local_usn") == Some(integer(usn).as_str())
        && counter_now == Some(usn)
}

/// What a loop add that failed (upstream's error, or a panic in its call)
/// left, read in the same session: the track's cue rows again, compared
/// with step 6's (every row, deleted ones too), and the update counter. A
/// new row is named as the loop's start (`partial_cue`) only when it has
/// the shape of the row upstream's first transaction writes and its second
/// did not finish ([`is_loop_start`]), the counter at its update number;
/// any other new row (another program's, with the write checks overridden)
/// is listed in the message as not known to be the loop's start, never
/// named. Upstream's own refusals come before its first transaction:
/// `refused` only when the track's rows and the update counter read as
/// they were ([`nothing_written`]).
fn loop_failed(
    lib: &rbl_db::Library,
    change: &CueChange,
    failure: &Result<rbl_db::DbError, LibraryError>,
    what: &str,
    before: Before<'_>,
) -> Stop {
    let Before {
        track,
        rows: rows_before,
        counter,
        ..
    } = before;
    if let Ok(rbl_db::DbError::WriteRefused(message)) = failure {
        if let Some(reason) = upstream_refusal(change, message) {
            if nothing_written(lib, track, rows_before, counter) {
                return refuse(reason, message.clone());
            }
        }
    }
    let base = match failure {
        Ok(rbl_db::DbError::WriteRefused(message)) => {
            format!("{what}: upstream refused: {message}")
        }
        Ok(e) => format!("{what}: {e}"),
        Err(panicked) => panicked.info().message,
    };
    let place = match change {
        CueChange::AddLoop {
            pad: CuePad::Hot(letter),
            ..
        } => format!("on pad {}", letter.to_ascii_uppercase()),
        _ => "in the MEMORY list".to_string(),
    };
    let now = read::cue_rows(lib, track);
    let counter_now = read::update_counter(lib).ok().flatten();
    let (message, partial_cue) = match &now {
        Err(read) => (
            format!(
                "{base}; whether the copy holds the loop's start is not known (reading track \
                 {track}'s cue rows: {read})"
            ),
            None,
        ),
        Ok(rows) => {
            let (starts, others): (Vec<&TypedRow>, Vec<&TypedRow>) = rows
                .iter()
                .filter(|(rowid, _)| !rows_before.contains_key(*rowid))
                .map(|(_, row)| row)
                .partition(|row| is_loop_start(row, change, before, counter_now));
            let unknown = (!others.is_empty()).then(|| {
                format!(
                    "{} new cue row{} of track {track} ({}) not known to be the loop's start",
                    others.len(),
                    if others.len() == 1 { "" } else { "s" },
                    others
                        .iter()
                        .map(|row| id_of(row))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            });
            let start = match starts.as_slice() {
                [row] => value(row, "ID")
                    .and_then(|v| v.strip_prefix("text:"))
                    .map(ToString::to_string),
                _ => None,
            };
            match (start, unknown) {
                (Some(cue), unknown) => (
                    format!(
                        "{base}; the loop's start was written as cue {cue} {place}, with no end: \
                         the add is partial{}",
                        unknown.map_or_else(String::new, |u| format!("; the copy also holds {u}"))
                    ),
                    Some(cue),
                ),
                (None, Some(unknown)) => (format!("{base}; the copy holds {unknown}"), None),
                (None, None) if starts.is_empty() => (
                    format!("{base}; the copy holds no new cue of track {track}"),
                    None,
                ),
                (None, None) => (
                    format!(
                        "{base}; the copy holds {} new cue rows of track {track} shaped as the \
                         loop's start, not one: none is named",
                        starts.len()
                    ),
                    None,
                ),
            }
        }
    };
    let kind = match failure {
        Ok(e) => db_error_kind(e),
        Err(_) => ErrorKind::Internal,
    };
    Stop::Failed {
        error: ErrorInfo { kind, message },
        library_changed: true,
        partial_cue,
    }
}

/// Steps 4 to 8: everything that writes, and what the writer's session
/// reads around it. The arguments passed step 3.
fn write(
    master_db: &Path,
    change: &CueChange,
    passphrase: Option<&String>,
) -> Result<Written, Stop> {
    // Step 4.
    let mut writer = open_writer(master_db, passphrase)?;

    // Step 5: what must exist, and upstream's app's rules, on the session's
    // own connection.
    let (track, plan) = plan(writer.library(), change)?;
    let what = "reading the track";
    let title = guard(what, || writer.library().track_details(&track))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?
        .ok_or_else(|| {
            fail(
                ErrorKind::Internal,
                format!("the track {track} has no details"),
                false,
            )
        })?
        .title;

    // Step 6.
    let lib = writer.library();
    let rows_before = read::cue_rows(lib, &track).map_err(|e| fail_library(&e, false))?;
    let cues_before = cues::decoded_rows(lib, &track).map_err(|e| fail_library(&e, false))?;
    let track_uuid = read::content_row(lib, &track)
        .map_err(|e| fail_library(&e, false))?
        .remove("UUID")
        .flatten();
    let counter = read::update_counter(lib).map_err(|e| fail_library(&e, false))?;
    // The cue check refused a write upstream could not number; a call
    // that writes nothing needs none.
    let next_usn = read::next_update_number(lib)
        .map_err(|e| fail_library(&e, false))?
        .ok();
    let other_cues = read::other_cues(lib, &track).map_err(|e| fail_library(&e, false))?;
    let others = read::table_marks(lib, TABLES_WRITTEN).map_err(|e| fail_library(&e, false))?;

    // Step 7. A match and a pad move to the cue's own pad are not called;
    // from a call on the library may have changed.
    let done = match (&plan, change) {
        (Plan::Matched { cue }, _) | (Plan::Unchanged { cue }, CueChange::Pad { .. }) => Done {
            cue: cue.clone(),
            called: false,
            rows: 0,
            usn: None,
        },
        _ => call(
            &mut writer,
            change,
            Before {
                track: &track,
                rows: &rows_before,
                counter,
                next_usn,
            },
        )?,
    };

    // Step 8.
    let rows_after =
        read::cue_rows(writer.library(), &track).map_err(|e| fail_library(&e, done.called))?;

    // Step 9 (its check is the read-back's first).
    drop(writer);
    Ok(Written {
        track,
        title,
        plan,
        done,
        rows_before,
        rows_after,
        cues_before,
        track_uuid,
        counter,
        next_usn,
        other_cues,
        others,
    })
}

/// A value as [`read::cue_rows`] gives it.
fn integer(value: i64) -> String {
    format!("integer:{value}")
}

fn text(value: &str) -> String {
    format!("text:{value}")
}

/// The columns upstream's call sets on one row, with their values.
type Sets = Vec<(&'static str, String)>;

/// The value of `column` in `row`, as stored.
fn value<'r>(row: &'r TypedRow, column: &str) -> Option<&'r str> {
    row.get(column).and_then(Option::as_deref)
}

/// A row's `ID` for a message: its text, or what it is stored as.
fn id_of(row: &TypedRow) -> String {
    match value(row, "ID") {
        Some(id) => id.strip_prefix("text:").unwrap_or(id).to_string(),
        None => "with no id".to_string(),
    }
}

/// The track's live row with `ID` `id`, before the call: its `rowid`.
fn live_row(rows: &BTreeMap<i64, TypedRow>, id: &str) -> Result<i64, Stop> {
    let want = Some(text(id));
    let found: Vec<i64> = rows
        .iter()
        .filter(|(_, row)| {
            row.get("ID") == Some(&want) && value(row, "rb_local_deleted") == Some("integer:0")
        })
        .map(|(rowid, _)| *rowid)
        .collect();
    match found.as_slice() {
        [rowid] => Ok(*rowid),
        _ => Err(broken(format!(
            "the track's cue rows before the call hold {} live rows with the id {id}, not one",
            found.len()
        ))),
    }
}

/// Each row upstream's call writes, by `rowid`, with the columns it sets
/// (beside `rb_local_usn` and `updated_at`), read from the rows before the
/// call as upstream's statements select them. An add's new row is checked
/// on its own ([`check_added`]).
fn updates(written: &Written, change: &CueChange) -> Result<BTreeMap<i64, Sets>, Stop> {
    let rows = &written.rows_before;
    let mut out: BTreeMap<i64, Sets> = BTreeMap::new();
    let kind_number = |letter: char| -> Result<i64, Stop> {
        rbl_index::Cue::kind_of_letter(letter)
            .map(i64::from)
            .ok_or_else(|| broken(format!("{letter:?} names no pad")))
    };
    match (&written.plan, change) {
        (Plan::Matched { .. } | Plan::Unchanged { .. }, _)
        | (_, CueChange::Add { .. } | CueChange::AddLoop { .. }) => {}
        (Plan::Write { shifted, .. }, CueChange::Pad { cue, pad }) => {
            out.insert(
                live_row(rows, cue)?,
                vec![("Kind", integer(kind_number(*pad)?))],
            );
            for shift in shifted {
                out.insert(
                    live_row(rows, &shift.cue)?,
                    vec![("Kind", integer(kind_number(shift.to)?))],
                );
            }
        }
        (Plan::Write { .. }, CueChange::Color { cue, color }) => {
            let at = live_row(rows, cue)?;
            // Upstream's `set_cue_colour`: Kind 0 and 4 are memory cues
            // (`Color`, none 255), any other a hot cue (`ColorTableIndex`,
            // none 0).
            let memory = matches!(value(&rows[&at], "Kind"), Some("integer:0" | "integer:4"));
            let set = if memory {
                ("Color", integer(color.map_or(255, i64::from)))
            } else {
                ("ColorTableIndex", integer(color.map_or(0, i64::from)))
            };
            out.insert(at, vec![set]);
        }
        (Plan::Write { .. }, CueChange::Comment { cue, comment }) => {
            out.insert(live_row(rows, cue)?, vec![("Comment", text(comment))]);
        }
        (Plan::Write { .. }, CueChange::Delete { cue }) => {
            out.insert(live_row(rows, cue)?, vec![("rb_local_deleted", integer(1))]);
        }
        (Plan::Write { .. }, CueChange::ActiveLoop { cue, on }) => {
            let at = live_row(rows, cue)?;
            if *on {
                // Upstream's `Kind = 4 AND ID <> ? AND rb_local_deleted = 0`
                // on the track's rows: every other Active Loop goes back to 0.
                for (rowid, row) in rows {
                    if *rowid != at
                        && value(row, "Kind") == Some("integer:4")
                        && value(row, "rb_local_deleted") == Some("integer:0")
                        && row.get("ID") != Some(&Some(text(cue)))
                    {
                        out.insert(*rowid, vec![("Kind", integer(0))]);
                    }
                }
            }
            out.insert(at, vec![("Kind", integer(if *on { 4 } else { 0 }))]);
        }
    }
    Ok(out)
}

/// A version 4 UUID as upstream's `Rng::uuid4` writes it: lowercase hex,
/// hyphenated 8-4-4-4-12, version 4, variant 10.
fn uuid4(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(at, b)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                *b == b'-'
            } else {
                b.is_ascii_digit() || (b'a'..=b'f').contains(b)
            }
        })
        && bytes[14] == b'4'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
}

/// The new row of an add, as upstream's `add_cue` writes it
/// (`write.rs:3212`): the id it returned (a decimal from 1 below 2^32), a
/// new UUID, the track by id and by its `UUID`, the start asked, the
/// frames 0, no end, the kind asked, `Color` 255 (memory) or -1 (hot),
/// `ColorTableIndex` 0, `ActiveLoop` 0, no comment, no beats, the
/// bookkeeping of a new live row with upstream's update number, and every
/// column it does not name NULL. A loop's row, as `add_beat_loop`'s second
/// transaction leaves it (`write.rs:3351`): `OutMsec` the end asked,
/// `BeatLoopSize` `(numerator << 16) | denominator` (0 for none), its
/// update number the second (`usn`) and its `updated_at` that
/// transaction's stamp. Gives its `updated_at`.
fn check_added(
    written: &Written,
    change: &CueChange,
    row: &TypedRow,
    usn: i64,
) -> Result<Option<String>, Stop> {
    let (track, pad, position_ms, end) = match change {
        CueChange::Add {
            track,
            pad,
            position_ms,
        } => (track, pad, position_ms, None),
        CueChange::AddLoop {
            track,
            pad,
            in_ms,
            out_ms,
            beats,
        } => (track, pad, in_ms, Some((out_ms, beats))),
        _ => return Err(broken(format!("a new cue row after {change:?}"))),
    };
    let cue = &written.done.cue;
    if !cue
        .parse::<u32>()
        .is_ok_and(|n| n != 0 && n.to_string() == *cue)
    {
        return Err(broken(format!(
            "upstream's add gave the cue id `{cue}`, not a decimal from 1 below 2^32 the reads \
             address"
        )));
    }
    let kind = kind_of(*pad).map(i64::from);
    let memory = *pad == CuePad::Memory;
    let stamp = value(row, "created_at").map(ToString::to_string);
    // A loop's end is written by the second transaction, with its own
    // stamp: the one there, as long as it is text.
    let updated = if end.is_some() {
        value(row, "updated_at").map(ToString::to_string)
    } else {
        stamp.clone()
    };
    let mut want: BTreeMap<&str, Option<String>> = BTreeMap::from([
        ("ID", Some(text(cue))),
        ("ContentID", Some(text(track))),
        ("InMsec", Some(integer(i64::from(*position_ms)))),
        ("InFrame", Some(integer(0))),
        ("InMpegFrame", Some(integer(0))),
        ("InMpegAbs", Some(integer(0))),
        ("Kind", kind.map(integer)),
        ("Color", Some(integer(if memory { 255 } else { -1 }))),
        ("ColorTableIndex", Some(integer(0))),
        ("ActiveLoop", Some(integer(0))),
        ("Comment", Some(text(""))),
        ("ContentUUID", written.track_uuid.clone()),
        ("rb_data_status", Some(integer(0))),
        ("rb_local_data_status", Some(integer(0))),
        ("rb_local_deleted", Some(integer(0))),
        ("rb_local_synced", Some(integer(0))),
        ("rb_local_usn", Some(integer(usn))),
        ("created_at", stamp.clone()),
        ("updated_at", updated.clone()),
    ]);
    if let Some((out_ms, beats)) = end {
        let size = beats.map_or(0, |b| {
            (i64::from(b.numerator) << 16) | i64::from(b.denominator)
        });
        want.insert("OutMsec", Some(integer(i64::from(*out_ms))));
        want.insert("BeatLoopSize", Some(integer(size)));
    }
    let uuid = value(row, "UUID").and_then(|v| v.strip_prefix("text:"));
    let taken: BTreeSet<&str> = written
        .rows_before
        .values()
        .filter_map(|r| value(r, "UUID"))
        .collect();
    match uuid {
        Some(uuid) if uuid4(uuid) && !taken.contains(format!("text:{uuid}").as_str()) => {
            want.insert("UUID", Some(text(uuid)));
        }
        _ => {
            return Err(broken(format!(
                "the new cue {cue} has the UUID {:?}, not a new version 4 UUID as upstream's add \
                 writes",
                value(row, "UUID")
            )))
        }
    }
    // A loop's second stamp is not before its first.
    let stamped = [&stamp, &updated]
        .iter()
        .all(|s| s.as_deref().is_some_and(|s| s.starts_with("text:")))
        && updated >= stamp;
    let (named, differ) = differences(row, &want);
    if !stamped || !named || !differ.is_empty() {
        return Err(broken(format!(
            "the new cue {cue} is not the row upstream's add writes: {}",
            if differ.is_empty() {
                "a column it names is missing, or a stamp is not text (or a loop's second is \
                 before its first)"
                    .to_string()
            } else {
                differ.join(", ")
            }
        )));
    }
    Ok(updated)
}

/// How a new row differs from the row `want` names (every column it does
/// not name NULL): each column that differs, in words, and whether every
/// column `want` names is in the row.
fn differences(row: &TypedRow, want: &BTreeMap<&str, Option<String>>) -> (bool, Vec<String>) {
    let wanted = |column: &str| want.get(column).cloned().flatten();
    let differ = row
        .iter()
        .filter(|(column, v)| wanted(column) != **v)
        .map(|(column, v)| {
            format!(
                "{column} {} (not {})",
                v.as_deref().unwrap_or("NULL"),
                wanted(column).as_deref().unwrap_or("NULL")
            )
        })
        .collect();
    let named = want.keys().all(|column| row.contains_key(*column));
    (named, differ)
}

/// The update number upstream's call gave the rows it wrote: the one
/// foreseen before the call, and the one its answer gives (an add's gives
/// none). `None` when it wrote none.
fn update_number(written: &Written, rows_written: usize) -> Result<Option<i64>, Stop> {
    if rows_written == 0 {
        return Ok(None);
    }
    let Some(usn) = written.next_usn else {
        return Err(broken(
            "upstream's call wrote, though the update number it gives could not be read before it",
        ));
    };
    if written.done.usn.is_some_and(|given| given != usn) {
        return Err(broken(format!(
            "upstream's call gave its rows the update number {:?}, not {usn}",
            written.done.usn
        )));
    }
    Ok(Some(usn))
}

/// One row of the track before and after the call: as upstream's call
/// leaves a row it writes (`sets`, then `rb_local_usn` its update number
/// and a new `updated_at`), or as it was. Gives a written row's stamp
/// (`None` for a row not written).
fn check_row(
    track: &str,
    was: &TypedRow,
    now: &TypedRow,
    sets: Option<&Sets>,
    usn: Option<i64>,
) -> Result<Option<String>, Stop> {
    let (Some(sets), Some(usn)) = (sets, usn) else {
        if now != was {
            return Err(broken(format!(
                "track {track}'s cue {} changed, though the edit does not write it",
                id_of(was)
            )));
        }
        return Ok(None);
    };
    let mut want = was.clone();
    for (column, v) in sets {
        want.insert((*column).to_string(), Some(v.clone()));
    }
    want.insert("rb_local_usn".into(), Some(integer(usn)));
    let stamp = now.get("updated_at").cloned().flatten();
    want.insert("updated_at".into(), stamp.clone());
    let stamped = stamp.as_deref().is_some_and(|s| s.starts_with("text:"))
        && stamp != was.get("updated_at").cloned().flatten();
    if now != &want || !stamped {
        return Err(broken(format!(
            "track {track}'s cue {} is not as upstream's call leaves it: only {} with the update \
             number {usn} and a new updated_at",
            id_of(was),
            sets.iter()
                .map(|(column, v)| format!("{column} {v}"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    Ok(stamp)
}

/// The track's rows after the call against its rows before, as upstream's
/// call changes them: each row it writes ([`updates`]) with only the
/// columns it sets changed, its `rb_local_usn` upstream's update number,
/// its `updated_at` the call's one stamp and not the one before; an add's
/// one new row ([`check_added`]); every other row, deleted ones included,
/// as it was; and upstream's count of the rows it wrote. Gives the rows
/// written.
fn check_rows(written: &Written, change: &CueChange) -> Result<usize, Stop> {
    let track = &written.track;
    let updates = updates(written, change)?;
    let adds = matches!(
        (&written.plan, change),
        (
            Plan::Write { .. },
            CueChange::Add { .. } | CueChange::AddLoop { .. }
        )
    );
    let rows_written = updates.len() + usize::from(adds);
    if written.done.rows != rows_written {
        return Err(broken(format!(
            "upstream's call wrote {} of track {track}'s cue rows, not the {rows_written} it \
             changes",
            written.done.rows
        )));
    }
    let usn = update_number(written, rows_written)?;
    let before = &written.rows_before;
    let after = &written.rows_after;
    let mut stamps: BTreeSet<Option<String>> = BTreeSet::new();
    for (rowid, was) in before {
        let Some(now) = after.get(rowid) else {
            return Err(broken(format!(
                "track {track} lost a cue row (rowid {rowid}, cue {})",
                id_of(was)
            )));
        };
        if let Some(stamp) = check_row(track, was, now, updates.get(rowid), usn)? {
            stamps.insert(Some(stamp));
        }
    }
    let new: Vec<(&i64, &TypedRow)> = after
        .iter()
        .filter(|(rowid, _)| !before.contains_key(*rowid))
        .collect();
    match (adds, new.as_slice(), usn) {
        (false, [], _) => {}
        (true, [(_, row)], Some(usn)) => {
            // A loop's row carries the update number of its second
            // transaction (`loop_numbers`).
            let usn = if matches!(change, CueChange::AddLoop { .. }) {
                loop_numbers(usn)?
            } else {
                usn
            };
            if value(row, "ID") != Some(format!("text:{}", written.done.cue).as_str()) {
                return Err(broken(format!(
                    "track {track}'s new cue row has the id {}, not the {} upstream's add gave",
                    id_of(row),
                    written.done.cue
                )));
            }
            stamps.insert(check_added(written, change, row, usn)?);
        }
        _ => {
            return Err(broken(format!(
                "track {track} has {} new cue rows, not the {} the edit adds",
                new.len(),
                usize::from(adds)
            )));
        }
    }
    if stamps.len() > 1 {
        return Err(broken(format!(
            "track {track}'s cue rows written carry {} updated_at stamps, not upstream's one",
            stamps.len()
        )));
    }
    Ok(rows_written)
}

/// The update number a loop add's second transaction takes, from its
/// first's (`first`): upstream's `next_usn` again, after the first set the
/// counter to its number, above every table it counts, so one more
/// (`write.rs:3351`, `:7027`). The cue check refused a loop whose first is
/// the highest there is.
fn loop_numbers(first: i64) -> Result<i64, Stop> {
    first.checked_add(1).ok_or_else(|| {
        broken(format!(
            "the loop add's first update number {first} has none above it, past the checks"
        ))
    })
}

/// The update counter after the call: upstream's update number when it
/// wrote rows (above the counter before), as it was when it wrote none. A
/// loop add's: its second transaction's number, one above its first's.
fn check_counter(
    written: &Written,
    change: &CueChange,
    rows: usize,
    now: Option<i64>,
) -> Result<(), Stop> {
    let show = |n: Option<i64>| n.map_or_else(|| "none".to_string(), |n| n.to_string());
    if rows > 0 {
        let usn = match (written.next_usn, change) {
            (Some(first), CueChange::AddLoop { .. }) => Some(loop_numbers(first)?),
            (usn, _) => usn,
        };
        if now != usn || usn.is_none() || written.counter.is_some_and(|c| Some(c) >= usn) {
            return Err(broken(format!(
                "after the edit the update counter is {}, not upstream's update number {} above \
                 the {} before",
                show(now),
                show(usn),
                show(written.counter)
            )));
        }
    } else if now != written.counter {
        return Err(broken(format!(
            "after the edit the update counter is {}, not the {} before, though the edit wrote \
             nothing",
            show(now),
            show(written.counter)
        )));
    }
    Ok(())
}

/// A list of cues in an order of its own, so two reads compare as sets.
fn sorted(mut cues: Vec<CueInfo>) -> Vec<CueInfo> {
    cues.sort_by_cached_key(|cue| format!("{cue:?}"));
    cues
}

/// Step 10: no sidecar file of the database remains (with the override,
/// those left are recorded instead), and the library still opens: a fresh
/// private copy, `quick_check`, then the read-back, each read with its
/// errors surfaced: the track's cue rows as the session left them and as
/// upstream's call writes them; the update counter; the other tracks' cue
/// rows as they were; no table but the ones the call writes moved; and the
/// track's cues as the reads give them (`LibraryCopy::cues`), the same as
/// its rows read. Gives the outcome and the sidecar files left.
fn read_back(
    master_db: &Path,
    change: &CueChange,
    options: &EditCueOptions,
    written: &Written,
) -> Result<(CueEdited, Vec<String>), Stop> {
    let left = sidecar_names(master_db).map_err(|e| {
        fail(
            ErrorKind::Unreadable,
            format!("listing the library's folder: {e}"),
            true,
        )
    })?;
    if !left.is_empty() && !options.override_write_checks {
        return Err(broken(format!(
            "after the edit the library's folder holds {}",
            left.join(", ")
        )));
    }
    let library_options = LibraryOptions {
        passphrase: options.passphrase.clone(),
        ..LibraryOptions::default()
    };
    let copy =
        LibraryCopy::open(master_db, &library_options).map_err(|e| fail_library(&e, true))?;
    let check = copy.quick_check().map_err(|e| fail_library(&e, true))?;
    if check != ["ok"] {
        return Err(broken(format!(
            "the library fails quick_check: {}",
            check.join("; ")
        )));
    }
    let track = &written.track;

    let rows = read::cue_rows(&copy.db, track).map_err(|e| fail_library(&e, true))?;
    if rows != written.rows_after {
        return Err(broken(format!(
            "the read-back of track {track} has other cue rows than the edit left"
        )));
    }
    let rows_written = check_rows(written, change)?;
    let counter = read::update_counter(&copy.db).map_err(|e| fail_library(&e, true))?;
    check_counter(written, change, rows_written, counter)?;
    let other_cues = read::other_cues(&copy.db, track).map_err(|e| fail_library(&e, true))?;
    if other_cues != written.other_cues {
        return Err(broken(format!(
            "after the edit of track {track}'s cues the other tracks' cue rows are not as they \
             were (their count, their live count, their highest rb_local_usn or a column): a cue \
             edit writes its own track's rows only"
        )));
    }
    let others = read::table_marks(&copy.db, TABLES_WRITTEN).map_err(|e| fail_library(&e, true))?;
    let moved = read::tables_moved(&written.others, &others);
    if !moved.is_empty() {
        return Err(broken(format!(
            "after the cue edit another table moved (its row count or its highest \
             rb_local_usn): {}",
            moved.join(", ")
        )));
    }

    // The reads: the track's cues as the index gives them are its rows,
    // read as the SDK reads them before the call.
    let listed = copy.cues(track).map_err(|e| fail_library(&e, true))?;
    let rows_read = cues::decoded_rows(&copy.db, track).map_err(|e| fail_library(&e, true))?;
    let infos: Vec<CueInfo> = rows_read.iter().map(|(_, info)| info.clone()).collect();
    if sorted(listed) != sorted(infos) {
        return Err(broken(format!(
            "the read-back of track {track} lists other cues than its rows hold"
        )));
    }
    let edited = edited(written, change, &rows_read, rows_written)?;
    Ok((edited, left))
}

/// The outcome, from what the session read and the reopened copy's cues
/// (`listed`, each with its row's `ID`, the same as `LibraryCopy::cues`
/// lists them): the cue before (as read before the call) and after, found
/// by its row's `ID` (a MEMORY entry a memory add matched may have one the
/// index reads as 0, listed with no id), and what the change did.
fn edited(
    written: &Written,
    change: &CueChange,
    listed: &[(String, CueInfo)],
    rows_written: usize,
) -> Result<CueEdited, Stop> {
    let track = &written.track;
    let cue = written.done.cue.clone();
    let find = |cues: &[(String, CueInfo)]| {
        cues.iter()
            .find(|(id, _)| *id == cue)
            .map(|(_, info)| info.clone())
    };
    let op = change.op();
    let (before, after) = match op {
        CueOp::Add | CueOp::AddLoop => (None, find(listed)),
        CueOp::Delete => (find(&written.cues_before), None),
        _ => (find(&written.cues_before), find(listed)),
    };
    let missing = match op {
        CueOp::Add | CueOp::AddLoop => after.is_none(),
        CueOp::Delete => before.is_none() || find(listed).is_some(),
        _ => before.is_none() || after.is_none(),
    };
    if missing {
        return Err(broken(format!(
            "the read-back of track {track} does not list cue {cue} as the edit leaves it"
        )));
    }
    let (changed, matched, shifted, cleared) = match &written.plan {
        Plan::Matched { .. } => (false, Some(true), None, None),
        Plan::Unchanged { .. } => (
            false,
            None,
            (op == CueOp::Pad).then(Vec::new),
            (op == CueOp::ActiveLoop).then_some(None),
        ),
        Plan::Write {
            shifted,
            active_loop_cleared,
            written_again,
            ..
        } => (
            !written_again,
            matches!(
                change,
                CueChange::Add {
                    pad: CuePad::Memory,
                    ..
                } | CueChange::AddLoop {
                    pad: CuePad::Memory,
                    ..
                }
            )
            .then_some(false),
            (op == CueOp::Pad).then(|| shifted.clone()),
            (op == CueOp::ActiveLoop).then(|| active_loop_cleared.clone()),
        ),
    };
    let edited = CueEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op,
        track: CueTrack {
            id: track.clone(),
            title: written.title.clone(),
        },
        cue,
        changed,
        matched,
        rows: rows_written,
        before,
        after,
        shifted,
        active_loop_cleared: cleared,
        overridden_checks: None,
    };
    Ok(edited)
}

/// The whole edit, steps 2 to 11.
fn run(
    master_db: &Path,
    change: &CueChange,
    options: &EditCueOptions,
    checks: &Checks<'_>,
) -> Result<CueEdited, Stop> {
    let mut found = check_target(master_db, checks)?;
    check_input(change)?;
    let written = write(master_db, change, options.passphrase.as_ref())?;
    // With no call made, nothing was written: a failure of the read-back
    // says so (`library_changed` is true once upstream's call has started).
    let (edited, left) =
        read_back(master_db, change, options, &written).map_err(|stop| match stop {
            Stop::Failed {
                error,
                library_changed,
                partial_cue,
            } => Stop::Failed {
                error,
                library_changed: library_changed && written.done.called,
                partial_cue,
            },
            refused @ Stop::Refused { .. } => refused,
        })?;
    found.merge(WriteChecks {
        sidecars: left,
        ..WriteChecks::default()
    });
    Ok(CueEdited {
        overridden_checks: target::overridden(found, checks.overriding),
        ..edited
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn comment(cue: &str) -> CueChange {
        CueChange::Comment {
            cue: cue.into(),
            comment: "x".into(),
        }
    }

    /// A panic that escapes a step is an outcome, never an unwind, and
    /// says the library may have changed.
    #[test]
    fn a_panic_is_a_failure_that_says_the_library_may_have_changed() {
        for change in [
            comment("9001"),
            CueChange::Add {
                track: "10000".into(),
                pad: CuePad::Memory,
                position_ms: 1,
            },
        ] {
            let result = caught(|| std::panic::panic_any("boom in upstream"));
            let CueOutcome::Failed(f) = outcome(&change, result) else {
                panic!("not a failure");
            };
            assert_eq!(f.error.kind, ErrorKind::Internal);
            assert!(f.error.message.contains("boom in upstream"));
            assert!(f.library_changed);
            assert_eq!(f.op, change.op());
            assert_eq!((f.track, f.cue), named(&change));
        }
    }

    /// Only upstream's pinned refusals, for exactly the track, cue or kind
    /// given, are told apart; each as the reason the SDK gives it.
    #[test]
    fn only_the_pinned_refusals_are_told_apart() {
        use CueRefusalReason::{InvalidValue, NotFound, WrongKind};
        let add = CueChange::Add {
            track: "10003".into(),
            pad: CuePad::Hot('D'),
            position_ms: 1,
        };
        let moved = CueChange::Pad {
            cue: "9001".into(),
            pad: 'b',
        };
        let active = CueChange::ActiveLoop {
            cue: "9005".into(),
            on: true,
        };
        let colour = CueChange::Color {
            cue: "9001".into(),
            color: Some(1),
        };
        let reason = |change: &CueChange, message: &str| upstream_refusal(change, message);
        assert_eq!(reason(&add, "no track 10003"), Some(NotFound));
        assert_eq!(
            reason(&add, "5 is not a cue kind rekordbox uses"),
            Some(InvalidValue)
        );
        assert_eq!(reason(&moved, "no cue 9001"), Some(NotFound));
        assert_eq!(
            reason(&moved, "a memory cue has no hot cue slot"),
            Some(WrongKind)
        );
        assert_eq!(
            reason(&moved, "cue 9001 is not in a hot cue slot"),
            Some(WrongKind)
        );
        assert_eq!(
            reason(&moved, "2 is not a hot cue slot rekordbox has"),
            Some(InvalidValue)
        );
        assert_eq!(reason(&active, "no cue 9005"), Some(NotFound));
        assert_eq!(
            reason(&active, "only a memory loop can be the Active Loop"),
            Some(WrongKind)
        );
        assert_eq!(
            reason(&colour, "cue colour is outside rekordbox's palette"),
            Some(InvalidValue)
        );
        for (change, message) in [
            (&add, "no track 100031"),
            (&add, "no track 10004"),
            (&add, "1 is not a cue kind rekordbox uses"),
            (&add, "local update counter overflow"),
            (&moved, "no cue 9002"),
            (&moved, "cue 9002 is not in a hot cue slot"),
            (&moved, "3 is not a hot cue slot rekordbox has"),
            (&active, "no cue 90055"),
            (&colour, "no cue 9001"),
            (&comment("9001"), "no cue 9001"),
            (&CueChange::Delete { cue: "9001".into() }, "no cue 9001"),
        ] {
            assert_eq!(reason(change, message), None, "{change:?} {message}");
        }
    }

    /// A loop add's refusals told apart: its track, its kind, its ends and
    /// its beat length, as upstream gives them; nothing else.
    #[test]
    fn a_loop_adds_refusals_are_told_apart() {
        use CueRefusalReason::{InvalidValue, NotFound};
        let add_loop = CueChange::AddLoop {
            track: "10003".into(),
            pad: CuePad::Hot('c'),
            in_ms: 1,
            out_ms: 2,
            beats: None,
        };
        let reason = |message: &str| upstream_refusal(&add_loop, message);
        assert_eq!(reason("no track 10003"), Some(NotFound));
        assert_eq!(
            reason("3 is not a cue kind rekordbox uses"),
            Some(InvalidValue)
        );
        assert_eq!(
            reason("a loop has to end after it starts"),
            Some(InvalidValue)
        );
        assert_eq!(reason("a beat loop needs a length"), Some(InvalidValue));
        for message in [
            "no track 10004",
            "2 is not a cue kind rekordbox uses",
            "local update counter overflow",
            "no cue 10003",
        ] {
            assert_eq!(reason(message), None, "{message}");
        }
        // Another change does not take a loop's refusals.
        let add = CueChange::Add {
            track: "10003".into(),
            pad: CuePad::Memory,
            position_ms: 1,
        };
        assert_eq!(
            upstream_refusal(&add, "a loop has to end after it starts"),
            None
        );
    }

    /// A failure's partial cue reaches the outcome; none is absent.
    #[test]
    fn a_partial_loop_is_named_in_the_outcome() {
        let change = CueChange::AddLoop {
            track: "10003".into(),
            pad: CuePad::Memory,
            in_ms: 1,
            out_ms: 2,
            beats: None,
        };
        let result = Err(Stop::Failed {
            error: ErrorInfo {
                kind: ErrorKind::Internal,
                message: "partial".into(),
            },
            library_changed: true,
            partial_cue: Some("4711".into()),
        });
        let CueOutcome::Failed(f) = outcome(&change, result) else {
            panic!("not a failure");
        };
        assert_eq!(f.partial_cue.as_deref(), Some("4711"));
        assert_eq!(
            (f.track.as_deref(), f.cue.as_deref()),
            (Some("10003"), None)
        );
        let value = serde_json::to_value(CueOutcome::Failed(f.clone())).unwrap();
        assert_eq!(value["partial_cue"], "4711");
        let none = CueOutcome::Failed(CueFailure {
            partial_cue: None,
            ..f
        });
        let value = serde_json::to_value(&none).unwrap();
        assert!(value.get("partial_cue").is_none(), "{value}");
    }

    /// A loop add that failed names a new row as its start only when the row
    /// has the shape upstream's first transaction writes, with the update
    /// number step 6 foresaw and the counter at it. Another program's row on
    /// the track (rekordbox's, say, with the write checks overridden, when
    /// the SDK's own first transaction failed on the lock) is listed, never
    /// named.
    #[test]
    fn a_failed_loop_names_only_its_own_start() {
        use crate::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};
        use std::fmt::Write as _;
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        let change = CueChange::AddLoop {
            track: "10003".into(),
            pad: CuePad::Hot('c'),
            in_ms: 30_000,
            out_ms: 31_875,
            beats: None,
        };
        let failure: Result<rbl_db::DbError, LibraryError> =
            Ok(rbl_db::DbError::Schema("database is locked".into()));
        let insert = |master: &Path, id: &str, usn: i64, counter: Option<i64>| {
            let stamp = "'2026-01-01 00:00:00.000 +00:00'";
            let mut sql = format!(
                "INSERT INTO djmdCue (ID, ContentID, InMsec, InFrame, InMpegFrame, InMpegAbs, \
                 Kind, Color, ColorTableIndex, ActiveLoop, Comment, ContentUUID, UUID, \
                 rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, \
                 rb_local_usn, created_at, updated_at) VALUES ('{id}', '10003', 30000, 0, 0, \
                 0, 3, -1, 0, 0, '', 'u', 'v', 0, 0, 0, 0, {usn}, {stamp}, {stamp});"
            );
            if let Some(counter) = counter {
                write!(
                    sql,
                    "UPDATE agentRegistry SET int_1 = {counter} \
                     WHERE registry_id = 'localUpdateCount';"
                )
                .unwrap();
            }
            fixture_sql(master, &sql).unwrap();
        };
        // (the row's update number from the one foreseen, the counter set to
        // it, whether it is named)
        for (offset, counter_set, named) in [
            (0, true, true),
            (0, false, false),
            (7, false, false),
            (7, true, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
            let copy = LibraryCopy::open(&master, &options).unwrap();
            let rows = read::cue_rows(&copy.db, "10003").unwrap();
            let counter = read::update_counter(&copy.db).unwrap();
            let next = read::next_update_number(&copy.db).unwrap().unwrap();
            drop(copy);
            let usn = next + offset;
            insert(&master, "4711", usn, counter_set.then_some(usn));
            let copy = LibraryCopy::open(&master, &options).unwrap();
            let before = Before {
                track: "10003",
                rows: &rows,
                counter,
                next_usn: Some(next),
            };
            let Stop::Failed {
                error,
                library_changed,
                partial_cue,
            } = loop_failed(&copy.db, &change, &failure, "adding the loop", before)
            else {
                panic!("not a failure");
            };
            assert!(library_changed);
            assert!(
                error.message.contains("database is locked"),
                "{}",
                error.message
            );
            if named {
                assert_eq!(partial_cue.as_deref(), Some("4711"));
                assert!(
                    error
                        .message
                        .contains("the loop's start was written as cue 4711 on pad C, with no end"),
                    "{}",
                    error.message
                );
            } else {
                assert_eq!(partial_cue, None, "{offset} {counter_set}");
                assert!(
                    error.message.contains(
                        "1 new cue row of track 10003 (4711) not known to be the loop's start"
                    ),
                    "{}",
                    error.message
                );
            }
        }
    }

    /// A loop's two update numbers: the second one above the first; none
    /// above the highest.
    #[test]
    fn a_loop_takes_two_update_numbers() {
        assert_eq!(loop_numbers(41).ok(), Some(42));
        assert!(matches!(
            loop_numbers(i64::MAX),
            Err(Stop::Failed {
                library_changed: true,
                ..
            })
        ));
    }

    #[test]
    fn a_new_uuid_is_upstreams_version_4() {
        assert!(uuid4("0a1b2c3d-4e5f-4a7b-8c9d-0e1f2a3b4c5d"));
        assert!(uuid4("00000000-0000-4000-b000-000000000000"));
        for bad in [
            "0A1B2C3D-4E5F-4A7B-8C9D-0E1F2A3B4C5D",
            "0a1b2c3d-4e5f-3a7b-8c9d-0e1f2a3b4c5d",
            "0a1b2c3d-4e5f-4a7b-cc9d-0e1f2a3b4c5d",
            "0a1b2c3d4e5f4a7b8c9d0e1f2a3b4c5d",
            "",
        ] {
            assert!(!uuid4(bad), "{bad}");
        }
    }

    /// The messages the SDK tells upstream's refusals apart by are in
    /// upstream's source, as the string literals that make them. The
    /// behaviour is pinned too (`tests/edit_upstream_pins.rs`). rbl-db is
    /// found as `tests/pins.rs` finds upstream: `cargo metadata --offline`.
    #[test]
    fn messages_are_upstreams() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let out = std::process::Command::new(cargo)
            .args(["metadata", "--offline", "--format-version", "1"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let manifest = meta["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "rbl-db")
            .expect("rbl-db in the dependency graph")["manifest_path"]
            .as_str()
            .unwrap()
            .to_string();
        let source = Path::new(&manifest).parent().unwrap().join("src/write.rs");
        let text = fs::read_to_string(&source)
            .unwrap_or_else(|e| panic!("reading {}: {e}", source.display()));
        // Upstream's `USN_TABLES`, the tables its update number is above
        // (`read::next_update_number`, which the cue check refuses by):
        // the same names, in the same order.
        let start = text
            .find("const USN_TABLES: &[&str] = &[")
            .expect("upstream's USN_TABLES");
        let list = &text[start..start + text[start..].find("];").unwrap()];
        let names: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
        assert_eq!(names, read::USN_TABLES, "upstream's USN_TABLES");
        for quoted in [
            format!("format!(\"{NO_TRACK}{{content}}\")"),
            format!("format!(\"{NO_CUE}{{cue}}\")"),
            format!("\"{{kind}}{NOT_A_KIND}\""),
            format!("format!(\"{{kind}}{NOT_A_SLOT}\")"),
            format!("\"{MEMORY_NO_SLOT}\".to_owned()"),
            format!("format!(\"{}{{cue}}{}\")", NOT_IN_A_SLOT.0, NOT_IN_A_SLOT.1),
            format!("\"{NOT_A_MEMORY_LOOP}\".to_owned()"),
            format!("\"{OUTSIDE_THE_PALETTE}\".into()"),
            format!("\"{LOOP_ENDS}\".to_owned()"),
            format!("WriteRefused(\"{BEATS_NEED_A_LENGTH}\".to_owned())"),
        ] {
            assert!(
                text.contains(&quoted),
                "upstream's {} no longer says {quoted}",
                source.display()
            );
        }
    }
}
