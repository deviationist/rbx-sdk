//! `reload_tags` (feature `write`): rekordbox's Reload Tag on one track of a
//! library copy, through the call upstream's app makes for it, read back.
//!
//! The steps are `docs/library-edits.md` (*Reload Tag*), numbered as there.
//! The library does not change before step 7, and every refusal is made
//! before it; every refusal about the track's file (and the share guard of
//! a track with no artwork) is made twice: through a private copy before
//! anything is opened for writing (step 3), and again in upstream's
//! writer's session (step 5), on the handle upstream's call uses, so the
//! file checked is the file read. From step 7 on a failure is `failed` with
//! `library_changed: true`, but for upstream's own refusals before its
//! transaction, told apart by their messages (each pinned against
//! upstream's source, `messages_are_upstreams`) and taken as refusals only
//! when a reread in the session shows that nothing moved.
//!
//! The one write is upstream's `Writer::reload_tags_with_undo`, the call
//! upstream's app's Reload Tag makes (`src-tauri/src/commands.rs:4362`);
//! the edits it returns are counted, then dropped (no Undo is kept). The
//! SDK writes no SQL of its own here: what it reads before and after are
//! SELECTs (`read.rs`). The audio file is only read: upstream's own tag
//! read (`rbl_db::import::read_tags`, the tags without the picture, which
//! opens it read-only), for a track with no artwork its picture, and its
//! size, modification time and SHA-256 before and after; no tag writer is
//! called. The read-back checks the row against the tags upstream's read
//! gave (`check_against_tags`). For a track with no artwork upstream may file the file's
//! picture in the share while its transaction is open; the share guard,
//! the listing and the read-back of those files are the artwork edit's
//! (`artwork.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rbl_db::import::{ImportError, TrackTags};
use rbl_db::write::Writer;

use super::artwork::{self, Filed, Listing, ShareReport};
use super::model::{
    EditRefusalReason, EditTrackOptions, FieldValue, NewLookupRow, ReloadChange, ReloadCover,
    ReloadFailure, ReloadOutcome, ReloadRefusal, Reloaded, WrittenFile,
};
use super::read::{self, TableMark};
use super::target::{self, folder_of, sidecar_names, Checks, READ_ONLY_MESSAGE};
use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::library::apps::apps_running;
use crate::library::copy::LibraryCopy;
use crate::library::importable::is_importable;
use crate::library::model::{LibraryOptions, RunningApp, WriteChecks};
use crate::library::open::{self, guard};
use crate::library::share_check::{share_check, ShareProblem, ShareReason};
use crate::path_map::PathMap;
use crate::sha256::{sha256_hex, sha256_hex_reader};
use crate::version::EDIT_SCHEMA_VERSION;

// Upstream's refusals in `reload_tags_with_undo`
// (`crates/rbl-db/src/write.rs`), each made before its transaction: no live
// track (`no track <id>`), and its tag read's errors as their text
// (`rbl_db::import::ImportError`, `crates/rbl-db/src/import.rs`). Pinned
// against upstream's source (`messages_are_upstreams`): a bump that rewords
// one fails the canary's write run instead of passing it as a failure.
/// `no track <id>`.
const NO_TRACK: &str = "no track ";
/// `<path> is not a file` (`ImportError::NotAFile`).
const NOT_A_FILE: &str = " is not a file";
/// `"<ext>" is not a format rekordbox plays` (`ImportError::UnsupportedFormat`).
const NOT_A_FORMAT: &str = " is not a format rekordbox plays";
/// `could not read <path>: <reason>` (`ImportError::Unreadable`).
const COULD_NOT_READ: &str = "could not read ";

/// The lookup tables a reload may add rows to, each with its name column,
/// in the order `new_rows` lists them.
const LOOKUPS: [(&str, &str); 5] = [
    ("djmdArtist", "Name"),
    ("djmdAlbum", "Name"),
    ("djmdGenre", "Name"),
    ("djmdLabel", "Name"),
    ("djmdKey", "ScaleName"),
];

/// The columns of the track's row a reload may write, in the order upstream
/// writes them: the reload set (`docs/library-edits.md`, *Reload Tag*).
const RELOAD_SET: [&str; 20] = [
    "FileType",
    "Title",
    "Commnt",
    "Subtitle",
    "Lyricist",
    "ISRC",
    "ArtistID",
    "GenreID",
    "LabelID",
    "OrgArtistID",
    "ComposerID",
    "RemixerID",
    "AlbumID",
    "KeyID",
    "ReleaseYear",
    "ReleaseDate",
    "TrackNo",
    "DiscNo",
    "BPM",
    "ImagePath",
];

/// What upstream stamps on every column it writes.
const BOOKKEEPING: [&str; 2] = ["rb_local_usn", "updated_at"];

/// The row's columns that name a lookup row, and the table each names.
const LOOKUP_COLUMNS: [(&str, &str); 8] = [
    ("ArtistID", "djmdArtist"),
    ("GenreID", "djmdGenre"),
    ("LabelID", "djmdLabel"),
    ("OrgArtistID", "djmdArtist"),
    ("ComposerID", "djmdArtist"),
    ("RemixerID", "djmdArtist"),
    ("AlbumID", "djmdAlbum"),
    ("KeyID", "djmdKey"),
];

/// The tables upstream's reload writes: the track's row, the update
/// counter's, and the five lookup tables. Every other table must be as it
/// was (the read-back's `tables_moved`).
const TABLES_WRITTEN: [&str; 7] = [
    "djmdContent",
    "agentRegistry",
    "djmdArtist",
    "djmdAlbum",
    "djmdGenre",
    "djmdLabel",
    "djmdKey",
];

/// A row as `read::content_row` and `read::table_rows` give it: each
/// column's value as its type and text, NULL as `None`.
type Row = BTreeMap<String, Option<String>>;
/// A table's rows by `rowid`.
type Rows = BTreeMap<i64, Row>;

/// Why the reload stopped.
#[derive(Debug)]
enum Stop {
    Refused {
        reason: EditRefusalReason,
        message: String,
        /// The file upstream reads, once known.
        file: Option<String>,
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
        file: None,
    }
}

/// A refusal about the track's file, naming it.
fn refuse_file(reason: EditRefusalReason, message: impl Into<String>, file: &str) -> Stop {
    Stop::Refused {
        reason,
        message: message.into(),
        file: Some(file.to_string()),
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

/// Reloads the tags of the live track `id` in the library copy `master_db`
/// from its file, as rekordbox's Reload Tag does, through upstream's
/// `reload_tags_with_undo` (the call upstream's app's Reload Tag makes), and
/// reads the copy back through a fresh private copy before it answers.
///
/// **The file** is the track's stored path as the library resolves it on
/// this machine (rekordbox's drive substitution, a cloud track's copy here),
/// the one upstream reads, never the path map's `local_path`: a track whose
/// file is not a regular file here is refused (`file_unreachable`) before
/// anything is opened for writing, the message naming the map's
/// `local_path` when the map covers the file. A file of a format upstream
/// does not read is `unsupported_format`, one whose tags cannot be read
/// `unreadable`. The file is only read, never written: its size,
/// modification time and SHA-256 are read back.
///
/// **What it writes**, as upstream does: every column the file's tags fill
/// (the title at least: a file with no title tag gives its file name), each
/// with an update number of its own, also when its value stays (so the row
/// is written even when nothing changes: `changed: false`); a new lookup row
/// for a name the library does not have (`new_rows`), a key the library
/// holds under another name included (`8A` where it has `Am`), as upstream's
/// app makes it; the BPM only for a track with no analysis; and, for a track
/// with no artwork, the file's picture filed in the share (`cover`,
/// `artwork_files`), which needs the copy's share folder and its share guard
/// (`share_missing`, `target_unsafe`) before anything is written.
///
/// The target is a copy the caller owns, never the installed library. With
/// `options.access` read-only (the default) the answer is `refused`
/// (`read_only_mode`) before anything is looked at. The write checks refuse
/// a library whose folder holds the database's sidecar files
/// (`not_at_rest`) and any write while rekordbox, its agent or rbxport runs
/// on this machine (`app_running`), unless `options.override_write_checks`
/// is set. See `docs/library-edits.md`, *Reload Tag*.
#[must_use]
pub fn reload_tags(master_db: &Path, id: &str, options: &EditTrackOptions) -> ReloadOutcome {
    if options.access == AccessMode::ReadOnly {
        return outcome(
            id,
            Err(refuse(EditRefusalReason::ReadOnlyMode, READ_ONLY_MESSAGE)),
            ShareReport::untouched(),
        );
    }
    let installed = match open::detect_installed() {
        Ok(found) => found,
        Err(e) => {
            return outcome(id, Err(fail_library(&e, false)), ShareReport::untouched());
        }
    };
    reload_with(master_db, id, options, &installed, &apps_running)
}

/// [`reload_tags`] past the access check, with the installed library's
/// paths and the process check given (a test names them without touching
/// the environment or the machine's processes).
///
/// Every upstream call is guarded at its step, so a panic there is `failed`
/// with what the step knows of the library. A panic anywhere else is caught
/// here too: `failed`, `internal`, and `library_changed: true`, since where
/// it happened is not known. Nothing unwinds out of `reload_tags`.
///
/// A failure that may have changed the library reports what it left in the
/// share: for a track with no artwork the share's artwork folder is listed
/// again and compared with the listing taken before upstream's call
/// (`share_changed`, `share_files`).
pub(crate) fn reload_with(
    master_db: &Path,
    id: &str,
    options: &EditTrackOptions,
    installed: &[PathBuf],
    apps: &dyn Fn() -> Vec<RunningApp>,
) -> ReloadOutcome {
    let checks = Checks {
        installed,
        apps,
        overriding: options.override_write_checks,
    };
    let mut seen = Seen::Nothing;
    let result = caught(|| run(master_db, id, options, &checks, &mut seen));
    let report = match &result {
        Err(Stop::Failed {
            library_changed: true,
            ..
        }) => seen.report(&folder_of(master_db).join("share")),
        _ => ShareReport::untouched(),
    };
    outcome(id, result, report)
}

/// What was seen of the share before upstream's call, for a failure's
/// report.
#[derive(Debug)]
enum Seen {
    /// Nothing yet: the call was not reached.
    Nothing,
    /// The track had artwork: upstream's reload files no picture for it.
    HasArtwork,
    /// The track had none: the share's artwork folder as listed right
    /// before the call.
    Listed(Listing),
}

impl Seen {
    /// What a failure that may have changed the library left in the share
    /// (decision 6: reported, never removed).
    fn report(&self, share: &Path) -> ShareReport {
        match self {
            Self::Nothing => ShareReport::unknown(),
            Self::HasArtwork => ShareReport::untouched(),
            Self::Listed(before) => artwork::after_failure(share, before),
        }
    }
}

/// Runs a reload; a panic that escaped every step's own guard is `failed`
/// (`internal`) with `library_changed: true`.
fn caught(reload: impl FnOnce() -> Result<Reloaded, Stop>) -> Result<Reloaded, Stop> {
    guard("reloading the tags", reload).unwrap_or_else(|e| Err(fail_library(&e, true)))
}

fn outcome(id: &str, result: Result<Reloaded, Stop>, share: ShareReport) -> ReloadOutcome {
    match result {
        Ok(reloaded) => ReloadOutcome::Reloaded(reloaded),
        Err(Stop::Refused {
            reason,
            message,
            file,
        }) => ReloadOutcome::Refused(ReloadRefusal {
            schema_version: EDIT_SCHEMA_VERSION,
            id: id.to_string(),
            reason,
            message,
            file,
        }),
        Err(Stop::Failed {
            error,
            library_changed,
        }) => ReloadOutcome::Failed(ReloadFailure {
            schema_version: EDIT_SCHEMA_VERSION,
            id: id.to_string(),
            error,
            library_changed,
            share_changed: share.changed,
            share_files: share.files,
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

/// The share guard (`share_check`), the same code as the public read and
/// the artwork set's guard.
fn share_refusal(problem: ShareProblem, file: &str) -> Stop {
    let reason = match problem.reason {
        ShareReason::ShareMissing => EditRefusalReason::ShareMissing,
        ShareReason::TargetUnsafe => EditRefusalReason::TargetUnsafe,
    };
    refuse_file(reason, problem.message, file)
}

/// Step 3, the id: a number in its own decimal spelling, as the library
/// reads address a track. Another id could be reloaded but not read back,
/// so it is refused before anything is opened.
fn check_id(id: &str) -> Result<(), Stop> {
    if id.parse::<u64>().is_ok_and(|n| n.to_string() == id) {
        return Ok(());
    }
    Err(refuse(
        EditRefusalReason::NotFound,
        format!(
            "the id `{id}` is not a number: the library reads cannot address such a track, so \
             the reload could not be read back"
        ),
    ))
}

fn no_track(id: &str) -> Stop {
    refuse(
        EditRefusalReason::NotFound,
        format!("no live track has the id `{id}`"),
    )
}

/// The refusal of a file that is not a regular file here: it names the
/// path upstream reads and, when the path map covers it, the map's
/// `local_path`, which a reload does not read.
fn unreachable(file: &str, map: Option<&PathMap>) -> Stop {
    unreachable_because(file, map, "")
}

/// [`unreachable`] with `why` said after "not a file here".
fn unreachable_because(file: &str, map: Option<&PathMap>, why: &str) -> Stop {
    let mapped = map
        .and_then(|m| m.map_path(file))
        .map_or_else(String::new, |local| {
            format!(
                "; the path map gives {} for it, which is not read: Reload Tag reads the path the \
             library resolves on this machine; the path map is not used",
                local.path
            )
        });
    refuse_file(
        EditRefusalReason::FileUnreachable,
        format!(
            "Reload Tag reads {file} (the path the library resolves on this machine), and it is \
             not a file here{why}{mapped}"
        ),
        file,
    )
}

/// Steps 3 and 5: the file upstream would read for the track, checked as
/// its read checks it, then its tags read with upstream's own read
/// (`rbl_db::import::read_tags`, the tags only, without the picture, as
/// upstream's reload reads them). `file` is the stored path as the library
/// resolves it. Refused: no stored path, a path that is not absolute here
/// (it would be read from the process's working directory; decision 11),
/// not a regular file here once links are followed (`file_unreachable`);
/// not a format upstream reads (`unsupported_format`); tags that cannot be
/// read (`unreadable`). Gives the tags upstream's read found.
fn check_file(id: &str, file: &str, map: Option<&PathMap>) -> Result<TrackTags, Stop> {
    if file.is_empty() {
        return Err(refuse_file(
            EditRefusalReason::FileUnreachable,
            format!("the track {id} has no stored path: Reload Tag has no file to read"),
            file,
        ));
    }
    let path = Path::new(file);
    if !path.is_absolute() {
        return Err(unreachable_because(
            file,
            map,
            ": it is not an absolute path here (a library made on another system, such as a \
             Windows one's `C:/…`), so it would be read from the working directory",
        ));
    }
    if !fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(unreachable(file, map));
    }
    if !is_importable(path) {
        return Err(refuse_file(
            EditRefusalReason::UnsupportedFormat,
            format!("{file} is not a format rekordbox plays: Reload Tag reads none but those"),
            file,
        ));
    }
    let read = guard("reading the tags", || rbl_db::import::read_tags(path))
        .map_err(|e| fail_library(&e, false))?;
    read.map_err(|e| match e {
        ImportError::NotAFile(_) => unreachable(file, map),
        ImportError::UnsupportedFormat { .. } => refuse_file(
            EditRefusalReason::UnsupportedFormat,
            format!("{file} is not a format rekordbox plays: {e}"),
            file,
        ),
        ImportError::Unreadable { reason, .. } => refuse_file(
            EditRefusalReason::Unreadable,
            format!("the tags of {file} cannot be read: {reason}"),
            file,
        ),
    })
}

/// Whether the row shows artwork, as upstream's reload asks before it
/// files a picture: `ImagePath` is neither NULL nor `""`
/// (`COALESCE(ImagePath, '') = ''`; a NULL is `None`, `""` is `text:`).
fn has_artwork(row: &Row) -> bool {
    !matches!(row.get("ImagePath"), None | Some(None))
        && row.get("ImagePath") != Some(&Some("text:".to_string()))
}

/// Step 3's last part, before anything is opened for writing: what must
/// exist, through a private copy of the library. The track is live
/// (`not_found`), its file is reachable, of a format upstream reads, and
/// its tags read (`check_file`), and, for a track with no artwork, the
/// share guard. Step 5 checks all of it again in upstream's writer's
/// session.
fn look_before(master_db: &Path, id: &str, options: &EditTrackOptions) -> Result<(), Stop> {
    let library_options = LibraryOptions {
        passphrase: options.passphrase.clone(),
        ..LibraryOptions::default()
    };
    let copy = LibraryCopy::open(master_db, &library_options).map_err(|e| match e {
        LibraryError::InstalledLibrary(m) => refuse(EditRefusalReason::TargetUnsafe, m),
        other => fail_library(&other, false),
    })?;
    let lib = &copy.db;
    let what = "reading the stored path";
    let stored = guard(what, || lib.stored_path(id))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?
        .ok_or_else(|| no_track(id))?;
    let paths = guard("reading the library's path settings", || lib.track_paths())
        .map_err(|e| fail_library(&e, false))?;
    let file = guard("resolving the stored path", || paths.resolve(&stored))
        .map_err(|e| fail_library(&e, false))?;
    check_file(id, &file, options.path_map.as_ref())?;
    let row = read::content_row(lib, id).map_err(|e| fail_library(&e, false))?;
    if !has_artwork(&row) {
        share_check(master_db).map_err(|p| share_refusal(p, &file))?;
    }
    Ok(())
}

/// The audio file as the read-back compares it: what a write to it would
/// change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AudioFacts {
    size: u64,
    /// The modification time, in nanoseconds since the epoch (negative
    /// before it).
    mtime_ns: i128,
    sha256: String,
}

impl AudioFacts {
    /// Reads them, following links as upstream's read does. Only reads.
    fn of(file: &str) -> io::Result<Self> {
        let path = Path::new(file);
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(io::Error::other("it is not a regular file"));
        }
        let mtime = meta.modified()?;
        let mtime_ns = match mtime.duration_since(std::time::UNIX_EPOCH) {
            Ok(after) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
            Err(before) => -i128::try_from(before.duration().as_nanos()).unwrap_or(i128::MAX),
        };
        let opened = fs::File::open(path)?;
        if !opened.metadata()?.is_file() {
            return Err(io::Error::other("it is not a regular file"));
        }
        let (size, sha256) = sha256_hex_reader(&opened)?;
        if size != meta.len() {
            return Err(io::Error::other(format!(
                "{size} bytes were read of a file of {} bytes",
                meta.len()
            )));
        }
        Ok(Self {
            size,
            mtime_ns,
            sha256,
        })
    }
}

/// What the share held before upstream's call, for the read-back.
#[derive(Debug, Clone)]
enum CoverBefore {
    /// The track had artwork: upstream's reload looks at no picture.
    HasArtwork,
    /// The track had none.
    NoArtwork {
        share: PathBuf,
        /// The share's artwork folder right before the call.
        listing: Listing,
        /// The file's picture (`tags::read_artwork`): front cover first,
        /// else the first, as upstream picks it.
        picture: Option<Vec<u8>>,
    },
}

/// What the writer's session read around upstream's call.
#[derive(Debug)]
struct Written {
    title: String,
    stored_path: String,
    /// The file upstream read.
    file: String,
    /// The track's row before and after the call, every column.
    row_before: Row,
    row_after: Row,
    /// Every row of the five lookup tables before the call.
    lookups_before: BTreeMap<&'static str, Rows>,
    /// A mark of every table the call is not expected to change.
    others: BTreeMap<String, TableMark>,
    /// `djmdContent`'s highest `rb_local_usn` before the call.
    content_top: Option<i64>,
    audio: AudioFacts,
    /// The file's tags as upstream's read gave them before the call: what
    /// its reload writes from.
    tags: TrackTags,
    cover: CoverBefore,
    /// Upstream's count of the columns it wrote.
    upstream_count: usize,
    /// How many edits upstream returned: one per column whose value
    /// changed.
    edit_count: usize,
}

/// Every row of the five lookup tables, on any connection to the library.
fn lookup_rows(lib: &rbl_db::Library) -> Result<BTreeMap<&'static str, Rows>, LibraryError> {
    LOOKUPS
        .iter()
        .map(|(table, _)| Ok((*table, read::table_rows(lib, table)?)))
        .collect()
}

/// Upstream's refusal `message` as the reload's reason: its pinned
/// messages, each for the file it read (`file`) or the track (`id`). `None`
/// for any other message.
fn upstream_refusal(id: &str, file: &str, message: &str) -> Option<EditRefusalReason> {
    if message == format!("{NO_TRACK}{id}") {
        return Some(EditRefusalReason::NotFound);
    }
    let shown = Path::new(file).display().to_string();
    if message == format!("{shown}{NOT_A_FILE}") {
        return Some(EditRefusalReason::FileUnreachable);
    }
    if message.ends_with(NOT_A_FORMAT) && message.starts_with('"') {
        return Some(EditRefusalReason::UnsupportedFormat);
    }
    if message.starts_with(&format!("{COULD_NOT_READ}{shown}: ")) {
        return Some(EditRefusalReason::Unreadable);
    }
    None
}

/// After upstream refused: whether the session shows that nothing moved,
/// the track's row, every table's mark, the update counter and, for a track
/// with no artwork, the share's artwork folder. Upstream refuses before its
/// transaction, so it is; anything else is a failure.
fn nothing_moved(
    writer: &Writer,
    id: &str,
    row_before: &Row,
    marks_before: &BTreeMap<String, TableMark>,
    counter_before: Option<i64>,
    cover: &CoverBefore,
) -> Result<(), Stop> {
    let lib = writer.library();
    let row = read::content_row(lib, id).map_err(|e| fail_library(&e, true))?;
    let marks = read::table_marks(lib, &[]).map_err(|e| fail_library(&e, true))?;
    let counter = read::update_counter(lib).map_err(|e| fail_library(&e, true))?;
    let mut moved = read::tables_moved(marks_before, &marks);
    if &row != row_before {
        moved.push(format!("the track {id}'s row"));
    }
    if counter != counter_before {
        moved.push("the update counter".to_string());
    }
    if !moved.is_empty() {
        return Err(broken(format!(
            "upstream refused the reload, but {} moved",
            moved.join(", ")
        )));
    }
    if let CoverBefore::NoArtwork { share, listing, .. } = cover {
        artwork::unchanged(share, listing, "upstream's refusal").map_err(broken)?;
    }
    Ok(())
}

/// Steps 4 to 8: everything that writes, and what the writer's session
/// reads around it. `seen` receives what the share held before upstream's
/// call, for a failure's report.
#[allow(clippy::too_many_lines)] // the steps in order, as documented
fn write(
    master_db: &Path,
    id: &str,
    options: &EditTrackOptions,
    seen: &mut Seen,
) -> Result<Written, Stop> {
    // Step 4.
    let passphrase = match options.passphrase.as_ref() {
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
        // Where upstream files a track's cover, for a track with no artwork.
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

    // Step 5.
    let live = guard("looking the track up", || writer.has_track(id))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db("looking the track up", &e, false))?;
    if !live {
        return Err(no_track(id));
    }
    let what = "reading the stored path";
    let stored = guard(what, || writer.library().stored_path(id))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?
        .ok_or_else(|| no_track(id))?;
    // The handle upstream's call resolves the path with.
    let paths = guard("reading the library's path settings", || {
        writer.library().track_paths()
    })
    .map_err(|e| fail_library(&e, false))?;
    let file = guard("resolving the stored path", || paths.resolve(&stored))
        .map_err(|e| fail_library(&e, false))?;
    let tags = check_file(id, &file, options.path_map.as_ref())?;
    let row_before =
        read::content_row(writer.library(), id).map_err(|e| fail_library(&e, false))?;
    let share = if has_artwork(&row_before) {
        None
    } else {
        Some(share_check(master_db).map_err(|p| share_refusal(p, &file))?)
    };

    // Step 6.
    let what = "reading the track";
    let title = guard(what, || writer.library().track_details(id))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?
        .map(|d| d.title)
        .ok_or_else(|| {
            fail(
                ErrorKind::Internal,
                format!("the track {id} has no details"),
                false,
            )
        })?;
    let lookups_before = lookup_rows(writer.library()).map_err(|e| fail_library(&e, false))?;
    let others = read::table_marks(writer.library(), &TABLES_WRITTEN)
        .map_err(|e| fail_library(&e, false))?;
    let marks_before =
        read::table_marks(writer.library(), &[]).map_err(|e| fail_library(&e, false))?;
    let counter_before =
        read::update_counter(writer.library()).map_err(|e| fail_library(&e, false))?;
    let content_top = read::content_marks(writer.library())
        .map_err(|e| fail_library(&e, false))?
        .top_usn;
    let audio = AudioFacts::of(&file).map_err(|e| {
        refuse_file(
            EditRefusalReason::Unreadable,
            format!("{file} cannot be read: {e}"),
            &file,
        )
    })?;
    // For a track with no artwork: the file's picture, the listing of the
    // share's artwork folder, then the share guard again, last, right
    // before the call.
    let cover = match share {
        None => {
            *seen = Seen::HasArtwork;
            CoverBefore::HasArtwork
        }
        Some(share) => {
            // As upstream: a picture that cannot be read is no picture (its
            // reload logs the error and goes on). Should upstream file one
            // all the same, the cover's read-back fails.
            let picture = crate::tags::read_artwork(Path::new(&file))
                .ok()
                .flatten()
                .map(|a| a.data);
            let listing = artwork::list(&share).map_err(|e| {
                refuse_file(
                    EditRefusalReason::TargetUnsafe,
                    format!(
                        "{} cannot be listed: {e}",
                        share.join(artwork::ARTWORK_FOLDER).display()
                    ),
                    &file,
                )
            })?;
            *seen = Seen::Listed(listing.clone());
            share_check(master_db).map_err(|p| share_refusal(p, &file))?;
            CoverBefore::NoArtwork {
                share,
                listing,
                picture,
            }
        }
    };

    // Step 7. From here on the library may have changed.
    let what = "reloading the tags";
    let called =
        guard(what, || writer.reload_tags_with_undo(id)).map_err(|e| fail_library(&e, true))?;
    let (columns_written, edits) = match called {
        Ok(found) => found,
        Err(rbl_db::DbError::WriteRefused(message)) => {
            let Some(reason) = upstream_refusal(id, &file, &message) else {
                return Err(fail(
                    ErrorKind::Internal,
                    format!("{what}: upstream refused: {message}"),
                    true,
                ));
            };
            nothing_moved(
                &writer,
                id,
                &row_before,
                &marks_before,
                counter_before,
                &cover,
            )?;
            return Err(refuse_file(reason, message, &file));
        }
        Err(e) => return Err(fail_db(what, &e, true)),
    };
    if let Some(other) = edits.iter().find(|e| e.content() != id) {
        return Err(broken(format!(
            "upstream's reload of {id} returned an edit of the track {}",
            other.content()
        )));
    }

    // Step 8.
    let row_after = read::content_row(writer.library(), id).map_err(|e| fail_library(&e, true))?;

    // Step 9 (its check is the read-back's first).
    drop(writer);
    Ok(Written {
        title,
        stored_path: stored.folder_path,
        file,
        row_before,
        row_after,
        lookups_before,
        others,
        content_top,
        audio,
        tags,
        cover,
        upstream_count: columns_written,
        edit_count: edits.len(),
    })
}

/// A stored value's text, without its type (`text:abc` is `abc`); a blob
/// stays `blob:<hex>`.
fn plain(value: Option<&Option<String>>) -> Option<String> {
    let typed = value?.as_ref()?;
    Some(match typed.split_once(':') {
        Some(("integer" | "text" | "real", rest)) => rest.to_string(),
        _ => typed.clone(),
    })
}

/// A stored value as an outcome gives it: an integer as a number, anything
/// else as its text, NULL as `None`.
fn stored(value: Option<&Option<String>>) -> Option<FieldValue> {
    let typed = value?.as_ref()?;
    Some(match typed.split_once(':') {
        Some(("integer", n)) => n
            .parse::<i64>()
            .map_or_else(|_| FieldValue::Text(n.to_string()), FieldValue::Integer),
        Some(("text" | "real", rest)) => FieldValue::Text(rest.to_string()),
        _ => FieldValue::Text(typed.clone()),
    })
}

/// The name column of a lookup table.
fn name_column(table: &str) -> &'static str {
    LOOKUPS
        .iter()
        .find(|(t, _)| *t == table)
        .map_or("Name", |(_, column)| column)
}

/// The name of the row whose `ID` is `id` in `rows`: a live one first.
fn name_of(rows: &Rows, table: &str, id: &str) -> Option<String> {
    let column = name_column(table);
    let matching: Vec<&Row> = rows
        .values()
        .filter(|r| plain(r.get("ID")).as_deref() == Some(id))
        .collect();
    matching
        .iter()
        .find(|r| plain(r.get("rb_local_deleted")).as_deref() == Some("0"))
        .or_else(|| matching.first())
        .and_then(|r| plain(r.get(column)))
}

/// The name of the live row whose `ID` is `id` in `rows`, as upstream's
/// lookups join live rows only; `None` when no live row has it.
fn live_name_of(rows: &Rows, table: &str, id: &str) -> Option<String> {
    let column = name_column(table);
    rows.values()
        .find(|r| {
            plain(r.get("ID")).as_deref() == Some(id)
                && plain(r.get("rb_local_deleted")).as_deref() == Some("0")
        })
        .and_then(|r| plain(r.get(column)))
}

/// A row's `rb_local_usn` as a number.
fn usn(row: &Row) -> Option<i64> {
    plain(row.get("rb_local_usn"))?.trim().parse().ok()
}

/// The columns whose value is not the one before (and those only one side
/// has), by name.
fn columns_moved(before: &Row, after: &Row) -> BTreeSet<String> {
    after
        .iter()
        .filter(|(column, value)| before.get(*column) != Some(*value))
        .map(|(column, _)| column.clone())
        .chain(
            before
                .keys()
                .filter(|column| !after.contains_key(*column))
                .cloned(),
        )
        .collect()
}

/// The names a new row of each lookup table may have: those the file's tags
/// give, as upstream takes them (trimmed, but the key, which is matched as
/// the tag spells it), and for an album the track's live album before
/// (upstream keeps its name when the tag gives an album artist and no
/// album; it reads the album through a join on live rows only).
fn expected_names(w: &Written) -> BTreeMap<&'static str, BTreeSet<String>> {
    let t = &w.tags;
    let trimmed = |values: &[&String]| -> BTreeSet<String> {
        values
            .iter()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .collect()
    };
    let mut albums = trimmed(&[&t.album]);
    if let Some(current) = plain(w.row_before.get("AlbumID"))
        .and_then(|album| live_name_of(&w.lookups_before["djmdAlbum"], "djmdAlbum", &album))
        .filter(|name| !name.is_empty())
    {
        albums.insert(current);
    }
    BTreeMap::from([
        (
            "djmdArtist",
            trimmed(&[
                &t.artist,
                &t.original_artist,
                &t.composer,
                &t.remixer,
                &t.album_artist,
            ]),
        ),
        ("djmdAlbum", albums),
        ("djmdGenre", trimmed(&[&t.genre])),
        ("djmdLabel", trimmed(&[&t.label])),
        (
            "djmdKey",
            std::iter::once(&t.key)
                .filter(|k| !k.is_empty())
                .cloned()
                .collect(),
        ),
    ])
}

/// The lookup tables' read-back: every row there before is as it was; each
/// new row is live, named by a value of the file's tags (a key exactly as
/// the tag spells it), and named by the track's row (or, an artist, as the
/// album artist of a new album, which must name an artist of the tag's
/// album artist). Gives the new rows, by table then id.
fn check_lookups(
    id: &str,
    w: &Written,
    after: &BTreeMap<&'static str, Rows>,
    row: &Row,
) -> Result<Vec<NewLookupRow>, Stop> {
    let expected = expected_names(w);
    let new_of = |table: &str| -> Vec<(i64, &Row)> {
        let before = &w.lookups_before[table];
        after[table]
            .iter()
            .filter(|(rowid, _)| !before.contains_key(*rowid))
            .map(|(rowid, r)| (*rowid, r))
            .collect()
    };
    let new_albums = new_of("djmdAlbum");
    let mut new_rows = Vec::new();
    for (table, column) in LOOKUPS {
        let before = &w.lookups_before[table];
        let now = &after[table];
        if let Some(rowid) = before.keys().find(|r| now.get(*r) != before.get(*r)) {
            return Err(broken(format!(
                "after the reload of {id} a {table} row there before (rowid {rowid}) changed or \
                 is gone: a reload only adds lookup rows"
            )));
        }
        let mut found = Vec::new();
        for (rowid, new) in new_of(table) {
            let Some(row_id) = plain(new.get("ID")) else {
                return Err(broken(format!(
                    "after the reload of {id} a new {table} row (rowid {rowid}) has no ID"
                )));
            };
            let name = plain(new.get(column)).unwrap_or_default();
            if plain(new.get("rb_local_deleted")).as_deref() != Some("0") {
                return Err(broken(format!(
                    "after the reload of {id} the new {table} row {row_id} is not live"
                )));
            }
            if !expected[table].contains(&name) {
                return Err(broken(format!(
                    "after the reload of {id} a new {table} row {row_id} is named `{name}`, \
                     which no tag of the file gives"
                )));
            }
            let by_track = LOOKUP_COLUMNS
                .iter()
                .filter(|(_, t)| *t == table)
                .any(|(c, _)| plain(row.get(*c)).as_deref() == Some(row_id.as_str()));
            let by_album = table == "djmdArtist"
                && new_albums
                    .iter()
                    .any(|(_, a)| plain(a.get("AlbumArtistID")).as_deref() == Some(&row_id));
            if !by_track && !by_album {
                return Err(broken(format!(
                    "after the reload of {id} a new {table} row {row_id} `{name}` is named by \
                     neither the track nor a new album"
                )));
            }
            found.push(NewLookupRow {
                table: table.to_string(),
                id: row_id,
                name,
            });
        }
        found.sort_by(|a, b| a.id.cmp(&b.id));
        new_rows.extend(found);
    }
    let album_artist = w.tags.album_artist.trim();
    for (_, album) in &new_albums {
        let Some(artist) = plain(album.get("AlbumArtistID")).filter(|a| !a.is_empty()) else {
            continue;
        };
        let named = after["djmdArtist"].values().any(|r| {
            plain(r.get("ID")).as_deref() == Some(artist.as_str())
                && plain(r.get("rb_local_deleted")).as_deref() == Some("0")
                && plain(r.get("Name")).as_deref() == Some(album_artist)
        });
        if !named {
            return Err(broken(format!(
                "after the reload of {id} a new album's AlbumArtistID {artist} names no live \
                 artist `{album_artist}` (the tag's album artist)"
            )));
        }
    }
    Ok(new_rows)
}

/// The columns the file's tags let upstream's reload write
/// (`reload_tags_with_undo`, `crates/rbl-db/src/write.rs`), each with the
/// value it writes when the SDK can name it from the tags alone:
/// `Some(value)` as `plain` gives it, `None` for a lookup column or the
/// artwork, checked their own way. The title always (the file name when
/// the tag has none); a text column, a lookup column, the album and the
/// key only when their tag is not empty, as upstream tests them
/// (untrimmed); a number when it is not 0; the release date when the tag
/// has one; `FileType` when the read confirmed an MP4 codec (an `.m4a`);
/// the BPM when the tag has one and the track had no analysis; `ImagePath`
/// only for a track with no artwork.
fn columns_the_tags_fill(w: &Written) -> BTreeMap<&'static str, Option<String>> {
    let t = &w.tags;
    let mut out = BTreeMap::new();
    if let Some(kind) = t.mp4_file_type {
        out.insert("FileType", Some(kind.to_string()));
    }
    for (column, value) in [
        ("Title", &t.title),
        ("Commnt", &t.comment),
        ("Subtitle", &t.subtitle),
        ("Lyricist", &t.lyricist),
        ("ISRC", &t.isrc),
    ] {
        if !value.is_empty() {
            out.insert(column, Some(value.clone()));
        }
    }
    for (column, value) in [
        ("ArtistID", &t.artist),
        ("GenreID", &t.genre),
        ("LabelID", &t.label),
        ("OrgArtistID", &t.original_artist),
        ("ComposerID", &t.composer),
        ("RemixerID", &t.remixer),
    ] {
        if !value.is_empty() {
            out.insert(column, None);
        }
    }
    if !t.album.is_empty() || !t.album_artist.is_empty() {
        out.insert("AlbumID", None);
    }
    if !t.key.is_empty() {
        out.insert("KeyID", None);
    }
    for (column, n) in [
        ("ReleaseYear", t.year),
        ("TrackNo", t.track_no),
        ("DiscNo", t.disc_no),
    ] {
        if n != 0 {
            out.insert(column, Some(n.to_string()));
        }
    }
    if let Some(date) = &t.release_date {
        out.insert("ReleaseDate", Some(date.clone()));
    }
    if let Some(bpm) = t.bpm_x100 {
        if without_analysis(&w.row_before) {
            out.insert("BPM", Some(bpm.to_string()));
        }
    }
    if matches!(w.cover, CoverBefore::NoArtwork { .. }) {
        out.insert("ImagePath", None);
    }
    out
}

/// The row after the reload, checked against the file's tags: no column
/// moved that the tags do not fill (`columns_the_tags_fill`), and each
/// column the tags fill holds what upstream writes from them: the tag's
/// text exactly, its number, its date; the six artist, genre and label
/// columns the live row named the trimmed tag (NULL for a tag of spaces
/// only, which upstream interns as no name); `KeyID` a live `djmdKey` row
/// whose `ScaleName` is the tag exactly; `AlbumID`, when it moved, a live
/// album of a name the tags give (`expected_names`).
fn check_against_tags(
    id: &str,
    w: &Written,
    moved: &BTreeSet<String>,
    row: &Row,
    lookups: &BTreeMap<&'static str, Rows>,
) -> Result<(), Stop> {
    let filled = columns_the_tags_fill(w);
    let stray: Vec<&str> = RELOAD_SET
        .iter()
        .copied()
        .filter(|c| moved.contains(*c) && !filled.contains_key(c))
        .collect();
    if !stray.is_empty() {
        return Err(broken(format!(
            "after the reload of {id} {} changed, though the file's tags fill none of them",
            stray.join(", ")
        )));
    }
    let t = &w.tags;
    let mismatch = |column: &str, now: Option<String>, want: &str| {
        broken(format!(
            "after the reload of {id} its {column} is {}, not {want} as the file's tags give",
            now.map_or_else(|| "NULL".to_string(), |v| format!("`{v}`"))
        ))
    };
    for (column, want) in &filled {
        let now = plain(row.get(*column));
        if let Some(want) = want {
            if now.as_deref() != Some(want.as_str()) {
                return Err(mismatch(column, now, &format!("`{want}`")));
            }
            continue;
        }
        let tag = match *column {
            "ArtistID" => &t.artist,
            "GenreID" => &t.genre,
            "LabelID" => &t.label,
            "OrgArtistID" => &t.original_artist,
            "ComposerID" => &t.composer,
            "RemixerID" => &t.remixer,
            "KeyID" => &t.key,
            _ => continue,
        };
        let table = LOOKUP_COLUMNS
            .iter()
            .find(|(c, _)| c == column)
            .map_or("djmdArtist", |(_, t)| *t);
        // `intern` takes the name trimmed; a key is looked up as spelled.
        let name = if *column == "KeyID" {
            tag.as_str()
        } else {
            tag.trim()
        };
        if name.is_empty() {
            if now.is_some() {
                return Err(mismatch(column, now, "NULL (the tag holds spaces only)"));
            }
            continue;
        }
        let named = now
            .as_deref()
            .and_then(|row_id| live_name_of(&lookups[table], table, row_id));
        if named.as_deref() != Some(name) {
            return Err(mismatch(
                column,
                now,
                &format!("the live {table} row named `{name}`"),
            ));
        }
    }
    if moved.contains("AlbumID") {
        let now = plain(row.get("AlbumID"));
        let named = now
            .as_deref()
            .and_then(|album| live_name_of(&lookups["djmdAlbum"], "djmdAlbum", album));
        if !named.is_some_and(|n| expected_names(w)["djmdAlbum"].contains(&n)) {
            return Err(mismatch(
                "AlbumID",
                now,
                "a live album of a name the tags give",
            ));
        }
    }
    Ok(())
}

/// Whether the row had no analysis, as upstream asks before it takes a
/// tag's BPM (`COALESCE(Analysed, 0) = 0 AND COALESCE(AnalysisDataPath,
/// '') = ''`).
fn without_analysis(row: &Row) -> bool {
    let analysed = row.get("Analysed").cloned().flatten();
    let path = row.get("AnalysisDataPath").cloned().flatten();
    matches!(analysed.as_deref(), None | Some("integer:0" | "real:0.0"))
        && matches!(path.as_deref(), None | Some("text:"))
}

/// The cover's read-back. A track that had artwork keeps its `ImagePath`
/// (`kept`). For one that had none: when `ImagePath` stays none, the share's
/// artwork folder is as listed before (`none`, or `passed_over` for a file
/// with a picture); when it names a path, the picture was a JPEG or PNG and
/// its files are the artwork edit's read-back (`written`): the listing
/// before plus the new folder, its three files, `artwork.<ext>` the
/// picture's bytes.
fn cover_read_back(
    id: &str,
    w: &Written,
    row: &Row,
) -> Result<(ReloadCover, Vec<WrittenFile>), Stop> {
    let before = w.row_before.get("ImagePath");
    let after = row.get("ImagePath");
    let (share, listing, picture) = match &w.cover {
        CoverBefore::HasArtwork => {
            if before != after {
                return Err(broken(format!(
                    "after the reload of {id}, a track with artwork, its ImagePath is {}, not \
                     {}",
                    show(after),
                    show(before)
                )));
            }
            return Ok((ReloadCover::Kept, Vec::new()));
        }
        CoverBefore::NoArtwork {
            share,
            listing,
            picture,
        } => (share, listing, picture),
    };
    if before == after {
        artwork::unchanged(share, listing, "the reload").map_err(broken)?;
        let cover = if picture.is_some() {
            ReloadCover::PassedOver
        } else {
            ReloadCover::NoPicture
        };
        return Ok((cover, Vec::new()));
    }
    let image_path = match after {
        Some(Some(typed)) => typed.strip_prefix("text:").filter(|p| !p.is_empty()),
        _ => None,
    };
    let Some(image_path) = image_path else {
        return Err(broken(format!(
            "after the reload of {id} its ImagePath is {}: a reload sets none or a cover's path",
            show(after)
        )));
    };
    let Some(bytes) = picture else {
        return Err(broken(format!(
            "after the reload of {id} its ImagePath is `{image_path}`, though the file held no \
             picture"
        )));
    };
    // Upstream names the file by the picture's format as `image` guesses it.
    let extension = match image::guess_format(bytes) {
        Ok(image::ImageFormat::Jpeg) => "jpg",
        Ok(image::ImageFormat::Png) => "png",
        _ => {
            return Err(broken(format!(
                "after the reload of {id} its ImagePath is `{image_path}`, though the file's \
                 picture is neither a JPEG nor a PNG"
            )))
        }
    };
    let sha256 = sha256_hex(bytes);
    let files = artwork::read_back_filed(
        &Filed {
            share,
            before: listing,
            size: bytes.len() as u64,
            sha256: &sha256,
            extension,
            what: "the reload's cover",
            source: "the file's picture has",
        },
        image_path,
    )
    .map_err(broken)?;
    Ok((ReloadCover::Written, files))
}

/// A stored value in a mismatch message.
fn show(value: Option<&Option<String>>) -> String {
    match value {
        None | Some(None) => "NULL".to_string(),
        Some(Some(typed)) => format!("`{typed}`"),
    }
}

/// What the read-back gives the outcome.
#[derive(Debug)]
struct ReadBack {
    local_path: String,
    mapped: Option<bool>,
    /// The sidecar files left (with the override).
    left: Vec<String>,
    changes: Vec<ReloadChange>,
    new_rows: Vec<NewLookupRow>,
    cover: ReloadCover,
    artwork_files: Vec<WrittenFile>,
}

/// Step 10: no sidecar file of the database remains (with the override,
/// those left are recorded instead), and the library still opens: a fresh
/// private copy, `quick_check`, the row as the writer's session left it,
/// only the reload set and the bookkeeping moved, exactly as many values
/// changed as upstream's edits, the row's `rb_local_usn` above the one
/// before and the update counter's, no other track written, the BPM only of
/// a track with no analysis; the lookup tables (`check_lookups`); no other
/// table moved; the audio file as it was; the cover (`cover_read_back`).
#[allow(clippy::too_many_lines)] // the checks in order, as documented
fn read_back(
    master_db: &Path,
    id: &str,
    options: &EditTrackOptions,
    w: &Written,
) -> Result<ReadBack, Stop> {
    let left = sidecar_names(master_db).map_err(|e| {
        fail(
            ErrorKind::Unreadable,
            format!("listing the library's folder: {e}"),
            true,
        )
    })?;
    if !left.is_empty() && !options.override_write_checks {
        return Err(broken(format!(
            "after the reload the library's folder holds {}",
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
    let row = read::content_row(&copy.db, id).map_err(|e| fail_library(&e, true))?;
    if row != w.row_after {
        let differ = columns_moved(&w.row_after, &row);
        return Err(broken(format!(
            "the read-back of {id} has other values than the writer's session left in {}",
            differ.into_iter().collect::<Vec<_>>().join(", ")
        )));
    }
    let moved = columns_moved(&w.row_before, &row);
    let outside: Vec<&str> = moved
        .iter()
        .map(String::as_str)
        .filter(|c| !RELOAD_SET.contains(c) && !BOOKKEEPING.contains(c))
        .collect();
    if !outside.is_empty() {
        return Err(broken(format!(
            "after the reload the read-back of {id} has other values in {}: a reload writes \
             only the columns the file's tags fill",
            outside.join(", ")
        )));
    }
    let lookups_after = lookup_rows(&copy.db).map_err(|e| fail_library(&e, true))?;
    check_against_tags(id, w, &moved, &row, &lookups_after)?;
    let values_changed: Vec<&str> = RELOAD_SET
        .iter()
        .copied()
        .filter(|c| moved.contains(*c))
        .collect();
    if values_changed.len() != w.edit_count {
        return Err(broken(format!(
            "after the reload the read-back of {id} has {} changed values ({}), but upstream \
             returned {} edits",
            values_changed.len(),
            values_changed.join(", "),
            w.edit_count
        )));
    }
    if w.upstream_count == 0 || w.upstream_count < w.edit_count {
        return Err(broken(format!(
            "upstream's reload of {id} wrote {} columns and returned {} edits: it writes the \
             title at least, and each edit is a column it wrote",
            w.upstream_count, w.edit_count
        )));
    }
    let now = match (usn(&w.row_before), usn(&row)) {
        (Some(was), Some(is)) if is > was => is,
        (None, Some(is)) => is,
        _ => {
            return Err(broken(format!(
                "the read-back of {id} has rb_local_usn {}, not above {}: upstream writes the \
                 row on every reload",
                show(row.get("rb_local_usn")),
                show(w.row_before.get("rb_local_usn")),
            )))
        }
    };
    let counter = read::update_counter(&copy.db).map_err(|e| fail_library(&e, true))?;
    if counter != Some(now) {
        return Err(broken(format!(
            "the read-back's update counter is {}, not the track's rb_local_usn {now}",
            counter.map_or_else(|| "missing".to_string(), |c| c.to_string())
        )));
    }
    let tracks =
        read::content_written_since(&copy.db, w.content_top).map_err(|e| fail_library(&e, true))?;
    if tracks != [id] {
        return Err(broken(format!(
            "after the reload the tracks written are [{}], not [{id}]",
            tracks.join(", ")
        )));
    }
    if values_changed.contains(&"BPM") && !without_analysis(&w.row_before) {
        return Err(broken(format!(
            "after the reload of {id}, a track with an analysis, its BPM changed: a reload takes \
             a tag's BPM only for a track with none"
        )));
    }
    let new_rows = check_lookups(id, w, &lookups_after, &row)?;
    let others =
        read::table_marks(&copy.db, &TABLES_WRITTEN).map_err(|e| fail_library(&e, true))?;
    let tables = read::tables_moved(&w.others, &others);
    if !tables.is_empty() {
        return Err(broken(format!(
            "after the reload another table moved (its row count or its highest \
             rb_local_usn): {}",
            tables.join(", ")
        )));
    }
    let audio = AudioFacts::of(&w.file).map_err(|e| {
        broken(format!(
            "the audio file {} cannot be read again after the reload: {e}",
            w.file
        ))
    })?;
    if audio != w.audio {
        return Err(broken(format!(
            "the audio file {} changed during the reload: {} bytes, SHA-256 {}, mtime {} ns; \
             before it had {} bytes, SHA-256 {}, mtime {} ns",
            w.file,
            audio.size,
            audio.sha256,
            audio.mtime_ns,
            w.audio.size,
            w.audio.sha256,
            w.audio.mtime_ns
        )));
    }
    let (cover, artwork_files) = cover_read_back(id, w, &row)?;
    let changes = values_changed
        .iter()
        .map(|column| {
            let table = LOOKUP_COLUMNS
                .iter()
                .find(|(c, _)| c == column)
                .map(|(_, t)| *t);
            let named = |rows: &BTreeMap<&'static str, Rows>, from: &Row| {
                let table = table?;
                name_of(&rows[table], table, &plain(from.get(*column))?)
            };
            ReloadChange {
                column: (*column).to_string(),
                before: stored(w.row_before.get(*column)),
                after: stored(row.get(*column)),
                before_name: named(&w.lookups_before, &w.row_before),
                after_name: named(&lookups_after, &row),
            }
        })
        .collect();
    let details = copy.track(id).map_err(|e| fail_library(&e, true))?;
    Ok(ReadBack {
        local_path: details.summary.local_path,
        mapped: details.summary.mapped,
        left,
        changes,
        new_rows,
        cover,
        artwork_files,
    })
}

/// The whole reload, steps 2 to 11.
fn run(
    master_db: &Path,
    id: &str,
    options: &EditTrackOptions,
    checks: &Checks<'_>,
    seen: &mut Seen,
) -> Result<Reloaded, Stop> {
    let mut found = check_target(master_db, checks)?;
    check_id(id)?;
    look_before(master_db, id, options)?;
    let written = write(master_db, id, options, seen)?;
    let ReadBack {
        local_path,
        mapped,
        left,
        changes,
        new_rows,
        cover,
        artwork_files,
    } = read_back(master_db, id, options, &written)?;
    found.merge(WriteChecks {
        sidecars: left,
        ..WriteChecks::default()
    });
    Ok(Reloaded {
        schema_version: EDIT_SCHEMA_VERSION,
        id: id.to_string(),
        title: written.title,
        stored_path: written.stored_path,
        file: written.file,
        local_path,
        mapped,
        changed: !changes.is_empty(),
        columns_written: written.upstream_count as u64,
        changes,
        new_rows,
        cover,
        artwork_files,
        overridden_checks: target::overridden(found, checks.overriding),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panic that escapes a step is an outcome, never an unwind.
    #[test]
    fn a_panic_is_a_failure_that_says_the_library_may_have_changed() {
        let result = caught(|| std::panic::panic_any("boom in upstream"));
        let ReloadOutcome::Failed(f) = outcome("10000", result, ShareReport::unknown()) else {
            panic!("not a failure");
        };
        assert_eq!(f.error.kind, ErrorKind::Internal);
        assert!(
            f.error.message.contains("boom in upstream"),
            "{}",
            f.error.message
        );
        assert!(f.library_changed);
        assert!(f.share_changed);
        assert_eq!(f.share_files, None);
    }

    #[test]
    fn upstreams_refusals_are_told_apart_by_their_messages() {
        let file = "/srv/music/a b.aiff";
        assert_eq!(
            upstream_refusal("10001", file, "no track 10001"),
            Some(EditRefusalReason::NotFound)
        );
        assert_eq!(upstream_refusal("10001", file, "no track 10002"), None);
        assert_eq!(
            upstream_refusal("10001", file, "/srv/music/a b.aiff is not a file"),
            Some(EditRefusalReason::FileUnreachable)
        );
        assert_eq!(
            upstream_refusal("10001", file, "/srv/other.aiff is not a file"),
            None
        );
        assert_eq!(
            upstream_refusal("10001", file, "\"txt\" is not a format rekordbox plays"),
            Some(EditRefusalReason::UnsupportedFormat)
        );
        assert_eq!(
            upstream_refusal(
                "10001",
                file,
                "could not read /srv/music/a b.aiff: no audio stream"
            ),
            Some(EditRefusalReason::Unreadable)
        );
        assert_eq!(
            upstream_refusal("10001", file, "could not read /srv/x.aiff: no"),
            None
        );
        for other in [
            "missing or duplicate local update counter",
            "local update counter overflow",
            "rekordbox is running. Quit it before making changes.",
            "",
        ] {
            assert_eq!(upstream_refusal("10001", file, other), None, "{other}");
        }
    }

    #[test]
    fn artwork_as_upstream_asks() {
        let row = |value: Option<&str>| -> Row {
            BTreeMap::from([("ImagePath".to_string(), value.map(str::to_string))])
        };
        assert!(!has_artwork(&row(None)));
        assert!(!has_artwork(&row(Some("text:"))));
        assert!(!has_artwork(&BTreeMap::new()));
        assert!(has_artwork(&row(Some("text:/PIONEER/Artwork/a.jpg"))));
        assert!(has_artwork(&row(Some("text: "))));
        // `0 = ''` is false in SQLite: upstream takes it as artwork.
        assert!(has_artwork(&row(Some("integer:0"))));
    }

    #[test]
    fn values_as_stored_and_plain() {
        let v = |s: &str| Some(s.to_string());
        assert_eq!(plain(Some(&v("text:abc"))).as_deref(), Some("abc"));
        assert_eq!(plain(Some(&v("integer:7"))).as_deref(), Some("7"));
        assert_eq!(plain(Some(&v("text:a:b"))).as_deref(), Some("a:b"));
        assert_eq!(plain(Some(&v("blob:00FF"))).as_deref(), Some("blob:00FF"));
        assert_eq!(plain(Some(&None)), None);
        assert_eq!(plain(None), None);
        assert_eq!(stored(Some(&v("integer:7"))), Some(FieldValue::Integer(7)));
        assert_eq!(
            stored(Some(&v("text:7"))),
            Some(FieldValue::Text("7".into()))
        );
        assert_eq!(
            stored(Some(&v("real:1.5"))),
            Some(FieldValue::Text("1.5".into()))
        );
        assert_eq!(stored(Some(&None)), None);
    }

    #[test]
    fn a_track_without_analysis_as_upstream_asks() {
        let row = |analysed: Option<&str>, path: Option<&str>| -> Row {
            BTreeMap::from([
                ("Analysed".to_string(), analysed.map(str::to_string)),
                ("AnalysisDataPath".to_string(), path.map(str::to_string)),
            ])
        };
        assert!(without_analysis(&row(None, None)));
        assert!(without_analysis(&row(Some("integer:0"), Some("text:"))));
        assert!(!without_analysis(&row(Some("integer:105"), None)));
        assert!(!without_analysis(&row(Some("integer:128"), None)));
        assert!(!without_analysis(&row(
            None,
            Some("text:/PIONEER/USBANLZ/a/ANLZ0000.DAT")
        )));
    }

    /// The source file `name` of upstream's `rbl-db` crate, as built.
    fn upstream_source(name: &str) -> String {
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
        let source = Path::new(&manifest)
            .parent()
            .unwrap()
            .join("src")
            .join(name);
        fs::read_to_string(&source).unwrap_or_else(|e| panic!("reading {}: {e}", source.display()))
    }

    /// The refusals `upstream_refusal` tells apart are upstream's, made
    /// before its transaction: `no track` once, before the read, and the
    /// read's errors as their text, each worded as `ImportError` words it.
    #[test]
    fn messages_are_upstreams() {
        let write = upstream_source("write.rs");
        let start = write
            .find("pub fn reload_tags_with_undo(")
            .expect("upstream has reload_tags_with_undo");
        let body = &write[start..];
        let body = &body[..body[1..].find("pub fn ").map_or(body.len(), |end| end + 1)];
        let quoted = format!("\"{NO_TRACK}{{content}}\"");
        assert_eq!(
            body.matches(quoted.as_str()).count(),
            1,
            "upstream's reload_tags_with_undo no longer says {quoted} exactly once"
        );
        let read = "crate::import::read_tags(Path::new(&path))";
        let mapped = ".map_err(|e| DbError::WriteRefused(e.to_string()))?;";
        let at = body.find(read).expect("upstream's reload reads the tags");
        assert!(
            body[at + read.len()..].trim_start().starts_with(mapped),
            "upstream's reload no longer refuses its read's error as its text"
        );
        let transaction = body
            .find("transaction_with_behavior")
            .expect("upstream's reload has its transaction");
        assert!(
            body.find(quoted.as_str()).unwrap() < transaction && at < transaction,
            "upstream's refusals no longer come before its transaction"
        );
        let import = upstream_source("import.rs");
        for (error, ours) in [
            ("#[error(\"{0} is not a file\")]", NOT_A_FILE),
            (
                "#[error(\"{extension:?} is not a format rekordbox plays\")]",
                NOT_A_FORMAT,
            ),
            (
                "#[error(\"could not read {path}: {reason}\")]",
                COULD_NOT_READ,
            ),
        ] {
            assert_eq!(
                import.matches(error).count(),
                1,
                "upstream's ImportError no longer says {error}"
            );
            assert!(error.contains(ours.trim()), "{error} {ours}");
        }
    }
}
