//! Generated audio and a WAV writer for tests (feature `test-support`).
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_lossless
)]

use std::f32::consts::TAU;
use std::io::{self, Write};
use std::path::Path;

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
