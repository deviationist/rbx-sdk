//! Shared by the USB export tests (`usb_*.rs`): a fixture library whose
//! tracks have real audio, analysis and artwork files, laid out as a
//! library is (`<root>/library/master.db` with `share/` beside it, the
//! audio in `<root>/music/`), and a temp folder standing in for the stick.
//! Only temp folders are touched.
//!
//! The fixture is the default library (`LibrarySpec::default()`: the tree
//! `Sets` > `Warm-up`, `Peak`; `Empty`; `Loose`; the intelligent `Fast`),
//! plus:
//!
//! - a nested empty folder `Sets` > `Later` (`LATER`);
//! - every track's audio a real file (the committed tones), except
//!   `Windows Track`, whose stored path `C:\Music\...` is not absolute here;
//! - `Cold Water` (in `Peak`) with its stored path gone and its
//!   `OrgFolderPath` a file, and `Brass Parade` (in `Loose`) with its
//!   stored path gone, a relative `rb_LocalFolderPath` that names a file in
//!   the working directory, and an `OrgFolderPath` that is a file;
//! - real analysis files in the share folder for every analysed track;
//! - artwork on `Sunrise Groove`;
//! - My Tags: the fixture builder's `Peak` (in the category `Situation`)
//!   on `Sunrise Groove`, its `Warm-up` on `Fast Lane`.
//!
//! The upstream export is run here, from the tests, on what the SDK would
//! hand it (`testing::usb_export_inputs`): the preview's own selection and
//! options. It reads this machine's rekordbox settings folder, so every
//! test that exports first checks there is none (`HOME` and
//! `XDG_CONFIG_HOME` point at empty folders: the Makefile's `test-usb`).
//! Each test runs only when `RBX_SDK_USB_TESTS=1`, which only that target
//! sets ([`enabled`]); the other test lines skip them.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::missing_panics_doc,
    clippy::format_push_string
)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::testing::{
    audio_fixture, fixture_library, fixture_sql, ids, jpeg_image, usb_export_inputs, Fixture,
    LibrarySpec, FIXTURE_PASSPHRASE,
};
use rbx_sdk::{ExportPreview, ExportRequest, LibraryCopy, LibraryOptions, PathMap};

/// The variable only `make test-usb` sets. These tests run upstream's
/// export, which copies the DJ's settings from this machine's rekordbox
/// settings folder, so they run only where `HOME` and `XDG_CONFIG_HOME` are
/// an empty folder: under that target, and never with the real `HOME`.
pub const GATE: &str = "RBX_SDK_USB_TESTS";

/// Whether the USB tests run here (`GATE` is `1`). Otherwise the test is
/// skipped, saying so on stderr.
#[must_use]
pub fn enabled() -> bool {
    if std::env::var_os(GATE).is_some_and(|v| v == "1") {
        return true;
    }
    eprintln!(
        "skipped: the USB export tests run only under `make test-usb` ({GATE}=1, with HOME \
         and XDG_CONFIG_HOME an empty folder)"
    );
    false
}

pub const STAMP: &str = "'2026-01-01 00:00:00.000 +00:00'";
/// The nested empty folder under `Sets`.
pub const LATER: &str = "900007";
/// The fixture's `DBID` (upstream's fixture builder), and the other
/// library's.
pub const DB_ID: u64 = 1_000_000_001;
pub const OTHER_DB_ID: u64 = 1_000_000_002;
/// The fixture builder's My Tags: the category `Situation` with `Peak`
/// and `Warm-up`.
pub const SITUATION: &str = "700001";
pub const PEAK_TIME: &str = "700002";
pub const OPENER: &str = "700003";
/// The track whose stored path is not absolute here.
pub const WINDOWS: &str = "10011";
pub const WINDOWS_PATH: &str = "C:\\Music\\Juliet\\windows-track.wav";
/// The track read from its `OrgFolderPath`.
pub const COLD_WATER: &str = "10005";
/// The track whose relative `rb_LocalFolderPath` is passed over.
pub const BRASS: &str = "10004";
/// The track with artwork.
pub const SUNRISE: &str = "10000";
pub const ARTWORK: &str = "/PIONEER/Artwork/0ab/fixture-artwork/artwork.jpg";

/// A track's id by its index in the default spec.
pub fn track(index: usize) -> String {
    format!("{}", 10_000 + index)
}

pub struct UsbLib {
    pub root: tempfile::TempDir,
    pub master: PathBuf,
    pub share: PathBuf,
    pub music: PathBuf,
    pub spec: LibrarySpec,
    /// Each track's audio file, by id; `None` for one with no file.
    pub audio: BTreeMap<String, Option<PathBuf>>,
    /// Where `Cold Water` and `Brass Parade` are read from.
    pub org_audio: PathBuf,
    pub brass_audio: PathBuf,
}

fn fixture_for(file_type: u8) -> (Fixture, &'static str) {
    match file_type {
        4 => (Fixture::M4aAac, "m4a"),
        5 => (Fixture::Flac, "flac"),
        11 => (Fixture::Wav, "wav"),
        12 => (Fixture::Aiff, "aiff"),
        _ => (Fixture::Mp3, "mp3"),
    }
}

/// The fixture library described in the module notes, under a new temp
/// folder; `db_id` is its `DBID`.
pub fn usb_library(db_id: u64) -> UsbLib {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("library");
    fs::create_dir(&folder).unwrap();
    let spec = LibrarySpec::default();
    let master = fixture_library(&folder, &spec).unwrap();
    let share = folder.join("share");
    fs::create_dir_all(&share).unwrap();
    let music = root.path().join("music");
    fs::create_dir(&music).unwrap();
    let mut sql = String::from("BEGIN;\n");
    let mut audio = BTreeMap::new();
    for (index, t) in spec.tracks.iter().enumerate() {
        if t.id == WINDOWS {
            audio.insert(t.id.clone(), None);
            continue;
        }
        let (which, extension) = fixture_for(t.file_type);
        let folder = music.join(format!("t{index:02}"));
        fs::create_dir(&folder).unwrap();
        let name = format!("{}.{extension}", t.title.to_lowercase().replace(' ', "-"));
        let file = audio_fixture(&folder, which, &name).unwrap();
        let stored = if t.id == COLD_WATER || t.id == BRASS {
            // Its stored path is gone; `OrgFolderPath` (below) is the file.
            music.join("gone").join(&name)
        } else {
            file.clone()
        };
        sql.push_str(&format!(
            "UPDATE djmdContent SET FolderPath = '{}' WHERE ID = '{}';\n",
            stored.display(),
            t.id
        ));
        audio.insert(t.id.clone(), Some(file));
    }
    let org_audio = audio[COLD_WATER].clone().unwrap();
    sql.push_str(&format!(
        "UPDATE djmdContent SET OrgFolderPath = '{}' WHERE ID = '{COLD_WATER}';\n",
        org_audio.display()
    ));
    // Brass Parade: its stored path is gone, its `rb_LocalFolderPath` is
    // relative and names a file in the tests' working directory (the
    // crate's own manifest), and its `OrgFolderPath` is the file. The app
    // would read the working directory's file; the SDK passes over it.
    let brass_audio = audio[BRASS].clone().unwrap();
    sql.push_str(&format!(
        "UPDATE djmdContent SET rb_LocalFolderPath = 'Cargo.toml', OrgFolderPath = '{}' \
         WHERE ID = '{BRASS}';\n",
        brass_audio.display()
    ));
    // The nested empty folder.
    sql.push_str(&format!(
        "INSERT INTO djmdPlaylist (ID, Seq, Name, Attribute, ParentID, SmartList, UUID, \
         rb_data_status, rb_local_data_status, rb_local_deleted, rb_local_synced, usn, \
         rb_local_usn, created_at, updated_at) VALUES ('{LATER}', 3, 'Later', 1, '{}', NULL, \
         'fixture-playlist-{LATER}', 256, 0, 0, 0, 1000, 1000, {STAMP}, {STAMP});\n",
        ids::SETS
    ));
    // My Tags on two tracks (the fixture builder makes the catalog).
    for (n, (tag, track)) in [(PEAK_TIME, SUNRISE), (OPENER, "10007")].iter().enumerate() {
        sql.push_str(&format!(
            "INSERT INTO djmdSongMyTag (ID, MyTagID, ContentID, TrackNo, UUID, rb_local_deleted, \
             created_at, updated_at) VALUES ('song-my-tag-{n}', '{tag}', '{track}', {}, \
             'uuid-song-my-tag-{n}', 0, {STAMP}, {STAMP});\n",
            n + 1
        ));
    }
    // Artwork on Sunrise Groove.
    sql.push_str(&format!(
        "UPDATE djmdContent SET ImagePath = '{ARTWORK}' WHERE ID = '{SUNRISE}';\n"
    ));
    if db_id != DB_ID {
        sql.push_str(&format!("UPDATE djmdProperty SET DBID = '{db_id}';\n"));
    }
    sql.push_str("COMMIT;\n");
    fixture_sql(&master, &sql).unwrap();

    // Real analysis files for every analysed track, and the artwork.
    for t in &spec.tracks {
        let Some(relative) = &t.analysis_path else {
            continue;
        };
        let dat = share.join(relative.trim_start_matches('/'));
        fs::create_dir_all(dat.parent().unwrap()).unwrap();
        let beats: Vec<rbl_anlz::Beat> = (0..8_u16)
            .map(|n| rbl_anlz::Beat {
                beat_number: n % 4 + 1,
                tempo_x100: u16::try_from(t.bpm_x100).unwrap(),
                time_ms: u32::from(n) * 469,
            })
            .collect();
        let files = rbl_anlz::author(
            &rbl_anlz::share_tree_ppth(&t.path),
            &beats,
            &[],
            rbl_anlz::Existing::default(),
        );
        fs::write(&dat, files.dat).unwrap();
        fs::write(dat.with_extension("EXT"), files.ext).unwrap();
        fs::write(dat.with_extension("2EX"), files.two_ex).unwrap();
    }
    let artwork = share.join(ARTWORK.trim_start_matches('/'));
    fs::create_dir_all(artwork.parent().unwrap()).unwrap();
    fs::write(&artwork, jpeg_image(500, 500)).unwrap();
    fs::write(artwork.with_file_name("artwork_s.jpg"), jpeg_image(80, 80)).unwrap();
    fs::write(
        artwork.with_file_name("artwork_m.jpg"),
        jpeg_image(240, 240),
    )
    .unwrap();
    UsbLib {
        root,
        master,
        share,
        music,
        spec,
        audio,
        org_audio,
        brass_audio,
    }
}

impl UsbLib {
    pub fn folder(&self) -> PathBuf {
        self.master.parent().unwrap().to_path_buf()
    }

    pub fn options(map: Option<PathMap>) -> LibraryOptions {
        LibraryOptions {
            passphrase: Some(FIXTURE_PASSPHRASE.into()),
            path_map: map.unwrap_or_default(),
        }
    }

    /// A fresh private copy of the library.
    pub fn copy(&self) -> LibraryCopy {
        LibraryCopy::open(&self.master, &Self::options(None)).unwrap()
    }

    /// Runs `sql` on the library (a change made in rekordbox between two
    /// exports).
    pub fn sql(&self, sql: &str) {
        fixture_sql(&self.master, sql).unwrap();
    }

    /// The stick: an empty temp folder beside the library.
    pub fn stick(&self, name: &str) -> PathBuf {
        let stick = self.root.path().join(name);
        fs::create_dir(&stick).unwrap();
        stick
    }
}

/// An additive request.
pub fn request(playlists: &[&str], tracks: &[&str]) -> ExportRequest {
    ExportRequest::add(
        playlists.iter().map(ToString::to_string).collect(),
        tracks.iter().map(ToString::to_string).collect(),
    )
}

/// No rekordbox settings folder on this machine, as the tests need it:
/// upstream's export copies the DJ's settings from it.
pub fn no_rekordbox_settings() {
    assert_eq!(
        rbl_core::paths::rekordbox_settings_dir(),
        None,
        "this machine has a rekordbox settings folder: run the USB tests with HOME and \
         XDG_CONFIG_HOME set to empty folders (the Makefile's line)"
    );
}

/// Upstream's export of what the SDK's preview would hand it for `request`
/// on `stick`: the test stands in for the write (the SDK's own comes with
/// `write`). Panics on any failure.
pub fn export(
    copy: &LibraryCopy,
    stick: &Path,
    request: &ExportRequest,
) -> rbl_export::ExportReport {
    export_at(copy, stick, request, None)
}

/// [`export`] with the root spelling upstream is asked for (`None`: its
/// own, `PIONEER` on a blank folder; `Hidden`: `.PIONEER`, as the app asks
/// for on an HFS+ volume).
pub fn export_at(
    copy: &LibraryCopy,
    stick: &Path,
    request: &ExportRequest,
    root: Option<rbl_export::ExportRoot>,
) -> rbl_export::ExportReport {
    no_rekordbox_settings();
    let inputs = usb_export_inputs(copy, stick, request).unwrap();
    let options = rbl_export::ExportOptions {
        root,
        ..inputs.options()
    };
    let report = rbl_export::export_cancellable(
        stick,
        &inputs.tracks,
        &inputs.playlists,
        &inputs.my_tags,
        &options,
        &mut |_| {},
        &|| false,
    )
    .unwrap();
    assert!(report.verified, "upstream verified the export");
    report
}

/// The preview, unwrapped.
pub fn preview(copy: &LibraryCopy, stick: &Path, request: &ExportRequest) -> ExportPreview {
    copy.preview_export(stick, request).unwrap()
}

/// The names on the stick in `export.pdb`'s tree, as `(name, folder)` in
/// tree order, read with upstream's reader.
pub fn on_stick(stick: &Path) -> Vec<(String, bool)> {
    let snapshot = rbl_export::snapshot::Snapshot::read(stick).unwrap();
    let library = snapshot.legacy.expect("export.pdb");
    let mut playlists: Vec<_> = library.playlists.iter().collect();
    playlists.sort_by_key(|p| (p.parent, p.sequence, p.id));
    playlists
        .into_iter()
        .map(|p| (p.name.clone(), p.folder))
        .collect()
}

/// Every entry under `dir` (not following links): its path relative to
/// `dir`, and for a file its bytes (for a link, its target). For "nothing changed" checks.
pub fn tree(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            let relative = path.strip_prefix(base).unwrap().to_path_buf();
            if kind.is_dir() {
                out.insert(relative, None);
                walk(base, &path, out);
            } else if kind.is_symlink() {
                let target = fs::read_link(&path).unwrap();
                out.insert(relative, Some(target.to_string_lossy().as_bytes().to_vec()));
            } else {
                out.insert(relative, Some(fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// What one `export_to_folder` call gave, with every progress event.
#[cfg(feature = "write")]
pub struct Exported {
    pub outcome: rbx_sdk::ExportOutcome,
    pub events: Vec<rbx_sdk::ExportProgress>,
}

/// The SDK's write of `request` from `lib` to `stick`, allowed to write,
/// with no cancel and the device list answering "no listed volume"
/// (`PIONEER`), so no test lists this machine's volumes.
#[cfg(feature = "write")]
pub fn write(lib: &UsbLib, stick: &Path, request: &ExportRequest) -> Exported {
    write_with(lib, stick, request, &write_options(None), &|_| false)
}

/// The write's options: read-write, the fixture's passphrase, `map`.
#[cfg(feature = "write")]
pub fn write_options(map: Option<PathMap>) -> rbx_sdk::ExportToFolderOptions {
    rbx_sdk::ExportToFolderOptions {
        access: rbx_sdk::AccessMode::ReadWrite,
        passphrase: Some(FIXTURE_PASSPHRASE.into()),
        path_map: map,
    }
}

/// [`write`] with its options and a cancel that is asked with the events
/// seen so far.
#[cfg(feature = "write")]
pub fn write_with(
    lib: &UsbLib,
    stick: &Path,
    request: &ExportRequest,
    options: &rbx_sdk::ExportToFolderOptions,
    cancel: &dyn Fn(&[rbx_sdk::ExportProgress]) -> bool,
) -> Exported {
    no_rekordbox_settings();
    let events = std::cell::RefCell::new(Vec::new());
    let outcome = rbx_sdk::testing::with_volume_file_system(None, || {
        rbx_sdk::export_to_folder(
            &lib.master,
            stick,
            request,
            options,
            &mut |p| events.borrow_mut().push(p.clone()),
            &|| cancel(&events.borrow()),
        )
    });
    Exported {
        outcome,
        events: events.into_inner(),
    }
}

/// The `exported` outcome, or a panic naming what came instead.
#[cfg(feature = "write")]
pub fn exported(outcome: &rbx_sdk::ExportOutcome) -> &rbx_sdk::ExportedToFolder {
    match outcome {
        rbx_sdk::ExportOutcome::Exported(done) => {
            assert!(done.read_back.is_ok(), "{:?}", done.read_back);
            done
        }
        other => panic!("not exported: {other:#?}"),
    }
}
