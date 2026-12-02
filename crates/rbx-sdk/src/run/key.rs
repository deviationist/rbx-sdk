//! Key detection: upstream's `detect_key_with` with its default options and
//! `DEFAULT_RULES`, which do not read the beat grid (so key runs beside the
//! grid, not after it).

use std::panic::{catch_unwind, AssertUnwindSafe};

use rbl_analysis::key::{detect_key_with, KeyGrid, KeyOptions, DEFAULT_RULES};

use super::panic_message;
use crate::model::{KeyResult, Mode, StepOutcome};

/// Key detection on the head.
pub(crate) fn key(head: &[f32], sample_rate: u32) -> StepOutcome<KeyResult> {
    let run = catch_unwind(AssertUnwindSafe(|| {
        detect_key_with(
            head,
            sample_rate,
            KeyOptions::default(),
            DEFAULT_RULES,
            &KeyGrid::default(),
        )
    }));
    match run {
        Ok(Some(report)) => {
            let k = report.key;
            StepOutcome::Ok(KeyResult {
                camelot: k.camelot(),
                mode: if k.minor { Mode::Minor } else { Mode::Major },
                tonic: k.tonic,
                name: k.name,
            })
        }
        Ok(None) => StepOutcome::NotFound {
            reason: "too short or no pitch content".into(),
        },
        Err(p) => StepOutcome::Failed {
            message: panic_message(&*p),
        },
    }
}
