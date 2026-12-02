//! Headless analysis on the Rekordbox library crates: BPM and beat grid, key
//! and waveform, as stable serde types.
//!
//! Call [`analyze_file`], [`analyze_files`] or [`analyze_samples`] with
//! [`AnalyzeOptions`]. The JSON shape is described in `docs/json-shape.md`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![allow(clippy::missing_errors_doc)]

mod analyze;
mod error;
mod model;
mod options;
mod run;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod version;

pub use analyze::{analyze_file, analyze_files, analyze_samples};
pub use error::{AnalyzeError, ErrorInfo, ErrorKind};
pub use model::{
    AudioInfo, BpmGrid, FileAnalysis, FileFailure, FileOutcome, GridBeat, KeyResult, Mode,
    Provenance, StepOutcome, TempoSegment, WaveformResult,
};
pub use options::{AnalyzeOptions, Preset, Step, StepSet};
pub use version::{SCHEMA_VERSION, SDK_VERSION, UPSTREAM_TAG};
