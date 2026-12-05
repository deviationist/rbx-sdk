//! Key writes with write access: upstream's key-tag writer through the SDK,
//! on generated and committed fixture files in temp folders only. What
//! rekordbox writes where (`TKEY` in an MP3 or an AIFF's `ID3 ` chunk,
//! `INITIALKEY` in a FLAC, nothing in an M4A or a WAV), what is refused, and
//! that the audio survives. Read-only calls are `tests/write_access.rs`.
//! Feature `write`.
#![cfg(feature = "write")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use rbx_sdk::testing::id3_raw::{aiff_with_tag, mp3_with_tag, Tag};
use rbx_sdk::testing::{audio_fixture, audio_fixture_bytes, decode_mono, tag_with_lofty, Fixture};
use rbx_sdk::{
    read_key, read_tags, swap_key, write_key, AccessMode, ErrorKind, KeyReadOutcome,
    KeyRefusalReason, KeyWriteOptions, KeyWriteOutcome, TagField, TAGS_SCHEMA_VERSION,
};

fn granted() -> KeyWriteOptions {
    KeyWriteOptions {
        access: AccessMode::ReadWrite,
    }
}

/// The three formats rekordbox writes a key into, untagged.
const WRITABLE: [(Fixture, &str); 3] = [
    (Fixture::Mp3, "a.mp3"),
    (Fixture::Aiff, "b.aiff"),
    (Fixture::Flac, "c.flac"),
];

fn key_of(path: &Path) -> Option<String> {
    match read_key(path) {
        KeyReadOutcome::Read(r) => {
            assert_eq!(r.schema_version, TAGS_SCHEMA_VERSION);
            assert_eq!(r.path, path.to_string_lossy());
            r.key
        }
        KeyReadOutcome::Failed(f) => panic!("read_key failed: {f:?}"),
    }
}

fn written(out: KeyWriteOutcome) -> (Option<String>, Option<String>) {
    let KeyWriteOutcome::Written(w) = out else {
        panic!("expected written, got {out:?}");
    };
    assert_eq!(w.schema_version, TAGS_SCHEMA_VERSION);
    (w.key, w.before)
}

fn refused(out: KeyWriteOutcome) -> (KeyRefusalReason, Option<String>) {
    let KeyWriteOutcome::Refused(r) = out else {
        panic!("expected a refusal, got {out:?}");
    };
    assert_eq!(r.schema_version, TAGS_SCHEMA_VERSION);
    (r.reason, r.found)
}

/// Bytes and stat: what a write would change.
fn snapshot(path: &Path) -> (Vec<u8>, [i64; 8]) {
    let m = fs::metadata(path).unwrap();
    let stat = [
        i64::try_from(m.ino()).unwrap(),
        i64::try_from(m.size()).unwrap(),
        i64::from(m.mode()),
        i64::try_from(m.nlink()).unwrap(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec(),
    ];
    (fs::read(path).unwrap(), stat)
}

fn names(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    out.sort();
    out
}

#[test]
fn mp3_aiff_and_flac_get_the_key_where_rekordbox_writes_it() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in WRITABLE {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        assert_eq!(key_of(&path), None, "{name}: untagged");

        assert_eq!(
            written(write_key(&path, "8A", &granted())),
            (Some("8A".into()), None),
            "{name}"
        );

        assert_eq!(key_of(&path).as_deref(), Some("8A"), "{name}");
        // rekordbox import reads it too, through upstream's own reader.
        let tags = read_tags(&path).unwrap();
        assert_eq!(tags.fields.key.as_deref(), Some("8A"), "{name}");
        // In the tag rekordbox writes it into.
        let bytes = fs::read(&path).unwrap();
        let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        match which {
            Fixture::Mp3 => {
                assert_eq!(&bytes[..4], b"ID3\x04", "an ID3v2.4 tag in front");
                assert!(has(b"TKEY"), "{name}");
            }
            Fixture::Aiff => {
                assert!(has(b"ID3 "), "an ID3 chunk");
                assert!(has(b"TKEY"), "{name}");
            }
            _ => assert!(has(b"INITIALKEY=8A"), "{name}"),
        }
    }
    assert_eq!(names(dir.path()).len(), 3, "nothing left beside the files");
}

#[test]
fn a_classic_name_replaces_a_tagged_key_and_the_other_fields_stay() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in WRITABLE {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        tag_with_lofty(
            &path,
            &[
                (TagField::Title, "Tone"),
                (TagField::Artist, "Artist"),
                (TagField::Key, "Am"),
            ],
            None,
        )
        .unwrap();
        let before = read_tags(&path).unwrap();

        assert_eq!(
            written(write_key(&path, "Dbm", &granted())),
            (Some("Dbm".into()), Some("Am".into())),
            "{name}"
        );

        let after = read_tags(&path).unwrap();
        assert_eq!(after.fields.key.as_deref(), Some("Dbm"), "{name}");
        let mut expected = before.fields.clone();
        expected.key = Some("Dbm".into());
        assert_eq!(after.fields, expected, "{name}: only the key changed");
    }
}

#[test]
fn the_audio_is_unchanged_after_a_write() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in WRITABLE {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        let before = decode_mono(&path).unwrap();
        assert!(!before.samples.is_empty(), "{name}: decodes");

        written(write_key(&path, "12B", &granted()));
        written(swap_key(&path, Some(Some("12B")), Some("Am"), &granted()));

        let after = decode_mono(&path).unwrap();
        assert_eq!(after.sample_rate, before.sample_rate, "{name}");
        assert_eq!(after.source_channels, before.source_channels, "{name}");
        if which == Fixture::Aiff {
            // The decoder (symphonia's AIFF reader, through upstream's
            // rbl-audio) reads SSND's whole size as sound, though it counts
            // the chunk's 8-byte offset and block-size header too. With
            // SSND last (the fixture) that over-read meets the end of the
            // file; with the new ID3 chunk after it, the decoder takes that
            // chunk's 8-byte header for 8 more samples. The sound itself is
            // unchanged: every sample before them, and the bytes below.
            assert!(after.samples.starts_with(&before.samples), "{name}");
            assert_eq!(after.samples.len() - before.samples.len(), 8, "{name}");
        } else {
            assert!(after.samples == before.samples, "{name}: the same samples");
        }
    }
    // And byte for byte: the MP3's frames (everything after the new tag),
    // the AIFF's chunks before the new ID3 chunk.
    let mp3 = fs::read(dir.path().join("a.mp3")).unwrap();
    assert!(mp3.ends_with(audio_fixture_bytes(Fixture::Mp3)));
    let aiff = fs::read(dir.path().join("b.aiff")).unwrap();
    let original = audio_fixture_bytes(Fixture::Aiff);
    assert_eq!(&aiff[..4], b"FORM");
    assert_eq!(aiff[12..original.len()], original[12..]);
    assert_eq!(&aiff[original.len()..original.len() + 4], b"ID3 ");
}

#[test]
fn m4a_and_wav_are_unsupported_and_untouched() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in [
        (Fixture::M4aAac, "d.m4a"),
        (Fixture::M4aAlac, "e.m4a"),
        (Fixture::Wav, "f.wav"),
    ] {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        let before = snapshot(&path);
        for out in [
            write_key(&path, "8A", &granted()),
            swap_key(&path, None, None, &granted()),
        ] {
            let KeyWriteOutcome::Unsupported(s) = out else {
                panic!("{name}: expected unsupported, got {out:?}");
            };
            assert_eq!(s.path, path.to_string_lossy());
            assert!(s.message.contains("MP3, AIFF and FLAC"), "{}", s.message);
        }
        assert_eq!(snapshot(&path), before, "{name}: unchanged");
        assert_eq!(key_of(&path), None, "{name}: no key tag to read");
    }
    assert_eq!(names(dir.path()).len(), 3);
}

#[test]
fn a_swap_writes_only_while_the_key_is_the_expected_one() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in WRITABLE {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        written(write_key(&path, "Am", &granted()));
        let before = snapshot(&path);

        // A wrong expectation, and "no key" where there is one: refused, the
        // key found reported, the file unchanged (bytes and stat).
        for expected in [Some(Some("Dbm")), Some(None)] {
            assert_eq!(
                refused(swap_key(&path, expected, Some("8A"), &granted())),
                (KeyRefusalReason::KeyChanged, Some("Am".into())),
                "{name}"
            );
        }
        assert_eq!(snapshot(&path), before, "{name}: unchanged");

        // The right one: written, and what it held is said.
        assert_eq!(
            written(swap_key(&path, Some(Some("Am")), Some("8A"), &granted())),
            (Some("8A".into()), Some("Am".into())),
            "{name}"
        );
        // Taken out, then expected absent.
        assert_eq!(
            written(swap_key(&path, Some(Some("8A")), None, &granted())),
            (None, Some("8A".into())),
            "{name}"
        );
        assert_eq!(key_of(&path), None, "{name}");
        assert_eq!(
            written(swap_key(&path, Some(None), Some("5B"), &granted())),
            (Some("5B".into()), None),
            "{name}"
        );
    }
}

#[test]
fn a_key_first_written_and_taken_out_leaves_an_untagged_mp3_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = audio_fixture(dir.path(), Fixture::Mp3, "a.mp3").unwrap();
    let original = fs::read(&path).unwrap();
    written(write_key(&path, "Dbm", &granted()));
    written(swap_key(&path, Some(Some("Dbm")), None, &granted()));
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn an_empty_key_empties_the_tags_key() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in WRITABLE {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        written(write_key(&path, "Am", &granted()));
        assert_eq!(
            written(write_key(&path, "", &granted())),
            (Some(String::new()), Some("Am".into())),
            "{name}"
        );
        assert_eq!(key_of(&path).as_deref(), Some(""), "{name}: an empty key");
    }
}

#[test]
fn a_file_with_another_hard_link_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in WRITABLE {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        let other = dir.path().join(format!("other-{name}"));
        fs::hard_link(&path, &other).unwrap();
        let before = snapshot(&path);

        assert_eq!(
            refused(write_key(&path, "8A", &granted())),
            (KeyRefusalReason::HardLinks, None),
            "{name}"
        );

        assert_eq!(snapshot(&path), before, "{name}: unchanged");
        assert_eq!(snapshot(&other), before, "{name}: the other name too");
    }
    assert_eq!(names(dir.path()).len(), 6, "no temporary file is left");
}

#[test]
fn a_tag_that_repeats_a_frame_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let twice = Tag::new(3)
        .text("TIT2", "Title")
        .text("TKEY", "Am")
        .text("TKEY", "Cm");
    let comments = Tag::new(3)
        .frame("COMM", 0, b"\x00eng\x00first comment")
        .frame("COMM", 0, b"\x00eng\x00second comment");
    let files = [
        mp3_with_tag(dir.path(), "a.mp3", &twice).unwrap(),
        aiff_with_tag(dir.path(), "b.aiff", &twice).unwrap(),
        mp3_with_tag(dir.path(), "c.mp3", &comments).unwrap(),
    ];
    for path in &files {
        let before = snapshot(path);
        assert_eq!(
            refused(write_key(path, "8A", &granted())),
            (KeyRefusalReason::RepeatedFrame, None),
            "{}",
            path.display()
        );
        assert_eq!(snapshot(path), before, "{}: unchanged", path.display());
    }
    assert_eq!(names(dir.path()).len(), 3, "no temporary file is left");
}

#[test]
fn a_tag_that_cannot_be_read_strictly_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("broken.mp3");
    // An ID3v2.4 tag whose one frame claims more bytes than the tag holds.
    let mut bytes = b"ID3\x04\x00\x00\x00\x00\x00\x40".to_vec();
    bytes.extend_from_slice(b"TIT2\x00\x00\x00\x7f\x00\x00\x03Lost title");
    bytes.extend_from_slice(&[0; 0x40 - 21]);
    bytes.extend_from_slice(audio_fixture_bytes(Fixture::Mp3));
    fs::write(&path, &bytes).unwrap();
    let before = snapshot(&path);

    assert_eq!(
        refused(write_key(&path, "8A", &granted())),
        (KeyRefusalReason::UnreadableTag, None)
    );

    assert_eq!(snapshot(&path), before);
    assert_eq!(names(dir.path()).len(), 1, "no temporary file is left");
}

#[test]
fn a_read_only_file_is_passed_over() {
    let dir = tempfile::tempdir().unwrap();
    let path = audio_fixture(dir.path(), Fixture::Mp3, "a.mp3").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let before = snapshot(&path);

    let out = write_key(&path, "8A", &granted());
    let KeyWriteOutcome::ReadOnly(s) = out else {
        panic!("expected read_only, got {out:?}");
    };
    assert_eq!(s.path, path.to_string_lossy());

    assert_eq!(snapshot(&path), before);
    assert_eq!(names(dir.path()).len(), 1);
}

#[test]
fn a_missing_file_or_a_folder_fails() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.mp3");
    let KeyWriteOutcome::Failed(f) = write_key(&missing, "8A", &granted()) else {
        panic!("expected a failure");
    };
    assert_eq!(f.error.kind, ErrorKind::NotFound);
    assert!(!missing.exists());
    let KeyReadOutcome::Failed(f) = read_key(&missing) else {
        panic!("expected a failure");
    };
    assert_eq!(f.error.kind, ErrorKind::NotFound);

    let KeyWriteOutcome::Failed(f) = write_key(dir.path(), "8A", &granted()) else {
        panic!("expected a failure");
    };
    assert_eq!(f.error.kind, ErrorKind::Unreadable);
}

/// Upstream writes the key text as given, and so does the SDK: an edited
/// spelling rekordbox's analysis would not use is written as it is.
#[test]
fn an_edited_spelling_is_written_as_given() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in WRITABLE {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        let mut before = None;
        for key in ["G#m", "8a", "1m", " Am ", "Ünï"] {
            assert_eq!(
                written(write_key(&path, key, &granted())),
                (Some(key.to_string()), before.clone()),
                "{name} {key:?}"
            );
            assert_eq!(key_of(&path).as_deref(), Some(key), "{name} {key:?}");
            before = Some(key.to_string());
        }
        assert_eq!(read_tags(&path).unwrap().fields.key.as_deref(), Some("Ünï"));
    }
}

/// Text the tag cannot hold as given is upstream's to find (its read-back
/// of the new file does not give the key back, or the FLAC comment is too
/// large): `failed` with `invalid_options`, and the file unchanged.
#[test]
fn a_key_the_tag_cannot_hold_fails_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let huge = "x".repeat(1 << 24);
    for (which, name, key) in [
        (Fixture::Mp3, "a.mp3", "\0"),
        (Fixture::Aiff, "b.aiff", "\0"),
        (Fixture::Flac, "c.flac", huge.as_str()),
    ] {
        let path = audio_fixture(dir.path(), which, name).unwrap();
        let before = snapshot(&path);
        for out in [
            write_key(&path, key, &granted()),
            swap_key(&path, Some(None), Some(key), &granted()),
        ] {
            let KeyWriteOutcome::Failed(f) = out else {
                panic!(
                    "{name}: expected a failure, got a {:?}",
                    std::mem::discriminant(&out)
                );
            };
            assert_eq!(
                f.error.kind,
                ErrorKind::InvalidOptions,
                "{name}: {}",
                f.error.message
            );
        }
        assert_eq!(snapshot(&path), before, "{name}: unchanged");
    }
    assert_eq!(names(dir.path()).len(), 3, "no temporary file is left");
}

/// A key with characters outside Latin-1, into a file whose `TKEY` is
/// Latin-1: upstream keeps the frame's encoding (as rekordbox's `TagLib`
/// does), its read-back does not give the key back, and the file is left as
/// it was.
#[test]
fn a_key_outside_latin1_into_a_latin1_tkey_fails_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = mp3_with_tag(
        dir.path(),
        "a.mp3",
        &Tag::new(3).frame("TKEY", 0, b"\x00Am"),
    )
    .unwrap();
    let before = snapshot(&path);

    let out = write_key(&path, "F\u{266F}m", &granted());

    let KeyWriteOutcome::Failed(f) = out else {
        panic!("expected a failure, got {out:?}");
    };
    assert_eq!(
        f.error.kind,
        ErrorKind::InvalidOptions,
        "{}",
        f.error.message
    );
    assert_eq!(snapshot(&path), before, "unchanged");
    assert_eq!(key_of(&path).as_deref(), Some("Am"));
    assert_eq!(names(dir.path()).len(), 1, "no temporary file is left");
}

/// Upstream's `write_key` is `swap_key` with nothing expected, which the
/// SDK's `write_key` calls (for `before`). The same input gives the same
/// bytes both ways, so an upstream change to that fails here.
#[test]
fn write_key_writes_what_upstreams_write_key_writes() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in WRITABLE {
        let ours = audio_fixture(dir.path(), which, &format!("ours-{name}")).unwrap();
        let theirs = audio_fixture(dir.path(), which, &format!("theirs-{name}")).unwrap();
        for path in [&ours, &theirs] {
            tag_with_lofty(
                path,
                &[(TagField::Title, "Tone"), (TagField::Key, "Am")],
                None,
            )
            .unwrap();
        }
        assert_eq!(fs::read(&ours).unwrap(), fs::read(&theirs).unwrap());

        written(write_key(&ours, "12A", &granted()));
        assert_eq!(
            rbl_db::key_tag::write_key(&theirs, "12A").unwrap(),
            rbl_db::key_tag::KeyTagOutcome::Written
        );

        assert_eq!(
            fs::read(&ours).unwrap(),
            fs::read(&theirs).unwrap(),
            "{name}"
        );
    }
}

#[test]
fn the_written_json_matches_the_documented_shape() {
    let dir = tempfile::tempdir().unwrap();
    let path = audio_fixture(dir.path(), Fixture::Flac, "c.flac").unwrap();
    let shown = path.to_string_lossy().into_owned();
    let first = write_key(&path, "8A", &granted());
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::json!({
            "status": "written", "schema_version": 2, "path": shown,
            "key": "8A", "before": null,
        })
    );
    let changed = swap_key(&path, Some(Some("Am")), Some("5A"), &granted());
    assert_eq!(
        serde_json::to_value(&changed).unwrap(),
        serde_json::json!({
            "status": "refused", "schema_version": 2, "path": shown,
            "reason": "key_changed",
            "message": "the tag no longer holds the expected key; nothing was written",
            "found": "8A",
        })
    );
    assert_eq!(
        serde_json::to_value(read_key(&path)).unwrap(),
        serde_json::json!({
            "status": "read", "schema_version": 2, "path": shown, "key": "8A",
        })
    );
}
