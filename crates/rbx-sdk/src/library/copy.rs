//! `LibraryCopy`: a private temp copy of a `master.db`, opened read-only.
//! Owned by slice S3 from here on (`src/library/**` except `mod.rs`,
//! `model.rs` and `query.rs`).
//!
//! The copy rule lives in `docs/library.md`: the file given is only ever read
//! as bytes; the library is opened on a private copy (with any `-wal`, `-shm`
//! and `-journal` beside it), because a read-only open of a database with a
//! hot journal escalates to a recovery open that must never reach a file we
//! were handed. The installed library is refused.

use std::path::Path;

use super::model::{
    LibraryInfo, LibraryOptions, LibraryProvenance, PlaylistNode, TrackDetails, TrackOutcome,
    TrackPage,
};
use super::query::TrackQuery;
use crate::error::LibraryError;
use crate::version::LIBRARY_SCHEMA_VERSION;

const NOT_IMPLEMENTED: &str = "not implemented in the contract release";

/// A library copy. **Stub** in the contract release: `open` always fails, so
/// no value exists. S3 fills in the fields (temp dir, open `rbl_db::Library`,
/// `rbl_index::Library`, options).
#[derive(Debug)]
pub struct LibraryCopy {
    source: String,
}

impl LibraryCopy {
    /// Copies `source` (and any `-wal`, `-shm`, `-journal` beside it) into a
    /// private temp folder and opens that copy read-only. Refuses the
    /// installed library.
    pub fn open(source: &Path, options: &LibraryOptions) -> Result<Self, LibraryError> {
        let _ = (source, options);
        Err(LibraryError::Internal(NOT_IMPLEMENTED.into()))
    }

    /// Counts of what the library holds.
    #[must_use]
    pub fn info(&self) -> LibraryInfo {
        LibraryInfo {
            schema_version: LIBRARY_SCHEMA_VERSION,
            source: self.source.clone(),
            tracks: 0,
            playlists: 0,
            folders: 0,
            smart_playlists: 0,
            histories: 0,
            provenance: LibraryProvenance::current(),
        }
    }

    /// One page of tracks: search, sort and paging as `query` says.
    pub fn tracks(&self, query: &TrackQuery) -> Result<TrackPage, LibraryError> {
        let _ = query;
        Err(LibraryError::Internal(NOT_IMPLEMENTED.into()))
    }

    /// One track's details.
    pub fn track(&self, id: &str) -> Result<TrackDetails, LibraryError> {
        let _ = id;
        Err(LibraryError::Internal(NOT_IMPLEMENTED.into()))
    }

    /// [`Self::track`] for many ids, in input order, never stopping at an
    /// unknown one.
    pub fn tracks_by_id<'a>(
        &'a self,
        ids: &'a [String],
    ) -> impl Iterator<Item = TrackOutcome> + 'a {
        ids.iter().map(|id| match self.track(id) {
            Ok(details) => TrackOutcome::Found(details),
            Err(e) => TrackOutcome::Failed(super::model::LookupFailure {
                schema_version: LIBRARY_SCHEMA_VERSION,
                id: id.clone(),
                error: e.info(),
            }),
        })
    }

    /// The playlist tree, depth first, siblings by position.
    #[must_use]
    pub fn playlists(&self, with_tracks: bool) -> Vec<PlaylistNode> {
        let _ = with_tracks;
        Vec::new()
    }

    /// The history tree, depth first, siblings by position.
    #[must_use]
    pub fn histories(&self, with_tracks: bool) -> Vec<PlaylistNode> {
        let _ = with_tracks;
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_does_not_open() {
        let err =
            LibraryCopy::open(Path::new("master.db"), &LibraryOptions::default()).unwrap_err();
        assert!(matches!(err, LibraryError::Internal(_)));
    }
}
