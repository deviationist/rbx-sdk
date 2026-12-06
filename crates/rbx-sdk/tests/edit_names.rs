//! Keys on an add: the analysed key in the library's own notation (and in
//! upstream's own names, `analysed_key`), and a key tag new to the library
//! made as a row in that notation, with no extra `djmdKey` row in any case.
//! Feature `write`; fixture libraries and generated audio in temp folders.
#![cfg(feature = "write")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod edit_common;

use std::path::{Path, PathBuf};

use edit_common::{
    add_track, added, click_a_minor_wav, granted, key_names, library, refused, row_only, Lib,
};
use rbx_sdk::testing::id3_raw::{mp3_with_tag, Tag};
use rbx_sdk::testing::LibrarySpec;
use rbx_sdk::{AddRefusalReason, AnalysedKey, KeyNoteReason};

/// The default library with its tracks' keys taken from `keys` in turn.
fn keyed(keys: &[&str]) -> LibrarySpec {
    let mut spec = LibrarySpec::default();
    for (i, track) in spec.tracks.iter_mut().enumerate() {
        track.key = Some(keys[i % keys.len()].to_string());
    }
    spec
}

const CLASSIC: [&str; 4] = ["Am", "Gm", "Dm", "Em"];
const CAMELOT: [&str; 4] = ["8A", "6A", "7A", "9A"];
/// The same keys in Open Key (`1m` is A minor).
const OPEN_KEY: [&str; 4] = ["1m", "11m", "12m", "2m"];

/// Upstream's own names for the key of the file at `path`: its decoder,
/// its detection as the add's key step runs it, and the names its
/// `MusicalKey` gives (`name`, `camelot()`), the pair its app writes into a
/// file's key tag after an analysis.
fn upstream_names(path: &Path) -> AnalysedKey {
    let audio = rbl_audio::decode_mono(path, None).unwrap();
    let key = rbl_analysis::key::detect_key(&audio.samples, audio.sample_rate).unwrap();
    AnalysedKey {
        camelot: key.camelot(),
        classic: key.name,
    }
}

/// An MP3 whose ID3 `TKEY` says `key`.
fn tagged(lib: &Lib, name: &str, key: &str) -> PathBuf {
    mp3_with_tag(&lib.audio, name, &Tag::new(4).text("TKEY", key)).unwrap()
}

/// The names after, against the names before plus `new`.
fn rows_are(lib: &Lib, before: &[String], new: &[&str]) {
    let mut want: Vec<String> = before.to_vec();
    want.extend(new.iter().map(ToString::to_string));
    want.sort();
    let after = key_names(&lib.copy());
    assert_eq!(after, want);
    let mut distinct = after.clone();
    distinct.dedup();
    assert_eq!(distinct, after, "a key name appears twice");
}

// ------------------------------------------------------- analysed keys

#[test]
fn an_analysed_key_goes_to_the_row_of_the_same_key_in_any_notation() {
    for (keys, want) in [(&CLASSIC, "Am"), (&CAMELOT, "8A")] {
        let lib = library(&keyed(keys));
        let before = key_names(&lib.copy());
        let local = click_a_minor_wav(&lib.audio.join("am.wav"), 120.0, 20.0);
        let a = added(add_track(&lib.master, &local, &granted(None)));
        assert_eq!(a.key.as_deref(), Some(want), "{keys:?}: {a:?}");
        assert_eq!(a.key_note, None);
        rows_are(&lib, &before, &[]);
        let row = lib.copy().row_snapshot(&a.id).unwrap();
        assert_eq!(row.key_name.as_deref(), Some(want));
    }
}

/// `key` is the row's name, in whatever notation the row uses;
/// `analysed_key` is upstream's own names for the key found, whatever the
/// row is called.
#[test]
fn the_analysed_key_is_upstreams_names_whatever_the_row_is_called() {
    for (keys, row) in [(&CLASSIC, "Am"), (&CAMELOT, "8A"), (&OPEN_KEY, "1m")] {
        let lib = library(&keyed(keys));
        let local = click_a_minor_wav(&lib.audio.join("am.wav"), 120.0, 20.0);
        let a = added(add_track(&lib.master, &local, &granted(None)));
        assert_eq!(a.key.as_deref(), Some(row), "{keys:?}: {a:?}");
        let names = a.analysed_key.unwrap();
        assert_eq!(names, upstream_names(&local), "{keys:?}");
        if *keys != CLASSIC {
            assert_ne!(names.classic, row, "{keys:?}");
        }
    }
}

#[test]
fn an_analysed_key_with_no_row_is_left_out_and_said_why() {
    let lib = library(&keyed(&["Gm", "Dm", "Em"]));
    let before = key_names(&lib.copy());
    let local = click_a_minor_wav(&lib.audio.join("am.wav"), 120.0, 20.0);
    let a = added(add_track(&lib.master, &local, &granted(None)));
    assert_eq!(a.key, None);
    let note = a.key_note.unwrap();
    assert_eq!(note.reason, KeyNoteReason::NoMatchingRow);
    assert_eq!(note.detected.as_deref(), Some("Am"));
    // The analysis found the key, so its names are there with no row.
    let names = a.analysed_key.unwrap();
    assert_eq!(names, upstream_names(&local));
    assert_eq!(note.detected, Some(names.classic));
    rows_are(&lib, &before, &[]);
}

#[test]
fn an_empty_key_table_gets_the_analysed_name() {
    let mut spec = LibrarySpec::default();
    for track in &mut spec.tracks {
        track.key = None;
    }
    let lib = library(&spec);
    assert_eq!(key_names(&lib.copy()), Vec::<String>::new());
    let local = click_a_minor_wav(&lib.audio.join("am.wav"), 120.0, 20.0);
    let a = added(add_track(&lib.master, &local, &granted(None)));
    assert_eq!(a.key.as_deref(), Some("Am"));
    assert_eq!(key_names(&lib.copy()), ["Am"]);
}

// ------------------------------------------------------------ key tags

/// One tag case: the library, the tag, the key the track ends on, and the
/// rows added.
fn tag_case(keys: &[&str], tag: &str, want: &str, new_rows: &[&str]) {
    let lib = library(&keyed(keys));
    let before = key_names(&lib.copy());
    let local = tagged(&lib, "keyed.mp3", tag);
    let a = added(add_track(&lib.master, &local, &row_only(None)));
    assert_eq!(a.key.as_deref(), Some(want), "{keys:?}, tag {tag}: {a:?}");
    rows_are(&lib, &before, new_rows);
}

#[test]
fn a_tag_naming_an_existing_row_uses_it() {
    tag_case(&CLASSIC, "Am", "Am", &[]);
    tag_case(&CAMELOT, "8A", "8A", &[]);
}

#[test]
fn a_key_new_to_the_library_gets_one_row_in_its_notation() {
    // Classic, written as the library would.
    tag_case(&CLASSIC, "Bbm", "Bbm", &["Bbm"]);
    // Classic, written with a sharp: rekordbox's spelling, the library
    // having none of its own for the pitch.
    tag_case(&CLASSIC, "A#m", "Bbm", &["Bbm"]);
    // Classic, the library spells the pitch with a sharp (in a major key).
    tag_case(&["Am", "Gm", "A#"], "Bbm", "A#m", &["A#m"]);
    // Camelot, from a classic tag and from a Camelot one.
    tag_case(&CAMELOT, "Bbm", "3A", &["3A"]);
    tag_case(&CAMELOT, "3A", "3A", &["3A"]);
    // Open Key is read and written in the library's notation.
    tag_case(&CAMELOT, "8m", "3A", &["3A"]);
}

#[test]
fn the_same_key_in_another_notation_uses_the_existing_row() {
    tag_case(&CLASSIC, "8A", "Am", &[]);
    tag_case(&CLASSIC, "1m", "Am", &[]);
    tag_case(&CAMELOT, "Am", "8A", &[]);
    tag_case(&["Am", "A#m"], "Bbm", "A#m", &[]);
    tag_case(&["8A", "3A"], "A#m", "3A", &[]);
}

/// The tag names a row the library has in the other notation, and the
/// library has no row of that key in its own: the track stays on the row
/// the tag named, and no row is made (a row is made only for a missing key).
#[test]
fn a_tag_naming_the_only_row_of_its_key_stays_on_it_in_any_notation() {
    tag_case(&["Am", "Gm", "Dm", "3A"], "3A", "3A", &[]);
    tag_case(&["Am", "Gm", "Dm", "3A"], "Bbm", "3A", &[]);
    tag_case(&CAMELOT_AND_BBM, "Bbm", "Bbm", &[]);
}

const CAMELOT_AND_BBM: [&str; 4] = ["8A", "6A", "7A", "Bbm"];

/// Two rows of one key, `Am` on one track and `8A` on the rest (a Camelot
/// library): a tag `Am` names the `Am` row, and the track goes to `8A`, the
/// row in the library's notation. `Am` is kept: it was there before.
#[test]
fn of_two_rows_of_the_key_the_one_in_the_librarys_notation_wins() {
    let mut spec = keyed(&["8A"]);
    spec.tracks[0].key = Some("Am".into());
    let lib = library(&spec);
    let before = key_names(&lib.copy());
    assert_eq!(before, ["8A", "Am"]);
    let local = tagged(&lib, "am.mp3", "Am");
    let a = added(add_track(&lib.master, &local, &row_only(None)));
    assert_eq!(a.key.as_deref(), Some("8A"));
    rows_are(&lib, &before, &[]);
}

#[test]
fn a_tag_that_is_not_a_key_is_refused_before_anything_is_written() {
    let lib = library(&keyed(&CLASSIC));
    let before = lib.state();
    for (n, tag) in ["Am/C", "o", "13A", "H"].into_iter().enumerate() {
        let local = tagged(&lib, &format!("bad{n}.mp3"), tag);
        let r = refused(add_track(&lib.master, &local, &row_only(None)));
        assert_eq!(
            r.reason,
            AddRefusalReason::UnreadableTagKey,
            "{tag}: {}",
            r.message
        );
    }
    assert_eq!(lib.state(), before);
}

/// The analysed key has no row and the tag's key does: the track keeps the
/// tag's key, and the note says so rather than "no key".
#[test]
fn the_key_note_never_contradicts_the_key_written() {
    let lib = library(&keyed(&["Gm", "Dm", "Em", "Bbm"]));
    let before = key_names(&lib.copy());
    let samples = edit_common::click_a_minor_samples(120.0, 20.0);
    let aiff = Tag::new(4)
        .text("TKEY", "Bbm")
        .in_aiff(&edit_common::aiff_bytes(&samples));
    let local = lib.audio.join("tagged.aiff");
    std::fs::write(&local, aiff).unwrap();
    let a = added(add_track(&lib.master, &local, &granted(None)));
    assert_eq!(a.key.as_deref(), Some("Bbm"));
    let note = a.key_note.unwrap();
    assert_eq!(note.reason, KeyNoteReason::NoMatchingRow);
    assert_eq!(note.detected.as_deref(), Some("Am"));
    assert!(
        note.message.contains("keeps the key its tag gave, Bbm"),
        "{}",
        note.message
    );
    assert!(
        !note.message.contains("no key is written"),
        "{}",
        note.message
    );
    rows_are(&lib, &before, &[]);
    // Without a tag, the same note ends in "no key is written".
    let bare = click_a_minor_wav(&lib.audio.join("bare.wav"), 120.0, 20.0);
    let b = added(add_track(&lib.master, &bare, &granted(None)));
    assert_eq!(b.key, None);
    assert!(b.key_note.unwrap().message.ends_with("no key is written"));
}

/// A tag key and an analysed key on one add (an AIFF, whose ID3 chunk
/// carries the tag): the import makes the tag's row in the library's
/// notation, then the analysis points the track at its own key's row.
#[test]
fn a_key_tag_and_an_analysed_key_together() {
    let lib = library(&keyed(&CLASSIC));
    let before = key_names(&lib.copy());
    let samples = edit_common::click_a_minor_samples(120.0, 20.0);
    let aiff = Tag::new(4)
        .text("TKEY", "Bbm")
        .in_aiff(&edit_common::aiff_bytes(&samples));
    let local = lib.audio.join("both.aiff");
    std::fs::write(&local, aiff).unwrap();
    let a = added(add_track(&lib.master, &local, &granted(None)));
    assert_eq!(a.key.as_deref(), Some("Am"), "{a:?}");
    rows_are(&lib, &before, &["Bbm"]);
}
