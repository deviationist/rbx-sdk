//! Artwork: MIME sniff and fingerprint. Owned by slice S1.

use super::model::ArtworkInfo;
use crate::fnv::fnv1a64_hex;

/// The picture's MIME type by its magic bytes (`image/jpeg`, `image/png`,
/// `image/gif`, `image/bmp`, `image/webp`), else `application/octet-stream`.
/// Never trusts a tag's own MIME field: the bytes decide.
pub(crate) fn sniff_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

/// Describes picture bytes: size, FNV-1a 64 fingerprint and MIME type.
pub(crate) fn info(bytes: &[u8]) -> ArtworkInfo {
    ArtworkInfo {
        mime: sniff_mime(bytes).to_string(),
        bytes: bytes.len() as u64,
        fnv1a64: fnv1a64_hex(bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{tiny_jpeg, tiny_png};

    #[test]
    fn mime_comes_from_the_bytes() {
        assert_eq!(sniff_mime(&tiny_jpeg()), "image/jpeg");
        assert_eq!(sniff_mime(&tiny_png()), "image/png");
        assert_eq!(sniff_mime(b"GIF89a\x01\x00"), "image/gif");
        assert_eq!(sniff_mime(b"GIF87a\x01\x00"), "image/gif");
        assert_eq!(sniff_mime(b"BM\x36\x00\x00\x00"), "image/bmp");
        assert_eq!(sniff_mime(b"RIFF\x24\x00\x00\x00WEBPVP8 "), "image/webp");
        // RIFF but not WEBP, too short, empty, unknown.
        assert_eq!(
            sniff_mime(b"RIFF\x24\x00\x00\x00WAVEfmt "),
            "application/octet-stream"
        );
        assert_eq!(sniff_mime(b"RIFF"), "application/octet-stream");
        assert_eq!(sniff_mime(&[]), "application/octet-stream");
        assert_eq!(sniff_mime(b"hello"), "application/octet-stream");
    }

    #[test]
    fn info_has_size_fingerprint_and_type() {
        let png = tiny_png();
        let i = info(&png);
        assert_eq!(i.mime, "image/png");
        assert_eq!(i.bytes, 67);
        assert_eq!(i.fnv1a64.len(), 16);
        assert_eq!(i.fnv1a64, crate::fnv::fnv1a64_hex(&png));
    }
}
