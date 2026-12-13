//! The access mode: a read-only write call (a key write, `add_track`,
//! `edit_track`, `delete_tracks`, `edit_my_tags`, `reload_tags`,
//! `edit_playlist`, `edit_cue`, `export_to_folder`) refuses
//! before it looks at anything. Needs the feature `write`
//! (`docs/access.md`). What a granted key write does is `tests/key_tag.rs`.
#![cfg(feature = "write")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rbx_sdk::testing::{audio_fixture, fixture_library, Fixture, LibrarySpec};
use rbx_sdk::{
    add_track, delete_tracks, edit_track, swap_key, write_key, AccessMode, AddOutcome,
    AddRefusalReason, AddTrackOptions, DeleteOutcome, DeleteRefusalReason, DeleteTracksOptions,
    EditField, EditOutcome, EditRefusalReason, EditTrackOptions, FieldEdit, KeyRefusalReason,
    KeyWriteOptions, KeyWriteOutcome, PathMap, EDIT_SCHEMA_VERSION, TAGS_SCHEMA_VERSION,
};
use rbx_sdk::{
    edit_cue, BeatLoop, CueChange, CueOutcome, CuePad, CueRefusalReason, EditCueOptions,
};
use rbx_sdk::{edit_my_tags, MyTagEdit, MyTagOp, MyTagsOutcome};
use rbx_sdk::{
    edit_playlist, EditPlaylistOptions, NewPlaylistKind, PlaylistChange, PlaylistOp,
    PlaylistOutcome, PlaylistRefusalReason,
};
use rbx_sdk::{
    export_to_folder, ExportOutcome, ExportRefusalReason, ExportRequest, ExportToFolderOptions,
    USB_SCHEMA_VERSION,
};
use rbx_sdk::{reload_tags, ReloadOutcome};

const MESSAGE: &str = "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)";

/// Restores a folder's mode on drop, so a failed assertion cannot leave an
/// undeletable folder behind.
struct Restore(PathBuf);
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

fn refusal(outcome: KeyWriteOutcome, path: &Path) {
    let KeyWriteOutcome::Refused(r) = outcome else {
        panic!("expected a refusal for {}, got {outcome:?}", path.display());
    };
    assert_eq!(
        r.reason,
        KeyRefusalReason::ReadOnlyMode,
        "{}",
        path.display()
    );
    assert_eq!(r.message, MESSAGE);
    assert_eq!(r.found, None);
    assert_eq!(r.path, path.to_string_lossy());
    assert_eq!(r.schema_version, TAGS_SCHEMA_VERSION);
}

/// Every shape of key write, read-only (the default options): good and bad
/// keys, a swap with and without an expectation, taking the key out.
fn every_key_call(path: &Path) -> Vec<KeyWriteOutcome> {
    let options = KeyWriteOptions::default();
    vec![
        write_key(path, "8A", &options),
        write_key(path, "", &options),
        write_key(path, "not a key", &options),
        swap_key(path, None, Some("Am"), &options),
        swap_key(path, Some(Some("Am")), Some("8A"), &options),
        swap_key(path, Some(None), None, &options),
        swap_key(path, None, Some("not a key"), &options),
    ]
}

/// What a write would change about a file: its bytes and its stat.
fn snapshot(path: &Path) -> (Vec<u8>, [i64; 10]) {
    let m = fs::metadata(path).unwrap();
    let stat = [
        i64::try_from(m.ino()).unwrap(),
        i64::try_from(m.size()).unwrap(),
        i64::from(m.mode()),
        i64::from(m.uid()),
        i64::from(m.gid()),
        i64::try_from(m.nlink()).unwrap(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ];
    (fs::read(path).unwrap(), stat)
}

#[test]
fn the_defaults_are_read_only() {
    assert_eq!(AccessMode::default(), AccessMode::ReadOnly);
    assert_eq!(KeyWriteOptions::default().access, AccessMode::ReadOnly);
    assert_eq!(AddTrackOptions::default().access, AccessMode::ReadOnly);
    assert_eq!(EditTrackOptions::default().access, AccessMode::ReadOnly);
    assert_eq!(DeleteTracksOptions::default().access, AccessMode::ReadOnly);
    assert_eq!(EditPlaylistOptions::default().access, AccessMode::ReadOnly);
    assert_eq!(EditCueOptions::default().access, AccessMode::ReadOnly);
    assert_eq!(
        ExportToFolderOptions::default().access,
        AccessMode::ReadOnly
    );
}

/// `add_track` read-only: refused before the target, the local path or the
/// options are looked at, whatever they are; nothing changes.
#[test]
fn a_read_only_add_refuses_before_looking_at_anything() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let file = audio_fixture(dir.path(), Fixture::Wav, "a.wav").unwrap();
    let before = fs::read(&master).unwrap();
    let listing = || {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = listing();
    let shapes = [
        AddTrackOptions::default(),
        AddTrackOptions {
            analysis_files: false,
            ..AddTrackOptions::default()
        },
        AddTrackOptions {
            path_map: Some(PathMap::parse("/Volumes/Music=/x").unwrap()),
            passphrase: Some("wrong".into()),
            ..AddTrackOptions::default()
        },
    ];
    let targets = [
        master.clone(),
        dir.path().join("missing.db"),
        PathBuf::new(),
    ];
    let locals = [file.clone(), PathBuf::from("relative.wav"), PathBuf::new()];
    for options in &shapes {
        for target in &targets {
            for local in &locals {
                let AddOutcome::Refused(r) = add_track(target, local, options) else {
                    panic!("not refused: {} {}", target.display(), local.display());
                };
                assert_eq!(r.reason, AddRefusalReason::ReadOnlyMode);
                assert_eq!(r.message, MESSAGE);
                assert_eq!(r.local_path, local.to_string_lossy());
                assert_eq!(r.ids, Vec::<String>::new());
                assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
            }
        }
    }
    assert_eq!(fs::read(&master).unwrap(), before);
    assert_eq!(listing(), names, "nothing created beside the library");
}

/// `edit_track` read-only: refused before the target, the id, the value or
/// the options are looked at, whatever they are, for every field; nothing
/// changes, and the library's folder lists as it did.
#[test]
fn a_read_only_edit_refuses_before_looking_at_anything() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let before = snapshot(&master);
    let listing = || {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = listing();
    let shapes = [
        EditTrackOptions::default(),
        EditTrackOptions {
            path_map: Some(PathMap::parse("/Volumes/Music=/x").unwrap()),
            passphrase: Some("wrong".into()),
            ..EditTrackOptions::default()
        },
    ];
    let targets = [
        master.clone(),
        dir.path().join("missing.db"),
        dir.path().to_path_buf(),
        PathBuf::new(),
    ];
    for options in &shapes {
        for target in &targets {
            for id in ["10000", "424242", ""] {
                for field in EditField::ALL {
                    for value in ["", "x", "6", "not a key"] {
                        let edit = FieldEdit {
                            field,
                            value: value.into(),
                        };
                        let EditOutcome::Refused(r) = edit_track(target, id, &edit, options) else {
                            panic!("not refused: {} {id} {field}={value}", target.display());
                        };
                        assert_eq!(r.reason, EditRefusalReason::ReadOnlyMode);
                        assert_eq!(r.message, MESSAGE);
                        assert_eq!(
                            (r.id.as_str(), r.field, r.value.as_str()),
                            (id, field, value)
                        );
                        assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
                    }
                }
            }
        }
    }
    assert_eq!(snapshot(&master), before, "bytes and stat unchanged");
    assert_eq!(listing(), names, "nothing created beside the library");
}

/// `delete_tracks` read-only: refused before the target, the ids or the
/// options are looked at, whatever they are (no ids included); nothing
/// changes, and the library's folder lists as it did.
#[test]
fn a_read_only_delete_refuses_before_looking_at_anything() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let before = snapshot(&master);
    let listing = || {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = listing();
    let shapes = [
        DeleteTracksOptions::default(),
        DeleteTracksOptions {
            path_map: Some(PathMap::parse("/Volumes/Music=/x").unwrap()),
            passphrase: Some("wrong".into()),
            ..DeleteTracksOptions::default()
        },
    ];
    let targets = [
        master.clone(),
        dir.path().join("missing.db"),
        dir.path().to_path_buf(),
        PathBuf::new(),
    ];
    let id_lists: [&[&str]; 4] = [
        &["10000"],
        &["10000", "10001", "10000"],
        &["424242", ""],
        &[],
    ];
    for options in &shapes {
        for target in &targets {
            for list in id_lists {
                let ids: Vec<String> = list.iter().map(ToString::to_string).collect();
                let DeleteOutcome::Refused(r) = delete_tracks(target, &ids, options) else {
                    panic!("not refused: {} {ids:?}", target.display());
                };
                assert_eq!(r.reason, DeleteRefusalReason::ReadOnlyMode);
                assert_eq!(r.message, MESSAGE);
                assert_eq!(r.ids, ids);
                assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
            }
        }
    }
    assert_eq!(snapshot(&master), before, "bytes and stat unchanged");
    assert_eq!(listing(), names, "nothing created beside the library");
}

/// `edit_my_tags` read-only: refused before the target, the id, the tags
/// or the options are looked at, whatever they are, for every operation;
/// nothing changes, and the library's folder lists as it did.
#[test]
fn a_read_only_my_tag_edit_refuses_before_looking_at_anything() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let before = snapshot(&master);
    let listing = || {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = listing();
    let shapes = [
        EditTrackOptions::default(),
        EditTrackOptions {
            path_map: Some(PathMap::parse("/Volumes/Music=/x").unwrap()),
            passphrase: Some("wrong".into()),
            ..EditTrackOptions::default()
        },
    ];
    let targets = [
        master.clone(),
        dir.path().join("missing.db"),
        dir.path().to_path_buf(),
        PathBuf::new(),
    ];
    let tag_lists: [&[&str]; 3] = [&["700002"], &["700002", "424242", ""], &[]];
    for options in &shapes {
        for target in &targets {
            for id in ["10000", "424242", ""] {
                for op in MyTagOp::ALL {
                    for list in tag_lists {
                        let tags: Vec<String> = list.iter().map(ToString::to_string).collect();
                        let edit = MyTagEdit {
                            op,
                            tags: tags.clone(),
                        };
                        let MyTagsOutcome::Refused(r) = edit_my_tags(target, id, &edit, options)
                        else {
                            panic!("not refused: {} {id} {op} {tags:?}", target.display());
                        };
                        assert_eq!(r.reason, EditRefusalReason::ReadOnlyMode);
                        assert_eq!(r.message, MESSAGE);
                        assert_eq!(
                            (r.id.as_str(), r.field.as_str(), r.op, &r.tags),
                            (id, "my_tags", op, &tags)
                        );
                        assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
                    }
                }
            }
        }
    }
    assert_eq!(snapshot(&master), before, "bytes and stat unchanged");
    assert_eq!(listing(), names, "nothing created beside the library");
}

#[test]
fn the_my_tags_refusal_json_matches_the_documented_shape() {
    let out = edit_my_tags(
        Path::new("master.db"),
        "10000",
        &MyTagEdit {
            op: MyTagOp::Add,
            tags: vec!["700002".into()],
        },
        &EditTrackOptions::default(),
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "id": "10000",
            "field": "my_tags",
            "op": "add",
            "tags": ["700002"],
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
}

/// `reload_tags` read-only: refused before the target, the id, the track's
/// file or the options are looked at, whatever they are; nothing changes,
/// the library's folder lists as it did, and an audio file a track could
/// name keeps its bytes and stat.
#[test]
fn a_read_only_reload_refuses_before_looking_at_anything() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let audio = audio_fixture(dir.path(), Fixture::Aiff, "a.aiff").unwrap();
    let before = (snapshot(&master), snapshot(&audio));
    let listing = || {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = listing();
    let shapes = [
        EditTrackOptions::default(),
        EditTrackOptions {
            path_map: Some(
                PathMap::parse(&format!("/library-prefix={}", dir.path().display())).unwrap(),
            ),
            passphrase: Some("wrong".into()),
            override_write_checks: true,
            ..EditTrackOptions::default()
        },
    ];
    let targets = [
        master.clone(),
        dir.path().join("missing.db"),
        dir.path().to_path_buf(),
        audio.clone(),
        PathBuf::new(),
    ];
    for options in &shapes {
        for target in &targets {
            for id in ["10002", "424242", "x-1", ""] {
                let ReloadOutcome::Refused(r) = reload_tags(target, id, options) else {
                    panic!("not refused: {} {id}", target.display());
                };
                assert_eq!(r.reason, EditRefusalReason::ReadOnlyMode);
                assert_eq!(r.message, MESSAGE);
                assert_eq!(r.id, id);
                assert_eq!(r.file, None, "nothing looked at");
                assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
            }
        }
    }
    assert_eq!(
        (snapshot(&master), snapshot(&audio)),
        before,
        "bytes and stat unchanged"
    );
    assert_eq!(listing(), names, "nothing created beside the library");
}

#[test]
fn the_reload_refusal_json_matches_the_documented_shape() {
    let out = reload_tags(
        Path::new("master.db"),
        "10000",
        &EditTrackOptions::default(),
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "id": "10000",
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
}

/// `edit_playlist` read-only: refused before the target, the ids, the
/// names, the tracks (none too) or the options are looked at, whatever they
/// are; nothing changes, and the library's folder lists as it did. The
/// refusal names the node, a member edit's playlist (or a create's parent)
/// as given.
#[test]
fn a_read_only_playlist_edit_refuses_before_looking_at_anything() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let before = snapshot(&master);
    let listing = || {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = listing();
    let shapes = [
        EditPlaylistOptions::default(),
        EditPlaylistOptions {
            passphrase: Some("wrong".into()),
            override_write_checks: true,
            ..EditPlaylistOptions::default()
        },
    ];
    let targets = [
        master.clone(),
        dir.path().join("missing.db"),
        dir.path().to_path_buf(),
        PathBuf::new(),
    ];
    let changes = [
        PlaylistChange::Create {
            name: "New".into(),
            parent: None,
            kind: NewPlaylistKind::Playlist,
            index: None,
        },
        PlaylistChange::Create {
            name: String::new(),
            parent: Some("x".into()),
            kind: NewPlaylistKind::Folder,
            index: Some(9),
        },
        PlaylistChange::Rename {
            id: "900002".into(),
            name: "New".into(),
        },
        PlaylistChange::Delete {
            id: "424242".into(),
        },
        PlaylistChange::AddTracks {
            id: "900001".into(),
            tracks: vec!["10000".into(), "10000".into()],
            allow_duplicates: true,
        },
        PlaylistChange::RemoveTracks {
            id: "x".into(),
            tracks: Vec::new(),
        },
        PlaylistChange::Reorder {
            id: "900002".into(),
            order: vec!["10001".into()],
        },
    ];
    for options in &shapes {
        for target in &targets {
            for change in &changes {
                let PlaylistOutcome::Refused(r) = edit_playlist(target, change, options) else {
                    panic!("not refused: {} {change:?}", target.display());
                };
                assert_eq!(r.reason, PlaylistRefusalReason::ReadOnlyMode);
                assert_eq!(r.message, MESSAGE);
                assert_eq!(r.op, change.op());
                assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
                let (id, parent) = match change {
                    PlaylistChange::Create { parent, .. } => (None, parent.clone()),
                    PlaylistChange::Rename { id, .. }
                    | PlaylistChange::Delete { id }
                    | PlaylistChange::AddTracks { id, .. }
                    | PlaylistChange::RemoveTracks { id, .. }
                    | PlaylistChange::Reorder { id, .. } => (Some(id.clone()), None),
                    other => panic!("{other:?}"),
                };
                assert_eq!((r.id, r.parent), (id, parent));
            }
        }
    }
    assert_eq!(snapshot(&master), before, "bytes and stat unchanged");
    assert_eq!(listing(), names, "nothing created beside the library");
}

#[test]
fn the_playlist_refusal_json_matches_the_documented_shape() {
    let options = EditPlaylistOptions::default();
    let out = edit_playlist(
        Path::new("master.db"),
        &PlaylistChange::Delete { id: "55".into() },
        &options,
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "op": "delete",
            "id": "55",
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
    let out = edit_playlist(
        Path::new("master.db"),
        &PlaylistChange::Create {
            name: "Warm-up".into(),
            parent: Some("12".into()),
            kind: NewPlaylistKind::Playlist,
            index: Some(2),
        },
        &options,
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "op": "create",
            "parent": "12",
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
    assert_eq!(PlaylistOp::Create.to_string(), "create");
    let out = edit_playlist(
        Path::new("master.db"),
        &PlaylistChange::AddTracks {
            id: "55".into(),
            tracks: vec!["101".into()],
            allow_duplicates: false,
        },
        &options,
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "op": "add_tracks",
            "id": "55",
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
}

#[test]
fn the_delete_refusal_json_matches_the_documented_shape() {
    let out = delete_tracks(
        Path::new("master.db"),
        &["10000".to_string(), "10001".to_string()],
        &DeleteTracksOptions::default(),
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "ids": ["10000", "10001"],
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
}

#[test]
fn the_edit_refusal_json_matches_the_documented_shape() {
    let out = edit_track(
        Path::new("master.db"),
        "10000",
        &FieldEdit {
            field: EditField::Genre,
            value: "Techno".into(),
        },
        &EditTrackOptions::default(),
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "id": "10000",
            "field": "genre",
            "value": "Techno",
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
}

#[test]
fn the_add_refusal_json_matches_the_documented_shape() {
    let out = add_track(
        Path::new("master.db"),
        Path::new("/music/a.wav"),
        &AddTrackOptions::default(),
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "local_path": "/music/a.wav",
            "reason": "read_only_mode",
            "message": MESSAGE,
            "ids": [],
        })
    );
}

#[test]
fn read_only_refuses_every_shape_of_call_and_leaves_the_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        audio_fixture(dir.path(), Fixture::Mp3, "a.mp3").unwrap(),
        audio_fixture(dir.path(), Fixture::Aiff, "b.aiff").unwrap(),
        audio_fixture(dir.path(), Fixture::Flac, "c.flac").unwrap(),
    ];
    let before: Vec<_> = files.iter().map(|f| snapshot(f)).collect();
    for file in &files {
        for outcome in every_key_call(file) {
            refusal(outcome, file);
        }
    }
    let after: Vec<_> = files.iter().map(|f| snapshot(f)).collect();
    assert_eq!(after, before, "bytes and stat unchanged");
    let names: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(names.len(), files.len(), "nothing created beside the files");
}

#[test]
fn the_answer_comes_before_any_look_at_the_path() {
    let dir = tempfile::tempdir().unwrap();
    let locked = dir.path().join("locked");
    fs::create_dir(&locked).unwrap();
    audio_fixture(&locked, Fixture::Mp3, "in.mp3").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    // Restores the mode even when an assertion fails, so the temp folder can go.
    let _restore = Restore(locked.clone());
    let folder = dir.path().join("folder");
    fs::create_dir(&folder).unwrap();
    let dangling = dir.path().join("dangling.mp3");
    std::os::unix::fs::symlink(dir.path().join("nowhere"), &dangling).unwrap();

    let paths: Vec<PathBuf> = vec![
        dir.path().join("missing.mp3"),
        folder,
        locked.join("in.mp3"),
        dangling,
        PathBuf::new(),
    ];
    for path in &paths {
        for outcome in every_key_call(path) {
            refusal(outcome, path);
        }
    }
    assert!(!dir.path().join("missing.mp3").exists());
}

#[test]
fn the_refusal_json_matches_the_documented_shape() {
    let out = write_key(Path::new("a.mp3"), "8A", &KeyWriteOptions::default());
    let json = serde_json::to_value(&out).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "status": "refused",
            "schema_version": 2,
            "path": "a.mp3",
            "reason": "read_only_mode",
            "message": MESSAGE,
            "found": null,
        })
    );
}

/// `edit_cue` read-only: refused before the target, the ids, the values
/// or the options are looked at, whatever they are (a loop add whose end
/// comes before its start included); nothing changes, and the library's folder lists as
/// it did. The refusal names the track of an add and the cue of an edit, as
/// given.
#[test]
fn a_read_only_cue_edit_refuses_before_looking_at_anything() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let before = snapshot(&master);
    let listing = || {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = listing();
    let shapes = [
        EditCueOptions::default(),
        EditCueOptions {
            passphrase: Some("wrong".into()),
            override_write_checks: true,
            ..EditCueOptions::default()
        },
    ];
    let targets = [
        master.clone(),
        dir.path().join("missing.db"),
        dir.path().to_path_buf(),
        PathBuf::new(),
    ];
    let changes = [
        CueChange::Add {
            track: "10000".into(),
            pad: CuePad::Hot('Z'),
            position_ms: u32::MAX,
        },
        CueChange::Add {
            track: "x".into(),
            pad: CuePad::Memory,
            position_ms: 0,
        },
        CueChange::AddLoop {
            track: "10000".into(),
            pad: CuePad::Memory,
            in_ms: 5,
            out_ms: 1,
            beats: Some(BeatLoop {
                numerator: 3,
                denominator: 2,
            }),
        },
        CueChange::Pad {
            cue: "9001".into(),
            pad: 'D',
        },
        CueChange::Color {
            cue: "0".into(),
            color: Some(200),
        },
        CueChange::Comment {
            cue: "9001".into(),
            comment: " \n".into(),
        },
        CueChange::ActiveLoop {
            cue: "9005".into(),
            on: true,
        },
        CueChange::Delete {
            cue: "424242".into(),
        },
    ];
    for options in &shapes {
        for target in &targets {
            for change in &changes {
                let CueOutcome::Refused(r) = edit_cue(target, change, options) else {
                    panic!("not refused: {} {change:?}", target.display());
                };
                assert_eq!(r.reason, CueRefusalReason::ReadOnlyMode);
                assert_eq!(r.message, MESSAGE);
                assert_eq!(r.op, change.op());
                assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
                let given = match change {
                    CueChange::Add { track, .. } | CueChange::AddLoop { track, .. } => {
                        (Some(track.clone()), None)
                    }
                    CueChange::Pad { cue, .. }
                    | CueChange::Color { cue, .. }
                    | CueChange::Comment { cue, .. }
                    | CueChange::ActiveLoop { cue, .. }
                    | CueChange::Delete { cue } => (None, Some(cue.clone())),
                    other => panic!("{other:?}"),
                };
                assert_eq!((r.track, r.cue), given);
            }
        }
    }
    assert_eq!(snapshot(&master), before, "bytes and stat unchanged");
    assert_eq!(listing(), names, "nothing created beside the library");
}

#[test]
fn the_cue_refusal_json_matches_the_documented_shape() {
    let options = EditCueOptions::default();
    let out = edit_cue(
        Path::new("master.db"),
        &CueChange::Pad {
            cue: "4711".into(),
            pad: 'A',
        },
        &options,
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "op": "pad",
            "cue": "4711",
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
    let out = edit_cue(
        Path::new("master.db"),
        &CueChange::Add {
            track: "123456789".into(),
            pad: CuePad::Memory,
            position_ms: 1000,
        },
        &options,
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "op": "add",
            "track": "123456789",
            "reason": "read_only_mode",
            "message": MESSAGE,
        })
    );
}

/// `export_to_folder` read-only: refused before the library, the folder,
/// the ids or the options are looked at, whatever they are (the folder
/// not there, a file, the library itself as the folder); the callbacks are
/// never called; nothing changes, the library's folder and the stick's
/// list as they did, and no lock file is made.
#[test]
fn a_read_only_export_refuses_before_looking_at_anything() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let stick = dir.path().join("usb");
    fs::create_dir(&stick).unwrap();
    let before = snapshot(&master);
    let listing = |at: &Path| {
        let mut names: Vec<_> = fs::read_dir(at)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    let names = listing(dir.path());
    let shapes = [
        ExportToFolderOptions::default(),
        ExportToFolderOptions {
            passphrase: Some("wrong".into()),
            path_map: Some(PathMap::parse("C:/Music=/srv/music").unwrap()),
            ..ExportToFolderOptions::default()
        },
    ];
    let folders = [
        stick.clone(),
        dir.path().join("missing"),
        master.clone(),
        dir.path().to_path_buf(),
        PathBuf::new(),
    ];
    let requests = [
        ExportRequest::add(vec!["900002".into()], Vec::new()),
        ExportRequest::add(Vec::new(), Vec::new()),
        ExportRequest::add(vec!["x".into()], vec!["007".into()]),
    ];
    for options in &shapes {
        for folder in &folders {
            for request in &requests {
                for source in [master.as_path(), Path::new("missing.db")] {
                    let out = export_to_folder(
                        source,
                        folder,
                        request,
                        options,
                        &mut |p| panic!("progress before the refusal: {p:?}"),
                        &|| panic!("the cancel was asked before the refusal"),
                    );
                    let ExportOutcome::Refused(r) = out else {
                        panic!("not refused: {} {out:?}", folder.display());
                    };
                    assert_eq!(r.reason, ExportRefusalReason::ReadOnlyMode);
                    assert_eq!(r.message, MESSAGE);
                    assert_eq!(r.schema_version, USB_SCHEMA_VERSION);
                    assert_eq!(r.folder, folder.display().to_string());
                    assert!(!r.recovered);
                }
            }
        }
    }
    assert_eq!(snapshot(&master), before, "bytes and stat unchanged");
    assert_eq!(
        listing(dir.path()),
        names,
        "nothing created beside the library"
    );
    assert!(listing(&stick).is_empty(), "no lock file, no folder");
}

#[test]
fn the_export_refusal_json_matches_the_documented_shape() {
    let out = export_to_folder(
        Path::new("master.db"),
        Path::new("/work/usb"),
        &ExportRequest::add(vec!["900002".into()], Vec::new()),
        &ExportToFolderOptions::default(),
        &mut |_| {},
        &|| false,
    );
    assert_eq!(
        serde_json::to_value(&out).unwrap(),
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "folder": "/work/usb",
            "reason": "read_only_mode",
            "message": MESSAGE,
            "recovered": false,
        })
    );
}
