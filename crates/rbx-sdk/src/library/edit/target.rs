//! The target guard every library edit shares (feature `write`): the copy
//! a write may go to, checked before anything is written
//! (`docs/library-edits.md`, *The target*). It only lists, stats and
//! compares paths; it writes nothing.
//!
//! The listing behind `not_at_rest` is `library/in_use.rs`, built with
//! `rekordbox`: the public read `library_in_use` runs the same code, so the
//! refusal and the read can never disagree.
//!
//! `add_track` adds its own share-folder checks after it; `edit_track`
//! writes no share folder and takes the guard as it is.

use std::fs;
use std::path::{Path, PathBuf};

pub(super) use crate::library::in_use::{folder_of, in_use_names};
use crate::library::open;

/// The refusal message of a read-only call (`docs/access.md`).
pub(super) const READ_ONLY_MESSAGE: &str =
    "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)";

/// Why a target is refused. Each edit gives it its own refusal reason of
/// the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    /// `not_at_rest`: the folder shows a library in use.
    NotAtRest,
    /// `target_unsafe`: not a plain copy the caller owns.
    Unsafe,
}

/// A target refused, and why in words.
#[derive(Debug)]
pub(super) struct Refusal {
    pub problem: Problem,
    pub message: String,
}

fn unsafe_target(message: impl Into<String>) -> Refusal {
    Refusal {
        problem: Problem::Unsafe,
        message: message.into(),
    }
}

/// The target is a plain copy at rest: its folder shows no library in use
/// (a listing taken before any stat), and `master_db` is there, not a
/// symlink, a regular file with one hard link, and not the installed
/// library (`installed`, as the library reads find it).
pub(super) fn check(master_db: &Path, installed: &[PathBuf]) -> Result<(), Refusal> {
    let folder = folder_of(master_db);
    let shown = master_db.display();
    let busy = in_use_names(&folder)
        .map_err(|e| unsafe_target(format!("cannot list the folder of {shown}: {e}")))?;
    if !busy.is_empty() {
        return Err(Refusal {
            problem: Problem::NotAtRest,
            message: format!(
                "the folder of {shown} holds {}: a library in use, not a copy at rest",
                busy.join(", ")
            ),
        });
    }
    let meta = fs::symlink_metadata(master_db)
        .map_err(|e| unsafe_target(format!("{shown} cannot be read: {e}")))?;
    if meta.file_type().is_symlink() {
        return Err(unsafe_target(format!(
            "{shown} is a symlink: pass the copy itself"
        )));
    }
    if !meta.is_file() {
        return Err(unsafe_target(format!("{shown} is not a regular file")));
    }
    one_link(&meta, master_db)?;
    open::refuse_installed(master_db, installed).map_err(|e| unsafe_target(e.to_string()))
}

/// The target has one hard link: a write through it would otherwise change
/// the file under its other names too.
#[cfg(unix)]
fn one_link(meta: &fs::Metadata, master_db: &Path) -> Result<(), Refusal> {
    use std::os::unix::fs::MetadataExt;
    if meta.nlink() == 1 {
        return Ok(());
    }
    Err(unsafe_target(format!(
        "{} has {} hard links: a write would change the other names too",
        master_db.display(),
        meta.nlink()
    )))
}

/// Where hard links cannot be counted, every target is refused.
#[cfg(not(unix))]
fn one_link(_meta: &fs::Metadata, _master_db: &Path) -> Result<(), Refusal> {
    Err(unsafe_target(
        "hard links cannot be checked on this platform",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::library_in_use;

    /// The refusal and the public read are one listing: for each folder the
    /// guard refuses `not_at_rest` exactly when the read says in use, and
    /// names the read's files, in its order.
    #[test]
    fn not_at_rest_is_the_in_use_read() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        let sets: [&[&str]; 4] = [
            &[],
            &["master.db-wal"],
            &[
                "networkRecommend.db",
                "master.db-journal",
                "AUTOMIXPLAYLIST6.XML",
            ],
            &["notes.xml", "copy.db"],
        ];
        for names in sets {
            for name in names {
                fs::write(dir.path().join(name), b"").unwrap();
            }
            let read = library_in_use(&master).unwrap();
            match check(&master, &[]) {
                Ok(()) => assert!(!read.in_use, "{names:?}"),
                Err(refusal) => {
                    assert!(read.in_use, "{names:?}");
                    assert_eq!(refusal.problem, Problem::NotAtRest);
                    assert_eq!(
                        refusal.message,
                        format!(
                            "the folder of {} holds {}: a library in use, not a copy at rest",
                            master.display(),
                            read.files.join(", ")
                        )
                    );
                }
            }
            for name in names {
                fs::remove_file(dir.path().join(name)).unwrap();
            }
        }
    }
}
