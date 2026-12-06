//! Lookup by local path on fixture libraries. No path used here exists on
//! disk: the lookup touches no file. Needs the feature `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::too_many_lines,
    clippy::panic
)]

use std::path::{Path, PathBuf};

use rbx_sdk::library::LocalTrackOutcome;
use rbx_sdk::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{ErrorKind, LibraryCopy, LibraryError, LibraryOptions, PathMap, TrackQuery};

struct Fx {
    dir: tempfile::TempDir,
    master: PathBuf,
}

fn fx(spec: &LibrarySpec) -> Fx {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), spec).unwrap();
    Fx { dir, master }
}

fn open(f: &Fx, map: &str) -> LibraryCopy {
    let options = LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        path_map: PathMap::parse_many(map.split(';').filter(|s| !s.is_empty())).unwrap(),
    };
    LibraryCopy::open(&f.master, &options).unwrap()
}

fn all(copy: &LibraryCopy) -> Vec<rbx_sdk::TrackSummary> {
    copy.tracks(&TrackQuery::default()).unwrap().tracks
}

const MAP: &str = "/library-prefix=/local";

#[test]
fn every_printed_local_path_finds_its_track() {
    let f = fx(&LibrarySpec::odd_paths());
    let maps = ["", MAP, "/library-prefix=/local;C:\\Music=/local/win"];
    for map in maps {
        let copy = open(&f, map);
        let tracks = all(&copy);
        assert_eq!(tracks.len(), 17);
        for t in tracks.iter().filter(|t| !t.library_path.is_empty()) {
            let got = copy
                .track_by_local_path(Path::new(&t.local_path))
                .unwrap_or_else(|e| panic!("map `{map}`, {} `{}`: {e}", t.id, t.local_path));
            assert_eq!(got.summary, *t, "map `{map}`");
        }
        // The empty-path row is not in the index.
        let err = copy.track_by_local_path(Path::new("")).unwrap_err();
        assert_eq!(err.info().kind, ErrorKind::NotFound);
    }
}

#[test]
fn path_forms_find_the_clean_form() {
    let f = fx(&LibrarySpec::default());
    let copy = open(&f, MAP);
    let want = copy
        .track_by_local_path(Path::new("/local/music/alpha/sunrise-groove.mp3"))
        .unwrap();
    for q in [
        "/local/./music/../music/alpha/sunrise-groove.mp3",
        "/local//music/alpha//sunrise-groove.mp3",
        "/local/music/alpha/sunrise-groove.mp3/",
        "\\local\\music\\alpha\\sunrise-groove.mp3",
    ] {
        assert_eq!(copy.track_by_local_path(Path::new(q)).unwrap(), want, "{q}");
    }
}

fn same_name_spec() -> LibrarySpec {
    let mut spec = LibrarySpec::default();
    spec.tracks[0].path = "/library-prefix/music/alpha/same.mp3".into();
    spec.tracks[1].path = "/library-prefix/music/bravo/same.mp3".into();
    spec.tracks[2].path = "/library-prefix/music/alpha/only.mp3".into();
    spec
}

const MANY: &str = "/library-prefix/music/alpha=/m;/library-prefix/music/bravo=/m";

#[test]
fn many_to_one_is_refused_naming_every_id() {
    let f = fx(&same_name_spec());
    let copy = open(&f, MANY);
    match copy
        .track_by_local_path(Path::new("/m/same.mp3"))
        .unwrap_err()
    {
        LibraryError::AmbiguousLocalPath { ids, .. } => {
            assert_eq!(ids, ["10000", "10001"]);
        }
        e => panic!("{e}"),
    }
    let e = copy
        .track_by_local_path(Path::new("/m/same.mp3"))
        .unwrap_err();
    assert_eq!(e.info().kind, ErrorKind::Refused);
    assert_eq!(
        copy.track_by_local_path(Path::new("/m/only.mp3"))
            .unwrap()
            .summary
            .id,
        "10002"
    );

    let paths = [PathBuf::from("/m/same.mp3")];
    let LocalTrackOutcome::Failed(failed) = copy.tracks_by_local_path(&paths).next().unwrap()
    else {
        panic!("found");
    };
    assert_eq!(failed.ids, ["10000", "10001"]);
    // Both pairs, then the path itself (no `from` covers it).
    assert_eq!(
        failed.candidates,
        [
            "/library-prefix/music/alpha/same.mp3",
            "/library-prefix/music/bravo/same.mp3",
            "/m/same.mp3"
        ]
    );
    assert_eq!(failed.error.kind, ErrorKind::Refused);
}

#[test]
fn not_found_says_whether_a_pair_covers_the_path() {
    let f = fx(&LibrarySpec::default());
    let copy = open(&f, MAP);
    match copy
        .track_by_local_path(Path::new("/local/music/none.mp3"))
        .unwrap_err()
    {
        LibraryError::UnknownLocalPath { covered, .. } => assert!(covered),
        e => panic!("{e}"),
    }
    let e = copy
        .track_by_local_path(Path::new("/elsewhere/a.mp3"))
        .unwrap_err();
    assert!(
        matches!(e, LibraryError::UnknownLocalPath { covered: false, .. }),
        "{e}"
    );
    assert!(e.to_string().contains("no path-map pair covers it"));
    let paths = [PathBuf::from("/elsewhere/a.mp3")];
    let LocalTrackOutcome::Failed(failed) = copy.tracks_by_local_path(&paths).next().unwrap()
    else {
        panic!("found");
    };
    assert_eq!(failed.candidates, ["/elsewhere/a.mp3"]);
    assert_eq!(failed.ids, Vec::<String>::new());
    // No map: always covered.
    let copy = open(&f, "");
    match copy
        .track_by_local_path(Path::new("/elsewhere/a.mp3"))
        .unwrap_err()
    {
        LibraryError::UnknownLocalPath { covered, .. } => assert!(covered),
        e => panic!("{e}"),
    }
}

#[test]
fn a_row_with_an_id_that_is_not_a_number_is_refused_never_another_row() {
    let f = fx(&LibrarySpec::default());
    let location = rbl_db::LibraryLocation {
        master_db: f.master.clone(),
        share_root: f.dir.path().join("share"),
        passphrase: FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite)
        .unwrap()
        .connection()
        .execute_batch("UPDATE djmdContent SET ID = 'x-1' WHERE ID = '10011';")
        .unwrap();
    let copy = open(&f, "");
    assert_eq!(copy.unaddressable_tracks(), 1);
    let win = "C:\\Music\\Juliet\\windows-track.wav";
    assert!(matches!(
        copy.track_by_local_path(Path::new(win)).unwrap_err(),
        LibraryError::UnaddressableTrack { .. }
    ));
    let paths = [PathBuf::from(win)];
    let LocalTrackOutcome::Failed(failed) = copy.tracks_by_local_path(&paths).next().unwrap()
    else {
        panic!("found");
    };
    assert_eq!(failed.error.kind, ErrorKind::Refused);
    assert_eq!(failed.ids, ["0"]);
    // Other rows still resolve.
    assert!(copy
        .track_by_local_path(Path::new("/library-prefix/music/alpha/sunrise-groove.mp3"))
        .is_ok());
}

#[test]
fn no_filesystem_and_relative_paths_are_matched_as_written() {
    let f = fx(&LibrarySpec::odd_paths());
    let copy = open(&f, "");
    // The no-slash row is found by its bare name, wherever the process runs.
    assert_eq!(
        copy.track_by_local_path(Path::new("no-slash.mp3"))
            .unwrap()
            .summary
            .id,
        "10013"
    );
    // No working directory is joined.
    assert!(copy
        .track_by_local_path(Path::new("./no-slash.mp3"))
        .is_ok());
    assert!(copy
        .track_by_local_path(Path::new("sub/no-slash.mp3"))
        .is_err());
    assert!(!Path::new("/library-prefix").exists());
}

/// Two rows stored with one path, and two stored with two spellings of
/// another (one normal form).
fn same_path_spec() -> LibrarySpec {
    let mut spec = LibrarySpec::default();
    spec.tracks[0].path = "/library-prefix/music/alpha/twice.mp3".into();
    spec.tracks[1].path = "/library-prefix/music/alpha/twice.mp3".into();
    spec.tracks[2].path = "/library-prefix/music/bravo/spelled.mp3".into();
    spec.tracks[3].path = "/library-prefix/music//bravo/./spelled.mp3".into();
    spec
}

#[test]
fn two_rows_with_one_library_path_are_refused_naming_both() {
    let f = fx(&same_path_spec());
    for (map, query, ids, candidates) in [
        (
            "",
            "/library-prefix/music/alpha/twice.mp3",
            ["10000", "10001"],
            vec!["/library-prefix/music/alpha/twice.mp3"],
        ),
        (
            MAP,
            "/local/music/alpha/twice.mp3",
            ["10000", "10001"],
            // The pair, then the path itself (no `from` covers it).
            vec![
                "/library-prefix/music/alpha/twice.mp3",
                "/local/music/alpha/twice.mp3",
            ],
        ),
        (
            "",
            "/library-prefix/music/bravo/spelled.mp3",
            ["10002", "10003"],
            vec!["/library-prefix/music/bravo/spelled.mp3"],
        ),
    ] {
        let copy = open(&f, map);
        let e = copy.track_by_local_path(Path::new(query)).unwrap_err();
        assert_eq!(e.info().kind, ErrorKind::Refused, "map `{map}`, {query}");
        match e {
            LibraryError::AmbiguousLocalPath { ids: got, .. } => {
                assert_eq!(got, ids, "map `{map}`, {query}");
            }
            e => panic!("map `{map}`, {query}: {e}"),
        }
        let paths = [PathBuf::from(query)];
        let LocalTrackOutcome::Failed(failed) = copy.tracks_by_local_path(&paths).next().unwrap()
        else {
            panic!("map `{map}`, {query}: found");
        };
        assert_eq!(failed.ids, ids, "map `{map}`, {query}");
        assert_eq!(failed.candidates, candidates, "map `{map}`, {query}");
        assert_eq!(failed.error.kind, ErrorKind::Refused);
    }
    // A row with a path of its own still resolves.
    let copy = open(&f, MAP);
    assert_eq!(
        copy.track_by_local_path(Path::new("/local/music/delta/brass-parade.mp3"))
            .unwrap()
            .summary
            .id,
        "10004"
    );
}

#[test]
fn a_query_that_climbs_above_the_root_stops_at_the_root() {
    let f = fx(&LibrarySpec::default());
    for (map, clean) in [
        ("", "/library-prefix/music/alpha/sunrise-groove.mp3"),
        (MAP, "/local/music/alpha/sunrise-groove.mp3"),
    ] {
        let copy = open(&f, map);
        let want = copy.track_by_local_path(Path::new(clean)).unwrap();
        assert_eq!(want.summary.id, "10000");
        // `..` at the root is dropped, as a path on disk has it.
        for climb in [
            format!("/..{clean}"),
            format!("/../../..{clean}"),
            format!("/a/../..{clean}"),
        ] {
            assert_eq!(
                copy.track_by_local_path(Path::new(&climb)).unwrap(),
                want,
                "map `{map}`, {climb}"
            );
        }
    }
    // Climbing out of the mapped folder leaves the map: `/music/...` is
    // covered by no pair and is no library path.
    let copy = open(&f, MAP);
    let paths = [PathBuf::from("/local/../../music/alpha/sunrise-groove.mp3")];
    let LocalTrackOutcome::Failed(failed) = copy.tracks_by_local_path(&paths).next().unwrap()
    else {
        panic!("found");
    };
    assert_eq!(failed.error.kind, ErrorKind::NotFound);
    assert_eq!(failed.candidates, ["/music/alpha/sunrise-groove.mp3"]);
}

#[test]
fn a_relative_query_that_climbs_keeps_its_climb() {
    let mut spec = LibrarySpec::default();
    spec.tracks[0].path = "../outside/x.mp3".into();
    let f = fx(&spec);
    for map in ["", MAP] {
        let copy = open(&f, map);
        // The leading `..` is kept, so every spelling of `../outside/x.mp3`
        // finds the row stored that way (no pair covers a relative path, so
        // it is its own library path).
        for q in [
            "../outside/x.mp3",
            "./../outside/x.mp3",
            "a/../../outside/x.mp3",
            "..//outside/./x.mp3",
        ] {
            assert_eq!(
                copy.track_by_local_path(Path::new(q)).unwrap().summary.id,
                "10000",
                "map `{map}`, {q}"
            );
        }
        // One climb fewer or more is another path.
        for q in ["outside/x.mp3", "/outside/x.mp3", "../../outside/x.mp3"] {
            let e = copy.track_by_local_path(Path::new(q)).unwrap_err();
            assert_eq!(e.info().kind, ErrorKind::NotFound, "map `{map}`, {q}");
        }
        let paths = [PathBuf::from("../x")];
        let LocalTrackOutcome::Failed(failed) = copy.tracks_by_local_path(&paths).next().unwrap()
        else {
            panic!("found");
        };
        assert_eq!(failed.error.kind, ErrorKind::NotFound);
        assert_eq!(failed.candidates, ["../x"]);
    }
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_utf8_is_not_found() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let f = fx(&LibrarySpec::default());
    let copy = open(&f, MAP);
    let path = PathBuf::from(OsStr::from_bytes(b"/local/music/\xff.mp3"));
    assert!(matches!(
        copy.track_by_local_path(&path).unwrap_err(),
        LibraryError::UnknownLocalPath { covered: true, .. }
    ));
}

#[test]
fn batch_keeps_input_order_and_failure_shapes() {
    let f = fx(&same_name_spec());
    let copy = open(&f, MANY);
    let paths: Vec<PathBuf> = [
        "/m/only.mp3",
        "/m/missing.mp3",
        "/m/same.mp3",
        "/nowhere/x.mp3",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    let out: Vec<LocalTrackOutcome> = copy.tracks_by_local_path(&paths).collect();
    assert_eq!(out.len(), 4);
    assert!(matches!(&out[0], LocalTrackOutcome::Found(d) if d.summary.id == "10002"));
    let kinds: Vec<_> = out[1..]
        .iter()
        .map(|o| match o {
            LocalTrackOutcome::Failed(f) => f.error.kind,
            LocalTrackOutcome::Found(_) => panic!("found"),
        })
        .collect();
    assert_eq!(
        kinds,
        [ErrorKind::NotFound, ErrorKind::Refused, ErrorKind::NotFound]
    );
    let json = serde_json::to_value(&out[3]).unwrap();
    assert_eq!(json["status"], "failed");
    assert_eq!(json["local_path"], "/nowhere/x.mp3");
    assert_eq!(json["candidates"], serde_json::json!(["/nowhere/x.mp3"]));
    assert_eq!(json["ids"], serde_json::json!([]));
    assert!(json["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no path-map pair covers it"));
    let _ = &f.dir;
}
