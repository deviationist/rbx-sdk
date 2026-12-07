//! `edit_playlist` and inotify. A library in use (each sidecar file of the
//! database beside the copy) or a program running: refused with
//! `master.db` never opened, so never opened for writing, and its bytes as
//! they were. With write access: nothing written outside the target's
//! folder that is watched (its private temp copies are elsewhere), and the
//! share folder (with its artwork and analysis files) and the audio files
//! not even opened. A change refused after the writer opened the copy
//! (`wrong_kind`, `not_found`, `invalid_value`), a rename to the name the
//! node has, an add with nothing new and a remove with nothing found do
//! not modify `master.db`; a reorder does, also of the order it has. Own
//! binary on
//! purpose (see `library_paths_no_open.rs`): the claim is about everything
//! the process does while the watch is on. Keep it the only test here.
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
    add_tracks, create, delete, edit_playlist, library, playlist_edited, playlist_granted,
    playlist_refused, remove_tracks, rename, reorder,
};
use rbx_sdk::testing::{ids as playlist, with_apps_running, LibrarySpec};
use rbx_sdk::{NewPlaylistKind, PlaylistRefusalReason, RunningApp};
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
fn a_library_in_use_is_never_opened_and_a_granted_edit_writes_only_its_target() {
    let lib = library(&LibrarySpec::default());
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    // Files in the share folder and audio files a playlist edit never
    // reads: the tracks' analysis, an artwork file, the audio.
    let analysis = lib.share.join("PIONEER/USBANLZ/fix00");
    fs::create_dir_all(&analysis).unwrap();
    let dat = analysis.join("ANLZ0000.DAT");
    fs::write(&dat, b"dat").unwrap();
    let artwork_folder = lib.share.join("PIONEER/Artwork/0ab");
    fs::create_dir_all(&artwork_folder).unwrap();
    let artwork = artwork_folder.join("artwork.jpg");
    fs::write(&artwork, b"art").unwrap();
    let audio_folder = lib.audio.join("alpha");
    fs::create_dir(&audio_folder).unwrap();
    let sunrise = audio_folder.join("sunrise-groove.mp3");
    fs::write(&sunrise, b"not really audio").unwrap();
    let options = playlist_granted();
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
        outside.clone(),
        lib.root.path().to_path_buf(),
    ]
    .iter()
    .map(|p| watch(&fd, p))
    .collect();
    drain(&fd, &watches);

    let changes = [
        create("New", None, NewPlaylistKind::Playlist, Some(0)),
        rename(playlist::LOOSE, "Renamed"),
        delete(playlist::SETS),
        add_tracks(playlist::PEAK, &["10006"], false),
        remove_tracks(playlist::PEAK, &["10002"]),
        reorder(playlist::PEAK, &["10002"]),
    ];
    let quiet = |what: &str, events: &[(ReadFlags, PathBuf, String)], lib_master: &Path| {
        let wrote: Vec<_> = events
            .iter()
            .filter(|(e, _, _)| e.intersects(WRITES))
            .collect();
        assert!(wrote.is_empty(), "{what}: writes: {wrote:?}");
        let on_master: Vec<_> = events
            .iter()
            .filter(|(_, at, n)| at == lib_master || n == "master.db")
            .collect();
        assert!(
            on_master.is_empty(),
            "{what}: master.db was opened: {on_master:?}"
        );
    };

    // In use: each file kind on its own, empty and not.
    let bytes = fs::read(&lib.master).unwrap();
    for name in ["master.db-wal", "master.db-shm", "master.db-journal"] {
        for content in [&b""[..], b"in use"] {
            fs::write(folder.join(name), content).unwrap();
            drain(&fd, &watches);
            for change in &changes {
                let r = playlist_refused(edit_playlist(&lib.master, change, &options));
                assert_eq!(
                    r.reason,
                    PlaylistRefusalReason::NotAtRest,
                    "{name}: {}",
                    r.message
                );
            }
            quiet(name, &drain(&fd, &watches), &lib.master);
            assert_eq!(fs::read(&lib.master).unwrap(), bytes, "{name}");
            fs::remove_file(folder.join(name)).unwrap();
        }
    }
    drain(&fd, &watches);

    // A program running (the process check stood in for): refused
    // `app_running` the same way, `master.db` never opened.
    for change in &changes {
        let r = playlist_refused(with_apps_running(&[RunningApp::Rekordbox], || {
            rbx_sdk::edit_playlist(&lib.master, change, &options)
        }));
        assert_eq!(r.reason, PlaylistRefusalReason::AppRunning, "{}", r.message);
    }
    quiet("rekordbox running", &drain(&fd, &watches), &lib.master);
    assert_eq!(fs::read(&lib.master).unwrap(), bytes);
    drain(&fd, &watches);

    // Granted: writes inside the target's folder only; the share folder,
    // its files, the audio and everything else watched are not even
    // opened. A refusal after the writer opened the copy does not modify
    // `master.db`; each change made does.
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
        outside.clone(),
    ];
    // (the change, whether it is `edited`, whether it modifies the copy)
    let rounds = [
        (
            create(
                "Child",
                Some(playlist::LOOSE),
                NewPlaylistKind::Playlist,
                None,
            ),
            false,
            false,
        ),
        (rename("424242", "x"), false, false),
        (changes[0].clone(), true, true),
        (changes[1].clone(), true, true),
        // The name it has now: edited, nothing written.
        (changes[1].clone(), true, false),
        // The members: a folder, a track held twice, a track not live,
        // refused after the writer opened the copy.
        (add_tracks(playlist::SETS, &["10006"], false), false, false),
        (reorder(playlist::WARM_UP, &["10001"]), false, false),
        (add_tracks(playlist::PEAK, &["424242"], false), false, false),
        (changes[3].clone(), true, true),
        // Nothing new, nothing found: edited, nothing written.
        (changes[3].clone(), true, false),
        (remove_tracks(playlist::PEAK, &["10011"]), true, false),
        (changes[4].clone(), true, true),
        // A reorder writes every entry, also of the order it has.
        (changes[5].clone(), true, true),
        (reorder(playlist::PEAK, &["10007"]), true, true),
        (changes[2].clone(), true, true),
        // Gone now: found nowhere, nothing written.
        (delete(playlist::SETS), false, false),
    ];
    for (round, (change, edited, writes)) in rounds.into_iter().enumerate() {
        let outcome = edit_playlist(&lib.master, &change, &options);
        if edited {
            playlist_edited(outcome);
        } else {
            playlist_refused(outcome);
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
        let modified = events
            .iter()
            .any(|(e, at, _)| *at == lib.master && e.contains(ReadFlags::MODIFY));
        assert_eq!(modified, writes, "round {round}: {events:?}");
    }
    assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"keep");
    assert_eq!(fs::read(&sunrise).unwrap(), b"not really audio");
    assert_eq!(fs::read(&dat).unwrap(), b"dat");
    assert_eq!(fs::read(&artwork).unwrap(), b"art");
}
