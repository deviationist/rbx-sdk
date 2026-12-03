//! Every committed audio format decodes, and formats that hold the same audio
//! decode to the same samples. The fixtures are one second of a sine: too
//! short for a beat or a key, so no timing, SNR or waveform assertions. Timing
//! on real audio is covered by the golden sets.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::PathBuf;

use rbx_sdk::testing::{audio_fixture, decode_mono, Fixture};
use rbx_sdk::{analyze_file, AnalyzeOptions, StepOutcome, StepSet};

const ALL: [(Fixture, &str); 7] = [
    (Fixture::Mp3, "a.mp3"),
    (Fixture::Aiff, "a.aiff"),
    (Fixture::Flac, "a.flac"),
    (Fixture::Wav, "a.wav"),
    (Fixture::M4aAac, "aac.m4a"),
    (Fixture::M4aAlac, "alac.m4a"),
    (Fixture::Mp4Aac, "aac.mp4"),
];

fn put(dir: &tempfile::TempDir, which: Fixture, name: &str) -> PathBuf {
    audio_fixture(dir.path(), which, name).unwrap()
}

fn failed<T>(step: Option<&StepOutcome<T>>) -> bool {
    matches!(step, Some(StepOutcome::Failed { .. }))
}

#[test]
fn every_format_analyzes_without_a_failed_step() {
    let dir = tempfile::tempdir().unwrap();
    let options = AnalyzeOptions {
        steps: "bpm,key,waveform".parse::<StepSet>().unwrap(),
        ..AnalyzeOptions::default()
    };
    for (which, name) in ALL {
        let path = put(&dir, which, name);
        let a = analyze_file(&path, &options).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!failed(a.bpm.as_ref()), "{name}: bpm failed");
        assert!(!failed(a.key.as_ref()), "{name}: key failed");
        assert!(!failed(a.waveform.as_ref()), "{name}: waveform failed");
        assert!(
            a.bpm.is_some() && a.key.is_some() && a.waveform.is_some(),
            "{name}"
        );
        assert_eq!(a.audio.sample_rate, 44_100, "{name}");
        assert_eq!(a.audio.source_channels, 1, "{name}");
        // Lossy codecs move the length by whole frames, so only a bound.
        assert!(
            a.audio.duration_ms > 0 && a.audio.duration_ms <= 1_100,
            "{name}: {} ms",
            a.audio.duration_ms
        );
    }
}

#[test]
fn formats_holding_the_same_audio_decode_to_the_same_samples() {
    let dir = tempfile::tempdir().unwrap();
    let decode = |which, name| decode_mono(&put(&dir, which, name)).unwrap();

    let (alac, flac) = (
        decode(Fixture::M4aAlac, "alac.m4a"),
        decode(Fixture::Flac, "a.flac"),
    );
    assert!(flac.samples.len() > 1_000);
    assert_eq!(alac, flac, "ALAC and FLAC hold the same 16-bit PCM");

    let (aiff, wav) = (
        decode(Fixture::Aiff, "a.aiff"),
        decode(Fixture::Wav, "a.wav"),
    );
    assert!(wav.samples.len() > 1_000);
    assert_eq!(aiff, wav, "AIFF and WAV hold the same 8-bit values");

    let (mp4, m4a) = (
        decode(Fixture::Mp4Aac, "aac.mp4"),
        decode(Fixture::M4aAac, "aac.m4a"),
    );
    assert!(m4a.samples.len() > 1_000);
    assert_eq!(mp4, m4a, ".mp4 is a stream copy of the .m4a");
}
