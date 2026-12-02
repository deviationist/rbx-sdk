//! What to analyze and how: steps, preset and the numeric options.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::AnalyzeError;

/// One analysis step. Ordered, so a set prints the same way every time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Tempo and beat grid, together.
    Bpm,
    Key,
    Waveform,
}

impl Step {
    /// Every step, in order.
    pub const ALL: [Step; 3] = [Step::Bpm, Step::Key, Step::Waveform];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Step::Bpm => "bpm",
            Step::Key => "key",
            Step::Waveform => "waveform",
        }
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A non-empty-by-contract set of steps (an empty one fails `validate`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepSet(BTreeSet<Step>);

impl StepSet {
    #[must_use]
    pub fn contains(&self, step: Step) -> bool {
        self.0.contains(&step)
    }

    pub fn iter(&self) -> impl Iterator<Item = Step> + '_ {
        self.0.iter().copied()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every step.
    #[must_use]
    pub fn all() -> Self {
        Self(Step::ALL.into_iter().collect())
    }
}

impl Default for StepSet {
    /// `bpm,key`.
    fn default() -> Self {
        Self([Step::Bpm, Step::Key].into_iter().collect())
    }
}

impl FromIterator<Step> for StepSet {
    fn from_iter<I: IntoIterator<Item = Step>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl FromStr for StepSet {
    type Err = AnalyzeError;

    /// `bpm,key`, `grid` (= `bpm`), `all`. Whitespace is tolerated, case is
    /// not significant, an empty list is an error. `phrase` and `vocal` are
    /// recognised and refused with a reason.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut set = BTreeSet::new();
        let mut any = false;
        for raw in s.split(',') {
            let name = raw.trim().to_ascii_lowercase();
            if name.is_empty() {
                continue;
            }
            any = true;
            match name.as_str() {
                "bpm" | "grid" => {
                    set.insert(Step::Bpm);
                }
                "key" => {
                    set.insert(Step::Key);
                }
                "waveform" => {
                    set.insert(Step::Waveform);
                }
                "all" => set.extend(Step::ALL),
                "phrase" | "vocal" => {
                    return Err(AnalyzeError::UnavailableStep {
                        step: name,
                        reason: format!("upstream has only a stub (at {})", crate::UPSTREAM_TAG),
                    });
                }
                _ => return Err(AnalyzeError::UnknownStep(name)),
            }
        }
        if !any {
            return Err(AnalyzeError::InvalidOptions("no steps given".into()));
        }
        Ok(Self(set))
    }
}

impl fmt::Display for StepSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut first = true;
        for step in &self.0 {
            if !first {
                f.write_str(",")?;
            }
            first = false;
            write!(f, "{step}")?;
        }
        Ok(())
    }
}

/// Which of upstream's tempo presets to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// One constant tempo, as Rekordbox shows it.
    #[default]
    Rekordbox,
    /// Follows tempo changes.
    Rbxport,
}

impl FromStr for Preset {
    type Err = AnalyzeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "rekordbox" => Ok(Self::Rekordbox),
            "rbxport" => Ok(Self::Rbxport),
            other => Err(AnalyzeError::InvalidOptions(format!(
                "unknown preset `{other}` (expected rekordbox or rbxport)"
            ))),
        }
    }
}

impl fmt::Display for Preset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rekordbox => "rekordbox",
            Self::Rbxport => "rbxport",
        })
    }
}

/// Everything a caller can ask for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", default)]
pub struct AnalyzeOptions {
    /// Default `bpm,key`.
    pub steps: StepSet,
    /// Default `rekordbox`.
    pub preset: Preset,
    /// Default 70; valid 40..=300 and below `max_bpm`.
    pub min_bpm: f64,
    /// Default 180; valid 40..=300.
    pub max_bpm: f64,
    /// Default true: attack placement. False: envelope.
    pub high_precision: bool,
    /// Default 1800; finite and above 0.
    pub max_analysis_secs: f64,
    /// Default true: list every beat.
    pub include_beats: bool,
    /// Default false: also return the 150/s detail waveform.
    pub waveform_detail: bool,
}

impl Default for AnalyzeOptions {
    fn default() -> Self {
        Self {
            steps: StepSet::default(),
            preset: Preset::default(),
            min_bpm: 70.0,
            max_bpm: 180.0,
            high_precision: true,
            max_analysis_secs: 1800.0,
            include_beats: true,
            waveform_detail: false,
        }
    }
}

/// Upstream's BPM range check.
const BPM_RANGE: std::ops::RangeInclusive<f64> = 40.0..=300.0;

impl AnalyzeOptions {
    /// Rejects options that upstream would reject or that mean nothing.
    pub fn validate(&self) -> Result<(), AnalyzeError> {
        let bad = |m: String| Err(AnalyzeError::InvalidOptions(m));
        if self.steps.is_empty() {
            return bad("no steps given".into());
        }
        if !BPM_RANGE.contains(&self.min_bpm) || !BPM_RANGE.contains(&self.max_bpm) {
            return bad(format!(
                "min_bpm and max_bpm must be within 40..=300 (got {} and {})",
                self.min_bpm, self.max_bpm
            ));
        }
        if self.min_bpm >= self.max_bpm {
            return bad(format!(
                "min_bpm must be below max_bpm (got {} and {})",
                self.min_bpm, self.max_bpm
            ));
        }
        if !self.max_analysis_secs.is_finite() || self.max_analysis_secs <= 0.0 {
            return bad(format!(
                "max_analysis_secs must be finite and above 0 (got {})",
                self.max_analysis_secs
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(s: &str) -> Vec<Step> {
        s.parse::<StepSet>().unwrap().iter().collect()
    }

    #[test]
    fn parses_lists_aliases_and_all() {
        assert_eq!(steps("bpm,key"), [Step::Bpm, Step::Key]);
        assert_eq!(steps("grid"), [Step::Bpm]);
        assert_eq!(steps(" Key , waveform "), [Step::Key, Step::Waveform]);
        assert_eq!(steps("all"), Step::ALL);
        assert_eq!(steps("key,bpm,key"), [Step::Bpm, Step::Key]);
    }

    #[test]
    fn rejects_unknown_empty_and_stub_steps() {
        assert!(
            matches!("tempo".parse::<StepSet>(), Err(AnalyzeError::UnknownStep(s)) if s == "tempo")
        );
        assert!(matches!(
            "".parse::<StepSet>(),
            Err(AnalyzeError::InvalidOptions(_))
        ));
        assert!(matches!(
            " , ".parse::<StepSet>(),
            Err(AnalyzeError::InvalidOptions(_))
        ));
        for name in ["phrase", "vocal"] {
            match name.parse::<StepSet>() {
                Err(AnalyzeError::UnavailableStep { step, reason }) => {
                    assert_eq!(step, name);
                    assert!(reason.contains(crate::UPSTREAM_TAG), "{reason}");
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(matches!(
            "bpm,phrase".parse::<StepSet>(),
            Err(AnalyzeError::UnavailableStep { .. })
        ));
    }

    #[test]
    fn display_round_trips() {
        let set: StepSet = "waveform,bpm".parse().unwrap();
        assert_eq!(set.to_string(), "bpm,waveform");
        assert_eq!(set.to_string().parse::<StepSet>().unwrap(), set);
        assert_eq!(StepSet::all().to_string(), "bpm,key,waveform");
    }

    #[test]
    fn preset_parses_and_defaults() {
        assert_eq!("rbxport".parse::<Preset>().unwrap(), Preset::Rbxport);
        assert_eq!("Rekordbox".parse::<Preset>().unwrap(), Preset::Rekordbox);
        assert!("other".parse::<Preset>().is_err());
        assert_eq!(Preset::default(), Preset::Rekordbox);
    }

    #[test]
    fn defaults() {
        let o = AnalyzeOptions::default();
        assert_eq!(o.steps.to_string(), "bpm,key");
        assert_eq!(o.preset, Preset::Rekordbox);
        assert!((o.min_bpm - 70.0).abs() < f64::EPSILON);
        assert!((o.max_bpm - 180.0).abs() < f64::EPSILON);
        assert!(o.high_precision);
        assert!((o.max_analysis_secs - 1800.0).abs() < f64::EPSILON);
        assert!(o.include_beats);
        assert!(!o.waveform_detail);
        assert!(o.validate().is_ok());
    }

    fn with(f: impl FnOnce(&mut AnalyzeOptions)) -> Result<(), AnalyzeError> {
        let mut o = AnalyzeOptions::default();
        f(&mut o);
        o.validate()
    }

    #[test]
    fn validate_bounds() {
        assert!(with(|o| {
            o.min_bpm = 40.0;
            o.max_bpm = 300.0;
        })
        .is_ok());
        assert!(with(|o| o.min_bpm = 39.9).is_err());
        assert!(with(|o| o.max_bpm = 300.1).is_err());
        assert!(with(|o| {
            o.min_bpm = 120.0;
            o.max_bpm = 120.0;
        })
        .is_err());
        assert!(with(|o| {
            o.min_bpm = 150.0;
            o.max_bpm = 100.0;
        })
        .is_err());
        assert!(with(|o| o.min_bpm = f64::NAN).is_err());
        assert!(with(|o| o.max_analysis_secs = 0.0).is_err());
        assert!(with(|o| o.max_analysis_secs = -1.0).is_err());
        assert!(with(|o| o.max_analysis_secs = f64::INFINITY).is_err());
        assert!(with(|o| o.max_analysis_secs = f64::NAN).is_err());
        assert!(with(|o| o.max_analysis_secs = 0.5).is_ok());
        assert!(with(|o| o.steps = StepSet::from_iter([])).is_err());
    }

    #[test]
    fn serde_uses_snake_case() {
        let json = serde_json::to_value(AnalyzeOptions::default()).unwrap();
        assert_eq!(json["preset"], "rekordbox");
        assert_eq!(json["steps"], serde_json::json!(["bpm", "key"]));
        let back: AnalyzeOptions = serde_json::from_value(json).unwrap();
        assert_eq!(back, AnalyzeOptions::default());
    }
}
