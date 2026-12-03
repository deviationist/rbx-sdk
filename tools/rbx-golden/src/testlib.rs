//! Shared helpers for the unit tests that need a working library module.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[cfg(feature = "reference")]
use std::path::{Path, PathBuf};

use rbx_sdk::testing::{fixture_library, LibrarySpec};
use rbx_sdk::{LibraryCopy, LibraryError, LibraryOptions};

pub use rbx_sdk::testing::FIXTURE_PASSPHRASE as PASSPHRASE;

/// False while `LibraryCopy::open` is still the contract release's stub.
pub fn library_ready() -> bool {
    let dir = tempfile::tempdir().unwrap();
    let Ok(master) = fixture_library(dir.path(), &LibrarySpec::default()) else {
        return false;
    };
    let options = LibraryOptions {
        passphrase: Some(PASSPHRASE.into()),
        ..LibraryOptions::default()
    };
    !matches!(
        LibraryCopy::open(&master, &options),
        Err(LibraryError::Internal(m)) if m.contains("not implemented")
    )
}

/// Skips (returns false, with a message) until the SDK's library reads exist;
/// the test enables itself after that, with no edit.
pub fn ready(what: &str) -> bool {
    if library_ready() {
        true
    } else {
        eprintln!(
            "SKIPPED {what}: the SDK's library reads are not implemented yet; \
             this test enables itself once they are"
        );
        false
    }
}

/// Every file in `dir` with its bytes, sorted.
#[cfg(feature = "reference")]
pub fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            let bytes = if p.is_file() {
                std::fs::read(&p).unwrap()
            } else {
                vec![]
            };
            (p, bytes)
        })
        .collect();
    out.sort();
    out
}
