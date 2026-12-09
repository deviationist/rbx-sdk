//! Library edits: adding a track to a library copy, editing one field of a
//! track or its My Tags, removing tracks from the collection and editing
//! the playlist tree, and the read-back that checks them. The contract is
//! `docs/library-edits.md`; the JSON shape is `docs/json-shape.md`
//! (*Edits*).
//!
//! The module tree: `model` (the types), `names` (key notation, spelling,
//! duplicates), `read` and `summary` (read-only) are built with the feature
//! `rekordbox`; `target` (the target guard the edits share, which writes
//! nothing), `add` (`add_track`), `anlz_write` (the analysis files),
//! `track_edit` (`edit_track`), `artwork` (the artwork edit's private image
//! copy, listing and file read-back) and `delete` (`delete_tracks`) only
//! with `write`, and the last five hold every write site of the edit
//! surface.
//! `my_tags` (`edit_my_tags`, a track's My Tags), `reload`
//! (`reload_tags`, Reload Tag from a track's own file) and `playlist`
//! (`edit_playlist`, the playlist tree) are built only with `write` too and
//! hold those calls' write sites, as `cue` (`edit_cue`, one change to a
//! track's cues) does its.

#[cfg(feature = "write")]
mod add;
#[cfg(feature = "write")]
mod anlz_write;
#[cfg(feature = "write")]
mod artwork;
#[cfg(feature = "write")]
mod cue;
#[cfg(feature = "write")]
mod delete;
mod model;
#[cfg(feature = "write")]
mod my_tags;
mod names;
#[cfg(feature = "write")]
mod playlist;
pub(crate) mod read;
#[cfg(feature = "write")]
mod reload;
mod summary;
#[cfg(feature = "write")]
mod target;
#[cfg(feature = "write")]
mod track_edit;

#[cfg(feature = "write")]
pub use add::add_track;
#[cfg(feature = "write")]
pub use cue::edit_cue;
#[cfg(feature = "write")]
pub use delete::delete_tracks;
pub use model::{
    AddFailure, AddOutcome, AddRefusal, AddRefusalReason, AddTrackOptions, Added, AnalysedKey,
    AnalysisFileSummary, AnalysisFilesSummary, DeleteFailure, DeleteOutcome, DeleteRefusal,
    DeleteRefusalReason, DeleteTracksOptions, Deleted, DeletedTrack, EditFailure, EditField,
    EditOutcome, EditRefusal, EditRefusalReason, EditTrackOptions, Edited, FieldEdit, FieldValue,
    FolderSpelling, KeyNote, KeyNoteReason, PairUsed, RowSnapshot, SpellingNote, TableDump,
    WrittenFile,
};
pub use model::{
    BeatLoop, CueChange, CueCheck, CueEdited, CueFailure, CueOp, CueOutcome, CuePad, CueRefusal,
    CueRefusalReason, CueTrack, EditCueOptions, PadShift,
};
pub use model::{
    DeletedPlaylist, EditPlaylistOptions, EditedPlaylist, NewPlaylistKind, PlaylistChange,
    PlaylistEdited, PlaylistFailure, PlaylistOp, PlaylistOutcome, PlaylistRefusal,
    PlaylistRefusalReason, PlaylistValue,
};
pub use model::{MyTagEdit, MyTagOp, MyTagsEdited, MyTagsFailure, MyTagsOutcome, MyTagsRefusal};
pub use model::{
    NewLookupRow, ReloadChange, ReloadCover, ReloadFailure, ReloadOutcome, ReloadRefusal, Reloaded,
};
#[cfg(feature = "write")]
pub use my_tags::edit_my_tags;
pub(crate) use names::trimmed_by_the_app;
#[cfg(feature = "write")]
pub use playlist::edit_playlist;
#[cfg(feature = "write")]
pub use reload::reload_tags;
pub use summary::summarize_analysis;
#[cfg(feature = "write")]
pub use track_edit::edit_track;
