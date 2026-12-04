use rbl_analysis::wave_creator::{WaveCreator, Waves, OVERVIEW_COLUMNS};

use crate::model::WaveformResult;

/// Collects stereo frames for the waveform: a thin layer over upstream's
/// `WaveCreator` that regroups its byte sections into the model's shapes.
///
/// [`Self::finish_waves`] keeps every payload upstream makes (`PWAV`,
/// `PWV2` to `PWV7`, `PWVC`), for an add that writes analysis files;
/// [`result_of`] builds the analysis result from those payloads.
pub(crate) struct WaveformSink {
    creator: WaveCreator,
}

impl WaveformSink {
    pub(crate) fn new(sample_rate: u32, expected_frames: Option<u64>) -> Self {
        let mut creator = WaveCreator::new(sample_rate);
        if let Some(frames) = expected_frames {
            creator.reserve(frames);
        }
        Self { creator }
    }

    pub(crate) fn push(&mut self, frames: &[[i16; 2]]) {
        self.creator.push(frames);
    }

    /// The analysis result alone ([`result_of`] of [`Self::finish_waves`]).
    #[cfg(test)]
    pub(crate) fn finish(self, detail: bool) -> WaveformResult {
        result_of(&self.finish_waves(), detail)
    }

    /// Every payload upstream's `WaveCreator` makes, as it makes them.
    pub(crate) fn finish_waves(self) -> Waves {
        self.creator.finish()
    }
}

/// The analysis result of upstream's payloads: `PWV6` as the overview,
/// `PWVC` as the gain, `PWV7` as the detail when asked for.
///
/// Zero frames: upstream returns empty sections; the overview is padded to
/// 1,200 zero columns so its shape never varies. Detail stays empty.
pub(crate) fn result_of(waves: &Waves, detail: bool) -> WaveformResult {
    let mut overview = triples(&waves.pwv6);
    if overview.is_empty() {
        // Same as a silent file: 1,200 zero columns.
        overview = vec![[0; 3]; OVERVIEW_COLUMNS];
    }
    WaveformResult {
        overview,
        gain_percent: waves.pwvc,
        detail: detail.then(|| triples(&waves.pwv7)),
    }
}

fn triples(bytes: &[u8]) -> Vec<[u8; 3]> {
    bytes.as_chunks::<3>().0.to_vec()
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// `seconds` of stereo frames; a 220 Hz tone at `amp` during `burst`
    /// (start, end in seconds), silence elsewhere.
    fn signal(seconds: u32, burst: Option<(f64, f64)>, amp: f64) -> Vec<[i16; 2]> {
        (0..u64::from(seconds) * u64::from(RATE))
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                match burst {
                    Some((a, b)) if t >= a && t < b => {
                        let v = (amp * (2.0 * std::f64::consts::PI * 220.0 * t).sin()) as i16;
                        [v, v]
                    }
                    _ => [0, 0],
                }
            })
            .collect()
    }

    fn run(frames: &[[i16; 2]], detail: bool) -> WaveformResult {
        let mut sink = WaveformSink::new(RATE, Some(frames.len() as u64));
        for chunk in frames.chunks(4096) {
            sink.push(chunk);
        }
        sink.finish(detail)
    }

    #[test]
    fn silence_is_1200_zero_columns() {
        let r = run(&signal(20, None, 0.0), false);
        assert_eq!(r.overview.len(), 1200);
        assert!(r.overview.iter().all(|c| *c == [0, 0, 0]));
    }

    #[test]
    fn zero_frames_pad_to_1200_zero_columns() {
        let r = run(&[], true);
        assert_eq!(r.overview, vec![[0u8; 3]; 1200]);
        assert_eq!(r.detail, Some(Vec::new()));
    }

    #[test]
    fn burst_lands_in_columns_600_to_660() {
        let r = run(&signal(20, Some((10.0, 11.0)), 20_000.0), false);
        assert_eq!(r.overview.len(), 1200);
        let lit: Vec<usize> = (0..1200).filter(|&i| r.overview[i] != [0, 0, 0]).collect();
        assert_ne!(lit.len(), 0);
        assert!(lit.iter().all(|i| (595..=665).contains(i)), "lit: {lit:?}");
        let inside = (600..660).filter(|i| lit.contains(i)).count();
        assert!(inside > 30, "only {inside} of 60 columns lit");
    }

    #[test]
    fn detail_only_when_asked_and_sized_by_duration() {
        let frames = signal(20, Some((10.0, 11.0)), 20_000.0);
        assert!(run(&frames, false).detail.is_none());
        let d = run(&frames, true).detail.expect("detail");
        assert_eq!(d.len(), 20 * 150);
    }

    #[test]
    fn equals_wave_creator_regrouped() {
        let frames = signal(20, Some((3.0, 8.5)), 15_000.0);
        let mut c = WaveCreator::new(RATE);
        c.push(&frames);
        let w = c.finish();
        let r = run(&frames, true);
        let flat = |v: &[[u8; 3]]| v.iter().flatten().copied().collect::<Vec<u8>>();
        assert_eq!(flat(&r.overview), w.pwv6);
        assert_eq!(flat(&r.detail.unwrap()), w.pwv7);
        assert_eq!(r.gain_percent, w.pwvc);
    }

    /// The payloads kept for the file writer are upstream's, all of them,
    /// and the analysis result built from them is the one `finish` gives.
    #[test]
    fn finish_waves_keeps_every_payload_and_finish_is_built_from_them() {
        let frames = signal(20, Some((3.0, 8.5)), 15_000.0);
        let mut c = WaveCreator::new(RATE);
        c.push(&frames);
        let direct = c.finish();
        let mut sink = WaveformSink::new(RATE, Some(frames.len() as u64));
        sink.push(&frames);
        let kept = sink.finish_waves();
        assert_eq!(kept, direct);
        for payload in [
            &kept.pwav, &kept.pwv2, &kept.pwv3, &kept.pwv4, &kept.pwv5, &kept.pwv6, &kept.pwv7,
        ] {
            assert_ne!(payload.as_slice(), &[] as &[u8]);
        }
        for detail in [false, true] {
            assert_eq!(result_of(&kept, detail), run(&frames, detail));
        }
        // Zero frames: the padded overview either way.
        let empty = WaveformSink::new(RATE, None).finish_waves();
        assert_eq!(result_of(&empty, true), run(&[], true));
    }

    #[test]
    fn detail_length_for_partial_second() {
        let mut frames = signal(2, Some((0.5, 1.0)), 10_000.0);
        frames.extend(std::iter::repeat_n([0i16, 0], 300));
        let d = run(&frames, true).detail.expect("detail");
        let want = (frames.len() as f64 * 150.0 / f64::from(RATE)).ceil() as usize;
        assert_eq!(d.len(), want);
    }

    #[test]
    fn gain_for_silence_and_zero_frames() {
        assert_eq!(
            run(&signal(20, None, 0.0), false).gain_percent,
            [300, 300, 500]
        );
        assert_eq!(run(&[], false).gain_percent, [300, 300, 500]);
    }

    #[test]
    fn expected_frames_is_only_a_hint() {
        let frames = signal(5, Some((1.0, 2.0)), 12_000.0);
        let go = |claim: Option<u64>| {
            let mut sink = WaveformSink::new(RATE, claim);
            sink.push(&frames);
            sink.finish(true)
        };
        let right = go(Some(frames.len() as u64));
        assert_eq!(go(None), right);
        assert_eq!(go(Some(10)), right);
        assert_eq!(go(Some(frames.len() as u64 * 10)), right);
    }
}
