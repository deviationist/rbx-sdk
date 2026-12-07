//! The My Tag reads on fixture libraries (`testing::fixture_library`), each
//! in its own temp folder: the catalog (`LibraryCopy::my_tags`) and a
//! track's tags (`TrackDetails::my_tags`), checked against upstream's own
//! readers on the same library. The fixture's catalog is upstream's fixture
//! builder's (the category Situation with the tags Peak and Warm-up, no
//! track tagged); the other rows come through `testing::fixture_sql`. Needs
//! the feature `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rbl_db::fixture::{MY_TAG_CATEGORY, MY_TAG_PEAK, MY_TAG_WARM_UP};
use rbx_sdk::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{
    LibraryCopy, LibraryOptions, MyTag, MyTagCategory, MyTagRef, TrackOutcome, TrackQuery,
    LIBRARY_SCHEMA_VERSION,
};
use serde_json::json;

fn options() -> LibraryOptions {
    LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        ..LibraryOptions::default()
    }
}

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    (dir, master)
}

fn open(master: &Path) -> LibraryCopy {
    LibraryCopy::open(master, &options()).unwrap()
}

const STAMP: &str = "'2026-01-01 00:00:00.000 +00:00'";

/// A `djmdMyTag` row: `(id, seq, name, attribute, parent, deleted)`, a name
/// of `None` stored as NULL. Attribute 1 is a category, 0 a tag.
type MyTagRow<'a> = (&'a str, i64, Option<&'a str>, i64, &'a str, u8);

/// The `djmdMyTag` rows' statements.
fn my_tag_rows(rows: &[MyTagRow]) -> String {
    let mut sql = String::new();
    for (id, seq, name, attribute, parent, deleted) in rows {
        let name = name.map_or_else(|| "NULL".to_string(), |n| format!("'{n}'"));
        writeln!(
            sql,
            "INSERT INTO djmdMyTag (ID, Seq, Name, Attribute, ParentID, UUID, \
             rb_local_deleted, created_at, updated_at) VALUES ('{id}', {seq}, {name}, \
             {attribute}, '{parent}', 'uuid-my-tag-{id}', {deleted}, {STAMP}, {STAMP});"
        )
        .unwrap();
    }
    sql
}

/// `djmdSongMyTag` rows: `(tag, track, track_no, deleted)`, each with its
/// own row id. One call per library: the row ids count from 0.
fn memberships(rows: &[(&str, &str, i64, u8)]) -> String {
    let mut sql = String::new();
    for (n, (tag, track, track_no, deleted)) in rows.iter().enumerate() {
        writeln!(
            sql,
            "INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, \
             rb_local_deleted, created_at, updated_at) VALUES ('song-my-tag-{n}', '{tag}', \
             '{track}', {track_no}, 'uuid-song-my-tag-{n}', {deleted}, {STAMP}, {STAMP});"
        )
        .unwrap();
    }
    sql
}

fn tag(id: &str, name: &str) -> MyTag {
    MyTag {
        id: id.into(),
        name: name.into(),
    }
}

fn category(id: &str, name: &str, tags: Vec<MyTag>) -> MyTagCategory {
    MyTagCategory {
        schema_version: LIBRARY_SCHEMA_VERSION,
        id: id.into(),
        name: name.into(),
        tags,
    }
}

fn tag_ref(id: &str, name: &str, category: &str) -> MyTagRef {
    MyTagRef {
        id: id.into(),
        name: name.into(),
        category: category.into(),
    }
}

fn situation() -> MyTagCategory {
    category(
        MY_TAG_CATEGORY,
        "Situation",
        vec![tag(MY_TAG_PEAK, "Peak"), tag(MY_TAG_WARM_UP, "Warm-up")],
    )
}

/// Upstream's own readers on the library at `master` (read-only): its
/// database and its index.
fn upstream(master: &Path) -> (rbl_db::Library, rbl_index::Library) {
    let location = rbl_db::LibraryLocation {
        master_db: master.to_path_buf(),
        share_root: master.parent().unwrap().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
    let (index, _) = rbl_index::load(&db).unwrap();
    (db, index)
}

/// The catalog against upstream's index, which reads `djmdMyTag` itself at
/// open (`rbl_index::Library::my_tags`): the same categories in the same
/// order, each with the same tags, by name and by id (the index keeps an id
/// as rekordbox compares it, `smart::my_tag_key`).
fn assert_catalog_is_upstreams(master: &Path, catalog: &[MyTagCategory]) {
    let (_db, index) = upstream(master);
    let theirs: Vec<(String, Vec<(String, i32)>)> = index
        .my_tags()
        .iter()
        .map(|c| {
            let tags = c.tags.iter().cloned().zip(c.ids.iter().copied()).collect();
            (c.name.clone(), tags)
        })
        .collect();
    let ours: Vec<(String, Vec<(String, i32)>)> = catalog
        .iter()
        .map(|c| {
            let tags = c
                .tags
                .iter()
                .map(|t| (t.name.clone(), rbl_index::smart::my_tag_key(&t.id)))
                .collect();
            (c.name.clone(), tags)
        })
        .collect();
    assert_eq!(ours, theirs);
}

/// Every track's tags against upstream's two reads of them: the ids of its
/// details read (`rbl_db::details::track_details`, `my_tags`) and the keys
/// of its index (`rbl_index::Library::my_tag_keys`), each kept to the tags
/// the catalog lists, once each. Returns the tracks that carry a tag.
fn assert_tracks_are_upstreams(master: &Path, copy: &LibraryCopy) -> usize {
    let (db, index) = upstream(master);
    let catalog = copy.my_tags().unwrap();
    let listed: BTreeSet<String> = catalog
        .iter()
        .flat_map(|c| c.tags.iter().map(|t| t.id.clone()))
        .collect();
    let mut tagged = 0;
    for summary in copy.tracks(&TrackQuery::default()).unwrap().tracks {
        let ours: Vec<String> = copy
            .track(&summary.id)
            .unwrap()
            .my_tags
            .into_iter()
            .map(|t| t.id)
            .collect();
        let once: BTreeSet<&String> = ours.iter().collect();
        assert_eq!(once.len(), ours.len(), "{}: each tag once", summary.id);
        let details = rbl_db::details::track_details(db.connection(), &summary.id)
            .unwrap()
            .unwrap();
        let theirs: BTreeSet<&String> = details
            .my_tags
            .iter()
            .filter(|id| listed.contains(*id))
            .collect();
        assert_eq!(once, theirs, "{}: upstream's details read", summary.id);
        let row = index.row_of(&summary.id).unwrap() as usize;
        let mut keys: Vec<i32> = ours
            .iter()
            .map(|id| rbl_index::smart::my_tag_key(id))
            .collect();
        keys.sort_unstable();
        let listed_keys: BTreeSet<i32> = listed
            .iter()
            .map(|id| rbl_index::smart::my_tag_key(id))
            .collect();
        let their_keys: Vec<i32> = index
            .my_tag_keys(row)
            .iter()
            .copied()
            .filter(|key| listed_keys.contains(key))
            .collect();
        assert_eq!(keys, their_keys, "{}: upstream's index", summary.id);
        tagged += usize::from(!ours.is_empty());
    }
    tagged
}

#[test]
fn the_fixtures_catalog_is_its_one_category_and_two_tags() {
    let (_dir, master) = fixture();
    let catalog = open(&master).my_tags().unwrap();
    assert_eq!(catalog, [situation()]);
    assert_catalog_is_upstreams(&master, &catalog);
}

/// A track with no tag, in a library whose catalog has tags: every track of
/// the fixture. Its `my_tags` is an empty list, in the JSON too.
#[test]
fn a_track_with_no_tags_has_an_empty_list() {
    let (_dir, master) = fixture();
    let copy = open(&master);
    let spec = LibrarySpec::default();
    for t in &spec.tracks {
        let details = copy.track(&t.id).unwrap();
        assert_eq!(details.my_tags, [], "{}", t.id);
        let json = serde_json::to_value(&details).unwrap();
        assert_eq!(json["my_tags"], json!([]), "{}", t.id);
    }
    assert_eq!(assert_tracks_are_upstreams(&master, &copy), 0);
}

/// Categories by `Seq`, a tie by `ID`; each one's tags likewise. Deleted
/// rows are left out, and so are a tag whose category is deleted and one
/// whose category does not exist. A category with no tag is listed with
/// none; a NULL name is empty.
#[test]
fn the_catalog_is_in_upstreams_order() {
    let (_dir, master) = fixture();
    fixture_sql(
        &master,
        &my_tag_rows(&[
            // Before Situation (Seq 1), and after it on the tie (ID).
            ("700010", 0, Some("Genre"), 1, "root", 0),
            ("700011", 1, Some("Mood"), 1, "root", 0),
            // A deleted category, and a live tag under it.
            ("700012", 2, Some("Gone"), 1, "root", 1),
            ("700120", 1, Some("Orphan"), 0, "700012", 0),
            // Genre's tags, stored out of their order; one deleted, one
            // with no name.
            ("700101", 2, Some("Techno"), 0, "700010", 0),
            ("700100", 1, Some("House"), 0, "700010", 0),
            ("700102", 3, Some("Disco"), 0, "700010", 1),
            ("700103", 4, None, 0, "700010", 0),
            // A third tag of Situation, and a tag of no category.
            ("700004", 3, Some("Closing"), 0, MY_TAG_CATEGORY, 0),
            ("700200", 1, Some("Lost"), 0, "nowhere", 0),
        ]),
    )
    .unwrap();
    let catalog = open(&master).my_tags().unwrap();
    assert_eq!(
        catalog,
        [
            category(
                "700010",
                "Genre",
                vec![
                    tag("700100", "House"),
                    tag("700101", "Techno"),
                    tag("700103", ""),
                ],
            ),
            category(
                MY_TAG_CATEGORY,
                "Situation",
                vec![
                    tag(MY_TAG_PEAK, "Peak"),
                    tag(MY_TAG_WARM_UP, "Warm-up"),
                    tag("700004", "Closing"),
                ],
            ),
            category("700011", "Mood", vec![]),
        ]
    );
    assert_catalog_is_upstreams(&master, &catalog);
}

/// The ids `<category>/<name>` names in `catalog`: every tag of that name
/// in every category of that name, as a head resolves the spelling.
fn resolve(catalog: &[MyTagCategory], spelling: &str) -> Vec<String> {
    let (category, name) = spelling.split_once('/').unwrap();
    catalog
        .iter()
        .filter(|c| c.name == category)
        .flat_map(|c| c.tags.iter().filter(|t| t.name == name))
        .map(|t| t.id.clone())
        .collect()
}

/// Two tags of one name in one category, and a second category of the same
/// name with a tag of that name too: every one is listed with its own id,
/// as upstream keeps them, and a track that carries two of them shows both.
/// So a head that takes `<category>/<name>` finds the three and refuses the
/// name, and finds a unique name's one id.
#[test]
fn tags_that_share_a_name_are_each_listed() {
    let (_dir, master) = fixture();
    let sql = my_tag_rows(&[
        ("700005", 3, Some("Peak"), 0, MY_TAG_CATEGORY, 0),
        ("700020", 2, Some("Situation"), 1, "root", 0),
        ("700021", 1, Some("Peak"), 0, "700020", 0),
    ]) + &memberships(&[
        ("700005", "10000", 1, 0),
        (MY_TAG_PEAK, "10000", 1, 0),
        ("700021", "10001", 1, 0),
    ]);
    fixture_sql(&master, &sql).unwrap();
    let copy = open(&master);
    let catalog = copy.my_tags().unwrap();
    assert_eq!(
        catalog,
        [
            category(
                MY_TAG_CATEGORY,
                "Situation",
                vec![
                    tag(MY_TAG_PEAK, "Peak"),
                    tag(MY_TAG_WARM_UP, "Warm-up"),
                    tag("700005", "Peak"),
                ],
            ),
            category("700020", "Situation", vec![tag("700021", "Peak")]),
        ]
    );
    assert_catalog_is_upstreams(&master, &catalog);
    assert_eq!(
        resolve(&catalog, "Situation/Peak"),
        [MY_TAG_PEAK, "700005", "700021"]
    );
    assert_eq!(resolve(&catalog, "Situation/Warm-up"), [MY_TAG_WARM_UP]);
    assert_eq!(resolve(&catalog, "Situation/Closing"), Vec::<String>::new());

    assert_eq!(
        copy.track("10000").unwrap().my_tags,
        [
            tag_ref(MY_TAG_PEAK, "Peak", "Situation"),
            tag_ref("700005", "Peak", "Situation"),
        ]
    );
    assert_eq!(
        copy.track("10001").unwrap().my_tags,
        [tag_ref("700021", "Peak", "Situation")]
    );
    assert_eq!(assert_tracks_are_upstreams(&master, &copy), 2);
}

/// A track's tags in the catalog's order (not the order upstream reads
/// them, by each row's `TrackNo`), each once (a second live row of one tag
/// too). A removed membership, and one of a deleted tag, are not there.
#[test]
fn a_tracks_tags_are_named_in_the_catalogs_order() {
    let (_dir, master) = fixture();
    let sql = my_tag_rows(&[("700006", 3, Some("Old"), 0, MY_TAG_CATEGORY, 1)])
        + &memberships(&[
            // 10000: Warm-up first by `TrackNo`, Peak twice.
            (MY_TAG_WARM_UP, "10000", 1, 0),
            (MY_TAG_PEAK, "10000", 5, 0),
            (MY_TAG_PEAK, "10000", 6, 0),
            // 10001: a membership removed.
            (MY_TAG_PEAK, "10001", 2, 1),
            // 10002: the deleted tag only.
            ("700006", "10002", 1, 0),
            // 10003: Warm-up only.
            (MY_TAG_WARM_UP, "10003", 2, 0),
        ]);
    fixture_sql(&master, &sql).unwrap();
    let copy = open(&master);
    let both = [
        tag_ref(MY_TAG_PEAK, "Peak", "Situation"),
        tag_ref(MY_TAG_WARM_UP, "Warm-up", "Situation"),
    ];
    assert_eq!(copy.track("10000").unwrap().my_tags, both);
    assert_eq!(copy.track("10001").unwrap().my_tags, []);
    assert_eq!(copy.track("10002").unwrap().my_tags, []);
    assert_eq!(
        copy.track("10003").unwrap().my_tags,
        [tag_ref(MY_TAG_WARM_UP, "Warm-up", "Situation")]
    );
    assert_eq!(assert_tracks_are_upstreams(&master, &copy), 2);

    // Every read of a track's details carries them.
    let ids = ["10000".to_string()];
    let Some(TrackOutcome::Found(found)) = copy.tracks_by_id(&ids).next() else {
        panic!("found");
    };
    assert_eq!(found.my_tags, both);
    let path = copy.track("10000").unwrap().summary.library_path;
    assert_eq!(
        copy.track_by_local_path(Path::new(&path)).unwrap().my_tags,
        both
    );
    // In the JSON: `{ id, name, category }`.
    let json = serde_json::to_value(copy.track("10000").unwrap()).unwrap();
    assert_eq!(
        json["my_tags"],
        json!([
            { "id": MY_TAG_PEAK, "name": "Peak", "category": "Situation" },
            { "id": MY_TAG_WARM_UP, "name": "Warm-up", "category": "Situation" },
        ])
    );
}

/// A track's live My Tag ids (`track_my_tag_ids`): every live membership,
/// each once, in text order, the ones `TrackDetails::my_tags` hides
/// included: a tag whose category is gone or deleted, a deleted tag, a
/// category's id and an id `djmdMyTag` does not hold. A removed membership
/// is not there; a track with none has an empty list; an id no live track
/// has is `UnknownTrack`.
#[test]
fn a_tracks_live_tag_ids_include_the_ones_the_details_hide() {
    let (_dir, master) = fixture();
    let sql = my_tag_rows(&[
        // A deleted category with a live tag, a live tag of no category,
        // and a deleted tag of the live category.
        ("700010", 2, Some("Gone"), 1, "root", 1),
        ("700011", 1, Some("Orphan"), 0, "700010", 0),
        ("9", 2, Some("Loose"), 0, "nowhere", 0),
        ("700006", 3, Some("Old"), 0, MY_TAG_CATEGORY, 1),
    ]) + &memberships(&[
        (MY_TAG_WARM_UP, "10000", 1, 0),
        (MY_TAG_PEAK, "10000", 5, 0),
        (MY_TAG_PEAK, "10000", 6, 0),
        ("700011", "10000", 1, 0),
        ("9", "10000", 1, 0),
        ("700006", "10000", 1, 0),
        (MY_TAG_CATEGORY, "10000", 1, 0),
        ("10", "10000", 1, 0),
        // 10001: a membership removed, and a hidden one.
        (MY_TAG_PEAK, "10001", 2, 1),
        ("700011", "10001", 2, 0),
    ]);
    fixture_sql(&master, &sql).unwrap();
    let copy = open(&master);
    // Text order: "10" before "700001" before "9".
    assert_eq!(
        copy.track_my_tag_ids("10000").unwrap(),
        [
            "10",
            MY_TAG_CATEGORY,
            MY_TAG_PEAK,
            MY_TAG_WARM_UP,
            "700006",
            "700011",
            "9"
        ]
    );
    // The details name the catalog's only.
    assert_eq!(
        copy.track("10000").unwrap().my_tags,
        [
            tag_ref(MY_TAG_PEAK, "Peak", "Situation"),
            tag_ref(MY_TAG_WARM_UP, "Warm-up", "Situation"),
        ]
    );
    assert_eq!(copy.track_my_tag_ids("10001").unwrap(), ["700011"]);
    assert_eq!(copy.track("10001").unwrap().my_tags, []);
    assert_eq!(
        copy.track_my_tag_ids("10002").unwrap(),
        Vec::<String>::new()
    );
    // Upstream's details read gives the same ids (in its own order).
    let (db, _) = upstream(&master);
    for id in ["10000", "10001", "10002"] {
        let theirs: BTreeSet<String> = db
            .track_details(id)
            .unwrap()
            .unwrap()
            .my_tags
            .into_iter()
            .collect();
        let ours: BTreeSet<String> = copy.track_my_tag_ids(id).unwrap().into_iter().collect();
        assert_eq!(ours, theirs, "{id}");
    }
    for unknown in ["424242", "", "x", "010000"] {
        assert!(
            matches!(
                copy.track_my_tag_ids(unknown),
                Err(rbx_sdk::LibraryError::UnknownTrack(_))
            ),
            "{unknown:?}"
        );
    }
}

/// No live My Tag: an empty catalog, and a track whose memberships name
/// only deleted tags shows none. The same with no rows at all, and without
/// the tables (upstream's reads check for them).
#[test]
fn an_empty_catalog_names_no_tag() {
    for emptied in [
        "UPDATE djmdMyTag SET rb_local_deleted = 1;",
        "DELETE FROM djmdMyTag;",
        "DROP TABLE djmdMyTag; DROP TABLE djmdSongMyTag;",
    ] {
        let (_dir, master) = fixture();
        let sql = memberships(&[(MY_TAG_PEAK, "10000", 1, 0)]) + emptied;
        fixture_sql(&master, &sql).unwrap();
        let copy = open(&master);
        assert_eq!(copy.my_tags().unwrap(), [], "{emptied}");
        assert_eq!(copy.track("10000").unwrap().my_tags, [], "{emptied}");
        assert_eq!(assert_tracks_are_upstreams(&master, &copy), 0, "{emptied}");
        assert_eq!(
            serde_json::to_value(copy.my_tags().unwrap()).unwrap(),
            json!([])
        );
    }
}

/// The catalog in JSON: one object per category, with its tags.
#[test]
fn the_catalog_in_json() {
    let (_dir, master) = fixture();
    let json = serde_json::to_value(open(&master).my_tags().unwrap()).unwrap();
    assert_eq!(
        json,
        json!([{
            "schema_version": LIBRARY_SCHEMA_VERSION,
            "id": MY_TAG_CATEGORY,
            "name": "Situation",
            "tags": [
                { "id": MY_TAG_PEAK, "name": "Peak" },
                { "id": MY_TAG_WARM_UP, "name": "Warm-up" },
            ],
        }])
    );
}
