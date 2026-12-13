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
/// (`docs/usb-export.md`), before anything in the folder is written:
///
/// - not there, or not a folder: `not_found` (the app's own refusal,
///   "That device is no longer connected.", `commands.rs:2212`);
/// - a symlink, however it is spelled (`link/` too): `target_unsafe`
///   (upstream's export would follow it);
/// - `/`, a folder directly under `/`, or the user's home folder or a
///   folder above it, resolved: `target_unsafe` ([`system_folder`]; the
///   SDK's own, stricter than the app, decision 11 of cycle 4);
/// - inside the library's folder (the one holding the `master.db` given)
///   or the installed library's, or holding either: `target_unsafe`
///   (upstream's export would write beside the library). Compared after
///   resolving links, so another spelling of the same folder is caught;
/// - holding a symlink anywhere under it: `target_unsafe`, naming it
///   ([`first_link`]; the SDK's own, decision 12 of cycle 4). Upstream's
///   export follows links under its destination (its folders made, its
///   publication's renames, the removal of audio its manifest owns), so a
///   link would let it write, or a later export delete, outside the
///   folder. The folder is listed for it (entries stat'ed, nothing
///   followed), last, after every check that needs no listing.
///
/// `library` is the `master.db` path given to the copy. A failure to find
/// the installed library is `Err`.
pub(crate) fn check(
    folder: &Path,
    library: &Path,
) -> Result<Result<(), ExportRefusal>, LibraryError> {
    let shown = folder.display();
    // As spelled without a trailing `/` (or `/.`): `lstat("link/")`
    // follows the link.
    let meta = match fs::symlink_metadata(folder.components().collect::<PathBuf>()) {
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
    if let Some(what) = system_folder(&target, home_folder().as_deref()) {
        return Ok(Err(refusal(
            ExportRefusalReason::TargetUnsafe,
            format!(
                "{shown} is {what}: an export writes Contents/ and PIONEER/ at the top of the \
                 folder it is given; give a folder of its own below it (a device mounted \
                 directly under / is refused too: give a folder on it)"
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
    match listing(folder) {
        Ok(found) => {
            if let Some(refused) = link_refusal(folder, &found) {
                return Ok(Err(refused));
            }
        }
        Err(e) => {
            return Ok(Err(refusal(
                ExportRefusalReason::TargetUnsafe,
                format!("{shown} cannot be listed: {e}"),
            )))
        }
    }
    Ok(Ok(()))
}

/// The first symlink a listing holds, by its path relative to the folder.
pub(crate) fn first_link(found: &Listing) -> Option<&str> {
    found
        .iter()
        .find(|(_, entry)| entry.kind == Kind::Link)
        .map(|(path, _)| path.as_str())
}

/// `target_unsafe` for a folder whose listing holds a symlink, naming it
/// and where it points (decision 12 of cycle 4).
pub(crate) fn link_refusal(folder: &Path, found: &Listing) -> Option<ExportRefusal> {
    let link = first_link(found)?;
    let points = fs::read_link(folder.join(link))
        .map(|to| format!(" (to {})", to.display()))
        .unwrap_or_default();
    Some(refusal(
        ExportRefusalReason::TargetUnsafe,
        format!(
            "{} holds a symlink, {link}{points}: an export follows links under its folder, so it \
             could write, or a later export delete, outside it; replace the link with the folder \
             or file itself",
            folder.display()
        ),
    ))
}

/// The user's home folder: `HOME`, else the user's entry in the system's
/// user database (`dirs::home_dir` asks both); `None` when neither gives
/// one.
pub(crate) fn home_folder() -> Option<PathBuf> {
    dirs::home_dir().filter(|home| !home.as_os_str().is_empty())
}

/// What `target` (resolved) is, when an export must never be given it;
/// `None` for any other folder. `home` is the user's home folder
/// ([`home_folder`]); without one every folder is refused, to be safe.
///
/// 1. `/`.
/// 2. A folder directly under `/`: the resolved target has one component,
///    or is where one of `/`'s entries that is a symlink resolves to
///    (`/bin` to `/usr/bin`, macOS's `/tmp`, `/var` and `/etc` to
///    `/private/...`, `/home` to `/var/home`). Only `/`'s symlink entries
///    are resolved; nothing else in `/` is read. A device mounted directly
///    under `/` is refused too: give a folder on it.
/// 3. macOS's data volume, `/System/Volumes/Data`.
/// 4. The user's home folder, or a folder above it, resolved.
///
/// Any other folder is fine: a stick's mount point under `/media/...`,
/// `/run/media/...` or `/Volumes/<name>`, a folder under `/tmp/...`.
///
/// The SDK's own refusal, stricter than rbxport's app, which is given only
/// the mount points it lists: decision 11 of cycle 4
/// (`docs/plans/usb-export.md`, *Decisions recorded*), a marked departure.
pub(crate) fn system_folder(target: &Path, home: Option<&Path>) -> Option<&'static str> {
    if target.parent().is_none() {
        return Some("the root of the file system");
    }
    if target.components().count() == 2 {
        return Some("a folder directly under /");
    }
    if top_level_links().iter().any(|resolved| resolved == target) {
        return Some("a folder directly under / (through a link there)");
    }
    let data = Path::new("/System/Volumes/Data");
    if target == data || fs::canonicalize(data).is_ok_and(|d| d == target) {
        return Some("the system's data volume");
    }
    let Some(home) = home else {
        return Some("a folder checked against no home folder (none was found)");
    };
    let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    if home.starts_with(target) {
        return Some("the user's home folder or a folder above it");
    }
    None
}

/// Where each entry of `/` that is a symlink resolves to.
fn top_level_links() -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir("/") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_symlink()))
        .filter_map(|e| fs::canonicalize(e.path()).ok())
        .collect()
}

/// What an entry is, as `symlink_metadata` gives it (links not followed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Dir,
    File,
    Link,
    Other,
}

/// One entry of a listing: its kind, size and modification time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    pub kind: Kind,
    pub size: u64,
    pub modified_ns: i128,
}

/// Every entry under a folder, by its path relative to the folder
/// (`/`-separated), links not followed.
pub(crate) type Listing = std::collections::BTreeMap<String, Entry>;

/// A time in nanoseconds since the epoch (negative before it); 0 when the
/// file system gives none.
pub(crate) fn nanos(time: io::Result<std::time::SystemTime>) -> i128 {
    match time.map(|t| t.duration_since(std::time::UNIX_EPOCH)) {
        Ok(Ok(after)) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
        Ok(Err(before)) => -i128::try_from(before.duration().as_nanos()).unwrap_or(i128::MAX),
        Err(_) => 0,
    }
}

fn entry(meta: &fs::Metadata) -> Entry {
    let kind = if meta.file_type().is_symlink() {
        Kind::Link
    } else if meta.is_dir() {
        Kind::Dir
    } else if meta.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    Entry {
        kind,
        size: if kind == Kind::Dir { 0 } else { meta.len() },
        modified_ns: nanos(meta.modified()),
    }
}

/// The folder's listing: every entry under it, its kind, size and time.
/// Folders are entered, links never followed. An entry that goes while
/// the folder is listed is left out; a folder that cannot be read (a
/// volume's `.Trashes`, `lost+found`) is listed and not entered. `Err`
/// only when the folder itself cannot be read.
pub(crate) fn listing(folder: &Path) -> io::Result<Listing> {
    fn walk(dir: &Path, prefix: &str, out: &mut Listing) -> io::Result<()> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let name = item.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let found = entry(&meta);
            out.insert(relative.clone(), found);
            if found.kind == Kind::Dir {
                match walk(&path, &relative, out) {
                    Ok(()) => {}
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound
                        ) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(())
    }
    let mut out = Listing::new();
    walk(folder, "", &mut out)?;
    Ok(out)
}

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
    /// rbxport's manifest and rekordbox's sync record, as read (for the
    /// folder reads, `reads`).
    pub manifest: Option<rbl_export::Manifest>,
    pub record: Option<rbl_export::SyncRecord>,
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
        manifest,
        record,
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
/// `write_export`, `commands.rs:2575` to `:2578`. The app is given only a
/// listed device's mount point, spelled as the list spells it; the SDK
/// takes any spelling, so the two sides are compared resolved
/// ([`listed_file_system`]): `.`, `..` or a link on the way to a mount
/// point still finds its device.
///
/// The device list asks the OS for every volume and the space on each
/// (which wakes an automounted network share); it reads nothing on them.
/// So it is asked only when the folder is itself a mount point
/// ([`is_mount_point`]): any other folder is no device's mount point, so
/// the list could not match it, and the answer, `None`, is the app's. A
/// test's stand-in answers instead when one is set on this thread
/// (`testing::with_volume_file_system`), so no test lists this machine's
/// volumes.
#[cfg(feature = "write")]
pub(crate) fn preferred_root(folder: &Path) -> Option<rbl_export::ExportRoot> {
    let file_system = if let Some(volume_stand_in::Volume(file_system)) = volume_stand_in::current()
    {
        file_system
    } else {
        let target = fs::canonicalize(folder).ok()?;
        if !is_mount_point(&target) {
            return None;
        }
        listed_file_system(
            &target,
            rbl_devices::list()
                .into_iter()
                .map(|device| (device.mount_point, device.file_system)),
        )
    };
    file_system.and_then(|fs| rbl_export::ExportRoot::for_file_system(&fs))
}

/// The file system of the listed device mounted at `target` (resolved):
/// each mount point is compared as the list spells it and resolved, so a
/// device listed by a link's spelling is found too. `None` when no listed
/// device is mounted there.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
fn listed_file_system(
    target: &Path,
    devices: impl IntoIterator<Item = (PathBuf, String)>,
) -> Option<String> {
    devices
        .into_iter()
        .find(|(mount_point, _)| {
            mount_point == target || fs::canonicalize(mount_point).is_ok_and(|m| m == target)
        })
        .map(|(_, file_system)| file_system)
}

/// Whether `target` (resolved) is a mount point: `/`, or a folder on
/// another device than its parent folder (`st_dev`). The only folders a
/// device list can name. A folder whose device cannot be read is taken as
/// one, so the list decides; so is every folder where `st_dev` is not
/// read (not Unix).
#[cfg(unix)]
#[cfg_attr(not(feature = "write"), allow(dead_code))]
fn is_mount_point(target: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Some(parent) = target.parent() else {
        return true;
    };
    match (fs::metadata(target), fs::metadata(parent)) {
        (Ok(here), Ok(above)) => here.dev() != above.dev(),
        _ => true,
    }
}

#[cfg(not(unix))]
#[cfg_attr(not(feature = "write"), allow(dead_code))]
fn is_mount_point(_target: &Path) -> bool {
    true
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
    /// them): `/`, every folder directly under it (by its own spelling and
    /// resolved through `/`'s links), the data volume, and the home folder
    /// and every folder above it are refused; a folder below any of them
    /// is not. Without a home folder, everything is refused.
    #[test]
    fn the_root_its_children_and_the_home_folder() {
        let home = Path::new("/srv/users/dj");
        let refused = |path: &str| system_folder(Path::new(path), Some(home));
        assert_eq!(refused("/"), Some("the root of the file system"));
        for top in [
            "/tmp", "/usr", "/etc", "/var", "/home", "/opt", "/srv", "/media", "/Volumes",
            "/Users", "/System", "/Library", "/stick",
        ] {
            assert_eq!(refused(top), Some("a folder directly under /"), "{top}");
        }
        assert_eq!(
            refused("/System/Volumes/Data"),
            Some("the system's data volume")
        );
        for above in ["/srv/users", "/srv/users/dj"] {
            assert_eq!(
                refused(above),
                Some("the user's home folder or a folder above it"),
                "{above}"
            );
        }
        for below in [
            "/media/dj/STICK",
            "/run/media/dj/STICK",
            "/Volumes/STICK",
            "/tmp/test-stick",
            "/srv/users/dj/Music/usb",
            "/srv/users/other",
            "/usr/local",
        ] {
            assert_eq!(refused(below), None, "{below}");
        }
        assert!(system_folder(Path::new("/media/dj/STICK"), None).is_some());
        // `/`'s links, resolved: whatever they point at is refused (on a
        // merged `/usr`, `/bin` is `/usr/bin`; on macOS, `/tmp` is
        // `/private/tmp`).
        for link in top_level_links() {
            assert!(
                system_folder(&link, Some(home)).is_some(),
                "{}",
                link.display()
            );
        }
        // This machine's home folder, resolved, and the one `dirs` gives.
        if let Some(found) = home_folder() {
            if let Ok(resolved) = fs::canonicalize(&found) {
                assert!(system_folder(&resolved, Some(&found)).is_some());
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let below = fs::canonicalize(temp.path()).unwrap();
        assert_eq!(
            system_folder(&below, Some(home)),
            None,
            "{}",
            below.display()
        );
    }

    /// Decision 12 of cycle 4: a symlink anywhere under the folder is
    /// found and named, and nothing is followed to find it.
    #[test]
    fn a_link_under_the_folder_is_named() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("PIONEER/rekordbox")).unwrap();
        fs::write(dir.path().join("PIONEER/rekordbox/export.pdb"), b"x").unwrap();
        assert!(link_refusal(dir.path(), &listing(dir.path()).unwrap()).is_none());
        let elsewhere = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("PIONEER/USBANLZ")).unwrap();
        let found = listing(dir.path()).unwrap();
        assert_eq!(first_link(&found), Some("PIONEER/USBANLZ"));
        let refused = link_refusal(dir.path(), &found).unwrap();
        assert_eq!(refused.reason, ExportRefusalReason::TargetUnsafe);
        assert!(
            refused.message.contains("holds a symlink, PIONEER/USBANLZ"),
            "{}",
            refused.message
        );
    }

    /// The device list is matched with both sides resolved: `.`, `..` or a
    /// link on the way to a mount point finds its device, and so does a
    /// device the list names by a link's spelling.
    #[test]
    fn a_mount_point_is_found_however_it_is_spelled() {
        let dir = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        let stick = base.join("STICK");
        fs::create_dir(&stick).unwrap();
        let link = base.join("link");
        std::os::unix::fs::symlink(&stick, &link).unwrap();
        let listed = |at: &Path| vec![(at.to_path_buf(), "hfs".to_owned())];
        for spelled in [stick.join("."), stick.join("../STICK"), link.clone()] {
            let target = fs::canonicalize(&spelled).unwrap();
            assert_eq!(
                listed_file_system(&target, listed(&stick)).as_deref(),
                Some("hfs"),
                "{}",
                spelled.display()
            );
        }
        assert_eq!(
            listed_file_system(&stick, listed(&link)).as_deref(),
            Some("hfs")
        );
        assert_eq!(listed_file_system(&base, listed(&stick)), None);
        assert_eq!(listed_file_system(&stick, Vec::new()), None);
    }

    /// Only a mount point asks the device list: a folder on its parent's
    /// device is none.
    #[test]
    fn a_folder_on_its_parents_device_is_no_mount_point() {
        let dir = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(dir.path()).unwrap();
        fs::create_dir(base.join("STICK")).unwrap();
        assert!(!is_mount_point(&base.join("STICK")));
        assert!(is_mount_point(Path::new("/")));
        #[cfg(target_os = "linux")]
        assert!(is_mount_point(Path::new("/proc")));
    }

    /// A folder that cannot be read is listed and not entered.
    #[test]
    fn an_unreadable_folder_is_listed_not_entered() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let closed = dir.path().join(".Trashes");
        fs::create_dir(&closed).unwrap();
        fs::write(closed.join("x"), b"x").unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        let found = listing(dir.path());
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o755)).unwrap();
        let found = found.unwrap();
        assert!(found.contains_key(".Trashes"));
        // Root reads anything: then the file is listed too.
        assert!(found.len() <= 2, "{found:?}");
    }
}
