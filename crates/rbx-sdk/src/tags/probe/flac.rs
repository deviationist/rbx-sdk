//! The Vorbis comment block of a FLAC file, walked by hand: does it parse with
//! no bytes left over, and which field names repeat.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use serde::{Deserialize, Serialize};

/// A field name that occurs more than once.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatedField {
    /// Upper-cased, as Vorbis field names compare.
    pub name: String,
    pub count: usize,
}

/// What the comment block holds.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlacFacts {
    /// The file has a Vorbis comment block.
    pub comment_block: bool,
    /// Number of fields in it.
    pub fields: usize,
    /// Bytes in the block after the last field (should be 0).
    pub trailing_bytes: usize,
    /// The block did not parse: it ran short.
    pub parse_error: Option<String>,
    pub repeated_fields: Vec<RepeatedField>,
    /// The file starts with an `ID3v2` tag before the `fLaC` marker (skipped).
    pub leading_id3v2: bool,
    /// The block is larger than the ceiling given and was not read.
    pub too_large: bool,
}

/// The largest comment block the probe will read (a block is at most 16 MiB).
const MAX_BLOCK: u64 = 16 * 1024 * 1024;

fn le32(bytes: &[u8], at: usize) -> Option<usize> {
    let four: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    usize::try_from(u32::from_le_bytes(four)).ok()
}

/// Parses the body of a Vorbis comment block (vendor, count, fields).
#[doc(hidden)]
#[must_use]
pub fn parse_comment_block(block: &[u8]) -> FlacFacts {
    let mut facts = FlacFacts {
        comment_block: true,
        fields: 0,
        trailing_bytes: 0,
        parse_error: None,
        repeated_fields: Vec::new(),
        leading_id3v2: false,
        too_large: false,
    };
    let short = |facts: &mut FlacFacts| {
        facts.parse_error = Some("the comment block ends before its fields do".into());
    };
    let Some(vendor) = le32(block, 0) else {
        short(&mut facts);
        return facts;
    };
    let mut at = 4 + vendor;
    let Some(count) = le32(block, at) else {
        short(&mut facts);
        return facts;
    };
    at += 4;
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    for _ in 0..count {
        let Some(len) = le32(block, at) else {
            short(&mut facts);
            return facts;
        };
        let Some(field) = block.get(at + 4..at + 4 + len) else {
            short(&mut facts);
            return facts;
        };
        at += 4 + len;
        let name = field.split(|b| *b == b'=').next().unwrap_or_default();
        *names
            .entry(String::from_utf8_lossy(name).to_uppercase())
            .or_default() += 1;
        facts.fields += 1;
    }
    facts.trailing_bytes = block.len().saturating_sub(at);
    facts.repeated_fields = names
        .into_iter()
        .filter(|(_, n)| *n > 1)
        .map(|(name, count)| RepeatedField { name, count })
        .collect();
    facts
}

/// Reads the Vorbis comment block of a FLAC file: `Ok(None)` when the file has
/// none (or is not FLAC). A leading `ID3v2` tag is skipped and noted. A block
/// larger than `max_bytes` is not read (`too_large`).
///
/// # Errors
///
/// An I/O error reading the file.
#[doc(hidden)]
pub fn read_comment_block(file: &mut File, max_bytes: u64) -> std::io::Result<Option<FlacFacts>> {
    file.seek(SeekFrom::Start(0))?;
    let mut magic = [0u8; 4];
    let mut leading = false;
    if file.read_exact(&mut magic).is_err() {
        return Ok(None);
    }
    if &magic[..3] == b"ID3" {
        // ID3v2 header: 3 bytes id, version(2), flags(1), syncsafe size(4).
        let mut rest = [0u8; 6];
        if file.read_exact(&mut rest).is_err() {
            return Ok(None);
        }
        let size = super::raw::syncsafe(&rest[2..6]) as u64;
        let footer = if rest[1] & 0x10 != 0 { 10 } else { 0 };
        file.seek(SeekFrom::Start(10 + size + footer))?;
        if file.read_exact(&mut magic).is_err() {
            return Ok(None);
        }
        leading = true;
    }
    if &magic != b"fLaC" {
        return Ok(None);
    }
    loop {
        let mut header = [0u8; 4];
        if file.read_exact(&mut header).is_err() {
            return Ok(None);
        }
        let last = header[0] & 0x80 != 0;
        let kind = header[0] & 0x7f;
        let len = u64::from(u32::from_be_bytes([0, header[1], header[2], header[3]]));
        if kind == 4 {
            if len > max_bytes.min(MAX_BLOCK) {
                return Ok(Some(FlacFacts {
                    comment_block: true,
                    fields: 0,
                    trailing_bytes: 0,
                    parse_error: None,
                    repeated_fields: Vec::new(),
                    leading_id3v2: leading,
                    too_large: true,
                }));
            }
            let mut block = Vec::new();
            file.by_ref().take(len).read_to_end(&mut block)?;
            let mut facts = parse_comment_block(&block);
            facts.leading_id3v2 = leading;
            return Ok(Some(facts));
        }
        if last {
            return Ok(None);
        }
        file.seek(SeekFrom::Current(i64::try_from(len).unwrap_or(0)))?;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn block(fields: &[&str], trailing: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&5u32.to_le_bytes());
        out.extend_from_slice(b"vendo");
        out.extend_from_slice(&u32::try_from(fields.len()).unwrap().to_le_bytes());
        for f in fields {
            out.extend_from_slice(&u32::try_from(f.len()).unwrap().to_le_bytes());
            out.extend_from_slice(f.as_bytes());
        }
        out.extend_from_slice(trailing);
        out
    }

    #[test]
    fn a_clean_block_has_no_trailing_bytes_and_no_repeats() {
        let facts = parse_comment_block(&block(&["TITLE=a", "ARTIST=b"], &[]));
        assert_eq!((facts.fields, facts.trailing_bytes), (2, 0));
        assert!(facts.repeated_fields.is_empty() && facts.parse_error.is_none());
    }

    #[test]
    fn repeated_names_compare_case_insensitively() {
        let facts = parse_comment_block(&block(&["GENRE=a", "genre=b", "TITLE=c"], &[]));
        assert_eq!(
            facts.repeated_fields,
            [RepeatedField {
                name: "GENRE".into(),
                count: 2
            }]
        );
    }

    #[test]
    fn a_trailing_byte_and_a_short_block_are_seen() {
        let facts = parse_comment_block(&block(&["TITLE=a"], &[0]));
        assert_eq!(facts.trailing_bytes, 1);
        let mut short = block(&["TITLE=abc"], &[]);
        short.truncate(short.len() - 2);
        assert!(parse_comment_block(&short).parse_error.is_some());
    }
}
