//! The holders on Linux: `/proc`, with the standard library only (no
//! `unsafe`, no new crate).
//!
//! For each process in `/proc` whose open files this user may see (another
//! user's `/proc/<pid>/fd` gives `EACCES` and is passed over, as is a
//! process that ends during the look), each open file's link is read and
//! only its last component is compared with the targets' file names (in
//! NFC, ignoring case, as the listing compares names). Only a link that
//! names one of them is stat'ed, which follows it to the open file, and
//! that file is a holder's when its device and inode are a target's. So a
//! file named like the library's elsewhere is not counted; the library's
//! file reached through a bind mount, or through a hard link of the same
//! file name in another folder, is; a hard link under another file name is
//! not. No other file a program has open is stat'ed: its path is compared
//! and dropped, never kept or shown. The holder's name is
//! `/proc/<pid>/comm` (at most 15 bytes, as the kernel keeps it).
//!
//! The scan runs on a thread of its own, and the look waits for it up to
//! the holders' limit (5 s): a stat that hangs (a file system that does not
//! answer) leaves that thread behind, and the holders are not known. A
//! thread that panics is `internal`.
//!
//! The stat is kept, rather than reading `ino:` and `mnt_id:` from
//! `/proc/<pid>/fdinfo/<fd>`: a mount id maps to a device through
//! `/proc/self/mountinfo` only for mounts this process can see, and that
//! device is not the one a stat gives on btrfs subvolumes or overlayfs.
//!
//! It sees this user's processes only, unless run as root; with `/proc`
//! mounted `hidepid`, only those it shows; and not a process that keeps its
//! open files private (one that is not dumpable).

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use super::LIMIT;
use crate::error::{ErrorInfo, LibraryError};
use crate::library::in_use::compared;
use crate::library::model::Holder;

const PROC: &str = "/proc";

/// The processes that hold one of `files` open, in `/proc`'s order: the
/// scan of `/proc`, waited for up to the holders' limit.
pub(super) fn holders(files: &[PathBuf]) -> Result<Vec<Holder>, ErrorInfo> {
    let files = files.to_vec();
    within(LIMIT, move || holders_in(Path::new(PROC), &files))
}

/// Runs `scan` on a thread of its own and waits for it up to `limit`. Not
/// done by then: `unreadable`, and the thread is left to end by itself. A
/// scan that panics: `internal`.
fn within(
    limit: Duration,
    scan: impl FnOnce() -> Result<Vec<Holder>, ErrorInfo> + Send + 'static,
) -> Result<Vec<Holder>, ErrorInfo> {
    let (sender, answer) = mpsc::channel();
    thread::Builder::new()
        .name("rbx-sdk-holders".into())
        .spawn(move || {
            let _ = sender.send(scan());
        })
        .map_err(|e| {
            LibraryError::Unreadable(format!("cannot start the look through /proc: {e}")).info()
        })?;
    match answer.recv_timeout(limit) {
        Ok(found) => found,
        Err(RecvTimeoutError::Timeout) => Err(LibraryError::Unreadable(format!(
            "the look through /proc did not finish within {} s",
            limit.as_secs_f32()
        ))
        .info()),
        Err(RecvTimeoutError::Disconnected) => {
            Err(LibraryError::Internal("the look through /proc panicked".into()).info())
        }
    }
}

/// What the look compares: the targets' file names (their own and, for a
/// link, the file's it points at) and their device and inode numbers.
struct Wanted {
    names: Vec<String>,
    ids: Vec<(u64, u64)>,
}

impl Wanted {
    fn of(files: &[PathBuf]) -> Wanted {
        let mut wanted = Wanted {
            names: Vec::new(),
            ids: Vec::new(),
        };
        for file in files {
            let Ok(meta) = fs::metadata(file) else {
                continue;
            };
            wanted.ids.push((meta.dev(), meta.ino()));
            let real = fs::canonicalize(file).ok();
            for name in [file.file_name(), real.as_deref().and_then(Path::file_name)]
                .into_iter()
                .flatten()
            {
                wanted.names.push(compared(&name.to_string_lossy()));
            }
        }
        wanted
    }

    fn names(&self, name: &OsStr) -> bool {
        self.names.contains(&compared(&name.to_string_lossy()))
    }
}

/// [`holders`] in a `/proc` given, so a test can lay one out.
fn holders_in(proc_root: &Path, files: &[PathBuf]) -> Result<Vec<Holder>, ErrorInfo> {
    let wanted = Wanted::of(files);
    if wanted.ids.is_empty() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(proc_root).map_err(|e| {
        LibraryError::Unreadable(format!("cannot list {}: {e}", proc_root.display())).info()
    })?;
    let mut found = Vec::new();
    // An entry that cannot be read is a process that ended: passed over.
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        let process = entry.path();
        if holds(&process.join("fd"), &wanted) {
            // A process that ends before its name is read no longer holds
            // the file.
            if let Some(name) = comm(&process) {
                found.push(Holder { pid, name });
            }
        }
    }
    Ok(found)
}

/// One of the process's open files (`fd_dir` is its `/proc/<pid>/fd`) is
/// a target. A folder this user may not read (another user's process) or
/// that is gone (a process that ended) holds nothing.
fn holds(fd_dir: &Path, wanted: &Wanted) -> bool {
    let Ok(fds) = fs::read_dir(fd_dir) else {
        return false;
    };
    fds.flatten().any(|fd| {
        let link = fd.path();
        // The open file's path, compared by its last component and
        // dropped. A deleted file reads `<path> (deleted)` and so is not
        // named; a pipe or a socket has no such name.
        let named = fs::read_link(&link)
            .is_ok_and(|target| target.file_name().is_some_and(|name| wanted.names(name)));
        named
            && fs::metadata(&link).is_ok_and(|meta| wanted.ids.contains(&(meta.dev(), meta.ino())))
    })
}

/// The process's name, `/proc/<pid>/comm` without its newline; `None` when
/// it is gone.
fn comm(process: &Path) -> Option<String> {
    let bytes = fs::read(process.join("comm")).ok()?;
    let name = String::from_utf8_lossy(&bytes);
    Some(name.strip_suffix('\n').unwrap_or(&name).to_string())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// A `/proc` laid out in a temp folder: each process a folder with its
    /// `comm` and its `fd` links (plain symlinks follow and read as the
    /// kernel's do).
    struct FakeProc {
        root: tempfile::TempDir,
    }

    impl FakeProc {
        fn new() -> FakeProc {
            let root = tempfile::tempdir().unwrap();
            // Entries that are not processes.
            fs::create_dir(root.path().join("self")).unwrap();
            fs::write(root.path().join("uptime"), b"1 1\n").unwrap();
            FakeProc { root }
        }

        fn process(&self, pid: &str, name: &str, open: &[&Path]) {
            let dir = self.root.path().join(pid);
            fs::create_dir_all(dir.join("fd")).unwrap();
            fs::write(dir.join("comm"), format!("{name}\n")).unwrap();
            for (n, file) in open.iter().enumerate() {
                symlink(file, dir.join("fd").join(n.to_string())).unwrap();
            }
        }

        fn holders(&self, files: &[PathBuf]) -> Vec<Holder> {
            holders_in(self.root.path(), files).unwrap()
        }
    }

    fn holder(pid: u32, name: &str) -> Holder {
        Holder {
            pid,
            name: name.into(),
        }
    }

    #[test]
    fn the_processes_holding_a_target_are_named() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        let wal = dir.path().join("master.db-wal");
        let other = dir.path().join("other.db");
        fs::write(&master, b"db").unwrap();
        fs::write(&wal, b"").unwrap();
        fs::write(&other, b"").unwrap();
        // Another file of the same name, elsewhere.
        let elsewhere = tempfile::tempdir().unwrap();
        let same_name = elsewhere.path().join("master.db");
        fs::write(&same_name, b"db").unwrap();
        let socket = Path::new("socket:[4026]");

        let proc = FakeProc::new();
        proc.process("4121", "sqlitebrowser", &[socket, &other, &master]);
        proc.process("77", "python3", &[&wal]);
        proc.process("90", "cp", &[&same_name, &other]);
        proc.process("91", "idle", &[socket]);
        let files = [master.clone(), wal.clone()];
        // In `/proc`'s order; the caller sorts.
        let mut found = proc.holders(&files);
        found.sort();
        assert_eq!(
            found,
            [holder(77, "python3"), holder(4121, "sqlitebrowser")]
        );
        // The database alone: the sidecar file's holder is not named.
        assert_eq!(
            proc.holders(std::slice::from_ref(&master)),
            [holder(4121, "sqlitebrowser")]
        );
        // Nothing to look for.
        assert_eq!(proc.holders(&[]), []);
        assert_eq!(proc.holders(&[dir.path().join("gone.db")]), []);
    }

    /// The link's name is compared ignoring case and in NFC; the file it
    /// points at decides. A link given as the target is followed: a
    /// process holding the file it points at is named.
    #[test]
    fn names_are_compared_as_the_listing_compares_them() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("Caf\u{e9}.db");
        fs::write(&master, b"db").unwrap();
        let link = dir.path().join("CAFE\u{301}.DB");
        symlink(&master, &link).unwrap();
        let proc = FakeProc::new();
        proc.process("5", "upper", &[&link]);
        assert_eq!(
            proc.holders(std::slice::from_ref(&master)),
            [holder(5, "upper")]
        );

        let given = dir.path().join("given.db");
        symlink(&master, &given).unwrap();
        let proc = FakeProc::new();
        proc.process("6", "real", &[&master]);
        assert_eq!(proc.holders(&[given]), [holder(6, "real")]);
    }

    /// A hard link to the library's file under another file name is not
    /// counted (its name is not looked for); one under the same file name,
    /// in another folder, is.
    #[test]
    fn a_hard_link_counts_only_under_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        let renamed = dir.path().join("backup.db");
        fs::hard_link(&master, &renamed).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let same_name = elsewhere.join("master.db");
        fs::hard_link(&master, &same_name).unwrap();
        assert_eq!(
            fs::metadata(&renamed).unwrap().ino(),
            fs::metadata(&master).unwrap().ino()
        );
        let proc = FakeProc::new();
        proc.process("21", "renamed", &[&renamed]);
        proc.process("22", "same-name", &[&same_name]);
        assert_eq!(
            proc.holders(std::slice::from_ref(&master)),
            [holder(22, "same-name")]
        );
    }

    /// The scan is waited for up to the limit: one that does not finish is
    /// `unreadable`, one that panics is `internal`, and one that finishes
    /// gives its answer.
    #[test]
    fn the_scan_has_a_time_limit() {
        let limit = Duration::from_millis(200);
        let started = std::time::Instant::now();
        let error = within(limit, || {
            thread::sleep(Duration::from_secs(3));
            Ok(Vec::new())
        })
        .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(error.kind, crate::error::ErrorKind::Unreadable);
        assert!(
            error.message.contains("did not finish within 0.2 s"),
            "{}",
            error.message
        );
        let error = within(limit, || std::panic::panic_any("boom in the scan")).unwrap_err();
        assert_eq!(error.kind, crate::error::ErrorKind::Internal);
        assert_eq!(
            within(Duration::from_secs(20), || Ok(vec![holder(1, "a")])).unwrap(),
            [holder(1, "a")]
        );
    }

    /// A process whose open files cannot be read (another user's), or
    /// whose name is gone (it ended), is passed over; a `/proc` that cannot
    /// be listed is an error, not "nobody".
    #[test]
    fn what_cannot_be_read_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        let proc = FakeProc::new();
        proc.process("10", "ended", &[&master]);
        fs::remove_file(proc.root.path().join("10").join("comm")).unwrap();
        // No fd folder at all.
        fs::create_dir(proc.root.path().join("11")).unwrap();
        // A dangling link.
        proc.process("12", "dangling", &[&dir.path().join("master.db-wal")]);
        proc.process("13", "holder", &[&master]);
        assert_eq!(
            proc.holders(std::slice::from_ref(&master)),
            [holder(13, "holder")]
        );

        let error = holders_in(&dir.path().join("no-proc"), &[master]).unwrap_err();
        assert_eq!(error.kind, crate::error::ErrorKind::Unreadable);
        assert!(error.message.contains("cannot list"), "{}", error.message);
    }

    /// The real `/proc`: this process holding the file is named with its
    /// own `comm`.
    #[test]
    fn the_real_proc_names_this_process() {
        let dir = tempfile::tempdir().unwrap();
        let master = dir.path().join("master.db");
        fs::write(&master, b"db").unwrap();
        let held = fs::File::open(&master).unwrap();
        let me = std::process::id();
        let name = comm(&Path::new(PROC).join(me.to_string())).unwrap();
        let found = holders(std::slice::from_ref(&master)).unwrap();
        assert!(found.contains(&holder(me, &name)), "{found:?}");
        drop(held);
        let found = holders(&[master]).unwrap();
        assert!(found.iter().all(|h| h.pid != me), "{found:?}");
    }
}
