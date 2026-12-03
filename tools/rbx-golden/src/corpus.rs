//! `corpus`: scan the audio root and freeze a list with a fingerprint per file.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::args::{self, Args};
use crate::files::{Corpus, CorpusEntry};
use crate::fsutil;

/// What upstream decodes (the same list its import and explorer use).
const EXTENSIONS: [&str; 9] = [
    "mp3", "m4a", "aac", "flac", "wav", "aiff", "aif", "ogg", "opus",
];

pub fn corpus_path(golden_dir: &Path) -> PathBuf {
    golden_dir.join("corpus.json")
}

pub fn load(golden_dir: &Path) -> Result<Corpus, String> {
    let path = corpus_path(golden_dir);
    if !path.is_file() {
        return Err(format!(
            "no corpus at {} (run the `corpus` command first)",
            path.display()
        ));
    }
    let corpus: Corpus = fsutil::read_json(&path)?;
    if corpus.version != 1 {
        return Err(format!("unsupported corpus version {}", corpus.version));
    }
    Ok(corpus)
}

/// The local path of a corpus entry.
pub fn local_path(root: &Path, entry_path: &str) -> PathBuf {
    root.join(entry_path)
}

fn has_audio_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Every audio file under `root`, sorted, as `/`-separated relative paths.
fn scan(root: &Path) -> Result<Vec<CorpusEntry>, String> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let read = fs::read_dir(&dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
        for item in read {
            let item = item.map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
            let path = item.path();
            let Ok(kind) = item.file_type() else { continue };
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file() && has_audio_extension(&path) {
                let Some(fp) = fsutil::fingerprint(&path) else {
                    continue;
                };
                let Ok(rel) = path.strip_prefix(root) else {
                    continue;
                };
                let rel = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push(CorpusEntry {
                    path: rel,
                    size: fp.size,
                    mtime_ns: fp.mtime_ns,
                    content_id: None,
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

pub fn run(args: &Args) -> Result<u8, String> {
    let root = args::audio_root()?;
    let golden = args::golden_dir();
    let target = corpus_path(&golden);
    if target.exists() && !args.force {
        return Err(format!(
            "{} exists; pass --force to overwrite it",
            target.display()
        ));
    }
    let mut entries = scan(&root)?;
    if entries.is_empty() {
        return Err(format!("no audio files under {}", root.display()));
    }
    // A forced rescan keeps the content_id overrides already typed in.
    if target.is_file() {
        if let Ok(old) = fsutil::read_json::<Corpus>(&target) {
            let ids: BTreeMap<String, String> = old
                .entries
                .into_iter()
                .filter_map(|e| e.content_id.map(|id| (e.path, id)))
                .collect();
            for e in &mut entries {
                e.content_id = ids.get(&e.path).cloned();
            }
        }
    }
    let n = entries.len();
    fsutil::write_json(
        &target,
        &Corpus {
            version: 1,
            entries,
        },
    )?;
    println!("corpus: {n} files -> {}", target.display());
    Ok(crate::exit::OK)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_audio_only_sorted_with_relative_paths() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("b/c")).unwrap();
        fs::write(dir.path().join("b/c/two.FLAC"), b"xx").unwrap();
        fs::write(dir.path().join("a.wav"), b"x").unwrap();
        fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        let entries = scan(dir.path()).unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(names, ["a.wav", "b/c/two.FLAC"]);
        assert_eq!(entries[1].size, 2);
    }
}
