//! `LibraryCopy::preview_export` and inotify: the preview writes nothing.
//! Every folder under the stick standing in for a USB, and every folder
//! under the library (its `master.db`, its share folder with the analysis
//! and artwork files) and the audio, is watched; through a preview of an
//! empty folder, of a folder holding this library's export (up to date,
//! and with a new playlist asked), of a rekordbox stick, of another
//! library's export (refused by upstream's preview), of a folder whose lock
//! a writer holds (`folder_busy`) and of one with a pending journal
//! (`would_recover_first`), no event that writes is seen: nothing made,
//! changed, moved or removed, no lock file made. Upstream's export, which
//! makes the folders being previewed, runs before the watch starts.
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
use rbx_sdk::{ExportRefusalReason, PreviewVerdict};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use usb_common::{export, request, track, usb_library, DB_ID, OTHER_DB_ID};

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
fn a_preview_writes_nothing_to_the_folder_or_the_library() {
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
    let lock = busy.join(".rbxport-write.lock");
    fs::write(&lock, b"").unwrap();
    let lock_holder = fs::File::open(&lock).unwrap();
    fs2::FileExt::lock_exclusive(&lock_holder).unwrap();
    let pending = lib.stick("pending");
    export(&copy, &pending, &request(&[ids::PEAK], &[]));
    fs::create_dir(pending.join(".rbxport-publication")).unwrap();

    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    let mut watches = Vec::new();
    watch_tree(&fd, lib.root.path(), &mut watches);
    drain(&fd, &watches);

    let r = request(&[ids::SETS, ids::FAST], &[&track(9)]);
    let cases = [
        (&empty, PreviewVerdict::WouldExport),
        (&ours, PreviewVerdict::WouldExport),
        (&rekordbox, PreviewVerdict::WouldExport),
        (&theirs, PreviewVerdict::WouldRefuse),
        (&busy, PreviewVerdict::WouldRefuse),
        (&pending, PreviewVerdict::WouldRecoverFirst),
    ];
    for (folder, verdict) in cases {
        let p = copy.preview_export(folder, &r).unwrap();
        assert_eq!(p.verdict, verdict, "{}: {p:?}", folder.display());
    }
    let up_to_date = copy
        .preview_export(&ours, &request(&[ids::WARM_UP], &[&track(8)]))
        .unwrap();
    assert_eq!(
        up_to_date.verdict,
        PreviewVerdict::UpToDate,
        "{up_to_date:?}"
    );
    let refused = copy.preview_export(&busy, &r).unwrap();
    assert_eq!(
        refused.refusal.unwrap().reason,
        ExportRefusalReason::FolderBusy
    );

    let writes: Vec<_> = drain(&fd, &watches)
        .into_iter()
        .filter(|(events, _, _)| events.intersects(WRITES))
        .collect();
    assert!(writes.is_empty(), "the preview wrote: {writes:?}");
    // No lock file was made where there was none.
    assert!(!empty.join(".rbxport-write.lock").exists());
    assert_eq!(
        fs::read_dir(&empty).unwrap().count(),
        0,
        "the empty folder stays empty"
    );
    drop(lock_holder);
}
