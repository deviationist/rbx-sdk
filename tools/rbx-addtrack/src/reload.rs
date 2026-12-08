//! `reload-tags`: the SDK's `reload_tags` on a working copy, so `reload.sh`
//! runs Reload Tag as rb does (`docs/library-edits.md`, *Reload Tag*).
//!
//! `reload-tags --id <id>` makes one `reload_tags` call. The track's file is
//! the stored path as the library resolves it here, never the path map's:
//! `--path-map` only names the local path in the outcome and in a
//! `file_unreachable` refusal. The file is only read.

use std::path::Path;

use rbx_sdk::{reload_tags, AccessMode, EditTrackOptions, ReloadOutcome};
use serde_json::json;

use crate::{passphrase, path_map, print, shown, Args, ERROR, NO, YES};

pub fn run(args: &Args, db: &Path) -> Result<u8, String> {
    let id = args.id.as_deref().ok_or("reload-tags needs --id")?;
    let options = EditTrackOptions {
        // A reload of the working copy the scripts made. `reload_tags`
        // itself refuses anything that is not such a copy.
        access: AccessMode::ReadWrite,
        path_map: path_map(args)?,
        passphrase: passphrase(args)?,
        // The dev tool never overrides the write checks.
        override_write_checks: false,
    };
    let outcome = reload_tags(db, id, &options);
    let code = code_of(&outcome);
    print(&json!({
        "db": shown(db),
        "id": id,
        "outcome": serde_json::to_value(&outcome).map_err(|e| e.to_string())?,
    }));
    Ok(code)
}

/// Reloaded (changed or not) is yes; refused is no; failed is an error.
fn code_of(outcome: &ReloadOutcome) -> u8 {
    match outcome {
        ReloadOutcome::Reloaded(_) => YES,
        ReloadOutcome::Refused(_) => NO,
        ReloadOutcome::Failed(_) => ERROR,
    }
}

#[cfg(test)]
mod tests {
    use crate::parse;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn reload_tags_takes_an_id_and_a_map() {
        let a = parse(
            "reload-tags",
            &argv(&[
                "--db",
                "x",
                "--id",
                "10000",
                "--path-map",
                "/V=/w",
                "--json",
            ]),
        )
        .unwrap();
        assert_eq!(a.id.as_deref(), Some("10000"));
        assert_eq!(a.path_map.as_deref(), Some("/V=/w"));
        for bad in [
            &["--db", "x"][..],
            &["--id", "1"],
            &["--db", "x", "--id", "1", "2"],
            &["--db", "x", "--id", "1", "--set", "title=a"],
            &["--db", "x", "--id", "1", "--op", "add"],
        ] {
            assert!(parse("reload-tags", &argv(bad)).is_err(), "{bad:?}");
        }
    }
}
