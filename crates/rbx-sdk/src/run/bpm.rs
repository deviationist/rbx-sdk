//! BPM and beat grid: upstream's `analyse_grid_with` on the head, extended to
//! the real length, converted to the model.

use std::panic::{catch_unwind, AssertUnwindSafe};

use rbl_analysis::tempo::{Placement, TempoResult};
use rbl_analysis::{AnalysisOptions, AnalysisPreset};

use super::panic_message;
use crate::model::{BpmGrid, GridBeat, StepOutcome, TempoSegment};
use crate::options::{AnalyzeOptions, Preset};

/// The preset, then min/max BPM and placement, as upstream's
/// `AnalysisSettings::options` does.
pub(crate) fn upstream_options(options: &AnalyzeOptions) -> AnalysisOptions {
    let preset = match options.preset {
        Preset::Rekordbox => AnalysisPreset::Rekordbox,
        Preset::Rbxport => AnalysisPreset::Rbxport,
    };
    let mut up = preset.options();
    up.tempo.min_bpm = options.min_bpm;
    up.tempo.max_bpm = options.max_bpm;
    up.tempo.placement = if options.high_precision {
        Placement::Attack
    } else {
        Placement::Envelope
    };
    up
}

/// Detection on the head, `extend_to(extend_to_secs)` when given (the file is
/// longer than the head; the exact length, frames over rate), conversion. A panic upstream is a `Failed` step.
pub(crate) fn bpm(
    head: &[f32],
    sample_rate: u32,
    extend_to_secs: Option<f64>,
    options: &AnalyzeOptions,
) -> StepOutcome<BpmGrid> {
    let up = upstream_options(options);
    let run = catch_unwind(AssertUnwindSafe(|| {
        let mut tempo = rbl_analysis::analyse_grid_with(head, sample_rate, up);
        if let Some(end) = extend_to_secs {
            tempo.extend_to(end);
        }
        tempo
    }));
    match run {
        Ok(tempo) => convert(&tempo, options.include_beats),
        Err(p) => StepOutcome::Failed {
            message: panic_message(&*p),
        },
    }
}

/// Upstream's tempo result as the model. No segments or a tempo not above
/// zero is `NotFound`; so is any non-finite number, which JSON cannot carry
/// (confidence alone is clamped to 0..=1, with NaN as 0).
pub(crate) fn convert(tempo: &TempoResult, include_beats: bool) -> StepOutcome<BpmGrid> {
    if tempo.segments.is_empty() || tempo.bpm.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
    {
        return StepOutcome::NotFound {
            reason: "no beat found".into(),
        };
    }
    let segments: Vec<TempoSegment> = tempo
        .segments
        .iter()
        .map(|s| TempoSegment {
            from_ms: s.from_secs * 1000.0,
            to_ms: s.to_secs * 1000.0,
            bpm: s.bpm(),
            first_beat_ms: s.start_secs() * 1000.0,
        })
        .collect();
    let first_beat_ms = tempo.first_beat_secs * 1000.0;
    let finite = tempo.bpm.is_finite()
        && first_beat_ms.is_finite()
        && segments.iter().all(|s| {
            s.from_ms.is_finite()
                && s.to_ms.is_finite()
                && s.bpm.is_finite()
                && s.first_beat_ms.is_finite()
        });
    if !finite {
        return StepOutcome::NotFound {
            reason: "no beat found (non-finite values)".into(),
        };
    }
    let confidence = if tempo.confidence.is_finite() {
        tempo.confidence.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let beats = include_beats.then(|| {
        tempo
            .beats
            .iter()
            .map(|b| GridBeat {
                time_ms: b.time_ms,
                number: u8::try_from(b.beat_number).unwrap_or(1),
                bpm_x100: b.tempo_x100,
            })
            .collect()
    });
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let bpm_x100 = (tempo.bpm * 100.0).round().min(f64::from(u32::MAX)) as u32;
    StepOutcome::Ok(BpmGrid {
        bpm: tempo.bpm,
        bpm_x100,
        confidence,
        constant_tempo: segments.len() == 1,
        first_beat_ms,
        segments,
        beats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbl_analysis::tempo::{Beat, Segment};

    fn seg() -> Segment {
        Segment {
            from_secs: 0.0,
            to_secs: 10.0,
            period_secs: 0.5,
            phase_secs: 0.1,
        }
    }

    fn tempo(bpm: f64, confidence: f64) -> TempoResult {
        TempoResult {
            bpm,
            confidence,
            first_beat_secs: 0.1,
            segments: vec![seg()],
            beats: vec![Beat {
                beat_number: 1,
                tempo_x100: 12000,
                time_ms: 100,
            }],
        }
    }

    #[test]
    fn converts_and_rounds_only_bpm_x100() {
        let StepOutcome::Ok(g) = convert(&tempo(127.996, 0.5), true) else {
            panic!("expected Ok");
        };
        assert_eq!(g.bpm_x100, 12800);
        assert!((g.bpm - 127.996).abs() < 1e-12);
        assert!(g.constant_tempo);
        assert_eq!(g.beats.unwrap().len(), 1);
        assert!(matches!(
            convert(&tempo(120.0, 0.5), false),
            StepOutcome::Ok(BpmGrid { beats: None, .. })
        ));
    }

    #[test]
    fn empty_or_non_positive_is_not_found() {
        assert!(matches!(
            convert(&TempoResult::empty(), true),
            StepOutcome::NotFound { .. }
        ));
        assert!(matches!(
            convert(&tempo(0.0, 0.5), true),
            StepOutcome::NotFound { .. }
        ));
    }

    #[test]
    fn non_finite_values_never_reach_the_json() {
        for t in [
            tempo(f64::NAN, 0.5),
            tempo(f64::INFINITY, 0.5),
            TempoResult {
                first_beat_secs: f64::NAN,
                ..tempo(120.0, 0.5)
            },
            TempoResult {
                segments: vec![Segment {
                    to_secs: f64::INFINITY,
                    ..seg()
                }],
                ..tempo(120.0, 0.5)
            },
        ] {
            let out = convert(&t, true);
            assert!(matches!(out, StepOutcome::NotFound { .. }), "{out:?}");
            let json = serde_json::to_string(&out).unwrap();
            let back: StepOutcome<BpmGrid> = serde_json::from_str(&json).unwrap();
            assert_eq!(back, out);
        }
        // confidence is clamped, not dropped
        for (c, want) in [
            (f64::NAN, 0.0),
            (f64::INFINITY, 0.0),
            (7.0, 1.0),
            (-1.0, 0.0),
        ] {
            let StepOutcome::Ok(g) = convert(&tempo(120.0, c), true) else {
                panic!("expected Ok");
            };
            assert!((g.confidence - want).abs() < f64::EPSILON, "{c}");
            let json = serde_json::to_string(&g).unwrap();
            assert_eq!(serde_json::from_str::<BpmGrid>(&json).unwrap(), g);
        }
    }

    #[test]
    fn maps_the_options() {
        let mut o = AnalyzeOptions {
            min_bpm: 80.0,
            max_bpm: 160.0,
            high_precision: false,
            ..AnalyzeOptions::default()
        };
        let up = upstream_options(&o);
        assert!(!up.tempo.follow_changes);
        assert!((up.tempo.min_bpm - 80.0).abs() < f64::EPSILON);
        assert!((up.tempo.max_bpm - 160.0).abs() < f64::EPSILON);
        assert_eq!(up.tempo.placement, Placement::Envelope);
        o.preset = Preset::Rbxport;
        o.high_precision = true;
        let up = upstream_options(&o);
        assert!(up.tempo.follow_changes);
        assert_eq!(up.tempo.placement, Placement::Attack);
    }
}
