//! The artwork edit's own pieces (feature `write`): the private copy of the
//! checked image that upstream's call is given, the listing of the share's
//! artwork folder taken before the call, the read-back of the files the
//! call filed, and the report of what a failed call left in the share
//! (`docs/library-edits.md`, *Artwork*).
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
/// type. Empty when the folder is not there.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Listing {
    pub entries: BTreeMap<PathBuf, Kind>,
}

/// Lists the share's artwork folder ([`Listing`]). `share/PIONEER` and
/// `share/PIONEER/Artwork`, where they are, must be plain folders: a link
/// or a file there is an error, as is any listing that fails.
pub(super) fn list(share: &Path) -> io::Result<Listing> {
    for folder in ["PIONEER", ARTWORK_FOLDER] {
        match fs::symlink_metadata(share.join(folder)) {
            Ok(meta) if meta.file_type().is_dir() => {}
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
    Ok(Listing { entries })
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
    let root = share.join(ARTWORK_FOLDER);
    let mut files = BTreeSet::new();
    for relative in &new {
        if walk(&root, relative, &mut files, 0).is_err() {
            return ShareReport::unknown();
        }
    }
    ShareReport {
        changed: !new.is_empty() || !gone.is_empty(),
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

/// The entry of `listing`'s first level that `bucket` is, as the file
/// system may compare names: `bucket` itself when it is there or nothing
/// matches, else the one folder whose name compares equal (`3F2` for `3f2`
/// on a case-insensitive file system).
fn bucket_entry(listing: &Listing, bucket: &str) -> PathBuf {
    let exact = PathBuf::from(bucket);
    if listing.entries.contains_key(&exact) {
        return exact;
    }
    let wanted = compared_name(bucket.as_ref());
    let matching: Vec<&PathBuf> = listing
        .entries
        .keys()
        .filter(|p| p.components().count() == 1 && compared_name(p.as_os_str()) == wanted)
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
    let (bucket, uuid) = parse_image_path(asked.share, image_path, asked.extension)?;
    let folder_at = check_listing(asked, bucket, uuid)?;
    let folder = check_folder(asked.share, &folder_at)?;
    let files = read_files(
        asked,
        &folder,
        &format!("/{ARTWORK_FOLDER}/{bucket}/{uuid}"),
    )?;
    check_given(asked)?;
    Ok(files)
}

/// The listing after is the one before plus `<b>` (when new) and
/// `<b>/<uuid>`, both folders: nothing gone, nothing else new. Gives the new
/// folder's path in the listing.
fn check_listing(asked: &SetAsked<'_>, bucket: &str, uuid: &str) -> Result<PathBuf, String> {
    let after =
        list(asked.share).map_err(|e| format!("listing the share's artwork folder: {e}"))?;
    let bucket_at = bucket_entry(asked.before, bucket);
    let folder_at = bucket_at.join(uuid);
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
        "after the artwork set the share's {ARTWORK_FOLDER} is not the listing before plus {}: \
         new or changed: [{}]; gone or changed: [{}]",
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
    asked: &SetAsked<'_>,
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
    if bytes.len() as u64 != asked.image.size || sha256 != asked.image.sha256 {
        return Err(format!(
            "{} holds {} bytes with SHA-256 {sha256}, not the {} bytes with SHA-256 {} the \
             image check read",
            folder.join(&full).display(),
            bytes.len(),
            asked.image.size,
            asked.image.sha256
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
    fn a_bucket_is_found_as_the_file_system_compares_names() {
        let mut listing = Listing::default();
        listing.entries.insert(PathBuf::from("3F2"), Kind::Folder);
        listing.entries.insert(PathBuf::from("0ab"), Kind::Folder);
        assert_eq!(bucket_entry(&listing, "3f2"), PathBuf::from("3F2"));
        assert_eq!(bucket_entry(&listing, "0ab"), PathBuf::from("0ab"));
        assert_eq!(bucket_entry(&listing, "fff"), PathBuf::from("fff"));
        listing.entries.insert(PathBuf::from("3f2"), Kind::Folder);
        assert_eq!(bucket_entry(&listing, "3f2"), PathBuf::from("3f2"));
    }
}
