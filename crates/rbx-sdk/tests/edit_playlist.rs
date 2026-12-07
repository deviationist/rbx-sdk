//! `edit_playlist` on fixture libraries, the tree: a playlist and a folder
//! made at the top and in a folder, last and at an index (the siblings
//! numbered again), a rename (the same name too: written), a delete of a
//! playlist with entries and of a folder with nodes under it (all
//! tombstoned, the tracks live, the siblings' `Seq` kept). The holes
//! upstream's crate leaves to its app, refused first: a playlist or an
//! intelligent playlist as a parent; and a damaged tree (parents that
//! loop, a name not stored as text). A create at an index whose second
//! transaction fails: `failed`, the node it made named. The members: an
//! add (at the end, numbered on; a track there passed over, or added again
//! with duplicates allowed; nothing new writes nothing), a remove (every
//! copy, the rest numbered again; nothing found writes nothing), a reorder
//! (the named first, every entry written, the same order too); their holes
//! refused first (a folder or an intelligent playlist as the target, a
//! track named twice, a track held twice in a reorder, a track not live in
//! an add, entries upstream cannot read). The target guards, an error from
//! upstream's call, the JSON. After every write the copy is reopened and
//! `quick_check` passes. Feature `write`; every library is generated in a
//! temp folder.
#![cfg(feature = "write")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod edit_common;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;

use edit_common::{
    add_tracks, create, delete, edit_playlist, library, playlist_edited, playlist_failed,
    playlist_granted, playlist_refused, raw_sql, remove_tracks, rename, reorder, rows_by_id,
    tables_but, Lib,
};
use rbx_sdk::library::PlaylistKind;
use rbx_sdk::testing::{ids as playlist, LibrarySpec};
use rbx_sdk::{
    DeletedPlaylist, EditedPlaylist, ErrorKind, LibraryCopy, NewPlaylistKind, PlaylistNode,
    PlaylistOp, PlaylistRefusalReason, PlaylistValue, EDIT_SCHEMA_VERSION,
};

type Row = BTreeMap<String, Option<String>>;

/// The library still opens: a fresh private copy passes `quick_check`.
fn still_opens(lib: &Lib) -> LibraryCopy {
    let copy = lib.copy();
    assert_eq!(copy.quick_check().unwrap(), ["ok"]);
    copy
}

/// The update counter (`agentRegistry.localUpdateCount`).
fn counter(copy: &LibraryCopy) -> i64 {
    let tables = copy.tables().unwrap();
    let t = tables.iter().find(|t| t.name == "agentRegistry").unwrap();
    let key = t.columns.iter().position(|c| c == "registry_id").unwrap();
    let value = t.columns.iter().position(|c| c == "int_1").unwrap();
    t.rows
        .iter()
        .find(|r| r[key].as_deref() == Some("localUpdateCount"))
        .and_then(|r| r[value].as_deref())
        .unwrap()
        .parse()
        .unwrap()
}

/// The columns of a row that differ between two reads, sorted.
fn moved(before: &Row, after: &Row) -> Vec<String> {
    let mut out: Vec<String> = after
        .iter()
        .filter(|(c, v)| before[c.as_str()] != **v)
        .map(|(c, _)| c.clone())
        .collect();
    out.sort();
    out
}

/// The live children of `parent` (`root` for the top) as `(ID, Seq)`, in
/// upstream's order (`Seq`, then `ID`).
fn children(copy: &LibraryCopy, parent: &str) -> Vec<(String, String)> {
    let mut out: Vec<(i64, String, String)> = rows_by_id(copy, "djmdPlaylist")
        .into_iter()
        .filter(|(_, r)| {
            r["ParentID"].as_deref() == Some(parent)
                && r["rb_local_deleted"].as_deref() == Some("0")
        })
        .map(|(id, r)| {
            let seq = r["Seq"].clone().unwrap();
            (seq.parse().unwrap(), id, seq)
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, id, seq)| (id, seq)).collect()
}

/// The node with this id, as the library reads show it.
fn node(copy: &LibraryCopy, id: &str) -> Option<PlaylistNode> {
    copy.playlists(false).into_iter().find(|n| n.id == id)
}

/// A playlist's member ids, in its order, as the library reads give them.
fn members(copy: &LibraryCopy, id: &str) -> Vec<String> {
    node_with_members(copy, id).track_ids.unwrap()
}

fn node_with_members(copy: &LibraryCopy, id: &str) -> PlaylistNode {
    copy.playlists(true)
        .into_iter()
        .find(|p| p.id == id)
        .unwrap()
}

/// The ids and names of the tree as the reads show it, depth first.
fn tree(copy: &LibraryCopy) -> Vec<(String, Vec<String>)> {
    copy.playlists(false)
        .into_iter()
        .map(|n| (n.id, n.path))
        .collect()
}

fn at(path: &[&str]) -> Vec<String> {
    path.iter().map(ToString::to_string).collect()
}

fn edited_node(id: &str, name: &str, kind: PlaylistKind, path: &[&str]) -> EditedPlaylist {
    EditedPlaylist {
        id: id.into(),
        name: name.into(),
        kind,
        path: at(path),
    }
}

/// The library's folder lists `master.db` and `share` only.
fn listing(lib: &Lib) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(lib.folder())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A playlist at the top, last, and a folder in a folder, last; then a
/// playlist in the folder just made. Each is one new row, named and kinded
/// as asked, under its parent, after the others (`Seq` one past the
/// highest); the reads show it with its path; nothing else moves.
#[test]
fn a_playlist_and_a_folder_are_made_at_the_top_and_in_a_folder() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let start = lib.copy();
    let usn_before = counter(&start);
    let before = tree(&start);

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create("Late night", None, NewPlaylistKind::Playlist, None),
        &options,
    ));
    assert_eq!(e.schema_version, EDIT_SCHEMA_VERSION);
    assert_eq!(e.op, PlaylistOp::Create);
    let top = e.playlist.id.clone();
    assert_eq!(
        e.playlist,
        edited_node(&top, "Late night", PlaylistKind::Playlist, &["Late night"])
    );
    // Sets, Empty, Loose and Fast before it.
    assert_eq!(e.index, Some(4));
    assert!(e.changed);
    assert_eq!(e.rows, 1);
    assert_eq!((e.before.as_ref(), e.after.as_ref()), (None, None));
    assert_eq!(e.removed, None);
    assert_eq!(e.overridden_checks, None);
    let copy = still_opens(&lib);
    assert_eq!(
        children(&copy, "root"),
        [
            (playlist::SETS.to_string(), "1".to_string()),
            (playlist::EMPTY.into(), "2".into()),
            (playlist::LOOSE.into(), "3".into()),
            (playlist::FAST.into(), "4".into()),
            (top.clone(), "5".into()),
        ]
    );
    let row = &rows_by_id(&copy, "djmdPlaylist")[&top];
    assert_eq!(row["Attribute"].as_deref(), Some("0"));
    assert_eq!(row["Name"].as_deref(), Some("Late night"));
    assert_eq!(row["ImagePath"], None);
    assert_eq!(row["SmartList"], None);
    let usn: i64 = row["rb_local_usn"].as_deref().unwrap().parse().unwrap();
    assert!(usn > usn_before);
    assert_eq!(counter(&copy), usn);
    let shown = node(&copy, &top).unwrap();
    assert_eq!(
        (shown.parent_id, shown.kind, shown.path),
        (None, PlaylistKind::Playlist, at(&["Late night"]))
    );
    let mut want = before.clone();
    want.push((top.clone(), at(&["Late night"])));
    assert_eq!(tree(&copy), want);

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create("Crate", Some(playlist::SETS), NewPlaylistKind::Folder, None),
        &options,
    ));
    let folder = e.playlist.id.clone();
    assert_eq!(
        e.playlist,
        edited_node(&folder, "Crate", PlaylistKind::Folder, &["Sets", "Crate"])
    );
    assert_eq!((e.index, e.rows), (Some(2), 1));
    let copy = still_opens(&lib);
    assert_eq!(
        children(&copy, playlist::SETS),
        [
            (playlist::WARM_UP.to_string(), "1".to_string()),
            (playlist::PEAK.into(), "2".into()),
            (folder.clone(), "3".into()),
        ]
    );
    assert_eq!(
        rows_by_id(&copy, "djmdPlaylist")[&folder]["Attribute"].as_deref(),
        Some("1")
    );

    // A playlist in the folder just made: its first child, Seq 0.
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create("Inside", Some(&folder), NewPlaylistKind::Playlist, None),
        &options,
    ));
    let inside = e.playlist.id.clone();
    assert_eq!(
        e.playlist,
        edited_node(
            &inside,
            "Inside",
            PlaylistKind::Playlist,
            &["Sets", "Crate", "Inside"]
        )
    );
    assert_eq!((e.index, e.rows), (Some(0), 1));
    let copy = still_opens(&lib);
    assert_eq!(
        children(&copy, &folder),
        [(inside.clone(), "0".to_string())]
    );
    assert_eq!(
        node(&copy, &inside).unwrap().parent_id.as_deref(),
        Some(folder.as_str())
    );
    // The members of every playlist as they were.
    assert_eq!(
        members(&copy, playlist::WARM_UP),
        ["10000", "10001", "10000"]
    );
    assert_eq!(members(&copy, &inside), Vec::<String>::new());
}

/// At an index, as upstream's move numbers them: every child of the parent
/// 0 to n in the new order, each row written once more (its USN above the
/// counter before), the new node at the index. An index past the last puts
/// it last; the top of the tree counts its own children.
#[test]
fn at_an_index_the_siblings_are_numbered_again() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let start = lib.copy();
    let usn_before = counter(&start);
    let rows_before = rows_by_id(&start, "djmdPlaylist");

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create(
            "Between",
            Some(playlist::SETS),
            NewPlaylistKind::Playlist,
            Some(1),
        ),
        &options,
    ));
    let between = e.playlist.id.clone();
    assert_eq!(e.index, Some(1));
    // The new node and the two siblings, all written.
    assert_eq!(e.rows, 3);
    let copy = still_opens(&lib);
    assert_eq!(
        children(&copy, playlist::SETS),
        [
            (playlist::WARM_UP.to_string(), "0".to_string()),
            (between.clone(), "1".into()),
            (playlist::PEAK.into(), "2".into()),
        ]
    );
    let rows = rows_by_id(&copy, "djmdPlaylist");
    // Warm-up moves from 1 to 0; Peak stays 2, and is written all the same.
    for (id, want) in [
        (
            playlist::WARM_UP,
            &["Seq", "rb_local_usn", "updated_at"][..],
        ),
        (playlist::PEAK, &["rb_local_usn", "updated_at"]),
    ] {
        assert_eq!(moved(&rows_before[id], &rows[id]), want, "{id}");
        let usn: i64 = rows[id]["rb_local_usn"]
            .as_deref()
            .unwrap()
            .parse()
            .unwrap();
        assert!(usn > usn_before, "{id}");
    }
    for id in [
        playlist::SETS,
        playlist::EMPTY,
        playlist::LOOSE,
        playlist::FAST,
    ] {
        assert_eq!(rows[id], rows_before[id], "{id}");
    }
    let shown: Vec<String> = copy
        .playlists(false)
        .into_iter()
        .filter(|n| n.parent_id.as_deref() == Some(playlist::SETS))
        .map(|n| n.name)
        .collect();
    assert_eq!(shown, ["Warm-up", "Between", "Peak"]);

    // The top, first: every top node numbered again.
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create("First", None, NewPlaylistKind::Folder, Some(0)),
        &options,
    ));
    let first = e.playlist.id.clone();
    assert_eq!((e.index, e.rows), (Some(0), 5));
    let copy = still_opens(&lib);
    assert_eq!(
        children(&copy, "root"),
        [
            (first.clone(), "0".to_string()),
            (playlist::SETS.into(), "1".into()),
            (playlist::EMPTY.into(), "2".into()),
            (playlist::LOOSE.into(), "3".into()),
            (playlist::FAST.into(), "4".into()),
        ]
    );

    // Past the last: last, as upstream's move takes it; still numbered.
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create(
            "Far",
            Some(playlist::SETS),
            NewPlaylistKind::Playlist,
            Some(99),
        ),
        &options,
    ));
    let far = e.playlist.id.clone();
    assert_eq!((e.index, e.rows), (Some(3), 4));
    let copy = still_opens(&lib);
    assert_eq!(
        children(&copy, playlist::SETS),
        [
            (playlist::WARM_UP.to_string(), "0".to_string()),
            (between, "1".into()),
            (playlist::PEAK.into(), "2".into()),
            (far, "3".into()),
        ]
    );
    // An index on an empty folder: the first child, the one row.
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create(
            "Only",
            Some(playlist::EMPTY),
            NewPlaylistKind::Playlist,
            Some(0),
        ),
        &options,
    ));
    assert_eq!((e.index, e.rows), (Some(0), 1));
    assert_eq!(
        children(&still_opens(&lib), playlist::EMPTY),
        [(e.playlist.id, "0".to_string())]
    );
}

/// What a create may change (`docs/library-edits.md`, *What a playlist
/// edit may change*): one new `djmdPlaylist` row; with an index, `Seq`,
/// `rb_local_usn` and `updated_at` of the parent's other children; the
/// update counter. Every other row of every table, the share folder and
/// the folder's listing as they were.
#[test]
fn only_what_a_create_may_change_changes() {
    let lib = library(&LibrarySpec::default());
    fs::write(lib.share.join("PIONEER/keep.txt"), b"keep").unwrap();
    let share = edit_common::files_under(&lib.share);
    assert_eq!(listing(&lib), ["master.db", "share"]);
    let start = lib.copy();
    let changed = ["djmdPlaylist", "agentRegistry"];
    let others = tables_but(&start, &changed);
    let rows = rows_by_id(&start, "djmdPlaylist");

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create(
            "Made",
            Some(playlist::SETS),
            NewPlaylistKind::Folder,
            Some(0),
        ),
        &playlist_granted(),
    ));
    assert_eq!(listing(&lib), ["master.db", "share"]);
    let copy = still_opens(&lib);
    assert_eq!(tables_but(&copy, &changed), others);
    let now = rows_by_id(&copy, "djmdPlaylist");
    let new: Vec<&String> = now.keys().filter(|id| !rows.contains_key(*id)).collect();
    assert_eq!(new, [&e.playlist.id]);
    for (id, r) in &rows {
        // The new folder first: Warm-up and Peak keep 1 and 2, and are
        // written all the same.
        let want: &[&str] = if [playlist::WARM_UP, playlist::PEAK].contains(&id.as_str()) {
            &["rb_local_usn", "updated_at"]
        } else {
            &[]
        };
        assert_eq!(moved(r, &now[id]), want, "djmdPlaylist {id}");
    }
    let made = &now[&e.playlist.id];
    assert_eq!(made["rb_local_deleted"].as_deref(), Some("0"));
    assert_eq!(made["ParentID"].as_deref(), Some(playlist::SETS));
    assert_eq!(edit_common::files_under(&lib.share), share);
}

/// The hole upstream's crate leaves to its app: a parent that is a
/// playlist or an intelligent playlist. The crate would write the child
/// (`tests/edit_upstream_pins.rs`); the SDK refuses it first, `wrong_kind`,
/// with or without an index, and the copy's bytes are as they were.
#[test]
fn a_playlist_or_an_intelligent_playlist_is_not_a_parent() {
    let lib = library(&LibrarySpec::default());
    let before = lib.state();
    for (parent, says) in [
        (playlist::WARM_UP, "is a playlist, not a folder"),
        (playlist::LOOSE, "is a playlist, not a folder"),
        (playlist::FAST, "is an intelligent playlist, not a folder"),
    ] {
        for (kind, index) in [
            (NewPlaylistKind::Playlist, None),
            (NewPlaylistKind::Folder, Some(0)),
        ] {
            let r = playlist_refused(edit_playlist(
                &lib.master,
                &create("Child", Some(parent), kind, index),
                &playlist_granted(),
            ));
            assert_eq!(r.reason, PlaylistRefusalReason::WrongKind, "{}", r.message);
            assert!(r.message.contains(says), "{}", r.message);
            assert_eq!(r.op, PlaylistOp::Create);
            assert_eq!(r.parent.as_deref(), Some(parent));
            assert_eq!(r.id, None);
        }
    }
    assert_eq!(lib.state(), before, "the copy's bytes are as they were");
}

/// A parent that is not a live node: not there, deleted, or not a number
/// in its own decimal spelling (`010001` is not `10001`). `not_found`
/// before anything is written.
#[test]
fn a_parent_that_is_not_a_live_folder_is_not_found() {
    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE djmdPlaylist SET rb_local_deleted = 1 WHERE ID = '900004';",
    );
    let before = lib.state();
    for parent in [
        "424242",
        playlist::EMPTY,
        "x",
        "0900001",
        " 900001",
        "",
        "root",
    ] {
        let r = playlist_refused(edit_playlist(
            &lib.master,
            &create("Child", Some(parent), NewPlaylistKind::Playlist, None),
            &playlist_granted(),
        ));
        assert_eq!(
            r.reason,
            PlaylistRefusalReason::NotFound,
            "{parent:?}: {}",
            r.message
        );
        assert_eq!(r.parent.as_deref(), Some(parent));
    }
    assert_eq!(lib.state(), before);
}

/// A name upstream's app sends is stored as given: a sibling's name, any
/// script, slashes, a long one. One it never sends is refused,
/// `invalid_value`, for a create and a rename, with the copy's bytes as
/// they were: empty, a control character (a line break, a tab, NUL, DEL),
/// white space at either end (the app trims it).
#[test]
fn names_the_app_sends_are_stored_as_given_and_others_refused() {
    let lib = library(&LibrarySpec::default());
    let long = "Long ".repeat(200).trim_end().to_string();
    for name in [
        "Loose",
        "Caf\u{e9} \u{1F3B5}",
        "a/b\\c",
        "In  side",
        long.as_str(),
    ] {
        let e = playlist_edited(edit_playlist(
            &lib.master,
            &create(name, None, NewPlaylistKind::Playlist, None),
            &playlist_granted(),
        ));
        assert_eq!(e.playlist.name, name);
        assert_eq!(e.playlist.path, [name]);
        let copy = still_opens(&lib);
        assert_eq!(
            rows_by_id(&copy, "djmdPlaylist")[&e.playlist.id]["Name"].as_deref(),
            Some(name)
        );
    }
    let before = lib.state();
    for (name, says) in [
        ("", "is empty"),
        ("two\nlines", "holds a control character"),
        ("cr\r", "holds a control character"),
        ("tab\there", "holds a control character"),
        ("nul\0", "holds a control character"),
        ("del\u{7f}", "holds a control character"),
        (" padded", "begins or ends with white space"),
        ("padded ", "begins or ends with white space"),
        ("\u{a0}nbsp", "begins or ends with white space"),
    ] {
        for change in [
            create(name, Some(playlist::SETS), NewPlaylistKind::Folder, Some(0)),
            rename(playlist::LOOSE, name),
        ] {
            let r = playlist_refused(edit_playlist(&lib.master, &change, &playlist_granted()));
            assert_eq!(r.reason, PlaylistRefusalReason::InvalidValue, "{name:?}");
            assert!(r.message.contains(says), "{name:?}: {}", r.message);
        }
    }
    assert_eq!(lib.state(), before, "nothing written");
}

/// A rename: the name, before and after; the reads show it, and the paths
/// under a folder follow. The row is written, its USN above the counter
/// before, and only `Name` and its bookkeeping move. An intelligent
/// playlist can be renamed too.
#[test]
fn a_rename_names_the_node_and_the_paths_under_it() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let start = lib.copy();
    let usn_before = counter(&start);
    let rows = rows_by_id(&start, "djmdPlaylist");
    let changed = ["djmdPlaylist", "agentRegistry"];
    let others = tables_but(&start, &changed);

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &rename(playlist::SETS, "Gigs"),
        &options,
    ));
    assert_eq!(e.op, PlaylistOp::Rename);
    assert_eq!(
        e.playlist,
        edited_node(playlist::SETS, "Gigs", PlaylistKind::Folder, &["Gigs"])
    );
    assert_eq!(e.before, Some(PlaylistValue::Name("Sets".into())));
    assert_eq!(e.after, Some(PlaylistValue::Name("Gigs".into())));
    assert!(e.changed);
    assert_eq!((e.rows, e.index, e.removed.as_ref()), (1, None, None));
    let copy = still_opens(&lib);
    assert_eq!(tables_but(&copy, &changed), others);
    let now = rows_by_id(&copy, "djmdPlaylist");
    for (id, r) in &rows {
        let want: &[&str] = if id == playlist::SETS {
            &["Name", "rb_local_usn", "updated_at"]
        } else {
            &[]
        };
        assert_eq!(moved(r, &now[id]), want, "djmdPlaylist {id}");
    }
    let usn: i64 = now[playlist::SETS]["rb_local_usn"]
        .as_deref()
        .unwrap()
        .parse()
        .unwrap();
    assert!(usn > usn_before);
    assert_eq!(
        node(&copy, playlist::WARM_UP).unwrap().path,
        at(&["Gigs", "Warm-up"])
    );
    assert_eq!(
        node(&copy, playlist::PEAK).unwrap().path,
        at(&["Gigs", "Peak"])
    );

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &rename(playlist::FAST, "Quick"),
        &options,
    ));
    assert_eq!(
        e.playlist,
        edited_node(playlist::FAST, "Quick", PlaylistKind::Smart, &["Quick"])
    );
    let copy = still_opens(&lib);
    // The rule is the smart playlist's own, untouched.
    assert_eq!(
        rows_by_id(&copy, "djmdPlaylist")[playlist::FAST]["SmartList"],
        rows[playlist::FAST]["SmartList"]
    );
    // An empty name is one upstream's app never sends.
    let r = playlist_refused(edit_playlist(
        &lib.master,
        &rename(playlist::LOOSE, ""),
        &options,
    ));
    assert_eq!(r.reason, PlaylistRefusalReason::InvalidValue);
}

/// A rename to the name the node has is not called, as upstream's app
/// calls nothing for it: `edited`, `changed: false`, `rows: 0`, and the
/// copy's bytes as they were (upstream's crate would write the row: the
/// pin `rename_with_undo_always_writes_the_row`).
#[test]
fn a_rename_to_the_name_it_has_writes_nothing() {
    let lib = library(&LibrarySpec::default());
    let before = lib.state();
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &rename(playlist::LOOSE, "Loose"),
        &playlist_granted(),
    ));
    assert!(!e.changed);
    assert_eq!(e.before, Some(PlaylistValue::Name("Loose".into())));
    assert_eq!(e.before, e.after);
    assert_eq!(e.rows, 0);
    assert_eq!(
        e.playlist,
        edited_node(playlist::LOOSE, "Loose", PlaylistKind::Playlist, &["Loose"])
    );
    assert_eq!(lib.state(), before, "the copy's bytes are as they were");
    still_opens(&lib);
}

/// A rename's node that is not a live node (not there, deleted, not a
/// number in its own spelling) is `not_found`; one whose name is not
/// stored as text (NULL, or a blob: `Name` has text affinity, so a number
/// is stored as text) is `invalid_value` (upstream's rename reads it as
/// text first and fails). Nothing is written.
#[test]
fn rename_refusals_write_nothing() {
    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE djmdPlaylist SET rb_local_deleted = 1 WHERE ID = '900004';
         UPDATE djmdPlaylist SET Name = NULL WHERE ID = '900005';
         UPDATE djmdPlaylist SET Name = X'5065616B' WHERE ID = '900003';",
    );
    let before = lib.state();
    for id in ["424242", playlist::EMPTY, "x", "0900001", ""] {
        let r = playlist_refused(edit_playlist(
            &lib.master,
            &rename(id, "New"),
            &playlist_granted(),
        ));
        assert_eq!(
            r.reason,
            PlaylistRefusalReason::NotFound,
            "{id:?}: {}",
            r.message
        );
        assert_eq!((r.id.as_deref(), r.parent.as_ref()), (Some(id), None));
        assert_eq!(r.op, PlaylistOp::Rename);
    }
    for (id, says) in [
        (playlist::LOOSE, "stores its name as null"),
        (playlist::PEAK, "stores its name as blob"),
    ] {
        let r = playlist_refused(edit_playlist(
            &lib.master,
            &rename(id, "New"),
            &playlist_granted(),
        ));
        assert_eq!(
            r.reason,
            PlaylistRefusalReason::InvalidValue,
            "{}",
            r.message
        );
        assert!(r.message.contains(says), "{}", r.message);
    }
    assert_eq!(lib.state(), before);
}

/// A playlist with entries: its row and its three entries tombstoned, the
/// tracks still in the collection and in their other playlists, its
/// sibling's `Seq` kept. `removed` names it with its entries.
#[test]
fn a_playlist_goes_with_its_entries_and_the_tracks_stay() {
    let lib = library(&LibrarySpec::default());
    let start = lib.copy();
    let usn_before = counter(&start);
    let playlist_rows = rows_by_id(&start, "djmdPlaylist");
    let entries = rows_by_id(&start, "djmdSongPlaylist");
    let changed = ["djmdPlaylist", "djmdSongPlaylist", "agentRegistry"];
    let others = tables_but(&start, &changed);

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &delete(playlist::WARM_UP),
        &playlist_granted(),
    ));
    assert_eq!(e.op, PlaylistOp::Delete);
    let warm_up = edited_node(
        playlist::WARM_UP,
        "Warm-up",
        PlaylistKind::Playlist,
        &["Sets", "Warm-up"],
    );
    assert_eq!(e.playlist, warm_up);
    assert!(e.changed);
    // The node and its three entries.
    assert_eq!(e.rows, 4);
    assert_eq!(
        e.removed,
        Some(vec![DeletedPlaylist {
            id: warm_up.id.clone(),
            name: warm_up.name.clone(),
            kind: warm_up.kind,
            path: warm_up.path.clone(),
            track_count: 3,
        }])
    );
    assert_eq!((e.index, e.before.as_ref()), (None, None));

    let copy = still_opens(&lib);
    assert_eq!(tables_but(&copy, &changed), others);
    assert_eq!(copy.info().tracks, 12, "the tracks stay in the collection");
    assert!(node(&copy, playlist::WARM_UP).is_none());
    assert_eq!(
        copy.track("10000")
            .unwrap()
            .playlists
            .into_iter()
            .map(|p| p.name)
            .collect::<Vec<_>>(),
        ["Fast"]
    );
    let now = rows_by_id(&copy, "djmdPlaylist");
    let mut usns = Vec::new();
    for (id, r) in &playlist_rows {
        if id == playlist::WARM_UP {
            assert_eq!(
                moved(r, &now[id]),
                ["rb_local_deleted", "rb_local_usn", "updated_at"]
            );
            assert_eq!(now[id]["rb_local_deleted"].as_deref(), Some("1"));
            usns.push(now[id]["rb_local_usn"].clone().unwrap());
        } else {
            // Peak keeps Seq 2: no sibling is numbered again.
            assert_eq!(&now[id], r, "djmdPlaylist {id}");
        }
    }
    let entries_now = rows_by_id(&copy, "djmdSongPlaylist");
    for (id, r) in &entries {
        if r["PlaylistID"].as_deref() == Some(playlist::WARM_UP) {
            assert_eq!(
                moved(r, &entries_now[id]),
                ["rb_local_deleted", "rb_local_usn", "updated_at"],
                "{id}"
            );
            usns.push(entries_now[id]["rb_local_usn"].clone().unwrap());
        } else {
            assert_eq!(&entries_now[id], r, "djmdSongPlaylist {id}");
        }
    }
    // Upstream gives the node's entries one USN together, then the node
    // its own, above it; the counter ends at the node's.
    let mut usns: Vec<i64> = usns.iter().map(|u| u.parse().unwrap()).collect();
    let node_usn = usns.remove(0);
    assert!(usns.iter().all(|&u| u == usns[0]), "{usns:?}");
    assert!(usns[0] > usn_before && node_usn == usns[0] + 1);
    assert_eq!(counter(&copy), node_usn);
    assert_eq!(
        members(&copy, playlist::PEAK),
        ["10007", "10010", "10002", "10005"]
    );
}

/// A folder with a folder and playlists under it: every node under it and
/// every entry of each tombstoned, `removed` in the order of the tree (the
/// folder first), the tracks live, the other top nodes' `Seq` kept. An
/// empty folder and an intelligent playlist go with no entries.
#[test]
fn a_folder_goes_with_everything_under_it() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let inner = playlist_edited(edit_playlist(
        &lib.master,
        &create("Inner", Some(playlist::SETS), NewPlaylistKind::Folder, None),
        &options,
    ))
    .playlist
    .id;
    let deep = playlist_edited(edit_playlist(
        &lib.master,
        &create("Deep", Some(&inner), NewPlaylistKind::Playlist, None),
        &options,
    ))
    .playlist
    .id;
    let start = still_opens(&lib);
    let rows = rows_by_id(&start, "djmdPlaylist");
    let entries = rows_by_id(&start, "djmdSongPlaylist");

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &delete(playlist::SETS),
        &options,
    ));
    let removed: Vec<(String, Vec<String>, usize)> = e
        .removed
        .clone()
        .unwrap()
        .into_iter()
        .map(|n| (n.id, n.path, n.track_count))
        .collect();
    assert_eq!(
        removed,
        [
            (playlist::SETS.to_string(), at(&["Sets"]), 0),
            (playlist::WARM_UP.into(), at(&["Sets", "Warm-up"]), 3),
            (playlist::PEAK.into(), at(&["Sets", "Peak"]), 4),
            (inner.clone(), at(&["Sets", "Inner"]), 0),
            (deep.clone(), at(&["Sets", "Inner", "Deep"]), 0),
        ]
    );
    // Five nodes and seven entries.
    assert_eq!(e.rows, 12);
    let copy = still_opens(&lib);
    assert_eq!(copy.info().tracks, 12);
    assert_eq!(
        tree(&copy),
        [
            (playlist::EMPTY.to_string(), at(&["Empty"])),
            (playlist::LOOSE.into(), at(&["Loose"])),
            (playlist::FAST.into(), at(&["Fast"])),
        ]
    );
    let now = rows_by_id(&copy, "djmdPlaylist");
    let gone = [
        playlist::SETS,
        playlist::WARM_UP,
        playlist::PEAK,
        inner.as_str(),
        deep.as_str(),
    ];
    for (id, r) in &rows {
        if gone.contains(&id.as_str()) {
            assert_eq!(now[id]["rb_local_deleted"].as_deref(), Some("1"), "{id}");
            assert_eq!(now[id]["Seq"], r["Seq"], "{id}");
        } else {
            assert_eq!(&now[id], r, "{id}");
        }
    }
    let entries_now = rows_by_id(&copy, "djmdSongPlaylist");
    for (id, r) in &entries {
        let under =
            [playlist::WARM_UP, playlist::PEAK].contains(&r["PlaylistID"].as_deref().unwrap());
        let want = if under { "1" } else { "0" };
        assert_eq!(
            entries_now[id]["rb_local_deleted"].as_deref(),
            Some(want),
            "{id}"
        );
    }

    // An empty folder, and an intelligent playlist (no entries of its own).
    for (id, kind) in [
        (playlist::EMPTY, PlaylistKind::Folder),
        (playlist::FAST, PlaylistKind::Smart),
    ] {
        let e = playlist_edited(edit_playlist(&lib.master, &delete(id), &options));
        assert_eq!(e.playlist.kind, kind);
        assert_eq!(e.rows, 1);
        assert_eq!(e.removed.unwrap()[0].track_count, 0);
    }
    let copy = still_opens(&lib);
    assert_eq!(tree(&copy), [(playlist::LOOSE.to_string(), at(&["Loose"]))]);
    assert_eq!(copy.info().tracks, 12);
}

/// A delete's node that is not a live node is `not_found`, nothing
/// written; a second delete of the same node too.
#[test]
fn a_delete_of_what_is_not_there_is_not_found() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    playlist_edited(edit_playlist(
        &lib.master,
        &delete(playlist::LOOSE),
        &options,
    ));
    let before = lib.state();
    for id in [playlist::LOOSE, "424242", "x", "0900002", ""] {
        let r = playlist_refused(edit_playlist(&lib.master, &delete(id), &options));
        assert_eq!(
            r.reason,
            PlaylistRefusalReason::NotFound,
            "{id:?}: {}",
            r.message
        );
        assert_eq!(r.id.as_deref(), Some(id));
        assert_eq!(r.op, PlaylistOp::Delete);
    }
    assert_eq!(lib.state(), before);
}

/// A damaged tree: a folder that is its own parent (the reads show it at
/// the top), a node under it, two folders each the other's parent (the
/// reads cannot show them), a folder with no `ParentID` and one whose
/// `ParentID` is a blob (the reads show both at the top). Refused where
/// upstream's call would not survive it, the copy's bytes as they were: a
/// delete of the folder that is its own parent (upstream's walk of what is
/// under it would never end), a create at an index under it or under a
/// folder whose `ParentID` is not text (upstream's move walks the parents
/// and fails after making the node): `invalid_value`. A node the reads
/// cannot show: `not_found`. The rest goes ahead: a rename, a create last,
/// the delete of the node under it.
#[test]
fn a_damaged_tree_is_refused_where_upstream_would_not_survive_it() {
    let lib = library(&LibrarySpec::default());
    let stamp = "'2026-01-01 00:00:00.000 +00:00'";
    raw_sql(
        &lib,
        &format!(
            "UPDATE djmdPlaylist SET ParentID = '900004' WHERE ID = '900004';
             INSERT INTO djmdPlaylist (ID, Seq, Name, Attribute, ParentID, UUID, \
                 rb_local_deleted, rb_local_usn, created_at, updated_at) VALUES \
                 ('700001', 1, 'A', 1, '700002', 'loop-a', 0, 1000, {stamp}, {stamp}), \
                 ('700002', 1, 'B', 1, '700001', 'loop-b', 0, 1000, {stamp}, {stamp}), \
                 ('700003', 1, 'C', 0, '900004', 'loop-c', 0, 1000, {stamp}, {stamp}), \
                 ('700004', 7, 'D', 1, NULL, 'no-parent', 0, 1000, {stamp}, {stamp}), \
                 ('700005', 8, 'E', 1, X'726F6F74', 'blob-parent', 0, 1000, {stamp}, {stamp});"
        ),
    );
    let before = lib.state();
    let options = playlist_granted();
    for (change, says) in [
        (
            delete(playlist::EMPTY),
            "the playlist tree loops under `900004`",
        ),
        (
            create(
                "x",
                Some(playlist::EMPTY),
                NewPlaylistKind::Playlist,
                Some(0),
            ),
            "its parents (900004 -> 900004) come back instead of reaching the top",
        ),
        (
            create("x", Some("700003"), NewPlaylistKind::Playlist, Some(0)),
            "is a playlist, not a folder",
        ),
        (
            create("x", Some("700004"), NewPlaylistKind::Folder, Some(1)),
            "its parents (700004) reach a row whose ParentID is not text",
        ),
        (
            create("x", Some("700005"), NewPlaylistKind::Folder, Some(0)),
            "its parents (700005) reach a row whose ParentID is not text",
        ),
    ] {
        let r = playlist_refused(edit_playlist(&lib.master, &change, &options));
        let want = if says.contains("not a folder") {
            PlaylistRefusalReason::WrongKind
        } else {
            PlaylistRefusalReason::InvalidValue
        };
        assert_eq!(r.reason, want, "{change:?}: {}", r.message);
        assert!(r.message.contains(says), "{}", r.message);
    }
    for change in [
        delete("700001"),
        rename("700002", "x"),
        create("x", Some("700001"), NewPlaylistKind::Folder, None),
    ] {
        let r = playlist_refused(edit_playlist(&lib.master, &change, &options));
        assert_eq!(
            r.reason,
            PlaylistRefusalReason::NotFound,
            "{change:?}: {}",
            r.message
        );
        assert!(
            r.message
                .contains("is not one node of the tree the library reads show"),
            "{}",
            r.message
        );
    }
    assert_eq!(lib.state(), before, "nothing written");

    // What upstream survives goes ahead and reads back.
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &rename(playlist::EMPTY, "Selfish"),
        &options,
    ));
    assert_eq!(e.playlist.path, ["Selfish"]);
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create(
            "Last",
            Some(playlist::EMPTY),
            NewPlaylistKind::Playlist,
            None,
        ),
        &options,
    ));
    // Upstream counts the folder among its own children (its `ParentID` is
    // itself): C, the folder, then the new node.
    assert_eq!(
        (e.index, e.playlist.path.clone()),
        (Some(2), at(&["Selfish", "Last"]))
    );
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create("Under D", Some("700004"), NewPlaylistKind::Playlist, None),
        &options,
    ));
    assert_eq!(e.playlist.path, ["D", "Under D"]);
    let e = playlist_edited(edit_playlist(&lib.master, &delete("700003"), &options));
    assert_eq!(e.rows, 1);
    playlist_edited(edit_playlist(
        &lib.master,
        &delete(playlist::SETS),
        &options,
    ));
    still_opens(&lib);
}

/// A create at an index is two upstream transactions: the node, then its
/// move to the index. With the update counter one short of its maximum the
/// first takes the last USN and the move overflows after the node is made:
/// `failed`, `library_changed: true`, the outcome's `id` the node made,
/// which the copy holds last under the parent; the copy still opens.
#[test]
fn a_create_whose_move_fails_names_the_node_it_made() {
    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE agentRegistry SET int_1 = 9223372036854775806 \
         WHERE registry_id = 'localUpdateCount';",
    );
    let f = playlist_failed(edit_playlist(
        &lib.master,
        &create(
            "Late",
            Some(playlist::SETS),
            NewPlaylistKind::Playlist,
            Some(0),
        ),
        &playlist_granted(),
    ));
    assert!(f.library_changed);
    assert_eq!(f.error.kind, ErrorKind::Internal);
    assert_eq!(f.op, PlaylistOp::Create);
    assert_eq!(f.parent.as_deref(), Some(playlist::SETS));
    let made = f.id.clone().expect("the node made is named");
    assert_eq!(
        f.error.message,
        format!(
            "creating the playlist: upstream refused: local update counter overflow; the copy \
             holds the new node `{made}`, last under `900001`, not at index 0: upstream made it, \
             then failed to move it there (the create is partial)"
        )
    );
    let copy = still_opens(&lib);
    assert_eq!(
        children(&copy, playlist::SETS),
        [
            (playlist::WARM_UP.to_string(), "1".to_string()),
            (playlist::PEAK.into(), "2".into()),
            (made.clone(), "3".into()),
        ]
    );
    assert_eq!(node(&copy, &made).unwrap().name, "Late");
    assert_eq!(
        counter(&copy),
        i64::MAX,
        "the first transaction took the last USN"
    );
}

/// A parent with 256 rows or more from it up (it included) is past what
/// upstream's move walks: a create at an index under it would fail after
/// the node is made, so it is refused, `invalid_value`, nothing written.
/// 255 rows walk; without an index nothing is walked, and the same parent
/// takes the node.
#[test]
fn a_parent_deeper_than_upstreams_walk_takes_no_index() {
    let lib = library(&LibrarySpec::default());
    let stamp = "'2026-01-01 00:00:00.000 +00:00'";
    let mut sql = String::from("BEGIN;\n");
    let depth = 256;
    for level in 1..=depth {
        let parent = if level == 1 {
            "root".to_string()
        } else {
            format!("{}", 600_000 + level - 1)
        };
        writeln!(
            sql,
            "INSERT INTO djmdPlaylist (ID, Seq, Name, Attribute, ParentID, UUID, \
             rb_local_deleted, rb_local_usn, created_at, updated_at) VALUES \
             ('{}', 9, 'L{level}', 1, '{parent}', 'deep-{level}', 0, 1000, {stamp}, {stamp});",
            600_000 + level
        )
        .unwrap();
    }
    sql.push_str("COMMIT;\n");
    raw_sql(&lib, &sql);
    let deepest = format!("{}", 600_000 + depth);
    let above = format!("{}", 600_000 + depth - 1);
    assert_eq!(
        node(&still_opens(&lib), &deepest).unwrap().path.len(),
        depth
    );
    let before = lib.state();
    let r = playlist_refused(edit_playlist(
        &lib.master,
        &create("Late", Some(&deepest), NewPlaylistKind::Playlist, Some(0)),
        &playlist_granted(),
    ));
    assert_eq!(
        r.reason,
        PlaylistRefusalReason::InvalidValue,
        "{}",
        r.message
    );
    assert!(
        r.message
            .contains("it and the rows above it number 256 or more"),
        "{}",
        r.message
    );
    assert_eq!(lib.state(), before, "nothing written");
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create("Walks", Some(&above), NewPlaylistKind::Playlist, Some(0)),
        &playlist_granted(),
    ));
    assert_eq!((e.index, e.playlist.path.len()), (Some(0), depth));
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &create("Last", Some(&deepest), NewPlaylistKind::Playlist, None),
        &playlist_granted(),
    ));
    assert_eq!((e.index, e.playlist.path.len()), (Some(0), depth + 1));
    still_opens(&lib);
}

/// An error from upstream's call itself (step 7), end to end: an update
/// counter at its maximum makes upstream refuse inside its transaction
/// (`local update counter overflow`). Each change is `failed`, `internal`,
/// `library_changed: true` (the SDK cannot tell where inside the
/// transaction upstream stopped); a create's says the copy holds no new
/// node. Upstream's transaction rolled back, so every table is as it was.
#[test]
fn an_error_from_upstreams_call_says_the_library_may_have_changed() {
    for (change, says) in [
        (
            create("New", Some(playlist::SETS), NewPlaylistKind::Playlist, None),
            "creating the playlist: upstream refused: local update counter overflow; the copy \
             holds no new node under `900001`",
        ),
        (
            create("New", None, NewPlaylistKind::Folder, Some(1)),
            "creating the folder: upstream refused: local update counter overflow; the copy \
             holds no new node under the top of the tree",
        ),
        (
            rename(playlist::PEAK, "New"),
            "renaming the playlist or folder: upstream refused: local update counter overflow",
        ),
        (
            delete(playlist::SETS),
            "deleting the playlist or folder: upstream refused: local update counter overflow",
        ),
    ] {
        let lib = library(&LibrarySpec::default());
        raw_sql(
            &lib,
            "UPDATE agentRegistry SET int_1 = 9223372036854775807 \
             WHERE registry_id = 'localUpdateCount';",
        );
        let before = tables_but(&lib.copy(), &[]);
        let f = playlist_failed(edit_playlist(&lib.master, &change, &playlist_granted()));
        assert_eq!(f.error.kind, ErrorKind::Internal, "{}", f.error.message);
        assert!(f.library_changed);
        assert_eq!(f.error.message, says);
        assert_eq!(f.op, change.op());
        if matches!(change, rbx_sdk::PlaylistChange::Create { .. }) {
            assert_eq!(f.id, None, "no node made");
        }
        assert_eq!(listing(&lib), ["master.db", "share"]);
        let copy = still_opens(&lib);
        assert_eq!(tables_but(&copy, &[]), before);
    }
}

/// The target guards, as for the other edits: a library in use (each
/// sidecar file of the database, any size), two hard links, a link, a
/// folder, nothing there. Each refused before anything is written, and
/// before the change's own refusals.
#[test]
fn the_target_guards_and_a_library_in_use() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let folder = lib.folder();
    let before = lib.state();
    let changes = [
        create("New", None, NewPlaylistKind::Playlist, None),
        create("New", Some("x"), NewPlaylistKind::Playlist, None),
        rename(playlist::LOOSE, "New"),
        delete("424242"),
        add_tracks(playlist::LOOSE, &["10006"], false),
        add_tracks(playlist::SETS, &["x", "x"], true),
        remove_tracks(playlist::WARM_UP, &["10000"]),
        reorder(playlist::WARM_UP, &["10001"]),
    ];
    for name in [
        "master.db-wal",
        "master.db-shm",
        "master.db-journal",
        "MASTER.db-journal",
    ] {
        for bytes in [&b""[..], b"not empty"] {
            fs::write(folder.join(name), bytes).unwrap();
            for change in &changes {
                let r = playlist_refused(edit_playlist(&lib.master, change, &options));
                assert_eq!(
                    r.reason,
                    PlaylistRefusalReason::NotAtRest,
                    "{name} {change:?}: {}",
                    r.message
                );
                assert!(r.message.contains(name), "{}", r.message);
                assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
            }
            fs::remove_file(folder.join(name)).unwrap();
            assert_eq!(lib.state(), before, "{name}");
        }
    }

    let link = lib.root.path().join("hard.db");
    fs::hard_link(&lib.master, &link).unwrap();
    let r = playlist_refused(edit_playlist(&lib.master, &changes[0], &options));
    assert_eq!(
        r.reason,
        PlaylistRefusalReason::TargetUnsafe,
        "{}",
        r.message
    );
    assert!(r.message.contains("2 hard links"), "{}", r.message);
    fs::remove_file(&link).unwrap();

    let elsewhere = lib.root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let linked = elsewhere.join("master.db");
    std::os::unix::fs::symlink(&lib.master, &linked).unwrap();
    for target in [linked, elsewhere.clone(), elsewhere.join("none.db")] {
        for change in &changes {
            let r = playlist_refused(edit_playlist(&target, change, &options));
            assert_eq!(
                r.reason,
                PlaylistRefusalReason::TargetUnsafe,
                "{}",
                r.message
            );
        }
    }
    assert_eq!(lib.state(), before, "the library is untouched");
}

/// A playlist edit writes no share folder, so it needs none, and makes
/// none.
#[test]
fn no_share_folder_is_needed_or_made() {
    let lib = library(&LibrarySpec::default());
    fs::remove_dir_all(&lib.share).unwrap();
    let options = playlist_granted();
    let id = playlist_edited(edit_playlist(
        &lib.master,
        &create("New", None, NewPlaylistKind::Playlist, Some(0)),
        &options,
    ))
    .playlist
    .id;
    playlist_edited(edit_playlist(
        &lib.master,
        &rename(&id, "Renamed"),
        &options,
    ));
    playlist_edited(edit_playlist(&lib.master, &delete(&id), &options));
    assert!(!lib.share.exists());
    still_opens(&lib);
}

/// The outcomes' JSON, each change.
#[test]
fn the_json_of_each_change() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let made = edit_playlist(
        &lib.master,
        &create(
            "Crate",
            Some(playlist::SETS),
            NewPlaylistKind::Folder,
            Some(1),
        ),
        &options,
    );
    let rbx_sdk::PlaylistOutcome::Edited(e) = &made else {
        panic!("expected edited, got {made:#?}");
    };
    let id = e.playlist.id.clone();
    assert_eq!(
        serde_json::to_value(&made).unwrap(),
        serde_json::json!({
            "status": "edited", "schema_version": 1, "op": "create",
            "playlist": { "id": id, "name": "Crate", "kind": "folder", "path": ["Sets", "Crate"] },
            "changed": true, "rows": 3, "index": 1, "overridden_checks": null,
        })
    );
    let renamed = edit_playlist(&lib.master, &rename(&id, "Box"), &options);
    assert_eq!(
        serde_json::to_value(&renamed).unwrap(),
        serde_json::json!({
            "status": "edited", "schema_version": 1, "op": "rename",
            "playlist": { "id": id, "name": "Box", "kind": "folder", "path": ["Sets", "Box"] },
            "changed": true, "rows": 1, "before": "Crate", "after": "Box",
            "overridden_checks": null,
        })
    );
    let deleted = edit_playlist(&lib.master, &delete(playlist::SETS), &options);
    assert_eq!(
        serde_json::to_value(&deleted).unwrap(),
        serde_json::json!({
            "status": "edited", "schema_version": 1, "op": "delete",
            "playlist": { "id": "900001", "name": "Sets", "kind": "folder", "path": ["Sets"] },
            "changed": true, "rows": 11,
            "removed": [
                { "id": "900001", "name": "Sets", "kind": "folder", "path": ["Sets"], "track_count": 0 },
                { "id": "900002", "name": "Warm-up", "kind": "playlist", "path": ["Sets", "Warm-up"], "track_count": 3 },
                { "id": id, "name": "Box", "kind": "folder", "path": ["Sets", "Box"], "track_count": 0 },
                { "id": "900003", "name": "Peak", "kind": "playlist", "path": ["Sets", "Peak"], "track_count": 4 },
            ],
            "overridden_checks": null,
        })
    );
    let refused = edit_playlist(
        &lib.master,
        &create("x", Some(playlist::LOOSE), NewPlaylistKind::Playlist, None),
        &options,
    );
    let value = serde_json::to_value(&refused).unwrap();
    assert_eq!(value["status"], "refused");
    assert_eq!(value["op"], "create");
    assert_eq!(value["parent"], "900005");
    assert_eq!(value["reason"], "wrong_kind");
    assert!(value.get("id").is_none());
    let at_top = edit_playlist(
        &lib.master,
        &create("x", None, NewPlaylistKind::Playlist, None),
        &rbx_sdk::EditPlaylistOptions::default(),
    );
    let value = serde_json::to_value(&at_top).unwrap();
    assert_eq!(
        value,
        serde_json::json!({
            "status": "refused", "schema_version": 1, "op": "create",
            "reason": "read_only_mode",
            "message": "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)",
        })
    );
    still_opens(&lib);
}

/// Several changes on one copy, in order: each opens, writes and reads
/// back on its own, and the next sees the last.
#[test]
fn several_changes_on_one_copy() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let folder = playlist_edited(edit_playlist(
        &lib.master,
        &create("Gig", None, NewPlaylistKind::Folder, Some(0)),
        &options,
    ))
    .playlist
    .id;
    let set = playlist_edited(edit_playlist(
        &lib.master,
        &create("Set 1", Some(&folder), NewPlaylistKind::Playlist, None),
        &options,
    ))
    .playlist
    .id;
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &rename(&folder, "Gig 2026"),
        &options,
    ));
    assert_eq!(e.playlist.path, ["Gig 2026"]);
    assert_eq!(
        node(&still_opens(&lib), &set).unwrap().path,
        at(&["Gig 2026", "Set 1"])
    );
    let e = playlist_edited(edit_playlist(&lib.master, &delete(&folder), &options));
    assert_eq!(e.removed.unwrap().len(), 2);
    let copy = still_opens(&lib);
    assert!(node(&copy, &folder).is_none() && node(&copy, &set).is_none());
    assert_eq!(
        node_with_members(&copy, playlist::PEAK).track_count,
        4,
        "the other playlists as they were"
    );
}

// ----------------------------------------------------------------- members

/// A playlist's live entries as `(ContentID, TrackNo)`, by `TrackNo` then
/// `ID`.
fn entries(copy: &LibraryCopy, id: &str) -> Vec<(String, i64)> {
    let mut out: Vec<(i64, String, String)> = rows_by_id(copy, "djmdSongPlaylist")
        .into_iter()
        .filter(|(_, r)| {
            r["PlaylistID"].as_deref() == Some(id) && r["rb_local_deleted"].as_deref() == Some("0")
        })
        .map(|(entry, r)| {
            (
                r["TrackNo"].as_deref().unwrap().parse().unwrap(),
                entry,
                r["ContentID"].clone().unwrap(),
            )
        })
        .collect();
    out.sort();
    out.into_iter().map(|(no, _, track)| (track, no)).collect()
}

fn numbered(pairs: &[(&str, i64)]) -> Vec<(String, i64)> {
    pairs.iter().map(|(t, n)| ((*t).to_string(), *n)).collect()
}

fn tracks(list: &[&str]) -> PlaylistValue {
    PlaylistValue::Members(at(list))
}

/// The library is byte for byte as it was, and its folder lists as it did.
fn untouched(lib: &Lib, bytes: &[u8], what: &str) {
    assert_eq!(
        fs::read(&lib.master).unwrap(),
        bytes,
        "{what}: nothing written"
    );
    assert_eq!(listing(lib), ["master.db", "share"], "{what}");
}

/// An add: the tracks at the end of the playlist, in the order given,
/// numbered on from the last; a track it holds passed over; the reads show
/// the members. With duplicates allowed a track it holds is added again.
/// Nothing new: `changed: false`, `rows: 0`, nothing written.
#[test]
fn tracks_are_added_at_the_end_numbered_on() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let start = counter(&lib.copy());

    let e = playlist_edited(edit_playlist(
        &lib.master,
        &add_tracks(playlist::LOOSE, &["10006", "10003", "10007"], false),
        &options,
    ));
    assert_eq!(e.schema_version, EDIT_SCHEMA_VERSION);
    assert_eq!(e.op, PlaylistOp::AddTracks);
    assert_eq!(
        e.playlist,
        edited_node(playlist::LOOSE, "Loose", PlaylistKind::Playlist, &["Loose"])
    );
    assert!(e.changed);
    assert_eq!(e.rows, 2);
    assert_eq!(e.before, Some(tracks(&["10003", "10004"])));
    assert_eq!(e.after, Some(tracks(&["10003", "10004", "10006", "10007"])));
    assert_eq!((e.index, e.removed, e.not_in_playlist), (None, None, None));
    assert_eq!(e.already_in_playlist, Some(at(&["10003"])));
    assert_eq!(e.overridden_checks, None);
    let copy = still_opens(&lib);
    assert_eq!(
        entries(&copy, playlist::LOOSE),
        numbered(&[("10003", 1), ("10004", 2), ("10006", 3), ("10007", 4)])
    );
    assert_eq!(
        members(&copy, playlist::LOOSE),
        ["10003", "10004", "10006", "10007"]
    );
    assert!(counter(&copy) > start);

    // Duplicates allowed: added again, at the end.
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &add_tracks(playlist::LOOSE, &["10003"], true),
        &options,
    ));
    assert_eq!((e.changed, e.rows), (true, 1));
    assert_eq!(
        e.after,
        Some(tracks(&["10003", "10004", "10006", "10007", "10003"]))
    );
    assert_eq!(e.already_in_playlist, Some(vec![]));
    assert_eq!(
        entries(&still_opens(&lib), playlist::LOOSE).last(),
        Some(&("10003".to_string(), 5))
    );

    // Nothing new: nothing written.
    let bytes = fs::read(&lib.master).unwrap();
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &add_tracks(playlist::LOOSE, &["10006", "10004"], false),
        &options,
    ));
    assert_eq!((e.changed, e.rows), (false, 0));
    assert_eq!(e.before, e.after);
    assert_eq!(e.already_in_playlist, Some(at(&["10006", "10004"])));
    untouched(&lib, &bytes, "nothing new");

    // An empty playlist, made: numbered from 1. A track held twice
    // elsewhere is one track here.
    let made = playlist_edited(edit_playlist(
        &lib.master,
        &create("Fresh", None, NewPlaylistKind::Playlist, None),
        &options,
    ))
    .playlist
    .id;
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &add_tracks(&made, &["10000", "10011"], false),
        &options,
    ));
    assert_eq!((e.before, e.rows), (Some(tracks(&[])), 2));
    assert_eq!(
        entries(&still_opens(&lib), &made),
        numbered(&[("10000", 1), ("10011", 2)])
    );
}

/// A remove: every entry of each track out (both of a track held twice),
/// the rest numbered 1 to n in their order; `rows` counts the entries
/// taken out and those numbered again; a track not in the playlist is
/// named in `not_in_playlist`. Nothing found: `changed: false`, `rows: 0`,
/// nothing written.
#[test]
fn tracks_are_removed_every_copy_and_the_rest_numbered() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &remove_tracks(playlist::WARM_UP, &["10011", "10000"]),
        &options,
    ));
    assert_eq!(e.op, PlaylistOp::RemoveTracks);
    assert_eq!(e.playlist.id, playlist::WARM_UP);
    assert!(e.changed);
    // Two entries out, the one left numbered 1 (it was 2).
    assert_eq!(e.rows, 3);
    assert_eq!(e.before, Some(tracks(&["10000", "10001", "10000"])));
    assert_eq!(e.after, Some(tracks(&["10001"])));
    assert_eq!(e.not_in_playlist, Some(at(&["10011"])));
    let copy = still_opens(&lib);
    assert_eq!(entries(&copy, playlist::WARM_UP), numbered(&[("10001", 1)]));
    assert_eq!(members(&copy, playlist::WARM_UP), ["10001"]);
    assert_eq!(copy.info().tracks, 12, "the tracks stay in the collection");

    // The last entry: nothing numbered again.
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &remove_tracks(playlist::PEAK, &["10005"]),
        &options,
    ));
    assert_eq!((e.rows, e.not_in_playlist.clone()), (1, Some(vec![])));
    assert_eq!(e.after, Some(tracks(&["10007", "10010", "10002"])));

    // Nothing found: nothing written.
    let bytes = fs::read(&lib.master).unwrap();
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &remove_tracks(playlist::PEAK, &["10005", "10011"]),
        &options,
    ));
    assert_eq!((e.changed, e.rows), (false, 0));
    assert_eq!(e.not_in_playlist, Some(at(&["10005", "10011"])));
    untouched(&lib, &bytes, "nothing found");
}

/// A reorder: the tracks named first in that order, then the rest in their
/// order, numbered 1 to n; every entry written; a track not in the
/// playlist named in `not_in_playlist`. The same order again: `changed:
/// false`, every entry written all the same.
#[test]
fn a_reorder_puts_the_named_first_and_writes_every_entry() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &reorder(playlist::PEAK, &["10005", "10011", "10007"]),
        &options,
    ));
    assert_eq!(e.op, PlaylistOp::Reorder);
    assert!(e.changed);
    assert_eq!(e.rows, 4);
    assert_eq!(
        e.before,
        Some(tracks(&["10007", "10010", "10002", "10005"]))
    );
    assert_eq!(e.after, Some(tracks(&["10005", "10007", "10010", "10002"])));
    assert_eq!(e.not_in_playlist, Some(at(&["10011"])));
    let copy = still_opens(&lib);
    assert_eq!(
        entries(&copy, playlist::PEAK),
        numbered(&[("10005", 1), ("10007", 2), ("10010", 3), ("10002", 4)])
    );
    assert_eq!(
        members(&copy, playlist::PEAK),
        ["10005", "10007", "10010", "10002"]
    );

    let before = rows_by_id(&copy, "djmdSongPlaylist");
    let usn = counter(&copy);
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &reorder(playlist::PEAK, &["10005"]),
        &options,
    ));
    assert_eq!((e.changed, e.rows), (false, 4));
    assert_eq!(e.before, e.after);
    assert_eq!(e.not_in_playlist, Some(vec![]));
    let copy = still_opens(&lib);
    let now = rows_by_id(&copy, "djmdSongPlaylist");
    for (k, r) in &before {
        let want: &[&str] = if r["PlaylistID"].as_deref() == Some(playlist::PEAK) {
            &["rb_local_usn", "updated_at"]
        } else {
            &[]
        };
        assert_eq!(moved(r, &now[k]), want, "{k}");
    }
    assert!(counter(&copy) > usn, "written again");
}

/// What each member edit may change (`docs/library-edits.md`, *What a
/// playlist edit may change*): the playlist's `djmdSongPlaylist` rows and
/// the update counter. Every other table, every other playlist's entries,
/// the share folder and the folder's listing as they were.
#[test]
fn only_what_a_member_edit_may_change_changes() {
    for change in [
        add_tracks(playlist::PEAK, &["10011", "10007"], true),
        remove_tracks(playlist::PEAK, &["10010"]),
        reorder(playlist::PEAK, &["10002", "10010"]),
    ] {
        let lib = library(&LibrarySpec::default());
        fs::write(lib.share.join("PIONEER/keep.txt"), b"keep").unwrap();
        let share = edit_common::files_under(&lib.share);
        let start = lib.copy();
        let changed = ["djmdSongPlaylist", "agentRegistry"];
        let others = tables_but(&start, &changed);
        let entries_before = rows_by_id(&start, "djmdSongPlaylist");
        let e = playlist_edited(edit_playlist(&lib.master, &change, &playlist_granted()));
        assert!(e.changed, "{change:?}");
        assert_eq!(listing(&lib), ["master.db", "share"]);
        let copy = still_opens(&lib);
        assert_eq!(tables_but(&copy, &changed), others, "{change:?}");
        let now = rows_by_id(&copy, "djmdSongPlaylist");
        for (k, r) in &entries_before {
            if r["PlaylistID"].as_deref() != Some(playlist::PEAK) {
                assert_eq!(&now[k], r, "{change:?}: {k}");
            }
        }
        for (k, r) in &now {
            if !entries_before.contains_key(k) {
                assert_eq!(r["PlaylistID"].as_deref(), Some(playlist::PEAK), "{k}");
            }
        }
        assert_eq!(edit_common::files_under(&lib.share), share);
        // In agentRegistry, the update counter only.
        let registry = |copy: &LibraryCopy| {
            let tables = copy.tables().unwrap();
            let t = tables.iter().find(|t| t.name == "agentRegistry").unwrap();
            let key = t.columns.iter().position(|c| c == "registry_id").unwrap();
            t.rows
                .iter()
                .filter(|r| r[key].as_deref() != Some("localUpdateCount"))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(registry(&copy), registry(&start), "{change:?}");
    }
}

/// The holes upstream's crate leaves to its app, each refused first with
/// nothing written: a folder as the target (the crate writes under it), an
/// intelligent playlist (the crate refuses it too), a track named twice,
/// a reorder of a playlist that holds a track twice (Warm-up). And the
/// rest of the member refusals: a track not live in an add (all named,
/// nothing added), ids not in their decimal spelling, a playlist that is
/// not live.
#[test]
fn member_edits_refuse_first_what_the_app_never_sends() {
    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE djmdContent SET rb_local_deleted = 1 WHERE ID = '10008';
         UPDATE djmdPlaylist SET rb_local_deleted = 1 WHERE ID = '900004';",
    );
    let bytes = fs::read(&lib.master).unwrap();
    let options = playlist_granted();
    let cases = [
        (
            add_tracks(playlist::SETS, &["10006"], false),
            PlaylistRefusalReason::WrongKind,
            "the playlist `900001` (`Sets`) is a folder: only a playlist holds tracks",
        ),
        (
            remove_tracks(playlist::SETS, &["10006"]),
            PlaylistRefusalReason::WrongKind,
            "is a folder",
        ),
        (
            reorder(playlist::SETS, &["10006"]),
            PlaylistRefusalReason::WrongKind,
            "is a folder",
        ),
        (
            add_tracks(playlist::FAST, &["10006"], true),
            PlaylistRefusalReason::WrongKind,
            "the playlist `900006` (`Fast`) is an intelligent playlist: its tracks are its rule",
        ),
        (
            reorder(playlist::FAST, &["10006"]),
            PlaylistRefusalReason::WrongKind,
            "is an intelligent playlist",
        ),
        (
            add_tracks(playlist::LOOSE, &["10006", "10007", "10006"], true),
            PlaylistRefusalReason::InvalidValue,
            "tracks named more than once: `10006`",
        ),
        (
            remove_tracks(playlist::LOOSE, &["10003", "10003"]),
            PlaylistRefusalReason::InvalidValue,
            "tracks named more than once: `10003`",
        ),
        (
            reorder(playlist::PEAK, &["10002", "10002"]),
            PlaylistRefusalReason::InvalidValue,
            "tracks named more than once: `10002`",
        ),
        (
            reorder(playlist::WARM_UP, &["10001"]),
            PlaylistRefusalReason::InvalidValue,
            "the playlist `900002` holds tracks more than once: `10000`",
        ),
        (
            add_tracks(
                playlist::LOOSE,
                &["10006", "424242", "10008", "10007"],
                false,
            ),
            PlaylistRefusalReason::NotFound,
            "tracks that are not live in the collection: `424242`, `10008` (upstream refuses \
             the whole add for one); nothing is added",
        ),
        (
            remove_tracks(playlist::LOOSE, &["10003", "abc"]),
            PlaylistRefusalReason::NotFound,
            "track ids that are not numbers in their own decimal spelling: `abc`",
        ),
        (
            reorder("0900005", &["10003"]),
            PlaylistRefusalReason::NotFound,
            "the playlist `0900005` is not a number",
        ),
        (
            add_tracks("424242", &["10003"], false),
            PlaylistRefusalReason::NotFound,
            "the playlist `424242` is not a live playlist or folder",
        ),
        (
            remove_tracks(playlist::EMPTY, &["10003"]),
            PlaylistRefusalReason::NotFound,
            "the playlist `900004` is not a live playlist or folder",
        ),
    ];
    for (change, reason, says) in cases {
        let r = playlist_refused(edit_playlist(&lib.master, &change, &options));
        assert_eq!(r.reason, reason, "{change:?}: {}", r.message);
        assert!(r.message.contains(says), "{change:?}: {}", r.message);
        assert_eq!(r.op, change.op());
        let id = match &change {
            rbx_sdk::PlaylistChange::AddTracks { id, .. }
            | rbx_sdk::PlaylistChange::RemoveTracks { id, .. }
            | rbx_sdk::PlaylistChange::Reorder { id, .. } => id.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!((r.id, r.parent), (Some(id), None));
        untouched(&lib, &bytes, says);
    }
    // A remove from Warm-up, which holds a track twice, is taken.
    playlist_edited(edit_playlist(
        &lib.master,
        &remove_tracks(playlist::WARM_UP, &["10001"]),
        &options,
    ));
}

/// A member edit with no track: `failed`, `invalid_options`, nothing
/// looked at but the access (a missing library is not even found).
#[test]
fn a_member_edit_with_no_track_is_invalid_options() {
    let lib = library(&LibrarySpec::default());
    let bytes = fs::read(&lib.master).unwrap();
    for target in [lib.master.clone(), lib.folder().join("missing.db")] {
        for change in [
            add_tracks(playlist::LOOSE, &[], false),
            remove_tracks(playlist::LOOSE, &[]),
            reorder("x", &[]),
        ] {
            let f = playlist_failed(edit_playlist(&target, &change, &playlist_granted()));
            assert_eq!(
                f.error.kind,
                ErrorKind::InvalidOptions,
                "{}",
                f.error.message
            );
            assert!(
                f.error.message.starts_with("no tracks"),
                "{}",
                f.error.message
            );
            assert!(!f.library_changed);
            assert_eq!(f.op, change.op());
        }
    }
    untouched(&lib, &bytes, "no tracks");
}

/// A playlist upstream's member calls cannot read (they fail before they
/// write, pinned) is refused first, `invalid_value`, with nothing written:
/// a live entry whose `TrackNo` is NULL, text or a real, whose `ContentID`
/// is NULL, an entry (live or not) whose `ID` is NULL, a playlist whose
/// `Attribute` is NULL or text. Another playlist's damage is not this
/// one's.
#[test]
fn a_playlist_upstream_cannot_read_is_refused() {
    let stamp = "'2026-01-01 00:00:00.000 +00:00'";
    let null_id = format!(
        "INSERT INTO djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, rb_local_deleted, \
         rb_local_usn, created_at, updated_at) VALUES (NULL, '900003', '10009', 7, 1, 1000, \
         {stamp}, {stamp});"
    );
    for (damage, says) in [
        (
            "UPDATE djmdSongPlaylist SET TrackNo = NULL WHERE ID = 'fixture-song-900003-1';",
            "`fixture-song-900003-1` (TrackNo null)",
        ),
        (
            "UPDATE djmdSongPlaylist SET TrackNo = 'x' WHERE ID = 'fixture-song-900003-1';",
            "`fixture-song-900003-1` (TrackNo text)",
        ),
        (
            "UPDATE djmdSongPlaylist SET TrackNo = 2.5 WHERE ID = 'fixture-song-900003-1';",
            "`fixture-song-900003-1` (TrackNo real)",
        ),
        (
            "UPDATE djmdSongPlaylist SET ContentID = NULL WHERE ID = 'fixture-song-900003-2';",
            "`fixture-song-900003-2` (ContentID null)",
        ),
        (null_id.as_str(), "`NULL` (ID null)"),
        (
            "UPDATE djmdPlaylist SET Attribute = NULL WHERE ID = '900003';",
            "stores its Attribute as null",
        ),
        (
            "UPDATE djmdPlaylist SET Attribute = 'x' WHERE ID = '900003';",
            "stores its Attribute as text",
        ),
    ] {
        let lib = library(&LibrarySpec::default());
        raw_sql(&lib, damage);
        let bytes = fs::read(&lib.master).unwrap();
        for change in [
            add_tracks(playlist::PEAK, &["10006"], false),
            remove_tracks(playlist::PEAK, &["10007"]),
            reorder(playlist::PEAK, &["10002"]),
        ] {
            let r = playlist_refused(edit_playlist(&lib.master, &change, &playlist_granted()));
            assert_eq!(
                r.reason,
                PlaylistRefusalReason::InvalidValue,
                "{damage}: {}",
                r.message
            );
            assert!(r.message.contains(says), "{damage}: {}", r.message);
            untouched(&lib, &bytes, damage);
        }
        if !damage.contains("djmdPlaylist") {
            playlist_edited(edit_playlist(
                &lib.master,
                &add_tracks(playlist::LOOSE, &["10006"], false),
                &playlist_granted(),
            ));
        }
    }
}

/// A playlist numbered with a gap and with two entries on one number (a
/// damaged numbering): an add numbers on from the highest; a remove that
/// takes something out and a reorder number the playlist 1 to n, the two
/// that shared a number in either order, and read back. A reorder to the
/// order a gapped playlist has numbers it again too: `changed: false`,
/// every entry written. A remove that finds nothing (a track not held, a
/// track held only in a deleted entry), on a playlist with a gap and a tie
/// or numbered from 0, numbers nothing: `changed: false`, `rows: 0`, the
/// file as it was.
#[test]
fn a_damaged_numbering_is_numbered_again() {
    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE djmdSongPlaylist SET TrackNo = 9 WHERE ID = 'fixture-song-900003-3';
         UPDATE djmdSongPlaylist SET TrackNo = 1 WHERE ID = 'fixture-song-900003-1';",
    );
    let options = playlist_granted();
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &add_tracks(playlist::PEAK, &["10011"], false),
        &options,
    ));
    assert_eq!(e.rows, 1);
    let copy = still_opens(&lib);
    assert_eq!(
        entries(&copy, playlist::PEAK).last(),
        Some(&("10011".to_string(), 10))
    );
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &reorder(playlist::PEAK, &["10011"]),
        &options,
    ));
    assert_eq!(e.rows, 5);
    let now: Vec<i64> = entries(&still_opens(&lib), playlist::PEAK)
        .into_iter()
        .map(|(_, no)| no)
        .collect();
    assert_eq!(now, [1, 2, 3, 4, 5]);

    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE djmdSongPlaylist SET TrackNo = 1 WHERE ID = 'fixture-song-900003-1';
         UPDATE djmdSongPlaylist SET TrackNo = 7 WHERE ID = 'fixture-song-900003-3';",
    );
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &remove_tracks(playlist::PEAK, &["10002"]),
        &options,
    ));
    let mut after = match e.after {
        Some(PlaylistValue::Members(after)) => after,
        other => panic!("{other:?}"),
    };
    assert_eq!(after.pop().as_deref(), Some("10005"));
    after.sort();
    assert_eq!(after, ["10007", "10010"]);
    let now: Vec<i64> = entries(&still_opens(&lib), playlist::PEAK)
        .into_iter()
        .map(|(_, no)| no)
        .collect();
    assert_eq!(now, [1, 2, 3]);

    // The order it has, with a gap: numbered again, not changed.
    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE djmdSongPlaylist SET TrackNo = 9 WHERE ID = 'fixture-song-900003-3';",
    );
    let e = playlist_edited(edit_playlist(
        &lib.master,
        &reorder(playlist::PEAK, &["10007"]),
        &options,
    ));
    assert_eq!((e.changed, e.rows), (false, 4));
    assert_eq!(
        entries(&still_opens(&lib), playlist::PEAK),
        numbered(&[("10007", 1), ("10010", 2), ("10002", 3), ("10005", 4)])
    );

    // A remove that finds nothing numbers nothing again.
    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE djmdSongPlaylist SET TrackNo = 1 WHERE ID = 'fixture-song-900003-1';
         UPDATE djmdSongPlaylist SET TrackNo = 9 WHERE ID = 'fixture-song-900003-3';
         UPDATE djmdSongPlaylist SET rb_local_deleted = 1 WHERE ID = 'fixture-song-900003-2';
         UPDATE djmdSongPlaylist SET TrackNo = TrackNo - 1 WHERE PlaylistID = '900005';",
    );
    let bytes = fs::read(&lib.master).unwrap();
    for (playlist, tracks, not_in) in [
        (playlist::PEAK, &["10011"][..], &["10011"][..]),
        (playlist::PEAK, &["10002"], &["10002"]),
        (playlist::LOOSE, &["10011", "10000"], &["10011", "10000"]),
    ] {
        let e = playlist_edited(edit_playlist(
            &lib.master,
            &remove_tracks(playlist, tracks),
            &options,
        ));
        assert_eq!((e.changed, e.rows), (false, 0), "{playlist} {tracks:?}");
        assert_eq!(e.before, e.after);
        assert_eq!(e.not_in_playlist, Some(at(not_in)));
        untouched(&lib, &bytes, "a remove that finds nothing");
    }
    let copy = still_opens(&lib);
    assert_eq!(
        entries(&copy, playlist::PEAK),
        numbered(&[("10007", 1), ("10010", 1), ("10005", 9)])
    );
    assert_eq!(
        entries(&copy, playlist::LOOSE),
        numbered(&[("10003", 0), ("10004", 1)])
    );
}

/// The update counter at its maximum: upstream refuses inside its
/// transaction (`local update counter overflow`), a refusal the SDK does
/// not tell apart: `failed`, `internal`, `library_changed: true`. Every
/// table as it was.
#[test]
fn an_error_from_upstreams_member_call_says_the_library_may_have_changed() {
    for (change, says) in [
        (
            add_tracks(playlist::LOOSE, &["10006"], false),
            "adding the tracks to the playlist: upstream refused: local update counter overflow",
        ),
        (
            remove_tracks(playlist::LOOSE, &["10003"]),
            "removing the tracks from the playlist: upstream refused: local update counter \
             overflow",
        ),
        (
            reorder(playlist::LOOSE, &["10004"]),
            "reordering the playlist: upstream refused: local update counter overflow",
        ),
    ] {
        let lib = library(&LibrarySpec::default());
        raw_sql(
            &lib,
            "UPDATE agentRegistry SET int_1 = 9223372036854775807 \
             WHERE registry_id = 'localUpdateCount';",
        );
        let before = tables_but(&lib.copy(), &[]);
        let f = playlist_failed(edit_playlist(&lib.master, &change, &playlist_granted()));
        assert_eq!(f.error.kind, ErrorKind::Internal, "{}", f.error.message);
        assert!(f.library_changed);
        assert_eq!(f.error.message, says);
        assert_eq!(
            (f.op, f.id.as_deref()),
            (change.op(), Some(playlist::LOOSE))
        );
        assert_eq!(listing(&lib), ["master.db", "share"]);
        assert_eq!(tables_but(&still_opens(&lib), &[]), before);
    }
}

/// The member outcomes' JSON.
#[test]
fn the_json_of_each_member_change() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let added = edit_playlist(
        &lib.master,
        &add_tracks(playlist::LOOSE, &["10006", "10003"], false),
        &options,
    );
    assert_eq!(
        serde_json::to_value(&added).unwrap(),
        serde_json::json!({
            "status": "edited", "schema_version": 1, "op": "add_tracks",
            "playlist": { "id": "900005", "name": "Loose", "kind": "playlist", "path": ["Loose"] },
            "changed": true, "rows": 1,
            "before": ["10003", "10004"], "after": ["10003", "10004", "10006"],
            "already_in_playlist": ["10003"],
            "overridden_checks": null,
        })
    );
    let removed = edit_playlist(
        &lib.master,
        &remove_tracks(playlist::LOOSE, &["10003", "10011"]),
        &options,
    );
    assert_eq!(
        serde_json::to_value(&removed).unwrap(),
        serde_json::json!({
            "status": "edited", "schema_version": 1, "op": "remove_tracks",
            "playlist": { "id": "900005", "name": "Loose", "kind": "playlist", "path": ["Loose"] },
            "changed": true, "rows": 3,
            "before": ["10003", "10004", "10006"], "after": ["10004", "10006"],
            "not_in_playlist": ["10011"],
            "overridden_checks": null,
        })
    );
    let reordered = edit_playlist(&lib.master, &reorder(playlist::LOOSE, &["10004"]), &options);
    assert_eq!(
        serde_json::to_value(&reordered).unwrap(),
        serde_json::json!({
            "status": "edited", "schema_version": 1, "op": "reorder",
            "playlist": { "id": "900005", "name": "Loose", "kind": "playlist", "path": ["Loose"] },
            "changed": false, "rows": 2,
            "before": ["10004", "10006"], "after": ["10004", "10006"],
            "not_in_playlist": [],
            "overridden_checks": null,
        })
    );
    let refused = edit_playlist(
        &lib.master,
        &reorder(playlist::WARM_UP, &["10001"]),
        &options,
    );
    let value = serde_json::to_value(&refused).unwrap();
    assert_eq!(
        (
            &value["status"],
            &value["op"],
            &value["id"],
            &value["reason"]
        ),
        (
            &serde_json::json!("refused"),
            &serde_json::json!("reorder"),
            &serde_json::json!("900002"),
            &serde_json::json!("invalid_value")
        )
    );
    assert!(value.get("parent").is_none());
    for outcome in [added, removed, reordered, refused] {
        let back: rbx_sdk::PlaylistOutcome =
            serde_json::from_value(serde_json::to_value(&outcome).unwrap()).unwrap();
        assert_eq!(back, outcome);
    }
    still_opens(&lib);
}

/// Member edits and tree edits on one copy, in order: each sees the last.
#[test]
fn several_member_edits_on_one_copy() {
    let lib = library(&LibrarySpec::default());
    let options = playlist_granted();
    let folder = playlist_edited(edit_playlist(
        &lib.master,
        &create("Gig", None, NewPlaylistKind::Folder, None),
        &options,
    ))
    .playlist
    .id;
    let set = playlist_edited(edit_playlist(
        &lib.master,
        &create("Set 1", Some(&folder), NewPlaylistKind::Playlist, None),
        &options,
    ))
    .playlist
    .id;
    for change in [
        add_tracks(&set, &["10003", "10001", "10009", "10005"], false),
        reorder(&set, &["10009", "10005"]),
        remove_tracks(&set, &["10001"]),
        add_tracks(&set, &["10003"], true),
    ] {
        playlist_edited(edit_playlist(&lib.master, &change, &options));
    }
    let copy = still_opens(&lib);
    assert_eq!(
        entries(&copy, &set),
        numbered(&[("10009", 1), ("10005", 2), ("10003", 3), ("10003", 4)])
    );
    assert_eq!(members(&copy, &set), ["10009", "10005", "10003", "10003"]);
    let e = playlist_edited(edit_playlist(&lib.master, &delete(&folder), &options));
    assert_eq!(e.removed.unwrap()[1].track_count, 4);
    assert_eq!(
        members(&still_opens(&lib), playlist::PEAK),
        ["10007", "10010", "10002", "10005"],
        "the other playlists as they were"
    );
}
