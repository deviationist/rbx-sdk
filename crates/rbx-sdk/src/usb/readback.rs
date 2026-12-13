//! What the write reads around upstream's export (feature `write`): the
//! folder's listing, the state before the call, and the read-back after it
//! (`docs/usb-export.md`, *The read-back*). Reads only: entries are
//! stat'ed and never followed, the databases and analysis files are read
//! with upstream's readers, and the `master.db` given is read as bytes for
//! its SHA-256.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rbl_export::snapshot::Snapshot;

use super::model::{
    ChangeState, CheckState, FolderChanges, LeftoverState, ReadBack, ReadBackCheck, ReadBackProblem,
};
use super::selection::{self, ExportSelection};
use crate::sha256::sha256_hex_reader;

/// What an entry is, as `symlink_metadata` gives it (links not followed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Dir,
    File,
    Link,
    Other,
}

/// One entry of a listing: its kind, size and modification time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Entry {
    pub kind: Kind,
    pub size: u64,
    pub modified_ns: i128,
}

/// Every entry under a folder, by its path relative to the folder
/// (`/`-separated), links not followed.
pub(crate) type Listing = BTreeMap<String, Entry>;

fn nanos(time: io::Result<std::time::SystemTime>) -> i128 {
    match time.map(|t| t.duration_since(std::time::UNIX_EPOCH)) {
        Ok(Ok(after)) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
        Ok(Err(before)) => -i128::try_from(before.duration().as_nanos()).unwrap_or(i128::MAX),
        Err(_) => 0,
    }
}

fn entry(meta: &fs::Metadata) -> Entry {
    let kind = if meta.file_type().is_symlink() {
        Kind::Link
    } else if meta.is_dir() {
        Kind::Dir
    } else if meta.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    Entry {
        kind,
        size: if kind == Kind::Dir { 0 } else { meta.len() },
        modified_ns: nanos(meta.modified()),
    }
}

/// The folder's listing: every entry under it, its kind, size and time.
/// Folders are entered, links never followed. An entry that goes while
/// the folder is listed is left out.
pub(crate) fn listing(folder: &Path) -> io::Result<Listing> {
    fn walk(dir: &Path, prefix: &str, out: &mut Listing) -> io::Result<()> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            let meta = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            let name = item.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            let found = entry(&meta);
            out.insert(relative.clone(), found);
            if found.kind == Kind::Dir {
                walk(&path, &relative, out)?;
            }
        }
        Ok(())
    }
    let mut out = Listing::new();
    walk(folder, "", &mut out)?;
    Ok(out)
}

/// What differs between two listings. A folder counts as changed only when
/// it is no longer a folder: what is added to it changes its own size and
/// time.
pub(crate) fn changes(before: &Listing, after: &Listing) -> FolderChanges {
    let mut out = FolderChanges::default();
    for (path, was) in before {
        match after.get(path) {
            None => out.removed.push(path.clone()),
            Some(now) if differs(was, now) => out.changed.push(path.clone()),
            Some(_) => {}
        }
    }
    out.added = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .cloned()
        .collect();
    out
}

fn differs(was: &Entry, now: &Entry) -> bool {
    if was.kind != now.kind {
        return true;
    }
    was.kind != Kind::Dir && (was.size != now.size || was.modified_ns != now.modified_ns)
}

/// A source file's size and time, links followed as upstream reads it;
/// `None` when it is not there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub size: u64,
    pub modified_ns: i128,
}

fn stamp(path: &Path) -> Option<Stamp> {
    fs::metadata(path).ok().map(|meta| Stamp {
        size: meta.len(),
        modified_ns: nanos(meta.modified()),
    })
}

/// The `master.db` given, as bytes: its SHA-256.
pub(crate) fn master_sha256(master_db: &Path) -> io::Result<String> {
    let file = fs::File::open(master_db)?;
    sha256_hex_reader(file).map(|(_, hex)| hex)
}

/// The source files an export reads and must leave as they are: each
/// selected track's audio (when it is a file here) and the share folder's
/// analysis and artwork files the selection names.
pub(crate) fn source_files(selection: &ExportSelection) -> Vec<PathBuf> {
    let mut files = BTreeSet::new();
    for track in &selection.tracks {
        if selection::readable_audio(&track.source_path) {
            files.insert(track.source_path.clone());
        }
        if let Some(dat) = &track.analysis_source {
            for extension in ["DAT", "EXT", "2EX"] {
                files.insert(dat.with_extension(extension));
            }
        }
        if let Some(image) = &track.artwork {
            files.insert(image.clone());
            files.insert(image.with_file_name("artwork_s.jpg"));
            files.insert(image.with_file_name("artwork_m.jpg"));
        }
    }
    files.into_iter().collect()
}

/// The folder and the sources as they were just before upstream's export
/// ran (the write's step 7).
pub(crate) struct Before {
    pub listing: Listing,
    pub manifest: Option<rbl_export::Manifest>,
    /// Both libraries, as upstream's reader reads them; `None` when the
    /// folder holds neither.
    pub snapshot: Option<Snapshot>,
    pub master_sha256: String,
    pub sources: Vec<(PathBuf, Option<Stamp>)>,
}

impl Before {
    /// Reads it. `Err` when the folder cannot be listed.
    pub(crate) fn read(
        folder: &Path,
        selection: &ExportSelection,
        master_sha256: String,
    ) -> io::Result<Self> {
        let listing = listing(folder)?;
        let snapshot = Snapshot::read(folder)
            .ok()
            .filter(|s| s.legacy.is_some() || s.one.is_some());
        Ok(Self {
            listing,
            manifest: rbl_export::Manifest::load(folder),
            snapshot,
            master_sha256,
            sources: source_files(selection)
                .into_iter()
                .map(|path| {
                    let stamp = stamp(&path);
                    (path, stamp)
                })
                .collect(),
        })
    }
}

/// What the read-back compares the folder with.
pub(crate) struct Expected<'a> {
    pub folder: &'a Path,
    pub master_db: &'a Path,
    pub selection: &'a ExportSelection,
    /// The library's `DBID`, as the export recorded it on each track.
    pub db_id: u64,
    /// Tracks that may be absent: skipped (missing audio) or failed, as
    /// upstream reported them.
    pub may_be_absent: BTreeSet<u64>,
    /// Tracks upstream kept as the folder had them (`source-unavailable`
    /// and the like): present, with the folder's fields, not the library's.
    pub kept_as_on_folder: BTreeSet<u64>,
    /// The track count upstream's report gives.
    pub tracks: usize,
    pub before: &'a Before,
}

struct Problems(Vec<ReadBackProblem>);

impl Problems {
    fn add(&mut self, check: ReadBackCheck, detail: impl Into<String>) {
        self.0.push(ReadBackProblem {
            check,
            detail: detail.into(),
        });
    }

    fn any(&self, check: ReadBackCheck) -> bool {
        self.0.iter().any(|p| p.check == check)
    }
}

/// The read-back (the write's step 10), every check run, each mismatch
/// named. Reads only.
pub(crate) fn read_back(expected: &Expected<'_>) -> ReadBack {
    let mut problems = Problems(Vec::new());
    databases(expected, &mut problems);
    let after = Snapshot::read(expected.folder);
    let kept = match &after {
        Ok(after) => {
            selection_on_folder(expected, after, &mut problems);
            kept_playlists(expected, after, &mut problems)
        }
        Err(e) => {
            problems.add(
                ReadBackCheck::Selection,
                format!("the folder's libraries cannot be read: {e}"),
            );
            0
        }
    };
    other_files(expected, &mut problems);
    leftovers(expected.folder, &mut problems);
    source(expected, &mut problems);
    let state = |check| {
        if problems.any(check) {
            CheckState::Mismatch
        } else {
            CheckState::Ok
        }
    };
    let change = |check| {
        if problems.any(check) {
            ChangeState::Changed
        } else {
            ChangeState::Unchanged
        }
    };
    let databases = state(ReadBackCheck::Databases);
    let selection =
        if problems.any(ReadBackCheck::Selection) || problems.any(ReadBackCheck::KeptPlaylists) {
            CheckState::Mismatch
        } else {
            CheckState::Ok
        };
    let other_files = change(ReadBackCheck::OtherFiles);
    let source = change(ReadBackCheck::Source);
    let leftovers = if problems.any(ReadBackCheck::Leftovers) {
        LeftoverState::Found
    } else {
        LeftoverState::None
    };
    ReadBack {
        databases,
        selection,
        kept_playlists: kept,
        other_files,
        leftovers,
        source,
        problems: problems.0,
    }
}

/// 1. Upstream's `verify_databases`: both libraries parse and agree, and
///    the track count is the report's. (It does not look at the audio:
///    check 2 does.)
fn databases(expected: &Expected<'_>, problems: &mut Problems) {
    match rbl_export::verify_databases(expected.folder) {
        Ok(report) if !report.is_ok() => problems.add(
            ReadBackCheck::Databases,
            format!(
                "upstream's read-back of the databases failed: {}",
                rbl_export::verification_failure(&report)
            ),
        ),
        Ok(report) if report.tracks != expected.tracks => problems.add(
            ReadBackCheck::Databases,
            format!(
                "the databases hold {} tracks, the export reported {}",
                report.tracks, expected.tracks
            ),
        ),
        Ok(_) => {}
        Err(e) => problems.add(
            ReadBackCheck::Databases,
            format!("the databases cannot be read back: {e}"),
        ),
    }
}

/// Each playlist's names from the top of its library's tree down to it,
/// joined with ` / `, by its id on the folder.
fn breadcrumbs(library: &rbl_export::snapshot::Library) -> HashMap<u32, String> {
    let by_id: HashMap<u32, &rbl_export::snapshot::Playlist> =
        library.playlists.iter().map(|p| (p.id, p)).collect();
    library
        .playlists
        .iter()
        .map(|p| {
            let mut parts = vec![p.name.as_str()];
            let mut parent = p.parent;
            let mut seen = BTreeSet::from([p.id]);
            while parent != 0 && seen.insert(parent) {
                let Some(up) = by_id.get(&parent) else { break };
                parts.push(up.name.as_str());
                parent = up.parent;
            }
            parts.reverse();
            (p.id, parts.join(" / "))
        })
        .collect()
}

/// The library track id each track on the folder stands for, by its id on
/// the folder: `exportLibrary.db`'s `masterContentId`, for tracks this
/// library's export wrote (`masterDbId` its `DBID`).
fn content_ids(snapshot: &Snapshot, db_id: u64) -> HashMap<u32, u64> {
    snapshot
        .identity
        .iter()
        .filter(|(_, (db, content))| *db == db_id && *content != 0)
        .map(|(id, (_, content))| (*id, *content))
        .collect()
}

/// `export.pdb`'s length of each track, by its id on the folder, read with
/// `rbl-pdb` (the snapshot does not keep it).
fn pdb_lengths(folder: &Path) -> Option<HashMap<u32, u16>> {
    let root = rbl_export::export_root_name(folder).ok()?;
    let bytes = fs::read(folder.join(root).join("rekordbox/export.pdb")).ok()?;
    let pdb = rbl_pdb::Pdb::parse(&bytes).ok()?;
    let table = pdb.table(rbl_pdb::PageType::Tracks)?;
    Some(
        pdb.track_rows(table)
            .into_iter()
            .map(|row| (row.id, row.duration_sec))
            .collect(),
    )
}

/// A path the databases give, relative to the folder's root.
fn on_folder(folder: &Path, path: &str) -> PathBuf {
    folder.join(path.trim_start_matches(['/', '\\']))
}

/// 2. The selection in both libraries: every selected playlist and folder,
///    by its place in the tree, with its entries in order; every selected
///    track not skipped or failed, with its title, artist, key, BPM (and in
///    `export.pdb` its length) as the selection built them, its audio a
///    file of the source's size, and its analysis files parsing and
///    holding the library's cues.
#[allow(clippy::too_many_lines, reason = "one check, over both libraries")]
fn selection_on_folder(expected: &Expected<'_>, after: &Snapshot, problems: &mut Problems) {
    let built = expected.selection;
    let by_id: HashMap<u64, &rbl_export::SourcePlaylist> =
        built.playlists.iter().map(|p| (p.id, p)).collect();
    let content = content_ids(after, expected.db_id);
    let lengths = pdb_lengths(expected.folder);
    let mut tracks_seen = BTreeSet::new();
    for (name, library) in [
        ("export.pdb", after.legacy.as_ref()),
        ("exportLibrary.db", after.one.as_ref()),
    ] {
        let Some(library) = library else {
            problems.add(
                ReadBackCheck::Selection,
                format!("the folder has no {name}"),
            );
            continue;
        };
        let present: BTreeSet<u64> = library
            .tracks
            .iter()
            .filter_map(|t| content.get(&t.id).copied())
            .collect();
        // The playlists and folders.
        let paths = breadcrumbs(library);
        for playlist in &built.playlists {
            let path = selection::breadcrumb(playlist, &by_id);
            let want: Vec<u64> = playlist
                .track_indices
                .iter()
                .filter_map(|&i| built.tracks.get(i))
                .map(|t| t.id)
                .filter(|id| present.contains(id) || !expected.may_be_absent.contains(id))
                .collect();
            let candidates: Vec<&rbl_export::snapshot::Playlist> = library
                .playlists
                .iter()
                .filter(|p| p.folder == playlist.folder && paths.get(&p.id) == Some(&path))
                .collect();
            if candidates.is_empty() {
                problems.add(
                    ReadBackCheck::Selection,
                    format!(
                        "{name}: the {} {path:?} is not there",
                        if playlist.folder {
                            "folder"
                        } else {
                            "playlist"
                        }
                    ),
                );
                continue;
            }
            let matches = candidates.iter().any(|p| {
                let got: Vec<u64> = p
                    .tracks
                    .iter()
                    .map(|id| content.get(id).copied().unwrap_or(0))
                    .collect();
                got == want
            });
            if !matches {
                problems.add(
                    ReadBackCheck::Selection,
                    format!(
                        "{name}: the playlist {path:?} does not hold the selection's entries in \
                         order"
                    ),
                );
            }
        }
        // The tracks.
        let on_folder_by_content: HashMap<u64, &rbl_export::snapshot::Track> = library
            .tracks
            .iter()
            .filter_map(|t| content.get(&t.id).map(|c| (*c, t)))
            .collect();
        for track in &built.tracks {
            let Some(found) = on_folder_by_content.get(&track.id) else {
                if !expected.may_be_absent.contains(&track.id) {
                    problems.add(
                        ReadBackCheck::Selection,
                        format!(
                            "{name}: the track {} ({:?}) is not there",
                            track.id, track.title
                        ),
                    );
                }
                continue;
            };
            if expected.may_be_absent.contains(&track.id)
                || expected.kept_as_on_folder.contains(&track.id)
            {
                continue;
            }
            let mut fields = Vec::new();
            if found.title != track.title {
                fields.push("title");
            }
            if found.artist != track.artist {
                fields.push("artist");
            }
            if found.key != track.key {
                fields.push("key");
            }
            if found.bpm != track.bpm_x100 {
                fields.push("BPM");
            }
            if name == "export.pdb"
                && lengths
                    .as_ref()
                    .and_then(|l| l.get(&found.id))
                    .is_some_and(|&length| length != track.duration_sec)
            {
                fields.push("length");
            }
            if !fields.is_empty() {
                problems.add(
                    ReadBackCheck::Selection,
                    format!(
                        "{name}: the track {} ({:?}) differs from the library in: {}",
                        track.id,
                        track.title,
                        fields.join(", ")
                    ),
                );
            }
            // The files, once per track (both libraries name the same).
            if tracks_seen.insert(track.id) {
                files_of(expected.folder, track, found, problems);
            }
        }
    }
}

/// A selected track's audio and analysis on the folder.
fn files_of(
    folder: &Path,
    track: &rbl_export::SourceTrack,
    found: &rbl_export::snapshot::Track,
    problems: &mut Problems,
) {
    let audio = on_folder(folder, &found.path);
    match (fs::metadata(&audio), fs::metadata(&track.source_path)) {
        (Ok(copy), Ok(source)) if copy.is_file() && copy.len() == source.len() => {}
        (Ok(copy), Ok(source)) => problems.add(
            ReadBackCheck::Selection,
            format!(
                "the audio of the track {} at {} is {} bytes, its source {}",
                track.id,
                found.path,
                copy.len(),
                source.len()
            ),
        ),
        (Err(e), _) => problems.add(
            ReadBackCheck::Selection,
            format!(
                "the audio of the track {} at {} cannot be read: {e}",
                track.id, found.path
            ),
        ),
        (_, Err(e)) => problems.add(
            ReadBackCheck::Source,
            format!(
                "the source audio of the track {} cannot be read: {e}",
                track.id
            ),
        ),
    }
    let has_analysis = track.analysis_source.as_ref().is_some_and(|p| p.is_file());
    if !has_analysis {
        return;
    }
    if found.analysis.is_empty() {
        problems.add(
            ReadBackCheck::Selection,
            format!("the track {} has no analysis on the folder", track.id),
        );
        return;
    }
    let dat = on_folder(folder, &found.analysis);
    if let Err(e) = rbl_anlz::Anlz::read(&dat) {
        problems.add(
            ReadBackCheck::Selection,
            format!(
                "the analysis file {} of the track {} does not parse: {e}",
                found.analysis, track.id
            ),
        );
        return;
    }
    let ext = dat.with_extension("EXT");
    if !ext.is_file() {
        return;
    }
    let cues = match rbl_anlz::Anlz::read(&ext) {
        Ok(anlz) => anlz
            .sections
            .iter()
            .filter_map(rbl_anlz::Section::as_cue_entries)
            .flatten()
            .map(|cue| (cue.hot_cue, cue.time_ms))
            .collect::<BTreeSet<_>>(),
        Err(e) => {
            problems.add(
                ReadBackCheck::Selection,
                format!(
                    "the analysis file {} of the track {} does not parse: {e}",
                    ext.display(),
                    track.id
                ),
            );
            return;
        }
    };
    // By slot (0 for a memory cue or loop, the Active Loop included: the
    // extended list does not mark it) and position.
    let library: BTreeSet<(u32, u32)> = track
        .cues
        .iter()
        .flatten()
        .map(|cue| (cue.slot(), cue.time_ms))
        .collect();
    if cues != library {
        problems.add(
            ReadBackCheck::Selection,
            format!(
                "the analysis of the track {} holds cues {cues:?}, the library {library:?}",
                track.id
            ),
        );
    }
}

/// 3. Every playlist the folder held before that the selection does not
///    name, in each library: still there, in its place, with the same
///    entries (by title). Gives how many there were (in `export.pdb`, else
///    `exportLibrary.db`).
fn kept_playlists(expected: &Expected<'_>, after: &Snapshot, problems: &mut Problems) -> usize {
    let Some(before) = &expected.before.snapshot else {
        return 0;
    };
    let by_id: HashMap<u64, &rbl_export::SourcePlaylist> = expected
        .selection
        .playlists
        .iter()
        .map(|p| (p.id, p))
        .collect();
    let named: BTreeSet<String> = expected
        .selection
        .playlists
        .iter()
        .map(|p| selection::breadcrumb(p, &by_id))
        .collect();
    let mut counted = None;
    for (name, was, now) in [
        ("export.pdb", before.legacy.as_ref(), after.legacy.as_ref()),
        ("exportLibrary.db", before.one.as_ref(), after.one.as_ref()),
    ] {
        let Some(was) = was else { continue };
        let was_paths = breadcrumbs(was);
        let titles = |library: &rbl_export::snapshot::Library, ids: &[u32]| -> Vec<String> {
            let by: HashMap<u32, &str> = library
                .tracks
                .iter()
                .map(|t| (t.id, t.title.as_str()))
                .collect();
            ids.iter()
                .map(|id| by.get(id).copied().unwrap_or_default().to_owned())
                .collect()
        };
        let kept: Vec<&rbl_export::snapshot::Playlist> = was
            .playlists
            .iter()
            .filter(|p| {
                was_paths
                    .get(&p.id)
                    .is_some_and(|path| !named.contains(path))
            })
            .collect();
        counted.get_or_insert(kept.len());
        let Some(now) = now else {
            if !kept.is_empty() {
                problems.add(
                    ReadBackCheck::KeptPlaylists,
                    format!("{name} is gone, with the playlists it held"),
                );
            }
            continue;
        };
        let now_paths = breadcrumbs(now);
        for playlist in kept {
            let path = &was_paths[&playlist.id];
            let want = titles(was, &playlist.tracks);
            let still = now.playlists.iter().any(|p| {
                p.folder == playlist.folder
                    && now_paths.get(&p.id) == Some(path)
                    && titles(now, &p.tracks) == want
            });
            if !still {
                problems.add(
                    ReadBackCheck::KeptPlaylists,
                    format!(
                        "{name}: the playlist {path:?}, not the selection's, is no longer there \
                         as it was"
                    ),
                );
            }
        }
    }
    counted.unwrap_or(0)
}

/// Whether an export may write, replace or remove `path` (relative to the
/// folder) whoever owned it: its lock file, its stage and journal, and in
/// the export root the analysis, the artwork, the databases and the
/// rekordbox sync record, and its own folder.
fn export_writes(path: &str, root: &str) -> bool {
    let first = path.split('/').next().unwrap_or_default();
    if first == ".rbxport-write.lock"
        || first == ".rbxport-publication"
        || first.starts_with(".rbxport-staging-")
        || first.starts_with(".rbxport-retired-")
    {
        return true;
    }
    let Some(inside) = path
        .strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
    else {
        return false;
    };
    let under = |dir: &str| inside == dir || inside.starts_with(&format!("{dir}/"));
    under("USBANLZ")
        || under("Artwork")
        || under("rbxport")
        || [
            "rekordbox/export.pdb",
            "rekordbox/exportExt.pdb",
            "rekordbox/exportLibrary.db",
            "rekordbox/exportLibrary.db-wal",
            "rekordbox/exportLibrary.db-shm",
            "rekordbox/playlists3.sync",
            "rekordbox/playlists3Plus.sync",
        ]
        .contains(&inside)
}

/// A path as upstream compares paths on a folder: NFC, lowercased.
fn path_key(path: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    path.trim_start_matches('/')
        .nfc()
        .collect::<String>()
        .to_lowercase()
}

/// 4. Every entry the folder held before keeps its type, size and time,
///    unless an export writes it ([`export_writes`]) or it is audio under
///    `Contents/` the previous manifest owned (a copy it made: not a
///    library file already on the folder, not another writer's track it
///    carried). A folder may go only from under `Contents/` or a place an
///    export writes.
fn other_files(expected: &Expected<'_>, problems: &mut Problems) {
    let now = match listing(expected.folder) {
        Ok(now) => now,
        Err(e) => {
            problems.add(
                ReadBackCheck::OtherFiles,
                format!("the folder cannot be listed: {e}"),
            );
            return;
        }
    };
    let root = rbl_export::export_root_name(expected.folder).unwrap_or("PIONEER");
    let owned: BTreeSet<String> = expected
        .before
        .manifest
        .iter()
        .flat_map(|m| &m.tracks)
        .filter(|t| !t.in_place && t.preserved != Some(true))
        .map(|t| path_key(&t.audio))
        .collect();
    let mut changed = Vec::new();
    for (path, was) in &expected.before.listing {
        let gone = !now.contains_key(path);
        let differs = now.get(path).is_some_and(|is| differs(was, is));
        if !gone && !differs {
            continue;
        }
        if export_writes(path, root) {
            continue;
        }
        let in_contents = path == "Contents" || path.starts_with("Contents/");
        let allowed = match was.kind {
            Kind::Dir => in_contents && gone,
            _ => in_contents && owned.contains(&path_key(path)),
        };
        if !allowed {
            changed.push(format!(
                "{path} {}",
                if gone { "was removed" } else { "changed" }
            ));
        }
    }
    if !changed.is_empty() {
        const SHOWN: usize = 5;
        let more = changed.len().saturating_sub(SHOWN);
        let mut detail = changed
            .into_iter()
            .take(SHOWN)
            .collect::<Vec<_>>()
            .join("; ");
        if more > 0 {
            let _ = write!(detail, "; and {more} more");
        }
        problems.add(
            ReadBackCheck::OtherFiles,
            format!("entries an export does not write changed: {detail}"),
        );
    }
}

/// 5. No stage (`.rbxport-staging-*`, `.rbxport-retired-*`) and no journal
///    (`.rbxport-publication`) left on the folder.
fn leftovers(folder: &Path, problems: &mut Problems) {
    let names: Vec<String> = match fs::read_dir(folder) {
        Ok(items) => items
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| {
                n == ".rbxport-publication"
                    || n.starts_with(".rbxport-staging-")
                    || n.starts_with(".rbxport-retired-")
            })
            .collect(),
        Err(e) => {
            problems.add(
                ReadBackCheck::Leftovers,
                format!("the folder cannot be listed: {e}"),
            );
            return;
        }
    };
    if !names.is_empty() {
        problems.add(
            ReadBackCheck::Leftovers,
            format!("left on the folder: {}", names.join(", ")),
        );
    }
}

/// 6. The `master.db` given has the SHA-256 it had at the start; each
///    selected track's audio and each share file the selection names keep
///    their size and time.
fn source(expected: &Expected<'_>, problems: &mut Problems) {
    match master_sha256(expected.master_db) {
        Ok(hash) if hash == expected.before.master_sha256 => {}
        Ok(_) => problems.add(
            ReadBackCheck::Source,
            format!(
                "{} changed during the export (its SHA-256 differs)",
                expected.master_db.display()
            ),
        ),
        Err(e) => problems.add(
            ReadBackCheck::Source,
            format!("{} cannot be read: {e}", expected.master_db.display()),
        ),
    }
    let changed: Vec<String> = expected
        .before
        .sources
        .iter()
        .filter(|(path, was)| stamp(path) != *was)
        .map(|(path, _)| path.display().to_string())
        .collect();
    if !changed.is_empty() {
        problems.add(
            ReadBackCheck::Source,
            format!(
                "source files changed during the export: {}",
                changed.join(", ")
            ),
        );
    }
}

/// The test hook (`testing::with_before_read_back`): run on the calling
/// thread just before the read-back, with the folder, so a test can change
/// a file beside the export and see the read-back name it.
pub(crate) mod hook {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;

    pub(crate) type Hook = Rc<dyn Fn(&Path)>;

    thread_local! {
        static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    }

    /// Runs this thread's hook, if one is set.
    pub(crate) fn run(folder: &Path) {
        let hook = HOOK.with(|h| h.borrow().clone());
        if let Some(hook) = hook {
            hook(folder);
        }
    }

    /// Sets (or with `None` clears) this thread's hook; gives the one it
    /// replaces.
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub(crate) fn replace(hook: Option<Hook>) -> Option<Hook> {
        HOOK.with(|h| h.replace(hook))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_an_export_writes_and_what_it_does_not() {
        for path in [
            ".rbxport-write.lock",
            ".rbxport-staging-abc/Contents/a.mp3",
            ".rbxport-publication",
            "PIONEER/USBANLZ/P016/0000875E/ANLZ0000.DAT",
            "PIONEER/Artwork/00001/a1.jpg",
            "PIONEER/rbxport/manifest.json",
            "PIONEER/rbxport/recovered-1/publication.json",
            "PIONEER/rekordbox/export.pdb",
            "PIONEER/rekordbox/exportLibrary.db-wal",
            "PIONEER/rekordbox/playlists3.sync",
        ] {
            assert!(export_writes(path, "PIONEER"), "{path}");
        }
        for path in [
            "Contents/a/b/c.mp3",
            "PIONEER/DEVSETTING.DAT",
            "PIONEER/MYSETTING.DAT",
            "PIONEER/rekordbox/other.db",
            "PIONEER/USBANLZX/a",
            ".PIONEER/USBANLZ/a",
            "music.mp3",
            "PIONEER",
        ] {
            assert!(!export_writes(path, "PIONEER"), "{path}");
        }
        assert!(export_writes(".PIONEER/USBANLZ/a", ".PIONEER"));
    }

    #[test]
    fn a_listing_compares_files_by_size_and_time_and_folders_by_kind() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("a")).unwrap();
        fs::write(dir.path().join("a/one"), b"1").unwrap();
        fs::write(dir.path().join("two"), b"2").unwrap();
        let before = listing(dir.path()).unwrap();
        assert_eq!(
            before.keys().map(String::as_str).collect::<Vec<_>>(),
            ["a", "a/one", "two"]
        );
        assert!(changes(&before, &before).is_empty());
        fs::write(dir.path().join("a/new"), b"n").unwrap();
        fs::write(dir.path().join("two"), b"22").unwrap();
        fs::remove_file(dir.path().join("a/one")).unwrap();
        let after = listing(dir.path()).unwrap();
        let found = changes(&before, &after);
        assert_eq!(found.added, ["a/new"]);
        assert_eq!(found.changed, ["two"]);
        assert_eq!(found.removed, ["a/one"]);
    }
}
