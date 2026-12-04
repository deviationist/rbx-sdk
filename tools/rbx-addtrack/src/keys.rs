//! `keys`: a library's `djmdKey` rows, the live tracks on each, its
//! notation, and which of the 24 keys it has in no notation. The acceptance
//! picks its key track from it.
//!
//! The names are read as the SDK reads them (`docs/library-edits.md`,
//! *Keys*): classic (sharps or flats), Camelot, Open Key; the library's
//! notation is the one whose names more live tracks use (the rows count when
//! no track uses either), classic on a tie and for an empty table. For each
//! key: the name a new row gets (`name`), the row a key tag goes to
//! (`holding`) and the row an analysed key goes to (`analysed`). The SDK's
//! parser is private; the end-to-end test holds the two together (the key
//! track must end on the row this predicts).

use std::collections::BTreeMap;
use std::path::Path;

use rbx_sdk::library::TableDump;
use rbx_sdk::LibraryCopy;
use serde_json::{json, Value};

use crate::YES;

/// The Camelot wheel's minor keys, `1A` to `12A`, as pitch classes.
const CAMELOT_MINOR: [u8; 12] = [8, 3, 10, 5, 0, 7, 2, 9, 4, 11, 6, 1];
/// rekordbox's own classic spelling: flats, except `F#`.
const ROOTS: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];

/// A pitch class (C = 0) and a mode.
pub type Key = (u8, bool);

/// `classic`, `camelot` or `open_key`, and the key; `None` for a name that
/// is not a key.
pub fn parse_key(name: &str) -> Option<(Key, &'static str)> {
    let text = name.trim();
    wheel(text).or_else(|| classic(text).map(|key| (key, "classic")))
}

fn wheel(text: &str) -> Option<(Key, &'static str)> {
    let split = text.len().checked_sub(1)?;
    let (digits, letter) = (text.get(..split)?, text.get(split..)?);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: usize = digits.parse().ok()?;
    if !(1..=12).contains(&number) {
        return None;
    }
    let (camelot, minor, notation) = match letter {
        "A" | "a" => (number, true, "camelot"),
        "B" | "b" => (number, false, "camelot"),
        "m" | "M" => ((number + 6) % 12 + 1, true, "open_key"),
        "d" | "D" => ((number + 6) % 12 + 1, false, "open_key"),
        _ => return None,
    };
    let minor_pitch = CAMELOT_MINOR[camelot - 1];
    let pitch = if minor {
        minor_pitch
    } else {
        (minor_pitch + 3) % 12
    };
    Some(((pitch, minor), notation))
}

fn classic(text: &str) -> Option<Key> {
    let mut chars = text.char_indices();
    let (_, letter) = chars.next()?;
    let mut pitch: i16 = match letter.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut root_end = letter.len_utf8();
    for (at, c) in chars {
        match c {
            '#' | '♯' => pitch += 1,
            'b' | '♭' => pitch -= 1,
            _ => break,
        }
        root_end = at + c.len_utf8();
    }
    let minor = match text[root_end..].trim_start() {
        "" | "maj" | "major" | "Major" => false,
        "m" | "min" | "minor" | "Minor" => true,
        _ => return None,
    };
    Some((u8::try_from(pitch.rem_euclid(12)).ok()?, minor))
}

pub fn camelot_name((pitch, minor): Key) -> String {
    let minor_pitch = if minor { pitch } else { (pitch + 9) % 12 };
    let number = CAMELOT_MINOR
        .iter()
        .position(|&p| p == minor_pitch)
        .map_or(1, |at| at + 1);
    format!("{number}{}", if minor { 'A' } else { 'B' })
}

pub fn classic_name((pitch, minor): Key) -> String {
    let root = ROOTS[usize::from(pitch % 12)];
    if minor {
        format!("{root}m")
    } else {
        root.to_string()
    }
}

fn table<'a>(tables: &'a [TableDump], name: &str) -> Option<&'a TableDump> {
    tables.iter().find(|t| t.name == name)
}

fn column(table: &TableDump, name: &str) -> Option<usize> {
    table.columns.iter().position(|c| c == name)
}

/// Whether `rb_local_deleted` says live, as the SDK's `rb_local_deleted = 0`
/// reads it: compared as a number, and NULL (or text that is not a number)
/// is not 0.
#[allow(clippy::float_cmp)] // exact, as SQLite compares
pub fn live_value(value: Option<&str>) -> bool {
    value
        .and_then(|v| v.trim().parse::<f64>().ok())
        .is_some_and(|x| x == 0.0)
}

/// A row is live by [`live_value`]; a table without the column has only live
/// rows.
fn live(table: &TableDump, row: &[Option<String>]) -> bool {
    column(table, "rb_local_deleted")
        .is_none_or(|at| live_value(row.get(at).and_then(Option::as_deref)))
}

/// One `djmdKey` row.
struct Row {
    id: String,
    name: String,
    tracks: u64,
}

fn read_rows(tables: &[TableDump]) -> Result<Vec<Row>, String> {
    let keys = table(tables, "djmdKey").ok_or("the library has no djmdKey table")?;
    let content = table(tables, "djmdContent").ok_or("the library has no djmdContent table")?;
    let (Some(id_at), Some(name_at)) = (column(keys, "ID"), column(keys, "ScaleName")) else {
        return Err("djmdKey has no ID or ScaleName column".into());
    };
    let key_at = column(content, "KeyID").ok_or("djmdContent has no KeyID column")?;
    let mut used: BTreeMap<String, u64> = BTreeMap::new();
    for row in content.rows.iter().filter(|r| live(content, r)) {
        if let Some(Some(id)) = row.get(key_at) {
            *used.entry(id.clone()).or_default() += 1;
        }
    }
    Ok(keys
        .rows
        .iter()
        .filter(|r| live(keys, r))
        .filter_map(|r| {
            let id = r.get(id_at).cloned().flatten()?;
            let name = r.get(name_at).cloned().flatten().unwrap_or_default();
            let tracks = used.get(&id).copied().unwrap_or(0);
            Some(Row { id, name, tracks })
        })
        .collect())
}

/// classic or camelot, by the rule in the module docs.
fn notation(rows: &[Row]) -> &'static str {
    let (mut tracks, mut count) = ([0_u64; 2], [0_u64; 2]);
    for row in rows {
        let at = match parse_key(&row.name) {
            Some((_, "classic")) => 0,
            Some((_, "camelot")) => 1,
            _ => continue,
        };
        tracks[at] += row.tracks;
        count[at] += 1;
    }
    let (classic, camelot) = if tracks == [0, 0] {
        (count[0], count[1])
    } else {
        (tracks[0], tracks[1])
    };
    if camelot > classic {
        "camelot"
    } else {
        "classic"
    }
}

/// The library's classic spelling of a pitch (`A#` or `Bb`), from its
/// classic names in either mode: the one most tracks use, then the most rows,
/// then the first in order.
fn spelling_of(rows: &[Row], pitch: u8) -> Option<String> {
    let mut seen: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for row in rows {
        let text = row.name.trim();
        if wheel(text).is_some() {
            continue;
        }
        if let Some(((p, _), root_end)) = classic(text).map(|k| (k, root_len(text))) {
            if p == pitch {
                let entry = seen.entry(text[..root_end].to_string()).or_default();
                entry.0 += row.tracks;
                entry.1 += 1;
            }
        }
    }
    seen.into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(root, _)| root)
}

/// The length of a classic name's root (letter and accidentals) in bytes.
fn root_len(text: &str) -> usize {
    let mut end = 0;
    for (at, c) in text.char_indices() {
        if at == 0 || matches!(c, '#' | '♯' | 'b' | '♭') {
            end = at + c.len_utf8();
        } else {
            break;
        }
    }
    end
}

/// The name a key is written as in this library (`N`): its Camelot code in
/// a Camelot library; in a classic one the library's spelling of the pitch
/// when it has one, rekordbox's otherwise.
fn name_for(rows: &[Row], notation: &str, key: Key) -> String {
    if notation == "camelot" {
        return camelot_name(key);
    }
    match spelling_of(rows, key.0) {
        Some(root) if key.1 => format!("{root}m"),
        Some(root) => root,
        None => classic_name(key),
    }
}

/// The row a tag's key goes to: one holding the key in any notation, the
/// one named in the library's notation first, then the one most tracks use,
/// then the first in order.
fn row_holding<'a>(rows: &'a [Row], notation: &str, key: Key) -> Option<&'a Row> {
    let mut best: Option<(&Row, (bool, u64))> = None;
    for row in rows {
        let Some((found, written)) = parse_key(&row.name) else {
            continue;
        };
        if found != key {
            continue;
        }
        let rank = (written == notation, row.tracks);
        if best.as_ref().is_none_or(|(_, held)| rank > *held) {
            best = Some((row, rank));
        }
    }
    best.map(|(row, _)| row)
}

/// The row an analysed key goes to: one with the same tonic and mode in any
/// notation; of several, the one most tracks use, then one in the library's
/// notation, then the first in order.
fn row_for<'a>(rows: &'a [Row], notation: &str, key: Key) -> Option<&'a Row> {
    let mut best: Option<(&Row, (u64, bool))> = None;
    for row in rows {
        let Some((found, written)) = parse_key(&row.name) else {
            continue;
        };
        if found != key {
            continue;
        }
        let rank = (row.tracks, written == notation);
        if best.as_ref().is_none_or(|(_, held)| rank > *held) {
            best = Some((row, rank));
        }
    }
    best.map(|(row, _)| row)
}

pub fn run(library: &LibraryCopy, db: &Path) -> Result<u8, String> {
    let tables = library
        .tables()
        .map_err(|e| format!("cannot read the tables: {e}"))?;
    let rows = read_rows(&tables)?;
    drop(tables);
    let notation = notation(&rows);
    let listed: Vec<Value> = rows
        .iter()
        .map(|row| {
            let parsed = parse_key(&row.name);
            json!({
                "id": row.id,
                "name": row.name,
                "tracks": row.tracks,
                "notation": parsed.map(|(_, n)| n),
                "classic": parsed.map(|(k, _)| classic_name(k)),
                "camelot": parsed.map(|(k, _)| camelot_name(k)),
            })
        })
        .collect();
    let mut keys = Vec::new();
    for pitch in 0..12_u8 {
        for minor in [true, false] {
            let key = (pitch, minor);
            let held_by = rows
                .iter()
                .filter(|r| parse_key(&r.name).is_some_and(|(k, _)| k == key))
                .count();
            keys.push(json!({
                "pitch": pitch,
                "minor": minor,
                "rows": held_by,
                "classic": classic_name(key),
                "camelot": camelot_name(key),
                "name": name_for(&rows, notation, key),
                "holding": row_holding(&rows, notation, key)
                    .map(|r| json!({ "id": r.id, "name": r.name })),
                "analysed": row_for(&rows, notation, key)
                    .map(|r| json!({ "id": r.id, "name": r.name })),
            }));
        }
    }
    crate::print(&json!({
        "db": crate::shown(db),
        "notation": notation,
        "rows": listed,
        "keys": keys,
    }));
    Ok(YES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_null_rb_local_deleted_is_not_live() {
        assert!(live_value(Some("0")));
        assert!(live_value(Some("0.0")));
        assert!(!live_value(None));
        assert!(!live_value(Some("1")));
        assert!(!live_value(Some("x")));
        let t = TableDump {
            name: "t".into(),
            columns: vec!["ID".into(), "rb_local_deleted".into()],
            rows: vec![],
        };
        assert!(!live(&t, &[Some("1".into()), None]));
        assert!(live(&t, &[Some("1".into()), Some("0".into())]));
        let bare = TableDump {
            name: "t".into(),
            columns: vec!["ID".into()],
            rows: vec![],
        };
        assert!(live(&bare, &[Some("1".into())]));
    }

    #[test]
    fn names_in_every_notation() {
        assert_eq!(parse_key("Am"), Some(((9, true), "classic")));
        assert_eq!(parse_key("A#m"), parse_key("Bbm"));
        assert_eq!(parse_key("8A"), Some(((9, true), "camelot")));
        assert_eq!(parse_key("8B"), Some(((0, false), "camelot")));
        assert_eq!(parse_key("1m"), Some(((9, true), "open_key")));
        assert_eq!(parse_key("1d"), Some(((0, false), "open_key")));
        assert_eq!(parse_key("13A"), None);
        assert_eq!(parse_key("H"), None);
        for pitch in 0..12 {
            for minor in [true, false] {
                let key = (pitch, minor);
                assert_eq!(parse_key(&camelot_name(key)).map(|(k, _)| k), Some(key));
                assert_eq!(parse_key(&classic_name(key)).map(|(k, _)| k), Some(key));
            }
        }
    }

    #[test]
    fn the_notation_most_tracks_use() {
        let row = |name: &str, tracks| Row {
            id: String::new(),
            name: name.into(),
            tracks,
        };
        assert_eq!(notation(&[]), "classic");
        assert_eq!(
            notation(&[row("8A", 0), row("Am", 0), row("9A", 0)]),
            "camelot"
        );
        assert_eq!(
            notation(&[row("8A", 1), row("Am", 2), row("9A", 0)]),
            "classic"
        );
        assert_eq!(notation(&[row("8A", 1), row("Am", 1)]), "classic");
    }

    #[test]
    fn names_in_the_librarys_notation_and_spelling() {
        let row = |name: &str, tracks| Row {
            id: name.into(),
            name: name.into(),
            tracks,
        };
        let rows = [row("A#", 2), row("Bb", 1), row("Am", 3)];
        assert_eq!(name_for(&rows, "classic", (10, true)), "A#m");
        assert_eq!(name_for(&rows, "classic", (1, false)), "Db");
        assert_eq!(name_for(&rows, "camelot", (9, true)), "8A");
        let rows = [row("8A", 1), row("Am", 5)];
        assert_eq!(row_holding(&rows, "camelot", (9, true)).unwrap().name, "8A");
        assert_eq!(row_holding(&rows, "classic", (9, true)).unwrap().name, "Am");
        assert!(row_holding(&rows, "classic", (0, true)).is_none());
        // A tag goes to the library's notation first, an analysed key to the
        // row most tracks use.
        let rows = [row("8A", 1), row("Am", 5)];
        assert_eq!(row_holding(&rows, "camelot", (9, true)).unwrap().name, "8A");
        assert_eq!(row_for(&rows, "camelot", (9, true)).unwrap().name, "Am");
    }
}
