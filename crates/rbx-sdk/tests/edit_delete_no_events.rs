//! `delete_tracks` and inotify. A library in use (each sidecar file of the
//! database beside the copy) or a program running: refused with
//! `master.db` never opened, so never opened for writing, and its bytes as
//! they were.
//! With write access: nothing written outside the target's folder that is
//! watched (its private temp copies are elsewhere), and the audio files the
//! map names and the share folder (with the tracks' analysis and artwork
//! files in it) not even opened. A delete that finds no live track does not
//! modify `master.db`. Own binary on purpose (see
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

mod edit_common;

use std::fs;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};

use edit_common::{
    delete_granted, delete_refused, delete_tracks, deleted, ids, library, rows_a_delete_leaves,
    ARTWORK,
};
use rbx_sdk::testing::{with_apps_running, LibrarySpec};
use rbx_sdk::{DeleteRefusalReason, RunningApp};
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
fn a_library_in_use_is_never_opened_and_a_granted_delete_writes_only_its_target() {
    let lib = library(&LibrarySpec::default());
    rows_a_delete_leaves(&lib, "10000");
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    // The analysis and artwork files a delete leaves in the share folder.
    let analysis = lib.share.join("PIONEER/USBANLZ/fix00");
    fs::create_dir_all(&analysis).unwrap();
    let dat = analysis.join("ANLZ0000.DAT");
    fs::write(&dat, b"dat").unwrap();
    let artwork = lib.share.join(ARTWORK.trim_start_matches('/'));
    let artwork_folder = artwork.parent().unwrap().to_path_buf();
    fs::create_dir_all(&artwork_folder).unwrap();
    fs::write(&artwork, b"art").unwrap();
    // The files the map names for the tracks: a delete opens no audio file.
    let audio_folder = lib.audio.join("alpha");
    fs::create_dir(&audio_folder).unwrap();
    let sunrise = audio_folder.join("sunrise-groove.mp3");
    let deep = audio_folder.join("deep-current.mp3");
    for audio in [&sunrise, &deep] {
        fs::write(audio, b"not really audio").unwrap();
    }
    let map = format!("/library-prefix/music={}", lib.audio.display());
    let options = delete_granted(Some(&map));
    let folder = lib.folder();

    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    let watches: Vec<(i32, PathBuf)> = [
        folder.clone(),
        lib.master.clone(),
        lib.share.clone(),
        lib.share.join("PIONEER"),
        lib.share.join("PIONEER/Artwork"),
        artwork_folder.clone(),
        artwork.clone(),
        lib.share.join("PIONEER/USBANLZ"),
        analysis.clone(),
        dat.clone(),
        lib.audio.clone(),
        audio_folder.clone(),
        sunrise.clone(),
        deep.clone(),
        outside.clone(),
        lib.root.path().to_path_buf(),
    ]
    .iter()
    .map(|p| watch(&fd, p))
    .collect();
    drain(&fd, &watches);

    // In use: each file kind on its own, empty and not.
    let bytes = fs::read(&lib.master).unwrap();
    let given = ids(&["10000"]);
    for name in ["master.db-wal", "master.db-shm", "master.db-journal"] {
        for content in [&b""[..], b"in use"] {
            fs::write(folder.join(name), content).unwrap();
            drain(&fd, &watches);
            let r = delete_refused(delete_tracks(&lib.master, &given, &options));
            assert_eq!(
                r.reason,
                DeleteRefusalReason::NotAtRest,
                "{name}: {}",
                r.message
            );
            let events = drain(&fd, &watches);
            let wrote: Vec<_> = events
                .iter()
                .filter(|(e, _, _)| e.intersects(WRITES))
                .collect();
            assert!(wrote.is_empty(), "{name}: writes while in use: {wrote:?}");
            let on_master: Vec<_> = events
                .iter()
                .filter(|(_, at, n)| *at == lib.master || n == "master.db")
                .collect();
            assert!(
                on_master.is_empty(),
                "{name}: master.db was opened: {on_master:?}"
            );
            assert_eq!(fs::read(&lib.master).unwrap(), bytes, "{name}");
            fs::remove_file(folder.join(name)).unwrap();
        }
    }
    drain(&fd, &watches);

    // A program running (the process check stood in for): refused
    // `app_running` the same way, `master.db` never opened.
    let r = delete_refused(with_apps_running(&[RunningApp::Rbxport], || {
        rbx_sdk::delete_tracks(&lib.master, &given, &options)
    }));
    assert_eq!(r.reason, DeleteRefusalReason::AppRunning, "{}", r.message);
    let events = drain(&fd, &watches);
    let wrote: Vec<_> = events
        .iter()
        .filter(|(e, _, _)| e.intersects(WRITES))
        .collect();
    assert!(wrote.is_empty(), "writes while rbxport runs: {wrote:?}");
    let on_master: Vec<_> = events
        .iter()
        .filter(|(_, at, n)| *at == lib.master || n == "master.db")
        .collect();
    assert!(
        on_master.is_empty(),
        "master.db was opened while rbxport runs: {on_master:?}"
    );
    assert_eq!(fs::read(&lib.master).unwrap(), bytes);
    drain(&fd, &watches);

    // Granted: writes inside the target's folder only; the audio, the share
    // folder and its files, and everything else watched are not even
    // opened.
    let untouched = [
        lib.share.clone(),
        lib.share.join("PIONEER"),
        lib.share.join("PIONEER/Artwork"),
        artwork_folder.clone(),
        artwork.clone(),
        lib.share.join("PIONEER/USBANLZ"),
        analysis.clone(),
        dat.clone(),
        lib.audio.clone(),
        audio_folder.clone(),
        sunrise.clone(),
        deep.clone(),
        outside.clone(),
    ];
    for (round, (delete, removes)) in [
        (ids(&["10000"]), true),
        (ids(&["10001", "424242"]), true),
        // Found nowhere now: the writer opens the copy and writes nothing.
        (ids(&["10000", "10001"]), false),
    ]
    .into_iter()
    .enumerate()
    {
        let d = deleted(delete_tracks(&lib.master, &delete, &options));
        assert_eq!(d.tracks.is_empty(), !removes, "round {round}");
        if round == 0 {
            assert_eq!(d.tracks[0].local_path, sunrise.to_string_lossy());
            assert_eq!(d.tracks[0].artwork_path.as_deref(), Some(ARTWORK));
        }
        let events = drain(&fd, &watches);
        let outside_writes: Vec<_> = events
            .iter()
            .filter(|(e, at, _)| e.intersects(WRITES) && !at.starts_with(&folder))
            .collect();
        assert!(
            outside_writes.is_empty(),
            "round {round}: writes outside the target's folder: {outside_writes:?}"
        );
        let opened: Vec<_> = events
            .iter()
            .filter(|(_, at, _)| untouched.contains(at))
            .collect();
        assert!(opened.is_empty(), "round {round}: touched: {opened:?}");
        // The control: a delete that removed tracks wrote the library, and
        // one that found none did not.
        let modified = events
            .iter()
            .any(|(e, at, _)| *at == lib.master && e.contains(ReadFlags::MODIFY));
        assert_eq!(modified, removes, "round {round}: {events:?}");
    }
    assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"keep");
    for audio in [&sunrise, &deep] {
        assert_eq!(fs::read(audio).unwrap(), b"not really audio");
    }
    assert_eq!(fs::read(&dat).unwrap(), b"dat");
    assert_eq!(fs::read(&artwork).unwrap(), b"art");
}
