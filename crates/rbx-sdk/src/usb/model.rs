//! The USB surface's types (feature `rekordbox`): what an export is asked
//! for ([`ExportRequest`]), what its preview says ([`ExportPreview`]), and
//! what the write (`export_to_folder`, feature `write`) is given
//! ([`ExportToFolderOptions`]), reports while it runs ([`ExportProgress`])
//! and did ([`ExportOutcome`]). The JSON shape is `docs/json-shape.md`
//! (*USB*); `schema_version` is
//! [`USB_SCHEMA_VERSION`](crate::USB_SCHEMA_VERSION).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::access::AccessMode;
use crate::error::ErrorInfo;
use crate::path_map::PathMap;

/// What to export to a folder: the app's Export Playlist, Export Folder and
/// Export Track (`docs/usb-export.md`, *Selection*).
///
/// Ids are `djmdPlaylist.ID` and `djmdContent.ID` in their own decimal
/// spelling. A folder's id stands for every playlist under it at any depth.
/// Both lists may be given in one request: the playlists as Export Playlist
/// and Export Folder take them, then the tracks as Export Track takes them,
/// in one publication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub struct ExportRequest {
    /// Playlist or folder ids, in the order asked.
    pub playlists: Vec<String>,
    /// Tracks to put on the folder in no playlist (the app's Export Track).
    pub tracks: Vec<String>,
    pub mode: ExportMode,
}

impl ExportRequest {
    /// An additive export ([`ExportMode::Add`]) of these playlists (or
    /// folders) and tracks.
    #[must_use]
    pub fn add(playlists: Vec<String>, tracks: Vec<String>) -> Self {
        Self {
            playlists,
            tracks,
            mode: ExportMode::Add,
        }
    }
}

/// How an export treats what the folder already holds. `#[non_exhaustive]`:
/// the Sync Manager's SYNC (the folder holds exactly the selection) may come
/// as a second mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExportMode {
    /// Export Playlist, Export Folder and Export Track: add to what the
    /// folder holds (upstream's `keep_unlisted`). The playlists the folder
    /// holds from this library are exported again from the library as it is
    /// now; what this library did not put there stays as it is.
    #[default]
    Add,
}

/// What an export of a request to a folder would do, without writing
/// anything ([`LibraryCopy::preview_export`](crate::LibraryCopy::preview_export)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportPreview {
    pub schema_version: u32,
    /// The folder and what it holds.
    pub folder: PreviewFolder,
    /// The selection the export would write: the app's, built from the
    /// library and the folder's own record.
    pub selection: PreviewSelection,
    pub verdict: PreviewVerdict,
    /// Why it would refuse: with [`PreviewVerdict::WouldRefuse`] only.
    pub refusal: Option<ExportRefusal>,
    /// Upstream's counts, when it gave an estimate (`would_export`,
    /// `up_to_date`, and a `no_space` refusal).
    pub counts: Option<PreviewCounts>,
    /// The space the export needs, with the counts.
    pub space: Option<PreviewSpace>,
    /// Each track of the whole built selection whose audio is not a file
    /// here, in selection order: the SDK's preview information, built with
    /// the app's missing-files function (which the app runs only as the
    /// Sync Manager's preflight). Never a refusal: the export skips these
    /// tracks and reports them, as the app's Export Playlist and Track do.
    pub missing: Vec<MissingAudio>,
}

/// The folder a preview looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PreviewFolder {
    /// The folder as given (lossy UTF-8).
    pub path: String,
    /// What it holds; `null` when it was not looked into (it does not exist,
    /// or is refused before it is read).
    pub state: Option<FolderState>,
    /// Who wrote the export it holds; `null` without one.
    pub writer: Option<FolderWriter>,
    /// Whether the export it holds is this library's, by the app's rule
    /// (`held_on_stick`: its manifest names this library's `DBID`, or an
    /// older manifest with none whose rekordbox record does; with no
    /// manifest, rekordbox's record names it). `null` when the folder holds
    /// no record that names a library.
    pub this_library: Option<bool>,
}

/// What a folder holds, as far as an export cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FolderState {
    /// Another program holds the folder's write lock: it is being written,
    /// and was not read further.
    Busy,
    /// An export was interrupted during publication: its journal is there,
    /// and only the next export finishes or rolls it back.
    RecoveryPending,
    /// No export library: neither `export.pdb` nor `exportLibrary.db` under
    /// `PIONEER` or `.PIONEER`, and no rbxport record.
    Empty,
    /// An export library, or an rbxport record.
    Export,
}

impl FolderState {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::RecoveryPending => "recovery_pending",
            Self::Empty => "empty",
            Self::Export => "export",
        }
    }
}

impl fmt::Display for FolderState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Who wrote a folder's export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FolderWriter {
    /// rbxport's pipeline (the SDK's export included): its manifest is there.
    Rbxport,
    /// rekordbox: its sync record and no rbxport manifest.
    Rekordbox,
    /// An export library with neither.
    Unknown,
}

impl FolderWriter {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rbxport => "rbxport",
            Self::Rekordbox => "rekordbox",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for FolderWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The selection an export would write.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PreviewSelection {
    /// The playlists and folders, in the library tree's order (the
    /// selection's own); then, when upstream's preview ran, the ones the
    /// folder holds that this export leaves as they are (`kept`).
    pub playlists: Vec<SelectedPlaylist>,
    /// The tracks that go on the folder in no playlist, in selection order.
    pub loose: Vec<SelectedTrack>,
    /// How many tracks the selection holds, each counted once.
    pub tracks: usize,
}

/// One playlist or folder of a selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SelectedPlaylist {
    /// The library's id; `null` for a kept playlist that is not the
    /// library's (made on a player, or by another writer).
    pub id: Option<String>,
    pub name: String,
    /// The names from the top of the tree down to it, joined with ` / `.
    pub path: String,
    pub folder: bool,
    /// Its entries (a track repeated counts each time); 0 for a folder.
    pub entries: usize,
    pub origin: SelectionOrigin,
}

/// One track in no playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SelectedTrack {
    pub id: String,
    pub title: String,
    /// `asked` (in the request) or `held` (the folder's record put it
    /// there before, and the export keeps it).
    pub origin: SelectionOrigin,
}

/// Why something is in a selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum SelectionOrigin {
    /// Asked for: in the request, under an asked folder, or a folder that
    /// holds (at any depth) something asked for.
    Asked,
    /// On the folder from this library already: exported again from the
    /// library as it is now.
    Held,
    /// On the folder and not from this library's selection (another
    /// writer's, a player's, or deleted from the library): left as it is.
    Kept,
}

impl SelectionOrigin {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::Held => "held",
            Self::Kept => "kept",
        }
    }
}

impl fmt::Display for SelectionOrigin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the export would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PreviewVerdict {
    /// It would write the selection.
    WouldExport,
    /// It would write nothing: the folder holds this selection as the
    /// library has it now.
    UpToDate,
    /// The folder holds an interrupted export's journal: the export would
    /// finish or roll it back first, and no estimate is possible until then.
    WouldRecoverFirst,
    /// It would refuse, before writing anything: `refusal` says why.
    WouldRefuse,
}

impl PreviewVerdict {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WouldExport => "would_export",
            Self::UpToDate => "up_to_date",
            Self::WouldRecoverFirst => "would_recover_first",
            Self::WouldRefuse => "would_refuse",
        }
    }
}

impl fmt::Display for PreviewVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An export refused, and why in words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportRefusal {
    pub reason: ExportRefusalReason,
    pub message: String,
}

/// Why an export is declined. Stable: it is in the JSON. The preview gives
/// `not_found`, `target_unsafe`, `nothing_to_export`, `folder_busy`,
/// `no_space` and `conflict`; the write adds `read_only_mode` and
/// `app_running`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExportRefusalReason {
    /// The caller did not allow writes (`AccessMode::ReadOnly`).
    ReadOnlyMode,
    /// rekordbox (the app) is running on this machine.
    AppRunning,
    /// The folder is not there (or is not a folder), or a playlist or track
    /// id is not one of the library's: not in its own decimal spelling, not
    /// a playlist or folder of the tree (a history's id included), not a
    /// live track.
    NotFound,
    /// The folder is not one to export to: a symlink; `/`, the user's home
    /// folder or a top-level system folder (`/usr`, `/tmp` itself,
    /// `/Volumes` itself and the like); inside the library's folder or the
    /// installed library's, or holding either. The write also gives it for
    /// the installed library given as the source.
    TargetUnsafe,
    /// Another program holds the folder's write lock.
    FolderBusy,
    /// Neither a playlist nor a track was asked for.
    NothingToExport,
    /// The folder's free space is short of the most the export needs at once
    /// (upstream's "Not enough temporary space to sync safely").
    NoSpace,
    /// Upstream's export refuses the folder as it is, with its own message:
    /// another library's export, two libraries on the folder that disagree,
    /// edits made on a player, libraries under both `PIONEER` and
    /// `.PIONEER`, and the rest of its conflicts.
    Conflict,
}

impl ExportRefusalReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnlyMode => "read_only_mode",
            Self::AppRunning => "app_running",
            Self::NotFound => "not_found",
            Self::TargetUnsafe => "target_unsafe",
            Self::FolderBusy => "folder_busy",
            Self::NothingToExport => "nothing_to_export",
            Self::NoSpace => "no_space",
            Self::Conflict => "conflict",
        }
    }
}

impl fmt::Display for ExportRefusalReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Upstream's estimate of what the export would do to the tracks
/// (`rbl_export::estimate::Estimate`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PreviewCounts {
    /// Copied: not on the folder yet.
    pub tracks_new: usize,
    /// Copied again: on the folder, but the source changed since.
    pub tracks_changed: usize,
    /// Left as they are on the folder (`tracks_adopted` among them, and the
    /// library's own files already on the folder).
    pub tracks_kept: usize,
    /// Taken off the folder: this library's export put them there and
    /// nothing selected names them any more.
    pub tracks_removed: usize,
    /// Selected, and their audio is not there to read.
    pub tracks_missing: usize,
    /// Of `tracks_kept`: tracks another writer put on the folder for this
    /// library, of the source's size, kept rather than copied again.
    pub tracks_adopted: usize,
}

/// The space an export needs, as the app's estimate gives it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PreviewSpace {
    /// Audio bytes to copy.
    pub copy_bytes: u64,
    /// Audio bytes on the folder that stay.
    pub reuse_bytes: u64,
    /// Audio bytes removed from the folder.
    pub freed_bytes: u64,
    /// The most the folder must hold at once: the new files, the stage, and
    /// the previous generation kept until the new one verifies.
    pub peak_bytes: u64,
    /// What the folder holds more (or, negative, less) afterwards.
    pub net_additional_bytes: i64,
    /// The folder's free space; `null` when it cannot be read.
    pub available_bytes: Option<u64>,
    /// `available_bytes` against `peak_bytes`; `null` when either is unknown.
    pub enough_space: Option<bool>,
    /// The bytes are an estimate.
    pub approximate: bool,
    /// Some sizes cannot be known before the export runs.
    pub unknown_size: bool,
}

/// A selected track whose audio is not a file here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MissingAudio {
    pub id: String,
    /// The title; `Untitled track` for one without, as the app says.
    pub title: String,
    /// The path the export would read: the stored path (`FolderPath`), as
    /// none of the paths the row names is a file here.
    pub path: String,
    /// Where the copy's path map puts `path`, when a pair covers it; never
    /// read from.
    pub local_path: Option<String>,
    /// The selected playlists that hold it, in selection order; empty for a
    /// track in no playlist.
    pub playlists: Vec<MissingPlaylist>,
}

/// A selected playlist that holds a missing track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MissingPlaylist {
    pub id: String,
    /// The names from the top of the tree down to it, joined with ` / `.
    pub path: String,
}

/// How `export_to_folder` runs (feature `write`). Start from [`Default`]
/// and set what differs.
///
/// There is no override of the program check: rekordbox (the app) running
/// refuses the export, and nothing lifts it, as in rbxport's app
/// (decision 9 of `docs/plans/usb-export.md`).
#[derive(Clone, Default, PartialEq)]
pub struct ExportToFolderOptions {
    /// `ReadOnly` (the default) refuses the call before anything is looked
    /// at, the folder and the library included (`docs/access.md`).
    pub access: AccessMode,
    /// The database passphrase. `None` is rekordbox's own.
    pub passphrase: Option<String>,
    /// The library-path to local-path map, only to name each skipped
    /// track's `local_path`: the export never reads from it (decision 6).
    pub path_map: Option<PathMap>,
}

/// `Debug` never prints the passphrase.
impl fmt::Debug for ExportToFolderOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExportToFolderOptions")
            .field("access", &self.access)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .field("path_map", &self.path_map)
            .finish()
    }
}

/// Where an export has got to: upstream's progress event
/// (`rbl_export::ExportProgress`), every one passed on, unthrottled, on the
/// calling thread, and the SDK's own stages around it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportProgress {
    /// The stage. The SDK's before upstream's export runs: `recovering` (an
    /// interrupted export's journal is finished or rolled back),
    /// `selecting`, `previewing`. Upstream's, as it names them: `planning`,
    /// `checking`, `copying`, `database`, `verifying`, `publishing`,
    /// `finalizing` (the set may grow with upstream). The SDK's after it:
    /// `reading_back`.
    pub stage: String,
    /// Whether a cancel now still leaves the folder as it was: the app's
    /// rule (`commands.rs:2409`), true up to and through `database`, false
    /// from `verifying` on, and while recovering and reading back.
    pub can_cancel: bool,
    /// Tracks dealt with so far in this stage, and how many there are.
    pub done: usize,
    pub total: usize,
    /// `tracks` or `bytes` (upstream's unit for the event); empty for the
    /// SDK's own stages.
    pub unit: String,
    /// For a per-file event (`unit` `bytes`): the bytes of this file.
    pub bytes_done: u64,
    pub bytes_total: u64,
    /// For a per-file event: the tracks before this one, and in the stage.
    pub tracks_done: usize,
    pub tracks_total: usize,
    /// Tracks copied and reused so far.
    pub copied: usize,
    pub reused: usize,
    /// The track just dealt with; empty when the event names none.
    pub title: String,
}

/// What one `export_to_folder` call did. The `status` field tells the four
/// apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
// One per call, never held in bulk: `exported` stays unboxed, as its JSON.
#[allow(clippy::large_enum_variant)]
pub enum ExportOutcome {
    /// The selection is on the folder, published and read back (or the
    /// folder already held it: `up_to_date`).
    Exported(ExportedToFolder),
    /// Declined before upstream's export ran: the folder is as it was,
    /// except that a pending journal may have been finished or rolled back
    /// first (`recovered`).
    Refused(ExportRefused),
    /// Stopped by the caller before publication: the folder keeps its
    /// previous export.
    Cancelled(ExportCancelled),
    /// Something went wrong; `folder_changed` says whether the folder may
    /// differ from how the call found it.
    Failed(ExportFailed),
}

/// An export made and read back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportedToFolder {
    pub schema_version: u32,
    /// The folder as given (lossy UTF-8).
    pub folder: String,
    pub mode: ExportMode,
    /// An interrupted export's journal was finished or rolled back first.
    pub recovered: bool,
    /// Nothing was written: the folder already held this selection as the
    /// library has it now (upstream's own check).
    pub up_to_date: bool,
    /// The tracks and playlists the folder's libraries hold now.
    pub tracks: usize,
    pub playlists: usize,
    /// Tracks new to the folder, and tracks whose audio changed and was
    /// copied again.
    pub tracks_added: usize,
    pub tracks_updated: usize,
    /// Tracks whose audio was on the folder already, unchanged, and left.
    pub reused: usize,
    /// Of `reused`: library files that already live on the folder, pointed
    /// at where they are.
    pub in_place: usize,
    /// Tracks taken off the folder: the selection no longer holds them.
    pub removed: usize,
    /// Playlists new to the folder, and taken off it (folders excluded).
    pub playlists_added: usize,
    pub playlists_removed: usize,
    pub bytes_copied: u64,
    pub analysis_files: usize,
    /// Four per image, as rekordbox writes them.
    pub artwork_files: usize,
    /// Tracks whose audio was not there to read: left out of the folder and
    /// of its playlists, as the app's Export Playlist and Track do
    /// (decision 6, corrected 2026-12-12).
    pub skipped: Vec<SkippedTrack>,
    /// Tracks left out because their audio could not be read or copied,
    /// upstream's `title: reason`.
    pub failed_tracks: Vec<String>,
    /// Upstream's warnings: `source-unavailable` (the folder's copy kept,
    /// as its source is gone) and the rest.
    pub warnings: Vec<ExportWarning>,
    /// What the read-back checked.
    pub read_back: ReadBack,
    pub elapsed_ms: u64,
}

/// A selected track left out because its audio was not there to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SkippedTrack {
    /// The track's id; `null` when upstream skipped a track the SDK's
    /// selection did not list as missing (its file went in between).
    pub id: Option<String>,
    /// The title, as upstream reports it.
    pub title: String,
    /// The stored path (`FolderPath`), as the preview's `missing` gives it;
    /// `null` with `id`.
    pub path: Option<String>,
    /// Where the path map puts `path`, when a pair covers it; never read.
    pub local_path: Option<String>,
}

/// One of upstream's warnings about a track (`rbl_export::ExportWarning`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportWarning {
    pub track_id: String,
    pub title: String,
    /// Upstream's reason, as it spells it: `source-unavailable`,
    /// `update-failed`, ...
    pub reason: String,
    pub detail: Option<String>,
}

/// An export declined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportRefused {
    pub schema_version: u32,
    pub folder: String,
    pub reason: ExportRefusalReason,
    pub message: String,
    /// An interrupted export's journal was finished or rolled back before
    /// the refusal: the folder changed by that much.
    pub recovered: bool,
}

/// An export the caller stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportCancelled {
    pub schema_version: u32,
    pub folder: String,
    pub recovered: bool,
    /// The folder holds an interrupted export's journal: upstream turns
    /// every failure into a cancel once the flag is set, a failed
    /// publication's included; the next export finishes or rolls it back.
    pub recovery_pending: bool,
    /// What differs on the folder from how the call found it: on a folder
    /// that had none, upstream's empty `Contents/`, `USBANLZ/` and
    /// `rekordbox/` folders and its lock file.
    pub folder_changed: FolderChanges,
}

/// An export that went wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ExportFailed {
    pub schema_version: u32,
    pub folder: String,
    /// The kind and, for a full folder, a drive error and a folder gone,
    /// the app's words.
    pub error: ErrorInfo,
    /// Whether the folder may differ from how the call found it.
    pub folder_changed: bool,
    /// The folder holds an interrupted export's journal; the next export
    /// finishes or rolls it back.
    pub recovery_pending: bool,
    /// The new generation failed upstream's check after publication and the
    /// previous one is back (upstream's `PreviousLibraryRestored`).
    pub previous_restored: bool,
    /// When the failure is the SDK's read-back: what it found. The folder
    /// then holds an export that did not read back as expected.
    pub read_back: Option<ReadBack>,
}

/// What differs on a folder, by path relative to it (`/`-separated).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FolderChanges {
    /// Entries that were not there.
    pub added: Vec<String>,
    /// Files and links whose type, size or modification time changed.
    pub changed: Vec<String>,
    /// Entries no longer there.
    pub removed: Vec<String>,
}

impl FolderChanges {
    /// Nothing differs.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// What the read-back after an export found (`docs/usb-export.md`, *The
/// read-back*). Every check runs; `problems` names each mismatch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReadBack {
    /// Upstream's `verify_databases`: both libraries parse and agree, and
    /// their track count is the export's.
    pub databases: CheckState,
    /// The selection in both libraries: each playlist and folder in its
    /// place with its entries, each track's fields, audio, analysis and
    /// cues.
    pub selection: CheckState,
    /// How many playlists the folder held that the selection does not name
    /// (another writer's, a player's), each checked still there with the
    /// same entries.
    pub kept_playlists: usize,
    /// Every entry on the folder that an export does not write.
    pub other_files: ChangeState,
    /// No stage and no journal left on the folder.
    pub leftovers: LeftoverState,
    /// The `master.db` given (its SHA-256), the selected audio files and
    /// the share folder's files the selection names (size and time).
    pub source: ChangeState,
    /// Each mismatch, in check order; empty when every check passed.
    pub problems: Vec<ReadBackProblem>,
}

impl ReadBack {
    /// Every check passed.
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// A check that compares with what was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Ok,
    Mismatch,
}

/// A check that something stayed as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeState {
    Unchanged,
    Changed,
}

/// Whether an export left its stage or journal behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftoverState {
    None,
    Found,
}

/// One mismatch the read-back found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReadBackProblem {
    pub check: ReadBackCheck,
    pub detail: String,
}

/// The read-back's checks, in the order they run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ReadBackCheck {
    Databases,
    Selection,
    KeptPlaylists,
    OtherFiles,
    Leftovers,
    Source,
}

/// What a folder holds ([`read_folder`](crate::read_folder)): its state,
/// its export root and libraries, who wrote it and for which library, and
/// its playlists. A folder that is busy or holds a pending journal is not
/// read past its state: every other field is then `null`, `false` or
/// empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FolderInfo {
    pub schema_version: u32,
    /// The folder as given (lossy UTF-8).
    pub folder: String,
    pub state: FolderState,
    /// The export root upstream reads: `PIONEER` or `.PIONEER`, the one
    /// holding `rekordbox/export.pdb`, `rekordbox/exportLibrary.db` or
    /// `DEVSETTING.DAT`; `null` with neither, or with both.
    pub root: Option<String>,
    /// Both roots hold one of those files: upstream's export refuses such a
    /// folder, and its readers read neither.
    pub both_roots: bool,
    /// Which libraries are there (under both roots, with `both_roots`);
    /// `null` when the folder was not read.
    pub libraries: Option<FolderLibraries>,
    /// Who wrote the export; `null` without one.
    pub writer: Option<FolderWriter>,
    /// The library the export names: the manifest's `DBID`, else rekordbox's
    /// record's, as a decimal string; `null` when neither names one.
    pub db_id: Option<String>,
    /// With a library given: whether the export is that library's, by the
    /// app's rule (`held_on_stick`); `null` without a library, or when the
    /// folder holds no record that names one.
    pub this_library: Option<bool>,
    /// When rbxport's manifest says the export ran, as it spells it (the
    /// library's timestamp format); `null` without a manifest.
    pub written: Option<String>,
    /// The tracks in the export library (`export.pdb`'s, else
    /// `exportLibrary.db`'s); `null` when it was not read.
    pub tracks: Option<usize>,
    /// The manifest's tracks in no playlist (`djmdContent.ID`s of the
    /// manifest's library, as strings); empty without a manifest.
    pub loose: Vec<String>,
    /// The export library's playlists and folders, in tree order; those
    /// in a parent loop after them, at the top (`unreadable` names them).
    pub playlists: Vec<FolderPlaylist>,
    /// With a library given: the playlists the app ticks again for this
    /// library (`device_sync_state`): the manifest's when it is this
    /// library's, else those rekordbox's record names when it is this
    /// library's and the library has them; `null` without a library.
    pub selected: Option<Vec<FolderSelected>>,
    /// With a library given: rekordbox's record is this library's and asks
    /// for automatic sync (`device_sync_state`); `null` without a library.
    pub automatic: Option<bool>,
    /// Both libraries are there and agree, by upstream's own rule for a
    /// first sync (`Snapshot::check_baseline`: a disagreement stops a first
    /// sync from here); `null` unless both were read.
    pub libraries_agree: Option<bool>,
    /// Why the export libraries could not be read (upstream's reader's
    /// message); or, when they were read, what in them could not be placed
    /// (playlists whose parents loop back on themselves, named, and listed
    /// at the top of `playlists`); `null` when everything was read or there
    /// are none.
    pub unreadable: Option<String>,
}

/// Which export libraries a folder holds, under its root.
#[allow(clippy::struct_excessive_bools)] // one flag per file, as the JSON has them
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FolderLibraries {
    /// `rekordbox/export.pdb`.
    pub device_library: bool,
    /// `rekordbox/exportExt.pdb`.
    pub my_tags: bool,
    /// `rekordbox/exportLibrary.db`.
    pub one_library: bool,
    /// The XDJ-R1's library, `DBH/`.
    pub xdj_r1: bool,
}

/// One playlist or folder of a folder's export library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FolderPlaylist {
    pub name: String,
    /// The names from the top of the tree down to it, joined with ` / `.
    pub path: String,
    pub folder: bool,
    /// Its entries (a track repeated counts each time); 0 for a folder.
    pub entries: usize,
    /// The library's `djmdPlaylist.ID` rbxport's manifest records for it;
    /// `null` when the manifest records none (another writer's, a
    /// player's, or no manifest).
    pub library_id: Option<String>,
}

/// One playlist the app would tick again for this library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FolderSelected {
    /// `djmdPlaylist.ID`.
    pub library_id: String,
    pub name: String,
}

/// Upstream's read-back of a folder's databases
/// ([`verify_folder`](crate::verify_folder)): `rbl_export::verify_databases`
/// as it reports, without recovery, and the SDK's count of the audio files
/// the libraries name. A folder that is busy or holds a pending journal is
/// not read: `ok` is false and the counts are 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FolderVerify {
    pub schema_version: u32,
    /// The folder as given (lossy UTF-8).
    pub folder: String,
    pub state: FolderState,
    /// Both libraries were read.
    pub parsed: bool,
    pub tracks: usize,
    pub playlists: usize,
    pub playlist_entries: usize,
    /// The tracks whose audio is a file on the folder (the SDK's count:
    /// upstream's databases-only verification does not look at audio).
    pub audio_present: usize,
    /// Not read by upstream's databases-only verification: `null`.
    pub analysis_present: Option<usize>,
    /// Not read by upstream's databases-only verification: `null`.
    pub hot_cues: Option<usize>,
    /// Not read by upstream's databases-only verification: `null`.
    pub memory_cues: Option<usize>,
    /// Each track's audio path (relative to the folder, as the library
    /// names it) that is not a file there.
    pub missing_audio: Vec<String>,
    /// Upstream's findings (and its reader's error when it could not read).
    pub errors: Vec<String>,
    /// `parsed`, no audio missing and no errors (upstream's
    /// `VerifyReport::is_ok`), on a folder that holds an export.
    pub ok: bool,
}
