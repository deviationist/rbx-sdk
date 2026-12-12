//! The export's options, as the app's `write_export` gives them
//! (`src-tauri/src/commands.rs:2555`), with the app's default preferences
//! (decisions 7 and 8 of `docs/plans/usb-export.md`). The preview and the
//! write build them here, so the preview's estimate, and its "up to date",
//! are the write's own: upstream's request digest covers `defaults`, `sync`
//! and `keep_unlisted` (`rbl_export::incremental::request`), and a
//! non-empty `settings_files` is never up to date.
//!
//! Nothing here writes: the settings files are bytes handed to upstream's
//! export, which stages them on the folder itself.

use std::path::Path;

use rbl_devices::settings::{
    DevSetting, KeyDisplay, OverviewWaveform, WaveformColor, WaveformPosition,
};
use rbl_onelibrary::settings::StickSettings;

use super::selection::ExportSelection;

/// The `exportLibrary.db` menu rows a fresh folder's export starts from:
/// the DJ System pane's defaults (`categories`, `sorts` and `sub_column`
/// all `null`, `src/lib/preferences.ts:421`), which are upstream's
/// reference rows.
///
/// `library_defaults`, `src-tauri/src/device_settings.rs:260`, of the
/// default `StickDefaultsDto` (`src/app/App.tsx:585`).
pub(crate) fn library_defaults() -> StickSettings {
    StickSettings {
        sub_column: None,
        ..StickSettings::default()
    }
}

/// The `DEVSETTING.DAT` a folder without one is given: rekordbox's file at
/// its defaults, with the DJ System pane's four defaults over it (3Band,
/// Center, Half, Classic; `src/lib/preferences.ts:421`). Upstream's own
/// default colour is Blue, so the file differs from `DevSetting::default()`.
///
/// `dev_defaults`, `src-tauri/src/device_settings.rs:274`, of the default
/// `StickDefaultsDto`.
pub(crate) fn dev_defaults() -> DevSetting {
    let mut dev = DevSetting::default();
    dev.color = WaveformColor::TriBand;
    dev.position = WaveformPosition::Center;
    dev.overview = OverviewWaveform::Half;
    dev.key_display = KeyDisplay::Classic;
    dev
}

/// The settings files the export stages on `folder`: `DEVSETTING.DAT` from
/// [`dev_defaults`] when the export root has none. The app also adds the
/// My Settings files an Import stashed in its own state folder; the SDK
/// has no such stash, so none (decision 7: "My Settings as the crate copies
/// them", from this machine's rekordbox settings folder, inside the write).
///
/// `write_export`, `commands.rs:2579` to `:2590`. `root_name` is the root
/// the export uses (`rbl_export::export_root_name_with`).
pub(crate) fn settings_files(folder: &Path, root_name: &str) -> Vec<(String, Vec<u8>)> {
    let export_root = folder.join(root_name);
    let mut files = Vec::new();
    if !export_root.join("DEVSETTING.DAT").exists() {
        files.push(("DEVSETTING.DAT".to_owned(), dev_defaults().encode()));
    }
    files
}

/// What the export is given besides the selection, owned so that
/// [`Self::options`] can lend it.
pub(crate) struct Settings {
    pub defaults: StickSettings,
    pub settings_files: Vec<(String, Vec<u8>)>,
}

impl Settings {
    /// The defaults and the settings files for an export to `folder`, whose
    /// export root is `root_name`.
    pub(crate) fn for_folder(folder: &Path, root_name: &str) -> Self {
        Self {
            defaults: library_defaults(),
            settings_files: settings_files(folder, root_name),
        }
    }

    /// The options the preview gives upstream's `plan::preview`: the app's
    /// (`write_export`, `commands.rs:2593` to `:2611`) for an export with the
    /// default preferences: `sync` always given, `keep_unlisted` from the
    /// selection, no overrides, no conversion (`compatibility: None`), no
    /// XDJ-R1, no Verify all files. The write adds what only it uses: the
    /// root spelling for a blank volume, its preparation cache and the
    /// volume's identity. The preview reads neither: the root of a folder
    /// with no library does not change what it holds, and the cache is read
    /// only for a conversion, which is off.
    pub(crate) fn options<'a>(
        &'a self,
        selection: &'a ExportSelection,
    ) -> rbl_export::ExportOptions<'a> {
        rbl_export::ExportOptions {
            xdj_r1_support: false,
            defaults: Some(&self.defaults),
            sync: Some(&selection.sync),
            compatibility: None,
            root: None,
            settings_files: &self.settings_files,
            cache: None,
            expected_volume: None,
            verify_all: false,
            keep_unlisted: selection.keep_unlisted,
            db_id_override: None,
            my_tag_master_db_id_override: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dev_defaults_are_the_dj_system_panes() {
        let dev = dev_defaults();
        assert_eq!(dev.color, WaveformColor::TriBand);
        assert_eq!(dev.position, WaveformPosition::Center);
        assert_eq!(dev.overview, OverviewWaveform::Half);
        assert_eq!(dev.key_display, KeyDisplay::Classic);
        assert_ne!(dev.encode(), DevSetting::default().encode());
    }

    #[test]
    fn the_library_defaults_are_the_reference_rows() {
        assert_eq!(
            format!("{:?}", library_defaults()),
            format!("{:?}", StickSettings::default())
        );
    }

    #[test]
    fn a_folder_with_a_devsetting_gets_none() {
        let dir = tempfile::tempdir().unwrap();
        let files = settings_files(dir.path(), "PIONEER");
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "DEVSETTING.DAT");
        std::fs::create_dir(dir.path().join("PIONEER")).unwrap();
        std::fs::write(dir.path().join("PIONEER/DEVSETTING.DAT"), b"x").unwrap();
        assert_eq!(settings_files(dir.path(), "PIONEER"), Vec::new());
    }
}
