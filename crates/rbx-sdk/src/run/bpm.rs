use crate::model::{BpmGrid, StepOutcome};
use crate::options::AnalyzeOptions;

/// Detection on the head, `extend_to(duration)`, conversion. Stub.
pub(crate) fn bpm(
    head: &[f32],
    sample_rate: u32,
    duration_ms: u64,
    options: &AnalyzeOptions,
) -> StepOutcome<BpmGrid> {
    let _ = (head, sample_rate, duration_ms, options);
    StepOutcome::Failed {
        message: "not implemented in the contract release".into(),
    }
}
