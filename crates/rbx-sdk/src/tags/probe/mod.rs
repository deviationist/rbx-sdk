//! The read-only probe's API: a diagnostic outside the schema promise
//! (`#[doc(hidden)]`). It measures, on real files, what a tag rewrite would
//! change or refuse, so the rules tag writing depends on are chosen from
//! numbers (`docs/tag-probe.md`). Owned by slice S0 (`src/tags/probe/**`).
//!
//! **Nothing here writes.** Files are opened read-only; the only
//! write-capable lofty call is `dump_to` into a `Vec` in memory.
//!
//! - [`probe_file`] and [`probe_folder`] are the two entry points the
//!   `rbx-tagprobe` tool calls.
//! - [`raw`] is the raw `ID3v2` frame walk (S2 reuses it to check that frames
//!   it did not touch come out byte-identical).
//! - [`fidelity`] diffs a tag against lofty's rewrite of it and names the
//!   cause of each difference.
//! - [`flac`] reads a FLAC file's Vorbis comment block by hand.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::AudioFile;
use serde::{Deserialize, Serialize};

mod facts;
pub mod fidelity;
pub mod flac;
pub mod nfs4;
pub mod raw;

pub use fidelity::{Cause, Fidelity, FrameDiff};
pub use flac::{FlacFacts, RepeatedField};
pub use raw::{frame_key, walk_id3v2, Found, RawFrame, RawTag, WalkError};

/// Who is running: the user and groups the owner rule compares a file's owner
/// and group with.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Runner {
    pub uid: u32,
    pub groups: Vec<u32>,
}

impl Runner {
    /// The current process's user, its supplementary groups and its
    /// effective group.
    #[doc(hidden)]
    #[must_use]
    #[cfg(unix)]
    pub fn current() -> Self {
        // The effective group too: `getgroups` need not list it, and it is
        // the group a new file gets.
        let mut groups: Vec<u32> = rustix::process::getgroups()
            .unwrap_or_default()
            .iter()
            .map(|g| g.as_raw())
            .collect();
        let egid = rustix::process::getegid().as_raw();
        if !groups.contains(&egid) {
            groups.push(egid);
        }
        Self {
            uid: rustix::process::getuid().as_raw(),
            groups,
        }
    }

    /// Not unix: no user, no groups.
    #[doc(hidden)]
    #[must_use]
    #[cfg(not(unix))]
    pub fn current() -> Self {
        Self {
            uid: 0,
            groups: Vec::new(),
        }
    }
}

/// A frame id that occurs more than once in a tag.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepeatedFrame {
    pub id: String,
    /// How many times the id occurs.
    pub count: usize,
    /// How many of them repeat a key lofty keeps one frame for
    /// ([`raw::frame_key`]): the ones a rewrite through lofty would merge
    /// into another.
    pub colliding: usize,
}

/// What the probe is asked to do beyond the defaults.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProbeOptions {
    /// A tag (or FLAC comment block) larger than this is not read: the file
    /// gets `too_large` and no tag analysis. `None`: no ceiling.
    pub max_tag_bytes: Option<u64>,
}

/// What the probe found out about one file. Parts that could not be read
/// leave their fields at the defaults and set `error`.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // a flat report record: each flag is a column
pub struct ProbeFile {
    /// As given to [`probe_file`]; the tool makes it relative to the root.
    pub path: String,
    /// The file could not be probed (or part of it could not be read, or the
    /// analysis panicked).
    pub error: Option<String>,
    /// The file could not even be stat'd: its owner and group facts are
    /// unknown and must not be counted as anyone's.
    pub stat_failed: bool,
    pub size: u64,
    pub owner_uid: u32,
    pub owner_is_runner: bool,
    pub gid: u32,
    pub runner_in_group: bool,
    /// Permission bits as four octal digits, setuid/setgid/sticky first.
    pub mode: String,
    /// The group-write bit (`0o020`) is set.
    pub group_write: bool,
    pub links: u64,
    /// Names of the extended attributes, sorted.
    pub xattrs: Vec<String>,
    /// `mp3`, `aiff`, `flac`, `wav`, `m4a` or `other`.
    pub format: String,
    /// `id3v2`, `vorbis_comments`, `none`, or `unchecked` (WAV and M4A: file
    /// facts only).
    pub tag_type: String,
    /// `2.2`, `2.3` or `2.4` for an `ID3v2` tag.
    pub id3_version: Option<String>,
    /// The `ID3v2` header flag byte.
    pub id3_header_flags: Option<u8>,
    pub id3_unsynchronised: bool,
    pub id3_extended_header: bool,
    /// The tag or a frame is flagged unsynchronised, but no byte was
    /// inserted anywhere: a rewrite changes no content for that.
    pub unsync_flagged_only: bool,
    /// Bytes of padding after the last frame.
    pub id3_padding: Option<usize>,
    pub frames: Option<usize>,
    /// Frames flagged compressed or encrypted (reported, not decoded).
    pub compressed_frames: usize,
    pub encrypted_frames: usize,
    pub repeated_frames: Vec<RepeatedFrame>,
    /// An MP3 with an `ID3v1` tag at its end.
    pub has_id3v1: bool,
    /// An MP3 with an APE tag at its end.
    pub has_ape: bool,
    /// The tag (or FLAC comment block) is over the ceiling and was not read.
    pub too_large: bool,
    /// The raw walk did not come out clean (a frame running past the tag, an
    /// id that is not one).
    pub raw_walk_error: Option<String>,
    /// lofty's strict parse of the file's tag failed, with its error.
    pub strict_parse_error: Option<String>,
    /// The diff against lofty's rewrite at the same version. `None` where it
    /// cannot be made: no `ID3v2` tag, a failed parse, or `ID3v2.2` (lofty
    /// only writes v2.3 and v2.4).
    pub fidelity: Option<Fidelity>,
    /// For a v2.3 tag: the diff against lofty's rewrite as v2.4 (the upgrade
    /// option of the version rule).
    pub fidelity_upgrade: Option<Fidelity>,
    /// Why `fidelity` is `None` for a file that has an `ID3v2` tag.
    pub fidelity_note: Option<String>,
    pub flac: Option<FlacFacts>,
}

/// What the probe found out about one folder.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // a flat report record: each flag is a column
pub struct ProbeFolder {
    pub path: String,
    /// The folder could not be probed.
    pub error: Option<String>,
    pub owner_uid: u32,
    pub gid: u32,
    /// The runner is in the folder's group.
    pub runner_in_group: bool,
    /// The runner can create files in the folder (`access` for write and
    /// search).
    pub runner_can_write: bool,
    pub mode: String,
    /// The setgid bit: files created in the folder get its group.
    pub setgid: bool,
    /// A POSIX default ACL (`system.posix_acl_default`).
    pub default_acl: bool,
    /// An `NFSv4` ACL (`system.nfs4_acl`).
    pub nfs4_acl: bool,
    /// Number of ACEs in the `NFSv4` ACL, when it was read and parsed.
    pub nfs4_aces: Option<usize>,
    /// Some ACE carries `FILE_INHERIT` or `DIRECTORY_INHERIT`.
    pub nfs4_inheritable: bool,
    /// The `NFSv4` ACL could not be read or parsed.
    pub nfs4_error: Option<String>,
    pub xattrs: Vec<String>,
}

/// The format of an audio file by its extension, `None` for anything that is
/// not one of the probed formats.
#[doc(hidden)]
#[must_use]
pub fn format_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "mp3" => "mp3",
        "aiff" | "aif" | "aifc" => "aiff",
        "flac" => "flac",
        "wav" | "wave" => "wav",
        "m4a" | "mp4" => "m4a",
        _ => return None,
    })
}

fn strict() -> ParseOptions {
    ParseOptions::new()
        .read_properties(false)
        .parsing_mode(ParsingMode::Strict)
}

fn repeated(tag: &RawTag) -> Vec<RepeatedFrame> {
    let mut by_id: BTreeMap<&str, Vec<Vec<u8>>> = BTreeMap::new();
    for frame in &tag.frames {
        by_id
            .entry(frame.id.as_str())
            .or_default()
            .push(frame_key(frame));
    }
    by_id
        .into_iter()
        .filter(|(_, keys)| keys.len() > 1)
        .map(|(id, keys)| {
            let mut distinct = keys.clone();
            distinct.sort();
            distinct.dedup();
            RepeatedFrame {
                id: id.to_owned(),
                count: keys.len(),
                colliding: keys.len() - distinct.len(),
            }
        })
        .collect()
}

/// Probes one file, read-only, with the default options.
#[doc(hidden)]
#[must_use]
pub fn probe_file(path: &Path, runner: &Runner) -> ProbeFile {
    probe_file_with(path, runner, &ProbeOptions::default())
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into())
}

/// Probes one file, read-only. A panic in the tag analysis (lofty, the walk)
/// is caught and recorded in `error`; the probe goes on with the next file.
#[doc(hidden)]
#[must_use]
pub fn probe_file_with(path: &Path, runner: &Runner, options: &ProbeOptions) -> ProbeFile {
    let mut out = ProbeFile {
        path: path.to_string_lossy().into_owned(),
        format: "other".into(),
        tag_type: "unchecked".into(),
        ..ProbeFile::default()
    };
    match facts::meta(path) {
        Ok(meta) => {
            out.size = meta.size;
            out.owner_uid = meta.uid;
            out.owner_is_runner = meta.uid == runner.uid;
            out.gid = meta.gid;
            out.runner_in_group = facts::in_group(runner, meta.gid);
            out.mode = facts::mode_text(meta.mode);
            out.group_write = meta.mode & 0o020 != 0;
            out.links = meta.links;
        }
        Err(e) => {
            out.error = Some(format!("cannot stat: {e}"));
            out.stat_failed = true;
            return out;
        }
    }
    match facts::xattr_names(path) {
        Ok(names) => out.xattrs = names,
        Err(e) => out.error = Some(format!("cannot list extended attributes: {e}")),
    }
    let Some(format) = format_of(path) else {
        return out;
    };
    out.format = format.into();
    if matches!(format, "wav" | "m4a") {
        return out;
    }
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) => {
            out.error = Some(format!("cannot open: {e}"));
            return out;
        }
    };
    let max = options.max_tag_bytes.unwrap_or(u64::MAX);
    let caught = catch_unwind(AssertUnwindSafe(|| match format {
        "flac" => probe_flac(&mut file, max, &mut out),
        _ => probe_id3(&mut file, format, max, &mut out),
    }));
    match caught {
        Ok(Ok(())) => {}
        Ok(Err(e)) => out.error = Some(format!("cannot read: {e}")),
        Err(payload) => {
            out.error = Some(format!("the analysis panicked: {}", panic_text(&*payload)));
        }
    }
    out
}

fn probe_flac(file: &mut File, max: u64, out: &mut ProbeFile) -> std::io::Result<()> {
    let block = flac::read_comment_block(file, max)?;
    out.tag_type = if block.is_some() {
        "vorbis_comments"
    } else {
        "none"
    }
    .into();
    let too_large = block.as_ref().is_some_and(|b| b.too_large);
    out.too_large = too_large;
    out.flac = block;
    if too_large {
        return Ok(());
    }
    file.rewind()?;
    if let Err(e) = lofty::flac::FlacFile::read_from(&mut BufReader::new(&*file), strict()) {
        out.strict_parse_error = Some(e.to_string());
    }
    Ok(())
}

/// Whether the end of an MP3 holds an `ID3v1` tag and an APE tag.
fn tail_tags(file: &mut File) -> std::io::Result<(bool, bool)> {
    let len = file.metadata()?.len();
    let mut id3v1 = false;
    if len >= 128 {
        file.seek(SeekFrom::Start(len - 128))?;
        let mut head = [0u8; 3];
        file.read_exact(&mut head)?;
        id3v1 = &head == b"TAG";
    }
    let mut ape = false;
    for back in [32u64, 160] {
        if len >= back && (back == 32 || id3v1) {
            file.seek(SeekFrom::Start(len - back))?;
            let mut magic = [0u8; 8];
            if file.read_exact(&mut magic).is_ok() && &magic == b"APETAGEX" {
                ape = true;
            }
        }
    }
    Ok((id3v1, ape))
}

fn probe_id3(file: &mut File, format: &str, max: u64, out: &mut ProbeFile) -> std::io::Result<()> {
    if format == "mp3" {
        (out.has_id3v1, out.has_ape) = tail_tags(file)?;
    }
    let located = if format == "mp3" {
        raw::locate_mp3(file, max)?
    } else {
        raw::locate_aiff(file, max)?
    };
    let bytes = match located {
        Found::None => {
            out.tag_type = "none".into();
            return Ok(());
        }
        Found::TooLarge(_) => {
            out.tag_type = "id3v2".into();
            out.too_large = true;
            return Ok(());
        }
        Found::Tag(bytes) => bytes,
    };
    out.tag_type = "id3v2".into();
    out.id3_header_flags = bytes.get(5).copied();
    if let Some(&version) = bytes.get(3) {
        out.id3_version = Some(format!("2.{version}"));
    }
    out.id3_unsynchronised = out.id3_header_flags.is_some_and(|f| f & 0x80 != 0);
    out.id3_extended_header = out.id3_header_flags.is_some_and(|f| f & 0x40 != 0);

    let walked = walk_id3v2(&bytes);
    let raw_tag = match &walked {
        Ok(tag) => {
            out.frames = Some(tag.frames.len());
            out.id3_padding = Some(tag.padding);
            out.repeated_frames = repeated(tag);
            out.compressed_frames = tag.frames.iter().filter(|f| f.compressed).count();
            out.encrypted_frames = tag.frames.iter().filter(|f| f.encrypted).count();
            out.unsync_flagged_only = (tag.unsynchronised()
                || tag.frames.iter().any(|f| f.unsync_flagged))
                && !tag.frames.iter().any(|f| f.unsync_inserted);
            Some(tag)
        }
        Err(e) => {
            out.raw_walk_error = Some(e.to_string());
            None
        }
    };

    file.rewind()?;
    let mut reader = BufReader::new(&*file);
    let parsed = if format == "mp3" {
        lofty::mpeg::MpegFile::read_from(&mut reader, strict()).map(|f| f.id3v2().cloned())
    } else {
        lofty::iff::aiff::AiffFile::read_from(&mut reader, strict()).map(|f| f.id3v2().cloned())
    };
    let tag = match parsed {
        Ok(Some(tag)) => tag,
        Ok(None) => {
            out.strict_parse_error = Some("lofty found no ID3v2 tag".into());
            return Ok(());
        }
        Err(e) => {
            out.strict_parse_error = Some(e.to_string());
            return Ok(());
        }
    };

    let Some(raw_tag) = raw_tag else {
        out.fidelity_note = Some("the raw walk failed".into());
        return Ok(());
    };
    if raw_tag.version == 2 {
        out.fidelity_note =
            Some("ID3v2.2: lofty writes v2.3 or v2.4 only, so a rewrite always upgrades".into());
        return Ok(());
    }
    let dumped = fidelity::dump_at(&tag, raw_tag.version)
        .map_err(|e| format!("lofty could not dump the tag: {e}"))
        .and_then(|dump| walk_id3v2(&dump).map_err(|e| format!("the dump does not walk: {e}")));
    match dumped {
        Ok(rewrite) => out.fidelity = Some(fidelity::compare(raw_tag, &rewrite)),
        Err(note) => out.fidelity_note = Some(note),
    }
    if raw_tag.version == 3 {
        let upgraded = fidelity::dump_at(&tag, 4)
            .and_then(|dump| walk_id3v2(&dump).map_err(|e| e.to_string()));
        if let Ok(rewrite) = upgraded {
            out.fidelity_upgrade = Some(fidelity::compare_upgrade(raw_tag, &rewrite));
        }
    }
    Ok(())
}

/// Probes one folder, read-only, as the current user.
#[doc(hidden)]
#[must_use]
pub fn probe_folder(path: &Path) -> ProbeFolder {
    probe_folder_as(path, &Runner::current())
}

/// Probes one folder, read-only, as `runner`.
#[doc(hidden)]
#[must_use]
pub fn probe_folder_as(path: &Path, runner: &Runner) -> ProbeFolder {
    let mut out = ProbeFolder {
        path: path.to_string_lossy().into_owned(),
        ..ProbeFolder::default()
    };
    match facts::meta(path) {
        Ok(meta) => {
            out.owner_uid = meta.uid;
            out.gid = meta.gid;
            out.runner_in_group = facts::in_group(runner, meta.gid);
            out.mode = facts::mode_text(meta.mode);
            out.setgid = meta.mode & 0o2000 != 0;
        }
        Err(e) => {
            out.error = Some(format!("cannot stat: {e}"));
            return out;
        }
    }
    out.runner_can_write = facts::can_write_folder(path);
    match facts::xattr_names(path) {
        Ok(names) => out.xattrs = names,
        Err(e) => out.error = Some(format!("cannot list extended attributes: {e}")),
    }
    out.default_acl = facts::has_xattr(path, &out.xattrs, facts::POSIX_DEFAULT_ACL);
    out.nfs4_acl = facts::has_xattr(path, &out.xattrs, facts::NFS4_ACL);
    if out.nfs4_acl {
        match facts::read_xattr(path, facts::NFS4_ACL).and_then(|v| nfs4::parse_nfs4_acl(&v)) {
            Ok(aces) => {
                out.nfs4_aces = Some(aces.len());
                out.nfs4_inheritable = aces.iter().any(nfs4::Ace::inheritable);
            }
            Err(e) => out.nfs4_error = Some(e),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_runner_is_the_current_user() {
        let runner = Runner::current();
        #[cfg(unix)]
        assert_eq!(runner.uid, rustix::process::getuid().as_raw());
        #[cfg(unix)]
        assert!(runner.groups.contains(&rustix::process::getegid().as_raw()));
        let _ = runner;
    }

    #[test]
    fn formats_come_from_the_extension() {
        assert_eq!(format_of(Path::new("a/B.MP3")), Some("mp3"));
        assert_eq!(format_of(Path::new("a.aif")), Some("aiff"));
        assert_eq!(format_of(Path::new("a.m4a")), Some("m4a"));
        assert_eq!(format_of(Path::new("a.jpg")), None);
        assert_eq!(format_of(Path::new("noext")), None);
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        let runner = Runner::current();
        let probed = probe_file(Path::new("/nonexistent-rbx-probe/a.mp3"), &runner);
        assert!(probed.error.is_some());
        assert!(probe_folder(Path::new("/nonexistent-rbx-probe"))
            .error
            .is_some());
    }
}
