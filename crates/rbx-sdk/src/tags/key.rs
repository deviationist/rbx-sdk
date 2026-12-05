//! The musical key in an audio file's own tag, through upstream's key-tag
//! writer (`rbl_db::key_tag`): the one tag rekordbox writes into a file, with
//! Preferences > Analysis > Key Analysis > "Write the value to the ID3 tag".
//!
//! Reading ([`read_key`]) needs `rekordbox` only; writing (`write_key`,
//! `swap_key`, in `tags::write`) needs `write` as well. Nothing here writes.
//! The rules are `docs/tags.md` (*The key tag*), the JSON shape
//! `docs/json-shape.md` (*Key tag*).

use std::path::Path;

use rbl_db::key_tag::KeyTagError;

use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind};
use crate::model::FileFailure;
use crate::tags::model::{KeyRead, KeyReadOutcome};
use crate::version::TAGS_SCHEMA_VERSION;

/// Options for a key write (`write_key`, `swap_key`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyWriteOptions {
    /// Whether the call may write. Read-only by default: a key write needs
    /// [`AccessMode::ReadWrite`] here **and** the `write` feature. Read-only
    /// refuses before anything is looked at (`docs/access.md`).
    pub access: AccessMode,
}

/// The key the file's tag holds, read by upstream's `read_key`: `TKEY` in an
/// MP3's `ID3v2` tag or an AIFF's `ID3 ` chunk, the first `INITIALKEY` in a
/// FLAC's Vorbis comment. `key` is `None` for a file without one and for a
/// format with no key tag (M4A, WAV, anything else). Opens the file for
/// reading only.
#[must_use]
pub fn read_key(path: &Path) -> KeyReadOutcome {
    match rbl_db::key_tag::read_key(path) {
        Ok(key) => KeyReadOutcome::Read(KeyRead {
            schema_version: TAGS_SCHEMA_VERSION,
            path: path.to_string_lossy().into_owned(),
            key,
        }),
        Err(e) => {
            let mut failed = failure(path, &e);
            // Upstream's format probe reports a missing file as a tag error;
            // the shared rule calls it `not_found`.
            if matches!(e, KeyTagError::Tag(_)) && path.try_exists().is_ok_and(|there| !there) {
                failed.error.kind = ErrorKind::NotFound;
            }
            KeyReadOutcome::Failed(failed)
        }
    }
}

/// An upstream key-tag error as a failure: a missing file is `not_found`,
/// any other I/O error and a tag that cannot be read are `unreadable`, and a
/// replacement that did not check out is `internal` (upstream's failure; the
/// file is unchanged).
pub(crate) fn failure(path: &Path, error: &KeyTagError) -> FileFailure {
    let (kind, message) = match error {
        KeyTagError::Io(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (ErrorKind::NotFound, format!("io error: {e}"))
        }
        KeyTagError::Io(e) => (ErrorKind::Unreadable, format!("io error: {e}")),
        KeyTagError::Tag(_) => (ErrorKind::Unreadable, error.to_string()),
        KeyTagError::Verify(_) => (ErrorKind::Internal, error.to_string()),
    };
    FileFailure {
        schema_version: TAGS_SCHEMA_VERSION,
        path: path.to_string_lossy().into_owned(),
        error: ErrorInfo { kind, message },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_have_the_shared_kinds() {
        let p = Path::new("a.mp3");
        let io = |k: std::io::ErrorKind| KeyTagError::Io(k.into());
        let cases = [
            (io(std::io::ErrorKind::NotFound), ErrorKind::NotFound),
            (
                io(std::io::ErrorKind::PermissionDenied),
                ErrorKind::Unreadable,
            ),
            (KeyTagError::Tag("x".into()), ErrorKind::Unreadable),
            (KeyTagError::Verify("x".into()), ErrorKind::Internal),
        ];
        for (error, kind) in cases {
            let f = failure(p, &error);
            assert_eq!(f.error.kind, kind, "{error}");
            assert_eq!(f.path, "a.mp3");
            assert_eq!(f.schema_version, TAGS_SCHEMA_VERSION);
        }
    }
}
