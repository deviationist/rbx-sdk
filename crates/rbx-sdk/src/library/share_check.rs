//! The share guard: a library copy's share folder, checked as a write into
//! it checks it (`docs/library.md`, *Share check*;
//! `docs/library-edits.md`, *The target and the write checks*).
//!
//! One implementation for every caller, so they can never disagree: the
//! public read [`share_check`] (feature `rekordbox`) and the write calls
//! that can write into the share folder (`add_track`, feature `write`), as
//! the `not_at_rest` refusal and the `write_checks` read share `in_use.rs`.
//! Nothing here opens a file or writes anything: folders are listed and
//! entries stat'ed (`symlink_metadata`, or the type a listing gives), never
//! followed.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use super::in_use::folder_of;

/// The share's folders upstream writes under: where they exist, each must
/// be a plain folder.
const PLAIN_FOLDERS: [&str; 3] = ["PIONEER", "PIONEER/Artwork", "PIONEER/USBANLZ"];

/// The folders whose first level upstream names by the first three
/// characters of a UUID, and what it files there: artwork in
/// `PIONEER/Artwork/<b>/<uuid>/` (a new UUID, picked inside its call), the
/// analysis files in `PIONEER/USBANLZ/<b>/<rest of the row's UUID>/`.
const BUCKETED: [(&str, &str); 2] = [
    ("PIONEER/Artwork", "artwork"),
    ("PIONEER/USBANLZ", "analysis files"),
];

/// Why a share folder is not one a write goes into. Stable: its names are
/// the edits' refusal reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ShareReason {
    /// `<folder of master_db>/share` is not a folder (or is a link to one).
    ShareMissing,
    /// A folder upstream writes through is a link or a file, or cannot be
    /// read or listed.
    TargetUnsafe,
}

impl ShareReason {
    /// The `snake_case` name, as the edits' refusals give it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ShareMissing => "share_missing",
            Self::TargetUnsafe => "target_unsafe",
        }
    }
}

impl fmt::Display for ShareReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What [`share_check`] found: the reason and a message naming the path.
/// In JSON `{ "reason": "target_unsafe", "message": "..." }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub struct ShareProblem {
    pub reason: ShareReason,
    pub message: String,
}

impl fmt::Display for ShareProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ShareProblem {}

fn unsafe_at(message: String) -> ShareProblem {
    ShareProblem {
        reason: ShareReason::TargetUnsafe,
        message,
    }
}

/// The share folder of the library copy at `master_db`, checked as a write
/// into it checks it: `<folder of master_db>/share` is a folder, not a
/// link (`share_missing`); `share/PIONEER`, `share/PIONEER/Artwork` and
/// `share/PIONEER/USBANLZ`, where they exist, are plain folders, not a
/// link and not a file (`target_unsafe`); and every entry of
/// `share/PIONEER/Artwork` and of `share/PIONEER/USBANLZ` whose name is
/// three hexadecimal characters, in any letter case, is a plain folder
/// (`target_unsafe`; such a folder that cannot be listed is refused too).
/// Gives the share folder.
///
/// Why the last check: upstream files an image (an add's embedded cover,
/// and the artwork and Reload Tag writes) in
/// `PIONEER/Artwork/<b>/<uuid>/`, where `<b>` is the first three characters
/// of a new UUID it picks inside its call, and makes the folders with a
/// `create_dir_all` that follows a link. The name cannot be known before
/// the call, so every name upstream could pick is checked; in any letter
/// case, since on a case-insensitive file system `ABC` is the folder `abc`.
/// An add's analysis files go in `PIONEER/USBANLZ/<b>/...`, `<b>` the first
/// three characters of the new row's UUID: the add makes those folders
/// itself, never through a link, but would find a link only after the
/// import; checked here, it is refused before anything is written. A name
/// is compared as a file system may compare it: the code points HFS+
/// ignores removed, then compatibility-normalised (NFKC) and lower-cased,
/// so a name another file system may take for one of upstream's is checked
/// too. Other names (`misc`, `abcd`, an exported library's `P001`) are not
/// looked at.
///
/// **Lists and stats only.** Nothing is opened for reading or writing,
/// nothing is followed, and nothing is made: a folder that does not exist
/// is made later, under the share, by the write. It says nothing of the
/// target itself (the write calls' target guard does) and opens no
/// database, so `master_db` need not exist. The answer is the share at the
/// moment of the call: a link made after it, by another program on the
/// same copy, is not seen, and a mount point under the share is not looked
/// for.
pub fn share_check(master_db: &Path) -> Result<PathBuf, ShareProblem> {
    let share = folder_of(master_db).join("share");
    match fs::symlink_metadata(&share) {
        Ok(meta) if meta.file_type().is_dir() => {}
        _ => {
            return Err(ShareProblem {
                reason: ShareReason::ShareMissing,
                message: format!(
                    "{} is not a folder: make the library's share folder first",
                    share.display()
                ),
            })
        }
    }
    for name in PLAIN_FOLDERS {
        plain_folder(&share.join(name))?;
    }
    for (name, what) in BUCKETED {
        bucket_folders(&share.join(name), what)?;
    }
    Ok(share)
}

/// `at`, where it exists, is a plain folder: not a link, which a write
/// would go through, and not a file.
fn plain_folder(at: &Path) -> Result<(), ShareProblem> {
    match fs::symlink_metadata(at) {
        Ok(meta) if meta.file_type().is_dir() => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(unsafe_at(format!(
            "{} is not a plain folder (a link or a file): nothing is written through it",
            at.display()
        ))),
        Err(e) => Err(unsafe_at(format!("{} cannot be read: {e}", at.display()))),
    }
}

/// Every entry of `folder` whose name upstream could pick for its first
/// level (`what` is filed there) is a plain folder. Refuses naming the
/// first in name order, and how many more there are.
fn bucket_folders(folder: &Path, what: &str) -> Result<(), ShareProblem> {
    let cannot_list =
        |e: &io::Error| unsafe_at(format!("{} cannot be listed: {e}", folder.display()));
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        // Made later, under the share, by the write.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(cannot_list(&e)),
    };
    let mut not_plain = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| cannot_list(&e))?;
        if !is_bucket_name(&entry.file_name()) {
            continue;
        }
        // The type as the listing gives it (`lstat` where it gives none):
        // a link is a link, never followed.
        let kind = entry
            .file_type()
            .map_err(|e| unsafe_at(format!("{} cannot be read: {e}", entry.path().display())))?;
        if !kind.is_dir() {
            not_plain.push(entry.path());
        }
    }
    not_plain.sort();
    match not_plain.split_first() {
        None => Ok(()),
        Some((first, rest)) => {
            let more = match rest.len() {
                0 => String::new(),
                1 => " (and 1 more)".to_string(),
                n => format!(" (and {n} more)"),
            };
            Err(unsafe_at(format!(
                "{}{more} is not a plain folder (a link or a file): upstream files {what} \
                 in a folder of that name, and nothing is written through it",
                first.display()
            )))
        }
    }
}

/// A name upstream could pick for a folder's first level, as a file system
/// may compare it: three hexadecimal characters (`3f2`, `ABC`) once the
/// code points HFS+ ignores are removed ([`hfs_ignored`]) and the rest is
/// compatibility-normalised (NFKC) and lower-cased. A name that is not
/// UTF-8 is none.
pub(crate) fn is_bucket_name(name: &std::ffi::OsStr) -> bool {
    compared_name(name).is_some_and(|compared| {
        compared.len() == 3 && compared.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// A name as a file system may compare it: the code points HFS+ ignores
/// removed ([`hfs_ignored`]), the rest compatibility-normalised (NFKC) and
/// lower-cased. `None` for a name that is not UTF-8. The artwork write's
/// read-back finds the folder upstream filed into by it, since on a
/// case-insensitive file system upstream's `3f2` may be a folder `3F2`
/// that was there.
pub(crate) fn compared_name(name: &std::ffi::OsStr) -> Option<String> {
    let kept: String = name
        .to_str()?
        .chars()
        .filter(|&c| !hfs_ignored(c))
        .collect();
    Some(kept.nfkc().collect::<String>().to_lowercase())
}

/// The code points HFS+ leaves out when it compares names, so that
/// `a<U+200C>bc` is the folder `abc` there: the list git skips for the same
/// reason (CVE-2014-9390, `utf8.c`, `next_hfs_char`).
fn hfs_ignored(c: char) -> bool {
    matches!(
        c,
        '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn the_names_upstream_could_pick() {
        for name in [
            "000",
            "3f2",
            "abc",
            "ABC",
            "aBc",
            "fff",
            "FFF",
            "9a0",
            // Fullwidth letters and a ligature: names another file system
            // may take for `abc` and `aff`.
            "\u{ff21}\u{ff22}\u{ff23}",
            "a\u{fb00}",
            // With code points HFS+ ignores: `abc` there.
            "a\u{200c}bc",
            "\u{feff}3f2",
            "AB\u{202e}C\u{206f}",
            "a\u{200d}\u{200e}\u{200f}b\u{202a}c",
        ] {
            assert!(is_bucket_name(OsStr::new(name)), "{name}");
        }
        for name in [
            "",
            "ab",
            "abcd",
            "misc",
            "abg",
            "a c",
            ".ab",
            "ab.",
            "0x1",
            "-12",
            "abc ",
            "\u{e9}ab",
            "P001",
            "a\u{200c}bcd",
            "\u{200b}abc",
        ] {
            assert!(!is_bucket_name(OsStr::new(name)), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_is_none() {
        use std::os::unix::ffi::OsStrExt;
        assert!(!is_bucket_name(OsStr::from_bytes(b"a\xffc")));
    }

    #[test]
    fn the_reasons_have_their_refusal_names() {
        for reason in [ShareReason::ShareMissing, ShareReason::TargetUnsafe] {
            assert_eq!(
                serde_json::to_value(reason).unwrap(),
                serde_json::Value::String(reason.as_str().into())
            );
            assert_eq!(reason.to_string(), reason.as_str());
        }
        assert_eq!(ShareReason::ShareMissing.as_str(), "share_missing");
        assert_eq!(ShareReason::TargetUnsafe.as_str(), "target_unsafe");
    }

    #[test]
    fn the_problem_in_json() {
        let problem = unsafe_at("x is not a plain folder".into());
        let json = serde_json::to_value(&problem).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "reason": "target_unsafe", "message": "x is not a plain folder" })
        );
        assert_eq!(
            serde_json::from_value::<ShareProblem>(json).unwrap(),
            problem
        );
    }
}
