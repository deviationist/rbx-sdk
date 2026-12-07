//! `add_track` (feature `write`): one local file into a library copy, with
//! its analysis, the stored path from the caller's map, and the read-back.
//!
//! The steps are `docs/library-edits.md` (*Adding a track*), numbered as
//! there. The library does not change before step 8, and every refusal is
//! made before it; from step 8 on a failure is `failed` with
//! `library_changed: true`. The write checks and the share guard run
//! twice: with the target guard at step 2, and again just before upstream's
//! writer opens the copy at step 7, since the analysis between can take
//! seconds.
//!
//! The SQL writes here are the reviewed ones of *The stored path* and
//! *Keys from tags*: one `UPDATE` of `FolderPath`, the key fix by id, and
//! the transaction around them. Each names its rows by id and must change
//! exactly one row. Everything else is upstream's `Writer`.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::anlz_write;
use super::model::{
    AddFailure, AddOutcome, AddRefusal, AddRefusalReason, AddTrackOptions, Added, AnalysedKey,
    KeyNote, KeyNoteReason, PairUsed, WrittenFile,
};
use super::names::{self, Key, LibraryKeys};
use super::read::text_rows;
use super::summary;
use super::target::{self, folder_of, sidecar_names, Checks, READ_ONLY_MESSAGE};
use crate::access::AccessMode;
use crate::analyze::analyze_for_files;
use crate::error::{ErrorInfo, ErrorKind, LibraryError, TagError};
use crate::library::apps::apps_running;
use crate::library::copy::LibraryCopy;
use crate::library::model::{LibraryOptions, RunningApp, WriteChecks};
use crate::library::open::{self, guard};
use crate::library::share_check::{share_check, ShareProblem, ShareReason};
use crate::model::{Mode, StepOutcome};
use crate::path_map::{LibraryPathFor, PathMap};
use crate::sha256::sha256_hex;
use crate::version::EDIT_SCHEMA_VERSION;

/// Why the add stopped.
#[derive(Debug)]
enum Stop {
    Refused {
        reason: AddRefusalReason,
        message: String,
        ids: Vec<String>,
    },
    Failed {
        error: ErrorInfo,
        library_changed: bool,
    },
}

fn refuse(reason: AddRefusalReason, message: impl Into<String>) -> Stop {
    Stop::Refused {
        reason,
        message: message.into(),
        ids: Vec::new(),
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

fn fail_io(what: &str, e: &io::Error, library_changed: bool) -> Stop {
    let kind = if e.kind() == io::ErrorKind::NotFound {
        ErrorKind::NotFound
    } else {
        ErrorKind::Unreadable
    };
    fail(kind, format!("{what}: {e}"), library_changed)
}

/// The library-changed failure of a step after the import.
fn broken(message: impl Into<String>) -> Stop {
    fail(ErrorKind::Internal, message, true)
}

/// Adds the audio file at `local_path` to the library copy `master_db`: the
/// row through upstream's own import, the stored path from the optional map,
/// and (unless `analysis_files` is off) the analysis (BPM grid, key,
/// waveforms) as files in `<folder of master_db>/share` and as the row's
/// analysis columns. Read back through a fresh private copy before it
/// answers.
///
/// The target is a copy the caller owns, never the installed library; the
/// caller makes its `share` folder. With `options.access` read-only (the
/// default) the answer is `refused` (`read_only_mode`) before anything is
/// looked at. The write checks refuse a library whose folder holds the
/// database's sidecar files (`not_at_rest`) and any write while rekordbox,
/// its agent or rbxport runs on this machine (`app_running`), unless
/// `options.override_write_checks` is set; they run at step 2 and again
/// just before upstream's writer opens the copy. Every refusal is made
/// before the library's content changes. With the override, opening the
/// writer can fold an orphaned `-wal` into `master.db` or roll back a hot
/// `-journal` before a later refusal (`already_in_library` at step 7): the
/// file's bytes, not its content (`docs/library-edits.md`, *What a write
/// with the override risks*). See `docs/library-edits.md`.
#[must_use]
pub fn add_track(master_db: &Path, local_path: &Path, options: &AddTrackOptions) -> AddOutcome {
    if options.access == AccessMode::ReadOnly {
        return outcome(
            local_path,
            Err(refuse(AddRefusalReason::ReadOnlyMode, READ_ONLY_MESSAGE)),
        );
    }
    let installed = match open::detect_installed() {
        Ok(found) => found,
        Err(e) => return outcome(local_path, Err(fail_library(&e, false))),
    };
    add_with(master_db, local_path, options, &installed, &apps_running)
}

/// [`add_track`] past the access check, with the installed library's paths
/// and the process check given (a test names them without touching the
/// environment or the machine's processes).
///
/// Every upstream call is guarded at its step, so a panic there is `failed`
/// with what the step knows of the library. A panic anywhere else is caught
/// here too: `failed`, `internal`, and `library_changed: true`, since where
/// it happened is not known. Nothing unwinds out of `add_track`.
pub(crate) fn add_with(
    master_db: &Path,
    local_path: &Path,
    options: &AddTrackOptions,
    installed: &[PathBuf],
    apps: &dyn Fn() -> Vec<RunningApp>,
) -> AddOutcome {
    let checks = Checks {
        installed,
        apps,
        overriding: options.override_write_checks,
    };
    outcome(
        local_path,
        caught(|| run(master_db, local_path, options, &checks)),
    )
}

/// Runs an add; a panic that escaped every step's own guard is `failed`
/// (`internal`) with `library_changed: true`.
fn caught(add: impl FnOnce() -> Result<Added, Stop>) -> Result<Added, Stop> {
    guard("adding the track", add).unwrap_or_else(|e| Err(fail_library(&e, true)))
}

fn outcome(local_path: &Path, result: Result<Added, Stop>) -> AddOutcome {
    let local_path = local_path.to_string_lossy().into_owned();
    match result {
        Ok(added) => AddOutcome::Added(added),
        Err(Stop::Refused {
            reason,
            message,
            ids,
        }) => AddOutcome::Refused(AddRefusal {
            schema_version: EDIT_SCHEMA_VERSION,
            local_path,
            reason,
            message,
            ids,
        }),
        Err(Stop::Failed {
            error,
            library_changed,
        }) => AddOutcome::Failed(AddFailure {
            schema_version: EDIT_SCHEMA_VERSION,
            local_path,
            error,
            library_changed,
        }),
    }
}

/// The shared target guard and the write checks (steps 2 and 7), as an
/// add's refusal. Gives what the checks found.
fn guard_target(master_db: &Path, checks: &Checks<'_>) -> Result<WriteChecks, Stop> {
    target::check(master_db, checks).map_err(|r| {
        let reason = match r.problem {
            target::Problem::NotAtRest => AddRefusalReason::NotAtRest,
            target::Problem::Unsafe => AddRefusalReason::TargetUnsafe,
            target::Problem::AppRunning => AddRefusalReason::AppRunning,
            // The process check panicked: fail closed, nothing written.
            target::Problem::CheckFailed => {
                return fail(ErrorKind::Internal, r.message, false);
            }
        };
        refuse(reason, r.message)
    })
}

/// Step 2: the target is a plain copy (the shared guard and the write
/// checks), then the share guard (`share_check`: the share folder, and each
/// folder upstream writes through, the artwork's three-character folders
/// among them). Gives the share folder and what the checks found.
fn check_target(master_db: &Path, checks: &Checks<'_>) -> Result<(PathBuf, WriteChecks), Stop> {
    let found = guard_target(master_db, checks)?;
    let share = share_check(master_db).map_err(share_refusal)?;
    Ok((share, found))
}

/// The share guard's finding as an add's refusal (steps 2 and 7).
fn share_refusal(problem: ShareProblem) -> Stop {
    let reason = match problem.reason {
        ShareReason::ShareMissing => AddRefusalReason::ShareMissing,
        ShareReason::TargetUnsafe => AddRefusalReason::TargetUnsafe,
    };
    refuse(reason, problem.message)
}

/// The last name of a `/`-separated path.
fn file_name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Step 3: the stored path.
fn stored_path(local_path: &Path, map: Option<&PathMap>) -> Result<LibraryPathFor, Stop> {
    if !local_path.is_absolute() {
        return Err(refuse(
            AddRefusalReason::NotAbsolute,
            format!(
                "{} is not absolute: join the working directory first",
                local_path.display()
            ),
        ));
    }
    let Some(text) = local_path.to_str() else {
        return Err(refuse(
            AddRefusalReason::Unreadable,
            format!("{} is not UTF-8", local_path.display()),
        ));
    };
    // The library and the path map read `\` as a folder separator, so a name
    // holding one would be stored as another path than the file's.
    if !cfg!(windows) && text.contains('\\') {
        return Err(refuse(
            AddRefusalReason::Unreadable,
            format!(
                "{text} contains a backslash, which the library reads as a folder separator: \
                 it cannot be stored as given"
            ),
        ));
    }
    let empty = PathMap::default();
    let stored = map.unwrap_or(&empty).library_path_for(text);
    let local_name = file_name_of(&crate::path_map::normalize(text)).to_string();
    if file_name_of(&stored.path) != local_name {
        return Err(fail(
            ErrorKind::InvalidOptions,
            format!(
                "the path map turns the file name `{local_name}` into `{}`: a pair must map \
                 folders",
                file_name_of(&stored.path)
            ),
            false,
        ));
    }
    Ok(stored)
}

/// Step 4: the local file and its key tag.
fn check_local(local_path: &Path) -> Result<Option<Key>, Stop> {
    let shown = local_path.display();
    match fs::metadata(local_path) {
        Ok(meta) if meta.is_file() => {}
        Ok(_) => {
            return Err(refuse(
                AddRefusalReason::UnsupportedFormat,
                format!("{shown} is not a regular file"),
            ))
        }
        Err(e) => {
            return Err(refuse(
                AddRefusalReason::Unreadable,
                format!("{shown} cannot be read: {e}"),
            ))
        }
    }
    // The rule `is_importable` gives a head's file picker: one function, so
    // a file it offers is never refused here for its format.
    if !crate::library::is_importable(local_path) {
        return Err(refuse(
            AddRefusalReason::UnsupportedFormat,
            format!("{shown} is not a format rekordbox imports"),
        ));
    }
    let tags = crate::tags::read_tags(local_path).map_err(|e| match e {
        TagError::Unsupported(m) => refuse(AddRefusalReason::UnsupportedFormat, m),
        other => refuse(
            AddRefusalReason::Unreadable,
            format!("the tags of {shown} cannot be read: {other}"),
        ),
    })?;
    match tags.fields.key {
        None => Ok(None),
        Some(text) => match names::parse_key(&text) {
            Some((key, _)) => Ok(Some(key)),
            None => Err(refuse(
                AddRefusalReason::UnreadableTagKey,
                format!(
                    "the key tag `{text}` of {shown} is not a key (classic, Camelot or Open Key)"
                ),
            )),
        },
    }
}

/// What step 5 read from the library.
struct LibraryRead {
    keys: LibraryKeys,
    spelling: Option<super::model::SpellingNote>,
}

/// Step 5: the library, through a private copy.
fn read_library(
    master_db: &Path,
    passphrase: Option<&String>,
    stored: &str,
) -> Result<LibraryRead, Stop> {
    let options = LibraryOptions {
        passphrase: passphrase.cloned(),
        ..LibraryOptions::default()
    };
    let copy = LibraryCopy::open(master_db, &options).map_err(|e| match e {
        LibraryError::InstalledLibrary(m) => refuse(AddRefusalReason::TargetUnsafe, m),
        other => fail_library(&other, false),
    })?;
    let (base, current) = copy.stored_drives().map_err(|e| fail_library(&e, false))?;
    if let (Some(base), Some(current)) = (&base, &current) {
        if base != current {
            return Err(refuse(
                AddRefusalReason::DriveSubstitution,
                format!(
                    "the library uses drive substitution (BaseDBDrive `{base}`, CurrentDBDrive \
                     `{current}`): not supported"
                ),
            ));
        }
    }
    let rows = copy
        .live_folder_paths()
        .map_err(|e| fail_library(&e, false))?;
    let ids = names::duplicates(stored, &rows);
    if !ids.is_empty() {
        return Err(Stop::Refused {
            reason: AddRefusalReason::AlreadyInLibrary,
            message: format!(
                "`{stored}` is already in the library (ids {}), compared in normal form, NFC \
                 and ignoring case",
                ids.join(", ")
            ),
            ids,
        });
    }
    Ok(LibraryRead {
        keys: copy.key_rows().map_err(|e| fail_library(&e, false))?,
        spelling: names::spelling_note(stored, &rows),
    })
}

/// What step 6 gives for the files and the analysis columns.
struct Analysed {
    bpm: f64,
    bpm_x100: u32,
    beats: Vec<rbl_anlz::Beat>,
    waves: rbl_anlz::RekordboxWaves,
    length_sec: u32,
    /// The `djmdKey` name `set_analysis` is given, if any.
    key_name: Option<String>,
    /// The key found, in upstream's names, whether or not a row takes it.
    found_key: Option<AnalysedKey>,
    /// The table is empty: `ensure_detected_key` makes the row first.
    make_key_row: bool,
    /// Why the analysed key will not be on the track; worded at the end,
    /// against the key the track ends on.
    key_note: Option<PendingNote>,
}

/// A key note before the track's final key is known.
#[derive(Clone)]
struct PendingNote {
    reason: KeyNoteReason,
    /// The analysed key's classic name.
    detected: Option<String>,
    /// What the analysis found, in words.
    found: String,
}

impl PendingNote {
    /// The note, worded against `key`, the name of the track's key row as
    /// read back: never "no key" when the track has one (from its tag).
    fn worded(self, key: Option<&str>) -> KeyNote {
        let then = match key {
            Some(key) => format!(
                "the analysed key is not written; the track keeps the key its tag gave, {key}"
            ),
            None => "no key is written".to_string(),
        };
        KeyNote {
            reason: self.reason,
            detected: self.detected,
            message: format!("{}: {then}", self.found),
        }
    }
}

/// Step 6: the analysis, before anything is written.
fn analyse(
    local_path: &Path,
    options: &AddTrackOptions,
    keys: &LibraryKeys,
) -> Result<Analysed, Stop> {
    let done = analyze_for_files(local_path, &options.analyze).map_err(|e| Stop::Failed {
        error: e.info(),
        library_changed: false,
    })?;
    let analysis = done.analysis;
    let grid = match analysis.bpm {
        Some(StepOutcome::Ok(grid)) => grid,
        Some(StepOutcome::NotFound { reason }) => {
            return Err(fail(
                ErrorKind::Unsupported,
                format!("no beat grid: {reason}"),
                false,
            ))
        }
        Some(StepOutcome::Failed { message }) => {
            return Err(fail(
                ErrorKind::Internal,
                format!("the beat grid failed: {message}"),
                false,
            ))
        }
        None => {
            return Err(fail(
                ErrorKind::Internal,
                "the beat grid was not run",
                false,
            ))
        }
    };
    let beats: Vec<rbl_anlz::Beat> = grid
        .beats
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|b| rbl_anlz::Beat {
            beat_number: u16::from(b.number),
            tempo_x100: b.bpm_x100,
            time_ms: b.time_ms,
        })
        .collect();
    if beats.is_empty() {
        return Err(fail(
            ErrorKind::Unsupported,
            "no beat grid: the grid has no beats",
            false,
        ));
    }
    let Some(w) = done.waves else {
        let why = match analysis.waveform {
            Some(StepOutcome::Failed { message }) => message,
            _ => "not run".to_string(),
        };
        return Err(fail(
            ErrorKind::Internal,
            format!("the waveform failed: {why}"),
            false,
        ));
    };
    let waves = rbl_anlz::RekordboxWaves {
        pwav: w.pwav,
        pwv2: w.pwv2,
        pwvc: w.pwvc,
        pwv3: w.pwv3,
        pwv4: w.pwv4,
        pwv5: w.pwv5,
        pwv6: w.pwv6,
        pwv7: w.pwv7,
    };
    let found_key = upstream_names(analysis.key.as_ref());
    let (key_name, make_key_row, key_note) = analysed_key(analysis.key, keys)?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let length_sec = done.duration_secs.round().clamp(0.0, f64::from(u32::MAX)) as u32;
    Ok(Analysed {
        bpm: grid.bpm,
        bpm_x100: grid.bpm_x100,
        beats,
        waves,
        length_sec,
        key_name,
        found_key,
        make_key_row,
        key_note,
    })
}

/// The key the analysis found, in upstream's own names as the key step
/// carries them (`MusicalKey::name`, `MusicalKey::camelot`), whatever row
/// the library has for it; `None` when it found none.
fn upstream_names(outcome: Option<&StepOutcome<crate::model::KeyResult>>) -> Option<AnalysedKey> {
    match outcome {
        Some(StepOutcome::Ok(found)) => Some(AnalysedKey {
            classic: found.name.clone(),
            camelot: found.camelot.clone(),
        }),
        _ => None,
    }
}

/// The analysed key in the library's own terms: the name `set_analysis` is
/// given (a row with the same tonic and mode; the analysis's own name when
/// the table is empty), whether the row must be made first, and why no key
/// is written when none is.
fn analysed_key(
    outcome: Option<StepOutcome<crate::model::KeyResult>>,
    keys: &LibraryKeys,
) -> Result<(Option<String>, bool, Option<PendingNote>), Stop> {
    Ok(match outcome {
        Some(StepOutcome::Ok(found)) => {
            let key = Key {
                pitch: found.tonic % 12,
                minor: found.mode == Mode::Minor,
            };
            if keys.is_empty() {
                (Some(found.name), true, None)
            } else if let Some(row) = keys.row_for(key) {
                (Some(row.name.clone()), false, None)
            } else {
                let note = PendingNote {
                    reason: KeyNoteReason::NoMatchingRow,
                    found: format!(
                        "the analysis found {} ({}), and the library has no key row for it in \
                         any notation",
                        found.name, found.camelot
                    ),
                    detected: Some(found.name),
                };
                (None, false, Some(note))
            }
        }
        Some(StepOutcome::NotFound { reason }) => (
            None,
            false,
            Some(PendingNote {
                reason: KeyNoteReason::NotDetected,
                detected: None,
                found: format!("the analysis found no key ({reason})"),
            }),
        ),
        Some(StepOutcome::Failed { message }) => {
            return Err(fail(
                ErrorKind::Internal,
                format!("the key detection failed: {message}"),
                false,
            ))
        }
        None => return Err(fail(ErrorKind::Internal, "the key was not run", false)),
    })
}

/// One text value of the first row, or `None`.
fn first(rows: &[Vec<Option<String>>], at: usize) -> Option<String> {
    rows.first().and_then(|row| row.get(at).cloned().flatten())
}

/// Every `djmdKey` id, live or not: the snapshot of step 7.
fn key_ids(lib: &rbl_db::Library) -> Result<HashSet<String>, Stop> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ID AS TEXT) FROM djmdKey",
        (),
        1
    )
    .map_err(|e| fail_library(&e, false))?;
    Ok(found
        .into_iter()
        .filter_map(|row| row.into_iter().next().flatten())
        .collect())
}

/// The new row's `FileNameL` and `KeyID`, read by id.
fn imported_row(lib: &rbl_db::Library, id: &str) -> Result<(Option<String>, Option<String>), Stop> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(FileNameL AS TEXT), CAST(KeyID AS TEXT) FROM djmdContent \
         WHERE ID = ?1 AND rb_local_deleted = 0",
        [id],
        2
    )
    .map_err(|e| fail_library(&e, true))?;
    if found.len() != 1 {
        return Err(broken(format!(
            "the imported track {id} reads back as {} rows",
            found.len()
        )));
    }
    Ok((first(&found, 0), first(&found, 1).filter(|k| !k.is_empty())))
}

/// A `djmdKey` row's name by id.
fn key_name_of(lib: &rbl_db::Library, id: &str) -> Result<Option<String>, Stop> {
    let found = text_rows!(
        lib.connection(),
        "SELECT CAST(ScaleName AS TEXT) FROM djmdKey WHERE ID = ?1",
        [id],
        1
    )
    .map_err(|e| fail_library(&e, true))?;
    Ok(first(&found, 0))
}

/// A statement that must change exactly one row.
fn one_row(what: &str, changed: Result<usize, impl std::fmt::Display>) -> Result<(), Stop> {
    match changed {
        Ok(1) => Ok(()),
        Ok(n) => Err(broken(format!("{what} changed {n} rows, not one"))),
        Err(e) => Err(broken(format!("{what}: {e}"))),
    }
}

/// Step 9, inside the transaction: the stored path and the tag key's row.
/// Gives whether `FolderPath` was rewritten.
///
/// The tag's key: a live row that held the same key before the import, in
/// any notation, is the track's (the one named in the library's notation
/// first, then the one most tracks use); the row the import made for the
/// tag, if it made one, is then deleted. Only when the library held the key
/// in no notation is the import's row kept, named in the library's
/// notation: a row is made only for a key the library is missing.
fn fix_row(
    lib: &rbl_db::Library,
    id: &str,
    stored: &str,
    tag_key: Option<(Key, String)>,
    keys: &LibraryKeys,
    known_keys: &HashSet<String>,
) -> Result<bool, Stop> {
    let read_back = guard("reading the imported path back", || lib.stored_path(id))
        .map_err(|e| fail_library(&e, true))?
        .map_err(|e| fail_db("reading the imported path back", &e, true))?
        .ok_or_else(|| broken(format!("the imported track {id} is not there")))?
        .folder_path;
    let rewritten = read_back != stored;
    if rewritten {
        let changed = lib.connection().execute(
            "UPDATE djmdContent SET FolderPath = ?1 \
             WHERE ID = ?2 AND FolderPath = ?3 AND rb_local_deleted = 0",
            (stored, id, read_back.as_str()),
        );
        one_row("storing the mapped path", changed)?;
    }
    let Some((key, wanted)) = tag_key else {
        return Ok(rewritten);
    };
    let (_, imported_key) = imported_row(lib, id)?;
    let Some(k) = imported_key else {
        return Ok(rewritten);
    };
    let made_by_import = !known_keys.contains(&k);
    match keys.row_holding(key) {
        // The track is on the library's own row of the key already.
        Some(row) if row.id == k => {}
        Some(row) => {
            if key_name_of(lib, &row.id)?.is_none() {
                return Err(broken(format!("the key row {} is not there", row.id)));
            }
            let changed = lib.connection().execute(
                "UPDATE djmdContent SET KeyID = ?1 \
                 WHERE ID = ?2 AND KeyID = ?3 AND rb_local_deleted = 0",
                (row.id.as_str(), id, k.as_str()),
            );
            one_row("pointing the track at the library's key row", changed)?;
            if made_by_import {
                let changed = lib.connection().execute(
                    "DELETE FROM djmdKey WHERE ID = ?1 \
                     AND NOT EXISTS (SELECT 1 FROM djmdContent WHERE KeyID = ?1)",
                    [k.as_str()],
                );
                one_row("removing the key row the import made", changed)?;
            }
        }
        // The library held the key in no notation: the import's row is the
        // new one, named in the library's notation.
        None if made_by_import => {
            let k_name = key_name_of(lib, &k)?.unwrap_or_default();
            if k_name != wanted {
                let changed = lib.connection().execute(
                    "UPDATE djmdKey SET ScaleName = ?1 WHERE ID = ?2 AND ScaleName = ?3",
                    (wanted.as_str(), k.as_str(), k_name.as_str()),
                );
                one_row("naming the new key row in the library's notation", changed)?;
            }
        }
        // A row the import found holds the tag's key by its name, so it is
        // in the snapshot: not reached.
        None => {}
    }
    Ok(rewritten)
}

/// The analysis files of step 10, authored and parsed back.
struct Authored {
    relative: String,
    ppth: String,
    files: [(&'static str, Vec<u8>, Vec<String>); 3],
}

/// Step 10, before any file is written: where the files go, their bytes,
/// and each parsed back.
fn author(
    writer: &rbl_db::write::Writer,
    share: &Path,
    id: &str,
    stored: &str,
    analysed: &Analysed,
) -> Result<(Authored, PathBuf), Stop> {
    let relative = guard("finding the analysis path", || {
        writer.analysis_data_path_for(id)
    })
    .map_err(|e| fail_library(&e, true))?
    .map_err(|e| fail_db("finding the analysis path", &e, true))?;
    let dat = summary::under_share(share, &relative).map_err(|e| fail_library(&e, true))?;
    let ppth = rbl_anlz::share_tree_ppth(stored);
    let files = guard("authoring the analysis files", || {
        rbl_anlz::author_with_rekordbox_waves(
            &ppth,
            &analysed.beats,
            &analysed.waves,
            rbl_anlz::Existing::default(),
        )
    })
    .map_err(|e| fail_library(&e, true))?;
    let mut out: Vec<(&'static str, Vec<u8>, Vec<String>)> = Vec::with_capacity(3);
    for (extension, bytes) in [
        ("DAT", files.dat),
        ("EXT", files.ext),
        ("2EX", files.two_ex),
    ] {
        let parsed = summary::parse(&bytes, extension).map_err(|e| fail_library(&e, true))?;
        if parsed.path().as_deref() != Some(ppth.as_str()) {
            return Err(broken(format!(
                "the authored .{extension} names another file"
            )));
        }
        let sections = parsed
            .sections
            .iter()
            .map(|s| String::from_utf8_lossy(&s.tag.0).into_owned())
            .collect();
        out.push((extension, bytes, sections));
    }
    let Ok(files) = <[_; 3]>::try_from(out) else {
        return Err(broken("three analysis files were not authored"));
    };
    Ok((
        Authored {
            relative,
            ppth,
            files,
        },
        dat,
    ))
}

/// Step 10: the files on disk, then the key row an empty table needs, then
/// the analysis columns.
fn write_analysis(
    writer: &mut rbl_db::write::Writer,
    share: &Path,
    id: &str,
    authored: &Authored,
    dat: &Path,
    analysed: &Analysed,
) -> Result<(), Stop> {
    let folder = dat
        .parent()
        .ok_or_else(|| broken("the analysis path has no folder"))?;
    match fs::symlink_metadata(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Ok(_) => {
            return Err(broken(format!(
                "the analysis folder {} is already there",
                folder.display()
            )))
        }
        Err(e) => return Err(fail_io("checking the analysis folder", &e, true)),
    }
    anlz_write::make_folder(share, folder)
        .map_err(|e| fail_io("making the analysis folder", &e, true))?;
    for (extension, bytes, _) in &authored.files {
        let path = rbl_anlz::sibling(dat, extension);
        anlz_write::write_new(&path, bytes)
            .map_err(|e| fail_io(&format!("writing the .{extension}"), &e, true))?;
    }
    if analysed.make_key_row {
        if let Some(name) = &analysed.key_name {
            guard("making the analysed key's row", || {
                writer.ensure_detected_key(name)
            })
            .map_err(|e| fail_library(&e, true))?
            .map_err(|e| fail_db("making the analysed key's row", &e, true))?;
        }
    }
    let registration = rbl_db::write::AnalysisWrite {
        bpm_x100: analysed.bpm_x100,
        key: analysed.key_name.as_deref(),
        analysis_path: &authored.relative,
        length_sec: Some(analysed.length_sec),
    };
    let changed = guard("registering the analysis", || {
        writer.set_analysis(id, &registration)
    })
    .map_err(|e| fail_library(&e, true))?
    .map_err(|e| fail_db("registering the analysis", &e, true))?;
    if changed.rows != 1 {
        return Err(broken(format!(
            "registering the analysis changed {} rows, not one",
            changed.rows
        )));
    }
    Ok(())
}

/// The step-7 guard: upstream computes the drive substitution from where
/// the copy sits on this machine (`Library::drive_mapping`), and an import
/// would store the path through it. Any mapping is refused, so the stored
/// path never goes through one.
fn no_computed_mapping(mapping: Option<rbl_db::DriveMapping>) -> Result<(), Stop> {
    match mapping {
        None => Ok(()),
        Some(mapping) => Err(refuse(
            AddRefusalReason::DriveSubstitution,
            format!(
                "where this copy sits, upstream computes a drive substitution ({mapping:?}): \
                 not supported"
            ),
        )),
    }
}

/// What steps 7 to 10 give: the new id, whether `FolderPath` was
/// rewritten, the authored files, and what the second write check found.
struct Wrote {
    id: String,
    rewritten: bool,
    authored: Option<Authored>,
    found: WriteChecks,
}

/// Steps 7 to 10: everything that writes, after the write checks run again.
#[allow(clippy::too_many_arguments)]
fn write(
    master_db: &Path,
    share: &Path,
    local_path: &Path,
    stored: &str,
    passphrase: Option<&String>,
    tag_key: Option<(Key, String)>,
    keys: &LibraryKeys,
    analysed: Option<&Analysed>,
    checks: &Checks<'_>,
) -> Result<Wrote, Stop> {
    // Step 7.
    let passphrase = match passphrase {
        Some(p) => p.clone(),
        None => guard("deriving the passphrase", || {
            rbl_db::key::derive_password(rbl_db::key::REKORDBOX_DP)
        })
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db("deriving the library passphrase", &e, false))?,
    };
    let location = rbl_db::LibraryLocation {
        master_db: master_db.to_path_buf(),
        share_root: share.to_path_buf(),
        passphrase,
        // A copy the caller owns: refused above when it is the installed one.
        is_real_install: false,
    };
    // Never made: automatic backups are off before the first write (the
    // working copy is the backup).
    let backups = folder_of(master_db).join("rbx-sdk-backups-off");
    // The write checks again, by the same rules, just before the writer
    // opens: the analysis since step 2 can take seconds, and a program can
    // open the library or start in that time (as upstream checks before
    // every transaction).
    let found = guard_target(master_db, checks)?;
    // The share guard again too: a link made in the share during the
    // analysis would take the import's cover, and the read-back does not
    // look where the cover was filed.
    let again = share_check(master_db).map_err(share_refusal)?;
    if again != share {
        return Err(fail(
            ErrorKind::Internal,
            format!(
                "the share folder is {} at step 7, not {} as at step 2",
                again.display(),
                share.display()
            ),
            false,
        ));
    }
    let mut writer = guard("opening the library copy for writing", || {
        rbl_db::write::Writer::open(location, backups)
    })
    .map_err(|e| fail_library(&e, false))?
    .map_err(|e| fail_db("opening the library copy for writing", &e, false))?;
    writer.disable_automatic_backups();
    no_computed_mapping(
        guard("reading the drive mapping", || {
            writer.library().drive_mapping()
        })
        .map_err(|e| fail_library(&e, false))?,
    )?;
    for path in [Path::new(stored), local_path] {
        if let Some(existing) = guard("looking the path up", || writer.track_id_at(path))
            .map_err(|e| fail_library(&e, false))?
            .map_err(|e| fail_db("looking the path up", &e, false))?
        {
            return Err(Stop::Refused {
                reason: AddRefusalReason::AlreadyInLibrary,
                message: format!(
                    "`{}` is already in the library (id {existing})",
                    path.display()
                ),
                ids: vec![existing],
            });
        }
    }
    let known_keys = key_ids(writer.library())?;

    // Step 8. From here on the library may have changed.
    let id = guard("importing the file", || writer.import_file(local_path))
        .map_err(|e| fail_library(&e, true))?
        .map_err(|e| fail_db("importing the file", &e, true))?;

    // Step 9, in one transaction.
    writer
        .library()
        .connection()
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(|e| broken(format!("starting the transaction: {e}")))?;
    match fix_row(writer.library(), &id, stored, tag_key, keys, &known_keys) {
        Ok(rewritten) => {
            writer
                .library()
                .connection()
                .execute_batch("COMMIT")
                .map_err(|e| broken(format!("committing the stored path: {e}")))?;
            // Step 10.
            let authored = match analysed {
                Some(analysed) => {
                    let (authored, dat) = author(&writer, share, &id, stored, analysed)?;
                    write_analysis(&mut writer, share, &id, &authored, &dat, analysed)?;
                    Some(authored)
                }
                None => None,
            };
            drop(writer);
            Ok(Wrote {
                id,
                rewritten,
                authored,
                found,
            })
        }
        Err(stop) => {
            let _ = writer.library().connection().execute_batch("ROLLBACK");
            Err(stop)
        }
    }
}

/// What step 11 read back: the row, its length, the files, and the
/// database's sidecar files the listing found (only ever with the
/// override).
struct ReadBack {
    row: super::model::RowSnapshot,
    length_sec: u32,
    files: Vec<WrittenFile>,
    left: Vec<String>,
}

/// Step 11: the read-back, through a fresh private copy. Its listing first:
/// without the override, a sidecar file of the database is a failure (the
/// writer must leave none); with it, the sidecar files are recorded, since
/// a program that holds the file keeps its own after the writer closes.
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn read_back(
    master_db: &Path,
    share: &Path,
    passphrase: Option<&String>,
    id: &str,
    stored: &str,
    authored: Option<&Authored>,
    analysed: Option<&Analysed>,
    override_checks: bool,
) -> Result<ReadBack, Stop> {
    let left =
        sidecar_names(master_db).map_err(|e| fail_io("listing the library's folder", &e, true))?;
    if !left.is_empty() && !override_checks {
        return Err(broken(format!(
            "after the add the library's folder holds {}",
            left.join(", ")
        )));
    }
    let options = LibraryOptions {
        passphrase: passphrase.cloned(),
        ..LibraryOptions::default()
    };
    let copy = LibraryCopy::open(master_db, &options).map_err(|e| fail_library(&e, true))?;
    let check = copy.quick_check().map_err(|e| fail_library(&e, true))?;
    if check != ["ok"] {
        return Err(broken(format!(
            "the library fails quick_check: {}",
            check.join("; ")
        )));
    }
    let details = copy.track(id).map_err(|e| fail_library(&e, true))?;
    let row = copy.row_snapshot(id).map_err(|e| fail_library(&e, true))?;
    let mismatch = |what: &str| broken(format!("the read-back of {id} has {what}"));
    if row.folder_path.as_deref() != Some(stored) {
        return Err(mismatch("another FolderPath"));
    }
    if row.file_name_l.as_deref() != Some(file_name_of(stored)) {
        return Err(mismatch("another FileNameL"));
    }
    let mut written = Vec::new();
    match (authored, analysed) {
        (Some(authored), Some(analysed)) => {
            if row.analysed != Some(rbl_db::write::ANALYSED_FULL) {
                return Err(mismatch("another Analysed"));
            }
            if row.analysis_data_path.as_deref() != Some(authored.relative.as_str()) {
                return Err(mismatch("another AnalysisDataPath"));
            }
            if analysed.key_name.is_some() && row.key_name != analysed.key_name {
                return Err(mismatch("another key"));
            }
            let summary = summary::summarize_analysis(share, &authored.relative)
                .map_err(|e| fail_library(&e, true))?;
            for (file, (extension, bytes, sections)) in summary.files.iter().zip(&authored.files) {
                if !file.present
                    || &file.sections != sections
                    || file.ppth.as_deref() != Some(authored.ppth.as_str())
                {
                    return Err(mismatch(&format!("a different .{extension}")));
                }
                let dat = summary::under_share(share, &authored.relative)
                    .map_err(|e| fail_library(&e, true))?;
                let on_disk = fs::read(rbl_anlz::sibling(&dat, extension))
                    .map_err(|e| fail_io("reading a written file back", &e, true))?;
                let sha256 = sha256_hex(&on_disk);
                if sha256 != sha256_hex(bytes) {
                    return Err(mismatch(&format!("a .{extension} with other bytes")));
                }
                written.push(WrittenFile {
                    path: file.path.clone(),
                    size: on_disk.len() as u64,
                    sha256,
                });
            }
            if summary.beats != u32::try_from(analysed.beats.len()).ok() {
                return Err(mismatch("another beat count"));
            }
        }
        _ => {
            if row.analysed.is_some_and(|a| a != 0) || row.analysis_data_path.is_some() {
                return Err(mismatch("analysis on the row alone"));
            }
        }
    }
    Ok(ReadBack {
        row,
        length_sec: details.summary.duration_sec,
        files: written,
        left,
    })
}

/// The whole add, steps 2 to 12.
fn run(
    master_db: &Path,
    local_path: &Path,
    options: &AddTrackOptions,
    checks: &Checks<'_>,
) -> Result<Added, Stop> {
    let (share, mut found) = check_target(master_db, checks)?;
    let stored = stored_path(local_path, options.path_map.as_ref())?;
    let tag_key = check_local(local_path)?;
    let library = read_library(master_db, options.passphrase.as_ref(), &stored.path)?;
    let analysed = if options.analysis_files {
        Some(analyse(local_path, options, &library.keys)?)
    } else {
        None
    };
    let tag_key = tag_key.map(|key| (key, library.keys.name_for(key)));
    let Wrote {
        id,
        rewritten: path_rewritten,
        authored,
        found: again,
    } = write(
        master_db,
        &share,
        local_path,
        &stored.path,
        options.passphrase.as_ref(),
        tag_key,
        &library.keys,
        analysed.as_ref(),
        checks,
    )?;
    found.merge(again);
    let ReadBack {
        row,
        length_sec,
        files,
        left,
    } = read_back(
        master_db,
        &share,
        options.passphrase.as_ref(),
        &id,
        &stored.path,
        authored.as_ref(),
        analysed.as_ref(),
        checks.overriding,
    )?;
    found.merge(WriteChecks {
        sidecars: left,
        ..WriteChecks::default()
    });
    let pair = stored.pair_index.and_then(|index| {
        let map = options.path_map.as_ref()?;
        let (from, to) = map.pairs().nth(index)?;
        Some(PairUsed {
            index,
            from: from.to_string(),
            to: to.to_string(),
        })
    });
    Ok(Added {
        schema_version: EDIT_SCHEMA_VERSION,
        local_path: local_path.to_string_lossy().into_owned(),
        stored_path: stored.path,
        pair,
        path_rewritten,
        id,
        uuid: row.uuid.unwrap_or_default(),
        row_only: analysed.is_none(),
        analysis_path: authored.map(|a| a.relative),
        files,
        bpm: analysed.as_ref().map(|a| a.bpm),
        bpm_x100: analysed.as_ref().map(|a| a.bpm_x100),
        analysed_key: analysed.as_ref().and_then(|a| a.found_key.clone()),
        key_note: analysed
            .as_ref()
            .and_then(|a| a.key_note.clone())
            .map(|note| note.worded(row.key_name.as_deref())),
        key: row.key_name,
        spelling_note: library.spelling,
        length_sec,
        beats: analysed
            .as_ref()
            .map(|a| u32::try_from(a.beats.len()).unwrap_or(u32::MAX)),
        first_beat_ms: analysed
            .as_ref()
            .and_then(|a| a.beats.first())
            .map(|b| b.time_ms),
        artwork_path: row.image_path.filter(|p| !p.is_empty()),
        overridden_checks: target::overridden(found, checks.overriding),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    use crate::testing::{
        click_track, fixture_library, write_wav_16, LibrarySpec, FIXTURE_PASSPHRASE,
    };

    fn none() -> Vec<RunningApp> {
        Vec::new()
    }

    /// A panic that escapes a step is an outcome, never an unwind.
    #[test]
    fn a_panic_is_a_failure_that_says_the_library_may_have_changed() {
        let result = caught(|| std::panic::panic_any("boom in upstream"));
        let AddOutcome::Failed(f) = outcome(Path::new("/music/a.wav"), result) else {
            panic!("not a failure");
        };
        assert_eq!(f.error.kind, ErrorKind::Internal);
        assert!(
            f.error.message.contains("boom in upstream"),
            "{}",
            f.error.message
        );
        assert!(f.library_changed);
    }

    /// `analysed_key` passes the key step's names through when it found a
    /// key, and is `None` when it found none, failed or did not run. (Whole
    /// adds, against upstream's own names: `tests/edit_names.rs`.)
    #[test]
    fn the_analysed_key_is_there_only_when_a_key_was_found() {
        let found = StepOutcome::Ok(crate::model::KeyResult {
            name: "Dbm".into(),
            tonic: 1,
            mode: Mode::Minor,
            camelot: "12A".into(),
        });
        assert_eq!(
            upstream_names(Some(&found)),
            Some(AnalysedKey {
                classic: "Dbm".into(),
                camelot: "12A".into(),
            })
        );
        let not_found = StepOutcome::NotFound {
            reason: "too short or no pitch content".into(),
        };
        let failed = StepOutcome::Failed {
            message: "boom".into(),
        };
        assert_eq!(upstream_names(Some(&not_found)), None);
        assert_eq!(upstream_names(Some(&failed)), None);
        assert_eq!(upstream_names(None), None);
    }

    #[test]
    fn the_step_7_guard_refuses_any_computed_mapping() {
        assert!(no_computed_mapping(None).is_ok());
        let mapping = rbl_db::DriveMapping::new("/Volumes/Music/", "/Volumes/Music 1/");
        assert!(mapping.is_some());
        match no_computed_mapping(mapping) {
            Err(Stop::Refused {
                reason, message, ..
            }) => {
                assert_eq!(reason, AddRefusalReason::DriveSubstitution);
                assert!(message.contains("Music 1"), "{message}");
            }
            _ => panic!("not refused"),
        }
    }

    /// The installed library is refused at step 2; a copy of the same
    /// bytes elsewhere is not.
    #[test]
    fn the_installed_library_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let live = dir.path().join("live");
        fs::create_dir(&live).unwrap();
        let master = fixture_library(&live, &LibrarySpec::default()).unwrap();
        let audio = dir.path().join("a.wav");
        write_wav_16(&audio, 44_100, 1, &click_track(120.0, 8.0, 44_100)).unwrap();
        let options = AddTrackOptions {
            access: AccessMode::ReadWrite,
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            analysis_files: false,
            ..AddTrackOptions::default()
        };
        let before = fs::read(&master).unwrap();
        for given in [master.clone(), live.join(".").join("master.db")] {
            match add_with(
                &given,
                &audio,
                &options,
                std::slice::from_ref(&master),
                &none,
            ) {
                AddOutcome::Refused(r) => {
                    assert_eq!(r.reason, AddRefusalReason::TargetUnsafe, "{}", r.message);
                    assert!(r.message.contains("installed library"), "{}", r.message);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(fs::read(&master).unwrap(), before);
        // A copy in a folder of its own is not the installed library.
        let copy_dir = dir.path().join("copy");
        fs::create_dir_all(copy_dir.join("share")).unwrap();
        let copy = copy_dir.join("master.db");
        fs::write(&copy, &before).unwrap();
        match add_with(
            &copy,
            &audio,
            &options,
            std::slice::from_ref(&master),
            &none,
        ) {
            AddOutcome::Added(a) => assert!(a.row_only),
            other => panic!("{other:?}"),
        }
        assert_eq!(fs::read(&master).unwrap(), before);
    }

    /// A fixture library in a folder of its own with its share folder, and
    /// a short WAV beside it.
    fn add_fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("library");
        fs::create_dir_all(folder.join("share")).unwrap();
        let master = fixture_library(&folder, &LibrarySpec::default()).unwrap();
        let audio = dir.path().join("a.wav");
        write_wav_16(&audio, 44_100, 1, &click_track(120.0, 8.0, 44_100)).unwrap();
        (dir, master, audio)
    }

    /// The share guard runs again at step 7, after the write checks: a
    /// link that appears among `Artwork`'s three-character folders after
    /// step 2 (here, while step 7's process check is asked, so after the
    /// first share check and before the second) is refused
    /// `target_unsafe`, with nothing written and the link's target empty.
    /// For `USBANLZ` likewise.
    #[test]
    fn the_second_check_catches_a_link_made_during_the_analysis() {
        for folder in ["PIONEER/Artwork", "PIONEER/USBANLZ"] {
            let (dir, master, audio) = add_fixture();
            let share = master.with_file_name("share");
            let outside = dir.path().join("outside");
            fs::create_dir(&outside).unwrap();
            fs::create_dir_all(share.join(folder)).unwrap();
            let link = share.join(folder).join("3f2");
            let options = AddTrackOptions {
                access: AccessMode::ReadWrite,
                passphrase: Some(FIXTURE_PASSPHRASE.into()),
                analysis_files: false,
                ..AddTrackOptions::default()
            };
            let bytes = fs::read(&master).unwrap();
            let asked = Cell::new(0);
            let links_later = || {
                asked.set(asked.get() + 1);
                if asked.get() == 2 {
                    std::os::unix::fs::symlink(&outside, &link).unwrap();
                }
                Vec::new()
            };
            match add_with(&master, &audio, &options, &[], &links_later) {
                AddOutcome::Refused(r) => {
                    assert_eq!(r.reason, AddRefusalReason::TargetUnsafe, "{}", r.message);
                    assert!(
                        r.message
                            .starts_with(&format!("{} is not a plain folder", link.display())),
                        "{}",
                        r.message
                    );
                }
                other => panic!("{folder}: {other:?}"),
            }
            assert_eq!(asked.get(), 2, "{folder}: refused at the second check");
            assert_eq!(
                fs::read(&master).unwrap(),
                bytes,
                "{folder}: nothing written"
            );
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{folder}");
        }
    }

    /// The write checks run again just before upstream's writer opens the
    /// copy: a sidecar file, or a program, that comes after the first check
    /// (here, during it: the process check is asked after the listing) is
    /// refused at the second, with nothing written. The process check runs
    /// once per check.
    #[test]
    fn the_second_check_catches_what_came_after_the_first() {
        let (_dir, master, audio) = add_fixture();
        let wal = master.with_file_name("master.db-wal");
        let options = AddTrackOptions {
            access: AccessMode::ReadWrite,
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            analysis_files: false,
            ..AddTrackOptions::default()
        };
        let bytes = fs::read(&master).unwrap();
        let modified = fs::metadata(&master).unwrap().modified().unwrap();

        // A sidecar file that appears after the first listing.
        let asked = Cell::new(0);
        let makes_a_sidecar = || {
            asked.set(asked.get() + 1);
            if asked.get() == 1 {
                fs::write(&wal, b"").unwrap();
            }
            Vec::new()
        };
        match add_with(&master, &audio, &options, &[], &makes_a_sidecar) {
            AddOutcome::Refused(r) => {
                assert_eq!(r.reason, AddRefusalReason::NotAtRest, "{}", r.message);
                assert!(r.message.contains("master.db-wal"), "{}", r.message);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(asked.get(), 1, "the second check refused at its listing");
        fs::remove_file(&wal).unwrap();

        // A program that starts after the first check.
        let asked = Cell::new(0);
        let starts_later = || {
            asked.set(asked.get() + 1);
            if asked.get() == 1 {
                Vec::new()
            } else {
                vec![RunningApp::Rbxport]
            }
        };
        match add_with(&master, &audio, &options, &[], &starts_later) {
            AddOutcome::Refused(r) => {
                assert_eq!(r.reason, AddRefusalReason::AppRunning, "{}", r.message);
                assert!(r.message.starts_with("rbxport is running"), "{}", r.message);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(asked.get(), 2);
        assert_eq!(fs::read(&master).unwrap(), bytes, "nothing written");
        assert_eq!(fs::metadata(&master).unwrap().modified().unwrap(), modified);
        let names: Vec<_> = fs::read_dir(master.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 2, "master.db and share only: {names:?}");

        // With the override, the second check's finding is recorded.
        asked.set(0);
        let overridden = AddTrackOptions {
            override_write_checks: true,
            ..options
        };
        let added = match add_with(&master, &audio, &overridden, &[], &starts_later) {
            AddOutcome::Added(a) => a,
            other => panic!("{other:?}"),
        };
        // The holders were looked for at the second check (nothing holds
        // the copy).
        let holders = cfg!(any(target_os = "linux", target_os = "macos")).then(Vec::new);
        assert_eq!(
            added.overridden_checks,
            Some(WriteChecks {
                apps_running: vec![RunningApp::Rbxport],
                holders,
                ..WriteChecks::default()
            })
        );
        assert_eq!(asked.get(), 2);
    }

    /// A process check that panics fails the add closed, at either check,
    /// with or without the override: `failed`, `internal`,
    /// `library_changed: false`, nothing written.
    #[test]
    fn a_panicking_process_check_fails_closed() {
        let (_dir, master, audio) = add_fixture();
        let bytes = fs::read(&master).unwrap();
        for overriding in [false, true] {
            for panics_at in [1, 2] {
                let asked = Cell::new(0);
                let panics = || -> Vec<RunningApp> {
                    asked.set(asked.get() + 1);
                    if asked.get() == panics_at {
                        std::panic::panic_any("boom in the process list");
                    }
                    Vec::new()
                };
                let options = AddTrackOptions {
                    access: AccessMode::ReadWrite,
                    passphrase: Some(FIXTURE_PASSPHRASE.into()),
                    analysis_files: false,
                    override_write_checks: overriding,
                    ..AddTrackOptions::default()
                };
                match add_with(&master, &audio, &options, &[], &panics) {
                    AddOutcome::Failed(f) => {
                        assert_eq!(f.error.kind, ErrorKind::Internal);
                        assert!(f.error.message.contains("boom"), "{}", f.error.message);
                        assert!(!f.library_changed);
                    }
                    other => panic!("{other:?}"),
                }
                assert_eq!(asked.get(), panics_at);
            }
        }
        assert_eq!(fs::read(&master).unwrap(), bytes, "nothing written");
    }

    /// The read-back's listing (step 11): a sidecar file of the database
    /// after the add fails it without the override (`failed`, `internal`,
    /// `library_changed: true`), and is recorded with it.
    #[test]
    fn the_read_back_lists_the_sidecar_files_left() {
        let (_dir, master, audio) = add_fixture();
        let options = AddTrackOptions {
            access: AccessMode::ReadWrite,
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            analysis_files: false,
            ..AddTrackOptions::default()
        };
        let added = match add_with(&master, &audio, &options, &[], &none) {
            AddOutcome::Added(a) => a,
            other => panic!("{other:?}"),
        };
        let share = master.with_file_name("share");
        let passphrase = options.passphrase.as_ref();
        let read = |overriding| {
            read_back(
                &master,
                &share,
                passphrase,
                &added.id,
                &added.stored_path,
                None,
                None,
                overriding,
            )
        };
        assert_eq!(read(false).unwrap().left, Vec::<String>::new());
        let journal = master.with_file_name("master.db-journal");
        fs::write(&journal, b"").unwrap();
        let Err(Stop::Failed {
            error,
            library_changed,
        }) = read(false)
        else {
            panic!("not a failure");
        };
        assert!(library_changed);
        assert_eq!(error.kind, ErrorKind::Internal);
        assert!(
            error
                .message
                .contains("after the add the library's folder holds master.db-journal"),
            "{}",
            error.message
        );
        let Ok(back) = read(true) else {
            panic!("the override's read-back failed");
        };
        assert_eq!(back.left, ["master.db-journal"]);
    }
}
