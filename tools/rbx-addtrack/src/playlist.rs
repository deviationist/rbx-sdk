//! `playlist`: the SDK's `edit_playlist` on a working copy, so `playlist.sh`
//! changes the playlist tree and a playlist's tracks as rb does, and the
//! tree itself, read (`docs/library-edits.md`, *Playlists*).
//!
//! `playlist <op> ...` makes one `edit_playlist` call: `create`, `rename`,
//! `delete`, `add`, `remove` or `reorder`. `--at` counts from 0 among the
//! parent's children, as the SDK counts it. `playlist list` reads the tree,
//! each playlist with its tracks in order, through a private copy and
//! writes nothing.

use std::path::Path;

use rbx_sdk::{
    edit_playlist, AccessMode, EditPlaylistOptions, NewPlaylistKind, PlaylistChange,
    PlaylistOutcome,
};
use serde_json::json;

use crate::{open, passphrase, print, shown, Args, ERROR, NO, YES};

/// The operations, as the command line names them.
const OPS: [&str; 7] = [
    "list", "create", "rename", "delete", "add", "remove", "reorder",
];

/// The flags of `playlist` an operation takes, besides `--db` and
/// `--passphrase-file`, and whether it takes track ids.
fn shape(op: &str) -> Option<(&'static [&'static str], bool)> {
    Some(match op {
        "list" => (&[], false),
        "create" => (&["--name", "--parent", "--folder", "--at"], false),
        "rename" => (&["--id", "--name"], false),
        "delete" => (&["--id"], false),
        "add" => (&["--id", "--allow-duplicates"], true),
        "remove" | "reorder" => (&["--id"], true),
        _ => return None,
    })
}

/// The flags of `playlist` given on this command line.
fn given(args: &Args) -> Vec<&'static str> {
    let mut out = Vec::new();
    for (flag, there) in [
        ("--id", args.id.is_some()),
        ("--name", args.name.is_some()),
        ("--parent", args.parent.is_some()),
        ("--at", args.at.is_some()),
        ("--folder", args.on("--folder")),
        ("--allow-duplicates", args.on("--allow-duplicates")),
    ] {
        if there {
            out.push(flag);
        }
    }
    out
}

/// The change a command line asks for; `None` for `list`. Every flag is one
/// of its operation's, and the ones it needs are there.
fn change(args: &Args) -> Result<Option<PlaylistChange>, String> {
    let (op, tracks) = args
        .rest
        .split_first()
        .ok_or_else(|| format!("playlist needs an operation: one of {}", OPS.join(", ")))?;
    let (flags, takes_tracks) = shape(op).ok_or_else(|| {
        format!(
            "playlist has no operation `{op}` (the operations: {})",
            OPS.join(", ")
        )
    })?;
    if let Some(flag) = given(args).into_iter().find(|f| !flags.contains(f)) {
        return Err(format!("playlist {op} takes no flag `{flag}`"));
    }
    if takes_tracks && tracks.is_empty() {
        return Err(format!("playlist {op} needs at least one track id"));
    }
    if !takes_tracks && !tracks.is_empty() {
        return Err(format!("playlist {op} takes no other argument"));
    }
    let id = || {
        args.id
            .clone()
            .ok_or_else(|| format!("playlist {op} needs --id"))
    };
    let name = || {
        args.name
            .clone()
            .ok_or_else(|| format!("playlist {op} needs --name (it may be empty)"))
    };
    Ok(Some(match op.as_str() {
        "list" => return Ok(None),
        "create" => PlaylistChange::Create {
            name: name()?,
            parent: args.parent.clone(),
            kind: if args.on("--folder") {
                NewPlaylistKind::Folder
            } else {
                NewPlaylistKind::Playlist
            },
            index: args.at,
        },
        "rename" => PlaylistChange::Rename {
            id: id()?,
            name: name()?,
        },
        "delete" => PlaylistChange::Delete { id: id()? },
        "add" => PlaylistChange::AddTracks {
            id: id()?,
            tracks: tracks.to_vec(),
            allow_duplicates: args.on("--allow-duplicates"),
        },
        "remove" => PlaylistChange::RemoveTracks {
            id: id()?,
            tracks: tracks.to_vec(),
        },
        _ => PlaylistChange::Reorder {
            id: id()?,
            order: tracks.to_vec(),
        },
    }))
}

/// The command line's shape.
pub fn check(args: &Args) -> Result<(), String> {
    change(args).map(|_| ())
}

pub fn run(args: &Args, db: &Path) -> Result<u8, String> {
    let Some(change) = change(args)? else {
        return list(args, db);
    };
    let options = EditPlaylistOptions {
        // A change to the working copy the scripts made. `edit_playlist`
        // itself refuses anything that is not such a copy.
        access: AccessMode::ReadWrite,
        passphrase: passphrase(args)?,
        // The dev tool never overrides the write checks.
        override_write_checks: false,
    };
    let outcome = edit_playlist(db, &change, &options);
    let code = code_of(&outcome);
    print(&json!({
        "db": shown(db),
        "op": change.op().as_str(),
        "outcome": serde_json::to_value(&outcome).map_err(|e| e.to_string())?,
    }));
    Ok(code)
}

/// Edited (changed or not) is yes; refused is no; failed is an error.
fn code_of(outcome: &PlaylistOutcome) -> u8 {
    match outcome {
        PlaylistOutcome::Edited(_) => YES,
        PlaylistOutcome::Refused(_) => NO,
        PlaylistOutcome::Failed(_) => ERROR,
    }
}

/// `playlist list`: the tree as the library reads give it, each playlist
/// with its tracks in order.
fn list(args: &Args, db: &Path) -> Result<u8, String> {
    let library = open(db, passphrase(args)?.as_deref())?;
    let nodes = library.playlists(true);
    print(&json!({
        "db": shown(db),
        "playlists": serde_json::to_value(&nodes).map_err(|e| e.to_string())?,
    }));
    Ok(YES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    fn asked(items: &[&str]) -> Option<PlaylistChange> {
        change(&parse("playlist", &argv(items)).unwrap()).unwrap()
    }

    #[test]
    fn each_operation_becomes_its_change() {
        assert_eq!(asked(&["--db", "x", "list", "--json"]), None);
        assert_eq!(
            asked(&["--db", "x", "create", "--name", "Sets", "--folder"]),
            Some(PlaylistChange::Create {
                name: "Sets".into(),
                parent: None,
                kind: NewPlaylistKind::Folder,
                index: None,
            })
        );
        assert_eq!(
            asked(&["--db", "x", "create", "--name", "", "--parent", "7", "--at", "0"]),
            Some(PlaylistChange::Create {
                name: String::new(),
                parent: Some("7".into()),
                kind: NewPlaylistKind::Playlist,
                index: Some(0),
            })
        );
        assert_eq!(
            asked(&["--db", "x", "rename", "--id", "7", "--name", "New"]),
            Some(PlaylistChange::Rename {
                id: "7".into(),
                name: "New".into()
            })
        );
        assert_eq!(
            asked(&["--db", "x", "delete", "--id", "7"]),
            Some(PlaylistChange::Delete { id: "7".into() })
        );
        assert_eq!(
            asked(&[
                "--db",
                "x",
                "add",
                "--id",
                "7",
                "--allow-duplicates",
                "1",
                "2"
            ]),
            Some(PlaylistChange::AddTracks {
                id: "7".into(),
                tracks: vec!["1".into(), "2".into()],
                allow_duplicates: true,
            })
        );
        assert_eq!(
            asked(&["--db", "x", "remove", "--id", "7", "1"]),
            Some(PlaylistChange::RemoveTracks {
                id: "7".into(),
                tracks: vec!["1".into()],
            })
        );
        assert_eq!(
            asked(&["--db", "x", "reorder", "--id", "7", "2", "1"]),
            Some(PlaylistChange::Reorder {
                id: "7".into(),
                order: vec!["2".into(), "1".into()],
            })
        );
    }

    #[test]
    fn a_flag_belongs_to_its_operation() {
        for bad in [
            &["--db", "x"][..],
            &["--db", "x", "move", "--id", "7"],
            &["list"],
            &["--db", "x", "list", "--id", "7"],
            &["--db", "x", "list", "7"],
            &["--db", "x", "create"],
            &["--db", "x", "create", "--name", "a", "--id", "7"],
            &["--db", "x", "create", "--name", "a", "--at", "-1"],
            &["--db", "x", "create", "--name", "a", "--at", "first"],
            &["--db", "x", "create", "--name", "a", "extra"],
            &["--db", "x", "create", "--name", "a", "--allow-duplicates"],
            &["--db", "x", "rename", "--id", "7"],
            &["--db", "x", "rename", "--name", "a"],
            &[
                "--db", "x", "rename", "--id", "7", "--name", "a", "--folder",
            ],
            &["--db", "x", "delete"],
            &["--db", "x", "delete", "--id", "7", "8"],
            &["--db", "x", "delete", "--id", "7", "--name", "a"],
            &["--db", "x", "add", "--id", "7"],
            &["--db", "x", "add", "1", "2"],
            &["--db", "x", "add", "--id", "7", "--parent", "3", "1"],
            &["--db", "x", "remove", "--id", "7"],
            &[
                "--db",
                "x",
                "remove",
                "--id",
                "7",
                "--allow-duplicates",
                "1",
            ],
            &["--db", "x", "reorder", "--id", "7"],
            &["--db", "x", "reorder", "--id", "7", "--at", "0", "1"],
            &["--db", "x", "add", "--id", "7", "--path-map", "a=b", "1"],
        ] {
            assert!(parse("playlist", &argv(bad)).is_err(), "{bad:?}");
        }
    }
}
