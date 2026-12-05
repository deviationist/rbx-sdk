//! Shape lock for the tag surface: a hand-built outcome per variant
//! serialises to exactly the fixture and round-trips. Any change here is a
//! deliberate fixture edit in the same PR (`docs/json-shape.md`, versioning
//! rule). Needs the feature `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)] // one data table

use rbx_sdk::tags::{
    ArtworkInfo, AudioFormat, KeyRead, KeyReadOutcome, KeyRefusal, KeyRefusalReason, KeySkipped,
    KeyWriteOutcome, KeyWritten, RefusalReason, TagAudio, TagFields, TagKind, TagProvenance,
    TagsOutcome, TagsRead, Writable,
};
use rbx_sdk::{ErrorInfo, ErrorKind, FileFailure, TAGS_SCHEMA_VERSION};
use serde_json::Value;

fn provenance() -> TagProvenance {
    TagProvenance {
        sdk_version: "0.2.0-alpha.1".into(),
        upstream_tag: "v1.11.0".into(),
    }
}

fn empty_fields(title: &str) -> TagFields {
    TagFields {
        title: title.into(),
        artist: None,
        album: None,
        album_artist: None,
        original_artist: None,
        composer: None,
        remixer: None,
        lyricist: None,
        subtitle: None,
        isrc: None,
        genre: None,
        label: None,
        comment: None,
        year: None,
        release_date: None,
        track_number: None,
        disc_number: None,
        bpm: None,
        bpm_x100: None,
        key: None,
    }
}

fn full_fields() -> TagFields {
    TagFields {
        title: "Title".into(),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        album_artist: Some("Album Artist".into()),
        original_artist: Some("Original Artist".into()),
        composer: Some("Composer".into()),
        remixer: Some("Remixer".into()),
        lyricist: Some("Lyricist".into()),
        subtitle: Some("Subtitle".into()),
        isrc: Some("USRC17607839".into()),
        genre: Some("House".into()),
        label: Some("Label".into()),
        comment: Some("A comment".into()),
        year: Some(1999),
        release_date: Some("1999-05-04".into()),
        track_number: Some(3),
        disc_number: Some(2),
        bpm: Some(127.5),
        bpm_x100: Some(12750),
        key: Some("8A".into()),
    }
}

fn audio(file_type: Option<u8>) -> TagAudio {
    TagAudio {
        duration_sec: 61,
        bitrate_kbps: 320,
        sample_rate: 44100,
        bit_depth: 16,
        file_size: 2_457_600,
        rekordbox_file_type: file_type,
    }
}

fn failure() -> FileFailure {
    FileFailure {
        schema_version: TAGS_SCHEMA_VERSION,
        path: "missing.mp3".into(),
        error: ErrorInfo {
            kind: ErrorKind::NotFound,
            message: "io error: entity not found".into(),
        },
    }
}

fn tags_outcomes() -> Vec<(&'static str, TagsOutcome)> {
    vec![
        (
            "read_full",
            TagsOutcome::Read(TagsRead {
                schema_version: TAGS_SCHEMA_VERSION,
                path: "a.mp3".into(),
                format: AudioFormat::Mp3,
                audio: audio(Some(1)),
                fields: full_fields(),
                artwork: Some(ArtworkInfo {
                    mime: "image/png".into(),
                    bytes: 67,
                    fnv1a64: "0123456789abcdef".into(),
                }),
                writable: Writable::Yes {
                    tag: TagKind::Id3v24,
                },
                provenance: provenance(),
            }),
        ),
        (
            "read_minimal_not_writable",
            TagsOutcome::Read(TagsRead {
                schema_version: TAGS_SCHEMA_VERSION,
                path: "b.m4a".into(),
                format: AudioFormat::M4a,
                audio: audio(None),
                fields: empty_fields("b"),
                artwork: None,
                writable: Writable::No {
                    reason: RefusalReason::UnsupportedFormat,
                },
                provenance: provenance(),
            }),
        ),
        (
            "read_flac_writable_vorbis",
            TagsOutcome::Read(TagsRead {
                schema_version: TAGS_SCHEMA_VERSION,
                path: "c.flac".into(),
                format: AudioFormat::Flac,
                audio: audio(Some(5)),
                fields: empty_fields("c"),
                artwork: None,
                writable: Writable::Yes {
                    tag: TagKind::Vorbis,
                },
                provenance: provenance(),
            }),
        ),
        ("read_failed", TagsOutcome::Failed(failure())),
    ]
}

fn key_write_outcomes() -> Vec<(&'static str, KeyWriteOutcome)> {
    let skipped = |path: &str, message: &str| KeySkipped {
        schema_version: TAGS_SCHEMA_VERSION,
        path: path.into(),
        message: message.into(),
    };
    let refusal = |reason: KeyRefusalReason, message: &str, found: Option<&str>| KeyRefusal {
        schema_version: TAGS_SCHEMA_VERSION,
        path: "a.mp3".into(),
        reason,
        message: message.into(),
        found: found.map(Into::into),
    };
    vec![
        (
            "written",
            KeyWriteOutcome::Written(KeyWritten {
                schema_version: TAGS_SCHEMA_VERSION,
                path: "a.mp3".into(),
                key: Some("8A".into()),
                before: Some("Am".into()),
            }),
        ),
        (
            "written_key_taken_out",
            KeyWriteOutcome::Written(KeyWritten {
                schema_version: TAGS_SCHEMA_VERSION,
                path: "c.flac".into(),
                key: None,
                before: Some("Dbm".into()),
            }),
        ),
        (
            "unsupported",
            KeyWriteOutcome::Unsupported(skipped(
                "b.m4a",
                "rekordbox writes a key only into MP3, AIFF and FLAC files; nothing was written",
            )),
        ),
        (
            "read_only",
            KeyWriteOutcome::ReadOnly(skipped(
                "d.aiff",
                "the file is read-only for this user: passed over, as rekordbox passes it over",
            )),
        ),
        (
            "refused_key_changed",
            KeyWriteOutcome::Refused(refusal(
                KeyRefusalReason::KeyChanged,
                "the tag no longer holds the expected key; nothing was written",
                Some("Fm"),
            )),
        ),
        (
            "refused_read_only_mode",
            KeyWriteOutcome::Refused(refusal(
                KeyRefusalReason::ReadOnlyMode,
                "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)",
                None,
            )),
        ),
        ("failed", KeyWriteOutcome::Failed(failure())),
    ]
}

fn key_read_outcomes() -> Vec<(&'static str, KeyReadOutcome)> {
    vec![
        (
            "read",
            KeyReadOutcome::Read(KeyRead {
                schema_version: TAGS_SCHEMA_VERSION,
                path: "a.mp3".into(),
                key: Some("8A".into()),
            }),
        ),
        (
            "read_no_key",
            KeyReadOutcome::Read(KeyRead {
                schema_version: TAGS_SCHEMA_VERSION,
                path: "b.wav".into(),
                key: None,
            }),
        ),
        ("failed", KeyReadOutcome::Failed(failure())),
    ]
}

fn built() -> Value {
    let mut tags = serde_json::Map::new();
    for (name, outcome) in tags_outcomes() {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: TagsOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        tags.insert(name.to_string(), value);
    }
    let mut writes = serde_json::Map::new();
    for (name, outcome) in key_write_outcomes() {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: KeyWriteOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        writes.insert(name.to_string(), value);
    }
    let mut reads = serde_json::Map::new();
    for (name, outcome) in key_read_outcomes() {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: KeyReadOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        reads.insert(name.to_string(), value);
    }
    serde_json::json!({ "tags": tags, "key_write": writes, "key_read": reads })
}

#[test]
fn serialises_to_the_fixture_and_round_trips() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/schema-tags-v1.json")).expect("fixture parses");
    assert_eq!(built(), fixture);
}

/// Every `schema_version` in the fixture is the surface's constant, nested
/// failures included, so a bump of the constant is a fixture edit too.
#[test]
fn every_schema_version_in_the_fixture_is_the_constant() {
    fn walk(value: &Value, found: &mut usize) {
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    if key == "schema_version" {
                        assert_eq!(v.as_u64(), Some(u64::from(TAGS_SCHEMA_VERSION)));
                        *found += 1;
                    }
                    walk(v, found);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/schema-tags-v1.json")).expect("fixture parses");
    let mut found = 0;
    walk(&fixture, &mut found);
    // 4 read outcomes, 7 key-write outcomes and 3 key-read outcomes, each
    // with one.
    assert_eq!(found, 14);
}

#[test]
fn tag_kinds_and_formats_have_their_json_names() {
    let kinds: Vec<Value> = [TagKind::Id3v23, TagKind::Id3v24, TagKind::Vorbis]
        .iter()
        .map(|k| serde_json::to_value(k).unwrap())
        .collect();
    assert_eq!(kinds, ["id3v2.3", "id3v2.4", "vorbis"]);
    let formats: Vec<Value> = [
        AudioFormat::Mp3,
        AudioFormat::Aac,
        AudioFormat::M4a,
        AudioFormat::Flac,
        AudioFormat::Wav,
        AudioFormat::Aiff,
        AudioFormat::Ogg,
        AudioFormat::Opus,
    ]
    .iter()
    .map(|f| serde_json::to_value(f).unwrap())
    .collect();
    assert_eq!(
        formats,
        ["mp3", "aac", "m4a", "flac", "wav", "aiff", "ogg", "opus"]
    );
}
