//! The access mode: a read-only write call refuses before it looks at
//! anything, a granted call reaches the parked writer. Needs the feature
//! `write` (`docs/access.md`).
#![cfg(feature = "write")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use rbx_sdk::tags::{RefusalReason, WriteOutcome};
use rbx_sdk::testing::{audio_fixture, fixture_library, Fixture, LibrarySpec};
use rbx_sdk::{
    add_track, write_tags, write_tags_files, AccessMode, AddOutcome, AddRefusalReason,
    AddTrackOptions, ErrorKind, PathMap, TagChanges, TagField, WriteOptions, EDIT_SCHEMA_VERSION,
    TAGS_SCHEMA_VERSION,
};

const MESSAGE: &str = "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)";

/// Restores a folder's mode on drop, so a failed assertion cannot leave an
/// undeletable folder behind.
struct Restore(PathBuf);
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

fn granted() -> WriteOptions {
    WriteOptions {
        access: AccessMode::ReadWrite,
        ..WriteOptions::default()
    }
}

fn some_changes() -> TagChanges {
    let mut changes = TagChanges::new();
    changes.set(TagField::Genre, "House").unwrap();
    changes
}

fn refusal(outcome: WriteOutcome, path: &Path) {
    let WriteOutcome::Refused(r) = outcome else {
        panic!("expected a refusal for {}, got {outcome:?}", path.display());
    };
    assert_eq!(r.reason, RefusalReason::ReadOnlyMode, "{}", path.display());
    assert_eq!(r.message, MESSAGE);
    assert_eq!(r.planned, vec![]);
    assert_eq!(r.path, path.to_string_lossy());
    assert_eq!(r.schema_version, TAGS_SCHEMA_VERSION);
}

#[test]
fn the_defaults_are_read_only() {
    assert_eq!(AccessMode::default(), AccessMode::ReadOnly);
    assert_eq!(WriteOptions::default().access, AccessMode::ReadOnly);
    assert_eq!(AddTrackOptions::default().access, AccessMode::ReadOnly);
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
    let file = audio_fixture(dir.path(), Fixture::Mp3, "a.mp3").unwrap();
    let bytes = fs::read(&file).unwrap();
    let mtime = fs::metadata(&file).unwrap().modified().unwrap();

    let mut expect = WriteOptions::default();
    expect.expect.insert(TagField::Genre, Some("Techno".into()));
    let dry = WriteOptions {
        dry_run: true,
        ..WriteOptions::default()
    };
    for changes in [TagChanges::new(), some_changes()] {
        for options in [WriteOptions::default(), dry.clone(), expect.clone()] {
            refusal(write_tags(&file, &changes, &options), &file);
        }
    }
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), mtime);
    let names: Vec<_> = fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(names.len(), 1, "nothing created beside the file");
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
    let options = WriteOptions::default();
    let changes = some_changes();
    for path in &paths {
        refusal(write_tags(path, &changes, &options), path);
    }
    let all: Vec<_> = write_tags_files(&paths, &changes, &options).collect();
    assert_eq!(all.len(), paths.len());
    for (outcome, path) in all.into_iter().zip(&paths) {
        refusal(outcome, path);
    }
}

#[test]
fn many_files_get_one_refusal_each_in_order() {
    let paths: Vec<PathBuf> = ["c.mp3", "a.flac", "b.aiff"].map(PathBuf::from).to_vec();
    let out: Vec<_> = write_tags_files(&paths, &some_changes(), &WriteOptions::default()).collect();
    assert_eq!(out.len(), 3);
    for (outcome, path) in out.into_iter().zip(&paths) {
        refusal(outcome, path);
    }
    let none: Vec<PathBuf> = vec![];
    assert_eq!(
        write_tags_files(&none, &some_changes(), &WriteOptions::default()).count(),
        0
    );
}

#[test]
fn a_granted_call_reaches_the_parked_writer() {
    let dir = tempfile::tempdir().unwrap();
    let file = audio_fixture(dir.path(), Fixture::Mp3, "a.mp3").unwrap();
    let bytes = fs::read(&file).unwrap();
    let paths = vec![file.clone(), dir.path().join("missing.mp3")];
    let mut outcomes = vec![write_tags(&file, &some_changes(), &granted())];
    outcomes.extend(write_tags_files(&paths, &TagChanges::new(), &granted()));
    assert_eq!(outcomes.len(), 3);
    for outcome in outcomes {
        let WriteOutcome::Failed(f) = outcome else {
            panic!("expected the stub's failure");
        };
        assert_eq!(f.error.kind, ErrorKind::Unsupported);
        assert!(f.error.message.contains("tag writing is not available"));
    }
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert!(!dir.path().join("missing.mp3").exists());
}

#[test]
fn the_refusal_json_matches_the_documented_shape() {
    let out = write_tags(
        Path::new("a.mp3"),
        &some_changes(),
        &WriteOptions::default(),
    );
    let json = serde_json::to_value(&out).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "status": "refused",
            "schema_version": 1,
            "path": "a.mp3",
            "reason": "read_only_mode",
            "message": MESSAGE,
            "planned": [],
        })
    );
}
