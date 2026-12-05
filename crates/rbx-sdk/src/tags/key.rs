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
use crate::error::{ErrorInfo, ErrorKind, TagError};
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

/// The classic names a key write accepts: rekordbox's own spelling, which is
/// also what upstream's analysis names a key (flats, except `F#`; upstream's
/// `MAJOR_NAMES` and `MINOR_NAMES` in `rbl-analysis`).
const CLASSIC_NAMES: [&str; 24] = [
    "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B", "Cm", "Dbm", "Dm", "Ebm",
    "Em", "Fm", "F#m", "Gm", "Abm", "Am", "Bbm", "Bm",
];

/// A Camelot code as upstream's analysis writes it: `1A` to `12A`, `1B` to
/// `12B`, no leading zero, capital letter.
fn is_camelot(key: &str) -> bool {
    let Some(number) = key.strip_suffix('A').or_else(|| key.strip_suffix('B')) else {
        return false;
    };
    (1..=12).any(|n: u8| number == n.to_string())
}

/// Checks a key a key write is to write: a classic name in rekordbox's
/// spelling (`Am`, `F#`, `Dbm`), a Camelot code (`8A`, `12B`), or the empty
/// string (it empties the tag's key, as clearing the key in rekordbox's
/// information panel does). These are the names rekordbox, and upstream's
/// app, write after an analysis (the `name` and `camelot` of an analysis
/// `key` result), the names rekordbox itself gives a key. Anything
/// else (`G#m`, `8a`, `1m`, `Am `) is a usage error (`invalid_options`); a
/// caller trims its input first.
///
/// `write_key` and `swap_key` run this themselves; call it to report a bad
/// key before any call.
pub fn validate_key(key: &str) -> Result<(), TagError> {
    if key.is_empty() || CLASSIC_NAMES.contains(&key) || is_camelot(key) {
        Ok(())
    } else {
        Err(TagError::InvalidValue {
            field: "key".into(),
            message: format!(
                "`{key}` is not a key rekordbox writes: expected a classic name in its spelling \
                 (Am, F#, Dbm), a Camelot code (1A to 12A, 1B to 12B), or an empty key"
            ),
        })
    }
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
    fn every_name_an_analysis_writes_is_accepted() {
        for name in CLASSIC_NAMES {
            assert!(validate_key(name).is_ok(), "{name}");
        }
        // The Camelot code of every key, by upstream's own wheel.
        for tonic in 0..12 {
            for minor in [false, true] {
                let key = rbl_analysis::key::MusicalKey {
                    name: String::new(),
                    tonic,
                    minor,
                };
                let code = key.camelot();
                assert!(validate_key(&code).is_ok(), "{code}");
            }
        }
        assert!(validate_key("").is_ok(), "the empty key clears");
    }

    #[test]
    fn other_spellings_are_usage_errors() {
        for bad in [
            "G#m", "A#", "Gb", "am", "AM", "8a", "08A", "0A", "13B", "1m", "1d", "Am ", " Am",
            "A min", "Amin", "8AB", "B ", "x",
        ] {
            let e = validate_key(bad).unwrap_err();
            assert!(e.is_usage(), "{bad}");
            assert!(matches!(&e, TagError::InvalidValue { field, .. } if field == "key"));
        }
    }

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
