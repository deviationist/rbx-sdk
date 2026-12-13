//! `export_to_folder` (feature `write`): the app's export of a selection to
//! a folder, through upstream's pipeline (`rbl_export::export_cancellable`,
//! `crates/rbl-export/src/lib.rs:1209`), with the SDK's guards before it
//! and its read-back after (`docs/usb-export.md`, *The write*).
//!
//! The only file that calls upstream's export writes: `export_cancellable`
//! and `recover`, and the one that makes the call's private preparation
//! cache folder. Everything else it reads.
//!
//! The app's code this follows, at the pinned tag (`src-tauri/src/commands.rs`):
//! `reserve_export` (`:2210`), `write_export` (`:2555`) and
//! `write_export_registered` (`:2358`) for the checks, the options and the
//! progress; `for_stick` (`:2064`) for recovering first; `sync_error`
//! (`:2455`), `MEDIA_FAILED` (`:2496`) and `disconnected_during_export`
//! (`:2344`) for the words of a failure. Departures, each the operator's
//! (`docs/plans/usb-export.md`, *Decisions recorded*): a stored path that is
//! not absolute here never reaches upstream's export as it is (decision 6,
//! with decision 11 of `more-edits.md`); the preparation cache is the
//! call's own, removed when it returns (decision 8); `/`, the folders
//! directly under it and the home folder and those above it are refused
//! (decision 11 of cycle 4), and so is a folder holding a symlink
//! (decision 12); a failure after publication starts is never reported as
//! a cancel (decision 13). Not mirrored: the app's in-process guard
//! against a second export to the same device (the folder's lock, asked
//! without waiting, stands for it) and its `KeepAwake`.

use std::cell::{Cell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use super::folder;
use super::model::{
    ExportCancelled, ExportFailed, ExportOutcome, ExportProgress, ExportRefusal,
    ExportRefusalReason, ExportRefused, ExportRequest, ExportToFolderOptions, ExportWarning,
    ExportedToFolder, FolderChanges, MissingAudio, PreviewVerdict, ReadBack, SkippedTrack,
};
use super::preview::{self, check_request, Prepared};
use super::readback::{self, Before, Expected, Listing};
use super::selection;
use crate::access::AccessMode;
use crate::error::{ErrorInfo, ErrorKind, LibraryError};
use crate::library::{apps_running, LibraryCopy, LibraryOptions, RunningApp};
use crate::version::USB_SCHEMA_VERSION;

/// The refusal message of a read-only call (`docs/access.md`).
const READ_ONLY_MESSAGE: &str =
    "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)";

/// The app's refusal while rekordbox runs, at the start (`reserve_export`,
/// `commands.rs:2211`) and again before the call (`write_export`, `:2573`).
const QUIT_REKORDBOX: &str = "Quit rekordbox before syncing this USB.";
const QUIT_REKORDBOX_AGAIN: &str =
    "Quit rekordbox before syncing this USB so only one application writes its libraries.";

/// The app's words when upstream's export returns without a verified
/// generation (`write_export`, `commands.rs:2615`).
const NOT_VERIFIED: &str = "The exported generation was not verified.";

/// The app's words for a full folder (`sync_error`, `commands.rs:2460`).
const NO_SPACE_ON_DEVICE: &str = "Not enough space available on the device";

/// The app's words for a drive that failed a read or a write while it
/// stayed connected (`MEDIA_FAILED`, `commands.rs:2496`).
const MEDIA_FAILED: &str = "An error occurred while exporting: the USB drive could not read or \
    write its data. The drive may be failing, or it lost power for a moment. Copy anything you \
    need off it and check it with Disk Utility First Aid (Mac) or Error checking (Windows) \
    before syncing to it again.";

/// The app's words when the folder went away during the export
/// (`disconnected_during_export`, `commands.rs:2344`).
const DISCONNECTED: &str = "The USB was disconnected during the sync. Plug it back in and sync \
    again; the sync picks up from there.";

/// Exports `request` from the library at `master_db` to `folder`, as
/// rbxport's app does (Export Playlist, Export Folder, Export Track), and
/// reads the result back (`docs/usb-export.md`, *The write*).
///
/// The library is only read, through a private copy; the folder is
/// written by upstream's export pipeline, staged, verified and published
/// through its journal. `progress` gets every one of upstream's progress
/// events and the SDK's own stages, on the calling thread; `cancelled` is
/// asked between files, inside each copy and before publication, and must
/// be cheap (an `AtomicBool` load). A cancel before publication leaves the
/// folder's previous export. Publication cannot be cancelled: from
/// upstream's `publishing` event on, `cancelled` is no longer asked, so a
/// failure during or after publication is reported as `failed` with its
/// own error, never hidden as a cancel (decision 13 of cycle 4; upstream
/// turns any error into `Cancelled` while the flag is set).
///
/// The steps, in order: read-only mode refuses before anything is looked
/// at; rekordbox (the app) running, as the app checks it first; the source
/// (its SHA-256, the private copy; the installed library is refused); the
/// folder's checks (a symlink anywhere under it included); the ids; the
/// folder's lock, without waiting; recovery of an interrupted export (as
/// the app's `for_stick`); the selection and upstream's preview
/// (`LibraryCopy::preview_export`'s code), whose refusals come before
/// upstream's export has made anything; the state before (no symlink
/// again); rekordbox again; the call; the read-back.
///
/// Never panics: a panic anywhere is `failed`, `internal`. A panic in
/// `progress` or `cancelled` while upstream's export runs is caught where
/// it happens, stops the export as a cancel would (before publication),
/// and is reported as `failed` when upstream returns.
pub fn export_to_folder(
    master_db: &Path,
    folder: &Path,
    request: &ExportRequest,
    options: &ExportToFolderOptions,
    progress: &mut dyn FnMut(&ExportProgress),
    cancelled: &dyn Fn() -> bool,
) -> ExportOutcome {
    let mut run = Run {
        folder,
        shown: folder.display().to_string(),
        recovered: false,
        baseline: None,
        published: false,
    };
    // Step 1: read-only mode, before anything is looked at.
    if options.access == AccessMode::ReadOnly {
        return run.refused(ExportRefusal {
            reason: ExportRefusalReason::ReadOnlyMode,
            message: READ_ONLY_MESSAGE.to_owned(),
        });
    }
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        run.go(master_db, request, options, progress, cancelled)
    }));
    match outcome {
        Ok(outcome) => outcome,
        Err(payload) => run.failed(
            ErrorKind::Internal,
            format!("the export panicked: {}", panic_text(&*payload)),
            false,
            None,
        ),
    }
}

/// A panic's message, as given to `panic!`.
fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_owned())
}

/// One call's state, for the outcome whatever step it ends at.
struct Run<'a> {
    folder: &'a Path,
    shown: String,
    /// A pending journal was finished or rolled back.
    recovered: bool,
    /// The folder's listing as the call found it, once taken: what
    /// `folder_changed` is measured against.
    baseline: Option<Listing>,
    /// Upstream's export returned a published generation.
    published: bool,
}

/// The app's `can_cancel` (`commands.rs:2409`), with the SDK's own stages:
/// before upstream's export (`selecting`, `previewing`, as the app's
/// `preparing`) a cancel leaves the folder as it is; recovering and
/// reading back cannot be stopped.
fn can_cancel(stage: &str) -> bool {
    matches!(
        stage,
        "selecting"
            | "previewing"
            | "preparing"
            | "planning"
            | "checking"
            | "copying"
            | "converting"
            | "database"
    )
}

/// One of the SDK's own stages.
fn stage(name: &str) -> ExportProgress {
    ExportProgress {
        stage: name.to_owned(),
        can_cancel: can_cancel(name),
        ..ExportProgress::default()
    }
}

/// Upstream's progress event, as the SDK gives it.
fn from_upstream(p: &rbl_export::ExportProgress) -> ExportProgress {
    ExportProgress {
        stage: p.stage.to_owned(),
        can_cancel: can_cancel(p.stage),
        done: p.done,
        total: p.total,
        unit: p.unit.to_owned(),
        bytes_done: p.bytes_done,
        bytes_total: p.bytes_total,
        tracks_done: p.tracks_done,
        tracks_total: p.tracks_total,
        copied: p.copied,
        reused: p.reused,
        title: p.title.clone(),
    }
}

/// Whether rekordbox (the app, not its agent) runs: the app's one program
/// check (decision 9), through the SDK's process check (`apps_running`).
fn rekordbox_running() -> bool {
    apps_running().contains(&RunningApp::Rekordbox)
}

fn app_running(message: &str) -> ExportRefusal {
    ExportRefusal {
        reason: ExportRefusalReason::AppRunning,
        message: message.to_owned(),
    }
}

impl Run<'_> {
    fn refused(&self, refusal: ExportRefusal) -> ExportOutcome {
        ExportOutcome::Refused(ExportRefused {
            schema_version: USB_SCHEMA_VERSION,
            folder: self.shown.clone(),
            reason: refusal.reason,
            message: refusal.message,
            recovered: self.recovered,
        })
    }

    /// The folder's changes since the call found it; `None` when it cannot
    /// be listed now (gone, or unreadable).
    fn changes(&self) -> Option<FolderChanges> {
        let now = readback::listing(self.folder).ok()?;
        Some(match self.baseline.as_ref() {
            Some(before) => readback::changes(before, &now),
            None => FolderChanges::default(),
        })
    }

    fn cancelled(&self) -> ExportOutcome {
        ExportOutcome::Cancelled(ExportCancelled {
            schema_version: USB_SCHEMA_VERSION,
            folder: self.shown.clone(),
            recovered: self.recovered,
            recovery_pending: rbl_export::recovery_pending(self.folder),
            folder_changed: self.changes().unwrap_or_default(),
        })
    }

    fn failed(
        &self,
        kind: ErrorKind,
        message: String,
        previous_restored: bool,
        read_back: Option<ReadBack>,
    ) -> ExportOutcome {
        let folder_changed = self.published
            || read_back.is_some()
            || (self.baseline.is_some() && self.changes().is_none_or(|c| !c.is_empty()));
        ExportOutcome::Failed(ExportFailed {
            schema_version: USB_SCHEMA_VERSION,
            folder: self.shown.clone(),
            error: ErrorInfo { kind, message },
            folder_changed,
            recovery_pending: rbl_export::recovery_pending(self.folder),
            previous_restored,
            read_back,
        })
    }

    fn failed_library(&self, e: &LibraryError) -> ExportOutcome {
        let info = e.info();
        self.failed(info.kind, info.message, false, None)
    }

    #[allow(clippy::too_many_lines, reason = "the write's steps, in order")]
    fn go(
        &mut self,
        master_db: &Path,
        request: &ExportRequest,
        options: &ExportToFolderOptions,
        progress: &mut dyn FnMut(&ExportProgress),
        cancelled: &dyn Fn() -> bool,
    ) -> ExportOutcome {
        let folder = self.folder;
        // The program check first, as the app's `reserve_export` makes it:
        // rekordbox (the app), and nothing lifts it.
        if rekordbox_running() {
            return self.refused(app_running(QUIT_REKORDBOX));
        }
        // Step 2: the source, read as bytes (its SHA-256 for the read-back)
        // into the SDK's private copy; the installed library refused.
        let master_sha256 = match readback::master_sha256(master_db) {
            Ok(hash) => hash,
            Err(e) => return self.failed_library(&LibraryError::Io(e)),
        };
        let library_options = LibraryOptions {
            passphrase: options.passphrase.clone(),
            path_map: options.path_map.clone().unwrap_or_default(),
        };
        let copy = match LibraryCopy::open(master_db, &library_options) {
            Ok(copy) => copy,
            Err(LibraryError::InstalledLibrary(message)) => {
                return self.refused(ExportRefusal {
                    reason: ExportRefusalReason::TargetUnsafe,
                    message,
                })
            }
            Err(e) => return self.failed_library(&e),
        };
        // The target: the folder's checks, before anything in it is read.
        match folder::check(folder, master_db) {
            Ok(Ok(())) => {}
            Ok(Err(refusal)) => return self.refused(refusal),
            Err(e) => return self.failed_library(&e),
        }
        // Step 3: the arguments that need no library.
        if let Err(refusal) = check_request(request) {
            return self.refused(refusal);
        }
        // Step 4: the folder's lock, without waiting; the volume's identity.
        // The lease is let go before recovery, which takes the lock itself.
        match folder::lease(folder) {
            Ok(Ok(lease)) => drop(lease),
            Ok(Err(refusal)) => return self.refused(refusal),
            Err(e) => return self.failed_library(&e),
        }
        let identity = match rbl_core::durable::VolumeIdentity::capture(folder) {
            Ok(identity) => identity,
            Err(e) => {
                return self.failed(
                    ErrorKind::NotFound,
                    format!("{}: {e}", self.shown),
                    false,
                    None,
                )
            }
        };
        // Step 5: recovery first, as the app's `for_stick` does.
        if rbl_export::recovery_pending(folder) {
            self.baseline = readback::listing(folder).ok();
            progress(&stage("recovering"));
            if let Err(e) = rbl_export::recover(folder) {
                return self.failed(
                    io_kind(&e),
                    format!("the interrupted export on the folder could not be recovered: {e}"),
                    false,
                    None,
                );
            }
            self.recovered = true;
        }
        if cancelled() {
            return self.cancelled();
        }
        // Steps 5 and 6: the selection and upstream's preview, with the
        // folder's checks, the ids and the lease again (a writer may have
        // started meanwhile).
        progress(&stage("selecting"));
        progress(&stage("previewing"));
        let (preview, prepared) = match preview::preview(&copy, folder, request) {
            Ok(found) => found,
            Err(e) => return self.failed_library(&e),
        };
        let Some(Prepared { inputs, lease }) = prepared else {
            return match (preview.verdict, preview.refusal) {
                (_, Some(refusal)) => self.refused(refusal),
                (PreviewVerdict::WouldRecoverFirst, None) => self.failed(
                    ErrorKind::Internal,
                    "the folder holds an interrupted export's journal again after recovery: \
                     another program wrote to it meanwhile"
                        .to_owned(),
                    false,
                    None,
                ),
                (verdict, None) => self.failed(
                    ErrorKind::Internal,
                    format!("the preview gave {verdict} without its inputs"),
                    false,
                    None,
                ),
            };
        };
        if cancelled() {
            return self.cancelled();
        }
        // Step 7: before, under the lease: the folder's listing, its
        // manifest and libraries, the sources' stats. The rekordbox check
        // again, as the app's `write_export` makes it.
        let before = match Before::read(folder, &inputs.selection, master_sha256) {
            Ok(before) => before,
            Err(e) => {
                return self.failed(
                    io_kind(&e),
                    format!("the folder cannot be listed: {e}"),
                    false,
                    None,
                )
            }
        };
        if self.baseline.is_none() {
            self.baseline = Some(before.listing.clone());
        }
        // No symlink under the folder, again under the lease (decision 12).
        if let Some(refusal) = folder::link_refusal(folder, &before.listing) {
            return self.refused(refusal);
        }
        if rekordbox_running() {
            return self.refused(app_running(QUIT_REKORDBOX_AGAIN));
        }
        if let Err(e) = identity.check(folder) {
            return self.failed(ErrorKind::NotFound, e.to_string(), false, None);
        }
        if cancelled() {
            return self.cancelled();
        }
        // Step 8: the call, with the app's options. The lease goes first:
        // upstream's export takes the folder's lock itself.
        drop(lease);
        let root = folder::preferred_root(folder);
        let root_name = match rbl_export::export_root_name_with(folder, root) {
            Ok(name) => name,
            Err(e) => return self.export_failed(&e),
        };
        let settings = super::options::Settings::for_folder(folder, root_name);
        let mut tracks = inputs.selection.tracks.clone();
        let private = match private_folder() {
            Ok(dir) => dir,
            Err(e) => {
                return self.failed(
                    ErrorKind::Internal,
                    format!("the export's private folder cannot be made: {e}"),
                    false,
                    None,
                )
            }
        };
        selection::keep_from_upstream(&mut tracks, private.path());
        let cache = rbl_export::cache::PreparationCache::new(private.path().join("cache"));
        let mut export_options = settings.options(&inputs.selection);
        export_options.root = root;
        export_options.cache = Some(&cache);
        export_options.expected_volume = Some(&identity);
        let selection = &inputs.selection;
        // Decision 13: from upstream's `publishing` event on, the cancel is
        // no longer asked, so upstream's mapping of any error to
        // `Cancelled` while the flag is set (`lib.rs:1219`) cannot hide a
        // failure of the publication or after it. A panic in either
        // callback is caught here, stops the export as a cancel would, and
        // is reported after upstream returns.
        let publishing = Cell::new(false);
        let callback_panic: RefCell<Option<String>> = RefCell::new(None);
        let caught = |payload: Box<dyn std::any::Any + Send>, which: &str| {
            let mut slot = callback_panic.borrow_mut();
            if slot.is_none() {
                *slot = Some(format!("the {which} panicked: {}", panic_text(&*payload)));
            }
        };
        let mut on_progress = |p: &rbl_export::ExportProgress| {
            if p.stage == "publishing" {
                publishing.set(true);
            }
            if callback_panic.borrow().is_some() {
                return;
            }
            let event = from_upstream(p);
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| progress(&event))) {
                caught(payload, "progress callback");
            }
        };
        let ask_cancel = || {
            if publishing.get() {
                return false;
            }
            if callback_panic.borrow().is_some() {
                return true;
            }
            match catch_unwind(AssertUnwindSafe(cancelled)) {
                Ok(stop) => stop,
                Err(payload) => {
                    caught(payload, "cancel callback");
                    true
                }
            }
        };
        let result = rbl_export::export_cancellable(
            folder,
            &tracks,
            &selection.playlists,
            &selection.my_tags,
            &export_options,
            &mut on_progress,
            &ask_cancel,
        );
        drop(cache);
        drop(private);
        if let Some(message) = callback_panic.into_inner() {
            self.published = result.as_ref().is_ok_and(|r| !r.up_to_date);
            return self.failed(ErrorKind::Internal, message, false, None);
        }
        let report = match result {
            Ok(report) => report,
            Err(rbl_export::ExportError::Cancelled) => return self.cancelled(),
            Err(e) => return self.export_failed(&e),
        };
        self.published = !report.up_to_date;
        if !report.verified {
            return self.failed(ErrorKind::Internal, NOT_VERIFIED.to_owned(), false, None);
        }
        // Steps 9 and 10: no leftovers, and the read-back.
        progress(&stage("reading_back"));
        readback::hook::run(folder);
        let skipped = if report.up_to_date {
            // Upstream's shortcut reports no skips: the folder holds what
            // the last export wrote for the same request and the same
            // sources, which skipped the same tracks. They are the missing
            // ones but those whose copy on the folder was kept (a warning).
            let warned: std::collections::BTreeSet<String> = report
                .warnings
                .iter()
                .map(|w| w.track_id.to_string())
                .collect();
            preview
                .missing
                .iter()
                .filter(|m| !warned.contains(&m.id))
                .map(|m| SkippedTrack {
                    id: Some(m.id.clone()),
                    title: m.title.clone(),
                    path: Some(m.path.clone()),
                    local_path: m.local_path.clone(),
                })
                .collect()
        } else {
            skipped(&report.skipped, &preview.missing)
        };
        // Upstream names a skipped or failed track by its title only. A
        // skipped one is matched to the selection's missing list by id
        // (`skipped`); one it did not list, and a failed one (`title:
        // reason`), to the selected tracks whose title is exactly that
        // title: for a failed one, the longest title the text starts with.
        let titled = |titles: &[&str]| -> std::collections::BTreeSet<u64> {
            selection
                .tracks
                .iter()
                .filter(|t| titles.iter().any(|title| *title == t.title))
                .map(|t| t.id)
                .collect()
        };
        let failed_titles: Vec<&str> = report
            .failed
            .iter()
            .filter_map(|text| {
                selection
                    .tracks
                    .iter()
                    .map(|t| t.title.as_str())
                    .filter(|title| text.starts_with(&format!("{title}: ")))
                    .max_by_key(|title| title.len())
            })
            .collect();
        let mut may_be_absent: std::collections::BTreeSet<u64> = skipped
            .iter()
            .filter_map(|s| s.id.as_ref())
            .chain(preview.missing.iter().map(|m| &m.id))
            .filter_map(|id| id.parse().ok())
            .collect();
        let unmatched: Vec<&str> = skipped
            .iter()
            .filter(|s| s.id.is_none())
            .map(|s| s.title.as_str())
            .collect();
        may_be_absent.extend(titled(&unmatched));
        may_be_absent.extend(titled(&failed_titles));
        let kept_as_on_folder = report.warnings.iter().map(|w| w.track_id).collect();
        let read_back = readback::read_back(&Expected {
            folder,
            master_db,
            selection,
            db_id: selection.sync.db_id,
            may_be_absent,
            kept_as_on_folder,
            tracks: report.tracks,
            before: &before,
        });
        if !read_back.is_ok() {
            self.published = true;
            return self.failed(
                ErrorKind::Internal,
                format!(
                    "{} holds an export that did not read back as expected: do not take it to \
                     a player; export again, or recreate the folder. {}",
                    self.shown,
                    read_back
                        .problems
                        .iter()
                        .map(|p| p.detail.as_str())
                        .collect::<Vec<_>>()
                        .join("; ")
                ),
                false,
                Some(read_back),
            );
        }
        // Step 11.
        ExportOutcome::Exported(ExportedToFolder {
            schema_version: USB_SCHEMA_VERSION,
            folder: self.shown.clone(),
            mode: request.mode,
            recovered: self.recovered,
            up_to_date: report.up_to_date,
            tracks: report.tracks,
            playlists: report.playlists,
            tracks_added: report.tracks_added,
            tracks_updated: report.tracks_updated,
            reused: report.reused,
            in_place: report.in_place,
            removed: report.removed,
            playlists_added: report.playlists_added,
            playlists_removed: report.playlists_removed,
            bytes_copied: report.bytes_copied,
            analysis_files: report.analysis_files,
            artwork_files: report.artwork_files,
            skipped,
            failed_tracks: report.failed.clone(),
            warnings: report
                .warnings
                .iter()
                .map(|w| ExportWarning {
                    track_id: w.track_id.to_string(),
                    title: w.title.clone(),
                    reason: w.reason.clone(),
                    detail: w.detail.clone(),
                })
                .collect(),
            read_back,
            elapsed_ms: report.elapsed_ms,
        })
    }

    /// An error from upstream's export (not a cancel), in the app's words
    /// where it has some (`sync_error`, then `disconnected_during_export`).
    fn export_failed(&self, e: &rbl_export::ExportError) -> ExportOutcome {
        use rbl_export::{ExportError, PublicationError};
        let previous_restored = matches!(
            e,
            ExportError::Publication(PublicationError::PreviousLibraryRestored(_))
        );
        let (kind, message) = match e {
            ExportError::Conflict(message) => (ErrorKind::Refused, message.clone()),
            ExportError::Io(io) if io.kind() == std::io::ErrorKind::StorageFull => (
                ErrorKind::Unreadable,
                format!("{NO_SPACE_ON_DEVICE} ({io})"),
            ),
            ExportError::Io(io) if media_failed(io) => {
                (ErrorKind::Unreadable, format!("{MEDIA_FAILED} ({io})"))
            }
            _ if export_media_failed(e) => (ErrorKind::Unreadable, format!("{MEDIA_FAILED} ({e})")),
            ExportError::Io(io) => (io_kind(io), e.to_string()),
            _ => (ErrorKind::Internal, e.to_string()),
        };
        if !self.folder.is_dir() {
            return self.failed(
                ErrorKind::NotFound,
                format!("{DISCONNECTED} ({message})"),
                previous_restored,
                None,
            );
        }
        self.failed(kind, message, previous_restored, None)
    }
}

fn io_kind(e: &std::io::Error) -> ErrorKind {
    if e.kind() == std::io::ErrorKind::NotFound {
        ErrorKind::NotFound
    } else {
        ErrorKind::Unreadable
    }
}

/// The OS error codes of a drive that failed a read or write: EIO on Unix,
/// CRC, device hardware and I/O device errors on Windows (`commands.rs`,
/// `MEDIA_FAILURE_CODES`).
#[cfg(unix)]
const MEDIA_FAILURE_CODES: &[i32] = &[5];
#[cfg(windows)]
const MEDIA_FAILURE_CODES: &[i32] = &[23, 483, 1117];
#[cfg(not(any(unix, windows)))]
const MEDIA_FAILURE_CODES: &[i32] = &[];

/// The app's `media_failure_source`: an OS error among the sources that is
/// a media failure; the narrow `tempfile` text form too, never a path.
fn media_failure_source(error: &std::io::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(inner) = source {
        if let Some(io) = inner.downcast_ref::<std::io::Error>() {
            if io
                .raw_os_error()
                .is_some_and(|code| MEDIA_FAILURE_CODES.contains(&code))
            {
                return true;
            }
            source = io.get_ref().map(|inner| inner as _);
        } else {
            source = inner.source();
            if source.is_none() {
                let text = inner.to_string();
                if MEDIA_FAILURE_CODES.iter().any(|&code| {
                    let os_error = std::io::Error::from_raw_os_error(code).to_string();
                    text.strip_prefix(&os_error)
                        .is_some_and(|tail| tail.starts_with(" at path \"") && tail.ends_with('"'))
                }) {
                    return true;
                }
            }
        }
    }
    false
}

/// The app's `media_failed`: [`media_failure_source`], or the OS text when
/// the error's kind is not a definite other failure.
fn media_failed(error: &std::io::Error) -> bool {
    use std::io::ErrorKind as K;
    if media_failure_source(error) {
        return true;
    }
    if matches!(
        error.kind(),
        K::AlreadyExists
            | K::NotFound
            | K::PermissionDenied
            | K::ReadOnlyFilesystem
            | K::Unsupported
            | K::StorageFull
            | K::IsADirectory
    ) {
        return false;
    }
    let text = error.to_string();
    MEDIA_FAILURE_CODES
        .iter()
        .any(|code| text.contains(&format!("(os error {code})")))
}

/// The app's `export_media_failed`.
fn export_media_failed(error: &rbl_export::ExportError) -> bool {
    use rbl_export::{ExportError, PublicationError};
    match error {
        ExportError::Io(io) => media_failure_source(io),
        ExportError::DeviceGone => true,
        ExportError::Publication(error) => match error {
            PublicationError::CommitRecoveryRequired { cause, rollback } => {
                media_failure_source(cause) || media_failure_source(rollback)
            }
            PublicationError::VerificationRecoveryRequired { cause, rollback } => {
                export_media_failed(cause) || media_failure_source(rollback)
            }
            PublicationError::PreviousLibraryRestored(cause) => export_media_failed(cause),
        },
        _ => false,
    }
}

/// The call's private folder: the preparation cache, and the stand-in
/// folder for paths that are not absolute here when the root one cannot
/// be used. Mode 0700; removed when the call returns.
fn private_folder() -> std::io::Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix("rbx-sdk-export-")
        .tempdir()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

/// Upstream's skipped titles, each matched to the first unmatched track of
/// the selection's missing list with that title (in selection order); a
/// title that matches none keeps no id or path.
fn skipped(titles: &[String], missing: &[MissingAudio]) -> Vec<SkippedTrack> {
    let mut used = vec![false; missing.len()];
    titles
        .iter()
        .map(|title| {
            let shown = if title.is_empty() {
                "Untitled track"
            } else {
                title.as_str()
            };
            let found = missing
                .iter()
                .enumerate()
                .find(|(i, m)| !used[*i] && m.title == shown);
            match found {
                Some((i, m)) => {
                    used[i] = true;
                    SkippedTrack {
                        id: Some(m.id.clone()),
                        title: title.clone(),
                        path: Some(m.path.clone()),
                        local_path: m.local_path.clone(),
                    }
                }
                None => SkippedTrack {
                    id: None,
                    title: title.clone(),
                    path: None,
                    local_path: None,
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_cancel_is_the_apps_rule_with_the_sdks_stages() {
        for stage in [
            "selecting",
            "previewing",
            "planning",
            "checking",
            "copying",
            "database",
        ] {
            assert!(can_cancel(stage), "{stage}");
        }
        for stage in [
            "recovering",
            "verifying",
            "publishing",
            "finalizing",
            "reading_back",
            "verifying-all",
            "",
        ] {
            assert!(!can_cancel(stage), "{stage}");
        }
    }

    /// The firm requirement: no path that is not absolute here is left for
    /// upstream; the new path names no file, is the same every time, and
    /// an absolute path is left as it is.
    #[test]
    fn a_path_not_absolute_here_never_reaches_upstream() {
        use crate::usb::selection::keep_from_upstream;
        use std::path::PathBuf;
        let private = tempfile::tempdir().unwrap();
        let track = |path: &str| rbl_export::SourceTrack {
            source_path: PathBuf::from(path),
            ..Default::default()
        };
        let mut tracks = vec![
            track("Cargo.toml"),
            track("C:\\Music\\a.wav"),
            track("../../etc/passwd"),
            track(""),
            track("/abs/olute.mp3"),
        ];
        assert!(Path::new("Cargo.toml").is_file(), "the crate's manifest");
        keep_from_upstream(&mut tracks, private.path());
        for t in &tracks[..4] {
            assert!(t.source_path.is_absolute(), "{}", t.source_path.display());
            assert!(!t.source_path.exists(), "{}", t.source_path.display());
            assert!(
                std::fs::symlink_metadata(&t.source_path)
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
                "upstream's stat finds no file: {}",
                t.source_path.display()
            );
            assert_eq!(t.source_path.components().count(), 3, "one name, no `..`");
        }
        assert_eq!(tracks[4].source_path, PathBuf::from("/abs/olute.mp3"));
        let mut again = vec![track("Cargo.toml")];
        keep_from_upstream(&mut again, private.path());
        assert_eq!(again[0].source_path, tracks[0].source_path, "stable");
        assert_ne!(tracks[0].source_path, tracks[1].source_path);
    }

    #[test]
    fn skipped_titles_are_matched_to_the_missing_list_in_order() {
        let missing = |id: &str, title: &str| MissingAudio {
            id: id.into(),
            title: title.into(),
            path: format!("/m/{id}"),
            local_path: None,
            playlists: Vec::new(),
        };
        let list = [
            missing("1", "Same"),
            missing("2", "Same"),
            missing("3", "Untitled track"),
        ];
        let found = skipped(
            &["Same".into(), "Same".into(), String::new(), "Gone".into()],
            &list,
        );
        let ids: Vec<Option<&str>> = found.iter().map(|s| s.id.as_deref()).collect();
        assert_eq!(ids, [Some("1"), Some("2"), Some("3"), None]);
        assert_eq!(found[2].title, "");
        assert_eq!(found[3].path, None);
    }

    /// The source of upstream's app, `src-tauri/src/commands.rs`, from the
    /// checkout cargo built `rbl-export` from (the whole repository at the
    /// pinned tag).
    fn app_source() -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let out = std::process::Command::new(cargo)
            .args(["metadata", "--offline", "--format-version", "1"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(out.status.success(), "cargo metadata failed");
        let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let manifest = meta["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "rbl-export")
            .expect("rbl-export in the dependency graph")["manifest_path"]
            .as_str()
            .unwrap()
            .to_string();
        // `<checkout>/crates/rbl-export/Cargo.toml`.
        let checkout = Path::new(&manifest)
            .ancestors()
            .nth(3)
            .expect("the checkout above the crate");
        let source = checkout.join("src-tauri/src/commands.rs");
        std::fs::read_to_string(&source)
            .unwrap_or_else(|e| panic!("reading {}: {e}", source.display()))
    }

    /// The SDK's failure and refusal words are the app's, as its source
    /// spells them (a string split over lines with `\` read as Rust reads
    /// it).
    #[test]
    fn the_words_are_the_apps() {
        let app = app_source();
        for words in [
            QUIT_REKORDBOX,
            QUIT_REKORDBOX_AGAIN,
            NOT_VERIFIED,
            NO_SPACE_ON_DEVICE,
            DISCONNECTED,
        ] {
            assert!(
                app.contains(&format!("\"{words}\"")),
                "the app no longer says {words:?}"
            );
        }
        let start = app
            .find("const MEDIA_FAILED: &str = \"")
            .expect("the app's MEDIA_FAILED")
            + "const MEDIA_FAILED: &str = \"".len();
        let raw = &app[start..start + app[start..].find("\";").unwrap()];
        let mut joined = String::new();
        let mut rest = raw;
        while let Some(at) = rest.find("\\\n") {
            joined.push_str(&rest[..at]);
            rest = rest[at + 2..].trim_start();
        }
        joined.push_str(rest);
        assert_eq!(joined, MEDIA_FAILED);
        assert!(app.contains("const MEDIA_FAILURE_CODES: &[i32] = &[5];"));
        assert!(app.contains(
            "can_cancel: matches!(state, \"preparing\" | \"planning\" | \"checking\" | \"copying\" | \"converting\" | \"database\"),"
        ));
    }

    #[test]
    fn a_drive_error_is_told_by_its_os_code_not_its_path() {
        let eio = std::io::Error::from_raw_os_error(5);
        assert!(media_failed(&eio));
        assert!(export_media_failed(&rbl_export::ExportError::Io(eio)));
        assert!(export_media_failed(&rbl_export::ExportError::DeviceGone));
        let named = std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no such file: /x/(os error 5).mp3",
        );
        assert!(!media_failed(&named));
    }
}
