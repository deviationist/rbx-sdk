//! A raw `ID3v2` builder: the exact byte patterns real files have (frame ids,
//! frame flags and payload bytes as given, header flags, padding), put in
//! front of a fixture's audio or into an AIFF `ID3 ` chunk. Nothing here
//! parses or fixes up what it is given, so a test can make a tag that is
//! deliberately odd.

use std::io;
use std::path::{Path, PathBuf};

use super::{audio_fixture_bytes, Fixture};

/// One frame as it goes on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub id: [u8; 4],
    /// The two frame flag bytes, as one big-endian value.
    pub flags: u16,
    pub payload: Vec<u8>,
}

/// An ID3v2.3 or v2.4 tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// 3 or 4.
    pub version: u8,
    /// The header flag byte, as given.
    pub header_flags: u8,
    pub frames: Vec<Frame>,
    /// Zero bytes after the last frame, inside the tag's size.
    pub padding: usize,
}

fn syncsafe(n: usize) -> [u8; 4] {
    [
        ((n >> 21) & 0x7f) as u8,
        ((n >> 14) & 0x7f) as u8,
        ((n >> 7) & 0x7f) as u8,
        (n & 0x7f) as u8,
    ]
}

impl Tag {
    /// An empty tag of `version` (3 or 4).
    #[must_use]
    pub fn new(version: u8) -> Self {
        Self {
            version,
            header_flags: 0,
            frames: Vec::new(),
            padding: 0,
        }
    }

    /// Sets the header flag byte.
    #[must_use]
    pub fn header_flags(mut self, flags: u8) -> Self {
        self.header_flags = flags;
        self
    }

    /// Adds a frame with these exact bytes. `id` must be four ASCII bytes.
    #[must_use]
    pub fn frame(mut self, id: &str, flags: u16, payload: &[u8]) -> Self {
        let mut bytes = [b' '; 4];
        for (slot, b) in bytes.iter_mut().zip(id.bytes()) {
            *slot = b;
        }
        self.frames.push(Frame {
            id: bytes,
            flags,
            payload: payload.to_vec(),
        });
        self
    }

    /// Adds a text frame in the encoding the version favours: UTF-8 (encoding
    /// byte 3) in v2.4, ISO-8859-1 (byte 0) in v2.3. Use [`Self::frame`] for
    /// anything else.
    #[must_use]
    pub fn text(self, id: &str, text: &str) -> Self {
        let mut payload = vec![if self.version == 4 { 3 } else { 0 }];
        payload.extend_from_slice(text.as_bytes());
        self.frame(id, 0, &payload)
    }

    /// Adds a text frame in UTF-16 with a byte-order mark (encoding byte 1).
    #[must_use]
    pub fn text_utf16(self, id: &str, text: &str) -> Self {
        let mut payload = vec![1, 0xFF, 0xFE];
        for unit in text.encode_utf16() {
            payload.extend_from_slice(&unit.to_le_bytes());
        }
        self.frame(id, 0, &payload)
    }

    /// Sets how many zero bytes follow the last frame.
    #[must_use]
    pub fn padding(mut self, bytes: usize) -> Self {
        self.padding = bytes;
        self
    }

    /// The tag's bytes: the 10-byte header (sizes syncsafe, as the standard
    /// says), the frames, the padding.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut body = Vec::new();
        for frame in &self.frames {
            body.extend_from_slice(&frame.id);
            if self.version == 4 {
                body.extend_from_slice(&syncsafe(frame.payload.len()));
            } else {
                body.extend_from_slice(&(frame.payload.len() as u32).to_be_bytes());
            }
            body.extend_from_slice(&frame.flags.to_be_bytes());
            body.extend_from_slice(&frame.payload);
        }
        body.extend(std::iter::repeat_n(0u8, self.padding));
        let mut out = Vec::with_capacity(10 + body.len());
        out.extend_from_slice(b"ID3");
        out.push(self.version);
        out.push(0);
        out.push(self.header_flags);
        out.extend_from_slice(&syncsafe(body.len()));
        out.extend_from_slice(&body);
        out
    }

    /// `audio` with this tag in front: an MP3 with an `ID3v2` tag.
    #[must_use]
    pub fn in_front_of(&self, audio: &[u8]) -> Vec<u8> {
        let mut out = self.to_bytes();
        out.extend_from_slice(audio);
        out
    }

    /// `aiff` with this tag appended as an `ID3 ` chunk (padded to an even
    /// length) and the FORM size updated.
    #[must_use]
    pub fn in_aiff(&self, aiff: &[u8]) -> Vec<u8> {
        let tag = self.to_bytes();
        let mut out = aiff.to_vec();
        out.extend_from_slice(b"ID3 ");
        out.extend_from_slice(&(tag.len() as u32).to_be_bytes());
        out.extend_from_slice(&tag);
        if tag.len() % 2 == 1 {
            out.push(0);
        }
        let form = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&form.to_be_bytes());
        out
    }
}

/// Writes the MP3 fixture with `tag` in front to `dir/name`.
pub fn mp3_with_tag(dir: &Path, name: &str, tag: &Tag) -> io::Result<PathBuf> {
    let path = dir.join(name);
    std::fs::write(&path, tag.in_front_of(audio_fixture_bytes(Fixture::Mp3)))?;
    Ok(path)
}

/// Writes the AIFF fixture with `tag` as an `ID3 ` chunk to `dir/name`.
pub fn aiff_with_tag(dir: &Path, name: &str, tag: &Tag) -> io::Result<PathBuf> {
    let path = dir.join(name);
    std::fs::write(&path, tag.in_aiff(audio_fixture_bytes(Fixture::Aiff)))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncsafe_sizes_round_trip() {
        assert_eq!(syncsafe(0), [0, 0, 0, 0]);
        assert_eq!(syncsafe(127), [0, 0, 0, 127]);
        assert_eq!(syncsafe(128), [0, 0, 1, 0]);
        assert_eq!(syncsafe(0x0FFF_FFFF), [127, 127, 127, 127]);
    }

    #[test]
    fn header_and_frame_layout_follow_the_version() {
        let v24 = Tag::new(4).text("TIT2", "abc").padding(2).to_bytes();
        assert_eq!(&v24[..6], b"ID3\x04\x00\x00");
        // frame: id, syncsafe size 4, flags, payload; then 2 bytes of padding
        assert_eq!(&v24[10..14], b"TIT2");
        assert_eq!(&v24[14..18], &[0, 0, 0, 4]);
        assert_eq!(&v24[20..24], &[3, b'a', b'b', b'c']);
        assert_eq!(&v24[24..], &[0, 0]);
        assert_eq!(&v24[6..10], &syncsafe(10 + 4 + 2));
        let v23 = Tag::new(3)
            .header_flags(0x40)
            .frame("TXXX", 0x0020, &[0, b'x'])
            .to_bytes();
        assert_eq!(&v23[..6], b"ID3\x03\x00\x40");
        assert_eq!(&v23[14..18], &[0, 0, 0, 2]);
        assert_eq!(&v23[18..20], &[0x00, 0x20]);
    }

    #[test]
    fn a_clean_tag_parses_with_lofty() {
        use lofty::prelude::*;
        use lofty::tag::ItemKey;
        let tag = Tag::new(4)
            .text("TIT2", "Raw title")
            .text("TPE1", "Raw artist")
            .padding(64);
        let dir = tempfile::tempdir().unwrap();
        let path = mp3_with_tag(dir.path(), "a.mp3", &tag).unwrap();
        let tagged = lofty::probe::Probe::open(&path).unwrap().read().unwrap();
        let id3 = tagged.primary_tag().unwrap();
        assert_eq!(id3.get_string(&ItemKey::TrackTitle), Some("Raw title"));
        assert_eq!(id3.get_string(&ItemKey::TrackArtist), Some("Raw artist"));
        // and upstream's reader agrees
        let read = rbl_db::import::read_tags(&path).unwrap();
        assert_eq!(read.title, "Raw title");
        assert_eq!(read.artist, "Raw artist");
    }

    #[test]
    fn an_aiff_chunk_parses_with_lofty_and_the_form_size_is_updated() {
        use lofty::prelude::*;
        use lofty::tag::ItemKey;
        let tag = Tag::new(3).text("TIT2", "odd").text_utf16("TPE1", "Artist");
        let dir = tempfile::tempdir().unwrap();
        let path = aiff_with_tag(dir.path(), "a.aiff", &tag).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let form = u32::from_be_bytes(bytes[4..8].try_into().unwrap()) as usize;
        assert_eq!(form, bytes.len() - 8);
        assert_eq!(bytes.len() % 2, 0);
        let tagged = lofty::probe::Probe::open(&path).unwrap().read().unwrap();
        let id3 = tagged.primary_tag().unwrap();
        assert_eq!(id3.get_string(&ItemKey::TrackTitle), Some("odd"));
        assert_eq!(id3.get_string(&ItemKey::TrackArtist), Some("Artist"));
    }
}
