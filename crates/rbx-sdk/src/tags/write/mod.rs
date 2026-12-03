//! The write API. Owned by slice S2 from here on (`src/tags/write/**`).
//!
//! S2 adds `plan.rs`, `id3.rs`, `flac.rs`, `replace.rs` and `verify.rs`.

use std::path::{Path, PathBuf};

use crate::error::TagError;
use crate::model::FileFailure;
use crate::tags::fields::{TagChanges, WriteOptions};
use crate::tags::model::WriteOutcome;
use crate::version::TAGS_SCHEMA_VERSION;

fn failed(path: &Path, error: &TagError) -> WriteOutcome {
    WriteOutcome::Failed(FileFailure {
        schema_version: TAGS_SCHEMA_VERSION,
        path: path.to_string_lossy().into_owned(),
        error: error.info(),
    })
}

/// Applies `changes` to `path` with a verified rewrite, or reports what would
/// change (`options.dry_run`). A refusal is a normal answer with its own shape,
/// so this returns an outcome, not a `Result`. Empty `changes` is `Failed`
/// with `invalid_options`.
///
/// **Stub** in the contract release: `Failed` with `internal` (after the
/// empty-changes check).
#[must_use]
pub fn write_tags(path: &Path, changes: &TagChanges, options: &WriteOptions) -> WriteOutcome {
    let _ = options;
    if changes.is_empty() {
        return failed(
            path,
            &TagError::InvalidValue {
                field: "changes".into(),
                message: "no changes given".into(),
            },
        );
    }
    failed(
        path,
        &TagError::Internal("not implemented in the contract release".into()),
    )
}

/// [`write_tags`] over many files: sweeps stale temp files in every folder of
/// `paths` first, then writes sequentially, in input order.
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

    #[test]
    fn empty_changes_are_an_invalid_options_failure() {
        let out = write_tags(
            Path::new("a.mp3"),
            &TagChanges::new(),
            &WriteOptions::default(),
        );
        let WriteOutcome::Failed(f) = out else {
            panic!("expected a failure");
        };
        assert_eq!(f.error.kind, ErrorKind::InvalidOptions);
    }

    #[test]
    fn the_stub_fails_every_file_and_keeps_going() {
        let mut changes = TagChanges::new();
        changes.set(TagField::Genre, "House").unwrap();
        let paths = vec![PathBuf::from("a.mp3"), PathBuf::from("b.mp3")];
        let options = WriteOptions::default();
        let out: Vec<_> = write_tags_files(&paths, &changes, &options).collect();
        assert_eq!(out.len(), 2);
        for outcome in out {
            let WriteOutcome::Failed(f) = outcome else {
                panic!("expected a failure");
            };
            assert_eq!(f.error.kind, ErrorKind::Internal);
        }
    }
}
