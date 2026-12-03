//! The read-only walk: folders in name order, hidden entries skipped, symlinks
//! reported and never followed. Nothing is created, renamed or changed.

use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::tags::probe::{format_of, probe_file, probe_folder, ProbeFile, ProbeFolder, Runner};

/// What the walk found.
#[derive(Debug, Default)]
pub struct Walked {
    pub files: Vec<ProbeFile>,
    pub folders: Vec<ProbeFolder>,
    pub symlinks: Vec<String>,
    pub non_audio_files: usize,
    pub stale_tagwrite_temps: usize,
    /// `max_files` stopped the walk.
    pub truncated: bool,
    /// Entries the walk could not list, as `path: error`.
    pub unreadable: Vec<String>,
}

/// A leftover temp file of the tag writer (its names are always lower case).
#[allow(clippy::case_sensitive_file_extension_comparisons)]
fn is_tagwrite_temp(name: &str) -> bool {
    name.starts_with(".rbx-tagwrite-") && name.ends_with(".tmp")
}

fn relative(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    if rel.as_os_str().is_empty() {
        ".".into()
    } else {
        rel.to_string_lossy().replace('\\', "/")
    }
}

/// Walks `root`, probing every audio file and every folder. `max_files` caps
/// the number of audio files probed.
#[must_use]
pub fn walk(root: &Path, runner: &Runner, max_files: Option<usize>) -> Walked {
    let mut out = Walked::default();
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut folder = probe_folder(&dir);
        folder.path = relative(root, &dir);
        out.folders.push(folder);

        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                out.unreadable
                    .push(format!("{}: {e}", relative(root, &dir)));
                continue;
            }
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        let mut subdirs = Vec::new();
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                out.unreadable
                    .push(format!("{}: no file type", relative(root, &path)));
                continue;
            };
            if kind.is_symlink() {
                out.symlinks.push(relative(root, &path));
            } else if name.starts_with('.') {
                if kind.is_file() && is_tagwrite_temp(&name) {
                    out.stale_tagwrite_temps += 1;
                }
            } else if kind.is_dir() {
                subdirs.push(path);
            } else if kind.is_file() {
                if format_of(&path).is_none() {
                    out.non_audio_files += 1;
                } else if max_files.is_some_and(|max| out.files.len() >= max) {
                    out.truncated = true;
                } else {
                    let mut probed = probe_file(&path, runner);
                    probed.path = relative(root, &path);
                    out.files.push(probed);
                }
            }
        }
        // Depth first, in name order: the stack pops the last pushed first.
        subdirs.reverse();
        stack.extend(subdirs);
    }
    out
}
