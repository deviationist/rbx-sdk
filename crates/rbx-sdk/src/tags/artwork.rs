//! Artwork: MIME sniff and fingerprint. Owned by slice S1 from here on.

use super::model::ArtworkInfo;
use crate::fnv::fnv1a64_hex;

/// Describes picture bytes: size, FNV-1a 64 fingerprint and MIME type.
///
/// **Stub** in the contract release: the size and fingerprint are real, the
/// MIME type is always `application/octet-stream`. S1 adds the sniff
/// (`image/jpeg`, `image/png`, `image/gif`, `image/bmp`, `image/webp`).
#[allow(dead_code)] // S1's `read_tags` calls it
pub(crate) fn info(bytes: &[u8]) -> ArtworkInfo {
    ArtworkInfo {
        mime: "application/octet-stream".to_string(),
        bytes: bytes.len() as u64,
        fnv1a64: fnv1a64_hex(bytes),
    }
}
