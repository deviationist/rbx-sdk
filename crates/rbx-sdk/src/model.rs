//! Result types, JSON schema v1. No upstream type appears here.

use serde::{Deserialize, Serialize};

use crate::error::ErrorInfo;
use crate::options::Preset;

/// One file's result: analyzed, or failed as a whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // the shape is the contract; results are not stored in bulk
pub enum FileOutcome {
    Analyzed(FileAnalysis),
    Failed(FileFailure),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FileAnalysis {
    pub schema_version: u32,
    /// As given, lossy UTF-8; empty for `analyze_samples`.
    pub path: String,
    pub audio: AudioInfo,
    pub provenance: Provenance,
    /// A step not asked for is absent from the JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bpm: Option<StepOutcome<BpmGrid>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<StepOutcome<KeyResult>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waveform: Option<StepOutcome<WaveformResult>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct FileFailure {
    pub schema_version: u32,
    pub path: String,
    pub error: ErrorInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub source_channels: u16,
    /// The whole file, counted while decoding.
    pub duration_ms: u64,
    /// The head BPM and key were computed on.
    pub analyzed_ms: u64,
    /// `analyzed_ms < duration_ms`.
    pub truncated: bool,
}

/// Everything that changes a result, and nothing that does not (no timings).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct Provenance {
    pub sdk_version: String,
    pub upstream_tag: String,
    pub preset: Preset,
    pub min_bpm: f64,
    pub max_bpm: f64,
    pub high_precision: bool,
    pub max_analysis_secs: f64,
}

/// A step's result. All `T` are structs, so the internal tag works.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum StepOutcome<T> {
    Ok(T),
    NotFound { reason: String },
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct BpmGrid {
    /// Tempo at the start, what a library shows.
    pub bpm: f64,
    /// Rounded, as Rekordbox stores it.
    pub bpm_x100: u32,
    /// 0..=1, upstream's.
    pub confidence: f64,
    /// One segment.
    pub constant_tempo: bool,
    pub first_beat_ms: f64,
    pub segments: Vec<TempoSegment>,
    /// `None` when `include_beats` is false.
    pub beats: Option<Vec<GridBeat>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TempoSegment {
    pub from_ms: f64,
    pub to_ms: f64,
    pub bpm: f64,
    pub first_beat_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct GridBeat {
    pub time_ms: u32,
    /// 1..=4, 1 is the downbeat.
    pub number: u8,
    pub bpm_x100: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct KeyResult {
    /// Rekordbox's `djmdKey.ScaleName` form: "Ebm", "F#".
    pub name: String,
    /// 0 is C.
    pub tonic: u8,
    pub mode: Mode,
    /// "2A".
    pub camelot: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Major,
    Minor,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct WaveformResult {
    /// 1,200 columns of `[low, mid, high]` (PWV6).
    pub overview: Vec<[u8; 3]>,
    /// Per-band gain (PWVC).
    pub gain_percent: [u16; 3],
    /// 150.0 when `detail` is present.
    pub detail_per_sec: Option<f64>,
    /// PWV7, only with `waveform_detail`.
    pub detail: Option<Vec<[u8; 3]>>,
}
