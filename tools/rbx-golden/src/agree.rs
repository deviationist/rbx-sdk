//! `agree`: how the SDK's current output compares with `reference.json`.
//! Informational: it never fails a build. No `rbl-db` here.

use std::collections::BTreeMap;

use rbx_sdk::{FileOutcome, KeyResult, Mode, StepOutcome, SDK_VERSION, UPSTREAM_TAG};
use serde::Serialize;

use crate::args::{self, Args};
use crate::files::{Reference, ReferenceEntry};
use crate::{corpus, exit, fsutil, runner, sets};

/// BPM agrees within this many BPM (upstream's own scoring tolerance).
const BPM_TOLERANCE: f64 = 0.05;
/// Half and double compare two values that each carry the error, so twice that.
const BPM_RELATED_TOLERANCE: f64 = 2.0 * BPM_TOLERANCE;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BpmClass {
    Agree,
    /// The SDK's BPM is half the reference's.
    Half,
    /// The SDK's BPM is double the reference's.
    Double,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyClass {
    Exact,
    /// Same Camelot number, other letter (major and its relative minor).
    Relative,
    /// Camelot number plus or minus one, same letter.
    Adjacent,
    /// Same tonic, other mode.
    Parallel,
    Other,
}

pub fn score_bpm(sdk: f64, reference_x100: u32) -> BpmClass {
    let r = f64::from(reference_x100) / 100.0;
    if (sdk - r).abs() <= BPM_TOLERANCE {
        BpmClass::Agree
    } else if (sdk * 2.0 - r).abs() <= BPM_RELATED_TOLERANCE {
        BpmClass::Half
    } else if (sdk - r * 2.0).abs() <= BPM_RELATED_TOLERANCE {
        BpmClass::Double
    } else {
        BpmClass::Other
    }
}

/// A rekordbox key name (`Am`, `F#`, `Ebm`) as tonic pitch class and minor flag.
pub fn parse_key(name: &str) -> Option<(u8, bool)> {
    let mut chars = name.trim().chars();
    let mut pc: i32 = match chars.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut rest: String = chars.collect();
    if let Some(r) = rest.strip_prefix('#') {
        pc += 1;
        rest = r.to_string();
    } else if let Some(r) = rest.strip_prefix('b') {
        pc -= 1;
        rest = r.to_string();
    }
    let minor = match rest.as_str() {
        "" => false,
        "m" => true,
        _ => return None,
    };
    Some((u8::try_from(pc.rem_euclid(12)).ok()?, minor))
}

/// Camelot number (1..=12) of a key.
fn camelot_number(pc: u8, minor: bool) -> u8 {
    // Major: C is 8B and each fifth up adds one. Minor: its relative major.
    let major_pc = if minor { (pc + 3) % 12 } else { pc };
    (major_pc * 7 % 12 + 7) % 12 + 1
}

pub fn score_key(sdk_tonic: u8, sdk_minor: bool, reference: &str) -> Option<KeyClass> {
    let (rt, rm) = parse_key(reference)?;
    let (sn, rn) = (camelot_number(sdk_tonic, sdk_minor), camelot_number(rt, rm));
    Some(if (sdk_tonic, sdk_minor) == (rt, rm) {
        KeyClass::Exact
    } else if sn == rn {
        KeyClass::Relative
    } else if sdk_minor == rm && (sn % 12 + 1 == rn || rn % 12 + 1 == sn) {
        KeyClass::Adjacent
    } else if sdk_tonic == rt {
        KeyClass::Parallel
    } else {
        KeyClass::Other
    })
}

#[derive(Debug, Default, Serialize)]
struct Counts {
    agree: usize,
    half: usize,
    double: usize,
    other: usize,
    exact: usize,
    relative: usize,
    adjacent: usize,
    parallel: usize,
    key_other: usize,
    /// Matched files with no usable value on one side.
    bpm_not_scored: usize,
    key_not_scored: usize,
}

#[derive(Debug, Serialize)]
struct Row {
    sdk_bpm: Option<f64>,
    reference_bpm_x100: Option<u32>,
    bpm: Option<BpmClass>,
    sdk_key: Option<String>,
    reference_key: Option<String>,
    key: Option<KeyClass>,
}

#[derive(Debug, Serialize)]
struct Report {
    version: u32,
    command: &'static str,
    label: String,
    created: String,
    sdk_version: &'static str,
    upstream_tag: &'static str,
    scored_files: usize,
    unmatched_in_reference: usize,
    counts: Counts,
    files: BTreeMap<String, Row>,
}

fn tally(c: &mut Counts, bpm: Option<BpmClass>, key: Option<KeyClass>) {
    match bpm {
        Some(BpmClass::Agree) => c.agree += 1,
        Some(BpmClass::Half) => c.half += 1,
        Some(BpmClass::Double) => c.double += 1,
        Some(BpmClass::Other) => c.other += 1,
        None => c.bpm_not_scored += 1,
    }
    match key {
        Some(KeyClass::Exact) => c.exact += 1,
        Some(KeyClass::Relative) => c.relative += 1,
        Some(KeyClass::Adjacent) => c.adjacent += 1,
        Some(KeyClass::Parallel) => c.parallel += 1,
        Some(KeyClass::Other) => c.key_other += 1,
        None => c.key_not_scored += 1,
    }
}

pub fn run(args: &Args) -> Result<u8, String> {
    let root = args::audio_root()?;
    let golden = args::golden_dir();
    let ref_path = golden.join("reference.json");
    if !ref_path.is_file() {
        return Err(format!(
            "no reference at {} (run the `reference` command first)",
            ref_path.display()
        ));
    }
    let reference: Reference = fsutil::read_json(&ref_path)?;
    let corpus = corpus::load(&golden)?;

    let matched: Vec<(&str, Option<u32>, Option<&str>)> = corpus
        .entries
        .iter()
        .filter_map(|e| match reference.entries.get(&e.path) {
            Some(ReferenceEntry::Matched { bpm_x100, key, .. }) => {
                Some((e.path.as_str(), *bpm_x100, key.as_deref()))
            }
            _ => None,
        })
        .collect();
    let unmatched = corpus.entries.len() - matched.len();
    if matched.is_empty() {
        return Err("the reference matched no corpus file".into());
    }

    // Only bpm and key are scored, so the waveform is not computed.
    let mut options = sets::options("default").ok_or("no default option set")?;
    options.steps = "bpm,key".parse().map_err(|e| format!("{e}"))?;
    let rel: Vec<&str> = matched.iter().map(|m| m.0).collect();
    let results = runner::analyze(&root, &rel, &options, "agree");

    let mut counts = Counts::default();
    let mut files = BTreeMap::new();
    for ((path, ref_bpm, ref_key), (_, result)) in matched.iter().zip(results) {
        let (sdk_bpm, sdk_key) = match &result.outcome {
            FileOutcome::Analyzed(a) => (
                match &a.bpm {
                    Some(StepOutcome::Ok(g)) => Some(g.bpm),
                    _ => None,
                },
                match &a.key {
                    Some(StepOutcome::Ok(k)) => Some(k.clone()),
                    _ => None,
                },
            ),
            FileOutcome::Failed(_) => (None, None),
        };
        let bpm = match (sdk_bpm, ref_bpm) {
            (Some(s), Some(r)) if *r > 0 => Some(score_bpm(s, *r)),
            _ => None,
        };
        let key = match (&sdk_key, ref_key) {
            (Some(KeyResult { tonic, mode, .. }), Some(r)) => {
                score_key(*tonic, *mode == Mode::Minor, r)
            }
            _ => None,
        };
        tally(&mut counts, bpm, key);
        files.insert(
            (*path).to_string(),
            Row {
                sdk_bpm,
                reference_bpm_x100: *ref_bpm,
                bpm,
                sdk_key: sdk_key.map(|k| k.name),
                reference_key: ref_key.map(str::to_string),
                key,
            },
        );
    }

    let c = &counts;
    println!(
        "agree: {} files scored ({unmatched} corpus files have no reference match)",
        files.len()
    );
    println!(
        "  bpm: {} agree, {} half, {} double, {} other, {} not scored",
        c.agree, c.half, c.double, c.other, c.bpm_not_scored
    );
    println!(
        "  key: {} exact, {} relative, {} adjacent, {} parallel, {} other, {} not scored",
        c.exact, c.relative, c.adjacent, c.parallel, c.key_other, c.key_not_scored
    );
    let label = fsutil::sanitize_label(args.label.as_deref().unwrap_or("local"));
    let target = golden
        .join("reports")
        .join(format!("agree-{label}-{}.json", fsutil::today()));
    let report = Report {
        version: 1,
        command: "agree",
        label,
        created: fsutil::now_iso(),
        sdk_version: SDK_VERSION,
        upstream_tag: UPSTREAM_TAG,
        scored_files: files.len(),
        unmatched_in_reference: unmatched,
        counts,
        files,
    };
    fsutil::write_json(&target, &report)?;
    println!("report: {}", target.display());
    Ok(exit::OK)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn bpm_table() {
        use BpmClass::{Agree, Double, Half, Other};
        let table = [
            (128.0, 12800, Agree),
            (128.04, 12800, Agree),
            (127.96, 12800, Agree),
            (128.06, 12800, Other),
            (64.0, 12800, Half),
            (64.04, 12800, Half),
            (256.0, 12800, Double),
            (255.96, 12800, Double),
            (100.0, 12800, Other),
            (85.33, 12800, Other),
        ];
        for (sdk, r, want) in table {
            assert_eq!(score_bpm(sdk, r), want, "sdk {sdk} vs {r}");
        }
    }

    #[test]
    fn parses_key_names() {
        assert_eq!(parse_key("C"), Some((0, false)));
        assert_eq!(parse_key("Am"), Some((9, true)));
        assert_eq!(parse_key("F#"), Some((6, false)));
        assert_eq!(parse_key("Ebm"), Some((3, true)));
        assert_eq!(parse_key("Db"), Some((1, false)));
        assert_eq!(parse_key("Cb"), Some((11, false)));
        assert_eq!(parse_key(""), None);
        assert_eq!(parse_key("H"), None);
        assert_eq!(parse_key("Amaj"), None);
    }

    #[test]
    fn camelot_numbers_match_the_wheel() {
        // 8B C, 8A Am, 9B G, 5A Cm, 2A Ebm, 12B E, 1A Abm.
        assert_eq!(camelot_number(0, false), 8);
        assert_eq!(camelot_number(9, true), 8);
        assert_eq!(camelot_number(7, false), 9);
        assert_eq!(camelot_number(0, true), 5);
        assert_eq!(camelot_number(3, true), 2);
        assert_eq!(camelot_number(4, false), 12);
        assert_eq!(camelot_number(8, true), 1);
    }

    #[test]
    fn key_table() {
        use KeyClass::{Adjacent, Exact, Other, Parallel, Relative};
        // (sdk tonic, sdk minor, reference name, class)
        let table = [
            (9, true, "Am", Exact),
            (6, false, "Gb", Exact),
            (9, true, "C", Relative),
            (0, false, "Am", Relative),
            (9, true, "Em", Adjacent),
            (9, true, "Dm", Adjacent),
            (0, false, "G", Adjacent),
            (0, false, "F", Adjacent),
            (11, false, "Gb", Adjacent),
            (9, true, "A", Parallel),
            (0, false, "Cm", Parallel),
            (0, false, "D", Other),
            (9, true, "Bm", Other),
            (9, true, "C#", Other),
        ];
        for (tonic, minor, name, want) in table {
            assert_eq!(
                score_key(tonic, minor, name),
                Some(want),
                "{tonic} {minor} vs {name}"
            );
        }
        assert_eq!(score_key(0, false, "nonsense"), None);
    }
}
