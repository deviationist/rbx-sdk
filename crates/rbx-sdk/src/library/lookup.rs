//! Lookup by local path: the reverse of the path map, then the library.
//!
//! The contract release's stubs: the signatures are final (`copy.rs` calls
//! them and is frozen), the bodies are slice F's. The rules are in
//! `docs/library.md` (*Lookup by local path*); in short, for one path:
//!
//! 1. Not UTF-8: `UnknownLocalPath` (with `covered: true`: no map could be
//!    the reason).
//! 2. `PathMap::reverse` of the path as given (it normalises; no working
//!    directory is joined) gives the candidate library paths.
//! 3. Each candidate is looked up in `LibraryCopy::rows_by_library_path`
//!    (normalised library path to rows). The distinct rows decide:
//!    - none: `UnknownLocalPath`, `covered` being
//!      `map.is_empty() || map.covers_local(path)`;
//!    - one whose index id is 0 while `unparsed_ids() > 0`:
//!      `UnaddressableTrack`;
//!    - one: its details, then the check that the details' normalised
//!      `library_path` is the key that matched (`Internal` otherwise);
//!    - more: `AmbiguousLocalPath`, ids in collection order.
//!
//! No file is touched: a local path that does not exist is still found.

use std::path::Path;

use super::copy::LibraryCopy;
use super::model::{LocalLookupFailure, LocalTrackOutcome, TrackDetails};
use crate::error::LibraryError;
use crate::version::LIBRARY_SCHEMA_VERSION;

fn not_implemented() -> LibraryError {
    LibraryError::Internal("not implemented in the contract release".into())
}

/// [`LibraryCopy::track_by_local_path`].
pub(super) fn track_by_local_path(
    copy: &LibraryCopy,
    local_path: &Path,
) -> Result<TrackDetails, LibraryError> {
    let _ = (copy, local_path);
    Err(not_implemented())
}

/// One item of [`LibraryCopy::tracks_by_local_path`]: the lookup of
/// `local_path` as an outcome. A failure carries the path as given, the
/// candidates `PathMap::reverse` gave, and the ids that matched (every one
/// when ambiguous, the one row's when unaddressable, else none).
pub(super) fn local_outcome(copy: &LibraryCopy, local_path: &Path) -> LocalTrackOutcome {
    match track_by_local_path(copy, local_path) {
        Ok(details) => LocalTrackOutcome::Found(details),
        Err(e) => LocalTrackOutcome::Failed(LocalLookupFailure {
            schema_version: LIBRARY_SCHEMA_VERSION,
            local_path: local_path.to_string_lossy().into_owned(),
            error: e.info(),
            candidates: Vec::new(),
            ids: Vec::new(),
        }),
    }
}
