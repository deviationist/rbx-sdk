//! The report: one entry per probed file and folder, and the counts over them.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use rbx_sdk::tags::probe::{ProbeFile, ProbeFolder, Runner};
use serde::{Deserialize, Serialize};

/// The report's own version (its shape, not the SDK's schemas).
pub const REPORT_VERSION: u32 = 1;

/// Counts over the entries. "Files" means files in the report, counted once
/// per file however many frames are involved.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Counts {
    /// Audio files in the report.
    pub files_probed: usize,
    /// Files that are not one of the probed formats (not listed).
    pub non_audio_files: usize,
    /// Files the probe could not read in full (`error` set).
    pub errors: usize,
    pub by_format: BTreeMap<String, usize>,
    /// `id3v2.2`, `id3v2.3`, `id3v2.4`, `vorbis_comments`, `none`,
    /// `unchecked`.
    pub by_tag: BTreeMap<String, usize>,
    /// Files with an `ID3v2` tag that a same-version rewrite would change in
    /// no frame (padding ignored).
    pub identical: usize,
    /// Files with an `ID3v2` tag the fidelity diff was made for.
    pub fidelity_checked: usize,
    /// Files with at least one frame that differs for the cause.
    pub by_cause: BTreeMap<String, usize>,
    /// Files with a frame that differs for the cause, keyed `cause:FRAME`.
    pub by_cause_and_frame: BTreeMap<String, usize>,
    /// Files with a repeated frame id (`ID3v2`) or field name (FLAC).
    pub repeated_frames: usize,
    /// Files with a repeated frame that lofty would merge (same key).
    pub colliding_frames: usize,
    /// Files lofty's strict parse (or the raw walk) rejected.
    pub strict_parse_failed: usize,
    pub owner_is_runner: usize,
    pub group_member: usize,
    pub by_xattr_name: BTreeMap<String, usize>,
    pub links_gt_1: usize,
    pub folders_probed: usize,
    pub folders_setgid: usize,
    pub folders_default_acl: usize,
    /// Folders with an `NFSv4` ACL and neither the setgid bit nor a default ACL.
    pub folders_nfs4_acl_only: usize,
    /// Symlinks seen (not followed).
    pub symlinks: usize,
    /// Leftover `.rbx-tagwrite-*.tmp` files.
    pub stale_tagwrite_temps: usize,
}

fn bump(map: &mut BTreeMap<String, usize>, key: String) {
    *map.entry(key).or_default() += 1;
}

impl Counts {
    /// Counts the entries; the walk fills in the two numbers it alone knows.
    #[must_use]
    pub fn from_entries(
        files: &[ProbeFile],
        folders: &[ProbeFolder],
        symlinks: usize,
        non_audio_files: usize,
        stale_tagwrite_temps: usize,
    ) -> Self {
        let mut c = Self {
            files_probed: files.len(),
            non_audio_files,
            folders_probed: folders.len(),
            symlinks,
            stale_tagwrite_temps,
            ..Self::default()
        };
        for f in files {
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
            if let Some(fid) = &f.fidelity {
                c.fidelity_checked += 1;
                c.identical += usize::from(fid.identical);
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
                    bump(&mut c.by_cause, cause);
                }
                for pair in pairs {
                    bump(&mut c.by_cause_and_frame, pair);
                }
            }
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
            c.owner_is_runner += usize::from(f.owner_is_runner);
            c.group_member += usize::from(f.runner_in_group);
            for name in &f.xattrs {
                bump(&mut c.by_xattr_name, name.clone());
            }
            c.links_gt_1 += usize::from(f.links > 1);
        }
        for d in folders {
            c.folders_setgid += usize::from(d.setgid);
            c.folders_default_acl += usize::from(d.default_acl);
            c.folders_nfs4_acl_only += usize::from(d.nfs4_acl && !d.setgid && !d.default_acl);
        }
        c
    }
}

/// The whole report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub version: u32,
    /// `YYYY-MM-DDTHH:MM:SSZ` (UTC).
    pub created: String,
    pub label: Option<String>,
    /// The folder as given on the command line.
    pub root: String,
    pub runner: Runner,
    /// `--max-files` stopped the walk early.
    pub truncated: bool,
    /// Relative to the root.
    pub files: Vec<ProbeFile>,
    /// Relative to the root; the root itself is `.`.
    pub folders: Vec<ProbeFolder>,
    /// Symlinks seen, relative to the root; not followed.
    pub symlinks: Vec<String>,
    /// Folders the walk could not list, as `path: error`.
    pub unreadable: Vec<String>,
    pub counts: Counts,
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
            fidelity: Some(Fidelity {
                version: version.into(),
                identical: differences.is_empty(),
                differences,
                header_flags_changed: false,
            }),
            ..ProbeFile::default()
        }
    }

    #[test]
    fn counts_follow_the_entries() {
        let drop = |id: &str| FrameDiff {
            id: id.into(),
            cause: Cause::V23WriterDropped,
            offset: None,
            detail: None,
        };
        let files = vec![
            id3_file("2.4", vec![]),
            id3_file("2.3", vec![drop("TSOP"), drop("TSOA")]),
            id3_file("2.3", vec![drop("TSOP")]),
        ];
        let folders = vec![
            ProbeFolder {
                setgid: true,
                ..ProbeFolder::default()
            },
            ProbeFolder {
                nfs4_acl: true,
                ..ProbeFolder::default()
            },
        ];
        let c = Counts::from_entries(&files, &folders, 1, 4, 2);
        assert_eq!((c.files_probed, c.identical, c.fidelity_checked), (3, 1, 3));
        assert_eq!(c.by_tag["id3v2.3"], 2);
        assert_eq!(c.by_cause["v23_writer_dropped"], 2);
        assert_eq!(c.by_cause_and_frame["v23_writer_dropped:TSOP"], 2);
        assert_eq!(c.by_cause_and_frame["v23_writer_dropped:TSOA"], 1);
        assert_eq!((c.folders_setgid, c.folders_nfs4_acl_only), (1, 1));
        assert_eq!(
            (c.symlinks, c.non_audio_files, c.stale_tagwrite_temps),
            (1, 4, 2)
        );
    }
}
