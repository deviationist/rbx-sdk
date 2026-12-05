//! What `add_track` and `edit_track` rely on in upstream, pinned: the
//! columns `Writer::import_file` writes, the shape of
//! `analysis_data_path_for`, the columns `set_analysis` changes, the key row
//! a tag's import makes, the layout `author_with_rekordbox_waves` gives and
//! what `share_tree_ppth` names; the column each field edit writes, the
//! skip of a track that already shows the value, the empty values, the key
//! lookup and the refusals before any write. A change upstream fails here,
//! loudly, before it reaches an add or an edit. The nightly canary runs it
//! with `write` against each candidate. Feature `write`; fixture libraries
//! in temp folders.
#![cfg(feature = "write")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod edit_common;

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;

use edit_common::{click_wav, library, lookup_id, rows_by_id, tables_but, Lib};
use rbl_db::write::{TrackEdit, TrackField};
use rbx_sdk::testing::id3_raw::{mp3_with_tag, Tag};
use rbx_sdk::testing::{LibrarySpec, FIXTURE_PASSPHRASE};
use rbx_sdk::EditField;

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
