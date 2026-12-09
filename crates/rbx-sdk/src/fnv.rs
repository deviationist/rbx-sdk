//! FNV-1a 64, for artwork fingerprints. Change detection only, not security;
//! no hash crate for fifteen lines.

const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0000_0100_0000_01b3;

/// The FNV-1a 64-bit hash of `bytes`.
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    fnv1a64_on(OFFSET, bytes)
}

/// The hash `hash` (an [`fnv1a64`] so far, or [`FNV_START`]) taken on
/// over `bytes`: a hash of many pieces without holding them together.
#[must_use]
pub fn fnv1a64_on(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(PRIME)
    })
}

/// The hash of nothing: where [`fnv1a64_on`] starts.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub const FNV_START: u64 = OFFSET;

/// [`fnv1a64`] as 16 lowercase hex digits.
#[must_use]
pub fn fnv1a64_hex(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a64(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors from the FNV reference (isthe.com/chongo/tech/comp/fnv).
    #[test]
    fn matches_the_reference_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn taken_on_in_pieces_is_the_whole() {
        let pieces = fnv1a64_on(fnv1a64_on(FNV_START, b"foo"), b"bar");
        assert_eq!(pieces, fnv1a64(b"foobar"));
    }

    #[test]
    fn hex_is_sixteen_digits() {
        assert_eq!(fnv1a64_hex(b""), "cbf29ce484222325");
        assert_eq!(fnv1a64_hex(b"foobar"), "85944171f73967e8");
    }
}
