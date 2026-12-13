//! What `export_to_folder` relies on in upstream's export, pinned: the
//! crate takes what the app never sends (`cues: None` keeps the share
//! files' cue lists, `sync: None` writes no record of the library, the
//! `DBID` overrides), so only the SDK's mirror keeps them out, and the
//! mirror never builds one; it makes its folders and lock file before its
//! first refusal (the reason the SDK previews first); it turns any failure
//! into `Cancelled` once the cancel flag is set (the reason the SDK asks
//! `recovery_pending` after any outcome but `exported`); its journal
//! exists from `finalizing` on, not at `publishing`; `plan::preview`
//! refuses a pending journal with its words; and each conflict message the
//! SDK's docs and tests name is upstream's, in its source. A change
//! upstream fails here before it reaches an export. The nightly canary runs
//! it with `write` against each candidate. Feature `write`; run only by
//! `make test-usb` (`usb_common`).
#![cfg(feature = "write")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod usb_common;

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use rbx_sdk::testing::{ids, usb_export_inputs, UsbExportInputs};
use usb_common::{no_rekordbox_settings, request, tree, usb_library, DB_ID, SUNRISE};

/// Upstream's export of `inputs` (as given: the test changes them) to
/// `stick`.
fn export_as(
    stick: &Path,
    inputs: &UsbExportInputs,
    options: &rbl_export::ExportOptions<'_>,
) -> rbl_export::Result<rbl_export::ExportReport> {
    no_rekordbox_settings();
    rbl_export::export_cancellable(
        stick,
        &inputs.tracks,
        &inputs.playlists,
        &inputs.my_tags,
        options,
        &mut |_| {},
        &|| false,
    )
}

/// The cue slots and positions in a track's exported extended analysis.
fn exported_cues(stick: &Path, title: &str) -> Vec<(u32, u32)> {
    let snapshot = rbl_export::snapshot::Snapshot::read(stick).unwrap();
    let track = snapshot
        .legacy
        .unwrap()
        .tracks
        .into_iter()
        .find(|t| t.title == title)
        .unwrap();
    let ext = stick
        .join(track.analysis.trim_start_matches('/'))
        .with_extension("EXT");
    let mut cues: Vec<(u32, u32)> = rbl_anlz::Anlz::read(&ext)
        .unwrap()
        .sections
        .iter()
        .filter_map(rbl_anlz::Section::as_cue_entries)
        .flatten()
        .map(|c| (c.hot_cue, c.time_ms))
        .collect();
    cues.sort_unstable();
    cues
}

/// The crate takes `cues: None` (the share files' cue lists, empty, kept),
/// `sync: None` (no record of the library on the stick) and the `DBID`
/// overrides: what the app never sends. The SDK's mirror never builds any
/// of them: every track's cues are the library's, no reconciliation field
/// is filled, `sync` is the library's, and the overrides are `None`.
#[test]
fn the_crate_takes_what_the_app_never_sends_and_the_mirror_never_builds_it() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let r = request(&[ids::WARM_UP], &[]);

    // The mirror's own inputs, as the SDK hands them over.
    let probe = lib.stick("probe");
    let inputs = usb_export_inputs(&copy, &probe, &r).unwrap();
    for track in &inputs.tracks {
        assert!(track.cues.is_some(), "{}: the library's cues", track.title);
        assert!(track.device.is_none() && track.fallback.is_none());
        assert!(!track.source_unavailable && track.prepared_audio.is_none());
    }
    let options = inputs.options();
    assert!(options.sync.is_some_and(|s| s.db_id == DB_ID));
    assert!(options.db_id_override.is_none() && options.my_tag_master_db_id_override.is_none());
    assert!(options.keep_unlisted && options.compatibility.is_none() && !options.verify_all);
    let sunrise = inputs
        .tracks
        .iter()
        .find(|t| t.id.to_string() == SUNRISE)
        .unwrap();
    assert!(
        !sunrise.cues.as_ref().unwrap().is_empty(),
        "the fixture's cues"
    );

    // With the library's cues, the analysis holds them.
    let with = lib.stick("with-cues");
    export_as(&with, &inputs, &inputs.options()).unwrap();
    // The fixture's cues on Sunrise Groove: memory at 500 ms, A, B, D.
    assert_eq!(
        exported_cues(&with, "Sunrise Groove"),
        [(0, 500), (1, 1000), (2, 2000), (4, 4000)]
    );
    assert!(rbl_export::sync_record::read(&with).is_some());

    // `cues: None`: the share file's lists, which hold none.
    let mut none = usb_export_inputs(&copy, &probe, &r).unwrap();
    for track in &mut none.tracks {
        track.cues = None;
    }
    let without = lib.stick("without-cues");
    export_as(&without, &none, &none.options()).unwrap();
    assert_eq!(exported_cues(&without, "Sunrise Groove"), Vec::new());

    // `sync: None`: no record of the library.
    let unsynced = lib.stick("no-sync");
    let mut options = inputs.options();
    options.sync = None;
    export_as(&unsynced, &inputs, &options).unwrap();
    assert!(rbl_export::sync_record::read(&unsynced).is_none());
    assert_eq!(rbl_export::Manifest::load(&unsynced).unwrap().db_id, 0);

    // The `DBID` override: the stick names another library.
    let overridden = lib.stick("override");
    let mut options = inputs.options();
    options.db_id_override = Some(4242);
    options.my_tag_master_db_id_override = Some(4243);
    export_as(&overridden, &inputs, &options).unwrap();
    assert_eq!(rbl_export::Manifest::load(&overridden).unwrap().db_id, 4242);
}

/// Upstream's export makes `Contents/`, its root's `USBANLZ/` and
/// `rekordbox/` and the lock file before its first refusal (`lib.rs:1247`
/// to `:1255`): an empty folder refused for an invalid selection holds
/// them after. And once the cancel flag is set, the same refusal comes
/// back as `Cancelled` (`lib.rs:1219`).
#[test]
fn the_crate_makes_folders_before_its_first_refusal_and_a_cancel_hides_a_failure() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let mut inputs = usb_export_inputs(&copy, &stick, &request(&[ids::WARM_UP], &[])).unwrap();
    // A playlist naming a track the selection does not hold.
    let playlist = inputs.playlists.iter_mut().find(|p| !p.folder).unwrap();
    playlist.track_indices.push(99);
    let err = export_as(&stick, &inputs, &inputs.options()).unwrap_err();
    assert!(
        matches!(&err, rbl_export::ExportError::Conflict(m)
            if m == "Duplicate tracks or invalid playlist membership"),
        "{err}"
    );
    let made: Vec<PathBuf> = tree(&stick).into_keys().collect();
    assert_eq!(
        made,
        [
            PathBuf::from(".rbxport-write.lock"),
            PathBuf::from("Contents"),
            PathBuf::from("PIONEER"),
            PathBuf::from("PIONEER/USBANLZ"),
            PathBuf::from("PIONEER/rekordbox"),
        ]
    );

    // The same failure, with the flag set after the export's first ask.
    let asked = Cell::new(0_u32);
    let cancel = || {
        asked.set(asked.get() + 1);
        asked.get() > 1
    };
    no_rekordbox_settings();
    let err = rbl_export::export_cancellable(
        &stick,
        &inputs.tracks,
        &inputs.playlists,
        &inputs.my_tags,
        &inputs.options(),
        &mut |_| {},
        &cancel,
    )
    .unwrap_err();
    assert!(
        matches!(err, rbl_export::ExportError::Cancelled),
        "a failure is Cancelled once the flag is set: {err}"
    );
}

/// The journal: none at the `publishing` event (publication has not
/// begun), there from `finalizing` on (the publication is committed and
/// not yet verified). An interrupted run's journal is what the SDK's tests
/// make by aborting at `finalizing`.
#[test]
fn the_journal_exists_from_finalizing_on() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    let inputs = usb_export_inputs(&copy, &stick, &request(&[ids::LOOSE], &[])).unwrap();
    let seen = std::cell::RefCell::new(Vec::new());
    no_rekordbox_settings();
    rbl_export::export_cancellable(
        &stick,
        &inputs.tracks,
        &inputs.playlists,
        &inputs.my_tags,
        &inputs.options(),
        &mut |p| {
            if matches!(p.stage, "publishing" | "finalizing") {
                seen.borrow_mut()
                    .push((p.stage, rbl_export::recovery_pending(&stick)));
            }
        },
        &|| false,
    )
    .unwrap();
    assert_eq!(
        seen.into_inner(),
        [("publishing", false), ("finalizing", true)]
    );
    assert!(!rbl_export::recovery_pending(&stick));
}

/// `plan::preview` refuses a folder with a pending journal, with its words
/// (`plan.rs:28`): why the SDK's preview never calls it there.
#[test]
fn the_preview_refuses_a_pending_journal() {
    if !usb_common::enabled() {
        return;
    }
    let lib = usb_library(DB_ID);
    let copy = lib.copy();
    let stick = lib.stick("usb");
    fs::create_dir(stick.join(".rbxport-publication")).unwrap();
    let inputs = usb_export_inputs(&copy, &stick, &request(&[ids::LOOSE], &[])).unwrap();
    let err = rbl_export::plan::preview(
        &stick,
        &inputs.tracks,
        &inputs.playlists,
        &inputs.my_tags,
        &inputs.options(),
    )
    .unwrap_err();
    assert!(
        matches!(&err, rbl_export::ExportError::Conflict(m)
            if m == "This USB requires recovery before its space can be estimated. Sync it to recover."),
        "{err}"
    );
}

/// The source of upstream's `rbl-export` crate, as built.
fn upstream_source(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = std::process::Command::new(cargo)
        .args(["metadata", "--offline", "--format-version", "1"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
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
    let source = Path::new(&manifest)
        .parent()
        .unwrap()
        .join("src")
        .join(name);
    fs::read_to_string(&source).unwrap_or_else(|e| panic!("reading {}: {e}", source.display()))
}

/// Each conflict message the SDK's docs and tests name, in upstream's
/// source, word for word: the SDK passes them on as they are.
#[test]
fn the_conflict_messages_are_upstreams() {
    let lib = upstream_source("lib.rs");
    let snapshot = upstream_source("snapshot.rs");
    let plan = upstream_source("plan.rs");
    for (source, name, message) in [
        (
            &snapshot,
            "snapshot.rs",
            "This USB belongs to a different or older unverified master library. Import its \
             contents in rekordbox before changing its ownership.",
        ),
        (
            &snapshot,
            "snapshot.rs",
            "The USB's two libraries, export.pdb and exportLibrary.db, differ on {detail}",
        ),
        (
            &snapshot,
            "snapshot.rs",
            "has cue points added or changed on a player, and this sync would take it off the USB.",
        ),
        (
            &lib,
            "lib.rs",
            "Both PIONEER and .PIONEER contain libraries. Reconcile them before syncing.",
        ),
        (
            &lib,
            "lib.rs",
            "Not enough temporary space to sync safely: approximately {} bytes required while \
             the previous library is retained",
        ),
        (
            &lib,
            "lib.rs",
            "The device changed during sync. Close other writers and retry.",
        ),
        (
            &lib,
            "lib.rs",
            "Duplicate tracks or invalid playlist membership",
        ),
        (
            &plan,
            "plan.rs",
            "This USB requires recovery before its space can be estimated. Sync it to recover.",
        ),
    ] {
        assert!(
            source.contains(message),
            "upstream's {name} no longer says {message:?}"
        );
    }
    // The cancel mapping and the folders before the first refusal, in the
    // source as the tests above find them.
    assert!(
        lib.contains(".map_err(|error| if cancelled() { ExportError::Cancelled } else { error })")
    );
    let made = lib
        .find("rbl_core::durable::create_dir_all(&contents)?;")
        .unwrap();
    let locked = lib
        .find("let publication = rbl_core::durable::Publication::new(destination, PUBLICATION)?;")
        .unwrap();
    let first_check = lib.find("before.check_baseline_except(").unwrap();
    assert!(made < locked && locked < first_check);
}
