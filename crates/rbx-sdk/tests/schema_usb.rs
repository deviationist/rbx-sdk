//! Shape lock for the USB surface (the export request and its preview): a
//! hand-built value of each type serialises to exactly the fixture and
//! round-trips. Any change here is a deliberate fixture edit in the same PR
//! (`docs/json-shape.md`, versioning rule). Needs the feature `rekordbox`.
#![cfg(feature = "rekordbox")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::too_many_lines)] // one data table

use rbx_sdk::{
    ExportMode, ExportPreview, ExportRefusal, ExportRefusalReason, ExportRequest, FolderState,
    FolderWriter, MissingAudio, MissingPlaylist, PreviewCounts, PreviewFolder, PreviewSelection,
    PreviewSpace, PreviewVerdict, SelectedPlaylist, SelectedTrack, SelectionOrigin,
    USB_SCHEMA_VERSION,
};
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
        ExportRefusalReason::MissingAudio,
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
    serde_json::json!({
        "usb": {
            "request": request_value,
            "preview": previews,
            "refusal_reasons": reasons,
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
    // The eight previews.
    assert_eq!(found, 8);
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
}
