//! Shape lock: a hand-built outcome per variant serialises to exactly the
//! fixture and round-trips. Any change here is a deliberate fixture edit in
//! the same PR (see `docs/json-shape.md`, versioning rule).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use rbx_sdk::{
    AudioInfo, BpmGrid, ErrorInfo, ErrorKind, FileAnalysis, FileFailure, FileOutcome, GridBeat,
    KeyResult, Mode, Preset, Provenance, StepOutcome, TempoSegment, WaveformResult,
};
use serde_json::{json, Value};

fn audio() -> AudioInfo {
    AudioInfo {
        sample_rate: 44100,
        source_channels: 2,
        duration_ms: 30000,
        analyzed_ms: 30000,
        truncated: false,
    }
}

fn provenance() -> Provenance {
    Provenance {
        sdk_version: "0.1.0-alpha.1".into(),
        upstream_tag: "v1.11.0".into(),
        preset: Preset::Rekordbox,
        min_bpm: 70.0,
        max_bpm: 180.0,
        high_precision: true,
        max_analysis_secs: 1800.0,
    }
}

fn analysis() -> FileAnalysis {
    FileAnalysis {
        schema_version: 1,
        path: "a.wav".into(),
        audio: audio(),
        provenance: provenance(),
        bpm: None,
        key: None,
        waveform: None,
    }
}

fn outcomes() -> Vec<(&'static str, FileOutcome)> {
    let full = FileAnalysis {
        bpm: Some(StepOutcome::Ok(BpmGrid {
            bpm: 128.0,
            bpm_x100: 12800,
            confidence: 0.97,
            constant_tempo: true,
            first_beat_ms: 12.5,
            segments: vec![TempoSegment {
                from_ms: 0.0,
                to_ms: 30000.0,
                bpm: 128.0,
                first_beat_ms: 12.5,
            }],
            beats: Some(vec![
                GridBeat {
                    time_ms: 12,
                    number: 1,
                    bpm_x100: 12800,
                },
                GridBeat {
                    time_ms: 481,
                    number: 2,
                    bpm_x100: 12800,
                },
            ]),
        })),
        key: Some(StepOutcome::Ok(KeyResult {
            name: "Am".into(),
            tonic: 9,
            mode: Mode::Minor,
            camelot: "8A".into(),
        })),
        waveform: Some(StepOutcome::Ok(WaveformResult {
            overview: vec![[1, 2, 3], [4, 5, 6]],
            gain_percent: [100, 110, 120],
            detail_per_sec: Some(150.0),
            detail: Some(vec![[7, 8, 9]]),
        })),
        ..analysis()
    };
    let not_found = FileAnalysis {
        bpm: Some(StepOutcome::NotFound {
            reason: "no beat found".into(),
        }),
        key: Some(StepOutcome::NotFound {
            reason: "too short or no pitch content".into(),
        }),
        waveform: Some(StepOutcome::Failed {
            message: "upstream panicked".into(),
        }),
        ..analysis()
    };
    let key_only = FileAnalysis {
        key: Some(StepOutcome::Ok(KeyResult {
            name: "C".into(),
            tonic: 0,
            mode: Mode::Major,
            camelot: "8B".into(),
        })),
        ..analysis()
    };
    let no_beats = FileAnalysis {
        bpm: Some(StepOutcome::Ok(BpmGrid {
            bpm: 90.5,
            bpm_x100: 9050,
            confidence: 0.5,
            constant_tempo: false,
            first_beat_ms: 0.0,
            segments: vec![],
            beats: None,
        })),
        waveform: Some(StepOutcome::Ok(WaveformResult {
            overview: vec![],
            gain_percent: [0, 0, 0],
            detail_per_sec: None,
            detail: None,
        })),
        ..analysis()
    };
    vec![
        ("analyzed_all_ok", FileOutcome::Analyzed(full)),
        (
            "analyzed_not_found_and_failed",
            FileOutcome::Analyzed(not_found),
        ),
        ("analyzed_key_only", FileOutcome::Analyzed(key_only)),
        (
            "analyzed_no_beats_no_detail",
            FileOutcome::Analyzed(no_beats),
        ),
        (
            "failed",
            FileOutcome::Failed(FileFailure {
                schema_version: 1,
                path: "missing.wav".into(),
                error: ErrorInfo {
                    kind: ErrorKind::NotFound,
                    message: "io error: entity not found".into(),
                },
            }),
        ),
    ]
}

#[test]
fn serialises_to_the_fixture_and_round_trips() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/schema-v1.json")).expect("fixture parses");
    let mut built = serde_json::Map::new();
    for (name, outcome) in outcomes() {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: FileOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        built.insert(name.to_string(), value);
    }
    assert_eq!(Value::Object(built), fixture);
}

#[test]
fn every_error_kind_has_a_stable_name() {
    let names: Vec<Value> = [
        ErrorKind::NotFound,
        ErrorKind::Unreadable,
        ErrorKind::Unsupported,
        ErrorKind::InvalidOptions,
        ErrorKind::Internal,
    ]
    .iter()
    .map(|k| serde_json::to_value(k).unwrap())
    .collect();
    assert_eq!(
        names,
        [
            json!("not_found"),
            json!("unreadable"),
            json!("unsupported"),
            json!("invalid_options"),
            json!("internal")
        ]
    );
}
