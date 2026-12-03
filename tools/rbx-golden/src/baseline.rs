//! `baseline`: analyse the corpus at the built pin, for each option set, and
//! read the library copy for the library set.

use std::path::{Path, PathBuf};

use rbx_sdk::{SDK_VERSION, UPSTREAM_TAG};

use crate::args::{self, Args};
use crate::corpus;
use crate::files::Baseline;
use crate::{exit, fsutil, library, pathmap, runner, sets};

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

/// A `library.json` under any tag of `baselines/`, if there is one.
fn library_baseline_exists(golden: &Path) -> Option<PathBuf> {
    let tags = std::fs::read_dir(golden.join("baselines")).ok()?;
    let mut found: Vec<PathBuf> = tags
        .filter_map(Result::ok)
        .map(|t| t.path().join(format!("{}.json", library::SET)))
        .filter(|p| p.is_file())
        .collect();
    found.sort();
    found.into_iter().next()
}

pub fn run(args: &Args) -> Result<u8, String> {
    let golden = args::golden_dir();
    let chosen = sets::select(args.set.as_deref())?;
    // Without --set the library set is made when its environment is there.
    let library = match args.set.as_deref() {
        Some(library::SET) => true,
        Some(_) => false,
        None => {
            let set = pathmap::master_db_set();
            if !set {
                // A pin that had a library baseline must not lose it quietly.
                if let Some(existing) = library_baseline_exists(&golden) {
                    return Err(format!(
                        "{} is not set, but {} is a library baseline: set {} (and {}) \
                         to refresh it, or name the sets (--set default, --set rbxport) \
                         to leave the library set out on purpose",
                        pathmap::MASTER_DB,
                        existing.display(),
                        pathmap::MASTER_DB,
                        pathmap::PATH_MAP
                    ));
                }
                println!("library: skipped, {} not set", pathmap::MASTER_DB);
            }
            set
        }
    };
    let analysis: Vec<&str> = chosen.into_iter().filter(|s| *s != library::SET).collect();
    let mut targets: Vec<&str> = analysis.clone();
    if library {
        targets.push(library::SET);
    }
    // Check every target before analysing anything.
    for set in &targets {
        let target = baseline_path(&golden, UPSTREAM_TAG, set);
        if target.exists() && !args.force {
            return Err(format!(
                "{} exists; pass --force to overwrite it",
                target.display()
            ));
        }
    }
    // Read the library first: it is the cheap one to fail.
    let library_doc = if library {
        Some(library::make_baseline()?)
    } else {
        None
    };
    if !analysis.is_empty() {
        let root = args::audio_root()?;
        let corpus = corpus::load(&golden)?;
        let rel: Vec<&str> = corpus.entries.iter().map(|e| e.path.as_str()).collect();
        for set in analysis {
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
    }
    if let Some(doc) = library_doc {
        let target = baseline_path(&golden, UPSTREAM_TAG, library::SET);
        fsutil::write_json(&target, &doc)?;
        println!(
            "baseline library: {} tracks, {} playlists, {} histories -> {}",
            doc.tracks.len(),
            doc.playlists.len(),
            doc.histories.len(),
            target.display()
        );
    }
    Ok(exit::OK)
}
