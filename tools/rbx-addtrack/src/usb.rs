//! The USB commands: the SDK's export to a folder and its reads, so
//! `usb.sh` exports a working copy's selection to its `usb/` folder as rb
//! does (`docs/usb-export.md`; `docs/library-edits.md`, *Test copies*).
//!
//! - `usb-show`: `read_folder`, with the library when `--db` is given;
//! - `usb-verify`: `verify_folder`;
//! - `usb-preview`: `LibraryCopy::preview_export`, which writes nothing;
//! - `usb-export`: `export_to_folder`, with `--cancel-after <events>` (the
//!   cancel answers true once that many progress events have been passed
//!   on) and `--abort-at <stage>` (the process ends at once in its progress
//!   callback at the first event of that stage: nothing after it runs, as
//!   a kill would leave it);
//! - `usb-list`: every entry under a folder, nothing followed, for the
//!   scripts' before-and-after diffs.
//!
//! The export copies the DJ's settings from this machine's rekordbox
//! settings folder, and refuses the home folder and the folders above it:
//! the scripts run it with `HOME` and `XDG_CONFIG_HOME` pointed at an empty
//! folder of the run's own.

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use rbx_sdk::{
    export_to_folder, read_folder, verify_folder, AccessMode, ExportOutcome, ExportRequest,
    ExportToFolderOptions, PreviewVerdict,
};
use serde_json::{json, Value};

use crate::{open, passphrase, print, sha256, shown, Args, ERROR, NO, YES};

/// What the `usb-*` commands need of their flags, once they are read.
pub fn check(command: &str, args: &Args) -> Result<(), String> {
    if args.folder.is_none() {
        return Err(format!("{command} needs --folder"));
    }
    if matches!(command, "usb-preview" | "usb-export") && args.db.is_none() {
        return Err(format!("{command} needs --db"));
    }
    if command != "usb-export" && (args.cancel_after.is_some() || args.abort_at.is_some()) {
        return Err(format!("{command} takes no --cancel-after or --abort-at"));
    }
    if let Some(stage) = &args.abort_at {
        if stage.is_empty() || !stage.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            return Err(format!(
                "--abort-at wants a stage name (`publishing`, `finalizing`, ...), not `{stage}`"
            ));
        }
    }
    for id in args.playlists.iter().chain(&args.tracks) {
        if id.is_empty() {
            return Err("--playlist and --track want an id".into());
        }
    }
    if !args.rest.is_empty() {
        return Err(format!("{command} takes no other argument"));
    }
    Ok(())
}

/// The request of `--playlist` and `--track`, in the order given.
fn request(args: &Args) -> ExportRequest {
    ExportRequest::add(args.playlists.clone(), args.tracks.clone())
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// `usb-show`: what the folder holds; with `--db`, for that library too.
pub fn show(args: &Args, folder: &Path) -> Result<u8, String> {
    let library = match &args.db {
        Some(db) => Some(open(db, passphrase(args)?.as_deref())?),
        None => None,
    };
    let info = read_folder(folder, library.as_ref())
        .map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
    print(&to_json(&info)?);
    Ok(YES)
}

/// `usb-verify`: upstream's read-back of the folder's databases; exit 1
/// when it is not `ok`.
pub fn verify(folder: &Path) -> Result<u8, String> {
    let report =
        verify_folder(folder).map_err(|e| format!("cannot verify {}: {e}", folder.display()))?;
    let code = if report.ok { YES } else { NO };
    print(&to_json(&report)?);
    Ok(code)
}

/// `usb-preview`: what an export would do; exit 1 when it would refuse.
pub fn preview(args: &Args, db: &Path, folder: &Path) -> Result<u8, String> {
    let library = open(db, passphrase(args)?.as_deref())?;
    let preview = library
        .preview_export(folder, &request(args))
        .map_err(|e| format!("cannot preview the export to {}: {e}", folder.display()))?;
    let code = if preview.verdict == PreviewVerdict::WouldRefuse {
        NO
    } else {
        YES
    };
    print(&json!({ "db": shown(db), "preview": to_json(&preview)? }));
    Ok(code)
}

/// `usb-export`: the export, its progress stages and its outcome. Exit 0
/// exported, 1 refused or cancelled, 2 failed, or ended on purpose by
/// `--abort-at` (with `aborted_at` in the JSON and no outcome).
pub fn export(args: &Args, db: &Path, folder: &Path) -> Result<u8, String> {
    let options = ExportToFolderOptions {
        // An export from the working copy the scripts made, to its folder.
        // The source is only read, through a private copy.
        access: AccessMode::ReadWrite,
        passphrase: passphrase(args)?,
        ..ExportToFolderOptions::default()
    };
    let request = request(args);
    let events = Cell::new(0_usize);
    let mut stages: Vec<String> = Vec::new();
    let abort_at = args.abort_at.as_deref();
    let cancel_after = args.cancel_after;
    let outcome = export_to_folder(
        db,
        folder,
        &request,
        &options,
        &mut |p| {
            events.set(events.get() + 1);
            if stages.last() != Some(&p.stage) {
                stages.push(p.stage.clone());
            }
            if abort_at == Some(p.stage.as_str()) {
                print(&json!({
                    "db": shown(db),
                    "folder": shown(folder),
                    "aborted_at": p.stage,
                    "events": events.get(),
                    "stages": stages,
                }));
                eprintln!("rbx-addtrack: ended on purpose at the stage {}", p.stage);
                // At once: no destructor, no clean-up, as a kill leaves it.
                std::process::exit(i32::from(ERROR));
            }
        },
        &|| cancel_after.is_some_and(|n| events.get() >= n),
    );
    let code = match &outcome {
        ExportOutcome::Exported(_) => YES,
        ExportOutcome::Refused(_) | ExportOutcome::Cancelled(_) => NO,
        ExportOutcome::Failed(_) => ERROR,
    };
    print(&json!({
        "db": shown(db),
        "folder": shown(folder),
        "request": to_json(&request)?,
        "events": events.get(),
        "stages": stages,
        "outcome": to_json(&outcome)?,
    }));
    Ok(code)
}

/// `usb-list`: every entry under the folder (the folder itself left out),
/// by its path relative to it, `/`-separated, sorted; nothing followed.
/// Each entry has its type (`dir`, `file`, `link` or `other`), size and
/// modification time (nanoseconds); a file its SHA-256; a link its target.
/// Exit 2 when the folder is not a folder (a link to one is not followed).
pub fn list(folder: &Path) -> Result<u8, String> {
    let meta = fs::symlink_metadata(folder)
        .map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
    if !meta.is_dir() {
        return Err(format!(
            "{} is not a folder (a link is not followed)",
            folder.display()
        ));
    }
    let mut entries = Vec::new();
    walk(folder, "", &mut entries)?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    print(&json!({
        "folder": shown(folder),
        "entries": entries.into_iter().map(|(_, v)| v).collect::<Vec<_>>(),
    }));
    Ok(YES)
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, Value)>) -> Result<(), String> {
    let read = fs::read_dir(dir).map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
    for entry in read {
        let entry = entry.map_err(|e| format!("cannot list {}: {e}", dir.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let kind = meta.file_type();
        let mut value = json!({
            "path": rel,
            "type": if kind.is_dir() {
                "dir"
            } else if kind.is_file() {
                "file"
            } else if kind.is_symlink() {
                "link"
            } else {
                "other"
            },
            "size": meta.len(),
            "mtime_ns": meta.mtime().saturating_mul(1_000_000_000).saturating_add(meta.mtime_nsec()),
        });
        if kind.is_file() {
            let file = fs::File::open(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            let (_, digest) = sha256::sha256_hex_reader(file)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            value["sha256"] = json!(digest);
        } else if kind.is_symlink() {
            let target =
                fs::read_link(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            value["target"] = json!(shown(&target));
        }
        let descend = kind.is_dir();
        out.push((rel.clone(), value));
        if descend {
            walk(&path, &rel, out)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn the_usb_commands_take_their_flags() {
        let a = parse(
            "usb-export",
            &argv(&[
                "--db",
                "x",
                "--folder",
                "f",
                "--playlist",
                "1",
                "--playlist",
                "2",
                "--track",
                "3",
                "--cancel-after",
                "4",
                "--abort-at",
                "finalizing",
                "--json",
            ]),
        )
        .unwrap();
        assert_eq!(a.playlists, ["1", "2"]);
        assert_eq!(a.tracks, ["3"]);
        assert_eq!(a.cancel_after, Some(4));
        assert_eq!(a.abort_at.as_deref(), Some("finalizing"));
        assert_eq!(
            request(&a),
            ExportRequest::add(argv(&["1", "2"]), argv(&["3"]))
        );
        assert!(
            parse("usb-export", &argv(&["--folder", "f"])).is_err(),
            "--db"
        );
        assert!(
            parse("usb-preview", &argv(&["--folder", "f"])).is_err(),
            "--db"
        );
        assert!(
            parse("usb-export", &argv(&["--db", "x"])).is_err(),
            "--folder"
        );
        assert!(parse(
            "usb-preview",
            &argv(&["--db", "x", "--folder", "f", "--cancel-after", "1"])
        )
        .is_err());
        assert!(parse(
            "usb-export",
            &argv(&["--db", "x", "--folder", "f", "--cancel-after", "-1"])
        )
        .is_err());
        assert!(parse(
            "usb-export",
            &argv(&["--db", "x", "--folder", "f", "--abort-at", "Publishing"])
        )
        .is_err());
        assert!(parse(
            "usb-export",
            &argv(&["--db", "x", "--folder", "f", "extra"])
        )
        .is_err());
        assert!(
            parse("usb-show", &argv(&["--folder", "f"])).is_ok(),
            "--db is optional"
        );
        assert!(parse(
            "usb-show",
            &argv(&["--folder", "f", "--db", "x", "--passphrase-file", "p"])
        )
        .is_ok());
        assert!(parse("usb-show", &argv(&["--folder", "f", "--playlist", "1"])).is_err());
        assert!(parse("usb-verify", &argv(&["--folder", "f", "--db", "x"])).is_err());
        assert!(parse("usb-list", &argv(&["--folder", "f"])).is_ok());
        assert!(parse("usb-list", &argv(&[])).is_err(), "--folder");
        assert!(parse("add", &argv(&["--db", "x", "--folder", "f", "a.wav"])).is_err());
    }

    #[test]
    fn the_listing_follows_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("PIONEER/rekordbox")).unwrap();
        fs::write(root.join("PIONEER/rekordbox/export.pdb"), b"abc").unwrap();
        fs::write(root.join(".hidden"), b"").unwrap();
        std::os::unix::fs::symlink("/nowhere", root.join("link")).unwrap();
        let mut entries = Vec::new();
        walk(root, "", &mut entries).unwrap();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let kinds: Vec<(&str, &str)> = entries
            .iter()
            .map(|(p, v)| (p.as_str(), v["type"].as_str().unwrap()))
            .collect();
        assert_eq!(
            kinds,
            [
                (".hidden", "file"),
                ("PIONEER", "dir"),
                ("PIONEER/rekordbox", "dir"),
                ("PIONEER/rekordbox/export.pdb", "file"),
                ("link", "link"),
            ]
        );
        assert_eq!(
            entries[3].1["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(entries[4].1["target"], "/nowhere");
        assert!(list(&root.join("link")).is_err(), "a link is not followed");
    }
}
