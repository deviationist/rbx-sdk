//! The read-only walk: folders in name order, hidden entries skipped, symlinks
//! reported and never followed. Nothing is created, renamed or changed. Each
//! entry goes to a [`Sink`] as it is found, so nothing is held in memory.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rbx_sdk::tags::probe::{
    format_of, probe_file_with, probe_folder_as, ProbeFile, ProbeFolder, ProbeOptions, Runner,
};

/// Where the walk puts what it finds. A write error stops the walk.
pub trait Sink {
    fn folder(&mut self, folder: &ProbeFolder) -> io::Result<()>;
    fn file(&mut self, file: &ProbeFile) -> io::Result<()>;
    fn symlink(&mut self, path: &str) -> io::Result<()>;
    fn unreadable(&mut self, message: &str) -> io::Result<()>;
    fn non_audio(&mut self);
    fn stale_temp(&mut self);
}

/// What the walk is asked to do.
pub struct Settings<'a> {
    pub runner: &'a Runner,
    pub options: ProbeOptions,
    /// Stop after this many audio files.
    pub max_files: Option<usize>,
    /// Device and inode of the report file: never probed, in case it ends up
    /// in the tree by a path the up-front check could not see.
    pub skip: Option<(u64, u64)>,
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

/// Walks `root`, probing every audio file and every folder. Returns whether
/// `max_files` stopped the walk.
///
/// # Errors
///
/// A write error from the sink.
pub fn walk(root: &Path, settings: &Settings<'_>, sink: &mut dyn Sink) -> io::Result<bool> {
    let mut truncated = false;
    let mut probed = 0usize;
    let mut stack: Vec<PathBuf> = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut folder = probe_folder_as(&dir, settings.runner);
        folder.path = relative(root, &dir);
        sink.folder(&folder)?;

        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                sink.unreadable(&format!("{}: {e}", relative(root, &dir)))?;
                continue;
            }
        };
        let mut listed = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => listed.push(entry),
                Err(e) => sink.unreadable(&format!("{}: {e}", relative(root, &dir)))?,
            }
        }
        listed.sort_by_key(fs::DirEntry::file_name);
        let mut subdirs = Vec::new();
        for entry in listed {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            let kind = match entry.file_type() {
                Ok(kind) => kind,
                Err(e) => {
                    sink.unreadable(&format!("{}: {e}", relative(root, &path)))?;
                    continue;
                }
            };
            if kind.is_symlink() {
                sink.symlink(&relative(root, &path))?;
            } else if name.starts_with('.') {
                if kind.is_file() && is_tagwrite_temp(&name) {
                    sink.stale_temp();
                }
            } else if kind.is_dir() {
                subdirs.push(path);
            } else if kind.is_file() {
                if format_of(&path).is_none() {
                    sink.non_audio();
                    continue;
                }
                if let (Some(skip), Ok(meta)) = (settings.skip, fs::symlink_metadata(&path)) {
                    if (meta.dev(), meta.ino()) == skip {
                        sink.unreadable(&format!(
                            "{}: this is the report file; not probed",
                            relative(root, &path)
                        ))?;
                        continue;
                    }
                }
                if settings.max_files.is_some_and(|max| probed >= max) {
                    truncated = true;
                    continue;
                }
                let mut file = probe_file_with(&path, settings.runner, &settings.options);
                file.path = relative(root, &path);
                probed += 1;
                sink.file(&file)?;
            }
        }
        // Depth first, in name order: the stack pops the last pushed first.
        subdirs.reverse();
        stack.extend(subdirs);
    }
    Ok(truncated)
}
