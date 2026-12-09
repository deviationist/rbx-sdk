//! Serde types of the edit surface. `EDIT_SCHEMA_VERSION` locks the shape
//! (`tests/schema_edit.rs`). No upstream type appears here.
//!
//! The types exist with the feature `rekordbox` alone, as the tag write types
//! do: they are inert, so a consumer can build options and read outcome JSON
//! without the write API. Only `add_track`, `edit_track`, `edit_my_tags`,
//! `reload_tags`, `delete_tracks` and `edit_playlist` need `write` (the
//! playlist types are under *playlists*). The cue types (under *Cues*) are
//! what `LibraryCopy::check_cue_change` takes and gives, and what
//! `edit_cue` (feature `write`) takes and answers.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::access::AccessMode;
use crate::error::ErrorInfo;
use crate::library::model::{CueInfo, MyTagRef, PlaylistKind, PlaylistRef, WriteChecks};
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
    /// Writes even when the write checks find something: the database's
    /// own SQLite sidecar files beside it (`not_at_rest`), or rekordbox,
    /// its agent or rbxport running on this machine (`app_running`). What
    /// they found is then in the outcome's `overridden_checks`. Lifts those
    /// two refusals and nothing else: read-only mode, `target_unsafe` and
    /// every other refusal stay. Default `false`. The SDK never asks: the
    /// caller decides, or asks its user (`docs/library-edits.md`, *The
    /// target and the write checks*, with what a write with it risks).
    pub override_write_checks: bool,
}

impl Default for AddTrackOptions {
    fn default() -> Self {
        Self {
            access: AccessMode::default(),
            path_map: None,
            passphrase: None,
            analyze: AnalyzeOptions::default(),
            analysis_files: true,
            override_write_checks: false,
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
            .field("override_write_checks", &self.override_write_checks)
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
    /// What the write checks found and the caller's override let through:
    /// at the first check, the second (just before upstream's writer
    /// opened the copy) and the read-back's listing, merged. `None` without
    /// the override, and when they found nothing.
    pub overridden_checks: Option<WriteChecks>,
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
    /// The target's folder holds the database's own SQLite sidecar files
    /// (`-wal`, `-shm`, `-journal`): something has it open, or stopped
    /// without closing it. Nothing else in the folder counts.
    NotAtRest,
    /// rekordbox, its agent or rbxport is running on this machine and may
    /// have the library open.
    AppRunning,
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
            Self::AppRunning => "app_running",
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

/// How `edit_track`, `edit_my_tags` and `reload_tags` run. Start from
/// [`Default`] and set what differs.
#[derive(Clone, Default, PartialEq)]
pub struct EditTrackOptions {
    /// `ReadOnly` (the default) refuses the call before anything is looked
    /// at (`docs/access.md`).
    pub access: AccessMode,
    /// The library-path to local-path map, only to report the track's
    /// `local_path`: an edit opens no audio file. A reload reads the path
    /// the library resolves on this machine, never the map's; its refusal
    /// of a file that is not there names the map's `local_path` too.
    pub path_map: Option<PathMap>,
    /// The database passphrase. `None` is rekordbox's own.
    pub passphrase: Option<String>,
    /// Writes even when the write checks find something: the database's
    /// own SQLite sidecar files beside it (`not_at_rest`), or rekordbox,
    /// its agent or rbxport running on this machine (`app_running`). What
    /// they found is then in the outcome's `overridden_checks`. Lifts those
    /// two refusals and nothing else: read-only mode, `target_unsafe` and
    /// every other refusal stay. Default `false`. The SDK never asks: the
    /// caller decides, or asks its user (`docs/library-edits.md`, *The
    /// target and the write checks*, with what a write with it risks).
    pub override_write_checks: bool,
}

/// `Debug` never prints the passphrase.
impl fmt::Debug for EditTrackOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditTrackOptions")
            .field("access", &self.access)
            .field("path_map", &self.path_map)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("override_write_checks", &self.override_write_checks)
            .finish()
    }
}

/// A field of a track that `edit_track` writes: the plain fields of
/// upstream's information panel, the analysis lock and the artwork
/// (`docs/library-edits.md`, *Editing a field*). The name is `snake_case`,
/// in the JSON and on a command line ([`EditField::parse`], `Display`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EditField {
    Title,
    Artist,
    Album,
    Genre,
    Label,
    OriginalArtist,
    Composer,
    Remixer,
    Lyricist,
    Year,
    TrackNumber,
    DiscNumber,
    /// The DJ play count (`DJPlayCount`).
    PlayCount,
    Key,
    Rating,
    Color,
    Comment,
    /// The analysis lock: bit 7 of `Analysed`, which the library reads show
    /// as `analysis.locked`. `1` locks, `0` or empty unlocks. Upstream
    /// writes the row even when the lock already holds the value.
    AnalysisLock,
    /// The artwork (`ImagePath`): an image's absolute path files a copy of
    /// it in the share, empty clears it (the files stay). The reads show it
    /// as `artwork_path` (`docs/library-edits.md`, *Artwork*).
    Artwork,
}

impl EditField {
    /// Every field, in declaration order.
    pub const ALL: [EditField; 19] = [
        Self::Title,
        Self::Artist,
        Self::Album,
        Self::Genre,
        Self::Label,
        Self::OriginalArtist,
        Self::Composer,
        Self::Remixer,
        Self::Lyricist,
        Self::Year,
        Self::TrackNumber,
        Self::DiscNumber,
        Self::PlayCount,
        Self::Key,
        Self::Rating,
        Self::Color,
        Self::Comment,
        Self::AnalysisLock,
        Self::Artwork,
    ];

    /// The `snake_case` name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::Genre => "genre",
            Self::Label => "label",
            Self::OriginalArtist => "original_artist",
            Self::Composer => "composer",
            Self::Remixer => "remixer",
            Self::Lyricist => "lyricist",
            Self::Year => "year",
            Self::TrackNumber => "track_number",
            Self::DiscNumber => "disc_number",
            Self::PlayCount => "play_count",
            Self::Key => "key",
            Self::Rating => "rating",
            Self::Color => "color",
            Self::Comment => "comment",
            Self::AnalysisLock => "analysis_lock",
            Self::Artwork => "artwork",
        }
    }

    /// The field of a `snake_case` name; `None` for any other name
    /// (`bpm`, `album_artist`, `mix_name`, ...).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.as_str() == name)
    }

    /// The `djmdContent` column upstream writes for the field.
    #[must_use]
    pub fn column(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Artist => "ArtistID",
            Self::Album => "AlbumID",
            Self::Genre => "GenreID",
            Self::Label => "LabelID",
            Self::OriginalArtist => "OrgArtistID",
            Self::Composer => "ComposerID",
            Self::Remixer => "RemixerID",
            Self::Lyricist => "Lyricist",
            Self::Year => "ReleaseYear",
            Self::TrackNumber => "TrackNo",
            Self::DiscNumber => "DiscNo",
            Self::PlayCount => "DJPlayCount",
            Self::Key => "KeyID",
            Self::Rating => "Rating",
            Self::Color => "ColorID",
            Self::Comment => "Commnt",
            Self::AnalysisLock => "Analysed",
            Self::Artwork => "ImagePath",
        }
    }
}

impl fmt::Display for EditField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One field of one track and its new value: the unit upstream writes. The
/// value is text, as upstream's information panel hands it over; its rules
/// are upstream's (`docs/library-edits.md`, *Editing a field*).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldEdit {
    pub field: EditField,
    /// May be empty: each field's empty value is upstream's.
    pub value: String,
}

/// A value of an edit outcome: a number, or text. `null` (`None` around
/// it) is no value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FieldValue {
    Integer(i64),
    Text(String),
}

/// What one `edit_track` call did. The `status` field tells the three
/// apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // the shape is the contract
pub enum EditOutcome {
    /// The field is written (or already held the value), read back.
    Edited(Edited),
    /// Declined before anything was written: the library is unchanged.
    Refused(EditRefusal),
    /// Something went wrong; `library_changed` says whether the library copy
    /// may have been changed.
    Failed(EditFailure),
}

/// A field edited and read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Edited {
    pub schema_version: u32,
    pub id: String,
    /// The track's title before the edit (a title edit's new one is
    /// `after`).
    pub title: String,
    pub field: EditField,
    /// As given.
    pub value: String,
    /// The `djmdContent` column written.
    pub column: String,
    /// Whether upstream wrote a different value into the column; for
    /// `analysis_lock`, whether bit 7 changed. False when the track already
    /// showed the value. For every field but `analysis_lock` the row is then
    /// not written: its `rb_local_usn` and `updated_at` are as they were, as
    /// rekordbox leaves a track that already shows it. The analysis lock's
    /// row is written either way (upstream's call always writes it), so
    /// its `rb_local_usn` moves also when this is false.
    pub changed: bool,
    /// The field as the track's details show it (`LibraryCopy::track`): a
    /// name, a number, the colour's name in this library, text, or `None`.
    /// The analysis lock is `analysis.locked` as `1` or `0`.
    pub before: Option<FieldValue>,
    pub after: Option<FieldValue>,
    /// The column as stored: text, an integer, or `None` for NULL.
    pub stored_before: Option<FieldValue>,
    pub stored_after: Option<FieldValue>,
    /// `FolderPath` as stored.
    pub stored_path: String,
    /// The library path through the path map (unchanged when no pair
    /// matches), as the library reads give it.
    pub local_path: String,
    /// Whether a pair of the map matched. Absent when no map is set and
    /// for a track with an empty library path, as in the library reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapped: Option<bool>,
    /// For `artwork` only: each file the call wrote into the share, read
    /// back (`artwork.<ext>`, `artwork_m.jpg`, `artwork_s.jpg`), the path
    /// share-relative, in name order; empty for a clear. Absent for every
    /// other field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork_files: Option<Vec<WrittenFile>>,
    /// For `artwork` only, a set or a clear of a track that had artwork:
    /// the old artwork's files, which stay in the share (upstream leaves
    /// them, and the SDK removes no file of the share), share-relative, in
    /// name order, as found before the call and checked still there after:
    /// the file `ImagePath` named and, beside it, its `<stem>_m.jpg` and
    /// `<stem>_s.jpg` where they are. Empty when none of them is there (a
    /// copy without the share's files). Absent for a track that had no
    /// artwork, and for every other field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork_files_kept: Option<Vec<String>>,
    /// What the write checks found and the caller's override let through,
    /// with what the read-back's listing found. `None` without the
    /// override, and when they found nothing.
    pub overridden_checks: Option<WriteChecks>,
}

/// Why an edit was declined. Stable: it is in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum EditRefusalReason {
    /// The caller did not allow writes (`AccessMode::ReadOnly`).
    ReadOnlyMode,
    /// The target is not a plain library copy: not there, a symlink, not a
    /// regular file, more than one hard link, or the installed library.
    TargetUnsafe,
    /// The library looks in use: its folder holds the database's own
    /// SQLite sidecar files (`-wal`, `-shm`, `-journal`).
    NotAtRest,
    /// rekordbox, its agent or rbxport is running on this machine and may
    /// have the library open.
    AppRunning,
    /// The id is not a number in its own decimal spelling (the library
    /// reads could not read the edit back), or no live track has it.
    NotFound,
    /// Upstream refuses the value (its pinned messages), or the SDK cannot
    /// pick the call for it (a rating that is not a number, a colour that
    /// is not empty, 0 or 1 to 8, an analysis lock that is not 1, 0 or
    /// empty), or a lock edit of a track whose `Analysed` upstream's call
    /// would change beyond the lock (not NULL or a whole number 0 to 255).
    /// For `edit_my_tags`: upstream refuses a tag id (`no My Tag <id>`).
    /// For `artwork`: the image check refuses the image
    /// (`check_artwork_image`, with its message).
    InvalidValue,
    /// An artwork set, or a reload of a track with no artwork:
    /// `<folder of master_db>/share` is not a folder (or is a link to one).
    /// New in `0.12.0`.
    ShareMissing,
    /// `reload_tags`: the file upstream reads for the track (its stored
    /// path as the library resolves it on this machine, never the path
    /// map's) is not a regular file here, links followed, or the track has
    /// no stored path. New in `0.12.0`.
    FileUnreachable,
    /// `reload_tags`: the file is not a format upstream reads tags from
    /// (`is_importable`). New in `0.12.0`.
    UnsupportedFormat,
    /// `reload_tags`: the file's tags cannot be read. New in `0.12.0`.
    Unreadable,
}

impl EditRefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyMode => "read_only_mode",
            Self::TargetUnsafe => "target_unsafe",
            Self::NotAtRest => "not_at_rest",
            Self::AppRunning => "app_running",
            Self::NotFound => "not_found",
            Self::InvalidValue => "invalid_value",
            Self::ShareMissing => "share_missing",
            Self::FileUnreachable => "file_unreachable",
            Self::UnsupportedFormat => "unsupported_format",
            Self::Unreadable => "unreadable",
        }
    }
}

impl fmt::Display for EditRefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An edit declined before anything was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct EditRefusal {
    pub schema_version: u32,
    pub id: String,
    pub field: EditField,
    pub value: String,
    pub reason: EditRefusalReason,
    pub message: String,
}

/// An edit that failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct EditFailure {
    pub schema_version: u32,
    pub id: String,
    pub field: EditField,
    pub value: String,
    pub error: ErrorInfo,
    /// True once upstream's call has started: the library copy may have
    /// been changed and should be discarded. Any failure stops a run of
    /// edits on the copy, either way.
    pub library_changed: bool,
    /// For an `artwork` set only: whether `share/PIONEER/Artwork`, listed
    /// again after the failure, holds an entry it did not hold before
    /// upstream's call or lacks one it held, or could not be listed again.
    /// `false` when the failure came before the call. Absent for a clear
    /// (which writes no file) and every other field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_changed: Option<bool>,
    /// With `share_changed`: the files the new entries hold (each new file,
    /// and every file under a new folder), share-relative, in name order:
    /// files upstream wrote that no row may name. Reported, never removed.
    /// Absent when the listing could not be taken again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_files: Option<Vec<String>>,
}

/// The `field` of every `edit_my_tags` outcome.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) const MY_TAGS_FIELD: &str = "my_tags";

/// How `edit_my_tags` changes a track's My Tags: upstream's
/// `MyTagOperation` (`docs/library-edits.md`, *My Tags*). The name is
/// `snake_case`, in the JSON and on a command line ([`MyTagOp::parse`],
/// `Display`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum MyTagOp {
    /// The track's tags become exactly the tags given; none clears them.
    Replace,
    /// The tags given are put on the track; the others stay.
    Add,
    /// The tags given are taken off the track; the others stay.
    Remove,
}

impl MyTagOp {
    /// Every operation, in declaration order.
    pub const ALL: [MyTagOp; 3] = [Self::Replace, Self::Add, Self::Remove];

    /// The `snake_case` name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Add => "add",
            Self::Remove => "remove",
        }
    }

    /// The operation of a `snake_case` name; `None` for any other name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.as_str() == name)
    }
}

impl fmt::Display for MyTagOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A change to one track's My Tags: the operation and the tags, by id, as
/// the catalog gives them ([`MyTag::id`](crate::library::MyTag::id)). The
/// SDK takes ids only; naming a tag is the caller's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MyTagEdit {
    pub op: MyTagOp,
    /// Tag ids, given on to upstream as they are; a repeated id counts once.
    pub tags: Vec<String>,
}

/// What one `edit_my_tags` call did. The `status` field tells the three
/// apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum MyTagsOutcome {
    /// The track's My Tags are as asked (or already were), read back.
    Edited(MyTagsEdited),
    /// Declined before anything was written: the library is unchanged.
    Refused(MyTagsRefusal),
    /// Something went wrong; `library_changed` says whether the library copy
    /// may have been changed.
    Failed(MyTagsFailure),
}

/// A track's My Tags edited and read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MyTagsEdited {
    pub schema_version: u32,
    pub id: String,
    /// The track's title.
    pub title: String,
    /// Always `my_tags`.
    pub field: String,
    pub op: MyTagOp,
    /// As given.
    pub tags: Vec<String>,
    /// Whether the track's set of tags changed. False when it already was
    /// as asked: then upstream wrote nothing (no `djmdSongMyTag` row, and
    /// the update counter as it was).
    pub changed: bool,
    /// The track's tags before and after, each once: the catalog's tags in
    /// the catalog's order, named as `TrackDetails::my_tags` names them,
    /// then any id the catalog does not list (a hand-edited library's), in
    /// id order, with an empty name and category.
    pub before: Vec<MyTagRef>,
    pub after: Vec<MyTagRef>,
    /// The `djmdSongMyTag` rows upstream wrote: one per membership taken
    /// off (tombstoned) and one per tag put on. 0 when nothing changed.
    pub rows: usize,
    /// `FolderPath` as stored.
    pub stored_path: String,
    /// The library path through the path map (unchanged when no pair
    /// matches), as the library reads give it.
    pub local_path: String,
    /// Whether a pair of the map matched. Absent when no map is set and
    /// for a track with an empty library path, as in the library reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapped: Option<bool>,
    /// What the write checks found and the caller's override let through,
    /// with what the read-back's listing found. `None` without the
    /// override, and when they found nothing.
    pub overridden_checks: Option<WriteChecks>,
}

/// A My Tag edit declined before anything was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MyTagsRefusal {
    pub schema_version: u32,
    pub id: String,
    /// Always `my_tags`.
    pub field: String,
    pub op: MyTagOp,
    /// As given.
    pub tags: Vec<String>,
    pub reason: EditRefusalReason,
    pub message: String,
}

/// A My Tag edit that failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MyTagsFailure {
    pub schema_version: u32,
    pub id: String,
    /// Always `my_tags`.
    pub field: String,
    pub op: MyTagOp,
    /// As given.
    pub tags: Vec<String>,
    pub error: ErrorInfo,
    /// True once upstream's call has started: the library copy may have
    /// been changed and should be discarded. A change not called (a memory
    /// add that matched, a pad move to the cue's own pad) is never `true`.
    /// Any failure stops a run of edits on the copy, either way.
    pub library_changed: bool,
}

/// What one `reload_tags` call did. The `status` field tells the three
/// apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // the shape is the contract
pub enum ReloadOutcome {
    /// The track's file's tags are read again over its row, read back.
    Reloaded(Reloaded),
    /// Declined before anything was written: the library is unchanged.
    Refused(ReloadRefusal),
    /// Something went wrong; `library_changed` says whether the library copy
    /// may have been changed.
    Failed(ReloadFailure),
}

/// A track's tags reloaded from its file and read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Reloaded {
    pub schema_version: u32,
    pub id: String,
    /// The track's title before the reload (a new one is in `changes`).
    pub title: String,
    /// `FolderPath` as stored.
    pub stored_path: String,
    /// The file upstream read: the stored path as the library resolves it
    /// on this machine (never the path map's `local_path`).
    pub file: String,
    /// The library path through the path map (unchanged when no pair
    /// matches), as the library reads give it.
    pub local_path: String,
    /// Whether a pair of the map matched. Absent when no map is set and
    /// for a track with an empty library path, as in the library reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapped: Option<bool>,
    /// Whether a value of the row changed. False when the file's tags hold
    /// what the row holds: the row is written all the same (upstream writes
    /// every column the tags fill), so its `rb_local_usn` and `updated_at`
    /// moved.
    pub changed: bool,
    /// How many columns upstream wrote (its count): every column the
    /// file's tags fill, each with an update number of its own, also when
    /// its value stays. Never 0: the title is always written.
    pub columns_written: u64,
    /// Each column whose value changed, in upstream's order.
    pub changes: Vec<ReloadChange>,
    /// The lookup rows the reload made, by table (`djmdArtist`,
    /// `djmdAlbum`, `djmdGenre`, `djmdLabel`, `djmdKey`), then id.
    pub new_rows: Vec<NewLookupRow>,
    /// What became of the file's picture.
    pub cover: ReloadCover,
    /// For `cover: written`: the three files upstream filed
    /// (`artwork.<ext>`, `artwork_m.jpg`, `artwork_s.jpg`), read back,
    /// share-relative, in name order. Empty otherwise.
    pub artwork_files: Vec<WrittenFile>,
    /// What the write checks found and the caller's override let through,
    /// with what the read-back's listing found. `None` without the
    /// override, and when they found nothing.
    pub overridden_checks: Option<WriteChecks>,
}

/// One column a reload changed, as stored before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReloadChange {
    /// The `djmdContent` column.
    pub column: String,
    /// Text, an integer, or `None` for NULL (a real or a blob as its text).
    pub before: Option<FieldValue>,
    pub after: Option<FieldValue>,
    /// For a lookup column (`ArtistID`, `AlbumID`, `GenreID`, `LabelID`,
    /// `OrgArtistID`, `ComposerID`, `RemixerID`, `KeyID`): the name of the
    /// row the id names (`Name`, a key's `ScaleName`). Absent for any
    /// other column, and when the id names no row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_name: Option<String>,
}

/// A lookup row a reload made: a name the library did not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct NewLookupRow {
    /// `djmdArtist`, `djmdAlbum`, `djmdGenre`, `djmdLabel` or `djmdKey`.
    pub table: String,
    pub id: String,
    /// Its `Name` (a key's `ScaleName`), as the file's tag spells it.
    pub name: String,
}

/// What a reload did with the file's picture. Stable: it is in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ReloadCover {
    /// The track had no artwork and upstream filed the file's picture: a
    /// new folder in the share, named by `ImagePath`.
    Written,
    /// The track had artwork: upstream's reload leaves it, and looks at no
    /// picture.
    Kept,
    /// The track had no artwork and the file holds no picture.
    #[serde(rename = "none")]
    NoPicture,
    /// The track had no artwork and the file holds a picture upstream did
    /// not take (not a JPEG or PNG that decodes, or one it could not file).
    PassedOver,
}

impl ReloadCover {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::Kept => "kept",
            Self::NoPicture => "none",
            Self::PassedOver => "passed_over",
        }
    }
}

impl fmt::Display for ReloadCover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A reload declined before anything was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReloadRefusal {
    pub schema_version: u32,
    pub id: String,
    pub reason: EditRefusalReason,
    pub message: String,
    /// The file upstream would read, once known (the track found and its
    /// stored path resolved).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// A reload that failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReloadFailure {
    pub schema_version: u32,
    pub id: String,
    pub error: ErrorInfo,
    /// True once upstream's call has started: the library copy may have
    /// been changed and should be discarded. Any failure stops a run of
    /// reloads on the copy, either way.
    pub library_changed: bool,
    /// Whether `share/PIONEER/Artwork`, listed again after the failure,
    /// holds an entry it did not hold before upstream's call or lacks one
    /// it held, or could not be listed again: upstream files a track's
    /// cover while its transaction is open, so a failure after it leaves
    /// the files. `false` when the failure came before the call, and for a
    /// track that had artwork (upstream's reload files no picture for it).
    pub share_changed: bool,
    /// The files the new entries hold (each new file, and every file under
    /// a new folder), share-relative, in name order: files no row may name.
    /// Reported, never removed. Absent when the listing could not be taken
    /// again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_files: Option<Vec<String>>,
}

/// How `delete_tracks` runs. Start from [`Default`] and set what differs.
#[derive(Clone, Default, PartialEq)]
pub struct DeleteTracksOptions {
    /// `ReadOnly` (the default) refuses the call before anything is looked
    /// at (`docs/access.md`).
    pub access: AccessMode,
    /// The library-path to local-path map, only to report each track's
    /// `local_path`: a delete opens no audio file and removes none.
    pub path_map: Option<PathMap>,
    /// The database passphrase. `None` is rekordbox's own.
    pub passphrase: Option<String>,
    /// Writes even when the write checks find something: the database's
    /// own SQLite sidecar files beside it (`not_at_rest`), or rekordbox,
    /// its agent or rbxport running on this machine (`app_running`). What
    /// they found is then in the outcome's `overridden_checks`. Lifts those
    /// two refusals and nothing else: read-only mode, `target_unsafe` and
    /// every other refusal stay. Default `false`. The SDK never asks: the
    /// caller decides, or asks its user (`docs/library-edits.md`, *The
    /// target and the write checks*, with what a write with it risks).
    pub override_write_checks: bool,
}

/// `Debug` never prints the passphrase.
impl fmt::Debug for DeleteTracksOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeleteTracksOptions")
            .field("access", &self.access)
            .field("path_map", &self.path_map)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("override_write_checks", &self.override_write_checks)
            .finish()
    }
}

/// What one `delete_tracks` call did. The `status` field tells the three
/// apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum DeleteOutcome {
    /// The tracks found are out of the collection and their playlists, read
    /// back; the ids that are not live tracks are in `not_found`.
    Deleted(Deleted),
    /// Declined before anything was written: the library is unchanged.
    Refused(DeleteRefusal),
    /// Something went wrong; `library_changed` says whether the library copy
    /// may have been changed.
    Failed(DeleteFailure),
}

/// Tracks removed from the collection (rekordbox's Remove from Collection),
/// read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Deleted {
    pub schema_version: u32,
    /// The tracks removed, in input order, each once.
    pub tracks: Vec<DeletedTrack>,
    /// The ids given that are not live tracks, in input order, each once:
    /// passed over, as upstream passes them over. An id that is not a
    /// number in its own decimal spelling is one of them.
    pub not_found: Vec<String>,
    /// The rows upstream's removal changed: one per track and one per
    /// playlist entry it had (the renumbered entries of the same playlists
    /// are not counted, as upstream does not count them).
    pub rows: usize,
    /// What the write checks found and the caller's override let through,
    /// with what the read-back's listing found. `None` without the
    /// override, and when they found nothing.
    pub overridden_checks: Option<WriteChecks>,
}

/// One track removed from the collection. What it leaves stays, as upstream
/// leaves it: its audio, analysis and artwork files, and its rows in every
/// other table that names it (for example its cues, its plays in
/// histories, its Tag List and My Tag entries).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DeletedTrack {
    pub id: String,
    /// The track's title.
    pub title: String,
    /// `FolderPath` as stored.
    pub stored_path: String,
    /// The library path through the path map (unchanged when no pair
    /// matches), as the library reads give it. The file stays there.
    pub local_path: String,
    /// Whether a pair of the map matched. Absent when no map is set and
    /// for a track with an empty library path, as in the library reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapped: Option<bool>,
    /// `AnalysisDataPath` as stored (share-relative): the `.DAT` the share
    /// folder still holds, with the `.EXT` and `.2EX` beside it. `None`
    /// when the track has none.
    pub analysis_path: Option<String>,
    /// `ImagePath` as stored (share-relative): the artwork file the share
    /// folder still holds. `None` when the track has none.
    pub artwork_path: Option<String>,
    /// The playlists it was removed from, as the library reads name them,
    /// in the order of the playlist tree.
    pub playlists: Vec<PlaylistRef>,
}

/// Why a delete was declined. Stable: it is in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DeleteRefusalReason {
    /// The caller did not allow writes (`AccessMode::ReadOnly`).
    ReadOnlyMode,
    /// The target is not a plain library copy: not there, a symlink, not a
    /// regular file, more than one hard link, or the installed library.
    TargetUnsafe,
    /// The library looks in use: its folder holds the database's own
    /// SQLite sidecar files (`-wal`, `-shm`, `-journal`).
    NotAtRest,
    /// rekordbox, its agent or rbxport is running on this machine and may
    /// have the library open.
    AppRunning,
}

impl DeleteRefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyMode => "read_only_mode",
            Self::TargetUnsafe => "target_unsafe",
            Self::NotAtRest => "not_at_rest",
            Self::AppRunning => "app_running",
        }
    }
}

impl fmt::Display for DeleteRefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A delete declined before anything was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DeleteRefusal {
    pub schema_version: u32,
    /// As given.
    pub ids: Vec<String>,
    pub reason: DeleteRefusalReason,
    pub message: String,
}

/// A delete that failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DeleteFailure {
    pub schema_version: u32,
    /// As given.
    pub ids: Vec<String>,
    pub error: ErrorInfo,
    /// True once upstream's removal has been called: the library copy may
    /// have been changed and should be discarded.
    pub library_changed: bool,
}

// ---------------------------------------------------------------- playlists

/// How `edit_playlist` runs. Start from [`Default`] and set what differs.
#[derive(Clone, Default, PartialEq)]
pub struct EditPlaylistOptions {
    /// `ReadOnly` (the default) refuses the call before anything is looked
    /// at (`docs/access.md`).
    pub access: AccessMode,
    /// The database passphrase. `None` is rekordbox's own.
    pub passphrase: Option<String>,
    /// Writes even when the write checks find something: the database's
    /// own SQLite sidecar files beside it (`not_at_rest`), or rekordbox,
    /// its agent or rbxport running on this machine (`app_running`). What
    /// they found is then in the outcome's `overridden_checks`. Lifts those
    /// two refusals and nothing else: read-only mode, `target_unsafe` and
    /// every other refusal stay. Default `false`. The SDK never asks: the
    /// caller decides, or asks its user (`docs/library-edits.md`, *The
    /// target and the write checks*, with what a write with it risks).
    pub override_write_checks: bool,
}

/// `Debug` never prints the passphrase.
impl fmt::Debug for EditPlaylistOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditPlaylistOptions")
            .field("access", &self.access)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("override_write_checks", &self.override_write_checks)
            .finish()
    }
}

/// What a create makes: a playlist that holds tracks, or a folder that
/// holds playlists and folders. An intelligent playlist is not made here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NewPlaylistKind {
    Playlist,
    Folder,
}

/// One change to the playlist tree or to a playlist's tracks, by the ids
/// the library reads give (`LibraryCopy::playlists`, `LibraryCopy::tracks`):
/// `edit_playlist`'s input
/// (`docs/library-edits.md`, *Playlists*). Not `PlaylistEdit`, which is an
/// upstream type.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlaylistChange {
    /// Creates a playlist or folder named `name` under `parent` (a folder;
    /// `None` is the top of the tree), at `index` among the parent's
    /// children counted from 0 (`None`, or an index past the last, puts it
    /// last). The name is one upstream's app sends: not empty, no control
    /// character, no white space at either end.
    Create {
        name: String,
        parent: Option<String>,
        kind: NewPlaylistKind,
        index: Option<usize>,
    },
    /// Renames a playlist, folder or intelligent playlist (the name as for
    /// a create). The name it has already writes nothing.
    Rename { id: String, name: String },
    /// Deletes a playlist, folder or intelligent playlist, everything under
    /// it and every track entry of each. The tracks stay in the collection.
    Delete { id: String },
    /// Adds `tracks` at the end of the playlist `id` (a playlist: not a
    /// folder, not an intelligent playlist), in the order given, numbered
    /// on from its last entry. A track the playlist holds already is passed
    /// over unless `allow_duplicates`, and named in the outcome's
    /// `already_in_playlist`. Each track named once, each a live track: one
    /// that is not refuses the whole add, as upstream refuses it.
    AddTracks {
        id: String,
        tracks: Vec<String>,
        allow_duplicates: bool,
    },
    /// Takes every entry of each of `tracks` out of the playlist `id` (a
    /// track in it twice: both) and, when it took any out, numbers the rest
    /// 1 to n in their order. A track the playlist does not hold is passed
    /// over, and named in the outcome's `not_in_playlist`; with nothing
    /// found nothing is written. Each track named once.
    RemoveTracks { id: String, tracks: Vec<String> },
    /// Puts the tracks of `order` the playlist `id` holds first, in that
    /// order, then the rest in their order, numbered 1 to n. Every entry is
    /// written, also when the order stays. Each track named once; a
    /// playlist that holds a track twice is refused (upstream would give
    /// both entries one number).
    Reorder { id: String, order: Vec<String> },
}

impl PlaylistChange {
    /// The operation, as the outcome names it.
    #[must_use]
    pub fn op(&self) -> PlaylistOp {
        match self {
            Self::Create { .. } => PlaylistOp::Create,
            Self::Rename { .. } => PlaylistOp::Rename,
            Self::Delete { .. } => PlaylistOp::Delete,
            Self::AddTracks { .. } => PlaylistOp::AddTracks,
            Self::RemoveTracks { .. } => PlaylistOp::RemoveTracks,
            Self::Reorder { .. } => PlaylistOp::Reorder,
        }
    }
}

/// The operation of a [`PlaylistChange`]. Stable: it is in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PlaylistOp {
    Create,
    Rename,
    Delete,
    AddTracks,
    RemoveTracks,
    Reorder,
}

impl PlaylistOp {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Rename => "rename",
            Self::Delete => "delete",
            Self::AddTracks => "add_tracks",
            Self::RemoveTracks => "remove_tracks",
            Self::Reorder => "reorder",
        }
    }
}

impl fmt::Display for PlaylistOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What one `edit_playlist` call did. The `status` field tells the three
/// apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
// One per call, never held in bulk: `edited` stays unboxed, as its JSON.
#[allow(clippy::large_enum_variant)]
pub enum PlaylistOutcome {
    /// The change is made, read back.
    Edited(PlaylistEdited),
    /// Declined before anything was written: the library is unchanged.
    Refused(PlaylistRefusal),
    /// Something went wrong; `library_changed` says whether the library copy
    /// may have been changed.
    Failed(PlaylistFailure),
}

/// A node of the playlist tree as the library reads give it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct EditedPlaylist {
    pub id: String,
    pub name: String,
    pub kind: PlaylistKind,
    /// Names from the top of the tree, this one last.
    pub path: Vec<String>,
}

/// A node a delete took out of the tree, with what it held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct DeletedPlaylist {
    pub id: String,
    pub name: String,
    pub kind: PlaylistKind,
    /// Names from the top of the tree, this one last.
    pub path: Vec<String>,
    /// Its track entries (`djmdSongPlaylist` rows), each taken out with it:
    /// a track in it twice counts twice. A folder and an intelligent
    /// playlist hold none. The tracks stay in the collection.
    pub track_count: usize,
}

/// A value an `edited` outcome gives before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum PlaylistValue {
    /// A rename's name, as stored.
    Name(String),
    /// A member edit's playlist: the tracks of its live entries (their
    /// `ContentID`), in its order (`TrackNo`), a track in it twice twice.
    Members(Vec<String>),
}

/// A change made and read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PlaylistEdited {
    pub schema_version: u32,
    pub op: PlaylistOp,
    /// The node, as the library reads give it: the one made, the one
    /// renamed (with its new name), the one deleted (as it was).
    pub playlist: EditedPlaylist,
    /// Whether the tree changed: always for a create and a delete; for a
    /// rename, whether the name differs. A rename to the name the node has
    /// is not called, so nothing is written (`rows` 0), as upstream's app
    /// leaves it. For a member edit, whether the playlist's tracks (in
    /// their order) differ: an add with nothing new and a remove with
    /// nothing found write nothing; a reorder writes every entry either
    /// way, and numbers a playlist that was not numbered 1 to n again with
    /// `changed` false (`rows` shows the writes).
    pub changed: bool,
    /// The `djmdPlaylist` and `djmdSongPlaylist` rows written: a create's
    /// node, and with an index each of its parent's other children (all
    /// numbered again); a rename's node (none for the name it has); a
    /// delete's nodes and their track entries; an add's new entries; a
    /// remove's entries taken out and those numbered again; a reorder's
    /// every entry.
    pub rows: usize,
    /// A create: where the node is among its parent's children, from 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<usize>,
    /// A rename: the name before and after. A member edit: the playlist's
    /// tracks before and after, in its order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<PlaylistValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<PlaylistValue>,
    /// A delete: the node and every node under it, in the order of the
    /// tree, the node first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<Vec<DeletedPlaylist>>,
    /// An add: the tracks given that the playlist held already, passed
    /// over, in the order given; empty when it held none, and with
    /// duplicates allowed (they are added again).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub already_in_playlist: Option<Vec<String>>,
    /// A remove or a reorder: the tracks given that the playlist did not
    /// hold, in the order given (upstream passes them over); empty when it
    /// held each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_in_playlist: Option<Vec<String>>,
    /// What the write checks found and the caller's override let through,
    /// with what the read-back's listing found. `None` without the
    /// override, and when they found nothing.
    pub overridden_checks: Option<WriteChecks>,
}

/// Why a playlist edit was declined. Stable: it is in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PlaylistRefusalReason {
    /// The caller did not allow writes (`AccessMode::ReadOnly`).
    ReadOnlyMode,
    /// The target is not a plain library copy: not there, a symlink, not a
    /// regular file, more than one hard link, or the installed library.
    TargetUnsafe,
    /// The library looks in use: its folder holds the database's own
    /// SQLite sidecar files (`-wal`, `-shm`, `-journal`).
    NotAtRest,
    /// rekordbox, its agent or rbxport is running on this machine and may
    /// have the library open.
    AppRunning,
    /// The id (or a create's parent) is not a number in its own decimal
    /// spelling, no live node of the tree has it, or the library reads do
    /// not show it as one node of the tree: the edit could not be read
    /// back. For a member edit, also a track id that is not a number in its
    /// own decimal spelling, and for an add a track that is not live.
    NotFound,
    /// A create's parent is a playlist or an intelligent playlist, not a
    /// folder; a member edit's playlist is a folder or an intelligent
    /// playlist, not a playlist.
    WrongKind,
    /// A name upstream's app never sends (empty, a control character,
    /// white space at either end); or the tree is damaged where upstream's
    /// call would not survive it: a delete whose walk of the nodes under it
    /// would never end, a create at an index under a parent whose parents
    /// upstream's move cannot walk to the top, a rename of a node whose name
    /// is not stored as text. For a member edit: a track named twice; a
    /// reorder of a playlist that holds a track twice; a playlist whose
    /// `Attribute` or track entries are not stored as upstream reads them.
    InvalidValue,
}

impl PlaylistRefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyMode => "read_only_mode",
            Self::TargetUnsafe => "target_unsafe",
            Self::NotAtRest => "not_at_rest",
            Self::AppRunning => "app_running",
            Self::NotFound => "not_found",
            Self::WrongKind => "wrong_kind",
            Self::InvalidValue => "invalid_value",
        }
    }
}

impl fmt::Display for PlaylistRefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A playlist edit declined before anything was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PlaylistRefusal {
    pub schema_version: u32,
    pub op: PlaylistOp,
    /// A rename's or a delete's node, or a member edit's playlist, as
    /// given; absent for a create.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A create's parent, as given; absent for the top of the tree and for
    /// the other operations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub reason: PlaylistRefusalReason,
    pub message: String,
}

/// A playlist edit that failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PlaylistFailure {
    pub schema_version: u32,
    pub op: PlaylistOp,
    /// A rename's or a delete's node, or a member edit's playlist, as
    /// given. For a create, the node it made when the copy holds one (a
    /// create that failed after making it); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// A create's parent, as given; absent for the top of the tree and for
    /// the other operations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub error: ErrorInfo,
    /// True once upstream's call has started: the library copy may have
    /// been changed (a create at an index may hold its new node, last) and
    /// should be discarded. Any failure stops a run of edits on the copy,
    /// either way.
    pub library_changed: bool,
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

// ---------------------------------------------------------------------
// Cues: the change a cue edit takes, what the cue check says of it
// (`LibraryCopy::check_cue_change`), and the edit's options and outcome
// (`edit_cue`).
// ---------------------------------------------------------------------

/// Where a new cue goes: the MEMORY list, or a hot cue pad by its letter,
/// `A` to `P` in any case. Upstream's app's `CueKind`
/// (`src-tauri/src/cues.rs:35`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CuePad {
    Memory,
    Hot(char),
}

/// A beat loop's length as rekordbox holds it: a whole number of beats `n`
/// is `(n, 1)`, less than one beat `(1, n)` for a whole `n` from 2 (4 beats
/// `(4, 1)`, half a beat `(1, 2)`). The cue check takes no other pair:
/// upstream's app makes only these (`beat_fraction`,
/// `src-tauri/src/cues.rs:384`), and `(1, n)` only where its arithmetic on
/// `1 / n` gives `n` back (every power of two; not 49, the first that does
/// not).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BeatLoop {
    pub numerator: u16,
    pub denominator: u16,
}

/// One change to a track's cues: what a cue edit takes, and what
/// `LibraryCopy::check_cue_change` checks. An add names its track by id;
/// every other change names its cue by the id `LibraryCopy::cues` gives.
/// No move of a cue's position: upstream's app never sends one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CueChange {
    /// A cue point at `position_ms` on a hot cue pad or in the MEMORY list.
    Add {
        track: String,
        pad: CuePad,
        position_ms: u32,
    },
    /// A loop from `in_ms` to `out_ms` (after it), with its length in beats
    /// when known.
    AddLoop {
        track: String,
        pad: CuePad,
        in_ms: u32,
        out_ms: u32,
        beats: Option<BeatLoop>,
    },
    /// A hot cue to another pad, `A` to `P` in any case; the hot cues
    /// between the two pads shift one pad toward the pad it left.
    Pad { cue: String, pad: char },
    /// A memory cue's colour (0 to 7) or a hot cue's (one of the sixteen of
    /// upstream's app's picker); `None` for none.
    Color { cue: String, color: Option<u8> },
    /// The cue's name: no line break (CR, LF), no white space at either
    /// end, as the app's one-line field sends it; empty clears it.
    Comment { cue: String, comment: String },
    /// A memory loop made the track's Active Loop, or no longer.
    ActiveLoop { cue: String, on: bool },
    /// The cue taken out.
    Delete { cue: String },
}

impl CueChange {
    /// The operation, as an outcome names it.
    #[must_use]
    pub fn op(&self) -> CueOp {
        match self {
            Self::Add { .. } => CueOp::Add,
            Self::AddLoop { .. } => CueOp::AddLoop,
            Self::Pad { .. } => CueOp::Pad,
            Self::Color { .. } => CueOp::Color,
            Self::Comment { .. } => CueOp::Comment,
            Self::ActiveLoop { .. } => CueOp::ActiveLoop,
            Self::Delete { .. } => CueOp::Delete,
        }
    }
}

/// The operation of a [`CueChange`]. Stable: it is in the JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CueOp {
    Add,
    AddLoop,
    Pad,
    Color,
    Comment,
    ActiveLoop,
    Delete,
}

impl CueOp {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::AddLoop => "add_loop",
            Self::Pad => "pad",
            Self::Color => "color",
            Self::Comment => "comment",
            Self::ActiveLoop => "active_loop",
            Self::Delete => "delete",
        }
    }
}

impl fmt::Display for CueOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A hot cue a pad move shifts: from its pad to the next one toward the
/// pad the moved cue left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PadShift {
    pub cue: String,
    pub from: char,
    pub to: char,
}

/// Why a cue change is declined. Stable: it is in the JSON. The cue check
/// gives the last five; the first four are the edit's own (its access
/// mode, target guard and write checks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CueRefusalReason {
    /// The caller did not allow writes (`AccessMode::ReadOnly`).
    ReadOnlyMode,
    /// The library looks in use: its folder holds the database's own
    /// SQLite sidecar files (`-wal`, `-shm`, `-journal`).
    NotAtRest,
    /// The target is not a plain library copy.
    TargetUnsafe,
    /// rekordbox, its agent or rbxport is running on this machine.
    AppRunning,
    /// The track or cue id is not one the library reads address (a track
    /// id not in its own decimal spelling; a cue id not in its own decimal
    /// spelling, 0, or 2^32 and above), no live track or live cue has it,
    /// or the cue's track is not a live track.
    NotFound,
    /// A value upstream's app never sends: a letter past `P`, a loop that
    /// does not end after it starts, a beat length other than `(n, 1)` or
    /// `(1, n)`, a colour outside the cue's list, a comment with a line
    /// break or white space at either end, a position (a loop's start) past
    /// the track's end; or a cue upstream's call would not read (a `Kind`
    /// it reads as an integer and that is not stored as one), or would read
    /// as another kind than the library reads list it (a `Kind` stored as
    /// an integer outside 0 to 255).
    InvalidValue,
    /// The cue is not of the kind the change needs: a pad move of a cue
    /// that is not a hot cue, an Active Loop of a cue that is not a memory
    /// loop.
    WrongKind,
    /// A hot cue add on a pad that holds a hot cue already.
    PadTaken,
    /// A memory add on a track whose MEMORY list holds ten entries.
    MemoryFull,
}

impl CueRefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyMode => "read_only_mode",
            Self::NotAtRest => "not_at_rest",
            Self::TargetUnsafe => "target_unsafe",
            Self::AppRunning => "app_running",
            Self::NotFound => "not_found",
            Self::InvalidValue => "invalid_value",
            Self::WrongKind => "wrong_kind",
            Self::PadTaken => "pad_taken",
            Self::MemoryFull => "memory_full",
        }
    }
}

impl fmt::Display for CueRefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a cue edit would do with a change on a library copy, by the rules
/// it runs before it writes (`LibraryCopy::check_cue_change`): a read, so
/// a dry run and the edit give the same answer.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CueCheck {
    /// Upstream's call would be made and would write.
    WouldWrite {
        op: CueOp,
        /// The track whose cues change.
        track: String,
        /// The cue changed; `None` for an add (its id is upstream's to
        /// choose).
        cue: Option<String>,
        /// A pad move: each other hot cue it shifts, in pad order.
        shifted: Vec<PadShift>,
        /// An Active Loop turned on: the cue that is the track's Active
        /// Loop now, which goes back to a plain memory loop.
        active_loop_cleared: Option<String>,
        /// A colour or a comment the cue already stores as upstream would
        /// write it (a colour of none: 255 for a memory cue, 0 for a hot
        /// one; a comment as text, so an empty comment on a NULL one is a
        /// change): upstream's call writes the row again, with no value
        /// changed.
        written_again: bool,
    },
    /// Nothing to write: a pad move to the cue's own pad (not called), an
    /// Active Loop set to the state it has (called, and upstream writes
    /// nothing).
    Unchanged {
        op: CueOp,
        track: String,
        cue: String,
    },
    /// A memory add within 20 ms of an entry the MEMORY list holds: that
    /// entry is the cue, and nothing is written.
    Matches { cue: String },
    /// Declined: nothing would be written.
    WouldRefuse {
        reason: CueRefusalReason,
        message: String,
    },
}

/// How `edit_cue` runs. Start from [`Default`] and set what differs.
#[derive(Clone, Default, PartialEq)]
pub struct EditCueOptions {
    /// `ReadOnly` (the default) refuses the call before anything is looked
    /// at (`docs/access.md`).
    pub access: AccessMode,
    /// The database passphrase. `None` is rekordbox's own.
    pub passphrase: Option<String>,
    /// Writes even when the write checks find something: the database's
    /// own SQLite sidecar files beside it (`not_at_rest`), or rekordbox,
    /// its agent or rbxport running on this machine (`app_running`). What
    /// they found is then in the outcome's `overridden_checks`. Lifts those
    /// two refusals and nothing else. Default `false`. The SDK never asks:
    /// the caller decides, or asks its user (`docs/library-edits.md`, *The
    /// target and the write checks*, with what a write with it risks).
    pub override_write_checks: bool,
}

/// `Debug` never prints the passphrase.
impl fmt::Debug for EditCueOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditCueOptions")
            .field("access", &self.access)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("override_write_checks", &self.override_write_checks)
            .finish()
    }
}

/// What one `edit_cue` call did. The `status` field tells the three apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
// One per call, never held in bulk: `edited` stays unboxed, as its JSON.
#[allow(clippy::large_enum_variant)]
pub enum CueOutcome {
    /// The change is made (or, for a memory add that matched an entry and a
    /// pad move to the cue's own pad, nothing was to be written), read back.
    Edited(CueEdited),
    /// Declined before anything was written: the library is unchanged.
    Refused(CueRefusal),
    /// Something went wrong; `library_changed` says whether the library copy
    /// may have been changed.
    Failed(CueFailure),
}

/// The track whose cues a cue edit changed, as the library reads give it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CueTrack {
    pub id: String,
    pub title: String,
}

/// A cue change made and read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CueEdited {
    pub schema_version: u32,
    pub op: CueOp,
    pub track: CueTrack,
    /// The cue: the one an add made, the memory entry a memory add matched,
    /// or the one edited.
    pub cue: String,
    /// Whether the track's cues changed: an add (not a match), a delete, a
    /// pad move to another pad and an Active Loop turned on or off do; a
    /// colour or a comment the cue holds already does not, though upstream
    /// writes the row again (`rows` 1), as upstream's app calls it. An empty
    /// comment on a cue whose `Comment` is NULL is a change (it writes
    /// `''`), as a colour of none on a NULL colour is.
    pub changed: bool,
    /// A memory add, a cue point or a loop: `true` when an entry within 20
    /// ms was taken for it (a loop: within 20 ms at both ends) and nothing
    /// was written, `false` when the cue was added. Absent for every other
    /// change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched: Option<bool>,
    /// The `djmdCue` rows upstream wrote: 1 for an add (a loop add's one
    /// row, written twice: its start, then its end), a colour, a comment
    /// and a delete; the cue and each hot cue shifted for a pad move; the
    /// cue and the Active Loop it cleared for an Active Loop turned on. 0
    /// for a memory add that matched, a pad move to the cue's own pad and
    /// an Active Loop set to the state it has.
    pub rows: usize,
    /// The cue before and after, as `LibraryCopy::cues` gives it: `None`
    /// before an add (a match included) and after a delete.
    pub before: Option<CueInfo>,
    pub after: Option<CueInfo>,
    /// A pad move: each other hot cue it moved, in pad order (empty for
    /// none, and for a move to the cue's own pad). Absent for every other
    /// change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shifted: Option<Vec<PadShift>>,
    /// An Active Loop change: `Some(Some(cue))` when turning one on put
    /// that cue, the track's Active Loop before, back to a plain memory
    /// loop; `Some(None)` when none was cleared (in the JSON, `null`).
    /// Absent (`None`) for every other change. Rekordbox keeps one Active
    /// Loop a track; should a track hold several, upstream clears every one
    /// and `rows` counts them all, but this names the first by id only.
    // Absent and `null` say two things here, as the JSON's documented shape
    // has them (`docs/json-shape.md`, *Cue outcome*).
    #[allow(clippy::option_option)]
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub active_loop_cleared: Option<Option<String>>,
    /// What the write checks found and the caller's override let through,
    /// with what the read-back's listing found. `None` without the
    /// override, and when they found nothing.
    pub overridden_checks: Option<WriteChecks>,
}

/// A field that, when present, is `Some` whatever its value, `null`
/// included: `active_loop_cleared`'s `null` is not its absence.
#[allow(clippy::option_option)]
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

/// A cue edit declined before anything was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CueRefusal {
    pub schema_version: u32,
    pub op: CueOp,
    /// An add's track, as given; absent for an edit by cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    /// An edit's cue, as given; absent for an add.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<String>,
    pub reason: CueRefusalReason,
    pub message: String,
}

/// A cue edit that failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CueFailure {
    pub schema_version: u32,
    pub op: CueOp,
    /// An add's track, as given; absent for an edit by cue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
    /// An edit's cue, as given; absent for an add.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cue: Option<String>,
    pub error: ErrorInfo,
    /// True once upstream's call has started: the library copy may have
    /// been changed and should be discarded. Any failure stops a run of
    /// edits on the copy, either way.
    pub library_changed: bool,
    /// A loop add whose start was written and whose end was not: the id of
    /// the cue it left, a cue point with no end (on the pad asked, or in
    /// the MEMORY list), as the same session read it after the failure:
    /// a new row shaped as upstream's first transaction writes the start,
    /// with the update number the edit foresaw and the counter at it.
    /// Upstream's `add_beat_loop` is two transactions, the start, then the
    /// end; the second failed. Absent for every other failure, and when no
    /// such row was found (another program's new row is never named).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial_cue: Option<String>,
}
