//! A read-only write call raises no inotify event at all on the files and
//! folder it is given, and neither does the parked writer. Own binary on
//! purpose (see `library_paths_no_open.rs`): the claim is about everything
//! the process does while the watch is on. Keep it the only test here.
//!
//! Linux only (inotify), feature `write`.
#![cfg(all(feature = "write", target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::mem::MaybeUninit;
use std::path::PathBuf;

use rbx_sdk::testing::{audio_fixture, Fixture};
use rbx_sdk::{
    add_track, write_tags, write_tags_files, AccessMode, AddTrackOptions, TagChanges, TagField,
    WriteOptions,
};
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

    let mut changes = TagChanges::new();
    changes.set(TagField::Genre, "House").unwrap();
    let read_only = [
        WriteOptions::default(),
        WriteOptions {
            dry_run: true,
            ..WriteOptions::default()
        },
    ];
    let granted = WriteOptions {
        access: AccessMode::ReadWrite,
        ..WriteOptions::default()
    };
    for options in read_only.iter().chain([&granted]) {
        for file in &files {
            let _ = write_tags(file, &changes, options);
        }
        let _ = write_tags_files(&files, &changes, options).count();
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
