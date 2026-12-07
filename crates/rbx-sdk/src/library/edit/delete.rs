//! `delete_tracks` (feature `write`): rekordbox's Remove from Collection on a
//! library copy, through upstream's own removal, read back.
//!
//! The steps are `docs/library-edits.md` (*Deleting tracks*), numbered as
//! there. The library does not change before step 7, and every refusal is
//! made before it; from step 7 on a failure is `failed` with
//! `library_changed: true`.
//!
//! The one write is upstream's `Writer::delete_tracks`, given the live
//! tracks only: in one transaction it sets each track's `rb_local_deleted`,
//! tombstones every live playlist entry of it and renumbers each playlist it
//! was in. It refuses nothing it is given (an id that is not a live track
//! is passed over), so no refusal of upstream's is told apart here: any
//! error from it is a failure. The SDK writes no SQL of its own.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};

use rbl_db::write::Writer;

use super::model::{
    DeleteFailure, DeleteOutcome, DeleteRefusal, DeleteRefusalReason, DeleteTracksOptions, Deleted,
    DeletedTrack,
};
use super::read::{self, PlaylistEntry, TableMark};
use super::target::{self, folder_of, sidecar_names, Checks, READ_ONLY_MESSAGE};
use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::library::apps::apps_running;
use crate::library::copy::LibraryCopy;
use crate::library::model::{LibraryOptions, PlaylistNode, PlaylistRef, RunningApp, WriteChecks};
use crate::library::open::{self, guard};
use crate::library::tracks::local_path_of;
use crate::version::EDIT_SCHEMA_VERSION;

/// Why the delete stopped.
#[derive(Debug)]
enum Stop {
    Refused {
        reason: DeleteRefusalReason,
        message: String,
    },
    Failed {
        error: ErrorInfo,
        library_changed: bool,
    },
}

fn refuse(reason: DeleteRefusalReason, message: impl Into<String>) -> Stop {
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

/// Step 2's failure: nothing to delete.
fn no_ids() -> Stop {
    fail(
        ErrorKind::InvalidOptions,
        "no ids: give at least one track to delete",
        false,
    )
}

/// Removes the tracks `ids` from the collection of the library copy
/// `master_db` (rekordbox's Remove from Collection), through upstream's
/// own removal, and reads the copy back through a fresh private copy
/// before it answers.
///
/// Every live track given goes in one transaction: out of the collection
/// and out of every playlist it was in, each of those playlists numbered
/// 1 to n again. An id that is not a live track is passed over, as upstream
/// passes it over, and named in `not_found`. The audio, analysis and
/// artwork files and the track's rows in every other table that names it
/// (for example its cues, plays in histories, Tag List and My Tag entries)
/// stay, as upstream leaves them. There is no Undo: the way back is the
/// copy the caller keeps.
///
/// The target is a copy the caller owns, never the installed library. With
/// `options.access` read-only (the default) the answer is `refused`
/// (`read_only_mode`) before anything is looked at. The write checks refuse
/// a library whose folder holds the database's sidecar files
/// (`not_at_rest`) and any write while rekordbox, its agent or rbxport runs
/// on this machine (`app_running`), unless `options.override_write_checks`
/// is set. See `docs/library-edits.md`, *Deleting tracks*.
#[must_use]
pub fn delete_tracks(
    master_db: &Path,
    ids: &[String],
    options: &DeleteTracksOptions,
) -> DeleteOutcome {
    if options.access == AccessMode::ReadOnly {
        return outcome(
            ids,
            Err(refuse(DeleteRefusalReason::ReadOnlyMode, READ_ONLY_MESSAGE)),
        );
    }
    if ids.is_empty() {
        return outcome(ids, Err(no_ids()));
    }
    let installed = match open::detect_installed() {
        Ok(found) => found,
        Err(e) => return outcome(ids, Err(fail_library(&e, false))),
    };
    delete_with(master_db, ids, options, &installed, &apps_running)
}

/// [`delete_tracks`] past the access check, with the installed library's
/// paths and the process check given (a test names them without touching
/// the environment or the machine's processes).
///
/// Every upstream call is guarded at its step, so a panic there is `failed`
/// with what the step knows of the library. A panic anywhere else is caught
/// here too: `failed`, `internal`, and `library_changed: true`, since where
/// it happened is not known. Nothing unwinds out of `delete_tracks`.
pub(crate) fn delete_with(
    master_db: &Path,
    ids: &[String],
    options: &DeleteTracksOptions,
    installed: &[PathBuf],
    apps: &dyn Fn() -> Vec<RunningApp>,
) -> DeleteOutcome {
    let checks = Checks {
        installed,
        apps,
        overriding: options.override_write_checks,
    };
    outcome(ids, caught(|| run(master_db, ids, options, &checks)))
}

/// Runs a delete; a panic that escaped every step's own guard is `failed`
/// (`internal`) with `library_changed: true`.
fn caught(delete: impl FnOnce() -> Result<Deleted, Stop>) -> Result<Deleted, Stop> {
    guard("deleting the tracks", delete).unwrap_or_else(|e| Err(fail_library(&e, true)))
}

fn outcome(ids: &[String], result: Result<Deleted, Stop>) -> DeleteOutcome {
    match result {
        Ok(deleted) => DeleteOutcome::Deleted(deleted),
        Err(Stop::Refused { reason, message }) => DeleteOutcome::Refused(DeleteRefusal {
            schema_version: EDIT_SCHEMA_VERSION,
            ids: ids.to_vec(),
            reason,
            message,
        }),
        Err(Stop::Failed {
            error,
            library_changed,
        }) => DeleteOutcome::Failed(DeleteFailure {
            schema_version: EDIT_SCHEMA_VERSION,
            ids: ids.to_vec(),
            error,
            library_changed,
        }),
    }
}

/// Step 2: each id once, in input order.
fn unique(ids: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.iter()
        .filter(|id| seen.insert(id.as_str()))
        .cloned()
        .collect()
}

/// Step 3, the shared target guard and the write checks. Gives what the
/// checks found.
fn check_target(master_db: &Path, checks: &Checks<'_>) -> Result<WriteChecks, Stop> {
    target::check(master_db, checks).map_err(|r| {
        let reason = match r.problem {
            target::Problem::NotAtRest => DeleteRefusalReason::NotAtRest,
            target::Problem::Unsafe => DeleteRefusalReason::TargetUnsafe,
            target::Problem::AppRunning => DeleteRefusalReason::AppRunning,
            // The process check panicked: fail closed, nothing written.
            target::Problem::CheckFailed => {
                return fail(ErrorKind::Internal, r.message, false);
            }
        };
        refuse(reason, r.message)
    })
}

/// Step 3, then the ids: one in its own decimal spelling, as the library
/// reads address a track (upstream's index keys a row by its id parsed as a
/// number). Another id could be removed but not read back, so it is passed
/// over before upstream's writer opens the copy, as `edit_track` refuses it
/// (`not_found`): it goes to `not_found`.
fn addressable(id: &str) -> bool {
    id.parse::<u64>().is_ok_and(|n| n.to_string() == id)
}

/// What the writer's session read of one live track before the removal.
#[derive(Debug, Clone)]
struct TrackBefore {
    id: String,
    title: String,
    stored_path: String,
    /// The stored path as the library reads resolve it on this machine.
    library_path: String,
    analysis_path: Option<String>,
    artwork_path: Option<String>,
    /// Its live playlist entries.
    entries: Vec<PlaylistEntry>,
}

/// What the writer's session read around upstream's call.
#[derive(Debug, Clone, Default)]
struct Written {
    /// The live tracks given, in input order: the ones removed.
    tracks: Vec<TrackBefore>,
    /// Every live entry of each playlist a removed track was in, by number,
    /// by playlist id.
    playlists: BTreeMap<String, Vec<PlaylistEntry>>,
    /// The live track count before.
    live_tracks: u32,
    /// Upstream's count of the rows it changed.
    rows: usize,
    /// A mark of every table the removal is not expected to change
    /// (`TABLES_WRITTEN`), before the call.
    others: BTreeMap<String, TableMark>,
}

/// The tables upstream's removal writes: the tracks' rows, their playlist
/// entries (and the entries it renumbers) and the update counter's
/// (`docs/library-edits.md`, *What a delete leaves*). Every other table
/// must be as it was (the read-back's `tables_moved`).
const TABLES_WRITTEN: &[&str] = &["djmdContent", "djmdSongPlaylist", "agentRegistry"];

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

/// Step 5 for one live track, in the writer's session: its title, stored
/// path (and the library path the reads resolve it to), analysis and
/// artwork paths, and its playlist entries.
fn read_track(writer: &Writer, paths: &rbl_db::TrackPaths, id: &str) -> Result<TrackBefore, Stop> {
    let lib = writer.library();
    let what = "reading the track";
    let details = guard(what, || lib.track_details(id))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?
        .ok_or_else(|| {
            fail(
                ErrorKind::Internal,
                format!("the track {id} has no details"),
                false,
            )
        })?;
    let what = "reading the stored path";
    let stored = guard(what, || lib.stored_path(id))
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?;
    let (stored_path, library_path) = match stored {
        Some(stored) => {
            let resolved = guard("resolving the stored path", || paths.resolve(&stored))
                .map_err(|e| fail_library(&e, false))?;
            (stored.folder_path, resolved)
        }
        None => (String::new(), String::new()),
    };
    let row = read::row_snapshot(lib, id).map_err(|e| fail_library(&e, false))?;
    let entries = read::entries_of_track(lib, id).map_err(|e| fail_library(&e, false))?;
    Ok(TrackBefore {
        id: id.to_string(),
        title: details.title,
        stored_path,
        library_path,
        analysis_path: non_empty(row.analysis_data_path),
        artwork_path: non_empty(row.image_path),
        entries,
    })
}

/// Steps 4 to 8: everything that writes, and what the writer's session
/// reads around it. `ids` are unique and addressable.
fn write(master_db: &Path, ids: &[String], passphrase: Option<&String>) -> Result<Written, Stop> {
    // Step 4.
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
        // Upstream's location needs one; a delete never writes it.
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
    let paths = guard("reading the library's path settings", || {
        writer.library().track_paths()
    })
    .map_err(|e| fail_library(&e, false))?;
    let mut tracks = Vec::new();
    for id in ids {
        let live = guard("looking the track up", || writer.has_track(id))
            .map_err(|e| fail_library(&e, false))?
            .map_err(|e| fail_db("looking the track up", &e, false))?;
        if live {
            tracks.push(read_track(&writer, &paths, id)?);
        }
    }
    // Step 6.
    if tracks.is_empty() {
        return Ok(Written::default());
    }
    let mut playlists = BTreeMap::new();
    let touched: BTreeSet<&str> = tracks
        .iter()
        .flat_map(|t| t.entries.iter().map(|e| e.playlist_id.as_str()))
        .collect();
    for playlist in touched {
        let entries = read::entries_of_playlist(writer.library(), playlist)
            .map_err(|e| fail_library(&e, false))?;
        playlists.insert(playlist.to_string(), entries);
    }
    let what = "counting the tracks";
    let live_tracks = guard(what, || writer.library().live_track_count())
        .map_err(|e| fail_library(&e, false))?
        .map_err(|e| fail_db(what, &e, false))?;
    let others =
        read::table_marks(writer.library(), TABLES_WRITTEN).map_err(|e| fail_library(&e, false))?;

    // Step 7. From here on the library may have changed.
    let live: Vec<String> = tracks.iter().map(|t| t.id.clone()).collect();
    let what = "removing the tracks";
    let changed = guard(what, || writer.delete_tracks(&live))
        .map_err(|e| fail_library(&e, true))?
        .map_err(|e| match e {
            rbl_db::DbError::WriteRefused(message) => fail(
                ErrorKind::Internal,
                format!("{what}: upstream refused: {message}"),
                true,
            ),
            e => fail_db(what, &e, true),
        })?;

    // Step 8 (its check is the read-back's first).
    drop(writer);
    Ok(Written {
        tracks,
        playlists,
        live_tracks,
        rows: changed.rows,
        others,
    })
}

/// A playlist after the delete holds its entries before, less the removed
/// tracks', in the same order, numbered 1 to n. Entries that shared a
/// number before may come in either order: upstream renumbers by number
/// alone.
fn check_renumbered(
    playlist: &str,
    before: &[PlaylistEntry],
    after: &[PlaylistEntry],
    removed: &HashSet<&str>,
) -> Result<(), Stop> {
    let kept: BTreeSet<&str> = before
        .iter()
        .filter(|e| !removed.contains(e.content_id.as_str()))
        .map(|e| e.id.as_str())
        .collect();
    let now: BTreeSet<&str> = after.iter().map(|e| e.id.as_str()).collect();
    if now != kept || after.len() != kept.len() {
        return Err(broken(format!(
            "after the delete the playlist {playlist} holds {} entries, not the {} it kept",
            after.len(),
            kept.len()
        )));
    }
    for (at, entry) in after.iter().enumerate() {
        let want = i64::try_from(at + 1).unwrap_or(i64::MAX);
        if entry.track_no != Some(want) {
            return Err(broken(format!(
                "after the delete the playlist {playlist} is not numbered 1 to {}: entry {} is \
                 number {}",
                after.len(),
                entry.id,
                entry
                    .track_no
                    .map_or_else(|| "none".to_string(), |n| n.to_string())
            )));
        }
    }
    let was: HashMap<&str, Option<i64>> =
        before.iter().map(|e| (e.id.as_str(), e.track_no)).collect();
    if after
        .windows(2)
        .any(|pair| was[pair[0].id.as_str()] > was[pair[1].id.as_str()])
    {
        return Err(broken(format!(
            "after the delete the playlist {playlist} holds its entries in another order"
        )));
    }
    Ok(())
}

/// The playlists the entries are in, as the library reads name them, in the
/// order of the playlist tree. An entry of a playlist the tree does not
/// hold (no live playlist row) names none.
fn playlists_of(outline: &[PlaylistNode], entries: &[PlaylistEntry]) -> Vec<PlaylistRef> {
    // The tree's ids are upstream's index's: the stored id read as a number.
    let wanted: HashSet<String> = entries
        .iter()
        .filter_map(|e| e.playlist_id.parse::<u64>().ok())
        .map(|n| n.to_string())
        .collect();
    outline
        .iter()
        .filter(|node| wanted.contains(&node.id))
        .map(|node| PlaylistRef {
            id: node.id.clone(),
            name: node.name.clone(),
            path: node.path.clone(),
        })
        .collect()
}

/// Step 9: no sidecar file of the database remains (with the override,
/// those left are recorded instead: a program that holds the file keeps its
/// own after the writer closes), and the library still opens: a fresh
/// private copy, `quick_check`, then the read-back: no removed id is a live
/// track and no live playlist entry points at one; each playlist one was in
/// holds its entries before, less the removed tracks', in the same order,
/// numbered 1 to n; the live track count is the count before less the
/// tracks removed; upstream's rows are the tracks and their entries; no
/// table but the ones the removal writes (`TABLES_WRITTEN`) moved. Gives
/// the outcome's tracks and the sidecar files left.
fn read_back(
    master_db: &Path,
    options: &DeleteTracksOptions,
    written: &Written,
) -> Result<(Vec<DeletedTrack>, Vec<String>), Stop> {
    let left = sidecar_names(master_db).map_err(|e| {
        fail(
            ErrorKind::Unreadable,
            format!("listing the library's folder: {e}"),
            true,
        )
    })?;
    if !left.is_empty() && !options.override_write_checks {
        return Err(broken(format!(
            "after the delete the library's folder holds {}",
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

    for track in &written.tracks {
        match copy.track(&track.id) {
            Err(LibraryError::UnknownTrack(_)) => {}
            Ok(_) => {
                return Err(broken(format!(
                    "after the delete {} is still a live track",
                    track.id
                )))
            }
            Err(e) => return Err(fail_library(&e, true)),
        }
        let left =
            read::entries_of_track(&copy.db, &track.id).map_err(|e| fail_library(&e, true))?;
        if !left.is_empty() {
            return Err(broken(format!(
                "after the delete {} live playlist entries point at {}",
                left.len(),
                track.id
            )));
        }
    }

    let removed: HashSet<&str> = written.tracks.iter().map(|t| t.id.as_str()).collect();
    for (playlist, before) in &written.playlists {
        let after =
            read::entries_of_playlist(&copy.db, playlist).map_err(|e| fail_library(&e, true))?;
        check_renumbered(playlist, before, &after, &removed)?;
    }

    let what = "counting the tracks";
    let now = guard(what, || copy.db.live_track_count())
        .map_err(|e| fail_library(&e, true))?
        .map_err(|e| fail_db(what, &e, true))?;
    let removed_count = u64::try_from(written.tracks.len()).unwrap_or(u64::MAX);
    let want = u64::from(written.live_tracks).saturating_sub(removed_count);
    if u64::from(now) != want {
        return Err(broken(format!(
            "after the delete the library has {now} live tracks, not {want}"
        )));
    }
    let entries: usize = written.tracks.iter().map(|t| t.entries.len()).sum();
    if written.rows != written.tracks.len() + entries {
        return Err(broken(format!(
            "upstream's removal changed {} rows, not the {} tracks and their {entries} playlist \
             entries",
            written.rows,
            written.tracks.len()
        )));
    }
    let others = read::table_marks(&copy.db, TABLES_WRITTEN).map_err(|e| fail_library(&e, true))?;
    let moved = read::tables_moved(&written.others, &others);
    if !moved.is_empty() {
        return Err(broken(format!(
            "after the delete another table moved (its row count or its highest rb_local_usn): {}",
            moved.join(", ")
        )));
    }

    let outline = copy.playlist_outline();
    let tracks = written
        .tracks
        .iter()
        .map(|t| {
            let (local_path, mapped) = local_path_of(&library_options.path_map, &t.library_path);
            DeletedTrack {
                id: t.id.clone(),
                title: t.title.clone(),
                stored_path: t.stored_path.clone(),
                local_path,
                mapped,
                analysis_path: t.analysis_path.clone(),
                artwork_path: t.artwork_path.clone(),
                playlists: playlists_of(outline, &t.entries),
            }
        })
        .collect();
    Ok((tracks, left))
}

/// The whole delete, steps 2 to 10.
fn run(
    master_db: &Path,
    ids: &[String],
    options: &DeleteTracksOptions,
    checks: &Checks<'_>,
) -> Result<Deleted, Stop> {
    let ids = unique(ids);
    if ids.is_empty() {
        return Err(no_ids());
    }
    let mut found = check_target(master_db, checks)?;
    let wanted: Vec<String> = ids.iter().filter(|id| addressable(id)).cloned().collect();
    let written = if wanted.is_empty() {
        Written::default()
    } else {
        write(master_db, &wanted, options.passphrase.as_ref())?
    };
    let removed: HashSet<&str> = written.tracks.iter().map(|t| t.id.as_str()).collect();
    let not_found: Vec<String> = ids
        .iter()
        .filter(|id| !removed.contains(id.as_str()))
        .cloned()
        .collect();
    let tracks = if written.tracks.is_empty() {
        Vec::new()
    } else {
        let (tracks, left) = read_back(master_db, options, &written)?;
        found.merge(WriteChecks {
            sidecars: left,
            ..WriteChecks::default()
        });
        tracks
    };
    Ok(Deleted {
        schema_version: EDIT_SCHEMA_VERSION,
        tracks,
        not_found,
        rows: written.rows,
        overridden_checks: target::overridden(found, checks.overriding),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};
    use std::fs;

    fn granted() -> DeleteTracksOptions {
        DeleteTracksOptions {
            access: AccessMode::ReadWrite,
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            ..DeleteTracksOptions::default()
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

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(ToString::to_string).collect()
    }

    /// A fixture library in a folder of its own.
    fn library() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("library");
        fs::create_dir(&folder).unwrap();
        let master = fixture_library(&folder, &LibrarySpec::default()).unwrap();
        (dir, master)
    }

    fn entry(id: &str, content: &str, track_no: Option<i64>) -> PlaylistEntry {
        PlaylistEntry {
            id: id.into(),
            playlist_id: "900002".into(),
            content_id: content.into(),
            track_no,
        }
    }

    /// A panic that escapes a step is an outcome, never an unwind.
    #[test]
    fn a_panic_is_a_failure_that_says_the_library_may_have_changed() {
        let given = ids(&["10000", "10000"]);
        let result = caught(|| std::panic::panic_any("boom in upstream"));
        let DeleteOutcome::Failed(f) = outcome(&given, result) else {
            panic!("not a failure");
        };
        assert_eq!(f.error.kind, ErrorKind::Internal);
        assert!(
            f.error.message.contains("boom in upstream"),
            "{}",
            f.error.message
        );
        assert!(f.library_changed);
        assert_eq!(f.ids, given, "the ids as given");
    }

    #[test]
    fn each_id_is_taken_once_in_input_order() {
        assert_eq!(
            unique(&ids(&["3", "1", "3", "2", "1"])),
            ids(&["3", "1", "2"])
        );
        assert_eq!(unique(&[]), Vec::<String>::new());
    }

    /// Only an id in its own decimal spelling is sent upstream: the library
    /// reads key a track by its id as a number.
    #[test]
    fn an_id_must_be_a_number_as_the_reads_spell_it() {
        for good in ["0", "10001", "18446744073709551615"] {
            assert!(addressable(good), "{good}");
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
            assert!(!addressable(bad), "{bad:?}");
        }
    }

    /// The renumbering check: kept entries, in order (ties either way),
    /// numbered 1 to n.
    #[test]
    fn a_playlist_must_close_up_in_its_order() {
        let removed: HashSet<&str> = HashSet::from(["10000"]);
        let before = [
            entry("a", "10000", Some(1)),
            entry("b", "10001", Some(2)),
            entry("c", "10002", Some(2)),
            entry("d", "10000", Some(3)),
            entry("e", "10003", Some(4)),
        ];
        let good = [
            entry("b", "10001", Some(1)),
            entry("c", "10002", Some(2)),
            entry("e", "10003", Some(3)),
        ];
        assert!(check_renumbered("p", &before, &good, &removed).is_ok());
        // Entries that shared a number may come in either order.
        let tied = [
            entry("c", "10002", Some(1)),
            entry("b", "10001", Some(2)),
            entry("e", "10003", Some(3)),
        ];
        assert!(check_renumbered("p", &before, &tied, &removed).is_ok());
        let bad: [(&[PlaylistEntry], &str); 4] = [
            (&good[..2], "holds 2 entries, not the 3"),
            (
                &[
                    entry("b", "10001", Some(1)),
                    entry("c", "10002", Some(2)),
                    entry("e", "10003", Some(4)),
                ],
                "is not numbered 1 to 3",
            ),
            (
                &[
                    entry("e", "10003", Some(1)),
                    entry("b", "10001", Some(2)),
                    entry("c", "10002", Some(3)),
                ],
                "in another order",
            ),
            (
                &[
                    entry("a", "10000", Some(1)),
                    entry("b", "10001", Some(2)),
                    entry("c", "10002", Some(3)),
                    entry("e", "10003", Some(4)),
                ],
                "holds 4 entries",
            ),
        ];
        for (after, says) in bad {
            let Err(Stop::Failed {
                error,
                library_changed,
            }) = check_renumbered("p", &before, after, &removed)
            else {
                panic!("taken: {says}");
            };
            assert!(library_changed);
            assert!(error.message.contains(says), "{}", error.message);
        }
    }

    /// The installed library is refused at step 3, by path or a `./`
    /// spelling of it; nothing changes.
    #[test]
    fn the_installed_library_is_refused() {
        let (_dir, master) = library();
        let before = fs::read(&master).unwrap();
        let folder = master.parent().unwrap().to_path_buf();
        for given in [master.clone(), folder.join(".").join("master.db")] {
            match delete_with(
                &given,
                &ids(&["10000"]),
                &granted(),
                std::slice::from_ref(&master),
                &none,
            ) {
                DeleteOutcome::Refused(r) => {
                    assert_eq!(r.reason, DeleteRefusalReason::TargetUnsafe, "{}", r.message);
                    assert!(r.message.contains("installed library"), "{}", r.message);
                }
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(fs::read(&master).unwrap(), before);
    }

    /// A failure after the call: a companion file the delete did not expect,
    /// then read-backs that do not match what the writer's session saw
    /// (another row count, live count, order or entry set; a track still
    /// live). Each is `failed`, `internal`, with `library_changed: true`,
    /// and the library did change.
    #[test]
    fn a_failure_after_the_call_says_the_library_changed() {
        let (_dir, master) = library();
        let options = granted();
        check_target(&master, &plain()).unwrap();
        // "Sunrise Groove" is in Warm-up twice, "Fast Lane" first in Peak.
        let written = write(
            &master,
            &ids(&["10000", "10007"]),
            options.passphrase.as_ref(),
        )
        .unwrap();
        assert_eq!(written.tracks.len(), 2);
        assert_eq!(written.rows, 5);

        let journal = master.with_file_name("master.db-journal");
        fs::write(&journal, b"").unwrap();
        // With the override, the sidecar file left is recorded instead.
        let overridden = DeleteTracksOptions {
            override_write_checks: true,
            ..granted()
        };
        let (_, left) = read_back(&master, &overridden, &written).unwrap();
        assert_eq!(left, ["master.db-journal"]);
        let result = read_back(&master, &options, &written).map(|_| ());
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

        let mut more_rows = written.clone();
        more_rows.rows += 1;
        let mut more_tracks = written.clone();
        more_tracks.live_tracks += 1;
        // Peak's second entry claimed to have come after its third.
        let mut other_order = written.clone();
        other_order.playlists.get_mut("900003").unwrap()[1].track_no = Some(9);
        let mut one_more = written.clone();
        one_more.playlists.get_mut("900003").unwrap().pop();
        // A track upstream was given and did not remove: "Deep Current" is
        // still live.
        let mut still_live = written.clone();
        still_live.tracks.push(TrackBefore {
            id: "10001".into(),
            entries: Vec::new(),
            ..written.tracks[0].clone()
        });
        for (claimed, says) in [
            (more_rows, "changed 6 rows"),
            (more_tracks, "10 live tracks, not 11"),
            (other_order, "in another order"),
            (one_more, "holds 3 entries, not the 2 it kept"),
            (still_live, "after the delete 10001 is still a live track"),
        ] {
            let result = read_back(&master, &options, &claimed).map(|_| ());
            let Err(Stop::Failed {
                error,
                library_changed,
            }) = result
            else {
                panic!("not a failure: {says}: {result:?}");
            };
            assert!(library_changed, "{says}");
            assert_eq!(error.kind, ErrorKind::Internal, "{says}");
            assert!(error.message.contains(says), "{}", error.message);
        }

        // The delete itself stands: the library did change.
        let copy = LibraryCopy::open(
            &master,
            &LibraryOptions {
                passphrase: Some(FIXTURE_PASSPHRASE.into()),
                ..LibraryOptions::default()
            },
        )
        .unwrap();
        assert!(matches!(
            copy.track("10000"),
            Err(LibraryError::UnknownTrack(_))
        ));
        let (tracks, left) = read_back(&master, &options, &written).unwrap();
        assert_eq!(left, Vec::<String>::new());
        let titles: Vec<&str> = tracks.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, ["Sunrise Groove", "Fast Lane"]);
    }

    /// A row put into another table behind the delete fails the read-back,
    /// naming the table: `failed`, `internal`, `library_changed: true`.
    #[test]
    fn a_row_written_in_another_table_fails_the_read_back() {
        let (_dir, master) = library();
        let options = granted();
        check_target(&master, &plain()).unwrap();
        let written = write(&master, &ids(&["10000"]), options.passphrase.as_ref()).unwrap();
        assert!(read_back(&master, &options, &written).is_ok());
        assert!(!written.others.contains_key("djmdSongPlaylist"));
        fixture_sql(
            &master,
            "INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, \
             rb_local_deleted, created_at, updated_at) VALUES ('behind', '700002', '10001', 1, \
             'behind', 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00');",
        )
        .unwrap();
        let result = read_back(&master, &options, &written).map(|_| ());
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
                "after the delete another table moved (its row count or its highest \
                 rb_local_usn): djmdSongMyTag"
            ),
            "{}",
            error.message
        );
    }

    /// A live entry that still points at a removed track (put back by hand
    /// after the delete) fails the read-back: `failed`, `internal`,
    /// `library_changed: true`.
    #[test]
    fn an_entry_left_pointing_at_a_removed_track_fails_the_read_back() {
        let (_dir, master) = library();
        let options = granted();
        check_target(&master, &plain()).unwrap();
        let written = write(&master, &ids(&["10000"]), options.passphrase.as_ref()).unwrap();
        assert!(read_back(&master, &options, &written).is_ok());
        let location = rbl_db::LibraryLocation {
            master_db: master.clone(),
            share_root: master.with_file_name("share"),
            passphrase: FIXTURE_PASSPHRASE.into(),
            is_real_install: false,
        };
        rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite)
            .unwrap()
            .connection()
            .execute_batch(
                "INSERT INTO djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, \
                 rb_local_deleted, created_at, updated_at) VALUES ('left-behind', '900005', \
                 '10000', 3, 0, '2026-01-01 00:00:00', '2026-01-01 00:00:00');",
            )
            .unwrap();
        let result = read_back(&master, &options, &written).map(|_| ());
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
            error
                .message
                .contains("after the delete 1 live playlist entries point at 10000"),
            "{}",
            error.message
        );
    }

    /// A process check that panics fails the delete closed, with or
    /// without the override: `failed`, `internal`, `library_changed:
    /// false`, nothing written.
    #[test]
    fn a_panicking_process_check_fails_closed() {
        let (_dir, master) = library();
        let bytes = fs::read(&master).unwrap();
        let panics = || -> Vec<RunningApp> { std::panic::panic_any("boom in the process list") };
        for overriding in [false, true] {
            let options = DeleteTracksOptions {
                override_write_checks: overriding,
                ..granted()
            };
            match delete_with(&master, &ids(&["10000"]), &options, &[], &panics) {
                DeleteOutcome::Failed(f) => {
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
