//! USB export to a folder (feature `rekordbox`): the app's export
//! selection, mirrored, upstream's preview of it, and the write
//! (`export_to_folder`, feature `write`).
//!
//! rbxport's export crate (`rbl-export`) writes a player library to a
//! folder from built tracks and playlists; its app builds them from the
//! library. The SDK mirrors the app's building (`selection`, each function
//! naming its source in `src-tauri/src/commands.rs`), so a caller gives
//! playlist and track ids ([`ExportRequest`]) and never upstream's types:
//! nothing the app never sends can reach the crate through the SDK.
//!
//! [`LibraryCopy::preview_export`](crate::LibraryCopy::preview_export) is
//! the read: the selection for a request on a folder, the tracks of the
//! whole selection whose audio is missing (the SDK's preview information,
//! built with the app's preflight function; the app's Export Playlist and
//! Track have no such list, and upstream's export skips such tracks and
//! reports them), and upstream's own preview
//! (`rbl_export::plan::preview`) of what an export would copy, keep and
//! remove, and the space it needs. It writes nothing and never recovers an
//! interrupted export.
//!
//! [`read_folder`] and [`verify_folder`] (`reads`) are the folder reads:
//! what a folder holds, and upstream's read-back of its databases. They
//! never write, never recover and never wait on a writer.
//!
//! `export_to_folder` (feature `write`, `export`) is the write: the same
//! steps as the preview, recovery of an interrupted export first, then
//! upstream's export (`rbl_export::export_cancellable`) with the app's
//! options, and a read-back (`readback`) of the folder, the databases and
//! the sources. `export` is the only file that calls upstream's export
//! writes.
//!
//! The rules are `docs/usb-export.md`; the JSON shape is
//! `docs/json-shape.md` (*USB*), with its own version,
//! [`USB_SCHEMA_VERSION`](crate::USB_SCHEMA_VERSION).

#[cfg(feature = "write")]
mod export;
pub(crate) mod folder;
mod model;
pub(crate) mod options;
pub(crate) mod preview;
#[cfg(feature = "write")]
pub(crate) mod readback;
mod reads;
pub(crate) mod selection;

#[cfg(feature = "write")]
pub use export::export_to_folder;
pub use model::{
    ChangeState, CheckState, ExportCancelled, ExportFailed, ExportOutcome, ExportProgress,
    ExportRefused, ExportToFolderOptions, ExportWarning, ExportedToFolder, FolderChanges,
    LeftoverState, ReadBack, ReadBackCheck, ReadBackProblem, SkippedTrack,
};
pub use model::{
    ExportMode, ExportPreview, ExportRefusal, ExportRefusalReason, ExportRequest, FolderState,
    FolderWriter, MissingAudio, MissingPlaylist, PreviewCounts, PreviewFolder, PreviewSelection,
    PreviewSpace, PreviewVerdict, SelectedPlaylist, SelectedTrack, SelectionOrigin,
};
pub use model::{FolderInfo, FolderLibraries, FolderPlaylist, FolderSelected, FolderVerify};
pub use reads::{read_folder, verify_folder};
