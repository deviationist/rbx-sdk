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

/// Runs `f` with the export's device list (`rbl_devices::list`, which the
/// write asks for the file system of the volume mounted at the folder, to
/// pick the root spelling as the app does) answering `file_system` for
/// every folder on this thread: `None` for a folder that is no listed
/// device's mount point (`PIONEER`), `Some("hfs")` for an HFS+ volume
/// (`.PIONEER`). So no test lists this machine's volumes. The thread's own
/// list comes back when `f` returns or panics. For tests.
pub fn with_volume_file_system<T>(file_system: Option<&str>, f: impl FnOnce() -> T) -> T {
    use crate::usb::folder::volume_stand_in::{self as stand_in, Volume};
    /// Puts back the stand-in that was there, on return or unwind.
    struct Restore(Option<Volume>);
    impl Drop for Restore {
        fn drop(&mut self) {
            stand_in::replace(self.0.take());
        }
    }
    let _restore = Restore(stand_in::replace(Some(Volume(
        file_system.map(str::to_owned),
    ))));
    f()
}

/// Runs `f` with `hook` called on this thread just before the export's
/// read-back (feature `write`), with the folder: a test changes a file
/// there, or a source, to see the read-back name it. The thread's own hook
/// (none) comes back when `f` returns or panics. For tests.
#[cfg(feature = "write")]
pub fn with_before_read_back<T>(hook: impl Fn(&Path) + 'static, f: impl FnOnce() -> T) -> T {
    use crate::usb::readback::hook::{self, Hook};
    /// Puts back the hook that was there, on return or unwind.
    struct Restore(Option<Hook>);
    impl Drop for Restore {
        fn drop(&mut self) {
            hook::replace(self.0.take());
        }
    }
    let _restore = Restore(hook::replace(Some(std::rc::Rc::new(hook))));
    f()
}
