//! Versions that go into every result.

/// This SDK's version.
pub const SDK_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The upstream release the `rbl-*` crates are pinned to: a tag, or a commit
/// sha for the canary's `rev` builds. Must equal the pin in the workspace
/// `Cargo.toml` (the `pins` test checks it).
pub const UPSTREAM_TAG: &str = "v1.11.0";

/// The JSON schema version of the analysis surface. See `docs/json-shape.md`
/// for when it changes.
pub const SCHEMA_VERSION: u32 = 1;

/// The JSON schema version of the tag surface (`tags`, feature `rekordbox`).
/// Each surface has its own version: a breaking change bumps only its own.
pub const TAGS_SCHEMA_VERSION: u32 = 2;

/// The JSON schema version of the library surface (`library`, feature
/// `rekordbox`).
pub const LIBRARY_SCHEMA_VERSION: u32 = 1;

/// The JSON schema version of the edit surface (`add_track`, `edit_track`,
/// `delete_tracks` and the read-back, feature `rekordbox`; the edits
/// themselves need `write`).
pub const EDIT_SCHEMA_VERSION: u32 = 1;

/// The JSON schema version of the USB surface (`usb`, feature `rekordbox`:
/// the export request, its preview, the write's outcome and the folder
/// reads). An export is not a library edit: it has its own version.
pub const USB_SCHEMA_VERSION: u32 = 1;
