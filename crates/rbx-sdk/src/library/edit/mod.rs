//! Library edits: adding a track to a library copy and editing one field of
//! a track, and the read-back that checks them. The contract is
//! `docs/library-edits.md`; the JSON shape is `docs/json-shape.md`
//! (*Edits*).
//!
//! The module tree: `model` (the types), `names` (key notation, spelling,
//! duplicates), `read` and `summary` (read-only) are built with the feature
//! `rekordbox`; `target` (the target guard the edits share, which writes
//! nothing), `add` (`add_track`), `anlz_write` (the analysis files) and
//! `track_edit` (`edit_track`) only with `write`, and the last three hold
//! every write site of the edit surface.

#[cfg(feature = "write")]
mod add;
#[cfg(feature = "write")]
mod anlz_write;
mod model;
mod names;
pub(crate) mod read;
mod summary;
#[cfg(feature = "write")]
mod target;
#[cfg(feature = "write")]
mod track_edit;

#[cfg(feature = "write")]
pub use add::add_track;
pub use model::{
    AddFailure, AddOutcome, AddRefusal, AddRefusalReason, AddTrackOptions, Added, AnalysedKey,
    AnalysisFileSummary, AnalysisFilesSummary, EditFailure, EditField, EditOutcome, EditRefusal,
    EditRefusalReason, EditTrackOptions, Edited, FieldEdit, FieldValue, FolderSpelling, KeyNote,
    KeyNoteReason, PairUsed, RowSnapshot, SpellingNote, TableDump, WrittenFile,
};
pub use summary::summarize_analysis;
#[cfg(feature = "write")]
pub use track_edit::edit_track;
