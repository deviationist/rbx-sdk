//! The temp copy and the installed-library refusal (ported from the golden
//! `reference` command, behaviour kept).
//!
//! The file given is only ever read as bytes. The library is opened on a
//! private copy, because a read-only open of a database with a hot journal
//! escalates to a read-write recovery open, and that must never reach a file
//! we were handed.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::model::LibraryOptions;
use crate::error::LibraryError;

/// What a successful open holds. Field order is drop order: the connection
/// closes before the folder it reads from is removed.
pub(super) struct Opened {
    pub db: rbl_db::Library,
    pub index: rbl_index::Library,
    pub dir: TempDir,
}

/// Runs an upstream call; a panic in it becomes [`LibraryError::Internal`].
pub(super) fn guard<T>(what: &str, f: impl FnOnce() -> T) -> Result<T, LibraryError> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        let detail = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "no message".to_string());
        LibraryError::Internal(format!("{what} panicked: {detail}"))
    })
}

/// The installed library's `master.db` paths, as upstream would open them:
/// the one rekordbox is set to use (`locate::Sources::configured_master_db`:
/// `masterDbDirectory`, else `options.json`'s `db-path`, else the default
/// folder, which is the live path even when `options.json` is malformed) and
/// what `rbl_db::detect()` resolves. Empty when this machine has no home to
/// look in, which is the normal case on a machine without Rekordbox.
pub(super) fn detect_installed() -> Result<Vec<PathBuf>, LibraryError> {
    guard("library detection", || {
        let mut found = Vec::new();
        if let Ok(sources) = rbl_db::locate::Sources::installed() {
            found.push(sources.configured_master_db());
        }
        if let Ok(location) = rbl_db::detect() {
            if !found.contains(&location.master_db) {
                found.push(location.master_db);
            }
        }
        found
    })
}

/// Copies one file and makes the copy owner-read-write (0600) whatever the
/// source's permission bits: a read-only source would give a read-only copy,
/// and a recovery open on it would fail. The source is opened for reading
/// only.
fn copy_private(from: &Path, to: &Path) -> io::Result<()> {
    let mut reader = fs::File::open(from)?;
    #[cfg(unix)]
    let mut writer = {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(to)?
    };
    #[cfg(not(unix))]
    let mut writer = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    io::copy(&mut reader, &mut writer)?;
    drop(writer);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(to, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Copies `source` and any `-wal`, `-shm` and `-journal` beside it into `dest`
/// as `master.db` (and its companions); returns the copy's path.
pub(super) fn copy_library(source: &Path, dest: &Path) -> io::Result<PathBuf> {
    let target = dest.join("master.db");
    copy_private(source, &target)?;
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut from = OsString::from(source.as_os_str());
        from.push(suffix);
        let from = PathBuf::from(from);
        if from.is_file() {
            let mut to = OsString::from(target.as_os_str());
            to.push(suffix);
            copy_private(&from, Path::new(&to))?;
        }
    }
    Ok(target)
}

/// True when both paths name the same file: the same canonical path, or on
/// unix the same device and inode (a hard link to the live file).
fn same_file(a: &Path, b: &Path) -> bool {
    if matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y) {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (fs::metadata(a), fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino();
        }
    }
    false
}

/// Refuses the installed library. `installed` is what upstream found
/// ([`detect_installed`]; empty when it found nothing). Both paths are
/// canonicalised, so a symlink or a `./` spelling of the live file is still
/// the live file, and on unix so is a hard link to it.
pub(super) fn refuse_installed(source: &Path, installed: &[PathBuf]) -> Result<(), LibraryError> {
    if installed.iter().any(|live| same_file(source, live)) {
        return Err(LibraryError::InstalledLibrary(format!(
            "{} is the installed library: pass a copy of master.db, never the live file",
            source.display()
        )));
    }
    Ok(())
}

fn new_temp_dir(base: Option<&Path>) -> Result<TempDir, LibraryError> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("rbx-sdk-library-");
    let dir = match base {
        Some(base) => builder.tempdir_in(base),
        None => builder.tempdir(),
    }
    .map_err(LibraryError::Io)?;
    // Mode 0700 whatever the umask or the `tempfile` default.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

fn copy_error(source: &Path, e: io::Error) -> LibraryError {
    match e.kind() {
        io::ErrorKind::NotFound => LibraryError::NotFound(source.display().to_string()),
        _ => LibraryError::Io(e),
    }
}

/// Copies `source` into a private temp folder (under `temp_base`, or the
/// system's) and opens that copy read-only. `installed` are the installed
/// library paths to refuse. The folder is removed on every failure path (it is a
/// [`TempDir`]).
pub(super) fn open_copy(
    source: &Path,
    options: &LibraryOptions,
    installed: &[PathBuf],
    temp_base: Option<&Path>,
) -> Result<Opened, LibraryError> {
    let metadata = fs::metadata(source).map_err(|e| copy_error(source, e))?;
    if !metadata.is_file() {
        return Err(LibraryError::Unreadable(format!(
            "{} is not a file",
            source.display()
        )));
    }
    refuse_installed(source, installed)?;

    let passphrase = match &options.passphrase {
        Some(passphrase) => passphrase.clone(),
        None => guard("deriving the passphrase", || {
            rbl_db::key::derive_password(rbl_db::key::REKORDBOX_DP)
        })?
        .map_err(|e| {
            LibraryError::Internal(format!("cannot derive the library passphrase: {e}"))
        })?,
    };

    let dir = new_temp_dir(temp_base)?;
    let master_db = copy_library(source, dir.path()).map_err(|e| copy_error(source, e))?;
    let location = rbl_db::LibraryLocation {
        master_db,
        share_root: dir.path().join("share"),
        passphrase,
        // Not the installed library: this is our own copy, and a recovery
        // open (if a hot journal needs one) is allowed on it.
        is_real_install: false,
    };
    let db = guard("opening the library copy", || {
        rbl_db::Library::open(location, rbl_db::OpenMode::ReadOnly)
    })?
    .map_err(|e| LibraryError::Unreadable(format!("cannot open the library copy: {e}")))?;
    let (index, _stats) = guard("loading the library index", || rbl_index::load(&db))?
        .map_err(|e| LibraryError::Unreadable(format!("cannot read the library copy: {e}")))?;
    Ok(Opened { db, index, dir })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture_library, LibrarySpec, FIXTURE_PASSPHRASE};

    fn options() -> LibraryOptions {
        LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.to_string()),
            ..LibraryOptions::default()
        }
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn copy_takes_companions_under_the_fixed_name() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::write(src.path().join("my copy.db"), b"db").unwrap();
        fs::write(src.path().join("my copy.db-wal"), b"wal").unwrap();
        fs::write(src.path().join("my copy.db-journal"), b"jr").unwrap();
        let out = copy_library(&src.path().join("my copy.db"), dst.path()).unwrap();
        assert_eq!(out, dst.path().join("master.db"));
        assert_eq!(fs::read(dst.path().join("master.db-wal")).unwrap(), b"wal");
        assert_eq!(
            fs::read(dst.path().join("master.db-journal")).unwrap(),
            b"jr"
        );
        assert!(!dst.path().join("master.db-shm").exists());
    }

    #[cfg(unix)]
    #[test]
    fn every_copied_file_is_0600_and_the_source_keeps_its_mode() {
        use std::os::unix::fs::PermissionsExt;
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        for (name, bits) in [("m.db", 0o400), ("m.db-wal", 0o644), ("m.db-shm", 0o666)] {
            let p = src.path().join(name);
            fs::write(&p, name.as_bytes()).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(bits)).unwrap();
        }
        let copy = copy_library(&src.path().join("m.db"), dst.path()).unwrap();
        for suffix in ["", "-wal", "-shm"] {
            let mut p = OsString::from(copy.as_os_str());
            p.push(suffix);
            assert_eq!(mode(Path::new(&p)), 0o600, "copy{suffix}");
        }
        assert_eq!(mode(&src.path().join("m.db")), 0o400);
        assert_eq!(mode(&src.path().join("m.db-wal")), 0o644);
    }

    #[test]
    fn the_installed_library_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("master.db");
        let b = dir.path().join("copy.db");
        fs::write(&a, b"x").unwrap();
        fs::write(&b, b"x").unwrap();
        let refused = |source: &Path, installed: &[PathBuf]| {
            matches!(
                refuse_installed(source, installed),
                Err(LibraryError::InstalledLibrary(_))
            )
        };
        assert!(refused(&a, std::slice::from_ref(&a)));
        assert!(refused(&a, &[dir.path().join("./master.db")]));
        assert!(refused(&a, &[b.clone(), a.clone()]));
        assert!(!refused(&b, std::slice::from_ref(&a)));
        assert!(!refused(&a, &[]));
        // An installed path that does not exist refuses nothing.
        assert!(!refused(&a, &[dir.path().join("gone.db")]));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_the_installed_library_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("master.db");
        let link = dir.path().join("link.db");
        fs::write(&a, b"x").unwrap();
        std::os::unix::fs::symlink(&a, &link).unwrap();
        let err = open_copy(&link, &options(), std::slice::from_ref(&a), None)
            .err()
            .unwrap();
        assert!(matches!(err, LibraryError::InstalledLibrary(_)), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn a_hard_link_to_the_installed_library_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("master.db");
        let link = dir.path().join("hard.db");
        fs::write(&a, b"x").unwrap();
        fs::hard_link(&a, &link).unwrap();
        assert!(matches!(
            refuse_installed(&link, std::slice::from_ref(&a)),
            Err(LibraryError::InstalledLibrary(_))
        ));
    }

    #[test]
    fn a_failed_open_leaves_no_temp_folder() {
        let src = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let junk = src.path().join("junk.db");
        fs::write(&junk, vec![0x5a_u8; 8192]).unwrap();
        let err = open_copy(&junk, &options(), &[], Some(base.path()))
            .err()
            .unwrap();
        assert!(matches!(err, LibraryError::Unreadable(_)), "{err}");
        assert_eq!(fs::read_dir(base.path()).unwrap().count(), 0);

        // A refused open and a missing file never leave one either.
        let master = fixture_library(src.path(), &LibrarySpec::default()).unwrap();
        assert!(open_copy(
            &master,
            &options(),
            std::slice::from_ref(&master),
            Some(base.path())
        )
        .is_err());
        assert!(open_copy(
            &src.path().join("none.db"),
            &options(),
            &[],
            Some(base.path())
        )
        .is_err());
        assert_eq!(fs::read_dir(base.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn the_temp_folder_is_private() {
        let src = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let master = fixture_library(src.path(), &LibrarySpec::default()).unwrap();
        let opened = open_copy(&master, &options(), &[], Some(base.path())).unwrap();
        assert_eq!(mode(opened.dir.path()), 0o700);
        assert_eq!(mode(&opened.dir.path().join("master.db")), 0o600);
        assert!(opened.dir.path().starts_with(base.path()));
    }

    #[test]
    fn a_panic_in_an_upstream_call_is_internal() {
        let err = guard("test call", || -> u8 { std::panic::panic_any("boom") }).unwrap_err();
        assert!(
            matches!(&err, LibraryError::Internal(m) if m.contains("boom")),
            "{err}"
        );
        assert_eq!(guard("ok", || 3).unwrap(), 3);
    }
}
