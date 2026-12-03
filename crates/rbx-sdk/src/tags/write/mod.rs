//! The write API (feature `write`), parked in this release: a read-only call
//! is refused, and a call with write access answers that tag writing is not
//! available. No writer code is here (plan:
//! `docs/plans/phase-2-tags-library.md`, *S2*). The access rule every entry
//! point follows is in `docs/access.md`.

use std::path::{Path, PathBuf};

use crate::access::AccessMode;
use crate::error::TagError;
use crate::model::FileFailure;
use crate::tags::fields::{TagChanges, WriteOptions};
use crate::tags::model::{RefusalReason, WriteOutcome, WriteRefusal};
use crate::version::TAGS_SCHEMA_VERSION;

/// The message every write call answers with.
const NOT_AVAILABLE: &str = "tag writing is not available in this release";

fn not_available(path: &Path) -> WriteOutcome {
    WriteOutcome::Failed(FileFailure {
        schema_version: TAGS_SCHEMA_VERSION,
        path: path.to_string_lossy().into_owned(),
        error: TagError::Unsupported(NOT_AVAILABLE.into()).info(),
    })
}

fn read_only_refusal(path: &Path) -> WriteOutcome {
    WriteOutcome::Refused(WriteRefusal {
        schema_version: TAGS_SCHEMA_VERSION,
        path: path.to_string_lossy().into_owned(),
        reason: RefusalReason::ReadOnlyMode,
        message: "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)".into(),
        planned: Vec::new(),
    })
}

/// Writes tags, once a writer exists. In this release:
///
/// - with `options.access` read-only (the default) it returns `Refused` with
///   reason `read_only_mode`, dry run included. This is the first thing it
///   does: the path and `changes` are not looked at, and nothing is stat-ed,
///   opened, copied or swept.
/// - otherwise tag writing is **not available**: it returns `Failed` with
///   kind `unsupported` and the message "unsupported: tag writing is not
///   available in this release", touching nothing.
///
/// The signature is kept so a consumer compiles against the release that
/// adds the writer.
#[must_use]
pub fn write_tags(path: &Path, changes: &TagChanges, options: &WriteOptions) -> WriteOutcome {
    if options.access == AccessMode::ReadOnly {
        return read_only_refusal(path);
    }
    let _ = changes;
    not_available(path)
}

/// [`write_tags`] over many files: one outcome per path, in input order
/// (`Refused` when read-only, `Failed` otherwise), nothing touched.
pub fn write_tags_files<'a>(
    paths: &'a [PathBuf],
    changes: &'a TagChanges,
    options: &'a WriteOptions,
) -> impl Iterator<Item = WriteOutcome> + 'a {
    paths
        .iter()
        .map(move |path| write_tags(path, changes, options))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;
    use crate::tags::fields::TagField;

    fn granted() -> WriteOptions {
        WriteOptions {
            access: AccessMode::ReadWrite,
            ..WriteOptions::default()
        }
    }

    fn failure(out: WriteOutcome) -> FileFailure {
        let WriteOutcome::Failed(f) = out else {
            panic!("expected a failure");
        };
        f
    }

    #[test]
    fn writing_is_not_available_with_or_without_changes() {
        let empty = failure(write_tags(
            Path::new("a.mp3"),
            &TagChanges::new(),
            &granted(),
        ));
        assert_eq!(empty.error.kind, ErrorKind::Unsupported);
        assert!(empty.error.message.contains("tag writing is not available"));
        assert_eq!(empty.path, "a.mp3");

        let mut changes = TagChanges::new();
        changes.set(TagField::Genre, "House").unwrap();
        let some = failure(write_tags(
            Path::new("a.mp3"),
            &changes,
            &WriteOptions {
                dry_run: true,
                ..granted()
            },
        ));
        assert_eq!(some.error.kind, ErrorKind::Unsupported);
    }

    #[test]
    fn every_file_fails_in_order_and_none_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.mp3");
        std::fs::write(&a, b"unchanged").unwrap();
        let mut changes = TagChanges::new();
        changes.set(TagField::Genre, "House").unwrap();
        let paths = vec![a.clone(), dir.path().join("missing.mp3")];
        let options = granted();
        let out: Vec<_> = write_tags_files(&paths, &changes, &options).collect();
        assert_eq!(out.len(), 2);
        for (outcome, path) in out.into_iter().zip(&paths) {
            let f = failure(outcome);
            assert_eq!(f.error.kind, ErrorKind::Unsupported);
            assert_eq!(f.path, path.to_string_lossy());
        }
        assert_eq!(std::fs::read(&a).unwrap(), b"unchanged");
        assert!(!dir.path().join("missing.mp3").exists());
    }

    #[test]
    fn read_only_refuses_before_anything_else() {
        let mut changes = TagChanges::new();
        changes.set(TagField::Genre, "House").unwrap();
        for options in [
            WriteOptions::default(),
            WriteOptions {
                dry_run: true,
                ..WriteOptions::default()
            },
        ] {
            let WriteOutcome::Refused(r) = write_tags(Path::new("nope/a.mp3"), &changes, &options)
            else {
                panic!("expected a refusal");
            };
            assert_eq!(r.reason, RefusalReason::ReadOnlyMode);
            assert_eq!(r.path, "nope/a.mp3");
            assert_eq!(
                r.message,
                "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)"
            );
            assert_eq!(r.planned, vec![]);
            assert_eq!(r.schema_version, TAGS_SCHEMA_VERSION);
        }
    }

    #[test]
    fn read_only_refuses_every_file_in_order() {
        let paths = vec![PathBuf::from("b.mp3"), PathBuf::from("a.mp3")];
        let changes = TagChanges::new();
        let options = WriteOptions::default();
        let out: Vec<_> = write_tags_files(&paths, &changes, &options).collect();
        assert_eq!(out.len(), 2);
        for (outcome, path) in out.into_iter().zip(&paths) {
            let WriteOutcome::Refused(r) = outcome else {
                panic!("expected a refusal");
            };
            assert_eq!(r.reason, RefusalReason::ReadOnlyMode);
            assert_eq!(r.path, path.to_string_lossy());
        }
        assert_eq!(write_tags_files(&[], &changes, &options).count(), 0);
    }
}
