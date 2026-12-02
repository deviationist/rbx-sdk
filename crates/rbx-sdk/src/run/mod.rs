//! The engine's internal steps. S1 owns this file, `decode`, `bpm` and `key`;
//! S2 owns `waveform`.

pub(crate) mod bpm;
pub(crate) mod decode;
pub(crate) mod key;
pub(crate) mod waveform;

use std::any::Any;

/// One decode pass's result.
pub(crate) struct Decoded {
    /// Mono samples of the head, at the source rate.
    pub head: Vec<f32>,
    pub sample_rate: u32,
    pub source_channels: u16,
    /// Frames in the whole file, counted while decoding.
    pub total_frames: u64,
    /// The whole file in milliseconds (rounded from `total_frames`).
    pub duration_ms: u64,
    /// The file is longer than the head.
    pub truncated: bool,
}

impl Decoded {
    /// The exact length in seconds, for `extend_to`.
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn duration_secs(&self) -> f64 {
        self.total_frames as f64 / f64::from(self.sample_rate.max(1))
    }

    /// Length of the head in milliseconds.
    pub(crate) fn analyzed_ms(&self) -> u64 {
        frames_to_ms(self.head.len() as u64, self.sample_rate)
    }
}

/// Frames at `rate` as whole milliseconds (rounded).
pub(crate) fn frames_to_ms(frames: u64, rate: u32) -> u64 {
    let rate = u128::from(rate.max(1));
    u64::try_from((u128::from(frames) * 1000 + rate / 2) / rate).unwrap_or(u64::MAX)
}

/// The text of a caught panic.
pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "upstream panicked".to_string())
}
