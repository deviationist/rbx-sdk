//! The path check: which library prefixes the path map covers, and whether
//! the mapped files are there. Stat only: no file or folder is opened.
//!
//! The rules are in `docs/library.md` (*Path check*). The shape of the code:
//!
//! - [`check_paths`] reads every track's id and library path from the index
//!   and hands them to [`report`] with the real stat ([`fs_stat`]).
//! - [`report`] sorts the tracks (no path, mapped under a pair, unmapped
//!   under a prefix) and, when asked to, checks each pair's files
//!   ([`check_pair`]). It is generic over the stat call, its only way to the
//!   file system, so the unit tests below drive the classification, the
//!   mount points, the stop rule and the stat count with a fake.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::io;

use super::copy::LibraryCopy;
use super::model::{
    FileCounts, FileExample, LibraryProvenance, PairReport, PathCheckOptions, PathReport,
    PathState, SharedLocalPath, TrackPath, UnmappedPrefix,
};
use super::open::guard;
use crate::error::LibraryError;
use crate::path_map::{normalize, PathMap};
use crate::version::LIBRARY_SCHEMA_VERSION;

/// [`LibraryCopy::check_paths`].
pub(super) fn check_paths(
    copy: &LibraryCopy,
    options: &PathCheckOptions,
) -> Result<PathReport, LibraryError> {
    options.validate()?;
    guard("the path check", || {
        let index = &copy.index;
        // Collection order: the index's rows.
        let rows: Vec<(String, &str)> = (0..index.len())
            .map(|at| (index.ids[at].to_string(), index.folder_path.get(at)))
            .collect();
        report(
            &copy.source,
            &copy.options.path_map,
            &rows,
            options,
            fs_stat,
        )
    })
}

/// What a path is, as far as the check tells kinds apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Folder,
    /// A regular file.
    File,
    /// Anything else that exists: a socket, a pipe, a device.
    Other,
}

/// A stat that worked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    kind: Kind,
    /// The id of the device the path is on (`st_dev`); `None` where the
    /// platform has none.
    device: Option<u64>,
}

/// The one call that touches the file system: `std::fs::metadata`. It
/// follows symlinks, so a link is what it points at and a dangling link is
/// not found. Nothing is opened, read or listed.
fn fs_stat(path: &str) -> io::Result<Seen> {
    let meta = std::fs::metadata(path)?;
    let kind = if meta.is_dir() {
        Kind::Folder
    } else if meta.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    Ok(Seen {
        kind,
        device: device(&meta),
    })
}

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)] // `None` is the answer off unix
fn device(meta: &std::fs::Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(meta.dev())
}

#[cfg(not(unix))]
fn device(_: &std::fs::Metadata) -> Option<u64> {
    None
}

/// What one stat said about a path.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Look {
    /// A folder, on this device.
    Folder(Option<u64>),
    /// A regular file.
    File,
    /// Exists, and is neither.
    Other,
    /// Not there, or under something that is not a folder.
    Missing,
    /// The stat failed in a way that is about this one path (permission
    /// denied, a name the system does not take): its message. The check
    /// goes on.
    Denied(String),
    /// The stat failed any other way (a timeout, an I/O error, a stale
    /// handle): its message. The check stops for the pair.
    Failed(String),
}

/// A stat's result as the check reads it.
///
/// Not found is an answer, and so is a failure that is about the one path:
/// permission denied, and a name the system refuses without looking (too
/// long, or with a NUL in it). Any other failure says the file system under
/// the pair is in trouble, so it stops the pair (the stop rule).
fn classify(result: io::Result<Seen>) -> Look {
    use io::ErrorKind as E;
    match result {
        Ok(Seen {
            kind: Kind::Folder,
            device,
        }) => Look::Folder(device),
        Ok(Seen {
            kind: Kind::File, ..
        }) => Look::File,
        Ok(Seen {
            kind: Kind::Other, ..
        }) => Look::Other,
        Err(e) => match e.kind() {
            E::NotFound | E::NotADirectory => Look::Missing,
            E::PermissionDenied | E::InvalidInput | E::InvalidFilename => {
                Look::Denied(e.to_string())
            }
            _ => Look::Failed(e.to_string()),
        },
    }
}

/// The stat call and how often it was made.
struct Stats<S> {
    stat: S,
    calls: usize,
}

impl<S: FnMut(&str) -> io::Result<Seen>> Stats<S> {
    /// What a stat says about `path`. `known` is one pair's memory: within a
    /// pair no path is stat'ed twice (the root is also the folder of the
    /// tracks directly in it; two tracks can share a file).
    fn look(&mut self, known: &mut HashMap<String, Look>, path: &str) -> Look {
        if let Some(look) = known.get(path) {
            return look.clone();
        }
        self.calls += 1;
        let look = classify((self.stat)(path));
        known.insert(path.to_string(), look.clone());
        look
    }
}

/// One mapped track.
struct Mapped<'a> {
    /// Its place in the collection.
    row: usize,
    id: &'a str,
    /// As the library gives it.
    library_path: &'a str,
    /// Through the map: in normal form.
    local_path: String,
}

/// What the check says about one mapped track's file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileState {
    state: PathState,
    /// With `error` only.
    error: Option<String>,
}

impl FileState {
    fn of(state: PathState) -> Self {
        Self { state, error: None }
    }

    fn error(message: String) -> Self {
        Self {
            state: PathState::Error,
            error: Some(message),
        }
    }

    /// A track the check gave up on, after `first` stopped the pair.
    fn not_checked(first: &str) -> Self {
        Self::error(format!("not checked: {first}"))
    }
}

/// One pair, checked: its root and one state per track, in the order given.
struct PairCheck {
    root: PathState,
    root_error: Option<String>,
    mount_point: Option<bool>,
    files: Vec<FileState>,
}

/// The folder that holds `path`, by the path's text (`path` is in normal
/// form and not empty). The root is its own parent, a bare name is in the
/// working directory (`.`), and a climb (`..`) has its parent above it.
fn parent_of(path: &str) -> Cow<'_, str> {
    if path == ".." || path.ends_with("/..") {
        return Cow::Owned(format!("{path}/.."));
    }
    match path.rsplit_once('/') {
        Some(("", _)) => Cow::Borrowed("/"),
        Some((parent, _)) => Cow::Borrowed(parent),
        None => Cow::Borrowed("."),
    }
}

/// The prefix an unmapped path is counted under: the first `depth` folders
/// of its parent folder (`path` is in normal form). A parent with fewer
/// folders is the prefix itself (`/a.mp3` is under `/`); a path with no `/`
/// has no folder, and its prefix is empty.
fn prefix_of(path: &str, depth: usize) -> String {
    let Some((parent, _)) = path.rsplit_once('/') else {
        return String::new();
    };
    let folders: Vec<&str> = parent
        .split('/')
        .filter(|folder| !folder.is_empty())
        .take(depth)
        .collect();
    if path.starts_with('/') {
        format!("/{}", folders.join("/"))
    } else {
        folders.join("/")
    }
}

/// Checks one pair: its root (`root`, the pair's `to` in normal form), then
/// its tracks' files.
///
/// A root that is not a folder settles every track with that one stat: not
/// there, or there and not a folder (no file can exist under it), is
/// `missing`; a failed stat is `error` with the root's message. Only a root
/// that is a folder costs the second stat, of its parent, for `mount_point`.
///
/// The stop rule holds for the parent's stat too: when it fails in a way
/// that stops a pair, no file is stat'ed and every track is `error`,
/// `not checked`. The root stays `present` (its own stat worked) and
/// `root_error` empty (it is the root's own message). A parent that is not
/// there, is not a folder or is denied only leaves `mount_point` unknown.
fn check_pair<S>(root: &str, tracks: &[Mapped<'_>], stats: &mut Stats<S>) -> PairCheck
where
    S: FnMut(&str) -> io::Result<Seen>,
{
    let settled = |root, root_error: Option<String>, file: FileState| PairCheck {
        root,
        root_error,
        mount_point: None,
        files: vec![file; tracks.len()],
    };
    let mut known = HashMap::new();
    // A `to` that names no folder (`.`) is not stat'ed: there is no folder.
    let look = if root.is_empty() {
        Look::Missing
    } else {
        stats.look(&mut known, root)
    };
    let device = match look {
        Look::Folder(device) => device,
        Look::Missing => {
            return settled(PathState::Missing, None, FileState::of(PathState::Missing))
        }
        Look::File | Look::Other => {
            return settled(
                PathState::WrongKind,
                None,
                FileState::of(PathState::Missing),
            )
        }
        Look::Denied(message) | Look::Failed(message) => {
            return settled(
                PathState::Error,
                Some(message.clone()),
                FileState::error(message),
            )
        }
    };
    // Without a device id there is nothing to compare: no stat of the parent.
    let above = device.map(|own| (own, stats.look(&mut known, &parent_of(root))));
    let mount_point = match above {
        Some((own, Look::Folder(Some(above)))) => Some(own != above),
        Some((_, Look::Failed(message))) => {
            return settled(PathState::Present, None, FileState::not_checked(&message))
        }
        _ => None,
    };
    PairCheck {
        root: PathState::Present,
        root_error: None,
        mount_point,
        files: check_files(tracks, &mut known, stats),
    }
}

/// The files of a pair whose root is a folder: one state per track, in the
/// order given.
///
/// The stats are made in path order: folder by folder, each folder once,
/// then its files. A folder that is not there, or is not a folder, settles
/// its files as `missing` with no further stat; one whose stat is denied
/// settles them as `error`. A stat that fails any other way (a folder's or a
/// file's) stops the pair: every track after it is `error`, `not checked`.
fn check_files<S>(
    tracks: &[Mapped<'_>],
    known: &mut HashMap<String, Look>,
    stats: &mut Stats<S>,
) -> Vec<FileState>
where
    S: FnMut(&str) -> io::Result<Seen>,
{
    let mut order: Vec<(Cow<'_, str>, usize)> = tracks
        .iter()
        .enumerate()
        .map(|(at, track)| (parent_of(&track.local_path), at))
        .collect();
    order.sort_by(|a, b| {
        let (folder_a, folder_b): (&str, &str) = (&a.0, &b.0);
        (folder_a, tracks[a.1].local_path.as_str(), a.1).cmp(&(
            folder_b,
            tracks[b.1].local_path.as_str(),
            b.1,
        ))
    });
    let mut files = vec![FileState::of(PathState::Missing); tracks.len()];
    // The message of the stat that stopped the pair.
    let mut stopped: Option<String> = None;
    for folder in order.chunk_by(|a, b| a.0 == b.0) {
        // What the folder alone says about every file in it, if it does.
        let settled = if let Some(first) = &stopped {
            Some(FileState::not_checked(first))
        } else {
            match stats.look(known, &folder[0].0) {
                Look::Folder(_) => None,
                Look::Missing | Look::File | Look::Other => Some(FileState::of(PathState::Missing)),
                Look::Denied(message) => Some(FileState::error(message)),
                Look::Failed(message) => {
                    stopped = Some(message.clone());
                    Some(FileState::error(message))
                }
            }
        };
        for (_, at) in folder {
            files[*at] = if let Some(state) = &settled {
                state.clone()
            } else if let Some(first) = &stopped {
                FileState::not_checked(first)
            } else {
                match stats.look(known, &tracks[*at].local_path) {
                    Look::File => FileState::of(PathState::Present),
                    Look::Folder(_) | Look::Other => FileState::of(PathState::WrongKind),
                    Look::Missing => FileState::of(PathState::Missing),
                    Look::Denied(message) => FileState::error(message),
                    Look::Failed(message) => {
                        stopped = Some(message.clone());
                        FileState::error(message)
                    }
                }
            };
        }
    }
    files
}

/// A pair's tracks counted by state, with up to `examples` per state, in
/// the order given (collection order).
fn file_counts(tracks: &[Mapped<'_>], files: &[FileState], examples: usize) -> FileCounts {
    let mut counts = FileCounts {
        present: 0,
        missing: 0,
        wrong_kind: 0,
        error: 0,
        examples: Vec::new(),
    };
    for (track, file) in tracks.iter().zip(files) {
        let seen = match file.state {
            PathState::Present => &mut counts.present,
            PathState::Missing => &mut counts.missing,
            PathState::WrongKind => &mut counts.wrong_kind,
            PathState::Error => &mut counts.error,
        };
        *seen += 1;
        if *seen <= examples {
            counts.examples.push(FileExample {
                id: track.id.to_string(),
                library_path: track.library_path.to_string(),
                local_path: track.local_path.clone(),
                state: file.state,
                error: file.error.clone(),
            });
        }
    }
    counts
}

/// The unmapped tracks (id and library path, in collection order) by
/// prefix: most tracks first, then by prefix, each with up to `examples`
/// tracks.
fn unmapped_prefixes(unmapped: &[(&str, &str)], options: &PathCheckOptions) -> Vec<UnmappedPrefix> {
    let mut slots: HashMap<String, usize> = HashMap::new();
    let mut prefixes: Vec<UnmappedPrefix> = Vec::new();
    for &(id, library_path) in unmapped {
        let prefix = prefix_of(&normalize(library_path), options.prefix_depth);
        let slot = *slots.entry(prefix).or_insert_with_key(|prefix| {
            prefixes.push(UnmappedPrefix {
                prefix: prefix.clone(),
                tracks: 0,
                examples: Vec::new(),
            });
            prefixes.len() - 1
        });
        let entry = &mut prefixes[slot];
        entry.tracks += 1;
        if entry.examples.len() < options.examples {
            entry.examples.push(TrackPath {
                id: id.to_string(),
                library_path: library_path.to_string(),
            });
        }
    }
    prefixes.sort_by(|a, b| (Reverse(a.tracks), &a.prefix).cmp(&(Reverse(b.tracks), &b.prefix)));
    prefixes
}

/// The local paths that two or more mapped tracks land on: how many there
/// are, and the first `examples` by local path, ids in collection order.
fn shared_local_paths(
    mapped: &[Vec<Mapped<'_>>],
    examples: usize,
) -> (usize, Vec<SharedLocalPath>) {
    let mut by_local: Vec<&Mapped<'_>> = mapped.iter().flatten().collect();
    by_local.sort_by(|a, b| (a.local_path.as_str(), a.row).cmp(&(b.local_path.as_str(), b.row)));
    let shared: Vec<&[&Mapped<'_>]> = by_local
        .chunk_by(|a, b| a.local_path == b.local_path)
        .filter(|tracks| tracks.len() > 1)
        .collect();
    let named = shared
        .iter()
        .take(examples)
        .map(|tracks| SharedLocalPath {
            local_path: tracks[0].local_path.clone(),
            ids: tracks.iter().map(|track| track.id.to_string()).collect(),
        })
        .collect();
    (shared.len(), named)
}

/// The path report of a collection: `rows` are every track's id and library
/// path, in collection order. `stat` is the only access to the file system,
/// and is not called at all when `options.stat_files` is off.
fn report<S>(
    source: &str,
    map: &PathMap,
    rows: &[(String, &str)],
    options: &PathCheckOptions,
    stat: S,
) -> PathReport
where
    S: FnMut(&str) -> io::Result<Seen>,
{
    // One pass, in collection order: no path, mapped under a pair, or
    // unmapped. `MappedPath.pair` counts as `pairs()` does.
    let mut mapped: Vec<Vec<Mapped<'_>>> = map.pairs().map(|_| Vec::new()).collect();
    let mut unmapped: Vec<(&str, &str)> = Vec::new();
    let mut without_path = 0;
    for (row, (id, library_path)) in rows.iter().enumerate() {
        if library_path.is_empty() {
            without_path += 1;
        } else if let Some(to) = map.map_path(library_path) {
            mapped[to.pair].push(Mapped {
                row,
                id,
                library_path,
                local_path: to.path,
            });
        } else {
            unmapped.push((id, library_path));
        }
    }
    let (shared, shared_examples) = shared_local_paths(&mapped, options.examples);

    let mut stats = Stats { stat, calls: 0 };
    let pairs: Vec<PairReport> = map
        .pairs()
        .zip(&mapped)
        .map(|((from, to), tracks)| {
            let checked = options
                .stat_files
                .then(|| check_pair(&normalize(to), tracks, &mut stats));
            let (root, root_error, mount_point, files) = match checked {
                Some(pair) => (
                    Some(pair.root),
                    pair.root_error,
                    pair.mount_point,
                    Some(file_counts(tracks, &pair.files, options.examples)),
                ),
                None => (None, None, None, None),
            };
            PairReport {
                from: from.to_string(),
                to: to.to_string(),
                tracks: tracks.len(),
                root,
                root_error,
                mount_point,
                files,
            }
        })
        .collect();

    let complete = unmapped.is_empty()
        && pairs.iter().all(|pair| {
            pair.files
                .as_ref()
                .is_none_or(|files| files.missing + files.wrong_kind + files.error == 0)
        });
    PathReport {
        schema_version: LIBRARY_SCHEMA_VERSION,
        source: source.to_string(),
        path_map: map.to_string(),
        complete,
        tracks: rows.len(),
        without_path,
        mapped: mapped.iter().map(Vec::len).sum(),
        unmapped: unmapped.len(),
        files_checked: options.stat_files,
        stat_calls: stats.calls,
        pairs,
        unmapped_prefixes: unmapped_prefixes(&unmapped, options),
        shared_local_paths: shared,
        shared_examples,
        provenance: LibraryProvenance::current(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use io::ErrorKind as E;
    use PathState::{Error, Missing, Present, WrongKind};

    /// A file system of the test's making: what each path is, or how its
    /// stat fails. A path it does not name is not found. Every call is kept.
    #[derive(Default)]
    struct Fake {
        entries: HashMap<String, Result<Seen, E>>,
        calls: Vec<String>,
    }

    impl Fake {
        fn with(mut self, path: &str, entry: Result<Seen, E>) -> Self {
            self.entries.insert(path.to_string(), entry);
            self
        }

        /// A folder on device 1.
        fn folder(self, path: &str) -> Self {
            self.folder_on(path, Some(1))
        }

        fn folder_on(self, path: &str, device: Option<u64>) -> Self {
            self.with(
                path,
                Ok(Seen {
                    kind: Kind::Folder,
                    device,
                }),
            )
        }

        fn file(self, path: &str) -> Self {
            self.with(
                path,
                Ok(Seen {
                    kind: Kind::File,
                    device: Some(1),
                }),
            )
        }

        /// Something that is neither a file nor a folder.
        fn other(self, path: &str) -> Self {
            self.with(
                path,
                Ok(Seen {
                    kind: Kind::Other,
                    device: Some(1),
                }),
            )
        }

        fn fails(self, path: &str, kind: E) -> Self {
            self.with(path, Err(kind))
        }

        fn stat(&mut self, path: &str) -> io::Result<Seen> {
            self.calls.push(path.to_string());
            match self.entries.get(path) {
                Some(Ok(seen)) => Ok(*seen),
                Some(Err(kind)) => Err(io::Error::from(*kind)),
                None => Err(io::Error::from(E::NotFound)),
            }
        }
    }

    /// Enough examples to see every track.
    fn every_example() -> PathCheckOptions {
        PathCheckOptions {
            examples: 100,
            ..PathCheckOptions::default()
        }
    }

    fn check(
        map: &str,
        rows: &[(&str, &str)],
        options: &PathCheckOptions,
        fake: &mut Fake,
    ) -> PathReport {
        let map = PathMap::parse(map).unwrap();
        let rows: Vec<(String, &str)> = rows
            .iter()
            .map(|&(id, path)| (id.to_string(), path))
            .collect();
        report("master-copy.db", &map, &rows, options, |path: &str| {
            fake.stat(path)
        })
    }

    /// A pair's examples as (id, state, message).
    fn files_of(report: &PathReport, pair: usize) -> Vec<(&str, PathState, Option<&str>)> {
        report.pairs[pair]
            .files
            .as_ref()
            .unwrap()
            .examples
            .iter()
            .map(|e| (e.id.as_str(), e.state, e.error.as_deref()))
            .collect()
    }

    fn counts_of(report: &PathReport, pair: usize) -> [usize; 4] {
        let files = report.pairs[pair].files.as_ref().unwrap();
        [files.present, files.missing, files.wrong_kind, files.error]
    }

    #[test]
    fn a_stat_is_read_as_the_rules_say() {
        let seen = |kind| {
            Ok(Seen {
                kind,
                device: Some(7),
            })
        };
        assert_eq!(classify(seen(Kind::Folder)), Look::Folder(Some(7)));
        assert_eq!(classify(seen(Kind::File)), Look::File);
        assert_eq!(classify(seen(Kind::Other)), Look::Other);
        // Not there, or under something that is not a folder.
        for kind in [E::NotFound, E::NotADirectory] {
            assert_eq!(classify(Err(kind.into())), Look::Missing, "{kind:?}");
        }
        // About the one path: an error, and the check goes on.
        for kind in [E::PermissionDenied, E::InvalidInput, E::InvalidFilename] {
            let message = io::Error::from(kind).to_string();
            assert_eq!(
                classify(Err(kind.into())),
                Look::Denied(message),
                "{kind:?}"
            );
        }
        // Anything else stops the pair.
        for kind in [
            E::TimedOut,
            E::StaleNetworkFileHandle,
            E::HostUnreachable,
            E::NetworkDown,
            E::ConnectionReset,
            E::Interrupted,
            E::ResourceBusy,
            E::Unsupported,
            E::OutOfMemory,
            E::Other,
        ] {
            let message = io::Error::from(kind).to_string();
            assert_eq!(
                classify(Err(kind.into())),
                Look::Failed(message),
                "{kind:?}"
            );
        }
    }

    /// The same table by the numbers the system gives.
    #[cfg(target_os = "linux")]
    #[test]
    fn os_errors_are_read_as_the_rules_say() {
        let os = |code| classify(Err(io::Error::from_raw_os_error(code)));
        assert_eq!(os(2), Look::Missing, "ENOENT");
        assert_eq!(os(20), Look::Missing, "ENOTDIR");
        assert_eq!(
            os(13),
            Look::Denied("Permission denied (os error 13)".into()),
            "EACCES"
        );
        assert_eq!(
            os(36),
            Look::Denied("File name too long (os error 36)".into()),
            "ENAMETOOLONG"
        );
        for (code, message) in [
            (5, "Input/output error (os error 5)"),
            (110, "Connection timed out (os error 110)"),
            (116, "Stale file handle (os error 116)"),
            (19, "No such device (os error 19)"),
            (40, "Too many levels of symbolic links (os error 40)"),
            (112, "Host is down (os error 112)"),
        ] {
            assert_eq!(os(code), Look::Failed(message.into()), "{code}");
        }
    }

    /// The real stat, on a temp folder.
    #[test]
    fn the_real_stat_tells_kinds_apart() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_str().unwrap();
        let file = format!("{folder}/a.mp3");
        std::fs::write(&file, b"x").unwrap();
        assert!(matches!(
            classify(fs_stat(folder)),
            Look::Folder(device) if device.is_some() == cfg!(unix)
        ));
        assert_eq!(classify(fs_stat(&file)), Look::File);
        assert_eq!(
            classify(fs_stat(&format!("{folder}/none.mp3"))),
            Look::Missing
        );
        // Under a file: not a folder, so not there.
        assert_eq!(classify(fs_stat(&format!("{file}/x.mp3"))), Look::Missing);
        assert_eq!(classify(fs_stat("")), Look::Missing);
        // A name the system refuses without looking.
        assert!(matches!(
            classify(fs_stat(&format!("{folder}/a\0b.mp3"))),
            Look::Denied(_)
        ));
        #[cfg(unix)]
        {
            let long = format!("{folder}/{}.mp3", "n".repeat(300));
            assert!(matches!(classify(fs_stat(&long)), Look::Denied(_)));
            // A link is what it points at; a dangling one is not there.
            let link = |name: &str, to: &str| {
                let at = format!("{folder}/{name}");
                std::os::unix::fs::symlink(to, &at).unwrap();
                classify(fs_stat(&at))
            };
            assert_eq!(link("to-file", &file), Look::File);
            assert!(matches!(link("to-folder", folder), Look::Folder(_)));
            assert_eq!(link("dangling", "nowhere.mp3"), Look::Missing);
        }
    }

    #[test]
    fn parents_and_prefixes_by_text() {
        for (path, parent) in [
            ("/local/music/a.mp3", "/local/music"),
            ("/local", "/"),
            ("/", "/"),
            ("music/a.mp3", "music"),
            ("music", "."),
            ("C:/Music/a.wav", "C:/Music"),
            ("..", "../.."),
            ("../..", "../../.."),
            ("../music", ".."),
        ] {
            assert_eq!(parent_of(path), parent, "{path}");
        }
        for (path, depth, prefix) in [
            ("/Volumes/DRIVE/Music/Artist/a.mp3", 1, "/Volumes"),
            ("/Volumes/DRIVE/Music/Artist/a.mp3", 2, "/Volumes/DRIVE"),
            (
                "/Volumes/DRIVE/Music/Artist/a.mp3",
                3,
                "/Volumes/DRIVE/Music",
            ),
            (
                "/Volumes/DRIVE/Music/Artist/a.mp3",
                9,
                "/Volumes/DRIVE/Music/Artist",
            ),
            ("C:/Music/Juliet/a.wav", 2, "C:/Music"),
            ("C:/Music/Juliet/a.wav", 1, "C:"),
            // Fewer folders than asked for: the parent itself.
            ("/Volumes/a.mp3", 2, "/Volumes"),
            ("/a.mp3", 2, "/"),
            ("/", 2, "/"),
            ("Music/a.mp3", 2, "Music"),
            ("../Music/x/a.mp3", 2, "../Music"),
            // No folder at all.
            ("a.mp3", 2, ""),
            ("", 2, ""),
        ] {
            assert_eq!(prefix_of(path, depth), prefix, "{path} at {depth}");
        }
    }

    #[test]
    fn tracks_are_sorted_into_no_path_mapped_and_unmapped() {
        let rows = [
            ("1", "/lib/a/one.mp3"),
            ("2", ""),
            ("3", "/Volumes/DRIVE/Music/x/three.mp3"),
            ("4", "/lib/b/sub/four.mp3"),
            ("5", "C:\\Music\\Juliet\\five.wav"),
            ("6", "/Volumes/DRIVE/Other/six.mp3"),
            ("7", "no-slash.mp3"),
            ("8", "/lib/a//two/./eight.mp3"),
            ("9", "C:\\Music\\Kilo\\nine.wav"),
            ("10", "/Volumes/DRIVE/Music/y/ten.mp3"),
            // Not empty, yet it names nothing: unmapped, with no folder.
            ("11", "."),
            ("12", "/top.mp3"),
        ];
        let options = PathCheckOptions {
            stat_files: false,
            examples: 2,
            ..PathCheckOptions::default()
        };
        let mut fake = Fake::default();
        let report = check("/lib/a=/x;/lib/b=/y;/lib/c=/z", &rows, &options, &mut fake);
        assert!(fake.calls.is_empty(), "stat_files is off: no stat at all");
        assert_eq!(report.schema_version, LIBRARY_SCHEMA_VERSION);
        assert_eq!(report.source, "master-copy.db");
        assert_eq!(report.path_map, "/lib/a=/x;/lib/b=/y;/lib/c=/z");
        assert_eq!(report.provenance, LibraryProvenance::current());
        assert_eq!(
            (
                report.tracks,
                report.without_path,
                report.mapped,
                report.unmapped
            ),
            (12, 1, 3, 8)
        );
        assert!(!report.files_checked);
        assert_eq!(report.stat_calls, 0);
        assert!(!report.complete);
        let pairs: Vec<(&str, &str, usize)> = report
            .pairs
            .iter()
            .map(|p| (p.from.as_str(), p.to.as_str(), p.tracks))
            .collect();
        assert_eq!(
            pairs,
            [
                ("/lib/a", "/x", 2),
                ("/lib/b", "/y", 1),
                ("/lib/c", "/z", 0)
            ]
        );
        for pair in &report.pairs {
            assert_eq!(
                (&pair.root, &pair.root_error, &pair.mount_point, &pair.files),
                (&None, &None, &None, &None)
            );
        }
        // Most tracks first, then by prefix; two examples each, in
        // collection order, with the path as the library gives it.
        let prefixes: Vec<(&str, usize)> = report
            .unmapped_prefixes
            .iter()
            .map(|p| (p.prefix.as_str(), p.tracks))
            .collect();
        assert_eq!(
            prefixes,
            [("/Volumes/DRIVE", 3), ("", 2), ("C:/Music", 2), ("/", 1)]
        );
        let examples: Vec<(&str, &str)> = report
            .unmapped_prefixes
            .iter()
            .flat_map(|p| &p.examples)
            .map(|e| (e.id.as_str(), e.library_path.as_str()))
            .collect();
        assert_eq!(
            examples,
            [
                ("3", "/Volumes/DRIVE/Music/x/three.mp3"),
                ("6", "/Volumes/DRIVE/Other/six.mp3"),
                ("7", "no-slash.mp3"),
                ("11", "."),
                ("5", "C:\\Music\\Juliet\\five.wav"),
                ("9", "C:\\Music\\Kilo\\nine.wav"),
                ("12", "/top.mp3"),
            ]
        );
    }

    #[test]
    fn each_file_gets_the_state_its_stat_gives() {
        let rows = [
            ("1", "/lib/a/1.mp3"),
            ("2", "/lib/a/2.mp3"),
            ("3", "/lib/a/3.mp3"),
            ("4", "/lib/a/4.mp3"),
            ("5", "/lib/a/5.mp3"),
            ("6", "/lib/a/6.mp3"),
            ("7", "/lib/b/7.mp3"),
            ("8", "/lib/b/8.mp3"),
            ("9", "/lib/c/9.mp3"),
            ("10", "/lib/d/10.mp3"),
            ("11", "/lib/d/11.mp3"),
            ("12", "/lib/e/12.mp3"),
        ];
        let mut fake = Fake::default()
            .folder("/")
            .folder("/x")
            .folder("/x/a")
            .file("/x/a/1.mp3")
            // 2 is not there.
            .folder("/x/a/3.mp3")
            .other("/x/a/4.mp3")
            .fails("/x/a/5.mp3", E::PermissionDenied)
            .file("/x/a/6.mp3")
            // The folder b is not there; c is a file; d cannot be looked into.
            .file("/x/c")
            .fails("/x/d", E::PermissionDenied)
            .folder("/x/e")
            .file("/x/e/12.mp3");
        let report = check("/lib=/x", &rows, &every_example(), &mut fake);
        assert_eq!(
            files_of(&report, 0),
            [
                ("1", Present, None),
                ("2", Missing, None),
                ("3", WrongKind, None),
                ("4", WrongKind, None),
                ("5", Error, Some("permission denied")),
                // A denied file does not stop the pair.
                ("6", Present, None),
                ("7", Missing, None),
                ("8", Missing, None),
                ("9", Missing, None),
                ("10", Error, Some("permission denied")),
                ("11", Error, Some("permission denied")),
                // Nor does a denied folder.
                ("12", Present, None),
            ]
        );
        assert_eq!(counts_of(&report, 0), [3, 4, 2, 3]);
        let example = &report.pairs[0].files.as_ref().unwrap().examples[0];
        assert_eq!(
            (example.library_path.as_str(), example.local_path.as_str()),
            ("/lib/a/1.mp3", "/x/a/1.mp3")
        );
        // The root and its parent; each folder once; a file only in a
        // folder that is there.
        assert_eq!(
            fake.calls,
            [
                "/x",
                "/",
                "/x/a",
                "/x/a/1.mp3",
                "/x/a/2.mp3",
                "/x/a/3.mp3",
                "/x/a/4.mp3",
                "/x/a/5.mp3",
                "/x/a/6.mp3",
                "/x/b",
                "/x/c",
                "/x/d",
                "/x/e",
                "/x/e/12.mp3",
            ]
        );
        assert_eq!(report.stat_calls, 14);
        assert!(report.files_checked);
        assert!(!report.complete);
        assert_eq!(report.pairs[0].root, Some(Present));
        assert_eq!(report.pairs[0].mount_point, Some(false));
    }

    #[test]
    fn a_root_that_is_not_a_folder_settles_its_tracks_with_one_stat() {
        let rows = [("1", "/lib/a/1.mp3"), ("2", "/lib/b/2.mp3")];
        let denied = "permission denied";
        let stale = "stale network file handle";
        for (fake, root, root_error, files) in [
            // Not there.
            (Fake::default(), Missing, None, (Missing, None)),
            // There, and not a folder: no file can exist under it.
            (Fake::default().file("/x"), WrongKind, None, (Missing, None)),
            (
                Fake::default().other("/x"),
                WrongKind,
                None,
                (Missing, None),
            ),
            // The stat failed: the root's message on every track.
            (
                Fake::default().fails("/x", E::PermissionDenied),
                Error,
                Some(denied),
                (Error, Some(denied)),
            ),
            (
                Fake::default().fails("/x", E::StaleNetworkFileHandle),
                Error,
                Some(stale),
                (Error, Some(stale)),
            ),
        ] {
            let mut fake = fake.folder("/");
            let report = check("/lib=/x", &rows, &every_example(), &mut fake);
            let pair = &report.pairs[0];
            assert_eq!(pair.root, Some(root));
            assert_eq!(pair.root_error.as_deref(), root_error);
            assert_eq!(pair.mount_point, None, "{root:?}");
            assert_eq!(
                files_of(&report, 0),
                [("1", files.0, files.1), ("2", files.0, files.1)],
                "{root:?}"
            );
            // One stat: not the parent, no folder, no file.
            assert_eq!(fake.calls, ["/x"], "{root:?}");
            assert_eq!(report.stat_calls, 1);
            assert!(!report.complete);
        }
    }

    #[test]
    fn a_to_that_names_no_folder_is_not_stat_ed() {
        // `.` normalises to nothing: the pair maps no track.
        let mut fake = Fake::default().folder(".").folder("/").folder("/y");
        let rows = [("1", "/lib/1.mp3"), ("2", "/other/2.mp3")];
        let report = check("/lib=.;/other=/y", &rows, &every_example(), &mut fake);
        let dead = &report.pairs[0];
        assert_eq!((dead.from.as_str(), dead.to.as_str()), ("/lib", "."));
        assert_eq!(dead.tracks, 0);
        assert_eq!(dead.root, Some(Missing));
        assert_eq!(dead.mount_point, None);
        assert_eq!(counts_of(&report, 0), [0, 0, 0, 0]);
        // The pair after it keeps its own place.
        assert_eq!(report.pairs[1].tracks, 1);
        assert_eq!(files_of(&report, 1), [("2", Missing, None)]);
        assert_eq!(fake.calls, ["/y", "/", "/y/2.mp3"]);
        assert_eq!((report.mapped, report.unmapped), (1, 1));
    }

    #[test]
    fn mount_point_compares_the_root_with_its_parent() {
        let rows = [("1", "/lib/1.mp3")];
        let run = |map: &str, fake: Fake| {
            let mut fake = fake;
            let report = check(map, &rows, &every_example(), &mut fake);
            (report.pairs[0].mount_point, fake.calls)
        };
        // Another device than its parent: a mount point.
        let (mount, calls) = run(
            "/lib=/mnt/share",
            Fake::default()
                .folder_on("/mnt/share", Some(2))
                .folder_on("/mnt", Some(1)),
        );
        assert_eq!(mount, Some(true));
        assert_eq!(calls, ["/mnt/share", "/mnt", "/mnt/share/1.mp3"]);
        // The same device: a plain folder (an unmounted share looks so).
        let (mount, _) = run(
            "/lib=/mnt/share",
            Fake::default()
                .folder_on("/mnt/share", Some(1))
                .folder_on("/mnt", Some(1)),
        );
        assert_eq!(mount, Some(false));
        // No device id: nothing to compare, and the parent is not stat'ed.
        let (mount, calls) = run(
            "/lib=/mnt/share",
            Fake::default()
                .folder_on("/mnt/share", None)
                .folder_on("/mnt", Some(1)),
        );
        assert_eq!(mount, None);
        assert_eq!(calls, ["/mnt/share", "/mnt/share/1.mp3"]);
        // A parent that gives no device, is not a folder, is not there or
        // is denied: unknown, and the pair goes on.
        for parent in [
            Fake::default().folder_on("/mnt", None),
            Fake::default().file("/mnt"),
            Fake::default(),
            Fake::default().fails("/mnt", E::PermissionDenied),
        ] {
            let mut fake = parent
                .folder_on("/mnt/share", Some(2))
                .file("/mnt/share/1.mp3");
            let report = check("/lib=/mnt/share", &rows, &every_example(), &mut fake);
            assert_eq!(report.pairs[0].mount_point, None);
            assert_eq!(report.pairs[0].root, Some(Present));
            assert_eq!(files_of(&report, 0), [("1", Present, None)]);
            assert_eq!(fake.calls, ["/mnt/share", "/mnt", "/mnt/share/1.mp3"]);
        }
        // A parent whose stat fails any other way stops the pair, as any
        // such failure does: no file is stat'ed. The root's own stat
        // worked, so it stays present and carries no message.
        for (kind, after) in [
            (E::TimedOut, "not checked: timed out"),
            (
                E::StaleNetworkFileHandle,
                "not checked: stale network file handle",
            ),
        ] {
            let mut fake = Fake::default()
                .fails("/mnt", kind)
                .folder_on("/mnt/share", Some(2))
                .file("/mnt/share/1.mp3");
            let report = check("/lib=/mnt/share", &rows, &every_example(), &mut fake);
            let pair = &report.pairs[0];
            assert_eq!(pair.root, Some(Present));
            assert_eq!(pair.root_error, None);
            assert_eq!(pair.mount_point, None);
            assert_eq!(files_of(&report, 0), [("1", Error, Some(after))]);
            assert_eq!(counts_of(&report, 0), [0, 0, 0, 1]);
            // The root and its parent, and nothing after the failure.
            assert_eq!(fake.calls, ["/mnt/share", "/mnt"]);
            assert_eq!(report.stat_calls, 2);
            assert!(!report.complete);
        }
        // The root is its own parent: one stat, and never "another device".
        let (mount, calls) = run("/lib=/", Fake::default().folder_on("/", Some(3)));
        assert_eq!(mount, Some(false));
        assert_eq!(calls, ["/", "/1.mp3"]);
        // A relative `to`: its parent by the text.
        let (mount, calls) = run(
            "/lib=music",
            Fake::default()
                .folder_on("music", Some(2))
                .folder_on(".", Some(1)),
        );
        assert_eq!(mount, Some(true));
        assert_eq!(calls, ["music", ".", "music/1.mp3"]);
        let (mount, calls) = run(
            "/lib=..",
            Fake::default()
                .folder_on("..", Some(1))
                .folder_on("../..", Some(1)),
        );
        assert_eq!(mount, Some(false));
        assert_eq!(calls, ["..", "../..", "../1.mp3"]);
    }

    #[test]
    fn a_failed_stat_stops_its_pair_and_leaves_the_next_alone() {
        let rows = [
            ("1", "/lib/a/f/1.mp3"),
            ("2", "/lib/a/f/2.mp3"),
            ("3", "/lib/a/f/3.mp3"),
            ("4", "/lib/a/f/4.mp3"),
            ("5", "/lib/a/g/5.mp3"),
            ("6", "/lib/b/h/6.mp3"),
            ("7", "/lib/b/h/7.mp3"),
        ];
        let tree = || {
            Fake::default()
                .folder("/")
                .folder("/x")
                .folder("/x/f")
                .file("/x/f/1.mp3")
                .file("/x/f/2.mp3")
                .file("/x/f/3.mp3")
                .file("/x/f/4.mp3")
                .folder("/x/g")
                .file("/x/g/5.mp3")
                .folder("/y")
                .folder("/y/h")
                .file("/y/h/6.mp3")
                .file("/y/h/7.mp3")
        };
        // A timeout on the third file.
        let mut fake = tree().fails("/x/f/3.mp3", E::TimedOut);
        let report = check("/lib/a=/x;/lib/b=/y", &rows, &every_example(), &mut fake);
        assert_eq!(
            files_of(&report, 0),
            [
                ("1", Present, None),
                ("2", Present, None),
                ("3", Error, Some("timed out")),
                ("4", Error, Some("not checked: timed out")),
                ("5", Error, Some("not checked: timed out")),
            ]
        );
        assert_eq!(counts_of(&report, 0), [2, 0, 0, 3]);
        // The next pair is checked in full.
        assert_eq!(
            files_of(&report, 1),
            [("6", Present, None), ("7", Present, None)]
        );
        // Nothing of the first pair is stat'ed after the timeout.
        assert_eq!(
            fake.calls,
            [
                "/x",
                "/",
                "/x/f",
                "/x/f/1.mp3",
                "/x/f/2.mp3",
                "/x/f/3.mp3",
                "/y",
                "/",
                "/y/h",
                "/y/h/6.mp3",
                "/y/h/7.mp3",
            ]
        );
        assert_eq!(report.stat_calls, 11);
        assert_eq!(report.pairs[0].root, Some(Present));
        assert!(!report.complete);

        // A folder whose stat fails: its files carry its message, the
        // folders after it are not checked.
        let mut fake = tree().fails("/x/f", E::StaleNetworkFileHandle);
        let report = check("/lib/a=/x;/lib/b=/y", &rows, &every_example(), &mut fake);
        let stale = "stale network file handle";
        let after = "not checked: stale network file handle";
        assert_eq!(
            files_of(&report, 0),
            [
                ("1", Error, Some(stale)),
                ("2", Error, Some(stale)),
                ("3", Error, Some(stale)),
                ("4", Error, Some(stale)),
                ("5", Error, Some(after)),
            ]
        );
        assert_eq!(counts_of(&report, 1), [2, 0, 0, 0]);
        assert_eq!(fake.calls[..4], ["/x", "/", "/x/f", "/y"]);
    }

    /// The stat of a root's parent is under the stop rule too: when it
    /// fails, none of the pair's files is stat'ed, and the next pair, under
    /// another parent, is checked in full.
    #[test]
    fn a_failed_stat_of_a_roots_parent_stops_its_pair_only() {
        let rows = [
            ("1", "/lib/a/f/1.mp3"),
            ("2", "/lib/a/2.mp3"),
            ("3", "/lib/b/3.mp3"),
        ];
        let mut fake = Fake::default()
            .fails("/mnt", E::TimedOut)
            .folder("/mnt/share")
            .folder("/mnt/share/f")
            .file("/mnt/share/f/1.mp3")
            .file("/mnt/share/2.mp3")
            .folder("/")
            .folder("/y")
            .file("/y/3.mp3");
        let report = check(
            "/lib/a=/mnt/share;/lib/b=/y",
            &rows,
            &every_example(),
            &mut fake,
        );
        assert_eq!(
            files_of(&report, 0),
            [
                ("1", Error, Some("not checked: timed out")),
                ("2", Error, Some("not checked: timed out")),
            ]
        );
        assert_eq!(report.pairs[0].root, Some(Present));
        assert_eq!(report.pairs[0].root_error, None);
        assert_eq!(report.pairs[0].mount_point, None);
        assert_eq!(files_of(&report, 1), [("3", Present, None)]);
        assert_eq!(report.pairs[1].mount_point, Some(false));
        assert_eq!(fake.calls, ["/mnt/share", "/mnt", "/y", "/", "/y/3.mp3"]);
        assert_eq!(report.stat_calls, 5);
    }

    #[test]
    fn no_path_is_stat_ed_twice_within_a_pair() {
        let rows = [
            // Directly in the root: the root is their folder.
            ("1", "/lib/top.mp3"),
            // Two rows for one file.
            ("2", "/lib/a/same.mp3"),
            ("3", "/lib/a//same.mp3"),
            // A track whose path is the pair's `from`: its file is the root.
            ("4", "/lib"),
            // A track whose "file" is the folder of the next one.
            ("5", "/lib/b"),
            ("6", "/lib/b/x.mp3"),
        ];
        let mut fake = Fake::default()
            .folder("/")
            .folder("/x")
            .file("/x/top.mp3")
            .folder("/x/a")
            .file("/x/a/same.mp3")
            .folder("/x/b")
            .file("/x/b/x.mp3");
        let report = check("/lib=/x", &rows, &every_example(), &mut fake);
        assert_eq!(
            files_of(&report, 0),
            [
                ("1", Present, None),
                ("2", Present, None),
                ("3", Present, None),
                ("4", WrongKind, None),
                ("5", WrongKind, None),
                ("6", Present, None),
            ]
        );
        // Path order: by folder (`/`, `/x`, `/x/a`, `/x/b`), then by file.
        assert_eq!(
            fake.calls,
            [
                "/x",
                "/",
                "/x/b",
                "/x/top.mp3",
                "/x/a",
                "/x/a/same.mp3",
                "/x/b/x.mp3"
            ]
        );
        assert_eq!(report.stat_calls, 7);
        assert_eq!(report.shared_local_paths, 1);
    }

    #[test]
    fn stats_go_in_path_order_and_examples_in_collection_order() {
        let rows = [
            ("1", "/lib/zulu/2.mp3"),
            ("2", "/lib/alpha/9.mp3"),
            ("3", "/lib/zulu/1.mp3"),
            ("4", "/lib/alpha/sub/1.mp3"),
            ("5", "/lib/alpha/1.mp3"),
            ("6", "/lib/mike/1.mp3"),
        ];
        let mut fake = Fake::default()
            .folder("/")
            .folder("/x")
            .folder("/x/alpha")
            .folder("/x/alpha/sub")
            .folder("/x/zulu");
        let report = check("/lib=/x", &rows, &every_example(), &mut fake);
        // A folder is finished before its subfolder starts: each once.
        assert_eq!(
            fake.calls,
            [
                "/x",
                "/",
                "/x/alpha",
                "/x/alpha/1.mp3",
                "/x/alpha/9.mp3",
                "/x/alpha/sub",
                "/x/alpha/sub/1.mp3",
                "/x/mike",
                "/x/zulu",
                "/x/zulu/1.mp3",
                "/x/zulu/2.mp3",
            ]
        );
        let ids: Vec<&str> = files_of(&report, 0).iter().map(|f| f.0).collect();
        assert_eq!(ids, ["1", "2", "3", "4", "5", "6"]);
    }

    #[test]
    fn examples_are_capped_per_state() {
        let rows = [
            ("1", "/lib/a/1.mp3"),
            ("2", "/lib/a/2.mp3"),
            ("3", "/lib/a/3.mp3"),
            ("4", "/lib/a/4.mp3"),
            ("5", "/lib/a/5.mp3"),
            ("6", "/elsewhere/6.mp3"),
            ("7", "/elsewhere/7.mp3"),
        ];
        let tree = || {
            Fake::default()
                .folder("/")
                .folder("/x")
                .folder("/x/a")
                .file("/x/a/2.mp3")
                .file("/x/a/4.mp3")
                .file("/x/a/5.mp3")
        };
        let with = |examples| PathCheckOptions {
            examples,
            ..PathCheckOptions::default()
        };
        let report = check("/lib=/x", &rows, &with(0), &mut tree());
        assert_eq!(counts_of(&report, 0), [3, 2, 0, 0]);
        assert_eq!(files_of(&report, 0).len(), 0);
        assert_eq!(report.unmapped_prefixes[0].tracks, 2);
        assert_eq!(report.unmapped_prefixes[0].examples, Vec::new());

        let report = check("/lib=/x", &rows, &with(1), &mut tree());
        assert_eq!(
            files_of(&report, 0),
            [("1", Missing, None), ("2", Present, None)]
        );
        assert_eq!(report.unmapped_prefixes[0].examples.len(), 1);

        let report = check("/lib=/x", &rows, &with(2), &mut tree());
        assert_eq!(
            files_of(&report, 0),
            [
                ("1", Missing, None),
                ("2", Present, None),
                ("3", Missing, None),
                ("4", Present, None),
            ]
        );
        assert_eq!(counts_of(&report, 0), [3, 2, 0, 0]);
    }

    #[test]
    fn shared_local_paths_are_counted_and_named() {
        let rows = [
            ("1", "/B/same.mp3"),
            ("2", "/A/only.mp3"),
            ("3", "/A/same.mp3"),
            ("4", "/A/twice.mp3"),
            ("5", "/A//twice.mp3"),
            ("6", "/B/also.mp3"),
            ("7", "/A/also.mp3"),
            ("8", "/m/same.mp3"),
        ];
        let with = |examples| PathCheckOptions {
            examples,
            stat_files: false,
            ..PathCheckOptions::default()
        };
        let report = check("/A=/m;/B=/m", &rows, &with(2), &mut Fake::default());
        assert_eq!(report.shared_local_paths, 3);
        // By local path; ids in collection order, whichever pair they came
        // through. Track 8 is not mapped, so it shares nothing.
        let named: Vec<(&str, Vec<&str>)> = report
            .shared_examples
            .iter()
            .map(|s| {
                (
                    s.local_path.as_str(),
                    s.ids.iter().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            named,
            [
                ("/m/also.mp3", vec!["6", "7"]),
                ("/m/same.mp3", vec!["1", "3"])
            ]
        );
        assert_eq!((report.mapped, report.unmapped), (7, 1));
        let report = check("/A=/m;/B=/m", &rows, &with(0), &mut Fake::default());
        assert_eq!(report.shared_local_paths, 3);
        assert_eq!(report.shared_examples, Vec::new());
        // Shared paths do not count against completeness; an unmapped track
        // does.
        let report = check("/A=/m;/B=/m", &rows[..7], &with(3), &mut Fake::default());
        assert_eq!(report.shared_local_paths, 3);
        assert!(report.complete);
    }

    #[test]
    fn a_shadowed_pair_has_no_tracks_and_every_pair_keeps_its_place() {
        let rows = [("1", "/a/1.mp3"), ("2", "/b/2.mp3")];
        let mut fake = Fake::default()
            .folder("/")
            .folder("/first")
            .folder("/second")
            .file("/second/1.mp3")
            .folder("/third")
            .file("/third/2.mp3");
        // `/a/` and `/a` are one prefix: the later pair wins.
        let report = check(
            "/a/=/first;/a=/second;/b=/third",
            &rows,
            &every_example(),
            &mut fake,
        );
        let pairs: Vec<(&str, &str, usize, Option<PathState>)> = report
            .pairs
            .iter()
            .map(|p| (p.from.as_str(), p.to.as_str(), p.tracks, p.root))
            .collect();
        assert_eq!(
            pairs,
            [
                ("/a/", "/first", 0, Some(Present)),
                ("/a", "/second", 1, Some(Present)),
                ("/b", "/third", 1, Some(Present)),
            ]
        );
        assert_eq!(counts_of(&report, 0), [0, 0, 0, 0]);
        assert_eq!(files_of(&report, 1), [("1", Present, None)]);
        assert_eq!(files_of(&report, 2), [("2", Present, None)]);
        // The unused pair's root is stat'ed all the same.
        assert_eq!(
            fake.calls,
            [
                "/first",
                "/",
                "/second",
                "/",
                "/second/1.mp3",
                "/third",
                "/",
                "/third/2.mp3"
            ]
        );
        assert!(report.complete);
    }

    #[test]
    fn complete_means_nothing_unmapped_and_no_file_in_trouble() {
        let tree = || {
            Fake::default()
                .folder("/")
                .folder("/x")
                .file("/x/1.mp3")
                .file("/x/2.mp3")
        };
        let on = PathCheckOptions::default();
        let off = PathCheckOptions {
            stat_files: false,
            ..PathCheckOptions::default()
        };
        let both = [("1", "/lib/1.mp3"), ("2", "/lib/2.mp3")];
        let complete = |map: &str, rows: &[(&str, &str)], options, mut fake: Fake| {
            check(map, rows, options, &mut fake).complete
        };
        assert!(complete("/lib=/x", &both, &on, tree()));
        // A track without a path does not count against it.
        let with_empty = [("1", "/lib/1.mp3"), ("2", ""), ("3", "/lib/2.mp3")];
        assert!(complete("/lib=/x", &with_empty, &on, tree()));
        // Nor does a pair no track uses, whatever its root is.
        assert!(complete("/lib=/x;/unused=/gone", &both, &on, tree()));
        // An empty collection has nothing unmapped.
        assert!(complete("/lib=/x", &[], &on, tree()));
        assert!(complete("", &[], &on, tree()));
        // A file in any other state than present.
        let third = [("1", "/lib/1.mp3"), ("3", "/lib/3.mp3")];
        assert!(!complete("/lib=/x", &third, &on, tree()));
        assert!(!complete("/lib=/x", &third, &on, tree().folder("/x/3.mp3")));
        assert!(!complete(
            "/lib=/x",
            &third,
            &on,
            tree().fails("/x/3.mp3", E::PermissionDenied)
        ));
        // An unmapped track, checked or not.
        let stray = [("1", "/lib/1.mp3"), ("9", "/elsewhere/9.mp3")];
        assert!(!complete("/lib=/x", &stray, &on, tree()));
        assert!(!complete("/lib=/x", &stray, &off, tree()));
        assert!(!complete("", &both, &on, tree()));
        // Files not checked: complete exactly when nothing is unmapped.
        assert!(complete("/lib=/x", &third, &off, tree()));
    }

    #[test]
    fn no_map_means_every_track_is_unmapped_and_nothing_is_stat_ed() {
        let rows = [("1", "/lib/a/1.mp3"), ("2", ""), ("3", "/lib/b/3.mp3")];
        let mut fake = Fake::default();
        let report = check("", &rows, &PathCheckOptions::default(), &mut fake);
        assert_eq!(fake.calls, Vec::<String>::new());
        assert_eq!(report.path_map, "");
        assert_eq!(report.pairs, Vec::new());
        assert_eq!(
            (
                report.tracks,
                report.without_path,
                report.mapped,
                report.unmapped
            ),
            (3, 1, 0, 2)
        );
        assert_eq!(report.stat_calls, 0);
        assert!(report.files_checked, "the check was asked to stat");
        assert!(!report.complete);
        assert_eq!(report.unmapped_prefixes.len(), 2);
    }
}
