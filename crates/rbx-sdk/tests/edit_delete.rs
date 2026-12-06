//! `delete_tracks` on fixture libraries: tracks and their playlist entries
//! out, each playlist numbered 1 to n again in its order, what a delete
//! leaves (cues, plays, Tag List, My Tags, the analysis and artwork files,
//! the audio), ids that are not live tracks, a repeated
//! id, a second delete, no ids, the target guards and a library in use (each
//! leaving the copy's bytes as they were), the path map and the JSON. After
//! every write the copy is reopened and `quick_check` passes. Feature
//! `write`; every library is generated in a temp folder.
#![cfg(feature = "write")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod edit_common;

use std::collections::BTreeMap;
use std::fs;

use edit_common::{
    delete_failed, delete_granted, delete_refused, delete_tracks, deleted, ids, library, raw_sql,
    rows_a_delete_leaves, rows_by_id, tables_but, Lib, ARTWORK,
};
use rbx_sdk::library::PlaylistRef;
use rbx_sdk::testing::{ids as playlist, LibrarySpec};
use rbx_sdk::{DeleteRefusalReason, ErrorKind, LibraryCopy, LibraryError, EDIT_SCHEMA_VERSION};

type Row = BTreeMap<String, Option<String>>;

/// The library still opens: a fresh private copy passes `quick_check`.
fn still_opens(lib: &Lib) -> LibraryCopy {
    let copy = lib.copy();
    assert_eq!(copy.quick_check().unwrap(), ["ok"]);
    copy
}

/// The update counter (`agentRegistry.localUpdateCount`).
fn counter(copy: &LibraryCopy) -> i64 {
    let tables = copy.tables().unwrap();
    let t = tables.iter().find(|t| t.name == "agentRegistry").unwrap();
    let key = t.columns.iter().position(|c| c == "registry_id").unwrap();
    let value = t.columns.iter().position(|c| c == "int_1").unwrap();
    t.rows
        .iter()
        .find(|r| r[key].as_deref() == Some("localUpdateCount"))
        .and_then(|r| r[value].as_deref())
        .unwrap()
        .parse()
        .unwrap()
}

/// The columns of a row that differ between two reads, sorted.
fn moved(before: &Row, after: &Row) -> Vec<String> {
    let mut out: Vec<String> = after
        .iter()
        .filter(|(c, v)| before[c.as_str()] != **v)
        .map(|(c, _)| c.clone())
        .collect();
    out.sort();
    out
}

/// A playlist's member ids, in its order, as the library reads give them.
fn members(copy: &LibraryCopy, id: &str) -> Vec<String> {
    copy.playlists(true)
        .into_iter()
        .find(|p| p.id == id)
        .unwrap()
        .track_ids
        .unwrap()
}

/// A playlist's live entries as `(entry id, TrackNo)`, by number.
fn numbered(copy: &LibraryCopy, playlist_id: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = rows_by_id(copy, "djmdSongPlaylist")
        .into_iter()
        .filter(|(_, r)| {
            r["PlaylistID"].as_deref() == Some(playlist_id)
                && r["rb_local_deleted"].as_deref() != Some("1")
        })
        .map(|(id, r)| (id, r["TrackNo"].clone().unwrap()))
        .collect();
    out.sort_by_key(|(_, n)| n.parse::<i64>().unwrap());
    out
}

fn warm_up() -> PlaylistRef {
    PlaylistRef {
        id: playlist::WARM_UP.into(),
        name: "Warm-up".into(),
        path: vec!["Sets".into(), "Warm-up".into()],
    }
}

fn peak() -> PlaylistRef {
    PlaylistRef {
        id: playlist::PEAK.into(),
        name: "Peak".into(),
        path: vec!["Sets".into(), "Peak".into()],
    }
}

/// Two tracks out: "Sunrise Groove" (in Warm-up twice, and in the smart
/// playlist Fast) and "Fast Lane" (first in Peak). Their rows are
/// tombstoned, their entries too, and Warm-up and Peak close up, in their
/// order; Loose is untouched. Every row the removal changed has a USN of
/// its own above the counter before, and the counter is at the highest.
#[test]
fn tracks_leave_the_collection_and_their_playlists_close_up() {
    let lib = library(&LibrarySpec::default());
    let map = format!("/library-prefix/music={}", lib.audio.display());
    let start = lib.copy();
    let usn_before = counter(&start);
    // The library reads put "Sunrise Groove" in the smart playlist too;
    // the delete names the playlists it has entries in.
    let shown: Vec<String> = start
        .track("10000")
        .unwrap()
        .playlists
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(shown, ["Warm-up", "Fast"]);

    let d = deleted(delete_tracks(
        &lib.master,
        &ids(&["10000", "10007"]),
        &delete_granted(Some(&map)),
    ));
    assert_eq!(d.schema_version, EDIT_SCHEMA_VERSION);
    assert_eq!(d.not_found, Vec::<String>::new());
    // Two tracks, two entries in Warm-up and one in Peak.
    assert_eq!(d.rows, 5);
    let [sunrise, fast] = d.tracks.as_slice() else {
        panic!("{:?}", d.tracks);
    };
    assert_eq!(
        (sunrise.id.as_str(), sunrise.title.as_str()),
        ("10000", "Sunrise Groove")
    );
    assert_eq!(
        sunrise.stored_path,
        "/library-prefix/music/alpha/sunrise-groove.mp3"
    );
    assert_eq!(
        sunrise.local_path,
        lib.audio.join("alpha/sunrise-groove.mp3").to_string_lossy()
    );
    assert_eq!(sunrise.mapped, Some(true));
    assert_eq!(
        sunrise.analysis_path.as_deref(),
        Some("/PIONEER/USBANLZ/fix00/ANLZ0000.DAT")
    );
    assert_eq!(sunrise.artwork_path, None);
    assert_eq!(sunrise.playlists, [warm_up()]);
    assert_eq!(
        (fast.id.as_str(), fast.title.as_str()),
        ("10007", "Fast Lane")
    );
    assert_eq!(
        fast.analysis_path.as_deref(),
        Some("/PIONEER/USBANLZ/fix07/ANLZ0000.DAT")
    );
    assert_eq!(fast.playlists, [peak()]);

    let copy = still_opens(&lib);
    for id in ["10000", "10007"] {
        assert!(matches!(copy.track(id), Err(LibraryError::UnknownTrack(_))));
    }
    assert_eq!(copy.info().tracks, 10);
    let content = rows_by_id(&copy, "djmdContent");
    for id in ["10000", "10007"] {
        assert_eq!(
            content[id]["rb_local_deleted"].as_deref(),
            Some("1"),
            "{id}"
        );
    }
    assert_eq!(members(&copy, playlist::WARM_UP), ["10001"]);
    assert_eq!(members(&copy, playlist::PEAK), ["10010", "10002", "10005"]);
    assert_eq!(members(&copy, playlist::LOOSE), ["10003", "10004"]);
    let entry = |pid: &str, n: usize| format!("fixture-song-{pid}-{n}");
    let one = |pid: &str, n: usize, no: &str| (entry(pid, n), no.to_string());
    assert_eq!(
        numbered(&copy, playlist::WARM_UP),
        [one(playlist::WARM_UP, 1, "1")]
    );
    assert_eq!(
        numbered(&copy, playlist::PEAK),
        [
            one(playlist::PEAK, 1, "1"),
            one(playlist::PEAK, 2, "2"),
            one(playlist::PEAK, 3, "3"),
        ]
    );
    assert_eq!(
        numbered(&copy, playlist::LOOSE),
        [one(playlist::LOOSE, 0, "1"), one(playlist::LOOSE, 1, "2")]
    );
    let entries = rows_by_id(&copy, "djmdSongPlaylist");
    for gone in [
        entry(playlist::WARM_UP, 0),
        entry(playlist::WARM_UP, 2),
        entry(playlist::PEAK, 0),
    ] {
        assert_eq!(
            entries[&gone]["rb_local_deleted"].as_deref(),
            Some("1"),
            "{gone}"
        );
    }

    // Every row with a USN above the counter before: the two tracks, the
    // three entries, and the four entries renumbered. No two share one,
    // and the counter is at the highest.
    let mut usns: Vec<i64> = content
        .values()
        .chain(entries.values())
        .filter_map(|r| r["rb_local_usn"].as_deref()?.parse::<i64>().ok())
        .filter(|&usn| usn > usn_before)
        .collect();
    assert_eq!(usns.len(), 9, "{usns:?}");
    usns.sort_unstable();
    usns.dedup();
    assert_eq!(usns.len(), 9, "no two rows share a USN");
    assert_eq!(counter(&copy), *usns.last().unwrap());
}

/// What a delete may change (`docs/library-edits.md`, *What a delete may
/// change*): the track's row (`rb_local_deleted`, `rb_local_usn`,
/// `updated_at`), its playlist entries (the same), the number of the other
/// entries of its playlists that move, and the update counter. Every other
/// row of every table (its cues, plays, Tag List and My Tag rows
/// included), the share folder and its analysis and artwork
/// files, and the audio file as they were; nothing is left beside the copy.
#[test]
fn only_what_a_delete_may_change_changes() {
    let lib = library(&LibrarySpec::default());
    rows_a_delete_leaves(&lib, "10000");
    let analysis = lib.share.join("PIONEER/USBANLZ/fix00");
    fs::create_dir_all(&analysis).unwrap();
    for (ext, bytes) in [("DAT", &b"dat"[..]), ("EXT", b"ext"), ("2EX", b"2ex")] {
        fs::write(analysis.join(format!("ANLZ0000.{ext}")), bytes).unwrap();
    }
    let artwork = lib.share.join(ARTWORK.trim_start_matches('/'));
    fs::create_dir_all(artwork.parent().unwrap()).unwrap();
    fs::write(&artwork, b"art").unwrap();
    let audio = lib.audio.join("alpha/sunrise-groove.mp3");
    fs::create_dir_all(audio.parent().unwrap()).unwrap();
    fs::write(&audio, b"not really audio").unwrap();
    let share = edit_common::files_under(&lib.share);
    let listing = || {
        let mut names: Vec<String> = fs::read_dir(lib.folder())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    assert_eq!(listing(), ["master.db", "share"]);
    let start = lib.copy();
    let changed = ["djmdContent", "djmdSongPlaylist", "agentRegistry"];
    let others = tables_but(&start, &changed);
    let content = rows_by_id(&start, "djmdContent");
    let entries = rows_by_id(&start, "djmdSongPlaylist");
    for table in [
        "djmdCue",
        "djmdSongHistory",
        "djmdSongTagList",
        "djmdSongMyTag",
    ] {
        let of_track = rows_by_id(&start, table)
            .into_values()
            .filter(|r| r["ContentID"].as_deref() == Some("10000"))
            .count();
        assert!(of_track > 0, "the fixture gives 10000 rows in {table}");
    }

    let map = format!("/library-prefix/music={}", lib.audio.display());
    let d = deleted(delete_tracks(
        &lib.master,
        &ids(&["10000"]),
        &delete_granted(Some(&map)),
    ));
    assert_eq!(d.tracks.len(), 1);
    assert_eq!(d.tracks[0].artwork_path.as_deref(), Some(ARTWORK));
    assert_eq!(
        d.tracks[0].analysis_path.as_deref(),
        Some("/PIONEER/USBANLZ/fix00/ANLZ0000.DAT")
    );
    assert_eq!(d.tracks[0].local_path, audio.to_string_lossy());

    // The target's folder lists as it did: no backup folder (automatic
    // backups are off), no companion file, nothing else left beside it.
    assert_eq!(listing(), ["master.db", "share"]);
    let copy = still_opens(&lib);
    assert_eq!(tables_but(&copy, &changed), others);
    let content_now = rows_by_id(&copy, "djmdContent");
    // No row made or lost in the three tables that change: a tombstone
    // keeps its row.
    assert!(content_now.keys().eq(content.keys()), "djmdContent ids");
    for (id, r) in &content_now {
        if id == "10000" {
            assert_eq!(
                moved(&content[id], r),
                ["rb_local_deleted", "rb_local_usn", "updated_at"]
            );
        } else {
            assert_eq!(r, &content[id], "djmdContent {id}");
        }
    }
    let entries_now = rows_by_id(&copy, "djmdSongPlaylist");
    assert!(
        entries_now.keys().eq(entries.keys()),
        "djmdSongPlaylist ids"
    );
    for (id, r) in &entries_now {
        let want: &[&str] = if r["ContentID"].as_deref() == Some("10000") {
            &["rb_local_deleted", "rb_local_usn", "updated_at"]
        } else if id == "fixture-song-900002-1" {
            // Warm-up's middle entry moves from 2 to 1; the others keep
            // their numbers and their rows.
            &["TrackNo", "rb_local_usn", "updated_at"]
        } else {
            &[]
        };
        assert_eq!(moved(&entries[id], r), want, "djmdSongPlaylist {id}");
    }
    let registry = |copy: &LibraryCopy| -> BTreeMap<String, Row> {
        let tables = copy.tables().unwrap();
        let t = tables.iter().find(|t| t.name == "agentRegistry").unwrap();
        let key = t.columns.iter().position(|c| c == "registry_id").unwrap();
        t.rows
            .iter()
            .map(|r| {
                (
                    r[key].clone().unwrap(),
                    t.columns.iter().cloned().zip(r.iter().cloned()).collect(),
                )
            })
            .collect()
    };
    let (registry_before, registry_now) = (registry(&start), registry(&copy));
    assert!(
        registry_now.keys().eq(registry_before.keys()),
        "agentRegistry ids"
    );
    for (key, r) in &registry_now {
        let want: &[&str] = if key == "localUpdateCount" {
            &["int_1", "updated_at"]
        } else {
            &[]
        };
        assert_eq!(moved(&registry_before[key], r), want, "agentRegistry {key}");
    }
    assert_eq!(
        edit_common::files_under(&lib.share),
        share,
        "the share folder and its files are untouched"
    );
    assert_eq!(fs::read(&audio).unwrap(), b"not really audio");
}

/// An id that is not a live track is passed over and reported, as upstream
/// passes it over; so is one that is not a number in its own decimal
/// spelling. A repeated id is taken once. A second delete of the same ids
/// finds none of them and leaves the copy's bytes as they were.
#[test]
fn ids_not_in_the_collection_are_passed_over_and_reported() {
    let lib = library(&LibrarySpec::default());
    let options = delete_granted(None);
    let given = ids(&["424242", "10003", "", " 10001", "010001", "10003", "x", "0"]);
    let d = deleted(delete_tracks(&lib.master, &given, &options));
    let removed: Vec<&str> = d.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(removed, ["10003"]);
    assert_eq!(d.tracks[0].title, "Afterglow");
    let loose = PlaylistRef {
        id: playlist::LOOSE.into(),
        name: "Loose".into(),
        path: vec!["Loose".into()],
    };
    assert_eq!(d.tracks[0].playlists, [loose]);
    assert_eq!(d.tracks[0].mapped, None);
    assert_eq!(
        d.not_found,
        ids(&["424242", "", " 10001", "010001", "x", "0"])
    );
    assert_eq!(d.rows, 2);
    let copy = still_opens(&lib);
    // `" 10001"` and `"010001"` are not the track 10001: it stays.
    assert_eq!(copy.track("10001").unwrap().summary.title, "Deep Current");
    assert_eq!(copy.info().tracks, 11);

    let before = lib.state();
    let again = deleted(delete_tracks(&lib.master, &given, &options));
    assert_eq!(again.tracks, []);
    assert_eq!(
        again.not_found,
        ids(&["424242", "10003", "", " 10001", "010001", "x", "0"])
    );
    assert_eq!(again.rows, 0);
    assert_eq!(
        lib.state(),
        before,
        "a delete that finds nothing writes nothing"
    );
    let only = deleted(delete_tracks(&lib.master, &ids(&["424242"]), &options));
    assert_eq!((only.tracks.len(), only.rows), (0, 0));
    assert_eq!(lib.state(), before);
}

/// A repeated id is one track: one row and its entries, each once.
#[test]
fn a_repeated_id_is_taken_once() {
    let lib = library(&LibrarySpec::default());
    let d = deleted(delete_tracks(
        &lib.master,
        &ids(&["10000", "10000", "10001", "10000"]),
        &delete_granted(None),
    ));
    let removed: Vec<&str> = d.tracks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(removed, ["10000", "10001"]);
    // Warm-up held them three times.
    assert_eq!(d.rows, 5);
    assert_eq!(d.tracks[0].playlists, [warm_up()]);
    assert_eq!(d.tracks[1].playlists, [warm_up()]);
    let copy = still_opens(&lib);
    assert_eq!(members(&copy, playlist::WARM_UP), Vec::<String>::new());
    assert_eq!(copy.info().tracks, 10);
}

/// No ids: `failed`, `invalid_options`, before the target is looked at;
/// nothing changes.
#[test]
fn no_ids_fails_before_anything_is_looked_at() {
    let lib = library(&LibrarySpec::default());
    let before = lib.state();
    for target in [lib.master.clone(), lib.root.path().join("missing.db")] {
        let f = delete_failed(delete_tracks(&target, &[], &delete_granted(None)));
        assert_eq!(
            f.error.kind,
            ErrorKind::InvalidOptions,
            "{}",
            f.error.message
        );
        assert!(!f.library_changed);
        assert_eq!(f.ids, Vec::<String>::new());
        assert_eq!(f.schema_version, EDIT_SCHEMA_VERSION);
    }
    assert_eq!(lib.state(), before);
}

/// An error from upstream's removal itself (step 7), end to end. An update
/// counter at its maximum makes upstream refuse inside its transaction
/// (`local update counter overflow`, a `WriteRefused`); a missing counter
/// row fails it with another error. Each is `failed`, `internal`, with
/// `library_changed: true`. Upstream's transaction rolled back, so the
/// tables are as they were: `true` is the conservative answer (the SDK
/// cannot tell where inside the transaction upstream stopped), not a claim
/// that something was written.
#[test]
fn an_error_from_upstreams_removal_says_the_library_may_have_changed() {
    let cases = [
        (
            "UPDATE agentRegistry SET int_1 = 9223372036854775807 \
             WHERE registry_id = 'localUpdateCount';",
            "removing the tracks: upstream refused: local update counter overflow",
        ),
        (
            "DELETE FROM agentRegistry WHERE registry_id = 'localUpdateCount';",
            "removing the tracks: ",
        ),
    ];
    for (setup, says) in cases {
        let lib = library(&LibrarySpec::default());
        raw_sql(&lib, setup);
        let before = tables_but(&lib.copy(), &[]);
        let f = delete_failed(delete_tracks(
            &lib.master,
            &ids(&["10000"]),
            &delete_granted(None),
        ));
        assert_eq!(f.error.kind, ErrorKind::Internal, "{}", f.error.message);
        assert!(f.library_changed, "{setup}");
        assert!(f.error.message.contains(says), "{}", f.error.message);
        if !says.contains("upstream refused") {
            assert!(
                !f.error.message.contains("upstream refused"),
                "not a WriteRefused: {}",
                f.error.message
            );
        }
        assert_eq!(f.ids, ids(&["10000"]));
        assert_eq!(f.schema_version, EDIT_SCHEMA_VERSION);
        // Rolled back: no companion file left, every table as it was.
        let mut names: Vec<String> = fs::read_dir(lib.folder())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["master.db", "share"]);
        let copy = still_opens(&lib);
        assert_eq!(tables_but(&copy, &[]), before, "{setup}");
        assert_eq!(copy.track("10000").unwrap().summary.title, "Sunrise Groove");
    }
}

/// The target guards, as for an add and an edit: a library in use (each
/// sidecar file of the database, any size), two hard links, a link, a
/// folder, nothing there. Each refused before anything is written.
#[test]
fn the_target_guards_and_a_library_in_use() {
    let lib = library(&LibrarySpec::default());
    let options = delete_granted(None);
    let folder = lib.folder();
    let before = lib.state();
    let given = ids(&["10000", "424242"]);
    // Ids that are not numbers would be passed over without opening the
    // writer: the guard still comes first.
    let unaddressable = ids(&["x", " 1"]);
    for name in [
        "master.db-wal",
        "master.db-shm",
        "master.db-journal",
        "MASTER.db-journal",
    ] {
        for bytes in [&b""[..], b"not empty"] {
            fs::write(folder.join(name), bytes).unwrap();
            for list in [&given, &unaddressable] {
                let r = delete_refused(delete_tracks(&lib.master, list, &options));
                assert_eq!(
                    r.reason,
                    DeleteRefusalReason::NotAtRest,
                    "{name} {list:?}: {}",
                    r.message
                );
                assert!(r.message.contains(name), "{}", r.message);
                assert_eq!(&r.ids, list);
                assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
            }
            fs::remove_file(folder.join(name)).unwrap();
            assert_eq!(lib.state(), before, "{name}");
        }
    }

    let link = lib.root.path().join("hard.db");
    fs::hard_link(&lib.master, &link).unwrap();
    let r = delete_refused(delete_tracks(&lib.master, &given, &options));
    assert_eq!(r.reason, DeleteRefusalReason::TargetUnsafe, "{}", r.message);
    assert!(r.message.contains("2 hard links"), "{}", r.message);
    fs::remove_file(&link).unwrap();

    let elsewhere = lib.root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let linked = elsewhere.join("master.db");
    std::os::unix::fs::symlink(&lib.master, &linked).unwrap();
    for target in [linked, elsewhere.clone(), elsewhere.join("none.db")] {
        let r = delete_refused(delete_tracks(&target, &given, &options));
        assert_eq!(r.reason, DeleteRefusalReason::TargetUnsafe, "{}", r.message);
    }
    assert_eq!(lib.state(), before, "the library is untouched");
}

/// A live track whose id is not a number cannot be read back through the
/// library reads, so it is passed over before upstream's writer opens the
/// copy: it stays, and the copy's bytes are as they were.
#[test]
fn an_id_that_is_not_a_number_is_passed_over_before_the_writer() {
    let lib = library(&LibrarySpec::default());
    raw_sql(
        &lib,
        "UPDATE djmdContent SET ID = 'x-1' WHERE ID = '10011';",
    );
    let before = lib.state();
    let d = deleted(delete_tracks(
        &lib.master,
        &ids(&["x-1"]),
        &delete_granted(None),
    ));
    assert_eq!((d.tracks.len(), d.rows), (0, 0));
    assert_eq!(d.not_found, ids(&["x-1"]));
    assert_eq!(lib.state(), before, "the copy's bytes are as they were");
    let row = &rows_by_id(&lib.copy(), "djmdContent")["x-1"];
    assert_eq!(row["rb_local_deleted"].as_deref(), Some("0"));
}

/// A delete writes no share folder, so it needs none, and makes none.
#[test]
fn no_share_folder_is_needed_or_made() {
    let lib = library(&LibrarySpec::default());
    fs::remove_dir_all(&lib.share).unwrap();
    let d = deleted(delete_tracks(
        &lib.master,
        &ids(&["10003"]),
        &delete_granted(None),
    ));
    assert_eq!(d.tracks.len(), 1);
    assert!(!lib.share.exists());
    still_opens(&lib);
}

/// The map only reports the local path: mapped, not matched, or no map
/// (`mapped` absent from the JSON).
#[test]
fn a_map_reports_the_local_path_and_the_json() {
    let lib = library(&LibrarySpec::default());
    let d = deleted(delete_tracks(
        &lib.master,
        &ids(&["10001"]),
        &delete_granted(Some("/elsewhere=/local")),
    ));
    assert_eq!(d.tracks[0].local_path, d.tracks[0].stored_path);
    assert_eq!(d.tracks[0].mapped, Some(false));
    still_opens(&lib);

    // The local path as the library reads give it (a Windows path, read
    // with `/`).
    let local = lib.copy().track("10011").unwrap().summary.local_path;
    assert_eq!(local, "C:/Music/Juliet/windows-track.wav");
    let json = serde_json::to_value(delete_tracks(
        &lib.master,
        &ids(&["10011", "424242"]),
        &delete_granted(None),
    ))
    .unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "status": "deleted",
            "schema_version": 1,
            "tracks": [{
                "id": "10011",
                "title": "Windows Track",
                "stored_path": "C:\\Music\\Juliet\\windows-track.wav",
                "local_path": local,
                "analysis_path": "/PIONEER/USBANLZ/fix11/ANLZ0000.DAT",
                "artwork_path": null,
                "playlists": [],
            }],
            "not_found": ["424242"],
            "rows": 1,
            "overridden_checks": null,
        })
    );
    still_opens(&lib);
}

/// Every track can go: the collection is empty, every playlist with it,
/// and the library still opens.
#[test]
fn every_track_can_go() {
    let lib = library(&LibrarySpec::default());
    let all: Vec<String> = LibrarySpec::default()
        .tracks
        .iter()
        .map(|t| t.id.clone())
        .collect();
    let d = deleted(delete_tracks(&lib.master, &all, &delete_granted(None)));
    assert_eq!(d.tracks.len(), 12);
    // Twelve tracks and the nine entries of Warm-up, Peak and Loose.
    assert_eq!(d.rows, 21);
    let copy = still_opens(&lib);
    assert_eq!(copy.info().tracks, 0);
    for node in copy.playlists(true) {
        assert_eq!(node.track_count, 0, "{}", node.name);
    }
    assert!(rows_by_id(&copy, "djmdSongPlaylist")
        .values()
        .all(|r| r["rb_local_deleted"].as_deref() == Some("1")));
}

/// Only the database's own sidecar files count: rekordbox's other library
/// files and another database's sidecar files beside the copy refuse
/// nothing. The delete goes ahead, reads back (its listing narrowed the
/// same way) and leaves them as they were.
#[test]
fn rekordbox_files_and_other_sidecar_files_do_not_refuse() {
    let lib = library(&LibrarySpec::default());
    let folder = lib.folder();
    let others = [
        "other.db-WAL",
        "networkAnalyze6.db-journal",
        "masterPlaylists6.xml",
        "automixPlaylist6.xml",
        "networkAnalyze6.db",
        "networkRecommend.db",
        "master.backup.db",
        "master.backup2.db",
    ];
    for name in others {
        fs::write(folder.join(name), name.as_bytes()).unwrap();
    }
    let d = deleted(delete_tracks(
        &lib.master,
        &ids(&["10000"]),
        &delete_granted(None),
    ));
    assert_eq!(d.tracks.len(), 1);
    assert_eq!(d.overridden_checks, None);
    assert!(matches!(
        lib.copy().track("10000"),
        Err(LibraryError::UnknownTrack(_))
    ));
    for name in others {
        assert_eq!(
            fs::read(folder.join(name)).unwrap(),
            name.as_bytes(),
            "{name}"
        );
    }
}
