//! Regression tolerances: one baseline outcome against one candidate outcome.
//! "More than" means strictly more. See `docs/golden.md` for the table.

use rbx_sdk::{BpmGrid, FileAnalysis, FileOutcome, GridBeat, StepOutcome, WaveformResult};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diff {
    pub field: String,
    pub detail: String,
}

const BPM_TOL: f64 = 0.005;
const BPM_X100_TOL: u32 = 1;
const CONFIDENCE_TOL: f64 = 0.02;
const MS_TOL: f64 = 2.0;
const DURATION_TOL_MS: u64 = 1;
const BEAT_COUNT_TOL: usize = 1;
const BEAT_WINDOW_MS: u32 = 1;
/// Fewer than 99.5 % matched beats is a change (per mille, to stay in integers).
const BEAT_MATCH_PER_MILLE: usize = 995;
const WAVE_ANY_TOL: u8 = 4;
const WAVE_MANY_TOL: u8 = 1;
const GAIN_TOL: u16 = 1;

fn push(out: &mut Vec<Diff>, field: &'static str, detail: String) {
    out.push(Diff {
        field: field.to_string(),
        detail,
    });
}

fn far(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() > tol
}

/// Every field of `cand` that is outside tolerance of `base`. Empty = clean.
pub fn compare(base: &FileOutcome, cand: &FileOutcome) -> Vec<Diff> {
    let mut out = Vec::new();
    match (base, cand) {
        (FileOutcome::Analyzed(b), FileOutcome::Analyzed(c)) => analysis(b, c, &mut out),
        (FileOutcome::Failed(_), FileOutcome::Failed(_)) => {}
        _ => push(
            &mut out,
            "file.status",
            format!("{} -> {}", file_status(base), file_status(cand)),
        ),
    }
    out
}

fn file_status(o: &FileOutcome) -> &'static str {
    match o {
        FileOutcome::Analyzed(_) => "analyzed",
        FileOutcome::Failed(_) => "failed",
    }
}

fn step_status<T>(s: Option<&StepOutcome<T>>) -> &'static str {
    match s {
        None => "absent",
        Some(StepOutcome::Ok(_)) => "ok",
        Some(StepOutcome::NotFound { .. }) => "not_found",
        Some(StepOutcome::Failed { .. }) => "failed",
    }
}

/// Records a status difference; true when both are `Ok` and can be compared.
fn status_check<'a, T>(
    field: &'static str,
    b: Option<&'a StepOutcome<T>>,
    c: Option<&'a StepOutcome<T>>,
    out: &mut Vec<Diff>,
) -> Option<(&'a T, &'a T)> {
    let (sb, sc) = (step_status(b), step_status(c));
    if sb != sc {
        push(out, field, format!("{sb} -> {sc}"));
        return None;
    }
    match (b, c) {
        (Some(StepOutcome::Ok(x)), Some(StepOutcome::Ok(y))) => Some((x, y)),
        _ => None,
    }
}

fn analysis(b: &FileAnalysis, c: &FileAnalysis, out: &mut Vec<Diff>) {
    let (ba, ca) = (&b.audio, &c.audio);
    if ba.sample_rate != ca.sample_rate {
        push(
            out,
            "audio.sample_rate",
            format!("{} -> {}", ba.sample_rate, ca.sample_rate),
        );
    }
    if ba.source_channels != ca.source_channels {
        push(
            out,
            "audio.source_channels",
            format!("{} -> {}", ba.source_channels, ca.source_channels),
        );
    }
    if ba.truncated != ca.truncated {
        push(
            out,
            "audio.truncated",
            format!("{} -> {}", ba.truncated, ca.truncated),
        );
    }
    if ba.duration_ms.abs_diff(ca.duration_ms) > DURATION_TOL_MS {
        push(
            out,
            "audio.duration_ms",
            format!("{} -> {}", ba.duration_ms, ca.duration_ms),
        );
    }
    if ba.analyzed_ms.abs_diff(ca.analyzed_ms) > DURATION_TOL_MS {
        push(
            out,
            "audio.analyzed_ms",
            format!("{} -> {}", ba.analyzed_ms, ca.analyzed_ms),
        );
    }
    if let Some((x, y)) = status_check("bpm.status", b.bpm.as_ref(), c.bpm.as_ref(), out) {
        bpm(x, y, out);
    }
    if let Some((x, y)) = status_check("key.status", b.key.as_ref(), c.key.as_ref(), out) {
        if x.name != y.name {
            push(out, "key.name", format!("{} -> {}", x.name, y.name));
        }
    }
    if let Some((x, y)) = status_check(
        "waveform.status",
        b.waveform.as_ref(),
        c.waveform.as_ref(),
        out,
    ) {
        waveform(x, y, out);
    }
}

fn bpm(b: &BpmGrid, c: &BpmGrid, out: &mut Vec<Diff>) {
    if far(b.bpm, c.bpm, BPM_TOL) {
        push(out, "bpm.bpm", format!("{} -> {}", b.bpm, c.bpm));
    }
    if b.bpm_x100.abs_diff(c.bpm_x100) > BPM_X100_TOL {
        push(
            out,
            "bpm.bpm_x100",
            format!("{} -> {}", b.bpm_x100, c.bpm_x100),
        );
    }
    if far(b.confidence, c.confidence, CONFIDENCE_TOL) {
        push(
            out,
            "bpm.confidence",
            format!("{} -> {}", b.confidence, c.confidence),
        );
    }
    if b.constant_tempo != c.constant_tempo {
        push(
            out,
            "bpm.constant_tempo",
            format!("{} -> {}", b.constant_tempo, c.constant_tempo),
        );
    }
    if far(b.first_beat_ms, c.first_beat_ms, MS_TOL) {
        push(
            out,
            "bpm.first_beat_ms",
            format!("{} -> {}", b.first_beat_ms, c.first_beat_ms),
        );
    }
    if b.segments.len() == c.segments.len() {
        let mut from = false;
        let mut to = false;
        let mut first = false;
        for (x, y) in b.segments.iter().zip(&c.segments) {
            from |= far(x.from_ms, y.from_ms, MS_TOL);
            to |= far(x.to_ms, y.to_ms, MS_TOL);
            first |= far(x.first_beat_ms, y.first_beat_ms, MS_TOL);
        }
        for (hit, field) in [
            (from, "bpm.segment.from_ms"),
            (to, "bpm.segment.to_ms"),
            (first, "bpm.segment.first_beat_ms"),
        ] {
            if hit {
                push(out, field, "a segment moved".into());
            }
        }
    } else {
        push(
            out,
            "bpm.segment_count",
            format!("{} -> {}", b.segments.len(), c.segments.len()),
        );
    }
    match (&b.beats, &c.beats) {
        (Some(x), Some(y)) => beats(x, y, out),
        (None, None) => {}
        (x, y) => push(
            out,
            "bpm.beats.present",
            format!("{} -> {}", x.is_some(), y.is_some()),
        ),
    }
}

fn beats(b: &[GridBeat], c: &[GridBeat], out: &mut Vec<Diff>) {
    if b.len().abs_diff(c.len()) > BEAT_COUNT_TOL {
        push(
            out,
            "bpm.beats.count",
            format!("{} -> {}", b.len(), c.len()),
        );
    }
    let mut sorted: Vec<&GridBeat> = c.iter().collect();
    sorted.sort_by_key(|g| g.time_ms);
    let matched = b
        .iter()
        .filter(|x| {
            let lo = sorted.partition_point(|g| g.time_ms + BEAT_WINDOW_MS < x.time_ms);
            sorted[lo..]
                .iter()
                .take_while(|g| g.time_ms <= x.time_ms + BEAT_WINDOW_MS)
                .any(|g| g.number == x.number)
        })
        .count();
    if matched * 1000 < b.len() * BEAT_MATCH_PER_MILLE {
        push(
            out,
            "bpm.beats.match",
            format!("{matched} of {} baseline beats matched", b.len()),
        );
    }
}

fn waveform(b: &WaveformResult, c: &WaveformResult, out: &mut Vec<Diff>) {
    if b.overview.len() == c.overview.len() {
        let total = b.overview.len() * 3;
        let (mut big, mut moved) = (false, 0usize);
        for (x, y) in b.overview.iter().zip(&c.overview) {
            for band in 0..3 {
                let d = x[band].abs_diff(y[band]);
                big |= d > WAVE_ANY_TOL;
                moved += usize::from(d > WAVE_MANY_TOL);
            }
        }
        if big || moved * 100 > total {
            push(
                out,
                "waveform.overview",
                format!(
                    "{moved} of {total} values moved by more than 1, largest move over 4: {big}"
                ),
            );
        }
    } else {
        push(
            out,
            "waveform.overview",
            format!("{} -> {} columns", b.overview.len(), c.overview.len()),
        );
    }
    if b.gain_percent
        .iter()
        .zip(&c.gain_percent)
        .any(|(x, y)| x.abs_diff(*y) > GAIN_TOL)
    {
        push(
            out,
            "waveform.gain_percent",
            format!("{:?} -> {:?}", b.gain_percent, c.gain_percent),
        );
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::assert_is_empty
)]
mod tests {
    use super::*;
    use rbx_sdk::{
        AudioInfo, ErrorInfo, ErrorKind, FileFailure, KeyResult, Mode, Preset, Provenance,
        TempoSegment,
    };

    fn beats_grid(n: u32) -> Vec<GridBeat> {
        (0..n)
            .map(|i| GridBeat {
                time_ms: 500 * i,
                number: u8::try_from(i % 4).unwrap() + 1,
                bpm_x100: 12000,
            })
            .collect()
    }

    fn base() -> FileAnalysis {
        FileAnalysis {
            schema_version: 1,
            path: "a.wav".into(),
            audio: AudioInfo {
                sample_rate: 44100,
                source_channels: 2,
                duration_ms: 30000,
                analyzed_ms: 30000,
                truncated: false,
            },
            provenance: Provenance {
                sdk_version: "x".into(),
                upstream_tag: "v1".into(),
                preset: Preset::Rekordbox,
                min_bpm: 70.0,
                max_bpm: 180.0,
                high_precision: true,
                max_analysis_secs: 1800.0,
            },
            bpm: Some(StepOutcome::Ok(BpmGrid {
                bpm: 120.0,
                bpm_x100: 12000,
                confidence: 0.9,
                constant_tempo: true,
                first_beat_ms: 100.0,
                segments: vec![TempoSegment {
                    from_ms: 0.0,
                    to_ms: 30000.0,
                    bpm: 120.0,
                    first_beat_ms: 100.0,
                }],
                beats: Some(beats_grid(200)),
            })),
            key: Some(StepOutcome::Ok(KeyResult {
                name: "Am".into(),
                tonic: 9,
                mode: Mode::Minor,
                camelot: "8A".into(),
            })),
            waveform: Some(StepOutcome::Ok(WaveformResult {
                overview: vec![[10, 20, 30]; 1200],
                gain_percent: [100, 100, 100],
                detail: None,
            })),
        }
    }

    /// Fields reported for `base()` against `base()` after `f` changed the candidate.
    fn fields(f: impl FnOnce(&mut FileAnalysis)) -> Vec<String> {
        let mut cand = base();
        f(&mut cand);
        compare(&FileOutcome::Analyzed(base()), &FileOutcome::Analyzed(cand))
            .into_iter()
            .map(|d| d.field)
            .collect()
    }

    fn grid(a: &mut FileAnalysis) -> &mut BpmGrid {
        match a.bpm.as_mut() {
            Some(StepOutcome::Ok(g)) => g,
            _ => panic!("no bpm"),
        }
    }

    fn wave(a: &mut FileAnalysis) -> &mut WaveformResult {
        match a.waveform.as_mut() {
            Some(StepOutcome::Ok(w)) => w,
            _ => panic!("no waveform"),
        }
    }

    #[test]
    fn identical_is_clean() {
        assert!(fields(|_| {}).is_empty());
    }

    #[test]
    fn file_status_difference() {
        let failed = FileOutcome::Failed(FileFailure {
            schema_version: 1,
            path: "a.wav".into(),
            error: ErrorInfo {
                kind: ErrorKind::Unsupported,
                message: "x".into(),
            },
        });
        let ok = FileOutcome::Analyzed(base());
        assert_eq!(compare(&ok, &failed)[0].field, "file.status");
        assert_eq!(compare(&failed, &ok)[0].field, "file.status");
        assert!(compare(&failed, &failed.clone()).is_empty());
    }

    #[test]
    fn step_status_differences() {
        assert_eq!(
            fields(|a| a.bpm = Some(StepOutcome::NotFound { reason: "x".into() })),
            ["bpm.status"]
        );
        assert_eq!(fields(|a| a.key = None), ["key.status"]);
        assert_eq!(
            fields(|a| a.waveform = Some(StepOutcome::Failed {
                message: "x".into()
            })),
            ["waveform.status"]
        );
    }

    #[test]
    fn exact_audio_fields() {
        assert_eq!(
            fields(|a| a.audio.sample_rate = 48000),
            ["audio.sample_rate"]
        );
        assert_eq!(
            fields(|a| a.audio.source_channels = 1),
            ["audio.source_channels"]
        );
        assert_eq!(fields(|a| a.audio.truncated = true), ["audio.truncated"]);
    }

    #[test]
    fn duration_tolerance_is_one_ms() {
        assert!(fields(|a| a.audio.duration_ms = 30001).is_empty());
        assert_eq!(
            fields(|a| a.audio.duration_ms = 30002),
            ["audio.duration_ms"]
        );
        assert!(fields(|a| a.audio.analyzed_ms = 29999).is_empty());
        assert_eq!(
            fields(|a| a.audio.analyzed_ms = 29998),
            ["audio.analyzed_ms"]
        );
    }

    #[test]
    fn bpm_tolerances() {
        assert!(fields(|a| grid(a).bpm = 120.004).is_empty());
        assert_eq!(fields(|a| grid(a).bpm = 120.006), ["bpm.bpm"]);
        assert!(fields(|a| grid(a).bpm_x100 = 12001).is_empty());
        assert_eq!(fields(|a| grid(a).bpm_x100 = 12002), ["bpm.bpm_x100"]);
        assert!(fields(|a| grid(a).confidence = 0.91).is_empty());
        assert_eq!(fields(|a| grid(a).confidence = 0.93), ["bpm.confidence"]);
        assert_eq!(
            fields(|a| grid(a).constant_tempo = false),
            ["bpm.constant_tempo"]
        );
    }

    #[test]
    fn first_beat_and_segment_tolerances() {
        assert!(fields(|a| grid(a).first_beat_ms = 101.9).is_empty());
        assert_eq!(
            fields(|a| grid(a).first_beat_ms = 102.1),
            ["bpm.first_beat_ms"]
        );
        assert!(fields(|a| grid(a).segments[0].from_ms = 1.9).is_empty());
        assert_eq!(
            fields(|a| grid(a).segments[0].from_ms = 2.1),
            ["bpm.segment.from_ms"]
        );
        assert_eq!(
            fields(|a| grid(a).segments[0].to_ms = 30003.0),
            ["bpm.segment.to_ms"]
        );
        assert_eq!(
            fields(|a| grid(a).segments[0].first_beat_ms = 103.0),
            ["bpm.segment.first_beat_ms"]
        );
        assert_eq!(
            fields(|a| {
                let s = grid(a).segments[0].clone();
                grid(a).segments.push(s);
            }),
            ["bpm.segment_count"]
        );
    }

    #[test]
    fn beat_count_and_match_thresholds() {
        // One beat more or less is within the count tolerance.
        assert!(fields(|a| {
            grid(a).beats.as_mut().unwrap().pop();
        })
        .is_empty());
        assert_eq!(
            fields(|a| {
                let b = grid(a).beats.as_mut().unwrap();
                b.pop();
                b.pop();
            }),
            // Two beats lost is also 99 % matched.
            ["bpm.beats.count", "bpm.beats.match"]
        );
        // Every beat 1 ms late: still matched. 2 ms late: nothing matches.
        assert!(fields(|a| {
            for b in grid(a).beats.as_mut().unwrap() {
                b.time_ms += 1;
            }
        })
        .is_empty());
        assert_eq!(
            fields(|a| {
                for b in grid(a).beats.as_mut().unwrap() {
                    b.time_ms += 2;
                }
            }),
            ["bpm.beats.match"]
        );
        // 200 beats: one wrong number is 99.5 % (allowed), two are 99 % (not).
        assert!(fields(|a| grid(a).beats.as_mut().unwrap()[10].number = 4).is_empty());
        assert_eq!(
            fields(|a| {
                let b = grid(a).beats.as_mut().unwrap();
                b[10].number = 4;
                b[12].number = 4;
            }),
            ["bpm.beats.match"]
        );
        assert_eq!(fields(|a| grid(a).beats = None), ["bpm.beats.present"]);
    }

    #[test]
    fn key_name_difference() {
        assert_eq!(
            fields(|a| {
                if let Some(StepOutcome::Ok(k)) = a.key.as_mut() {
                    k.name = "C".into();
                }
            }),
            ["key.name"]
        );
    }

    #[test]
    fn waveform_thresholds() {
        // One value moves 4: inside. Moves 5: outside.
        assert!(fields(|a| wave(a).overview[0][0] = 14).is_empty());
        assert_eq!(
            fields(|a| wave(a).overview[0][0] = 15),
            ["waveform.overview"]
        );
        // 3600 values: 36 moving by 2 is exactly 1 % (inside), 37 is outside.
        let moved = |n: usize| {
            move |a: &mut FileAnalysis| {
                for i in 0..n {
                    wave(a).overview[i][0] = 12;
                }
            }
        };
        assert!(fields(moved(36)).is_empty());
        assert_eq!(fields(moved(37)), ["waveform.overview"]);
        // Moves of exactly 1 never count as moved.
        assert!(fields(|a| {
            for c in &mut wave(a).overview {
                c[1] = 21;
            }
        })
        .is_empty());
        assert_eq!(
            fields(|a| wave(a).overview.truncate(1000)),
            ["waveform.overview"]
        );
    }

    #[test]
    fn gain_tolerance() {
        assert!(fields(|a| wave(a).gain_percent[2] = 101).is_empty());
        assert_eq!(
            fields(|a| wave(a).gain_percent[2] = 102),
            ["waveform.gain_percent"]
        );
    }
}
