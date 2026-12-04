//! An add's analysis files on disk (feature `write`): the folders the
//! analysis path needs under the library's share folder, then each file
//! created new (never over a file), mode 0600, synced. These are the only
//! file writes of the edit surface; each site is a `[write]` entry of
//! `scripts/write-surface-allowlist.txt`. Upstream's `durable` helpers are
//! not used, so the write-surface guard sees every write.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Component, Path};

/// Syncs a folder, so a name made in it survives a crash. A no-op where a
/// folder cannot be opened to sync.
fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(folder)?.sync_all()?;
    }
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// Makes `folder` (which must lie under `share` and not exist) and every
/// folder between it and `share` that does not exist, each mode 0700.
///
/// Refused (`AlreadyExists`, `InvalidInput`): `folder` already there, a
/// path outside `share`, or a name on the way that exists and is not a
/// plain folder (a symlink included), so nothing is written through a link.
pub(crate) fn make_folder(share: &Path, folder: &Path) -> io::Result<()> {
    let rest = folder
        .strip_prefix(share)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "folder outside the share"))?;
    if !rest.components().all(|c| matches!(c, Component::Normal(_))) || rest.as_os_str().is_empty()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a plain folder under the share",
        ));
    }
    match fs::symlink_metadata(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} already exists", folder.display()),
            ))
        }
        Err(e) => return Err(e),
    }
    let mut at = share.to_path_buf();
    for name in rest.components() {
        let parent = at.clone();
        at.push(name);
        match fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_dir() => continue,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("{} is not a plain folder", at.display()),
                ))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        fs::create_dir(&at)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&at, fs::Permissions::from_mode(0o700))?;
        }
        sync_folder(&parent)?;
    }
    Ok(())
}

/// Writes `bytes` to a new file at `path`: created exclusively (an existing
/// file, or a link, fails with `AlreadyExists`), mode 0600, synced, and its
/// folder synced.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if let Some(folder) = path.parent() {
        sync_folder(folder)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn folders_are_made_below_the_share_only() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        fs::create_dir_all(share.join("PIONEER/USBANLZ")).unwrap();
        let folder = share.join("PIONEER/USBANLZ/abc/def-1");
        make_folder(&share, &folder).unwrap();
        assert!(folder.is_dir());
        #[cfg(unix)]
        {
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&share.join("PIONEER/USBANLZ/abc")), 0o700);
        }
        // There already: refused.
        let err = make_folder(&share, &folder).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        // Outside the share, or climbing out of it: refused.
        for bad in [
            dir.path().join("elsewhere"),
            share.join("PIONEER/../../out"),
            share.clone(),
        ] {
            let err = make_folder(&share, &bad).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{}", bad.display());
        }
        assert!(!dir.path().join("elsewhere").exists());
        assert!(!dir.path().join("out").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_on_the_way_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        let outside = dir.path().join("outside");
        fs::create_dir_all(&share).unwrap();
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, share.join("PIONEER")).unwrap();
        let err = make_folder(&share, &share.join("PIONEER/USBANLZ/x")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    #[test]
    fn a_file_is_written_new_and_never_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ANLZ0000.DAT");
        write_new(&path, b"first").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o600);
        let err = write_new(&path, b"second").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"first");
        #[cfg(unix)]
        {
            let target = dir.path().join("target");
            fs::write(&target, b"keep").unwrap();
            let link = dir.path().join("ANLZ0000.EXT");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert_eq!(
                write_new(&link, b"x").unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );
            assert_eq!(fs::read(&target).unwrap(), b"keep");
        }
    }
}
