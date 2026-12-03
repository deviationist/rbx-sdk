//! The read API. Owned by slice S1 from here on.

use std::path::{Path, PathBuf};

use super::model::{Artwork, TagsOutcome, TagsRead};
use crate::error::TagError;
use crate::model::FileFailure;
use crate::version::TAGS_SCHEMA_VERSION;

const NOT_IMPLEMENTED: &str = "not implemented in the contract release";

/// Reads every field rekordbox import reads from `path`, plus the artwork's
/// fingerprint and whether the SDK would write the file.
///
/// **Stub** in the contract release: always `Internal`.
pub fn read_tags(path: &Path) -> Result<TagsRead, TagError> {
    let _ = path;
    Err(TagError::Internal(NOT_IMPLEMENTED.into()))
}

/// [`read_tags`] over many files: sequential, in input order, never stopping
/// at a failed file.
pub fn read_tags_files(paths: &[PathBuf]) -> impl Iterator<Item = TagsOutcome> + '_ {
    paths.iter().map(|path| match read_tags(path) {
        Ok(read) => TagsOutcome::Read(read),
        Err(e) => TagsOutcome::Failed(FileFailure {
            schema_version: TAGS_SCHEMA_VERSION,
            path: path.to_string_lossy().into_owned(),
            error: e.info(),
        }),
    })
}

/// The embedded picture (front cover first, else the first picture), or
/// `None` when the file has none.
///
/// **Stub** in the contract release: always `Internal`.
pub fn read_artwork(path: &Path) -> Result<Option<Artwork>, TagError> {
    let _ = path;
    Err(TagError::Internal(NOT_IMPLEMENTED.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorKind;

    #[test]
    fn the_stubs_say_so_and_the_batch_keeps_going() {
        let paths = vec![PathBuf::from("a.mp3"), PathBuf::from("b.mp3")];
        let out: Vec<_> = read_tags_files(&paths).collect();
        assert_eq!(out.len(), 2);
        for outcome in out {
            let TagsOutcome::Failed(f) = outcome else {
                panic!("expected a failure");
            };
            assert_eq!(f.schema_version, TAGS_SCHEMA_VERSION);
            assert_eq!(f.error.kind, ErrorKind::Internal);
        }
        assert!(read_artwork(Path::new("a.mp3")).is_err());
    }
}
