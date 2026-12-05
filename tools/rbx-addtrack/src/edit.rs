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

use std::path::Path;

use rbx_sdk::{
    delete_tracks, edit_track, read_key, write_key, DeleteOutcome, DeleteTracksOptions,
    EditOutcome, EditRefusalReason, EditTrackOptions, KeyReadOutcome, KeyWriteOptions,
    KeyWriteOutcome,
};
use serde_json::{json, Value};

use crate::{passphrase, path_map, print, shown, Args, ERROR, GRANT, NO, YES};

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
        access: GRANT,
        path_map: path_map(args)?,
        passphrase: passphrase(args)?,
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
        access: GRANT,
        path_map: path_map(args)?,
        passphrase: passphrase(args)?,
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

/// `write-key`, the SDK's `write_key`: written, or passed over
/// (`unsupported`, `read_only`), as rb passes it over, is yes; refused is
/// no; failed is an error.
pub fn tag_key_write(file: &Path, key: &str) -> u8 {
    let outcome = write_key(file, key, &KeyWriteOptions { access: GRANT });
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
            EditRefusalReason::TargetUnsafe,
        ] {
            assert!(!goes_on(reason), "{reason}");
        }
    }

    #[test]
    fn a_wav_is_passed_over_and_a_missing_file_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let wav = tmp.path().join("click.wav");
        rbx_sdk::testing::write_wav_16(
            &wav,
            44_100,
            1,
            &rbx_sdk::testing::click_track(120.0, 2.0, 44_100),
        )
        .unwrap();
        let bytes = std::fs::read(&wav).unwrap();
        assert_eq!(tag_key_write(&wav, "Am"), YES);
        assert_eq!(
            std::fs::read(&wav).unwrap(),
            bytes,
            "a WAV is never written"
        );
        assert_eq!(tag_key_read(&wav), YES);
        let missing = tmp.path().join("missing.aiff");
        assert_eq!(tag_key_read(&missing), ERROR);
        assert_eq!(tag_key_write(&missing, "Am"), ERROR);
    }
}
