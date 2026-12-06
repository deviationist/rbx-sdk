//! The lists an edit form and a file picker read, on fixture libraries
//! (`testing::fixture_library`), each in its own temp folder: the key names
//! (`LibraryCopy::key_names`), the colours (`LibraryCopy::colors`) and the
//! format rule (`is_importable`). That each is what the edits accept is in
//! `tests/edit_track.rs` and `tests/edit_add.rs` (feature `write`). Needs
//! the feature `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use rbx_sdk::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{is_importable, ColorChoice, LibraryCopy, LibraryOptions, TrackQuery};

fn options() -> LibraryOptions {
    LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        ..LibraryOptions::default()
    }
}

fn fixture(spec: &LibrarySpec) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), spec).unwrap();
    (dir, master)
}

fn open(master: &Path) -> LibraryCopy {
    LibraryCopy::open(master, &options()).unwrap()
}

/// `djmdKey` rows an edit cannot name, and names that sort apart from
/// their bytes: a deleted row, a NULL, an empty and a padded name, a second
/// row named `Am`, and `abm` and `am`, whose lowercase sorts before and
/// beside `Am`'s.
const ODD_KEYS: &str = "\
    INSERT INTO djmdKey (ID, ScaleName, rb_local_deleted, created_at, updated_at) VALUES \
      ('50', 'Ebm', 1, '2026-01-01', '2026-01-01'), \
      ('51', NULL, 0, '2026-01-01', '2026-01-01'), \
      ('52', '', 0, '2026-01-01', '2026-01-01'), \
      ('53', ' Fm', 0, '2026-01-01', '2026-01-01'), \
      ('54', 'Am', 0, '2026-01-01', '2026-01-01'), \
      ('55', 'abm', 0, '2026-01-01', '2026-01-01'), \
      ('56', 'am', 0, '2026-01-01', '2026-01-01');";

#[test]
fn key_names_are_the_fixtures_keys_in_upstreams_order() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    let names = open(&master).key_names().unwrap();
    assert_eq!(
        names,
        ["5B", "8A", "Am", "Bm", "Cm", "Dm", "Em", "F#m", "Gm"]
    );
    // Every key a track has, and nothing else: the fixture has no row
    // without a track.
    let spec = LibrarySpec::default();
    let mut used: Vec<&str> = spec
        .tracks
        .iter()
        .filter_map(|t| t.key.as_deref())
        .collect();
    used.sort_unstable();
    used.dedup();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(sorted, used);
}

#[test]
fn key_names_leave_out_what_an_edit_cannot_name_and_sort_by_lowercase() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    fixture_sql(&master, ODD_KEYS).unwrap();
    let names = open(&master).key_names().unwrap();
    // Upstream's app sorts by the lowercase; `Am` and `am` tie there and go
    // by the name itself. No deleted, NULL, empty or padded name; `Am` once.
    assert_eq!(
        names,
        ["5B", "8A", "abm", "Am", "am", "Bm", "Cm", "Dm", "Em", "F#m", "Gm"]
    );
}

/// Rows only a hand-edited library has: a BLOB name (it never equals the
/// text an edit gives) and a NULL `ID` (upstream reads the row's id as
/// text). Each is named so that a cast or a missing check would list it.
#[test]
fn key_names_leave_out_a_blob_name_and_a_row_with_no_id() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    fixture_sql(
        &master,
        "INSERT INTO djmdKey (ID, ScaleName, rb_local_deleted, created_at, updated_at) VALUES \
           ('60', X'45626D', 0, '2026-01-01', '2026-01-01'), \
           (NULL, 'Fm', 0, '2026-01-01', '2026-01-01');",
    )
    .unwrap();
    assert_eq!(
        open(&master).key_names().unwrap(),
        ["5B", "8A", "Am", "Bm", "Cm", "Dm", "Em", "F#m", "Gm"]
    );
}

#[test]
fn an_empty_key_table_gives_no_names() {
    let mut spec = LibrarySpec::default();
    for t in &mut spec.tracks {
        t.key = None;
    }
    let (_dir, master) = fixture(&spec);
    assert_eq!(open(&master).key_names().unwrap(), Vec::<String>::new());
}

/// The expected list: No Color, then the eight with `names`.
fn choices(names: [&str; 8]) -> Vec<ColorChoice> {
    std::iter::once(ColorChoice { id: 0, name: None })
        .chain((1..).zip(names).map(|(id, name)| ColorChoice {
            id,
            name: Some(name.to_string()),
        }))
        .collect()
}

/// Each track's colour as the reads give it, against the list's name for
/// the track's id.
fn assert_tracks_agree(copy: &LibraryCopy, spec: &LibrarySpec) {
    let colors = copy.colors();
    let page = copy.tracks(&TrackQuery::default()).unwrap();
    assert_eq!(page.tracks.len(), spec.tracks.len());
    let mut ids = Vec::new();
    for summary in &page.tracks {
        let track = spec.tracks.iter().find(|t| t.id == summary.id).unwrap();
        let id = track.color.unwrap_or(0);
        assert_eq!(summary.color, colors[usize::from(id)].name, "{}", track.id);
        ids.push(id);
    }
    ids.sort_unstable();
    ids.dedup();
    assert!(ids.len() > 5, "the fixture covers most colours: {ids:?}");
}

/// Upstream's own reader on the same library: `rbl_index::read_color_names`
/// into an index, and `color_name` for each id.
fn upstreams_names(master: &Path) -> Vec<String> {
    let location = rbl_db::LibraryLocation {
        master_db: master.to_path_buf(),
        share_root: master.parent().unwrap().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
    let mut index = rbl_index::Library::default();
    index.set_color_names(rbl_index::read_color_names(&db).unwrap());
    (0..=8).map(|id| index.color_name(id).to_string()).collect()
}

fn names_of(colors: &[ColorChoice]) -> Vec<String> {
    colors
        .iter()
        .map(|c| c.name.clone().unwrap_or_default())
        .collect()
}

#[test]
fn colors_are_no_color_then_the_eight_stock_names() {
    let spec = LibrarySpec::default();
    let (_dir, master) = fixture(&spec);
    let copy = open(&master);
    assert_eq!(copy.colors(), choices(rbl_db::COLOR_NAMES));
    assert_eq!(names_of(&copy.colors()), upstreams_names(&master));
    assert_tracks_agree(&copy, &spec);
}

#[test]
fn colors_take_the_librarys_own_names() {
    let spec = LibrarySpec::default();
    let (_dir, master) = fixture(&spec);
    // Renamed, emptied, NULL and deleted rows: the empty, NULL and deleted
    // ones read as the stock name, as upstream reads them.
    fixture_sql(
        &master,
        "UPDATE djmdColor SET Commnt = 'Hot' WHERE ID = '1'; \
         UPDATE djmdColor SET Commnt = '' WHERE ID = '2'; \
         UPDATE djmdColor SET Commnt = NULL WHERE ID = '3'; \
         UPDATE djmdColor SET Commnt = 'Gone', rb_local_deleted = 1 WHERE ID = '4'; \
         UPDATE djmdColor SET Commnt = 'Late Night' WHERE ID = '8';",
    )
    .unwrap();
    let copy = open(&master);
    assert_eq!(
        copy.colors(),
        choices([
            "Hot",
            "Red",
            "Orange",
            "Yellow",
            "Green",
            "Aqua",
            "Blue",
            "Late Night"
        ])
    );
    assert_eq!(names_of(&copy.colors()), upstreams_names(&master));
    assert_tracks_agree(&copy, &spec);
}

#[test]
fn a_library_without_a_colour_table_has_the_stock_names() {
    let spec = LibrarySpec::default();
    let (_dir, master) = fixture(&spec);
    fixture_sql(&master, "DROP TABLE djmdColor;").unwrap();
    let copy = open(&master);
    assert_eq!(copy.colors(), choices(rbl_db::COLOR_NAMES));
    assert_eq!(names_of(&copy.colors()), upstreams_names(&master));
    assert_tracks_agree(&copy, &spec);
}

#[test]
fn the_colour_list_in_json() {
    let (_dir, master) = fixture(&LibrarySpec::default());
    let json = serde_json::to_value(open(&master).colors()).unwrap();
    assert_eq!(json[0], serde_json::json!({ "id": 0, "name": null }));
    assert_eq!(json[1], serde_json::json!({ "id": 1, "name": "Pink" }));
    assert_eq!(json.as_array().unwrap().len(), 9);
}

/// The rule is upstream's list, by extension only: nothing is touched, so a
/// path that does not exist is answered too.
#[test]
fn importable_is_upstreams_list_by_extension() {
    for ext in rbl_db::import::AUDIO_EXTENSIONS {
        let upper = ext.to_ascii_uppercase();
        for name in [format!("/nowhere/a.{ext}"), format!("/nowhere/a.{upper}")] {
            assert!(is_importable(Path::new(&name)), "{name}");
        }
    }
    for name in [
        "/nowhere/a.txt",
        "/nowhere/a.mp4",
        "/nowhere/.wav",
        "/nowhere/wav",
    ] {
        assert!(!is_importable(Path::new(name)), "{name}");
    }
}
