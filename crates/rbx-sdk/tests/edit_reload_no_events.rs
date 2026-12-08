//! `reload_tags` and inotify: the audio file is only ever read. A watch on
//! the audio file and its folder through every reload sees no modify,
//! close-write, attribute, create, delete or move event (the file is
//! opened and read, nothing more). A library in use: refused, and neither
//! `master.db` nor the audio file is opened. A reload of a track with no
//! artwork whose file has a cover writes only the target, its new folder in
//! the share (and a new three-character folder) and private copies in the
//! temp folder (the library reads'), which are gone when it returns. A
//! reload of a track with artwork writes nothing in the share and does not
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

use edit_common::{
    edit_granted, library, point_at, raw_sql, reload_refused, reload_tags, reloaded, tagged_aiff,
};
use rbx_sdk::testing::{jpeg_image, LibrarySpec};
use rbx_sdk::{EditRefusalReason, FieldValue, ReloadCover, TagField};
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
fn a_reload_only_reads_the_audio_file_and_writes_only_its_cover() {
    let lib = library(&LibrarySpec::default());
    let old = lib.share.join(OLD);
    fs::create_dir_all(&old).unwrap();
    for name in ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"] {
        fs::write(old.join(name), jpeg_image(20, 20)).unwrap();
    }
    raw_sql(
        &lib,
        &format!("UPDATE djmdContent SET ImagePath = '/{OLD}/artwork.jpg' WHERE ID = '10004';"),
    );
    let cover = jpeg_image(60, 40);
    let tags = |title: &'static str| {
        vec![
            (TagField::Title, title),
            (TagField::Artist, "Newcomer"),
            (TagField::Key, "8A"),
        ]
    };
    // A track with no artwork (10002), and one with (10004).
    let plain = tagged_aiff(&lib, "plain.aiff", &tags("Plain"), Some(&cover));
    point_at(&lib, "10002", &plain);
    let with_art = tagged_aiff(&lib, "with art.aiff", &tags("With Art"), Some(&cover));
    point_at(&lib, "10004", &with_art);
    let audio_bytes = [fs::read(&plain).unwrap(), fs::read(&with_art).unwrap()];
    // The temp folder every private copy goes to, watched.
    let tmp = lib.root.path().join("tmp");
    fs::create_dir(&tmp).unwrap();
    std::env::set_var("TMPDIR", &tmp);
    assert_eq!(std::env::temp_dir(), tmp);

    let folder = lib.folder();
    let artwork = lib.share.join("PIONEER/Artwork");
    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    let in_share = [
        lib.share.clone(),
        lib.share.join("PIONEER"),
        artwork.clone(),
        lib.share.join("PIONEER/USBANLZ"),
        artwork.join("0ab"),
        old.clone(),
    ];
    let audio = [plain.clone(), with_art.clone()];
    let mut paths = vec![
        folder.clone(),
        lib.master.clone(),
        lib.audio.clone(),
        tmp.clone(),
        lib.root.path().to_path_buf(),
    ];
    paths.extend(audio.iter().cloned());
    paths.extend(in_share.iter().cloned());
    let watches: Vec<(i32, PathBuf)> = paths.iter().map(|p| watch(&fd, p)).collect();
    drain(&fd, &watches);
    let options = edit_granted(None);
    let on_audio = |events: &[(ReadFlags, PathBuf, String)]| -> Vec<(ReadFlags, PathBuf, String)> {
        events
            .iter()
            .filter(|(_, at, _)| *at == lib.audio || audio.contains(at))
            .cloned()
            .collect()
    };

    // In use: refused, `master.db` and the audio file never opened.
    fs::write(folder.join("master.db-journal"), b"").unwrap();
    drain(&fd, &watches);
    let r = reload_refused(reload_tags(&lib.master, "10002", &options));
    assert_eq!(r.reason, EditRefusalReason::NotAtRest, "{}", r.message);
    let events = drain(&fd, &watches);
    let wrote: Vec<_> = events
        .iter()
        .filter(|(e, _, _)| e.intersects(WRITES))
        .collect();
    assert!(wrote.is_empty(), "writes while in use: {wrote:?}");
    let opened: Vec<_> = events
        .iter()
        .filter(|(_, at, n)| *at == lib.master || n == "master.db")
        .collect();
    assert!(opened.is_empty(), "opened while in use: {opened:?}");
    assert!(on_audio(&events).is_empty(), "{events:?}");
    fs::remove_file(folder.join("master.db-journal")).unwrap();
    drain(&fd, &watches);

    // A cover filed, the same track again (it has artwork now), and a
    // track that had artwork.
    for (id, want) in [
        ("10002", ReloadCover::Written),
        ("10002", ReloadCover::Kept),
        ("10004", ReloadCover::Kept),
    ] {
        let r = reloaded(reload_tags(&lib.master, id, &options));
        assert_eq!(r.cover, want, "{id}");
        let events = drain(&fd, &watches);
        // The audio files and their folder: read, never written.
        let audio_events = on_audio(&events);
        let written: Vec<_> = audio_events
            .iter()
            .filter(|(e, _, _)| e.intersects(WRITES))
            .collect();
        assert!(written.is_empty(), "{id}: the audio written: {written:?}");
        assert!(
            audio_events
                .iter()
                .any(|(e, at, _)| at == &audio[usize::from(id == "10004")]
                    && e.contains(ReadFlags::OPEN)),
            "{id}: the watch sees the file read: {audio_events:?}"
        );
        let writes: Vec<_> = events
            .iter()
            .filter(|(e, _, _)| e.intersects(WRITES))
            .collect();
        // Nothing written beside the target in its folder, or outside.
        let beside: Vec<_> = writes
            .iter()
            .filter(|(_, at, n)| {
                *at == lib.root.path()
                    || (*at == folder && !n.starts_with("master.db") && n != "share")
            })
            .collect();
        assert!(beside.is_empty(), "{id}: {beside:?}");
        // The old artwork's files: never opened.
        assert!(
            !events.iter().any(|(_, at, _)| at.starts_with(&old)),
            "{id}: the old artwork looked at"
        );
        // The private copies are gone.
        assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0, "{id}: temp left");
        let in_share_events: Vec<_> = events
            .iter()
            .filter(|(_, at, _)| in_share.contains(at))
            .collect();
        if want == ReloadCover::Kept {
            assert!(
                in_share_events.is_empty(),
                "{id}: a reload of a track with artwork looked in the share: \
                 {in_share_events:?}"
            );
            continue;
        }
        // Only the new folder: `<b>` made in Artwork, `<uuid>` in `<b>`
        // when `<b>` is watched (`0ab`).
        let image = r.changes.iter().find(|c| c.column == "ImagePath").unwrap();
        let Some(FieldValue::Text(path)) = &image.after else {
            panic!("{image:?}");
        };
        let parts: Vec<&str> = path
            .trim_start_matches("/PIONEER/Artwork/")
            .split('/')
            .collect();
        let (bucket, uuid) = (parts[0], parts[1]);
        for (flags, at, name) in in_share_events
            .iter()
            .filter(|(e, _, _)| e.intersects(WRITES))
        {
            let allowed = (*at == artwork && name == bucket && flags.contains(ReadFlags::CREATE))
                || (*at == artwork.join(bucket) && name == uuid);
            assert!(
                allowed,
                "{path}: a write in the share: {flags:?} {at:?} {name}"
            );
        }
        assert!(lib.share.join(&path[1..]).is_file(), "{path} filed");
    }
    assert_eq!(fs::read(&plain).unwrap(), audio_bytes[0]);
    assert_eq!(fs::read(&with_art).unwrap(), audio_bytes[1]);
}
