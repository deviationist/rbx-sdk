//! The raw `ID3v2` frame walk: the frames of a tag exactly as stored, with no
//! interpretation beyond undoing unsynchronisation. The probe's fidelity diff
//! uses it, and the tag writer (slice S2) reuses it to prove that frames it
//! did not touch are byte-identical after a rewrite.
//!
//! Nothing here writes. [`walk_id3v2`] takes the tag's bytes (header
//! included); [`locate_mp3`] and [`locate_aiff`] find those bytes in a file.

use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// One frame as stored.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFrame {
    /// Four characters (three in `ID3v2.2`).
    pub id: String,
    /// The two frame flag bytes as one big-endian value (0 in `ID3v2.2`).
    pub flags: u16,
    /// The frame's content with unsynchronisation undone and a data length
    /// indicator (`ID3v2.4`) removed.
    pub payload: Vec<u8>,
    /// The frame was stored unsynchronised: its own flag (`ID3v2.4`) or the
    /// tag's (header bit 7). Whether the flag is set, not whether it changed
    /// a byte.
    pub unsync_flagged: bool,
    /// Unsynchronisation inserted at least one byte into this frame's bytes.
    pub unsync_inserted: bool,
}

/// A tag's frames as stored, in order.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawTag {
    /// The minor version from the header: 2, 3 or 4 (`ID3v2.<n>`).
    pub version: u8,
    /// The header flag byte.
    pub header_flags: u8,
    /// Frames with an id; padding and anything after it is not a frame.
    pub frames: Vec<RawFrame>,
    /// Bytes after the last frame (padding), within the tag's size.
    pub padding: usize,
}

impl RawTag {
    /// Header bit 7: the tag (or, in `ID3v2.4`, every frame) is unsynchronised.
    #[must_use]
    pub fn unsynchronised(&self) -> bool {
        self.header_flags & 0x80 != 0
    }

    /// Header bit 6: an extended header follows the header (`ID3v2.3`/`.4`;
    /// bit 6 means compression in `ID3v2.2`).
    #[must_use]
    pub fn has_extended_header(&self) -> bool {
        self.header_flags & 0x40 != 0
    }
}

/// Why a walk did not come out clean.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalkError(pub String);

impl fmt::Display for WalkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for WalkError {}

fn bad<T>(what: &str) -> Result<T, WalkError> {
    Err(WalkError(format!("ID3v2: {what}")))
}

/// A syncsafe integer: seven bits per byte.
#[doc(hidden)]
#[must_use]
pub fn syncsafe(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .fold(0usize, |acc, b| (acc << 7) | usize::from(b & 0x7f))
}

fn big_endian(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .fold(0usize, |acc, b| (acc << 8) | usize::from(*b))
}

/// Undoes unsynchronisation (`FF 00` stands for `FF`). Returns the bytes and,
/// for each removed zero, the index in the result of the byte after it.
fn undo_unsync(bytes: &[u8]) -> (Vec<u8>, Vec<usize>) {
    let mut out = Vec::with_capacity(bytes.len());
    let mut removed = Vec::new();
    let mut previous = 0u8;
    for &b in bytes {
        if previous == 0xFF && b == 0 {
            removed.push(out.len());
            previous = 0; // `FF 00 00` keeps one zero
            continue;
        }
        out.push(b);
        previous = b;
    }
    (out, removed)
}

/// Walks a raw `ID3v2` tag (header included).
///
/// # Errors
///
/// A [`WalkError`] when the tag is not one: a short or wrong header, a frame
/// id that is not an id, a frame running past the end of the tag.
#[doc(hidden)]
pub fn walk_id3v2(tag: &[u8]) -> Result<RawTag, WalkError> {
    let Some(header) = tag.get(..10) else {
        return bad("short header");
    };
    if &header[..3] != b"ID3" {
        return bad("no ID3 header");
    }
    let version = header[3];
    if !(2..=4).contains(&version) {
        return bad("an unknown version");
    }
    let flags = header[5];
    let size = syncsafe(&header[6..10]);
    let stored = tag.get(10..).unwrap_or_default();
    let stored = stored.get(..size.min(stored.len())).unwrap_or_default();

    // Whole-tag unsynchronisation (v2.2/v2.3): frame headers are unsynchronised
    // too, so it is undone before the walk. In v2.4 it is per frame.
    let (body, removed) = if version < 4 && flags & 0x80 != 0 {
        undo_unsync(stored)
    } else {
        (stored.to_vec(), Vec::new())
    };

    let mut at = 0usize;
    if flags & 0x40 != 0 {
        match version {
            3 => at = 4 + big_endian(body.get(..4).unwrap_or_default()),
            4 => {
                let Some(four) = body.get(..4) else {
                    return bad("short extended header");
                };
                at = syncsafe(four);
            }
            _ => return bad("a compressed ID3v2.2 tag"),
        }
    }

    let (id_len, header_len) = if version == 2 { (3, 6) } else { (4, 10) };
    let mut frames = Vec::new();
    while at + header_len <= body.len() {
        let head = &body[at..at + header_len];
        if head[0] == 0 {
            break; // padding
        }
        let id = &head[..id_len];
        if !id
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            return bad("a frame id that is not one");
        }
        let size_bytes = &head[id_len..id_len + if version == 2 { 3 } else { 4 }];
        let frame_size = match version {
            4 => syncsafe(size_bytes),
            _ => big_endian(size_bytes),
        };
        let flags16 = if version == 2 {
            0
        } else {
            u16::from_be_bytes([head[8], head[9]])
        };
        let start = at + header_len;
        if start + frame_size > body.len() {
            return bad("a frame runs past the end of the tag");
        }
        let mut payload = body[start..start + frame_size].to_vec();

        let mut unsync_flagged = version < 4 && flags & 0x80 != 0;
        let mut unsync_inserted = removed.iter().any(|&p| p > at && p <= start + frame_size);
        if version == 4 {
            let frame_unsync = flags16 & 0x0002 != 0 || flags & 0x80 != 0;
            if frame_unsync {
                let (decoded, gone) = undo_unsync(&payload);
                unsync_inserted = !gone.is_empty();
                payload = decoded;
                unsync_flagged = true;
            }
            // A data length indicator (flag 0x0001) precedes the content.
            if flags16 & 0x0001 != 0 {
                payload = payload.get(4..).unwrap_or_default().to_vec();
            }
        }
        frames.push(RawFrame {
            id: String::from_utf8_lossy(id).into_owned(),
            flags: flags16,
            payload,
            unsync_flagged,
            unsync_inserted,
        });
        at = start + frame_size;
    }
    let padding = body.len().saturating_sub(at);
    Ok(RawTag {
        version,
        header_flags: flags,
        frames,
        padding,
    })
}

/// The `ID3v2` tag at the start of an MP3, header included. `Ok(None)` when
/// the file does not start with one.
///
/// # Errors
///
/// An I/O error reading the file (opened read-only by the caller).
#[doc(hidden)]
pub fn locate_mp3(file: &mut File) -> std::io::Result<Option<Vec<u8>>> {
    file.seek(SeekFrom::Start(0))?;
    let mut head = [0u8; 10];
    if file.read_exact(&mut head).is_err() || !head.starts_with(b"ID3") {
        return Ok(None);
    }
    let size = syncsafe(&head[6..10]);
    let mut tag = head.to_vec();
    file.take(size as u64).read_to_end(&mut tag)?;
    Ok(Some(tag))
}

/// The `ID3 ` (or `id3 `) chunk of an AIFF. `Ok(None)` when it has none.
///
/// # Errors
///
/// An I/O error reading the file.
#[doc(hidden)]
pub fn locate_aiff(file: &mut File) -> std::io::Result<Option<Vec<u8>>> {
    let len = file.metadata()?.len();
    let mut at = 12u64;
    while at + 8 <= len {
        file.seek(SeekFrom::Start(at))?;
        let mut header = [0u8; 8];
        file.read_exact(&mut header)?;
        let size = u64::from(u32::from_be_bytes([
            header[4], header[5], header[6], header[7],
        ]));
        if header[..4].eq_ignore_ascii_case(b"ID3 ") {
            let mut tag = Vec::new();
            file.take(size).read_to_end(&mut tag)?;
            return Ok(Some(tag));
        }
        at += 8 + size + (size & 1);
    }
    Ok(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::testing::id3_raw::Tag;

    #[test]
    fn a_clean_v24_tag_walks_to_its_frames() {
        let bytes = Tag::new(4)
            .text("TIT2", "a")
            .text("TPE1", "b")
            .padding(8)
            .to_bytes();
        let tag = walk_id3v2(&bytes).unwrap();
        assert_eq!(tag.version, 4);
        let ids: Vec<_> = tag.frames.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["TIT2", "TPE1"]);
        assert_eq!(tag.padding, 8);
        assert_eq!(tag.frames[0].payload, [3, b'a']);
    }

    #[test]
    fn whole_tag_unsynchronisation_is_undone_and_noted() {
        // Sizes are those before unsynchronisation: TXXX is 4 bytes
        // (00 FF E0 78) but goes on the wire as 00 FF 00 E0 78.
        let mut bytes = b"ID3\x03\x00\x80\x00\x00\x00\x1b".to_vec();
        bytes.extend_from_slice(b"TXXX\x00\x00\x00\x04\x00\x00\x00\xFF\x00\xE0x");
        bytes.extend_from_slice(b"TIT2\x00\x00\x00\x02\x00\x00\x00a");
        let tag = walk_id3v2(&bytes).unwrap();
        assert_eq!(tag.frames[0].payload, [0, 0xFF, 0xE0, b'x']);
        assert!(tag.frames[0].unsync_flagged && tag.frames[0].unsync_inserted);
        assert!(tag.frames[1].unsync_flagged && !tag.frames[1].unsync_inserted);
    }

    #[test]
    fn a_frame_past_the_end_is_an_error() {
        let mut bytes = Tag::new(4).text("TIT2", "abcd").to_bytes();
        bytes.truncate(bytes.len() - 3);
        assert!(walk_id3v2(&bytes).is_err());
        assert!(walk_id3v2(b"ID3").is_err());
        assert!(walk_id3v2(b"XYZ\x04\x00\x00\x00\x00\x00\x00").is_err());
    }

    #[test]
    fn v22_frames_have_three_byte_ids() {
        let mut bytes = b"ID3\x02\x00\x00".to_vec();
        let body: Vec<u8> = [b"TT2".as_slice(), &[0, 0, 3], &[0, b'h', b'i']].concat();
        bytes.extend_from_slice(&[0, 0, 0, u8::try_from(body.len()).unwrap()]);
        bytes.extend_from_slice(&body);
        let tag = walk_id3v2(&bytes).unwrap();
        assert_eq!(tag.version, 2);
        assert_eq!(tag.frames[0].id, "TT2");
        assert_eq!(tag.frames[0].payload, [0, b'h', b'i']);
    }

    #[test]
    fn an_extended_header_is_skipped() {
        // v2.3 extended header: size 6 (excluding itself), flags, padding size
        let mut body = vec![0, 0, 0, 6, 0, 0, 0, 0, 0, 0];
        body.extend_from_slice(b"TIT2\x00\x00\x00\x02\x00\x00\x00a");
        let mut bytes = b"ID3\x03\x00\x40".to_vec();
        bytes.extend_from_slice(&[0, 0, 0, u8::try_from(body.len()).unwrap()]);
        bytes.extend_from_slice(&body);
        let tag = walk_id3v2(&bytes).unwrap();
        assert!(tag.has_extended_header());
        assert_eq!(tag.frames.len(), 1);
        assert_eq!(tag.frames[0].id, "TIT2");
    }
}
