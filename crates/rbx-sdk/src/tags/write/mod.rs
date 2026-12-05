//! Key writes (feature `write`): the musical key into an audio file's tag,
//! through upstream's key-tag writer (`rbl_db::key_tag`), behind the access
//! mode. The SDK writes no other tag (`docs/tags.md`).
//!
//! Every write is upstream's: this module checks the access mode, calls
//! `key_tag::swap_key` with the key as given, and maps what it says. Upstream builds the
//! new file beside the original, reads it back and compares it (the audio
//! byte for byte, every other tag item), and only then renames it over the
//! original, keeping its owner, group and creation date. The access rule
//! every entry point follows is in `docs/access.md`.

use std::path::Path;

use rbl_db::key_tag::{self, KeySwap, KeyTagError};

use crate::access::AccessMode;
use crate::error::TagError;
use crate::model::FileFailure;
use crate::tags::key::{failure, KeyWriteOptions};
use crate::tags::model::{KeyRefusal, KeyRefusalReason, KeySkipped, KeyWriteOutcome, KeyWritten};
use crate::version::TAGS_SCHEMA_VERSION;

/// The refusal message of a read-only call (`docs/access.md`).
const READ_ONLY_MESSAGE: &str =
    "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)";

/// Writes `key` into the tag of the audio file at `path`, as rekordbox does
/// with "Write the value to the ID3 tag" on: `TKEY` in an MP3 (the tag saved
/// as `ID3v2.4`) or in an AIFF's `ID3 ` chunk, the first `INITIALKEY` in a
/// FLAC. M4A, WAV and other formats are `unsupported`, and a file this user
/// cannot write is `read_only`: rekordbox passes both over.
///
/// `key` is written as given, as upstream writes it: a classic name (`Am`),
/// a Camelot code (`8A`), or any other spelling (`G#m`). An empty `key`
/// empties the tag's key, as clearing it in rekordbox's information panel
/// does. Text the tag cannot hold as given (upstream's read-back of the new
/// file does not give it back) is `failed` with `invalid_options`.
///
/// With `options.access` read-only (the default) the answer is `refused`
/// (`read_only_mode`) before the path or the key is looked at.
///
/// Upstream's `write_key` is `swap_key` with nothing expected; this calls
/// that, so the outcome also says what the tag held before (`before`).
#[must_use]
pub fn write_key(path: &Path, key: &str, options: &KeyWriteOptions) -> KeyWriteOutcome {
    if options.access == AccessMode::ReadOnly {
        return read_only_mode(path);
    }
    outcome(path, Some(key), key_tag::swap_key(path, None, Some(key)))
}

/// Sets the key in the tag of the audio file at `path` (`key` `Some`), or
/// takes it out (`None`: the `TKEY` frame, or the first `INITIALKEY`
/// comment, goes; an `ID3v2` tag left with nothing else goes too). With
/// `expected` `Some`, the file is written only while its key still reads as
/// that (`Some(None)`: no key), checked under upstream's write lock;
/// otherwise the answer is `refused` with `key_changed` and the key found,
/// and nothing is written. `expected` is compared as it is, so it may be any
/// text a file holds.
///
/// The access mode and the key are handled as in [`write_key`].
#[must_use]
pub fn swap_key(
    path: &Path,
    expected: Option<Option<&str>>,
    key: Option<&str>,
    options: &KeyWriteOptions,
) -> KeyWriteOutcome {
    if options.access == AccessMode::ReadOnly {
        return read_only_mode(path);
    }
    outcome(path, key, key_tag::swap_key(path, expected, key))
}

fn lossy(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn read_only_mode(path: &Path) -> KeyWriteOutcome {
    refused(
        path,
        KeyRefusalReason::ReadOnlyMode,
        READ_ONLY_MESSAGE,
        None,
    )
}

fn refused(
    path: &Path,
    reason: KeyRefusalReason,
    message: &str,
    found: Option<String>,
) -> KeyWriteOutcome {
    KeyWriteOutcome::Refused(KeyRefusal {
        schema_version: TAGS_SCHEMA_VERSION,
        path: lossy(path),
        reason,
        message: message.to_string(),
        found,
    })
}

/// A key the tag cannot hold as given: `failed` with `invalid_options`.
fn invalid_key(path: &Path, error: &KeyTagError) -> KeyWriteOutcome {
    let error = TagError::InvalidValue {
        field: "key".into(),
        message: error.to_string(),
    };
    KeyWriteOutcome::Failed(FileFailure {
        schema_version: TAGS_SCHEMA_VERSION,
        path: lossy(path),
        error: error.info(),
    })
}

/// Whether upstream's error says the key itself cannot be stored as given:
/// the read-back of the new file did not give the key back (a key that is
/// only a NUL, in an `ID3v2` tag), or the FLAC comment with it is too large
/// for a metadata block. The SDK checks no key itself; these are upstream's
/// messages (`crates/rbl-db/src/key_tag.rs`).
fn key_not_storable(error: &KeyTagError) -> bool {
    match error {
        KeyTagError::Verify(m) => {
            m.starts_with("TKEY reads back as") || m.starts_with("INITIALKEY reads back wrong")
        }
        KeyTagError::Tag(m) => {
            m == "FLAC: comment too large" || m == "FLAC: metadata block too large"
        }
        KeyTagError::Io(_) => false,
    }
}

fn skipped(path: &Path, message: &str) -> KeySkipped {
    KeySkipped {
        schema_version: TAGS_SCHEMA_VERSION,
        path: lossy(path),
        message: message.to_string(),
    }
}

/// Which refusal an upstream `Tag` error is, by its message. Upstream gives
/// one error variant for every tag it leaves alone; the messages below are
/// upstream's (`crates/rbl-db/src/key_tag.rs`; the ones a test file can
/// produce are pinned against upstream in `tests/key_tag.rs`). Any other is
/// a tag that could not be read strictly.
fn refusal_reason(message: &str) -> KeyRefusalReason {
    if message.starts_with("the file has other hard links") {
        KeyRefusalReason::HardLinks
    } else if message.starts_with("the file belongs to another user") {
        KeyRefusalReason::ForeignOwner
    } else if message.starts_with("the tag repeats a ") {
        KeyRefusalReason::RepeatedFrame
    } else if message.starts_with("the key changed while it was written") {
        KeyRefusalReason::KeyChanged
    } else {
        KeyRefusalReason::UnreadableTag
    }
}

/// What upstream's answer means for the caller.
fn outcome(
    path: &Path,
    key: Option<&str>,
    result: Result<KeySwap, KeyTagError>,
) -> KeyWriteOutcome {
    match result {
        Ok(KeySwap::Written { before }) => KeyWriteOutcome::Written(KeyWritten {
            schema_version: TAGS_SCHEMA_VERSION,
            path: lossy(path),
            key: key.map(str::to_owned),
            before,
        }),
        Ok(KeySwap::Changed { found }) => refused(
            path,
            KeyRefusalReason::KeyChanged,
            "the tag no longer holds the expected key; nothing was written",
            found,
        ),
        Ok(KeySwap::Unsupported) => KeyWriteOutcome::Unsupported(skipped(
            path,
            "rekordbox writes a key only into MP3, AIFF and FLAC files; nothing was written",
        )),
        Ok(KeySwap::ReadOnly) => KeyWriteOutcome::ReadOnly(skipped(
            path,
            "the file is read-only for this user: passed over, as rekordbox passes it over",
        )),
        Err(e) if key_not_storable(&e) => invalid_key(path, &e),
        Err(KeyTagError::Tag(message)) => {
            let reason = refusal_reason(&message);
            let message = if reason == KeyRefusalReason::UnreadableTag {
                KeyTagError::Tag(message).to_string()
            } else {
                message
            };
            refused(path, reason, &message, None)
        }
        Err(e) => KeyWriteOutcome::Failed(failure(path, &e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    #[test]
    fn read_only_refuses_before_the_key_or_the_path() {
        for out in [
            write_key(Path::new("nope/a.mp3"), "\0", &KeyWriteOptions::default()),
            swap_key(
                Path::new("nope/a.mp3"),
                Some(Some("x")),
                Some("G#m"),
                &KeyWriteOptions::default(),
            ),
        ] {
            let KeyWriteOutcome::Refused(r) = out else {
                panic!("expected a refusal");
            };
            assert_eq!(r.reason, KeyRefusalReason::ReadOnlyMode);
            assert_eq!(r.message, READ_ONLY_MESSAGE);
            assert_eq!(r.path, "nope/a.mp3");
            assert_eq!(r.found, None);
            assert_eq!(r.schema_version, TAGS_SCHEMA_VERSION);
        }
    }

    /// Upstream's errors that mean the key cannot be stored as given
    /// (v1.11.0 messages) are usage failures; every other `Verify` is
    /// upstream's own failure.
    #[test]
    fn a_key_the_tag_cannot_hold_is_a_usage_failure() {
        let p = Path::new("a.mp3");
        for error in [
            KeyTagError::Verify("TKEY reads back as Some(\"\")".into()),
            KeyTagError::Verify("INITIALKEY reads back wrong".into()),
            KeyTagError::Tag("FLAC: comment too large".into()),
            KeyTagError::Tag("FLAC: metadata block too large".into()),
        ] {
            let shown = error.to_string();
            let KeyWriteOutcome::Failed(f) = outcome(p, Some("x"), Err(error)) else {
                panic!("expected a failure for {shown}");
            };
            assert_eq!(f.error.kind, ErrorKind::InvalidOptions, "{shown}");
            assert!(f.error.message.contains(&shown), "{}", f.error.message);
        }
        let KeyWriteOutcome::Failed(f) = outcome(
            p,
            Some("x"),
            Err(KeyTagError::Verify("another frame changed".into())),
        ) else {
            panic!("expected a failure");
        };
        assert_eq!(f.error.kind, ErrorKind::Internal);
    }

    #[test]
    fn upstreams_answers_map_to_the_outcomes() {
        let p = Path::new("a.mp3");
        let written = outcome(
            p,
            Some("8A"),
            Ok(KeySwap::Written {
                before: Some("Am".into()),
            }),
        );
        assert_eq!(
            written,
            KeyWriteOutcome::Written(KeyWritten {
                schema_version: TAGS_SCHEMA_VERSION,
                path: "a.mp3".into(),
                key: Some("8A".into()),
                before: Some("Am".into()),
            })
        );
        let KeyWriteOutcome::Refused(r) = outcome(p, None, Ok(KeySwap::Changed { found: None }))
        else {
            panic!("expected a refusal");
        };
        assert_eq!((r.reason, r.found), (KeyRefusalReason::KeyChanged, None));
        assert!(matches!(
            outcome(p, Some("Am"), Ok(KeySwap::Unsupported)),
            KeyWriteOutcome::Unsupported(_)
        ));
        assert!(matches!(
            outcome(p, Some("Am"), Ok(KeySwap::ReadOnly)),
            KeyWriteOutcome::ReadOnly(_)
        ));
        let KeyWriteOutcome::Failed(f) = outcome(
            p,
            Some("Am"),
            Err(KeyTagError::Verify("the audio changed".into())),
        ) else {
            panic!("expected a failure");
        };
        assert_eq!(f.error.kind, ErrorKind::Internal);
        assert!(f.error.message.contains("the audio changed"));
    }

    /// Upstream's messages for the tags it leaves alone (v1.11.0).
    #[test]
    fn upstreams_tag_errors_map_to_reasons() {
        let cases = [
            (
                "the file has other hard links, which a replacement would split off",
                KeyRefusalReason::HardLinks,
            ),
            (
                "the file belongs to another user, and a replacement would take it from them",
                KeyRefusalReason::ForeignOwner,
            ),
            (
                "the tag repeats a TKEY frame (2 in the file, 1 told apart), and rewriting it \
                 would lose the repeat",
                KeyRefusalReason::RepeatedFrame,
            ),
            (
                "the key changed while it was written",
                KeyRefusalReason::KeyChanged,
            ),
            (
                "the TIT2 frame could not be read",
                KeyRefusalReason::UnreadableTag,
            ),
            ("FLAC: no fLaC marker", KeyRefusalReason::UnreadableTag),
        ];
        for (message, reason) in cases {
            let out = outcome(
                Path::new("a.mp3"),
                Some("Am"),
                Err(KeyTagError::Tag(message.into())),
            );
            let KeyWriteOutcome::Refused(r) = out else {
                panic!("expected a refusal for {message}");
            };
            assert_eq!(r.reason, reason, "{message}");
            assert!(r.message.contains(message), "{}", r.message);
            assert_eq!(r.found, None);
        }
    }
}
