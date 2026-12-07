//! `edit_playlist` (feature `write`): one change to the playlist tree of a
//! library copy (a playlist or folder made, one renamed, one deleted with
//! everything under it) or to a playlist's tracks (added, removed,
//! reordered), through the call upstream's app makes for it, read back.
//!
//! The steps are `docs/library-edits.md` (*Playlists*), numbered as there.
//! The library does not change before step 7, and every refusal is made
//! before it; from step 7 on a failure is `failed` with `library_changed:
//! true`. Upstream's refusals the SDK tells apart (a node or a playlist
//! that is not live, an intelligent playlist, an add's track that is not
//! live) are told by their messages, pinned against upstream's source
//! (`messages_are_upstreams`), and are `refused` only when the same session
//! reads that nothing was written; any other refusal is a failure.
//!
//! The writes are upstream's: `Writer::create_with_undo`,
//! `rename_with_undo`, `delete_playlist_with_undo`, `add_tracks_with_undo`,
//! `remove_tracks_with_undo` and `reorder_with_undo`. What each returns
//! for Undo is read (a delete's rows, an add's new entries) and dropped: no
//! Undo is kept. A create at an index is two upstream transactions (the
//! node, then the move to its place): a failure in the second leaves the
//! node in the copy, last, which the failure names. A rename to the name
//! the node has is not called, as upstream's app does not call it. The SDK
//! writes no SQL of its own.
//!
//! What upstream's crate would write and its app never sends is refused
//! first: a child under a playlist or an intelligent playlist (the crate
//! checks only that the parent exists), a name the app never sends (empty,
//! a control character, white space it trims at either end), tracks added
//! to a folder (the crate checks only that the target is a live node and
//! not an intelligent playlist; remove and reorder do not check its kind).
//! So is what the crate writes wrongly, whoever sends it: a track named
//! twice in one member edit (an add with duplicates allowed writes it
//! twice, a reorder numbers it twice), and a reorder of a playlist that
//! holds a track twice (both entries get one number; upstream's app sends
//! such a reorder on a drag, every track in view). So is
//! a change upstream's call does not survive in a damaged tree: a delete
//! whose walk of the nodes under it would not end (parents that loop), a
//! create at an index whose parents upstream's move cannot walk to the top
//! (a loop, a `ParentID` that is not text, past the 256 rows it walks: it
//! fails after making the node), a rename of a node whose name is not
//! stored as text (upstream reads the old name first, and fails), and a
//! member edit of a playlist whose `Attribute` or entries are not stored as
//! upstream reads them (it fails before it writes).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use rbl_db::write::{Writer, ATTRIBUTE_FOLDER, ATTRIBUTE_PLAYLIST, ROOT};

use super::model::{
    DeletedPlaylist, EditPlaylistOptions, EditedPlaylist, NewPlaylistKind, PlaylistChange,
    PlaylistEdited, PlaylistFailure, PlaylistOp, PlaylistOutcome, PlaylistRefusal,
    PlaylistRefusalReason, PlaylistValue,
};
use super::read::{self, EntryMarks, EntryRow, NodeRow};
use super::target::{self, folder_of, sidecar_names, Checks, READ_ONLY_MESSAGE};
use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::library::apps::apps_running;
use crate::library::copy::LibraryCopy;
use crate::library::model::{LibraryOptions, PlaylistKind, PlaylistNode, RunningApp, WriteChecks};
use crate::library::open::{self, guard};
use crate::library::playlists;
use crate::version::EDIT_SCHEMA_VERSION;

// Upstream's refusal of a parent or a node that is not live
// (`crates/rbl-db/src/write.rs`: `create_node_with`, `move_to` and
// `tombstone_subtree`), the one refusal of upstream's the SDK tells apart:
// this, then the id. Upstream makes it inside its transaction, before it
// writes. Pinned against upstream's source (`messages_are_upstreams`) and
// by behaviour (`tests/edit_upstream_pins.rs`).
/// `no playlist or folder <id>`.
const NO_NODE: &str = "no playlist or folder ";

// Upstream's refusals of a member edit (`add_tracks_allowing` and
// `refuse_if_smart`), each made inside its transaction before it writes.
// Pinned against upstream's source (`messages_are_upstreams`) and by
// behaviour (`tests/edit_upstream_pins.rs`).
/// `no playlist <id>`: an add's target that is not a live node.
const NO_PLAYLIST: &str = "no playlist ";
/// An intelligent playlist as the target of an add, a remove or a reorder.
const SMART: &str = "an intelligent playlist's tracks are its rule; they cannot be edited by hand";
/// `track <id> is no longer in the collection` (a `Conflict`): an add's
/// track that is not live, which refuses the whole add.
const GONE_TRACK: (&str, &str) = ("track ", " is no longer in the collection");

/// Why the edit stopped.
#[derive(Debug)]
enum Stop {
    Refused {
        reason: PlaylistRefusalReason,
        message: String,
    },
    Failed {
        error: ErrorInfo,
        library_changed: bool,
        /// The node a create made, when the copy holds one.
        made: Option<String>,
    },
}

fn refuse(reason: PlaylistRefusalReason, message: impl Into<String>) -> Stop {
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
        made: None,
    }
}

fn fail_library(e: &LibraryError, library_changed: bool) -> Stop {
    Stop::Failed {
        error: e.info(),
        library_changed,
        made: None,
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

/// Makes one change to the playlist tree of the library copy `master_db`
/// (a playlist or folder made, one renamed, one deleted with everything
/// under it) or to a playlist's tracks (added, removed, reordered), through
/// the call upstream's app makes for it, and reads the copy back through a
/// fresh private copy before it answers.
///
/// Ids are the library reads' (`LibraryCopy::playlists`,
/// `LibraryCopy::tracks`). A create's parent
/// must be a live folder (`None` is the top of the tree): a playlist or an
/// intelligent playlist is refused (`wrong_kind`), as upstream's app never
/// puts a node in one, though upstream's crate would. A name is stored as
/// given, but one upstream's app never sends is refused (`invalid_value`):
/// empty, holding a control character, or with white space at either end;
/// a repeated name is taken, as the app takes it. A rename to the name the
/// node has writes nothing (`changed: false`, `rows: 0`), as the app calls
/// nothing for it. A delete takes the node, every node under
/// it and every track entry of each out of the tree, as upstream's app's
/// Delete does; the tracks stay in the collection.
///
/// A member edit's target must be a playlist: a folder (upstream's app
/// takes dropped tracks only on a playlist, though its crate would write
/// them under a folder) or an intelligent playlist is refused
/// (`wrong_kind`). Each track is named once (`invalid_value`). An add
/// takes live tracks only, all or none (`not_found`), as upstream refuses
/// the whole add for one; a track the playlist holds already is passed over
/// unless `allow_duplicates` (named in `already_in_playlist`), and an add
/// with nothing new writes nothing. A remove takes every entry of each
/// track out and then numbers the rest 1 to n; a track not in the playlist
/// is named in `not_in_playlist`, and a remove with nothing found writes
/// nothing, however the playlist is numbered. A reorder puts the tracks
/// named first and the rest after them, numbered 1 to n, and writes every
/// entry, also when the order stays (`changed: false`); a playlist that
/// holds a track twice is refused (`invalid_value`: upstream would give
/// both entries one number). A member edit with no track is `failed`,
/// `invalid_options`, before anything is looked at but the access. There
/// is no Undo: the way back is the copy the caller keeps.
///
/// The target is a copy the caller owns, never the installed library. With
/// `options.access` read-only (the default) the answer is `refused`
/// (`read_only_mode`) before anything is looked at. The write checks refuse
/// a library whose folder holds the database's sidecar files
/// (`not_at_rest`) and any write while rekordbox, its agent or rbxport runs
/// on this machine (`app_running`), unless `options.override_write_checks`
/// is set. Every refusal is made before the library's content changes. A
/// create at an index is two upstream transactions: when the second fails,
/// the outcome is `failed` with `library_changed: true` and names the node
/// made (it is last under its parent). See `docs/library-edits.md`,
/// *Playlists*.
#[must_use]
pub fn edit_playlist(
    master_db: &Path,
    change: &PlaylistChange,
    options: &EditPlaylistOptions,
) -> PlaylistOutcome {
    if options.access == AccessMode::ReadOnly {
        return outcome(
            change,
            Err(refuse(
                PlaylistRefusalReason::ReadOnlyMode,
                READ_ONLY_MESSAGE,
            )),
        );
    }
    if let Some(stop) = no_tracks(change) {
        return outcome(change, Err(stop));
    }
    let installed = match open::detect_installed() {
        Ok(found) => found,
        Err(e) => return outcome(change, Err(fail_library(&e, false))),
    };
    edit_with(master_db, change, options, &installed, &apps_running)
}

/// [`edit_playlist`] past the access check, with the installed library's
/// paths and the process check given (a test names them without touching
/// the environment or the machine's processes).
///
/// Every upstream call is guarded at its step, so a panic there is `failed`
/// with what the step knows of the library. A panic anywhere else is caught
/// here too: `failed`, `internal`, and `library_changed: true`, since where
/// it happened is not known. Nothing unwinds out of `edit_playlist`.
pub(crate) fn edit_with(
    master_db: &Path,
    change: &PlaylistChange,
    options: &EditPlaylistOptions,
    installed: &[PathBuf],
    apps: &dyn Fn() -> Vec<RunningApp>,
) -> PlaylistOutcome {
    let checks = Checks {
        installed,
        apps,
        overriding: options.override_write_checks,
    };
    outcome(change, caught(|| run(master_db, change, options, &checks)))
}

/// Runs an edit; a panic that escaped every step's own guard is `failed`
/// (`internal`) with `library_changed: true`.
fn caught(edit: impl FnOnce() -> Result<PlaylistEdited, Stop>) -> Result<PlaylistEdited, Stop> {
    guard("editing the playlist tree", edit).unwrap_or_else(|e| Err(fail_library(&e, true)))
}

/// The node a change names, as given: a rename's or a delete's id, a
/// create's parent.
fn named(change: &PlaylistChange) -> (Option<String>, Option<String>) {
    match change {
        PlaylistChange::Create { parent, .. } => (None, parent.clone()),
        PlaylistChange::Rename { id, .. }
        | PlaylistChange::Delete { id }
        | PlaylistChange::AddTracks { id, .. }
        | PlaylistChange::RemoveTracks { id, .. }
        | PlaylistChange::Reorder { id, .. } => (Some(id.clone()), None),
    }
}

/// A member edit with no track: nothing to do. `failed`, `invalid_options`,
/// nothing written, as a delete with no ids; `None` for anything else.
fn no_tracks(change: &PlaylistChange) -> Option<Stop> {
    let (tracks, verb) = match change {
        PlaylistChange::AddTracks { tracks, .. } => (tracks, "add"),
        PlaylistChange::RemoveTracks { tracks, .. } => (tracks, "remove"),
        PlaylistChange::Reorder { order, .. } => (order, "reorder"),
        _ => return None,
    };
    tracks.is_empty().then(|| {
        fail(
            ErrorKind::InvalidOptions,
            format!("no tracks: give at least one track to {verb}"),
            false,
        )
    })
}

fn outcome(change: &PlaylistChange, result: Result<PlaylistEdited, Stop>) -> PlaylistOutcome {
    let op = change.op();
    let (id, parent) = named(change);
    match result {
        Ok(edited) => PlaylistOutcome::Edited(edited),
        Err(Stop::Refused { reason, message }) => PlaylistOutcome::Refused(PlaylistRefusal {
            schema_version: EDIT_SCHEMA_VERSION,
            op,
            id,
            parent,
            reason,
            message,
        }),
        Err(Stop::Failed {
            error,
            library_changed,
            made,
        }) => PlaylistOutcome::Failed(PlaylistFailure {
            schema_version: EDIT_SCHEMA_VERSION,
            op,
            id: made.or(id),
            parent,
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
            target::Problem::NotAtRest => PlaylistRefusalReason::NotAtRest,
            target::Problem::Unsafe => PlaylistRefusalReason::TargetUnsafe,
            target::Problem::AppRunning => PlaylistRefusalReason::AppRunning,
            // The process check panicked: fail closed, nothing written.
            target::Problem::CheckFailed => {
                return fail(ErrorKind::Internal, r.message, false);
            }
        };
        refuse(reason, r.message)
    })
}

/// An id in its own decimal spelling, as the library reads address a node
/// (upstream's index keys a node by its id parsed as a number).
fn addressable(id: &str) -> bool {
    id.parse::<u64>().is_ok_and(|n| n.to_string() == id)
}

/// Step 3: the ids and the names, which need no library. An id that is
/// not a number in its own decimal spelling could be written but not read
/// back, so it is refused (`not_found`); a name upstream's app never sends
/// is refused (`invalid_value`, [`check_name`]). Both before upstream's
/// writer opens the copy.
fn check_input(change: &PlaylistChange) -> Result<(), Stop> {
    let (id, what, name) = match change {
        PlaylistChange::Create { parent, name, .. } => (parent.as_ref(), "the parent", Some(name)),
        PlaylistChange::Rename { id, name } => (Some(id), "the playlist or folder", Some(name)),
        PlaylistChange::Delete { id } => (Some(id), "the playlist or folder", None),
        PlaylistChange::AddTracks {
            id,
            tracks,
            allow_duplicates,
        } => {
            let edit = MemberEdit::Add {
                allow_duplicates: *allow_duplicates,
            };
            return check_tracks_input(id, tracks, edit);
        }
        PlaylistChange::RemoveTracks { id, tracks } => {
            return check_tracks_input(id, tracks, MemberEdit::Remove);
        }
        PlaylistChange::Reorder { id, order } => {
            return check_tracks_input(id, order, MemberEdit::Reorder);
        }
    };
    if let Some(id) = id.filter(|id| !addressable(id)) {
        return Err(refuse(
            PlaylistRefusalReason::NotFound,
            format!(
                "{what} `{id}` is not a number: the library reads cannot address such a node, so \
                 the edit could not be read back"
            ),
        ));
    }
    name.map_or(Ok(()), |name| check_name(name))
}

/// What upstream's app trims off a name before it sends it (JavaScript's
/// `String.prototype.trim`: its white space and line terminators): Unicode
/// white space but U+0085, and U+FEFF.
fn trimmed_by_the_app(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// A name upstream's app sends, for a create or a rename: not empty (its
/// rename takes an empty name as a cancel; its creates use fixed names), no
/// control character (C0, NUL to U+001F, and DEL: its name field is one
/// line of text), and nothing its trim takes off at either end. Upstream's
/// crate stores any text; the SDK refuses, `invalid_value`, what the app
/// never sends. A repeated or long name is the app's too, and taken.
fn check_name(name: &str) -> Result<(), Stop> {
    let why = if name.is_empty() {
        "is empty: upstream's app never names a node with nothing (its rename takes an empty name \
         as a cancel)"
    } else if name.chars().any(|c| c <= '\u{1f}' || c == '\u{7f}') {
        "holds a control character: upstream's app never sends one (its name field is one line \
         of text)"
    } else if name.starts_with(trimmed_by_the_app) || name.ends_with(trimmed_by_the_app) {
        "begins or ends with white space, which upstream's app trims off before it sends a name: \
         pass it trimmed"
    } else {
        return Ok(());
    };
    Err(refuse(
        PlaylistRefusalReason::InvalidValue,
        format!("the name {name:?} {why}"),
    ))
}

/// Upstream's `Attribute` for a new node.
fn attribute(kind: NewPlaylistKind) -> i64 {
    match kind {
        NewPlaylistKind::Playlist => ATTRIBUTE_PLAYLIST,
        NewPlaylistKind::Folder => ATTRIBUTE_FOLDER,
    }
}

/// A new node's kind, as the library reads name it.
fn kind_shown(kind: NewPlaylistKind) -> PlaylistKind {
    match kind {
        NewPlaylistKind::Playlist => PlaylistKind::Playlist,
        NewPlaylistKind::Folder => PlaylistKind::Folder,
    }
}

/// A kind in words.
fn kind_named(kind: PlaylistKind) -> &'static str {
    match kind {
        PlaylistKind::Folder => "folder",
        PlaylistKind::Playlist => "playlist",
        PlaylistKind::Smart => "intelligent playlist",
    }
}

/// A member edit, as the writer's session and the read-back take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemberEdit {
    Add { allow_duplicates: bool },
    Remove,
    Reorder,
}

impl MemberEdit {
    /// The operation, as the outcome names it.
    fn op(self) -> PlaylistOp {
        match self {
            Self::Add { .. } => PlaylistOp::AddTracks,
            Self::Remove => PlaylistOp::RemoveTracks,
            Self::Reorder => PlaylistOp::Reorder,
        }
    }

    /// What the step does, in words, for its messages.
    fn doing(self) -> &'static str {
        match self {
            Self::Add { .. } => "adding the tracks to the playlist",
            Self::Remove => "removing the tracks from the playlist",
            Self::Reorder => "reordering the playlist",
        }
    }

    /// What is not done when it is refused.
    fn nothing(self) -> &'static str {
        match self {
            Self::Add { .. } => "nothing is added",
            Self::Remove => "nothing is removed",
            Self::Reorder => "nothing is reordered",
        }
    }
}

/// Up to ten ids, quoted, and how many more.
fn listed<S: AsRef<str>>(ids: &[S]) -> String {
    const SHOWN: usize = 10;
    let mut out: Vec<String> = ids
        .iter()
        .take(SHOWN)
        .map(|id| format!("`{}`", id.as_ref()))
        .collect();
    if ids.len() > SHOWN {
        out.push(format!("and {} more", ids.len() - SHOWN));
    }
    out.join(", ")
}

/// The ids given more than once, each once, in the order of their second
/// mention.
fn repeated(ids: &[String]) -> Vec<&String> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut named: HashSet<&str> = HashSet::new();
    let mut twice: Vec<&String> = Vec::new();
    for id in ids {
        if !seen.insert(id.as_str()) && named.insert(id.as_str()) {
            twice.push(id);
        }
    }
    twice
}

/// Up to ten numbers, as [`listed`] gives ids.
fn listed_numbers(numbers: impl IntoIterator<Item = i64>) -> String {
    let all: Vec<String> = numbers.into_iter().map(|n| n.to_string()).collect();
    listed(&all)
}

/// Step 3 for a member edit, which needs no library: the playlist's id and
/// each track's in their own decimal spelling (`not_found`: the library
/// reads address a node and a track by its id as a number, so the edit
/// could not be read back), and each track named once (`invalid_value`:
/// upstream's crate would add one twice with duplicates allowed and number
/// one twice in a reorder, leaving a gap; the SDK refuses it for what the
/// crate writes, whoever sends it).
fn check_tracks_input(id: &str, tracks: &[String], edit: MemberEdit) -> Result<(), Stop> {
    if !addressable(id) {
        return Err(refuse(
            PlaylistRefusalReason::NotFound,
            format!(
                "the playlist `{id}` is not a number: the library reads cannot address such a \
                 node, so the edit could not be read back"
            ),
        ));
    }
    let odd: Vec<&String> = tracks.iter().filter(|t| !addressable(t)).collect();
    if !odd.is_empty() {
        return Err(refuse(
            PlaylistRefusalReason::NotFound,
            format!(
                "track ids that are not numbers in their own decimal spelling: {} (the library \
                 reads cannot address such a track, so the edit could not be read back); {}",
                listed(&odd),
                edit.nothing()
            ),
        ));
    }
    let twice = repeated(tracks);
    if !twice.is_empty() {
        let why = match edit {
            MemberEdit::Add { .. } => {
                "upstream's crate would add a track named twice twice when duplicates are \
                 allowed, and pass over the second otherwise"
            }
            MemberEdit::Remove => "upstream's crate would look for the second in vain",
            MemberEdit::Reorder => {
                "upstream's crate would number a track named twice twice, leaving a gap in the \
                 numbering"
            }
        };
        return Err(refuse(
            PlaylistRefusalReason::InvalidValue,
            format!(
                "tracks named more than once: {}: name each track once ({why}); {}",
                listed(&twice),
                edit.nothing()
            ),
        ));
    }
    Ok(())
}

/// One live track entry of a playlist: its `ID`, its track (`ContentID`)
/// and its number (`TrackNo`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Live {
    id: String,
    track: String,
    no: i64,
}

/// A playlist's live entries in its order: by `TrackNo`, then by `ID`. A
/// `TrackNo` that is not a whole number (step 5 refuses one; the read-back
/// checks there is none) or a live entry with no track is a failure.
fn live_in_order(
    entries: &BTreeMap<String, EntryRow>,
    library_changed: bool,
) -> Result<Vec<Live>, Stop> {
    let mut live = Vec::new();
    for (id, row) in entries.iter().filter(|(_, row)| row.live) {
        let no = row.track_no.as_deref().and_then(|n| n.parse::<i64>().ok());
        let (Some(no), Some(track)) = (no, row.content_id.clone()) else {
            return Err(fail(
                ErrorKind::Internal,
                format!("the track entry `{id}` reads {row:?}: no track, or no whole TrackNo"),
                library_changed,
            ));
        };
        live.push(Live {
            id: id.clone(),
            track,
            no,
        });
    }
    live.sort_by(|a, b| (a.no, &a.id).cmp(&(b.no, &b.id)));
    Ok(live)
}

/// The tracks of live entries, in order.
fn tracks_of(live: &[Live]) -> Vec<String> {
    live.iter().map(|l| l.track.clone()).collect()
}

/// What the writer's session read before a member edit, and upstream's
/// account of it.
#[derive(Debug, Clone)]
struct MembersDone {
    id: String,
    edit: MemberEdit,
    /// The tracks given (an add's, a remove's), or the order (a reorder's).
    tracks: Vec<String>,
    /// Every entry row of the playlist before, live or not, by `ID`.
    entries: BTreeMap<String, EntryRow>,
    /// The update counter before.
    counter: Option<i64>,
    /// `djmdContent`'s marks before.
    content: EntryMarks,
    /// Upstream's `rows`: an add's new entries, a remove's entries taken
    /// out (not those numbered again), a reorder's entries numbered.
    rows: usize,
    /// Upstream's `usn`: what it set the update counter to, when it wrote.
    usn: i64,
    /// An add's new entries, as upstream's Undo record names them.
    added: Vec<String>,
}

/// Step 5 for a member edit's playlist: a live node the reads show once,
/// a playlist (not a folder, not an intelligent playlist), with its
/// `Attribute` stored as an integer (upstream reads it as one, and fails on
/// anything else, before it writes).
fn member_target(tree: &Tree, id: &str) -> Result<(), Stop> {
    let node = find(tree, id, "the playlist")?;
    match node.kind {
        PlaylistKind::Playlist => {}
        PlaylistKind::Folder => {
            return Err(refuse(
                PlaylistRefusalReason::WrongKind,
                format!(
                    "the playlist `{id}` (`{}`) is a folder: only a playlist holds tracks, and \
                     upstream's app takes tracks only on a playlist, though its crate would \
                     write them under a folder",
                    node.name
                ),
            ))
        }
        PlaylistKind::Smart => {
            return Err(refuse(
                PlaylistRefusalReason::WrongKind,
                format!(
                    "the playlist `{id}` (`{}`) is an intelligent playlist: its tracks are its \
                     rule, and upstream refuses to edit them by hand",
                    node.name
                ),
            ))
        }
    }
    let row = row_of(&tree.rows, id, false)?;
    if row.attribute_type.as_deref() != Some("integer") {
        return Err(refuse(
            PlaylistRefusalReason::InvalidValue,
            format!(
                "the playlist `{id}` stores its Attribute as {}: upstream reads it as a whole \
                 number first and fails on anything else, before it writes",
                row.attribute_type.as_deref().unwrap_or("nothing")
            ),
        ));
    }
    Ok(())
}

/// Steps 5 to 7 for a member edit: the playlist (above), its entries as
/// upstream reads them (else `invalid_value`), an add's tracks live (all or
/// none, `not_found`), a reorder's playlist holding no track twice
/// (`invalid_value`); what the read-back compares; the call. Upstream's
/// refusals after it are looked at in the same session
/// ([`member_failed`]).
fn members_step(
    writer: &mut Writer,
    tree: &Tree,
    marks: &EntryMarks,
    id: &str,
    edit: MemberEdit,
    tracks: &[String],
) -> Result<Done, Stop> {
    member_target(tree, id)?;
    let lib = writer.library();
    let malformed = read::malformed_entries(lib, id).map_err(|e| fail_library(&e, false))?;
    if !malformed.is_empty() {
        return Err(refuse(
            PlaylistRefusalReason::InvalidValue,
            format!(
                "the playlist `{id}` holds track entries upstream cannot read: {} (upstream \
                 reads an entry's ID and ContentID as text and its TrackNo as a whole number, \
                 and fails on anything else, before it writes); {}: repair the playlist first",
                listed(&malformed),
                edit.nothing()
            ),
        ));
    }
    let entries = read::entry_rows(lib, id).map_err(|e| fail_library(&e, false))?;
    let live = live_in_order(&entries, false)?;
    match edit {
        MemberEdit::Add { .. } => {
            let mut gone = Vec::new();
            for track in tracks {
                let what = "looking the track up";
                let found = guard(what, || writer.has_track(track))
                    .map_err(|e| fail_library(&e, false))?
                    .map_err(|e| fail_db(what, &e, false))?;
                if !found {
                    gone.push(track.as_str());
                }
            }
            if !gone.is_empty() {
                return Err(refuse(
                    PlaylistRefusalReason::NotFound,
                    format!(
                        "tracks that are not live in the collection: {} (upstream refuses the \
                         whole add for one); nothing is added",
                        listed(&gone)
                    ),
                ));
            }
        }
        MemberEdit::Reorder => {
            let doubled = repeated(&tracks_of(&live))
                .into_iter()
                .cloned()
                .collect::<Vec<_>>();
            if !doubled.is_empty() {
                return Err(refuse(
                    PlaylistRefusalReason::InvalidValue,
                    format!(
                        "the playlist `{id}` holds tracks more than once: {} (upstream's reorder \
                         numbers a track's entries by the track, so they would share one \
                         number); nothing is reordered",
                        listed(&doubled)
                    ),
                ));
            }
        }
        MemberEdit::Remove => {}
    }
    // Step 6.
    let lib = writer.library();
    let counter = read::update_counter(lib).map_err(|e| fail_library(&e, false))?;
    let content = read::content_marks(lib).map_err(|e| fail_library(&e, false))?;

    // Step 7. From here on the library may have changed.
    let what = edit.doing();
    let called = guard(what, || match edit {
        MemberEdit::Add { allow_duplicates } => writer
            .add_tracks_with_undo(id, tracks, allow_duplicates)
            .map(|(changed, addition)| (changed, addition.added().to_vec())),
        MemberEdit::Remove => writer
            .remove_tracks_with_undo(id, tracks)
            .map(|(changed, _removal)| (changed, Vec::new())),
        MemberEdit::Reorder => writer
            .reorder_with_undo(id, tracks)
            .map(|(changed, _reorder)| (changed, Vec::new())),
    })
    .map_err(|e| fail_library(&e, true))?;
    let (changed, added) = called.map_err(|e| {
        member_failed(
            writer.library(),
            &e,
            what,
            id,
            tracks,
            &Before {
                entries: &entries,
                marks,
                counter,
            },
        )
    })?;
    Ok(Done::Members(MembersDone {
        id: id.to_string(),
        edit,
        tracks: tracks.to_vec(),
        entries,
        counter,
        content,
        rows: changed.rows,
        usn: changed.usn,
        added,
    }))
}

/// What a member edit's failure look compares: the playlist's entry rows,
/// every entry's marks and the update counter, as step 5 and 6 read them.
struct Before<'b> {
    entries: &'b BTreeMap<String, EntryRow>,
    marks: &'b EntryMarks,
    counter: Option<i64>,
}

/// Upstream's refusal a member edit's error is, when the SDK tells it
/// apart: an intelligent playlist (`wrong_kind`); an add's target that is
/// not a live node, or one of its tracks no longer live (`not_found`). The
/// messages are pinned; the id must be the very one given.
fn member_refusal(
    e: &rbl_db::DbError,
    id: &str,
    tracks: &[String],
) -> Option<(PlaylistRefusalReason, String)> {
    match e {
        rbl_db::DbError::WriteRefused(m) if m == SMART => {
            Some((PlaylistRefusalReason::WrongKind, m.clone()))
        }
        rbl_db::DbError::WriteRefused(m) if m.strip_prefix(NO_PLAYLIST) == Some(id) => {
            Some((PlaylistRefusalReason::NotFound, m.clone()))
        }
        rbl_db::DbError::Conflict(m)
            if m.strip_prefix(GONE_TRACK.0)
                .and_then(|rest| rest.strip_suffix(GONE_TRACK.1))
                .is_some_and(|track| tracks.iter().any(|t| t == track)) =>
        {
            Some((PlaylistRefusalReason::NotFound, m.clone()))
        }
        _ => None,
    }
}

/// A member edit whose upstream call failed: the same session reads again
/// what the call could have written (the playlist's entry rows, every
/// entry's marks, the update counter). Upstream's refusal it tells apart
/// ([`member_refusal`]) is `refused` only when all of them read as before:
/// nothing was written. Anything else is `failed`, `library_changed: true`.
fn member_failed(
    lib: &rbl_db::Library,
    e: &rbl_db::DbError,
    what: &str,
    id: &str,
    tracks: &[String],
    before: &Before<'_>,
) -> Stop {
    let unchanged = guard("looking at what the call left", || {
        Ok::<bool, LibraryError>(
            read::entry_marks(lib)? == *before.marks
                && read::update_counter(lib)? == before.counter
                && read::entry_rows(lib, id)? == *before.entries,
        )
    })
    .and_then(|read| read);
    let note = match (member_refusal(e, id, tracks), unchanged) {
        (Some((reason, message)), Ok(true)) => return refuse(reason, message),
        (_, Ok(true)) => return failed_call(what, e),
        (_, Ok(false)) => "the copy's track entries or update counter changed".to_string(),
        (_, Err(read)) => format!("whether the copy changed is not known ({read})"),
    };
    let base = match e {
        rbl_db::DbError::WriteRefused(message) => format!("{what}: upstream refused: {message}"),
        e => format!("{what}: {e}"),
    };
    fail(ErrorKind::Internal, format!("{base}; {note}"), true)
}

/// The tree as the writer's session or the reopened copy holds it: every
/// row, and the tree the library reads show of it.
#[derive(Debug, Clone)]
struct Tree {
    rows: BTreeMap<String, NodeRow>,
    outline: Vec<PlaylistNode>,
}

impl Tree {
    fn read(lib: &rbl_db::Library, library_changed: bool) -> Result<Self, Stop> {
        Ok(Self {
            rows: read::tree_rows(lib).map_err(|e| fail_library(&e, library_changed))?,
            outline: read::outline(lib).map_err(|e| fail_library(&e, library_changed))?,
        })
    }

    fn live(&self, id: &str) -> Option<&NodeRow> {
        self.rows.get(id).filter(|row| row.live)
    }

    /// The one node of the outline with this id; `None` for none or two.
    fn shown(&self, id: &str) -> Option<&PlaylistNode> {
        let mut found = self.outline.iter().filter(|node| node.id == id);
        match (found.next(), found.next()) {
            (Some(node), None) => Some(node),
            _ => None,
        }
    }
}

/// The row `id` of a tree's rows; a missing one is a failure (`library_changed`
/// as the step knows it), never a panic.
fn row_of<'r>(
    rows: &'r BTreeMap<String, NodeRow>,
    id: &str,
    library_changed: bool,
) -> Result<&'r NodeRow, Stop> {
    rows.get(id).ok_or_else(|| {
        fail(
            ErrorKind::Internal,
            format!("djmdPlaylist has no row `{id}`"),
            library_changed,
        )
    })
}

/// How far upstream's move to an index walks up from the parent
/// (`is_descendant`): 256 steps, one row each, the last only to find
/// upstream's `root` or an id no row has. A parent with 256 rows or more
/// from it up (it included) makes the move fail, after the create has made
/// its node. Pinned by behaviour (`tests/edit_upstream_pins.rs`).
const UPSTREAM_WALK: usize = 256;

/// Why upstream's move cannot walk a node's parents to the top.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Damage {
    /// The walk comes back to a node it went through (the walk given).
    Loop(Vec<String>),
    /// The walk reaches a row whose `ParentID` is not text (NULL, a blob),
    /// which upstream reads as text and fails on (the walk given).
    NotText(Vec<String>),
    /// [`UPSTREAM_WALK`] rows or more from the parent up.
    TooDeep,
}

/// The parents of `id` as upstream's move to an index walks them
/// (`is_descendant`): through every row, live or not, by `ParentID`, until
/// upstream's `root` or an id no row has. Upstream's walk fails on a loop,
/// on a `ParentID` that is not text, and past [`UPSTREAM_WALK`] rows, each
/// after the create has made its node.
fn upward(rows: &BTreeMap<String, NodeRow>, id: &str) -> Result<Vec<String>, Damage> {
    let mut seen = vec![id.to_string()];
    let mut at = id;
    let mut walked = 0;
    while at != ROOT {
        let Some(row) = rows.get(at) else {
            break;
        };
        walked += 1;
        if walked >= UPSTREAM_WALK {
            return Err(Damage::TooDeep);
        }
        let (Some("text"), Some(parent)) = (row.parent_type.as_deref(), row.parent.as_deref())
        else {
            return Err(Damage::NotText(seen));
        };
        let looped = seen.iter().any(|s| s == parent);
        seen.push(parent.to_string());
        if looped {
            return Err(Damage::Loop(seen));
        }
        at = parent;
    }
    Ok(seen)
}

/// Step 5 for a node a change names: a live node of the tree that the
/// library reads show once (else the edit could not be read back). `what`
/// names its role.
fn find<'t>(tree: &'t Tree, id: &str, what: &str) -> Result<&'t PlaylistNode, Stop> {
    if tree.live(id).is_none() {
        return Err(refuse(
            PlaylistRefusalReason::NotFound,
            format!("{what} `{id}` is not a live playlist or folder: no live node has that id"),
        ));
    }
    tree.shown(id).ok_or_else(|| {
        refuse(
            PlaylistRefusalReason::NotFound,
            format!(
                "{what} `{id}` is not one node of the tree the library reads show (its parents \
                 do not lead to the top), so the edit could not be read back"
            ),
        )
    })
}

/// Step 5 for a delete: the node and every live node under it (upstream's
/// walk: the live rows whose `ParentID` is one of them), each once, in the
/// order of the tree as the library reads show it, the node first.
fn subtree(tree: &Tree, id: &str) -> Result<Vec<String>, Stop> {
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for (child, row) in &tree.rows {
        if let (true, Some(parent)) = (row.live, row.parent.as_deref()) {
            children.entry(parent).or_default().push(child.as_str());
        }
    }
    let mut found: HashSet<&str> = HashSet::from([id]);
    let mut frontier = vec![id];
    while let Some(at) = frontier.pop() {
        for &child in children.get(at).map(Vec::as_slice).unwrap_or_default() {
            if !found.insert(child) {
                return Err(refuse(
                    PlaylistRefusalReason::InvalidValue,
                    format!(
                        "the playlist tree loops under `{id}`: `{child}` is under it again (its \
                         parents come back instead of reaching the top); upstream's delete walks \
                         what is under it and would never end, so nothing is written: repair \
                         the tree first"
                    ),
                ));
            }
            frontier.push(child);
        }
    }
    let ordered: Vec<String> = tree
        .outline
        .iter()
        .filter(|node| found.contains(node.id.as_str()))
        .map(|node| node.id.clone())
        .collect();
    let distinct: BTreeSet<&str> = ordered.iter().map(String::as_str).collect();
    if ordered.len() != found.len() || distinct.len() != found.len() {
        return Err(refuse(
            PlaylistRefusalReason::NotFound,
            format!(
                "the library reads do not show every node under `{id}` once, so the delete \
                 could not be read back"
            ),
        ));
    }
    Ok(ordered)
}

/// A node as an outcome gives it.
fn edited_playlist(node: &PlaylistNode) -> EditedPlaylist {
    EditedPlaylist {
        id: node.id.clone(),
        name: node.name.clone(),
        kind: node.kind,
        path: node.path.clone(),
    }
}

/// What the call did, per change, as the writer's session saw it.
#[derive(Debug, Clone)]
enum Done {
    Created {
        /// The node made, as upstream returned it.
        id: String,
        /// The parent as upstream takes it: the id, or `root`.
        parent: String,
        /// The parent's live children before, in upstream's order.
        siblings: Vec<String>,
        name: String,
        kind: NewPlaylistKind,
        index: Option<usize>,
    },
    Renamed {
        id: String,
        before: String,
        name: String,
        /// Upstream's count of the rows it changed; 0 when not called.
        rows: usize,
        /// Whether upstream's rename was called: not for the name the node
        /// has.
        called: bool,
    },
    Deleted {
        id: String,
        /// The node and every node under it, in the tree's order.
        nodes: Vec<String>,
        /// The live entry rows of each, before, by entry id.
        entries: BTreeMap<String, BTreeMap<String, EntryRow>>,
        /// Upstream's count of the rows it changed, and the rows it says it
        /// tombstoned (its `PlaylistDeletion`).
        rows: usize,
        upstream_nodes: Vec<String>,
        upstream_entries: Vec<String>,
    },
    /// An add, a remove or a reorder of a playlist's tracks.
    Members(MembersDone),
}

/// What the writer's session read around upstream's call.
#[derive(Debug, Clone)]
struct Written {
    /// The tree before the call.
    tree: Tree,
    /// The track entries before.
    marks: EntryMarks,
    /// The live track count before.
    live_tracks: u32,
    done: Done,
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
        // Upstream's location needs one; a playlist edit never writes it.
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

/// Whether upstream's refusal `message` is its refusal of `id` as not a
/// live node: the pinned message, for exactly that id.
fn refuses_the_node(message: &str, id: &str) -> bool {
    message.strip_prefix(NO_NODE) == Some(id)
}

/// Whether a create's error is upstream's refusal of the parent with
/// nothing written: the pinned message, for exactly that parent, and no row
/// in the whole `djmdPlaylist` table that was not there before, live or not
/// (`made`, read in the same session; `None` when it could not be read).
/// Upstream refuses inside its first transaction, before it writes; a row
/// made and then tombstoned meanwhile (another program deleting the parent
/// between the two transactions) is still a write. Gives upstream's message.
fn refused_with_nothing_written(
    e: &rbl_db::DbError,
    parent: &str,
    made: Option<&[String]>,
) -> Option<String> {
    match (e, made) {
        (rbl_db::DbError::WriteRefused(message), Some([])) if refuses_the_node(message, parent) => {
            Some(message.clone())
        }
        _ => None,
    }
}

/// A row a failed create made, in words, for the failure's message.
fn made_in_words(
    id: &str,
    row: &NodeRow,
    parent: &str,
    shown: &str,
    index: Option<usize>,
) -> String {
    let under = row.live && row.parent.as_deref() == Some(parent);
    match (under, index) {
        (true, Some(index)) => format!(
            "the new node `{id}`, last under {shown}, not at index {index}: upstream made it, \
             then failed to move it there (the create is partial)"
        ),
        (true, None) => format!("the new node `{id}` under {shown}"),
        (false, _) => format!(
            "a row `{id}` the create made, not live under {shown}: the tree changed meanwhile \
             (the create is partial)"
        ),
    }
}

/// Step 7 for a create. When upstream's call fails, or panics, the same
/// session looks at what it left ([`create_failed`]).
fn create(
    writer: &mut Writer,
    name: &str,
    parent: &str,
    kind: NewPlaylistKind,
    index: Option<usize>,
    before: &BTreeMap<String, NodeRow>,
) -> Result<String, Stop> {
    let what = format!("creating the {}", kind_named(kind_shown(kind)));
    let failure = match guard(&what, || {
        writer.create_with_undo(name, parent, attribute(kind), index)
    }) {
        Ok(Ok((id, _creation))) => return Ok(id),
        Ok(Err(e)) => Ok(e),
        Err(panicked) => Err(panicked),
    };
    Err(create_failed(
        writer.library(),
        &failure,
        &what,
        parent,
        index,
        before,
    ))
}

/// What a create that failed (upstream's error, or a panic in its call)
/// left, read in the same session: the whole `djmdPlaylist` table again,
/// compared with step 5's (every row, live or not). A row that was not
/// there is one the create made (its first transaction committed, its move
/// to the index did not): the failure names it (`library_changed: true`).
/// Upstream's refusal of the parent is `not_found` only when no such row is
/// found ([`refused_with_nothing_written`]).
fn create_failed(
    lib: &rbl_db::Library,
    failure: &Result<rbl_db::DbError, LibraryError>,
    what: &str,
    parent: &str,
    index: Option<usize>,
    before: &BTreeMap<String, NodeRow>,
) -> Stop {
    let now = guard("looking for the node the create made", || {
        read::tree_rows(lib)
    })
    .and_then(|read| read);
    let made: Option<Vec<(&String, &NodeRow)>> = now.as_ref().ok().map(|rows| {
        rows.iter()
            .filter(|(id, _)| !before.contains_key(*id))
            .collect()
    });
    let made_ids: Option<Vec<String>> = made
        .as_ref()
        .map(|rows| rows.iter().map(|(id, _)| (*id).clone()).collect());
    if let Ok(e) = failure {
        if let Some(message) = refused_with_nothing_written(e, parent, made_ids.as_deref()) {
            return refuse(PlaylistRefusalReason::NotFound, message);
        }
    }
    let base = match failure {
        Ok(rbl_db::DbError::WriteRefused(message)) => {
            format!("{what}: upstream refused: {message}")
        }
        Ok(e) => format!("{what}: {e}"),
        Err(panicked) => panicked.info().message,
    };
    let shown = if parent == ROOT {
        "the top of the tree".to_string()
    } else {
        format!("`{parent}`")
    };
    let message = match (&now, &made) {
        (Err(read), _) => {
            format!("{base}; whether the copy holds a new node is not known ({read})")
        }
        (Ok(_), Some(rows)) if !rows.is_empty() => {
            let said: Vec<String> = rows
                .iter()
                .map(|(id, row)| made_in_words(id, row, parent, &shown, index))
                .collect();
            format!("{base}; the copy holds {}", said.join(", and "))
        }
        (Ok(_), _) => format!("{base}; the copy holds no new node under {shown}"),
    };
    let named = made.as_ref().and_then(|rows| {
        rows.iter()
            .find(|(_, row)| row.live && row.parent.as_deref() == Some(parent))
            .or_else(|| rows.first())
            .map(|(id, _)| (*id).clone())
    });
    let error_kind = match failure {
        Ok(rbl_db::DbError::Io(io)) if io.kind() == io::ErrorKind::NotFound => ErrorKind::NotFound,
        Ok(rbl_db::DbError::Io(_) | rbl_db::DbError::Open(_)) => ErrorKind::Unreadable,
        _ => ErrorKind::Internal,
    };
    Stop::Failed {
        error: ErrorInfo {
            kind: error_kind,
            message,
        },
        library_changed: true,
        made: named,
    }
}

/// Any other upstream error at step 7: `failed`, `library_changed: true`.
fn failed_call(what: &str, e: &rbl_db::DbError) -> Stop {
    match e {
        rbl_db::DbError::WriteRefused(message) => fail(
            ErrorKind::Internal,
            format!("{what}: upstream refused: {message}"),
            true,
        ),
        e => fail_db(what, e, true),
    }
}

/// Steps 5 to 7 for a create: the parent a live folder the reads show (none
/// is the top of the tree) and, for an index, whose parents upstream's move
/// can walk to the top; its children before; the call.
fn create_step(
    writer: &mut Writer,
    tree: &Tree,
    name: &str,
    parent: Option<&str>,
    kind: NewPlaylistKind,
    index: Option<usize>,
) -> Result<Done, Stop> {
    if let Some(parent) = parent {
        let node = find(tree, parent, "the parent")?;
        if node.kind != PlaylistKind::Folder {
            let article = if node.kind == PlaylistKind::Smart {
                "an"
            } else {
                "a"
            };
            return Err(refuse(
                PlaylistRefusalReason::WrongKind,
                format!(
                    "the parent `{parent}` (`{}`) is {article} {}, not a folder: only a folder \
                     holds playlists and folders, and upstream's app never puts a node in \
                     anything else, though its crate would",
                    node.name,
                    kind_named(node.kind)
                ),
            ));
        }
    }
    if let (Some(parent), Some(_)) = (parent, index) {
        if let Err(damage) = upward(&tree.rows, parent) {
            let why = match damage {
                Damage::Loop(walk) => format!(
                    "its parents ({}) come back instead of reaching the top",
                    walk.join(" -> ")
                ),
                Damage::NotText(walk) => format!(
                    "its parents ({}) reach a row whose ParentID is not text (NULL or a blob)",
                    walk.join(" -> ")
                ),
                Damage::TooDeep => format!(
                    "it and the rows above it number {UPSTREAM_WALK} or more, past what \
                     upstream's move walks"
                ),
            };
            return Err(refuse(
                PlaylistRefusalReason::InvalidValue,
                format!(
                    "the playlist tree is damaged above the parent `{parent}`: {why}; upstream's \
                     move to an index walks them and fails after making the node, so nothing is \
                     written: repair the tree, or make the node last (no index)"
                ),
            ));
        }
    }
    let parent = parent.unwrap_or(ROOT);
    // Step 6.
    let siblings =
        read::children_of(writer.library(), parent).map_err(|e| fail_library(&e, false))?;
    // Step 7. From here on the library may have changed.
    let id = create(writer, name, parent, kind, index, &tree.rows)?;
    Ok(Done::Created {
        id,
        parent: parent.to_string(),
        siblings,
        name: name.to_string(),
        kind,
        index,
    })
}

/// Steps 5 to 7 for a rename: the node live and shown by the reads, its
/// name stored as text (upstream reads the name it replaces as text first),
/// the call. A node that already has the name is not written: upstream's
/// app does not call for an unchanged name (its rename field takes it as a
/// cancel), though upstream's crate would write the row.
fn rename_step(writer: &mut Writer, tree: &Tree, id: &str, name: &str) -> Result<Done, Stop> {
    find(tree, id, "the playlist or folder")?;
    // Step 6.
    let row = row_of(&tree.rows, id, false)?;
    let before = match (row.name_type.as_deref(), row.name.clone()) {
        (Some("text"), Some(before)) => before,
        (stored, _) => {
            return Err(refuse(
                PlaylistRefusalReason::InvalidValue,
                format!(
                    "the playlist or folder `{id}` stores its name as {}: upstream's rename \
                     reads the name it replaces as text first and fails on anything else, \
                     before it writes",
                    stored.unwrap_or("nothing")
                ),
            ))
        }
    };
    if before == name {
        return Ok(Done::Renamed {
            id: id.to_string(),
            before,
            name: name.to_string(),
            rows: 0,
            called: false,
        });
    }
    // Step 7. From here on the library may have changed.
    let what = "renaming the playlist or folder";
    let (changed, _rename) = guard(what, || writer.rename_with_undo(id, name))
        .map_err(|e| fail_library(&e, true))?
        .map_err(|e| failed_call(what, &e))?;
    Ok(Done::Renamed {
        id: id.to_string(),
        before,
        name: name.to_string(),
        rows: changed.rows,
        called: true,
    })
}

/// Steps 5 to 7 for a delete: the node live and shown by the reads, the
/// nodes under it (a walk that would not end is refused) and the live track
/// entries of each, the call.
/// Upstream's refusal of a node that is not live is made inside its
/// transaction before it writes: `not_found`, nothing written.
fn delete_step(writer: &mut Writer, tree: &Tree, id: &str) -> Result<Done, Stop> {
    find(tree, id, "the playlist or folder")?;
    let nodes = subtree(tree, id)?;
    // Step 6: the live entry rows of each, as stored.
    let mut entries = BTreeMap::new();
    for node in &nodes {
        let mut live =
            read::entry_rows(writer.library(), node).map_err(|e| fail_library(&e, false))?;
        live.retain(|_, row| row.live);
        entries.insert(node.clone(), live);
    }
    // Step 7. From here on the library may have changed.
    let what = "deleting the playlist or folder";
    let (changed, deletion) = guard(what, || writer.delete_playlist_with_undo(id))
        .map_err(|e| fail_library(&e, true))?
        .map_err(|e| match e {
            rbl_db::DbError::WriteRefused(message) if refuses_the_node(&message, id) => {
                refuse(PlaylistRefusalReason::NotFound, message)
            }
            e => failed_call(what, &e),
        })?;
    Ok(Done::Deleted {
        id: id.to_string(),
        nodes,
        entries,
        rows: changed.rows,
        upstream_nodes: deletion.playlist_ids,
        upstream_entries: deletion.membership_ids,
    })
}

/// Steps 4 to 8: everything that writes, and what the writer's session
/// reads around it. The ids are addressable (step 3).
fn write(
    master_db: &Path,
    change: &PlaylistChange,
    passphrase: Option<&String>,
) -> Result<Written, Stop> {
    // Step 4.
    let mut writer = open_writer(master_db, passphrase)?;

    // Step 5: the tree, the live track count and the track entries'
    // marks, then each change's own.
    let tree = Tree::read(writer.library(), false)?;
    let what = "counting the tracks";
    let live_tracks = guard(what, || writer.library().live_track_count())
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?;
    let marks = read::entry_marks(writer.library()).map_err(|e| fail_library(&e, false))?;

    let done = match change {
        PlaylistChange::Create {
            name,
            parent,
            kind,
            index,
        } => create_step(&mut writer, &tree, name, parent.as_deref(), *kind, *index)?,
        PlaylistChange::Rename { id, name } => rename_step(&mut writer, &tree, id, name)?,
        PlaylistChange::Delete { id } => delete_step(&mut writer, &tree, id)?,
        PlaylistChange::AddTracks {
            id,
            tracks,
            allow_duplicates,
        } => {
            let edit = MemberEdit::Add {
                allow_duplicates: *allow_duplicates,
            };
            members_step(&mut writer, &tree, &marks, id, edit, tracks)?
        }
        PlaylistChange::RemoveTracks { id, tracks } => {
            members_step(&mut writer, &tree, &marks, id, MemberEdit::Remove, tracks)?
        }
        PlaylistChange::Reorder { id, order } => {
            members_step(&mut writer, &tree, &marks, id, MemberEdit::Reorder, order)?
        }
    };

    // Step 8 (its check is the read-back's first).
    drop(writer);
    Ok(Written {
        tree,
        marks,
        live_tracks,
        done,
    })
}

/// An `rb_local_usn` moved on: a number, above the one before (or where
/// there was none).
fn usn_moved(before: Option<&str>, after: Option<&str>) -> bool {
    let usn = |usn: Option<&str>| usn?.trim().parse::<i64>().ok();
    match (usn(before), usn(after)) {
        (Some(was), Some(is)) => is > was,
        (None, Some(_)) => true,
        _ => false,
    }
}

/// A tree row written: its `rb_local_usn` moved on.
fn rewritten(before: &NodeRow, after: &NodeRow) -> bool {
    usn_moved(before.usn.as_deref(), after.usn.as_deref())
}

/// A track entry tombstoned as upstream's delete does it: no longer live,
/// its `rb_local_usn` moved on, and nothing else changed but
/// `rb_local_deleted` and `updated_at`.
fn entry_tombstoned(before: &EntryRow, after: &EntryRow) -> bool {
    let mut want = before.clone();
    want.live = after.live;
    want.deleted.clone_from(&after.deleted);
    want.usn.clone_from(&after.usn);
    want.updated_at.clone_from(&after.updated_at);
    !after.live && usn_moved(before.usn.as_deref(), after.usn.as_deref()) && &want == after
}

/// A row as it was but for its bookkeeping (`rb_local_usn`, `updated_at`)
/// and the parts `same` lets differ.
fn alike_but(before: &NodeRow, after: &NodeRow, same: impl Fn(&mut NodeRow, &NodeRow)) -> bool {
    let mut want = before.clone();
    same(&mut want, after);
    want.usn.clone_from(&after.usn);
    want.updated_at.clone_from(&after.updated_at);
    &want == after
}

/// A tree's shape: each node's id, parent, name, kind and path.
type Shape = Vec<(String, Option<String>, String, &'static str, Vec<String>)>;

/// The tree's shape as the library reads show it, sorted, without positions
/// (checked on the rows) and member counts (an outline has none).
fn shape(outline: &[PlaylistNode]) -> Shape {
    let mut out: Shape = outline
        .iter()
        .map(|n| {
            (
                n.id.clone(),
                n.parent_id.clone(),
                n.name.clone(),
                kind_named(n.kind),
                n.path.clone(),
            )
        })
        .collect();
    out.sort();
    out
}

/// What the read-back read from the reopened copy.
struct After {
    copy: LibraryCopy,
    tree: Tree,
    marks: EntryMarks,
}

/// Every row the change must leave as it was is as it was, and no row came
/// or went but `made`.
fn others_unchanged(
    before: &BTreeMap<String, NodeRow>,
    after: &BTreeMap<String, NodeRow>,
    touched: &HashSet<&str>,
    made: Option<&str>,
) -> Result<(), Stop> {
    let gone: Vec<&String> = before
        .keys()
        .filter(|id| !after.contains_key(*id))
        .collect();
    let new: Vec<&String> = after
        .keys()
        .filter(|id| !before.contains_key(*id) && Some(id.as_str()) != made)
        .collect();
    if !gone.is_empty() || !new.is_empty() {
        return Err(broken(format!(
            "after the edit djmdPlaylist lost {gone:?} and gained {new:?}"
        )));
    }
    for (id, row) in before {
        if !touched.contains(id.as_str()) && after.get(id) != Some(row) {
            return Err(broken(format!(
                "after the edit the playlist tree's row `{id}` changed, though the edit does not \
                 touch it"
            )));
        }
    }
    Ok(())
}

/// The track entries as they were: their counts and highest USN, and none
/// written since (each row upstream writes gets a USN above every one in
/// use).
fn entries_unchanged(written: &Written, after: &After) -> Result<(), Stop> {
    if after.marks != written.marks {
        return Err(broken(format!(
            "after the edit djmdSongPlaylist reads {:?}, not {:?}: a track entry changed",
            after.marks, written.marks
        )));
    }
    let changed = read::entries_written_since(&after.copy.db, written.marks.top_usn)
        .map_err(|e| fail_library(&e, true))?;
    if !changed.is_empty() {
        return Err(broken(format!(
            "after the edit the track entries {} were written",
            changed.join(", ")
        )));
    }
    Ok(())
}

/// The created node's read-back: one row more, as asked, at its place
/// among its parent's children (the others in their order, numbered 0 to n
/// when an index was given, else as they were); every other row as it was;
/// the reads show the tree before with the node added. Gives the node, its
/// index and the rows written.
#[allow(clippy::too_many_arguments)]
fn created_read_back(
    written: &Written,
    after: &After,
    id: &str,
    parent: &str,
    siblings: &[String],
    name: &str,
    kind: NewPlaylistKind,
    index: Option<usize>,
) -> Result<(EditedPlaylist, usize, usize), Stop> {
    let Some(row) = after.tree.rows.get(id) else {
        return Err(broken(format!(
            "after the create the new node `{id}` is not in djmdPlaylist"
        )));
    };
    let want_attribute = attribute(kind).to_string();
    if !row.live
        || row.name.as_deref() != Some(name)
        || row.parent.as_deref() != Some(parent)
        || row.attribute.as_deref() != Some(want_attribute.as_str())
        || row.image_path.is_some()
        || row.smart_list.is_some()
    {
        return Err(broken(format!(
            "after the create the new node `{id}` reads {row:?}, not a live {} named `{name}` \
             under `{parent}`",
            kind_named(kind_shown(kind))
        )));
    }
    let at = index.map_or(siblings.len(), |i| i.min(siblings.len()));
    let mut want = siblings.to_vec();
    want.insert(at, id.to_string());
    let children = read::children_of(&after.copy.db, parent).map_err(|e| fail_library(&e, true))?;
    if children != want {
        return Err(broken(format!(
            "after the create `{parent}` holds {children:?}, not {want:?}"
        )));
    }
    let mut touched: HashSet<&str> = HashSet::new();
    if index.is_some() {
        // Upstream's move numbers every child 0 to n, each row written.
        for (seq, child) in children.iter().enumerate() {
            let now = row_of(&after.tree.rows, child, true)?;
            if now.seq.as_deref() != Some(seq.to_string().as_str()) {
                return Err(broken(format!(
                    "after the create `{child}` has Seq {:?}, not {seq}",
                    now.seq
                )));
            }
        }
        for sibling in siblings {
            let was = row_of(&written.tree.rows, sibling, true)?;
            let now = row_of(&after.tree.rows, sibling, true)?;
            if !rewritten(was, now) || !alike_but(was, now, |w, a| w.seq.clone_from(&a.seq)) {
                return Err(broken(format!(
                    "after the create the sibling `{sibling}` changed beyond its Seq, or was not \
                     written"
                )));
            }
            touched.insert(sibling);
        }
    }
    others_unchanged(&written.tree.rows, &after.tree.rows, &touched, Some(id))?;
    entries_unchanged(written, after)?;

    let Some(node) = after.tree.shown(id) else {
        return Err(broken(format!(
            "after the create the library reads do not show the new node `{id}` once"
        )));
    };
    let parent_path = match written.tree.shown(parent) {
        Some(p) if parent != ROOT => p.path.clone(),
        _ => Vec::new(),
    };
    let mut path = parent_path;
    path.push(name.to_string());
    let mut want_outline = written.tree.outline.clone();
    want_outline.push(PlaylistNode {
        id: id.to_string(),
        parent_id: (parent != ROOT).then(|| parent.to_string()),
        name: name.to_string(),
        kind: kind_shown(kind),
        path,
        ..node.clone()
    });
    if shape(&after.tree.outline) != shape(&want_outline) {
        return Err(broken(format!(
            "after the create the library reads show another tree than the one before with \
             `{id}` added under `{parent}`"
        )));
    }
    let rows = 1 + if index.is_some() { siblings.len() } else { 0 };
    Ok((edited_playlist(node), at, rows))
}

/// The renamed node's read-back: its name; its row written when upstream
/// was called, as it was when the node had the name already (not called);
/// every other row as it was; the reads show the tree before with the name
/// (and the paths under it) changed. Gives the node.
fn renamed_read_back(
    written: &Written,
    after: &After,
    id: &str,
    name: &str,
    rows: usize,
    called: bool,
) -> Result<EditedPlaylist, Stop> {
    let was = row_of(&written.tree.rows, id, true)?;
    let Some(now) = after.tree.rows.get(id) else {
        return Err(broken(format!(
            "after the rename `{id}` is not in djmdPlaylist"
        )));
    };
    if now.name.as_deref() != Some(name) || now.name_type.as_deref() != Some("text") {
        return Err(broken(format!(
            "after the rename `{id}` is named {:?}, not `{name}`",
            now.name
        )));
    }
    if !called {
        // The node had the name: nothing was called, nothing written.
        if now != was || rows != 0 {
            return Err(broken(format!(
                "after the rename `{id}`, which had the name already and was not written, reads \
                 {now:?}, not {was:?}"
            )));
        }
    } else if !rewritten(was, now) {
        return Err(broken(format!(
            "after the rename `{id}` has rb_local_usn {:?}, not above {:?}: upstream writes the \
             row on every rename",
            now.usn, was.usn
        )));
    } else if !alike_but(was, now, |w, a| {
        w.name.clone_from(&a.name);
        w.name_type.clone_from(&a.name_type);
    }) {
        return Err(broken(format!(
            "after the rename `{id}` changed beyond its name"
        )));
    } else if rows != 1 {
        return Err(broken(format!(
            "upstream's rename changed {rows} rows, not the one node"
        )));
    }
    let touched: HashSet<&str> = if called {
        HashSet::from([id])
    } else {
        HashSet::new()
    };
    others_unchanged(&written.tree.rows, &after.tree.rows, &touched, None)?;
    entries_unchanged(written, after)?;

    let Some(node) = written.tree.shown(id) else {
        return Err(broken(format!(
            "the library reads did not show `{id}` once"
        )));
    };
    let depth = node.path.len().saturating_sub(1);
    let under = descendants(&written.tree.outline, id);
    let want_outline: Vec<PlaylistNode> = written
        .tree
        .outline
        .iter()
        .map(|n| {
            let mut n = n.clone();
            if n.id == id {
                n.name = name.to_string();
            }
            if n.id == id || under.contains(n.id.as_str()) {
                if let Some(at) = n.path.get_mut(depth) {
                    *at = name.to_string();
                }
            }
            n
        })
        .collect();
    if shape(&after.tree.outline) != shape(&want_outline) {
        return Err(broken(format!(
            "after the rename the library reads show another tree than the one before with \
             `{id}` named `{name}`"
        )));
    }
    after.tree.shown(id).map(edited_playlist).ok_or_else(|| {
        broken(format!(
            "after the rename the reads do not show `{id}` once"
        ))
    })
}

/// The ids under `id` in an outline (its `parent_id` links).
fn descendants<'o>(outline: &'o [PlaylistNode], id: &str) -> HashSet<&'o str> {
    let mut found: HashSet<&str> = HashSet::new();
    let mut frontier = vec![id.to_string()];
    while let Some(at) = frontier.pop() {
        for node in outline {
            if node.parent_id.as_deref() == Some(at.as_str()) && found.insert(node.id.as_str()) {
                frontier.push(node.id.clone());
            }
        }
    }
    found
}

/// One deleted node's read-back: its row tombstoned and written, nothing
/// else on it changed; its entry rows read again, the live ones before
/// tombstoned with nothing else changed (`PlaylistID`, `ContentID`,
/// `TrackNo` and the rest as they were), and none live.
fn node_deleted(
    written: &Written,
    after: &After,
    node: &str,
    entries: Option<&BTreeMap<String, EntryRow>>,
) -> Result<(), Stop> {
    let was = row_of(&written.tree.rows, node, true)?;
    let Some(now) = after.tree.rows.get(node) else {
        return Err(broken(format!(
            "after the delete `{node}` is not in djmdPlaylist"
        )));
    };
    if now.live
        || now.deleted.as_deref() != Some("1")
        || !rewritten(was, now)
        || !alike_but(was, now, |w, a| {
            w.live = a.live;
            w.deleted.clone_from(&a.deleted);
        })
    {
        return Err(broken(format!(
            "after the delete `{node}` reads {now:?}: not tombstoned, or changed beyond that"
        )));
    }
    let now_entries = read::entry_rows(&after.copy.db, node).map_err(|e| fail_library(&e, true))?;
    let live_left = now_entries.values().filter(|row| row.live).count();
    if live_left > 0 {
        return Err(broken(format!(
            "after the delete {live_left} live track entries point at `{node}`"
        )));
    }
    for (entry, was) in entries.into_iter().flatten() {
        let Some(now) = now_entries.get(entry) else {
            return Err(broken(format!(
                "after the delete the track entry `{entry}` is not in djmdSongPlaylist"
            )));
        };
        if now.deleted.as_deref() != Some("1") || !entry_tombstoned(was, now) {
            return Err(broken(format!(
                "after the delete the track entry `{entry}` reads {now:?}: not tombstoned, \
                 or changed beyond that"
            )));
        }
    }
    Ok(())
}

/// The deleted subtree's read-back: each node and each of its live entries
/// tombstoned (nothing else on their rows changed; siblings keep their
/// `Seq`), every other row of the tree as it was, and no other track entry
/// written; upstream's own account of the rows matches; the live track
/// count as it was; the reads show the tree before less the subtree. Gives
/// the nodes removed, in the tree's order.
#[allow(clippy::too_many_arguments)]
fn deleted_read_back(
    written: &Written,
    after: &After,
    id: &str,
    nodes: &[String],
    entries: &BTreeMap<String, BTreeMap<String, EntryRow>>,
    rows: usize,
    upstream_nodes: &[String],
    upstream_entries: &[String],
) -> Result<(EditedPlaylist, Vec<DeletedPlaylist>), Stop> {
    let entry_ids: BTreeSet<&str> = entries
        .values()
        .flat_map(BTreeMap::keys)
        .map(String::as_str)
        .collect();
    let node_set: BTreeSet<&str> = nodes.iter().map(String::as_str).collect();
    let up_nodes: BTreeSet<&str> = upstream_nodes.iter().map(String::as_str).collect();
    let up_entries: BTreeSet<&str> = upstream_entries.iter().map(String::as_str).collect();
    if up_nodes != node_set || up_entries != entry_ids {
        return Err(broken(format!(
            "upstream's delete tombstoned the nodes {up_nodes:?} and the entries {up_entries:?}, \
             not {node_set:?} and {entry_ids:?}"
        )));
    }
    if rows != nodes.len() + entry_ids.len() {
        return Err(broken(format!(
            "upstream's delete changed {rows} rows, not the {} nodes and their {} track entries",
            nodes.len(),
            entry_ids.len()
        )));
    }
    for node in nodes {
        node_deleted(written, after, node, entries.get(node))?;
    }
    let touched: HashSet<&str> = node_set.iter().copied().collect();
    others_unchanged(&written.tree.rows, &after.tree.rows, &touched, None)?;
    let changed = read::entries_written_since(&after.copy.db, written.marks.top_usn)
        .map_err(|e| fail_library(&e, true))?;
    let changed: BTreeSet<&str> = changed.iter().map(String::as_str).collect();
    let live = written
        .marks
        .live
        .saturating_sub(u64::try_from(entry_ids.len()).unwrap_or(u64::MAX));
    if changed != entry_ids || after.marks.rows != written.marks.rows || after.marks.live != live {
        return Err(broken(format!(
            "after the delete the track entries written are {changed:?}, not {entry_ids:?}, or \
             djmdSongPlaylist reads {:?} (live {live} wanted)",
            after.marks
        )));
    }

    let want: Vec<PlaylistNode> = written
        .tree
        .outline
        .iter()
        .filter(|n| !node_set.contains(n.id.as_str()))
        .cloned()
        .collect();
    if shape(&after.tree.outline) != shape(&want) {
        return Err(broken(format!(
            "after the delete the library reads show another tree than the one before without \
             `{id}` and what was under it"
        )));
    }
    let Some(root) = written.tree.shown(id) else {
        return Err(broken(format!(
            "the library reads did not show `{id}` once"
        )));
    };
    let removed = nodes
        .iter()
        .filter_map(|node| written.tree.shown(node))
        .map(|n| DeletedPlaylist {
            id: n.id.clone(),
            name: n.name.clone(),
            kind: n.kind,
            path: n.path.clone(),
            track_count: entries.get(&n.id).map_or(0, BTreeMap::len),
        })
        .collect();
    Ok((edited_playlist(root), removed))
}

/// A track entry written as a remove numbers it again and a reorder
/// numbers it: live, its `rb_local_usn` moved on, and nothing changed but
/// its `TrackNo` and its bookkeeping (`rb_local_usn`, `updated_at`).
fn entry_numbered(before: &EntryRow, after: &EntryRow) -> bool {
    let mut want = before.clone();
    want.track_no.clone_from(&after.track_no);
    want.usn.clone_from(&after.usn);
    want.updated_at.clone_from(&after.updated_at);
    after.live && usn_moved(before.usn.as_deref(), after.usn.as_deref()) && &want == after
}

/// What a member edit did to the playlist's entries, as its read-back
/// found it matching the change.
struct MemberEffect {
    /// The entry rows written: an add's new ones, a remove's taken out and
    /// numbered again, a reorder's every live one.
    wrote: BTreeSet<String>,
    /// Entries made, and live entries taken out.
    added: u64,
    taken: u64,
    /// An add's tracks passed over, the playlist holding them already.
    already_in_playlist: Option<Vec<String>>,
    /// A remove's or a reorder's tracks the playlist did not hold.
    not_in_playlist: Option<Vec<String>>,
}

/// The entry rows of the playlist before and after are the same rows: none
/// came, none went. (An add's are checked on their own.)
fn same_rows(done: &MembersDone, now: &BTreeMap<String, EntryRow>) -> Result<(), Stop> {
    if !done.entries.keys().eq(now.keys()) {
        let gone: Vec<&String> = done
            .entries
            .keys()
            .filter(|k| !now.contains_key(*k))
            .collect();
        let new: Vec<&String> = now
            .keys()
            .filter(|k| !done.entries.contains_key(*k))
            .collect();
        return Err(broken(format!(
            "after the edit the playlist `{}` lost the track entries [{}] and gained [{}]",
            done.id,
            listed(&gone),
            listed(&new)
        )));
    }
    for (entry, row) in done.entries.iter().filter(|(_, row)| !row.live) {
        if now.get(entry) != Some(row) {
            return Err(broken(format!(
                "after the edit the track entry `{entry}`, not live before, changed"
            )));
        }
    }
    Ok(())
}

/// Live entries numbered 1 to n, in order.
fn numbered_from_one(is: &[Live], what: &str) -> Result<(), Stop> {
    for (at, live) in is.iter().enumerate() {
        if i64::try_from(at + 1).ok() != Some(live.no) {
            return Err(broken(format!(
                "after the {what} the playlist's entries are numbered [{}], not 1 to {}",
                listed_numbers(is.iter().map(|l| l.no)),
                is.len()
            )));
        }
    }
    Ok(())
}

/// `is` holds exactly the entries `kept`, in their order before: each
/// `TrackNo` before no lower than the one before it (entries that shared a
/// number before may come in either order, as upstream's `ORDER BY TrackNo`
/// leaves them).
fn in_their_order(is: &[Live], kept: &[&Live], what: &str) -> Result<(), Stop> {
    let want: BTreeSet<&str> = kept.iter().map(|l| l.id.as_str()).collect();
    let got: BTreeSet<&str> = is.iter().map(|l| l.id.as_str()).collect();
    let before: HashMap<&str, i64> = kept.iter().map(|l| (l.id.as_str(), l.no)).collect();
    let ordered = is
        .windows(2)
        .all(|pair| before.get(pair[0].id.as_str()) <= before.get(pair[1].id.as_str()));
    if is.len() != kept.len() || got != want || !ordered {
        let got: Vec<&str> = is.iter().map(|l| l.id.as_str()).collect();
        let want: Vec<&str> = kept.iter().map(|l| l.id.as_str()).collect();
        return Err(broken(format!(
            "after the {what} the playlist's other entries are [{}], not [{}] in their order",
            listed(&got),
            listed(&want)
        )));
    }
    Ok(())
}

/// An add's read-back: every entry row before as it was; as many new rows
/// as the add asked (each track given, but those the playlist held unless
/// duplicates are allowed), the ones upstream names, live, in the playlist,
/// last, numbered on from the last entry before, in the order given.
fn added_read_back(
    done: &MembersDone,
    now: &BTreeMap<String, EntryRow>,
    was: &[Live],
    is: &[Live],
    allow_duplicates: bool,
) -> Result<MemberEffect, Stop> {
    let held: HashSet<&str> = was.iter().map(|l| l.track.as_str()).collect();
    let (want, already): (Vec<&String>, Vec<&String>) = done
        .tracks
        .iter()
        .partition(|t| allow_duplicates || !held.contains(t.as_str()));
    for (entry, row) in &done.entries {
        if now.get(entry) != Some(row) {
            return Err(broken(format!(
                "after the add the track entry `{entry}` changed, though an add leaves the \
                 playlist's entries as they were"
            )));
        }
    }
    let new: BTreeSet<&str> = now
        .keys()
        .filter(|k| !done.entries.contains_key(*k))
        .map(String::as_str)
        .collect();
    let said: BTreeSet<&str> = done.added.iter().map(String::as_str).collect();
    if new.len() != want.len() || done.rows != want.len() || new != said {
        let new: Vec<&str> = new.into_iter().collect();
        let said: Vec<&str> = said.into_iter().collect();
        return Err(broken(format!(
            "after the add the new track entries are [{}]; upstream names [{}] and counts {} \
             rows; {} were asked",
            listed(&new),
            listed(&said),
            done.rows,
            want.len()
        )));
    }
    let top = was.last().map_or(0, |l| l.no);
    let (old, fresh) = is.split_at(was.len().min(is.len()));
    if is.len() != was.len() + want.len() || old != was {
        let holds: Vec<&str> = is.iter().map(|l| l.id.as_str()).collect();
        return Err(broken(format!(
            "after the add the playlist holds [{}], not the {} entries before and {} more",
            listed(&holds),
            was.len(),
            want.len()
        )));
    }
    for ((at, live), track) in fresh.iter().enumerate().zip(&want) {
        let no = i64::try_from(at + 1).ok().and_then(|n| top.checked_add(n));
        let row = &now[&live.id];
        if live.track != **track
            || Some(live.no) != no
            || !new.contains(live.id.as_str())
            || row.deleted.as_deref() != Some("0")
            || row.playlist_id.as_deref() != Some(done.id.as_str())
        {
            return Err(broken(format!(
                "after the add the new track entry `{}` reads {row:?}, not `{track}` numbered \
                 {} in the playlist `{}`",
                live.id,
                no.map_or_else(|| "past the highest".to_string(), |no| no.to_string()),
                done.id
            )));
        }
    }
    Ok(MemberEffect {
        wrote: new.into_iter().map(ToString::to_string).collect(),
        added: u64::try_from(want.len()).unwrap_or(u64::MAX),
        taken: 0,
        already_in_playlist: Some(already.into_iter().cloned().collect()),
        not_in_playlist: None,
    })
}

/// A remove's read-back: every live entry of the tracks given tombstoned
/// (nothing else on it changed, its `TrackNo` included), upstream's count
/// of them; when it took any out, the rest numbered 1 to n in their order,
/// an entry written only when its number moved (and then only its number);
/// every other row as it was. When it took none out, upstream numbers
/// nothing again: every row as it was, nothing written, however the
/// playlist was numbered.
fn removed_read_back(
    done: &MembersDone,
    now: &BTreeMap<String, EntryRow>,
    was: &[Live],
    is: &[Live],
) -> Result<MemberEffect, Stop> {
    let asked: HashSet<&str> = done.tracks.iter().map(String::as_str).collect();
    let held: HashSet<&str> = was.iter().map(|l| l.track.as_str()).collect();
    let not_in: Vec<String> = done
        .tracks
        .iter()
        .filter(|t| !held.contains(t.as_str()))
        .cloned()
        .collect();
    let (gone, kept): (Vec<&Live>, Vec<&Live>) =
        was.iter().partition(|l| asked.contains(l.track.as_str()));
    if done.rows != gone.len() {
        return Err(broken(format!(
            "upstream's remove took out {} track entries, not the {} of those tracks",
            done.rows,
            gone.len()
        )));
    }
    same_rows(done, now)?;
    if gone.is_empty() {
        // Nothing found: nothing written. Upstream numbers the rest again
        // only when it took something out; a playlist not numbered 1 to n
        // stays so, and an entry written would be a wrongful one.
        if now != &done.entries {
            let changed: Vec<&String> = now
                .iter()
                .filter(|(entry, row)| done.entries.get(*entry) != Some(*row))
                .map(|(entry, _)| entry)
                .collect();
            return Err(broken(format!(
                "after the remove, which found nothing to take out, the track entries [{}] \
                 changed",
                listed(&changed)
            )));
        }
        return Ok(MemberEffect {
            wrote: BTreeSet::new(),
            added: 0,
            taken: 0,
            already_in_playlist: None,
            not_in_playlist: Some(not_in),
        });
    }
    let mut wrote = BTreeSet::new();
    for live in &gone {
        let (before, after) = (&done.entries[&live.id], &now[&live.id]);
        if after.deleted.as_deref() != Some("1") || !entry_tombstoned(before, after) {
            return Err(broken(format!(
                "after the remove the track entry `{}` reads {after:?}: not tombstoned, or \
                 changed beyond that",
                live.id
            )));
        }
        wrote.insert(live.id.clone());
    }
    for live in &kept {
        let (before, after) = (&done.entries[&live.id], &now[&live.id]);
        if after == before {
            continue;
        }
        if after.track_no == before.track_no || !entry_numbered(before, after) {
            return Err(broken(format!(
                "after the remove the track entry `{}` reads {after:?}: written, though its \
                 number did not move, or changed beyond its number",
                live.id
            )));
        }
        wrote.insert(live.id.clone());
    }
    numbered_from_one(is, "remove")?;
    in_their_order(is, &kept, "remove")?;
    Ok(MemberEffect {
        wrote,
        added: 0,
        taken: u64::try_from(gone.len()).unwrap_or(u64::MAX),
        already_in_playlist: None,
        not_in_playlist: Some(not_in),
    })
}

/// A reorder's read-back: every live entry written, nothing changed but its
/// number; numbered 1 to n, the tracks named first in the order given,
/// then the rest in their order; every other row as it was.
fn reordered_read_back(
    done: &MembersDone,
    now: &BTreeMap<String, EntryRow>,
    was: &[Live],
    is: &[Live],
) -> Result<MemberEffect, Stop> {
    let held: HashSet<&str> = was.iter().map(|l| l.track.as_str()).collect();
    let (named, not_in): (Vec<&String>, Vec<&String>) =
        done.tracks.iter().partition(|t| held.contains(t.as_str()));
    if done.rows != was.len() {
        return Err(broken(format!(
            "upstream's reorder numbered {} track entries, not the playlist's {}",
            done.rows,
            was.len()
        )));
    }
    same_rows(done, now)?;
    for live in was {
        let (before, after) = (&done.entries[&live.id], &now[&live.id]);
        if !entry_numbered(before, after) {
            return Err(broken(format!(
                "after the reorder the track entry `{}` reads {after:?}: not written, or \
                 changed beyond its number (upstream writes every entry)",
                live.id
            )));
        }
    }
    numbered_from_one(is, "reorder")?;
    let first: Vec<&String> = is.iter().take(named.len()).map(|l| &l.track).collect();
    if is.len() != was.len() || first != named {
        return Err(broken(format!(
            "after the reorder the playlist starts [{}], not [{}]",
            listed(&first),
            listed(&named)
        )));
    }
    let first_named: HashSet<&str> = named.iter().map(|t| t.as_str()).collect();
    let rest: Vec<&Live> = was
        .iter()
        .filter(|l| !first_named.contains(l.track.as_str()))
        .collect();
    in_their_order(&is[named.len()..], &rest, "reorder")?;
    Ok(MemberEffect {
        wrote: was.iter().map(|l| l.id.clone()).collect(),
        added: 0,
        taken: 0,
        already_in_playlist: None,
        not_in_playlist: Some(not_in.into_iter().cloned().collect()),
    })
}

/// What a member edit's read-back gives the outcome.
struct MembersRead {
    playlist: EditedPlaylist,
    before: Vec<String>,
    after: Vec<String>,
    rows: usize,
    already_in_playlist: Option<Vec<String>>,
    not_in_playlist: Option<Vec<String>>,
}

/// A member edit's read-back: the tree (every `djmdPlaylist` row, the
/// tree the reads show) and every track (`djmdContent`'s counts and highest
/// USN) as they were; the playlist's every entry row, read again, as the
/// change leaves it ([`added_read_back`], [`removed_read_back`],
/// [`reordered_read_back`]), none of them unreadable to upstream; the
/// entries written exactly those, each at most upstream's USN, no other
/// entry anywhere written, the entries' counts moved by the change; the
/// update counter at upstream's USN when it wrote, as it was when not.
fn members_read_back(
    written: &Written,
    after: &After,
    done: &MembersDone,
) -> Result<MembersRead, Stop> {
    let id = done.id.as_str();
    others_unchanged(&written.tree.rows, &after.tree.rows, &HashSet::new(), None)?;
    if shape(&after.tree.outline) != shape(&written.tree.outline) {
        return Err(broken(
            "after the edit the library reads show another tree than the one before",
        ));
    }
    let content = read::content_marks(&after.copy.db).map_err(|e| fail_library(&e, true))?;
    if content != done.content {
        return Err(broken(format!(
            "after the edit djmdContent reads {content:?}, not {:?}: a track changed",
            done.content
        )));
    }
    let malformed =
        read::malformed_entries(&after.copy.db, id).map_err(|e| fail_library(&e, true))?;
    if !malformed.is_empty() {
        return Err(broken(format!(
            "after the edit the playlist `{id}` holds track entries upstream cannot read: {}",
            listed(&malformed)
        )));
    }
    let now = read::entry_rows(&after.copy.db, id).map_err(|e| fail_library(&e, true))?;
    let was = live_in_order(&done.entries, true)?;
    let is = live_in_order(&now, true)?;
    let effect = match done.edit {
        MemberEdit::Add { allow_duplicates } => {
            added_read_back(done, &now, &was, &is, allow_duplicates)?
        }
        MemberEdit::Remove => removed_read_back(done, &now, &was, &is)?,
        MemberEdit::Reorder => reordered_read_back(done, &now, &was, &is)?,
    };
    for entry in &effect.wrote {
        let usn = now
            .get(entry)
            .and_then(|row| row.usn.as_deref())
            .and_then(|usn| usn.trim().parse::<i64>().ok());
        if usn.is_none_or(|usn| usn > done.usn) {
            return Err(broken(format!(
                "after the edit the track entry `{entry}` has rb_local_usn {usn:?}, above the \
                 {} upstream gave the update counter",
                done.usn
            )));
        }
    }
    let since = read::entries_written_since(&after.copy.db, written.marks.top_usn)
        .map_err(|e| fail_library(&e, true))?;
    let since: BTreeSet<String> = since.into_iter().collect();
    if since != effect.wrote {
        let since: Vec<&String> = since.iter().collect();
        let wrote: Vec<&String> = effect.wrote.iter().collect();
        return Err(broken(format!(
            "after the edit the track entries written are [{}], not [{}]",
            listed(&since),
            listed(&wrote)
        )));
    }
    let rows = written.marks.rows.checked_add(effect.added);
    let live = written
        .marks
        .live
        .checked_add(effect.added)
        .and_then(|n| n.checked_sub(effect.taken));
    if Some(after.marks.rows) != rows || Some(after.marks.live) != live {
        return Err(broken(format!(
            "after the edit djmdSongPlaylist reads {:?}, not {rows:?} rows of which {live:?} live",
            after.marks
        )));
    }
    let counter = read::update_counter(&after.copy.db).map_err(|e| fail_library(&e, true))?;
    let want = if done.rows > 0 {
        Some(done.usn)
    } else {
        done.counter
    };
    if counter != want {
        return Err(broken(format!(
            "after the edit the update counter is {counter:?}, not {want:?}"
        )));
    }
    let playlist = after
        .tree
        .shown(id)
        .map(edited_playlist)
        .ok_or_else(|| broken(format!("after the edit the reads do not show `{id}` once")))?;
    Ok(MembersRead {
        playlist,
        before: tracks_of(&was),
        after: tracks_of(&is),
        rows: effect.wrote.len(),
        already_in_playlist: effect.already_in_playlist,
        not_in_playlist: effect.not_in_playlist,
    })
}

/// The change's own read-back on the reopened copy, and the outcome.
fn checked(written: &Written, after: &After) -> Result<PlaylistEdited, Stop> {
    let edited = |op, playlist, changed, rows| PlaylistEdited {
        schema_version: EDIT_SCHEMA_VERSION,
        op,
        playlist,
        changed,
        rows,
        index: None,
        before: None,
        after: None,
        removed: None,
        already_in_playlist: None,
        not_in_playlist: None,
        overridden_checks: None,
    };
    Ok(match &written.done {
        Done::Created {
            id,
            parent,
            siblings,
            name,
            kind,
            index,
        } => {
            let (playlist, at, rows) =
                created_read_back(written, after, id, parent, siblings, name, *kind, *index)?;
            PlaylistEdited {
                index: Some(at),
                ..edited(PlaylistOp::Create, playlist, true, rows)
            }
        }
        Done::Renamed {
            id,
            before,
            name,
            rows,
            called,
        } => {
            let playlist = renamed_read_back(written, after, id, name, *rows, *called)?;
            PlaylistEdited {
                before: Some(PlaylistValue::Name(before.clone())),
                after: Some(PlaylistValue::Name(name.clone())),
                ..edited(PlaylistOp::Rename, playlist, before != name, *rows)
            }
        }
        Done::Deleted {
            id,
            nodes,
            entries,
            rows,
            upstream_nodes,
            upstream_entries,
        } => {
            let (playlist, removed) = deleted_read_back(
                written,
                after,
                id,
                nodes,
                entries,
                *rows,
                upstream_nodes,
                upstream_entries,
            )?;
            PlaylistEdited {
                removed: Some(removed),
                ..edited(PlaylistOp::Delete, playlist, true, *rows)
            }
        }
        Done::Members(done) => {
            let read = members_read_back(written, after, done)?;
            let changed = read.before != read.after;
            PlaylistEdited {
                before: Some(PlaylistValue::Members(read.before)),
                after: Some(PlaylistValue::Members(read.after)),
                already_in_playlist: read.already_in_playlist,
                not_in_playlist: read.not_in_playlist,
                ..edited(done.edit.op(), read.playlist, changed, read.rows)
            }
        }
    })
}

/// Step 9: no sidecar file of the database remains (with the override,
/// those left are recorded instead: a program that holds the file keeps its
/// own after the writer closes), and the library still opens: a fresh
/// private copy, `quick_check`, the live track count as it was, then the
/// change's own read-back. Gives the outcome and the sidecar files left.
fn read_back(
    master_db: &Path,
    options: &EditPlaylistOptions,
    written: &Written,
) -> Result<(PlaylistEdited, Vec<String>), Stop> {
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
    let what = "counting the tracks";
    let live_tracks = guard(what, || copy.db.live_track_count())
        .map_err(|e| fail_library(&e, true))?
        .map_err(|e| fail_db(what, &e, true))?;
    if live_tracks != written.live_tracks {
        return Err(broken(format!(
            "after the edit the library has {live_tracks} live tracks, not {}",
            written.live_tracks
        )));
    }
    let rows = read::tree_rows(&copy.db).map_err(|e| fail_library(&e, true))?;
    // The reads' own tree, as `LibraryCopy::playlists` builds it.
    let outline = guard("building the playlist tree", || {
        playlists::build(&copy.index, false, false)
    })
    .map_err(|e| fail_library(&e, true))?;
    let marks = read::entry_marks(&copy.db).map_err(|e| fail_library(&e, true))?;
    let after = After {
        copy,
        tree: Tree { rows, outline },
        marks,
    };

    let out = checked(written, &after)?;
    Ok((out, left))
}

/// The whole edit, steps 2 to 10.
fn run(
    master_db: &Path,
    change: &PlaylistChange,
    options: &EditPlaylistOptions,
    checks: &Checks<'_>,
) -> Result<PlaylistEdited, Stop> {
    if let Some(stop) = no_tracks(change) {
        return Err(stop);
    }
    let mut found = check_target(master_db, checks)?;
    check_input(change)?;
    let written = write(master_db, change, options.passphrase.as_ref())?;
    let (edited, left) = read_back(master_db, options, &written)?;
    found.merge(WriteChecks {
        sidecars: left,
        ..WriteChecks::default()
    });
    Ok(PlaylistEdited {
        overridden_checks: target::overridden(found, checks.overriding),
        ..edited
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture_library, fixture_sql, ids, LibrarySpec, FIXTURE_PASSPHRASE};
    use std::fs;

    fn granted() -> EditPlaylistOptions {
        EditPlaylistOptions {
            access: AccessMode::ReadWrite,
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..EditPlaylistOptions::default()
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

    /// A fixture library in a folder of its own.
    fn library() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("library");
        fs::create_dir(&folder).unwrap();
        let master = fixture_library(&folder, &LibrarySpec::default()).unwrap();
        (dir, master)
    }

    fn change_create(parent: Option<&str>, index: Option<usize>) -> PlaylistChange {
        PlaylistChange::Create {
            name: "New".into(),
            parent: parent.map(Into::into),
            kind: NewPlaylistKind::Playlist,
            index,
        }
    }

    /// The failure a read-back gives `written`, which must be one.
    fn fails(master: &Path, written: &Written, says: &str) {
        let result = read_back(master, &granted(), written).map(|_| ());
        let Err(Stop::Failed {
            error,
            library_changed,
            made,
        }) = result
        else {
            panic!("not a failure: {says}: {result:?}");
        };
        assert!(library_changed, "{says}");
        assert_eq!(error.kind, ErrorKind::Internal, "{says}");
        assert_eq!(made, None);
        assert!(error.message.contains(says), "{says}: {}", error.message);
    }

    /// A panic that escapes a step is an outcome, never an unwind.
    #[test]
    fn a_panic_is_a_failure_that_says_the_library_may_have_changed() {
        for change in [
            change_create(Some(ids::SETS), Some(1)),
            PlaylistChange::Delete { id: "55".into() },
            PlaylistChange::Reorder {
                id: "55".into(),
                order: vec!["1".into()],
            },
        ] {
            let result = caught(|| std::panic::panic_any("boom in upstream"));
            let PlaylistOutcome::Failed(f) = outcome(&change, result) else {
                panic!("not a failure");
            };
            assert_eq!(f.error.kind, ErrorKind::Internal);
            assert!(
                f.error.message.contains("boom in upstream"),
                "{}",
                f.error.message
            );
            assert!(f.library_changed);
            assert_eq!(f.op, change.op());
            assert_eq!((f.id, f.parent), named(&change));
        }
    }

    /// A create's failure names the node it made, when one is in the copy,
    /// beside its parent as given.
    #[test]
    fn a_failed_create_names_the_node_it_made() {
        let change = change_create(None, Some(2));
        let result = Err(Stop::Failed {
            error: ErrorInfo {
                kind: ErrorKind::Internal,
                message: "partial".into(),
            },
            library_changed: true,
            made: Some("1234".into()),
        });
        let PlaylistOutcome::Failed(f) = outcome(&change, result) else {
            panic!("not a failure");
        };
        assert_eq!((f.id.as_deref(), f.parent), (Some("1234"), None));
    }

    /// Only an id in its own decimal spelling is taken: the library reads
    /// key a node by its id as a number. A create at the top names none.
    #[test]
    fn an_id_must_be_a_number_as_the_reads_spell_it() {
        for good in ["0", "900001", "18446744073709551615"] {
            assert!(addressable(good), "{good}");
            assert!(check_input(&PlaylistChange::Delete { id: good.into() }).is_ok());
            assert!(check_input(&change_create(Some(good), None)).is_ok());
        }
        assert!(check_input(&change_create(None, Some(3))).is_ok());
        for bad in [
            "",
            " 900001",
            "900001 ",
            "0900001",
            "+1",
            "-1",
            "root",
            "1e3",
            "18446744073709551616",
        ] {
            for change in [
                PlaylistChange::Rename {
                    id: bad.into(),
                    name: "x".into(),
                },
                PlaylistChange::Delete { id: bad.into() },
                change_create(Some(bad), None),
            ] {
                let Err(Stop::Refused { reason, message }) = check_input(&change) else {
                    panic!("{bad:?} taken");
                };
                assert_eq!(reason, PlaylistRefusalReason::NotFound);
                assert!(message.contains("is not a number"), "{message}");
            }
        }
    }

    /// Only upstream's refusal of the very node given is its `not_found`.
    #[test]
    fn only_the_pinned_refusal_of_that_node_is_not_found() {
        assert!(refuses_the_node("no playlist or folder 900001", "900001"));
        for (message, id) in [
            ("no playlist or folder 900001", "900002"),
            ("no playlist or folder 9000011", "900001"),
            ("no playlist or folder ", "900001"),
            ("that would put a folder inside itself", "900001"),
            ("cyclic or excessively deep playlist tree", "900001"),
            ("local update counter overflow", "900001"),
            ("attribute 4 is not a playlist or folder", "900001"),
        ] {
            assert!(!refuses_the_node(message, id), "{message} {id}");
        }
    }

    /// The messages the SDK tells upstream's refusals apart by are in
    /// upstream's source, in the format strings that make them: for a parent
    /// and for a node; for an add's target and its track no longer live
    /// (a `Conflict`); and the intelligent playlist's. The behaviour is
    /// pinned too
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
        for quoted in [
            format!("format!(\"{NO_NODE}{{parent}}\")"),
            format!("format!(\"{NO_NODE}{{id}}\")"),
            format!("format!(\"{NO_PLAYLIST}{{playlist}}\")"),
            format!("\"{SMART}\".into()"),
            format!(
                "Conflict(format!(\"{}{{content}}{}\"))",
                GONE_TRACK.0, GONE_TRACK.1
            ),
        ] {
            assert!(
                text.contains(&quoted),
                "upstream's {} no longer says {quoted}",
                source.display()
            );
        }
    }

    /// A tree row for the walk's tests: `ParentID` `parent` (NULL for
    /// `None`), stored as `parent_type`.
    fn node(parent: Option<&str>, parent_type: &str, live: bool) -> NodeRow {
        NodeRow {
            live,
            seq: Some("1".into()),
            name: Some("n".into()),
            name_type: Some("text".into()),
            attribute: Some("1".into()),
            attribute_type: Some("integer".into()),
            parent: parent.map(Into::into),
            parent_type: Some(parent_type.into()),
            deleted: Some(if live { "0" } else { "1" }.into()),
            usn: Some("1".into()),
            updated_at: None,
            image_path: None,
            smart_list: None,
            rest: Vec::new(),
        }
    }

    /// The parents' walk, as upstream's move walks them: through every row,
    /// live or not, to `root` or an id no row has; a loop, a `ParentID`
    /// that is not text (NULL, a blob), is damage, named with the walk.
    #[test]
    fn the_walk_up_reaches_the_top_or_names_the_damage() {
        let row = |parent: Option<&str>, live: bool| node(parent, "text", live);
        let mut rows: BTreeMap<String, NodeRow> = [
            ("1", row(Some("root"), true)),
            ("2", row(Some("1"), true)),
            ("3", row(Some("9"), true)),
            ("4", row(Some("4"), true)),
            ("5", row(Some("6"), true)),
            ("6", row(Some("5"), true)),
            ("7", row(Some("5"), true)),
            ("8", row(Some("10"), true)),
            ("10", row(Some("8"), false)),
            ("12", row(Some("13"), true)),
            ("13", row(Some("root"), false)),
        ]
        .into_iter()
        .map(|(id, r)| (id.to_string(), r))
        .collect();
        rows.insert("11".into(), node(None, "null", true));
        rows.insert("14".into(), node(Some("1"), "blob", true));
        rows.insert("15".into(), node(Some("14"), "text", true));
        let ok = |id: &str, want: &[&str]| assert_eq!(upward(&rows, id).unwrap(), want, "{id}");
        ok("1", &["1", "root"]);
        ok("2", &["2", "1", "root"]);
        // An id no row has ends the walk, as upstream's.
        ok("3", &["3", "9"]);
        // A deleted row is walked through, as upstream's walk does.
        ok("12", &["12", "13", "root"]);
        let damaged = |id: &str, want: Damage| assert_eq!(upward(&rows, id), Err(want), "{id}");
        let walk = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<Vec<_>>();
        damaged("4", Damage::Loop(walk(&["4", "4"])));
        damaged("5", Damage::Loop(walk(&["5", "6", "5"])));
        damaged("7", Damage::Loop(walk(&["7", "5", "6", "5"])));
        damaged("8", Damage::Loop(walk(&["8", "10", "8"])));
        damaged("11", Damage::NotText(walk(&["11"])));
        damaged("15", Damage::NotText(walk(&["15", "14"])));
    }

    /// Upstream's walk takes at most 255 rows from the parent up: a chain
    /// of 255 rows walks to the top, one of 256 (or more) is too deep.
    #[test]
    fn the_walk_up_stops_where_upstreams_does() {
        let chain = |length: usize| -> BTreeMap<String, NodeRow> {
            (1..=length)
                .map(|level| {
                    let parent = if level == 1 {
                        ROOT.to_string()
                    } else {
                        (level - 1).to_string()
                    };
                    (level.to_string(), node(Some(&parent), "text", true))
                })
                .collect()
        };
        let rows = chain(UPSTREAM_WALK - 1);
        assert_eq!(
            upward(&rows, &(UPSTREAM_WALK - 1).to_string())
                .unwrap()
                .len(),
            UPSTREAM_WALK
        );
        for length in [UPSTREAM_WALK, UPSTREAM_WALK + 44] {
            let rows = chain(length);
            assert_eq!(
                upward(&rows, &length.to_string()),
                Err(Damage::TooDeep),
                "{length}"
            );
            // A node lower down walks no further than its own parents.
            assert!(upward(&rows, &(UPSTREAM_WALK - 1).to_string()).is_ok());
        }
    }

    /// The names upstream's app sends: not empty, no control character
    /// (C0 and DEL), nothing its trim takes off at either end (JavaScript's
    /// white space and line terminators: U+FEFF too, not U+0085). Repeated,
    /// long and spaced names inside are taken.
    #[test]
    fn a_name_must_be_one_upstreams_app_sends() {
        for good in [
            "New playlist",
            "Loose",
            "a  b",
            "Caf\u{e9} \u{1F3B5}",
            "a/b\\c",
            "x\u{85}",
            "\u{85}x",
            "x\u{200b}",
            "long ".repeat(400).trim_end(),
        ] {
            assert!(check_name(good).is_ok(), "{good:?}");
        }
        for (bad, says) in [
            ("", "is empty"),
            ("a\tb", "holds a control character"),
            ("a\nb", "holds a control character"),
            ("a\rb", "holds a control character"),
            ("a\0b", "holds a control character"),
            ("a\u{1f}b", "holds a control character"),
            ("a\u{7f}b", "holds a control character"),
            ("\t", "holds a control character"),
            (" x", "begins or ends with white space"),
            ("x ", "begins or ends with white space"),
            ("\u{a0}x", "begins or ends with white space"),
            ("x\u{3000}", "begins or ends with white space"),
            ("x\u{2028}", "begins or ends with white space"),
            ("\u{feff}x", "begins or ends with white space"),
            (" ", "begins or ends with white space"),
        ] {
            let Err(Stop::Refused { reason, message }) = check_name(bad) else {
                panic!("{bad:?} taken");
            };
            assert_eq!(reason, PlaylistRefusalReason::InvalidValue, "{bad:?}");
            assert!(message.contains(says), "{bad:?}: {message}");
        }
        // Checked with the ids, for a create and a rename; a delete has no
        // name.
        let named = |name: &str| PlaylistChange::Create {
            name: name.into(),
            parent: None,
            kind: NewPlaylistKind::Folder,
            index: None,
        };
        assert!(check_input(&named(" x")).is_err());
        assert!(check_input(&PlaylistChange::Rename {
            id: "1".into(),
            name: String::new()
        })
        .is_err());
        assert!(check_input(&PlaylistChange::Delete { id: "1".into() }).is_ok());
    }

    /// Upstream's refusal of the parent is `not_found` only with nothing
    /// written: the pinned message for that parent, and no row in the table
    /// that was not there before (none found: `Some([])`). A new row, live
    /// or not, or a table that could not be read again (`None`), makes it
    /// a failure.
    #[test]
    fn a_create_is_refused_only_when_nothing_was_written() {
        let refused = |parent: &str| rbl_db::DbError::WriteRefused(format!("{NO_NODE}{parent}"));
        let nothing: &[String] = &[];
        let one = ["4242".to_string()];
        assert_eq!(
            refused_with_nothing_written(&refused("12"), "12", Some(nothing)),
            Some("no playlist or folder 12".into())
        );
        assert_eq!(
            refused_with_nothing_written(&refused("12"), "12", Some(&one)),
            None
        );
        assert_eq!(
            refused_with_nothing_written(&refused("12"), "12", None),
            None
        );
        assert_eq!(
            refused_with_nothing_written(&refused("13"), "12", Some(nothing)),
            None
        );
        let other = rbl_db::DbError::WriteRefused("local update counter overflow".into());
        assert_eq!(
            refused_with_nothing_written(&other, "12", Some(nothing)),
            None
        );
        let not_refused = rbl_db::DbError::Schema("no playlist or folder 12".into());
        assert_eq!(
            refused_with_nothing_written(&not_refused, "12", Some(nothing)),
            None
        );
    }

    /// A create whose call failed, or panicked, names the rows it left: a
    /// row that is not in step 5's table, live under the parent ("the
    /// create is partial") or not (the tree changed meanwhile). Upstream's
    /// refusal of the parent with such a row is a failure, not `not_found`.
    #[test]
    fn a_failed_create_names_what_it_left() {
        let (_dir, master) = library();
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        let before = read::tree_rows(&LibraryCopy::open(&master, &options).unwrap().db).unwrap();
        let stamp = "'2026-01-01 00:00:00.000 +00:00'";
        fixture_sql(
            &master,
            &format!(
                "INSERT INTO djmdPlaylist (ID, Seq, Name, Attribute, ParentID, UUID, \
                     rb_local_deleted, rb_local_usn, created_at, updated_at) VALUES \
                     ('4242', 3, 'Made', 0, '900001', 'made', 0, 2000, {stamp}, {stamp});"
            ),
        )
        .unwrap();
        let copy = LibraryCopy::open(&master, &options).unwrap();
        let panicked: Result<rbl_db::DbError, LibraryError> = Err(LibraryError::Internal(
            "creating the playlist panicked: boom".into(),
        ));
        let refused: Result<rbl_db::DbError, LibraryError> = Ok(rbl_db::DbError::WriteRefused(
            "no playlist or folder 900001".into(),
        ));
        for (failure, says) in [
            (&panicked, "creating the playlist panicked: boom"),
            (&refused, "upstream refused: no playlist or folder 900001"),
        ] {
            let Stop::Failed {
                error,
                library_changed,
                made,
            } = create_failed(
                &copy.db,
                failure,
                "creating the playlist",
                ids::SETS,
                Some(0),
                &before,
            )
            else {
                panic!("{says}: not a failure");
            };
            assert!(library_changed, "{says}");
            assert_eq!(made.as_deref(), Some("4242"), "{says}");
            assert!(
                error.message.contains(says)
                    && error.message.contains(
                        "the copy holds the new node `4242`, last under `900001`, not at index 0"
                    ),
                "{}",
                error.message
            );
        }
        // The row made, then tombstoned (its parent deleted meanwhile): a
        // write all the same.
        fixture_sql(
            &master,
            "UPDATE djmdPlaylist SET rb_local_deleted = 1 WHERE ID IN ('4242', '900001');",
        )
        .unwrap();
        let copy = LibraryCopy::open(&master, &options).unwrap();
        let Stop::Failed { error, made, .. } = create_failed(
            &copy.db,
            &refused,
            "creating the playlist",
            ids::SETS,
            Some(0),
            &before,
        ) else {
            panic!("refused though a row was written");
        };
        assert_eq!(made.as_deref(), Some("4242"));
        assert!(
            error
                .message
                .contains("a row `4242` the create made, not live under `900001`"),
            "{}",
            error.message
        );
        // Nothing new: the refusal stands.
        let copy_before = LibraryCopy::open(&master, &options).unwrap();
        let now = read::tree_rows(&copy_before.db).unwrap();
        assert!(matches!(
            create_failed(
                &copy.db,
                &refused,
                "creating the playlist",
                ids::SETS,
                None,
                &now
            ),
            Stop::Refused {
                reason: PlaylistRefusalReason::NotFound,
                ..
            }
        ));
    }

    /// The tree the writer's session reads (upstream's index reload, the
    /// reads' build) is the one `LibraryCopy::playlists` shows, also for a
    /// damaged tree: a node that is its own parent, a pair that loop, a
    /// node whose parent is deleted.
    #[test]
    fn the_sessions_tree_is_the_reads() {
        let (_dir, master) = library();
        let stamp = "'2026-01-01 00:00:00.000 +00:00'";
        fixture_sql(
            &master,
            &format!(
                "UPDATE djmdPlaylist SET ParentID = '900004' WHERE ID = '900004';
                 UPDATE djmdPlaylist SET rb_local_deleted = 1 WHERE ID = '900001';
                 INSERT INTO djmdPlaylist (ID, Seq, Name, Attribute, ParentID, UUID, \
                     rb_local_deleted, rb_local_usn, created_at, updated_at) VALUES \
                     ('700001', 1, 'A', 1, '700002', 'loop-a', 0, 1000, {stamp}, {stamp}), \
                     ('700002', 1, NULL, 1, '700001', 'loop-b', 0, 1000, {stamp}, {stamp});"
            ),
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
        let session = read::outline(&copy.db).unwrap();
        assert_eq!(session, copy.playlist_outline());
        // `playlists` counts the members too; the rest is the same.
        let shown: Vec<PlaylistNode> = copy
            .playlists(false)
            .into_iter()
            .map(|n| PlaylistNode {
                track_count: 0,
                ..n
            })
            .collect();
        assert_eq!(session, shown);
        let ids: Vec<&str> = session.iter().map(|n| n.id.as_str()).collect();
        // Warm-up and Peak, their folder deleted, show at the top; the pair
        // that loop do not show.
        assert!(ids.contains(&ids::WARM_UP) && ids.contains(&ids::EMPTY));
        assert!(!ids.contains(&"700001") && !ids.contains(&"700002"));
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
                &change_create(None, None),
                &granted(),
                std::slice::from_ref(&master),
                &none,
            ) {
                PlaylistOutcome::Refused(r) => {
                    assert_eq!(
                        r.reason,
                        PlaylistRefusalReason::TargetUnsafe,
                        "{}",
                        r.message
                    );
                    assert!(r.message.contains("installed library"), "{}", r.message);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(fs::read(&master).unwrap(), before);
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
            let options = EditPlaylistOptions {
                override_write_checks: overriding,
                ..granted()
            };
            let change = PlaylistChange::Delete {
                id: ids::SETS.into(),
            };
            match edit_with(&master, &change, &options, &[], &panics) {
                PlaylistOutcome::Failed(f) => {
                    assert_eq!(f.error.kind, ErrorKind::Internal);
                    assert!(f.error.message.contains("boom"), "{}", f.error.message);
                    assert!(!f.library_changed);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(fs::read(&master).unwrap(), bytes, "nothing written");
    }

    /// A create's read-back: a sidecar file left (recorded with the
    /// override), then claims that do not match what the call did (another
    /// place, another name, another sibling, the siblings not written).
    /// Each is `failed`, `internal`, `library_changed: true`, and the
    /// create itself stands.
    #[test]
    fn a_create_that_does_not_read_back_fails() {
        let (_dir, master) = library();
        check_target(&master, &plain()).unwrap();
        let written = write(
            &master,
            &change_create(Some(ids::SETS), Some(1)),
            granted().passphrase.as_ref(),
        )
        .unwrap();
        let Done::Created { id, .. } = written.done.clone() else {
            panic!("{:?}", written.done);
        };

        let journal = master.with_file_name("master.db-journal");
        fs::write(&journal, b"").unwrap();
        let overridden = EditPlaylistOptions {
            override_write_checks: true,
            ..granted()
        };
        let (_, left) = read_back(&master, &overridden, &written).unwrap();
        assert_eq!(left, ["master.db-journal"]);
        fails(&master, &written, "master.db-journal");
        fs::remove_file(&journal).unwrap();

        let claim = |f: &dyn Fn(&mut Done)| {
            let mut claimed = written.clone();
            f(&mut claimed.done);
            claimed
        };
        let elsewhere = claim(&|d| {
            if let Done::Created { index, .. } = d {
                *index = Some(0);
            }
        });
        fails(&master, &elsewhere, "after the create `900001` holds");
        let renamed = claim(&|d| {
            if let Done::Created { name, .. } = d {
                *name = "Other".into();
            }
        });
        fails(&master, &renamed, "not a live playlist named `Other`");
        let one_more = claim(&|d| {
            if let Done::Created { siblings, .. } = d {
                siblings.push(ids::LOOSE.into());
            }
        });
        fails(&master, &one_more, "after the create `900001` holds");
        // A sibling claimed written before as it is now: not written.
        let mut stale = written.clone();
        let after = read::tree_rows(
            &LibraryCopy::open(
                &master,
                &LibraryOptions {
                    passphrase: Some(FIXTURE_PASSPHRASE.into()),
                    ..LibraryOptions::default()
                },
            )
            .unwrap()
            .db,
        )
        .unwrap();
        stale
            .tree
            .rows
            .insert(ids::PEAK.into(), after[ids::PEAK].clone());
        fails(
            &master,
            &stale,
            "changed beyond its Seq, or was not written",
        );
        // A node of the tree the reads showed before, claimed gone.
        let mut fewer = written.clone();
        fewer.tree.outline.retain(|n| n.id != ids::LOOSE);
        fails(&master, &fewer, "show another tree");
        // The track count, and the entries' marks, claimed otherwise.
        let mut counted = written.clone();
        counted.live_tracks += 1;
        fails(&master, &counted, "12 live tracks, not 13");
        let mut marked = written.clone();
        marked.marks.live += 1;
        fails(&master, &marked, "a track entry changed");

        assert!(read_back(&master, &granted(), &written).is_ok());
        let copy = LibraryCopy::open(
            &master,
            &LibraryOptions {
                passphrase: Some(FIXTURE_PASSPHRASE.into()),
                ..LibraryOptions::default()
            },
        )
        .unwrap();
        assert!(copy.playlists(false).iter().any(|n| n.id == id));
    }

    /// A rename's read-back: another name claimed, upstream's rows
    /// claimed otherwise, the row claimed written already (its USN not
    /// above the one before). Each fails, `library_changed: true`.
    #[test]
    fn a_rename_that_does_not_read_back_fails() {
        let (_dir, master) = library();
        let change = PlaylistChange::Rename {
            id: ids::LOOSE.into(),
            name: "Free".into(),
        };
        let written = write(&master, &change, granted().passphrase.as_ref()).unwrap();
        assert!(read_back(&master, &granted(), &written).is_ok());
        let claim = |f: &dyn Fn(&mut Done)| {
            let mut claimed = written.clone();
            f(&mut claimed.done);
            claimed
        };
        fails(
            &master,
            &claim(&|d| {
                if let Done::Renamed { name, .. } = d {
                    *name = "Other".into();
                }
            }),
            "is named Some(\"Free\"), not `Other`",
        );
        fails(
            &master,
            &claim(&|d| {
                if let Done::Renamed { rows, .. } = d {
                    *rows = 2;
                }
            }),
            "upstream's rename changed 2 rows",
        );
        // Claimed not called (the name it had): its row was written.
        fails(
            &master,
            &claim(&|d| {
                if let Done::Renamed { called, rows, .. } = d {
                    *called = false;
                    *rows = 0;
                }
            }),
            "which had the name already and was not written",
        );
        let mut unwritten = written.clone();
        let row = unwritten.tree.rows.get_mut(ids::LOOSE).unwrap();
        row.usn = Some(i64::MAX.to_string());
        fails(
            &master,
            &unwritten,
            "upstream writes the row on every rename",
        );
    }

    /// A rename to the name the node has is not called: nothing written,
    /// and its read-back expects the row as it was.
    #[test]
    fn a_rename_to_the_name_it_has_is_not_called() {
        let (_dir, master) = library();
        let bytes = fs::read(&master).unwrap();
        let change = PlaylistChange::Rename {
            id: ids::LOOSE.into(),
            name: "Loose".into(),
        };
        let written = write(&master, &change, granted().passphrase.as_ref()).unwrap();
        let Done::Renamed { called, rows, .. } = written.done else {
            panic!("{:?}", written.done);
        };
        assert_eq!((called, rows), (false, 0));
        assert_eq!(fs::read(&master).unwrap(), bytes, "nothing written");
        assert!(read_back(&master, &granted(), &written).is_ok());
        // Claimed called: the row would have been written.
        let mut claimed = written.clone();
        if let Done::Renamed { called, rows, .. } = &mut claimed.done {
            *called = true;
            *rows = 1;
        }
        fails(&master, &claimed, "upstream writes the row on every rename");
    }

    /// A delete's read-back: upstream's own account claimed otherwise (its
    /// rows, the nodes or entries it tombstoned), a node claimed still
    /// live before as after. Each fails, `library_changed: true`.
    #[test]
    fn a_delete_that_does_not_read_back_fails() {
        let (_dir, master) = library();
        let change = PlaylistChange::Delete {
            id: ids::SETS.into(),
        };
        let written = write(&master, &change, granted().passphrase.as_ref()).unwrap();
        let Done::Deleted {
            ref nodes, rows, ..
        } = written.done
        else {
            panic!("{:?}", written.done);
        };
        assert_eq!(nodes, &[ids::SETS, ids::WARM_UP, ids::PEAK]);
        assert_eq!(rows, 3 + 7);
        assert!(read_back(&master, &granted(), &written).is_ok());
        let claim = |f: &dyn Fn(&mut Done)| {
            let mut claimed = written.clone();
            f(&mut claimed.done);
            claimed
        };
        fails(
            &master,
            &claim(&|d| {
                if let Done::Deleted { rows, .. } = d {
                    *rows += 1;
                }
            }),
            "upstream's delete changed 11 rows",
        );
        fails(
            &master,
            &claim(&|d| {
                if let Done::Deleted {
                    upstream_entries, ..
                } = d
                {
                    upstream_entries.pop();
                }
            }),
            "upstream's delete tombstoned the nodes",
        );
        fails(
            &master,
            &claim(&|d| {
                if let Done::Deleted { entries, .. } = d {
                    entries.get_mut(ids::PEAK).unwrap().pop_first();
                }
            }),
            "upstream's delete tombstoned the nodes",
        );
        // An entry claimed with another number, another track, another
        // playlist before: the delete changed it beyond its tombstone.
        for column in ["TrackNo", "ContentID", "PlaylistID"] {
            let claimed = claim(&|d| {
                if let Done::Deleted { entries, .. } = d {
                    let (_, row) = entries
                        .get_mut(ids::WARM_UP)
                        .unwrap()
                        .iter_mut()
                        .next()
                        .unwrap();
                    let field = match column {
                        "TrackNo" => &mut row.track_no,
                        "ContentID" => &mut row.content_id,
                        _ => &mut row.playlist_id,
                    };
                    *field = Some("9".into());
                }
            });
            fails(&master, &claimed, "not tombstoned, or changed beyond that");
        }
        // Peak claimed a sibling the delete left: it is tombstoned.
        let mut kept = written.clone();
        if let Done::Deleted {
            nodes,
            entries,
            rows,
            upstream_nodes,
            upstream_entries,
            ..
        } = &mut kept.done
        {
            nodes.retain(|n| n != ids::PEAK);
            upstream_nodes.retain(|n| n != ids::PEAK);
            let peak = entries.remove(ids::PEAK).unwrap();
            upstream_entries.retain(|e| !peak.contains_key(e));
            *rows -= 1 + peak.len();
        }
        fails(
            &master,
            &kept,
            "after the edit the playlist tree's row `900003` changed",
        );
    }

    fn add(id: &str, tracks: &[&str], allow_duplicates: bool) -> PlaylistChange {
        PlaylistChange::AddTracks {
            id: id.into(),
            tracks: tracks.iter().map(ToString::to_string).collect(),
            allow_duplicates,
        }
    }

    fn remove(id: &str, tracks: &[&str]) -> PlaylistChange {
        PlaylistChange::RemoveTracks {
            id: id.into(),
            tracks: tracks.iter().map(ToString::to_string).collect(),
        }
    }

    fn reorder(id: &str, order: &[&str]) -> PlaylistChange {
        PlaylistChange::Reorder {
            id: id.into(),
            order: order.iter().map(ToString::to_string).collect(),
        }
    }

    /// A member edit's input, before any library: the playlist's id and
    /// each track's in their own decimal spelling (`not_found`), each track
    /// once (`invalid_value`), at least one (`failed`, `invalid_options`).
    #[test]
    fn a_member_edits_input_is_checked_before_the_library() {
        for change in [
            add(ids::LOOSE, &["10000", "10001"], true),
            remove(ids::LOOSE, &["10000"]),
            reorder(ids::LOOSE, &["10001", "10000"]),
        ] {
            assert!(check_input(&change).is_ok(), "{change:?}");
            assert!(no_tracks(&change).is_none());
        }
        let refused = |change: PlaylistChange, reason: PlaylistRefusalReason, says: &str| {
            let Err(Stop::Refused { reason: r, message }) = check_input(&change) else {
                panic!("{change:?} taken");
            };
            assert_eq!(r, reason, "{change:?}: {message}");
            assert!(message.contains(says), "{change:?}: {message}");
        };
        for change in [
            add("0900005", &["10000"], false),
            remove(" 900005", &["10000"]),
            reorder("root", &["10000"]),
        ] {
            refused(
                change,
                PlaylistRefusalReason::NotFound,
                "is not a number: the library reads cannot address such a node",
            );
        }
        refused(
            add(ids::LOOSE, &["10000", "010001", "x", " 10002"], false),
            PlaylistRefusalReason::NotFound,
            "track ids that are not numbers in their own decimal spelling: `010001`, `x`, \
             ` 10002`",
        );
        refused(
            add(ids::LOOSE, &["10000", "10001", "10000"], true),
            PlaylistRefusalReason::InvalidValue,
            "tracks named more than once: `10000`: name each track once (upstream's crate would \
             add a track named twice twice",
        );
        refused(
            remove(ids::LOOSE, &["10001", "10000", "10001", "10000", "10001"]),
            PlaylistRefusalReason::InvalidValue,
            "tracks named more than once: `10001`, `10000`",
        );
        refused(
            reorder(ids::LOOSE, &["10001", "10001"]),
            PlaylistRefusalReason::InvalidValue,
            "upstream's crate would number a track named twice twice",
        );
        for change in [
            add(ids::LOOSE, &[], true),
            remove("x", &[]),
            reorder("", &[]),
        ] {
            let Some(Stop::Failed {
                error,
                library_changed,
                made,
            }) = no_tracks(&change)
            else {
                panic!("{change:?}: no failure");
            };
            assert_eq!(error.kind, ErrorKind::InvalidOptions);
            assert!(error.message.starts_with("no tracks"), "{}", error.message);
            assert!(!library_changed && made.is_none());
        }
        assert!(no_tracks(&PlaylistChange::Delete { id: "1".into() }).is_none());
    }

    /// Lists in messages show ten ids and count the rest; a repeat is named
    /// once, in the order of its second mention.
    #[test]
    fn ids_are_listed_and_repeats_found() {
        let many: Vec<String> = (1..=13).map(|n| n.to_string()).collect();
        assert_eq!(
            listed(&many),
            "`1`, `2`, `3`, `4`, `5`, `6`, `7`, `8`, `9`, `10`, and 3 more"
        );
        assert_eq!(listed(&["a"]), "`a`");
        let ids: Vec<String> = ["b", "a", "a", "b", "a", "c"]
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(repeated(&ids), [&"a".to_string(), &"b".to_string()]);
        assert_eq!(repeated(&many), Vec::<&String>::new());
    }

    /// A playlist's live entries in order: by `TrackNo`, then by `ID` as
    /// text; entries not live left out; a live entry with no whole
    /// `TrackNo` is a failure.
    #[test]
    fn live_entries_go_by_number_then_id() {
        let entry = |track: &str, no: Option<&str>, live: bool| EntryRow {
            live,
            playlist_id: Some("5".into()),
            content_id: Some(track.into()),
            track_no: no.map(Into::into),
            deleted: Some(if live { "0" } else { "1" }.into()),
            usn: Some("7".into()),
            updated_at: None,
            rest: Vec::new(),
        };
        let mut rows: BTreeMap<String, EntryRow> = [
            ("b", entry("20", Some("2"), true)),
            ("a", entry("21", Some("2"), true)),
            ("c", entry("22", Some("1"), true)),
            ("d", entry("23", Some("0"), false)),
            ("e", entry("24", Some("10"), true)),
        ]
        .into_iter()
        .map(|(id, row)| (id.to_string(), row))
        .collect();
        let live = live_in_order(&rows, false).unwrap();
        let ids: Vec<(&str, &str, i64)> = live
            .iter()
            .map(|l| (l.id.as_str(), l.track.as_str(), l.no))
            .collect();
        assert_eq!(
            ids,
            [
                ("c", "22", 1),
                ("a", "21", 2),
                ("b", "20", 2),
                ("e", "24", 10)
            ]
        );
        assert_eq!(tracks_of(&live), ["22", "21", "20", "24"]);
        rows.insert("f".into(), entry("25", Some("2.5"), true));
        let Err(Stop::Failed {
            library_changed, ..
        }) = live_in_order(&rows, true)
        else {
            panic!("a TrackNo that is not whole taken");
        };
        assert!(library_changed);
    }

    /// Only upstream's pinned refusals of a member edit, for the very
    /// playlist and tracks given, are told apart.
    #[test]
    fn only_the_pinned_member_refusals_are_told_apart() {
        let tracks = vec!["10006".to_string(), "10007".to_string()];
        let refused = |m: &str| rbl_db::DbError::WriteRefused(m.into());
        let conflict = |m: &str| rbl_db::DbError::Conflict(m.into());
        let reason = |e: rbl_db::DbError, id: &str| member_refusal(&e, id, &tracks).map(|r| r.0);
        assert_eq!(
            reason(refused(SMART), "55"),
            Some(PlaylistRefusalReason::WrongKind)
        );
        assert_eq!(
            reason(refused("no playlist 55"), "55"),
            Some(PlaylistRefusalReason::NotFound)
        );
        assert_eq!(
            reason(conflict("track 10007 is no longer in the collection"), "55"),
            Some(PlaylistRefusalReason::NotFound)
        );
        for (e, id) in [
            (refused("no playlist 55"), "56"),
            (refused("no playlist or folder 55"), "55"),
            (refused("no playlist 555"), "55"),
            (conflict("track 10008 is no longer in the collection"), "55"),
            (refused("track 10007 is no longer in the collection"), "55"),
            (conflict(SMART), "55"),
            (refused("local update counter overflow"), "55"),
            (conflict("the playlist's tracks have changed since"), "55"),
        ] {
            assert_eq!(member_refusal(&e, id, &tracks), None, "{e:?} {id}");
        }
    }

    /// A member edit's upstream error is `refused` only when the same
    /// session reads nothing written: the playlist's entry rows, every
    /// entry's marks and the update counter as before. Otherwise, and for
    /// any error not told apart, `failed` with `library_changed: true`.
    #[test]
    fn a_member_refusal_stands_only_when_nothing_was_written() {
        let (_dir, master) = library();
        let options = LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..LibraryOptions::default()
        };
        let copy = LibraryCopy::open(&master, &options).unwrap();
        let lib = &copy.db;
        let entries = read::entry_rows(lib, ids::PEAK).unwrap();
        let marks = read::entry_marks(lib).unwrap();
        let counter = read::update_counter(lib).unwrap();
        let tracks = vec!["10006".to_string()];
        let smart = rbl_db::DbError::WriteRefused(SMART.into());
        let what = "adding the tracks to the playlist";
        let before = Before {
            entries: &entries,
            marks: &marks,
            counter,
        };
        let Stop::Refused { reason, message } =
            member_failed(lib, &smart, what, ids::PEAK, &tracks, &before)
        else {
            panic!("not refused");
        };
        assert_eq!(
            (reason, message.as_str()),
            (PlaylistRefusalReason::WrongKind, SMART)
        );

        let other_marks = EntryMarks {
            live: marks.live + 1,
            ..marks
        };
        let mut other_entries = entries.clone();
        other_entries.pop_first();
        for before in [
            Before {
                entries: &entries,
                marks: &other_marks,
                counter,
            },
            Before {
                entries: &other_entries,
                marks: &marks,
                counter,
            },
            Before {
                entries: &entries,
                marks: &marks,
                counter: counter.map(|c| c - 1),
            },
        ] {
            let Stop::Failed {
                error,
                library_changed,
                ..
            } = member_failed(lib, &smart, what, ids::PEAK, &tracks, &before)
            else {
                panic!("refused though the copy changed");
            };
            assert!(library_changed);
            assert_eq!(
                error.message,
                format!(
                    "{what}: upstream refused: {SMART}; the copy's track entries or update \
                     counter changed"
                )
            );
        }
        let overflow = rbl_db::DbError::WriteRefused("local update counter overflow".into());
        let before = Before {
            entries: &entries,
            marks: &marks,
            counter,
        };
        let Stop::Failed {
            error,
            library_changed,
            ..
        } = member_failed(lib, &overflow, what, ids::PEAK, &tracks, &before)
        else {
            panic!("an overflow refused");
        };
        assert!(library_changed);
        assert_eq!(
            error.message,
            format!("{what}: upstream refused: local update counter overflow")
        );
    }

    /// `written`, a member edit's, claimed otherwise by `f`.
    fn claim(written: &Written, f: &dyn Fn(&mut MembersDone)) -> Written {
        let mut claimed = written.clone();
        let Done::Members(done) = &mut claimed.done else {
            panic!("{:?}", claimed.done);
        };
        f(done);
        claimed
    }

    // A member edit's read-back: after each change made, claims that do
    // not match what the call did (another track, another count,
    // upstream's own account otherwise, the counter, an entry claimed as
    // it is now). Each is `failed`, `internal`, `library_changed: true`.

    /// An add's read-back.
    #[test]
    fn an_add_that_does_not_read_back_fails() {
        let (_dir, master) = library();
        check_target(&master, &plain()).unwrap();
        let written = write(
            &master,
            &add(ids::LOOSE, &["10006", "10003", "10007"], false),
            granted().passphrase.as_ref(),
        )
        .unwrap();
        let (out, _) = read_back(&master, &granted(), &written).unwrap();
        assert_eq!(
            (out.rows, out.changed, out.op),
            (2, true, PlaylistOp::AddTracks)
        );
        fails(
            &master,
            &claim(&written, &|d| d.tracks.swap(0, 2)),
            "not `10007` numbered 3 in the playlist `900005`",
        );
        fails(
            &master,
            &claim(&written, &|d| {
                d.edit = MemberEdit::Add {
                    allow_duplicates: true,
                }
            }),
            "3 were asked",
        );
        fails(&master, &claim(&written, &|d| d.rows = 3), "counts 3 rows");
        fails(
            &master,
            &claim(&written, &|d| {
                d.added.pop();
            }),
            "upstream names",
        );
        fails(&master, &claim(&written, &|d| d.usn -= 1), "above the");
        fails(
            &master,
            &claim(&written, &|d| d.content.live += 1),
            "a track changed",
        );
        let mut counted = written.clone();
        counted.marks.rows += 1;
        fails(&master, &counted, "djmdSongPlaylist reads");
    }

    /// A remove's read-back (both entries of `10000` in Warm-up).
    #[test]
    fn a_remove_that_does_not_read_back_fails() {
        let (_dir, master) = library();
        let written = write(
            &master,
            &remove(ids::WARM_UP, &["10000", "10011"]),
            granted().passphrase.as_ref(),
        )
        .unwrap();
        let (out, _) = read_back(&master, &granted(), &written).unwrap();
        assert_eq!(
            (out.rows, out.changed, out.not_in_playlist.clone()),
            (3, true, Some(vec!["10011".to_string()]))
        );
        fails(
            &master,
            &claim(&written, &|d| d.tracks = vec!["10001".into()]),
            "upstream's remove took out 2 track entries, not the 1",
        );
        fails(
            &master,
            &claim(&written, &|d| d.usn += 1),
            "after the edit the update counter",
        );
        // An entry claimed as it is now: its number did not move.
        let copy = LibraryCopy::open(
            &master,
            &LibraryOptions {
                passphrase: Some(FIXTURE_PASSPHRASE.into()),
                ..LibraryOptions::default()
            },
        )
        .unwrap();
        let now = read::entry_rows(&copy.db, ids::WARM_UP).unwrap();
        fails(
            &master,
            &claim(&written, &|d| {
                let kept = "fixture-song-900002-1".to_string();
                d.entries.insert(kept.clone(), now[&kept].clone());
            }),
            "the track entries written are",
        );
    }

    /// A reorder's read-back.
    #[test]
    fn a_reorder_that_does_not_read_back_fails() {
        let (_dir, master) = library();
        let written = write(
            &master,
            &reorder(ids::PEAK, &["10005", "10011"]),
            granted().passphrase.as_ref(),
        )
        .unwrap();
        let (out, _) = read_back(&master, &granted(), &written).unwrap();
        assert_eq!((out.rows, out.changed), (4, true));
        fails(
            &master,
            &claim(&written, &|d| d.tracks = vec!["10002".into()]),
            "after the reorder the playlist starts",
        );
        fails(
            &master,
            &claim(&written, &|d| d.rows = 3),
            "upstream's reorder numbered 3 track entries, not the playlist's 4",
        );
        fails(
            &master,
            &claim(&written, &|d| d.edit = MemberEdit::Remove),
            "upstream's remove took out 4 track entries, not the 1 of those",
        );
        // The entries before claimed in another order (two numbers
        // swapped): the rest is not in its order.
        fails(
            &master,
            &claim(&written, &|d| {
                let no = |d: &MembersDone, id: &str| d.entries[id].track_no.clone();
                let (first, second) = (
                    no(d, "fixture-song-900003-0"),
                    no(d, "fixture-song-900003-1"),
                );
                d.entries.get_mut("fixture-song-900003-0").unwrap().track_no = second;
                d.entries.get_mut("fixture-song-900003-1").unwrap().track_no = first;
            }),
            "the playlist's other entries are [`fixture-song-900003-0`, \
             `fixture-song-900003-1`, `fixture-song-900003-2`], not [`fixture-song-900003-1`, \
             `fixture-song-900003-0`, `fixture-song-900003-2`] in their order",
        );
        // A node of the tree claimed otherwise before: the edit changed it.
        let mut renamed = written.clone();
        renamed.tree.rows.get_mut(ids::LOOSE).unwrap().name = Some("Other".into());
        fails(
            &master,
            &renamed,
            "the playlist tree's row `900005` changed, though the edit does not touch it",
        );
    }

    /// A remove that finds nothing writes nothing, however the playlist is
    /// numbered: its read-back expects every entry row as it was. A
    /// renumbering it did not make (an entry claimed numbered otherwise
    /// before) fails, though that entry would pass as one numbered again.
    #[test]
    fn a_remove_that_found_nothing_reads_back_nothing_written() {
        let (_dir, master) = library();
        let written = write(
            &master,
            &remove(ids::PEAK, &["10011"]),
            granted().passphrase.as_ref(),
        )
        .unwrap();
        let (out, _) = read_back(&master, &granted(), &written).unwrap();
        assert_eq!((out.rows, out.changed), (0, false));
        fails(
            &master,
            &claim(&written, &|d| {
                let row = d.entries.get_mut("fixture-song-900003-3").unwrap();
                row.track_no = Some("9".into());
                row.usn = Some("999".into());
            }),
            "after the remove, which found nothing to take out, the track entries \
             [`fixture-song-900003-3`] changed",
        );
    }

    /// Live entries numbered 1 to n, in order; anything else names the
    /// numbers.
    #[test]
    fn entries_must_be_numbered_from_one() {
        let live = |nos: &[i64]| -> Vec<Live> {
            nos.iter()
                .enumerate()
                .map(|(at, no)| Live {
                    id: format!("e{at}"),
                    track: format!("{}", 100 + at),
                    no: *no,
                })
                .collect()
        };
        assert!(numbered_from_one(&live(&[]), "remove").is_ok());
        assert!(numbered_from_one(&live(&[1, 2, 3]), "remove").is_ok());
        for (nos, says) in [
            (&[0, 1, 2][..], "numbered [`0`, `1`, `2`], not 1 to 3"),
            (&[1, 3], "numbered [`1`, `3`], not 1 to 2"),
            (&[1, 1], "numbered [`1`, `1`], not 1 to 2"),
            (
                &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 12, 13],
                "numbered [`1`, `2`, `3`, `4`, `5`, `6`, `7`, `8`, `9`, `10`, and 2 more], not 1 \
                 to 12",
            ),
        ] {
            let Err(Stop::Failed { error, .. }) = numbered_from_one(&live(nos), "reorder") else {
                panic!("{nos:?} taken");
            };
            assert!(error.message.contains(says), "{}", error.message);
        }
    }

    /// The rest in their order before: entries that shared a number may
    /// come in either order; one out of order, one missing or one more is
    /// a failure.
    #[test]
    fn the_rest_must_keep_their_order() {
        let at = |id: &str, no: i64| Live {
            id: id.into(),
            track: format!("t{id}"),
            no,
        };
        let (a, b, c) = (at("a", 1), at("b", 1), at("c", 5));
        let kept = [&a, &b, &c];
        let renumbered = |ids: &[&str]| -> Vec<Live> {
            ids.iter()
                .enumerate()
                .map(|(n, id)| at(id, i64::try_from(n + 1).unwrap()))
                .collect()
        };
        assert!(in_their_order(&renumbered(&["a", "b", "c"]), &kept, "remove").is_ok());
        assert!(in_their_order(&renumbered(&["b", "a", "c"]), &kept, "remove").is_ok());
        for ids in [
            &["c", "a", "b"][..],
            &["a", "c", "b"],
            &["a", "b"],
            &["a", "b", "c", "d"],
            &["a", "b", "d"],
        ] {
            assert!(
                in_their_order(&renumbered(ids), &kept, "remove").is_err(),
                "{ids:?} taken"
            );
        }
    }
}
