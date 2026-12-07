//! The mapped flag on a track's summary and details. Needs the feature
//! `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use rbx_sdk::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{LibraryCopy, LibraryOptions, PathMap, SortKey, TrackQuery};

fn open_with(spec: &LibrarySpec, map: &str) -> (tempfile::TempDir, LibraryCopy) {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), spec).unwrap();
    let options = LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        path_map: PathMap::parse_many(map.split(';').filter(|s| !s.is_empty())).unwrap(),
    };
    let copy = LibraryCopy::open(&master, &options).unwrap();
    (dir, copy)
}

fn flags(copy: &LibraryCopy) -> Vec<Option<bool>> {
    copy.tracks(&TrackQuery::default())
        .unwrap()
        .tracks
        .iter()
        .map(|t| t.mapped)
        .collect()
}

/// A track summary's keys without a path map: SDK 0.2.0's, plus
/// `color_id` (added since, an additive field). The summary row of
/// `docs/json-shape.md` (*Library*) without `mapped`. Sorted.
const SUMMARY_KEYS: [&str; 22] = [
    "album",
    "analysis",
    "artist",
    "bpm",
    "bpm_x100",
    "color",
    "color_id",
    "date_added",
    "duration_sec",
    "file_name",
    "file_size",
    "file_type",
    "genre",
    "id",
    "key",
    "label",
    "library_path",
    "local_path",
    "position",
    "rating",
    "schema_version",
    "title",
];

/// What track details add to the summary: the details row of
/// `docs/json-shape.md` (*Library*), `my_tags` and `artwork_path` (added
/// since, additive fields) included. Sorted.
const DETAILS_KEYS: [&str; 21] = [
    "album_artist",
    "artwork_path",
    "bit_depth",
    "bitrate_kbps",
    "comment",
    "composer",
    "cues",
    "date_created",
    "disc_number",
    "lyricist",
    "message",
    "mix_name",
    "my_tags",
    "original_artist",
    "play_count",
    "playlists",
    "release_date",
    "remixer",
    "sample_rate",
    "track_number",
    "year",
];

/// The object's keys, sorted.
fn keys(value: &serde_json::Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

#[test]
fn no_map_means_no_flag_and_the_0_2_0_keys_and_color_id() {
    // Every row, the odd paths (empty, bare name, cloud) included.
    let (_d, copy) = open_with(&LibrarySpec::odd_paths(), "");
    assert!(flags(&copy).iter().all(Option::is_none));
    let mut details_keys: Vec<&str> = SUMMARY_KEYS.iter().chain(&DETAILS_KEYS).copied().collect();
    details_keys.sort_unstable();
    let page = copy.tracks(&TrackQuery::default()).unwrap();
    assert_eq!(page.tracks.len(), 17);
    for summary in &page.tracks {
        let json = serde_json::to_value(summary).unwrap();
        assert_eq!(keys(&json), SUMMARY_KEYS, "summary {}", summary.id);
        let details = serde_json::to_value(copy.track(&summary.id).unwrap()).unwrap();
        assert_eq!(keys(&details), details_keys, "details {}", summary.id);
    }
}

#[test]
fn flags_follow_the_pairs() {
    let spec = LibrarySpec::default();
    let (_d, copy) = open_with(&spec, "/library-prefix=/local");
    let f = flags(&copy);
    assert_eq!(f.iter().filter(|m| **m == Some(true)).count(), 11);
    assert_eq!(f.iter().filter(|m| **m == Some(false)).count(), 1);
    let windows = spec
        .tracks
        .iter()
        .position(|t| t.path.starts_with("C:\\Music\\"))
        .unwrap();
    assert_eq!(f[windows], Some(false));

    let (_d, copy) = open_with(&spec, "/library-prefix=/local;C:\\Music=/local/win");
    assert!(flags(&copy).iter().all(|m| *m == Some(true)));

    let (_d, copy) = open_with(&spec, "/library-prefix/mus=/x");
    assert!(flags(&copy).iter().all(|m| *m == Some(false)));
}

#[test]
fn an_empty_library_path_has_no_flag_with_or_without_a_map() {
    let spec = LibrarySpec::odd_paths();
    let empty = spec.tracks.iter().position(|t| t.path.is_empty()).unwrap();
    for map in ["", "/library-prefix=/local"] {
        let (_d, copy) = open_with(&spec, map);
        let f = flags(&copy);
        assert_eq!(f[empty], None, "map `{map}`");
        if !map.is_empty() {
            assert_eq!(f.iter().filter(|m| m.is_none()).count(), 1);
        }
    }
}

#[test]
fn track_agrees_with_the_list_row_and_sort_search_paging_keep_flags() {
    let (_d, copy) = open_with(&LibrarySpec::odd_paths(), "/library-prefix=/local");
    let all = copy.tracks(&TrackQuery::default()).unwrap();
    for t in &all.tracks {
        assert_eq!(
            copy.track(&t.id).unwrap().summary.mapped,
            t.mapped,
            "{}",
            t.id
        );
    }
    let by_id = |q: &TrackQuery| -> Vec<(String, Option<bool>)> {
        copy.tracks(q)
            .unwrap()
            .tracks
            .iter()
            .map(|t| (t.id.clone(), t.mapped))
            .collect()
    };
    let expected = |id: &str| all.tracks.iter().find(|t| t.id == id).unwrap().mapped;
    let sorted = by_id(&TrackQuery {
        sort: SortKey::Title,
        descending: true,
        offset: 2,
        limit: Some(5),
        ..TrackQuery::default()
    });
    assert_eq!(sorted.len(), 5);
    for (id, m) in sorted {
        assert_eq!(m, expected(&id));
    }
    let searched = by_id(&TrackQuery {
        search: Some("Odd".into()),
        ..TrackQuery::default()
    });
    assert_eq!(searched.len(), 5);
    for (id, m) in searched {
        assert_eq!(m, expected(&id));
    }
}
