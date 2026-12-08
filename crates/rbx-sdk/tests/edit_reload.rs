//! `reload_tags` on fixture libraries with a share folder, each track
//! pointed at a generated audio file tagged through lofty in the test's
//! temp folder: the tags put back after edits, the same reload again (the
//! row written, nothing changed), a new artist, a file with no title tag,
//! the cover (filed, none, passed over, kept), the BPM of an analysed track
//! and of one without analysis, the key the library holds under another
//! name (decision 9), the refusals (a stored path that is not a file here,
//! with and without a path map; a text file named as audio; a format
//! upstream does not read; an id no track has), the share guard, a library
//! in use, and a failure inside upstream's transaction after its cover was
//! filed. After every reload the copy is reopened and `quick_check` passes,
//! and the audio file has the size, modification time and SHA-256 it had.
//! Feature `write`; every library and audio file is in a temp folder.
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
use std::path::{Path, PathBuf};

use edit_common::{
    edit_granted, edit_track, edited, key_names, library, lookup_id, point_at, raw_sql,
    reload_failed, reload_refused, reload_tags, reloaded, rows_by_id, set, tables_but, tagged_aiff,
    tagged_audio, Lib,
};
use rbx_sdk::testing::{jpeg_image, png_image, Fixture, LibrarySpec};
use rbx_sdk::{
    EditField, EditRefusalReason, FieldValue, LibraryCopy, NewLookupRow, ReloadChange, ReloadCover,
    Reloaded, TagField, EDIT_SCHEMA_VERSION,
};

/// "Night Shift" by Bravo (album Midnight, genre Techno, label Lab Two, key
/// Gm), not analysed, no artwork.
const PLAIN: &str = "10002";
/// "Deep Current" by Alpha, analysed (BPM 128), no artwork.
const ANALYSED: &str = "10001";
/// "Brass Parade" by Delta, given artwork with its three files ([`OLD`]).
const WITH_ART: &str = "10004";
/// The artwork [`WITH_ART`] has, its folder under the share.
const OLD: &str = "/PIONEER/Artwork/0ab/0ab12345-6789-4abc-8def-0123456789ab";

/// The tables a reload may write.
const WRITTEN: [&str; 7] = [
    "djmdContent",
    "agentRegistry",
    "djmdArtist",
    "djmdAlbum",
    "djmdGenre",
    "djmdLabel",
    "djmdKey",
];

/// A 1×1 GIF: a picture upstream's reload passes over.
const GIF: [u8; 43] = [
    0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0xFF, 0xFF, 0xFF,
    0x00, 0x00, 0x00, 0x21, 0xF9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2C, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00, 0x3B,
];

/// A fixture library as an add takes it, with `share/PIONEER/Artwork` and
/// [`WITH_ART`]'s artwork filed under [`OLD`].
fn art_library(spec: &LibrarySpec) -> Lib {
    let lib = library(spec);
    let old = lib.share.join(OLD.trim_start_matches('/'));
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("artwork.jpg"), jpeg_image(50, 50)).unwrap();
    fs::write(old.join("artwork_m.jpg"), jpeg_image(240, 240)).unwrap();
    fs::write(old.join("artwork_s.jpg"), jpeg_image(80, 80)).unwrap();
    raw_sql(
        &lib,
        &format!("UPDATE djmdContent SET ImagePath = '{OLD}/artwork.jpg' WHERE ID = '{WITH_ART}';"),
    );
    lib
}

/// The tags of [`PLAIN`] as the library holds them.
fn plain_tags() -> Vec<(TagField, &'static str)> {
    vec![
        (TagField::Title, "Night Shift"),
        (TagField::Artist, "Bravo"),
        (TagField::Album, "Midnight"),
        (TagField::Genre, "Techno"),
        (TagField::Label, "Lab Two"),
        (TagField::Key, "Gm"),
    ]
}

/// What a write to the audio file would change: its bytes, size and
/// modification time.
#[derive(Debug, PartialEq, Eq)]
struct Audio {
    bytes: Vec<u8>,
    size: u64,
    mtime: std::time::SystemTime,
}

fn audio(path: &Path) -> Audio {
    let meta = fs::metadata(path).unwrap();
    Audio {
        bytes: fs::read(path).unwrap(),
        size: meta.len(),
        mtime: meta.modified().unwrap(),
    }
}

/// The library still opens: a fresh private copy passes `quick_check`.
fn still_opens(lib: &Lib) -> LibraryCopy {
    let copy = lib.copy();
    assert_eq!(copy.quick_check().unwrap(), ["ok"]);
    copy
}

/// The track's raw `djmdContent` row.
fn row(copy: &LibraryCopy, id: &str) -> BTreeMap<String, Option<String>> {
    rows_by_id(copy, "djmdContent").remove(id).unwrap()
}

/// The columns of the track's row that moved.
fn moved(
    before: &BTreeMap<String, Option<String>>,
    after: &BTreeMap<String, Option<String>>,
) -> Vec<String> {
    after
        .iter()
        .filter(|(c, v)| before[c.as_str()] != **v)
        .map(|(c, _)| c.clone())
        .collect()
}

/// Every file under the share, with its bytes.
fn share_state(lib: &Lib) -> BTreeMap<PathBuf, Vec<u8>> {
    edit_common::files_under(&lib.share)
}

/// Reloads `id` and checks what every reload must leave: the audio file as
/// it was, the copy opening, every table a reload does not write as it
/// was, the row written (its `rb_local_usn` moved).
fn reload_checked(lib: &Lib, id: &str, file: &Path) -> Reloaded {
    let copy = lib.copy();
    let before = row(&copy, id);
    let others = tables_but(&copy, &WRITTEN);
    drop(copy);
    let was = audio(file);
    let r = reloaded(reload_tags(&lib.master, id, &edit_granted(None)));
    assert_eq!(audio(file), was, "the audio file as it was");
    let copy = still_opens(lib);
    assert_eq!(tables_but(&copy, &WRITTEN), others, "other tables");
    let after = row(&copy, id);
    assert_ne!(
        before["rb_local_usn"], after["rb_local_usn"],
        "a reload writes the row"
    );
    assert_eq!(r.schema_version, EDIT_SCHEMA_VERSION);
    assert_eq!(r.id, id);
    assert_eq!(r.file, file.to_string_lossy());
    assert_eq!(r.stored_path, file.to_string_lossy());
    assert_eq!(r.local_path, file.to_string_lossy());
    assert_eq!(r.mapped, None);
    assert!(r.columns_written > 0);
    assert_eq!(r.overridden_checks, None);
    r
}

fn change(r: &Reloaded, column: &str) -> ReloadChange {
    r.changes
        .iter()
        .find(|c| c.column == column)
        .cloned()
        .unwrap_or_else(|| panic!("no change of {column}: {:?}", r.changes))
}

/// A stored text, as a change gives it.
#[allow(clippy::unnecessary_wraps)] // compared with a change's `Option`
fn text(value: &str) -> Option<FieldValue> {
    Some(FieldValue::Text(value.into()))
}

/// After edits of its title, artist (to a new name) and genre, a reload
/// puts the file's values back, names the lookup rows before and after, and
/// makes no row (the tag's artist and genre are there); the edit's new
/// artist row stays. The same reload again changes nothing, and writes the
/// row all the same.
#[test]
fn a_reload_puts_the_tags_back_and_again_writes_the_row_for_nothing() {
    let lib = art_library(&LibrarySpec::default());
    let file = tagged_aiff(&lib, "night shift.aiff", &plain_tags(), None);
    point_at(&lib, PLAIN, &file);
    let options = edit_granted(None);
    for (field, value) in [
        (EditField::Title, "Edited Title"),
        (EditField::Artist, "Edited Artist"),
        (EditField::Genre, "Edited Genre"),
    ] {
        assert!(edited(edit_track(&lib.master, PLAIN, &set(field, value), &options)).changed);
    }
    let copy = lib.copy();
    let bravo = lookup_id(&copy, "djmdArtist", "Name", "Bravo").unwrap();
    let edited_artist = lookup_id(&copy, "djmdArtist", "Name", "Edited Artist").unwrap();
    let techno = lookup_id(&copy, "djmdGenre", "Name", "Techno").unwrap();
    let edited_genre = lookup_id(&copy, "djmdGenre", "Name", "Edited Genre").unwrap();
    drop(copy);

    let r = reload_checked(&lib, PLAIN, &file);
    assert!(r.changed);
    assert_eq!(r.title, "Edited Title", "the title before");
    let columns: Vec<&str> = r.changes.iter().map(|c| c.column.as_str()).collect();
    assert_eq!(columns, ["Title", "ArtistID", "GenreID"]);
    assert_eq!(
        change(&r, "Title"),
        ReloadChange {
            column: "Title".into(),
            before: text("Edited Title"),
            after: text("Night Shift"),
            before_name: None,
            after_name: None,
        }
    );
    assert_eq!(
        change(&r, "ArtistID"),
        ReloadChange {
            column: "ArtistID".into(),
            before: text(&edited_artist),
            after: text(&bravo),
            before_name: Some("Edited Artist".into()),
            after_name: Some("Bravo".into()),
        }
    );
    assert_eq!(
        change(&r, "GenreID"),
        ReloadChange {
            column: "GenreID".into(),
            before: text(&edited_genre),
            after: text(&techno),
            before_name: Some("Edited Genre".into()),
            after_name: Some("Techno".into()),
        }
    );
    assert_eq!(r.new_rows, []);
    assert_eq!(r.cover, ReloadCover::NoPicture);
    assert_eq!(r.artwork_files, []);
    // Title, artist, genre, label and key written; the album is the one
    // the track has, with its album artist, so upstream leaves it.
    assert_eq!(r.columns_written, 5);
    let copy = lib.copy();
    let details = copy.track(PLAIN).unwrap();
    assert_eq!(details.summary.title, "Night Shift");
    assert_eq!(details.summary.artist.as_deref(), Some("Bravo"));
    assert_eq!(details.summary.genre.as_deref(), Some("Techno"));
    // The edit's rows stay, as upstream leaves them.
    assert!(lookup_id(&copy, "djmdArtist", "Name", "Edited Artist").is_some());
    assert!(lookup_id(&copy, "djmdGenre", "Name", "Edited Genre").is_some());
    let before = row(&copy, PLAIN);
    drop(copy);

    // Again: nothing changes, the row is written.
    let again = reload_checked(&lib, PLAIN, &file);
    assert!(!again.changed);
    assert_eq!(again.changes, []);
    assert_eq!(again.new_rows, []);
    assert_eq!(again.columns_written, r.columns_written);
    assert_eq!(again.title, "Night Shift");
    let after = row(&lib.copy(), PLAIN);
    let moved = moved(&before, &after);
    assert_eq!(moved, ["rb_local_usn", "updated_at"], "{moved:?}");
}

/// An artist, a genre, a label and an album (with its album artist) the
/// library lacks: one new row each, named as the tag spells them (trimmed
/// as upstream takes them), each named by the track's row (the album
/// artist by the new album), each in `new_rows`. Other columns the tags
/// fill are written too.
#[test]
fn names_the_library_lacks_make_one_row_each() {
    let lib = art_library(&LibrarySpec::default());
    let file = tagged_aiff(
        &lib,
        "newcomer.aiff",
        &[
            (TagField::Title, "Newcomer"),
            (TagField::Artist, " Zulu Newcomer "),
            (TagField::Album, "First Light"),
            (TagField::AlbumArtist, "Zulu Collective"),
            (TagField::Genre, "Electro"),
            (TagField::Label, "Lab Nine"),
            (TagField::Comment, "From the tag"),
            (TagField::Year, "2019"),
            (TagField::TrackNumber, "7"),
        ],
        None,
    );
    point_at(&lib, PLAIN, &file);
    let r = reload_checked(&lib, PLAIN, &file);
    let copy = lib.copy();
    let id = |table: &str, name: &str| lookup_id(&copy, table, "Name", name).unwrap();
    let artist = id("djmdArtist", "Zulu Newcomer");
    let album_artist = id("djmdArtist", "Zulu Collective");
    let album = id("djmdAlbum", "First Light");
    let genre = id("djmdGenre", "Electro");
    let label = id("djmdLabel", "Lab Nine");
    let new = |table: &str, id: &str, name: &str| NewLookupRow {
        table: table.into(),
        id: id.into(),
        name: name.into(),
    };
    let mut artists = vec![
        new("djmdArtist", &artist, "Zulu Newcomer"),
        new("djmdArtist", &album_artist, "Zulu Collective"),
    ];
    artists.sort_by(|a, b| a.id.cmp(&b.id));
    let mut want = artists;
    want.extend([
        new("djmdAlbum", &album, "First Light"),
        new("djmdGenre", &genre, "Electro"),
        new("djmdLabel", &label, "Lab Nine"),
    ]);
    assert_eq!(r.new_rows, want);
    let albums = rows_by_id(&copy, "djmdAlbum");
    assert_eq!(
        albums[&album]["AlbumArtistID"].as_deref(),
        Some(album_artist.as_str())
    );
    let details = copy.track(PLAIN).unwrap();
    assert_eq!(details.summary.artist.as_deref(), Some("Zulu Newcomer"));
    assert_eq!(details.summary.album.as_deref(), Some("First Light"));
    assert_eq!(details.comment.as_deref(), Some("From the tag"));
    assert_eq!(details.year, Some(2019));
    assert_eq!(details.track_number, Some(7));
    let columns: Vec<&str> = r.changes.iter().map(|c| c.column.as_str()).collect();
    assert_eq!(
        columns,
        [
            "Title",
            "Commnt",
            "ArtistID",
            "GenreID",
            "LabelID",
            "AlbumID",
            "ReleaseYear",
            "TrackNo"
        ]
    );
    assert_eq!(
        change(&r, "ArtistID").after_name.as_deref(),
        Some("Zulu Newcomer")
    );
}

/// A file with no title tag gives its file name as the title, as upstream's
/// import does.
#[test]
fn a_file_with_no_title_tag_gives_its_file_name() {
    let lib = art_library(&LibrarySpec::default());
    let file = tagged_aiff(
        &lib,
        "untitled take.aiff",
        &[(TagField::Artist, "Bravo")],
        None,
    );
    point_at(&lib, PLAIN, &file);
    let r = reload_checked(&lib, PLAIN, &file);
    assert_eq!(change(&r, "Title").after, text("untitled take"));
    assert_eq!(
        lib.copy().track(PLAIN).unwrap().summary.title,
        "untitled take"
    );
}

/// The BPM: a track with no analysis takes the tag's; an analysed one keeps
/// its own.
#[test]
fn only_a_track_with_no_analysis_takes_the_tags_bpm() {
    let lib = art_library(&LibrarySpec::default());
    let tags = |title: &'static str| vec![(TagField::Title, title), (TagField::Bpm, "140")];
    let plain = tagged_aiff(&lib, "plain.aiff", &tags("Night Shift"), None);
    point_at(&lib, PLAIN, &plain);
    let analysed = tagged_aiff(&lib, "analysed.aiff", &tags("Deep Current"), None);
    point_at(&lib, ANALYSED, &analysed);

    let r = reload_checked(&lib, PLAIN, &plain);
    assert_eq!(
        change(&r, "BPM").after,
        Some(FieldValue::Integer(14000)),
        "{:?}",
        r.changes
    );
    let r = reload_checked(&lib, ANALYSED, &analysed);
    assert!(
        r.changes.iter().all(|c| c.column != "BPM"),
        "{:?}",
        r.changes
    );
    assert_eq!(
        lib.copy().track(ANALYSED).unwrap().summary.bpm_x100,
        Some(12800)
    );
}

/// Decision 9, as rbxport's app: a tag key the library holds under another
/// name (`8A` where it names the key `Am`) gets a new `djmdKey` row named
/// as the tag spells it, the track's `KeyID` on it, in `new_rows`. A key
/// the library has by that exact name makes no row.
#[test]
fn a_key_under_another_name_gets_its_own_row_as_upstreams_app_makes_it() {
    let mut spec = LibrarySpec::default();
    // No `8A` in the library: the tracks that have it have `Am`.
    for track in &mut spec.tracks {
        if track.key.as_deref() == Some("8A") {
            track.key = Some("Am".into());
        }
    }
    let lib = art_library(&spec);
    assert!(!key_names(&lib.copy()).contains(&"8A".to_string()));
    let camelot = tagged_aiff(
        &lib,
        "camelot.aiff",
        &[(TagField::Title, "Night Shift"), (TagField::Key, "8A")],
        None,
    );
    point_at(&lib, PLAIN, &camelot);
    let r = reload_checked(&lib, PLAIN, &camelot);
    let copy = lib.copy();
    let id = lookup_id(&copy, "djmdKey", "ScaleName", "8A").unwrap();
    assert_eq!(
        r.new_rows,
        [NewLookupRow {
            table: "djmdKey".into(),
            id: id.clone(),
            name: "8A".into(),
        }]
    );
    let key = change(&r, "KeyID");
    assert_eq!(key.after, text(&id));
    assert_eq!(key.before_name.as_deref(), Some("Gm"));
    assert_eq!(key.after_name.as_deref(), Some("8A"));
    assert_eq!(
        copy.track(PLAIN).unwrap().summary.key.as_deref(),
        Some("8A")
    );
    let names = key_names(&copy);
    assert!(names.contains(&"8A".to_string()) && names.contains(&"Am".to_string()));
    drop(copy);

    // A key the library has by that exact name: no new row.
    let am = tagged_aiff(
        &lib,
        "am.aiff",
        &[(TagField::Title, "Deep Current"), (TagField::Key, "Am")],
        None,
    );
    point_at(&lib, ANALYSED, &am);
    let keys = key_names(&lib.copy());
    let r = reload_checked(&lib, ANALYSED, &am);
    assert_eq!(r.new_rows, []);
    assert!(
        r.changes.iter().all(|c| c.column != "KeyID"),
        "{:?}",
        r.changes
    );
    assert_eq!(key_names(&lib.copy()), keys);
}

/// A track with no artwork whose file has a JPEG cover: filed in a new
/// folder (`written`), `artwork.jpg` the picture byte for byte, read back.
/// Reloaded again, the track has artwork: `kept`, nothing in the share
/// moves. A PNG cover is filed as `artwork.png`. A file with no picture:
/// `none`; with a GIF: `passed_over`; the share as it was. A track with
/// artwork: `kept`, and it needs no share folder.
#[test]
fn the_cover_filed_kept_none_and_passed_over() {
    let lib = art_library(&LibrarySpec::default());
    let jpeg = jpeg_image(300, 100);
    let file = tagged_aiff(
        &lib,
        "covered.aiff",
        &[(TagField::Title, "Night Shift")],
        Some(&jpeg),
    );
    point_at(&lib, PLAIN, &file);
    let old = share_state(&lib);
    let r = reload_checked(&lib, PLAIN, &file);
    assert_eq!(r.cover, ReloadCover::Written);
    let image = change(&r, "ImagePath");
    assert_eq!(image.before, None);
    let Some(FieldValue::Text(path)) = image.after else {
        panic!("{image:?}");
    };
    let folder = path.strip_suffix("/artwork.jpg").expect(&path);
    assert!(folder.starts_with("/PIONEER/Artwork/"), "{folder}");
    let names: Vec<String> = r.artwork_files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(
        names,
        ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"].map(|n| format!("{folder}/{n}"))
    );
    let filed = lib.share.join(&path[1..]);
    assert_eq!(fs::read(&filed).unwrap(), jpeg, "the picture byte for byte");
    // The SDK's image check reads the filed file's SHA-256 independently.
    let facts = rbx_sdk::check_artwork_image(&filed).unwrap();
    assert_eq!(
        (r.artwork_files[0].size, r.artwork_files[0].sha256.as_str()),
        (jpeg.len() as u64, facts.sha256.as_str())
    );
    assert_eq!(
        lib.copy().track(PLAIN).unwrap().artwork_path.as_deref(),
        Some(path.as_str())
    );
    // Only the new folder (and its bucket) is new; the old artwork's files
    // as they were.
    let now = share_state(&lib);
    for (file, bytes) in &old {
        assert_eq!(now.get(file), Some(bytes), "{}", file.display());
    }
    let bucket = lib.share.join(&folder[1.."/PIONEER/Artwork/abc".len()]);
    let stray: Vec<&PathBuf> = now
        .keys()
        .filter(|p| !old.contains_key(*p) && !p.starts_with(&bucket))
        .collect();
    assert!(stray.is_empty(), "{stray:?}");

    // Again: the track has artwork now.
    let before = share_state(&lib);
    let r = reload_checked(&lib, PLAIN, &file);
    assert_eq!(r.cover, ReloadCover::Kept);
    assert!(!r.changed, "{:?}", r.changes);
    assert_eq!(share_state(&lib), before);

    // A PNG cover.
    let png = png_image(64, 64);
    let file = tagged_aiff(
        &lib,
        "png.aiff",
        &[(TagField::Title, "Deep Current")],
        Some(&png),
    );
    point_at(&lib, ANALYSED, &file);
    let r = reload_checked(&lib, ANALYSED, &file);
    assert_eq!(r.cover, ReloadCover::Written);
    assert!(r.artwork_files[0].path.ends_with("/artwork.png"), "{r:?}");

    // No picture, and a GIF: nothing filed.
    for (id, name, picture, want) in [
        ("10003", "bare.aiff", None, ReloadCover::NoPicture),
        ("10005", "gif.aiff", Some(&GIF[..]), ReloadCover::PassedOver),
    ] {
        let file = tagged_aiff(&lib, name, &[(TagField::Title, "Other")], picture);
        point_at(&lib, id, &file);
        // Afterglow (10003) is locked; Cold Water (10005) analysed.
        let before = share_state(&lib);
        let r = reload_checked(&lib, id, &file);
        assert_eq!(r.cover, want, "{name}");
        assert_eq!(r.artwork_files, []);
        assert!(r.changes.iter().all(|c| c.column != "ImagePath"));
        assert_eq!(share_state(&lib), before, "{name}");
    }

    // A track with artwork: kept, and no share folder is needed.
    let file = tagged_aiff(
        &lib,
        "brass.aiff",
        &[(TagField::Title, "Brass Parade")],
        Some(&jpeg),
    );
    point_at(&lib, WITH_ART, &file);
    let aside = lib.root.path().join("share-aside");
    fs::rename(&lib.share, &aside).unwrap();
    let r = reload_checked(&lib, WITH_ART, &file);
    assert_eq!(r.cover, ReloadCover::Kept);
    assert!(!lib.share.exists(), "no share folder made");
    fs::rename(&aside, &lib.share).unwrap();
}

/// The refusals, each before anything is written, the copy's files byte for
/// byte as they were: a stored path that is not a file here
/// (`file_unreachable`; through a map the message names the map's local
/// path, which is not read even when it is a file), a text file named as
/// audio (`unreadable`), a file of another format (`unsupported_format`), a
/// track with no stored path, and ids no track has (`not_found`).
#[test]
fn the_refusals_write_nothing() {
    let lib = art_library(&LibrarySpec::default());
    let state = lib.state();
    let options = edit_granted(None);

    // The fixture's stored paths are another machine's.
    let r = reload_refused(reload_tags(&lib.master, PLAIN, &options));
    assert_eq!(
        r.reason,
        EditRefusalReason::FileUnreachable,
        "{}",
        r.message
    );
    let stored = "/library-prefix/music/bravo/night-shift.flac";
    assert_eq!(r.file.as_deref(), Some(stored));
    assert!(
        r.message.contains(&format!("Reload Tag reads {stored}"))
            && !r.message.contains("path map"),
        "{}",
        r.message
    );
    assert_eq!(lib.state(), state);

    // Through a map that covers it, its local path a real file: still
    // refused, the local path named, not read.
    let local = lib.audio.join("bravo/night-shift.flac");
    fs::create_dir_all(local.parent().unwrap()).unwrap();
    fs::write(&local, b"not read").unwrap();
    let mapped = edit_common::edit_granted(Some(&format!(
        "/library-prefix/music={}",
        lib.audio.display()
    )));
    let r = reload_refused(reload_tags(&lib.master, PLAIN, &mapped));
    assert_eq!(r.reason, EditRefusalReason::FileUnreachable);
    assert!(
        r.message.contains(&format!(
            "the path map gives {} for it, which is not read",
            local.display()
        )) && r.message.contains("the path map is not used"),
        "{}",
        r.message
    );
    assert_eq!(lib.state(), state);

    // Text named as audio; another format.
    let text_file = lib.audio.join("notes.aiff");
    fs::write(&text_file, b"just text, not audio").unwrap();
    let other = lib.audio.join("notes.txt");
    fs::write(&other, b"just text").unwrap();
    for (file, want, says) in [
        (&text_file, EditRefusalReason::Unreadable, "cannot be read"),
        (
            &other,
            EditRefusalReason::UnsupportedFormat,
            "is not a format rekordbox plays",
        ),
        (
            &lib.audio,
            EditRefusalReason::FileUnreachable,
            "is not a file here",
        ),
    ] {
        point_at(&lib, PLAIN, file);
        let state = lib.state();
        let r = reload_refused(reload_tags(&lib.master, PLAIN, &options));
        assert_eq!(r.reason, want, "{}", r.message);
        assert!(r.message.contains(says), "{}", r.message);
        assert_eq!(r.file.as_deref(), Some(&*file.to_string_lossy()));
        assert_eq!(lib.state(), state, "{}", file.display());
    }

    // No stored path, a relative one, and a Windows library's (decision
    // 11): not absolute here, refused even when the map gives a real file,
    // which the message names.
    let windows = edit_common::edit_granted(Some(&format!("C:/Music={}", lib.audio.display())));
    fs::write(lib.audio.join("a.aiff"), b"not read").unwrap();
    for (path, options, says) in [
        ("", &options, "has no stored path"),
        (
            "relative/night-shift.aiff",
            &options,
            "not an absolute path here",
        ),
        ("C:/Music/a.aiff", &windows, "not an absolute path here"),
    ] {
        raw_sql(
            &lib,
            &format!("UPDATE djmdContent SET FolderPath = '{path}' WHERE ID = '{PLAIN}';"),
        );
        let state = lib.state();
        let r = reload_refused(reload_tags(&lib.master, PLAIN, options));
        assert_eq!(r.reason, EditRefusalReason::FileUnreachable, "{path:?}");
        assert!(r.message.contains(says), "{path:?}: {}", r.message);
        assert_eq!(lib.state(), state);
    }
    let r = reload_refused(reload_tags(&lib.master, PLAIN, &windows));
    assert!(
        r.message.contains(&format!(
            "the path map gives {} for it, which is not read",
            lib.audio.join("a.aiff").display()
        )),
        "{}",
        r.message
    );

    // Ids no track has.
    let state = lib.state();
    for id in ["424242", "01", "x-1", ""] {
        let r = reload_refused(reload_tags(&lib.master, id, &options));
        assert_eq!(r.reason, EditRefusalReason::NotFound, "{id}: {}", r.message);
        assert_eq!(r.file, None);
    }
    assert_eq!(lib.state(), state);
}

/// The share guard, for a track with no artwork: no share folder is
/// `share_missing`; a link, an upper-case link and a file among
/// `Artwork`'s three-character entries are `target_unsafe`, nothing
/// written and the link's target still empty. A track with artwork reloads
/// beside them: its reload files no picture.
#[cfg(unix)]
#[test]
fn the_share_guard_refuses_a_track_with_no_artwork() {
    let lib = art_library(&LibrarySpec::default());
    let jpeg = jpeg_image(30, 30);
    let file = tagged_aiff(&lib, "a.aiff", &[(TagField::Title, "A")], Some(&jpeg));
    point_at(&lib, PLAIN, &file);
    let art_file = tagged_aiff(&lib, "b.aiff", &[(TagField::Title, "B")], Some(&jpeg));
    point_at(&lib, WITH_ART, &art_file);
    let options = edit_granted(None);
    let artwork = lib.share.join("PIONEER/Artwork");

    let aside = lib.root.path().join("share-aside");
    fs::rename(&lib.share, &aside).unwrap();
    let state = lib.state();
    let r = reload_refused(reload_tags(&lib.master, PLAIN, &options));
    assert_eq!(r.reason, EditRefusalReason::ShareMissing, "{}", r.message);
    assert_eq!(lib.state(), state);
    fs::rename(&aside, &lib.share).unwrap();

    let trap = lib.root.path().join("trap");
    fs::create_dir(&trap).unwrap();
    for (name, link) in [("3f2", true), ("ABC", true), ("fff", false)] {
        if link {
            std::os::unix::fs::symlink(&trap, artwork.join(name)).unwrap();
        } else {
            fs::write(artwork.join(name), b"a file").unwrap();
        }
        let state = lib.state();
        let r = reload_refused(reload_tags(&lib.master, PLAIN, &options));
        assert_eq!(r.reason, EditRefusalReason::TargetUnsafe, "{}", r.message);
        assert!(
            r.message.contains(&format!("PIONEER/Artwork/{name}")),
            "{}",
            r.message
        );
        assert_eq!(lib.state(), state, "{name}: nothing written");
        assert_eq!(fs::read_dir(&trap).unwrap().count(), 0, "{name}");
        // A track with artwork goes ahead: no file is filed for it.
        let r = reloaded(reload_tags(&lib.master, WITH_ART, &options));
        assert_eq!(r.cover, ReloadCover::Kept);
        assert_eq!(fs::read_dir(&trap).unwrap().count(), 0, "{name}");
        fs::remove_file(artwork.join(name)).unwrap();
    }
    still_opens(&lib);
}

/// A library in use: refused `not_at_rest`, nothing written, the audio
/// file as it was.
#[test]
fn a_library_in_use_is_refused() {
    let lib = art_library(&LibrarySpec::default());
    let file = tagged_aiff(&lib, "a.aiff", &plain_tags(), None);
    point_at(&lib, PLAIN, &file);
    fs::write(lib.folder().join("master.db-journal"), b"").unwrap();
    let state = lib.state();
    let was = audio(&file);
    let r = reload_refused(reload_tags(&lib.master, PLAIN, &edit_granted(None)));
    assert_eq!(r.reason, EditRefusalReason::NotAtRest, "{}", r.message);
    assert_eq!(lib.state(), state);
    assert_eq!(audio(&file), was);
}

/// A failure inside upstream's transaction after its cover was filed: a
/// trigger aborts the row's update (upstream's own test does it for a
/// reload). `failed`, `library_changed: true`, and the cover's files named
/// in `share_files`, still there; the row and the lookup tables as they
/// were (the transaction rolled back); the audio file as it was.
#[test]
fn a_failure_after_the_cover_reports_it_and_leaves_it() {
    let lib = art_library(&LibrarySpec::default());
    let jpeg = jpeg_image(40, 30);
    let file = tagged_aiff(
        &lib,
        "covered.aiff",
        &[
            (TagField::Title, "Night Shift"),
            (TagField::Artist, "Brand New"),
        ],
        Some(&jpeg),
    );
    point_at(&lib, PLAIN, &file);
    raw_sql(
        &lib,
        "CREATE TRIGGER refuse_reload BEFORE UPDATE OF Title ON djmdContent \
         BEGIN SELECT RAISE(ABORT, 'reload refused by the test'); END;",
    );
    let copy = lib.copy();
    let prior = row(&copy, PLAIN);
    let tables = tables_but(&copy, &["agentRegistry"]);
    drop(copy);
    let share_before = share_state(&lib);
    let was = audio(&file);
    let f = reload_failed(reload_tags(&lib.master, PLAIN, &edit_granted(None)));
    assert!(f.library_changed);
    assert!(
        f.error.message.contains("reload refused by the test"),
        "{}",
        f.error.message
    );
    assert!(f.share_changed);
    let files = f.share_files.unwrap();
    assert_eq!(files.len(), 3, "{files:?}");
    assert!(files[0].starts_with("/PIONEER/Artwork/"), "{files:?}");
    for name in &files {
        assert!(lib.share.join(&name[1..]).is_file(), "{name} still there");
    }
    assert!(files.iter().any(|f| f.ends_with("/artwork.jpg")));
    let copy = still_opens(&lib);
    assert_eq!(row(&copy, PLAIN), prior);
    assert_eq!(tables_but(&copy, &["agentRegistry"]), tables);
    assert!(lookup_id(&copy, "djmdArtist", "Name", "Brand New").is_none());
    let now = share_state(&lib);
    for (path, bytes) in &share_before {
        assert_eq!(now.get(path), Some(bytes));
    }
    assert_eq!(audio(&file), was);
}

/// An M4A (AAC): upstream's read confirms the codec, so the reload writes
/// `FileType` 4 over the fixture's FLAC type (5).
#[test]
fn an_m4a_writes_its_file_type() {
    let lib = art_library(&LibrarySpec::default());
    let file = tagged_audio(
        &lib,
        Fixture::M4aAac,
        "aac.m4a",
        &[(TagField::Title, "Night Shift")],
        None,
    );
    point_at(&lib, PLAIN, &file);
    let r = reload_checked(&lib, PLAIN, &file);
    let file_type = change(&r, "FileType");
    assert_eq!(file_type.before, Some(FieldValue::Integer(5)));
    assert_eq!(file_type.after, Some(FieldValue::Integer(4)));
}

/// The read-back rejects a wrong write. A trigger that runs inside
/// upstream's transaction, after a column it writes, makes one more change
/// that is not upstream's: each is `failed`, `library_changed: true`, with
/// the check's own message; the share as it was.
#[test]
fn the_read_back_rejects_a_write_that_is_not_upstreams() {
    let tags = [
        (TagField::Title, "Night Shift"),
        (TagField::Artist, "Bravo"),
        (TagField::Comment, "From the tag"),
        (TagField::TrackNumber, "7"),
    ];
    for (after, body, says) in [
        (
            "Title",
            "UPDATE djmdContent SET Rating = 255 WHERE ID = NEW.ID;",
            "has other values in Rating",
        ),
        (
            "Title",
            "INSERT INTO djmdGenre (ID, Name, UUID, rb_local_deleted, created_at, updated_at) \
             VALUES ('987654', 'Rogue', 'rogue-uuid', 0, NEW.updated_at, NEW.updated_at);",
            "is named `Rogue`, which no tag of the file gives",
        ),
        (
            "Title",
            "UPDATE djmdArtist SET Name = 'Alpha Renamed' WHERE Name = 'Alpha';",
            "a djmdArtist row there before",
        ),
        (
            "Title",
            "UPDATE djmdContent SET rb_local_usn = rb_local_usn + 1000000 WHERE ID = '10003';",
            "the tracks written are [10002, 10003]",
        ),
        (
            "Title",
            "UPDATE djmdContent SET KeyID = \
             (SELECT ID FROM djmdKey WHERE ScaleName = 'Am' LIMIT 1) WHERE ID = NEW.ID;",
            "KeyID changed, though the file's tags fill none of them",
        ),
        (
            "TrackNo",
            "UPDATE djmdContent SET Commnt = 'Tampered' WHERE ID = NEW.ID;",
            "its Commnt is `Tampered`, not `From the tag`",
        ),
        (
            "TrackNo",
            "UPDATE djmdContent SET ArtistID = \
             (SELECT ID FROM djmdArtist WHERE Name = 'Alpha' LIMIT 1) WHERE ID = NEW.ID;",
            "not the live djmdArtist row named `Bravo`",
        ),
    ] {
        let lib = art_library(&LibrarySpec::default());
        let file = tagged_aiff(&lib, "plain.aiff", &tags, None);
        point_at(&lib, PLAIN, &file);
        raw_sql(
            &lib,
            &format!(
                "CREATE TRIGGER not_upstreams AFTER UPDATE OF {after} ON djmdContent \
                 WHEN NEW.ID = '{PLAIN}' BEGIN {body} END;"
            ),
        );
        let share = share_state(&lib);
        let was = audio(&file);
        let f = reload_failed(reload_tags(&lib.master, PLAIN, &edit_granted(None)));
        assert!(f.library_changed, "{says}");
        assert_eq!(f.error.kind, rbx_sdk::ErrorKind::Internal, "{says}");
        assert!(
            f.error.message.contains(says),
            "want {says:?}: {}",
            f.error.message
        );
        assert!(!f.share_changed, "{says}");
        assert_eq!(f.share_files, Some(Vec::new()));
        assert_eq!(share_state(&lib), share);
        assert_eq!(audio(&file), was);
    }
}
