//! USB export to a folder (feature `rekordbox`): the app's export
//! selection, mirrored, and upstream's preview of it.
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
//! The rules are `docs/usb-export.md`; the JSON shape is
//! `docs/json-shape.md` (*USB*), with its own version,
//! [`USB_SCHEMA_VERSION`](crate::USB_SCHEMA_VERSION).

pub(crate) mod folder;
mod model;
pub(crate) mod options;
pub(crate) mod preview;
pub(crate) mod selection;

pub use model::{
    ExportMode, ExportPreview, ExportRefusal, ExportRefusalReason, ExportRequest, FolderState,
    FolderWriter, MissingAudio, MissingPlaylist, PreviewCounts, PreviewFolder, PreviewSelection,
    PreviewSpace, PreviewVerdict, SelectedPlaylist, SelectedTrack, SelectionOrigin,
};
