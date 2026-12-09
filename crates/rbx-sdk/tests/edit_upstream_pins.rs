//! What `add_track`, `edit_track`, `edit_my_tags`, `delete_tracks`,
//! `edit_playlist` and `edit_cue` rely on in upstream, pinned: the columns `Writer::import_file` writes, the shape of
//! `analysis_data_path_for`, the columns `set_analysis` changes, the key row
//! a tag's import makes, the layout `author_with_rekordbox_waves` gives and
//! what `share_tree_ppth` names; the column each field edit writes, the
//! skip of a track that already shows the value, the empty values, the key
//! lookup and the refusals before any write; that `set_analysis_lock`
//! keeps the other bits and writes the row even when the lock holds; the
//! rows `delete_tracks` changes, its renumbering, and what it passes over;
//! the rows `update_my_tags_with_undo` writes for each operation, its
//! numbering per tag, that it writes nothing when the set stays, and its
//! refusals before any write; for `edit_playlist`, what `create_with_undo`
//! writes (with an index, two transactions), the child under a playlist it
//! would write, that `rename_with_undo` always writes and reads the old
//! name as text first, what `delete_playlist_with_undo` tombstones, what
//! `add_tracks_with_undo`, `remove_tracks_with_undo` and
//! `reorder_with_undo` write (a reorder every entry), the tracks under a
//! folder, the track named twice and the track held twice they would write,
//! what they cannot read, and the refusals before any write; for the
//! artwork, what `set_artwork_with_undo` files and writes (the bytes as
//! given, the two sizes, the lowered extension, the files before the row),
//! that it files bytes that do not decode without the small sizes, that a
//! clear writes the row on no change, its refusals before any file, and that
//! its folders follow a linked three-character folder; for Reload Tag, that
//! `reload_tags_with_undo` writes every column the file's tags fill with an
//! update number of its own (also on no change), takes the title from the
//! file name, makes a key row named as the tag spells it, files its cover
//! before its transaction commits (a failure after leaves the files), and
//! its refusals before any write; for `edit_cue`, the columns `add_cue`
//! writes, what the crate writes that upstream's app's rules refuse (a
//! second cue on a pad, an eleventh memory entry, a cue past the track's
//! end, a hot cue colour the app's picker does not offer), the four calls
//! that write the update counter for a cue that is not there, the calls
//! that write nothing (a pad move to its own pad, an Active Loop in the
//! state it has) and those that write on no change (a colour, a comment),
//! the rows a pad move and an Active Loop write, and the refusals before
//! any write. A change upstream fails here, loudly, before it reaches an
//! add, an edit, a My Tag edit, a reload, a delete, a playlist edit or a
//! cue edit.
//! The nightly canary runs it with `write` against each candidate. Feature
//! `write`; fixture libraries in temp folders.
#![cfg(feature = "write")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod edit_common;

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;

use edit_common::{
    click_wav, library, lookup_id, point_at, raw_sql, rows_a_delete_leaves, rows_by_id, tables_but,
    tagged_aiff, Lib,
};
use rbl_db::write::{TrackEdit, TrackField};
use rbx_sdk::testing::id3_raw::{mp3_with_tag, Tag};
use rbx_sdk::testing::{fixture_sql, LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::EditField;
use rbx_sdk::TagField;

fn writer(lib: &Lib) -> rbl_db::write::Writer {
    let location = rbl_db::LibraryLocation {
        master_db: lib.master.clone(),
        share_root: lib.share.clone(),
        passphrase: FIXTURE_PASSPHRASE.into(),
        is_real_install: false,
    };
    let mut w = rbl_db::write::Writer::open(location, lib.root.path().join("backups")).unwrap();
    w.disable_automatic_backups();
    w
}

fn row(lib: &Lib, id: &str) -> BTreeMap<String, Option<String>> {
    rows_by_id(&lib.copy(), "djmdContent").remove(id).unwrap()
}

#[test]
fn import_file_writes_these_columns() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("pin.wav"), 120.0, 8.0);
    let mut w = writer(&lib);
    assert_eq!(w.track_id_at(&local).unwrap(), None);
    let id = w.import_file(&local).unwrap();
    assert_eq!(w.track_id_at(&local).unwrap().as_deref(), Some(id.as_str()));
    let stored = w.library().stored_path(&id).unwrap().unwrap();
    assert_eq!(stored.folder_path, local.to_string_lossy());
    assert!(w.library().drive_mapping().is_none());
    drop(w);
    let r = row(&lib, &id);
    let filled: Vec<&str> = r
        .iter()
        .filter(|(_, v)| v.is_some())
        .map(|(c, _)| c.as_str())
        .collect();
    // Every column the import fills for an untagged WAV, by name (as
    // SQLite's text sorts them).
    assert_eq!(
        filled,
        [
            "BitDepth",
            "BitRate",
            "ColorID",
            "Commnt",
            "DJPlayCount",
            "DateCreated",
            "DeliveryComment",
            "DeliveryControl",
            "DiscNo",
            "ExtInfo",
            "FileNameL",
            "FileNameS",
            "FileSize",
            "FileType",
            "FolderPath",
            "HotCueAutoLoad",
            "ID",
            "Length",
            "LyricStatus",
            "Lyricist",
            "MasterDBID",
            "MasterSongID",
            "ModifiedByRBM",
            "OrgFolderPath",
            "Rating",
            "ReleaseYear",
            "Reserved1",
            "SampleRate",
            "SamplerGain",
            "SamplerPlayOffset",
            "SamplerTrackInfo",
            "ServiceID",
            "StockDate",
            "Subtitle",
            "Title",
            "TrackNo",
            "UUID",
            "VideoAssociate",
            "created_at",
            "rb_data_status",
            "rb_file_id",
            "rb_local_data_status",
            "rb_local_deleted",
            "rb_local_synced",
            "rb_local_usn",
            "updated_at",
        ],
        "the columns import_file fills"
    );
    let v = |c: &str| r[c].as_deref();
    assert_eq!(v("FolderPath"), Some(local.to_string_lossy().as_ref()));
    assert_eq!(v("FileNameL"), Some("pin.wav"));
    assert_eq!(v("OrgFolderPath"), Some(""));
    assert_eq!(v("FileType"), Some("11"));
    assert_eq!(v("Length"), Some("8"));
    assert_eq!(v("MasterSongID"), Some(id.as_str()));
    assert_eq!(
        v("rb_file_id"),
        Some(
            std::fs::metadata(&local)
                .unwrap()
                .ino()
                .to_string()
                .as_str()
        )
    );
    for unset in [
        "Analysed",
        "AnalysisDataPath",
        "BPM",
        "KeyID",
        "ContentLink",
        "ImagePath",
    ] {
        assert_eq!(v(unset), None, "{unset}");
    }
}

#[test]
fn the_analysis_path_and_set_analysis_columns() {
    let lib = library(&LibrarySpec::default());
    let local = click_wav(&lib.audio.join("pin.wav"), 120.0, 8.0);
    let mut w = writer(&lib);
    let id = w.import_file(&local).unwrap();
    let path = w.analysis_data_path_for(&id).unwrap();
    drop(w);
    let before = row(&lib, &id);
    let uuid = before["UUID"].clone().unwrap();
    let (head, tail) = uuid.split_at(3);
    assert_eq!(path, format!("/PIONEER/USBANLZ/{head}/{tail}/ANLZ0000.DAT"));

    let mut w = writer(&lib);
    let changed = w
        .set_analysis(
            &id,
            &rbl_db::write::AnalysisWrite {
                bpm_x100: 12000,
                key: Some("Am"),
                analysis_path: &path,
                length_sec: Some(8),
            },
        )
        .unwrap();
    assert_eq!(changed.rows, 1);
    drop(w);
    let after = row(&lib, &id);
    let mut moved: Vec<&str> = after
        .iter()
        .filter(|(c, v)| before[c.as_str()] != **v)
        .map(|(c, _)| c.as_str())
        .collect();
    moved.sort_unstable();
    assert_eq!(
        moved,
        [
            "Analysed",
            "AnalysisDataPath",
            "AnalysisUpdated",
            "BPM",
            "ContentLink",
            "KeyID",
            "rb_local_usn",
            "updated_at",
        ],
        "the columns set_analysis changes"
    );
    assert_eq!(after["Analysed"].as_deref(), Some("105"));
    assert_eq!(after["ContentLink"].as_deref(), Some("2885120"));
    assert_eq!(after["AnalysisUpdated"].as_deref(), Some("1"));
    assert_eq!(rbl_db::write::ANALYSED_FULL, 105);
}

/// The import makes the key row a tag names, named as the tag writes it,
/// and `ensure_detected_key` makes a missing row once.
#[test]
fn a_tags_key_row_and_ensure_detected_key() {
    let lib = library(&LibrarySpec::default());
    let local = mp3_with_tag(&lib.audio, "k.mp3", &Tag::new(4).text("TKEY", "A#m")).unwrap();
    let mut w = writer(&lib);
    let id = w.import_file(&local).unwrap();
    w.ensure_detected_key("Ebm").unwrap();
    w.ensure_detected_key("Ebm").unwrap();
    drop(w);
    let copy = lib.copy();
    let names = edit_common::key_names(&copy);
    assert_eq!(names.iter().filter(|n| *n == "A#m").count(), 1);
    assert_eq!(names.iter().filter(|n| *n == "Ebm").count(), 1);
    assert_eq!(
        copy.row_snapshot(&id).unwrap().key_name.as_deref(),
        Some("A#m")
    );
}

#[test]
fn the_authored_layout_and_the_ppth() {
    assert_eq!(rbl_anlz::share_tree_ppth("/a/b/c.mp3"), "?/c.mp3");
    assert_eq!(rbl_anlz::share_tree_ppth("C:\\Music\\y.wav"), "?/y.wav");
    assert_eq!(
        rbl_anlz::share_tree_ppth("/Volumes/Music/Café x.flac"),
        "?/Café x.flac"
    );
    let beats = [rbl_anlz::Beat {
        beat_number: 1,
        tempo_x100: 12000,
        time_ms: 0,
    }];
    let waves = rbl_anlz::RekordboxWaves {
        pwav: vec![0; 400],
        pwv2: vec![0; 100],
        pwvc: [300, 300, 500],
        pwv3: vec![0; 150],
        pwv4: vec![0; 7200],
        pwv5: vec![0; 300],
        pwv6: vec![0; 3600],
        pwv7: vec![0; 450],
    };
    let files = rbl_anlz::author_with_rekordbox_waves(
        "?/x.wav",
        &beats,
        &waves,
        rbl_anlz::Existing::default(),
    );
    let tags = |bytes: &[u8]| -> Vec<String> {
        rbl_anlz::parse(bytes)
            .unwrap()
            .sections
            .iter()
            .map(|s| String::from_utf8_lossy(&s.tag.0).into_owned())
            .collect()
    };
    assert_eq!(
        tags(&files.dat),
        ["PPTH", "PVBR", "PQTZ", "PWAV", "PWV2", "PCOB", "PCOB"]
    );
    assert_eq!(
        tags(&files.ext),
        ["PPTH", "PWV3", "PCOB", "PCOB", "PCO2", "PCO2", "PWV5", "PWV4"]
    );
    assert_eq!(tags(&files.two_ex), ["PPTH", "PWV7", "PWV6", "PWVC"]);
    for bytes in [&files.dat, &files.ext, &files.two_ex] {
        assert_eq!(
            rbl_anlz::parse(bytes).unwrap().path().as_deref(),
            Some("?/x.wav")
        );
    }
}

/// "Deep Current": Alpha, Dawn, House, Lab One, 8A, one star, colour 1,
/// track 2, disc 1, 2002, played once, no comment.
const TRACK: &str = "10001";

/// One field edit as `edit_track` makes it.
#[derive(Clone, Copy)]
enum Call<'a> {
    Field(TrackField, &'a str),
    Rating(u8),
    Color(Option<&'a str>),
    Comment(&'a str),
}

fn call(lib: &Lib, id: &str, c: Call<'_>) -> rbl_db::Result<(rbl_db::write::Changed, TrackEdit)> {
    let mut w = writer(lib);
    match c {
        Call::Field(field, value) => w.set_field_with_undo(id, field, value),
        Call::Rating(stars) => w.set_rating_with_undo(id, stars),
        Call::Color(colour) => w.set_color_with_undo(id, colour),
        Call::Comment(text) => w.set_comment_with_undo(id, text),
    }
}

/// The columns of a row that differ between two reads, sorted.
fn moved(
    before: &BTreeMap<String, Option<String>>,
    after: &BTreeMap<String, Option<String>>,
) -> Vec<String> {
    let mut out: Vec<String> = after
        .iter()
        .filter(|(c, v)| before[c.as_str()] != **v)
        .map(|(c, _)| c.clone())
        .collect();
    out.sort();
    out
}

/// Each field's call writes its column and the row's bookkeeping, and
/// nothing else on the row: the column `EditField::column` names.
#[test]
fn each_field_edit_writes_its_column() {
    let lib = library(&LibrarySpec::default());
    let cases: [(EditField, Call<'_>, &str); 17] = [
        (
            EditField::Title,
            Call::Field(TrackField::Title, "T"),
            "Title",
        ),
        (
            EditField::Artist,
            Call::Field(TrackField::Artist, "Bravo"),
            "ArtistID",
        ),
        (
            EditField::Album,
            Call::Field(TrackField::Album, "Tide"),
            "AlbumID",
        ),
        (
            EditField::Genre,
            Call::Field(TrackField::Genre, "Techno"),
            "GenreID",
        ),
        (
            EditField::Label,
            Call::Field(TrackField::Label, "Lab Two"),
            "LabelID",
        ),
        (
            EditField::OriginalArtist,
            Call::Field(TrackField::OriginalArtist, "Echo"),
            "OrgArtistID",
        ),
        (
            EditField::Composer,
            Call::Field(TrackField::Composer, "Echo"),
            "ComposerID",
        ),
        (
            EditField::Remixer,
            Call::Field(TrackField::Remixer, "Echo"),
            "RemixerID",
        ),
        (
            EditField::Lyricist,
            Call::Field(TrackField::Lyricist, "L"),
            "Lyricist",
        ),
        (
            EditField::Year,
            Call::Field(TrackField::Year, "1999"),
            "ReleaseYear",
        ),
        (
            EditField::TrackNumber,
            Call::Field(TrackField::TrackNumber, "7"),
            "TrackNo",
        ),
        (
            EditField::DiscNumber,
            Call::Field(TrackField::DiscNumber, "3"),
            "DiscNo",
        ),
        (
            EditField::PlayCount,
            Call::Field(TrackField::PlayCount, "42"),
            "DJPlayCount",
        ),
        (EditField::Key, Call::Field(TrackField::Key, "Gm"), "KeyID"),
        (EditField::Rating, Call::Rating(4), "Rating"),
        (EditField::Color, Call::Color(Some("5")), "ColorID"),
        (EditField::Comment, Call::Comment("C"), "Commnt"),
    ];
    for (field, c, column) in cases {
        assert_eq!(field.column(), column, "{field}");
        let before = row(&lib, TRACK);
        let (changed, edit) = call(&lib, TRACK, c).unwrap();
        assert_eq!(changed.rows, 1, "{field}");
        assert!(!edit.is_empty(), "{field}");
        assert_eq!(edit.content(), TRACK);
        let mut want = vec![
            column.to_string(),
            "rb_local_usn".into(),
            "updated_at".into(),
        ];
        want.sort();
        assert_eq!(moved(&before, &row(&lib, TRACK)), want, "{field}");
    }
}

/// A track that already shows the value is not written: no row, an empty
/// edit, the row as it was (`rb_local_usn` and `updated_at` included).
#[test]
fn a_track_that_shows_the_value_is_left_alone() {
    let lib = library(&LibrarySpec::default());
    let cases: [Call<'_>; 18] = [
        Call::Field(TrackField::Title, "Deep Current"),
        Call::Field(TrackField::Artist, " Alpha "),
        Call::Field(TrackField::Album, "Dawn"),
        Call::Field(TrackField::Genre, "House"),
        Call::Field(TrackField::Label, "Lab One"),
        Call::Field(TrackField::OriginalArtist, ""),
        Call::Field(TrackField::Composer, ""),
        Call::Field(TrackField::Remixer, ""),
        Call::Field(TrackField::Lyricist, ""),
        Call::Field(TrackField::Year, "2002"),
        Call::Field(TrackField::TrackNumber, "2"),
        Call::Field(TrackField::DiscNumber, "1"),
        Call::Field(TrackField::PlayCount, "1"),
        Call::Field(TrackField::Key, "8A"),
        Call::Rating(1),
        Call::Color(Some("1")),
        Call::Comment(""),
        Call::Color(Some(" 1 ")),
    ];
    let before = tables_but(&lib.copy(), &[]);
    for c in cases {
        let (changed, edit) = call(&lib, TRACK, c).unwrap();
        assert_eq!(changed.rows, 0);
        assert!(edit.is_empty());
        assert_eq!(tables_but(&lib.copy(), &[]), before);
    }
}

/// The empty values: a reference points at `""`, a number is 0, a key and
/// a colour are NULL. A new name makes one lookup row, trimmed; the same
/// name again makes none.
#[test]
fn the_empty_values_and_the_lookup_rows() {
    let lib = library(&LibrarySpec::default());
    let artists = |lib: &Lib| rows_by_id(&lib.copy(), "djmdArtist").len();
    let start = artists(&lib);
    call(
        &lib,
        TRACK,
        Call::Field(TrackField::Composer, "  New Name "),
    )
    .unwrap();
    assert_eq!(artists(&lib), start + 1);
    let id = lookup_id(&lib.copy(), "djmdArtist", "Name", "New Name").unwrap();
    assert_eq!(row(&lib, TRACK)["ComposerID"].as_deref(), Some(id.as_str()));
    call(&lib, "10000", Call::Field(TrackField::Remixer, "New Name")).unwrap();
    assert_eq!(artists(&lib), start + 1);
    assert_eq!(
        row(&lib, "10000")["RemixerID"].as_deref(),
        Some(id.as_str())
    );

    for (c, column, stored) in [
        (Call::Field(TrackField::Artist, ""), "ArtistID", Some("")),
        (Call::Field(TrackField::Genre, "  "), "GenreID", Some("")),
        (Call::Field(TrackField::Year, ""), "ReleaseYear", Some("0")),
        (
            Call::Field(TrackField::TrackNumber, " "),
            "TrackNo",
            Some("0"),
        ),
        (Call::Field(TrackField::DiscNumber, ""), "DiscNo", Some("0")),
        (
            Call::Field(TrackField::PlayCount, ""),
            "DJPlayCount",
            Some("0"),
        ),
        (Call::Field(TrackField::Key, ""), "KeyID", None),
        (Call::Color(None), "ColorID", None),
        (Call::Field(TrackField::Title, ""), "Title", Some("")),
    ] {
        let (changed, _) = call(&lib, TRACK, c).unwrap();
        assert_eq!(changed.rows, 1, "{column}");
        assert_eq!(row(&lib, TRACK)[column].as_deref(), stored, "{column}");
    }
    assert_eq!(
        artists(&lib),
        start + 1,
        "an emptied reference makes no row"
    );
}

/// No Color as upstream's app sends it: `set_color_with_undo(Some("0"))`
/// stores the text `0`, and a track whose `ColorID` is NULL already shows
/// it, so it is not written.
#[test]
fn no_colour_is_stored_as_zero_and_null_already_shows_it() {
    let lib = library(&LibrarySpec::default());
    // "Sunrise Groove" has no colour: NULL in the fixture.
    assert_eq!(row(&lib, "10000")["ColorID"], None);
    let before = tables_but(&lib.copy(), &[]);
    let (changed, edit) = call(&lib, "10000", Call::Color(Some("0"))).unwrap();
    assert_eq!(changed.rows, 0);
    assert!(edit.is_empty());
    assert_eq!(tables_but(&lib.copy(), &[]), before);

    let (changed, edit) = call(&lib, TRACK, Call::Color(Some("0"))).unwrap();
    assert_eq!(changed.rows, 1);
    assert!(!edit.is_empty());
    assert_eq!(row(&lib, TRACK)["ColorID"].as_deref(), Some("0"));
    // Stored as text, as given: `0`, not an integer and not NULL.
    let location = rbl_db::LibraryLocation {
        master_db: lib.master.clone(),
        share_root: lib.share.clone(),
        passphrase: FIXTURE_PASSPHRASE.into(),
        is_real_install: false,
    };
    let db = rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly).unwrap();
    let kind: String = db
        .connection()
        .query_row(
            "SELECT typeof(ColorID) FROM djmdContent WHERE ID = ?1",
            [TRACK],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kind, "text");
    drop(db);
    // Once "0", "0" again is not written.
    let (changed, edit) = call(&lib, TRACK, Call::Color(Some("0"))).unwrap();
    assert_eq!((changed.rows, edit.is_empty()), (0, true));
}

/// A key is looked up by its exact `ScaleName` among the live rows; any
/// other name is refused and no `djmdKey` row is made.
#[test]
fn the_key_lookup_is_exact_and_makes_no_row() {
    let lib = library(&LibrarySpec::default());
    let start = lib.copy();
    let before = tables_but(&start, &[]);
    for name in ["gm", "9A", "G minor"] {
        let Err(rbl_db::DbError::WriteRefused(message)) =
            call(&lib, TRACK, Call::Field(TrackField::Key, name))
        else {
            panic!("{name} was not refused");
        };
        assert!(
            message.contains("is not a key the library knows"),
            "{message}"
        );
        assert_eq!(tables_but(&lib.copy(), &[]), before, "{name}");
    }
    call(&lib, TRACK, Call::Field(TrackField::Key, " Gm ")).unwrap();
    let copy = lib.copy();
    let gm = lookup_id(&copy, "djmdKey", "ScaleName", "Gm").unwrap();
    assert_eq!(row(&lib, TRACK)["KeyID"].as_deref(), Some(gm.as_str()));
    let skip = ["djmdContent", "agentRegistry"];
    assert_eq!(tables_but(&copy, &skip), tables_but(&start, &skip));
}

/// The refusals `edit_track` passes through come before any write, as
/// `WriteRefused`, with these messages; a track that is not live is not a
/// track.
#[test]
fn the_refusals_come_before_any_write() {
    let lib = library(&LibrarySpec::default());
    let before = tables_but(&lib.copy(), &[]);
    for (c, says) in [
        (
            Call::Field(TrackField::Year, "abc"),
            "\"abc\" is not a whole number",
        ),
        (
            Call::Field(TrackField::Year, "10000"),
            "10000 is outside 0 to 9999",
        ),
        (
            Call::Field(TrackField::TrackNumber, "10000"),
            "10000 is outside 0 to 9999",
        ),
        (
            Call::Field(TrackField::DiscNumber, "1000"),
            "1000 is outside 0 to 999",
        ),
        (
            Call::Field(TrackField::PlayCount, "1000000"),
            "1000000 is outside 0 to 999999",
        ),
        (Call::Rating(6), "6 is not a rating between 0 and 5"),
    ] {
        let Err(rbl_db::DbError::WriteRefused(message)) = call(&lib, TRACK, c) else {
            panic!("not refused: {says}");
        };
        assert_eq!(message, says);
        assert_eq!(tables_but(&lib.copy(), &[]), before, "{says}");
    }
    let w = writer(&lib);
    assert!(w.has_track(TRACK).unwrap());
    assert!(!w.has_track("424242").unwrap());
    assert!(!w.has_track(" 10001").unwrap());
    assert!(!w.has_track("").unwrap());
}

/// `set_analysis_lock`, the call an analysis lock edit makes: one
/// transaction that sets or clears bit 7 of `Analysed` and keeps bits 0 to
/// 6 and nothing above them (105 locks to 233 and unlocks to 105; NULL is 0;
/// 256 unlocks to 0), and that writes the
/// row's `rb_local_usn` and `updated_at` and moves the counter **also when
/// the bit already holds the value**. It returns no edit, so the SDK tells
/// `changed` from the bit before and after, and its read-back expects the
/// row written. A track that is not live is refused, "Track no longer
/// exists", with nothing written (the refusal is inside the transaction,
/// before its commit).
#[test]
fn set_analysis_lock_keeps_the_other_bits_and_always_writes_the_row() {
    let lib = library(&LibrarySpec::default());
    let skip = ["djmdContent", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    let usn = |r: &BTreeMap<String, Option<String>>| -> i64 {
        r["rb_local_usn"].as_deref().unwrap().parse().unwrap()
    };
    assert_eq!(row(&lib, TRACK)["Analysed"].as_deref(), Some("105"));
    for (on, analysed) in [(true, "233"), (true, "233"), (false, "105"), (false, "105")] {
        let before = row(&lib, TRACK);
        let counted = counter(&lib);
        writer(&lib).set_analysis_lock(TRACK, on).unwrap();
        let after = row(&lib, TRACK);
        assert_eq!(after["Analysed"].as_deref(), Some(analysed), "{on}");
        assert!(usn(&after) > usn(&before), "{on}: the row is written");
        assert!(counter(&lib) > counted, "{on}");
        assert_eq!(counter(&lib), usn(&after), "{on}");
        let mut columns = moved(&before, &after);
        columns.retain(|c| c != "updated_at");
        let want: &[&str] = if before["Analysed"] == after["Analysed"] {
            &["rb_local_usn"]
        } else {
            &["Analysed", "rb_local_usn"]
        };
        assert_eq!(columns, want, "{on}");
    }
    fixture_sql(
        &lib.master,
        "UPDATE djmdContent SET Analysed = NULL WHERE ID = '10002';",
    )
    .unwrap();
    writer(&lib).set_analysis_lock("10002", false).unwrap();
    assert_eq!(row(&lib, "10002")["Analysed"].as_deref(), Some("0"));
    writer(&lib).set_analysis_lock("10002", true).unwrap();
    assert_eq!(row(&lib, "10002")["Analysed"].as_deref(), Some("128"));
    assert_eq!(tables_but(&lib.copy(), &skip), others);

    // Only bits 0 to 6 of the stored value are kept (`& 127`): a value
    // above 255 or negative loses its high bits, a real its fraction, text
    // and a blob read as 0. Why `edit_track` refuses a lock edit on any
    // `Analysed` but NULL or 0 to 255: an upstream that keeps the high bits
    // fails here.
    for (stored, on, after) in [
        ("256", false, "0"),
        ("384", true, "128"),
        ("-128", false, "0"),
        ("-1", true, "255"),
        ("105.5", true, "233"),
        ("'abc'", true, "128"),
        ("X'01'", false, "0"),
    ] {
        fixture_sql(
            &lib.master,
            &format!("UPDATE djmdContent SET Analysed = {stored} WHERE ID = '10004';"),
        )
        .unwrap();
        writer(&lib).set_analysis_lock("10004", on).unwrap();
        assert_eq!(
            row(&lib, "10004")["Analysed"].as_deref(),
            Some(after),
            "{stored} {on}"
        );
    }

    let all = tables_but(&lib.copy(), &[]);
    for id in ["424242", " 10001", ""] {
        let Err(rbl_db::DbError::WriteRefused(message)) = writer(&lib).set_analysis_lock(id, true)
        else {
            panic!("{id:?} not refused");
        };
        assert_eq!(message, "Track no longer exists", "{id:?}");
        assert_eq!(tables_but(&lib.copy(), &[]), all, "{id:?}");
    }
}

/// `agentRegistry.localUpdateCount`.
fn counter(lib: &Lib) -> i64 {
    rows_by_registry(lib)["localUpdateCount"]["int_1"]
        .as_deref()
        .unwrap()
        .parse()
        .unwrap()
}

fn rows_by_registry(lib: &Lib) -> BTreeMap<String, BTreeMap<String, Option<String>>> {
    let tables = lib.copy().tables().unwrap();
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
}

/// `delete_tracks` (Remove from Collection), what `delete_tracks` in the
/// SDK wraps: in one call, each track's row gets `rb_local_deleted = 1`
/// and its bookkeeping, every live playlist entry of it the same, and the
/// other entries of those playlists whose number moves are numbered 1 to n
/// in their order (the ones that keep their number are not written). Each
/// row gets a USN of its own; the counter ends at the last. `rows` counts
/// the tracks and their entries, not the renumbered ones. Every other row
/// of every table stays: cues, plays, Tag List and My Tag rows of the
/// removed tracks included.
#[test]
fn delete_tracks_tombstones_these_rows_and_closes_each_playlist_up() {
    let lib = library(&LibrarySpec::default());
    rows_a_delete_leaves(&lib, "10000");
    let start = lib.copy();
    let skip = ["djmdContent", "djmdSongPlaylist", "agentRegistry"];
    let others = tables_but(&start, &skip);
    let content = rows_by_id(&start, "djmdContent");
    let entries = rows_by_id(&start, "djmdSongPlaylist");
    let usn_before = counter(&lib);

    let mut w = writer(&lib);
    let changed = w
        .delete_tracks(&["10000".to_string(), "10007".to_string()])
        .unwrap();
    drop(w);
    // Two tracks, Warm-up's two entries of 10000, Peak's one of 10007.
    assert_eq!(changed.rows, 5);

    let copy = lib.copy();
    assert_eq!(tables_but(&copy, &skip), others);
    let mut usns = Vec::new();
    for (id, r) in rows_by_id(&copy, "djmdContent") {
        if id == "10000" || id == "10007" {
            assert_eq!(
                moved(&content[&id], &r),
                ["rb_local_deleted", "rb_local_usn", "updated_at"],
                "{id}"
            );
            assert_eq!(r["rb_local_deleted"].as_deref(), Some("1"));
            usns.push(r["rb_local_usn"].clone().unwrap());
        } else {
            assert_eq!(r, content[&id], "djmdContent {id}");
        }
    }
    let song = |pid: &str, n: usize| format!("fixture-song-{pid}-{n}");
    let tombstoned = [song("900002", 0), song("900002", 2), song("900003", 0)];
    // Warm-up [10000, 10001, 10000] keeps 10001, now 1; Peak [10007, 10010,
    // 10002, 10005] keeps the last three, now 1 to 3.
    let renumbered = [
        (song("900002", 1), "1"),
        (song("900003", 1), "1"),
        (song("900003", 2), "2"),
        (song("900003", 3), "3"),
    ];
    for (id, r) in rows_by_id(&copy, "djmdSongPlaylist") {
        let before = &entries[&id];
        if tombstoned.contains(&id) {
            assert_eq!(
                moved(before, &r),
                ["rb_local_deleted", "rb_local_usn", "updated_at"],
                "{id}"
            );
            assert_eq!(r["rb_local_deleted"].as_deref(), Some("1"));
            usns.push(r["rb_local_usn"].clone().unwrap());
        } else if let Some((_, n)) = renumbered.iter().find(|(e, _)| *e == id) {
            assert_eq!(
                moved(before, &r),
                ["TrackNo", "rb_local_usn", "updated_at"],
                "{id}"
            );
            assert_eq!(r["TrackNo"].as_deref(), Some(*n), "{id}");
            usns.push(r["rb_local_usn"].clone().unwrap());
        } else {
            assert_eq!(&r, before, "djmdSongPlaylist {id}");
        }
    }
    let mut usns: Vec<i64> = usns.iter().map(|u| u.parse().unwrap()).collect();
    usns.sort_unstable();
    usns.dedup();
    assert_eq!(usns.len(), 9, "no two rows share a USN");
    assert!(usns[0] > usn_before);
    assert_eq!(counter(&lib), *usns.last().unwrap());
    assert_eq!(changed.usn, *usns.last().unwrap());
}

/// An id that is not a live track is passed over: no refusal and no row
/// written. It still takes a USN, so the counter (and its `updated_at`)
/// moves; that is why the SDK gives upstream the live tracks only, each
/// once. No ids at all writes nothing.
#[test]
fn delete_tracks_passes_over_what_is_not_a_live_track() {
    let lib = library(&LibrarySpec::default());
    let skip = ["agentRegistry"];
    let before = tables_but(&lib.copy(), &skip);
    let registry = rows_by_registry(&lib);
    let usn_before = counter(&lib);

    let mut w = writer(&lib);
    let changed = w.delete_tracks(&[]).unwrap();
    drop(w);
    assert_eq!(changed.rows, 0);
    assert_eq!(rows_by_registry(&lib), registry, "no ids moves nothing");

    let mut w = writer(&lib);
    let changed = w
        .delete_tracks(&["424242".to_string(), " 10001".to_string()])
        .unwrap();
    drop(w);
    assert_eq!(changed.rows, 0);
    assert_eq!(tables_but(&lib.copy(), &skip), before, "no row written");
    assert_eq!(counter(&lib), usn_before + 2, "one USN per id given");

    // A repeated id: its row and entry once, a USN taken again.
    let mut w = writer(&lib);
    let changed = w
        .delete_tracks(&["10003".to_string(), "10003".to_string()])
        .unwrap();
    drop(w);
    // 10003 and its one entry in Loose; Loose's other entry renumbered.
    assert_eq!(changed.rows, 2);
    let rows = rows_by_id(&lib.copy(), "djmdContent");
    let row_usn: i64 = rows["10003"]["rb_local_usn"]
        .as_deref()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(counter(&lib), row_usn + 1);
}

/// The fixture's My Tags (upstream's fixture builder): the category
/// Situation with Peak and Warm-up, no track tagged.
const PEAK: &str = rbl_db::fixture::MY_TAG_PEAK;
const WARM_UP: &str = rbl_db::fixture::MY_TAG_WARM_UP;
const SITUATION: &str = rbl_db::fixture::MY_TAG_CATEGORY;

/// `update_my_tags_with_undo`, the call `edit_my_tags` makes.
fn my_tags(
    lib: &Lib,
    id: &str,
    tags: &[&str],
    op: rbl_db::write::MyTagOperation,
) -> rbl_db::Result<(rbl_db::write::Changed, rbl_db::write::TrackTagEdit)> {
    let tags: Vec<String> = tags.iter().map(ToString::to_string).collect();
    writer(lib).update_my_tags_with_undo(id, &tags, op)
}

/// The `djmdSongMyTag` rows of `track`, by row id.
fn song_rows(lib: &Lib, track: &str) -> BTreeMap<String, BTreeMap<String, Option<String>>> {
    rows_by_id(&lib.copy(), "djmdSongMyTag")
        .into_iter()
        .filter(|(_, r)| r["ContentID"].as_deref() == Some(track))
        .collect()
}

/// `update_my_tags_with_undo`, what `edit_my_tags` wraps, for each
/// operation: a tag new to the track gets one row (its columns as below),
/// numbered one past the highest live number of that tag; a membership
/// taken off is tombstoned (`rb_local_deleted`, `rb_local_usn`,
/// `updated_at`); the rows one call writes share one update number, which
/// the counter then holds; `rows` counts them. Repeated ids count once.
/// Every other table, and every other track's rows, stay.
#[test]
fn update_my_tags_with_undo_writes_these_rows() {
    use rbl_db::write::MyTagOperation::{Add, Remove, Replace};
    let lib = library(&LibrarySpec::default());
    let skip = ["djmdSongMyTag", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    assert!(rows_by_id(&lib.copy(), "djmdSongMyTag").is_empty());

    // Add: one row, the first of Peak's list; then another track's, the
    // second.
    let counted = counter(&lib);
    let (changed, edit) = my_tags(&lib, TRACK, &[PEAK, PEAK], Add).unwrap();
    assert!(!edit.is_empty());
    assert_eq!(changed.rows, 1);
    assert!(changed.usn > counted);
    assert_eq!(counter(&lib), changed.usn);
    let rows = song_rows(&lib, TRACK);
    let [(first_id, first)] = rows.iter().collect::<Vec<_>>()[..] else {
        panic!("{rows:?}");
    };
    let usn = changed.usn.to_string();
    let filled: Vec<(&str, Option<&str>)> = first
        .iter()
        .filter(|(c, _)| !["ID", "UUID", "created_at", "updated_at"].contains(&c.as_str()))
        .map(|(c, v)| (c.as_str(), v.as_deref()))
        .collect();
    assert_eq!(
        filled,
        [
            ("ContentID", Some(TRACK)),
            ("MyTagID", Some(PEAK)),
            ("TrackNo", Some("1")),
            ("rb_data_status", Some("0")),
            ("rb_local_data_status", Some("0")),
            ("rb_local_deleted", Some("0")),
            ("rb_local_synced", Some("0")),
            ("rb_local_usn", Some(usn.as_str())),
            ("usn", None),
        ]
    );
    assert!(first["UUID"].is_some() && first["UUID"].as_deref() != Some(first_id.as_str()));
    assert_eq!(first["created_at"], first["updated_at"]);
    let (first_id, first) = (first_id.clone(), first.clone());
    let (changed, _) = my_tags(&lib, "10002", &[PEAK], Add).unwrap();
    assert_eq!(changed.rows, 1);
    let other = song_rows(&lib, "10002");
    assert_eq!(
        other.values().next().unwrap()["TrackNo"].as_deref(),
        Some("2")
    );

    // Replace Peak with Warm-up: Peak's row tombstoned, a Warm-up row
    // added, one update number for both, the counter at it.
    let (changed, _) = my_tags(&lib, TRACK, &[WARM_UP], Replace).unwrap();
    assert_eq!(changed.rows, 2);
    let usn = changed.usn.to_string();
    assert_eq!(counter(&lib), changed.usn);
    let rows = song_rows(&lib, TRACK);
    assert_eq!(
        moved(&first, &rows[&first_id]),
        ["rb_local_deleted", "rb_local_usn", "updated_at"]
    );
    assert_eq!(rows[&first_id]["rb_local_deleted"].as_deref(), Some("1"));
    assert_eq!(
        rows[&first_id]["rb_local_usn"].as_deref(),
        Some(usn.as_str())
    );
    let warm: Vec<_> = rows
        .values()
        .filter(|r| r["MyTagID"].as_deref() == Some(WARM_UP))
        .collect();
    assert_eq!(warm.len(), 1);
    assert_eq!(warm[0]["rb_local_usn"].as_deref(), Some(usn.as_str()));
    assert_eq!(warm[0]["TrackNo"].as_deref(), Some("1"));
    assert_eq!(
        song_rows(&lib, "10002"),
        other,
        "the other track's rows stay"
    );

    // Remove, and Replace with none: tombstoned. A tombstoned row is not
    // counted in the numbering: with both Peak rows gone, a new one is 1.
    let (changed, _) = my_tags(&lib, TRACK, &[WARM_UP], Remove).unwrap();
    assert_eq!(changed.rows, 1);
    let (changed, _) = my_tags(&lib, "10002", &[], Replace).unwrap();
    assert_eq!(changed.rows, 1);
    let (changed, _) = my_tags(&lib, "10003", &[PEAK], Add).unwrap();
    assert_eq!(changed.rows, 1);
    let third = song_rows(&lib, "10003");
    assert_eq!(
        third.values().next().unwrap()["TrackNo"].as_deref(),
        Some("1")
    );
    let live = rows_by_id(&lib.copy(), "djmdSongMyTag")
        .values()
        .filter(|r| r["rb_local_deleted"].as_deref() == Some("0"))
        .count();
    assert_eq!(live, 1);
    assert_eq!(tables_but(&lib.copy(), &skip), others);
}

/// `update_my_tags_with_undo` writes nothing, the counter included, when
/// the track's set stays, whichever way it is asked for. `edit_my_tags`
/// reads back that nothing was written then.
#[test]
fn update_my_tags_with_undo_writes_nothing_when_the_set_stays() {
    use rbl_db::write::MyTagOperation::{Add, Remove, Replace};
    let lib = library(&LibrarySpec::default());
    my_tags(&lib, TRACK, &[PEAK], Add).unwrap();
    let all = tables_but(&lib.copy(), &[]);
    let cases: [(&[&str], rbl_db::write::MyTagOperation); 7] = [
        (&[PEAK], Replace),
        (&[PEAK, PEAK], Replace),
        (&[PEAK], Add),
        (&[], Add),
        (&[WARM_UP], Remove),
        (&[], Remove),
        (&[], Replace),
    ];
    for (tags, op) in cases {
        let id = if tags.is_empty() && op == Replace {
            "10002"
        } else {
            TRACK
        };
        let (changed, edit) = my_tags(&lib, id, tags, op).unwrap();
        assert_eq!(changed.rows, 0, "{op:?} {tags:?}");
        assert!(edit.is_empty(), "{op:?} {tags:?}");
        assert_eq!(tables_but(&lib.copy(), &[]), all, "{op:?} {tags:?}");
    }
}

/// `update_my_tags_with_undo` refuses, before any write and on every
/// operation, a tag that is not a live tag's id: an unknown id, the
/// category, a deleted tag, an empty or padded id, with `no My Tag <id>`
/// (the first in sorted order), and a track that is not live, `no track
/// <id>`, before the tags. `edit_my_tags` takes the first as the tag's
/// refusal (`invalid_value`). A live tag whose category is gone is not
/// refused: upstream checks the tag's own row only.
#[test]
fn update_my_tags_with_undo_refuses_before_any_write() {
    use rbl_db::write::MyTagOperation::{Add, Remove, Replace};
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        &format!(
            "INSERT INTO djmdMyTag (ID, Seq, Name, Attribute, ParentID, UUID, rb_local_deleted, \
             created_at, updated_at) VALUES \
             ('700009', 3, 'Gone', 0, '{SITUATION}', 'gone', 1, '2026-01-01', '2026-01-01'), \
             ('700010', 1, 'Orphan', 0, '700099', 'orphan', 0, '2026-01-01', '2026-01-01');"
        ),
    )
    .unwrap();
    my_tags(&lib, TRACK, &[PEAK], Add).unwrap();
    let all = tables_but(&lib.copy(), &[]);
    for bad in ["424242", SITUATION, "700009", "", " 700002"] {
        for op in [Replace, Add, Remove] {
            for tags in [vec![bad], vec![WARM_UP, bad]] {
                let Err(rbl_db::DbError::WriteRefused(message)) = my_tags(&lib, TRACK, &tags, op)
                else {
                    panic!("{op:?} {tags:?} not refused");
                };
                assert_eq!(message, format!("no My Tag {bad}"), "{op:?} {tags:?}");
                assert_eq!(tables_but(&lib.copy(), &[]), all, "{op:?} {tags:?}");
            }
        }
    }
    for id in ["424242", " 10001", ""] {
        let Err(rbl_db::DbError::WriteRefused(message)) = my_tags(&lib, id, &["424242"], Add)
        else {
            panic!("{id:?} not refused");
        };
        assert_eq!(message, format!("no track {id}"));
        assert_eq!(tables_but(&lib.copy(), &[]), all, "{id:?}");
    }
    let (changed, _) = my_tags(&lib, TRACK, &["700010"], Add).unwrap();
    assert_eq!(changed.rows, 1, "a tag of no live category is taken");
}

// ------------------------------------------------------------ playlists
//
// What `edit_playlist` wraps: `create_with_undo`, `rename_with_undo` and
// `delete_playlist_with_undo`. Each pin below is a behaviour the SDK relies
// on or guards; an upstream that changes one fails here.

/// One `djmdPlaylist` row by id.
fn node_row(lib: &Lib, id: &str) -> BTreeMap<String, Option<String>> {
    rows_by_id(&lib.copy(), "djmdPlaylist").remove(id).unwrap()
}

/// The live children of `parent`, by `Seq` then `ID`, with their `Seq`.
fn kids(lib: &Lib, parent: &str) -> Vec<(String, String)> {
    let mut out: Vec<(i64, String, String)> = rows_by_id(&lib.copy(), "djmdPlaylist")
        .into_iter()
        .filter(|(_, r)| {
            r["ParentID"].as_deref() == Some(parent)
                && r["rb_local_deleted"].as_deref() == Some("0")
        })
        .map(|(id, r)| {
            let seq = r["Seq"].clone().unwrap();
            (seq.parse().unwrap(), id, seq)
        })
        .collect();
    out.sort();
    out.into_iter().map(|(_, id, seq)| (id, seq)).collect()
}

/// A `djmdPlaylist` row's `rb_local_usn`.
fn usn_of(row: &BTreeMap<String, Option<String>>) -> i64 {
    row["rb_local_usn"].as_deref().unwrap().parse().unwrap()
}

/// `create_with_undo` without an index: one transaction, one new row (a
/// decimal id with no leading zero, which the library reads can address),
/// `Seq` one past the parent's highest, no artwork, no rule, the counter at
/// its USN; nothing else written. With an index: a second transaction,
/// upstream's move, numbers every child of the parent 0 to n in the new
/// order and writes each row, also one whose `Seq` stays; each its own USN.
#[test]
fn create_with_undo_appends_or_numbers_every_sibling() {
    use rbl_db::write::{ATTRIBUTE_FOLDER, ATTRIBUTE_PLAYLIST, ROOT};
    let lib = library(&LibrarySpec::default());
    let skip = ["djmdPlaylist", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    let rows = rows_by_id(&lib.copy(), "djmdPlaylist");
    let usn_before = counter(&lib);

    let mut w = writer(&lib);
    let (id, creation) = w
        .create_with_undo("Pinned", "900001", ATTRIBUTE_FOLDER, None)
        .unwrap();
    drop(w);
    assert_eq!(creation.id(), id);
    assert_eq!(id.parse::<u64>().unwrap().to_string(), id);
    let now = rows_by_id(&lib.copy(), "djmdPlaylist");
    let new: Vec<&String> = now.keys().filter(|k| !rows.contains_key(*k)).collect();
    assert_eq!(new, [&id]);
    for (k, r) in &rows {
        assert_eq!(&now[k], r, "{k}");
    }
    let made = &now[&id];
    let v = |c: &str| made[c].as_deref();
    assert_eq!(
        (v("Name"), v("ParentID"), v("Attribute"), v("Seq")),
        (Some("Pinned"), Some("900001"), Some("1"), Some("3"))
    );
    assert_eq!((v("ImagePath"), v("SmartList")), (None, None));
    assert_eq!(v("rb_local_deleted"), Some("0"));
    assert_eq!(v("created_at"), v("updated_at"));
    assert!(usn_of(made) > usn_before);
    assert_eq!(counter(&lib), usn_of(made));
    assert_eq!(tables_but(&lib.copy(), &skip), others);

    // At an index, at the top: every top node numbered 0 to n, written.
    let rows = rows_by_id(&lib.copy(), "djmdPlaylist");
    let usn_before = counter(&lib);
    let mut w = writer(&lib);
    let (top, _) = w
        .create_with_undo("First", ROOT, ATTRIBUTE_PLAYLIST, Some(0))
        .unwrap();
    drop(w);
    assert_eq!(
        kids(&lib, ROOT),
        [
            (top.clone(), "0".to_string()),
            ("900001".into(), "1".into()),
            ("900004".into(), "2".into()),
            ("900005".into(), "3".into()),
            ("900006".into(), "4".into()),
        ]
    );
    let now = rows_by_id(&lib.copy(), "djmdPlaylist");
    let mut usns = vec![usn_of(&now[&top])];
    for id in ["900001", "900004", "900005", "900006"] {
        // Each keeps its Seq (1 to 4) and is written all the same.
        assert_eq!(
            moved(&rows[id], &now[id]),
            ["rb_local_usn", "updated_at"],
            "{id}"
        );
        usns.push(usn_of(&now[id]));
    }
    usns.sort_unstable();
    usns.dedup();
    assert_eq!(usns.len(), 5, "each row its own USN");
    assert!(usns[0] > usn_before);
    assert_eq!(counter(&lib), *usns.last().unwrap());
    for (k, r) in &rows {
        if !["900001", "900004", "900005", "900006"].contains(&k.as_str()) {
            assert_eq!(&now[k], r, "{k}");
        }
    }
    // Past the last: last.
    let mut w = writer(&lib);
    let (far, _) = w
        .create_with_undo("Far", "900001", ATTRIBUTE_PLAYLIST, Some(99))
        .unwrap();
    drop(w);
    assert_eq!(kids(&lib, "900001").last().unwrap().0, far);
}

/// The hole `edit_playlist` closes (`wrong_kind`): upstream's crate checks
/// only that the parent is a live node, so it writes a child under a
/// playlist and under an intelligent playlist, with an index or without.
/// Upstream's app never sends one (its tree puts a new playlist inside a
/// folder or beside a playlist). An upstream that refuses it itself shows
/// up here.
#[test]
fn the_crate_writes_a_child_under_a_playlist() {
    use rbl_db::write::{ATTRIBUTE_FOLDER, ATTRIBUTE_PLAYLIST};
    let lib = library(&LibrarySpec::default());
    for (parent, attribute, index) in [
        ("900002", ATTRIBUTE_PLAYLIST, None),
        ("900005", ATTRIBUTE_FOLDER, Some(0)),
        ("900006", ATTRIBUTE_PLAYLIST, None),
        ("900006", ATTRIBUTE_FOLDER, Some(0)),
    ] {
        let mut w = writer(&lib);
        let (id, _) = w
            .create_with_undo("Child", parent, attribute, index)
            .unwrap_or_else(|e| panic!("{parent}: refused: {e}"));
        drop(w);
        let row = node_row(&lib, &id);
        assert_eq!(row["ParentID"].as_deref(), Some(parent));
        assert_eq!(row["rb_local_deleted"].as_deref(), Some("0"));
    }
}

/// A parent that is not a live node is refused, "no playlist or folder
/// <parent>", inside the transaction before the row is written: every table
/// as it was, the counter too. The SDK refuses it first (`not_found`) and
/// tells this one apart by its message if a race lets it through.
#[test]
fn create_refuses_a_parent_that_is_not_live_before_it_writes() {
    use rbl_db::write::ATTRIBUTE_PLAYLIST;
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        "UPDATE djmdPlaylist SET rb_local_deleted = 1 WHERE ID = '900004';",
    )
    .unwrap();
    let before = tables_but(&lib.copy(), &[]);
    for (parent, index) in [("424242", None), ("900004", Some(0)), (" 900001", None)] {
        let mut w = writer(&lib);
        let Err(rbl_db::DbError::WriteRefused(message)) =
            w.create_with_undo("Child", parent, ATTRIBUTE_PLAYLIST, index)
        else {
            panic!("{parent:?} not refused");
        };
        drop(w);
        assert_eq!(message, format!("no playlist or folder {parent}"));
        assert_eq!(tables_but(&lib.copy(), &[]), before, "{parent:?}");
    }
}

/// A create at an index is two transactions: the node, then upstream's move
/// to the index. The move walks the parent's parents (`is_descendant`) and
/// fails after the first transaction committed: the create is an error, yet
/// the node is in the library, last under its parent. It fails at 256 rows
/// or more from the parent up (255 walk), on parents that loop, on a
/// `ParentID` that is not text (NULL or a blob: it reads them as text), and
/// when the update counter overflows between the two (one short of its
/// maximum before). Why `edit_playlist` refuses an index under such a
/// parent, its bound being upstream's 256, and names the node a failed
/// create made (`library_changed: true`). Without an index the same parents
/// take the node in one transaction.
#[test]
fn a_create_at_an_index_is_two_transactions() {
    use rbl_db::write::ATTRIBUTE_PLAYLIST;
    use std::fmt::Write as _;
    let lib = library(&LibrarySpec::default());
    let stamp = "'2026-01-01 00:00:00.000 +00:00'";
    let mut sql = String::from("BEGIN;\n");
    for level in 1..=256_u32 {
        let parent = if level == 1 {
            "root".to_string()
        } else {
            (600_000 + level - 1).to_string()
        };
        writeln!(
            sql,
            "INSERT INTO djmdPlaylist (ID, Seq, Name, Attribute, ParentID, UUID, \
             rb_local_deleted, rb_local_usn, created_at, updated_at) VALUES \
             ('{}', 1, 'L{level}', 1, '{parent}', 'deep-{level}', 0, 1000, {stamp}, {stamp});",
            600_000 + level
        )
        .unwrap();
    }
    writeln!(
        sql,
        "UPDATE djmdPlaylist SET ParentID = '900004' WHERE ID = '900004';
         INSERT INTO djmdPlaylist (ID, Seq, Name, Attribute, ParentID, UUID, \
             rb_local_deleted, rb_local_usn, created_at, updated_at) VALUES \
             ('700004', 7, 'D', 1, NULL, 'no-parent', 0, 1000, {stamp}, {stamp}), \
             ('700005', 8, 'E', 1, X'726F6F74', 'blob-parent', 0, 1000, {stamp}, {stamp});
         COMMIT;"
    )
    .unwrap();
    fixture_sql(&lib.master, &sql).unwrap();

    // 255 rows from the parent up walk; the node goes to its index.
    let mut w = writer(&lib);
    let (walked, _) = w
        .create_with_undo("Walks", "600255", ATTRIBUTE_PLAYLIST, Some(0))
        .unwrap();
    drop(w);
    assert_eq!(kids(&lib, "600255")[0].0, walked);

    // `true`: upstream's own refusal of a walk too deep or looping;
    // `false`: its read of a `ParentID` that is not text.
    for (parent, refused) in [
        ("600256", true),
        ("900004", true),
        ("700004", false),
        ("700005", false),
    ] {
        let before: Vec<String> = kids(&lib, parent).into_iter().map(|(id, _)| id).collect();
        let mut w = writer(&lib);
        let Err(e) = w.create_with_undo("Partial", parent, ATTRIBUTE_PLAYLIST, Some(0)) else {
            panic!("{parent}: the move did not fail");
        };
        drop(w);
        let as_said = if refused {
            matches!(&e, rbl_db::DbError::WriteRefused(m)
                if m == "cyclic or excessively deep playlist tree")
        } else {
            matches!(&e, rbl_db::DbError::Sqlite(e)
                if e.to_string().contains("Invalid column type"))
        };
        assert!(as_said, "{parent}: {e}");
        let after: Vec<String> = kids(&lib, parent).into_iter().map(|(id, _)| id).collect();
        assert_eq!(after.len(), before.len() + 1, "{parent}: the node is made");
        let made = after.last().unwrap();
        assert!(!before.contains(made), "{parent}: last");
        assert_eq!(node_row(&lib, made)["Name"].as_deref(), Some("Partial"));

        let mut w = writer(&lib);
        w.create_with_undo("Whole", parent, ATTRIBUTE_PLAYLIST, None)
            .unwrap();
    }

    // The update counter one short of its maximum: the node takes the last
    // USN, the move overflows.
    fixture_sql(
        &lib.master,
        "UPDATE agentRegistry SET int_1 = 9223372036854775806 \
         WHERE registry_id = 'localUpdateCount';",
    )
    .unwrap();
    let before: Vec<String> = kids(&lib, "900001").into_iter().map(|(id, _)| id).collect();
    let mut w = writer(&lib);
    let Err(rbl_db::DbError::WriteRefused(message)) =
        w.create_with_undo("Overflow", "900001", ATTRIBUTE_PLAYLIST, Some(0))
    else {
        panic!("the move did not overflow");
    };
    drop(w);
    assert_eq!(message, "local update counter overflow");
    let after: Vec<String> = kids(&lib, "900001").into_iter().map(|(id, _)| id).collect();
    assert_eq!(after.len(), before.len() + 1, "the node is made");
    assert_eq!(counter(&lib), i64::MAX);
}

/// `rename_with_undo`: one transaction that writes `Name`, `rb_local_usn`
/// and `updated_at` and moves the counter, **also when the name is the
/// same**. One row. Nothing else on the row or in any other table. A fact
/// about the crate: `edit_playlist` does not call it for the name a node
/// has, as upstream's app does not.
#[test]
fn rename_with_undo_always_writes_the_row() {
    let lib = library(&LibrarySpec::default());
    let skip = ["djmdPlaylist", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    let rows = rows_by_id(&lib.copy(), "djmdPlaylist");
    for (name, want) in [
        ("Loose", &["rb_local_usn", "updated_at"][..]),
        ("Free", &["Name", "rb_local_usn", "updated_at"]),
    ] {
        let before = node_row(&lib, "900005");
        let counted = counter(&lib);
        let mut w = writer(&lib);
        let (changed, _) = w.rename_with_undo("900005", name).unwrap();
        drop(w);
        assert_eq!(changed.rows, 1, "{name}");
        let after = node_row(&lib, "900005");
        assert_eq!(moved(&before, &after), want, "{name}");
        assert!(usn_of(&after) > usn_of(&before), "{name}");
        assert!(usn_of(&after) > counted && counter(&lib) == usn_of(&after));
    }
    assert_eq!(tables_but(&lib.copy(), &skip), others);
    let now = rows_by_id(&lib.copy(), "djmdPlaylist");
    for (k, r) in &rows {
        if k != "900005" {
            assert_eq!(&now[k], r, "{k}");
        }
    }
}

/// `rename_with_undo` reads the name it replaces as text first, before it
/// writes: a node that is not live ("Query returned no rows"), and a name
/// stored as NULL or as a blob (`Name` has text affinity, so only those are
/// not text), fail there, not as `WriteRefused`, with nothing written. Why
/// `edit_playlist` refuses those first.
#[test]
fn rename_with_undo_reads_the_old_name_as_text_first() {
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        "UPDATE djmdPlaylist SET Name = NULL WHERE ID = '900005';
         UPDATE djmdPlaylist SET Name = X'5065616B' WHERE ID = '900003';
         UPDATE djmdPlaylist SET Name = 7 WHERE ID = '900002';
         UPDATE djmdPlaylist SET rb_local_deleted = 1 WHERE ID = '900004';",
    )
    .unwrap();
    let rows = rows_by_id(&lib.copy(), "djmdPlaylist");
    // A number is stored as text: `Name` has text affinity.
    assert_eq!(rows["900002"]["Name"].as_deref(), Some("7"));
    let before = tables_but(&lib.copy(), &[]);
    for id in ["900005", "900003", "900004", "424242"] {
        let mut w = writer(&lib);
        match w.rename_with_undo(id, "New") {
            Err(rbl_db::DbError::Sqlite(e)) => {
                let text = e.to_string();
                assert!(
                    text.contains("Invalid column type") || text.contains("Query returned no rows"),
                    "{id}: {text}"
                );
            }
            other => panic!("{id}: {other:?}"),
        }
        drop(w);
        assert_eq!(tables_but(&lib.copy(), &[]), before, "{id}");
    }
}

/// `delete_playlist_with_undo`: one transaction that tombstones the node,
/// every live node under it and every live track entry of each
/// (`rb_local_deleted`, `rb_local_usn`, `updated_at` only): per node, its
/// entries take one USN together, then the node the next. `rows` counts the
/// nodes and the entries; `PlaylistDeletion` names them. The siblings keep
/// their `Seq`, the tracks stay live, nothing else is written.
#[test]
fn delete_playlist_with_undo_tombstones_the_subtree_and_its_entries() {
    let lib = library(&LibrarySpec::default());
    let skip = ["djmdPlaylist", "djmdSongPlaylist", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    let rows = rows_by_id(&lib.copy(), "djmdPlaylist");
    let entries = rows_by_id(&lib.copy(), "djmdSongPlaylist");
    let usn_before = counter(&lib);

    let mut w = writer(&lib);
    let (changed, deletion) = w.delete_playlist_with_undo("900001").unwrap();
    drop(w);
    assert_eq!(changed.rows, 3 + 7);
    let mut nodes = deletion.playlist_ids.clone();
    nodes.sort();
    assert_eq!(nodes, ["900001", "900002", "900003"]);
    let mut gone = deletion.membership_ids.clone();
    gone.sort();
    let mut want: Vec<String> = entries
        .iter()
        .filter(|(_, r)| ["900002", "900003"].contains(&r["PlaylistID"].as_deref().unwrap()))
        .map(|(id, _)| id.clone())
        .collect();
    want.sort();
    assert_eq!(gone, want);

    assert_eq!(tables_but(&lib.copy(), &skip), others);
    let now = rows_by_id(&lib.copy(), "djmdPlaylist");
    for (k, r) in &rows {
        let want: &[&str] = if nodes.contains(k) {
            &["rb_local_deleted", "rb_local_usn", "updated_at"]
        } else {
            &[]
        };
        assert_eq!(moved(r, &now[k]), want, "{k}");
    }
    let entries_now = rows_by_id(&lib.copy(), "djmdSongPlaylist");
    for (k, r) in &entries {
        let want: &[&str] = if gone.contains(k) {
            &["rb_local_deleted", "rb_local_usn", "updated_at"]
        } else {
            &[]
        };
        assert_eq!(moved(r, &entries_now[k]), want, "{k}");
    }
    for node in ["900002", "900003"] {
        let node_usn = usn_of(&now[node]);
        let entry_usns: Vec<i64> = entries_now
            .values()
            .filter(|r| r["PlaylistID"].as_deref() == Some(node))
            .map(usn_of)
            .collect();
        assert!(entry_usns.iter().all(|&u| u == node_usn - 1), "{node}");
        assert!(node_usn - 1 > usn_before);
    }
    assert_eq!(counter(&lib), changed.usn);
    assert_eq!(lib.copy().info().tracks, 12);
}

/// A node that is not live is refused, "no playlist or folder <id>", inside
/// the transaction before anything is written. The SDK refuses it first
/// (`not_found`) and tells this one apart by its message.
#[test]
fn delete_refuses_a_node_that_is_not_live_before_it_writes() {
    let lib = library(&LibrarySpec::default());
    let before = tables_but(&lib.copy(), &[]);
    for id in ["424242", " 900001", ""] {
        let mut w = writer(&lib);
        let Err(rbl_db::DbError::WriteRefused(message)) = w.delete_playlist_with_undo(id) else {
            panic!("{id:?} not refused");
        };
        drop(w);
        assert_eq!(message, format!("no playlist or folder {id}"));
        assert_eq!(tables_but(&lib.copy(), &[]), before, "{id:?}");
    }
}

// ------------------------------------------------------- playlist members
//
// What `edit_playlist`'s member edits wrap: `add_tracks_with_undo`,
// `remove_tracks_with_undo` and `reorder_with_undo`. Each pin below is a
// behaviour the SDK relies on or guards; an upstream that changes one fails
// here.

/// The live entries of a playlist as `(ID, ContentID, TrackNo)`, by
/// `TrackNo` then `ID`.
fn members_of(lib: &Lib, playlist: &str) -> Vec<(String, String, i64)> {
    let mut out: Vec<(String, String, i64)> = rows_by_id(&lib.copy(), "djmdSongPlaylist")
        .into_iter()
        .filter(|(_, r)| {
            r["PlaylistID"].as_deref() == Some(playlist)
                && r["rb_local_deleted"].as_deref() == Some("0")
        })
        .map(|(id, r)| {
            let no = r["TrackNo"].as_deref().unwrap().parse().unwrap();
            (id, r["ContentID"].clone().unwrap(), no)
        })
        .collect();
    out.sort_by(|a, b| (a.2, &a.0).cmp(&(b.2, &b.0)));
    out
}

/// A playlist's tracks and their numbers, in its order.
fn numbered(lib: &Lib, playlist: &str) -> Vec<(String, i64)> {
    members_of(lib, playlist)
        .into_iter()
        .map(|(_, track, no)| (track, no))
        .collect()
}

fn ids_of(tracks: &[&str]) -> Vec<String> {
    tracks.iter().map(ToString::to_string).collect()
}

fn add(
    lib: &Lib,
    playlist: &str,
    tracks: &[&str],
    allow_duplicates: bool,
) -> rbl_db::Result<(rbl_db::write::Changed, Vec<String>)> {
    writer(lib)
        .add_tracks_with_undo(playlist, &ids_of(tracks), allow_duplicates)
        .map(|(changed, addition)| (changed, addition.added().to_vec()))
}

fn remove(lib: &Lib, playlist: &str, tracks: &[&str]) -> rbl_db::Result<rbl_db::write::Changed> {
    writer(lib)
        .remove_tracks_with_undo(playlist, &ids_of(tracks))
        .map(|(changed, _)| changed)
}

fn reorder(lib: &Lib, playlist: &str, order: &[&str]) -> rbl_db::Result<rbl_db::write::Changed> {
    writer(lib)
        .reorder_with_undo(playlist, &ids_of(order))
        .map(|(changed, _)| changed)
}

fn owned(pairs: &[(&str, i64)]) -> Vec<(String, i64)> {
    pairs.iter().map(|(t, n)| ((*t).to_string(), *n)).collect()
}

/// `add_tracks_with_undo`: new entries at the end, in the order given,
/// numbered on from the highest `TrackNo` (a gap kept); a track the
/// playlist holds passed over, added again with duplicates allowed; one
/// USN each, counted up, the counter at the last (`usn`); its Undo record
/// names the new rows; every entry before and every other table as it was.
/// Nothing new writes nothing, the counter included.
#[test]
fn add_tracks_with_undo_appends_numbered_on() {
    let lib = library(&LibrarySpec::default());
    let skip = ["djmdSongPlaylist", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    let entries = rows_by_id(&lib.copy(), "djmdSongPlaylist");
    let usn_before = counter(&lib);

    let (changed, added) = add(&lib, "900005", &["10006", "10003", "10007"], false).unwrap();
    assert_eq!(changed.rows, 2);
    assert_eq!(
        numbered(&lib, "900005"),
        owned(&[("10003", 1), ("10004", 2), ("10006", 3), ("10007", 4)])
    );
    let now = rows_by_id(&lib.copy(), "djmdSongPlaylist");
    let mut new: Vec<&String> = now.keys().filter(|k| !entries.contains_key(*k)).collect();
    new.sort();
    let mut named: Vec<&String> = added.iter().collect();
    named.sort();
    assert_eq!(new, named, "the Undo record names the new rows");
    for (k, r) in &entries {
        assert_eq!(&now[k], r, "{k}");
    }
    let usns: Vec<i64> = members_of(&lib, "900005")[2..]
        .iter()
        .map(|(id, _, _)| usn_of(&now[id]))
        .collect();
    assert_eq!(
        usns,
        [usns[0], usns[0] + 1],
        "counted up, in the order given"
    );
    assert!(usns[0] > usn_before);
    assert_eq!((counter(&lib), changed.usn), (usns[1], usns[1]));
    for id in &new {
        let r = &now[*id];
        assert_eq!(r["PlaylistID"].as_deref(), Some("900005"));
        assert_eq!(r["rb_local_deleted"].as_deref(), Some("0"));
        assert_eq!(r["created_at"], r["updated_at"]);
    }
    assert_eq!(tables_but(&lib.copy(), &skip), others);

    // Duplicates allowed: added again.
    let (changed, _) = add(&lib, "900005", &["10003"], true).unwrap();
    assert_eq!(changed.rows, 1);
    assert_eq!(
        numbered(&lib, "900005").last().unwrap(),
        &("10003".into(), 5)
    );

    // Nothing new: nothing written, the counter as it was.
    let all = tables_but(&lib.copy(), &[]);
    let (changed, added) = add(&lib, "900005", &["10003", "10006"], false).unwrap();
    assert_eq!((changed.rows, added.len()), (0, 0));
    assert_eq!(tables_but(&lib.copy(), &[]), all);

    // A gap: on from the highest.
    fixture_sql(
        &lib.master,
        "UPDATE djmdSongPlaylist SET TrackNo = 9 WHERE ID = 'fixture-song-900003-3';",
    )
    .unwrap();
    add(&lib, "900003", &["10011"], false).unwrap();
    assert_eq!(
        numbered(&lib, "900003"),
        owned(&[
            ("10007", 1),
            ("10010", 2),
            ("10002", 3),
            ("10005", 9),
            ("10011", 10)
        ])
    );
}

/// An add's refusals, each before anything is written: a track that is not
/// live (missing, or deleted) refuses the whole add, inside its
/// transaction (`Conflict`, "track <id> is no longer in the collection"),
/// the tracks before it rolled back; a target that is not a live node,
/// "no playlist <id>". An intelligent playlist is refused by the add, the
/// remove and the reorder alike. The SDK refuses each first (`not_found`,
/// `wrong_kind`) and tells these apart by their messages should a race let
/// one through.
#[test]
fn member_calls_refuse_before_they_write() {
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        "UPDATE djmdContent SET rb_local_deleted = 1 WHERE ID = '10008';
         UPDATE djmdPlaylist SET rb_local_deleted = 1 WHERE ID = '900004';",
    )
    .unwrap();
    let before = tables_but(&lib.copy(), &[]);
    for gone in ["424242", "10008"] {
        let Err(rbl_db::DbError::Conflict(message)) =
            add(&lib, "900005", &["10006", gone, "10007"], false)
        else {
            panic!("{gone}: not refused");
        };
        assert_eq!(
            message,
            format!("track {gone} is no longer in the collection")
        );
        assert_eq!(tables_but(&lib.copy(), &[]), before, "{gone}");
    }
    for node in ["424242", "900004"] {
        let Err(rbl_db::DbError::WriteRefused(message)) = add(&lib, node, &["10006"], true) else {
            panic!("{node}: not refused");
        };
        assert_eq!(message, format!("no playlist {node}"));
        assert_eq!(tables_but(&lib.copy(), &[]), before, "{node}");
    }
    let smart = "an intelligent playlist's tracks are its rule; they cannot be edited by hand";
    for (what, result) in [
        ("add", add(&lib, "900006", &["10006"], true).map(|(c, _)| c)),
        ("remove", remove(&lib, "900006", &["10006"])),
        ("reorder", reorder(&lib, "900006", &["10006"])),
    ] {
        let Err(rbl_db::DbError::WriteRefused(message)) = result else {
            panic!("{what}: not refused: {result:?}");
        };
        assert_eq!(message, smart, "{what}");
        assert_eq!(tables_but(&lib.copy(), &[]), before, "{what}");
    }
}

/// The hole `edit_playlist` closes (`wrong_kind`): upstream's add checks
/// only that the target is a live node and not an intelligent playlist, so
/// it writes entries under a folder; its remove and reorder check no kind,
/// and write a folder's entries. Upstream's app takes dropped tracks only
/// on a playlist. An upstream that refuses a folder itself shows up here.
#[test]
fn the_crate_writes_tracks_under_a_folder() {
    let lib = library(&LibrarySpec::default());
    for folder in ["900001", "900004"] {
        let (changed, _) = add(&lib, folder, &["10006", "10007"], false)
            .unwrap_or_else(|e| panic!("{folder}: refused: {e}"));
        assert_eq!(changed.rows, 2, "{folder}");
        assert_eq!(
            numbered(&lib, folder),
            owned(&[("10006", 1), ("10007", 2)]),
            "{folder}"
        );
        assert_eq!(
            reorder(&lib, folder, &["10007"]).unwrap().rows,
            2,
            "{folder}"
        );
        assert_eq!(
            numbered(&lib, folder),
            owned(&[("10007", 1), ("10006", 2)]),
            "{folder}"
        );
        assert_eq!(
            remove(&lib, folder, &["10007"]).unwrap().rows,
            1,
            "{folder}"
        );
        assert_eq!(numbered(&lib, folder), owned(&[("10006", 1)]), "{folder}");
    }
}

/// The holes of a track named twice (`invalid_value`): an add with
/// duplicates allowed writes it twice (without, it passes over the second);
/// a reorder numbers it twice, its entry left with the second number and
/// nothing numbered 1; a remove looks for the second in vain. The SDK
/// refuses it for what the crate writes, whoever sends it (upstream's app
/// sends every track in view on a drag, a track held twice twice).
#[test]
fn the_crate_takes_a_track_named_twice() {
    let lib = library(&LibrarySpec::default());
    let (changed, _) = add(&lib, "900005", &["10006", "10006"], true).unwrap();
    assert_eq!(changed.rows, 2);
    assert_eq!(
        numbered(&lib, "900005"),
        owned(&[("10003", 1), ("10004", 2), ("10006", 3), ("10006", 4)])
    );
    let (changed, _) = add(&lib, "900005", &["10007", "10007"], false).unwrap();
    assert_eq!(changed.rows, 1);

    let changed = reorder(&lib, "900003", &["10002", "10002"]).unwrap();
    assert_eq!(changed.rows, 5, "the track's entry written twice");
    assert_eq!(
        numbered(&lib, "900003"),
        owned(&[("10002", 2), ("10007", 3), ("10010", 4), ("10005", 5)])
    );

    let changed = remove(&lib, "900003", &["10007", "10007"]).unwrap();
    assert_eq!(changed.rows, 1);
    assert_eq!(
        numbered(&lib, "900003"),
        owned(&[("10002", 1), ("10010", 2), ("10005", 3)])
    );
}

/// The hole of a playlist that holds a track twice (`invalid_value`):
/// upstream's reorder numbers a track's entries by the track, so both of
/// `Warm-up`'s entries of `10000` get one number, and the numbering ends
/// short of the entries.
#[test]
fn the_crate_numbers_a_track_held_twice_once() {
    let lib = library(&LibrarySpec::default());
    let changed = reorder(&lib, "900002", &["10001"]).unwrap();
    assert_eq!(changed.rows, 3);
    assert_eq!(
        members_of(&lib, "900002"),
        [
            ("fixture-song-900002-1".to_string(), "10001".to_string(), 1),
            ("fixture-song-900002-0".into(), "10000".into(), 2),
            ("fixture-song-900002-2".into(), "10000".into(), 2),
        ]
    );
}

/// `remove_tracks_with_undo`: every live entry of each track tombstoned
/// (both of a track held twice; `rb_local_deleted`, `rb_local_usn`,
/// `updated_at` only, its `TrackNo` kept); the rest numbered 1 to n in
/// their order, only an entry whose number moves written (`TrackNo` and its
/// bookkeeping), each its own USN; `rows` counts the entries taken out, not
/// those numbered again; the counter at `usn`. A track not in the playlist
/// is passed over; with nothing found nothing is written.
#[test]
fn remove_tracks_with_undo_tombstones_every_copy_and_closes_up() {
    let lib = library(&LibrarySpec::default());
    let skip = ["djmdSongPlaylist", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    let entries = rows_by_id(&lib.copy(), "djmdSongPlaylist");
    let usn_before = counter(&lib);

    let changed = remove(&lib, "900002", &["10000", "10011"]).unwrap();
    assert_eq!(changed.rows, 2);
    assert_eq!(numbered(&lib, "900002"), owned(&[("10001", 1)]));
    let now = rows_by_id(&lib.copy(), "djmdSongPlaylist");
    for (k, r) in &entries {
        let want: &[&str] = match k.as_str() {
            "fixture-song-900002-0" | "fixture-song-900002-2" => {
                &["rb_local_deleted", "rb_local_usn", "updated_at"]
            }
            "fixture-song-900002-1" => &["TrackNo", "rb_local_usn", "updated_at"],
            _ => &[],
        };
        assert_eq!(moved(r, &now[k]), want, "{k}");
        if !want.is_empty() {
            assert!(usn_of(&now[k]) > usn_before && usn_of(&now[k]) <= changed.usn);
        }
    }
    assert_eq!(counter(&lib), changed.usn);
    assert_eq!(tables_but(&lib.copy(), &skip), others);

    // The last entry: nothing numbered again.
    let entries = rows_by_id(&lib.copy(), "djmdSongPlaylist");
    let changed = remove(&lib, "900003", &["10005"]).unwrap();
    assert_eq!(changed.rows, 1);
    let now = rows_by_id(&lib.copy(), "djmdSongPlaylist");
    for (k, r) in &entries {
        if k != "fixture-song-900003-3" {
            assert_eq!(&now[k], r, "{k}");
        }
    }
    assert_eq!(counter(&lib), changed.usn);

    // Nothing found: nothing written.
    let all = tables_but(&lib.copy(), &[]);
    assert_eq!(remove(&lib, "900003", &["10011", "10005"]).unwrap().rows, 0);
    assert_eq!(tables_but(&lib.copy(), &[]), all);
}

/// `reorder_with_undo`: the tracks named first in that order, then the
/// rest in their order, numbered 1 to n; every entry written, also one
/// whose number stays, each its own USN; `rows` counts them; the counter at
/// `usn`. A track not in the playlist is passed over. The same order again
/// writes every entry again.
#[test]
fn reorder_with_undo_writes_every_entry() {
    let lib = library(&LibrarySpec::default());
    let skip = ["djmdSongPlaylist", "agentRegistry"];
    let others = tables_but(&lib.copy(), &skip);
    let usn_before = counter(&lib);
    for round in 0..2 {
        let entries = rows_by_id(&lib.copy(), "djmdSongPlaylist");
        let changed = reorder(&lib, "900003", &["10005", "10011", "10007"]).unwrap();
        assert_eq!(changed.rows, 4, "{round}");
        assert_eq!(
            numbered(&lib, "900003"),
            owned(&[("10005", 1), ("10007", 2), ("10010", 3), ("10002", 4)]),
            "{round}"
        );
        let now = rows_by_id(&lib.copy(), "djmdSongPlaylist");
        let mut usns = Vec::new();
        for (k, r) in &entries {
            let want: &[&str] = match (round, k.starts_with("fixture-song-900003-")) {
                (_, false) => &[],
                (0, true) => &["TrackNo", "rb_local_usn", "updated_at"],
                (_, true) => &["rb_local_usn", "updated_at"],
            };
            assert_eq!(moved(r, &now[k]), want, "{round} {k}");
            if !want.is_empty() {
                usns.push(usn_of(&now[k]));
            }
        }
        usns.sort_unstable();
        usns.dedup();
        assert_eq!(usns.len(), 4, "{round}: each its own USN");
        assert!(usns[0] > usn_before);
        assert_eq!(counter(&lib), changed.usn);
        assert_eq!(changed.usn, *usns.last().unwrap());
    }
    assert_eq!(tables_but(&lib.copy(), &skip), others);
}

/// What upstream's member calls cannot read: a live entry whose `TrackNo`
/// is NULL, text or a real number, or whose `ContentID` is NULL, and a
/// playlist whose `Attribute` is NULL or text. Each call fails (`Invalid
/// column type`) with nothing written: the add and the reorder read the
/// entries first, the remove reads them as it numbers the rest, inside its
/// transaction, and each reads the `Attribute` as a whole number. Why
/// `edit_playlist` refuses such a playlist first (`invalid_value`).
#[test]
fn member_calls_fail_on_what_they_cannot_read() {
    for damage in [
        "UPDATE djmdSongPlaylist SET TrackNo = NULL WHERE ID = 'fixture-song-900003-1';",
        "UPDATE djmdSongPlaylist SET TrackNo = 'x' WHERE ID = 'fixture-song-900003-1';",
        "UPDATE djmdSongPlaylist SET TrackNo = 2.5 WHERE ID = 'fixture-song-900003-1';",
        "UPDATE djmdSongPlaylist SET ContentID = NULL WHERE ID = 'fixture-song-900003-1';",
        "UPDATE djmdPlaylist SET Attribute = NULL WHERE ID = '900003';",
        "UPDATE djmdPlaylist SET Attribute = 'x' WHERE ID = '900003';",
    ] {
        let lib = library(&LibrarySpec::default());
        fixture_sql(&lib.master, damage).unwrap();
        let before = tables_but(&lib.copy(), &[]);
        for (what, result) in [
            (
                "add",
                add(&lib, "900003", &["10006"], false).map(|(c, _)| c),
            ),
            ("remove", remove(&lib, "900003", &["10007"])),
            ("reorder", reorder(&lib, "900003", &["10002"])),
        ] {
            match result {
                Err(rbl_db::DbError::Sqlite(e)) => {
                    assert!(
                        e.to_string().contains("Invalid column type"),
                        "{damage} {what}: {e}"
                    );
                }
                other => panic!("{damage} {what}: {other:?}"),
            }
            assert_eq!(tables_but(&lib.copy(), &[]), before, "{damage} {what}");
        }
    }
}

// ---------------------------------------------------------------------
// The artwork (`set_artwork_with_undo`), on which `edit_track`'s artwork
// field rests (`docs/library-edits.md`, *Artwork*).
// ---------------------------------------------------------------------

/// The share's artwork folder, made.
fn artwork_folder(lib: &Lib) -> std::path::PathBuf {
    let folder = lib.share.join("PIONEER/Artwork");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Every file under `dir`, relative, with its bytes.
fn files_in(dir: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    edit_common::files_under(dir)
        .into_iter()
        .filter(|(p, _)| !p.to_string_lossy().ends_with('/'))
        .map(|(p, bytes)| {
            (
                p.strip_prefix(dir).unwrap().to_string_lossy().into_owned(),
                bytes,
            )
        })
        .collect()
}

/// An image file in a folder of its own beside the library.
fn image_file(lib: &Lib, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let folder = lib.root.path().join("images");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

/// A set files `artwork.<ext>` (the bytes as given, the extension lowered)
/// with `artwork_m.jpg` (240×240) and `artwork_s.jpg` (80×80) in
/// `/PIONEER/Artwork/<b>/<uuid>/`, `<b>` the UUID's first three characters,
/// then writes the row: `ImagePath`, `rb_local_usn`, `updated_at`, the
/// counter. The edit it returns names the path before and after.
#[test]
fn set_artwork_files_the_image_and_two_sizes_then_writes_the_row() {
    let lib = library(&LibrarySpec::default());
    let folder = artwork_folder(&lib);
    for (name, ext) in [("cover.png", "png"), ("COVER.JPEG", "jpeg")] {
        let bytes = if ext == "png" {
            rbx_sdk::testing::png_image(300, 100)
        } else {
            rbx_sdk::testing::jpeg_image(90, 200)
        };
        let image = image_file(&lib, name, &bytes);
        let before = row(&lib, TRACK);
        let files_before = files_in(&folder);
        let (changed, edit) = writer(&lib)
            .set_artwork_with_undo(TRACK, Some(&image))
            .unwrap();
        assert_eq!(changed.rows, 1);
        let after = row(&lib, TRACK);
        assert_eq!(
            moved(&before, &after),
            ["ImagePath", "rb_local_usn", "updated_at"]
        );
        assert_eq!(counter(&lib), changed.usn);
        let path = after["ImagePath"].clone().unwrap();
        let rest = path.strip_prefix("/PIONEER/Artwork/").unwrap();
        let parts: Vec<&str> = rest.split('/').collect();
        assert_eq!(parts.len(), 3, "{path}");
        assert_eq!(&parts[1][..3], parts[0], "{path}");
        assert_eq!(parts[2], format!("artwork.{ext}"));
        let shown = format!("{edit:?}");
        assert!(
            shown.contains("ImagePath") && shown.contains(&path),
            "{shown}"
        );
        assert!(!edit.is_empty());
        let new: BTreeMap<String, Vec<u8>> = files_in(&folder)
            .into_iter()
            .filter(|(p, _)| !files_before.contains_key(p))
            .collect();
        let prefix = format!("{}/{}/", parts[0], parts[1]);
        let names: Vec<&str> = new
            .keys()
            .map(|p| p.strip_prefix(&prefix).unwrap())
            .collect();
        assert_eq!(
            names,
            [
                format!("artwork.{ext}").as_str(),
                "artwork_m.jpg",
                "artwork_s.jpg"
            ]
        );
        assert_eq!(new[&format!("{prefix}artwork.{ext}")], bytes);
        for (small, side) in [("artwork_m.jpg", 240), ("artwork_s.jpg", 80)] {
            let decoded = image::load_from_memory(&new[&format!("{prefix}{small}")]).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (side, side));
        }
    }
}

/// Bytes that do not decode are filed as given, without the small sizes
/// (`write_artwork_sizes`), and the row is written: why the SDK's image
/// check refuses them first.
#[test]
fn set_artwork_files_bytes_that_do_not_decode_without_the_small_sizes() {
    let lib = library(&LibrarySpec::default());
    let folder = artwork_folder(&lib);
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(b"not the rest of a PNG");
    let image = image_file(&lib, "broken.png", &bytes);
    let (changed, _) = writer(&lib)
        .set_artwork_with_undo(TRACK, Some(&image))
        .unwrap();
    assert_eq!(changed.rows, 1);
    let files = files_in(&folder);
    assert_eq!(files.len(), 1, "{:?}", files.keys());
    let (name, on_disk) = files.into_iter().next().unwrap();
    assert!(name.ends_with("/artwork.png"), "{name}");
    assert_eq!(on_disk, bytes);
}

/// A clear writes `""` and the row, also on a track that already holds
/// `""` (the edit it returns is then empty, the row written anyway): why
/// the SDK does not call it for a track that shows no artwork. From NULL
/// the edit is not empty. No file is written or removed.
#[test]
fn set_artwork_clear_writes_the_row_on_no_change_and_no_file() {
    let lib = library(&LibrarySpec::default());
    let folder = artwork_folder(&lib);
    std::fs::create_dir_all(folder.join("0ab/old")).unwrap();
    std::fs::write(folder.join("0ab/old/artwork.jpg"), b"old").unwrap();
    let files = files_in(&folder);
    for (stored, empty_edit) in [(None, false), (Some(""), true)] {
        if let Some(stored) = stored {
            fixture_sql(
                &lib.master,
                &format!("UPDATE djmdContent SET ImagePath = '{stored}' WHERE ID = '{TRACK}';"),
            )
            .unwrap();
        }
        let before = row(&lib, TRACK);
        assert_eq!(before["ImagePath"].as_deref(), stored);
        let (changed, edit) = writer(&lib).set_artwork_with_undo(TRACK, None).unwrap();
        assert_eq!(changed.rows, 1, "{stored:?}");
        assert_eq!(edit.is_empty(), empty_edit, "{stored:?}");
        let after = row(&lib, TRACK);
        assert_eq!(after["ImagePath"].as_deref(), Some(""));
        assert_ne!(after["rb_local_usn"], before["rb_local_usn"], "{stored:?}");
        assert_eq!(counter(&lib), changed.usn);
        assert_eq!(files_in(&folder), files, "no file written or removed");
    }
}

/// The extension rule (`jpg`, `jpeg`, `png`, any case), and its message,
/// before anything is read or written; a track that is not live fails at
/// its first read, before any file.
#[test]
fn set_artwork_refuses_before_any_file() {
    let lib = library(&LibrarySpec::default());
    let folder = artwork_folder(&lib);
    let gif = image_file(&lib, "cover.gif", b"GIF89a");
    let all = tables_but(&lib.copy(), &[]);
    let Err(rbl_db::DbError::WriteRefused(message)) =
        writer(&lib).set_artwork_with_undo(TRACK, Some(&gif))
    else {
        panic!("a GIF taken");
    };
    assert_eq!(message, format!("{} is not a JPEG or PNG", gif.display()));
    let png = image_file(&lib, "cover.png", &rbx_sdk::testing::png_image(4, 4));
    for id in ["424242", ""] {
        assert!(writer(&lib).set_artwork_with_undo(id, Some(&png)).is_err());
    }
    assert_eq!(tables_but(&lib.copy(), &[]), all);
    assert!(files_in(&folder).is_empty(), "no file written");
}

/// Upstream makes the artwork folders with a `create_dir_all` that follows
/// a link: with every three-character name under `Artwork` a link to a
/// folder outside the share, the image lands outside. Why the share guard
/// refuses such a link before the call.
#[cfg(unix)]
#[test]
fn set_artwork_follows_a_linked_bucket_out_of_the_share() {
    let lib = library(&LibrarySpec::default());
    let folder = artwork_folder(&lib);
    let outside = lib.root.path().join("outside");
    std::fs::create_dir(&outside).unwrap();
    for n in 0..0x1000_u32 {
        std::os::unix::fs::symlink(&outside, folder.join(format!("{n:03x}"))).unwrap();
    }
    let bytes = rbx_sdk::testing::png_image(10, 10);
    let image = image_file(&lib, "cover.png", &bytes);
    writer(&lib)
        .set_artwork_with_undo(TRACK, Some(&image))
        .unwrap();
    let landed = files_in(&outside);
    assert_eq!(landed.len(), 3, "{:?}", landed.keys());
    assert!(landed.values().any(|b| *b == bytes));
    assert!(rbx_sdk::share_check(&lib.master).is_err());
}

/// The track the reload pins read again: not analysed, no artwork.
const RELOAD: &str = "10002";

/// A reload writes every column the file's tags fill, each with an update
/// number of its own (the counter moves once per column), and returns an
/// edit only for a column whose value changed; the same reload again
/// returns none and writes the row all the same. A file with no title tag
/// gives its file name as the title.
#[test]
fn reload_writes_every_filled_column_with_its_own_update_number() {
    let lib = library(&LibrarySpec::default());
    let file = tagged_aiff(
        &lib,
        "pin.aiff",
        &[
            (TagField::Title, "Night Shift"),
            (TagField::Artist, "Bravo"),
            (TagField::Genre, "Electro"),
        ],
        None,
    );
    point_at(&lib, RELOAD, &file);
    let before = row(&lib, RELOAD);
    let start = counter(&lib);
    let (written, edits) = writer(&lib).reload_tags_with_undo(RELOAD).unwrap();
    // Title, ArtistID, GenreID: three columns, and one new genre row.
    assert_eq!(written, 3);
    let after = row(&lib, RELOAD);
    assert_eq!(
        moved(&before, &after),
        ["GenreID", "rb_local_usn", "updated_at"]
    );
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert!(format!("{edits:?}").contains("GenreID"), "{edits:?}");
    assert!(edits.iter().all(|e| e.content() == RELOAD));
    // One update number for the new genre row, one per column.
    assert_eq!(counter(&lib), start + 4);
    assert_eq!(
        after["rb_local_usn"].as_deref(),
        Some(counter(&lib).to_string().as_str())
    );

    let before = after;
    let (written, edits) = writer(&lib).reload_tags_with_undo(RELOAD).unwrap();
    assert_eq!(written, 3);
    assert!(edits.is_empty(), "{edits:?}");
    let after = row(&lib, RELOAD);
    assert_eq!(moved(&before, &after), ["rb_local_usn", "updated_at"]);

    // No title tag: the file name.
    let untitled = tagged_aiff(
        &lib,
        "no title here.aiff",
        &[(TagField::Artist, "Bravo")],
        None,
    );
    point_at(&lib, RELOAD, &untitled);
    writer(&lib).reload_tags_with_undo(RELOAD).unwrap();
    assert_eq!(row(&lib, RELOAD)["Title"].as_deref(), Some("no title here"));
}

/// A key tag is looked up by its exact name; another spelling of a key the
/// library has (`8A` where it names `Am`) gets a new `djmdKey` row named as
/// the tag spells it, the track's `KeyID` on it: what rbxport's app leaves
/// (decision 9).
#[test]
fn reload_makes_a_key_row_named_as_the_tag_spells_it() {
    let mut spec = LibrarySpec::default();
    for track in &mut spec.tracks {
        if track.key.as_deref() == Some("8A") {
            track.key = Some("Am".into());
        }
    }
    let lib = library(&spec);
    assert_eq!(lookup_id(&lib.copy(), "djmdKey", "ScaleName", "8A"), None);
    let file = tagged_aiff(
        &lib,
        "key.aiff",
        &[(TagField::Title, "Night Shift"), (TagField::Key, "8A")],
        None,
    );
    point_at(&lib, RELOAD, &file);
    writer(&lib).reload_tags_with_undo(RELOAD).unwrap();
    let copy = lib.copy();
    let id = lookup_id(&copy, "djmdKey", "ScaleName", "8A").expect("a new 8A row");
    assert_eq!(row(&lib, RELOAD)["KeyID"].as_deref(), Some(id.as_str()));
    assert!(lookup_id(&copy, "djmdKey", "ScaleName", "Am").is_some());
}

/// For a track with no artwork the file's picture is filed while the
/// transaction is open: a failure after it (a trigger aborts the row's
/// update) rolls the rows back and leaves the files. Why the SDK lists the
/// share before the call and reports the files a failure left.
#[test]
fn reload_files_its_cover_before_its_transaction_commits() {
    let lib = library(&LibrarySpec::default());
    let folder = artwork_folder(&lib);
    let jpeg = rbx_sdk::testing::jpeg_image(30, 20);
    let file = tagged_aiff(&lib, "cover.aiff", &[(TagField::Title, "X")], Some(&jpeg));
    point_at(&lib, RELOAD, &file);
    raw_sql(
        &lib,
        "CREATE TRIGGER refuse_reload BEFORE UPDATE OF Title ON djmdContent \
         BEGIN SELECT RAISE(ABORT, 'refused by the pin'); END;",
    );
    let all = tables_but(&lib.copy(), &[]);
    let error = writer(&lib).reload_tags_with_undo(RELOAD).unwrap_err();
    assert!(error.to_string().contains("refused by the pin"), "{error}");
    assert_eq!(tables_but(&lib.copy(), &[]), all, "the rows rolled back");
    let files = files_in(&folder);
    let names: Vec<&str> = files
        .keys()
        .map(|p| p.rsplit('/').next().unwrap())
        .collect();
    assert_eq!(names, ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"]);
    assert!(files.values().any(|b| *b == jpeg));
}

/// The refusals, each before any write, with the messages the SDK tells
/// apart: no live track, and the tag read's errors as their text (a path
/// that is not a file, a format rekordbox does not play, tags that cannot
/// be read).
#[test]
fn reload_refuses_before_any_write() {
    let lib = library(&LibrarySpec::default());
    let all = tables_but(&lib.copy(), &[]);
    let refused = |id: &str| match writer(&lib).reload_tags_with_undo(id) {
        Err(rbl_db::DbError::WriteRefused(message)) => message,
        other => panic!("{id}: {other:?}"),
    };
    assert_eq!(refused("424242"), "no track 424242");
    // The fixture's stored path is another machine's.
    assert_eq!(
        refused(RELOAD),
        "/library-prefix/music/bravo/night-shift.flac is not a file"
    );
    let text = lib.audio.join("notes.txt");
    std::fs::write(&text, b"text").unwrap();
    point_at(&lib, RELOAD, &text);
    assert_eq!(refused(RELOAD), "\"txt\" is not a format rekordbox plays");
    let bad = lib.audio.join("notes.aiff");
    std::fs::write(&bad, b"text, not audio").unwrap();
    point_at(&lib, RELOAD, &bad);
    let message = refused(RELOAD);
    assert!(
        message.starts_with(&format!("could not read {}: ", bad.display())),
        "{message}"
    );
    let all_now = tables_but(&lib.copy(), &[]);
    // The pointing is the test's own write: compare all but that row.
    let content = |t: &BTreeMap<String, Vec<Vec<Option<String>>>>| {
        t.iter()
            .filter(|(name, _)| name.as_str() != "djmdContent")
            .map(|(n, r)| (n.clone(), r.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(content(&all_now), content(&all), "nothing written");
}

// ------------------------------------------------------------------ cues

/// The track's cue rows and every other table, by `ID`: what a cue call
/// that writes nothing leaves.
fn cue_state(lib: &Lib) -> BTreeMap<String, Vec<Vec<Option<String>>>> {
    tables_but(&lib.copy(), &[])
}

/// One `djmdCue` row by its id, every column as text.
fn cue(lib: &Lib, id: &str) -> BTreeMap<String, Option<String>> {
    rows_by_id(&lib.copy(), "djmdCue").remove(id).unwrap()
}

/// What `add_cue` writes, every column (`edit_cue`'s read-back checks it
/// column for column): a decimal id below 2^32, a new version 4 UUID, the
/// track by id and by `UUID`, the start, frames 0, no end, the kind,
/// `Color` 255 (memory) or -1 (hot), `ColorTableIndex` 0, `ActiveLoop` 0,
/// an empty comment, no beats, NULL for the two columns it does not name,
/// and the counter's next number.
#[test]
fn add_cue_writes_these_columns() {
    let lib = library(&LibrarySpec::default());
    let uuid = row(&lib, "10003")["UUID"].clone();
    for (kind, color) in [(0_u8, "255"), (1, "-1"), (17, "-1")] {
        let mut w = writer(&lib);
        let id = w.add_cue("10003", kind, 1234).unwrap();
        drop(w);
        let n: u64 = id.parse().unwrap();
        assert!(n > 0 && n < 1 << 32 && n.to_string() == id);
        let r = cue(&lib, &id);
        let usn = counter(&lib).to_string();
        let kind = kind.to_string();
        let expected: BTreeMap<&str, Option<&str>> = BTreeMap::from([
            ("ID", Some(id.as_str())),
            ("ContentID", Some("10003")),
            ("InMsec", Some("1234")),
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
            ("ContentUUID", uuid.as_deref()),
            ("rb_data_status", Some("0")),
            ("rb_local_data_status", Some("0")),
            ("rb_local_deleted", Some("0")),
            ("rb_local_synced", Some("0")),
            ("usn", None),
            ("rb_local_usn", Some(usn.as_str())),
        ]);
        for (column, value) in &r {
            match column.as_str() {
                "UUID" => {
                    let u = value.as_deref().unwrap();
                    assert_eq!((u.len(), &u[14..15]), (36, "4"), "{u}");
                    assert_eq!(u, u.to_lowercase());
                }
                "created_at" | "updated_at" => {
                    assert!(value.is_some());
                    assert_eq!(value, &r["created_at"]);
                }
                _ => assert_eq!(value.as_deref(), expected[column.as_str()], "{column}"),
            }
        }
        assert_eq!(r.len(), expected.len() + 3, "every column named");
    }
}

/// The holes `edit_cue` closes, as upstream's app's rules: the crate adds
/// a second cue on a pad that holds one, an eleventh memory entry, a cue
/// past the track's end, and takes a hot cue colour the app's picker does
/// not offer (21). An upstream that refuses one itself shows up here.
#[test]
fn the_crate_writes_what_the_apps_rules_refuse() {
    let lib = library(&LibrarySpec::default());
    let mut w = writer(&lib);
    // Track 10000 holds hot cue A (9001).
    let second = w.add_cue("10000", 1, 3000).unwrap();
    // Track 10003 is 291 seconds long.
    let late = w.add_cue("10003", 0, 900_000).unwrap();
    for n in 0..11 {
        w.add_cue("10004", 0, 1000 * (n + 1)).unwrap();
    }
    w.set_cue_colour("9002", Some(21)).unwrap();
    drop(w);
    let rows = rows_by_id(&lib.copy(), "djmdCue");
    assert_eq!(rows[&second]["Kind"].as_deref(), Some("1"));
    assert_eq!(rows["9001"]["Kind"].as_deref(), Some("1"));
    assert_eq!(rows[&late]["InMsec"].as_deref(), Some("900000"));
    let memory = rows
        .values()
        .filter(|r| r["ContentID"].as_deref() == Some("10004"))
        .count();
    assert_eq!(memory, 11);
    assert_eq!(rows["9002"]["ColorTableIndex"].as_deref(), Some("21"));
}

/// Four calls write the update counter though they match no live row: a
/// comment, a delete, a move (each `rows: 0`) and a colour's update, whose
/// first read of a missing cue fails ("no rows") before it. So `edit_cue`
/// finds the cue live before it calls any of them.
#[test]
fn cue_calls_on_a_missing_cue_write_the_counter() {
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        "UPDATE djmdCue SET rb_local_deleted = 1 WHERE ID = '9002';",
    )
    .unwrap();
    for gone in ["424242", "9002"] {
        for call in ["comment", "delete", "move"] {
            let before = counter(&lib);
            let cues = rows_by_id(&lib.copy(), "djmdCue");
            let mut w = writer(&lib);
            let changed = match call {
                "comment" => w.set_cue_comment(gone, "x"),
                "delete" => w.delete_cue(gone),
                _ => w.move_cue(gone, 10),
            }
            .unwrap();
            drop(w);
            assert_eq!(changed.rows, 0, "{call} {gone}");
            assert!(counter(&lib) > before, "{call} {gone}: the counter written");
            assert_eq!(rows_by_id(&lib.copy(), "djmdCue"), cues, "{call} {gone}");
        }
        let before = cue_state(&lib);
        let mut w = writer(&lib);
        let e = w.set_cue_colour(gone, Some(1)).unwrap_err();
        drop(w);
        assert!(e.to_string().contains("no rows"), "{gone}: {e}");
        assert_eq!(cue_state(&lib), before, "{gone}");
    }
}

/// What writes nothing, and what writes on no change: a hot cue moved to
/// its own pad and an Active Loop set to the state it has write nothing (no
/// row, not the counter); a colour and a comment the cue holds already are
/// written again, the row's update number and the counter moved.
#[test]
fn cue_calls_on_no_change() {
    let lib = library(&LibrarySpec::default());
    let before = cue_state(&lib);
    let mut w = writer(&lib);
    assert_eq!(w.move_hot_cue("9003", 5).unwrap().usn, 0);
    assert_eq!(w.set_active_loop("9006", true).unwrap().rows, 0);
    assert_eq!(w.set_active_loop("9005", false).unwrap().rows, 0);
    drop(w);
    assert_eq!(cue_state(&lib), before, "nothing written");
    for (call, column) in [("colour", "ColorTableIndex"), ("comment", "Comment")] {
        let was = cue(&lib, "9001");
        let count = counter(&lib);
        let mut w = writer(&lib);
        let changed = if call == "colour" {
            w.set_cue_colour("9001", None).unwrap()
        } else {
            w.set_cue_comment("9001", "").unwrap()
        };
        drop(w);
        assert_eq!(changed.rows, 1, "{call}");
        let now = cue(&lib, "9001");
        assert_eq!(now[column], was[column], "{call}");
        assert_eq!(now["rb_local_usn"], Some(changed.usn.to_string()), "{call}");
        assert_eq!(counter(&lib), changed.usn);
        assert!(changed.usn > count);
        assert_ne!(now["updated_at"], was["updated_at"], "{call}");
    }
}

/// `move_hot_cue` shifts every live hot cue of the track between the two
/// pads one pad toward the one the cue left, two cues on one pad both;
/// `set_active_loop` on clears every other `Kind` 4 cue of the track and
/// leaves the `ActiveLoop` column. One update number a call.
#[test]
fn pad_moves_and_active_loops_write_these_rows() {
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        "INSERT INTO djmdCue (ID, ContentID, InMsec, OutMsec, Kind, Color, ColorTableIndex, \
         ActiveLoop, Comment, BeatLoopSize, rb_local_deleted, created_at, updated_at) VALUES \
         ('9100', '10000', 1500, -1, 2, -1, 0, 0, '', 0, 0, '2026-01-01', '2026-01-01'), \
         ('9101', '10001', 50000, 52000, 4, -1, 0, 0, '', 0, 0, '2026-01-01', '2026-01-01');",
    )
    .unwrap();
    let mut w = writer(&lib);
    let changed = w.move_hot_cue("9003", 1).unwrap();
    drop(w);
    assert_eq!(changed.rows, 4);
    let kinds: Vec<(&str, Option<String>)> = ["9001", "9002", "9003", "9100"]
        .into_iter()
        .map(|id| (id, cue(&lib, id)["Kind"].clone()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("9001", Some("2".into())),
            ("9002", Some("3".into())),
            ("9003", Some("1".into())),
            ("9100", Some("3".into())),
        ]
    );
    let mut w = writer(&lib);
    let changed = w.set_active_loop("9005", true).unwrap();
    drop(w);
    assert_eq!(changed.rows, 3);
    for (id, kind, active) in [("9005", "4", "0"), ("9006", "0", "1"), ("9101", "0", "0")] {
        let r = cue(&lib, id);
        assert_eq!(r["Kind"].as_deref(), Some(kind), "{id}");
        assert_eq!(r["ActiveLoop"].as_deref(), Some(active), "{id}");
        assert_eq!(r["rb_local_usn"], Some(changed.usn.to_string()), "{id}");
    }
}

/// The refusals `edit_cue` tells apart, as upstream gives them, each before
/// it writes: an add's kind and track; a pad move's slot, cue and kind; a
/// colour past its kind's range; an Active Loop's cue and kind.
#[test]
fn cue_calls_refuse_before_they_write() {
    let lib = library(&LibrarySpec::default());
    fixture_sql(
        &lib.master,
        "UPDATE djmdContent SET UUID = NULL WHERE ID = '10004';",
    )
    .unwrap();
    let before = cue_state(&lib);
    let mut w = writer(&lib);
    let refused = |r: rbl_db::Result<String>| match r {
        Err(rbl_db::DbError::WriteRefused(message)) => message,
        other => panic!("not refused: {other:?}"),
    };
    let refused_changed = |r: rbl_db::Result<rbl_db::write::Changed>| match r {
        Err(rbl_db::DbError::WriteRefused(message)) => message,
        other => panic!("not refused: {other:?}"),
    };
    assert_eq!(
        refused(w.add_cue("10003", 4, 1)),
        "4 is not a cue kind rekordbox uses"
    );
    assert_eq!(
        refused(w.add_cue("10003", 18, 1)),
        "18 is not a cue kind rekordbox uses"
    );
    for track in ["424242", "10004"] {
        assert_eq!(refused(w.add_cue(track, 0, 1)), format!("no track {track}"));
    }
    assert_eq!(
        refused_changed(w.move_hot_cue("9001", 4)),
        "4 is not a hot cue slot rekordbox has"
    );
    assert_eq!(
        refused_changed(w.move_hot_cue("424242", 1)),
        "no cue 424242"
    );
    assert_eq!(
        refused_changed(w.move_hot_cue("9004", 1)),
        "a memory cue has no hot cue slot"
    );
    assert_eq!(
        refused_changed(w.move_hot_cue("9006", 1)),
        "cue 9006 is not in a hot cue slot"
    );
    assert_eq!(
        refused_changed(w.set_cue_colour("9004", Some(8))),
        "cue colour is outside rekordbox's palette"
    );
    assert_eq!(
        refused_changed(w.set_cue_colour("9001", Some(65))),
        "cue colour is outside rekordbox's palette"
    );
    assert_eq!(
        refused_changed(w.set_active_loop("424242", true)),
        "no cue 424242"
    );
    for cue in ["9001", "9004"] {
        assert_eq!(
            refused_changed(w.set_active_loop(cue, true)),
            "only a memory loop can be the Active Loop"
        );
    }
    drop(w);
    assert_eq!(cue_state(&lib), before, "nothing written");
}

/// `add_beat_loop` is two transactions (`edit_cue`'s loop add rests on
/// it): `add_cue`'s row with the first update number, committed, then the
/// end and the beat length, `(numerator << 16) | denominator` (0 for none),
/// with a second number one above it, which the counter keeps. It takes any
/// pair without a zero, `(3, 2)` too (the app's `beat_fraction` makes only
/// `(n, 1)` and `(1, n)`); `add_loop` is the same call with `(beats, 1)`.
#[test]
fn add_beat_loop_writes_the_start_then_the_end() {
    let lib = library(&LibrarySpec::default());
    let mut w = writer(&lib);
    // A first add sets the counter above every table it counts.
    w.add_cue("10003", 17, 100).unwrap();
    drop(w);
    for (beats, size) in [
        (Some((4_u16, 1_u16)), "262145"),
        (Some((1, 2)), "65538"),
        (Some((3, 2)), "196610"),
        (None, "0"),
    ] {
        let count = counter(&lib);
        let mut w = writer(&lib);
        let id = w.add_beat_loop("10003", 0, 1000, 2875, beats).unwrap();
        drop(w);
        let r = cue(&lib, &id);
        assert_eq!(counter(&lib), count + 2, "{beats:?}: two update numbers");
        assert_eq!(r["rb_local_usn"], Some((count + 2).to_string()));
        assert_eq!(r["OutMsec"].as_deref(), Some("2875"));
        assert_eq!(r["BeatLoopSize"].as_deref(), Some(size), "{beats:?}");
        assert_eq!(r["InMsec"].as_deref(), Some("1000"));
        assert_eq!(r["Kind"].as_deref(), Some("0"));
        assert!(r["updated_at"] >= r["created_at"] && r["created_at"].is_some());
    }
    let mut w = writer(&lib);
    let id = w.add_loop("10003", 0, 5000, 6000, 8).unwrap();
    drop(w);
    assert_eq!(cue(&lib, &id)["BeatLoopSize"].as_deref(), Some("524289"));
}

/// `add_beat_loop`'s own refusals, before anything is written: an end at or
/// before the start, a beat length with a zero half; then `add_cue`'s.
#[test]
fn add_beat_loop_refuses_before_it_writes() {
    let lib = library(&LibrarySpec::default());
    let before = cue_state(&lib);
    let mut w = writer(&lib);
    let refused = |r: rbl_db::Result<String>| match r {
        Err(rbl_db::DbError::WriteRefused(message)) => message,
        other => panic!("not refused: {other:?}"),
    };
    for (start, end) in [(1000, 1000), (1000, 999)] {
        assert_eq!(
            refused(w.add_beat_loop("10003", 0, start, end, None)),
            "a loop has to end after it starts"
        );
    }
    for beats in [(0, 1), (1, 0)] {
        assert_eq!(
            refused(w.add_beat_loop("10003", 0, 1000, 2000, Some(beats))),
            "a beat loop needs a length"
        );
    }
    assert_eq!(
        refused(w.add_beat_loop("424242", 0, 1000, 2000, None)),
        "no track 424242"
    );
    assert_eq!(
        refused(w.add_beat_loop("10003", 4, 1000, 2000, None)),
        "4 is not a cue kind rekordbox uses"
    );
    drop(w);
    assert_eq!(cue_state(&lib), before, "nothing written");
}

/// A failure in `add_beat_loop`'s second transaction leaves the first's
/// row: a cue point with no end, its update number the counter's. A
/// trigger that aborts the end's update does it; so does a counter whose
/// first number is the highest an `i64` holds (the second cannot be
/// numbered), which the cue check refuses first.
#[test]
fn add_beat_loop_leaves_the_start_when_the_end_fails() {
    for setup in [
        "CREATE TRIGGER no_end BEFORE UPDATE OF OutMsec ON djmdCue \
         BEGIN SELECT RAISE(ABORT, 'the end refused'); END;"
            .to_string(),
        format!(
            "UPDATE agentRegistry SET int_1 = {} WHERE registry_id = 'localUpdateCount';",
            i64::MAX - 1
        ),
    ] {
        let lib = library(&LibrarySpec::default());
        fixture_sql(&lib.master, &setup).unwrap();
        let before = rows_by_id(&lib.copy(), "djmdCue");
        let mut w = writer(&lib);
        let e = w
            .add_beat_loop("10003", 3, 1000, 2000, Some((4, 1)))
            .unwrap_err();
        drop(w);
        let rows = rows_by_id(&lib.copy(), "djmdCue");
        let made: Vec<_> = rows.keys().filter(|id| !before.contains_key(*id)).collect();
        assert_eq!(made.len(), 1, "{setup}: {e}");
        let r = &rows[made[0]];
        assert_eq!(r["OutMsec"], None, "{setup}");
        assert_eq!(r["BeatLoopSize"], None, "{setup}");
        assert_eq!(r["Kind"].as_deref(), Some("3"));
        assert_eq!(r["rb_local_usn"], Some(counter(&lib).to_string()));
    }
}
