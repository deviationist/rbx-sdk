//! The public functions. One decode pass per file feeds every asked-for step.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use crate::error::{AnalyzeError, ErrorKind};
use crate::model::{
    AudioInfo, BpmGrid, FileAnalysis, FileFailure, FileOutcome, KeyResult, Provenance, StepOutcome,
    WaveformResult,
};
use crate::options::{AnalyzeOptions, Step};
use crate::run::decode::{decode, SinkFactory, SinkSlot};
use crate::run::waveform::{result_of, WaveformSink};
use crate::run::{bpm, frames_to_ms, key, panic_message, Decoded};
use crate::version::{SCHEMA_VERSION, SDK_VERSION, UPSTREAM_TAG};

/// Analyzes one file.
pub fn analyze_file(path: &Path, options: &AnalyzeOptions) -> Result<FileAnalysis, AnalyzeError> {
    options.validate()?;
    let factory: Option<SinkFactory> = options
        .steps
        .contains(Step::Waveform)
        .then_some(WaveformSink::new as SinkFactory);
    let (decoded, slot) = decode(path, options.max_analysis_secs, factory)?;
    Ok(assemble(&path.to_string_lossy(), &decoded, slot, options))
}

/// Analyzes files one after another, in input order, and never stops at a
/// failed file: each one yields a [`FileOutcome`].
pub fn analyze_files<'a>(
    paths: &'a [PathBuf],
    options: &'a AnalyzeOptions,
) -> impl Iterator<Item = FileOutcome> + 'a {
    paths
        .iter()
        .map(move |path| match analyze_file(path, options) {
            Ok(analysis) => FileOutcome::Analyzed(analysis),
            Err(e) => FileOutcome::Failed(FileFailure {
                schema_version: SCHEMA_VERSION,
                path: path.to_string_lossy().into_owned(),
                error: e.info(),
            }),
        })
}

/// Analyzes mono samples already in memory. The waveform sees them as a mono
/// file (both channels equal).
pub fn analyze_samples(
    samples: &[f32],
    sample_rate: u32,
    options: &AnalyzeOptions,
) -> Result<FileAnalysis, AnalyzeError> {
    options.validate()?;
    if sample_rate == 0 {
        return Err(AnalyzeError::InvalidOptions(
            "sample_rate must be above 0".into(),
        ));
    }
    if samples.is_empty() {
        return Err(AnalyzeError::Decode {
            kind: ErrorKind::Unsupported,
            message: "no samples".into(),
        });
    }
    let mut slot = SinkSlot {
        sink: None,
        panicked: None,
    };
    if options.steps.contains(Step::Waveform) {
        let pushed = catch_unwind(AssertUnwindSafe(|| {
            let mut sink = WaveformSink::new(sample_rate, Some(samples.len() as u64));
            let mut frames: Vec<[i16; 2]> = Vec::with_capacity(4096);
            for chunk in samples.chunks(4096) {
                to_stereo_i16(chunk, &mut frames);
                sink.push(&frames);
            }
            sink
        }));
        match pushed {
            Ok(sink) => slot.sink = Some(sink),
            Err(p) => slot.panicked = Some(panic_message(&*p)),
        }
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let cap = (options.max_analysis_secs * f64::from(sample_rate)) as usize;
    let head = samples[..samples.len().min(cap)].to_vec();
    let decoded = Decoded {
        truncated: head.len() < samples.len(),
        head,
        sample_rate,
        source_channels: 1,
        total_frames: samples.len() as u64,
        duration_ms: frames_to_ms(samples.len() as u64, sample_rate),
    };
    Ok(assemble("", &decoded, slot, options))
}

/// Mono samples as upstream's stereo `i16` frames: `clamp(-1, 1) * 32768`,
/// saturating, both channels equal.
fn to_stereo_i16(chunk: &[f32], out: &mut Vec<[i16; 2]>) {
    out.clear();
    #[allow(clippy::cast_possible_truncation)]
    out.extend(chunk.iter().map(|s| {
        let v = (s.clamp(-1.0, 1.0) * 32768.0) as i16;
        [v, v]
    }));
}

/// What an add needs from one decode pass: the analysis, every waveform
/// payload upstream's file author takes, and the exact length.
#[cfg(feature = "write")]
pub(crate) struct ForFiles {
    pub analysis: FileAnalysis,
    /// `None` only when the waveform step failed (its outcome says why).
    pub waves: Option<rbl_analysis::wave_creator::Waves>,
    /// Frames over rate: the whole file, however long.
    pub duration_secs: f64,
}

/// [`analyze_file`] with every step and every beat, keeping the waveform
/// payloads for the analysis files (internal: `add_track`).
#[cfg(feature = "write")]
pub(crate) fn analyze_for_files(
    path: &Path,
    options: &AnalyzeOptions,
) -> Result<ForFiles, AnalyzeError> {
    let options = AnalyzeOptions {
        steps: crate::options::StepSet::all(),
        include_beats: true,
        ..options.clone()
    };
    options.validate()?;
    let factory: Option<SinkFactory> = Some(WaveformSink::new as SinkFactory);
    let (decoded, slot) = decode(path, options.max_analysis_secs, factory)?;
    let (analysis, waves) = assemble_keeping(&path.to_string_lossy(), &decoded, slot, &options);
    Ok(ForFiles {
        analysis,
        waves,
        duration_secs: decoded.duration_secs(),
    })
}

/// Runs the asked-for steps on a decoded file and builds the result.
fn assemble(
    path: &str,
    decoded: &Decoded,
    slot: SinkSlot,
    options: &AnalyzeOptions,
) -> FileAnalysis {
    assemble_keeping(path, decoded, slot, options).0
}

/// [`assemble`], also giving back the waveform payloads the result was
/// built from (`None` when the waveform step was not asked for or failed).
fn assemble_keeping(
    path: &str,
    decoded: &Decoded,
    slot: SinkSlot,
    options: &AnalyzeOptions,
) -> (FileAnalysis, Option<rbl_analysis::wave_creator::Waves>) {
    let want_bpm = options.steps.contains(Step::Bpm);
    let want_key = options.steps.contains(Step::Key);
    let head = decoded.head.as_slice();
    let rate = decoded.sample_rate;
    let run_bpm = || {
        bpm::bpm(
            head,
            rate,
            decoded.truncated.then(|| decoded.duration_secs()),
            options,
        )
    };
    let run_key = || key::key(head, rate);
    let (bpm_out, key_out): (Option<StepOutcome<BpmGrid>>, Option<StepOutcome<KeyResult>>) =
        if want_bpm && want_key {
            std::thread::scope(|scope| {
                let k = scope.spawn(run_key);
                let b = run_bpm();
                let k = k.join().unwrap_or_else(|p| StepOutcome::Failed {
                    message: panic_message(&*p),
                });
                (Some(b), Some(k))
            })
        } else {
            (want_bpm.then(run_bpm), want_key.then(run_key))
        };
    let mut kept = None;
    let waveform_out: Option<StepOutcome<WaveformResult>> =
        options.steps.contains(Step::Waveform).then(|| {
            if let Some(message) = slot.panicked {
                return StepOutcome::Failed { message };
            }
            match slot.sink {
                Some(sink) => {
                    let finished = catch_unwind(AssertUnwindSafe(|| {
                        let waves = sink.finish_waves();
                        let result = result_of(&waves, options.waveform_detail);
                        (result, waves)
                    }));
                    match finished {
                        Ok((result, waves)) => {
                            kept = Some(waves);
                            StepOutcome::Ok(result)
                        }
                        Err(p) => StepOutcome::Failed {
                            message: panic_message(&*p),
                        },
                    }
                }
                None => StepOutcome::Failed {
                    message: "waveform sink missing".into(),
                },
            }
        });
    let analysis = FileAnalysis {
        schema_version: SCHEMA_VERSION,
        path: path.to_string(),
        audio: AudioInfo {
            sample_rate: rate,
            source_channels: decoded.source_channels,
            duration_ms: decoded.duration_ms,
            analyzed_ms: decoded.analyzed_ms(),
            truncated: decoded.truncated,
        },
        provenance: Provenance {
            sdk_version: SDK_VERSION.to_string(),
            upstream_tag: UPSTREAM_TAG.to_string(),
            preset: options.preset,
            min_bpm: options.min_bpm,
            max_bpm: options.max_bpm,
            high_precision: options.high_precision,
            max_analysis_secs: options.max_analysis_secs,
        },
        bpm: bpm_out,
        key: key_out,
        waveform: waveform_out,
    };
    (analysis, kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::StepOutcome;

    #[test]
    fn full_scale_samples_saturate() {
        let mut out = Vec::new();
        to_stereo_i16(&[1.0, -1.0, 2.0, -3.0, 0.0, 0.5], &mut out);
        assert_eq!(
            out,
            vec![
                [32767, 32767],
                [-32768, -32768],
                [32767, 32767],
                [-32768, -32768],
                [0, 0],
                [16384, 16384]
            ]
        );
    }

    /// The add's decode pass gives what `analyze_file` gives with every
    /// step and every beat, and the payloads it keeps are the ones that
    /// result was built from: the waveform change leaves results as they
    /// were.
    #[cfg(feature = "write")]
    #[test]
    fn the_pass_for_files_gives_analyze_files_result_and_its_payloads() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("c.wav");
        let samples = crate::testing::click_track(126.0, 15.0, 44_100);
        crate::testing::write_wav_16(&wav, 44_100, 1, &samples).unwrap();
        for detail in [false, true] {
            let options = AnalyzeOptions {
                steps: "bpm".parse().unwrap(),
                include_beats: false,
                waveform_detail: detail,
                ..AnalyzeOptions::default()
            };
            let done = analyze_for_files(&wav, &options).unwrap();
            let all = AnalyzeOptions {
                steps: crate::options::StepSet::all(),
                include_beats: true,
                ..options.clone()
            };
            assert_eq!(done.analysis, analyze_file(&wav, &all).unwrap());
            let waves = done.waves.unwrap();
            assert_eq!(
                done.analysis.waveform,
                Some(StepOutcome::Ok(result_of(&waves, detail)))
            );
            let mut direct = rbl_analysis::wave_creator::WaveCreator::new(44_100);
            let frames: Vec<[i16; 2]> = samples
                .iter()
                .map(|s| {
                    #[allow(clippy::cast_possible_truncation)]
                    let v = ((s.clamp(-1.0, 1.0) * 32768.0).clamp(-32768.0, 32767.0)) as i16;
                    [v, v]
                })
                .collect();
            direct.push(&frames);
            assert_eq!(waves, direct.finish());
            assert!((done.duration_secs - 15.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_panicked_sink_fails_the_waveform_step_only() {
        let options = AnalyzeOptions {
            steps: "waveform".parse().unwrap(),
            ..AnalyzeOptions::default()
        };
        let decoded = Decoded {
            head: vec![0.0; 100],
            sample_rate: 8000,
            source_channels: 1,
            total_frames: 100,
            duration_ms: 13,
            truncated: false,
        };
        let slot = SinkSlot {
            sink: None,
            panicked: Some("boom".into()),
        };
        let a = assemble("x", &decoded, slot, &options);
        assert!(
            matches!(a.waveform, Some(StepOutcome::Failed { ref message }) if message == "boom")
        );
        assert!(a.bpm.is_none() && a.key.is_none());
    }
}
