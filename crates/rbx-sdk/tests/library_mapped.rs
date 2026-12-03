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

#[test]
fn no_map_means_no_flag_and_the_0_2_0_key_set() {
    let (_d, copy) = open_with(&LibrarySpec::default(), "");
    assert!(flags(&copy).iter().all(Option::is_none));
    let page = copy.tracks(&TrackQuery::default()).unwrap();
    let json = serde_json::to_value(&page.tracks[0]).unwrap();
    assert!(json.get("mapped").is_none());
    let details = serde_json::to_value(copy.track(&page.tracks[0].id).unwrap()).unwrap();
    assert!(details.get("mapped").is_none());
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
