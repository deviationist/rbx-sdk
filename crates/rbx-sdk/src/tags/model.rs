//! Serde types of the tag surface. `TAGS_SCHEMA_VERSION` locks the shape
//! (`tests/schema_tags.rs`). No upstream or lofty type appears here.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::fields::TagField;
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
    /// `write_precheck`'s answer for this user, here.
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

/// Whether the SDK would write this file, for this user, here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Writable {
    Yes { tag: TagKind },
    No { reason: RefusalReason },
}

/// The tag a write would produce or keep.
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

/// What one write ended in. The `status` field tells them apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum WriteOutcome {
    /// The file was rewritten and verified.
    Written(WriteReport),
    /// Every value already equalled the file's: nothing was touched.
    Unchanged(WriteReport),
    /// A dry run: what would change, checked on a private candidate.
    DryRun(WriteReport),
    /// The SDK declined, on purpose, and left the file alone.
    Refused(WriteRefusal),
    /// The file could not be read or written at all.
    Failed(FileFailure),
}

/// The report of a write that happened, would have, or had nothing to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct WriteReport {
    pub schema_version: u32,
    pub path: String,
    pub format: AudioFormat,
    pub tag: TagKind,
    /// Empty for `unchanged`.
    pub changes: Vec<FieldChange>,
    /// The new tag did not fit the old one's space: the audio moved.
    pub tag_grew: bool,
    /// What rekordbox import reads from the new file (the candidate, in a
    /// dry run).
    pub read_back: TagFields,
    pub provenance: TagProvenance,
}

/// One field's change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FieldChange {
    pub field: TagField,
    /// The frame or comment written: `TIT2`, `COMM`, `TXXX:RELEASEDATE`,
    /// `TITLE`.
    pub native: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

/// A write the SDK declined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct WriteRefusal {
    pub schema_version: u32,
    pub path: String,
    pub reason: RefusalReason,
    pub message: String,
    /// Empty when refused before planning.
    pub planned: Vec<FieldChange>,
}

/// Why a write was declined. The set may grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RefusalReason {
    UnsupportedFormat,
    /// The file is read-only for this user (permissions). Not the caller's
    /// access mode: that is [`Self::ReadOnlyMode`].
    ReadOnly,
    /// The caller's options say read-only (`AccessMode::ReadOnly`): nothing
    /// was looked at. Not [`Self::ReadOnly`], which is about the file.
    ReadOnlyMode,
    UnreadableTag,
    RepeatedFrame,
    HardLinks,
    ForeignOwner,
    ExtendedAttributes,
    ExpectMismatch,
    ChangedDuringWrite,
    VerifyFailed,
    Shadowed,
}

impl RefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedFormat => "unsupported_format",
            Self::ReadOnly => "read_only",
            Self::ReadOnlyMode => "read_only_mode",
            Self::UnreadableTag => "unreadable_tag",
            Self::RepeatedFrame => "repeated_frame",
            Self::HardLinks => "hard_links",
            Self::ForeignOwner => "foreign_owner",
            Self::ExtendedAttributes => "extended_attributes",
            Self::ExpectMismatch => "expect_mismatch",
            Self::ChangedDuringWrite => "changed_during_write",
            Self::VerifyFailed => "verify_failed",
            Self::Shadowed => "shadowed",
        }
    }
}

impl fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_names_match_the_json() {
        for reason in [
            RefusalReason::UnsupportedFormat,
            RefusalReason::ReadOnly,
            RefusalReason::ReadOnlyMode,
            RefusalReason::UnreadableTag,
            RefusalReason::RepeatedFrame,
            RefusalReason::HardLinks,
            RefusalReason::ForeignOwner,
            RefusalReason::ExtendedAttributes,
            RefusalReason::ExpectMismatch,
            RefusalReason::ChangedDuringWrite,
            RefusalReason::VerifyFailed,
            RefusalReason::Shadowed,
        ] {
            let json = serde_json::to_value(reason).unwrap();
            assert_eq!(json.as_str(), Some(reason.as_str()));
        }
    }
}
