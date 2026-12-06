//! `edit`, `delete`, `write-key` and `read-key`: the SDK's `edit_track` and
//! `delete_tracks` on a working copy, and its key-tag write and read on a
//! test audio file, so `edit.sh` and `delete.sh` edit and remove tracks and
//! write the key tag as rb does (`docs/library-edits.md`, *Editing a field*,
//! *Deleting tracks*, *The key tag on a key edit*).
//!
//! `edit` makes one `edit_track` call per `--set`, in order, on the track
//! `--id`, as *Several edits on one copy* says: a refusal about the track or
//! the value (`not_found`, `invalid_value`) lets the next be tried; any
//! other refusal (about the copy) and any failure stop the run. `delete`
//! makes one `delete_tracks` call with every id given: one transaction.
//! `write-key` writes only a file under a working copy's `audio/`
//! (`--work`), checked before the SDK is called; `read-key` reads any file.

use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::{
    delete_tracks, edit_track, read_key, write_key, AccessMode, DeleteOutcome, DeleteTracksOptions,
    EditOutcome, EditRefusalReason, EditTrackOptions, KeyReadOutcome, KeyWriteOptions,
    KeyWriteOutcome,
};
use serde_json::{json, Value};

use crate::{passphrase, path_map, print, shown, Args, ERROR, NO, YES};

/// Whether a refusal lets the next edit be tried: one about the track or the
/// value. One about the copy, or a reason the SDK adds later, stops the run.
fn goes_on(reason: EditRefusalReason) -> bool {
    matches!(
        reason,
        EditRefusalReason::NotFound | EditRefusalReason::InvalidValue
    )
}

pub fn edit(args: &Args, db: &Path) -> Result<u8, String> {
    let id = args.id.as_deref().ok_or("edit needs --id")?;
    let options = EditTrackOptions {
        // An edit of the working copy the scripts made. `edit_track` itself
        // refuses anything that is not such a copy.
        access: AccessMode::ReadWrite,
        path_map: path_map(args)?,
        passphrase: passphrase(args)?,
        // The dev tool never overrides the write checks.
        override_write_checks: false,
    };
    let mut outcomes: Vec<Value> = Vec::new();
    let mut code = YES;
    for one in &args.edits {
        let outcome = edit_track(db, id, one, &options);
        let stop = match &outcome {
            EditOutcome::Edited(_) => false,
            EditOutcome::Refused(refusal) => {
                code = code.max(NO);
                !goes_on(refusal.reason)
            }
            EditOutcome::Failed(_) => {
                code = ERROR;
                true
            }
        };
        outcomes.push(serde_json::to_value(&outcome).map_err(|e| e.to_string())?);
        if stop {
            break;
        }
    }
    print(&json!({
        "db": shown(db),
        "id": id,
        "outcomes": outcomes,
    }));
    Ok(code)
}

/// `delete`: one `delete_tracks` call with every id. Every id removed is
/// yes; an id not found (passed over, as upstream passes it over) or a
/// refusal is no; a failure is an error.
pub fn delete(args: &Args, db: &Path) -> Result<u8, String> {
    if args.rest.is_empty() {
        return Err("delete needs at least one track id".into());
    }
    let options = DeleteTracksOptions {
        // A removal from the working copy the scripts made. `delete_tracks`
        // itself refuses anything that is not such a copy.
        access: AccessMode::ReadWrite,
        path_map: path_map(args)?,
        passphrase: passphrase(args)?,
        // The dev tool never overrides the write checks.
        override_write_checks: false,
    };
    let outcome = delete_tracks(db, &args.rest, &options);
    let code = match &outcome {
        DeleteOutcome::Deleted(deleted) if deleted.not_found.is_empty() => YES,
        DeleteOutcome::Deleted(_) | DeleteOutcome::Refused(_) => NO,
        DeleteOutcome::Failed(_) => ERROR,
    };
    print(&json!({
        "db": shown(db),
        "ids": args.rest,
        "outcome": serde_json::to_value(&outcome).map_err(|e| e.to_string())?,
    }));
    Ok(code)
}

/// The file `write-key` may write: `file`'s canonical path (every symlink
/// resolved), when `work` is a working copy (it holds a `.rbx-work` file)
/// and that path is under its `audio/` folder, itself a plain folder, as
/// `edit.sh` checks before it calls the tool. Anything else is refused with
/// why.
fn in_work_audio(work: &Path, file: &Path) -> Result<PathBuf, String> {
    let marker = work.join(".rbx-work");
    if !fs::symlink_metadata(&marker).is_ok_and(|m| m.is_file()) {
        return Err(format!(
            "{} is not a working copy (no .rbx-work file)",
            work.display()
        ));
    }
    let audio = work.join("audio");
    if !fs::symlink_metadata(&audio).is_ok_and(|m| m.is_dir()) {
        return Err(format!("{} is not a plain folder", audio.display()));
    }
    let audio = fs::canonicalize(&audio).map_err(|e| format!("{}: {e}", audio.display()))?;
    let canonical = fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    if canonical == audio || !canonical.starts_with(&audio) {
        return Err(format!(
            "{} resolves to {}, which is not under {}",
            file.display(),
            canonical.display(),
            audio.display()
        ));
    }
    Ok(canonical)
}

/// `write-key`, the SDK's `write_key`, on a file under the working copy's
/// `audio/` only (refused, no, before the SDK is called, otherwise):
/// written, or passed over (`unsupported`, `read_only`), as rb passes it
/// over, is yes; refused is no; failed is an error.
pub fn tag_key_write(work: &Path, file: &Path, key: &str) -> u8 {
    let file = match in_work_audio(work, file) {
        Ok(canonical) => canonical,
        Err(why) => {
            print(&json!({
                "status": "refused",
                "path": shown(file),
                "reason": "outside_work_audio",
                "message": format!("write-key writes only a file under the working copy's audio/: {why}"),
            }));
            return NO;
        }
    };
    let outcome = write_key(
        &file,
        key,
        &KeyWriteOptions {
            access: AccessMode::ReadWrite,
        },
    );
    let code = match &outcome {
        KeyWriteOutcome::Written(_)
        | KeyWriteOutcome::Unsupported(_)
        | KeyWriteOutcome::ReadOnly(_) => YES,
        KeyWriteOutcome::Refused(_) => NO,
        KeyWriteOutcome::Failed(_) => ERROR,
    };
    print_outcome(&outcome);
    code
}

/// `read-key`, the SDK's `read_key`: read is yes, failed is an error.
pub fn tag_key_read(file: &Path) -> u8 {
    let outcome = read_key(file);
    let code = match &outcome {
        KeyReadOutcome::Read(_) => YES,
        KeyReadOutcome::Failed(_) => ERROR,
    };
    print_outcome(&outcome);
    code
}

fn print_outcome(outcome: &impl serde::Serialize) {
    match serde_json::to_value(outcome) {
        Ok(value) => print(&value),
        Err(e) => print(&json!({ "error": format!("cannot print the outcome: {e}") })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_refusal_about_the_track_or_the_value_goes_on() {
        assert!(goes_on(EditRefusalReason::NotFound));
        assert!(goes_on(EditRefusalReason::InvalidValue));
        for reason in [
            EditRefusalReason::ReadOnlyMode,
            EditRefusalReason::NotAtRest,
            EditRefusalReason::AppRunning,
            EditRefusalReason::TargetUnsafe,
        ] {
            assert!(!goes_on(reason), "{reason}");
        }
    }

    /// A working copy's skeleton: `.rbx-work` and `audio/`.
    fn work(root: &Path) -> PathBuf {
        let work = root.join("work");
        fs::create_dir_all(work.join("audio")).unwrap();
        fs::write(work.join(".rbx-work"), "state=ready\n").unwrap();
        work
    }

    fn wav(path: &Path) -> Vec<u8> {
        rbx_sdk::testing::write_wav_16(
            path,
            44_100,
            1,
            &rbx_sdk::testing::click_track(120.0, 2.0, 44_100),
        )
        .unwrap();
        fs::read(path).unwrap()
    }

    #[test]
    fn a_wav_under_audio_is_passed_over_and_a_missing_file_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let work = work(tmp.path());
        let file = work.join("audio/click.wav");
        let bytes = wav(&file);
        assert_eq!(tag_key_write(&work, &file, "Am"), YES);
        assert_eq!(fs::read(&file).unwrap(), bytes, "a WAV is never written");
        assert_eq!(tag_key_read(&file), YES);
        let missing = work.join("audio/missing.aiff");
        assert_eq!(tag_key_read(&missing), ERROR);
        assert_eq!(tag_key_write(&work, &missing, "Am"), NO);
        assert!(!missing.exists());
    }

    #[test]
    fn write_key_refuses_a_file_outside_the_working_copy_s_audio() {
        let tmp = tempfile::tempdir().unwrap();
        let work = work(tmp.path());
        let outside = tmp.path().join("music.wav");
        let bytes = wav(&outside);
        // Outside, through a link under audio/, the library itself, audio/
        // as a whole, and a folder that is not a working copy.
        std::os::unix::fs::symlink(&outside, work.join("audio/link.wav")).unwrap();
        fs::create_dir(work.join("library")).unwrap();
        fs::write(work.join("library/master.db"), b"db").unwrap();
        for file in [
            outside.clone(),
            work.join("audio/link.wav"),
            work.join("audio/../library/master.db"),
            work.join("library/master.db"),
            work.join("audio"),
        ] {
            assert_eq!(tag_key_write(&work, &file, "Am"), NO, "{}", file.display());
        }
        let bare = tmp.path().join("bare");
        fs::create_dir_all(bare.join("audio")).unwrap();
        let inside = bare.join("audio/click.wav");
        wav(&inside);
        assert_eq!(tag_key_write(&bare, &inside, "Am"), NO, "no .rbx-work");
        // audio/ as a link to a folder elsewhere.
        let linked = tmp.path().join("linked");
        fs::create_dir(&linked).unwrap();
        fs::write(linked.join(".rbx-work"), "state=ready\n").unwrap();
        std::os::unix::fs::symlink(tmp.path(), linked.join("audio")).unwrap();
        assert_eq!(
            tag_key_write(&linked, &linked.join("audio/music.wav"), "Am"),
            NO
        );
        assert_eq!(fs::read(&outside).unwrap(), bytes);
        assert_eq!(fs::read(work.join("library/master.db")).unwrap(), b"db");
    }
}
