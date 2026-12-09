//! Serde types of the library surface. `LIBRARY_SCHEMA_VERSION` locks the
//! shape (`tests/schema_library.rs`). No upstream type appears here.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{ErrorInfo, LibraryError};
use crate::path_map::PathMap;
use crate::tags::AudioFormat;

/// How a library is opened.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct LibraryOptions {
    /// Turns a library path into a local one (`TrackSummary.local_path`).
    pub path_map: PathMap,
    /// The database passphrase. `None` is rekordbox's own.
    pub passphrase: Option<String>,
}

/// `Debug` never prints the passphrase: it shows `Some("<redacted>")` or `None`.
impl fmt::Debug for LibraryOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryOptions")
            .field("path_map", &self.path_map)
            .field(
                "passphrase",
                &self.passphrase.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// What produced a result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LibraryProvenance {
    pub sdk_version: String,
    pub upstream_tag: String,
}

impl LibraryProvenance {
    /// This build's.
    #[must_use]
    pub fn current() -> Self {
        Self {
            sdk_version: crate::SDK_VERSION.to_string(),
            upstream_tag: crate::UPSTREAM_TAG.to_string(),
        }
    }
}

/// A library at a glance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LibraryInfo {
    pub schema_version: u32,
    /// The path given.
    pub source: String,
    pub tracks: usize,
    pub playlists: usize,
    pub folders: usize,
    pub smart_playlists: usize,
    pub histories: usize,
    pub provenance: LibraryProvenance,
}

/// One page of tracks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TrackPage {
    /// Before `offset` and `limit`.
    pub total: usize,
    pub tracks: Vec<TrackSummary>,
}

/// One track, as a list row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TrackSummary {
    pub schema_version: u32,
    pub id: String,
    /// The list's `#` column.
    pub position: u32,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub label: Option<String>,
    pub key: Option<String>,
    pub bpm: Option<f64>,
    pub bpm_x100: Option<u32>,
    pub duration_sec: u32,
    pub rating: u8,
    pub color: Option<String>,
    /// The id of the colour `color` names: 1 to 8, as `djmdContent.ColorID`
    /// stores it, as [`LibraryCopy::colors`](super::LibraryCopy::colors)
    /// lists it and as an edit of the field `color` takes it (its decimal
    /// text). 0 when the track shows no colour: a stored NULL, `"0"` or
    /// empty value, and an id outside 1 to 8, which no colour names. Missing
    /// from a summary written before it: read as 0.
    #[serde(default)]
    pub color_id: u8,
    pub date_added: Option<String>,
    pub file_type: Option<AudioFormat>,
    pub file_size: u64,
    /// `djmdContent.FileNameL` as stored.
    pub file_name: String,
    /// As the library resolves it on this machine.
    pub library_path: String,
    /// `library_path` through the path map (unchanged when no pair matches).
    pub local_path: String,
    /// Whether a pair of the path map matched `library_path`. Absent when no map is
    /// set and for a track with an empty library path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mapped: Option<bool>,
    pub analysis: AnalysisState,
}

/// What rekordbox knows about a track's analysis.
///
/// `analyzed` is `djmdContent.Analysed` not 0, as upstream reads it, and
/// the lock is one of its bits: a track that was never analysed and is
/// locked shows `analyzed: true`, `locked: true`. `has_analysis_file` (a
/// non-empty `AnalysisDataPath`) tells that track from an analysed one
/// (`docs/library.md`, *Analysis state*).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AnalysisState {
    pub analyzed: bool,
    pub locked: bool,
    pub has_analysis_file: bool,
}

/// One track in full: the Info-panel fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TrackDetails {
    #[serde(flatten)]
    pub summary: TrackSummary,
    pub album_artist: Option<String>,
    pub original_artist: Option<String>,
    pub composer: Option<String>,
    pub remixer: Option<String>,
    pub lyricist: Option<String>,
    pub mix_name: Option<String>,
    pub comment: Option<String>,
    pub message: Option<String>,
    pub year: Option<u16>,
    pub release_date: Option<String>,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    pub bitrate_kbps: u32,
    pub sample_rate: u32,
    pub bit_depth: u32,
    pub play_count: u32,
    pub date_created: Option<String>,
    pub cues: CueSummary,
    pub playlists: Vec<PlaylistRef>,
    /// The track's My Tags, each once, in the order of the My Tag catalog
    /// ([`LibraryCopy::my_tags`](super::LibraryCopy::my_tags)): by category,
    /// then by tag. A tag the catalog does not list (deleted, or a row that
    /// is not a tag under a live category) is left out. Empty for a track
    /// with none. JSON written before the field existed reads it as empty.
    ///
    /// Empty too when the catalog cannot be read: the track's details still
    /// come, and
    /// [`LibraryCopy::my_tags`](super::LibraryCopy::my_tags) reports the
    /// error. So an empty list alone does not prove a track has no My Tag:
    /// [`LibraryCopy::track_my_tag_ids`](super::LibraryCopy::track_my_tag_ids)
    /// reads the track's live memberships, the unlisted ones included, and
    /// reports a read that fails.
    #[serde(default)]
    pub my_tags: Vec<MyTagRef>,
    /// The track's artwork as the library stores it (`ImagePath`),
    /// share-relative (`/PIONEER/Artwork/…/artwork.jpg`): upstream's
    /// index's read, the one its app makes for its Artwork tab. `None` for
    /// a track without (`NULL` or `""`). The file it names is not looked
    /// at. JSON written before the field existed reads it as `None`.
    #[serde(default)]
    pub artwork_path: Option<String>,
}

/// A track's cues, counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CueSummary {
    pub hot_cues: u8,
    /// The hot cues' letters in letter order (`ABD`).
    pub hot_letters: String,
    pub memory_cues: u16,
    pub loops: u16,
    pub active_loop: bool,
}

/// One cue of a track, as upstream's app lists it in its cue panels
/// ([`LibraryCopy::cues`](super::LibraryCopy::cues)): a hot cue, a memory
/// cue, or a loop of either.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CueInfo {
    pub schema_version: u32,
    /// `djmdCue.ID`, what a cue edit takes. Empty for a cue whose id the
    /// index cannot read (not a number below 2^32): listed, not editable.
    pub id: String,
    /// A memory cue (the MEMORY list: `Kind` 0, or 4 for the Active Loop)
    /// or a hot cue (any other `Kind`).
    pub kind: CueInfoKind,
    /// A hot cue's pad, `A` to `P`; `None` for a memory cue, and for a cue
    /// whose `Kind` names no pad.
    pub pad: Option<char>,
    /// Milliseconds from the start of the track.
    pub position_ms: u32,
    /// A loop's end; `None` for a cue point.
    pub end_ms: Option<u32>,
    /// The track's Active Loop (`Kind` 4).
    pub active_loop: bool,
    /// The loop's length in beats as `BeatLoopSize` stores it: `"4"`,
    /// `"1/2"`; `None` for none (0 or NULL).
    pub beats: Option<String>,
    /// The colour as stored: a memory cue's `Color` (0 to 7), a hot cue's
    /// `ColorTableIndex`; `None` for none.
    pub color: Option<u8>,
    /// A memory colour's name (`Pink` … `Purple`); a hot colour's label in
    /// upstream's app's picker (`Color 1` … `Color 16`). `None` for none,
    /// and for a hot colour the picker does not offer.
    pub color_name: Option<String>,
    /// A hot colour as upstream paints it, `#RRGGBB`; `None` for none, for
    /// an index upstream does not paint, and for a memory cue.
    pub color_rgb: Option<String>,
    /// The cue's name; `""` for none.
    pub comment: String,
}

/// What a cue is in upstream's app: a row of its MEMORY list, or a hot cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CueInfoKind {
    Memory,
    Hot,
}

impl CueInfoKind {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Hot => "hot",
        }
    }
}

impl fmt::Display for CueInfoKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One colour of upstream's app's hot cue colour picker
/// ([`hot_cue_colors`](super::hot_cue_colors)): the colours a hot cue's
/// colour edit takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct HotCueColor {
    /// The `ColorTableIndex` it is stored as: what a hot cue's colour edit
    /// takes (`CueChange::Color`) and what [`CueInfo::color`] gives.
    pub color: u8,
    /// Its label in the picker, `Color 1` to `Color 16` in the picker's
    /// order: [`CueInfo::color_name`] of a hot cue of this colour.
    pub color_name: String,
    /// As upstream paints it, `#RRGGBB`: [`CueInfo::color_rgb`] of a hot cue
    /// of this colour.
    pub color_rgb: Option<String>,
}

/// A playlist a track is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PlaylistRef {
    pub id: String,
    pub name: String,
    pub path: Vec<String>,
}

/// One entry of the library's colour list
/// ([`LibraryCopy::colors`](super::LibraryCopy::colors)): a colour a track
/// can have, for an edit form's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ColorChoice {
    /// The colour's id, as `djmdContent.ColorID` stores it and as an edit
    /// of the field `color` takes it (its decimal text): 0 is No Color, 1
    /// to 8 the eight colours.
    pub id: u8,
    /// The name the library reads give a track of this colour
    /// ([`TrackSummary::color`]): the library's own, else rekordbox's stock
    /// one. `None` for 0, as a track with no colour shows none.
    pub name: Option<String>,
}

/// One category of the library's My Tag catalog
/// ([`LibraryCopy::my_tags`](super::LibraryCopy::my_tags)), with its tags in
/// their order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MyTagCategory {
    pub schema_version: u32,
    /// The category's `djmdMyTag.ID`, as stored.
    pub id: String,
    /// As stored; empty when the row has none. Two categories can share a
    /// name (rekordbox names each unused one `Empty Category`).
    pub name: String,
    pub tags: Vec<MyTag>,
}

/// One tag of a My Tag category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MyTag {
    /// The tag's `djmdMyTag.ID`, as stored: what names it. Two tags can
    /// share a name, also in one category; their ids tell them apart.
    pub id: String,
    /// As stored; empty when the row has none.
    pub name: String,
}

/// A My Tag a track carries ([`TrackDetails::my_tags`]): the tag's id and
/// name, and the name of its category, as the catalog gives them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct MyTagRef {
    pub id: String,
    pub name: String,
    pub category: String,
}

/// What a playlist-tree node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistKind {
    Folder,
    Playlist,
    Smart,
}

/// One node of the playlist (or history) tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PlaylistNode {
    pub schema_version: u32,
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub kind: PlaylistKind,
    /// Names from the root, this one last.
    pub path: Vec<String>,
    /// `Seq` among its siblings.
    pub position: u32,
    /// Folder: descendants, once each. Smart: what the rule admits now.
    pub track_count: usize,
    /// With `with_tracks` only, in list order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_ids: Option<Vec<String>>,
}

/// What looking up one track gave. The `status` field tells the two apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum TrackOutcome {
    Found(TrackDetails),
    Failed(LookupFailure),
}

/// A track that could not be looked up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LookupFailure {
    pub schema_version: u32,
    pub id: String,
    pub error: ErrorInfo,
}

/// How [`LibraryCopy::check_paths`](super::LibraryCopy::check_paths) runs.
/// Start from [`Default`] and set the fields that differ.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathCheckOptions {
    /// Stat the mapped files and their folders. `false` stats no mapped file
    /// or folder: the report then says only which prefixes the map covers.
    /// Default `true`.
    pub stat_files: bool,
    /// How many leading folders of an unmapped path's parent folder make its
    /// prefix. Default 2 (`/Volumes/<DRIVE>`, `C:/Music`); 0 is invalid.
    pub prefix_depth: usize,
    /// How many examples to keep: per pair and state, per unmapped prefix,
    /// and of shared local paths. Default 3; 0 keeps none.
    pub examples: usize,
}

impl Default for PathCheckOptions {
    fn default() -> Self {
        Self {
            stat_files: true,
            prefix_depth: 2,
            examples: 3,
        }
    }
}

impl PathCheckOptions {
    /// `InvalidOptions` (a usage error) for a `prefix_depth` of 0. A head can
    /// call it before it opens anything.
    pub fn validate(&self) -> Result<(), LibraryError> {
        if self.prefix_depth == 0 {
            return Err(LibraryError::InvalidOptions(
                "prefix_depth must be at least 1".into(),
            ));
        }
        Ok(())
    }
}

/// What a stat said about a path.
///
/// A file: `wrong_kind` = exists, not a regular file. A pair's root:
/// `wrong_kind` = exists, not a folder (its tracks then count `missing`).
/// `error` is any other failure of the stat (permission denied, a timeout);
/// the message is beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathState {
    Present,
    Missing,
    WrongKind,
    Error,
}

/// What the path map covers of a library, and whether the mapped files are
/// there. `complete` is information only: no exit code follows from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PathReport {
    pub schema_version: u32,
    /// The `master.db` given.
    pub source: String,
    /// The map's spec (its `Display`), `""` when empty.
    pub path_map: String,
    /// No unmapped track, and, when files were checked, no `missing`,
    /// `wrong_kind` or `error` in any pair. Tracks without a path and shared
    /// local paths do not count against it.
    pub complete: bool,
    /// `without_path + mapped + unmapped`.
    pub tracks: usize,
    /// Tracks whose library path is empty.
    pub without_path: usize,
    pub mapped: usize,
    pub unmapped: usize,
    /// False when `stat_files` was off: no mapped file or folder was stat'ed.
    pub files_checked: bool,
    /// How many stat calls the check made.
    pub stat_calls: usize,
    /// Every pair in map order, also those no track uses.
    pub pairs: Vec<PairReport>,
    /// Most tracks first, then by prefix.
    pub unmapped_prefixes: Vec<UnmappedPrefix>,
    /// Local paths that two or more mapped tracks land on.
    pub shared_local_paths: usize,
    /// By local path.
    pub shared_examples: Vec<SharedLocalPath>,
    pub provenance: LibraryProvenance,
}

/// One pair of the path map in a [`PathReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct PairReport {
    /// As stored in the map.
    pub from: String,
    /// As stored in the map.
    pub to: String,
    /// Tracks this pair maps (0 for a pair another one shadows).
    pub tracks: usize,
    /// The pair's local folder (`to`, in normal form). `None` when files
    /// were not checked.
    pub root: Option<PathState>,
    /// The stat's message when `root` is `error`.
    pub root_error: Option<String>,
    /// Whether the root's device differs from its parent folder's. `None`
    /// unless the root is present (and where the platform has no device id).
    pub mount_point: Option<bool>,
    /// `None` when files were not checked.
    pub files: Option<FileCounts>,
}

/// A pair's mapped tracks by what a stat said about their local files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FileCounts {
    pub present: usize,
    pub missing: usize,
    pub wrong_kind: usize,
    pub error: usize,
    /// Up to `examples` per state, in collection order.
    pub examples: Vec<FileExample>,
}

/// One mapped track's file in a [`FileCounts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FileExample {
    pub id: String,
    pub library_path: String,
    pub local_path: String,
    pub state: PathState,
    /// The stat's message when `state` is `error` (or `not checked: ...` for
    /// a track the check gave up on).
    pub error: Option<String>,
}

/// Unmapped tracks that share the leading folders of their path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct UnmappedPrefix {
    /// The first `prefix_depth` folders of the paths' parent folder, in
    /// normal form; `""` for a path with no folder.
    pub prefix: String,
    pub tracks: usize,
    /// Up to `examples`, in collection order.
    pub examples: Vec<TrackPath>,
}

/// A track and its library path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TrackPath {
    pub id: String,
    pub library_path: String,
}

/// A local path that several mapped tracks land on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct SharedLocalPath {
    pub local_path: String,
    /// In collection order.
    pub ids: Vec<String>,
}

/// What looking up one track by its local path gave. The `status` field
/// tells the two apart; `found` is the same object as [`TrackOutcome`]'s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum LocalTrackOutcome {
    Found(TrackDetails),
    Failed(LocalLookupFailure),
}

/// A local path that could not be looked up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LocalLookupFailure {
    pub schema_version: u32,
    /// As given, lossy UTF-8.
    pub local_path: String,
    pub error: ErrorInfo,
    /// The library paths that were tried: `PathMap::reverse` of the local
    /// path.
    pub candidates: Vec<String>,
    /// Ambiguous: every matching track's id. Unaddressable: the one row's id
    /// as the index reads it. Otherwise empty.
    pub ids: Vec<String>,
}

/// Whether a library's folder shows it in use
/// ([`library_in_use`](super::library_in_use)).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct InUse {
    /// `files` is not empty: the library looks in use, not a copy at rest.
    pub in_use: bool,
    /// The database's own SQLite sidecar files in its folder, sorted: the
    /// file name given plus `-wal`, `-shm` or `-journal` (compared ignoring
    /// case). Something has the database open, or stopped without closing
    /// it. Nothing else in the folder counts. Empty at rest. The same names
    /// as [`WriteChecks::sidecars`].
    pub files: Vec<String>,
}

/// A program the write checks look for on this machine (their second
/// tier). The `snake_case` name is the JSON's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RunningApp {
    /// The rekordbox app (upstream's `is_rekordbox_app_running`).
    Rekordbox,
    /// rekordbox's agent: upstream's `is_rekordbox_running` while the app
    /// is not. When both run, only [`RunningApp::Rekordbox`] is named.
    RekordboxAgent,
    /// rbxport's app (the SDK's own check: upstream has none).
    Rbxport,
}

impl RunningApp {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rekordbox => "rekordbox",
            Self::RekordboxAgent => "rekordbox_agent",
            Self::Rbxport => "rbxport",
        }
    }

    /// The program in words: the name the SDK's messages use for it (the
    /// `app_running` refusal's, `docs/library-edits.md`), so a consumer's
    /// own messages can name it the same way. Not the JSON's name
    /// ([`as_str`](Self::as_str)).
    ///
    /// ```
    /// use rbx_sdk::RunningApp;
    ///
    /// assert_eq!(RunningApp::Rekordbox.label(), "rekordbox");
    /// assert_eq!(RunningApp::RekordboxAgent.label(), "rekordbox's agent");
    /// assert_eq!(RunningApp::Rbxport.label(), "rbxport");
    /// ```
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Rekordbox => "rekordbox",
            Self::RekordboxAgent => "rekordbox's agent",
            Self::Rbxport => "rbxport",
        }
    }
}

impl fmt::Display for RunningApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A program of this user on this machine that has a library's database,
/// or one of its sidecar files, open.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Holder {
    pub pid: u32,
    /// The process's name, as the system gives it.
    pub name: String,
}

/// What the write checks found for a library
/// ([`write_checks`](super::write_checks)): the database's own sidecar
/// files (tier 1) and the programs running (tier 2). Either one refuses a
/// write unless the caller overrides the write checks
/// (`docs/library-edits.md`, *The target and the write checks*). When
/// either found something, the programs that have the file open
/// (`holders`, `docs/library.md`, *Holders*), which refuse nothing by
/// themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct WriteChecks {
    /// Tier 1: the database's own `-wal`, `-shm` and `-journal` in its
    /// folder, sorted (the in-use read's `files`). Something has it open,
    /// or stopped without closing it.
    pub sidecars: Vec<String>,
    /// Tier 2: rekordbox, its agent or rbxport running on this machine,
    /// sorted. A running program does not say which library it has open.
    pub apps_running: Vec<RunningApp>,
    /// The programs of this user on this machine that have the database or
    /// one of its sidecar files open, sorted by pid, each once: on Linux
    /// from `/proc`, on macOS from `lsof`. Looked for only when a tier
    /// found something. `[]` when none was found: the sidecar files may be
    /// orphaned, or belong to a program on another machine. `None` when
    /// they were not looked for (nothing found) or the look failed
    /// (`holders_error` says why). A holder refuses nothing by itself.
    pub holders: Option<Vec<Holder>>,
    /// Why `holders` is `None` although a tier found something: the look
    /// failed (`unreadable`; `not_found` when macOS's `lsof` is missing;
    /// `unsupported` off Linux and macOS; `internal` when it panicked).
    /// `None` when the holders were looked up, or not looked for. It
    /// refuses and allows nothing either. Missing from checks written
    /// before it: read as `None`.
    #[serde(default)]
    pub holders_error: Option<ErrorInfo>,
}

impl WriteChecks {
    /// Neither tier found anything: no sidecar file, no program running.
    /// Holders refuse nothing by themselves.
    #[must_use]
    pub fn is_clear(&self) -> bool {
        self.sidecars.is_empty() && self.apps_running.is_empty()
    }

    /// `other` added: each list merged, sorted, each name, program and
    /// holder once. Holders stay `None` only when no look found them; then
    /// the first look's failure, if any, says why. Once some are known,
    /// `holders_error` is `None`.
    #[cfg(any(test, feature = "write"))]
    pub(crate) fn merge(&mut self, other: WriteChecks) {
        self.sidecars.extend(other.sidecars);
        self.sidecars.sort();
        self.sidecars.dedup();
        self.apps_running.extend(other.apps_running);
        self.apps_running.sort();
        self.apps_running.dedup();
        if let Some(found) = other.holders {
            let holders = self.holders.get_or_insert_with(Vec::new);
            holders.extend(found);
            holders.sort();
            holders.dedup_by_key(|holder| holder.pid);
        }
        if self.holders.is_some() {
            self.holders_error = None;
        } else if self.holders_error.is_none() {
            self.holders_error = other.holders_error;
        }
    }
}

/// What [`check_library`](super::check_library) found: whether the library
/// is in use, whether it opened, and whether SQLite finds its file
/// consistent, with one verdict, `at_rest_and_intact`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LibraryCheck {
    pub schema_version: u32,
    /// The `master.db` given.
    pub source: String,
    /// **The field a head decides on.** True only when both listings of
    /// the folder ran and found nothing (`in_use` is at rest, with no
    /// `in_use_error`) and `quick_check` said `ok` (`intact`). False for
    /// anything else: in use, a folder that could not be listed, a link,
    /// a copy that did not open, any problem `quick_check` found or an
    /// error that stopped it.
    pub at_rest_and_intact: bool,
    /// The folder's two listings together, one before the copy and one
    /// after: in use when either found a name, with the names of both,
    /// sorted. `None` when it is not known: a listing failed and the other
    /// found nothing, or `master_db` is a link (`in_use_error` says why).
    pub in_use: Option<InUse>,
    /// The first listing that failed (`not_found`, `unreadable`), or
    /// `refused` for a `master_db` that is a symlink or (on unix) has more
    /// than one hard link: the listing would be of the link's folder, not
    /// the file's. The check goes on either way.
    pub in_use_error: Option<ErrorInfo>,
    /// The write checks' second tier: rekordbox, its agent or rbxport
    /// running on this machine, sorted; empty for none
    /// ([`apps_running`](super::apps_running)). Reported only: it does not
    /// change `at_rest_and_intact`, but a write is refused while it is not
    /// empty, unless the caller overrides the write checks. Missing from a
    /// check written before it: read as empty.
    #[serde(default)]
    pub apps_running: Vec<RunningApp>,
    /// Why the programs running are not known: the process check failed
    /// (`internal`), and `apps_running` is then empty. `None` when it ran.
    /// Missing from a check written before it: read as `None`.
    #[serde(default)]
    pub apps_running_error: Option<ErrorInfo>,
    /// The programs of this user on this machine that hold the database or
    /// one of its sidecar files, as in [`WriteChecks::holders`]. Looked for
    /// only when `in_use` found sidecar files (not for a program running
    /// alone): `None` otherwise, or when the look failed
    /// (`holders_error`). Not part of the verdict.
    #[serde(default)]
    pub holders: Option<Vec<Holder>>,
    /// Why `holders` is `None` although `in_use` found sidecar files, as
    /// in [`WriteChecks::holders_error`]. Missing from a check written
    /// before it: read as `None`.
    #[serde(default)]
    pub holders_error: Option<ErrorInfo>,
    /// The private copy was made, decrypted and loaded.
    pub opened: bool,
    /// Why the check stopped: when `opened` is false, why the copy did not
    /// open (`not_found`; `unreadable` for a wrong passphrase, a file too
    /// damaged to decrypt or load, a source that cannot be read or is not a
    /// file, or a temp copy that fails; `refused` for the installed library;
    /// `internal` for a failure inside the SDK or upstream); when it is
    /// true, why `quick_check` could not run. `None` when both ran.
    pub error: Option<ErrorInfo>,
    /// The live tracks. `None` when the copy did not open.
    pub tracks: Option<usize>,
    /// Live tracks whose id is not a number, which the reads cannot address
    /// ([`LibraryCopy::unaddressable_tracks`](super::LibraryCopy::unaddressable_tracks)).
    /// `None` when the copy did not open.
    pub unaddressable_tracks: Option<usize>,
    /// [`LibraryCopy::quick_check`](super::LibraryCopy::quick_check)'s
    /// lines: `["ok"]` when SQLite finds nothing wrong. `None` when it did
    /// not run, or an error stopped it.
    pub quick_check: Option<Vec<String>>,
    /// `quick_check` ran and said `ok`. `false` when it found problems, or
    /// when any SQLite error on the opened copy stopped it (`error` says
    /// which; a page that no longer decrypts is the usual cause). `None`
    /// when it did not run: the copy did not open (`error` says why; a
    /// wrong passphrase and a file too damaged to decrypt both read
    /// `unreadable`), or the check failed inside the SDK (`internal`).
    pub intact: Option<bool>,
    pub provenance: LibraryProvenance,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_check_options_default_and_validate() {
        let options = PathCheckOptions::default();
        assert!(options.stat_files);
        assert_eq!(options.prefix_depth, 2);
        assert_eq!(options.examples, 3);
        assert!(options.validate().is_ok());

        let least = PathCheckOptions {
            stat_files: false,
            prefix_depth: 1,
            examples: 0,
        };
        assert!(least.validate().is_ok(), "0 examples and depth 1 are fine");

        let bad = PathCheckOptions {
            prefix_depth: 0,
            ..PathCheckOptions::default()
        };
        let error = bad.validate().unwrap_err();
        assert!(matches!(error, LibraryError::InvalidOptions(_)), "{error}");
        assert!(error.is_usage());
        assert_eq!(
            error.to_string(),
            "invalid options: prefix_depth must be at least 1"
        );
    }

    #[test]
    fn path_states_have_their_json_names() {
        let names: Vec<serde_json::Value> = [
            PathState::Present,
            PathState::Missing,
            PathState::WrongKind,
            PathState::Error,
        ]
        .iter()
        .map(|s| serde_json::to_value(s).unwrap())
        .collect();
        assert_eq!(names, ["present", "missing", "wrong_kind", "error"]);
    }

    #[test]
    fn debug_never_prints_the_passphrase() {
        let options = LibraryOptions {
            path_map: PathMap::parse("/a=/b").unwrap(),
            passphrase: Some("hunter2-secret".into()),
        };
        let shown = format!("{options:?} {options:#?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("<redacted>"));
        assert!(shown.contains("path_map"));
        let none = format!("{:?}", LibraryOptions::default());
        assert!(none.contains("passphrase: None"), "{none}");
    }
}
