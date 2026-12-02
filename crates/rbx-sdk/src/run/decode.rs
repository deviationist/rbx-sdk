//! One decode pass. Written fresh after `src-tauri/src/analysis.rs`
//! `analyse_file_with` in the upstream checkout: keep mono up to the head,
//! feed every stereo chunk onward, and always decode to the end of the file.
//!
//! Why to the end: `MonoStream::expected_frames()` is a container estimate
//! that a damaged or truncated file breaks, and `TempoResult::extend_to` needs
//! the real length. The tail is counted, not kept, so memory stays at the
//! head's size.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use rbl_audio::{AudioError, MonoStream};

use super::waveform::WaveformSink;
use super::{frames_to_ms, panic_message, Decoded};
use crate::error::{AnalyzeError, ErrorKind};

/// Builds the waveform sink once the stream's rate and length are known.
pub(crate) type SinkFactory = fn(u32, Option<u64>) -> WaveformSink;

/// The waveform sink and what happened to it during the pass.
pub(crate) struct SinkSlot {
    pub sink: Option<WaveformSink>,
    /// Set when a push panicked; the sink is dropped and the step fails.
    pub panicked: Option<String>,
}

/// Decodes to the end of the file: keeps mono up to `max_analysis_secs` as the
/// head and feeds every stereo chunk to the sink built by `sink`, if any.
///
/// The contract's stub took a ready `&mut WaveformSink`; the sink needs the
/// stream's rate, which is only known after opening, so a factory is passed.
pub(crate) fn decode(
    path: &Path,
    max_analysis_secs: f64,
    sink: Option<SinkFactory>,
) -> Result<(Decoded, SinkSlot), AnalyzeError> {
    decode_with(
        path,
        max_analysis_secs,
        |rate, expected| SinkSlot {
            sink: sink.map(|make| make(rate, expected)),
            panicked: None,
        },
        |slot, frames| {
            if let Some(sink) = slot.sink.as_mut() {
                if let Err(p) = catch_unwind(AssertUnwindSafe(|| sink.push(frames))) {
                    slot.panicked = Some(panic_message(&*p));
                    slot.sink = None;
                }
            }
        },
    )
}

/// The pass itself, generic over what receives the stereo frames: `open` runs
/// once with the rate and the container's frame estimate, `push` for every
/// chunk. Returns what `open` made.
///
/// A panic anywhere in the pass (symphonia on a malformed file, the sink
/// factory, a push) is caught and becomes an `unreadable` failure for this
/// file, so one bad file never ends a batch.
pub(crate) fn decode_with<S>(
    path: &Path,
    max_analysis_secs: f64,
    open: impl FnOnce(u32, Option<u64>) -> S,
    push: impl FnMut(&mut S, &[[i16; 2]]),
) -> Result<(Decoded, S), AnalyzeError> {
    catch_unwind(AssertUnwindSafe(|| {
        decode_inner(path, max_analysis_secs, open, push)
    }))
    .unwrap_or_else(|p| {
        Err(AnalyzeError::Decode {
            kind: ErrorKind::Unreadable,
            message: format!("the decoder panicked: {}", panic_message(&*p)),
        })
    })
}

fn decode_inner<S>(
    path: &Path,
    max_analysis_secs: f64,
    open: impl FnOnce(u32, Option<u64>) -> S,
    mut push: impl FnMut(&mut S, &[[i16; 2]]),
) -> Result<(Decoded, S), AnalyzeError> {
    let mut stream = MonoStream::open(path).map_err(map_audio_error)?;
    let rate = stream.sample_rate();
    let mut state = open(rate, stream.expected_frames());
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cap = (max_analysis_secs.max(0.0) * f64::from(rate)) as usize;
    let mut head: Vec<f32> = Vec::with_capacity(cap.min(1 << 24));
    let mut total: u64 = 0;
    while let Some((mono, frames)) = stream.next_frames() {
        push(&mut state, frames);
        total += mono.len() as u64;
        let room = cap.saturating_sub(head.len());
        head.extend_from_slice(&mono[..mono.len().min(room)]);
    }
    if head.is_empty() {
        return Err(AnalyzeError::Decode {
            kind: ErrorKind::Unsupported,
            message: "decoded no samples".into(),
        });
    }
    let truncated = total > head.len() as u64;
    head.shrink_to_fit();
    let decoded = Decoded {
        head,
        sample_rate: rate,
        source_channels: stream.source_channels(),
        total_frames: total,
        duration_ms: frames_to_ms(total, rate),
        truncated,
    };
    Ok((decoded, state))
}

fn map_audio_error(e: AudioError) -> AnalyzeError {
    match e {
        AudioError::Unsupported(m) => AnalyzeError::Decode {
            kind: ErrorKind::Unsupported,
            message: m,
        },
        AudioError::NoTrack => AnalyzeError::Decode {
            kind: ErrorKind::Unsupported,
            message: "no audio track in the file".into(),
        },
        AudioError::Io(e) => AnalyzeError::Io(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{click_track, write_wav_16};

    fn wav(dir: &Path, secs: f64, rate: u32, channels: u16) -> std::path::PathBuf {
        let mono = click_track(120.0, secs, rate);
        let inter: Vec<f32> = mono
            .iter()
            .flat_map(|s| std::iter::repeat_n(*s, usize::from(channels)))
            .collect();
        let p = dir.join("a.wav");
        write_wav_16(&p, rate, channels, &inter).unwrap();
        p
    }

    #[test]
    fn keeps_the_head_and_counts_the_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = wav(dir.path(), 12.0, 8000, 1);
        let (d, frames) = decode_with(&p, 5.0, |_, _| 0_u64, |n, f| *n += f.len() as u64).unwrap();
        assert_eq!(d.head.len(), 5 * 8000);
        assert!(d.truncated);
        assert_eq!(d.duration_ms, 12_000);
        assert_eq!(d.analyzed_ms(), 5_000);
        // every frame reached the consumer, head and tail
        assert_eq!(frames, 12 * 8000);
    }

    #[test]
    fn a_file_inside_the_cap_is_not_truncated() {
        let dir = tempfile::tempdir().unwrap();
        let p = wav(dir.path(), 3.0, 8000, 2);
        let (d, frames) =
            decode_with(&p, 1800.0, |_, _| 0_u64, |n, f| *n += f.len() as u64).unwrap();
        assert!(!d.truncated);
        assert_eq!(d.source_channels, 2);
        assert_eq!(d.head.len(), 3 * 8000);
        assert_eq!(frames, 3 * 8000);
        assert_eq!(d.duration_ms, d.analyzed_ms());
    }

    #[test]
    fn a_panic_in_the_pass_is_an_unreadable_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = wav(dir.path(), 2.0, 8000, 1);
        let e = decode_with(&p, 5.0, |_, _| (), |(), _| panic!("boom"))
            .err()
            .unwrap();
        assert_eq!(e.info().kind, ErrorKind::Unreadable);
        assert!(e.to_string().contains("boom"));
        let e = decode_with(&p, 5.0, |_, _| -> () { panic!("in open") }, |(), _| {})
            .err()
            .unwrap();
        assert_eq!(e.info().kind, ErrorKind::Unreadable);
    }

    #[test]
    fn maps_errors() {
        let dir = tempfile::tempdir().unwrap();
        let missing = decode(&dir.path().join("none.wav"), 10.0, None)
            .err()
            .unwrap();
        assert_eq!(missing.info().kind, ErrorKind::NotFound);
        let junk = dir.path().join("junk.wav");
        std::fs::write(&junk, b"this is not audio at all, just text").unwrap();
        let e = decode(&junk, 10.0, None).err().unwrap();
        assert_eq!(e.info().kind, ErrorKind::Unsupported);
    }
}
