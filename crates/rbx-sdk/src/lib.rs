//! Headless analysis on the Rekordbox library crates: BPM and beat grid, key
//! and waveform, as stable serde types.
//!
//! Call [`analyze_file`], [`analyze_files`] or [`analyze_samples`] with
//! [`AnalyzeOptions`]. The JSON shape is described in `docs/json-shape.md`.
//!
//! With the cargo feature `rekordbox` (off by default; it builds `SQLCipher`),
//! the `tags` module reads audio-file tags (and the musical key in a file's
//! tag, `read_key`) and the `library` module reads a copy of a `master.db`
//! and checks a library (`check_library`: in use, and intact). The write
//! checks (`write_checks`) say what a library edit would find before it
//! writes: the database's own SQLite sidecar files, and rekordbox, its agent
//! or rbxport running (`apps_running`), and, when either finds something,
//! the programs that have the file open (`holders`); the share check
//! (`share_check`) checks a copy's share folder as a write into it does.
//! For an edit form and a file picker it lists what the edits accept: the
//! key names and colours of a library copy, and whether an add imports a
//! file's format (`is_importable`). A copy also lists a track's cues
//! (`LibraryCopy::cues`), gives one cue by its id (`LibraryCopy::cue`) and
//! checks a cue change as a cue edit would (`LibraryCopy::check_cue_change`),
//! reads only; `hot_cue_colors` lists the colours a hot cue takes.
//! Everything that can write sits behind a second feature, `write` (off by
//! default, not implied by `rekordbox`), and every write call also needs
//! [`AccessMode::ReadWrite`] in its options: see `docs/access.md`.
//!
//! The one tag the SDK writes is the musical key (`write_key`, `swap_key`,
//! feature `write`), through upstream's key-tag writer, as rekordbox's "Write
//! the value to the ID3 tag" does (`docs/tags.md`).
//!
//! [`path_map`] has the library-path to local-path map ([`PathMap`]), in
//! both directions, and the lexical normaliser ([`normalize`]) every path
//! comparison uses. It needs no feature.
//!
//! The library edits, adding a track to a library copy (`add_track`),
//! editing one field of a track (`edit_track`), removing tracks from the
//! collection (`delete_tracks`) and editing the playlist tree
//! (`edit_playlist`), need `write` as well; their options, outcome and
//! read-back types need `rekordbox` only (`docs/library-edits.md`).
//! So do the My Tag edit of one track (`edit_my_tags`), Reload Tag of
//! one track (`reload_tags`) and the cue edit (`edit_cue`: one change to a
//! track's hot cues and memory cues, addressed by the track or the cue).
//!
//! The `usb` module (feature `rekordbox`) is USB export to a folder: the
//! app's export selection for playlist and track ids (`ExportRequest`),
//! and its preview (`LibraryCopy::preview_export`), a read that writes
//! nothing; with `write`, the export itself (`export_to_folder`), its
//! options, progress and outcome types needing `rekordbox` only
//! (`docs/usb-export.md`).

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![allow(clippy::missing_errors_doc)]

mod access;
mod analyze;
mod error;
#[cfg(any(test, feature = "rekordbox"))]
mod fnv;
#[cfg(feature = "rekordbox")]
pub mod library;
mod model;
mod options;
pub mod path_map;
mod run;
#[cfg(any(test, feature = "rekordbox"))]
mod sha256;
#[cfg(feature = "rekordbox")]
pub mod tags;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(feature = "rekordbox")]
pub mod usb;
mod version;

pub use access::AccessMode;
pub use analyze::{analyze_file, analyze_files, analyze_samples};
pub use error::{AnalyzeError, ErrorInfo, ErrorKind};
#[cfg(feature = "rekordbox")]
pub use error::{LibraryError, TagError};
#[cfg(feature = "write")]
pub use library::edit_cue;
#[cfg(feature = "write")]
pub use library::edit_my_tags;
#[cfg(feature = "write")]
pub use library::edit_playlist;
#[cfg(feature = "write")]
pub use library::reload_tags;
#[cfg(feature = "write")]
pub use library::{add_track, delete_tracks, edit_track};
#[cfg(feature = "rekordbox")]
pub use library::{
    apps_running, check_library, is_importable, library_in_use, write_checks, ColorChoice,
    FileCounts, FileExample, Holder, InUse, LibraryCheck, LibraryCopy, LibraryInfo, LibraryOptions,
    LocalLookupFailure, LocalTrackOutcome, MyTag, MyTagCategory, MyTagRef, PairReport,
    PathCheckOptions, PathReport, PathState, PlaylistNode, RunningApp, SearchField,
    SharedLocalPath, SortKey, TrackDetails, TrackOutcome, TrackPage, TrackPath, TrackQuery,
    TrackSource, TrackSummary, UnmappedPrefix, WriteChecks,
};
#[cfg(feature = "rekordbox")]
pub use library::{
    check_artwork_image, ArtworkFormat, ArtworkImage, ArtworkImageReason, ArtworkImageRefusal,
    MAX_ARTWORK_BYTES,
};
#[cfg(feature = "rekordbox")]
pub use library::{
    hot_cue_colors, BeatLoop, CueChange, CueCheck, CueEdited, CueFailure, CueInfo, CueInfoKind,
    CueOp, CueOutcome, CuePad, CueRefusal, CueRefusalReason, CueTrack, EditCueOptions, HotCueColor,
    PadShift,
};
#[cfg(feature = "rekordbox")]
pub use library::{share_check, ShareProblem, ShareReason};
#[cfg(feature = "rekordbox")]
pub use library::{
    summarize_analysis, AddFailure, AddOutcome, AddRefusal, AddRefusalReason, AddTrackOptions,
    Added, AnalysedKey, AnalysisFileSummary, AnalysisFilesSummary, DeleteFailure, DeleteOutcome,
    DeleteRefusal, DeleteRefusalReason, DeleteTracksOptions, Deleted, DeletedTrack, EditFailure,
    EditField, EditOutcome, EditRefusal, EditRefusalReason, EditTrackOptions, Edited, FieldEdit,
    FieldValue, FolderSpelling, KeyNote, KeyNoteReason, PairUsed, RowSnapshot, SpellingNote,
    WrittenFile,
};
#[cfg(feature = "rekordbox")]
pub use library::{
    DeletedPlaylist, EditPlaylistOptions, EditedPlaylist, NewPlaylistKind, PlaylistChange,
    PlaylistEdited, PlaylistFailure, PlaylistOp, PlaylistOutcome, PlaylistRefusal,
    PlaylistRefusalReason, PlaylistValue,
};
#[cfg(feature = "rekordbox")]
pub use library::{MyTagEdit, MyTagOp, MyTagsEdited, MyTagsFailure, MyTagsOutcome, MyTagsRefusal};
#[cfg(feature = "rekordbox")]
pub use library::{
    NewLookupRow, ReloadChange, ReloadCover, ReloadFailure, ReloadOutcome, ReloadRefusal, Reloaded,
};
pub use model::{
    AudioInfo, BpmGrid, FileAnalysis, FileFailure, FileOutcome, GridBeat, KeyResult, Mode,
    Provenance, StepOutcome, TempoSegment, WaveformResult,
};
pub use options::{AnalyzeOptions, Preset, Step, StepSet};
pub use path_map::{is_cwd_relative, normalize, LibraryPathFor, MappedPath, PathMap, PathMapError};
/// Re-exported so a consumer can write `T: Serialize` bounds (every result
/// type implements it) without a `serde` dependency of its own.
pub use serde::Serialize;
#[cfg(feature = "rekordbox")]
pub use tags::{
    read_artwork, read_key, read_tags, read_tags_files, KeyRead, KeyReadOutcome, KeyRefusal,
    KeyRefusalReason, KeySkipped, KeyWriteOptions, KeyWriteOutcome, KeyWritten, TagField,
    TagsOutcome, TagsRead,
};
#[cfg(feature = "write")]
pub use tags::{swap_key, write_key};
#[cfg(feature = "write")]
pub use usb::export_to_folder;
#[cfg(feature = "rekordbox")]
pub use usb::{
    read_folder, verify_folder, FolderInfo, FolderLibraries, FolderPlaylist, FolderSelected,
    FolderVerify,
};
#[cfg(feature = "rekordbox")]
pub use usb::{
    ChangeState, CheckState, ExportCancelled, ExportFailed, ExportOutcome, ExportProgress,
    ExportRefused, ExportToFolderOptions, ExportWarning, ExportedToFolder, FolderChanges,
    LeftoverState, ReadBack, ReadBackCheck, ReadBackProblem, SkippedTrack,
};
#[cfg(feature = "rekordbox")]
pub use usb::{
    ExportMode, ExportPreview, ExportRefusal, ExportRefusalReason, ExportRequest, FolderState,
    FolderWriter, MissingAudio, MissingPlaylist, PreviewCounts, PreviewFolder, PreviewSelection,
    PreviewSpace, PreviewVerdict, SelectedPlaylist, SelectedTrack, SelectionOrigin,
};
pub use version::{
    EDIT_SCHEMA_VERSION, LIBRARY_SCHEMA_VERSION, SCHEMA_VERSION, SDK_VERSION, TAGS_SCHEMA_VERSION,
    UPSTREAM_TAG, USB_SCHEMA_VERSION,
};
