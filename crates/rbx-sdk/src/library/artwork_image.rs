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
    /// never by opening.
    NotAFile,
    /// Over [`MAX_ARTWORK_BYTES`]: by its size, or by the read, which stops
    /// one byte past it, so a file that grows is refused too.
    TooLarge,
    /// The first bytes are not the extension's format (JPEG's `FF D8 FF`,
    /// PNG's eight-byte signature).
    WrongSignature,
    /// Upstream's `image` crate does not decode it, within its default
    /// memory limit.
    Undecodable,
    /// The metadata or the read failed.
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

/// The file's bytes, at most `limit`: `not_a_file`, `too_large` or
/// `unreadable` otherwise. The metadata comes first, links followed: a FIFO
/// would block a read and a device could be endless, so neither is opened.
fn read_file(path: &Path, limit: u64) -> Result<Vec<u8>, ArtworkImageRefusal> {
    use ArtworkImageReason as R;
    let shown = path.display();
    let unreadable = |e: io::Error| refuse(R::Unreadable, format!("{shown} cannot be read: {e}"));
    let not_a_file = || refuse(R::NotAFile, format!("{shown} is not a regular file"));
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
        Err(e) => return Err(unreadable(e)),
    };
    if !meta.is_file() {
        return Err(not_a_file());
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
    let file = File::open(path).map_err(unreadable)?;
    // What was opened is checked again: still a regular file. The read
    // stops one byte past the limit, so a file that grew is refused too.
    // What it cannot see: a FIFO put in the file's place between the
    // metadata and the open, which would block the open (as for any read of
    // a file another program swaps under it).
    if !file.metadata().map_err(unreadable)?.is_file() {
        return Err(not_a_file());
    }
    let bytes = read_capped(file, limit).map_err(unreadable)?;
    if bytes.len() as u64 > limit {
        return Err(refuse(
            R::TooLarge,
            format!("{shown} grew past the {limit} bytes an artwork image may have"),
        ));
    }
    Ok(bytes)
}

/// Checks an image as an artwork edit does before it writes, and reads its
/// facts. Reads the file once, at most [`MAX_ARTWORK_BYTES`] and one byte;
/// writes nothing. A link is followed. The checks, in order:
/// [`ArtworkImageReason`].
///
/// Feature `rekordbox`; needs no library, no `write` and no `AccessMode`.
pub fn check_artwork_image(path: &Path) -> Result<ArtworkImage, ArtworkImageRefusal> {
    check_capped(path, MAX_ARTWORK_BYTES)
}

/// [`check_artwork_image`] with the size limit as an argument, so the unit
/// tests can reach it without a 32 MiB file.
fn check_capped(path: &Path, limit: u64) -> Result<ArtworkImage, ArtworkImageRefusal> {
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
    let bytes = read_file(path, limit)?;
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
    Ok(ArtworkImage {
        schema_version: LIBRARY_SCHEMA_VERSION,
        path: path.to_string_lossy().into_owned(),
        format,
        size,
        sha256: sha256_hex(&bytes),
        width: decoded.width(),
        height: decoded.height(),
    })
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
        let image = check_capped(&path, size).unwrap();
        assert_eq!(image.size, size);
        assert_eq!((image.width, image.height), (3, 2));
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
