//! Upstream's `TrackTags` to the SDK's types. The only place that names it.

use std::path::Path;

use rbl_db::import::TrackTags;

use super::model::{TagAudio, TagFields};

/// An empty string is no value.
fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

/// Zero is no value for a year, a track number or a disc number.
fn non_zero(n: u16) -> Option<u16> {
    (n != 0).then_some(n)
}

/// The fields rekordbox import read.
pub(crate) fn fields(tags: &TrackTags) -> TagFields {
    TagFields {
        title: tags.title.clone(),
        artist: non_empty(&tags.artist),
        album: non_empty(&tags.album),
        album_artist: non_empty(&tags.album_artist),
        original_artist: non_empty(&tags.original_artist),
        composer: non_empty(&tags.composer),
        remixer: non_empty(&tags.remixer),
        lyricist: non_empty(&tags.lyricist),
        subtitle: non_empty(&tags.subtitle),
        isrc: non_empty(&tags.isrc),
        genre: non_empty(&tags.genre),
        label: non_empty(&tags.label),
        comment: non_empty(&tags.comment),
        year: non_zero(tags.year),
        release_date: tags.release_date.as_deref().and_then(non_empty),
        track_number: non_zero(tags.track_no),
        disc_number: non_zero(tags.disc_no),
        bpm: tags.bpm_x100.map(|x100| f64::from(x100) / 100.0),
        bpm_x100: tags.bpm_x100,
        key: non_empty(&tags.key),
    }
}

/// The audio properties. `path` supplies the file type upstream names by
/// extension when the tag reader confirmed none (`mp4_file_type`).
pub(crate) fn audio(tags: &TrackTags, path: &Path) -> TagAudio {
    let file_type = tags
        .mp4_file_type
        .or_else(|| rbl_db::import::file_type(path))
        .and_then(|t| u8::try_from(t).ok());
    TagAudio {
        duration_sec: tags.duration_sec,
        bitrate_kbps: tags.bitrate,
        sample_rate: tags.sample_rate,
        bit_depth: tags.bit_depth,
        file_size: tags.file_size,
        rekordbox_file_type: file_type,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> TrackTags {
        TrackTags {
            mp4_file_type: None,
            title: "T".into(),
            artist: "A".into(),
            album: "Al".into(),
            album_artist: "AA".into(),
            original_artist: "OA".into(),
            composer: "C".into(),
            remixer: "R".into(),
            lyricist: "L".into(),
            subtitle: "S".into(),
            isrc: "I".into(),
            genre: "G".into(),
            label: "La".into(),
            comment: "Co".into(),
            duration_sec: 61,
            bitrate: 320,
            sample_rate: 44100,
            year: 1999,
            release_date: Some("1999-05-04".into()),
            track_no: 3,
            disc_no: 2,
            bpm_x100: Some(12750),
            file_size: 1234,
            bit_depth: 16,
            key: "8A".into(),
        }
    }

    #[test]
    fn every_field_comes_through() {
        let f = fields(&full());
        assert_eq!(f.title, "T");
        assert_eq!(f.artist.as_deref(), Some("A"));
        assert_eq!(f.album.as_deref(), Some("Al"));
        assert_eq!(f.album_artist.as_deref(), Some("AA"));
        assert_eq!(f.original_artist.as_deref(), Some("OA"));
        assert_eq!(f.composer.as_deref(), Some("C"));
        assert_eq!(f.remixer.as_deref(), Some("R"));
        assert_eq!(f.lyricist.as_deref(), Some("L"));
        assert_eq!(f.subtitle.as_deref(), Some("S"));
        assert_eq!(f.isrc.as_deref(), Some("I"));
        assert_eq!(f.genre.as_deref(), Some("G"));
        assert_eq!(f.label.as_deref(), Some("La"));
        assert_eq!(f.comment.as_deref(), Some("Co"));
        assert_eq!(f.year, Some(1999));
        assert_eq!(f.release_date.as_deref(), Some("1999-05-04"));
        assert_eq!(f.track_number, Some(3));
        assert_eq!(f.disc_number, Some(2));
        assert_eq!(f.bpm_x100, Some(12750));
        assert!((f.bpm.unwrap() - 127.5).abs() < 1e-9);
        assert_eq!(f.key.as_deref(), Some("8A"));
    }

    #[test]
    fn empty_and_zero_are_none() {
        let tags = TrackTags {
            title: "stem".into(),
            ..TrackTags::default()
        };
        let f = fields(&tags);
        assert_eq!(f.title, "stem");
        assert_eq!(f.artist, None);
        assert_eq!(f.genre, None);
        assert_eq!(f.year, None);
        assert_eq!(f.release_date, None);
        assert_eq!(f.track_number, None);
        assert_eq!(f.disc_number, None);
        assert_eq!(f.bpm, None);
        assert_eq!(f.bpm_x100, None);
        assert_eq!(f.key, None);
        let empty_date = TrackTags {
            release_date: Some(String::new()),
            ..TrackTags::default()
        };
        assert_eq!(fields(&empty_date).release_date, None);
    }

    #[test]
    fn audio_properties_and_file_type() {
        let a = audio(&full(), Path::new("/x/a.mp3"));
        assert_eq!(a.duration_sec, 61);
        assert_eq!(a.bitrate_kbps, 320);
        assert_eq!(a.sample_rate, 44100);
        assert_eq!(a.bit_depth, 16);
        assert_eq!(a.file_size, 1234);
        assert_eq!(a.rekordbox_file_type, Some(1));
        // A confirmed MP4 codec beats the extension.
        let alac = TrackTags {
            mp4_file_type: Some(6),
            ..full()
        };
        assert_eq!(
            audio(&alac, Path::new("a.m4a")).rekordbox_file_type,
            Some(6)
        );
        assert_eq!(
            audio(&full(), Path::new("a.m4a")).rekordbox_file_type,
            Some(4)
        );
        assert_eq!(
            audio(&full(), Path::new("a.aiff")).rekordbox_file_type,
            Some(12)
        );
        assert_eq!(
            audio(&full(), Path::new("a.wav")).rekordbox_file_type,
            Some(11)
        );
        assert_eq!(
            audio(&full(), Path::new("a.flac")).rekordbox_file_type,
            Some(5)
        );
        assert_eq!(audio(&full(), Path::new("a.xyz")).rekordbox_file_type, None);
    }
}
