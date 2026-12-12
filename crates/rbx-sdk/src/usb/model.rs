//! The USB surface's types (feature `rekordbox`): what an export is asked
//! for ([`ExportRequest`]) and what its preview says ([`ExportPreview`]).
//! The JSON shape is `docs/json-shape.md` (*USB*); `schema_version` is
//! [`USB_SCHEMA_VERSION`](crate::USB_SCHEMA_VERSION).

use std::fmt;

use serde::{Deserialize, Serialize};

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
/// `no_space` and `conflict`; the write adds the others.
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
    /// The folder is not one to export to: a symlink, inside the library's
    /// folder or the installed library's, or holding either.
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
