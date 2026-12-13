//! `LibraryCopy::preview_export`: the app's selection for a request on a
//! folder, and upstream's preview of it (`rbl_export::plan::preview`,
//! `crates/rbl-export/src/plan.rs:24`), as a read. The write (with
//! `write`) runs the same code before it calls upstream's export. The two
//! can still differ: the write recovers a pending journal first and gives
//! upstream the root spelling, a preparation cache and the volume's
//! identity, which the preview does not (`docs/usb-export.md`, *Preview*,
//! *Known limits*).
//!
//! Nothing here writes, to the folder or anywhere else, and nothing
//! recovers. Upstream's export makes `Contents/`, its root's `USBANLZ/` and
//! `rekordbox/` and the folder's lock file before its first refusal
//! (`lib.rs:1247` to `:1255`), so the preview never calls it: it calls
//! `plan::preview`, which reads the folder under a shared lease on an
//! existing lock file (`rbl_core::durable::read_lease`, which makes none),
//! refuses a pending journal, and applies the export's baseline checks
//! (`Snapshot::check_baseline_except`) and its reconciliation
//! (`reconcile::prepare`) to estimate the tracks and the space. The preview
//! takes upstream's non-waiting lease first, so it does not wait on a
//! writer that holds the folder's lock when it starts. It can still wait:
//! on a folder that had no lock file, a writer that starts before
//! `plan::preview` takes its own (blocking) `read_lease` makes it wait; and
//! a FIFO named `.rbxport-write.lock` or `PIONEER/rbxport/manifest.json`
//! blocks the read that opens it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use super::folder;
use super::model::{
    ExportPreview, ExportRefusal, ExportRefusalReason, ExportRequest, MissingAudio,
    MissingPlaylist, PreviewCounts, PreviewFolder, PreviewSelection, PreviewSpace, PreviewVerdict,
    SelectedPlaylist, SelectedTrack, SelectionOrigin,
};
use super::options::Settings;
use super::selection::{self, ExportSelection, Source};
use crate::error::LibraryError;
use crate::library::{folder_of, guard, LibraryCopy};
use crate::version::USB_SCHEMA_VERSION;

/// Upstream's id base for a playlist on the folder that is not the
/// library's (`reconcile::DEVICE_PLAYLIST_ID_BASE`,
/// `crates/rbl-export/src/reconcile.rs:12`, crate-private there).
const DEVICE_PLAYLIST_ID_BASE: u64 = 1 << 63;

/// The ids a request names, checked as arguments that need no library:
/// each in its own decimal spelling (`not_found` otherwise), and at least
/// one (`nothing_to_export`).
pub(crate) fn check_request(request: &ExportRequest) -> Result<(), ExportRefusal> {
    if request.playlists.is_empty() && request.tracks.is_empty() {
        return Err(ExportRefusal {
            reason: ExportRefusalReason::NothingToExport,
            message: "nothing to export: no playlist, folder or track was asked for".to_owned(),
        });
    }
    for (id, what) in request
        .playlists
        .iter()
        .map(|id| (id, "playlist or folder"))
        .chain(request.tracks.iter().map(|id| (id, "track")))
    {
        if !id.parse::<u64>().is_ok_and(|n| n.to_string() == *id) {
            return Err(ExportRefusal {
                reason: ExportRefusalReason::NotFound,
                message: format!(
                    "{id:?} is not a {what} id: ids are numbers in their own decimal spelling"
                ),
            });
        }
    }
    Ok(())
}

/// The ids a request names, checked against the library: each playlist id
/// a playlist or folder of the tree (a history's is not: the app's "That
/// playlist is not in the library."), each track id a live track. The app
/// leaves a track that is not live off without a word; the SDK refuses it
/// (*What the SDK refuses first*).
fn check_ids(source: &Source<'_>, request: &ExportRequest) -> Result<(), ExportRefusal> {
    let playlists = source.index.playlists();
    for id in &request.playlists {
        if id
            .parse::<u64>()
            .ok()
            .and_then(|n| playlists.index_of(n))
            .is_none()
        {
            return Err(ExportRefusal {
                reason: ExportRefusalReason::NotFound,
                message: format!(
                    "That playlist is not in the library: no playlist or folder has the id {id}."
                ),
            });
        }
    }
    drop(playlists);
    for id in &request.tracks {
        if id
            .parse::<u64>()
            .ok()
            .and_then(|n| source.index.row_of_id(n))
            .is_none()
        {
            return Err(ExportRefusal {
                reason: ExportRefusalReason::NotFound,
                message: format!(
                    "That track is not in the library: no live track has the id {id}."
                ),
            });
        }
    }
    Ok(())
}

/// The app's selection for `request` on `folder`, the folder's manifest and
/// rekordbox's record read as they are (decision 10: nothing recovered).
///
/// - playlists only: Export Playlist and Export Folder
///   (`playlist_export_selection`, `commands.rs:1360`, one call for all of
///   them);
/// - tracks only: Export Track (`track_export_selection`, `:1698`);
/// - both: Export Track on what an Export Playlist of the playlists would
///   leave held, in one selection (*Chosen for cycle 4*).
pub(crate) fn build_selection(
    source: &Source<'_>,
    folder: &Path,
    request: &ExportRequest,
) -> Result<ExportSelection, LibraryError> {
    if request.tracks.is_empty() {
        selection::playlist_export_selection(source, folder, &request.playlists)
    } else {
        selection::track_export_selection(source, folder, &request.playlists, &request.tracks)
    }
}

/// What the preview and the write hand upstream's preview: the selection
/// and the settings, for `folder` (whose export root is `root_name`).
pub(crate) struct Inputs {
    pub selection: ExportSelection,
    pub settings: Settings,
}

impl LibraryCopy {
    /// The selection rbxport's app would export for `request` to `folder`,
    /// and upstream's preview of it (`rbl_export::plan::preview`): what
    /// would be copied, kept, removed and missing, the space, and whether
    /// the export would refuse. Writes nothing, to the folder or the
    /// library, and never recovers an interrupted export: a folder that
    /// needs it gets [`PreviewVerdict::WouldRecoverFirst`], with the
    /// selection and the missing tracks but no estimate.
    ///
    /// The selection is the app's (`docs/usb-export.md`, *Selection*): the
    /// playlists the folder holds from this library, exported again from
    /// the library as it is now, then the ones asked; the tracks the
    /// folder's record put there in no playlist, then the ones asked. The
    /// audio is read from the stored path, else the first of the row's
    /// other paths that is a file here. A path that is not absolute here is
    /// never chosen as the source (`missing`), but upstream's estimate still
    /// stats it relative to the working directory, which can change
    /// `tracks_new`, the byte counts and the `no_space` check when a file of
    /// that name is there. The analysis and artwork files are the share
    /// folder's beside the `master.db` given.
    ///
    /// `Err` only when the library cannot be read, the folder's lease or
    /// free space cannot be asked for an I/O reason, or a call panics.
    /// Everything the export would decline is a verdict.
    pub fn preview_export(
        &self,
        folder: &Path,
        request: &ExportRequest,
    ) -> Result<ExportPreview, LibraryError> {
        guard("previewing the export", || {
            preview(self, folder, request).map(|(preview, _)| preview)
        })?
    }
}

/// What the write takes from its preview besides the verdict: the inputs
/// upstream's preview estimated (the selection and the settings), and the
/// folder's shared lease, still held (`None` when the folder had no lock
/// file). Given only with `would_export` and `up_to_date`.
#[cfg_attr(not(feature = "write"), allow(dead_code))]
pub(crate) struct Prepared {
    pub inputs: Inputs,
    pub lease: Option<std::fs::File>,
}

fn empty_preview(folder: &Path) -> ExportPreview {
    ExportPreview {
        schema_version: USB_SCHEMA_VERSION,
        folder: PreviewFolder {
            path: folder.display().to_string(),
            state: None,
            writer: None,
            this_library: None,
        },
        selection: PreviewSelection::default(),
        verdict: PreviewVerdict::WouldRefuse,
        refusal: None,
        counts: None,
        space: None,
        missing: Vec::new(),
    }
}

fn with_refusal(mut out: ExportPreview, refusal: ExportRefusal) -> ExportPreview {
    out.verdict = PreviewVerdict::WouldRefuse;
    out.refusal = Some(refusal);
    out
}

/// The preview, in the order the write takes its steps
/// (`docs/plans/usb-export.md`, *The write*, steps 2 to 6).
///
/// The write calls it after its own steps 1 to 5 and keeps the [`Prepared`]
/// inputs and lease it gives with `would_export` and `up_to_date`.
pub(crate) fn preview(
    copy: &LibraryCopy,
    folder: &Path,
    request: &ExportRequest,
) -> Result<(ExportPreview, Option<Prepared>), LibraryError> {
    let out = empty_preview(folder);
    // Step 2: the folder, before anything in it is read.
    if let Err(refusal) = folder::check(folder, &copy.source_path)? {
        return Ok((with_refusal(out, refusal), None));
    }
    // Step 3: the arguments that need no library.
    if let Err(refusal) = check_request(request) {
        return Ok((with_refusal(out, refusal), None));
    }
    // Step 4: the folder's lock, without waiting, held to the end.
    let mut out = out;
    let lease = match folder::lease(folder)? {
        Ok(lease) => lease,
        Err(refusal) => {
            out.folder.state = Some(super::model::FolderState::Busy);
            return Ok((with_refusal(out, refusal), None));
        }
    };
    let share = folder_of(&copy.source_path).join("share");
    let source = Source {
        index: &copy.index,
        db: &copy.db,
        share: &share,
    };
    let db_id = rbl_db::export_info::db_id(copy.db.connection()).unwrap_or(0);
    let pending = rbl_export::recovery_pending(folder);
    let held = folder::held(folder, db_id);
    out.folder.state = Some(if pending {
        super::model::FolderState::RecoveryPending
    } else {
        held.state
    });
    out.folder.writer = held.writer;
    out.folder.this_library = held.this_library;
    // Step 5: the ids in the library, then the selection and its missing
    // audio.
    if let Err(refusal) = check_ids(&source, request) {
        return Ok((with_refusal(out, refusal), None));
    }
    let built = build_selection(&source, folder, request)?;
    out.selection = view(&built, request, None);
    out.missing = missing(copy, &built);
    if pending {
        out.verdict = PreviewVerdict::WouldRecoverFirst;
        return Ok((out, None));
    }
    // Step 6: upstream's preview, with the write's options.
    let root_name = match rbl_export::export_root_name_with(folder, None) {
        Ok(name) => name,
        Err(e) => return Ok((with_refusal(out, export_refusal(e)?), None)),
    };
    let mut inputs = Inputs {
        settings: Settings::for_folder(folder, root_name),
        selection: built,
    };
    // As the write hands it: a path that is not absolute here never
    // reaches upstream, so its estimate never stats the working directory.
    selection::keep_from_upstream(&mut inputs.selection.tracks, copy.private_dir());
    let options = inputs.settings.options(&inputs.selection);
    let plan = match rbl_export::plan::preview(
        folder,
        &inputs.selection.tracks,
        &inputs.selection.playlists,
        &inputs.selection.my_tags,
        &options,
    ) {
        Ok(plan) => plan,
        Err(e) => return Ok((with_refusal(out, export_refusal(e)?), None)),
    };
    out.selection = view(&inputs.selection, request, Some(&plan.playlists));
    let out = estimated(out, &plan, folder);
    let prepared = matches!(
        out.verdict,
        PreviewVerdict::WouldExport | PreviewVerdict::UpToDate
    )
    .then_some(Prepared { inputs, lease });
    Ok((out, prepared))
}

/// Step 7's answer and step 8: upstream's counts and space, the folder's
/// free space against the peak, and the verdict.
fn estimated(
    mut out: ExportPreview,
    plan: &rbl_export::plan::SyncPlan,
    folder: &Path,
) -> ExportPreview {
    // Upstream's preview gives one estimate that is not approximate: its
    // up-to-date shortcut (`plan.rs:32` to `:45`), the export's own.
    let up_to_date = !plan.approximate;
    let estimate = &plan.estimate;
    out.counts = Some(PreviewCounts {
        tracks_new: estimate.tracks_new,
        tracks_changed: estimate.tracks_changed,
        tracks_kept: estimate.tracks_kept,
        tracks_removed: estimate.tracks_removed,
        tracks_missing: estimate.tracks_missing,
        tracks_adopted: estimate
            .actions
            .values()
            .filter(|a| matches!(a, rbl_export::estimate::AudioAction::Adopt))
            .count(),
    });
    let available = folder::available_space(folder);
    out.space = Some(PreviewSpace {
        copy_bytes: estimate.copy_bytes,
        reuse_bytes: estimate.reuse_bytes,
        freed_bytes: estimate.free_bytes,
        peak_bytes: plan.peak_bytes,
        net_additional_bytes: plan.net_additional_bytes,
        available_bytes: available,
        enough_space: available
            .filter(|_| !plan.unknown_size)
            .map(|free| free >= plan.peak_bytes),
        approximate: plan.approximate || estimate.approximate,
        unknown_size: plan.unknown_size,
    });
    // The export's own space check (`lib.rs:1332`): known sizes, and less
    // free than the peak.
    if !plan.unknown_size && available.is_some_and(|free| free < plan.peak_bytes) {
        return with_refusal(
            out,
            ExportRefusal {
                reason: ExportRefusalReason::NoSpace,
                message: format!(
                    "Not enough temporary space to sync safely: approximately {} bytes required \
                     while the previous library is retained",
                    plan.peak_bytes
                ),
            },
        );
    }
    out.verdict = if up_to_date {
        PreviewVerdict::UpToDate
    } else {
        PreviewVerdict::WouldExport
    };
    out
}

/// An upstream error before anything is written: a conflict is the
/// export's refusal, with its message; anything else is an error.
fn export_refusal(e: rbl_export::ExportError) -> Result<ExportRefusal, LibraryError> {
    match e {
        rbl_export::ExportError::Conflict(message) => Ok(ExportRefusal {
            reason: ExportRefusalReason::Conflict,
            message,
        }),
        rbl_export::ExportError::Io(e) => Err(LibraryError::Io(e)),
        other => Err(LibraryError::Internal(format!(
            "upstream's export preview failed: {other}"
        ))),
    }
}

/// The missing-files preflight over the selection, with each track's local
/// path through the copy's path map when a pair covers it.
fn missing(copy: &LibraryCopy, built: &ExportSelection) -> Vec<MissingAudio> {
    selection::missing_export_files(built, selection::readable_audio)
        .into_iter()
        .map(|file| MissingAudio {
            local_path: copy
                .options
                .path_map
                .map_path(&file.path)
                .map(|mapped| mapped.path),
            id: file.id,
            title: file.title,
            path: file.path,
            playlists: file
                .playlists
                .into_iter()
                .map(|(id, path)| MissingPlaylist { id, path })
                .collect(),
        })
        .collect()
}

/// The selection as the preview shows it: its playlists and folders in its
/// order, each with its breadcrumb and why it is there; then, from
/// upstream's reconciled playlists (`plan`), the ones the folder holds that
/// the selection does not name (`kept`); and the tracks in no playlist.
fn view(
    built: &ExportSelection,
    request: &ExportRequest,
    plan: Option<&[rbl_export::SourcePlaylist]>,
) -> PreviewSelection {
    let by_id: HashMap<u64, &rbl_export::SourcePlaylist> =
        built.playlists.iter().map(|p| (p.id, p)).collect();
    let asked = asked_ids(built, request);
    let mut playlists: Vec<SelectedPlaylist> = built
        .playlists
        .iter()
        .map(|p| SelectedPlaylist {
            id: Some(p.id.to_string()),
            name: p.name.clone(),
            path: selection::breadcrumb(p, &by_id),
            folder: p.folder,
            entries: p.track_indices.len(),
            origin: if asked.contains(&p.id) {
                SelectionOrigin::Asked
            } else {
                SelectionOrigin::Held
            },
        })
        .collect();
    if let Some(plan) = plan {
        let ours: HashSet<u64> = built.playlists.iter().map(|p| p.id).collect();
        let all: HashMap<u64, &rbl_export::SourcePlaylist> =
            plan.iter().map(|p| (p.id, p)).collect();
        playlists.extend(
            plan.iter()
                .filter(|p| !ours.contains(&p.id))
                .map(|p| SelectedPlaylist {
                    id: (p.id != 0 && p.id < DEVICE_PLAYLIST_ID_BASE).then(|| p.id.to_string()),
                    name: p.name.clone(),
                    path: selection::breadcrumb(p, &all),
                    folder: p.folder,
                    entries: p.track_indices.len(),
                    origin: SelectionOrigin::Kept,
                }),
        );
    }
    let in_a_playlist: BTreeSet<usize> = built
        .playlists
        .iter()
        .flat_map(|p| p.track_indices.iter().copied())
        .collect();
    let loose = built
        .tracks
        .iter()
        .enumerate()
        .filter(|(index, _)| !in_a_playlist.contains(index))
        .map(|(_, t)| SelectedTrack {
            id: t.id.to_string(),
            title: t.title.clone(),
            origin: if request.tracks.iter().any(|id| *id == t.id.to_string()) {
                SelectionOrigin::Asked
            } else {
                SelectionOrigin::Held
            },
        })
        .collect();
    PreviewSelection {
        playlists,
        loose,
        tracks: built.tracks.len(),
    }
}

/// The ids in `built` that are there because they were asked for: the
/// asked playlists and folders, what is under an asked folder, and every
/// folder above one of those.
fn asked_ids(built: &ExportSelection, request: &ExportRequest) -> HashSet<u64> {
    let mut asked: HashSet<u64> = request
        .playlists
        .iter()
        .filter_map(|id| id.parse().ok())
        .collect();
    let by_id: HashMap<u64, &rbl_export::SourcePlaylist> =
        built.playlists.iter().map(|p| (p.id, p)).collect();
    // Under an asked folder: a folder's parent chain reaches it.
    let under_asked = |p: &rbl_export::SourcePlaylist, asked: &HashSet<u64>| {
        let mut seen = HashSet::from([p.id]);
        let mut parent = p.parent_id;
        while parent != 0 && seen.insert(parent) {
            if asked.contains(&parent) {
                return true;
            }
            parent = by_id.get(&parent).map_or(0, |f| f.parent_id);
        }
        false
    };
    let below: Vec<u64> = built
        .playlists
        .iter()
        .filter(|p| under_asked(p, &asked))
        .map(|p| p.id)
        .collect();
    asked.extend(below);
    // Above an asked one: its ancestors.
    let above: Vec<u64> = asked
        .iter()
        .filter_map(|id| by_id.get(id))
        .flat_map(|p| {
            let mut chain = Vec::new();
            let mut seen = HashSet::from([p.id]);
            let mut parent = p.parent_id;
            while parent != 0 && seen.insert(parent) {
                chain.push(parent);
                parent = by_id.get(&parent).map_or(0, |f| f.parent_id);
            }
            chain
        })
        .collect();
    asked.extend(above);
    asked
}

/// What the selection would hand upstream's export for `request` on
/// `folder`, without the checks the preview makes first: for the
/// `testing` module, so a test can compare each built field with the
/// library and run upstream's export on exactly what the preview
/// estimated.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn inputs(
    copy: &LibraryCopy,
    folder: &Path,
    request: &ExportRequest,
) -> Result<Inputs, LibraryError> {
    let share = folder_of(&copy.source_path).join("share");
    let source = Source {
        index: &copy.index,
        db: &copy.db,
        share: &share,
    };
    let selection = build_selection(&source, folder, request)?;
    let root_name = rbl_export::export_root_name_with(folder, None)
        .map_err(|e| LibraryError::Internal(e.to_string()))?;
    Ok(Inputs {
        settings: Settings::for_folder(folder, root_name),
        selection,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_numbers_in_their_own_spelling_and_one_is_asked() {
        let ok = ExportRequest::add(vec!["900001".into()], vec!["10".into()]);
        assert!(check_request(&ok).is_ok());
        let none = ExportRequest::add(Vec::new(), Vec::new());
        assert_eq!(
            check_request(&none).unwrap_err().reason,
            ExportRefusalReason::NothingToExport
        );
        for bad in [
            "",
            "007",
            "+7",
            " 7",
            "7 ",
            "x",
            "-1",
            "18446744073709551616",
        ] {
            for request in [
                ExportRequest::add(vec![bad.into()], Vec::new()),
                ExportRequest::add(Vec::new(), vec![bad.into()]),
            ] {
                assert_eq!(
                    check_request(&request).unwrap_err().reason,
                    ExportRefusalReason::NotFound,
                    "{bad:?}"
                );
            }
        }
    }
}
