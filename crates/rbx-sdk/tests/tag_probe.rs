//! The read-only tag probe (`rbx_sdk::tags::probe`) on generated files: one
//! file per cause it classifies, the file facts, and the proof that it never
//! writes. Every input is built in a temp folder from the committed untagged
//! fixtures and `testing::id3_raw`; no real audio, no real library.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::tags::probe::{
    probe_file, probe_file_with, probe_folder, Cause, ProbeFile, ProbeOptions, Runner,
};
use rbx_sdk::testing::id3_raw::{aiff_with_tag, mp3_with_tag, Tag};
use rbx_sdk::testing::{audio_fixture, audio_fixture_bytes, Fixture};

fn dir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn probe(path: &Path) -> ProbeFile {
    probe_file(path, &Runner::current())
}

/// The causes found for a frame id.
fn causes(file: &ProbeFile, id: &str) -> Vec<Cause> {
    file.fidelity
        .as_ref()
        .expect("fidelity was made")
        .differences
        .iter()
        .filter(|d| d.id == id)
        .map(|d| d.cause)
        .collect()
}

fn only_difference(file: &ProbeFile) -> (&str, Cause) {
    let fid = file.fidelity.as_ref().expect("fidelity was made");
    assert_eq!(fid.differences.len(), 1, "{:?}", fid.differences);
    (&fid.differences[0].id, fid.differences[0].cause)
}

// ---- one file per cause --------------------------------------------------

#[test]
fn a_clean_v24_tag_is_identical() {
    let d = dir();
    let tag = Tag::new(4)
        .text("TIT2", "Title")
        .text("TPE1", "Artist")
        .text("TKEY", "8A")
        .padding(200);
    let p = probe(&mp3_with_tag(d.path(), "clean.mp3", &tag).unwrap());
    assert_eq!(p.error, None);
    assert_eq!(p.format, "mp3");
    assert_eq!(p.tag_type, "id3v2");
    assert_eq!(p.id3_version.as_deref(), Some("2.4"));
    assert_eq!(p.strict_parse_error, None);
    assert_eq!(p.frames, Some(3));
    assert_eq!(p.id3_padding, Some(200));
    let fid = p.fidelity.expect("fidelity");
    assert!(fid.identical, "{:?}", fid.differences);
    assert_eq!(fid.version, "2.4");
}

#[test]
fn a_clean_aiff_tag_is_probed_through_its_chunk() {
    let d = dir();
    let tag = Tag::new(3).text("TIT2", "Title").text("TPE1", "Artist");
    let p = probe(&aiff_with_tag(d.path(), "clean.aiff", &tag).unwrap());
    assert_eq!((p.format.as_str(), p.tag_type.as_str()), ("aiff", "id3v2"));
    assert_eq!(p.id3_version.as_deref(), Some("2.3"));
    assert!(p.fidelity.expect("fidelity").identical);
}

#[test]
fn a_trailing_nul_is_a_missing_terminator() {
    let d = dir();
    // Latin-1 text with the terminator some taggers write; lofty does not.
    let tag = Tag::new(4)
        .frame("TIT2", 0, &[0, b'T', b'i', b't', b'l', b'e', 0])
        .text("TPE1", "Artist");
    let p = probe(&mp3_with_tag(d.path(), "nul.mp3", &tag).unwrap());
    assert_eq!(only_difference(&p), ("TIT2", Cause::MissingTerminator));
}

#[test]
fn a_utf16_frame_in_the_other_byte_order_is_classified() {
    let d = dir();
    // UTF-16 with a big-endian BOM; lofty writes little-endian.
    let tag = Tag::new(4)
        .frame("TPE1", 0, &[1, 0xFE, 0xFF, 0, b'A', 0, b'b'])
        .text("TIT2", "Title");
    let p = probe(&mp3_with_tag(d.path(), "be.mp3", &tag).unwrap());
    assert_eq!(only_difference(&p), ("TPE1", Cause::Utf16BomEndianness));
}

/// An `ID3v2.3` tag with the whole-tag unsynchronisation flag, built by hand
/// (sizes are those before unsynchronisation, FF 00 inserted before E0).
fn unsynchronised_v23() -> Vec<u8> {
    // Latin-1 "ÿà" is FF E0: a false sync pattern.
    let mut body = Vec::new();
    body.extend_from_slice(b"TIT2\x00\x00\x00\x04\x00\x00\x00\xFF\x00\xE0x");
    body.extend_from_slice(b"TPE1\x00\x00\x00\x02\x00\x00\x00a");
    let mut tag = b"ID3\x03\x00\x80".to_vec();
    tag.extend_from_slice(&[0, 0, 0, u8::try_from(body.len()).unwrap()]);
    tag.extend_from_slice(&body);
    tag
}

#[test]
fn an_unsynchronised_v23_tag_is_classified() {
    let d = dir();
    let mut bytes = unsynchronised_v23();
    bytes.extend_from_slice(audio_fixture_bytes(Fixture::Mp3));
    let path = d.path().join("unsync.mp3");
    fs::write(&path, bytes).unwrap();
    let p = probe(&path);
    assert!(p.id3_unsynchronised);
    assert_eq!(p.strict_parse_error, None, "lofty reads it");
    assert_eq!(causes(&p, "TIT2"), [Cause::Unsynchronisation]);
    // TPE1 holds no byte that unsynchronisation touched.
    assert_eq!(causes(&p, "TPE1"), vec![]);
}

#[test]
fn v23_tags_with_v24_frame_ids_are_classified_as_the_writer_cause() {
    let d = dir();
    let tag = Tag::new(3)
        .text("TIT2", "Title")
        .text("TSOP", "Artist, The")
        .text("TSOA", "Album, The")
        .text("TDRL", "2020-05-01")
        .text("TCON", "(17)")
        .text("TDRC", "2020-05-01")
        .frame("TIPL", 0, b"\x00Producer\x00Someone\x00");
    let p = probe(&mp3_with_tag(d.path(), "v23.mp3", &tag).unwrap());
    assert_eq!(p.id3_version.as_deref(), Some("2.3"));
    let fid = p.fidelity.as_ref().expect("fidelity");
    assert_eq!(fid.version, "2.3");
    // Measured with lofty 0.22.4: these four are left out, TIPL is written as
    // IPLS. (TDRC is dropped, not converted to TYER/TDAT/TIME.)
    for id in ["TSOP", "TSOA", "TDRL", "TDRC"] {
        assert_eq!(causes(&p, id), [Cause::V23WriterDropped], "{id}");
    }
    assert_eq!(causes(&p, "TIPL"), [Cause::V23WriterRewritten]);
    assert_eq!(fid.differences.len(), 5, "{:?}", fid.differences);
    // The title and the numeric genre form survive a v2.3 rewrite.
    assert_eq!(causes(&p, "TIT2"), vec![]);
    assert_eq!(causes(&p, "TCON"), vec![]);
    // Every difference in a v2.3 tag is a v2.3 writer cause or a cause the
    // numeric genre form maps to.
    assert!(fid
        .differences
        .iter()
        .all(|d| matches!(d.cause, Cause::V23WriterDropped | Cause::V23WriterRewritten)));
}

#[test]
fn a_frame_with_flags_lofty_drops_is_frame_flags() {
    let d = dir();
    // An undefined flag bit (0x0010): lofty reads only the defined ones, so
    // the rewrite carries no flags. The defined status flags (tag alter, file
    // alter, read only) and grouping survive a rewrite and are not a cause.
    let tag = Tag::new(4)
        .frame("TIT2", 0x0010, &[3, b'T'])
        .frame("TPE1", 0x7000, &[3, b'A'])
        .text("TALB", "Album");
    let p = probe(&mp3_with_tag(d.path(), "flags.mp3", &tag).unwrap());
    assert_eq!(only_difference(&p), ("TIT2", Cause::FrameFlags));
}

#[test]
fn a_data_length_indicator_frame_loses_its_content_and_has_its_own_cause() {
    let d = dir();
    // The data length indicator flag: lofty keeps the flag but writes the
    // frame without its content.
    let tag = Tag::new(4)
        .frame("TIT2", 0x0001, &[0, 0, 0, 2, 3, b'T'])
        .text("TPE1", "Artist");
    let p = probe(&mp3_with_tag(d.path(), "dli.mp3", &tag).unwrap());
    assert_eq!(p.strict_parse_error, None);
    assert_eq!(
        only_difference(&p),
        ("TIT2", Cause::DataLengthIndicatorLost)
    );
    let diff = &p.fidelity.as_ref().unwrap().differences[0];
    assert_eq!(diff.offset, Some(0));
}

#[test]
fn a_repeated_frame_lofty_merges_is_a_difference_in_both_copies() {
    let d = dir();
    let tag = Tag::new(4).text("TKEY", "1A").text("TKEY", "2A");
    let p = probe(&mp3_with_tag(d.path(), "merge.mp3", &tag).unwrap());
    let fid = p.fidelity.as_ref().expect("fidelity");
    assert!(!fid.identical);
    assert!(fid.differences.iter().all(|d| d.id == "TKEY"));
    assert_eq!(p.repeated_frames[0].colliding, 1);
}

// ---- repeats, failures, other tag types -----------------------------------

#[test]
fn repeated_frames_are_listed_with_their_collisions() {
    let d = dir();
    let tag = Tag::new(4)
        .text("TKEY", "1A")
        .text("TKEY", "2A")
        .frame("COMM", 0, &[3, b'e', b'n', b'g', 0])
        .frame("COMM", 0, &[3, b'e', b'n', b'g', 0])
        .frame("COMM", 0, &[3, b'e', b'n', b'g', b'x', 0, b'v'])
        .text("TIT2", "Title");
    let p = probe(&mp3_with_tag(d.path(), "repeat.mp3", &tag).unwrap());
    let by_id = |id: &str| p.repeated_frames.iter().find(|r| r.id == id).cloned();
    let tkey = by_id("TKEY").expect("TKEY repeats");
    assert_eq!((tkey.count, tkey.colliding), (2, 1));
    let comm = by_id("COMM").expect("COMM repeats");
    assert_eq!((comm.count, comm.colliding), (3, 1));
    assert!(by_id("TIT2").is_none());
}

#[test]
fn a_frame_running_past_the_tag_end_fails_the_strict_parse() {
    let d = dir();
    let mut bytes = Tag::new(4)
        .text("TIT2", "Title")
        .text("TPE1", "Artist")
        .to_bytes();
    // Claim a size for TPE1 far beyond the tag: syncsafe 0x7f.
    let at = bytes.len() - (10 + 7) + 4;
    bytes[at..at + 4].copy_from_slice(&[0, 0, 0x7f, 0x7f]);
    bytes.extend_from_slice(audio_fixture_bytes(Fixture::Mp3));
    let path = d.path().join("long.mp3");
    fs::write(&path, bytes).unwrap();
    let p = probe(&path);
    assert!(p.raw_walk_error.is_some(), "{p:?}");
    assert!(p.fidelity.is_none());
    assert!(p.fidelity_note.is_some() || p.strict_parse_error.is_some());
}

#[test]
fn an_id3v22_tag_reports_its_version_and_no_diff() {
    let d = dir();
    let body: Vec<u8> = [
        b"TT2".as_slice(),
        &[0, 0, 6],
        &[0, b'T', b'i', b't', b'l', b'e'],
    ]
    .concat();
    let mut bytes = b"ID3\x02\x00\x00".to_vec();
    bytes.extend_from_slice(&[0, 0, 0, u8::try_from(body.len()).unwrap()]);
    bytes.extend_from_slice(&body);
    bytes.extend_from_slice(audio_fixture_bytes(Fixture::Mp3));
    let path = d.path().join("v22.mp3");
    fs::write(&path, bytes).unwrap();
    let p = probe(&path);
    assert_eq!(p.id3_version.as_deref(), Some("2.2"));
    assert_eq!(p.frames, Some(1));
    assert!(p.fidelity.is_none() && p.fidelity_note.is_some());
}

#[test]
fn an_untagged_mp3_has_no_tag_and_wav_and_m4a_are_file_facts_only() {
    let d = dir();
    let mp3 = probe(&audio_fixture(d.path(), Fixture::Mp3, "a.mp3").unwrap());
    assert_eq!(mp3.tag_type, "none");
    assert!(mp3.fidelity.is_none() && mp3.error.is_none());
    for (fixture, name, format) in [
        (Fixture::Wav, "a.wav", "wav"),
        (Fixture::M4aAac, "a.m4a", "m4a"),
    ] {
        let p = probe(&audio_fixture(d.path(), fixture, name).unwrap());
        assert_eq!(
            (p.format.as_str(), p.tag_type.as_str()),
            (format, "unchecked")
        );
        assert!(p.error.is_none() && p.fidelity.is_none());
        assert!(p.size > 0 && !p.mode.is_empty());
    }
}

/// The fixture FLAC with its Vorbis comment block replaced by `block`.
fn flac_with_comment_block(block: &[u8]) -> Vec<u8> {
    let src = audio_fixture_bytes(Fixture::Flac);
    assert_eq!(&src[..4], b"fLaC");
    let mut out = src[..4].to_vec();
    let mut at = 4;
    let mut replaced = false;
    loop {
        let header = src[at];
        let last = header & 0x80 != 0;
        let kind = header & 0x7f;
        let len = usize::try_from(u32::from_be_bytes([
            0,
            src[at + 1],
            src[at + 2],
            src[at + 3],
        ]))
        .unwrap();
        let data = &src[at + 4..at + 4 + len];
        let (data, kind) = if kind == 4 {
            replaced = true;
            (block, 4)
        } else {
            (data, kind)
        };
        let len3 = u32::try_from(data.len()).unwrap().to_be_bytes();
        out.push(kind | if last { 0x80 } else { 0 });
        out.extend_from_slice(&len3[1..]);
        out.extend_from_slice(data);
        at += 4 + len;
        if last {
            break;
        }
    }
    assert!(replaced, "the fixture has a Vorbis comment block");
    out.extend_from_slice(&src[at..]);
    out
}

fn comment_block(fields: &[&str], trailing: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&6u32.to_le_bytes());
    out.extend_from_slice(b"vendor");
    out.extend_from_slice(&u32::try_from(fields.len()).unwrap().to_le_bytes());
    for f in fields {
        out.extend_from_slice(&u32::try_from(f.len()).unwrap().to_le_bytes());
        out.extend_from_slice(f.as_bytes());
    }
    out.extend_from_slice(trailing);
    out
}

#[test]
fn a_flac_lists_repeated_fields_and_a_clean_block_is_clean() {
    let d = dir();
    let path = d.path().join("two.flac");
    fs::write(
        &path,
        flac_with_comment_block(&comment_block(
            &["TITLE=T", "GENRE=House", "GENRE=Techno"],
            &[],
        )),
    )
    .unwrap();
    let p = probe(&path);
    assert_eq!(p.error, None);
    assert_eq!(p.tag_type, "vorbis_comments");
    let flac = p.flac.expect("flac facts");
    assert_eq!((flac.fields, flac.trailing_bytes), (3, 0));
    assert_eq!(flac.repeated_fields.len(), 1);
    assert_eq!(
        (
            flac.repeated_fields[0].name.as_str(),
            flac.repeated_fields[0].count
        ),
        ("GENRE", 2)
    );
    assert_eq!(p.strict_parse_error, None);

    let clean = d.path().join("clean.flac");
    fs::write(
        &clean,
        flac_with_comment_block(&comment_block(&["TITLE=T"], &[])),
    )
    .unwrap();
    let flac = probe(&clean).flac.expect("flac facts");
    assert!(flac.repeated_fields.is_empty() && flac.parse_error.is_none());
}

#[test]
fn a_flac_comment_block_with_a_trailing_byte_is_seen() {
    let d = dir();
    let path = d.path().join("trail.flac");
    fs::write(
        &path,
        flac_with_comment_block(&comment_block(&["TITLE=T"], &[0])),
    )
    .unwrap();
    let flac = probe(&path).flac.expect("flac facts");
    assert_eq!(flac.trailing_bytes, 1);
}

// ---- file and folder facts -------------------------------------------------

#[cfg(unix)]
#[test]
fn file_facts_come_from_the_file_system() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir();
    let path = audio_fixture(d.path(), Fixture::Mp3, "facts.mp3").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let runner = Runner::current();
    let p = probe_file(&path, &runner);
    assert_eq!(p.mode, "0640");
    assert_eq!(p.links, 1);
    assert!(p.owner_is_runner && p.owner_uid == runner.uid);
    assert!(p.runner_in_group, "the runner is in its files' group");
    assert!(p.xattrs.iter().all(|n| !n.starts_with("user.")));

    fs::hard_link(&path, d.path().join("second.mp3")).unwrap();
    assert_eq!(probe_file(&path, &runner).links, 2);
}

#[cfg(unix)]
#[test]
fn a_user_attribute_is_listed_where_the_file_system_allows_it() {
    let d = dir();
    let path = audio_fixture(d.path(), Fixture::Mp3, "xattr.mp3").unwrap();
    match rustix::fs::setxattr(
        &path,
        "user.rbx-test",
        b"1",
        rustix::fs::XattrFlags::empty(),
    ) {
        Ok(()) => assert_eq!(probe(&path).xattrs, ["user.rbx-test"]),
        Err(e) => eprintln!("skipped: this file system refuses user attributes ({e})"),
    }
}

#[cfg(unix)]
#[test]
fn a_setgid_folder_is_seen() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir();
    let plain = d.path().join("plain");
    let setgid = d.path().join("setgid");
    fs::create_dir(&plain).unwrap();
    fs::create_dir(&setgid).unwrap();
    fs::set_permissions(&setgid, fs::Permissions::from_mode(0o2775)).unwrap();
    let a = probe_folder(&plain);
    let b = probe_folder(&setgid);
    assert_eq!(a.error, None);
    assert!(!a.setgid && !a.default_acl);
    assert!(b.setgid, "{b:?}");
    assert_eq!(b.mode, "2775");
}

// ---- read-only ---------------------------------------------------------------

fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
    fn go(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>, std::time::SystemTime)>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            let meta = fs::metadata(&path).unwrap();
            let content = if meta.is_file() {
                fs::read(&path).unwrap()
            } else {
                Vec::new()
            };
            out.push((path.clone(), content, meta.modified().unwrap()));
            if meta.is_dir() {
                go(&path, out);
            }
        }
    }
    let meta = fs::metadata(root).unwrap();
    let mut out = vec![(root.to_path_buf(), Vec::new(), meta.modified().unwrap())];
    go(root, &mut out);
    out
}

#[test]
fn probing_every_kind_of_file_changes_nothing() {
    let d = dir();
    let root = d.path();
    let tags: Vec<(&str, Tag)> = vec![
        ("clean.mp3", Tag::new(4).text("TIT2", "a").padding(64)),
        (
            "odd.mp3",
            Tag::new(4)
                .frame("TIT2", 0x5000, &[0, b'a', 0])
                .text_utf16("TPE1", "b"),
        ),
        (
            "v23.mp3",
            Tag::new(3).text("TSOP", "x").text("TDRC", "2020-01-02"),
        ),
    ];
    for (name, tag) in &tags {
        mp3_with_tag(root, name, tag).unwrap();
    }
    aiff_with_tag(root, "a.aiff", &Tag::new(3).text("TIT2", "a")).unwrap();
    let mut unsync = unsynchronised_v23();
    unsync.extend_from_slice(audio_fixture_bytes(Fixture::Mp3));
    fs::write(root.join("unsync.mp3"), unsync).unwrap();
    fs::write(
        root.join("two.flac"),
        flac_with_comment_block(&comment_block(&["GENRE=a", "GENRE=b"], &[0])),
    )
    .unwrap();
    audio_fixture(root, Fixture::Wav, "a.wav").unwrap();
    audio_fixture(root, Fixture::M4aAlac, "a.m4a").unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    audio_fixture(&root.join("sub"), Fixture::Flac, "b.flac").unwrap();

    let before = tree(root);
    let runner = Runner::current();
    let mut probed = 0;
    for (path, _, _) in &before {
        if path.is_file() {
            let p = probe_file(path, &runner);
            assert_eq!(p.error, None, "{}", path.display());
            probed += 1;
        } else {
            let _ = probe_folder(path);
        }
    }
    let _ = probe_folder(root);
    assert!(probed >= 8);
    assert_eq!(
        tree(root),
        before,
        "bytes, listing and mtimes are unchanged"
    );
}

/// Makes every file and folder under `root` read-only (or writable again).
#[cfg(unix)]
fn set_writable(root: &Path, writable: bool) {
    use std::os::unix::fs::PermissionsExt;
    // Folders first when restoring, last when removing, so each can be reached.
    fn go(path: &Path, writable: bool) {
        let meta = fs::symlink_metadata(path).unwrap();
        if meta.is_dir() {
            if writable {
                fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
            }
            for entry in fs::read_dir(path).unwrap() {
                go(&entry.unwrap().path(), writable);
            }
            if !writable {
                fs::set_permissions(path, fs::Permissions::from_mode(0o555)).unwrap();
            }
        } else if meta.is_file() {
            let mode = if writable { 0o644 } else { 0o444 };
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
    }
    go(root, writable);
}

#[cfg(unix)]
#[test]
fn probing_a_read_only_tree_works_and_changes_nothing() {
    let d = dir();
    let root = d.path();
    mp3_with_tag(root, "a.mp3", &Tag::new(4).text("TIT2", "a")).unwrap();
    mp3_with_tag(root, "b.mp3", &Tag::new(3).text("TSOP", "a")).unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    audio_fixture(&root.join("sub"), Fixture::Flac, "c.flac").unwrap();
    let before = tree(root);
    set_writable(root, false);
    let runner = Runner::current();
    let mut probed = 0;
    for (path, _, _) in &before {
        if path.is_file() {
            assert_eq!(probe_file(path, &runner).error, None);
            probed += 1;
        } else {
            let _ = probe_folder(path);
        }
    }
    set_writable(root, true);
    assert_eq!(probed, 3);
    assert_eq!(tree(root), before, "including the root folder's mtime");
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_is_an_error_entry_not_a_failure() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir();
    let path = audio_fixture(d.path(), Fixture::Mp3, "secret.mp3").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::File::open(&path).is_ok(); // true when running as root
    let p = probe(&path);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    if readable {
        eprintln!("skipped: this user can read mode 000");
        return;
    }
    assert!(p.error.as_deref().unwrap().contains("cannot open"), "{p:?}");
    assert!(!p.stat_failed, "the stat worked: its owner is known");
    assert_eq!(p.mode, "0000");
}

#[test]
fn a_missing_file_is_a_stat_failure_not_a_foreign_owner() {
    let p = probe(Path::new("/nonexistent-rbx-probe/a.mp3"));
    assert!(p.stat_failed && p.error.is_some());
    assert!(!p.owner_is_runner);
}

#[test]
fn an_empty_and_a_truncated_mp3_are_reported_not_fatal() {
    let d = dir();
    let empty = d.path().join("empty.mp3");
    fs::write(&empty, b"").unwrap();
    let p = probe(&empty);
    assert_eq!((p.tag_type.as_str(), p.size), ("none", 0));
    assert_eq!(p.error, None);

    let full = Tag::new(4).text("TIT2", "Title").padding(64).to_bytes();
    let cut = d.path().join("cut.mp3");
    fs::write(&cut, &full[..22]).unwrap(); // inside the first frame
    let p = probe(&cut);
    assert_eq!(p.tag_type, "id3v2");
    assert!(p.raw_walk_error.is_some() || p.strict_parse_error.is_some() || p.error.is_some());
    assert!(p.fidelity.is_none());

    let header_only = d.path().join("header.mp3");
    fs::write(&header_only, &full[..7]).unwrap();
    let p = probe(&header_only);
    assert!(p.raw_walk_error.is_some() || p.error.is_some() || p.tag_type == "none");
}

#[test]
fn v23_date_frames_survive_a_v23_rewrite_and_merge_on_upgrade() {
    let d = dir();
    let tag = Tag::new(3)
        .text("TIT2", "Title")
        .text("TYER", "2020")
        .text("TDAT", "0105")
        .text("TIME", "1230");
    let p = probe(&mp3_with_tag(d.path(), "dates.mp3", &tag).unwrap());
    assert!(p.fidelity.as_ref().unwrap().identical, "{:?}", p.fidelity);
    let up = p.fidelity_upgrade.expect("a v2.3 file has an upgrade diff");
    assert_eq!(up.version, "2.3->2.4");
    assert!(!up.identical);
    for id in ["TYER", "TDAT", "TIME"] {
        let found: Vec<_> = up
            .differences
            .iter()
            .filter(|d| d.id == id)
            .map(|d| d.cause)
            .collect();
        assert_eq!(
            found,
            [Cause::V24UpgradeRenamed],
            "{id}: {:?}",
            up.differences
        );
    }
}

#[test]
fn a_v24_file_has_no_upgrade_diff() {
    let d = dir();
    let p = probe(&mp3_with_tag(d.path(), "v24.mp3", &Tag::new(4).text("TIT2", "a")).unwrap());
    assert!(p.fidelity_upgrade.is_none());
}

#[test]
fn a_merged_repeat_in_a_real_rewrite_misaligns_nothing() {
    let d = dir();
    let comm = |desc: &str, text: &str| {
        let mut p = vec![3, b'e', b'n', b'g'];
        p.extend_from_slice(desc.as_bytes());
        p.push(0);
        p.extend_from_slice(text.as_bytes());
        p
    };
    let tag = Tag::new(4)
        .frame("COMM", 0, &comm("A", "first"))
        .frame("COMM", 0, &comm("A", "second"))
        .frame("COMM", 0, &comm("B", "bee"))
        .text("TIT2", "Title");
    let p = probe(&mp3_with_tag(d.path(), "comm.mp3", &tag).unwrap());
    let fid = p.fidelity.as_ref().unwrap();
    // One COMM is lost to the merge; B and the title are untouched.
    assert_eq!(fid.differences.len(), 1, "{:?}", fid.differences);
    assert_eq!(fid.differences[0].id, "COMM");
    assert_eq!(p.repeated_frames[0].colliding, 1);
}

#[test]
fn a_flag_with_nothing_inserted_is_counted_apart() {
    let d = dir();
    // Whole-tag unsynchronisation on a v2.3 tag whose bytes need none.
    let tag = Tag::new(3).header_flags(0x80).text("TIT2", "Title");
    let p = probe(&mp3_with_tag(d.path(), "flagonly.mp3", &tag).unwrap());
    assert!(p.id3_unsynchronised && p.unsync_flagged_only);
    assert!(p.fidelity.as_ref().unwrap().identical);
    // With a byte actually inserted, the flag is not "only".
    let mut bytes = unsynchronised_v23();
    bytes.extend_from_slice(audio_fixture_bytes(Fixture::Mp3));
    let path = d.path().join("inserted.mp3");
    fs::write(&path, bytes).unwrap();
    assert!(!probe(&path).unsync_flagged_only);
}

#[test]
fn a_flac_with_a_leading_id3v2_tag_is_read_and_noted() {
    let d = dir();
    let mut bytes = Tag::new(4).text("TIT2", "x").padding(16).to_bytes();
    bytes.extend_from_slice(&flac_with_comment_block(&comment_block(&["TITLE=T"], &[])));
    let path = d.path().join("lead.flac");
    fs::write(&path, bytes).unwrap();
    let p = probe(&path);
    assert_eq!(p.tag_type, "vorbis_comments");
    let flac = p.flac.expect("flac facts");
    assert!(flac.leading_id3v2);
    assert_eq!(flac.fields, 1);
}

#[test]
fn id3v1_and_ape_tags_at_the_end_of_an_mp3_are_noted() {
    let d = dir();
    let mut v1 = audio_fixture_bytes(Fixture::Mp3).to_vec();
    v1.extend_from_slice(b"TAG");
    v1.extend_from_slice(&[0u8; 125]);
    let path = d.path().join("v1.mp3");
    fs::write(&path, &v1).unwrap();
    let p = probe(&path);
    assert!(p.has_id3v1 && !p.has_ape);

    let mut ape = audio_fixture_bytes(Fixture::Mp3).to_vec();
    ape.extend_from_slice(b"APETAGEX");
    ape.extend_from_slice(&[0u8; 24]);
    let path = d.path().join("ape.mp3");
    fs::write(&path, &ape).unwrap();
    let p = probe(&path);
    assert!(p.has_ape && !p.has_id3v1);
    assert!(!probe(&audio_fixture(d.path(), Fixture::Mp3, "none.mp3").unwrap()).has_id3v1);
}

#[test]
fn a_tag_over_the_ceiling_is_recorded_and_not_read() {
    let d = dir();
    let tag = Tag::new(4).text("TIT2", "Title").padding(5000);
    let path = mp3_with_tag(d.path(), "big.mp3", &tag).unwrap();
    let options = ProbeOptions {
        max_tag_bytes: Some(1000),
    };
    let p = probe_file_with(&path, &Runner::current(), &options);
    assert!(p.too_large);
    assert_eq!(p.tag_type, "id3v2");
    assert!(p.frames.is_none() && p.fidelity.is_none() && p.error.is_none());
    let p = probe_file_with(
        &path,
        &Runner::current(),
        &ProbeOptions {
            max_tag_bytes: Some(1 << 20),
        },
    );
    assert!(!p.too_large && p.fidelity.is_some());
}

#[cfg(unix)]
#[test]
fn group_write_and_the_folder_facts_come_from_the_file_system() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir();
    let path = audio_fixture(d.path(), Fixture::Mp3, "g.mp3").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o664)).unwrap();
    assert!(probe(&path).group_write);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!probe(&path).group_write);

    let runner = Runner::current();
    let folder = rbx_sdk::tags::probe::probe_folder_as(d.path(), &runner);
    assert_eq!(folder.owner_uid, runner.uid);
    assert!(folder.runner_in_group);
    assert!(folder.runner_can_write);
    assert!(folder.nfs4_aces.is_none() && !folder.nfs4_inheritable);
    let locked = d.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let can_write_anyway = fs::File::create(locked.join("x")).is_ok(); // root
    let folder = rbx_sdk::tags::probe::probe_folder_as(&locked, &runner);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if !can_write_anyway {
        assert!(!folder.runner_can_write);
    }
}
