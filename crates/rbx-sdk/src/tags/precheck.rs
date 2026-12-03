//! `write_precheck`: every cheap check before a write, in one place.
//!
//! The contract is in `docs/plans/phase-2-tags-library.md` (*`write_precheck`*).
//! In order, the first failing check decides: not an MP3, AIFF or FLAC by
//! content, or ID3v2.2 -> `unsupported_format`; cannot be opened for writing,
//! or the folder is not writable for this user -> `read_only`; more than one
//! link -> `hard_links`; the owner rule fails -> `foreign_owner`; a `user.*`
//! or `com.apple.*` attribute -> `extended_attributes` (`system.*` never
//! refuses). Otherwise `Yes` with the tag kind (no tag counts as `id3v2.4`
//! for MP3 and AIFF). Cheap only: no full tag parse.
//!
//! Owned by slice S1 from here on; S2 calls it.

use std::path::Path;

use super::model::{RefusalReason, Writable};

/// Whether a write to `path` would be accepted, for this user, here.
///
/// **Stub** in the contract release: answers `unsupported_format` for every
/// file. S1 implements it, with the pure `owner_ok` function beside it.
#[must_use]
pub(crate) fn write_precheck(path: &Path) -> Writable {
    let _ = path;
    Writable::No {
        reason: RefusalReason::UnsupportedFormat,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_refuses_everything_as_unsupported() {
        assert_eq!(
            write_precheck(Path::new("a.mp3")),
            Writable::No {
                reason: RefusalReason::UnsupportedFormat
            }
        );
    }
}
