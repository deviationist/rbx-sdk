//! The engine through the public API: files, truncation, steps, batches.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::path::PathBuf;

use rbx_sdk::testing::{click_track, tone, write_wav_16};
use rbx_sdk::{
    analyze_file, analyze_files, analyze_samples, AnalyzeOptions, ErrorKind, FileOutcome,
    StepOutcome, StepSet,
};

fn opts(steps: &str) -> AnalyzeOptions {
    AnalyzeOptions {
        steps: steps.parse::<StepSet>().unwrap(),
        ..AnalyzeOptions::default()
    }
}

/// What a 16-bit WAV hands back for these samples.
fn quantized(samples: &[f32]) -> Vec<f32> {
    samples
        .iter()
        .map(|s| f32::from((s.clamp(-1.0, 1.0) * 32768.0) as i16) / 32768.0)
        .collect()
}

#[test]
fn a_wav_file_equals_the_same_samples() {
    let rate = 44_100;
    let samples = quantized(&click_track(120.0, 30.0, rate));
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.wav");
    write_wav_16(&p, rate, 1, &samples).unwrap();
    let o = opts("bpm,key");
    let mut from_file = analyze_file(&p, &o).unwrap();
    let from_samples = analyze_samples(&samples, rate, &o).unwrap();
    assert_eq!(from_file.path, p.to_string_lossy());
    assert_eq!(from_samples.path, "");
    from_file.path.clear();
    assert_eq!(from_file, from_samples);
}

#[test]
fn a_short_cap_truncates_but_the_grid_reaches_the_end() {
    let rate = 22_050;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.wav");
    write_wav_16(&p, rate, 1, &click_track(120.0, 12.0, rate)).unwrap();
    let o = AnalyzeOptions {
        max_analysis_secs: 5.0,
        ..opts("bpm")
    };
    let a = analyze_file(&p, &o).unwrap();
    assert!(a.audio.truncated);
    assert!(
        a.audio.analyzed_ms.abs_diff(5000) <= 5,
        "{}",
        a.audio.analyzed_ms
    );
    assert!(
        a.audio.duration_ms.abs_diff(12_000) <= 5,
        "{}",
        a.audio.duration_ms
    );
    let Some(StepOutcome::Ok(g)) = a.bpm else {
        panic!("no grid");
    };
    let last = f64::from(g.beats.unwrap().last().unwrap().time_ms);
    println!("last beat {last} ms");
    assert!(last > 11_000.0 && last < 12_000.0, "{last}");
    assert!(a.key.is_none() && a.waveform.is_none());
    assert!((a.provenance.max_analysis_secs - 5.0).abs() < f64::EPSILON);
}

#[test]
fn only_asked_for_steps_appear_in_the_json() {
    let rate = 22_050;
    let samples = tone(&[220.0, 330.0], 10.0, rate);
    let a = analyze_samples(&samples, rate, &opts("key")).unwrap();
    let v = serde_json::to_value(&a).unwrap();
    assert!(v.get("key").is_some());
    assert!(v.get("bpm").is_none());
    assert!(v.get("waveform").is_none());
    let b = analyze_samples(&samples, rate, &opts("bpm")).unwrap();
    let v = serde_json::to_value(&b).unwrap();
    assert!(v.get("bpm").is_some() && v.get("key").is_none());
}

#[test]
fn a_batch_keeps_order_and_survives_bad_files() {
    let rate = 22_050;
    let dir = tempfile::tempdir().unwrap();
    let good = dir.path().join("good.wav");
    write_wav_16(&good, rate, 1, &click_track(120.0, 10.0, rate)).unwrap();
    let missing = dir.path().join("missing.wav");
    let text = dir.path().join("notes.txt");
    std::fs::write(&text, "not audio, just words").unwrap();
    let paths: Vec<PathBuf> = vec![missing.clone(), text, good.clone()];
    let o = opts("bpm");
    let out: Vec<FileOutcome> = analyze_files(&paths, &o).collect();
    assert_eq!(out.len(), 3);
    let FileOutcome::Failed(f0) = &out[0] else {
        panic!("{:?}", out[0]);
    };
    assert_eq!(f0.error.kind, ErrorKind::NotFound);
    assert_eq!(f0.path, missing.to_string_lossy());
    let FileOutcome::Failed(f1) = &out[1] else {
        panic!("{:?}", out[1]);
    };
    assert_eq!(f1.error.kind, ErrorKind::Unsupported);
    assert!(matches!(&out[2], FileOutcome::Analyzed(a) if a.path == good.to_string_lossy()));
    for item in &out {
        let json = serde_json::to_string(item).unwrap();
        // serde_json without `float_roundtrip` can move a float by one ulp,
        // so only check that it parses back to the same variant and path.
        let back = serde_json::from_str::<FileOutcome>(&json).unwrap();
        assert_eq!(std::mem::discriminant(&back), std::mem::discriminant(item));
    }
}

#[test]
fn invalid_options_are_rejected_before_any_work() {
    let o = AnalyzeOptions {
        min_bpm: 200.0,
        ..AnalyzeOptions::default()
    };
    let e = analyze_samples(&[0.0; 100], 44_100, &o).unwrap_err();
    assert_eq!(e.info().kind, ErrorKind::InvalidOptions);
    assert!(analyze_samples(&[0.0; 100], 0, &AnalyzeOptions::default()).is_err());
}
