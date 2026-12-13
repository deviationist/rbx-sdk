//! The folder an export goes to: the checks made before it is read, its
//! free space, and what it holds. Reads only: entries are stat'ed, the
//! folder's lock file is opened for reading (never made), and upstream's
//! readers read its manifest and rekordbox's record.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::model::{ExportRefusal, ExportRefusalReason, FolderState, FolderWriter};
use crate::error::LibraryError;
use crate::library::{detect_installed, folder_of};

fn refusal(reason: ExportRefusalReason, message: String) -> ExportRefusal {
    ExportRefusal { reason, message }
}

/// The folder checks of *What the SDK refuses first*
/// (`docs/usb-export.md`), before anything in the folder is read:
///
/// - not there, or not a folder: `not_found` (the app's own refusal,
///   "That device is no longer connected.", `commands.rs:2212`);
/// - a symlink: `target_unsafe` (upstream's export would follow it);
/// - `/`, the user's home folder or a top-level system folder, resolved:
///   `target_unsafe` ([`system_folder`]; the SDK's own, stricter than the
///   app, decision 11 of cycle 4);
/// - inside the library's folder (the one holding the `master.db` given)
///   or the installed library's, or holding either: `target_unsafe`
///   (upstream's export would write beside the library). Compared after
///   resolving links, so another spelling of the same folder is caught.
///
/// `library` is the `master.db` path given to the copy. A failure to find
/// the installed library is `Err`.
pub(crate) fn check(
    folder: &Path,
    library: &Path,
) -> Result<Result<(), ExportRefusal>, LibraryError> {
    let shown = folder.display();
    let meta = match fs::symlink_metadata(folder) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Err(refusal(
                ExportRefusalReason::NotFound,
                format!("{shown} does not exist: there is no folder to export to"),
            )))
        }
        Err(e) => {
            return Ok(Err(refusal(
                ExportRefusalReason::TargetUnsafe,
                format!("{shown} cannot be read: {e}"),
            )))
        }
    };
    if meta.file_type().is_symlink() {
        return Ok(Err(refusal(
            ExportRefusalReason::TargetUnsafe,
            format!("{shown} is a symlink: give the folder itself"),
        )));
    }
    if !meta.is_dir() {
        return Ok(Err(refusal(
            ExportRefusalReason::NotFound,
            format!("{shown} is not a folder: there is no folder to export to"),
        )));
    }
    let Ok(target) = fs::canonicalize(folder) else {
        return Ok(Err(refusal(
            ExportRefusalReason::TargetUnsafe,
            format!("{shown} cannot be resolved"),
        )));
    };
    if let Some(what) = system_folder(&target) {
        return Ok(Err(refusal(
            ExportRefusalReason::TargetUnsafe,
            format!(
                "{shown} is {what}: an export writes Contents/ and PIONEER/ at the top of the \
                 folder it is given; give a folder of its own (a stick's mount point, or a \
                 folder below one)"
            ),
        )));
    }
    let mut libraries: Vec<(PathBuf, &str)> = vec![(folder_of(library), "the library's folder")];
    for installed in detect_installed()? {
        libraries.push((folder_of(&installed), "the installed library's folder"));
    }
    for (path, what) in libraries {
        let Ok(resolved) = fs::canonicalize(&path) else {
            continue;
        };
        if target.starts_with(&resolved) {
            return Ok(Err(refusal(
                ExportRefusalReason::TargetUnsafe,
                format!(
                    "{shown} is inside {what} ({}): an export would write beside the library",
                    path.display()
                ),
            )));
        }
        if resolved.starts_with(&target) {
            return Ok(Err(refusal(
                ExportRefusalReason::TargetUnsafe,
                format!(
                    "{shown} holds {what} ({}): an export would write beside the library",
                    path.display()
                ),
            )));
        }
    }
    Ok(Ok(()))
}

/// The top-level folders of Linux and macOS that an export must never be
/// given as its folder: an export writes `Contents/` and `PIONEER/` (and its
/// lock file) at the top of the folder it is given. Compared after
/// resolving links, each entry resolved too, so `/tmp` on macOS (a link to
/// `/private/tmp`) is caught either way. A folder below one of them (a
/// stick's mount point under `/media/...` or `/Volumes/<name>`, a test
/// folder under `/tmp/...`) is fine.
const SYSTEM_FOLDERS: &[&str] = &[
    "/Applications",
    "/Library",
    "/Network",
    "/System",
    "/Users",
    "/Volumes",
    "/bin",
    "/boot",
    "/cores",
    "/dev",
    "/etc",
    "/home",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/media",
    "/opt",
    "/private",
    "/private/etc",
    "/private/tmp",
    "/private/var",
    "/proc",
    "/root",
    "/run",
    "/sbin",
    "/snap",
    "/srv",
    "/sys",
    "/tmp",
    "/usr",
    "/var",
];

/// What `target` (resolved) is, when it is `/`, the user's home folder or a
/// top-level system folder ([`SYSTEM_FOLDERS`]); `None` for any other
/// folder.
///
/// The SDK's own refusal, stricter than rbxport's app, which is given only
/// the mount points it lists: decision 11 of cycle 4
/// (`docs/plans/usb-export.md`, *Decisions recorded*), a marked departure.
/// Only paths are compared (each resolved): nothing in those folders is
/// read.
pub(crate) fn system_folder(target: &Path) -> Option<&'static str> {
    if target.parent().is_none() {
        return Some("the root of the file system");
    }
    let resolved = |path: &Path| fs::canonicalize(path).ok();
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        if resolved(Path::new(&home)).is_some_and(|home| home == target) {
            return Some("the user's home folder");
        }
    }
    SYSTEM_FOLDERS
        .iter()
        .any(|folder| {
            let folder = Path::new(folder);
            folder == target
                || (!MOUNT_PARENTS.contains(&folder.to_str().unwrap_or_default())
                    && resolved(folder).is_some_and(|f| f == target))
        })
        .then_some("a top-level system folder")
}

/// The folders volumes are mounted under: compared as spelled, never
/// resolved, so the check does not even stat them.
const MOUNT_PARENTS: &[&str] = &["/media", "/run", "/Volumes"];

/// The folder's lock, taken shared without waiting, as upstream's own
/// non-waiting lease (`rbl_core::durable::try_read_lease`): `Ok(None)`
/// when the folder has no lock file (none is made), `Err` with
/// `folder_busy` when another program holds it. Held while the folder is
/// read, so no export can start writing meanwhile.
pub(crate) fn lease(
    folder: &Path,
) -> Result<Result<Option<fs::File>, ExportRefusal>, LibraryError> {
    match rbl_core::durable::try_read_lease(folder) {
        Ok(lease) => Ok(Ok(lease)),
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(Err(refusal(
            ExportRefusalReason::FolderBusy,
            format!(
                "{} is being written by another program (it holds the folder's write lock): \
                 try again when it is done",
                folder.display()
            ),
        ))),
        Err(e) => Err(LibraryError::Io(e)),
    }
}

/// What a folder holds, its writer and whether its export is this
/// library's (`db_id`: the copy's `DBID`, 0 when unread). Read under the
/// lease, after the journal check.
pub(crate) struct Held {
    pub state: FolderState,
    pub writer: Option<FolderWriter>,
    pub this_library: Option<bool>,
}

/// Reads [`Held`] from `folder`: the export roots' libraries, rbxport's
/// manifest (`rbl_export::Manifest::load`) and rekordbox's sync record
/// (`rbl_export::sync_record::read`). `this_library` is the app's
/// `held_on_stick` rule (`commands.rs:1339`) for a manifest; with no
/// manifest, whether rekordbox's record names `db_id`.
pub(crate) fn held(folder: &Path, db_id: u64) -> Held {
    let manifest = rbl_export::Manifest::load(folder);
    let record = rbl_export::sync_record::read(folder);
    let library = ["PIONEER", ".PIONEER"].iter().any(|root| {
        let dir = folder.join(root).join("rekordbox");
        dir.join("export.pdb").exists() || dir.join("exportLibrary.db").exists()
    });
    let state = if library || manifest.is_some() {
        FolderState::Export
    } else {
        FolderState::Empty
    };
    let writer = match (&manifest, &record, library) {
        (Some(_), _, _) => Some(FolderWriter::Rbxport),
        (None, Some(_), _) => Some(FolderWriter::Rekordbox),
        (None, None, true) => Some(FolderWriter::Unknown),
        (None, None, false) => None,
    };
    let this_library = match (&manifest, &record) {
        (Some(manifest), record) => Some(
            manifest.db_id == db_id
                || (manifest.db_id == 0
                    && db_id != 0
                    && record.as_ref().is_some_and(|r| r.db_id == db_id)),
        ),
        (None, Some(record)) => Some(db_id != 0 && record.db_id == db_id),
        (None, None) => None,
    };
    Held {
        state,
        writer,
        this_library,
    }
}

/// The folder's free space, as upstream's export reads it
/// (`fs2::available_space`); `None` when it cannot be read. A test's
/// stand-in answers instead when one is set on this thread.
pub(crate) fn available_space(folder: &Path) -> Option<u64> {
    if let Some(bytes) = stand_in::current() {
        return Some(bytes);
    }
    fs2::available_space(folder).ok()
}

/// The root spelling the app picks for a volume with no export library yet:
/// the file system of the listed device mounted at `folder`
/// (`rbl_devices::list`, `ExportRoot::for_file_system`), `.PIONEER` on
/// HFS+, else `None` (upstream's `PIONEER`). A folder that is not a listed
/// device's mount point is `None`, as in the app.
///
/// `write_export`, `commands.rs:2575` to `:2578`. The device list asks the
/// OS for its volumes and the space on each; it reads nothing on them. A
/// test's stand-in answers instead when one is set on this thread
/// (`testing::with_volume_file_system`), so no test lists this machine's
/// volumes.
#[cfg(feature = "write")]
pub(crate) fn preferred_root(folder: &Path) -> Option<rbl_export::ExportRoot> {
    let file_system = match volume_stand_in::current() {
        Some(volume_stand_in::Volume(file_system)) => file_system,
        None => rbl_devices::list()
            .into_iter()
            .find(|device| device.mount_point == folder)
            .map(|device| device.file_system),
    };
    file_system.and_then(|fs| rbl_export::ExportRoot::for_file_system(&fs))
}

/// The test stand-in for [`preferred_root`]'s device list: the file system
/// the folder's volume reports, `None` for a folder that is no listed
/// device's mount point.
pub(crate) mod volume_stand_in {
    use std::cell::RefCell;

    /// What the stand-in answers for every folder.
    #[derive(Clone)]
    #[cfg_attr(not(feature = "write"), allow(dead_code))]
    pub(crate) struct Volume(pub Option<String>);

    thread_local! {
        static VOLUME: RefCell<Option<Volume>> = const { RefCell::new(None) };
    }

    /// What this thread's stand-in answers, if one is set.
    #[cfg_attr(not(feature = "write"), allow(dead_code))]
    pub(crate) fn current() -> Option<Volume> {
        VOLUME.with(|v| v.borrow().clone())
    }

    /// Sets (or with `None` clears) this thread's stand-in; gives the one
    /// it replaces.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(crate) fn replace(volume: Option<Volume>) -> Option<Volume> {
        VOLUME.with(|v| v.replace(volume))
    }
}

/// The test stand-in for [`available_space`] (`testing::with_free_space`).
pub(crate) mod stand_in {
    use std::cell::Cell;

    thread_local! {
        static FREE: Cell<Option<u64>> = const { Cell::new(None) };
    }

    /// What this thread's stand-in answers, if one is set.
    pub(crate) fn current() -> Option<u64> {
        FREE.with(Cell::get)
    }

    /// Sets (or with `None` clears) this thread's stand-in; gives the one
    /// it replaces.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(crate) fn replace(bytes: Option<u64>) -> Option<u64> {
        FREE.with(|free| free.replace(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decision 11 of cycle 4, on paths alone (no export is pointed at
    /// them): `/`, the home folder and each top-level system folder are
    /// refused, resolved; a folder below one is not. The mount parents are
    /// compared as spelled, never stat'ed.
    #[test]
    fn the_root_the_home_folder_and_the_system_folders() {
        assert_eq!(
            system_folder(Path::new("/")),
            Some("the root of the file system")
        );
        if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
            let home = fs::canonicalize(home).unwrap();
            assert_eq!(system_folder(&home), Some("the user's home folder"));
        }
        for folder in ["/tmp", "/usr", "/etc", "/var", "/bin", "/home", "/opt"] {
            if let Ok(resolved) = fs::canonicalize(folder) {
                assert_eq!(
                    system_folder(&resolved),
                    Some("a top-level system folder"),
                    "{folder} as {}",
                    resolved.display()
                );
            }
        }
        for folder in ["/media", "/Volumes", "/run", "/Users", "/System"] {
            assert_eq!(
                system_folder(Path::new(folder)),
                Some("a top-level system folder"),
                "{folder}"
            );
        }
        for below in [
            "/media/dj/STICK",
            "/run/media/dj/STICK",
            "/Volumes/STICK",
            "/srv/music/usb",
        ] {
            assert_eq!(system_folder(Path::new(below)), None, "{below}");
        }
        let temp = tempfile::tempdir().unwrap();
        let below = fs::canonicalize(temp.path()).unwrap();
        assert_eq!(system_folder(&below), None, "{}", below.display());
    }
}
