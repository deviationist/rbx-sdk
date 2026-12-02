//! The public functions. Signatures are final; the bodies arrive with the
//! engine slice (S1 owns this file from here on).

use std::path::{Path, PathBuf};

use crate::error::AnalyzeError;
use crate::model::{FileAnalysis, FileFailure, FileOutcome};
use crate::options::AnalyzeOptions;
use crate::version::SCHEMA_VERSION;

/// Analyzes one file.
pub fn analyze_file(path: &Path, options: &AnalyzeOptions) -> Result<FileAnalysis, AnalyzeError> {
    let _ = (path, options);
    Err(AnalyzeError::Internal(
        "not implemented in the contract release".into(),
    ))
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
    let _ = (samples, sample_rate, options);
    Err(AnalyzeError::Internal(
        "not implemented in the contract release".into(),
    ))
}
