//! Serde types of the tag surface. `TAGS_SCHEMA_VERSION` locks the shape
//! (`tests/schema_tags.rs`). No upstream or lofty type appears here.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::model::FileFailure;

/// The audio format, by content where lofty can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioFormat {
    Mp3,
    Aac,
    M4a,
    Flac,
    Wav,
    Aiff,
    Ogg,
    Opus,
}

/// What reading one file gave. The `status` field tells the two apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // the shape is the contract; results are not stored in bulk
pub enum TagsOutcome {
    Read(TagsRead),
    Failed(FileFailure),
}

/// One file's tags, as rekordbox import reads them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TagsRead {
    pub schema_version: u32,
    /// As given, lossy UTF-8.
    pub path: String,
    pub format: AudioFormat,
    pub audio: TagAudio,
    pub fields: TagFields,
    /// `None`: no picture.
    pub artwork: Option<ArtworkInfo>,
    /// The `writable` precheck's answer for this user, here.
    pub writable: Writable,
    pub provenance: TagProvenance,
}

/// Audio properties as upstream reads them; never written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TagAudio {
    pub duration_sec: u32,
    pub bitrate_kbps: u32,
    pub sample_rate: u32,
    pub bit_depth: u8,
    pub file_size: u64,
    /// `djmdContent.FileType`: 1 mp3, 4 m4a (aac), 6 alac, 5 flac, 11 wav,
    /// 12 aiff.
    pub rekordbox_file_type: Option<u8>,
}

/// What rekordbox import reads; `None` is nothing there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TagFields {
    /// Never empty: upstream falls back to the file name.
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub original_artist: Option<String>,
    pub composer: Option<String>,
    pub remixer: Option<String>,
    pub lyricist: Option<String>,
    pub subtitle: Option<String>,
    pub isrc: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    pub comment: Option<String>,
    pub year: Option<u16>,
    /// `YYYY-MM-DD`.
    pub release_date: Option<String>,
    pub track_number: Option<u16>,
    pub disc_number: Option<u16>,
    pub bpm: Option<f64>,
    pub bpm_x100: Option<u32>,
    /// As written in the tag (`Am`, `8A`).
    pub key: Option<String>,
}

/// A picture's fingerprint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ArtworkInfo {
    /// `image/jpeg`, `image/png`, `image/gif`, `image/bmp`, `image/webp` or
    /// `application/octet-stream`.
    pub mime: String,
    pub bytes: u64,
    /// FNV-1a 64, 16 hex digits: change detection only.
    pub fnv1a64: String,
}

/// A picture itself. Rust only (`read_artwork`); never in a JSON line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Artwork {
    pub mime: String,
    pub data: Vec<u8>,
}

/// The `writable` precheck's answer: whether this user, here, could replace
/// the file under the rules `docs/tags.md` gives (*The `writable`
/// precheck*). Not what a key write decides: that is upstream's writer, with
/// its own rules (`write_key`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Writable {
    Yes { tag: TagKind },
    No { reason: RefusalReason },
}

/// The tag kind the file has, or would get (no tag counts as `id3v2.4` for
/// MP3 and AIFF).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagKind {
    #[serde(rename = "id3v2.3")]
    Id3v23,
    #[serde(rename = "id3v2.4")]
    Id3v24,
    #[serde(rename = "vorbis")]
    Vorbis,
}

/// What produced a result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TagProvenance {
    pub sdk_version: String,
    pub upstream_tag: String,
}

impl TagProvenance {
    /// This build's.
    #[must_use]
    pub fn current() -> Self {
        Self {
            sdk_version: crate::SDK_VERSION.to_string(),
            upstream_tag: crate::UPSTREAM_TAG.to_string(),
        }
    }
}

/// Why `writable` says no. The set may grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RefusalReason {
    UnsupportedFormat,
    /// The file, or its folder, is not writable for this user.
    ReadOnly,
    HardLinks,
    ForeignOwner,
    ExtendedAttributes,
}

impl RefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedFormat => "unsupported_format",
            Self::ReadOnly => "read_only",
            Self::HardLinks => "hard_links",
            Self::ForeignOwner => "foreign_owner",
            Self::ExtendedAttributes => "extended_attributes",
        }
    }
}

impl fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a key write (`write_key`, `swap_key`; feature `write`) did with the
/// file. The `status` field tells them apart. The file is unchanged in every
/// case but `written`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum KeyWriteOutcome {
    /// The tag holds the new key now, verified before it replaced the file.
    Written(KeyWritten),
    /// A format rekordbox writes no key into (M4A, WAV, anything but MP3,
    /// AIFF and FLAC): nothing was written, as rekordbox writes nothing.
    Unsupported(KeySkipped),
    /// The file is not writable for this user: passed over, as rekordbox
    /// passes it over. Not the caller's access mode: that is `refused` with
    /// [`KeyRefusalReason::ReadOnlyMode`].
    ReadOnly(KeySkipped),
    /// Declined on purpose, and the file left alone.
    Refused(KeyRefusal),
    /// The file could not be read, or the replacement could not be made or
    /// did not check out. The file is unchanged.
    Failed(FileFailure),
}

/// A key written into a file's tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct KeyWritten {
    pub schema_version: u32,
    /// As given, lossy UTF-8.
    pub path: String,
    /// The key the tag holds now; `None` when a swap took the key out.
    pub key: Option<String>,
    /// The key the tag held before, as [`read_key`](super::read_key) reads
    /// it; `None` for a tag without one.
    pub before: Option<String>,
}

/// A file passed over: `unsupported` or `read_only`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct KeySkipped {
    pub schema_version: u32,
    pub path: String,
    pub message: String,
}

/// A key write the SDK, or upstream's writer, declined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct KeyRefusal {
    pub schema_version: u32,
    pub path: String,
    pub reason: KeyRefusalReason,
    pub message: String,
    /// For `key_changed`: the key the tag holds instead of the expected one
    /// (`None`: no key). `None` for every other reason.
    pub found: Option<String>,
}

/// Why a key write was declined. The set may grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum KeyRefusalReason {
    /// The caller's options say read-only (`AccessMode::ReadOnly`): nothing
    /// was looked at. Not the `read_only` status, which is about the file.
    ReadOnlyMode,
    /// The tag could not be read strictly; rewriting a tag that was only
    /// partly understood is how other frames get lost.
    UnreadableTag,
    /// The `ID3v2` tag repeats a frame the rewrite could keep only once
    /// (two `TKEY`s, two `COMM`s with one language and description).
    RepeatedFrame,
    /// The file has other hard links, which a replacement would split off.
    HardLinks,
    /// The file belongs to another user, and a replacement could not be
    /// handed back to them.
    ForeignOwner,
    /// A swap: the tag no longer holds the key the caller expected.
    KeyChanged,
}

impl KeyRefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyMode => "read_only_mode",
            Self::UnreadableTag => "unreadable_tag",
            Self::RepeatedFrame => "repeated_frame",
            Self::HardLinks => "hard_links",
            Self::ForeignOwner => "foreign_owner",
            Self::KeyChanged => "key_changed",
        }
    }
}

impl fmt::Display for KeyRefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What reading a file's key ([`read_key`](super::read_key)) gave. The
/// `status` field tells the two apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum KeyReadOutcome {
    Read(KeyRead),
    Failed(FileFailure),
}

/// The key a file's tag holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct KeyRead {
    pub schema_version: u32,
    pub path: String,
    /// `TKEY` (MP3, AIFF) or the first `INITIALKEY` (FLAC), as written;
    /// `None` for a file without one and for a format with no key tag.
    pub key: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_names_match_the_json() {
        for reason in [
            RefusalReason::UnsupportedFormat,
            RefusalReason::ReadOnly,
            RefusalReason::HardLinks,
            RefusalReason::ForeignOwner,
            RefusalReason::ExtendedAttributes,
        ] {
            let json = serde_json::to_value(reason).unwrap();
            assert_eq!(json.as_str(), Some(reason.as_str()));
        }
    }

    #[test]
    fn key_refusal_names_match_the_json() {
        for reason in [
            KeyRefusalReason::ReadOnlyMode,
            KeyRefusalReason::UnreadableTag,
            KeyRefusalReason::RepeatedFrame,
            KeyRefusalReason::HardLinks,
            KeyRefusalReason::ForeignOwner,
            KeyRefusalReason::KeyChanged,
        ] {
            let json = serde_json::to_value(reason).unwrap();
            assert_eq!(json.as_str(), Some(reason.as_str()));
            assert_eq!(reason.to_string(), reason.as_str());
        }
    }
}
