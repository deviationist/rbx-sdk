//! `.mp4` tags follow upstream's own rule: `rbl_db::import::is_audio`. At
//! `v1.11.0` it is false for `.mp4`, so `read_tags` refuses; if upstream adds
//! `mp4`, the expectation flips with it and the canary does not turn BROKEN.
//! The same bytes named `.m4a` always read.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use rbx_sdk::tags::{read_artwork, read_tags, read_tags_files, TagField, TagsOutcome};
use rbx_sdk::testing::{audio_fixture, tag_with_lofty, tiny_png, Fixture};
use rbx_sdk::ErrorKind;

#[test]
fn the_test_follows_the_upstream_predicate() {
    let imported = rbl_db::import::is_audio(std::path::Path::new("a.mp4"));
    assert_eq!(
        imported,
        rbl_db::import::AUDIO_EXTENSIONS.contains(&"mp4"),
        "is_audio and AUDIO_EXTENSIONS disagree about mp4"
    );
}

#[test]
fn an_untagged_mp4_follows_upstream() {
    let dir = tempfile::tempdir().unwrap();
    let path = audio_fixture(dir.path(), Fixture::Mp4Aac, "tone.mp4").unwrap();
    let imported = rbl_db::import::is_audio(&path);
    if imported {
        let read = read_tags(&path).unwrap();
        assert_eq!(read.fields.title, "tone");
    } else {
        let err = read_tags(&path).unwrap_err().info();
        assert_eq!(err.kind, ErrorKind::Unsupported);
        assert!(
            err.message.contains("is not a format rekordbox plays"),
            "{}",
            err.message
        );
        let paths = vec![path];
        let out: Vec<_> = read_tags_files(&paths).collect();
        assert!(matches!(out[0], TagsOutcome::Failed(_)));
    }
}

#[test]
fn a_tagged_mp4_follows_upstream_and_the_same_bytes_as_m4a_always_read() {
    let dir = tempfile::tempdir().unwrap();
    let fields = [(TagField::Title, "Tone"), (TagField::Artist, "Artist")];
    let png = tiny_png();

    let mp4 = audio_fixture(dir.path(), Fixture::Mp4Aac, "tone.mp4").unwrap();
    tag_with_lofty(&mp4, &fields, Some(&png)).unwrap();
    let imported = rbl_db::import::is_audio(&mp4);
    if imported {
        let read = read_tags(&mp4).unwrap();
        assert_eq!(read.fields.title, "Tone");
        assert_eq!(read.fields.artist.as_deref(), Some("Artist"));
        assert_eq!(read_artwork(&mp4).unwrap().unwrap().data, png);
    } else {
        assert_eq!(
            read_tags(&mp4).unwrap_err().info().kind,
            ErrorKind::Unsupported
        );
        assert_eq!(
            read_artwork(&mp4).unwrap_err().info().kind,
            ErrorKind::Unsupported
        );
    }

    // The same bytes under the extension upstream plays: the content is fine.
    let m4a = dir.path().join("tone.m4a");
    std::fs::copy(&mp4, &m4a).unwrap();
    let read = read_tags(&m4a).unwrap();
    assert_eq!(read.fields.title, "Tone");
    assert_eq!(read.fields.artist.as_deref(), Some("Artist"));
    assert_eq!(read.audio.rekordbox_file_type, Some(4));
    assert_eq!(read_artwork(&m4a).unwrap().unwrap().data, png);
}
