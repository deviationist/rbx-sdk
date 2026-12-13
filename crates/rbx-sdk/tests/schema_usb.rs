//! Shape lock for the USB surface (the export request, its preview, the
//! write's outcome and progress, the folder reads): a hand-built value of
//! each type
//! serialises to exactly the fixture and
//! round-trips. Any change here is a deliberate fixture edit in the same PR
//! (`docs/json-shape.md`, versioning rule). Needs the feature `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)] // one data table

use rbx_sdk::{
    ChangeState, CheckState, ErrorInfo, ErrorKind, ExportCancelled, ExportFailed, ExportOutcome,
    ExportProgress, ExportRefused, ExportWarning, ExportedToFolder, FolderChanges, LeftoverState,
    ReadBack, ReadBackCheck, ReadBackProblem, SkippedTrack,
};
use rbx_sdk::{
    ExportMode, ExportPreview, ExportRefusal, ExportRefusalReason, ExportRequest, FolderState,
    FolderWriter, MissingAudio, MissingPlaylist, PreviewCounts, PreviewFolder, PreviewSelection,
    PreviewSpace, PreviewVerdict, SelectedPlaylist, SelectedTrack, SelectionOrigin,
    USB_SCHEMA_VERSION,
};
use rbx_sdk::{FolderInfo, FolderLibraries, FolderPlaylist, FolderSelected, FolderVerify};
use serde_json::Value;

fn playlist(
    id: Option<&str>,
    name: &str,
    path: &str,
    folder: bool,
    entries: usize,
    origin: SelectionOrigin,
) -> SelectedPlaylist {
    SelectedPlaylist {
        id: id.map(Into::into),
        name: name.into(),
        path: path.into(),
        folder,
        entries,
        origin,
    }
}

fn selection() -> PreviewSelection {
    PreviewSelection {
        playlists: vec![
            playlist(
                Some("900001"),
                "Sets",
                "Sets",
                true,
                0,
                SelectionOrigin::Asked,
            ),
            playlist(
                Some("900002"),
                "Warm-up",
                "Sets / Warm-up",
                false,
                3,
                SelectionOrigin::Asked,
            ),
            playlist(
                Some("900005"),
                "Peak",
                "Peak",
                false,
                4,
                SelectionOrigin::Held,
            ),
            playlist(
                None,
                "Player set",
                "Player set",
                false,
                2,
                SelectionOrigin::Kept,
            ),
        ],
        loose: vec![
            SelectedTrack {
                id: "10008".into(),
                title: "Slow Burn".into(),
                origin: SelectionOrigin::Held,
            },
            SelectedTrack {
                id: "10009".into(),
                title: "Mid Tempo".into(),
                origin: SelectionOrigin::Asked,
            },
        ],
        tracks: 9,
    }
}

fn folder(
    state: Option<FolderState>,
    writer: Option<FolderWriter>,
    ours: Option<bool>,
) -> PreviewFolder {
    PreviewFolder {
        path: "/work/usb".into(),
        state,
        writer,
        this_library: ours,
    }
}

fn counts() -> PreviewCounts {
    PreviewCounts {
        tracks_new: 4,
        tracks_changed: 1,
        tracks_kept: 3,
        tracks_removed: 2,
        tracks_missing: 1,
        tracks_adopted: 1,
    }
}

fn space() -> PreviewSpace {
    PreviewSpace {
        copy_bytes: 41_000_000,
        reuse_bytes: 30_500_000,
        freed_bytes: 12_000_000,
        peak_bytes: 44_200_000,
        net_additional_bytes: 29_700_000,
        available_bytes: Some(58_000_000_000),
        enough_space: Some(true),
        approximate: true,
        unknown_size: false,
    }
}

fn missing() -> MissingAudio {
    MissingAudio {
        id: "10011".into(),
        title: "Windows Track".into(),
        path: "C:\\Music\\Juliet\\windows-track.wav".into(),
        local_path: Some("/srv/music/Juliet/windows-track.wav".into()),
        playlists: vec![MissingPlaylist {
            id: "900002".into(),
            path: "Sets / Warm-up".into(),
        }],
    }
}

fn would_export() -> ExportPreview {
    ExportPreview {
        schema_version: USB_SCHEMA_VERSION,
        folder: folder(
            Some(FolderState::Export),
            Some(FolderWriter::Rbxport),
            Some(true),
        ),
        selection: selection(),
        verdict: PreviewVerdict::WouldExport,
        refusal: None,
        counts: Some(counts()),
        space: Some(space()),
        missing: vec![missing()],
    }
}

fn up_to_date() -> ExportPreview {
    ExportPreview {
        schema_version: USB_SCHEMA_VERSION,
        folder: folder(
            Some(FolderState::Export),
            Some(FolderWriter::Rbxport),
            Some(true),
        ),
        selection: PreviewSelection {
            playlists: vec![playlist(
                Some("900005"),
                "Peak",
                "Peak",
                false,
                4,
                SelectionOrigin::Asked,
            )],
            loose: Vec::new(),
            tracks: 4,
        },
        verdict: PreviewVerdict::UpToDate,
        refusal: None,
        counts: Some(PreviewCounts {
            tracks_kept: 4,
            ..PreviewCounts::default()
        }),
        space: Some(PreviewSpace {
            reuse_bytes: 30_500_000,
            available_bytes: Some(58_000_000_000),
            enough_space: Some(true),
            ..PreviewSpace::default()
        }),
        missing: Vec::new(),
    }
}

fn would_recover_first() -> ExportPreview {
    ExportPreview {
        schema_version: USB_SCHEMA_VERSION,
        folder: folder(
            Some(FolderState::RecoveryPending),
            Some(FolderWriter::Rbxport),
            Some(true),
        ),
        selection: selection(),
        verdict: PreviewVerdict::WouldRecoverFirst,
        refusal: None,
        counts: None,
        space: None,
        missing: vec![missing()],
    }
}

fn refused(
    state: Option<FolderState>,
    writer: Option<FolderWriter>,
    ours: Option<bool>,
    reason: ExportRefusalReason,
    message: &str,
) -> ExportPreview {
    ExportPreview {
        schema_version: USB_SCHEMA_VERSION,
        folder: folder(state, writer, ours),
        selection: PreviewSelection::default(),
        verdict: PreviewVerdict::WouldRefuse,
        refusal: Some(ExportRefusal {
            reason,
            message: message.into(),
        }),
        counts: None,
        space: None,
        missing: Vec::new(),
    }
}

fn read_back() -> ReadBack {
    ReadBack {
        databases: CheckState::Ok,
        selection: CheckState::Ok,
        kept_playlists: 1,
        other_files: ChangeState::Unchanged,
        leftovers: LeftoverState::None,
        source: ChangeState::Unchanged,
        problems: Vec::new(),
    }
}

fn exported() -> ExportedToFolder {
    ExportedToFolder {
        schema_version: USB_SCHEMA_VERSION,
        folder: "/work/usb".into(),
        mode: ExportMode::Add,
        recovered: false,
        up_to_date: false,
        tracks: 37,
        playlists: 3,
        tracks_added: 12,
        tracks_updated: 0,
        reused: 25,
        in_place: 0,
        removed: 2,
        playlists_added: 1,
        playlists_removed: 0,
        bytes_copied: 1_203_391_744,
        analysis_files: 36,
        artwork_files: 8,
        skipped: vec![
            SkippedTrack {
                id: Some("10011".into()),
                title: "Windows Track".into(),
                path: Some("C:\\Music\\Juliet\\windows-track.wav".into()),
                local_path: Some("/srv/music/Juliet/windows-track.wav".into()),
            },
            SkippedTrack {
                id: None,
                title: "Gone Meanwhile".into(),
                path: None,
                local_path: None,
            },
        ],
        failed_tracks: vec!["Broken: could not read the audio".into()],
        warnings: vec![ExportWarning {
            track_id: "10005".into(),
            title: "Cold Water".into(),
            reason: "source-unavailable".into(),
            detail: None,
        }],
        read_back: read_back(),
        elapsed_ms: 161_250,
    }
}

fn export_outcomes() -> Vec<(&'static str, ExportOutcome)> {
    let mut up_to_date = exported();
    up_to_date.up_to_date = true;
    up_to_date.recovered = true;
    up_to_date.tracks_added = 0;
    up_to_date.removed = 0;
    up_to_date.playlists_added = 0;
    up_to_date.bytes_copied = 0;
    up_to_date.reused = 37;
    up_to_date.failed_tracks = Vec::new();
    up_to_date.warnings = Vec::new();
    let refused = |reason, message: &str| {
        ExportOutcome::Refused(ExportRefused {
            schema_version: USB_SCHEMA_VERSION,
            folder: "/work/usb".into(),
            reason,
            message: message.into(),
            recovered: false,
        })
    };
    let mismatch = ReadBack {
        selection: CheckState::Mismatch,
        other_files: ChangeState::Changed,
        problems: vec![
            ReadBackProblem {
                check: ReadBackCheck::Selection,
                detail: "export.pdb: the playlist \"Sets / Warm-up\" is not there".into(),
            },
            ReadBackProblem {
                check: ReadBackCheck::OtherFiles,
                detail: "entries an export does not write changed: notes.txt changed".into(),
            },
        ],
        ..read_back()
    };
    vec![
        ("exported", ExportOutcome::Exported(exported())),
        ("exported_up_to_date", ExportOutcome::Exported(up_to_date)),
        (
            "refused_read_only_mode",
            refused(
                ExportRefusalReason::ReadOnlyMode,
                "read-only mode: the caller did not allow writes (AccessMode::ReadOnly)",
            ),
        ),
        (
            "refused_app_running",
            refused(
                ExportRefusalReason::AppRunning,
                "Quit rekordbox before syncing this USB.",
            ),
        ),
        (
            "refused_target_unsafe",
            refused(
                ExportRefusalReason::TargetUnsafe,
                "/ is the root of the file system: an export writes Contents/ and PIONEER/ at \
                 the top of the folder it is given; give a folder of its own (a stick's mount \
                 point, or a folder below one)",
            ),
        ),
        (
            "refused_conflict",
            ExportOutcome::Refused(ExportRefused {
                schema_version: USB_SCHEMA_VERSION,
                folder: "/work/usb".into(),
                reason: ExportRefusalReason::Conflict,
                message: "This USB belongs to a different or older unverified master library. \
                          Import its contents in rekordbox before changing its ownership."
                    .into(),
                recovered: true,
            }),
        ),
        (
            "cancelled",
            ExportOutcome::Cancelled(ExportCancelled {
                schema_version: USB_SCHEMA_VERSION,
                folder: "/work/usb".into(),
                recovered: false,
                recovery_pending: false,
                folder_changed: FolderChanges {
                    added: vec![
                        ".rbxport-write.lock".into(),
                        "Contents".into(),
                        "PIONEER".into(),
                        "PIONEER/USBANLZ".into(),
                        "PIONEER/rekordbox".into(),
                    ],
                    changed: Vec::new(),
                    removed: Vec::new(),
                },
            }),
        ),
        (
            "failed_disconnected",
            ExportOutcome::Failed(ExportFailed {
                schema_version: USB_SCHEMA_VERSION,
                folder: "/work/usb".into(),
                error: ErrorInfo {
                    kind: ErrorKind::NotFound,
                    message: "The USB was disconnected during the sync. Plug it back in and sync \
                              again; the sync picks up from there. (No such file or directory \
                              (os error 2))"
                        .into(),
                },
                folder_changed: true,
                recovery_pending: true,
                previous_restored: false,
                read_back: None,
            }),
        ),
        (
            "failed_previous_restored",
            ExportOutcome::Failed(ExportFailed {
                schema_version: USB_SCHEMA_VERSION,
                folder: "/work/usb".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "USB sync conflict: USB sync conflict: Published generation did not \
                              verify: the databases could not be read back; the previous \
                              library was restored"
                        .into(),
                },
                folder_changed: false,
                recovery_pending: false,
                previous_restored: true,
                read_back: None,
            }),
        ),
        (
            "failed_read_back",
            ExportOutcome::Failed(ExportFailed {
                schema_version: USB_SCHEMA_VERSION,
                folder: "/work/usb".into(),
                error: ErrorInfo {
                    kind: ErrorKind::Internal,
                    message: "/work/usb holds an export that did not read back as expected: do \
                              not take it to a player; export again, or recreate the folder. \
                              export.pdb: the playlist \"Sets / Warm-up\" is not there; entries \
                              an export does not write changed: notes.txt changed"
                        .into(),
                },
                folder_changed: true,
                recovery_pending: false,
                previous_restored: false,
                read_back: Some(mismatch),
            }),
        ),
    ]
}

fn progress() -> Vec<ExportProgress> {
    vec![
        ExportProgress {
            stage: "selecting".into(),
            can_cancel: true,
            ..ExportProgress::default()
        },
        ExportProgress {
            stage: "copying".into(),
            can_cancel: true,
            done: 0,
            total: 0,
            unit: "bytes".into(),
            bytes_done: 4_194_304,
            bytes_total: 9_437_184,
            tracks_done: 11,
            tracks_total: 37,
            copied: 11,
            reused: 25,
            title: "Night Drive".into(),
        },
        ExportProgress {
            stage: "publishing".into(),
            can_cancel: false,
            copied: 12,
            reused: 25,
            ..ExportProgress::default()
        },
    ]
}

fn not_read(state: FolderState) -> FolderInfo {
    FolderInfo {
        schema_version: USB_SCHEMA_VERSION,
        folder: "/work/usb".into(),
        state,
        root: None,
        both_roots: false,
        libraries: None,
        writer: None,
        db_id: None,
        this_library: None,
        written: None,
        tracks: None,
        loose: Vec::new(),
        playlists: Vec::new(),
        selected: None,
        automatic: None,
        libraries_agree: None,
        unreadable: None,
    }
}

fn on_folder(
    name: &str,
    path: &str,
    folder: bool,
    entries: usize,
    id: Option<&str>,
) -> FolderPlaylist {
    FolderPlaylist {
        name: name.into(),
        path: path.into(),
        folder,
        entries,
        library_id: id.map(Into::into),
    }
}

/// `read_folder`'s answers: this library's export, a rekordbox stick read
/// without a library, an empty folder, libraries under both roots, and the
/// two that are not read further.
fn folder_infos() -> Vec<(&'static str, FolderInfo)> {
    let export = FolderInfo {
        root: Some("PIONEER".into()),
        libraries: Some(FolderLibraries {
            device_library: true,
            my_tags: true,
            one_library: true,
            xdj_r1: false,
        }),
        writer: Some(FolderWriter::Rbxport),
        db_id: Some("1000000001".into()),
        this_library: Some(true),
        written: Some("2026-12-10 21:04:00.000 +00:00".into()),
        tracks: Some(9),
        loose: vec!["10009".into()],
        playlists: vec![
            on_folder("Sets", "Sets", true, 0, Some("900001")),
            on_folder("Warm-up", "Sets / Warm-up", false, 3, Some("900002")),
            on_folder("Peak", "Peak", false, 4, Some("900005")),
            on_folder("Player set", "Player set", false, 2, None),
        ],
        selected: Some(vec![
            FolderSelected {
                library_id: "900002".into(),
                name: "Warm-up".into(),
            },
            FolderSelected {
                library_id: "900005".into(),
                name: "Peak".into(),
            },
        ]),
        automatic: Some(false),
        libraries_agree: Some(true),
        ..not_read(FolderState::Export)
    };
    let rekordbox = FolderInfo {
        writer: Some(FolderWriter::Rekordbox),
        this_library: None,
        written: None,
        tracks: Some(5),
        loose: Vec::new(),
        playlists: vec![on_folder("Player set", "Player set", false, 2, None)],
        selected: None,
        automatic: None,
        libraries_agree: Some(false),
        ..export.clone()
    };
    let empty = FolderInfo {
        libraries: Some(FolderLibraries::default()),
        selected: Some(Vec::new()),
        automatic: Some(false),
        ..not_read(FolderState::Empty)
    };
    let both = FolderInfo {
        root: None,
        both_roots: true,
        tracks: None,
        playlists: Vec::new(),
        libraries_agree: None,
        unreadable: Some(
            "USB sync conflict: Both PIONEER and .PIONEER contain libraries. Reconcile them \
             before syncing."
                .into(),
        ),
        ..export.clone()
    };
    vec![
        ("export", export),
        ("rekordbox", rekordbox),
        ("empty", empty),
        ("both_roots", both),
        ("busy", not_read(FolderState::Busy)),
        ("recovery_pending", not_read(FolderState::RecoveryPending)),
    ]
}

/// `verify_folder`'s answers: an export that reads back, one with audio
/// missing and its libraries disagreeing, and a busy folder.
fn folder_verifies() -> Vec<(&'static str, FolderVerify)> {
    let ok = FolderVerify {
        schema_version: USB_SCHEMA_VERSION,
        folder: "/work/usb".into(),
        state: FolderState::Export,
        parsed: true,
        tracks: 9,
        playlists: 4,
        playlist_entries: 9,
        audio_present: 9,
        analysis_present: None,
        hot_cues: None,
        memory_cues: None,
        missing_audio: Vec::new(),
        errors: Vec::new(),
        ok: true,
    };
    let not_ok = FolderVerify {
        audio_present: 8,
        missing_audio: vec!["/Contents/Juliet/Sets/night-drive.flac".into()],
        errors: vec![
            "Device Library and OneLibrary disagree on the title of track 'Night Drive'".into(),
        ],
        ok: false,
        ..ok.clone()
    };
    let busy = FolderVerify {
        state: FolderState::Busy,
        parsed: false,
        tracks: 0,
        playlists: 0,
        playlist_entries: 0,
        audio_present: 0,
        ok: false,
        ..ok.clone()
    };
    vec![("ok", ok), ("not_ok", not_ok), ("busy", busy)]
}

fn built() -> Value {
    let request = ExportRequest::add(vec!["900002".into(), "900001".into()], vec!["10009".into()]);
    let conflict = refused(
        Some(FolderState::Export),
        Some(FolderWriter::Rbxport),
        Some(false),
        ExportRefusalReason::Conflict,
        "This USB belongs to a different or older unverified master library. Import its \
         contents in rekordbox before changing its ownership.",
    );
    let mut no_space = would_export();
    no_space.verdict = PreviewVerdict::WouldRefuse;
    no_space.refusal = Some(ExportRefusal {
        reason: ExportRefusalReason::NoSpace,
        message: "Not enough temporary space to sync safely: approximately 44200000 bytes \
                  required while the previous library is retained"
            .into(),
    });
    no_space.space = Some(PreviewSpace {
        available_bytes: Some(1_000),
        enough_space: Some(false),
        ..space()
    });
    let reasons: Vec<Value> = [
        ExportRefusalReason::ReadOnlyMode,
        ExportRefusalReason::AppRunning,
        ExportRefusalReason::NotFound,
        ExportRefusalReason::TargetUnsafe,
        ExportRefusalReason::FolderBusy,
        ExportRefusalReason::NothingToExport,
        ExportRefusalReason::NoSpace,
        ExportRefusalReason::Conflict,
    ]
    .iter()
    .map(|r| {
        let value = serde_json::to_value(r).unwrap();
        assert_eq!(value.as_str(), Some(r.as_str()));
        value
    })
    .collect();
    let outcomes = [
        ("would_export", would_export()),
        ("up_to_date", up_to_date()),
        ("would_recover_first", would_recover_first()),
        ("would_refuse_conflict", conflict),
        ("would_refuse_no_space", no_space),
        (
            "would_refuse_folder_busy",
            refused(
                Some(FolderState::Busy),
                None,
                None,
                ExportRefusalReason::FolderBusy,
                "/work/usb is being written by another program (it holds the folder's write \
                 lock): try again when it is done",
            ),
        ),
        (
            "would_refuse_not_found",
            refused(
                None,
                None,
                None,
                ExportRefusalReason::NotFound,
                "/work/usb does not exist: there is no folder to export to",
            ),
        ),
        (
            "would_refuse_unknown_playlist",
            refused(
                Some(FolderState::Empty),
                None,
                None,
                ExportRefusalReason::NotFound,
                "That playlist is not in the library: no playlist or folder has the id 424242.",
            ),
        ),
    ];
    let mut previews = serde_json::Map::new();
    for (name, preview) in outcomes {
        let value = serde_json::to_value(&preview).unwrap();
        let back: ExportPreview = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, preview, "{name} round-trips");
        previews.insert(name.into(), value);
    }
    let request_value = serde_json::to_value(&request).unwrap();
    let back: ExportRequest = serde_json::from_value(request_value.clone()).unwrap();
    assert_eq!(back, request);
    assert_eq!(back.mode, ExportMode::Add);
    let mut exports = serde_json::Map::new();
    for (name, outcome) in export_outcomes() {
        let value = serde_json::to_value(&outcome).unwrap();
        let back: ExportOutcome = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, outcome, "{name} round-trips");
        exports.insert(name.into(), value);
    }
    let events: Vec<Value> = progress()
        .iter()
        .map(|p| {
            let value = serde_json::to_value(p).unwrap();
            let back: ExportProgress = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(&back, p);
            value
        })
        .collect();
    let mut infos = serde_json::Map::new();
    for (name, info) in folder_infos() {
        let value = serde_json::to_value(&info).unwrap();
        let back: FolderInfo = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, info, "{name} round-trips");
        infos.insert(name.into(), value);
    }
    let mut verifies = serde_json::Map::new();
    for (name, verify) in folder_verifies() {
        let value = serde_json::to_value(&verify).unwrap();
        let back: FolderVerify = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(back, verify, "{name} round-trips");
        verifies.insert(name.into(), value);
    }
    serde_json::json!({
        "usb": {
            "folder_info": infos,
            "folder_verify": verifies,
            "request": request_value,
            "preview": previews,
            "refusal_reasons": reasons,
            "export": exports,
            "progress": events,
        }
    })
}

#[test]
fn serialises_to_the_fixture_and_round_trips() {
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/schema-usb-v1.json")).expect("fixture parses");
    assert_eq!(built(), fixture);
}

/// Every `schema_version` in the fixture is the surface's constant, so a
/// bump of the constant is a fixture edit too.
#[test]
fn every_schema_version_in_the_fixture_is_the_constant() {
    fn walk(value: &Value, found: &mut usize) {
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    if key == "schema_version" {
                        assert_eq!(v.as_u64(), Some(u64::from(USB_SCHEMA_VERSION)));
                        *found += 1;
                    }
                    walk(v, found);
                }
            }
            Value::Array(items) => items.iter().for_each(|v| walk(v, found)),
            _ => {}
        }
    }
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/schema-usb-v1.json")).expect("fixture parses");
    let mut found = 0;
    walk(&fixture, &mut found);
    // The eight previews, the ten export outcomes, the six folder infos
    // and the three folder verifies.
    assert_eq!(found, 27);
}

/// An optional field is `null` when absent: `refusal` without a refusal,
/// `counts` and `space` without an estimate, `local_path` without a map
/// pair, a kept playlist's `id` when it is not the library's.
#[test]
fn absent_values_are_null_not_missing() {
    let value = serde_json::to_value(would_recover_first()).unwrap();
    for key in ["refusal", "counts", "space"] {
        assert_eq!(value.get(key), Some(&Value::Null), "{key}");
    }
    let value = serde_json::to_value(would_export()).unwrap();
    assert_eq!(value["selection"]["playlists"][3]["id"], Value::Null);
    let value = serde_json::to_value(refused(
        None,
        None,
        None,
        ExportRefusalReason::NotFound,
        "x",
    ))
    .unwrap();
    for key in ["state", "writer", "this_library"] {
        assert_eq!(value["folder"].get(key), Some(&Value::Null), "{key}");
    }
    // A folder not read past its state: every optional field `null`.
    let value = serde_json::to_value(not_read(FolderState::Busy)).unwrap();
    for key in [
        "root",
        "libraries",
        "writer",
        "db_id",
        "this_library",
        "written",
        "tracks",
        "selected",
        "automatic",
        "libraries_agree",
        "unreadable",
    ] {
        assert_eq!(value.get(key), Some(&Value::Null), "{key}");
    }
    let value = serde_json::to_value(&folder_verifies()[0].1).unwrap();
    for key in ["analysis_present", "hot_cues", "memory_cues"] {
        assert_eq!(value.get(key), Some(&Value::Null), "{key}");
    }
}
