//! Lookup by local path: the reverse of the path map, then the library.
//!
//! The signatures are final (`copy.rs` calls them and is frozen). The rules are in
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
//!    - one whose index id is 0 while `unaddressable_tracks() > 0`:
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
use crate::path_map::normalize;
use crate::version::LIBRARY_SCHEMA_VERSION;

/// A failed lookup with what the outcome line reports besides the error.
struct Failure {
    error: LibraryError,
    candidates: Vec<String>,
    ids: Vec<String>,
}

impl Failure {
    fn plain(error: LibraryError, candidates: Vec<String>) -> Self {
        Self {
            error,
            candidates,
            ids: Vec::new(),
        }
    }
}

fn lookup(copy: &LibraryCopy, local_path: &Path) -> Result<TrackDetails, Failure> {
    let given = local_path.to_string_lossy().into_owned();
    let map = &copy.options.path_map;
    let Some(text) = local_path.to_str() else {
        return Err(Failure::plain(
            LibraryError::UnknownLocalPath {
                path: given,
                covered: true,
            },
            Vec::new(),
        ));
    };
    let candidates = map.reverse(text);
    let fail = |error| Failure::plain(error, candidates.clone());
    let by_path = copy.rows_by_library_path().map_err(fail)?;
    // Distinct rows in collection order, each with the key that matched.
    let mut found: Vec<(u32, &str)> = Vec::new();
    for key in &candidates {
        for &row in by_path.get(key).map_or(&[][..], Vec::as_slice) {
            if !found.iter().any(|&(r, _)| r == row) {
                found.push((row, key));
            }
        }
    }
    found.sort_by_key(|&(row, _)| row);
    let ids_of = |rows: &[(u32, &str)]| -> Vec<String> {
        rows.iter()
            .map(|&(row, _)| copy.index.ids[row as usize].to_string())
            .collect()
    };
    match found.as_slice() {
        [] => Err(fail(LibraryError::UnknownLocalPath {
            covered: map.is_empty() || map.covers_local(text),
            path: given,
        })),
        &[(row, key)] => {
            let id = copy.index.ids[row as usize];
            if id == 0 && copy.unaddressable_tracks() > 0 {
                return Err(Failure {
                    error: LibraryError::UnaddressableTrack { path: given },
                    candidates: candidates.clone(),
                    ids: ids_of(&found),
                });
            }
            let details = copy.track_details(&id.to_string()).map_err(fail)?;
            if normalize(&details.summary.library_path) != key {
                return Err(fail(LibraryError::Internal(format!(
                    "the track at local path `{given}` read back a different library path"
                ))));
            }
            Ok(details)
        }
        many => Err(Failure {
            error: LibraryError::AmbiguousLocalPath {
                path: given,
                ids: ids_of(many),
            },
            candidates: candidates.clone(),
            ids: ids_of(many),
        }),
    }
}

/// [`LibraryCopy::track_by_local_path`].
pub(super) fn track_by_local_path(
    copy: &LibraryCopy,
    local_path: &Path,
) -> Result<TrackDetails, LibraryError> {
    lookup(copy, local_path).map_err(|f| f.error)
}

/// One item of [`LibraryCopy::tracks_by_local_path`]: the lookup of
/// `local_path` as an outcome. A failure carries the path as given, the
/// candidates `PathMap::reverse` gave, and the ids that matched (every one
/// when ambiguous, the one row's when unaddressable, else none).
pub(super) fn local_outcome(copy: &LibraryCopy, local_path: &Path) -> LocalTrackOutcome {
    match lookup(copy, local_path) {
        Ok(details) => LocalTrackOutcome::Found(details),
        Err(f) => LocalTrackOutcome::Failed(LocalLookupFailure {
            schema_version: LIBRARY_SCHEMA_VERSION,
            local_path: local_path.to_string_lossy().into_owned(),
            error: f.error.info(),
            candidates: f.candidates,
            ids: f.ids,
        }),
    }
}
