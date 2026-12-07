//! `edit_my_tags` (feature `write`): the My Tags of one track in a library
//! copy, replaced, added to or taken from, through the upstream call
//! upstream's automation makes (and its app's Info tab, through
//! `set_my_tags_with_undo`, with `Replace`), read back.
//!
//! The steps are `docs/library-edits.md` (*My Tags*), numbered as there.
//! The library does not change before step 6, and every refusal is made
//! before it; from step 6 on a failure is `failed` with `library_changed:
//! true`. Upstream's refusal of a tag is told apart by its message, pinned
//! against upstream's source (`messages_are_upstreams`); any other refusal
//! is a failure.
//!
//! The one write is upstream's `Writer::update_my_tags_with_undo`, with
//! `Replace`, `Add` or `Remove`; the edit it returns is dropped (no Undo is
//! kept). The SDK writes no SQL of its own here: what it reads before and
//! after are SELECTs (`read.rs`). The read-back reads the track's tag ids
//! directly, with any error surfaced, so a read that fails is a failure,
//! never "no tags": it does not take `TrackDetails::my_tags` (empty when
//! the catalog cannot be read) as its evidence, and compares that list
//! only after the catalog and the rows were read with their errors.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use rbl_db::write::{MyTagOperation, Writer};

use super::model::{
    EditRefusalReason, EditTrackOptions, MyTagEdit, MyTagOp, MyTagsEdited, MyTagsFailure,
    MyTagsOutcome, MyTagsRefusal, MY_TAGS_FIELD,
};
use super::read::{self, OtherSongMyTags, SongMyTag, StoredColumn, TableMark};
use super::target::{self, folder_of, sidecar_names, Checks, READ_ONLY_MESSAGE};
use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::library::apps::apps_running;
use crate::library::copy::LibraryCopy;
use crate::library::model::{
    LibraryOptions, MyTagCategory, MyTagRef, RunningApp, TrackDetails, WriteChecks,
};
use crate::library::my_tags::{catalog, refs};
use crate::library::open::{self, guard};
use crate::version::EDIT_SCHEMA_VERSION;

/// Upstream's refusal of a tag id that is not a live tag (an unknown id, a
/// deleted tag, a category), made before any write, the tag's id after it:
/// the only refusal that is `invalid_value`. Pinned against upstream's
/// source (`messages_are_upstreams`), so a bump that rewords it fails the
/// canary's write run instead of passing it as another refusal.
const NO_MY_TAG: &str = "no My Tag ";

/// The track's comment: upstream's app rewrites it after a My Tag edit when
/// its "Add My Tag to the Comments" preference is on; the SDK does not take
/// that preference, so the read-back checks the column, and its row, are as
/// they were.
const COMMENT: &str = "Commnt";

/// Why the edit stopped.
#[derive(Debug)]
enum Stop {
    Refused {
        reason: EditRefusalReason,
        message: String,
    },
    Failed {
        error: ErrorInfo,
        library_changed: bool,
    },
}

fn refuse(reason: EditRefusalReason, message: impl Into<String>) -> Stop {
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
    }
}

fn fail_library(e: &LibraryError, library_changed: bool) -> Stop {
    Stop::Failed {
        error: e.info(),
        library_changed,
    }
}

/// An upstream database error as a failure.
fn fail_db(what: &str, e: &rbl_db::DbError, library_changed: bool) -> Stop {
    let kind = match e {
        rbl_db::DbError::Io(io) if io.kind() == io::ErrorKind::NotFound => ErrorKind::NotFound,
        rbl_db::DbError::Io(_) | rbl_db::DbError::Open(_) | rbl_db::DbError::KeyDerivation(_) => {
            ErrorKind::Unreadable
        }
        _ => ErrorKind::Internal,
    };
    fail(kind, format!("{what}: {e}"), library_changed)
}

/// The library-changed failure of a step after upstream's call.
fn broken(message: impl Into<String>) -> Stop {
    fail(ErrorKind::Internal, message, true)
}

/// Replaces, adds to or takes from the My Tags of the live track `id` in
/// the library copy `master_db`, through upstream's
/// `update_my_tags_with_undo` (the call upstream's automation makes, and
/// its app's Info tab with `Replace`), and reads the copy back through a
/// fresh private copy before it answers.
///
/// The tags are ids, as the catalog gives them
/// ([`LibraryCopy::my_tags`]); naming a tag is the caller's. A tag upstream
/// refuses (an unknown id, a deleted tag, a category) is `invalid_value`,
/// with upstream's message, on every operation, before anything is
/// written. `Replace` with no tags clears the track's tags; `Add` or
/// `Remove` with none, or any edit that leaves the track's set as it was,
/// writes nothing (`changed: false`), as upstream writes nothing then.
/// Upstream's app's "Add My Tag to the Comments" preference is not taken:
/// the comment is left as it is.
///
/// The target is a copy the caller owns, never the installed library. With
/// `options.access` read-only (the default) the answer is `refused`
/// (`read_only_mode`) before anything is looked at. The write checks refuse
/// a library whose folder holds the database's sidecar files
/// (`not_at_rest`) and any write while rekordbox, its agent or rbxport runs
/// on this machine (`app_running`), unless `options.override_write_checks`
/// is set. `options.path_map` is only for the outcome's `local_path`. See
/// `docs/library-edits.md`, *My Tags*.
#[must_use]
pub fn edit_my_tags(
    master_db: &Path,
    id: &str,
    edit: &MyTagEdit,
    options: &EditTrackOptions,
) -> MyTagsOutcome {
    if options.access == AccessMode::ReadOnly {
        return outcome(
            id,
            edit,
            Err(refuse(EditRefusalReason::ReadOnlyMode, READ_ONLY_MESSAGE)),
        );
    }
    let installed = match open::detect_installed() {
        Ok(found) => found,
        Err(e) => return outcome(id, edit, Err(fail_library(&e, false))),
    };
    edit_with(master_db, id, edit, options, &installed, &apps_running)
}

/// [`edit_my_tags`] past the access check, with the installed library's
/// paths and the process check given (a test names them without touching
/// the environment or the machine's processes).
///
/// Every upstream call is guarded at its step, so a panic there is `failed`
/// with what the step knows of the library. A panic anywhere else is caught
/// here too: `failed`, `internal`, and `library_changed: true`, since where
/// it happened is not known. Nothing unwinds out of `edit_my_tags`.
pub(crate) fn edit_with(
    master_db: &Path,
    id: &str,
    edit: &MyTagEdit,
    options: &EditTrackOptions,
    installed: &[PathBuf],
    apps: &dyn Fn() -> Vec<RunningApp>,
) -> MyTagsOutcome {
    let checks = Checks {
        installed,
        apps,
        overriding: options.override_write_checks,
    };
    outcome(
        id,
        edit,
        caught(|| run(master_db, id, edit, options, &checks)),
    )
}

/// Runs an edit; a panic that escaped every step's own guard is `failed`
/// (`internal`) with `library_changed: true`.
fn caught(edit: impl FnOnce() -> Result<MyTagsEdited, Stop>) -> Result<MyTagsEdited, Stop> {
    guard("editing the My Tags", edit).unwrap_or_else(|e| Err(fail_library(&e, true)))
}

fn outcome(id: &str, edit: &MyTagEdit, result: Result<MyTagsEdited, Stop>) -> MyTagsOutcome {
    match result {
        Ok(edited) => MyTagsOutcome::Edited(edited),
        Err(Stop::Refused { reason, message }) => MyTagsOutcome::Refused(MyTagsRefusal {
            schema_version: EDIT_SCHEMA_VERSION,
            id: id.to_string(),
            field: MY_TAGS_FIELD.to_string(),
            op: edit.op,
            tags: edit.tags.clone(),
            reason,
            message,
        }),
        Err(Stop::Failed {
            error,
            library_changed,
        }) => MyTagsOutcome::Failed(MyTagsFailure {
            schema_version: EDIT_SCHEMA_VERSION,
            id: id.to_string(),
            field: MY_TAGS_FIELD.to_string(),
            op: edit.op,
            tags: edit.tags.clone(),
            error,
            library_changed,
        }),
    }
}

/// Step 2, the shared target guard and the write checks. Gives what the
/// checks found.
fn check_target(master_db: &Path, checks: &Checks<'_>) -> Result<WriteChecks, Stop> {
    target::check(master_db, checks).map_err(|r| {
        let reason = match r.problem {
            target::Problem::NotAtRest => EditRefusalReason::NotAtRest,
            target::Problem::Unsafe => EditRefusalReason::TargetUnsafe,
            target::Problem::AppRunning => EditRefusalReason::AppRunning,
            // The process check panicked: fail closed, nothing written.
            target::Problem::CheckFailed => {
                return fail(ErrorKind::Internal, r.message, false);
            }
        };
        refuse(reason, r.message)
    })
}

/// Step 2, then the id: a number in its own decimal spelling, as the
/// library reads address a track (upstream's index keys a row by its id
/// parsed as a number). Another id could be edited but not read back, so it
/// is refused before upstream's writer opens the copy, as `edit_track`
/// refuses it.
fn check_id(id: &str) -> Result<(), Stop> {
    if id.parse::<u64>().is_ok_and(|n| n.to_string() == id) {
        return Ok(());
    }
    Err(refuse(
        EditRefusalReason::NotFound,
        format!(
            "the id `{id}` is not a number: the library reads cannot address such a track, so \
             the edit could not be read back"
        ),
    ))
}

/// Upstream's operation for `op`.
fn operation(op: MyTagOp) -> MyTagOperation {
    match op {
        MyTagOp::Replace => MyTagOperation::Replace,
        MyTagOp::Add => MyTagOperation::Add,
        MyTagOp::Remove => MyTagOperation::Remove,
    }
}

/// Whether upstream's refusal `message` is its refusal of one of the tags
/// given: the pinned message, naming that tag. Upstream makes it before it
/// writes anything.
fn refuses_a_tag(edit: &MyTagEdit, message: &str) -> bool {
    message
        .strip_prefix(NO_MY_TAG)
        .is_some_and(|named| edit.tags.iter().any(|tag| tag == named))
}

/// Step 6: the upstream call. Gives upstream's count of the rows it wrote
/// and the update number it gave them. Its refusal of a tag (the pinned
/// message) is `invalid_value`, with its message. Any other refusal may
/// come from inside its transaction (the update counter's), so it is
/// `failed`, `internal`, with `library_changed: true`. Its "no track"
/// refusal is one of them: it can follow step 4's lookup only through
/// another writer.
fn call(writer: &mut Writer, id: &str, edit: &MyTagEdit) -> Result<(usize, i64), Stop> {
    let what = "editing the My Tags";
    let result = guard(what, || {
        writer
            .update_my_tags_with_undo(id, &edit.tags, operation(edit.op))
            .map(|(changed, _)| (changed.rows, changed.usn))
    });
    match result.map_err(|e| fail_library(&e, true))? {
        Ok(done) => Ok(done),
        Err(rbl_db::DbError::WriteRefused(message)) if refuses_a_tag(edit, &message) => {
            Err(refuse(EditRefusalReason::InvalidValue, message))
        }
        Err(rbl_db::DbError::WriteRefused(message)) => Err(fail(
            ErrorKind::Internal,
            format!("{what}: upstream refused: {message}"),
            true,
        )),
        Err(e) => Err(fail_db(what, &e, true)),
    }
}

/// What the writer's session read around upstream's call.
#[derive(Debug, Clone)]
struct Written {
    title: String,
    stored_path: String,
    /// The My Tag catalog, before the call (the call does not change it).
    catalog: Vec<MyTagCategory>,
    /// Every `djmdSongMyTag` row of the track, live and tombstoned, before
    /// and after the call.
    rows_before: Vec<SongMyTag>,
    rows_after: Vec<SongMyTag>,
    /// The track's comment as stored, with its row's bookkeeping.
    comment: StoredColumn,
    /// The update counter before the call.
    counter: Option<i64>,
    /// Upstream's count of the rows it wrote, and the update number it gave
    /// them (the counter's after the call, when it wrote any).
    rows: usize,
    usn: i64,
    /// For each tag given, the highest number of its live rows (any
    /// track's) before the call: a new row is numbered one past it.
    tops: BTreeMap<String, Option<i64>>,
    /// The other tracks' `djmdSongMyTag` rows, before the call.
    other_tracks: OtherSongMyTags,
    /// A mark of every table the call is not expected to change
    /// (`TABLES_WRITTEN`), before the call.
    others: BTreeMap<String, TableMark>,
}

/// The tables upstream's My Tag call writes: the memberships and the
/// update counter's. Every other table must be as it was (the read-back's
/// `tables_moved`); so must the other tracks' memberships
/// (`other_song_my_tags`).
const TABLES_WRITTEN: &[&str] = &["djmdSongMyTag", "agentRegistry"];

/// The tag ids of the live rows, each once.
fn live_tags(rows: &[SongMyTag]) -> BTreeSet<String> {
    rows.iter()
        .filter(|row| row.live)
        .map(|row| row.tag.clone())
        .collect()
}

/// The tags `ids`, each once: the catalog's in its order, named as the
/// track details name them, then any id the catalog does not list, in id
/// order, with an empty name and category. The id order is the ids' text
/// order, not their number's: `"10"` comes before `"9"`.
fn named(catalog: &[MyTagCategory], ids: &BTreeSet<String>) -> Vec<MyTagRef> {
    let wanted: Vec<String> = ids.iter().cloned().collect();
    let mut out = refs(catalog, &wanted);
    let listed: BTreeSet<String> = out.iter().map(|tag| tag.id.clone()).collect();
    out.extend(ids.difference(&listed).map(|id| MyTagRef {
        id: id.clone(),
        name: String::new(),
        category: String::new(),
    }));
    out
}

/// Steps 3 to 8: everything that writes, and what the writer's session
/// reads around it.
fn write(
    master_db: &Path,
    id: &str,
    edit: &MyTagEdit,
    passphrase: Option<&String>,
) -> Result<Written, Stop> {
    // Step 3.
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
        // Upstream's location needs one; a My Tag edit never writes it.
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

    // Step 4.
    let live = guard("looking the track up", || writer.has_track(id))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db("looking the track up", &e, false))?;
    if !live {
        return Err(refuse(
            EditRefusalReason::NotFound,
            format!("no live track has the id `{id}`"),
        ));
    }

    // Step 5.
    let what = "reading the track";
    let details = guard(what, || writer.library().track_details(id))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?
        .ok_or_else(|| {
            fail(
                ErrorKind::Internal,
                format!("the track {id} has no details"),
                false,
            )
        })?;
    let stored_path = guard("reading the stored path", || {
        writer.library().stored_path(id)
    })
    .map_err(|e| fail_library(&e, false))?
    .map_err(|e| fail_db("reading the stored path", &e, false))?
    .map(|p| p.folder_path)
    .unwrap_or_default();
    let catalog = catalog(writer.library()).map_err(|e| fail_library(&e, false))?;
    let rows_before =
        read::song_my_tags(writer.library(), id).map_err(|e| fail_library(&e, false))?;
    let comment =
        read::stored_column(writer.library(), id, COMMENT).map_err(|e| fail_library(&e, false))?;
    let counter = read::update_counter(writer.library()).map_err(|e| fail_library(&e, false))?;
    let tops = read::my_tag_top_numbers(writer.library(), &edit.tags)
        .map_err(|e| fail_library(&e, false))?;
    let other_tracks =
        read::other_song_my_tags(writer.library(), id).map_err(|e| fail_library(&e, false))?;
    let others =
        read::table_marks(writer.library(), TABLES_WRITTEN).map_err(|e| fail_library(&e, false))?;

    // Step 6. From here on the library may have changed.
    let (rows, usn) = call(&mut writer, id, edit)?;

    // Step 7.
    let rows_after =
        read::song_my_tags(writer.library(), id).map_err(|e| fail_library(&e, true))?;

    // Step 8 (its check is the read-back's first).
    drop(writer);
    Ok(Written {
        title: details.title,
        stored_path,
        catalog,
        rows_before,
        rows_after,
        comment,
        counter,
        rows,
        usn,
        tops,
        other_tracks,
        others,
    })
}

/// Ids in a mismatch message: `{700002, 700003}`.
fn listed(ids: &BTreeSet<&str>) -> String {
    let ids: Vec<&str> = ids.iter().copied().collect();
    format!("{{{}}}", ids.join(", "))
}

/// The track's rows after upstream's call, against its rows before and the
/// edit asked, as upstream's call writes them:
///
/// - the live tags are the set the operation makes: the tags given
///   (`replace`), the tags before and the tags given (`add`), the tags
///   before but the tags given (`remove`);
/// - a live row of a tag the track keeps, and every row that was not live,
///   is as it was;
/// - a live row of a tag the track loses is tombstoned (no longer live,
///   its tag and number kept) with upstream's update number, and its
///   `updated_at` moved;
/// - a tag the track gains has one new live row, with upstream's update
///   number, numbered one past the highest number that tag's live rows
///   had before the call (`tops`, any track's); there is no other new row;
/// - upstream's count is the rows tombstoned and the rows added.
///
/// The other tracks' rows are the read-back's next check
/// (`other_song_my_tags`).
fn check_rows(
    id: &str,
    edit: &MyTagEdit,
    before: &[SongMyTag],
    after: &[SongMyTag],
    tops: &BTreeMap<String, Option<i64>>,
    rows: usize,
    usn: i64,
) -> Result<(), Stop> {
    let given: BTreeSet<&str> = edit.tags.iter().map(String::as_str).collect();
    let was_owned = live_tags(before);
    let now_owned = live_tags(after);
    let was: BTreeSet<&str> = was_owned.iter().map(String::as_str).collect();
    let now: BTreeSet<&str> = now_owned.iter().map(String::as_str).collect();
    let want: BTreeSet<&str> = match edit.op {
        MyTagOp::Replace => given.clone(),
        MyTagOp::Add => was.union(&given).copied().collect(),
        MyTagOp::Remove => was.difference(&given).copied().collect(),
    };
    if now != want {
        return Err(broken(format!(
            "the read-back of {id} has the My Tags {}, not {}",
            listed(&now),
            listed(&want)
        )));
    }
    let by_id = |rows: &[SongMyTag]| -> BTreeMap<String, SongMyTag> {
        rows.iter()
            .map(|row| (row.id.clone(), row.clone()))
            .collect()
    };
    let before = by_id(before);
    let after = by_id(after);
    let mut tombstoned = 0_usize;
    for (row, was_row) in &before {
        let Some(now_row) = after.get(row) else {
            return Err(broken(format!(
                "the read-back of {id} lacks its My Tag row {row}"
            )));
        };
        if was_row.live && !want.contains(was_row.tag.as_str()) {
            check_tombstoned(id, was_row, now_row, usn)?;
            tombstoned += 1;
        } else if now_row != was_row {
            return Err(broken(format!(
                "the read-back of {id} has its My Tag row {row} (tag {}) changed, though the \
                 edit leaves it",
                was_row.tag
            )));
        }
    }
    let mut added: BTreeMap<&str, usize> = BTreeMap::new();
    for (row, now_row) in &after {
        if before.contains_key(row) {
            continue;
        }
        let tag = now_row.tag.as_str();
        if was.contains(tag) || !want.contains(tag) {
            return Err(not_one_upstream_adds(id, now_row));
        }
        check_added(id, now_row, tops, usn)?;
        *added.entry(tag).or_default() += 1;
    }
    let gained: BTreeSet<&str> = want.difference(&was).copied().collect();
    let added_tags: BTreeSet<&str> = added.keys().copied().collect();
    if added_tags != gained || added.values().any(|&n| n != 1) {
        return Err(broken(format!(
            "the read-back of {id} has new My Tag rows for {}, not one for each of {}",
            listed(&added_tags),
            listed(&gained)
        )));
    }
    let new_rows: usize = added.values().sum();
    if rows != tombstoned + new_rows {
        return Err(broken(format!(
            "upstream's call wrote {rows} My Tag rows of {id}, not the {tombstoned} it took off \
             and the {new_rows} it put on"
        )));
    }
    Ok(())
}

/// A row of a tag the track lost: tombstoned as upstream tombstones it (no
/// longer live, its tag and number kept, upstream's update number), and
/// its `updated_at` moved.
fn check_tombstoned(id: &str, was: &SongMyTag, now: &SongMyTag, usn: i64) -> Result<(), Stop> {
    let (row, tag) = (&was.id, &was.tag);
    if now.live
        || now.tag != was.tag
        || now.track_no != was.track_no
        || now.rb_local_usn != Some(usn)
    {
        return Err(broken(format!(
            "the read-back of {id} has its My Tag row {row} (tag {tag}) not tombstoned as \
             upstream tombstones it, with the update number {usn}"
        )));
    }
    if now.updated_at.is_none() || now.updated_at == was.updated_at {
        return Err(broken(format!(
            "the read-back of {id} has its My Tag row {row} (tag {tag}) tombstoned with the \
             updated_at it had: upstream stamps the row"
        )));
    }
    Ok(())
}

fn not_one_upstream_adds(id: &str, row: &SongMyTag) -> Stop {
    broken(format!(
        "the read-back of {id} has a new My Tag row {} (tag {}) that is not one upstream adds",
        row.id, row.tag
    ))
}

/// A new row of a tag the track gained: live, with upstream's update
/// number, numbered one past the highest number the tag's live rows had
/// before the call (`tops`). A highest number that was not read, or is not
/// a whole number, is a failure too: the row's number cannot be checked.
fn check_added(
    id: &str,
    row: &SongMyTag,
    tops: &BTreeMap<String, Option<i64>>,
    usn: i64,
) -> Result<(), Stop> {
    if !row.live || row.rb_local_usn != Some(usn) {
        return Err(not_one_upstream_adds(id, row));
    }
    let next = tops
        .get(&row.tag)
        .copied()
        .flatten()
        .and_then(|top| top.checked_add(1));
    if next.is_none() || row.track_no != next {
        return Err(broken(format!(
            "the read-back of {id} has a new My Tag row {} (tag {}) numbered {}, not {}: one \
             past the highest number the tag's live rows had",
            row.id,
            row.tag,
            show(row.track_no),
            show(next)
        )));
    }
    Ok(())
}

/// A count in a mismatch message.
fn show(n: Option<i64>) -> String {
    n.map_or_else(|| "none".to_string(), |n| n.to_string())
}

/// Step 9: no sidecar file of the database remains (with the override,
/// those left are recorded instead: a program that holds the file keeps its
/// own after the writer closes), and the library still opens: a fresh
/// private copy, `quick_check`, then the read-back, each read with its
/// errors surfaced: the catalog as it was; the track's `djmdSongMyTag`
/// rows, read directly, as the writer's session left them and as upstream's
/// call writes them (`check_rows`); the other tracks' rows as they were;
/// the update counter at upstream's update number when it wrote rows, else
/// as it was; the track's comment and its row as they were; the track's
/// live tag ids (`LibraryCopy::track_my_tag_ids`) those of its live rows,
/// and its details naming them as the catalog does; and no table but the
/// ones the call writes (`TABLES_WRITTEN`) moved.
/// Gives the track's local path, whether the map matched, and the sidecar
/// files left.
fn read_back(
    master_db: &Path,
    id: &str,
    edit: &MyTagEdit,
    options: &EditTrackOptions,
    written: &Written,
) -> Result<(String, Option<bool>, Vec<String>), Stop> {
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
        path_map: options.path_map.clone().unwrap_or_default(),
        passphrase: options.passphrase.clone(),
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

    let catalog = copy.my_tags().map_err(|e| fail_library(&e, true))?;
    if catalog != written.catalog {
        return Err(broken(
            "after the edit the My Tag catalog is not the one before: the edit must not change it",
        ));
    }
    let rows = read::song_my_tags(&copy.db, id).map_err(|e| fail_library(&e, true))?;
    if rows != written.rows_after {
        return Err(broken(format!(
            "the read-back of {id} has other My Tag rows than the edit left"
        )));
    }
    check_rows(
        id,
        edit,
        &written.rows_before,
        &rows,
        &written.tops,
        written.rows,
        written.usn,
    )?;
    let other_tracks =
        read::other_song_my_tags(&copy.db, id).map_err(|e| fail_library(&e, true))?;
    if other_tracks != written.other_tracks {
        return Err(broken(format!(
            "after the edit of {id} the other tracks' My Tag rows are not as they were (their \
             count, their live count, their highest rb_local_usn or updated_at): a My Tag edit \
             writes its own track's rows only"
        )));
    }

    let counter = read::update_counter(&copy.db).map_err(|e| fail_library(&e, true))?;
    if written.rows > 0 {
        if counter != Some(written.usn) || written.counter.is_some_and(|c| c >= written.usn) {
            return Err(broken(format!(
                "after the edit the update counter is {}, not upstream's update number {} above \
                 the {} before",
                show(counter),
                written.usn,
                show(written.counter)
            )));
        }
    } else if counter != written.counter {
        return Err(broken(format!(
            "after the edit the update counter is {}, not the {} before, though the edit wrote \
             nothing",
            show(counter),
            show(written.counter)
        )));
    }

    let comment = read::stored_column(&copy.db, id, COMMENT).map_err(|e| fail_library(&e, true))?;
    if comment != written.comment {
        return Err(broken(format!(
            "the read-back of {id} has another {COMMENT}, rb_local_usn or updated_at: a My Tag \
             edit leaves the track's row"
        )));
    }

    let details = check_reads(&copy, id, &catalog, &rows)?;

    let others = read::table_marks(&copy.db, TABLES_WRITTEN).map_err(|e| fail_library(&e, true))?;
    let moved = read::tables_moved(&written.others, &others);
    if !moved.is_empty() {
        return Err(broken(format!(
            "after the My Tag edit another table moved (its row count or its highest \
             rb_local_usn): {}",
            moved.join(", ")
        )));
    }
    Ok((details.summary.local_path, details.summary.mapped, left))
}

/// The reads of the reopened copy against the track's rows `rows` (read
/// directly) and the catalog `catalog` (read on this copy, its error
/// surfaced): the track's live tag ids (`LibraryCopy::track_my_tag_ids`)
/// are the live rows', and its details name them as the catalog does.
/// Gives the details.
fn check_reads(
    copy: &LibraryCopy,
    id: &str,
    catalog: &[MyTagCategory],
    rows: &[SongMyTag],
) -> Result<TrackDetails, Stop> {
    // The public read of the track's live tag ids gives the rows' (its
    // errors surfaced: a read that fails is a failure here).
    let ids: Vec<String> = live_tags(rows).into_iter().collect();
    let read_ids = copy
        .track_my_tag_ids(id)
        .map_err(|e| fail_library(&e, true))?;
    if read_ids != ids {
        let set = |ids: &[String]| listed(&ids.iter().map(String::as_str).collect());
        return Err(broken(format!(
            "the read-back of {id} reads the track's live My Tag ids as {}, not {}",
            set(&read_ids),
            set(&ids)
        )));
    }
    // The details name those ids through the catalog. An empty list there
    // can also mean a catalog that could not be read, so it is not this
    // read-back's evidence: the catalog was read before, on this copy, with
    // its error surfaced (and is kept), and the rows were read directly.
    let details = copy.track(id).map_err(|e| fail_library(&e, true))?;
    let want = refs(catalog, &ids);
    if details.my_tags != want {
        let shown = |tags: &[MyTagRef]| -> String {
            let ids: BTreeSet<&str> = tags.iter().map(|tag| tag.id.as_str()).collect();
            listed(&ids)
        };
        return Err(broken(format!(
            "the read-back of {id} shows the My Tags {} in the track's details, not {}",
            shown(&details.my_tags),
            shown(&want)
        )));
    }
    Ok(details)
}

/// The whole edit, steps 2 to 10.
fn run(
    master_db: &Path,
    id: &str,
    edit: &MyTagEdit,
    options: &EditTrackOptions,
    checks: &Checks<'_>,
) -> Result<MyTagsEdited, Stop> {
    let mut found = check_target(master_db, checks)?;
    check_id(id)?;
    let written = write(master_db, id, edit, options.passphrase.as_ref())?;
    let (local_path, mapped, left) = read_back(master_db, id, edit, options, &written)?;
    found.merge(WriteChecks {
        sidecars: left,
        ..WriteChecks::default()
    });
    let before = live_tags(&written.rows_before);
    let after = live_tags(&written.rows_after);
    Ok(MyTagsEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        id: id.to_string(),
        title: written.title,
        field: MY_TAGS_FIELD.to_string(),
        op: edit.op,
        tags: edit.tags.clone(),
        changed: before != after,
        before: named(&written.catalog, &before),
        after: named(&written.catalog, &after),
        rows: written.rows,
        stored_path: written.stored_path,
        local_path,
        mapped,
        overridden_checks: target::overridden(found, checks.overriding),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};
    use std::fs;

    /// The fixture's My Tags (upstream's fixture builder): the category
    /// Situation, with Peak and Warm-up.
    const SITUATION: &str = "700001";
    const PEAK: &str = "700002";
    const WARM_UP: &str = "700003";

    fn granted() -> EditTrackOptions {
        EditTrackOptions {
            access: AccessMode::ReadWrite,
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..EditTrackOptions::default()
        }
    }

    fn none() -> Vec<RunningApp> {
        Vec::new()
    }

    /// No installed library, nothing running, no override.
    fn plain() -> Checks<'static> {
        Checks {
            installed: &[],
            apps: &none,
            overriding: false,
        }
    }

    fn tags(op: MyTagOp, tags: &[&str]) -> MyTagEdit {
        MyTagEdit {
            op,
            tags: tags.iter().map(ToString::to_string).collect(),
        }
    }

    /// A fixture library in a folder of its own.
    fn library() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("library");
        fs::create_dir(&folder).unwrap();
        let master = fixture_library(&folder, &LibrarySpec::default()).unwrap();
        (dir, master)
    }

    fn row(id: &str, tag: &str, track_no: i64, live: bool, usn: i64) -> SongMyTag {
        SongMyTag {
            id: id.into(),
            tag: tag.into(),
            track_no: Some(track_no),
            live,
            rb_local_usn: Some(usn),
            updated_at: Some(format!("stamp {usn}")),
        }
    }

    /// A panic that escapes a step is an outcome, never an unwind, with the
    /// edit as given.
    #[test]
    fn a_panic_is_a_failure_that_says_the_library_may_have_changed() {
        let edit = tags(MyTagOp::Add, &[PEAK, PEAK]);
        let result = caught(|| std::panic::panic_any("boom in upstream"));
        let MyTagsOutcome::Failed(f) = outcome("10000", &edit, result) else {
            panic!("not a failure");
        };
        assert_eq!(f.error.kind, ErrorKind::Internal);
        assert!(
            f.error.message.contains("boom in upstream"),
            "{}",
            f.error.message
        );
        assert!(f.library_changed);
        assert_eq!((f.id.as_str(), f.field.as_str()), ("10000", "my_tags"));
        assert_eq!(
            (f.op, f.tags),
            (MyTagOp::Add, vec![PEAK.into(), PEAK.into()])
        );
    }

    #[test]
    fn each_op_is_upstreams_operation() {
        assert_eq!(operation(MyTagOp::Replace), MyTagOperation::Replace);
        assert_eq!(operation(MyTagOp::Add), MyTagOperation::Add);
        assert_eq!(operation(MyTagOp::Remove), MyTagOperation::Remove);
        for op in MyTagOp::ALL {
            assert_eq!(MyTagOp::parse(op.as_str()), Some(op));
            assert_eq!(op.to_string(), op.as_str());
        }
        for name in ["Replace", "set", "", "add "] {
            assert_eq!(MyTagOp::parse(name), None, "{name:?}");
        }
    }

    /// Only an id in its own decimal spelling is taken: the library reads
    /// key a track by its id as a number.
    #[test]
    fn an_id_must_be_a_number_as_the_reads_spell_it() {
        for good in ["0", "10001", "18446744073709551615"] {
            assert!(check_id(good).is_ok(), "{good}");
        }
        for bad in ["", " 10001", "010001", "+1", "x-1", "18446744073709551616"] {
            let Err(Stop::Refused { reason, message }) = check_id(bad) else {
                panic!("{bad:?} taken");
            };
            assert_eq!(reason, EditRefusalReason::NotFound);
            assert!(message.contains("is not a number"), "{message}");
        }
    }

    /// Only the pinned message, naming a tag given, is the tag's refusal;
    /// anything else upstream refuses is a failure.
    #[test]
    fn only_the_pinned_refusal_naming_a_tag_given_is_the_tags() {
        let edit = tags(MyTagOp::Remove, &[PEAK, "424242", ""]);
        for message in ["no My Tag 424242", "no My Tag 700002", "no My Tag "] {
            assert!(refuses_a_tag(&edit, message), "{message:?}");
        }
        for message in [
            "no My Tag 7",
            "no My Tag 4242420",
            "no My Tag  424242",
            "no track 10001",
            "no My Tag",
            "missing or duplicate local update counter",
            "a My Tag category cannot be deleted",
        ] {
            assert!(!refuses_a_tag(&edit, message), "{message:?}");
        }
        assert!(!refuses_a_tag(
            &tags(MyTagOp::Replace, &[]),
            "no My Tag 424242"
        ));
    }

    /// The message part the SDK tells upstream's refusal of a tag by is in
    /// upstream's source, in the format string `update_my_tags_with_undo`
    /// makes it with. The refusal is also pinned by behaviour
    /// (`tests/edit_upstream_pins.rs`). rbl-db is found as `tests/pins.rs`
    /// finds upstream: `cargo metadata --offline`.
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
        let start = text
            .find("pub fn update_my_tags_with_undo(")
            .unwrap_or_else(|| panic!("{} has no update_my_tags_with_undo", source.display()));
        let body = &text[start..];
        let body = &body[..body[1..].find("pub fn ").map_or(body.len(), |end| end + 1)];
        let quoted = format!("\"{NO_MY_TAG}{{tag}}\"");
        // Exactly once: a second refusal with the same words (of another
        // cause, or made after a write) would pass as the tag's.
        assert_eq!(
            body.matches(quoted.as_str()).count(),
            1,
            "upstream's update_my_tags_with_undo no longer says {quoted} exactly once"
        );
        // And the words nowhere else in the call, in any other spelling.
        assert_eq!(
            body.matches(NO_MY_TAG.trim_end()).count(),
            1,
            "upstream's update_my_tags_with_undo says `{}` more than once",
            NO_MY_TAG.trim_end()
        );
    }

    /// A refusal of upstream's call that is not a tag's: its `no track
    /// <id>`, for an id no live track has (the edit's step 4 refuses that
    /// id first, so only another writer can bring it to the call). It is
    /// `failed`, `internal`, with upstream's message and `library_changed:
    /// true`, on every operation, a tag given or none; a refused tag on a
    /// live track is still the tag's refusal.
    #[test]
    fn a_refusal_that_is_not_a_tags_is_a_failure() {
        let (_dir, master) = library();
        let location = rbl_db::LibraryLocation {
            master_db: master.clone(),
            share_root: master.with_file_name("share"),
            passphrase: FIXTURE_PASSPHRASE.into(),
            is_real_install: false,
        };
        let mut writer = Writer::open(location, master.with_file_name("backups-off")).unwrap();
        writer.disable_automatic_backups();
        assert!(!writer.has_track("424242").unwrap());
        for edit in [
            tags(MyTagOp::Add, &[PEAK]),
            tags(MyTagOp::Replace, &[]),
            tags(MyTagOp::Remove, &[WARM_UP]),
            // Upstream looks the track up before the tags.
            tags(MyTagOp::Add, &["424242"]),
        ] {
            let Err(Stop::Failed {
                error,
                library_changed,
            }) = call(&mut writer, "424242", &edit)
            else {
                panic!("not a failure: {edit:?}");
            };
            assert!(library_changed, "{edit:?}");
            assert_eq!(error.kind, ErrorKind::Internal, "{edit:?}");
            assert_eq!(
                error.message, "editing the My Tags: upstream refused: no track 424242",
                "{edit:?}"
            );
        }
        // The tag's refusal, on a live track, is not a failure.
        let Err(Stop::Refused { reason, message }) =
            call(&mut writer, "10000", &tags(MyTagOp::Add, &[SITUATION]))
        else {
            panic!("not a refusal");
        };
        assert_eq!(reason, EditRefusalReason::InvalidValue);
        assert_eq!(message, format!("no My Tag {SITUATION}"));
    }

    /// The tags named: the catalog's in its order, then the others in id
    /// order (text order: `10` before `9`), with an empty name and category.
    #[test]
    fn tags_are_named_through_the_catalog_then_by_id() {
        let catalog = vec![MyTagCategory {
            schema_version: crate::version::LIBRARY_SCHEMA_VERSION,
            id: SITUATION.into(),
            name: "Situation".into(),
            tags: vec![
                crate::library::model::MyTag {
                    id: WARM_UP.into(),
                    name: "Warm-up".into(),
                },
                crate::library::model::MyTag {
                    id: PEAK.into(),
                    name: "Peak".into(),
                },
            ],
        }];
        let ids: BTreeSet<String> = ["9", PEAK, WARM_UP, "10"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let tagged = named(&catalog, &ids);
        let got: Vec<(&str, &str, &str)> = tagged
            .iter()
            .map(|t| (t.id.as_str(), t.name.as_str(), t.category.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (WARM_UP, "Warm-up", "Situation"),
                (PEAK, "Peak", "Situation"),
                ("10", "", ""),
                ("9", "", ""),
            ]
        );
        assert_eq!(named(&catalog, &BTreeSet::new()), []);
    }

    /// The row check: what upstream's call writes passes, for each
    /// operation; each way of writing otherwise is `failed`, `internal`,
    /// `library_changed: true`.
    #[test]
    fn the_rows_must_be_as_upstreams_call_writes_them() {
        // Peak live (twice), Warm-up once taken off before, another track's
        // row never here.
        let before = vec![
            row("a", PEAK, 1, true, 5),
            row("b", PEAK, 4, true, 6),
            row("c", WARM_UP, 2, false, 7),
            row("d", "700009", 3, true, 8),
        ];
        // Replace with Warm-up: Peak's two rows and 700009's tombstoned, a
        // new Warm-up row.
        let usn = 20;
        // The highest live number of each tag given, any track's, before.
        let tops: BTreeMap<String, Option<i64>> =
            BTreeMap::from([(PEAK.into(), Some(4)), (WARM_UP.into(), Some(2))]);
        let replaced = vec![
            row("a", PEAK, 1, false, usn),
            row("b", PEAK, 4, false, usn),
            row("c", WARM_UP, 2, false, 7),
            row("d", "700009", 3, false, usn),
            row("e", WARM_UP, 3, true, usn),
        ];
        let replace = tags(MyTagOp::Replace, &[WARM_UP, WARM_UP]);
        assert!(check_rows("10001", &replace, &before, &replaced, &tops, 4, usn).is_ok());
        // Add Warm-up: a new row, the rest as they were.
        let mut added = before.clone();
        added.push(row("e", WARM_UP, 3, true, usn));
        let add = tags(MyTagOp::Add, &[WARM_UP, PEAK]);
        assert!(check_rows("10001", &add, &before, &added, &tops, 1, usn).is_ok());
        // Remove Peak: both its rows.
        let removed = vec![
            row("a", PEAK, 1, false, usn),
            row("b", PEAK, 4, false, usn),
            row("c", WARM_UP, 2, false, 7),
            row("d", "700009", 3, true, 8),
        ];
        let remove = tags(MyTagOp::Remove, &[PEAK, WARM_UP]);
        assert!(check_rows("10001", &remove, &before, &removed, &tops, 2, usn).is_ok());
        // Nothing to do: nothing written.
        for edit in [
            tags(MyTagOp::Add, &[]),
            tags(MyTagOp::Add, &[PEAK]),
            tags(MyTagOp::Remove, &[WARM_UP]),
            tags(MyTagOp::Replace, &["700009", PEAK]),
        ] {
            assert!(
                check_rows("10001", &edit, &before, &before, &tops, 0, usn).is_ok(),
                "{edit:?}"
            );
        }

        let fails = |edit: &MyTagEdit, after: &[SongMyTag], rows: usize, says: &str| {
            let Err(Stop::Failed {
                error,
                library_changed,
            }) = check_rows("10001", edit, &before, after, &tops, rows, usn)
            else {
                panic!("taken: {says}");
            };
            assert!(library_changed, "{says}");
            assert_eq!(error.kind, ErrorKind::Internal, "{says}");
            assert!(error.message.contains(says), "{says}: {}", error.message);
        };
        // The set is not what the operation makes.
        fails(&add, &before, 0, "has the My Tags {700002, 700009}, not");
        fails(&replace, &added, 1, "not {700003}");
        // A row gone, a kept row written, a tombstone with another number.
        fails(&add, &added[1..], 1, "lacks its My Tag row a");
        let mut touched = added.clone();
        touched[3].rb_local_usn = Some(usn);
        fails(&add, &touched, 1, "row d (tag 700009) changed");
        let mut renumbered = removed.clone();
        renumbered[0].track_no = Some(9);
        fails(&remove, &renumbered, 2, "row a (tag 700002) not tombstoned");
        let mut old_usn = removed.clone();
        old_usn[1].rb_local_usn = Some(6);
        fails(&remove, &old_usn, 2, "row b (tag 700002) not tombstoned");
        // A new row that is not one, two for one tag, one with another
        // number.
        let mut stray = removed.clone();
        stray.push(row("z", PEAK, 9, true, usn));
        fails(&remove, &stray, 3, "has the My Tags");
        let mut doubled = added.clone();
        doubled.push(row("f", WARM_UP, 3, true, usn));
        fails(&add, &doubled, 2, "not one for each of {700003}");
        let mut other_usn = added.clone();
        other_usn[4].rb_local_usn = Some(usn + 1);
        fails(&add, &other_usn, 1, "new My Tag row e (tag 700003)");
        let mut dead_new = before.clone();
        dead_new.push(row("e", WARM_UP, 3, false, usn));
        fails(&add, &dead_new, 1, "has the My Tags");
        // Upstream's count does not match.
        fails(&add, &added, 2, "wrote 2 My Tag rows of 10001, not the 0");
        fails(&replace, &replaced, 3, "not the 3 it took off and the 1");
    }

    /// The row check, further: a tombstone's `updated_at` must have moved,
    /// and a new row is numbered one past the highest number its tag's
    /// live rows had before the call, any track's (1 for a tag with none).
    #[test]
    fn a_tombstone_is_stamped_and_a_new_row_numbered_past_its_tags_highest() {
        let before = vec![
            row("a", PEAK, 1, true, 5),
            row("b", PEAK, 4, true, 6),
            row("c", WARM_UP, 2, false, 7),
            row("d", "700009", 3, true, 8),
        ];
        let usn = 20;
        let tops: BTreeMap<String, Option<i64>> =
            BTreeMap::from([(PEAK.into(), Some(4)), (WARM_UP.into(), Some(2))]);
        let mut added = before.clone();
        added.push(row("e", WARM_UP, 3, true, usn));
        let add = tags(MyTagOp::Add, &[WARM_UP, PEAK]);
        let removed = vec![
            row("a", PEAK, 1, false, usn),
            row("b", PEAK, 4, false, usn),
            row("c", WARM_UP, 2, false, 7),
            row("d", "700009", 3, true, 8),
        ];
        let remove = tags(MyTagOp::Remove, &[PEAK, WARM_UP]);
        assert!(check_rows("10001", &add, &before, &added, &tops, 1, usn).is_ok());
        assert!(check_rows("10001", &remove, &before, &removed, &tops, 2, usn).is_ok());
        let fails = |edit: &MyTagEdit, after: &[SongMyTag], rows: usize, says: &str| {
            let Err(Stop::Failed {
                error,
                library_changed,
            }) = check_rows("10001", edit, &before, after, &tops, rows, usn)
            else {
                panic!("taken: {says}");
            };
            assert!(library_changed, "{says}");
            assert_eq!(error.kind, ErrorKind::Internal, "{says}");
            assert!(error.message.contains(says), "{says}: {}", error.message);
        };
        // A tombstone whose `updated_at` did not move.
        let mut unstamped = removed.clone();
        unstamped[0].updated_at = before[0].updated_at.clone();
        fails(
            &remove,
            &unstamped,
            2,
            "row a (tag 700002) tombstoned with the updated_at it had",
        );
        let mut no_stamp = removed.clone();
        no_stamp[1].updated_at = None;
        fails(
            &remove,
            &no_stamp,
            2,
            "row b (tag 700002) tombstoned with the updated_at it had",
        );
        // A new row not numbered one past the tag's highest live number.
        for wrong in [Some(2), Some(4), Some(1), None] {
            let mut misnumbered = added.clone();
            misnumbered[4].track_no = wrong;
            fails(
                &add,
                &misnumbered,
                1,
                "new My Tag row e (tag 700003) numbered",
            );
        }
        let mut misnumbered = added.clone();
        misnumbered[4].track_no = Some(9);
        fails(
            &add,
            &misnumbered,
            1,
            "numbered 9, not 3: one past the highest",
        );
        // The highest number was not read, or is not a whole number: the
        // new row's number cannot be checked, which is a failure too.
        for unknown in [
            BTreeMap::new(),
            BTreeMap::from([(WARM_UP.to_string(), None)]),
            BTreeMap::from([(WARM_UP.to_string(), Some(i64::MAX))]),
        ] {
            let Err(Stop::Failed { error, .. }) =
                check_rows("10001", &add, &before, &added, &unknown, 1, usn)
            else {
                panic!("taken: {unknown:?}");
            };
            assert!(
                error.message.contains("numbered 3, not none"),
                "{}",
                error.message
            );
        }
        // A tag with no live row before starts at 1.
        let first = vec![row("n", "700010", 1, true, usn)];
        let firsts = BTreeMap::from([("700010".to_string(), Some(0))]);
        assert!(check_rows(
            "10001",
            &tags(MyTagOp::Add, &["700010"]),
            &[],
            &first,
            &firsts,
            1,
            usn
        )
        .is_ok());
    }

    /// The installed library is refused at step 2, by path or a `./`
    /// spelling of it; nothing changes.
    #[test]
    fn the_installed_library_is_refused() {
        let (_dir, master) = library();
        let before = fs::read(&master).unwrap();
        let folder = master.parent().unwrap().to_path_buf();
        for given in [master.clone(), folder.join(".").join("master.db")] {
            match edit_with(
                &given,
                "10000",
                &tags(MyTagOp::Add, &[PEAK]),
                &granted(),
                std::slice::from_ref(&master),
                &none,
            ) {
                MyTagsOutcome::Refused(r) => {
                    assert_eq!(r.reason, EditRefusalReason::TargetUnsafe, "{}", r.message);
                    assert!(r.message.contains("installed library"), "{}", r.message);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(fs::read(&master).unwrap(), before);
    }

    /// A failure after upstream's call: a companion file the edit did not
    /// expect, then read-backs that do not match what the writer's session
    /// saw (other rows, another catalog, counter or comment, another count
    /// or update number). Each is `failed`, `internal`, with
    /// `library_changed: true`, and the library did change.
    #[test]
    fn a_failure_after_the_call_says_the_library_changed() {
        let (_dir, master) = library();
        let options = granted();
        let edit = tags(MyTagOp::Add, &[PEAK]);
        check_target(&master, &plain()).unwrap();
        let written = write(&master, "10000", &edit, options.passphrase.as_ref()).unwrap();
        assert_eq!(written.rows, 1);
        assert_eq!(
            live_tags(&written.rows_after),
            BTreeSet::from([PEAK.into()])
        );

        let journal = master.with_file_name("master.db-journal");
        fs::write(&journal, b"").unwrap();
        // With the override, the sidecar file left is recorded instead.
        let overridden = EditTrackOptions {
            override_write_checks: true,
            ..granted()
        };
        let (_, _, left) = read_back(&master, "10000", &edit, &overridden, &written).unwrap();
        assert_eq!(left, ["master.db-journal"]);
        let fails = |claimed: &Written, says: &str| {
            let result = read_back(&master, "10000", &edit, &options, claimed).map(|_| ());
            let Err(Stop::Failed {
                error,
                library_changed,
            }) = result
            else {
                panic!("not a failure: {says}: {result:?}");
            };
            assert!(library_changed, "{says}");
            assert_eq!(error.kind, ErrorKind::Internal, "{says}");
            assert!(error.message.contains(says), "{says}: {}", error.message);
        };
        fails(&written, "master.db-journal");
        fs::remove_file(&journal).unwrap();

        let mut other_rows = written.clone();
        other_rows.rows_after[0].track_no = Some(99);
        fails(&other_rows, "other My Tag rows than the edit left");
        let mut other_catalog = written.clone();
        other_catalog.catalog[0].tags.pop();
        fails(&other_catalog, "the My Tag catalog is not the one before");
        let mut more_rows = written.clone();
        more_rows.rows = 2;
        fails(&more_rows, "wrote 2 My Tag rows of 10000");
        let mut other_usn = written.clone();
        other_usn.usn += 1;
        fails(&other_usn, "that is not one upstream adds");
        let mut counter = written.clone();
        counter.counter = Some(written.usn);
        fails(&counter, "not upstream's update number");
        let mut comment = written.clone();
        comment.comment.rb_local_usn = Some("-7".into());
        fails(&comment, "another Commnt, rb_local_usn or updated_at");
        // Nothing written, but rows claimed: the counter moved after all.
        let mut nothing = written.clone();
        nothing.rows_before = nothing.rows_after.clone();
        nothing.rows = 0;
        fails(&nothing, "though the edit wrote nothing");
        // The new row is Peak's first: numbered 1, one past 0.
        assert_eq!(written.tops, BTreeMap::from([(PEAK.into(), Some(0))]));
        let mut other_top = written.clone();
        other_top.tops.insert(PEAK.into(), Some(4));
        fails(&other_top, "numbered 1, not 5");
        // Another track's membership, or another table, claimed to have
        // been otherwise before.
        let mut other_tracks = written.clone();
        other_tracks.other_tracks.rows += 1;
        fails(
            &other_tracks,
            "the other tracks' My Tag rows are not as they were",
        );
        assert!(!written.others.contains_key("djmdSongMyTag"));
        let mut other_table = written.clone();
        other_table.others.get_mut("djmdMyTag").unwrap().rows += 1;
        other_table.others.remove("djmdCue");
        fails(
            &other_table,
            "after the My Tag edit another table moved (its row count or its highest \
             rb_local_usn): djmdCue, djmdMyTag",
        );

        // The edit itself stands: the library did change.
        let copy = LibraryCopy::open(
            &master,
            &LibraryOptions {
                passphrase: Some(FIXTURE_PASSPHRASE.into()),
                ..LibraryOptions::default()
            },
        )
        .unwrap();
        let shown: Vec<String> = copy
            .track("10000")
            .unwrap()
            .my_tags
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(shown, [PEAK]);
        assert!(read_back(&master, "10000", &edit, &options, &written).is_ok());
    }

    /// A membership put on by hand after the edit, behind the writer's
    /// session's back: the rows read directly differ from those the edit
    /// left, so the read-back fails (`failed`, `library_changed: true`).
    #[test]
    fn a_membership_added_behind_the_edit_fails_the_read_back() {
        let (_dir, master) = library();
        let options = granted();
        let edit = tags(MyTagOp::Replace, &[PEAK]);
        check_target(&master, &plain()).unwrap();
        let written = write(&master, "10000", &edit, options.passphrase.as_ref()).unwrap();
        assert!(read_back(&master, "10000", &edit, &options, &written).is_ok());
        fixture_sql(
            &master,
            &format!(
                "INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, \
                 rb_local_deleted, created_at, updated_at) VALUES ('behind', '{WARM_UP}', \
                 '10000', 1, 'behind', 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00');"
            ),
        )
        .unwrap();
        let result = read_back(&master, "10000", &edit, &options, &written).map(|_| ());
        let Err(Stop::Failed {
            error,
            library_changed,
        }) = result
        else {
            panic!("not a failure: {result:?}");
        };
        assert!(library_changed);
        assert!(
            error
                .message
                .contains("other My Tag rows than the edit left"),
            "{}",
            error.message
        );
    }

    /// A membership of another track, or a row of another table, written by
    /// hand after the edit: the read-back fails (`failed`,
    /// `library_changed: true`), each with its own message.
    #[test]
    fn another_tracks_membership_or_another_table_moved_fails_the_read_back() {
        let (_dir, master) = library();
        let options = granted();
        let edit = tags(MyTagOp::Add, &[PEAK]);
        check_target(&master, &plain()).unwrap();
        let written = write(&master, "10000", &edit, options.passphrase.as_ref()).unwrap();
        assert!(read_back(&master, "10000", &edit, &options, &written).is_ok());
        let fails = |says: &str| {
            let result = read_back(&master, "10000", &edit, &options, &written).map(|_| ());
            let Err(Stop::Failed {
                error,
                library_changed,
            }) = result
            else {
                panic!("not a failure: {says}: {result:?}");
            };
            assert!(library_changed, "{says}");
            assert_eq!(error.kind, ErrorKind::Internal, "{says}");
            assert!(error.message.contains(says), "{says}: {}", error.message);
        };
        // A table the call does not write.
        fixture_sql(
            &master,
            "UPDATE djmdArtist SET rb_local_usn = 999999 WHERE ID = \
             (SELECT MIN(ID) FROM djmdArtist);",
        )
        .unwrap();
        fails("another table moved (its row count or its highest rb_local_usn): djmdArtist");
        // Another track's membership (checked before the tables).
        fixture_sql(
            &master,
            &format!(
                "INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, \
                 rb_local_deleted, created_at, updated_at) VALUES ('behind', '{WARM_UP}', \
                 '10001', 1, 'behind', 1, '2026-01-01 00:00:00', '2026-01-01 00:00:00');"
            ),
        )
        .unwrap();
        fails("after the edit of 10000 the other tracks' My Tag rows are not as they were");
    }

    /// The track's details must name the tags its rows hold: a read of them
    /// that passes a tag over is a failure, never "no tags". Upstream's
    /// details read passes over a membership whose `MyTagID` is not text (a
    /// blob, here `700003` as bytes), which the SDK's own read of the rows
    /// gives as `700003`: the read-back fails (`failed`, `library_changed:
    /// true`).
    #[test]
    fn details_that_pass_a_tag_over_fail_the_read_back() {
        let (_dir, master) = library();
        let options = granted();
        let edit = tags(MyTagOp::Add, &[]);
        check_target(&master, &plain()).unwrap();
        let written = write(&master, "10000", &edit, options.passphrase.as_ref()).unwrap();
        assert_eq!(written.rows, 0);
        assert!(read_back(&master, "10000", &edit, &options, &written).is_ok());
        fixture_sql(
            &master,
            "INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, \
             rb_local_deleted, created_at, updated_at) VALUES ('blob', X'373030303033', \
             '10000', 1, 'blob', 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00');",
        )
        .unwrap();
        let copy = LibraryCopy::open(
            &master,
            &LibraryOptions {
                passphrase: Some(FIXTURE_PASSPHRASE.into()),
                ..LibraryOptions::default()
            },
        )
        .unwrap();
        let rows = read::song_my_tags(&copy.db, "10000").unwrap();
        assert_eq!(live_tags(&rows), BTreeSet::from([WARM_UP.to_string()]));
        assert_eq!(copy.track("10000").unwrap().my_tags, []);
        drop(copy);
        let claimed = Written {
            rows_before: rows.clone(),
            rows_after: rows,
            ..written
        };
        let result = read_back(&master, "10000", &edit, &options, &claimed).map(|_| ());
        let Err(Stop::Failed {
            error,
            library_changed,
        }) = result
        else {
            panic!("not a failure: {result:?}");
        };
        assert!(library_changed);
        assert!(
            error
                .message
                .contains("shows the My Tags {} in the track's details, not {700003}"),
            "{}",
            error.message
        );
    }

    /// A process check that panics fails the edit closed, with or without
    /// the override: `failed`, `internal`, `library_changed: false`,
    /// nothing written.
    #[test]
    fn a_panicking_process_check_fails_closed() {
        let (_dir, master) = library();
        let bytes = fs::read(&master).unwrap();
        let panics = || -> Vec<RunningApp> { std::panic::panic_any("boom in the process list") };
        for overriding in [false, true] {
            let options = EditTrackOptions {
                override_write_checks: overriding,
                ..granted()
            };
            let edit = tags(MyTagOp::Add, &[PEAK]);
            match edit_with(&master, "10000", &edit, &options, &[], &panics) {
                MyTagsOutcome::Failed(f) => {
                    assert_eq!(f.error.kind, ErrorKind::Internal);
                    assert!(f.error.message.contains("boom"), "{}", f.error.message);
                    assert!(!f.library_changed);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(fs::read(&master).unwrap(), bytes, "nothing written");
    }
}
