//! The artwork edit's own pieces (feature `write`): the private copy of the
//! checked image that upstream's call is given, the listing of the share's
//! artwork folder taken before the call, the read-back of the files the
//! call filed, and the report of what a failed call left in the share
//! (`docs/library-edits.md`, *Artwork*). The listing, the file read-back
//! and the failure report serve a reload's cover too (`reload.rs`): the
//! cover upstream's reload files is the same three files in a new folder.
//!
//! Upstream's `set_artwork_with_undo` writes the files (its
//! `write_artwork_sizes`, through `rbl_core::durable`); the SDK writes only
//! the private copy, in a mode-0700 folder of its own under the system's
//! temp directory, and removes it when the call is done. Everything else
//! here lists, stats and reads: nothing in the share is opened for writing,
//! made or removed, and no link is followed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use super::model::WrittenFile;
use super::summary::under_share;
use crate::library::artwork_image::{read_file, ArtworkImage, MAX_ARTWORK_BYTES};
use crate::library::share_check::{compared_name, is_bucket_name};
use crate::sha256::sha256_hex;
use crate::tags::sniff_mime;

/// Where upstream files artwork, under the share.
pub(super) const ARTWORK_FOLDER: &str = "PIONEER/Artwork";

/// The two small sizes upstream makes beside the image, and their side.
const SMALL_SIZES: [(&str, u32); 2] = [("artwork_m.jpg", 240), ("artwork_s.jpg", 80)];

/// How deep the failure report walks a new folder (upstream writes one
/// level under its new `<b>/<uuid>/`).
const REPORT_DEPTH: usize = 8;

/// An entry's type as a listing gives it, never followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Folder,
    File,
    Link,
    Other,
}

impl Kind {
    fn of(kind: fs::FileType) -> Self {
        if kind.is_symlink() {
            Self::Link
        } else if kind.is_dir() {
            Self::Folder
        } else if kind.is_file() {
            Self::File
        } else {
            Self::Other
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Folder => "a folder",
            Self::File => "a file",
            Self::Link => "a link",
            Self::Other => "neither a file nor a folder",
        }
    }
}

/// `share/PIONEER/Artwork` two levels deep: every entry of the folder, and
/// every entry of each of its plain folders whose name upstream could pick
/// (three hexadecimal characters, compared as the share guard compares
/// them), by its path relative to the folder (`3f2`, `3f2/3f2a…`), with its
/// type. Empty when the folder is not there. With the folder's identity
/// (device and inode, on unix), so a folder put in its place, or a share
/// swapped for another, shows even when it holds the same names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Listing {
    pub entries: BTreeMap<PathBuf, Kind>,
    /// `share/PIONEER/Artwork`'s device and inode; `None` when it is not
    /// there (and off unix).
    pub root: Option<(u64, u64)>,
}

/// A folder's device and inode, on unix.
#[allow(clippy::unnecessary_wraps)] // `None` off unix
fn identity(meta: &fs::Metadata) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        None
    }
}

/// Lists the share's artwork folder ([`Listing`]). `share/PIONEER` and
/// `share/PIONEER/Artwork`, where they are, must be plain folders: a link
/// or a file there is an error, as is any listing that fails.
pub(super) fn list(share: &Path) -> io::Result<Listing> {
    let mut root_id = None;
    for folder in ["PIONEER", ARTWORK_FOLDER] {
        match fs::symlink_metadata(share.join(folder)) {
            Ok(meta) if meta.file_type().is_dir() => root_id = identity(&meta),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Listing::default()),
            Ok(_) => {
                return Err(io::Error::other(format!(
                    "{} is not a plain folder",
                    share.join(folder).display()
                )))
            }
            Err(e) => return Err(e),
        }
    }
    let root = share.join(ARTWORK_FOLDER);
    let mut entries = BTreeMap::new();
    for entry in fs::read_dir(&root)? {
        let entry = entry?;
        let name = PathBuf::from(entry.file_name());
        let kind = Kind::of(entry.file_type()?);
        if kind == Kind::Folder && is_bucket_name(&entry.file_name()) {
            for inner in fs::read_dir(entry.path())? {
                let inner = inner?;
                entries.insert(name.join(inner.file_name()), Kind::of(inner.file_type()?));
            }
        }
        entries.insert(name, kind);
    }
    Ok(Listing {
        entries,
        root: root_id,
    })
}

/// A path under the artwork folder, share-relative as the library stores
/// paths (`/PIONEER/Artwork/3f2/…`).
fn share_relative(relative: &Path) -> String {
    let names: Vec<String> = relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    format!("/{ARTWORK_FOLDER}/{}", names.join("/"))
}

/// The entries of `after` that `before` does not hold as they are, and
/// those of `before` that `after` lacks.
fn differences(before: &Listing, after: &Listing) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let new = after
        .entries
        .iter()
        .filter(|(path, kind)| before.entries.get(*path) != Some(*kind))
        .map(|(path, _)| path.clone())
        .collect();
    let gone = before
        .entries
        .iter()
        .filter(|(path, kind)| after.entries.get(*path) != Some(*kind))
        .map(|(path, _)| path.clone())
        .collect();
    (new, gone)
}

/// What a failed artwork set left in the share: whether the listing moved
/// (or could not be taken again), and the files the new entries hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ShareReport {
    pub changed: bool,
    /// `None` when the listing, or a walk of a new folder, failed.
    pub files: Option<Vec<String>>,
}

impl ShareReport {
    /// A failure before upstream's call: nothing was written in the share.
    pub(super) fn untouched() -> Self {
        Self {
            changed: false,
            files: Some(Vec::new()),
        }
    }

    /// The share could not be compared with what it held before.
    pub(super) fn unknown() -> Self {
        Self {
            changed: true,
            files: None,
        }
    }
}

/// Lists the share's artwork folder again after a failed call and compares
/// it with `before` (decision 6: the files are reported, never removed).
pub(super) fn after_failure(share: &Path, before: &Listing) -> ShareReport {
    let Ok(after) = list(share) else {
        return ShareReport::unknown();
    };
    let (new, gone) = differences(before, &after);
    // A folder made by the call, where there was none, is in `new`.
    let swapped = before.root.is_some() && before.root != after.root;
    let root = share.join(ARTWORK_FOLDER);
    let mut files = BTreeSet::new();
    for relative in &new {
        if walk(&root, relative, &mut files, 0).is_err() {
            return ShareReport::unknown();
        }
    }
    ShareReport {
        changed: swapped || !new.is_empty() || !gone.is_empty(),
        files: Some(files.into_iter().collect()),
    }
}

/// Every non-folder entry at or under `relative` (a link is an entry, never
/// followed), share-relative, into `files`.
fn walk(
    root: &Path,
    relative: &Path,
    files: &mut BTreeSet<String>,
    depth: usize,
) -> io::Result<()> {
    let meta = fs::symlink_metadata(root.join(relative))?;
    if !meta.file_type().is_dir() {
        files.insert(share_relative(relative));
        return Ok(());
    }
    if depth >= REPORT_DEPTH {
        return Err(io::Error::other("too deep"));
    }
    for entry in fs::read_dir(root.join(relative))? {
        walk(root, &relative.join(entry?.file_name()), files, depth + 1)?;
    }
    Ok(())
}

/// The private copy of the checked image that upstream's call reads: the
/// exact bytes the image check read, in a mode-0700 folder of its own under
/// the system's temp directory, named `image.<ext>` with the image's
/// extension in lower case (upstream lowers it too). So upstream files the
/// bytes that were checked, whatever happens to the caller's file after the
/// check, and a file put in its place (a FIFO, a device) is never read.
/// Removed when dropped, on every path.
pub(super) struct PrivateImage {
    dir: tempfile::TempDir,
    path: PathBuf,
}

impl PrivateImage {
    /// Writes `bytes` to a new private copy named `image.<extension>`.
    pub(super) fn new(bytes: &[u8], extension: &str) -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("rbx-sdk-artwork-")
            .tempdir()?;
        // Mode 0700 whatever the umask or the `tempfile` default.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))?;
        }
        let path = dir.path().join(format!("image.{extension}"));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(Self { dir, path })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Removes the copy and its folder. An error leaves them for the
    /// system's temp cleaning; the library is not affected either way.
    pub(super) fn remove(self) {
        let _ = self.dir.close();
    }
}

/// The old artwork's files, share-relative, in name order: the file
/// `image_path` (a track's `ImagePath` before the call) names and, beside
/// it, `<stem>_m.jpg` and `<stem>_s.jpg` (the two sizes upstream and
/// rekordbox keep beside an image), each where it is a regular file. Only
/// those names are looked at (stat'ed, never opened): an old folder may
/// hold other tracks' artwork. Empty when none is there, or when the path
/// is not a plain share-relative path.
pub(super) fn kept_files(share: &Path, image_path: &str) -> Vec<String> {
    let Ok(full) = under_share(share, image_path) else {
        return Vec::new();
    };
    let (Some(folder), Some(name)) = (full.parent(), full.file_name()) else {
        return Vec::new();
    };
    let name = name.to_string_lossy().into_owned();
    let stem = name
        .rsplit_once('.')
        .map_or(name.as_str(), |(stem, _)| stem);
    let relative_folder = image_path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let mut kept: Vec<String> = [
        name.clone(),
        format!("{stem}_m.jpg"),
        format!("{stem}_s.jpg"),
    ]
    .into_iter()
    .filter(|candidate| {
        fs::symlink_metadata(folder.join(candidate)).is_ok_and(|m| m.file_type().is_file())
    })
    .map(|candidate| format!("{relative_folder}/{candidate}"))
    .collect();
    kept.sort();
    kept.dedup();
    kept
}

/// The old artwork's files are still there after the call, each a regular
/// file (the read-back's check that the call left them).
pub(super) fn still_kept(share: &Path, kept: &[String]) -> Result<(), String> {
    for relative in kept {
        let there = under_share(share, relative)
            .ok()
            .and_then(|p| fs::symlink_metadata(p).ok())
            .is_some_and(|m| m.file_type().is_file());
        if !there {
            return Err(format!(
                "after the artwork edit the old artwork's file {relative} is no longer there"
            ));
        }
    }
    Ok(())
}

/// What an artwork set asked, for its read-back.
pub(super) struct SetAsked<'a> {
    /// The share folder the share guard checked.
    pub share: &'a Path,
    /// The listing before upstream's call.
    pub before: &'a Listing,
    /// What the image check read of the image given.
    pub image: &'a ArtworkImage,
    /// The image as given.
    pub given: &'a Path,
    /// Its extension, in lower case.
    pub extension: &'a str,
}

/// Upstream's UUID shape: 8-4-4-4-12 lower-case hexadecimal digits.
fn is_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, len)| {
            group.len() == len
                && group
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

/// `ImagePath` after a set, as upstream writes it:
/// `/PIONEER/Artwork/<b>/<uuid>/artwork.<ext>`, a plain share-relative path,
/// `<uuid>` in upstream's shape, `<b>` its first three characters, `<ext>`
/// the extension given in lower case. Gives `<b>` and `<uuid>`.
fn parse_image_path<'p>(
    share: &Path,
    image_path: &'p str,
    extension: &str,
) -> Result<(&'p str, &'p str), String> {
    let bad = |why: &str| format!("the read-back's ImagePath `{image_path}` {why}");
    under_share(share, image_path).map_err(|_| bad("is not a plain share-relative path"))?;
    let rest = image_path
        .strip_prefix(&format!("/{ARTWORK_FOLDER}/"))
        .ok_or_else(|| bad(&format!("is not under /{ARTWORK_FOLDER}/")))?;
    let [bucket, uuid, name] = rest.split('/').collect::<Vec<_>>()[..] else {
        return Err(bad("is not /PIONEER/Artwork/<b>/<uuid>/<file>"));
    };
    if !is_uuid(uuid) {
        return Err(bad(&format!("names the folder `{uuid}`, not a UUID")));
    }
    if uuid.get(..3) != Some(bucket) {
        return Err(bad(&format!(
            "files `{uuid}` under `{bucket}`, not under its first three characters"
        )));
    }
    if name != format!("artwork.{extension}") {
        return Err(bad(&format!("names `{name}`, not `artwork.{extension}`")));
    }
    Ok((bucket, uuid))
}

/// The first-level folder the call filed into, decided from the disk
/// after the call: `bucket` itself when `after` holds `bucket/<uuid>`, or
/// holds `bucket` where `before` did not. Only when `after` holds neither
/// is another spelling taken: the one first-level entry whose name
/// compares equal to `bucket` as a file system may compare names and that
/// holds `<uuid>` (on a case-insensitive file system upstream's `3f2` is a
/// `3F2` that was there). Otherwise `bucket`, which the listing check then
/// finds missing. So on a case-sensitive file system an existing `3F2`
/// never stands in for the `3f2` upstream made.
fn bucket_entry(before: &Listing, after: &Listing, bucket: &str, uuid: &str) -> PathBuf {
    let exact = PathBuf::from(bucket);
    if after.entries.contains_key(&exact.join(uuid))
        || (after.entries.contains_key(&exact) && !before.entries.contains_key(&exact))
    {
        return exact;
    }
    let wanted = compared_name(bucket.as_ref());
    let matching: Vec<&PathBuf> = after
        .entries
        .keys()
        .filter(|p| {
            p.components().count() == 1
                && **p != exact
                && compared_name(p.as_os_str()) == wanted
                && after.entries.contains_key(&p.join(uuid))
        })
        .collect();
    match matching[..] {
        [one] => one.clone(),
        _ => exact,
    }
}

/// Reads a file the call filed, as a regular file (never followed, one
/// link, at most the image limit and one byte).
fn read_filed(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("{} cannot be read: {e}", path.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{} is not a regular file", path.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(format!(
                "{} has {} links, not one: a write landed on a file another name shares",
                path.display(),
                meta.nlink()
            ));
        }
    }
    read_file(path, MAX_ARTWORK_BYTES)
        .map(|(bytes, _)| bytes)
        .map_err(|r| r.message)
}

/// The read-back of an artwork set's files (step 10), after its row's:
/// `image_path` is the row's `ImagePath` after the call. The listing is the
/// one before plus the new folder `<b>/<uuid>` (and `<b>` when it is new),
/// whose canonical path lies under the share's canonical `PIONEER/Artwork`,
/// holding exactly `artwork.<ext>`, `artwork_m.jpg` and `artwork_s.jpg`,
/// each a regular file with one link: `artwork.<ext>` the bytes the image
/// check read (size and SHA-256), the small sizes JPEGs that decode at
/// 240×240 and 80×80. The image given has the size, SHA-256 and
/// modification time the check saw. Gives the three files; a mismatch is
/// its message.
pub(super) fn read_back_set(
    asked: &SetAsked<'_>,
    image_path: &str,
) -> Result<Vec<WrittenFile>, String> {
    let files = read_back_filed(
        &Filed {
            share: asked.share,
            before: asked.before,
            size: asked.image.size,
            sha256: &asked.image.sha256,
            extension: asked.extension,
            what: "the artwork set",
            source: "the image check read",
        },
        image_path,
    )?;
    check_given(asked)?;
    Ok(files)
}

/// What a call filed in the share, for the read-back of its files: an
/// artwork set's image, or the cover a reload filed from a track's file.
pub(super) struct Filed<'a> {
    /// The share folder.
    pub share: &'a Path,
    /// The listing before upstream's call.
    pub before: &'a Listing,
    /// The size and SHA-256 `artwork.<ext>` must have.
    pub size: u64,
    pub sha256: &'a str,
    /// `<ext>`, in lower case, as upstream names the file.
    pub extension: &'a str,
    /// The write, in a mismatch message (`the artwork set`).
    pub what: &'a str,
    /// Where the bytes `artwork.<ext>` must hold come from, in a mismatch
    /// message (`the image check read`).
    pub source: &'a str,
}

/// The read-back of the files a call filed (step 10), after its row's:
/// `image_path` is the row's `ImagePath` after the call. The listing is the
/// one before plus the new folder `<b>/<uuid>` (and `<b>` when it is new),
/// whose canonical path lies under the share's canonical `PIONEER/Artwork`,
/// holding exactly `artwork.<ext>`, `artwork_m.jpg` and `artwork_s.jpg`,
/// each a regular file with one link: `artwork.<ext>` the bytes expected
/// (size and SHA-256), the small sizes JPEGs that decode at 240×240 and
/// 80×80. Gives the three files; a mismatch is its message.
pub(super) fn read_back_filed(
    filed: &Filed<'_>,
    image_path: &str,
) -> Result<Vec<WrittenFile>, String> {
    let (bucket, uuid) = parse_image_path(filed.share, image_path, filed.extension)?;
    let folder_at = check_listing(filed, bucket, uuid)?;
    let folder = check_folder(filed.share, &folder_at)?;
    read_files(
        filed,
        &folder,
        &format!("/{ARTWORK_FOLDER}/{bucket}/{uuid}"),
    )
}

/// The listing of the share's artwork folder is the one before: the same
/// folder (device and inode), nothing new, nothing gone. What a call that
/// filed nothing must leave.
pub(super) fn unchanged(share: &Path, before: &Listing, what: &str) -> Result<(), String> {
    let after = list(share).map_err(|e| format!("listing the share's artwork folder: {e}"))?;
    if before.root.is_some() && before.root != after.root {
        return Err(format!(
            "the share's {ARTWORK_FOLDER} is another folder than the one listed before the call \
             (its device and inode changed)"
        ));
    }
    let (new, gone) = differences(before, &after);
    if new.is_empty() && gone.is_empty() {
        return Ok(());
    }
    let shown = |paths: &[PathBuf]| {
        paths
            .iter()
            .map(|p| share_relative(p))
            .collect::<Vec<_>>()
            .join(", ")
    };
    Err(format!(
        "after {what} the share's {ARTWORK_FOLDER} is not the listing before, though no file \
         was filed: new or changed: [{}]; gone or changed: [{}]",
        shown(&new),
        shown(&gone)
    ))
}

/// The listing after is of the same artwork folder (device and inode) and
/// is the one before plus `<b>` (when new) and `<b>/<uuid>`, both folders,
/// `<b>/<uuid>` not there before: nothing gone, nothing else new. `<b>` is
/// decided from the disk ([`bucket_entry`]). Gives the new folder's path in
/// the listing.
fn check_listing(asked: &Filed<'_>, bucket: &str, uuid: &str) -> Result<PathBuf, String> {
    let after =
        list(asked.share).map_err(|e| format!("listing the share's artwork folder: {e}"))?;
    if asked.before.root.is_some() && asked.before.root != after.root {
        return Err(format!(
            "the share's {ARTWORK_FOLDER} is another folder than the one listed before the call \
             (its device and inode changed)"
        ));
    }
    let bucket_at = bucket_entry(asked.before, &after, bucket, uuid);
    let folder_at = bucket_at.join(uuid);
    if asked.before.entries.contains_key(&folder_at) {
        return Err(format!(
            "{} was there before the call: the files were not written into a new folder",
            share_relative(&folder_at)
        ));
    }
    let mut expected = asked.before.clone();
    expected.entries.insert(bucket_at, Kind::Folder);
    expected.entries.insert(folder_at.clone(), Kind::Folder);
    let (new, gone) = differences(&expected, &after);
    if new.is_empty() && gone.is_empty() {
        return Ok(folder_at);
    }
    let shown = |paths: &[PathBuf]| {
        paths
            .iter()
            .map(|p| {
                let kind = after
                    .entries
                    .get(p)
                    .or_else(|| asked.before.entries.get(p))
                    .map_or("", |k| k.name());
                format!("{} ({kind})", share_relative(p))
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    Err(format!(
        "after {} the share's {ARTWORK_FOLDER} is not the listing before plus {}: new or \
         changed: [{}]; gone or changed: [{}]",
        asked.what,
        share_relative(&folder_at),
        shown(&new),
        shown(&gone)
    ))
}

/// The new folder resolves to a folder two levels under the share's
/// canonical artwork folder (no link on the way). Gives its path.
fn check_folder(share: &Path, folder_at: &Path) -> Result<PathBuf, String> {
    let root = share.join(ARTWORK_FOLDER);
    let folder = root.join(folder_at);
    let canonical = |p: &Path| {
        fs::canonicalize(p).map_err(|e| format!("{} cannot be resolved: {e}", p.display()))
    };
    let (root_real, folder_real) = (canonical(&root)?, canonical(&folder)?);
    let inside = folder_real
        .parent()
        .and_then(Path::parent)
        .is_some_and(|grand| grand == root_real);
    if !inside {
        return Err(format!(
            "the new artwork folder {} resolves to {}, not to a folder two levels under {}",
            folder.display(),
            folder_real.display(),
            root_real.display()
        ));
    }
    Ok(folder)
}

/// The folder holds exactly `artwork.<ext>`, `artwork_m.jpg` and
/// `artwork_s.jpg`, each read back; `relative` is the folder's
/// share-relative path. Gives them in name order.
fn read_files(
    asked: &Filed<'_>,
    folder: &Path,
    relative: &str,
) -> Result<Vec<WrittenFile>, String> {
    let full = format!("artwork.{}", asked.extension);
    let mut names: Vec<String> = fs::read_dir(folder)
        .and_then(|entries| {
            entries
                .map(|e| e.map(|e| e.file_name().to_string_lossy().into_owned()))
                .collect()
        })
        .map_err(|e| format!("{} cannot be listed: {e}", folder.display()))?;
    names.sort();
    let mut want = vec![
        full.clone(),
        SMALL_SIZES[0].0.into(),
        SMALL_SIZES[1].0.into(),
    ];
    want.sort();
    if names != want {
        return Err(format!(
            "the new artwork folder {} holds [{}], not [{}]",
            folder.display(),
            names.join(", "),
            want.join(", ")
        ));
    }
    let mut files = Vec::new();
    let bytes = read_filed(&folder.join(&full))?;
    let sha256 = sha256_hex(&bytes);
    if bytes.len() as u64 != asked.size || sha256 != asked.sha256 {
        return Err(format!(
            "{} holds {} bytes with SHA-256 {sha256}, not the {} bytes with SHA-256 {} {}",
            folder.join(&full).display(),
            bytes.len(),
            asked.size,
            asked.sha256,
            asked.source
        ));
    }
    files.push(WrittenFile {
        path: format!("{relative}/{full}"),
        size: bytes.len() as u64,
        sha256,
    });
    for (name, side) in SMALL_SIZES {
        let path = folder.join(name);
        let bytes = read_filed(&path)?;
        let decoded = (sniff_mime(&bytes) == "image/jpeg")
            .then(|| image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).ok())
            .flatten();
        match decoded {
            Some(d) if (d.width(), d.height()) == (side, side) => {}
            Some(d) => {
                return Err(format!(
                    "{} is {}×{}, not {side}×{side}",
                    path.display(),
                    d.width(),
                    d.height()
                ))
            }
            None => return Err(format!("{} does not decode as a JPEG", path.display())),
        }
        files.push(WrittenFile {
            path: format!("{relative}/{name}"),
            size: bytes.len() as u64,
            sha256: sha256_hex(&bytes),
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// The image given has the size, SHA-256 and modification time the image
/// check saw.
fn check_given(asked: &SetAsked<'_>) -> Result<(), String> {
    let (bytes, mtime_ns) = read_file(asked.given, MAX_ARTWORK_BYTES).map_err(|r| {
        format!(
            "the image given cannot be read again after the set: {}",
            r.message
        )
    })?;
    let sha256 = sha256_hex(&bytes);
    if bytes.len() as u64 == asked.image.size
        && sha256 == asked.image.sha256
        && mtime_ns == asked.image.mtime_ns
    {
        return Ok(());
    }
    Err(format!(
        "the image given, {}, changed during the set: {} bytes, SHA-256 {sha256}, mtime {} ns; \
         the check saw {} bytes, SHA-256 {}, mtime {} ns",
        asked.given.display(),
        bytes.len(),
        mtime_ns,
        asked.image.size,
        asked.image.sha256,
        asked.image.mtime_ns
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstreams_uuid_shape() {
        assert!(is_uuid("3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21"));
        for bad in [
            "3F2A9C1E-8D4B-4C2A-9E1F-0B7D5A6C4E21",
            "3f2a9c1e8d4b4c2a9e1f0b7d5a6c4e21",
            "3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e2",
            "3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21-",
            "3f2a9c1g-8d4b-4c2a-9e1f-0b7d5a6c4e21",
            "",
        ] {
            assert!(!is_uuid(bad), "{bad}");
        }
    }

    #[test]
    fn the_image_path_upstream_writes() {
        let share = Path::new("/share");
        let good = "/PIONEER/Artwork/3f2/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.jpeg";
        assert_eq!(
            parse_image_path(share, good, "jpeg").unwrap(),
            ("3f2", "3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21")
        );
        for (bad, says) in [
            (good, "not `artwork.jpg`"),
            (
                "/PIONEER/Artwork/3f3/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.jpg",
                "not under its first three characters",
            ),
            (
                "/PIONEER/Artwork/3f2/../3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.jpg",
                "plain share-relative",
            ),
            (
                "/PIONEER/Artwork/3f2/x/3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21/artwork.jpg",
                "is not /PIONEER/Artwork/<b>/<uuid>/<file>",
            ),
            ("/PIONEER/Other/3f2/abc/artwork.jpg", "is not under"),
            ("/PIONEER/Artwork/abc/abcdef/artwork.jpg", "not a UUID"),
            ("", "plain share-relative"),
        ] {
            let message = parse_image_path(share, bad, "jpg").unwrap_err();
            assert!(message.contains(says), "{bad}: {message}");
        }
    }

    #[test]
    fn the_listing_and_its_differences() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        assert_eq!(list(&share).unwrap(), Listing::default(), "no share yet");
        let root = share.join(ARTWORK_FOLDER);
        fs::create_dir_all(root.join("0ab/old")).unwrap();
        fs::create_dir_all(root.join("misc/deeper")).unwrap();
        fs::write(root.join("0ab/old/artwork.jpg"), b"x").unwrap();
        let before = list(&share).unwrap();
        let keys: Vec<String> = before
            .entries
            .keys()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        // `misc` is listed but not looked into: upstream never picks it.
        assert_eq!(keys, ["0ab", "0ab/old", "misc"]);
        assert_eq!(after_failure(&share, &before), ShareReport::untouched());

        fs::create_dir_all(root.join("3f2/new")).unwrap();
        fs::write(root.join("3f2/new/artwork.png"), b"x").unwrap();
        fs::write(root.join("3f2/new/.tmp1"), b"x").unwrap();
        fs::write(root.join("0ab/stray"), b"x").unwrap();
        let report = after_failure(&share, &before);
        assert!(report.changed);
        assert_eq!(
            report.files.unwrap(),
            [
                "/PIONEER/Artwork/0ab/stray",
                "/PIONEER/Artwork/3f2/new/.tmp1",
                "/PIONEER/Artwork/3f2/new/artwork.png",
            ]
        );
        // Something gone counts too.
        fs::remove_dir_all(root.join("misc")).unwrap();
        fs::remove_dir_all(root.join("3f2")).unwrap();
        fs::remove_file(root.join("0ab/stray")).unwrap();
        let report = after_failure(&share, &before);
        assert_eq!(
            report,
            ShareReport {
                changed: true,
                files: Some(Vec::new())
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_the_artwork_folder_is_an_error_and_never_followed() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir_all(elsewhere.join("abc")).unwrap();
        fs::create_dir_all(share.join("PIONEER")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, share.join(ARTWORK_FOLDER)).unwrap();
        assert!(list(&share).is_err());
        assert_eq!(
            after_failure(&share, &Listing::default()),
            ShareReport::unknown()
        );
        // A link at the first level is an entry, not looked into.
        fs::remove_file(share.join(ARTWORK_FOLDER)).unwrap();
        fs::create_dir(share.join(ARTWORK_FOLDER)).unwrap();
        std::os::unix::fs::symlink(&elsewhere, share.join(ARTWORK_FOLDER).join("3f2")).unwrap();
        let listing = list(&share).unwrap();
        assert_eq!(
            listing.entries.into_iter().collect::<Vec<_>>(),
            [(PathBuf::from("3f2"), Kind::Link)]
        );
    }

    #[test]
    fn the_private_copy_holds_the_bytes_and_goes_away() {
        let copy = PrivateImage::new(b"\x89PNG bytes", "png").unwrap();
        let path = copy.path().to_path_buf();
        assert_eq!(path.file_name().unwrap(), "image.png");
        assert_eq!(fs::read(&path).unwrap(), b"\x89PNG bytes");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(path.parent().unwrap()), 0o700);
        }
        let folder = path.parent().unwrap().to_path_buf();
        copy.remove();
        assert!(!folder.exists());
        // Dropped without `remove` (a panic unwinding): gone too.
        let copy = PrivateImage::new(b"x", "jpeg").unwrap();
        let folder = copy.path().parent().unwrap().to_path_buf();
        drop(copy);
        assert!(!folder.exists());
    }

    #[test]
    fn the_bucket_is_decided_from_the_disk_after_the_call() {
        let uuid = "3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21";
        let listing = |entries: &[(&str, Kind)]| Listing {
            entries: entries
                .iter()
                .map(|(p, k)| (PathBuf::from(p), *k))
                .collect(),
            root: None,
        };
        let f = Kind::Folder;
        let with = |b: &str| format!("{b}/{uuid}");
        // Case-sensitive: `3F2` was there, upstream made `3f2/<uuid>`.
        let before = listing(&[("3F2", f)]);
        let after = listing(&[("3F2", f), ("3f2", f), (&with("3f2"), f)]);
        assert_eq!(
            bucket_entry(&before, &after, "3f2", uuid),
            PathBuf::from("3f2")
        );
        // The same, with `<uuid>` not there: the new exact `3f2` still wins.
        let after = listing(&[("3F2", f), ("3f2", f)]);
        assert_eq!(
            bucket_entry(&before, &after, "3f2", uuid),
            PathBuf::from("3f2")
        );
        // Case-insensitive: `3F2` was there and is the folder filed into.
        let after = listing(&[("3F2", f), (&with("3F2"), f)]);
        assert_eq!(
            bucket_entry(&before, &after, "3f2", uuid),
            PathBuf::from("3F2")
        );
        // `3F2` without `<uuid>` never stands in for `3f2`.
        let after = listing(&[("3F2", f)]);
        assert_eq!(
            bucket_entry(&before, &after, "3f2", uuid),
            PathBuf::from("3f2")
        );
        // An exact bucket that was there, holding `<uuid>`.
        let before = listing(&[("3f2", f)]);
        let after = listing(&[("3f2", f), (&with("3f2"), f)]);
        assert_eq!(
            bucket_entry(&before, &after, "3f2", uuid),
            PathBuf::from("3f2")
        );
    }

    // -----------------------------------------------------------------
    // The read-back of a set, against a share made by hand: what upstream
    // files, then each way it can be wrong.
    // -----------------------------------------------------------------

    const UUID: &str = "3f2a9c1e-8d4b-4c2a-9e1f-0b7d5a6c4e21";

    /// A share with old artwork (`0ab/old/…`, `misc`), an image given, its
    /// check, and the listing before the call.
    struct Hand {
        dir: tempfile::TempDir,
        share: PathBuf,
        given: PathBuf,
        image: ArtworkImage,
        bytes: Vec<u8>,
        before: Listing,
    }

    impl Hand {
        fn new() -> Self {
            Self::with(&[])
        }

        /// With `folders` made under the artwork folder before the listing.
        fn with(folders: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let share = dir.path().join("share");
            let root = share.join(ARTWORK_FOLDER);
            fs::create_dir_all(root.join("0ab/old")).unwrap();
            fs::create_dir_all(root.join("misc")).unwrap();
            fs::write(root.join("0ab/old/artwork.jpg"), b"old").unwrap();
            for folder in folders {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            let given = dir.path().join("cover.png");
            fs::write(&given, crate::testing::png_image(30, 20)).unwrap();
            let (image, bytes) =
                crate::library::artwork_image::check_artwork_image_bytes(&given).unwrap();
            let before = list(&share).unwrap();
            Self {
                dir,
                share,
                given,
                image,
                bytes,
                before,
            }
        }

        fn root(&self) -> PathBuf {
            self.share.join(ARTWORK_FOLDER)
        }

        /// Files the image as upstream does, in `<bucket>/<UUID>/`.
        fn file_in(&self, bucket: &str) -> PathBuf {
            let folder = self.root().join(bucket).join(UUID);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("artwork.png"), &self.bytes).unwrap();
            fs::write(
                folder.join("artwork_m.jpg"),
                crate::testing::jpeg_image(240, 240),
            )
            .unwrap();
            fs::write(
                folder.join("artwork_s.jpg"),
                crate::testing::jpeg_image(80, 80),
            )
            .unwrap();
            folder
        }

        fn file(&self) -> PathBuf {
            self.file_in("3f2")
        }

        fn read_back(&self) -> Result<Vec<WrittenFile>, String> {
            read_back_set(
                &SetAsked {
                    share: &self.share,
                    before: &self.before,
                    image: &self.image,
                    given: &self.given,
                    extension: "png",
                },
                &format!("/{ARTWORK_FOLDER}/3f2/{UUID}/artwork.png"),
            )
        }

        /// The read-back fails, saying `says`.
        fn fails(&self, says: &str) {
            let message = self.read_back().unwrap_err();
            assert!(message.contains(says), "{message}");
        }
    }

    #[test]
    fn a_set_as_upstream_files_it_reads_back() {
        let hand = Hand::new();
        hand.file();
        let files = hand.read_back().unwrap();
        let names: Vec<&str> = files
            .iter()
            .map(|f| f.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(names, ["artwork.png", "artwork_m.jpg", "artwork_s.jpg"]);
        assert_eq!(files[0].sha256, hand.image.sha256);
        let _ = hand.dir.path();
    }

    /// B1: on a case-sensitive file system an existing `3F2` is left
    /// alone and upstream's new `3f2` reads back; on a case-insensitive
    /// one (`3F2` filed into) it reads back too.
    #[test]
    fn a_bucket_in_another_case_reads_back_either_way() {
        let hand = Hand::with(&["3F2"]);
        hand.file();
        hand.read_back().unwrap();
        let hand = Hand::with(&["3F2"]);
        hand.file_in("3F2");
        hand.read_back().unwrap();
        // Both there: the exact one is upstream's; the other is stray. Only
        // where the file system keeps both spellings: a case-insensitive one
        // (APFS) holds one folder for `3F2` and `3f2`.
        if case_sensitive() {
            let hand = Hand::with(&["3F2"]);
            hand.file();
            hand.file_in("3F2");
            hand.fails("new or changed: [/PIONEER/Artwork/3F2/");
        }
    }

    /// Whether the temp directory's file system tells `A` from `a`.
    fn case_sensitive() -> bool {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("A")).unwrap();
        !dir.path().join("a").exists()
    }

    #[test]
    fn other_bytes_in_the_full_image_fail() {
        let hand = Hand::new();
        let folder = hand.file();
        fs::write(
            folder.join("artwork.png"),
            crate::testing::png_image(31, 20),
        )
        .unwrap();
        hand.fails("the image check read");
    }

    #[test]
    fn a_missing_or_extra_file_fails() {
        let hand = Hand::new();
        let folder = hand.file();
        fs::remove_file(folder.join("artwork_s.jpg")).unwrap();
        hand.fails("holds [artwork.png, artwork_m.jpg], not");
        let hand = Hand::new();
        let folder = hand.file();
        fs::write(folder.join(".tmp1"), b"x").unwrap();
        hand.fails("holds [.tmp1, artwork.png");
    }

    #[test]
    fn a_small_size_that_is_not_its_jpeg_fails() {
        let hand = Hand::new();
        let folder = hand.file();
        fs::write(
            folder.join("artwork_m.jpg"),
            crate::testing::jpeg_image(239, 240),
        )
        .unwrap();
        hand.fails("is 239×240, not 240×240");
        let hand = Hand::new();
        let folder = hand.file();
        fs::write(
            folder.join("artwork_m.jpg"),
            crate::testing::png_image(240, 240),
        )
        .unwrap();
        hand.fails("does not decode as a JPEG");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_with_another_link_fails() {
        let hand = Hand::new();
        let folder = hand.file();
        fs::hard_link(
            folder.join("artwork.png"),
            hand.dir.path().join("elsewhere.png"),
        )
        .unwrap();
        hand.fails("has 2 links, not one");
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_bucket_fails() {
        // New, as a link to a folder outside holding the files.
        let hand = Hand::new();
        let outside = hand.dir.path().join("outside");
        let folder = outside.join(UUID);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("artwork.png"), &hand.bytes).unwrap();
        fs::write(
            folder.join("artwork_m.jpg"),
            crate::testing::jpeg_image(240, 240),
        )
        .unwrap();
        fs::write(
            folder.join("artwork_s.jpg"),
            crate::testing::jpeg_image(80, 80),
        )
        .unwrap();
        std::os::unix::fs::symlink(&outside, hand.root().join("3f2")).unwrap();
        hand.fails("/PIONEER/Artwork/3f2 (a link)");
        // Replacing a folder that was there.
        let hand = Hand::with(&["3f2/keep"]);
        fs::rename(hand.root().join("3f2"), hand.dir.path().join("moved")).unwrap();
        let moved = hand.dir.path().join("moved");
        fs::create_dir_all(moved.join(UUID)).unwrap();
        std::os::unix::fs::symlink(&moved, hand.root().join("3f2")).unwrap();
        hand.fails("/PIONEER/Artwork/3f2 (a link)");
    }

    #[test]
    fn a_stray_or_gone_entry_fails() {
        let hand = Hand::new();
        hand.file();
        fs::write(hand.root().join("stray"), b"x").unwrap();
        hand.fails("new or changed: [/PIONEER/Artwork/stray (a file)]");
        let hand = Hand::new();
        hand.file();
        fs::create_dir(hand.root().join("0ab/stray")).unwrap();
        hand.fails("new or changed: [/PIONEER/Artwork/0ab/stray (a folder)]");
        let hand = Hand::new();
        hand.file();
        fs::remove_dir_all(hand.root().join("0ab/old")).unwrap();
        hand.fails("gone or changed: [/PIONEER/Artwork/0ab/old (a folder)]");
    }

    /// N1: a folder that was there before the call is not a new one.
    #[test]
    fn a_folder_there_before_fails() {
        let hand = Hand::with(&[&format!("3f2/{UUID}")]);
        hand.file();
        hand.fails("was there before the call");
    }

    /// N2: an artwork folder put in place of the one listed, with the same
    /// names, fails.
    #[cfg(unix)]
    #[test]
    fn another_artwork_folder_fails() {
        let hand = Hand::new();
        hand.file();
        let root = hand.root();
        let aside = hand.dir.path().join("aside");
        fs::rename(&root, &aside).unwrap();
        fs::create_dir(&root).unwrap();
        for entry in fs::read_dir(&aside).unwrap() {
            let entry = entry.unwrap();
            fs::rename(entry.path(), root.join(entry.file_name())).unwrap();
        }
        hand.fails("is another folder than the one listed before the call");
        let report = after_failure(&hand.share, &hand.before);
        assert!(report.changed);
    }

    /// The new folder must resolve two levels under the artwork folder: a
    /// `<b>/<uuid>` that is a link out of the share fails (the listing
    /// fails first in the read-back; this is the check behind it).
    #[cfg(unix)]
    #[test]
    fn a_folder_that_resolves_elsewhere_fails() {
        let hand = Hand::new();
        let outside = hand.dir.path().join("outside");
        fs::create_dir(&outside).unwrap();
        fs::create_dir(hand.root().join("3f2")).unwrap();
        std::os::unix::fs::symlink(&outside, hand.root().join("3f2").join(UUID)).unwrap();
        let rel = PathBuf::from("3f2").join(UUID);
        let message = check_folder(&hand.share, &rel).unwrap_err();
        assert!(
            message.contains("not to a folder two levels under"),
            "{message}"
        );
        fs::remove_file(hand.root().join("3f2").join(UUID)).unwrap();
        fs::create_dir(hand.root().join("3f2").join(UUID)).unwrap();
        check_folder(&hand.share, &rel).unwrap();
    }

    #[test]
    fn the_image_given_changed_fails() {
        let hand = Hand::new();
        hand.file();
        fs::write(&hand.given, crate::testing::png_image(30, 21)).unwrap();
        hand.fails("changed during the set");
    }

    #[test]
    fn the_old_files_kept_are_named_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        let share = dir.path().join("share");
        let old = share.join("PIONEER/Artwork/00001");
        fs::create_dir_all(&old).unwrap();
        for name in ["a1.jpg", "a1_m.jpg", "a2.jpg", "a2_m.jpg"] {
            fs::write(old.join(name), b"x").unwrap();
        }
        let kept = kept_files(&share, "/PIONEER/Artwork/00001/a1.jpg");
        assert_eq!(
            kept,
            [
                "/PIONEER/Artwork/00001/a1.jpg",
                "/PIONEER/Artwork/00001/a1_m.jpg"
            ],
            "only the image's own, not the folder's other tracks'"
        );
        still_kept(&share, &kept).unwrap();
        fs::remove_file(old.join("a1_m.jpg")).unwrap();
        assert!(still_kept(&share, &kept).unwrap_err().contains("a1_m.jpg"));
        assert_eq!(
            kept_files(&share, "/PIONEER/Artwork/00001/none.jpg"),
            Vec::<String>::new()
        );
        assert_eq!(
            kept_files(&share, "/PIONEER/../x.jpg"),
            Vec::<String>::new()
        );
        assert_eq!(
            kept_files(&dir.path().join("no-share"), "/PIONEER/a.jpg"),
            Vec::<String>::new()
        );
    }
}
