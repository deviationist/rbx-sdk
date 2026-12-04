//! What `add_track` relies on in upstream, pinned: the columns
//! `Writer::import_file` writes, the shape of `analysis_data_path_for`, the
//! columns `set_analysis` changes, the key row a tag's import makes, the
//! layout `author_with_rekordbox_waves` gives and what `share_tree_ppth`
//! names. A change upstream fails here, loudly, before it reaches an add.
//! The nightly canary runs it with `write` against each candidate.
//! Feature `write`; fixture libraries in temp folders.
#![cfg(feature = "write")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod edit_common;

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;

use edit_common::{click_wav, library, rows_by_id, Lib};
use rbx_sdk::testing::id3_raw::{mp3_with_tag, Tag};
use rbx_sdk::testing::{LibrarySpec, FIXTURE_PASSPHRASE};

fn writer(lib: &Lib) -> rbl_db::write::Writer {
    let location = rbl_db::LibraryLocation {
        master_db: lib.master.clone(),
        share_root: lib.share.clone(),
        passphrase: FIXTURE_PASSPHRASE.into(),
        is_real_install: false,
    };
    let mut w = rbl_db::write::Writer::open(location, lib.root.path().join("backups")).unwrap();
    w.disable_automatic_backups();
    w
}

fn row(lib: &Lib, id: &str) -> BTreeMap<String, Option<String>> {
    rows_by_id(&lib.copy(), "djmdContent").remove(id).unwrap()
}

#[test]
fn import_file_writes_these_columns() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("pin.wav"), 120.0, 8.0);
    let mut w = writer(&lib);
    assert_eq!(w.track_id_at(&local).unwrap(), None);
    let id = w.import_file(&local).unwrap();
    assert_eq!(w.track_id_at(&local).unwrap().as_deref(), Some(id.as_str()));
    let stored = w.library().stored_path(&id).unwrap().unwrap();
    assert_eq!(stored.folder_path, local.to_string_lossy());
    assert!(w.library().drive_mapping().is_none());
    drop(w);
    let r = row(&lib, &id);
    let filled: Vec<&str> = r
        .iter()
        .filter(|(_, v)| v.is_some())
        .map(|(c, _)| c.as_str())
        .collect();
    // Every column the import fills for an untagged WAV, by name (as
    // SQLite's text sorts them).
    assert_eq!(
        filled,
        [
            "BitDepth",
            "BitRate",
            "ColorID",
            "Commnt",
            "DJPlayCount",
            "DateCreated",
            "DeliveryComment",
            "DeliveryControl",
            "DiscNo",
            "ExtInfo",
            "FileNameL",
            "FileNameS",
            "FileSize",
            "FileType",
            "FolderPath",
            "HotCueAutoLoad",
            "ID",
            "Length",
            "LyricStatus",
            "Lyricist",
            "MasterDBID",
            "MasterSongID",
            "ModifiedByRBM",
            "OrgFolderPath",
            "Rating",
            "ReleaseYear",
            "Reserved1",
            "SampleRate",
            "SamplerGain",
            "SamplerPlayOffset",
            "SamplerTrackInfo",
            "ServiceID",
            "StockDate",
            "Subtitle",
            "Title",
            "TrackNo",
            "UUID",
            "VideoAssociate",
            "created_at",
            "rb_data_status",
            "rb_file_id",
            "rb_local_data_status",
            "rb_local_deleted",
            "rb_local_synced",
            "rb_local_usn",
            "updated_at",
        ],
        "the columns import_file fills"
    );
    let v = |c: &str| r[c].as_deref();
    assert_eq!(v("FolderPath"), Some(local.to_string_lossy().as_ref()));
    assert_eq!(v("FileNameL"), Some("pin.wav"));
    assert_eq!(v("OrgFolderPath"), Some(""));
    assert_eq!(v("FileType"), Some("11"));
    assert_eq!(v("Length"), Some("8"));
    assert_eq!(v("MasterSongID"), Some(id.as_str()));
    assert_eq!(
        v("rb_file_id"),
        Some(
            std::fs::metadata(&local)
                .unwrap()
                .ino()
                .to_string()
                .as_str()
        )
    );
    for unset in [
        "Analysed",
        "AnalysisDataPath",
        "BPM",
        "KeyID",
        "ContentLink",
        "ImagePath",
    ] {
        assert_eq!(v(unset), None, "{unset}");
    }
}

#[test]
fn the_analysis_path_and_set_analysis_columns() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("pin.wav"), 120.0, 8.0);
    let mut w = writer(&lib);
    let id = w.import_file(&local).unwrap();
    let path = w.analysis_data_path_for(&id).unwrap();
    drop(w);
    let before = row(&lib, &id);
    let uuid = before["UUID"].clone().unwrap();
    let (head, tail) = uuid.split_at(3);
    assert_eq!(path, format!("/PIONEER/USBANLZ/{head}/{tail}/ANLZ0000.DAT"));

    let mut w = writer(&lib);
    let changed = w
        .set_analysis(
            &id,
            &rbl_db::write::AnalysisWrite {
                bpm_x100: 12000,
                key: Some("Am"),
                analysis_path: &path,
                length_sec: Some(8),
            },
        )
        .unwrap();
    assert_eq!(changed.rows, 1);
    drop(w);
    let after = row(&lib, &id);
    let mut moved: Vec<&str> = after
        .iter()
        .filter(|(c, v)| before[c.as_str()] != **v)
        .map(|(c, _)| c.as_str())
        .collect();
    moved.sort_unstable();
    assert_eq!(
        moved,
        [
            "Analysed",
            "AnalysisDataPath",
            "AnalysisUpdated",
            "BPM",
            "ContentLink",
            "KeyID",
            "rb_local_usn",
            "updated_at",
        ],
        "the columns set_analysis changes"
    );
    assert_eq!(after["Analysed"].as_deref(), Some("105"));
    assert_eq!(after["ContentLink"].as_deref(), Some("2885120"));
    assert_eq!(after["AnalysisUpdated"].as_deref(), Some("1"));
    assert_eq!(rbl_db::write::ANALYSED_FULL, 105);
}

/// The import makes the key row a tag names, named as the tag writes it,
/// and `ensure_detected_key` makes a missing row once.
#[test]
fn a_tags_key_row_and_ensure_detected_key() {
    let lib = library(&LibrarySpec::default());
    let local = mp3_with_tag(&lib.audio, "k.mp3", &Tag::new(4).text("TKEY", "A#m")).unwrap();
    let mut w = writer(&lib);
    let id = w.import_file(&local).unwrap();
    w.ensure_detected_key("Ebm").unwrap();
    w.ensure_detected_key("Ebm").unwrap();
    drop(w);
    let copy = lib.copy();
    let names = edit_common::key_names(&copy);
    assert_eq!(names.iter().filter(|n| *n == "A#m").count(), 1);
    assert_eq!(names.iter().filter(|n| *n == "Ebm").count(), 1);
    assert_eq!(
        copy.row_snapshot(&id).unwrap().key_name.as_deref(),
        Some("A#m")
    );
}

#[test]
fn the_authored_layout_and_the_ppth() {
    assert_eq!(rbl_anlz::share_tree_ppth("/a/b/c.mp3"), "?/c.mp3");
    assert_eq!(rbl_anlz::share_tree_ppth("C:\\Music\\y.wav"), "?/y.wav");
    assert_eq!(
        rbl_anlz::share_tree_ppth("/Volumes/Music/Café x.flac"),
        "?/Café x.flac"
    );
    let beats = [rbl_anlz::Beat {
        beat_number: 1,
        tempo_x100: 12000,
        time_ms: 0,
    }];
    let waves = rbl_anlz::RekordboxWaves {
        pwav: vec![0; 400],
        pwv2: vec![0; 100],
        pwvc: [300, 300, 500],
        pwv3: vec![0; 150],
        pwv4: vec![0; 7200],
        pwv5: vec![0; 300],
        pwv6: vec![0; 3600],
        pwv7: vec![0; 450],
    };
    let files = rbl_anlz::author_with_rekordbox_waves(
        "?/x.wav",
        &beats,
        &waves,
        rbl_anlz::Existing::default(),
    );
    let tags = |bytes: &[u8]| -> Vec<String> {
        rbl_anlz::parse(bytes)
            .unwrap()
            .sections
            .iter()
            .map(|s| String::from_utf8_lossy(&s.tag.0).into_owned())
            .collect()
    };
    assert_eq!(
        tags(&files.dat),
        ["PPTH", "PVBR", "PQTZ", "PWAV", "PWV2", "PCOB", "PCOB"]
    );
    assert_eq!(
        tags(&files.ext),
        ["PPTH", "PWV3", "PCOB", "PCOB", "PCO2", "PCO2", "PWV5", "PWV4"]
    );
    assert_eq!(tags(&files.two_ex), ["PPTH", "PWV7", "PWV6", "PWVC"]);
    for bytes in [&files.dat, &files.ext, &files.two_ex] {
        assert_eq!(
            rbl_anlz::parse(bytes).unwrap().path().as_deref(),
            Some("?/x.wav")
        );
    }
}
