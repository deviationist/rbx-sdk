//! The holders: which programs have a library's database, or one of its
//! sidecar files, open (`docs/library.md`, *Write checks*). The SDK's own
//! (upstream has nothing like it).
//!
//! Looked for only when a write check found something (the database's
//! sidecar files, or a program running), so a clear check pays nothing for
//! it. **A holder refuses nothing by itself**: it names who has the file
//! open, in a refusal's message, in `WriteChecks::holders` and in the
//! library check. A look that fails is reported (`holders_error`) and never
//! refuses or allows a write either.
//!
//! One source per OS:
//!
//! - **Linux**: `/proc`, with the standard library (`proc.rs`), on a
//!   thread of its own that the look waits for up to [`LIMIT`].
//! - **macOS**: `/usr/sbin/lsof` with fixed arguments, killed at [`LIMIT`]
//!   (`lsof.rs`; its run and its parser are compiled and tested on every
//!   unix, only the call is macOS's).
//! - Elsewhere the holders are not known (`unsupported`): the SDK writes on
//!   Linux and macOS only.
//!
//! Both sources see this user's programs on this machine only (on Linux,
//! every user's when run as root). Nothing here opens, reads or writes the
//! library's files: they are stat'ed (Linux) or named to `lsof` (macOS).

use std::fs;
use std::path::{Path, PathBuf};

#[cfg(unix)]
mod lsof;
#[cfg(target_os = "linux")]
mod proc;

use super::in_use::folder_of;
use super::model::{Holder, WriteChecks};
use super::open::guard;
use crate::error::ErrorInfo;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use crate::error::ErrorKind;

/// What a panic while looking for the holders is called.
const LOOKING: &str = "looking for the programs that have the library open";

/// How long one look may take, on either source: a file system that hangs
/// must not hold a write call.
const LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The holders of the database at `master_db` and of its sidecar files
/// `sidecars` (names in its folder, as the listing gives them): sorted by
/// pid, each pid once. The error says why they are not known: the source
/// failed (`unreadable`), `lsof` is missing (`not_found`), the OS has no
/// source (`unsupported`), or the look panicked (`internal`).
pub(crate) fn look(master_db: &Path, sidecars: &[String]) -> Result<Vec<Holder>, ErrorInfo> {
    guard(LOOKING, || holders(master_db, sidecars))
        .map_err(|e| e.info())
        .and_then(|found| found)
}

/// Fills `checks.holders` (or `holders_error`) when the two tiers found
/// something; a clear check is left as it is, holders not looked for.
pub(crate) fn fill(checks: &mut WriteChecks, master_db: &Path) {
    if checks.is_clear() {
        return;
    }
    match look(master_db, &checks.sidecars) {
        Ok(found) => {
            checks.holders = Some(found);
            checks.holders_error = None;
        }
        Err(error) => {
            checks.holders = None;
            checks.holders_error = Some(error);
        }
    }
}

fn holders(master_db: &Path, sidecars: &[String]) -> Result<Vec<Holder>, ErrorInfo> {
    let files = targets(master_db, sidecars);
    if files.is_empty() {
        // Nothing there to hold.
        return Ok(Vec::new());
    }
    let mut found = source(&files)?;
    for holder in &mut found {
        holder.name = printable(&holder.name);
    }
    found.sort();
    found.dedup_by_key(|holder| holder.pid);
    Ok(found)
}

/// The files to look for: `master_db` and each sidecar file named, those
/// that are a regular file now (a link followed). A folder is never looked
/// for: `lsof` would list every file open under a mount point.
fn targets(master_db: &Path, sidecars: &[String]) -> Vec<PathBuf> {
    let folder = folder_of(master_db);
    std::iter::once(master_db.to_path_buf())
        .chain(sidecars.iter().map(|name| folder.join(name)))
        .filter(|path| fs::metadata(path).is_ok_and(|meta| meta.is_file()))
        .collect()
}

/// A process name as the messages show it: control characters (a newline,
/// a terminal escape), line and paragraph separators, and Unicode's format
/// characters (zero-width ones, direction marks and overrides, the BOM) as
/// `?`. A program names itself, so its name is not trusted to be plain
/// text, nor to read in the order it is shown.
fn printable(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_control() || is_format(c) {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// Unicode's format characters (general category `Cf`, as of Unicode 16),
/// and the line and paragraph separators. Written out, since the standard
/// library has no category lookup and the SDK takes no crate for one.
fn is_format(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{600}'..='\u{605}'
            | '\u{61c}'
            | '\u{6dd}'
            | '\u{70f}'
            | '\u{890}'..='\u{891}'
            | '\u{8e2}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

#[cfg(target_os = "linux")]
fn source(files: &[PathBuf]) -> Result<Vec<Holder>, ErrorInfo> {
    proc::holders(files)
}

#[cfg(target_os = "macos")]
fn source(files: &[PathBuf]) -> Result<Vec<Holder>, ErrorInfo> {
    lsof::holders(files)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn source(_files: &[PathBuf]) -> Result<Vec<Holder>, ErrorInfo> {
    Err(ErrorInfo {
        kind: ErrorKind::Unsupported,
        message: "unsupported: which program has a file open is looked for on Linux and macOS \
                  only"
            .into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::model::RunningApp;

    #[test]
    fn the_targets_are_the_regular_files_there() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        // Nothing there: nothing to look for.
        assert_eq!(
            targets(&master, &["master.db-wal".into()]),
            Vec::<PathBuf>::new()
        );
        fs::write(&master, b"db").unwrap();
        fs::write(dir.path().join("master.db-wal"), b"").unwrap();
        fs::create_dir(dir.path().join("master.db-shm")).unwrap();
        assert_eq!(
            targets(
                &master,
                &[
                    "master.db-wal".into(),
                    "master.db-shm".into(),
                    "master.db-journal".into()
                ]
            ),
            [master.clone(), dir.path().join("master.db-wal")]
        );
        // A folder given as the database is not looked for.
        assert_eq!(targets(dir.path(), &[]), Vec::<PathBuf>::new());
    }

    #[test]
    fn names_are_shown_without_control_or_format_characters() {
        assert_eq!(printable("sqlite3"), "sqlite3");
        assert_eq!(printable("a\nb\u{1b}[31m"), "a?b?[31m");
        assert_eq!(printable("Café"), "Café");
        assert_eq!(printable("DB Browser for SQLite"), "DB Browser for SQLite");
        // A right-to-left override that would show "exe.lmth" backwards,
        // and the isolates and marks around it.
        assert_eq!(printable("a\u{202e}lmth.exe"), "a?lmth.exe");
        for c in [
            '\u{200b}',
            '\u{200c}',
            '\u{200d}',
            '\u{200e}',
            '\u{200f}',
            '\u{202a}',
            '\u{202b}',
            '\u{202c}',
            '\u{202d}',
            '\u{202e}',
            '\u{2066}',
            '\u{2067}',
            '\u{2068}',
            '\u{2069}',
            '\u{feff}',
            '\u{ad}',
            '\u{2060}',
            '\u{61c}',
            '\u{2028}',
            '\u{2029}',
            '\u{e0041}',
            '\u{85}',
        ] {
            assert_eq!(
                printable(&format!("x{c}y")),
                "x?y",
                "U+{:04X}",
                u32::from(c)
            );
        }
        // Letters, marks and spaces of other scripts stay.
        for name in ["Ableton Live 12", "réglage", "日本語", "e\u{301}", "\u{a0}"] {
            assert_eq!(printable(name), name);
        }
    }

    /// Nothing found: the holders are not looked for. Something found: they
    /// are, and a file nobody holds gives none.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn holders_are_looked_for_only_when_something_was_found() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        let mut clear = WriteChecks::default();
        fill(&mut clear, &master);
        assert_eq!(clear, WriteChecks::default());

        fs::write(dir.path().join("master.db-wal"), b"").unwrap();
        let mut found = WriteChecks {
            sidecars: vec!["master.db-wal".into()],
            ..WriteChecks::default()
        };
        fill(&mut found, &master);
        assert_eq!(found.holders, Some(vec![]));
        assert_eq!(found.holders_error, None);

        let mut running = WriteChecks {
            apps_running: vec![RunningApp::Rbxport],
            ..WriteChecks::default()
        };
        fill(&mut running, &master);
        assert_eq!(running.holders, Some(vec![]));
    }

    /// This process holding the database, then a sidecar file alone: it is
    /// named, with its pid, each time; once it lets go it is not. Through
    /// `/proc` on Linux and the real `lsof` on macOS.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn this_process_is_named_while_it_holds_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        let wal = dir.path().join("master.db-wal");
        fs::write(&master, b"db").unwrap();
        fs::write(&wal, b"").unwrap();
        let sidecars = ["master.db-wal".to_string()];
        let me = std::process::id();
        let named = |found: &[Holder]| found.iter().any(|h| h.pid == me && !h.name.is_empty());

        let held = fs::File::open(&master).unwrap();
        let found = look(&master, &sidecars).unwrap();
        assert!(named(&found), "{found:?}");
        drop(held);
        assert!(!named(&look(&master, &sidecars).unwrap()));

        let held = fs::File::open(&wal).unwrap();
        let found = look(&master, &sidecars).unwrap();
        assert!(named(&found), "the sidecar file alone: {found:?}");
        // Not a sidecar file the caller named: not looked for.
        assert!(!named(&look(&master, &[]).unwrap()));
        drop(held);
        assert!(!named(&look(&master, &sidecars).unwrap()));
    }
}
