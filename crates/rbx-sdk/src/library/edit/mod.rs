//! Library edits: adding a track to a library copy, and the read-back that
//! checks it. The contract is `docs/library-edits.md`; the JSON shape is
//! `docs/json-shape.md` (*Edits*).
//!
//! The module tree: `model` (the types), `names` (key notation, spelling,
//! duplicates), `read` and `summary` (read-only) are built with the feature
//! `rekordbox`; `add` (`add_track`) and `anlz_write` (the analysis files)
//! only with `write`, and they hold every write site of the edit surface.

#[cfg(feature = "write")]
mod add;
#[cfg(feature = "write")]
mod anlz_write;
mod model;
mod names;
pub(crate) mod read;
mod summary;

#[cfg(feature = "write")]
pub use add::add_track;
pub use model::{
    AddFailure, AddOutcome, AddRefusal, AddRefusalReason, AddTrackOptions, Added, AnalysedKey,
    AnalysisFileSummary, AnalysisFilesSummary, FolderSpelling, KeyNote, KeyNoteReason, PairUsed,
    RowSnapshot, SpellingNote, TableDump, WrittenFile,
};
pub use summary::summarize_analysis;
