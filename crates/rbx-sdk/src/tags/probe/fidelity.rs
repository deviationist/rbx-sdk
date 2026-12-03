//! Fidelity of a tag rewrite at the same version: parse a tag strictly, dump
//! it again with lofty with no padding, walk both raw tags and diff them frame
//! by frame (padding ignored). Each frame that differs gets one [`Cause`].
//!
//! [`compare`] is pure (two raw tags in, a verdict out); [`dump_same_version`]
//! is the only part that touches lofty's writer, and it writes into memory.

use std::fmt;

use lofty::config::WriteOptions;
use lofty::id3::v2::Id3v2Tag;
use lofty::tag::TagExt;
use serde::{Deserialize, Serialize};

use super::raw::{RawFrame, RawTag};

/// Why one frame differs after a same-version rewrite.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The text differs only by a trailing NUL.
    MissingTerminator,
    /// The same text in another UTF-16 byte order or with another BOM.
    Utf16BomEndianness,
    /// The original is unsynchronised (whole tag or this frame) and the
    /// rewrite is not.
    Unsynchronisation,
    /// The `ID3v2.3` writer leaves the frame out.
    V23WriterDropped,
    /// The `ID3v2.3` writer changes the frame (or writes it as other frames).
    V23WriterRewritten,
    /// The same content under other frame flags.
    FrameFlags,
    /// Anything else; the first differing byte offset is in the entry.
    Other,
}

impl Cause {
    /// The cause's name as it appears in the report.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingTerminator => "missing_terminator",
            Self::Utf16BomEndianness => "utf16_bom_endianness",
            Self::Unsynchronisation => "unsynchronisation",
            Self::V23WriterDropped => "v23_writer_dropped",
            Self::V23WriterRewritten => "v23_writer_rewritten",
            Self::FrameFlags => "frame_flags",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One frame that differs.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameDiff {
    /// The original's frame id (the rewrite's id for a frame it added).
    pub id: String,
    pub cause: Cause,
    /// For [`Cause::Other`] on a frame in both tags: the first differing byte
    /// of the frame's content.
    pub offset: Option<usize>,
    /// One line on what differs.
    pub detail: Option<String>,
}

/// The verdict for one tag.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fidelity {
    /// The version both tags are at: `2.3` or `2.4`.
    pub version: String,
    /// Every frame came back byte for byte (padding ignored).
    pub identical: bool,
    pub differences: Vec<FrameDiff>,
    /// The header flag byte differs (for example the rewrite is not
    /// unsynchronised). Not a frame difference; recorded for completeness.
    pub header_flags_changed: bool,
}

/// Dumps `tag` with lofty at `version` (3 or 4), with no padding, into memory.
///
/// # Errors
///
/// lofty's error as text.
#[doc(hidden)]
pub fn dump_same_version(tag: &Id3v2Tag, version: u8) -> Result<Vec<u8>, String> {
    let mut options = WriteOptions::new().preferred_padding(0);
    if version == 3 {
        options = options.use_id3v23(true);
    }
    let mut out = Vec::new();
    tag.dump_to(&mut out, options).map_err(|e| e.to_string())?;
    Ok(out)
}

/// v2.4 frames the v2.3 writer replaces with other frames.
fn v23_targets(id: &str) -> &'static [&'static str] {
    match id {
        "TDRC" => &["TYER", "TDAT", "TIME"],
        "TIPL" | "TMCL" => &["IPLS"],
        "TDOR" => &["TORY"],
        _ => &[],
    }
}

/// The text of a text-bearing frame: its encoding byte and the string, the
/// terminators kept. `None` for any other frame.
fn text_of(frame: &RawFrame) -> Option<(u8, String)> {
    let skip = match frame.id.as_str() {
        "COMM" | "USLT" => 4,
        "TXXX" => 1,
        id if id.starts_with('T') => 1,
        _ => return None,
    };
    let encoding = *frame.payload.first()?;
    let data = frame.payload.get(skip..)?;
    let text = match encoding {
        0 => data.iter().map(|&b| char::from(b)).collect(),
        1 | 2 => {
            let (big, data) = match data {
                [0xFE, 0xFF, rest @ ..] => (true, rest),
                [0xFF, 0xFE, rest @ ..] => (false, rest),
                _ => (encoding == 2, data),
            };
            let units: Vec<u16> = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| {
                    if big {
                        u16::from_be_bytes(*c)
                    } else {
                        u16::from_le_bytes(*c)
                    }
                })
                .collect();
            String::from_utf16_lossy(&units)
        }
        3 => String::from_utf8_lossy(data).into_owned(),
        _ => return None,
    };
    Some((encoding, text))
}

fn first_difference(a: &[u8], b: &[u8]) -> usize {
    a.iter()
        .zip(b)
        .position(|(x, y)| x != y)
        .unwrap_or_else(|| a.len().min(b.len()))
}

/// The cause of a difference between a frame and its rewrite, `None` when they
/// are the same bytes.
fn classify(version: u8, original: &RawFrame, rewrite: &RawFrame) -> Option<FrameDiff> {
    let diff = |cause, offset, detail: &str| {
        Some(FrameDiff {
            id: original.id.clone(),
            cause,
            offset,
            detail: Some(detail.to_owned()),
        })
    };
    // v2.3: unsynchronisation is the tag's and shows only where it inserted a
    // byte; v2.4: it is the frame's flag.
    let unsync = if version < 4 {
        original.unsync_inserted
    } else {
        original.unsync_flagged
    };
    if original.payload == rewrite.payload {
        if unsync && !rewrite.unsync_flagged {
            return diff(
                Cause::Unsynchronisation,
                None,
                "stored unsynchronised, rewritten plain",
            );
        }
        if original.flags != rewrite.flags {
            return diff(
                Cause::FrameFlags,
                None,
                &format!(
                    "frame flags {:#06x} became {:#06x}",
                    original.flags, rewrite.flags
                ),
            );
        }
        return None;
    }
    if let (Some((oe, ot)), Some((re, rt))) = (text_of(original), text_of(rewrite)) {
        if ot == rt {
            if (oe == 1 || oe == 2) && (re == 1 || re == 2) {
                return diff(
                    Cause::Utf16BomEndianness,
                    None,
                    "same text, other UTF-16 byte order or BOM",
                );
            }
        } else if ot.trim_end_matches('\0') == rt.trim_end_matches('\0') {
            return diff(
                Cause::MissingTerminator,
                None,
                if ot.len() > rt.len() {
                    "the original ends in a NUL, the rewrite does not"
                } else {
                    "the rewrite ends in a NUL, the original does not"
                },
            );
        }
    }
    if version == 3 {
        return diff(
            Cause::V23WriterRewritten,
            Some(first_difference(&original.payload, &rewrite.payload)),
            "content changed by the v2.3 writer",
        );
    }
    diff(
        Cause::Other,
        Some(first_difference(&original.payload, &rewrite.payload)),
        "content differs",
    )
}

/// Diffs a tag against its rewrite at the same version, frame by frame. Frames
/// are paired by id in order of appearance, so a repeated frame the rewrite
/// merged shows as the later one being dropped.
#[doc(hidden)]
#[must_use]
pub fn compare(original: &RawTag, rewrite: &RawTag) -> Fidelity {
    let version = original.version;
    let mut differences = Vec::new();
    let mut used = vec![false; rewrite.frames.len()];
    let mut seen: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut unmatched: Vec<&RawFrame> = Vec::new();

    for frame in &original.frames {
        let nth = seen.entry(frame.id.as_str()).or_insert(0);
        let partner = rewrite
            .frames
            .iter()
            .enumerate()
            .filter(|(_, r)| r.id == frame.id)
            .nth(*nth);
        *nth += 1;
        match partner {
            Some((i, r)) => {
                used[i] = true;
                differences.extend(classify(version, frame, r));
            }
            None => unmatched.push(frame),
        }
    }

    // Frames the rewrite added: the v2.3 writer's replacements, or strays.
    let mut added: Vec<(usize, &RawFrame)> = rewrite
        .frames
        .iter()
        .enumerate()
        .filter(|(i, _)| !used[*i])
        .collect();
    for frame in unmatched {
        let replacement = if version == 3 {
            v23_targets(&frame.id).iter().find_map(|target| {
                added
                    .iter()
                    .position(|(_, r)| r.id == *target)
                    .map(|at| (at, *target))
            })
        } else {
            None
        };
        if let Some((at, target)) = replacement {
            added.remove(at);
            differences.push(FrameDiff {
                id: frame.id.clone(),
                cause: Cause::V23WriterRewritten,
                offset: None,
                detail: Some(format!("written as {target}")),
            });
            // The v2.3 date, time and year frames are one frame in v2.4.
            for extra in v23_targets(&frame.id) {
                if let Some(at) = added.iter().position(|(_, r)| r.id == *extra) {
                    added.remove(at);
                }
            }
        } else if version == 3 {
            differences.push(FrameDiff {
                id: frame.id.clone(),
                cause: Cause::V23WriterDropped,
                offset: None,
                detail: Some("not in the rewrite".into()),
            });
        } else {
            differences.push(FrameDiff {
                id: frame.id.clone(),
                cause: Cause::Other,
                offset: None,
                detail: Some("not in the rewrite".into()),
            });
        }
    }
    for (_, frame) in added {
        differences.push(FrameDiff {
            id: frame.id.clone(),
            cause: if version == 3 {
                Cause::V23WriterRewritten
            } else {
                Cause::Other
            },
            offset: None,
            detail: Some("added by the rewrite".into()),
        });
    }

    Fidelity {
        version: format!("2.{version}"),
        identical: differences.is_empty(),
        differences,
        header_flags_changed: original.header_flags != rewrite.header_flags,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::tags::probe::raw::walk_id3v2;
    use crate::testing::id3_raw::Tag;

    fn walk(tag: &Tag) -> RawTag {
        walk_id3v2(&tag.to_bytes()).unwrap()
    }

    #[test]
    fn identical_tags_have_no_differences() {
        let a = walk(&Tag::new(4).text("TIT2", "x").padding(4));
        let b = walk(&Tag::new(4).text("TIT2", "x"));
        let f = compare(&a, &b);
        assert!(f.identical);
        assert_eq!(f.version, "2.4");
    }

    #[test]
    fn a_trailing_nul_is_a_missing_terminator() {
        let a = walk(&Tag::new(4).frame("TIT2", 0, &[3, b'a', 0]));
        let b = walk(&Tag::new(4).frame("TIT2", 0, &[3, b'a']));
        let f = compare(&a, &b);
        assert_eq!(f.differences[0].cause, Cause::MissingTerminator);
    }

    #[test]
    fn utf16_byte_order_is_its_own_cause() {
        let le = walk(&Tag::new(4).frame("TIT2", 0, &[1, 0xFF, 0xFE, b'a', 0]));
        let be = walk(&Tag::new(4).frame("TIT2", 0, &[1, 0xFE, 0xFF, 0, b'a']));
        assert_eq!(
            compare(&le, &be).differences[0].cause,
            Cause::Utf16BomEndianness
        );
    }

    #[test]
    fn flags_alone_are_frame_flags() {
        let a = walk(&Tag::new(4).frame("TIT2", 0x4000, &[3, b'a']));
        let b = walk(&Tag::new(4).frame("TIT2", 0, &[3, b'a']));
        assert_eq!(compare(&a, &b).differences[0].cause, Cause::FrameFlags);
    }

    #[test]
    fn a_missing_or_changed_frame_is_other_in_v24_and_a_writer_cause_in_v23() {
        let a4 = walk(&Tag::new(4).text("TIT2", "a").text("TSOP", "b"));
        let b4 = walk(&Tag::new(4).text("TIT2", "a"));
        assert_eq!(compare(&a4, &b4).differences[0].cause, Cause::Other);
        let a3 = walk(&Tag::new(3).text("TIT2", "a").text("TSOP", "b"));
        let b3 = walk(&Tag::new(3).text("TIT2", "a"));
        let d = compare(&a3, &b3).differences;
        assert_eq!(
            (d[0].cause, d[0].id.as_str()),
            (Cause::V23WriterDropped, "TSOP")
        );
        let c3 = walk(&Tag::new(3).text("TIT2", "z"));
        let d = compare(&a3, &c3).differences;
        assert_eq!(d[0].cause, Cause::V23WriterRewritten);
        assert_eq!(d[0].offset, Some(1));
    }

    #[test]
    fn a_v24_date_frame_written_as_v23_year_is_rewritten_not_dropped() {
        let a = walk(&Tag::new(3).text("TDRC", "2020-05-01"));
        let b = walk(&Tag::new(3).text("TYER", "2020").text("TDAT", "0105"));
        let d = compare(&a, &b).differences;
        assert_eq!(d.len(), 1);
        assert_eq!(
            (d[0].cause, d[0].id.as_str()),
            (Cause::V23WriterRewritten, "TDRC")
        );
    }

    #[test]
    fn a_repeated_frame_the_rewrite_merged_is_the_later_one_dropped() {
        let a = walk(&Tag::new(4).text("TKEY", "1A").text("TKEY", "2A"));
        let b = walk(&Tag::new(4).text("TKEY", "1A"));
        let d = compare(&a, &b).differences;
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].id, "TKEY");
    }

    #[test]
    fn causes_name_themselves_as_serde_does() {
        for cause in [
            Cause::MissingTerminator,
            Cause::Utf16BomEndianness,
            Cause::Unsynchronisation,
            Cause::V23WriterDropped,
            Cause::V23WriterRewritten,
            Cause::FrameFlags,
            Cause::Other,
        ] {
            assert_eq!(
                serde_json::to_string(&cause).unwrap(),
                format!("\"{}\"", cause.as_str())
            );
        }
    }
}
