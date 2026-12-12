//! Library reads: open a **copy** of a `master.db` and list, search and sort
//! tracks, list playlists, folders and histories, and give one track's
//! details.
//!
//! The library check says whether a library is in use (`in_use`: one
//! listing of its folder for the database's own SQLite sidecar files, the
//! same code as the edits' `not_at_rest` refusal) and whether its file is
//! intact (`LibraryCopy::quick_check`), and `check` does both, with the
//! open, in one outcome, and reports the programs running (`apps`).
//!
//! The write checks (`write_checks`) are what a write call finds before it
//! writes: the database's sidecar files (`in_use`) and rekordbox, its agent
//! or rbxport running on this machine (`apps`, `apps_running`). Either one
//! refuses a write unless its options override the write checks. When one
//! finds something, the programs that have the file open are named
//! (`holders`: `/proc` on Linux, `lsof` on macOS); they refuse nothing by
//! themselves.
//!
//! With a path map it also says whether each track's path was mapped, finds
//! a track from its local path, and checks which library prefixes the map
//! covers and whether the mapped files are there.
//!
//! For an edit form and a file picker it gives the lists the edits accept:
//! the library's key names (`LibraryCopy::key_names`) and colours
//! (`LibraryCopy::colors`), and whether `add_track` imports a file's format
//! (`is_importable`). And the My Tag catalog (`LibraryCopy::my_tags`), which
//! also names the tags each track's details carry (`TrackDetails::my_tags`).
//! And the artwork: each track's details carry its artwork path
//! (`TrackDetails::artwork_path`), and `check_artwork_image` makes the
//! checks an artwork edit makes on its image, as a read (`artwork_image`).
//! And the cues: a track's cue list (`LibraryCopy::cues`), one cue by its
//! id (`LibraryCopy::cue`), the hot cue picker's colours
//! (`hot_cue_colors`), and the checks a cue edit makes before it writes, as
//! a read (`LibraryCopy::check_cue_change`, `cues`).
//!
//! Feature `rekordbox`. The JSON shape is `docs/json-shape.md` (*Library*),
//! the rules are `docs/library.md`. The module tree and the re-exports below
//! are frozen by the contract release (path mapping, C0): slice F owns
//! `tracks.rs` and `lookup.rs`, slice PC owns `paths.rs`.
//!
//! The share check (`share_check`) is the share guard of the writes that
//! write into a copy's share folder, as a read: the folder, and each folder
//! upstream writes through, is a plain folder (one listing and stats).
//!
//! `edit` holds the library edits, adding a track to a library copy
//! (`add_track`), editing one field of a track (`edit_track`) and removing
//! tracks from the collection (`delete_tracks`), each feature `write`, and
//! their read-only read-back. The contract is `docs/library-edits.md`.
//! It also holds the My Tag edit of one track (`edit_my_tags`, feature
//! `write`), Reload Tag of one track (`reload_tags`, feature `write`), the
//! playlist tree's edit (`edit_playlist`, feature `write`) and the cue edit
//! (`edit_cue`, feature `write`), whose checks are `cues`' own.

mod apps;
mod artwork_image;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use apps::stand_in as apps_stand_in;
mod check;
mod copy;
mod cues;
mod details;
mod edit;
mod holders;
mod importable;
mod in_use;
mod lookup;
mod model;
mod my_tags;
mod open;
pub(crate) use in_use::folder_of;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use open::refuse_installed;
pub(crate) use open::{detect_installed, guard};
mod paths;
mod playlists;
mod query;
mod share_check;
mod tracks;

pub use apps::apps_running;
pub use artwork_image::{
    check_artwork_image, ArtworkFormat, ArtworkImage, ArtworkImageReason, ArtworkImageRefusal,
    MAX_ARTWORK_BYTES,
};
pub use check::check_library;
pub use copy::LibraryCopy;
pub use cues::hot_cue_colors;
#[cfg(feature = "write")]
pub use edit::edit_cue;
#[cfg(feature = "write")]
pub use edit::edit_my_tags;
#[cfg(feature = "write")]
pub use edit::edit_playlist;
#[cfg(feature = "write")]
pub use edit::reload_tags;
#[cfg(feature = "write")]
pub use edit::{add_track, delete_tracks, edit_track};
pub use edit::{
    summarize_analysis, AddFailure, AddOutcome, AddRefusal, AddRefusalReason, AddTrackOptions,
    Added, AnalysedKey, AnalysisFileSummary, AnalysisFilesSummary, DeleteFailure, DeleteOutcome,
    DeleteRefusal, DeleteRefusalReason, DeleteTracksOptions, Deleted, DeletedTrack, EditFailure,
    EditField, EditOutcome, EditRefusal, EditRefusalReason, EditTrackOptions, Edited, FieldEdit,
    FieldValue, FolderSpelling, KeyNote, KeyNoteReason, PairUsed, RowSnapshot, SpellingNote,
    TableDump, WrittenFile,
};
pub use edit::{
    BeatLoop, CueChange, CueCheck, CueEdited, CueFailure, CueOp, CueOutcome, CuePad, CueRefusal,
    CueRefusalReason, CueTrack, EditCueOptions, PadShift,
};
pub use edit::{
    DeletedPlaylist, EditPlaylistOptions, EditedPlaylist, NewPlaylistKind, PlaylistChange,
    PlaylistEdited, PlaylistFailure, PlaylistOp, PlaylistOutcome, PlaylistRefusal,
    PlaylistRefusalReason, PlaylistValue,
};
pub use edit::{MyTagEdit, MyTagOp, MyTagsEdited, MyTagsFailure, MyTagsOutcome, MyTagsRefusal};
pub use edit::{
    NewLookupRow, ReloadChange, ReloadCover, ReloadFailure, ReloadOutcome, ReloadRefusal, Reloaded,
};
pub use importable::is_importable;
pub use in_use::{library_in_use, write_checks};
pub use model::{
    AnalysisState, ColorChoice, CueInfo, CueInfoKind, CueSummary, FileCounts, FileExample, Holder,
    HotCueColor, InUse, LibraryCheck, LibraryInfo, LibraryOptions, LibraryProvenance,
    LocalLookupFailure, LocalTrackOutcome, LookupFailure, MyTag, MyTagCategory, MyTagRef,
    PairReport, PathCheckOptions, PathReport, PathState, PlaylistKind, PlaylistNode, PlaylistRef,
    RunningApp, SharedLocalPath, TrackDetails, TrackOutcome, TrackPage, TrackPath, TrackSummary,
    UnmappedPrefix, WriteChecks,
};
pub use query::{SearchField, SortKey, TrackQuery, TrackSource};
pub use share_check::{share_check, ShareProblem, ShareReason};
