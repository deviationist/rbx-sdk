//! `edit_track` on fixture libraries: every field written and read back,
//! the same value again, each empty value, lookup rows, keys, the analysis
//! lock (written again when it holds), the refusals (each leaving the copy's
//! bytes as they were), the target guards and the library in use, the path
//! map, and what an edit may change. After every write the copy is reopened
//! and `quick_check` passes. Feature `write`; every library is generated in
//! a temp folder.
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
    edit_granted, edit_refused, edit_track, edited, library, lookup_id, rows_by_id, set,
    tables_but, Lib,
};
use rbx_sdk::library::AnalysisState;
use rbx_sdk::testing::{fixture_sql, with_apps_running, LibrarySpec};
use rbx_sdk::{
    EditField, EditRefusalReason, EditTrackOptions, FieldValue, LibraryCopy, RunningApp,
    TrackQuery, TrackSummary, EDIT_SCHEMA_VERSION,
};

/// "Deep Current": Alpha, Dawn, House, Lab One, 8A, one star, Pink, track 2,
/// disc 1, 2002, played once, no comment.
const TRACK: &str = "10001";

/// A value as an outcome holds it (`None` is no value).
#[allow(clippy::unnecessary_wraps)]
fn text(t: &str) -> Option<FieldValue> {
    Some(FieldValue::Text(t.into()))
}

/// A number as an outcome holds it.
#[allow(clippy::unnecessary_wraps)]
fn int(n: i64) -> Option<FieldValue> {
    Some(FieldValue::Integer(n))
}

/// One case: the field, the value, the field shown before and after, and
/// the column as stored after (`None` for a reference: its lookup row's id,
/// read after the edit).
type Case = (
    EditField,
    &'static str,
    Option<FieldValue>,
    Option<FieldValue>,
    Option<FieldValue>,
);

/// The track's raw `djmdContent` row.
fn row(copy: &LibraryCopy, id: &str) -> BTreeMap<String, Option<String>> {
    rows_by_id(copy, "djmdContent").remove(id).unwrap()
}

/// The library still opens: a fresh private copy passes `quick_check`.
fn still_opens(lib: &Lib) -> LibraryCopy {
    let copy = lib.copy();
    assert_eq!(copy.quick_check().unwrap(), ["ok"]);
    copy
}

/// A reference column's expected stored value: the id of the live lookup
/// row of that name.
fn reference(copy: &LibraryCopy, table: &str, name: &str) -> FieldValue {
    FieldValue::Text(lookup_id(copy, table, "Name", name).unwrap())
}

/// The track's details as JSON: the object a field's name is a key of.
fn details_json(copy: &LibraryCopy) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::to_value(copy.track(TRACK).unwrap()).unwrap() {
        serde_json::Value::Object(map) => map,
        other => panic!("the details are not an object: {other}"),
    }
}

/// What the details show for `field`: the key of its name, or for the
/// analysis lock `analysis.locked`, as the edit gives it (`1` or `0`).
fn detail(
    details: &serde_json::Map<String, serde_json::Value>,
    field: EditField,
) -> Option<serde_json::Value> {
    if field == EditField::AnalysisLock {
        let locked = details.get("analysis")?.get("locked")?.as_bool()?;
        return Some(serde_json::Value::from(i64::from(locked)));
    }
    details.get(field.as_str()).cloned()
}

/// A row's `rb_local_usn`, as a number.
fn usn(row: &BTreeMap<String, Option<String>>) -> i64 {
    row["rb_local_usn"].as_deref().unwrap().parse().unwrap()
}

/// `agentRegistry.localUpdateCount`.
fn counter(copy: &LibraryCopy) -> i64 {
    rows_by_id_any(copy, "agentRegistry", "registry_id")["localUpdateCount"]["int_1"]
        .as_deref()
        .unwrap()
        .parse()
        .unwrap()
}

fn live_rows(copy: &LibraryCopy, table: &str) -> usize {
    rows_by_id(copy, table)
        .values()
        .filter(|r| r["rb_local_deleted"].as_deref() != Some("1"))
        .count()
}

#[test]
fn every_field_is_written_and_read_back() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let start = lib.copy();
    let am = lookup_id(&start, "djmdKey", "ScaleName", "Am").unwrap();
    let cases: Vec<Case> = vec![
        (
            EditField::Artist,
            "Bravo",
            text("Alpha"),
            text("Bravo"),
            None,
        ),
        (
            EditField::Album,
            "Brand New Album",
            text("Dawn"),
            text("Brand New Album"),
            None,
        ),
        (
            EditField::Genre,
            "Techno",
            text("House"),
            text("Techno"),
            None,
        ),
        (
            EditField::Label,
            "Lab Nine",
            text("Lab One"),
            text("Lab Nine"),
            None,
        ),
        (EditField::OriginalArtist, "Echo", None, text("Echo"), None),
        (
            EditField::Composer,
            "Composer X",
            None,
            text("Composer X"),
            None,
        ),
        (
            EditField::Remixer,
            "Remixer Y",
            None,
            text("Remixer Y"),
            None,
        ),
        (
            EditField::Lyricist,
            "Some Lyricist",
            None,
            text("Some Lyricist"),
            text("Some Lyricist"),
        ),
        (EditField::Year, "1999", int(2002), int(1999), int(1999)),
        (EditField::TrackNumber, "7", int(2), int(7), int(7)),
        (EditField::DiscNumber, "3", int(1), int(3), int(3)),
        (EditField::PlayCount, "42", int(1), int(42), int(42)),
        (
            EditField::Key,
            "Am",
            text("8A"),
            text("Am"),
            Some(FieldValue::Text(am)),
        ),
        (EditField::Rating, "4", int(1), int(4), int(4)),
        (
            EditField::Color,
            "5",
            text("Pink"),
            text("Green"),
            text("5"),
        ),
        (
            EditField::Comment,
            "A comment",
            None,
            text("A comment"),
            text("A comment"),
        ),
        // `Analysed` 105: bit 7 set, the other bits kept.
        (EditField::AnalysisLock, "1", int(0), int(1), int(233)),
        // Last: every outcome above names the title before the edit.
        (
            EditField::Title,
            "New Title",
            text("Deep Current"),
            text("New Title"),
            text("New Title"),
        ),
    ];
    let tables = [
        (EditField::Artist, "djmdArtist"),
        (EditField::Album, "djmdAlbum"),
        (EditField::Genre, "djmdGenre"),
        (EditField::Label, "djmdLabel"),
        (EditField::OriginalArtist, "djmdArtist"),
        (EditField::Composer, "djmdArtist"),
        (EditField::Remixer, "djmdArtist"),
    ];
    let mut seen = Vec::new();
    for (field, value, before, after, stored) in cases {
        let prior = row(&lib.copy(), TRACK);
        let details_before = details_json(&lib.copy());
        let e = edited(edit_track(&lib.master, TRACK, &set(field, value), &options));
        let copy = still_opens(&lib);
        let now = row(&copy, TRACK);
        // The field's name is a key of the track details, holding what
        // `before` and `after` show; the analysis lock's is
        // `analysis.locked` (`docs/json-shape.md`, *Edit outcome*).
        assert_eq!(
            detail(&details_before, field),
            Some(serde_json::to_value(&e.before).unwrap()),
            "{field}: details before"
        );
        assert_eq!(
            detail(&details_json(&copy), field),
            Some(serde_json::to_value(&e.after).unwrap()),
            "{field}: details after"
        );
        assert_eq!(e.schema_version, EDIT_SCHEMA_VERSION);
        assert_eq!(
            (e.id.as_str(), e.field, e.value.as_str()),
            (TRACK, field, value)
        );
        assert_eq!(e.title, "Deep Current", "{field}");
        assert_eq!(e.column, field.column());
        assert!(e.changed, "{field}");
        assert_eq!(e.before, before, "{field} before");
        assert_eq!(e.after, after, "{field} after");
        let stored = stored.or_else(|| {
            let table = tables.iter().find(|(f, _)| *f == field).unwrap().1;
            Some(reference(&copy, table, value))
        });
        assert_eq!(e.stored_after, stored, "{field} stored");
        // The stored values are the row's, before and after.
        let raw = |v: &Option<FieldValue>| match v {
            Some(FieldValue::Integer(n)) => Some(n.to_string()),
            Some(FieldValue::Text(t)) => Some(t.clone()),
            None => None,
        };
        assert_eq!(raw(&e.stored_before), prior[field.column()], "{field}");
        assert_eq!(raw(&e.stored_after), now[field.column()], "{field}");
        assert_ne!(now["rb_local_usn"], prior["rb_local_usn"], "{field}");
        assert_eq!(
            e.stored_path,
            "/library-prefix/music/alpha/deep-current.mp3"
        );
        assert_eq!(e.local_path, e.stored_path);
        assert_eq!(e.mapped, None);
        // Only the field's column and the bookkeeping moved on the row.
        let moved: Vec<&str> = now
            .iter()
            .filter(|(c, v)| prior[c.as_str()] != **v)
            .map(|(c, _)| c.as_str())
            .collect();
        let mut want = vec![field.column(), "rb_local_usn", "updated_at"];
        want.sort_unstable();
        assert_eq!(moved, want, "{field}");
        seen.push(field);
    }
    seen.sort();
    // The artwork writes files and its path is new on every set: its own
    // tests (`edit_artwork.rs`) make the same checks, the files' too.
    let mut all: Vec<EditField> = EditField::ALL
        .into_iter()
        .filter(|f| *f != EditField::Artwork)
        .collect();
    all.sort();
    assert_eq!(seen, all, "every field is covered");

    // As the library reads show it now.
    let details = lib.copy().track(TRACK).unwrap();
    assert_eq!(details.summary.title, "New Title");
    assert_eq!(details.summary.genre.as_deref(), Some("Techno"));
    assert_eq!(details.summary.key.as_deref(), Some("Am"));
    assert_eq!(details.summary.color.as_deref(), Some("Green"));
    assert_eq!(details.summary.rating, 4);
    assert_eq!(details.year, Some(1999));
    assert_eq!(details.composer.as_deref(), Some("Composer X"));
    assert!(details.summary.analysis.locked);
}

/// The value the track already shows: `changed: false`, and the library's
/// tables, the row's `rb_local_usn` and `updated_at` included, as they were.
/// Not the analysis lock, which upstream writes either way
/// (`the_analysis_lock_is_set_and_cleared_and_always_written`).
#[test]
fn the_same_value_again_writes_nothing() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let cases = [
        (EditField::Title, "Deep Current"),
        (EditField::Artist, "Alpha"),
        (EditField::Artist, "  Alpha  "),
        (EditField::Album, "Dawn"),
        (EditField::Genre, "House"),
        (EditField::Label, "Lab One"),
        (EditField::OriginalArtist, ""),
        (EditField::Composer, ""),
        (EditField::Remixer, ""),
        (EditField::Lyricist, ""),
        (EditField::Year, "2002"),
        (EditField::Year, " 2002 "),
        (EditField::TrackNumber, "2"),
        (EditField::DiscNumber, "1"),
        (EditField::PlayCount, "1"),
        (EditField::Key, "8A"),
        (EditField::Rating, "1"),
        (EditField::Color, "1"),
        (EditField::Comment, ""),
    ];
    let before = tables_but(&lib.copy(), &[]);
    for (field, value) in cases {
        let e = edited(edit_track(&lib.master, TRACK, &set(field, value), &options));
        assert!(!e.changed, "{field} {value:?}");
        assert_eq!(e.before, e.after, "{field}");
        assert_eq!(e.stored_before, e.stored_after, "{field}");
        let copy = still_opens(&lib);
        assert_eq!(tables_but(&copy, &[]), before, "{field} {value:?}");
    }
}

/// Each empty value as upstream defines it: a reference points at `""`, a
/// number is 0, a key is NULL, the colour is `"0"` (No Color, as upstream's
/// app sends it), text is stored empty.
#[test]
fn each_empty_value_is_upstreams() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    // The fixture track has no original artist, composer, remixer, lyricist
    // or comment: give it one first.
    for field in [
        EditField::OriginalArtist,
        EditField::Composer,
        EditField::Remixer,
        EditField::Lyricist,
        EditField::Comment,
    ] {
        edited(edit_track(
            &lib.master,
            TRACK,
            &set(field, "Something"),
            &options,
        ));
    }
    let cases: [(EditField, Option<FieldValue>, Option<FieldValue>); 17] = [
        (EditField::Title, text(""), text("")),
        (EditField::Artist, None, text("")),
        (EditField::Album, None, text("")),
        (EditField::Genre, None, text("")),
        (EditField::Label, None, text("")),
        (EditField::OriginalArtist, None, text("")),
        (EditField::Composer, None, text("")),
        (EditField::Remixer, None, text("")),
        (EditField::Lyricist, None, text("")),
        (EditField::Year, None, int(0)),
        (EditField::TrackNumber, None, int(0)),
        (EditField::DiscNumber, None, int(0)),
        (EditField::PlayCount, int(0), int(0)),
        (EditField::Key, None, None),
        (EditField::Rating, int(0), int(0)),
        (EditField::Color, None, text("0")),
        (EditField::Comment, None, text("")),
    ];
    let artists = live_rows(&lib.copy(), "djmdArtist");
    for (field, shown, stored) in cases {
        // A rating has no empty value upstream: 0 stars is its none.
        let value = if field == EditField::Rating { "0" } else { "" };
        let e = edited(edit_track(&lib.master, TRACK, &set(field, value), &options));
        assert!(e.changed, "{field}");
        assert_eq!(e.after, shown, "{field} shown");
        assert_eq!(e.stored_after, stored, "{field} stored");
        still_opens(&lib);
    }
    // An emptied reference makes no lookup row.
    assert_eq!(live_rows(&lib.copy(), "djmdArtist"), artists);
}

/// A new name makes one lookup row, trimmed; the same name again, on this
/// track or another, makes none.
#[test]
fn a_new_name_makes_one_row_and_a_known_one_none() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let start = lib.copy();
    let artists = live_rows(&start, "djmdArtist");
    let genres = live_rows(&start, "djmdGenre");
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Artist, "  Brand New "),
        &options,
    ));
    assert_eq!(e.after, text("Brand New"));
    let copy = still_opens(&lib);
    assert_eq!(live_rows(&copy, "djmdArtist"), artists + 1);
    let id = lookup_id(&copy, "djmdArtist", "Name", "Brand New").unwrap();
    assert_eq!(e.stored_after, Some(FieldValue::Text(id.clone())));

    let other = edited(edit_track(
        &lib.master,
        "10000",
        &set(EditField::Composer, "Brand New"),
        &options,
    ));
    assert_eq!(other.stored_after, Some(FieldValue::Text(id)));
    let e = edited(edit_track(
        &lib.master,
        "10000",
        &set(EditField::Genre, "Techno"),
        &options,
    ));
    assert!(e.changed);
    let copy = still_opens(&lib);
    assert_eq!(live_rows(&copy, "djmdArtist"), artists + 1);
    assert_eq!(live_rows(&copy, "djmdGenre"), genres);
}

/// A key is a `djmdKey` row's exact name: another row is taken, and no row
/// is made; a name the library does not have, in any spelling, is refused
/// with the library's names.
#[test]
fn keys_by_exact_name() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let names = edit_common::key_names(&lib.copy());
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Key, " Gm "),
        &options,
    ));
    assert_eq!(e.after, text("Gm"));
    let copy = still_opens(&lib);
    assert_eq!(edit_common::key_names(&copy), names, "no key row made");
    assert_eq!(
        e.stored_after,
        Some(FieldValue::Text(
            lookup_id(&copy, "djmdKey", "ScaleName", "Gm").unwrap()
        ))
    );
    let before = lib.state();
    for wanted in ["gm", "G minor", "9A", "Abm"] {
        let r = edit_refused(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Key, wanted),
            &options,
        ));
        assert_eq!(
            r.reason,
            EditRefusalReason::InvalidValue,
            "{wanted}: {}",
            r.message
        );
        assert!(
            r.message.contains("is not a key the library knows"),
            "{}",
            r.message
        );
        assert!(
            r.message
                .contains("the library's keys: 5B, 8A, Am, Bm, Cm, Dm, Em, F#m, Gm"),
            "{}",
            r.message
        );
    }
    assert_eq!(lib.state(), before, "the library is untouched");
}

/// Every refusal leaves the copy's bytes as they were: upstream's own (with
/// its message), the SDK's two, an id that is not a live track, and one
/// that is not a number as the library reads spell it.
#[test]
fn refusals_change_nothing() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let before = lib.state();
    let cases: [(&str, EditField, &str, EditRefusalReason, &str); 22] = [
        (
            TRACK,
            EditField::Year,
            "abc",
            EditRefusalReason::InvalidValue,
            "\"abc\" is not a whole number",
        ),
        (
            TRACK,
            EditField::Year,
            "10000",
            EditRefusalReason::InvalidValue,
            "10000 is outside 0 to 9999",
        ),
        (
            TRACK,
            EditField::Year,
            "-1",
            EditRefusalReason::InvalidValue,
            "-1 is outside 0 to 9999",
        ),
        (
            TRACK,
            EditField::TrackNumber,
            "1.5",
            EditRefusalReason::InvalidValue,
            "is not a whole number",
        ),
        (
            TRACK,
            EditField::DiscNumber,
            "1000",
            EditRefusalReason::InvalidValue,
            "1000 is outside 0 to 999",
        ),
        (
            TRACK,
            EditField::PlayCount,
            "1000000",
            EditRefusalReason::InvalidValue,
            "1000000 is outside 0 to 999999",
        ),
        (
            TRACK,
            EditField::Rating,
            "6",
            EditRefusalReason::InvalidValue,
            "6 is not a rating between 0 and 5",
        ),
        (
            TRACK,
            EditField::Rating,
            "abc",
            EditRefusalReason::InvalidValue,
            "is not a rating: a whole number of stars",
        ),
        (
            TRACK,
            EditField::Rating,
            "",
            EditRefusalReason::InvalidValue,
            "is not a rating",
        ),
        (
            TRACK,
            EditField::Color,
            "9",
            EditRefusalReason::InvalidValue,
            "is not a colour",
        ),
        (
            TRACK,
            EditField::Color,
            "00",
            EditRefusalReason::InvalidValue,
            "is not a colour",
        ),
        (
            TRACK,
            EditField::AnalysisLock,
            "2",
            EditRefusalReason::InvalidValue,
            "`2` is not an analysis lock: 1 locks, 0 or empty unlocks",
        ),
        (
            TRACK,
            EditField::AnalysisLock,
            "yes",
            EditRefusalReason::InvalidValue,
            "is not an analysis lock",
        ),
        // A value the SDK parses (a rating's, a colour's, the lock's) is
        // checked before the writer opens the copy, so before the id is
        // looked up.
        (
            "424242",
            EditField::Rating,
            "abc",
            EditRefusalReason::InvalidValue,
            "`abc` is not a rating: a whole number of stars, 0 to 5",
        ),
        (
            "424242",
            EditField::Color,
            "9",
            EditRefusalReason::InvalidValue,
            "`9` is not a colour: one of the ids 1 to 8",
        ),
        // Upstream's own refusal of a rating comes after the lookup.
        (
            "424242",
            EditField::Rating,
            "6",
            EditRefusalReason::NotFound,
            "no live track has the id `424242`",
        ),
        (
            "424242",
            EditField::AnalysisLock,
            "true",
            EditRefusalReason::InvalidValue,
            "is not an analysis lock",
        ),
        (
            "424242",
            EditField::Genre,
            "Techno",
            EditRefusalReason::NotFound,
            "no live track has the id `424242`",
        ),
        (
            "0",
            EditField::Genre,
            "Techno",
            EditRefusalReason::NotFound,
            "no live track has the id `0`",
        ),
        (
            "",
            EditField::Genre,
            "Techno",
            EditRefusalReason::NotFound,
            "is not a number",
        ),
        (
            " 10001",
            EditField::Genre,
            "Techno",
            EditRefusalReason::NotFound,
            "is not a number",
        ),
        (
            "010001",
            EditField::Genre,
            "Techno",
            EditRefusalReason::NotFound,
            "is not a number",
        ),
    ];
    for (id, field, value, reason, says) in cases {
        let r = edit_refused(edit_track(&lib.master, id, &set(field, value), &options));
        assert_eq!(r.reason, reason, "{field}={value}: {}", r.message);
        assert!(r.message.contains(says), "{field}={value}: {}", r.message);
        assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
        assert_eq!(
            (r.id.as_str(), r.field, r.value.as_str()),
            (id, field, value)
        );
        assert_eq!(lib.state(), before, "{field}={value}");
    }
    // A refused value does not stop the next edit.
    assert!(
        edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Year, "2010"),
            &options
        ))
        .changed
    );
    still_opens(&lib);
}

/// The target guards, as for an add: a library in use (each sidecar file of
/// the database, any size), two hard links, a link, a folder, nothing
/// there. Each refused before anything is written.
#[test]
fn the_target_guards_and_a_library_in_use() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let folder = lib.folder();
    let before = lib.state();
    let genre = set(EditField::Genre, "Techno");
    for name in [
        "master.db-wal",
        "master.db-shm",
        "master.db-journal",
        "Master.DB-Shm",
    ] {
        for bytes in [&b""[..], b"not empty"] {
            fs::write(folder.join(name), bytes).unwrap();
            let r = edit_refused(edit_track(&lib.master, TRACK, &genre, &options));
            assert_eq!(
                r.reason,
                EditRefusalReason::NotAtRest,
                "{name}: {}",
                r.message
            );
            assert!(r.message.contains(name), "{}", r.message);
            fs::remove_file(folder.join(name)).unwrap();
            assert_eq!(lib.state(), before, "{name}");
        }
    }

    let link = lib.root.path().join("hard.db");
    fs::hard_link(&lib.master, &link).unwrap();
    let r = edit_refused(edit_track(&lib.master, TRACK, &genre, &options));
    assert_eq!(r.reason, EditRefusalReason::TargetUnsafe, "{}", r.message);
    assert!(r.message.contains("2 hard links"), "{}", r.message);
    fs::remove_file(&link).unwrap();

    let elsewhere = lib.root.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let linked = elsewhere.join("master.db");
    std::os::unix::fs::symlink(&lib.master, &linked).unwrap();
    for target in [linked, elsewhere.clone(), elsewhere.join("none.db")] {
        let r = edit_refused(edit_track(&target, TRACK, &genre, &options));
        assert_eq!(r.reason, EditRefusalReason::TargetUnsafe, "{}", r.message);
    }
    assert_eq!(lib.state(), before, "the library is untouched");
}

/// No Color is `"0"`, as upstream's app sends it, never NULL: empty or `0`
/// clears a colour to `"0"`, and a track whose colour is NULL already shows
/// none, so it is not written.
#[test]
fn no_color_is_zero_as_upstreams_app_sends_it() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    // "Sunrise Groove" has no colour: NULL in the fixture.
    let nulled = "10000";
    assert_eq!(row(&lib.copy(), nulled)["ColorID"], None);
    for value in ["", "0", " 0 "] {
        let e = edited(edit_track(
            &lib.master,
            nulled,
            &set(EditField::Color, value),
            &options,
        ));
        assert!(!e.changed, "{value:?}");
        assert_eq!((e.before.clone(), e.after.clone()), (None, None));
        assert_eq!(e.stored_after, None, "{value:?}: NULL stays");
    }
    for value in ["0", "3", ""] {
        let e = edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Color, value),
            &options,
        ));
        assert!(e.changed, "{value:?}");
        let id = if value.is_empty() { "0" } else { value };
        assert_eq!(e.stored_after, text(id), "{value:?}");
        assert_eq!(
            e.after,
            if id == "0" { None } else { text("Orange") },
            "{value:?}"
        );
        still_opens(&lib);
    }
}

/// The form's key list is what a key edit accepts: every name
/// `LibraryCopy::key_names` gives is taken, as the track's key after; the
/// rows it leaves out (deleted, padded, a BLOB name, a NULL `ID`) are
/// refused; and a refused key edit names exactly that list.
#[test]
fn every_listed_key_name_is_accepted() {
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        "INSERT INTO djmdKey (ID, ScaleName, rb_local_deleted, created_at, updated_at) VALUES \
           ('50', 'Ebm', 1, '2026-01-01', '2026-01-01'), \
           ('51', NULL, 0, '2026-01-01', '2026-01-01'), \
           ('52', '', 0, '2026-01-01', '2026-01-01'), \
           ('53', ' Fm', 0, '2026-01-01', '2026-01-01'), \
           ('54', 'Am', 0, '2026-01-01', '2026-01-01'), \
           ('55', 'abm', 0, '2026-01-01', '2026-01-01'), \
           ('56', X'45626D', 0, '2026-01-01', '2026-01-01'), \
           (NULL, 'Fm', 0, '2026-01-01', '2026-01-01');",
    )
    .unwrap();
    let options = edit_granted(None);
    let names = lib.copy().key_names().unwrap();
    assert_eq!(
        names,
        ["5B", "8A", "abm", "Am", "Bm", "Cm", "Dm", "Em", "F#m", "Gm"]
    );
    for name in &names {
        let e = edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Key, name),
            &options,
        ));
        assert_eq!(e.after, text(name), "{name}");
    }
    still_opens(&lib);
    let before = lib.state();
    for left_out in ["Ebm", " Fm", "Fm"] {
        let r = edit_refused(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Key, left_out),
            &options,
        ));
        assert_eq!(r.reason, EditRefusalReason::InvalidValue, "{left_out:?}");
        assert!(
            r.message
                .ends_with(&format!("; the library's keys: {}", names.join(", "))),
            "{}",
            r.message
        );
    }
    assert_eq!(lib.state(), before, "the library is untouched");
}

/// A library with no key name an edit can use: a key edit is refused, and
/// the message says so instead of listing names.
#[test]
fn a_key_edit_in_a_library_without_usable_keys_says_so() {
    let mut spec = LibrarySpec::default();
    for t in &mut spec.tracks {
        t.key = None;
    }
    let lib = library(&spec);
    fixture_sql(
        &lib.master,
        "INSERT INTO djmdKey (ID, ScaleName, rb_local_deleted, created_at, updated_at) VALUES \
           ('50', ' Am', 0, '2026-01-01', '2026-01-01');",
    )
    .unwrap();
    assert_eq!(lib.copy().key_names().unwrap(), Vec::<String>::new());
    let before = lib.state();
    let r = edit_refused(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Key, "Am"),
        &edit_granted(None),
    ));
    assert_eq!(r.reason, EditRefusalReason::InvalidValue, "{}", r.message);
    assert!(
        r.message
            .ends_with("; the library has no key name an edit can use"),
        "{}",
        r.message
    );
    assert_eq!(lib.state(), before, "the library is untouched");
}

/// The form's colour list is what a colour edit accepts: every id
/// `LibraryCopy::colors` gives is taken, as its decimal text, and the track
/// then shows the list's name for it (the library's own where it has one);
/// an id past the list is refused.
#[test]
fn every_listed_colour_is_accepted() {
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        "UPDATE djmdColor SET Commnt = 'Lime' WHERE ID = '5';",
    )
    .unwrap();
    let options = edit_granted(None);
    let colors = lib.copy().colors();
    let ids: Vec<u8> = colors.iter().map(|c| c.id).collect();
    assert_eq!(ids, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(colors[5].name.as_deref(), Some("Lime"));
    for choice in &colors {
        let e = edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Color, &choice.id.to_string()),
            &options,
        ));
        assert_eq!(e.stored_after, text(&choice.id.to_string()));
        assert_eq!(e.after, choice.name.clone().map(FieldValue::Text));
        assert_eq!(
            lib.copy().track(TRACK).unwrap().summary.color,
            choice.name,
            "{}",
            choice.id
        );
        assert_eq!(lib.copy().track(TRACK).unwrap().summary.color_id, choice.id);
    }
    still_opens(&lib);
    let r = edit_refused(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Color, "9"),
        &options,
    ));
    assert_eq!(r.reason, EditRefusalReason::InvalidValue, "{}", r.message);
}

/// A track's `color_id` is the colour edit's value for the colour it
/// shows: an edit to it (its decimal text) is `changed: false` and leaves
/// the library's tables as they were, for every stock colour, a colour the
/// library names itself, NULL, `"0"`, empty and other text upstream reads
/// as one of those ids. A stored id outside 0 to 8 reads as 0 (the track
/// shows no colour); an edit to 0 then writes `"0"` (`changed: true`), as
/// the stored value is not 0, and the track shows no colour before and
/// after.
#[test]
fn an_edit_to_the_tracks_color_id_changes_nothing() {
    let spec = LibrarySpec::default();
    let options = edit_granted(None);
    // Each track's colour edited to its own `color_id`, but the tracks at
    // `skip`: nothing written. Gives the tracks as read before.
    let each_unchanged = |lib: &Lib, skip: &[&str]| {
        let tracks = lib.copy().tracks(&TrackQuery::default()).unwrap().tracks;
        let before = tables_but(&lib.copy(), &[]);
        for t in tracks.iter().filter(|t| !skip.contains(&t.id.as_str())) {
            let value = t.color_id.to_string();
            let e = edited(edit_track(
                &lib.master,
                &t.id,
                &set(EditField::Color, &value),
                &options,
            ));
            assert!(!e.changed, "{} at {value}", t.id);
            assert_eq!(e.before, t.color.clone().map(FieldValue::Text), "{}", t.id);
            assert_eq!(e.before, e.after, "{}", t.id);
            assert_eq!(e.stored_before, e.stored_after, "{}", t.id);
        }
        assert_eq!(tables_but(&still_opens(lib), &[]), before);
        tracks
    };
    let ids_of = |tracks: &[TrackSummary]| {
        let mut ids: Vec<u8> = tracks.iter().map(|t| t.color_id).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    };

    // The fixture's NULL and its eight stock ids, one renamed.
    let lib = library(&spec);
    fixture_sql(
        &lib.master,
        "UPDATE djmdColor SET Commnt = 'Lime' WHERE ID = '5';",
    )
    .unwrap();
    let tracks = each_unchanged(&lib, &[]);
    assert_eq!(ids_of(&tracks), [0, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert!(tracks
        .iter()
        .any(|t| t.color_id == 5 && t.color.as_deref() == Some("Lime")));

    // Other stored values, on a fresh library.
    let lib = library(&spec);
    let read_as_ids = [
        (9, "'0'"),
        (10, "''"),
        (11, "' 3 '"),
        (2, "'abc'"),
        (3, "'05'"),
    ];
    let outside = [(4, "'9'"), (6, "'300'"), (7, "'-1'")];
    let sql = read_as_ids
        .iter()
        .chain(&outside)
        .map(|(at, value)| {
            format!(
                "UPDATE djmdContent SET ColorID = {value} WHERE ID = '{}';",
                spec.tracks[*at].id
            )
        })
        .collect::<Vec<_>>()
        .concat();
    fixture_sql(&lib.master, &sql).unwrap();
    let outside_ids: Vec<&str> = outside
        .iter()
        .map(|(at, _)| spec.tracks[*at].id.as_str())
        .collect();
    let tracks = each_unchanged(&lib, &outside_ids);
    assert_eq!(ids_of(&tracks), [0, 1, 3, 5, 8]);

    assert_eq!(
        tracks
            .iter()
            .filter(|t| outside_ids.contains(&t.id.as_str()))
            .count(),
        outside.len()
    );
    for t in tracks
        .iter()
        .filter(|t| outside_ids.contains(&t.id.as_str()))
    {
        assert_eq!((t.color_id, t.color.clone()), (0, None), "{}", t.id);
        let e = edited(edit_track(
            &lib.master,
            &t.id,
            &set(EditField::Color, "0"),
            &options,
        ));
        assert!(e.changed, "{}", t.id);
        assert_eq!((e.before, e.after), (None, None), "{}", t.id);
        assert_eq!(e.stored_after, text("0"), "{}", t.id);
        let now = still_opens(&lib).track(&t.id).unwrap().summary;
        assert_eq!((now.color_id, now.color), (0, None), "{}", t.id);
    }
}

/// A stored real number reads as its whole part (`"3.7"` is colour 3), in
/// the reads and in the edit alike: an edit to that id is `changed: false`,
/// no failure, with the stored text and the library's tables as they were;
/// an edit to another colour starts from the colour the reads show. The
/// same for `"8.9"` (8) and `" 3 "` (3). A whole part outside 0 to 8 reads
/// as 0, as a stored id outside them does, and an edit to 0 writes `"0"`.
#[test]
fn a_stored_real_number_reads_and_edits_as_its_whole_part() {
    let options = edit_granted(None);
    for (stored, id) in [("3.7", 3_u8), ("8.9", 8), (" 3 ", 3)] {
        let lib = library(&LibrarySpec::default());
        fixture_sql(
            &lib.master,
            &format!("UPDATE djmdContent SET ColorID = '{stored}' WHERE ID = '{TRACK}';"),
        )
        .unwrap();
        let copy = lib.copy();
        let name = copy.colors()[usize::from(id)].name.clone();
        assert!(name.is_some(), "{stored:?}");
        let read = copy.track(TRACK).unwrap().summary;
        assert_eq!((read.color_id, read.color.clone()), (id, name.clone()));
        let before = tables_but(&copy, &[]);

        let e = edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Color, &id.to_string()),
            &options,
        ));
        assert!(!e.changed, "{stored:?}");
        assert_eq!(e.before, name.clone().map(FieldValue::Text), "{stored:?}");
        assert_eq!(e.after, e.before, "{stored:?}");
        assert_eq!(e.stored_before, text(stored), "{stored:?}");
        assert_eq!(e.stored_after, text(stored), "{stored:?}");
        assert_eq!(tables_but(&still_opens(&lib), &[]), before, "{stored:?}");

        // Another colour: written, from the colour the track showed.
        let other = 5_u8;
        let e = edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Color, &other.to_string()),
            &options,
        ));
        assert!(e.changed, "{stored:?}");
        assert_eq!(e.before, name.map(FieldValue::Text), "{stored:?}");
        let now = still_opens(&lib).track(TRACK).unwrap().summary;
        assert_eq!(now.color_id, other, "{stored:?}");
        assert_eq!(e.after, now.color.map(FieldValue::Text), "{stored:?}");
        assert_eq!(e.stored_after, text(&other.to_string()), "{stored:?}");
    }

    for stored in ["9.5", "-1.5"] {
        let lib = library(&LibrarySpec::default());
        fixture_sql(
            &lib.master,
            &format!("UPDATE djmdContent SET ColorID = '{stored}' WHERE ID = '{TRACK}';"),
        )
        .unwrap();
        let read = lib.copy().track(TRACK).unwrap().summary;
        assert_eq!((read.color_id, read.color), (0, None), "{stored:?}");
        let e = edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Color, "0"),
            &options,
        ));
        assert!(e.changed, "{stored:?}");
        assert_eq!((e.before, e.after), (None, None), "{stored:?}");
        assert_eq!(e.stored_before, text(stored), "{stored:?}");
        assert_eq!(e.stored_after, text("0"), "{stored:?}");
        let now = still_opens(&lib).track(TRACK).unwrap().summary;
        assert_eq!((now.color_id, now.color), (0, None), "{stored:?}");
    }
}

/// A track whose id is not a number cannot be read back through the library
/// reads, so it is refused `not_found` before upstream's writer opens the
/// copy, with the copy's bytes as they were.
#[test]
fn an_id_that_is_not_a_number_is_refused_before_the_writer() {
    let lib = library(&LibrarySpec::default());
    let location = rbl_db::LibraryLocation {
        master_db: lib.master.clone(),
        share_root: lib.share.clone(),
        passphrase: rbx_sdk::testing::FIXTURE_PASSPHRASE.to_string(),
        is_real_install: false,
    };
    rbl_db::Library::open(location, rbl_db::OpenMode::ReadWrite)
        .unwrap()
        .connection()
        .execute_batch("UPDATE djmdContent SET ID = 'x-1' WHERE ID = '10011';")
        .unwrap();
    let before = lib.state();
    let r = edit_refused(edit_track(
        &lib.master,
        "x-1",
        &set(EditField::Genre, "Techno"),
        &edit_granted(None),
    ));
    assert_eq!(r.reason, EditRefusalReason::NotFound, "{}", r.message);
    assert!(r.message.contains("is not a number"), "{}", r.message);
    assert_eq!(lib.state(), before, "the copy's bytes are as they were");
    // The other tracks are still edited.
    assert!(
        edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Genre, "Techno"),
            &edit_granted(None),
        ))
        .changed
    );
}

/// An edit writes no share folder, so it needs none, and makes none.
#[test]
fn no_share_folder_is_needed_or_made() {
    let lib = library(&LibrarySpec::default());
    fs::remove_dir_all(&lib.share).unwrap();
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Genre, "Techno"),
        &edit_granted(None),
    ));
    assert!(e.changed);
    assert!(!lib.share.exists());
    still_opens(&lib);
}

/// The map only reports the local path: mapped, not matched, or no map.
#[test]
fn a_map_reports_the_local_path() {
    let lib = library(&LibrarySpec::default());
    let map = format!("/library-prefix/music={}", lib.audio.display());
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Genre, "Techno"),
        &edit_granted(Some(&map)),
    ));
    assert_eq!(
        e.stored_path,
        "/library-prefix/music/alpha/deep-current.mp3"
    );
    assert_eq!(
        e.local_path,
        lib.audio.join("alpha/deep-current.mp3").to_string_lossy()
    );
    assert_eq!(e.mapped, Some(true));
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Genre, "House"),
        &edit_granted(Some("/elsewhere=/local")),
    ));
    assert_eq!(e.local_path, e.stored_path);
    assert_eq!(e.mapped, Some(false));
    let json = serde_json::to_value(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Genre, "Funk"),
        &edit_granted(None),
    ))
    .unwrap();
    assert!(json.get("mapped").is_none(), "{json}");
    assert_eq!(json["status"], "edited");
    assert_eq!(json["field"], "genre");
    assert_eq!(json["column"], "GenreID");
    still_opens(&lib);
}

/// What an edit may change (`docs/library-edits.md`, *What an edit may
/// change*): the track's row (its column, `rb_local_usn`, `updated_at`), a
/// new lookup row for a new name, the update counter. Every other row of
/// every table, and the share folder, as they were.
#[test]
fn only_what_an_edit_may_change_changes() {
    let lib = library(&LibrarySpec::default());
    fs::create_dir_all(lib.share.join("PIONEER/Artwork")).unwrap();
    fs::write(lib.share.join("PIONEER/Artwork/keep.jpg"), b"art").unwrap();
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
    let options = edit_granted(None);
    for (field, value, lookup) in [
        (EditField::Genre, "Brand New Genre", Some("djmdGenre")),
        (EditField::Remixer, "Brand New Remixer", Some("djmdArtist")),
        (EditField::Key, "Gm", None),
        (EditField::Rating, "5", None),
        (EditField::Comment, "words", None),
        (EditField::AnalysisLock, "1", None),
    ] {
        let start = lib.copy();
        let content = rows_by_id(&start, "djmdContent");
        let mut skip = vec!["djmdContent", "agentRegistry"];
        skip.extend(lookup);
        let others = tables_but(&start, &skip);
        let lookups_before = lookup.map(|t| rows_by_id(&start, t));
        let registry = rows_by_id_any(&start, "agentRegistry", "registry_id");

        assert!(edited(edit_track(&lib.master, TRACK, &set(field, value), &options)).changed);
        // The target's folder lists as it did: no backup folder (automatic
        // backups are off), no companion file, nothing else left beside it.
        assert_eq!(listing(), ["master.db", "share"], "{field}");
        let copy = still_opens(&lib);
        assert_eq!(tables_but(&copy, &skip), others, "{field}");
        let now = rows_by_id(&copy, "djmdContent");
        for (id, r) in &now {
            if id != TRACK {
                assert_eq!(r, &content[id], "{field}: row {id}");
            }
        }
        if let (Some(table), Some(before)) = (lookup, lookups_before) {
            let after = rows_by_id(&copy, table);
            let new: Vec<&String> = after.keys().filter(|k| !before.contains_key(*k)).collect();
            assert_eq!(new.len(), 1, "{field}: one new {table} row");
            for (id, r) in &before {
                assert_eq!(&after[id], r, "{field}: {table} {id}");
            }
        }
        // The counter moved to the row's new USN; nothing else there.
        let registry_now = rows_by_id_any(&copy, "agentRegistry", "registry_id");
        for (key, r) in &registry {
            if key == "localUpdateCount" {
                assert!(r["int_1"].is_some());
                assert_eq!(
                    registry_now[key]["int_1"], now[TRACK]["rb_local_usn"],
                    "{field}"
                );
            } else {
                assert_eq!(&registry_now[key], r, "{field}: agentRegistry {key}");
            }
        }
    }
    assert_eq!(
        edit_common::files_under(&lib.share),
        share,
        "the share folder is untouched"
    );
}

/// A table's rows by the column `key`.
fn rows_by_id_any(
    copy: &LibraryCopy,
    table: &str,
    key: &str,
) -> BTreeMap<String, BTreeMap<String, Option<String>>> {
    let tables = copy.tables().unwrap();
    let t = tables.iter().find(|t| t.name == table).unwrap();
    let at = t.columns.iter().position(|c| c == key).unwrap();
    t.rows
        .iter()
        .map(|r| {
            (
                r[at].clone().unwrap(),
                t.columns.iter().cloned().zip(r.iter().cloned()).collect(),
            )
        })
        .collect()
}

/// Only the database's own sidecar files count: rekordbox's other library
/// files and another database's sidecar files beside the copy refuse
/// nothing. The edit goes ahead, reads back (its listing narrowed the same
/// way) and leaves them as they were.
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
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Genre, "Techno"),
        &edit_granted(None),
    ));
    assert!(e.changed);
    assert_eq!(e.overridden_checks, None);
    assert_eq!(
        lib.copy().track(TRACK).unwrap().summary.genre.as_deref(),
        Some("Techno")
    );
    for name in others {
        assert_eq!(
            fs::read(folder.join(name)).unwrap(),
            name.as_bytes(),
            "{name}"
        );
    }
}

/// A track that was never analysed (`Analysed` 0, no analysis file), locked:
/// `Analysed` is 128, the lock bit alone, and the reads show it as
/// analysed, as upstream's index does ("not 0"); `has_analysis_file` still
/// says it has none. Unlocked, it is not analysed again.
#[test]
fn locking_a_track_never_analysed_shows_it_as_analysed() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    // "Night Shift".
    let never = "10002";
    let state = |lib: &Lib| lib.copy().track(never).unwrap().summary.analysis;
    assert_eq!(row(&lib.copy(), never)["Analysed"].as_deref(), Some("0"));
    assert_eq!(
        state(&lib),
        AnalysisState {
            analyzed: false,
            locked: false,
            has_analysis_file: false
        }
    );
    let e = edited(edit_track(
        &lib.master,
        never,
        &set(EditField::AnalysisLock, "1"),
        &options,
    ));
    assert!(e.changed);
    assert_eq!((e.stored_before, e.stored_after), (int(0), int(128)));
    assert_eq!(
        state(&lib),
        AnalysisState {
            analyzed: true,
            locked: true,
            has_analysis_file: false
        }
    );
    let e = edited(edit_track(
        &lib.master,
        never,
        &set(EditField::AnalysisLock, "0"),
        &options,
    ));
    assert!(e.changed);
    assert_eq!((e.stored_before, e.stored_after), (int(128), int(0)));
    assert_eq!(
        state(&lib),
        AnalysisState {
            analyzed: false,
            locked: false,
            has_analysis_file: false
        }
    );
}

/// The analysis lock (`analysis_lock`): bit 7 of `Analysed`, set and cleared
/// on a track whose other bits are set (105: kept), shown as the reads'
/// `analysis.locked` (1 or 0) and stored as `Analysed`. The value it
/// already has is `changed: false`, and the row is still written: its
/// `rb_local_usn` moves and the counter with it, as upstream writes it
/// either way. Nothing else changes: the other rows and tables, the row's
/// other columns.
#[test]
fn the_analysis_lock_is_set_and_cleared_and_always_written() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    assert_eq!(row(&lib.copy(), TRACK)["Analysed"].as_deref(), Some("105"));
    let skip = ["djmdContent", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    for (value, changed, before, after, stored) in [
        ("1", true, 0, 1, 233),
        (" 1 ", false, 1, 1, 233),
        ("0", true, 1, 0, 105),
        ("", false, 0, 0, 105),
        (" 0 ", false, 0, 0, 105),
    ] {
        let start = lib.copy();
        let content = rows_by_id(&start, "djmdContent");
        let prior = content[TRACK].clone();
        let counted = counter(&start);
        let e = edited(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::AnalysisLock, value),
            &options,
        ));
        assert_eq!(e.changed, changed, "{value:?}");
        assert_eq!(e.field, EditField::AnalysisLock);
        assert_eq!(e.column, "Analysed");
        assert_eq!(e.value, value);
        assert_eq!(e.before, int(before), "{value:?}");
        assert_eq!(e.after, int(after), "{value:?}");
        assert_eq!(
            e.stored_before,
            int(prior["Analysed"].as_deref().unwrap().parse().unwrap())
        );
        assert_eq!(e.stored_after, int(stored), "{value:?}");

        let copy = still_opens(&lib);
        let analysis = copy.track(TRACK).unwrap().summary.analysis;
        assert_eq!(analysis.locked, after == 1, "{value:?}");
        assert!(analysis.analyzed, "{value:?}");
        let now = row(&copy, TRACK);
        assert_eq!(now["Analysed"], Some(stored.to_string()), "{value:?}");
        // Written every time: a new USN on the row, the counter at it.
        assert!(usn(&now) > usn(&prior), "{value:?}: the row is written");
        assert!(counter(&copy) > counted, "{value:?}");
        assert_eq!(counter(&copy), usn(&now), "{value:?}");
        // Only `Analysed` (when the lock changed) and the bookkeeping moved
        // on the row (`updated_at` keeps its text within one clock tick).
        let moved: Vec<&str> = now
            .iter()
            .filter(|(c, v)| prior[c.as_str()] != **v && c.as_str() != "updated_at")
            .map(|(c, _)| c.as_str())
            .collect();
        let want: &[&str] = if changed {
            &["Analysed", "rb_local_usn"]
        } else {
            &["rb_local_usn"]
        };
        assert_eq!(moved, want, "{value:?}");
        for (id, r) in rows_by_id(&copy, "djmdContent") {
            if id != TRACK {
                assert_eq!(r, content[&id], "{value:?}: row {id}");
            }
        }
        assert_eq!(tables_but(&copy, &skip), others, "{value:?}");
    }
}

/// A track already locked (`Analysed` 128) asked to lock is `changed:
/// false`, written again; a stored NULL is no lock (0): unlocking it stores
/// 0, written, `changed: false`, and locking it stores 128.
#[test]
fn a_held_lock_and_a_null_analysed() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    let locked = "10003";
    let prior = row(&lib.copy(), locked);
    assert_eq!(prior["Analysed"].as_deref(), Some("128"));
    let e = edited(edit_track(
        &lib.master,
        locked,
        &set(EditField::AnalysisLock, "1"),
        &options,
    ));
    assert!(!e.changed);
    assert_eq!((e.before, e.after), (int(1), int(1)));
    assert_eq!((e.stored_before, e.stored_after), (int(128), int(128)));
    assert!(usn(&row(&still_opens(&lib), locked)) > usn(&prior));

    let nulled = "10002";
    fixture_sql(
        &lib.master,
        &format!("UPDATE djmdContent SET Analysed = NULL WHERE ID = '{nulled}';"),
    )
    .unwrap();
    let prior = row(&lib.copy(), nulled);
    assert_eq!(prior["Analysed"], None);
    let e = edited(edit_track(
        &lib.master,
        nulled,
        &set(EditField::AnalysisLock, "0"),
        &options,
    ));
    assert!(!e.changed);
    assert_eq!((e.before, e.after), (int(0), int(0)));
    assert_eq!((e.stored_before, e.stored_after), (None, int(0)));
    let copy = still_opens(&lib);
    assert!(usn(&row(&copy, nulled)) > usn(&prior));
    assert!(!copy.track(nulled).unwrap().summary.analysis.locked);
    let e = edited(edit_track(
        &lib.master,
        nulled,
        &set(EditField::AnalysisLock, "1"),
        &options,
    ));
    assert!(e.changed);
    assert_eq!(e.stored_after, int(128));
    let analysis = still_opens(&lib).track(nulled).unwrap().summary.analysis;
    assert!(analysis.locked);
}

/// The write checks hold for the analysis lock as for every field: the
/// database's sidecar files beside the copy (`not_at_rest`) and a program
/// running (`app_running`) refuse it with nothing written; with the
/// override it is written and read back, and what the checks found is in
/// `overridden_checks`.
#[test]
fn the_write_checks_hold_for_the_analysis_lock() {
    let lib = library(&LibrarySpec::default());
    let lock = set(EditField::AnalysisLock, "1");
    let sidecars = ["master.db-shm", "master.db-wal"];
    let agent = [RunningApp::RekordboxAgent];
    for name in sidecars {
        fs::write(lib.folder().join(name), b"").unwrap();
    }
    let before = lib.state();
    let r = edit_refused(edit_track(&lib.master, TRACK, &lock, &edit_granted(None)));
    assert_eq!(r.reason, EditRefusalReason::NotAtRest, "{}", r.message);
    let r = edit_refused(with_apps_running(&agent, || {
        rbx_sdk::edit_track(&lib.master, TRACK, &lock, &edit_granted(None))
    }));
    assert_eq!(r.reason, EditRefusalReason::NotAtRest, "{}", r.message);
    assert_eq!(lib.state(), before, "nothing written");
    for name in sidecars {
        fs::remove_file(lib.folder().join(name)).unwrap();
    }
    let before = lib.state();
    let r = edit_refused(with_apps_running(&agent, || {
        rbx_sdk::edit_track(&lib.master, TRACK, &lock, &edit_granted(None))
    }));
    assert_eq!(r.reason, EditRefusalReason::AppRunning, "{}", r.message);
    assert_eq!(lib.state(), before, "nothing written");

    for name in sidecars {
        fs::write(lib.folder().join(name), b"").unwrap();
    }
    let overriding = EditTrackOptions {
        override_write_checks: true,
        ..edit_granted(None)
    };
    let e = edited(with_apps_running(&agent, || {
        rbx_sdk::edit_track(&lib.master, TRACK, &lock, &overriding)
    }));
    assert!(e.changed);
    let found = e.overridden_checks.expect("the checks found something");
    assert_eq!(found.sidecars, sidecars);
    assert_eq!(found.apps_running, agent);
    for name in sidecars {
        fs::remove_file(lib.folder().join(name)).unwrap();
    }
    assert!(
        still_opens(&lib)
            .track(TRACK)
            .unwrap()
            .summary
            .analysis
            .locked
    );
}

/// `Analysed` must be NULL or a whole number 0 to 255 for a lock edit:
/// upstream's call keeps only bits 0 to 6 of the stored value and sets or
/// clears bit 7, so a value above 255, a negative one, a real, text or a
/// blob would change beyond the lock (256 unlocked would read as not
/// analysed). Each is refused `invalid_value`, naming the stored value, with
/// the copy's bytes as they were, to lock and to unlock. 255 is the edge
/// that is taken.
#[test]
fn an_analysed_upstream_would_change_beyond_the_lock_is_refused() {
    let lib = library(&LibrarySpec::default());
    let options = edit_granted(None);
    for (stored, shown) in [
        ("256", "as 256:"),
        ("-128", "as -128:"),
        ("384", "as 384:"),
        ("105.5", "as `105.5`:"),
        ("'abc'", "as `abc`:"),
        ("X'01'", "as `\u{1}`:"),
    ] {
        fixture_sql(
            &lib.master,
            &format!("UPDATE djmdContent SET Analysed = {stored} WHERE ID = '{TRACK}';"),
        )
        .unwrap();
        let before = lib.state();
        for value in ["1", "0"] {
            let r = edit_refused(edit_track(
                &lib.master,
                TRACK,
                &set(EditField::AnalysisLock, value),
                &options,
            ));
            assert_eq!(
                r.reason,
                EditRefusalReason::InvalidValue,
                "{stored} {value}: {}",
                r.message
            );
            assert!(
                r.message
                    .starts_with(&format!("the track {TRACK} stores Analysed {shown}")),
                "{stored}: {}",
                r.message
            );
            assert!(
                r.message.contains("keeps only its bits 0 to 6"),
                "{}",
                r.message
            );
            assert_eq!(lib.state(), before, "{stored} {value}: nothing written");
        }
    }

    fixture_sql(
        &lib.master,
        &format!("UPDATE djmdContent SET Analysed = 255 WHERE ID = '{TRACK}';"),
    )
    .unwrap();
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::AnalysisLock, "0"),
        &options,
    ));
    assert!(e.changed);
    assert_eq!((e.stored_before, e.stored_after), (int(255), int(127)));
    assert!(
        !still_opens(&lib)
            .track(TRACK)
            .unwrap()
            .summary
            .analysis
            .locked
    );
}
