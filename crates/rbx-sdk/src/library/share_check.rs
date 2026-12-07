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

use unicode_normalization::UnicodeNormalization;

use super::in_use::folder_of;

/// The share's folders upstream writes under: where they exist, each must
/// be a plain folder.
const PLAIN_FOLDERS: [&str; 3] = ["PIONEER", "PIONEER/Artwork", "PIONEER/USBANLZ"];

/// The folder upstream files artwork in, each image in
/// `<three hexadecimal characters>/<uuid>/` under it.
const ARTWORK: &str = "PIONEER/Artwork";

/// Why a share folder is not one a write goes into. Stable: its names are
/// the edits' refusal reasons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
#[derive(Debug, Clone, PartialEq, Eq)]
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
/// `share/PIONEER/Artwork` whose name is three hexadecimal characters, in
/// any letter case, is a plain folder (`target_unsafe`; an `Artwork` folder
/// that cannot be listed is refused too). Gives the share folder.
///
/// Why the last check: upstream files an image (an add's embedded cover,
/// and the artwork and Reload Tag writes) in
/// `PIONEER/Artwork/<b>/<uuid>/`, where `<b>` is the first three characters
/// of a new UUID it picks inside its call, and makes the folders with a
/// `create_dir_all` that follows a link. The name cannot be known before
/// the call, so every name upstream could pick is checked; in any letter
/// case, since on a case-insensitive file system `ABC` is the folder `abc`.
/// A name is compared compatibility-normalised (NFKC) and lower-cased, so a
/// name that another file system may take for one of upstream's is checked
/// too. Other names (`misc`, `abcd`) are not looked at.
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
    artwork_folders(&share.join(ARTWORK))?;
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

/// Every entry of the `Artwork` folder whose name upstream could pick for
/// an image's first folder is a plain folder. Refuses naming the first in
/// name order, and how many more there are.
fn artwork_folders(artwork: &Path) -> Result<(), ShareProblem> {
    let cannot_list =
        |e: &io::Error| unsafe_at(format!("{} cannot be listed: {e}", artwork.display()));
    let entries = match fs::read_dir(artwork) {
        Ok(entries) => entries,
        // Made later, under the share, by the write.
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(cannot_list(&e)),
    };
    let mut not_plain = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| cannot_list(&e))?;
        if !is_artwork_folder_name(&entry.file_name()) {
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
                "{}{more} is not a plain folder (a link or a file): upstream files artwork \
                 in a folder of that name, and nothing is written through it",
                first.display()
            )))
        }
    }
}

/// A name upstream could pick for an image's first folder, as a file
/// system may compare it: three hexadecimal characters once
/// compatibility-normalised (NFKC) and lower-cased (`3f2`, `ABC`). A name
/// that is not UTF-8 is none.
fn is_artwork_folder_name(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    let compared = name.nfkc().collect::<String>().to_lowercase();
    compared.len() == 3 && compared.bytes().all(|b| b.is_ascii_hexdigit())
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
        ] {
            assert!(is_artwork_folder_name(OsStr::new(name)), "{name}");
        }
        for name in [
            "", "ab", "abcd", "misc", "abg", "a c", ".ab", "ab.", "0x1", "-12", "abc ", "\u{e9}ab",
        ] {
            assert!(!is_artwork_folder_name(OsStr::new(name)), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_is_none() {
        use std::os::unix::ffi::OsStrExt;
        assert!(!is_artwork_folder_name(OsStr::from_bytes(b"a\xffc")));
    }

    #[test]
    fn the_reasons_have_their_refusal_names() {
        assert_eq!(ShareReason::ShareMissing.as_str(), "share_missing");
        assert_eq!(ShareReason::TargetUnsafe.to_string(), "target_unsafe");
    }
}
