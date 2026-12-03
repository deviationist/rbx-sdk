//! The path check: which library prefixes the path map covers, and whether
//! the mapped files are there. Stat only: no file or folder is opened.
//!
//! The contract release's stub: the signature is final (`copy.rs` calls it
//! and is frozen), the body is slice PC's. The rules are in
//! `docs/library.md` (*Path check*).

use super::copy::LibraryCopy;
use super::model::{PathCheckOptions, PathReport};
use crate::error::LibraryError;

/// [`LibraryCopy::check_paths`].
pub(super) fn check_paths(
    copy: &LibraryCopy,
    options: &PathCheckOptions,
) -> Result<PathReport, LibraryError> {
    let _ = (copy, options);
    Err(LibraryError::Internal(
        "not implemented in the contract release".into(),
    ))
}
