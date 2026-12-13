//! The export selection: upstream's app code, restated (decision 2 of
//! `docs/plans/usb-export.md`).
//!
//! rbxport's export crate takes built tracks and playlists; its app builds
//! them. This file is that building, mirrored function by function from
//! `src-tauri/src/commands.rs` at the pinned tag, each item naming its
//! source with `file:line`. The reads are the app's own: the index
//! (`rbl_index::Library`) and one `rbl_db::export_info` read, here on the
//! SDK's private copy of the library. `docs/upstream-tracking.md` (*App
//! rules the SDK restates*) lists these sources so every upstream bump
//! re-reads them.
//!
//! Departures, each the operator's (`docs/plans/usb-export.md`, *Decisions
//! recorded*):
//!
//! - [`source_audio`]: a path that is not absolute here is never tried,
//!   so nothing is read from the working directory (decision 6, with
//!   decision 11 of `docs/plans/more-edits.md` carried over).
//! - The app's locks (`edit_gate`, `analysis_write`) are not taken: the
//!   SDK reads a private copy no edit can change.
//! - Errors are the SDK's `LibraryError`, not the app's `AppError`; the
//!   app's words are kept where it has some.
//!
//! Nothing here writes, and nothing here recovers a folder: the folder's
//! manifest and rekordbox's record are read as they are, which is the
//! app's estimate's rule (`for_stick_inspected(..., recover_device:
//! false)`, `commands.rs:2076`; decision 10).

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::error::LibraryError;

/// What the selection reads: the copy's index and database, and the
/// library's share folder (the one beside the `master.db` given).
pub(crate) struct Source<'a> {
    pub index: &'a rbl_index::Library,
    pub db: &'a rbl_db::Library,
    pub share: &'a Path,
}

/// What an export is asked to write: the tracks, the playlists that name
/// them by index, and the library's My Tags.
///
/// `ExportSelection`, `commands.rs:1816`.
#[derive(Clone)]
pub(crate) struct ExportSelection {
    pub tracks: Vec<rbl_export::SourceTrack>,
    pub playlists: Vec<rbl_export::SourcePlaylist>,
    /// Every My Tag of the library, listed on the stick whole as rekordbox
    /// lists them.
    pub my_tags: Vec<rbl_export::SourceMyTag>,
    /// What the stick's sync record names: the library and its tree.
    pub sync: rbl_export::SyncSource,
    /// Add to what the stick holds rather than make it hold exactly this.
    pub keep_unlisted: bool,
}

/// A My Tag row as the export takes it.
///
/// `source_my_tag`, `commands.rs:1802`.
fn source_my_tag(tag: &rbl_db::export_info::MyTagRow) -> rbl_export::SourceMyTag {
    rbl_export::SourceMyTag {
        id: tag.id.parse().unwrap_or(0),
        seq: u32::try_from(tag.seq.max(0)).unwrap_or(u32::MAX),
        name: tag.name.clone(),
        attribute: u8::try_from(tag.attribute.clamp(0, 255)).unwrap_or(0),
        parent: tag.parent.parse().unwrap_or(0),
    }
}

/// What exporting the folder at `folder` writes, in tree order: the
/// playlists (plain and intelligent) under it at any depth, and the folder
/// itself with every folder under it, so empty ones keep their place.
///
/// `folder_contents`, `commands.rs:1833`.
pub(crate) fn folder_contents(
    playlists: &rbl_index::Playlists,
    folder: usize,
) -> (Vec<usize>, Vec<usize>) {
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); playlists.len()];
    for index in 0..playlists.len() {
        if let Some(parent) = playlists
            .parent
            .get(index)
            .copied()
            .filter(|&p| p != rbl_index::NO_ID)
        {
            if let Some(bucket) = children.get_mut(parent as usize) {
                bucket.push(index);
            }
        }
    }
    let (mut leaves, mut folders) = (Vec::new(), Vec::new());
    // Iterative, with a visited set, as the tree builder is: a corrupt
    // parent cycle must not loop forever.
    let mut visited = vec![false; playlists.len()];
    let mut stack = vec![folder];
    while let Some(index) = stack.pop() {
        match visited.get_mut(index) {
            Some(seen) if !*seen => *seen = true,
            _ => continue,
        }
        if playlists.is_folder(index) {
            folders.push(index);
            if let Some(under) = children.get(index) {
                stack.extend(under.iter().rev());
            }
        } else {
            leaves.push(index);
        }
    }
    (leaves, folders)
}

/// Each playlist and folder id's place in the tree read top to bottom: a
/// folder, then what is inside it, each level in `Seq` order (a tie by row).
///
/// `tree_rank`, `commands.rs:1866`.
fn tree_rank(playlists: &rbl_index::Playlists) -> HashMap<u64, usize> {
    let mut children: HashMap<u32, Vec<usize>> = HashMap::new();
    for index in 0..playlists.len() {
        let parent = playlists
            .parent
            .get(index)
            .copied()
            .unwrap_or(rbl_index::NO_ID);
        children.entry(parent).or_default().push(index);
    }
    for siblings in children.values_mut() {
        siblings.sort_by_key(|&i| (playlists.seq.get(i).copied().unwrap_or(0), i));
    }
    let mut rank = HashMap::new();
    let mut visited = vec![false; playlists.len()];
    let mut stack: Vec<usize> = children
        .get(&rbl_index::NO_ID)
        .map(|c| c.iter().rev().copied().collect())
        .unwrap_or_default();
    while let Some(index) = stack.pop() {
        match visited.get_mut(index) {
            Some(seen) if !*seen => *seen = true,
            _ => continue,
        }
        rank.insert(playlists.ids.get(index).copied().unwrap_or(0), rank.len());
        if let Some(under) = u32::try_from(index).ok().and_then(|i| children.get(&i)) {
            stack.extend(under.iter().rev());
        }
    }
    rank
}

/// A failed `rbl_db::export_info` read, with upstream's message.
fn unreadable(e: &impl std::fmt::Display) -> LibraryError {
    LibraryError::Unreadable(format!("cannot read what the export needs: {e}"))
}

impl ExportSelection {
    /// The union of these playlists, each track read once however many of
    /// them hold it.
    ///
    /// `ExportSelection::from_playlists`, `commands.rs:1897`.
    pub(crate) fn from_playlists(
        source: &Source<'_>,
        playlist_ids: &[String],
        automatic: bool,
    ) -> Result<Self, LibraryError> {
        Self::from_playlists_and_tracks(source, playlist_ids, &[], automatic)
    }

    /// [`Self::from_playlists`] with tracks that go on the stick in no
    /// playlist: what Export Track put there, and what a stick's record
    /// says was put there before. An id that is not a playlist or folder of
    /// the tree is `UnknownPlaylist` (the app's "That playlist is not in the
    /// library."); a loose track the library no longer has is left off
    /// without a word, as the app leaves it.
    ///
    /// `ExportSelection::from_playlists_and_tracks`, `commands.rs:1912`.
    #[allow(clippy::too_many_lines, reason = "the app's function, restated whole")]
    pub(crate) fn from_playlists_and_tracks(
        source: &Source<'_>,
        playlist_ids: &[String],
        loose: &[u64],
        automatic: bool,
    ) -> Result<Self, LibraryError> {
        let library = source.index;
        // Named first and read after: `source_rows` takes the playlists
        // itself, so the guard is let go before it is asked.
        let mut named: Vec<(u64, String, rbl_index::TrackSource)> =
            Vec::with_capacity(playlist_ids.len());
        // Folders asked for by name, kept on the stick even when nothing
        // under them is a playlist.
        let mut chosen_folders: Vec<u64> = Vec::new();
        {
            let playlists = library.playlists();
            let mut seen = HashSet::new();
            for id in playlist_ids {
                let Some(index) = id
                    .parse::<u64>()
                    .ok()
                    .and_then(|numeric| playlists.index_of(numeric))
                else {
                    return Err(LibraryError::UnknownPlaylist(id.clone()));
                };
                // A folder has no tracks of its own: exported as a playlist
                // it would land on the stick empty.
                let (leaves, folders) = if playlists.is_folder(index) {
                    folder_contents(&playlists, index)
                } else {
                    (vec![index], Vec::new())
                };
                chosen_folders.extend(
                    folders
                        .into_iter()
                        .filter_map(|folder| playlists.ids.get(folder).copied()),
                );
                for index in leaves {
                    if !seen.insert(index) {
                        continue;
                    }
                    let source = if playlists.is_smart(index) {
                        rbl_index::TrackSource::SmartPlaylist(index)
                    } else {
                        rbl_index::TrackSource::Playlist(index)
                    };
                    named.push((
                        playlists.ids.get(index).copied().unwrap_or(0),
                        playlists.name(index).to_owned(),
                        source,
                    ));
                }
            }
        }
        let rows_of: Vec<Vec<u32>> = named
            .iter()
            .map(|(_, _, source)| library.source_rows(source))
            .collect();
        // A loose track the library no longer has is left off without a
        // word: the stick's record outlives the track.
        let loose_rows: Vec<u32> = loose
            .iter()
            .filter_map(|&id| library.row_of_id(id))
            .collect();

        // What the index does not hold: the My Tags, and the other places a
        // cloud-synced file may be. One read for the whole selection.
        let ids: Vec<String> = rows_of
            .iter()
            .flatten()
            .chain(loose_rows.iter())
            .map(|&row| {
                library
                    .ids
                    .get(row as usize)
                    .copied()
                    .unwrap_or(0)
                    .to_string()
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        // When each plain playlist's entries last changed, which a stick
        // rekordbox synced keeps in its record.
        let plain: Vec<u64> = named
            .iter()
            .filter(|(_, _, source)| matches!(source, rbl_index::TrackSource::Playlist(_)))
            .map(|(id, _, _)| *id)
            .collect();
        let conn = source.db.connection();
        let my_tags = rbl_db::export_info::my_tags(conn).map_err(|e| unreadable(&e))?;
        let extras = rbl_db::export_info::track_extras(conn, &ids).map_err(|e| unreadable(&e))?;
        let db_id = rbl_db::export_info::db_id(conn).map_err(|e| unreadable(&e))?;
        let cloud_db_id = rbl_db::export_info::cloud_db_id(conn).map_err(|e| unreadable(&e))?;
        let entries_changed = rbl_db::export_info::playlist_entries_changed(conn, &plain)
            .map_err(|e| unreadable(&e))?;
        // The whole tree goes along; the record keeps the ticked playlists
        // and the folders above them.
        let tree = {
            let playlists = library.playlists();
            (0..playlists.len())
                .map(|index| rbl_export::SyncNode {
                    id: playlists.ids.get(index).copied().unwrap_or(0),
                    parent: match playlists.parent.get(index).copied() {
                        Some(parent) if parent != rbl_index::NO_ID => {
                            playlists.ids.get(parent as usize).copied().unwrap_or(0)
                        }
                        _ => 0,
                    },
                    attribute: playlists.attribute.get(index).copied().unwrap_or(0),
                })
                .collect()
        };
        let sync = rbl_export::SyncSource {
            db_id,
            tree,
            automatic,
            cloud_db_id,
        };
        let my_tags: Vec<rbl_export::SourceMyTag> = my_tags.iter().map(source_my_tag).collect();

        let mut tracks: Vec<rbl_export::SourceTrack> = Vec::new();
        let mut position: HashMap<u32, usize> = HashMap::new();
        let mut source_playlists = Vec::with_capacity(named.len());
        for ((id, name, _), rows) in named.into_iter().zip(rows_of) {
            let mut track_indices = Vec::with_capacity(rows.len());
            for row in rows {
                let at = if let Some(at) = position.get(&row) {
                    *at
                } else {
                    let content = library
                        .ids
                        .get(row as usize)
                        .copied()
                        .unwrap_or(0)
                        .to_string();
                    let extra = extras.get(&content).cloned().unwrap_or_default();
                    tracks.push(source_track(library, source.share, row, &extra));
                    let at = tracks.len() - 1;
                    position.insert(row, at);
                    at
                };
                track_indices.push(at);
            }
            let entries_changed_ms = entries_changed.get(&id).copied();
            source_playlists.push(rbl_export::SourcePlaylist {
                device_id: 0,
                device_only: false,
                parent_id: 0,
                folder: false,
                id,
                name,
                track_indices,
                entries_changed_ms,
            });
        }
        for row in loose_rows {
            if let std::collections::hash_map::Entry::Vacant(entry) = position.entry(row) {
                let content = library
                    .ids
                    .get(row as usize)
                    .copied()
                    .unwrap_or(0)
                    .to_string();
                let extra = extras.get(&content).cloned().unwrap_or_default();
                tracks.push(source_track(library, source.share, row, &extra));
                entry.insert(tracks.len() - 1);
            }
        }
        // Include ancestors as actual folder rows in both USB databases.
        let tree_view = library.playlists();
        let mut ancestors = HashSet::new();
        for p in &mut source_playlists {
            p.parent_id = sync
                .tree
                .iter()
                .find(|n| n.id == p.id)
                .map_or(0, |n| n.parent);
            let mut parent = p.parent_id;
            while parent != 0 && ancestors.insert(parent) {
                parent = sync
                    .tree
                    .iter()
                    .find(|n| n.id == parent)
                    .map_or(0, |n| n.parent);
            }
        }
        for folder in chosen_folders {
            let mut next = folder;
            while next != 0 && ancestors.insert(next) {
                next = sync
                    .tree
                    .iter()
                    .find(|n| n.id == next)
                    .map_or(0, |n| n.parent);
            }
        }
        let mut folders = Vec::new();
        for id in ancestors {
            let Some(index) = tree_view.index_of(id) else {
                return Err(LibraryError::Internal(
                    "Missing playlist ancestor".to_owned(),
                ));
            };
            folders.push(rbl_export::SourcePlaylist {
                device_id: 0,
                device_only: false,
                id,
                name: tree_view.name(index).to_owned(),
                parent_id: sync
                    .tree
                    .iter()
                    .find(|n| n.id == id)
                    .map_or(0, |n| n.parent),
                folder: true,
                track_indices: Vec::new(),
                entries_changed_ms: None,
            });
        }
        folders.append(&mut source_playlists);
        source_playlists = folders;
        // The library tree's own order, folders and playlists as the tree
        // lists them: the exporter numbers siblings in the order given, and
        // the ancestors were gathered in id order.
        let rank = tree_rank(&tree_view);
        source_playlists.sort_by_key(|p| rank.get(&p.id).copied().unwrap_or(usize::MAX));
        Ok(Self {
            tracks,
            playlists: source_playlists,
            my_tags,
            sync,
            keep_unlisted: false,
        })
    }

    /// This selection with the loose tracks the folder's record names
    /// added, so an export keeps what Export Track put there. "Delete music
    /// not in any playlist" is off (the app's default,
    /// `src/lib/preferences.ts:434`), and nothing is recovered: the manifest
    /// is read as it is (`recover_device: false`, the app's estimate). The
    /// selection itself when the record names none it does not hold.
    ///
    /// `ExportSelection::for_stick_inspected`, `commands.rs:2076` (called by
    /// `for_stick`, `:2064`).
    pub(crate) fn for_stick_inspected<'a>(
        &'a self,
        source: &Source<'_>,
        destination: &Path,
    ) -> Result<Cow<'a, Self>, LibraryError> {
        let recorded = rbl_export::Manifest::load(destination)
            .filter(|m| m.db_id == self.sync.db_id)
            .map(|m| m.loose)
            .unwrap_or_default();
        let held: HashSet<u64> = self.tracks.iter().map(|t| t.id).collect();
        let missing: Vec<u64> = recorded
            .into_iter()
            .filter(|id| !held.contains(id))
            .collect();
        if missing.is_empty() {
            return Ok(Cow::Borrowed(self));
        }
        let playlist_ids: Vec<String> = self
            .playlists
            .iter()
            .filter(|p| !p.folder)
            .map(|p| p.id.to_string())
            .collect();
        let loose: Vec<u64> = self
            .tracks
            .iter()
            .enumerate()
            .filter(|(index, _)| {
                !self
                    .playlists
                    .iter()
                    .any(|p| p.track_indices.contains(index))
            })
            .map(|(_, t)| t.id)
            .chain(missing)
            .collect();
        let mut kept =
            Self::from_playlists_and_tracks(source, &playlist_ids, &loose, self.sync.automatic)?;
        kept.keep_unlisted = self.keep_unlisted;
        Ok(Cow::Owned(kept))
    }
}

/// The library playlists a folder holds from this library, in the order
/// its manifest lists them, and whether its record asks for automatic sync.
///
/// Only a manifest written from this library counts. A manifest from before
/// rbxport recorded the library counts when rekordbox's sync record names
/// this library. Folders, playlists since deleted from the library, and the
/// folder's own playlists are left out: an export with `keep_unlisted` keeps
/// them as the folder has them.
///
/// `held_on_stick`, `commands.rs:1339`. The app reads the `DBID` from its
/// open library; here it is read from the copy, `0` when it cannot be read,
/// as there.
pub(crate) fn held_on_stick(source: &Source<'_>, stick: &Path) -> (Vec<String>, bool) {
    let Some(manifest) = rbl_export::Manifest::load(stick) else {
        return (Vec::new(), false);
    };
    let db_id = rbl_db::export_info::db_id(source.db.connection()).unwrap_or(0);
    let record = rbl_export::sync_record::read(stick);
    let ours = manifest.db_id == db_id
        || (manifest.db_id == 0 && db_id != 0 && record.as_ref().is_some_and(|r| r.db_id == db_id));
    if !ours {
        return (Vec::new(), false);
    }
    let playlists = source.index.playlists();
    let held = manifest
        .playlists
        .iter()
        .filter(|p| {
            !p.folder
                && !p.device_only
                && p.library_id != 0
                && playlists.index_of(p.library_id).is_some()
        })
        .map(|p| p.library_id.to_string())
        .collect();
    (held, record.is_some_and(|r| r.automatic))
}

/// What Export Playlist and Export Folder write to `stick`: what it already
/// holds, then each of `chosen` (a playlist or a folder) after it, in the
/// order given. The app takes one; several are what its runs one after
/// another leave on the folder, in one publication (*Chosen for cycle 4*).
///
/// `playlist_export_selection`, `commands.rs:1360`, with "Delete music not
/// in any playlist" off. The app's `!stick.is_dir()` refusal is the
/// preview's folder guard, before this.
pub(crate) fn playlist_export_selection(
    source: &Source<'_>,
    stick: &Path,
    chosen: &[String],
) -> Result<ExportSelection, LibraryError> {
    let (mut playlists, automatic) = held_on_stick(source, stick);
    for id in chosen {
        if !playlists.iter().any(|held| held == id) {
            playlists.push(id.clone());
        }
    }
    let mut selection = ExportSelection::from_playlists(source, &playlists, automatic)?;
    selection.keep_unlisted = true;
    let kept = selection.for_stick_inspected(source, stick)?;
    Ok(match kept {
        Cow::Owned(kept) => kept,
        Cow::Borrowed(_) => selection,
    })
}

/// What Export Track writes to `stick`: what it already holds, with
/// `tracks` added in no playlist.
///
/// `track_export_selection`, `commands.rs:1698`. As there, the manifest's
/// loose tracks are taken whichever library wrote it (an export to another
/// library's folder is refused by upstream's export itself), and an id that
/// does not parse is left out (the SDK refuses one before this).
pub(crate) fn track_export_selection(
    source: &Source<'_>,
    stick: &Path,
    playlists: &[String],
    tracks: &[String],
) -> Result<ExportSelection, LibraryError> {
    let (mut held, automatic) = held_on_stick(source, stick);
    // The SDK's one addition: the playlists asked in the same request,
    // after the held ones, as an Export Playlist run just before would have
    // left them held (*Chosen for cycle 4*). Empty for Export Track alone.
    for id in playlists {
        if !held.iter().any(|h| h == id) {
            held.push(id.clone());
        }
    }
    let mut loose = rbl_export::Manifest::load(stick)
        .map(|m| m.loose)
        .unwrap_or_default();
    for id in tracks.iter().filter_map(|t| t.parse::<u64>().ok()) {
        if !loose.contains(&id) {
            loose.push(id);
        }
    }
    let mut selection =
        ExportSelection::from_playlists_and_tracks(source, &held, &loose, automatic)?;
    selection.keep_unlisted = true;
    Ok(selection)
}

/// One library row as the export wants it, analysis read from the share
/// tree, and what the index does not hold from `extra`.
///
/// `source_track`, `commands.rs:2107`.
fn source_track(
    library: &rbl_index::Library,
    share: &Path,
    row: u32,
    extra: &rbl_db::export_info::TrackExtras,
) -> rbl_export::SourceTrack {
    let i = row as usize;
    // What analysis wrote, from the row as it is now.
    let analysed = extra.analysis.as_ref();
    let analysis_path = analysed.map_or_else(
        || library.analysis_path.get(i),
        |a| a.analysis_path.as_str(),
    );
    let artwork_path =
        analysed.map_or_else(|| library.artwork_path.get(i), |a| a.artwork_path.as_str());
    // The library's own image, share-relative like the analysis.
    let artwork = Some(artwork_path)
        .filter(|p| !p.is_empty())
        .map(|p| share.join(p.trim_start_matches(['/', '\\'])));
    rbl_export::SourceTrack {
        cues: Some(extra.cues.clone()),
        metadata: extra.metadata.clone(),
        device: None,
        // The content id is how a second export to the same stick
        // recognises a track it has already written.
        id: library.ids.get(i).copied().unwrap_or(0),
        source_path: source_audio(library.folder_path.get(i), &extra.alternate_paths),
        artwork,
        my_tags: extra
            .my_tags
            .iter()
            .filter_map(|t| t.parse().ok())
            .collect(),
        title: library.title.get(i).to_owned(),
        artist: library.artist_name(row).to_owned(),
        album: library.album_name(row).to_owned(),
        genre: library.genre_name(row).to_owned(),
        label: library.label_name(row).to_owned(),
        key: analysed.map_or_else(|| library.key_name(row).to_owned(), |a| a.key.clone()),
        comment: library.comment.get(i).to_owned(),
        date_added: library.date_added.get(i).to_owned(),
        release_date: library.release_date.get(i).to_owned(),
        bpm_x100: analysed.map_or_else(
            || library.bpm_x100.get(i).copied().unwrap_or(0),
            |a| a.bpm_x100,
        ),
        duration_sec: u16::try_from(analysed.map_or_else(
            || library.length_sec.get(i).copied().unwrap_or(0),
            |a| a.length_sec,
        ))
        .unwrap_or(u16::MAX),
        rating: library.rating.get(i).copied().unwrap_or(0),
        color_id: library.color.get(i).copied().unwrap_or(0),
        bitrate: library.bitrate.get(i).copied().unwrap_or(0),
        sample_rate: library.sample_rate.get(i).copied().unwrap_or(0),
        file_size: library.file_size.get(i).copied().unwrap_or(0),
        year: library.year.get(i).copied().unwrap_or(0),
        analysis: Vec::new(),
        analysis_source: (!analysis_path.is_empty())
            .then(|| share.join(analysis_path.trim_start_matches(['/', '\\']))),
        source_unavailable: false,
        fallback: None,
        prepared_audio: None,
        preparation_error: None,
        retained_reason: None,
        cache_bypass: false,
    }
}

/// Whether the export can read the audio at `path`: an absolute path here
/// that is a file (links followed, as the app's `is_file`). A path that is
/// not absolute here is never looked at: it would be read from the working
/// directory (decision 11 of `docs/plans/more-edits.md`, carried into
/// decision 6; a marked departure).
pub(crate) fn readable_audio(path: &Path) -> bool {
    path.is_absolute() && path.is_file()
}

/// Where a track's audio is read from: `FolderPath` when it is a file,
/// else the first of the row's other paths (`rb_LocalFolderPath`, then
/// `OrgFolderPath`) that is; none of them leaves `FolderPath`, so the
/// export reports the track under the name the row gives.
///
/// `source_audio`, `commands.rs:2711`, with [`readable_audio`] for
/// `is_file` (decision 6 with decision 11 carried over).
pub(crate) fn source_audio(folder_path: &str, alternates: &[String]) -> PathBuf {
    let first = PathBuf::from(folder_path);
    if readable_audio(&first) {
        return first;
    }
    alternates
        .iter()
        .map(PathBuf::from)
        .find(|p| readable_audio(p))
        .unwrap_or(first)
}

/// Where a track whose stored path is not absolute here is pointed for
/// upstream's export: a folder at the file system's root that does not
/// exist (checked before each call), so upstream finds no file, skips the
/// track (or keeps the folder's copy, as for any missing source) and
/// never reads the working directory. The same path every call, so an
/// unchanged selection stays up to date.
#[cfg(unix)]
const NOT_HERE: &str = "/.rbx-sdk-path-not-absolute-here";

/// Where a path that is not absolute here goes: under [`NOT_HERE`] when
/// nothing is there, else under `private`, a private folder of the call
/// (the library copy's for the preview, the export's own for the write): a
/// new path each call, so such a selection is never up to date, but still
/// never read from the working directory.
fn not_here_base(private: &Path) -> PathBuf {
    #[cfg(unix)]
    if std::fs::symlink_metadata(NOT_HERE).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    {
        return PathBuf::from(NOT_HERE);
    }
    private.join("not-absolute-here")
}

/// Decision 11 carried into decision 6, the firm requirement of
/// `docs/plans/usb-export.md` (*The write*, step 5): a track whose stored
/// path is not absolute here (the only path the selection leaves as it is
/// when none of a row's paths is a file) never reaches upstream's export
/// with that path, which upstream would read from the working directory.
/// It is handed over as a path that names no file (in a folder that does
/// not exist, by the path's SHA-256), so upstream treats it as any missing
/// source: skipped and reported, or the folder's copy kept with a
/// `source-unavailable` warning, as the app does for a missing file. The
/// preview hands upstream's estimate the same path, so the two agree.
///
/// The path is what upstream records: it is a key of the manifest's
/// `generation.inputs` on the folder (with no revision, as for any missing
/// source).
pub(crate) fn keep_from_upstream(tracks: &mut [rbl_export::SourceTrack], private: &Path) {
    let base = not_here_base(private);
    for track in tracks.iter_mut() {
        if !track.source_path.is_absolute() {
            let name = crate::sha256::sha256_hex(track.source_path.to_string_lossy().as_bytes());
            track.source_path = base.join(name);
        }
    }
}

/// One selected track whose audio is not there to read, with the selected
/// playlists that hold it.
pub(crate) struct MissingFile {
    pub id: String,
    pub title: String,
    pub path: String,
    /// `(playlist id, breadcrumb)`, in selection order.
    pub playlists: Vec<(String, String)>,
}

/// The selection's tracks whose audio `exists` says is not there, each
/// with the selected playlists that hold it (once per playlist however
/// often it repeats there) and their folder breadcrumbs.
///
/// `missing_export_files`, `commands.rs:1482`, called with
/// [`readable_audio`] for the app's `Path::is_file` (`:1474`).
pub(crate) fn missing_export_files(
    selection: &ExportSelection,
    exists: impl Fn(&Path) -> bool,
) -> Vec<MissingFile> {
    let mut files = Vec::new();
    let positions: Vec<_> = selection
        .tracks
        .iter()
        .map(|track| {
            if exists(&track.source_path) {
                return None;
            }
            let at = files.len();
            files.push(MissingFile {
                id: track.id.to_string(),
                title: if track.title.is_empty() {
                    "Untitled track".to_owned()
                } else {
                    track.title.clone()
                },
                path: track.source_path.to_string_lossy().into_owned(),
                playlists: Vec::new(),
            });
            Some(at)
        })
        .collect();
    if files.is_empty() {
        return files;
    }
    let by_id: HashMap<_, _> = selection
        .playlists
        .iter()
        .map(|playlist| (playlist.id, playlist))
        .collect();
    for playlist in selection
        .playlists
        .iter()
        .filter(|playlist| !playlist.folder)
    {
        // Repeated entries of one track are one containing playlist, while
        // another selected playlist containing that track is still listed.
        let mut seen = HashSet::new();
        let missing: Vec<_> = playlist
            .track_indices
            .iter()
            .filter_map(|&index| positions.get(index).copied().flatten())
            .filter(|&index| seen.insert(index))
            .collect();
        if missing.is_empty() {
            continue;
        }
        let path = breadcrumb(playlist, &by_id);
        for at in missing {
            if let Some(file) = files.get_mut(at) {
                file.playlists.push((playlist.id.to_string(), path.clone()));
            }
        }
    }
    files
}

/// A playlist's names from the top of the selection's tree down to it,
/// joined with ` / `: the folder breadcrumb of `missing_export_files`
/// (`commands.rs:1510` to `:1519`).
pub(crate) fn breadcrumb(
    playlist: &rbl_export::SourcePlaylist,
    by_id: &HashMap<u64, &rbl_export::SourcePlaylist>,
) -> String {
    let mut parts = vec![playlist.name.as_str()];
    let mut parent = playlist.parent_id;
    let mut visited = HashSet::from([playlist.id]);
    while parent != 0 && visited.insert(parent) {
        let Some(folder) = by_id.get(&parent).filter(|folder| folder.folder) else {
            break;
        };
        parts.push(folder.name.as_str());
        parent = folder.parent_id;
    }
    parts.reverse();
    parts.join(" / ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_relative_or_missing_path_is_never_the_source_and_the_stored_one_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mp3");
        std::fs::write(&file, b"x").unwrap();
        let shown = file.to_string_lossy().into_owned();
        // The stored path when it is a file.
        assert_eq!(source_audio(&shown, &[]), file);
        // The first alternate that is a file, in order.
        let gone = dir.path().join("gone.mp3").to_string_lossy().into_owned();
        assert_eq!(
            source_audio(&gone, &["relative/a.mp3".into(), shown.clone()]),
            file
        );
        // None: the stored path, as the app leaves it.
        assert_eq!(
            source_audio(&gone, &["also/gone.mp3".into()]),
            PathBuf::from(&gone)
        );
        // A relative path is never tried, even when the working directory
        // holds that file: it is listed missing.
        assert!(!readable_audio(Path::new("Cargo.toml")));
        assert!(
            Path::new("Cargo.toml").is_file(),
            "the crate's own manifest"
        );
        assert_eq!(
            source_audio("Cargo.toml", &["src/lib.rs".into()]),
            PathBuf::from("Cargo.toml")
        );
        // A folder is not audio.
        assert!(!readable_audio(dir.path()));
    }

    fn selection_of(
        tracks: Vec<rbl_export::SourceTrack>,
        playlists: Vec<rbl_export::SourcePlaylist>,
    ) -> ExportSelection {
        ExportSelection {
            tracks,
            playlists,
            my_tags: Vec::new(),
            sync: rbl_export::SyncSource::default(),
            keep_unlisted: false,
        }
    }

    /// The app's own test, restated
    /// (`missing_export_context_checks_each_selected_track_once_without_library_access`,
    /// `commands.rs:5200`): one check per track, never one per entry, and
    /// each containing playlist once with its breadcrumb.
    #[test]
    fn each_selected_track_is_checked_once_and_named_with_its_playlists() {
        use rbl_export::{SourcePlaylist, SourceTrack};
        let checked = std::cell::Cell::new(0);
        let selection = selection_of(
            vec![
                SourceTrack {
                    id: 1,
                    title: "Play".into(),
                    source_path: "same.wav".into(),
                    ..Default::default()
                },
                SourceTrack {
                    id: 2,
                    title: "Play".into(),
                    source_path: "same.wav".into(),
                    ..Default::default()
                },
                SourceTrack {
                    id: 3,
                    title: String::new(),
                    source_path: "present.wav".into(),
                    ..Default::default()
                },
            ],
            vec![
                SourcePlaylist {
                    id: 7,
                    name: "Folder".into(),
                    folder: true,
                    track_indices: vec![0],
                    ..Default::default()
                },
                SourcePlaylist {
                    id: 8,
                    name: "Play".into(),
                    parent_id: 7,
                    track_indices: vec![0, 0, 2, usize::MAX],
                    ..Default::default()
                },
                SourcePlaylist {
                    id: 9,
                    name: "Play".into(),
                    track_indices: vec![0, 1],
                    ..Default::default()
                },
            ],
        );
        let files = missing_export_files(&selection, |path| {
            checked.set(checked.get() + 1);
            path == Path::new("present.wav")
        });
        assert_eq!(
            checked.get(),
            3,
            "one existence check per unique export track"
        );
        assert_eq!(
            files.len(),
            2,
            "identity is not inferred from a shared title or path"
        );
        assert_eq!((files[0].id.as_str(), files[1].id.as_str()), ("1", "2"));
        let named = |at: usize| -> Vec<(&str, &str)> {
            files[at]
                .playlists
                .iter()
                .map(|(id, path)| (id.as_str(), path.as_str()))
                .collect()
        };
        assert_eq!(named(0), [("8", "Folder / Play"), ("9", "Play")]);
        assert_eq!(named(1), [("9", "Play")]);
    }

    /// The app's own test, restated
    /// (`missing_export_context_bounds_malformed_folder_ancestry`,
    /// `commands.rs:5229`): a parent cycle or a parent not selected ends the
    /// breadcrumb; a track with no title is `Untitled track`.
    #[test]
    fn a_malformed_ancestry_ends_the_breadcrumb() {
        use rbl_export::{SourcePlaylist, SourceTrack};
        let selection = selection_of(
            vec![SourceTrack {
                id: 1,
                ..Default::default()
            }],
            vec![
                SourcePlaylist {
                    id: 7,
                    parent_id: 7,
                    name: "Cycle".into(),
                    folder: true,
                    ..Default::default()
                },
                SourcePlaylist {
                    id: 8,
                    parent_id: 7,
                    name: "Play".into(),
                    track_indices: vec![0],
                    ..Default::default()
                },
                SourcePlaylist {
                    id: 9,
                    parent_id: 99,
                    name: "Other".into(),
                    track_indices: vec![0],
                    ..Default::default()
                },
            ],
        );
        let files = missing_export_files(&selection, |_| false);
        assert_eq!(files[0].title, "Untitled track");
        let paths: Vec<&str> = files[0].playlists.iter().map(|(_, p)| p.as_str()).collect();
        assert_eq!(paths, ["Cycle / Play", "Other"]);
    }
}
