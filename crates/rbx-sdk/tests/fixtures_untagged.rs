//! The committed audio fixtures carry no tag, checked from the raw bytes (ffmpeg
//! writes an `ID3v2` header into an MP3 unless told not to, and an encoder tag
//! into most containers). Every test that adds a tag starts from these, so a
//! stray tag here would hide behind the one the test wrote.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use rbx_sdk::testing::{audio_fixture_bytes, Fixture};

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// The chunk ids of an IFF-style file (AIFF big-endian sizes, WAV little).
fn chunk_ids(bytes: &[u8], big_endian: bool) -> Vec<[u8; 4]> {
    let mut ids = Vec::new();
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id: [u8; 4] = bytes[at..at + 4].try_into().unwrap();
        let size: [u8; 4] = bytes[at + 4..at + 8].try_into().unwrap();
        let size = if big_endian {
            u32::from_be_bytes(size)
        } else {
            u32::from_le_bytes(size)
        } as usize;
        ids.push(id);
        at += 8 + size + (size % 2);
    }
    assert_eq!(at, bytes.len(), "the chunks account for every byte");
    ids
}

#[test]
fn the_mp3_has_no_id3v2_id3v1_or_ape_tag() {
    let b = audio_fixture_bytes(Fixture::Mp3);
    assert!(!b.starts_with(b"ID3"), "ID3v2 header");
    assert_ne!(&b[b.len() - 128..b.len() - 125], b"TAG", "ID3v1 footer");
    assert!(!contains(b, b"APETAGEX"), "APE tag");
    // It starts on an MPEG frame sync.
    assert_eq!(b[0], 0xFF);
    assert_eq!(b[1] & 0xE0, 0xE0);
}

#[test]
fn the_aiff_has_no_id3_chunk() {
    let b = audio_fixture_bytes(Fixture::Aiff);
    assert_eq!(&b[..4], b"FORM");
    assert_eq!(&b[8..12], b"AIFF");
    let ids = chunk_ids(b, true);
    assert_eq!(ids, [*b"COMM", *b"SSND"]);
}

#[test]
fn the_wav_has_no_list_info_id3_or_bext_chunk() {
    let b = audio_fixture_bytes(Fixture::Wav);
    assert_eq!(&b[..4], b"RIFF");
    assert_eq!(&b[8..12], b"WAVE");
    let ids = chunk_ids(b, false);
    // Only `fmt ` and `data`: no `LIST`/`INFO`, `id3 ` or `bext`.
    assert_eq!(ids, [*b"fmt ", *b"data"]);
}

#[test]
fn the_flac_vorbis_comment_has_zero_fields_and_no_picture() {
    let b = audio_fixture_bytes(Fixture::Flac);
    assert_eq!(&b[..4], b"fLaC");
    let mut at = 4;
    let mut comments = 0;
    loop {
        let header = b[at];
        let last = header & 0x80 != 0;
        let kind = header & 0x7F;
        let len = u32::from_be_bytes([0, b[at + 1], b[at + 2], b[at + 3]]) as usize;
        let body = &b[at + 4..at + 4 + len];
        assert_ne!(kind, 6, "a PICTURE block");
        if kind == 4 {
            comments += 1;
            let vendor = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
            let count = u32::from_le_bytes(body[4 + vendor..8 + vendor].try_into().unwrap());
            assert_eq!(count, 0, "the Vorbis comment holds fields");
        }
        at += 4 + len;
        if last {
            break;
        }
    }
    assert!(comments <= 1);
}

#[test]
fn the_m4a_and_mp4_have_no_ilst_items() {
    use lofty::config::ParseOptions;
    use lofty::file::AudioFile;
    use lofty::mp4::Mp4File;
    for which in [Fixture::M4aAac, Fixture::M4aAlac, Fixture::Mp4Aac] {
        let b = audio_fixture_bytes(which);
        assert_eq!(&b[4..8], b"ftyp");
        // ffmpeg leaves an empty `ilst` atom (an 8-byte header, no items) in
        // the AAC files: allowed; an `ilst` with a body is not.
        if let Some(at) = b.windows(4).position(|w| w == b"ilst") {
            let size = u32::from_be_bytes(b[at - 4..at].try_into().unwrap());
            assert_eq!(size, 8, "{which:?}: an ilst atom with items");
        }
        let file = Mp4File::read_from(&mut std::io::Cursor::new(b), ParseOptions::new()).unwrap();
        assert!(
            file.ilst().is_none_or(lofty::tag::TagExt::is_empty),
            "{which:?}"
        );
    }
}

#[test]
fn every_fixture_is_small_and_the_set_is_under_200_kb() {
    let all = [
        Fixture::Mp3,
        Fixture::Aiff,
        Fixture::Flac,
        Fixture::Wav,
        Fixture::M4aAac,
        Fixture::M4aAlac,
        Fixture::Mp4Aac,
    ];
    // 154,344 bytes with the `.mp4` (9,422 bytes): still inside the budget.
    let total: usize = all.iter().map(|f| audio_fixture_bytes(*f).len()).sum();
    assert!(total < 200_000, "{total} bytes");
}

/// The `.mp4` is the `.m4a`'s AAC in another container (a stream copy): the
/// audio data, `mdat`'s body, is the same bytes in both.
#[test]
fn the_mp4_holds_the_m4as_audio_bytes() {
    fn mdat(bytes: &[u8]) -> &[u8] {
        let mut at = 0;
        while at + 8 <= bytes.len() {
            let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            assert!(size >= 8, "a top-level atom with a 32-bit size");
            if &bytes[at + 4..at + 8] == b"mdat" {
                return &bytes[at + 8..at + size];
            }
            at += size;
        }
        panic!("no mdat atom");
    }
    let m4a = mdat(audio_fixture_bytes(Fixture::M4aAac));
    let mp4 = mdat(audio_fixture_bytes(Fixture::Mp4Aac));
    assert!(m4a.len() > 4_000, "{}", m4a.len());
    assert_eq!(mp4, m4a);
    // And it is an MP4 by its brand, not an M4A.
    assert_eq!(&audio_fixture_bytes(Fixture::Mp4Aac)[8..12], b"isom");
    assert_eq!(&audio_fixture_bytes(Fixture::M4aAac)[8..12], b"M4A ");
}
