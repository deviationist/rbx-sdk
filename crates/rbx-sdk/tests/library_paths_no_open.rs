//! The path check opens nothing: `LibraryCopy::check_paths` raises no
//! inotify event at all on the music tree it checks. A stat raises none; an
//! open, a read, a listing or any write would.
//!
//! This test lives in a binary of its own on purpose, as rb-cli's
//! `tags_read_no_write_events.rs` does: cargo runs the tests of one binary
//! as threads of one process, and the claim here is about everything the
//! process does to the tree while the watch is on. Alone in its process,
//! nothing else is running. Keep it the only test in this file.
//!
//! Linux only (inotify), feature `rekordbox`.
#![cfg(all(feature = "rekordbox", target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};

use rbx_sdk::library::{PathCheckOptions, PathState};
use rbx_sdk::testing::{
    audio_fixture, audio_fixture_bytes, fixture_library, Fixture, LibrarySpec, FIXTURE_PASSPHRASE,
};
use rbx_sdk::{LibraryCopy, LibraryOptions, PathMap};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};

fn check_options(f: impl FnOnce(&mut PathCheckOptions)) -> PathCheckOptions {
    let mut options = PathCheckOptions::default();
    f(&mut options);
    options
}

/// `folder` and every folder under it.
fn folders(folder: &Path, out: &mut Vec<PathBuf>) {
    out.push(folder.to_path_buf());
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            folders(&path, out);
        }
    }
}

/// Every event waiting on the watch: what happened, and to which entry.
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
fn the_path_check_raises_no_event_on_the_tree() {
    // The library in one temp folder, the music tree in another.
    let library = tempfile::tempdir().unwrap();
    let master = fixture_library(library.path(), &LibrarySpec::default()).unwrap();
    let local = tempfile::tempdir().unwrap();
    let music = local.path().join("music");
    let put = |relative: &str| {
        let path = music.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        audio_fixture(path.parent().unwrap(), Fixture::Mp3, name).unwrap()
    };
    // Files that are there, in folders the check stats.
    let present = put("alpha/sunrise-groove.mp3");
    for relative in [
        "alpha/deep-current.mp3",
        "echo/cold-water.wav",
        "echo/dry-land.m4a",
        "foxtrot/fast-lane.mp3",
        "golf/slow-burn.flac",
        "hotel/mid-tempo.mp3",
        "india/peak-hour.aiff",
    ] {
        put(relative);
    }
    // `bravo` is not there; `charlie` is, without its file; in `delta` the
    // track's path is a folder (with a file in it, to tempt a listing).
    fs::create_dir_all(music.join("charlie")).unwrap();
    put("delta/brass-parade.mp3/inside.mp3");

    // Open the copy first: that reads the library's folder (not watched) and
    // may look for cloud-shared tracks' files (there are none here).
    let options = LibraryOptions {
        path_map: PathMap::parse(&format!(
            "/library-prefix/music={}",
            music.to_str().unwrap()
        ))
        .unwrap(),
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
    };
    let copy = LibraryCopy::open(&master, &options).unwrap();

    // Watch the root's parent, the root and every folder below it, for
    // every open, read, close, change, creation, removal and move.
    let mut watched = Vec::new();
    folders(local.path(), &mut watched);
    assert_eq!(watched.len(), 1 + 1 + 8 + 1, "{watched:?}");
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
    for folder in &watched {
        inotify::add_watch(&fd, folder, watch).unwrap();
    }
    // Building the tree and walking it raised events of their own.
    drain(&fd);

    // The check, with and without the stats, and with every example kept.
    let report = copy.check_paths(&PathCheckOptions::default()).unwrap();
    let all = copy
        .check_paths(&check_options(|o| o.examples = 100))
        .unwrap();
    copy.check_paths(&check_options(|o| o.stat_files = false))
        .unwrap();
    let after = drain(&fd);
    assert!(after.is_empty(), "the path check raised events: {after:?}");

    // It did reach present, missing and wrong-kind entries, by stat.
    let files = report.pairs[0].files.as_ref().unwrap();
    assert_eq!(report.pairs[0].root, Some(PathState::Present));
    assert_eq!(
        (files.present, files.missing, files.wrong_kind, files.error),
        (8, 2, 1, 0)
    );
    // The root and its parent, nine folders, ten files.
    assert_eq!(report.stat_calls, 2 + 9 + 10);
    assert_eq!(all.pairs[0].files.as_ref().unwrap().examples.len(), 11);

    // The controls: the watch is not blind. Reading one file shows an open
    // and a read.
    assert_eq!(
        fs::read(&present).unwrap(),
        audio_fixture_bytes(Fixture::Mp3)
    );
    let seen = drain(&fd);
    for flag in [ReadFlags::OPEN, ReadFlags::ACCESS, ReadFlags::CLOSE_NOWRITE] {
        assert!(
            seen.iter()
                .any(|(flags, name)| flags.contains(flag) && name == "sunrise-groove.mp3"),
            "a read did not show {flag:?}: {seen:?}"
        );
    }
    // Listing a folder shows an open of it.
    assert_eq!(fs::read_dir(music.join("alpha")).unwrap().count(), 2);
    let seen = drain(&fd);
    assert!(
        seen.iter()
            .any(|(flags, _)| flags.contains(ReadFlags::OPEN | ReadFlags::ISDIR)),
        "a listing did not show: {seen:?}"
    );
    // A write-mode open shows a close-after-write, with nothing written.
    drop(fs::OpenOptions::new().write(true).open(&present).unwrap());
    let seen = drain(&fd);
    assert!(
        seen.iter()
            .any(|(flags, _)| flags.contains(ReadFlags::CLOSE_WRITE)),
        "a write-mode open did not show: {seen:?}"
    );
}
