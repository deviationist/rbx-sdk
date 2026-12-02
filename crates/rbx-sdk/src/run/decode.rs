use std::path::Path;

use super::waveform::WaveformSink;
use super::Decoded;
use crate::error::AnalyzeError;

/// Decodes to the end of the file: keeps mono up to `max_analysis_secs` as the
/// head and feeds every stereo chunk to `sink`. Stub.
pub(crate) fn decode(
    path: &Path,
    max_analysis_secs: f64,
    sink: Option<&mut WaveformSink>,
) -> Result<Decoded, AnalyzeError> {
    let _ = (path, max_analysis_secs, sink);
    Err(AnalyzeError::Internal(
        "not implemented in the contract release".into(),
    ))
}
