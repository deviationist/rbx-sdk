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
use std::io::{BufReader, Seek};
use std::path::Path;

use lofty::config::{ParseOptions, ParsingMode};
use lofty::file::AudioFile;
use serde::{Deserialize, Serialize};

mod facts;
pub mod fidelity;
pub mod flac;
pub mod raw;

pub use fidelity::{Cause, Fidelity, FrameDiff};
pub use flac::{FlacFacts, RepeatedField};
pub use raw::{walk_id3v2, RawFrame, RawTag, WalkError};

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
    /// How many of them repeat a key lofty keeps one frame for (the id for
    /// most frames; language and description for `COMM`/`USLT`; the
    /// description for `TXXX`/`WXXX`): the ones a rewrite through lofty
    /// would merge into another.
    pub colliding: usize,
}

/// What the probe found out about one file. Parts that could not be read
/// leave their fields at the defaults and set `error`.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[allow(clippy::struct_excessive_bools)] // a flat report record: each flag is a column
pub struct ProbeFile {
    /// As given to [`probe_file`]; the tool makes it relative to the root.
    pub path: String,
    /// The file could not be probed (or part of it could not be read).
    pub error: Option<String>,
    pub size: u64,
    pub owner_uid: u32,
    pub owner_is_runner: bool,
    pub gid: u32,
    pub runner_in_group: bool,
    /// Permission bits as four octal digits, setuid/setgid/sticky first.
    pub mode: String,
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
    /// Bytes of padding after the last frame.
    pub id3_padding: Option<usize>,
    pub frames: Option<usize>,
    pub repeated_frames: Vec<RepeatedFrame>,
    /// The raw walk did not come out clean (a frame running past the tag, an
    /// id that is not one).
    pub raw_walk_error: Option<String>,
    /// lofty's strict parse of the file's tag failed, with its error.
    pub strict_parse_error: Option<String>,
    /// The diff against lofty's rewrite at the same version. `None` where it
    /// cannot be made: no `ID3v2` tag, a failed parse, or `ID3v2.2` (lofty
    /// only writes v2.3 and v2.4).
    pub fidelity: Option<Fidelity>,
    /// Why `fidelity` is `None` for a file that has an `ID3v2` tag.
    pub fidelity_note: Option<String>,
    pub flac: Option<FlacFacts>,
}

/// What the probe found out about one folder.
#[doc(hidden)]
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProbeFolder {
    pub path: String,
    /// The folder could not be probed.
    pub error: Option<String>,
    pub mode: String,
    /// The setgid bit: files created in the folder get its group.
    pub setgid: bool,
    /// A POSIX default ACL (`system.posix_acl_default`).
    pub default_acl: bool,
    /// An `NFSv4` ACL (`system.nfs4_acl`).
    pub nfs4_acl: bool,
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

/// The key lofty keeps one frame for, so two frames with the same key are
/// merged by a rewrite.
fn frame_key(frame: &RawFrame) -> Vec<u8> {
    let mut key = frame.id.as_bytes().to_vec();
    let lang = match frame.id.as_str() {
        "COMM" | "USLT" => 3,
        "TXXX" | "WXXX" => 0,
        _ => return key,
    };
    // Encoding byte, language (COMM/USLT), then a terminated description.
    let p = &frame.payload;
    let wide = matches!(p.first(), Some(1 | 2));
    key.extend_from_slice(p.get(1..1 + lang).unwrap_or_default());
    let rest = p.get(1 + lang..).unwrap_or_default();
    let end = if wide {
        rest.as_chunks::<2>()
            .0
            .iter()
            .position(|c| *c == [0, 0])
            .map_or(rest.len(), |i| i * 2)
    } else {
        rest.iter().position(|b| *b == 0).unwrap_or(rest.len())
    };
    key.extend_from_slice(&rest[..end]);
    key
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

/// Probes one file, read-only.
#[doc(hidden)]
#[must_use]
pub fn probe_file(path: &Path, runner: &Runner) -> ProbeFile {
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
            out.links = meta.links;
        }
        Err(e) => {
            out.error = Some(format!("cannot stat: {e}"));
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
    let result = match format {
        "flac" => probe_flac(&mut file, &mut out),
        _ => probe_id3(&mut file, format, &mut out),
    };
    if let Err(e) = result {
        out.error = Some(format!("cannot read: {e}"));
    }
    out
}

fn probe_flac(file: &mut File, out: &mut ProbeFile) -> std::io::Result<()> {
    let block = flac::read_comment_block(file)?;
    out.tag_type = if block.is_some() {
        "vorbis_comments"
    } else {
        "none"
    }
    .into();
    out.flac = block;
    file.rewind()?;
    if let Err(e) = lofty::flac::FlacFile::read_from(&mut BufReader::new(&*file), strict()) {
        out.strict_parse_error = Some(e.to_string());
    }
    Ok(())
}

fn probe_id3(file: &mut File, format: &str, out: &mut ProbeFile) -> std::io::Result<()> {
    let located = if format == "mp3" {
        raw::locate_mp3(file)?
    } else {
        raw::locate_aiff(file)?
    };
    let Some(bytes) = located else {
        out.tag_type = "none".into();
        return Ok(());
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
    let dumped = fidelity::dump_same_version(&tag, raw_tag.version)
        .map_err(|e| format!("lofty could not dump the tag: {e}"))
        .and_then(|dump| walk_id3v2(&dump).map_err(|e| format!("the dump does not walk: {e}")));
    match dumped {
        Ok(rewrite) => out.fidelity = Some(fidelity::compare(raw_tag, &rewrite)),
        Err(note) => out.fidelity_note = Some(note),
    }
    Ok(())
}

/// Probes one folder, read-only.
#[doc(hidden)]
#[must_use]
pub fn probe_folder(path: &Path) -> ProbeFolder {
    let mut out = ProbeFolder {
        path: path.to_string_lossy().into_owned(),
        ..ProbeFolder::default()
    };
    match facts::meta(path) {
        Ok(meta) => {
            out.mode = facts::mode_text(meta.mode);
            out.setgid = meta.mode & 0o2000 != 0;
        }
        Err(e) => {
            out.error = Some(format!("cannot stat: {e}"));
            return out;
        }
    }
    match facts::xattr_names(path) {
        Ok(names) => out.xattrs = names,
        Err(e) => out.error = Some(format!("cannot list extended attributes: {e}")),
    }
    out.default_acl = facts::has_xattr(path, &out.xattrs, facts::POSIX_DEFAULT_ACL);
    out.nfs4_acl = facts::has_xattr(path, &out.xattrs, facts::NFS4_ACL);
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
