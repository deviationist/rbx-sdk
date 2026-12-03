//! `compare`: the current build against a baseline, field by field.

use std::collections::BTreeMap;
use std::path::Path;

use rbx_sdk::{SDK_VERSION, UPSTREAM_TAG};
use serde::Serialize;

use crate::args::{self, Args};
use crate::files::{Baseline, Corpus};
use crate::tolerance::{self, Diff};
use crate::{baseline, corpus, exit, fsutil, library, runner, sets};

#[derive(Debug, Serialize)]
pub struct Report {
    pub version: u32,
    pub command: &'static str,
    pub label: String,
    pub created: String,
    pub sdk_version: &'static str,
    pub upstream_tag: &'static str,
    pub sets: Vec<SetReport>,
    /// Sets left out because they have no baseline file (only the library
    /// set can be: it is optional). Not part of the verdict.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub not_baselined: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct SetReport {
    pub set: String,
    /// Set when the set could not be compared at all (exit 30).
    pub error: Option<String>,
    pub baseline_file: String,
    pub compared: usize,
    /// Replaced, retagged or removed since the baseline; left out of the verdict.
    pub changed_on_disk: Vec<Listed>,
    /// In the corpus but not in the baseline; left out of the verdict.
    pub not_in_baseline: Vec<String>,
    pub changed: Vec<FileChange>,
    /// Field name to the number of files outside tolerance.
    pub field_summary: BTreeMap<String, usize>,
}

#[derive(Debug, Serialize)]
pub struct Listed {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Serialize)]
pub struct FileChange {
    pub path: String,
    pub diffs: Vec<Diff>,
}

/// What each corpus file is, before any analysis.
#[derive(Debug, PartialEq, Eq)]
pub enum Standing {
    Comparable,
    ChangedOnDisk(String),
    NotInBaseline,
}

/// Decides, from fingerprints alone, whether a corpus file can be compared.
pub fn standing(
    entry_path: &str,
    baseline: &Baseline,
    now: Option<crate::files::Fingerprint>,
) -> Standing {
    let Some(base) = baseline.results.get(entry_path) else {
        return Standing::NotInBaseline;
    };
    match now {
        None => Standing::ChangedOnDisk("missing on disk".into()),
        Some(n) if n != base.fingerprint => Standing::ChangedOnDisk(format!(
            "size {} -> {}, mtime_ns {} -> {}",
            base.fingerprint.size, n.size, base.fingerprint.mtime_ns, n.mtime_ns
        )),
        Some(_) => Standing::Comparable,
    }
}

fn compare_set(
    set: &str,
    args: &Args,
    golden: &Path,
    root: &Path,
    corpus: &Corpus,
) -> (SetReport, u8) {
    let mut report = SetReport {
        set: set.to_string(),
        ..SetReport::default()
    };
    let path = args.baseline_file.clone().unwrap_or_else(|| {
        baseline::baseline_path(
            golden,
            &fsutil::sanitize_label(args.baseline.as_deref().unwrap_or(UPSTREAM_TAG)),
            set,
        )
    });
    report.baseline_file = path.display().to_string();
    let base = match baseline::load(&path) {
        Ok(b) => b,
        Err(e) => {
            report.error = Some(e);
            return (report, exit::CONFIG);
        }
    };
    if base.set != set {
        report.error = Some(format!(
            "{} is a baseline of set `{}`, but set `{set}` was asked for",
            path.display(),
            base.set
        ));
        return (report, exit::CONFIG);
    }
    let mut comparable: Vec<&str> = Vec::new();
    for entry in &corpus.entries {
        let now = fsutil::fingerprint(&corpus::local_path(root, &entry.path));
        match standing(&entry.path, &base, now) {
            Standing::Comparable => comparable.push(&entry.path),
            Standing::ChangedOnDisk(reason) => report.changed_on_disk.push(Listed {
                path: entry.path.clone(),
                reason,
            }),
            Standing::NotInBaseline => report.not_in_baseline.push(entry.path.clone()),
        }
    }
    report.compared = comparable.len();
    if comparable.is_empty() {
        report.error = Some("no corpus file is comparable".into());
        return (report, exit::CONFIG);
    }
    let Some(options) = sets::options(set) else {
        report.error = Some(format!("unknown set `{set}`"));
        return (report, exit::CONFIG);
    };
    let results = runner::analyze(root, &comparable, &options, &format!("compare {set}"));
    for (rel, cand) in &results {
        let Some(b) = base.results.get(rel) else {
            continue;
        };
        let diffs = tolerance::compare(&b.outcome, &cand.outcome);
        if !diffs.is_empty() {
            for d in &diffs {
                *report.field_summary.entry(d.field.clone()).or_default() += 1;
            }
            report.changed.push(FileChange {
                path: rel.clone(),
                diffs,
            });
        }
    }
    if let Some(out) = &args.results_out {
        let doc = Baseline {
            version: 1,
            sdk_version: SDK_VERSION.to_string(),
            upstream_tag: UPSTREAM_TAG.to_string(),
            set: set.to_string(),
            options,
            created: fsutil::now_iso(),
            results: results.into_iter().collect(),
        };
        if let Err(e) = fsutil::write_json(out, &doc) {
            report.error = Some(e);
            return (report, exit::CONFIG);
        }
    }
    let code = if report.changed.is_empty() {
        exit::OK
    } else {
        exit::CHANGED
    };
    (report, code)
}

fn print_set(r: &SetReport) {
    println!("compare [{}] against {}", r.set, r.baseline_file);
    if let Some(e) = &r.error {
        println!("  cannot compare: {e}");
    } else {
        let unit = if r.set == library::SET {
            "tracks"
        } else {
            "files"
        };
        println!(
            "  compared {} {unit}: {} outside tolerance",
            r.compared,
            r.changed.len()
        );
    }
    for (field, n) in &r.field_summary {
        if r.set == library::SET {
            println!("  {field} changed on {n} entries");
        } else {
            println!("  {field} outside tolerance on {n} of {} files", r.compared);
        }
    }
    for c in &r.changed {
        let fields: Vec<_> = c.diffs.iter().map(|d| d.field.as_str()).collect();
        println!("  CHANGED {}: {}", c.path, fields.join(", "));
        if r.set == library::SET {
            for d in &c.diffs {
                println!("    {}: {}", d.field, d.detail);
            }
        }
    }
    if !r.changed_on_disk.is_empty() {
        println!("  changed on disk since the baseline (not in the verdict):");
        for l in &r.changed_on_disk {
            println!("    {} ({})", l.path, l.reason);
        }
    }
    if !r.not_in_baseline.is_empty() {
        println!("  not in the baseline (not in the verdict):");
        for p in &r.not_in_baseline {
            println!("    {p}");
        }
    }
}

pub fn run(args: &Args) -> Result<u8, String> {
    let golden = args::golden_dir();
    let mut chosen = sets::select(args.set.as_deref())?;
    if chosen.len() > 1 && (args.baseline_file.is_some() || args.results_out.is_some()) {
        return Err("--baseline-file and --results-out name one file: pass --set too".into());
    }
    if args.baseline.is_some() && args.baseline_file.is_some() {
        return Err("--baseline and --baseline-file are alternatives: pass one".into());
    }
    // Without --set the library set joins only when it has a baseline file.
    let mut not_baselined = Vec::new();
    if args.set.is_none() {
        let tag = fsutil::sanitize_label(args.baseline.as_deref().unwrap_or(UPSTREAM_TAG));
        let file = baseline::baseline_path(&golden, &tag, library::SET);
        if file.is_file() {
            chosen.push(library::SET);
        } else {
            println!(
                "compare [{}]: not baselined (no {})",
                library::SET,
                file.display()
            );
            not_baselined.push(library::SET.to_string());
        }
    }
    // The audio and the corpus are for the analysis sets only.
    let analysis = if chosen.iter().any(|s| *s != library::SET) {
        Some((args::audio_root()?, corpus::load(&golden)?))
    } else {
        None
    };
    let mut code = exit::OK;
    let mut reports = Vec::new();
    for set in chosen {
        let (report, set_code) = match (set, &analysis) {
            (library::SET, _) => library::compare(args, &golden),
            (_, Some((root, corpus))) => compare_set(set, args, &golden, root, corpus),
            _ => continue,
        };
        print_set(&report);
        code = worst(code, set_code);
        reports.push(report);
    }
    let label = fsutil::sanitize_label(args.label.as_deref().unwrap_or("local"));
    // With one set named, the set is in the file name, so a run per set with
    // the same label on the same day does not overwrite the other's report.
    let set_part = args
        .set
        .as_deref()
        .map_or_else(String::new, |s| format!("-{s}"));
    let target = golden.join("reports").join(format!(
        "compare-{label}{set_part}-{}.json",
        fsutil::today()
    ));
    let doc = Report {
        version: 1,
        command: "compare",
        label,
        created: fsutil::now_iso(),
        sdk_version: SDK_VERSION,
        upstream_tag: UPSTREAM_TAG,
        sets: reports,
        not_baselined,
    };
    fsutil::write_json(&target, &doc)?;
    println!("report: {}", target.display());
    Ok(code)
}

/// 30 beats 10 beats 0.
fn worst(a: u8, b: u8) -> u8 {
    if a == exit::CONFIG || b == exit::CONFIG {
        exit::CONFIG
    } else {
        a.max(b)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::files::{BaselineResult, Fingerprint};
    use rbx_sdk::{AnalyzeOptions, ErrorInfo, ErrorKind, FileFailure, FileOutcome};

    fn fp(size: u64, mtime_ns: i64) -> Fingerprint {
        Fingerprint { size, mtime_ns }
    }

    fn baseline_with(path: &str, print: Fingerprint) -> Baseline {
        let outcome = FileOutcome::Failed(FileFailure {
            schema_version: 1,
            path: path.into(),
            error: ErrorInfo {
                kind: ErrorKind::Unsupported,
                message: "x".into(),
            },
        });
        Baseline {
            version: 1,
            sdk_version: "x".into(),
            upstream_tag: "v1".into(),
            set: "default".into(),
            options: AnalyzeOptions::default(),
            created: "t".into(),
            results: [(
                path.to_string(),
                BaselineResult {
                    fingerprint: print,
                    outcome,
                },
            )]
            .into_iter()
            .collect(),
        }
    }

    #[test]
    fn matching_fingerprint_is_comparable() {
        let b = baseline_with("a.wav", fp(10, 5));
        assert_eq!(standing("a.wav", &b, Some(fp(10, 5))), Standing::Comparable);
    }

    #[test]
    fn replaced_or_retagged_file_is_changed_on_disk_not_changed() {
        let b = baseline_with("a.wav", fp(10, 5));
        // Retagged: same size, new mtime. Replaced: new size.
        for now in [fp(10, 6), fp(11, 5)] {
            assert!(matches!(
                standing("a.wav", &b, Some(now)),
                Standing::ChangedOnDisk(_)
            ));
        }
        assert!(matches!(
            standing("a.wav", &b, None),
            Standing::ChangedOnDisk(r) if r == "missing on disk"
        ));
    }

    #[test]
    fn corpus_file_missing_from_baseline_is_not_in_baseline() {
        let b = baseline_with("a.wav", fp(10, 5));
        assert_eq!(
            standing("b.wav", &b, Some(fp(1, 1))),
            Standing::NotInBaseline
        );
    }

    #[test]
    fn exit_priority() {
        assert_eq!(worst(exit::OK, exit::CHANGED), exit::CHANGED);
        assert_eq!(worst(exit::CHANGED, exit::CONFIG), exit::CONFIG);
        assert_eq!(worst(exit::CONFIG, exit::OK), exit::CONFIG);
        assert_eq!(worst(exit::OK, exit::OK), exit::OK);
    }
}
