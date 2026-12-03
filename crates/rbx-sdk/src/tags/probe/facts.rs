//! File-system facts the probe records: owner, group, mode, link count and
//! extended attributes. Reads metadata only; nothing is created or changed.

use std::path::Path;

use super::Runner;

/// The `system.*` attribute names the folder probe asks for by name: a file
/// system may hold them without listing them.
pub(super) const POSIX_DEFAULT_ACL: &str = "system.posix_acl_default";
pub(super) const NFS4_ACL: &str = "system.nfs4_acl";

/// Owner, group, mode and link count of a path (symlinks are not followed by
/// the callers; the tool reports them and never probes them).
pub(super) struct Meta {
    pub uid: u32,
    pub gid: u32,
    pub mode: u32,
    pub links: u64,
    pub size: u64,
}

#[cfg(unix)]
pub(super) fn meta(path: &Path) -> std::io::Result<Meta> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(path)?;
    Ok(Meta {
        uid: m.uid(),
        gid: m.gid(),
        mode: m.mode(),
        links: m.nlink(),
        size: m.len(),
    })
}

#[cfg(not(unix))]
pub(super) fn meta(path: &Path) -> std::io::Result<Meta> {
    let m = std::fs::metadata(path)?;
    Ok(Meta {
        uid: 0,
        gid: 0,
        mode: 0,
        links: 1,
        size: m.len(),
    })
}

/// `0640`-style text for the permission bits (and setuid/setgid/sticky).
pub(super) fn mode_text(mode: u32) -> String {
    format!("{:04o}", mode & 0o7777)
}

pub(super) fn in_group(runner: &Runner, gid: u32) -> bool {
    runner.groups.contains(&gid)
}

/// The names of the extended attributes of `path`. A file system without
/// extended attributes has none.
#[cfg(unix)]
pub(super) fn xattr_names(path: &Path) -> Result<Vec<String>, String> {
    use rustix::io::Errno;
    let size = match rustix::fs::listxattr_query(path) {
        Ok(size) => size,
        Err(Errno::NOTSUP) => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    if size == 0 {
        return Ok(Vec::new());
    }
    // The list can grow between the two calls; a little room and one retry.
    let mut buf = vec![0u8; size + 256];
    let len = match rustix::fs::listxattr(path, &mut buf[..]) {
        Ok(len) => len,
        Err(Errno::NOTSUP) => return Ok(Vec::new()),
        Err(e) => return Err(e.to_string()),
    };
    let mut names: Vec<String> = buf[..len]
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect();
    names.sort();
    Ok(names)
}

#[cfg(not(unix))]
pub(super) fn xattr_names(_path: &Path) -> Result<Vec<String>, String> {
    Ok(Vec::new())
}

/// The value of the attribute `name` of `path`.
#[cfg(unix)]
pub(super) fn read_xattr(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    let size = rustix::fs::getxattr_query(path, name).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; size + 64];
    let len = rustix::fs::getxattr(path, name, &mut buf[..]).map_err(|e| e.to_string())?;
    buf.truncate(len);
    Ok(buf)
}

#[cfg(not(unix))]
pub(super) fn read_xattr(_path: &Path, _name: &str) -> Result<Vec<u8>, String> {
    Err("not unix".into())
}

/// Whether the runner can create files in the folder (`access` for write and
/// search), by the real user and groups.
#[cfg(unix)]
pub(super) fn can_write_folder(path: &Path) -> bool {
    use rustix::fs::Access;
    rustix::fs::access(path, Access::WRITE_OK | Access::EXEC_OK).is_ok()
}

#[cfg(not(unix))]
pub(super) fn can_write_folder(_path: &Path) -> bool {
    false
}

/// Whether `path` carries the attribute `name`, by asking for it (a file
/// system may not list it).
#[cfg(unix)]
pub(super) fn has_xattr(path: &Path, listed: &[String], name: &str) -> bool {
    listed.iter().any(|n| n == name) || rustix::fs::getxattr_query(path, name).is_ok()
}

#[cfg(not(unix))]
pub(super) fn has_xattr(_path: &Path, listed: &[String], name: &str) -> bool {
    listed.iter().any(|n| n == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_print_as_four_octal_digits() {
        assert_eq!(mode_text(0o100_640), "0640");
        assert_eq!(mode_text(0o042_755), "2755");
        assert_eq!(mode_text(0o700), "0700");
    }
}
