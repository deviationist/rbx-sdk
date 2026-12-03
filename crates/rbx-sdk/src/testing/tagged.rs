//! Tagged fixtures, written through lofty's generic `Tag` API, **independently
//! of the SDK's writer**: a test never trusts the writer to build its input.

use std::path::Path;

use lofty::config::WriteOptions;
use lofty::error::LoftyError;
use lofty::file::TaggedFileExt;
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagExt};

use crate::tags::TagField;

/// The lofty key a field is written under. The names are lofty's own, so a
/// value lands where upstream's reader looks for it.
fn item_key(field: TagField) -> ItemKey {
    match field {
        TagField::Title => ItemKey::TrackTitle,
        TagField::Artist => ItemKey::TrackArtist,
        TagField::Album => ItemKey::AlbumTitle,
        TagField::AlbumArtist => ItemKey::AlbumArtist,
        TagField::OriginalArtist => ItemKey::OriginalArtist,
        TagField::Composer => ItemKey::Composer,
        TagField::Remixer => ItemKey::Remixer,
        TagField::Lyricist => ItemKey::Lyricist,
        TagField::Subtitle => ItemKey::TrackSubtitle,
        TagField::Isrc => ItemKey::Isrc,
        TagField::Genre => ItemKey::Genre,
        TagField::Label => ItemKey::Label,
        TagField::Comment => ItemKey::Comment,
        TagField::Year => ItemKey::RecordingDate,
        TagField::ReleaseDate => ItemKey::ReleaseDate,
        TagField::TrackNumber => ItemKey::TrackNumber,
        TagField::DiscNumber => ItemKey::DiscNumber,
        TagField::Bpm => ItemKey::Bpm,
        TagField::Key => ItemKey::InitialKey,
    }
}

fn other(message: &str) -> LoftyError {
    LoftyError::from(std::io::Error::other(message.to_string()))
}

/// Writes `fields` (and a front-cover `picture`) into the audio file at
/// `path` with lofty's generic tag API, in the file's own primary tag type
/// (ID3v2.4 for an MP3 or AIFF, Vorbis comments for a FLAC).
pub fn tag_with_lofty(
    path: &Path,
    fields: &[(TagField, &str)],
    picture: Option<&[u8]>,
) -> lofty::error::Result<()> {
    let mut tagged = Probe::open(path)?.read()?;
    let tag_type = tagged.primary_tag_type();
    let mut tag = tagged
        .remove(tag_type)
        .unwrap_or_else(|| Tag::new(tag_type));
    for (field, value) in fields {
        let text = (*value).to_string();
        let written = tag.insert_text(item_key(*field), text.clone())
            // ID3v2 has no float BPM item; its TBPM is lofty's integer one.
            || (*field == TagField::Bpm && tag.insert_text(ItemKey::IntegerBpm, text));
        if !written {
            return Err(other(&format!(
                "{field} cannot be written to a {tag_type:?} tag"
            )));
        }
    }
    if let Some(data) = picture {
        let mut pic = Picture::from_reader(&mut &data[..])?;
        pic.set_pic_type(PictureType::CoverFront);
        tag.push_picture(pic);
    }
    tag.save_to_path(path, WriteOptions::default())
}

/// A 1x1 PNG, 67 bytes.
#[must_use]
pub fn tiny_png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ]
}

/// A JPEG with valid markers only (SOI, a JFIF APP0, EOI): enough for a
/// reader that sniffs the type, not an image a decoder can show.
#[must_use]
pub fn tiny_jpeg() -> Vec<u8> {
    vec![
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0x4A, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x00, 0x00,
        0x01, 0x00, 0x01, 0x00, 0x00, 0xFF, 0xD9,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{audio_fixture, Fixture};

    #[test]
    fn the_pictures_are_what_they_say() {
        let png = tiny_png();
        assert_eq!(png.len(), 67);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[png.len() - 8..], b"IEND\xAEB`\x82");
        let jpeg = tiny_jpeg();
        assert_eq!(&jpeg[..3], &[0xFF, 0xD8, 0xFF]);
        assert_eq!(&jpeg[jpeg.len() - 2..], &[0xFF, 0xD9]);
    }

    #[test]
    fn lofty_tags_land_where_upstream_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        for (fixture, name) in [
            (Fixture::Mp3, "a.mp3"),
            (Fixture::Aiff, "a.aiff"),
            (Fixture::Flac, "a.flac"),
        ] {
            let flac = name.ends_with("flac");
            let path = audio_fixture(dir.path(), fixture, name).unwrap();
            // Every writable field; FLAC has no `original_artist`.
            let values: Vec<(TagField, &str)> = vec![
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
            ]
            .into_iter()
            .filter(|(f, _)| !(flac && *f == TagField::OriginalArtist))
            .collect();
            tag_with_lofty(&path, &values, Some(&tiny_png())).unwrap();
            let t = rbl_db::import::read_tags(&path).unwrap();
            assert_eq!(t.title, "Tone", "{name}");
            assert_eq!(t.artist, "Artist", "{name}");
            assert_eq!(t.album, "Album", "{name}");
            assert_eq!(t.album_artist, "Album Artist", "{name}");
            if !flac {
                assert_eq!(t.original_artist, "Original Artist", "{name}");
            }
            assert_eq!(t.composer, "Composer", "{name}");
            assert_eq!(t.remixer, "Remixer", "{name}");
            assert_eq!(t.lyricist, "Lyricist", "{name}");
            assert_eq!(t.subtitle, "Subtitle", "{name}");
            assert_eq!(t.isrc, "USRC17607839", "{name}");
            assert_eq!(t.genre, "House", "{name}");
            assert_eq!(t.label, "Label", "{name}");
            assert_eq!(t.comment, "A comment", "{name}");
            assert_eq!(t.year, 1999, "{name}");
            assert_eq!(t.release_date.as_deref(), Some("1999-05-04"), "{name}");
            assert_eq!(t.track_no, 3, "{name}");
            assert_eq!(t.disc_no, 2, "{name}");
            assert_eq!(t.bpm_x100, Some(12750), "{name}");
            assert_eq!(t.key, "Am", "{name}");
            let art = rbl_db::import::read_artwork(&path).unwrap();
            assert_eq!(art, Some(tiny_png()), "{name}");
        }
    }

    #[test]
    fn flac_original_artist_is_refused_by_lofty() {
        let dir = tempfile::tempdir().unwrap();
        let path = audio_fixture(dir.path(), Fixture::Flac, "a.flac").unwrap();
        assert!(tag_with_lofty(&path, &[(TagField::OriginalArtist, "x")], None).is_err());
    }
}
