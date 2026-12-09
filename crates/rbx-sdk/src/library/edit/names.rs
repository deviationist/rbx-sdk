//! Names an add has to get right: key names in the library's own notation,
//! and paths compared the way the file systems rekordbox runs on compare
//! them (duplicates, and folders the library spells another way).
//!
//! Pure functions over what the caller read; nothing here opens a library or
//! a file. The rules are `docs/library-edits.md` (*Keys*, *Duplicates and
//! spelling*).

// Used by `add_track` (feature `write`); built without it for its tests.
#![cfg_attr(not(feature = "write"), allow(dead_code))]

use std::collections::{BTreeMap, BTreeSet};

use unicode_normalization::UnicodeNormalization;

use super::model::{FolderSpelling, SpellingNote};
use crate::path_map::normalize;

// ------------------------------------------------------------------ text

/// What upstream's app trims off a name before it sends it (JavaScript's
/// `String.prototype.trim`: its white space and line terminators): Unicode
/// white space but U+0085, and U+FEFF. A playlist's name and a cue's
/// comment are each refused with it at either end.
pub(crate) fn trimmed_by_the_app(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

// ------------------------------------------------------------------ keys

/// A key as a pitch class and a mode: what two names are compared by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Key {
    /// The tonic, C = 0, rising by semitone.
    pub pitch: u8,
    pub minor: bool,
}

/// How a key name is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notation {
    /// `Am`, `F#`, `Bbm`.
    Classic,
    /// `8A`, `5B`.
    Camelot,
    /// `1m`, `1d`. Read, never written.
    OpenKey,
}

/// The Camelot wheel's minor keys, `1A` to `12A`, as pitch classes: the
/// circle of fifths from A flat minor.
const CAMELOT_MINOR: [u8; 12] = [8, 3, 10, 5, 0, 7, 2, 9, 4, 11, 6, 1];

/// rekordbox's own spelling, which upstream's analysis gives: flats, except
/// `F#`.
const DEFAULT_ROOTS: [&str; 12] = [
    "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
];

/// A Camelot (`8A`) or Open Key (`1m`) code: a number 1 to 12 and a letter.
fn wheel(text: &str) -> Option<(Key, Notation)> {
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
        "A" | "a" => (number, true, Notation::Camelot),
        "B" | "b" => (number, false, Notation::Camelot),
        // Open Key: 1m is A minor (Camelot 8A), 1d C major (8B).
        "m" | "M" => ((number + 6) % 12 + 1, true, Notation::OpenKey),
        "d" | "D" => ((number + 6) % 12 + 1, false, Notation::OpenKey),
        _ => return None,
    };
    let minor_pitch = CAMELOT_MINOR[camelot - 1];
    let pitch = if minor {
        minor_pitch
    } else {
        // The major key three semitones above its relative minor.
        (minor_pitch + 3) % 12
    };
    Some((Key { pitch, minor }, notation))
}

/// A classic name: a letter, accidentals, an optional mode word. Gives the
/// key and the length of the root (letter and accidentals) in bytes.
fn classic(text: &str) -> Option<(Key, usize)> {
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
    let pitch = u8::try_from(pitch.rem_euclid(12)).ok()?;
    Some((Key { pitch, minor }, root_end))
}

/// Parses a key name in any notation it reads: classic (sharps or flats),
/// Camelot or Open Key. Leading and trailing white space is ignored. `None`
/// for anything else: a wrong key is worse than none.
pub(crate) fn parse_key(name: &str) -> Option<(Key, Notation)> {
    let text = name.trim();
    if text.is_empty() {
        return None;
    }
    wheel(text).or_else(|| classic(text).map(|(key, _)| (key, Notation::Classic)))
}

/// The key's Camelot code (`8A`).
pub(crate) fn camelot_name(key: Key) -> String {
    let minor_pitch = if key.minor {
        key.pitch
    } else {
        (key.pitch + 9) % 12
    };
    let number = CAMELOT_MINOR
        .iter()
        .position(|&p| p == minor_pitch)
        .map_or(1, |at| at + 1);
    format!("{number}{}", if key.minor { 'A' } else { 'B' })
}

/// The key in rekordbox's own classic spelling (`Bbm`, `F#`): what upstream's
/// analysis names it.
pub(crate) fn default_classic_name(key: Key) -> String {
    let root = DEFAULT_ROOTS[usize::from(key.pitch % 12)];
    if key.minor {
        format!("{root}m")
    } else {
        root.to_string()
    }
}

/// One live `djmdKey` row and how many live tracks use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyRow {
    pub id: String,
    pub name: String,
    pub tracks: u64,
}

/// A library's `djmdKey` rows, read before the add.
#[derive(Debug, Clone, Default)]
pub(crate) struct LibraryKeys {
    pub rows: Vec<KeyRow>,
}

impl LibraryKeys {
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The library's notation: classic or Camelot, the one whose names more
    /// tracks use (rows count when no track uses either); classic on a tie
    /// and for an empty table.
    pub(crate) fn notation(&self) -> Notation {
        let mut tracks = [0_u64; 2];
        let mut rows = [0_u64; 2];
        for row in &self.rows {
            let at = match parse_key(&row.name) {
                Some((_, Notation::Classic)) => 0,
                Some((_, Notation::Camelot)) => 1,
                _ => continue,
            };
            tracks[at] += row.tracks;
            rows[at] += 1;
        }
        let (classic, camelot) = if tracks == [0, 0] {
            (rows[0], rows[1])
        } else {
            (tracks[0], tracks[1])
        };
        if camelot > classic {
            Notation::Camelot
        } else {
            Notation::Classic
        }
    }

    /// The library's classic spelling of a pitch (`A#` or `Bb`), from the
    /// classic names that hold it in either mode: the one most tracks use,
    /// then the most rows, then the first in order.
    fn spelling_of(&self, pitch: u8) -> Option<String> {
        let mut seen: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for row in &self.rows {
            let text = row.name.trim();
            if wheel(text).is_some() {
                continue;
            }
            if let Some((key, root_end)) = classic(text) {
                if key.pitch == pitch {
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

    /// The name a key is written as in this library: its Camelot code in a
    /// Camelot library; in a classic one the library's own spelling of the
    /// pitch when it has one, rekordbox's otherwise.
    pub(crate) fn name_for(&self, key: Key) -> String {
        match self.notation() {
            Notation::Camelot => camelot_name(key),
            Notation::Classic | Notation::OpenKey => match self.spelling_of(key.pitch) {
                Some(root) if key.minor => format!("{root}m"),
                Some(root) => root,
                None => default_classic_name(key),
            },
        }
    }

    /// The row a tag's key goes to: a row holding the same key in any
    /// notation, the one named in the library's notation first, then the
    /// one most tracks use, then the first in order. `None` when the library
    /// has the key in no notation (only then is a row made).
    pub(crate) fn row_holding(&self, key: Key) -> Option<&KeyRow> {
        let notation = self.notation();
        let mut best: Option<(&KeyRow, (bool, u64))> = None;
        for row in &self.rows {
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

    /// The row an analysed key goes to: a row with the same tonic and mode,
    /// whatever notation its name uses; of several, the one most tracks use,
    /// then one in the library's notation, then the first in order.
    pub(crate) fn row_for(&self, key: Key) -> Option<&KeyRow> {
        let notation = self.notation();
        let mut best: Option<(&KeyRow, (u64, bool))> = None;
        for row in &self.rows {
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
}

// ---------------------------------------------------- paths and spelling

/// A path as macOS and Windows file systems usually compare names: NFC,
/// then each character's lowercase mapping. Characters whose full folding
/// differs (`ß` and `ss`) are not equated.
pub(crate) fn fold(text: &str) -> String {
    text.nfc().flat_map(char::to_lowercase).collect()
}

/// The ids of the rows whose `FolderPath`, in normal form, NFC and
/// case-folded, equals `stored`'s. `rows` are `(id, FolderPath)` of live
/// rows; an empty path matches nothing.
pub(crate) fn duplicates(stored: &str, rows: &[(String, String)]) -> Vec<String> {
    let want = fold(&normalize(stored));
    if want.is_empty() {
        return Vec::new();
    }
    rows.iter()
        .filter(|(_, path)| !path.is_empty() && fold(&normalize(path)) == want)
        .map(|(id, _)| id.clone())
        .collect()
}

/// The folders of a path in normal form, from the root down, without the
/// file itself: `/a/b/c.mp3` gives `/a`, `/a/b`.
fn folders(path: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (at, c) in path.char_indices() {
        if c == '/' && at > 0 {
            out.push(&path[..at]);
        }
    }
    out
}

/// A folder path split after its last `/`: the parent with its trailing
/// `/` (`/` for a folder at the root, empty for a relative first folder),
/// and the folder's own name.
fn split_last(folder: &str) -> (&str, &str) {
    match folder.rfind('/') {
        Some(at) => (&folder[..=at], &folder[at + 1..]),
        None => ("", folder),
    }
}

/// The folders of `stored` that the library knows only by another spelling
/// (letter case, Unicode form), or `None`.
///
/// Walked from the root down, under the exact spelling of the stored path's
/// parents: a folder is reported when live rows have a folder with the same
/// parent (spelled exactly) whose name folds equal to its name, and none of
/// them spells the name exactly as the stored path does. Below a folder the
/// library spells differently, its rows are under that other spelling, so
/// only the shallowest difference is reported.
pub(crate) fn spelling_note(stored: &str, rows: &[(String, String)]) -> Option<SpellingNote> {
    // (exact parent, folded name) -> the exact names live rows use.
    let mut names: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for (_, path) in rows {
        let path = normalize(path);
        for folder in folders(&path) {
            let (parent, name) = split_last(folder);
            names
                .entry((parent.to_string(), fold(name)))
                .or_default()
                .insert(name.to_string());
        }
    }
    let stored = normalize(stored);
    let mut out = Vec::new();
    for folder in folders(&stored) {
        let (parent, name) = split_last(folder);
        let Some(spelled) = names.get(&(parent.to_string(), fold(name))) else {
            continue;
        };
        if spelled.contains(name) {
            continue;
        }
        let other: Vec<&String> = spelled.iter().collect();
        let letter_case = other
            .iter()
            .any(|s| s.nfc().collect::<String>() != name.nfc().collect::<String>());
        let unicode_form = other
            .iter()
            .any(|s| s.to_lowercase() != name.to_lowercase());
        let mut library: Vec<String> = other.iter().map(|s| format!("{parent}{s}")).collect();
        library.sort();
        out.push(FolderSpelling {
            folder: folder.to_string(),
            library,
            letter_case,
            unicode_form,
        });
    }
    if out.is_empty() {
        return None;
    }
    let list: Vec<&str> = out.iter().map(|f| f.folder.as_str()).collect();
    Some(SpellingNote {
        message: format!(
            "the library spells {} another way (letter case or Unicode form); the path is \
             stored as given",
            list.join(", ")
        ),
        folders: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(pitch: u8, minor: bool) -> Key {
        Key { pitch, minor }
    }

    #[test]
    fn every_notation_parses_to_the_same_key() {
        let a_minor = key(9, true);
        for name in [
            "Am", "am", " Am ", "A min", "Aminor", "A minor", "8A", "8a", "1m", "1M", "Bbbm",
            "G##m",
        ] {
            assert_eq!(parse_key(name).map(|k| k.0), Some(a_minor), "{name}");
        }
        let b_flat_minor = key(10, true);
        for name in ["Bbm", "A#m", "B♭m", "A♯m", "3A", "8m"] {
            assert_eq!(parse_key(name).map(|k| k.0), Some(b_flat_minor), "{name}");
        }
        let c_major = key(0, false);
        for name in ["C", "c", "Cmaj", "C major", "8B", "1d", "B#", "Dbb"] {
            assert_eq!(parse_key(name).map(|k| k.0), Some(c_major), "{name}");
        }
        for (name, notation) in [
            ("Am", Notation::Classic),
            ("8A", Notation::Camelot),
            ("12b", Notation::Camelot),
            ("1m", Notation::OpenKey),
            ("12d", Notation::OpenKey),
        ] {
            assert_eq!(parse_key(name).map(|k| k.1), Some(notation), "{name}");
        }
    }

    #[test]
    fn what_does_not_parse() {
        for name in [
            "",
            " ",
            "H",
            "Am/C",
            "0A",
            "13A",
            "8C",
            "A#x",
            "Amm",
            "o",
            "Off",
            "8",
            "1",
            "m",
            "Hm",
            "C# minor key",
            "AM",
        ] {
            assert_eq!(parse_key(name), None, "{name:?}");
        }
        // A bare letter is a major key.
        assert_eq!(parse_key("A").map(|k| k.0), Some(key(9, false)));
    }

    /// The Camelot wheel against upstream's analysis (`MusicalKey::camelot`):
    /// 1A is A flat minor, 1B is B major; every key round-trips.
    #[test]
    fn camelot_names_follow_the_wheel() {
        assert_eq!(camelot_name(key(8, true)), "1A");
        assert_eq!(camelot_name(key(11, false)), "1B");
        assert_eq!(camelot_name(key(9, true)), "8A");
        assert_eq!(camelot_name(key(0, false)), "8B");
        assert_eq!(camelot_name(key(3, true)), "2A");
        for pitch in 0..12 {
            for minor in [false, true] {
                let k = key(pitch, minor);
                assert_eq!(parse_key(&camelot_name(k)).map(|p| p.0), Some(k));
                assert_eq!(parse_key(&default_classic_name(k)).map(|p| p.0), Some(k));
                let musical = rbl_analysis::key::MusicalKey {
                    name: default_classic_name(k),
                    tonic: pitch,
                    minor,
                };
                assert_eq!(camelot_name(k), musical.camelot(), "{k:?}");
            }
        }
        // Open Key against Camelot, the whole wheel.
        for n in 1..=12_usize {
            let open_minor = parse_key(&format!("{n}m")).unwrap().0;
            let open_major = parse_key(&format!("{n}d")).unwrap().0;
            let camelot = (n + 6) % 12 + 1;
            assert_eq!(camelot_name(open_minor), format!("{camelot}A"));
            assert_eq!(camelot_name(open_major), format!("{camelot}B"));
        }
    }

    #[test]
    fn the_default_spelling_is_rekordboxs() {
        assert_eq!(default_classic_name(key(10, true)), "Bbm");
        assert_eq!(default_classic_name(key(6, false)), "F#");
        assert_eq!(default_classic_name(key(1, true)), "Dbm");
        assert_eq!(default_classic_name(key(9, true)), "Am");
    }

    fn rows(names: &[(&str, u64)]) -> LibraryKeys {
        LibraryKeys {
            rows: names
                .iter()
                .enumerate()
                .map(|(i, (name, tracks))| KeyRow {
                    id: (i + 1).to_string(),
                    name: (*name).to_string(),
                    tracks: *tracks,
                })
                .collect(),
        }
    }

    #[test]
    fn the_notation_is_the_one_most_tracks_use() {
        assert_eq!(rows(&[]).notation(), Notation::Classic);
        assert_eq!(rows(&[("Am", 3), ("8A", 2)]).notation(), Notation::Classic);
        assert_eq!(
            rows(&[("Am", 1), ("8A", 2), ("5B", 2)]).notation(),
            Notation::Camelot
        );
        // A tie is classic.
        assert_eq!(rows(&[("Am", 2), ("8A", 2)]).notation(), Notation::Classic);
        // No track on any row: the rows count.
        assert_eq!(
            rows(&[("8A", 0), ("5B", 0), ("Am", 0)]).notation(),
            Notation::Camelot
        );
        // Open Key and names that do not parse count for neither.
        assert_eq!(
            rows(&[("1m", 9), ("junk", 9), ("8A", 1)]).notation(),
            Notation::Camelot
        );
    }

    #[test]
    fn a_new_name_is_written_in_the_librarys_notation_and_spelling() {
        let b_flat_minor = key(10, true);
        // Classic, no spelling of the pitch: rekordbox's.
        assert_eq!(rows(&[("Am", 1)]).name_for(b_flat_minor), "Bbm");
        // Classic, the library spells the pitch with a sharp (in either mode).
        assert_eq!(rows(&[("A#", 1), ("Am", 4)]).name_for(b_flat_minor), "A#m");
        assert_eq!(rows(&[("A#", 1), ("Am", 4)]).name_for(key(10, false)), "A#");
        // Both spellings: the one more tracks use.
        assert_eq!(rows(&[("A#", 1), ("Bbm", 3)]).name_for(b_flat_minor), "Bbm");
        // Camelot.
        assert_eq!(rows(&[("8A", 3), ("Am", 1)]).name_for(b_flat_minor), "3A");
        // Empty: classic, rekordbox's spelling.
        assert_eq!(rows(&[]).name_for(b_flat_minor), "Bbm");
    }

    #[test]
    fn a_tags_key_goes_to_the_librarys_row_in_its_own_notation_first() {
        let a_minor = key(9, true);
        // The library's notation first, whatever the track counts.
        let camelot = rows(&[("Am", 1), ("8A", 9), ("5B", 3)]);
        assert_eq!(camelot.row_holding(a_minor).unwrap().name, "8A");
        let classic = rows(&[("Am", 1), ("8A", 2), ("Em", 9)]);
        assert_eq!(classic.row_holding(a_minor).unwrap().name, "Am");
        // In the other notation when it is the only row of the key.
        assert_eq!(
            rows(&[("Am", 4), ("3A", 1)])
                .row_holding(key(10, true))
                .unwrap()
                .name,
            "3A"
        );
        // Of two in the library's notation, the one more tracks use.
        assert_eq!(
            rows(&[("A#m", 1), ("Bbm", 3), ("Em", 1)])
                .row_holding(key(10, true))
                .unwrap()
                .name,
            "Bbm"
        );
        assert!(rows(&[("Em", 1)]).row_holding(a_minor).is_none());
    }

    #[test]
    fn an_analysed_key_goes_to_a_row_of_the_same_key_in_any_notation() {
        let a_minor = key(9, true);
        assert_eq!(rows(&[("8A", 1)]).row_for(a_minor).unwrap().name, "8A");
        assert_eq!(rows(&[("Am", 1)]).row_for(a_minor).unwrap().name, "Am");
        // Several: the one most tracks use.
        assert_eq!(
            rows(&[("Am", 1), ("8A", 5)]).row_for(a_minor).unwrap().name,
            "8A"
        );
        // A tie: the library's notation.
        assert_eq!(
            rows(&[("8A", 2), ("Am", 2), ("Em", 9)])
                .row_for(a_minor)
                .unwrap()
                .name,
            "Am"
        );
        // Sharps and flats are the same key.
        assert_eq!(
            rows(&[("A#m", 1)]).row_for(key(10, true)).unwrap().name,
            "A#m"
        );
        assert!(rows(&[("Em", 1)]).row_for(a_minor).is_none());
        assert!(rows(&[]).row_for(a_minor).is_none());
    }

    // --------------------------------------------------------- paths

    fn live(paths: &[&str]) -> Vec<(String, String)> {
        paths
            .iter()
            .enumerate()
            .map(|(i, p)| ((10_000 + i).to_string(), (*p).to_string()))
            .collect()
    }

    #[test]
    fn duplicates_compare_in_normal_form_nfc_and_case_folded() {
        let nfc = "/m/Caf\u{e9}/a.wav";
        let nfd = "/m/Cafe\u{301}/a.wav";
        let rows = live(&["/m/x/A.WAV", nfd, "", "/m//y/./b.wav"]);
        assert_eq!(duplicates("/m/x/a.wav", &rows), ["10000"]);
        assert_eq!(duplicates(nfc, &rows), ["10001"]);
        assert_eq!(duplicates("/M/CAFÉ/A.wav", &rows), ["10001"]);
        assert_eq!(duplicates("/m/y/b.wav", &rows), ["10003"]);
        let none: [String; 0] = [];
        assert_eq!(duplicates("/m/x/b.wav", &rows), none);
        assert_eq!(duplicates("", &rows), none);
        // Full folding is not done: `ß` is not `ss`.
        assert_eq!(
            duplicates("/m/stra\u{df}e.wav", &live(&["/m/strasse.wav"])),
            none
        );
    }

    #[test]
    fn spelling_reports_the_shallowest_folder_spelled_another_way() {
        let nfc = "Caf\u{e9}";
        let nfd = "Cafe\u{301}";
        let rows = live(&[
            &format!("/Music/{nfd}/one.wav"),
            "/Music/Rock/two.wav",
            "/music/Rock/three.wav",
        ]);
        // A spelling the library uses (it has both `/Music` and `/music`):
        // nothing.
        assert_eq!(spelling_note("/Music/Rock/new.wav", &rows), None);
        assert_eq!(spelling_note("/music/Rock/new.wav", &rows), None);
        // A new folder: nothing to compare with.
        assert_eq!(spelling_note("/Music/Jazz/new.wav", &rows), None);
        // The Unicode form.
        let note = spelling_note(&format!("/Music/{nfc}/new.wav"), &rows).unwrap();
        assert_eq!(note.folders.len(), 1);
        let f = &note.folders[0];
        assert_eq!(f.folder, format!("/Music/{nfc}"));
        assert_eq!(f.library, [format!("/Music/{nfd}")]);
        assert!(f.unicode_form && !f.letter_case, "{f:?}");
        // Letter case, at the root's child: reported once, not again below.
        let note = spelling_note("/MUSIC/Rock/new.wav", &rows).unwrap();
        assert_eq!(note.folders.len(), 1, "{note:?}");
        let f = &note.folders[0];
        assert_eq!(f.folder, "/MUSIC");
        assert_eq!(f.library, ["/Music", "/music"]);
        assert!(f.letter_case && !f.unicode_form, "{f:?}");
        // Both at once.
        let note = spelling_note("/Music/CAF\u{c9}/x.wav", &rows).unwrap();
        let f = &note.folders[0];
        assert!(f.letter_case && f.unicode_form, "{f:?}");
        assert!(note.message.contains("/Music/CAF"), "{}", note.message);
        // The file name alone differing is not a folder spelling.
        assert_eq!(spelling_note("/Music/Rock/TWO.wav", &rows), None);
    }
}
