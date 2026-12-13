//! Generated audio, committed untagged fixtures, a WAV writer and a whole-file
//! decode for tests (feature `test-support`). With the feature `rekordbox` it
//! also has tagged fixtures, a raw ID3 builder, fixture libraries and
//! generated images.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_lossless
)]

use std::f32::consts::TAU;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::error::AnalyzeError;
use crate::run::decode::decode_with;

#[cfg(feature = "rekordbox")]
pub mod id3_raw;
#[cfg(feature = "rekordbox")]
mod images;
#[cfg(feature = "rekordbox")]
mod library;
#[cfg(feature = "rekordbox")]
mod tagged;
#[cfg(feature = "rekordbox")]
mod usb;

#[cfg(feature = "rekordbox")]
pub use images::{jpeg_image, png_image};
#[cfg(feature = "rekordbox")]
pub use library::{
    fixture_library, fixture_sql, ids, installed_options_json, CueSpec, LibrarySpec, TrackSpec,
    FIXTURE_PASSPHRASE,
};
#[cfg(feature = "rekordbox")]
pub use tagged::{tag_with_lofty, tiny_jpeg, tiny_png};
#[cfg(feature = "write")]
pub use usb::with_before_read_back;
#[cfg(feature = "rekordbox")]
pub use usb::{usb_export_inputs, with_free_space, with_volume_file_system, UsbExportInputs};

/// Runs `f` with the SDK's process check (the write checks' second tier)
/// answering `apps` on this thread, instead of reading the process list:
/// [`apps_running`](crate::apps_running), `write_checks`, `check_library`
/// and the write calls all see `apps` (`&[]`: nothing running). So a test
/// names the programs it wants, and a machine where rekordbox, its agent or
/// rbxport really runs gives the same answers. The thread's own check comes
/// back when `f` returns or panics. Nothing else changes: the listing of
/// the database's sidecar files, read-only mode and the override are as
/// they are. For tests only.
#[cfg(feature = "rekordbox")]
pub fn with_apps_running<T>(apps: &[crate::RunningApp], f: impl FnOnce() -> T) -> T {
    use crate::library::apps_stand_in as stand_in;
    /// Puts back the stand-in that was there, on return or unwind.
    struct Restore(Option<Vec<crate::RunningApp>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            stand_in::replace(self.0.take());
        }
    }
    let _restore = Restore(stand_in::replace(Some(apps.to_vec())));
    f()
}

/// The committed audio fixtures: one second of a 440 Hz sine, mono, 44.1 kHz,
/// **no tags** (`tests/fixtures/audio/README.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fixture {
    Mp3,
    Aiff,
    Flac,
    Wav,
    /// AAC in an M4A container.
    M4aAac,
    /// ALAC in an M4A container.
    M4aAlac,
    /// AAC in an MP4 container, for a file named `.mp4`: the same AAC packets
    /// as [`Fixture::M4aAac`] (a stream copy of it).
    Mp4Aac,
}

impl Fixture {
    fn bytes(self) -> &'static [u8] {
        match self {
            Self::Mp3 => include_bytes!("../tests/fixtures/audio/tone.mp3"),
            Self::Aiff => include_bytes!("../tests/fixtures/audio/tone.aiff"),
            Self::Flac => include_bytes!("../tests/fixtures/audio/tone.flac"),
            Self::Wav => include_bytes!("../tests/fixtures/audio/tone.wav"),
            Self::M4aAac => include_bytes!("../tests/fixtures/audio/tone-aac.m4a"),
            Self::M4aAlac => include_bytes!("../tests/fixtures/audio/tone-alac.m4a"),
            Self::Mp4Aac => include_bytes!("../tests/fixtures/audio/tone-aac.mp4"),
        }
    }
}

/// The fixture's bytes.
#[must_use]
pub fn audio_fixture_bytes(which: Fixture) -> &'static [u8] {
    which.bytes()
}

/// Writes the fixture's committed bytes to `dir/name` and returns the path.
/// The bytes are embedded, so a crate that depends on the SDK by git can use
/// them.
pub fn audio_fixture(dir: &Path, which: Fixture, name: &str) -> io::Result<PathBuf> {
    let path = dir.join(name);
    std::fs::write(&path, which.bytes())?;
    Ok(path)
}

/// A whole file, decoded as the analysis decodes it.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedMono {
    /// Hz, the file's own.
    pub sample_rate: u32,
    /// Channels in the file (the samples are their mono mix).
    pub source_channels: u16,
    /// Every mono sample of the file, at `sample_rate`.
    pub samples: Vec<f32>,
}

/// Decodes all of `path` to mono, through the one decode pass
/// `analyze_file` uses (so with no cap on the length). It only reads the
/// file. For tests that compare what two files decode to.
pub fn decode_mono(path: &Path) -> Result<DecodedMono, AnalyzeError> {
    let (decoded, ()) = decode_with(path, f64::INFINITY, |_, _| (), |(), _| {})?;
    Ok(DecodedMono {
        sample_rate: decoded.sample_rate,
        source_channels: decoded.source_channels,
        samples: decoded.head,
    })
}

/// A mono click track: a short decaying 60 Hz thump on every beat, silence
/// between. `bpm` beats per minute, `secs` long, at `rate` Hz.
#[must_use]
pub fn click_track(bpm: f64, secs: f64, rate: u32) -> Vec<f32> {
    let total = (secs * f64::from(rate)).round() as usize;
    let mut out = vec![0.0_f32; total];
    let period = 60.0 / bpm;
    let thump = (0.08 * f64::from(rate)) as usize;
    let mut beat = 0_u32;
    loop {
        let start = (f64::from(beat) * period * f64::from(rate)).round() as usize;
        if start >= total {
            break;
        }
        for i in 0..thump.min(total - start) {
            let t = i as f32 / rate as f32;
            let env = (-t * 45.0).exp();
            out[start + i] += 0.9 * env * (TAU * 60.0 * t).sin();
        }
        beat += 1;
    }
    out
}

/// A mono chord: the sum of sines at `freqs` (Hz), scaled to stay below 1.
#[must_use]
pub fn tone(freqs: &[f32], secs: f64, rate: u32) -> Vec<f32> {
    let total = (secs * f64::from(rate)).round() as usize;
    let gain = 0.8 / freqs.len().max(1) as f32;
    (0..total)
        .map(|i| {
            let t = i as f32 / rate as f32;
            freqs.iter().map(|f| (TAU * f * t).sin()).sum::<f32>() * gain
        })
        .collect()
}

/// Writes interleaved samples as a 16-bit PCM WAV. Samples are clamped to
/// -1..=1 and scaled by 32768.
///
/// After `rbl-audio` `src/lib.rs` tests, `write_wav`.
pub fn write_wav_16(path: &Path, rate: u32, channels: u16, interleaved: &[f32]) -> io::Result<()> {
    let data_len = u32::try_from(interleaved.len() * 2)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "too much audio for a WAV"))?;
    let block_align = channels * 2;
    let mut buf = Vec::with_capacity(44 + interleaved.len() * 2);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_len).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt ");
    buf.extend_from_slice(&16_u32.to_le_bytes());
    buf.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&rate.to_le_bytes());
    buf.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&16_u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    for s in interleaved {
        let v = (s.clamp(-1.0, 1.0) * 32768.0).clamp(-32768.0, 32767.0) as i16;
        buf.extend_from_slice(&v.to_le_bytes());
    }
    let mut file = std::fs::File::create(path)?;
    file.write_all(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_track_has_a_thump_per_beat() {
        let x = click_track(120.0, 4.0, 8000);
        assert_eq!(x.len(), 32000);
        // beats at 0, 0.5 s, 1.0 s ...
        assert!(x[40..200].iter().any(|v| v.abs() > 0.1));
        assert!(x[4000 + 40..4000 + 200].iter().any(|v| v.abs() > 0.1));
        assert!(x[2000..3000].iter().all(|v| v.abs() < 1e-3));
    }

    #[test]
    fn tone_stays_in_range() {
        let x = tone(&[220.0, 277.18, 329.63], 0.5, 8000);
        assert_eq!(x.len(), 4000);
        assert!(x.iter().all(|v| v.abs() <= 0.8));
    }

    #[test]
    fn decode_mono_gives_every_sample_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        // Three seconds of stereo at 8 kHz: the whole file comes back, as mono.
        let mono = click_track(120.0, 3.0, 8000);
        let stereo: Vec<f32> = mono.iter().flat_map(|s| [*s, *s]).collect();
        let wav = dir.path().join("a.wav");
        write_wav_16(&wav, 8000, 2, &stereo).unwrap();
        let decoded = decode_mono(&wav).unwrap();
        assert_eq!(decoded.sample_rate, 8000);
        assert_eq!(decoded.source_channels, 2);
        assert_eq!(decoded.samples.len(), 3 * 8000);
        // 16-bit PCM in, the same values out (to the 16-bit step).
        for (got, want) in decoded.samples.iter().zip(&mono) {
            assert!((got - want).abs() < 1.0 / 16_384.0, "{got} {want}");
        }
        // The same file decodes to the same samples.
        assert_eq!(decode_mono(&wav).unwrap(), decoded);
        // A missing file and a file that is not audio fail as analysis does.
        let missing = decode_mono(&dir.path().join("none.wav")).unwrap_err();
        assert_eq!(missing.info().kind, crate::ErrorKind::NotFound);
        let junk = dir.path().join("junk.wav");
        std::fs::write(&junk, b"this is not audio at all, just text").unwrap();
        let unsupported = decode_mono(&junk).unwrap_err();
        assert_eq!(unsupported.info().kind, crate::ErrorKind::Unsupported);
    }

    #[test]
    fn the_mp4_fixture_decodes_to_the_m4a_fixtures_samples() {
        let dir = tempfile::tempdir().unwrap();
        let m4a = audio_fixture(dir.path(), Fixture::M4aAac, "tone.m4a").unwrap();
        let mp4 = audio_fixture(dir.path(), Fixture::Mp4Aac, "tone.mp4").unwrap();
        let from_m4a = decode_mono(&m4a).unwrap();
        let from_mp4 = decode_mono(&mp4).unwrap();
        assert_eq!(from_mp4.sample_rate, 44_100);
        assert_eq!(from_mp4.source_channels, 1);
        // About a second of audio.
        assert!(
            from_mp4.samples.len() > 40_000,
            "{}",
            from_mp4.samples.len()
        );
        // The same AAC packets in another container: the same samples.
        assert_eq!(from_mp4, from_m4a);
    }

    #[test]
    fn wav_has_a_valid_header() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.wav");
        write_wav_16(&p, 8000, 2, &[0.0, 1.0, -1.0, 0.5]).unwrap();
        let b = std::fs::read(&p).unwrap();
        assert_eq!(&b[0..4], b"RIFF");
        assert_eq!(&b[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(b[40..44].try_into().unwrap()), 8);
        assert_eq!(b.len(), 44 + 8);
        assert_eq!(i16::from_le_bytes(b[46..48].try_into().unwrap()), 32767);
        assert_eq!(i16::from_le_bytes(b[48..50].try_into().unwrap()), -32768);
    }
}
