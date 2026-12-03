//! Runs the SDK over corpus files.

use std::path::Path;

use rbx_sdk::{AnalyzeOptions, FileOutcome};

use crate::corpus::local_path;
use crate::files::{BaselineResult, Fingerprint};
use crate::fsutil;

/// Analyses `rel_paths` (relative to `root`) one after another. Each result
/// carries the file's fingerprint as it was just before the analysis, and an
/// outcome whose `path` is the relative path (golden files name no absolute
/// location).
pub fn analyze(
    root: &Path,
    rel_paths: &[&str],
    options: &AnalyzeOptions,
    what: &str,
) -> Vec<(String, BaselineResult)> {
    let locals: Vec<_> = rel_paths.iter().map(|p| local_path(root, p)).collect();
    let prints: Vec<_> = locals.iter().map(|p| fsutil::fingerprint(p)).collect();
    let total = rel_paths.len();
    rbx_sdk::analyze_files(&locals, options)
        .zip(rel_paths.iter().zip(prints))
        .enumerate()
        .map(|(i, (mut outcome, (rel, print)))| {
            eprintln!("{what} [{}/{total}] {rel}", i + 1);
            match &mut outcome {
                FileOutcome::Analyzed(a) => a.path = (*rel).to_string(),
                FileOutcome::Failed(f) => f.path = (*rel).to_string(),
            }
            (
                (*rel).to_string(),
                BaselineResult {
                    fingerprint: print.unwrap_or(Fingerprint {
                        size: 0,
                        mtime_ns: 0,
                    }),
                    outcome,
                },
            )
        })
        .collect()
}
