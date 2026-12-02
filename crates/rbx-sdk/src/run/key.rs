use crate::model::{KeyResult, StepOutcome};

/// Key detection on the head. Stub.
pub(crate) fn key(head: &[f32], sample_rate: u32) -> StepOutcome<KeyResult> {
    let _ = (head, sample_rate);
    StepOutcome::Failed {
        message: "not implemented in the contract release".into(),
    }
}
