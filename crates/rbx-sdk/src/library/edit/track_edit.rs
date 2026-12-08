//! `edit_track` (feature `write`): one field of one track in a library copy,
//! through the upstream call upstream's app makes for that field, read back.
//!
//! The steps are `docs/library-edits.md` (*Editing a field*), numbered as
//! there. The library does not change before step 6, and every refusal is
//! made before it (a value the SDK parses for its call, a rating, a colour
//! or the lock's flag, at step 2, before upstream's writer opens the
//! copy); from step 6 on a failure is `failed` with
//! `library_changed: true`. Upstream's refusals of a value are told apart
//! by their messages, each pinned against upstream's source
//! (`messages_are_upstreams`); any other refusal is a failure.
//!
//! Every write is upstream's: `Writer::set_field_with_undo`,
//! `set_rating_with_undo`, `set_color_with_undo`, `set_comment_with_undo`,
//! `set_analysis_lock` or `set_artwork_with_undo`. The edit each
//! `*_with_undo` call returns is read for whether it is empty, then dropped:
//! no Undo is kept. `set_analysis_lock` returns no edit and writes the row
//! whether or not the lock changes, so the lock's `changed` is its bit
//! before and after. The SDK writes no SQL of its own here.
//!
//! The artwork is the one field whose call writes files: upstream's
//! `set_artwork_with_undo` files the image in the share folder, then writes
//! the row. Its share guard, the private copy of the checked image upstream
//! is given, and the read-back of the files are `artwork.rs`
//! (`docs/library-edits.md`, *Artwork*).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use rbl_db::write::{Changed, TrackEdit, TrackField, Writer};

use super::artwork::{self, Listing, PrivateImage, SetAsked, ShareReport};
use super::model::{
    EditFailure, EditField, EditOutcome, EditRefusal, EditRefusalReason, EditTrackOptions, Edited,
    FieldEdit, FieldValue, WrittenFile,
};
use super::read::{self, StoredColumn, TableMark};
use super::target::{self, folder_of, sidecar_names, Checks, READ_ONLY_MESSAGE};
use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::library::apps::apps_running;
use crate::library::artwork_image::{check_artwork_image_bytes, ArtworkImage};
use crate::library::copy::LibraryCopy;
use crate::library::model::{LibraryOptions, RunningApp, TrackDetails, WriteChecks};
use crate::library::open::{self, guard};
use crate::library::share_check::{share_check, ShareProblem, ShareReason};
use crate::library::tracks::{color_id_stored, color_shown, ANALYSIS_LOCK};
use crate::version::EDIT_SCHEMA_VERSION;

// Upstream's refusals of a value (`crates/rbl-db/src/write.rs`), the only
// ones that are `invalid_value`. Upstream gives one error variant for many
// causes, so the SDK tells them apart by these parts of the message, each
// pinned against upstream's source (`messages_are_upstreams`): a bump that
// rewords one fails the canary's write run instead of passing it as
// another refusal.
/// A number field's text that is not a whole number (`parse_number`).
const NOT_A_WHOLE_NUMBER: &str = " is not a whole number";
/// A number field's value over its maximum (`parse_number`).
const OUTSIDE_THE_RANGE: &str = " is outside 0 to ";
/// A rating above 5 stars (`set_rating`).
const NOT_A_RATING: &str = " is not a rating between 0 and 5";
/// A key name no live `djmdKey` row has (`touch_key`).
const NOT_A_KEY: &str = " is not a key the library knows";
/// An image whose extension is not `jpg`, `jpeg` or `png` (`set_artwork`).
/// The SDK's image check refuses it first, with the same message, so it
/// cannot follow; pinned, so an upstream that changes the rule shows.
const NOT_JPEG_OR_PNG: &str = " is not a JPEG or PNG";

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

/// Edits one field of the live track `id` in the library copy `master_db`,
/// through the upstream call upstream's app makes for that field, and reads
/// it back through a fresh private copy before it answers.
///
/// The target is a copy the caller owns, never the installed library. With
/// `options.access` read-only (the default) the answer is `refused`
/// (`read_only_mode`) before anything is looked at. The write checks refuse
/// a library whose folder holds the database's sidecar files
/// (`not_at_rest`) and any write while rekordbox, its agent or rbxport runs
/// on this machine (`app_running`), unless `options.override_write_checks`
/// is set. Every refusal is made before the library's content changes.
/// With the override, opening the writer can fold an orphaned `-wal` into
/// `master.db` or roll back a hot `-journal` before a later refusal
/// (`not_found`, `invalid_value`): the file's bytes, not its content
/// (`docs/library-edits.md`, *What a write with the override risks*). A
/// track that already shows the value is not written (`changed: false`), as
/// rekordbox leaves it, but for the analysis lock: upstream writes its row
/// either way, so `changed: false` there says the lock stayed, and the row's
/// `rb_local_usn` moved. See `docs/library-edits.md`, *Editing a field*.
///
/// `artwork` is the one field whose call writes files: a set (an image's
/// absolute path) needs the copy's share folder, runs the share guard
/// (`share_missing`, `target_unsafe`) and the image check (`invalid_value`)
/// before anything is written, files a copy of the checked bytes in the
/// share and reads the files back (`artwork_files`); a failed set names
/// what it left there (`share_changed`, `share_files`). A clear (empty)
/// needs no share folder, writes no file, and is not called for a track
/// that shows no artwork. See `docs/library-edits.md`, *Artwork*.
#[must_use]
pub fn edit_track(
    master_db: &Path,
    id: &str,
    edit: &FieldEdit,
    options: &EditTrackOptions,
) -> EditOutcome {
    if options.access == AccessMode::ReadOnly {
        return outcome(
            id,
            edit,
            Err(refuse(EditRefusalReason::ReadOnlyMode, READ_ONLY_MESSAGE)),
            None,
        );
    }
    let installed = match open::detect_installed() {
        Ok(found) => found,
        Err(e) => {
            let report = is_set(edit).then(ShareReport::untouched);
            return outcome(id, edit, Err(fail_library(&e, false)), report);
        }
    };
    edit_with(master_db, id, edit, options, &installed, &apps_running)
}

/// [`edit_track`] past the access check, with the installed library's
/// paths and the process check given (a test names them without touching
/// the environment or the machine's processes).
///
/// Every upstream call is guarded at its step, so a panic there is `failed`
/// with what the step knows of the library. A panic anywhere else is caught
/// here too: `failed`, `internal`, and `library_changed: true`, since where
/// it happened is not known. Nothing unwinds out of `edit_track`.
///
/// A failed artwork set reports what it left in the share: the share's
/// artwork folder is listed again and compared with the listing taken
/// before upstream's call (`share_changed`, `share_files`).
pub(crate) fn edit_with(
    master_db: &Path,
    id: &str,
    edit: &FieldEdit,
    options: &EditTrackOptions,
    installed: &[PathBuf],
    apps: &dyn Fn() -> Vec<RunningApp>,
) -> EditOutcome {
    let checks = Checks {
        installed,
        apps,
        overriding: options.override_write_checks,
    };
    // An artwork set's listing of the share before upstream's call (step 5).
    let mut before: Option<Listing> = None;
    let result = caught(|| run(master_db, id, edit, options, &checks, &mut before));
    let report = match &result {
        Err(Stop::Failed {
            library_changed, ..
        }) if is_set(edit) => Some(share_report(master_db, before.as_ref(), *library_changed)),
        _ => None,
    };
    outcome(id, edit, result, report)
}

/// Whether the edit is an artwork set: an image given, not a clear.
fn is_set(edit: &FieldEdit) -> bool {
    edit.field == EditField::Artwork && !edit.value.is_empty()
}

/// What a failed artwork set left in the share. Before upstream's call
/// nothing is written there; from it on, the listing is taken again and
/// compared with the one before (decision 6: reported, never removed). A
/// failure from the call on with no listing before cannot be compared.
fn share_report(master_db: &Path, before: Option<&Listing>, library_changed: bool) -> ShareReport {
    if !library_changed {
        return ShareReport::untouched();
    }
    match before {
        Some(before) => artwork::after_failure(&folder_of(master_db).join("share"), before),
        None => ShareReport::unknown(),
    }
}

/// Runs an edit; a panic that escaped every step's own guard is `failed`
/// (`internal`) with `library_changed: true`.
fn caught(edit: impl FnOnce() -> Result<Edited, Stop>) -> Result<Edited, Stop> {
    guard("editing the track", edit).unwrap_or_else(|e| Err(fail_library(&e, true)))
}

fn outcome(
    id: &str,
    edit: &FieldEdit,
    result: Result<Edited, Stop>,
    share: Option<ShareReport>,
) -> EditOutcome {
    match result {
        Ok(edited) => EditOutcome::Edited(edited),
        Err(Stop::Refused { reason, message }) => EditOutcome::Refused(EditRefusal {
            schema_version: EDIT_SCHEMA_VERSION,
            id: id.to_string(),
            field: edit.field,
            value: edit.value.clone(),
            reason,
            message,
        }),
        Err(Stop::Failed {
            error,
            library_changed,
        }) => EditOutcome::Failed(EditFailure {
            schema_version: EDIT_SCHEMA_VERSION,
            id: id.to_string(),
            field: edit.field,
            value: edit.value.clone(),
            error,
            library_changed,
            share_changed: share.as_ref().map(|r| r.changed),
            share_files: share.and_then(|r| r.files),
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

/// Step 2, for an artwork set: the share guard (`share_check`), the same
/// code as the public read and an add's guard. Run again right before
/// upstream's call (the end of step 5).
fn share_refusal(problem: ShareProblem) -> Stop {
    let reason = match problem.reason {
        ShareReason::ShareMissing => EditRefusalReason::ShareMissing,
        ShareReason::TargetUnsafe => EditRefusalReason::TargetUnsafe,
    };
    refuse(reason, problem.message)
}

/// Step 2's last check, for an artwork set: the image check
/// (`check_artwork_image`), whose refusal is `invalid_value` with its
/// message. Keeps the bytes it read: those are what upstream is given
/// (`PrivateImage`), so upstream files exactly what was checked.
fn checked_image(edit: &FieldEdit, share: PathBuf) -> Result<SetImage, Stop> {
    let given = PathBuf::from(&edit.value);
    let (image, bytes) = check_artwork_image_bytes(&given)
        .map_err(|r| refuse(EditRefusalReason::InvalidValue, r.message))?;
    // The check took the extension: `jpg`, `jpeg` or `png` in any case.
    let extension = given
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| {
            fail(
                ErrorKind::Internal,
                format!("{} has no extension after the image check", given.display()),
                false,
            )
        })?;
    Ok(SetImage {
        share,
        image,
        bytes,
        given,
        extension,
    })
}

/// What an artwork set brings from step 2: the share and the image check.
struct SetImage {
    /// The share folder the share guard checked.
    share: PathBuf,
    /// What the image check read of the image.
    image: ArtworkImage,
    /// The bytes it read and checked.
    bytes: Vec<u8>,
    /// The image as given.
    given: PathBuf,
    /// Its extension in lower case, as upstream files it.
    extension: String,
}

/// Step 2, then the id: a number in its own decimal spelling, as the
/// library reads address a track (upstream's index keys a row by its id
/// parsed as a number). Another id could be edited but not read back, so it
/// is refused before upstream's writer opens the copy.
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

/// A value as step 2 parsed it for its call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parsed<'a> {
    /// The text goes to upstream as given (`set_field_with_undo`,
    /// `set_comment_with_undo`): upstream parses it.
    AsGiven,
    /// A rating's stars.
    Stars(u8),
    /// A colour as upstream's app sends it.
    Colour(Option<&'a str>),
    /// The analysis lock's flag.
    Lock(bool),
    /// The artwork: an image path (checked at the end of step 2) or empty.
    Artwork,
}

impl Parsed<'_> {
    /// The analysis lock's flag, for a lock edit.
    fn lock(self) -> Option<bool> {
        match self {
            Parsed::Lock(on) => Some(on),
            _ => None,
        }
    }
}

/// Step 2's last check: a value the SDK parses to pick the call's
/// argument, which needs no library, refused before upstream's writer
/// opens the copy: a rating's stars, a colour's id and the analysis lock's
/// flag. What is parsed is given on to the call. Every other field's text
/// is upstream's to parse.
fn check_value(edit: &FieldEdit) -> Result<Parsed<'_>, Stop> {
    Ok(match upstream_call(edit.field) {
        UpstreamCall::Field(_) | UpstreamCall::Comment => Parsed::AsGiven,
        UpstreamCall::Rating => Parsed::Stars(stars(&edit.value)?),
        UpstreamCall::Color => Parsed::Colour(colour(&edit.value)?),
        UpstreamCall::AnalysisLock => Parsed::Lock(lock(&edit.value)?),
        UpstreamCall::Artwork => Parsed::Artwork,
    })
}

/// The upstream call a field goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpstreamCall {
    /// `set_field_with_undo` with this field.
    Field(TrackField),
    /// `set_rating_with_undo`.
    Rating,
    /// `set_color_with_undo`.
    Color,
    /// `set_comment_with_undo`.
    Comment,
    /// `set_analysis_lock`.
    AnalysisLock,
    /// `set_artwork_with_undo`.
    Artwork,
}

/// The call upstream's app makes for `field`.
fn upstream_call(field: EditField) -> UpstreamCall {
    UpstreamCall::Field(match field {
        EditField::Title => TrackField::Title,
        EditField::Artist => TrackField::Artist,
        EditField::Album => TrackField::Album,
        EditField::Genre => TrackField::Genre,
        EditField::Label => TrackField::Label,
        EditField::OriginalArtist => TrackField::OriginalArtist,
        EditField::Composer => TrackField::Composer,
        EditField::Remixer => TrackField::Remixer,
        EditField::Lyricist => TrackField::Lyricist,
        EditField::Year => TrackField::Year,
        EditField::TrackNumber => TrackField::TrackNumber,
        EditField::DiscNumber => TrackField::DiscNumber,
        EditField::PlayCount => TrackField::PlayCount,
        EditField::Key => TrackField::Key,
        EditField::Rating => return UpstreamCall::Rating,
        EditField::Color => return UpstreamCall::Color,
        EditField::Comment => return UpstreamCall::Comment,
        EditField::AnalysisLock => return UpstreamCall::AnalysisLock,
        EditField::Artwork => return UpstreamCall::Artwork,
    })
}

/// A rating's stars, for `set_rating_with_undo`, parsed at step 2
/// (`check_value`). Only what picks the call's argument is checked: a
/// whole number that fits it. Upstream refuses one above 5 with its own
/// message.
fn stars(value: &str) -> Result<u8, Stop> {
    value.trim().parse::<u8>().map_err(|_| {
        refuse(
            EditRefusalReason::InvalidValue,
            format!("`{value}` is not a rating: a whole number of stars, 0 to 5"),
        )
    })
}

/// A colour for `set_color_with_undo`, parsed at step 2 (`check_value`), as
/// upstream's app sends it: `"0"`
/// for No Color (empty or `0` given), else one of the ids 1 to 8. The app
/// never sends NULL and nothing else (its colour picker's values,
/// `COLOR_CHOICES`); upstream's crate stores any text it is given.
fn colour(value: &str) -> Result<Option<&str>, Stop> {
    match value.trim() {
        "" | "0" => Ok(Some("0")),
        id @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8") => Ok(Some(id)),
        _ => Err(refuse(
            EditRefusalReason::InvalidValue,
            format!(
                "`{value}` is not a colour: one of the ids 1 to 8 (named in the library's \
                 djmdColor), or 0 or empty for none"
            ),
        )),
    }
}

/// The analysis lock's flag, for `set_analysis_lock`, parsed at step 2
/// (`check_value`): `1` locks, `0` or empty unlocks (trimmed). Upstream's
/// call takes a flag, so the SDK picks it, as it parses a rating; anything
/// else is refused.
fn lock(value: &str) -> Result<bool, Stop> {
    match value.trim() {
        "1" => Ok(true),
        "" | "0" => Ok(false),
        _ => Err(refuse(
            EditRefusalReason::InvalidValue,
            format!("`{value}` is not an analysis lock: 1 locks, 0 or empty unlocks"),
        )),
    }
}

/// Step 5, for the analysis lock: `Analysed` as stored, which upstream's
/// call can lock or unlock without changing anything else. Its SQL keeps
/// only bits 0 to 6 of the stored value (`& 127`) and sets or clears bit 7,
/// so only NULL (read as 0) or a whole number 0 to 255 comes out as it went
/// in but for bit 7. Any other value (above 255, negative, a real, text, a
/// blob) would lose bits, a fraction or its type: refused, `invalid_value`,
/// before the call. Gives the value as a number.
fn lockable(id: &str, stored: &StoredColumn) -> Result<i64, Stop> {
    match &stored.value {
        None => Ok(0),
        Some(FieldValue::Integer(n)) if (0..=255).contains(n) => Ok(*n),
        other => Err(refuse(
            EditRefusalReason::InvalidValue,
            format!(
                "the track {id} stores Analysed as {}: upstream's analysis lock call keeps only \
                 its bits 0 to 6 and sets or clears bit 7, so it would change more than the \
                 lock; only NULL or a whole number 0 to 255 can be locked or unlocked",
                show(other.as_ref())
            ),
        )),
    }
}

/// Whether upstream's refusal `message`, from `field`'s call, is its
/// refusal of the value: the pinned messages, each only for the fields
/// whose call gives it. Upstream makes these before it writes anything.
fn refuses_the_value(field: EditField, message: &str) -> bool {
    match field {
        EditField::Year | EditField::TrackNumber | EditField::DiscNumber | EditField::PlayCount => {
            message.ends_with(NOT_A_WHOLE_NUMBER) || message.contains(OUTSIDE_THE_RANGE)
        }
        EditField::Rating => message.ends_with(NOT_A_RATING),
        EditField::Key => message.contains(NOT_A_KEY),
        EditField::Artwork => message.ends_with(NOT_JPEG_OR_PNG),
        _ => false,
    }
}

/// Whether a `*_with_undo` call wrote the row: the edit it returned is not
/// empty.
#[allow(clippy::needless_pass_by_value)] // takes the call's result as it is
fn wrote((_, track_edit): (Changed, TrackEdit)) -> bool {
    !track_edit.is_empty()
}

/// Step 6: the upstream call. Gives whether upstream wrote the row (the
/// edit it returned is not empty; `set_analysis_lock` always writes it).
/// Its refusal of the value (the pinned messages) is `invalid_value`, with
/// its message. Any other refusal may come from inside its transaction (the
/// update counter's), so it is `failed`, `internal`, with
/// `library_changed: true`. The lock's own refusal ("Track no longer
/// exists", made inside its transaction before the commit) is one of them:
/// it can follow step 4's lookup only through another writer. `parsed` is
/// the value as step 2 parsed it (`check_value`); one that is not the
/// field's is `failed`, `internal`, before anything is called. `image` is
/// the private copy an artwork set gives upstream; `None` clears.
fn call(
    writer: &mut Writer,
    id: &str,
    edit: &FieldEdit,
    parsed: Parsed<'_>,
    image: Option<&Path>,
) -> Result<bool, Stop> {
    let value = edit.value.as_str();
    let what = format!("editing the {}", edit.field);
    let result = match (upstream_call(edit.field), parsed) {
        (UpstreamCall::Field(field), Parsed::AsGiven) => guard(&what, || {
            writer.set_field_with_undo(id, field, value).map(wrote)
        }),
        (UpstreamCall::Rating, Parsed::Stars(stars)) => {
            guard(&what, || writer.set_rating_with_undo(id, stars).map(wrote))
        }
        (UpstreamCall::Color, Parsed::Colour(colour)) => {
            guard(&what, || writer.set_color_with_undo(id, colour).map(wrote))
        }
        (UpstreamCall::Comment, Parsed::AsGiven) => {
            guard(&what, || writer.set_comment_with_undo(id, value).map(wrote))
        }
        (UpstreamCall::AnalysisLock, Parsed::Lock(on)) => {
            guard(&what, || writer.set_analysis_lock(id, on).map(|()| true))
        }
        (UpstreamCall::Artwork, Parsed::Artwork) => {
            guard(&what, || writer.set_artwork_with_undo(id, image).map(wrote))
        }
        _ => {
            return Err(fail(
                ErrorKind::Internal,
                format!(
                    "the value of {} was not parsed for its call before the call",
                    edit.field
                ),
                false,
            ));
        }
    };
    match result.map_err(|e| fail_library(&e, true))? {
        Ok(row_written) => Ok(row_written),
        Err(rbl_db::DbError::WriteRefused(message)) if refuses_the_value(edit.field, &message) => {
            let message = if edit.field == EditField::Key {
                with_key_names(writer.library(), message)
            } else {
                message
            };
            Err(refuse(EditRefusalReason::InvalidValue, message))
        }
        Err(rbl_db::DbError::WriteRefused(message)) => Err(fail(
            ErrorKind::Internal,
            format!("{what}: upstream refused: {message}"),
            true,
        )),
        Err(e) => Err(fail_db(&what, &e, true)),
    }
}

/// Upstream's refusal of a key, with the names a key edit may use.
fn with_key_names(lib: &rbl_db::Library, message: String) -> String {
    match read::key_names(lib) {
        Ok(names) if names.is_empty() => {
            format!("{message}; the library has no key name an edit can use")
        }
        Ok(names) => format!("{message}; the library's keys: {}", names.join(", ")),
        Err(_) => message,
    }
}

/// `Some` for a non-empty text, as the library reads show one.
fn some_text(text: &str) -> Option<FieldValue> {
    (!text.is_empty()).then(|| FieldValue::Text(text.to_string()))
}

/// A whole number above zero, as the details show a year, a track or disc
/// number (none for zero).
fn above_zero(n: u32) -> Option<FieldValue> {
    (n > 0).then(|| FieldValue::Integer(i64::from(n)))
}

/// The field as the SDK's track details ([`TrackDetails`]) show it.
fn shown(field: EditField, d: &TrackDetails) -> Option<FieldValue> {
    let text = |t: &Option<String>| t.clone().map(FieldValue::Text);
    match field {
        EditField::Title => Some(FieldValue::Text(d.summary.title.clone())),
        EditField::Artist => text(&d.summary.artist),
        EditField::Album => text(&d.summary.album),
        EditField::Genre => text(&d.summary.genre),
        EditField::Label => text(&d.summary.label),
        EditField::OriginalArtist => text(&d.original_artist),
        EditField::Composer => text(&d.composer),
        EditField::Remixer => text(&d.remixer),
        EditField::Lyricist => text(&d.lyricist),
        EditField::Year => d.year.map(|y| FieldValue::Integer(i64::from(y))),
        EditField::TrackNumber => d.track_number.map(|n| FieldValue::Integer(i64::from(n))),
        EditField::DiscNumber => d.disc_number.map(|n| FieldValue::Integer(i64::from(n))),
        EditField::PlayCount => Some(FieldValue::Integer(i64::from(d.play_count))),
        EditField::Key => text(&d.summary.key),
        EditField::Rating => Some(FieldValue::Integer(i64::from(d.summary.rating))),
        EditField::Color => text(&d.summary.color),
        EditField::Comment => text(&d.comment),
        EditField::AnalysisLock => Some(lock_shown(d.summary.analysis.locked)),
        EditField::Artwork => text(&d.artwork_path),
    }
}

/// The analysis lock as an outcome gives it: `analysis.locked` as `1` or
/// `0`.
fn lock_shown(locked: bool) -> FieldValue {
    FieldValue::Integer(i64::from(locked))
}

/// The field as the SDK's track details would show it, from upstream's own
/// details in the writer's session (the details are upstream's for these
/// fields; the colour's stored id is read and named as the library reads
/// do, and the analysis lock is read from `Analysed` as they read it).
fn shown_in_session(
    lib: &rbl_db::Library,
    id: &str,
    field: EditField,
    d: &rbl_db::details::TrackDetails,
) -> Result<Option<FieldValue>, LibraryError> {
    Ok(match field {
        EditField::Title => Some(FieldValue::Text(d.title.clone())),
        EditField::Artist => some_text(&d.artist),
        EditField::Album => some_text(&d.album),
        EditField::Genre => some_text(&d.genre),
        EditField::Label => some_text(&d.label),
        EditField::OriginalArtist => some_text(&d.original_artist),
        EditField::Composer => some_text(&d.composer),
        EditField::Remixer => some_text(&d.remixer),
        EditField::Lyricist => some_text(&d.lyricist),
        EditField::Year => u16::try_from(d.year)
            .ok()
            .filter(|&y| y > 0)
            .map(|y| FieldValue::Integer(i64::from(y))),
        EditField::TrackNumber => above_zero(d.track_number),
        EditField::DiscNumber => above_zero(d.disc_number),
        EditField::PlayCount => Some(FieldValue::Integer(i64::from(d.play_count))),
        EditField::Key => some_text(&d.key),
        EditField::Rating => Some(FieldValue::Integer(i64::from(d.rating))),
        EditField::Color => {
            // Upstream writes the id as its decimal text, `0` for none, but
            // the column holds any text. The stored id is the index's
            // (`color_id_stored`: `"3.7"` is 3), and so is the name
            // (`color_shown`: the library's own, else the stock one; none
            // for 0 and anything outside the eight).
            let names = guard("reading the colour names", || {
                rbl_index::read_color_names(lib)
            })?
            .map_err(read::unreadable)?;
            let mut index = rbl_index::Library::default();
            index.set_color_names(names);
            color_shown(&index, color_id_stored(&d.color)).map(FieldValue::Text)
        }
        EditField::Comment => some_text(&d.comment),
        EditField::AnalysisLock => Some(lock_shown(read::analysed(lib, id)? & ANALYSIS_LOCK != 0)),
        // The reads' `artwork_path`: upstream's index's `ImagePath` as text,
        // none for NULL or empty.
        EditField::Artwork => match read::stored_column(lib, id, field.column())?.value {
            Some(FieldValue::Text(t)) if !t.is_empty() => Some(FieldValue::Text(t)),
            Some(FieldValue::Integer(n)) => Some(FieldValue::Text(n.to_string())),
            _ => None,
        },
    })
}

/// What an analysis lock edit's read-back checks beyond the others': the
/// flag asked for, and `Analysed` before the call (NULL or 0 to 255, as
/// `lockable` takes it; the library reads read it alike).
#[derive(Debug, Clone, Copy)]
struct LockAsked {
    on: bool,
    analysed_before: i64,
}

/// What the writer's session read around upstream's call.
#[derive(Debug, Clone)]
struct Written {
    title: String,
    stored_path: String,
    changed: bool,
    before: Option<FieldValue>,
    after: Option<FieldValue>,
    stored_before: StoredColumn,
    stored_after: StoredColumn,
    /// For an analysis lock edit.
    lock: Option<LockAsked>,
    /// For an artwork edit.
    artwork: Option<ArtworkAsked>,
    /// A mark of every table the field's call is not expected to change
    /// (`tables_written`), before the call.
    others: BTreeMap<String, TableMark>,
}

/// What an artwork edit's read-back checks beyond the others': the row as
/// it was, every column, and for a set what the files' read-back needs.
#[derive(Debug, Clone)]
struct ArtworkAsked {
    /// Whether upstream's call was made: not for a clear of a track that
    /// shows no artwork.
    called: bool,
    /// The track's `djmdContent` row before the call, every column.
    row: BTreeMap<String, Option<String>>,
    /// `djmdContent`'s highest `rb_local_usn` before the call.
    content_top: Option<i64>,
    /// The old artwork's files, share-relative, as found before the call;
    /// `None` for a track that showed no artwork.
    kept: Option<Vec<String>>,
    /// For a set.
    set: Option<SetBack>,
}

/// An artwork set, for its read-back.
#[derive(Debug, Clone)]
struct SetBack {
    share: PathBuf,
    /// The share's artwork folder before the call.
    before: Listing,
    image: ArtworkImage,
    given: PathBuf,
    extension: String,
}

/// The tables the upstream call of `field` may write: the track's row, the
/// update counter's, and for a name field the lookup table a new name gets
/// a row in. A key edit makes no `djmdKey` row. Every other table must be
/// as it was (the read-back's `tables_moved`).
fn tables_written(field: EditField) -> &'static [&'static str] {
    match field {
        EditField::Artist
        | EditField::OriginalArtist
        | EditField::Composer
        | EditField::Remixer => &["djmdContent", "agentRegistry", "djmdArtist"],
        EditField::Album => &["djmdContent", "agentRegistry", "djmdAlbum"],
        EditField::Genre => &["djmdContent", "agentRegistry", "djmdGenre"],
        EditField::Label => &["djmdContent", "agentRegistry", "djmdLabel"],
        _ => &["djmdContent", "agentRegistry"],
    }
}

/// The track's details and the field as shown, in the writer's session.
fn read_shown(
    writer: &Writer,
    id: &str,
    field: EditField,
    library_changed: bool,
) -> Result<(rbl_db::details::TrackDetails, Option<FieldValue>), Stop> {
    let what = "reading the track";
    let details = guard(what, || writer.library().track_details(id))
        .map_err(|e| fail_library(&e, library_changed))?
        .map_err(|e| fail_db(what, &e, library_changed))?
        .ok_or_else(|| {
            fail(
                ErrorKind::Internal,
                format!("the track {id} has no details"),
                library_changed,
            )
        })?;
    let shown = shown_in_session(writer.library(), id, field, &details)
        .map_err(|e| fail_library(&e, library_changed))?;
    Ok((details, shown))
}

/// Steps 3 to 8: everything that writes, and what the writer's session
/// reads around it. `parsed` is the value as step 2 parsed it; `set` is an
/// artwork set's checked image (step 2), and `listed` receives its
/// listing of the share before upstream's call, for a failure's report.
#[allow(clippy::too_many_lines)] // the steps in order, as documented
fn write(
    master_db: &Path,
    id: &str,
    edit: &FieldEdit,
    parsed: Parsed<'_>,
    passphrase: Option<&String>,
    set: Option<&SetImage>,
    listed: &mut Option<Listing>,
) -> Result<Written, Stop> {
    let lock = parsed.lock();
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
        // Where upstream files an artwork set's image; no other edit writes
        // it.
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
    let (details, before) = read_shown(&writer, id, edit.field, false)?;
    let stored_path = guard("reading the stored path", || {
        writer.library().stored_path(id)
    })
    .map_err(|e| fail_library(&e, false))?
    .map_err(|e| fail_db("reading the stored path", &e, false))?
    .map(|p| p.folder_path)
    .unwrap_or_default();
    let stored_before = read::stored_column(writer.library(), id, edit.field.column())
        .map_err(|e| fail_library(&e, false))?;
    let asked = match lock {
        Some(on) => Some(LockAsked {
            on,
            analysed_before: lockable(id, &stored_before)?,
        }),
        None => None,
    };
    let others = read::table_marks(writer.library(), tables_written(edit.field))
        .map_err(|e| fail_library(&e, false))?;
    let mut artwork = if edit.field == EditField::Artwork {
        Some(ArtworkAsked {
            // A clear of a track that shows no artwork is not called: its
            // app offers no Delete Artwork then, and upstream would write
            // the row for nothing.
            called: set.is_some() || before.is_some(),
            row: read::content_row(writer.library(), id).map_err(|e| fail_library(&e, false))?,
            content_top: read::content_marks(writer.library())
                .map_err(|e| fail_library(&e, false))?
                .top_usn,
            kept: match &before {
                Some(FieldValue::Text(old)) => {
                    Some(artwork::kept_files(&folder.join("share"), old))
                }
                _ => None,
            },
            set: None,
        })
    } else {
        None
    };
    if artwork.as_ref().is_some_and(|a| !a.called) {
        drop(writer);
        return Ok(Written {
            title: details.title,
            stored_path,
            changed: false,
            before: before.clone(),
            after: before,
            stored_before: stored_before.clone(),
            stored_after: stored_before,
            lock: None,
            artwork,
            others,
        });
    }

    // Step 5, last, for an artwork set: the private copy of the checked
    // image that upstream reads, the listing of the share's artwork folder,
    // then the share guard again, last, right before the call.
    let private = match set {
        Some(set) => {
            let private = PrivateImage::new(&set.bytes, &set.extension).map_err(|e| {
                fail(
                    ErrorKind::Internal,
                    format!("writing the private copy of the image: {e}"),
                    false,
                )
            })?;
            let listing = artwork::list(&set.share).map_err(|e| {
                refuse(
                    EditRefusalReason::TargetUnsafe,
                    format!(
                        "{} cannot be listed: {e}",
                        set.share.join(artwork::ARTWORK_FOLDER).display()
                    ),
                )
            })?;
            *listed = Some(listing.clone());
            if let Some(a) = artwork.as_mut() {
                a.set = Some(SetBack {
                    share: set.share.clone(),
                    before: listing,
                    image: set.image.clone(),
                    given: set.given.clone(),
                    extension: set.extension.clone(),
                });
            }
            share_check(master_db).map_err(share_refusal)?;
            Some(private)
        }
        None => None,
    };

    // Step 6. From here on the library may have changed.
    let called = call(
        &mut writer,
        id,
        edit,
        parsed,
        private.as_ref().map(PrivateImage::path),
    );
    // Upstream's refusal names the file it was given: name the caller's.
    let called = match (called, &private, set) {
        (Err(Stop::Refused { reason, message }), Some(private), Some(set)) => Err(Stop::Refused {
            reason,
            message: message.replace(
                &private.path().display().to_string(),
                &set.given.display().to_string(),
            ),
        }),
        (other, _, _) => other,
    };
    if let Some(private) = private {
        private.remove();
    }
    let row_written = called?;

    // Step 7.
    let (_, after) = read_shown(&writer, id, edit.field, true)?;
    let stored_after = read::stored_column(writer.library(), id, edit.field.column())
        .map_err(|e| fail_library(&e, true))?;
    // Upstream's lock call writes the row either way and returns no edit:
    // whether the lock changed is the lock before and after.
    let changed = if asked.is_some() {
        before != after
    } else {
        row_written
    };

    // Step 8 (its check is the read-back's first).
    drop(writer);
    Ok(Written {
        title: details.title,
        stored_path,
        changed,
        before,
        after,
        stored_before,
        stored_after,
        lock: asked,
        artwork,
        others,
    })
}

/// Shown in a mismatch message.
fn show(value: Option<&FieldValue>) -> String {
    match value {
        None => "none".to_string(),
        Some(FieldValue::Integer(n)) => n.to_string(),
        Some(FieldValue::Text(t)) => format!("`{t}`"),
    }
}

/// What the read-back gives the outcome.
#[derive(Debug)]
struct ReadBack {
    local_path: String,
    mapped: Option<bool>,
    /// The sidecar files left (with the override).
    left: Vec<String>,
    /// For an artwork edit, the files its call wrote, read back.
    artwork_files: Option<Vec<WrittenFile>>,
    /// For an artwork edit of a track that had artwork, its files, still
    /// there.
    artwork_files_kept: Option<Vec<String>>,
}

/// Step 9: no sidecar file of the database remains (with the override,
/// those left are recorded instead: a program that holds the file keeps its
/// own after the writer closes), and the library still opens: a fresh
/// private copy, `quick_check`, the details and the column as the writer's
/// session left them; the row not written when nothing changed, and for
/// the analysis lock its own read-back (`lock_read_back`), for the artwork
/// its own (`artwork_read_back`); and no table but the ones the field's
/// call writes (`tables_written`) moved.
fn read_back(
    master_db: &Path,
    id: &str,
    field: EditField,
    options: &EditTrackOptions,
    written: &Written,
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
    let details = copy.track(id).map_err(|e| fail_library(&e, true))?;
    let now = shown(field, &details);
    if now != written.after {
        return Err(broken(format!(
            "the read-back of {id} shows {field} as {}, not {}",
            show(now.as_ref()),
            show(written.after.as_ref())
        )));
    }
    let stored =
        read::stored_column(&copy.db, id, field.column()).map_err(|e| fail_library(&e, true))?;
    if stored.value != written.stored_after.value {
        return Err(broken(format!(
            "the read-back of {id} has {} as {}, not {}",
            field.column(),
            show(stored.value.as_ref()),
            show(written.stored_after.value.as_ref())
        )));
    }
    if let Some(asked) = written.lock {
        lock_read_back(&copy, id, asked, &written.stored_before, &stored)?;
    } else if !written.changed
        && (stored.rb_local_usn != written.stored_before.rb_local_usn
            || stored.updated_at != written.stored_before.updated_at)
    {
        return Err(broken(format!(
            "the read-back of {id} has another rb_local_usn or updated_at, though the edit \
             changed nothing"
        )));
    }
    let others =
        read::table_marks(&copy.db, tables_written(field)).map_err(|e| fail_library(&e, true))?;
    let moved = read::tables_moved(&written.others, &others);
    if !moved.is_empty() {
        return Err(broken(format!(
            "after the edit of {field} another table moved (its row count or its highest \
             rb_local_usn): {}",
            moved.join(", ")
        )));
    }
    let artwork_files = match &written.artwork {
        Some(asked) => Some(artwork_read_back(&copy, id, written, asked)?),
        None => None,
    };
    let artwork_files_kept = match written.artwork.as_ref().and_then(|a| a.kept.as_ref()) {
        Some(kept) => {
            let share = folder_of(master_db).join("share");
            if let Err(message) = artwork::still_kept(&share, kept) {
                return Err(broken(message));
            }
            Some(kept.clone())
        }
        None => None,
    };
    Ok(ReadBack {
        local_path: details.summary.local_path,
        mapped: details.summary.mapped,
        left,
        artwork_files,
        artwork_files_kept,
    })
}

/// The artwork's read-back, on the reopened copy, after the checks every
/// field gets (the details show `after`, `ImagePath` as stored is
/// `stored_after`, no other table moved). Every column of the row as it
/// was, but, when upstream was called, `ImagePath`, `rb_local_usn` (above
/// the one before) and `updated_at`; then the counter is the row's
/// `rb_local_usn` and no other track was written. A clear leaves `""`; a
/// set leaves upstream's path to the image it filed, and its files are
/// read back (`artwork::read_back_set`). Gives the files the call wrote:
/// none for a clear, or when nothing was called.
fn artwork_read_back(
    copy: &LibraryCopy,
    id: &str,
    written: &Written,
    asked: &ArtworkAsked,
) -> Result<Vec<WrittenFile>, Stop> {
    let row = read::content_row(&copy.db, id).map_err(|e| fail_library(&e, true))?;
    let bookkeeping = ["ImagePath", "rb_local_usn", "updated_at"];
    let mut moved: Vec<&str> = row
        .iter()
        .filter(|(column, value)| asked.row.get(*column) != Some(*value))
        .map(|(column, _)| column.as_str())
        .chain(
            asked
                .row
                .keys()
                .filter(|column| !row.contains_key(*column))
                .map(String::as_str),
        )
        .collect();
    if asked.called {
        moved.retain(|column| !bookkeeping.contains(column));
    }
    if !moved.is_empty() {
        return Err(broken(format!(
            "after the artwork edit the read-back of {id} has other values in {}",
            moved.join(", ")
        )));
    }
    if !asked.called {
        return Ok(Vec::new());
    }
    let stored =
        read::stored_column(&copy.db, id, "ImagePath").map_err(|e| fail_library(&e, true))?;
    let now = match (usn(&written.stored_before), usn(&stored)) {
        (Some(was), Some(is)) if is > was => is,
        (None, Some(is)) => is,
        _ => {
            return Err(broken(format!(
                "the read-back of {id} has rb_local_usn {}, not above {}: upstream writes the \
                 row on every artwork edit",
                show_text(stored.rb_local_usn.as_deref()),
                show_text(written.stored_before.rb_local_usn.as_deref()),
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
    let tracks = read::content_written_since(&copy.db, asked.content_top)
        .map_err(|e| fail_library(&e, true))?;
    if tracks != [id] {
        return Err(broken(format!(
            "after the artwork edit the tracks written are [{}], not [{id}]",
            tracks.join(", ")
        )));
    }
    let Some(set) = &asked.set else {
        // A clear.
        if written.stored_after.value != Some(FieldValue::Text(String::new())) {
            return Err(broken(format!(
                "the read-back of {id} has ImagePath {} after a clear, not ``",
                show(written.stored_after.value.as_ref())
            )));
        }
        return Ok(Vec::new());
    };
    let Some(FieldValue::Text(image_path)) = &written.stored_after.value else {
        return Err(broken(format!(
            "the read-back of {id} has ImagePath {} after a set",
            show(written.stored_after.value.as_ref())
        )));
    };
    artwork::read_back_set(
        &SetAsked {
            share: &set.share,
            before: &set.before,
            image: &set.image,
            given: &set.given,
            extension: &set.extension,
        },
        image_path,
    )
    .map_err(broken)
}

/// A row's `rb_local_usn` as a number.
fn usn(column: &StoredColumn) -> Option<i64> {
    column.rb_local_usn.as_deref()?.trim().parse().ok()
}

/// The analysis lock's read-back, on the reopened copy: bit 7 of `Analysed`
/// as asked, every other bit as it was, and the row written, its
/// `rb_local_usn` above the one before, also when the lock did not change
/// (upstream writes the row either way).
fn lock_read_back(
    copy: &LibraryCopy,
    id: &str,
    asked: LockAsked,
    before: &StoredColumn,
    now: &StoredColumn,
) -> Result<(), Stop> {
    let analysed = read::analysed(&copy.db, id).map_err(|e| fail_library(&e, true))?;
    let on = analysed & ANALYSIS_LOCK != 0;
    if on != asked.on {
        return Err(broken(format!(
            "the read-back of {id} has the analysis lock {}, not {}",
            if on { "on" } else { "off" },
            if asked.on { "on" } else { "off" },
        )));
    }
    if analysed & !ANALYSIS_LOCK != asked.analysed_before & !ANALYSIS_LOCK {
        return Err(broken(format!(
            "the read-back of {id} has Analysed {analysed}, from {}: a bit other than bit 7 \
             moved",
            asked.analysed_before
        )));
    }
    match (usn(before), usn(now)) {
        (Some(was), Some(is)) if is > was => Ok(()),
        (None, Some(_)) => Ok(()),
        _ => Err(broken(format!(
            "the read-back of {id} has rb_local_usn {}, not above {}: upstream writes the row \
             on every analysis lock edit",
            show_text(now.rb_local_usn.as_deref()),
            show_text(before.rb_local_usn.as_deref()),
        ))),
    }
}

/// A stored text in a mismatch message.
fn show_text(text: Option<&str>) -> String {
    text.map_or_else(|| "NULL".to_string(), |t| format!("`{t}`"))
}

/// The whole edit, steps 2 to 10.
fn run(
    master_db: &Path,
    id: &str,
    edit: &FieldEdit,
    options: &EditTrackOptions,
    checks: &Checks<'_>,
    listed: &mut Option<Listing>,
) -> Result<Edited, Stop> {
    let mut found = check_target(master_db, checks)?;
    let share = if is_set(edit) {
        Some(share_check(master_db).map_err(share_refusal)?)
    } else {
        None
    };
    check_id(id)?;
    let parsed = check_value(edit)?;
    let set = match share {
        Some(share) => Some(checked_image(edit, share)?),
        None => None,
    };
    let written = write(
        master_db,
        id,
        edit,
        parsed,
        options.passphrase.as_ref(),
        set.as_ref(),
        listed,
    )?;
    let ReadBack {
        local_path,
        mapped,
        left,
        artwork_files,
        artwork_files_kept,
    } = read_back(master_db, id, edit.field, options, &written)?;
    found.merge(WriteChecks {
        sidecars: left,
        ..WriteChecks::default()
    });
    Ok(Edited {
        schema_version: EDIT_SCHEMA_VERSION,
        id: id.to_string(),
        title: written.title,
        field: edit.field,
        value: edit.value.clone(),
        column: edit.field.column().to_string(),
        changed: written.changed,
        before: written.before,
        after: written.after,
        stored_before: written.stored_before.value,
        stored_after: written.stored_after.value,
        stored_path: written.stored_path,
        local_path,
        mapped,
        artwork_files,
        artwork_files_kept,
        overridden_checks: target::overridden(found, checks.overriding),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};
    use std::fs;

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

    fn genre(value: &str) -> FieldEdit {
        FieldEdit {
            field: EditField::Genre,
            value: value.into(),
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

    /// A panic that escapes a step is an outcome, never an unwind.
    #[test]
    fn a_panic_is_a_failure_that_says_the_library_may_have_changed() {
        let result = caught(|| std::panic::panic_any("boom in upstream"));
        let EditOutcome::Failed(f) = outcome("10000", &genre("Techno"), result, None) else {
            panic!("not a failure");
        };
        assert_eq!(f.error.kind, ErrorKind::Internal);
        assert!(
            f.error.message.contains("boom in upstream"),
            "{}",
            f.error.message
        );
        assert!(f.library_changed);
        assert_eq!((f.id.as_str(), f.field), ("10000", EditField::Genre));
        assert_eq!(f.value, "Techno");
    }

    /// Every field but rating, colour, comment and the analysis lock goes
    /// through `set_field_with_undo`, and to the upstream field of its name.
    #[test]
    fn each_field_picks_its_upstream_call() {
        for field in EditField::ALL {
            let want = match field {
                EditField::Rating => UpstreamCall::Rating,
                EditField::Color => UpstreamCall::Color,
                EditField::Comment => UpstreamCall::Comment,
                EditField::AnalysisLock => UpstreamCall::AnalysisLock,
                EditField::Artwork => UpstreamCall::Artwork,
                _ => {
                    let wire = match field {
                        EditField::TrackNumber => "trackNumber",
                        EditField::DiscNumber => "discNumber",
                        EditField::OriginalArtist => "originalArtist",
                        EditField::PlayCount => "playCount",
                        other => other.as_str(),
                    };
                    UpstreamCall::Field(TrackField::parse(wire).unwrap())
                }
            };
            assert_eq!(upstream_call(field), want, "{field}");
        }
    }

    #[test]
    fn the_values_the_sdk_checks_to_pick_the_call() {
        assert_eq!(stars(" 4 ").ok(), Some(4));
        assert_eq!(stars("6").ok(), Some(6), "upstream refuses it, not the SDK");
        for bad in ["", "abc", "-1", "4.5", "300"] {
            assert!(matches!(
                stars(bad),
                Err(Stop::Refused {
                    reason: EditRefusalReason::InvalidValue,
                    ..
                })
            ));
        }
        // No Color is "0", as upstream's app sends it; never NULL.
        assert_eq!(colour("").ok(), Some(Some("0")));
        assert_eq!(colour("  ").ok(), Some(Some("0")));
        assert_eq!(colour(" 0 ").ok(), Some(Some("0")));
        assert_eq!(colour(" 3 ").ok(), Some(Some("3")));
        assert_eq!(colour("8").ok(), Some(Some("8")));
        for bad in ["9", "03", "00", "pink", "-1", "1.0"] {
            assert!(matches!(
                colour(bad),
                Err(Stop::Refused {
                    reason: EditRefusalReason::InvalidValue,
                    ..
                })
            ));
        }
        // The analysis lock: 1 locks, 0 or empty unlocks, trimmed.
        assert_eq!(lock("1").ok(), Some(true));
        assert_eq!(lock(" 1 ").ok(), Some(true));
        for off in ["0", " 0", "", "  "] {
            assert_eq!(lock(off).ok(), Some(false), "{off:?}");
        }
        for bad in ["2", "yes", "true", "on", "01", "1.0", "-1", "locked"] {
            let Err(Stop::Refused { reason, message }) = lock(bad) else {
                panic!("{bad:?} taken");
            };
            assert_eq!(reason, EditRefusalReason::InvalidValue);
            assert!(message.contains("is not an analysis lock"), "{message}");
        }
        // Checked before the writer opens the copy: the values the SDK
        // parses, a rating's, a colour's and the lock's, each given on to
        // the call; every other field's text is upstream's to parse.
        let edit = |field, value: &str| FieldEdit {
            field,
            value: value.into(),
        };
        let refused = |field, value: &str, says: &str| {
            let edit = edit(field, value);
            let Err(Stop::Refused { reason, message }) = check_value(&edit) else {
                panic!("{field} {value:?} taken");
            };
            assert_eq!(reason, EditRefusalReason::InvalidValue, "{field} {value:?}");
            assert!(message.contains(says), "{field} {value:?}: {message}");
        };
        refused(EditField::AnalysisLock, "yes", "is not an analysis lock");
        refused(
            EditField::Rating,
            "abc",
            "`abc` is not a rating: a whole number of stars, 0 to 5",
        );
        refused(EditField::Rating, "", "is not a rating");
        refused(
            EditField::Color,
            "9",
            "`9` is not a colour: one of the ids 1 to 8",
        );
        assert_eq!(
            check_value(&edit(EditField::AnalysisLock, " 1 ")).ok(),
            Some(Parsed::Lock(true))
        );
        assert_eq!(
            check_value(&edit(EditField::AnalysisLock, "")).ok(),
            Some(Parsed::Lock(false))
        );
        assert_eq!(
            check_value(&edit(EditField::Rating, " 4 ")).ok(),
            Some(Parsed::Stars(4))
        );
        // Upstream refuses 6 stars, with its own message.
        assert_eq!(
            check_value(&edit(EditField::Rating, "6")).ok(),
            Some(Parsed::Stars(6))
        );
        assert_eq!(
            check_value(&edit(EditField::Color, "")).ok(),
            Some(Parsed::Colour(Some("0")))
        );
        assert_eq!(
            check_value(&edit(EditField::Color, " 3 ")).ok(),
            Some(Parsed::Colour(Some("3")))
        );
        for field in EditField::ALL {
            let abc = edit(field, "abc");
            let parsed = check_value(&abc);
            match upstream_call(field) {
                UpstreamCall::Field(_) | UpstreamCall::Comment => {
                    assert_eq!(parsed.ok(), Some(Parsed::AsGiven), "{field}");
                }
                // The image is checked after the id (`checked_image`).
                UpstreamCall::Artwork => assert_eq!(parsed.ok(), Some(Parsed::Artwork)),
                _ => assert!(parsed.is_err(), "{field}"),
            }
        }
    }

    /// A bad rating or colour is refused at step 2: before the writer
    /// opens the copy, so before the track is looked up (an id no track
    /// has is still `invalid_value`) and with the copy's bytes as they
    /// were.
    #[test]
    fn a_rating_or_colour_the_sdk_refuses_is_refused_before_the_writer_opens() {
        let (_dir, master) = library();
        let before = fs::read(&master).unwrap();
        for (field, value, says) in [
            (EditField::Rating, "abc", "is not a rating"),
            (EditField::Color, "9", "is not a colour"),
        ] {
            let edit = FieldEdit {
                field,
                value: value.into(),
            };
            for id in ["10000", "424242"] {
                match edit_with(&master, id, &edit, &granted(), &[], &none) {
                    EditOutcome::Refused(r) => {
                        assert_eq!(r.reason, EditRefusalReason::InvalidValue, "{field} {id}");
                        assert!(r.message.contains(says), "{}", r.message);
                    }
                    other => panic!("{other:?}"),
                }
            }
        }
        assert_eq!(fs::read(&master).unwrap(), before);
    }

    /// Each field's call may write its own tables only: the track's row,
    /// the counter's, and a name field's lookup table.
    #[test]
    fn each_field_names_the_tables_its_call_writes() {
        for field in EditField::ALL {
            let tables = tables_written(field);
            assert_eq!(&tables[..2], ["djmdContent", "agentRegistry"], "{field}");
            let lookup = match field {
                EditField::Artist
                | EditField::OriginalArtist
                | EditField::Composer
                | EditField::Remixer => Some("djmdArtist"),
                EditField::Album => Some("djmdAlbum"),
                EditField::Genre => Some("djmdGenre"),
                EditField::Label => Some("djmdLabel"),
                _ => None,
            };
            assert_eq!(tables.get(2).copied(), lookup, "{field}");
            assert!(tables.len() <= 3, "{field}");
        }
    }

    /// Only an id in its own decimal spelling is taken: the library reads
    /// key a track by its id as a number.
    #[test]
    fn an_id_must_be_a_number_as_the_reads_spell_it() {
        for good in ["0", "10001", "18446744073709551615"] {
            assert!(check_id(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            " 10001",
            "10001 ",
            "010001",
            "+1",
            "-1",
            "x-1",
            "1e3",
            "18446744073709551616",
        ] {
            let Err(Stop::Refused { reason, message }) = check_id(bad) else {
                panic!("{bad:?} taken");
            };
            assert_eq!(reason, EditRefusalReason::NotFound);
            assert!(message.contains("is not a number"), "{message}");
        }
    }

    /// Only the pinned messages, from the calls that give them, are the
    /// value's refusal; anything else upstream refuses is a failure.
    #[test]
    fn only_the_pinned_refusals_are_the_values() {
        let value = [
            (EditField::Year, "\"abc\" is not a whole number"),
            (EditField::TrackNumber, "10000 is outside 0 to 9999"),
            (EditField::DiscNumber, "1000 is outside 0 to 999"),
            (EditField::PlayCount, "\"1.5\" is not a whole number"),
            (EditField::Rating, "6 is not a rating between 0 and 5"),
            (
                EditField::Key,
                "\"9A\" is not a key the library knows; a new djmdKey row needs its Seq \
                 explained by a diff recording",
            ),
            (
                EditField::Artwork,
                "/srv/covers/cover.gif is not a JPEG or PNG",
            ),
        ];
        for (field, message) in value {
            assert!(refuses_the_value(field, message), "{field}: {message}");
        }
        let other = [
            (EditField::Year, "missing or duplicate local update counter"),
            (EditField::Key, "missing or duplicate local update counter"),
            (EditField::Rating, "\"abc\" is not a whole number"),
            (EditField::Title, "\"abc\" is not a whole number"),
            (EditField::Genre, "\"9A\" is not a key the library knows"),
            (EditField::Color, "6 is not a rating between 0 and 5"),
            (EditField::Comment, "10000 is outside 0 to 9999"),
            (
                EditField::Artist,
                "djmdArtist.ArtistID is not a writable reference",
            ),
            // The lock's own refusal can follow the lookup only through
            // another writer: a failure, not the value's.
            (EditField::AnalysisLock, "Track no longer exists"),
            (EditField::AnalysisLock, "6 is not a rating between 0 and 5"),
            (
                EditField::Artwork,
                "missing or duplicate local update counter",
            ),
            (EditField::Artwork, "\"9A\" is not a key the library knows"),
            (
                EditField::Title,
                "/srv/covers/cover.gif is not a JPEG or PNG",
            ),
        ];
        for (field, message) in other {
            assert!(!refuses_the_value(field, message), "{field}: {message}");
        }
    }

    /// Every message part the SDK tells upstream's value refusals apart by
    /// is in upstream's source, in the format string that makes it. The
    /// refusals a fixture can produce are also pinned by behaviour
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
            format!("\"{{value:?}}{NOT_A_WHOLE_NUMBER}\""),
            format!("\"{{n}}{OUTSIDE_THE_RANGE}{{max}}\""),
            format!("\"{{stars}}{NOT_A_RATING}\""),
            format!("\"{{name:?}}{NOT_A_KEY};"),
            format!("\"{{}}{NOT_JPEG_OR_PNG}\""),
        ] {
            assert!(
                text.contains(&quoted),
                "upstream's {} no longer says {quoted}",
                source.display()
            );
        }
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
                &genre("Techno"),
                &granted(),
                std::slice::from_ref(&master),
                &none,
            ) {
                EditOutcome::Refused(r) => {
                    assert_eq!(r.reason, EditRefusalReason::TargetUnsafe, "{}", r.message);
                    assert!(r.message.contains("installed library"), "{}", r.message);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(fs::read(&master).unwrap(), before);
    }

    /// A failure after upstream's call: a companion file the edit did not
    /// expect, then a read-back that does not match. Each is `failed`,
    /// `internal`, with `library_changed: true`, and the library did change.
    #[test]
    fn a_failure_after_the_call_says_the_library_changed() {
        let (_dir, master) = library();
        let options = granted();
        let edit = genre("Injected");
        check_target(&master, &plain()).unwrap();
        let written = write(
            &master,
            "10000",
            &edit,
            Parsed::AsGiven,
            options.passphrase.as_ref(),
            None,
            &mut None,
        )
        .unwrap();
        assert!(written.changed);

        let journal = master.with_file_name("master.db-journal");
        fs::write(&journal, b"").unwrap();
        // With the override, the sidecar file left is recorded instead.
        let overridden = EditTrackOptions {
            override_write_checks: true,
            ..granted()
        };
        let back = read_back(&master, "10000", edit.field, &overridden, &written).unwrap();
        assert_eq!(back.left, ["master.db-journal"]);
        assert_eq!(back.artwork_files, None);
        let result = read_back(&master, "10000", edit.field, &options, &written).map(|_| ());
        let Err(Stop::Failed {
            error,
            library_changed,
        }) = result
        else {
            panic!("not a failure: {result:?}");
        };
        assert!(library_changed);
        assert_eq!(error.kind, ErrorKind::Internal);
        assert!(
            error.message.contains("master.db-journal"),
            "{}",
            error.message
        );
        fs::remove_file(&journal).unwrap();

        let claimed = Written {
            after: Some(FieldValue::Text("Something else".into())),
            ..written.clone()
        };
        let result = read_back(&master, "10000", edit.field, &options, &claimed).map(|_| ());
        let Err(Stop::Failed {
            error,
            library_changed,
        }) = result
        else {
            panic!("not a failure: {result:?}");
        };
        assert!(library_changed);
        assert_eq!(error.kind, ErrorKind::Internal);
        assert!(error.message.contains("Injected"), "{}", error.message);

        // The write itself stands: the library did change.
        let copy = LibraryCopy::open(
            &master,
            &LibraryOptions {
                passphrase: Some(FIXTURE_PASSPHRASE.into()),
                ..LibraryOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            copy.track("10000").unwrap().summary.genre.as_deref(),
            Some("Injected")
        );
        assert!(read_back(&master, "10000", edit.field, &options, &written).is_ok());
    }

    /// A row written in another table behind the edit fails the read-back,
    /// naming the table (`failed`, `internal`, `library_changed: true`);
    /// one in a table the field's call writes is not this check's.
    #[test]
    fn a_row_written_in_another_table_fails_the_read_back() {
        let (_dir, master) = library();
        let options = granted();
        let edit = genre("Injected");
        check_target(&master, &plain()).unwrap();
        let written = write(
            &master,
            "10000",
            &edit,
            Parsed::AsGiven,
            options.passphrase.as_ref(),
            None,
            &mut None,
        )
        .unwrap();
        // A new genre: its lookup table is one the call writes.
        assert!(!written.others.contains_key("djmdGenre"));
        assert!(written.others.contains_key("djmdArtist"));
        fixture_sql(
            &master,
            "UPDATE djmdGenre SET rb_local_usn = 999999 WHERE ID = \
             (SELECT MIN(ID) FROM djmdGenre);",
        )
        .unwrap();
        assert!(read_back(&master, "10000", edit.field, &options, &written).is_ok());
        fixture_sql(
            &master,
            "UPDATE djmdArtist SET rb_local_usn = 999999 WHERE ID = \
             (SELECT MIN(ID) FROM djmdArtist); \
             DELETE FROM djmdSongMyTag; \
             INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, \
             rb_local_deleted, created_at, updated_at) VALUES ('behind', '700002', '10001', 1, \
             'behind', 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00');",
        )
        .unwrap();
        let result = read_back(&master, "10000", edit.field, &options, &written).map(|_| ());
        let Err(Stop::Failed {
            error,
            library_changed,
        }) = result
        else {
            panic!("not a failure: {result:?}");
        };
        assert!(library_changed);
        assert_eq!(error.kind, ErrorKind::Internal);
        assert!(
            error.message.contains(
                "after the edit of genre another table moved (its row count or its highest \
                 rb_local_usn): djmdArtist, djmdSongMyTag"
            ),
            "{}",
            error.message
        );
    }

    /// The analysis lock's read-back: a lock not as asked, a bit other than
    /// bit 7 that moved, and a row not written (its `rb_local_usn` not above
    /// the one before) are each `failed`, `internal`, `library_changed:
    /// true`. A row whose `rb_local_usn` was NULL before is written when it
    /// has one after. The fixture track 10001 stores `Analysed` 105,
    /// unlocked.
    #[test]
    fn the_lock_read_back_checks_the_bit_the_other_bits_and_the_row() {
        let (_dir, master) = library();
        let options = granted();
        let edit = FieldEdit {
            field: EditField::AnalysisLock,
            value: "1".into(),
        };
        check_target(&master, &plain()).unwrap();
        let written = write(
            &master,
            "10001",
            &edit,
            Parsed::Lock(true),
            options.passphrase.as_ref(),
            None,
            &mut None,
        )
        .unwrap();
        assert!(written.changed);
        assert_eq!(written.before, Some(FieldValue::Integer(0)));
        assert_eq!(written.after, Some(FieldValue::Integer(1)));
        assert_eq!(written.stored_before.value, Some(FieldValue::Integer(105)));
        assert_eq!(written.stored_after.value, Some(FieldValue::Integer(233)));
        let asked = written.lock.unwrap();
        assert!(asked.on);
        assert_eq!(asked.analysed_before, 105);
        assert!(read_back(&master, "10001", edit.field, &options, &written).is_ok());

        let fails = |claimed: &Written, says: &str| {
            let result = read_back(&master, "10001", edit.field, &options, claimed).map(|_| ());
            let Err(Stop::Failed {
                error,
                library_changed,
            }) = result
            else {
                panic!("not a failure: {result:?}");
            };
            assert!(library_changed);
            assert_eq!(error.kind, ErrorKind::Internal);
            assert!(error.message.contains(says), "{}", error.message);
        };
        fails(
            &Written {
                lock: Some(LockAsked { on: false, ..asked }),
                ..written.clone()
            },
            "has the analysis lock on, not off",
        );
        fails(
            &Written {
                lock: Some(LockAsked {
                    analysed_before: 1,
                    ..asked
                }),
                ..written.clone()
            },
            "a bit other than bit 7 moved",
        );
        // 105 + 256: bit 8 is checked too, not only bits 0 to 6.
        fails(
            &Written {
                lock: Some(LockAsked {
                    analysed_before: 361,
                    ..asked
                }),
                ..written.clone()
            },
            "a bit other than bit 7 moved",
        );
        fails(
            &Written {
                stored_before: written.stored_after.clone(),
                ..written.clone()
            },
            "upstream writes the row on every analysis lock edit",
        );
        let no_usn_before = Written {
            stored_before: StoredColumn {
                rb_local_usn: None,
                ..written.stored_before.clone()
            },
            ..written.clone()
        };
        assert!(read_back(&master, "10001", edit.field, &options, &no_usn_before).is_ok());
    }

    /// Only NULL (read as 0) or a whole number 0 to 255 can be locked:
    /// anything else is `invalid_value`, naming the stored value.
    #[test]
    fn only_null_or_a_byte_can_be_locked() {
        let stored = |value| StoredColumn {
            value,
            rb_local_usn: Some("7".into()),
            updated_at: None,
        };
        assert_eq!(lockable("1", &stored(None)).ok(), Some(0));
        for n in [0, 1, 105, 128, 233, 255] {
            assert_eq!(
                lockable("1", &stored(Some(FieldValue::Integer(n)))).ok(),
                Some(n)
            );
        }
        for (value, shown) in [
            (FieldValue::Integer(256), "as 256:"),
            (FieldValue::Integer(-128), "as -128:"),
            (FieldValue::Integer(384), "as 384:"),
            (FieldValue::Text("105.5".into()), "as `105.5`:"),
            (FieldValue::Text("105".into()), "as `105`:"),
        ] {
            let Err(Stop::Refused { reason, message }) = lockable("10001", &stored(Some(value)))
            else {
                panic!("{shown} taken");
            };
            assert_eq!(reason, EditRefusalReason::InvalidValue);
            assert!(
                message.starts_with(&format!("the track 10001 stores Analysed {shown}")),
                "{message}"
            );
            assert!(message.contains("keeps only its bits 0 to 6"), "{message}");
        }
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
            match edit_with(&master, "10000", &genre("Techno"), &options, &[], &panics) {
                EditOutcome::Failed(f) => {
                    assert_eq!(f.error.kind, ErrorKind::Internal);
                    assert!(f.error.message.contains("boom"), "{}", f.error.message);
                    assert!(!f.library_changed);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(fs::read(&master).unwrap(), bytes, "nothing written");
    }

    /// An artwork set with the share folder the add's layout has.
    fn artwork_library() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let (dir, master) = library();
        let share = master.parent().unwrap().join("share");
        fs::create_dir_all(share.join("PIONEER/Artwork")).unwrap();
        (dir, master, share)
    }

    /// The private copy (decision 10): upstream files the bytes the image
    /// check read, whatever the image becomes after the check, other bytes
    /// or a FIFO in its place, which nothing then opens (the write returns).
    /// The read-back sees the image changed and fails, naming it, with
    /// `library_changed: true`.
    #[cfg(unix)]
    #[test]
    fn upstream_files_the_checked_bytes_whatever_the_image_becomes() {
        for fifo in [false, true] {
            let (dir, master, share) = artwork_library();
            let given = dir.path().join("cover.png");
            let checked = crate::testing::png_image(20, 10);
            fs::write(&given, &checked).unwrap();
            let edit = FieldEdit {
                field: EditField::Artwork,
                value: given.to_string_lossy().into_owned(),
            };
            check_target(&master, &plain()).unwrap();
            let set = checked_image(&edit, share_check(&master).unwrap()).unwrap();
            assert_eq!(set.bytes, checked);
            assert_eq!(set.extension, "png");
            // The image changes after the check.
            fs::remove_file(&given).unwrap();
            if fifo {
                // `mkfifo(1)`: on Linux and macOS alike (rustix has no mkfifoat on macOS).
                assert!(std::process::Command::new("mkfifo")
                    .arg("-m")
                    .arg("600")
                    .arg(&given)
                    .status()
                    .unwrap()
                    .success());
            } else {
                fs::write(&given, crate::testing::png_image(30, 30)).unwrap();
            }
            let (tx, rx) = std::sync::mpsc::channel();
            let (m, e) = (master.clone(), edit.clone());
            std::thread::spawn(move || {
                let mut listed = None;
                let written = write(
                    &m,
                    "10001",
                    &e,
                    Parsed::Artwork,
                    Some(&FIXTURE_PASSPHRASE.to_string()),
                    Some(&set),
                    &mut listed,
                );
                let back = written
                    .as_ref()
                    .ok()
                    .map(|w| read_back(&m, "10001", e.field, &granted(), w).map(|_| ()));
                let _ = tx.send((written, listed, back));
            });
            let (written, listed, back) = rx
                .recv_timeout(std::time::Duration::from_secs(60))
                .expect("the write never opens the image given");
            let written = written.unwrap();
            assert!(listed.is_some(), "the listing before the call");
            let Some(FieldValue::Text(path)) = &written.stored_after.value else {
                panic!("{written:?}");
            };
            assert_eq!(
                fs::read(share.join(&path[1..])).unwrap(),
                checked,
                "fifo {fifo}: the checked bytes are filed"
            );
            let Some(Err(Stop::Failed {
                error,
                library_changed,
            })) = back
            else {
                panic!("fifo {fifo}: the read-back took the changed image: {back:?}");
            };
            assert!(library_changed);
            assert_eq!(error.kind, ErrorKind::Internal);
            let says = if fifo {
                "the image given cannot be read again after the set"
            } else {
                "changed during the set"
            };
            assert!(error.message.contains(says), "{}", error.message);
        }
    }

    /// Upstream's extension refusal (pinned, and made before any file or
    /// row is written) is `invalid_value`, naming the image as given, not
    /// the private copy upstream was handed. The SDK's check refuses such
    /// an image first, so the set is made here as if it had passed.
    #[test]
    fn upstreams_extension_refusal_names_the_image_given() {
        let (dir, master, share) = artwork_library();
        let given = dir.path().join("cover.gif");
        let set = SetImage {
            share: share.clone(),
            image: crate::library::artwork_image::ArtworkImage {
                schema_version: 1,
                path: given.to_string_lossy().into_owned(),
                format: crate::library::artwork_image::ArtworkFormat::Png,
                size: 6,
                mtime_ns: 0,
                sha256: String::new(),
                width: 1,
                height: 1,
            },
            bytes: b"GIF89a".to_vec(),
            given: given.clone(),
            extension: "gif".into(),
        };
        let edit = FieldEdit {
            field: EditField::Artwork,
            value: given.to_string_lossy().into_owned(),
        };
        let bytes = fs::read(&master).unwrap();
        let mut listed = None;
        let Err(Stop::Refused { reason, message }) = write(
            &master,
            "10001",
            &edit,
            Parsed::Artwork,
            Some(&FIXTURE_PASSPHRASE.to_string()),
            Some(&set),
            &mut listed,
        ) else {
            panic!("not refused");
        };
        assert_eq!(reason, EditRefusalReason::InvalidValue);
        assert_eq!(message, format!("{}{NOT_JPEG_OR_PNG}", given.display()));
        assert_eq!(fs::read(&master).unwrap(), bytes, "nothing written");
        assert_eq!(
            artwork::list(&share).unwrap(),
            listed.unwrap(),
            "no file filed"
        );
    }
}
