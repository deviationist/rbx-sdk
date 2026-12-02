#![allow(clippy::unused_self)] // stub: S2 uses `self`

use crate::model::WaveformResult;

/// Collects stereo frames for the waveform. Stub (S2 puts a `WaveCreator`
/// behind it).
pub(crate) struct WaveformSink {}

impl WaveformSink {
    pub(crate) fn new(sample_rate: u32, expected_frames: Option<u64>) -> Self {
        let _ = (sample_rate, expected_frames);
        Self {}
    }

    pub(crate) fn push(&mut self, frames: &[[i16; 2]]) {
        let _ = frames;
    }

    pub(crate) fn finish(self, detail: bool) -> WaveformResult {
        WaveformResult {
            overview: Vec::new(),
            gain_percent: [0; 3],
            detail_per_sec: detail.then_some(150.0),
            detail: detail.then(Vec::new),
        }
    }
}
