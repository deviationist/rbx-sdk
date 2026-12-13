//! `LibraryCopy::preview_export`: the app's selection for a request on a
//! folder and upstream's preview of it, as a read. An empty folder, the
//! same request after an export (`up_to_date`), a held playlist with a
//! track taken out (`tracks_removed`), a missing source, a pending journal
//! (`would_recover_first`), another library's export and a rekordbox stick
//! (another writer), and each refusal the preview gives. Every case checks
//! the folder and the library are byte for byte as they were.
//! Upstream's export runs here, from the tests, to make the folders the
//! preview reads (`usb_common`).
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

use rbx_sdk::testing::{ids, with_free_space};
use rbx_sdk::{
    ExportPreview, ExportRefusalReason, ExportRequest, FolderState, FolderWriter, LibraryCopy,
    PathMap, PreviewVerdict, SelectionOrigin, USB_SCHEMA_VERSION,
};
use usb_common::{
    export, request, track, tree, usb_library, UsbLib, BRASS, DB_ID, OTHER_DB_ID, WINDOWS,
    WINDOWS_PATH,
};

/// The preview of `r`, with the folder, the library (its `master.db` and
/// share folder) and the audio checked unchanged around it, byte for byte.
fn look(lib: &UsbLib, copy: &LibraryCopy, stick: &Path, r: &ExportRequest) -> ExportPreview {
    let before = (tree(stick), tree(&lib.folder()), tree(&lib.music));
    let preview = copy.preview_export(stick, r).unwrap();
    assert_eq!(
        (tree(stick), tree(&lib.folder()), tree(&lib.music)),
        before,
        "the preview changed nothing"
    );
    assert_eq!(preview.schema_version, USB_SCHEMA_VERSION);
    preview
}

fn refused(preview: &ExportPreview) -> (ExportRefusalReason, &str) {
    assert_eq!(preview.verdict, PreviewVerdict::WouldRefuse, "{preview:?}");
    let refusal = preview.refusal.as_ref().unwrap();
    (refusal.reason, refusal.message.as_str())
}

fn origins(preview: &ExportPreview) -> Vec<(Option<&str>, &str, SelectionOrigin)> {
    preview
        .selection
        .playlists
        .iter()
        .map(|p| (p.id.as_deref(), p.path.as_str(), p.origin))
        .collect()
}

/// An empty folder: every track new, the space for them, the selection
/// asked; then the same request after an export is up to date.
#[test]
fn an_empty_folder_then_the_same_request_again() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let r = request(&[ids::WARM_UP, ids::PEAK], &[]);
    let p = look(&lib, &copy, &stick, &r);
    assert_eq!(p.verdict, PreviewVerdict::WouldExport, "{p:?}");
    assert_eq!(p.folder.path, stick.display().to_string());
    assert_eq!(p.folder.state, Some(FolderState::Empty));
    assert_eq!((p.folder.writer, p.folder.this_library), (None, None));
    assert_eq!(
        origins(&p),
        [
            (Some(ids::SETS), "Sets", SelectionOrigin::Asked),
            (Some(ids::WARM_UP), "Sets / Warm-up", SelectionOrigin::Asked),
            (Some(ids::PEAK), "Sets / Peak", SelectionOrigin::Asked),
        ]
    );
    let entries: Vec<usize> = p.selection.playlists.iter().map(|p| p.entries).collect();
    assert_eq!(entries, [0, 3, 4]);
    assert_eq!(p.selection.tracks, 6);
    assert_eq!(p.selection.loose, Vec::new());
    let counts = p.counts.clone().unwrap();
    assert_eq!(counts.tracks_new, 6);
    assert_eq!(
        (
            counts.tracks_changed,
            counts.tracks_kept,
            counts.tracks_removed
        ),
        (0, 0, 0)
    );
    assert_eq!((counts.tracks_missing, counts.tracks_adopted), (0, 0));
    let space = p.space.clone().unwrap();
    let audio: u64 = [0, 1, 7, 10, 2, 5]
        .iter()
        .map(|i| {
            let id = track(*i);
            let file = if id == usb_common::COLD_WATER {
                lib.org_audio.clone()
            } else {
                lib.audio[&id].clone().unwrap()
            };
            fs::metadata(file).unwrap().len()
        })
        .sum();
    assert_eq!(space.copy_bytes, audio);
    assert!(space.peak_bytes > space.copy_bytes);
    assert!(space.available_bytes.is_some());
    assert_eq!(space.enough_space, Some(true));
    assert_eq!(p.missing, Vec::new());
    assert!(p.refusal.is_none());

    export(&copy, &stick, &r);
    let again = look(&lib, &copy, &stick, &r);
    assert_eq!(again.verdict, PreviewVerdict::UpToDate, "{again:?}");
    assert_eq!(again.folder.state, Some(FolderState::Export));
    assert_eq!(again.folder.writer, Some(FolderWriter::Rbxport));
    assert_eq!(again.folder.this_library, Some(true));
    let counts = again.counts.unwrap();
    assert_eq!((counts.tracks_new, counts.tracks_kept), (0, 6));
    assert_eq!(again.space.unwrap().peak_bytes, 0);
    // The held playlists are listed as held when another is asked.
    let more = look(&lib, &copy, &stick, &request(&[ids::LOOSE], &[]));
    assert_eq!(more.verdict, PreviewVerdict::WouldExport);
    assert_eq!(
        origins(&more),
        [
            (Some(ids::SETS), "Sets", SelectionOrigin::Held),
            (Some(ids::WARM_UP), "Sets / Warm-up", SelectionOrigin::Held),
            (Some(ids::PEAK), "Sets / Peak", SelectionOrigin::Held),
            (Some(ids::LOOSE), "Loose", SelectionOrigin::Asked),
        ]
    );
    let counts = more.counts.unwrap();
    assert_eq!((counts.tracks_new, counts.tracks_kept), (2, 6));
}

/// A track taken out of a held playlist in the library leaves the folder
/// on the next export: `tracks_removed`.
#[test]
fn a_track_taken_out_of_a_held_playlist_is_removed() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::WARM_UP], &[]));
    lib.sql(&format!(
        "DELETE FROM djmdSongPlaylist WHERE PlaylistID = '{}' AND ContentID = '{}';",
        ids::WARM_UP,
        track(1)
    ));
    let copy = lib.copy();
    let p = look(&lib, &copy, &stick, &request(&[ids::PEAK], &[]));
    assert_eq!(p.verdict, PreviewVerdict::WouldExport, "{p:?}");
    let counts = p.counts.unwrap();
    assert_eq!(counts.tracks_removed, 1, "Deep Current leaves the folder");
    assert_eq!(counts.tracks_kept, 1, "Sunrise Groove stays");
    assert_eq!(counts.tracks_new, 4, "Peak's four");
    assert!(p.space.unwrap().freed_bytes > 0);
}

/// A track whose audio is not a file here is listed, with the selected
/// playlists that hold it and the local path the copy's map gives; the
/// verdict stays `would_export` (the write skips it and reports it).
#[test]
fn a_missing_source_is_listed_with_its_playlists() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let map = PathMap::parse("C:/Music=/srv/music").unwrap();
    let copy = LibraryCopy::open(&lib.master, &UsbLib::options(Some(map))).unwrap();
    let stick = lib.stick("usb");
    let p = look(&lib, &copy, &stick, &request(&[ids::SETS, ids::FAST], &[]));
    assert_eq!(p.verdict, PreviewVerdict::WouldExport, "{p:?}");
    assert_eq!(p.missing.len(), 1, "{:?}", p.missing);
    let missing = &p.missing[0];
    assert_eq!(missing.id, WINDOWS);
    assert_eq!(missing.title, "Windows Track");
    assert_eq!(missing.path, WINDOWS_PATH);
    assert_eq!(
        missing.local_path.as_deref(),
        Some("/srv/music/Juliet/windows-track.wav")
    );
    let held: Vec<(&str, &str)> = missing
        .playlists
        .iter()
        .map(|p| (p.id.as_str(), p.path.as_str()))
        .collect();
    assert_eq!(held, [(ids::FAST, "Fast")]);
    assert_eq!(p.counts.unwrap().tracks_missing, 1);
    // Brass Parade's relative local path is passed over: not missing.
    let p = look(&lib, &copy, &stick, &request(&[ids::LOOSE], &[]));
    assert!(p.missing.is_empty(), "{:?}", p.missing);
    assert!(p.selection.tracks == 2 && !p.missing.iter().any(|m| m.id == BRASS));
}

/// A pending journal: the export would recover first, so no estimate;
/// the selection and the missing tracks are given.
#[test]
fn a_pending_journal_gets_no_estimate() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::WARM_UP], &[]));
    fs::create_dir(stick.join(".rbxport-publication")).unwrap();
    let p = look(&lib, &copy, &stick, &request(&[ids::FAST], &[]));
    assert_eq!(p.verdict, PreviewVerdict::WouldRecoverFirst, "{p:?}");
    assert_eq!(p.folder.state, Some(FolderState::RecoveryPending));
    assert!(p.counts.is_none() && p.space.is_none() && p.refusal.is_none());
    assert_eq!(
        origins(&p),
        [
            (Some(ids::SETS), "Sets", SelectionOrigin::Held),
            (Some(ids::WARM_UP), "Sets / Warm-up", SelectionOrigin::Held),
            (Some(ids::FAST), "Fast", SelectionOrigin::Asked),
        ]
    );
    assert_eq!(p.missing.len(), 1);
    // Upstream's preview refuses such a folder with its own words: the
    // reason the SDK does not call it there.
    let inputs =
        rbx_sdk::testing::usb_export_inputs(&copy, &stick, &request(&[ids::FAST], &[])).unwrap();
    let err = rbl_export::plan::preview(
        &stick,
        &inputs.tracks,
        &inputs.playlists,
        &inputs.my_tags,
        &inputs.options(),
    )
    .unwrap_err();
    assert!(
        matches!(&err, rbl_export::ExportError::Conflict(m)
            if m == "This USB requires recovery before its space can be estimated. Sync it to recover."),
        "{err}"
    );
}

/// Another library's rbxport export: upstream refuses it, with its words.
#[test]
fn another_librarys_export_would_be_refused() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let other = usb_library(OTHER_DB_ID);
    let stick = lib.stick("usb");
    export(&other.copy(), &stick, &request(&[ids::LOOSE], &[]));
    let copy = lib.copy();
    let p = look(&lib, &copy, &stick, &request(&[ids::PEAK], &[]));
    let (reason, message) = refused(&p);
    assert_eq!(reason, ExportRefusalReason::Conflict);
    assert!(
        message.starts_with("This USB belongs to a different or older unverified master library."),
        "{message}"
    );
    assert_eq!(p.folder.writer, Some(FolderWriter::Rbxport));
    assert_eq!(p.folder.this_library, Some(false));
    assert!(p.counts.is_none());
    // Nothing held: another library's ids name other playlists.
    assert_eq!(
        origins(&p),
        [
            (Some(ids::SETS), "Sets", SelectionOrigin::Asked),
            (Some(ids::PEAK), "Sets / Peak", SelectionOrigin::Asked),
        ]
    );
}

/// A stick as rekordbox leaves it (an export with its rbxport manifest
/// removed, as upstream's `rekordbox_stick.rs` makes one): its playlists
/// are kept as they are, and a selected track it holds of the source's
/// size is adopted rather than copied again.
#[test]
fn a_rekordbox_stick_keeps_its_playlists_and_adopts_its_tracks() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::WARM_UP, ids::LOOSE], &[]));
    fs::remove_file(stick.join("PIONEER/rbxport/manifest.json")).unwrap();
    let p = look(&lib, &copy, &stick, &request(&[ids::LOOSE], &[]));
    assert_eq!(p.verdict, PreviewVerdict::WouldExport, "{p:?}");
    assert_eq!(p.folder.writer, Some(FolderWriter::Rekordbox));
    assert_eq!(p.folder.this_library, Some(true));
    let kept: Vec<(&str, SelectionOrigin)> = p
        .selection
        .playlists
        .iter()
        .map(|p| (p.path.as_str(), p.origin))
        .collect();
    assert!(
        kept.contains(&("Sets / Warm-up", SelectionOrigin::Kept)),
        "{kept:?}"
    );
    assert!(
        kept.contains(&("Loose", SelectionOrigin::Asked)),
        "{kept:?}"
    );
    let counts = p.counts.unwrap();
    assert_eq!(
        counts.tracks_adopted, 2,
        "Loose's two tracks are on the stick"
    );
    // Upstream's estimate counts the kept playlist's two tracks, which its
    // reconciliation carries as the stick's own, among `tracks_new`; the
    // preview passes its counts on as they are (`estimate_inspected`).
    assert_eq!(counts.tracks_new, 2, "{counts:?}");
    assert_eq!(counts.tracks_kept, 2, "{counts:?}");
}

/// Export Track's loose tracks, asked and held.
#[test]
fn loose_tracks_are_asked_or_held() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[], &[&track(8)]));
    let p = look(&lib, &copy, &stick, &request(&[ids::LOOSE], &[&track(9)]));
    let loose: Vec<(&str, SelectionOrigin)> = p
        .selection
        .loose
        .iter()
        .map(|t| (t.id.as_str(), t.origin))
        .collect();
    let (held, asked) = (track(8), track(9));
    assert_eq!(
        loose,
        [
            (held.as_str(), SelectionOrigin::Held),
            (asked.as_str(), SelectionOrigin::Asked)
        ]
    );
    assert_eq!(p.counts.unwrap().tracks_kept, 1);
}

/// Each refusal the preview gives, before the folder is read where it can
/// be: the folder not there, a file, a symlink, inside the library's
/// folder, holding it; no ids; an id in another spelling; a playlist or
/// track id not in the library; a folder another program is writing; too
/// little space; libraries under both roots.
#[test]
fn each_refusal_changes_nothing() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let r = request(&[ids::PEAK], &[]);
    let gone = lib.root.path().join("gone");
    let p = copy.preview_export(&gone, &r).unwrap();
    assert_eq!(refused(&p).0, ExportRefusalReason::NotFound);
    assert_eq!(p.folder.state, None);
    let file = lib.root.path().join("file");
    fs::write(&file, b"x").unwrap();
    let p = copy.preview_export(&file, &r).unwrap();
    assert_eq!(refused(&p).0, ExportRefusalReason::NotFound);
    assert_eq!(fs::read(&file).unwrap(), b"x");
    #[cfg(unix)]
    {
        let link = lib.root.path().join("link");
        std::os::unix::fs::symlink(&stick, &link).unwrap();
        // `link/` too: `lstat("link/")` follows the link.
        let slash = std::path::PathBuf::from(format!("{}/", link.display()));
        for folder in [&link, &slash] {
            let p = look(&lib, &copy, folder, &r);
            let (reason, message) = refused(&p);
            assert_eq!(reason, ExportRefusalReason::TargetUnsafe, "{message}");
            assert!(message.contains("is a symlink"), "{message}");
        }
    }
    let inside = lib.folder().join("usb");
    fs::create_dir(&inside).unwrap();
    for (folder, words) in [
        (inside.as_path(), "is inside the library's folder"),
        (lib.folder().as_path(), "is inside the library's folder"),
        (lib.root.path(), "holds the library's folder"),
    ] {
        let p = look(&lib, &copy, folder, &r);
        let (reason, message) = refused(&p);
        assert_eq!(reason, ExportRefusalReason::TargetUnsafe, "{message}");
        assert!(message.contains(words), "{message}");
    }
    let p = look(&lib, &copy, &stick, &request(&[], &[]));
    assert_eq!(refused(&p).0, ExportRefusalReason::NothingToExport);
    for bad in [
        request(&["0900002"], &[]),
        request(&[], &["+10000"]),
        request(&["424242"], &[]),
        request(&[ids::HISTORY_ONE], &[]),
        request(&[ids::PEAK], &["424242"]),
    ] {
        let p = look(&lib, &copy, &stick, &bad);
        assert_eq!(refused(&p).0, ExportRefusalReason::NotFound, "{bad:?}");
        assert!(p.selection.playlists.is_empty() && p.counts.is_none());
    }
    // A writer holds the folder's lock: refused without waiting.
    let lock = stick.join(".rbxport-write.lock");
    fs::write(&lock, b"").unwrap();
    let held = fs::File::open(&lock).unwrap();
    fs2::FileExt::lock_exclusive(&held).unwrap();
    let p = look(&lib, &copy, &stick, &r);
    assert_eq!(refused(&p).0, ExportRefusalReason::FolderBusy);
    assert_eq!(p.folder.state, Some(FolderState::Busy));
    fs2::FileExt::unlock(&held).unwrap();
    drop(held);
    // With the lock let go, the same folder previews (the lock file is
    // left as the writer left it).
    assert_eq!(
        look(&lib, &copy, &stick, &r).verdict,
        PreviewVerdict::WouldExport
    );
    // Too little space for the peak.
    let p = with_free_space(1000, || look(&lib, &copy, &stick, &r));
    let (reason, message) = refused(&p);
    assert_eq!(reason, ExportRefusalReason::NoSpace);
    assert!(
        message.starts_with("Not enough temporary space to sync safely"),
        "{message}"
    );
    let space = p.space.unwrap();
    assert_eq!(
        (space.available_bytes, space.enough_space),
        (Some(1000), Some(false))
    );
    // Libraries under both roots: upstream's conflict.
    let both = lib.stick("both");
    for root in ["PIONEER", ".PIONEER"] {
        fs::create_dir_all(both.join(root)).unwrap();
        fs::write(both.join(root).join("DEVSETTING.DAT"), b"x").unwrap();
    }
    let p = look(&lib, &copy, &both, &r);
    let (reason, message) = refused(&p);
    assert_eq!(reason, ExportRefusalReason::Conflict);
    assert!(message.contains("Both PIONEER and .PIONEER"), "{message}");
}

/// The preview's options are the write's: a folder whose export root
/// holds no `DEVSETTING.DAT` is given the DJ System defaults' one, which
/// keeps an up-to-date folder from reading as up to date until it has it.
#[test]
fn a_folder_without_devsetting_is_given_one() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let r = request(&[ids::LOOSE], &[]);
    let inputs = rbx_sdk::testing::usb_export_inputs(&copy, &stick, &r).unwrap();
    let names: Vec<&str> = inputs
        .settings_files
        .iter()
        .map(|(n, _)| n.as_str())
        .collect();
    assert_eq!(names, ["DEVSETTING.DAT"]);
    export(&copy, &stick, &r);
    assert!(stick.join("PIONEER/DEVSETTING.DAT").is_file());
    let inputs = rbx_sdk::testing::usb_export_inputs(&copy, &stick, &r).unwrap();
    assert_eq!(inputs.settings_files, Vec::<(String, Vec<u8>)>::new());
    assert_eq!(
        look(&lib, &copy, &stick, &r).verdict,
        PreviewVerdict::UpToDate
    );
}
