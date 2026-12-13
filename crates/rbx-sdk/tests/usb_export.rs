//! `export_to_folder`: the app's Export Playlist, Export Folder and Export
//! Track to a temp folder standing in for a stick, read back. A first
//! export; the same again (up to date, nothing written); a second playlist
//! (the first re-exported); Export Track; a track taken out of a held
//! playlist (its audio removed); missing audio skipped and reported; a
//! stored path that is not absolute here never handed to upstream; a
//! library file already on the folder (pointed at, not copied); a stick as
//! rekordbox leaves it (its playlists kept, its tracks adopted); the root
//! spelling of an HFS+ volume; cancel; an interrupted export (a child
//! process aborted at publishing and at finalizing) recovered by the next;
//! each read-back check made to fail; a panicking callback. Every export
//! checks the library's `master.db` is byte for byte as it was. Feature
//! `write`; run only by `make test-usb` (`usb_common`).
#![cfg(feature = "write")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod usb_common;

use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::testing::{ids, with_before_read_back, with_volume_file_system};
use rbx_sdk::{
    ChangeState, CheckState, ErrorKind, ExportMode, ExportOutcome, LeftoverState, PathMap,
    PreviewVerdict, ReadBackCheck, USB_SCHEMA_VERSION,
};
use usb_common::{
    exported, request, track, tree, usb_library, write, write_options, write_with, UsbLib, DB_ID,
    WINDOWS, WINDOWS_PATH,
};

/// The library's files, byte for byte: what an export must never change.
fn library_state(lib: &UsbLib) -> (Vec<u8>, BTreeTree) {
    (fs::read(&lib.master).unwrap(), tree(&lib.share))
}

type BTreeTree = std::collections::BTreeMap<PathBuf, Option<Vec<u8>>>;

/// The audio files' sizes and times: the sources an export only reads.
fn audio_state(lib: &UsbLib) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut out = Vec::new();
    for entry in tree(&lib.music).keys() {
        let path = lib.music.join(entry);
        let meta = fs::metadata(&path).unwrap();
        if meta.is_file() {
            out.push((path, meta.len(), meta.modified().unwrap()));
        }
    }
    out
}

/// The tracks `export.pdb` holds on `stick`, by title, sorted.
fn titles_on(stick: &Path) -> Vec<String> {
    let snapshot = rbl_export::snapshot::Snapshot::read(stick).unwrap();
    let mut titles: Vec<String> = snapshot
        .legacy
        .unwrap()
        .tracks
        .into_iter()
        .map(|t| t.title)
        .collect();
    titles.sort();
    titles
}

/// Every file under `stick`'s `Contents/`, relative.
fn contents(stick: &Path) -> Vec<PathBuf> {
    let dir = stick.join("Contents");
    if !dir.is_dir() {
        return Vec::new();
    }
    tree(&dir)
        .into_iter()
        .filter(|(_, bytes)| bytes.is_some())
        .map(|(path, _)| path)
        .collect()
}

/// The stages the events went through, each once, in order.
fn stages(events: &[rbx_sdk::ExportProgress]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in events {
        if out.last() != Some(&e.stage) {
            out.push(e.stage.clone());
        }
    }
    out
}

/// A first export to an empty folder, read back; then the same again is up
/// to date and writes nothing.
#[test]
fn a_first_export_then_the_same_again() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let library = library_state(&lib);
    let audio = audio_state(&lib);
    let r = request(&[ids::WARM_UP, ids::PEAK], &[]);
    let first = write(&lib, &stick, &r);
    let done = exported(&first.outcome);
    assert_eq!(done.schema_version, USB_SCHEMA_VERSION);
    assert_eq!(done.folder, stick.display().to_string());
    assert_eq!(done.mode, ExportMode::Add);
    assert!(!done.recovered && !done.up_to_date);
    assert_eq!((done.tracks, done.tracks_added, done.reused), (6, 6, 0));
    assert_eq!(done.playlists_added, 2, "{done:?}");
    assert!(done.bytes_copied > 0 && done.analysis_files > 0);
    assert_eq!(done.artwork_files, 4, "Sunrise Groove's image, four files");
    assert!(done.skipped.is_empty() && done.failed_tracks.is_empty());
    let rb = &done.read_back;
    assert_eq!(
        (
            rb.databases,
            rb.selection,
            rb.other_files,
            rb.leftovers,
            rb.source
        ),
        (
            CheckState::Ok,
            CheckState::Ok,
            ChangeState::Unchanged,
            LeftoverState::None,
            ChangeState::Unchanged
        )
    );
    assert_eq!(rb.kept_playlists, 0);
    for name in ["export.pdb", "exportExt.pdb", "exportLibrary.db"] {
        assert!(
            stick.join("PIONEER/rekordbox").join(name).is_file(),
            "{name}"
        );
    }
    assert!(stick.join("PIONEER/DEVSETTING.DAT").is_file());
    assert!(!stick.join(".PIONEER").exists());
    assert_eq!(library_state(&lib), library, "the library is as it was");
    assert_eq!(audio_state(&lib), audio, "the sources are as they were");
    // The stages: the SDK's, then upstream's, then the read-back; a cancel
    // is possible up to the databases and not after.
    let seen = stages(&first.events);
    assert_eq!(seen.first().map(String::as_str), Some("selecting"));
    assert_eq!(seen.last().map(String::as_str), Some("reading_back"));
    for stage in [
        "previewing",
        "copying",
        "database",
        "verifying",
        "publishing",
    ] {
        assert!(seen.iter().any(|s| s == stage), "{stage} in {seen:?}");
    }
    for e in &first.events {
        let before_verifying = matches!(
            e.stage.as_str(),
            "selecting" | "previewing" | "planning" | "checking" | "copying" | "database"
        );
        assert_eq!(e.can_cancel, before_verifying, "{e:?}");
    }

    let before = tree(&stick);
    let again = write(&lib, &stick, &r);
    let done = exported(&again.outcome);
    assert!(done.up_to_date, "{done:?}");
    assert_eq!((done.tracks_added, done.bytes_copied), (0, 0));
    assert_eq!(tree(&stick), before, "nothing written");
    assert_eq!(library_state(&lib), library);
}

/// A second playlist re-exports the held one; Export Track adds a loose
/// track; a track taken out of a held playlist in the library leaves the
/// folder with its audio.
#[test]
fn held_playlists_loose_tracks_and_a_track_taken_out() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    exported(&write(&lib, &stick, &request(&[ids::WARM_UP], &[])).outcome);
    let files = contents(&stick);
    assert_eq!(
        files.len(),
        2,
        "Warm-up's two tracks (one twice): {files:?}"
    );

    // A second playlist: Warm-up stays (held), Loose is added.
    let second = write(&lib, &stick, &request(&[ids::LOOSE], &[]));
    let done = exported(&second.outcome);
    assert_eq!((done.tracks, done.tracks_added, done.reused), (4, 2, 2));
    assert_eq!(done.playlists_added, 1);
    let names: Vec<String> = usb_common::on_stick(&stick)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(names.contains(&"Warm-up".to_owned()) && names.contains(&"Loose".to_owned()));

    // Export Track: a track in no playlist.
    let third = write(&lib, &stick, &request(&[], &[&track(8)]));
    let done = exported(&third.outcome);
    assert_eq!((done.tracks, done.tracks_added), (5, 1));
    assert!(titles_on(&stick).contains(&"Slow Burn".to_owned()));
    let manifest = rbl_export::Manifest::load(&stick).unwrap();
    assert_eq!(manifest.loose, [10_008]);

    // A track taken out of Warm-up in the library: off the folder, audio too.
    lib.sql(&format!(
        "DELETE FROM djmdSongPlaylist WHERE PlaylistID = '{}' AND ContentID = '{}';",
        ids::WARM_UP,
        track(1)
    ));
    let before = contents(&stick);
    let fourth = write(&lib, &stick, &request(&[ids::LOOSE], &[]));
    let done = exported(&fourth.outcome);
    assert_eq!(done.removed, 1, "{done:?}");
    assert!(!titles_on(&stick).contains(&"Deep Current".to_owned()));
    let after = contents(&stick);
    assert_eq!(after.len(), before.len() - 1, "{before:?} -> {after:?}");
    assert!(
        titles_on(&stick).contains(&"Slow Burn".to_owned()),
        "the loose track stays"
    );
}

/// A track whose audio is not there is skipped and reported, with its
/// stored path and the map's local path; the rest exports. Then a track
/// whose stored path is relative and names a file in the working
/// directory: upstream never gets that path, so the file is not read or
/// copied.
#[test]
fn missing_audio_is_skipped_and_a_relative_path_never_reaches_upstream() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let map = PathMap::parse("C:/Music=/srv/music").unwrap();
    let out = write_with(
        &lib,
        &stick,
        &request(&[ids::FAST], &[]),
        &write_options(Some(map)),
        &|_| false,
    );
    let done = exported(&out.outcome);
    assert_eq!(done.skipped.len(), 1, "{:?}", done.skipped);
    let skipped = &done.skipped[0];
    assert_eq!(skipped.id.as_deref(), Some(WINDOWS));
    assert_eq!(skipped.title, "Windows Track");
    assert_eq!(skipped.path.as_deref(), Some(WINDOWS_PATH));
    assert_eq!(
        skipped.local_path.as_deref(),
        Some("/srv/music/Juliet/windows-track.wav")
    );
    assert!(!titles_on(&stick).contains(&"Windows Track".to_owned()));
    assert!(done.tracks >= 1);

    // A stored path that is relative, naming the crate's own manifest in
    // the tests' working directory, with no other path.
    assert!(Path::new("Cargo.toml").is_file());
    lib.sql(&format!(
        "UPDATE djmdContent SET FolderPath = 'Cargo.toml', rb_LocalFolderPath = NULL, \
         OrgFolderPath = NULL WHERE ID = '{}';",
        track(3)
    ));
    let stick = lib.stick("usb2");
    let out = write(&lib, &stick, &request(&[ids::LOOSE], &[]));
    let done = exported(&out.outcome);
    let skipped: Vec<(Option<&str>, Option<&str>)> = done
        .skipped
        .iter()
        .map(|s| (s.id.as_deref(), s.path.as_deref()))
        .collect();
    assert_eq!(skipped, [(Some(track(3).as_str()), Some("Cargo.toml"))]);
    for (path, _) in tree(&stick) {
        assert_ne!(
            path.file_name().and_then(|n| n.to_str()),
            Some("Cargo.toml"),
            "the working directory's file was copied: {}",
            path.display()
        );
    }
    // What upstream was handed, as its record keeps it: no input path is
    // relative.
    let manifest = rbl_export::Manifest::load(&stick).unwrap();
    let inputs = &manifest.generation.as_ref().unwrap().inputs;
    assert!(!inputs.is_empty());
    for path in inputs.keys() {
        assert!(Path::new(path).is_absolute(), "{path}");
    }
    assert!(manifest
        .tracks
        .iter()
        .all(|t| Path::new(&t.source).is_absolute()));
    // The same selection again stays up to date (the stand-in path is the
    // same every call), and still reports the track skipped.
    let again = write(&lib, &stick, &request(&[ids::LOOSE], &[]));
    let done = exported(&again.outcome);
    assert!(done.up_to_date);
    let skipped: Vec<Option<&str>> = done.skipped.iter().map(|s| s.id.as_deref()).collect();
    assert_eq!(skipped, [Some(track(3).as_str())]);
}

/// A library file that already lives on the folder is pointed at where it
/// is, never copied, moved or changed.
#[test]
fn a_library_file_on_the_folder_is_pointed_at() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let source = lib.audio[&track(3)].clone().unwrap();
    fs::create_dir(stick.join("Music")).unwrap();
    let on_stick = stick.join("Music").join(source.file_name().unwrap());
    fs::copy(&source, &on_stick).unwrap();
    lib.sql(&format!(
        "UPDATE djmdContent SET FolderPath = '{}' WHERE ID = '{}';",
        on_stick.display(),
        track(3)
    ));
    let bytes = fs::read(&on_stick).unwrap();
    let time = fs::metadata(&on_stick).unwrap().modified().unwrap();
    let out = write(&lib, &stick, &request(&[ids::LOOSE], &[]));
    let done = exported(&out.outcome);
    assert_eq!(done.in_place, 1, "{done:?}");
    assert_eq!(fs::read(&on_stick).unwrap(), bytes);
    assert_eq!(fs::metadata(&on_stick).unwrap().modified().unwrap(), time);
    assert!(
        !contents(&stick)
            .iter()
            .any(|p| p.file_name() == on_stick.file_name()),
        "not copied under Contents/"
    );
}

/// A stick as rekordbox leaves it (an export with its manifest removed):
/// its playlists stay as they are, the read-back checks them, and its
/// tracks of the source's size are adopted.
#[test]
fn a_rekordbox_stick_keeps_its_playlists() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    exported(&write(&lib, &stick, &request(&[ids::WARM_UP, ids::LOOSE], &[])).outcome);
    fs::remove_file(stick.join("PIONEER/rbxport/manifest.json")).unwrap();
    let out = write(&lib, &stick, &request(&[ids::LOOSE], &[]));
    let done = exported(&out.outcome);
    assert!(done.read_back.kept_playlists >= 1, "{:?}", done.read_back);
    assert_eq!(
        done.bytes_copied, 0,
        "adopted or carried, nothing copied: {done:?}"
    );
    let names: Vec<String> = usb_common::on_stick(&stick)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert!(names.contains(&"Warm-up".to_owned()), "{names:?}");
}

/// The root spelling as the app picks it from the volume's file system:
/// `.PIONEER` on an HFS+ volume with no library yet, `PIONEER` otherwise.
#[test]
fn an_hfs_volume_gets_the_hidden_root() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    usb_common::no_rekordbox_settings();
    let outcome = with_volume_file_system(Some("hfs"), || {
        rbx_sdk::export_to_folder(
            &lib.master,
            &stick,
            &request(&[ids::LOOSE], &[]),
            &write_options(None),
            &mut |_| {},
            &|| false,
        )
    });
    exported(&outcome);
    assert!(stick.join(".PIONEER/rekordbox/export.pdb").is_file());
    assert!(!stick.join("PIONEER").exists());
}

/// A cancel after the first copy: nothing published, no stage left; on a
/// fresh folder only upstream's empty folders and its lock file. A cancel
/// before the call leaves the folder untouched. On a folder with an
/// export, a cancel keeps that export as it was.
#[test]
fn a_cancel_leaves_the_folder_as_it_was() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let library = library_state(&lib);
    let stick = lib.stick("usb");
    let r = request(&[ids::WARM_UP, ids::PEAK], &[]);
    let after_first_copy =
        |events: &[rbx_sdk::ExportProgress]| events.iter().any(|e| e.stage == "copying");
    let out = write_with(&lib, &stick, &r, &write_options(None), &after_first_copy);
    let ExportOutcome::Cancelled(c) = &out.outcome else {
        panic!("{:#?}", out.outcome);
    };
    assert!(!c.recovered && !c.recovery_pending);
    let mut added = c.folder_changed.added.clone();
    added.sort();
    assert_eq!(
        added,
        [
            ".rbxport-write.lock",
            "Contents",
            "PIONEER",
            "PIONEER/USBANLZ",
            "PIONEER/rekordbox"
        ]
    );
    assert!(c.folder_changed.changed.is_empty() && c.folder_changed.removed.is_empty());
    let names: Vec<_> = tree(&stick).into_keys().collect();
    assert_eq!(names.len(), 5, "{names:?}");
    assert_eq!(library_state(&lib), library);

    // A cancel before the call: nothing at all.
    let fresh = lib.stick("usb2");
    let out = write_with(&lib, &fresh, &r, &write_options(None), &|_| true);
    let ExportOutcome::Cancelled(c) = &out.outcome else {
        panic!("{:#?}", out.outcome);
    };
    assert!(c.folder_changed.is_empty(), "{c:?}");
    assert!(tree(&fresh).is_empty());

    // A folder with an export keeps it.
    exported(&write(&lib, &stick, &request(&[ids::WARM_UP], &[])).outcome);
    let before = tree(&stick);
    let out = write_with(
        &lib,
        &stick,
        &request(&[ids::PEAK], &[]),
        &write_options(None),
        &after_first_copy,
    );
    assert!(
        matches!(out.outcome, ExportOutcome::Cancelled(_)),
        "{:#?}",
        out.outcome
    );
    assert_eq!(tree(&stick), before, "the previous export, as it was");
}

/// The variable the child process reads: the folder it exports to and the
/// stage it aborts at, `<stage>:<library root>`.
const CHILD: &str = "RBX_SDK_USB_ABORT_CHILD";

/// Run only as the child of `an_interrupted_export_is_recovered_by_the_next`:
/// exports Warm-up and Peak from the library at the given root to its
/// `usb` folder, and aborts the process at the given stage.
#[test]
#[ignore = "run as a child process by an_interrupted_export_is_recovered_by_the_next"]
fn child_aborts_at_a_stage() {
    let Some(spec) = std::env::var_os(CHILD) else {
        return;
    };
    let spec = spec.to_string_lossy().into_owned();
    let (stage, root) = spec.split_once(':').unwrap();
    let root = PathBuf::from(root);
    let master = root.join("library/master.db");
    let stick = root.join("usb");
    usb_common::no_rekordbox_settings();
    let _ = with_volume_file_system(None, || {
        rbx_sdk::export_to_folder(
            &master,
            &stick,
            &request(&[ids::WARM_UP, ids::PEAK], &[]),
            &write_options(None),
            &mut |p| {
                if p.stage == stage {
                    std::process::abort();
                }
            },
            &|| false,
        )
    });
    panic!("the export did not reach {stage}");
}

/// Runs the child, its temp folder inside the library's (the aborted
/// process removes none of its own private folders; the test's removes
/// them all).
fn abort_child_at(lib: &UsbLib, stage: &str) {
    let temp = lib.root.path().join("child-tmp");
    fs::create_dir_all(&temp).unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "child_aborts_at_a_stage",
            "--ignored",
            "--test-threads=1",
        ])
        .env(CHILD, format!("{stage}:{}", lib.root.path().display()))
        .env("TMPDIR", &temp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(!status.success(), "the child aborted");
}

/// A run killed at `publishing` leaves its stage, which the next export
/// removes; one killed at `finalizing` (publication committed, not yet
/// verified) leaves its journal: the preview says it needs recovery, and
/// the next export finishes or rolls it back and reads back.
#[test]
fn an_interrupted_export_is_recovered_by_the_next() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let r = request(&[ids::WARM_UP, ids::PEAK], &[]);

    abort_child_at(&lib, "publishing");
    assert!(!rbl_export::recovery_pending(&stick));
    let staged: Vec<_> = fs::read_dir(&stick)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".rbxport-staging-"))
        .collect();
    assert_eq!(staged.len(), 1, "the killed run's stage is left");
    let done = write(&lib, &stick, &r);
    let done = exported(&done.outcome);
    assert!(!done.recovered);
    assert_eq!(done.read_back.leftovers, LeftoverState::None);

    let stick2 = lib.root.path().join("usb");
    fs::remove_dir_all(&stick2).unwrap();
    fs::create_dir(&stick2).unwrap();
    exported(&write(&lib, &stick2, &request(&[ids::LOOSE], &[])).outcome);
    abort_child_at(&lib, "finalizing");
    assert!(rbl_export::recovery_pending(&stick2), "the journal is left");
    let preview = lib.copy().preview_export(&stick2, &r).unwrap();
    assert_eq!(preview.verdict, PreviewVerdict::WouldRecoverFirst);
    let out = write(&lib, &stick2, &r);
    let done = exported(&out.outcome);
    assert!(done.recovered, "{done:?}");
    assert!(stages(&out.events)
        .first()
        .is_some_and(|s| s == "recovering"));
    assert!(!rbl_export::recovery_pending(&stick2));
    let names: Vec<String> = usb_common::on_stick(&stick2)
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    for name in ["Warm-up", "Peak", "Loose"] {
        assert!(names.contains(&name.to_owned()), "{name} in {names:?}");
    }
}

/// Each read-back check made to fail on purpose, through the test hook
/// that runs just before it: `failed`, the check named, `folder_changed`.
#[test]
fn each_read_back_check_names_a_mismatch() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let r = request(&[ids::WARM_UP], &[]);
    let run = |name: &str, setup: &dyn Fn(&Path), hook: Box<dyn Fn(&Path)>| {
        let stick = lib.stick(name);
        setup(&stick);
        let out = with_before_read_back(hook, || write(&lib, &stick, &r));
        let ExportOutcome::Failed(f) = out.outcome else {
            panic!("{name}: {:#?}", out.outcome);
        };
        assert!(f.folder_changed, "{name}");
        assert_eq!(f.error.kind, ErrorKind::Internal, "{name}");
        assert!(
            f.error.message.contains("did not read back as expected"),
            "{name}: {}",
            f.error.message
        );
        f.read_back.expect("the read-back")
    };
    // A file beside the export, changed.
    let rb = run(
        "other",
        &|stick| fs::write(stick.join("notes.txt"), b"mine").unwrap(),
        Box::new(|stick| fs::write(stick.join("notes.txt"), b"changed").unwrap()),
    );
    assert_eq!(rb.other_files, ChangeState::Changed);
    assert!(rb
        .problems
        .iter()
        .any(|p| p.check == ReadBackCheck::OtherFiles && p.detail.contains("notes.txt")));
    // A stage left on the folder.
    let rb = run(
        "stage",
        &|_| {},
        Box::new(|stick| fs::create_dir(stick.join(".rbxport-staging-test")).unwrap()),
    );
    assert_eq!(rb.leftovers, LeftoverState::Found);
    // The source library changed.
    let master = lib.master.clone();
    let rb = run(
        "source",
        &|_| {},
        Box::new(move |_| {
            let mut bytes = fs::read(&master).unwrap();
            bytes.extend_from_slice(&[0; 16]);
            fs::write(&master, bytes).unwrap();
        }),
    );
    assert_eq!(rb.source, ChangeState::Changed);
    let len = fs::metadata(&lib.master).unwrap().len();
    let bytes = fs::read(&lib.master).unwrap();
    fs::write(&lib.master, &bytes[..usize::try_from(len).unwrap() - 16]).unwrap();
    // An exported audio file gone: the selection.
    let rb = run(
        "audio",
        &|_| {},
        Box::new(|stick| {
            let file = contents(stick).into_iter().next().unwrap();
            fs::remove_file(stick.join("Contents").join(file)).unwrap();
        }),
    );
    assert_eq!(rb.selection, CheckState::Mismatch);
    assert!(rb
        .problems
        .iter()
        .any(|p| p.check == ReadBackCheck::Selection && p.detail.contains("audio")));
    // The two libraries made to disagree: `exportLibrary.db` from an export
    // of another playlist. The databases, and the selection.
    let other = lib.stick("other-playlist");
    exported(&write(&lib, &other, &request(&[ids::LOOSE], &[])).outcome);
    let rb = run(
        "databases",
        &|_| {},
        Box::new(move |stick| {
            fs::copy(
                other.join("PIONEER/rekordbox/exportLibrary.db"),
                stick.join("PIONEER/rekordbox/exportLibrary.db"),
            )
            .unwrap();
        }),
    );
    assert_eq!(rb.databases, CheckState::Mismatch);
    assert_eq!(rb.selection, CheckState::Mismatch);
    // A playlist of the folder's own, not the selection's, gone: its
    // libraries replaced by an export of the same tracks without it.
    let plain = lib.stick("plain");
    exported(&write(&lib, &plain, &r).outcome);
    let rb = run(
        "kept",
        &|stick| {
            exported(&write(&lib, stick, &request(&[ids::WARM_UP, ids::LOOSE], &[])).outcome);
            fs::remove_file(stick.join("PIONEER/rbxport/manifest.json")).unwrap();
        },
        Box::new(move |stick| {
            for name in ["export.pdb", "exportExt.pdb", "exportLibrary.db"] {
                fs::copy(
                    plain.join("PIONEER/rekordbox").join(name),
                    stick.join("PIONEER/rekordbox").join(name),
                )
                .unwrap();
            }
        }),
    );
    assert!(
        rb.problems
            .iter()
            .any(|p| p.check == ReadBackCheck::KeptPlaylists),
        "{rb:?}"
    );
}

/// A panic in the caller's progress callback is `failed`, `internal`; the
/// stage it interrupted is dropped and nothing is published.
#[test]
fn a_panicking_callback_is_a_failure() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    usb_common::no_rekordbox_settings();
    let outcome = with_volume_file_system(None, || {
        rbx_sdk::export_to_folder(
            &lib.master,
            &stick,
            &request(&[ids::WARM_UP], &[]),
            &write_options(None),
            &mut |p| assert!(p.stage != "copying", "the caller's callback panicked"),
            &|| false,
        )
    });
    let ExportOutcome::Failed(f) = outcome else {
        panic!("{outcome:#?}");
    };
    assert_eq!(f.error.kind, ErrorKind::Internal);
    assert!(f.error.message.contains("panicked"), "{}", f.error.message);
    assert!(!f.recovery_pending);
    assert!(!stick.join("PIONEER/rekordbox/export.pdb").exists());
    assert!(!fs::read_dir(&stick).unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".rbxport-staging-")));
    // A panic in the cancel callback, once upstream's export runs.
    let stick = lib.stick("usb2");
    let asked = std::cell::Cell::new(0_u32);
    let outcome = with_volume_file_system(None, || {
        rbx_sdk::export_to_folder(
            &lib.master,
            &stick,
            &request(&[ids::WARM_UP], &[]),
            &write_options(None),
            &mut |_| {},
            &|| {
                asked.set(asked.get() + 1);
                assert!(asked.get() < 5, "the caller's cancel panicked");
                false
            },
        )
    });
    let ExportOutcome::Failed(f) = outcome else {
        panic!("{outcome:#?}");
    };
    assert!(
        f.error.message.starts_with("the cancel callback panicked"),
        "{}",
        f.error.message
    );
    assert!(!stick.join("PIONEER/rekordbox/export.pdb").exists());
}

/// Decision 13 of cycle 4: a cancel asked from `publishing` on does not
/// hide a failure of the publication. The caller's flag is set at the
/// `publishing` event and the export's `rekordbox/` folder made read-only
/// there, so publishing its databases fails: the outcome is `failed`, with
/// that error, not `cancelled` (upstream alone would say `Cancelled`).
#[test]
fn a_cancel_after_publishing_starts_does_not_hide_a_failure() {
    use std::os::unix::fs::PermissionsExt;
    /// Gives the folder its mode back, so the test's folder can go.
    struct Writable(PathBuf);
    impl Drop for Writable {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }
    if !usb_common::enabled() {
        return;
    }
    if rustix::process::geteuid().is_root() {
        eprintln!("skipped: a read-only folder does not stop root");
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let databases = stick.join("PIONEER/rekordbox");
    let _writable = Writable(databases.clone());
    let flag = std::cell::Cell::new(false);
    usb_common::no_rekordbox_settings();
    let outcome = with_volume_file_system(None, || {
        rbx_sdk::export_to_folder(
            &lib.master,
            &stick,
            &request(&[ids::WARM_UP], &[]),
            &write_options(None),
            &mut |p| {
                if p.stage == "publishing" {
                    flag.set(true);
                    fs::set_permissions(&databases, fs::Permissions::from_mode(0o555)).unwrap();
                }
            },
            &|| flag.get(),
        )
    });
    assert!(flag.get(), "the export reached publishing");
    let ExportOutcome::Failed(f) = &outcome else {
        panic!("the failure was hidden: {outcome:#?}");
    };
    assert!(f.folder_changed);
    assert!(
        f.error.message.to_lowercase().contains("permission denied"),
        "{}",
        f.error.message
    );
}

/// On macOS only (the on-demand macOS run): disk images the test makes and
/// attaches with `hdiutil`, as upstream's `removable_media.rs` does, a FAT32
/// one and an HFS+ one, each exported to and read back. The root is the
/// one the app picks from the volume's file system: through the real device
/// list when it lists the image, and through the stand-in given the file
/// system the image reports (`statfs`) either way, so the HFS+ image's
/// `.PIONEER` is shown even where the list leaves images out. Each image is
/// detached at the end and its folder deleted.
#[cfg(target_os = "macos")]
#[test]
fn macos_disk_images() {
    if !usb_common::enabled() {
        return;
    }
    struct Image {
        mount: PathBuf,
        _dir: tempfile::TempDir,
    }
    impl Drop for Image {
        fn drop(&mut self) {
            let _ = std::process::Command::new("hdiutil")
                .args(["detach", "-quiet", "-force"])
                .arg(&self.mount)
                .status();
        }
    }
    fn image(format: &str) -> Image {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("stick.dmg");
        let made = std::process::Command::new("hdiutil")
            .args([
                "create", "-quiet", "-size", "64m", "-fs", format, "-volname", "RBXSDK", "-o",
            ])
            .arg(&file)
            .status()
            .unwrap();
        assert!(made.success(), "hdiutil create {format}");
        let mount = dir.path().join("mnt");
        fs::create_dir(&mount).unwrap();
        let attached = std::process::Command::new("hdiutil")
            .args(["attach", "-quiet", "-nobrowse", "-mountpoint"])
            .arg(&mount)
            .arg(&file)
            .status()
            .unwrap();
        assert!(attached.success(), "hdiutil attach {format}");
        Image { mount, _dir: dir }
    }
    /// The file system the mount reports (`hfs`, `msdos`), as upstream's
    /// test reads it.
    fn mounted_type(mount: &Path) -> String {
        let stat = rustix::fs::statfs(mount).unwrap();
        let bytes: Vec<u8> = stat
            .f_fstypename
            .iter()
            .map(|c| c.to_ne_bytes()[0])
            .take_while(|b| *b != 0)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
    let root_for = |file_system: &str| match rbl_export::ExportRoot::for_file_system(file_system) {
        Some(rbl_export::ExportRoot::Hidden) => ".PIONEER",
        _ => "PIONEER",
    };
    let lib = usb_library(DB_ID);
    usb_common::no_rekordbox_settings();
    for (format, want) in [("MS-DOS FAT32", "PIONEER"), ("HFS+", ".PIONEER")] {
        let file_system = mounted_type(&image(format).mount);
        assert_eq!(root_for(&file_system), want, "{format}: {file_system}");
        // The real device list.
        let real = image(format);
        let listed = rbl_devices::list()
            .into_iter()
            .find(|d| d.mount_point == real.mount)
            .map(|d| d.file_system);
        let outcome = rbx_sdk::export_to_folder(
            &lib.master,
            &real.mount,
            &request(&[ids::WARM_UP], &[]),
            &write_options(None),
            &mut |_| {},
            &|| false,
        );
        exported(&outcome);
        let root = listed.as_deref().map_or("PIONEER", root_for);
        assert!(
            real.mount.join(root).join("rekordbox/export.pdb").is_file(),
            "{format}: {root} (listed as {listed:?})"
        );
        assert!(rbl_export::verify_databases(&real.mount).unwrap().is_ok());
        // The file system the image reports, through the stand-in.
        let given = image(format);
        let outcome = with_volume_file_system(Some(&file_system), || {
            rbx_sdk::export_to_folder(
                &lib.master,
                &given.mount,
                &request(&[ids::WARM_UP], &[]),
                &write_options(None),
                &mut |_| {},
                &|| false,
            )
        });
        exported(&outcome);
        assert!(
            given
                .mount
                .join(want)
                .join("rekordbox/export.pdb")
                .is_file(),
            "{format}: {want}"
        );
    }
}
