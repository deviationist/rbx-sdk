//! `read_folder` and `verify_folder` (`docs/usb-export.md`, *Reads*): each
//! state a folder can be in (empty, an export, busy, a pending journal),
//! each writer (rbxport, rekordbox, unknown) and whether it is this
//! library's, both roots and either one, two libraries that disagree, an
//! export library that does not parse, missing audio, and a folder that
//! is not there. What the reads say is checked against upstream's own
//! readers. The folders are made by upstream's export (`usb_common`), on
//! temp folders; the gate is `usb_common::enabled`.
#![cfg(feature = "rekordbox")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod usb_common;

use std::fs;
use std::path::Path;

use rbx_sdk::testing::ids;
use rbx_sdk::{read_folder, verify_folder, FolderInfo, FolderState, FolderWriter, LibraryError};
use usb_common::{export, on_stick, request, track, usb_library, DB_ID, OTHER_DB_ID};

/// `(path, folder, entries)` of each playlist upstream's reader finds in
/// `export.pdb`, sorted.
fn upstream_playlists(stick: &Path) -> Vec<(String, bool, usize)> {
    let snapshot = rbl_export::snapshot::Snapshot::read(stick).unwrap();
    let library = snapshot.legacy.unwrap();
    let by_id: std::collections::HashMap<u32, &rbl_export::snapshot::Playlist> =
        library.playlists.iter().map(|p| (p.id, p)).collect();
    let mut out: Vec<_> = library
        .playlists
        .iter()
        .map(|p| {
            let mut names = vec![p.name.clone()];
            let mut parent = p.parent;
            while let Some(up) = by_id.get(&parent) {
                names.push(up.name.clone());
                parent = up.parent;
            }
            names.reverse();
            (names.join(" / "), p.folder, p.tracks.len())
        })
        .collect();
    out.sort();
    out
}

fn shown(info: &FolderInfo) -> Vec<(String, bool, usize)> {
    let mut out: Vec<_> = info
        .playlists
        .iter()
        .map(|p| (p.path.clone(), p.folder, p.entries))
        .collect();
    out.sort();
    out
}

/// A busy folder, or one with a pending journal, is read no further than
/// its state.
fn not_read_past(info: &FolderInfo, state: FolderState) {
    assert_eq!(info.state, state, "{info:?}");
    assert_eq!(info.schema_version, rbx_sdk::USB_SCHEMA_VERSION);
    assert_eq!(
        (
            &info.root,
            info.both_roots,
            &info.libraries,
            &info.writer,
            &info.db_id,
            &info.this_library,
        ),
        (&None, false, &None, &None, &None, &None),
        "{info:?}"
    );
    assert_eq!(
        (&info.written, &info.tracks, &info.selected, &info.automatic),
        (&None, &None, &None, &None),
        "{info:?}"
    );
    assert!(info.loose.is_empty() && info.playlists.is_empty());
    assert_eq!((&info.libraries_agree, &info.unreadable), (&None, &None));
}

#[test]
fn an_empty_folder() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    for library in [None, Some(&copy)] {
        let info = read_folder(&stick, library).unwrap();
        assert_eq!(info.state, FolderState::Empty);
        assert_eq!(info.folder, stick.display().to_string());
        assert_eq!((&info.root, info.both_roots), (&None, false));
        let libraries = info.libraries.unwrap();
        assert!(!libraries.device_library && !libraries.my_tags);
        assert!(!libraries.one_library && !libraries.xdj_r1);
        assert_eq!(
            (&info.writer, &info.db_id, &info.this_library, &info.written),
            (&None, &None, &None, &None)
        );
        assert_eq!((&info.tracks, &info.libraries_agree), (&None, &None));
        assert!(info.playlists.is_empty() && info.loose.is_empty());
        if library.is_some() {
            assert_eq!(info.selected, Some(Vec::new()));
            assert_eq!(info.automatic, Some(false));
        } else {
            assert_eq!((&info.selected, &info.automatic), (&None, &None));
        }
    }
    let verify = verify_folder(&stick).unwrap();
    assert_eq!(verify.state, FolderState::Empty);
    assert!(!verify.parsed && !verify.ok, "{verify:?}");
    assert_eq!(
        verify.errors,
        ["Both Device Library and OneLibrary must be present"]
    );
    // Nothing was made: no lock file, no root.
    assert_eq!(fs::read_dir(&stick).unwrap().count(), 0);
}

#[test]
fn this_librarys_export() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::WARM_UP], &[&track(8)]));
    let manifest = rbl_export::Manifest::load(&stick).unwrap();

    let info = read_folder(&stick, Some(&copy)).unwrap();
    assert_eq!(info.state, FolderState::Export);
    assert_eq!(info.root.as_deref(), Some("PIONEER"));
    assert!(!info.both_roots);
    let libraries = info.libraries.unwrap();
    assert!(libraries.device_library && libraries.my_tags && libraries.one_library);
    assert!(!libraries.xdj_r1);
    assert_eq!(info.writer, Some(FolderWriter::Rbxport));
    assert_eq!(info.db_id, Some(DB_ID.to_string()));
    assert_eq!(info.this_library, Some(true));
    assert_eq!(info.written.as_deref(), Some(manifest.written.as_str()));
    let snapshot = rbl_export::snapshot::Snapshot::read(&stick).unwrap();
    assert_eq!(info.tracks, Some(snapshot.legacy.unwrap().tracks.len()));
    assert_eq!(info.loose, [track(8)]);
    assert_eq!(shown(&info), upstream_playlists(&stick));
    // Tree order: each folder before what it holds, as the tree has them.
    let names: Vec<(String, bool)> = info
        .playlists
        .iter()
        .map(|p| (p.name.clone(), p.folder))
        .collect();
    let mut tree = on_stick(&stick);
    tree.sort();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(sorted, tree);
    let sets = names.iter().position(|(n, _)| n == "Sets").unwrap();
    let warm_up = names.iter().position(|(n, _)| n == "Warm-up").unwrap();
    assert!(sets < warm_up, "{names:?}");
    // The library ids the manifest records, by the device id it gives each.
    let by_name = |name: &str| info.playlists.iter().find(|p| p.name == name).unwrap();
    assert_eq!(by_name("Warm-up").library_id.as_deref(), Some(ids::WARM_UP));
    assert_eq!(by_name("Warm-up").path, "Sets / Warm-up");
    assert!(!by_name("Warm-up").folder);
    assert!(by_name("Sets").folder);
    assert_eq!(by_name("Sets").entries, 0);
    // The app ticks the manifest's playlists again (folders left out).
    let selected = info.selected.as_ref().unwrap();
    assert_eq!(
        selected
            .iter()
            .map(|s| (s.library_id.as_str(), s.name.as_str()))
            .collect::<Vec<_>>(),
        [(ids::WARM_UP, "Warm-up")]
    );
    assert_eq!(info.automatic, Some(false));
    assert_eq!(info.libraries_agree, Some(true));
    assert_eq!(info.unreadable, None);

    // Without a library: the same, but nothing about this library.
    let bare = read_folder(&stick, None).unwrap();
    assert_eq!(
        (&bare.this_library, &bare.selected, &bare.automatic),
        (&None, &None, &None)
    );
    assert_eq!(
        FolderInfo {
            this_library: Some(true),
            selected: info.selected.clone(),
            automatic: Some(false),
            ..bare
        },
        info
    );

    // Upstream's read-back: both libraries agree, every audio file is
    // there, and the counts are upstream's.
    let verify = verify_folder(&stick).unwrap();
    let upstream = rbl_export::verify_databases(&stick).unwrap();
    assert!(verify.ok, "{verify:?}");
    assert_eq!(verify.state, FolderState::Export);
    assert!(verify.parsed);
    assert_eq!(
        (verify.tracks, verify.playlists, verify.playlist_entries),
        (
            upstream.tracks,
            upstream.playlists,
            upstream.playlist_entries
        )
    );
    assert_eq!(verify.audio_present, verify.tracks);
    assert!(verify.missing_audio.is_empty() && verify.errors.is_empty());
    assert_eq!(
        (verify.analysis_present, verify.hot_cues, verify.memory_cues),
        (None, None, None)
    );

    // A track's audio taken away: verify says which, the read does not
    // look at audio.
    let gone = snapshot_audio(&stick);
    fs::remove_file(stick.join(gone.trim_start_matches('/'))).unwrap();
    let verify = verify_folder(&stick).unwrap();
    assert!(!verify.ok);
    assert_eq!(verify.missing_audio, [gone]);
    assert_eq!(verify.audio_present, verify.tracks - 1);
    assert!(verify.errors.is_empty(), "{verify:?}");
    assert_eq!(read_folder(&stick, Some(&copy)).unwrap(), info);
}

/// This library's export with rekordbox's record gone: still this
/// library's (the manifest says so), but the app ticks nothing again, as
/// it reads the library's `DBID` only when the folder holds a record
/// (`device_sync_state`, `commands.rs:1743`).
#[test]
fn a_manifest_without_a_record_ticks_nothing() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::WARM_UP], &[]));
    assert!(rbl_export::sync_record::read(&stick).is_some());
    let before = read_folder(&stick, Some(&copy)).unwrap();
    assert_eq!(before.selected.map(|s| s.len()), Some(1));
    for name in ["playlists3.sync", "playlists3Plus.sync"] {
        let file = stick.join("PIONEER/rekordbox").join(name);
        if file.exists() {
            fs::remove_file(file).unwrap();
        }
    }
    assert!(rbl_export::sync_record::read(&stick).is_none());
    let info = read_folder(&stick, Some(&copy)).unwrap();
    assert_eq!(info.writer, Some(FolderWriter::Rbxport));
    assert_eq!(info.this_library, Some(true));
    assert_eq!(info.selected, Some(Vec::new()));
    assert_eq!(info.automatic, Some(false));
}

/// A link in a folder on the way to a track's audio, leading out of the
/// folder: the file there is not counted as on the folder, and each such
/// track is an error (upstream's `checked_under`), not missing audio.
#[test]
fn audio_through_a_link_out_of_the_folder_is_not_counted() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::WARM_UP], &[]));
    let first = snapshot_audio(&stick);
    let dir = stick
        .join(first.trim_start_matches('/'))
        .parent()
        .unwrap()
        .to_path_buf();
    let snapshot = rbl_export::snapshot::Snapshot::read(&stick).unwrap();
    let under: Vec<String> = snapshot
        .legacy
        .unwrap()
        .tracks
        .iter()
        .map(|t| t.path.clone())
        .filter(|path| stick.join(path.trim_start_matches('/')).starts_with(&dir))
        .collect();
    let outside = lib.root.path().join("outside");
    fs::rename(&dir, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &dir).unwrap();
    let verify = verify_folder(&stick).unwrap();
    assert!(!verify.ok, "{verify:?}");
    assert_eq!(verify.audio_present, verify.tracks - under.len());
    assert!(verify.missing_audio.is_empty(), "{verify:?}");
    let mut errors = verify.errors.clone();
    errors.sort();
    let mut want: Vec<String> = under
        .iter()
        .map(|path| format!("A device file points outside the USB: {path}"))
        .collect();
    want.sort();
    assert_eq!(errors, want);
}

/// The first track's audio path in `export.pdb`.
fn snapshot_audio(stick: &Path) -> String {
    let snapshot = rbl_export::snapshot::Snapshot::read(stick).unwrap();
    snapshot.legacy.unwrap().tracks[0].path.clone()
}

/// Another library's export: named, and not this library's; the app ticks
/// nothing of it for this library.
#[test]
fn another_librarys_export() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let other = usb_library(OTHER_DB_ID);
    let stick = lib.stick("theirs");
    export(&other.copy(), &stick, &request(&[ids::LOOSE], &[]));
    let info = read_folder(&stick, Some(&lib.copy())).unwrap();
    assert_eq!(info.state, FolderState::Export);
    assert_eq!(info.writer, Some(FolderWriter::Rbxport));
    assert_eq!(info.db_id, Some(OTHER_DB_ID.to_string()));
    assert_eq!(info.this_library, Some(false));
    assert_eq!(info.selected, Some(Vec::new()));
    assert_eq!(info.automatic, Some(false));
    // Its own library's copy says it is.
    let theirs = read_folder(&stick, Some(&other.copy())).unwrap();
    assert_eq!(theirs.this_library, Some(true));
    assert_eq!(theirs.selected.unwrap().len(), 1);
    assert!(verify_folder(&stick).unwrap().ok);
}

/// rekordbox's stick (an export, its manifest removed, as upstream's own
/// tests make one): the record names the library and its ticked
/// playlists; no library id is recorded for any playlist. With the record
/// gone too, the writer is unknown and no library is named.
#[test]
fn a_rekordbox_stick_and_an_unknown_one() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("rekordbox");
    export(&copy, &stick, &request(&[ids::LOOSE], &[]));
    fs::remove_file(stick.join("PIONEER/rbxport/manifest.json")).unwrap();
    let record = rbl_export::sync_record::read(&stick).unwrap();
    let info = read_folder(&stick, Some(&copy)).unwrap();
    assert_eq!(info.state, FolderState::Export);
    assert_eq!(info.writer, Some(FolderWriter::Rekordbox));
    assert_eq!(info.db_id, Some(DB_ID.to_string()));
    assert_eq!(info.this_library, Some(true));
    assert_eq!(info.written, None);
    assert_eq!(info.loose, Vec::<String>::new());
    assert!(info.playlists.iter().all(|p| p.library_id.is_none()));
    assert_eq!(shown(&info), upstream_playlists(&stick));
    let selected = info.selected.unwrap();
    assert_eq!(
        selected
            .iter()
            .map(|s| s.library_id.clone())
            .collect::<Vec<_>>(),
        record
            .ticked
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        selected
            .iter()
            .map(|s| (s.library_id.as_str(), s.name.as_str()))
            .collect::<Vec<_>>(),
        [(ids::LOOSE, "Loose")]
    );
    assert_eq!(info.automatic, Some(record.automatic));
    // Another library's copy: the record is not its own.
    let other = usb_library(OTHER_DB_ID);
    let theirs = read_folder(&stick, Some(&other.copy())).unwrap();
    assert_eq!(theirs.this_library, Some(false));
    assert_eq!(theirs.selected, Some(Vec::new()));

    for name in ["playlists3.sync", "playlists3Plus.sync"] {
        let file = stick.join("PIONEER/rekordbox").join(name);
        if file.exists() {
            fs::remove_file(file).unwrap();
        }
    }
    let info = read_folder(&stick, Some(&copy)).unwrap();
    assert_eq!(info.state, FolderState::Export);
    assert_eq!(info.writer, Some(FolderWriter::Unknown));
    assert_eq!((&info.db_id, &info.this_library), (&None, &None));
    assert_eq!(info.selected, Some(Vec::new()));
    assert!(info.tracks.is_some_and(|n| n > 0));
}

/// A folder whose lock a writer holds is busy, and one with an interrupted
/// export's journal needs recovery: neither is read further, and neither
/// is verified. The journal is left where it is: nothing recovers it.
#[test]
fn busy_and_recovery_pending() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::PEAK], &[]));
    let lock = stick.join(".rbxport-write.lock");
    assert!(lock.is_file(), "the export leaves its lock file");
    let holder = fs::File::open(&lock).unwrap();
    fs2::FileExt::lock_exclusive(&holder).unwrap();
    for library in [None, Some(&copy)] {
        not_read_past(&read_folder(&stick, library).unwrap(), FolderState::Busy);
    }
    let verify = verify_folder(&stick).unwrap();
    assert_eq!(verify.state, FolderState::Busy);
    assert!(!verify.ok && !verify.parsed && verify.errors.is_empty());
    drop(holder);
    assert_eq!(
        read_folder(&stick, None).unwrap().state,
        FolderState::Export
    );

    fs::create_dir(stick.join(".rbxport-publication")).unwrap();
    for library in [None, Some(&copy)] {
        not_read_past(
            &read_folder(&stick, library).unwrap(),
            FolderState::RecoveryPending,
        );
    }
    let verify = verify_folder(&stick).unwrap();
    assert_eq!(verify.state, FolderState::RecoveryPending);
    assert!(!verify.ok && !verify.parsed && verify.errors.is_empty());
    assert!(stick.join(".rbxport-publication").is_dir());
    assert!(rbl_export::recovery_pending(&stick));
}

/// Libraries under both roots: upstream's readers read neither, and say
/// why. Under `.PIONEER` alone, that is the root.
#[test]
fn both_roots_and_either_one() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::WARM_UP], &[]));
    let tracks = read_folder(&stick, None).unwrap().tracks;
    fs::create_dir(stick.join(".PIONEER")).unwrap();
    fs::write(stick.join(".PIONEER/DEVSETTING.DAT"), b"x").unwrap();
    let info = read_folder(&stick, Some(&copy)).unwrap();
    assert_eq!(info.state, FolderState::Export);
    assert!(info.both_roots);
    assert_eq!(info.root, None);
    let libraries = info.libraries.unwrap();
    assert!(libraries.device_library && libraries.one_library);
    assert_eq!(info.writer, Some(FolderWriter::Rbxport));
    assert_eq!((&info.tracks, &info.libraries_agree), (&None, &None));
    assert_eq!(info.playlists, Vec::new());
    let unreadable = info.unreadable.unwrap();
    assert!(
        unreadable.contains("Both PIONEER and .PIONEER contain libraries"),
        "{unreadable}"
    );
    let verify = verify_folder(&stick).unwrap();
    assert!(!verify.ok && !verify.parsed);
    assert!(
        verify.errors[0].contains("Both PIONEER and .PIONEER"),
        "{verify:?}"
    );

    // `.PIONEER` alone.
    let hidden = lib.stick("hidden");
    export(&copy, &hidden, &request(&[ids::WARM_UP], &[]));
    fs::rename(hidden.join("PIONEER"), hidden.join(".PIONEER")).unwrap();
    let info = read_folder(&hidden, None).unwrap();
    assert_eq!(info.root.as_deref(), Some(".PIONEER"));
    assert!(!info.both_roots);
    assert!(info.libraries.unwrap().device_library);
    assert_eq!(info.tracks, tracks);
    assert_eq!(info.unreadable, None);
    assert_eq!(info.libraries_agree, Some(true));
}

/// The two libraries made to disagree (`exportLibrary.db` from another
/// export, and no manifest: a first sync from here would stop), and an
/// `export.pdb` that does not parse.
#[test]
fn libraries_that_disagree_and_one_that_does_not_parse() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let disagree = lib.stick("disagree");
    let loose = lib.stick("loose");
    export(&copy, &disagree, &request(&[ids::WARM_UP], &[]));
    export(&copy, &loose, &request(&[ids::LOOSE], &[]));
    fs::copy(
        loose.join("PIONEER/rekordbox/exportLibrary.db"),
        disagree.join("PIONEER/rekordbox/exportLibrary.db"),
    )
    .unwrap();
    fs::remove_file(disagree.join("PIONEER/rbxport/manifest.json")).unwrap();
    let snapshot = rbl_export::snapshot::Snapshot::read(&disagree).unwrap();
    assert!(snapshot.check_baseline(None, 0).is_err());
    let info = read_folder(&disagree, Some(&copy)).unwrap();
    assert_eq!(info.libraries_agree, Some(false));
    assert_eq!(info.unreadable, None);
    let verify = verify_folder(&disagree).unwrap();
    assert!(verify.parsed && !verify.ok);
    assert!(
        verify
            .errors
            .iter()
            .any(|e| e.starts_with("Device Library and OneLibrary disagree")),
        "{verify:?}"
    );

    let broken = lib.stick("broken");
    export(&copy, &broken, &request(&[ids::WARM_UP], &[]));
    fs::write(broken.join("PIONEER/rekordbox/export.pdb"), b"not a pdb").unwrap();
    let info = read_folder(&broken, Some(&copy)).unwrap();
    assert_eq!(info.state, FolderState::Export);
    assert_eq!(info.writer, Some(FolderWriter::Rbxport));
    assert_eq!(info.this_library, Some(true));
    assert_eq!((&info.tracks, &info.libraries_agree), (&None, &None));
    let unreadable = info.unreadable.unwrap();
    assert!(
        unreadable.contains("Cannot read Device Library"),
        "{unreadable}"
    );
    let verify = verify_folder(&broken).unwrap();
    assert!(!verify.parsed && !verify.ok);
    assert_eq!(verify.errors.len(), 1, "{verify:?}");
}

/// A folder that is not there, or is a file: `NotFound`, and nothing made.
#[test]
fn a_folder_that_is_not_there() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let gone = lib.root.path().join("gone");
    assert!(matches!(
        read_folder(&gone, None),
        Err(LibraryError::NotFound(_))
    ));
    assert!(matches!(
        verify_folder(&gone),
        Err(LibraryError::NotFound(_))
    ));
    assert!(!gone.exists());
    let file = lib.root.path().join("file");
    fs::write(&file, b"x").unwrap();
    assert!(matches!(
        read_folder(&file, Some(&lib.copy())),
        Err(LibraryError::NotFound(_))
    ));
    assert!(matches!(
        verify_folder(&file),
        Err(LibraryError::NotFound(_))
    ));
}
