//! `edit_track` of `artwork` and inotify. A library in use: refused with
//! `master.db` and the image never opened. An artwork set writes only the
//! target, its new folder in the share (and a new three-character folder),
//! and private copies in the temp folder (the library reads' and the
//! image's), which are gone when it returns; the image given, the old
//! artwork's files and everything else are never written. A clear, and a
//! clear of a track without artwork, write nothing in the share and do not
//! even open it. Own binary on purpose (see `library_paths_no_open.rs`):
//! the claim is about everything the process does while the watch is on,
//! and the test points `TMPDIR` at a folder it watches. Keep it the only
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

use edit_common::{edit_granted, edit_refused, edit_track, edited, library, raw_sql, set};
use rbx_sdk::testing::{jpeg_image, png_image, LibrarySpec};
use rbx_sdk::{EditField, EditRefusalReason, FieldValue};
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

/// The old artwork of the track that has one.
const OLD: &str = "PIONEER/Artwork/0ab/0ab12345-6789-4abc-8def-0123456789ab";

#[test]
fn an_artwork_set_writes_only_its_new_folder_and_private_copies() {
    let lib = library(&LibrarySpec::default());
    let old = lib.share.join(OLD);
    fs::create_dir_all(&old).unwrap();
    for name in ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"] {
        fs::write(old.join(name), jpeg_image(20, 20)).unwrap();
    }
    raw_sql(
        &lib,
        &format!("UPDATE djmdContent SET ImagePath = '/{OLD}/artwork.jpg' WHERE ID = '10002';"),
    );
    let images = lib.root.path().join("images");
    fs::create_dir(&images).unwrap();
    let image = images.join("cover.png");
    let bytes = png_image(300, 100);
    fs::write(&image, &bytes).unwrap();
    let outside = lib.root.path().join("outside");
    fs::create_dir(&outside).unwrap();
    // The temp folder every private copy goes to, watched.
    let tmp = lib.root.path().join("tmp");
    fs::create_dir(&tmp).unwrap();
    std::env::set_var("TMPDIR", &tmp);
    assert_eq!(std::env::temp_dir(), tmp);

    let folder = lib.folder();
    let artwork = lib.share.join("PIONEER/Artwork");
    let bucket_old = artwork.join("0ab");
    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    let in_share = [
        lib.share.clone(),
        lib.share.join("PIONEER"),
        artwork.clone(),
        lib.share.join("PIONEER/USBANLZ"),
        bucket_old.clone(),
        old.clone(),
    ];
    let mut paths = vec![
        folder.clone(),
        lib.master.clone(),
        images.clone(),
        image.clone(),
        outside.clone(),
        tmp.clone(),
        lib.root.path().to_path_buf(),
    ];
    paths.extend(in_share.iter().cloned());
    paths.extend(
        ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"]
            .iter()
            .map(|n| old.join(n)),
    );
    let watches: Vec<(i32, PathBuf)> = paths.iter().map(|p| watch(&fd, p)).collect();
    drain(&fd, &watches);
    let options = edit_granted(None);
    let value = image.to_string_lossy().into_owned();

    // In use: refused, `master.db` and the image never opened.
    fs::write(folder.join("master.db-journal"), b"").unwrap();
    drain(&fd, &watches);
    let r = edit_refused(edit_track(
        &lib.master,
        "10001",
        &set(EditField::Artwork, &value),
        &options,
    ));
    assert_eq!(r.reason, EditRefusalReason::NotAtRest, "{}", r.message);
    let events = drain(&fd, &watches);
    let wrote: Vec<_> = events
        .iter()
        .filter(|(e, _, _)| e.intersects(WRITES))
        .collect();
    assert!(wrote.is_empty(), "writes while in use: {wrote:?}");
    let opened: Vec<_> = events
        .iter()
        .filter(|(_, at, n)| *at == lib.master || n == "master.db" || *at == image)
        .collect();
    assert!(opened.is_empty(), "opened while in use: {opened:?}");
    fs::remove_file(folder.join("master.db-journal")).unwrap();
    drain(&fd, &watches);

    // Sets, the second of the same image, then clears.
    for (id, value) in [
        ("10001", value.as_str()),
        ("10001", value.as_str()),
        ("10002", ""),
        ("10003", ""),
    ] {
        let e = edited(edit_track(
            &lib.master,
            id,
            &set(EditField::Artwork, value),
            &options,
        ));
        let events = drain(&fd, &watches);
        let writes: Vec<_> = events
            .iter()
            .filter(|(e, _, _)| e.intersects(WRITES))
            .collect();
        // Nothing written beside the target in its folder, or outside.
        let beside: Vec<_> = writes
            .iter()
            .filter(|(_, at, n)| {
                *at == lib.root.path() || *at == outside || at.starts_with(&images) || {
                    // The database and its own journal, as for any edit.
                    *at == folder && !n.starts_with("master.db") && n != "share"
                }
            })
            .collect();
        assert!(beside.is_empty(), "{id} {value:?}: {beside:?}");
        assert!(
            !writes
                .iter()
                .any(|(_, at, n)| *at == folder && n == "share"),
            "{id}: the share folder itself"
        );
        // The old artwork's files: never opened.
        let on_old: Vec<_> = events
            .iter()
            .filter(|(_, at, _)| at.starts_with(&old))
            .collect();
        assert!(on_old.is_empty(), "{id} {value:?}: {on_old:?}");
        // The private copies are gone.
        assert_eq!(
            fs::read_dir(&tmp).unwrap().count(),
            0,
            "{id} {value:?}: temp folder left"
        );
        let private_image = events.iter().any(|(e, at, n)| {
            *at == tmp && e.contains(ReadFlags::CREATE) && n.starts_with("rbx-sdk-artwork-")
        });
        let in_share_writes: Vec<_> = writes
            .iter()
            .filter(|(_, at, _)| in_share.contains(at))
            .collect();
        if value.is_empty() {
            assert!(!private_image, "{id}: a clear copies no image");
            assert!(in_share_writes.is_empty(), "{id}: {in_share_writes:?}");
            let opened: Vec<_> = events
                .iter()
                .filter(|(_, at, _)| in_share.contains(at))
                .collect();
            assert!(
                opened.is_empty(),
                "{id}: a clear looked in the share: {opened:?}"
            );
            continue;
        }
        assert!(private_image, "the image's private copy in the temp folder");
        // Only the new folder: `<b>` made in Artwork when new, `<uuid>` in
        // `<b>` when `<b>` is watched (`0ab`).
        let Some(FieldValue::Text(path)) = &e.after else {
            panic!("{e:?}");
        };
        let parts: Vec<&str> = path
            .trim_start_matches("/PIONEER/Artwork/")
            .split('/')
            .collect();
        let (bucket, uuid) = (parts[0], parts[1]);
        for (flags, at, name) in &in_share_writes {
            let allowed = (*at == artwork && name == bucket && flags.contains(ReadFlags::CREATE))
                || (*at == artwork.join(bucket) && name == uuid);
            assert!(
                allowed,
                "{path}: a write in the share: {flags:?} {at:?} {name}"
            );
        }
        assert!(lib.share.join(&path[1..]).is_file(), "{path} filed");
        assert_eq!(fs::read(&image).unwrap(), bytes, "the image as it was");
    }
    assert!(fs::read_dir(&outside).unwrap().next().is_none());
}
