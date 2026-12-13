//! A read-only write call raises no inotify event at all on the files and
//! folder it is given. Own binary on purpose (see
//! `library_paths_no_open.rs`): the claim is about everything the process
//! does while the watch is on. Keep it the only test here.
//!
//! Linux only (inotify), feature `write`.
#![cfg(all(feature = "write", target_os = "linux"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

use std::fs;
use std::mem::MaybeUninit;
use std::path::PathBuf;

use rbx_sdk::reload_tags;
use rbx_sdk::testing::{audio_fixture, Fixture};
use rbx_sdk::{
    add_track, delete_tracks, edit_track, swap_key, write_key, AddTrackOptions,
    DeleteTracksOptions, EditField, EditTrackOptions, FieldEdit, KeyWriteOptions,
};
use rbx_sdk::{edit_cue, BeatLoop, CueChange, CuePad, EditCueOptions};
use rbx_sdk::{edit_my_tags, MyTagEdit, MyTagOp};
use rbx_sdk::{edit_playlist, EditPlaylistOptions, NewPlaylistKind, PlaylistChange};
use rbx_sdk::{export_to_folder, ExportRequest, ExportToFolderOptions};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};

fn drain(fd: &rustix::fd::OwnedFd) -> Vec<(ReadFlags, String)> {
    let mut buf = [MaybeUninit::<u8>::uninit(); 4096];
    let mut reader = inotify::Reader::new(fd, &mut buf);
    let mut seen = Vec::new();
    loop {
        match reader.next() {
            Ok(event) => {
                let name = event
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                seen.push((event.events(), name));
            }
            Err(rustix::io::Errno::AGAIN) => break,
            Err(e) => panic!("inotify read failed: {e}"),
        }
    }
    seen
}

#[test]
fn write_calls_raise_no_event() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = [
        (Fixture::Mp3, "a.mp3"),
        (Fixture::Flac, "b.flac"),
        (Fixture::Aiff, "c.aiff"),
    ]
    .iter()
    .map(|(f, name)| audio_fixture(dir.path(), *f, name).unwrap())
    .collect();

    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    let watch = WatchFlags::OPEN
        | WatchFlags::ACCESS
        | WatchFlags::CLOSE_WRITE
        | WatchFlags::CLOSE_NOWRITE
        | WatchFlags::MODIFY
        | WatchFlags::ATTRIB
        | WatchFlags::CREATE
        | WatchFlags::DELETE
        | WatchFlags::MOVED_FROM
        | WatchFlags::MOVED_TO;
    inotify::add_watch(&fd, dir.path(), watch).unwrap();
    for file in &files {
        inotify::add_watch(&fd, file, watch).unwrap();
    }
    drain(&fd);

    // Read-only key writes, every shape.
    let options = KeyWriteOptions::default();
    for file in &files {
        let _ = write_key(file, "8A", &options);
        let _ = write_key(file, "", &options);
        let _ = write_key(file, "not a key", &options);
        let _ = swap_key(file, Some(Some("Am")), Some("8A"), &options);
        let _ = swap_key(file, Some(None), None, &options);
    }
    // A read-only add, pointed at the folder as a library and at each file.
    for options in [
        AddTrackOptions::default(),
        AddTrackOptions {
            analysis_files: false,
            ..AddTrackOptions::default()
        },
    ] {
        for file in &files {
            let _ = add_track(&dir.path().join("master.db"), file, &options);
            let _ = add_track(file, file, &options);
        }
    }
    // A read-only edit, every field, pointed at the folder as a library and
    // at each file.
    for field in EditField::ALL {
        let edit = FieldEdit {
            field,
            value: "8A".into(),
        };
        for options in [
            EditTrackOptions::default(),
            EditTrackOptions {
                passphrase: Some("wrong".into()),
                ..EditTrackOptions::default()
            },
        ] {
            let _ = edit_track(&dir.path().join("master.db"), "10000", &edit, &options);
            for file in &files {
                let _ = edit_track(file, "10000", &edit, &options);
            }
        }
    }
    // A read-only delete, pointed at the folder as a library and at each
    // file, with ids and with none.
    for options in [
        DeleteTracksOptions::default(),
        DeleteTracksOptions {
            passphrase: Some("wrong".into()),
            ..DeleteTracksOptions::default()
        },
    ] {
        for ids in [vec!["10000".to_string(), "424242".to_string()], Vec::new()] {
            let _ = delete_tracks(&dir.path().join("master.db"), &ids, &options);
            for file in &files {
                let _ = delete_tracks(file, &ids, &options);
            }
        }
    }
    // A read-only My Tag edit, every operation, pointed at the folder as a
    // library and at each file, with tags and with none.
    for op in MyTagOp::ALL {
        for tags in [vec!["700002".to_string(), "424242".to_string()], Vec::new()] {
            let edit = MyTagEdit { op, tags };
            for options in [
                EditTrackOptions::default(),
                EditTrackOptions {
                    passphrase: Some("wrong".into()),
                    ..EditTrackOptions::default()
                },
            ] {
                let _ = edit_my_tags(&dir.path().join("master.db"), "10000", &edit, &options);
                for file in &files {
                    let _ = edit_my_tags(file, "10000", &edit, &options);
                }
            }
        }
    }
    // A read-only reload, pointed at the folder as a library and at each
    // file, with a map that would cover the files.
    for options in [
        EditTrackOptions::default(),
        EditTrackOptions {
            passphrase: Some("wrong".into()),
            path_map: Some(
                rbx_sdk::PathMap::parse(&format!("/library-prefix={}", dir.path().display()))
                    .unwrap(),
            ),
            override_write_checks: true,
            ..EditTrackOptions::default()
        },
    ] {
        for id in ["10000", "424242"] {
            let _ = reload_tags(&dir.path().join("master.db"), id, &options);
            for file in &files {
                let _ = reload_tags(file, id, &options);
            }
        }
    }
    // A read-only playlist edit, each change, pointed at the folder as a
    // library and at each file.
    for options in [
        EditPlaylistOptions::default(),
        EditPlaylistOptions {
            passphrase: Some("wrong".into()),
            override_write_checks: true,
            ..EditPlaylistOptions::default()
        },
    ] {
        for change in [
            PlaylistChange::Create {
                name: "New".into(),
                parent: Some("900001".into()),
                kind: NewPlaylistKind::Folder,
                index: Some(0),
            },
            PlaylistChange::Rename {
                id: "900002".into(),
                name: "New".into(),
            },
            PlaylistChange::Delete {
                id: "900001".into(),
            },
            PlaylistChange::AddTracks {
                id: "900005".into(),
                tracks: vec!["10006".into()],
                allow_duplicates: false,
            },
            PlaylistChange::RemoveTracks {
                id: "900002".into(),
                tracks: Vec::new(),
            },
            PlaylistChange::Reorder {
                id: "900003".into(),
                order: vec!["10002".into()],
            },
        ] {
            let _ = edit_playlist(&dir.path().join("master.db"), &change, &options);
            for file in &files {
                let _ = edit_playlist(file, &change, &options);
            }
        }
    }
    // A read-only cue edit, each change (a loop add too), pointed at the
    // folder as a library and at each file.
    for options in [
        EditCueOptions::default(),
        EditCueOptions {
            passphrase: Some("wrong".into()),
            override_write_checks: true,
            ..EditCueOptions::default()
        },
    ] {
        for change in [
            CueChange::Add {
                track: "10000".into(),
                pad: CuePad::Hot('C'),
                position_ms: 1000,
            },
            CueChange::AddLoop {
                track: "10000".into(),
                pad: CuePad::Memory,
                in_ms: 1000,
                out_ms: 2000,
                beats: Some(BeatLoop {
                    numerator: 4,
                    denominator: 1,
                }),
            },
            CueChange::Pad {
                cue: "9003".into(),
                pad: 'A',
            },
            CueChange::Color {
                cue: "9001".into(),
                color: Some(22),
            },
            CueChange::Comment {
                cue: "9001".into(),
                comment: "Drop".into(),
            },
            CueChange::ActiveLoop {
                cue: "9005".into(),
                on: true,
            },
            CueChange::Delete { cue: "9001".into() },
        ] {
            let _ = edit_cue(&dir.path().join("master.db"), &change, &options);
            for file in &files {
                let _ = edit_cue(file, &change, &options);
            }
        }
    }
    // A read-only export, its folder the watched folder and each file, its
    // library the folder as a library and each file.
    for options in [
        ExportToFolderOptions::default(),
        ExportToFolderOptions {
            passphrase: Some("wrong".into()),
            ..ExportToFolderOptions::default()
        },
    ] {
        for request in [
            ExportRequest::add(vec!["900002".into()], Vec::new()),
            ExportRequest::add(Vec::new(), vec!["10000".into()]),
        ] {
            let master = dir.path().join("master.db");
            for folder in std::iter::once(dir.path()).chain(files.iter().map(PathBuf::as_path)) {
                let _ =
                    export_to_folder(&master, folder, &request, &options, &mut |_| {}, &|| false);
                for file in &files {
                    let _ =
                        export_to_folder(file, folder, &request, &options, &mut |_| {}, &|| false);
                }
            }
        }
    }
    let after = drain(&fd);
    assert!(after.is_empty(), "write calls raised events: {after:?}");

    // Controls: the watch sees a read, and a write-mode open.
    let _ = fs::read(&files[0]).unwrap();
    let read = drain(&fd);
    assert!(
        read.iter().any(|(e, _)| e.contains(ReadFlags::OPEN)),
        "{read:?}"
    );
    assert!(
        read.iter().any(|(e, _)| e.contains(ReadFlags::ACCESS)),
        "{read:?}"
    );
    drop(fs::OpenOptions::new().write(true).open(&files[0]).unwrap());
    let wrote = drain(&fd);
    assert!(
        wrote
            .iter()
            .any(|(e, _)| e.contains(ReadFlags::CLOSE_WRITE)),
        "{wrote:?}"
    );
}
