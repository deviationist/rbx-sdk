//! `read_tags`, `read_artwork`, `read_tags_files`, `writable` and
//! `read_key`, through the public API. Tags are added with `tag_with_lofty` (an independent writer),
//! so a change in upstream's reader shows here. Everything is in temp dirs.
#![cfg(feature = "rekordbox")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation
)]

use std::path::{Path, PathBuf};

use lofty::file::TaggedFileExt;
use lofty::picture::{Picture, PictureType};
use lofty::tag::{Tag, TagExt, TagType};
use rbx_sdk::tags::{
    read_artwork, read_key, read_tags, read_tags_files, AudioFormat, KeyReadOutcome, RefusalReason,
    TagField, TagFields, TagKind, TagsOutcome, Writable,
};
use rbx_sdk::testing::{audio_fixture, tag_with_lofty, tiny_jpeg, tiny_png, Fixture};
use rbx_sdk::ErrorKind;

const FORMATS: [(Fixture, &str, AudioFormat, u8); 6] = [
    (Fixture::Mp3, "a.mp3", AudioFormat::Mp3, 1),
    (Fixture::Aiff, "a.aiff", AudioFormat::Aiff, 12),
    (Fixture::Flac, "a.flac", AudioFormat::Flac, 5),
    (Fixture::Wav, "a.wav", AudioFormat::Wav, 11),
    (Fixture::M4aAac, "aac.m4a", AudioFormat::M4a, 4),
    (Fixture::M4aAlac, "alac.m4a", AudioFormat::M4a, 6),
];

/// Every field with the value `tag_with_lofty` writes it as.
const VALUES: [(TagField, &str); 19] = [
    (TagField::Title, "Tone"),
    (TagField::Artist, "Artist"),
    (TagField::Album, "Album"),
    (TagField::AlbumArtist, "Album Artist"),
    (TagField::OriginalArtist, "Original Artist"),
    (TagField::Composer, "Composer"),
    (TagField::Remixer, "Remixer"),
    (TagField::Lyricist, "Lyricist"),
    (TagField::Subtitle, "Subtitle"),
    (TagField::Isrc, "USRC17607839"),
    (TagField::Genre, "House"),
    (TagField::Label, "Label"),
    (TagField::Comment, "A comment"),
    (TagField::Year, "1999"),
    (TagField::ReleaseDate, "1999-05-04"),
    (TagField::TrackNumber, "3"),
    (TagField::DiscNumber, "2"),
    (TagField::Bpm, "127.5"),
    (TagField::Key, "Am"),
];

/// What `read_tags` shows for `field`, as the string it was written as.
fn shown(fields: &TagFields, field: TagField) -> Option<String> {
    match field {
        TagField::Title => Some(fields.title.clone()),
        TagField::Artist => fields.artist.clone(),
        TagField::Album => fields.album.clone(),
        TagField::AlbumArtist => fields.album_artist.clone(),
        TagField::OriginalArtist => fields.original_artist.clone(),
        TagField::Composer => fields.composer.clone(),
        TagField::Remixer => fields.remixer.clone(),
        TagField::Lyricist => fields.lyricist.clone(),
        TagField::Subtitle => fields.subtitle.clone(),
        TagField::Isrc => fields.isrc.clone(),
        TagField::Genre => fields.genre.clone(),
        TagField::Label => fields.label.clone(),
        TagField::Comment => fields.comment.clone(),
        TagField::Year => fields.year.map(|v| v.to_string()),
        TagField::ReleaseDate => fields.release_date.clone(),
        TagField::TrackNumber => fields.track_number.map(|v| v.to_string()),
        TagField::DiscNumber => fields.disc_number.map(|v| v.to_string()),
        TagField::Bpm => fields.bpm.map(|v| v.to_string()),
        TagField::Key => fields.key.clone(),
    }
}

fn fixture(dir: &Path, which: Fixture, name: &str) -> PathBuf {
    audio_fixture(dir, which, name).unwrap()
}

/// The values lofty accepts for this file's primary tag, tried one at a time.
fn writable_values(dir: &Path, which: Fixture, name: &str) -> Vec<(TagField, &'static str)> {
    let ext = name.rsplit('.').next().unwrap();
    let probe_name = format!("probe.{ext}");
    let ok = VALUES
        .into_iter()
        .filter(|v| {
            // A fresh untagged copy for every try.
            let probe = fixture(dir, which, &probe_name);
            tag_with_lofty(&probe, &[*v], None).is_ok()
        })
        .collect();
    std::fs::remove_file(dir.join(&probe_name)).unwrap();
    ok
}

fn snapshot(path: &Path) -> (Vec<u8>, u64, std::time::SystemTime) {
    let meta = std::fs::metadata(path).unwrap();
    (
        std::fs::read(path).unwrap(),
        meta.len(),
        meta.modified().unwrap(),
    )
}

fn is_root() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x");
        std::fs::write(&p, b"x").unwrap();
        std::fs::metadata(&p).unwrap().uid() == 0
    }
    #[cfg(not(unix))]
    {
        false
    }
}

#[test]
fn untagged_files_read_with_the_stem_as_title_and_the_file_type() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name, format, file_type) in FORMATS {
        let path = fixture(dir.path(), which, name);
        let before = snapshot(&path);
        let read = read_tags(&path).unwrap();
        assert_eq!(snapshot(&path), before, "{name}: reading changed the file");
        assert_eq!(read.format, format, "{name}");
        assert_eq!(read.audio.rekordbox_file_type, Some(file_type), "{name}");
        assert_eq!(read.audio.file_size, before.1, "{name}");
        assert_eq!(read.audio.duration_sec, 1, "{name}");
        let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
        assert_eq!(read.fields.title, stem, "{name}");
        for field in TagField::ALL.into_iter().filter(|f| *f != TagField::Title) {
            assert_eq!(shown(&read.fields, field), None, "{name}: {field}");
        }
        assert_eq!(read.fields.bpm_x100, None, "{name}");
        assert!(read.artwork.is_none(), "{name}");
        assert_eq!(read.path, path.to_string_lossy(), "{name}");
    }
}

#[test]
fn every_field_reads_back_as_an_independent_writer_wrote_it() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name, _, _) in FORMATS {
        if which == Fixture::Wav {
            continue; // its own test: INFO and `id3 ` chunk split the fields
        }
        let values = writable_values(dir.path(), which, name);
        // Whatever the tag type, these must be writable: the test is not
        // allowed to pass by writing nothing.
        for core in [TagField::Title, TagField::Artist, TagField::Album] {
            assert!(values.iter().any(|(f, _)| *f == core), "{name}: {core}");
        }
        let path = fixture(dir.path(), which, name);
        tag_with_lofty(&path, &values, None).unwrap();
        let before = snapshot(&path);
        let read = read_tags(&path).unwrap();
        assert_eq!(snapshot(&path), before, "{name}: reading changed the file");
        for (field, value) in &values {
            if name.ends_with("m4a") && *field == TagField::Key {
                // lofty writes it; upstream reads no key from an MP4 tag.
                assert_eq!(read.fields.key, None, "{name}");
                continue;
            }
            assert_eq!(
                shown(&read.fields, *field).as_deref(),
                Some(*value),
                "{name}: {field}"
            );
        }
        assert_eq!(
            read.fields.bpm_x100,
            values
                .iter()
                .any(|(f, _)| *f == TagField::Bpm)
                .then_some(12750),
            "{name}"
        );
    }
}

#[test]
fn id3_formats_read_all_nineteen_fields() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in [
        (Fixture::Mp3, "a.mp3"),
        (Fixture::Aiff, "a.aiff"),
        (Fixture::Flac, "a.flac"),
    ] {
        let flac = name.ends_with("flac");
        let path = fixture(dir.path(), which, name);
        let values: Vec<_> = VALUES
            .into_iter()
            // lofty has no Vorbis mapping for it.
            .filter(|(f, _)| !(flac && *f == TagField::OriginalArtist))
            .collect();
        tag_with_lofty(&path, &values, None).unwrap();
        let read = read_tags(&path).unwrap();
        for (field, value) in &values {
            assert_eq!(
                shown(&read.fields, *field).as_deref(),
                Some(*value),
                "{name}: {field}"
            );
        }
        assert_eq!(read.fields.bpm_x100, Some(12750), "{name}");
    }
}

#[test]
fn a_wav_reads_riff_info_and_the_extended_fields_of_an_id3_chunk() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture(dir.path(), Fixture::Wav, "a.wav");
    // lofty's primary tag for a WAV is the `id3 ` chunk: every field goes there.
    let id3_values: Vec<_> = VALUES
        .into_iter()
        .filter(|(f, _)| *f != TagField::Bpm)
        .collect();
    tag_with_lofty(&path, &id3_values, None).unwrap();
    // RIFF INFO beside it, with different core values: those win.
    let mut info = Tag::new(TagType::RiffInfo);
    for (key, value) in [
        (lofty::tag::ItemKey::TrackTitle, "Info Title"),
        (lofty::tag::ItemKey::TrackArtist, "Info Artist"),
        (lofty::tag::ItemKey::AlbumTitle, "Info Album"),
        (lofty::tag::ItemKey::Genre, "Info Genre"),
        (lofty::tag::ItemKey::Comment, "Info comment"),
    ] {
        assert!(info.insert_text(key, value.into()));
    }
    info.save_to_path(&path, lofty::config::WriteOptions::default())
        .unwrap();
    let read = read_tags(&path).unwrap();
    assert_eq!(read.format, AudioFormat::Wav);
    assert_eq!(read.fields.title, "Info Title");
    assert_eq!(read.fields.artist.as_deref(), Some("Info Artist"));
    assert_eq!(read.fields.album.as_deref(), Some("Info Album"));
    assert_eq!(read.fields.genre.as_deref(), Some("Info Genre"));
    assert_eq!(read.fields.comment.as_deref(), Some("Info comment"));
    assert_eq!(read.fields.album_artist.as_deref(), Some("Album Artist"));
    assert_eq!(read.fields.composer.as_deref(), Some("Composer"));
    assert_eq!(read.fields.isrc.as_deref(), Some("USRC17607839"));
}

fn with_pictures(path: &Path, pictures: &[(PictureType, Vec<u8>)]) {
    let mut tagged = lofty::probe::Probe::open(path).unwrap().read().unwrap();
    let tag_type = tagged.primary_tag_type();
    let mut tag = tagged
        .remove(tag_type)
        .unwrap_or_else(|| Tag::new(tag_type));
    for (kind, data) in pictures {
        let mut pic = Picture::from_reader(&mut &data[..]).unwrap();
        pic.set_pic_type(*kind);
        tag.push_picture(pic);
    }
    tag.save_to_path(path, lofty::config::WriteOptions::default())
        .unwrap();
}

#[test]
fn artwork_prefers_the_front_cover_and_reports_its_type_size_and_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name) in [
        (Fixture::Mp3, "a.mp3"),
        (Fixture::Aiff, "a.aiff"),
        (Fixture::Flac, "a.flac"),
    ] {
        // A back cover (JPEG) first, then the front cover (PNG).
        let path = fixture(dir.path(), which, name);
        with_pictures(
            &path,
            &[
                (PictureType::CoverBack, tiny_jpeg()),
                (PictureType::CoverFront, tiny_png()),
            ],
        );
        let read = read_tags(&path).unwrap();
        let info = read.artwork.expect(name);
        assert_eq!(info.mime, "image/png", "{name}");
        assert_eq!(info.bytes, 67, "{name}");
        assert_eq!(info.fnv1a64.len(), 16, "{name}");
        let art = read_artwork(&path).unwrap().expect(name);
        assert_eq!(art.mime, "image/png", "{name}");
        assert_eq!(art.data, tiny_png(), "{name}: the exact bytes");

        // Only a back cover: that one.
        let only = fixture(dir.path(), which, &format!("back-{name}"));
        with_pictures(&only, &[(PictureType::CoverBack, tiny_jpeg())]);
        let read = read_tags(&only).unwrap();
        let info = read.artwork.expect(name);
        assert_eq!(info.mime, "image/jpeg", "{name}");
        assert_eq!(info.bytes, tiny_jpeg().len() as u64, "{name}");
        assert_eq!(read_artwork(&only).unwrap().unwrap().data, tiny_jpeg());

        // None: `None`, both ways.
        let bare = fixture(dir.path(), which, &format!("bare-{name}"));
        assert!(read_tags(&bare).unwrap().artwork.is_none(), "{name}");
        assert_eq!(read_artwork(&bare).unwrap(), None, "{name}");
    }
}

#[test]
fn failures_have_the_documented_kinds() {
    let dir = tempfile::tempdir().unwrap();
    let kind = |p: &Path| read_tags(p).unwrap_err().info().kind;

    assert_eq!(kind(&dir.path().join("missing.mp3")), ErrorKind::NotFound);
    assert_eq!(
        read_artwork(&dir.path().join("missing.mp3"))
            .unwrap_err()
            .info()
            .kind,
        ErrorKind::NotFound
    );

    let txt = dir.path().join("notes.txt");
    std::fs::write(&txt, "hello").unwrap();
    assert_eq!(kind(&txt), ErrorKind::Unsupported);

    let folder = dir.path().join("folder.mp3");
    std::fs::create_dir(&folder).unwrap();
    assert_eq!(kind(&folder), ErrorKind::Unsupported);

    let noise = dir.path().join("noise.mp3");
    let bytes: Vec<u8> = (0..4096_u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 | 0x01)
        .collect();
    std::fs::write(&noise, bytes).unwrap();
    assert_eq!(kind(&noise), ErrorKind::Unreadable);

    // Three outcomes in input order.
    let good = fixture(dir.path(), Fixture::Flac, "good.flac");
    let paths = vec![dir.path().join("missing.mp3"), good.clone(), txt.clone()];
    let out: Vec<_> = read_tags_files(&paths).collect();
    assert_eq!(out.len(), 3);
    match &out[0] {
        TagsOutcome::Failed(f) => assert_eq!(f.error.kind, ErrorKind::NotFound),
        TagsOutcome::Read(_) => panic!("first should fail"),
    }
    match &out[1] {
        TagsOutcome::Read(r) => assert_eq!(r.path, good.to_string_lossy()),
        TagsOutcome::Failed(f) => panic!("second should read: {f:?}"),
    }
    match &out[2] {
        TagsOutcome::Failed(f) => {
            assert_eq!(f.error.kind, ErrorKind::Unsupported);
            assert_eq!(f.path, txt.to_string_lossy());
        }
        TagsOutcome::Read(_) => panic!("third should fail"),
    }
}

#[test]
fn a_malformed_id3_frame_reads_with_that_field_empty() {
    use rbx_sdk::testing::id3_raw::{mp3_with_tag, Tag as RawTag};
    let dir = tempfile::tempdir().unwrap();
    // A v2.3 TYER of "826" is what upstream's relaxed retry exists for.
    let tag = RawTag::new(3)
        .text("TIT2", "Title")
        .text("TPE1", "Artist")
        .text("TYER", "826");
    let path = mp3_with_tag(dir.path(), "bad.mp3", &tag).unwrap();
    let read = read_tags(&path).unwrap();
    assert_eq!(read.fields.title, "Title");
    assert_eq!(read.fields.artist.as_deref(), Some("Artist"));
    assert_eq!(read.fields.year, None);
}

#[cfg(unix)]
/// `read_key` (no `write` needed): the key rekordbox writes, where it writes
/// it, read only; nothing for a format with no key tag.
#[test]
fn read_key_reads_the_key_tag_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for (which, name, _, _) in FORMATS {
        let path = fixture(dir.path(), which, name);
        let key = |path: &Path| match read_key(path) {
            KeyReadOutcome::Read(r) => r.key,
            KeyReadOutcome::Failed(f) => panic!("{name}: {f:?}"),
        };
        assert_eq!(key(&path), None, "{name}: untagged");
        let tagged = tag_with_lofty(&path, &[(TagField::Key, "Am")], None);
        let before = snapshot(&path);
        let found = key(&path);
        if matches!(which, Fixture::Mp3 | Fixture::Aiff | Fixture::Flac) {
            tagged.unwrap();
            assert_eq!(found.as_deref(), Some("Am"), "{name}");
        } else {
            // Whatever key lofty could put there, it is not one rekordbox
            // writes, and upstream's `read_key` does not read it.
            assert_eq!(found, None, "{name}: no key tag rekordbox writes");
        }
        assert_eq!(snapshot(&path), before, "{name}: unchanged");
    }
    let missing = dir.path().join("missing.mp3");
    let KeyReadOutcome::Failed(f) = read_key(&missing) else {
        panic!("a missing file reads");
    };
    assert_eq!(f.error.kind, ErrorKind::NotFound);
}

#[test]
fn writable_says_yes_with_the_tag_kind_for_mp3_aiff_and_flac() {
    use rbx_sdk::testing::id3_raw::{mp3_with_tag, Tag as RawTag};
    let dir = tempfile::tempdir().unwrap();
    for (which, name, tag) in [
        (Fixture::Mp3, "a.mp3", TagKind::Id3v24),
        (Fixture::Aiff, "a.aiff", TagKind::Id3v24),
        (Fixture::Flac, "a.flac", TagKind::Vorbis),
    ] {
        let path = fixture(dir.path(), which, name);
        assert_eq!(
            read_tags(&path).unwrap().writable,
            Writable::Yes { tag },
            "{name}"
        );
    }
    let v23 = mp3_with_tag(dir.path(), "v23.mp3", &RawTag::new(3).text("TIT2", "x")).unwrap();
    assert_eq!(
        read_tags(&v23).unwrap().writable,
        Writable::Yes {
            tag: TagKind::Id3v23
        }
    );
    let v24 = mp3_with_tag(dir.path(), "v24.mp3", &RawTag::new(4).text("TIT2", "x")).unwrap();
    assert_eq!(
        read_tags(&v24).unwrap().writable,
        Writable::Yes {
            tag: TagKind::Id3v24
        }
    );
}

#[cfg(unix)]
#[test]
fn writable_refuses_what_the_sdk_does_not_write() {
    let dir = tempfile::tempdir().unwrap();
    let no = |reason| Writable::No { reason };
    for (which, name) in [
        (Fixture::Wav, "a.wav"),
        (Fixture::M4aAac, "a.m4a"),
        (Fixture::M4aAlac, "b.m4a"),
    ] {
        let path = fixture(dir.path(), which, name);
        assert_eq!(
            read_tags(&path).unwrap().writable,
            no(RefusalReason::UnsupportedFormat),
            "{name}"
        );
    }
    // ID3v2.2: a header with the right bytes and a version byte of 2.
    let mut bytes = b"ID3\x02\x00\x00\x00\x00\x00\x00".to_vec();
    bytes.extend_from_slice(rbx_sdk::testing::audio_fixture_bytes(Fixture::Mp3));
    let v22 = dir.path().join("v22.mp3");
    std::fs::write(&v22, bytes).unwrap();
    assert_eq!(
        read_tags(&v22).unwrap().writable,
        no(RefusalReason::UnsupportedFormat)
    );
}

#[cfg(unix)]
#[test]
fn writable_refuses_a_read_only_file() {
    use std::os::unix::fs::PermissionsExt;
    if is_root() {
        eprintln!("skipped: root opens a 0444 file for writing");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = fixture(dir.path(), Fixture::Mp3, "ro.mp3");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert_eq!(
        read_tags(&path).unwrap().writable,
        Writable::No {
            reason: RefusalReason::ReadOnly
        }
    );
    // A read-only folder, too.
    let sub = dir.path().join("ro-folder");
    std::fs::create_dir(&sub).unwrap();
    let inner = fixture(&sub, Fixture::Mp3, "in.mp3");
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).unwrap();
    let writable = read_tags(&inner).unwrap().writable;
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        writable,
        Writable::No {
            reason: RefusalReason::ReadOnly
        }
    );
}

#[cfg(unix)]
#[test]
fn writable_refuses_a_hard_link() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture(dir.path(), Fixture::Flac, "a.flac");
    assert!(matches!(
        read_tags(&path).unwrap().writable,
        Writable::Yes { .. }
    ));
    std::fs::hard_link(&path, dir.path().join("b.flac")).unwrap();
    for name in ["a.flac", "b.flac"] {
        assert_eq!(
            read_tags(&dir.path().join(name)).unwrap().writable,
            Writable::No {
                reason: RefusalReason::HardLinks
            },
            "{name}"
        );
    }
}
