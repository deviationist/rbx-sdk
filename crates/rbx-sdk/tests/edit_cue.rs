//! `edit_cue` on fixture libraries, each in its own temp folder: every
//! change it takes (an add, a loop add, a pad move, a colour, a comment,
//! the Active Loop, a delete), the rows upstream's call writes, column for
//! column, and the update counter; upstream's app's rules (a taken pad, the
//! 20 ms match, the ten), refused or matched with nothing written; the
//! refusals before anything is written, the copy's bytes unchanged; a cue
//! that is not there (upstream's calls would write the update counter for
//! it); the read-back, which a trigger that writes beside upstream's call
//! makes fail; and a loop add whose second transaction a trigger aborts,
//! which names the cue it left with no end (`partial_cue`). The default fixture's cues: track 10000 has hot cues A (9001), B
//! (9002) and D (9003) and a memory cue (9004) at 500 ms; track 10001 a
//! memory loop (9005) and the Active Loop (9006); track 10002 hot cue A
//! (9007). Track `10000 + i` is `240 + 17 i` seconds long. Feature `write`.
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
    cue_edited, cue_failed, cue_granted, cue_refused, edit_cue, library, raw_sql, rows_by_id,
    tables_but, Lib,
};
use rbx_sdk::testing::LibrarySpec;
use rbx_sdk::{
    BeatLoop, CueChange, CueCheck, CueEdited, CueInfoKind, CueOp, CuePad, CueRefusalReason,
    ErrorKind, PadShift, EDIT_SCHEMA_VERSION,
};

/// A track with no cues, 291 seconds long.
const BARE: &str = "10003";

fn fixture() -> Lib {
    library(&LibrarySpec::default())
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

fn pad(cue: &str, pad: char) -> CueChange {
    CueChange::Pad {
        cue: cue.into(),
        pad,
    }
}

fn color(cue: &str, color: Option<u8>) -> CueChange {
    CueChange::Color {
        cue: cue.into(),
        color,
    }
}

fn comment(cue: &str, comment: &str) -> CueChange {
    CueChange::Comment {
        cue: cue.into(),
        comment: comment.into(),
    }
}

fn active_loop(cue: &str, on: bool) -> CueChange {
    CueChange::ActiveLoop {
        cue: cue.into(),
        on,
    }
}

fn delete(cue: &str) -> CueChange {
    CueChange::Delete { cue: cue.into() }
}

/// Every `djmdCue` row, by id, every column as text.
fn cue_rows(lib: &Lib) -> BTreeMap<String, BTreeMap<String, Option<String>>> {
    rows_by_id(&lib.copy(), "djmdCue")
}

/// The update counter.
fn counter(lib: &Lib) -> i64 {
    let copy = lib.copy();
    let tables = copy.tables().unwrap();
    let t = tables.iter().find(|t| t.name == "agentRegistry").unwrap();
    let id = t.columns.iter().position(|c| c == "registry_id").unwrap();
    let value = t.columns.iter().position(|c| c == "int_1").unwrap();
    t.rows
        .iter()
        .find(|r| r[id].as_deref() == Some("localUpdateCount"))
        .and_then(|r| r[value].clone())
        .unwrap()
        .parse()
        .unwrap()
}

/// Every table but the cues and the counter's: what a cue edit leaves.
fn others(lib: &Lib) -> BTreeMap<String, Vec<Vec<Option<String>>>> {
    tables_but(&lib.copy(), &["djmdCue", "agentRegistry"])
}

/// The edit, made: the outcome, after checking what every edit's outcome
/// says: the track's title as the reads give it, `after` the cue as the
/// reads list it now, and nothing outside the cues and the counter moved.
fn edits(lib: &Lib, change: &CueChange) -> CueEdited {
    let before = others(lib);
    let outcome = cue_edited(edit_cue(&lib.master, change, &cue_granted()));
    assert_eq!(outcome.schema_version, EDIT_SCHEMA_VERSION);
    assert_eq!(outcome.op, change.op());
    assert_eq!(outcome.overridden_checks, None);
    let copy = lib.copy();
    assert_eq!(
        outcome.track.title,
        copy.track(&outcome.track.id).unwrap().summary.title
    );
    let listed = copy.cues(&outcome.track.id).unwrap();
    let now = listed.iter().find(|c| c.id == outcome.cue).cloned();
    if change.op() == CueOp::Delete {
        assert_eq!(now, None);
        assert_eq!(outcome.after, None);
    } else {
        assert_eq!(outcome.after, now, "{change:?}");
    }
    assert_eq!(others(lib), before, "{change:?}: another table changed");
    outcome
}

/// Refused with `reason`, the message saying `says`, and the copy's bytes
/// as they were.
fn refuses(lib: &Lib, change: &CueChange, reason: CueRefusalReason, says: &str) {
    let bytes = fs::read(&lib.master).unwrap();
    let r = cue_refused(edit_cue(&lib.master, change, &cue_granted()));
    assert_eq!(r.reason, reason, "{change:?}: {}", r.message);
    assert!(r.message.contains(says), "{change:?}: {}", r.message);
    assert_eq!(r.op, change.op());
    assert_eq!(fs::read(&lib.master).unwrap(), bytes, "{change:?}: written");
}

/// The check a dry run makes says the same as the edit made after it.
fn dry_run(lib: &Lib, change: &CueChange) -> CueCheck {
    lib.copy().check_cue_change(change).unwrap()
}

/// A row's column, as text.
fn column<'r>(row: &'r BTreeMap<String, Option<String>>, name: &str) -> Option<&'r str> {
    row[name].as_deref()
}

// ------------------------------------------------------------------- add

/// An add of each kind: the row is upstream's `add_cue`'s, every column,
/// with the update counter's next number; the track's other rows and every
/// other track's as they were.
#[test]
fn an_add_writes_the_row_upstreams_add_writes() {
    let lib = fixture();
    let uuid = rows_by_id(&lib.copy(), "djmdContent")[BARE]["UUID"].clone();
    let rows_before = cue_rows(&lib);
    let mut made = Vec::new();
    for (change_pad, kind, letter) in [
        (CuePad::Hot('A'), 1_u32, Some('A')),
        (CuePad::Hot('d'), 5, Some('D')),
        (CuePad::Hot('P'), 17, Some('P')),
        (CuePad::Memory, 0, None),
    ] {
        let count = counter(&lib);
        let at = 1000 * (kind + 1);
        let change = add(BARE, change_pad, at);
        assert!(matches!(
            dry_run(&lib, &change),
            CueCheck::WouldWrite { cue: None, .. }
        ));
        let e = edits(&lib, &change);
        assert!(e.changed);
        assert_eq!(e.rows, 1);
        assert_eq!(e.before, None);
        assert_eq!(e.shifted, None);
        assert_eq!(e.active_loop_cleared, None);
        let memory = change_pad == CuePad::Memory;
        assert_eq!(e.matched, memory.then_some(false));
        assert_eq!(e.track.id, BARE);
        let after = e.after.clone().unwrap();
        assert_eq!(after.pad, letter);
        assert_eq!(after.position_ms, at);
        assert_eq!(
            after.kind,
            if memory {
                CueInfoKind::Memory
            } else {
                CueInfoKind::Hot
            }
        );
        assert_eq!((after.color, after.comment.as_str()), (None, ""));
        let id: u32 = e.cue.parse().unwrap();
        assert!(id > 0 && e.cue == id.to_string());
        let rows = cue_rows(&lib);
        let row = &rows[&e.cue];
        // Upstream's next update number: above the counter (and every
        // table it counts), which now holds it.
        let usn = counter(&lib);
        assert!(usn > count);
        let usn = usn.to_string();
        let color = if memory { "255" } else { "-1" };
        let kind = kind.to_string();
        let at = at.to_string();
        for (name, want) in [
            ("ContentID", Some(BARE)),
            ("ContentUUID", uuid.as_deref()),
            ("InMsec", Some(at.as_str())),
            ("InFrame", Some("0")),
            ("InMpegFrame", Some("0")),
            ("InMpegAbs", Some("0")),
            ("OutMsec", None),
            ("OutFrame", None),
            ("OutMpegFrame", None),
            ("OutMpegAbs", None),
            ("Kind", Some(kind.as_str())),
            ("Color", Some(color)),
            ("ColorTableIndex", Some("0")),
            ("ActiveLoop", Some("0")),
            ("Comment", Some("")),
            ("BeatLoopSize", None),
            ("CueMicrosec", None),
            ("InPointSeekInfo", None),
            ("OutPointSeekInfo", None),
            ("rb_local_deleted", Some("0")),
            ("usn", None),
            ("rb_local_usn", Some(usn.as_str())),
        ] {
            assert_eq!(column(row, name), want, "{name} of {change:?}");
        }
        assert_eq!(column(row, "created_at"), column(row, "updated_at"));
        assert_eq!(column(row, "UUID").map(str::len), Some(36));
        made.push(e.cue);
    }
    // Every row that was there is as it was; the four are new.
    let rows = cue_rows(&lib);
    for (id, row) in &rows_before {
        assert_eq!(rows.get(id), Some(row), "{id}");
    }
    assert_eq!(rows.len(), rows_before.len() + made.len());
    let uuids: std::collections::BTreeSet<_> =
        rows.values().filter_map(|r| r["UUID"].clone()).collect();
    assert_eq!(uuids.len(), made.len(), "a UUID of its own each");
}

/// What an add refuses before anything is written: a letter past `P`, a
/// start past the track's end (its length and one second; the second
/// itself taken), a track that is not live or not there, an id not in its
/// own spelling, a track whose `UUID` is NULL or not text (upstream's add
/// reads it as text and refuses the track).
#[test]
fn an_add_refuses_what_upstreams_app_never_sends() {
    let lib = fixture();
    raw_sql(
        &lib,
        "UPDATE djmdContent SET UUID = NULL WHERE ID = '10004';
         UPDATE djmdContent SET UUID = x'0102' WHERE ID = '10005';
         UPDATE djmdContent SET rb_local_deleted = 1 WHERE ID = '10006';",
    );
    let hot = CuePad::Hot('A');
    refuses(
        &lib,
        &add(BARE, CuePad::Hot('Q'), 10),
        CueRefusalReason::InvalidValue,
        "is not a hot cue pad",
    );
    refuses(
        &lib,
        &add(BARE, hot, 292_001),
        CueRefusalReason::InvalidValue,
        "past the end of track 10003",
    );
    for (track, says) in [
        ("10004", "UUID is not stored as text"),
        ("10005", "UUID is not stored as text"),
        ("10006", "no live track 10006"),
        ("424242", "no live track 424242"),
        ("010003", "not a number in its own decimal spelling"),
    ] {
        refuses(
            &lib,
            &add(track, CuePad::Memory, 10),
            CueRefusalReason::NotFound,
            says,
        );
    }
    let e = edits(&lib, &add(BARE, hot, 292_000));
    assert_eq!(e.after.unwrap().position_ms, 292_000);
}

// ------------------------------------------------------------------ loops

/// A loop add of each kind, with a whole number of beats, a fraction of
/// one and none: the row is `add_cue`'s with the end and the beat length
/// `add_beat_loop`'s second transaction writes (`(numerator << 16) |
/// denominator`, 0 for none), its update number the second of two (the
/// counter two above the one before), its `updated_at` that transaction's;
/// the reads list the loop with its end and its beats.
#[test]
fn a_loop_add_writes_the_row_upstreams_two_transactions_write() {
    let lib = fixture();
    let uuid = rows_by_id(&lib.copy(), "djmdContent")[BARE]["UUID"].clone();
    // A first add sets the counter above every table it counts, so each
    // loop's two numbers are the next two.
    edits(&lib, &add(BARE, CuePad::Hot('P'), 100));
    let rows_before = cue_rows(&lib);
    let mut made = Vec::new();
    let mut at = 0;
    for (change_pad, kind, letter, beats, size, shown) in [
        (
            CuePad::Hot('c'),
            3_u32,
            Some('C'),
            Some((4, 1)),
            262_145,
            Some("4"),
        ),
        (
            CuePad::Hot('E'),
            6,
            Some('E'),
            Some((1, 2)),
            65_538,
            Some("1/2"),
        ),
        (CuePad::Hot('F'), 7, Some('F'), None, 0, None),
        (CuePad::Memory, 0, None, Some((4, 1)), 262_145, Some("4")),
        (CuePad::Memory, 0, None, Some((1, 32)), 65_568, Some("1/32")),
        (CuePad::Memory, 0, None, None, 0, None),
    ] {
        let count = counter(&lib);
        at += 10_000;
        let change = add_loop(BARE, change_pad, at, at + 1875, beats);
        assert!(matches!(
            dry_run(&lib, &change),
            CueCheck::WouldWrite {
                op: CueOp::AddLoop,
                cue: None,
                ..
            }
        ));
        let e = edits(&lib, &change);
        assert!(e.changed);
        assert_eq!(e.rows, 1);
        assert_eq!(e.before, None);
        assert_eq!(
            (e.shifted.as_ref(), e.active_loop_cleared.as_ref()),
            (None, None)
        );
        let memory = change_pad == CuePad::Memory;
        assert_eq!(e.matched, memory.then_some(false));
        let after = e.after.clone().unwrap();
        assert_eq!(after.pad, letter);
        assert_eq!((after.position_ms, after.end_ms), (at, Some(at + 1875)));
        assert_eq!(after.beats.as_deref(), shown);
        assert!(!after.active_loop);
        assert_eq!(
            after.kind,
            if memory {
                CueInfoKind::Memory
            } else {
                CueInfoKind::Hot
            }
        );
        // Two update numbers: the start's, then the end's, which the row
        // and the counter hold.
        assert_eq!(counter(&lib), count + 2, "{change:?}");
        let rows = cue_rows(&lib);
        let row = &rows[&e.cue];
        let usn = (count + 2).to_string();
        let color = if memory { "255" } else { "-1" };
        let kind = kind.to_string();
        let (at_text, out_text, size) = (at.to_string(), (at + 1875).to_string(), size.to_string());
        for (name, want) in [
            ("ContentID", Some(BARE)),
            ("ContentUUID", uuid.as_deref()),
            ("InMsec", Some(at_text.as_str())),
            ("InFrame", Some("0")),
            ("OutMsec", Some(out_text.as_str())),
            ("OutFrame", None),
            ("OutMpegFrame", None),
            ("OutMpegAbs", None),
            ("Kind", Some(kind.as_str())),
            ("Color", Some(color)),
            ("ColorTableIndex", Some("0")),
            ("ActiveLoop", Some("0")),
            ("Comment", Some("")),
            ("BeatLoopSize", Some(size.as_str())),
            ("CueMicrosec", None),
            ("rb_local_deleted", Some("0")),
            ("usn", None),
            ("rb_local_usn", Some(usn.as_str())),
        ] {
            assert_eq!(column(row, name), want, "{name} of {change:?}");
        }
        let (created, updated) = (column(row, "created_at"), column(row, "updated_at"));
        assert!(
            created.is_some() && updated >= created,
            "{created:?} {updated:?}"
        );
        // The one-cue read gives it, with its track.
        assert_eq!(lib.copy().cue(&e.cue).unwrap(), Some((BARE.into(), after)));
        made.push(e.cue);
    }
    let rows = cue_rows(&lib);
    for (id, row) in &rows_before {
        assert_eq!(rows.get(id), Some(row), "{id}");
    }
    assert_eq!(rows.len(), rows_before.len() + made.len());
}

/// What a loop add refuses before anything is written, the copy's bytes
/// as they were: an end at or before the start, a beat length upstream's
/// app does not make (`(3, 2)`, a zero half, and `(2, 2)`, which is one
/// beat but not as the app writes it: `beat_fraction(1.0)` is `(1, 1)`), a
/// start past the track's end (an end past it is taken), a hot loop on a taken pad, a track that is not there. A loop
/// whose end comes before its start is refused whatever the track.
#[test]
fn a_loop_add_refuses_what_upstreams_app_never_sends() {
    let lib = fixture();
    let hot = CuePad::Hot('C');
    for (change, says) in [
        (
            add_loop(BARE, hot, 1000, 1000, None),
            "a loop has to end after it starts",
        ),
        (
            add_loop("424242", hot, 1000, 999, None),
            "a loop has to end after it starts",
        ),
        (
            add_loop(BARE, hot, 1000, 2000, Some((3, 2))),
            "is not a beat loop length upstream's app makes",
        ),
        (
            add_loop(BARE, CuePad::Memory, 1000, 2000, Some((0, 1))),
            "is not a beat loop length upstream's app makes",
        ),
        (
            add_loop(BARE, hot, 1000, 2000, Some((4, 0))),
            "is not a beat loop length upstream's app makes",
        ),
        (
            add_loop(BARE, hot, 1000, 2000, Some((2, 2))),
            "is not a beat loop length upstream's app makes",
        ),
        (
            add_loop(BARE, hot, 292_001, 293_000, None),
            "past the end of track 10003",
        ),
        (
            add_loop(BARE, CuePad::Hot('Q'), 1000, 2000, None),
            "is not a hot cue pad",
        ),
    ] {
        refuses(&lib, &change, CueRefusalReason::InvalidValue, says);
    }
    refuses(
        &lib,
        &add_loop("10000", CuePad::Hot('a'), 3000, 4000, Some((4, 1))),
        CueRefusalReason::PadTaken,
        "hot cue A is set (cue 9001)",
    );
    refuses(
        &lib,
        &add_loop("424242", CuePad::Memory, 3000, 4000, None),
        CueRefusalReason::NotFound,
        "no live track 424242",
    );
    // The start at the end (and one second); the end past it.
    let e = edits(&lib, &add_loop(BARE, hot, 292_000, 400_000, None));
    assert_eq!(e.after.unwrap().end_ms, Some(400_000));
}

/// A memory loop within 20 ms of a memory loop at both ends is that loop
/// (`matched`, nothing written), the Active Loop too; a loop does not
/// match a memory cue point that starts there, nor a point a loop; 21 ms
/// off at either end is a new one. The app's own cases (`cues.rs:600`). A
/// memory loop counts toward the ten.
#[test]
fn a_memory_loop_within_20_ms_at_both_ends_is_that_loop() {
    let lib = fixture();
    let bytes = fs::read(&lib.master).unwrap();
    let count = counter(&lib);
    // Track 10001: 9005 from 8000 to 16000, the Active Loop 9006 from
    // 32000 to 48000.
    for (from, to, cue) in [
        (8000, 16_000, "9005"),
        (7980, 16_020, "9005"),
        (8020, 15_980, "9005"),
        (32_010, 47_990, "9006"),
    ] {
        let change = add_loop("10001", CuePad::Memory, from, to, Some((4, 1)));
        assert_eq!(
            dry_run(&lib, &change),
            CueCheck::Matches { cue: cue.into() }
        );
        let e = edits(&lib, &change);
        assert_eq!(
            (e.cue.as_str(), e.changed, e.matched, e.rows),
            (cue, false, Some(true), 0)
        );
        assert_eq!(e.before, None);
        assert_eq!(fs::read(&lib.master).unwrap(), bytes, "{from}: written");
    }
    assert_eq!(counter(&lib), count);
    let e = edits(&lib, &add_loop("10001", CuePad::Memory, 8000, 16_021, None));
    assert_eq!((e.changed, e.matched), (true, Some(false)));
    // Track 10000's memory cue 9004 is a point at 500: a loop there is new.
    let e = edits(&lib, &add_loop("10000", CuePad::Memory, 500, 1500, None));
    assert_eq!(e.matched, Some(false));
    // And a point at the new loop's start is new too.
    let e = edits(&lib, &add("10000", CuePad::Memory, 500));
    assert_eq!(e.matched, Some(true), "the point 9004 matches");
    // Track 10001 holds three entries now; seven more, then none.
    for n in 1..=7 {
        edits(
            &lib,
            &add_loop(
                "10001",
                CuePad::Memory,
                60_000 + n * 1000,
                60_500 + n * 1000,
                None,
            ),
        );
    }
    refuses(
        &lib,
        &add_loop("10001", CuePad::Memory, 100_000, 101_000, None),
        CueRefusalReason::MemoryFull,
        "has 10 memory cues or loops",
    );
    let e = edits(&lib, &add_loop("10001", CuePad::Memory, 8000, 16_000, None));
    assert_eq!(e.matched, Some(true), "a match at the limit still matches");
}

/// A loop add is two transactions: a trigger that aborts the second's
/// update (the end) leaves the first's row, the loop's start with no end.
/// The edit is `failed`, `library_changed: true`, and names that cue
/// (`partial_cue`), read again in the session; the row is `add_cue`'s,
/// with the first update number, which the counter holds; the reads list
/// it as a cue point.
#[test]
fn a_loop_whose_end_fails_names_the_cue_it_left() {
    for (change_pad, place) in [
        (CuePad::Hot('c'), "on pad C"),
        (CuePad::Memory, "in the MEMORY list"),
    ] {
        let lib = fixture();
        edits(&lib, &add(BARE, CuePad::Hot('P'), 100));
        raw_sql(
            &lib,
            "CREATE TRIGGER no_end BEFORE UPDATE OF OutMsec ON djmdCue \
             BEGIN SELECT RAISE(ABORT, 'the end refused'); END;",
        );
        let before = cue_rows(&lib);
        let count = counter(&lib);
        let tables = others(&lib);
        let change = add_loop(BARE, change_pad, 30_000, 31_875, Some((4, 1)));
        let f = cue_failed(edit_cue(&lib.master, &change, &cue_granted()));
        assert!(f.library_changed);
        assert_eq!(
            (f.op, f.track.as_deref(), f.cue.as_deref()),
            (CueOp::AddLoop, Some(BARE), None)
        );
        let cue = f.partial_cue.clone().expect("the cue left is named");
        assert!(
            f.error.message.contains("the end refused"),
            "{}",
            f.error.message
        );
        assert!(
            f.error.message.contains(&format!(
                "the loop's start was written as cue {cue} {place}, with no end: the add is \
                 partial"
            )),
            "{}",
            f.error.message
        );
        let rows = cue_rows(&lib);
        assert_eq!(rows.len(), before.len() + 1);
        let row = &rows[&cue];
        assert_eq!(column(row, "OutMsec"), None);
        assert_eq!(column(row, "BeatLoopSize"), None);
        assert_eq!(column(row, "InMsec"), Some("30000"));
        assert_eq!(
            column(row, "rb_local_usn"),
            Some((count + 1).to_string().as_str())
        );
        assert_eq!(counter(&lib), count + 1, "the first transaction only");
        assert_eq!(others(&lib), tables);
        let (track, info) = lib.copy().cue(&cue).unwrap().unwrap();
        assert_eq!(
            (track.as_str(), info.end_ms, info.beats),
            (BARE, None, None)
        );
        assert_eq!(info.pad, change_pad_letter(change_pad));
    }
}

/// A loop add whose **first** transaction fails (a trigger aborts the
/// start's insert): nothing was written, so the failure names no cue
/// (`partial_cue` absent) and says the copy holds no new cue; the rows and
/// the counter as they were.
#[test]
fn a_loop_whose_start_fails_names_no_cue() {
    let lib = fixture();
    raw_sql(
        &lib,
        "CREATE TRIGGER no_start BEFORE INSERT ON djmdCue \
         BEGIN SELECT RAISE(ABORT, 'the start refused'); END;",
    );
    let before = cue_rows(&lib);
    let count = counter(&lib);
    let change = add_loop(BARE, CuePad::Hot('C'), 30_000, 31_875, Some((4, 1)));
    let f = cue_failed(edit_cue(&lib.master, &change, &cue_granted()));
    assert!(f.library_changed);
    assert_eq!(f.partial_cue, None);
    assert!(
        f.error.message.contains("the start refused")
            && f.error
                .message
                .contains("the copy holds no new cue of track 10003"),
        "{}",
        f.error.message
    );
    assert_eq!(cue_rows(&lib), before);
    assert_eq!(counter(&lib), count);
}

fn change_pad_letter(pad: CuePad) -> Option<char> {
    match pad {
        CuePad::Hot(letter) => Some(letter.to_ascii_uppercase()),
        _ => None,
    }
}

/// A counter whose next update number is the highest an `i64` holds: a
/// loop add takes two, so it would write its start and fail on its end.
/// Refused first, `invalid_value`, by the dry run and the edit alike; an
/// add, which takes one, is written.
#[test]
fn a_loop_with_no_second_update_number_is_refused_first() {
    let lib = fixture();
    raw_sql(
        &lib,
        &format!(
            "UPDATE agentRegistry SET int_1 = {} WHERE registry_id = 'localUpdateCount';",
            i64::MAX - 1
        ),
    );
    for pad in [CuePad::Memory, CuePad::Hot('C')] {
        let change = add_loop(BARE, pad, 1000, 2000, None);
        let CueCheck::WouldRefuse { reason, message } = dry_run(&lib, &change) else {
            panic!("not refused by the check");
        };
        assert_eq!(reason, CueRefusalReason::InvalidValue);
        assert!(message.contains("a loop add takes two"), "{message}");
        refuses(
            &lib,
            &change,
            CueRefusalReason::InvalidValue,
            "a loop add takes two",
        );
    }
    let e = edits(&lib, &add(BARE, CuePad::Hot('C'), 1000));
    assert_eq!(e.rows, 1);
    assert_eq!(counter(&lib), i64::MAX);
}

// ------------------------------------------------------ upstream's app's rules

/// A hot cue add on a pad that holds one is refused (`pad_taken`), with
/// the copy's bytes unchanged; the pad freed, a new cue takes it.
#[test]
fn a_taken_pad_is_refused_and_a_freed_one_taken() {
    let lib = fixture();
    refuses(
        &lib,
        &add("10000", CuePad::Hot('a'), 3000),
        CueRefusalReason::PadTaken,
        "hot cue A is set (cue 9001)",
    );
    edits(&lib, &delete("9001"));
    let e = edits(&lib, &add("10000", CuePad::Hot('A'), 3000));
    assert_eq!(e.after.unwrap().pad, Some('A'));
}

/// A memory add within 20 ms of a memory cue point is that cue: `matched`,
/// nothing written (the bytes as they were); 21 ms away it is a new one.
/// The app's own cases (`cues.rs:600`): a point does not match a loop that
/// starts there.
#[test]
fn a_memory_add_within_20_ms_is_that_entry() {
    let lib = fixture();
    let bytes = fs::read(&lib.master).unwrap();
    let count = counter(&lib);
    for at in [480, 500, 520] {
        let change = add("10000", CuePad::Memory, at);
        assert_eq!(
            dry_run(&lib, &change),
            CueCheck::Matches { cue: "9004".into() }
        );
        let e = edits(&lib, &change);
        assert_eq!(
            (e.cue.as_str(), e.changed, e.matched, e.rows),
            ("9004", false, Some(true), 0)
        );
        assert_eq!(e.before, None);
        assert_eq!(e.after.unwrap().position_ms, 500);
        assert_eq!(fs::read(&lib.master).unwrap(), bytes, "{at}: written");
    }
    assert_eq!(counter(&lib), count);
    let e = edits(&lib, &add("10000", CuePad::Memory, 521));
    assert_eq!((e.changed, e.matched, e.rows), (true, Some(false), 1));
    assert_ne!(e.cue, "9004");
    // Track 10001's loops start at 8000 and 32000: a point there is new.
    let e = edits(&lib, &add("10001", CuePad::Memory, 8000));
    assert_eq!(e.matched, Some(false));
}

/// Ten memory entries (Kind 0 and 4, points and loops) take no eleventh:
/// `memory_full`, nothing written; a match at the limit still matches; a
/// hot cue is still taken.
#[test]
fn a_memory_list_of_ten_takes_no_eleventh() {
    let lib = fixture();
    // Track 10001 holds two entries; eight more.
    for n in 1..=8 {
        let e = edits(&lib, &add("10001", CuePad::Memory, 60_000 + n * 1000));
        assert_eq!(e.matched, Some(false));
    }
    refuses(
        &lib,
        &add("10001", CuePad::Memory, 100_000),
        CueRefusalReason::MemoryFull,
        "has 10 memory cues or loops",
    );
    let e = edits(&lib, &add("10001", CuePad::Memory, 61_010));
    assert_eq!(e.matched, Some(true));
    edits(&lib, &add("10001", CuePad::Hot('A'), 100_000));
}

// -------------------------------------------------------------- pad move

/// A pad move as upstream's list drag makes it: D to A shifts A to B and B
/// to C (three rows written, one update number), and back; to its own pad
/// nothing is called; to an empty pad nothing shifts; a memory cue is
/// `wrong_kind`.
#[test]
fn a_pad_move_shifts_the_cues_between() {
    let lib = fixture();
    let change = pad("9003", 'a');
    let CueCheck::WouldWrite { shifted, .. } = dry_run(&lib, &change) else {
        panic!("not a write");
    };
    let e = edits(&lib, &change);
    let shifts = vec![
        PadShift {
            cue: "9001".into(),
            from: 'A',
            to: 'B',
        },
        PadShift {
            cue: "9002".into(),
            from: 'B',
            to: 'C',
        },
    ];
    assert_eq!(e.shifted.as_ref(), Some(&shifts));
    assert_eq!(shifted, shifts, "the dry run says the same");
    assert_eq!((e.changed, e.rows), (true, 3));
    assert_eq!(e.before.unwrap().pad, Some('D'));
    assert_eq!(e.after.unwrap().pad, Some('A'));
    let rows = cue_rows(&lib);
    let usn = counter(&lib).to_string();
    for (id, kind) in [("9003", "1"), ("9001", "2"), ("9002", "3")] {
        assert_eq!(column(&rows[id], "Kind"), Some(kind), "{id}");
        assert_eq!(column(&rows[id], "rb_local_usn"), Some(usn.as_str()));
    }
    let e = edits(&lib, &pad("9003", 'D'));
    assert_eq!(e.rows, 3);
    let pads: Vec<_> = lib
        .copy()
        .cues("10000")
        .unwrap()
        .into_iter()
        .map(|c| (c.id, c.pad))
        .collect();
    assert!(pads.contains(&("9001".into(), Some('A'))), "{pads:?}");
    assert!(pads.contains(&("9002".into(), Some('B'))), "{pads:?}");
    assert!(pads.contains(&("9003".into(), Some('D'))), "{pads:?}");

    // Its own pad: not called, nothing written.
    let bytes = fs::read(&lib.master).unwrap();
    let e = edits(&lib, &pad("9003", 'd'));
    assert_eq!((e.changed, e.rows), (false, 0));
    assert_eq!(e.shifted, Some(vec![]));
    assert_eq!(e.before, e.after);
    assert_eq!(fs::read(&lib.master).unwrap(), bytes);

    // An empty pad: only the cue.
    let e = edits(&lib, &pad("9007", 'E'));
    assert_eq!((e.rows, e.shifted), (1, Some(vec![])));
    assert_eq!(e.after.unwrap().pad, Some('E'));

    refuses(
        &lib,
        &pad("9004", 'A'),
        CueRefusalReason::WrongKind,
        "is a memory cue",
    );
    refuses(
        &lib,
        &pad("9005", 'A'),
        CueRefusalReason::WrongKind,
        "is a memory cue",
    );
    refuses(
        &lib,
        &pad("9006", 'A'),
        CueRefusalReason::WrongKind,
        "Active Loop",
    );
    refuses(
        &lib,
        &pad("9003", 'Q'),
        CueRefusalReason::InvalidValue,
        "is not a hot cue pad",
    );
}

/// Two hot cues on one pad (a library the app keeps as it is): a move
/// across that pad shifts both, as upstream shifts them, and names both.
#[test]
fn a_pad_held_twice_shifts_both() {
    let lib = fixture();
    raw_sql(
        &lib,
        "INSERT INTO djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, ColorTableIndex, \
         ActiveLoop, Comment, BeatLoopSize, rb_local_deleted, created_at, updated_at) VALUES \
         ('9100', '10000', 1500, -1, 2, -1, 0, 0, '', 0, 0, '2026-01-01', '2026-01-01');",
    );
    let e = edits(&lib, &pad("9003", 'A'));
    let shifted: Vec<(String, char, char)> = e
        .shifted
        .unwrap()
        .into_iter()
        .map(|s| (s.cue, s.from, s.to))
        .collect();
    assert_eq!(e.rows, 4);
    assert_eq!(shifted.len(), 3, "{shifted:?}");
    assert!(shifted.contains(&("9001".into(), 'A', 'B')));
    assert!(shifted.contains(&("9002".into(), 'B', 'C')));
    assert!(shifted.contains(&("9100".into(), 'B', 'C')));
}

// ---------------------------------------------------------------- colour

/// Each memory colour and none on a memory cue (`Color`, none 255), each
/// of the picker's sixteen and none on a hot cue (`ColorTableIndex`, none
/// 0); the same colour again is written again (`changed: false`, `rows`
/// 1, the row's update number moved). Outside the cue's list:
/// `invalid_value`.
#[test]
fn a_colour_is_written_in_its_column_also_when_it_stays() {
    let lib = fixture();
    let picker = [49, 56, 60, 62, 1, 3, 9, 15, 18, 22, 26, 30, 32, 38, 41, 46];
    let memory = (0..=7).map(Some).chain([None]);
    let hot = picker.into_iter().map(Some).chain([None]);
    for (cue, values, column_name, none) in [
        ("9004", memory.collect::<Vec<_>>(), "Color", "255"),
        ("9001", hot.collect::<Vec<_>>(), "ColorTableIndex", "0"),
    ] {
        for (n, value) in values.into_iter().enumerate() {
            let e = cue_edited(edit_cue(&lib.master, &color(cue, value), &cue_granted()));
            assert_eq!((e.changed, e.rows), (true, 1), "{cue} {value:?}");
            assert_eq!(e.after.as_ref().unwrap().color, value, "{cue} {value:?}");
            // The stored value, and the same again written again: for the
            // first colour and for none.
            if n > 0 && value.is_some() {
                continue;
            }
            let rows = cue_rows(&lib);
            let want = value.map_or_else(|| none.to_string(), |v| v.to_string());
            assert_eq!(column(&rows[cue], column_name), Some(want.as_str()));
            let usn = counter(&lib);
            let again = edits(&lib, &color(cue, value));
            assert_eq!((again.changed, again.rows), (false, 1), "{cue} {value:?}");
            assert_eq!(again.before, again.after);
            assert_eq!(counter(&lib), usn + 1, "written again");
            let rows = cue_rows(&lib);
            assert_eq!(
                column(&rows[cue], "rb_local_usn"),
                Some((usn + 1).to_string().as_str())
            );
        }
    }
    // 8 is in neither list (refused before the copy is opened); 9 is the
    // picker's, not a memory cue's.
    refuses(
        &lib,
        &color("9004", Some(8)),
        CueRefusalReason::InvalidValue,
        "is no cue colour upstream's app offers",
    );
    refuses(
        &lib,
        &color("9004", Some(9)),
        CueRefusalReason::InvalidValue,
        "is a memory cue",
    );
    for value in [21, 0] {
        refuses(
            &lib,
            &color("9001", Some(value)),
            CueRefusalReason::InvalidValue,
            "",
        );
    }
}

// --------------------------------------------------------------- comment

/// A comment set, the same again (written again), a tab inside taken,
/// cleared; a line break or white space at either end refused.
#[test]
fn a_comment_is_one_trimmed_line() {
    let lib = fixture();
    let e = edits(&lib, &comment("9001", "Drop"));
    assert_eq!((e.changed, e.rows), (true, 1));
    assert_eq!(e.before.unwrap().comment, "");
    assert_eq!(e.after.unwrap().comment, "Drop");
    let usn = counter(&lib);
    let e = edits(&lib, &comment("9001", "Drop"));
    assert_eq!((e.changed, e.rows), (false, 1));
    assert_eq!(counter(&lib), usn + 1);
    let e = edits(&lib, &comment("9001", "a\tb"));
    assert_eq!(e.after.unwrap().comment, "a\tb");
    let e = edits(&lib, &comment("9001", ""));
    assert_eq!(e.after.unwrap().comment, "");
    assert_eq!(column(&cue_rows(&lib)["9001"], "Comment"), Some(""));
    for bad in ["a\nb", "a\rb", " Drop", "Drop\t", "\u{a0}x"] {
        refuses(
            &lib,
            &comment("9001", bad),
            CueRefusalReason::InvalidValue,
            "the comment",
        );
    }
}

// ----------------------------------------------------------- Active Loop

/// Turning a memory loop on clears the track's Active Loop (two rows, one
/// update number); off writes the one; off again, nothing (upstream
/// writes nothing, and the bytes stay). A hot cue and a memory cue point
/// are `wrong_kind`.
#[test]
fn the_active_loop_moves_and_clears() {
    let lib = fixture();
    let e = edits(&lib, &active_loop("9005", true));
    assert_eq!((e.changed, e.rows), (true, 2));
    assert_eq!(e.active_loop_cleared, Some(Some("9006".into())));
    assert!(!e.before.unwrap().active_loop);
    assert!(e.after.unwrap().active_loop);
    let rows = cue_rows(&lib);
    assert_eq!(column(&rows["9005"], "Kind"), Some("4"));
    assert_eq!(column(&rows["9006"], "Kind"), Some("0"));
    // The ActiveLoop column is left as it was.
    assert_eq!(column(&rows["9006"], "ActiveLoop"), Some("1"));
    assert_eq!(column(&rows["9005"], "ActiveLoop"), Some("0"));

    let e = edits(&lib, &active_loop("9006", true));
    assert_eq!(e.active_loop_cleared, Some(Some("9005".into())));
    let e = edits(&lib, &active_loop("9006", false));
    assert_eq!((e.rows, e.active_loop_cleared), (1, Some(None)));

    let bytes = fs::read(&lib.master).unwrap();
    let count = counter(&lib);
    let e = edits(&lib, &active_loop("9006", false));
    assert_eq!((e.changed, e.rows), (false, 0));
    assert_eq!(e.active_loop_cleared, Some(None));
    assert_eq!(fs::read(&lib.master).unwrap(), bytes);
    assert_eq!(counter(&lib), count);

    refuses(
        &lib,
        &active_loop("9001", true),
        CueRefusalReason::WrongKind,
        "is a hot cue",
    );
    refuses(
        &lib,
        &active_loop("9004", true),
        CueRefusalReason::WrongKind,
        "memory cue point",
    );
}

// ---------------------------------------------------------------- delete

/// A delete tombstones the row (`rb_local_deleted` 1, nothing else but the
/// bookkeeping); the same again is `not_found`, nothing written.
#[test]
fn a_delete_tombstones_the_cue() {
    let lib = fixture();
    for (cue, track) in [("9001", "10000"), ("9005", "10001"), ("9006", "10001")] {
        let before = cue_rows(&lib)[cue].clone();
        let e = edits(&lib, &delete(cue));
        assert_eq!((e.changed, e.rows, e.track.id.as_str()), (true, 1, track));
        assert_eq!(e.before.unwrap().id, cue);
        let after = &cue_rows(&lib)[cue];
        for (name, value) in &before {
            match name.as_str() {
                "rb_local_deleted" => assert_eq!(value.as_deref(), Some("0")),
                "rb_local_usn" | "updated_at" => {}
                _ => assert_eq!(&after[name], value, "{cue} {name}"),
            }
        }
        assert_eq!(column(after, "rb_local_deleted"), Some("1"));
        refuses(
            &lib,
            &delete(cue),
            CueRefusalReason::NotFound,
            &format!("no cue {cue}"),
        );
    }
}

/// Every edit by cue on an id no row has, and on a deleted cue: `not_found`
/// before upstream's call, which would write the update counter for it
/// (`set_cue_comment`, `delete_cue`, `set_cue_colour`); the copy's bytes and
/// the counter as they were. A cue of a track that is not live, and an id
/// the index cannot read, too.
#[test]
fn a_cue_that_is_not_there_is_not_found_and_nothing_is_written() {
    let lib = fixture();
    raw_sql(
        &lib,
        "UPDATE djmdCue SET rb_local_deleted = 1 WHERE ID = '9002';
         UPDATE djmdContent SET rb_local_deleted = 1 WHERE ID = '10002';",
    );
    let count = counter(&lib);
    for cue in ["424242", "9002", "9007", "0", "09001", "4294967296"] {
        for change in [
            pad(cue, 'C'),
            color(cue, Some(1)),
            comment(cue, "x"),
            active_loop(cue, true),
            delete(cue),
        ] {
            refuses(&lib, &change, CueRefusalReason::NotFound, "");
        }
    }
    assert_eq!(counter(&lib), count);
}

// -------------------------------------------------------------- read-back

/// The read-back is real: a trigger that writes beside upstream's call
/// makes the edit `failed`, `internal`, with `library_changed: true`. A
/// column upstream does not set (on an update, and on an add's new row),
/// another track's cue, another table, a hot cue a pad move does not shift,
/// an update counter other than upstream's number: each is caught by its
/// own check.
#[test]
fn a_write_beside_upstreams_fails_the_read_back() {
    let on_comment = |body: &str| {
        format!(
            "CREATE TRIGGER beside AFTER UPDATE OF Comment ON djmdCue WHEN NEW.ID = '9001' \
             BEGIN {body}; END;"
        )
    };
    for (trigger, change, says) in [
        (
            on_comment("UPDATE djmdCue SET CueMicrosec = 7 WHERE ID = NEW.ID"),
            comment("9001", "Drop"),
            "is not as upstream's call leaves it",
        ),
        (
            on_comment("UPDATE djmdCue SET Comment = 'x' WHERE ID = '9007'"),
            comment("9001", "Drop"),
            "the other tracks' cue rows",
        ),
        (
            on_comment("UPDATE djmdContent SET rb_local_usn = 99999 WHERE ID = '10005'"),
            comment("9001", "Drop"),
            "another table moved",
        ),
        (
            "CREATE TRIGGER beside AFTER INSERT ON djmdCue \
             BEGIN UPDATE djmdCue SET CueMicrosec = 1 WHERE ID = NEW.ID; END;"
                .to_string(),
            add(BARE, CuePad::Hot('A'), 1000),
            "is not the row upstream's add writes: CueMicrosec integer:1 (not NULL)",
        ),
        (
            "CREATE TRIGGER beside AFTER UPDATE OF OutMsec ON djmdCue \
             BEGIN UPDATE djmdCue SET CueMicrosec = 1 WHERE ID = NEW.ID; END;"
                .to_string(),
            add_loop(BARE, CuePad::Memory, 1000, 2000, Some((4, 1))),
            "is not the row upstream's add writes: CueMicrosec integer:1 (not NULL)",
        ),
        (
            // D to C shifts nothing; the trigger moves A too.
            "CREATE TRIGGER beside AFTER UPDATE OF Kind ON djmdCue WHEN NEW.ID = '9003' \
             BEGIN UPDATE djmdCue SET Kind = 6 WHERE ID = '9001'; END;"
                .to_string(),
            pad("9003", 'C'),
            "track 10000's cue 9001 changed, though the edit does not write it",
        ),
        (
            "CREATE TRIGGER beside AFTER UPDATE OF int_1 ON agentRegistry \
             WHEN NEW.registry_id = 'localUpdateCount' \
             BEGIN UPDATE agentRegistry SET int_1 = NEW.int_1 + 5 \
             WHERE registry_id = 'localUpdateCount'; END;"
                .to_string(),
            comment("9001", "Drop"),
            "not upstream's update number",
        ),
    ] {
        let lib = fixture();
        raw_sql(&lib, &trigger);
        let f = cue_failed(edit_cue(&lib.master, &change, &cue_granted()));
        assert_eq!(f.error.kind, ErrorKind::Internal, "{}", f.error.message);
        assert!(f.library_changed);
        assert!(
            f.error.message.contains(says),
            "{says}: {}",
            f.error.message
        );
    }
}

/// A memory add matching a MEMORY entry whose id the index reads as 0 (not
/// a decimal below 2^32): that entry, `matched`, nothing called and nothing
/// written. The index lists it with no id; the outcome names its row's.
#[test]
fn a_match_on_an_entry_the_index_cannot_address() {
    for id in ["x8009", "4294967296"] {
        let lib = fixture();
        raw_sql(
            &lib,
            &format!(
                "INSERT INTO djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, \
                 ColorTableIndex, ActiveLoop, Comment, BeatLoopSize, rb_local_deleted, \
                 created_at, updated_at) VALUES ('{id}', '{BARE}', 5000, -1, 0, -1, 0, 0, '', \
                 0, 0, '2026-01-01', '2026-01-01');"
            ),
        );
        let change = add(BARE, CuePad::Memory, 5010);
        assert_eq!(dry_run(&lib, &change), CueCheck::Matches { cue: id.into() });
        let bytes = fs::read(&lib.master).unwrap();
        let e = cue_edited(edit_cue(&lib.master, &change, &cue_granted()));
        assert_eq!(
            (e.cue.as_str(), e.changed, e.matched, e.rows),
            (id, false, Some(true), 0)
        );
        let after = e.after.unwrap();
        assert_eq!((after.id.as_str(), after.position_ms), ("", 5000));
        assert_eq!(fs::read(&lib.master).unwrap(), bytes, "{id}: written");
    }
}

/// An update counter, or a highest `rb_local_usn` of a table upstream's
/// update number counts, not stored as an integer: upstream's call would
/// fail to number its write (before it writes). Refused first,
/// `invalid_value`, naming the column, by the dry run and the edit alike;
/// a call that writes nothing (an Active Loop in its state) does not need
/// the number and is still made.
#[test]
fn an_update_number_upstream_cannot_take_is_refused_first() {
    for (sql, says) in [
        (
            "UPDATE agentRegistry SET int_1 = 'x' WHERE registry_id = 'localUpdateCount';",
            "the update counter (agentRegistry.int_1 of localUpdateCount) is stored as text",
        ),
        (
            "UPDATE djmdContent SET rb_local_usn = 'x' WHERE ID = '10005';",
            "djmdContent's highest rb_local_usn is stored as text",
        ),
        (
            "DELETE FROM agentRegistry WHERE registry_id = 'localUpdateCount';",
            "agentRegistry has no localUpdateCount row",
        ),
    ] {
        let lib = fixture();
        raw_sql(&lib, sql);
        for change in [
            add(BARE, CuePad::Hot('A'), 1000),
            add_loop(BARE, CuePad::Memory, 1000, 2000, None),
            comment("9001", "Drop"),
            delete("9001"),
            pad("9003", 'A'),
        ] {
            let CueCheck::WouldRefuse { reason, message } = dry_run(&lib, &change) else {
                panic!("{sql} {change:?}: not refused by the check");
            };
            assert_eq!(reason, CueRefusalReason::InvalidValue);
            assert!(message.contains(says), "{message}");
            refuses(&lib, &change, CueRefusalReason::InvalidValue, says);
        }
        let e = edits(&lib, &active_loop("9006", true));
        assert_eq!((e.changed, e.rows), (false, 0));
    }
}

/// A comment upstream's app can send with a NUL inside is written and read
/// back as it is; `""` on a cue whose `Comment` is NULL is a change (it
/// writes `''`).
#[test]
fn a_comment_with_a_nul_and_a_null_comment() {
    let lib = fixture();
    let e = edits(&lib, &comment("9001", "a\0b"));
    assert_eq!(e.after.unwrap().comment, "a\0b");
    raw_sql(&lib, "UPDATE djmdCue SET Comment = NULL WHERE ID = '9002';");
    let change = comment("9002", "");
    let CueCheck::WouldWrite { written_again, .. } = dry_run(&lib, &change) else {
        panic!("not a write");
    };
    assert!(!written_again);
    let e = edits(&lib, &change);
    assert_eq!((e.changed, e.rows), (true, 1));
    assert_eq!(column(&cue_rows(&lib)["9002"], "Comment"), Some(""));
    let e = edits(&lib, &change);
    assert_eq!((e.changed, e.rows), (false, 1));
}

/// The outcome's JSON: an add, a pad move and an Active Loop change carry
/// their own fields only.
#[test]
fn the_outcome_names_each_changes_fields() {
    let lib = fixture();
    let keys = |e: &CueEdited| -> Vec<String> {
        let value = serde_json::to_value(rbx_sdk::CueOutcome::Edited(e.clone())).unwrap();
        let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    };
    let common = [
        "after",
        "before",
        "changed",
        "cue",
        "op",
        "overridden_checks",
        "rows",
        "schema_version",
        "status",
        "track",
    ];
    let with = |more: &[&str]| -> Vec<String> {
        let mut all: Vec<String> = common.iter().chain(more).map(ToString::to_string).collect();
        all.sort();
        all
    };
    assert_eq!(
        keys(&edits(&lib, &add(BARE, CuePad::Hot('A'), 10))),
        with(&[])
    );
    assert_eq!(
        keys(&edits(&lib, &add(BARE, CuePad::Memory, 10))),
        with(&["matched"])
    );
    assert_eq!(
        keys(&edits(
            &lib,
            &add_loop(BARE, CuePad::Hot('B'), 10, 20, None)
        )),
        with(&[])
    );
    assert_eq!(
        keys(&edits(&lib, &add_loop(BARE, CuePad::Memory, 30, 40, None))),
        with(&["matched"])
    );
    assert_eq!(keys(&edits(&lib, &pad("9003", 'C'))), with(&["shifted"]));
    let off = edits(&lib, &active_loop("9006", false));
    assert_eq!(keys(&off), with(&["active_loop_cleared"]));
    let value = serde_json::to_value(rbx_sdk::CueOutcome::Edited(off.clone())).unwrap();
    assert!(value["active_loop_cleared"].is_null());
    let back: rbx_sdk::CueOutcome = serde_json::from_value(value).unwrap();
    assert_eq!(back, rbx_sdk::CueOutcome::Edited(off));
    assert_eq!(keys(&edits(&lib, &delete("9001"))), with(&[]));
}
