//! Shape lock for the library surface: a hand-built value per type serialises
//! to exactly the fixture and round-trips. Any change here is a deliberate
//! fixture edit in the same PR (`docs/json-shape.md`, versioning rule). Needs
//! the feature `rekordbox`.
//!
//! `TrackDetails` flattens `TrackSummary` and sits inside an internally tagged
//! enum; serde buffers such values, so the round trip here is the proof they
//! survive it.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)] // one data table

use rbx_sdk::library::{
    AnalysisState, CueSummary, LibraryInfo, LibraryProvenance, LookupFailure, PlaylistKind,
    PlaylistNode, PlaylistRef, TrackDetails, TrackOutcome, TrackPage, TrackSummary,
};
use rbx_sdk::tags::AudioFormat;
use rbx_sdk::{ErrorInfo, ErrorKind, LIBRARY_SCHEMA_VERSION};
use serde_json::Value;

const V: u32 = LIBRARY_SCHEMA_VERSION;

fn summary(id: &str, title: &str) -> TrackSummary {
    TrackSummary {
        schema_version: V,
        id: id.into(),
        position: 1,
        title: title.into(),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        genre: Some("House".into()),
        label: None,
        key: Some("Am".into()),
        bpm: Some(128.0),
        bpm_x100: Some(12800),
        duration_sec: 360,
        rating: 4,
        color: Some("Pink".into()),
        date_added: Some("2026-01-05".into()),
        file_type: Some(AudioFormat::Mp3),
        file_size: 14_400_000,
        file_name: "a.mp3".into(),
        library_path: "/library-prefix/music/a.mp3".into(),
        local_path: "/music/a.mp3".into(),
        analysis: AnalysisState {
            analyzed: true,
            locked: false,
            has_analysis_file: true,
        },
    }
}

fn bare_summary() -> TrackSummary {
    TrackSummary {
        schema_version: V,
        id: "10001".into(),
        position: 2,
        title: "Bare".into(),
        artist: None,
        album: None,
        genre: None,
        label: None,
        key: None,
        bpm: None,
        bpm_x100: None,
        duration_sec: 0,
        rating: 0,
        color: None,
        date_added: None,
        file_type: None,
        file_size: 0,
        file_name: String::new(),
        library_path: String::new(),
        local_path: String::new(),
        analysis: AnalysisState {
            analyzed: false,
            locked: true,
            has_analysis_file: false,
        },
    }
}

fn details() -> TrackDetails {
    TrackDetails {
        summary: summary("10000", "Full"),
        album_artist: Some("Album Artist".into()),
        original_artist: Some("Original Artist".into()),
        composer: Some("Composer".into()),
        remixer: Some("Remixer".into()),
        lyricist: Some("Lyricist".into()),
        mix_name: Some("Extended".into()),
        comment: Some("A comment".into()),
        message: Some("A message".into()),
        year: Some(1999),
        release_date: Some("1999-05-04".into()),
        track_number: Some(3),
        disc_number: Some(2),
        bitrate_kbps: 320,
        sample_rate: 44100,
        bit_depth: 16,
        play_count: 7,
        date_created: Some("2026-01-01".into()),
        cues: CueSummary {
            hot_cues: 3,
            hot_letters: "ABD".into(),
            memory_cues: 1,
            loops: 1,
            active_loop: true,
        },
        playlists: vec![PlaylistRef {
            id: "900002".into(),
            name: "Warm-up".into(),
            path: vec!["Sets".into(), "Warm-up".into()],
        }],
    }
}

fn bare_details() -> TrackDetails {
    TrackDetails {
        summary: bare_summary(),
        album_artist: None,
        original_artist: None,
        composer: None,
        remixer: None,
        lyricist: None,
        mix_name: None,
        comment: None,
        message: None,
        year: None,
        release_date: None,
        track_number: None,
        disc_number: None,
        bitrate_kbps: 0,
        sample_rate: 0,
        bit_depth: 0,
        play_count: 0,
        date_created: None,
        cues: CueSummary {
            hot_cues: 0,
            hot_letters: String::new(),
            memory_cues: 0,
            loops: 0,
            active_loop: false,
        },
        playlists: vec![],
    }
}

fn node(
    id: &str,
    parent: Option<&str>,
    name: &str,
    kind: PlaylistKind,
    ids: Option<Vec<&str>>,
) -> PlaylistNode {
    PlaylistNode {
        schema_version: V,
        id: id.into(),
        parent_id: parent.map(Into::into),
        name: name.into(),
        kind,
        // Fixture parents are all the folder `Sets`.
        path: parent.map_or_else(|| vec![name.into()], |_| vec!["Sets".into(), name.into()]),
        position: 1,
        track_count: ids.as_ref().map_or(3, Vec::len),
        track_ids: ids.map(|v| v.into_iter().map(Into::into).collect()),
    }
}

fn built() -> Value {
    let info = LibraryInfo {
        schema_version: V,
        source: "master-copy.db".into(),
        tracks: 12,
        playlists: 4,
        folders: 2,
        smart_playlists: 1,
        histories: 2,
        provenance: LibraryProvenance {
            sdk_version: "0.2.0-alpha.1".into(),
            upstream_tag: "v1.11.0".into(),
        },
    };
    let page = TrackPage {
        total: 12,
        tracks: vec![summary("10000", "One"), bare_summary()],
    };
    let outcomes = [
        ("track_found", TrackOutcome::Found(details())),
        ("track_found_bare", TrackOutcome::Found(bare_details())),
        (
            "track_failed",
            TrackOutcome::Failed(LookupFailure {
                schema_version: V,
                id: "999".into(),
                error: ErrorInfo {
                    kind: ErrorKind::NotFound,
                    message: "no track with id `999`".into(),
                },
            }),
        ),
    ];
    let mut out = serde_json::Map::new();
    out.insert("info".into(), serde_json::to_value(&info).unwrap());
    assert_eq!(
        serde_json::from_value::<LibraryInfo>(out["info"].clone()).unwrap(),
        info
    );
    out.insert("page".into(), serde_json::to_value(&page).unwrap());
    assert_eq!(
        serde_json::from_value::<TrackPage>(out["page"].clone()).unwrap(),
        page
    );
    out.insert(
        "summary".into(),
        serde_json::to_value(summary("10000", "One")).unwrap(),
    );
    out.insert("details".into(), serde_json::to_value(details()).unwrap());
    assert_eq!(
        serde_json::from_value::<TrackDetails>(out["details"].clone()).unwrap(),
        details()
    );
    for (name, outcome) in outcomes {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: TrackOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        out.insert(name.into(), value);
    }
    let nodes = [
        (
            "node_folder",
            node("900001", None, "Sets", PlaylistKind::Folder, None),
        ),
        (
            "node_playlist_with_tracks",
            node(
                "900002",
                Some("900001"),
                "Warm-up",
                PlaylistKind::Playlist,
                Some(vec!["10000", "10001", "10000"]),
            ),
        ),
        (
            "node_smart",
            node("900006", None, "Fast", PlaylistKind::Smart, None),
        ),
    ];
    for (name, n) in nodes {
        let value = serde_json::to_value(&n).unwrap();
        let back: PlaylistNode = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, n, "{name} round-trips");
        out.insert(name.into(), value);
    }
    Value::Object(out)
}

#[test]
fn serialises_to_the_fixture_and_round_trips() {
    let fixture: Value = serde_json::from_str(include_str!("fixtures/schema-library-v1.json"))
        .expect("fixture parses");
    assert_eq!(built(), fixture);
}

/// `track_ids` is absent unless asked for, never `null`.
#[test]
fn track_ids_is_absent_without_tracks() {
    let value = serde_json::to_value(node("1", None, "x", PlaylistKind::Folder, None)).unwrap();
    assert!(value.get("track_ids").is_none());
}

/// Every `schema_version` in the fixture is the surface's constant, nested
/// ones included.
#[test]
fn every_schema_version_in_the_fixture_is_the_constant() {
    fn walk(value: &Value, found: &mut usize) {
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    if key == "schema_version" {
                        assert_eq!(v.as_u64(), Some(u64::from(LIBRARY_SCHEMA_VERSION)));
                        *found += 1;
                    }
                    walk(v, found);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let fixture: Value = serde_json::from_str(include_str!("fixtures/schema-library-v1.json"))
        .expect("fixture parses");
    let mut found = 0;
    walk(&fixture, &mut found);
    assert!(found >= 10, "{found}");
}

#[test]
fn playlist_kinds_have_their_json_names() {
    let kinds: Vec<Value> = [
        PlaylistKind::Folder,
        PlaylistKind::Playlist,
        PlaylistKind::Smart,
    ]
    .iter()
    .map(|k| serde_json::to_value(k).unwrap())
    .collect();
    assert_eq!(kinds, ["folder", "playlist", "smart"]);
}
