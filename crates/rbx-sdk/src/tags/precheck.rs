//! `write_precheck`: the cheap checks behind `writable` in a tag read.
//!
//! It was made for the general tag writer, which is retired (`docs/tags.md`);
//! it now answers `writable` only and decides no write. Key writes are
//! upstream's, with their own rules. The contract is in
//! `docs/plans/phase-2-tags-library.md` (*`write_precheck`*).
//!
//! In order, the first failing check decides: not an MP3, AIFF or FLAC by
//! content, or an `ID3v2` version other than 3 or 4 -> `unsupported_format`
//! (a file that cannot be opened for reading is `read_only`; one that has
//! vanished is `unsupported_format`, there is nothing to write); the file or
//! its folder is not writable for this user (`access(W_OK)`) -> `read_only`;
//! more than one link -> `hard_links`; the owner rule fails -> `foreign_owner`;
//! a `user.*` or `com.apple.*` attribute -> `extended_attributes` (`system.*`
//! never refuses). Otherwise `Yes` with the tag kind (no tag counts as
//! `id3v2.4` for MP3 and AIFF). Cheap only: no full tag parse.
//!
//! **Nothing here opens a file for writing**: closing a write-mode handle
//! raises `IN_CLOSE_WRITE`, which a folder watcher takes for a change, and
//! `read_tags` calls this for every file it reads. `access(2)` asks the kernel
//! (or the NFS server) the same question without a handle.
//!
//! An attribute list that cannot be read for any reason but "this filesystem
//! has none" (`ENOTSUP`, `ENODATA`) refuses as `read_only`: the replacement
//! could not be shown to keep the attributes, and the frozen reasons have no
//! better fit.

use std::fs::File;
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom};
use std::path::Path;

use lofty::file::FileType;
use lofty::probe::Probe;

use super::model::{RefusalReason, TagKind, Writable};

/// Whether a write to `path` would be accepted, for this user, here.
#[must_use]
pub(crate) fn write_precheck(path: &Path) -> Writable {
    match precheck(path) {
        Ok(tag) => Writable::Yes { tag },
        Err(reason) => Writable::No { reason },
    }
}

fn precheck(path: &Path) -> Result<TagKind, RefusalReason> {
    let kind = writable_kind(path)?;
    checks(path)?;
    Ok(kind)
}

/// What a failed open of `path` means: nothing there, or no right to read.
fn open_refusal(e: &std::io::Error) -> RefusalReason {
    if e.kind() == ErrorKind::NotFound {
        RefusalReason::UnsupportedFormat
    } else {
        RefusalReason::ReadOnly
    }
}

/// The tag a write would keep or produce, or the refusal: not an MP3, AIFF
/// or FLAC by content, or an `ID3v2` version other than 3 or 4.
fn writable_kind(path: &Path) -> Result<TagKind, RefusalReason> {
    let file = File::open(path).map_err(|e| open_refusal(&e))?;
    let guess = Probe::new(BufReader::new(file))
        .guess_file_type()
        .map_err(|_| RefusalReason::ReadOnly)?;
    match guess.file_type() {
        Some(FileType::Flac) => Ok(TagKind::Vorbis),
        Some(FileType::Mpeg) => id3_kind(&first_bytes(path, 10)?),
        Some(FileType::Aiff) => aiff_id3_kind(path),
        _ => Err(RefusalReason::UnsupportedFormat),
    }
}

fn first_bytes(path: &Path, n: u64) -> Result<Vec<u8>, RefusalReason> {
    let mut buf = Vec::new();
    File::open(path)
        .map_err(|e| open_refusal(&e))?
        .take(n)
        .read_to_end(&mut buf)
        .map_err(|_| RefusalReason::ReadOnly)?;
    Ok(buf)
}

/// From an `ID3v2` header (or its absence): version 3 is `Id3v23`, version 4
/// and no tag are `Id3v24`; every other version is refused.
fn id3_kind(header: &[u8]) -> Result<TagKind, RefusalReason> {
    if header.len() >= 4 && &header[..3] == b"ID3" {
        match header[3] {
            3 => Ok(TagKind::Id3v23),
            4 => Ok(TagKind::Id3v24),
            _ => Err(RefusalReason::UnsupportedFormat),
        }
    } else {
        Ok(TagKind::Id3v24)
    }
}

/// An AIFF's `ID3 ` chunk, found by walking the chunk headers only.
fn aiff_id3_kind(path: &Path) -> Result<TagKind, RefusalReason> {
    let io = |_| RefusalReason::ReadOnly;
    let mut file = File::open(path).map_err(|e| open_refusal(&e))?;
    let mut head = [0_u8; 12];
    file.read_exact(&mut head).map_err(io)?;
    let mut at = 12_u64;
    for _ in 0..4096 {
        file.seek(SeekFrom::Start(at)).map_err(io)?;
        let mut chunk = [0_u8; 8];
        if file.read_exact(&mut chunk).is_err() {
            break;
        }
        let size = u64::from(u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        if chunk[..4].eq_ignore_ascii_case(b"ID3 ") {
            let mut header = [0_u8; 10];
            let n = file.read(&mut header).map_err(io)?;
            return id3_kind(&header[..n]);
        }
        at += 8 + size + (size & 1);
    }
    Ok(TagKind::Id3v24)
}

/// The cheap checks after the format: the first failure decides.
#[cfg(unix)]
fn checks(path: &Path) -> Result<(), RefusalReason> {
    use std::os::unix::fs::MetadataExt;

    let meta = std::fs::metadata(path).map_err(|e| open_refusal(&e))?;
    let folder = folder_of(path);
    // `access` asks the kernel, or the NFS server, who may write; no handle
    // is opened, so no write event is raised.
    if rustix::fs::access(path, rustix::fs::Access::WRITE_OK).is_err()
        || rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).is_err()
    {
        return Err(RefusalReason::ReadOnly);
    }
    if meta.nlink() > 1 {
        return Err(RefusalReason::HardLinks);
    }
    let flags = folder_flags(folder)?;
    // `Runner` is the probe's own (S0), so the owner rule has one reading of
    // "who is running".
    let runner = super::probe::Runner::current();
    if owner_refused(meta.uid(), meta.gid(), meta.mode(), &runner, flags) {
        return Err(RefusalReason::ForeignOwner);
    }
    match xattr_names(path) {
        Xattrs::Names(names) if refuses_xattrs(&names) => Err(RefusalReason::ExtendedAttributes),
        Xattrs::Failed => Err(RefusalReason::ReadOnly),
        _ => Ok(()),
    }
}

#[cfg(not(unix))]
fn checks(path: &Path) -> Result<(), RefusalReason> {
    let meta = std::fs::metadata(path).map_err(|e| open_refusal(&e))?;
    if meta.permissions().readonly() {
        return Err(RefusalReason::ReadOnly);
    }
    Ok(())
}

fn folder_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// What the folder hands on to a file replaced in it.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FolderFlags {
    /// The setgid bit: new files get the folder's group.
    setgid: bool,
    /// A POSIX default ACL (`system.posix_acl_default`).
    default_acl: bool,
}

#[cfg(unix)]
fn folder_flags(folder: &Path) -> Result<FolderFlags, RefusalReason> {
    use std::os::unix::fs::MetadataExt;

    let mode = std::fs::metadata(folder)
        .map_err(|e| open_refusal(&e))?
        .mode();
    let default_acl = match xattr_names(folder) {
        Xattrs::Names(names) => default_acl_in(&names),
        Xattrs::None => false,
        Xattrs::Failed => return Err(RefusalReason::ReadOnly),
    };
    Ok(FolderFlags {
        setgid: mode & 0o2000 != 0,
        default_acl,
    })
}

/// Whether a NUL-separated name list holds the POSIX default ACL.
#[cfg(unix)]
fn default_acl_in(names: &[u8]) -> bool {
    names
        .split(|b| *b == 0)
        .any(|n| n == b"system.posix_acl_default")
}

#[cfg(unix)]
fn owner_refused(
    uid: u32,
    gid: u32,
    mode: u32,
    runner: &super::probe::Runner,
    flags: FolderFlags,
) -> bool {
    !owner_ok(
        uid,
        gid,
        mode,
        runner.uid,
        &runner.groups,
        flags.setgid,
        flags.default_acl,
    )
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

/// What listing a path's extended attributes gave.
#[cfg(unix)]
#[derive(Debug, PartialEq, Eq)]
enum Xattrs {
    /// A NUL-separated name list.
    Names(Vec<u8>),
    /// The filesystem has none to give (`ENOTSUP`, `ENODATA`).
    None,
    /// Any other failure: unknown, so not "none".
    Failed,
}

/// Only "not supported" and "no data" mean no attributes; `EACCES`, `EIO` or
/// a stale handle do not.
#[cfg(unix)]
fn xattr_error(e: rustix::io::Errno) -> Xattrs {
    if e == rustix::io::Errno::NOTSUP || e == rustix::io::Errno::NODATA {
        Xattrs::None
    } else {
        Xattrs::Failed
    }
}

#[cfg(unix)]
fn xattr_names(path: &Path) -> Xattrs {
    for _ in 0..4 {
        let size = match rustix::fs::listxattr_query(path) {
            Ok(size) => size,
            Err(e) => return xattr_error(e),
        };
        let mut buf = vec![0_u8; size];
        match rustix::fs::listxattr(path, &mut buf[..]) {
            Ok(n) => {
                buf.truncate(n);
                return Xattrs::Names(buf);
            }
            // The list grew between the two calls.
            Err(rustix::io::Errno::RANGE) => {}
            Err(e) => return xattr_error(e),
        }
    }
    Xattrs::Failed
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
    fn the_glue_passes_the_runner_and_the_folder_flags_to_the_rule() {
        use crate::tags::probe::Runner;
        let runner = Runner {
            uid: 1000,
            groups: vec![50],
        };
        let flags = |setgid, default_acl| FolderFlags {
            setgid,
            default_acl,
        };
        // Another user's file, in the runner's group, group-writable.
        assert!(!owner_refused(2, 50, 0o664, &runner, flags(true, false)));
        assert!(!owner_refused(2, 50, 0o664, &runner, flags(false, true)));
        assert!(owner_refused(2, 50, 0o664, &runner, flags(false, false)));
        assert!(owner_refused(2, 51, 0o664, &runner, flags(true, true)));
        assert!(owner_refused(2, 50, 0o644, &runner, flags(true, true)));
        // The runner's own file.
        assert!(!owner_refused(
            1000,
            51,
            0o444,
            &runner,
            flags(false, false)
        ));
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
    fn the_default_acl_name_must_match_exactly() {
        assert!(default_acl_in(b"system.posix_acl_default\0"));
        assert!(default_acl_in(
            b"system.nfs4_acl\0system.posix_acl_default\0user.x\0"
        ));
        assert!(!default_acl_in(b"system.posix_acl_access\0"));
        assert!(!default_acl_in(b"system.nfs4_acl\0"));
        assert!(!default_acl_in(b"system.posix_acl_default_x\0"));
        assert!(!default_acl_in(b"user.system.posix_acl_default\0"));
        assert!(!default_acl_in(b""));
    }

    #[cfg(unix)]
    #[test]
    fn only_not_supported_and_no_data_mean_no_attributes() {
        use rustix::io::Errno;
        assert_eq!(xattr_error(Errno::NOTSUP), Xattrs::None);
        assert_eq!(xattr_error(Errno::NODATA), Xattrs::None);
        for e in [Errno::ACCESS, Errno::IO, Errno::STALE, Errno::PERM] {
            assert_eq!(xattr_error(e), Xattrs::Failed, "{e}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_setgid_folder_is_seen_and_a_plain_one_is_not() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain");
        let setgid = dir.path().join("setgid");
        std::fs::create_dir(&plain).unwrap();
        std::fs::create_dir(&setgid).unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&setgid, std::fs::Permissions::from_mode(0o2775)).unwrap();
        let got = folder_flags(&setgid).unwrap();
        assert!(got.setgid, "the setgid bit was not kept: {got:?}");
        assert!(!got.default_acl);
        assert_eq!(
            folder_flags(&plain).unwrap(),
            FolderFlags {
                setgid: false,
                default_acl: false
            }
        );
        // A vanished folder has nothing to say.
        assert_eq!(
            folder_flags(&dir.path().join("missing")),
            Err(RefusalReason::UnsupportedFormat)
        );
    }

    /// A scratch folder on a filesystem that takes `user.*` attributes: the
    /// system temp dir first, then the build's own `target` folder.
    #[cfg(unix)]
    fn xattr_dir() -> Option<tempfile::TempDir> {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        for dir in [tempfile::tempdir().ok(), tempfile::tempdir_in(target).ok()]
            .into_iter()
            .flatten()
        {
            let probe = dir.path().join("probe");
            std::fs::write(&probe, b"x").unwrap();
            if rustix::fs::setxattr(
                &probe,
                "user.rbx-test",
                b"1",
                rustix::fs::XattrFlags::empty(),
            )
            .is_ok()
            {
                return Some(dir);
            }
        }
        None
    }

    #[cfg(unix)]
    #[test]
    fn a_user_attribute_refuses_a_file() {
        use crate::testing::{audio_fixture, Fixture};
        let Some(dir) = xattr_dir() else {
            eprintln!("SKIPPED a_user_attribute_refuses_a_file: no filesystem here takes user.* attributes");
            return;
        };
        let path = audio_fixture(dir.path(), Fixture::Flac, "a.flac").unwrap();
        assert!(matches!(write_precheck(&path), Writable::Yes { .. }));
        rustix::fs::setxattr(
            &path,
            "user.rbx-test",
            b"1",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        assert_eq!(
            write_precheck(&path),
            Writable::No {
                reason: RefusalReason::ExtendedAttributes
            }
        );
    }

    #[test]
    fn id3_versions() {
        let bad = Err(RefusalReason::UnsupportedFormat);
        assert_eq!(id3_kind(b"ID3\x02\0\0\0\0\0\0"), bad);
        assert_eq!(id3_kind(b"ID3\x03\0\0\0\0\0\0"), Ok(TagKind::Id3v23));
        assert_eq!(id3_kind(b"ID3\x04\0\0\0\0\0\0"), Ok(TagKind::Id3v24));
        // Unknown versions are refused, not taken for 2.4.
        assert_eq!(id3_kind(b"ID3\x05\0\0\0\0\0\0"), bad);
        assert_eq!(id3_kind(b"ID3\x00\0\0\0\0\0\0"), bad);
        assert_eq!(id3_kind(b"\xFF\xFB\x90\x00"), Ok(TagKind::Id3v24));
        assert_eq!(id3_kind(b""), Ok(TagKind::Id3v24));
    }

    #[test]
    fn a_vanished_file_has_nothing_to_write() {
        assert_eq!(
            write_precheck(Path::new("/nonexistent/a.mp3")),
            Writable::No {
                reason: RefusalReason::UnsupportedFormat
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_read_is_read_only_not_unsupported() {
        use crate::testing::{audio_fixture, Fixture};
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = audio_fixture(dir.path(), Fixture::Mp3, "a.mp3").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads anything: only assert where the open really fails.
        let readable = File::open(&path).is_ok();
        let got = write_precheck(&path);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        if readable {
            eprintln!("SKIPPED a_file_that_cannot_be_read: this user reads a 0000 file");
            return;
        }
        assert_eq!(
            got,
            Writable::No {
                reason: RefusalReason::ReadOnly
            }
        );
    }
}
