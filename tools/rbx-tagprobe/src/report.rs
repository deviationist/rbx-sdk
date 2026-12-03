//! The report: JSON Lines, one line per entry, flushed as it is written, and a
//! final line with the counts. Counts are accumulated as entries stream by,
//! so nothing is held in memory and a crash after hours loses nothing already
//! written.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use rbx_sdk::tags::probe::{ProbeFile, ProbeFolder, Runner};
use serde::{Deserialize, Serialize};

/// The report's own version (its shape, not the SDK's schemas).
pub const REPORT_VERSION: u32 = 1;

/// The most supplementary groups an NFS `AUTH_SYS` request carries.
pub const AUTH_SYS_GROUPS: usize = 16;

/// Counts over the entries. "Files" means files in the report, counted once
/// per file however many frames are involved.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Counts {
    /// Audio files in the report.
    pub files_probed: usize,
    /// Files that are not one of the probed formats (not listed).
    pub non_audio_files: usize,
    /// Files the probe could not read in full (`error` set), including a
    /// panic in the analysis.
    pub errors: usize,
    /// Files that could not be stat'd; counted nowhere else (never foreign).
    pub stat_errors: usize,
    /// Directory entries the walk could not list or read.
    pub unreadable_entries: usize,
    pub by_format: BTreeMap<String, usize>,
    /// `id3v2.2`, `id3v2.3`, `id3v2.4`, `vorbis_comments`, `none`,
    /// `unchecked`.
    pub by_tag: BTreeMap<String, usize>,
    /// Files whose tag was over the ceiling and not read.
    pub too_large: usize,
    /// Files with an `ID3v2` tag that a same-version rewrite would change in
    /// no frame (padding ignored).
    pub identical: usize,
    /// Files with an `ID3v2` tag the fidelity diff was made for.
    pub fidelity_checked: usize,
    /// Files with at least one frame that differs for the cause.
    pub by_cause: BTreeMap<String, usize>,
    /// Files with a frame that differs for the cause, keyed `cause:FRAME`.
    pub by_cause_and_frame: BTreeMap<String, usize>,
    /// v2.3 files the upgrade diff (rewrite as v2.4) was made for.
    pub upgrade_checked: usize,
    /// v2.3 files whose upgrade to v2.4 changes no frame.
    pub upgrade_identical: usize,
    pub by_upgrade_cause: BTreeMap<String, usize>,
    pub by_upgrade_cause_and_frame: BTreeMap<String, usize>,
    /// Files with a tag or frame flagged unsynchronised and no byte inserted.
    pub unsync_flagged_nothing_inserted: usize,
    /// Files with a compressed or an encrypted frame (reported, not decoded).
    pub files_with_compressed_frames: usize,
    pub files_with_encrypted_frames: usize,
    pub mp3_with_id3v1: usize,
    pub mp3_with_ape: usize,
    /// FLAC files that start with an `ID3v2` tag.
    pub flac_leading_id3v2: usize,
    /// Files with a repeated frame id (`ID3v2`) or field name (FLAC).
    pub repeated_frames: usize,
    /// Files with a repeated frame that lofty would merge (same key).
    pub colliding_frames: usize,
    /// Files lofty's strict parse (or the raw walk) rejected.
    pub strict_parse_failed: usize,
    /// Files the runner owns (files that could not be stat'd are not counted).
    pub owner_is_runner: usize,
    pub group_member: usize,
    /// Files owned by someone else than the runner.
    pub foreign_owner: usize,
    pub foreign_owner_in_setgid_folder: usize,
    pub foreign_owner_in_posix_default_acl_folder: usize,
    /// In a folder with an `NFSv4` ACL and neither setgid nor a default ACL.
    pub foreign_owner_in_nfs4_only_folder: usize,
    /// Foreign-owned, the runner is in the file's group and it is group-writable.
    pub foreign_owner_group_member_group_write: usize,
    pub by_xattr_name: BTreeMap<String, usize>,
    pub links_gt_1: usize,
    pub folders_probed: usize,
    pub folders_setgid: usize,
    pub folders_default_acl: usize,
    /// Folders with an `NFSv4` ACL and neither the setgid bit nor a default ACL.
    pub folders_nfs4_acl_only: usize,
    /// Folders whose `NFSv4` ACL has an ACE with an inherit flag.
    pub folders_nfs4_inheritable: usize,
    /// Folders the runner cannot create files in.
    pub folders_not_writable: usize,
    /// Symlinks seen (not followed).
    pub symlinks: usize,
    /// Leftover `.rbx-tagwrite-*.tmp` files.
    pub stale_tagwrite_temps: usize,
}

fn bump(map: &mut BTreeMap<String, usize>, key: String) {
    *map.entry(key).or_default() += 1;
}

fn count_causes(
    fid: &rbx_sdk::tags::probe::Fidelity,
    by_cause: &mut BTreeMap<String, usize>,
    by_pair: &mut BTreeMap<String, usize>,
) {
    let mut causes: Vec<String> = Vec::new();
    let mut pairs: Vec<String> = Vec::new();
    for d in &fid.differences {
        causes.push(d.cause.as_str().to_owned());
        pairs.push(format!("{}:{}", d.cause, d.id));
    }
    causes.sort();
    causes.dedup();
    pairs.sort();
    pairs.dedup();
    for cause in causes {
        bump(by_cause, cause);
    }
    for pair in pairs {
        bump(by_pair, pair);
    }
}

/// Accumulates [`Counts`] as entries stream by. Files are counted against the
/// folder seen last: the walk emits a folder before its files.
#[derive(Debug, Default)]
pub struct Counter {
    pub counts: Counts,
    folder: ProbeFolder,
}

impl Counter {
    pub fn folder(&mut self, d: &ProbeFolder) {
        let c = &mut self.counts;
        c.folders_probed += 1;
        c.folders_setgid += usize::from(d.setgid);
        c.folders_default_acl += usize::from(d.default_acl);
        c.folders_nfs4_acl_only += usize::from(d.nfs4_acl && !d.setgid && !d.default_acl);
        c.folders_nfs4_inheritable += usize::from(d.nfs4_inheritable);
        c.folders_not_writable += usize::from(d.error.is_none() && !d.runner_can_write);
        self.folder = d.clone();
    }

    pub fn file(&mut self, f: &ProbeFile) {
        let folder = &self.folder;
        let c = &mut self.counts;
        c.files_probed += 1;
        c.errors += usize::from(f.error.is_some());
        bump(&mut c.by_format, f.format.clone());
        bump(
            &mut c.by_tag,
            match &f.id3_version {
                Some(v) if f.tag_type == "id3v2" => {
                    format!("id3v2.{}", v.trim_start_matches("2."))
                }
                _ => f.tag_type.clone(),
            },
        );
        c.too_large += usize::from(f.too_large);
        if let Some(fid) = &f.fidelity {
            c.fidelity_checked += 1;
            c.identical += usize::from(fid.identical);
            count_causes(fid, &mut c.by_cause, &mut c.by_cause_and_frame);
        }
        if let Some(fid) = &f.fidelity_upgrade {
            c.upgrade_checked += 1;
            c.upgrade_identical += usize::from(fid.identical);
            count_causes(
                fid,
                &mut c.by_upgrade_cause,
                &mut c.by_upgrade_cause_and_frame,
            );
        }
        c.unsync_flagged_nothing_inserted += usize::from(f.unsync_flagged_only);
        c.files_with_compressed_frames += usize::from(f.compressed_frames > 0);
        c.files_with_encrypted_frames += usize::from(f.encrypted_frames > 0);
        c.mp3_with_id3v1 += usize::from(f.has_id3v1);
        c.mp3_with_ape += usize::from(f.has_ape);
        c.flac_leading_id3v2 += usize::from(f.flac.as_ref().is_some_and(|x| x.leading_id3v2));
        let repeated_flac = f
            .flac
            .as_ref()
            .is_some_and(|x| !x.repeated_fields.is_empty());
        c.repeated_frames += usize::from(!f.repeated_frames.is_empty() || repeated_flac);
        c.colliding_frames += usize::from(f.repeated_frames.iter().any(|r| r.colliding > 0));
        let flac_failed = f
            .flac
            .as_ref()
            .is_some_and(|x| x.parse_error.is_some() || x.trailing_bytes > 0);
        c.strict_parse_failed += usize::from(
            f.strict_parse_error.is_some() || f.raw_walk_error.is_some() || flac_failed,
        );
        for name in &f.xattrs {
            bump(&mut c.by_xattr_name, name.clone());
        }
        if f.stat_failed {
            // Owner, group and mode are unknown: counted nowhere below.
            c.stat_errors += 1;
            return;
        }
        c.links_gt_1 += usize::from(f.links > 1);
        c.owner_is_runner += usize::from(f.owner_is_runner);
        c.group_member += usize::from(f.runner_in_group);
        if !f.owner_is_runner {
            c.foreign_owner += 1;
            c.foreign_owner_in_setgid_folder += usize::from(folder.setgid);
            c.foreign_owner_in_posix_default_acl_folder += usize::from(folder.default_acl);
            c.foreign_owner_in_nfs4_only_folder +=
                usize::from(folder.nfs4_acl && !folder.setgid && !folder.default_acl);
            c.foreign_owner_group_member_group_write +=
                usize::from(f.runner_in_group && f.group_write);
        }
    }

    pub fn symlink(&mut self) {
        self.counts.symlinks += 1;
    }

    pub fn non_audio(&mut self) {
        self.counts.non_audio_files += 1;
    }

    pub fn stale_temp(&mut self) {
        self.counts.stale_tagwrite_temps += 1;
    }

    pub fn unreadable(&mut self) {
        self.counts.unreadable_entries += 1;
    }
}

/// The first line of the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Header {
    pub version: u32,
    /// `YYYY-MM-DDTHH:MM:SSZ` (UTC).
    pub created: String,
    pub label: Option<String>,
    /// The folder as given on the command line.
    pub root: String,
    pub runner: Runner,
    /// The runner is in more groups than an NFS `AUTH_SYS` request carries:
    /// the server may see fewer groups than `runner.groups` lists.
    pub groups_over_auth_sys_limit: bool,
    pub max_files: Option<usize>,
    pub max_tag_bytes: Option<u64>,
}

/// One line of the report. `kind` names the variant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // built and written at once, never stored
pub enum Line {
    Header(Header),
    /// Relative to the root.
    File(Box<ProbeFile>),
    /// Relative to the root; the root itself is `.`.
    Folder(ProbeFolder),
    /// A symlink seen, relative to the root; not followed.
    Symlink {
        path: String,
    },
    /// A directory entry the walk could not list or read, as `path: error`.
    Unreadable {
        message: String,
    },
    /// The last line: absent when the run died.
    End {
        truncated: bool,
        counts: Counts,
    },
}

/// `YYYY-MM-DDTHH:MM:SSZ` (UTC) now.
#[must_use]
pub fn now_iso() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0);
    iso_utc(secs)
}

/// Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn iso_utc(secs: i64) -> String {
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use rbx_sdk::tags::probe::{Cause, Fidelity, FrameDiff};

    #[test]
    fn iso_known_values() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_782_987_930), "2026-07-02T10:25:30Z");
    }

    fn id3_file(version: &str, differences: Vec<FrameDiff>) -> ProbeFile {
        ProbeFile {
            format: "mp3".into(),
            tag_type: "id3v2".into(),
            id3_version: Some(version.into()),
            owner_is_runner: true,
            fidelity: Some(Fidelity {
                version: version.into(),
                identical: differences.is_empty(),
                differences,
                header_flags_changed: false,
            }),
            ..ProbeFile::default()
        }
    }

    fn drop(id: &str) -> FrameDiff {
        FrameDiff {
            id: id.into(),
            cause: Cause::V23WriterDropped,
            offset: None,
            detail: None,
        }
    }

    #[test]
    fn counts_follow_the_entries() {
        let mut counter = Counter::default();
        counter.folder(&ProbeFolder {
            setgid: true,
            ..ProbeFolder::default()
        });
        counter.file(&id3_file("2.4", vec![]));
        counter.file(&id3_file("2.3", vec![drop("TSOP"), drop("TSOA")]));
        counter.folder(&ProbeFolder {
            nfs4_acl: true,
            nfs4_inheritable: true,
            ..ProbeFolder::default()
        });
        counter.file(&id3_file("2.3", vec![drop("TSOP")]));
        let c = counter.counts;
        assert_eq!((c.files_probed, c.identical, c.fidelity_checked), (3, 1, 3));
        assert_eq!(c.by_tag["id3v2.3"], 2);
        assert_eq!(c.by_cause["v23_writer_dropped"], 2);
        assert_eq!(c.by_cause_and_frame["v23_writer_dropped:TSOP"], 2);
        assert_eq!(c.by_cause_and_frame["v23_writer_dropped:TSOA"], 1);
        assert_eq!(
            (
                c.folders_setgid,
                c.folders_nfs4_acl_only,
                c.folders_nfs4_inheritable
            ),
            (1, 1, 1)
        );
    }

    #[test]
    fn foreign_owners_are_counted_against_their_folder_and_stat_errors_are_not() {
        let mut counter = Counter::default();
        let foreign = |group_member: bool, group_write: bool| ProbeFile {
            format: "mp3".into(),
            tag_type: "none".into(),
            owner_is_runner: false,
            runner_in_group: group_member,
            group_write,
            ..ProbeFile::default()
        };
        counter.folder(&ProbeFolder {
            setgid: true,
            ..ProbeFolder::default()
        });
        counter.file(&foreign(true, true));
        counter.file(&foreign(true, false));
        counter.folder(&ProbeFolder {
            nfs4_acl: true,
            ..ProbeFolder::default()
        });
        counter.file(&foreign(false, false));
        counter.folder(&ProbeFolder {
            default_acl: true,
            ..ProbeFolder::default()
        });
        counter.file(&foreign(false, true));
        counter.file(&ProbeFile {
            format: "mp3".into(),
            stat_failed: true,
            error: Some("cannot stat".into()),
            ..ProbeFile::default()
        });
        let c = counter.counts;
        assert_eq!(c.foreign_owner, 4);
        assert_eq!(c.foreign_owner_in_setgid_folder, 2);
        assert_eq!(c.foreign_owner_in_nfs4_only_folder, 1);
        assert_eq!(c.foreign_owner_in_posix_default_acl_folder, 1);
        assert_eq!(c.foreign_owner_group_member_group_write, 1);
        assert_eq!((c.stat_errors, c.errors, c.owner_is_runner), (1, 1, 0));
    }
}
