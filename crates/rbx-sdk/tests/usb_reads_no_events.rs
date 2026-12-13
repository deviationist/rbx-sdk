//! `read_folder`, `verify_folder` and inotify: the folder reads write
//! nothing. Every folder under the sticks standing in for a USB, and every
//! folder under the library and the audio, is watched; through both reads
//! (with and without a library) of an empty folder, of this library's
//! export, of one under `.PIONEER` only, of a rekordbox stick, of another
//! library's export, of a folder whose lock a writer holds (`busy`), of one
//! with a pending journal (`recovery_pending`, which nothing recovers), of
//! one with libraries under both roots, of one whose two libraries
//! disagree and of one with a rollback journal beside `exportLibrary.db`
//! (`exportLibrary.db-journal`, which a read-only open must leave), no
//! event that writes is seen: nothing made, changed, moved or removed, no
//! lock file made. Upstream's export, which makes the folders, runs before the watch
//! starts.
//!
//! Own binary on purpose (as the edit tests' `*_no_events.rs`): the claim
//! is about everything the process does while the watch is on. Keep it the
//! only test here. Linux only (inotify).
#![cfg(all(feature = "rekordbox", target_os = "linux"))]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod usb_common;

use std::fs;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};

use rbx_sdk::testing::ids;
use rbx_sdk::{read_folder, verify_folder, FolderState};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use usb_common::{export, export_at, request, track, usb_library, DB_ID, OTHER_DB_ID};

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
    .union(ReadFlags::DELETE_SELF)
    .union(ReadFlags::MOVED_FROM)
    .union(ReadFlags::MOVED_TO)
    .union(ReadFlags::MOVE_SELF);

/// A watch on `dir` and on every folder under it.
fn watch_tree(fd: &rustix::fd::OwnedFd, dir: &Path, out: &mut Vec<(i32, PathBuf)>) {
    let all = WatchFlags::OPEN
        | WatchFlags::ACCESS
        | WatchFlags::CLOSE_WRITE
        | WatchFlags::CLOSE_NOWRITE
        | WatchFlags::MODIFY
        | WatchFlags::ATTRIB
        | WatchFlags::CREATE
        | WatchFlags::DELETE
        | WatchFlags::DELETE_SELF
        | WatchFlags::MOVED_FROM
        | WatchFlags::MOVED_TO
        | WatchFlags::MOVE_SELF;
    out.push((inotify::add_watch(fd, dir, all).unwrap(), dir.to_path_buf()));
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            watch_tree(fd, &entry.path(), out);
        }
    }
}

#[test]
fn the_folder_reads_write_nothing() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let other = usb_library(OTHER_DB_ID);
    let copy = lib.copy();
    let empty = lib.stick("empty");
    let ours = lib.stick("ours");
    export(&copy, &ours, &request(&[ids::WARM_UP], &[&track(8)]));
    let rekordbox = lib.stick("rekordbox");
    export(&copy, &rekordbox, &request(&[ids::LOOSE], &[]));
    fs::remove_file(rekordbox.join("PIONEER/rbxport/manifest.json")).unwrap();
    let theirs = lib.stick("theirs");
    export(&other.copy(), &theirs, &request(&[ids::LOOSE], &[]));
    let busy = lib.stick("busy");
    export(&copy, &busy, &request(&[ids::PEAK], &[]));
    let lock_holder = fs::File::open(busy.join(".rbxport-write.lock")).unwrap();
    fs2::FileExt::lock_exclusive(&lock_holder).unwrap();
    let pending = lib.stick("pending");
    export(&copy, &pending, &request(&[ids::PEAK], &[]));
    fs::create_dir(pending.join(".rbxport-publication")).unwrap();
    let both = lib.stick("both");
    export(&copy, &both, &request(&[ids::PEAK], &[]));
    fs::create_dir(both.join(".PIONEER")).unwrap();
    fs::write(both.join(".PIONEER/DEVSETTING.DAT"), b"x").unwrap();
    let disagree = lib.stick("disagree");
    export(&copy, &disagree, &request(&[ids::WARM_UP], &[]));
    fs::copy(
        rekordbox.join("PIONEER/rekordbox/exportLibrary.db"),
        disagree.join("PIONEER/rekordbox/exportLibrary.db"),
    )
    .unwrap();
    fs::remove_file(disagree.join("PIONEER/rbxport/manifest.json")).unwrap();
    let hidden = lib.stick("hidden");
    export_at(
        &copy,
        &hidden,
        &request(&[ids::WARM_UP], &[]),
        Some(rbl_export::ExportRoot::Hidden),
    );
    assert!(hidden.join(".PIONEER/rekordbox/exportLibrary.db").is_file());
    assert!(!hidden.join("PIONEER").exists());
    let journal = lib.stick("journal");
    export(&copy, &journal, &request(&[ids::PEAK], &[]));
    let journal_file = journal.join("PIONEER/rekordbox/exportLibrary.db-journal");
    fs::write(&journal_file, b"").unwrap();

    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    let mut watches = Vec::new();
    watch_tree(&fd, lib.root.path(), &mut watches);
    drain(&fd, &watches);

    let cases = [
        (&empty, FolderState::Empty, false),
        (&ours, FolderState::Export, true),
        (&hidden, FolderState::Export, true),
        (&rekordbox, FolderState::Export, true),
        (&theirs, FolderState::Export, true),
        (&busy, FolderState::Busy, false),
        (&pending, FolderState::RecoveryPending, false),
        (&both, FolderState::Export, false),
        (&disagree, FolderState::Export, false),
        (&journal, FolderState::Export, true),
    ];
    for (folder, state, ok) in cases {
        for library in [None, Some(&copy)] {
            let info = read_folder(folder, library).unwrap();
            assert_eq!(info.state, state, "{}: {info:?}", folder.display());
        }
        let verify = verify_folder(folder).unwrap();
        assert_eq!(verify.state, state, "{}: {verify:?}", folder.display());
        assert_eq!(verify.ok, ok, "{}: {verify:?}", folder.display());
    }
    // What the reads opened: the watch saw them read, so it was on.
    let seen = drain(&fd, &watches);
    assert!(
        seen.iter()
            .any(|(events, at, name)| events.contains(ReadFlags::OPEN)
                && at.ends_with("ours/PIONEER/rekordbox")
                && name == "export.pdb"),
        "the watch saw no read"
    );
    let writes: Vec<_> = seen
        .into_iter()
        .filter(|(events, _, _)| events.intersects(WRITES))
        .collect();
    assert!(writes.is_empty(), "the reads wrote: {writes:?}");
    assert!(!empty.join(".rbxport-write.lock").exists());
    assert_eq!(
        fs::read_dir(&empty).unwrap().count(),
        0,
        "the empty folder stays empty"
    );
    assert!(pending.join(".rbxport-publication").is_dir());
    assert_eq!(fs::read(&journal_file).unwrap(), b"", "the journal is left");
    drop(lock_holder);
}
