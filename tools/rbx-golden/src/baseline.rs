//! `baseline`: analyse the corpus at the built pin, for each option set.

use std::path::{Path, PathBuf};

use rbx_sdk::{SDK_VERSION, UPSTREAM_TAG};

use crate::args::{self, Args};
use crate::corpus;
use crate::files::Baseline;
use crate::{exit, fsutil, runner, sets};

pub fn baseline_path(golden_dir: &Path, upstream_tag: &str, set: &str) -> PathBuf {
    golden_dir
        .join("baselines")
        .join(upstream_tag)
        .join(format!("{set}.json"))
}

pub fn load(path: &Path) -> Result<Baseline, String> {
    if !path.is_file() {
        return Err(format!(
            "no baseline at {} (run the `baseline` command first)",
            path.display()
        ));
    }
    let b: Baseline = fsutil::read_json(path)?;
    if b.version != 1 {
        return Err(format!(
            "unsupported baseline version {} in {}",
            b.version,
            path.display()
        ));
    }
    Ok(b)
}

pub fn run(args: &Args) -> Result<u8, String> {
    let root = args::audio_root()?;
    let golden = args::golden_dir();
    let corpus = corpus::load(&golden)?;
    let chosen = sets::select(args.set.as_deref())?;
    // Check every target before analysing anything.
    for set in &chosen {
        let target = baseline_path(&golden, UPSTREAM_TAG, set);
        if target.exists() && !args.force {
            return Err(format!(
                "{} exists; pass --force to overwrite it",
                target.display()
            ));
        }
    }
    let rel: Vec<&str> = corpus.entries.iter().map(|e| e.path.as_str()).collect();
    for set in chosen {
        let Some(options) = sets::options(set) else {
            continue;
        };
        let results = runner::analyze(&root, &rel, &options, &format!("baseline {set}"));
        let n = results.len();
        let doc = Baseline {
            version: 1,
            sdk_version: SDK_VERSION.to_string(),
            upstream_tag: UPSTREAM_TAG.to_string(),
            set: set.to_string(),
            options,
            created: fsutil::now_iso(),
            results: results.into_iter().collect(),
        };
        let target = baseline_path(&golden, UPSTREAM_TAG, set);
        fsutil::write_json(&target, &doc)?;
        println!("baseline {set}: {n} files -> {}", target.display());
    }
    Ok(exit::OK)
}
