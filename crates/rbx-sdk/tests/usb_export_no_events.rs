//! `export_to_folder` and inotify: a refused export writes nothing. Every
//! folder under the library (its `master.db`, its share folder with the
//! analysis and artwork files), the audio and the folders standing in for
//! sticks is watched; through an export refused for each reason it gives
//! after the library is opened (a symlink, a folder inside the library's,
//! an id not in the library, a folder another program is writing,
//! rekordbox running, too little space, another library's export,
//! libraries under both roots), no event that writes is seen: nothing
//! made, changed, moved or removed, no lock file made. The exports that
//! make the folders run before the watch starts.
//!
//! Own binary on purpose (as the edit tests' `*_no_events.rs`): the claim
//! is about everything the process does while the watch is on. Keep it the
//! only test here. Linux only (inotify), feature `write`.
#![cfg(all(feature = "write", target_os = "linux"))]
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

use rbx_sdk::testing::{ids, with_apps_running, with_free_space};
use rbx_sdk::{ExportOutcome, ExportRefusalReason, RunningApp};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use usb_common::{exported, request, track, usb_library, write, DB_ID, OTHER_DB_ID};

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
fn a_refused_export_writes_nothing() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let other = usb_library(OTHER_DB_ID);
    let empty = lib.stick("empty");
    let ours = lib.stick("ours");
    exported(&write(&lib, &ours, &request(&[ids::WARM_UP], &[&track(8)])).outcome);
    let theirs = lib.stick("theirs");
    exported(&write(&other, &theirs, &request(&[ids::LOOSE], &[])).outcome);
    let busy = lib.stick("busy");
    let lock = busy.join(".rbxport-write.lock");
    fs::write(&lock, b"").unwrap();
    let lock_holder = fs::File::open(&lock).unwrap();
    fs2::FileExt::lock_exclusive(&lock_holder).unwrap();
    let both = lib.stick("both");
    for root in ["PIONEER", ".PIONEER"] {
        fs::create_dir_all(both.join(root)).unwrap();
        fs::write(both.join(root).join("DEVSETTING.DAT"), b"x").unwrap();
    }
    let link = lib.root.path().join("link");
    std::os::unix::fs::symlink(&empty, &link).unwrap();
    let inside = lib.folder().join("inside");
    fs::create_dir(&inside).unwrap();

    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    let mut watches = Vec::new();
    watch_tree(&fd, lib.root.path(), &mut watches);
    drain(&fd, &watches);

    let r = request(&[ids::SETS, ids::FAST], &[&track(9)]);
    let refused = |folder: &Path, r: &rbx_sdk::ExportRequest| -> ExportRefusalReason {
        match write(&lib, folder, r).outcome {
            ExportOutcome::Refused(refusal) => refusal.reason,
            other => panic!("{}: not refused: {other:#?}", folder.display()),
        }
    };
    assert_eq!(refused(&link, &r), ExportRefusalReason::TargetUnsafe);
    assert_eq!(refused(&inside, &r), ExportRefusalReason::TargetUnsafe);
    assert_eq!(
        refused(&empty, &request(&["424242"], &[])),
        ExportRefusalReason::NotFound
    );
    assert_eq!(
        refused(&ours, &request(&[], &["424242"])),
        ExportRefusalReason::NotFound
    );
    assert_eq!(refused(&busy, &r), ExportRefusalReason::FolderBusy);
    assert_eq!(
        with_apps_running(&[RunningApp::Rekordbox], || refused(&ours, &r)),
        ExportRefusalReason::AppRunning
    );
    assert_eq!(
        with_free_space(1000, || refused(&empty, &r)),
        ExportRefusalReason::NoSpace
    );
    assert_eq!(
        with_free_space(1000, || refused(&ours, &r)),
        ExportRefusalReason::NoSpace
    );
    assert_eq!(refused(&theirs, &r), ExportRefusalReason::Conflict);
    assert_eq!(refused(&both, &r), ExportRefusalReason::Conflict);

    let writes: Vec<_> = drain(&fd, &watches)
        .into_iter()
        .filter(|(events, _, _)| events.intersects(WRITES))
        .collect();
    assert!(writes.is_empty(), "a refused export wrote: {writes:?}");
    // No lock file was made where there was none.
    assert_eq!(
        fs::read_dir(&empty).unwrap().count(),
        0,
        "the empty folder stays empty"
    );
    drop(lock_holder);
    // The control: the watch sees an export that goes ahead.
    exported(&write(&lib, &empty, &request(&[ids::LOOSE], &[])).outcome);
    let seen = drain(&fd, &watches);
    assert!(
        seen.iter()
            .any(|(events, at, name)| events.contains(ReadFlags::CREATE)
                && *at == empty
                && name == "Contents"),
        "{seen:?}"
    );
}
