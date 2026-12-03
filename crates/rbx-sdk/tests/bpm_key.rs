//! BPM, grid and key on generated audio, through the public API.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use rbl_analysis::key::{detect_key_with, KeyGrid, KeyOptions, DEFAULT_RULES};
use rbx_sdk::testing::click_track;
use rbx_sdk::{analyze_samples, AnalyzeOptions, BpmGrid, KeyResult, Mode, StepOutcome, StepSet};

fn opts(steps: &str) -> AnalyzeOptions {
    AnalyzeOptions {
        steps: steps.parse::<StepSet>().unwrap(),
        ..AnalyzeOptions::default()
    }
}

fn bpm_of(samples: &[f32], rate: u32, options: &AnalyzeOptions) -> BpmGrid {
    match analyze_samples(samples, rate, options)
        .unwrap()
        .bpm
        .unwrap()
    {
        StepOutcome::Ok(g) => g,
        other => panic!("expected a grid, got {other:?}"),
    }
}

#[test]
fn click_tracks_give_their_tempo_and_a_regular_grid() {
    for want in [120.0_f64, 128.0] {
        let rate = 44_100;
        let g = bpm_of(&click_track(want, 30.0, rate), rate, &opts("bpm"));
        println!("click {want}: bpm {} conf {}", g.bpm, g.confidence);
        assert!((g.bpm - want).abs() < 0.05, "{want}: got {}", g.bpm);
        assert!(g.constant_tempo);
        assert_eq!(g.segments.len(), 1);
        let beats = g.beats.as_ref().unwrap();
        assert!(beats.len() >= 50);
        let first = usize::from(beats[0].number);
        for (i, b) in beats.iter().enumerate() {
            assert_eq!(usize::from(b.number), (i + first - 1) % 4 + 1);
        }
        let period_ms = 60_000.0 / want;
        for w in beats.windows(2) {
            let d = f64::from(w[1].time_ms) - f64::from(w[0].time_ms);
            assert!((d - period_ms).abs() < 2.0, "spacing {d} vs {period_ms}");
        }
    }
}

#[test]
fn the_sdk_adds_no_drift_over_upstream() {
    let rate = 44_100;
    let samples = click_track(124.0, 30.0, rate);
    for preset in [rbx_sdk::Preset::Rekordbox, rbx_sdk::Preset::Rbxport] {
        let o = AnalyzeOptions {
            preset,
            ..opts("bpm")
        };
        let g = bpm_of(&samples, rate, &o);
        let mut up = match preset {
            rbx_sdk::Preset::Rekordbox => rbl_analysis::AnalysisPreset::Rekordbox,
            rbx_sdk::Preset::Rbxport => rbl_analysis::AnalysisPreset::Rbxport,
        }
        .options();
        up.tempo.min_bpm = o.min_bpm;
        up.tempo.max_bpm = o.max_bpm;
        up.tempo.placement = rbl_analysis::tempo::Placement::Attack;
        let direct = rbl_analysis::analyse_grid_with(&samples, rate, up);
        assert!((g.bpm - direct.bpm).abs() < f64::EPSILON);
        assert_eq!(g.beats.unwrap().len(), direct.beats.len());
    }
}

#[test]
fn rekordbox_preset_is_one_segment_and_rbxport_follows_a_change() {
    let rate = 44_100;
    let mut samples = click_track(100.0, 30.0, rate);
    samples.extend(click_track(140.0, 30.0, rate));
    let rb = bpm_of(&samples, rate, &opts("bpm"));
    let rbx = bpm_of(
        &samples,
        rate,
        &AnalyzeOptions {
            preset: rbx_sdk::Preset::Rbxport,
            ..opts("bpm")
        },
    );
    println!(
        "rekordbox segs {}, rbxport segs {}",
        rb.segments.len(),
        rbx.segments.len()
    );
    assert_eq!(rb.segments.len(), 1);
    assert!(rb.constant_tempo);
    // Depends on upstream's segmentation heuristics: a different pair of
    // tempos can give one segment (110->150 split the rekordbox grid in two).
    assert!(rbx.segments.len() >= 2);
    assert!(!rbx.constant_tempo);
}

#[test]
fn silence_has_no_bpm_and_no_key() {
    let rate = 44_100;
    let silence = vec![0.0_f32; rate as usize * 10];
    let a = analyze_samples(&silence, rate, &opts("bpm,key")).unwrap();
    assert!(
        matches!(a.bpm, Some(StepOutcome::NotFound { .. })),
        "{:?}",
        a.bpm
    );
    assert!(
        matches!(a.key, Some(StepOutcome::NotFound { .. })),
        "{:?}",
        a.key
    );
}

/// Each note with its first four harmonics at 1/n weight, 20 s.
fn chord(freqs: &[f32], rate: u32) -> Vec<f32> {
    let partials: Vec<(f32, f32)> = freqs
        .iter()
        .flat_map(|f| (1..=4_u8).map(move |h| (f * f32::from(h), 1.0 / f32::from(h))))
        .collect();
    let gain = 0.8 / partials.iter().map(|p| p.1).sum::<f32>();
    (0..rate * 20)
        .map(|i| {
            let t = i as f32 / rate as f32;
            partials
                .iter()
                .map(|(f, w)| w * (std::f32::consts::TAU * f * t).sin())
                .sum::<f32>()
                * gain
        })
        .collect()
}

fn chord_key(freqs: &[f32]) -> KeyResult {
    let rate = 44_100;
    let samples = chord(freqs, rate);
    let StepOutcome::Ok(k) = analyze_samples(&samples, rate, &opts("key"))
        .unwrap()
        .key
        .unwrap()
    else {
        panic!("no key");
    };
    // the SDK equals upstream called directly
    let direct = detect_key_with(
        &samples,
        rate,
        KeyOptions::default(),
        DEFAULT_RULES,
        &KeyGrid::default(),
    )
    .unwrap()
    .key;
    assert_eq!(k.name, direct.name);
    assert_eq!(k.camelot, direct.camelot());
    println!("chord {freqs:?}: {} {} {:?}", k.name, k.camelot, k.mode);
    k
}

#[test]
fn a_minor_chord_reads_as_a_minor() {
    let k = chord_key(&[220.0, 261.63, 329.63]);
    assert_eq!(
        (k.name.as_str(), k.camelot.as_str(), k.mode),
        ("Am", "8A", Mode::Minor)
    );
}

#[test]
fn c_major_chord_key_is_reported() {
    // Upstream's PreferMinor rule (+0.1 on every minor score) can make a
    // clean C major chord read as A minor. The test accepts either and prints
    // what upstream says; the code is not bent.
    let k = chord_key(&[130.81, 164.81, 196.0, 261.63, 329.63, 392.0]);
    assert!(
        (k.name == "C" && k.camelot == "8B") || (k.name == "Am" && k.camelot == "8A"),
        "unexpected: {} {}",
        k.name,
        k.camelot
    );
}
