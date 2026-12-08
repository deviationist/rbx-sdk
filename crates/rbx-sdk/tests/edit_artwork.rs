//! `edit_track` of `artwork` on fixture libraries with a share folder, and
//! generated images: a set on a track with no artwork and on one with,
//! the same image again, an upper-case extension, a clear (the files
//! stay), a clear of a track with none (not called), the image refusals,
//! the share guard, an id no track has, and a failure after upstream
//! filed the image (its files reported, still there). After every write
//! the copy is reopened and `quick_check` passes. Feature `write`; every
//! library and image is in a temp folder.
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
    edit_failed, edit_granted, edit_refused, edit_track, edited, files_under, library, raw_sql,
    rows_by_id, set, tables_but, Lib,
};
use image::GenericImageView;
use rbx_sdk::testing::{jpeg_image, png_image, LibrarySpec};
use rbx_sdk::{
    EditField, EditRefusalReason, Edited, FieldValue, LibraryCopy, WrittenFile, EDIT_SCHEMA_VERSION,
};

/// "Deep Current": no artwork (`ImagePath` NULL).
const TRACK: &str = "10001";
/// A track given artwork with its three files ([`OLD`]).
const WITH_ART: &str = "10002";
/// A track whose `ImagePath` is `""`.
const EMPTY: &str = "10003";
/// The artwork [`WITH_ART`] has, its folder under the share.
const OLD: &str = "/PIONEER/Artwork/0ab/0ab12345-6789-4abc-8def-0123456789ab";

/// A fixture library as an add takes it, with `share/PIONEER/Artwork`, the
/// old artwork's three files filed under [`OLD`] for [`WITH_ART`], and
/// [`EMPTY`]'s `ImagePath` set to `""`.
fn art_library() -> Lib {
    let lib = library(&LibrarySpec::default());
    let old = lib.share.join(OLD.trim_start_matches('/'));
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("artwork.jpg"), jpeg_image(50, 50)).unwrap();
    fs::write(old.join("artwork_m.jpg"), jpeg_image(240, 240)).unwrap();
    fs::write(old.join("artwork_s.jpg"), jpeg_image(80, 80)).unwrap();
    raw_sql(
        &lib,
        &format!(
            "UPDATE djmdContent SET ImagePath = '{OLD}/artwork.jpg' WHERE ID = '{WITH_ART}';
             UPDATE djmdContent SET ImagePath = '' WHERE ID = '{EMPTY}';"
        ),
    );
    lib
}

/// [`OLD`]'s three files, share-relative, in name order.
fn old_files() -> Vec<String> {
    ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"]
        .iter()
        .map(|name| format!("{OLD}/{name}"))
        .collect()
}

/// An image file in the library's `images` folder (beside it, not in it).
fn image(lib: &Lib, name: &str, bytes: &[u8]) -> PathBuf {
    let folder = lib.root.path().join("images");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

/// An image's bytes and modification time.
fn seen(path: &Path) -> (Vec<u8>, std::time::SystemTime) {
    (
        fs::read(path).unwrap(),
        fs::metadata(path).unwrap().modified().unwrap(),
    )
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

/// `agentRegistry.localUpdateCount`.
fn counter(copy: &LibraryCopy) -> String {
    let tables = copy.tables().unwrap();
    let t = tables.iter().find(|t| t.name == "agentRegistry").unwrap();
    let id = t.columns.iter().position(|c| c == "registry_id").unwrap();
    let value = t.columns.iter().position(|c| c == "int_1").unwrap();
    t.rows
        .iter()
        .find(|r| r[id].as_deref() == Some("localUpdateCount"))
        .unwrap()[value]
        .clone()
        .unwrap()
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

/// `/PIONEER/Artwork/<b>/<uuid>/artwork.<ext>`: `<uuid>` in upstream's
/// shape, `<b>` its first three characters. Gives the folder's
/// share-relative path.
fn filed_as(path: &str, ext: &str) -> String {
    let rest = path.strip_prefix("/PIONEER/Artwork/").expect(path);
    let parts: Vec<&str> = rest.split('/').collect();
    assert_eq!(parts.len(), 3, "{path}");
    let (bucket, uuid, name) = (parts[0], parts[1], parts[2]);
    let groups: Vec<usize> = uuid.split('-').map(str::len).collect();
    assert_eq!(groups, [8, 4, 4, 4, 12], "{uuid}");
    assert!(
        uuid.bytes()
            .all(|b| b == b'-' || b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "{uuid}"
    );
    assert_eq!(&uuid[..3], bucket);
    assert_eq!(name, format!("artwork.{ext}"));
    format!("/PIONEER/Artwork/{bucket}/{uuid}")
}

/// The small size upstream makes of `bytes`: the middle square, resized
/// to `side` with Lanczos3, a JPEG at quality 90 (`write_artwork_sizes`).
fn small_size(bytes: &[u8], side: u32) -> Vec<u8> {
    let decoded = image::load_from_memory(bytes).unwrap();
    let (w, h) = decoded.dimensions();
    let square = w.min(h);
    let small = decoded
        .crop_imm((w - square) / 2, (h - square) / 2, square, square)
        .resize_exact(side, side, image::imageops::FilterType::Lanczos3)
        .to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
        .encode_image(&small)
        .unwrap();
    out
}

/// A set filed `bytes` as `artwork.<ext>` and its two sizes, each read
/// back: the outcome's files are the folder's, byte for byte, the small
/// sizes upstream's (the middle square at 240 and 80). Gives the folder,
/// share-relative.
fn files_filed(lib: &Lib, e: &Edited, bytes: &[u8], ext: &str) -> String {
    let Some(FieldValue::Text(path)) = &e.after else {
        panic!("no artwork after: {e:?}");
    };
    let folder = filed_as(path, ext);
    let on_disk = |name: &str| fs::read(lib.share.join(&folder[1..]).join(name)).unwrap();
    let want: Vec<WrittenFile> = [
        (format!("artwork.{ext}"), bytes.to_vec()),
        ("artwork_m.jpg".into(), small_size(bytes, 240)),
        ("artwork_s.jpg".into(), small_size(bytes, 80)),
    ]
    .into_iter()
    .map(|(name, bytes)| {
        assert_eq!(on_disk(&name), bytes, "{name}");
        WrittenFile {
            path: format!("{folder}/{name}"),
            size: bytes.len() as u64,
            sha256: sha256(&bytes),
        }
    })
    .collect();
    assert_eq!(e.artwork_files.as_deref(), Some(&want[..]));
    for (name, side) in [("artwork_m.jpg", 240), ("artwork_s.jpg", 80)] {
        let decoded = image::load_from_memory(&on_disk(name)).unwrap();
        assert_eq!(decoded.dimensions(), (side, side), "{name}");
    }
    let names: Vec<String> = fs::read_dir(lib.share.join(&folder[1..]))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 3, "{names:?}");
    folder
}

/// SHA-256 of an image's bytes, lowercase hex: the image check's own
/// digest, of a temp file named by the bytes' format.
fn sha256(bytes: &[u8]) -> String {
    let dir = tempfile::tempdir().unwrap();
    let name = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "x.jpg"
    } else {
        "x.png"
    };
    let path = dir.path().join(name);
    fs::write(&path, bytes).unwrap();
    rbx_sdk::check_artwork_image(&path).unwrap().sha256
}

/// The share's files and folders, with their bytes.
fn share_state(lib: &Lib) -> BTreeMap<PathBuf, Vec<u8>> {
    files_under(&lib.share)
}

/// A set on a track with no artwork: a new folder in the share with the
/// image byte for byte and its two sizes cut to the middle (a 300×100 PNG),
/// `ImagePath` upstream's path to it, the details' `artwork_path` that, the
/// row's other columns, every other row and table, the share's other files
/// and the image as they were.
#[test]
fn a_set_files_the_image_and_its_two_sizes_and_reads_them_back() {
    let lib = art_library();
    let options = edit_granted(None);
    let bytes = png_image(300, 100);
    let given = image(&lib, "click.png", &bytes);
    let image_before = seen(&given);
    let start = lib.copy();
    let prior = row(&start, TRACK);
    let others = tables_but(&start, &["djmdContent", "agentRegistry"]);
    let content = rows_by_id(&start, "djmdContent");
    let share_before = share_state(&lib);
    drop(start);

    let value = given.to_string_lossy().into_owned();
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Artwork, &value),
        &options,
    ));
    assert_eq!(e.schema_version, EDIT_SCHEMA_VERSION);
    assert_eq!(
        (e.id.as_str(), e.field, e.value.as_str()),
        (TRACK, EditField::Artwork, value.as_str())
    );
    assert_eq!(e.title, "Deep Current");
    assert_eq!(e.column, "ImagePath");
    assert!(e.changed);
    assert_eq!(e.before, None);
    assert_eq!(e.stored_before, None, "NULL before");
    assert_eq!(e.stored_after, e.after);
    assert_eq!(e.artwork_files_kept, None, "no artwork before");
    assert_eq!(e.overridden_checks, None);
    let folder = files_filed(&lib, &e, &bytes, "png");

    let copy = still_opens(&lib);
    let details = copy.track(TRACK).unwrap();
    assert_eq!(
        details.artwork_path.map(FieldValue::Text),
        e.after,
        "the details read it back"
    );
    let now = row(&copy, TRACK);
    assert_eq!(
        moved(&prior, &now),
        ["ImagePath", "rb_local_usn", "updated_at"]
    );
    assert_eq!(counter(&copy), now["rb_local_usn"].clone().unwrap());
    assert_eq!(tables_but(&copy, &["djmdContent", "agentRegistry"]), others);
    let mut content_now = rows_by_id(&copy, "djmdContent");
    content_now.remove(TRACK);
    let mut content_before = content;
    content_before.remove(TRACK);
    assert_eq!(content_now, content_before, "no other track written");

    // The share: what it held, plus the new folder (and its bucket when
    // new) with the three files. A folder is listed by its path.
    let after = share_state(&lib);
    let new: Vec<String> = after
        .keys()
        .filter(|p| !share_before.contains_key(*p))
        .map(|p| format!("/{}", p.strip_prefix(&lib.share).unwrap().to_string_lossy()))
        .collect();
    for (path, bytes) in &share_before {
        assert_eq!(after.get(path), Some(bytes), "{} kept", path.display());
    }
    let bucket = &folder[..folder.rfind('/').unwrap()];
    let mut want = vec![
        folder.clone(),
        format!("{folder}/artwork.png"),
        format!("{folder}/artwork_m.jpg"),
        format!("{folder}/artwork_s.jpg"),
    ];
    if bucket != "/PIONEER/Artwork/0ab" {
        want.push(bucket.to_string());
    }
    want.sort();
    let mut new_sorted = new;
    new_sorted.sort();
    assert_eq!(new_sorted, want);
    assert_eq!(seen(&given), image_before, "the image is as it was");
}

/// A set on a track that has artwork (a JPEG): `before` names the old path,
/// whose files stay byte for byte. The same image again: a second folder,
/// the first one's files as they were.
#[test]
fn a_set_over_artwork_and_the_same_image_again_leave_the_old_files() {
    let lib = art_library();
    let options = edit_granted(None);
    let bytes = jpeg_image(120, 200);
    let given = image(&lib, "cover.jpg", &bytes);
    let value = given.to_string_lossy().into_owned();
    let old = share_state(&lib);

    let first = edited(edit_track(
        &lib.master,
        WITH_ART,
        &set(EditField::Artwork, &value),
        &options,
    ));
    assert!(first.changed);
    assert_eq!(
        first.before,
        Some(FieldValue::Text(format!("{OLD}/artwork.jpg")))
    );
    assert_eq!(first.stored_before, first.before);
    assert_eq!(first.artwork_files_kept, Some(old_files()));
    let one = files_filed(&lib, &first, &bytes, "jpg");
    let after_first = share_state(&lib);
    for (path, bytes) in &old {
        assert_eq!(
            after_first.get(path),
            Some(bytes),
            "{} kept",
            path.display()
        );
    }
    still_opens(&lib);

    let second = edited(edit_track(
        &lib.master,
        WITH_ART,
        &set(EditField::Artwork, &value),
        &options,
    ));
    assert!(second.changed, "a new folder and a new path every time");
    assert_eq!(second.before, first.after);
    assert_eq!(
        second.artwork_files_kept,
        first
            .artwork_files
            .as_ref()
            .map(|files| files.iter().map(|f| f.path.clone()).collect::<Vec<_>>()),
        "the first set's files stay"
    );
    let two = files_filed(&lib, &second, &bytes, "jpg");
    assert_ne!(one, two);
    let after_second = share_state(&lib);
    for (path, bytes) in &after_first {
        assert_eq!(
            after_second.get(path),
            Some(bytes),
            "{} kept",
            path.display()
        );
    }
    let copy = still_opens(&lib);
    assert_eq!(
        copy.track(WITH_ART)
            .unwrap()
            .artwork_path
            .map(FieldValue::Text),
        second.after
    );
}

/// An upper-case `.JPEG` is filed as `artwork.jpeg`, as upstream lowers
/// the extension.
#[test]
fn an_upper_case_extension_is_filed_in_lower_case() {
    let lib = art_library();
    let bytes = jpeg_image(64, 64);
    let given = image(&lib, "UPPER.JPEG", &bytes);
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Artwork, &given.to_string_lossy()),
        &edit_granted(None),
    ));
    files_filed(&lib, &e, &bytes, "jpeg");
    still_opens(&lib);
}

/// A clear of a track with artwork: `ImagePath` `""`, its files where they
/// were (the whole share as it was), the row written. It needs no share
/// folder: with none it clears the same way.
#[test]
fn a_clear_writes_empty_and_leaves_the_files() {
    for share in [true, false] {
        let lib = art_library();
        if !share {
            fs::remove_dir_all(&lib.share).unwrap();
        }
        let share_before = share_state_or_none(&lib);
        let prior = row(&lib.copy(), WITH_ART);
        let e = edited(edit_track(
            &lib.master,
            WITH_ART,
            &set(EditField::Artwork, ""),
            &edit_granted(None),
        ));
        assert!(e.changed);
        assert_eq!(
            e.before,
            Some(FieldValue::Text(format!("{OLD}/artwork.jpg")))
        );
        assert_eq!(e.after, None);
        assert_eq!(e.stored_after, Some(FieldValue::Text(String::new())));
        assert_eq!(e.artwork_files, Some(Vec::new()));
        // The old files, named; none when the copy has no share's files.
        let kept = if share { old_files() } else { Vec::new() };
        assert_eq!(e.artwork_files_kept, Some(kept), "share {share}");
        let copy = still_opens(&lib);
        assert_eq!(copy.track(WITH_ART).unwrap().artwork_path, None);
        let now = row(&copy, WITH_ART);
        assert_eq!(
            moved(&prior, &now),
            ["ImagePath", "rb_local_usn", "updated_at"]
        );
        assert_eq!(now["ImagePath"].as_deref(), Some(""));
        assert_eq!(share_state_or_none(&lib), share_before, "share {share}");
    }
}

fn share_state_or_none(lib: &Lib) -> Option<BTreeMap<PathBuf, Vec<u8>>> {
    lib.share.exists().then(|| share_state(lib))
}

/// A clear of a track that shows no artwork (`NULL` or `""`) is not
/// called: `changed: false`, nothing written, every byte of the copy as it
/// was.
#[test]
fn a_clear_of_a_track_without_artwork_writes_nothing() {
    let lib = art_library();
    for (id, stored) in [
        (TRACK, None),
        (EMPTY, Some(FieldValue::Text(String::new()))),
    ] {
        let state = lib.state();
        let e = edited(edit_track(
            &lib.master,
            id,
            &set(EditField::Artwork, ""),
            &edit_granted(None),
        ));
        assert!(!e.changed, "{id}");
        assert_eq!((e.before.clone(), e.after.clone()), (None, None), "{id}");
        assert_eq!(e.stored_before, stored, "{id}");
        assert_eq!(e.stored_after, stored, "{id}");
        assert_eq!(e.artwork_files, Some(Vec::new()));
        assert_eq!(e.artwork_files_kept, None, "{id}");
        assert_eq!(lib.state(), state, "{id}: nothing written");
    }
}

/// Each image the check refuses is `invalid_value`, with the check's
/// message, before anything is written: the copy's bytes and the share as
/// they were. An id that is not a number is `not_found` first; one no
/// track has is `not_found` after the image check.
#[test]
fn the_image_refusals_write_nothing() {
    let lib = art_library();
    let options = edit_granted(None);
    let mut undecodable = b"\x89PNG\r\n\x1a\n".to_vec();
    undecodable.extend_from_slice(b"not the rest of a PNG");
    let folder_named = lib.root.path().join("images").join("folder.png");
    fs::create_dir_all(&folder_named).unwrap();
    let cases: Vec<(String, &str)> = vec![
        ("relative/cover.png".into(), "is not absolute"),
        (
            image(&lib, "cover.gif", b"GIF89a").to_string_lossy().into(),
            "is not a JPEG or PNG",
        ),
        (
            lib.root
                .path()
                .join("images/missing.png")
                .to_string_lossy()
                .into(),
            "does not exist",
        ),
        (
            folder_named.to_string_lossy().into(),
            "is not a regular file",
        ),
        (
            image(&lib, "png.jpg", &png_image(4, 4))
                .to_string_lossy()
                .into(),
            "is named as a JPEG but does not start as one",
        ),
        (
            image(&lib, "text.png", b"plain text")
                .to_string_lossy()
                .into(),
            "is named as a PNG but does not start as one",
        ),
        (
            image(&lib, "broken.png", &undecodable)
                .to_string_lossy()
                .into(),
            "does not decode as an image",
        ),
    ];
    let state = lib.state();
    for (value, says) in &cases {
        let r = edit_refused(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Artwork, value),
            &options,
        ));
        assert_eq!(r.reason, EditRefusalReason::InvalidValue, "{value}");
        assert!(r.message.contains(says), "{value}: {}", r.message);
        assert_eq!(
            Some(r.message.clone()),
            rbx_sdk::check_artwork_image(Path::new(value))
                .err()
                .map(|r| r.message),
            "the check's own message"
        );
        assert_eq!(lib.state(), state, "{value}: nothing written");
    }
    let good = image(&lib, "good.png", &png_image(10, 10))
        .to_string_lossy()
        .into_owned();
    let state = lib.state();
    let r = edit_refused(edit_track(
        &lib.master,
        "x-1",
        &set(EditField::Artwork, "relative.png"),
        &options,
    ));
    assert_eq!(r.reason, EditRefusalReason::NotFound, "{}", r.message);
    let r = edit_refused(edit_track(
        &lib.master,
        "424242",
        &set(EditField::Artwork, "relative.png"),
        &options,
    ));
    assert_eq!(r.reason, EditRefusalReason::InvalidValue, "{}", r.message);
    let r = edit_refused(edit_track(
        &lib.master,
        "424242",
        &set(EditField::Artwork, &good),
        &options,
    ));
    assert_eq!(r.reason, EditRefusalReason::NotFound, "{}", r.message);
    assert!(r.message.contains("424242"), "{}", r.message);
    assert_eq!(lib.state(), state, "nothing written");
}

/// A FIFO named as an image is refused from its metadata, never opened
/// (the edit returns; nothing waits for a writer).
#[cfg(unix)]
#[test]
fn a_fifo_named_as_an_image_is_refused_without_blocking() {
    let lib = art_library();
    let fifo = lib.root.path().join("x.jpg");
    // `mkfifo(1)`: on Linux and macOS alike (rustix has no mkfifoat on macOS).
    assert!(std::process::Command::new("mkfifo")
        .arg("-m")
        .arg("600")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let state = lib.state();
    let (tx, rx) = std::sync::mpsc::channel();
    let master = lib.master.clone();
    let value = fifo.to_string_lossy().into_owned();
    std::thread::spawn(move || {
        let _ = tx.send(edit_track(
            &master,
            TRACK,
            &set(EditField::Artwork, &value),
            &edit_granted(None),
        ));
    });
    let outcome = rx
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the edit returns without opening the FIFO");
    let r = edit_refused(outcome);
    assert_eq!(r.reason, EditRefusalReason::InvalidValue);
    assert!(r.message.contains("is not a regular file"), "{}", r.message);
    assert_eq!(lib.state(), state);
}

/// The share guard: no share folder is `share_missing`; a link, an
/// upper-case link and a file among `Artwork`'s three-character entries
/// are `target_unsafe`, with nothing written and the link's target still
/// empty. Other names are not looked at. A clear needs no share guard.
#[cfg(unix)]
#[test]
fn the_share_guard_refuses_a_set_and_not_a_clear() {
    let lib = art_library();
    let options = edit_granted(None);
    let value = image(&lib, "click.png", &png_image(30, 10))
        .to_string_lossy()
        .into_owned();
    let artwork = lib.share.join("PIONEER/Artwork");

    let aside = lib.root.path().join("share-aside");
    fs::rename(&lib.share, &aside).unwrap();
    let state = lib.state();
    let r = edit_refused(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Artwork, &value),
        &options,
    ));
    assert_eq!(r.reason, EditRefusalReason::ShareMissing, "{}", r.message);
    assert!(r.message.contains("share is not a folder"), "{}", r.message);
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
        let r = edit_refused(edit_track(
            &lib.master,
            TRACK,
            &set(EditField::Artwork, &value),
            &options,
        ));
        assert_eq!(r.reason, EditRefusalReason::TargetUnsafe, "{}", r.message);
        assert!(
            r.message.contains(&format!("PIONEER/Artwork/{name}"))
                && r.message.contains("is not a plain folder"),
            "{}",
            r.message
        );
        assert_eq!(lib.state(), state, "{name}: nothing written");
        assert_eq!(fs::read_dir(&trap).unwrap().count(), 0, "{name}");
        // A clear goes ahead: it writes no file.
        let e = edited(edit_track(
            &lib.master,
            WITH_ART,
            &set(EditField::Artwork, ""),
            &options,
        ));
        assert_eq!(e.artwork_files, Some(Vec::new()));
        assert_eq!(fs::read_dir(&trap).unwrap().count(), 0, "{name}");
        fs::remove_file(artwork.join(name)).unwrap();
    }
    // Other names are not looked at: a set goes ahead beside them.
    std::os::unix::fs::symlink(&trap, artwork.join("misc")).unwrap();
    std::os::unix::fs::symlink(&trap, artwork.join("abcd")).unwrap();
    let e = edited(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Artwork, &value),
        &options,
    ));
    assert_eq!(e.artwork_files.unwrap().len(), 3);
    assert_eq!(fs::read_dir(&trap).unwrap().count(), 0);
    still_opens(&lib);
}

/// A failure after upstream filed the image: a trigger aborts the row's
/// update (after the files, before the row, as upstream writes them).
/// `failed`, `library_changed: true`, and the files upstream wrote named
/// in `share_files`, still there, the row as it was.
#[test]
fn a_failure_after_the_files_reports_them_and_leaves_them() {
    let lib = art_library();
    raw_sql(
        &lib,
        "CREATE TRIGGER refuse_artwork BEFORE UPDATE OF ImagePath ON djmdContent \
         BEGIN SELECT RAISE(ABORT, 'artwork refused by the test'); END;",
    );
    let bytes = png_image(40, 30);
    let given = image(&lib, "click.png", &bytes);
    let share_before = share_state(&lib);
    let prior = row(&lib.copy(), TRACK);
    let f = edit_failed(edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Artwork, &given.to_string_lossy()),
        &edit_granted(None),
    ));
    assert!(f.library_changed);
    assert_eq!(f.field, EditField::Artwork);
    assert!(
        f.error.message.contains("artwork refused by the test"),
        "{}",
        f.error.message
    );
    assert_eq!(f.share_changed, Some(true));
    let files = f.share_files.clone().unwrap();
    assert_eq!(files.len(), 3, "{files:?}");
    let folder = filed_as(&files[0], "png");
    assert_eq!(
        files,
        [
            format!("{folder}/artwork.png"),
            format!("{folder}/artwork_m.jpg"),
            format!("{folder}/artwork_s.jpg"),
        ]
    );
    for file in &files {
        assert!(lib.share.join(&file[1..]).is_file(), "{file} left in place");
    }
    assert_eq!(
        fs::read(lib.share.join(&files[0][1..])).unwrap(),
        bytes,
        "the checked bytes"
    );
    for (path, bytes) in &share_before {
        assert_eq!(
            share_state(&lib).get(path),
            Some(bytes),
            "{} kept",
            path.display()
        );
    }
    let copy = still_opens(&lib);
    assert_eq!(row(&copy, TRACK), prior, "the row as it was");

    // A clear that fails reports nothing of the share: it writes no file.
    let f = edit_failed(edit_track(
        &lib.master,
        WITH_ART,
        &set(EditField::Artwork, ""),
        &edit_granted(None),
    ));
    assert!(f.library_changed);
    assert_eq!((f.share_changed, f.share_files), (None, None));
    // Another field reports nothing of the share either.
    let f = edit_track(
        &lib.master,
        TRACK,
        &set(EditField::Genre, "Techno"),
        &edit_granted(None),
    );
    let e = edited(f);
    assert_eq!(e.artwork_files, None);
    assert_eq!(e.artwork_files_kept, None);
    assert_eq!(e.after, Some(FieldValue::Text("Techno".into())));
}
