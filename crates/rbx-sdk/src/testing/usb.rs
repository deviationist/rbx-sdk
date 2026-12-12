//! USB export test support (feature `rekordbox`): what the SDK would hand
//! upstream's export, and a stand-in for a folder's free space.
//!
//! Upstream's types appear here only: the SDK's own API takes ids and gives
//! its own types. A test uses them to compare each built field with the
//! library, and to run upstream's export (from the test, never from the
//! SDK) on exactly what the preview estimated.

use std::path::Path;

use crate::error::LibraryError;
use crate::library::LibraryCopy;
use crate::usb::ExportRequest;

/// What the SDK's selection and options would hand upstream's export for a
/// request on a folder: the app's selection (`docs/usb-export.md`,
/// *Selection*), the stick defaults and the settings files.
pub struct UsbExportInputs {
    pub tracks: Vec<rbl_export::SourceTrack>,
    pub playlists: Vec<rbl_export::SourcePlaylist>,
    pub my_tags: Vec<rbl_export::SourceMyTag>,
    pub sync: rbl_export::SyncSource,
    pub keep_unlisted: bool,
    pub defaults: rbl_onelibrary::settings::StickSettings,
    pub settings_files: Vec<(String, Vec<u8>)>,
}

impl UsbExportInputs {
    /// The options the preview gives upstream's `plan::preview`, as the
    /// app's `write_export` gives them with the default preferences (no
    /// cache, no volume identity: the preview's own).
    #[must_use]
    pub fn options(&self) -> rbl_export::ExportOptions<'_> {
        rbl_export::ExportOptions {
            xdj_r1_support: false,
            defaults: Some(&self.defaults),
            sync: Some(&self.sync),
            compatibility: None,
            root: None,
            settings_files: &self.settings_files,
            cache: None,
            expected_volume: None,
            verify_all: false,
            keep_unlisted: self.keep_unlisted,
            db_id_override: None,
            my_tag_master_db_id_override: None,
        }
    }
}

/// The SDK's selection and options for `request` on `folder`, without the
/// preview's checks (the folder guard, the ids, the lease): the folder's
/// manifest and rekordbox's record are read as they are. Writes nothing.
/// For tests.
pub fn usb_export_inputs(
    copy: &LibraryCopy,
    folder: &Path,
    request: &ExportRequest,
) -> Result<UsbExportInputs, LibraryError> {
    let inputs = crate::usb::preview::inputs(copy, folder, request)?;
    let selection = inputs.selection;
    Ok(UsbExportInputs {
        tracks: selection.tracks,
        playlists: selection.playlists,
        my_tags: selection.my_tags,
        sync: selection.sync,
        keep_unlisted: selection.keep_unlisted,
        defaults: inputs.settings.defaults,
        settings_files: inputs.settings.settings_files,
    })
}

/// Runs `f` with the export preview's free-space read
/// (`fs2::available_space` of the folder) answering `bytes` on this thread.
/// The thread's own read comes back when `f` returns or panics. For tests.
pub fn with_free_space<T>(bytes: u64, f: impl FnOnce() -> T) -> T {
    use crate::usb::folder::stand_in;
    /// Puts back the stand-in that was there, on return or unwind.
    struct Restore(Option<u64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            stand_in::replace(self.0.take());
        }
    }
    let _restore = Restore(stand_in::replace(Some(bytes)));
    f()
}
