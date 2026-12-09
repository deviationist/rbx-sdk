//! `cues`, `cue` and `cue-survey`: the SDK's cue read and `edit_cue` on a
//! working copy, so `cues.sh` edits a track's cues as rb does, and reads
//! them (`docs/library-edits.md`, *Cues*).
//!
//! `cues --id <track>` lists the track's cues (`LibraryCopy::cues`) through
//! a private copy; `cues --cue <id>` reads one cue with its track
//! (`LibraryCopy::cue`). `cue <op> ...` makes one `edit_cue` call: `add`,
//! `loop`, `pad`, `color`, `comment`, `active-loop` or `delete`. Every input is a flag; a
//! value the SDK refuses (a letter past `P`, a hot colour outside the
//! picker, a comment with a line break) is passed to it as given, so the
//! refusal is the SDK's. `cue-survey` reads every live track's cues and its
//! `djmdCue` rows as stored, and reports where they read differently and
//! which tracks hold two live hot cues on one pad, with the hot cue picker
//! (`hot_cue_colors`): a read, for a copy of a real library as much as for
//! a fixture.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rbx_sdk::library::TableDump;
use rbx_sdk::{
    edit_cue, hot_cue_colors, AccessMode, BeatLoop, CueChange, CueInfo, CueInfoKind, CueOutcome,
    CuePad, EditCueOptions, LibraryCopy, LibraryError,
};
use serde_json::{json, Value};

use crate::{open, passphrase, print, shown, Args, ERROR, NO, YES};

/// The operations of `cue`, as the command line names them.
const OPS: [&str; 7] = [
    "add",
    "loop",
    "pad",
    "color",
    "comment",
    "active-loop",
    "delete",
];

/// The flags of `cue` an operation takes, besides `--db` and
/// `--passphrase-file`.
fn shape(op: &str) -> Option<&'static [&'static str]> {
    Some(match op {
        "add" => &["--id", "--pad", "--at"],
        "loop" => &["--id", "--pad", "--in", "--out", "--beats"],
        "pad" => &["--cue", "--pad"],
        "color" => &["--cue", "--color"],
        "comment" => &["--cue", "--comment"],
        "active-loop" => &["--cue", "--state"],
        "delete" => &["--cue"],
        _ => return None,
    })
}

/// The flags of `cue` given on this command line.
fn given(args: &Args) -> Vec<&'static str> {
    let mut out = Vec::new();
    for (flag, there) in [
        ("--id", args.id.is_some()),
        ("--cue", args.cue.is_some()),
        ("--pad", args.pad.is_some()),
        ("--at", args.at.is_some()),
        ("--in", args.in_ms.is_some()),
        ("--out", args.out_ms.is_some()),
        ("--beats", args.beats.is_some()),
        ("--color", args.color.is_some()),
        ("--comment", args.comment.is_some()),
        ("--state", args.state.is_some()),
    ] {
        if there {
            out.push(flag);
        }
    }
    out
}

/// `--pad`: `memory`, or one letter, passed as given (the SDK refuses a
/// letter past `P`).
fn pad_of(text: &str) -> Result<CuePad, String> {
    if text == "memory" {
        return Ok(CuePad::Memory);
    }
    letter_of(text).map(CuePad::Hot)
}

/// One character, whatever it is: the SDK says whether it is a pad.
fn letter_of(text: &str) -> Result<char, String> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(c),
        _ => Err(format!(
            "--pad wants memory or one letter (A to P), not `{text}`"
        )),
    }
}

/// `--color`: `none`, or a number from 0 to 255 as given (the SDK says
/// whether it is one of the cue's).
fn color_of(text: &str) -> Result<Option<u8>, String> {
    if text == "none" {
        return Ok(None);
    }
    text.parse()
        .map(Some)
        .map_err(|_| format!("--color wants none or a number from 0 to 255, not `{text}`"))
}

/// `--in` or `--out`: whole milliseconds.
fn ms_of(flag: &str, text: &str) -> Result<u32, String> {
    text.parse()
        .map_err(|_| format!("{flag} wants whole milliseconds from 0 below 2^32, not `{text}`"))
}

/// `--beats`: `n` for `(n, 1)`, `a/b` for `(a, b)`, each below 2^16, passed
/// as given (the SDK takes only `(n, 1)` and `(1, n)`, with no 0).
fn beats_of(text: &str) -> Result<BeatLoop, String> {
    let (numerator, denominator) = text.split_once('/').unwrap_or((text, "1"));
    match (numerator.parse(), denominator.parse()) {
        (Ok(numerator), Ok(denominator)) => Ok(BeatLoop {
            numerator,
            denominator,
        }),
        _ => Err(format!(
            "--beats wants n or a/b, whole numbers below 65536, not `{text}`"
        )),
    }
}

/// The change a command line asks for. Every flag is one of its
/// operation's, and the ones it needs are there.
fn change(args: &Args) -> Result<CueChange, String> {
    let (op, rest) = args
        .rest
        .split_first()
        .ok_or_else(|| format!("cue needs an operation: one of {}", OPS.join(", ")))?;
    let flags = shape(op).ok_or_else(|| {
        format!(
            "cue has no operation `{op}` (the operations: {})",
            OPS.join(", ")
        )
    })?;
    if let Some(flag) = given(args).into_iter().find(|f| !flags.contains(f)) {
        return Err(format!("cue {op} takes no flag `{flag}`"));
    }
    if !rest.is_empty() {
        return Err(format!("cue {op} takes no other argument"));
    }
    let need = |value: &Option<String>, flag: &str| {
        value
            .clone()
            .ok_or_else(|| format!("cue {op} needs {flag}"))
    };
    let cue = || need(&args.cue, "--cue");
    Ok(match op.as_str() {
        "add" => CueChange::Add {
            track: need(&args.id, "--id")?,
            pad: pad_of(&need(&args.pad, "--pad")?)?,
            position_ms: {
                let at = args.at.ok_or("cue add needs --at <milliseconds>")?;
                u32::try_from(at).map_err(|_| format!("--at {at} is past 2^32 ms"))?
            },
        },
        "loop" => CueChange::AddLoop {
            track: need(&args.id, "--id")?,
            pad: pad_of(&need(&args.pad, "--pad")?)?,
            in_ms: ms_of("--in", &need(&args.in_ms, "--in")?)?,
            out_ms: ms_of("--out", &need(&args.out_ms, "--out")?)?,
            beats: args.beats.as_deref().map(beats_of).transpose()?,
        },
        "pad" => CueChange::Pad {
            cue: cue()?,
            pad: letter_of(&need(&args.pad, "--pad")?)?,
        },
        "color" => CueChange::Color {
            cue: cue()?,
            color: color_of(&need(&args.color, "--color")?)?,
        },
        "comment" => CueChange::Comment {
            cue: cue()?,
            comment: need(&args.comment, "--comment (it may be empty)")?,
        },
        "active-loop" => CueChange::ActiveLoop {
            cue: cue()?,
            on: match need(&args.state, "--state on|off")?.as_str() {
                "on" => true,
                "off" => false,
                other => return Err(format!("--state wants on or off, not `{other}`")),
            },
        },
        _ => CueChange::Delete { cue: cue()? },
    })
}

/// The command line's shape: `cue`'s change, `cues`' track.
pub fn check(command: &str, args: &Args) -> Result<(), String> {
    match command {
        "cue" => change(args).map(|_| ()),
        "cues" => {
            if args.id.is_some() == args.cue.is_some() {
                return Err("cues needs --id <track> or --cue <cue id>, one of them".into());
            }
            if !args.rest.is_empty() {
                return Err("cues takes no other argument".into());
            }
            Ok(())
        }
        _ => {
            if !args.rest.is_empty() {
                return Err(format!("{command} takes no other argument"));
            }
            Ok(())
        }
    }
}

/// `cue <op> ...`: one `edit_cue` call.
pub fn run(args: &Args, db: &Path) -> Result<u8, String> {
    let change = change(args)?;
    let options = EditCueOptions {
        // A change to the working copy the scripts made. `edit_cue` itself
        // refuses anything that is not such a copy.
        access: AccessMode::ReadWrite,
        passphrase: passphrase(args)?,
        // The dev tool never overrides the write checks.
        override_write_checks: false,
    };
    let outcome = edit_cue(db, &change, &options);
    let code = code_of(&outcome);
    print(&json!({
        "db": shown(db),
        "op": change.op().as_str(),
        "outcome": serde_json::to_value(&outcome).map_err(|e| e.to_string())?,
    }));
    Ok(code)
}

/// Edited (changed or not, a memory add matched) is yes; refused is no;
/// failed is an error.
fn code_of(outcome: &CueOutcome) -> u8 {
    match outcome {
        CueOutcome::Edited(_) => YES,
        CueOutcome::Refused(_) => NO,
        CueOutcome::Failed(_) => ERROR,
    }
}

/// `cues --id <track>`: the track's cues. No live track with that id is no
/// (1); a read that fails, an error.
pub fn list(args: &Args, db: &Path) -> Result<u8, String> {
    let library = open(db, passphrase(args)?.as_deref())?;
    if let Some(cue) = args.cue.as_deref() {
        return one(&library, db, cue);
    }
    let id = args.id.as_deref().unwrap_or_default();
    match library.cues(id) {
        Ok(cues) => {
            print(&json!({
                "db": shown(db),
                "track": id,
                "cues": serde_json::to_value(&cues).map_err(|e| e.to_string())?,
            }));
            Ok(YES)
        }
        Err(LibraryError::UnknownTrack(_)) => {
            print(&json!({ "db": shown(db), "track": id, "error": format!("no live track {id}") }));
            Ok(NO)
        }
        Err(e) => Err(format!("cues of {id}: {e}")),
    }
}

/// `cues --cue <id>`: one live cue of a live track, with its track
/// (`LibraryCopy::cue`); none is no (1), with `track` and `info` null.
fn one(library: &LibraryCopy, db: &Path, cue: &str) -> Result<u8, String> {
    let found = library.cue(cue).map_err(|e| format!("cue {cue}: {e}"))?;
    let (track, info) = found.map_or((None, None), |(track, info)| (Some(track), Some(info)));
    print(&json!({
        "db": shown(db),
        "cue": cue,
        "track": track,
        "info": serde_json::to_value(&info).map_err(|e| e.to_string())?,
    }));
    Ok(if info.is_some() { YES } else { NO })
}

/// The track's cues for `readback`: the list, or the read's error.
pub fn readback(library: &LibraryCopy, id: &str) -> Result<Value, String> {
    library
        .cues(id)
        .map_err(|e| e.to_string())
        .and_then(|cues| serde_json::to_value(&cues).map_err(|e| e.to_string()))
}

// ---- the survey -------------------------------------------------------------

/// One `djmdCue` row as stored, by the columns the survey compares.
#[derive(Debug, Default)]
struct Stored {
    id: Option<String>,
    track: Option<String>,
    live: bool,
    kind: Option<String>,
    in_ms: Option<String>,
    out_ms: Option<String>,
    color: Option<String>,
    color_table: Option<String>,
    comment: Option<String>,
}

/// A column's text as a number, as SQLite's own text of it gives one (an
/// integer, or a real with nothing after the point).
fn number(text: Option<&str>) -> Option<i64> {
    let text = text?;
    text.parse::<i64>().ok().or_else(|| {
        let f: f64 = text.parse().ok()?;
        #[allow(clippy::cast_possible_truncation)]
        (f.fract() == 0.0 && f.abs() < 9.0e15).then_some(f as i64)
    })
}

/// A table's rows as column-name maps.
fn rows_of(table: &TableDump) -> Vec<BTreeMap<&str, Option<&str>>> {
    table
        .rows
        .iter()
        .map(|row| {
            table
                .columns
                .iter()
                .map(String::as_str)
                .zip(row.iter().map(Option::as_deref))
                .collect()
        })
        .collect()
}

fn stored_rows(tables: &[TableDump]) -> Vec<Stored> {
    let Some(table) = tables.iter().find(|t| t.name == "djmdCue") else {
        return Vec::new();
    };
    rows_of(table)
        .into_iter()
        .map(|r| {
            let text = |c: &str| r.get(c).copied().flatten().map(str::to_string);
            Stored {
                id: text("ID"),
                track: text("ContentID"),
                live: number(r.get("rb_local_deleted").copied().flatten()).unwrap_or(0) == 0,
                kind: text("Kind"),
                in_ms: text("InMsec"),
                out_ms: text("OutMsec"),
                color: text("Color"),
                color_table: text("ColorTableIndex"),
                comment: text("Comment"),
            }
        })
        .collect()
}

/// The live tracks' ids, as `djmdContent` stores them.
fn live_tracks(tables: &[TableDump]) -> BTreeSet<String> {
    tables
        .iter()
        .find(|t| t.name == "djmdContent")
        .map(|t| {
            rows_of(t)
                .into_iter()
                .filter(|r| number(r.get("rb_local_deleted").copied().flatten()).unwrap_or(0) == 0)
                .filter_map(|r| r.get("ID").copied().flatten().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// A hot cue's pad by its `Kind`: 1 to 3 are `A` to `C`, 5 to 17 `D` to
/// `P` (4 is the Active Loop).
fn pad_of_kind(kind: i64) -> Option<char> {
    let index = match kind {
        1..=3 => kind - 1,
        5..=17 => kind - 2,
        _ => return None,
    };
    u8::try_from(index).ok().map(|i| char::from(b'A' + i))
}

/// Where a cue as the read gives it and its row as stored say different
/// things: `(column, stored, read)`.
fn differences(row: &Stored, cue: &CueInfo) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    let mut differ = |column: &'static str, stored: String, read: String| {
        if stored != read {
            out.push((column, stored, read));
        }
    };
    let kind = number(row.kind.as_deref());
    let memory = matches!(kind, Some(0 | 4));
    differ(
        "Kind",
        format!(
            "{} ({})",
            row.kind.as_deref().unwrap_or("NULL"),
            if memory { "memory" } else { "hot" }
        ),
        format!(
            "{} ({})",
            row.kind.as_deref().unwrap_or("NULL"),
            cue.kind.as_str()
        ),
    );
    differ(
        "pad",
        format!("{:?}", kind.and_then(pad_of_kind)),
        format!("{:?}", cue.pad),
    );
    differ(
        "active_loop",
        (kind == Some(4)).to_string(),
        cue.active_loop.to_string(),
    );
    differ(
        "InMsec",
        number(row.in_ms.as_deref()).unwrap_or(0).max(0).to_string(),
        cue.position_ms.to_string(),
    );
    differ(
        "OutMsec",
        format!("{:?}", number(row.out_ms.as_deref()).filter(|&v| v > 0)),
        format!("{:?}", cue.end_ms.map(i64::from)),
    );
    let color = if memory {
        number(row.color.as_deref()).filter(|v| (0..=7).contains(v))
    } else {
        number(row.color_table.as_deref()).filter(|&v| v != 0)
    };
    differ(
        if memory { "Color" } else { "ColorTableIndex" },
        format!("{color:?}"),
        format!("{:?}", cue.color.map(i64::from)),
    );
    differ(
        "Comment",
        row.comment.clone().unwrap_or_default(),
        cue.comment.clone(),
    );
    out
}

/// Where a track's cues as read and its live rows as stored say different
/// things, one entry per difference; and a count that differs.
fn track_differences(rows: &[&Stored], cues: &[CueInfo]) -> Vec<Value> {
    let read: BTreeMap<&str, &CueInfo> = cues
        .iter()
        .filter(|c| !c.id.is_empty())
        .map(|c| (c.id.as_str(), c))
        .collect();
    let mut diffs = Vec::new();
    for row in rows {
        let id = row.id.as_deref().unwrap_or("");
        match read.get(id) {
            Some(cue) => {
                for (column, was, is) in differences(row, cue) {
                    diffs.push(json!({ "cue": id, "column": column, "stored": was, "read": is }));
                }
            }
            None if id.parse::<u32>().is_ok_and(|n| n > 0) => {
                diffs.push(json!({ "cue": id, "column": "-", "stored": "a live row", "read": "not listed" }));
            }
            None => {}
        }
    }
    if cues.len() != rows.len() {
        diffs.push(json!({
            "cue": "-", "column": "count",
            "stored": rows.len().to_string(), "read": cues.len().to_string(),
        }));
    }
    diffs
}

/// The pads that hold two live hot cues or more, each with its cues.
fn shared_pads(cues: &[CueInfo]) -> Vec<Value> {
    let mut pads: BTreeMap<char, Vec<&str>> = BTreeMap::new();
    for cue in cues {
        if let (CueInfoKind::Hot, Some(pad)) = (cue.kind, cue.pad) {
            pads.entry(pad).or_default().push(cue.id.as_str());
        }
    }
    pads.into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(pad, ids)| json!({ "pad": pad.to_string(), "cues": ids }))
        .collect()
}

/// `cue-survey`: every live track with live `djmdCue` rows, its cues read
/// (`LibraryCopy::cues`) and compared with its rows as stored; the tracks
/// whose live hot cues share a pad; and an id no `djmdCue` row has, live or
/// not (from 2^32 - 1 down), for a step that names a cue no row has. Reads
/// only, through a private copy. Exit 0 once read, whatever it found.
pub fn survey(args: &Args, db: &Path) -> Result<u8, String> {
    let library = open(db, passphrase(args)?.as_deref())?;
    let tables = library
        .tables()
        .map_err(|e| format!("cannot read the tables: {e}"))?;
    let stored = stored_rows(&tables);
    let live = live_tracks(&tables);
    let taken: BTreeSet<&str> = stored.iter().filter_map(|r| r.id.as_deref()).collect();
    let unknown = (1..=u32::MAX)
        .rev()
        .map(|n| n.to_string())
        .find(|n| !taken.contains(n.as_str()))
        .unwrap_or_default();
    let mut by_track: BTreeMap<&str, Vec<&Stored>> = BTreeMap::new();
    for row in stored.iter().filter(|r| r.live) {
        if let Some(track) = row.track.as_deref().filter(|t| live.contains(*t)) {
            by_track.entry(track).or_default().push(row);
        }
    }
    let mut code = YES;
    let (mut cues_read, mut hot, mut memory, mut loops) = (0_usize, 0_usize, 0_usize, 0_usize);
    let mut unaddressable = 0_usize;
    let mut found = Vec::new();
    let mut shared = Vec::new();
    let mut unread = Vec::new();
    for (track, rows) in &by_track {
        let cues = match library.cues(track) {
            Ok(cues) => cues,
            Err(e) => {
                // A track the library reads cannot address (an id not in its
                // own decimal spelling) is listed, not an error.
                if !matches!(e, LibraryError::UnknownTrack(_)) {
                    code = ERROR;
                }
                unread.push(json!({ "track": track, "error": e.to_string() }));
                continue;
            }
        };
        cues_read += cues.len();
        for cue in &cues {
            match cue.kind {
                CueInfoKind::Memory => memory += 1,
                _ => hot += 1,
            }
            if cue.end_ms.is_some() {
                loops += 1;
            }
        }
        unaddressable += cues.iter().filter(|c| c.id.is_empty()).count();
        let diffs = track_differences(rows, &cues);
        if !diffs.is_empty() {
            found.push(json!({ "track": track, "differences": diffs }));
        }
        let two = shared_pads(&cues);
        if !two.is_empty() {
            shared.push(json!({ "track": track, "pads": two }));
        }
    }
    print(&json!({
        "db": shown(db),
        "tracks_with_cues": by_track.len(),
        "cue_rows": by_track.values().map(Vec::len).sum::<usize>(),
        "cues_read": cues_read,
        "hot": hot,
        "memory": memory,
        "loops": loops,
        "unaddressable": unaddressable,
        "unread": unread,
        "differences": found,
        "tracks_with_shared_pads": shared.len(),
        "shared_pads": shared,
        "unknown_cue_id": unknown,
        "hot_cue_colors": serde_json::to_value(hot_cue_colors()).map_err(|e| e.to_string())?,
    }));
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    fn asked(items: &[&str]) -> CueChange {
        change(&parse("cue", &argv(items)).unwrap()).unwrap()
    }

    #[test]
    fn each_operation_becomes_its_change() {
        assert_eq!(
            asked(&["--db", "x", "add", "--id", "7", "--pad", "memory", "--at", "1500", "--json"]),
            CueChange::Add {
                track: "7".into(),
                pad: CuePad::Memory,
                position_ms: 1500
            }
        );
        // A letter past P is passed on: the refusal is the SDK's.
        assert_eq!(
            asked(&["--db", "x", "add", "--id", "7", "--pad", "q", "--at", "0"]),
            CueChange::Add {
                track: "7".into(),
                pad: CuePad::Hot('q'),
                position_ms: 0
            }
        );
        assert_eq!(
            asked(&["--db", "x", "pad", "--cue", "9", "--pad", "A"]),
            CueChange::Pad {
                cue: "9".into(),
                pad: 'A'
            }
        );
        assert_eq!(
            asked(&["--db", "x", "color", "--cue", "9", "--color", "21"]),
            CueChange::Color {
                cue: "9".into(),
                color: Some(21)
            }
        );
        assert_eq!(
            asked(&["--db", "x", "color", "--cue", "9", "--color", "none"]),
            CueChange::Color {
                cue: "9".into(),
                color: None
            }
        );
        assert_eq!(
            asked(&["--db", "x", "comment", "--cue", "9", "--comment", "a\nb"]),
            CueChange::Comment {
                cue: "9".into(),
                comment: "a\nb".into()
            }
        );
        assert_eq!(
            asked(&["--db", "x", "comment", "--cue", "9", "--comment", ""]),
            CueChange::Comment {
                cue: "9".into(),
                comment: String::new()
            }
        );
        assert_eq!(
            asked(&["--db", "x", "active-loop", "--cue", "9", "--state", "off"]),
            CueChange::ActiveLoop {
                cue: "9".into(),
                on: false
            }
        );
        assert_eq!(
            asked(&["--db", "x", "delete", "--cue", "9"]),
            CueChange::Delete { cue: "9".into() }
        );
    }

    #[test]
    fn a_loop_takes_its_ends_and_beats() {
        assert_eq!(
            asked(&[
                "--db", "x", "loop", "--id", "7", "--pad", "C", "--in", "1000", "--out", "3000",
                "--beats", "4"
            ]),
            CueChange::AddLoop {
                track: "7".into(),
                pad: CuePad::Hot('C'),
                in_ms: 1000,
                out_ms: 3000,
                beats: Some(BeatLoop {
                    numerator: 4,
                    denominator: 1
                })
            }
        );
        // A pair the SDK refuses is passed on as given; no --beats is none.
        assert_eq!(
            asked(&[
                "--db", "x", "loop", "--id", "7", "--pad", "memory", "--in", "1000", "--out",
                "1000", "--beats", "3/2"
            ]),
            CueChange::AddLoop {
                track: "7".into(),
                pad: CuePad::Memory,
                in_ms: 1000,
                out_ms: 1000,
                beats: Some(BeatLoop {
                    numerator: 3,
                    denominator: 2
                })
            }
        );
        assert_eq!(
            asked(&[
                "--db", "x", "loop", "--id", "7", "--pad", "memory", "--in", "0", "--out", "5"
            ]),
            CueChange::AddLoop {
                track: "7".into(),
                pad: CuePad::Memory,
                in_ms: 0,
                out_ms: 5,
                beats: None
            }
        );
    }

    #[test]
    fn a_flag_belongs_to_its_operation() {
        for bad in [
            &["--db", "x"][..],
            &["--db", "x", "loop", "--id", "7", "--pad", "A", "--in", "0"],
            &["--db", "x", "loop", "--id", "7", "--pad", "A", "--out", "9"],
            &[
                "--db", "x", "loop", "--id", "7", "--pad", "A", "--in", "x", "--out", "9",
            ],
            &[
                "--db", "x", "loop", "--id", "7", "--pad", "A", "--in", "0", "--out", "9",
                "--beats", "1/x",
            ],
            &[
                "--db", "x", "loop", "--id", "7", "--pad", "A", "--in", "0", "--out", "9",
                "--beats", "65536",
            ],
            &[
                "--db", "x", "loop", "--id", "7", "--pad", "A", "--in", "0", "--out", "9", "--at",
                "0",
            ],
            &[
                "--db", "x", "add", "--id", "7", "--pad", "A", "--at", "0", "--beats", "4",
            ],
            &["--db", "x", "move", "--cue", "9"],
            &["add", "--id", "7", "--pad", "A", "--at", "0"],
            &["--db", "x", "add", "--pad", "A", "--at", "0"],
            &["--db", "x", "add", "--id", "7", "--at", "0"],
            &["--db", "x", "add", "--id", "7", "--pad", "A"],
            &["--db", "x", "add", "--id", "7", "--pad", "AB", "--at", "0"],
            &["--db", "x", "add", "--id", "7", "--pad", "", "--at", "0"],
            &["--db", "x", "add", "--id", "7", "--pad", "A", "--at", "-1"],
            &[
                "--db",
                "x",
                "add",
                "--id",
                "7",
                "--pad",
                "A",
                "--at",
                "4294967296",
            ],
            &[
                "--db", "x", "add", "--id", "7", "--pad", "A", "--at", "0", "--cue", "9",
            ],
            &[
                "--db", "x", "add", "--id", "7", "--pad", "A", "--at", "0", "extra",
            ],
            &["--db", "x", "pad", "--cue", "9"],
            &["--db", "x", "pad", "--pad", "A"],
            &["--db", "x", "pad", "--cue", "9", "--pad", "memory"],
            &["--db", "x", "color", "--cue", "9"],
            &["--db", "x", "color", "--cue", "9", "--color", "256"],
            &["--db", "x", "color", "--cue", "9", "--color", "red"],
            &["--db", "x", "comment", "--cue", "9"],
            &[
                "--db",
                "x",
                "comment",
                "--cue",
                "9",
                "--comment",
                "a",
                "--color",
                "1",
            ],
            &["--db", "x", "active-loop", "--cue", "9"],
            &["--db", "x", "active-loop", "--cue", "9", "--state", "yes"],
            &["--db", "x", "delete"],
            &["--db", "x", "delete", "--cue", "9", "--id", "7"],
            &["--db", "x", "delete", "--cue", "9", "--path-map", "a=b"],
        ] {
            assert!(parse("cue", &argv(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_reads_take_a_library() {
        let a = parse("cues", &argv(&["--db", "x", "--id", "7", "--json"])).unwrap();
        assert_eq!(a.id.as_deref(), Some("7"));
        assert!(parse("cues", &argv(&["--db", "x"])).is_err(), "--id");
        let c = parse("cues", &argv(&["--db", "x", "--cue", "9"])).unwrap();
        assert_eq!(c.cue.as_deref(), Some("9"));
        assert!(
            parse("cues", &argv(&["--db", "x", "--id", "7", "--cue", "9"])).is_err(),
            "one of them"
        );
        assert!(parse("cues", &argv(&["--id", "7"])).is_err(), "--db");
        assert!(parse("cues", &argv(&["--db", "x", "--id", "7", "8"])).is_err());
        assert!(parse("cue-survey", &argv(&["--db", "x", "--json"])).is_ok());
        assert!(parse("cue-survey", &argv(&[])).is_err(), "--db");
        assert!(parse("cue-survey", &argv(&["--db", "x", "--id", "7"])).is_err());
        assert!(parse("cue-survey", &argv(&["--db", "x", "7"])).is_err());
    }

    #[test]
    fn a_pad_by_its_kind() {
        let pads: String = [1, 2, 3, 5, 6, 17]
            .iter()
            .filter_map(|&k| pad_of_kind(k))
            .collect();
        assert_eq!(pads, "ABCDEP");
        for kind in [0, 4, 18, -1] {
            assert_eq!(pad_of_kind(kind), None, "{kind}");
        }
    }

    #[test]
    fn a_stored_number_as_sqlite_spells_it() {
        assert_eq!(number(Some("12")), Some(12));
        assert_eq!(number(Some("-1")), Some(-1));
        assert_eq!(number(Some("3.0")), Some(3));
        assert_eq!(number(Some("3.5")), None);
        assert_eq!(number(Some("x")), None);
        assert_eq!(number(None), None);
    }

    #[test]
    fn a_row_and_its_read_compared() {
        let row = Stored {
            id: Some("9".into()),
            track: Some("7".into()),
            live: true,
            kind: Some("5".into()),
            in_ms: Some("4000".into()),
            out_ms: Some("-1".into()),
            color: Some("-1".into()),
            color_table: Some("22".into()),
            comment: None,
        };
        let mut cue = CueInfo {
            schema_version: 1,
            id: "9".into(),
            kind: CueInfoKind::Hot,
            pad: Some('D'),
            position_ms: 4000,
            end_ms: None,
            active_loop: false,
            beats: None,
            color: Some(22),
            color_name: None,
            color_rgb: None,
            comment: String::new(),
        };
        assert_eq!(differences(&row, &cue), []);
        cue.pad = Some('C');
        cue.comment = "x".into();
        let columns: Vec<&str> = differences(&row, &cue).iter().map(|d| d.0).collect();
        assert_eq!(columns, ["pad", "Comment"]);
    }
}
