//! The export selection, the SDK's mirror of rbxport's app
//! (`src-tauri/src/commands.rs`): the app's own cases, each field of each
//! built track against the library, and where the audio is read from.
//! Read through `testing::usb_export_inputs`, which gives what the preview
//! hands upstream's preview. Upstream's export runs here, from the tests,
//! on a temp folder standing in for the stick (`usb_common`).
#![cfg(feature = "rekordbox")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod usb_common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use rbx_sdk::testing::{ids, usb_export_inputs, UsbExportInputs};
use rbx_sdk::{ExportRequest, LibraryCopy, TrackQuery, TrackSource};
use usb_common::{
    export, on_stick, request, track, usb_library, UsbLib, ARTWORK, BRASS, COLD_WATER, DB_ID,
    LATER, OPENER, PEAK_TIME, SITUATION, SUNRISE, WINDOWS, WINDOWS_PATH,
};

fn inputs(copy: &LibraryCopy, stick: &std::path::Path, r: &ExportRequest) -> UsbExportInputs {
    usb_export_inputs(copy, stick, r).unwrap()
}

/// `(id, name, folder, parent)` of each built playlist, in order.
fn playlists(built: &UsbExportInputs) -> Vec<(String, String, bool, String)> {
    built
        .playlists
        .iter()
        .map(|p| {
            (
                p.id.to_string(),
                p.name.clone(),
                p.folder,
                p.parent_id.to_string(),
            )
        })
        .collect()
}

fn entries(built: &UsbExportInputs, playlist: &str) -> Vec<String> {
    let p = built
        .playlists
        .iter()
        .find(|p| p.id.to_string() == playlist)
        .unwrap();
    p.track_indices
        .iter()
        .map(|&i| built.tracks[i].id.to_string())
        .collect()
}

fn row(id: &str, name: &str, folder: bool, parent: &str) -> (String, String, bool, String) {
    (id.into(), name.into(), folder, parent.into())
}

/// A folder brings every playlist under it at any depth (the intelligent
/// one included), every folder under it (the empty one kept), in the
/// tree's order; a track two playlists hold is built once. The app's
/// `exporting_a_folder_writes_the_folder_with_its_playlists_inside`
/// (`src-tauri/tests/commands.rs:3708`).
#[test]
fn a_folder_brings_its_playlists_and_its_empty_folders_in_tree_order() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let built = inputs(&copy, &stick, &request(&[ids::SETS], &[]));
    assert_eq!(
        playlists(&built),
        [
            row(ids::SETS, "Sets", true, "0"),
            row(ids::WARM_UP, "Warm-up", false, ids::SETS),
            row(ids::PEAK, "Peak", false, ids::SETS),
            row(LATER, "Later", true, ids::SETS),
        ]
    );
    assert_eq!(
        entries(&built, ids::WARM_UP),
        [track(0), track(1), track(0)]
    );
    assert_eq!(
        entries(&built, ids::PEAK),
        [track(7), track(10), track(2), track(5)]
    );
    let unique: BTreeSet<u64> = built.tracks.iter().map(|t| t.id).collect();
    assert_eq!(unique.len(), built.tracks.len(), "each track built once");
    assert_eq!(built.tracks.len(), 6);
    assert!(
        built.keep_unlisted,
        "Export Folder adds to what the folder holds"
    );
}

/// A playlist alone brings the folders above it, and several asked come in
/// the tree's order whatever order they were asked in. The app's
/// `folders_and_playlists_reach_the_stick_in_tree_order` (`commands.rs:5723`).
#[test]
fn ancestors_come_with_a_playlist_and_the_tree_orders_them() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let built = inputs(&copy, &stick, &request(&[ids::LOOSE, ids::PEAK], &[]));
    assert_eq!(
        playlists(&built),
        [
            row(ids::SETS, "Sets", true, "0"),
            row(ids::PEAK, "Peak", false, ids::SETS),
            row(ids::LOOSE, "Loose", false, "0"),
        ]
    );
    // The same set asked the other way round is the same selection.
    let again = inputs(&copy, &stick, &request(&[ids::PEAK, ids::LOOSE], &[]));
    assert_eq!(playlists(&again), playlists(&built));
    // An empty folder asked alone is exported as a folder.
    let empty = inputs(&copy, &stick, &request(&[ids::EMPTY], &[]));
    assert_eq!(playlists(&empty), [row(ids::EMPTY, "Empty", true, "0")]);
    assert!(empty.tracks.is_empty());
}

/// An intelligent playlist is exported as its rule admits now, as the
/// library reads list it. The app's
/// `export_selection_materializes_an_intelligent_playlist_from_its_rule`
/// (`src-tauri/tests/commands.rs:4018`).
#[test]
fn an_intelligent_playlist_is_what_its_rule_admits() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let built = inputs(&copy, &stick, &request(&[ids::FAST], &[]));
    let listed: Vec<String> = copy
        .tracks(&TrackQuery {
            source: TrackSource::Playlist(ids::FAST.into()),
            limit: Some(100),
            ..TrackQuery::default()
        })
        .unwrap()
        .tracks
        .into_iter()
        .map(|t| t.id)
        .collect();
    let mut exported = entries(&built, ids::FAST);
    let mut want = listed.clone();
    exported.sort();
    want.sort();
    assert_eq!(exported, want);
    // Above 125 BPM in the fixture.
    let fast: Vec<String> = lib
        .spec
        .tracks
        .iter()
        .filter(|t| t.bpm_x100 > 12500)
        .map(|t| t.id.clone())
        .collect();
    let mut fast = fast;
    fast.sort();
    assert_eq!(exported, fast);
    // An intelligent playlist has no entries timestamp: only a plain one does.
    let p = built
        .playlists
        .iter()
        .find(|p| p.id.to_string() == ids::FAST)
        .unwrap();
    assert_eq!(p.entries_changed_ms, None);
}

/// Every field of a built track: the index's, what analysis last wrote,
/// the library's cues and My Tags, the share folder's analysis and artwork
/// paths, the audio path; and the fields reconciliation fills left empty.
#[test]
fn each_built_track_holds_the_librarys_fields() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let built = inputs(
        &copy,
        &stick,
        &request(&[ids::WARM_UP, ids::PEAK, ids::LOOSE], &[]),
    );
    let by_id: BTreeMap<String, &rbl_export::SourceTrack> =
        built.tracks.iter().map(|t| (t.id.to_string(), t)).collect();
    for spec in &lib.spec.tracks {
        let Some(t) = by_id.get(&spec.id) else {
            continue;
        };
        let details = copy.track(&spec.id).unwrap();
        assert_eq!(t.title, spec.title);
        assert_eq!(t.artist, spec.artist.clone().unwrap_or_default());
        assert_eq!(t.album, spec.album.clone().unwrap_or_default());
        assert_eq!(t.genre, spec.genre.clone().unwrap_or_default());
        assert_eq!(t.label, spec.label.clone().unwrap_or_default());
        assert_eq!(
            t.key,
            spec.key.clone().unwrap_or_default(),
            "{}",
            spec.title
        );
        assert_eq!(t.comment, spec.comment.clone().unwrap_or_default());
        assert_eq!(t.date_added, spec.date_added);
        assert_eq!(
            t.release_date,
            spec.release_date.clone().unwrap_or_default()
        );
        assert_eq!(t.bpm_x100, spec.bpm_x100);
        assert_eq!(u32::from(t.duration_sec), spec.length_sec);
        assert_eq!(t.rating, spec.rating);
        assert_eq!(t.color_id, spec.color.unwrap_or(0));
        assert_eq!(t.bitrate, spec.bitrate_kbps);
        assert_eq!(t.sample_rate, spec.sample_rate);
        assert_eq!(t.file_size, spec.file_size);
        assert_eq!(t.year, spec.year.unwrap_or(0));
        assert_eq!(details.summary.title, spec.title);
        // What the index does not hold.
        assert_eq!(t.metadata.track_number, spec.track_no);
        assert_eq!(u32::from(t.metadata.bit_depth), spec.bit_depth);
        assert_eq!(t.metadata.play_count, spec.play_count);
        assert_eq!(t.metadata.analysed, spec.analysed);
        assert_eq!(
            t.metadata.date_created,
            spec.date_created.clone().unwrap_or_default()
        );
        // The library's cues, always given (they replace the stick's).
        let cues = t.cues.as_ref().expect("cues always given");
        assert_eq!(cues.len(), spec.cues.len(), "{}", spec.title);
        // The analysis, share-relative under the library's share folder.
        assert_eq!(
            t.analysis_source,
            spec.analysis_path
                .as_ref()
                .map(|p| lib.share.join(p.trim_start_matches('/')))
        );
        assert!(t.analysis.is_empty(), "loaded by the export, not here");
        // Reconciliation's fields, never filled by the selection.
        assert!(t.device.is_none() && t.fallback.is_none());
        assert!(!t.source_unavailable && t.prepared_audio.is_none());
        assert!(t.preparation_error.is_none() && t.retained_reason.is_none());
        assert!(!t.cache_bypass);
    }
    let sunrise = by_id[SUNRISE];
    assert_eq!(
        sunrise.artwork,
        Some(lib.share.join(ARTWORK.trim_start_matches('/')))
    );
    assert_eq!(sunrise.my_tags, [PEAK_TIME.parse::<u64>().unwrap()]);
    assert_eq!(by_id[&track(1)].my_tags, Vec::<u64>::new());
    assert!(by_id[&track(1)].artwork.is_none());
    // The hot and memory cues of Sunrise Groove: three hot, one memory.
    let cues = sunrise.cues.as_ref().unwrap();
    assert_eq!(cues.len(), 4);
}

/// The library's My Tags (the whole catalog) and its identity: the
/// `DBID`, the whole tree, no automatic sync; plain playlists carry when
/// their entries last changed.
#[test]
fn the_selection_names_the_library_its_tree_and_its_my_tags() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let built = inputs(&copy, &stick, &request(&[ids::WARM_UP], &[]));
    let tags: Vec<(u64, &str, u8, u64)> = built
        .my_tags
        .iter()
        .map(|t| (t.id, t.name.as_str(), t.attribute, t.parent))
        .collect();
    let n = |s: &str| s.parse::<u64>().unwrap();
    assert_eq!(
        tags,
        [
            (n(SITUATION), "Situation", 1, 0),
            (n(PEAK_TIME), "Peak", 0, n(SITUATION)),
            (n(OPENER), "Warm-up", 0, n(SITUATION)),
        ]
    );
    assert_eq!(built.sync.db_id, DB_ID);
    assert!(!built.sync.automatic);
    let tree: BTreeSet<(u64, u64, u8)> = built
        .sync
        .tree
        .iter()
        .map(|node| (node.id, node.parent, node.attribute))
        .collect();
    let want: BTreeSet<(u64, u64, u8)> = [
        (ids::SETS, "0", 1),
        (ids::WARM_UP, ids::SETS, 0),
        (ids::PEAK, ids::SETS, 0),
        (ids::EMPTY, "0", 1),
        (ids::LOOSE, "0", 0),
        (ids::FAST, "0", 4),
        (LATER, ids::SETS, 1),
    ]
    .iter()
    .map(|(id, parent, attribute)| (n(id), n(parent), *attribute))
    .collect();
    assert_eq!(tree, want, "the whole tree, histories left out");
    let warm_up = built
        .playlists
        .iter()
        .find(|p| p.id.to_string() == ids::WARM_UP)
        .unwrap();
    assert!(warm_up.entries_changed_ms.is_some());
    assert!(built
        .playlists
        .iter()
        .all(|p| !p.device_only && p.device_id == 0));
}

/// Where the audio is read from (decision 6): the stored path when it is a
/// file; else the first of `rb_LocalFolderPath` and `OrgFolderPath` that
/// is; a path that is not absolute here is never read (decision 11 carried
/// over), even when the working directory holds a file of that name; none
/// leaves the stored path.
#[test]
fn the_audio_is_the_stored_path_else_the_first_alternate_that_is_a_file() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let built = inputs(
        &copy,
        &stick,
        &request(&[ids::PEAK, ids::LOOSE, ids::FAST], &[]),
    );
    let by_id: BTreeMap<String, &rbl_export::SourceTrack> =
        built.tracks.iter().map(|t| (t.id.to_string(), t)).collect();
    assert_eq!(
        by_id[COLD_WATER].source_path, lib.org_audio,
        "OrgFolderPath"
    );
    assert!(
        std::path::Path::new("Cargo.toml").is_file(),
        "the relative local path names a file here"
    );
    assert_eq!(
        by_id[BRASS].source_path, lib.brass_audio,
        "the relative rb_LocalFolderPath is passed over for OrgFolderPath"
    );
    assert_eq!(
        by_id[WINDOWS].source_path,
        PathBuf::from(WINDOWS_PATH),
        "none is a file: the stored path"
    );
    assert_eq!(
        by_id[&track(7)].source_path,
        lib.audio[&track(7)].clone().unwrap(),
        "the stored path"
    );
}

/// Export Track: the tracks in no playlist, after what the folder holds;
/// the folder's own loose tracks kept; a track asked twice is one track.
/// The app's `export_track_puts_a_track_on_a_stick_by_itself_and_a_sync_keeps_it_there`
/// (`src-tauri/tests/commands.rs:3466`).
#[test]
fn export_track_adds_loose_tracks_to_what_the_folder_holds() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let built = inputs(&copy, &stick, &request(&[], &[&track(3), &track(3)]));
    assert!(built.playlists.is_empty());
    let loose: Vec<String> = built.tracks.iter().map(|t| t.id.to_string()).collect();
    assert_eq!(loose, [track(3)]);
    assert!(built.keep_unlisted);

    export(&copy, &stick, &request(&[ids::WARM_UP], &[]));
    export(&copy, &stick, &request(&[], &[&track(3)]));
    // Export Track again: the held playlist, the folder's loose track, the
    // new one.
    let built = inputs(&copy, &stick, &request(&[], &[&track(8)]));
    assert_eq!(
        playlists(&built),
        [
            row(ids::SETS, "Sets", true, "0"),
            row(ids::WARM_UP, "Warm-up", false, ids::SETS)
        ]
    );
    let in_a_playlist: BTreeSet<usize> = built
        .playlists
        .iter()
        .flat_map(|p| p.track_indices.iter().copied())
        .collect();
    let loose: Vec<String> = built
        .tracks
        .iter()
        .enumerate()
        .filter(|(i, _)| !in_a_playlist.contains(i))
        .map(|(_, t)| t.id.to_string())
        .collect();
    assert_eq!(loose, [track(3), track(8)]);
    // An Export Playlist keeps the folder's loose track (`for_stick`).
    let built = inputs(&copy, &stick, &request(&[ids::PEAK], &[]));
    let ids_built: BTreeSet<String> = built.tracks.iter().map(|t| t.id.to_string()).collect();
    assert!(ids_built.contains(&track(3)), "{ids_built:?}");
    assert_eq!(
        playlists(&built)
            .iter()
            .map(|p| p.0.as_str())
            .collect::<Vec<_>>(),
        [ids::SETS, ids::WARM_UP, ids::PEAK]
    );
}

/// Export Playlist adds the asked playlist after the ones the folder holds
/// from this library, each exported again from the library as it is now.
/// The app's `export_playlist_adds_to_what_the_stick_holds`
/// (`commands.rs:5630`).
#[test]
fn export_playlist_re_exports_what_the_folder_holds_then_the_asked() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::LOOSE], &[]));
    assert_eq!(on_stick(&stick), [("Loose".to_owned(), false)]);
    export(&copy, &stick, &request(&[ids::WARM_UP], &[]));
    // The first playlist stays, in its place on the stick.
    assert_eq!(
        on_stick(&stick),
        [
            ("Loose".to_owned(), false),
            ("Sets".to_owned(), true),
            ("Warm-up".to_owned(), false)
        ]
    );
    // A track taken out of the held playlist in the library is out of it in
    // the next selection.
    lib.sql(&format!(
        "DELETE FROM djmdSongPlaylist WHERE PlaylistID = '{}' AND ContentID = '{}';",
        ids::LOOSE,
        track(4)
    ));
    let copy = lib.copy();
    let built = inputs(&copy, &stick, &request(&[ids::PEAK], &[]));
    assert_eq!(entries(&built, ids::LOOSE), [track(3)]);
    assert_eq!(
        playlists(&built)
            .iter()
            .map(|p| p.0.as_str())
            .collect::<Vec<_>>(),
        [ids::SETS, ids::WARM_UP, ids::PEAK, ids::LOOSE]
    );
}

/// `held_on_stick`'s older-record case: a manifest with no library id
/// counts as this library's when rekordbox's sync record names this
/// library. The app's `held_on_stick_accepts_an_older_record_this_library_synced`
/// (`commands.rs:5821`).
#[test]
fn an_older_record_this_library_synced_is_held() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::LOOSE], &[]));
    assert!(
        rbl_export::sync_record::read(&stick).is_some_and(|r| r.db_id == DB_ID),
        "the export left rekordbox's record"
    );
    let mut manifest = rbl_export::Manifest::load(&stick).unwrap();
    manifest.db_id = 0;
    manifest.save(&stick).unwrap();
    let built = inputs(&copy, &stick, &request(&[ids::PEAK], &[]));
    let named: Vec<String> = playlists(&built).into_iter().map(|p| p.0).collect();
    assert!(named.contains(&ids::LOOSE.to_owned()), "held: {named:?}");

    // Another library's manifest holds nothing for this one.
    let other = lib.stick("other");
    export(&copy, &other, &request(&[ids::LOOSE], &[]));
    let mut manifest = rbl_export::Manifest::load(&other).unwrap();
    manifest.db_id = 42;
    manifest.save(&other).unwrap();
    let built = inputs(&copy, &other, &request(&[ids::PEAK], &[]));
    let named: Vec<String> = playlists(&built).into_iter().map(|p| p.0).collect();
    assert_eq!(named, [ids::SETS, ids::PEAK]);
}

/// A playlist the folder holds that the library has since deleted is not
/// re-exported (it is not in the library), and a playlist id that is not
/// in the tree, or a history's, is not found.
#[test]
fn a_deleted_playlist_is_not_held_and_an_unknown_one_is_not_found() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::LOOSE], &[]));
    lib.sql(&format!(
        "DELETE FROM djmdPlaylist WHERE ID = '{}'; DELETE FROM djmdSongPlaylist WHERE PlaylistID = '{}';",
        ids::LOOSE,
        ids::LOOSE
    ));
    let copy = lib.copy();
    let built = inputs(&copy, &stick, &request(&[ids::PEAK], &[]));
    let named: Vec<String> = playlists(&built).into_iter().map(|p| p.0).collect();
    assert_eq!(named, [ids::SETS, ids::PEAK]);
    for unknown in ["424242", ids::HISTORY_ONE] {
        let err = usb_export_inputs(&copy, &stick, &request(&[unknown], &[]))
            .err()
            .unwrap();
        assert!(matches!(err, rbx_sdk::LibraryError::UnknownPlaylist(ref id) if id == unknown));
    }
}

/// Nothing here writes: the folder and the library are as they were after
/// every selection above (checked once more on its own).
#[test]
fn building_a_selection_writes_nothing() {
    if !usb_common::enabled() {
        return;
    }
    let lib: UsbLib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    export(&copy, &stick, &request(&[ids::LOOSE], &[&track(8)]));
    let before = (usb_common::tree(&stick), usb_common::tree(&lib.folder()));
    let _ = inputs(
        &copy,
        &stick,
        &request(&[ids::SETS, ids::FAST], &[&track(9)]),
    );
    assert_eq!(
        (usb_common::tree(&stick), usb_common::tree(&lib.folder())),
        before
    );
}
