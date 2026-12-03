//! File fingerprints, JSON files, and timestamps (no date crate: the tool adds
//! no dependencies).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::files::Fingerprint;

/// Size and modification time of a regular file; `None` when it is missing,
/// not a regular file, or has no readable modification time.
pub fn fingerprint(path: &Path) -> Option<Fingerprint> {
    let md = fs::metadata(path).ok()?;
    if !md.is_file() {
        return None;
    }
    Some(Fingerprint {
        size: md.len(),
        mtime_ns: mtime_ns(md.modified().ok()?)?,
    })
}

fn mtime_ns(t: SystemTime) -> Option<i64> {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_nanos()).ok(),
        Err(e) => i64::try_from(e.duration().as_nanos()).ok().map(|n| -n),
    }
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not valid: {e}", path.display()))
}

/// Writes pretty JSON through a temp file and a rename, creating folders.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| format!("cannot serialize: {e}"))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    fs::write(&tmp, text + "\n").map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// `(year, month, day)` of a day count since 1970-01-01 (proleptic Gregorian).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `YYYY-MM-DDTHH:MM:SSZ` (UTC) for a Unix time in seconds.
pub fn iso_utc(secs: i64) -> String {
    let (y, m, d) = civil(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}

pub fn now_iso() -> String {
    iso_utc(now_secs())
}

/// A label (or tag) that is safe as part of a file or folder name: path
/// separators and `..` become `_`, so it can never leave its folder. Empty
/// becomes `local`.
pub fn sanitize_label(label: &str) -> String {
    let cleaned = label.replace(['/', '\\', '\0'], "_").replace("..", "_");
    if cleaned.trim().is_empty() {
        "local".into()
    } else {
        cleaned
    }
}

/// Today's date, `YYYY-MM-DD` (UTC), for report names.
pub fn today() -> String {
    now_iso().chars().take(10).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn iso_known_values() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso_utc(1_782_987_930), "2026-07-02T10:25:30Z");
        assert_eq!(iso_utc(-1), "1969-12-31T23:59:59Z");
    }

    #[test]
    fn labels_cannot_leave_their_folder() {
        assert_eq!(sanitize_label("canary-1"), "canary-1");
        assert_eq!(sanitize_label("a/b\\c"), "a_b_c");
        assert_eq!(sanitize_label(".."), "_");
        assert_eq!(sanitize_label(" "), "local");
        for bad in ["../x", "/abs", "a/../b", "..\\x", "...//"] {
            let s = sanitize_label(bad);
            assert!(!s.contains(['/', '\\']) && !s.contains(".."), "{s}");
        }
    }

    #[test]
    fn json_round_trip_and_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a/b.json");
        write_json(&p, &vec![1, 2, 3]).unwrap();
        assert_eq!(read_json::<Vec<i32>>(&p).unwrap(), vec![1, 2, 3]);
        assert!(read_json::<Vec<i32>>(&dir.path().join("none.json")).is_err());
        assert_eq!(
            fingerprint(&p).unwrap().size,
            fs::metadata(&p).unwrap().len()
        );
        assert!(fingerprint(dir.path()).is_none());
    }
}
