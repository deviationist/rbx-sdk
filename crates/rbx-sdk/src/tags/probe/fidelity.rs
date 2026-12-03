//! Fidelity of a tag rewrite: parse a tag strictly, dump it again with lofty
//! with no padding, walk both raw tags and diff them frame by frame (padding
//! ignored). Each frame that differs gets one [`Cause`]. [`compare`] is for a
//! rewrite at the same version, [`compare_upgrade`] for a v2.3 tag rewritten as
//! v2.4 (the "upgrade" option).
//!
//! Both are pure (two raw tags in, a verdict out); [`dump_at`] is the only part
//! that touches lofty's writer, and it writes into memory.

use std::collections::HashMap;
use std::fmt;

use lofty::config::WriteOptions;
use lofty::id3::v2::Id3v2Tag;
use lofty::tag::TagExt;
use serde::{Deserialize, Serialize};

use super::raw::{frame_key, RawFrame, RawTag};

/// Why one frame differs after a rewrite.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The text differs only by a trailing NUL.
    MissingTerminator,
    /// The same text in another UTF-16 byte order or with another BOM.
    Utf16BomEndianness,
    /// The same text in another encoding (not a UTF-16 byte-order change):
    /// a re-encoding, not a change of content.
    Reencoded,
    /// The original had a byte inserted by unsynchronisation (whole tag or
    /// this frame) and the rewrite does not.
    Unsynchronisation,
    /// The `ID3v2.3` writer leaves the frame out.
    V23WriterDropped,
    /// The `ID3v2.3` writer changes the content of the frame, or writes it as
    /// other frames.
    V23WriterRewritten,
    /// The same content under other frame flags (or another grouping byte).
    FrameFlags,
    /// A v2.4 frame with the data length indicator flag: lofty keeps the flag
    /// and writes the frame without its content. A writer must refuse such a
    /// file.
    DataLengthIndicatorLost,
    /// Anything else; the first differing byte offset is in the entry.
    Other,
    /// Upgrade to v2.4: the frame is written under another id (or merged
    /// into one: `TYER`, `TDAT`, `TIME` into `TDRC`).
    V24UpgradeRenamed,
    /// Upgrade to v2.4: the frame is left out.
    V24UpgradeDropped,
    /// Upgrade to v2.4: the same text in another encoding.
    V24UpgradeReencoded,
    /// Upgrade to v2.4: the content differs beyond encoding.
    V24UpgradeChanged,
}

impl Cause {
    /// The cause's name as it appears in the report.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MissingTerminator => "missing_terminator",
            Self::Utf16BomEndianness => "utf16_bom_endianness",
            Self::Reencoded => "reencoded",
            Self::Unsynchronisation => "unsynchronisation",
            Self::V23WriterDropped => "v23_writer_dropped",
            Self::V23WriterRewritten => "v23_writer_rewritten",
            Self::FrameFlags => "frame_flags",
            Self::DataLengthIndicatorLost => "data_length_indicator_lost",
            Self::Other => "other",
            Self::V24UpgradeRenamed => "v24_upgrade_renamed",
            Self::V24UpgradeDropped => "v24_upgrade_dropped",
            Self::V24UpgradeReencoded => "v24_upgrade_reencoded",
            Self::V24UpgradeChanged => "v24_upgrade_changed",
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
    /// For a frame in both tags whose content differs: the first differing
    /// byte of the frame's content.
    pub offset: Option<usize>,
    /// One line on what differs.
    pub detail: Option<String>,
}

/// The verdict for one tag.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fidelity {
    /// `2.3` or `2.4` for a same-version rewrite, `2.3->2.4` for an upgrade.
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
pub fn dump_at(tag: &Id3v2Tag, version: u8) -> Result<Vec<u8>, String> {
    let mut options = WriteOptions::new().preferred_padding(0);
    if version == 3 {
        options = options.use_id3v23(true);
    }
    let mut out = Vec::new();
    tag.dump_to(&mut out, options).map_err(|e| e.to_string())?;
    Ok(out)
}

/// The same as [`dump_at`]; the name says what the probe asks for.
///
/// # Errors
///
/// lofty's error as text.
#[doc(hidden)]
pub fn dump_same_version(tag: &Id3v2Tag, version: u8) -> Result<Vec<u8>, String> {
    dump_at(tag, version)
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

/// The v2.4 frame a v2.3 frame becomes on upgrade.
fn upgraded_id(id: &str) -> &str {
    match id {
        "TYER" | "TDAT" | "TIME" | "TRDA" => "TDRC",
        "IPLS" => "TIPL",
        "TORY" => "TDOR",
        other => other,
    }
}

/// The text of a text-bearing frame: its encoding byte and the string, the
/// terminators kept. `None` for any other frame.
fn text_of(frame: &RawFrame) -> Option<(u8, String)> {
    if frame.compressed || frame.encrypted {
        return None;
    }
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

fn same_bytes(a: &RawFrame, b: &RawFrame) -> bool {
    a.id == b.id && a.flags == b.flags && a.group == b.group && a.payload == b.payload
}

/// Pairs each original frame with a frame of the rewrite (`None`: left out).
/// Three passes over the whole tag, so a merged repeat cannot misalign the
/// frames after it: identical bytes first, then the same lofty key, then the
/// same id by position.
fn pair(
    original: &[RawFrame],
    rewrite: &[RawFrame],
    map_id: fn(&str) -> &str,
) -> Vec<Option<usize>> {
    let mut used = vec![false; rewrite.len()];
    let mut paired: Vec<Option<usize>> = vec![None; original.len()];
    let keys: Vec<Vec<u8>> = rewrite.iter().map(frame_key).collect();
    for pass in 0..3 {
        for (i, o) in original.iter().enumerate() {
            if paired[i].is_some() {
                continue;
            }
            let target = map_id(&o.id);
            let found = rewrite.iter().enumerate().find(|(j, r)| {
                !used[*j]
                    && r.id == target
                    && match pass {
                        0 => same_bytes(o, r),
                        1 => keys[*j] == frame_key(o),
                        _ => true,
                    }
            });
            if let Some((j, _)) = found {
                used[j] = true;
                paired[i] = Some(j);
            }
        }
    }
    paired
}

fn identity(id: &str) -> &str {
    id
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
    if original.payload == rewrite.payload {
        // Only a byte actually inserted by unsynchronisation counts; a flag
        // with nothing inserted changes no content.
        if original.unsync_inserted && !rewrite.unsync_inserted {
            return diff(
                Cause::Unsynchronisation,
                None,
                "stored with inserted bytes, rewritten without",
            );
        }
        if original.flags != rewrite.flags || original.group != rewrite.group {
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
    let offset = Some(first_difference(&original.payload, &rewrite.payload));
    if version == 4 && original.flags & 0x0001 != 0 && rewrite.flags & 0x0001 != 0 {
        return diff(
            Cause::DataLengthIndicatorLost,
            offset,
            "the data length indicator flag is kept and the content is not",
        );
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
            return diff(Cause::Reencoded, None, "same text in another encoding");
        }
        if ot.trim_end_matches('\0') == rt.trim_end_matches('\0') {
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
            offset,
            "content changed by the v2.3 writer",
        );
    }
    diff(Cause::Other, offset, "content differs")
}

/// Diffs a tag against its rewrite at the same version, frame by frame.
#[doc(hidden)]
#[must_use]
pub fn compare(original: &RawTag, rewrite: &RawTag) -> Fidelity {
    let version = original.version;
    let mut differences = Vec::new();
    let paired = pair(&original.frames, &rewrite.frames, identity);
    let mut used = vec![false; rewrite.frames.len()];
    let mut unmatched: Vec<&RawFrame> = Vec::new();

    for (frame, partner) in original.frames.iter().zip(&paired) {
        match partner {
            Some(j) => {
                used[*j] = true;
                differences.extend(classify(version, frame, &rewrite.frames[*j]));
            }
            None => unmatched.push(frame),
        }
    }

    // Frames the rewrite added: the v2.3 writer's replacements, or strays.
    let mut added: Vec<&RawFrame> = rewrite
        .frames
        .iter()
        .enumerate()
        .filter(|(i, _)| !used[*i])
        .map(|(_, r)| r)
        .collect();
    for frame in unmatched {
        let replacement = if version == 3 {
            v23_targets(&frame.id).iter().find_map(|target| {
                added
                    .iter()
                    .position(|r| r.id == *target)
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
                if let Some(at) = added.iter().position(|r| r.id == *extra) {
                    added.remove(at);
                }
            }
        } else {
            differences.push(FrameDiff {
                id: frame.id.clone(),
                cause: if version == 3 {
                    Cause::V23WriterDropped
                } else {
                    Cause::Other
                },
                offset: None,
                detail: Some("not in the rewrite".into()),
            });
        }
    }
    for frame in added {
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

/// Diffs a v2.3 tag against lofty's rewrite of it as v2.4. Ids are mapped as
/// the upgrade does (`TYER`/`TDAT`/`TIME` into `TDRC`, `IPLS` into `TIPL`,
/// `TORY` into `TDOR`); a re-encoded text is not a loss, a changed text is.
#[doc(hidden)]
#[must_use]
pub fn compare_upgrade(original: &RawTag, rewrite: &RawTag) -> Fidelity {
    let mut differences = Vec::new();
    let mut used = vec![false; rewrite.frames.len()];
    // Frames merged into one (`TYER`, `TDAT`, `TIME` into `TDRC`) all pair
    // with the first frame of the target id.
    let mut merged: HashMap<&str, usize> = HashMap::new();
    let paired = pair(&original.frames, &rewrite.frames, upgraded_id);
    for (frame, partner) in original.frames.iter().zip(&paired) {
        let target = upgraded_id(&frame.id);
        let renamed = target != frame.id;
        let j = match partner {
            Some(j) => {
                used[*j] = true;
                if renamed {
                    merged.insert(target, *j);
                }
                Some(*j)
            }
            None => merged.get(target).copied().filter(|_| renamed),
        };
        let Some(j) = j else {
            differences.push(FrameDiff {
                id: frame.id.clone(),
                cause: Cause::V24UpgradeDropped,
                offset: None,
                detail: Some("not in the rewrite".into()),
            });
            continue;
        };
        if renamed {
            differences.push(FrameDiff {
                id: frame.id.clone(),
                cause: Cause::V24UpgradeRenamed,
                offset: None,
                detail: Some(format!("written as {target}")),
            });
            continue;
        }
        let r = &rewrite.frames[j];
        if frame.payload == r.payload {
            if frame.flags != r.flags || frame.group != r.group {
                differences.push(FrameDiff {
                    id: frame.id.clone(),
                    cause: Cause::FrameFlags,
                    offset: None,
                    detail: Some(format!(
                        "frame flags {:#06x} became {:#06x}",
                        frame.flags, r.flags
                    )),
                });
            }
            continue;
        }
        let (cause, detail) = match (text_of(frame), text_of(r)) {
            (Some((_, a)), Some((_, b)))
                if a.trim_end_matches('\0') == b.trim_end_matches('\0') =>
            {
                (Cause::V24UpgradeReencoded, "same text, other encoding")
            }
            _ => (Cause::V24UpgradeChanged, "content differs"),
        };
        differences.push(FrameDiff {
            id: frame.id.clone(),
            cause,
            offset: Some(first_difference(&frame.payload, &r.payload)),
            detail: Some(detail.into()),
        });
    }
    for (i, r) in rewrite.frames.iter().enumerate() {
        let is_target = original.frames.iter().any(|o| upgraded_id(&o.id) == r.id);
        if !used[i] && !is_target {
            differences.push(FrameDiff {
                id: r.id.clone(),
                cause: Cause::V24UpgradeChanged,
                offset: None,
                detail: Some("added by the rewrite".into()),
            });
        }
    }
    Fidelity {
        version: "2.3->2.4".into(),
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
            Cause::Reencoded,
            Cause::DataLengthIndicatorLost,
            Cause::V24UpgradeRenamed,
            Cause::V24UpgradeDropped,
            Cause::V24UpgradeReencoded,
            Cause::V24UpgradeChanged,
        ] {
            assert_eq!(
                serde_json::to_string(&cause).unwrap(),
                format!("\"{}\"", cause.as_str())
            );
        }
    }

    #[test]
    fn a_merged_repeat_does_not_misalign_the_frames_after_it() {
        // COMM(A), COMM(A again), COMM(B): lofty keeps the later A and B.
        let comm = |desc: &str, text: &str| {
            let mut p = vec![3, b'e', b'n', b'g'];
            p.extend_from_slice(desc.as_bytes());
            p.push(0);
            p.extend_from_slice(text.as_bytes());
            p
        };
        let a = walk(
            &Tag::new(4)
                .frame("COMM", 0, &comm("A", "first"))
                .frame("COMM", 0, &comm("A", "second"))
                .frame("COMM", 0, &comm("B", "bee")),
        );
        let b = walk(&Tag::new(4).frame("COMM", 0, &comm("A", "second")).frame(
            "COMM",
            0,
            &comm("B", "bee"),
        ));
        let d = compare(&a, &b).differences;
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(d[0].cause, Cause::Other);
        assert_eq!(d[0].detail.as_deref(), Some("not in the rewrite"));
    }

    #[test]
    fn the_data_length_indicator_and_a_reencoding_have_their_own_causes() {
        let a = walk(&Tag::new(4).frame("TIT2", 0x0001, &[0, 0, 0, 2, 3, b'T']));
        let b = walk(&Tag::new(4).frame("TIT2", 0x0001, &[0, 0, 0, 0]));
        assert_eq!(
            compare(&a, &b).differences[0].cause,
            Cause::DataLengthIndicatorLost
        );
        let latin1 = walk(&Tag::new(3).frame("TIT2", 0, &[0, b'T']));
        let utf16 = walk(&Tag::new(3).frame("TIT2", 0, &[1, 0xFF, 0xFE, b'T', 0]));
        assert_eq!(
            compare(&latin1, &utf16).differences[0].cause,
            Cause::Reencoded
        );
        let other = walk(&Tag::new(3).frame("TIT2", 0, &[0, b'Z']));
        assert_eq!(
            compare(&latin1, &other).differences[0].cause,
            Cause::V23WriterRewritten
        );
    }

    #[test]
    fn a_flag_with_nothing_inserted_is_not_an_unsynchronisation_difference() {
        let a = walk(&Tag::new(4).frame("TIT2", 0x0002, &[3, b'T']));
        let b = walk(&Tag::new(4).frame("TIT2", 0x0002, &[3, b'T']));
        assert!(compare(&a, &b).identical);
        // Wire form with an inserted byte (FF 00 E0) against a plain rewrite.
        let with = walk(&Tag::new(4).frame("TIT2", 0x0002, &[3, 0xFF, 0x00, 0xE0]));
        let without = walk(&Tag::new(4).frame("TIT2", 0, &[3, 0xFF, 0xE0]));
        assert_eq!(
            compare(&with, &without).differences[0].cause,
            Cause::Unsynchronisation
        );
    }

    #[test]
    fn an_upgrade_names_the_merge_the_rename_and_the_reencoding() {
        let original = walk(
            &Tag::new(3)
                .text("TIT2", "Title")
                .text("TYER", "2020")
                .text("TDAT", "0105")
                .text("TIME", "1230")
                .frame("IPLS", 0, b"\x00Producer\x00Someone\x00")
                .text("TCON", "(17)"),
        );
        let rewrite = walk(
            &Tag::new(4)
                .frame("TIT2", 0, &[3, b'T', b'i', b't', b'l', b'e'])
                .text("TDRC", "2020-01-05T12:30")
                .frame("TIPL", 0, b"\x03Producer\x00Someone")
                .text("TCON", "(17)"),
        );
        let f = compare_upgrade(&original, &rewrite);
        assert_eq!(f.version, "2.3->2.4");
        let found: Vec<(String, Cause)> = f
            .differences
            .iter()
            .map(|d| (d.id.clone(), d.cause))
            .collect();
        assert_eq!(
            found,
            [
                ("TIT2".to_string(), Cause::V24UpgradeReencoded),
                ("TYER".to_string(), Cause::V24UpgradeRenamed),
                ("TDAT".to_string(), Cause::V24UpgradeRenamed),
                ("TIME".to_string(), Cause::V24UpgradeRenamed),
                ("IPLS".to_string(), Cause::V24UpgradeRenamed),
                ("TCON".to_string(), Cause::V24UpgradeReencoded),
            ]
        );
    }
}
