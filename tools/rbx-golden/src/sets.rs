//! The sets: the analysis sets `default` and `rbxport` (option sets), and
//! `library` (a read of a `master.db` copy, see `library.rs`).

use rbx_sdk::{AnalyzeOptions, Preset, Step, StepSet};

/// The analysis sets, run over the corpus.
pub const NAMES: [&str; 2] = ["default", "rbxport"];

/// `default`: the SDK defaults with all three steps. `rbxport`: the other
/// preset, bpm only (the preset changes only the tempo options). Both keep
/// beats and leave the waveform detail off.
pub fn options(name: &str) -> Option<AnalyzeOptions> {
    match name {
        "default" => Some(AnalyzeOptions {
            steps: StepSet::all(),
            ..AnalyzeOptions::default()
        }),
        "rbxport" => Some(AnalyzeOptions {
            steps: [Step::Bpm].into_iter().collect(),
            preset: Preset::Rbxport,
            ..AnalyzeOptions::default()
        }),
        _ => None,
    }
}

/// `--set` to the sets to run: one, or the analysis sets when absent. The
/// library set is never implied here: it depends on the library environment
/// (`baseline`) or on a baseline file existing (`compare`).
pub fn select(set: Option<&str>) -> Result<Vec<&'static str>, String> {
    match set {
        None => Ok(NAMES.to_vec()),
        Some(s) => NAMES
            .iter()
            .copied()
            .chain([crate::library::SET])
            .find(|n| *n == s)
            .map(|n| vec![n])
            .ok_or_else(|| format!("unknown set `{s}` (expected default, rbxport or library)")),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn selects_one_or_both() {
        assert_eq!(select(None).unwrap(), ["default", "rbxport"]);
        assert_eq!(select(Some("rbxport")).unwrap(), ["rbxport"]);
        assert_eq!(select(Some("library")).unwrap(), ["library"]);
        assert!(select(Some("other")).is_err());
        assert!(select(Some("tags")).unwrap_err().contains("library"));
    }

    /// Locks the JSON form of `AnalyzeOptions` that `Baseline.options` embeds
    /// (documented in `docs/golden.md`). A change to it breaks old baselines.
    #[test]
    fn baseline_options_json_form_is_locked() {
        let default = serde_json::to_value(options("default").unwrap()).unwrap();
        assert_eq!(
            default,
            json!({
                "steps": ["bpm", "key", "waveform"],
                "preset": "rekordbox",
                "min_bpm": 70.0,
                "max_bpm": 180.0,
                "high_precision": true,
                "max_analysis_secs": 1800.0,
                "include_beats": true,
                "waveform_detail": false
            })
        );
        let rbxport = serde_json::to_value(options("rbxport").unwrap()).unwrap();
        assert_eq!(rbxport["steps"], json!(["bpm"]));
        assert_eq!(rbxport["preset"], json!("rbxport"));
    }

    /// The JSON form of a step set is an array; the text form (what `FromStr`
    /// and `Display` use on the command line) is a comma list. Same value.
    #[test]
    fn step_set_json_array_and_text_form_agree() {
        let from_json: StepSet = serde_json::from_value(json!(["bpm", "key"])).unwrap();
        let from_text: StepSet = "bpm,key".parse().unwrap();
        assert_eq!(from_json, from_text);
        assert_eq!(
            serde_json::to_value(&from_text).unwrap(),
            json!(["bpm", "key"])
        );
        assert_eq!(from_json.to_string(), "bpm,key");
        // The comma text is not a JSON form.
        assert!(serde_json::from_value::<StepSet>(json!("bpm,key")).is_err());
    }

    #[test]
    fn options_round_trip_and_missing_fields_default() {
        let o = options("default").unwrap();
        let back: AnalyzeOptions =
            serde_json::from_value(serde_json::to_value(&o).unwrap()).unwrap();
        assert_eq!(back, o);
        let partial: AnalyzeOptions = serde_json::from_value(json!({"preset": "rbxport"})).unwrap();
        assert_eq!(partial.preset, Preset::Rbxport);
        assert_eq!(partial.steps.to_string(), "bpm,key");
    }
}
