//! `edit_playlist` (feature `write`): one change to the playlist tree of a
//! library copy (a playlist or folder made, one renamed, one deleted with
//! everything under it), through the call upstream's app makes for it, read
//! back.
//!
//! The steps are `docs/library-edits.md` (*Playlists*), numbered as there.
//! The library does not change before step 7, and every refusal is made
//! before it; from step 7 on a failure is `failed` with `library_changed:
//! true`. Upstream's refusal of a node that is not live is told apart by its
//! message, pinned against upstream's source (`messages_are_upstreams`);
//! any other refusal is a failure.
//!
//! The writes are upstream's: `Writer::create_with_undo`,
//! `rename_with_undo` and `delete_playlist_with_undo`. What each returns
//! for Undo is read (a delete's rows) and dropped: no Undo is kept. A create
//! at an index is two upstream transactions (the node, then the move to its
//! place): a failure in the second leaves the node in the copy, last, which
//! the failure names. A rename to the name the node has is not called, as
//! upstream's app does not call it. The SDK writes no SQL of its own.
//!
//! What upstream's crate would write and its app never sends is refused
//! first: a child under a playlist or an intelligent playlist (the crate
//! checks only that the parent exists), and a name the app never sends
//! (empty, a control character, white space it trims at either end). So is
//! a change upstream's call does not survive in a damaged tree: a delete
//! whose walk of the nodes under it would not end (parents that loop), a
//! create at an index whose parents upstream's move cannot walk to the top
//! (a loop, a `ParentID` that is not text, past the 256 rows it walks: it
//! fails after making the node), and a rename of a node whose name is not
//! stored as text (upstream reads the old name first, and fails).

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
/// under it), through the call upstream's app makes for it, and reads the
/// copy back through a fresh private copy before it answers.
///
/// Ids are the library reads' (`LibraryCopy::playlists`). A create's parent
/// must be a live folder (`None` is the top of the tree): a playlist or an
/// intelligent playlist is refused (`wrong_kind`), as upstream's app never
/// puts a node in one, though upstream's crate would. A name is stored as
/// given, but one upstream's app never sends is refused (`invalid_value`):
/// empty, holding a control character, or with white space at either end;
/// a repeated name is taken, as the app takes it. A rename to the name the
/// node has writes nothing (`changed: false`, `rows: 0`), as the app calls
/// nothing for it. A delete takes the node, every node under
/// it and every track entry of each out of the tree, as upstream's app's
/// Delete does; the tracks stay in the collection. There is no Undo: the
/// way back is the copy the caller keeps.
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
        PlaylistChange::Rename { id, .. } | PlaylistChange::Delete { id } => {
            (Some(id.clone()), None)
        }
    }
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

    /// The message part the SDK tells upstream's refusal apart by is in
    /// upstream's source, in the format strings that make it for a parent
    /// and for a node. The behaviour is pinned too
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
}
