//! Serde types of the edit surface. `EDIT_SCHEMA_VERSION` locks the shape
//! (`tests/schema_edit.rs`). No upstream type appears here.
//!
//! The types exist with the feature `rekordbox` alone, as the tag write types
//! do: they are inert, so a consumer can build options and read outcome JSON
//! without the write API. Only `add_track` needs `write`.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::access::AccessMode;
use crate::error::ErrorInfo;
use crate::options::AnalyzeOptions;
use crate::path_map::PathMap;

/// How `add_track` runs. Start from [`Default`] and set what differs.
#[derive(Clone, PartialEq)]
pub struct AddTrackOptions {
    /// `ReadOnly` (the default) refuses the call before anything is looked
    /// at (`docs/access.md`).
    pub access: AccessMode,
    /// The library-path to local-path map. The stored path is the map's
    /// reverse ([`PathMap::library_path_for`]); `None` or an empty map stores
    /// the local path as it is. Mapping correctly is the caller's job.
    pub path_map: Option<PathMap>,
    /// The database passphrase. `None` is rekordbox's own.
    pub passphrase: Option<String>,
    /// The analysis: preset and tempo range. Every step and `include_beats`
    /// are forced on whatever is set here.
    pub analyze: AnalyzeOptions,
    /// `false` adds the row alone, with no analysis and no files (the
    /// control track). Default `true`.
    pub analysis_files: bool,
}

impl Default for AddTrackOptions {
    fn default() -> Self {
        Self {
            access: AccessMode::default(),
            path_map: None,
            passphrase: None,
            analyze: AnalyzeOptions::default(),
            analysis_files: true,
        }
    }
}

/// `Debug` never prints the passphrase.
impl fmt::Debug for AddTrackOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AddTrackOptions")
            .field("access", &self.access)
            .field("path_map", &self.path_map)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("analyze", &self.analyze)
            .field("analysis_files", &self.analysis_files)
            .finish()
    }
}

/// What one `add_track` call did. The `status` field tells the three apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // the shape is the contract
pub enum AddOutcome {
    /// The track is in the library copy, read back.
    Added(Added),
    /// Declined before anything was written: the library is unchanged.
    Refused(AddRefusal),
    /// Something went wrong; `library_changed` says whether the library copy
    /// may have been changed.
    Failed(AddFailure),
}

/// The library path pair that mapped the stored path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PairUsed {
    /// In map order, as `PathMap::pairs` counts.
    pub index: usize,
    /// As stored in the map (backslashes read as `/`).
    pub from: String,
    pub to: String,
}

/// One analysis file written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct WrittenFile {
    /// Share-relative, as the library stores paths (`/PIONEER/...`).
    pub path: String,
    pub size: u64,
    /// Lowercase hex, of the bytes read back from the file.
    pub sha256: String,
}

/// Why the analysed key was not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyNoteReason {
    /// The analysis found a key, and the library has no `djmdKey` row with
    /// its tonic and mode (in any notation). No row is made.
    NoMatchingRow,
    /// The analysis found no key.
    NotDetected,
}

/// The key the analysis found, in both of upstream's names for it: the pair
/// upstream's app writes into a file's key tag after an analysis, one or the
/// other by the key display format (`docs/library-edits.md`, *Keys*). Not
/// the library row's name: that is [`Added::key`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AnalysedKey {
    /// Upstream's classic name (`MusicalKey::name`): `Dbm`, `F#`. Written
    /// under the Classic key display.
    pub classic: String,
    /// Upstream's Camelot code (`MusicalKey::camelot`): `12A`. Written under
    /// the Alphanumeric key display.
    pub camelot: String,
}

/// Why the analysed key is not on the track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct KeyNote {
    pub reason: KeyNoteReason,
    /// The analysed key's classic name (`Am`, `F#`), when there was one.
    pub detected: Option<String>,
    pub message: String,
}

/// One folder of the stored path that live rows spell differently.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FolderSpelling {
    /// The folder as the stored path spells it (from the root).
    pub folder: String,
    /// How live rows spell the same folder, distinct, sorted.
    pub library: Vec<String>,
    /// Some spelling differs in letter case.
    pub letter_case: bool,
    /// Some spelling differs in Unicode normal form (NFC against NFD).
    pub unicode_form: bool,
}

/// Folders of the stored path that the library spells another way. The
/// path is stored as the map gives it, never respelled: the file is assumed
/// to be at the stored path as spelled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SpellingNote {
    pub message: String,
    /// The shallowest differing folder of each branch, from the root down.
    pub folders: Vec<FolderSpelling>,
}

/// A track added and read back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Added {
    pub schema_version: u32,
    /// As given (lossy UTF-8).
    pub local_path: String,
    /// `FolderPath` as stored and read back.
    pub stored_path: String,
    /// The pair that mapped it; `None` when the local path is stored as it is.
    pub pair: Option<PairUsed>,
    /// Whether the one reviewed `UPDATE` of `FolderPath` ran (the map changed
    /// the path the import stored).
    pub path_rewritten: bool,
    pub id: String,
    pub uuid: String,
    /// The row alone: no analysis, no files.
    pub row_only: bool,
    /// The `.DAT`'s share-relative path; `None` for the row alone.
    pub analysis_path: Option<String>,
    /// `.DAT`, `.EXT`, `.2EX`, in the order written; empty for the row alone.
    pub files: Vec<WrittenFile>,
    pub bpm: Option<f64>,
    pub bpm_x100: Option<u32>,
    /// The name of the track's `djmdKey` row, read back, in whatever
    /// notation the row uses.
    pub key: Option<String>,
    /// The key the analysis found, in upstream's names, whether or not a
    /// row took it; `None` when it found no key and for the row alone.
    pub analysed_key: Option<AnalysedKey>,
    pub key_note: Option<KeyNote>,
    pub spelling_note: Option<SpellingNote>,
    /// `djmdContent.Length`, whole seconds, read back.
    pub length_sec: u32,
    /// Beats in the grid written; `None` for the row alone.
    pub beats: Option<u32>,
    pub first_beat_ms: Option<u32>,
    /// `djmdContent.ImagePath` (share-relative): the embedded artwork the
    /// import took from the local file.
    pub artwork_path: Option<String>,
}

/// Why an add was declined. Stable: it is in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum AddRefusalReason {
    /// The caller did not allow writes (`AccessMode::ReadOnly`).
    ReadOnlyMode,
    /// The target is not a plain library copy: not a regular file, more
    /// than one hard link, a symlink, or the installed library.
    TargetUnsafe,
    /// The target's folder holds a `-wal`, `-shm` or `-journal`, or
    /// rekordbox's other library files: a library in use, not a copy.
    NotAtRest,
    /// `<folder of master_db>/share` is not a folder.
    ShareMissing,
    /// The local path is not absolute.
    NotAbsolute,
    /// The local file is not a regular file of a format rekordbox imports.
    UnsupportedFormat,
    /// The local file or its tags cannot be read.
    Unreadable,
    /// The file's key tag does not parse as a key.
    UnreadableTagKey,
    /// The library uses drive substitution, as stored or as upstream
    /// computes it where the copy sits.
    DriveSubstitution,
    /// A live row already has the stored path (or the local one), compared
    /// in normal form, NFC and case-folded.
    AlreadyInLibrary,
}

impl AddRefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyMode => "read_only_mode",
            Self::TargetUnsafe => "target_unsafe",
            Self::NotAtRest => "not_at_rest",
            Self::ShareMissing => "share_missing",
            Self::NotAbsolute => "not_absolute",
            Self::UnsupportedFormat => "unsupported_format",
            Self::Unreadable => "unreadable",
            Self::UnreadableTagKey => "unreadable_tag_key",
            Self::DriveSubstitution => "drive_substitution",
            Self::AlreadyInLibrary => "already_in_library",
        }
    }
}

impl fmt::Display for AddRefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An add declined before anything was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AddRefusal {
    pub schema_version: u32,
    pub local_path: String,
    pub reason: AddRefusalReason,
    pub message: String,
    /// The ids behind the refusal (the rows already at the path); usually
    /// empty.
    pub ids: Vec<String>,
}

/// An add that failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AddFailure {
    pub schema_version: u32,
    pub local_path: String,
    pub error: ErrorInfo,
    /// True once the import has started: the library copy may hold a partial
    /// add and should be discarded.
    pub library_changed: bool,
}

/// The raw columns of one track that its details do not show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RowSnapshot {
    pub schema_version: u32,
    pub id: String,
    /// The text columns as stored; NULL is `None`.
    pub folder_path: Option<String>,
    pub file_name_l: Option<String>,
    /// As stored: the file system's number for the file, in decimal.
    pub rb_file_id: Option<String>,
    pub uuid: Option<String>,
    /// The number columns: `None` for NULL or a value that is not a number.
    pub analysed: Option<i64>,
    pub analysis_data_path: Option<String>,
    pub content_link: Option<i64>,
    pub analysis_updated: Option<i64>,
    pub track_info_updated: Option<i64>,
    pub key_id: Option<String>,
    /// The live `djmdKey` row's `ScaleName`, if `key_id` names one.
    pub key_name: Option<String>,
    pub image_path: Option<String>,
}

/// One analysis file of a track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AnalysisFileSummary {
    /// `DAT`, `EXT` or `2EX`.
    pub extension: String,
    /// Share-relative.
    pub path: String,
    pub present: bool,
    pub size: Option<u64>,
    /// Section tags in file order (`PPTH`, `PVBR`, ...).
    pub sections: Vec<String>,
    /// What `PPTH` names.
    pub ppth: Option<String>,
}

/// A track's analysis files, parsed back through upstream's reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AnalysisFilesSummary {
    pub schema_version: u32,
    /// The `.DAT`'s share-relative path, as given.
    pub analysis_path: String,
    /// `.DAT`, `.EXT`, `.2EX`, in that order, present or not.
    pub files: Vec<AnalysisFileSummary>,
    /// The `.DAT`'s grid (`PQTZ`): beats, the first one's time and tempo.
    pub beats: Option<u32>,
    pub first_beat_ms: Option<u32>,
    pub grid_bpm_x100: Option<u32>,
    /// Entries per waveform section (`PWAV`, `PWV2` to `PWV7`), payload over
    /// the section's entry size; the first file that has the tag counts.
    pub waveforms: BTreeMap<String, u64>,
    /// A `.3EX` is beside the `.DAT` (rekordbox's own; another format, not
    /// read).
    pub has_3ex: bool,
}

/// One table of a library as text (doc-hidden: acceptance tooling).
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TableDump {
    pub name: String,
    pub columns: Vec<String>,
    /// Every row in key order; each value as SQLite's text of it (a blob as
    /// `x'<hex>'`), NULL as `None`.
    pub rows: Vec<Vec<Option<String>>>,
}
