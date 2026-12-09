//! The cue reads on fixture libraries (`testing::fixture_library`), each in
//! its own temp folder: a track's cue list (`LibraryCopy::cues`) and the cue
//! check (`LibraryCopy::check_cue_change`), every rule on both sides of its
//! limit. The default fixture's cues: track 10000 has hot cues A (9001), B
//! (9002) and D (9003) and a memory cue (9004); track 10001 a memory loop
//! (9005) and the Active Loop (9006); track 10002 hot cue A (9007). Other
//! rows come through `testing::fixture_sql`. Needs the feature `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rbx_sdk::testing::{fixture_library, fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::{
    BeatLoop, CueChange, CueCheck, CueInfo, CueInfoKind, CueOp, CuePad, CueRefusalReason,
    LibraryCopy, LibraryError, LibraryOptions, PadShift, LIBRARY_SCHEMA_VERSION,
};
use serde_json::Value;

const STAMP: &str = "'2026-01-01 00:00:00.000 +00:00'";

fn options() -> LibraryOptions {
    LibraryOptions {
        passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
        ..LibraryOptions::default()
    }
}

/// The default fixture with `sql` run on it, and its `master.db`.
fn fixture(sql: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let master = fixture_library(dir.path(), &LibrarySpec::default()).unwrap();
    if !sql.is_empty() {
        fixture_sql(&master, sql).unwrap();
    }
    (dir, master)
}

fn open(master: &Path) -> LibraryCopy {
    LibraryCopy::open(master, &options()).unwrap()
}

/// The default fixture with `sql` run on it, opened.
fn copy(sql: &str) -> (tempfile::TempDir, LibraryCopy) {
    let (dir, master) = fixture(sql);
    let copy = open(&master);
    (dir, copy)
}

/// One `djmdCue` row's statement: `kind`, `in_ms` and `out_ms` are SQL
/// literals, so a test can store them oddly.
struct Row<'a> {
    id: &'a str,
    track: &'a str,
    kind: &'a str,
    in_ms: &'a str,
    out_ms: &'a str,
    deleted: u8,
}

impl Row<'_> {
    fn sql(&self) -> String {
        format!(
            "INSERT INTO djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, ColorTableIndex, \
             ActiveLoop, Comment, BeatLoopSize, rb_local_deleted, created_at, updated_at) VALUES \
             ('{}', '{}', {}, {}, {}, -1, 0, 0, '', 0, {}, {STAMP}, {STAMP});\n",
            self.id, self.track, self.in_ms, self.out_ms, self.kind, self.deleted
        )
    }
}

/// A live row.
fn row<'a>(id: &'a str, track: &'a str, kind: &'a str, in_ms: &'a str, out_ms: &'a str) -> String {
    Row {
        id,
        track,
        kind,
        in_ms,
        out_ms,
        deleted: 0,
    }
    .sql()
}

fn check(copy: &LibraryCopy, change: &CueChange) -> CueCheck {
    copy.check_cue_change(change).unwrap()
}

/// The refusal's reason and message; a panic for any other answer.
fn refused(copy: &LibraryCopy, change: &CueChange) -> (CueRefusalReason, String) {
    match check(copy, change) {
        CueCheck::WouldRefuse { reason, message } => (reason, message),
        other => panic!("{change:?} not refused: {other:?}"),
    }
}

fn refuses(copy: &LibraryCopy, change: &CueChange, reason: CueRefusalReason, says: &str) {
    let (found, message) = refused(copy, change);
    assert_eq!(found, reason, "{change:?}: {message}");
    assert!(message.contains(says), "{change:?}: {message}");
}

fn add(track: &str, pad: CuePad, position_ms: u32) -> CueChange {
    CueChange::Add {
        track: track.into(),
        pad,
        position_ms,
    }
}

fn add_loop(
    track: &str,
    pad: CuePad,
    in_ms: u32,
    out_ms: u32,
    beats: Option<(u16, u16)>,
) -> CueChange {
    CueChange::AddLoop {
        track: track.into(),
        pad,
        in_ms,
        out_ms,
        beats: beats.map(|(numerator, denominator)| BeatLoop {
            numerator,
            denominator,
        }),
    }
}

/// What an add the check lets through says.
fn would_add(op: CueOp, track: &str) -> CueCheck {
    CueCheck::WouldWrite {
        op,
        track: track.into(),
        cue: None,
        shifted: vec![],
        active_loop_cleared: None,
        written_again: false,
    }
}

/// What an edit by cue the check lets through says, with no shift and no
/// Active Loop cleared.
fn would_edit(op: CueOp, track: &str, cue: &str, written_again: bool) -> CueCheck {
    CueCheck::WouldWrite {
        op,
        track: track.into(),
        cue: Some(cue.into()),
        shifted: vec![],
        active_loop_cleared: None,
        written_again,
    }
}

fn matches(cue: &str) -> CueCheck {
    CueCheck::Matches { cue: cue.into() }
}

fn hot(letter: char) -> CuePad {
    CuePad::Hot(letter)
}

fn cue_info(id: &str, kind: CueInfoKind, pad: Option<char>, position_ms: u32) -> CueInfo {
    CueInfo {
        schema_version: LIBRARY_SCHEMA_VERSION,
        id: id.into(),
        kind,
        pad,
        position_ms,
        end_ms: None,
        active_loop: false,
        beats: None,
        color: None,
        color_name: None,
        color_rgb: None,
        comment: String::new(),
    }
}

// ------------------------------------------------------------------ list

/// The default fixture's cues, in the index's order (by position, then by
/// kind): every field. Its cue points store `OutMsec` -1 and its memory
/// cues `Color` -1, both read as none, as upstream's index reads them.
#[test]
fn the_list_is_the_index_in_its_order() {
    let (_dir, copy) = copy("");
    assert_eq!(
        copy.cues("10000").unwrap(),
        [
            cue_info("9004", CueInfoKind::Memory, None, 500),
            cue_info("9001", CueInfoKind::Hot, Some('A'), 1000),
            cue_info("9002", CueInfoKind::Hot, Some('B'), 2000),
            cue_info("9003", CueInfoKind::Hot, Some('D'), 4000),
        ]
    );
    assert_eq!(
        copy.cues("10001").unwrap(),
        [
            CueInfo {
                end_ms: Some(16_000),
                ..cue_info("9005", CueInfoKind::Memory, None, 8000)
            },
            CueInfo {
                end_ms: Some(48_000),
                active_loop: true,
                ..cue_info("9006", CueInfoKind::Memory, None, 32_000)
            },
        ]
    );
    assert_eq!(copy.cues("10003").unwrap(), []);
    // The counts stay in the details, and agree.
    let details = copy.track("10000").unwrap().cues;
    assert_eq!(details.hot_letters, "ABD");
    assert_eq!(details.memory_cues, 1);
    for unknown in ["99999", "010000", "", "x"] {
        assert!(
            matches!(copy.cues(unknown), Err(LibraryError::UnknownTrack(ref id)) if id == unknown),
            "{unknown}"
        );
    }
}

/// Colours of both kinds, comments, beat lengths, and rows stored oddly:
/// a deleted row is not listed, a real `Kind` reads truncated, an id the
/// index cannot read is listed with none, a `Kind` that names no pad is a
/// hot cue with no pad, a NULL memory `Color` is none.
#[test]
fn the_list_carries_colours_comments_beats_and_odd_rows() {
    let mut sql = String::from(
        "UPDATE djmdCue SET Color = 3, Comment = 'Intro' WHERE ID = '9004';\n\
         UPDATE djmdCue SET ColorTableIndex = 22, Comment = 'Drop' WHERE ID = '9001';\n\
         UPDATE djmdCue SET ColorTableIndex = 21 WHERE ID = '9002';\n\
         UPDATE djmdCue SET ColorTableIndex = 70 WHERE ID = '9003';\n\
         UPDATE djmdCue SET BeatLoopSize = 262145, Color = 7 WHERE ID = '9005';\n\
         UPDATE djmdCue SET BeatLoopSize = 65538, Color = 9 WHERE ID = '9006';\n",
    );
    sql += &Row {
        id: "9100",
        track: "10000",
        kind: "0",
        in_ms: "100",
        out_ms: "-1",
        deleted: 1,
    }
    .sql();
    sql += &row("9101", "10002", "1.75", "6000", "-1");
    sql += &row("abc", "10002", "0", "7000", "NULL");
    sql += &row("9102", "10002", "99", "8000", "NULL");
    sql += &row("9103", "10002", "0", "9000", "-1");
    sql += "UPDATE djmdCue SET Color = NULL WHERE ID = '9103';\n";
    let (_dir, copy) = copy(&sql);
    let drawn = |index: u8| {
        rbl_anlz::cue_colour_drawn(index).map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
    };
    assert_eq!(
        copy.cues("10000").unwrap(),
        [
            CueInfo {
                color: Some(3),
                color_name: Some("Yellow".into()),
                comment: "Intro".into(),
                ..cue_info("9004", CueInfoKind::Memory, None, 500)
            },
            CueInfo {
                color: Some(22),
                color_name: Some("Color 10".into()),
                color_rgb: Some("#28E214".into()),
                comment: "Drop".into(),
                ..cue_info("9001", CueInfoKind::Hot, Some('A'), 1000)
            },
            // Painted, but not in the picker: no label.
            CueInfo {
                color: Some(21),
                color_rgb: drawn(21),
                ..cue_info("9002", CueInfoKind::Hot, Some('B'), 2000)
            },
            // Neither painted nor in the picker.
            CueInfo {
                color: Some(70),
                ..cue_info("9003", CueInfoKind::Hot, Some('D'), 4000)
            },
        ]
    );
    assert!(drawn(21).is_some());
    assert_eq!(drawn(70), None);
    assert_eq!(
        copy.cues("10001").unwrap(),
        [
            CueInfo {
                end_ms: Some(16_000),
                beats: Some("4".into()),
                color: Some(7),
                color_name: Some("Purple".into()),
                ..cue_info("9005", CueInfoKind::Memory, None, 8000)
            },
            // A memory `Color` past 7 is none.
            CueInfo {
                end_ms: Some(48_000),
                active_loop: true,
                beats: Some("1/2".into()),
                ..cue_info("9006", CueInfoKind::Memory, None, 32_000)
            },
        ]
    );
    assert_eq!(
        copy.cues("10002").unwrap(),
        [
            cue_info("9007", CueInfoKind::Hot, Some('A'), 100),
            cue_info("9101", CueInfoKind::Hot, Some('A'), 6000),
            cue_info("", CueInfoKind::Memory, None, 7000),
            cue_info("9102", CueInfoKind::Hot, None, 8000),
            cue_info("9103", CueInfoKind::Memory, None, 9000),
        ]
    );
}

/// The memory colours' names and the picker's labels, each of them.
#[test]
fn every_colour_has_its_name() {
    let names = [
        "Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple",
    ];
    let picker = [49, 56, 60, 62, 1, 3, 9, 15, 18, 22, 26, 30, 32, 38, 41, 46];
    let mut sql = String::new();
    for (n, _) in names.iter().enumerate() {
        let id = format!("{}", 9200 + n);
        sql += &row(&id, "10003", "0", &format!("{}", 1000 * n), "-1");
        writeln!(sql, "UPDATE djmdCue SET Color = {n} WHERE ID = '{id}';").unwrap();
    }
    for (n, index) in picker.iter().enumerate() {
        let id = format!("{}", 9300 + n);
        let kind = [1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17][n];
        sql += &row(
            &id,
            "10004",
            &kind.to_string(),
            &format!("{}", 1000 * n),
            "-1",
        );
        writeln!(
            sql,
            "UPDATE djmdCue SET ColorTableIndex = {index} WHERE ID = '{id}';"
        )
        .unwrap();
    }
    let (_dir, copy) = copy(&sql);
    let memory = copy.cues("10003").unwrap();
    for (n, cue) in memory.iter().enumerate() {
        assert_eq!(cue.color, Some(u8::try_from(n).unwrap()));
        assert_eq!(cue.color_name.as_deref(), Some(names[n]));
        assert_eq!(cue.color_rgb, None);
    }
    let hot = copy.cues("10004").unwrap();
    assert_eq!(hot.len(), 16);
    for (n, cue) in hot.iter().enumerate() {
        assert_eq!(cue.pad, Some(char::from(b'A' + u8::try_from(n).unwrap())));
        assert_eq!(cue.color, Some(picker[n]));
        assert_eq!(cue.color_name, Some(format!("Color {}", n + 1)));
        assert!(cue.color_rgb.as_ref().unwrap().starts_with('#'));
    }
}

/// The picker's colours, public: the sixteen `ColorTableIndex` values of
/// upstream's app's picker in its order (`CueColorMenu.tsx:10`), each with
/// the label and the painted colour a hot cue of that colour reads with,
/// and the sixteen a hot cue's colour check takes.
#[test]
fn the_picker_is_public_and_the_reads_agree() {
    let picker = [49, 56, 60, 62, 1, 3, 9, 15, 18, 22, 26, 30, 32, 38, 41, 46];
    let colors = rbx_sdk::hot_cue_colors();
    assert_eq!(
        colors.iter().map(|c| c.color).collect::<Vec<_>>(),
        picker,
        "the picker's values, in its order"
    );
    let mut sql = String::new();
    for (n, color) in colors.iter().enumerate() {
        assert_eq!(color.color_name, format!("Color {}", n + 1));
        let kind = [1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17][n];
        let id = format!("{}", 9300 + n);
        sql += &row(
            &id,
            "10004",
            &kind.to_string(),
            &format!("{}", 1000 * n),
            "-1",
        );
        writeln!(
            sql,
            "UPDATE djmdCue SET ColorTableIndex = {} WHERE ID = '{id}';",
            color.color
        )
        .unwrap();
    }
    let (_dir, copy) = copy(&sql);
    let hot = copy.cues("10004").unwrap();
    for (cue, color) in hot.iter().zip(&colors) {
        assert_eq!(cue.color, Some(color.color));
        assert_eq!(cue.color_name.as_ref(), Some(&color.color_name));
        assert_eq!(cue.color_rgb, color.color_rgb);
        assert!(color.color_rgb.as_ref().unwrap().starts_with('#'));
        let change = CueChange::Color {
            cue: cue.id.clone(),
            color: Some(color.color),
        };
        assert!(
            matches!(check(&copy, &change), CueCheck::WouldWrite { .. }),
            "{change:?}"
        );
    }
    let value = serde_json::to_value(&colors[9]).unwrap();
    assert_eq!(
        value,
        serde_json::json!({ "color": 22, "color_name": "Color 10", "color_rgb": "#28E214" })
    );
}

/// One cue by its id, with its track: the cue as the track's list gives it.
/// `None` for an id no cue the reads list has: one the index cannot address
/// (not a decimal from 1 below 2^32 in its own spelling, `0`), no row, a
/// deleted row, a cue of a track that is not live, a cue whose track's id
/// the reads cannot address.
#[test]
fn one_cue_by_its_id_with_its_track() {
    let mut sql = String::from(
        "UPDATE djmdCue SET rb_local_deleted = 1 WHERE ID = '9002';\n\
         UPDATE djmdContent SET rb_local_deleted = 1 WHERE ID = '10002';\n\
         UPDATE djmdCue SET BeatLoopSize = 262145, Comment = 'Loop' WHERE ID = '9005';\n",
    );
    sql += &row("9100", "010003", "1", "1000", "-1");
    sql += &row("x9101", "10003", "0", "2000", "-1");
    sql += &row("4294967296", "10003", "0", "3000", "-1");
    let (_dir, copy) = copy(&sql);
    for (cue, track) in [
        ("9001", "10000"),
        ("9004", "10000"),
        ("9005", "10001"),
        ("9006", "10001"),
    ] {
        let listed = copy
            .cues(track)
            .unwrap()
            .into_iter()
            .find(|c| c.id == cue)
            .unwrap();
        assert_eq!(
            copy.cue(cue).unwrap(),
            Some((track.to_string(), listed)),
            "{cue}"
        );
    }
    let (_, loop_cue) = copy.cue("9005").unwrap().unwrap();
    assert_eq!(
        (
            loop_cue.end_ms,
            loop_cue.beats.as_deref(),
            loop_cue.comment.as_str()
        ),
        (Some(16_000), Some("4"), "Loop")
    );
    for cue in [
        "",
        "0",
        "09001",
        "+9001",
        "9001 ",
        "x9101",
        "4294967296",
        "-1",
        "424242",
        "9002",
        "9007",
        "9100",
    ] {
        assert_eq!(copy.cue(cue).unwrap(), None, "{cue:?}");
    }
    // What the edit says of the same ids: not found.
    for cue in ["0", "4294967296", "9002", "9007", "9100"] {
        refuses(
            &copy,
            &CueChange::Delete { cue: cue.into() },
            CueRefusalReason::NotFound,
            "",
        );
    }
}

// ------------------------------------------------------------- the ids

/// The ids before the library: a track id in its own decimal spelling, a
/// cue id from 1 below 2^32 in its own; each side of each limit.
#[test]
fn ids_the_reads_cannot_address_are_not_found() {
    let (_dir, copy) = copy("");
    for track in ["", "x", "010000", "+10000", "10000 ", "-1"] {
        refuses(
            &copy,
            &add(track, CuePad::Memory, 0),
            CueRefusalReason::NotFound,
            "is not a number in its own decimal spelling",
        );
    }
    // A spelling that is a number, but no live track.
    refuses(
        &copy,
        &add("99999", CuePad::Memory, 0),
        CueRefusalReason::NotFound,
        "no live track 99999",
    );
    let unreadable = "is not one the library reads give";
    for cue in ["", "0", "09001", "4294967296", "x", "-1", "9001.0"] {
        refuses(
            &copy,
            &CueChange::Delete { cue: cue.into() },
            CueRefusalReason::NotFound,
            unreadable,
        );
    }
    for cue in ["1", "4294967295", "4711"] {
        refuses(
            &copy,
            &CueChange::Delete { cue: cue.into() },
            CueRefusalReason::NotFound,
            &format!("no cue {cue}: no live cue has that id"),
        );
    }
    // The track's id is checked before the pad.
    refuses(
        &copy,
        &add("x", hot('Q'), 0),
        CueRefusalReason::NotFound,
        "own decimal spelling",
    );
}

/// An add to a track whose `UUID` is NULL or not text: upstream's
/// `add_cue` reads it as text and refuses `no track`, so the check says
/// `not_found` too. An edit by cue of such a track reads no `UUID`.
#[test]
fn an_add_needs_the_tracks_uuid_as_text() {
    let (_dir, copy) = copy(
        "UPDATE djmdContent SET UUID = NULL WHERE ID = '10000';\n\
         UPDATE djmdContent SET UUID = 42 WHERE ID = '10001';\n\
         UPDATE djmdContent SET UUID = x'00' WHERE ID = '10002';\n",
    );
    for track in ["10000", "10002"] {
        for change in [
            add(track, CuePad::Memory, 99_000),
            add_loop(track, hot('P'), 0, 10, None),
        ] {
            refuses(
                &copy,
                &change,
                CueRefusalReason::NotFound,
                &format!("track {track}'s UUID is not stored as text"),
            );
        }
    }
    // The column's text affinity stores the number 42 as text: taken.
    for track in ["10001", "10003"] {
        assert_eq!(
            check(&copy, &add(track, CuePad::Memory, 99_000)),
            would_add(CueOp::Add, track)
        );
    }
    assert_eq!(
        check(&copy, &CueChange::Delete { cue: "9001".into() }),
        would_edit(CueOp::Delete, "10000", "9001", false)
    );
}

/// A deleted cue, a cue of a deleted track, a cue whose track is gone, and
/// a deleted track's add: `not_found`, for every edit by cue.
#[test]
fn a_cue_or_track_that_is_not_live_is_not_found() {
    let mut sql = String::from(
        "UPDATE djmdCue SET rb_local_deleted = 1 WHERE ID = '9001';\n\
         UPDATE djmdContent SET rb_local_deleted = 1 WHERE ID = '10002';\n",
    );
    sql += &row("9100", "77777", "1", "100", "-1");
    let (_dir, copy) = copy(&sql);
    let edits = |cue: &str| {
        let cue = cue.to_string();
        [
            CueChange::Pad {
                cue: cue.clone(),
                pad: 'C',
            },
            CueChange::Color {
                cue: cue.clone(),
                color: None,
            },
            CueChange::Comment {
                cue: cue.clone(),
                comment: String::new(),
            },
            CueChange::ActiveLoop {
                cue: cue.clone(),
                on: true,
            },
            CueChange::Delete { cue },
        ]
    };
    for edit in edits("9001") {
        refuses(&copy, &edit, CueRefusalReason::NotFound, "no cue 9001");
    }
    for (cue, track) in [("9007", "10002"), ("9100", "77777")] {
        for edit in edits(cue) {
            refuses(
                &copy,
                &edit,
                CueRefusalReason::NotFound,
                &format!("cue {cue} belongs to track {track}, which is not a live track"),
            );
        }
    }
    for change in [
        add("10002", hot('B'), 0),
        add_loop("10002", CuePad::Memory, 0, 10, None),
    ] {
        refuses(
            &copy,
            &change,
            CueRefusalReason::NotFound,
            "no live track 10002",
        );
    }
}

// ----------------------------------------------------------------- adds

/// A hot cue on each pad the fixture leaves free, in any case, and a
/// letter past `P`; a memory cue; a loop of each.
#[test]
fn an_add_to_a_free_pad_or_the_memory_list_would_write() {
    let (_dir, copy) = copy("");
    for letter in ['C', 'c', 'E', 'P', 'p'] {
        assert_eq!(
            check(&copy, &add("10000", hot(letter), 3000)),
            would_add(CueOp::Add, "10000"),
            "{letter}"
        );
        assert_eq!(
            check(&copy, &add_loop("10000", hot(letter), 3000, 3500, None)),
            would_add(CueOp::AddLoop, "10000"),
            "{letter}"
        );
    }
    for letter in ['Q', 'q', 'Z', '1', '@', 'é', ' '] {
        for change in [
            add("10000", hot(letter), 3000),
            add_loop("10000", hot(letter), 3000, 3500, None),
        ] {
            refuses(
                &copy,
                &change,
                CueRefusalReason::InvalidValue,
                "is not a hot cue pad",
            );
        }
    }
    assert_eq!(
        check(&copy, &add("10003", CuePad::Memory, 0)),
        would_add(CueOp::Add, "10003")
    );
}

/// A pad that holds a live hot cue is taken, for a cue and for a loop, in
/// any case (upstream's app: "Hot Cue A has been set since"); a pad whose
/// cue was deleted is free again; a `Kind` stored as a real takes the pad
/// the index shows (`cue_hot_slots_tests.rs`).
#[test]
fn a_taken_pad_is_refused_for_a_cue_and_a_loop() {
    let mut sql = String::from("UPDATE djmdCue SET rb_local_deleted = 1 WHERE ID = '9002';\n");
    sql += &row("9100", "10003", "1.75", "100", "-1");
    let (_dir, copy) = copy(&sql);
    for (track, letter, cue) in [
        ("10000", 'A', "9001"),
        ("10000", 'a', "9001"),
        ("10000", 'D', "9003"),
        ("10002", 'A', "9007"),
        ("10003", 'A', "9100"),
    ] {
        let upper = letter.to_ascii_uppercase();
        for change in [
            add(track, hot(letter), 50_000),
            add_loop(track, hot(letter), 50_000, 51_000, Some((4, 1))),
        ] {
            refuses(
                &copy,
                &change,
                CueRefusalReason::PadTaken,
                &format!("hot cue {upper} is set (cue {cue})"),
            );
        }
    }
    // B's cue is deleted: the pad takes a new one.
    assert_eq!(
        check(&copy, &add("10000", hot('B'), 50_000)),
        would_add(CueOp::Add, "10000")
    );
}

/// Two cues already on one pad (a library the app never makes): both
/// named.
#[test]
fn a_pad_held_twice_names_both_cues() {
    let (_dir, copy) = copy(&row("9100", "10000", "1", "100", "-1"));
    refuses(
        &copy,
        &add("10000", hot('A'), 50_000),
        CueRefusalReason::PadTaken,
        "hot cue A is set (cue 9001, cue 9100)",
    );
}

/// A position up to the track's `Length` and one second is taken, one
/// millisecond more is not, for a cue and for a loop's start; a loop's end
/// has no bound (the app's deck does not clamp it); a track whose length
/// is 0 has no bound.
#[test]
fn a_position_past_the_end_is_refused() {
    // 10000 is 240 s long; 10003 is made 0.
    let (_dir, copy) = copy("UPDATE djmdContent SET Length = 0 WHERE ID = '10003';\n");
    for pad in [CuePad::Memory, hot('C')] {
        let op = |change: &CueChange| check(&copy, change);
        assert_eq!(
            op(&add("10000", pad, 241_000)),
            would_add(CueOp::Add, "10000")
        );
        refuses(
            &copy,
            &add("10000", pad, 241_001),
            CueRefusalReason::InvalidValue,
            "241001 ms is past the end of track 10000 (240 s long; up to 241000 ms",
        );
        // A loop's start only: the app does not clamp its end.
        for out_ms in [241_000, 241_001, u32::MAX] {
            assert_eq!(
                op(&add_loop("10000", pad, 240_000, out_ms, None)),
                would_add(CueOp::AddLoop, "10000")
            );
        }
        assert_eq!(
            op(&add_loop("10000", pad, 241_000, 242_000, None)),
            would_add(CueOp::AddLoop, "10000")
        );
        refuses(
            &copy,
            &add_loop("10000", pad, 241_001, 242_000, None),
            CueRefusalReason::InvalidValue,
            "241001 ms is past the end",
        );
        assert_eq!(
            op(&add("10003", pad, u32::MAX)),
            would_add(CueOp::Add, "10003")
        );
        assert_eq!(
            op(&add_loop("10003", pad, 0, u32::MAX, None)),
            would_add(CueOp::AddLoop, "10003")
        );
    }
}

/// A loop ends after it starts; its beats are `(n, 1)` or `(1, n)` only
/// (upstream's app's `beat_fraction`); none is fine.
#[test]
fn a_loop_ends_after_it_starts_and_its_beats_are_n_or_1_over_n() {
    let (_dir, copy) = copy("");
    for beats in [
        None,
        Some((4, 1)),
        Some((1, 1)),
        Some((512, 1)),
        Some((65_535, 1)),
        Some((1, 2)),
        Some((1, 64)),
        Some((1, 65_535)),
    ] {
        for pad in [CuePad::Memory, hot('C')] {
            assert_eq!(
                check(&copy, &add_loop("10003", pad, 30_000, 32_000, beats)),
                would_add(CueOp::AddLoop, "10003"),
                "{beats:?}"
            );
        }
    }
    // 1/49 does not come back whole from the app's arithmetic.
    for (numerator, denominator) in [
        (3, 2),
        (2, 2),
        (0, 1),
        (1, 0),
        (0, 0),
        (2, 4),
        (4, 3),
        (1, 49),
    ] {
        refuses(
            &copy,
            &add_loop(
                "10003",
                CuePad::Memory,
                30_000,
                32_000,
                Some((numerator, denominator)),
            ),
            CueRefusalReason::InvalidValue,
            &format!("{numerator}/{denominator} is not a beat loop length"),
        );
    }
    assert_eq!(
        check(
            &copy,
            &add_loop("10003", CuePad::Memory, 30_000, 30_001, None)
        ),
        would_add(CueOp::AddLoop, "10003")
    );
    for (in_ms, out_ms) in [(30_000, 30_000), (30_000, 29_999), (1, 0)] {
        refuses(
            &copy,
            &add_loop("10003", hot('C'), in_ms, out_ms, None),
            CueRefusalReason::InvalidValue,
            "a loop has to end after it starts",
        );
    }
}

/// Upstream's app's 20 ms cases (`cues.rs:600`): a point and a loop that
/// share a start are two entries; a point matches a point within 20 ms
/// either way, 21 ms does not; a loop matches a loop whose start and end
/// are each within 20 ms; the Active Loop is matched; the nearest wins, a
/// tie by id; a hot cue at the time is no memory entry.
#[test]
fn a_memory_add_within_20_ms_is_that_entry() {
    let mut sql = String::new();
    sql += &row("7001", "10003", "0", "30000", "32000");
    sql += &row("7002", "10003", "0", "30000", "-1");
    sql += &row("7010", "10003", "0", "40010", "-1");
    sql += &row("7011", "10003", "0", "39990", "-1");
    sql += &row("7020", "10003", "1", "50000", "-1");
    sql += &row("7021", "10003", "2", "60000", "61000");
    sql += &row("7030", "10004", "4", "30000", "32000");
    let (_dir, copy) = copy(&sql);
    let point = |at| check(&copy, &add("10003", CuePad::Memory, at));
    let looped = |from, to| {
        check(
            &copy,
            &add_loop("10003", CuePad::Memory, from, to, Some((4, 1))),
        )
    };
    let new_point = would_add(CueOp::Add, "10003");
    let new_loop = would_add(CueOp::AddLoop, "10003");
    assert_eq!(point(30_000), matches("7002"));
    assert_eq!(point(30_020), matches("7002"));
    assert_eq!(point(29_980), matches("7002"));
    assert_eq!(point(30_021), new_point);
    assert_eq!(point(29_979), new_point);
    assert_eq!(looped(30_000, 32_000), matches("7001"));
    assert_eq!(looped(30_020, 32_020), matches("7001"));
    assert_eq!(looped(29_980, 31_980), matches("7001"));
    assert_eq!(looped(30_021, 32_021), new_loop);
    assert_eq!(looped(30_000, 32_021), new_loop);
    assert_eq!(looped(30_021, 32_000), new_loop);
    // The nearest; a tie goes to the lower id.
    assert_eq!(point(40_005), matches("7010"));
    assert_eq!(point(39_995), matches("7011"));
    assert_eq!(point(40_000), matches("7010"));
    // Hot cues are no memory entries.
    assert_eq!(point(50_000), new_point);
    assert_eq!(looped(60_000, 61_000), new_loop);
    // The Active Loop (Kind 4) is matched.
    assert_eq!(
        check(
            &copy,
            &add_loop("10004", CuePad::Memory, 30_000, 32_000, None)
        ),
        matches("7030")
    );
}

/// Upstream's app's ten (`cues.rs:633`): ten memory entries refuse an
/// eleventh, Kind 4 counted, hot and deleted rows not; nine take a tenth; a
/// match at the limit still matches; a hot cue still goes on.
#[test]
fn a_memory_list_of_ten_takes_no_eleventh() {
    let mut nine = String::new();
    for n in 0..9 {
        nine += &row(
            &format!("{}", 7100 + n),
            "10003",
            "0",
            &format!("{}", 1000 * n),
            "-1",
        );
    }
    // A hot cue, a hot loop and a deleted memory row do not count.
    nine += &row("7150", "10003", "1", "20000", "-1");
    nine += &row("7151", "10003", "2", "21000", "22000");
    nine += &Row {
        id: "7152",
        track: "10003",
        kind: "0",
        in_ms: "23000",
        out_ms: "-1",
        deleted: 1,
    }
    .sql();
    let (_nine_dir, nine_copy) = copy(&nine);
    assert_eq!(
        check(&nine_copy, &add("10003", CuePad::Memory, 99_000)),
        would_add(CueOp::Add, "10003")
    );
    let ten = nine.clone() + &row("7109", "10003", "4", "30000", "32000");
    let (_dir, copy) = copy(&ten);
    for change in [
        add("10003", CuePad::Memory, 99_000),
        add_loop("10003", CuePad::Memory, 40_000, 42_000, Some((4, 1))),
        // A point at a loop's start is no match.
        add("10003", CuePad::Memory, 30_000),
    ] {
        refuses(
            &copy,
            &change,
            CueRefusalReason::MemoryFull,
            "track 10003 has 10 memory cues or loops",
        );
    }
    assert_eq!(
        check(
            &copy,
            &add_loop("10003", CuePad::Memory, 30_000, 32_000, Some((4, 1)))
        ),
        matches("7109")
    );
    assert_eq!(
        check(&copy, &add("10003", CuePad::Memory, 1_010)),
        matches("7101")
    );
    assert_eq!(
        check(&copy, &add("10003", hot('C'), 99_000)),
        would_add(CueOp::Add, "10003")
    );
}

// ----------------------------------------------------------- pad moves

/// A pad move shifts the hot cues between the two pads one pad toward the
/// pad the cue left, as upstream's `move_hot_cue` does; to an empty pad
/// past them none; to its own pad nothing.
#[test]
fn a_pad_move_names_the_cues_it_shifts() {
    let (_dir, copy) = copy("");
    let shift = |cue: &str, from, to| PadShift {
        cue: cue.into(),
        from,
        to,
    };
    let moved = |cue: &str, pad, shifted: Vec<PadShift>| {
        assert_eq!(
            check(
                &copy,
                &CueChange::Pad {
                    cue: cue.into(),
                    pad,
                }
            ),
            CueCheck::WouldWrite {
                op: CueOp::Pad,
                track: "10000".into(),
                cue: Some(cue.into()),
                shifted,
                active_loop_cleared: None,
                written_again: false,
            },
            "{cue} to {pad}"
        );
    };
    // D to A: A and B each one on.
    moved(
        "9003",
        'A',
        vec![shift("9001", 'A', 'B'), shift("9002", 'B', 'C')],
    );
    // A to D: B and D each one back.
    moved(
        "9001",
        'd',
        vec![shift("9002", 'B', 'A'), shift("9003", 'D', 'C')],
    );
    moved("9001", 'C', vec![shift("9002", 'B', 'A')]);
    // To a pad past the rest.
    moved("9003", 'P', vec![]);
    moved("9003", 'E', vec![]);
    for (cue, pad) in [("9002", 'B'), ("9002", 'b'), ("9003", 'D')] {
        assert_eq!(
            check(
                &copy,
                &CueChange::Pad {
                    cue: cue.into(),
                    pad
                }
            ),
            CueCheck::Unchanged {
                op: CueOp::Pad,
                track: "10000".into(),
                cue: cue.into(),
            }
        );
    }
    for pad in ['Q', '1', 'é'] {
        refuses(
            &copy,
            &CueChange::Pad {
                cue: "9001".into(),
                pad,
            },
            CueRefusalReason::InvalidValue,
            "is not a hot cue pad",
        );
    }
}

/// Only a hot cue moves: a memory cue, the Active Loop and a `Kind` that
/// names no pad are `wrong_kind`. A track whose `Kind` upstream's move
/// cannot read is `invalid_value`. Two cues on one pad both shift, as
/// upstream shifts them and the app's drag sends it; a move to the cue's
/// own pad still writes nothing.
#[test]
fn a_pad_move_needs_a_hot_cue_and_a_track_upstream_reads_right() {
    let mut sql = row("9100", "10002", "99", "100", "-1");
    sql += &row("9101", "10000", "2", "2500", "-1");
    sql += &row("9102", "10004", "1", "100", "-1");
    sql += &row("9103", "10004", "2.5", "200", "-1");
    sql += &row("9104", "10004", "5", "300", "-1");
    // A row stored as a real at or below 0 is not read by the shift.
    sql += &row("9106", "10003", "1", "200", "-1");
    sql += &row("9107", "10003", "-0.5", "300", "-1");
    let (_dir, copy) = copy(&sql);
    let pad = |cue: &str, pad| CueChange::Pad {
        cue: cue.into(),
        pad,
    };
    refuses(
        &copy,
        &pad("9004", 'A'),
        CueRefusalReason::WrongKind,
        "cue 9004 is a memory cue",
    );
    refuses(
        &copy,
        &pad("9006", 'A'),
        CueRefusalReason::WrongKind,
        "cue 9006 is the track's Active Loop",
    );
    refuses(
        &copy,
        &pad("9100", 'A'),
        CueRefusalReason::WrongKind,
        "cue 9100 is not on a hot cue pad (Kind 99)",
    );
    let shift = |cue: &str, from, to| PadShift {
        cue: cue.into(),
        from,
        to,
    };
    assert_eq!(
        check(&copy, &pad("9003", 'A')),
        CueCheck::WouldWrite {
            op: CueOp::Pad,
            track: "10000".into(),
            cue: Some("9003".into()),
            shifted: vec![
                shift("9001", 'A', 'B'),
                shift("9002", 'B', 'C'),
                shift("9101", 'B', 'C'),
            ],
            active_loop_cleared: None,
            written_again: false,
        }
    );
    // From one of the two: the other stays.
    assert_eq!(
        check(&copy, &pad("9101", 'D')),
        CueCheck::WouldWrite {
            op: CueOp::Pad,
            track: "10000".into(),
            cue: Some("9101".into()),
            shifted: vec![shift("9003", 'D', 'C')],
            active_loop_cleared: None,
            written_again: false,
        }
    );
    assert!(matches!(
        check(&copy, &pad("9002", 'B')),
        CueCheck::Unchanged { .. }
    ));
    refuses(
        &copy,
        &pad("9104", 'A'),
        CueRefusalReason::InvalidValue,
        "cue 9103's Kind on track 10004 is not stored as an integer",
    );
    refuses(
        &copy,
        &pad("9103", 'A'),
        CueRefusalReason::InvalidValue,
        "cue 9103's Kind is not stored as an integer",
    );
    assert_eq!(
        check(&copy, &pad("9106", 'C')),
        CueCheck::WouldWrite {
            op: CueOp::Pad,
            track: "10003".into(),
            cue: Some("9106".into()),
            shifted: vec![],
            active_loop_cleared: None,
            written_again: false,
        }
    );
}

// --------------------------------------------------------------- colours

/// A memory cue takes 0 to 7 and none, a hot cue the picker's sixteen and
/// none; 8 for a memory cue, 21 and 0 for a hot cue are refused, and a
/// value of one list for a cue of the other. `written_again` when the cue
/// stores the value upstream writes (none: 255 for a memory cue, 0 for a
/// hot one); a NULL, -1 or out-of-range value with none asked is a change.
#[test]
fn a_colour_is_one_of_the_cues_list() {
    let mut sql = String::from(
        "UPDATE djmdCue SET Color = 3 WHERE ID = '9004';\n\
         UPDATE djmdCue SET ColorTableIndex = 22 WHERE ID = '9001';\n",
    );
    for (id, kind, set) in [
        ("9110", "0", "Color = 255"),
        ("9111", "0", "Color = NULL"),
        ("9112", "0", "Color = 9"),
        ("9113", "1", "ColorTableIndex = NULL"),
        ("9114", "2", "ColorTableIndex = 70"),
    ] {
        sql += &row(id, "10003", kind, "1000", "-1");
        writeln!(sql, "UPDATE djmdCue SET {set} WHERE ID = '{id}';").unwrap();
    }
    let (_dir, copy) = copy(&sql);
    let color = |cue: &str, color| CueChange::Color {
        cue: cue.into(),
        color,
    };
    for (cue, track) in [("9004", "10000"), ("9005", "10001"), ("9006", "10001")] {
        for value in 0..=7 {
            assert_eq!(
                check(&copy, &color(cue, Some(value))),
                would_edit(CueOp::Color, track, cue, cue == "9004" && value == 3),
                "{cue} {value}"
            );
        }
        // 9004 stores 3, the loops -1: none writes 255, a change.
        assert_eq!(
            check(&copy, &color(cue, None)),
            would_edit(CueOp::Color, track, cue, false)
        );
        for value in [8, 255] {
            refuses(
                &copy,
                &color(cue, Some(value)),
                CueRefusalReason::InvalidValue,
                "is no cue colour upstream's app offers",
            );
        }
        refuses(
            &copy,
            &color(cue, Some(49)),
            CueRefusalReason::InvalidValue,
            &format!("cue {cue} is a memory cue: its colour is 0 to 7, not 49"),
        );
    }
    let picker = [49, 56, 60, 62, 1, 3, 9, 15, 18, 22, 26, 30, 32, 38, 41, 46];
    for value in picker {
        assert_eq!(
            check(&copy, &color("9001", Some(value))),
            would_edit(CueOp::Color, "10000", "9001", value == 22),
            "{value}"
        );
        assert_eq!(
            check(&copy, &color("9002", Some(value))),
            would_edit(CueOp::Color, "10000", "9002", false),
        );
    }
    assert_eq!(
        check(&copy, &color("9001", None)),
        would_edit(CueOp::Color, "10000", "9001", false)
    );
    assert_eq!(
        check(&copy, &color("9002", None)),
        would_edit(CueOp::Color, "10000", "9002", true)
    );
    for (cue, again) in [
        ("9110", true),
        ("9111", false),
        ("9112", false),
        ("9113", false),
        ("9114", false),
    ] {
        assert_eq!(
            check(&copy, &color(cue, None)),
            would_edit(CueOp::Color, "10003", cue, again),
            "{cue}"
        );
    }
    for value in [21, 64, 65, 255] {
        refuses(
            &copy,
            &color("9001", Some(value)),
            CueRefusalReason::InvalidValue,
            "is no cue colour upstream's app offers",
        );
    }
    for value in [0, 2, 7] {
        refuses(
            &copy,
            &color("9001", Some(value)),
            CueRefusalReason::InvalidValue,
            "cue 9001 is a hot cue: its colour is one of upstream's app's picker",
        );
    }
}

// -------------------------------------------------------------- comments

/// A comment is what the app's one-line field sends: a line break (CR,
/// LF) or white space its trim takes off at either end is refused; a tab
/// or another control character inside is taken, as the field keeps it;
/// empty clears; the comment a cue has is written again.
#[test]
fn a_comment_is_one_trimmed_line() {
    let (_dir, copy) = copy("UPDATE djmdCue SET Comment = 'Drop' WHERE ID = '9001';\n");
    let comment = |text: &str| CueChange::Comment {
        cue: "9001".into(),
        comment: text.into(),
    };
    for (text, again) in [
        ("Drop", true),
        ("", false),
        ("Build up", false),
        ("Caf\u{e9} \u{1F3B5}", false),
        ("x\u{85}", false),
        ("\u{85}x", false),
        ("a  b", false),
        ("a\tb", false),
        ("a\0b", false),
        ("a\u{1f}b", false),
        ("a\u{7f}b", false),
        ("\0x", false),
        ("x\u{7f}", false),
    ] {
        assert_eq!(
            check(&copy, &comment(text)),
            would_edit(CueOp::Comment, "10000", "9001", again),
            "{text:?}"
        );
    }
    // A cue with none, cleared again.
    assert_eq!(
        check(
            &copy,
            &CueChange::Comment {
                cue: "9002".into(),
                comment: String::new(),
            }
        ),
        would_edit(CueOp::Comment, "10000", "9002", true)
    );
    for text in ["a\nb", "a\rb", "a\r\nb", "\n", "\nx", "x\r"] {
        refuses(
            &copy,
            &comment(text),
            CueRefusalReason::InvalidValue,
            "holds a line break",
        );
    }
    for text in [
        "\tx",
        "x\t",
        " x",
        "x ",
        " ",
        "\u{a0}x",
        "x\u{3000}",
        "x\u{2028}",
        "\u{feff}x",
    ] {
        refuses(
            &copy,
            &comment(text),
            CueRefusalReason::InvalidValue,
            "begins or ends with white space",
        );
    }
}

// ----------------------------------------------------------- Active Loop

/// On a memory loop: on (the track's Active Loop named, to go back to 0),
/// on again and off again (nothing to write), off; a hot loop, a hot cue
/// and a memory cue point are `wrong_kind`.
#[test]
fn the_active_loop_is_a_memory_loops() {
    let mut sql = row("9100", "10001", "2", "1000", "2000");
    sql += &row("9101", "10003", "0", "1000", "2000");
    // A `Kind` of 4.5 reads as 4 in the index, but upstream clears only a
    // `Kind` that is 4 (`Kind = 4` in its SQL): not named.
    sql += &row("9102", "10003", "4.5", "3000", "4000");
    let (_dir, copy) = copy(&sql);
    let active = |cue: &str, on| CueChange::ActiveLoop {
        cue: cue.into(),
        on,
    };
    assert_eq!(
        check(&copy, &active("9005", true)),
        CueCheck::WouldWrite {
            op: CueOp::ActiveLoop,
            track: "10001".into(),
            cue: Some("9005".into()),
            shifted: vec![],
            active_loop_cleared: Some("9006".into()),
            written_again: false,
        }
    );
    assert_eq!(
        check(&copy, &active("9006", false)),
        would_edit(CueOp::ActiveLoop, "10001", "9006", false)
    );
    assert_eq!(
        check(&copy, &active("9101", true)),
        would_edit(CueOp::ActiveLoop, "10003", "9101", false)
    );
    for (cue, on) in [("9006", true), ("9005", false)] {
        assert_eq!(
            check(&copy, &active(cue, on)),
            CueCheck::Unchanged {
                op: CueOp::ActiveLoop,
                track: "10001".into(),
                cue: cue.into(),
            }
        );
    }
    for on in [true, false] {
        refuses(
            &copy,
            &active("9100", on),
            CueRefusalReason::WrongKind,
            "cue 9100 is a hot cue",
        );
        refuses(
            &copy,
            &active("9001", on),
            CueRefusalReason::WrongKind,
            "cue 9001 is a hot cue",
        );
        refuses(
            &copy,
            &active("9004", on),
            CueRefusalReason::WrongKind,
            "cue 9004 is a memory cue point, not a loop",
        );
    }
}

// --------------------------------------------------------------- deletes

#[test]
fn a_delete_of_a_live_cue_would_write() {
    let (_dir, copy) = copy("");
    for (cue, track) in [("9001", "10000"), ("9005", "10001"), ("9006", "10001")] {
        assert_eq!(
            check(&copy, &CueChange::Delete { cue: cue.into() }),
            would_edit(CueOp::Delete, track, cue, false)
        );
    }
}

// ------------------------------------------------------------ the copy

/// The reads leave the library given as it was, byte for byte.
#[test]
fn the_reads_change_nothing() {
    let (_dir, master) = fixture("");
    let before = std::fs::read(&master).unwrap();
    let copy = open(&master);
    copy.cues("10000").unwrap();
    for change in [
        add("10000", hot('A'), 0),
        add("10003", CuePad::Memory, 0),
        CueChange::Pad {
            cue: "9003".into(),
            pad: 'A',
        },
        CueChange::Delete { cue: "9001".into() },
    ] {
        copy.check_cue_change(&change).unwrap();
    }
    drop(copy);
    assert_eq!(std::fs::read(&master).unwrap(), before);
}

/// The operations' and the reasons' names, as their JSON spells them.
#[test]
fn ops_and_reasons_have_their_json_names() {
    for (op, name) in [
        (CueOp::Add, "add"),
        (CueOp::AddLoop, "add_loop"),
        (CueOp::Pad, "pad"),
        (CueOp::Color, "color"),
        (CueOp::Comment, "comment"),
        (CueOp::ActiveLoop, "active_loop"),
        (CueOp::Delete, "delete"),
    ] {
        assert_eq!(serde_json::to_value(op).unwrap(), Value::from(name));
        assert_eq!(op.as_str(), name);
        assert_eq!(op.to_string(), name);
    }
    for (reason, name) in [
        (CueRefusalReason::ReadOnlyMode, "read_only_mode"),
        (CueRefusalReason::NotAtRest, "not_at_rest"),
        (CueRefusalReason::TargetUnsafe, "target_unsafe"),
        (CueRefusalReason::AppRunning, "app_running"),
        (CueRefusalReason::NotFound, "not_found"),
        (CueRefusalReason::InvalidValue, "invalid_value"),
        (CueRefusalReason::WrongKind, "wrong_kind"),
        (CueRefusalReason::PadTaken, "pad_taken"),
        (CueRefusalReason::MemoryFull, "memory_full"),
    ] {
        assert_eq!(serde_json::to_value(reason).unwrap(), Value::from(name));
        assert_eq!(reason.as_str(), name);
        assert_eq!(reason.to_string(), name);
    }
    assert_eq!(
        serde_json::to_value(PadShift {
            cue: "9001".into(),
            from: 'A',
            to: 'B',
        })
        .unwrap(),
        serde_json::json!({ "cue": "9001", "from": "A", "to": "B" })
    );
    // The change names its operation.
    assert_eq!(add("1", CuePad::Memory, 0).op(), CueOp::Add);
    assert_eq!(
        add_loop("1", CuePad::Memory, 0, 1, None).op(),
        CueOp::AddLoop
    );
}
