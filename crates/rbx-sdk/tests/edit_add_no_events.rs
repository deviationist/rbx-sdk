//! `add_track` and inotify: read-only raises no event anywhere it was
//! pointed; a library in use (a sidecar file of the database beside the
//! copy) or a program running is refused with no write event, and with
//! `master.db` and the local audio file never opened; with write access, no
//! write event on the local audio file, its folder or anywhere outside the
//! target's folder that is watched. Own
//! binary on purpose (see `library_paths_no_open.rs`): the claim is about
//! everything the process does while the watch is on. Keep it the only
//! test here.
//!
//! Linux only (inotify), feature `write`.
#![cfg(all(feature = "write", target_os = "linux"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod edit_common;

use std::fs;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};

use edit_common::{add_track, added, click_wav, granted, library, row_only};
use rbx_sdk::testing::{with_apps_running, LibrarySpec};
use rbx_sdk::{AddOutcome, AddRefusalReason, AddTrackOptions, RunningApp};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};

/// Every event since the last drain, with the watch's path and the name.
fn drain(
    fd: &rustix::fd::OwnedFd,
    watches: &[(i32, PathBuf)],
) -> Vec<(ReadFlags, PathBuf, String)> {
    let mut buf = [MaybeUninit::<u8>::uninit(); 8192];
    let mut reader = inotify::Reader::new(fd, &mut buf);
    let mut seen = Vec::new();
    loop {
        match reader.next() {
            Ok(event) => {
                let name = event
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let at = watches
                    .iter()
                    .find(|(wd, _)| *wd == event.wd())
                    .map(|(_, p)| p.clone())
                    .unwrap_or_default();
                seen.push((event.events(), at, name));
            }
            Err(rustix::io::Errno::AGAIN) => break,
            Err(e) => panic!("inotify read failed: {e}"),
        }
    }
    seen
}

const WRITES: ReadFlags = ReadFlags::MODIFY
    .union(ReadFlags::CLOSE_WRITE)
    .union(ReadFlags::ATTRIB)
    .union(ReadFlags::CREATE)
    .union(ReadFlags::DELETE)
    .union(ReadFlags::MOVED_FROM)
    .union(ReadFlags::MOVED_TO);

fn watch(fd: &rustix::fd::OwnedFd, path: &Path) -> (i32, PathBuf) {
    let all = WatchFlags::OPEN
        | WatchFlags::ACCESS
        | WatchFlags::CLOSE_WRITE
        | WatchFlags::CLOSE_NOWRITE
        | WatchFlags::MODIFY
        | WatchFlags::ATTRIB
        | WatchFlags::CREATE
        | WatchFlags::DELETE
        | WatchFlags::MOVED_FROM
        | WatchFlags::MOVED_TO;
    (
        inotify::add_watch(fd, path, all).unwrap(),
        path.to_path_buf(),
    )
}

#[test]
fn read_only_touches_nothing_and_a_granted_add_writes_only_its_target() {
    let lib = library(&LibrarySpec::default());
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let local = click_wav(&lib.audio.join("w.wav"), 120.0, 10.0);
    let map = format!("/Volumes/Music={}", lib.audio.display());

    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    let watches: Vec<(i32, PathBuf)> = [
        lib.folder(),
        lib.master.clone(),
        lib.share.clone(),
        lib.audio.clone(),
        local.clone(),
        outside.clone(),
        lib.root.path().to_path_buf(),
    ]
    .iter()
    .map(|p| watch(&fd, p))
    .collect();
    drain(&fd, &watches);

    // Read-only, every shape: nothing at all.
    let read_only = [
        AddTrackOptions::default(),
        AddTrackOptions {
            analysis_files: false,
            ..AddTrackOptions::default()
        },
        AddTrackOptions {
            path_map: granted(Some(&map)).path_map,
            ..AddTrackOptions::default()
        },
    ];
    for options in &read_only {
        for target in [lib.master.as_path(), Path::new("/nonexistent/master.db")] {
            let out = add_track(target, &local, options);
            assert!(matches!(out, AddOutcome::Refused(_)), "{out:?}");
        }
    }
    let after = drain(&fd, &watches);
    assert!(
        after.is_empty(),
        "read-only add_track raised events: {after:?}"
    );

    // In use, then a program running (the process check stood in for):
    // refused before `master.db` or the audio is opened, nothing written.
    let bytes = fs::read(&lib.master).unwrap();
    let wal = lib.folder().join("master.db-wal");
    let refused_quietly = |out: AddOutcome, reason: AddRefusalReason, fd: &rustix::fd::OwnedFd| {
        let AddOutcome::Refused(r) = out else {
            panic!("not refused: {out:?}");
        };
        assert_eq!(r.reason, reason, "{}", r.message);
        let events = drain(fd, &watches);
        let wrote: Vec<_> = events
            .iter()
            .filter(|(e, _, _)| e.intersects(WRITES))
            .collect();
        assert!(wrote.is_empty(), "{reason}: writes: {wrote:?}");
        let opened: Vec<_> = events
            .iter()
            .filter(|(_, at, n)| *at == lib.master || n == "master.db" || *at == local)
            .collect();
        assert!(opened.is_empty(), "{reason}: opened: {opened:?}");
        assert_eq!(fs::read(&lib.master).unwrap(), bytes, "{reason}");
    };
    fs::write(&wal, b"").unwrap();
    drain(&fd, &watches);
    refused_quietly(
        add_track(&lib.master, &local, &granted(Some(&map))),
        AddRefusalReason::NotAtRest,
        &fd,
    );
    fs::remove_file(&wal).unwrap();
    drain(&fd, &watches);
    refused_quietly(
        with_apps_running(&[RunningApp::Rekordbox], || {
            rbx_sdk::add_track(&lib.master, &local, &granted(Some(&map)))
        }),
        AddRefusalReason::AppRunning,
        &fd,
    );

    // Granted, with the files and the row alone: the target's folder is
    // written; the audio and everything else watched is only read.
    let library_folder = lib.folder();
    let only_the_target = |events: &[(ReadFlags, PathBuf, String)]| {
        let wrote_outside: Vec<_> = events
            .iter()
            .filter(|(e, at, _)| e.intersects(WRITES) && !at.starts_with(&library_folder))
            .collect();
        assert!(
            wrote_outside.is_empty(),
            "writes outside the target's folder: {wrote_outside:?}"
        );
        // Controls: the add read the audio, and wrote the library.
        assert!(
            events
                .iter()
                .any(|(e, at, _)| *at == lib.audio && e.contains(ReadFlags::OPEN)),
            "{events:?}"
        );
        assert!(
            events
                .iter()
                .any(|(e, at, _)| at.starts_with(&library_folder) && e.intersects(WRITES)),
            "{events:?}"
        );
    };
    added(add_track(&lib.master, &local, &granted(Some(&map))));
    only_the_target(&drain(&fd, &watches));
    let other = click_wav(&lib.audio.join("x.wav"), 120.0, 10.0);
    drain(&fd, &watches);
    added(add_track(&lib.master, &other, &row_only(Some(&map))));
    only_the_target(&drain(&fd, &watches));
    assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"keep");
}
