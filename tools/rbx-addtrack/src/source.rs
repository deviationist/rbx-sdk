//! `source-check`: whether a `master.db` may be the source of a base
//! (`docs/library-edits.md`, *Taking a base*). Writes nothing and opens no
//! database: the folder is listed (before any stat, as a network file
//! system can answer a stat from a stale cache), then the file is stat'ed
//! and read as bytes for its SHA-256.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::{sha256, Args, NO, YES};

/// rekordbox's own files beside a library in use (names compared ignoring
/// case); `master.backup*.db` is matched apart. A base's source is held to
/// more than a write's target: `add_track` no longer refuses these (its
/// write checks look at the database's own sidecar files only), but a
/// source beside them is refused here.
const REKORDBOX_FILES: [&str; 4] = [
    "masterplaylists6.xml",
    "automixplaylist6.xml",
    "networkanalyze6.db",
    "networkrecommend.db",
];

/// What a stat says, in the form the scripts compare.
pub fn snapshot(meta: &fs::Metadata) -> Value {
    json!({
        "size": meta.len(),
        "mtime_ns": i128::from(meta.mtime()) * 1_000_000_000 + i128::from(meta.mtime_nsec()),
        "ctime_ns": i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec()),
        "inode": meta.ino(),
        "device": meta.dev(),
        "links": meta.nlink(),
        "mode": format!("{:o}", meta.mode() & 0o7777),
    })
}

/// Seconds since `meta`'s ctime (0 when it is in the future).
fn ctime_age(meta: &fs::Metadata, now_ns: i128) -> i128 {
    let ctime = i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec());
    (now_ns - ctime).max(0) / 1_000_000_000
}

/// The installed library's `master.db`, as upstream would open it (the
/// SDK's library reads refuse the same paths): the one rekordbox is set to
/// use, and what `rbl_db::detect()` resolves. Empty on a machine without
/// rekordbox. Only reads.
fn installed() -> Vec<PathBuf> {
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
}

fn same_file(a: &Path, b: &Path) -> bool {
    if matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y) {
        return true;
    }
    matches!((fs::metadata(a), fs::metadata(b)),
        (Ok(x), Ok(y)) if x.dev() == y.dev() && x.ino() == y.ino())
}

#[derive(Default)]
struct Report {
    problems: Vec<Value>,
    notes: Vec<Value>,
}

impl Report {
    fn problem(&mut self, code: &str, message: &str) {
        self.problems
            .push(json!({ "code": code, "message": message }));
    }
    fn note(&mut self, code: &str, message: &str) {
        self.notes.push(json!({ "code": code, "message": message }));
    }
}

/// `--partial-suffixes`: a `:`-separated list, or `none`.
fn suffixes(args: &Args) -> Result<Vec<&str>, String> {
    let given = args
        .partial_suffixes
        .as_deref()
        .ok_or("source-check needs --partial-suffixes (a :-separated list, or none)")?;
    match given {
        "none" => Ok(Vec::new()),
        "" => Err("--partial-suffixes is empty: give the suffixes, or none".into()),
        list => {
            let parts: Vec<&str> = list.split(':').collect();
            if parts.iter().any(|p| p.is_empty()) {
                return Err("--partial-suffixes has an empty entry".into());
            }
            Ok(parts)
        }
    }
}

/// The checks by name, on the folder's listing (no stat yet). Returns the
/// companions (`-wal`, `-shm`) of the file itself.
fn by_listing(
    listing: &[String],
    name: &str,
    suffixes: &[&str],
    report: &mut Report,
) -> Vec<String> {
    let mut companions = Vec::new();
    for entry in listing {
        if entry == name {
            continue;
        }
        let lower = entry.to_lowercase();
        match entry.strip_prefix(name) {
            Some("-journal") => {
                report.problem(
                    "journal",
                    &format!("{entry} is beside it: the file alone is not the whole database"),
                );
                continue;
            }
            Some(suffix @ ("-wal" | "-shm")) => {
                companions.push(suffix.to_string());
                continue;
            }
            _ => {}
        }
        if ["-wal", "-shm", "-journal"]
            .iter()
            .any(|s| lower.ends_with(s))
        {
            report.problem(
                "sidecar",
                &format!("{entry} is beside it: another database's companion"),
            );
        }
        if lower == "share" {
            report.problem(
                "share_folder",
                &format!("{entry} is beside it: a library folder, not a copy"),
            );
        }
        let backup = lower.starts_with("master.backup")
            && Path::new(&lower)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("db"));
        if REKORDBOX_FILES.contains(&lower.as_str()) || backup {
            report.problem(
                "rekordbox_files",
                &format!("{entry} is beside it: rekordbox's own library file, not a copy"),
            );
        }
        if let Some(suffix) = suffixes.iter().find(|s| entry.ends_with(**s)) {
            report.problem(
                "partial_file",
                &format!("{entry} is beside it: a partial file (suffix {suffix})"),
            );
        }
    }
    if let Some(suffix) = suffixes.iter().find(|s| name.ends_with(**s)) {
        report.problem(
            "partial_file",
            &format!("{name} itself is a partial file (suffix {suffix})"),
        );
    }
    if !listing.iter().any(|e| e == name) {
        report.problem("missing", &format!("{name} is not in its folder's listing"));
    }
    companions
}

/// The companions' stats: an empty `-wal` and a `-shm` are noted, a
/// non-empty `-wal` or one that is not a regular file is a problem.
fn companion_stats(
    folder: &Path,
    name: &str,
    companions: &[String],
    report: &mut Report,
) -> Result<serde_json::Map<String, Value>, String> {
    let mut stats = serde_json::Map::new();
    for suffix in companions {
        let path = folder.join(format!("{name}{suffix}"));
        let m = fs::symlink_metadata(&path)
            .map_err(|e| format!("cannot stat {}: {e}", path.display()))?;
        let shown = path.display();
        if !m.file_type().is_file() {
            report.problem("sidecar", &format!("{shown} is not a regular file"));
        } else if suffix == "-wal" && m.len() > 0 {
            report.problem(
                "wal_not_empty",
                &format!(
                    "{shown} holds {} bytes: the file alone is not the whole database",
                    m.len()
                ),
            );
        } else {
            report.note(
                "leftover",
                &format!(
                    "{shown} ({} bytes) is beside it: reported, never copied",
                    m.len()
                ),
            );
        }
        stats.insert(suffix.clone(), snapshot(&m));
    }
    Ok(stats)
}

pub fn run(args: &Args, db: &Path) -> Result<u8, String> {
    let settle = args.settle_secs.ok_or("source-check needs --settle-secs")?;
    let suffixes = suffixes(args)?;
    let name = db
        .file_name()
        .ok_or_else(|| format!("{} has no file name", db.display()))?
        .to_string_lossy()
        .into_owned();
    let folder = match db.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut report = Report::default();

    // 1. The listing, before any stat.
    let listing: Vec<String> = fs::read_dir(&folder)
        .map_err(|e| format!("cannot list {}: {e}", folder.display()))?
        .map(|entry| entry.map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<io::Result<_>>()
        .map_err(|e| format!("cannot list {}: {e}", folder.display()))?;
    let companions = by_listing(&listing, &name, &suffixes, &mut report);

    // 2. Stats.
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let now_ns = i128::try_from(now_ns).map_err(|e| e.to_string())?;
    let meta =
        fs::symlink_metadata(db).map_err(|e| format!("cannot stat {}: {e}", db.display()))?;
    if !meta.file_type().is_file() {
        report.problem(
            "not_regular",
            &format!("{} is not a regular file", db.display()),
        );
    }
    let folder_meta = fs::metadata(&folder).map_err(|e| format!("cannot stat the folder: {e}"))?;
    let companions = companion_stats(&folder, &name, &companions, &mut report)?;
    let (age, folder_age) = (ctime_age(&meta, now_ns), ctime_age(&folder_meta, now_ns));
    let settle = i128::from(settle);
    if age < settle || folder_age < settle {
        report.problem(
            "not_settled",
            &format!(
                "changed {age} s (file) and {folder_age} s (folder) ago, by ctime; wait {settle} s"
            ),
        );
    }

    // 3. The installed library.
    if installed().iter().any(|live| same_file(db, live)) {
        report.problem(
            "installed_library",
            &format!("{} is the installed library: never a source", db.display()),
        );
    }

    // 4. The bytes.
    let sha = if meta.file_type().is_file() {
        let bytes = fs::read(db).map_err(|e| format!("cannot read {}: {e}", db.display()))?;
        Some(sha256::sha256_hex(&bytes))
    } else {
        None
    };

    let ok = report.problems.is_empty();
    crate::print(&json!({
        "db": crate::shown(db),
        "ok": ok,
        "problems": report.problems,
        "notes": report.notes,
        "file": snapshot(&meta),
        "folder": snapshot(&folder_meta),
        "companions": companions,
        "sha256": sha,
    }));
    Ok(if ok { YES } else { NO })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(names: &[&str], suffixes: &[&str]) -> (Vec<String>, Vec<String>) {
        let listing: Vec<String> = names.iter().map(ToString::to_string).collect();
        let mut report = Report::default();
        let companions = by_listing(&listing, "master.db", suffixes, &mut report);
        let codes = report
            .problems
            .iter()
            .map(|p| p["code"].as_str().unwrap_or_default().to_string())
            .collect();
        (companions, codes)
    }

    #[test]
    fn a_copy_with_its_leftovers_passes_the_listing() {
        let (companions, codes) = listed(&["master.db", "master.db-wal", "master.db-shm"], &[]);
        assert_eq!(companions, ["-wal", "-shm"]);
        assert!(codes.is_empty(), "{codes:?}");
    }

    #[test]
    fn a_library_in_use_or_a_partial_file_is_refused() {
        for (names, code) in [
            (&["master.db", "master.db-journal"][..], "journal"),
            (&["master.db", "other.db-wal"][..], "sidecar"),
            (&["master.db", "share"][..], "share_folder"),
            (&["master.db", "Share"][..], "share_folder"),
            (
                &["master.db", "masterPlaylists6.xml"][..],
                "rekordbox_files",
            ),
            (&["master.db", "networkAnalyze6.db"][..], "rekordbox_files"),
            (&["master.db", "master.backup.2.DB"][..], "rekordbox_files"),
            (&["master.db", "master.db.part"][..], "partial_file"),
            (&["other.db"][..], "missing"),
        ] {
            let (_, codes) = listed(names, &[".part"]);
            assert_eq!(codes, [code], "{names:?}");
        }
        let (_, codes) = listed(&["master.db", "master.db.part"], &[]);
        assert!(codes.is_empty(), "no suffixes given: none checked");
    }

    #[test]
    fn a_source_whose_own_name_has_a_partial_suffix_is_refused() {
        let listing = vec!["master.db.part".to_string()];
        let mut report = Report::default();
        by_listing(&listing, "master.db.part", &[".part"], &mut report);
        let codes: Vec<&str> = report
            .problems
            .iter()
            .map(|p| p["code"].as_str().unwrap_or_default())
            .collect();
        assert_eq!(codes, ["partial_file"]);
    }
}
