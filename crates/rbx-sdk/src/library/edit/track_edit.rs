//! `edit_track` (feature `write`): one field of one track in a library copy,
//! through the upstream call upstream's app makes for that field, read back.
//!
//! The steps are `docs/library-edits.md` (*Editing a field*), numbered as
//! there. The library does not change before step 6, and every refusal is
//! made before it; from step 6 on a failure is `failed` with
//! `library_changed: true`.
//!
//! Every write is upstream's: `Writer::set_field_with_undo`,
//! `set_rating_with_undo`, `set_color_with_undo` or `set_comment_with_undo`.
//! The edit each returns is read for whether it is empty, then dropped: no
//! Undo is kept. The SDK writes no SQL of its own here.

use std::io;
use std::path::{Path, PathBuf};

use rbl_db::write::{TrackField, Writer};

use super::model::{
    EditFailure, EditField, EditOutcome, EditRefusal, EditRefusalReason, EditTrackOptions, Edited,
    FieldEdit, FieldValue,
};
use super::read::{self, StoredColumn};
use super::target::{self, folder_of, in_use_names, READ_ONLY_MESSAGE};
use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::library::copy::LibraryCopy;
use crate::library::model::{LibraryOptions, TrackDetails};
use crate::library::open::{self, guard};
use crate::version::EDIT_SCHEMA_VERSION;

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
/// The target is a copy the caller owns, never the installed library or a
/// library in use. With `options.access` read-only (the default) the
/// answer is `refused` (`read_only_mode`) before anything is looked at.
/// Every other refusal is made before anything is written. A track that
/// already shows the value is not written (`changed: false`), as rekordbox
/// leaves it. See `docs/library-edits.md`, *Editing a field*.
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
        );
    }
    let installed = match open::detect_installed() {
        Ok(found) => found,
        Err(e) => return outcome(id, edit, Err(fail_library(&e, false))),
    };
    edit_with(master_db, id, edit, options, &installed)
}

/// [`edit_track`] past the access check, with the installed library's
/// paths given (a test names one without touching the environment).
///
/// Every upstream call is guarded at its step, so a panic there is `failed`
/// with what the step knows of the library. A panic anywhere else is caught
/// here too: `failed`, `internal`, and `library_changed: true`, since where
/// it happened is not known. Nothing unwinds out of `edit_track`.
pub(crate) fn edit_with(
    master_db: &Path,
    id: &str,
    edit: &FieldEdit,
    options: &EditTrackOptions,
    installed: &[PathBuf],
) -> EditOutcome {
    outcome(
        id,
        edit,
        caught(|| run(master_db, id, edit, options, installed)),
    )
}

/// Runs an edit; a panic that escaped every step's own guard is `failed`
/// (`internal`) with `library_changed: true`.
fn caught(edit: impl FnOnce() -> Result<Edited, Stop>) -> Result<Edited, Stop> {
    guard("editing the track", edit).unwrap_or_else(|e| Err(fail_library(&e, true)))
}

fn outcome(id: &str, edit: &FieldEdit, result: Result<Edited, Stop>) -> EditOutcome {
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
        }),
    }
}

/// Step 2, the shared target guard.
fn check_target(master_db: &Path, installed: &[PathBuf]) -> Result<(), Stop> {
    target::check(master_db, installed).map_err(|r| {
        let reason = match r.problem {
            target::Problem::NotAtRest => EditRefusalReason::NotAtRest,
            target::Problem::Unsafe => EditRefusalReason::TargetUnsafe,
        };
        refuse(reason, r.message)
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
    })
}

/// A rating's stars, for `set_rating_with_undo`. Only what picks the call
/// is checked here: a whole number that fits its argument. Upstream refuses
/// one above 5 with its own message.
fn stars(value: &str) -> Result<u8, Stop> {
    value.trim().parse::<u8>().map_err(|_| {
        refuse(
            EditRefusalReason::InvalidValue,
            format!("`{value}` is not a rating: a whole number of stars, 0 to 5"),
        )
    })
}

/// A colour for `set_color_with_undo`: empty is none, else one of the ids
/// 1 to 8 upstream's app offers. Upstream's crate stores any text it is
/// given; its app never sends anything else.
fn colour(value: &str) -> Result<Option<&str>, Stop> {
    match value.trim() {
        "" => Ok(None),
        id @ ("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8") => Ok(Some(id)),
        _ => Err(refuse(
            EditRefusalReason::InvalidValue,
            format!(
                "`{value}` is not a colour: one of the ids 1 to 8 (named in the library's \
                 djmdColor), or empty for none"
            ),
        )),
    }
}

/// Step 6: the upstream call. Gives whether upstream wrote the row (the
/// edit it returned is not empty). Its refusal is `invalid_value`, with its
/// message: on these paths upstream refuses before its transaction.
fn call(writer: &mut Writer, id: &str, edit: &FieldEdit) -> Result<bool, Stop> {
    let value = edit.value.as_str();
    let what = format!("editing the {}", edit.field);
    let result = match upstream_call(edit.field) {
        UpstreamCall::Field(field) => guard(&what, || writer.set_field_with_undo(id, field, value)),
        UpstreamCall::Rating => {
            let stars = stars(value)?;
            guard(&what, || writer.set_rating_with_undo(id, stars))
        }
        UpstreamCall::Color => {
            let colour = colour(value)?;
            guard(&what, || writer.set_color_with_undo(id, colour))
        }
        UpstreamCall::Comment => guard(&what, || writer.set_comment_with_undo(id, value)),
    };
    match result.map_err(|e| fail_library(&e, true))? {
        Ok((_, track_edit)) => Ok(!track_edit.is_empty()),
        Err(rbl_db::DbError::WriteRefused(message)) => {
            let message = if edit.field == EditField::Key {
                with_key_names(writer.library(), message)
            } else {
                message
            };
            Err(refuse(EditRefusalReason::InvalidValue, message))
        }
        Err(e) => Err(fail_db(&what, &e, true)),
    }
}

/// Upstream's refusal of a key, with the names a key edit may use.
fn with_key_names(lib: &rbl_db::Library, message: String) -> String {
    match read::key_names(lib) {
        Ok(names) if names.is_empty() => format!("{message}; the library has no keys"),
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
    }
}

/// The field as the SDK's track details would show it, from upstream's own
/// details in the writer's session (the details are upstream's for these
/// fields; the colour is named as the library reads name it).
fn shown_in_session(
    lib: &rbl_db::Library,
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
            // As the index reads `ColorID`: a number (text trimmed, a real
            // truncated), 0 for none.
            let id = d.color.trim().parse::<f64>().unwrap_or(0.0);
            if id >= 1.0 && id.is_finite() {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let id = id.min(255.0) as usize;
                let names = read::colour_names(lib)?;
                names.get(id - 1).and_then(|name| some_text(name))
            } else {
                None
            }
        }
        EditField::Comment => some_text(&d.comment),
    })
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
    let shown = shown_in_session(writer.library(), field, &details)
        .map_err(|e| fail_library(&e, library_changed))?;
    Ok((details, shown))
}

/// Steps 3 to 8: everything that writes, and what the writer's session
/// reads around it.
fn write(
    master_db: &Path,
    id: &str,
    edit: &FieldEdit,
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
        // Upstream's location needs one; an edit never writes it.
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

    // Step 6. From here on the library may have changed.
    let changed = call(&mut writer, id, edit)?;

    // Step 7.
    let (_, after) = read_shown(&writer, id, edit.field, true)?;
    let stored_after = read::stored_column(writer.library(), id, edit.field.column())
        .map_err(|e| fail_library(&e, true))?;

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

/// Step 9: no companion file remains, and the library still opens: a
/// fresh private copy, `quick_check`, the details and the column as the
/// writer's session left them. Gives the track's local path and whether
/// the map matched.
fn read_back(
    master_db: &Path,
    id: &str,
    field: EditField,
    options: &EditTrackOptions,
    written: &Written,
) -> Result<(String, Option<bool>), Stop> {
    let busy = in_use_names(&folder_of(master_db)).map_err(|e| {
        fail(
            ErrorKind::Unreadable,
            format!("listing the library's folder: {e}"),
            true,
        )
    })?;
    if !busy.is_empty() {
        return Err(broken(format!(
            "after the edit the library's folder holds {}",
            busy.join(", ")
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
    if !written.changed
        && (stored.rb_local_usn != written.stored_before.rb_local_usn
            || stored.updated_at != written.stored_before.updated_at)
    {
        return Err(broken(format!(
            "the read-back of {id} has another rb_local_usn or updated_at, though the edit \
             changed nothing"
        )));
    }
    Ok((details.summary.local_path, details.summary.mapped))
}

/// The whole edit, steps 2 to 10.
fn run(
    master_db: &Path,
    id: &str,
    edit: &FieldEdit,
    options: &EditTrackOptions,
    installed: &[PathBuf],
) -> Result<Edited, Stop> {
    check_target(master_db, installed)?;
    let written = write(master_db, id, edit, options.passphrase.as_ref())?;
    let (local_path, mapped) = read_back(master_db, id, edit.field, options, &written)?;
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};
    use std::fs;

    fn granted() -> EditTrackOptions {
        EditTrackOptions {
            access: AccessMode::ReadWrite,
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..EditTrackOptions::default()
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
        let EditOutcome::Failed(f) = outcome("10000", &genre("Techno"), result) else {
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

    /// Every field but rating, colour and comment goes through
    /// `set_field_with_undo`, and to the upstream field of its name.
    #[test]
    fn each_field_picks_its_upstream_call() {
        for field in EditField::ALL {
            let want = match field {
                EditField::Rating => UpstreamCall::Rating,
                EditField::Color => UpstreamCall::Color,
                EditField::Comment => UpstreamCall::Comment,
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
        assert_eq!(colour("").ok(), Some(None));
        assert_eq!(colour("  ").ok(), Some(None));
        assert_eq!(colour(" 3 ").ok(), Some(Some("3")));
        for bad in ["0", "9", "03", "pink", "-1"] {
            assert!(matches!(
                colour(bad),
                Err(Stop::Refused {
                    reason: EditRefusalReason::InvalidValue,
                    ..
                })
            ));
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
        check_target(&master, &[]).unwrap();
        let written = write(&master, "10000", &edit, options.passphrase.as_ref()).unwrap();
        assert!(written.changed);

        let journal = master.with_file_name("master.db-journal");
        fs::write(&journal, b"").unwrap();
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
}
