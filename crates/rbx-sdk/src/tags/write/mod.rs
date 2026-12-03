//! The write API, parked in this release: every call answers that tag
//! writing is not available. No writer code is here (plan:
//! `docs/plans/phase-2-tags-library.md`, *S2*).

use std::path::{Path, PathBuf};

use crate::error::TagError;
use crate::model::FileFailure;
use crate::tags::fields::{TagChanges, WriteOptions};
use crate::tags::model::WriteOutcome;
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

/// Tag writing is **not available in this release**: this always returns
/// `Failed` with kind `unsupported` and the message "unsupported: tag writing
/// is not available in this release". It touches nothing, not even to read;
/// `changes` and `options` are not looked at. The signature is kept so a
/// consumer compiles against the release that adds the writer.
#[must_use]
pub fn write_tags(path: &Path, changes: &TagChanges, options: &WriteOptions) -> WriteOutcome {
    let _ = (changes, options);
    not_available(path)
}

/// [`write_tags`] over many files: one `Failed` per path, in input order,
/// nothing touched.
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
            &WriteOptions::default(),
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
                ..WriteOptions::default()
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
        let options = WriteOptions::default();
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
}
