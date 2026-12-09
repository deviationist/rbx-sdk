//! `edit_cue` and inotify. A library in use (each sidecar file of the
//! database beside the copy) or a program running: refused with
//! `master.db` never opened, so never opened for writing, and its bytes as
//! they were. With write access: nothing written outside the target's
//! folder that is watched (its private temp copies are elsewhere), and the
//! share folder (with its artwork and analysis files) and the audio files
//! not even opened: a cue edit writes no analysis file. A change refused
//! after the writer opened the copy (`pad_taken`, `not_found`), a memory
//! add (a cue point or a loop) that matches an entry, a pad move to the
//! cue's own pad and an Active
//! Loop set to the state it has do not modify `master.db`; a colour or a
//! comment the cue holds already does, as upstream writes it again. Own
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

use edit_common::{cue_edited, cue_granted, cue_refused, edit_cue, library};
use rbx_sdk::testing::{with_apps_running, LibrarySpec};
use rbx_sdk::{CueChange, CuePad, CueRefusalReason, RunningApp};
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
fn a_library_in_use_is_never_opened_and_a_granted_cue_edit_writes_only_its_target() {
    let lib = library(&LibrarySpec::default());
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    // Files in the share folder and audio files a cue edit never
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
    let options = cue_granted();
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

    let add = |track: &str, pad: CuePad, position_ms: u32| CueChange::Add {
        track: track.into(),
        pad,
        position_ms,
    };
    let add_loop = |track: &str, pad: CuePad, in_ms: u32, out_ms: u32| CueChange::AddLoop {
        track: track.into(),
        pad,
        in_ms,
        out_ms,
        beats: Some(rbx_sdk::BeatLoop {
            numerator: 4,
            denominator: 1,
        }),
    };
    let comment = |cue: &str, text: &str| CueChange::Comment {
        cue: cue.into(),
        comment: text.into(),
    };
    let changes = [
        add("10000", CuePad::Hot('C'), 3000),
        CueChange::Pad {
            cue: "9003".into(),
            pad: 'A',
        },
        CueChange::Color {
            cue: "9001".into(),
            color: Some(22),
        },
        comment("9001", "Drop"),
        CueChange::ActiveLoop {
            cue: "9005".into(),
            on: true,
        },
        CueChange::Delete { cue: "9001".into() },
        add_loop("10000", CuePad::Hot('E'), 5000, 6875),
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
                let r = cue_refused(edit_cue(&lib.master, change, &options));
                assert_eq!(
                    r.reason,
                    CueRefusalReason::NotAtRest,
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
        let r = cue_refused(with_apps_running(&[RunningApp::Rekordbox], || {
            rbx_sdk::edit_cue(&lib.master, change, &options)
        }));
        assert_eq!(r.reason, CueRefusalReason::AppRunning, "{}", r.message);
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
        // A taken pad, a cue no row has, a comment the app never sends:
        // refused after (or before) the writer opened the copy.
        (add("10000", CuePad::Hot('A'), 3000), false, false),
        (comment("424242", "x"), false, false),
        (comment("9001", "a\nb"), false, false),
        (changes[0].clone(), true, true),
        // Within 20 ms of the memory cue at 500 ms: matched, not written.
        (add("10000", CuePad::Memory, 510), true, false),
        (add("10000", CuePad::Memory, 9000), true, true),
        (changes[1].clone(), true, true),
        // Its own pad now: not called.
        (changes[1].clone(), true, false),
        (changes[2].clone(), true, true),
        // The same colour and comment again: written again.
        (changes[2].clone(), true, true),
        (changes[3].clone(), true, true),
        (changes[3].clone(), true, true),
        (changes[4].clone(), true, true),
        // The state it has: upstream writes nothing.
        (changes[4].clone(), true, false),
        (changes[5].clone(), true, true),
        // Gone now: not found, nothing written.
        (changes[5].clone(), false, false),
        // A loop: on a taken pad refused; added, two transactions on the
        // copy; a memory loop within 20 ms at both ends matched.
        (
            add_loop("10000", CuePad::Hot('A'), 5000, 6000),
            false,
            false,
        ),
        (changes[6].clone(), true, true),
        (add_loop("10001", CuePad::Memory, 8010, 15_990), true, false),
        (
            add_loop("10000", CuePad::Memory, 20_000, 21_875),
            true,
            true,
        ),
    ];
    for (round, (change, edited, writes)) in rounds.into_iter().enumerate() {
        let outcome = edit_cue(&lib.master, &change, &options);
        if edited {
            cue_edited(outcome);
        } else {
            cue_refused(outcome);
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
