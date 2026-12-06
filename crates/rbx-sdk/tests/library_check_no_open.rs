//! The in-use read opens nothing but the folder, and the check lists the
//! folder before it copies anything, both by inotify on the library's
//! folder:
//!
//! - `library_in_use` raises events on the folder itself only (its open
//!   for the listing, its close), none on any file in it, `master.db`
//!   included, and nothing that writes;
//! - `check_library` raises the folder's open before `master.db`'s and
//!   again after `master.db` is closed (the second listing), opens
//!   `master.db` for reading only, and writes nothing in the folder (its
//!   private copy is elsewhere).
//!
//! Own binary on purpose (see `library_paths_no_open.rs`): the claim is
//! about everything the process does while the watch is on. Keep it the
//! only test here.
//!
//! Linux only (inotify), feature `rekordbox`.
#![cfg(all(feature = "rekordbox", target_os = "linux"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::mem::MaybeUninit;

use rbx_sdk::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{check_library, library_in_use, LibraryOptions};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};

/// Every event waiting on the watch: what happened, and to which entry
/// (`""` for the watched folder itself).
fn drain(fd: &rustix::fd::OwnedFd) -> Vec<(ReadFlags, String)> {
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
                seen.push((event.events(), name));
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

#[test]
fn the_in_use_read_only_lists_and_the_check_lists_first() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    // In use, so the listing has something to find.
    fs::write(dir.path().join("master.db-shm"), b"").unwrap();
    let before = fs::read(&master).unwrap();

    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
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
    inotify::add_watch(&fd, dir.path(), all).unwrap();
    drain(&fd);

    // The read: the folder's own events, nothing on a file.
    let found = library_in_use(&master).unwrap();
    assert_eq!(found.files, ["master.db-shm"]);
    let seen = drain(&fd);
    assert!(
        seen.iter()
            .any(|(flags, name)| name.is_empty()
                && flags.contains(ReadFlags::OPEN | ReadFlags::ISDIR)),
        "the listing did not show: {seen:?}"
    );
    for (flags, name) in &seen {
        assert!(
            name.is_empty() && flags.contains(ReadFlags::ISDIR),
            "the in-use read touched an entry: {seen:?}"
        );
        assert!(!flags.intersects(WRITES), "a write: {seen:?}");
    }

    // The check: the listing first, then the copy reads master.db (and the
    // companion beside it), then the listing again; nothing in the folder
    // is written.
    let options = LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        ..LibraryOptions::default()
    };
    let check = check_library(&master, &options);
    assert_eq!(check.intact, Some(true), "{check:?}");
    let seen = drain(&fd);
    let opened = |entry: &str| {
        seen.iter()
            .position(|(flags, name)| name == entry && flags.contains(ReadFlags::OPEN))
            .unwrap_or_else(|| panic!("no open of `{entry}`: {seen:?}"))
    };
    assert!(
        opened("") < opened("master.db"),
        "the folder was not listed before master.db was opened: {seen:?}"
    );
    let closed = seen
        .iter()
        .rposition(|(flags, name)| name == "master.db" && flags.contains(ReadFlags::CLOSE_NOWRITE))
        .unwrap_or_else(|| panic!("master.db was not closed: {seen:?}"));
    assert!(
        seen[closed..]
            .iter()
            .any(|(flags, name)| name.is_empty()
                && flags.contains(ReadFlags::OPEN | ReadFlags::ISDIR)),
        "the folder was not listed again after the copy: {seen:?}"
    );
    assert_eq!(
        check.in_use.as_ref().map(|u| u.files.clone()),
        Some(vec!["master.db-shm".to_string()])
    );
    for (flags, name) in &seen {
        assert!(!flags.intersects(WRITES), "a write: {seen:?}");
        assert!(
            name.is_empty() || name == "master.db" || name == "master.db-shm",
            "the check touched `{name}`: {seen:?}"
        );
    }
    assert!(
        seen.iter()
            .any(|(flags, name)| name == "master.db" && flags.contains(ReadFlags::CLOSE_NOWRITE)),
        "master.db was not opened for reading: {seen:?}"
    );
    assert_eq!(fs::read(&master).unwrap(), before);

    // The control: the watch is not blind to a write.
    drop(fs::OpenOptions::new().write(true).open(&master).unwrap());
    let seen = drain(&fd);
    assert!(
        seen.iter()
            .any(|(flags, name)| name == "master.db" && flags.contains(ReadFlags::CLOSE_WRITE)),
        "a write-mode open did not show: {seen:?}"
    );
}
