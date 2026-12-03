//! `write_precheck`: every cheap check before a write, in one place.
//!
//! The contract is in `docs/plans/phase-2-tags-library.md` (*`write_precheck`*).
//! In order, the first failing check decides: not an MP3, AIFF or FLAC by
//! content, or ID3v2.2 -> `unsupported_format`; cannot be opened for writing,
//! or the folder is not writable for this user -> `read_only`; more than one
//! link -> `hard_links`; the owner rule fails -> `foreign_owner`; a `user.*`
//! or `com.apple.*` attribute -> `extended_attributes` (`system.*` never
//! refuses). Otherwise `Yes` with the tag kind (no tag counts as `id3v2.4`
//! for MP3 and AIFF). Cheap only: no full tag parse.
//!
//! Owned by slice S1; S2 calls it.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use lofty::file::FileType;
use lofty::probe::Probe;

use super::model::{RefusalReason, TagKind, Writable};

/// Whether a write to `path` would be accepted, for this user, here.
#[must_use]
pub(crate) fn write_precheck(path: &Path) -> Writable {
    let Some(kind) = writable_kind(path) else {
        return Writable::No {
            reason: RefusalReason::UnsupportedFormat,
        };
    };
    match checks(path) {
        Some(reason) => Writable::No { reason },
        None => Writable::Yes { tag: kind },
    }
}

/// The tag a write would keep or produce, or `None` when the file is not an
/// MP3, AIFF or FLAC by content, or carries ID3v2.2.
fn writable_kind(path: &Path) -> Option<TagKind> {
    let guess = Probe::open(path).ok()?.guess_file_type().ok()?;
    match guess.file_type()? {
        FileType::Flac => Some(TagKind::Vorbis),
        FileType::Mpeg => id3_kind(&first_bytes(path, 10)?),
        FileType::Aiff => aiff_id3_kind(path),
        _ => None,
    }
}

fn first_bytes(path: &Path, n: u64) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    File::open(path).ok()?.take(n).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// From an `ID3v2` header (or its absence): v2.2 is `None`, v2.3 is `Id3v23`,
/// anything else (v2.4, no tag) counts as `Id3v24`.
fn id3_kind(header: &[u8]) -> Option<TagKind> {
    if header.len() >= 4 && &header[..3] == b"ID3" {
        match header[3] {
            2 => None,
            3 => Some(TagKind::Id3v23),
            _ => Some(TagKind::Id3v24),
        }
    } else {
        Some(TagKind::Id3v24)
    }
}

/// An AIFF's `ID3 ` chunk, found by walking the chunk headers only.
fn aiff_id3_kind(path: &Path) -> Option<TagKind> {
    let mut file = File::open(path).ok()?;
    let mut head = [0_u8; 12];
    file.read_exact(&mut head).ok()?;
    let mut at = 12_u64;
    for _ in 0..4096 {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut chunk = [0_u8; 8];
        if file.read_exact(&mut chunk).is_err() {
            break;
        }
        let size = u64::from(u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        if chunk[..4].eq_ignore_ascii_case(b"ID3 ") {
            let mut header = [0_u8; 10];
            let n = file.read(&mut header).ok()?;
            return id3_kind(&header[..n]);
        }
        at += 8 + size + (size & 1);
    }
    Some(TagKind::Id3v24)
}

/// The cheap checks after the format: the first failure decides.
#[cfg(unix)]
fn checks(path: &Path) -> Option<RefusalReason> {
    use std::os::unix::fs::MetadataExt;

    let Ok(meta) = std::fs::metadata(path) else {
        return Some(RefusalReason::ReadOnly);
    };
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if OpenOptions::new().write(true).open(path).is_err()
        || rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).is_err()
    {
        return Some(RefusalReason::ReadOnly);
    }
    if meta.nlink() > 1 {
        return Some(RefusalReason::HardLinks);
    }
    let folder_mode = std::fs::metadata(folder).map_or(0, |m| m.mode());
    let (uid, groups) = runner();
    let default_acl = xattr_names(folder).is_some_and(|names| {
        names
            .split(|b| *b == 0)
            .any(|n| n == b"system.posix_acl_default")
    });
    if !owner_ok(
        meta.uid(),
        meta.gid(),
        meta.mode(),
        uid,
        &groups,
        folder_mode & 0o2000 != 0,
        default_acl,
    ) {
        return Some(RefusalReason::ForeignOwner);
    }
    // No names (a filesystem without extended attributes, `ENOTSUP`) is none.
    xattr_names(path)
        .is_some_and(|names| refuses_xattrs(&names))
        .then_some(RefusalReason::ExtendedAttributes)
}

#[cfg(not(unix))]
fn checks(path: &Path) -> Option<RefusalReason> {
    OpenOptions::new()
        .write(true)
        .open(path)
        .is_err()
        .then_some(RefusalReason::ReadOnly)
}

/// The running user and the groups it is in, effective group included.
#[cfg(unix)]
fn runner() -> (u32, Vec<u32>) {
    let mut groups: Vec<u32> = rustix::process::getgroups()
        .unwrap_or_default()
        .iter()
        .map(|g| g.as_raw())
        .collect();
    let egid = rustix::process::getegid().as_raw();
    if !groups.contains(&egid) {
        groups.push(egid);
    }
    (rustix::process::getuid().as_raw(), groups)
}

/// The owner rule: the replacement of a file may be made by `runner_uid` when
/// the file is theirs, or when the folder hands its group on (setgid or a
/// default POSIX ACL), the file's group is one of the runner's and the group
/// may write (so the replacement can carry the same group and mode).
#[cfg(unix)]
#[must_use]
#[allow(clippy::similar_names)] // the contract's own parameter names
pub(crate) fn owner_ok(
    file_uid: u32,
    file_gid: u32,
    file_mode: u32,
    runner_uid: u32,
    runner_groups: &[u32],
    folder_setgid: bool,
    folder_default_acl: bool,
) -> bool {
    file_uid == runner_uid
        || ((folder_setgid || folder_default_acl)
            && runner_groups.contains(&file_gid)
            && file_mode & 0o020 != 0)
}

/// The extended-attribute names of `path` as a NUL-separated list. `None`
/// when the filesystem has none to give (`ENOTSUP`) or the call failed.
#[cfg(unix)]
fn xattr_names(path: &Path) -> Option<Vec<u8>> {
    for _ in 0..4 {
        let size = rustix::fs::listxattr_query(path).ok()?;
        let mut buf = vec![0_u8; size];
        match rustix::fs::listxattr(path, &mut buf[..]) {
            Ok(n) => {
                buf.truncate(n);
                return Some(buf);
            }
            // The list grew between the two calls.
            Err(rustix::io::Errno::RANGE) => {}
            Err(_) => return None,
        }
    }
    None
}

/// Whether a NUL-separated name list holds a `user.*` or `com.apple.*`
/// attribute. `system.*` (an NFS ACL, a POSIX ACL) never refuses.
#[cfg(unix)]
pub(crate) fn refuses_xattrs(names: &[u8]) -> bool {
    names
        .split(|b| *b == 0)
        .any(|n| n.starts_with(b"user.") || n.starts_with(b"com.apple."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn owner_rule_table() {
        const ME: u32 = 1000;
        const GROUP: u32 = 50;
        const GW: u32 = 0o664;
        let groups = [GROUP, 7];
        // Mine: always ok.
        assert!(owner_ok(ME, 999, 0o444, ME, &groups, false, false));
        // Someone else's, setgid folder, my group, group-write: ok.
        assert!(owner_ok(2, GROUP, GW, ME, &groups, true, false));
        // A default ACL in place of setgid: ok.
        assert!(owner_ok(2, GROUP, GW, ME, &groups, false, true));
        // Each condition missing alone: refused.
        assert!(!owner_ok(2, GROUP, GW, ME, &groups, false, false));
        assert!(!owner_ok(2, 99, GW, ME, &groups, true, false));
        assert!(!owner_ok(2, GROUP, 0o644, ME, &groups, true, false));
        assert!(!owner_ok(2, GROUP, GW, ME, &[], true, true));
    }

    #[cfg(unix)]
    #[test]
    fn xattr_filter_works_on_name_lists() {
        assert!(refuses_xattrs(b"user.x\0"));
        assert!(refuses_xattrs(b"com.apple.FinderInfo\0"));
        assert!(refuses_xattrs(b"system.nfs4_acl\0user.x\0"));
        assert!(!refuses_xattrs(b"system.nfs4_acl\0"));
        assert!(!refuses_xattrs(
            b"system.posix_acl_access\0system.posix_acl_default\0"
        ));
        assert!(!refuses_xattrs(b"security.selinux\0"));
        assert!(!refuses_xattrs(b""));
    }

    #[cfg(unix)]
    #[test]
    fn a_user_attribute_refuses_a_file() {
        use crate::testing::{audio_fixture, Fixture};
        let dir = tempfile::tempdir().unwrap();
        let path = audio_fixture(dir.path(), Fixture::Flac, "a.flac").unwrap();
        assert!(matches!(write_precheck(&path), Writable::Yes { .. }));
        let set = rustix::fs::setxattr(
            &path,
            "user.rbx-test",
            b"1",
            rustix::fs::XattrFlags::empty(),
        );
        if set.is_err() {
            eprintln!("skipped: this filesystem takes no user.* attributes");
            return;
        }
        assert_eq!(
            write_precheck(&path),
            Writable::No {
                reason: RefusalReason::ExtendedAttributes
            }
        );
    }

    #[test]
    fn id3_versions() {
        assert_eq!(id3_kind(b"ID3\x02\0\0\0\0\0\0"), None);
        assert_eq!(id3_kind(b"ID3\x03\0\0\0\0\0\0"), Some(TagKind::Id3v23));
        assert_eq!(id3_kind(b"ID3\x04\0\0\0\0\0\0"), Some(TagKind::Id3v24));
        assert_eq!(id3_kind(b"\xFF\xFB\x90\x00"), Some(TagKind::Id3v24));
        assert_eq!(id3_kind(b""), Some(TagKind::Id3v24));
    }

    #[test]
    fn a_missing_file_is_unsupported() {
        assert_eq!(
            write_precheck(Path::new("/nonexistent/a.mp3")),
            Writable::No {
                reason: RefusalReason::UnsupportedFormat
            }
        );
    }
}
