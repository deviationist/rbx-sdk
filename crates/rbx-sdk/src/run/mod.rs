//! The engine's internal steps. Stubbed in the contract release so it
//! compiles; S1 owns this file, `decode`, `bpm` and `key`, S2 owns `waveform`.
#![allow(dead_code)]

pub(crate) mod bpm;
pub(crate) mod decode;
pub(crate) mod key;
pub(crate) mod waveform;

/// One decode pass's result.
pub(crate) struct Decoded {
    /// Mono samples of the head, at the source rate.
    pub head: Vec<f32>,
    pub sample_rate: u32,
    pub source_channels: u16,
    pub duration_ms: u64,
    pub truncated: bool,
}
