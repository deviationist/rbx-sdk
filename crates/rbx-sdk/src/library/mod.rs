//! Library reads: open a **copy** of a `master.db` and list, search and sort
//! tracks, list playlists, folders and histories, and give one track's
//! details.
//!
//! Feature `rekordbox`. The JSON shape is `docs/json-shape.md` (*Library*),
//! the rules are `docs/library.md`. The module tree and the re-exports below
//! are frozen by the contract release; slice S3 owns the other files here.

mod copy;
mod details;
mod model;
mod open;
mod playlists;
mod query;
mod tracks;

pub use copy::LibraryCopy;
pub use model::{
    AnalysisState, CueSummary, LibraryInfo, LibraryOptions, LibraryProvenance, LookupFailure,
    PlaylistKind, PlaylistNode, PlaylistRef, TrackDetails, TrackOutcome, TrackPage, TrackSummary,
};
pub use query::{SearchField, SortKey, TrackQuery, TrackSource};
