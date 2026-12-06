//! The library check (`docs/library.md`, *Library check*): is a library
//! in use, does it open, and is its file consistent, in one call and one
//! serialisable outcome. Read only: it lists the folder, then opens a
//! private copy as every library read does.

use std::path::Path;

use super::copy::LibraryCopy;
use super::in_use::library_in_use;
use super::model::{LibraryCheck, LibraryOptions, LibraryProvenance};
use crate::error::LibraryError;
use crate::version::LIBRARY_SCHEMA_VERSION;

/// Checks the library at `master_db`, in this order, and says what each
/// step found:
///
/// 1. **In use**: [`library_in_use`], one listing of the folder. First, so
///    that it is taken before the open copies anything, and before any
///    stat (as the edits' guard does): what it says is the folder as the
///    copy began. A folder that cannot be listed is reported
///    (`in_use_error`) and the check goes on.
/// 2. **Open**: [`LibraryCopy::open`] with `options` (its passphrase; the
///    path map plays no part): the private copy, decrypted and loaded,
///    which also gives the track counts. The installed library is refused
///    here, as every read refuses it, and the check stops (`opened`
///    false, `error`).
/// 3. **Intact**: [`LibraryCopy::quick_check`] on that copy. `intact` is
///    whether it said `ok`; any SQLite error on the copy that stops the
///    check itself is `intact: false` with the `error` (a page that no
///    longer decrypts is the usual cause).
///
/// The open goes ahead for a library in use: reading one is safe (the
/// source is only ever read as bytes, `docs/library.md`, *The copy rule*),
/// but a copy taken while something writes may be torn. So a library in
/// use is reported beside the integrity result, never instead of it: a
/// failed open, or `quick_check` problems, on a library in use may be the
/// copy's, not the library's; a head says so and checks again at rest.
///
/// Never fails as a call: every failure is in the outcome. Nothing is
/// written but the private copy's temp folder, removed before it returns.
#[must_use]
pub fn check_library(master_db: &Path, options: &LibraryOptions) -> LibraryCheck {
    let (in_use, in_use_error) = match library_in_use(master_db) {
        Ok(found) => (Some(found), None),
        Err(e) => (None, Some(e.info())),
    };
    let mut check = LibraryCheck {
        schema_version: LIBRARY_SCHEMA_VERSION,
        source: master_db.display().to_string(),
        in_use,
        in_use_error,
        opened: false,
        error: None,
        tracks: None,
        unaddressable_tracks: None,
        quick_check: None,
        intact: None,
        provenance: LibraryProvenance::current(),
    };
    let copy = match LibraryCopy::open(master_db, options) {
        Ok(copy) => copy,
        Err(e) => {
            check.error = Some(e.info());
            return check;
        }
    };
    check.opened = true;
    check.tracks = Some(copy.info().tracks);
    check.unaddressable_tracks = Some(copy.unaddressable_tracks());
    match copy.quick_check() {
        Ok(lines) => {
            check.intact = Some(lines == ["ok"]);
            check.quick_check = Some(lines);
        }
        Err(e) => {
            // Any SQLite error on the copy (`Unreadable`) is `intact: false`:
            // it opened with this passphrase, so the usual cause is a page
            // that no longer decrypts. A panic caught in the call
            // (`Internal`) says nothing about the file.
            check.intact = matches!(e, LibraryError::Unreadable(_)).then_some(false);
            check.error = Some(e.info());
        }
    }
    check
}
