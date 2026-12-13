//! `export_to_folder`'s refusals, each before upstream's export has made
//! anything: the folder not there or not a folder (`not_found`); a
//! symlink, a folder holding a symlink anywhere under it, the home
//! folder, inside the library's folder or holding it (`target_unsafe`); no id, an id in another spelling, a playlist,
//! history or track not in the library (`nothing_to_export`, `not_found`);
//! a folder another program is writing (`folder_busy`); rekordbox running
//! (`app_running`, the app only); too little space (`no_space`); and
//! upstream's conflicts (another library's export, libraries under both
//! roots, two libraries that disagree). Each checks the folder's listing
//! and the library are byte for byte as they were, and that no folder or
//! lock file was made. `/` and the folders directly under it are refused
//! by the same check as the home folder, tested on their paths alone
//! (`src/usb/folder.rs`): no test points an export at them. Read-only mode
//! is `write_access.rs`. Feature `write`; run only by `make test-usb`
//! (`usb_common`).
#![cfg(feature = "write")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod usb_common;

use std::fs;
use std::path::Path;

use rbx_sdk::testing::{ids, with_apps_running, with_free_space};
use rbx_sdk::{
    ExportOutcome, ExportRefusalReason, ExportRefused, ExportRequest, RunningApp,
    USB_SCHEMA_VERSION,
};
use usb_common::{exported, request, tree, usb_library, write, UsbLib, DB_ID, OTHER_DB_ID};

/// The write of `r` to `folder`, which must be refused, with the folder
/// (when it is a folder) and the library byte for byte as they were.
fn refused(lib: &UsbLib, folder: &Path, r: &ExportRequest) -> ExportRefused {
    let watch = folder.is_dir() && !folder.is_symlink();
    let before = watch.then(|| tree(folder));
    let library = (fs::read(&lib.master).unwrap(), tree(&lib.folder()));
    let out = write(lib, folder, r);
    let ExportOutcome::Refused(refusal) = out.outcome else {
        panic!("not refused: {:#?}", out.outcome);
    };
    assert_eq!(refusal.schema_version, USB_SCHEMA_VERSION);
    assert_eq!(refusal.folder, folder.display().to_string());
    assert!(!refusal.recovered);
    if let Some(before) = before {
        assert_eq!(tree(folder), before, "the folder is as it was");
    }
    assert_eq!(
        (fs::read(&lib.master).unwrap(), tree(&lib.folder())),
        library,
        "the library is as it was"
    );
    refusal
}

/// The folder checks: not there, not a folder, a symlink (`link/` too),
/// the home folder (decision 11 of cycle 4, the SDK's own), inside the
/// library's folder, the library's folder, holding it.
#[test]
fn the_folder_checks() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let r = request(&[ids::PEAK], &[]);
    let gone = lib.root.path().join("gone");
    let refusal = refused(&lib, &gone, &r);
    assert_eq!(refusal.reason, ExportRefusalReason::NotFound);
    assert!(!gone.exists(), "not made");
    let file = lib.root.path().join("file");
    fs::write(&file, b"x").unwrap();
    assert_eq!(
        refused(&lib, &file, &r).reason,
        ExportRefusalReason::NotFound
    );
    assert_eq!(fs::read(&file).unwrap(), b"x");
    let link = lib.root.path().join("link");
    std::os::unix::fs::symlink(&stick, &link).unwrap();
    let before = tree(&stick);
    // However it is spelled: `link/` and `link/.` too (`lstat("link/")`
    // follows the link).
    let spelled = |tail: &str| std::path::PathBuf::from(format!("{}{tail}", link.display()));
    for folder in [link.clone(), spelled("/"), spelled("/.")] {
        let refusal = refused(&lib, &folder, &r);
        assert_eq!(refusal.reason, ExportRefusalReason::TargetUnsafe);
        assert!(
            refusal.message.contains("is a symlink"),
            "{}",
            refusal.message
        );
    }
    assert_eq!(tree(&stick), before);
    // The home folder: under `make test-usb` an empty temp folder.
    let home = std::path::PathBuf::from(std::env::var_os("HOME").expect("HOME is set"));
    assert!(
        fs::read_dir(&home).unwrap().next().is_none(),
        "the USB tests run with HOME an empty folder"
    );
    for folder in [home.clone(), home.join(".")] {
        let refusal = refused(&lib, &folder, &r);
        assert_eq!(refusal.reason, ExportRefusalReason::TargetUnsafe);
        assert!(
            refusal.message.contains("is the user's home folder"),
            "{}",
            refusal.message
        );
    }
    assert!(fs::read_dir(&home).unwrap().next().is_none());
    let inside = lib.folder().join("usb");
    fs::create_dir(&inside).unwrap();
    for (folder, words) in [
        (inside.as_path(), "is inside the library's folder"),
        (lib.folder().as_path(), "is inside the library's folder"),
        (lib.root.path(), "holds the library's folder"),
    ] {
        let refusal = refused(&lib, folder, &r);
        assert_eq!(refusal.reason, ExportRefusalReason::TargetUnsafe);
        assert!(refusal.message.contains(words), "{}", refusal.message);
    }
}

/// Decision 12 of cycle 4: a folder holding a symlink anywhere under it
/// is refused, the link named, before anything is written; the link's
/// target is not touched. Upstream would follow it: `Contents` linked to a
/// music folder would put the export's audio there, and a later export
/// would delete from it.
#[test]
fn a_symlink_under_the_folder_is_refused() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let r = request(&[ids::PEAK], &[]);
    let music = lib.root.path().join("elsewhere");
    fs::create_dir(&music).unwrap();
    fs::write(music.join("mine.mp3"), b"not the export's").unwrap();
    let outside = tree(&music);
    for (name, link) in [
        ("contents", "Contents"),
        ("analysis", "PIONEER/USBANLZ"),
        ("deep", "PIONEER/rekordbox/export.pdb"),
    ] {
        let stick = lib.stick(name);
        let at = stick.join(link);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&music, &at).unwrap();
        let refusal = refused(&lib, &stick, &r);
        assert_eq!(refusal.reason, ExportRefusalReason::TargetUnsafe, "{link}");
        assert!(
            refusal
                .message
                .contains(&format!("holds a symlink, {link}")),
            "{}",
            refusal.message
        );
        assert_eq!(tree(&music), outside, "the link's target is untouched");
        // The preview, the same check, says so too.
        let preview = lib.copy().preview_export(&stick, &r).unwrap();
        assert_eq!(
            preview.refusal.map(|r| r.reason),
            Some(ExportRefusalReason::TargetUnsafe)
        );
    }
}

/// The ids, after the folder and the program checks: none asked, another
/// spelling, a playlist, a history and a track not in the library.
#[test]
fn the_ids() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    assert_eq!(
        refused(&lib, &stick, &request(&[], &[])).reason,
        ExportRefusalReason::NothingToExport
    );
    for bad in [
        request(&["0900002"], &[]),
        request(&[], &["+10000"]),
        request(&["424242"], &[]),
        request(&[ids::HISTORY_ONE], &[]),
        request(&[ids::PEAK], &["424242"]),
    ] {
        let refusal = refused(&lib, &stick, &bad);
        assert_eq!(refusal.reason, ExportRefusalReason::NotFound, "{bad:?}");
    }
    assert!(tree(&stick).is_empty(), "nothing made");
}

/// A folder whose lock another program holds: refused without waiting,
/// the lock file left as the writer has it.
#[test]
fn a_folder_being_written_is_busy() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let lock = stick.join(".rbxport-write.lock");
    fs::write(&lock, b"").unwrap();
    let held = fs::File::open(&lock).unwrap();
    fs2::FileExt::lock_exclusive(&held).unwrap();
    let refusal = refused(&lib, &stick, &request(&[ids::PEAK], &[]));
    assert_eq!(refusal.reason, ExportRefusalReason::FolderBusy);
    fs2::FileExt::unlock(&held).unwrap();
}

/// rekordbox (the app) running refuses, with the app's words, and nothing
/// lifts it; its agent alone, or rbxport, does not (decision 9): the call
/// goes on to its next check.
#[test]
fn rekordbox_running_refuses_and_nothing_else_does() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let refusal = with_apps_running(&[RunningApp::Rekordbox], || {
        refused(&lib, &stick, &request(&[ids::PEAK], &[]))
    });
    assert_eq!(refusal.reason, ExportRefusalReason::AppRunning);
    assert_eq!(refusal.message, "Quit rekordbox before syncing this USB.");
    let both = [RunningApp::Rekordbox, RunningApp::RekordboxAgent];
    let refusal = with_apps_running(&both, || refused(&lib, &stick, &request(&[], &[])));
    assert_eq!(refusal.reason, ExportRefusalReason::AppRunning);
    for apps in [
        vec![RunningApp::RekordboxAgent],
        vec![RunningApp::Rbxport],
        Vec::new(),
    ] {
        let refusal = with_apps_running(&apps, || refused(&lib, &stick, &request(&[], &[])));
        assert_eq!(
            refusal.reason,
            ExportRefusalReason::NothingToExport,
            "{apps:?} does not refuse"
        );
    }
    // And an export goes ahead with the agent running.
    let out = with_apps_running(&[RunningApp::RekordboxAgent], || {
        write(&lib, &stick, &request(&[ids::LOOSE], &[]))
    });
    exported(&out.outcome);
}

/// Too little free space for the most the export needs at once:
/// upstream's words, before anything is made.
#[test]
fn too_little_space() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let stick = lib.stick("usb");
    let refusal = with_free_space(1000, || {
        refused(&lib, &stick, &request(&[ids::WARM_UP, ids::PEAK], &[]))
    });
    assert_eq!(refusal.reason, ExportRefusalReason::NoSpace);
    assert!(
        refusal
            .message
            .starts_with("Not enough temporary space to sync safely"),
        "{}",
        refusal.message
    );
    assert!(tree(&stick).is_empty());
}

/// Upstream's conflicts, through the preview, before its export has made
/// anything: another library's export, libraries under both roots, two
/// libraries that disagree on a stick with no rbxport record.
#[test]
fn upstreams_conflicts() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let other = usb_library(OTHER_DB_ID);
    let r = request(&[ids::PEAK], &[]);

    let theirs = lib.stick("theirs");
    exported(&write(&other, &theirs, &request(&[ids::LOOSE], &[])).outcome);
    let refusal = refused(&lib, &theirs, &r);
    assert_eq!(refusal.reason, ExportRefusalReason::Conflict);
    assert!(
        refusal
            .message
            .starts_with("This USB belongs to a different or older unverified master library."),
        "{}",
        refusal.message
    );

    let both = lib.stick("both");
    for root in ["PIONEER", ".PIONEER"] {
        fs::create_dir_all(both.join(root)).unwrap();
        fs::write(both.join(root).join("DEVSETTING.DAT"), b"x").unwrap();
    }
    let refusal = refused(&lib, &both, &r);
    assert_eq!(refusal.reason, ExportRefusalReason::Conflict);
    assert!(
        refusal.message.contains("Both PIONEER and .PIONEER"),
        "{}",
        refusal.message
    );

    let disagree = lib.stick("disagree");
    let loose = lib.stick("loose");
    exported(&write(&lib, &disagree, &request(&[ids::WARM_UP], &[])).outcome);
    exported(&write(&lib, &loose, &request(&[ids::LOOSE], &[])).outcome);
    fs::copy(
        loose.join("PIONEER/rekordbox/exportLibrary.db"),
        disagree.join("PIONEER/rekordbox/exportLibrary.db"),
    )
    .unwrap();
    fs::remove_file(disagree.join("PIONEER/rbxport/manifest.json")).unwrap();
    let refusal = refused(&lib, &disagree, &r);
    assert_eq!(refusal.reason, ExportRefusalReason::Conflict);
    assert!(
        refusal
            .message
            .starts_with("The USB's two libraries, export.pdb and exportLibrary.db, differ on"),
        "{}",
        refusal.message
    );
}
