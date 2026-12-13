//! The folder reads (`docs/usb-export.md`, *Reads*): [`read_folder`], what
//! a folder holds, and [`verify_folder`], upstream's read-back of its
//! databases. Reads only, as the app's device read
//! (`device_sync_state`, `src-tauri/src/commands.rs:1731`):
//!
//! - the folder's lock is asked for without waiting (upstream's
//!   `try_read_lease`, which opens an existing lock file for reading and
//!   makes none): a writer holds it, and the folder is `busy` and not read
//!   further;
//! - a pending journal (`rbl_export::recovery_pending`) is reported, never
//!   recovered (decision 10: only an export recovers), and the folder is
//!   not read further: its files may be half of two generations;
//! - everything else is read with upstream's readers: the manifest
//!   (`Manifest::load`), rekordbox's record (`sync_record::read`), both
//!   libraries (`snapshot::Snapshot::read`: `export.pdb` parsed, and
//!   `exportLibrary.db` opened read-only), and `verify_databases`. Not
//!   `rbl_export::verify` (`lib.rs:2992`) or
//!   `device_library::read_without_recovery`: the first recovers first, and
//!   the second waits on a writer.
//!
//! The write's folder checks (`folder::check`: no link, not `/`, the home
//! folder or beside the library) are not made: nothing here writes, so a
//! folder is read wherever it is.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Component, Path};

use rbl_export::snapshot::{Library, Snapshot};

use super::folder::{self, Held};
use super::model::{
    FolderInfo, FolderLibraries, FolderPlaylist, FolderSelected, FolderState, FolderVerify,
};
use crate::error::LibraryError;
use crate::library::{guard, LibraryCopy};
use crate::version::USB_SCHEMA_VERSION;

/// The two export roots, in upstream's order (`export_root_name_with`,
/// `crates/rbl-export/src/lib.rs:540`).
const ROOTS: [&str; 2] = ["PIONEER", ".PIONEER"];

/// What `folder` holds: its state, its export root and libraries, who
/// wrote it, and its playlists. With `library` (a private copy), also
/// whether the export is that library's (`this_library`, by the app's
/// `held_on_stick` rule), the playlists the app would tick again for it
/// (`selected`) and its automatic sync (`automatic`).
///
/// Writes nothing, never recovers an interrupted export and never waits on
/// a writer: a folder whose lock another program holds is
/// [`FolderState::Busy`], one with an interrupted export's journal is
/// [`FolderState::RecoveryPending`], and neither is read further. An
/// export library upstream's reader refuses (libraries under both roots, a
/// file that does not parse) is reported in `unreadable`, with what could
/// be read besides.
///
/// `Err`: the folder is not there or is not a folder (`NotFound`), its
/// lock file cannot be opened for an I/O reason (`Io`), or a reader
/// panicked (`Internal`).
pub fn read_folder(
    folder: &Path,
    library: Option<&LibraryCopy>,
) -> Result<FolderInfo, LibraryError> {
    guard("reading the folder", || read(folder, library))?
}

/// Upstream's own read-back of `folder`'s databases
/// (`rbl_export::verify_databases`), without recovery: both libraries
/// parse, agree, and hold valid track records; and, the SDK's own, every
/// audio file the libraries name is a file on the folder (upstream's
/// databases-only verification does not look at audio). Analysis files are
/// not read (`analysis_present`, `hot_cues` and `memory_cues` are `null`).
///
/// Writes nothing, never recovers and never waits: a busy folder or one
/// with a pending journal is not verified (`ok` false, its `state` says
/// why). What upstream's reader cannot read is in `errors`.
///
/// `Err` as for [`read_folder`].
pub fn verify_folder(folder: &Path) -> Result<FolderVerify, LibraryError> {
    guard("verifying the folder", || verify(folder))?
}

/// The folder is there and is a folder (a link to one is followed: this is
/// a read).
fn existing(folder: &Path) -> Result<(), LibraryError> {
    match fs::metadata(folder) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(LibraryError::NotFound(format!(
            "{} is not a folder",
            folder.display()
        ))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(LibraryError::NotFound(format!(
            "{} does not exist",
            folder.display()
        ))),
        Err(e) => Err(LibraryError::Io(e)),
    }
}

/// The lease and the journal: `Ok(Err(state))` when the folder is not to
/// be read further (`busy`, `recovery_pending`), else the lease (`None`
/// when the folder has no lock file), held while the folder is read.
fn open(folder: &Path) -> Result<Result<Option<fs::File>, FolderState>, LibraryError> {
    existing(folder)?;
    let Ok(lease) = folder::lease(folder)? else {
        return Ok(Err(FolderState::Busy));
    };
    if rbl_export::recovery_pending(folder) {
        return Ok(Err(FolderState::RecoveryPending));
    }
    Ok(Ok(lease))
}

fn not_read(folder: &Path, state: FolderState) -> FolderInfo {
    FolderInfo {
        schema_version: USB_SCHEMA_VERSION,
        folder: folder.display().to_string(),
        state,
        root: None,
        both_roots: false,
        libraries: None,
        writer: None,
        db_id: None,
        this_library: None,
        written: None,
        tracks: None,
        loose: Vec::new(),
        playlists: Vec::new(),
        selected: None,
        automatic: None,
        libraries_agree: None,
        unreadable: None,
    }
}

/// Whether `root` holds a library by upstream's rule
/// (`export_root_name_with`'s `present`, `lib.rs:541`).
fn present(folder: &Path, root: &str) -> bool {
    let dir = folder.join(root);
    dir.join("rekordbox/export.pdb").exists()
        || dir.join("rekordbox/exportLibrary.db").exists()
        || dir.join("DEVSETTING.DAT").exists()
}

fn libraries(folder: &Path, roots: &[&str]) -> FolderLibraries {
    let any = |relative: &str| roots.iter().any(|r| folder.join(r).join(relative).exists());
    FolderLibraries {
        device_library: any("rekordbox/export.pdb"),
        my_tags: any("rekordbox/exportExt.pdb"),
        one_library: any("rekordbox/exportLibrary.db"),
        xdj_r1: roots.iter().any(|r| folder.join(r).join("DBH").is_dir()),
    }
}

fn read(folder: &Path, library: Option<&LibraryCopy>) -> Result<FolderInfo, LibraryError> {
    let _lease = match open(folder)? {
        Ok(lease) => lease,
        Err(state) => return Ok(not_read(folder, state)),
    };
    let db_id = library.map(|copy| rbl_db::export_info::db_id(copy.db.connection()).unwrap_or(0));
    let held = folder::held(folder, db_id.unwrap_or(0));
    let mut out = not_read(folder, held.state);
    let (pioneer, hidden) = (present(folder, ROOTS[0]), present(folder, ROOTS[1]));
    out.both_roots = pioneer && hidden;
    out.root = match (pioneer, hidden) {
        (true, false) => Some(ROOTS[0].to_owned()),
        (false, true) => Some(ROOTS[1].to_owned()),
        _ => None,
    };
    out.libraries = Some(match out.root.as_deref() {
        Some(root) => libraries(folder, &[root]),
        None => libraries(folder, &ROOTS),
    });
    out.writer = held.writer;
    out.this_library = held.this_library.filter(|_| library.is_some());
    out.db_id = held
        .manifest
        .as_ref()
        .map(|m| m.db_id)
        .filter(|id| *id != 0)
        .or_else(|| held.record.as_ref().map(|r| r.db_id).filter(|id| *id != 0))
        .map(|id| id.to_string());
    if let Some(manifest) = &held.manifest {
        out.written = Some(manifest.written.clone());
        out.loose = manifest.loose.iter().map(ToString::to_string).collect();
    }
    if let (Some(copy), Some(db_id)) = (library, db_id) {
        let (selected, automatic) = selected(copy, &held, db_id);
        out.selected = Some(selected);
        out.automatic = Some(automatic);
    }
    if held.state == FolderState::Export {
        match Snapshot::read(folder) {
            Ok(snapshot) => {
                if let Some(read) = snapshot.legacy.as_ref().or(snapshot.one.as_ref()) {
                    out.tracks = Some(read.tracks.len());
                    let (listed, looped) = playlists(read, &held);
                    out.playlists = listed;
                    out.unreadable = looped;
                }
                if snapshot.legacy.is_some() && snapshot.one.is_some() {
                    // Upstream's rule for a first sync: with no manifest
                    // baseline, a track or playlist the two describe
                    // differently stops it (`snapshot.rs:278`).
                    out.libraries_agree = Some(snapshot.check_baseline(None, 0).is_ok());
                }
            }
            Err(e) => out.unreadable = Some(e.to_string()),
        }
    }
    Ok(out)
}

/// The playlists the app ticks again for this library, and its automatic
/// sync: `device_sync_state` (`commands.rs:1731` to `:1784`). The
/// manifest's playlists (folders left out) when the manifest is this
/// library's (its `DBID`, not 0); else, when rekordbox's record is this
/// library's, the playlists it ticks that the library has, with the
/// library's names. `automatic` is the record's when the record is this
/// library's.
///
/// The app reads the library's `DBID` only when the folder holds
/// rekordbox's record (`commands.rs:1743`), and takes 0 otherwise: a
/// folder with this library's manifest and no record ticks nothing. As
/// there.
fn selected(copy: &LibraryCopy, held: &Held, db_id: u64) -> (Vec<FolderSelected>, bool) {
    let db_id = if held.record.is_some() { db_id } else { 0 };
    let ours = held
        .record
        .as_ref()
        .filter(|r| db_id != 0 && r.db_id == db_id);
    let mut selected: Vec<FolderSelected> = held
        .manifest
        .as_ref()
        .filter(|m| m.db_id == db_id && db_id != 0)
        .map(|m| {
            m.playlists
                .iter()
                .filter(|p| !p.folder)
                .map(|p| FolderSelected {
                    library_id: p.library_id.to_string(),
                    name: p.name.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    if selected.is_empty() {
        if let Some(record) = ours {
            let playlists = copy.index.playlists();
            selected = record
                .ticked
                .iter()
                .filter_map(|&id| {
                    let index = playlists.index_of(id)?;
                    Some(FolderSelected {
                        library_id: id.to_string(),
                        name: playlists.name(index).to_owned(),
                    })
                })
                .collect();
        }
    }
    (selected, ours.is_some_and(|r| r.automatic))
}

/// The library's playlists and folders in tree order (each folder before
/// what it holds, siblings by their sequence), each with its breadcrumb,
/// its entries and the library id the manifest records for it (matched by
/// the device id the manifest gives it, `export_id`).
///
/// A playlist whose parents loop back on themselves (a corrupt tree) never
/// leads to the top: it is listed after the others, at the top (its name
/// its breadcrumb, by sequence), as the app lists every playlist of the
/// file whatever its parent (`playlists_on_device`), and the second value
/// names it, for `unreadable`.
fn playlists(library: &Library, held: &Held) -> (Vec<FolderPlaylist>, Option<String>) {
    let recorded: HashMap<u32, u64> = held
        .manifest
        .iter()
        .flat_map(|m| m.playlists.iter())
        .filter(|p| p.export_id != 0 && p.library_id != 0)
        .map(|p| (p.export_id, p.library_id))
        .collect();
    let listed = |p: &rbl_export::snapshot::Playlist, path: String| FolderPlaylist {
        name: p.name.clone(),
        path,
        folder: p.folder,
        entries: p.tracks.len(),
        library_id: recorded.get(&p.id).map(ToString::to_string),
    };
    let ids: std::collections::HashSet<u32> = library.playlists.iter().map(|p| p.id).collect();
    let mut children: BTreeMap<u32, Vec<&rbl_export::snapshot::Playlist>> = BTreeMap::new();
    for p in &library.playlists {
        // A playlist whose parent is not in the library is shown at the top.
        let parent = if ids.contains(&p.parent) && p.parent != p.id {
            p.parent
        } else {
            0
        };
        children.entry(parent).or_default().push(p);
    }
    for list in children.values_mut() {
        list.sort_by_key(|p| (p.sequence, p.id));
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut stack: Vec<(&rbl_export::snapshot::Playlist, String)> = children
        .get(&0)
        .map(|top| top.iter().rev().map(|p| (*p, p.name.clone())).collect())
        .unwrap_or_default();
    while let Some((p, path)) = stack.pop() {
        if !seen.insert(p.id) {
            continue;
        }
        if let Some(under) = children.get(&p.id) {
            stack.extend(
                under
                    .iter()
                    .rev()
                    .map(|c| (*c, format!("{path} / {}", c.name))),
            );
        }
        out.push(listed(p, path));
    }
    let mut looped: Vec<&rbl_export::snapshot::Playlist> = library
        .playlists
        .iter()
        .filter(|p| !seen.contains(&p.id))
        .collect();
    if looped.is_empty() {
        return (out, None);
    }
    looped.sort_by_key(|p| (p.sequence, p.id));
    let names: Vec<&str> = looped.iter().map(|p| p.name.as_str()).collect();
    let note = format!(
        "the playlist tree loops back on itself; listed at the top: {}",
        names.join(", ")
    );
    out.extend(looped.into_iter().map(|p| listed(p, p.name.clone())));
    (out, Some(note))
}

fn verify(folder: &Path) -> Result<FolderVerify, LibraryError> {
    let mut out = FolderVerify {
        schema_version: USB_SCHEMA_VERSION,
        folder: folder.display().to_string(),
        state: FolderState::Empty,
        parsed: false,
        tracks: 0,
        playlists: 0,
        playlist_entries: 0,
        audio_present: 0,
        analysis_present: None,
        hot_cues: None,
        memory_cues: None,
        missing_audio: Vec::new(),
        errors: Vec::new(),
        ok: false,
    };
    let _lease = match open(folder)? {
        Ok(lease) => lease,
        Err(state) => {
            out.state = state;
            return Ok(out);
        }
    };
    out.state = folder::held(folder, 0).state;
    match rbl_export::verify_databases(folder) {
        Ok(report) => {
            out.parsed = report.parsed;
            out.tracks = report.tracks;
            out.playlists = report.playlists;
            out.playlist_entries = report.playlist_entries;
            out.errors = report.errors;
        }
        Err(e) => out.errors.push(e.to_string()),
    }
    if out.parsed {
        match Snapshot::read(folder) {
            Ok(snapshot) => {
                if let Some(legacy) = &snapshot.legacy {
                    audio(folder, legacy, &mut out);
                }
            }
            Err(e) => out.errors.push(e.to_string()),
        }
    }
    out.ok = out.state == FolderState::Export
        && out.parsed
        && out.missing_audio.is_empty()
        && out.errors.is_empty();
    Ok(out)
}

/// Each track's audio, as `export.pdb` names it, a file on the folder (as
/// upstream's full verification counts it, `verification.rs:272`): a path
/// with a component that is not a plain name (`..`, a root) is an error and
/// is not looked up; a path that resolves outside the folder (a link in a
/// folder on the way) is an error and is not counted, as upstream's
/// `checked_under` (`lib.rs:556`) refuses it; a link is not a file.
fn audio(folder: &Path, library: &Library, out: &mut FolderVerify) {
    let root = match fs::canonicalize(folder) {
        Ok(root) => root,
        Err(e) => {
            out.errors
                .push(format!("{} cannot be resolved: {e}", folder.display()));
            return;
        }
    };
    for track in &library.tracks {
        let relative = Path::new(track.path.trim_start_matches('/'));
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
        {
            out.errors
                .push(format!("Invalid device-relative path: {}", track.path));
            continue;
        }
        let path = folder.join(relative);
        if fs::canonicalize(&path).is_ok_and(|resolved| !resolved.starts_with(&root)) {
            out.errors.push(format!(
                "A device file points outside the USB: {}",
                track.path
            ));
            continue;
        }
        if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
            out.audio_present += 1;
        } else {
            out.missing_audio.push(track.path.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbl_export::snapshot::Playlist;

    fn playlist(id: u32, parent: u32, name: &str, folder: bool, sequence: u32) -> Playlist {
        Playlist {
            id,
            parent,
            name: name.to_owned(),
            folder,
            sequence,
            tracks: Vec::new(),
        }
    }

    /// Playlists whose parents loop back on themselves (a corrupt tree)
    /// are not dropped: listed after the others, at the top, by sequence,
    /// and named in the note for `unreadable`. A tree with no loop has no
    /// note.
    #[test]
    fn a_parent_loop_is_listed_and_named() {
        let held = Held {
            state: FolderState::Export,
            writer: None,
            this_library: None,
            manifest: None,
            record: None,
        };
        let mut library = Library {
            tracks: Vec::new(),
            playlists: vec![
                playlist(1, 0, "Sets", true, 1),
                playlist(2, 1, "Peak", false, 1),
                playlist(3, 4, "Loop A", true, 2),
                playlist(4, 3, "Loop B", true, 1),
                playlist(5, 3, "Inside", false, 3),
            ],
        };
        let (listed, note) = playlists(&library, &held);
        let shown: Vec<(&str, &str)> = listed
            .iter()
            .map(|p| (p.name.as_str(), p.path.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Sets", "Sets"),
                ("Peak", "Sets / Peak"),
                ("Loop B", "Loop B"),
                ("Loop A", "Loop A"),
                ("Inside", "Inside"),
            ]
        );
        assert_eq!(
            note.as_deref(),
            Some(
                "the playlist tree loops back on itself; listed at the top: \
                 Loop B, Loop A, Inside"
            )
        );
        library.playlists.truncate(2);
        let (listed, note) = playlists(&library, &held);
        assert_eq!(listed.len(), 2);
        assert_eq!(note, None);
    }
}
