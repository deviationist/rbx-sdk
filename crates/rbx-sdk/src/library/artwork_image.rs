//! The image checks an artwork edit makes, as a read (`check_artwork_image`):
//! rb's dry run and form ask the same code the write's step 3 runs
//! (`docs/library.md`, *Artwork*). Reads the file once, at most
//! [`MAX_ARTWORK_BYTES`] and one byte; writes nothing.
//!
//! Knowingly stricter than upstream's app, by the operator's choice: its Add
//! Artwork passes the chosen file straight to upstream's
//! `set_artwork_with_undo`, which checks only the extension.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::sha256::sha256_hex;
use crate::tags::sniff_mime;
use crate::version::LIBRARY_SCHEMA_VERSION;

/// The largest image the check takes, 32 MiB: upstream holds the whole
/// file in memory and decodes it.
pub const MAX_ARTWORK_BYTES: u64 = 32 * 1024 * 1024;

/// An image the checks took: what an artwork edit would file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ArtworkImage {
    pub schema_version: u32,
    /// As given, lossy UTF-8.
    pub path: String,
    /// By the extension, which the signature matches.
    pub format: ArtworkFormat,
    /// The bytes read.
    pub size: u64,
    /// The file's modification time when it was read, from the opened file,
    /// in nanoseconds since the Unix epoch (negative before it).
    pub mtime_ns: i64,
    /// SHA-256 of the bytes read, 64 lowercase hex digits.
    pub sha256: String,
    /// In pixels, as upstream's `image` crate decodes it.
    pub width: u32,
    pub height: u32,
}

/// The two formats upstream files as artwork.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ArtworkFormat {
    /// `jpg` or `jpeg`, in any case.
    Jpeg,
    /// `png`, in any case.
    Png,
}

impl ArtworkFormat {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
        }
    }
}

impl fmt::Display for ArtworkFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An image the checks refused, and why. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ArtworkImageRefusal {
    pub reason: ArtworkImageReason,
    pub message: String,
}

impl fmt::Display for ArtworkImageRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ArtworkImageRefusal {}

/// Why an image was refused, in the order the checks run. The set may grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ArtworkImageReason {
    /// The path is relative: the SDK has no working directory to join it to.
    NotAbsolute,
    /// The extension is not `jpg`, `jpeg` or `png` in any case: upstream's
    /// own rule and message (`<path> is not a JPEG or PNG`). Checked before
    /// the file is looked at.
    NotJpegOrPng,
    /// Nothing is there, or it is not a regular file once links are followed
    /// (a folder, a FIFO, a socket, a device). Checked from the metadata,
    /// then again from the opened file, which is opened without blocking:
    /// the check never blocks on a FIFO, also one put in the file's place
    /// after the metadata was read.
    NotAFile,
    /// Over [`MAX_ARTWORK_BYTES`]: by its size, or by the read, which stops
    /// one byte past it, so a file that grows is refused too.
    TooLarge,
    /// The first bytes are not the extension's format (JPEG's `FF D8 FF`,
    /// PNG's eight-byte signature).
    WrongSignature,
    /// Upstream's `image` crate does not decode it, within its default
    /// memory limit (512 MiB for the decoded image).
    Undecodable,
    /// The file could not be looked at: its metadata, the open or the read
    /// failed. Not a last step: it is the reason wherever that happens.
    Unreadable,
}

impl ArtworkImageReason {
    /// The `snake_case` name the JSON uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotAbsolute => "not_absolute",
            Self::NotJpegOrPng => "not_jpeg_or_png",
            Self::NotAFile => "not_a_file",
            Self::TooLarge => "too_large",
            Self::WrongSignature => "wrong_signature",
            Self::Undecodable => "undecodable",
            Self::Unreadable => "unreadable",
        }
    }
}

impl fmt::Display for ArtworkImageReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

fn refuse(reason: ArtworkImageReason, message: String) -> ArtworkImageRefusal {
    ArtworkImageRefusal { reason, message }
}

/// The format upstream's `set_artwork` files a path as: its extension,
/// ASCII case ignored, as upstream lowers it (`write.rs`, `set_artwork`).
fn format_of(path: &Path) -> Option<ArtworkFormat> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "jpg" | "jpeg" => Some(ArtworkFormat::Jpeg),
        "png" => Some(ArtworkFormat::Png),
        _ => None,
    }
}

/// The MIME type `sniff_mime` gives the format's signature.
fn mime_of(format: ArtworkFormat) -> &'static str {
    match format {
        ArtworkFormat::Jpeg => "image/jpeg",
        ArtworkFormat::Png => "image/png",
    }
}

/// Reads at most `limit` and one byte of `file`.
fn read_capped(file: File, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Opens `path` for reading, without blocking on unix (`O_NONBLOCK`): a FIFO
/// put in the file's place after its metadata was read opens at once, and
/// the check of the opened file refuses it. A regular file reads as ever.
fn open_for_read(path: &Path) -> io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    options.open(path)
}

/// Nanoseconds since the Unix epoch, negative before it; `None` past `i64`.
fn mtime_ns(t: SystemTime) -> Option<i64> {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_nanos()).ok(),
        Err(e) => i64::try_from(e.duration().as_nanos()).ok().map(|n| -n),
    }
}

/// The file's bytes, at most `limit`, and its modification time:
/// `not_a_file`, `too_large` or `unreadable` otherwise. The metadata comes
/// first, links followed, so a folder, a FIFO or a device is refused before
/// it is opened; the open does not block, and the opened file is checked
/// again. The artwork write reads its image again with it for the
/// read-back, and the files upstream filed.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn read_file(path: &Path, limit: u64) -> Result<(Vec<u8>, i64), ArtworkImageRefusal> {
    use ArtworkImageReason as R;
    let shown = path.display();
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            return Err(refuse(R::NotAFile, format!("{shown} does not exist")));
        }
        Err(e) => return Err(unreadable(path, &e)),
    };
    if !meta.is_file() {
        return Err(not_a_file(path));
    }
    if meta.len() > limit {
        return Err(refuse(
            R::TooLarge,
            format!(
                "{shown} is {} bytes, over the {limit} bytes an artwork image may have",
                meta.len()
            ),
        ));
    }
    let file = open_for_read(path).map_err(|e| unreadable(path, &e))?;
    read_opened(path, file, limit)
}

fn unreadable(path: &Path, e: &io::Error) -> ArtworkImageRefusal {
    refuse(
        ArtworkImageReason::Unreadable,
        format!("{} cannot be read: {e}", path.display()),
    )
}

fn not_a_file(path: &Path) -> ArtworkImageRefusal {
    refuse(
        ArtworkImageReason::NotAFile,
        format!("{} is not a regular file", path.display()),
    )
}

/// The opened file checked again (still a regular file: something else may
/// have taken its place since the metadata), its modification time, and its
/// bytes. The read stops one byte past `limit`, so a file that grew past it
/// is refused too.
fn read_opened(path: &Path, file: File, limit: u64) -> Result<(Vec<u8>, i64), ArtworkImageRefusal> {
    let meta = file.metadata().map_err(|e| unreadable(path, &e))?;
    if !meta.is_file() {
        return Err(not_a_file(path));
    }
    let mtime = meta.modified().ok().and_then(mtime_ns).ok_or_else(|| {
        refuse(
            ArtworkImageReason::Unreadable,
            format!("{} has no modification time it can give", path.display()),
        )
    })?;
    let bytes = read_capped(file, limit).map_err(|e| unreadable(path, &e))?;
    if bytes.len() as u64 > limit {
        return Err(refuse(
            ArtworkImageReason::TooLarge,
            format!(
                "{} grew past the {limit} bytes an artwork image may have",
                path.display()
            ),
        ));
    }
    Ok((bytes, mtime))
}

/// Checks an image as an artwork edit does before it writes, and reads its
/// facts. Reads the file once, at most [`MAX_ARTWORK_BYTES`] and one byte;
/// writes nothing. A link is followed. The checks, in order:
/// [`ArtworkImageReason`].
///
/// Feature `rekordbox`; needs no library, no `write` and no `AccessMode`.
pub fn check_artwork_image(path: &Path) -> Result<ArtworkImage, ArtworkImageRefusal> {
    check_capped(path, MAX_ARTWORK_BYTES).map(|(image, _)| image)
}

/// [`check_artwork_image`], with the bytes it read and checked: the artwork
/// write files exactly these (through a private copy of them), so what
/// upstream files is what was checked, whatever happens to the file after.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) fn check_artwork_image_bytes(
    path: &Path,
) -> Result<(ArtworkImage, Vec<u8>), ArtworkImageRefusal> {
    check_capped(path, MAX_ARTWORK_BYTES)
}

/// [`check_artwork_image_bytes`] with the size limit as an argument, so the
/// unit tests can reach it without a 32 MiB file.
fn check_capped(path: &Path, limit: u64) -> Result<(ArtworkImage, Vec<u8>), ArtworkImageRefusal> {
    use ArtworkImageReason as R;
    let shown = path.display();
    if !path.is_absolute() {
        return Err(refuse(
            R::NotAbsolute,
            format!("{shown} is not absolute: join the working directory first"),
        ));
    }
    // Upstream's rule and message, before the file is looked at.
    let Some(format) = format_of(path) else {
        return Err(refuse(
            R::NotJpegOrPng,
            format!("{shown} is not a JPEG or PNG"),
        ));
    };
    let (bytes, mtime_ns) = read_file(path, limit)?;
    let size = bytes.len() as u64;
    if sniff_mime(&bytes) != mime_of(format) {
        return Err(refuse(
            R::WrongSignature,
            format!(
                "{shown} is named as a {} but does not start as one",
                match format {
                    ArtworkFormat::Jpeg => "JPEG",
                    ArtworkFormat::Png => "PNG",
                }
            ),
        ));
    }
    // Upstream's own decode, as it checks an embedded cover before it files
    // it (`save_embedded_cover`) and as `write_artwork_sizes` decodes for the
    // two small sizes: `image::load_from_memory`, default limits.
    let decoded = match image::load_from_memory(&bytes) {
        Ok(decoded) => decoded,
        Err(e) => {
            return Err(refuse(
                R::Undecodable,
                format!("{shown} does not decode as an image: {e}"),
            ));
        }
    };
    let image = ArtworkImage {
        schema_version: LIBRARY_SCHEMA_VERSION,
        path: path.to_string_lossy().into_owned(),
        format,
        size,
        mtime_ns,
        sha256: sha256_hex(&bytes),
        width: decoded.width(),
        height: decoded.height(),
    };
    Ok((image, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_names_the_format_in_any_case() {
        for (name, format) in [
            ("/a.jpg", Some(ArtworkFormat::Jpeg)),
            ("/a.JPEG", Some(ArtworkFormat::Jpeg)),
            ("/a.Jpg", Some(ArtworkFormat::Jpeg)),
            ("/a.png", Some(ArtworkFormat::Png)),
            ("/a.PNG", Some(ArtworkFormat::Png)),
            ("/a.gif", None),
            ("/a.jpg.txt", None),
            ("/jpg", None),
            ("/.png", None),
            ("/a", None),
        ] {
            assert_eq!(format_of(Path::new(name)), format, "{name}");
        }
    }

    #[test]
    fn the_read_stops_one_byte_past_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.png");
        std::fs::write(&path, vec![0_u8; 100]).unwrap();
        let file = File::open(&path).unwrap();
        assert_eq!(read_capped(file, 10).unwrap().len(), 11);
        let file = File::open(&path).unwrap();
        assert_eq!(read_capped(file, 100).unwrap().len(), 100);
    }

    #[test]
    fn a_limit_below_the_size_refuses_by_the_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        let png = crate::testing::png_image(3, 2);
        let size = png.len() as u64;
        std::fs::write(&path, &png).unwrap();
        let refusal = check_capped(&path, size - 1).unwrap_err();
        assert_eq!(refusal.reason, ArtworkImageReason::TooLarge);
        assert!(
            refusal.message.contains(&format!("{size} bytes")),
            "{}",
            refusal.message
        );
        // At the limit it is taken.
        let (image, bytes) = check_capped(&path, size).unwrap();
        assert_eq!(image.size, size);
        assert_eq!(bytes, png, "the bytes checked are given back");
        assert_eq!((image.width, image.height), (3, 2));
    }

    /// A FIFO in the file's place after its metadata was read: the open
    /// returns at once (`O_NONBLOCK`; without it, an open for reading
    /// blocks until a writer comes), and the opened file is refused. On its
    /// own thread, so an open that blocked fails the test instead of hanging
    /// it.
    #[cfg(unix)]
    #[test]
    fn a_fifo_after_the_metadata_is_opened_without_blocking_and_refused() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("x.jpg");
        // `mkfifo(1)`: on Linux and macOS alike (rustix has no mkfifoat on macOS).
        assert!(std::process::Command::new("mkfifo")
            .arg("-m")
            .arg("600")
            .arg(&fifo)
            .status()
            .unwrap()
            .success());
        let (tx, rx) = std::sync::mpsc::channel();
        let path = fifo.clone();
        std::thread::spawn(move || {
            let outcome = open_for_read(&path).map(|file| read_opened(&path, file, 100));
            let _ = tx.send(outcome);
        });
        let outcome = rx
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("opening a FIFO with no writer returns without blocking");
        let refusal = outcome.unwrap().unwrap_err();
        assert_eq!(refusal.reason, ArtworkImageReason::NotAFile);
    }

    /// A file that grew past the limit after its metadata was read: the
    /// read stops one byte past it and refuses.
    #[test]
    fn a_file_that_grew_past_the_limit_is_refused_by_the_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        std::fs::write(&path, vec![0_u8; 100]).unwrap();
        // The metadata saw 10 bytes or fewer; the file holds 100 now.
        let file = open_for_read(&path).unwrap();
        let refusal = read_opened(&path, file, 10).unwrap_err();
        assert_eq!(refusal.reason, ArtworkImageReason::TooLarge);
        assert!(refusal.message.contains("grew past"), "{}", refusal.message);
        // At its size it is read whole, with its modification time.
        let file = open_for_read(&path).unwrap();
        let (bytes, mtime) = read_opened(&path, file, 100).unwrap();
        assert_eq!(bytes.len(), 100);
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(Some(mtime), mtime_ns(modified));
    }

    #[test]
    fn mtime_ns_counts_from_the_epoch_both_ways() {
        let second = std::time::Duration::from_secs(1);
        assert_eq!(mtime_ns(UNIX_EPOCH), Some(0));
        assert_eq!(mtime_ns(UNIX_EPOCH + second), Some(1_000_000_000));
        assert_eq!(mtime_ns(UNIX_EPOCH - second), Some(-1_000_000_000));
    }

    #[test]
    fn the_reasons_name_themselves_as_the_json_does() {
        for reason in [
            ArtworkImageReason::NotAbsolute,
            ArtworkImageReason::NotJpegOrPng,
            ArtworkImageReason::NotAFile,
            ArtworkImageReason::TooLarge,
            ArtworkImageReason::WrongSignature,
            ArtworkImageReason::Undecodable,
            ArtworkImageReason::Unreadable,
        ] {
            assert_eq!(
                serde_json::to_value(reason).unwrap(),
                serde_json::Value::from(reason.as_str())
            );
            assert_eq!(reason.to_string(), reason.as_str());
        }
        for format in [ArtworkFormat::Jpeg, ArtworkFormat::Png] {
            assert_eq!(
                serde_json::to_value(format).unwrap(),
                serde_json::Value::from(format.as_str())
            );
        }
    }
}
