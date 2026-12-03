//! The test-support fixtures work: each audio fixture reads through upstream's
//! tag reader as an untagged file of the right type, and the fixture library
//! opens through `rbl_db` and loads through `rbl_index`. Needs the feature
//! `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use rbx_sdk::testing::{
    audio_fixture, fixture_library, ids, installed_options_json, Fixture, LibrarySpec,
    FIXTURE_PASSPHRASE,
};

#[test]
fn each_audio_fixture_reads_as_untagged_with_the_right_file_type() {
    let dir = tempfile::tempdir().unwrap();
    for (fixture, name, file_type) in [
        (Fixture::Mp3, "tone.mp3", 1),
        (Fixture::Aiff, "tone.aiff", 12),
        (Fixture::Flac, "tone.flac", 5),
        (Fixture::Wav, "tone.wav", 11),
        (Fixture::M4aAac, "tone-aac.m4a", 4),
        (Fixture::M4aAlac, "tone-alac.m4a", 6),
    ] {
        let path = audio_fixture(dir.path(), fixture, name).unwrap();
        let tags = rbl_db::import::read_tags(&path).unwrap();
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            tags.title, stem,
            "{name}: title falls back to the file stem"
        );
        let empty = rbl_db::import::TrackTags {
            title: stem,
            // what the file's own properties say, nothing else
            mp4_file_type: tags.mp4_file_type,
            duration_sec: tags.duration_sec,
            bitrate: tags.bitrate,
            sample_rate: tags.sample_rate,
            bit_depth: tags.bit_depth,
            file_size: tags.file_size,
            ..rbl_db::import::TrackTags::default()
        };
        assert_eq!(tags, empty, "{name}: no tag field is set");
        let kind = tags
            .mp4_file_type
            .or_else(|| rbl_db::import::file_type(&path));
        assert_eq!(kind, Some(file_type), "{name}");
        assert_eq!(tags.sample_rate, 44100, "{name}");
        assert_eq!(tags.duration_sec, 1, "{name}");
        assert!(
            rbl_db::import::read_artwork(&path).unwrap().is_none(),
            "{name}"
        );
    }
}

#[test]
fn the_fixture_library_loads_with_its_playlists_and_histories() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let location = rbl_db::LibraryLocation {
        master_db: master,
        share_root: dir.path().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let library = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
    let (index, _stats) = rbl_index::load(&library).unwrap();
    assert_eq!(index.len(), 12);

    let playlists = index.playlists();
    let named = |name: &str| (0..playlists.len()).find(|&i| playlists.names.get(i) == name);
    for name in ["Sets", "Warm-up", "Peak", "Empty", "Loose", "Fast"] {
        assert!(named(name).is_some(), "playlist {name}");
    }
    assert_eq!(playlists.members[named("Warm-up").unwrap()].len(), 3);
    assert_eq!(playlists.members[named("Peak").unwrap()].len(), 4);
    assert_eq!(playlists.attribute[named("Sets").unwrap()], 1);
    assert_eq!(playlists.attribute[named("Empty").unwrap()], 1);
    assert_eq!(playlists.attribute[named("Fast").unwrap()], 4);
    assert_eq!(playlists.ids[named("Fast").unwrap()].to_string(), ids::FAST);

    let histories = index.histories();
    assert_eq!(histories.len(), 3, "one folder and two sessions");
    let sessions = (0..histories.len())
        .filter(|&i| histories.attribute[i] == 0)
        .count();
    assert_eq!(sessions, 2);
}

#[test]
fn the_options_json_names_the_fixture() {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    let options = installed_options_json(dir.path(), &master).unwrap();
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(options).unwrap()).unwrap();
    assert_eq!(json["options"][0][0], "db-path");
    assert_eq!(json["options"][0][1], master.to_string_lossy().as_ref());
}

#[test]
fn the_fixture_fills_every_details_column_with_its_own_value() {
    let dir = tempfile::tempdir().unwrap();
    let spec = LibrarySpec::default();
    let master = fixture_library(dir.path(), &spec).unwrap();
    let location = rbl_db::LibraryLocation {
        master_db: master,
        share_root: dir.path().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let library = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
    for t in [
        &spec.tracks[2],
        &spec.tracks[4],
        &spec.tracks[7],
        &spec.tracks[0],
    ] {
        let d = library.track_details(&t.id).unwrap().unwrap();
        let text = |v: &Option<String>| v.clone().unwrap_or_default();
        assert_eq!(d.album_artist, text(&t.album_artist), "{}", t.id);
        assert_eq!(d.original_artist, text(&t.original_artist), "{}", t.id);
        assert_eq!(d.composer, text(&t.composer), "{}", t.id);
        assert_eq!(d.remixer, text(&t.remixer), "{}", t.id);
        assert_eq!(d.lyricist, text(&t.lyricist), "{}", t.id);
        assert_eq!(d.mix_name, text(&t.mix_name), "{}", t.id);
        assert_eq!(d.message, text(&t.message), "{}", t.id);
        assert_eq!(d.year, u32::from(t.year.unwrap()), "{}", t.id);
        assert_eq!(d.release_date, text(&t.release_date), "{}", t.id);
        assert_eq!(d.disc_number, t.disc_no.unwrap_or(0), "{}", t.id);
        assert_eq!(d.bitrate, t.bitrate_kbps, "{}", t.id);
        assert_eq!(d.sample_rate, t.sample_rate, "{}", t.id);
        assert_eq!(d.bit_depth, t.bit_depth, "{}", t.id);
        assert_eq!(d.date_created, text(&t.date_created), "{}", t.id);
    }
    // The values differ between tracks, so a swap shows.
    let a = library.track_details(&spec.tracks[2].id).unwrap().unwrap();
    let b = library.track_details(&spec.tracks[4].id).unwrap().unwrap();
    assert_ne!(a.composer, b.composer);
    assert_ne!(a.album_artist, b.album_artist);
}
